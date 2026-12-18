//! The kernel a browser page is to ferros's own programs.
//!
//! A payload built for wasm32 imports seven functions from "ferros" (docs/TOKA.md "Intrinsics", crates/sys `toka`): this module exports them, so the device's map, display and pucks run in a page as they were written, their calls answered here.
//! There is one memory, shared, as a device has one RAM: the kernel and every process are modules linked each at its own place in it (tools/web-os.sh has the map), so a region two processes hold is the same bytes to both, as on the device, and the kernel reads a caller's buffer where it lies.
//! Each thread is a worker that instantiates this module and its process's over that memory, so the kernel's state is plain statics behind a lock, and a thread that waits sleeps on a word of it.
//! The page is the hardware: the workers and the clock, asked of it thru the "host" imports (host/kernel.js, host/proc.js).
//!
//! What it answers follows kernel/src/process.rs, call by call; a call it does not answer yet says so once on the console and gives ERR, as an older kernel gives a call it does not know.
//! A token here names its object in the clear: the processes are this page's own, loaded by it, and nothing in a page is kept from the page.

#![no_std]
#![feature(thread_local)]
#![feature(stdarch_wasm_atomic_wait)]

extern crate alloc;

use alloc::collections::VecDeque;
use alloc::vec::Vec;
use core::cell::Cell;
use core::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};
use ferros_heap::{Arc, ArcHeap, SpinLock};

mod host {
    #[link(wasm_import_module = "host")]
    unsafe extern "C" {
        /// Microseconds since a moment every worker of the page agrees on.
        pub fn now_us() -> f64;
        /// A console line.
        pub fn log(k: *const u8, n: u32);
        /// A worker for thread `tid` of process `pid`: `entry` (a table index) called with `arg` on the stack whose top is `sp`.
        pub fn spawn_thread(pid: u32, tid: u32, entry: u32, sp: u32, arg: u64);
        /// Process `pid` ended with `code`: its workers are stopped; does not come back.
        pub fn exit(pid: u32, code: u64) -> !;
        /// This worker's thread ended and its process lives on; does not come back.
        pub fn end_thread() -> !;
        /// The number of the kernel this worker was started under (`gone`); the page's own instance answers the present one.
        pub fn life() -> u32;
        /// A word for the page's own services (the GPU's, on the page's thread, which never sleeps in the kernel): kind 0, a call waits on the endpoint `value` it serves; kind 1, the word at address `value`, which it watches, was woken; kind 2, the call the page made as its thread `value` is answered.
        pub fn ring(kind: u32, value: u32);
    }
}

pub const ERR: u64 = u64::MAX;
pub const NOTHING: u64 = u64::MAX - 1;
const CALL_LIVE: u64 = 1 << 63;
const TOO_LONG: u64 = 1 << 62;
const CALL_LONG: u64 = 1 << 61;
const RECV_LONG: u64 = 1 << 1;

/// The kernel's calls by number (crates/sys `nr`).
mod nr {
    pub const EXIT: u64 = 0;
    pub const CALL: u64 = 1;
    pub const RECV: u64 = 2;
    pub const REPLY: u64 = 3;
    pub const MMIO_READ: u64 = 4;
    pub const MMIO_WRITE: u64 = 5;
    pub const SLEEP: u64 = 9;
    pub const FACTS: u64 = 12;
    pub const IRQ_WAIT: u64 = 18;
    pub const IRQ_ACK: u64 = 19;
    pub const PIN: u64 = 20;
    pub const POWER: u64 = 22;
    pub const THREAD_SPAWN: u64 = 14;
    pub const THREAD_EXIT: u64 = 15;
    pub const WAIT: u64 = 16;
    pub const WAKE: u64 = 17;
    pub const DMA: u64 = 7;
    pub const PET: u64 = 28;
    pub const BELL: u64 = 38;
    pub const SET_PREF: u64 = 11;
    pub const LANG: u64 = 36;
    pub const BASE: u64 = 48;
    pub const ARC: u64 = 40;
    pub const CALLER: u64 = 42;
    /// The page's own: GPU memory a process wrote (crates/sys gpu `PAGE_WROTE`).
    pub const WROTE: u64 = 1 << 16;
    pub const THREAD_NAME: u64 = 44;
    pub const PANIC: u64 = 46;
}

/// The kernel's own place in the one memory as its heap's arc: from its image's end up to where the page said its place ends (`boot`), taken a piece at a time as the heap asks.
struct Mem;

/// The kernel's heap's top and the end of its place, as addresses.
static KTOP: AtomicUsize = AtomicUsize::new(0);
static KEND: AtomicUsize = AtomicUsize::new(0);

impl Arc for Mem {
    fn base(&self) -> usize {
        0
    }
    fn size(&self) -> (usize, usize) {
        (KTOP.load(Ordering::Acquire), KEND.load(Ordering::Acquire))
    }
    fn grow(&self, bytes: usize) -> Option<(usize, usize)> {
        // One grow at a time: the heap calls this under its own lock.
        let old = KTOP.load(Ordering::Acquire);
        let new = old + ((bytes + 0xFFFF) & !0xFFFF);
        // WHY the test: the kernel's place ends where the next thing in the memory begins; past it the heap is refused, as an arc at its ceiling is.
        if new > KEND.load(Ordering::Acquire) {
            return None;
        }
        KTOP.store(new, Ordering::Release);
        Some((new, old))
    }
    fn shrink(&self, _keep: usize) -> Option<usize> {
        // The memory is the page's, whole, from the start: there is nothing to give back.
        None
    }
}

#[global_allocator]
static ALLOC: ArcHeap<Mem> = ArcHeap::new(Mem);

/// What a token names.
const T_CONSOLE: u8 = 1;
const T_ENDPOINT: u8 = 2;
const T_REPLY: u8 = 3;
const T_REGION: u8 = 4;
const T_DEVICE: u8 = 5;
const T_LINE: u8 = 6;
const T_SWITCH: u8 = 7;
/// The Settings right (the device's `Object::Settings`): its holder changes the device's preferences.
const T_SETTINGS: u8 = 8;
/// What its holder may do with an endpoint.
pub const RIGHT_SEND: u8 = 1;
pub const RIGHT_RECV: u8 = 2;
/// The facts a process may read (crates/sys `facts`: 736 bytes).
const FACTS: usize = 92;
const MAGIC: [u8; 4] = *b"fwk\0";

fn token(kind: u8, rights: u8, index: u64) -> [u8; 32] {
    let mut t = [0u8; 32];
    t[..4].copy_from_slice(&MAGIC);
    t[4] = kind;
    t[5] = rights;
    t[8..16].copy_from_slice(&index.to_le_bytes());
    t
}

fn parse(t: &[u8; 32]) -> Option<(u8, u8, u64)> {
    (t[..4] == MAGIC).then(|| (t[4], t[5], u64::from_le_bytes(t[8..16].try_into().unwrap())))
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    Running,
    Calling,
    Receiving,
    /// On a word of its process at this offset; whether a call to an endpoint it polls ends the wait.
    Waiting(u64, bool),
    Sleeping,
}

struct Thread {
    proc: usize,
    /// The word this thread sleeps on, in the kernel's memory for as long as the page lives.
    wake: &'static AtomicU32,
    state: State,
    /// A call's answer, left by the server's reply: its bytes, or the call refused.
    reply: Option<Result<Vec<u8>, ()>>,
    /// A wake on the word it waited on reached it.
    woken: bool,
    /// It has not ended.
    alive: bool,
    /// The page's own (`host_thread`): it never sleeps here, so an answer to its call rings the page.
    host: bool,
}

struct Proc {
    name: Vec<u8>,
    /// Its tokens by slot; slot 0 the console.
    grants: Vec<[u8; 32]>,
    input: Vec<u8>,
    /// The grants page from G#FA0 to its end as the device's kernel keeps it for every process: the time anchor and the preferences (crates/sys `PREFS`, `TIME_AUX`).
    page: [u8; 0x60],
    alive: bool,
    /// The console is at a line's start for this process.
    line: Vec<u8>,
    /// The calls it received and has not answered: a reply token's number and the caller's thread.
    replies: Vec<(u64, usize)>,
    /// Its place in the memory: where its first stack ends and its image begins, where the image ends, and where the place ends.
    image: usize,
    image_end: usize,
    end: usize,
    /// What a server is told this process holds when it asks who called (crates/sys `caller`: `CALLER_SETTINGS`, `CALLER_KIST`), as the page set it.
    holds: u64,
    /// Its arc's top: the addresses under it past the image are its heap's, the ones above it its to ask for (`sys_arc`).
    top: usize,
    /// Where its written part ends, for the page after a killswitch (`mark`): the top, or the image's end before it has one.
    mark: &'static AtomicU32,
}

/// Memory more than one process may hold, at one address for all of them (the device's DMA regions).
struct Region {
    name: Vec<u8>,
    base: usize,
    bytes: usize,
    /// The addresses kept for it: what it may grow to in place (a GPU block; `sys_dma`'s 2), its bytes for one that does not grow.
    reserve: usize,
    /// How far past its base its holder is told it starts (`sys_dma`): an app's surface's porch (crates/sys `window::PORCH`), 0 for any other.
    porch: usize,
    /// Where its bytes end, for the page after a killswitch (`mark`); the apps' surfaces whole are marked empty, each surface given being a region of its own.
    mark: &'static AtomicU32,
}

/// One slot of the apps' surfaces (crates/sys `SURFACE_BYTES` each, in the `surfaces` region): the process it was given to, and the generation it was given under.
struct Surface {
    owner: Option<usize>,
    generation: u8,
}
/// A surface slot's bytes and an app surface's porch (crates/sys `SURFACE_BYTES`, `window::PORCH`).
const SURFACE_BYTES: usize = 32 << 20;
const PORCH: usize = 64;
/// The bit of a process's holdings that says it holds surface slot 0 (crates/sys `CALLER_SURFACE0`).
const CALLER_SURFACE0: u32 = 32;
/// The bells this kernel rings (crates/sys `BELL_SLOTS`, `BELL_FRONT`).
const BELL_SLOTS: u64 = 12;
const BELL_FRONT: u64 = 17;

/// A piece of hardware as a driver sees it: its registers, a word each, holding what was last written.
/// The page plays the hardware: it sets the words a driver reads at its start (`device_set`) and reads the ones a driver wrote (`device_get`).
struct Device {
    name: Vec<u8>,
    words: Vec<u32>,
}

/// An interrupt line: raised by the page (`line_raise`), taken by the one thread waiting on it.
struct Line {
    name: Vec<u8>,
    pending: bool,
    waiter: Option<usize>,
}

struct Endpoint {
    name: Vec<u8>,
    queue: VecDeque<(usize, Vec<u8>)>,
    receivers: VecDeque<usize>,
    /// The thread that last polled it and found nothing: a call ends that thread's sleep.
    poller: Option<usize>,
    /// A server has received on it.
    served: bool,
    /// The page serves it (`endpoint_host`): a call is queued and the page rung, and the page takes it and answers it with `host_take` and `host_reply`.
    host: bool,
}

struct Kernel {
    procs: Vec<Proc>,
    threads: Vec<Thread>,
    endpoints: Vec<Endpoint>,
    regions: Vec<Region>,
    devices: Vec<Device>,
    lines: Vec<Line>,
    /// The GPU memory processes said they wrote since the page's GPU service last took the list (crates/sys gpu `wrote`): (address, bytes).
    wrote: Vec<(u32, u32)>,
    /// The apps' surfaces: the region they lie in (`surfaces`), and its slots.
    surfaces: Option<usize>,
    slots: Vec<Surface>,
    /// The number base and the language as the device's kernel keeps them (kernel base.rs, lang.rs): this device's own, and whether it goes by its own and not the identity's. No identity's service runs in the page, so the identity has neither.
    base: (u8, bool),
    lang: (u16, bool),
    /// Said once: a preference is applied and not kept.
    unkept: bool,
    /// The words registered for the slots' bell (`BELL_SLOTS`), and the display's word for the app in front (`BELL_FRONT`), which is read and never written.
    slot_bells: Vec<u32>,
    front: u32,
    /// The GPU memory processes named apart (crates/sys gpu `apart`), not yet taken by the page: (address, bytes).
    apart: Vec<(u32, u32)>,
    /// The words the page's services watch (`watch`): a wake on one rings the page.
    watched: Vec<u32>,
    /// The device's facts (crates/sys `facts`), a word each, as the page set them.
    facts: [u64; FACTS],
    /// Where the next region goes, and where the regions' part of the memory ends.
    region_next: usize,
    region_end: usize,
    /// The next reply token's number.
    serial: u64,
    /// The calls nothing answers yet, said once each: (number, op).
    unanswered: Vec<(u64, u64)>,
}

static K: SpinLock<Option<Kernel>> = SpinLock::new(None);
/// The moment `boot` was called, in the host's microseconds: the counter's zero.
static T0: SpinLock<f64> = SpinLock::new(0.);

/// This worker's thread; none on the page's own instance.
#[thread_local]
static CUR: Cell<usize> = Cell::new(usize::MAX);
/// The second register of this thread's last call.
#[thread_local]
static X1: Cell<u64> = Cell::new(0);
/// Where this thread's process was given its input (`start_grants`).
#[thread_local]
static INPUT: Cell<(u32, u32)> = Cell::new((0, 0));

fn with<R>(f: impl FnOnce(&mut Kernel) -> R) -> R {
    let mut g = K.lock();
    f(g.as_mut().expect("the kernel is not booted"))
}

fn say(text: &[u8]) {
    unsafe { host::log(text.as_ptr(), text.len() as u32) };
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    use core::fmt::Write;
    struct Line(Vec<u8>);
    impl Write for Line {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            self.0.extend_from_slice(s.as_bytes());
            Ok(())
        }
    }
    let mut l = Line(Vec::new());
    let _ = write!(l, "kernel: PANIC {info}");
    say(&l.0);
    core::arch::wasm32::unreachable()
}

/// A caller's bytes, copied from where they lie: an arc offset is an address in the one memory.
/// A length or an offset past the memory traps, as the device's kernel ends a process that names memory it does not hold.
fn uread(off: u64, len: usize) -> Vec<u8> {
    unsafe { core::slice::from_raw_parts(off as usize as *const u8, len) }.to_vec()
}

fn uwrite(off: u64, bytes: &[u8]) {
    unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), off as usize as *mut u8, bytes.len()) };
}

fn utoken(off: u64) -> [u8; 32] {
    unsafe { (off as usize as *const [u8; 32]).read_unaligned() }
}

/// Microseconds since boot: the counter every payload reads (`now`, at `freq` a second).
fn clock() -> u64 {
    (unsafe { host::now_us() } - *T0.lock()) as u64
}

/// The killswitch, as the threads see it. A browser ends a worker that is inside a program up to two seconds after the page asks (Chrome's forced end), so the page cannot take a thread for stopped because it was told to stop, and it starts no new kernel over memory a thread may still write.
/// Two words under the kernel's place, where no clearing reaches: the number of the kernel now (the page adds one at the killswitch, host/kernel.js `kill`), and how many threads are running, which is every thread not asleep in `park`.
/// A thread of a kernel that is gone ends itself at its next call or as it wakes, touching nothing of the kernel's on the way, and the page starts the next kernel when none runs.
const LIFE_AT: usize = 0xF0_0000;
fn life() -> &'static AtomicU32 {
    // SAFETY: a word of the one memory no module's image or heap holds (tools/web-os.sh: the kernel's place starts a megabyte higher).
    unsafe { &*(LIFE_AT as *const AtomicU32) }
}
fn running() -> &'static AtomicU32 {
    // SAFETY: as `life`, the next word.
    unsafe { &*((LIFE_AT + 4) as *const AtomicU32) }
}
/// This thread's kernel is gone.
fn gone() -> bool {
    unsafe { host::life() != life().load(Ordering::Acquire) }
}
/// A running thread stops being one; the page is woken if it waits for that.
fn rest() {
    running().fetch_sub(1, Ordering::AcqRel);
    if gone() {
        unsafe { core::arch::wasm32::memory_atomic_notify(running().as_ptr() as *mut i32, 1) };
    }
}

/// Sleep until `unpark` or the counter reaches `deadline` (0: none): whether it was an unpark.
fn park(w: &AtomicU32, deadline: u64) -> bool {
    loop {
        if w.swap(0, Ordering::AcqRel) != 0 {
            return true;
        }
        let timeout = if deadline == 0 {
            -1
        } else {
            let now = clock();
            if now >= deadline {
                return false;
            }
            ((deadline - now) * 1000) as i64
        };
        rest();
        unsafe { core::arch::wasm32::memory_atomic_wait32(w.as_ptr() as *mut i32, 0, timeout) };
        // Woken under a later kernel (a timeout, or a wake meant for whoever has this word now): it ends here, before `w` or anything else of the kernel's is read.
        if gone() {
            unsafe { host::end_thread() }
        }
        running().fetch_add(1, Ordering::AcqRel);
    }
}

fn unpark(w: &AtomicU32) {
    w.store(1, Ordering::Release);
    // Every waiter on the word, not one: a thread of a kernel that is gone may still sleep on this address (the next kernel's heap gives the same addresses out again), and a wake for one would go to it, first in the line, and be lost. Woken, it ends itself (`park`).
    unsafe { core::arch::wasm32::memory_atomic_notify(w.as_ptr() as *mut i32, u32::MAX) };
}

/// A call waits on an endpoint thread `t` polls.
fn polled(k: &Kernel, t: usize) -> bool {
    k.endpoints.iter().any(|e| e.poller == Some(t) && !e.queue.is_empty())
}

/// Process `p`'s console text: whole lines to the page, each under the process's name, the rest kept for the line's end.
fn console(p: usize, text: &[u8]) {
    let lines = with(|k| {
        let pr = &mut k.procs[p];
        let mut out = Vec::new();
        for &c in text {
            if c == b'\n' {
                let mut l = pr.name.clone();
                l.extend_from_slice(b": ");
                l.append(&mut pr.line);
                out.push(l);
            } else {
                pr.line.push(c);
            }
        }
        out
    });
    for l in lines {
        say(&l);
    }
}

fn sys_call(cap: u64, moff: u64, mlen: u64, roff: u64, rcap: u64) -> u64 {
    let me = CUR.get();
    let Some((kind, rights, index)) = parse(&utoken(cap)) else { return ERR };
    let (live, long, room) = (rcap & CALL_LIVE != 0, rcap & CALL_LONG != 0, (rcap & !(CALL_LIVE | CALL_LONG)) as usize);
    match kind {
        T_CONSOLE => {
            let text = uread(moff, mlen as usize);
            let p = with(|k| k.threads[me].proc);
            console(p, &text);
            // WHY the min: the reply's room is the caller's own number; the console answers two bytes and writes no more than it was given room for.
            let n = room.min(2);
            uwrite(roff, &b"ok"[..n]);
            n as u64
        }
        T_ENDPOINT if rights & RIGHT_SEND != 0 => {
            let msg = uread(moff, mlen as usize);
            let wake = {
                let mut g = K.lock();
                let k = g.as_mut().unwrap();
                let ep = &mut k.endpoints[index as usize];
                // No server has received on it and the caller will not wait for one (process.rs CALL_LIVE).
                if live && !ep.served {
                    return ERR;
                }
                ep.queue.push_back((me, msg));
                let server = ep.receivers.pop_front().or(ep.poller);
                let hosted = ep.host;
                k.threads[me].state = State::Calling;
                k.threads[me].reply = None;
                if let Some(s) = server {
                    unpark(k.threads[s].wake);
                }
                (k.threads[me].wake, hosted)
            };
            let (wake, hosted) = wake;
            if hosted {
                unsafe { host::ring(0, index as u32) };
            }
            let reply = loop {
                park(wake, 0);
                let mut g = K.lock();
                let t = &mut g.as_mut().unwrap().threads[me];
                if let Some(r) = t.reply.take() {
                    t.state = State::Running;
                    break r;
                }
            };
            match reply {
                Err(()) => ERR,
                Ok(b) => {
                    // WHY the min: both lengths are the processes' own, the server's reply and the caller's room; a reply longer than the room is cut to it, as the device's kernel cuts it, and a caller that asked is told its whole length.
                    let n = b.len().min(room);
                    uwrite(roff, &b[..n]);
                    if long && n < b.len() { TOO_LONG | b.len() as u64 } else { n as u64 }
                }
            }
        }
        _ => ERR,
    }
}

fn sys_recv(cap: u64, boff: u64, blen: u64, toff: u64, flags: u64) -> u64 {
    let me = CUR.get();
    let Some((T_ENDPOINT, rights, index)) = parse(&utoken(cap)) else { return ERR };
    if rights & RIGHT_RECV == 0 {
        return ERR;
    }
    let index = index as usize;
    loop {
        let wake = {
            let mut g = K.lock();
            let k = g.as_mut().unwrap();
            k.endpoints[index].served = true;
            k.endpoints[index].receivers.retain(|&r| r != me);
            let mut taken = None;
            while let Some(len) = k.endpoints[index].queue.front().map(|m| m.1.len()) {
                if len > blen as usize {
                    // A message longer than the buffer is never cut: a server that asked is told its length and it stays first, any other's caller is refused (process.rs `deliver`).
                    if flags & RECV_LONG != 0 {
                        return TOO_LONG | len as u64;
                    }
                    let (caller, _) = k.endpoints[index].queue.pop_front().unwrap();
                    k.threads[caller].reply = Some(Err(()));
                    unpark(k.threads[caller].wake);
                    continue;
                }
                let (caller, msg) = k.endpoints[index].queue.pop_front().unwrap();
                let serial = k.serial;
                k.serial += 1;
                let p = k.threads[me].proc;
                k.procs[p].replies.push((serial, caller));
                k.threads[me].state = State::Running;
                taken = Some((msg, serial));
                break;
            }
            if let Some((msg, serial)) = taken {
                drop(g);
                uwrite(boff, &msg);
                uwrite(toff, &token(T_REPLY, 0, serial));
                return msg.len() as u64;
            }
            if flags & 1 != 0 {
                k.endpoints[index].poller = Some(me);
                return NOTHING;
            }
            k.endpoints[index].receivers.push_back(me);
            k.threads[me].state = State::Receiving;
            k.threads[me].wake
        };
        park(wake, 0);
    }
}

fn sys_reply(toff: u64, moff: u64, mlen: u64) -> u64 {
    let me = CUR.get();
    let Some((T_REPLY, _, serial)) = parse(&utoken(toff)) else { return ERR };
    let msg = uread(moff, mlen as usize);
    let rung = with(|k| {
        let p = k.threads[me].proc;
        // Single use: the token's number leaves the process's list as it is answered.
        let Some(i) = k.procs[p].replies.iter().position(|r| r.0 == serial) else { return ERR };
        let (_, caller) = k.procs[p].replies.swap_remove(i);
        k.threads[caller].reply = Some(Ok(msg));
        unpark(k.threads[caller].wake);
        if k.threads[caller].host { caller as u64 } else { NOTHING }
    });
    // The page's own call: the page is rung once the kernel's lock is let go.
    match rung {
        ERR => ERR,
        NOTHING => 0,
        t => {
            unsafe { host::ring(2, t as u32) };
            0
        }
    }
}

/// Who is behind a call this process holds, by its reply token (process.rs SYS_CALLER): what it holds (`what` 0), or which process it is (`what` 1: a number no other process gets, marked with bit 63, crates/sys `CALLER_PROCESS`). NOTHING for a call already answered or a caller that ended.
fn sys_caller(toff: u64, what: u64) -> u64 {
    let me = CUR.get();
    let Some((T_REPLY, _, serial)) = parse(&utoken(toff)) else { return ERR };
    with(|k| {
        let p = k.threads[me].proc;
        let Some(&(_, caller)) = k.procs[p].replies.iter().find(|r| r.0 == serial) else { return NOTHING };
        let cp = k.threads[caller].proc;
        match what {
            0 => k.procs[cp].holds,
            1 => 1 << 63 | (cp as u64 + 1),
            _ => ERR,
        }
    })
}

fn sys_wait(woff: u64, expected: u64, deadline: u64, flags: u64) -> u64 {
    let me = CUR.get();
    let calls = flags & 2 != 0;
    let wake = {
        let mut g = K.lock();
        let k = g.as_mut().unwrap();
        // The word is read under the kernel's lock, which a wake takes too: a wake after this read finds the thread waiting.
        if unsafe { (*(woff as usize as *const core::sync::atomic::AtomicU64)).load(Ordering::Acquire) } != expected {
            return 1;
        }
        if deadline != 0 && deadline <= clock() {
            return 2;
        }
        if calls && polled(k, me) {
            return 3;
        }
        let t = &mut k.threads[me];
        t.state = State::Waiting(woff, calls);
        t.woken = false;
        t.wake
    };
    loop {
        let rung = park(wake, deadline);
        let mut g = K.lock();
        let k = g.as_mut().unwrap();
        let r = if k.threads[me].woken {
            0
        } else if calls && polled(k, me) {
            3
        } else if !rung {
            2
        } else {
            continue;
        };
        k.threads[me].state = State::Running;
        return r;
    }
}

fn sys_wake(woff: u64, count: u64) -> u64 {
    let me = CUR.get();
    let (n, watched) = with(|k| {
        let p = k.threads[me].proc;
        (wake(k, Some(p), woff, count), k.watched.contains(&(woff as u32)))
    });
    if watched {
        unsafe { host::ring(1, woff as u32) };
    }
    n
}

/// Up to `count` threads waiting on the word at `woff` woken, of process `p` alone or of any (the page's services wake a client on a word of memory they share with it): how many.
fn wake(k: &mut Kernel, p: Option<usize>, woff: u64, count: u64) -> u64 {
    let mut n = 0;
    for t in k.threads.iter_mut() {
        if n >= count {
            break;
        }
        if p.is_none_or(|p| t.proc == p) && matches!(t.state, State::Waiting(a, _) if a == woff) {
            t.state = State::Running;
            t.woken = true;
            unpark(t.wake);
            n += 1;
        }
    }
    n
}

fn sys_sleep(deadline: u64) -> u64 {
    let me = CUR.get();
    let wake = {
        let mut g = K.lock();
        let k = g.as_mut().unwrap();
        if polled(k, me) {
            return 1;
        }
        if deadline <= clock() {
            // A deadline already passed is a yield (process.rs SYS_SLEEP); every thread here has a worker of its own, so there is no one to make way for.
            return 0;
        }
        k.threads[me].state = State::Sleeping;
        k.threads[me].wake
    };
    loop {
        let rung = park(wake, deadline);
        let mut g = K.lock();
        let k = g.as_mut().unwrap();
        let r = if polled(k, me) {
            1
        } else if !rung {
            0
        } else {
            continue;
        };
        k.threads[me].state = State::Running;
        return r;
    }
}

/// The caller's arc grows, or says its size (process.rs `arc_call`): its top moves up inside its place in the memory, whose bytes there are zero and no one's until then.
/// It never moves down: a top given back and taken again would hand out bytes no longer zero, and the memory under it is the page's either way.
fn sys_arc(op: u64, n: u64) -> u64 {
    let me = CUR.get();
    with(|k| {
        let p = &mut k.procs[k.threads[me].proc];
        match op {
            0 => {
                let new = p.top + ((n as usize + 0xFFFF) & !0xFFFF);
                // WHY the test: the process's place ends where the next one's begins; past it the grow is refused with the ceiling's reason (crates/sys `arc::WHY_CEILING`), as the device refuses one past what it has.
                if new > p.end {
                    X1.set(1);
                    return ERR;
                }
                X1.set(p.top as u64);
                p.top = new;
                p.mark.store(new as u32, Ordering::Release);
                new as u64
            }
            1 => {
                X1.set(p.top as u64);
                p.top as u64
            }
            2 => {
                X1.set(p.end as u64);
                p.top as u64
            }
            _ => ERR,
        }
    })
}

/// A region's address, or its size (process.rs SYS_DMA, x1 0 and 1): the same for every holder.
/// And a GPU block grown in place to 2 to the `n` bytes (x1 2, crates/sys `gpu_block_ask`): its size after, which is at least what it held.
fn sys_dma(cap: u64, op: u64, n: u64) -> u64 {
    let Some((T_REGION, _, index)) = parse(&utoken(cap)) else { return ERR };
    with(|k| {
        let r = &mut k.regions[index as usize];
        match op {
            0 => (r.base + r.porch) as u64,
            1 => r.bytes as u64,
            2 => {
                // WHY the two tests: the power is the caller's number; one a shift cannot take, or a size past the addresses kept for the region, is refused as the device refuses a block past what it can give.
                if n >= 32 || 1usize << n > r.reserve {
                    return ERR;
                }
                if 1usize << n > r.bytes {
                    r.bytes = 1 << n;
                    r.mark.store((r.base + r.bytes) as u32, Ordering::Release);
                }
                r.bytes as u64
            }
            _ => ERR,
        }
    })
}

/// A register of a hardware grant read (process.rs SYS_MMIO_READ) or written: the word the page or the driver last put there.
fn sys_mmio(cap: u64, offset: u64, write: Option<u32>) -> u64 {
    let Some((T_DEVICE, _, index)) = parse(&utoken(cap)) else { return ERR };
    with(|k| {
        let w = &mut k.devices[index as usize].words;
        let i = (offset / 4) as usize;
        // WHY the test: the offset is the driver's, and a register past the grant's end is refused as the device's kernel refuses it; without it the kernel would stop on an index out of range for a driver's mistake.
        if i >= w.len() {
            return ERR;
        }
        match write {
            Some(v) => {
                w[i] = v;
                0
            }
            None => w[i] as u64,
        }
    })
}

/// The facts into the caller's buffer (process.rs SYS_FACTS): as many whole bytes of them as it has room for.
fn sys_facts(boff: u64, blen: u64) -> u64 {
    let mut b = Vec::with_capacity(FACTS * 8);
    with(|k| k.facts.iter().for_each(|f| b.extend_from_slice(&f.to_le_bytes())));
    // WHY the cut: the buffer is the caller's and may be shorter than the facts (a build from before a fact was added); writing past it would overwrite the caller's memory.
    b.truncate(blen as usize);
    uwrite(boff, &b);
    b.len() as u64
}

/// Wait for a line (process.rs SYS_IRQ_WAIT): 0 when it was raised, 2 at the deadline or for a call waiting on an endpoint this thread polls.
fn sys_irq_wait(cap: u64, deadline: u64) -> u64 {
    let Some((T_LINE, _, index)) = parse(&utoken(cap)) else { return ERR };
    let me = CUR.get();
    let wake = {
        let mut g = K.lock();
        let k = g.as_mut().unwrap();
        if core::mem::take(&mut k.lines[index as usize].pending) {
            return 0;
        }
        if polled(k, me) || (deadline != 0 && deadline <= clock()) {
            return 2;
        }
        k.lines[index as usize].waiter = Some(me);
        k.threads[me].state = State::Sleeping;
        k.threads[me].wake
    };
    loop {
        let rung = park(wake, deadline);
        let mut g = K.lock();
        let k = g.as_mut().unwrap();
        let r = if core::mem::take(&mut k.lines[index as usize].pending) {
            0
        } else if polled(k, me) || !rung {
            2
        } else {
            continue;
        };
        k.lines[index as usize].waiter = None;
        k.threads[me].state = State::Running;
        return r;
    }
}

/// The slots' bell's word (crates/sys `surface_generation`): bits 4k to 4k + 3 slot k's generation while a live process holds it, 0 otherwise.
fn slots_word(k: &Kernel) -> u64 {
    k.slots.iter().enumerate().fold(0, |w, (i, s)| w | (if s.owner.is_some() { s.generation as u64 } else { 0 }) << (4 * i))
}

/// The slots changed hands: every word registered for their bell written and whoever waits on one woken.
fn slots_ring(k: &mut Kernel) {
    let w = slots_word(k);
    for i in 0..k.slot_bells.len() {
        let at = k.slot_bells[i];
        // SAFETY: the word is a process's own AtomicU64 in the one memory, registered by its `bell` call.
        unsafe { AtomicU64::from_ptr(at as usize as *mut u64) }.store(w, Ordering::Release);
        wake(k, None, at as u64, u64::MAX);
    }
}

/// A doorbell registered (process.rs SYS_BELL): the slots' word written now and at every change of hands, the display's word for the app in front kept to be read.
fn sys_bell(source: u64, woff: u64) -> u64 {
    with(|k| {
        if source == BELL_FRONT {
            k.front = woff as u32;
        } else {
            k.slot_bells.push(woff as u32);
            slots_ring(k);
        }
        0
    })
}

/// Preference `index` into every process's preferences (process.rs `set_pref`; crates/sys `PREFS`, `PREFS_HI`): each reads it on its next frame.
fn pref_put(k: &mut Kernel, index: usize, value: u8) {
    // The two blocks: 0 to 31 from G#FC0, 32 to 47 from G#FB0, in the page kept from G#FA0.
    let at = if index < 32 { 0x20 + index } else { 0x10 + (index & 15) };
    for p in k.procs.iter_mut() {
        p.page[at] = value;
    }
}

/// Whether this thread's process holds the Settings right by the token at `toff` (process.rs: `Object::Settings` with the send right).
fn settings(toff: u64) -> bool {
    matches!(parse(&utoken(toff)), Some((T_SETTINGS, r, _)) if r & RIGHT_SEND != 0)
}

/// A preference applied and not kept, said once: the page has no vault yet, where the device keeps the settings document, and the device's kernel refuses a set it cannot keep.
fn unkept(k: &mut Kernel) {
    if !k.unkept {
        k.unkept = true;
        say(b"kernel: a setting is applied and not kept: the page has no vault yet, so it is gone when the page starts again\n");
    }
}

/// A preference set by a Settings holder (process.rs SYS_SET_PREF): `index` in the low byte, bit 8 a slider under a finger (applied, never kept).
/// The device's check of the value against what the preference takes (`pref_valid`) is not made here: the map is the one holder, and sends what its pages offer.
fn sys_set_pref(toff: u64, index: u64, value: u64) -> u64 {
    // WHY the tests: the index is the caller's, and one past the two blocks (48) or with bits above the live flag is refused as the device refuses it.
    if !settings(toff) || index >> 9 != 0 || index & 0xFF >= 48 {
        return ERR;
    }
    with(|k| {
        if index & 0xFF == 0 {
            // The number base is the device's own choice (base.rs `set_device`).
            k.base.0 = value as u8;
        }
        pref_put(k, (index & 0xFF) as usize, value as u8);
        if index >> 8 == 0 {
            unkept(k);
        }
        0
    })
}

/// The number base (process.rs SYS_BASE): 0 this device's own, 1 whether it goes by its own, 3 the state's word (base.rs `word`: in effect, the device's, the identity's, own).
fn sys_base(op: u64, a: u64, b: u64) -> u64 {
    match op {
        0 | 1 if !settings(a) => ERR,
        0 => sys_set_pref(a, 0, b),
        1 => with(|k| {
            k.base.1 = b == 1;
            unkept(k);
            0
        }),
        3 => with(|k| k.base.0 as u64 | (k.base.0 as u64) << 8 | (k.base.1 as u64) << 24),
        _ => ERR,
    }
}

/// The language (process.rs SYS_LANG, kernel lang.rs): 0 this device's own, a code under 26 cubed, 1 whether it goes by its own; the state into every process's preferences (lang.rs `publish`).
fn sys_lang(op: u64, a: u64, b: u64) -> u64 {
    // WHY the tests: the code is the caller's (lang.rs `valid`), and the calls are a Settings holder's.
    if op > 1 || !settings(a) || (op == 0 && b >= 26 * 26 * 26) {
        return ERR;
    }
    with(|k| {
        if op == 0 {
            k.lang.0 = b as u16;
        } else {
            k.lang.1 = b == 1;
        }
        let d = k.lang.0.to_le_bytes();
        // In effect: the device's, there being no identity's. Preferences 32 and 33 in effect, 34 and 35 the device's, 36 and 37 the identity's, 38 own.
        for (index, v) in [(32, d[0]), (33, d[1]), (34, d[0]), (35, d[1]), (36, 0), (37, 0), (38, k.lang.1 as u8)] {
            pref_put(k, index, v);
        }
        unkept(k);
        0
    })
}

fn sys_exit(code: u64) -> ! {
    let me = CUR.get();
    let p = with(|k| {
        let p = k.threads[me].proc;
        k.procs[p].alive = false;
        // Whoever waits on an answer from it is refused.
        let waiting = core::mem::take(&mut k.procs[p].replies);
        for &(_, caller) in &waiting {
            k.threads[caller].reply = Some(Err(()));
            unpark(k.threads[caller].wake);
        }
        // Its surfaces are nobody's from here, and the slots' bell says so (process.rs: however a process ended).
        let mut freed = false;
        for (i, s) in k.slots.iter_mut().enumerate() {
            if s.owner == Some(p) {
                s.owner = None;
                k.procs[p].holds &= !(1 << (CALLER_SURFACE0 + i as u32));
                freed = true;
            }
        }
        if freed {
            slots_ring(k);
        }
        p
    });
    console(p, b"ended\n");
    // Its other threads are ended by the page where they stand: one of them that was running stays counted, and the next start from cold waits out the browser's two seconds for it.
    rest();
    unsafe { host::exit(p as u32, code) }
}

fn sys_panic(moff: u64, mlen: u64, foff: u64, flen: u64, at: u64) -> u64 {
    let me = CUR.get();
    let p = with(|k| k.threads[me].proc);
    let mut l = Vec::from(&b"PANIC "[..]);
    l.extend_from_slice(&uread(moff, mlen as usize));
    l.extend_from_slice(b" at ");
    l.extend_from_slice(&uread(foff, flen as usize));
    l.push(b':');
    decimal(&mut l, at & 0xFFFF_FFFF);
    l.push(b'\n');
    console(p, &l);
    0
}

/// A number as the house writes one: `A#` and its decimal digits.
fn decimal(out: &mut Vec<u8>, mut v: u64) {
    out.extend_from_slice(b"A#");
    let at = out.len();
    loop {
        out.insert(at, b'0' + (v % 10) as u8);
        v /= 10;
        if v == 0 {
            break;
        }
    }
}

/// The kernel's call `n` (crates/sys `svc`, thru toka's `syscall`).
#[unsafe(no_mangle)]
pub extern "C" fn syscall(n: u64, a0: u64, a1: u64, a2: u64, a3: u64, a4: u64, _a5: u64) -> u64 {
    // After the killswitch nothing is answered: the thread ends here.
    if gone() {
        rest();
        unsafe { host::end_thread() }
    }
    match n {
        nr::EXIT => sys_exit(a0),
        nr::THREAD_EXIT => {
            // The last thread of a process ends the process (crates/sys `thread_exit`).
            let me = CUR.get();
            let last = with(|k| {
                k.threads[me].alive = false;
                let p = k.threads[me].proc;
                !k.threads.iter().any(|t| t.proc == p && t.alive)
            });
            if last {
                sys_exit(a0)
            }
            rest();
            unsafe { host::end_thread() }
        }
        nr::CALL => sys_call(a0, a1, a2, a3, a4),
        nr::RECV => sys_recv(a0, a1, a2, a3, a4),
        nr::REPLY => sys_reply(a0, a1, a2),
        nr::SLEEP => sys_sleep(a0),
        nr::WAIT => sys_wait(a0, a1, a2, a3),
        nr::WAKE => sys_wake(a0, a1),
        nr::ARC => sys_arc(a0, a1),
        nr::DMA if a1 < 3 => sys_dma(a0, a1, a2),
        nr::PANIC => sys_panic(a0, a1, a2, a3, a4),
        nr::THREAD_SPAWN => {
            let me = CUR.get();
            let (p, t) = with(|k| {
                let p = k.threads[me].proc;
                (p, thread(k, p))
            });
            unsafe { host::spawn_thread(p as u32, t as u32, a0 as u32, (a1 & !15) as u32, a2) };
            0
        }
        nr::MMIO_READ => sys_mmio(a0, a1, None),
        nr::MMIO_WRITE => sys_mmio(a0, a1, Some(a2 as u32)),
        nr::FACTS => sys_facts(a0, a1),
        nr::CALLER if a2 < 2 => sys_caller(a0, a2),
        nr::WROTE => with(|k| {
            // The third word: 0 written, 1 named apart.
            if a2 == 1 { k.apart.push((a0 as u32, a1 as u32)) } else { k.wrote.push((a0 as u32, a1 as u32)) }
            0
        }),
        nr::IRQ_WAIT => sys_irq_wait(a0, a1),
        nr::SET_PREF => sys_set_pref(a0, a1, a2),
        nr::BASE => sys_base(a0, a1, a2),
        nr::LANG => sys_lang(a0, a1, a2),
        // The other bells' sources have nothing behind them in the page yet, and are said unanswered as any call is.
        nr::BELL if a0 == BELL_SLOTS || a0 == BELL_FRONT => sys_bell(a0, a1),
        // A line is masked from its raise to its holder's wait, which is this kernel's `pending`: the ack has nothing left to do.
        nr::IRQ_ACK if matches!(parse(&utoken(a0)), Some((T_LINE, _, _))) => 0,
        // A switch (process.rs SYS_POWER): the page's hardware has no rails, so on and off both succeed.
        nr::POWER if matches!(parse(&utoken(a0)), Some((T_SWITCH, _, _))) => 0,
        // Every thread has a worker of its own, so there are no cores to choose among (process.rs SYS_PIN).
        nr::THREAD_NAME | nr::PET | nr::PIN => 0,
        _ => {
            let me = CUR.get();
            let first = with(|k| {
                let seen = k.unanswered.contains(&(n, a0));
                if !seen {
                    k.unanswered.push((n, a0));
                }
                (!seen).then(|| k.threads[me].proc)
            });
            if let Some(p) = first {
                let mut l = Vec::from(&b"kernel: call "[..]);
                decimal(&mut l, n);
                l.extend_from_slice(b" (first argument ");
                decimal(&mut l, a0);
                l.extend_from_slice(b") is not answered yet\n");
                console(p, &l);
            }
            ERR
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn syscall_x1() -> u64 {
    X1.get()
}

/// Memory 0's address as an arc offset: here the arc is the memory, from its first byte.
#[unsafe(no_mangle)]
pub extern "C" fn arc_offset(p: u32) -> u64 {
    p as u64
}

/// A byte of the arc. The first page is the grants page's fixed part, which the kernel holds for the process (the preferences, the time anchor); past it, the process's memory.
#[unsafe(no_mangle)]
pub extern "C" fn arc_load8(at: u64) -> u32 {
    if at < 0x1000 {
        let me = CUR.get();
        // WHY the test: the offset is the process's own, and only G#FA0 on is kept; under it the page reads zero, as a page no one wrote.
        return if at >= 0xFA0 { with(|k| k.procs[k.threads[me].proc].page[(at - 0xFA0) as usize]) as u32 } else { 0 };
    }
    unsafe { (at as usize as *const u8).read() as u32 }
}

#[unsafe(no_mangle)]
pub extern "C" fn arc_load64(at: u64) -> u64 {
    let mut w = [0u8; 8];
    if at < 0x1000 {
        for (i, b) in w.iter_mut().enumerate() {
            *b = arc_load8(at + i as u64) as u8;
        }
        return u64::from_le_bytes(w);
    }
    unsafe { (at as usize as *const u64).read_unaligned() }
}

#[unsafe(no_mangle)]
pub extern "C" fn now() -> u64 {
    clock()
}

/// The counter's rate: microseconds, the finest a page's clock tells.
#[unsafe(no_mangle)]
pub extern "C" fn freq() -> u64 {
    1_000_000
}

// What the page calls, on its own instance and on each worker's.

/// Once, by the page, before anything else: the kernel's place in the memory ends at `end`, and the regions lie from `regions` to `regions_end`.
#[unsafe(no_mangle)]
pub extern "C" fn boot(end: u32, regions: u32, regions_end: u32) {
    unsafe extern "C" {
        static __heap_base: u8;
    }
    // The heap's first piece: from the image's end to the next megabyte past it.
    let base = (&raw const __heap_base) as usize;
    let top = (base + (2 << 20)) & !((1 << 20) - 1);
    KTOP.store(top, Ordering::Release);
    KEND.store(end as usize, Ordering::Release);
    unsafe { ALLOC.init(base, top, 0) };
    *T0.lock() = unsafe { host::now_us() };
    *K.lock() = Some(Kernel { procs: Vec::new(), threads: Vec::new(), endpoints: Vec::new(), regions: Vec::new(), devices: Vec::new(), lines: Vec::new(), wrote: Vec::new(), surfaces: None, slots: Vec::new(), slot_bells: Vec::new(), front: 0, base: (12, true), lang: (0, true), unkept: false, apart: Vec::new(), watched: Vec::new(), facts: [0; FACTS], region_next: regions as usize, region_end: regions_end as usize, serial: 0, unanswered: Vec::new() });
}

/// What of the memory has been written since `boot`, for the page to clear before it starts the kernel again (host/kernel.js `cold`): where the kernel's own heap ends, and for each region and process a word that holds where its written part ends (`mark`).
/// The words are read by the page after the killswitch, when a thread ended mid-call may hold the kernel's lock for ever: so they are atomics the page reads from the memory itself, their addresses asked while the kernel still ran, and no call of these takes the lock but the two that give an address.
#[unsafe(no_mangle)]
pub extern "C" fn ktop() -> u32 {
    KTOP.load(Ordering::Acquire) as u32
}

/// A word of the kernel's heap for one region's or process's end, never freed: the kernel's heap is cleared whole with the rest.
fn mark(end: usize) -> &'static AtomicU32 {
    alloc::boxed::Box::leak(alloc::boxed::Box::new(AtomicU32::new(end as u32)))
}

/// The address of the word holding where region `i`'s bytes end.
#[unsafe(no_mangle)]
pub extern "C" fn region_mark(i: u32) -> u32 {
    with(|k| k.regions[i as usize].mark as *const AtomicU32 as u32)
}

/// The address of the word holding where process `pid`'s arc ends (its image's end until it starts).
#[unsafe(no_mangle)]
pub extern "C" fn proc_mark(pid: u32) -> u32 {
    with(|k| k.procs[pid as usize].mark as *const AtomicU32 as u32)
}

/// Kernel memory for the page: a worker's stack, its thread block, a name on its way in.
#[unsafe(no_mangle)]
pub extern "C" fn kalloc(size: u32, align: u32) -> *mut u8 {
    unsafe { alloc::alloc::alloc_zeroed(core::alloc::Layout::from_size_align(size as usize, align as usize).unwrap()) }
}

#[unsafe(no_mangle)]
pub extern "C" fn kfree(p: *mut u8, size: u32, align: u32) {
    unsafe { alloc::alloc::dealloc(p, core::alloc::Layout::from_size_align(size as usize, align as usize).unwrap()) }
}

fn name_of(p: *const u8, n: u32) -> Vec<u8> {
    unsafe { core::slice::from_raw_parts(p, n as usize) }.to_vec()
}

/// The endpoint of this name, made at its first asking.
#[unsafe(no_mangle)]
pub extern "C" fn endpoint(name: *const u8, len: u32) -> u32 {
    let name = name_of(name, len);
    with(|k| match k.endpoints.iter().position(|e| e.name == name) {
        Some(i) => i as u32,
        None => {
            k.endpoints.push(Endpoint { name, queue: VecDeque::new(), receivers: VecDeque::new(), poller: None, served: false, host: false });
            k.endpoints.len() as u32 - 1
        }
    })
}

/// Endpoint `e` is the page's to serve from now.
#[unsafe(no_mangle)]
pub extern "C" fn endpoint_host(e: u32) {
    with(|k| {
        k.endpoints[e as usize].host = true;
        k.endpoints[e as usize].served = true;
    })
}

/// The page, serving endpoint `e`: its oldest call's message into `buf` (as much as `cap` holds), and at `out` the message's length, the caller's process and the caller's thread, which `host_reply` takes. 0 when no call waits.
#[unsafe(no_mangle)]
pub extern "C" fn host_take(e: u32, buf: *mut u8, cap: u32, out: *mut u32) -> u32 {
    with(|k| {
        let Some((t, msg)) = k.endpoints[e as usize].queue.pop_front() else { return 0 };
        // WHY the min: the buffer is the page's and the message a process's; what does not fit is left out, and the page is told the whole length.
        let n = msg.len().min(cap as usize);
        unsafe {
            core::ptr::copy_nonoverlapping(msg.as_ptr(), buf, n);
            *out = msg.len() as u32;
            *out.add(1) = k.threads[t].proc as u32;
            *out.add(2) = t as u32;
        }
        1
    })
}

/// The page's answer to the call thread `tid` waits in.
#[unsafe(no_mangle)]
pub extern "C" fn host_reply(tid: u32, msg: *const u8, len: u32) {
    let msg = name_of(msg, len);
    with(|k| {
        let t = &mut k.threads[tid as usize];
        if t.state == State::Calling {
            t.reply = Some(Ok(msg));
            unpark(t.wake);
        }
    })
}

/// A thread for the page's own calls (`host_call`), of a process of its own with no memory and nothing held.
#[unsafe(no_mangle)]
pub extern "C" fn host_thread() -> u32 {
    with(|k| {
        // The preferences every process starts with: all zero but the language's own switch (preference 38), since the page has no identity to follow and a device that followed one could set neither its language nor its base.
        let mut page = [0; 0x60];
        page[0x10 + 6] = 1;
        // The base in effect (preference 0, crates/sys `PREF_BASE`) is DMS, tatau's house base, as a device's is until its settings say otherwise (kernel/src/base.rs `STATE`).
        page[0x20] = 12;
        k.procs.push(Proc { name: Vec::from(&b"page"[..]), grants: Vec::new(), input: Vec::new(), page, alive: true, line: Vec::new(), replies: Vec::new(), image: 0, image_end: 0, end: 0, holds: 0, top: 0, mark: mark(0) });
        let t = thread(k, k.procs.len() - 1);
        k.threads[t].host = true;
        t as u32
    })
}

/// The page calls endpoint `e` as its thread `tid` (one call at a time a thread): the message queued and a server woken. The answer rings the page (`host::ring` kind 2), which takes it with `host_answer`.
#[unsafe(no_mangle)]
pub extern "C" fn host_call(tid: u32, e: u32, msg: *const u8, len: u32) {
    let msg = name_of(msg, len);
    with(|k| {
        let ep = &mut k.endpoints[e as usize];
        ep.queue.push_back((tid as usize, msg));
        let server = ep.receivers.pop_front().or(ep.poller);
        k.threads[tid as usize].state = State::Calling;
        k.threads[tid as usize].reply = None;
        if let Some(s) = server {
            unpark(k.threads[s].wake);
        }
    })
}

/// The answer to the page's call as thread `tid`, into `buf` (as much as `cap` holds): its length, or all ones when the call was refused or is not answered yet.
#[unsafe(no_mangle)]
pub extern "C" fn host_answer(tid: u32, buf: *mut u8, cap: u32) -> u32 {
    with(|k| {
        let t = &mut k.threads[tid as usize];
        let Some(r) = t.reply.take() else { return u32::MAX };
        t.state = State::Running;
        let Ok(b) = r else { return u32::MAX };
        // WHY the min: the buffer is the page's and the reply a process's; what does not fit is left out.
        let n = b.len().min(cap as usize);
        unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), buf, n) };
        n as u32
    })
}

/// What process `pid` is said to hold to a server that asks who called (`Proc::holds`), in two halves.
#[unsafe(no_mangle)]
pub extern "C" fn proc_holds(pid: u32, low: u32, high: u32) {
    with(|k| k.procs[pid as usize].holds = low as u64 | (high as u64) << 32)
}

/// The page's GPU service takes the ranges processes said they wrote (`apart` 0) or named apart (1), oldest first, into `out` as (address, bytes) pairs, at most `pairs` of them: how many it was given. It asks again until it is given none.
#[unsafe(no_mangle)]
pub extern "C" fn wrote_take(out: *mut u32, pairs: u32, apart: u32) -> u32 {
    with(|k| {
        let list = if apart == 1 { &mut k.apart } else { &mut k.wrote };
        // WHY the min: the buffer is the page's; what it does not hold stays in the list for the next asking.
        let n = list.len().min(pairs as usize);
        for (i, (at, bytes)) in list.drain(..n).enumerate() {
            unsafe {
                *out.add(2 * i) = at;
                *out.add(2 * i + 1) = bytes;
            }
        }
        n as u32
    })
}

/// The page watches the word at `addr`: a process's wake on it rings the page (`host::ring` kind 1).
#[unsafe(no_mangle)]
pub extern "C" fn watch(addr: u32) {
    with(|k| {
        if !k.watched.contains(&addr) {
            k.watched.push(addr);
        }
    })
}

/// The page wakes up to `count` threads, of any process, waiting on the word at `addr`.
#[unsafe(no_mangle)]
pub extern "C" fn wake_word(addr: u32, count: u32) -> u32 {
    with(|k| wake(k, None, addr as u64, count as u64) as u32)
}

/// Region `i`'s address and its bytes now.
#[unsafe(no_mangle)]
pub extern "C" fn region_base(i: u32) -> u32 {
    with(|k| k.regions[i as usize].base as u32)
}

#[unsafe(no_mangle)]
pub extern "C" fn region_bytes(i: u32) -> u32 {
    with(|k| k.regions[i as usize].bytes as u32)
}

/// The region of this name, `bytes` of the regions' part of the memory with `reserve` bytes of addresses kept for it (what it may grow to), made at its first asking.
#[unsafe(no_mangle)]
pub extern "C" fn region(name: *const u8, len: u32, bytes: u32, reserve: u32) -> u32 {
    let name = name_of(name, len);
    with(|k| match k.regions.iter().position(|r| r.name == name) {
        Some(i) => i as u32,
        None => {
            let base = k.region_next;
            assert!(bytes <= reserve && base + reserve as usize <= k.region_end, "the regions' part of the memory is full");
            k.region_next = base + reserve as usize;
            k.regions.push(Region { name, base, bytes: bytes as usize, reserve: reserve as usize, porch: 0, mark: mark(base + bytes as usize) });
            k.regions.len() as u32 - 1
        }
    })
}

/// The apps' surfaces: a region of `slots` surfaces (crates/sys `SURFACE_BYTES` each), which the display holds whole; its number.
/// The device's kernel keeps sixteen slots of addresses; the page keeps as many as it is asked for, and a process past the last is given none.
#[unsafe(no_mangle)]
pub extern "C" fn surfaces(slots: u32) -> u32 {
    let i = region(b"surfaces".as_ptr(), 8, slots * SURFACE_BYTES as u32, slots * SURFACE_BYTES as u32);
    with(|k| {
        // WHY: the display finds a surface's slot from its address's low bits (payloads/display main.rs `surface_of`), which holds only for a region that starts on a surface's boundary.
        assert!(k.regions[i as usize].base % SURFACE_BYTES == 0, "the surfaces must start on a multiple of a surface's bytes");
        k.surfaces = Some(i as usize);
        k.regions[i as usize].mark.store(k.regions[i as usize].base as u32, Ordering::Release);
        k.slots = (0..slots).map(|_| Surface { owner: None, generation: 0 }).collect();
    });
    i
}

/// A surface for process `pid`, as the device's kernel gives an app one at its start: a free slot under its next generation, the process's holdings saying so (crates/sys `caller_holds_surface`), the slots' bell rung. The surface's region, or all ones with no slot free.
#[unsafe(no_mangle)]
pub extern "C" fn surface(pid: u32) -> u32 {
    with(|k| {
        let (Some(whole), Some(i)) = (k.surfaces, k.slots.iter().position(|s| s.owner.is_none())) else { return u32::MAX };
        // A generation is 1 to 15, 0 being nobody's.
        k.slots[i] = Surface { owner: Some(pid as usize), generation: k.slots[i].generation % 15 + 1 };
        k.procs[pid as usize].holds |= 1 << (CALLER_SURFACE0 + i as u32);
        let base = k.regions[whole].base + i * SURFACE_BYTES;
        k.regions.push(Region { name: Vec::from(&b"surface"[..]), base, bytes: SURFACE_BYTES, reserve: SURFACE_BYTES, porch: PORCH, mark: mark(base + SURFACE_BYTES) });
        slots_ring(k);
        k.regions.len() as u32 - 1
    })
}

/// The display's word for the app window in front (crates/sys `front_word`), 0 before the display registered one.
#[unsafe(no_mangle)]
pub extern "C" fn front() -> u64 {
    // SAFETY: the word is the display's own AtomicU64 in the one memory, registered by its `bell_front` call.
    with(|k| if k.front == 0 { 0 } else { unsafe { AtomicU64::from_ptr(k.front as usize as *mut u64) }.load(Ordering::Acquire) })
}

/// The region behind this thread's process's grant `slot` (docs/TOKA.md "Intrinsics", crates/sys `Handle`): its base and its mask, (0, 0) for a slot that holds no region.
/// A region's addresses are a power of two of bytes wherever a handle is used (a surface).
fn handle(slot: u32) -> (usize, usize) {
    let me = CUR.get();
    with(|k| {
        let p = &k.procs[k.threads[me].proc];
        // WHY the test: the slot is the process's number, and one past its grants holds nothing.
        if slot as usize >= p.grants.len() {
            return (0, 0);
        }
        match parse(&p.grants[slot as usize]) {
            Some((T_REGION, _, i)) => (k.regions[i as usize].base, k.regions[i as usize].reserve - 1),
            _ => (0, 0),
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn handle_base(slot: u32) -> u64 {
    handle(slot).0 as u64
}
#[unsafe(no_mangle)]
pub extern "C" fn handle_mask(slot: u32) -> u64 {
    handle(slot).1 as u64
}
/// Where handle `slot`'s offset `off` lies: the offset masked, as the device's instruction forms mask it, so no access leaves the region.
fn handle_at(slot: u32, off: u64) -> usize {
    let (base, mask) = handle(slot);
    assert!(base != 0, "an access thru a handle that holds no region");
    base + (off as usize & mask)
}
#[unsafe(no_mangle)]
pub extern "C" fn handle_load8(slot: u32, off: u64) -> u32 {
    unsafe { (handle_at(slot, off) as *const u8).read() as u32 }
}
#[unsafe(no_mangle)]
pub extern "C" fn handle_load32(slot: u32, off: u64) -> u32 {
    unsafe { (handle_at(slot, off) as *const u32).read_unaligned() }
}
#[unsafe(no_mangle)]
pub extern "C" fn handle_load64(slot: u32, off: u64) -> u64 {
    unsafe { (handle_at(slot, off) as *const u64).read_unaligned() }
}
#[unsafe(no_mangle)]
pub extern "C" fn handle_store8(slot: u32, off: u64, v: u32) {
    unsafe { (handle_at(slot, off) as *mut u8).write(v as u8) }
}
#[unsafe(no_mangle)]
pub extern "C" fn handle_store32(slot: u32, off: u64, v: u32) {
    unsafe { (handle_at(slot, off) as *mut u32).write_unaligned(v) }
}
#[unsafe(no_mangle)]
pub extern "C" fn handle_store64(slot: u32, off: u64, v: u64) {
    unsafe { (handle_at(slot, off) as *mut u64).write_unaligned(v) }
}

/// The device's body round a glass `w` by `h` whose corners have glass radius `radius` (payloads/display main.rs `GLASS_RADIUS`), `rim` pixels wider on every side: two bytes a pixel into `out`, the edge's coverage and the hairline's α, each a 256th.
/// The glass's own corners carried out by the rim, as tools/web-deck chrome/paint.rs `body` carries them (owner, 2026-12-16: "Body too, yes, ideally with our own curve drawing code since I want the device to have a continuous derivitive so just like the inset trim"): each corner the trim's superellipse with the rim added to its radius, at the trim's exponent, walked by the fluor walk the trim is walked by.
#[unsafe(no_mangle)]
pub extern "C" fn body(w: u32, h: u32, rim: u32, radius: f32, out: *mut u8) {
    use fluor::paint::edge::{compute_squircle_crossings, glass_corner_params, walk_window_edges, EdgeSide};
    let (bw, bh) = (w + 2 * rim, h + 2 * rim);
    let (rs, rb, n) = glass_corner_params(radius, w as f32, h as f32);
    let (ss, cs) = compute_squircle_crossings(rs + rim as f32, n);
    let (sb, cb) = compute_squircle_crossings(rb + rim as f32, n);
    // SAFETY: the page lends two bytes a pixel of the body (host/kernel.js `body`).
    let px = unsafe { core::slice::from_raw_parts_mut(out as *mut [u8; 2], (bw * bh) as usize) };
    px.fill([0xFF, 0]);
    let px = core::cell::RefCell::new(px);
    let mut on_clip = |i: usize, cov: u32| px.borrow_mut()[i][0] = (cov >> 8) as u8;
    // A pixel the walk reports twice carries both hairline alphas, one under the other, as the trim's does.
    let mut on_hair = |i: usize, _side: EdgeSide, a: u32| {
        let u = px.borrow()[i][1] as u32;
        let a = a >> 8;
        px.borrow_mut()[i][1] = (u + a - ((u * a + 0xFF) >> 8)) as u8;
    };
    walk_window_edges(bw, bh, sb, &cb, ss, &cs, &mut on_clip, &mut on_hair);
}

/// A boot ring pixel on the page's panel: the ring's colour (eight bits a channel, red highest) as the word the page's glass reads (host/gpu.js: ten bits a channel, blue from bit 22, green from 12, red from 2), each channel's top two bits repeated below it.
/// No bounds are checked: the ring is a third of the width in radius about the width's middle and ends above the width's own length down the panel (crates/bootring `ring`), and the page's panel is taller than it is wide.
fn ring_put(fb: *mut u32, w: u32) -> impl FnMut(i32, i32, u32) {
    move |x, y, rgb| {
        let ten = |sh: u32| {
            let c = (rgb >> sh) & 0xFF;
            c << 2 | c >> 6
        };
        // SAFETY: inside the panel the page lent (above).
        unsafe { fb.add(y as usize * w as usize + x as usize).write(ten(0) << 22 | ten(8) << 12 | ten(16) << 2) };
    }
}

/// The boot ring's centre disc on the panel at `fb`, `w` pixels wide, in the colour of why the device started (crates/bootring `REASON_RGB`): what the device's kernel draws at the press (kernel/src/checklist.rs `ring_start`).
#[unsafe(no_mangle)]
pub extern "C" fn ring_disc(fb: *mut u32, w: u32, reason: u32) {
    let g = ferros_bootring::ring(w as i32);
    ferros_bootring::disc(&g, ferros_bootring::REASON_RGB[reason as usize], &mut ring_put(fb, w));
}

/// One step's wedge: in lane `lane`, from `a0` to `a1` of the circle's `FINE` parts, the `i`th of `n` steps by colour (kernel/src/checklist.rs `draw_new`).
#[unsafe(no_mangle)]
pub extern "C" fn ring_wedge(fb: *mut u32, w: u32, lane: u32, a0: u32, a1: u32, i: u32, n: u32) {
    let g = ferros_bootring::ring(w as i32);
    let (r1, r2) = g.lanes[lane as usize];
    ferros_bootring::wedge(&g, r1, r2, a0 as i32, a1 as i32, ferros_bootring::ramp(i, n), &mut ring_put(fb, w));
}

/// The hardware of this name with `bytes` of registers, all zero, made at its first asking.
#[unsafe(no_mangle)]
pub extern "C" fn device(name: *const u8, len: u32, bytes: u32) -> u32 {
    let name = name_of(name, len);
    with(|k| match k.devices.iter().position(|d| d.name == name) {
        Some(i) => i as u32,
        None => {
            k.devices.push(Device { name, words: alloc::vec![0; bytes as usize / 4] });
            k.devices.len() as u32 - 1
        }
    })
}

/// The page, as the hardware: device `d`'s register at `offset` set, or read.
#[unsafe(no_mangle)]
pub extern "C" fn device_set(d: u32, offset: u32, value: u32) {
    with(|k| k.devices[d as usize].words[offset as usize / 4] = value)
}

#[unsafe(no_mangle)]
pub extern "C" fn device_get(d: u32, offset: u32) -> u32 {
    with(|k| k.devices[d as usize].words[offset as usize / 4])
}

/// The interrupt line of this name, made at its first asking.
#[unsafe(no_mangle)]
pub extern "C" fn line(name: *const u8, len: u32) -> u32 {
    let name = name_of(name, len);
    with(|k| match k.lines.iter().position(|l| l.name == name) {
        Some(i) => i as u32,
        None => {
            k.lines.push(Line { name, pending: false, waiter: None });
            k.lines.len() as u32 - 1
        }
    })
}

/// The page, as the hardware: line `l` raised, and the thread waiting on it woken.
#[unsafe(no_mangle)]
pub extern "C" fn line_raise(l: u32) {
    with(|k| {
        k.lines[l as usize].pending = true;
        if let Some(t) = k.lines[l as usize].waiter {
            unpark(k.threads[t].wake);
        }
    })
}

/// The page, as the device: fact `i` (crates/sys `facts`), in two halves, a WebAssembly export taking no 64-bit number from a page without one.
#[unsafe(no_mangle)]
pub extern "C" fn fact(i: u32, low: u32, high: u32) {
    with(|k| k.facts[i as usize] = low as u64 | (high as u64) << 32)
}

/// A process of this name, with its console in slot 0 and no thread yet. Its place in the memory: its image linked at `image` and ending at `image_end`, its first stack under the image, the place's end at `end`.
#[unsafe(no_mangle)]
pub extern "C" fn proc_new(name: *const u8, len: u32, image: u32, image_end: u32, end: u32) -> u32 {
    let name = name_of(name, len);
    with(|k| {
        // The preferences in effect are every process's: a new one starts with what the others hold.
        let page = k.procs.first().map_or([0; 0x60], |p| p.page);
        k.procs.push(Proc { name, grants: alloc::vec![token(T_CONSOLE, RIGHT_SEND, 0)], input: Vec::new(), page, alive: true, line: Vec::new(), replies: Vec::new(), image: image as usize, image_end: image_end as usize, end: end as usize, holds: 0, top: 0, mark: mark(image_end as usize) });
        k.procs.len() as u32 - 1
    })
}

/// Process `pid`'s grant `slot`: an object of `kind` (2 an endpoint, 4 a region) by its number, with these rights.
#[unsafe(no_mangle)]
pub extern "C" fn proc_grant(pid: u32, slot: u32, kind: u32, index: u32, rights: u32) {
    with(|k| {
        let g = &mut k.procs[pid as usize].grants;
        if g.len() <= slot as usize {
            g.resize(slot as usize + 1, [0; 32]);
        }
        g[slot as usize] = token(kind as u8, rights as u8, index as u64);
    })
}

/// Process `pid`'s spawn input.
#[unsafe(no_mangle)]
pub extern "C" fn proc_input(pid: u32, bytes: *const u8, len: u32) {
    let b = name_of(bytes, len);
    with(|k| k.procs[pid as usize].input = b)
}

fn thread(k: &mut Kernel, proc: usize) -> usize {
    let wake: &'static AtomicU32 = alloc::boxed::Box::leak(alloc::boxed::Box::new(AtomicU32::new(0)));
    k.threads.push(Thread { proc, wake, state: State::Running, reply: None, woken: false, alive: true, host: false });
    k.threads.len() - 1
}

/// A thread of process `pid`, for the worker the page starts next.
#[unsafe(no_mangle)]
pub extern "C" fn thread_new(pid: u32) -> u32 {
    with(|k| thread(k, pid as usize)) as u32
}

/// This worker is thread `tid`.
#[unsafe(no_mangle)]
pub extern "C" fn thread_enter(tid: u32) {
    CUR.set(tid as usize);
    running().fetch_add(1, Ordering::AcqRel);
}

/// The heap a process is given past its image before its first instruction, as the device's kernel maps one (process.rs `HEAP_START`): 4 MiB; the rest it asks for (`sys_arc`).
const HEAP_START: usize = 1 << 22;
/// The top of the arc the payload's heap leaves alone: the device's entry stack and its guard page (crates/rt layout.rs `ENTRY_STACK`, `ENTRY_GUARD`), rounded to pages of 64 KiB. The grants page lies there.
const RESERVED: usize = 2 << 16;

/// A process's first thread, before its entry: its place past its image laid out as the device's kernel lays an arc out (the heap, the spawn input at its end, the reserved top), the grants written. The grants offset, the entry's first argument.
#[unsafe(no_mangle)]
pub extern "C" fn start_grants() -> u32 {
    let me = CUR.get();
    let (grants, input, at, end) = with(|k| {
        let p = &k.procs[k.threads[me].proc];
        (p.grants.clone(), p.input.clone(), p.image_end + HEAP_START, p.end)
    });
    let top = ((at + input.len() + 0xFFFF) & !0xFFFF) + RESERVED;
    assert!(top <= end, "a process's place in the memory does not hold its start");
    with(|k| {
        let p = k.threads[me].proc;
        k.procs[p].top = top;
        k.procs[p].mark.store(top as u32, Ordering::Release);
    });
    uwrite(at as u64, &input);
    INPUT.set((at as u32, input.len() as u32));
    let page = top - (1 << 16);
    uwrite(page as u64 + 0x200, &(grants.len() as u32).to_le_bytes());
    for (i, g) in grants.iter().enumerate() {
        uwrite(page as u64 + 0x204 + 32 * i as u64, g);
    }
    page as u32
}

/// The top of this process's first stack: the megabyte under its image.
#[unsafe(no_mangle)]
pub extern "C" fn start_stack() -> u32 {
    let me = CUR.get();
    with(|k| k.procs[k.threads[me].proc].image as u32)
}

/// Where `start_grants` put the input, and its length: the entry's second and third arguments.
#[unsafe(no_mangle)]
pub extern "C" fn start_input() -> u32 {
    INPUT.get().0
}

#[unsafe(no_mangle)]
pub extern "C" fn start_input_len() -> u32 {
    INPUT.get().1
}
