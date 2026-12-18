// One thread of one process: the kernel's module and the payload's over the one memory, the payload's imports bound straight to the kernel's exports.
// It never comes back to its event loop: a payload's entry does not return, and a thread that waits sleeps inside the kernel.

class Ended extends Error {}

onmessage = ({ data }) => {
    const { kmod, memory, pmod, pid, tid, kstack, ktls, first, entry, sp, arg, life } = data;
    const now = () => performance.timeOrigin + performance.now();
    const k = new WebAssembly.Instance(kmod, {
        env: { memory },
        host: {
            now_us: () => now() * 1000,
            log: (p, n) => postMessage({ log: new TextDecoder().decode(new Uint8Array(memory.buffer, p, n).slice()) }),
            spawn_thread: (pid, tid, entry, sp, arg) => postMessage({ thread: { pid, tid, entry, sp, arg } }),
            exit: (pid) => { postMessage({ exit: pid }); throw new Ended(); },
            end_thread: () => { throw new Ended(); },
            life: () => life,
            ring: (kind, value) => postMessage({ ring: [kind, value >>> 0] }),
        },
    }).exports;
    k.__stack_pointer.value = kstack;
    k.__wasm_init_tls(ktls);
    k.thread_enter(tid);
    // With the page's address ending in #trace, a call is said before it is made (thru the page, so a call that never comes back is still seen): each number's first sixteen from this thread, then every 2^12th with the count, so a thread that spins on one call is seen and does not bury the page.
    const counts = new Map();
    const syscall = !data.trace ? k.syscall : (n, ...a) => {
        const c = (counts.get(n) ?? 0) + 1;
        counts.set(n, c);
        if (c <= 16 || c % 4096 === 0) postMessage({ log: "trace " + pid + "." + tid + ": call " + n + " " + a.slice(0, 5).map((v) => BigInt.asUintN(64, v).toString(16)).join(" ") + (c > 16 ? " (its " + c + "th)" : "") });
        return k.syscall(n, ...a);
    };
    const p = new WebAssembly.Instance(pmod, {
        env: { memory },
        ferros: { syscall, syscall_x1: k.syscall_x1, arc_offset: k.arc_offset, arc_load8: k.arc_load8, arc_load64: k.arc_load64, now: k.now, freq: k.freq, handle_base: k.handle_base, handle_mask: k.handle_mask, handle_load8: k.handle_load8, handle_load32: k.handle_load32, handle_load64: k.handle_load64, handle_store8: k.handle_store8, handle_store32: k.handle_store32, handle_store64: k.handle_store64 },
    }).exports;
    try {
        if (first) {
            const grants = k.start_grants();
            p.__stack_pointer.value = k.start_stack();
            p._ferros_main(BigInt(grants), BigInt(k.start_input()), BigInt(k.start_input_len()));
        } else {
            p.__stack_pointer.value = sp;
            p.__indirect_function_table.get(entry)(arg);
        }
    } catch (e) {
        if (!(e instanceof Ended)) postMessage({ log: "a thread of process " + pid + " stopped: " + e });
    }
};
