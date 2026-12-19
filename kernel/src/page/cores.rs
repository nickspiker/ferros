//! The page's cores and threads: what the device's entry stubs do (main.rs `ferros_el0_enter`, `ferros_el0_resume`, `.Lel0_sync`), answered for a browser page.
//! On the device a core runs a thread by loading its saved registers and dropping to the program, and the program comes back by a trap that saves them again. A page cannot load registers: a thread there is a worker of its own, running its program's module, and it stays that worker for its whole life.
//! So a core is a turn. The page has as many turns as the kernel has cores up (demo.rs `boot`); a core's own worker runs the kernel's loop for it, and when that loop resumes a thread, the turn goes to the thread's worker and the core's worker sleeps until the turn comes back. A thread's call is the kernel's own trap (process.rs `ferros_el0_trap`) on the thread's worker, with a frame filled as the device's stub fills it: when the trap leaves the thread on its core the call returns, when it put another thread there the turn goes to that thread's worker, and when it left the core empty the turn goes back to the core's worker.
//! The scheduler, the queues, every call's handling and every wait are process.rs's, unchanged: this file moves turns and nothing else.
//!
//! A worker knows itself by its kernel stack: each has a block of 2^18 bytes at an address that is a multiple of 2^18, the stack from its top down, and at its base what the worker is (`Here`). No register is free on a page to hold that, and a WebAssembly module's own thread-locals would need a second block and a call to set them.
//! A thread's block is named in its saved frame (`tpidr`, the register a device's thread keeps its own block's address in), so whichever core resumes a frame knows whose it is with no table.
//!
//! Nothing interrupts a worker, so a thread that never calls keeps its turn: a page has eight turns and the programs of a demo all wait on something.

use crate::process::Frame;
use core::alloc::Layout;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};

/// A worker's block: its kernel stack, and `Here` at its base.
pub const BLOCK: usize = 1 << 18;

const WAITING: u32 = 0;
const RUN: u32 = 1;
const END: u32 = 2;
/// `Here::thread` of a core's own worker and of the page's own.
const NO_THREAD: u32 = u32::MAX;

/// What a worker is, at the base of its block.
pub struct Here {
    /// A thread's: `WAITING` for a turn, `RUN` once one is given (`inbox` and `core` say with what), `END` when its thread is no more.
    state: AtomicU32,
    /// The core this worker holds the turn of.
    core: AtomicU32,
    /// A thread's number in the kernel's table.
    thread: u32,
    /// 1 when the thread starts at its image's entry, 0 at a function of its table (a thread a program started).
    first: u32,
    /// Its program's image: where the kernel put it, and its length.
    image: u32,
    image_len: u32,
    /// The last wake of this core that its worker has seen (`nap`).
    seen: u32,
    _pad: u32,
    /// Its process, by the kernel's count of processes made.
    epoch: u64,
    /// The second register of this thread's last call (`syscall_x1`).
    x1: u64,
    /// The frame a turn comes with: written by whoever gives the turn, read by this worker when it wakes.
    inbox: Frame,
    /// The frame this worker's calls trap with.
    frame: Frame,
}

/// This worker, by the address of a local of its stack.
#[inline(always)]
fn here() -> &'static mut Here {
    let local = 0u8;
    let at = core::hint::black_box(&local) as *const u8 as usize & !(BLOCK - 1);
    // SAFETY: every worker that calls the kernel runs on a block of `BLOCK` bytes aligned to `BLOCK` (the page's for a core, `give`'s for a thread), whose base is its `Here` and is no part of its stack until 2^18 bytes of stack are in use.
    unsafe { &mut *(at as *mut Here) }
}

/// This core's number.
#[inline(always)]
pub fn core() -> usize {
    here().core.load(Relaxed) as usize
}

#[link(wasm_import_module = "machine")]
unsafe extern "C" {
    /// A worker for the thread whose block is at `block`, started by the page.
    #[link_name = "thread"]
    fn host_thread(block: usize);
    /// This worker ends here: its thread is no more. Its block goes back once the worker has left it (`block_free`).
    #[link_name = "end"]
    fn host_end(block: usize) -> !;
}

fn wait(word: &AtomicU32, while_it_is: u32, nanos: i64) {
    // SAFETY: the word is a static's or a block's, which outlive the wait.
    unsafe { core::arch::wasm32::memory_atomic_wait32(word.as_ptr() as *mut i32, while_it_is as i32, nanos) };
}

fn notify(word: &AtomicU32) {
    // SAFETY: as `wait`.
    unsafe { core::arch::wasm32::memory_atomic_notify(word.as_ptr() as *mut i32, u32::MAX) };
}

// ---------------------------------------------------------------- a core's sleep

/// Each core's count of wakes: a worker asleep in `nap` waits on its own.
static WAKES: [AtomicU32; 16] = [const { AtomicU32::new(0) }; 16];

/// Core `c` woken.
pub fn poke(c: usize) {
    WAKES[c].fetch_add(1, Relaxed);
    notify(&WAKES[c]);
}

/// Every core woken.
pub fn wake() {
    for c in 0..WAKES.len() {
        poke(c);
    }
}

/// This core asleep until woken, or `ticks` of the counter from now at the latest. A wake since this core's last sleep ended is not lost: the sleep then ends at once.
pub fn nap(ticks: u64) {
    let h = here();
    let c = h.core.load(Relaxed) as usize;
    // The kernel's core, before it sleeps: the workers of threads whose process ended since it last looked (`reap`). Here because the kernel's loop is the device's own (service.rs `run`), which has no such step, and its sleep is the one place of every pass that is the page's.
    if c == 0 {
        let now = crate::process::PROCS_GEN.load(Relaxed);
        if REAPED.swap(now, Relaxed) != now {
            reap();
        }
    }
    // The counter's 2^20 ticks a second in nanoseconds, in 128 bits so no count of ticks wraps.
    let nanos = (ticks as u128 * 1_000_000_000) >> 20;
    // WHY the test: a wait's limit is a signed 64-bit count of nanoseconds, and a limit past it (a sleep with no deadline, asked as the largest count of ticks) is a wait with none, which the instruction spells as a negative limit.
    let limit = if nanos > i64::MAX as u128 { -1 } else { nanos as i64 };
    wait(&WAKES[c], h.seen, limit);
    h.seen = WAKES[c].load(Relaxed);
}

// ---------------------------------------------------------------- the images

/// The processes' generation (process.rs `PROCS_GEN`) at the last `reap`.
static REAPED: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// Where the kernel put each program's image and how long it is (`image_note`), so a thread's start finds its program.
static IMAGES: Spin<alloc::vec::Vec<(usize, usize)>> = Spin::new(alloc::vec::Vec::new());
/// The blocks of the threads that have a worker, for `reap`.
static BLOCKS: Spin<alloc::vec::Vec<usize>> = Spin::new(alloc::vec::Vec::new());

/// A lock for the two lists above: held for a few instructions, never across a wait or the kernel lock's taking.
struct Spin<T> {
    held: AtomicBool,
    value: core::cell::UnsafeCell<T>,
}
unsafe impl<T> Sync for Spin<T> {}
impl<T> Spin<T> {
    const fn new(value: T) -> Spin<T> {
        Spin { held: AtomicBool::new(false), value: core::cell::UnsafeCell::new(value) }
    }
    fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        while self.held.swap(true, Acquire) {
            core::hint::spin_loop();
        }
        // SAFETY: `held` is this caller's until it is cleared below.
        let r = f(unsafe { &mut *self.value.get() });
        self.held.store(false, Release);
        r
    }
}

/// A program's image lies at `addr` for `len` bytes (cachemap.rs `sync_code`, the kernel's word that an image is ready to run). An image the kernel put over an older one's place replaces it.
pub fn image_note(addr: usize, len: usize) {
    IMAGES.with(|v| {
        v.retain(|&(a, l)| a + l <= addr || a >= addr + len);
        v.push((addr, len));
    });
}

// ---------------------------------------------------------------- turns

/// A turn come back to its core's worker: 0 none, 1 with `BACK_VALUE`.
static BACK: [AtomicU32; 16] = [const { AtomicU32::new(0) }; 16];
static BACK_VALUE: [AtomicU64; 16] = [const { AtomicU64::new(0) }; 16];

/// Core `c`'s turn to thread `t`, which resumes from frame `f`. A thread that has never run gets its block and its worker here.
fn give(t: usize, c: usize, f: &Frame) {
    let known = f.tpidr as usize as *mut Here;
    if !known.is_null() {
        // SAFETY: a frame's `tpidr` is the block `give` made for its thread below, kept until its worker has ended.
        let h = unsafe { &mut *known };
        h.inbox = *f;
        h.core.store(c as u32, Relaxed);
        h.state.store(RUN, Release);
        notify(&h.state);
        return;
    }
    // The thread is on this core (process.rs `cur_set`), so it and its process are in the tables.
    let (epoch, base, size) = crate::process::with_lock(|| crate::process::page_thread(t)).expect("page: the thread a core was given is in no table");
    let image = IMAGES.with(|v| v.iter().copied().find(|&(a, _)| a >= base && a < base + size)).expect("page: a thread of a process whose image was never made ready");
    let layout = Layout::from_size_align(BLOCK, BLOCK).unwrap();
    // SAFETY: a layout of non-zero size.
    let block = unsafe { alloc::alloc::alloc_zeroed(layout) };
    assert!(!block.is_null(), "page: the kernel heap has no block for a thread's worker");
    // SAFETY: the block is this thread's alone, zeroed, and `Here` fits at its base.
    let h = unsafe { &mut *(block as *mut Here) };
    h.thread = t as u32;
    h.epoch = epoch;
    h.image = image.0 as u32;
    h.image_len = image.1 as u32;
    h.first = (f.elr as usize == image.0) as u32;
    h.inbox = *f;
    h.inbox.tpidr = block as u64;
    h.core.store(c as u32, Relaxed);
    h.state.store(RUN, Release);
    BLOCKS.with(|v| v.push(block as usize));
    // SAFETY: the page's own function; the block is ready for the worker it starts.
    unsafe { host_thread(block as usize) };
}

/// A thread's worker waits for its next turn; false when its thread is no more.
fn turn(h: &mut Here) -> bool {
    loop {
        match h.state.load(Acquire) {
            RUN => {
                h.state.store(WAITING, Release);
                h.frame = h.inbox;
                return true;
            }
            END => return false,
            _ => wait(&h.state, WAITING, -1),
        }
    }
}

/// The core's worker gives its turn to the thread the kernel put on it and sleeps until the turn comes back: the value the thread left with.
fn lend(f: &Frame) -> u64 {
    let c = core();
    let t = crate::process::page_current().expect("page: a core resumes with no thread on it");
    give(t, c, f);
    loop {
        if BACK[c].swap(0, AcqRel) == 1 {
            return BACK_VALUE[c].load(Relaxed);
        }
        wait(&BACK[c], 0, -1);
    }
}

/// main.rs `ferros_el0_resume`, for a page.
#[unsafe(no_mangle)]
pub extern "C" fn ferros_el0_resume(frame: *const Frame) -> u64 {
    // SAFETY: process.rs `run_slice` passes its own copy of the thread's frame.
    lend(unsafe { &*frame })
}

/// main.rs `ferros_el0_enter`, for a page: the frame the device's stub would load.
#[unsafe(no_mangle)]
pub extern "C" fn ferros_el0_enter(entry: usize, sp: usize, base: usize, mask: usize, a0: u64, a1: u64, a2: u64) -> u64 {
    let mut f = Frame { x: [0; 31], sp_el0: sp as u64, elr: entry as u64, spsr: 0, esr: 0, far: 0, v: [0; 32], fpcr: 0, fpsr: 0, tpidr: 0, _pad: 0 };
    f.x[0] = a0;
    f.x[1] = a1;
    f.x[2] = a2;
    f.x[26] = base as u64;
    f.x[27] = mask as u64;
    f.x[28] = base as u64;
    lend(&f)
}

/// After this thread's trap: the call's answer when the thread is still on its core; else the turn goes where the kernel sent it, and this worker waits for its thread's next or ends with it.
fn after(h: &mut Here, r: u64, ends: bool) -> u64 {
    let c = h.core.load(Relaxed) as usize;
    if r == 0 && !ends && crate::process::page_current() == Some(h.thread as usize) {
        h.x1 = h.frame.x[1];
        return h.frame.x[0];
    }
    if r == 0 {
        let next = crate::process::page_current().expect("page: a trap returned to a core with no thread on it");
        give(next, c, &h.frame);
    } else {
        BACK_VALUE[c].store(h.frame.x[0], Relaxed);
        BACK[c].store(1, Release);
        notify(&BACK[c]);
    }
    let block = h as *mut Here as usize;
    if ends {
        BLOCKS.with(|v| v.retain(|&b| b != block));
        // SAFETY: the page's own function.
        unsafe { host_end(block) };
    }
    if !turn(h) {
        // SAFETY: as above; `reap` took the block off the list when it ended it.
        unsafe { host_end(block) };
    }
    h.x1 = h.frame.x[1];
    h.frame.x[0]
}

/// The threads whose process is gone, ended: each such worker is asleep waiting for a turn that will never come (a thread that was running when its process ended leaves at its next call, process.rs `drain_dying`, and is then one of these). From the kernel's loop when the processes changed.
pub fn reap() {
    let gone = crate::process::with_lock(|| {
        BLOCKS.with(|v| {
            let mut gone = alloc::vec::Vec::new();
            v.retain(|&b| {
                // SAFETY: every block on the list is a thread's `Here`, freed only after its worker ended (`block_free`).
                let h = unsafe { &*(b as *const Here) };
                let alive = crate::process::page_thread(h.thread as usize).is_some_and(|(e, _, _)| e == h.epoch);
                if !alive {
                    gone.push(b);
                }
                alive
            });
            gone
        })
    });
    for b in gone {
        // SAFETY: as above.
        let h = unsafe { &*(b as *const Here) };
        h.state.store(END, Release);
        notify(&h.state);
    }
}

// ---------------------------------------------------------------- what the page calls

/// A core's worker, or the page's own, says which it is: before anything else it calls, on its block.
#[unsafe(no_mangle)]
pub extern "C" fn core_enter(c: u32) {
    let h = here();
    h.core.store(c, Relaxed);
    h.thread = NO_THREAD;
}

/// A thread's new worker, on its block: its first turn taken (it was given with the block). The page then asks how the thread starts (`thread_start`) and starts the program.
#[unsafe(no_mangle)]
pub extern "C" fn thread_enter() {
    let h = here();
    if !turn(h) {
        // SAFETY: the page's own function.
        unsafe { host_end(h as *mut Here as usize) };
    }
}

/// How this worker's thread starts, by word (tools/web-kernel/host/os-worker.js): 0 to 2 its entry's arguments, 3 its stack's top, 4 where it begins, 5 its arc's base, 6 and 7 its program's image and that image's length, 8 whether it begins at the image's entry (1) or at a function of the program's table (0), whose number is word 4 less word 5.
#[unsafe(no_mangle)]
pub extern "C" fn thread_start(word: u32) -> u64 {
    let h = here();
    match word {
        0..=2 => h.frame.x[word as usize],
        3 => h.frame.sp_el0,
        4 => h.frame.elr,
        5 => h.frame.x[28],
        6 => h.image as u64,
        7 => h.image_len as u64,
        _ => h.first as u64,
    }
}

/// A block back to the kernel heap, by the page once the worker that stood on it has ended.
#[unsafe(no_mangle)]
pub extern "C" fn block_free(block: usize) {
    // SAFETY: the block `give` allocated with this layout, which no worker stands on any more.
    unsafe { alloc::alloc::dealloc(block as *mut u8, Layout::from_size_align(BLOCK, BLOCK).unwrap()) };
}

/// A worker core's whole life (smp.rs's loop, less everything a device's core does for its hardware): a slice when a thread may run here, a frame of the pool's upkeep when none, else asleep until woken or the next thread's deadline.
#[unsafe(no_mangle)]
pub extern "C" fn core_run() -> ! {
    loop {
        if crate::process::run_slice() {
            continue;
        }
        if crate::frames::reclaim_step() {
            continue;
        }
        sleep_to_deadline();
    }
}

/// This core asleep until woken or the next thread's deadline, a second at most, as the device's idle core arms its timer (smp.rs).
pub fn sleep_to_deadline() {
    let now = crate::platform::cntpct();
    let next = crate::process::NEXT_WAKE.load(Acquire);
    // WHY saturating and min, as smp.rs has them: a deadline already passed is no wait, and a second is the most a core sleeps with no deadline (`NEXT_WAKE` is the largest count then).
    let ticks = next.saturating_sub(now).min(crate::platform::cntfrq());
    nap(ticks);
}

// ---------------------------------------------------------------- what a program calls (crates/sys `toka`)

/// The kernel's call `n`: the device's trap, with the frame its stub would have saved.
#[unsafe(no_mangle)]
pub extern "C" fn syscall(n: u64, a0: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64) -> u64 {
    let h = here();
    h.frame.x[0] = a0;
    h.frame.x[1] = a1;
    h.frame.x[2] = a2;
    h.frame.x[3] = a3;
    h.frame.x[4] = a4;
    h.frame.x[5] = a5;
    h.frame.x[8] = n;
    // A supervisor call (class G#15), as the device's exception syndrome says it.
    h.frame.esr = 0x15 << 26;
    let r = crate::process::ferros_el0_trap(&mut h.frame);
    after(h, r, n == crate::process::SYS_EXIT || n == crate::process::SYS_THREAD_EXIT)
}

/// The program trapped in its own code (an address outside the memory, a division by nothing, its entry returned): the device's data abort from a program (class G#24), which ends its process.
#[unsafe(no_mangle)]
pub extern "C" fn fault() -> ! {
    let h = here();
    h.frame.esr = 0x24 << 26;
    h.frame.far = 0;
    let r = crate::process::ferros_el0_trap(&mut h.frame);
    after(h, r, true);
    unreachable!("page: a faulted thread was given a turn")
}

#[unsafe(no_mangle)]
pub extern "C" fn syscall_x1() -> u64 {
    here().x1
}

/// This thread's arc: its base, which every frame of the thread carries in the register a device's masked code keeps it in.
#[inline(always)]
fn arc_base() -> usize {
    here().frame.x[28] as usize
}

/// The page's memory address `p` as an offset into this thread's arc.
#[unsafe(no_mangle)]
pub extern "C" fn arc_offset(p: u32) -> u64 {
    // WHY wrapping: an offset is the registers' own arithmetic, and the one address under the arc a program asks about is 0 (crates/sys `arc_base`), whose offset is the base's negative.
    (p as u64).wrapping_sub(arc_base() as u64)
}

#[unsafe(no_mangle)]
pub extern "C" fn arc_load8(at: u64) -> u32 {
    // SAFETY: an offset into the caller's own arc, which is the caller's to read; a demo's programs are its own (owner, 2026-12-18).
    unsafe { ((arc_base() + at as usize) as *const u8).read() as u32 }
}

#[unsafe(no_mangle)]
pub extern "C" fn arc_load64(at: u64) -> u64 {
    // SAFETY: as `arc_load8`.
    unsafe { ((arc_base() + at as usize) as *const u64).read_unaligned() }
}

#[unsafe(no_mangle)]
pub extern "C" fn now() -> u64 {
    crate::platform::cntpct()
}

#[unsafe(no_mangle)]
pub extern "C" fn freq() -> u64 {
    crate::platform::cntfrq()
}

/// Handle `slot`'s pair from the handle table at the start of the caller's grants page, as the device's pair load reads it (process.rs `HANDLES`).
#[inline(always)]
fn handle(slot: u32) -> (usize, usize) {
    let at = arc_base() + crate::process::HANDLES + 16 * slot as usize;
    // SAFETY: the first 512 bytes of the caller's arc, which the kernel wrote at its spawn.
    unsafe { ((at as *const u64).read() as usize, ((at + 8) as *const u64).read() as usize) }
}

#[unsafe(no_mangle)]
pub extern "C" fn handle_base(slot: u32) -> u64 {
    handle(slot).0 as u64
}

#[unsafe(no_mangle)]
pub extern "C" fn handle_mask(slot: u32) -> u64 {
    handle(slot).1 as u64
}

/// Where handle `slot`'s offset `off` lies: the offset masked into the region, as the device's instruction forms mask it.
#[inline(always)]
fn handle_at(slot: u32, off: u64) -> usize {
    let (base, mask) = handle(slot);
    base + (off as usize & mask)
}

#[unsafe(no_mangle)]
pub extern "C" fn handle_load8(slot: u32, off: u64) -> u32 {
    // SAFETY: a masked offset into a region the caller was granted.
    unsafe { (handle_at(slot, off) as *const u8).read() as u32 }
}

#[unsafe(no_mangle)]
pub extern "C" fn handle_load32(slot: u32, off: u64) -> u32 {
    // SAFETY: as `handle_load8`.
    unsafe { (handle_at(slot, off) as *const u32).read_unaligned() }
}

#[unsafe(no_mangle)]
pub extern "C" fn handle_load64(slot: u32, off: u64) -> u64 {
    // SAFETY: as `handle_load8`.
    unsafe { (handle_at(slot, off) as *const u64).read_unaligned() }
}

#[unsafe(no_mangle)]
pub extern "C" fn handle_store8(slot: u32, off: u64, v: u32) {
    // SAFETY: as `handle_load8`.
    unsafe { (handle_at(slot, off) as *mut u8).write(v as u8) }
}

#[unsafe(no_mangle)]
pub extern "C" fn handle_store32(slot: u32, off: u64, v: u32) {
    // SAFETY: as `handle_load8`.
    unsafe { (handle_at(slot, off) as *mut u32).write_unaligned(v) }
}

#[unsafe(no_mangle)]
pub extern "C" fn handle_store64(slot: u32, off: u64, v: u64) {
    // SAFETY: as `handle_load8`.
    unsafe { (handle_at(slot, off) as *mut u64).write_unaligned(v) }
}
