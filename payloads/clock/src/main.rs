//! The clock, a puck (docs/PUCKS.md; owner, 2026-11-18: "ideally we just build this fresh and make another clock proper, then delete the weird wired in one"): the face the display drew itself until then (display `clock_state` and draw.rs `clock`), drawn here into the puck's own square and handed to the display, which trims it to the circle and places it.
//!
//! - **The face**: rings that sweep from 12:00 and click back to empty when they wrap, ticks across each ring black once the sweep has passed them, a stroke between the rings, the time in the centre, upright with the face.
//!   Decimal: seconds, minutes and the twelve-hour ring (the afternoon in the lighter fill), the digits h:mm:ss and am or pm under them.
//!   Dozenal: the day in twelfths, four places, the last places that are zil dropped; on a large circle six places, two rows of three.
//!   Hex: the seconds since midnight, four rings of sixteen.
//! - **When it is drawn** (owner, 2026-12-09: "clock governed to 10fps is plentyfine when centered/focused and even 1fps when not centered/focused"): while the circle is on the glass, at each tenth of a second of the time of day while it is large (at least half the panel across: a tapped puck is flown centred, tangent to the panel's sides, so a centred clock is a large one) and at each second otherwise, by its own deadline in the counter's ticks, and at once on a change of its view; at the size and turn the display asks for; off the glass, never. It asks for no frames (`FRAMES` until version 2), so a clock on the glass never holds the deck at the panel's rate.
//! - **Its turn**: gravity's, or the camera's and the circle's own, as the display gives every puck.
//!
//! Stow: tools/clock-kist.sh (the owner's developer key, the clock's option since 2026-11-10, so the puck is the next version of the clock kist).
#![no_std]
#![no_main]

extern crate alloc;

#[path = "../../pucks/src/common.rs"]
mod common;

mod face;

use face::{face, Time};
use ferros_sys::theme::Theme;

/// The time now, the civil time of day in the zone to the counter's tick (ferros_sys::civil_now_or_epoch), in the person's base; `large` the circle has room for six dozenal places.
fn time(large: bool) -> Time {
    let (civil, sub) = ferros_sys::civil_now_or_epoch();
    let hz = ferros_sys::freq() as i64;
    face::time(civil.second_of_day as i64 * hz + sub as i64, hz, ferros_sys::device_base() & 0x7F, large)
}

#[unsafe(no_mangle)]
pub extern "C" fn payload_main(grants: u64, input: u64, input_len: u64) -> ! {
    let link = common::start(grants, input, input_len, false);
    let mut shown = 0u64;
    loop {
        let seen = common::rt::bell();
        let v = common::rt::view();
        if v.shown {
            // Focused (the circle a tap centred), not large: a clock on the deck at rest is large too, and drew ten squares a second there (owner, 2026-12-28: "was wondering why the clock was busted too").
            let tm = time(v.focused);
            let th = ferros_sys::theme::current();
            if let Some(glyphs) = common::glyphs() {
                let t0 = ferros_sys::now();
                let r = common::rt::show_with(link, &v, |px, d, turn| face(px, d, turn, &tm, th, glyphs));
                // The first squares and every 1024th after (about every 100 s at the flips): its side, how long the face and the hand-over took, and the display's answer (a measure for the 8a, 2026-11-18).
                shown += 1;
                if shown <= 4 || shown % 1024 == 0 {
                    let mut l = [0u8; 96];
                    let n = line(&mut l, &[b"clock: square ", &dec(shown), b": ", &dec(v.d as u64), b" px in ", &dec(ferros_sys::us_since(t0)), b" us, answer ", &dec(r.map_or(9, |s| s as u64)), b"\n"]);
                    common::say(grants, &l[..n]);
                }
            }
        }
        // The next tenth of a second of the time of day while focused, the next second otherwise, or a view change; off the glass a view change only.
        if v.shown {
            common::rt::wait_ticks(seen, next_draw(v.focused));
        } else {
            common::rt::wait(seen, None);
        }
    }
}

// The arc grows on demand to 2^26 (64 MiB of addresses): the scratch its square is drawn in before it goes thru the handle, as large as its circle asks (ferros_puck::rt `scratch`; a square too large for it has no scratch, is not drawn, and the console says so).
ferros_sys::entry!(payload_main, grows ferros_sys::HEAP_DEVICE, starts common::HEAP_START_LOG2);

/// Draws a second while the circle is focused (the one a tap centred, ferros_puck::rt `View::focused`) and while it is not: the owner's 10 and 1.
const RATE_LARGE: u64 = 10;
const RATE_SMALL: u64 = 1;

/// The counter tick of the clock's next square: the next whole tenth of a second of the time of day while focused (`large` here), the next whole second otherwise, so a digit changes on the square that shows it.
fn next_draw(large: bool) -> u64 {
    let hz = ferros_sys::freq();
    let period = hz / if large { RATE_LARGE } else { RATE_SMALL };
    let (civil, sub) = ferros_sys::civil_now_or_epoch();
    let t = civil.second_of_day as u64 * hz + sub;
    ferros_sys::now() + period - t % period
}

/// `v` in decimal digits, for a console line.
fn dec(v: u64) -> alloc::vec::Vec<u8> {
    let mut d = alloc::vec::Vec::new();
    let mut v = v;
    loop {
        d.push(b'0' + (v % 10) as u8);
        v /= 10;
        if v == 0 {
            break;
        }
    }
    d.reverse();
    d
}

/// The parts one after another into `out`; how many bytes.
fn line(out: &mut [u8], parts: &[&[u8]]) -> usize {
    let mut n = 0;
    for p in parts {
        for &b in *p {
            // WHY the bound: the line is cut at its buffer rather than written past it.
            if n < out.len() {
                out[n] = b;
                n += 1;
            }
        }
    }
    n
}
