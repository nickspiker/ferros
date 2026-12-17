// One thread of one process: the kernel's module over the kernel's memory, the payload's over the process's, the payload's seven imports bound straight to the kernel's exports.
// It never comes back to its event loop: a payload's entry does not return, and a thread that waits sleeps inside the kernel.

class Ended extends Error {}

onmessage = ({ data }) => {
    const { kmod, kmem, pmod, pmem, pid, tid, kstack, ktls, first, entry, sp, arg } = data;
    const now = () => performance.timeOrigin + performance.now();
    const k = new WebAssembly.Instance(kmod, {
        env: { memory: kmem },
        host: {
            user_read: (u, p, n) => new Uint8Array(kmem.buffer, p, n).set(new Uint8Array(pmem.buffer, u, n)),
            user_write: (p, u, n) => new Uint8Array(pmem.buffer, u, n).set(new Uint8Array(kmem.buffer, p, n)),
            user_pages: () => pmem.buffer.byteLength >>> 16,
            user_grow: (pages) => { try { return pmem.grow(pages); } catch { return -1; } },
            now_us: () => now() * 1000,
            log: (p, n) => postMessage({ log: new TextDecoder().decode(new Uint8Array(kmem.buffer, p, n).slice()) }),
            spawn_thread: (pid, tid, entry, sp, arg) => postMessage({ thread: { pid, tid, entry, sp, arg } }),
            exit: (pid) => { postMessage({ exit: pid }); throw new Ended(); },
            end_thread: () => { throw new Ended(); },
        },
    }).exports;
    k.__stack_pointer.value = kstack;
    k.__wasm_init_tls(ktls);
    k.thread_enter(tid);
    // With the page's address ending in #trace, every call is said before it is made (thru the page, so a call that never comes back is still seen).
    const syscall = !data.trace ? k.syscall : (n, ...a) => {
        postMessage({ log: "trace " + pid + "." + tid + ": call " + n + " " + a.slice(0, 5).map((v) => BigInt.asUintN(64, v).toString(16)).join(" ") });
        return k.syscall(n, ...a);
    };
    const p = new WebAssembly.Instance(pmod, {
        env: { memory: pmem },
        ferros: { syscall, syscall_x1: k.syscall_x1, arc_offset: k.arc_offset, arc_load8: k.arc_load8, arc_load64: k.arc_load64, now: k.now, freq: k.freq },
    }).exports;
    try {
        if (first) {
            const grants = k.start_grants();
            p._ferros_main(BigInt(grants), BigInt(k.start_input()), BigInt(k.start_input_len()));
        } else {
            p.__stack_pointer.value = sp;
            p.__indirect_function_table.get(entry)(arg);
        }
    } catch (e) {
        if (!(e instanceof Ended)) postMessage({ log: "a thread of process " + pid + " stopped: " + e });
    }
};
