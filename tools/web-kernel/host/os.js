// The page's side of ferros's demo build: the one memory, the flash, a worker for each core and for each thread the kernel asks one for, the console and the glass.
// Everything else is the kernel's module (kernel/src built for wasm32, tools/web-demo.sh): this file starts it and plays its hardware (os-imports.js).
import { BLOCK, CORE_BLOCKS, HEAP, PAGES, Ended, imports, newDisk } from "./os-imports.js";
// The programs this page carries (tools/web-demo.sh writes the list): each a signed capsule beside this file, programs/<name>.vsf.
import { programs as names, bytes } from "./programs.js";
import { gpu } from "./os-gpu.js";

// The cores beside the kernel's own (kernel/src/demo.rs `boot` says the same seven are up).
const CORES = 8;

// The display unit's registers as the display server finds them after a bootloader, by their device addresses (kernel/src/process.rs `HW`; a page plays that range of addresses as plain memory, kernel/src/page/cachemap.rs): DECON's main block and its windows' control, the layer's reader, the TE pin's bank, the link.
const DECON = 0x19470000, WINCON = 0x194A0000, DMA0 = 0x19900000, GPP0 = 0x10840000, DSIM = 0x19440000;
// DECON's frame start, the display server's frame clock (process.rs `IRQ_DECON0_FRAME_START`).
const FRAME_START = 275;

// Everything a device is made of, fetched once a visit and before any power on: the kernel, compiled, and the capsules its boot puts in its vault (kernel/src/demo.rs `boot`), as a device's install stores them.
// `progress(share)`: how much of it has come, of 1, by its bytes (`bytes`, which the build counted).
export async function load(base, progress = () => {}) {
    let got = 0;
    const take = async (url) => {
        const r = await fetch(url);
        if (!r.ok) return null;
        const parts = [];
        for (const reader = r.body.getReader(); ;) {
            const { done, value } = await reader.read();
            if (done) break;
            parts.push(value);
            got += value.length;
            progress(got / bytes);
        }
        return new Uint8Array(await new Blob(parts).arrayBuffer());
    };
    const [kernel, ...capsules] = await Promise.all([take(base + "ferros_demo.wasm"), ...names.map((n) => take(base + "programs/" + n + ".vsf"))]);
    if (!kernel) throw new Error("the kernel could not be fetched");
    const programs = {}, missing = [];
    names.forEach((n, i) => { if (capsules[i]) programs[n] = capsules[i]; else missing.push(n); });
    return { kmod: await WebAssembly.compile(kernel), programs, missing };
}

// `canvas`: the device from the front, `glass` its glass's size in pixels. `say`: a line of the kernel's console.
// `rim` and `body`: the body round the glass on the canvas (os-gpu.js `presenter`). `disk`: the device's flash from an earlier start (what comes back has it), for a device that had its power cut and not its flash wiped; none, a new one. `loaded`: what `load` gave, when the page fetched it ahead.
export async function start(base, canvas, glass, say, { rim = 0, body, disk = newDisk(), loaded } = {}) {
    if (!crossOriginIsolated) throw new Error("this page was not served cross-origin isolated, so the browser gives it no shared memory");
    // How long each part of a start takes, for the console: the milliseconds since the last part.
    let then = performance.now();
    const took = (what) => { const now = performance.now(); say("start: " + what + " " + (now - then).toFixed(0) + " ms\n"); then = now; };
    const { kmod, programs, missing } = loaded ?? await load(base);
    for (const n of missing) say("page: no capsule for " + n + "\n");
    took("the kernel and the programs fetched and compiled");
    let memory;
    try {
        memory = new WebAssembly.Memory({ initial: PAGES, maximum: PAGES, shared: true });
    } catch (e) {
        throw new Error("this browser refused the one memory of " + (PAGES >> 4) + " MiB that ferros runs in: " + e.message);
    }
    took("the one memory made");
    // The capsules, for the kernel's boot to put in its vault (kernel/src/demo.rs `boot`), as a device's install stores them.
    const workers = new Set();
    // The page's own instance of the kernel, on the block after the cores': to give a thread's block back to the kernel heap once its worker has ended, and for the page's hardware (the GPU, the panel) to wake what waits on it.
    const own = new WebAssembly.Instance(kmod, imports(memory, disk, glass, (m) => { if (m.log !== undefined) say(m.log); })).exports;
    own.__stack_pointer.value = CORE_BLOCKS + (CORES + 1) * BLOCK;
    own.core_enter(CORES);
    took("the page's own kernel instance");
    // The registers, a word at a device address.
    const reg = new Uint32Array(memory.buffer);
    const get = (at) => Atomics.load(reg, at >>> 2), set = (at, v) => Atomics.store(reg, at >>> 2, v);
    // The pipe as a bootloader leaves it running: the TE pin on its function, the base layer on window 5, the glass's raster at the layer's reader (payloads/display main.rs `RDMA_IMG_SIZE`), and the link up with its four data lanes and its clock lane, its command FIFOs empty and nothing in its receive FIFO (crates/dsi `alive`, `wait_fifo`, `read`).
    // What the display sends the panel goes nowhere, there being no panel but the page, and what it asks the panel is never answered.
    set(GPP0, 2 << 12);
    set(WINCON + 5 * 0x1000, 1);
    set(DMA0 + 0x1C, glass[1] * 65536 + glass[0]);
    set(DSIM + 0x4C, 0x1F);
    set(DSIM + 0x68, 1 << 12 | 1 << 10 | 1 << 8);
    // The GPU: the browser's, or none, and then the glass shows nothing the GPU composes.
    let service = null, ring = 0;
    try {
        service = await gpu(own, memory, { base, canvas, rim, body, say: (line) => say(line + "\n") });
    } catch (e) {
        say("page: no GPU: " + e.message + "\n");
    }
    took("the GPU");
    // The kernel's console as it comes: the line not yet ended, and the last one that was.
    let tail = "", last = "";
    const firsts = { log: true, present: true, shown: true };
    const worker = (init) => {
        const w = new Worker(base + "os-worker.js", { type: "module" });
        workers.add(w);
        w.onmessage = ({ data }) => {
            if (firsts.log && data.log !== undefined) { firsts.log = false; took("the kernel's first word"); }
            if (firsts.present && data.present) { firsts.present = false; took("the kernel's first painting"); }
            if (data.log !== undefined) {
                say(data.log);
                // The kernel's last whole line, for a restart to be said with (below).
                const lines = (tail + data.log).split("\n");
                tail = lines.pop();
                last = lines.findLast((l) => l.trim() !== "") ?? last;
            }
            else if (data.thread !== undefined) worker({ block: data.thread });
            else if (data.pointer !== undefined) ring = data.pointer;
            else if (data.gpu) { try { if (!service) say("page: a word for the GPU before it is up: lost\n"); service?.handle(...data.gpu); } catch (e) { say("page: the GPU threw: " + (e.stack || e) + "\n"); } }
            else if (data.present) {
                // The kernel's own painting (its boot ring), eight bits a channel.
                const [fb, width, rows] = data.present;
                const shown = service?.show(fb, width, rows, false);
                if (firsts.shown) { firsts.shown = false; Promise.resolve(shown).then(() => took("that painting on the glass")); }
            } else if (data.done !== undefined) {
                w.terminate();
                workers.delete(w);
                if (data.done !== 0) own.block_free(data.done);
            } else if (data.restart) say("page: the kernel asked for a restart, its last line: " + last + "\n");
        };
        w.onerror = (e) => say("page: worker error: " + e.message + "\n");
        w.postMessage({ kmod, memory, disk, glass, ...init });
    };
    for (let c = 0; c < CORES; c++) worker({ core: c, block: CORE_BLOCKS + c * BLOCK, heap: HEAP, programs: c === 0 ? programs : undefined });
    took("the cores' workers asked for");
    // The pointers: each finger or mouse on the glass written into the ring of the program that hands them to the touch server (tools/web-kernel/pointer main.rs `Ring`), and that program woken.
    // An event's word: the phase (0 enter, 1 move, 2 leave), the finger from bit 8, x from bit 16 and y from bit 32 in the panel's pixels. A pointer takes the lowest finger free, of the eight an injector may hold.
    const fingers = new Map();
    // A pointer's place in the glass's pixels: the canvas is the body, the glass `rim` pixels in.
    const place = (e) => {
        const box = canvas.getBoundingClientRect();
        return [Math.floor((e.clientX - box.left) * canvas.width / box.width) - rim, Math.floor((e.clientY - box.top) * canvas.height / box.height) - rim];
    };
    const point = (e, phase) => {
        let finger = fingers.get(e.pointerId);
        if (phase === 0 && finger === undefined) {
            // A press on the body is no finger on the glass.
            const [gx, gy] = place(e);
            if (gx < 0 || gy < 0 || gx >= glass[0] || gy >= glass[1]) return;
            for (finger = 0; finger < 8 && [...fingers.values()].includes(finger); finger++);
            if (finger === 8) return;
            fingers.set(e.pointerId, finger);
            canvas.setPointerCapture(e.pointerId);
        } else if (finger === undefined || phase === 0) return;
        if (phase === 2) fingers.delete(e.pointerId);
        if (ring === 0) return;
        // WHY the cuts: a captured pointer moves past the glass's edge, onto the body and off the canvas, and the glass ends there.
        const [gx, gy] = place(e);
        const x = Math.min(Math.max(gx, 0), glass[0] - 1);
        const y = Math.min(Math.max(gy, 0), glass[1] - 1);
        const words = new BigUint64Array(memory.buffer, ring, 257);
        const n = Atomics.load(words, 0);
        Atomics.store(words, 1 + Number(n & 255n), BigInt(phase) | BigInt(finger) << 8n | BigInt(x) << 16n | BigInt(y) << 32n);
        Atomics.store(words, 0, n + 1n);
        own.wake_word(ring);
        e.preventDefault();
    };
    // What the page listens to for this device, until its power is cut.
    const power = new AbortController(), listen = { signal: power.signal };
    canvas.addEventListener("pointerdown", (e) => point(e, 0), listen);
    canvas.addEventListener("pointermove", (e) => point(e, 1), listen);
    canvas.addEventListener("pointerup", (e) => point(e, 2), listen);
    canvas.addEventListener("pointercancel", (e) => point(e, 2), listen);
    // The panel: at each of the page's frames, when the display has armed one (DECON's trigger on and not masked, payloads/display main.rs `arm`), the frame starts: what the layer's reader points at is on the glass, the frame-start bit is pending and its line raised.
    // The display arms frames before it has pointed the layer at one of its own, and the kernel's ring stays until then. The pixels are ten bits a channel once the display's modeset has said so (modeset.rs `GLOBAL_CON_TEN_BPC`).
    let frames = 0;
    const tick = () => {
        if (power.signal.aborted) return;
        const trigger = get(DECON + 0x30);
        if ((trigger & 1) === 1 && (trigger & 16) === 0) {
            const layer = get(DMA0 + 0x40);
            if (layer !== 0) {
                if (frames === 0) took("the display's first frame");
                if (frames++ === 0) say("page: the display's first frame is on the glass\n");
                service?.show(layer, glass[0], glass[1], (get(DECON + 0x20) >>> 20 & 1) === 1);
            }
            set(DECON + 0x70, get(DECON + 0x70) | 1 << 12);
            own.line_raise(FRAME_START);
        }
        requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
    return {
        memory, own, service, disk,
        // The killswitch: every core and thread ended at once with no word to any of it, and the glass dark. What the flash holds stays (`disk`).
        stop() {
            power.abort();
            for (const w of workers) w.terminate();
            workers.clear();
            service?.dark(glass[0], glass[1]);
        },
    };
}
