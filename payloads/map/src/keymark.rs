//! A signing key's picture on a kist's card (owner, 2026-12-29: "show the words and the fractal representation"; of a Julia set made for it, "yeahnah, use the real mandelbrot GPU code we have for the attest screen"; of the candidate looks, "2", the medal).
//!
//! The picture is the attest mark's own renderer (tapuwae) with the key as its salt and no text, in the signer's look (`ferros_keyface::look`), a disc on the card's colour.
//! Made here on the CPU by tapuwae's own shading, the code its GPU kernels are recorded from, so the owner can see the look on the glass: one thread, off the main loop, and the console says how long it took.
//! The GPU service's path (as ahau draws the attest button: the map has no GPU grant and no arena of its own yet) is the step after, the kernel's to grant.
//!
//! It goes to the display as the page's one picture (ops 95 to 98, device.rs `hand`), which the Device page's picture also is: whichever page handed over last holds the place, and each asks again when it is shown (`forget`).

use super::{cap, console, device, Batch, S_DISPLAY};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use ferros_sys::{freq, now};

/// What a picture is of: the key, its side in pixels, and the colour around its disc.
type Of = ([u8; 32], u32, u32);

/// The picture the card last asked for, until the worker takes it.
static WANT: ferros_heap::SpinLock<Option<Of>> = ferros_heap::SpinLock::new(None);
/// The picture the worker has in hand.
static MAKING: ferros_heap::SpinLock<Option<Of>> = ferros_heap::SpinLock::new(None);
/// The picture the display holds, by what it is of and its name.
static SENT: ferros_heap::SpinLock<Option<(Of, [u8; 32])>> = ferros_heap::SpinLock::new(None);
/// Moved at each picture asked for: the worker sleeps on it.
static ASK: AtomicU64 = AtomicU64::new(0);
/// Moved at each picture handed over: the main loop draws the card again (`done`).
static DONE: AtomicU32 = AtomicU32::new(0);

/// The key's picture with its top left at (x, y), `side` pixels square, on `ground`: drawn when the display holds it, else asked of the worker, its place left the card's own colour until it comes.
/// Only for a batch that is drawn (a page's height is laid out first into one that is thrown away).
pub(super) fn show(b: &mut Batch, x: i64, y: i64, side: i64, key: &[u8; 32], ground: u32) {
    if !b.scrolled {
        return;
    }
    let of: Of = (*key, side as u32, ground);
    if let Some((_, name)) = SENT.lock().as_ref().filter(|s| s.0 == of) {
        b.picture(x, y, side as u32, side as u32, name);
        return;
    }
    if *MAKING.lock() != Some(of) && WANT.lock().replace(of) != Some(of) {
        ASK.fetch_add(1, Ordering::AcqRel);
        ferros_sys::wake(&ASK, 1);
    }
}

/// The display's one picture is another's now (the Device page handed its own over, or the display started again): the next card shown asks again.
pub(super) fn forget() {
    *SENT.lock() = None;
}

/// The worker's count of pictures handed over, when it moved from `seen`: the main loop's cue to draw the card again.
pub(super) fn done(seen: u32) -> Option<u32> {
    let n = DONE.load(Ordering::Acquire);
    (n != seen).then_some(n)
}

/// The picture's making and its hand-over, on a thread of its own: asleep on `ASK` until a card asks.
pub(super) extern "C" fn worker(grants: u64) -> ! {
    let display = cap(grants, S_DISPLAY);
    loop {
        let n = ASK.load(Ordering::Acquire);
        let Some(of) = WANT.lock().take() else {
            ferros_sys::wait_world(&ASK, n, 0);
            continue;
        };
        *MAKING.lock() = Some(of);
        let (key, side, ground) = of;
        let t0 = now();
        let n = side as usize;
        let p = tapuwae::Params::new(&key, "");
        let placed = now();
        let mut px = alloc::vec![0u64; n * n];
        // The disc two pixels inside the square, so its soft edge is whole.
        tapuwae::render_disc_pack16(&mut px, n, n as f32 / 2., n as f32 / 2., n as f32 / 2. - 2., &p, &ferros_keyface::look());
        let drawn = now();
        // The mark in front, the card's colour under it: each channel is the mark's code times its coverage (tapuwae `pack16`, white and whole coverage at 2^14), and the ground takes the coverage left.
        let g = [(ground >> 16) & 0xFF, (ground >> 8) & 0xFF, ground & 0xFF];
        let mut t = Vec::with_capacity(n * n * 3);
        for v in &px {
            let left = (1u64 << 14) - (v >> 48);
            for ch in 0..3 {
                // The mark's share as an 8-bit code (2^14 to 256 by the shift), the ground's by the coverage left; the sum is 256 only where the mark's channel is white at whole coverage, which the byte holds at 255.
                let code = (((v >> (16 * ch)) & 0xFFFF) >> 6) + ((g[ch] as u64 * left) >> 14);
                // WHY the lesser: white is 2^14 exactly, which the shift makes 256, one past a byte.
                t.push(code.min(255) as u8);
            }
        }
        let name = ferros_kept::picture::name(&t);
        // Another picture asked for meanwhile ends this hand-over: the display then holds a part of this one, which the next whole picture replaces.
        let held = device::hand(display, grants, &|| WANT.lock().is_some(), &name, &t);
        let us = |a: u64, b: u64| (b - a) * 1_000_000 / freq();
        console(grants, alloc::format!("map: a key's picture A#{side} pixels a side: placed in A#{} us, drawn in A#{} us, {} in A#{} us\n", us(t0, placed), us(placed, drawn), match held { Some(true) => "handed to the display", Some(false) => "not held by the display", None => "left for another" }, us(drawn, now())).as_bytes());
        *MAKING.lock() = None;
        if held == Some(true) {
            *SENT.lock() = Some((of, name));
            device::forget();
            DONE.fetch_add(1, Ordering::AcqRel);
        }
    }
}
