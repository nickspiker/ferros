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
export const ENDPOINT = 2, REGION = 4, DEVICE = 5, LINE = 6, SWITCH = 7;
export const SEND = 1, RECV = 2;

export async function boot(base, say) {
    const load = async (name) => {
        const bytes = await (await fetch(base + name + ".wasm")).arrayBuffer();
        return { module: await WebAssembly.compile(bytes), end: pagesOf(bytes) * 65536 };
    };
    const kernel = await load("kernel");
    // The whole map from the start: the browser keeps the addresses and gives pages as they are first written.
    const memory = new WebAssembly.Memory({ initial: plan.pages, maximum: 65536, shared: true });
    const none = () => { throw new Error("the page's own instance of the kernel is no process"); };
    const text = (k, n) => new TextDecoder().decode(new Uint8Array(memory.buffer, k, n).slice());
    const k = new WebAssembly.Instance(kernel.module, {
        env: { memory },
        host: { exit: none, end_thread: none, spawn_thread: none, now_us: () => (performance.timeOrigin + performance.now()) * 1000, log: (p, n) => say(text(p, n)) },
    }).exports;
    k.boot(plan.kernel.end, plan.regions.base, plan.regions.end);
    k.__wasm_init_tls(k.kalloc(k.__tls_size.value, k.__tls_align.value));

    // Bytes into the kernel's memory for one call.
    const lend = (bytes, f) => {
        const p = k.kalloc(bytes.length, 1);
        new Uint8Array(memory.buffer, p, bytes.length).set(bytes);
        const r = f(p, bytes.length);
        k.kfree(p, bytes.length, 1);
        return r;
    };
    const named = (name, f) => lend(new TextEncoder().encode(name), f);

    const procs = new Map();
    const worker = (pid, init) => {
        const w = new Worker(base + "proc.js", { type: "module" });
        const p = procs.get(pid);
        p.workers.push(w);
        w.onmessage = ({ data }) => {
            if (data.log !== undefined) say(data.log);
            else if (data.thread) worker(data.thread.pid, { ...data.thread, first: false });
            else if (data.exit !== undefined) {
                for (const x of procs.get(data.exit).workers) x.terminate();
                procs.get(data.exit).workers = [];
            }
        };
        w.onerror = (e) => say(p.name + ": worker error: " + e.message);
        w.postMessage({ kmod: kernel.module, memory, pmod: p.module, pid, kstack: k.kalloc(STACK, 16) + STACK, ktls: k.kalloc(k.__tls_size.value, k.__tls_align.value), trace: location.hash === "#trace", ...init });
    };

    return {
        memory,
        endpoint: (name) => named(name, k.endpoint),
        region: (name, bytes) => named(name, (p, n) => k.region(p, n, bytes)),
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
            for (const [slot, kind, index, rights] of grants) k.proc_grant(pid, slot, kind, index, rights);
            lend(input, (p, n) => k.proc_input(pid, p, n));
            procs.set(pid, { name, module: image.module, workers: [] });
            worker(pid, { tid: k.thread_new(pid), first: true });
            return pid;
        },
    };
}
