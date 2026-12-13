//! Pucks on the glass (docs/PUCKS.md; owner, 2026-11-18: "supplying a diameter and having the kist return a square vector in sixteen bit that ferros will trim and place"): each puck draws its own face into a square of G2t16 pixels in its slot of the pucks' window, and this server trims the square to the puck's circle and places it, turned and scaled to the circle as it is now.
//!
//! - **Who sends.** A puck calls the `puck` endpoint (grant slot 9), and the kernel puts its kist identity (developer key and option) and its square (slot, generation, bytes held) ahead of every call (process.rs `puck_stamp`): a square is kept under that identity, and read only where and as far as the kernel says the puck holds one.
//! - **Which circle.** The deck (the map) binds each puck's identity to a scene icon, `PUCK0 + j` for its j-th puck (op 73, the system's alone).
//! - **The view.** Each scene, every bound puck's circle as it shows: on the glass or not, large (at least half the panel across), its diameter, its turn (the camera's and the circle's own: it turns with the deck). A puck's held WATCH is answered when the view moves (a size by a pixel, a turn by half a pixel at the rim), when a tap passes thru to it (op 74 from the deck) or a finger drags on it while it is the centred one (op 90), and, for a puck that asked (`call::FRAMES`), at every flip the deck shows. A doorbell, never a poll.
//! - **The square.** SHOW names a square in the puck's slot; the render thread takes it at the top of its next pass (`due`) and answers then, so from that answer on the puck draws only elsewhere, and this server never reads a square while its puck writes it.
//! - **Drawing.** The circle's sprite is made from the square when the square, the circle's size or its turn changes: each pixel of the circle sampled from the square (bilinear, the turn between the square's and the circle's undone), trimmed by the circle's C¹ edge, baked (bake.rs `g2t_row`). A circle shown larger than the square or turned since is drawn from it scaled and turned until the puck's next square lands.
//!
//! Both threads (the puck receiver and the render thread) touch one table under one spin lock, held for copies and a reply at most.

use super::*;
use core::sync::atomic::AtomicBool;
use ferros_puck::call;

/// The scene icon of a deck's first puck; its j-th is `PUCK0 + j`.
pub const PUCK0: u8 = 0x90;
/// How many pucks the deck can hold (and how many squares are kept).
pub const N: usize = 1 << 4;
const _: () = assert!(N == crate::gpu_layout::ITEMS_MAX as usize, "the deck kernel's walk is recorded for every puck the deck holds");
/// The `puck` endpoint (init's slot 9, the old heap region's: kernel service.rs `home_grants`).
pub const S_PUCK: u64 = 9;
/// The kernel's stamp ahead of every call: identity 64, then the square: slot, generation, its frames' change count u16 (process.rs `PuckSlot::resizes`, zeros from a kernel before 2026-12-09), bytes held u32.
const STAMP: usize = 72;

/// Whether a scene icon is a puck's.
pub fn is_puck(icon: u8) -> bool {
    (PUCK0..PUCK0 + N as u8).contains(&icon)
}

/// A square handed over: where in the puck's slot (slot, generation, and the count of its frames' changes then), how far past its porch, its side and the turn it was drawn at (Q14), and the fill it lies on when it came with one (ferros_puck::fill, a week spiral's wire bytes: the square is the ink alone, and what is under it is worked out at each pixel).
#[derive(Clone, Copy, PartialEq, Eq)]
struct Square {
    slot: u8,
    generation: u8,
    resizes: u16,
    off: u32,
    d: u16,
    c: i16,
    s: i16,
    fill: Option<[u8; ferros_puck::fill::WEEK_SPIRAL_BYTES]>,
}

/// A circle's view: on the glass, large, diameter in pixels, turn (Q14).
#[derive(Clone, Copy, PartialEq, Eq)]
struct View {
    shown: bool,
    large: bool,
    d: u16,
    c: i16,
    s: i16,
}
const HIDDEN: View = View { shown: false, large: false, d: 0, c: 1 << 14, s: 0 };

struct Entry {
    /// Its kist identity (developer key, option); zeros: free.
    id: [u8; 64],
    /// The square this server reads, and one handed over that the render thread has not taken yet (its reply token).
    cur: Option<Square>,
    pending: Option<(Square, [u8; 32])>,
    /// Counts every square taken: the sprite's key.
    seq: u32,
    /// Its view as the last scene left it, and how many times it changed (or a tap or a frame came).
    view: View,
    view_n: u32,
    /// Asked for every shown frame (`call::FRAMES`).
    frames: bool,
    /// A finger on it (op 90, from its down to its lift), or its own say that its picture is in motion a finger started (`call::MOVING`): its new squares are shown at the next panel frame (`quick`).
    finger: bool,
    moving: bool,
    /// Taps not yet heard: (x, y) Q14 of the radius in the face's frame.
    taps: [(i16, i16); call::TAPS],
    ntaps: usize,
    /// Drag points not yet heard (op 90): (x, y) as a tap's, and the phase.
    drags: [(i16, i16, u8); call::DRAGS],
    ndrags: usize,
    /// A watch held: its reply token.
    held: Option<[u8; 32]>,
    /// The bytes its slot held past the porch at its last call (the kernel's stamp): a square the GPU reads must lie inside them (`table`), since a slot shrunk since its square was handed over no longer maps the rest.
    bytes: u64,
    /// When a scene first showed its circle at a size its newest square was not drawn at (`ferros_sys::now`), 0 while it is not: the time to its next square is the puck's answer to a size (`scale_stats`).
    stretched_at: u64,
}

const FREE: Entry = Entry { id: [0; 64], cur: None, pending: None, seq: 0, view: HIDDEN, view_n: 0, frames: false, finger: false, moving: false, taps: [(0, 0); call::TAPS], ntaps: 0, drags: [(0, 0, 0); call::DRAGS], ndrags: 0, held: None, bytes: 0, stretched_at: 0 };
static mut ENTRIES: [Entry; N] = [FREE; N];
/// The deck's binding: icon `PUCK0 + j` is the puck with identity `BOUND[j]` (zeros: none).
static mut BOUND: [[u8; 64]; N] = [[0; 64]; N];
/// Each bound puck's own icon as a scene icon (a slot of the display's icon cache, as a kist's circle names one; 0 none), from the bind: what its circle shows until its first square is ready (owner, 2026-12-11: "draws the icon until we get a buffer that's ready to rock from the puck").
static mut BOUND_ICON: [u8; N] = [0; N];
/// What the scene being drawn has shown so far, per bound puck j: its view, and where (centre x, y and radius Q8, turn Q14) for the deck's taps.
static mut SEEN: [View; N] = [HIDDEN; N];
static mut GEOM: [(i64, i64, i64, i64, i64); N] = [(0, 0, 0, 1 << 14, 0); N];
/// Each scene circle's puck, by scene index (G#FF none), for ops 74 and 90.
static mut BY_SCENE: [u8; 256] = [0xFF; 256];
static LOCK: AtomicBool = AtomicBool::new(false);
/// A new square or binding since the render thread last looked: the frame is drawn again.
static DIRTY: AtomicBool = AtomicBool::new(false);
/// The squares' owners, from the kernel (SYS_BELL `BELL_PUCKS`): bits 4j to 4j + 3 slot j's generation while its puck lives.
static LIVE: AtomicU64 = AtomicU64::new(0);
static LIVE_BELL: AtomicBool = AtomicBool::new(false);

fn lock() -> &'static mut [Entry; N] {
    while LOCK.compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
        core::hint::spin_loop();
    }
    unsafe { &mut *(&raw mut ENTRIES) }
}

fn unlock() {
    LOCK.store(false, Ordering::Release);
}

/// Whether slot `slot` still holds generation `g` for a puck that lives: always, on a kernel without the squares' bell (none could have handed a square then).
fn live(sq: &Square) -> bool {
    !LIVE_BELL.load(Ordering::Acquire) || ferros_sys::surface_generation(LIVE.load(Ordering::Acquire), sq.slot as usize) == sq.generation
}

/// The entry for identity `id`, made from a free one (or one no circle shows) when it has none.
fn entry<'a>(es: &'a mut [Entry; N], id: &[u8; 64]) -> Option<&'a mut Entry> {
    let bound = unsafe { &*(&raw const BOUND) };
    let k = es.iter().position(|e| &e.id == id).or_else(|| es.iter().position(|e| e.id == [0; 64])).or_else(|| es.iter().position(|e| !bound.contains(&e.id)))?;
    let e = &mut es[k];
    if &e.id != id {
        if let Some(tok) = e.held.take() {
            ferros_sys::reply(&tok, &[call::NOT_ON_DECK]);
        }
        if let Some((_, tok)) = e.pending.take() {
            ferros_sys::reply(&tok, &[call::NOT_ON_DECK]);
        }
        *e = FREE;
        e.id = *id;
    }
    Some(e)
}

/// Answer a watch with the view now and the taps and drag points not yet heard (which go with it); the drags' count and points only when there are any, so a reply with none is the form from before drags.
fn answer(e: &mut Entry, tok: &[u8; 32]) {
    let mut out = [0u8; call::WATCH_REPLY];
    out[1..5].copy_from_slice(&e.view_n.to_le_bytes());
    out[5] = e.view.shown as u8;
    out[6] = e.view.large as u8;
    out[7..9].copy_from_slice(&e.view.d.to_le_bytes());
    out[9..11].copy_from_slice(&e.view.c.to_le_bytes());
    out[11..13].copy_from_slice(&e.view.s.to_le_bytes());
    out[13] = e.ntaps as u8;
    for (k, &(x, y)) in e.taps[..e.ntaps].iter().enumerate() {
        out[14 + 4 * k..16 + 4 * k].copy_from_slice(&x.to_le_bytes());
        out[16 + 4 * k..18 + 4 * k].copy_from_slice(&y.to_le_bytes());
    }
    let mut n = 14 + 4 * e.ntaps;
    if e.ndrags > 0 {
        out[n] = e.ndrags as u8;
        for (k, &(x, y, phase)) in e.drags[..e.ndrags].iter().enumerate() {
            let at = n + 1 + 5 * k;
            out[at..at + 2].copy_from_slice(&x.to_le_bytes());
            out[at + 2..at + 4].copy_from_slice(&y.to_le_bytes());
            out[at + 4] = phase;
        }
        n += 1 + 5 * e.ndrags;
    }
    e.ntaps = 0;
    e.ndrags = 0;
    ferros_sys::reply(tok, &out[..n]);
}

/// Something the puck should hear: its count moves and a held watch is answered.
fn tell(e: &mut Entry) {
    e.view_n = e.view_n.wrapping_add(1);
    if let Some(tok) = e.held.take() {
        answer(e, &tok);
    }
}

/// Op 73 from the deck (the system's alone): `[count u8][count × (developer 32, option 32, icon u8)]`, its pucks in order, the j-th drawn for icon `PUCK0 + j`, each with its own icon's scene icon (0 none). Answers the status.
pub fn bind(m: &[u8]) -> u8 {
    let Some(&n) = m.first() else { return 1 };
    let n = n as usize;
    if n > N || m.len() != 1 + 65 * n {
        return 1;
    }
    let es = lock();
    let bound = unsafe { &mut *(&raw mut BOUND) };
    for (j, b) in bound.iter_mut().enumerate() {
        *b = if j < n { m[1 + 65 * j..65 + 65 * j].try_into().unwrap() } else { [0; 64] };
    }
    for (j, i) in unsafe { &mut *(&raw mut BOUND_ICON) }.iter_mut().enumerate() {
        *i = if j < n { m[65 + 65 * j] } else { 0 };
    }
    let _ = es;
    unlock();
    DIRTY.store(true, Ordering::Release);
    ring_bell();
    0
}

/// Op 74 from the deck (the system's alone): `[scene index u8][x u16][y u16]`, a tap at that screen pixel on that circle, passed thru to its puck in the face's own frame, Q14 of the radius from the centre. Answers 0, or 1 when the circle is no puck's.
pub fn tap(m: &[u8]) -> u8 {
    if m.len() < 5 {
        return 1;
    }
    let i = m[0] as usize;
    let j = unsafe { BY_SCENE[i] } as usize;
    if j >= N {
        return 1;
    }
    let (x, y) = face_point(j, &m[1..5]);
    let id = unsafe { (*(&raw const BOUND))[j] };
    let es = lock();
    if let Some(e) = es.iter_mut().find(|e| e.id == id && id != [0; 64]) {
        // The oldest go when the puck has not heard the last `TAPS`.
        if e.ntaps == call::TAPS {
            e.taps.copy_within(1.., 0);
            e.ntaps -= 1;
        }
        e.taps[e.ntaps] = (x, y);
        e.ntaps += 1;
        tell(e);
    }
    unlock();
    0
}

/// A screen pixel `[x u16][y u16]` on bound puck j's circle in the face's own frame: from the circle's centre in Q8 pixels, its turn undone, then Q14 of the radius.
fn face_point(j: usize, m: &[u8]) -> (i16, i16) {
    let (x, y) = (u16::from_le_bytes([m[0], m[1]]) as i64, u16::from_le_bytes([m[2], m[3]]) as i64);
    let (sx, sy, sr, fc, fs) = unsafe { GEOM[j] };
    let (dx, dy) = ((x << 8) + 128 - sx, (y << 8) + 128 - sy);
    let (fx, fy) = ((dx * fc + dy * fs) >> 14, (dy * fc - dx * fs) >> 14);
    // WHY the floor: a circle under a pixel is never drawn, so never tapped, but its radius is the divisor.
    let r = sr.max(256);
    let q = |v: i64| ((v << 14) / r) as i16;
    (q(fx), q(fy))
}

/// Op 90 from the deck (the system's alone): `[scene index u8][x u16][y u16][phase u8]`, a finger dragged on that circle while it is the centred one (`call::DRAG_DOWN` where it landed, `DRAG_MOVE` where it is each frame it moves, `DRAG_UP` where it lifted), passed thru to its puck in the face's own frame as a tap is. Answers 0, or 1 when the circle is no puck's or the phase is none of the three.
pub fn drag(m: &[u8]) -> u8 {
    if m.len() < 6 || m[5] > call::DRAG_UP {
        return 1;
    }
    let j = unsafe { BY_SCENE[m[0] as usize] } as usize;
    if j >= N {
        return 1;
    }
    let (x, y) = face_point(j, &m[1..5]);
    let phase = m[5];
    let id = unsafe { (*(&raw const BOUND))[j] };
    let es = lock();
    if let Some(e) = es.iter_mut().find(|e| e.id == id && id != [0; 64]) {
        // A puck that has not heard the last `DRAGS`: a move takes the place of the move before it (the puck hears where the finger is, the steps between lost), so the down and the up are never the ones dropped; else the oldest goes.
        if e.ndrags == call::DRAGS && phase == call::DRAG_MOVE && e.drags[e.ndrags - 1].2 == call::DRAG_MOVE {
            e.ndrags -= 1;
        } else if e.ndrags == call::DRAGS {
            e.drags.copy_within(1.., 0);
            e.ndrags -= 1;
        }
        e.drags[e.ndrags] = (x, y, phase);
        e.ndrags += 1;
        e.finger = phase != call::DRAG_UP;
        tell(e);
    }
    unlock();
    0
}

static mut PUCK_STACK: [u8; 1 << 15] = [0; 1 << 15];

/// The puck receiver: one call at a time from the `puck` endpoint, each behind its caller's identity and square.
extern "C" fn receive(grants: u64) -> ! {
    let ep = cap(grants, S_PUCK);
    // The longest call a puck makes: a SHOW with a fill (`call::SHOW`); a longer one is the kernel's refusal to its caller, never seen here.
    let mut msg = [0u8; STAMP + call::SHOW_BYTES + 1 + ferros_puck::fill::WEEK_SPIRAL_BYTES];
    let mut tok = [0u8; 32];
    let mut served = false;
    loop {
        let n = ferros_sys::recv(ep, &mut msg, &mut tok, false);
        // A kernel from before 2026-11-17 hands slot 9 as a memory region, which no recv can serve: said once, and this thread sleeps for good rather than spin on the refusal.
        if n == ferros_sys::ERR && !served {
            console(grants, b"display: slot 9 is not the pucks' endpoint (a kernel from before pucks); no pucks this boot\n");
            loop {
                ferros_sys::sleep_until(u64::MAX);
            }
        }
        if n == ferros_sys::ERR || n > msg.len() as u64 {
            continue;
        }
        served = true;
        let n = n as usize;
        if n < STAMP + 1 {
            ferros_sys::reply(&tok, &[call::REFUSED]);
            continue;
        }
        let id: [u8; 64] = msg[..64].try_into().unwrap();
        // A caller that is no kist carries zeros: it has no circle and nothing is kept for it.
        if id == [0; 64] {
            ferros_sys::reply(&tok, &[call::NOT_ON_DECK]);
            continue;
        }
        let (slot, generation, resizes, held) = (msg[64], msg[65], u16::from_le_bytes([msg[66], msg[67]]), u32::from_le_bytes(msg[68..72].try_into().unwrap()) as u64);
        // The slot's frames as this call found them, for the GPU's tables (gpu.rs `puck_seen`); G#FF: it holds no square.
        if (slot as usize) < ferros_sys::PUCK_SLOTS {
            crate::gpu::puck_seen(slot as usize, resizes);
        }
        let m = &msg[STAMP..n];
        match m[0] {
            call::WATCH if m.len() >= 5 => {
                let seen = u32::from_le_bytes(m[1..5].try_into().unwrap());
                let frames = m.get(5).is_some_and(|w| w & call::FRAMES != 0);
                let moving = m.get(5).is_some_and(|w| w & call::MOVING != 0);
                let es = lock();
                let Some(e) = entry(es, &id) else {
                    unlock();
                    ferros_sys::reply(&tok, &[call::NOT_ON_DECK]);
                    continue;
                };
                e.frames = frames;
                e.moving = moving;
                e.bytes = held;
                if let Some(old) = e.held.take() {
                    answer(e, &old);
                }
                if seen != e.view_n || e.ntaps > 0 || e.ndrags > 0 {
                    answer(e, &tok);
                } else {
                    e.held = Some(tok);
                }
                unlock();
            }
            call::SHOW if m.len() >= call::SHOW_BYTES => {
                // The fill the square lies on, when the call goes on to one: its kind and its bytes whole, anything else refused (a kind from a later puck crate, a cut call).
                let fill = match &m[call::SHOW_BYTES..] {
                    [] => None,
                    [ferros_puck::fill::WEEK_SPIRAL, f @ ..] if f.len() == ferros_puck::fill::WEEK_SPIRAL_BYTES => Some(f.try_into().unwrap()),
                    _ => {
                        ferros_sys::reply(&tok, &[call::REFUSED]);
                        continue;
                    }
                };
                let sq = Square {
                    slot,
                    generation,
                    resizes,
                    off: u32::from_le_bytes(m[1..5].try_into().unwrap()),
                    d: u16::from_le_bytes([m[5], m[6]]),
                    c: i16::from_le_bytes([m[7], m[8]]),
                    s: i16::from_le_bytes([m[9], m[10]]),
                    fill,
                };
                // The square must lie inside what the kernel says the puck holds (the stamp), whole pixels, a side within the slot's two: anything else is never read.
                let bytes = ferros_puck::square_bytes(sq.d as u64);
                if slot as usize >= ferros_sys::PUCK_SLOTS || sq.off % 8 != 0 || sq.d == 0 || sq.d > ferros_puck::SIDE_MAX || sq.off as u64 + bytes > held {
                    ferros_sys::reply(&tok, &[call::REFUSED]);
                    continue;
                }
                let es = lock();
                let Some(e) = entry(es, &id) else {
                    unlock();
                    ferros_sys::reply(&tok, &[call::NOT_ON_DECK]);
                    continue;
                };
                e.bytes = held;
                // A call waits for its answer, so a puck has at most one square handed over at a time; an earlier one still pending was never taken (the render thread was away): answered now, the newer replaces it.
                if let Some((_, old)) = e.pending.take() {
                    ferros_sys::reply(&old, &[call::OK]);
                }
                e.pending = Some((sq, tok));
                unlock();
                // The render thread takes it at its next pass (`due`); drawn into the phases at the flips, not a whole frame.
                ring_bell();
            }
            _ => {
                ferros_sys::reply(&tok, &[call::REFUSED]);
            }
        }
    }
}

/// Start the receiver and the squares' bell (display_main, once).
pub fn start(grants: u64) {
    LIVE_BELL.store(ferros_sys::bell(ferros_sys::BELL_PUCKS, &LIVE), Ordering::Release);
    if ferros_sys::thread_spawn(receive, unsafe { &mut *(&raw mut PUCK_STACK) }, grants) != 0 {
        console(grants, b"display: the puck receiver did not start; pucks keep their last squares\n");
    }
}

/// A scene is about to be drawn whole: what it shows is gathered afresh.
pub fn scene_start() {
    unsafe {
        SEEN = [HIDDEN; N];
        BY_SCENE = [0xFF; 256];
        WANT = 0;
    }
}

/// Puck j's circle is on the glass this scene as scene circle `i`, centred at (sx, sy) radius sr (Q8 pixels), its face turned (fc, fs) Q14; the panel `width` pixels across.
pub fn seen(j: usize, i: usize, sx: i64, sy: i64, sr: i64, fc: i64, fs: i64, width: usize) {
    // WHY the bound: a circle zoomed past the slot's room is drawn from the largest square the slot holds, scaled.
    let d = ((2 * sr) >> 8).min(ferros_puck::SIDE_MAX as i64) as u16;
    unsafe {
        SEEN[j] = View { shown: true, large: 2 * d as usize >= width, d, c: fc as i16, s: fs as i16 };
        GEOM[j] = (sx, sy, sr, fc, fs);
        BY_SCENE[i] = j as u8;
    }
}

/// A puck's circle the GPU composes (docs/PUCK-LAYERS.md "An item"): its square on the glass (the corner, floored, and the side d, the shown diameter), the face's turn (Q14) and the plane's pixel; the canvas holds nothing of it.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Arrow {
    x0: i32,
    y0: i32,
    d: u32,
    fc: i16,
    fs: i16,
    plane: u64,
}

/// Each bound puck's circle as the last whole scene left it to the GPU (`arrow`), None where the CPU draws it (no GPU, its square not named yet, loading) or it is not on the glass. Set and read by the render thread alone.
static mut ARROWS: [Option<Arrow>; N] = [None; N];
/// The squares the scene being drawn gives the GPU: a nibble a puck slot, its generation (`gpu::pucks_want` at the scene's end).
static mut WANT: u64 = 0;

/// Whether the kernel says which squares live (`BELL_PUCKS`): the GPU's view names a square by its generation, which only that bell gives.
pub fn bell() -> bool {
    LIVE_BELL.load(Ordering::Acquire)
}

/// The deck drawn again whole at the next pass (`due`): a square newly named in the GPU's view, or a circle that could not be composed.
pub fn redraw() {
    DIRTY.store(true, Ordering::Release);
    ring_bell();
}

/// Puck j's newest square when the GPU may read it: it lives, it lies inside what its slot holds now, and (`named`) the GPU's view names its slot under its generation.
fn readable(j: usize, named: bool) -> Option<Square> {
    let id = unsafe { &*(&raw const BOUND) }[j];
    let es = lock();
    let got = es.iter().find(|e| e.id == id && id != [0; 64]).and_then(|e| e.cur.filter(|sq| live(sq) && sq.off as u64 + ferros_puck::square_bytes(sq.d as u64) <= e.bytes));
    unlock();
    got.filter(|sq| !named || (crate::gpu::puck_named(sq.slot as usize, sq.generation) && mapped(sq)))
}

/// The frames of its slot a square lies in, from the slot's start (its porch, then its offset and its pixels).
fn frames(sq: &Square) -> u64 {
    (64 + sq.off as u64 + ferros_puck::square_bytes(sq.d as u64)).div_ceil(ferros_sys::gpu::FRAME)
}

/// Whether the GPU's tables map a square (docs/PUCK-LAYERS.md "A square's frames"): made from a stamp that carried its slot's frames as they were when it was handed over (gpu.rs `puck_stamped`), and, checked as well, inside the frames the service said they map.
fn mapped(sq: &Square) -> bool {
    crate::gpu::puck_stamped(sq.slot as usize, sq.resizes) && frames(sq) <= crate::gpu::puck_mapped(sq.slot as usize) as u64
}

/// The last square said not to lie in its frames though its stamp was taken (`arrow`): (slot, frames needed, frames mapped), so a line is kept once each time it happens, not once a scene.
static mut UNMAPPED_SAID: (u8, u64, u8) = (0xFF, 0, 0);

/// Puck j's circle in this whole scene (after `seen`): composed by the GPU (`on`: the GPU serves the deck's circles, `gpu::arrows`, and the circle is not loading) when its square is readable and named, else drawn on the CPU; a readable square not yet named is asked for (`WANT`), and the deck is drawn again once it is. `partial`: this frame redraws only strips of the canvas (a pan's), so a circle that changes hands is drawn again whole at the next pass (the strips would leave the other's pixels, or none, where it is not redrawn).
pub fn arrow(j: usize, on: bool, sx: i64, sy: i64, sr: i64, fc: i64, fs: i64, plane: u64, partial: bool) {
    let sq = if on && bell() { readable(j, false) } else { None };
    if let Some(sq) = sq {
        unsafe { WANT |= (sq.generation as u64) << (4 * sq.slot as usize) };
    }
    let d = ((2 * sr) >> 8) as u32;
    // The square's corner on the glass, floored (owner, 2026-12-09: "you know I like to floor things"): the circle's centre less half its side, so the circle's centre is the square's by construction.
    let named = sq.filter(|sq| crate::gpu::puck_named(sq.slot as usize, sq.generation));
    // A square handed over since the stamp the GPU's tables were made from: on the CPU this scene, op 5 sent again (`due` holds the next one until it is carried).
    if let Some(sq) = named.filter(|sq| !crate::gpu::puck_stamped(sq.slot as usize, sq.resizes)) {
        crate::gpu::puck_wait(sq.slot as usize, sq.resizes);
    }
    // Stamped and still outside the frames the service maps: never meant to be (the stamp carries every frame the slot holds), so said in the kept log, the circle on the CPU (the owner, 2026-12-09: "Loud, should def tell if theres' a GPU issue").
    if let Some(sq) = named.filter(|sq| crate::gpu::puck_stamped(sq.slot as usize, sq.resizes) && !mapped(sq)) {
        let said = (sq.slot, frames(&sq), crate::gpu::puck_mapped(sq.slot as usize));
        if unsafe { UNMAPPED_SAID } != said {
            unsafe { UNMAPPED_SAID = said };
            ferros_sys::console_flash(unsafe { super::PANIC_GRANTS }, alloc::format!("display: puck slot A#{} has a square needing A#{} frames, its GPU tables map A#{}: that circle on the CPU\n", said.0, said.1, said.2).as_bytes());
        }
    }
    // A square on a fill goes to the GPU only while its kernel with fills is loaded (`gpu::fills`); else the CPU draws it, its fill worked out a pixel at a time (`draw_into`).
    let a = named.filter(|sq| mapped(sq) && (sq.fill.is_none() || crate::gpu::fills())).map(|_| Arrow { x0: ((sx - ((d as i64) << 7)) >> 8) as i32, y0: ((sy - ((d as i64) << 7)) >> 8) as i32, d, fc: fc as i16, fs: fs as i16, plane });
    let was = unsafe { ARROWS[j] };
    unsafe { ARROWS[j] = a };
    // Measuring (owner, 2026-12-12: "Good, other than the blank glitching when the motion stops."): each time a circle changes hands, which way, in what kind of frame and for which of the conditions above, on the console; a line a change, never a line a frame.
    if was.is_some() != a.is_some() {
        let why = if a.is_some() {
            "its square is readable, named, stamped and mapped"
        } else if !on {
            "the GPU does not compose the deck's circles now, or the circle is loading"
        } else if !bell() {
            "the kernel has not said which squares live"
        } else if sq.is_none() {
            "its puck has no readable square"
        } else if named.is_none() {
            "its square's slot is not named in the GPU's view under this generation"
        } else if named.is_some_and(|sq| !crate::gpu::puck_stamped(sq.slot as usize, sq.resizes)) {
            "its square was handed over since the stamp the GPU's tables were made from"
        } else if named.is_some_and(|sq| !mapped(&sq)) {
            "its square lies past the frames the GPU's tables map"
        } else {
            "its square lies on a fill and the kernel with fills is not loaded"
        };
        let mut line = alloc::format!("display: puck A#{j}'s circle goes to the {} in a {} frame: {why}", if a.is_some() { "GPU" } else { "CPU" }, if partial { "shifted" } else { "whole" });
        if let Some(q) = sq {
            let _ = core::fmt::Write::write_fmt(&mut line, format_args!(" (slot A#{}, generation A#{}, resizes A#{}, side A#{}, shown at A#{d})", q.slot, q.generation, q.resizes, q.d));
        }
        line.push('\n');
        ferros_sys::console(unsafe { super::PANIC_GRANTS }, line.as_bytes());
    }
    if partial && was.is_some() != a.is_some() {
        redraw();
    }
}

/// Puck j's circle's square on the glass when the GPU composes it: its corner and its side, pixels, as the arrow table holds them (a flip's job writes that circle alone, gpu_layout.rs `dslot::ONLY`).
pub fn arrow_square(j: usize) -> Option<(i32, i32, i32)> {
    unsafe { ARROWS[j] }.map(|a| (a.x0 as i32, a.y0 as i32, a.d as i32))
}

/// Where puck j's circle lies when the GPU composes it: centre and radius, Q8 pixels (the square's, so its glow meets its ring).
pub fn arrow_circle(j: usize) -> Option<(i64, i64, i64)> {
    unsafe { ARROWS[j] }.map(|a| (((a.x0 as i64) << 8) + ((a.d as i64) << 7), ((a.y0 as i64) << 8) + ((a.d as i64) << 7), (a.d as i64) << 7))
}

/// The pass's top: while any circle is left to the GPU and the GPU does not compose them now (`on` false: op 86 off, the service gone, the hit map's view, which NEON presents), the deck is drawn again so the CPU draws them; `why` says which, in the kept line.
pub fn check(on: bool, why: &str) {
    if !on && unsafe { (*(&raw const ARROWS)).iter().any(|a| a.is_some()) } {
        unsafe { ARROWS = [None; N] };
        redraw();
        // Kept in the flash log, once a fall: a production device keeps no console, and without it slow frames would have no cause to read.
        ferros_sys::console_flash(unsafe { super::PANIC_GRANTS }, alloc::format!("display: the pucks' circles fall to the CPU: {why}\n").as_bytes());
    }
}

/// Whether the GPU composes puck j's circle (the canvas holds nothing of it).
pub fn is_arrow(j: usize) -> bool {
    unsafe { ARROWS[j] }.is_some()
}

/// The last circle said to be left out of a deck job (`left_out`): (puck, why, generation, resizes), so each is said once, not once a job.
static mut LEFT_OUT_SAID: (usize, u8, u8, u16) = (usize::MAX, 0, 0, 0);

/// Puck j's circle is the GPU's (`ARROWS`), and this deck job's table leaves it out because its newest square may not be read now: said on the console with which of `readable`'s conditions failed, once for each change of it. Measuring (owner, 2026-12-11: "the deck items still dissapear every few frames after a movement stops"): such a job shows nothing of the circle, the canvas holding none of it, until the deck is drawn again.
fn left_out(j: usize) {
    let id = unsafe { &*(&raw const BOUND) }[j];
    let es = lock();
    let e = es.iter().find(|e| e.id == id && id != [0; 64]).map(|e| (e.cur, e.bytes));
    unlock();
    let (why, sq) = match e {
        None => (0, None),
        Some((None, _)) => (1, None),
        Some((Some(sq), bytes)) => (
            if !live(&sq) {
                2
            } else if sq.off as u64 + ferros_puck::square_bytes(sq.d as u64) > bytes {
                3
            } else if !crate::gpu::puck_named(sq.slot as usize, sq.generation) {
                4
            } else if !crate::gpu::puck_stamped(sq.slot as usize, sq.resizes) {
                5
            } else {
                6
            },
            Some(sq),
        ),
    };
    let said = (j, why, sq.map_or(0, |q| q.generation), sq.map_or(0, |q| q.resizes));
    if unsafe { LEFT_OUT_SAID } == said {
        return;
    }
    unsafe { LEFT_OUT_SAID = said };
    let words = ["its puck has no entry", "its puck has handed over no square", "its square's slot has a new owner (the generation moved on)", "its square lies past what its slot holds", "its square's slot is not named in the GPU's view under this generation", "its square was handed over since the stamp the GPU's tables were made from", "its square lies past the frames the GPU's tables map"];
    let mut line = alloc::format!("display: puck A#{j}'s circle left out of a deck job: {}", words[why as usize]);
    if let Some(q) = sq {
        let _ = core::fmt::Write::write_fmt(&mut line, format_args!(" (slot A#{}, generation A#{}, resizes A#{}, side A#{}, needs A#{} frames, A#{} mapped)", q.slot, q.generation, q.resizes, q.d, frames(&q), crate::gpu::puck_mapped(q.slot as usize)));
    }
    line.push('\n');
    ferros_sys::console(unsafe { super::PANIC_GRANTS }, line.as_bytes());
}

/// The arrow table for a deck job (gpu_layout.rs `ITEMS_AT`, docs/PUCK-LAYERS.md "The flip: the arrow"): each circle the GPU composes from its puck's newest square, smallest first, its entry's words (gpu_layout.rs `item`). How many. A circle whose square the GPU may not read now (its puck ended, shrank, or handed over a square in a slot not named) is left out and the deck drawn again, so the next scene draws it on the CPU.
pub fn table(out: &mut [u32]) -> usize {
    use crate::gpu_layout::{item as e, FILLS_WORD, FILL_WORDS, ITEM_WORDS};
    let mut order = [(0u32, 0usize); N];
    let mut n = 0;
    for j in 0..N {
        if let Some(a) = unsafe { ARROWS[j] } {
            order[n] = (a.d, j);
            n += 1;
        }
    }
    // The smaller in front (owner, 2026-12-09: "Interesting, smaller one in front, cool."); a sort of at most `N`.
    order[..n].sort_unstable();
    let mut k = 0;
    for &(_, j) in &order[..n] {
        let a = unsafe { ARROWS[j] }.unwrap();
        let Some(sq) = readable(j, true) else {
            left_out(j);
            redraw();
            continue;
        };
        let w = &mut out[k * ITEM_WORDS as usize..(k + 1) * ITEM_WORDS as usize];
        w.fill(0);
        let d = a.d as u64;
        w[e::X0 as usize] = a.x0 as u32;
        w[e::Y0 as usize] = a.y0 as u32;
        w[e::D as usize] = a.d;
        w[e::DD as usize] = (d * d) as u32;
        w[e::INNER as usize] = ((d - 2) * (d - 2)) as u32;
        // d is at least 2: the scene draws no circle under a pixel of radius (main.rs, `sr < 256`), so 4d − 4 is never 0.
        w[e::RECIP as usize] = ((1u64 << 32) / (4 * d - 4)) as u32;
        w[e::SQUARE as usize] = ((sq.slot as usize * ferros_sys::PUCK_BYTES + 64 + sq.off as usize) / 8) as u32;
        w[e::SIDE as usize] = sq.d as u32;
        // One to one when the square was drawn at this size and turn; else sampled thru the turn between the two and the scale, as `draw_into` (its Q16 steps), until the puck's next square lands.
        if sq.d as u32 != a.d || sq.c != a.fc || sq.s != a.fs {
            let (fc, fs) = (a.fc as f32 / 16384., a.fs as f32 / 16384.);
            let (sc, ss) = (sq.c as f32 / 16384., sq.s as f32 / 16384.);
            let (kc, ks) = (sc * fc + ss * fs, ss * fc - sc * fs);
            let k = sq.d as f32 / a.d as f32;
            let (half, d0) = (sq.d as f32 * 0.5, 0.5 - a.d as f32 * 0.5);
            let q16 = |v: f32| (v * 65536.) as i32 as u32;
            w[e::RESAMPLE as usize] = 1;
            w[e::U0 as usize] = q16((d0 * kc - d0 * ks) * k + half - 0.5);
            w[e::V0 as usize] = q16((d0 * ks + d0 * kc) * k + half - 0.5);
            w[e::CU as usize] = q16(kc * k);
            w[e::SU as usize] = q16(ks * k);
        }
        w[e::PLANE_LO as usize] = a.plane as u32;
        w[e::PLANE_HI as usize] = (a.plane >> 32) as u32;
        // A square on a fill: the fill's words in its entry after the table, its lines' width in glass pixels whatever size the circle is shown at (`arrow` left such a circle to the GPU only while its kernel with fills is loaded).
        if let Some(f) = sq.fill {
            w[e::FILL as usize] = ferros_puck::fill::WEEK_SPIRAL as u32;
            let at = (FILLS_WORD + k as u32 * FILL_WORDS) as usize;
            out[at..at + FILL_WORDS as usize].copy_from_slice(&crate::gpu_fill::words(&ferros_puck::fill::WeekSpiral::from_bytes(&f), sq.d as u32, a.d as f32 / sq.d as f32));
        }
        k += 1;
    }
    k
}

/// The person's base as the last scene saw it (ferros_sys `device_base`).
static BASE_SEEN: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);

/// The scene is drawn (`deck`: the deck's own canvas, not a flight's image): each bound puck's view compared with what it heard last, and told on a change: shown or hidden, large or not, a pixel of diameter, or a turn of half a pixel at its rim.
pub fn scene_end(deck: bool) {
    let seen = unsafe { SEEN };
    // A circle not on the glass this scene is composed by nobody; the squares this scene gives the GPU are what its view should name. Not for a flight's image (`deck` false), which the CPU draws whole into a surface of its own.
    if deck {
        for j in 0..N {
            if !seen[j].shown {
                unsafe { ARROWS[j] = None };
            }
        }
        crate::gpu::pucks_want(unsafe { WANT });
    }
    let es = lock();
    let bound = unsafe { &*(&raw const BOUND) };
    // The person's base changed (Settings, Units): every puck hears its view again, so a face written in the base is written anew (owner, 2026-11-18, on basecalc: "It doesn't seem to pull my base setting").
    let base = ferros_sys::device_base();
    let rebased = BASE_SEEN.swap(base, Ordering::AcqRel) != base;
    for (j, b) in bound.iter().enumerate().filter(|(_, b)| **b != [0; 64]) {
        let Some(e) = es.iter_mut().find(|e| &e.id == b) else { continue };
        let (a, n) = (e.view, seen[j]);
        // Shown at a size its newest square was not drawn at: stretched (resampled) until the puck's next square lands (`due`).
        if deck && n.shown && e.cur.is_some_and(|sq| sq.d != n.d) && e.stretched_at == 0 {
            e.stretched_at = ferros_sys::now();
        }
        // sin of the angle between the two turns, Q28, times the radius in pixels: past half a pixel at the rim (2^27 · d, in the same units) the face would draw differently.
        let sin = (a.c as i64 * n.s as i64 - a.s as i64 * n.c as i64).abs();
        let turned = sin * n.d as i64 >= 1 << 28;
        if a.shown != n.shown || a.large != n.large || a.d != n.d || turned || (rebased && n.shown) {
            e.view = n;
            tell(e);
            count(2);
        }
    }
    unlock();
}

/// The square each bound puck had on the glass at the last flip (its `seq`): what `quick` compares a new one with.
static mut FLIPPED: [u32; N] = [0; N];

/// Whether a flip is owed now rather than at the next 10 Hz one (owner, 2026-12-09: "when the finger is down, it should run at 120, not 10"): a puck on the glass has a square newer than the one the last flip showed, and either the GPU composes its circle (docs/PUCK-LAYERS.md "The four phases": a puck's rate is its own flips', each shown at the next panel frame, its cost one job over its circle) or, on the CPU's path, a finger is on it or it is in motion a finger started (`call::MOVING`), where each flip costs a box redrawn on the CPU and the rest wait for the 10 Hz one. Without it a dragged puck's squares waited for the dither's 10 Hz flip, whatever its own rate (the calendar at about 12 frames a second under a finger).
pub fn quick() -> bool {
    let bound = unsafe { &*(&raw const BOUND) };
    let seen = unsafe { &*(&raw const SEEN) };
    let flipped = unsafe { &*(&raw const FLIPPED) };
    let es = lock();
    let mut any = false;
    for j in 0..N {
        if bound[j] == [0; 64] || !seen[j].shown {
            continue;
        }
        if let Some(e) = es.iter().find(|e| e.id == bound[j]) {
            any |= (is_arrow(j) || e.finger || e.moving) && e.cur.is_some() && e.seq != flipped[j];
        }
    }
    unlock();
    any
}

/// A scaling measured (main.rs, the kept line when it ends; the owner, 2026-12-09: "I'd keep render stats fo sho"): the squares the pucks answered a size with, the µs those answers took summed and the most, and how far the shown circles stood from their squares, Q8 of the side: the most a square was shrunk to its circle (square over circle) and the most it was stretched (circle over square). Set and read by the render thread alone.
static mut SCALE: [u64; 5] = [0; 5];

/// Whether any circle on the glass is shown at a size its square was not drawn at (resampled), and the most its square is shrunk and stretched now, folded into `SCALE`.
pub fn stretched() -> bool {
    let seen = unsafe { &*(&raw const SEEN) };
    let bound = unsafe { &*(&raw const BOUND) };
    let st = unsafe { &mut *(&raw mut SCALE) };
    let es = lock();
    let mut any = false;
    for j in 0..N {
        let n = seen[j];
        let Some(sq) = es.iter().find(|e| e.id == bound[j] && bound[j] != [0; 64]).and_then(|e| e.cur) else { continue };
        if !n.shown || sq.d == n.d {
            continue;
        }
        any = true;
        // No divide by zero: a shown circle's side is at least 2 (the scene draws none under a pixel of radius) and a square of side 0 is refused at its SHOW.
        st[3] = st[3].max(((sq.d as u64) << 8) / n.d as u64);
        st[4] = st[4].max(((n.d as u64) << 8) / sq.d as u64);
    }
    unlock();
    any
}

/// The scaling's numbers (`SCALE`), taken and reset: answers, their µs summed, the longest, the most shrunk and the most stretched (Q8).
pub fn scale_stats() -> [u64; 5] {
    let st = unsafe { &mut *(&raw mut SCALE) };
    let out = *st;
    *st = [0; 5];
    out
}

/// Whether a finger is on any puck now (op 90's down to its lift): the render thread measures the gesture's frames (main.rs, the kept line at its lift).
pub fn fingered() -> bool {
    let es = lock();
    let any = es.iter().any(|e| e.finger);
    unlock();
    any
}

/// A flip showed a phase: each bound puck's square as it stands is the one on the glass (`quick`).
pub fn flipped() {
    let bound = unsafe { &*(&raw const BOUND) };
    let es = lock();
    for j in 0..N {
        let s = es.iter().find(|e| e.id == bound[j] && bound[j] != [0; 64]).map_or(0, |e| e.seq);
        unsafe { FLIPPED[j] = s };
    }
    unlock();
}

/// The deck showed a frame (a flip): every puck on the glass that asked for frames hears it.
pub fn frame() {
    let es = lock();
    for e in es.iter_mut().filter(|e| e.frames && e.view.shown && e.held.is_some()) {
        tell(e);
        count(1);
    }
    unlock();
}

/// The top of a render pass: every square handed over is taken (from here on this server reads it, and its puck may draw elsewhere: answered), and a square whose puck has ended is dropped. Whether the deck must be drawn again whole (a binding, a puck gone, or `whole`: a new square too, for a display with no flips to carry it); a new square alone is otherwise drawn into each phase at its flip (`phase_due`), the puck's box alone.
pub fn due(whole: bool) -> bool {
    let mut any = DIRTY.swap(false, Ordering::AcqRel);
    let bound = unsafe { &*(&raw const BOUND) };
    let es = lock();
    for e in es.iter_mut() {
        // A square the GPU composes, handed over since the stamp its tables were made from (its slot grew or shrank, docs/PUCK-LAYERS.md "A square's frames"): not taken until op 5 carries the change (gpu.rs `puck_wait`), so no job reads a frame its tables do not map (ordinal 15, 2026-12-09: a TRANSLATION_FAULT on a square past its slot's first frame, after the deck packed and the circles grew). Its puck waits in its call meanwhile, so the square the display has stays whole and is shown, resampled.
        if let Some((sq, _)) = e.pending {
            let arrow = bound.iter().position(|b| *b == e.id && e.id != [0; 64]).is_some_and(is_arrow);
            if arrow && !crate::gpu::puck_stamped(sq.slot as usize, sq.resizes) {
                crate::gpu::puck_wait(sq.slot as usize, sq.resizes);
                continue;
            }
        }
        if let Some((sq, tok)) = e.pending.take() {
            // The puck's answer to a size its circle was shown at: from the scene that first stretched its square to this one taken (a hold for its stamp included, above).
            if e.stretched_at != 0 {
                let us = ferros_sys::us_since(e.stretched_at);
                e.stretched_at = 0;
                let st = unsafe { &mut *(&raw mut SCALE) };
                st[0] += 1;
                st[1] += us;
                st[2] = st[2].max(us);
            }
            e.cur = Some(sq);
            e.seq = e.seq.wrapping_add(1);
            ferros_sys::reply(&tok, &[call::OK]);
            count(0);
            any |= whole;
        }
        if e.cur.is_some_and(|sq| !live(&sq)) {
            e.cur = None;
            e.seq = e.seq.wrapping_add(1);
            any = true;
        }
    }
    unlock();
    any
}

/// Puck j's sprite key: the square it was drawn from (each taken square counts).
pub fn key(j: usize) -> i64 {
    let id = unsafe { &*(&raw const BOUND) }[j];
    let es = lock();
    let k = es.iter().find(|e| e.id == id && id != [0; 64]).map_or(0, |e| e.seq as i64 + 1);
    unlock();
    k
}

/// `draw_into`'s rows: a circle's box is at most the panel's width plus its edge, inside the clip; the widest panel ferros drives is under 2^11.
const ROW_MAX: usize = 1 << 11;
/// The threads that draw the scene's list (the publish workers and the render thread, `draw::thread_slot`): each its own rows, since a puck's square is drawn by bands across them (`Item::Puck`, 2026-11-20).
const THREADS: usize = super::PUB_WORKERS + 1;
static mut ROW: [[u64; ROW_MAX]; THREADS] = [[0; ROW_MAX]; THREADS];
static mut BAKED: [[u64; ROW_MAX]; THREADS] = [[0; ROW_MAX]; THREADS];
static mut COV: [[f32; ROW_MAX]; THREADS] = [[0.; ROW_MAX]; THREADS];

/// The square of each puck the canvas holds whole (its `seq`), at the geometry of the last scene; None: not known (never drawn whole since the last whole frame, or drawn in part from a newer square).
/// A phase that lacks a puck's newest square while the canvas holds it is only published from the canvas, never drawn again (2026-11-20, the Pro: a new square was sampled once for each of the four phases, 16 ms a box).
/// Only the render thread touches it, between draws.
static mut CANVAS: [Option<u32>; N] = [None; N];

/// Puck j's newest square's `seq`, while it has one that lives.
fn seq_of(j: usize) -> Option<u32> {
    let id = unsafe { &*(&raw const BOUND) }[j];
    let es = lock();
    let s = es.iter().find(|e| e.id == id && id != [0; 64]).and_then(|e| e.cur.filter(live).map(|_| e.seq));
    unlock();
    s
}

/// Whether puck j has a square to draw (else its circle shows its name on the plane).
/// Puck j's own icon as a scene icon (the bind's), 0 for none. The render thread's read; the bind writes it under the table's lock on the receive thread, one byte.
pub fn icon(j: usize) -> u8 {
    unsafe { (*(&raw const BOUND_ICON))[j] }
}

pub fn has_square(j: usize) -> bool {
    seq_of(j).is_some()
}

/// A whole frame is drawn into the canvas: what it held of each puck is forgotten, and the frame's own draws say it again (`canvas_drew`).
pub fn canvas_forget() {
    unsafe { CANVAS = [None; N] };
}

/// Puck j was drawn into the canvas from its newest square: its whole box (`whole`), or a part of it (a clip that cut it), which leaves the canvas mixed unless it held that square already.
pub fn canvas_drew(j: usize, whole: bool) {
    let s = seq_of(j);
    unsafe {
        if whole {
            CANVAS[j] = s;
        } else if CANVAS[j] != s {
            CANVAS[j] = None;
        }
    }
}

/// Whether the canvas holds puck j's newest square whole: a phase that lacks it needs only the box published.
pub fn canvas_holds(j: usize) -> bool {
    let s = seq_of(j);
    s.is_some() && unsafe { CANVAS[j] } == s
}

/// Draw puck j's square into `px` (w × h, inside `clip`): the circle at (cx, cy) radius r (Q8 pixels), its face turned (fc, fs) Q14, each pixel sampled from the square (bilinear, the turn between the square's and the face's undone, its size to the circle's), trimmed by the circle's edge and baked, under what is there. False when the puck has handed no square yet (the caller shows its plane).
#[allow(clippy::too_many_arguments)]
pub fn draw_into(px: &mut [Px], w: usize, clip: draw::Rect, j: usize, cx: i64, cy: i64, r: i64, fc: i64, fs: i64) -> bool {
    let id = unsafe { &*(&raw const BOUND) }[j];
    let sq = {
        let es = lock();
        let sq = es.iter().find(|e| e.id == id && id != [0; 64]).and_then(|e| e.cur);
        unlock();
        sq
    };
    let Some(sq) = sq.filter(live) else { return false };
    let (d, stride) = (sq.d as usize, ferros_puck::row(sq.d as u64) as usize);
    // SAFETY: the pucks' window maps every block of a held slot (a frame of its puck's, or the blank frame), and the square was checked against the bytes the kernel says the puck holds when it was handed over; a puck that ended or shrank since leaves the blank frame there, never a fault.
    let src = unsafe { core::slice::from_raw_parts((ferros_sys::PUCKS_WINDOW as usize + sq.slot as usize * ferros_sys::PUCK_BYTES + 64 + sq.off as usize) as *const u64, stride * d) };
    let (rf, cxf, cyf) = (r as f32 / 256., cx as f32 / 256., cy as f32 / 256.);
    // The turn from the face to the square: the face's turn undone, the square's applied.
    let (fc, fs) = (fc as f32 / 16384., fs as f32 / 16384.);
    let (sc, ss) = (sq.c as f32 / 16384., sq.s as f32 / 16384.);
    let (kc, ks) = (sc * fc + ss * fs, ss * fc - sc * fs);
    // Square pixels per screen pixel.
    let k = d as f32 / (2. * rf);
    let half = d as f32 * 0.5;
    // The circle's box, a pixel wider for its edge, inside the clip (the screen, or the sprite, or the region being redrawn): pixels outside it are not this draw's.
    let x0 = (((cx - r) >> 8) as i32 - 1).max(clip.x0);
    let x1 = (((cx + r) >> 8) as i32 + 2).min(clip.x1);
    let y0 = (((cy - r) >> 8) as i32 - 1).max(clip.y0);
    let y1 = (((cy + r) >> 8) as i32 + 2).min(clip.y1);
    if x0 >= x1 || y0 >= y1 {
        return true;
    }
    let n = (x1 - x0) as usize;
    // The rows in fixed buffers, nothing on the heap: this process's heap is a bump that only the text draws reset, so a deck with no words on it (no labels) never gave back three rows a puck redraw, and the display ran out of memory 16 minutes into the 8a's first pucks (2026-11-18, "memory allocation of 5272 bytes failed").
    // Each drawing thread its own (`THREADS`): the scene's list draws a puck by bands across the publish workers and the render thread.
    let t = draw::thread_slot();
    // SAFETY: row set t is this thread's alone (`draw::thread_slot` is unique to each drawing thread), so nothing else holds these.
    let (row, baked, cov): (&mut [u64; ROW_MAX], &mut [u64; ROW_MAX], &mut [f32; ROW_MAX]) = unsafe { (&mut (*(&raw mut ROW))[t], &mut (*(&raw mut BAKED))[t], &mut (*(&raw mut COV))[t]) };
    let (row, baked, cov) = (&mut row[..n], &mut baked[..n], &mut cov[..n]);
    // WHY the bounds: a pixel at the circle's rim, turned and scaled into the square, lands up to a pixel past its side (and anywhere past it while the circle is turned or sized since the square was drawn); past the side is nothing.
    let at = |x: i32, y: i32| -> u64 { if x >= 0 && y >= 0 && (x as usize) < d && (y as usize) < d { src[y as usize * stride + x as usize] } else { 0 } };
    let bake = crate::bake::now();
    // The square's coordinates step along a row by fixed amounts (the turn and the scale are the row's), Q16: one multiply-add a pixel, as `draw::icon` samples (2026-11-18, the 8a: the float sampler with a square root a pixel took 30 ms for the clock's 606-pixel circle at every box).
    let q16 = |v: f32| (v * 65536.) as i64;
    let (du, dv) = (q16(kc * k), q16(ks * k));
    let (rin, rout) = (rf - 1., rf + 1.);
    // The fill the square lies on (ferros_puck::fill), worked out here a pixel at a time as the GPU's kernel does it (`WeekSpiral::px`, the same sum): its constants at this circle's scale, glass pixels a square pixel.
    let fill = sq.fill.map(|f| {
        let f = ferros_puck::fill::WeekSpiral::from_bytes(&f);
        (f, f.consts(1. / k))
    });
    for y in y0..y1 {
        let dy = y as f32 + 0.5 - cyf;
        // The row's reach outside the edge and its span wholly inside it, from the circle: two roots a row, not one a pixel.
        let reach2 = rout * rout - dy * dy;
        if reach2 <= 0. {
            continue;
        }
        let reach = libm::sqrtf(reach2);
        let inner2 = rin * rin - dy * dy;
        let inner = if inner2 > 0. { libm::sqrtf(inner2) } else { -1. };
        let xa = (libm::floorf(cxf - reach) as i32).max(x0);
        let xb = (libm::ceilf(cxf + reach) as i32).min(x1);
        if xa >= xb {
            continue;
        }
        let (qa, qb) = ((xa - x0) as usize, (xb - x0) as usize);
        let dx0 = xa as f32 + 0.5 - cxf;
        let mut u = q16((dx0 * kc - dy * ks) * k + half - 0.5);
        let mut v = q16((dx0 * ks + dy * kc) * k + half - 0.5);
        for q in qa..qb {
            let dx = (x0 + q as i32) as f32 + 0.5 - cxf;
            // Wholly inside: coverage 1, no root; near the edge, the C¹ edge of the distance.
            cov[q] = if dx.abs() < inner { 1. } else { ferros_puck::draw::edge(libm::sqrtf(dx * dx + dy * dy) - rf) };
            if cov[q] <= 0. {
                row[q] = 0;
            } else {
                let (iu, iv) = ((u >> 16) as i32, (v >> 16) as i32);
                let (fu, fv) = ((u >> 8 & 0xFF) as u64, (v >> 8 & 0xFF) as u64);
                row[q] = bilerp(at(iu, iv), at(iu + 1, iv), at(iu, iv + 1), at(iu + 1, iv + 1), fu, fv);
                // The fill under the ink, at the pixel's place from the square's centre (its index plus a half, less half the side).
                if let Some((f, c)) = &fill {
                    let place = |w: i64| w as f32 * (1. / (1 << 16) as f32) + 0.5 - half;
                    row[q] = ferros_puck::square::under(row[q], f.px(c, place(u), place(v)));
                }
            }
            u += du;
            v += dv;
        }
        bake.g2t_row(&row[qa..qb], &mut baked[qa..qb]);
        let base = y as usize * w;
        for q in qa..qb {
            let a = row[q] >> 48;
            if a == 0 || cov[q] <= 0. {
                continue;
            }
            // Baked light with the square's own α (the light of a premultiplied code is premultiplied, as the canvas holds it: the windows' decode, main.rs `layer_row`), then every lane trimmed by the circle's edge where it is partly covered.
            let p = a << 48 | (baked[q] & 0xFFFF_FFFF_FFFF);
            let t = if cov[q] >= 1. {
                p
            } else {
                let e = (cov[q] * 65535.) as u64;
                (0..4).fold(0u64, |v, k| v | ((p >> (16 * k) & 0xFFFF) * e + 0x7FFF) / 0xFFFF << (16 * k))
            };
            let i = base + x0 as usize + q;
            px[i] = draw::under(px[i], t);
        }
    }
    true
}

/// Bilinear between four G2t16 pixels, two lanes per multiply (α and G, then R and B, each pair riding one word's two 32-bit halves); `fu`, `fv` in 256ths (as draw.rs `bilerp` for the canvas).
#[inline(always)]
fn bilerp(p00: u64, p10: u64, p01: u64, p11: u64, fu: u64, fv: u64) -> u64 {
    let (w00, w10, w01, w11) = ((256 - fu) * (256 - fv) >> 8, fu * (256 - fv) >> 8, (256 - fu) * fv >> 8, fu * fv >> 8);
    const M: u64 = 0x0000_FFFF_0000_FFFF;
    let rb = (p00 & M) * w00 + (p10 & M) * w10 + (p01 & M) * w01 + (p11 & M) * w11;
    let ga = (p00 >> 16 & M) * w00 + (p10 >> 16 & M) * w10 + (p01 >> 16 & M) * w01 + (p11 >> 16 & M) * w11;
    (rb >> 8 & M) | (ga >> 8 & M) << 16
}

/// Whether the deck is covered (an app in front, the screen off) as last said: while it is, no puck's circle is on the glass.
static COVERED: AtomicBool = AtomicBool::new(false);

/// The deck covered or shown again: covered, every puck hears its circle is off the glass (it draws nothing until it is back); shown again, the next scene says where each is.
pub fn covered(now: bool) {
    if COVERED.swap(now, Ordering::AcqRel) == now || !now {
        return;
    }
    let es = lock();
    for e in es.iter_mut().filter(|e| e.view.shown) {
        e.view = HIDDEN;
        tell(e);
    }
    unlock();
}

/// What the pucks did since the last read (`counts`): squares taken, frames told, views told, whole redraws they caused, boxes drawn into a phase at its flip. For the display's ten-second line.
static COUNTS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

/// One more of count `k`.
pub fn count(k: usize) {
    COUNTS[k].fetch_add(1, Ordering::Relaxed);
}

/// The counts since the last read, each back to zero.
pub fn counts() -> [u64; 6] {
    core::array::from_fn(|k| COUNTS[k].swap(0, Ordering::Relaxed))
}

/// The square each dither phase holds of each puck (its `seq`, 0 nothing known): what a flip still owes a phase.
static mut PHASE_SEQ: [[u32; N]; 4] = [[0; N]; 4];

/// A circle's box at (sx, sy) radius sr (Q8 pixels), with a margin for its edge, on the screen: what a puck's redraw covers, and what a draw must cover to hold its square whole (`canvas_drew`).
pub fn box_of(sx: i64, sy: i64, sr: i64, width: usize, height: usize) -> draw::Rect {
    draw::Rect { x0: ((sx - sr) >> 8) as i32 - 3, y0: ((sy - sr) >> 8) as i32 - 3, x1: ((sx + sr) >> 8) as i32 + 4, y1: ((sy + sr) >> 8) as i32 + 4 }.clip(width, height)
}

/// The boxes phase `k` lacks before it is shown: each bound puck on the glass whose newest square that phase does not hold yet, by the puck (j) and its circle's box with a margin for its edge (Q8 geometry of the last scene; `box_of`). How many, into `out`.
pub fn phase_due(k: usize, width: usize, height: usize, out: &mut [(usize, draw::Rect); N]) -> usize {
    let bound = unsafe { &*(&raw const BOUND) };
    let seen = unsafe { &*(&raw const SEEN) };
    let geom = unsafe { &*(&raw const GEOM) };
    let es = lock();
    let mut n = 0;
    for j in 0..N {
        if bound[j] == [0; 64] || !seen[j].shown {
            continue;
        }
        let Some(e) = es.iter().find(|e| e.id == bound[j]) else { continue };
        if e.cur.is_some() && unsafe { PHASE_SEQ[k][j] } != e.seq {
            let (sx, sy, sr, _, _) = geom[j];
            out[n] = (j, box_of(sx, sy, sr, width, height));
            n += 1;
        }
    }
    unlock();
    n
}

/// Phase `k` now holds every bound puck's newest square (drawn into it by the flip), or every phase does (`all`: a whole frame was published).
pub fn phase_drew(k: usize, all: bool) {
    let bound = unsafe { &*(&raw const BOUND) };
    let es = lock();
    for j in 0..N {
        let s = es.iter().find(|e| e.id == bound[j] && bound[j] != [0; 64]).map_or(0, |e| e.seq);
        unsafe {
            if all {
                for p in 0..4 {
                    PHASE_SEQ[p][j] = s;
                }
            } else {
                PHASE_SEQ[k][j] = s;
            }
        }
    }
    unlock();
}

/// `us` more of the boxes' drawing time (count 5).
pub fn count_us(us: u64) {
    COUNTS[5].fetch_add(us, Ordering::Relaxed);
}
