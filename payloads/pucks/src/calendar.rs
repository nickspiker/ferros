//! The calendar puck (docs/PUCKS.md "The calendar puck"; owner, 2026-12-06: "Calendar. ideas?").
//!
//! - **Face**: a spiral, one turn a week, today's wedge outermost at the bottom, the month ahead winding inward and the week behind along the rim; seven rays for the days, a month's and a year's thicker; each wedge lit by the sky at its moment and carrying its date, the month's name where it begins; the day names curved round the outside; today's date in the hole (ferros_faces::calendar::paint).
//! - **Place** (the location step, asked once, default off): the sky on the wedges; without it the wedges are black and the frame stands.
//! - **Refresh**: when now's mark has moved half a pixel along the rim, or the day turns over, whichever is first (ferros_faces::calendar::deadline); a new place or a view change wakes it too. Nothing while the circle is off the glass.
//! - **Events**: none yet; they come from the identity space later.

#![no_std]
#![no_main]

extern crate alloc;

#[path = "common.rs"]
mod common;

use ferros_faces::calendar;

#[unsafe(no_mangle)]
pub extern "C" fn payload_main(grants: u64, input: u64, input_len: u64) -> ! {
    let link = common::start(grants, input, input_len, false);
    common::start_place(grants);
    loop {
        let seen = common::rt::bell();
        let mut deadline = None;
        if let Some(now) = common::now_secs() {
            let v = common::rt::view();
            let chart = calendar::Chart { now, zone: ferros_sys::zone(), base: ferros_sys::device_base() & 0x7F, place: common::place() };
            if let Some(glyphs) = common::glyphs() {
                common::show_square(link, |px, d, turn| calendar::paint(px, d, turn, &chart, glyphs));
            }
            if v.shown {
                deadline = Some(ferros_faces::osc(calendar::deadline(&chart, v.d as usize)));
            }
        } else {
            common::show(link, |w, _| ferros_faces::sky(w).map(|_| ()));
        }
        common::wait(seen, deadline);
    }
}

// The arc grows on demand to 2^26 (64 MiB of addresses): the scratch its square is drawn in before it goes thru the handle, as large as its circle asks (ferros_puck::rt `scratch`).
ferros_sys::entry!(payload_main, grows ferros_sys::HEAP_DEVICE, starts common::HEAP_START_LOG2);
