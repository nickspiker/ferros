//! A window's events (WINDOWS.md "The helm"; owner, 2026-11-11: "Home backgrounds the kist so depending on how it was designed, like Photon, it doesn't die but it stops rendering everything and stops playing anything except for notifications", "back should signal escape to the app and go up one page").
//!
//! - **What.** Per surface, the window on it: whether it is behind, and a ring of its last `EVENTS` events (ferros_sys::window `EV_BEHIND`, `EV_FRONT`, `EV_KEY` with a USB HID usage, `EV_TEXT` and `EV_INSET` with a payload), counted.
//! - **How an app hears them.** Op 62 `[base u64][seen u32]`, the app's own surface and the count it last saw, held by the receive thread until the count moves past it (a doorbell, never a poll: owner, 2026-11-10, "No polling!"), then `[0][count u32][state u8: bit 0 behind][k u8][k events u16][payloads]`, the events after `seen`, oldest first, then the payload of each of them whose kind carries one (`PAYLOAD_KINDS` and up: typed text, the keyboard's place), in the events' order, each as long as its event's low byte says. A watch is answered at once when the count already moved; a second watch from the same surface answers the first as things stand and is held in its place.
//! - **Who posts.** The render thread, as it puts a window behind (op 60), brings one to the front (op 59), hands the front one a key (op 61) or what the keyboard typed (op 70), or the keyboard moves (WINDOWS.md "The keyboard"), and at the power key's screen off and on for the app window in front (WINDOWS.md "The screen off"); it answers a held watch there and then.
//! - **The deck's.** One more queue of the same form, with no surface and no generation, for the deck (the map) while a field of its own has the system keyboard (WINDOWS.md "The deck's text fields"): what the keyboard typed (op 70 while the deck is the wanter) and the keyboard's place, read by the system alone with op 100 `[seen u32]`, held and answered as op 62 is. Its payload bytes are zeroed when the deck lets the keyboard go or loses it (`deck_forget`).
//! - **A new owner.** Each surface's events belong to the generation its process was given it under (the kernel's preference byte 8 + k): a watch or an event under another starts that surface's from nothing, and a watch held for the last owner is dropped unanswered (its process has ended).
//!
//! Both threads touch the same table, under one spin lock held for a few loads and stores and, at most, one reply.

use super::*;
use core::sync::atomic::AtomicBool;
use ferros_sys::window::{EVENTS, EVENTS_REPLY, PAYLOAD_KINDS, PIECE};

/// The payloads' ring: every event the ring of events still holds has its payload here whole, since each is at most `PIECE` bytes (`post_with` asserts it) and the ring holds `EVENTS` of them.
const BYTES: usize = EVENTS * PIECE;

struct Queue {
    /// The generation these events belong to (0: none yet).
    generation: u8,
    /// Events posted, and whether the window is behind now.
    n: u32,
    behind: bool,
    /// The last `EVENTS`, event i at `i % EVENTS`.
    ring: [u16; EVENTS],
    /// Payload bytes posted (byte j at `j % BYTES`), and where event i's payload starts in that count, at `i % EVENTS`.
    nb: u32,
    bytes: [u8; BYTES],
    at: [u32; EVENTS],
    /// A watch held: its reply token and the count its caller had seen.
    held: Option<([u8; 32], u32)>,
    /// The held watch is an app of an earlier display waiting for the deck to say how the windows stood (op 80, `restore`).
    restore: bool,
}

/// The surfaces whose app re-attached from an earlier display (`watch`), bit k surface k: the render thread puts their windows behind (`reattached`).
static REATTACHED: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// The surfaces whose app re-attached since the last call, cleared as read (the render thread's, once a pass).
pub fn reattached() -> u32 {
    REATTACHED.swap(0, Ordering::AcqRel)
}

/// The screen dark (the power key's preference 2 as the render thread last took it, set by it at its start and at each change): a re-attaching app that was in front hears it is behind (`reattach`).
pub static DARK: AtomicBool = AtomicBool::new(false);

/// A re-attaching app that was in front while the screen was dark, as `1 << 16 | surface << 8 | generation` (0: none), for the render thread to tell it it is in front once the panel is back.
static DARK_FRONT: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// That app's surface and generation, cleared as read (the render thread's, once a pass).
pub fn dark_front_take() -> Option<(usize, u8)> {
    let v = DARK_FRONT.swap(0, Ordering::AcqRel);
    (v != 0).then_some(((v >> 8 & 0xFF) as usize, v as u8))
}

const EMPTY: Queue = Queue { generation: 0, n: 0, behind: false, ring: [0; EVENTS], nb: 0, bytes: [0; BYTES], at: [0; EVENTS], held: None, restore: false };
static mut QUEUES: [Queue; SURFACES] = [EMPTY; SURFACES];
static LOCK: AtomicBool = AtomicBool::new(false);

fn lock() -> &'static mut [Queue; SURFACES] {
    while LOCK.compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
        core::hint::spin_loop();
    }
    unsafe { &mut *(&raw mut QUEUES) }
}

fn unlock() {
    LOCK.store(false, Ordering::Release);
}

/// Surface k's queue for `generation`: started from nothing when it held another's (a held watch of the last owner's dropped: its caller has ended).
fn own(q: &mut Queue, generation: u8) {
    if q.generation != generation {
        *q = EMPTY;
        q.generation = generation;
    }
}

/// Answer `tok` with what a caller who saw `seen` has not: the count, the state, the events after `seen`, their payloads.
fn answer(q: &Queue, seen: u32, tok: &[u8; 32]) {
    let mut out = [0u8; EVENTS_REPLY];
    out[1..5].copy_from_slice(&q.n.to_le_bytes());
    out[5] = q.behind as u8;
    // WHY the bounds: the ring holds the last EVENTS, and a count from before this owner's start (a display started again, `seen` past `n`) wraps to a huge difference; either way only what the ring holds and was posted goes, and the state byte says where the window stands.
    let k = q.n.wrapping_sub(seen).min(EVENTS as u32).min(q.n);
    out[6] = k as u8;
    let mut p = 7 + 2 * k as usize;
    for i in 0..k {
        let at = ((q.n - k + i) as usize) % EVENTS;
        let e = q.ring[at];
        out[7 + 2 * i as usize..9 + 2 * i as usize].copy_from_slice(&e.to_le_bytes());
        // PROOF the bytes are still there: these k events are among the last EVENTS posted, whose payloads together are at most EVENTS × PIECE = BYTES, the ring's own length.
        if (e >> 8) as u8 >= PAYLOAD_KINDS {
            let from = q.at[at];
            for j in 0..(e & 0xFF) as u32 {
                out[p] = q.bytes[(from.wrapping_add(j) as usize) % BYTES];
                p += 1;
            }
        }
    }
    ferros_sys::reply(tok, &out[..p]);
}

/// An event for the window on surface k under `generation` (the render thread, ops 59-61): kept, the state followed, a held watch answered.
pub fn post(k: usize, generation: u8, ev: u16) {
    post_with(k, generation, ev, &[]);
}

/// As `post`, a kind that carries a payload (`PAYLOAD_KINDS` and up: typed text, the keyboard's place) with it, its length in the event's low byte. A payload past `PIECE` bytes is the caller's bug.
pub fn post_with(k: usize, generation: u8, ev: u16, payload: &[u8]) {
    assert!(payload.len() <= PIECE);
    let ev = if (ev >> 8) as u8 >= PAYLOAD_KINDS { ev & 0xFF00 | payload.len() as u16 } else { ev };
    let qs = lock();
    let q = &mut qs[k];
    own(q, generation);
    match (ev >> 8) as u8 {
        ferros_sys::window::EV_BEHIND => q.behind = true,
        ferros_sys::window::EV_FRONT => q.behind = false,
        _ => {}
    }
    push(q, ev, payload);
    unlock();
}

/// An event and its payload onto a queue, a held watch answered. Under the lock.
fn push(q: &mut Queue, ev: u16, payload: &[u8]) {
    let i = q.n as usize % EVENTS;
    q.ring[i] = ev;
    q.at[i] = q.nb;
    for &b in payload {
        q.bytes[q.nb as usize % BYTES] = b;
        q.nb = q.nb.wrapping_add(1);
    }
    q.n = q.n.wrapping_add(1);
    if let Some((tok, seen)) = q.held.take() {
        answer(q, seen, &tok);
    }
}

/// The deck's events (WINDOWS.md "The deck's text fields"): what the system keyboard typed while the deck is the one that wants it (`EV_TEXT`, `EV_KEY`) and the keyboard's place (`EV_INSET`), one more queue beside the surfaces', under the same lock.
/// The deck is the map, which has no surface and no generation: the queue is never started over, and its count goes on for the display's life.
static mut DECK: Queue = EMPTY;

/// An event for the deck (the render thread: op 70 while the deck is the wanter, `keys_follow` for the keyboard's place), with its payload when its kind carries one. A payload past `PIECE` bytes is the caller's bug.
pub fn deck_post(ev: u16, payload: &[u8]) {
    assert!(payload.len() <= PIECE);
    let ev = if (ev >> 8) as u8 >= PAYLOAD_KINDS { ev & 0xFF00 | payload.len() as u16 } else { ev };
    let _ = lock();
    push(unsafe { &mut *(&raw mut DECK) }, ev, payload);
    unlock();
}

/// Op 100 from the system (the receive thread): the deck's events after `seen`, answered at once when there is one it has not seen, else held. A second watch answers the first as things stand and is held in its place.
/// A count this display never gave (the map watched an earlier display) is not this queue's: answered at once with the count as it is and no events of it, and the caller goes on from there.
pub fn deck_watch(seen: u32, tok: &[u8; 32]) {
    let _ = lock();
    let q = unsafe { &mut *(&raw mut DECK) };
    if let Some((old, s)) = q.held.take() {
        answer(q, s, &old);
    }
    if seen != q.n {
        answer(q, seen, tok);
    } else {
        q.held = Some((*tok, seen));
    }
    unlock();
}

/// The deck let the keyboard go, or lost it (the render thread): every payload byte the queue holds is zeroed, so nothing typed for the deck (a passphrase) stays in the display's memory past the field that took it.
/// The events and their count stay: a watch that had not read them yet reads their lengths with zeroed bytes.
pub fn deck_forget() {
    let _ = lock();
    let q = unsafe { &mut *(&raw mut DECK) };
    for b in q.bytes.iter_mut() {
        // SAFETY: a byte of the queue, written under its lock; volatile so the store is not dropped as dead.
        unsafe { core::ptr::write_volatile(b, 0) };
    }
    unlock();
}

/// Op 62 from surface k's process, its surface live under `generation` (the receive thread): answered at once when there is something it has not seen, else held.
pub fn watch(k: usize, generation: u8, seen: u32, tok: &[u8; 32]) {
    let qs = lock();
    let q = &mut qs[k];
    own(q, generation);
    // A count this display never gave, on a surface it has told nothing (2026-11-20, docs/WINDOWS.md "A display started again"): the caller watched an earlier display, which ended. Until the deck has said how the windows stood (op 80, `restore`), the watch is held: what it hears is decided then (`reattach`), so the app in front never hears a false "behind" (Lumis ends on it). No timer: an app whose deck never says keeps the state it had.
    if q.n == 0 && seen != 0 && !q.restore {
        if let Some((old, s)) = q.held.take() {
            answer(q, s, &old);
        }
        let said = match unsafe { FRONT } {
            None => {
                q.held = Some((*tok, seen));
                q.restore = true;
                None
            }
            Some(front) => Some(reattach(q, k, seen, tok, front)),
        };
        unlock();
        // A restart's work, so in the flash log; said outside the lock.
        let what = match said {
            None => "held until the deck says how the windows stood",
            Some(true) if DARK.load(Ordering::Acquire) => "told it is behind while the screen is dark (it was in front: told it is in front once the panel is back)",
            Some(true) => "told the display's bake again (it was in front)",
            Some(false) => "told it is behind",
        };
        ferros_sys::console_flash(unsafe { PANIC_GRANTS }, alloc::format!("display: surface A#{k}'s app re-attached from an earlier display (it had seen A#{seen} events): {what}").as_bytes());
        return;
    }
    if let Some((old, s)) = q.held.take() {
        answer(q, s, &old);
    }
    q.restore = false;
    if seen != q.n {
        answer(q, seen, tok);
    } else {
        q.held = Some((*tok, seen));
    }
    unlock();
}

/// How the deck said the windows stood (op 80): None until it has; then Some of the window in front (its surface and generation), or Some(None) for none.
static mut FRONT: Option<Option<(usize, u8)>> = None;

/// What a re-attaching app hears once the deck has said (`watch`, `restore`), answering `tok` (it saw `seen` events). The count goes one past what it saw, so it is answered with that one event whatever it saw (set to 1 instead, an app that had seen one event, the safe area at its first show, was held and never heard it: Kuaha on the Pro).
/// The window that was in front hears the display's bake changed (`EV_BAKE`): it asks this display's bake and makes its frame again whole, and its show makes its window here, in front; an idle app draws again for it too, where "front" would change nothing for an app that thinks it is in front already. Any other hears it is behind (it draws nothing until brought to the front, op 59), and a window it already made here by a show goes behind with it (`reattached`). Whether it was the one in front. Under the lock.
/// With the screen dark (`DARK`) the one in front hears it is behind as well, so it draws nothing for a dark panel, and is kept (`DARK_FRONT`) for the render thread, which tells it it is in front once the panel is back (WINDOWS.md "The screen off"); a window it made here is not sent behind.
fn reattach(q: &mut Queue, k: usize, seen: u32, tok: &[u8; 32], front: Option<(usize, u8)>) -> bool {
    // By the generation the surface lives under now (`live_gen`), not the queue's, which a watch taken early may have left at 0.
    let g = live_gen(k);
    let is_front = front.is_some_and(|(sk, fg)| sk == k && fg != 0 && fg == g);
    let dark = DARK.load(Ordering::Acquire);
    let ev = if is_front && !dark { ferros_sys::window::EV_BAKE } else { ferros_sys::window::EV_BEHIND };
    if is_front && dark {
        DARK_FRONT.store(1 << 16 | (k as u32) << 8 | g as u32, Ordering::Release);
        DARK_TOLD.store(true, Ordering::Release);
    }
    q.behind = !is_front || dark;
    q.n = seen.wrapping_add(1);
    let i = (q.n.wrapping_sub(1)) as usize % EVENTS;
    q.ring[i] = (ev as u16) << 8;
    q.at[i] = q.nb;
    q.restore = false;
    if !is_front {
        REATTACHED.fetch_or(1 << k, Ordering::AcqRel);
    }
    answer(q, seen, tok);
    is_front
}

/// Op 80 from the deck (the system's alone): how the windows stood before this display started, the window in front by surface and generation, or none. Every re-attaching watch held for it is answered now (`reattach`), and one that comes later is answered at once. The surfaces it answered, bit k surface k, and which of them was the one in front.
pub fn restore(front: Option<(usize, u8)>) -> (u32, u32) {
    let qs = lock();
    unsafe { FRONT = Some(front) };
    let (mut told, mut fronted) = (0u32, 0u32);
    for (k, q) in qs.iter_mut().enumerate() {
        if !q.restore {
            continue;
        }
        let Some((tok, seen)) = q.held.take() else {
            q.restore = false;
            continue;
        };
        told |= 1 << k;
        if reattach(q, k, seen, &tok, front) {
            fronted |= 1 << k;
        }
    }
    unlock();
    (told, fronted)
}
