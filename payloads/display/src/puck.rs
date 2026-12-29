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
const _: () = assert!(N <= crate::gpu_layout::ITEMS_MAX as usize, "the deck kernel's walk is recorded for every puck the deck holds");
/// The `puck` endpoint (init's slot 9, the old heap region's: kernel service.rs `home_grants`).
pub const S_PUCK: u64 = 9;
/// The kernel's stamp ahead of every call: identity 64, then the caller's square (`ferros_sys::squares::Held`: its id, the count of its frames' changes, the bytes it holds past its porch).
const STAMP: usize = 64 + ferros_sys::squares::Held::BYTES;

/// Whether a scene icon is a puck's.
pub fn is_puck(icon: u8) -> bool {
    (PUCK0..PUCK0 + N as u8).contains(&icon)
}

/// A square handed over: where in the puck's slot (slot, generation, and the count of its frames' changes then), how far past its porch, its side and the turn it was drawn at (Q14), and the fill it lies on when it came with one (ferros_puck::fill, a week spiral's wire bytes: the square is the ink alone, and what is under it is worked out at each pixel).
#[derive(Clone, Copy, PartialEq, Eq)]
struct Square {
    /// The square's id, the kernel's count never used again (ferros_squares): this square, this life of its holder.
    id: u64,
    resizes: u32,
    off: u32,
    d: u16,
    c: i16,
    s: i16,
    fill: Option<[u8; ferros_puck::fill::WEEK_SPIRAL_BYTES]>,
}

/// A circle's view: on the glass, large, focused (the deck's word, `seen`), diameter in pixels, turn (Q14).
#[derive(Clone, Copy, PartialEq, Eq)]
struct View {
    shown: bool,
    large: bool,
    focused: bool,
    d: u16,
    c: i16,
    s: i16,
}
const HIDDEN: View = View { shown: false, large: false, focused: false, d: 0, c: 1 << 14, s: 0 };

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
    /// Asked to hear a finger's landing at once (`call::PRESS`).
    press: bool,
    /// Taps not yet heard: (x, y) Q14 of the radius in the face's frame.
    taps: [(i16, i16); call::TAPS],
    ntaps: usize,
    /// Drag points not yet heard (op 90): (x, y) as a tap's, and the phase.
    drags: [(i16, i16, u8); call::DRAGS],
    ndrags: usize,
    /// A watch held: its reply token.
    held: Option<[u8; 32]>,
    /// Whether this display has answered a watch of its puck yet. The first is answered at once whatever count it carries (2026-12-13): the count is the display's own, begun again with each display, so a puck's count from the display before can equal this one's and its watch be held with nothing to wake it, while this display has no square of it.
    heard: bool,
    /// The bytes its slot held past the porch at its last call (the kernel's stamp): a square the GPU reads must lie inside them (`table`), since a slot shrunk since its square was handed over no longer maps the rest.
    bytes: u64,
    /// When a scene first showed its circle at a size its newest square was not drawn at (`ferros_sys::now`), 0 while it is not: the time to its next square is the puck's answer to a size (`scale_stats`).
    stretched_at: u64,
}

const FREE: Entry = Entry { id: [0; 64], cur: None, pending: None, seq: 0, view: HIDDEN, view_n: 0, frames: false, finger: false, moving: false, press: false, taps: [(0, 0); call::TAPS], ntaps: 0, drags: [(0, 0, 0); call::DRAGS], ndrags: 0, held: None, heard: false, bytes: 0, stretched_at: 0 };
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

/// An orb (docs/PUCK-LAYERS.md "An orb"; owner, 2026-12-29, of a signing key's picture on a kist's card: "we just sampler it like a deck item"): a square in the slot of a program that is no puck, composed as a circle wherever a page op of the system's names its token (op 106).
/// Kept by the slot and generation the kernel's stamp named when it was made, never by an identity: `cur` the square this server reads, `pending` one handed over that the render thread has not taken (with its reply token), `bytes` what the stamp last said the slot holds.
#[derive(Clone, Copy)]
struct Orb {
    token: u32,
    /// The square it lies in, by the id the kernel's stamp named when it was made.
    id: u64,
    cur: Option<Square>,
    pending: Option<(Square, [u8; 32])>,
    bytes: u64,
}
/// The orbs, as many as were made and not let go; touched under `LOCK`, as the pucks' table is.
static mut ORBS: crate::Kept<Orb> = crate::Kept::NEW;
/// The last token given: each orb the next number, 0 never (it asks for a new one).
static mut ORB_SERIAL: u32 = 0;
/// Where the open page puts its orbs this frame (main.rs `ring_frame`, from its op 106s): token, then the circle's centre and radius on the glass, Q8 pixels. The render thread's alone.
static mut ORB_AT: crate::Kept<(u32, i64, i64, i64)> = crate::Kept::NEW;
/// The slots the orbs' squares lie in, as `WANT` names the pucks' (a nibble a slot, its generation), and the pucks' own set as the last scene left it: the view names both (`orbs_want`).
static mut ORB_WANT: crate::Kept<u64> = crate::Kept::NEW;
static mut PUCK_WANT_SAID: crate::Kept<u64> = crate::Kept::NEW;

/// The orbs' table, for a caller that holds `LOCK`.
fn orbs() -> &'static mut crate::Kept<Orb> {
    unsafe { &mut *(&raw mut ORBS) }
}

/// What `table` last said of the open page's orbs (a line a change): how many the page placed, how many it composed, and the first one's cause when it was left out (G#FF nothing said yet).
static mut ORB_SAID: (usize, usize, u8) = (0, 0, 0xFF);
/// Whether the last table left out an orb the page placed: a stamp or a naming that comes has the page drawn again (`due`).
static ORB_LEFT: AtomicBool = AtomicBool::new(false);
/// How many orbs the GPU could read at the render thread's last look (`due`).
static mut ORB_READY: usize = 0;

/// The rows the orbs are composed on in a frame whose page is no ring (the page drawn into the canvas while its circle moves): the page's band within the glass. None in a frame with a ring, whose rows are the ring's, and in one with no page.
static mut ORB_ROWS: Option<(i32, i32)> = None;

/// The open page's orbs this frame, none with no page up (main.rs `ring_frame` for a page that is a ring, the camera op for one drawn into the canvas; each frame).
/// `rows`: the band of a page drawn into the canvas, None for a ring's (the ring's own rows are the deck job's).
pub fn orbs_at(rows: Option<(i32, i32)>, at: impl Iterator<Item = (u32, i64, i64, i64)>) {
    let list = unsafe { &mut *(&raw mut ORB_AT) };
    list.clear();
    list.extend(at);
    unsafe { ORB_ROWS = rows };
}

/// An orb's square was taken, let go, or became readable since the last look (`orbs_owed`): the places the page puts its orbs at are owed to every phase.
static ORB_OWED: AtomicBool = AtomicBool::new(false);

/// The glass's rectangle that holds every orb the open page places, when one of them changed since the last look (a newer square taken, an orb let go or dropped, one newly readable); empty otherwise. The render thread's, each pass.
/// WHY this and not the deck's last frame drawn again (`due`'s answer, which it was until 2026-12-29): with a page open the frame kept for that is the deck's, a plain frame with no page in it, and drawing it again took the page's orbs off the glass until the map next drew the page (the Pro that day: "the page placed A#0 orbs" 3 ms after each fine square was taken, for a quarter second, for 1.7 s, or for good).
/// The page is at rest in its ring and the table is written anew for every job, so the orbs' own rectangle composed again is the whole of what changed.
pub fn orbs_owed() -> crate::draw::Rect {
    if !ORB_OWED.swap(false, Ordering::AcqRel) {
        return crate::draw::Rect::EMPTY;
    }
    // A pixel past the circle each way, for its edge's ramp.
    unsafe { (*(&raw const ORB_AT)).iter() }.fold(crate::draw::Rect::EMPTY, |all, &(_, cx, cy, r)| all.union(crate::draw::Rect { x0: ((cx - r) >> 8) as i32 - 1, y0: ((cy - r) >> 8) as i32 - 1, x1: ((cx + r) >> 8) as i32 + 2, y1: ((cy + r) >> 8) as i32 + 2 }))
}

/// The rows of a canvas page's orbs (`orbs_at`), for the deck's job (the render thread's, as the list is).
pub fn orb_rows() -> Option<(i32, i32)> {
    unsafe { ORB_ROWS }
}

/// The view's squares said again when the orbs' slots changed (`due`): the pucks' as the last scene named them and the orbs'.
fn orbs_want(set: alloc::vec::Vec<u64>) {
    let (orbs, pucks) = unsafe { (&mut *(&raw mut ORB_WANT), &*(&raw const PUCK_WANT_SAID)) };
    if orbs[..] != set[..] {
        orbs.set(&set);
        // This pass's scratch (the render thread's heap), read by `pucks_want` before the pass ends.
        let mut all = pucks.to_vec();
        all.extend_from_slice(orbs);
        crate::gpu::pucks_want(&all);
    }
}
/// A new square or binding since the render thread last looked: the frame is drawn again.
static DIRTY: AtomicBool = AtomicBool::new(false);
/// Measuring (owner, 2026-12-23: "The pack to fit almost always jitters"; komodo the same day: a pack's passes of 33 and 48 ms with 14 and 46 ms of them the deck's last frame drawn again, and no line for who asked): who asked for the deck to be drawn again whole since the render thread last looked, bit k cause k of `WHY`.
static ASKED: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// The causes of a whole redraw of the deck (`redraw`, `due`), by number; main.rs says them in a long pass's line and counts them in the ten seconds' line.
pub const WHY: [&str; 15] = [
    "the GPU came ready",
    "a square newly named in the GPU's view",
    "a stamp carried a slot's frames",
    "a circle changed hands in a shifted frame",
    "the pucks' circles fell to their icons",
    "a circle left out of a deck job",
    "a circle's buffer drawn at its size",
    "the circles' arena full at rest",
    "the sized circles fell to the canvas",
    "a binding",
    "a first or moved square of a circle on its icon",
    "a square's puck ended",
    "a readable square for a circle on its icon",
    "a new square with no flips",
    "an orb's square taken or gone",
];

/// The causes asked since the last read (`ASKED`), taken.
pub fn asked() -> u32 {
    ASKED.swap(0, Ordering::AcqRel)
}
/// The squares that live, from the kernel: `LIVE` is the bell's word (SYS_BELL `BELL_PUCKS`), a count of the set's changes; `LIVE_IDS` the ids of the set read at count `LIVE_AT` (`ferros_sys::squares`, the render thread's alone, read again when the word has moved: `live_read`).
static LIVE: AtomicU64 = AtomicU64::new(0);
static LIVE_BELL: AtomicBool = AtomicBool::new(false);
static mut LIVE_IDS: crate::Kept<u64> = crate::Kept::NEW;
static mut LIVE_AT: u64 = u64::MAX;
static mut LIVE_BUF: crate::Kept<u8> = crate::Kept::NEW;

/// The living squares read again when the bell's count is not the one the list in hand was read at. The render thread's, outside the table's lock: a call to the kernel.
fn live_read() {
    if LIVE.load(Ordering::Acquire) == unsafe { LIVE_AT } {
        return;
    }
    let (ids, buf) = unsafe { (&mut *(&raw mut LIVE_IDS), &mut *(&raw mut LIVE_BUF)) };
    let cap = ferros_sys::cap(unsafe { super::PANIC_GRANTS }, super::S_APPSURF);
    loop {
        // The list's length, written only when it fits: the room grown to it and asked again (the set can have grown between the two).
        let Some(need) = ferros_sys::squares(cap, buf) else { return };
        if need > buf.len() {
            buf.resize(need, 0);
            continue;
        }
        let Some(list) = ferros_sys::squares::List::read(&buf[..need]) else { return };
        ids.clear();
        ids.extend(list.iter().map(|s| s.id));
        unsafe { LIVE_AT = list.changes };
        return;
    }
}

fn lock() -> &'static mut [Entry; N] {
    while LOCK.compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
        core::hint::spin_loop();
    }
    unsafe { &mut *(&raw mut ENTRIES) }
}

fn unlock() {
    LOCK.store(false, Ordering::Release);
}

/// Whether the square's holder still lives, by the list last read (`live_read`): its id is the kernel's for one square in one life, so an id in the list is that square.
fn live(sq: &Square) -> bool {
    unsafe { (*(&raw const LIVE_IDS)).contains(&sq.id) }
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
    out[6] = e.view.large as u8 | (e.view.focused as u8) << 1;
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
    ASKED.fetch_or(1 << 9, Ordering::AcqRel);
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

/// Op 90 from the deck (the system's alone): `[scene index u8][x u16][y u16][phase u8]`, a finger dragged on that circle while it is the centred one (`call::DRAG_DOWN` where it landed, `DRAG_MOVE` where it is each frame it moves, `DRAG_UP` where it lifted), passed thru to its puck in the face's own frame as a tap is. Answers 0, or 1 when the circle is no puck's or the phase is none it knows.
/// A puck that asked for presses (`call::PRESS`; owner, 2026-12-15: "Keys do not light when finger goes down") hears a finger from its landing: the deck says it at once (`DRAG_LANDED`, heard as a down), then the moves, and the lift or the touch taken away (`DRAG_CANCEL`); the deck's down after the slop is nothing to it, nor is a point with no landing before it, and the answer is 2 (`HEARS_PRESSES`), by which the deck knows the lift is no tap. Any other puck hears what it did before: nothing of a landing, and a touch taken away as a lift.
pub fn drag(m: &[u8]) -> u8 {
    if m.len() < 6 || m[5] > call::DRAG_LANDED {
        return 1;
    }
    let j = unsafe { BY_SCENE[m[0] as usize] } as usize;
    if j >= N {
        return 1;
    }
    let (x, y) = face_point(j, &m[1..5]);
    let id = unsafe { (*(&raw const BOUND))[j] };
    let es = lock();
    let mut said = 0;
    if let Some(e) = es.iter_mut().find(|e| e.id == id && id != [0; 64]) {
        let phase = match (e.press, m[5]) {
            (true, call::DRAG_LANDED) => Some(call::DRAG_DOWN),
            (true, call::DRAG_DOWN) => None,
            (true, p) => e.finger.then_some(p),
            (false, call::DRAG_LANDED) => None,
            (false, call::DRAG_CANCEL) => Some(call::DRAG_UP),
            (false, p) => Some(p),
        };
        said = if e.press { call::HEARS_PRESSES } else { 0 };
        let Some(phase) = phase else {
            unlock();
            return said;
        };
        // A puck that has not heard the last `DRAGS`: a move takes the place of the move before it (the puck hears where the finger is, the steps between lost), so the down and the up are never the ones dropped; else the oldest goes.
        if e.ndrags == call::DRAGS && phase == call::DRAG_MOVE && e.drags[e.ndrags - 1].2 == call::DRAG_MOVE {
            e.ndrags -= 1;
        } else if e.ndrags == call::DRAGS {
            e.drags.copy_within(1.., 0);
            e.ndrags -= 1;
        }
        e.drags[e.ndrags] = (x, y, phase);
        e.ndrags += 1;
        e.finger = phase < call::DRAG_UP;
        tell(e);
    }
    unlock();
    said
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
        // A caller that is no kist carries zeros: it has no circle and nothing is kept for it but its orbs, which are kept by its slot.
        if id == [0; 64] && !matches!(msg.get(STAMP), Some(&call::ORB | &call::ORB_DROP)) {
            ferros_sys::reply(&tok, &[call::NOT_ON_DECK]);
            continue;
        }
        // PROOF the read holds: `n` is at least `STAMP + 1` (above), and the square's part is `Held::BYTES` of the stamp.
        let Some((square, _)) = ferros_sys::squares::Held::read(&msg[64..STAMP]) else { continue };
        let (sid, resizes, held) = (square.id, square.resizes, square.bytes);
        let m = &msg[STAMP..n];
        match m[0] {
            call::WATCH if m.len() >= 5 => {
                let seen = u32::from_le_bytes(m[1..5].try_into().unwrap());
                let frames = m.get(5).is_some_and(|w| w & call::FRAMES != 0);
                let moving = m.get(5).is_some_and(|w| w & call::MOVING != 0);
                let press = m.get(5).is_some_and(|w| w & call::PRESS != 0);
                let es = lock();
                let Some(e) = entry(es, &id) else {
                    unlock();
                    ferros_sys::reply(&tok, &[call::NOT_ON_DECK]);
                    continue;
                };
                e.frames = frames;
                e.moving = moving;
                e.press = press;
                e.bytes = held;
                if let Some(old) = e.held.take() {
                    answer(e, &old);
                }
                if !e.heard || seen != e.view_n || e.ntaps > 0 || e.ndrags > 0 {
                    e.heard = true;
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
                    id: sid,
                    resizes,
                    off: u32::from_le_bytes(m[1..5].try_into().unwrap()),
                    d: u16::from_le_bytes([m[5], m[6]]),
                    c: i16::from_le_bytes([m[7], m[8]]),
                    s: i16::from_le_bytes([m[9], m[10]]),
                    fill,
                };
                // The square must lie inside what the kernel says the puck holds (the stamp), whole pixels: anything else is never read. A caller holding no square has none to show.
                let bytes = ferros_puck::square_bytes(sq.d as u64);
                if sid == ferros_sys::squares::NONE || sq.off % 8 != 0 || sq.d == 0 || sq.off as u64 + bytes > held {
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
            call::ORB if m.len() >= call::ORB_BYTES => {
                let token = u32::from_le_bytes(m[1..5].try_into().unwrap());
                let sq = Square { id: sid, resizes, off: u32::from_le_bytes(m[5..9].try_into().unwrap()), d: u16::from_le_bytes([m[9], m[10]]), c: 1 << 14, s: 0, fill: None };
                let mut out = [call::REFUSED, 0, 0, 0, 0];
                // As a SHOW's: the square must lie inside what the kernel says the caller's square holds, whole pixels; anything else is never read.
                let bytes = ferros_puck::square_bytes(sq.d as u64);
                if sid == ferros_sys::squares::NONE || sq.off % 8 != 0 || sq.d == 0 || sq.off as u64 + bytes > held {
                    ferros_sys::reply(&tok, &out);
                    continue;
                }
                let _es = lock();
                let os = orbs();
                // A new orb, or the caller's own by its token: a token made under another square's id (another holder's, or this one's in an earlier life) names nothing.
                let k = if token == 0 {
                    // WHY the max: the serial comes round to 0 after 2^32 orbs, and 0 is the call's word for a new one.
                    let t = unsafe { ORB_SERIAL }.wrapping_add(1).max(1);
                    unsafe { ORB_SERIAL = t };
                    os.push(Orb { token: t, id: sid, cur: None, pending: None, bytes: held });
                    Some(os.len() - 1)
                } else {
                    os.iter().position(|o| o.token == token && o.id == sid)
                };
                let Some(k) = k else {
                    unlock();
                    ferros_sys::reply(&tok, &out);
                    continue;
                };
                let o = &mut os[k];
                o.bytes = held;
                // One handed over and never taken (the render thread was away): answered now, the newer replaces it.
                if let Some((_, old)) = o.pending.take() {
                    out[0] = call::OK;
                    out[1..5].copy_from_slice(&o.token.to_le_bytes());
                    ferros_sys::reply(&old, &out);
                }
                o.pending = Some((sq, tok));
                unlock();
                ring_bell();
            }
            call::ORB_DROP if m.len() >= call::ORB_DROP_BYTES => {
                let token = u32::from_le_bytes(m[1..5].try_into().unwrap());
                let _es = lock();
                let os = orbs();
                let found = os.iter().position(|o| o.token == token && o.id == sid);
                if let Some(k) = found {
                    if let Some((_, old)) = os.swap_remove(k).pending {
                        ferros_sys::reply(&old, &[call::REFUSED, 0, 0, 0, 0]);
                    }
                }
                unlock();
                ferros_sys::reply(&tok, &[if found.is_some() { call::OK } else { call::REFUSED }]);
                if found.is_some() {
                    ORB_OWED.store(true, Ordering::Release);
                    ring_bell();
                }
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
        (*(&raw mut WANT)).clear();
    }
}

/// Puck j's circle is on the glass this scene as scene circle `i`, centred at (sx, sy) radius sr (Q8 pixels), its face turned (fc, fs) Q14; the panel `width` pixels across.
/// `focused`: the deck says this is the circle a tap centred (the camera op's byte 18). The deck is the one judge of it, as it is for the taps and the drags it sends the centred puck; large is not it (husky, 2026-12-28: a circle of 750 pixels on the deck at rest, 1344 across, is large and no tap has centred it).
pub fn seen(j: usize, i: usize, sx: i64, sy: i64, sr: i64, fc: i64, fs: i64, width: usize, focused: bool) {
    // WHY the bound: the side travels as 16 bits (ferros_puck `SIDE_MOST`); a circle shown larger is drawn from a square of that side, scaled, or from a smaller one when the pool gives its puck no more (its runtime's `fit`).
    let d = ((2 * sr) >> 8).min(ferros_puck::SIDE_MOST as i64) as u16;
    unsafe {
        SEEN[j] = View { shown: true, large: 2 * d as usize >= width, focused, d, c: fc as i16, s: fs as i16 };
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
    /// The circle itself: centre and radius, Q8 pixels, as the camera places it (to a 256th of a pixel; owner, 2026-12-13: "do implement the subpixel"). `x0`, `y0`, `d` are the whole pixels that hold it (gpu_layout.rs `item_box`).
    at: (i64, i64, i64),
    fc: i16,
    fs: i16,
    plane: u64,
}

/// Each bound puck's circle as the last whole scene left it to the GPU (`arrow`), None where it shows its icon (no GPU, its square not named yet, loading) or it is not on the glass. Set and read by the render thread alone.
static mut ARROWS: [Option<Arrow>; N] = [None; N];
/// By puck, the arrow and the square it was last left to the GPU with, and a count that goes up each time either changes (`serial`): while the count stands the table's entry for it is the same, and its box is not owed by the scene (main.rs, the scene's damage). A flip's new pixels in the same square are its own job's.
static mut SERIAL_OF: [Option<(Arrow, Square)>; N] = [None; N];
static mut SERIAL: [u64; N] = [0; N];

/// Puck j's count of changes (`SERIAL`).
pub fn serial(j: usize) -> u64 {
    unsafe { SERIAL[j] }
}
/// The squares the scene being drawn gives the GPU, by id (`gpu::pucks_want` at the scene's end).
static mut WANT: crate::Kept<u64> = crate::Kept::NEW;

/// Whether the kernel says which squares live (`BELL_PUCKS`): the GPU's view names a square by its generation, which only that bell gives.
pub fn bell() -> bool {
    LIVE_BELL.load(Ordering::Acquire)
}

/// The deck drawn again whole at the next pass (`due`): a square newly named in the GPU's view, or a circle that could not be composed; `why` its cause's number (`WHY`).
pub fn redraw(why: u32) {
    ASKED.fetch_or(1 << why, Ordering::AcqRel);
    DIRTY.store(true, Ordering::Release);
    ring_bell();
}

/// A stamp carried a slot's frames since the render thread last looked (`stamped`, `due`).
static STAMPED: AtomicBool = AtomicBool::new(false);

/// The GPU's tables were made again from a stamp a held square waited for (gpu.rs, its thread): the render thread is rung, and its pass takes the square (`due`), which its circle's own flip then shows.
/// The deck is drawn again whole only when a circle stands on its icon for want of the stamp (`arrow`'s causes 6 and 7), decided by `due` on the render thread, which alone reads what `arrow` said.
/// Until 2026-12-23 every such stamp drew the deck again whole. Measured on komodo that day (display 89b59073, a pack to fit): eleven whole redraws in ten seconds asked by a stamp, three of them inside one pack's travel taking 50 ms of its 279, and not one circle on its icon for want of a stamp in the whole console; a held square's circle keeps its last square on the glass meanwhile, so the redraw showed nothing its flip would not.
pub fn stamped() {
    STAMPED.store(true, Ordering::Release);
    ring_bell();
}

/// Puck j's newest square when the GPU may read it: it lives, it lies inside what its slot holds now, and (`named`) the GPU's view names its slot under its generation.
fn readable(j: usize, named: bool) -> Option<Square> {
    let id = unsafe { &*(&raw const BOUND) }[j];
    let es = lock();
    let got = es.iter().find(|e| e.id == id && id != [0; 64]).and_then(|e| e.cur.filter(|sq| live(sq) && sq.off as u64 + ferros_puck::square_bytes(sq.d as u64) <= e.bytes));
    unlock();
    got.filter(|sq| !named || (crate::gpu::puck_named(sq.id) && mapped(sq)))
}

/// Whether the GPU's tables map a square (docs/PUCK-LAYERS.md "A square's frames"): the service said they hold its id, made from a stamp no older than the count it was handed over under (gpu.rs `puck_stamped`). What it holds since is checked by its holder's last stamp (`readable`: inside the bytes held).
fn mapped(sq: &Square) -> bool {
    crate::gpu::puck_stamped(sq.id, sq.resizes)
}

/// What `arrow` last said of each puck's circle (its cause's number; G#FF nothing yet): a line a change.
static mut WHY_SAID: [u8; N] = [0xFF; N];

/// Puck j's circle in this whole scene (after `seen`): composed by the GPU (`gpu_on`: the GPU serves the deck's circles, `gpu::arrows`; and the circle is not `loading`) when its square is readable and named, else it shows its icon, drawn by the scene as a kist's (no square is drawn on the CPU since 2026-12-13, owner: "A circle the GPU cannot read yet shows its icon until it works."); a readable square not yet named is asked for (`WANT`), and the deck is drawn again once it is. `partial`: this frame redraws only strips of the canvas (a pan's), so a circle that changes hands is drawn again whole at the next pass (the strips would leave the other's pixels, or none, where it is not redrawn).
pub fn arrow(j: usize, gpu_on: bool, loading: bool, width: usize, height: usize, sx: i64, sy: i64, sr: i64, fc: i64, fs: i64, plane: u64, partial: bool) {
    let on = gpu_on && !loading;
    let sq = if on && bell() { readable(j, false) } else { None };
    if let Some(sq) = sq {
        unsafe { (*(&raw mut WANT)).push(sq.id) };
    }
    // The whole pixels that hold the circle on the glass (gpu_layout.rs `item_box`: the corner floored; owner, 2026-12-09: "you know I like to floor things").
    let (x0, y0, d) = crate::gpu_layout::item_box(sx, sy, sr);
    let named = sq.filter(|sq| crate::gpu::puck_named(sq.id));
    // A square handed over since the stamp the GPU's tables were made from: its icon this scene, op 5 sent again (`due` holds the next one until it is carried).
    if let Some(sq) = named.filter(|sq| !crate::gpu::puck_stamped(sq.id, sq.resizes)) {
        crate::gpu::puck_wait(sq.id, sq.resizes);
    }
    // A square on a fill goes to the GPU only while its kernel with fills is loaded (`gpu::fills`); else its circle shows its icon (gpu.rs keeps a line when that kernel does not load).
    // Nor a circle too large for the kernel's test (gpu_layout.rs `item_room`).
    let got = named.filter(|sq| mapped(sq) && (sq.fill.is_none() || crate::gpu::fills()) && crate::gpu_layout::item_fits(width as i64, height as i64, sx, sy, sr));
    let a = got.map(|_| Arrow { x0, y0, d, at: (sx, sy, sr), fc: fc as i16, fs: fs as i16, plane });
    if unsafe { SERIAL_OF[j] } != a.zip(got) {
        unsafe {
            SERIAL_OF[j] = a.zip(got);
            SERIAL[j] += 1;
        }
    }
    let was = unsafe { ARROWS[j] };
    unsafe { ARROWS[j] = a };
    // Measuring (owner, 2026-12-12: "Good, other than the blank glitching when the motion stops."): who has the circle and for which of the conditions above, said each time the answer changes, never once a frame. Kept in the flash log since 2026-12-13: the console is one queue that other readers drain, and the ferros session's captures lost lines (a circle handed to the GPU with no line for why it was not before). Said too when a circle stays on its icon for a new cause, so one that never reaches the GPU names what holds it.
    let why: (u8, &str) = if a.is_some() {
        (0, "its square is readable, named, stamped and mapped")
    } else if !gpu_on {
        (1, "the GPU does not compose the deck's circles now")
    } else if loading {
        (2, "the circle is loading (its pie shows)")
    } else if !bell() {
        (3, "the kernel has not said which squares live")
    } else if sq.is_none() {
        (4, "its puck has no readable square")
    } else if named.is_none() {
        (5, "its square is not named in the GPU's view")
    } else if named.is_some_and(|sq| !crate::gpu::puck_stamped(sq.id, sq.resizes)) {
        (6, "its square was handed over since the stamp the GPU's tables were made from")
    } else if named.is_some_and(|sq| !mapped(&sq)) {
        (7, "its square lies past the frames the GPU's tables map")
    } else {
        (8, "its square lies on a fill and the kernel with fills is not loaded")
    };
    if unsafe { WHY_SAID[j] } != why.0 {
        unsafe { WHY_SAID[j] = why.0 };
        let mut line = alloc::format!("display: puck A#{j}'s circle {} in a {} frame: {}", if a.is_some() { "goes to the GPU" } else { "shows its icon" }, if partial { "shifted" } else { "whole" }, why.1);
        if let Some(q) = sq {
            let _ = core::fmt::Write::write_fmt(&mut line, format_args!(" (square A#{}, resizes A#{}, side A#{}, shown at A#{d})", q.id, q.resizes, q.d));
        }
        // Measuring (owner, 2026-12-15, of the circles packed: "that last arrange was very laggy"; target/farm/arrange-lines-2026-12-15-b.txt: seven pucks' circles each said "its puck has no readable square" during the pack's travel, then went back to the GPU 20 to 100 ms later, the deck's last frame drawn again 18 to 26 ms in three passes): which of `readable`'s conditions failed, which that line did not say.
        if why.0 == 4 {
            let id = unsafe { &*(&raw const BOUND) }[j];
            let es = lock();
            let e = es.iter().find(|e| e.id == id && id != [0; 64]).map(|e| (e.cur, e.pending.map(|p| p.0), e.bytes));
            unlock();
            let _ = match e {
                None => core::fmt::Write::write_str(&mut line, " (its puck has no entry)"),
                Some((None, next, bytes)) => core::fmt::Write::write_fmt(&mut line, format_args!(" (no square taken; one handed over and waiting: {}; its square holds A#{bytes} bytes)", next.is_some())),
                Some((Some(q), next, bytes)) => core::fmt::Write::write_fmt(
                    &mut line,
                    format_args!(" (its square: A#{}, resizes A#{}, side A#{}, at A#{}, ends at A#{}; it holds A#{bytes} bytes; lives: {}; one handed over and waiting: {}, shown at A#{d})", q.id, q.resizes, q.d, q.off, q.off as u64 + ferros_puck::square_bytes(q.d as u64), live(&q), next.is_some()),
                ),
            };
        }
        line.push('\n');
        ferros_sys::console_flash(unsafe { super::PANIC_GRANTS }, line.as_bytes());
    }
    if partial && was.is_some() != a.is_some() {
        redraw(3);
    }
}

/// Puck j's circle's square on the glass when the GPU composes it: its corner and its side, pixels, as the arrow table holds them (a flip's job writes that circle alone, gpu_layout.rs `dslot::ONLY`).
pub fn arrow_square(j: usize) -> Option<(i32, i32, i32)> {
    // A pixel wider each way: the flip's job writes inside the circle inscribed in the square it is given (gpu_deck.rs `record`), and the circle itself lies anywhere within a pixel of that one's centre.
    unsafe { ARROWS[j] }.map(|a| (a.x0 as i32 - 1, a.y0 as i32 - 1, a.d as i32 + 2))
}

/// Where puck j's circle lies when the GPU composes it: centre and radius, Q8 pixels (the square's, so its glow meets its ring).
pub fn arrow_circle(j: usize) -> Option<(i64, i64, i64)> {
    unsafe { ARROWS[j] }.map(|a| a.at)
}

/// The pass's top: while any circle is left to the GPU and the GPU does not compose them now (`on` false: op 86 off, the service gone), the deck is drawn again with each on its icon; `why` says which, in the kept line.
pub fn check(on: bool, why: &str) {
    if !on && unsafe { (*(&raw const ARROWS)).iter().any(|a| a.is_some()) } {
        unsafe { ARROWS = [None; N] };
        redraw(4);
        // Kept in the flash log, once a fall: a production device keeps no console, and without it slow frames would have no cause to read.
        ferros_sys::console_flash(unsafe { super::PANIC_GRANTS }, alloc::format!("display: the pucks' circles fall to their icons: {why}\n").as_bytes());
    }
}

/// Whether the GPU composes puck j's circle (the canvas holds nothing of it).
pub fn is_arrow(j: usize) -> bool {
    unsafe { ARROWS[j] }.is_some()
}

/// The last circle said to be left out of a deck job (`left_out`): (puck, why, its square's id, resizes), so each is said once, not once a job.
static mut LEFT_OUT_SAID: (usize, u8, u64, u32) = (usize::MAX, 0, 0, 0);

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
            } else if !crate::gpu::puck_named(sq.id) {
                4
            } else if !crate::gpu::puck_stamped(sq.id, sq.resizes) {
                5
            } else {
                6
            },
            Some(sq),
        ),
    };
    let said = (j, why, sq.map_or(0, |q| q.id), sq.map_or(0, |q| q.resizes));
    if unsafe { LEFT_OUT_SAID } == said {
        return;
    }
    unsafe { LEFT_OUT_SAID = said };
    let words = ["its puck has no entry", "its puck has handed over no square", "its square's holder ended (its id lives no more)", "its square lies past what its holder holds", "its square is not named in the GPU's view", "its square was handed over since the stamp the GPU's tables were made from", "its square lies past the frames the GPU's tables map"];
    let mut line = alloc::format!("display: puck A#{j}'s circle left out of a deck job: {}", words[why as usize]);
    if let Some(q) = sq {
        let _ = core::fmt::Write::write_fmt(&mut line, format_args!(" (square A#{}, resizes A#{}, side A#{}, at G#{:X} ending G#{:X} past its porch)", q.id, q.resizes, q.d, q.off, q.off as u64 + ferros_puck::square_bytes(q.d as u64)));
    }
    line.push('\n');
    ferros_sys::console(unsafe { super::PANIC_GRANTS }, line.as_bytes());
}

/// Where the GPU reads the square of each entry of the last table made (`table`): the start of its place in the squares' window (`gpu::puck_place`), which the entry's `SQUARE` word counts pixels from, the porch among them. 0 for an entry of the display's own.
static mut BASES: [u64; crate::gpu_layout::ITEMS_MAX as usize] = [0; crate::gpu_layout::ITEMS_MAX as usize];

/// Entry `n` of the last table's square's base (`BASES`); the deck job's thread reads it straight after `table`, which it called.
pub fn base_of(n: usize) -> u64 {
    unsafe { BASES[n] }
}

/// The arrow table for a deck job (gpu_layout.rs `ITEMS_AT`, docs/PUCK-LAYERS.md "The flip: the arrow"): each circle the GPU composes from its puck's newest square, smallest first, its entry's words (gpu_layout.rs `item`). How many. A circle whose square the GPU may not read now (its puck ended, shrank, or handed over a square in a slot not named) is left out and the deck drawn again, so the next scene draws it on the CPU.
/// `lift`: the scene circle composed in front of the text layer (main.rs `SCENE_LIFT`); the second number back is its entry in the table, None with no such circle or when the GPU composes none for it now.
/// The third number back: how many of the table's first entries are the open page's orbs (`ORB_AT`), which the kernel composes in front of the page's ring (gpu_layout.rs `dslot::FRONTN`). None in a flight (`front`): the flight's page is a picture of the page taken before it, and the ring is not read.
pub fn table(out: &mut [u32], own: &[(u32, [u32; crate::gpu_layout::ITEM_WORDS as usize])], front: Option<[u32; crate::gpu_layout::ITEM_WORDS as usize]>, whole: u32, width: usize, height: usize, lift: Option<u8>) -> (usize, Option<u16>, usize) {
    // The lifted circle as this table names its circles: a puck's j, or `N` plus its place among the display's own.
    let lift = lift.and_then(|i| match unsafe { BY_SCENE[i as usize] } {
        0xFF => crate::sized::entry_of(i as usize).map(|o| N + o),
        j => Some(j as usize),
    });
    let mut lifted = None;
    use crate::gpu_layout::{item as e, FILLS_WORD, FILL_WORDS, ITEMS_MAX, ITEM_WORDS};
    // Where the GPU reads each entry's square (`base_of`): its place in the squares' window as the service's tables hold it now, 0 for an entry that is no puck's or orb's.
    let bases = unsafe { &mut *(&raw mut BASES) };
    *bases = [0; ITEMS_MAX as usize];
    // Every circle the GPU composes, the pucks' (j under `N`) and the display's own (`own`, sized.rs: `N` + its place in the list), by its side.
    let mut order = [(0u32, 0usize); ITEMS_MAX as usize];
    let mut n = 0;
    for j in 0..N {
        if let Some(a) = unsafe { ARROWS[j] } {
            order[n] = (a.d, j);
            n += 1;
        }
    }
    // The table holds a scene's every circle (`ITEMS_MAX`), and `own` is the scene's circles that are not pucks' arrows, so the two together fit.
    for (o, (d, _)) in own.iter().enumerate() {
        order[n] = (*d, N + o);
        n += 1;
    }
    // The smaller in front (owner, 2026-12-09: "Interesting, smaller one in front, cool."); a sort of at most `ITEMS_MAX`.
    order[..n].sort_unstable();
    let mut k = 0;
    let mut orbs_n = 0;
    // The open page's orbs first: each from its newest square where the GPU may read it (its holder lives, the square lies in what its slot holds, the view names the slot and the tables map it); one it may not read yet is left out, and the page is drawn again when it can (`due`, the naming's own redraw).
    if front.is_none() {
        let (mut placed, mut why) = (0usize, 0u8);
        for &(token, cx, cy, r) in unsafe { (*(&raw const ORB_AT)).iter() } {
            placed += 1;
            let _es = lock();
            let held = orbs().iter().find(|o| o.token == token).map(|o| (o.cur, o.bytes));
            unlock();
            // The cause an orb is left out for, the first one's kept for the line: 1 no orb of that token, 2 no square taken yet, 3 its holder's slot not live, 4 the square past what its slot holds, 5 the view does not name its slot, 6 the tables do not map it, 7 no room in the table or for the kernel's test.
            let cause = match held {
                None => 1,
                Some((None, _)) => 2,
                Some((Some(sq), _)) if !live(&sq) => 3,
                Some((Some(sq), bytes)) if sq.off as u64 + ferros_puck::square_bytes(sq.d as u64) > bytes => 4,
                Some((Some(sq), _)) if !crate::gpu::puck_named(sq.id) => 5,
                Some((Some(sq), _)) if !mapped(&sq) => 6,
                _ => 0,
            };
            let Some(sq) = held.and_then(|h| h.0).filter(|_| cause == 0) else {
                if why == 0 {
                    why = cause;
                }
                continue;
            };
            // WHY the tests: the table's room is `ITEMS_MAX` entries, and a page's op may name any count of orbs; a radius under a pixel or a circle the kernel's 32-bit test has no room for has no entry (`item_place` panics on one). PROOF: a 257th entry would be written over the first fill's words.
            if k >= ITEMS_MAX as usize || r < 256 || crate::gpu_layout::item_room(width as i64, height as i64, cx, cy, r).is_none() {
                if why == 0 {
                    why = 7;
                }
                continue;
            }
            let w = &mut out[k * ITEM_WORDS as usize..(k + 1) * ITEM_WORDS as usize];
            w.fill(0);
            w[e::SQUARE as usize] = ((64 + sq.off as usize) / 8) as u32;
            bases[k] = crate::gpu::puck_place(sq.id).unwrap_or(0);
            w[e::SIDE as usize] = sq.d as u32;
            // The square's own circle (at its centre, its radius half its side) to the circle on the page, with no turn: at the square's own size a texel a pixel.
            let half = (sq.d as i64) << 7;
            crate::gpu_layout::item_place(w, width as i64, height as i64, cx, cy, r, half, half, half, 1., 0.);
            crate::gpu_layout::item_whole(w, 1 << 15);
            k += 1;
        }
        orbs_n = k;
        // Waiting on the view or the tables (causes 5 and 6) is drawn again when they come (`due`); the other causes wait on the holder or the page.
        ORB_LEFT.store(matches!(why, 5 | 6), Ordering::Release);
        if unsafe { ORB_SAID } != (placed, k, why) {
            unsafe { ORB_SAID = (placed, k, why) };
            let (named, held) = crate::gpu::pucks_named();
            ferros_sys::console(unsafe { super::PANIC_GRANTS }, alloc::format!("display: the page placed A#{placed} orbs, A#{k} composed{}; the view names A#{named} squares, the GPU's tables hold A#{held}\n", ["", "; the first left out: no orb of its token", "; the first left out: no square taken yet", "; the first left out: its square's holder lives no more", "; the first left out: its square lies past what its holder holds", "; the first left out: the view does not name its square", "; the first left out: the GPU's tables do not map its square", "; the first left out: no room for its circle"][why as usize]).as_bytes());
        }
        // WHY the min: the orbs took `k` of the table's `ITEMS_MAX` entries, and a scene may hold that many circles by itself; the largest of such a scene (the farthest behind) are left out while the page's orbs show, as one is for a flight's page below.
        n = n.min(ITEMS_MAX as usize - k);
    }
    // A flight's page (sized.rs `front`): in front of every circle whatever its side, as the page at rest is in front of the deck. WHY the min: with it the table holds one entry more than a scene's circles, and the table's room is `ITEMS_MAX` entries; PROOF: a scene of all 256 circles would write a 257th entry over the first fill's words. The last of such a scene (the largest, the farthest behind) is left out for the flight's frames.
    if let Some(f) = front {
        out[..ITEM_WORDS as usize].copy_from_slice(&f);
        k = 1;
        n = n.min(ITEMS_MAX as usize - 1);
    }
    for &(_, j) in &order[..n] {
        // One of the display's own: its entry as sized.rs made it.
        if j >= N {
            let w = &mut out[k * ITEM_WORDS as usize..(k + 1) * ITEM_WORDS as usize];
            w.copy_from_slice(&own[j - N].1);
            crate::gpu_layout::item_whole(w, whole);
            if lift == Some(j) {
                lifted = Some(k as u16);
            }
            k += 1;
            continue;
        }
        let a = unsafe { ARROWS[j] }.unwrap();
        let Some(sq) = readable(j, true) else {
            left_out(j);
            redraw(5);
            continue;
        };
        let w = &mut out[k * ITEM_WORDS as usize..(k + 1) * ITEM_WORDS as usize];
        w.fill(0);
        w[e::SQUARE as usize] = ((64 + sq.off as usize) / 8) as u32;
        bases[k] = crate::gpu::puck_place(sq.id).unwrap_or(0);
        w[e::SIDE as usize] = sq.d as u32;
        // Always sampled (owner, 2026-12-13: "Force all thru the sampler always"), from the square (its circle at its centre, its radius half its side) to where the circle lies on the glass, thru the turn between the two (gpu_layout.rs `item_place`). The same turn is exactly none.
        {
            let (fc, fs) = (a.fc as f32 / 16384., a.fs as f32 / 16384.);
            let (sc, ss) = (sq.c as f32 / 16384., sq.s as f32 / 16384.);
            let (kc, ks) = if sq.c == a.fc && sq.s == a.fs { (1., 0.) } else { (sc * fc + ss * fs, ss * fc - sc * fs) };
            let half = (sq.d as i64) << 7;
            crate::gpu_layout::item_place(w, width as i64, height as i64, a.at.0, a.at.1, a.at.2, half, half, half, kc, ks);
        }
        crate::gpu_layout::item_whole(w, whole);
        w[e::PLANE_LO as usize] = a.plane as u32;
        w[e::PLANE_HI as usize] = (a.plane >> 32) as u32;
        // A square on a fill: the fill's words in its entry after the table, its lines' width in glass pixels whatever size the circle is shown at (`arrow` left such a circle to the GPU only while its kernel with fills is loaded).
        if let Some(f) = sq.fill {
            w[e::RESAMPLE as usize] |= e::FILLED;
            let at = (FILLS_WORD + k as u32 * FILL_WORDS) as usize;
            out[at..at + FILL_WORDS as usize].copy_from_slice(&crate::gpu_fill::words(&ferros_puck::fill::WeekSpiral::from_bytes(&f), sq.d as u32, a.at.2 as f32 / ((sq.d as i64) << 7) as f32));
        }
        if lift == Some(j) {
            lifted = Some(k as u16);
        }
        k += 1;
    }
    (k, lifted, orbs_n)
}

/// The person's base as the last scene saw it (ferros_sys `device_base`).
static BASE_SEEN: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);

/// The scene is drawn (`deck`: the deck's own canvas, not a flight's image): each bound puck's view compared with what it heard last, and told on a change: shown or hidden, large or not, or, in a scene at rest, a pixel of diameter or a turn of half a pixel at its rim.
/// `moving`: the camera op said more frames follow. A size or a turn alone is not told then (owner, 2026-12-23: "there should be zero resizing and always sampling 100% of the time, even when not moving and then once it settles OR we have headroom (later) we resize so the sampler ideally lands 1:1"): the circle is its last square thru the sampler until the scene that rests, which tells the size once. Until that day a puck heard every pixel of diameter as it passed; measured on komodo (display 2c22fc12 and before), a pack's travel of about 200 ms had 37 to 46 new squares answered inside it, each taken and written between the camera's frames, 12 ms of one pass. The turn waits with the size (owner, the same day: "Does the sampler not support a matrix transform ... to keep rotation out of the mix until it settles? That way it never draws until the deck stops"): it does, the table's entry carries the turn between the square's own and the circle's (`table`, gpu_layout.rs `item_place`), so a square drawn at one turn shows at any other. A view told while moving for another cause carries the size and the turn as they are then.
pub fn scene_end(deck: bool, moving: bool) {
    let seen = unsafe { SEEN };
    // A circle not on the glass this scene is composed by nobody; the squares this scene gives the GPU are what its view should name. Not for a flight's image (`deck` false), which the CPU draws whole into a surface of its own.
    if deck {
        for j in 0..N {
            if !seen[j].shown && unsafe { ARROWS[j] }.is_some() {
                unsafe { ARROWS[j] = None };
                // Measuring, with `arrow`'s line (2026-12-13): until now a circle that left the glass was dropped with no line, so a capture could not tell a circle coming back onto the glass from one handed over again for another cause.
                ferros_sys::console(unsafe { super::PANIC_GRANTS }, alloc::format!("display: puck A#{j}'s circle is off the glass this scene: the GPU composes it no more until it is back\n").as_bytes());
            }
        }
        // Every bound puck's readable square stays named in the GPU's view, on the glass this scene or not (owner, 2026-12-13, of the deck coming back: "dumps buffers and goes to the icons ... Can we make sure that goes to the current puck buffer?"). Until now only the squares a scene composed were named, so a circle off the glass, or every circle while a page was open, was named no more, and on its way back it showed its icon for the frame or two the naming takes (the Pro's console the same day: "its square's slot is not named in the GPU's view under this generation", then "goes to the GPU" 10 to 17 ms later).
        if bell() {
            for j in 0..N {
                if let Some(sq) = readable(j, false) {
                    unsafe { (*(&raw mut WANT)).push(sq.id) };
                }
            }
        }
        let (said, want, orbs) = unsafe { (&mut *(&raw mut PUCK_WANT_SAID), &*(&raw const WANT), &*(&raw const ORB_WANT)) };
        said.set(want);
        let mut all = want.to_vec();
        all.extend_from_slice(orbs);
        crate::gpu::pucks_want(&all);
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
        if a.shown != n.shown || a.large != n.large || a.focused != n.focused || ((a.d != n.d || turned) && !moving) || (rebased && n.shown) {
            e.view = n;
            tell(e);
            count(2);
        }
    }
    unlock();
}

/// The square each bound puck had on the glass at the last flip (its `seq`): what `quick` compares a new one with.
static mut FLIPPED: [u32; N] = [0; N];

/// Whether a flip is owed now rather than at the next 10 Hz one (owner, 2026-12-09: "when the finger is down, it should run at 120, not 10"): a puck on the glass has a square newer than the one the last flip showed, and a finger is on it, or it is the focused circle (the one a tap centred, `View::focused`) and says its picture is in motion (`call::MOVING`).
/// No other puck moves the flip (owner, 2026-12-28: "The display framerate should not be controlled by an unfocused puck"): its new squares wait for the 10 Hz one, whether the GPU composes its circle or not.
/// Until then every circle the GPU composed flipped at once at each new square, so a puck asking for shown frames (`call::FRAMES`) answered each flip with a square that owed the next flip, at the panel's rate, from anywhere on the deck.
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
            any |= (e.finger || (e.moving && seen[j].focused)) && e.cur.is_some() && e.seq != flipped[j];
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
    // The squares that live, read again when the kernel's count moved: everything below and the scene after it test a square's life against this list.
    live_read();
    let mut any = DIRTY.swap(false, Ordering::AcqRel);
    let bound = unsafe { &*(&raw const BOUND) };
    let es = lock();
    for e in es.iter_mut() {
        // A square the GPU composes, handed over since the stamp its tables were made from (its slot grew or shrank, docs/PUCK-LAYERS.md "A square's frames"): not taken until op 5 carries the change (gpu.rs `puck_wait`), so no job reads a frame its tables do not map (ordinal 15, 2026-12-09: a TRANSLATION_FAULT on a square past its slot's first frame, after the deck packed and the circles grew). Its puck waits in its call meanwhile, so the square the display has stays whole and is shown, resampled.
        if let Some((sq, _)) = e.pending {
            let arrow = bound.iter().position(|b| *b == e.id && e.id != [0; 64]).is_some_and(is_arrow);
            if arrow && !crate::gpu::puck_stamped(sq.id, sq.resizes) {
                crate::gpu::puck_wait(sq.id, sq.resizes);
                continue;
            }
        }
        if let Some((sq, tok)) = e.pending.take() {
            // A circle the GPU does not compose shows its icon, and only a whole scene hands it over (`arrow`: asked for, named, stamped). So a square that is its puck's first, or lies in another slot, generation or count of frames than the last, has the deck drawn again; one more of the same kind does not, so a circle the GPU cannot take (a fill with no kernel for it, the GPU's circles off) costs no redraw a square.
            let fresh = e.cur.is_none_or(|c| (c.id, c.resizes) != (sq.id, sq.resizes));
            let composed = bound.iter().position(|b| *b == e.id && e.id != [0; 64]).is_some_and(is_arrow);
            if fresh && !composed {
                any = true;
                ASKED.fetch_or(1 << 10, Ordering::AcqRel);
            }
            // The puck's answer to a size its circle was shown at: from the scene that first stretched its square to this one taken (a hold for its stamp included, above).
            if e.stretched_at != 0 {
                let us = crate::us_since(e.stretched_at);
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
            if whole {
                any = true;
                ASKED.fetch_or(1 << 13, Ordering::AcqRel);
            }
        }
        if e.cur.is_some_and(|sq| !live(&sq)) {
            e.cur = None;
            e.seq = e.seq.wrapping_add(1);
            any = true;
            ASKED.fetch_or(1 << 11, Ordering::AcqRel);
        }
    }
    // The orbs' squares, taken as the pucks' are: one handed over since the stamp the GPU's tables were made from waits for a stamp that carries it, its holder waiting in its call; a taken one has the page drawn again, since its place is in no flip's list. An orb whose holder ended is dropped.
    let os = orbs();
    let mut want = alloc::vec::Vec::new();
    os.retain_mut(|o| {
        if let Some((sq, _)) = o.pending {
            if !crate::gpu::puck_stamped(sq.id, sq.resizes) {
                crate::gpu::puck_wait(sq.id, sq.resizes);
            } else if let Some((sq, tok)) = o.pending.take() {
                o.cur = Some(sq);
                let mut out = [call::OK, 0, 0, 0, 0];
                out[1..5].copy_from_slice(&o.token.to_le_bytes());
                ferros_sys::reply(&tok, &out);
                ORB_OWED.store(true, Ordering::Release);
                ferros_sys::console(unsafe { super::PANIC_GRANTS }, alloc::format!("display: orb A#{}'s square taken: square A#{}, A#{} pixels a side at G#{:X}, resizes A#{}, holding G#{:X} bytes\n", o.token, sq.id, sq.d, sq.off, sq.resizes, o.bytes).as_bytes());
            }
        }
        let gone = o.cur.or(o.pending.map(|p| p.0)).is_some_and(|sq| !live(&sq));
        if gone {
            ferros_sys::console(unsafe { super::PANIC_GRANTS }, alloc::format!("display: orb A#{} dropped: its square A#{} lives no more (the squares' count A#{})\n", o.token, o.id, LIVE.load(Ordering::Acquire)).as_bytes());
            if let Some((_, tok)) = o.pending.take() {
                ferros_sys::reply(&tok, &[call::REFUSED, 0, 0, 0, 0]);
            }
            ORB_OWED.store(true, Ordering::Release);
        } else {
            want.push(o.id);
        }
        !gone
    });
    let ready = os.iter().filter(|o| o.cur.is_some_and(|sq| live(&sq) && crate::gpu::puck_named(sq.id) && mapped(&sq))).count();
    unlock();
    orbs_want(want);
    // An orb the last table left out (not named or not mapped yet) and readable now: its place composed again (`orbs_owed`), since the page is at rest and nothing else draws it.
    // Owed when the count of orbs the GPU may read changed, not every pass: an orb that never becomes readable must not have its place composed again forever.
    if unsafe { ORB_READY } != ready {
        unsafe { ORB_READY = ready };
        if ORB_LEFT.load(Ordering::Acquire) {
            ORB_OWED.store(true, Ordering::Release);
        }
    }
    // A circle the last scene left on its icon for want of a readable square (`arrow`'s cause 4), whose puck has one now: the deck drawn again, so that scene asks the GPU for it. Measured on the Pro (2026-12-13, target/farm/kept-pucks-2.txt, the display at af491db9): after a display restart basecalc's circle said "its puck has no readable square" in the first whole frame and nothing more for thirty seconds while its square lay ready, until a move drew a scene; the Clock's went over 120 ms later, a square of its own coming each second. A square can become readable with no square taken after it (taken before the first frame, or said live by the kernel after it), and until 2026-12-13 the CPU's box at each flip showed it meanwhile.
    // A stamp came (`stamped`): a circle on its icon for want of it is the scene's to hand over, so the deck is drawn again; with none, the squares taken above are their circles' flips'.
    if STAMPED.swap(false, Ordering::AcqRel) {
        let seen = unsafe { SEEN };
        if (0..N).any(|j| seen[j].shown && matches!(unsafe { WHY_SAID[j] }, 6 | 7)) {
            any = true;
            ASKED.fetch_or(1 << 2, Ordering::AcqRel);
        }
    }
    // Asked each pass while it holds, not once: a pass with no frame to draw again (none sent yet, an app in front) loses the ask, and the scene that follows moves the cause on, which ends it.
    if bell() {
        let seen = unsafe { SEEN };
        for j in 0..N {
            if unsafe { WHY_SAID[j] } == 4 && seen[j].shown && readable(j, false).is_some() {
                any = true;
                ASKED.fetch_or(1 << 12, Ordering::AcqRel);
            }
        }
    }
    any
}

/// Puck j's own icon as a scene icon (the bind's), 0 for none. The render thread's read; the bind writes it under the table's lock on the receive thread, one byte.
pub fn icon(j: usize) -> u8 {
    unsafe { (*(&raw const BOUND_ICON))[j] }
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
