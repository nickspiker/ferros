//! The compose on the GPU (docs/GPU-COMPOSE.md, step 2, 2026-11-21; the owner: "build the GPU path, whilst we are we can tweak and adjust"): whole frames of today's windows composed, presented and packed into a phase by a GPU job; on at every start since 2026-12-04 (owner: "GPU compose on by default, yes."), on husky and akita alike, op 86 ("GPU compose") the developer's override. With no GPU service at the display's start (after a jump: its GPU slots empty) the setup fails, said in a kept line: the windows' frames are then NEON's, as below the crossover, and the deck's are not drawn (`deck`: the deck has no CPU path; owner, 2026-12-10: "we should have zero CPU fallbacks for the deck. We know the hardware...").
//!
//! The display is a GPU client like any other (GPU-COMPOSE.md 1.2): its own block (slot 28, grown to 64 MiB), its own queue there, its kernel recorded on the host (gpu_kernel.rs, build.rs). The kernel stamps its calls on `gpu` with its view (the phases read-write, the windows it names read-only), so its GPU space maps nothing of anyone's it does not compose, and nothing writable but its block and the phases.
//! Two threads: the render thread composes (`compose`: one job a phase, waited for, so the phases' rules are NEON's: a phase is written only while it is neither on the glass nor armed); the GPU thread (`gpu_thread`) makes the calls (the block, the queue, the kernel, the view), so a call never holds the render thread.
//! The present stage is the kernel's last step since 2026-12-04 (present.rs, gpu_kernel.rs `present`): the windows and the front in g2t codes, each pixel's light by its white's table, the 3 by 3 (the ODT after the room's adaptation, or the ODT alone for an absolute window), the panel's code, the dither; its tables and matrices copied into the block when the present changes (`present_update`), no compile.
//! What step 2 leaves to NEON (`eligible`): blend modes, the screencap, a window whose surface the view does not name yet (named for the next frame), and anything while the GPU is not ready. Each of those windows' frames is published as before, so a window never waits on the GPU; the deck's frames are the GPU's alone (step 6, `deck`).

use crate::gpu_layout::*;
use crate::{bar_line, draw, edge_cols, edge_mask, front_order, hit, live_gen, q16, scale_q16, trans, under_pm, GlassRow, ABSOLUTE, BAKED, CLEAR, G2T16, MODE_MASK, OPAQUE, PIXELS, RINGS, SURFACES};
use core::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, AtomicU8, Ordering};
use ferros_sys::gpu::queue::{Job, Queue, S_DONE};
use ferros_sys::gpu::Cached;

/// The display's grants past init's (the kernel's, process.rs `build_from`): 27 use gpu, 28 its GPU block. Empty slots when no GPU service ran at its start (after a jump): then nothing here ever starts.
const S_GPU: u64 = 27;
const S_BLOCK: u64 = 28;

#[allow(dead_code)]
mod kernel {
    // The compose kernel's words and constants (build.rs, gpu_kernel.rs).
    include!(concat!(env!("OUT_DIR"), "/compose.rs"));
}

/// The switch (op 86): on from the start (owner, 2026-12-04: "GPU compose on by default, yes."); op 86 turns it off or on again.
static ON: AtomicBool = AtomicBool::new(true);
/// Where the GPU side stands: `NONE` not started, `READY` serving, `FAILED` (no GPU service, or it refused): the switch then does nothing until the display starts again.
/// Back to `NONE` from `READY` when the GPU service ended under the display (`service_ended`): the setup runs again against the service that took its place.
const NONE: u64 = 0;
const READY: u64 = 2;
const FAILED: u64 = 3;
static STATE: AtomicU64 = AtomicU64::new(NONE);
/// The GPU thread's doorbell.
static BELL: AtomicU64 = AtomicU64::new(0);
/// The windows' surfaces the view should name and does name: a nibble a surface slot, its generation (0 not named).
static VIEW_WANT: AtomicU64 = AtomicU64::new(0);
static VIEW_NAMED: AtomicU64 = AtomicU64::new(0);
/// The pucks' squares and the orbs' in the GPU's view (docs/PUCK-LAYERS.md "How the GPU reaches a kist's memory"; by id since 2026-12-29, squares carved as asked: no slots, so no table of sixteen).
/// `want`: the ids the view should name, in order, from each whole scene's circles the GPU composes and the orbs (`pucks_want`). `named`: the ids the last answered op 5 named. `mapped`: what the service said its tables hold then, each square's id, the count of its frames' changes the tables were made from, and its place (`ferros_sys::squares::Mapped`). `waits`: a square handed over under a count the tables are not made from yet (`puck_wait`): op 5 is sent again while one stands.
/// A deck job goes in thru the queue, no call, so it reads the tables the display's last op 5 made: a square is read only where `mapped` says they hold it, at the place `mapped` says.
struct Squares {
    want: crate::Kept<u64>,
    named: crate::Kept<u64>,
    mapped: crate::Kept<ferros_sys::squares::Mapped>,
    waits: crate::Kept<(u64, u32)>,
}
static mut SQUARES: Squares = Squares { want: crate::Kept::NEW, named: crate::Kept::NEW, mapped: crate::Kept::NEW, waits: crate::Kept::NEW };
static SQUARES_LOCK: AtomicBool = AtomicBool::new(false);
/// The room op 5's answer lands in, the GPU thread's alone: as long as the last answer was, grown when the service says an answer is longer.
static mut VIEW_REPLY: crate::Kept<u8> = crate::Kept::NEW;
/// Op 5's request and the ids it names, the GPU thread's alone: kept lists, since that thread has no heap of its own (the global one is the render thread's).
static mut VIEW_MSG: crate::Kept<u8> = crate::Kept::NEW;
static mut VIEW_IDS: crate::Kept<u64> = crate::Kept::NEW;

/// The squares' state, for the few words a caller reads or writes: the render thread and the GPU thread both come here, never for longer than a list's walk.
fn squares<R>(f: impl FnOnce(&mut Squares) -> R) -> R {
    while SQUARES_LOCK.compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
        core::hint::spin_loop();
    }
    // SAFETY: the lock is held; no other reference to the state lives.
    let r = f(unsafe { &mut *(&raw mut SQUARES) });
    SQUARES_LOCK.store(false, Ordering::Release);
    r
}

/// Whether count `a` is past count `b`: the counts wrap (u32), and two compared are never 2^31 apart (a square's `resizes`, ferros_squares).
fn past(a: u32, b: u32) -> bool {
    (a.wrapping_sub(b) as i32) > 0
}
/// The phases on the GPU (docs/GPU.md "GPU-cached buffers (2026-12-03)"): wanted GPU-cached (1, the default) or coherent (0, op 86's 6, the measure against it), and what the GPU service was last told (`UNSAID` before the first).
/// They qualify for the cached mapping because no CPU cache ever holds a line of them: the CPU maps them non-cacheable (the kernel's cachemap `DISPLAY_PHASES`), so NEON's writes, the check's reads and the glass console's spans all go to DRAM, and the GPU's land there at each job's end flush, before its `DONE`, where the panel's engine reads them.
/// Nothing else of the display's is declared cached: its block holds what the CPU writes and the GPU reads (the front layer, the tables, the kernels' words) and what the GPU writes and the CPU reads (the check), and the windows it composes are read by NEON too.
static PHASES_WANT: AtomicU64 = AtomicU64::new(1);
static PHASES_SAID: AtomicU64 = AtomicU64::new(UNSAID);
const UNSAID: u64 = 2;
/// The queue and the kernel's handle, made by the GPU thread before `STATE` says `READY` (Release), used by the render thread alone after it reads `READY` (Acquire).
struct Ctx {
    q: Queue,
    kernel: u32,
    /// The layered window's kernel (gpu_layers.rs, step 4), when it loaded.
    lkernel: Option<u32>,
    /// The deck's kernel (gpu_deck.rs, step 6), when it loaded; and the one with the pucks' circles (`record(true)`).
    dkernel: Option<u32>,
    dikernel: Option<u32>,
    /// The deck's kernel with the pucks' circles and their fills (gpu_deck.rs `fill`).
    dfkernel: Option<u32>,
    /// The hit map's view's kernel (gpu_view.rs), when it loaded.
    vkernel: Option<u32>,
    /// The keys' kernel (gpu_keys.rs), when it loaded (`keys`).
    kkernel: Option<u32>,
    /// The fade view's kernel (gpu_fade.rs), when it loaded.
    fkernel: Option<u32>,
    block: usize,
    /// The bake's generation whose tables lie in the block (`tables_update`).
    tables: u32,
    /// The present's generation whose tables and room's words lie in the block, and its sets' words as the kernels' uniforms, the room's and the absolute windows' (`present_update`, gpu_layout.rs `set_words`).
    present: u32,
    sets: [[u64; SET_SLOTS as usize]; 2],
}
static mut CTX: Option<Ctx> = None;
/// Frames composed here and their GPU µs, since the stats line last said them (`stats`).
static JOBS: AtomicU64 = AtomicU64::new(0);
static JOB_US: AtomicU64 = AtomicU64::new(0);
static ROUND_US: AtomicU64 = AtomicU64::new(0);
static NEON_FRAMES: AtomicU64 = AtomicU64::new(0);
/// Why a window's frame was left to the cores, each reason's count since the display started (`cores`): asked for by the owner, 2026-12-20 ("all be GPU composited after the boot progress circle rather than CPU, not sure why that's still giving us grief"), so a frame the GPU did not compose names its reason.
#[derive(Clone, Copy)]
enum Why {
    Off,
    Capture,
    Layered,
    Kind,
    View,
    Job,
}
static WHY: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];

/// The cause the last window frame asked was not composed for (`cores`), None once one was (`app_taken`). The render thread's alone.
static mut APP_HELD: Option<Held> = None;

/// The cause to tell the person on the glass while a window's frame is owed (main.rs, the notice; owner, 2026-12-22: "GPU off, no UI"): the last one asked was not composed, for a cause that does not end by itself (not the setup under way, not a surface being named).
pub fn app_untaken() -> Option<Held> {
    // SAFETY: the render thread's alone, as `cores`.
    unsafe { APP_HELD }.filter(|&c| c != Held::Starting && c != Held::View)
}

/// Whether the last window frame asked is owed (`cores`): the idle fill then asks again at once, not after its rest (main.rs).
pub fn app_owed() -> bool {
    // SAFETY: as `app_untaken`.
    unsafe { APP_HELD }.is_some()
}

/// A window's frame the GPU composed: nothing is owed for a cause any more.
fn app_taken() {
    // SAFETY: the render thread's alone, as `compose` is.
    unsafe { APP_HELD = None };
}

/// A window's frame the GPU did not compose, for `why`: counted, and said on the console the first time for each reason. Always false, as `compose` answers for such a frame.
/// Nothing composes it on the CPU (owner, 2026-12-22: "GPU off, no UI"): the caller keeps the frame owed, as a deck frame is (`deck_held`), and its cause is kept for the notice (`app_untaken`).
fn cores(why: Why) -> bool {
    NEON_FRAMES.fetch_add(1, Ordering::Relaxed);
    let held = match why {
        Why::Off if !ON.load(Ordering::Acquire) => Held::Off,
        Why::Off if STATE.load(Ordering::Acquire) == FAILED => Held::Failed,
        Why::Off => Held::Starting,
        Why::View => Held::View,
        Why::Job => Held::WindowJob,
        Why::Layered | Why::Kind => Held::WindowKernel,
        // A capture's frame is the cores' own, asked by the capture: nothing is owed for it.
        Why::Capture => return false,
    };
    // SAFETY: the render thread's alone, as `compose` is.
    unsafe { APP_HELD = Some(held) };
    if WHY[why as usize].fetch_add(1, Ordering::Relaxed) == 0 {
        let mut l = crate::Log { grants: unsafe { GRANTS }, buf: [0; 256], n: 0 };
        l.s(b"display: a window's frame was not composed (nothing is composed on the CPU: the glass keeps what it shows and the frame is owed): ");
        l.s(match why {
            Why::Off => &b"the GPU compose is off or not ready"[..],
            Why::Capture => b"a capture is being taken",
            Why::Layered => b"a layered window the GPU is not ready for (its view, its kernel, a failed job)",
            Why::Kind => b"a window of a format the kernel does not read",
            Why::View => b"a window's surface is not in the GPU's view yet (asked for)",
            Why::Job => b"a GPU job did not end done",
        });
        l.s(b" (said once a reason)\n");
        l.flush();
    }
    false
}
/// The render thread's own time a GPU-composed frame (from the frame's start to its last submit, the front layer's making in it, then the hit map's rows: everything but the sleep on the jobs), µs summed, and the frames.
static CPU_US: AtomicU64 = AtomicU64::new(0);
static GPU_FRAMES: AtomicU64 = AtomicU64::new(0);
static mut STACK: [u8; 1 << 14] = [0; 1 << 14];
static mut GRANTS: u64 = 0;

fn ring() {
    BELL.fetch_add(1, Ordering::Release);
    ferros_sys::wake(&BELL, 1);
}

/// The GPU thread started (the render thread's start, `main.rs`).
pub fn start(grants: u64) {
    unsafe { GRANTS = grants };
    ferros_sys::thread_spawn(gpu_thread, unsafe { &mut *(&raw mut STACK) }, grants);
}

/// The circles' sampler's filter nearest (one texel a pixel) and not linear (four): preference 9, the mark "Bilinear circle filter" on the Appearance page (`ferros_sys::PREF_FILTER`; owner, 2026-12-13: "in dev options allow for single/nearest vs quad/bilinear"). Read at each job, so the mark takes at the next frame.
fn nearest() -> bool {
    ferros_sys::pref(ferros_sys::PREF_FILTER) == 1
}
/// What a deck job leaves out, a measure (op 86's 64 to 127).
static SKIP: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
/// Every job with circles runs the fills' kernel, filled circle or none (op 86's 10; 11 ends it): a measure of what that kernel costs a pixel that works no fill out.
static FILLS_ALWAYS: AtomicBool = AtomicBool::new(false);
/// The side of the deck's tiles now, log 2 (gpu_layout.rs `TILE_LOG2`; op 86 sets it, a measure).
static TILE_NOW: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(TILE_LOG2);

/// Op 86 `gpu compose [what u8: 0 off, 1 on, 2 toggle, 3 ask]` → [0][on u8][state u8: 0 not started, 2 ready, 3 failed].
pub fn op(what: u8) -> [u8; 3] {
    // 7, 8, 9: the deck's tiles 32, 64 (the start's) or 128 pixels a side from the next job on (owner, 2026-12-13: "do we try 32x32 and 128x128 and bench it?"); the once-a-second line says the side with the whole frames' numbers (`deck_stats`).
    if (7..=9).contains(&what) {
        TILE_NOW.store(TILE_LOG2_LEAST + (what - 7) as u32, Ordering::Release);
    }
    // 10, 11: the fills' kernel for every job with circles, or only where a filled circle reaches (the start's), from the next job on (komodo, 2026-12-23: whole frames about 7.0 ms on the GPU with it and 6.0 ms with the circles' kernel, on different scenes; this says it for one scene). A measure, until the display starts again.
    if what == 10 || what == 11 {
        FILLS_ALWAYS.store(what == 10, Ordering::Release);
    }
    // 64 to 127: what a deck job leaves out, to say what a pixel's time is made of (the Pro, 2026-12-13: a whole glass's job about 7 ms at every tile side, and 5.5 ms with the first four out): bit 0 the wallpaper's read, bit 1 the canvas's, bit 2 the front's (every pixel as `PASS`: no bars, no glass edge), bit 3 the present (the glass shows nonsense), bit 4 the circles' walk, bit 5 the glows'. 64 is all of it again. A measure, until the display starts again.
    if (64..128).contains(&what) {
        SKIP.store((what & 63) as u32, Ordering::Release);
    }
    // 5 the phases GPU-cached (the default), 6 coherent (a measure): told to the GPU service by the GPU thread once it is ready.
    if what == 5 || what == 6 {
        PHASES_WANT.store((what == 5) as u64, Ordering::Release);
        ring();
    }
    let was = ON.load(Ordering::Acquire);
    let on = match what {
        0 => false,
        1 => true,
        2 => !was,
        _ => was,
    };
    if on != was {
        ON.store(on, Ordering::Release);
        if !on {
            // Off: the view named empty, so every window's surface may go back to the pool as its owner gives it, and every puck's frames as it drops them.
            VIEW_WANT.store(0, Ordering::Release);
            squares(|q| q.want.clear());
        }
        ring();
    }
    [0, on as u8, STATE.load(Ordering::Acquire) as u8]
}

/// The windows changed (main.rs `wins_mirror`): a surface the view names whose window is gone or whose owner ended is named no more, so the kernel can give its frames back.
/// And every window in the table is named, one kept behind too (owner, 2026-12-22, of the keyboard's first frame over an app going to the cores: "Go for it"): until then a surface was asked for at the first frame that composed it, which NEON then drew, so a keyboard coming up (its window held behind until someone wants it, main.rs `keys_follow`) cost one frame on the cores and took a standing permission card down with it. A window is named from its first show on, so only that first show's frame can still find it unnamed.
pub fn windows_changed() {
    let named = VIEW_NAMED.load(Ordering::Acquire);
    let mut want = live_of(named);
    // Off, the view stays empty (`op`).
    if ON.load(Ordering::Acquire) {
        // SAFETY: the windows' table is the render thread's, which is the caller.
        for (k, w) in unsafe { (*(&raw const crate::WINS)).iter().enumerate() } {
            let g = live_gen(k) as u64;
            if w.is_some_and(|w| w.generation as u64 == g) && g != 0 {
                want = want & !(15 << (4 * k)) | g << (4 * k);
            }
        }
    }
    if want != VIEW_WANT.load(Ordering::Acquire) && want != named {
        VIEW_WANT.store(want, Ordering::Release);
        ring();
    }
}

/// The squares the GPU composes (puck.rs `scene_end`, `orbs_want`): their ids, in any order; the GPU thread names them when they differ from what the view names.
pub fn pucks_want(ids: &[u64]) {
    let changed = squares(|q| {
        // Sorted and each once, in this pass's scratch (the render thread's heap), then kept.
        let mut ids = ids.to_vec();
        ids.sort_unstable();
        ids.dedup();
        let changed = q.want[..] != ids[..];
        q.want.set(&ids);
        changed
    });
    if changed {
        ring();
    }
}

/// How many squares the view names and how many the service said its tables hold (a console line's).
pub fn pucks_named() -> (usize, usize) {
    squares(|q| (q.named.len(), q.mapped.len()))
}

/// Whether the view names square `id` and the service's tables hold it, so a job may read it.
pub fn puck_named(id: u64) -> bool {
    squares(|q| q.named.contains(&id) && q.mapped.iter().any(|m| m.id == id))
}

/// Where the GPU reads square `id` (its place's start, the porch first), as the service's tables hold it now; None while they hold none of it.
/// The place is the answer's own, not the kernel's list's: a square the kernel moved since lies at its old place in these tables until the next op 5 (docs/PUCK-LAYERS.md).
pub fn puck_place(id: u64) -> Option<u64> {
    squares(|q| q.mapped.iter().find(|m| m.id == id).map(|m| m.gpu_va()))
}

/// Whether a square handed over under count `c` lies in frames the GPU's tables map: they were made from a stamp no older than it. A change after the square was handed over leaves it whole: growing appends frames, a move keeps its bytes, and a square shrinks only past the one its holder was last answered for (ferros_puck rt.rs `show_filled`).
pub fn puck_stamped(id: u64, c: u32) -> bool {
    squares(|q| q.mapped.iter().any(|m| m.id == id && !past(c, m.resizes)))
}

/// A square handed over under count `c` waits for tables made from a stamp that carries it (puck.rs `due`): op 5 sent again, so the kernel stamps the square's frames as they are now.
pub fn puck_wait(id: u64, c: u32) {
    let new = squares(|q| match q.waits.iter_mut().find(|w| w.0 == id) {
        Some(w) if w.1 == c => false,
        Some(w) => {
            w.1 = c;
            true
        }
        None => {
            q.waits.push((id, c));
            true
        }
    });
    if new {
        ring();
    }
}

/// The nibbles of `set` whose surface is still live under the same generation.
fn live_of(set: u64) -> u64 {
    let mut out = 0;
    for j in 0..SURFACES {
        let g = (set >> (4 * j)) & 15;
        if g != 0 && live_gen(j) as u64 == g {
            out |= g << (4 * j);
        }
    }
    out
}

extern "C" fn gpu_thread(grants: u64) -> ! {
    let mut seen = 0;
    loop {
        if ON.load(Ordering::Acquire) && STATE.load(Ordering::Acquire) == NONE {
            // What the service was told is forgotten with the service (`service_ended`: a new one holds no view, no puck's frames and no word on the phases), so each is told again once the setup is done; at the display's start these are their first values already.
            // Here and not where the end is seen: this thread is the one writer of what was named, and a view it was naming as the service ended is stored before it comes round to this.
            VIEW_NAMED.store(0, Ordering::Release);
            squares(|q| {
                q.named.clear();
                q.mapped.clear();
            });
            PHASES_SAID.store(UNSAID, Ordering::Release);
            let ok = setup(grants);
            STATE.store(if ok { READY } else { FAILED }, Ordering::Release);
            // Ready: the deck drawn again, so the frames held until now go out (main.rs `publish10x4`: none is composed before this) and its pucks' circles go to the GPU (puck.rs `arrow`). Failed: `setup` kept its line, and no deck frame is ever composed.
            if ok {
                crate::puck::redraw(0);
            }
        }
        if STATE.load(Ordering::Acquire) == READY {
            let want = VIEW_WANT.load(Ordering::Acquire);
            // The squares wanted, and whether one waits on tables made from a newer stamp (`puck_wait`): op 5 again. A wait whose square the tables hold at its count or past it is done, and goes.
            // SAFETY: this thread's alone.
            let (pwant, msg) = unsafe { (&mut *(&raw mut VIEW_IDS), &mut *(&raw mut VIEW_MSG)) };
            let (renamed, short) = squares(|q| {
                let Squares { mapped, waits, want, named } = q;
                waits.retain_mut(|w| !mapped.iter().any(|m| m.id == w.0 && !past(w.1, m.resizes)));
                pwant.set(want);
                (want[..] != named[..], !waits.is_empty())
            });
            if want != VIEW_NAMED.load(Ordering::Acquire) || renamed || short {
                // [5][1][n][n × (surface slot, generation)], then the squares' ids (ferros_sys::gpu `Queue::view_squares`, whose form this is; the queue is the render thread's, so the bytes are laid here).
                msg.clear();
                msg.resize(3 + 2 * SURFACES, 0);
                let mut n = 0;
                for j in 0..SURFACES {
                    let g = (want >> (4 * j)) & 15;
                    if g != 0 {
                        msg[3 + 2 * n] = j as u8;
                        msg[4 + 2 * n] = g as u8;
                        n += 1;
                    }
                }
                msg[..3].copy_from_slice(&[5, 1, n as u8]);
                let head = 3 + 2 * n;
                msg.truncate(head);
                msg.resize(head + ferros_sys::squares::wanted_bytes(pwant.len()), 0);
                ferros_sys::squares::wanted_put(pwant, &mut msg[head..]);
                // [0][camera], then every square the tables now map (`squares::mapped_write`), as long as there are squares: the reply's room grows to what the service says it needs, and the call is made again (another stamp, which is fine).
                let reply = unsafe { &mut *(&raw mut VIEW_REPLY) };
                if reply.len() < 2 {
                    reply.resize(2 + 4 + ferros_sys::squares::Mapped::BYTES * pwant.len(), 1);
                }
                let mut got = ferros_sys::svc(ferros_sys::nr::CALL, ferros_sys::cap(grants, S_GPU), ferros_sys::off(msg.as_ptr()), msg.len() as u64, ferros_sys::off(reply.as_mut_ptr()), reply.len() as u64 | ferros_sys::CALL_LIVE | ferros_sys::CALL_LONG);
                while let Some(whole) = ferros_sys::too_long(got) {
                    reply.resize(whole, 1);
                    got = ferros_sys::svc(ferros_sys::nr::CALL, ferros_sys::cap(grants, S_GPU), ferros_sys::off(msg.as_ptr()), msg.len() as u64, ferros_sys::off(reply.as_mut_ptr()), reply.len() as u64 | ferros_sys::CALL_LIVE | ferros_sys::CALL_LONG);
                }
                // WHY the length test: the reply is the service's, and one cut short is no answer.
                let answer = (got != ferros_sys::ERR && got >= 2 && got as usize <= reply.len() && reply[0] == 0).then(|| ferros_sys::squares::mapped_read(&reply[2..got as usize])).flatten();
                if let Some((mapped, _)) = answer {
                    // A wait for a square the answer does not hold at all (its holder ended, or holds no frame) is dropped: puck.rs asks again while its square still waits.
                    let newly = squares(|q| {
                        let newly = q.named[..] != pwant[..];
                        q.named.set(pwant);
                        q.mapped.clear();
                        q.mapped.extend(mapped);
                        let Squares { mapped, waits, .. } = q;
                        waits.retain_mut(|w| mapped.iter().any(|m| m.id == w.0));
                        newly
                    });
                    VIEW_NAMED.store(want, Ordering::Release);
                    // A window's frame owed for its surface's naming (`compose`, `Held::View`) is asked again by the pass this starts.
                    crate::ring_bell();
                    // A puck's square newly named: the deck drawn again, so its circle goes to the GPU (puck.rs `arrow`).
                    if newly {
                        crate::puck::redraw(1);
                    }
                    // A square held for its stamp (puck.rs `due`) is taken at the next pass, and a circle left on its icon for want of one (`arrow`) goes to the GPU at the next scene.
                    // The pass that follows takes the held square, and the deck is drawn again only when a circle stands on its icon for want of this stamp (`puck::stamped`).
                    if short {
                        crate::puck::stamped();
                    }
                } else {
                    let mut l = crate::Log { grants, buf: [0; 256], n: 0 };
                    l.s(b"display: the GPU service refused the view\n");
                    l.flush();
                }
                // Asked again at once if it changed meanwhile.
                continue;
            }
            let want = PHASES_WANT.load(Ordering::Acquire);
            if want != PHASES_SAID.load(Ordering::Acquire) {
                let ok = ferros_sys::gpu::cached(ferros_sys::cap(grants, S_GPU), &Cached { phases: want == 1, ..Cached::COHERENT });
                let mut l = crate::Log { grants, buf: [0; 256], n: 0 };
                l.s(match (ok, want == 1) {
                    (true, true) => b"display: the phases GPU-cached on the GPU\n",
                    (true, false) => b"display: the phases coherent on the GPU\n",
                    // A service from before op 8 refuses it: everything it maps stays coherent, as before.
                    (false, _) => b"display: the GPU service kept the phases as they were (no op 8)\n",
                });
                l.flush();
                // Said either way, so a refusal is not asked again until op 86 changes what is wanted.
                PHASES_SAID.store(want, Ordering::Release);
                continue;
            }
        }
        let b = BELL.load(Ordering::Acquire);
        if b == seen {
            ferros_sys::wait(&BELL, b, 0);
        }
        seen = b;
    }
}

/// Whether the display's queue ended because the GPU service did: the kernel's mark on the queue's `DONE` (ferros_gpuq `E_SERVICE`), set at the service's end, restarted or dead. If so the GPU side is given up for a new setup, and the caller's frame is not composed.
/// Why not the queue opened again, as after a job's own failure: the service that takes the old one's place opens the queue when asked and holds nothing else of the display's, no kernel, no view of the windows or the pucks, no word on the phases, so every job after names a kernel it never loaded (the Pro, 2026-12-10, boot b81: a GPU service restarted alone, "A#0 of A#4 jobs submitted", "the queue opened again: yes", and nothing shown from then on while the map went on taking the owner's taps; owner, 2026-12-11, to the setup run again: "yes").
/// `STATE` goes back to `NONE` and the GPU thread runs `setup` whole against the new service, then draws the deck again. The setup's calls wait for a service that is being started again, on that thread, with no timer; with no service and none being started they are answered ERR at once (docs/GPU.md "No service, no wait"), the setup fails and the glass is told (`untaken`).
/// One kept line here, for every caller; the deck's own lines count the frames held and say when the GPU takes one again (`deck_held`, `deck_taken`).
/// The render thread's alone, and the last thing it does with `c`: once `STATE` says `NONE` the GPU thread may write `CTX`, and this thread reads it again only after `READY`.
fn service_ended(c: &Ctx) -> bool {
    if c.q.ended() != ferros_sys::gpu::queue::E_SERVICE {
        return false;
    }
    ferros_sys::console_flash(unsafe { GRANTS }, b"display: the GPU service ended under the display (the kernel's mark on its queue): its GPU side is set up again from the start\n");
    // As at the display's start: no deck frame taken from this service yet, so a setup that fails now is told on the glass as a first one is (`untaken`).
    // SAFETY: the render thread's alone, as `deck_held`.
    unsafe { TAKEN = false };
    STATE.store(NONE, Ordering::Release);
    ring();
    true
}

/// The block grown to 64 MiB, the kernel's words and the thresholds written into it, the queue opened, the kernel loaded. False with no GPU service (empty slots) or a refusal, said on the console.
fn setup(grants: u64) -> bool {
    SETUPS.fetch_add(1, Ordering::AcqRel);
    let (gcap, bcap) = (ferros_sys::cap(grants, S_GPU), ferros_sys::cap(grants, S_BLOCK));
    let mut l = crate::Log { grants, buf: [0; 256], n: 0 };
    let base = ferros_sys::dma(bcap);
    let log2 = BLOCK_LOG2_NOW.load(Ordering::Acquire);
    if base == ferros_sys::ERR || base == 0 || ferros_sys::gpu_block_ask(bcap, log2).is_none() {
        l.s(b"display: GPU compose: no GPU block (no GPU service at the display's start, or the pool too full)\n");
        l.flush_flash();
        return false;
    }
    let base = ferros_sys::dma(bcap) as usize;
    // SAFETY: the block is this process's for its life, mapped at `base`, 2^log2 bytes (grown above); each buffer lies inside it (gpu_layout.rs).
    unsafe {
        let words = core::slice::from_raw_parts_mut((base + K_AT) as *mut u64, kernel::WORDS.len());
        words.copy_from_slice(kernel::WORDS);
        let blue = core::slice::from_raw_parts_mut((base + BLUE_AT) as *mut u8, 256);
        for y in 0..16 {
            blue[16 * y..16 * y + 16].copy_from_slice(&crate::neon::BLUE[y]);
        }
        ferros_sys::gpu::wrote(blue.as_ptr(), blue.len());
    }
    let q = match Queue::open(gcap, bcap, Q_AT, Q_DEPTH_LOG2) {
        Ok(q) => q,
        Err(e) => {
            l.s(b"display: GPU compose: the queue did not open (G#");
            l.hex(e);
            l.s(b")\n");
            l.flush_flash();
            return false;
        }
    };
    let preload = ferros_sys::gpu::PRELOAD_X | if kernel::REGS64 { ferros_sys::gpu::PRELOAD_REGS64 } else { 0 };
    let Some(k) = q.kernel(K_AT, kernel::WORDS.len(), preload) else {
        l.s(b"display: GPU compose: the kernel was not loaded\n");
        l.flush_flash();
        return false;
    };
    // The layered kernel: its words after the step 2 kernel's, its workgroup's storage in the block (`SHARED_AT`).
    unsafe { core::slice::from_raw_parts_mut((base + L_AT) as *mut u64, kernel::L_WORDS.len()).copy_from_slice(kernel::L_WORDS) };
    let lpre = ferros_sys::gpu::PRELOAD_X | if kernel::L_REGS64 { ferros_sys::gpu::PRELOAD_REGS64 } else { 0 };
    let lk = q.kernel_group(L_AT, kernel::L_WORDS.len(), lpre, kernel::L_WG_LOG2 as u8, kernel::L_SHARED.trailing_zeros() as u8, SHARED_AT, SHARED_ROOM_LOG2).map(|x| x.0);
    if lk.is_none() {
        l.s(b"display: GPU compose: the layered kernel was not loaded (a layered window's frame is owed and the notice says why)\n");
    }
    // The deck's kernel: its words in its own room (`D_AT`).
    unsafe { core::slice::from_raw_parts_mut((base + D_AT) as *mut u64, kernel::D_WORDS.len()).copy_from_slice(kernel::D_WORDS) };
    let dpre = ferros_sys::gpu::PRELOAD_X | if kernel::D_REGS64 { ferros_sys::gpu::PRELOAD_REGS64 } else { 0 };
    let dk = q.kernel(D_AT, kernel::D_WORDS.len(), dpre);
    if dk.is_none() {
        // Kept: no deck frame is composed for this display's life (`deck_held`), and a production device keeps no console.
        l.s(b"display: GPU compose: the deck's kernel was not loaded: the deck is not drawn\n");
        l.flush_flash();
    }
    // The deck's kernel with the pucks' circles: its words in the second half of the deck's room (`DI_AT`).
    unsafe { core::slice::from_raw_parts_mut((base + DI_AT) as *mut u64, kernel::DI_WORDS.len()).copy_from_slice(kernel::DI_WORDS) };
    let dipre = ferros_sys::gpu::PRELOAD_X | if kernel::DI_REGS64 { ferros_sys::gpu::PRELOAD_REGS64 } else { 0 };
    let dik = q.kernel(DI_AT, kernel::DI_WORDS.len(), dipre);
    if dik.is_none() {
        l.s(b"display: GPU compose: the deck's kernel with the pucks' circles was not loaded (the pucks' circles show their icons)\n");
    }
    // The deck's kernel with the circles and their fills: its words in the room past the other two (`DF_AT`).
    unsafe { core::slice::from_raw_parts_mut((base + DF_AT) as *mut u64, kernel::DF_WORDS.len()).copy_from_slice(kernel::DF_WORDS) };
    let dfpre = ferros_sys::gpu::PRELOAD_X | if kernel::DF_REGS64 { ferros_sys::gpu::PRELOAD_REGS64 } else { 0 };
    let dfk = q.kernel(DF_AT, kernel::DF_WORDS.len(), dfpre);
    if dfk.is_none() {
        // Kept: a circle with a fill shows its icon from then on (puck.rs `arrow`), and a production device keeps no console to say why.
        l.s(b"display: GPU compose: the deck's kernel with the pucks' fills was not loaded (a circle with a fill shows its icon)\n");
        l.flush_flash();
    }
    // The fade view's kernel: its words in the second half of the compose kernel's room (`FADE_AT`).
    unsafe { core::slice::from_raw_parts_mut((base + crate::gpu_layout::FADE_AT) as *mut u64, kernel::FADE_WORDS.len()).copy_from_slice(kernel::FADE_WORDS) };
    let fpre = ferros_sys::gpu::PRELOAD_X | if kernel::FADE_REGS64 { ferros_sys::gpu::PRELOAD_REGS64 } else { 0 };
    let fk = q.kernel(crate::gpu_layout::FADE_AT, kernel::FADE_WORDS.len(), fpre);
    if fk.is_none() {
        l.s(b"display: GPU compose: the fade view's kernel was not loaded (the fade view darkens nothing)\n");
    }
    // The hit map's view's kernel: its words in the last quarter of the compose kernel's room (`VIEW_AT`).
    unsafe { core::slice::from_raw_parts_mut((base + crate::gpu_layout::VIEW_AT) as *mut u64, kernel::VIEW_WORDS.len()).copy_from_slice(kernel::VIEW_WORDS) };
    let vpre = ferros_sys::gpu::PRELOAD_X | if kernel::VIEW_REGS64 { ferros_sys::gpu::PRELOAD_REGS64 } else { 0 };
    let vk = q.kernel(crate::gpu_layout::VIEW_AT, kernel::VIEW_WORDS.len(), vpre);
    if vk.is_none() {
        l.s(b"display: GPU compose: the hit map's view's kernel was not loaded (the view's phase is not painted)\n");
    }
    // The keys' kernel (gpu_keys.rs; docs/GPU.md "The keys"): its words in their own room (`KEYS_K_AT`), and the face's page with its texture in the block where the display's start made room for them (keys.rs `load`).
    unsafe { core::slice::from_raw_parts_mut((base + crate::gpu_layout::KEYS_K_AT) as *mut u64, kernel::KEYS_WORDS.len()).copy_from_slice(kernel::KEYS_WORDS) };
    let kpre = ferros_sys::gpu::PRELOAD_X | if kernel::KEYS_REGS64 { ferros_sys::gpu::PRELOAD_REGS64 } else { 0 };
    let kk = match unsafe { *(&raw const KEYS) } {
        Some(kl) => {
            // SAFETY: the block was grown to hold the keys' tables (`block_early`, the same layout), this thread its one writer here, no job in flight before the first.
            unsafe { crate::keys::load(base, ferros_sys::gpu::ARENA_VA, &kl) };
            q.kernel(crate::gpu_layout::KEYS_K_AT, kernel::KEYS_WORDS.len(), kpre)
        }
        None => None,
    };
    l.s(if kk.is_some() { b"display: GPU compose: the keys' kernel loaded, A#" as &[u8] } else { b"display: GPU compose: the keys' kernel was not loaded, A#" });
    l.dec(kernel::KEYS_WORDS.len() as u64);
    l.s(b" words; its face's page A#");
    l.dec(crate::keys::PAGE_ROWS as u64);
    l.s(b" rows, A#");
    l.dec(crate::keys::GLYPHS.len() as u64);
    l.s(b" glyphs\n");
    l.flush();
    unsafe { *(&raw mut CTX) = Some(Ctx { q, kernel: k, kkernel: kk, lkernel: lk, dkernel: dk, dikernel: dik, dfkernel: dfk, fkernel: fk, vkernel: vk, block: base, tables: u32::MAX, present: u32::MAX, sets: [[0; SET_SLOTS as usize]; 2] }) };
    l.s(b"display: GPU compose ready: block A#");
    l.dec(1 << (log2 - 20));
    l.s(b" MiB, kernel A#");
    l.dec(kernel::WORDS.len() as u64);
    l.s(b" words\n");
    l.flush();
    true
}

/// The fade view's step (hit.rs `fade_on_layer`; gpu_fade.rs): every channel of every word of phase `k` down a step, held at zero, by one job over the phase, waited for. The render thread's, with no other job in flight. Its GPU time in microseconds; None where the GPU side is not up, the kernel did not load or the job did not end well (the phase is then as it was: the view darkens nothing, and there is no CPU step behind it).
pub fn fade(k: usize, width: usize, height: usize) -> Option<u64> {
    if STATE.load(Ordering::Acquire) != READY {
        return None;
    }
    let c = unsafe { (*(&raw mut CTX)).as_mut() }?;
    let fk = c.fkernel?;
    use crate::gpu_layout::fade as fs;
    let n = width * height;
    let mut u = [0u64; 64];
    u[fs::PHASE as usize] = ferros_sys::gpu::PHASES_VA + (k << 24) as u64;
    u[fs::COUNT as usize] = n as u64;
    let nu = fs::RESERVED as usize + kernel::FADE_CONSTS.len();
    u[fs::RESERVED as usize..nu].copy_from_slice(kernel::FADE_CONSTS);
    // Sixteen invocations a group: the groups that hold every word, the last one's spare invocations doing nothing (the kernel's compare).
    let j = c.q.submit_tabled(&Job { kernel: fk, groups: ((n as u32 + 15) >> 4, 1), uniforms: &u[..nu] }, None)?;
    let e = c.q.wait(j);
    if e.status != S_DONE {
        // As a deck job's that did not end well: the queue opened again, so the next job is not behind this one.
        if !service_ended(c) {
            c.q.reopen();
        }
        return None;
    }
    Some(e.gpu_ticks().unwrap_or(0) * 1_000_000 / ferros_sys::freq())
}

/// The hit map's development view painted (hit.rs `on_layer`; gpu_view.rs): every word of phase `k` the colour of the hit map's word there in the palette `seed`, masked to the channels `mask` (main.rs `word_mask`), by one job over the phase, waited for. The render thread's, with no other job in flight. Its GPU time in microseconds; None where the GPU side is not up, the map is not in the block, the kernel did not load or the job did not end well (the phase is then as it was, and there is no CPU paint behind it).
pub fn view(k: usize, map: usize, seed: u32, mask: u32, width: usize, height: usize) -> Option<u64> {
    if STATE.load(Ordering::Acquire) != READY {
        return None;
    }
    let c = unsafe { (*(&raw mut CTX)).as_mut() }?;
    let vk = c.vkernel?;
    let d = unsafe { *(&raw const DECK) }?;
    let n = width * height;
    // WHY the test: the GPU reads the map at its address in the display's block, and a map anywhere else (the heap's, with no block at the start) has none.
    if map < c.block || map + n * 4 > c.block + (1 << d.log2) {
        return None;
    }
    // The map is said here, where a job is about to read it, and nowhere it is written (hit.rs `alloc` names it apart).
    ferros_sys::gpu::wrote(map as *const u8, n * 4);
    use crate::gpu_layout::view as vs;
    let mut u = [0u64; 64];
    u[vs::PHASE as usize] = ferros_sys::gpu::PHASES_VA + (k << 24) as u64;
    u[vs::COUNT as usize] = n as u64;
    u[vs::MAP as usize] = ferros_sys::gpu::ARENA_VA + (map - c.block) as u64;
    u[vs::SEED as usize] = seed.rotate_left(16) as u64 | (mask as u64) << 32;
    let nu = vs::RESERVED as usize + kernel::VIEW_CONSTS.len();
    u[vs::RESERVED as usize..nu].copy_from_slice(kernel::VIEW_CONSTS);
    // Sixteen invocations a group: the groups that hold every word, the last one's spare invocations doing nothing (the kernel's compare).
    let j = c.q.submit_tabled(&Job { kernel: vk, groups: ((n as u32 + 15) >> 4, 1), uniforms: &u[..nu] }, None)?;
    let e = c.q.wait(j);
    if e.status != S_DONE {
        // As a deck job's that did not end well: the queue opened again, so the next job is not behind this one.
        if !service_ended(c) {
            c.q.reopen();
        }
        return None;
    }
    Some(e.gpu_ticks().unwrap_or(0) * 1_000_000 / ferros_sys::freq())
}

/// What an entry of the windows' table is.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// An app's window, its pixels a surface.
    Window,
    /// The permission card's layer (main.rs `CARD`).
    Card,
    /// The keys' layer (main.rs `GKEYS`).
    Keys,
    /// A layered window's pixel layer (layered.rs `Pix`), its pixels a surface.
    Layer,
    /// A layered window's noise inside its clip (the noise's layer, written by `noise_job`); `slot` is then the window, not a surface.
    Noise,
    /// A layered window past its layers and its noise: black, opaque (layered.rs `row`).
    Black,
}

/// A window as a job reads it.
#[derive(Clone, Copy)]
struct Wn {
    slot: usize,
    rect: draw::Rect,
    ring: crate::Ring,
    opaque: bool,
    /// Its colour absolute (ferros_sys `window::ABSOLUTE`): the present's absolute set.
    absolute: bool,
    /// fluor's G2t16 (α and darkness), taken as α less each darkness; else g2t codes (`BAKED`).
    g2t: bool,
    /// Working values (ferros_sys `window::WORKING`), each channel read thru the table at `W_BAKE_AT`.
    working: bool,
    /// The permission card's layer and not a window: where its pixel 0 lies in the block (canvas pixels, a screen of them); `slot` is then no surface.
    card: Option<usize>,
    /// What the entry is: a window, or which layer (`card` then names that layer's place).
    kind: Kind,
    /// Its pixels are the panel's own codes (ferros_sys `window::PANEL`, Cal's sweep): past the present where nothing stands in front.
    panel: bool,
}

impl Wn {
    /// Its entry in the windows' table (gpu_layout.rs `win::*`): its pixel 0 as a u64 index from its base, the surfaces' for a window (surface `slot`'s pixels past its porch) or the block's for a layer of the display's own.
    fn entry(&self) -> [u32; WIN_WORDS] {
        let mut e = [0u32; WIN_WORDS];
        e[win::PIXEL0 as usize] = match self.card {
            Some(at) => (at / 8) as u32,
            None => ((self.slot * ferros_sys::SURFACE_BYTES + crate::PORCH) / 8) as u32,
        };
        e[win::FLAGS as usize] = self.opaque as u32 | (self.absolute as u32) << 1 | (self.g2t as u32) << 2 | (self.working as u32) << 3 | ((self.kind == Kind::Card || self.kind == Kind::Keys) as u32) << 4 | (self.card.is_some() as u32) << 5 | (self.panel as u32) << 6 | ((self.kind == Kind::Black) as u32) << 7 | ((self.kind == Kind::Layer) as u32) << 8;
        e[win::RECT0 as usize] = self.rect.x0 as u32 | (self.rect.y0 as u32) << 16;
        e[win::RECT1 as usize] = self.rect.x1 as u32 | (self.rect.y1 as u32) << 16;
        e[win::RING0 as usize] = self.ring.x0 as u32 | (self.ring.x1 as u32) << 16;
        e[win::RING1 as usize] = self.ring.y0 as u32 | (self.ring.y1 as u32) << 16;
        e[win::ORIGIN as usize] = self.ring.o as u32;
        e
    }
}

/// The most entries a frame's table holds: every surface a window, each a layered one of `layered::PIX` pixel layers, its noise and its black, and the display's two layers (the card's, the keys').
const TABLE_MOST: usize = SURFACES * (crate::layered::PIX + 2) + 2;
// The table's room in the block holds them all, and the kernel's walk counts them exactly (its counter an f32, to 2^24).
// An entry's pixels are reached by 32 bits of arithmetic on its base's low word (valhall's loads; the page's shader works an address out the same way): the surfaces' base's low word is 0, so every surface must lie within 2^32 bytes of it, and the block's is `ARENA_VA`'s, 2^31, which leaves a block of 2^31 bytes (`block_early` refuses a larger one).
const _: () = assert!(TABLE_MOST * WIN_WORDS * 4 <= WIN_TABLE_ROOM && TABLE_MOST < 1 << 24 && (SURFACES * ferros_sys::SURFACE_BYTES) as u64 <= 1u64 << 32 && (ferros_sys::gpu::SURFACES_VA + ferros_sys::SURFACES_WINDOW - ferros_sys::gpu::SURFACES_PA) as u32 == 0 && ferros_sys::gpu::ARENA_VA == 1 << 31);

/// The windows' table written into the block for a job (`wins`, frontmost first) and the kernel's four slots that name it: the table, the two bases its entries' pixels are reckoned from, the count.
fn table_put(c: &Ctx, wins: &[Wn], u: &mut [u64; 64]) {
    // SAFETY: the table's room lies in the block (gpu_layout.rs `WIN_TABLE_AT`), `wins` is at most `TABLE_MOST` entries (`eligible`'s array), which the room holds (the assert above); this thread its one writer, no job in flight.
    let table = unsafe { core::slice::from_raw_parts_mut((c.block + WIN_TABLE_AT) as *mut [u32; WIN_WORDS], wins.len()) };
    for (t, w) in table.iter_mut().zip(wins) {
        *t = w.entry();
    }
    ferros_sys::gpu::wrote((c.block + WIN_TABLE_AT) as *const u8, wins.len() * WIN_WORDS * 4);
    u[slot::WINS as usize] = ferros_sys::gpu::ARENA_VA + WIN_TABLE_AT as u64;
    u[slot::SURF as usize] = ferros_sys::gpu::SURFACES_VA + ferros_sys::SURFACES_WINDOW - ferros_sys::gpu::SURFACES_PA;
    u[slot::OWN as usize] = ferros_sys::gpu::ARENA_VA;
    u[slot::COUNT as usize] = wins.len() as u64;
}

/// The present's tables in the block (`P_LIGHT_AT`: each canvas code's light, `P_CODE_AT`: the code by a light's f16 bits) and its sets' words (`set_words`: in `sets` for the uniforms, and the room's at `P_SETS_AT` for the layered kernel), when the present changed since they were copied (present.rs `set`: a brightness, a white preference or the room's light). No job reads them while the render thread writes: each job is waited for.
fn present_update(c: &mut Ctx) {
    let g = crate::present::generation();
    if c.present == g {
        return;
    }
    let p = crate::present::now();
    let words = |s: &crate::present::Set| {
        let r = &s.roll;
        let top = crate::odt::F16_SCALE as f32 / crate::present::LIN_SCALE;
        let (gain, scale, lim) = if r.clip { (0., r.scale, r.tw) } else if PRESENT_EXACT { (r.kz, top, top * r.kz * r.kz) } else { (r.cq, r.scale, 0.) };
        set_words(&s.m, r.clip, gain, scale, lim, &r.c, crate::odt::f32_to_f16)
    };
    c.sets = [words(p.room), words(p.abs)];
    // SAFETY: the tables lie in the block (gpu_layout.rs: `present::LIN_LEN` u16 from `P_LIGHT_AT`, 2^16 u16 from `P_CODE_AT`, `SET_SLOTS` u64 from `P_SETS_AT`, each under the next and all under `SHARED_AT`).
    unsafe {
        core::slice::from_raw_parts_mut((c.block + P_LIGHT_AT) as *mut u16, crate::present::LIN_LEN).copy_from_slice(crate::present::lin());
        core::slice::from_raw_parts_mut((c.block + P_CODE_AT) as *mut u16, 1 << 16).copy_from_slice(crate::present::code16());
        core::slice::from_raw_parts_mut((c.block + P_SETS_AT) as *mut u64, SET_SLOTS as usize).copy_from_slice(&c.sets[0]);
        // The three tables lie one after another from `P_LIGHT_AT` to the sets' end.
        ferros_sys::gpu::wrote((c.block + P_LIGHT_AT) as *const u8, P_SETS_AT + 8 * SET_SLOTS as usize - P_LIGHT_AT);
    }
    c.present = g;
}

/// Whether the working values' table is in the block (`working_update`).
static W_BAKED: AtomicBool = AtomicBool::new(false);

/// The working values' table in the block (`W_BAKE_AT`), made once: every 16-bit working value baked as NEON bakes a working window's channel (bake.rs `working_row`; the display's bake is the identity and never changes), so the GPU's frame of such a window holds the codes NEON's would.
fn working_update(c: &Ctx) {
    if W_BAKED.load(Ordering::Acquire) {
        return;
    }
    let b = crate::bake::now();
    // SAFETY: 2^16 u16 from `W_BAKE_AT` lie in the block (gpu_layout.rs, under `SHARED_AT`), and only this thread writes them.
    let table = unsafe { core::slice::from_raw_parts_mut((c.block + W_BAKE_AT) as *mut u16, 1 << 16) };
    let mut row = [0u64; 1 << 8];
    for (k, out) in table.chunks_mut(1 << 8).enumerate() {
        for (j, p) in row.iter_mut().enumerate() {
            let v = (k << 8 | j) as u64;
            *p = v | v << 16 | v << 32;
        }
        b.working_row(&mut row);
        for (o, p) in out.iter_mut().zip(&row) {
            // The identity's matrix is one scale on its diagonal (bake.rs `IDENTITY_M`), so a channel's code is its own value's alone: a bake where the three differ is not that one, and this table would be wrong for it.
            assert!(*p as u16 == (*p >> 16) as u16 && *p as u16 == (*p >> 32) as u16, "the display's bake is not a channel's own");
            *o = *p as u16;
        }
    }
    ferros_sys::gpu::wrote((c.block + W_BAKE_AT) as *const u8, 2 << 16);
    W_BAKED.store(true, Ordering::Release);
}

/// The present's uniforms into `u`: the light table and the code table at slots `light` and `code`, then the room's set's words at `set` and the absolute windows' at `set_abs` (the step 2 kernel), or the room's words' address at `mem` (the layered kernel, gpu_layout.rs `lslot::PSET`).
fn present_words(c: &Ctx, u: &mut [u64; 64], light: u8, code: u8, set: Option<u8>, set_abs: Option<u8>, mem: Option<u8>) {
    let va = ferros_sys::gpu::ARENA_VA;
    // The step 2 kernel's (the callers that name the absolute set): the working values' table with its present.
    if set_abs.is_some() {
        working_update(c);
        u[slot::WBAKE as usize] = va + W_BAKE_AT as u64;
    }
    u[light as usize] = va + P_LIGHT_AT as u64;
    u[code as usize] = va + P_CODE_AT as u64;
    let n = SET_SLOTS as usize;
    if let Some(s) = set {
        u[s as usize..s as usize + n].copy_from_slice(&c.sets[0]);
    }
    if let Some(a) = set_abs {
        u[a as usize..a as usize + n].copy_from_slice(&c.sets[1]);
    }
    if let Some(m) = mem {
        u[m as usize] = va + P_SETS_AT as u64;
    }
}

/// What the noise's layer holds (`compose`): window `k`'s noise of these parameters, under this bake, written by this GPU side's jobs (`SETUPS`), whole over `rect`.
#[derive(Clone, Copy)]
struct NoiseHeld {
    k: usize,
    noise: crate::layered::Noise,
    bake: u32,
    setup: u64,
    rect: draw::Rect,
}
/// The render thread's alone.
static mut NOISE_HELD: Option<NoiseHeld> = None;
/// The noise's jobs run and the frames that read the layer as it stood, a display's life.
static NOISE_JOBS: AtomicU64 = AtomicU64::new(0);
static NOISE_READ: AtomicU64 = AtomicU64::new(0);
/// The setups of the GPU side so far (`setup`): what a layer held under an earlier one is not taken as held.
static SETUPS: AtomicU64 = AtomicU64::new(0);

/// `eligible`'s table: the frame's entries, frontmost first. The render thread's alone.
static mut TABLE: [Wn; TABLE_MOST] = [Wn { slot: 0, rect: draw::Rect::EMPTY, ring: crate::NO_RING, opaque: false, absolute: false, g2t: false, working: false, card: None, kind: Kind::Window, panel: false }; TABLE_MOST];

/// Whether a window's blend mode was said to be a stub (`eligible`), once a display's life.
static BLEND_SAID: AtomicBool = AtomicBool::new(false);

/// The windows up, frontmost first, if step 2 composes them: as many as are up (the kernel walks a table of them, `table_put`), each `BAKED` (g2t codes), working values or fluor's G2t16, in Normal. They may overlap (owner, 2026-12-22, of where a window over another is composed: "GPU"): the kernel folds them front to back.
fn eligible(width: usize, height: usize) -> Result<(&'static [Wn; TABLE_MOST], usize), Why> {
    let (ord, n) = front_order();
    // The permission card (main.rs `CARD`), a layer of its own between the input windows and the app's: one of the kernel's windows while it is up.
    let card = crate::card_layer().zip(unsafe { DECK }).map(|(rect, d)| Wn { slot: 0, rect, ring: crate::NO_RING, opaque: false, absolute: false, g2t: false, working: false, card: Some(d.card), kind: Kind::Card, panel: false });
    // The keys (main.rs `GKEYS`; docs/GPU.md "The keys"): their layer directly in front of the keyboard's own window.
    let gkeys = crate::gkeys_layer().zip(unsafe { DECK }).map(|((rect, base), d)| (base, Wn { slot: 0, rect, ring: crate::NO_RING, opaque: false, absolute: false, g2t: false, working: false, card: Some(d.keys_layer), kind: Kind::Keys, panel: false }));
    let none = Wn { slot: 0, rect: draw::Rect::EMPTY, ring: crate::NO_RING, opaque: false, absolute: false, g2t: false, working: false, card: None, kind: Kind::Window, panel: false };
    // The table is a static, never this thread's stack (2026-12-22, komodo: at 98 entries the array and its copy in `compose` made that frame 18.5 KiB, and the display faulted at its stack's end as the first app's window showed; main.rs keeps the scene's list off the stack for the same reason).
    // SAFETY: the render thread's alone, as `compose` and `check` are; each call fills it anew and its caller reads it before the next.
    let out = unsafe { &mut *(&raw mut TABLE) };
    let mut i = 0;
    let mut carded = card.is_none();
    for &(k, w) in &ord[..n] {
        // A window of the panel's own codes (`PANEL`, Cal's sweep) is NEON's: the kernel presents every pixel.
        let layered = w.format == crate::layered::FORMAT;
        if w.format != BAKED && w.format != G2T16 && w.format != ferros_sys::window::WORKING && !layered {
            return Err(Why::Kind);
        }
        // A blend mode other than Normal is a stub (owner, 2026-12-22, of the modes no program shows a window with: "Stub them in until needed"): the window's mode is kept and taken, and its pixels are folded in Normal, said once.
        if w.mode & MODE_MASK != 0 && !BLEND_SAID.swap(true, Ordering::AcqRel) {
            ferros_sys::console_flash(unsafe { GRANTS }, b"display: a window asks for a blend mode other than Normal: the modes are a stub on the GPU, the window is composed in Normal\n");
        }
        let rect = w.rect.clip(width, height);
        // A window with no pixel on the screen composes nothing.
        if rect.is_empty() {
            continue;
        }
        // The card goes in before the first app window, behind every window of a level above.
        for e in gkeys.filter(|g| g.0 == k).map(|g| g.1).into_iter().chain(card.filter(|_| !carded && w.level == ferros_sys::window::APP)).chain((!layered).then(|| Wn { slot: unsafe { PIXELS[k] } as usize, rect, ring: unsafe { RINGS[k] }, opaque: false, absolute: w.mode & ABSOLUTE != 0, g2t: w.format == G2T16, working: w.format == ferros_sys::window::WORKING, card: None, kind: Kind::Window, panel: w.mode & crate::PANEL != 0 })) {
            carded |= e.kind == Kind::Card;
            // A system window over the whole screen is the only thing on the glass, whatever its pixels say (main.rs `layout_build`): opaque here as there, so nothing behind it is read.
            let alone = w.level == ferros_sys::window::SYSTEM && w.rect == draw::Rect::full(width, height);
            out[i] = Wn { opaque: e.card.is_none() && (alone || w.mode & OPAQUE != 0), ..e };
            i += 1;
        }
        // A layered window (layered.rs): its pixel layers front to back, each an entry of its own surface inside the window's rect; its noise inside its clip, opaque (the noise's layer, which `noise_job` writes before the frame's jobs); and black past both, opaque, as NEON's row of it is (`layered::row`).
        if layered {
            let Some(d) = (unsafe { DECK }) else { return Err(Why::Layered) };
            if let Some(s) = unsafe { crate::layered::STACKS[k] } {
                for p in &s.pix[..s.n] {
                    let pr = p.rect.intersect(rect);
                    if pr.is_empty() {
                        continue;
                    }
                    out[i] = Wn { slot: p.slot, rect: pr, ring: p.ring, opaque: p.opaque, kind: Kind::Layer, ..none };
                    i += 1;
                }
                let nr = s.noise.map_or(draw::Rect::EMPTY, |nz| nz.clip.intersect(rect));
                if !nr.is_empty() {
                    out[i] = Wn { slot: k, rect: nr, opaque: true, kind: Kind::Noise, card: Some(d.noise_layer), ..none };
                    i += 1;
                }
            }
            out[i] = Wn { slot: k, rect, opaque: true, kind: Kind::Black, card: Some(d.noise_layer), ..none };
            i += 1;
        }
    }
    Ok((&*out, i))
}

/// Rect `r` (clipped to the screen) of the phases `mask` names composed on the GPU, one job a phase, waited for; the hit map's share of its rows with it on the CPU, as `hits` says (hit.rs `Write`). False when step 2 does not compose this frame (`eligible`, the switch, the view, a failed job): the caller publishes it on NEON as before.
/// With `SCENE_ONLY` in `mask` (the capture's job, main.rs `frame_capture`): one job writes rect `r`'s frame as it stands before the present (the windows folded, the card among them, under the bars and the glass's edge; g2t codes and the no-dither bit, eight bytes a pixel) into the check's buffer, row `r.y0` at its start, and nothing else: no phase, no hit row, no count of a frame. False where the frame is not this kernel's (`eligible`, the view, a layered window's noise not written), with nothing written.
pub fn compose(r: draw::Rect, mask: u32, width: usize, height: usize, hits: hit::Write) -> bool {
    let scene_only = mask & SCENE_ONLY != 0;
    // The hit map's development view (hit.rs): its phase is painted whole from the map as it comes round (`hit::on_layer`), never here; the phases written are the others, as NEON's publish leaves it out (main.rs `publish_app_rows`).
    let mask = if hit::view() && !scene_only { mask & !(1 << hit::PHASE) } else { mask };
    // A publish into the view's phase alone: no job, the hit map's rows as any frame's.
    if !scene_only && mask & 15 == 0 && ON.load(Ordering::Acquire) && STATE.load(Ordering::Acquire) == READY && unsafe { crate::CAPTURE } == 0 {
        let r = r.clip(width, height);
        if hits != hit::Write::Nothing {
            for y in r.y0 as usize..r.y1 as usize {
                hits.put(y, r.x0 as usize, r.x1 as usize, width, height);
            }
        }
        return true;
    }
    if !ON.load(Ordering::Acquire) || STATE.load(Ordering::Acquire) != READY {
        return !scene_only && cores(Why::Off);
    }
    if unsafe { crate::CAPTURE } != 0 {
        return cores(Why::Capture);
    }
    // A layered window (step 4) that is the only thing up, no card and no keys' layer with it: the layered kernel composes it whole, one job a phase.
    // Among other windows (owner, 2026-12-22: "ZERO CPU fallbacks"), or for the frame alone, it is entries of the windows' table as any window is (`eligible`), its noise written first (`noise_job`).
    let (ord, nw) = front_order();
    let layered = ord[..nw].iter().any(|&(_, w)| w.format == crate::layered::FORMAT);
    if layered && !scene_only && nw == 1 && crate::card_layer().is_none() && crate::gkeys_layer().is_none() {
        return compose_layered(ord[0].0, r, mask, width, height, hits);
    }
    let (wins, n) = match eligible(width, height) {
        Ok(e) => e,
        // A capture the kernel does not take is no frame left to the cores: nothing is counted or said for it.
        Err(_) if scene_only => return false,
        Err(why) => return cores(why),
    };
    // Every window's surface named by the view under its generation; else asked for (with what is named and still live) and this frame on NEON.
    let named = VIEW_NAMED.load(Ordering::Acquire);
    let mut need = 0u64;
    for w in wins[..n].iter().filter(|w| w.card.is_none()) {
        need |= (live_gen(w.slot) as u64) << (4 * w.slot);
    }
    if wins[..n].iter().filter(|w| w.card.is_none()).any(|w| (named >> (4 * w.slot)) & 15 != (need >> (4 * w.slot)) & 15 || (need >> (4 * w.slot)) & 15 == 0) {
        let want = live_of(named) | need;
        if want != VIEW_WANT.load(Ordering::Acquire) {
            VIEW_WANT.store(want, Ordering::Release);
            ring();
        }
        if scene_only {
            return false;
        }
        return cores(Why::View);
    }
    // Every such frame is the GPU's, whatever its size (owner, 2026-12-13, of the CPU's paths behind the compose: "All the things"). Until then the cheaper path by the display's own measured costs took it (step 3's crossover), and a small frame went to NEON: on the Pro the same day NEON 107 to 131 us and 1 to 2 ns a pixel, the GPU 512 to 631 us and under 1 ns, crossing at 265391 to 415614 pixels, so a small frame now costs some 400 us more than it did.
    let px = ((r.x1 - r.x0) * (r.y1 - r.y0)) as u64 * (mask & 15).count_ones() as u64;
    let t0 = ferros_sys::now();
    front_update(width, height);
    // SAFETY: `READY` was read above (Acquire), and only this thread uses the context after it.
    let Some(c) = (unsafe { (*(&raw mut CTX)).as_mut() }) else { return !scene_only && cores(Why::Off) };
    present_update(c);
    // The layered windows' noise, into its layer, before the jobs that read it.
    // WHY rearmost first, each waited for, and the last writer of a pixel standing (feedback_painters_needs_proof): the layer is one screen for every layered window up, and a pixel of it is read for one of them alone, the frontmost whose clip holds it.
    // PROOF: a layered window's entries are opaque over its whole rect (its noise, then its black), so the walk at a pixel inside a front one's rect never reaches a rear one's noise entry; a rear one's noise is read only outside every front one's rect, where no front one's job writes (a job writes inside its own clip, which lies inside its window's rect).
    // A rear window's noise wholly inside a front one's rect is never read, so its job is not run.
    if layered {
        for (i, w) in wins[..n].iter().enumerate().rev().filter(|(_, w)| w.kind == Kind::Noise) {
            let nr = w.rect.intersect(r);
            let hidden = wins[..i].iter().any(|f| f.kind == Kind::Black && f.slot != w.slot && f.rect.intersect(nr) == nr);
            if nr.is_empty() || hidden {
                continue;
            }
            // The layer keeps what a job wrote (`NOISE_HELD`): the same window's noise, the same parameters, the same bake and the same GPU side, over a rect that holds this one, is read as it stands and no job runs (feedback_cache_page_buffer: a layer drawn once).
            // A rect it does not hold is written with what it holds (their bounding rect, inside the clip as both are), so what is held stays one rect, whole.
            let now = unsafe { crate::layered::STACKS[w.slot] }.and_then(|s| s.noise).map(|noise| NoiseHeld { k: w.slot, noise, bake: crate::bake::generation(), setup: SETUPS.load(Ordering::Acquire), rect: nr });
            // SAFETY: the render thread's alone, as `compose` is.
            let held = unsafe { NOISE_HELD }.zip(now).filter(|(h, n)| h.k == n.k && h.noise == n.noise && h.bake == n.bake && h.setup == n.setup).map(|(h, _)| h.rect);
            if held.is_some_and(|h| h.intersect(nr) == nr) {
                NOISE_READ.fetch_add(1, Ordering::Relaxed);
                continue;
            }
            // Inside this entry's rect, so a job still writes only inside its own window (the proof above).
            let jr = held.map_or(nr, |h| h.union(nr).intersect(w.rect));
            unsafe { NOISE_HELD = None };
            let t_noise = ferros_sys::now();
            if !noise_job(c, w.slot, jr, width, height) {
                return if scene_only { false } else { cores(Why::Layered) };
            }
            unsafe { NOISE_HELD = now.map(|n| NoiseHeld { rect: jr, ..n }) };
            // Said at the first job and each power of two after: the job's wall time on this thread and its rect, and the frames since that read the layer as it stood.
            let jobs = NOISE_JOBS.fetch_add(1, Ordering::Relaxed) + 1;
            if jobs.is_power_of_two() {
                let mut l = crate::Log { grants: unsafe { GRANTS }, buf: [0; 256], n: 0 };
                l.s(b"display: a layered window's noise written, job A#");
                l.dec(jobs);
                l.s(b": A#");
                l.dec(crate::us_since(t_noise));
                l.s(b" us waited, A#");
                l.dec((jr.x1 - jr.x0) as u64);
                l.s(b" by A#");
                l.dec((jr.y1 - jr.y0) as u64);
                l.s(b" pixels; A#");
                l.dec(NOISE_READ.load(Ordering::Relaxed));
                l.s(b" frames so far read the layer as it stood\n");
                l.flush();
            }
        }
    }
    let va = ferros_sys::gpu::ARENA_VA;
    let blocks = (r.x1 - r.x0 + 15) as u32 >> 4;
    let rows = (r.y1 - r.y0) as u32;
    let cm = crate::CHANNELS.load(Ordering::Relaxed);
    let on = |b: u32| if cm >> b & 1 == 1 { 0xFFu64 } else { 0 };
    let mut jobs = [0u64; crate::PHASES];
    let mut nj = 0;
    let mut u = [0u64; 64];
    u[slot::FRONT as usize] = va + FRONT_AT as u64;
    u[slot::BLUE as usize] = va + BLUE_AT as u64;
    let xy = |x: i32, y: i32| (x as u64) | (y as u64) << 16;
    u[slot::RECT as usize] = xy(r.x0, r.y0) | xy(r.x1, r.y1) << 32;
    u[slot::GRID as usize] = blocks as u64 | ((1. / blocks as f32).to_bits() as u64) << 32;
    table_put(c, &wins[..n], &mut u);
    // Each window's surface said as written, a screen of it (ferros_sys::gpu `wrote`, nothing on a device): its owner writes it and this job reads it.
    #[cfg(target_arch = "wasm32")]
    for w in wins[..n].iter().filter(|w| w.card.is_none()) {
        ferros_sys::gpu::wrote(unsafe { (crate::SURFS + w.slot * ferros_sys::SURFACE_BYTES + crate::PORCH) as *const u8 }, width * height * 8);
    }
    present_words(c, &mut u, slot::PLIGHT, slot::PCODE, Some(slot::SET), Some(slot::SET_ABS), None);
    let nu = slot::RESERVED as usize + kernel::CONSTS.len();
    u[slot::RESERVED as usize..nu].copy_from_slice(kernel::CONSTS);
    // The frame alone is one job, into the check's buffer (`CHECK_AT`), row `r.y0` at its start: the kernel stores pixel (x, y) at eight bytes times y · width + x from `PHASE`, so `PHASE` is the buffer less the rows above the rect (the caller keeps the rect's rows inside `SCENE_ROOM`).
    let mask = if scene_only { 1 } else { mask };
    // The frame's jobs, and once more after a failure (owner, 2026-12-22, of a failed GPU job: "I guess try a restart? otherwise no UI"): a job that did not end done ended the queue, so the queue is opened again and the same jobs are sent a second time, every phase of them (each writes its phase whole over the rect, so a phase written twice holds the same words).
    let (mut ok, mut t_sub) = (false, t0);
    for again in [false, true] {
        nj = 0;
        for k in 0..crate::PHASES {
            if mask >> k & 1 == 0 {
                continue;
            }
            u[slot::PHASE as usize] = if scene_only { (va + CHECK_AT as u64).wrapping_sub((r.y0 as usize * width * 8) as u64) } else { ferros_sys::gpu::PHASES_VA + (k << 24) as u64 };
            u[slot::SCREEN as usize] = width as u64 | (crate::neon::TURN[k] as u64 | (scene_only as u64) << 4 | on(0) << 8 | on(1) << 16 | on(2) << 24) << 32;
            match c.q.submit(&Job { kernel: c.kernel, groups: (rows * blocks, 1), uniforms: &u[..nu] }) {
                Some(j) => {
                    jobs[nj] = j;
                    nj += 1;
                }
                None => break,
            }
        }
        t_sub = ferros_sys::now();
        ok = nj == (mask & 15).count_ones() as usize;
        for &j in &jobs[..nj] {
            let e = c.q.wait(j);
            ok &= e.status == S_DONE;
            JOB_US.fetch_add(e.gpu_ticks().unwrap_or(0) * 1_000_000 / ferros_sys::freq(), Ordering::Relaxed);
            ROUND_US.fetch_add(e.round_ticks() * 1_000_000 / ferros_sys::freq(), Ordering::Relaxed);
        }
        if ok {
            break;
        }
        // The service itself gone: its whole GPU side is set up again (`service_ended`), and the frame is asked again once that is done.
        if service_ended(c) {
            return !scene_only && cores(Why::Off);
        }
        let reopened = c.q.reopen();
        let mut l = crate::Log { grants: unsafe { GRANTS }, buf: [0; 256], n: 0 };
        l.s(b"display: a GPU compose job failed; the queue opened again: ");
        l.s(if reopened { &b"yes"[..] } else { &b"no"[..] });
        l.s(if again { &b"; the second try of this frame, which is given up\n"[..] } else if reopened { &b"; the frame's jobs are sent once more\n"[..] } else { &b"\n"[..] });
        l.flush();
        if !reopened {
            break;
        }
    }
    if !ok {
        return if scene_only { false } else { cores(Why::Job) };
    }
    // A capture's job changed nothing on the glass: no frame counted, no hit row, no card shown by it.
    if scene_only {
        return true;
    }
    JOBS.fetch_add(nj as u64, Ordering::Relaxed);
    cost_add(1, px, crate::us_since(t0));
    let t_hits = ferros_sys::now();
    if hits != hit::Write::Nothing {
        for y in r.y0 as usize..r.y1 as usize {
            hits.put(y, r.x0 as usize, r.x1 as usize, width, height);
        }
    }
    CPU_US.fetch_add((t_sub - t0 + ferros_sys::now() - t_hits) * 1_000_000 / ferros_sys::freq(), Ordering::Relaxed);
    GPU_FRAMES.fetch_add(1, Ordering::Relaxed);
    app_taken();
    // The card's frame: its layer was one of this job's windows (main.rs `card_end` reads it after the publish it asked for).
    if wins[..n].iter().any(|w| w.kind == Kind::Card) {
        crate::CARD_COMPOSED.store(true, Ordering::Release);
    }
    true
}

/// The keys drawn into their layer by the keys' kernel (gpu_keys.rs; docs/GPU.md "The keys"): `kb` as it stands with the keys of `lit` lit (bit `Keyboard::tint_index`), on its black surround or not, over the keyboard's rows of a glass `width` wide; one job, waited for. The fill (keys_fill.rs) goes into the block's tables first.
/// False, with the layer as it was or part drawn, where the GPU side is not up, the kernel or the block's room is not there, the labels outgrow the glyphs' room, or the job did not end done. The render thread's, with no other job in flight.
pub fn keys(kb: &honeycomb::Keyboard, lit: u64, surround: bool, width: usize) -> bool {
    use crate::gpu_layout::kslot as ks;
    use crate::keys_fill::{self, Face, Room};
    if !ON.load(Ordering::Acquire) || STATE.load(Ordering::Acquire) != READY {
        return false;
    }
    // SAFETY: `READY` was read above (Acquire), and only this thread uses the context after it.
    let Some(c) = (unsafe { (*(&raw mut CTX)).as_mut() }) else { return false };
    let (Some(kk), Some(l), Some(d)) = (c.kkernel, unsafe { *(&raw const KEYS) }, unsafe { *(&raw const DECK) }) else { return false };
    working_update(c);
    let b = c.block;
    // SAFETY: each table lies in the block where `keys_layout` put it for this glass's width (the keys' records, two f32 and five u16 a column, `glyph_room` records of glyphs), the working values' table 2^16 u16 at `W_BAKE_AT`; this thread their one writer, no job in flight.
    let (recs, colt, cols, glyphs, table) = unsafe {
        (
            core::slice::from_raw_parts_mut((b + l.keys) as *mut u32, KEY_RECORDS * KEY_WORDS as usize),
            core::slice::from_raw_parts_mut((b + l.colt) as *mut f32, 2 * width),
            core::slice::from_raw_parts_mut((b + l.cols) as *mut u16, 5 * width),
            core::slice::from_raw_parts_mut((b + l.glyphs) as *mut f32, l.glyph_room * LETTER_WORDS as usize),
            core::slice::from_raw_parts((b + W_BAKE_AT) as *const u16, 1 << 16),
        )
    };
    let face = Face { em: crate::keys::face::EM, span: crate::keys::face::SPAN, glyphs: &crate::keys::GLYPHS };
    // A working value's code in the layer: the table a working window's channel is read thru. A grey is honeycomb's own, under 2^16 (its white is 2^14).
    let code = |v: u64| table[v as usize] as u64;
    let Some(nums) = keys_fill::fill(kb, width, lit, surround, &face, &code, Room { keys: recs, glyphs, cols, colt }) else { return false };
    ferros_sys::gpu::wrote((b + l.keys) as *const u8, l.page - l.keys);
    let va = ferros_sys::gpu::ARENA_VA;
    let (y0, y1) = (kb.top as u32, kb.bottom as u32);
    let blocks = (width as u32 + 15) >> 4;
    let mut u = [0u64; 64];
    u[ks::OUT as usize] = va + d.keys_layer as u64;
    u[ks::RECT as usize] = (y0 as u64) << 16 | (width as u64 | (y1 as u64) << 16) << 32;
    u[ks::GRID as usize] = blocks as u64 | ((1. / blocks as f32).to_bits() as u64) << 32;
    u[ks::SCREEN as usize] = width as u64;
    u[ks::COLS as usize] = va + l.cols as u64;
    u[ks::GLYPHS as usize] = va + l.glyphs as u64;
    u[ks::COLT as usize] = va + l.colt as u64;
    u[ks::KEYS as usize] = va + l.keys as u64;
    // The face's page: texture 0 of table 0 thru sampler 1 (keys.rs `load`).
    u[ks::PAGE as usize] = valhall::tex_handle(0, 0, 0, 1);
    u[ks::PITCH_X as usize] = nums.pitch_x;
    u[ks::PITCH_Y as usize] = nums.pitch_y;
    u[ks::TOP as usize] = nums.top;
    u[ks::FOOT as usize] = nums.foot;
    u[ks::MARK as usize] = nums.mark;
    u[ks::MARK_SIZE as usize] = nums.mark_size;
    u[ks::MARK_COLOUR as usize] = nums.mark_colour;
    let nu = ks::RESERVED as usize + kernel::KEYS_CONSTS.len();
    u[ks::RESERVED as usize..nu].copy_from_slice(kernel::KEYS_CONSTS);
    let srt = valhall::tex::srt(va + l.table as u64, 1);
    let Some(j) = c.q.submit_tabled(&Job { kernel: kk, groups: ((y1 - y0) * blocks, 1), uniforms: &u[..nu] }, Some(srt)) else { return false };
    let e = c.q.wait(j);
    if e.status != S_DONE {
        // A job that did not end done ended the queue: opened again for the next frame, and said.
        let reopened = !service_ended(c) && c.q.reopen();
        let mut log = crate::Log { grants: unsafe { GRANTS }, buf: [0; 256], n: 0 };
        log.s(b"display: the keys' job did not end done; the queue opened again: ");
        log.s(if reopened { &b"yes"[..] } else { &b"no"[..] });
        log.s(b"\n");
        log.flush();
        return false;
    }
    let us = e.gpu_ticks().unwrap_or(0) * 1_000_000 / ferros_sys::freq();
    KEYS_US.fetch_add(us, Ordering::Relaxed);
    // Said at the first job and at every power of two after: the job's GPU time, and the labels' characters the face's table has no glyph for (drawn as nothing).
    let n = KEYS_JOBS.fetch_add(1, Ordering::Relaxed) + 1;
    if n.is_power_of_two() {
        let mut log = crate::Log { grants: unsafe { GRANTS }, buf: [0; 256], n: 0 };
        log.s(b"display: the keys drawn on the GPU, job A#");
        log.dec(n);
        log.s(b": A#");
        log.dec(us);
        log.s(b" us on the GPU, A#");
        log.dec(KEYS_US.load(Ordering::Relaxed) / n);
        log.s(b" us a job so far, A#");
        log.dec((y1 - y0) as u64);
        log.s(b" rows, A#");
        log.dec(nums.missing as u64);
        log.s(b" characters with no glyph\n");
        log.flush();
    }
    true
}
/// The keys' jobs done and their GPU µs in all, for `keys`'s line: a timing to hold the GPU's keys to (owner, 2026-12-22: "unless timings say otherwise").
pub static KEYS_JOBS: AtomicU64 = AtomicU64::new(0);
pub static KEYS_US: AtomicU64 = AtomicU64::new(0);

/// The block's size, log 2, as the display's start set it (`block_early`: the deck's layers' `deck_layout`); `BLOCK_LOG2` until then.
static BLOCK_LOG2_NOW: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(BLOCK_LOG2);
/// The deck's layers' place in the block (`block_early`).
static mut DECK: Option<DeckLayout> = None;
/// What the keys' kernel reads, its places in the block (`block_early`; gpu_layout.rs `keys_layout`).
static mut KEYS: Option<crate::gpu_layout::KeysLayout> = None;

/// The display's GPU block grown at the display's start to hold the compose's buffers and the deck's layers (`deck_layout` for this screen, `extra` the wallpaper's record), before the canvas is placed (main.rs): the block's base and the layers' places. None with no block (no GPU service at the display's start, after a jump) or the pool too full: then the deck's layers live in the display's own regions, where no job reaches them, and the deck is not drawn for the display's life (`deck_held`; GPU-COMPOSE.md step 6).
pub fn block_early(grants: u64, width: usize, height: usize, extra: usize) -> Option<(usize, DeckLayout)> {
    let d = deck_layout(width, height, extra, crate::keys::PAGE_BYTES);
    // The keys' tables' places, for `setup`, which has no screen to reckon them from.
    unsafe { KEYS = Some(crate::gpu_layout::keys_layout(d.keys, width, crate::keys::PAGE_BYTES)) };
    let bcap = ferros_sys::cap(grants, S_BLOCK);
    let base = ferros_sys::dma(bcap);
    // WHY the test: a kernel reaches a layer in the block by 32 bits of arithmetic from `ARENA_VA` (2^31), so a block past 2^31 bytes holds layers no load can name. A glass that needs one is refused its block here (no GPU compose, said by `setup`) and never composed from the wrong pixels; it wants 64-bit addresses in the kernels first.
    if d.log2 > 31 {
        return None;
    }
    if base == ferros_sys::ERR || base == 0 || ferros_sys::gpu_block_ask(bcap, d.log2).is_none() {
        return None;
    }
    BLOCK_LOG2_NOW.store(d.log2, Ordering::Release);
    unsafe { DECK = Some(d) };
    Some((ferros_sys::dma(bcap) as usize, d))
}

/// In `deck`'s `mask`, and in `compose`'s (the frame before its present): the scene alone, for the capture (main.rs op 30; gpu_layout.rs `dslot::LAYERS` bit 4). One job writes rect `r`'s scene (every layer and circle the glass's frame is made of, front to back, with no bar or glass edge over it and no present) as canvas pixels into the check's buffer, row `r.y0` first; no phase is written.
pub const SCENE_ONLY: u32 = 1 << 31;
/// The bytes the scene alone may fill a job: the check's buffer, up to the tables after it.
pub const SCENE_ROOM: usize = LIGHT_AT - CHECK_AT;

/// Where a scene-alone job's pixels lie (`SCENE_ONLY`): the check's buffer in the block, or None with no GPU side set up.
pub fn scene_buf() -> Option<usize> {
    unsafe { (*(&raw const CTX)).as_ref() }.map(|c| c.block + CHECK_AT)
}

/// The deck's frames on the GPU (GPU-COMPOSE.md step 6; owner, 2026-12-05: no CPU in the final compose path): rect `r` of the phases `mask` names composed from the front layer, the text layer (`text`, its pixel 0's address, or 0: an open circle's text, or the deck's overlay, read on the rows `text_rows` names), the canvas (`canvas`) and the wallpaper (`wall`, or 0), and presented, one job a phase, waited for; the hit map's rows written on the CPU while the jobs run.
/// False when the GPU does not take the frame (not yet ready at the display's start, its setup failed, op 86 off, a failed job, or a layer outside the block: the display's start found none): nothing is composed on the CPU (owner, 2026-12-10: "we should have zero CPU fallbacks for the deck. We know the hardware..."), the phases keep what they held, and the caller leaves the frame owed (main.rs `publish10x4`). One kept line says the first frame of a run of them and why, and one says when the GPU took a frame again (`deck_held`, `deck_taken`). No crossover: the deck is the GPU's alone.
/// Whether the GPU composes the deck now (`deck` would take a frame): the switch on, the service ready, the deck's kernel loaded and the layers in the block.
pub fn serving() -> bool {
    ON.load(Ordering::Acquire) && STATE.load(Ordering::Acquire) == READY && unsafe { (*(&raw const DECK)).is_some() && (*(&raw const CTX)).as_ref().is_some_and(|c| c.dkernel.is_some()) }
}

/// Whether the GPU composes the pucks' circles now (puck.rs `arrow`): the deck served, its kernel with the circles loaded, a kernel that says which squares live (`BELL_PUCKS`).
pub fn arrows() -> bool {
    serving() && !ARROWS_FAILED.load(Ordering::Acquire) && unsafe { (*(&raw const CTX)).as_ref().is_some_and(|c| c.dikernel.is_some()) } && crate::puck::bell()
}

/// Whether the GPU works a circle's fill out (ferros_puck::fill; puck.rs `arrow`): it composes the circles, and its kernel with the fills is loaded.
pub fn fills() -> bool {
    arrows() && unsafe { (*(&raw const CTX)).as_ref().is_some_and(|c| c.dfkernel.is_some()) }
}

/// A job with the pucks' circles failed (a square the GPU's view did not map, a slot shrunk under a job, or a job past its guard): the circles show their icons, drawn on the CPU, so a fault is not met again at every frame.
/// Not for the display's life (owner, 2026-12-28: "Probably bring them back"; husky, 2026-12-27: one job past its guard left fourteen pucks on their icons until the display restarted): after `ARROWS_BACK` composed deck frames they are the GPU's again.
/// The wait is 2 frames after the first failure and doubles at each failure that follows (`ARROWS_FAILS`) until as many jobs with circles as the last wait have run to their end (`ARROWS_CLEAN`), so a fault that stays is met ever more seldom.
/// A service from before the pucks' view sets this with no wait, and it stays.
static ARROWS_FAILED: AtomicBool = AtomicBool::new(false);
/// The jobs with circles that failed in a row.
/// No bound on the shift it feeds: the wait before failure n + 1 can be met is 2^n composed frames, so it cannot reach 64 while the device runs.
static ARROWS_FAILS: AtomicU64 = AtomicU64::new(0);
/// The composed deck frames left before the circles are the GPU's again, 0 when none is counted.
static ARROWS_BACK: AtomicU64 = AtomicU64::new(0);
/// The jobs with circles still to run to their end before `ARROWS_FAILS` is 0 again, 0 when none is counted.
static ARROWS_CLEAN: AtomicU64 = AtomicU64::new(0);

/// The deck's jobs over a puck's flip are counted apart (`FLIP` set by the caller around them, main.rs): for the flips' kept line (docs/PUCK-LAYERS.md "What is measured").
pub static FLIP: AtomicBool = AtomicBool::new(false);
static FLIP_JOBS: AtomicU64 = AtomicU64::new(0);
static FLIP_GPU_US: AtomicU64 = AtomicU64::new(0);
static FLIP_PX: AtomicU64 = AtomicU64::new(0);
static FLIP_CPU_US: AtomicU64 = AtomicU64::new(0);

/// The flips' jobs since the last read, each back to zero: (jobs, the GPU's µs summed, pixels summed, the render thread's own µs summed: the front, the table, the uniforms, the hit map).
pub fn flip_stats() -> (u64, u64, u64, u64) {
    (FLIP_JOBS.swap(0, Ordering::Relaxed), FLIP_GPU_US.swap(0, Ordering::Relaxed), FLIP_PX.swap(0, Ordering::Relaxed), FLIP_CPU_US.swap(0, Ordering::Relaxed))
}

/// The deck's jobs read no canvas (main.rs `FLY`: a flight to or from an open page, whose canvas holds the page's ground for the page at rest and nothing of the deck).
pub static CANVAS_OUT: AtomicBool = AtomicBool::new(false);

/// Whether a deck frame has been composed since the display started (`deck`'s line for the first).
static DECK_FIRST: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

pub fn deck(r: draw::Rect, mask: u32, width: usize, height: usize, canvas: usize, text: usize, text_rows: [(i32, i32); 2], wall: usize, ring: Option<(usize, i32, i32, i32)>, canvas_off: (i32, i32), input: Option<(usize, i32, i32)>, only: Option<(i32, i32, i32)>) -> bool {
    if !ON.load(Ordering::Acquire) {
        return deck_held(Held::Off, || alloc::string::String::from(Held::Off.words()));
    }
    let state = STATE.load(Ordering::Acquire);
    if state != READY {
        // Its setup failed for good (`gpu_thread` runs it once a service: at the start, and again when the service ended under the display), or is not yet done: the words apart, since only the first is told on the glass (`untaken`).
        let cause = if state == FAILED { Held::Failed } else { Held::Starting };
        return deck_held(cause, || alloc::format!("{} (state A#{state})", cause.words()));
    }
    let Some(c) = (unsafe { (*(&raw mut CTX)).as_mut() }) else { return deck_held(Held::NoQueue, || alloc::string::String::from(Held::NoQueue.words())) };
    let Some(dk) = c.dkernel else { return deck_held(Held::NoKernel, || alloc::string::String::from(Held::NoKernel.words())) };
    let va = ferros_sys::gpu::ARENA_VA;
    // Each layer's GPU address: inside the block, or the GPU cannot read it.
    let Some(d) = (unsafe { *(&raw const DECK) }) else { return deck_held(Held::NoBlock, || alloc::string::String::from(Held::NoBlock.words())) };
    let inside = |a: usize| a >= c.block && a + d.layer <= c.block + (1 << d.log2);
    if !inside(canvas) || (text != 0 && !inside(text)) || (wall != 0 && !inside(wall)) || ring.is_some_and(|g| !inside(g.0)) || input.is_some_and(|g| !inside(g.0)) {
        return deck_held(Held::Outside, || alloc::format!("{} at G#{:X} of 2^A#{} bytes (canvas G#{canvas:X}, text G#{text:X}, wallpaper G#{wall:X}, ring G#{:X}, input G#{:X})", Held::Outside.words(), c.block, d.log2, ring.map_or(0, |g| g.0), input.map_or(0, |g| g.0)));
    }
    // The layers' rows this job reads, said as written (ferros_sys::gpu `wrote`, nothing on a device).
    // Every write of a layer lies in a rect some publish after it owes (main.rs `PHASE_DIRTY`), so the rows the jobs read hold every write since the job before.
    #[cfg(target_arch = "wasm32")]
    {
        // WHY the max and min: a layer is said where the job's rect and the layer's own band meet, and either may reach past the other.
        let said = |a: usize, b: (i32, i32)| {
            let (y0, y1) = (b.0.max(r.y0), b.1.min(r.y1));
            if y0 < y1 {
                ferros_sys::gpu::wrote((a + y0 as usize * width * 8) as *const u8, (y1 - y0) as usize * width * 8);
            }
        };
        // A canvas that is a ring (`canvas_off`) holds the rect's rows turned: all of it then.
        said(canvas, if canvas_off == (0, 0) { (r.y0, r.y1) } else { (0, height as i32) });
        if text != 0 {
            said(text, text_rows[0]);
            said(text, text_rows[1]);
        }
        if let Some((a, y0, y1)) = input {
            said(a, (y0, y1));
        }
        // A page's ring holds its band's rows turned by the scroll: the whole band when the rect reaches any of it.
        if let Some((a, y0, y1, _)) = ring {
            if y0 < r.y1 && r.y0 < y1 {
                ferros_sys::gpu::wrote((a + y0 as usize * width * 8) as *const u8, (y1 - y0) as usize * width * 8);
            }
        }
    }
    let t0 = ferros_sys::now();
    front_update(width, height);
    let Some(c) = (unsafe { (*(&raw mut CTX)).as_mut() }) else { return false };
    present_update(c);
    // Measuring (`whole_held`): the marks between a frame's parts, the first here, after the front and the present's sets.
    let mut marks = [ferros_sys::now(); 7];
    // The pucks' circles (docs/PUCK-LAYERS.md): the arrow table written for this job (no job is in flight: each is waited for), and the kernel with the circles only when one reaches the owed rect.
    // SAFETY: the table and the fills after it lie in the block (gpu_layout.rs `ITEMS_AT`: `ITEMS_MAX` entries of `ITEM_WORDS` u32, then `ITEMS_MAX` of `FILL_WORDS`, under `FRONT_AT`), this thread their one writer.
    let table = unsafe { core::slice::from_raw_parts_mut((c.block + ITEMS_AT) as *mut u32, (ITEMS_MAX * (ITEM_WORDS + FILL_WORDS)) as usize) };
    // In a flight to or from an open page (sized.rs `front`): the page's circle in front of every other, and every other circle and glow by what the flight's fade leaves of the deck.
    let (front, whole) = crate::sized::flight();
    // The lifted circle (main.rs `SCENE_LIFT`): its entry, composed in front of the text layer and named in no tile.
    let (ni, lift, orbs) = if c.dikernel.is_some() { crate::puck::table(table, crate::sized::entries(), front, whole, width, height, unsafe { crate::SCENE_LIFT }) } else { (0, None, 0) };
    let reaches = |n: usize| {
        let e = &table[n * ITEM_WORDS as usize..];
        let ((x0, y0), d) = (crate::gpu_layout::item_corner(e), crate::gpu_layout::item_side(e));
        x0 < r.x1 && y0 < r.y1 && x0 + d > r.x0 && y0 + d > r.y0
    };
    // The glows (sized.rs `glows`), after the fills: the last scene's, each with its box on the glass.
    // SAFETY: the glow table lies in the block after the fills (gpu_layout.rs `GLOWS_WORD`: `ITEMS_MAX` entries of `GLOW_WORDS` u32, under `TEX_TABLE_AT` by its assert), this thread its one writer, no job in flight.
    let glows = if c.dikernel.is_some() { crate::sized::glows() } else { &[] };
    let ng = glows.len();
    let glow_table = unsafe { core::slice::from_raw_parts_mut((c.block + ITEMS_AT + GLOWS_WORD as usize * 4) as *mut [u32; GLOW_WORDS as usize], ng) };
    glow_table.copy_from_slice(glows);
    if whole != 1 << 15 {
        // A glow's light and its multiply are each its profile times a peak (gpu_deck.rs `glow`): the peaks by what shows of the deck.
        let k = whole as f32 * (1. / (1 << 15) as f32);
        for g in glow_table.iter_mut() {
            g[glow::PEAK as usize] = (f32::from_bits(g[glow::PEAK as usize]) * k).to_bits();
            g[glow::DARK as usize] = (f32::from_bits(g[glow::DARK as usize]) * k).to_bits();
        }
    }
    // The circles' table, its fills and the glows after it: written whole above, each job.
    ferros_sys::gpu::wrote(table.as_ptr() as *const u8, table.len() * 4);
    ferros_sys::gpu::wrote(glow_table.as_ptr() as *const u8, ng * GLOW_WORDS as usize * 4);
    let lit = glows.iter().any(|g| {
        let (x0, y0, d) = (g[glow::X0 as usize] as i32, g[glow::Y0 as usize] as i32, g[glow::SIDE as usize] as i32);
        x0 < r.x1 && y0 < r.y1 && x0 + d > r.x0 && y0 + d > r.y0
    });
    // The kernel with the circles where a circle or a glow reaches the rect.
    let reach = (0..ni).any(reaches) || lit;
    // The tile lists for this job's rect (gpu_layout.rs `tile_lists`): each tile the rect touches names the circles and the glows that reach it, and a pixel tests those alone.
    // SAFETY: the tiles' words and the lists' room lie in the block after the deck's layers (`deck_layout`'s `tiles`: `tiles_bytes` for this glass, the room every tile naming every circle and glow), this thread their one writer, no job in flight.
    let tile_log2 = TILE_NOW.load(Ordering::Acquire);
    let (tw, th) = tiles(width, height, tile_log2);
    let tiles_at = c.block + d.tiles;
    // Measuring: a job over the whole glass (a moving frame's), its lists' entries and the time making them took.
    let whole = r.x0 == 0 && r.y0 == 0 && r.x1 == width as i32 && r.y1 == height as i32;
    marks[1] = ferros_sys::now();
    if reach {
        let (words, lists) = unsafe { (core::slice::from_raw_parts_mut(tiles_at as *mut u32, 2 * tw * th), core::slice::from_raw_parts_mut((tiles_at + 8 * tw * th) as *mut u16, tw * th * 2 * ITEMS_MAX as usize)) };
        let t_lists = ferros_sys::now();
        let entries = tile_lists(width, tile_log2, (r.x0, r.y0, r.x1, r.y1), &table[..ni * ITEM_WORDS as usize], glows, lift, words, lists);
        // The tiles' words and the lists after them, one run of the block.
        ferros_sys::gpu::wrote(tiles_at as *const u8, 8 * tw * th + lists.len() * 2);
        if whole {
            WHOLE_LISTS.fetch_add(entries as u64, Ordering::Relaxed);
            WHOLE_LISTS_US.fetch_add(crate::us_since(t_lists), Ordering::Relaxed);
        }
    }
    marks[2] = ferros_sys::now();
    if whole {
        // Measuring, outside the marks: what this frame holds (`whole_held`).
        let h = &WHOLE_HELD;
        // A box's pixels on the glass.
        // WHY the max and min: the meet of the box with the glass, two ranges on each axis; a box off the glass meets none, which the max with 0 makes no pixels (a measure only, nothing is indexed by it).
        let on_glass = |x0: i32, y0: i32, d: i32| ((x0 + d).min(width as i32) - x0.max(0)).max(0) as u64 * ((y0 + d).min(height as i32) - y0.max(0)).max(0) as u64;
        h[held::CIRCLES].fetch_add(ni as u64, Ordering::Relaxed);
        h[held::GLOWS].fetch_add(ng as u64, Ordering::Relaxed);
        for n in 0..ni {
            let e = &table[n * ITEM_WORDS as usize..];
            let ((x0, y0), d) = (crate::gpu_layout::item_corner(e), crate::gpu_layout::item_side(e));
            h[held::CIRCLE_PX].fetch_add(on_glass(x0, y0, d), Ordering::Relaxed);
            h[held::FILLED].fetch_add((e[item::RESAMPLE as usize] & item::FILLED != 0) as u64, Ordering::Relaxed);
        }
        for g in glows {
            h[held::GLOW_PX].fetch_add(on_glass(g[glow::X0 as usize] as i32, g[glow::Y0 as usize] as i32, g[glow::SIDE as usize] as i32), Ordering::Relaxed);
        }
        if reach {
            // The tiles' second words as `tile_lists` leaves them: a tile's circles in the low half, its glows in the high.
            // SAFETY: as the lists' slice above: the tiles' words lie in the block, this thread their one writer, no job in flight.
            let words = unsafe { core::slice::from_raw_parts(tiles_at as *const u32, 2 * tw * th) };
            for t in 0..tw * th {
                let (nc, ngl) = ((words[2 * t + 1] & 0xFFFF) as u64, (words[2 * t + 1] >> 16) as u64);
                h[held::TILES_LISTED].fetch_add((nc + ngl != 0) as u64, Ordering::Relaxed);
                h[held::LIST_CIRCLES].fetch_add(nc, Ordering::Relaxed);
                h[held::LIST_GLOWS].fetch_add(ngl, Ordering::Relaxed);
                h[held::LONGEST].fetch_max(nc + ngl, Ordering::Relaxed);
            }
        }
    }
    marks[3] = ferros_sys::now();
    // Each item's texture and its plane, pointed at the square the table names (docs/PUCK-LAYERS.md "The sampler"): the kernel samples a resampled square thru them. The square is one `puck::table` said the GPU may read (`readable`: live, inside the slot's bytes, named in the GPU's view, its frames mapped), the same square the one to one loads read; the sampler holds every read at the square's side, so a plane of the square's own width and height reaches no byte past it.
    // SAFETY: the table's one entry, the descriptors and the planes lie in the block (gpu_layout.rs `TEX_TABLE_AT`: 16 bytes, then `1 + ITEMS_MAX` descriptors and `ITEMS_MAX` planes of 32 bytes, under `FRONT_AT`), this thread their one writer, no job in flight.
    let srt = if ni > 0 || ng > 0 {
        use valhall::tex;
        let put = |at: usize, w: &[u32]| unsafe { core::slice::from_raw_parts_mut((c.block + at) as *mut u32, w.len()) }.copy_from_slice(w);
        put(TEX_TABLE_AT, &tex::entry(va + TEX_DESCS_AT as u64, (tex::DESC * (TEX_FIRST + ITEMS_MAX) as usize) as u64));
        // The filter: linear (four texels a pixel), or nearest (one) by preference 9 (`nearest`).
        put(TEX_DESCS_AT, &tex::Sampler { nearest: nearest(), wrap: tex::Wrap::Edge, normalized: false }.words());
        for n in 0..ni {
            let e = &table[n * ITEM_WORDS as usize..];
            // A square of `SIDE`, its rows as a puck's square's; or the open page's text layer (`item::PAGE`), a glass wide and high, its rows a glass's width apart.
            let page = e[item::RESAMPLE as usize] & item::PAGE != 0;
            let (tw, th, row) = if page { (e[item::SIDE as usize] & 0xFFFF, e[item::SIDE as usize] >> 16, (e[item::SIDE as usize] & 0xFFFF) * 8) } else { (e[item::SIDE as usize], e[item::SIDE as usize], ferros_puck::row(e[item::SIDE as usize] as u64) as u32 * 8) };
            let plane = va + (TEX_PLANES_AT + tex::DESC * n) as u64;
            // A puck's square lies at its place in the squares' window, which `puck::table` read from the service's answer for this entry (`puck::base_of`); one of the display's own buffers (sized.rs, `item::OWN`) in this block, its place reckoned from the arrow table's start as the kernel's load reckons it.
            let base = if e[item::RESAMPLE as usize] & item::OWN != 0 { va + ITEMS_AT as u64 } else { crate::puck::base_of(n) };
            put(TEX_PLANES_AT + tex::DESC * n, &tex::Plane { format: tex::Format::Rgba16, width: tw, height: th, row_bytes: row, texels: base + e[item::SQUARE as usize] as u64 * 8 }.words());
            put(TEX_DESCS_AT + tex::DESC * (TEX_FIRST as usize + n), &tex::Texture { format: tex::Format::Rgba16, width: tw, height: th, plane }.words());
        }
        // The resource table, the descriptors and the planes: from the table's start to the last plane's end.
        ferros_sys::gpu::wrote((c.block + TEX_TABLE_AT) as *const u8, TEX_PLANES_AT + tex::DESC * ni - TEX_TABLE_AT);
        Some(tex::srt(va + TEX_TABLE_AT as u64, 1))
    } else {
        None
    };
    // The kernel with the fills only where a circle that reaches the rect has one (`table` names a fill only while that kernel is loaded, `fills`).
    let filled = (0..ni).any(|n| reaches(n) && table[n * ITEM_WORDS as usize + item::RESAMPLE as usize] & item::FILLED != 0) || FILLS_ALWAYS.load(Ordering::Relaxed);
    marks[4] = ferros_sys::now();
    // Which kernel the frame's jobs run: the plain one, the circles', the fills'.
    let kind = if !reach { 0 } else if filled && c.dfkernel.is_some() { 2 } else if c.dikernel.is_some() { 1 } else { 0 };
    if whole {
        WHOLE_HELD[held::KERNEL + kind].fetch_add(1, Ordering::Relaxed);
    }
    let (dk, consts) = match (reach, filled, c.dikernel, c.dfkernel) {
        (true, true, _, Some(k)) => (k, kernel::DF_CONSTS),
        (true, false, Some(k), _) => (k, kernel::DI_CONSTS),
        _ => (dk, kernel::D_CONSTS),
    };
    let blocks = (r.x1 - r.x0 + 15) as u32 >> 4;
    let rows = (r.y1 - r.y0) as u32;
    let cm = crate::CHANNELS.load(Ordering::Relaxed);
    let on = |b: u32| if cm >> b & 1 == 1 { 0xFFu64 } else { 0 };
    let gva = |a: usize| if a == 0 { 0 } else { va + (a - c.block) as u64 };
    let mut u = [0u64; 64];
    u[dslot::FRONT as usize] = va + FRONT_AT as u64;
    u[dslot::BLUE as usize] = va + BLUE_AT as u64;
    let xy = |x: i32, y: i32| (x as u64) | (y as u64) << 16;
    u[dslot::RECT as usize] = xy(r.x0, r.y0) | xy(r.x1, r.y1) << 32;
    u[dslot::GRID as usize] = blocks as u64 | ((1. / blocks as f32).to_bits() as u64) << 32;
    u[dslot::CANVAS as usize] = gva(canvas);
    u[dslot::CANVAS_OFF as usize] = canvas_off.0 as u64 | (canvas_off.1 as u64) << 32;
    u[dslot::TEXT as usize] = gva(text);
    u[dslot::WALL as usize] = gva(wall);
    // The scene alone (`SCENE_ONLY` in `mask`): the capture's job.
    let scene_only = mask & SCENE_ONLY != 0;
    let skip = SKIP.load(Ordering::Acquire) as u64;
    let wall = if skip & 1 != 0 { 0 } else { wall };
    // In a flight to or from an open page the canvas is not the deck's (it holds the page's ground as the page at rest shows it, main.rs `FLY`): no pixel of it is read (bit 5, the measuring bit that reads no canvas).
    let skip = skip | (CANVAS_OUT.load(Ordering::Acquire) as u64) << 1;
    u[dslot::LAYERS as usize] = (skip >> 1 & 31) << 5 | (text != 0) as u64 | ((wall != 0) as u64) << 1 | (ring.is_some() as u64) << 2 | (input.is_some() as u64) << 3 | (scene_only as u64) << 4 | (height as u64) << 32;
    // The input windows docked under the deck (main.rs `DOCK_BUF`): their layer and its rows.
    if let Some((a, y0, y1)) = input {
        u[dslot::INPUT as usize] = gva(a);
        u[dslot::INPUTB as usize] = y0 as u64 | (y1 as u64) << 16;
    }
    if let Some((a, y0, y1, o)) = ring {
        u[dslot::RING as usize] = gva(a);
        u[dslot::RINGB as usize] = (y0 as u64 | (y1 as u64) << 16) | (o as u64) << 32;
    }
    // A puck's flip: its circle alone is written (`dslot::ONLY`), the corner as the arrow table holds it (two's complement words, a corner off the glass negative).
    if let Some((x, y, d)) = only {
        u[dslot::ONLY as usize] = x as u32 as u64 | (y as u32 as u64) << 32;
        u[dslot::ONLY_D as usize] = d as u64;
    }
    // The lifted circle, one more than its entry (`dslot::ONLY_D`'s second word).
    if let Some(k) = lift {
        u[dslot::ONLY_D as usize] |= (k as u64 + 1) << 32;
    }
    u[dslot::TILES as usize] = va + d.tiles as u64;
    u[dslot::TILE_LISTS as usize] = va + (d.tiles + 8 * tw * th) as u64;
    u[dslot::TILES_W as usize] = tw as u64 | (tile_log2 as u64) << 32;
    u[dslot::ITEMS as usize] = va + ITEMS_AT as u64;
    // The edge's curve (preference 8, `circle_edges`): the smoothstep unless the person chose fluor's linear ramp (1).
    u[dslot::ITEMN as usize] = ni as u64 | ((ferros_sys::pref(ferros_sys::PREF_EDGES) != 1) as u64) << 32;
    u[dslot::PUCKS as usize] = ferros_sys::gpu::PUCKS_VA;
    // The open page's orbs: the table's first entries, composed in front of its ring (puck.rs `table`).
    // Their rows: the ring's, or with no ring the band of a page drawn into the canvas (puck.rs `orb_rows`), each within the glass by its maker.
    let fore_rows = ring.map(|(_, y0, y1, _)| (y0, y1)).or(crate::puck::orb_rows()).map_or(0, |(y0, y1)| y0 as u64 | (y1 as u64) << 16);
    u[dslot::FRONTN as usize] = orbs as u64 | fore_rows << 32;
    // The text layer's rows (`text_rows`, each within the glass by the caller): the kernel reads the layer on those alone.
    let band = |b: (i32, i32)| b.0 as u64 | (b.1 as u64) << 16;
    u[dslot::TEXTB as usize] = band(text_rows[0]) | band(text_rows[1]) << 32;
    present_words(c, &mut u, dslot::PLIGHT, dslot::PCODE, Some(dslot::SET), None, None);
    let nu = dslot::RESERVED as usize + consts.len();
    u[dslot::RESERVED as usize..nu].copy_from_slice(consts);
    let mut jobs = [0u64; crate::PHASES];
    let mut nj = 0;
    // The scene alone is one job, into the check's buffer (`CHECK_AT`), row `r.y0` at its start: the kernel stores pixel (x, y) at eight bytes times y · width + x from `PHASE`, so `PHASE` is the buffer less the rows above the rect (the caller keeps the rect's rows inside `SCENE_ROOM`).
    let mask = if scene_only { 1 } else { mask };
    for k in 0..crate::PHASES {
        if mask >> k & 1 == 0 {
            continue;
        }
        u[dslot::PHASE as usize] = if scene_only { (va + CHECK_AT as u64).wrapping_sub((r.y0 as usize * width * 8) as u64) } else { ferros_sys::gpu::PHASES_VA + (k << 24) as u64 };
        u[dslot::SCREEN as usize] = width as u64 | (crate::neon::TURN[k] as u64 | on(0) << 8 | on(1) << 16 | on(2) << 24) << 32;
        // The resource table only with the kernels that sample (`reach`): the one without the circles has no texture instruction.
        match c.q.submit_tabled(&Job { kernel: dk, groups: (rows * blocks, 1), uniforms: &u[..nu] }, if reach { srt } else { None }) {
            Some(j) => {
                jobs[nj] = j;
                nj += 1;
            }
            None => break,
        }
    }
    marks[5] = ferros_sys::now();
    // The hit map's rows while the jobs run (the deck's NEON band, gone 2026-12-14, wrote them with its first phase); a capture changes nothing on the glass, so none for it.
    if !scene_only {
        hit::deck_job(width, height, r);
    }
    let t_hits = ferros_sys::now();
    let mut ok = nj == (mask & 15).count_ones() as usize;
    let flip = FLIP.load(Ordering::Relaxed);
    // The first job's status that was not done, for the kept line below.
    let mut status = None;
    let mut frame_gpu_us = 0;
    for &j in &jobs[..nj] {
        let e = c.q.wait(j);
        ok &= e.status == S_DONE;
        if e.status != S_DONE && status.is_none() {
            status = Some(e.status);
        }
        let us = e.gpu_ticks().unwrap_or(0) * 1_000_000 / ferros_sys::freq();
        frame_gpu_us += us;
        DECK_GPU_US.fetch_add(us, Ordering::Relaxed);
        if whole {
            WHOLE_JOBS.fetch_add(1, Ordering::Relaxed);
            WHOLE_GPU_US.fetch_add(us, Ordering::Relaxed);
        }
        // Every job by its kernel, with its pixels (`kernel_stats`): a pan's rect is the changed circles', seldom the whole glass to the pixel, so the kernels are compared by the pixel.
        BY_KERNEL[kind][0].fetch_add(1, Ordering::Relaxed);
        BY_KERNEL[kind][1].fetch_add(((r.x1 - r.x0) * (r.y1 - r.y0)) as u64, Ordering::Relaxed);
        BY_KERNEL[kind][2].fetch_add(us, Ordering::Relaxed);
        if flip {
            FLIP_GPU_US.fetch_add(us, Ordering::Relaxed);
        } else {
            FRAME_GPU_US.fetch_add(us, Ordering::Relaxed);
        }
    }
    if !ok {
        // The service gone is no fault of a square's: the circles stay the GPU's, and the cause is `Starting`, a setup under way.
        if service_ended(c) {
            return deck_held(Held::Starting, || alloc::string::String::from("the GPU service ended and the display's GPU side is being set up again"));
        }
        let reopened = c.q.reopen();
        // The circles go to their icons, and come back after twice as many composed frames as the last time (`ARROWS_BACK`).
        let back = if reach { 1u64 << ARROWS_FAILS.fetch_add(1, Ordering::AcqRel) + 1 } else { 0 };
        if reach {
            ARROWS_FAILED.store(true, Ordering::Release);
            ARROWS_BACK.store(back, Ordering::Release);
        }
        // Kept in the flash log (`ferros-bridge log kept`), not only said on the console: a production device keeps no console, and this frame is not composed (the release session, 2026-12-09: "make it loud").
        return deck_held(Held::Job, || {
            let why = match status {
                Some(st) => alloc::format!("job status A#{st}"),
                None => alloc::format!("A#{nj} of A#{} jobs submitted", (mask & 15).count_ones()),
            };
            let mut circles = alloc::string::String::new();
            if reach {
                let _ = core::fmt::Write::write_fmt(&mut circles, format_args!("; it composed the pucks' circles: they show their icons for the next A#{back} composed deck frames, then the GPU is given them again; its squares:"));
                // Each square the job could read (ordinal 15, 2026-12-09: a fault past a slot's first frame, which no line placed): its slot, where in it, its side, the frames it lies in and the frames the tables map.
                for n in 0..ni {
                    let e = &table[n * ITEM_WORDS as usize..];
                    if e[item::RESAMPLE as usize] & item::OWN != 0 {
                        continue;
                    }
                    let (base, within, side) = (crate::puck::base_of(n), e[item::SQUARE as usize] as u64 * 8, e[item::SIDE as usize] as u64);
                    let _ = core::fmt::Write::write_fmt(&mut circles, format_args!(" at G#{base:X} + G#{within:X} side A#{side}, ending G#{:X} past its place's start;", within + ferros_puck::square_bytes(side)));
                }
            }
            alloc::format!("{} ({why}) over A#{} by A#{} pixels of A#{} phases; the queue opened again: {}{circles}", Held::Job.words(), r.x1 - r.x0, r.y1 - r.y0, (mask & 15).count_ones(), if reopened { "yes" } else { "no" })
        });
    }
    if ARROWS_BACK.load(Ordering::Acquire) != 0 {
        if ARROWS_BACK.fetch_sub(1, Ordering::AcqRel) == 1 {
            // The wait after a failed job is over: the circles are the GPU's again, and the deck is drawn again whole so each goes to it (puck.rs `arrow`).
            let fails = ARROWS_FAILS.load(Ordering::Acquire);
            ARROWS_FAILED.store(false, Ordering::Release);
            ARROWS_CLEAN.store(1 << fails, Ordering::Release);
            ferros_sys::console_flash(unsafe { GRANTS }, alloc::format!("display: the pucks' circles are given to the GPU again, after A#{fails} failed jobs in a row with them\n").as_bytes());
            crate::puck::redraw(1);
        }
    } else if reach && ARROWS_CLEAN.load(Ordering::Acquire) != 0 && ARROWS_CLEAN.fetch_sub(1, Ordering::AcqRel) == 1 {
        // As many jobs with circles done as the wait was: the fault is taken to be gone, and the next failure waits its two frames again.
        ARROWS_FAILS.store(0, Ordering::Release);
    }
    deck_taken();
    // The first deck frame the GPU composed since the display started, said once: the console's own time beside it is when the deck first had pixels in a phase (measuring the boot, owner 2026-12-11: "We're way over 1s from boot to deck"). The layer shows that phase at its next flip.
    if !DECK_FIRST.swap(true, Ordering::Relaxed) {
        ferros_sys::console(unsafe { crate::PANIC_GRANTS }, alloc::format!("display: the deck's first frame composed on the GPU: A#{} by A#{} pixels into A#{} phases, A#{} us from the call\n", r.x1 - r.x0, r.y1 - r.y0, (mask & 15).count_ones(), crate::us_since(t0)).as_bytes());
    }
    deck_taken();
    DECK_JOBS.fetch_add(nj as u64, Ordering::Relaxed);
    DECK_CPU_US.fetch_add((t_hits - t0) * 1_000_000 / ferros_sys::freq(), Ordering::Relaxed);
    if flip {
        FLIP_JOBS.fetch_add(nj as u64, Ordering::Relaxed);
        FLIP_PX.fetch_add(nj as u64 * ((r.x1 - r.x0) * (r.y1 - r.y0)) as u64, Ordering::Relaxed);
        FLIP_CPU_US.fetch_add((t_hits - t0) * 1_000_000 / ferros_sys::freq(), Ordering::Relaxed);
    }
    DECK_WALL_US.fetch_add(crate::us_since(t0), Ordering::Relaxed);
    DECK_FRAMES.fetch_add(1, Ordering::Relaxed);
    // The motion's trail (`TRAIL`): this frame's own numbers, a circle's flip or not.
    {
        let end = ferros_sys::now();
        let us = |t: u64| (t * 1_000_000 / ferros_sys::freq()) as u32;
        // SAFETY: the render thread's alone (this function and `trail` run on it).
        let t = unsafe { &mut *(&raw mut TRAIL) };
        // WHY the test: the trail keeps a motion's first frames in the room it has and counts the rest (`t.1` goes on), a measure's record and no part of what is drawn; without it the write would run past the array.
        if t.1 < t.0.len() {
            t.0[t.1] = [flip as u32 | (kind as u32) << 1 | (mask & 15) << 4, ((r.x1 - r.x0) * (r.y1 - r.y0)) as u32 / 1000, frame_gpu_us as u32, us(end - t0), us(t_hits - marks[5]), us(t0.wrapping_sub(t.2))];
        }
        t.1 += 1;
        t.2 = end;
    }
    // Every frame that is not a circle's flip, by its parts (`frame_parts`; measuring a pack, 2026-12-23, whose frames cover two thirds of the glass and so were in none of the whole glass's sums below).
    if !flip {
        let end = ferros_sys::now();
        let ends = [marks[0], marks[1], marks[2], marks[4], marks[5], t_hits, end];
        let starts = [t0, marks[0], marks[1], marks[3], marks[4], marks[5], t_hits];
        for k in 0..7 {
            FRAME_PARTS[k].fetch_add(ends[k] - starts[k], Ordering::Relaxed);
        }
        FRAME_PARTS[7].fetch_add(1, Ordering::Relaxed);
        FRAME_PARTS[8].fetch_add(nj as u64, Ordering::Relaxed);
        FRAME_PARTS[9].fetch_add(((r.x1 - r.x0) * (r.y1 - r.y0)) as u64, Ordering::Relaxed);
        FRAME_PARTS[10].fetch_add(end - t0, Ordering::Relaxed);
    }
    if whole {
        WHOLE_FRAMES.fetch_add(1, Ordering::Relaxed);
        WHOLE_WALL_US.fetch_add(crate::us_since(t0), Ordering::Relaxed);
        // The frame's parts, ticks: the front and the present's sets, the tables, the tile lists, the textures, the uniforms and the submits, the hit map, the wait for the jobs.
        marks[6] = ferros_sys::now();
        let ends = [marks[0], marks[1], marks[2], marks[4], marks[5], t_hits, marks[6]];
        let starts = [t0, marks[0], marks[1], marks[3], marks[4], marks[5], t_hits];
        for k in 0..held::PARTS_N {
            WHOLE_HELD[held::PARTS + k].fetch_add(ends[k] - starts[k], Ordering::Relaxed);
        }
    }
    true
}

/// The deck's frames that are not a circle's flip, summed since the last read (`frame_parts`): seven parts in ticks (the front and the present's sets, the tables, the tile lists, the textures, the uniforms and the submits, the hit map, the wait for the jobs), then the frames, their jobs, their pixels and their whole time in ticks.
static FRAME_PARTS: [AtomicU64; 11] = [const { AtomicU64::new(0) }; 11];

/// The GPU's own time in those frames' jobs, µs (the service's count of each job's run): what is left of the wait is the job not yet started or its landing.
static FRAME_GPU_US: AtomicU64 = AtomicU64::new(0);

/// A motion's trail (measuring; owner, 2026-12-23: "The pack to fit almost always jitters"; komodo on d20c91ce: a pack's 15 deck frames took 30 jobs and its sums mixed camera frames, whole redraws and owed phases, so no one frame's cost could be read from them): each deck frame's own numbers in the order they ran, the first 64 of a motion, the count of all of them, and the last one's end in ticks.
/// A frame: bit 0 a circle's flip, bits 1 and 2 its kernel (0 plain, 1 circles, 2 fills), bits 4 to 7 the phases it wrote; its thousands of pixels; the GPU's own µs; its whole µs from the call; the hit map's µs; the µs from the frame before's end to its call.
static mut TRAIL: ([[u32; 6]; 64], usize, u64) = ([[0; 6]; 64], 0, 0);

/// The trail since the last read: the frames kept and the count of all of them, and the trail emptied (main.rs, a motion's lines).
pub fn trail() -> ([[u32; 6]; 64], usize) {
    // SAFETY: the render thread's alone.
    let t = unsafe { &mut *(&raw mut TRAIL) };
    let out = (t.0, t.1);
    t.1 = 0;
    out
}

/// Those sums, taken and reset (main.rs, a motion's line), and the GPU's own µs.
pub fn frame_parts() -> ([u64; 11], u64) {
    (core::array::from_fn(|k| FRAME_PARTS[k].swap(0, Ordering::Relaxed)), FRAME_GPU_US.swap(0, Ordering::Relaxed))
}

/// The deck's frames in a row the GPU did not take (`deck_held`), and when the first of them was (counter ticks). The render thread's alone.
static mut HELD: (u64, u64) = (0, 0);
/// Why the last of them was not taken, and whether the GPU ever took a deck frame from the service it now has (`deck_taken`; false again when that service ended, `service_ended`). The render thread's alone.
static mut HELD_WHY: Held = Held::Starting;
static mut TAKEN: bool = false;

/// Why the GPU did not take a deck frame: each cause's words open its kept line (`deck_held`) and are the ones the notice on the glass shows (main.rs `notice_draw`), so what the person reads out is what the flash log holds.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Held {
    Off,
    /// The setup under way (`gpu_thread`): ends ready or failed.
    Starting,
    Failed,
    NoQueue,
    NoKernel,
    NoBlock,
    Outside,
    Job,
    /// A window's frame (`compose`): its surface not yet in the GPU's view, asked for; ends named.
    View,
    /// A window's frame: its jobs failed, the second try too.
    WindowJob,
    /// A window's frame: a kernel it needs was not loaded, or its layers are in no block.
    WindowKernel,
}

impl Held {
    /// The cause in the log's words, English as every kept line is.
    pub fn words(self) -> &'static str {
        match self {
            Held::Off => "the GPU compose is switched off (op 86)",
            Held::Starting => "the GPU is not ready for the display: its setup is not yet done",
            Held::Failed => "the GPU is not ready for the display: its setup failed",
            Held::NoQueue => "the GPU is ready with no queue of the display's",
            Held::NoKernel => "the deck's kernel was not loaded",
            Held::NoBlock => "the deck's layers are not in a GPU block (none at the display's start)",
            Held::Outside => "a layer lies outside the GPU block",
            Held::Job => "a GPU deck job failed",
            Held::View => "a window's surface is not in the GPU's view yet (asked for)",
            Held::WindowJob => "a GPU job of a window's frame failed, and again when sent once more",
            Held::WindowKernel => "a window's frame needs a kernel that was not loaded, or a layer in no GPU block",
        }
    }
}

/// The cause to tell the person on the glass (main.rs, the notice): the last deck frame asked was not taken, and the GPU has never taken one from the service it now has (for this display's life, or since that service took an ended one's place: `service_ended`).
/// None once a deck frame was composed by it: the glass then holds a real deck frame, and a later refusal keeps its line alone.
/// None while the setup is under way (`Held::Starting`): a start whose attest ends before the GPU is ready would show the notice for the frames until it is, on a GPU that is coming up.
pub fn untaken() -> Option<Held> {
    // SAFETY: the render thread's alone, as `deck_held`.
    let (run, why, taken) = unsafe { (HELD.0, HELD_WHY, TAKEN) };
    if taken || run == 0 || why == Held::Starting { None } else { Some(why) }
}

/// A deck frame the GPU did not take: false for `deck`'s caller.
/// One kept line for the first of a run (`why`, with its numbers, opening with `cause`'s words), none for the rest: the frame stays owed and is asked again at every pass that would publish it, and a line each would fill the flash log.
/// The cause is kept at every one (a word, no heap): a run that began before the setup's end may go on after its failure.
fn deck_held(cause: Held, why: impl FnOnce() -> alloc::string::String) -> bool {
    // SAFETY: the render thread's alone, as `deck` is.
    unsafe { HELD_WHY = cause };
    let h = unsafe { &mut *(&raw mut HELD) };
    if h.0 == 0 {
        h.1 = ferros_sys::now();
        // The cause is worded only for the line: the heap is a bump (main.rs `ALLOC`), and a run may be long.
        let why = why();
        ferros_sys::console_flash(unsafe { GRANTS }, alloc::format!("display: a deck frame was not composed: {why}. Nothing is composed on the CPU: the glass keeps what it shows and the frame is owed until the GPU takes it\n").as_bytes());
    }
    h.0 += 1;
    false
}

/// A deck frame the GPU took: after a run it did not (`deck_held`), one kept line of how many and how long ago the first was (under a window no deck frame is asked for, so the time is not all the GPU's).
fn deck_taken() {
    // SAFETY: as `deck_held`.
    let h = unsafe { &mut *(&raw mut HELD) };
    unsafe { TAKEN = true };
    if h.0 != 0 {
        ferros_sys::console_flash(unsafe { GRANTS }, alloc::format!("display: the GPU composes the deck again: A#{} frames were not composed, the first A#{} ms ago\n", h.0, crate::us_since(h.1) / 1000).as_bytes());
        *h = (0, 0);
    }
}

/// The deck's GPU frames since the line last said them (`deck_stats`): frames, jobs, the GPU's own µs summed, the render thread's own µs (the front, the uniforms, the hit map) and the wall µs from the call to the last job's end.
static DECK_FRAMES: AtomicU64 = AtomicU64::new(0);
static DECK_JOBS: AtomicU64 = AtomicU64::new(0);
static DECK_GPU_US: AtomicU64 = AtomicU64::new(0);
static DECK_CPU_US: AtomicU64 = AtomicU64::new(0);
static DECK_WALL_US: AtomicU64 = AtomicU64::new(0);

/// The same for the jobs over the whole glass alone (a moving frame's; the line above averages them with the flips' small jobs, which is how 2.8 ms a job read beside a publish of 6 to 8): frames, jobs, the GPU's µs, the wall µs, the tile lists' entries and the µs making them.
static WHOLE_FRAMES: AtomicU64 = AtomicU64::new(0);
static WHOLE_JOBS: AtomicU64 = AtomicU64::new(0);
static WHOLE_GPU_US: AtomicU64 = AtomicU64::new(0);
static WHOLE_WALL_US: AtomicU64 = AtomicU64::new(0);
static WHOLE_LISTS: AtomicU64 = AtomicU64::new(0);
static WHOLE_LISTS_US: AtomicU64 = AtomicU64::new(0);

/// What the whole frames held and where their time went, summed since `whole_held` last took them (measuring the pans, owner 2026-12-13: "Go on ... stats line to troubleshoot our slow pans"; a deck some 11% larger cost about twice a frame with no measured cause).
/// The places in `WHOLE_HELD`: the circles and how many have a fill, the glows, the circles' and the glows' boxes' pixels on the glass (boxes that overlap counted each), the tiles that name anything, the circles and the glows the lists name, the longest list (a maximum, not a sum), the frames by kernel (plain, circles, fills), then the frame's parts in ticks.
pub mod held {
    pub const CIRCLES: usize = 0;
    pub const FILLED: usize = 1;
    pub const GLOWS: usize = 2;
    pub const CIRCLE_PX: usize = 3;
    pub const GLOW_PX: usize = 4;
    pub const TILES_LISTED: usize = 5;
    pub const LIST_CIRCLES: usize = 6;
    pub const LIST_GLOWS: usize = 7;
    pub const LONGEST: usize = 8;
    pub const KERNEL: usize = 9;
    pub const PARTS: usize = 12;
    pub const PARTS_N: usize = 7;
    pub const N: usize = PARTS + PARTS_N;
}
static WHOLE_HELD: [AtomicU64; held::N] = [const { AtomicU64::new(0) }; held::N];

/// The deck's jobs by kernel (plain, circles, fills) since `kernel_stats` last took them: jobs, their pixels, the GPU's µs.
static BY_KERNEL: [[AtomicU64; 3]; 3] = [const { [const { AtomicU64::new(0) }; 3] }; 3];

/// `BY_KERNEL`, taken and reset (main.rs's line with the deck's): for each kernel its jobs, pixels and the GPU's µs.
pub fn kernel_stats() -> [[u64; 3]; 3] {
    core::array::from_fn(|k| core::array::from_fn(|j| BY_KERNEL[k][j].swap(0, Ordering::Relaxed)))
}

/// `WHOLE_HELD`, taken and reset (main.rs's line, after `whole_stats`' frames): the sums as they are, the parts in µs summed.
pub fn whole_held() -> [u64; held::N] {
    let mut out = [0u64; held::N];
    for (k, o) in out.iter_mut().enumerate() {
        *o = WHOLE_HELD[k].swap(0, Ordering::Relaxed);
        if k >= held::PARTS {
            *o = *o * 1_000_000 / ferros_sys::freq();
        }
    }
    out
}

/// The whole frames' part of the deck's line, taken and reset: (frames, jobs, mean GPU µs a job, mean wall µs a frame, mean entries a frame's lists hold, mean µs making them, the tiles' side log 2 now | what the jobs leave out << 8).
pub fn whole_stats() -> (u64, u64, u64, u64, u64, u64, u32) {
    let f = WHOLE_FRAMES.swap(0, Ordering::Relaxed);
    let j = WHOLE_JOBS.swap(0, Ordering::Relaxed);
    let take = |a: &AtomicU64| a.swap(0, Ordering::Relaxed);
    // WHY the max: as `deck_stats`, a second with no whole frame has no mean.
    (f, j, take(&WHOLE_GPU_US) / j.max(1), take(&WHOLE_WALL_US) / f.max(1), take(&WHOLE_LISTS) / f.max(1), take(&WHOLE_LISTS_US) / f.max(1), TILE_NOW.load(Ordering::Acquire) | SKIP.load(Ordering::Acquire) << 8 | (nearest() as u32) << 16)
}

/// The deck's line's part, taken and reset: (frames, jobs, mean GPU µs a job, mean CPU µs a frame, mean wall µs a frame).
pub fn deck_stats() -> (u64, u64, u64, u64, u64) {
    let f = DECK_FRAMES.swap(0, Ordering::Relaxed);
    let j = DECK_JOBS.swap(0, Ordering::Relaxed);
    let g = DECK_GPU_US.swap(0, Ordering::Relaxed);
    let c = DECK_CPU_US.swap(0, Ordering::Relaxed);
    let w = DECK_WALL_US.swap(0, Ordering::Relaxed);
    // WHY the max: a second with no deck frame has no mean, and a divide by 0 would panic the display.
    (f, j, g / j.max(1), c / f.max(1), w / f.max(1))
}

/// The stats line's part (main.rs's once-a-second line), taken and reset: (jobs, their mean GPU µs, their mean round µs, frames the GPU did not compose, owed).
pub fn stats() -> (u64, u64, u64, u64) {
    let j = JOBS.swap(0, Ordering::Relaxed);
    let g = JOB_US.swap(0, Ordering::Relaxed);
    let r = ROUND_US.swap(0, Ordering::Relaxed);
    (j, g / j.max(1), r / j.max(1), NEON_FRAMES.swap(0, Ordering::Relaxed))
}

// ---- the front layer ----

/// What the front layer was made from (`front_update`): the full screen switch, the mask's colour, the glass plan, the bars' rows, the screen; and the bars' rows changed since (`bars_changed`).
static mut FRONT_KEY: [u64; 6] = [u64::MAX; 6];
static mut BAR_DIRTY: [(usize, usize); 2] = [(0, 0); 2];

/// The bars swapped (main.rs, the pass's top): their changed rects' rows made again before the next job reads them. The render thread's.
pub fn bars_changed(r: [draw::Rect; 2]) {
    for (i, r) in r.iter().enumerate() {
        if !r.is_empty() {
            let d = unsafe { &mut (*(&raw mut BAR_DIRTY))[i] };
            *d = if d.0 == d.1 { (r.y0 as usize, r.y1 as usize) } else { (d.0.min(r.y0 as usize), d.1.max(r.y1 as usize)) };
        }
    }
}

fn front_update(width: usize, height: usize) {
    let key = unsafe { [crate::FULL as u64, edge_mask(), crate::GLASS_ROWS as u64, crate::BAR_TOP as u64, crate::CHROME_BOT as u64, (width as u64) << 32 | height as u64] };
    let (all, dirty) = unsafe { (FRONT_KEY != key, BAR_DIRTY) };
    let Some(c) = (unsafe { (*(&raw const CTX)).as_ref() }) else { return };
    // SAFETY: the front layer is W H u64 from FRONT_AT, inside the block (gpu_layout.rs); the render thread is its one writer, and no job runs while it writes (`compose` waits for each).
    let front = unsafe { core::slice::from_raw_parts_mut((c.block + FRONT_AT) as *mut u64, width * height) };
    let mut make = |a: usize, b: usize| {
        for y in a..b.min(height) {
            front_row(y, width, height, &mut front[y * width..(y + 1) * width]);
        }
        // Gated whole, so the device's closure takes in nothing more than it did.
        #[cfg(target_arch = "wasm32")]
        {
            // WHY the min: as the loop's, `b` being the caller's row past the last and the layer ending at `height`.
            let b = b.min(height);
            if a < b {
                ferros_sys::gpu::wrote((c.block + FRONT_AT + a * width * 8) as *const u8, (b - a) * width * 8);
            }
        }
    };
    if all {
        make(0, height);
        unsafe { FRONT_KEY = key };
    } else {
        for d in dirty {
            make(d.0, d.1);
        }
    }
    unsafe { BAR_DIRTY = [(0, 0); 2] };
}

/// Row y of the front layer: what main.rs `publish_app_rows` composes in front of the scene on that row (the glass's edge and the hole's knockout `glass_front`, the bars `bars_front`), up to the scene, as (channels, what of the scene shows); `PASS` on every column nothing is in front of.
fn front_row(y: usize, width: usize, height: usize, out: &mut [u64]) {
    let rows = unsafe { core::slice::from_raw_parts(crate::GLASS_ROWS as *const GlassRow, height + 1) };
    let g = &rows[y];
    let (first, next) = (g.first as usize, rows[y + 1].first as usize);
    let (ml, mr) = (g.mask_l as usize, g.mask_r as usize);
    let ((bl, br), bw) = bar_line(y, width, height);
    if !(ml > 0 || mr < width || first != next || bl < br) {
        out.fill(PASS);
        return;
    }
    let plan = unsafe { core::slice::from_raw_parts(crate::GLASS_PX as *const (u16, u16, u16, u16), next) };
    let edge_px = &plan[first..next];
    let (el, er) = edge_cols(g, edge_px, width);
    let (hl, hr) = (g.hole_l as usize, g.hole_r as usize);
    for (x, o) in out.iter_mut().enumerate() {
        let bars = x >= bl && x < br;
        let hole = x >= hl && x < hr;
        *o = if !(x < el || x >= er || bars || hole) {
            PASS
        } else {
            let c = if bars { bw[x] } else { CLEAR };
            if x >= el && x < er && !hole { front_bars(c) } else { front_glass(x, g, edge_px, c) }
        };
    }
}

/// main.rs `bars_front` up to the scene.
fn front_bars(c: u64) -> u64 {
    if c >> 63 != 0 { PASS } else { (c & ((1 << 48) - 1)) | trans(c) << 49 }
}

/// main.rs `glass_front` up to the scene: the mask where it is whole (its channels and no-dither bit, nothing of the scene), `PASS` where nothing is in front, else the edge (its coverage and hairline) and the bars' pixel `c` composed front to back (`under_pm`) with what of the scene still shows.
fn front_glass(x: usize, g: &GlassRow, edge_px: &[(u16, u16, u16, u16)], c: u64) -> u64 {
    let mask = edge_mask();
    let whole = mask & ((1 << 49) - 1);
    if x < g.mask_l as usize || x >= g.mask_r as usize {
        return whole;
    }
    let (hl, hr) = (g.hole_l as usize, g.hole_r as usize);
    let (edge_px, hole_px) = edge_px.split_at(edge_px.len() - (hr - hl));
    // As `glass_front`: inside the knockout's columns `x - hl` indexes the hole's pixels, one a column.
    let edge = if x >= hl && x < hr {
        let e = &hole_px[x - hl];
        if e.2 == 0 {
            return whole;
        }
        Some(e)
    } else {
        edge_px.iter().find(|e| e.0 as usize == x)
    };
    if edge.is_none() && c >> 63 != 0 {
        return PASS;
    }
    let (mut acc, mut t) = (0u64, 16384u64);
    if let Some(&(_, _, cov, h)) = edge {
        acc = scale_q16(mask, 65536 - q16(cov));
        t = q16(cov) >> 2;
        (acc, t) = under_pm(acc, t, scale_q16(mask, q16(h)), 16384 - (q16(h) >> 2));
    }
    if c >> 63 == 0 {
        (acc, t) = under_pm(acc, t, c & ((1 << 48) - 1), trans(c));
    }
    acc | t << 49
}

// ---- the check (op 86's 4) ----

/// The gate of GPU-COMPOSE step 2: phase `k` (published by NEON just before, the whole screen) composed again by the GPU into the block (`CHECK_AT`) and compared word for word. → (words that differ, the first's index, NEON's word there, the GPU's), or None when the GPU does not compose this frame.
pub fn check(k: usize, width: usize, height: usize) -> Option<(u64, u64, u32, u32)> {
    if STATE.load(Ordering::Acquire) != READY {
        return None;
    }
    let (wins, n) = eligible(width, height).ok()?;
    // A layered window's frame is not checked here: its noise on the GPU is another generator than NEON's (layered.rs), so the two frames differ by design.
    if wins[..n].iter().any(|w| w.kind == Kind::Noise || w.kind == Kind::Black) {
        return None;
    }
    let named = VIEW_NAMED.load(Ordering::Acquire);
    if wins[..n].iter().filter(|w| w.card.is_none()).any(|w| (named >> (4 * w.slot)) & 15 != live_gen(w.slot) as u64) {
        return None;
    }
    front_update(width, height);
    let c = unsafe { (*(&raw mut CTX)).as_mut() }?;
    present_update(c);
    let va = ferros_sys::gpu::ARENA_VA;
    let blocks = (width as u32 + 15) >> 4;
    let cm = crate::CHANNELS.load(Ordering::Relaxed);
    let on = |b: u32| if cm >> b & 1 == 1 { 0xFFu64 } else { 0 };
    let mut u = [0u64; 64];
    u[slot::PHASE as usize] = va + CHECK_AT as u64;
    u[slot::FRONT as usize] = va + FRONT_AT as u64;
    u[slot::BLUE as usize] = va + BLUE_AT as u64;
    u[slot::RECT as usize] = (width as u64 | (height as u64) << 16) << 32;
    u[slot::GRID as usize] = blocks as u64 | ((1. / blocks as f32).to_bits() as u64) << 32;
    u[slot::SCREEN as usize] = width as u64 | (crate::neon::TURN[k] as u64 | on(0) << 8 | on(1) << 16 | on(2) << 24) << 32;
    table_put(c, &wins[..n], &mut u);
    #[cfg(target_arch = "wasm32")]
    for w in wins[..n].iter().filter(|w| w.card.is_none()) {
        ferros_sys::gpu::wrote(unsafe { (crate::SURFS + w.slot * ferros_sys::SURFACE_BYTES + crate::PORCH) as *const u8 }, width * height * 8);
    }
    present_words(c, &mut u, slot::PLIGHT, slot::PCODE, Some(slot::SET), Some(slot::SET_ABS), None);
    let nu = slot::RESERVED as usize + kernel::CONSTS.len();
    u[slot::RESERVED as usize..nu].copy_from_slice(kernel::CONSTS);
    let j = c.q.submit(&Job { kernel: c.kernel, groups: (height as u32 * blocks, 1), uniforms: &u[..nu] })?;
    let e = c.q.wait(j);
    if e.status != S_DONE {
        if !service_ended(c) {
            c.q.reopen();
        }
        return None;
    }
    // SAFETY: the check's words lie in the block (gpu_layout.rs), the phase's in the phases (main.rs `phase_slice`), both W H u32.
    let got = unsafe { core::slice::from_raw_parts((c.block + CHECK_AT) as *const u32, width * height) };
    let want = crate::phase_slice(k, width * height);
    let mut diff = (0u64, 0u64, 0u32, 0u32);
    for (i, (&a, &b)) in want.iter().zip(got).enumerate() {
        if a != b {
            if diff.0 == 0 {
                diff = (0, i as u64, a, b);
            }
            diff.0 += 1;
        }
    }
    Some(diff)
}

/// A check asked (op 86's 4), taken by the next publish of one phase (`check_take`).
static CHECK: AtomicBool = AtomicBool::new(false);

pub fn check_next() {
    CHECK.store(true, Ordering::Release);
}

/// The phase to check after this publish, when one was asked and this publish writes one phase: it goes to NEON, then the GPU composes it again (`check_say`).
pub fn check_take(mask: u32) -> Option<usize> {
    (mask.count_ones() == 1 && STATE.load(Ordering::Acquire) == READY && CHECK.swap(false, Ordering::AcqRel)).then(|| mask.trailing_zeros() as usize)
}

/// The check's line on the console.
pub fn check_say(k: usize, width: usize, height: usize) {
    let mut l = crate::Log { grants: unsafe { GRANTS }, buf: [0; 256], n: 0 };
    match check(k, width, height) {
        Some((n, at, a, b)) => {
            l.s(b"display: GPU compose check, phase A#");
            l.dec(k as u64);
            l.s(b": A#");
            l.dec(n);
            l.s(b" of A#");
            l.dec((width * height) as u64);
            l.s(b" words differ from NEON's");
            if n != 0 {
                l.s(b" (the first at A#");
                l.dec(at);
                l.s(b": NEON G#");
                l.hex(a);
                l.s(b", the GPU G#");
                l.hex(b);
                l.s(b")");
            }
            l.s(b"\n");
        }
        None => l.s(b"display: GPU compose check: the GPU does not compose this frame (step 2's windows, the view, or a failed job)\n"),
    }
    l.flush();
}

// ---- the crossover (GPU-COMPOSE.md knob 0, section 1.6, step 3) ----

/// A path's cost as the render thread measures it, a + b · pixels (µs): `a` what a frame costs before its first pixel (on the GPU the queue's round and the cores' wake; on NEON the workers' wake), followed by the small frames' wall times; `b` each pixel's share, followed by the large frames' (`a` taken off first). Each an average that halves an old frame's weight every 2^4 frames, so the line follows the clocks, the heat and the contention by itself, and nobody picks it. Seeded from compbench (GPU-KISTS.md section 3, "Small damage") until the display's own frames replace it.
#[derive(Clone, Copy)]
struct Cost {
    a: f32,
    b: f32,
}
/// NEON's and the GPU's costs (the render thread's alone).
static mut COSTS: [Cost; 3] = [Cost { a: 64., b: 1. / 1024. }, Cost { a: 512., b: 1. / 2048. }, Cost { a: 512., b: 1. / 512. }];
/// Frames under 2^14 pixels feed `a`, frames over 2^18 feed `b`.
const SMALL: u32 = 14;
const LARGE: u32 = 18;
/// How fast the averages forget: 2^-4 of a new frame each.
const FORGET: f32 = 1. / (1 << 4) as f32;

/// A frame's wall time on path `p` (0 NEON, 1 the GPU) taken into its cost.
fn cost_add(p: usize, px: u64, us: u64) {
    let c = unsafe { &mut (*(&raw mut COSTS))[p] };
    let us = us as f32;
    if px < 1 << SMALL {
        c.a += (us - c.a) * FORGET;
    } else if px > 1 << LARGE {
        let b = (us - c.a) / px as f32;
        // A large frame faster than the fixed part says nothing of the pixels' share (a fluke of the clocks): left out, so `b` stays positive.
        if b > 0. {
            c.b += (b - c.b) * FORGET;
        }
    }
}

/// A NEON publish's wall time while the GPU compose is on (main.rs `publish_app_mask`): into NEON's cost.
pub fn neon_took(r: draw::Rect, mask: u32, us: u64) {
    if ON.load(Ordering::Acquire) && STATE.load(Ordering::Acquire) == READY {
        cost_add(0, ((r.x1 - r.x0) * (r.y1 - r.y0)) as u64 * (mask & 15).count_ones() as u64, us);
    }
}

/// The costs now, for the stats line: NEON's (the frames the GPU's compose does not take, `eligible`) and the GPU's (a µs, b ns a pixel). Measured and said; nothing chooses by them.
pub fn costs() -> [(u64, u64); 2] {
    let c = unsafe { *(&raw const COSTS) };
    [0, 1].map(|p| (c[p].a as u64, (c[p].b * 1000.) as u64))
}

// ---- the layered window (step 4) ----

/// The bake's tables in the block when the bake has changed since they were copied (a brightness change, `rebake`): each code's light (f16) and the code table, as bake.rs holds them, for the layered kernel's noise.
fn tables_update(c: &mut Ctx) {
    let g = crate::bake::generation();
    if c.tables == g {
        return;
    }
    let (light, code) = crate::bake::now().tables();
    // SAFETY: both tables lie in the block (gpu_layout.rs `LIGHT_AT`, `CODE_AT`, room for 2^16 u16 and 2^12 + 2 f32), and no job reads them while the render thread writes (each job is waited for).
    unsafe {
        core::slice::from_raw_parts_mut((c.block + LIGHT_AT) as *mut u16, light.len()).copy_from_slice(light);
        core::slice::from_raw_parts_mut((c.block + CODE_AT) as *mut f32, code.len()).copy_from_slice(code);
        ferros_sys::gpu::wrote((c.block + LIGHT_AT) as *const u8, 2 * light.len());
        ferros_sys::gpu::wrote((c.block + CODE_AT) as *const u8, 4 * code.len());
    }
    c.tables = g;
}

/// fluor's `widen_mask` and `widen_base` (fluor noise.rs, private there; GPU-COMPOSE.md 3.4 asks fluor to make them public): a byte a channel as the walk's 16-bit lanes, R in bits 32-47.
fn widen_mask(m8: u32) -> u64 {
    let lane = |s: u32| ((((m8 >> s) & 0xFF) as u64) << 8) | 0xFF;
    (lane(16) << 32) | (lane(8) << 16) | lane(0)
}
fn widen_base(b8: u32) -> u64 {
    let lane = |s: u32| (((b8 >> s) & 0xFF) as u64) << 8;
    (lane(16) << 32) | (lane(8) << 16) | lane(0)
}

/// The layered kernel's words for rect `r` and noise `nz` into `u` (gpu_layout.rs `lslot`): the rect, the grid's sides and reach about the noise's axis, the noise's parameters (or none: its clip empty, its axis the screen's middle, which the kernel's sides still follow) and the bake's tables. → the job's workgroups, a row a side.
fn noise_words(u: &mut [u64; 64], nz: Option<crate::layered::Noise>, r: draw::Rect, width: usize, height: usize) -> u32 {
    use crate::gpu_layout::lslot as ls;
    let va = ferros_sys::gpu::ARENA_VA;
    let pair = |a: u64, b: u64| a | b << 32;
    let xy = |x: i32, y: i32| (x as u64) | (y as u64) << 16;
    u[ls::RECT as usize] = pair(xy(r.x0, r.y0), xy(r.x1, r.y1));
    let axis = nz.map_or(width / 2, |n| n.axis) as i32;
    let rows = (r.y1 - r.y0) as u64;
    // Each side of the axis the owed rect reaches, and how far from it.
    let (right, left) = (r.x1 > axis, r.x0 < axis);
    let steps = (if right { (r.x1 - axis) as u64 } else { 0 }, if left { (axis - r.x0) as u64 } else { 0 });
    let sides = right as u64 + left as u64;
    u[ls::SIDE as usize] = pair(!right as u64, rows);
    u[ls::STEPS as usize] = pair(steps.0, steps.1);
    u[ls::AXIS as usize] = pair(axis as u64, nz.map_or(0, |n| n.scroll) as u64);
    u[ls::TEX as usize] = pair(height as u64, nz.map_or(0, |n| n.frame) as u64);
    u[ls::MASK as usize] = widen_mask(fluor::theme::BG_MASK);
    u[ls::SPECKLE as usize] = widen_mask(fluor::theme::BG_SPECKLE);
    u[ls::BASE as usize] = widen_base(nz.map_or(fluor::theme::BG_BASE, |n| n.base));
    u[ls::SHIMMER as usize] = (nz.map_or(0, |n| n.shimmer) as u64) << 8;
    u[ls::CLIP as usize] = nz.map_or(0, |n| pair(xy(n.clip.x0, n.clip.y0), xy(n.clip.x1, n.clip.y1)));
    u[ls::LIGHT as usize] = va + LIGHT_AT as u64;
    u[ls::CODE as usize] = va + CODE_AT as u64;
    // The ODT over the light table's scale (2^14 at the E peak, odt.rs `F16_SCALE`).
    let m = crate::bake::now().m;
    let odt: [f32; 9] = core::array::from_fn(|i| m[i / 3][i % 3] * (1. / (1 << 14) as f32));
    for i in 0..5 {
        let w = |j: usize| if j < 9 { odt[j].to_bits() as u64 } else { 0 };
        u[ls::ODT as usize + i] = pair(w(2 * i), w(2 * i + 1));
    }
    (rows * sides) as u32
}

/// Layered window `k`'s noise over rect `r` (inside its clip) into the noise's layer, one job of the layered kernel's noise alone (gpu_layers.rs; `lslot::SCREEN` bit 4), waited for: the windows' kernel then reads it as the window's opaque entry behind its pixel layers. False when it was not written (no such stack, the kernel not loaded, a failed job).
fn noise_job(c: &mut Ctx, k: usize, r: draw::Rect, width: usize, height: usize) -> bool {
    use crate::gpu_layout::lslot as ls;
    let Some(nz) = (unsafe { crate::layered::STACKS[k] }).and_then(|s| s.noise) else { return false };
    let (Some(lk), Some(d)) = (c.lkernel, unsafe { DECK }) else { return false };
    tables_update(c);
    let mut u = [0u64; 64];
    let groups = noise_words(&mut u, Some(nz), r, width, height);
    u[ls::PHASE as usize] = ferros_sys::gpu::ARENA_VA + d.noise_layer as u64;
    u[ls::SCREEN as usize] = width as u64 | 16 << 32;
    let nu = ls::RESERVED as usize + kernel::L_CONSTS.len();
    u[ls::RESERVED as usize..nu].copy_from_slice(kernel::L_CONSTS);
    let Some(j) = c.q.submit(&Job { kernel: lk, groups: (groups, 1), uniforms: &u[..nu] }) else { return false };
    let e = c.q.wait(j);
    JOB_US.fetch_add(e.gpu_ticks().unwrap_or(0) * 1_000_000 / ferros_sys::freq(), Ordering::Relaxed);
    ROUND_US.fetch_add(e.round_ticks() * 1_000_000 / ferros_sys::freq(), Ordering::Relaxed);
    if e.status != S_DONE {
        if !service_ended(c) {
            let reopened = c.q.reopen();
            let mut l = crate::Log { grants: unsafe { GRANTS }, buf: [0; 256], n: 0 };
            l.s(b"display: a layered window's noise job failed; the queue opened again: ");
            l.s(if reopened { &b"yes"[..] } else { &b"no"[..] });
            l.s(b"\n");
            l.flush();
        }
        return false;
    }
    true
}

/// Window `k` (a layered one, the only window up) over rect `r` of the phases `mask` names, on the GPU: its pixel layers, the noise under them, the front, the present (gpu_layers.rs), one job a phase, waited for. False when it does not take this frame (the kernel not loaded, the view not yet naming its layers' surfaces, a failed job), each said and kept as its cause (`cores`): the frame is owed.
fn compose_layered(k: usize, r: draw::Rect, mask: u32, width: usize, height: usize, hits: hit::Write) -> bool {
    let Some(s) = (unsafe { crate::layered::STACKS[k] }) else { return cores(Why::Layered) };
    // Every layer's surface named by the view under its generation; else asked for, and this frame on NEON.
    let named = VIEW_NAMED.load(Ordering::Acquire);
    let mut need = 0u64;
    for p in &s.pix[..s.n] {
        need |= (live_gen(p.slot) as u64) << (4 * p.slot);
    }
    if s.pix[..s.n].iter().any(|p| (named >> (4 * p.slot)) & 15 != (need >> (4 * p.slot)) & 15 || (need >> (4 * p.slot)) & 15 == 0) {
        let want = live_of(named) | need;
        if want != VIEW_WANT.load(Ordering::Acquire) {
            VIEW_WANT.store(want, Ordering::Release);
            ring();
        }
        return cores(Why::View);
    }
    let px = ((r.x1 - r.x0) * (r.y1 - r.y0)) as u64 * (mask & 15).count_ones() as u64;
    let t0 = ferros_sys::now();
    front_update(width, height);
    let Some(c) = (unsafe { (*(&raw mut CTX)).as_mut() }) else { return cores(Why::Off) };
    let Some(lk) = c.lkernel else { return cores(Why::Layered) };
    tables_update(c);
    present_update(c);
    use crate::gpu_layout::lslot as ls;
    let va = ferros_sys::gpu::ARENA_VA;
    let pair = |a: u64, b: u64| a | b << 32;
    let xy = |x: i32, y: i32| (x as u64) | (y as u64) << 16;
    let cm = crate::CHANNELS.load(Ordering::Relaxed);
    let on = |b: u32| if cm >> b & 1 == 1 { 0xFFu64 } else { 0 };
    let mut u = [0u64; 64];
    u[ls::FRONT as usize] = va + FRONT_AT as u64;
    u[ls::BLUE as usize] = va + BLUE_AT as u64;
    let groups = noise_words(&mut u, s.noise, r, width, height);
    for (i, p) in s.pix[..s.n].iter().enumerate() {
        let b = ls::LAYER as usize + 4 * i;
        u[b] = ferros_sys::gpu::SURFACES_VA + ferros_sys::SURFACES_WINDOW + (p.slot * ferros_sys::SURFACE_BYTES) as u64 - ferros_sys::gpu::SURFACES_PA + crate::PORCH as u64;
        u[b + 1] = pair(xy(p.rect.x0, p.rect.y0), xy(p.rect.x1, p.rect.y1));
        u[b + 2] = pair(p.ring.x0 as u64 | (p.ring.x1 as u64) << 16, p.ring.y0 as u64 | (p.ring.y1 as u64) << 16);
        u[b + 3] = p.ring.o as u64 | (p.opaque as u64) << 32;
    }
    present_words(c, &mut u, ls::PLIGHT, ls::PCODE, None, None, Some(ls::PSET));
    let nu = ls::RESERVED as usize + kernel::L_CONSTS.len();
    u[ls::RESERVED as usize..nu].copy_from_slice(kernel::L_CONSTS);
    let mut jobs = [0u64; crate::PHASES];
    let mut nj = 0;
    for ph in 0..crate::PHASES {
        if mask >> ph & 1 == 0 {
            continue;
        }
        u[ls::PHASE as usize] = ferros_sys::gpu::PHASES_VA + (ph << 24) as u64;
        u[ls::SCREEN as usize] = pair(width as u64, crate::neon::TURN[ph] as u64 | on(0) << 8 | on(1) << 16 | on(2) << 24);
        match c.q.submit(&Job { kernel: lk, groups: (groups, 1), uniforms: &u[..nu] }) {
            Some(j) => {
                jobs[nj] = j;
                nj += 1;
            }
            None => break,
        }
    }
    let t_sub = ferros_sys::now();
    let mut ok = nj == (mask & 15).count_ones() as usize;
    for &j in &jobs[..nj] {
        let e = c.q.wait(j);
        ok &= e.status == S_DONE;
        JOB_US.fetch_add(e.gpu_ticks().unwrap_or(0) * 1_000_000 / ferros_sys::freq(), Ordering::Relaxed);
        ROUND_US.fetch_add(e.round_ticks() * 1_000_000 / ferros_sys::freq(), Ordering::Relaxed);
    }
    if !ok {
        if service_ended(c) {
            return cores(Why::Off);
        }
        let reopened = c.q.reopen();
        let mut l = crate::Log { grants: unsafe { GRANTS }, buf: [0; 256], n: 0 };
        l.s(b"display: a layered GPU compose job failed; the queue opened again: ");
        l.s(if reopened { &b"yes"[..] } else { &b"no"[..] });
        l.s(b"\n");
        l.flush();
        return cores(Why::Job);
    }
    JOBS.fetch_add(nj as u64, Ordering::Relaxed);
    cost_add(2, px, crate::us_since(t0));
    let t_hits = ferros_sys::now();
    if hits != hit::Write::Nothing {
        for y in r.y0 as usize..r.y1 as usize {
            hits.put(y, r.x0 as usize, r.x1 as usize, width, height);
        }
    }
    CPU_US.fetch_add((t_sub - t0 + ferros_sys::now() - t_hits) * 1_000_000 / ferros_sys::freq(), Ordering::Relaxed);
    GPU_FRAMES.fetch_add(1, Ordering::Relaxed);
    app_taken();
    true
}

/// The render thread's own time a GPU-composed frame, µs, and the frames, since the last ask (the stats line).
pub fn cpu_stats() -> (u64, u64) {
    let f = GPU_FRAMES.swap(0, Ordering::Relaxed);
    (CPU_US.swap(0, Ordering::Relaxed) / f.max(1), f)
}
