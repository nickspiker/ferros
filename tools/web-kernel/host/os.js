// The page's side of ferros's demo build: the one memory, the flash, a worker for each core and for each thread the kernel asks one for, the console and the glass.
// Everything else is the kernel's module (kernel/src built for wasm32, tools/web-demo.sh): this file starts it and plays its hardware (os-imports.js).
import { BLOCK, CORE_BLOCKS, HEAP, PAGES, Ended, imports, newDisk } from "./os-imports.js";
// The programs this page carries (tools/web-demo.sh writes the list): each a signed capsule beside this file, programs/<name>.vsf.
import { programs as names } from "./programs.js";

// The cores beside the kernel's own (kernel/src/demo.rs `boot` says the same seven are up).
const CORES = 8;

// `say`: a line of the kernel's console. `show(pixels, width, rows)`: a whole frame of the kernel's own painting (the boot ring), u32 G#00RRGGBB pixels.
export async function start(base, glass, say, show) {
    if (!crossOriginIsolated) throw new Error("this page was not served cross-origin isolated, so the browser gives it no shared memory");
    const kmod = await WebAssembly.compileStreaming(fetch(base + "ferros_demo.wasm"));
    let memory;
    try {
        memory = new WebAssembly.Memory({ initial: PAGES, maximum: PAGES, shared: true });
    } catch (e) {
        throw new Error("this browser refused the one memory of " + (PAGES >> 4) + " MiB that ferros runs in: " + e.message);
    }
    const disk = newDisk();
    // The capsules, for the kernel's boot to put in its vault (kernel/src/demo.rs `boot`), as a device's install stores them.
    const programs = {};
    await Promise.all(names.map(async (n) => {
        const r = await fetch(base + "programs/" + n + ".vsf");
        if (r.ok) programs[n] = new Uint8Array(await r.arrayBuffer());
        else say("page: no capsule for " + n + "\n");
    }));
    const workers = new Set();
    // The page's own instance of the kernel, on the block after the cores': to give a thread's block back to the kernel heap once its worker has ended.
    const own = new WebAssembly.Instance(kmod, imports(memory, disk, glass, () => {})).exports;
    own.__stack_pointer.value = CORE_BLOCKS + (CORES + 1) * BLOCK;
    own.core_enter(CORES);
    const worker = (init) => {
        const w = new Worker(base + "os-worker.js", { type: "module" });
        workers.add(w);
        w.onmessage = ({ data }) => {
            if (data.log !== undefined) say(data.log);
            else if (data.thread !== undefined) worker({ block: data.thread });
            else if (data.present) {
                const [fb, width, rows, stride] = data.present;
                show(new Uint32Array(memory.buffer, fb, stride * rows).slice(), width, rows, stride);
            } else if (data.done !== undefined) {
                w.terminate();
                workers.delete(w);
                if (data.done !== 0) own.block_free(data.done);
            } else if (data.restart) say("page: the kernel asked for a restart\n");
        };
        w.onerror = (e) => say("page: worker error: " + e.message + "\n");
        w.postMessage({ kmod, memory, disk, glass, ...init });
    };
    for (let c = 0; c < CORES; c++) worker({ core: c, block: CORE_BLOCKS + c * BLOCK, heap: HEAP, programs: c === 0 ? programs : undefined });
    return { memory, stop() { for (const w of workers) w.terminate(); } };
}
