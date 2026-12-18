// The page's side of the kernel (tools/web-kernel): it makes the one memory, loads the kernel and the payloads' modules, gives each thread its worker, and prints the console.
// Everything a payload asks is answered in the kernel's module (src/lib.rs); this file is the hardware under it.
import { plan } from "./plan.js";

// A module's memory import as its bytes declare it: the pages it needs, which is where its image ends.
function pagesOf(bytes) {
    const b = new Uint8Array(bytes);
    let i = 8;
    const leb = () => {
        let r = 0, s = 0;
        for (;;) {
            const c = b[i++];
            r += (c & 127) * 2 ** s;
            s += 7;
            if (c < 128) return r;
        }
    };
    while (i < b.length) {
        const id = b[i++];
        const size = leb();
        const end = size + i;
        if (id === 2) {
            for (let n = leb(); n > 0; n--) {
                // The module's name and the field's, skipped (the length read first: `i += leb()` would add to the place before the length).
                for (let names = 0; names < 2; names++) { const len = leb(); i += len; }
                const kind = b[i++];
                if (kind === 0) leb();
                else if (kind === 1) { i++; const f = b[i++]; leb(); if (f & 1) leb(); }
                else if (kind === 3) i += 2;
                else if (kind === 2) { i++; return leb(); }
            }
        }
        i = end;
    }
    throw new Error("the module imports no memory");
}

// A worker's stack in the kernel's part of the memory.
const STACK = 1 << 17;
// What a grant names (src/lib.rs `T_ENDPOINT`, `T_REGION`, `T_DEVICE`, `T_LINE`, `T_SWITCH`).
export const ENDPOINT = 2, REGION = 4, DEVICE = 5, LINE = 6, SWITCH = 7, SETTINGS = 8;
// A grant's kind for the page alone: a surface of the process's own, given at its start as the device's kernel gives an app one (src/lib.rs `surface`).
export const SURFACE = 0x100;
export const SEND = 1, RECV = 2;

export async function boot(base, say) {
    // A module fetched and compiled once, whoever asks and however often.
    const loaded = new Map();
    const load = (name) => {
        if (!loaded.has(name)) loaded.set(name, fetch(base + name + ".wasm").then((r) => r.arrayBuffer()).then(async (bytes) => ({ module: await WebAssembly.compile(bytes), end: pagesOf(bytes) * 65536 })));
        return loaded.get(name);
    };
    const kernel = await load("kernel");
    // The whole map from the start: the browser keeps the addresses and gives pages as they are first written.
    // No more is ever asked than the map holds, so the browser keeps addresses for that and not for all a 32-bit memory could be.
    if (!crossOriginIsolated) throw new Error("this page was not served cross-origin isolated, so the browser gives it no shared memory");
    let memory;
    try {
        memory = new WebAssembly.Memory({ initial: plan.pages, maximum: plan.pages, shared: true });
    } catch (e) {
        throw new Error("this browser refused the one memory of " + (plan.pages >> 4) + " MiB that ferros's processes share: " + e.message);
    }
    const none = () => { throw new Error("the page's own instance of the kernel is no process"); };
    const text = (k, n) => new TextDecoder().decode(new Uint8Array(memory.buffer, k, n).slice());
    // The killswitch's two words (src/lib.rs `life`, `running`): the number of the kernel now, and how many threads run.
    const LIFE = 0xF00000 >> 2, RUNNING = LIFE + 1;
    const words = new Int32Array(memory.buffer);
    // Every thread of the kernels before this one has stopped: none is counted running, or the browser's own forced end of a worker has passed.
    // WHY a time at all: a thread deep in a program makes no call to end itself at, and a browser says nothing when it has ended a worker; Chrome ends one by force two seconds after it is asked, so 4096 ms is past that for certain. The wait is on the count's word and ends the moment it reaches nothing.
    const stopped = async () => {
        const until = performance.now() + 4096;
        for (;;) {
            const n = Atomics.load(words, RUNNING), left = until - performance.now();
            if (n === 0 || left <= 0) return;
            if (Atomics.waitAsync) {
                const w = Atomics.waitAsync(words, RUNNING, n, left);
                if (w.async) await w.value;
            } else await new Promise((done) => setTimeout(done, left));
        }
    };
    // The kernel and all it keeps: started here, and started again from nothing at each power on after a killswitch (`cold`).
    const TAKE = 1 << 12;
    let k, procs, marks, served, watched, taken, out, self, answered, calls;
    const start = () => {
        k = new WebAssembly.Instance(kernel.module, {
            env: { memory },
            host: { exit: none, end_thread: none, spawn_thread: none, ring: () => {}, life: () => Atomics.load(words, LIFE), now_us: () => (performance.timeOrigin + performance.now()) * 1000, log: (p, n) => say(text(p, n)) },
        }).exports;
        k.boot(plan.kernel.end, plan.regions.base, plan.regions.end);
        k.__wasm_init_tls(k.kalloc(k.__tls_size.value, k.__tls_align.value));
        procs = new Map();
        // What this kernel has given out, for `cold`: where each region and each process's part begins and the address of the word that holds where it ends.
        marks = [];
        // What the page itself serves: an endpoint's calls by the endpoint's number, a watched word's wakes by its address (src/lib.rs `host::ring`).
        served = new Map();
        watched = new Map();
        taken = k.kalloc(TAKE, 8);
        out = k.kalloc(12, 4);
        // The page's own calls: a thread of the kernel's for them, one call at a time, each answered thru its promise.
        self = k.host_thread();
        answered = null;
        calls = Promise.resolve();
    };
    start();

    // Bytes into the kernel's memory for one call.
    const lend = (bytes, f) => {
        const p = k.kalloc(bytes.length, 1);
        new Uint8Array(memory.buffer, p, bytes.length).set(bytes);
        const r = f(p, bytes.length);
        k.kfree(p, bytes.length, 1);
        return r;
    };
    const named = (name, f) => lend(new TextEncoder().encode(name), f);
    // A region noted for `cold`, once however often it is asked for by name.
    const marked = (region) => {
        const mark = k.region_mark(region) >>> 0;
        if (!marks.some((m) => m[1] === mark)) marks.push([k.region_base(region) >>> 0, mark]);
        return region;
    };

    const rung = (kind, value) => {
        if (kind === 1) return watched.get(value)?.();
        if (kind === 2) {
            const n = k.host_answer(self, taken, TAKE);
            return answered?.(n === 0xFFFFFFFF ? null : new Uint8Array(memory.buffer, taken, n).slice());
        }
        while (k.host_take(value, taken, TAKE, out)) {
            const [len, pid, tid] = new Uint32Array(memory.buffer, out, 3);
            const reply = (bytes) => lend(bytes, (p, n) => k.host_reply(tid, p, n));
            served.get(value)(new Uint8Array(memory.buffer, taken, Math.min(len, TAKE)).slice(), pid, reply);
        }
    };
    const worker = (pid, init) => {
        const w = new Worker(base + "proc.js", { type: "module" });
        const p = procs.get(pid);
        p.workers.push(w);
        w.onmessage = ({ data }) => {
            if (data.log !== undefined) say(data.log);
            else if (data.ring) rung(...data.ring);
            else if (data.thread) worker(data.thread.pid, { ...data.thread, first: false });
            else if (data.exit !== undefined) {
                for (const x of procs.get(data.exit).workers) x.terminate();
                procs.get(data.exit).workers = [];
            }
        };
        w.onerror = (e) => say(p.name + ": worker error: " + e.message);
        w.postMessage({ kmod: kernel.module, memory, pmod: p.module, pid, kstack: k.kalloc(STACK, 16) + STACK, ktls: k.kalloc(k.__tls_size.value, k.__tls_align.value), trace: location.hash.includes("trace"), life: Atomics.load(words, LIFE), ...init });
    };

    return {
        memory,
        // The device's body round a glass `w` by `h` of glass radius `radius`, `rim` wider on every side (src/lib.rs `body`): two bytes a pixel, the edge's coverage and the hairline's α.
        body(w, h, rim, radius) {
            const n = (w + 2 * rim) * (h + 2 * rim) * 2, at = k.kalloc(n, 1);
            k.body(w, h, rim, radius, at);
            const px = new Uint8Array(memory.buffer, at, n).slice();
            k.kfree(at, n, 1);
            return px;
        },
        // The boot ring on a panel `w` wide at `fb` of the memory (src/lib.rs `ring_disc`, `ring_wedge`): the centre disc, and a step's wedge from `from` to `to` of the circle (each a share of 1), the `i`th of `n`.
        ringDisc: (fb, w, reason) => k.ring_disc(fb, w, reason),
        ringWedge: (fb, w, lane, from, to, i, n) => k.ring_wedge(fb, w, lane, Math.floor(from * (1 << 18)), Math.floor(Math.min(to, 1) * (1 << 18)), i, n),
        // A program fetched and compiled ahead of its start.
        preload: (name) => load(name),
        // The killswitch: every thread of every process ended at once, with no word to any of them. Nothing runs after it; the page starts again to run anything.
        kill() {
            // The kernel's number moves on first: a thread the browser has not ended yet ends itself at its next call (src/lib.rs `gone`).
            Atomics.add(words, LIFE, 1);
            for (const p of procs.values()) {
                for (const w of p.workers) w.terminate();
                p.workers = [];
            }
        },
        // A start from cold in the memory the page already has: every thread ended, everything written since the last start cleared (the kernel's own part, every region, every process's part, each to the end its mark holds: src/lib.rs `ktop`, `mark`), and the kernel started again over it.
        // The memory is the same one, cleared, and not a second: a browser on a small device has not the addresses for two. The compiled programs are kept, being the same whatever ran.
        // Cleared and not left: a program's image and a new arc are zero on a device, and a module starts its own data only where its memory says it has not yet.
        async cold() {
            this.kill();
            await stopped();
            Atomics.store(words, RUNNING, 0);
            const ends = new Uint32Array(memory.buffer);
            const spans = [[plan.kernel.image, k.ktop() >>> 0], ...marks.map(([from, mark]) => [from, Atomics.load(ends, mark >>> 2)])];
            for (const [from, to] of spans) new Uint8Array(memory.buffer, from, to - from).fill(0);
            start();
        },
        endpoint: (name) => named(name, k.endpoint),
        // A region of `bytes`, with `reserve` bytes of addresses kept for it when it may grow in place (a GPU block).
        region: (name, bytes, reserve = bytes) => marked(named(name, (p, n) => k.region(p, n, bytes, reserve))),
        // The apps' surfaces: the region the display holds whole, of `slots` surfaces; and the display's word for the app window in front.
        surfaces: (slots) => marked(k.surfaces(slots)),
        front: () => k.front(),
        regionAt: (region) => ({ base: k.region_base(region) >>> 0, bytes: k.region_bytes(region) >>> 0 }),
        // The page as a server: `handler(message, pid, reply)` for each call on the endpoint; `watch` a word a client wakes, `wake` the threads waiting on one; the counter as the processes read it.
        serve(name, handler) {
            const e = named(name, k.endpoint);
            k.endpoint_host(e);
            served.set(e, handler);
            return e;
        },
        // The page calls an endpoint as a client: the reply's bytes, or null when refused.
        call(endpoint, bytes) {
            const made = calls.then(() => new Promise((done) => {
                answered = done;
                lend(bytes, (p, n) => k.host_call(self, endpoint, p, n));
            }));
            calls = made;
            return made;
        },
        holds: (pid, bits) => k.proc_holds(pid, bits >>> 0, Math.floor(bits / 2 ** 32)),
        // The GPU memory processes said they wrote since the last asking (src/lib.rs `wrote_take`): [address, bytes] pairs, oldest first.
        // `apart` 1: the ranges named apart instead (crates/sys gpu `apart`).
        wrote(apart = 0) {
            const all = [];
            for (let n; (n = k.wrote_take(taken, TAKE >> 3, apart)) > 0;) all.push(...new Uint32Array(memory.buffer, taken, 2 * n));
            return all;
        },
        watch: (addr, f) => { watched.set(addr, f); k.watch(addr); },
        wake: (addr) => k.wake_word(addr, 0xFFFF),
        now: () => k.now(),
        // Hardware the page plays: a device's registers (set and read by offset), an interrupt line (raised), a fact of the device.
        device: (name, bytes) => named(name, (p, n) => k.device(p, n, bytes)),
        set: (device, offset, value) => k.device_set(device, offset, value),
        get: (device, offset) => k.device_get(device, offset) >>> 0,
        line: (name) => named(name, k.line),
        raise: (line) => k.line_raise(line),
        fact: (i, value) => k.fact(i, value >>> 0, Math.floor(value / 2 ** 32)),
        // A process from the module `name`.wasm at its place in the memory, its grants by slot: [slot, kind, number, rights].
        async spawn(name, grants, input = new Uint8Array(0)) {
            const image = await load(name);
            const at = plan.place[name];
            const pid = named(name, (p, n) => k.proc_new(p, n, at.image, image.end, at.end));
            // A process's first stack is the megabyte under its image (tools/web-os.sh).
            marks.push([at.image - (1 << 20), k.proc_mark(pid) >>> 0]);
            for (const [slot, kind, index, rights] of grants) {
                if (kind !== SURFACE) k.proc_grant(pid, slot, kind, index, rights);
                else {
                    const surface = k.surface(pid) >>> 0;
                    if (surface !== 0xFFFFFFFF) marked(surface);
                    if (surface === 0xFFFFFFFF) say(name + ": every surface is held; it starts with none");
                    else k.proc_grant(pid, slot, REGION, surface, 3);
                }
            }
            lend(input, (p, n) => k.proc_input(pid, p, n));
            procs.set(pid, { name, module: image.module, workers: [] });
            worker(pid, { tid: k.thread_new(pid), first: true });
            return pid;
        },
    };
}
