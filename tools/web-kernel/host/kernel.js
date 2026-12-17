// The page's side of the kernel (tools/web-kernel): it loads the kernel and the payloads' modules, makes each process its shared memory and each thread its worker, and prints the console.
// Everything a payload asks is answered in the kernel's module (src/lib.rs); this file is the hardware under it.

// A module's memory import as its bytes declare it: the pages it must be given at least.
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

// As many pages as a 32-bit memory has: its address space, not a budget.
const ALL = 65536;
// A worker's stack in the kernel's memory.
const STACK = 1 << 17;

export async function boot(base, say) {
    const load = async (name) => {
        const bytes = await (await fetch(base + name + ".wasm")).arrayBuffer();
        return { module: await WebAssembly.compile(bytes), pages: pagesOf(bytes) };
    };
    const kernel = await load("kernel");
    const kmem = new WebAssembly.Memory({ initial: kernel.pages, maximum: ALL, shared: true });
    const none = () => { throw new Error("the page's own instance of the kernel is no process"); };
    const text = (k, n) => new TextDecoder().decode(new Uint8Array(kmem.buffer, k, n).slice());
    const k = new WebAssembly.Instance(kernel.module, {
        env: { memory: kmem },
        host: { user_read: none, user_write: none, user_pages: none, user_grow: none, exit: none, end_thread: none, spawn_thread: none, now_us: () => (performance.timeOrigin + performance.now()) * 1000, log: (p, n) => say(text(p, n)) },
    }).exports;
    k.boot();
    k.__wasm_init_tls(k.kalloc(k.__tls_size.value, k.__tls_align.value));

    // Bytes into the kernel's memory for one call.
    const lend = (bytes, f) => {
        const p = k.kalloc(bytes.length, 1);
        new Uint8Array(kmem.buffer, p, bytes.length).set(bytes);
        const r = f(p, bytes.length);
        k.kfree(p, bytes.length, 1);
        return r;
    };
    const named = (name, f) => lend(new TextEncoder().encode(name), f);

    const procs = new Map();
    const worker = (pid, init) => {
        const w = new Worker(base + "proc.js", { type: "module" });
        procs.get(pid).workers.push(w);
        w.onmessage = ({ data }) => {
            if (data.log !== undefined) say(data.log);
            else if (data.thread) worker(data.thread.pid, { ...data.thread, first: false });
            else if (data.exit !== undefined) {
                for (const x of procs.get(data.exit).workers) x.terminate();
                procs.get(data.exit).workers = [];
            }
        };
        w.onerror = (e) => say(procs.get(pid).name + ": worker error: " + e.message);
        const p = procs.get(pid);
        w.postMessage({ kmod: kernel.module, kmem, pmod: p.module, pmem: p.memory, pid, kstack: k.kalloc(STACK, 16) + STACK, ktls: k.kalloc(k.__tls_size.value, k.__tls_align.value), trace: location.hash === "#trace", ...init });
    };

    return {
        endpoint: (name) => named(name, k.endpoint),
        // A process from the module `name`.wasm, its grants by slot: [slot, endpoint, rights (1 send, 2 receive)].
        async spawn(name, grants, input = new Uint8Array(0)) {
            const image = await load(name);
            const pid = named(name, k.proc_new);
            for (const [slot, endpoint, rights] of grants) k.proc_grant(pid, slot, endpoint, rights);
            lend(input, (p, n) => k.proc_input(pid, p, n));
            procs.set(pid, { name, module: image.module, memory: new WebAssembly.Memory({ initial: image.pages, maximum: ALL, shared: true }), workers: [] });
            worker(pid, { tid: k.thread_new(pid), first: true });
            return pid;
        },
    };
}
