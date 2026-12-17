//! The kernel a browser page is to ferros's own programs.
//!
//! A payload built for wasm32 imports seven functions from "ferros" (docs/TOKA.md "Intrinsics", crates/sys `toka`): this module exports them, so the device's map, display and pucks run in a page as they were written, their calls answered here.
//! Each process is its payload's module over a shared memory of its own, each of its threads a worker; every worker also instantiates this module over the one kernel memory, so the kernel's state is plain statics behind a lock, and a thread that waits sleeps on a word of that memory.
//! The page is the hardware: the workers, the clock, the copy between a process's memory and the kernel's (two memories, which one module cannot name), all asked of it thru the "host" imports (host/kernel.js, host/proc.js).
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
use core::sync::atomic::{AtomicU32, Ordering};
use ferros_heap::{Arc, ArcHeap, SpinLock};

mod host {
    #[link(wasm_import_module = "host")]
    unsafe extern "C" {
        /// `n` bytes of this worker's process, from its memory at `u` into the kernel's at `k`, and back.
        pub fn user_read(u: u32, k: *mut u8, n: u32);
        pub fn user_write(k: *const u8, u: u32, n: u32);
        /// This worker's process's memory in pages, and `pages` more of it: the pages before, or -1 refused.
        pub fn user_pages() -> u32;
        pub fn user_grow(pages: u32) -> i32;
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
    pub const SLEEP: u64 = 9;
    pub const THREAD_SPAWN: u64 = 14;
    pub const THREAD_EXIT: u64 = 15;
    pub const WAIT: u64 = 16;
    pub const WAKE: u64 = 17;
    pub const PET: u64 = 28;
    pub const ARC: u64 = 40;
    pub const THREAD_NAME: u64 = 44;
    pub const PANIC: u64 = 46;
}

/// The kernel memory as the heap's arc: it starts at address 0 and grows by the module's own `memory.grow`, which every instance over it sees.
struct Mem;

/// The most a 32-bit memory holds, less its last page so the number fits an address: the address space's size, not a budget.
const CEILING: usize = 0xFFFF_0000;

impl Arc for Mem {
    fn base(&self) -> usize {
        0
    }
    fn size(&self) -> (usize, usize) {
        (core::arch::wasm32::memory_size(0) << 16, CEILING)
    }
    fn grow(&self, bytes: usize) -> Option<(usize, usize)> {
        let pages = (bytes + 0xFFFF) >> 16;
        let old = core::arch::wasm32::memory_grow(0, pages);
        (old != usize::MAX).then_some(((old + pages) << 16, old << 16))
    }
    fn shrink(&self, _keep: usize) -> Option<usize> {
        // A WebAssembly memory never gets smaller.
        None
    }
}

#[global_allocator]
static ALLOC: ArcHeap<Mem> = ArcHeap::new(Mem);

/// What a token names.
const T_CONSOLE: u8 = 1;
const T_ENDPOINT: u8 = 2;
const T_REPLY: u8 = 3;
/// What its holder may do with an endpoint.
pub const RIGHT_SEND: u8 = 1;
pub const RIGHT_RECV: u8 = 2;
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
}

struct Endpoint {
    name: Vec<u8>,
    queue: VecDeque<(usize, Vec<u8>)>,
    receivers: VecDeque<usize>,
    /// The thread that last polled it and found nothing: a call ends that thread's sleep.
    poller: Option<usize>,
    /// A server has received on it.
    served: bool,
}

struct Kernel {
    procs: Vec<Proc>,
    threads: Vec<Thread>,
    endpoints: Vec<Endpoint>,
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

fn uread(off: u64, len: usize) -> Vec<u8> {
    let mut v = alloc::vec![0u8; len];
    unsafe { host::user_read(off as u32, v.as_mut_ptr(), len as u32) };
    v
}

fn uwrite(off: u64, bytes: &[u8]) {
    unsafe { host::user_write(bytes.as_ptr(), off as u32, bytes.len() as u32) };
}

fn utoken(off: u64) -> [u8; 32] {
    let mut t = [0u8; 32];
    unsafe { host::user_read(off as u32, t.as_mut_ptr(), 32) };
    t
}

/// Microseconds since boot: the counter every payload reads (`now`, at `freq` a second).
fn clock() -> u64 {
    (unsafe { host::now_us() } - *T0.lock()) as u64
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
        unsafe { core::arch::wasm32::memory_atomic_wait32(w.as_ptr() as *mut i32, 0, timeout) };
    }
}

fn unpark(w: &AtomicU32) {
    w.store(1, Ordering::Release);
    unsafe { core::arch::wasm32::memory_atomic_notify(w.as_ptr() as *mut i32, 1) };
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
                k.threads[me].state = State::Calling;
                k.threads[me].reply = None;
                if let Some(s) = server {
                    unpark(k.threads[s].wake);
                }
                k.threads[me].wake
            };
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
    with(|k| {
        let p = k.threads[me].proc;
        // Single use: the token's number leaves the process's list as it is answered.
        let Some(i) = k.procs[p].replies.iter().position(|r| r.0 == serial) else { return ERR };
        let (_, caller) = k.procs[p].replies.swap_remove(i);
        k.threads[caller].reply = Some(Ok(msg));
        unpark(k.threads[caller].wake);
        0
    })
}

fn sys_wait(woff: u64, expected: u64, deadline: u64, flags: u64) -> u64 {
    let me = CUR.get();
    let calls = flags & 2 != 0;
    let wake = {
        let mut g = K.lock();
        let k = g.as_mut().unwrap();
        // The word is read under the kernel's lock, which a wake takes too: a wake after this read finds the thread waiting.
        let mut w = [0u8; 8];
        unsafe { host::user_read(woff as u32, w.as_mut_ptr(), 8) };
        if u64::from_le_bytes(w) != expected {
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
    with(|k| {
        let p = k.threads[me].proc;
        let mut n = 0;
        for t in k.threads.iter_mut() {
            if n >= count {
                break;
            }
            if t.proc == p && matches!(t.state, State::Waiting(a, _) if a == woff) {
                t.state = State::Running;
                t.woken = true;
                unpark(t.wake);
                n += 1;
            }
        }
        n
    })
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

/// The caller's memory grows, or says its size (process.rs `arc_call`); it never shrinks, a WebAssembly memory having no way to.
fn sys_arc(op: u64, n: u64) -> u64 {
    let top = (unsafe { host::user_pages() } as u64) << 16;
    match op {
        0 => {
            let pages = (n + 0xFFFF) >> 16;
            let old = unsafe { host::user_grow(pages as u32) };
            if old < 0 {
                // Past the ceiling or more than the browser gives (crates/sys `arc::WHY_MEMORY`).
                X1.set(2);
                return ERR;
            }
            X1.set((old as u64) << 16);
            (old as u64 + pages) << 16
        }
        1 => {
            X1.set(top);
            top
        }
        2 => {
            X1.set(CEILING as u64);
            top
        }
        _ => ERR,
    }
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
        p
    });
    console(p, b"ended\n");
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
            unsafe { host::end_thread() }
        }
        nr::CALL => sys_call(a0, a1, a2, a3, a4),
        nr::RECV => sys_recv(a0, a1, a2, a3, a4),
        nr::REPLY => sys_reply(a0, a1, a2),
        nr::SLEEP => sys_sleep(a0),
        nr::WAIT => sys_wait(a0, a1, a2, a3),
        nr::WAKE => sys_wake(a0, a1),
        nr::ARC => sys_arc(a0, a1),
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
        nr::THREAD_NAME | nr::PET => 0,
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
    let mut b = 0u8;
    unsafe { host::user_read(at as u32, &mut b, 1) };
    b as u32
}

#[unsafe(no_mangle)]
pub extern "C" fn arc_load64(at: u64) -> u64 {
    let mut w = [0u8; 8];
    if at < 0x1000 {
        for (i, b) in w.iter_mut().enumerate() {
            *b = arc_load8(at + i as u64) as u8;
        }
    } else {
        unsafe { host::user_read(at as u32, w.as_mut_ptr(), 8) };
    }
    u64::from_le_bytes(w)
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

/// Once, by the page, before anything else.
#[unsafe(no_mangle)]
pub extern "C" fn boot() {
    unsafe extern "C" {
        static __heap_base: u8;
    }
    let top = core::arch::wasm32::memory_size(0) << 16;
    unsafe { ALLOC.init((&raw const __heap_base) as usize, top, 0) };
    *T0.lock() = unsafe { host::now_us() };
    *K.lock() = Some(Kernel { procs: Vec::new(), threads: Vec::new(), endpoints: Vec::new(), serial: 0, unanswered: Vec::new() });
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
            k.endpoints.push(Endpoint { name, queue: VecDeque::new(), receivers: VecDeque::new(), poller: None, served: false });
            k.endpoints.len() as u32 - 1
        }
    })
}

/// A process of this name, with its console in slot 0 and no thread yet.
#[unsafe(no_mangle)]
pub extern "C" fn proc_new(name: *const u8, len: u32) -> u32 {
    let name = name_of(name, len);
    with(|k| {
        k.procs.push(Proc { name, grants: alloc::vec![token(T_CONSOLE, RIGHT_SEND, 0)], input: Vec::new(), page: [0; 0x60], alive: true, line: Vec::new(), replies: Vec::new() });
        k.procs.len() as u32 - 1
    })
}

/// Process `pid`'s grant `slot`: an endpoint with these rights.
#[unsafe(no_mangle)]
pub extern "C" fn proc_grant(pid: u32, slot: u32, endpoint: u32, rights: u32) {
    with(|k| {
        let g = &mut k.procs[pid as usize].grants;
        if g.len() <= slot as usize {
            g.resize(slot as usize + 1, [0; 32]);
        }
        g[slot as usize] = token(T_ENDPOINT, rights as u8, endpoint as u64);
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
    k.threads.push(Thread { proc, wake, state: State::Running, reply: None, woken: false, alive: true });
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
}

/// The heap a process's memory is given past its image before its first instruction, as the device's kernel maps one (process.rs `HEAP_START`): 4 MiB; the rest it asks for (`sys_arc`).
const HEAP_START: usize = 1 << 22;
/// The top of the memory the payload's heap leaves alone: the device's entry stack and its guard page (crates/rt layout.rs `ENTRY_STACK`, `ENTRY_GUARD`), rounded to pages of 64 KiB. The grants page lies there.
const RESERVED: usize = 2 << 16;

/// A process's first thread, before its entry: the memory past its image laid out as the device's kernel lays an arc out (the heap, the spawn input at its end, the reserved top), the grants written. The grants offset, the entry's first argument.
#[unsafe(no_mangle)]
pub extern "C" fn start_grants() -> u32 {
    let me = CUR.get();
    let (grants, input) = with(|k| {
        let p = &k.procs[k.threads[me].proc];
        (p.grants.clone(), p.input.clone())
    });
    let image = (unsafe { host::user_pages() } as usize) << 16;
    let at = image + HEAP_START;
    let top = ((at + input.len() + 0xFFFF) & !0xFFFF) + RESERVED;
    let was = unsafe { host::user_grow(((top - image) >> 16) as u32) };
    assert!(was >= 0, "the browser gave no memory for a process's start");
    uwrite(at as u64, &input);
    INPUT.set((at as u32, input.len() as u32));
    let page = top - (1 << 16);
    uwrite(page as u64 + 0x200, &(grants.len() as u32).to_le_bytes());
    for (i, g) in grants.iter().enumerate() {
        uwrite(page as u64 + 0x204 + 32 * i as u64, g);
    }
    page as u32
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
