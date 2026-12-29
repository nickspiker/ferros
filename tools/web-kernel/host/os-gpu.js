// The page's GPU, for ferros's demo build (the kernel in a page, os.js): what the Mali is on the device, over the browser's WebGPU.
// The program that holds the `gpu` endpoint under the kernel is tools/web-kernel/gpu, and it hands every call and every queue's doorbell here (`handle`), as a driver hands them to its hardware.
// It answers the same requests as payloads/gpu (crates/sys `gpu`, crates/gpuq): a queue opened in the client's block, kernels loaded, jobs taken from the queue's ring at the client's doorbell and their results written back.
// A kernel is the page's form of one (crates/valhall ssa/wgsl.rs): three words in the client's block naming a shader the build wrote under its key.
// A browser's GPU reads no memory of the page's, so each window of GPU addresses a kernel may name is kept as a GPU buffer (`Mirror`) and sent, before a job, what the processes said they wrote since (crates/sys gpu `wrote`).
// With `check` in the page's address the whole of a client's block is compared a job as well (`Comparers`), and every byte that changed with no word of it is said, by its place in the block, and sent all the same: how a write site that names nothing is found.

// The ring (crates/gpuq lib.rs): the header's words and a record's, by u64 index; a record's bytes; the header's.
const SUBMIT = 0, DONE = 8, ENDED = 9;
const KERNEL = 0, GRID = 1, RESOURCES = 2, UNIFORMS = 8, STATUS = 72, STARTED = 73, ENDED_AT = 74, SUBMITTED = 75, SEEN = 76;
const HEADER = 1 << 12, RECORD = 1 << 10;
const TOP = 1n << 63n;
const S_DONE = 0n, S_FAILED = 2n, S_REFUSED = 7n;
// "fwgs", the mark of the page's form of a kernel.
const MARK = 0x73677766n;
// A frame of the kernel's pool (kernel/src/frames.rs `FRAME`), what a stamp counts a region's frames by.
const FRAME = 1 << 21;
// Where a client's block and the display's phases lie in GPU addresses (crates/sys gpu `ARENA_VA`, `PHASES_VA`): the low word and the high.
const ARENA = [0x80000000, 0], PHASES = [0, 2];
// And the apps' surfaces (crates/sys gpu `SURFACES_VA` plus `SURFACES_WINDOW` less `SURFACES_PA`): slot k a surface's bytes times k from here.
const SURFACES = [0, 0x50];
// And the squares (crates/squares `GPU_BASE`, 2^42): a square at its place in the squares' window from here (`at`), as the kernel's stamp names it.
const PUCKS = [0, 0x400];
// The job's record as a shader reads it (ssa/wgsl.rs): the windows from word 4, the uniforms from word 32, and after them the constants of a kernel that keeps them out of its text.
const J_WORDS = 32 + 128;
// The most workgroups a dispatch row holds: a browser's limit is 65535 a dimension.
const ROW = 1 << 15;
// What one comparer is dealt at a time, in 32-bit words.
const PIECE = 1 << 18;

// The comparers (diff.js): as many as the machine's cores less two, at most eight and at least one.
class Comparers {
    constructor(base) {
        const n = Math.max(1, Math.min(8, (navigator.hardwareConcurrency ?? 4) - 2));
        this.workers = Array.from({ length: n }, () => new Worker(base + "diff.js"));
        this.waiting = new Map();
        this.next = 0;
        for (const w of this.workers) w.onmessage = ({ data }) => { this.waiting.get(data.id)(data.ranges); this.waiting.delete(data.id); };
    }
    // The words of the memory at `base` in `spans` ([first word, word past the last] pairs, none overlapping another) against `sent`: every range that differed, as [first word, words] pairs, `sent` brought up to date.
    // The spans are cut to pieces of `PIECE` words and dealt round the comparers, so each has about the same to read wherever the spans lie.
    async diff(memory, sent, base, spans) {
        const dealt = this.workers.map(() => []);
        let k = 0;
        for (let s = 0; s < spans.length; s += 2) {
            for (let from = spans[s]; from < spans[s + 1]; from += PIECE) dealt[k++ % dealt.length].push(from, Math.min(from + PIECE, spans[s + 1]));
        }
        const parts = await Promise.all(this.workers.map((w, i) => dealt[i].length === 0 ? [] : new Promise((done) => {
            const id = this.next++;
            this.waiting.set(id, done);
            w.postMessage({ id, memory, sent, base, spans: dealt[i] });
        })));
        return parts.flat();
    }
}

// A range of the page's memory kept on the GPU: a buffer of the same bytes and a copy of what was last sent, so only the words written since are sent again.
class Mirror {
    constructor(device, memory, comparers) {
        this.device = device;
        this.memory = memory;
        this.comparers = comparers;
        this.buffer = device.createBuffer({ size: 4, usage: GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_DST | GPUBufferUsage.COPY_SRC });
        this.base = 0;
        this.bytes = 0;
        this.sent = new SharedArrayBuffer(0);
    }
    // The memory under it was cleared: the next `fit` makes its buffer and its copy anew.
    forget() {
        this.base = 0;
        this.bytes = 0;
    }
    // The range it mirrors: a new buffer when it moved or grew, all zero as a new copy is.
    fit(base, bytes) {
        if (base === this.base && bytes === this.bytes) return;
        this.buffer.destroy();
        this.buffer = this.device.createBuffer({ size: Math.max(bytes, 4), usage: GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_DST | GPUBufferUsage.COPY_SRC });
        this.base = base;
        this.bytes = bytes;
        // The copy a compare is made against, made at the first compare (`sync`); and the new buffer holds nothing yet, so the next job sends the range whole (`fresh`).
        this.sent = null;
        this.fresh = true;
    }
    // The words at these [address, bytes] pairs compared against what was last sent and the ones that differ sent, each pair cut to this mirror's range and widened to whole words: the bytes sent.
    // A process names what a job may read, which is often far more than it changed (a whole layer's rows for a few circles moved), and a browser's write of 32 MiB costs more than every comparer reading it.
    async named(pairs) {
        const cut = [];
        for (let i = 0; i < pairs.length; i += 2) {
            const from = Math.max(pairs[i], this.base) - this.base >>> 2, to = Math.min(pairs[i] + pairs[i + 1], this.base + this.bytes) - this.base + 3 >>> 2;
            if (from < to) cut.push([from, to]);
        }
        // Joined where they meet, so no word is two comparers' at once.
        cut.sort((a, b) => a[0] - b[0]);
        const spans = [];
        for (const [from, to] of cut) {
            if (spans.length && from <= spans.at(-1)) spans[spans.length - 1] = Math.max(spans.at(-1), to);
            else spans.push(from, to);
        }
        return this.send(await this.comparers.diff(this.memory, this.sent, this.base, spans));
    }
    // These ranges of the copy, as the comparers answer them, sent to the GPU: the bytes sent.
    send(ranges) {
        let total = 0;
        for (let r = 0; r < ranges.length; r += 2) {
            // A copy out of the shared bytes: a browser's write takes none everywhere.
            this.device.queue.writeBuffer(this.buffer, ranges[r] * 4, new Uint32Array(this.sent, ranges[r] * 4, ranges[r + 1]).slice());
            total += ranges[r + 1] * 4;
        }
        return total;
    }
    // The words at these [address, bytes] pairs sent as they stand, compared with nothing: for a range the GPU writes too, where the copy of what was last sent says nothing of what the GPU holds now.
    whole(pairs) {
        for (let i = 0; i < pairs.length; i += 2) {
            const from = Math.max(pairs[i], this.base) - this.base >>> 2, to = Math.min(pairs[i] + pairs[i + 1], this.base + this.bytes) - this.base + 3 >>> 2;
            if (from < to) this.device.queue.writeBuffer(this.buffer, from * 4, new Uint32Array(this.memory.buffer, this.base + from * 4, to - from).slice());
        }
    }
    // The GPU's copy read back whole into the page's memory and into the copy compares are made against, so what a job wrote is a process's to read and is not sent again.
    // With an address and a count of bytes (both whole words, as a square's frames are), that part of it alone; nothing of a part that lies outside it.
    async back(addr = this.base, bytes = this.bytes) {
        const from = addr - this.base;
        if (from < 0 || from + bytes > this.bytes || bytes === 0) return;
        const out = this.device.createBuffer({ size: bytes, usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ });
        const encoder = this.device.createCommandEncoder();
        encoder.copyBufferToBuffer(this.buffer, from, out, 0, bytes);
        this.device.queue.submit([encoder.finish()]);
        await out.mapAsync(GPUMapMode.READ);
        const got = new Uint8Array(out.getMappedRange());
        new Uint8Array(this.memory.buffer, addr, bytes).set(got);
        if (this.sent) new Uint8Array(this.sent, from, bytes).set(got);
        out.destroy();
    }
    // Every word the processes changed since the last call, sent: the ranges sent, as [first word, words] pairs.
    async sync() {
        this.fresh = false;
        this.sent ??= new SharedArrayBuffer(this.bytes);
        const ranges = await this.comparers.diff(this.memory, this.sent, this.base, [0, this.bytes >>> 2]);
        this.last = this.send(ranges);
        return ranges;
    }
}

const PRESENT = `
@group(0) @binding(0) var<storage, read> P: array<u32>;
// [the frame's first word, the glass's width, its height, bit 0 the panel lit, bit 1 its pixels ten bits a channel, and from bit 8 the rim's width].
@group(0) @binding(1) var<uniform> V: vec4<u32>;
@vertex fn v(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32((i << 1u) & 2u) * 2.0 - 1.0, 1.0 - f32(i & 2u) * 2.0, 0.0, 1.0);
}
// The device from the front: the glass in a rim of its body. The body is fluor's walk of the glass's own corners a rim larger (tools/web-kernel/body): B holds its edge's coverage, its hairline's α and the glass's own edge's coverage a pixel.
// A pixel of the glass's box outside the glass's own curve is the body's: the display masks it black, as a panel's dead corner is, and here the rubber shows round the sapphire's corner instead.
// Front to back: the hairline, the body's fill under it, both held to the coverage; outside the body nothing, and the page shows.
// A pixel as the display packs it for the panel (payloads/display main.rs \`pack10\`): blue from bit 22, green from 12, red from 2, ten bits each.
@group(0) @binding(2) var B: texture_2d<f32>;
@fragment fn f(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let rim = f32(V.w >> 8u);
    let glass = vec2<f32>(f32(V.y), f32(V.z));
    let g = p.xy - rim;
    let e = textureLoad(B, vec2<u32>(p.xy), 0);
    // The body's two greys as the panel's codes: the old page's fill and hairline (tools/web-deck web.rs BODY_GREY, BODY_LINE; g2t codes 1024 and 3072 of 65536, squared for light, to the panel's power of 1 over 2.185).
    let line = vec4<f32>(vec3<f32>(0.061), 1.0) * e.g;
    var colour = line + vec4<f32>(vec3<f32>(0.022), 1.0) * (1.0 - line.a);
    if (g.x >= 0.0 && g.y >= 0.0 && g.x < glass.x && g.y < glass.y && e.b > 0.0) {
        colour = vec4<f32>(0.0, 0.0, 0.0, 1.0);
        if ((V.w & 1u) == 1u) {
            let w = P[V.x + u32(g.y) * V.y + u32(g.x)];
            // The display is asked for its brightest on a page (kernel/src/demo.rs boot), and its brightest white is half its panel's peak light (payloads/display panel.rs \`brightness_f\`: one stop under), the panel's light a power of 2.185 of its code.
            // So the code is scaled until that white is the screen's own (1), and what the display puts above white goes above 1, which a screen with the room shows and any other cuts off (the canvas's extended range).
            colour = vec4<f32>(vec3<f32>(f32((w >> 2u) & 1023u), f32((w >> 12u) & 1023u), f32(w >> 22u)) * (pow(2.0, 1.0 / 2.185) / 1023.0), 1.0);
            // The kernel's own painting before the display's first frame (its boot ring): eight bits a channel, red highest.
            if ((V.w & 2u) == 0u) {
                colour = vec4<f32>(vec3<f32>(f32((w >> 16u) & 255u), f32((w >> 8u) & 255u), f32(w & 255u)) / 255.0, 1.0);
            }
        }
    }
    return colour * e.r;
}`;

// The kernel's stamp ahead of a request on `gpu` (kernel/src/process.rs `gpu_stamp`, crates/sys gpu `Stamp`): the caller's epoch, every GPU-reachable region it holds, the display's phases when the caller is the display, and the caller's own bytes after.
function stamped(m) {
    const v = new DataView(m.buffer, m.byteOffset, m.byteLength);
    const word = (at) => Number(v.getBigUint64(at, true));
    const flags = m[8], regions = [];
    let at = 10;
    for (let i = 0; i < m[9]; i++, at += 16) regions.push({ base: word(at), bytes: word(at + 8) });
    // Bit 2: each region's frames follow, eight bytes a frame, which a page has no use for (an address is its place).
    if (flags & 4) at += 8 * regions.reduce((n, r) => n + Math.floor(r.bytes / FRAME), 0);
    let phases = null, pucks = null, mine = [];
    // A squares' section (process.rs `square_section`, crates/squares `View`): [its number u64][q u32][q × (id u64, at u64, frames u32, resizes u32)], then every square's frames, eight bytes each, which a page has no use for.
    const section = () => {
        const q = v.getUint32(at + 8, true), list = [];
        let frames = 0;
        for (let j = 0; j < q; j++) {
            const h = at + 12 + 24 * j;
            list.push({ id: v.getBigUint64(h, true), at: word(h + 8), frames: v.getUint32(h + 16, true), resizes: v.getUint32(h + 20, true) });
            frames += list[j].frames;
        }
        at += 12 + 24 * q + 8 * frames;
        return list;
    };
    // Bit 3, the display's view: [0][its number u64][the phases' base u64][their bytes u64][m][m × (slot, generation)][m × a surface's frames].
    if (flags & 8) {
        phases = { base: word(at + 9), bytes: word(at + 17) };
        at += 26 + m[at + 25] * (2 + 8 * 16);
        // Bit 6, the squares it named that live: a section.
        pucks = flags & 64 ? section() : [];
    }
    // Bit 7, the caller's own squares, which its jobs write: a section, last.
    if (flags & 128) mine = section();
    return { epoch: v.getBigUint64(0, true), regions, phases, pucks, mine, own: m.subarray(at) };
}

// The GPU over the page's own kernel instance `k` (os.js) and the one memory, its shaders under `base`.
// `handle(kind, at)`: a word from the GPU service's program (tools/web-kernel/gpu main.rs `page_gpu`).
// `show(address, width, height, ten)`: the frame at that address of the page's memory (in the phases or the display's own buffer) drawn on `canvas`; `ten` when its pixels are the panel's ten bits a channel, else eight.
// `rim` and `body`: the device's body round the glass (`presenter`).
export async function gpu(k, memory, { base, canvas, say, rim = 0, body }) {
    const adapter = await navigator.gpu?.requestAdapter();
    if (!adapter) throw new Error("this browser gives no WebGPU adapter");
    const device = await adapter.requestDevice({ requiredLimits: { maxBufferSize: adapter.limits.maxBufferSize, maxStorageBufferBindingSize: adapter.limits.maxStorageBufferBindingSize } });
    device.onuncapturederror = (e) => say("gpu: " + e.error.message);
    say("gpu: the browser's adapter: " + [adapter.info.vendor, adapter.info.architecture, adapter.info.description].filter(Boolean).join(", ") + (adapter.info.isFallbackAdapter ? " (a software one)" : ""));
    const os = { now: () => k.now() };
    // The windows of the memory a job may name (kernel/src/page/cores.rs `window`): the GPU blocks', the display's phases, the apps' surfaces, the display's own buffer.
    const W = (i) => k.window(i) >>> 0;
    const GPUB = [W(0), W(1)], SURF = { base: W(4), bytes: 4 * W(8) }, FB = { base: W(6), bytes: W(7) - W(6) }, PUCK = { base: W(9), bytes: W(10) - W(9) };
    // What processes said they wrote since the last asking (cores.rs `wrote_take`): [address, bytes] pairs, oldest first; `apart` 1 the ranges named apart instead.
    const TAKE = 1 << 12, taken = k.page_list() >>> 0;
    // What was named and not yet compared, and the pairs of it that lie in one mirror's range, taken out: each client's block has its own copy on the GPU, and a job compares only its own.
    const owed = [];
    const take = (mirror) => {
        const mine = [];
        for (let i = 0; i < owed.length;) {
            if (owed[i] + owed[i + 1] > mirror.base && owed[i] < mirror.base + mirror.bytes) mine.push(...owed.splice(i, 2));
            else i += 2;
        }
        return mine;
    };
    const wrote = (apart = 0) => {
        const all = [];
        for (let n; (n = k.wrote_take(taken, TAKE, apart)) > 0;) all.push(...new Uint32Array(memory.buffer, taken, 2 * n));
        return all;
    };
    const words = (addr, n) => new BigUint64Array(memory.buffer, addr, n);
    const comparers = new Comparers(base);
    const glass = new Mirror(device, memory, comparers);
    const apps = new Mirror(device, memory, comparers);
    // The squares: those the display's stamp last named, each at its place with the frames it holds, and their copy, as far as the last frame any job may name.
    const squares = new Mirror(device, memory, comparers);
    let pucks = [];
    // And each client's own squares as its last stamp named them (`mine`): a job reaches the display's and every client's, since the copy is one.
    const everySquare = () => [...pucks, ...[...clients.values()].flatMap((c) => c.mine)];
    // The display's phases as its stamp last named them, and the display's own buffer's copy; `life` is one kernel's, the page starting again for another.
    let phases = { base: W(2), bytes: 0 };
    const others = [{ region: FB, mirror: new Mirror(device, memory, comparers) }], life = 0;
    // The display said its phases are the GPU's to write and no process's (crates/sys gpu `OP_CACHED`, `CACHED_PHASES`): then nothing of them is compared, the GPU's copy being the only one written.
    let phasesCached = false;
    const check = location.hash.includes("check"), times = location.hash.includes("times");
    // What processes named apart (crates/sys gpu `apart`): sent when a job is about to read it, so the check leaves it out.
    const apart = [];
    // The check's findings: bytes that changed unnamed, by the 64 KiB of the block they lie in, each place said once.
    const missed = new Set();
    const unnamed = (block, pairs, ranges) => {
        // The named ranges as word spans of the block, in order.
        const spans = [];
        for (let i = 0; i < pairs.length; i += 2) spans.push([(pairs[i] - block.base) >> 2, (pairs[i] + pairs[i + 1] - block.base + 3) >> 2]);
        spans.sort((a, b) => a[0] - b[0]);
        for (let r = 0; r < ranges.length; r += 2) {
            let at = ranges[r];
            const end = at + ranges[r + 1];
            for (const [a, b] of spans) {
                if (b <= at) continue;
                if (a >= end) break;
                if (a > at) miss(at, a);
                at = Math.max(at, b);
            }
            if (at < end) miss(at, end);
        }
    };
    const miss = (from, to) => {
        for (let place = from >>> 14; place <= (to - 1) >>> 14; place++) {
            if (missed.has(place)) continue;
            missed.add(place);
            say("gpu: check: the block changed at G#" + (place << 16 >>> 0).toString(16).toUpperCase() + " (" + (place / 16).toFixed(2) + " MiB in; words " + from + " to " + to + ") and no process said it wrote there");
        }
    };
    const none = [0, 1].map(() => device.createBuffer({ size: 4, usage: GPUBufferUsage.STORAGE }));
    const layout = device.createBindGroupLayout({
        entries: [0, 1, 2, 3, 4].map((binding) => ({ binding, visibility: GPUShaderStage.COMPUTE, buffer: { type: binding === 0 ? "read-only-storage" : "storage" } })),
    });
    const pipelineLayout = device.createPipelineLayout({ bindGroupLayouts: [layout] });
    let clients = new Map();
    const said = new Set();
    const once = (line) => { if (!said.has(line)) { said.add(line); say(line); } };

    // One job of client `c`'s queue, number `n`: its status.
    const run = async (c, n) => {
        if (c.life !== life) return S_REFUSED;
        const rec = words(c.ring + HEADER + RECORD * Number(n & BigInt(c.depth - 1)), 80);
        const head = rec[KERNEL];
        const kernel = c.kernels[Number(head & 0xFFFFFFFFn)];
        const uniforms = Number((head & ~TOP) >> 32n);
        const gx = Number(rec[GRID] & 0xFFFFFFFFn), gy = Number(rec[GRID] >> 32n);
        if (!kernel || uniforms > 64) return S_REFUSED;
        // Said: a queue's first four jobs, and each kernel's first.
        const first = !kernel.ran;
        kernel.ran = true;
        if (c.jobs < 4 || first || location.hash.includes("jobs")) say("gpu: job " + n + ": kernel " + Number(head & 0xFFFFFFFFn) + ", " + gx + " by " + gy + " workgroups of " + (1 << kernel.wg) + ", " + uniforms + " uniforms");
        return job(c, kernel, gx, gy, Array.from({ length: uniforms }, (_, u) => rec[UNIFORMS + u]), head & TOP ? rec[RESOURCES] : 0n);
    };

    // A kernel run for client `c` over `gx` by `gy` workgroups with these uniforms, and its resource table's word (0: none): its status. A queue's job, or a run by a call.
    // `whole`: the block compared whole first, for a caller that names nothing it wrote (a run by a call).
    const job = async (c, kernel, gx, gy, uniforms, resources, whole = false) => {
        const block = c.block, arena = c.arena;
        const groups = gx * gy;
        if (groups === 0) return S_REFUSED;
        if (kernel.barred && groups > 65535) {
            once("gpu: a job of " + groups + " workgroups for a kernel with a barrier, which the page runs in one row of at most 65535: refused");
            return S_REFUSED;
        }
        const row = kernel.barred ? groups : Math.min(groups, ROW);
        const j = new Uint32Array(J_WORDS + (kernel.consts ? kernel.consts.length : 0));
        if (kernel.consts) j.set(kernel.consts, J_WORDS);
        j[0] = groups << kernel.wg;
        j[1] = row << kernel.wg;
        j[2] = Number(resources & 0xFFFFFFFFn);
        j[3] = Number(resources >> 32n);
        const p = phases;
        const sf = SURF;
        // The squares' window reaches as far as the last frame of the last square named, which is all a job may read or write of it.
        const reach = everySquare().reduce((n, q) => Math.max(n, q.at + q.frames * FRAME), 0);
        j.set([ARENA[0], ARENA[1], block.bytes, 0, PHASES[0], PHASES[1], p.bytes, 0, SURFACES[0], SURFACES[1], sf.bytes, 0, PUCKS[0], PUCKS[1], reach, 0], 4);
        for (let u = 0; u < uniforms.length; u++) {
            j[32 + 2 * u] = Number(uniforms[u] & 0xFFFFFFFFn);
            j[33 + 2 * u] = Number(uniforms[u] >> 32n);
        }
        arena.fit(block.base, block.bytes);
        glass.fit(p.base, p.bytes);
        const t0 = performance.now();
        owed.push(...wrote());
        const pairs = take(arena);
        let sent;
        if (arena.fresh || whole) {
            // The GPU's copy is new (the block's first job, or the block grew): everything in it sent, whatever was named.
            await arena.sync();
            sent = arena.last;
        } else if (check) {
            // The whole block compared, which sends everything that changed, named or not; what was not named is said.
            // The queue is the page's to read where it lies and no kernel's, so its words count as named.
            apart.push(...wrote(1));
            unnamed(block, [...pairs, ...apart, c.ring, HEADER + RECORD * c.depth], await arena.sync());
            sent = arena.last;
        } else sent = await arena.named(pairs);
        // The apps' surfaces: what the display named of them for this job (payloads/display gpu.rs `compose`).
        apps.fit(sf.base, sf.bytes);
        if (apps.fresh) await apps.sync();
        else sent += await apps.named(take(apps));
        // The squares: what each holder said it wrote (crates/puck rt.rs `show_filled`), or every named square's frames when the copy is new (a square farther out was named), since a new copy holds nothing.
        // A square holds a few frames of the window, so the copy is compared by those and never whole.
        if (reach > 0) {
            squares.fit(PUCK.base, reach);
            const named = take(squares);
            if (squares.fresh) {
                squares.fresh = false;
                squares.sent = new SharedArrayBuffer(reach);
                await squares.named(everySquare().flatMap((q) => [PUCK.base + q.at, q.frames * FRAME]));
            } else sent += await squares.named(named);
        }
        // The phases are the GPU's once the display has said so, but for the rows a process says it wrote (a window's frame the display composed itself: payloads/display main.rs `publish_app_mask`); before that they are compared whole.
        if (!phasesCached) await glass.sync();
        else glass.whole(take(glass));
        c.sync = [performance.now() - t0, sent];
        const record = device.createBuffer({ size: j.byteLength, usage: GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_DST });
        device.queue.writeBuffer(record, 0, j);
        const bound = device.createBindGroup({ layout, entries: [record, arena.buffer, glass.buffer, apps.buffer, reach > 0 ? squares.buffer : none[1]].map((buffer, binding) => ({ binding, resource: { buffer } })) });
        const encoder = device.createCommandEncoder();
        const pass = encoder.beginComputePass();
        pass.setPipeline(kernel.pipeline);
        pass.setBindGroup(0, bound);
        pass.dispatchWorkgroups(row, Math.ceil(groups / row));
        pass.end();
        device.pushErrorScope("validation");
        const t1 = performance.now();
        device.queue.submit([encoder.finish()]);
        const [error] = await Promise.all([device.popErrorScope(), device.queue.onSubmittedWorkDone()]);
        c.ran = performance.now() - t1;
        record.destroy();
        if (error) {
            once("gpu: a job failed: " + error.message);
            return S_FAILED;
        }
        return S_DONE;
    };

    // The client's jobs from the last one ended to the last one submitted, in order, each one's result written and its client woken.
    const pump = async (c) => {
        if (c.pumping) return;
        c.pumping = true;
        const head = words(c.ring, 16);
        for (;;) {
            const n = c.done;
            if (n >= (Atomics.load(head, SUBMIT) & ~TOP)) break;
            const rec = words(c.ring + HEADER + RECORD * Number(n & BigInt(c.depth - 1)), 80);
            const t0 = BigInt.asUintN(64, os.now());
            const status = await run(c, n);
            // The kernel this job was for is gone (a power off while the GPU worked): its queue is not there to write.
            if (c.life !== life) return;
            const t1 = BigInt.asUintN(64, os.now());
            rec[STARTED] = t0;
            rec[ENDED_AT] = t1;
            rec[SUBMITTED] = t0;
            rec[SEEN] = t1;
            rec[STATUS] = status;
            c.done = n + 1n;
            // The first jobs' times said, a browser's GPU being whatever the machine has.
            if (c.jobs++ < 4 || status !== S_DONE) say("gpu: job " + n + " ended with status " + status + " after " + Number(t1 - t0) / 1000 + " ms, " + c.sync[0].toFixed(1) + " of them bringing the GPU's copy of the block up to date (" + (c.sync[1] >> 10) + " KiB sent" + (check ? ", the whole block compared" : "") + ")");
            // `#times`: what the queue's jobs took, said every 32 of them: the whole of a job, the part bringing the GPU's copies up to date with the bytes sent, and the part from the submit to the GPU's word that it is done.
            if (times) {
                const t = c.times ??= [0, 0, 0, 0, 0];
                t[0]++; t[1] += Number(t1 - t0) / 1000; t[2] += c.sync[0]; t[3] += c.sync[1]; t[4] += c.ran ?? 0;
                if (t[0] === 32) {
                    say("gpu: times: 32 jobs, " + (t[1] / 32).toFixed(2) + " ms a job: " + (t[2] / 32).toFixed(2) + " ms sending " + (t[3] / 32 >> 10) + " KiB, " + (t[4] / 32).toFixed(2) + " ms the GPU");
                    c.times = null;
                }
            }
            Atomics.store(head, DONE, c.done);
            k.wake_word(c.ring + DONE * 8);
        }
        c.pumping = false;
    };

    // The kernel whose page form lies at `at` of client `c`'s block, compiled for the browser's GPU: null, and said, when it is refused.
    // Its shader is the one the program handed the kernel under its key (a kernel compiled as the program runs: kernel/src/page/cores.rs `shader_at`), else the file its build wrote under that key. One compile a key.
    const compiled = new Map();
    const compile = async (c, at) => {
        const [w0, key, w2] = words(c.block.base + at, 3);
        if ((w0 & 0xFFFFFFFFn) !== MARK) {
            say("gpu: a kernel that is not in the page's form (Valhall words, which no browser's GPU runs): refused");
            return null;
        }
        const name = key.toString(16).toUpperCase().padStart(16, "0");
        let pipeline = compiled.get(key);
        if (!pipeline) {
            try {
                const t0 = performance.now();
                const [text, bytes] = [k.shader_at(key) >>> 0, k.shader_len(key) >>> 0];
                const code = bytes ? new TextDecoder().decode(new Uint8Array(memory.buffer, text, bytes).slice()) : await (await fetch(base + "kernels/" + name + ".wgsl")).text();
                if (bytes) k.shader_drop(key);
                const module = device.createShaderModule({ code });
                pipeline = await device.createComputePipelineAsync({ layout: pipelineLayout, compute: { module, entryPoint: "main" } });
                compiled.set(key, pipeline);
                if (compiled.size <= 16) say("gpu: kernel " + name + " compiled for the browser's GPU in " + Math.round(performance.now() - t0) + " ms");
            } catch (e) {
                say("gpu: kernel " + name + " refused: " + e.message);
                return null;
            }
        }
        // Constants kept out of the shader's text (valhall ssa/wgsl.rs `loose`, bit 33): their count in the form's fourth word and their values after it, read now, since the same shader serves the program's next kernel with other values.
        const loose = (w2 >> 33n & 1n) === 1n;
        const consts = loose ? new Uint32Array(memory.buffer, c.block.base + at + 32, Number(words(c.block.base + at + 24, 1)[0])).slice() : null;
        return { pipeline, wg: Number(w0 >> 32n), barred: (w2 >> 32n & 1n) === 1n, consts };
    };

    const load = async (c, at, answer) => {
        const kernel = await compile(c, at);
        if (c.life !== life) return;
        if (!kernel) return answer(new Uint8Array([1]));
        const handle = c.kernels.push(kernel) - 1;
        answer(new Uint8Array([0, handle & 255, handle >> 8 & 255, handle >> 16 & 255, handle >>> 24, 8]));
    };

    // A run by a call (crates/gpuq request `run_head`): the kernel at a place in the client's block compiled, run over its grid with the uniforms the request carries, and the whole block read back into the page's memory, since the caller reads what its kernel wrote; its reply the status and the run's microseconds.
    const called = async (c, m, answer) => {
        const v = new DataView(m.buffer, m.byteOffset, m.byteLength);
        const n = m[27];
        const kernel = m.length >= 28 + 8 * n ? await compile(c, Number(v.getBigUint64(3, true))) : null;
        if (c.life !== life) return;
        if (!kernel) return answer(new Uint8Array([1]));
        const t0 = performance.now();
        const status = await job(c, kernel, v.getUint32(19, true), v.getUint32(23, true), Array.from({ length: n }, (_, u) => v.getBigUint64(28 + 8 * u, true)), 0n, true);
        if (c.life !== life) return;
        if (status !== S_DONE) return answer(new Uint8Array([1]));
        await c.arena.back();
        // Its own squares too (a key's picture, drawn into the map's square by this job): read back, so the page's memory holds what the job wrote and a new copy is sent it whole.
        for (const q of c.mine) await squares.back(PUCK.base + q.at, q.frames * FRAME);
        if (c.life !== life) return;
        const us = Math.round((performance.now() - t0) * 1000);
        answer(new Uint8Array([0, us & 255, us >> 8 & 255, us >> 16 & 255, us >>> 24]));
    };

    // A call (kind 0, its request at `at`: the message's address and length, the reply's address and room, the answer word), a queue's doorbell (1, its ring at `at`), or a queue's client gone (2).
    const handle = (kind, at) => {
        if (kind !== 0) {
            const c = [...clients.values()].find((c) => c.ring === at);
            if (c && kind === 1) pump(c);
            if (c && kind === 2) c.ring = 0;
            return;
        }
        const request = words(at, 5);
        const [message, length, to, room] = [0, 1, 2, 3].map((i) => Number(request[i]));
        let watch = 0;
        const reply = (bytes) => {
            // WHY the cut: the room is the program's (tools/web-kernel/gpu `REPLY`), which holds the longest answer a request can ask for.
            const n = Math.min(bytes.length, room);
            new Uint8Array(memory.buffer, to, n).set(bytes.subarray(0, n));
            Atomics.store(request, 4, 1n | BigInt(n) << 8n | BigInt(watch) << 32n);
            k.wake_word(at + 32);
        };
        const s = stamped(new Uint8Array(memory.buffer, message, length).slice());
        const block = s.regions.find((r) => r.base >= GPUB[0] && r.base < GPUB[1]);
        if (!block) {
            once("gpu: a call from a process that holds no GPU block: refused");
            return reply(new Uint8Array([1]));
        }
        if (s.phases) phases = s.phases;
        if (s.pucks) pucks = s.pucks;
        const m = s.own;
        let c = clients.get(s.epoch);
        if (!c) clients.set(s.epoch, c = { life, block, arena: new Mirror(device, memory, comparers), kernels: [], ring: 0, depth: 1, done: 0n, pumping: false, jobs: 0, mine: [] });
        c.mine = s.mine;
        // The block as this stamp has it: it grows in place as its holder asks.
        c.block = block;
        const u32 = (i) => new DataView(m.buffer, m.byteOffset, m.byteLength).getUint32(i, true);
        switch (m[0]) {
            // The queue opened at a place in the block, 2^depth jobs deep (crates/gpuq `Ring::open`): the jobs from its submitted count on are the ones served, and the program watches its doorbell from the answer on.
            case 3: {
                c.ring = block.base + u32(1);
                c.depth = 1 << m[5];
                const head = words(c.ring, 16);
                const n = Atomics.load(head, SUBMIT) & ~TOP;
                Atomics.store(head, SUBMIT, n);
                Atomics.store(head, ENDED, 0n);
                Atomics.store(head, DONE, n);
                c.done = n;
                watch = c.ring;
                return reply(new Uint8Array([0]));
            }
            // A kernel loaded (crates/gpuq request `OP_KERNEL`): its place in the block from byte 3.
            case 9:
                return load(c, u32(3), reply);
            // A run by a call.
            case 10:
                return called(c, m, reply);
            // The view named, or the memory told again: taken. The display's answer names every square of its view as the page reads it (crates/squares `mapped_write`): [0][the camera, none][q u32][q × (id u64, resizes u32, at u64)], which are the stamp's own, an address being its place here.
            case 5: {
                if (!s.pucks) return reply(new Uint8Array([0, 0]));
                const r = new Uint8Array(6 + 20 * s.pucks.length), rv = new DataView(r.buffer);
                rv.setUint32(2, s.pucks.length, true);
                s.pucks.forEach((q, j) => {
                    rv.setBigUint64(6 + 20 * j, q.id, true);
                    rv.setUint32(14 + 20 * j, q.resizes, true);
                    rv.setBigUint64(18 + 20 * j, BigInt(q.at), true);
                });
                return reply(r);
            }
            // What is cached on the GPU declared: the phases' flag kept.
            case 8:
                phasesCached = (m[1] & 1) === 1;
                return reply(new Uint8Array([0]));
            // The queue closed, the client's standing given up, a kernel let go: taken, and nothing to do for a browser's GPU.
            case 4: case 7: case 11:
                return reply(new Uint8Array([0]));
            default:
                once("gpu: request " + m[0] + " is not answered yet");
                return reply(new Uint8Array([1]));
        }
    };

    // The glass: the frame at an address, drawn on the canvas.
    const draw = presenter(device, canvas, { rim, body });
    const service = {
        device,
        handle,
        // The GPU's copies, for whoever looks into them from the page's console.
        mirrors: { glass, apps, blocks: () => [...clients.values()].map((c) => c.arena) },
        jobs: () => [...clients.values()].reduce((n, c) => n + c.jobs, 0),
        // The device with its glass dark: before it is powered, and after the killswitch.
        dark: (width, height, edge = rim) => { shown = ++shows; draw(null, 0, width, height, true, edge); },
        show(address, width, height, ten = true) {
            const p = phases;
            let mirror = null, at = 0;
            if (address >= p.base && address < p.base + p.bytes) {
                glass.fit(p.base, p.bytes);
                [mirror, at] = [glass, address - p.base];
            }
            for (const o of others) {
                const r = o.region;
                if (address >= r.base && address < r.base + r.bytes) {
                    o.mirror.fit(r.base, r.bytes);
                    [mirror, at] = [o.mirror, address - r.base];
                }
            }
            if (!mirror) return once("gpu: the layer's address " + address.toString(16) + " is in no region the page shows");
            // A layer some process writes is brought up to date first, the frame drawn once it is; the phases while they are the GPU's alone are drawn as they stand.
            // A frame that waits for its layer's copy is dropped if the kernel has gone or a frame asked after it is on the glass already: never an older one over a newer.
            const now = life, mine = ++shows;
            // The rows of the phases a process wrote itself since the last frame or job, sent before this one is drawn.
            if (mirror === glass && phasesCached) {
                owed.push(...wrote());
                glass.whole(take(glass));
            }
            if (mirror !== glass || !phasesCached) return mirror.sync().then(() => {
                if (now !== life || mine < shown) return;
                shown = mine;
                draw(mirror.buffer, at, width, height, ten);
            });
            shown = mine;
            draw(mirror.buffer, at, width, height, ten);
        },
    };
    let shows = 0, shown = 0;
    return service;
}

// The device drawn on `canvas` by `device`: what comes back draws the frame at byte `at` of `buffer` on its glass, or the glass dark with no buffer, `rim` pixels of body on every side.
// `body(width, height, rim)`: the body for that glass, four bytes a pixel (tools/web-kernel/body); with none every pixel is glass, whole.
export function presenter(device, canvas, { rim = 0, body }) {
    const context = canvas.getContext("webgpu");
    // Sixteen-bit floats in the extended range, so light above the screen's white is kept for a screen that shows it; Display P3, the nearest a browser has to the panel's own primaries.
    const format = "rgba16float";
    context.configure({ device, format, alphaMode: "premultiplied", colorSpace: "display-p3", toneMapping: { mode: "extended" } });
    const module = device.createShaderModule({ code: PRESENT });
    const present = device.createRenderPipeline({ layout: "auto", vertex: { module, entryPoint: "v" }, fragment: { module, entryPoint: "f", targets: [{ format }] } });
    const view = device.createBuffer({ size: 16, usage: GPUBufferUsage.UNIFORM | GPUBufferUsage.COPY_DST });
    // What a dark glass reads: nothing, and the pass binds something.
    const none = device.createBuffer({ size: 4, usage: GPUBufferUsage.STORAGE });
    let bodied = null, size = [0, 0];
    // `edge`: the rim for this frame, where the device is drawn at another size than it was made for (unpowered, in a window that changed).
    return (buffer, at, width, height, ten = true, edge = rim) => {
        const [cw, ch] = [width + 2 * edge, height + 2 * edge];
        if (!bodied || size[0] !== cw || size[1] !== ch) {
            if (canvas.width !== cw || canvas.height !== ch) [canvas.width, canvas.height] = [cw, ch];
            // The body for this glass, walked once a size.
            const px = body ? body(width, height, edge) : new Uint8Array(cw * ch * 4).fill(255);
            bodied?.destroy();
            bodied = device.createTexture({ size: [cw, ch], format: "rgba8unorm", usage: GPUTextureUsage.TEXTURE_BINDING | GPUTextureUsage.COPY_DST });
            device.queue.writeTexture({ texture: bodied }, px, { bytesPerRow: cw * 4 }, [cw, ch]);
            size = [cw, ch];
        }
        device.queue.writeBuffer(view, 0, new Uint32Array([at >>> 2, width, height, edge << 8 | (ten ? 2 : 0) | (buffer ? 1 : 0)]));
        const bound = device.createBindGroup({ layout: present.getBindGroupLayout(0), entries: [{ binding: 0, resource: { buffer: buffer ?? none } }, { binding: 1, resource: { buffer: view } }, { binding: 2, resource: bodied.createView() }] });
        const encoder = device.createCommandEncoder();
        const pass = encoder.beginRenderPass({ colorAttachments: [{ view: context.getCurrentTexture().createView(), loadOp: "clear", storeOp: "store" }] });
        pass.setPipeline(present);
        pass.setBindGroup(0, bound);
        pass.draw(3);
        pass.end();
        device.queue.submit([encoder.finish()]);
    };
}

// The device unpowered, drawn by a GPU device of the page's own, before any kernel has one: `dark(width, height, rim)` draws it with its glass dark, `end()` lets the GPU device go.
export async function face(canvas, { body }) {
    const adapter = await navigator.gpu?.requestAdapter();
    if (!adapter) throw new Error("this browser gives no WebGPU adapter");
    const device = await adapter.requestDevice();
    const draw = presenter(device, canvas, { body });
    return { dark: (width, height, edge) => draw(null, 0, width, height, true, edge), end: () => device.destroy() };
}
