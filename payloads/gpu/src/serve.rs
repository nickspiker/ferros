//! The resident service (GPU.md "The resident service"; GPU-KISTS.md plan step 1, 2026-11-12, and "The queue", 2026-11-20): every client's jobs in a group and an address space of its own, which map only the memory the kernel's stamp says the client holds (its GPU block at `ARENA_VA`, its surfaces at their place from `SURFACES_VA`) and the service's few pages for that client (its command stream and descriptors read-only, its sequence page, and from `CALL_VA` up the service's own copies of its code, read-only and the only executable pages, with its kernels' descriptors).
//! No address a client names reaches another client's memory or the service's: it is in no table of the client's space, the GPU MMU faults the access there, and the kernel's fence (s2mpu::fence_gpu) holds every space inside gpu-mem, the blocks and the surfaces.
//!
//! Two ways in, one path: a call (op 10, a job run and answered, as since 2026-11-05) and a queue (ops 9, 3 and 4, ferros_gpuq: a client's jobs submitted from its own thread into a ring in its own block, no call a job).
//! Both write the same command-stream words (ferros_gpuq `job_words`) into the client's own stream, end with the same sequence word, and are ended by the same thread at the GPU's job interrupt (`events`).
//! A queue's job may name a resource table (2026-12-10, GPU.md "The sampler"): the descriptors its kernel's texture instructions read, in the client's own block; a call's names none.
//!
//! The threads:
//! - the main thread takes the calls (`serve`): a run, a kernel loaded, a queue opened or closed.
//! - one thread a slot (`slot_thread`) waits on its client's queue's `SUBMIT` and writes each new job into the client's stream.
//! - `events` waits on the GPU's job interrupt: each slot's jobs ended in order, their results written, the client's `DONE` woken; a fault, a command-stream fault or a guard passed ends that client's group and its queue, no other.
//! - `clock` turns the `gpu-clock` switch on the kernel's core: up when a job is queued, down when none is (the owner, 2026-11-11: "the GPU powers up when work is queued and gates when its queue empties, as events, never a timer").
//! - `mmu_watch` (main.rs) as before: a client's page fault noted and its space let go.
//!
//! Requests on `gpu`: the kernel's stamp (ferros_sys::gpu `Stamp`), then
//! - `[10][preload u16, bit 15 = 64 registers a thread][code at an offset into the client's own block u64][code words u64][groups x u32][groups y u32][uniforms n u8, at most 64][n × u64]` (ferros_gpuq::request, which both sides read and write it by), then optionally `[n u8][the client's name][n u8][the kernel's name]` (`label`): a run. The reply `[status][µs u32]`: 0 done (then `[the GPU's own µs u32]` when it stamped the job), 1 a request it cannot take (no stamp, no block, its code outside its block, no slot free), 2 the job faulted or did not finish in its guard, 3 its code starts with a zero word, 4 (`OUTSIDE`) it reached outside the client's memory, then `[the GPU address u64][AS_FAULTSTATUS u32]`, 5 (`UNCHECKED`) a kist's job on a production build.
//! - `[9][preload u16][code at an offset into its block u64][code words u64]`, 19 bytes, or with a workgroup 30 (ferros_gpuq::request): a kernel loaded for its queue, `[0][handle u32][workgroups a core, log 2 u8]`, or `[1]` (said on the console with its numbers: the device has no frame left for the service's copy, or the request is outside what a kernel may ask). A client's kernels are as many as it loads (GPU.md "The kernels' room", 2026-12-09).
//! - `[11][handle u32]` (ferros_gpuq::request): a loaded kernel let go, its code's pages the room's again and its handle the next kernel's, `[0]`, or `[1]` (no such kernel, or a job of the client's in flight).
//! - `[1]` and `[2]`, the run and the kernel of before 2026-12-09, carried the word count as a u16 their client cut it to: retired, answered `[1]` and said on the console, never read.
//! - `[3][queue at an offset into its block u32][depth, log2 u8]`: its queue opened (ferros_gpuq), `[0]`, or `[1]`.
//! - `[4]`: its queue closed, its jobs still in it stopped and lost, `[0]`.
//! - `[5]`, `[5][cached u8]`: its memory looked at again (a camera view given or taken), `[0][the camera mapped u8]`; from the display, `[5][1][n][n × (surface slot, generation)]` names the windows it composes, which the kernel stamps read-only (ferros_sys `Queue::view`).
//! - `[6][on u8]`: the GPU's clock held up or let go (a development measure).
//! - `[7]`: the client runs as a kist from now (a measure; `rotate`).
//! - `[8][flags u8][surfaces u32][n u8][n × (first frame u32, frames u32)]` (ferros_sys::gpu `Cached`, 2026-12-03, GPU.md "GPU-cached buffers"): which of its own memory its space maps cached on the GPU (MEMATTR index 0) instead of coherent (index 6): the display's phases (flags bit 0), its surfaces by slot, its block's frames; each request the whole, the rest coherent, `[0]` or `[1]`.
//!
//! The kists take turns (`rotate`): at each kist job's end, with another kist's work in flight, the kists' groups are ranked by when each was last served, 8 down; the firmware runs the highest with work first.
//!
//! The display (GPU-COMPOSE.md, 2026-11-21): its stamp carries its view (ferros_sys::gpu `View`), so its space maps its phases read-write at `PHASES_VA` and the windows it composes read-only, and nothing of any other client's. Slot 0 is its alone, at priority 15 alone (other system clients 14, kists 8). Each time its tables are in force it tells the kernel which stamp they came from (`view_settled`), and a window it no longer maps goes back to the pool only then.

use super::*;
use core::sync::atomic::{AtomicU64, Ordering};
use crate::mem::rd64;
use ferros_gpuq as q;
use ferros_sys::gpu::{is_block, is_camera, Cached, Key, Stamp, CAMERA_VA, OUTSIDE, SURFACES_PA, UNCHECKED};
use ferros_sys::BELL_GPU_CAMERA;

/// Each slot's command stream: 4 pages, room for the deepest queue's jobs and a call's (ferros_gpuq `JOB_WORDS_MOST` words a job, padded to 64 bytes: 17 jobs in flight at most, 4352 bytes).
const RING_PAGES: usize = 4;
/// The service's own region of a client's address space (GPU.md "The kernels' room", 2026-12-09): everything from level 0's entry 1 up, pages of the room (ferros_gpuq::room) mapped as they are needed, read-only to the client's jobs.
/// It is apart from the client's own memory (level 0's entry 0: its block, its surfaces, the slot's stream and descriptor pages), so the tables under entry 0 are made afresh whenever the client's memory changes (`remake`) while the tables from entry 1 up stay as they are and are named again by the new root.
/// - `CALL_VA`: a call's code, the service's copy, as many pages as the longest call so far took.
/// - `KDESC_VA`: the loaded kernels' records, `REC` bytes each, handle h at `KDESC_VA + REC * h`: 2^39 bytes of addresses hold 2^32 records, every handle a u32 names.
/// - `KCODE_VA` to `KCODE_END`: the loaded kernels' code, each kernel's pages at addresses of its own. Half the 48-bit space: the GPU's addresses from bit 47 up are left alone (whether it takes them as it takes these is not measured).
const CALL_VA: u64 = 1 << 39;
const KDESC_VA: u64 = 2 << 39;
const KCODE_VA: u64 = 3 << 39;
const KCODE_END: u64 = 1 << 47;
/// The zero words after a kernel's or a call's code, as since 2026-11-04.
const CODE_PAD: usize = 16;
/// A loaded kernel's record, in a page of the room mapped read-only at `KDESC_VA` (its client's jobs can read it and cannot write it):
/// - `R_SPD`: its shader program descriptor, 32 bytes, which a job's stream names.
/// - `R_VA`, `R_ROOM`, `R_PAGES`: where its code is in the client's space, the pages of addresses that are its own there (kept when it is freed, for the next kernel that takes this record and fits), and the pages mapped now.
/// - `R_STATE`: `LIVE`, `FREED` (its handle on the slot's list of free ones, the next in `R_NEXT` as a handle plus 1), or 0, never used.
/// - `R_TSD`: its thread storage descriptor (genxml v11 "Local Storage", 32 bytes, 64-aligned): its workgroup storage's place and size (2026-11-21), or none.
/// - `R_WG`, `R_WLS`: its workgroup (2^n invocations) and whether it has workgroup storage (no merging then).
const REC: usize = 1 << 7;
const R_SPD: usize = 0;
const R_VA: usize = 32;
const R_ROOM: usize = 40;
const R_PAGES: usize = 48;
const R_STATE: usize = 56;
const R_NEXT: usize = 60;
const R_TSD: usize = 64;
const R_WG: usize = 96;
const R_WLS: usize = 100;
const LIVE: u32 = 1;
const FREED: u32 = 2;
const _: () = assert!((KCODE_VA - KDESC_VA) / REC as u64 == 1 << 32, "the records' addresses hold exactly the handles a u32 names");
/// In a slot's sequence page (mapped at `OUT_VA`): the word each job's stream sets to its sequence at its end, and the line a call's stamps land in (its start at + 8, its end at + 16).
const SEQ_AT: usize = 0x240;
const CALL_STAMPS: usize = 0x278;
/// A level-2 block of 2 MiB, read-only (BLOCK_RW with AP's read-only bit, as PAGE_RO is PAGE_RW's): a camera view's frames (2026-11-20).
const BLOCK_RO: u64 = 0x4C1;
/// The display's read-only windows' frames a slot keeps (`Slot::ro_frames`): every surface slot's 16.
const RO_FRAMES: usize = ferros_sys::SURFACE_SLOTS * ferros_sys::gpu::SURFACE_FRAMES;
/// A square as a slot keeps it to make its tables again: its head from the stamp and its frames' physical addresses.
type Squares = alloc::vec::Vec<(ferros_sys::squares::Viewed, alloc::vec::Vec<u64>)>;
/// The level-0 entries the squares' window may lie under in a client's space: from `squares::GPU_BASE` (2^42, entry 8) to 2^47. A client's own memory as entry 0 is: made again with each new tree (`tables`), never copied from the old root (`remake`), freed with it (`client_free`).
const SQUARE_ENTRIES: core::ops::Range<usize> = (ferros_sys::squares::GPU_BASE >> 39) as usize..256;
/// The display's slot (GPU-COMPOSE.md 2.4, 2026-11-21): slot 0 (group 0, address space 1, doorbell 1) is the display's alone and never given to another client, so no number of kists can take the compositor's GPU.
const DISPLAY_SLOT: usize = 0;

/// What the threads share, fixed before they start.
struct Svc {
    g: Gpu,
    sh: Shared,
    cores: u64,
    max_threads: u32,
    grants: u64,
    irq: u64,
    surfaces_ok: bool,
    /// Whether the GPU stamps a job's start and end (`STORE_STATE`: its stream has the registers, and the GPU's timestamp runs), and its timestamp's lead on the CPU's counter.
    stamps: bool,
    stamp_offset: u64,
}

/// A job in a slot's stream, oldest first: its sequence, the client's job number (`CALL` for a call), whether it was refused (no words written: it ends as it reaches the head), and when its doorbell rang.
#[derive(Clone, Copy, Default)]
struct Flight {
    seq: u32,
    job: u64,
    refused: bool,
    submitted: u64,
}
const CALL: u64 = u64::MAX;
/// The most a slot holds in flight: a queue's deepest and a call, rounded up.
const FLIGHT: usize = 1 << 5;

/// A client's queue as the service holds it: the window address of its start (its `SUBMIT` word), its GPU address in the client's space, its depth, and the next job number to take.
#[derive(Clone, Copy)]
struct Queue {
    cpu: usize,
    gpu: u64,
    depth_log2: u32,
    taken: u64,
}

impl Queue {
    fn ring(&self) -> q::Ring<'static> {
        // SAFETY: the queue lies in a block the kernel keeps held while the service holds its client's epoch (process.rs `gpu_hold`): mapped at `cpu` in the blocks' window for this process, `q::bytes(depth_log2)` long (checked at the open), 8-aligned; every word an atomic.
        let words = unsafe { core::slice::from_raw_parts(self.cpu as *const AtomicU64, q::bytes(self.depth_log2) / 8) };
        q::Ring::new(words, self.depth_log2).unwrap()
    }
}

/// A client's slot: its own group and address space; its stream, descriptor page and sequence page in gpu-mem; its tables, its code and its kernels in pages of the room (`ROOM`); and the client bound to it, by the kernel's stamp.
struct Slot {
    mem: SlotMem,
    ring: usize,
    desc: usize,
    flag: usize,
    /// What its client's last stamp named (`bind`), kept to make its tables again: the regions, and the frames of those in a window, in order.
    regions: [(u64, u64); ferros_sys::gpu::REGIONS],
    nregions: usize,
    frames: [u64; ferros_sys::gpu::FRAMES],
    nframes: usize,
    /// Its client's camera view is mapped in its space; and mapped cacheable on the GPU, every job ending with the GPU's caches invalidated (`q::END_FLUSH`; the default since 2026-11-20; op 5's byte 0 maps it non-cacheable, the measure).
    camera: bool,
    camera_cached: bool,
    /// What of its client's memory its space maps cached on the GPU rather than coherent (op 8, the client's own declaration; everything coherent until it sends one, and again for each new client of the slot).
    cached: Cached,
    /// Its address space's root (a page of the room, as every table under it), 0 before its first client.
    root: usize,
    /// Its tables do not hold what its client's last stamp named: the room had no page for them (`remake`), so they are made again at its client's next request.
    stale: bool,
    /// Its own region's tables changed in place since the GPU last took its space (`settle`): a page mapped or unmapped there.
    dirty: bool,
    insert: usize,
    client: Option<Key>,
    /// Its client's block (its window base and bytes when bound).
    block: (u64, u64),
    kist: bool,
    /// Its client is the display (GPU-COMPOSE.md 1.2, 2026-11-21: its stamp carries the view, `ferros_sys::gpu::View`): slot 0, its alone, at priority 15 alone; its phases at `PHASES_VA` read-write and the windows it composes read-only (`ro`, their frames in `ro_frames`, 16 a slot in slot order).
    display: bool,
    phases: (u64, u64),
    ro: u32,
    ro_frames: [u64; RO_FRAMES],
    /// The squares the display composes (docs/PUCK-LAYERS.md; carved as asked since 2026-12-29), read-only at `squares::GPU_BASE` plus each one's place, as its last stamp listed them: as many as it views.
    squares: Squares,
    /// The client's own squares, which its GPU jobs write (an orb's): read-write at the same addresses.
    own: Squares,
    /// Its client asked to run as a kist runs (op 7, a measure: a client may only give up its standing), until the slot is given to another client.
    demoted: bool,
    /// A job of its client's was refused for the resource table it named, and the console has said so (once a client: the record's status tells the client each time).
    table_said: bool,
    /// Its group's priority now, and when its client was last served among the kists (`rotate`).
    prio: u32,
    turn: u64,
    /// When it last took a job (a count of jobs), for choosing the slot used longest ago.
    used: u64,
    /// Its group is running (started, not ended since).
    running: bool,
    /// Its client's kernels' records made so far (every handle under it has one, live or freed), the first freed one (a handle plus 1, 0 none) and how many are live.
    kernels: u32,
    kfree: u32,
    klive: u32,
    /// Where the next kernel's code goes in its client's space when no freed record's addresses fit it, and the pages a call's code has mapped at `CALL_VA`.
    code_next: u64,
    call_pages: usize,
    queue: Option<Queue>,
    /// The next sequence a job of this slot's ends with, and its jobs in flight, `head` the oldest.
    seq: u32,
    flight: [Flight; FLIGHT],
    head: usize,
    len: usize,
    /// When the oldest in flight became the oldest: its guard counts from here.
    head_since: u64,
}

impl Slot {
    const EMPTY: Slot = Slot { mem: SlotMem { susp_va: 0, uio_va: 0, uio: 0 }, ring: 0, desc: 0, flag: 0, regions: [(0, 0); ferros_sys::gpu::REGIONS], nregions: 0, frames: [0; ferros_sys::gpu::FRAMES], nframes: 0, camera: false, camera_cached: true, cached: Cached::COHERENT, root: 0, stale: false, dirty: false, insert: 0, client: None, block: (0, 0), kist: false, display: false, phases: (0, 0), ro: 0, ro_frames: [0; RO_FRAMES], squares: alloc::vec::Vec::new(), own: alloc::vec::Vec::new(), demoted: false, table_said: false, prio: 0, turn: 0, used: 0, running: false, kernels: 0, kfree: 0, klive: 0, code_next: KCODE_VA, call_pages: 0, queue: None, seq: 1, flight: [Flight { seq: 0, job: 0, refused: false, submitted: 0 }; FLIGHT], head: 0, len: 0, head_since: 0 };
}

struct State {
    slots: [Slot; SLOTS],
    jobs: u64,
    /// Jobs in flight in every slot: the clock's want (`WANT`).
    inflight: usize,
    /// The kists' turns so far (`rotate`).
    turns: u64,
    /// A call's job ended (`events` to the main thread): its status, the service's µs, the GPU's µs, the fault's address and status.
    call: (u8, u32, u32, u64, u32),
}

static mut SVC: Option<Svc> = None;
/// Filled in place by `serve` before any thread starts (a slot is about 6 KiB: seven built on the main thread's stack and moved would be 40 KiB of it).
static mut ST: State = State { slots: [const { Slot::EMPTY }; SLOTS], jobs: 0, inflight: 0, turns: 0, call: (0, 0, 0, 0, 0) };
/// The lock over `ST` and the firmware's shared interface: three states, Drepper's futex mutex (0 free, 1 held, 2 held with waiters).
static LOCK: AtomicU64 = AtomicU64::new(0);
/// The service's growing room (ferros_gpuq::room): every slot's tables, its kernels' code and records, a call's code. Touched only under the lock.
static mut ROOM: q::room::Room = q::room::Room::new();

/// The room's frames: the kernel's, one a call (ferros_sys `gpu_frame_take`: the service's at its own address, admitted thru the GPU's fence), given back as one empties.
struct Frames(u64);
// SAFETY: the kernel answers a frame of `ferros_sys::gpu::FRAME` bytes at its own address, mapped for this process alone until it is given back (kernel process.rs `gpu_own_take`); `FRAME` here is that size.
unsafe impl q::room::Source for Frames {
    fn take(&mut self) -> Option<usize> {
        ferros_sys::gpu_frame_take(self.0)
    }
    fn give(&mut self, frame: usize) -> bool {
        ferros_sys::gpu_frame_give(self.0, frame)
    }
}
const _: () = assert!(q::room::FRAME as u64 == ferros_sys::gpu::FRAME);

/// The room and where its frames come from. Under the lock.
fn room(s: &Svc) -> (&'static mut q::room::Room, Frames) {
    // SAFETY: touched only under the lock, which every caller holds.
    (unsafe { &mut *(&raw mut ROOM) }, Frames(cap(s.grants, S_ARENA)))
}

/// Kernel `h`'s record's address in its client's space, and where the service reaches it (None where no page of records is mapped for it).
fn rec_va(h: u32) -> u64 {
    KDESC_VA + REC as u64 * h as u64
}
fn rec(root: usize, h: u32) -> Option<usize> {
    let va = rec_va(h);
    q::room::page_at(root, va & !(PAGE as u64 - 1)).map(|p| p + (va as usize & (PAGE - 1)))
}

/// A slot's own region let go, whole: its client's kernels' code and records and a call's code back to the room, their tables with them. Its group has ended (nothing of its runs), and its next start takes its space afresh (`ensure_running`). Under the lock.
fn own_free(s: &Svc, sl: &mut Slot) {
    let (room, mut src) = room(s);
    if sl.root != 0 {
        for i in 1..512 {
            let e = rd64(sl.root + 8 * i);
            if e & 3 == 3 {
                q::room::free_tree(room, &mut src, (e & 0x0000_FFFF_FFFF_F000) as usize, 1, true);
                wr64(sl.root + 8 * i, 0);
            }
        }
    }
    sl.kernels = 0;
    sl.kfree = 0;
    sl.klive = 0;
    sl.code_next = KCODE_VA;
    sl.call_pages = 0;
    sl.dirty = true;
}

/// A slot's space as the GPU must see it: when its own region's tables changed in place and its group runs, taken again (`space_install`: the tables' lines the GPU's L2 kept and its walks dropped, since its walker reads tables thru that cache). A group not running takes its space at its start. False, and said, when the GPU did not take it. Under the lock.
fn settle(s: &Svc, sl: &mut Slot, k: usize) -> bool {
    if !sl.dirty || !sl.running {
        return true;
    }
    let ok = space_install(&s.g, k + 1, sl.root);
    if ok {
        sl.dirty = false;
    } else {
        say!(s.grants, "gpu: slot {k}'s address space did not take its changed tables\n");
    }
    ok
}

/// Each slot thread's doorbell while its slot has no queue: moved when one opens there.
static SLOT_BELL: [AtomicU64; SLOTS] = [const { AtomicU64::new(0) }; SLOTS];
/// The main thread's doorbell for its call's job: moved by `events` when the job ends.
static CALL_BELL: AtomicU64 = AtomicU64::new(0);
/// The clock's want, 1 while any job is in flight: `clock` turns the switch to it.
static WANT: AtomicU64 = AtomicU64::new(0);
/// Jobs put in flight since the service began (`fly`): the clock's look at each display frame tells "nothing since the last frame" by it not moving.
static ACTIVITY: AtomicU64 = AtomicU64::new(0);
/// The clock held up whatever the queues hold (op 6, a development measure: the frame's cost of the turns, docs/GPU-KISTS.md "Power and clock by events").
static CLOCK_HOLD: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

static mut EVENTS_STACK: [u8; 1 << 14] = [0; 1 << 14];
static mut CLOCK_STACK: [u8; 1 << 13] = [0; 1 << 13];
static mut CAMERA_STACK: [u8; 1 << 14] = [0; 1 << 14];
/// The camera's bell word (`camera_watch`): the kernel writes its count here and wakes it.
static CAMERA_BELL: AtomicU64 = AtomicU64::new(0);
static mut SLOT_STACKS: [[u8; 1 << 14]; SLOTS] = [[0; 1 << 14]; SLOTS];

fn svc() -> &'static Svc {
    // SAFETY: set once by `serve` before any thread that reads it starts, never written again.
    unsafe { (*(&raw const SVC)).as_ref().unwrap() }
}

fn lock() {
    if LOCK.compare_exchange(0, 1, Ordering::Acquire, Ordering::Relaxed).is_ok() {
        return;
    }
    while LOCK.swap(2, Ordering::Acquire) != 0 {
        ferros_sys::wait(&LOCK, 2, 0);
    }
}

fn unlock() {
    if LOCK.swap(0, Ordering::Release) == 2 {
        ferros_sys::wake(&LOCK, 1);
    }
}

/// `f` over the state with the lock held.
fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    lock();
    // SAFETY: `ST` is set before any thread starts and touched only here, under the lock.
    let r = f(unsafe { &mut *(&raw mut ST) });
    unlock();
    r
}

/// Slot `k`'s group's blocks in the shared interface: CSG input and output, stream 0's input and output (GPU.md, ferros-csf-spec.md: group n at G#0400_1000 + n · G#A0).
fn blocks(sh: &Shared, k: usize) -> (u32, u32, u32, u32) {
    let gctl = 0x0400_1000u32 + 0xA0 * k as u32;
    (sh.rd(gctl + 4), sh.rd(gctl + 8), sh.rd(gctl + 0x40 + 4), sh.rd(gctl + 0x40 + 8))
}

/// GLB_DB_REQ's bit `bit` toggled against GLB_DB_ACK, then doorbell 0: the firmware looks at that group's request.
fn glb_doorbell(g: &Gpu, sh: &Shared, bit: u32) {
    let (gin, gout) = (sh.rd(0x0400_0008), sh.rd(0x0400_000C));
    sh.wr(gin + 0x08, (sh.rd(gin + 0x08) & !bit) | ((sh.rd(gout + 0x08) ^ bit) & bit));
    g.doorbell(0);
}

/// The command-stream group of slot `k` (group k, address space k + 1, doorbell k + 1), started as kbase starts one (program_cs, program_csg_slot): its stream's ring (`RING_PAGES`) and user-IO pages, every ack interrupt, START; the group's cores, endpoints and `priority`, its address space, its suspend buffer, START. False if the firmware did not acknowledge it in 100 ms. Under the lock.
fn group_start(g: &Gpu, sh: &Shared, k: usize, sl: &mut Slot, cores: u64, priority: u32) -> bool {
    let (cin, cout, sin, sout) = blocks(sh, k);
    let doorbell = k as u32 + 1;
    // A fresh queue: its user-IO pages zeroed (insert and extract at 0), as kbase gives a new queue.
    for w in 0..2 * PAGE / 8 {
        wr64(sl.mem.uio + 8 * w, 0);
    }
    sl.insert = 0;
    sh.wr(sin + 0x10, RING_VA as u32);
    sh.wr(sin + 0x14, (RING_VA >> 32) as u32);
    sh.wr(sin + 0x18, (RING_PAGES * PAGE) as u32);
    sh.wr(sin + 0x30, sl.mem.uio_va as u32);
    sh.wr(sin + 0x34, (sl.mem.uio_va >> 32) as u32);
    sh.wr(sin + 0x38, (sl.mem.uio_va + PAGE as u64) as u32);
    sh.wr(sin + 0x3C, ((sl.mem.uio_va + PAGE as u64) >> 32) as u32);
    sh.wr(sin + 0x04, doorbell << 8);
    sh.wr(sin + 0x0C, 0xFFFF_FFFF);
    let cs_ack = sh.rd(sout);
    let keep = 1 << 27 | 1 << 30 | 1 << 31;
    sh.wr(sin, (cs_ack & keep) | 1 << 10 | 1 << 8 | 1 << 12 | 1);
    unsafe { core::arch::asm!("dmb osh") };
    sh.wr(cin + 0x08, (sh.rd(cin + 0x08) & !1) | ((sh.rd(cout + 0x08) ^ 1) & 1));
    sh.wr(cin + 0x20, cores as u32);
    sh.wr(cin + 0x24, (cores >> 32) as u32);
    sh.wr(cin + 0x28, cores as u32);
    sh.wr(cin + 0x2C, (cores >> 32) as u32);
    sh.wr(cin + 0x30, g.rd64(TILER_PRESENT) as u32);
    sh.wr(cin + 0x34, cores.count_ones() | cores.count_ones() << 8 | 1 << 16 | priority << 28);
    sh.wr(cin + 0x38, 0);
    sh.wr(cin + 0x50, k as u32 + 1);
    sh.wr(cin + 0x40, sl.mem.susp_va as u32);
    sh.wr(cin + 0x44, (sl.mem.susp_va >> 32) as u32);
    sh.wr(cin + 0x48, 0);
    sh.wr(cin + 0x4C, 0);
    sh.wr(cin + 0x04, 0xFFFF_FFFF);
    sh.wr(cin, (sh.rd(cin) & !7) | 1);
    unsafe { core::arch::asm!("dmb osh") };
    glb_doorbell(g, sh, 1 << k);
    g.wait(100, |_| sh.rd(cout) & 7 == 1 && sh.rd(sout) & 7 == 1)
}

/// Slot `k`'s group ended (CSG_REQ's state TERMINATE, 0): whatever job it runs stops, kbase's way of ending a context's groups. False if the firmware did not acknowledge it in 100 ms. Under the lock.
fn group_end(g: &Gpu, sh: &Shared, k: usize) -> bool {
    let (cin, cout, _, _) = blocks(sh, k);
    sh.wr(cin, sh.rd(cin) & !7);
    unsafe { core::arch::asm!("dmb osh") };
    glb_doorbell(g, sh, 1 << k);
    g.wait(100, |_| sh.rd(cout) & 7 == 0)
}

/// The GPU's L2 and its cores' load-store caches cleaned and invalidated, the rest invalidated (GPU_COMMAND FLUSH_CACHES: panthor `GPU_FLUSH_CACHES(CACHE_CLEAN | CACHE_INV, CACHE_CLEAN | CACHE_INV, CACHE_INV)`, G#2_3304), CLEAN_CACHES_COMPLETED (GPU_IRQ bit 17) waited for; false when it did not complete in 64 ms.
/// Found on the 8a (2026-11-20): a job's group ended mid-job (a CLOSE with the camera's job in flight) left its command stream's timestamp store dirty in the L2, with no end-of-job flush to write it out; the next client's job's flush wrote it after the client's memory had gone back to the pool, and the GPU's fence refused the write (G#8_9240_1A40, a permission fault, a write). Had those frames been another client's by then, the write would have landed in that client's memory.
/// So every group ended with a job in it is followed by this before its memory may go (`queue_end`, `reap`), as kbase flushes the GPU's caches when it takes a context's address space down.
fn caches_flush(g: &Gpu) -> bool {
    const CLEAN_CACHES_COMPLETED: u32 = 1 << 17;
    g.wr(GPU_IRQ_CLEAR, CLEAN_CACHES_COMPLETED);
    g.wr(GPU_COMMAND, 4 | 0x233 << 8);
    let ok = g.wait(64, |g| g.rd(GPU_IRQ_RAWSTAT) & CLEAN_CACHES_COMPLETED != 0);
    g.wr(GPU_IRQ_CLEAR, CLEAN_CACHES_COMPLETED);
    ok
}

/// Address space `n` given `root`: the walks and lines of whatever tables it had dropped first (LOCKADDR over the whole 48-bit space, LOCK, FLUSH_PT, which cleans and invalidates the L2 and the MMU's cached walks with it: kbase's sequence for changed mappings on arch 11, ferros-csf-spec.md), then TRANSCFG, TRANSTAB, MEMATTR and UPDATE (`Gpu::install`).
fn space_install(g: &Gpu, n: usize, root: usize) -> bool {
    let idle = |g: &Gpu| g.rd(Gpu::as_reg(n, AS_STATUS)) & 1 == 0;
    if !g.wait(64, idle) {
        return false;
    }
    // LOCKADDR: base 0, SIZE = log2(2^48) - 1.
    g.wr64(Gpu::as_reg(n, AS_LOCKADDR), 47);
    g.wr(Gpu::as_reg(n, AS_COMMAND), 2);
    if !g.wait(64, idle) {
        return false;
    }
    g.wr(Gpu::as_reg(n, AS_COMMAND), 4);
    if !g.wait(64, idle) {
        return false;
    }
    g.install(n, root)
}

/// A group that would not end: its job may still run in its client's address space, and that client may have ended and its memory be another's soon. The service ends, one shot: the GPU's next service soft-resets it before it serves (every job on it stopped), and the kernel holds every block and surface an ended client's job could reach until that service takes its first request (process.rs `gpu_drain`; the holds of queues go with this process, `gpu_ending`). Clients fall back as they do without a GPU service until it is started again (`diag "restart gpu"`).
fn stuck(grants: u64, k: usize) -> ! {
    say!(grants, "gpu: slot {k}'s group did not end in 100 ms: the service ends, so the GPU is reset before it runs anything more\n");
    exit(1)
}

/// The guard of a slot's job, in counter ticks: a system client's 2^10 ms, a kist's 2^8 ms.
fn guard(s: &Svc, kist: bool) -> u64 {
    s.g.f / 1000 * if kist { GUARD_KIST_MS } else { GUARD_SYSTEM_MS }
}

/// When slot `sl`'s oldest job's guard passes, as a wait's deadline: 0 (none) while nothing of it is in flight. Under the lock.
fn guard_at(s: &Svc, sl: &Slot) -> u64 {
    if sl.len == 0 { 0 } else { sl.head_since + guard(s, sl.kist) }
}

/// Slot `k` looked at after a wait that may have reached its guard: a late oldest job ends with its group (`reap`, which also lands any that ended and answers a call's), the `DONE` word to wake returned. The main thread's call bell is moved here when a call's job ended, as `events` moves it.
fn guard_check(k: usize) -> Option<usize> {
    let s = svc();
    let (w, call) = with(|st| {
        let at = guard_at(s, &st.slots[k]);
        if at == 0 || ferros_sys::now() < at {
            return (None, false);
        }
        let mut w = None;
        let call = reap(st, k, ferros_sys::now(), &mut w);
        (w, call)
    });
    if call {
        CALL_BELL.fetch_add(1, Ordering::Release);
        ferros_sys::wake(&CALL_BELL, 1);
    }
    w
}

/// SYS_DMA on the blocks' window (`arena`): x1 = 7 hold or let go of an epoch's GPU work with its queue word, 8 whether an epoch lives (process.rs `gpu_hold`, `gpu_alive`).
fn hold(epoch: u64, on: bool, word: usize) -> bool {
    ferros_sys::svc(ferros_sys::nr::DMA, cap(svc().grants, S_ARENA), 7, epoch, on as u64, word as u64) == 0
}
fn alive(epoch: u64) -> bool {
    ferros_sys::svc(ferros_sys::nr::DMA, cap(svc().grants, S_ARENA), 8, epoch, 0, 0) == 1
}

/// Slot `k`'s group running, its client's space installed: started afresh when it is not. False when the firmware did not start it. Under the lock.
fn ensure_running(s: &Svc, sl: &mut Slot, k: usize) -> bool {
    if sl.running {
        return true;
    }
    MMU_FAULTS[k + 1].store(0, Ordering::Relaxed);
    sl.prio = base_priority(sl);
    let installed = space_install(&s.g, k + 1, sl.root);
    if installed {
        sl.dirty = false;
    }
    let ok = installed && group_start(&s.g, &s.sh, k, sl, s.cores, sl.prio);
    sl.running = ok;
    ok
}

/// A slot's group's priority when it starts: the display's 15 alone, another system client's 14, a kist's 8 (and a client that asked to run as one, op 7).
fn base_priority(sl: &Slot) -> u32 {
    if sl.display {
        PRIORITY_DISPLAY
    } else if as_kist(sl) {
        PRIORITY_KIST
    } else {
        PRIORITY_SYSTEM
    }
}

/// Whether a slot's client runs as a kist: one, or one that asked to (op 7).
fn as_kist(sl: &Slot) -> bool {
    sl.kist || sl.demoted
}

/// A running group's priority changed (CSG_EP_REQ's bits 31:28 with the rest as `group_start` wrote them, then CSG_REQ's ENDPOINT_CONFIG, bit 4, toggled against its ack and the group's doorbell rung: panthor's CSG_ENDPOINT_CONFIG). No wait for the ack: a change still unacknowledged is not toggled again (that would take it back), its request word rewritten, which the firmware reads when it takes it. Under the lock.
fn group_priority(s: &Svc, k: usize, priority: u32) {
    let (cin, cout, _, _) = blocks(&s.sh, k);
    let n = s.cores.count_ones();
    s.sh.wr(cin + 0x34, n | n << 8 | 1 << 16 | priority << 28);
    const EP_CFG: u32 = 1 << 4;
    if (s.sh.rd(cin) ^ s.sh.rd(cout)) & EP_CFG == 0 {
        s.sh.wr(cin, s.sh.rd(cin) ^ EP_CFG);
        unsafe { core::arch::asm!("dmb osh") };
        glb_doorbell(&s.g, &s.sh, 1 << k);
    }
}

/// The kists take turns (the coordinator, 2026-11-21, after compbench beside a hostile client at the same priority: the firmware ran the hostile's group whole and the other's job ended at its guard, so one kist keeping work queued could starve every other kist, Lumis's RAW encode among them).
/// At each kist job's end (`reap`), when another kist's group has work in flight, the kists' running groups are ranked by when each was last served: the one served longest ago at 8, the next at 7, and so on down, the one whose job just ended last. The firmware runs the highest with work first, so each kist with work gets the GPU in turn, a job at a time. An event (a job's end), never a timer; nothing changes while one kist alone has work. The display (15) and the other system clients (14) are above every kist and never turned.
fn rotate(st: &mut State, k: usize) {
    if !as_kist(&st.slots[k]) || !(0..SLOTS).any(|j| j != k && as_kist(&st.slots[j]) && st.slots[j].running && st.slots[j].len > 0) {
        return;
    }
    st.turns += 1;
    st.slots[k].turn = st.turns;
    let s = svc();
    let mut ranked = [0usize; SLOTS];
    let mut n = 0;
    for j in (0..SLOTS).filter(|&j| as_kist(&st.slots[j]) && st.slots[j].running) {
        // In order of their turns, oldest first (insertion: seven slots at most).
        let mut at = n;
        while at > 0 && st.slots[ranked[at - 1]].turn > st.slots[j].turn {
            ranked[at] = ranked[at - 1];
            at -= 1;
        }
        ranked[at] = j;
        n += 1;
    }
    for (rank, &j) in ranked[..n].iter().enumerate() {
        let p = PRIORITY_KIST - rank as u32;
        if st.slots[j].prio != p {
            st.slots[j].prio = p;
            group_priority(s, j, p);
        }
    }
}

/// `words` appended to slot `k`'s stream (padded with NOPs to the next 64 bytes: the front end fetches the ring a line at a time and keeps the line, 2026-11-04), its insert offset published, its doorbell rung. The ring is `RING_PAGES` and the stream reads it at the insert offset modulo that: a slot holds at most `FLIGHT` jobs of at most `JOB_WORDS_MOST` words, less than the ring, so no word the stream has not read is written over. Under the lock.
fn append(s: &Svc, sl: &mut Slot, k: usize, words: &[u64]) {
    let size = RING_PAGES * PAGE;
    let at = sl.insert;
    for (j, &w) in words.iter().enumerate() {
        wr64(sl.ring + (at + 8 * j) % size, w);
    }
    let end = (at + 8 * words.len()).next_multiple_of(64);
    for p in (at + 8 * words.len()..end).step_by(8) {
        wr64(sl.ring + p % size, 0);
    }
    unsafe { core::arch::asm!("dmb osh") };
    sl.insert = end;
    wr64(sl.mem.uio, end as u64);
    // The insert is a store to Normal non-cacheable memory and the doorbell a store to Device memory: the two are not ordered for the firmware without a barrier between them (Linux's writel puts one before every register write for this).
    // Without it the ring could reach the firmware before the insert, which then found the stream at its end and called the group idle with a job in it (husky, 2026-12-30: two guards in 190 s, each job run at once by a second ring).
    unsafe { core::arch::asm!("dmb osh") };
    s.g.doorbell(k + 1);
}

/// A job put in flight on slot `k`: its sequence, and the clock's want. Under the lock.
fn fly(st: &mut State, k: usize, f: Flight) {
    let sl = &mut st.slots[k];
    if sl.len == 0 {
        sl.head_since = f.submitted;
    }
    sl.flight[(sl.head + sl.len) % FLIGHT] = f;
    sl.len += 1;
    st.inflight += 1;
    ACTIVITY.fetch_add(1, Ordering::Relaxed);
    if st.inflight == 1 {
        WANT.store(1, Ordering::Release);
        ferros_sys::wake(&WANT, 1);
    }
}

/// The oldest job of slot `k` ended: out of flight, and the clock's want. Under the lock.
fn land(st: &mut State, k: usize, now: u64) -> Flight {
    let sl = &mut st.slots[k];
    let f = sl.flight[sl.head];
    sl.head = (sl.head + 1) % FLIGHT;
    sl.len -= 1;
    sl.head_since = now;
    st.inflight -= 1;
    if st.inflight == 0 && !CLOCK_HOLD.load(Ordering::Relaxed) {
        WANT.store(0, Ordering::Release);
        ferros_sys::wake(&WANT, 1);
    }
    f
}

/// Slot `k`'s queue ended (`why`) and let go: every job still in flight lost, `DONE` caught up with what was taken, its group ended, the epoch's hold let go, the slot unbound when its client is gone (`unbind`). Under the lock; the caller wakes `DONE` (returned) and `SUBMIT`.
fn queue_end(st: &mut State, k: usize, why: u64, unbind: bool) -> Option<usize> {
    let s = svc();
    let now = ferros_sys::now();
    if st.slots[k].running && !group_end(&s.g, &s.sh, k) {
        stuck(s.grants, k);
    }
    // A job stopped mid-way leaves its writes in the GPU's caches: written out now, while its memory is still its client's (`caches_flush`).
    if st.slots[k].len > 0 && !caches_flush(&s.g) {
        stuck(s.grants, k);
    }
    st.slots[k].running = false;
    let qu = st.slots[k].queue.take();
    while st.slots[k].len > 0 {
        let f = land(st, k, now);
        if f.job == CALL {
            // A call's job ended with the group: its caller answered 2 (the main thread waits on the bell).
            st.call = (2, ((now - f.submitted) * 1_000_000 / s.g.f) as u32, 0, 0, 0);
            CALL_BELL.fetch_add(1, Ordering::Release);
            ferros_sys::wake(&CALL_BELL, 1);
        } else if let Some(qu) = qu {
            qu.ring().end(f.job, q::S_LOST, f.submitted, now, (0, 0), 0);
        }
    }
    let epoch = st.slots[k].client.map_or(0, |c| c.epoch);
    if let Some(qu) = qu {
        let r = qu.ring();
        r.finish(qu.taken, why);
        r.mark_closed();
    }
    hold(epoch, false, 0);
    if unbind {
        // Its client is gone: its kernels and a call's code go back to the room now. The tables of its own memory stay until the slot is bound again (`camera_watch` makes them once more without a camera view).
        st.slots[k].client = None;
        own_free(s, &mut st.slots[k]);
    }
    qu.map(|qu| qu.cpu)
}

/// What a slot's queue's `DONE` is now: its oldest job still in flight (every one before it ended), or every job taken when none is.
fn queue_done(sl: &Slot) -> u64 {
    let taken = sl.queue.map_or(0, |qu| qu.taken);
    (0..sl.len).map(|i| sl.flight[(sl.head + i) % FLIGHT]).find(|f| f.job != CALL).map_or(taken, |f| f.job)
}

/// The proof this service owes a boot slot that is proving itself (kernel proving.rs, SYS_PROVED; docs/BOOT.md "The slot proves itself"): 0 not said yet, 1 a job ran to its end and the kernel was told, 2 a system client's job failed before any had run and the kernel was told.
/// Each slot's calls measured (`reap`): how many, and the sums in microseconds of the doorbell to the GPU's start, the run, and its end to the landing. Under the lock.
static mut CALL_PARTS: [[i64; 4]; SLOTS] = [[0; 4]; SLOTS];
/// Each slot's queue's jobs measured the same way (`reap`), a window of 1024 jobs at a time: how many, the sums in microseconds of the service taking the job to the GPU's start, the run, and its end to the landing, the most of the first and of the last, and how many had another slot's job land between their taking and their landing. Under the lock.
static mut QUEUE_PARTS: [[i64; 7]; SLOTS] = [[0; 7]; SLOTS];
/// The slot whose job landed last and when (the CPU's counter), for the count above. Under the lock.
static mut LAST_LANDED: (usize, u64) = (0, 0);
/// Said once a service, from `reap`, where a job's end is known: an event, never a wait.
static PROOF: AtomicU64 = AtomicU64::new(0);

/// A job ran to its end: the proof, the first time.
fn proof_ran() {
    if PROOF.swap(1, Ordering::AcqRel) != 1 {
        ferros_sys::proving::proved(ferros_sys::proving::GPU_JOB);
    }
}

/// A job failed with none having run yet: said once, and only for a system client's job (a kist's own bad kernel is the kist's failure, not the GPU's). `detail`: bits 32 up 1 a fault in its address space, 2 a command-stream fault, 3 its guard passed; bits 0 to 31 the fault's status word.
fn proof_failed(kist: bool, detail: u64) {
    if !kist && PROOF.compare_exchange(0, 2, Ordering::AcqRel, Ordering::Acquire).is_ok() {
        ferros_sys::proving::failed(ferros_sys::proving::GPU_JOB, detail);
    }
}

/// Slot `k`'s jobs that ended, in order, their results written; then whether its oldest failed (a fault in its space, a command-stream fault, its guard passed), which ends its group and its queue, no other. Under the lock. Fills `wake` with the `DONE` word to wake, and says whether a call's job ended.
fn reap(st: &mut State, k: usize, now: u64, wake: &mut Option<usize>) -> bool {
    let s = svc();
    let mut call = false;
    let last = rd32(st.slots[k].flag + SEQ_AT);
    let qu = st.slots[k].queue;
    let mut landed = false;
    while st.slots[k].len > 0 {
        let h = st.slots[k].flight[st.slots[k].head];
        // A refused job ends as it reaches the head; a run one once its sequence is set (the slot's sequences grow by one a job, so the wrapping difference orders them).
        if !h.refused && (last.wrapping_sub(h.seq) as i32) < 0 {
            break;
        }
        let f = land(st, k, now);
        landed = true;
        if f.job == CALL {
            let sl = &st.slots[k];
            let (t0, t1) = (rd64(sl.flag + CALL_STAMPS + 8), rd64(sl.flag + CALL_STAMPS + 16));
            let gpu_us = if s.stamps && t0 != 0 && t1 >= t0 { ((t1 - t0) * 1_000_000 / s.g.f) as u32 } else { 0 };
            st.call = (0, ((now - f.submitted) * 1_000_000 / s.g.f) as u32, gpu_us, 0, 0);
            call = true;
            // A measure (komodo, 2026-12-22: Mahere's calls read 2 to 5 ms from submit to landing past the GPU's own time, the display's queue 150 us): where a call's time outside its run goes, the doorbell to the GPU's start and the GPU's end to this landing, summed a slot and said at each power of two of its calls.
            // WHY wrapping, read as signed: the stamps are the GPU's counter less its lead on the CPU's, measured once, so a part may read a little under zero, and it is said as it reads.
            if gpu_us != 0 {
                let (g0, g1) = (t0.wrapping_sub(s.stamp_offset), t1.wrapping_sub(s.stamp_offset));
                let us = |t: u64| (t as i64) * 1_000_000 / s.g.f as i64;
                let m = unsafe { &mut (*(&raw mut CALL_PARTS))[k] };
                m[0] += 1;
                m[1] += us(g0.wrapping_sub(f.submitted));
                m[2] += gpu_us as i64;
                m[3] += us(now.wrapping_sub(g1));
                if (m[0] as u64).is_power_of_two() {
                    say!(s.grants, "gpu: slot {k}'s calls, A#{} so far: the doorbell to the GPU's start {} us, the run {} us, its end to the landing {} us, each on average\n", m[0], m[1] / m[0], m[2] / m[0], m[3] / m[0]);
                }
            }
        } else if let Some(qu) = qu {
            qu.ring().end(f.job, if f.refused { q::S_REFUSED } else { q::S_DONE }, f.submitted, now, (0, 0), s.stamp_offset);
            // A measure (komodo, 2026-12-23: a display frame's whole time read 1.6 to 9 ms past the GPU's own run in a pack): where a queue's job's time outside its run goes, as the calls' line above says it for a call, and whether another client's job landed meanwhile. Said every 1024 of a slot's jobs, then counted again from nought.
            // The time before the service took the job (the client's doorbell to this service's pass) is not in it: the service does not know when the client rang.
            let (g0, g1) = qu.ring().stamps(f.job);
            if !f.refused && g0 != 0 && g1 != 0 {
                let us = |t: u64| (t as i64) * 1_000_000 / s.g.f as i64;
                let m = unsafe { &mut (*(&raw mut QUEUE_PARTS))[k] };
                let (wait, land) = (us(g0.wrapping_sub(f.submitted)), us(now.wrapping_sub(g1)));
                m[0] += 1;
                m[1] += wait;
                m[2] += us(g1.wrapping_sub(g0));
                m[3] += land;
                if wait > m[4] {
                    m[4] = wait;
                }
                if land > m[5] {
                    m[5] = land;
                }
                let last = unsafe { *(&raw const LAST_LANDED) };
                // The other slot's landing after this job was taken, read as signed since both are the same counter.
                if last.0 != k && (last.1.wrapping_sub(f.submitted) as i64) > 0 {
                    m[6] += 1;
                }
                if m[0] == 1 << 10 {
                    say!(s.grants, "gpu: slot {k}'s queue, A#{} jobs: taken to the GPU's start {} us, the run {} us, its end to the landing {} us, each on average; the most {} us to the start and {} us to the landing; another slot's job landed meanwhile for A#{} of them\n", m[0], m[1] / m[0], m[2] / m[0], m[3] / m[0], m[4], m[5], m[6]);
                    *m = [0; 7];
                }
            }
        }
        // A job the GPU ran to its end (its sequence set; a refused one never ran).
        if !f.refused {
            proof_ran();
            unsafe { *(&raw mut LAST_LANDED) = (k, now) };
        }
    }
    if landed {
        if let Some(qu) = st.slots[k].queue {
            qu.ring().finish(queue_done(&st.slots[k]), 0);
            *wake = Some(qu.cpu + q::DONE * 8);
        }
        rotate(st, k);
    }
    if st.slots[k].len == 0 {
        return call;
    }
    let n_as = k + 1;
    let (cin, cout, sin, sout) = blocks(&s.sh, k);
    let fault = MMU_FAULTS[n_as].load(Ordering::Acquire);
    let cs = (s.sh.rd(sin) ^ s.sh.rd(sout)) & 1 << 31 != 0;
    let late = now >= st.slots[k].head_since + guard(s, st.slots[k].kist);
    if fault == 0 && !cs && !late {
        return call;
    }
    MMU_FAULTS[n_as].store(0, Ordering::Relaxed);
    let addr = MMU_ADDRS[n_as].load(Ordering::Relaxed);
    // The firmware writes a stream's status words only when it is asked to or when it suspends the group, so a job past its guard read CS_STATUS_CMD_PTR 0 whatever it had done (husky, 2026-12-27 and 2026-12-28: the deck's job, no fault, nothing to tell whether the firmware had taken it).
    // So they are asked for first, on this path alone: CSG_REQ's STATUS_UPDATE (bit 5, panthor_fw.h) toggled against its ack and the group's doorbell rung, 64 ms at most.
    // The stream's request and acknowledge words are read before it, as `cs` read them.
    let (cs_req, cs_ack) = (s.sh.rd(sin), s.sh.rd(sout));
    let updated = fault == 0 && {
        s.sh.wr(cin, (s.sh.rd(cin) & !(1 << 5)) | ((s.sh.rd(cout) ^ 1 << 5) & 1 << 5));
        unsafe { core::arch::asm!("dmb osh") };
        glb_doorbell(&s.g, &s.sh, 1 << k);
        s.g.wait(64, |_| (s.sh.rd(cin) ^ s.sh.rd(cout)) & 1 << 5 == 0)
    };
    let (cf, info, ptr) = (s.sh.rd(sout + 0x80), s.sh.rd(sout + 0x88) as u64 | (s.sh.rd(sout + 0x8C) as u64) << 32, s.sh.rd(sout + 0x40) as u64 | (s.sh.rd(sout + 0x44) as u64) << 32);
    let h = st.slots[k].flight[st.slots[k].head];
    let epoch = st.slots[k].client.map_or(0, |c| c.epoch);
    if fault != 0 {
        say!(s.grants, "gpu: slot {k} (epoch A#{epoch}): a job reached outside its memory: GPU address G#{addr:X}, AS_FAULTSTATUS G#{:X} ({}) in its own address space {n_as}; its group ended\n", fault as u32, exception(fault as u32));
    } else {
        say!(s.grants, "gpu: slot {k} (epoch A#{epoch}): a job {}: CS_FAULT G#{cf:X} ({}), CS_FAULT_INFO G#{info:X}, CS_STATUS_CMD_PTR G#{ptr:X}; its group ended\n", if cs { "faulted" } else { "did not finish in its guard" }, exception(cf));
        // The measure of it, every word as the hardware holds it now (GPU.md "A job past its guard" reads them).
        // Six lines: a console line holds 200 bytes, and three longer ones lost their ends on husky (2026-12-28).
        let sl = &st.slots[k];
        let us = |t: i64| t * 1_000_000 / s.g.f as i64;
        let (gin, gout) = (s.sh.rd(0x0400_0008), s.sh.rd(0x0400_000C));
        let last = unsafe { *(&raw const LAST_LANDED) };
        say!(s.grants, "gpu: slot {k}'s job A#{} (sequence A#{}) taken {} us ago, A#{} in flight; insert G#{:X} (the service's G#{:X}), extract G#{:X}, active G#{:X}\n", h.job, h.seq, us((now - h.submitted) as i64), sl.len, rd64(sl.mem.uio), sl.insert, rd64(sl.mem.uio + PAGE), rd32(sl.mem.uio + PAGE + 8));
        say!(s.grants, "gpu: slot {k}'s status {}: WAIT G#{:X}, REQ_RESOURCE G#{:X}, SCOREBOARDS G#{:X}, BLOCKED_REASON G#{:X}, CS_FATAL G#{:X}\n", if updated { "fresh" } else { "not updated in 64 ms" }, s.sh.rd(sout + 0x48), s.sh.rd(sout + 0x4C), s.sh.rd(sout + 0x5C), s.sh.rd(sout + 0x60), s.sh.rd(sout + 0x84));
        say!(s.grants, "gpu: slot {k}: CS_REQ G#{cs_req:X} ACK G#{cs_ack:X}, CSG_REQ G#{:X} ACK G#{:X}, CSG_DB G#{:X} G#{:X}, CSG_IRQ G#{:X} G#{:X}, EP_CURRENT G#{:X}, EP_REQ G#{:X}, STATUS_STATE G#{:X}\n", s.sh.rd(cin), s.sh.rd(cout), s.sh.rd(cin + 0x08), s.sh.rd(cout + 0x08), s.sh.rd(cout + 0x0C), s.sh.rd(cin + 0x0C), s.sh.rd(cout + 0x10), s.sh.rd(cout + 0x14), s.sh.rd(cout + 0x18));
        // The cores' power-off delay as the firmware holds it, beside how long the GPU had been without a job when this one was taken: the last landing of any slot to this job's taking, signed as both are the same counter.
        say!(s.grants, "gpu: GLB_REQ G#{:X} ACK G#{:X}, GLB_DB G#{:X} G#{:X}; the cores' power-off delay {} us; the job before landed {} us before this one was taken (slot {})\n", s.sh.rd(gin), s.sh.rd(gout), s.sh.rd(gin + 0x08), s.sh.rd(gout + 0x08), us((s.sh.rd(gin + 0x14) & 0x7FFF_FFFF) as i64), us(h.submitted.wrapping_sub(last.1) as i64), last.0);
        say!(s.grants, "gpu: GPU_STATUS G#{:X}, SHADER_READY G#{:X} of G#{:X}, PWRTRANS G#{:X}, PWRACTIVE G#{:X}, TILER_READY G#{:X}, L2_READY G#{:X}, MCU_STATUS G#{:X}\n", s.g.rd(GPU_STATUS), s.g.rd64(SHADER_READY), s.g.rd64(SHADER_PRESENT), s.g.rd64(SHADER_PWRTRANS), s.g.rd64(SHADER_PWRACTIVE), s.g.rd64(TILER_READY), s.g.rd64(L2_READY), s.g.rd(MCU_STATUS));
        say!(s.grants, "gpu: GPU_IRQ_RAWSTAT G#{:X}, JOB_IRQ_RAWSTAT G#{:X}, GPU_FAULTSTATUS G#{:X}; the clock wanted A#{}, A#{} in flight over every slot, the clock down at a frame A#{} times\n", s.g.rd(GPU_IRQ_RAWSTAT), s.g.rd(JOB_IRQ_RAWSTAT), s.g.rd(GPU_FAULTSTATUS), WANT.load(Ordering::Relaxed), st.inflight, CLOCK_FRAMES_DOWN.load(Ordering::Relaxed));
        // A measure (2026-12-29): the stream's own doorbell rung once more before its group is ended, and what the firmware does in the 64 ms after.
        // Four guards on husky showed one shape: the stream one job short of its insert, the group idle by the firmware's word (STATUS_STATE bit 0), no shader core on, the job taken while the one before was still in flight.
        // If the second ring runs the job, the first was lost between the stream's last look at its insert and the firmware's calling it idle; if not, the cores do not come on for a ring at all.
        // The group is ended either way: this only tells which.
        if !cs {
            let rung = ferros_sys::now();
            s.g.doorbell(k + 1);
            let ran = s.g.wait(64, |_| rd64(sl.mem.uio + PAGE) == rd64(sl.mem.uio));
            say!(s.grants, "gpu: slot {k}'s doorbell rung again: extract G#{:X} of insert G#{:X} {} us after, the job {}; SHADER_READY G#{:X}, PWRTRANS G#{:X}, STATUS_STATE G#{:X}\n", rd64(sl.mem.uio + PAGE), rd64(sl.mem.uio), us((ferros_sys::now() - rung) as i64), if ran { "ran" } else { "did not run" }, s.g.rd64(SHADER_READY), s.g.rd64(SHADER_PWRTRANS), s.sh.rd(cout + 0x18));
        }
    }
    // The job ended with its group, whatever state it is in (past its guard, stalled, faulted): no other client's job waits behind it, and its group starts afresh at its client's next job or queue.
    if !group_end(&s.g, &s.sh, k) || !caches_flush(&s.g) {
        stuck(s.grants, k);
    }
    st.slots[k].running = false;
    proof_failed(st.slots[k].kist, if fault != 0 { 1 << 32 | fault as u32 as u64 } else if cs { 2 << 32 | cf as u64 } else { 3 << 32 });
    let status = if fault != 0 { q::S_OUTSIDE } else { q::S_FAILED };
    let mut first = true;
    while st.slots[k].len > 0 {
        let f = land(st, k, now);
        if f.job == CALL {
            st.call = (if fault != 0 { OUTSIDE } else { 2 }, ((now - f.submitted) * 1_000_000 / s.g.f) as u32, 0, addr, fault as u32);
            call = true;
        } else if let Some(qu) = qu {
            let (st_, fa) = if first && h.job == f.job { (status, if fault != 0 { (addr, fault as u32 as u64) } else { (0, 0) }) } else { (q::S_LOST, (0, 0)) };
            qu.ring().end(f.job, st_, f.submitted, now, fa, s.stamp_offset);
        }
        first = false;
    }
    if let Some(qu) = qu {
        let r = qu.ring();
        r.finish(qu.taken, q::E_FAULT);
        *wake = Some(qu.cpu + q::DONE * 8);
    }
    call
}

/// The GPU's job interrupt, on a thread of its own: each group's events acknowledged as kbase does (CSG_ACK's IDLE, SYNC_UPDATE and progress bits into CSG_REQ, CSG_IRQ_ACK = CSG_IRQ_REQ), then every slot's jobs that ended landed (`reap`), its client's `DONE` woken, a call's main thread woken.
/// No deadline here: a job's guard is its waiter's (`guard_check`), the slot's thread for a queue's jobs and the main thread for a call's, each asleep until its own slot's oldest job's guard at most, so a job put in flight while this thread sleeps is guarded all the same.
extern "C" fn events(_: u64) -> ! {
    let s = svc();
    loop {
        let r = ferros_sys::irq_wait(s.irq, 0);
        let now = ferros_sys::now();
        let mut wakes = [None; SLOTS];
        let call = with(|st| {
            if r == 0 {
                let raw = s.g.rd(JOB_IRQ_RAWSTAT);
                s.g.wr(JOB_IRQ_CLEAR, raw);
                for j in 0..SLOTS {
                    if raw & 1 << j != 0 {
                        let (ji, jo, _, _) = blocks(&s.sh, j);
                        let mask = 1 << 28 | 1 << 29 | 1 << 31;
                        s.sh.wr(ji, (s.sh.rd(ji) & !mask) | (s.sh.rd(jo) & mask));
                        s.sh.wr(ji + 0x0C, s.sh.rd(jo + 0x0C));
                    }
                }
                ferros_sys::irq_ack(s.irq);
            }
            let mut call = false;
            for (k, w) in wakes.iter_mut().enumerate() {
                call |= reap(st, k, now, w);
            }
            call
        });
        for w in wakes.into_iter().flatten() {
            // SAFETY: a `DONE` word of a queue still held (its block held while the service holds its epoch: it is let go only under the lock, after its last wake here was decided), in the blocks' window.
            ferros_sys::wake(unsafe { &*(w as *const AtomicU64) }, u64::MAX);
        }
        if call {
            CALL_BELL.fetch_add(1, Ordering::Release);
            ferros_sys::wake(&CALL_BELL, 1);
        }
    }
}

/// The GPU's clock (the `gpu-clock` switch, grant 9) turned to `WANT` on the kernel's core, where every switch runs: this thread lives there (one move at its start, as ferros_sys `power` makes), so each turn is one syscall.
/// The coordinator's rule (2026-11-20, after the 8a's measure: a turn up and one down a frame cost about 7 % of the kernel's core):
/// - up at once when a job is put in flight with the clock down (`WANT`);
/// - down only at a display frame (the frame mailbox, ferros_mailbox `FRAME`) that finds nothing in flight and nothing put in flight since the frame before (`ACTIVITY`), two such looks in a row (a whole frame quiet), never at a job's end;
/// - while up, the firmware's shader-core power-off delay (`GLB_PWROFF_TIMER`, panthor_fw.h `poweroff_timer`) just over one display frame (the shortest frame spacing seen since the clock went up, and a quarter more), so a client working once a frame finds the cores on; back to the default 800 us when the clock goes down.
/// While the display starts no frame (the Pro's panel holds a still picture) the clock stays up until the next frame or the dark profile (the kernel's `gpu_clock` drops it there): no timer brings it down.
/// Without the frame mailbox (a kernel from before it) the clock goes down when the queues empty, as before.
extern "C" fn clock(token: u64) -> ! {
    ferros_sys::pin(ferros_sys::CORES_BIG);
    ferros_sys::sleep_until(ferros_sys::now() + ferros_sys::freq() / 1000);
    let turn = |on: bool| ferros_sys::svc(ferros_sys::nr::POWER, token, on as u64, 0, 0, 0);
    // The service ready with nothing queued: the floor, whatever the kernel's rule from before the switch left (the top while this process lives).
    turn(false);
    let s = svc();
    let mut tok = [0u8; 32];
    let frames = ferros_sys::mailbox::Reader::open(ferros_sys::mailbox::FRAME, 0, &mut tok);
    let Some(frames) = frames else {
        say!(s.grants, "gpu: no frame mailbox: the clock goes down when the queues empty\n");
        let mut applied = 0;
        loop {
            let w = WANT.load(Ordering::Acquire);
            if w == applied {
                ferros_sys::wait(&WANT, applied, 0);
                continue;
            }
            turn(w != 0);
            applied = w;
        }
    };
    let mut out = [0u64; ferros_sys::mailbox::frame::WORDS];
    loop {
        // Down: asleep until a job is put in flight.
        while WANT.load(Ordering::Acquire) == 0 && !CLOCK_HOLD.load(Ordering::Relaxed) {
            ferros_sys::wait(&WANT, 0, 0);
        }
        turn(true);
        let mut seen = frames.seq();
        let mut last_act = ACTIVITY.load(Ordering::Relaxed);
        // Quiet looks in a row: down at the second. A job put in flight right after a frame's publish races the look at that frame, so one look may find nothing new while the next finds two; two quiet looks in a row hold a whole frame with nothing put in flight (measured on the 8a: one quiet look turned the clock 60 times in 128 frames at a job a frame).
        let mut quiet = 0u32;
        let (mut last_at, mut shortest, mut delay) = (0u64, u64::MAX, PWROFF_DEFAULT);
        // Up: a look at each display frame.
        loop {
            seen = frames.wait(seen, 0);
            let at = match frames.read(&mut out) {
                ferros_sys::mailbox::Got::Fresh { at, seq, .. } => {
                    seen = seq;
                    at
                }
                _ => continue,
            };
            let act = ACTIVITY.load(Ordering::Relaxed);
            let busy = act != last_act || WANT.load(Ordering::Acquire) != 0 || CLOCK_HOLD.load(Ordering::Relaxed);
            last_act = act;
            quiet = if busy { 0 } else { quiet + 1 };
            if quiet == 2 {
                break;
            }
            if last_at != 0 {
                shortest = shortest.min(at.wrapping_sub(last_at));
            }
            last_at = at;
            // Just over one display frame, from the second frame of the run on (the first has no spacing yet).
            let want = if shortest == u64::MAX { PWROFF_DEFAULT } else { shortest + shortest / 4 };
            if want != delay {
                with(|_| pwroff_set(s, want));
                delay = want;
            }
        }
        turn(false);
        if delay != PWROFF_DEFAULT {
            with(|_| pwroff_set(s, PWROFF_DEFAULT));
        }
        CLOCK_FRAMES_DOWN.fetch_add(1, Ordering::Relaxed);
    }
}

/// The firmware's shader-core power-off delay at global init (main.rs: G#4CCC ticks of the 24.576 MHz system counter, 800 us).
const PWROFF_DEFAULT: u64 = 0x4CCC;
/// Times the clock went down at a frame (`clock`).
static CLOCK_FRAMES_DOWN: AtomicU64 = AtomicU64::new(0);

/// The firmware's shader-core power-off delay set to `ticks` of the system counter (GLB_PWROFF_TIMER at the global input's +G#14, its source bit 31 clear: the system timestamp; then GLB_REQ's CFG_POWEROFF_TIMER, bit 3, toggled against GLB_ACK and doorbell 0, as panthor_fw.c sets it at init); false when the firmware did not acknowledge it in 16 ms. Under the lock (the shared interface).
fn pwroff_set(s: &Svc, ticks: u64) -> bool {
    let (gin, gout) = (s.sh.rd(0x0400_0008), s.sh.rd(0x0400_000C));
    // WHY the mask: the field is 31 bits (GLB_TIMER_VAL); a frame spacing past it (over a minute) is no display frame, and the top bit would pick the GPU's own counter as the source.
    s.sh.wr(gin + 0x14, (ticks & 0x7FFF_FFFF) as u32);
    let (req, ack) = (s.sh.rd(gin), s.sh.rd(gout));
    s.sh.wr(gin, (req & !8) | ((ack ^ 8) & 8));
    s.g.doorbell(0);
    s.g.wait(16, |_| (s.sh.rd(gin) ^ s.sh.rd(gout)) & 8 == 0)
}

/// Slot `k`'s thread: while its slot has a queue, waits on the queue's `SUBMIT` (the client's doorbell, SYS_WAKE on its own block's word) and writes each new job into the client's stream; a `GONE` there is the client's end (the kernel's mark) or the queue's close (the service's).
extern "C" fn slot_thread(k: u64) -> ! {
    let k = k as usize;
    let s = svc();
    loop {
        let mut wake_done = None;
        let waiting = with(|st| {
            let Some(qu) = st.slots[k].queue else {
                return (&SLOT_BELL[k] as *const AtomicU64, SLOT_BELL[k].load(Ordering::Acquire));
            };
            let r = qu.ring();
            let raw = r.submit_raw();
            if raw & q::GONE != 0 {
                let epoch = st.slots[k].client.map_or(0, |c| c.epoch);
                if !alive(epoch) {
                    wake_done = queue_end(st, k, q::E_CLOSED, true).map(|a| a + q::DONE * 8);
                    say!(s.grants, "gpu: slot {k}'s client (epoch A#{epoch}) ended with its queue open: its group ended, its GPU work let go\n");
                }
                return (&SLOT_BELL[k] as *const AtomicU64, SLOT_BELL[k].load(Ordering::Acquire));
            }
            let now = ferros_sys::now();
            while st.slots[k].queue.unwrap().taken < r.submitted() {
                let n = st.slots[k].queue.unwrap().taken;
                // WHY: the client wrote `SUBMIT`; one past its depth means it wrote over a record whose job had not ended, so nothing in the ring can be trusted: the queue ends.
                if n.wrapping_sub(r.done()) >= 1 << qu.depth_log2 || st.slots[k].len >= FLIGHT - 1 {
                    wake_done = queue_end(st, k, q::E_OVERRUN, false).map(|a| a + q::DONE * 8);
                    say!(s.grants, "gpu: slot {k}'s client submitted past its queue's depth: the queue ended\n");
                    return (&SLOT_BELL[k] as *const AtomicU64, SLOT_BELL[k].load(Ordering::Acquire));
                }
                let (kern, nu, groups, table) = r.request(n);
                // A job's resource table (owner, 2026-12-10, GPU.md "The sampler", design A): the descriptors a texture instruction reads lie in the client's own block.
                // WHY the two refusals: the table's address is the client's word, and it reaches the command stream only when the table lies whole in the client's own block; and a kist's job names none at all, the sampler being the system's own clients' until a kist's use of it is judged with the Pro's measurements (the texture unit parses a descriptor the client can rewrite after any check, and what the hardware does with a hostile one is not known).
                let tabled = table.is_none_or(|t| !as_kist(&st.slots[k]) && q::table_within(t, ARENA_VA, st.slots[k].block.1));
                if !tabled && !st.slots[k].table_said {
                    st.slots[k].table_said = true;
                    say!(s.grants, "gpu: slot {k}'s job A#{n} refused: it names a resource table (G#{:X}) {}; its later ones are refused without a line\n", table.unwrap_or(0), if as_kist(&st.slots[k]) { "and its client runs as a kist, which has no sampler" } else { "that does not lie whole in its block" });
                }
                // WHY the record's own look: the handle is the client's word; under the count it names a record the service made, which may be a freed one.
                let kr = q::check(kern, nu, groups, st.slots[k].kernels as u64).then(|| rec(st.slots[k].root, kern as u32)).flatten().filter(|&a| rd32(a + R_STATE) == LIVE);
                let ok = kr.is_some() && tabled && ensure_running(s, &mut st.slots[k], k) && settle(s, &mut st.slots[k], k);
                let seq = st.slots[k].seq;
                if let Some(a) = kr.filter(|_| ok) {
                    let rec = qu.gpu + r.record_offset(n) as u64;
                    let (wg, wls) = (rd32(a + R_WG), rd32(a + R_WLS) != 0);
                    let kva = rec_va(kern as u32);
                    let d = q::Dispatch { spd: kva + R_SPD as u64, tsd: kva + R_TSD as u64, srt: table.unwrap_or(0), fau: rec + (q::UNIFORMS * 8) as u64, uniforms: nu as u32, groups, max_threads: s.max_threads, stamps: s.stamps.then_some(rec + q::RESULT_BYTES as u64), sync: OUT_VA + SEQ_AT as u64, value: seq, wg_log2: wg, merge: !wls && wg == 4 };
                    let mut words = [0u64; q::JOB_WORDS_MOST];
                    let len = q::job_words(&d, &mut words);
                    append(s, &mut st.slots[k], k, &words[..len]);
                    st.slots[k].seq = seq.wrapping_add(1);
                }
                fly(st, k, Flight { seq, job: n, refused: !ok, submitted: now });
                st.slots[k].queue.as_mut().unwrap().taken = n + 1;
                st.jobs += 1;
                st.slots[k].used = st.jobs;
            }
            (r.submit_word() as *const AtomicU64, st.slots[k].queue.unwrap().taken)
        });
        if let Some(w) = wake_done {
            // SAFETY: as in `events`: decided under the lock before the hold was let go; a word of the blocks' window, mapped while any block is held there (a let-go block maps the blank frame, cachemap `gpub_map`).
            ferros_sys::wake(unsafe { &*(w as *const AtomicU64) }, u64::MAX);
        }
        // A refused job at the head ends at once: the events thread lands it at its next look, so ring it here when nothing else will.
        with(|st| {
            if st.slots[k].len > 0 && st.slots[k].flight[st.slots[k].head].refused {
                let mut w = None;
                reap(st, k, ferros_sys::now(), &mut w);
                wake_done = w;
            }
        });
        if let Some(w) = wake_done.take() {
            // SAFETY: as above.
            ferros_sys::wake(unsafe { &*(w as *const AtomicU64) }, u64::MAX);
        }
        // Asleep until the next job, the client's end or the close (`GONE`), or the oldest job's guard (`guard_at`: none while nothing is in flight).
        let deadline = with(|st| guard_at(s, &st.slots[k]));
        // SAFETY: the word is `SLOT_BELL[k]` or the queue's `SUBMIT`, in a block held while the queue is open; a queue closed or ended after this look is marked `GONE` there first, so the wait returns at once.
        ferros_sys::wait(unsafe { &*waiting.0 }, waiting.1, deadline);
        if let Some(w) = guard_check(k) {
            // SAFETY: as in `events`.
            ferros_sys::wake(unsafe { &*(w as *const AtomicU64) }, u64::MAX);
        }
    }
}

/// Slot `k` bound to the client of `stamp`: its address space from the stamp alone (its block's frames in 2 MiB entries from `ARENA_VA`, each surface frame by frame at its place, and the slot's own pages), made and taken as `remake` says (None: the room had no page for its tables). Under the lock.
fn bind(s: &Svc, sl: &mut Slot, k: usize, stamp: &Stamp, bbase: u64, bsize: u64) -> Option<bool> {
    // The stamp's regions and their frames kept with the slot, so its tables can be made again without the client (a camera view taken back, `camera_watch`).
    sl.nregions = stamp.n;
    sl.regions[..stamp.n].copy_from_slice(stamp.regions());
    sl.nframes = 0;
    for i in 0..stamp.n {
        for pa in stamp.frames_of(i) {
            sl.frames[sl.nframes] = pa;
            sl.nframes += 1;
        }
    }
    sl.client = Some(stamp.key());
    sl.block = (bbase, bsize);
    sl.kist = stamp.kist;
    // The display's view (GPU-COMPOSE.md 2.1): its phases and the windows it composes, kept to make its tables (`tables`).
    sl.display = stamp.view.is_some();
    let v = stamp.view;
    sl.phases = v.map_or((0, 0), |v| v.phases);
    sl.ro = v.map_or(0, |v| v.ro);
    let mut at = 0;
    for k in 0..ferros_sys::SURFACE_SLOTS {
        if let Some(v) = v.filter(|v| v.ro >> k & 1 == 1) {
            for pa in v.frames_of(k) {
                sl.ro_frames[at] = pa;
                at += 1;
            }
        }
    }
    // The squares (bits 6 and 7): the display's and the client's own, heads and frames as the stamp lists them (`Stamp::read` refused a section cut short).
    let keep = |v: ferros_sys::squares::View| -> Squares { v.iter().map(|(h, f)| (h, f.collect())).collect() };
    sl.squares = v.map_or(alloc::vec::Vec::new(), |v| keep(v.squares));
    sl.own = keep(stamp.own);
    remake(s, sl, k, true, false)
}

/// The tables of a root's entry 0 and of the squares' entries (a client's own memory) and the root back to the room; the service's own region, which the root's other entries name, is not touched. Under the lock.
fn client_free(s: &Svc, root: usize) {
    let (room, mut src) = room(s);
    // Entry 0, and the squares' entries: the client's own memory, made with this root.
    for i in core::iter::once(0).chain(SQUARE_ENTRIES) {
        let e = rd64(root + 8 * i);
        if e & 3 == 3 {
            q::room::free_tree(room, &mut src, (e & 0x0000_FFFF_FFFF_F000) as usize, 1, false);
        }
    }
    room.free(&mut src, root);
}

/// A slot's address space made again from what its bind kept (`tables`), under a new root, which names the slot's own region as the old one did (level 0's entries from 1 up, copied), then taken by the GPU when its group runs or `always` (`space_install`: the old walks and lines dropped first), else at its next start.
/// The old root and the tables of its entry 0 go back to the room once the GPU walks them no more: at once for a group not running, after the install for one that is. When the GPU did not take the new tables the old ones are left where they are, out of the room for good: it may still walk them.
/// None, and said: the room had no page for the tables (the device has no frame to give); the old tables stay in force and the slot is marked `stale`. Else whether the GPU took them. Under the lock.
fn remake(s: &Svc, sl: &mut Slot, k: usize, camera: bool, always: bool) -> Option<bool> {
    let had_camera = sl.camera;
    let root = {
        let (room, mut src) = room(s);
        room.alloc(&mut src)
    };
    let made = root.is_some_and(|root| {
        let ok = tables(s, sl, root, camera);
        if !ok {
            client_free(s, root);
        }
        ok
    });
    if !made {
        sl.camera = had_camera;
        sl.stale = true;
        let (room, _) = room(s);
        say!(s.grants, "gpu: no room for slot {k}'s tables (epoch A#{}): the service holds A#{} frames, A#{} pages of them in use, and the kernel gave no more; its old tables stay\n", sl.client.map_or(0, |c| c.epoch), room.frames(), room.pages());
        return None;
    }
    let root = root.unwrap();
    let old = sl.root;
    if old != 0 {
        // The service's own region. Not the squares' entries: `tables` made those under the new root.
        for i in (1..512).filter(|i| !SQUARE_ENTRIES.contains(i)) {
            wr64(root + 8 * i, rd64(old + 8 * i));
        }
    }
    sl.root = root;
    sl.stale = false;
    let installed = if sl.running || always { space_install(&s.g, k + 1, root) } else { true };
    if installed && (sl.running || always) {
        sl.dirty = false;
    }
    if old != 0 {
        if installed {
            client_free(s, old);
        } else {
            say!(s.grants, "gpu: slot {k}'s address space did not take its new tables: the old ones are left as they are, never used again\n");
        }
    }
    Some(installed)
}

/// A slot's client's own memory mapped under `root` (a fresh page of the room) from what its bind kept, every table a page of the room: the slot's fixed pages (its stream and descriptor page read-only, its sequence page), its block's frames read-write at `ARENA_VA`, each surface frame by frame at its place from `SURFACES_VA`, and (`camera`) its camera view read-only at `CAMERA_VA`, cacheable on the GPU, every job ending with the GPU's caches invalidated (`q::END_FLUSH`: the front end writes the ring with no snooping, and a line the GPU's L2 kept from a lap before would be the last lap's), non-cacheable when the client asked (op 5's byte 0).
/// A new tree each time, so tables the GPU may be walking are never written: a running group's space moves to the new ones at once (`remake`; 2026-11-20: a block grown or a camera view given while a queue runs). As many table pages as the stamp's memory needs, each asked of the room (until 2026-12-09 two fixed pools of 160 pages a slot).
/// False when the room ran out: the caller lets the half-made tree go. Under the lock.
fn tables(s: &Svc, sl: &mut Slot, root: usize, camera: bool) -> bool {
    let (room, mut src) = room(s);
    // One entry kind or the other: `pages` pages from `va`, or (`pages` 0) one 2 MiB block there.
    let mut put = |va: u64, pa: usize, pages: usize, leaf: u64| if pages == 0 { q::room::map_block(room, &mut src, root, va, pa, leaf, TABLE) } else { q::room::map(room, &mut src, root, va, pa, pages, leaf, TABLE) };
    let mut ok = put(RING_VA, sl.ring, RING_PAGES, PAGE_RO | NC | NX) && put(DESC_VA, sl.desc, 1, PAGE_RO | NC | NX) && put(OUT_VA, sl.flag, 1, PAGE_RW | NC | NX);
    let (bbase, bsize) = sl.block;
    if !is_block(bbase, bsize) {
        // A kernel from before 2026-11-13: a block of the fixed arena, at its physical address.
        ok = ok && put(ARENA_VA, bbase as usize, bsize as usize / PAGE, PAGE_RW | COHERENT | NX);
    }
    let mut at = 0;
    sl.camera = false;
    for i in 0..sl.nregions {
        let (b, sz) = sl.regions[i];
        if !ferros_sys::gpu::in_window(b, sz) {
            continue;
        }
        let n = (sz / ferros_sys::gpu::FRAME) as usize;
        for j in 0..n.min(sl.nframes - at) {
            let pa = sl.frames[at + j] as usize;
            let off = j as u64 * ferros_sys::gpu::FRAME;
            if is_block(b, sz) {
                // The block's frames in 2 MiB blocks from `ARENA_VA` (2026-11-13: frames of the pool, wherever it had them), in the stamp's order, which is the CPU's from the block's base.
                if (b, sz) == (bbase, bsize) {
                    ok = ok && put(ARENA_VA + off, pa, 0, BLOCK_RW | if sl.cached.frame(j) { CACHED } else { COHERENT } | NX);
                }
            } else if is_camera(b, sz) {
                if camera {
                    ok = ok && put(CAMERA_VA + off, pa, 0, BLOCK_RO | if sl.camera_cached { 0 } else { NC } | NX);
                    sl.camera = true;
                }
            } else if s.surfaces_ok {
                // Its surface slot: the region lies in the surfaces' window (`in_window`, neither a block nor the camera), so under `SURFACE_SLOTS`.
                let k = ((b - ferros_sys::SURFACES_WINDOW) / ferros_sys::SURFACE_BYTES as u64) as usize;
                ok = ok && put(SURFACES_VA + (b - SURFACES_PA) + off, pa, ferros_sys::gpu::FRAME as usize / PAGE, PAGE_RW | if sl.cached.surface(k) { CACHED } else { COHERENT } | NX);
            }
        }
        at += n;
    }
    // The display's view (GPU-COMPOSE.md 1.2, 2.0): the phases read-write and never executable at `PHASES_VA`, coherent as its block, or GPU-cached when the display said so (op 8; GPU.md "GPU-cached buffers": the CPU maps them non-cacheable, so no CPU cache ever holds a line of them), each job's end flush cleaning them to DRAM before its `DONE`, where the panel's engine reads them, in 2 MiB blocks (fixed memory, side by side, 2 MiB aligned); each window it composes read-only and never executable at its place from `SURFACES_VA`, as its owner's space has it, in 2 MiB blocks.
    // Nothing else of any window, and nothing for any other client (`display` comes from the kernel's stamp alone).
    if sl.display {
        let (pb, pn) = sl.phases;
        for j in 0..(pn / ferros_sys::gpu::FRAME) as usize {
            let off = j as u64 * ferros_sys::gpu::FRAME;
            ok = ok && put(ferros_sys::gpu::PHASES_VA + off, (pb + off) as usize, 0, BLOCK_RW | if sl.cached.phases { CACHED } else { COHERENT } | NX);
        }
        let mut at = 0;
        for k in 0..ferros_sys::SURFACE_SLOTS {
            if sl.ro >> k & 1 == 0 {
                continue;
            }
            let base = SURFACES_VA + (ferros_sys::SURFACES_WINDOW + (k * ferros_sys::SURFACE_BYTES) as u64 - SURFACES_PA);
            for j in 0..ferros_sys::gpu::SURFACE_FRAMES {
                // Coherent whatever its owner declared (GPU.md "GPU-cached buffers"): the display also composes windows on NEON thru its CPU caches, so a line of a window can sit there, and only a snooping read sees what the CPU holds.
                ok = ok && put(base + j as u64 * ferros_sys::gpu::FRAME, sl.ro_frames[at] as usize, 0, BLOCK_RO | COHERENT | NX);
                at += 1;
            }
        }
        // Each square it composes, read-only and never executable at its place from `squares::GPU_BASE`, frame by frame in 2 MiB blocks; coherent, as a window is: the puck writes it thru the CPU's caches.
        for (h, frames) in &sl.squares {
            for (b, &pa) in frames.iter().enumerate() {
                ok = ok && put(h.gpu_va() + b as u64 * ferros_sys::gpu::FRAME, pa as usize, 0, BLOCK_RO | COHERENT | NX);
            }
        }
    }
    // The client's own squares (2026-12-29, an orb its job draws and the display samples where it lies): read-write and never executable, at the addresses the display's view reads them at; coherent, as the display's view of them is.
    for (h, frames) in &sl.own {
        for (b, &pa) in frames.iter().enumerate() {
            ok = ok && put(h.gpu_va() + b as u64 * ferros_sys::gpu::FRAME, pa as usize, 0, BLOCK_RW | COHERENT | NX);
        }
    }
    ok
}

/// The slot of the client of `stamp`: its own if bound (its tables made again in place when its memory changed: a block grown, a surface or a camera view given or taken), else a free one, else the one used longest ago that holds no queue and no job (its group ended, its space given the new client's tables). None when every slot is held so. Under the lock.
fn slot_for(st: &mut State, stamp: &Stamp, bbase: u64, bsize: u64) -> Option<usize> {
    let s = svc();
    if let Some(k) = st.slots.iter().position(|sl| sl.client.is_some_and(|c| c.epoch == stamp.epoch)) {
        // A camera view in the stamp that its tables lack: taken back and given again since its bind (`camera_watch` made them without it), the same frames, so the same key.
        let camera_back = !st.slots[k].camera && stamp.regions().iter().any(|&(b, sz)| is_camera(b, sz));
        let mut installed = true;
        if st.slots[k].client != Some(stamp.key()) || camera_back || st.slots[k].stale {
            // None: the room had no page for its tables (said there); the request is refused, and its tables are made at its next.
            installed = bind(s, &mut st.slots[k], k, stamp, bbase, bsize)?;
        }
        if installed {
            view_settled(s, stamp, &st.slots[k]);
        }
        return Some(k);
    }
    // The display's slot is its alone, and the display takes no other (GPU-COMPOSE.md 2.4); a display whose slot still holds the last display's queue (not yet let go) is refused until it is, as a client finding every slot busy is.
    let display = stamp.view.is_some();
    let k = (0..SLOTS).filter(|&k| (k == DISPLAY_SLOT) == display && st.slots[k].queue.is_none() && st.slots[k].len == 0).min_by_key(|&k| (st.slots[k].client.is_some(), st.slots[k].used))?;
    if st.slots[k].running && !group_end(&s.g, &s.sh, k) {
        stuck(s.grants, k);
    }
    st.slots[k].running = false;
    // The last client's kernels and call code back to the room (already gone when it ended with a queue, `queue_end`).
    own_free(s, &mut st.slots[k]);
    st.slots[k].demoted = false;
    st.slots[k].table_said = false;
    st.slots[k].turn = 0;
    // A new client's memory as every client's starts: coherent (op 8) and its camera cached (op 5), whatever the slot's last client said.
    st.slots[k].cached = Cached::COHERENT;
    st.slots[k].camera_cached = true;
    if bind(s, &mut st.slots[k], k, stamp, bbase, bsize).is_none() {
        // No room for its tables (said in `remake`): the slot is no one's, its last tables as they were.
        st.slots[k].client = None;
        return None;
    }
    // The thread storage descriptor every job of the slot names: no local storage (G#8000_0000 packed as log2), as since 2026-11-04.
    for j in 0..8 {
        wr32(st.slots[k].desc + 0x40 + 4 * j, if j == 1 { 0x1F } else { 0 });
    }
    // Its group not running, its new tables are installed at its start (`ensure_running`): nothing runs on the old ones.
    view_settled(s, stamp, &st.slots[k]);
    Some(k)
}

/// The display's view settled with the kernel (GPU-COMPOSE.md 2.2, SYS_DMA x1 = 10 on `arena`): the tables of the display's slot now in force (installed with the GPU's walks and L2 dropped, `space_install`, or waiting for its group's start) came from this stamp and map the windows in `ro`, so every window outside them that no later stamp named may go back to the pool. Nothing for any other client. Under the lock.
fn view_settled(s: &Svc, stamp: &Stamp, sl: &Slot) {
    if let Some(v) = stamp.view {
        ferros_sys::svc(ferros_sys::nr::DMA, cap(s.grants, S_ARENA), 10, v.seq, sl.ro as u64, 0);
    }
}

/// The camera's bell (the kernel's `BELL_GPU_CAMERA`): a camera view whose holder's GPU calls carried it was taken back (its CLOSE, its holder's end, a view given anew). That client's jobs are stopped (its group ended; its queue ends `E_CAMERA`), the view unmapped from its space with the GPU's TLB and walk caches flushed (`space_install`), and the kernel told (SYS_DMA x1 = 9), which only then shuts the frames out of the fence and lets them serve anyone else.
/// Also at the service's start: a stale epoch left by a service before this one, whose GPU this one has reset.
extern "C" fn camera_watch(_: u64) -> ! {
    let s = svc();
    let arena = cap(s.grants, S_ARENA);
    let registered = ferros_sys::bell(BELL_GPU_CAMERA, &CAMERA_BELL);
    loop {
        let seen = CAMERA_BELL.load(Ordering::Acquire);
        let stale = ferros_sys::svc(ferros_sys::nr::DMA, arena, 9, 0, 0, 0);
        if stale != 0 && stale != ferros_sys::ERR {
            let mut wakes = [None; SLOTS];
            with(|st| {
                for k in 0..SLOTS {
                    // Its client the stale one, or gone (a slot let go keeps its last tables until it is bound again).
                    if !(st.slots[k].camera && st.slots[k].client.is_none_or(|c| c.epoch == stale)) {
                        continue;
                    }
                    // A job still running is stopped before the unmap (the owner's condition): its queue ends, every job of it lost.
                    if st.slots[k].len > 0 {
                        wakes[k] = queue_end(st, k, q::E_CAMERA, false).map(|a| a + q::DONE * 8);
                        say!(s.grants, "gpu: slot {k}: the camera view went with a job in flight: its group ended, its queue ended\n");
                    }
                    // New tables without the view, taken by the GPU whether its group runs or not. With no page of the room for them (said in `remake`) the view is cut out of the tables it has, in place: a table entry emptied needs no page.
                    if remake(s, &mut st.slots[k], k, false, true).is_none() {
                        let sl = &mut st.slots[k];
                        camera_cut(sl);
                        if !space_install(&s.g, k + 1, sl.root) {
                            say!(s.grants, "gpu: slot {k}'s address space did not take its tables without the camera\n");
                        }
                    }
                }
            });
            for w in wakes.into_iter().flatten() {
                // SAFETY: as in `events`.
                ferros_sys::wake(unsafe { &*(w as *const AtomicU64) }, u64::MAX);
            }
            ferros_sys::svc(ferros_sys::nr::DMA, arena, 9, stale, 0, 0);
            continue;
        }
        if !registered {
            // A kernel without the bell has no camera on the GPU to settle: nothing more to watch.
            ferros_sys::thread_exit(0);
        }
        ferros_sys::wait(&CAMERA_BELL, seen, 0);
    }
}

/// A slot's camera view unmapped in the tables it has (`camera_watch`, when the room has no page for new ones): every level-2 entry of the view's addresses emptied, as many as the regions its bind kept say the view holds. The caller has stopped its jobs and has the GPU take the space again. Under the lock.
fn camera_cut(sl: &mut Slot) {
    for i in 0..sl.nregions {
        let (b, sz) = sl.regions[i];
        if !is_camera(b, sz) {
            continue;
        }
        for j in 0..sz / ferros_sys::gpu::FRAME {
            let va = CAMERA_VA + j * ferros_sys::gpu::FRAME;
            let mut t = sl.root;
            let mut found = true;
            for level in 0..2 {
                let e = rd64(t + 8 * ((va >> (39 - 9 * level)) & 511) as usize);
                if e & 3 != 3 {
                    found = false;
                    break;
                }
                t = (e & 0x0000_FFFF_FFFF_F000) as usize;
            }
            if found {
                wr64(t + 8 * ((va >> 21) & 511) as usize, 0);
            }
        }
    }
    sl.camera = false;
}

/// The resident service: the threads started, then the calls taken one at a time.
/// A call's job is waited for before the next request is taken (the kernel's `gpu_drained`: what an ended caller's job could reach stays drained until then); a queue's jobs run with no call, under the epoch's hold instead (`hold`).
pub fn serve(g: &Gpu, sh: &Shared, m: &mut Mem, slot_mem: [SlotMem; SLOTS], cores: u64, grants: u64) -> ! {
    let arena = ferros_sys::dma(cap(grants, S_ARENA)) as usize;
    let arena_bytes = ferros_sys::dma_size(cap(grants, S_ARENA), ARENA_MOST as u64).map_or(ARENA_BEFORE, |n| n as usize);
    let arena_ok = arena != 0 && arena != usize::MAX;
    // A client's surfaces are mapped for it only when the kernel fences them in for the GPU (granted here, the whole region, s2mpu::fence_gpu).
    let surfaces = ferros_sys::dma(cap(grants, S_SURFACES));
    let surfaces_ok = surfaces == ferros_sys::SURFACES_WINDOW && ferros_sys::dma_size(cap(grants, S_SURFACES), SURFACES_BYTES as u64) == Some(SURFACES_BYTES as u64);
    // SAFETY: no other thread runs yet; the slots are filled in place.
    let slots = unsafe { &mut (*(&raw mut ST)).slots };
    for (k, sl) in slots.iter_mut().enumerate() {
        sl.mem = slot_mem[k];
        sl.ring = m.alloc(RING_PAGES);
        sl.desc = m.alloc(1);
        sl.flag = m.alloc(1);
        // Its tables, its clients' code and their kernels' records are pages of the room, asked of the kernel as they are needed (GPU.md "The kernels' room", 2026-12-09); until then 64 pages of code and two pools of 160 table pages a slot were taken here, of gpu-mem.
    }
    let mmu = cap(grants, S_MMU);
    // The grants page's count (G#200, ferros_sys::cap) says whether slot 8 was given: the kernel that gives it is the one that stamps every call on `gpu` (2026-11-12). A kernel from before stamps nothing, so a request's first bytes would be the client's own, naming any memory: the service then serves nothing, each request answered 1 at once (its clients draw on the CPU, as with no GPU service), until the kernel is the stamping one.
    let count = unsafe { core::ptr::read_volatile((ferros_sys::arc_base() + grants + 0x200) as *const u32) } as u64;
    if count <= S_MMU {
        say!(grants, "gpu: this kernel does not stamp calls on `gpu` (no slot 8): serving nothing\n");
        let mut msg = [0u8; 64];
        let mut token = [0u8; 32];
        loop {
            if ferros_sys::recv(cap(grants, S_GPU), &mut msg, &mut token, false) != ferros_sys::NOTHING {
                ferros_sys::reply(&token, &[1, 0, 0, 0, 0]);
            }
        }
    }
    g.wr(MMU_IRQ_CLEAR, 0xFFFF_FFFF);
    g.wr(MMU_IRQ_MASK, 0xFFFF);
    MMU_REGS.store(g.regs, Ordering::Release);
    ferros_sys::thread_spawn(mmu_watch, unsafe { &mut *(&raw mut MMU_STACK) }, mmu);
    // The stamps: stream 0's registers (CS_FEATURES bits 7:0 plus one, panthor CS_FEATURES_WORK_REGS) hold the pair the stamps use, and the GPU's timestamp runs (GPU_TIMESTAMP, G#98, panthor_gpu_regs.h); its lead on the CPU's counter read once, between two reads of the counter.
    let regs = (sh.rd(0x0400_1000 + 0x40) & 0xFF) + 1;
    // The high word read on each side of the low (panthor `gpu_read64_counter`): a carry between the two halves would put the low word's wrap in the high one.
    let read_ts = || loop {
        let hi = g.rd(GPU_TIMESTAMP + 4);
        let lo = g.rd(GPU_TIMESTAMP);
        if g.rd(GPU_TIMESTAMP + 4) == hi {
            return (hi as u64) << 32 | lo as u64;
        }
    };
    let t0 = ferros_sys::now();
    let ts = read_ts();
    let t1 = ferros_sys::now();
    let stamps = regs >= q::REGS_USED && ts != 0;
    let stamp_offset = ts.wrapping_sub(t0 + (t1 - t0) / 2);
    say!(grants, "gpu: the stream's registers A#{regs}; the GPU's timestamp G#{ts:X}, A#{} ticks ahead of the CPU's counter (read in A#{} ticks); job stamps {}\n", stamp_offset as i64, t1 - t0, if stamps { "on" } else { "off" });
    // WHY the count: the `gpu-clock` switch is grant 9 from a kernel of 2026-11-20 on; before it the kernel keeps the GPU at its top while this process lives, and nothing here turns it.
    let clock_ok = count > S_CLOCK;
    unsafe {
        *(&raw mut SVC) = Some(Svc { g: Gpu { regs: g.regs, grants: g.grants, f: g.f }, sh: Shared { pa: sh.pa }, cores, max_threads: g.rd(THREAD_MAX_THREADS), grants, irq: cap(grants, S_IRQ), surfaces_ok, stamps, stamp_offset });
    }
    let s = svc();
    ferros_sys::thread_spawn(events, unsafe { &mut *(&raw mut EVENTS_STACK) }, 0);
    for k in 0..SLOTS {
        ferros_sys::thread_spawn(slot_thread, unsafe { &mut (*(&raw mut SLOT_STACKS))[k] }, k as u64);
    }
    if clock_ok {
        ferros_sys::thread_spawn(clock, unsafe { &mut *(&raw mut CLOCK_STACK) }, cap(grants, S_CLOCK));
    }
    ferros_sys::thread_spawn(camera_watch, unsafe { &mut *(&raw mut CAMERA_STACK) }, 0);
    say!(grants, "gpu: a client's tables, code and kernels are pages of frames asked of the kernel as they are needed (gpu-mem holds A#{} KiB: the firmware, the MCU's tables, each slot's stream)\n", m.used() >> 10);
    say!(grants, "gpu: serving `gpu`, a group and an address space a client ({} at once), calls and queues: the arena {} ({} MiB), the surfaces {}, the clock {}\n", SLOTS, if arena_ok { "granted" } else { "not granted" }, arena_bytes >> 20, if surfaces_ok { "fenced in" } else { "not granted" }, if clock_ok { "by the queues (gpu-clock)" } else { "the kernel's (no gpu-clock grant)" });
    // The request's buffer: 8 KiB to begin with, grown to a message's length when one is longer (`recv_long` leaves it first in the queue), since a stamp lists every frame of every square its caller views.
    let mut msg = alloc::vec![0u8; 1 << 13];
    let mut token = [0u8; 32];
    loop {
        let n = ferros_sys::recv_long(cap(grants, S_GPU), &mut msg, &mut token, false);
        if let Some(len) = ferros_sys::too_long(n) {
            msg.resize(len, 0);
            continue;
        }
        if n == ferros_sys::NOTHING || n == 0 {
            continue;
        }
        let whole = &msg[..(n as usize).min(msg.len())];
        let mut reply = [1u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let mut reply_len = 5;
        // The kernel's stamp: who calls and what memory it holds. None only from a kernel before the stamp, whose callers' memory the service cannot know: refused.
        let Some((stamp, m)) = Stamp::read(whole) else {
            ferros_sys::reply(&token, &reply[..reply_len]);
            continue;
        };
        // A kist on a production build runs GPU code only when the ferros key vouched for it (the kernel's word, stamp bit 4): unchecked code, as its native code is (the owner, 2026-12-08: "warrants should most def include GPU. We'll work out how to check and mask later.").
        // A masked or unwarranted kist is refused until GPU code has a checker.
        if stamp.kist && stamp.production && !stamp.warranted {
            reply[0] = UNCHECKED;
            ferros_sys::reply(&token, &reply[..reply_len]);
            continue;
        }
        // The client's block: the first region inside the arena (a client holds one; a holder of the whole arena, a development spawn's `--dma arena`, gets the whole).
        let block = stamp.regions().iter().copied().find(|&(b, sz)| arena_ok && b as usize >= arena && b as usize + sz as usize <= arena + arena_bytes);
        let Some((bbase, bsize)) = block.filter(|_| !m.is_empty() && (1..=q::request::OP_KERNEL_FREE).contains(&m[0])) else {
            ferros_sys::reply(&token, &reply[..reply_len]);
            continue;
        };
        let u32_at = |i: usize| u32::from_le_bytes([m[i], m[i + 1], m[i + 2], m[i + 3]]);
        match m[0] {
            // A run or a kernel as a client of before 2026-12-09 asks: its word count is a u16 the client cut it to, so what it names may not be its kernel. Refused whole, and said (ferros_gpuq::request).
            q::request::OP_RUN_RETIRED | q::request::OP_KERNEL_RETIRED => {
                say!(grants, "gpu: refused epoch A#{}'s request, op A#{}: the run and the kernel requests of before 2026-12-09 are retired (the word count travels whole now, ops A#{} and A#{}); its build is older than this service\n", stamp.epoch, m[0], q::request::OP_KERNEL, q::request::OP_RUN);
                ferros_sys::reply(&token, &reply[..reply_len]);
                continue;
            }
            // A kernel loaded for the client's queue: its words copied from its block after the calls' code, its descriptor written.
            q::request::OP_KERNEL => {
                let Some((code, group)) = q::request::kernel_read(m) else {
                    say!(grants, "gpu: refused epoch A#{}'s kernel: a request of A#{} bytes, where a kernel's is A#{} or A#{} with a workgroup\n", stamp.epoch, m.len(), q::request::KERNEL_BYTES, q::request::KERNEL_GROUP_BYTES);
                    ferros_sys::reply(&token, &[1]);
                    continue;
                };
                // WHY `within` before the fields are used as sizes: they are the client's, any u64 (ferros_gpuq::request `Code::within` says how the plain sum wraps); inside the block they fit a usize.
                let inside = code.within(bsize);
                let (preload, code_off, words) = (code.preload as u32, code.at as usize, code.words as usize);
                // The workgroup (2026-11-21, valhall::ssa `workgroup`): 2^n invocations along x (4 to 8), the bytes of workgroup storage each workgroup needs, log 2 (0 none), where that storage goes in the client's block, the bytes the client set aside there, log 2. A request with none is a warp with none.
                let room_inside = group.is_none_or(|g| g.room_within(bsize));
                let (wg, wls_log2, wls_at, room_log2) = group.map_or((4, 0, 0, 0), |g| (g.wg_log2 as u32, g.shared_log2 as u32, g.shared_at as usize, g.room_log2 as u32));
                // The storage each workgroup takes: a power of two of at least 128 bytes (Mesa's pan_wls_adjust_size), `instances` of them a core (as many workgroups as a core's threads hold, Mesa's pan_calc_wls_instances; fewer and the GPU holds workgroups back until one is free), for every core id up to the last present (pan_query_core_id_range): as many as the room the client set aside holds.
                let core_range = 64 - s.cores.leading_zeros();
                let size_log2 = wls_log2.max(7);
                let want_log2 = (s.max_threads >> wg.min(8)).max(1).trailing_zeros();
                let inst_log2 = (0..=want_log2).rev().find(|&i| ((core_range as u64) << (size_log2 + i)) <= 1u64 << room_log2.min(40));
                // WHY: every field is the client's; its storage must lie in its own block, page aligned (pan_emit_tls's assert), and a kernel asking for storage must have room for at least one workgroup a core. Outside that its own space faults anyway; refused here, it hears why at once.
                let wls_ok = wls_log2 == 0 || (wls_log2 <= 16 && wls_at % PAGE == 0 && room_log2 <= 30 && room_inside && inst_log2.is_some());
                let fits = inside && (4..=8).contains(&wg) && wls_ok;
                // Why a kernel that fits its block was not taken, for the console: 0 taken, 1 no slot, 2 every handle a u32 names in use, 3 no page of the room, 4 a zero first word, 5 no addresses left for its code.
                let mut why = 0u8;
                let mut held = (0u32, 0usize, 0usize);
                let pages = (8 * (words + CODE_PAD)).div_ceil(PAGE);
                let r = with(|st| {
                    if !fits {
                        return None;
                    }
                    let from = (bbase as usize + code_off) as *const u64;
                    // WHY: as a call's, a kernel whose first word is zero never reached the block (2026-11-11). Read before any page is taken for it.
                    if unsafe { core::ptr::read_volatile(from) } == 0 {
                        why = 4;
                        return None;
                    }
                    let Some(k) = slot_for(st, &stamp, bbase, bsize) else {
                        why = 1;
                        return None;
                    };
                    let sl = &mut st.slots[k];
                    let (room, mut src) = room(s);
                    held = (sl.klive, room.frames(), room.pages());
                    let root = sl.root;
                    // Its record: a freed one first (its handle used again), else the next never used, whose page of records is mapped when it is the page's first.
                    let fresh = sl.kfree == 0;
                    let h = if fresh { sl.kernels } else { sl.kfree - 1 };
                    if fresh {
                        // WHY: a handle is a u32 on the wire and the free list names one as itself plus 1: the last value is none. 2^32 - 1 live kernels is the wire's width, not a size chosen here.
                        if h == u32::MAX {
                            why = 2;
                            return None;
                        }
                        let page_va = rec_va(h) & !(PAGE as u64 - 1);
                        if q::room::page_at(root, page_va).is_none() {
                            let page = room.alloc(&mut src);
                            let mapped = page.is_some_and(|p| {
                                let ok = q::room::map(room, &mut src, root, page_va, p, 1, PAGE_RO | NC | NX, TABLE);
                                if !ok {
                                    room.free(&mut src, p);
                                }
                                ok
                            });
                            if !mapped {
                                why = 3;
                                return None;
                            }
                            sl.dirty = true;
                        }
                    }
                    // A page of records is mapped for every handle under the count and for `h` (just above).
                    let a = rec(root, h).unwrap();
                    // Its code's addresses: the freed record's own when the kernel fits what that one had, else new ones past every kernel's so far.
                    let reuse = !fresh && rd64(a + R_ROOM) as usize >= pages;
                    let va = if reuse { rd64(a + R_VA) } else { sl.code_next };
                    // WHY: the addresses for kernels' code end at `KCODE_END`, and they are handed out upward, used again only by a kernel that takes a freed record and fits it; `pages` is at most the block's (`inside`), so nothing here wraps.
                    if !reuse && pages as u64 > (KCODE_END - sl.code_next) / PAGE as u64 {
                        why = 5;
                        return None;
                    }
                    sl.dirty = true;
                    // The service's own copy, each word read once from the client's block: what was read is what runs, whatever the client writes there after.
                    // SAFETY: `words` words from `code_off` lie in the client's block (`inside`), which is mapped in the blocks' window while its holder is in this call.
                    if unsafe { q::room::put_words(room, &mut src, root, va, from, words, CODE_PAD, PAGE_RO | NC, TABLE) }.is_none() {
                        // What it took goes back: unreachable first, the GPU's walks dropped (a job of the client's in flight may have read there meanwhile), and only then the room's again.
                        q::room::retire_pages(root, va, pages);
                        settle(s, sl, k);
                        q::room::drop_pages(room, &mut src, root, va, pages);
                        why = 3;
                        return None;
                    }
                    // Bit 15 of the preload word, the service's own: 64 registers a thread (as a call's).
                    let (spd0, pre) = if preload & 0x8000 != 0 { (0x0000_0018u32, preload & 0x7FFF) } else { (0x8000_0018, preload) };
                    for (j, w) in [spd0, pre, va as u32, (va >> 32) as u32, 0, 0, 0, 0].iter().enumerate() {
                        wr32(a + R_SPD + 4 * j, *w);
                    }
                    // Its thread storage descriptor (genxml v11 "Local Storage"; Mesa's pan_emit_tls): no thread storage; the workgroup storage's instances a core (log 2, bits 0-4) and its size scale (log 2 of the size plus 1, bits 8-12) with its base, or G#8000_0000 packed as log 2 (G#1F) for none.
                    let (w1, base) = match inst_log2.filter(|_| wls_log2 != 0) {
                        Some(i) => (i | (size_log2 + 1) << 8, ARENA_VA + wls_at as u64),
                        None => (0x1F, 0),
                    };
                    for (j, w) in [0, w1, 0, 0, base as u32, (base >> 32) as u32, 0, 0].iter().enumerate() {
                        wr32(a + R_TSD + 4 * j, *w);
                    }
                    if fresh {
                        sl.kernels += 1;
                    } else {
                        sl.kfree = rd32(a + R_NEXT);
                    }
                    if !reuse {
                        wr64(a + R_VA, va);
                        wr64(a + R_ROOM, pages as u64);
                        sl.code_next = va + (pages * PAGE) as u64;
                    }
                    wr64(a + R_PAGES, pages as u64);
                    wr32(a + R_WG, wg);
                    wr32(a + R_WLS, (wls_log2 != 0) as u32);
                    wr32(a + R_STATE, LIVE);
                    sl.klive += 1;
                    // A running group's space taken again with the new pages in it (`settle`); one not running takes it at its start.
                    settle(s, sl, k);
                    Some(h)
                });
                match r {
                    Some(h) => ferros_sys::reply(&token, &q::request::kernel_reply(h, if wls_log2 != 0 { inst_log2.unwrap_or(0) as u8 } else { 0 })),
                    None => {
                        match why {
                            0 => say!(grants, "gpu: refused epoch A#{}'s kernel: A#{words} words from G#{code_off:X} of its block of G#{bsize:X} bytes, its workgroup or its storage's room is outside what a kernel may ask\n", stamp.epoch),
                            1 => say!(grants, "gpu: refused epoch A#{}'s kernel of A#{words} words: no slot for it, or no room for its tables\n", stamp.epoch),
                            2 => say!(grants, "gpu: no handle for epoch A#{}'s kernel of A#{words} words: it holds A#{} kernels, every handle a u32 names\n", stamp.epoch, held.0),
                            3 => say!(grants, "gpu: no room for epoch A#{}'s kernel of A#{words} words (A#{pages} pages): it holds A#{} kernels; the service held A#{} frames, A#{} pages of them in use, and the kernel gave no more (its console says the pool's state)\n", stamp.epoch, held.0, held.1, held.2),
                            4 => say!(grants, "gpu: refused epoch A#{}'s kernel: its code at G#{code_off:X} in its block (A#{words} words) starts with a zero word, so its words never reached the block\n", stamp.epoch),
                            _ => say!(grants, "gpu: no addresses for epoch A#{}'s kernel of A#{words} words (A#{pages} pages): its kernels' code has taken its space's addresses to G#{KCODE_END:X}, with A#{} kernels live; they are free again when its queue's slot is let go\n", stamp.epoch, held.0),
                        }
                        ferros_sys::reply(&token, &[1])
                    }
                };
                continue;
            }
            // A loaded kernel let go: its code's pages back to the room, its record on the slot's list of free ones (its handle the next kernel's, its addresses that kernel's when it fits them).
            q::request::OP_KERNEL_FREE => {
                // 0 freed, 1 not a free's request, 2 no slot of this client's, 3 a job in flight, 4 no such kernel.
                let (why, h) = match q::request::kernel_free_read(m) {
                    None => (1u8, 0),
                    Some(h) => (
                        with(|st| {
                            let Some(k) = st.slots.iter().position(|sl| sl.client.is_some_and(|c| c.epoch == stamp.epoch)) else { return 2 };
                            let sl = &mut st.slots[k];
                            // WHY: a job in flight may be fetching this kernel's code; its pages go back only when none of the client's runs. The client waits for its jobs first.
                            if sl.len > 0 {
                                return 3;
                            }
                            // WHY: the handle is the client's word; only a live record of its own slot is freed.
                            let Some(a) = (h < sl.kernels).then(|| rec(sl.root, h)).flatten().filter(|&a| rd32(a + R_STATE) == LIVE) else { return 4 };
                            let (room, mut src) = room(s);
                            let (va, pages) = (rd64(a + R_VA), rd64(a + R_PAGES) as usize);
                            wr32(a + R_STATE, FREED);
                            wr32(a + R_NEXT, sl.kfree);
                            wr64(a + R_PAGES, 0);
                            sl.kfree = h + 1;
                            sl.klive -= 1;
                            // Its code unreachable first, then the GPU's walks of it dropped (a running group's space taken again; one not running takes it at its start), and only then its pages the room's again, where they may be another client's next.
                            q::room::retire_pages(sl.root, va, pages);
                            sl.dirty = true;
                            settle(s, sl, k);
                            q::room::drop_pages(room, &mut src, sl.root, va, pages);
                            0
                        }),
                        h,
                    ),
                };
                if why != 0 {
                    say!(grants, "gpu: refused epoch A#{}'s kernel free (handle A#{h}, a request of A#{} bytes): {}\n", stamp.epoch, m.len(), ["", "not a free's request", "it has no slot", "a job of its is in flight", "it has no such kernel loaded"][why as usize]);
                }
                ferros_sys::reply(&token, &[(why != 0) as u8]);
                continue;
            }
            // A queue opened: at an offset of its block, its depth; the client's epoch held with the queue's word (the kernel marks it at the client's end), its group started.
            3 if m.len() >= 6 => {
                let (at, depth) = (u32_at(1) as usize, m[5] as u32);
                // WHY: the client names where; the queue must lie whole in its own block, page aligned, no deeper than the ring allows.
                let fits = at % q::PAGE == 0 && depth <= q::DEPTH_MOST_LOG2 && at + q::bytes(depth) <= bsize as usize;
                let ok = fits
                    && with(|st| {
                        let Some(k) = slot_for(st, &stamp, bbase, bsize) else { return false };
                        let cpu = bbase as usize + at;
                        if !hold(stamp.epoch, true, cpu) {
                            return false;
                        }
                        let mut qu = Queue { cpu, gpu: ARENA_VA + at as u64, depth_log2: depth, taken: 0 };
                        qu.taken = qu.ring().open();
                        st.slots[k].queue = Some(qu);
                        if !ensure_running(s, &mut st.slots[k], k) {
                            queue_end(st, k, q::E_SERVICE, false);
                            return false;
                        }
                        SLOT_BELL[k].fetch_add(1, Ordering::Release);
                        ferros_sys::wake(&SLOT_BELL[k], 1);
                        true
                    });
                ferros_sys::reply(&token, &[!ok as u8]);
                continue;
            }
            // Its memory looked at again (2026-11-20): its address space made from this call's stamp when it changed (a camera view given since: mapped read-only at `CAMERA_VA`), `[0][the camera mapped u8]`.
            5 => {
                // The camera mapped cacheable on the GPU (the coordinator, 2026-11-20, after the 8a's measure: 1.4 to 1.7 times faster), every job ending with the GPU's L2 and load-store caches invalidated (`q::END_FLUSH`, since 2026-11-21; a start-of-job invalidate for the camera's holder before), so a frame landed since the last job is read from DRAM: `[5]` or `[5][1]`; `[5][0]` non-cacheable (the measure). A change remakes its tables.
                let cached = !(m.len() > 1 && m[1] == 0);
                let cam = with(|st| {
                    let k = slot_for(st, &stamp, bbase, bsize)?;
                    if st.slots[k].camera_cached != cached {
                        st.slots[k].camera_cached = cached;
                        // None: no page of the room for the new tables (said in `remake`); the old ones stay, and the request is refused.
                        remake(s, &mut st.slots[k], k, true, false)?;
                    }
                    let sl = &st.slots[k];
                    let mapped: alloc::vec::Vec<ferros_sys::squares::Mapped> = sl.squares.iter().map(|(h, _)| ferros_sys::squares::Mapped { id: h.id, resizes: h.resizes, at: h.at }).collect();
                    Some((sl.camera, sl.display, mapped))
                });
                match cam {
                    // The display's (docs/PUCK-LAYERS.md "The frames a square needs"): after the two bytes, every square its tables map with the resize count and the place they were made from (ferros_squares `mapped_write`); a deck job is no call and carries no stamp, so this is what its jobs read until the display's next call.
                    Some((c, true, mapped)) => {
                        let mut r = alloc::vec![0u8, c as u8];
                        ferros_sys::squares::mapped_write(&mapped, &mut r);
                        ferros_sys::reply(&token, &r)
                    }
                    Some((c, false, _)) => ferros_sys::reply(&token, &[0, c as u8]),
                    None => ferros_sys::reply(&token, &[1, 0]),
                };
                continue;
            }
            // Its memory declared cached or coherent on the GPU (op 8, 2026-12-03): its tables made again when the declaration changed, installed at once when its group runs (the old lines cleaned out with the walks: `space_install`), `[0]`; `[1]` for a malformed request.
            ferros_sys::gpu::OP_CACHED => {
                let ok = Cached::read(m).is_some_and(|c| {
                    with(|st| {
                        let Some(k) = slot_for(st, &stamp, bbase, bsize) else { return false };
                        if st.slots[k].cached != c {
                            st.slots[k].cached = c;
                            // None: no page of the room for the new tables (said in `remake`); the old ones stay, and the request is refused.
                            if remake(s, &mut st.slots[k], k, true, false).is_none() {
                                return false;
                            }
                        }
                        true
                    })
                });
                ferros_sys::reply(&token, &[!ok as u8]);
                continue;
            }
            // `[7]`: the client's group runs as a kist's from now (priority 8 and the kists' turns, `rotate`), a measure (compbench beside a hostile client, both as kists): a client may only give up its standing, never take one. `[0]`.
            7 => {
                with(|st| {
                    let k = slot_for(st, &stamp, bbase, bsize)?;
                    let sl = &mut st.slots[k];
                    if !sl.display {
                        sl.demoted = true;
                        if sl.running && sl.prio > PRIORITY_KIST {
                            sl.prio = PRIORITY_KIST;
                            group_priority(s, k, PRIORITY_KIST);
                        }
                    }
                    Some(())
                });
                ferros_sys::reply(&token, &[0]);
                continue;
            }
            // `[6][1]` the GPU's clock held up whatever is queued, `[6][0]` let go (a development measure: what the turns cost a frame), `[0]`.
            6 => {
                let on = m.len() > 1 && m[1] == 1;
                with(|st| {
                    CLOCK_HOLD.store(on, Ordering::Relaxed);
                    WANT.store((on || st.inflight > 0) as u64, Ordering::Release);
                });
                ferros_sys::wake(&WANT, 1);
                ferros_sys::reply(&token, &[0]);
                continue;
            }
            // Its queue closed: what runs stopped, what waits lost.
            4 => {
                let w = with(|st| {
                    let k = st.slots.iter().position(|sl| sl.client == Some(stamp.key()) && sl.queue.is_some())?;
                    queue_end(st, k, q::E_CLOSED, false)
                });
                if let Some(a) = w {
                    // SAFETY: the caller's own block, held by it (it is in this call): its `SUBMIT` and `DONE` words.
                    ferros_sys::wake(unsafe { &*(a as *const AtomicU64) }, u64::MAX);
                    ferros_sys::wake(unsafe { &*((a + q::DONE * 8) as *const AtomicU64) }, u64::MAX);
                }
                ferros_sys::reply(&token, &[0]);
                continue;
            }
            _ => {}
        }
        // A run (op 10): its own lengths checked against what was sent (ferros_gpuq::request `run_read`), the code against the client's own block (`Code::within`): they come from another process.
        let Some((code, groups, nu)) = q::request::run_read(m) else {
            say!(grants, "gpu: refused epoch A#{}'s request: op A#{} in A#{} bytes is none this service takes whole\n", stamp.epoch, m[0], m.len());
            ferros_sys::reply(&token, &reply[..reply_len]);
            continue;
        };
        let inside = code.within(bsize);
        let (preload, code_off, words) = (code.preload as u32, code.at as usize, code.words as usize);
        let (client, rest) = label(&m[q::request::RUN_HEAD + 8 * nu..]);
        let (kernel, _) = label(rest);
        if !inside || nu > UNIFORMS || groups.0 == 0 || groups.1 == 0 {
            say!(grants, "gpu: refused {client}'s {kernel} kernel: A#{} words from G#{:X} of its block of G#{bsize:X} bytes, A#{nu} uniforms, A#{} x A#{} groups\n", code.words, code.at, groups.0, groups.1);
            ferros_sys::reply(&token, &reply[..reply_len]);
            continue;
        }
        let from = (bbase as usize + code_off) as *const u64;
        // WHY: a kernel's first word is an instruction, and the zero word is none a client emits (opcode 0 is NOP, which the valhall builder has no form for, and even Mesa's NOP sets bits 47:46: NOP.end is G#7800_C000_0000_0000, assembler-cases.txt). Zeros there mean the client's words never reached the arena (2026-11-11: masked ahau's pointer stores landed in its own arc).
        // SAFETY: the first of `words` words in the client's block (`inside`), mapped in the blocks' window while its holder is in this call.
        if unsafe { core::ptr::read_volatile(from) } == 0 {
            say!(grants, "gpu: refused {client}'s {kernel} kernel: its code at G#{code_off:X} in its block ({words} words) starts with a zero word, so its words never reached the arena\n");
            reply[0] = 3;
            ferros_sys::reply(&token, &reply[..reply_len]);
            continue;
        }
        let bell = CALL_BELL.load(Ordering::Acquire);
        let put = with(|st| {
            let k = slot_for(st, &stamp, bbase, bsize)?;
            // The call's code, the service's own copy at `CALL_VA` (one call at a time: the main thread waits for it): written over the last call's pages, with more pages of the room mapped after them when it is longer than any before. Each word read once from the client's block: what was read is what runs.
            {
                let sl = &mut st.slots[k];
                let (room, mut src) = room(s);
                let pages = (8 * (words + CODE_PAD)).div_ceil(PAGE);
                if pages > sl.call_pages {
                    sl.dirty = true;
                }
                // SAFETY: `words` words from `code_off` lie in the client's block (`inside`), mapped in the blocks' window while its holder is in this call.
                let put = unsafe { q::room::put_words(room, &mut src, sl.root, CALL_VA, from, words, CODE_PAD, PAGE_RO | NC, TABLE) };
                // The pages mapped there now, whether the room ran out part way or not: kept for the next call, back to the room with the slot's own region.
                while q::room::page_at(sl.root, CALL_VA + (sl.call_pages * PAGE) as u64).is_some() {
                    sl.call_pages += 1;
                }
                if put.is_none() {
                    say!(grants, "gpu: no room for {client}'s {kernel} kernel of A#{words} words (A#{pages} pages): the service holds A#{} frames, A#{} pages of them in use, and the kernel gave no more (its console says the pool's state)\n", room.frames(), room.pages());
                    return None;
                }
            }
            if !ensure_running(s, &mut st.slots[k], k) || !settle(s, &mut st.slots[k], k) {
                say!(grants, "gpu: slot {k} (address space {}) did not start for {client}\n", k + 1);
                return Some(None);
            }
            let sl = &mut st.slots[k];
            // Its descriptor and uniforms in the descriptor page.
            let (spd0, pre) = if preload & 0x8000 != 0 { (0x0000_0018u32, preload & 0x7FFF) } else { (0x8000_0018, preload) };
            for (j, w) in [spd0, pre, CALL_VA as u32, (CALL_VA >> 32) as u32, 0, 0, 0, 0].iter().enumerate() {
                wr32(sl.desc + 4 * j, *w);
            }
            for j in 0..nu {
                wr64(sl.desc + 0x80 + 8 * j, q::request::run_uniform(m, j));
            }
            wr64(sl.flag + CALL_STAMPS + 8, 0);
            wr64(sl.flag + CALL_STAMPS + 16, 0);
            let seq = sl.seq;
            let d = q::Dispatch { spd: DESC_VA, tsd: DESC_VA + 0x40, srt: 0, fau: DESC_VA + 0x80, uniforms: nu as u32, groups, max_threads: s.max_threads, stamps: s.stamps.then_some(OUT_VA + CALL_STAMPS as u64), sync: OUT_VA + SEQ_AT as u64, value: seq, wg_log2: 4, merge: true };
            let mut jw = [0u64; q::JOB_WORDS_MOST];
            let len = q::job_words(&d, &mut jw);
            append(s, sl, k, &jw[..len]);
            sl.seq = seq.wrapping_add(1);
            st.jobs += 1;
            st.slots[k].used = st.jobs;
            fly(st, k, Flight { seq, job: CALL, refused: false, submitted: ferros_sys::now() });
            Some(Some(k))
        });
        let k = match put {
            None => {
                ferros_sys::reply(&token, &reply[..reply_len]);
                continue;
            }
            Some(None) => {
                reply[0] = 2;
                ferros_sys::reply(&token, &reply[..reply_len]);
                continue;
            }
            Some(Some(k)) => k,
        };
        // The call's job waited for (`events` moves the bell when it ends, done or failed): the next request is taken only after it.
        // Its guard is this thread's: asleep until the job ends or its guard passes, then the slot looked at (`guard_check`), which ends a late job with its group and answers the call.
        while CALL_BELL.load(Ordering::Acquire) == bell {
            let deadline = with(|st| guard_at(s, &st.slots[k]));
            ferros_sys::wait(&CALL_BELL, bell, deadline);
            if let Some(w) = guard_check(k) {
                // SAFETY: as in `events`.
                ferros_sys::wake(unsafe { &*(w as *const AtomicU64) }, u64::MAX);
            }
        }
        let (status, us, gpu_us, addr, fstatus) = with(|st| st.call);
        reply[0] = status;
        reply[1..5].copy_from_slice(&us.to_le_bytes());
        if status == 0 {
            if gpu_us != 0 {
                reply[5..9].copy_from_slice(&gpu_us.to_le_bytes());
                reply_len = 9;
            }
        } else if status == OUTSIDE {
            reply[5..13].copy_from_slice(&addr.to_le_bytes());
            reply[13..17].copy_from_slice(&fstatus.to_le_bytes());
            reply_len = 17;
            say!(grants, "gpu: {client}'s {kernel} kernel reached outside its memory: GPU address G#{addr:X}, AS_FAULTSTATUS G#{fstatus:X} ({}) in its own address space {}; its job ended\n", exception(fstatus), k + 1);
        } else {
            let root = with(|st| st.slots[k].root);
            // The words as the service's copy holds them, which is what the GPU fetched.
            let ran = |w: usize| with(|_| q::room::word_at(root, CALL_VA, w).unwrap_or(0));
            say!(grants, "gpu: {client}'s {kernel} kernel failed: {words} words from G#{code_off:X} in its block, first G#{:X} G#{:X}, last G#{:X}; {} x {} groups, preload G#{preload:X}, {nu} uniforms; {us} us\n", ran(0), ran(1), ran(words - 1), groups.0, groups.1);
        }
        ferros_sys::reply(&token, &reply[..reply_len]);
    }
}
