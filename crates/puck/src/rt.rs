//! A puck's side on the device (feature `sys`): its calls to the display, its view's doorbell, its square, Eagle time, a GPS fix when granted, and its place kept as VSF.
//!
//! The shape of every puck: while its circle is on the glass, build its face's list from its engine at now, draw it into its square at the size and turn the display asked for (`show`), hand the square over; then sleep in one wait until the earliest of its content's own next deadline, the next moment its time-anchored ops move half a pixel, and a change of its circle's view (`View`), never on an interval.
//! The view comes from a held WATCH on the display (a thread of its own, `watch`): the display answers it when the circle is shown or hidden, changes size or turns, when a tap passes thru to it or a finger drags on it while it is centred, and, for a puck that asked for them, at every frame the deck shows.
//! A puck whose circle is not on the glass draws nothing.
//! While no fix comes the place is the device's last fix, from the GPS driver (`gps_fix_or_last`, 2026-12-29), at that fix's own time.
//! The place: a GPS fix taken only when the person granted GPS (a claim, released at the first fix or after `FIX_GIVE_UP_S`), rounded to its coarse cell (ferros_weather's grid) before it is kept, and kept in the puck's own vault domain as a VSF document; the finer fix never leaves the process's memory.

use crate::{call, OSC};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};
use ferros_sys::{cap, freq, now};

/// Eagle oscillations now, from the kernel's clock; None until it has read the PMIC's.
pub fn eagle_now() -> Option<i64> {
    ferros_sys::eagle_known()
}

/// The counter tick at which Eagle time `at` falls (now when it has passed).
pub fn ticks_at(at: i64) -> u64 {
    let Some(t) = eagle_now() else { return now() };
    if at <= t {
        return now();
    }
    let ahead = ((at - t) as i128 * freq() as i128 / OSC as i128) as u64;
    now() + ahead
}

/// The puck's link to the display: the slot of its `puck` right, and the slot of its square (its surface's, `ferros_sys::kist::SURFACE`).
#[derive(Clone, Copy)]
pub struct Link {
    pub grants: u64,
    pub slot: u64,
    pub square: u64,
}

/// The circle's view as the display last said it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View {
    pub count: u32,
    /// On the glass.
    pub shown: bool,
    /// At least half the panel's width across: room for the fuller face.
    pub large: bool,
    /// Focused: the circle a tap centred, at the panel's middle and tangent to its left and right edges, by the deck's word (the camera op's byte 18, passed on by the display). What a rate goes by; `large` is only room. False from a display from before it.
    pub focused: bool,
    /// Its diameter in pixels, the side of the square to draw.
    pub d: u16,
    /// Its turn, Q14 (cos, sin).
    pub c: i16,
    pub s: i16,
}

/// The view, packed: count in bits 0-31, d in 32-47, shown bit 48, large bit 49, focused bit 50; the turn beside it (c in 0-15, s in 16-31).
static VIEW: AtomicU64 = AtomicU64::new(0);
static TURN: AtomicU64 = AtomicU64::new(1 << 14);
/// Rung by anything the main loop should wake for besides the view (a fix, a fetch): its count moves.
static BELL: AtomicU64 = AtomicU64::new(0);
/// What the watch asks for (`call::FRAMES`), set before `watch`.
static WANTS: AtomicU64 = AtomicU64::new(0);

/// The view now.
pub fn view() -> View {
    let v = VIEW.load(Ordering::Acquire);
    let t = TURN.load(Ordering::Acquire);
    View { count: v as u32, d: (v >> 32) as u16, shown: v >> 48 & 1 == 1, large: v >> 49 & 1 == 1, focused: v >> 50 & 1 == 1, c: t as u16 as i16, s: (t >> 16) as u16 as i16 }
}

/// Taps that passed thru to the circle and are not yet taken: (x, y) in Q14 of the radius, in the face's own frame. A ring the watch thread fills and `taps` empties; the oldest go when it is full.
static TAPS: [AtomicU64; call::TAPS] = [const { AtomicU64::new(0) }; call::TAPS];
static TAPS_IN: AtomicU64 = AtomicU64::new(0);
static TAPS_OUT: AtomicU64 = AtomicU64::new(0);

/// The taps since the last call, oldest first, into `out`; how many.
pub fn taps(out: &mut [(i16, i16); call::TAPS]) -> usize {
    let end = TAPS_IN.load(Ordering::Acquire);
    let mut at = TAPS_OUT.load(Ordering::Acquire);
    // The ring holds the last `TAPS`: anything older was overwritten.
    if end - at > call::TAPS as u64 {
        at = end - call::TAPS as u64;
    }
    let mut n = 0;
    while at < end {
        let t = TAPS[at as usize % call::TAPS].load(Ordering::Acquire);
        out[n] = (t as u16 as i16, (t >> 16) as u16 as i16);
        n += 1;
        at += 1;
    }
    TAPS_OUT.store(end, Ordering::Release);
    n
}

/// Drag points on the circle not yet taken (display op 90: a finger dragged on it while it is the centred one): (x, y) as a tap's, and the phase (`call::DRAG_DOWN`, `DRAG_MOVE`, `DRAG_UP`), packed x in bits 0-15, y in 16-31, the phase in 32-39. A ring as the taps', the oldest going when it is full.
static DRAGS: [AtomicU64; call::DRAGS] = [const { AtomicU64::new(0) }; call::DRAGS];
static DRAGS_IN: AtomicU64 = AtomicU64::new(0);
static DRAGS_OUT: AtomicU64 = AtomicU64::new(0);

/// The drag points since the last call, oldest first, into `out`; how many.
/// Every point, not only the latest: a puck that turns a value by the finger's angle about the centre unwraps it point to point, and a lagging puck that heard only the latest could lose a turn.
pub fn drags(out: &mut [(i16, i16, u8); call::DRAGS]) -> usize {
    let end = DRAGS_IN.load(Ordering::Acquire);
    let mut at = DRAGS_OUT.load(Ordering::Acquire);
    // The ring holds the last `DRAGS`: anything older was overwritten.
    if end - at > call::DRAGS as u64 {
        at = end - call::DRAGS as u64;
    }
    let mut n = 0;
    while at < end {
        let t = DRAGS[at as usize % call::DRAGS].load(Ordering::Acquire);
        out[n] = (t as u16 as i16, (t >> 16) as u16 as i16, (t >> 32) as u8);
        n += 1;
        at += 1;
    }
    DRAGS_OUT.store(end, Ordering::Release);
    n
}

/// Wake the main loop (a worker thread finished something the face shows).
pub fn ring() {
    BELL.fetch_add(1, Ordering::Release);
    // Every thread that waits on it: the main loop and the place thread.
    ferros_sys::wake(&BELL, 1 << 4);
}

static mut WATCH_STACK: [u8; 1 << 13] = [0; 1 << 13];
static mut WATCH_LINK: Link = Link { grants: 0, slot: 0, square: 0 };

extern "C" fn watcher(_: u64) -> ! {
    let link = unsafe { WATCH_LINK };
    let mut seen = 0u32;
    let mut failed = false;
    // Whether any display has answered this watch: the grant is then known to be a display's.
    let mut answered = false;
    loop {
        let mut m = [0u8; 6];
        m[0] = call::WATCH;
        m[1..5].copy_from_slice(&seen.to_le_bytes());
        m[5] = WANTS.load(Ordering::Acquire) as u8;
        let mut r = [0u8; call::WATCH_REPLY];
        let n = ferros_sys::call(cap(link.grants, link.slot), &m, &mut r);
        // A display that ended holding the watch fails it (the kernel answers ERR for a server gone); the next call waits for the display that comes after it (a call on an endpoint with no server queues until one receives), and the deck binds this puck to its circle there again (docs/PUCKS.md "When the display starts again").
        // Once a display has answered, the grant is a display's, and every ERR after is one display ending with the watch held: called again each time, however many in a row. Until 2026-12-13 two in a row stopped the watch for the process's life, taken as no display behind the grant; but a display holds the watch unanswered while the circle stays off the glass, so two restarts with the deck slid off the screen were two in a row, and every puck on the owner's Pro slept for good (2026-12-12, five restarts; `diag threads` showed each watch thread asleep with no deadline; owner: "the pucks don't actually load").
        // Never answered at all, two failures in a row are no display behind the grant, where each call fails at once and asking again would only spin.
        if n == ferros_sys::ERR && (answered || !failed) {
            failed = true;
            continue;
        }
        failed = false;
        // No display, or none that knows this puck: the view stays as it was and the puck runs on its deadlines alone.
        if n == ferros_sys::ERR || n < 14 || r[0] != 0 {
            ferros_sys::console(link.grants, b"puck: the display does not answer the view's watch; following deadlines only\n");
            loop {
                ferros_sys::sleep_until(u64::MAX);
            }
        }
        answered = true;
        seen = u32::from_le_bytes(r[1..5].try_into().unwrap());
        let d = u16::from_le_bytes([r[7], r[8]]);
        TURN.store(u16::from_le_bytes([r[9], r[10]]) as u64 | (u16::from_le_bytes([r[11], r[12]]) as u64) << 16, Ordering::Release);
        VIEW.store(seen as u64 | (d as u64) << 32 | (r[5] as u64 & 1) << 48 | (r[6] as u64 & 1) << 49 | (r[6] as u64 >> 1 & 1) << 50, Ordering::Release);
        // WHY the bounds: the counts are the display's word and the reply holds at most `TAPS` taps and `DRAGS` drag points, in the `n` bytes it says it wrote.
        let n = n as usize;
        let k = (r[13] as usize).min(call::TAPS).min((n - 14) / 4);
        for j in 0..k {
            let at = 14 + 4 * j;
            let t = u16::from_le_bytes([r[at], r[at + 1]]) as u64 | (u16::from_le_bytes([r[at + 2], r[at + 3]]) as u64) << 16;
            let i = TAPS_IN.load(Ordering::Acquire);
            TAPS[i as usize % call::TAPS].store(t, Ordering::Release);
            TAPS_IN.store(i + 1, Ordering::Release);
        }
        // The drags follow the taps the reply holds, only when there are any.
        let dat = 14 + 4 * k;
        if n > dat {
            let m = (r[dat] as usize).min(call::DRAGS).min((n - dat - 1) / 5);
            for j in 0..m {
                let at = dat + 1 + 5 * j;
                let t = u16::from_le_bytes([r[at], r[at + 1]]) as u64 | (u16::from_le_bytes([r[at + 2], r[at + 3]]) as u64) << 16 | (r[at + 4] as u64) << 32;
                let i = DRAGS_IN.load(Ordering::Acquire);
                DRAGS[i as usize % call::DRAGS].store(t, Ordering::Release);
                DRAGS_IN.store(i + 1, Ordering::Release);
            }
        }
        ring();
    }
}

/// Start the view's watch (once); `frames` asks for every frame the deck shows while the circle is on the glass (`call::FRAMES`).
pub fn watch(link: Link, frames: bool) {
    unsafe { WATCH_LINK = link };
    WANTS.store(if frames { call::FRAMES as u64 } else { 0 }, Ordering::Release);
    if ferros_sys::thread_spawn(watcher, unsafe { &mut *(&raw mut WATCH_STACK) }, 0) != 0 {
        ferros_sys::console(link.grants, b"puck: no watch thread; following deadlines only\n");
    }
}

/// Whether the puck's picture is in motion a finger started (`call::MOVING`): while it is, each new square goes to the glass at the next panel frame. Told the display at the watch's next ask, which a drag point or a frame answers.
pub fn moving(on: bool) {
    if on {
        WANTS.fetch_or(call::MOVING as u64, Ordering::AcqRel);
    } else {
        WANTS.fetch_and(!(call::MOVING as u64), Ordering::AcqRel);
    }
}

/// Sleep until the bell moves past `seen` (a view change, a tap, a frame, a worker's result) or Eagle time `deadline` (None: no deadline). Returns the bell's count.
pub fn wait(seen: u64, deadline: Option<i64>) -> u64 {
    let until = deadline.map_or(u64::MAX, ticks_at);
    if BELL.load(Ordering::Acquire) == seen {
        ferros_sys::wait(&BELL, seen, until);
    }
    BELL.load(Ordering::Acquire)
}

/// Sleep until the bell moves past `seen` or the counter reaches tick `until`, for a puck whose deadline is in the counter's ticks rather than Eagle time (the clock: its rate is its own, and it runs before Eagle time is known). Returns the bell's count.
pub fn wait_ticks(seen: u64, until: u64) -> u64 {
    if BELL.load(Ordering::Acquire) == seen {
        ferros_sys::wait(&BELL, seen, until);
    }
    BELL.load(Ordering::Acquire)
}

// ---------------------------------------------------------------- the stripe workers
//
// A face painted per pixel (the calendar's) cut into rows that this thread and the workers take until none are left (`crate::Stripes`; the display's publish workers are the pattern, payloads/display main.rs "the publish workers"). Taken, not dealt: a core that is busy or slow takes fewer, and nothing waits on a share it was given. The caller waits until every row taken has been finished, never giving up on one, so the square is never handed over half drawn.
// Eight of the nine cores (owner, 2026-12-10, on the calendar still slow: "if it's center and focused, why not 8 of 9 threads?"): the X3 is left to the display's render thread, which draws the frames the face is painted for; the four A715s take rows always, the four A510s while the face is in a motion a finger started (`moving`: a drag on the centred circle and the settle after it), so a face at rest never wakes the small cores.
// The rows are taken from both ends of one order (owner, the same evening: "Small cores on the outside since they wil likely draw less? (circle and all)"): the order runs from the square's middle row outward, alternately below and above (`stripe_row`); the A715s take from its start, the middle rows, where the circle is widest and the face's dearest pixels are, and the A510s from its end, the rows at the top and bottom, where the circle is a short chord and past it nothing is drawn. The row an A510 still holds when the rest are done, which the frame waits for, is then one of the cheapest.
// A row is claimed by a compare-and-swap on the claim word (job << 32 | front << 16 | back: the rows not yet taken are the order's places front to back). The job's row count and its function are published before the claim word that names the job (Release, read Acquire), and when the job ends its claim word is closed (front all ones, back 0) before anything of the next job is written, so a worker whose swap succeeds holds a row of the job still under way: its count and function, read before the swap, are that job's, and the function lives until the caller returns, which is after this row finishes.

/// Workers on the A715s beside the painting thread: three, with it the four every puck thread may run on (ferros_sys `pin`: the workers by default; KERNEL.md "Cores").
const STRIPE_MID: usize = 3;
/// Workers pinned to the A510s (`CORES_LITTLE`): their four.
const STRIPE_LITTLE: usize = 4;
const STRIPE_WORKERS: usize = STRIPE_MID + STRIPE_LITTLE;
/// A worker's stack: the row's own frame only, the face's pixel pass (16 KiB, the kernel's least a thread should have).
const STRIPE_STACK: usize = 1 << 14;
static mut STRIPE_STACKS: [[u8; STRIPE_STACK]; STRIPE_WORKERS] = [[0; STRIPE_STACK]; STRIPE_WORKERS];
/// Workers started; spawned at the first stripes call, none when the kernel refuses (the painting thread then takes every row).
static STRIPE_UP: AtomicU64 = AtomicU64::new(0);
static STRIPE_SPAWNED: AtomicU64 = AtomicU64::new(0);
/// The newest job's number, the A715 workers' doorbell; the A510 workers' is its own, rung only for a job painted in motion, so a wake meant for the A715s never lands on a small core that would skip the job.
static STRIPE_JOB: AtomicU64 = AtomicU64::new(0);
static STRIPE_JOB_LITTLE: AtomicU64 = AtomicU64::new(0);
/// The claim word: job << 32 | front << 16 | back; closed once the job has ended.
static STRIPE_CLAIM: AtomicU64 = AtomicU64::new(0);
const STRIPE_CLOSED: u64 = 0xFFFF << 16;
/// Rows of the current job finished.
static STRIPE_DONE: AtomicU64 = AtomicU64::new(0);
/// Rows the A510s painted, all jobs: a motion's measure of what the small cores added (`stripe_little_rows`).
static STRIPE_LITTLE_ROWS: AtomicU64 = AtomicU64::new(0);
/// The current job's rows and its function (the data and vtable halves of the `&dyn Fn`), each published before the claim word.
static STRIPE_N: AtomicU64 = AtomicU64::new(0);
static STRIPE_F: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];

/// The row at place k of the order over n rows: the middle row (n / 2), then one below it and one above, outward to rows n − 1 and 0. A bijection of 0..n: the even places run from the middle down to row n − 1 (the last even place is n − 2 for an even n, n − 1 for an odd one, both landing there), the odd ones from the row above the middle up to row 0 (the last odd place n − 1 or n − 2 likewise), so the subtraction never passes 0.
fn stripe_row(k: u64, n: u64) -> usize {
    let c = n >> 1;
    (if k & 1 == 0 { c + (k >> 1) } else { c - ((k + 1) >> 1) }) as usize
}

/// Take rows of job `job` until none are left, from the order's start (the middle) or, `little` (an A510 worker, its rows counted), from its end (the top and bottom); each one finished is counted, and the one that finishes the job wakes the painting thread (a wake a row would be a kernel call a row).
fn stripe_take(job: u64, little: bool) {
    loop {
        let c = STRIPE_CLAIM.load(Ordering::Acquire);
        if c >> 32 != job & 0xFFFF_FFFF {
            return;
        }
        let (front, back) = (c >> 16 & 0xFFFF, c & 0xFFFF);
        if front >= back {
            return;
        }
        let n = STRIPE_N.load(Ordering::Acquire);
        let f = [STRIPE_F[0].load(Ordering::Acquire), STRIPE_F[1].load(Ordering::Acquire)];
        let (k, next) = if little { (back - 1, c - 1) } else { (front, c + (1 << 16)) };
        if STRIPE_CLAIM.compare_exchange(c, next, Ordering::AcqRel, Ordering::Relaxed).is_err() {
            continue;
        }
        // SAFETY: the swap succeeded on the job's own word with a row left in it, so the job has not ended (its claim word is closed only after every row is finished): `f` is the job's function, published before its claim word and alive until `stripes` returns, which waits for this row.
        let f: &(dyn Fn(usize, usize) + Sync) = unsafe { core::mem::transmute::<[usize; 2], &(dyn Fn(usize, usize) + Sync)>([f[0] as usize, f[1] as usize]) };
        let y = stripe_row(k, n);
        f(y, y + 1);
        if little {
            STRIPE_LITTLE_ROWS.fetch_add(1, Ordering::Relaxed);
        }
        if STRIPE_DONE.fetch_add(1, Ordering::AcqRel) + 1 == n {
            ferros_sys::wake(&STRIPE_DONE, 1);
        }
    }
}

extern "C" fn stripe_worker(k: u64) -> ! {
    let little = k as usize >= STRIPE_MID;
    if little {
        ferros_sys::pin(ferros_sys::CORES_LITTLE);
    }
    STRIPE_UP.fetch_add(1, Ordering::AcqRel);
    let bell = if little { &STRIPE_JOB_LITTLE } else { &STRIPE_JOB };
    let mut seen = 0u64;
    loop {
        let job = bell.load(Ordering::Acquire);
        if job == seen {
            // The next job comes when a finger moves a face: a wait on the world.
            ferros_sys::wait_world(bell, job, 0);
            continue;
        }
        seen = job;
        stripe_take(job, little);
    }
}

/// The stripe workers started so far (0 before the first `stripes` call, or when the kernel refused them), for a puck's measures.
pub fn stripe_workers() -> u64 {
    STRIPE_UP.load(Ordering::Acquire)
}

/// Rows the A510 workers have painted since the puck started, for a puck's measures (the difference across a motion is the small cores' share of it).
pub fn stripe_little_rows() -> u64 {
    STRIPE_LITTLE_ROWS.load(Ordering::Relaxed)
}

/// [`crate::Stripes`] over the workers: rows 0 to `n` one at a time, taken by this thread and the workers, every one finished before it returns. One painting thread calls it at a time (a puck's main loop).
pub fn stripes(n: usize, f: &(dyn Fn(usize, usize) + Sync)) {
    if STRIPE_SPAWNED.swap(1, Ordering::AcqRel) == 0 {
        for k in 0..STRIPE_WORKERS {
            // A refused spawn leaves fewer workers; the rows are taken by whoever is up, this thread at least.
            let _ = ferros_sys::thread_spawn(stripe_worker, unsafe { &mut (*(&raw mut STRIPE_STACKS))[k] }, k as u64);
        }
    }
    if n <= 1 || STRIPE_UP.load(Ordering::Acquire) == 0 {
        f(0, n);
        return;
    }
    // WHY: the claim word holds a place in 16 bits; a puck's square is at most `crate::SIDE_MOST` rows (`show_filled`), so a longer job is a caller's bug, said here rather than wrapped into rows painted twice and rows never painted.
    assert!(n < 0xFFFF, "stripes: {n} rows, more than the claim word holds");
    let job = STRIPE_JOB.load(Ordering::Acquire) + 1;
    // SAFETY: a `&dyn Fn` is two words, its data and its vtable; the workers turn them back into the same reference only while this call waits (`stripe_take`).
    let words = unsafe { core::mem::transmute::<&(dyn Fn(usize, usize) + Sync), [usize; 2]>(f) }.map(|w| w as u64);
    STRIPE_N.store(n as u64, Ordering::Release);
    STRIPE_F[0].store(words[0], Ordering::Release);
    STRIPE_F[1].store(words[1], Ordering::Release);
    STRIPE_DONE.store(0, Ordering::Release);
    STRIPE_CLAIM.store((job & 0xFFFF_FFFF) << 32 | n as u64, Ordering::Release);
    STRIPE_JOB.store(job, Ordering::Release);
    ferros_sys::wake(&STRIPE_JOB, STRIPE_MID as u64);
    // The small cores join only while the face moves under a finger or settles after one.
    if WANTS.load(Ordering::Acquire) & call::MOVING as u64 != 0 {
        STRIPE_JOB_LITTLE.store(job, Ordering::Release);
        ferros_sys::wake(&STRIPE_JOB_LITTLE, STRIPE_LITTLE as u64);
    }
    stripe_take(job, false);
    // Every row taken, finished: no deadline, a row in a worker's hands is being written.
    loop {
        let done = STRIPE_DONE.load(Ordering::Acquire);
        if done >= n as u64 {
            break;
        }
        ferros_sys::wait(&STRIPE_DONE, done, 0);
    }
    // The job closed before the next one's count or function is written (the argument above `STRIPE_MID`).
    STRIPE_CLAIM.store((job & 0xFFFF_FFFF) << 32 | STRIPE_CLOSED, Ordering::Release);
}

/// The bell's count now (the `seen` the next `wait` takes).
pub fn bell() -> u64 {
    BELL.load(Ordering::Acquire)
}

/// The square: the bytes its slot holds (past the porch), the square the display has now (offset, bytes), which is never drawn into; and the scratch the face is drawn in first, at the top of the puck's own arc (arc offset, bytes).
/// A masked puck reaches its slot only thru its handle (SANDBOX.md "Handles": every plain address is folded into the arc, so a pointer to the slot's address writes the arc's own first page), so the face is drawn in the arc and copied in (`Handle::write_words`); native code runs the same instructions.
struct Held {
    held: u64,
    shown: Option<(u64, u64)>,
    scratch: Vec<u64>,
}
static mut HELD: Held = Held { held: 0, shown: None, scratch: Vec::new() };
/// The square's slot as a handle: a puck's surface slot (ferros_kist `slots`).
type Square = ferros_sys::Handle<{ ferros_sys::kist::SURFACE }>;
/// The porch every slot starts with (cachemap SURFACE_PORCH): offsets in a SHOW are past it.
const PORCH: u64 = 64;

/// The scratch at least `bytes` long, from the heap (a Vec kept across squares, grown as a circle grows and given back down to twice what is needed when it holds more than eight times it). Until 2026-12-03 it was the arc's top, grown and shrunk here, while the no-ceilings heap (ferros_heap) grew and shrank the same top: each chopped the other's memory, and Tide, the one puck whose heap grows after its scratch exists, faulted and then panicked in its allocator (the owner: "Why does tide keep crashing?"). One owner of the arc's top now: the heap.
fn scratch(h: &mut Held, bytes: usize) -> Option<&'static mut [u64]> {
    let words = bytes / 8;
    if h.scratch.len() < words {
        h.scratch.try_reserve_exact(words - h.scratch.len()).ok()?;
        h.scratch.resize(words, 0);
    } else if h.scratch.len() > 8 * words {
        h.scratch.truncate(2 * words);
        h.scratch.shrink_to_fit();
    }
    // SAFETY: the Vec lives in `HELD` for the process's life and is resized only here, between squares; the slice handed out is used before the next call.
    Some(unsafe { core::slice::from_raw_parts_mut(h.scratch.as_mut_ptr(), words) })
}

/// Where the next square of `bytes` goes, clear of the one the display has (the two never overlap, so the display reads a whole square while the next is drawn).
/// At the square's start when the shown one lies past that many bytes. With the shown one at the start: past it, and farther out, at twice the new square's bytes, so that the square after this one, up to twice this one's bytes, fits at the start again. Until 2026-12-15 it went straight after the shown one, and a circle pinched larger step by step needed a third place past both (the Pro: basecalc asked for 78 MB at 2014 pixels, 31 times, and showed no square at those sizes).
/// No place is past the square's room: there is no slot (2026-12-29, squares carved as asked), the kernel gives what is asked while the pool has it, and its refusal is taken in `show_filled`.
fn next_offset(shown: Option<(u64, u64)>, bytes: u64) -> u64 {
    let Some((off, len)) = shown else { return 0 };
    if bytes <= off {
        return 0;
    }
    let after = (off + len + 63) & !63;
    if off == 0 {
        // WHY the max: `far` is the place wanted and `after` the first one clear of the shown square; the greater is clear of it too.
        return after.max((2 * bytes) & !63);
    }
    after
}

/// The largest square, of `d` a side at most, that lies in the `held` bytes clear of the shown one, and where: before the shown one or after it, whichever has the more room. None when not one pixel fits.
/// What a puck draws when the pool refused the room its circle's size wants: the display shows it at the circle's size until the pool has more.
fn fit(shown: Option<(u64, u64)>, held: u64, d: u64) -> Option<(u64, u64)> {
    let (before, after) = shown.map_or((0, 0), |(off, len)| (off, (off + len + 63) & !63));
    // WHY the test: `after` is past `held` when the shown square ends in its last 64 bytes; no room lies there then.
    let behind = if held > after { held - after } else { 0 };
    let (room, off) = if shown.is_some() && before >= behind { (before, 0) } else { (behind, after) };
    let mut less = d;
    // Ends: a side of 0 takes no bytes.
    while crate::square_bytes(less) > room {
        less -= 1;
    }
    (less > 0).then_some((less, off))
}

/// Draw `list` into the square at the view's size and turn and hand it to the display. Nothing while the circle is not on the glass. The display's status (`call::OK`, `REFUSED`, `NOT_ON_DECK`), or None when nothing was drawn.
pub fn show(link: Link, v: &View, list: &[u8], theme: &crate::square::Theme, glyphs: &mut ferros_glyphs::Glyphs) -> Option<u8> {
    // The base's digits: tatau's code is the radix (10, 12, 16), and the kernel keeps no other (base.rs `valid`). Until 2026-12-16 a fourth base, DLS, had the code G#8C and was masked to twelve here.
    let ctx = crate::draw::Ctx { now: eagle_now().unwrap_or(0), zone: ferros_sys::zone(), base: ferros_sys::device_base() };
    show_with(link, v, |px, d, turn| crate::square::paint(px, d, turn, list, &ctx, theme, glyphs))
}

/// `show` for a puck that draws its square itself: `paint(pixels, d, turn)` fills the `d` × `d` square (cleared to nothing first) at the view's turn.
pub fn show_with(link: Link, v: &View, paint: impl FnOnce(&mut [u64], usize, (f32, f32))) -> Option<u8> {
    show_filled(link, v, |px, d, turn| {
        paint(px, d, turn);
        None
    })
}

/// `show_with` for a square that may lie on a fill (fill.rs): `paint` draws the ink and returns the fill the display is to work out under it at every pixel, or None for a square that is the whole face.
/// `REFUSED` to a square with a fill may be a display from before fills (`call::SHOW`): the caller draws its whole face and shows that.
pub fn show_filled(link: Link, v: &View, paint: impl FnOnce(&mut [u64], usize, (f32, f32)) -> Option<crate::fill::WeekSpiral>) -> Option<u8> {
    if !v.shown || v.d == 0 {
        return None;
    }
    let h = unsafe { &mut *(&raw mut HELD) };
    // WHY the bound: the side is the display's word, and the stripes' claim word holds a row in 16 bits (`stripes`).
    let d = v.d.min(crate::SIDE_MOST) as u64;
    let (mut d, mut off) = (d, next_offset(h.shown, crate::square_bytes(d)));
    if off + crate::square_bytes(d) > h.held {
        // The room asked of the kernel, which gives it while the pool has it (no slot bounds a square). Refused: straight after the shown square, which asks less; refused again: the largest square that fits what is held, which the display shows at the circle's size.
        let after = h.shown.map_or(0, |(o, len)| (o + len + 63) & !63);
        let ask = |at: u64| ferros_sys::square_size(cap(link.grants, link.square), at + crate::square_bytes(d));
        if let Some(n) = ask(off) {
            h.held = n;
        } else if let Some(n) = (after < off).then(|| ask(after)).flatten() {
            (h.held, off) = (n, after);
        } else {
            match fit(h.shown, h.held, d) {
                Some((less, at)) => (d, off) = (less, at),
                None => return Some(call::REFUSED),
            }
        }
    }
    let (row, bytes) = (crate::row(d) as usize, crate::square_bytes(d));
    let Some(px) = scratch(h, bytes as usize) else {
        ferros_sys::console(link.grants, b"puck: no room in its arc to draw a square that size\n");
        return Some(call::REFUSED);
    };
    let turn = (v.c as f32 / 16384., v.s as f32 / 16384.);
    px.fill(0);
    let n = d as usize;
    let fill = paint(&mut px[..n * n], n, turn);
    // The rows out to their places in the slot's layout (`crate::row`), the last first: row y goes from y · d to y · row, never before where it was, so no row lands on one not yet moved; what it leaves behind and the pixels past d are set to nothing.
    if row != n {
        for y in (1..n).rev() {
            px.copy_within(y * n..(y + 1) * n, y * row);
            px[y * row + n..(y + 1) * row].fill(0);
        }
        px[n..row].fill(0);
    }
    // Into the square thru its handle, past the porch: [off, off + bytes) lies inside the frames it holds (`held`, the kernel's answer), which nothing else writes, and clear of the square the display reads (`next_offset`, `fit`). The handle's pair is read at each write (ferros_sys `Handle::pair`), so a square the kernel moved at the resize above is written where it lies now.
    Square::write_words(PORCH + off, px);
    // A page's GPU reads none of the page's memory and is sent what a program names (ferros_sys::gpu `wrote`, nothing on a device): the square, where its handle put it.
    #[cfg(target_arch = "wasm32")]
    ferros_sys::gpu::wrote((Square::pair().0 + PORCH + off) as usize as *const u8, bytes as usize);
    let mut m = [0u8; call::SHOW_BYTES + 1 + crate::fill::WEEK_SPIRAL_BYTES];
    m[0] = call::SHOW;
    m[1..5].copy_from_slice(&(off as u32).to_le_bytes());
    m[5..7].copy_from_slice(&(d as u16).to_le_bytes());
    m[7..9].copy_from_slice(&v.c.to_le_bytes());
    m[9..11].copy_from_slice(&v.s.to_le_bytes());
    let mut len = call::SHOW_BYTES;
    if let Some(f) = fill {
        m[len] = crate::fill::WEEK_SPIRAL;
        m[len + 1..].copy_from_slice(&f.to_bytes());
        len = m.len();
    }
    let mut r = [0u8; 1];
    let n = ferros_sys::call(cap(link.grants, link.slot), &m[..len], &mut r);
    let status = if n == ferros_sys::ERR || n == 0 { call::REFUSED } else { r[0] };
    if status == call::OK {
        h.shown = Some((off, bytes));
        // The room back down once the display holds a square at its start and the room is more than four times what two squares of this size need: a circle pinched small gives its frames back, without a resize at every step of the pinch.
        if off == 0 && h.held > 8 * bytes {
            if let Some(n) = ferros_sys::square_size(cap(link.grants, link.square), 2 * bytes) {
                h.held = n;
            }
        }
    }
    Some(status)
}

/// The theme's colours a list may name, from the person's theme now (text, text2, plane, ring, lit).
pub fn theme() -> crate::square::Theme {
    let t = ferros_sys::theme::current();
    [t.text, t.text2, t.plane, t.ring, t.lit]
}

/// How long a fix is waited for before the claim is given up (WHY a deadline: indoors the chip has gone 300 s with no fix, GPS.md, and a puck's refresh must not hold the radio for that; LOCATION.md's 128 s).
pub const FIX_GIVE_UP_S: u64 = 1 << 7;

/// A GPS fix (latitude, longitude in radians, its error in metres) through the `gps` right in `gps_slot`: claimed, the driver's own doorbell held (its op 3 WATCH, answered as its fixes and messages move, about once a second while it tracks), its FIX read at each ring, released at the first valid fix or after `FIX_GIVE_UP_S`. None when refused (not granted, nobody present, GPS off) or nothing came.
pub fn gps_fix(grants: u64, gps_slot: u64) -> Option<(f64, f64, u32)> {
    gps_fix_or_last(grants, gps_slot, |_, _, _| {})
}

/// [`gps_fix`], and while no fix has come, the last fix the device has (the driver's op 5 LAST, 2026-12-29: this run's latest, else the one kept from an earlier run) handed to `last` once, as latitude and longitude in degrees and when that fix was (Eagle oscillations; 0 when the driver kept no time for it).
/// The owner, 2026-12-29: "Can we implement the network location and all that so we don't just fail to nothing for ... satellite and weather and tides and" "calendar"; and 2026-11-11: "tides, weather, etc. can just use last cached location". Indoors the chip gives no fix for hours, and a puck stowed fresh has no kept place of its own.
/// Asked once the driver answers FIX with no valid fix (it is past its replay then, and LAST answers); the wait for a live fix goes on after it.
pub fn gps_fix_or_last(grants: u64, gps_slot: u64, mut last: impl FnMut(f64, f64, i64)) -> Option<(f64, f64, u32)> {
    let mut last_asked = false;
    let proof = cap(grants, gps_slot);
    if !ferros_sys::claim::claim(ferros_sys::claim::GPS, proof) {
        return None;
    }
    let give_up = now() + FIX_GIVE_UP_S * freq();
    let mut seen = 0u32;
    let mut got = None;
    while now() < give_up {
        let mut f = [0u8; 33];
        let n = ferros_sys::call_live(proof, &[0], &mut f);
        if n != ferros_sys::ERR && n >= 33 && f[0] == 1 {
            let deg = |at: usize| i32::from_le_bytes(f[at..at + 4].try_into().unwrap()) as f64 / (1u64 << 23) as f64;
            let (lat, lon) = (deg(9), deg(13));
            got = Some((lat.to_radians(), lon.to_radians(), u32::from_le_bytes(f[21..25].try_into().unwrap())));
            break;
        }
        if n != ferros_sys::ERR && !last_asked {
            last_asked = true;
            let mut l = [0u8; 17];
            // WHY the length test: the reply is the driver's; one from before op 5 answers nothing of this shape, and then there is no last fix to hand on.
            if ferros_sys::call_live(proof, &[5], &mut l) == 17 && l[0] == 1 {
                let deg = |at: usize| i32::from_le_bytes(l[at..at + 4].try_into().unwrap()) as f64 / (1u64 << 23) as f64;
                last(deg(1), deg(5), i64::from_le_bytes(l[9..17].try_into().unwrap()));
            }
        }
        // The driver's doorbell (a driver still replaying its session answers ERR at once: a breath, then ask again, bounded by the give-up).
        let mut w = [0u8; 5];
        w[0] = 3;
        w[1..5].copy_from_slice(&seen.to_le_bytes());
        let mut r = [0u8; 4];
        let n = ferros_sys::call_live(proof, &w, &mut r);
        if n == 4 {
            seen = u32::from_le_bytes(r);
        } else {
            ferros_sys::sleep_until(now() + (freq() >> 3));
        }
    }
    ferros_sys::claim::release(ferros_sys::claim::GPS);
    got
}

/// The place a puck keeps: the coarse cell of its last fix (ferros_weather's grid, vsf's Morton-coded Dymaxion cell at `depth`, and its `place` document), never finer.
pub mod place {
    use ferros_weather::Cell;

    /// The domain key it is kept under.
    pub const KEY: &[u8] = b"place";

    /// Keep the cell in the puck's own domain (`domain` its slot's token), stamped now.
    pub fn keep(domain: u64, cell: Cell, when: i64) -> bool {
        let made = super::eagle_now().unwrap_or(when);
        ferros_weather::kept_build(cell, when, made).is_ok_and(|d| ferros_sys::store_set(domain, KEY, &d))
    }

    /// How old a kept place may grow, while the circle is shown, before a fresh fix is taken: 2^12 s, 68 minutes (LOCATION.md's "at most once an hour", the owner's "maybe we at least lock once an hour"). A deadline the place's own age sets, armed only when a fix is wanted and granted.
    pub const STALE_S: i64 = 1 << 12;

    /// How coarse a puck's place is: the depth of its cell (ferros_weather::grid, about 7087 km / 2^depth across): the person's choice (ferros_sys `PREF_PLACE`, Settings' GPS page), the default 10, some 6.9 km.
    pub fn depth() -> u8 {
        ferros_sys::place::depth()
    }
    const _: () = assert!(ferros_sys::place::DEFAULT == ferros_weather::grid::DEPTH_DEFAULT && ferros_sys::place::FINEST <= ferros_weather::grid::DEPTH_FINEST);

    /// The place now: its cell and when its fix was; the cell as its one word for the threads (ferros_weather::grid `Cell::word`, 0 none) beside its time.
    static CELL: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
    static WHEN: core::sync::atomic::AtomicI64 = core::sync::atomic::AtomicI64::new(0);

    fn set(cell: Cell, when: i64) {
        WHEN.store(when, core::sync::atomic::Ordering::Release);
        CELL.store(cell.word(), core::sync::atomic::Ordering::Release);
    }

    /// The place the puck has: its cell and when its fix was; None before any.
    pub fn current() -> Option<(Cell, i64)> {
        // No finer than the person's choice is now: a choice made coarser shows at the next read, with no fix.
        Cell::from_word(CELL.load(core::sync::atomic::Ordering::Acquire)).map(|c| (c.coarser(depth()), WHEN.load(core::sync::atomic::Ordering::Acquire)))
    }

    static mut PLACER_STACK: [u8; 1 << 14] = [0; 1 << 14];
    static mut PLACER: (u64, u64, Option<u64>) = (0, 0, None);

    extern "C" fn placer(_: u64) -> ! {
        let (grants, domain, gps) = unsafe { PLACER };
        let Some(gps) = gps else {
            loop {
                ferros_sys::sleep_until(u64::MAX);
            }
        };
        let mut seen = super::bell();
        loop {
            let v = super::view();
            // A cell coarser than the person's choice now is (the choice made finer since its fix) is as a stale one: a fresh fix at the choice. One finer than the choice is kept again at the choice, so the vault holds nothing finer.
            let fine_ok = match Cell::from_word(CELL.load(core::sync::atomic::Ordering::Acquire)) {
                Some(c) if c.depth() > depth() => {
                    let when = WHEN.load(core::sync::atomic::Ordering::Acquire);
                    set(c.coarser(depth()), when);
                    keep(domain, c.coarser(depth()), when);
                    true
                }
                Some(c) => c.depth() == depth(),
                None => false,
            };
            let age_ok = fine_ok && current().is_some_and(|(_, when)| super::eagle_now().is_some_and(|now| now - when < STALE_S * crate::OSC));
            if v.shown && !age_ok {
                // While no fix comes, the device's last fix is this puck's place when it has none, or an older one (`gps_fix_or_last`), kept at that fix's own time: the place is then as stale as it is, and the wait for a live fix goes on.
                let had = current().map(|(_, when)| when);
                let from_last = |lat: f64, lon: f64, when: i64| {
                    if had.is_none_or(|w| when > w) {
                        if let Some(cell) = Cell::of(lat, lon, depth()) {
                            set(cell, when);
                            keep(domain, cell, when);
                            super::ring();
                        }
                    }
                };
                if let Some((lat, lon, _err)) = super::gps_fix_or_last(grants, gps, from_last) {
                    if let (Some(cell), Some(now)) = (Cell::of(lat.to_degrees(), lon.to_degrees(), depth()), super::eagle_now()) {
                        set(cell, now);
                        keep(domain, cell, now);
                        super::ring();
                    }
                }
            }
            // Until the circle's view changes or the place grows stale; with no place yet and the circle hidden, until it is shown.
            // A place already stale (the circle hidden, or a fix that failed) arms no deadline: one in the past returns the wait at once, and the thread spun a core (2026-11-26: Tide and Compass each held an A715 busy with the screen off, 2 W on the Pro); the next view change asks again.
            let now = super::eagle_now();
            let deadline = current().filter(|_| fine_ok).map(|(_, when)| when + STALE_S * crate::OSC).filter(|&d| now.is_some_and(|t| d > t));
            seen = super::wait(seen, deadline);
        }
    }

    /// The place at start (the cell kept by the last run), and a thread that takes a fresh fix when the person granted GPS (`gps` the slot of that want), the circle is shown, and the kept one is older than `STALE_S`.
    pub fn start(grants: u64, domain: u64, gps: Option<u64>) {
        // The kept cell, no finer than the place is now to be (a coarser cell is a prefix, so no fix is needed to coarsen it; a finer one comes with the next fix).
        if let Some((cell, when)) = load(domain) {
            set(cell.coarser(depth()), when);
        }
        unsafe { PLACER = (grants, domain, gps) };
        if ferros_sys::thread_spawn(placer, unsafe { &mut *(&raw mut PLACER_STACK) }, 0) != 0 {
            ferros_sys::console(grants, b"puck: no place thread; the kept place only\n");
        }
    }

    /// The cell kept, if any, and when its fix was.
    pub fn load(domain: u64) -> Option<(Cell, i64)> {
        let mut b = [0u8; 1 << 9];
        let n = ferros_sys::store_get(domain, KEY, &mut b)?;
        // WHY: a place document is under 2^8 bytes; a longer value is no place of this puck's.
        if n > b.len() {
            return None;
        }
        ferros_weather::kept_parse(&b[..n]).ok()
    }
}
