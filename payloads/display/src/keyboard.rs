//! The keyboard's two ends (WINDOWS.md "The keyboard", 2026-11-12): which window wants it, and the system keyboard's doorbell.
//!
//! - **Who wants it.** The app window in front asks with op 68 as a text field of its gains focus, and lets go as it loses it; the deck (the map, the system's own shell) asks with op 99 as a field of one of its pages does, while no app's or system's window is on the glass (WINDOWS.md "The deck's text fields"). One wanter at a time (`Who`): a window by its surface and the generation it was shown under, or the deck. Set and cleared by the render thread alone (ops 68, 70, 71, 99, Back's Escape, and `keys_follow` as the windows change), which keeps it the app in front's, the deck's while the glass is the deck's, or nobody's.
//! - **Who hears it.** The system keyboard (the attest screen's process after attest, payloads/ahau) holds op 69 `[seen u32]`, answered by the receive thread when the count already moved past `seen`, else held until the render thread changes the wanting window: `[0][count u32][wanted u8]`. A doorbell, never a poll.
//!
//! Both threads touch it under one spin lock held for a few loads and stores and, at most, one reply, as the events' table (events.rs).

use super::*;
use core::sync::atomic::AtomicBool;

/// Who wants the keyboard: an app's window, by its surface and the generation it was shown under, or the deck (the map's page with a field in focus).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Who {
    Window(usize, u8),
    Deck,
}

struct State {
    /// Who wants the keyboard.
    want: Option<Who>,
    /// Changes to `want`, for the doorbell.
    n: u32,
    /// The keyboard's watch held: its reply token and the count its caller had seen.
    held: Option<([u8; 32], u32)>,
    /// Who was last told the keyboard's place, and what they were told (`EV_INSET`).
    told: Option<(Who, u16)>,
}

static mut STATE: State = State { want: None, n: 0, held: None, told: None };
static LOCK: AtomicBool = AtomicBool::new(false);

fn lock() -> &'static mut State {
    while LOCK.compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
        core::hint::spin_loop();
    }
    unsafe { &mut *(&raw mut STATE) }
}

fn unlock() {
    LOCK.store(false, Ordering::Release);
}

fn answer(s: &State, tok: &[u8; 32]) {
    let mut out = [0u8; 6];
    out[1..5].copy_from_slice(&s.n.to_le_bytes());
    out[5] = s.want.is_some() as u8;
    ferros_sys::reply(tok, &out);
}

/// Who wants the keyboard now.
pub fn want() -> Option<Who> {
    let s = lock();
    let w = s.want;
    unlock();
    w
}

/// Whether the deck is the one that wants the keyboard now.
pub fn deck() -> bool {
    want() == Some(Who::Deck)
}

/// Whether the window on surface `k` is the one that wants the keyboard now.
pub fn window(k: usize) -> bool {
    matches!(want(), Some(Who::Window(w, _)) if w == k)
}

/// Who wants the keyboard is `w` from now (the render thread): when that changed, counted and the held watch answered.
pub fn set(w: Option<Who>) {
    let s = lock();
    if s.want != w {
        s.want = w;
        s.n = s.n.wrapping_add(1);
        if let Some((tok, _)) = s.held.take() {
            answer(s, &tok);
        }
    }
    unlock();
}

/// Op 69 from the system (the receive thread): answered at once when the count moved past `seen`, else held. A second watch answers the first as things stand and is held in its place.
pub fn watch(seen: u32, tok: &[u8; 32]) {
    let s = lock();
    if let Some((old, _)) = s.held.take() {
        answer(s, &old);
    }
    if seen != s.n {
        answer(s, tok);
    } else {
        s.held = Some((*tok, seen));
    }
    unlock();
}

/// Who was last told the keyboard's place and what they were told, and the same set to `t` (the render thread).
pub fn told(t: Option<(Who, u16)>) -> Option<(Who, u16)> {
    let s = lock();
    let was = s.told;
    s.told = t;
    unlock();
    was
}
