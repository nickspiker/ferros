//! The calendar puck (docs/PUCKS.md "The calendar puck"; owner, 2026-12-06: "Calendar. ideas?").
//!
//! - **Face**: a spiral, one turn a week, the day in view outermost at the bottom, the weeks ahead winding inward and the week behind along the rim; seven rays for the days, a month's and a year's thicker; each wedge black and carrying its date in white, the month's name where it begins; the day names curved round the outside; the viewed date in the hole; the grounds and lines in the person's theme (ferros_faces::calendar::paint).
//! - **View** (owner, 2026-12-09: "a tap on the center circle does something, a drag from the center circle does something, a drag left-right-up-down outside moves the time in view", then "in/out-week, left/right-day"): the moment under the mark is now until a finger moves it. A tap on the hole: back to now, the span kept. A drag from the hole: up zooms in and down out (the weeks on the face halve or double per hole radius), right and left slide the days in and out, the weeks on the face per hole width, the face not turning (owner, 2026-12-10: "swipe left/right amount of time movement should be smooth and be scaled based on the number of spirals"), both at once. The tap's way back to now is the spiral's own turn, however far: the shift halves at each shown frame as every settle's distance does (owner, 2026-12-10: "just spin the spiral, no week weirdness and just spin half to destination, then half, then half, etc. just like the rest. If it's 100 years out it'll still be pretty dang quick"). A drag on the dates moves them as the paper under the finger: in and out the days slide a week per band without the face turning (outward later; owner: "Should move the days in and out and then snap to the week"), round the centre the spiral turns a day per wedge (clockwise later). The view follows the finger smoothly; once it lifts, the slide settles to whole weeks and the turn stays where the finger left it (owner: "Week snap is good, day snap is unwanted"; a span to whole weeks; ferros_faces::calendar `snap_slide`, `snap_turns`), the slide then folded into the shift (the same picture), the remaining distance halving at each frame the deck shows (`settle`; the frame timer on shown frames every post-lift motion runs on, so the puck asks for frames and paints only when its picture would differ). The view is kept in the puck's own vault domain once settled and read back at start.
//! - **Refresh**: when the face has moved half a pixel along the rim, or the day in view turns over, whichever is first (ferros_faces::calendar::deadline); a gesture or a view change at once; a settling view at every shown frame. Nothing while the circle is off the glass.
//! - **Paint** (owner, 2026-12-10, on a drag's frames at 23 to 28 ms with eight cores painting every pixel: "Or we compute the spiral entirely on the GPU every frame and the CPU literally does lettering and lines"): this puck draws the ink alone into its square (the lettering, the marks, a month's and a year's thicker rays; ferros_faces::calendar `ink`) and hands the display the fill's numbers with it (`fill`, ferros_puck::fill): the display's GPU works the spiral's line, the seven rays and the grounds out under the ink at every pixel of every frame it shows. A display from before fills refuses such a square, once: from then on the whole face is painted here (`paint`), its pixel pass a row at a time across the cores as before (ferros_puck::rt `stripes`: this thread and three workers on the A715s from the middle row outward, four more on the A510s from the top and bottom rows inward while a finger moves the face). One line in the flash log at the end of each motion says the squares, their side, the paint's µs and the whole square's, the rows the A510s took, and who made the fill (`Cost`).
//! - **Events**: none yet; they come from the identity space later.

#![no_std]
#![no_main]

extern crate alloc;

#[path = "common.rs"]
mod common;

use ferros_faces::calendar;
use ferros_puck::call;
use vsf::file_format::{VsfHeader, VsfSection};
use vsf::VsfType;

/// The domain key of the kept view.
const KEY: &[u8] = b"calendar";

/// The view: the spiral turned to now + `shift` seconds, its days slid in or out by `slide` (a drag's in and out, 0 at rest: folded into the shift once settled), and `turns` weeks filling the face.
#[derive(Clone, Copy, PartialEq)]
struct View {
    shift: f64,
    slide: f64,
    turns: f64,
}

/// What a motion's squares cost (from a finger's down to the settle's landing), kept as one line in the flash log when it ends (owner, 2026-12-10, on the paint across the cores: "Plus anything else that could get rearranged or optimized"), so the production device says what the paint takes there: the squares, the side of the last, the paint's ticks (all and the longest) and the whole square's, the paint plus its way out to the display.
#[derive(Default)]
struct Cost {
    n: u64,
    d: u16,
    paint: u64,
    longest: u64,
    whole: u64,
    /// The rows painted, and the A510 workers' count of theirs when the motion began (ferros_puck::rt `stripe_little_rows`): what the small cores took of it.
    rows: u64,
    little_at: u64,
}

const FIRST: View = View { shift: 0., slide: 0., turns: calendar::TURNS_FIRST as f64 };

/// A drag under way: the finger's last point (Q14 of the radius, the face's frame), whether it began in the hole (a hole drag zooms and scrubs; one on the dates moves by weeks and days), the view it began from, and the weeks and days it has moved so far, unrounded (each settles on its own at the lift).
struct Drag {
    last: (i16, i16),
    hole: bool,
    from: View,
    weeks: f64,
    days: f64,
}

/// What the last face was painted from: the picture is drawn again only when one of these differs, or the deadline comes.
#[derive(Clone, Copy, PartialEq)]
struct Painted {
    d: u16,
    c: i16,
    s: i16,
    zone: i64,
    base: u8,
    theme: [u32; 5],
    view: View,
}

fn keep(domain: u64, v: &View, now: i64) -> bool {
    let mut s = VsfSection::new("calendar");
    s.add_field("shift", VsfType::f6(v.shift));
    s.add_field("turns", VsfType::f6(v.turns));
    vsf::VsfBuilder::new().creation_time_oscillations(now).provenance_only().add_section_direct(s).build().is_ok_and(|d| ferros_sys::store_set(domain, KEY, &d))
}

fn load(domain: u64) -> Option<View> {
    let mut b = [0u8; 1 << 10];
    let n = ferros_sys::store_get(domain, KEY, &mut b)?;
    // WHY: the document is under 2^8 bytes; a longer value is none of this puck's.
    if n > b.len() {
        return None;
    }
    let doc = &b[..n];
    vsf::verification::is_original(doc).ok()?;
    let (h, end) = VsfHeader::decode(doc).ok()?;
    let sections = h.sections(doc, end).ok()?;
    let s = sections.iter().find(|s| s.name == "calendar")?;
    let float = |name: &str| s.get_field(name)?.values.iter().find_map(|v| if let VsfType::f6(x) = v { Some(*x) } else { None });
    // Read off the device's own storage, but checked as any outside input: a shift must be a time (finite), the weeks on the face a positive one, or the face has no geometry to draw.
    let shift = float("shift").filter(|t| t.is_finite())?;
    let turns = float("turns").filter(|t| t.is_finite() && *t > 0.)?;
    Some(View { shift, slide: 0., turns })
}

#[unsafe(no_mangle)]
pub extern "C" fn payload_main(grants: u64, input: u64, input_len: u64) -> ! {
    let link = common::start(grants, input, input_len, true);
    let domain = ferros_sys::cap(grants, common::S_DOMAIN);
    let mut view = load(domain).unwrap_or(FIRST);
    let mut kept = view;
    // The drag under way, None between drags.
    let mut drag: Option<Drag> = None;
    // Where the view is settling to after a lift or a tap, None at rest.
    let mut settle: Option<View> = None;
    let mut painted: Option<Painted> = None;
    let mut deadline: Option<f64> = None;
    let mut frames_seen = common::rt::view().count;
    // Whether the display takes a fill with a square (ferros_puck::fill): not known until one is shown; false once it refused one and then took the whole face.
    let mut fills: Option<bool> = None;
    let mut refused = false;
    let mut cost = Cost::default();
    loop {
        let seen = common::rt::bell();
        let v = common::rt::view();
        // The frames the deck showed since the last pass: the settle's clock.
        let frames = v.count.wrapping_sub(frames_seen);
        frames_seen = v.count;
        let mut drags = [(0i16, 0i16, 0u8); call::DRAGS];
        let nd = common::rt::drags(&mut drags);
        for &(x, y, phase) in &drags[..nd] {
            settle = None;
            if phase == call::DRAG_DOWN {
                drag = Some(Drag { last: (x, y), hole: calendar::in_hole(x, y), from: view, weeks: 0., days: 0. });
                continue;
            }
            // A move or a lift with no down before it (the down lost to a full ring: the display keeps the down and the up, so only a puck started mid-drag sees this) moves nothing.
            let Some(g) = &mut drag else { continue };
            if g.hole {
                let (weeks, zoom) = calendar::hole_drag(x - g.last.0, y - g.last.1, view.turns);
                g.weeks += weeks;
                view.turns *= zoom as f64;
            } else {
                let (weeks, days) = calendar::date_drag(g.last, (x, y), view.turns);
                g.weeks += weeks;
                g.days += days;
            }
            g.last = (x, y);
            view.shift = g.from.shift + g.days * ferros_sky::DAY;
            view.slide = g.from.slide + g.weeks * calendar::WEEK;
            if phase == call::DRAG_UP {
                // The turn stays where the finger left it (owner, 2026-12-09: "Week snap is good, day snap is unwanted"); the slide and the span settle to whole weeks.
                settle = Some(View { shift: view.shift, slide: calendar::snap_slide(view.slide / calendar::WEEK), turns: calendar::snap_turns(view.turns) });
                drag = None;
            }
        }
        let mut taps = [(0i16, 0i16); call::TAPS];
        let nt = common::rt::taps(&mut taps);
        for &(x, y) in &taps[..nt] {
            if calendar::in_hole(x, y) {
                // Back to now by the spiral's own turn (owner, 2026-12-10: "just spin the spiral, no week weirdness"): the settle halves what is left of the shift at each shown frame, whatever the distance.
                settle = Some(View { shift: 0., slide: 0., turns: view.turns });
            }
        }
        // The settle, a step per shown frame, until the view is within half a pixel of its target and takes it.
        if let (Some(t), true) = (settle, drag.is_none()) {
            if frames > 0 {
                let ((shift, slide, turns), landed) = calendar::settle((view.shift, view.slide, view.turns), (t.shift, t.slide, t.turns), frames, v.d as usize);
                // Landed, the slide's whole weeks go into the shift: the same picture, and the view at rest has no slide.
                view = if landed { View { shift: t.shift + t.slide, slide: 0., turns: t.turns } } else { View { shift, slide, turns } };
                if landed {
                    settle = None;
                }
            }
        }
        // In motion a finger started, from the down to the settle's landing: the display shows each new square at the next panel frame, not the next 10 Hz flip (`call::MOVING`).
        let moving = drag.is_some() || settle.is_some();
        common::rt::moving(moving);
        if !moving && cost.n > 0 {
            let us = |ticks: u64| ticks * 1_000_000 / ferros_sys::freq();
            let line = alloc::format!(
                "calendar: a motion, A#{} squares A#{} pixels a side, painted in A#{} us each (A#{} us the longest), out to the display in A#{} us each, on A#{} stripe workers and this thread, the A510s A#{} of A#{} rows; the fill under the ink {}\n",
                cost.n,
                cost.d,
                us(cost.paint / cost.n),
                us(cost.longest),
                us(cost.whole / cost.n),
                common::rt::stripe_workers(),
                common::rt::stripe_little_rows() - cost.little_at,
                cost.rows,
                if fills == Some(false) { "painted here (the display takes none)" } else { "the display's" }
            );
            ferros_sys::console_flash(grants, line.as_bytes());
            cost = Cost::default();
        }
        if let Some(now) = common::now_secs() {
            // Kept once at rest: never during a drag or a settle.
            if view != kept && drag.is_none() && settle.is_none() {
                if !keep(domain, &view, ferros_faces::osc(now)) && !refused {
                    refused = true;
                    common::say(grants, b"calendar: the vault refused its view; it shows on, and a restart starts from what was kept before\n");
                }
                kept = view;
            }
            let chart = calendar::Chart { now, shift: view.shift, slide: view.slide, turns: view.turns as f32, zone: ferros_sys::zone(), base: ferros_sys::device_base() & 0x7F, theme: common::rt::theme() };
            let from = Painted { d: v.d, c: v.c, s: v.s, zone: chart.zone, base: chart.base, theme: chart.theme, view };
            // Painted when the picture would differ from the last: its inputs changed, or the deadline came; a frame alone (the deck's flip with nothing moving) draws nothing.
            if v.shown && (painted != Some(from) || deadline.is_some_and(|t| now >= t)) {
                if let Some(glyphs) = common::glyphs() {
                    let (t0, mut paint, little_at) = (ferros_sys::now(), 0, common::rt::stripe_little_rows());
                    // The ink and the fill's numbers, or the whole face for a display that takes no fill.
                    let mut show = |whole: bool| {
                        common::show_filled(link, |px, d, turn| {
                            let t = ferros_sys::now();
                            let fill = if whole {
                                calendar::paint(px, d, turn, &chart, glyphs, common::rt::stripes);
                                None
                            } else {
                                calendar::ink(px, d, turn, &chart, glyphs);
                                Some(calendar::fill(&chart, d, turn))
                            };
                            paint = ferros_sys::now() - t;
                            fill
                        })
                    };
                    let mut status = show(fills == Some(false));
                    // A fill refused before any was taken: a display from before fills (its buffer is shorter than the call), or a refusal of the square itself. The whole face is shown instead, and if that one is taken the display takes no fill, said once.
                    if fills.is_none() && status == Some(call::REFUSED) {
                        status = show(true);
                        if status == Some(call::OK) {
                            fills = Some(false);
                            ferros_sys::console_flash(grants, b"calendar: the display takes no fill with a square; the whole face is painted here\n");
                        }
                    } else if fills.is_none() && status == Some(call::OK) {
                        fills = Some(true);
                    }
                    if status == Some(call::REFUSED) {
                        ferros_sys::console(grants, b"puck: the display refused a square\n");
                    }
                    if moving && paint > 0 {
                        if cost.n == 0 {
                            cost.little_at = little_at;
                        }
                        cost.n += 1;
                        cost.rows += v.d as u64;
                        cost.d = v.d;
                        cost.paint += paint;
                        cost.longest = cost.longest.max(paint);
                        cost.whole += ferros_sys::now() - t0;
                    }
                }
                painted = Some(from);
                deadline = Some(calendar::deadline(&chart, v.d as usize));
            }
            if !v.shown {
                painted = None;
                deadline = None;
            }
        } else {
            common::show(link, |w, _| ferros_faces::sky(w).map(|_| ()));
        }
        common::wait(seen, deadline.map(ferros_faces::osc));
    }
}

// The arc grows on demand to 2^26 (64 MiB of addresses): the scratch its square is drawn in before it goes thru the handle, as large as its circle asks (ferros_puck::rt `scratch`).
ferros_sys::entry!(payload_main, grows ferros_sys::HEAP_DEVICE, starts common::HEAP_START_LOG2);
