// One worker of the page's kernel (kernel/src/page/cores.rs): a core's own, which runs the kernel's loop for that core, or a thread's, which runs one thread of a program for its whole life.
// Either is an instance of the kernel's module over the one memory, on its own block of kernel stack. It never comes back to its event loop: a core's loop does not return, and a thread that waits sleeps inside the kernel.
import { BLOCK, Ended, imports } from "./os-imports.js";

onmessage = ({ data }) => {
    const { kmod, memory, disk, glass, block } = data;
    const tell = (m) => postMessage(m);
    const k = new WebAssembly.Instance(kmod, imports(memory, disk, glass, tell)).exports;
    k.__stack_pointer.value = block + BLOCK;
    try {
        if (data.core !== undefined) {
            k.core_enter(data.core);
            if (data.core === 0) k.boot(...data.heap);
            else k.core_run();
        } else thread(k, memory, tell);
    } catch (e) {
        if (e instanceof Ended) postMessage({ done: e.block });
        else postMessage({ log: "page: a worker stopped: " + (e.stack || e) + "\n" });
    }
};

// A thread's start, as the kernel's frame for it says (kernel/src/page/cores.rs `thread_start`): its program's image, where it begins, on what stack, with what arguments.
const X0 = 0, X1 = 1, X2 = 2, SP = 3, AT = 4, ARC = 5, IMAGE = 6, IMAGE_LEN = 7, FIRST = 8;
// A program's image for a page (tools/toka-image): the header every ferros image has (56 bytes, kernel/src/process.rs `has_image_header`), whose spare words say the module's length, the memory its data and zeroed data take, and its table's length; then the module.
const HEADER = 56;

function thread(k, memory, tell) {
    k.thread_enter();
    const word = (i) => Number(k.thread_start(i));
    const image = word(IMAGE), view = new DataView(memory.buffer);
    const moduleLen = Number(view.getBigUint64(image + 24, true)), dataLen = Number(view.getBigUint64(image + 32, true)), tableLen = Number(view.getBigUint64(image + 40, true));
    const program = new WebAssembly.Module(new Uint8Array(memory.buffer, image + HEADER, moduleLen).slice());
    // The module's own data lies right after its image, in the zeroed memory the kernel maps there (the image's length is a multiple of 16, the most a module's data is aligned to), and its heap after that.
    const base = image + word(IMAGE_LEN);
    const fixed = (v) => new WebAssembly.Global({ value: "i32" }, v);
    const table = new WebAssembly.Table({ initial: tableLen + 1, element: "anyfunc" });
    const p = new WebAssembly.Instance(program, {
        env: { memory, __indirect_function_table: table, __stack_pointer: new WebAssembly.Global({ value: "i32", mutable: true }, word(SP)), __memory_base: fixed(base), __table_base: fixed(1) },
        "GOT.mem": { __heap_base: new WebAssembly.Global({ value: "i32", mutable: true }, base + dataLen) },
        ferros: k,
    }).exports;
    const arg = (i) => k.thread_start(i);
    try {
        if (word(FIRST)) {
            // The addresses a module's data holds are made its own once, by its first thread, before any other exists.
            p.__wasm_apply_data_relocs?.();
            p._ferros_main(arg(X0), arg(X1), arg(X2));
        } else table.get(word(AT) - word(ARC))(arg(X0));
    } catch (e) {
        if (e instanceof Ended) throw e;
        tell({ log: "page: a program trapped: " + (e.stack || e) + "\n" });
        k.fault();
    }
    // Its entry returned: the thread is done, as a device's thread that returns from its entry exits.
    k.syscall(0n, 0n, 0n, 0n, 0n, 0n, 0n);
}
