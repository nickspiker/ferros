//! The GPU service of the demo build, the kernel in a browser page (kernel/src/demo.rs): the program that holds the `gpu` endpoint there.
//! On a device that program is payloads/gpu, the Mali's driver. A page's GPU is the browser's, reached only from the page's own script (tools/web-kernel/host/os-gpu.js, over WebGPU), which is no process. So this stands between the two as a driver stands before its hardware: it takes each call on `gpu` and hands it to the page, answers the caller with what the page wrote back, and keeps a thread on each open queue's doorbell so the page is told when a client has submitted.
//! It reads nothing of a request itself: the kernel's stamp and the client's bytes go to the page whole, and the page is the one that knows queues, kernels and jobs (os-gpu.js), as payloads/gpu's serve.rs is on a device.
//! The grants are the device's service's (kernel/src/service.rs `gpu_grants`); of them it uses the endpoint, and the blocks' window (`arena`) is what lets its threads wait on a word of a client's block (process.rs `gpub_word`).

#![no_std]
#![no_main]

use core::sync::atomic::{AtomicU64, Ordering::*};

#[link(wasm_import_module = "page")]
unsafe extern "C" {
    /// A word for the page's GPU: `kind` 0 a call whose `Request` lies at `at`, 1 the doorbell of the queue whose ring lies at `at`, 2 that queue's client gone. It returns at once; the page answers a call in the request itself.
    #[link_name = "gpu"]
    safe fn page_gpu(kind: u32, at: usize);
}

/// The grant the endpoint is (service.rs `gpu_grants`, counted from 1 after the console).
const S_GPU: u64 = 6;
/// A request's longest message, as the device's service receives (serve.rs).
const MESSAGE: usize = 1 << 13;
/// A reply's room: the longest the page writes is the view's, six bytes and twenty a square the request named (crates/squares `mapped_write`).
/// WHY a size and PROOF it never binds: a request names a square in eight bytes and is at most `MESSAGE` long, so no view names more than 2^10 squares, whose answer is under 2^15 bytes.
const REPLY: usize = 1 << 15;
/// The queues watched at once, a thread each: as many as the kernel has GPU blocks.
const SLOTS: usize = 1 << 4;
/// A queue's submit word marked: its client ended or the queue was closed (crates/gpuq `GONE`).
const GONE: u64 = 1 << 63;

/// A call as the page reads it: where the message lies and how long it is, where the reply goes and how much room it has, and the answer.
/// The answer is 0 until the page has written the reply; then bit 0 is set, bits 8 to 31 are the reply's length, and bits 32 to 63 the address of a queue's ring to watch from now on (0: none).
#[repr(C)]
struct Request {
    message: AtomicU64,
    length: AtomicU64,
    reply: AtomicU64,
    room: AtomicU64,
    answer: AtomicU64,
}

static REQUEST: Request = Request { message: AtomicU64::new(0), length: AtomicU64::new(0), reply: AtomicU64::new(0), room: AtomicU64::new(0), answer: AtomicU64::new(0) };
static mut MSG: [u8; MESSAGE] = [0; MESSAGE];
static mut OUT: [u8; REPLY] = [0; REPLY];

/// A watched queue: its ring's address (0: the slot is free) and the bell its thread sleeps on while it has none.
struct Slot {
    ring: AtomicU64,
    bell: AtomicU64,
}

static SLOT: [Slot; SLOTS] = [const { Slot { ring: AtomicU64::new(0), bell: AtomicU64::new(0) } }; SLOTS];
static mut STACKS: [[u8; 1 << 14]; SLOTS] = [[0; 1 << 14]; SLOTS];

/// Slot `k`'s thread: asleep on its queue's submit word (the client's doorbell, crates/gpuq `Ring::submit_word`), and at each change of it the page is told; with no queue, asleep on the slot's bell.
extern "C" fn watch(k: u64) -> ! {
    let s = &SLOT[k as usize];
    loop {
        let bell = s.bell.load(Acquire);
        let ring = s.ring.load(Acquire) as usize;
        if ring == 0 {
            ferros_sys::wait(&s.bell, bell, 0);
            continue;
        }
        // SAFETY: the ring is a word of a client's GPU block, which is memory this program holds whole (the `arena` grant) and the kernel checks at every wait.
        let word = unsafe { &*(ring as *const AtomicU64) };
        let raw = word.load(Acquire);
        if raw & GONE != 0 {
            page_gpu(2, ring);
            s.ring.store(0, Release);
            continue;
        }
        page_gpu(1, ring);
        // 1 at once when the word moved since it was read: the page is then told again, and looks again.
        ferros_sys::wait(word, raw, 0);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn payload_main(grants: u64, _input: u64, _input_len: u64) -> ! {
    // SAFETY: this thread alone reads and writes the two buffers; the page writes the reply only between the request and its answer.
    let (msg, out) = unsafe { (&mut *(&raw mut MSG), &mut *(&raw mut OUT)) };
    for k in 0..SLOTS {
        // SAFETY: each stack is its one thread's.
        ferros_sys::thread_spawn(watch, unsafe { &mut (*(&raw mut STACKS))[k] }, k as u64);
    }
    ferros_sys::console(grants, b"gpu: serving `gpu` for the page's GPU\n");
    let mut token = [0u8; 32];
    loop {
        let n = ferros_sys::recv(ferros_sys::cap(grants, S_GPU), msg, &mut token, false);
        if n == ferros_sys::NOTHING || n == 0 {
            continue;
        }
        // WHY the min: the kernel refuses a message longer than the buffer, so the length is within it; the cut keeps the slice inside the buffer whatever a kernel answers.
        let n = (n as usize).min(MESSAGE);
        REQUEST.message.store(msg.as_ptr() as u64, Relaxed);
        REQUEST.length.store(n as u64, Relaxed);
        REQUEST.reply.store(out.as_ptr() as u64, Relaxed);
        REQUEST.room.store(REPLY as u64, Relaxed);
        REQUEST.answer.store(0, Release);
        page_gpu(0, &raw const REQUEST as usize);
        let answer = loop {
            let a = REQUEST.answer.load(Acquire);
            if a != 0 {
                break a;
            }
            ferros_sys::wait(&REQUEST.answer, 0, 0);
        };
        // A queue was opened: a free slot's thread watches its doorbell from now on. With every slot taken the queue is not watched, and said.
        let ring = answer >> 32;
        if ring != 0 && !SLOT.iter().any(|s| s.ring.load(Acquire) == ring) {
            match SLOT.iter().find(|s| s.ring.compare_exchange(0, ring, AcqRel, Acquire).is_ok()) {
                Some(s) => {
                    s.bell.fetch_add(1, AcqRel);
                    ferros_sys::wake(&s.bell, 1);
                }
                None => ferros_sys::console(grants, b"gpu: every queue slot is watched: a queue opened past them gets no doorbell\n"),
            }
        }
        // WHY the min: the length is the page's word, and the reply is this buffer.
        let len = ((answer >> 8) as usize & 0xFF_FFFF).min(REPLY);
        ferros_sys::reply(&token, &out[..len]);
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    ferros_sys::panic_report("gpu", info)
}

ferros_sys::entry!(payload_main);
