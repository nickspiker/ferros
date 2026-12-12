//! What an absolute window (ferros_sys `window::ABSOLUTE`: the camera's preview, a picture, a video) is presented with, as a doorbell (op 102; owner, 2026-12-11, of how a camera screen shows true cd/m²: "Probably A, possibly C and not B", A being that the display says the white and the peak it is using and the camera follows).
//!
//! - **What it says.** The three numbers the present stage makes such a window's light from (main.rs `present_take`): the white, cd/m² of E, a working value of 1 lands on; the E peak the panel is set to; and the roll-off's gain k. A working value g is shown at peak · tanh²(k g) cd/m² of E, so a window that wants L shown sends g = atanh(√(L / peak)) / k, for any L under the peak. The white follows the brightness slider, the peak the room's white with the panel's floor under it, and k is atanh(√(white / peak)) with the ratio held under 1 (odt.rs `roll_off`: a white at or over the peak is pinned to it).
//! - **Who hears it.** Whoever holds the display's endpoint, as op 75 answers anyone: the panel's brightness is no secret (op 92). Op 102 `[seen u32]` is answered by the receive thread when the count already moved past `seen`, else held until it does: `[0][count u32][white f32][peak f32][k f32]`. One watch is held at a time; a second answers the first as things stand and is held in its place. A doorbell, never a poll.
//! - **When it rings.** At each change the present stage takes (the slider, the white preference, the room's light), on the render thread, before the frame composed with the new numbers is published: a watcher that hears count n has the numbers of every frame published from then until count n + 1.
//!
//! The state is touched under one spin lock held for a few loads and stores and, at most, one reply, as front.rs's.

use core::sync::atomic::{AtomicBool, Ordering};

struct State {
    /// The numbers as `present_take` last made them: white, peak, k (f32 bits).
    now: [u32; 3],
    /// Changes to them, for the doorbell.
    n: u32,
    /// The watch held: its reply token.
    held: Option<[u8; 32]>,
}

static mut STATE: State = State { now: [0; 3], n: 0, held: None };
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
    let mut out = [0u8; 17];
    out[1..5].copy_from_slice(&s.n.to_le_bytes());
    for (i, v) in s.now.iter().enumerate() {
        out[5 + 4 * i..9 + 4 * i].copy_from_slice(&v.to_le_bytes());
    }
    ferros_sys::reply(tok, &out);
}

/// The present stage took a change (`present_take`): the absolute windows' white, the E peak and the gain as it made them. Counted and the held watch answered when any of the three moved.
pub fn set(white: f32, peak: f32, k: f32) {
    let now = [white.to_bits(), peak.to_bits(), k.to_bits()];
    let s = lock();
    if s.now != now {
        s.now = now;
        // WHY wrapping: the count is compared by inequality only, so its wrap after 2^32 changes is harmless, never an overflow to trap.
        s.n = s.n.wrapping_add(1);
        if let Some(tok) = s.held.take() {
            answer(s, &tok);
        }
    }
    unlock();
}

/// Op 102 (the receive thread): answered at once when the count moved past `seen`, else held. A second watch answers the first as things stand and is held in its place.
pub fn watch(seen: u32, tok: &[u8; 32]) {
    let s = lock();
    if let Some(old) = s.held.take() {
        answer(s, &old);
    }
    if seen != s.n {
        answer(s, tok);
    } else {
        s.held = Some(*tok);
    }
    unlock();
}
