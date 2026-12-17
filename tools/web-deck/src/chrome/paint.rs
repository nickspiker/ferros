//! The system's controls drawn: the display's own drawing, restated (payloads/display/src/main.rs `plan_glass` and `glass_front` for the trim, `helm_draw`, `console_draw`, `calendar`, `time_text`, `g2t_colour`; quick.rs `look`, `render`, `ring`, `word`; draw.rs `bump_step`).
//! - **What is the device's, called**: fluor's corner crossings and its walk of the window's edge (`fluor::paint::edge`), the vessel every circle's body is (`orb::Vessel`), the one compositing kernel (`fluor::pixel::Blend::under`), the typeface and its engine (ferros_glyphs), the quick circles' words (ferros_lang).
//! - **What is this file's**: where the pixels land. The display draws into the bars' buffer and its sprites, keyed and region by region so a 120 Hz frame never waits on it; here each part is drawn whole into a layer of its own when its look changes, which composes to the same pixels.
//! Every layer is fluor's α + darkness at 16 bits, built front to back from empty by `under` alone: what is drawn first is in front.

use super::layout::{radio_of, Corner, Panel, QUICK_N};
use ferros_glyphs::Glyphs;
use ferros_lang::{Lang, Msg};
use fluor::pixel::{Blend, BlendMode};

/// Working values (gamma 2, white at Q14), the console's and the quick row's: the grey of a lit circle that is no radio, of one that does not run, and the light and dark inks.
pub const LIT_GREY: f32 = 9000.;
pub const OFF_GREY: f32 = 3200.;
pub const LIVE_INK: f32 = 11000.;
pub const LIGHT_INK: f32 = 7000.;

/// The vessel's rim, in the circle's radius (display main.rs `VESSEL_DEPTH`, `VESSEL_LAMBDA`, `VESSEL_SHARP`, `VESSEL_SEP`).
pub const VESSEL_DEPTH: f32 = 0.096;
const VESSEL_LAMBDA: f32 = 0.0126;
const VESSEL_SHARP: f32 = 1. / (1 << 2) as f32;
const VESSEL_SEP: f32 = 0.018 * core::f32::consts::SQRT_2;

/// The calendar clock's rings, as shares of the circle's inner radius, and the text's share inside them; the swept part's light and the rest's, as the ink's opacity (display main.rs `CAL_RINGS`, `CAL_TEXT`, `CAL_SWEPT`, `CAL_REST`).
const CAL_RINGS: [(f32, f32); 3] = [(0.97, 0.88), (0.85, 0.77), (0.74, 0.66)];
const CAL_TEXT: f32 = 0.62;
const CAL_SWEPT: f32 = 0.6;
const CAL_REST: f32 = 0.18;

/// A quick ring's band and the share of the radius its word keeps inside (display quick.rs `RING_BAND`, `RING_INNER`).
const RING_BAND: (f32, f32) = (0.97, 0.84);
const RING_INNER: f32 = 0.78;

/// A C∞ step from 0 at t ≤ 0 to 1 at t ≥ 1 (display draw.rs `bump_step`): the bump exp(−1/t) against its mirror; the two tests are its definition, not a clamp.
#[inline]
pub fn bump_step(t: f32) -> f32 {
    if t <= 0. {
        return 0.;
    }
    if t >= 1. {
        return 1.;
    }
    let (a, b) = (libm::expf(-1. / t), libm::expf(-1. / (1. - t)));
    a / (a + b)
}

/// A colour in working values as fluor's 16-bit darkness, straight, α the caller's (display main.rs `g2t_colour`).
pub fn g2t_colour(c: (f32, f32, f32)) -> u64 {
    let dark = |v: f32| 65535 - (libm::tanhf(v * (1. / 16384.)) * 65536.) as u64;
    dark(c.0) << 32 | dark(c.1) << 16 | dark(c.2)
}

/// A coverage or an opacity, 0 to 1, as a layer's α field.
#[inline]
fn alpha(a: f32) -> u64 {
    ((a * 65535.) as u64) << 48
}

/// The trim (display main.rs `plan_glass`, `glass_front`; docs/PUCK-LAYERS.md, the stack's frontmost layer): the glass's edge mask and its hairline, and the camera hole's knockout, as the mask's opacity at every pixel of the canvas.
/// The mask is black and so is the hairline under it (the release build's), so one opacity says the whole layer: 1 outside the corners' curves, the edge's antialiasing on them, the hairline's pixel along every edge, the disc's coverage over the hole, 0 on the glass.
pub fn trim(p: &Panel) -> Vec<u16> {
    use fluor::paint::edge::{compute_squircle_crossings, glass_corner_params, walk_window_edges};
    let (w, h) = (p.w, p.h);
    let (rs, rb, n) = glass_corner_params(p.glass_radius, w as f32, h as f32);
    let (ss, cs) = compute_squircle_crossings(rs, n);
    let (sb, cb) = compute_squircle_crossings(rb, n);
    let mut clip = vec![0xFFFFu16; w * h];
    let mut hair = vec![0u16; w * h];
    let mut on_clip = |i: usize, cov: u32| clip[i] = cov as u16;
    // A pixel the walk reports twice (where a corner's row walk and column walk meet) carries both hairline alphas composed one under the other, as the display composes them: a + b − ab, the product rounded up so full under full stays full.
    let mut on_hair = |i: usize, _side: fluor::paint::edge::EdgeSide, a: u32| {
        let u = hair[i] as u32;
        hair[i] = (u + a - ((u * a + 0xFFFF) >> 16)) as u16;
    };
    // A canvas too small for its corners gets fluor's plain one-pixel rectangle, and the walk says so; the mask is then the hairline alone.
    walk_window_edges(w as u32, h as u32, sb, &cb, ss, &cs, &mut on_clip, &mut on_hair);
    // The mask in front by the coverage's complement, the hairline under it by its own α over what the coverage left (`glass_front`): 1 − c + c·a, each field as its count of 65536ths.
    let whole = |v: u16| ferros_puck::square::whole(v as u32) as u64;
    let mut out: Vec<u16> = clip
        .iter()
        .zip(&hair)
        .map(|(&c, &a)| {
            let (c, a) = (whole(c), whole(a));
            let m = 65536 - c + (c * a >> 16);
            // One whole is the field's top code, 65535, by the field's own definition.
            if m >> 16 != 0 { 0xFFFF } else { m as u16 }
        })
        .collect();
    // The camera hole's knockout: the disc's coverage of a pixel is R + ½ − d with d its centre's distance to the hole's centre, 1 half a pixel or more inside the radius and 0 half a pixel or more outside (the two tests are coverage's definition).
    let (hx, hy, hr) = p.hole;
    let reach = hr + 0.5;
    // WHY the bounds: the disc's box is float geometry; the hole lies inside the glass by the panel's facts, but a canvas a few pixels wide would put its box past row 0, and an index from there would wrap.
    let (y0, y1) = ((hy - reach).floor().max(0.) as usize, ((hy + reach).ceil() as usize + 1).min(h));
    let (x0, x1) = ((hx - reach).floor().max(0.) as usize, ((hx + reach).ceil() as usize + 1).min(w));
    for y in y0..y1 {
        for x in x0..x1 {
            let (dx, dy) = (x as f32 + 0.5 - hx, y as f32 + 0.5 - hy);
            let cov = reach - libm::sqrtf(dx * dx + dy * dy);
            let cov = if cov > 1. { 1. } else if cov < 0. { 0. } else { cov };
            let a = (cov * 65535.) as u16;
            // The knockout and the edge share no pixel on a real panel; where a small canvas makes them, the more opaque of the two masks is the mask.
            if a > out[y * w + x] {
                out[y * w + x] = a;
            }
        }
    }
    out
}

/// The device's body round the glass, as a layer `rim` pixels wider than the canvas on every side: its width, its height and its pixels (G2t16).
/// The glass's own corners carried out by the rim (owner, 2026-12-16, of the 2:1 corners: "Body too, yes, ideally with our own curve drawing code since I want the device to have a continuous derivitive so just like the inset trim").
/// Each corner is the trim's superellipse with the rim added to its radius, at the trim's exponent, so the big corners are still top left and bottom right; it is walked by the same fluor walk the trim is, which gives the edge's coverage and a hairline on the outermost pixel.
/// The rubber between the two curves is the rim along the straights and wider at the corners, where a superellipse a rim larger cuts less deep than a rim's offset would (docs/GLYPH.md: the rubber widest where a drop lands).
/// Front to back: the hairline in `line`, `fill` under it, the two held to the edge's coverage; outside the body nothing.
pub fn body(p: &Panel, rim: usize, fill: u64, line: u64) -> (usize, usize, Vec<u64>) {
    use fluor::paint::edge::{compute_squircle_crossings, glass_corner_params, walk_window_edges, EdgeSide};
    use ferros_puck::square::{cover, under};
    let (w, h) = (p.w + 2 * rim, p.h + 2 * rim);
    let (rs, rb, n) = glass_corner_params(p.glass_radius, p.w as f32, p.h as f32);
    let (ss, cs) = compute_squircle_crossings(rs + rim as f32, n);
    let (sb, cb) = compute_squircle_crossings(rb + rim as f32, n);
    let mut clip = vec![0xFFFFu16; w * h];
    let mut hair = vec![0u16; w * h];
    let mut on_clip = |i: usize, cov: u32| clip[i] = cov as u16;
    // A pixel the walk reports twice carries both hairline alphas, one under the other, as the trim's does.
    let mut on_hair = |i: usize, _side: EdgeSide, a: u32| {
        let u = hair[i] as u32;
        hair[i] = (u + a - ((u * a + 0xFFFF) >> 16)) as u16;
    };
    walk_window_edges(w as u32, h as u32, sb, &cb, ss, &cs, &mut on_clip, &mut on_hair);
    let px = clip.iter().zip(&hair).map(|(&c, &a)| cover(under(cover(line, a as u32), fill), c as u32)).collect();
    (w, h, px)
}

/// The moment as the clock's circle shows it (display main.rs `time_text` cut to its first two places as `console_draw` cuts it, and `calendar`): the time, the date line, each ring's (sweep, divisions), and the Eagle second the words next change.
pub struct Clock {
    pub time: String,
    pub date: String,
    pub rings: [(f32, u32); 3],
    pub next: f64,
}

/// The clock at Eagle second `now`, `zone` seconds east of UTC, in number base `base`.
/// The one place the chrome reads a civil date: Eagle seconds to local days and seconds for display only, as the device's `civil_now` is.
pub fn clock(now: f64, zone: i64, base: u8) -> Clock {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    let whole = libm::floor(now);
    let local = whole as i64 + ferros_tide::EAGLE_EPOCH_UNIX_SECS + zone;
    let (days, sod) = (local.div_euclid(86400), local.rem_euclid(86400));
    let secs = sod as f64 + (now - whole);
    let dayf = (secs * (1. / 86400.)) as f32;
    let (year, month, day) = ferros_faces::calendar::civil(days);
    // Months counted from 0, the weekday from Monday (day 0 of the civil count was a Thursday).
    let (m, wd) = (month - 1, (days + 3).rem_euclid(7) as usize);
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let dim = match m {
        1 => if leap { 29 } else { 28 },
        3 | 5 | 8 | 10 => 30,
        _ => 31,
    };
    let dozenal = base == 12;
    let mut date = String::new();
    if dozenal {
        date.push(char::from(0x10 + m as u8));
    } else {
        date.push_str(MONTHS[m as usize]);
    }
    date.push(' ');
    date.push_str(DAYS[wd]);
    let monthf = (m as f32 + ((day - 1) as f32 + dayf) / dim as f32) * (1. / 12.);
    let weekf = (wd as f32 + dayf) * (1. / 7.);
    let hours = if dozenal { dayf } else { dayf * 2. - libm::floorf(dayf * 2.) };
    let mut time = String::new();
    // How long the words stand, seconds: the dozenal hour's twelfth, a hex second, a decimal minute.
    let period = if dozenal {
        // The day in twelfths: the dozenal hour, then its twelfth unless it is zil (noon is Lun, not Lun:Zil).
        let u = (secs * (12. / 50.)) as i64;
        let d = [u / 1728, (u / 144) % 12];
        time.push(char::from(0x10 + d[0] as u8));
        if d[1] != 0 {
            time.push(':');
            time.push(char::from(0x10 + d[1] as u8));
        }
        600.
    } else if base == 16 {
        // The seconds since midnight in hex, linear.
        time = format!("{:X}", secs as i64);
        1.
    } else {
        // Twelve-hour h:mm, the hour without a leading zero, 12 at noon and midnight.
        let (hh, mm) = (sod / 3600, (sod / 60) % 60);
        time = format!("{}:{:02}", if hh % 12 == 0 { 12 } else { hh % 12 }, mm);
        60.
    };
    Clock { time, date, rings: [(monthf, 12), (weekf, 7), (hours, 12)], next: now + (period - secs % period) }
}

/// A layer the drawing lands in: `rows` rows of `w` pixels whose first row is screen row `y0`.
pub struct Layer {
    pub px: Vec<u64>,
    pub w: usize,
    pub y0: i64,
    pub rows: usize,
}

impl Layer {
    pub fn new(w: usize, y0: i64, rows: usize) -> Layer {
        Layer { px: vec![0; w * rows], w, y0, rows }
    }

    /// A screen pixel's place in the layer.
    /// WHY the tests: a disc's box and a glyph's edge come from the layout's float geometry and reach past the screen's sides and the layer's rows; an index from there would land in another row or past the buffer.
    #[inline]
    fn at(&self, x: i64, y: i64) -> Option<usize> {
        let j = y - self.y0;
        if x < 0 || x >= self.w as i64 || j < 0 || j >= self.rows as i64 {
            return None;
        }
        Some(j as usize * self.w + x as usize)
    }

    /// `src` (a straight colour with its α) under what is there at a screen pixel.
    #[inline]
    fn under(&mut self, x: i64, y: i64, src: u64) {
        if let Some(i) = self.at(x, y) {
            self.px[i] = self.px[i].under(src, BlendMode::Normal);
        }
    }
}

/// Lines of text stacked about (x, y) inside radius `r` (the stack `console_draw` and quick.rs `word` both make): a pitch each (`weight` of it a line), each line `size` of its pitch tall or as large as fits seven tenths of its own chord.
#[allow(clippy::too_many_arguments)]
fn stack(l: &mut Layer, glyphs: &mut Glyphs, lines: &[&str], weight: &dyn Fn(usize) -> f32, pitch: f32, size: f32, x: f32, y: f32, r: f32, ink: u64) {
    let total: f32 = (0..lines.len()).map(weight).sum();
    let mut top = y - pitch * total * 0.5;
    for (j, text) in lines.iter().enumerate() {
        let lh = pitch * weight(j);
        // The farther of the line's two edges from the centre: the longer of two lengths.
        let far = libm::fabsf(top - y).max(libm::fabsf(top + lh - y));
        // The callers' lines span at most 1.5 r about the centre, so a line's far edge is at most 0.75 r out and the root's argument stays positive.
        let chord = 2. * libm::sqrtf(r * r - far * far) * 0.7;
        let mut px = lh * size;
        let tw0 = glyphs.width(text, px);
        if tw0 > chord {
            px *= chord / tw0;
        }
        let tw = glyphs.width(text, px);
        let base = top + lh * 0.5 + px * 0.36;
        // The glyph's 16-bit coverage is the ink's α.
        glyphs.cover(text, x - tw * 0.5, base, px, (1., 0.), |gx, gy, a| l.under(gx, gy, ink | (a as u64) << 48));
        top += lh;
    }
}

/// A circle's vessel under what is drawn of it (the orb crate's `Vessel`, as `console_draw` and quick.rs `render` draw it): each channel of the fill a ring at its own depth from the edge, the body under them, by a table over the radius in sixteenths of a pixel.
fn vessel(l: &mut Layer, x: f32, y: f32, r: f32, fill: (f32, f32, f32)) {
    let fl = [fill.0, fill.1, fill.2].map(|v| {
        let c = v * (1. / 16384.);
        c * c
    });
    let v = orb::Vessel::new(fl, VESSEL_DEPTH, VESSEL_LAMBDA, VESSEL_SHARP, VESSEL_SEP, 0., 4.);
    let fs = 1. / r;
    const SUB: f32 = (1 << 4) as f32;
    let lut: Vec<(u64, u64)> = (0..((r + 2.) * SUB) as usize).map(|j| v.at(1. - (j as f32 + 0.5) * (1. / SUB) * fs, fs)).collect();
    let (x0, x1, y0, y1) = ((x - r - 1.) as i64, (x + r + 1.) as i64, (y - r - 1.) as i64, (y + r + 1.) as i64);
    for py in y0..=y1 {
        let dy = py as f32 + 0.5 - y;
        for px in x0..=x1 {
            let dx = px as f32 + 0.5 - x;
            // The box's corners lie past r + 2 (outside the circle, where the vessel is nothing): their entries are past the table's end.
            let Some(&(ring, body)) = lut.get((libm::sqrtf(dx * dx + dy * dy) * SUB) as usize) else { continue };
            if let Some(i) = l.at(px, py) {
                l.px[i] = l.px[i].under(ring, BlendMode::Normal).under(body, BlendMode::Normal);
            }
        }
    }
}

/// Each radio's flavour and each other circle's grey (display main.rs `flavour`, the ring colours).
fn flavour(what: Corner) -> (f32, f32, f32) {
    match what {
        Corner::Cellular => (13932., 6972., 0.),
        Corner::Wifi => (0., 10918., 7075.),
        Corner::Bluetooth => (0., 0., 16384.),
        Corner::Nfc => (8160., 0., 16384.),
        Corner::Gps => (6938., 10393., 0.),
        Corner::Usb => (16384., 0., 0.),
        _ => (LIT_GREY, LIT_GREY, LIT_GREY),
    }
}

/// The console (display main.rs `console_draw`): every top circle from empty, its words first, in front, then its vessel under them.
/// What a browser gives the display's rules to draw from:
/// - A radio's driver that runs and has no link is up and searching, its flavour one stop darker with its name; none is linked here, and none publishes a measure, so no numbers follow the name.
/// - A radio switched off (`off`, preference 15's bits) is the off grey a stop darker, its name in the light ink.
/// - GPS is lit while it is allowed and a person has attested, and draws no satellites while nothing claims it: the plain lit circle.
/// - USB is not connected and the battery's gauge has not answered: each the grey of a circle that does not run, USB's name and "batt".
/// - The clock is the real moment: the date over the time inside the calendar's rings.
pub fn console(l: &mut Layer, glyphs: &mut Glyphs, circles: &[(f32, f32, f32, Corner)], h: usize, off: u8, clock: &Clock) {
    l.px.fill(0);
    let stop = core::f32::consts::FRAC_1_SQRT_2;
    for &(x, y, r, what) in circles {
        if y >= h as f32 * 0.5 || matches!(what, Corner::Spare | Corner::Deck | Corner::Back) {
            continue;
        }
        let radio = radio_of(what);
        let switched_off = radio.is_some_and(|ri| ri < 5 && off >> ri & 1 != 0);
        let live = match what {
            Corner::Clock => true,
            Corner::Cellular | Corner::Wifi | Corner::Bluetooth | Corner::Nfc | Corner::Gps => !switched_off,
            _ => false,
        };
        // Up and searching (the driver's state 1): every radio but GPS, whose driver says no state while nothing claims it.
        let searching = live && radio.is_some() && what != Corner::Gps;
        let flav = flavour(what);
        let fill = if switched_off {
            (OFF_GREY * stop, OFF_GREY * stop, OFF_GREY * stop)
        } else if !live {
            (OFF_GREY, OFF_GREY, OFF_GREY)
        } else if searching {
            (flav.0 * stop, flav.1 * stop, flav.2 * stop)
        } else {
            flav
        };
        let ink = g2t_colour(if live { (LIVE_INK, LIVE_INK, LIVE_INK) } else { (LIGHT_INK, LIGHT_INK, LIGHT_INK) });
        let name = match what {
            Corner::Clock => clock.time.as_str(),
            // Searching, cellular has no technology to name yet ("cell"); off, its usual short name.
            Corner::Cellular if live => "cell",
            Corner::Cellular => "LTE",
            Corner::Wifi => "WiFi",
            Corner::Bluetooth => "BT",
            Corner::Nfc => "NFC",
            Corner::Gps => "GPS",
            Corner::Usb => "USB",
            _ => "batt",
        };
        if what == Corner::Clock {
            // The date over the time, inside the rings, the two lines alike: a pitch of half the text's radius, the glyphs a fifth larger than the pitch.
            let rt = r * CAL_TEXT;
            stack(l, glyphs, &[clock.date.as_str(), name], &|_| 1., rt * 0.5, 1.2, x, y, rt, ink);
            rings(l, x, y, r * (1. - 2. * VESSEL_DEPTH), &clock.rings, ink);
        } else {
            stack(l, glyphs, &[name], &|_| 1., r * 0.66, 0.9, x, y, r, ink);
        }
        vessel(l, x, y, r, fill);
    }
}

/// The calendar's rings behind the clock's text (`console_draw`): outermost the year's months, then the week, then the day or the twelve hours, each a sweep from twelve o'clock to where it stands, lighter than the rest of its ring, with a tick at each of its divisions in front; every edge the C∞ step across a pixel's width.
fn rings(l: &mut Layer, x: f32, y: f32, ri: f32, cal: &[(f32, u32); 3], ink: u64) {
    let tau = core::f32::consts::TAU;
    let (x0, x1, y0, y1) = ((x - ri) as i64, (x + ri) as i64 + 1, (y - ri) as i64, (y + ri) as i64 + 1);
    for py in y0..=y1 {
        for px in x0..=x1 {
            let (dx, dy) = (px as f32 + 0.5 - x, py as f32 + 0.5 - y);
            let d = libm::sqrtf(dx * dx + dy * dy);
            // The turn's fraction clockwise from twelve o'clock, 0 to 1.
            let a = libm::atan2f(dx, -dy);
            let f = if a < 0. { a + tau } else { a } * (1. / tau);
            for (k, &(frac, ticks)) in cal.iter().enumerate() {
                let (r1, r0) = (ri * CAL_RINGS[k].0, ri * CAL_RINGS[k].1);
                let band = bump_step(r1 - d + 0.5) * bump_step(d - r0 + 0.5);
                if band <= 0. {
                    continue;
                }
                let swept = bump_step(f * tau * d + 0.5) * bump_step((frac - f) * tau * d + 0.5);
                let g = f * ticks as f32;
                // The arc length to the nearest division: the display's own, its nearest whole division by `roundf`.
                let off = libm::fabsf(g - libm::roundf(g)) * (tau / ticks as f32) * d;
                let tick = bump_step(1. - off);
                let level = CAL_SWEPT * swept + CAL_REST * (1. - swept);
                l.under(px, py, ink | alpha(band * tick));
                l.under(px, py, ink | alpha(band * level));
            }
        }
    }
}

/// A ring about (x, y) inside inner radius `ri`, `share` of it lit clockwise from twelve o'clock (display quick.rs `ring`): the band's edges and the lit arc's two ends each the C∞ step across a pixel.
fn ring(l: &mut Layer, x: f32, y: f32, ri: f32, share: f32, ink: u64) {
    let tau = core::f32::consts::TAU;
    let (r1, r0) = (ri * RING_BAND.0, ri * RING_BAND.1);
    let (x0, x1, y0, y1) = ((x - r1 - 1.) as i64, (x + r1) as i64 + 1, (y - r1 - 1.) as i64, (y + r1) as i64 + 1);
    for py in y0..=y1 {
        for px in x0..=x1 {
            let (dx, dy) = (px as f32 + 0.5 - x, py as f32 + 0.5 - y);
            let d = libm::sqrtf(dx * dx + dy * dy);
            let band = bump_step(r1 - d + 0.5) * bump_step(d - r0 + 0.5);
            if band <= 0. {
                continue;
            }
            let a = libm::atan2f(dx, -dy);
            let f = if a < 0. { a + tau } else { a } * (1. / tau);
            let lit = bump_step(f * tau * d + 0.5) * bump_step((share - f) * tau * d + 0.5);
            l.under(px, py, ink | alpha(band * (CAL_SWEPT * lit + CAL_REST * (1. - lit))));
        }
    }
}

/// The quick row's circles, left to right (display quick.rs `Item`).
pub const RADIOS_OFF: usize = 0;
pub const SOUND: usize = 1;
pub const BRIGHTNESS: usize = 2;
pub const PERMISSIONS: usize = 3;
pub const TORCH: usize = 4;
pub const DND: usize = 5;
pub const SCREENCAP: usize = 6;

/// What the quick row draws from (display quick.rs `look`'s inputs): the settings, the circle a pointer holds, and the rings' shares while a pointer turns them.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct QuickLook {
    pub radios_off: u8,
    pub sound: u8,
    pub brightness: u8,
    pub torch: u8,
    pub dnd: bool,
    pub held: Option<usize>,
    pub bright_arc: Option<f32>,
    pub torch_arc: Option<f32>,
}

/// The quick row at rest, open (display quick.rs `look` and `render`): each circle from empty, its ring, its word, then its vessel under them.
/// - Lit while what it switches is on; vibrate a stop darker; the live ink's light under a pointer.
/// - The brightness ring's lit share is 1 at the brightest (preference 3 counts down from it); the torch's its level.
/// - The permissions circle is the grey of nothing in use, and carries no pattern: the display draws the privacy indicators small in it (indicators.rs `pattern`), which is not restated here, and no right is in use in a browser.
pub fn quick(l: &mut Layer, glyphs: &mut Glyphs, row: &[(f32, f32, f32); QUICK_N], s: &QuickLook) {
    l.px.fill(0);
    let stop = core::f32::consts::FRAC_1_SQRT_2;
    for (k, &(x, y, r)) in row.iter().enumerate() {
        let (on, grey) = match k {
            BRIGHTNESS => (true, LIT_GREY),
            TORCH => if s.torch == 0 { (false, OFF_GREY) } else { (true, LIT_GREY) },
            RADIOS_OFF => if s.radios_off & 0x1F == 0x1F { (true, LIT_GREY) } else { (false, OFF_GREY) },
            SOUND => match s.sound {
                0 => (true, LIT_GREY),
                1 => (true, LIT_GREY * stop),
                _ => (false, OFF_GREY),
            },
            DND => if s.dnd { (true, LIT_GREY) } else { (false, OFF_GREY) },
            _ => (false, OFF_GREY),
        };
        let grey = if s.held == Some(k) { LIVE_INK } else { grey };
        let share = match k {
            BRIGHTNESS => Some(s.bright_arc.unwrap_or(1. - s.brightness as f32 * (1. / 255.))),
            TORCH => Some(s.torch_arc.unwrap_or(s.torch as f32 * (1. / 255.))),
            _ => None,
        };
        let ink = g2t_colour(if on { (LIVE_INK, LIVE_INK, LIVE_INK) } else { (LIGHT_INK, LIGHT_INK, LIGHT_INK) });
        if let Some(share) = share {
            ring(l, x, y, r * (1. - 2. * VESSEL_DEPTH), share, ink);
        }
        if k != PERMISSIONS {
            let m = match k {
                BRIGHTNESS => Msg::Brightness,
                TORCH => Msg::Torch,
                RADIOS_OFF => Msg::RadiosOff,
                SOUND => match s.sound {
                    0 => Msg::SoundOn,
                    1 => Msg::Vibrate,
                    _ => Msg::Silent,
                },
                DND => Msg::DoNotDisturb,
                _ => Msg::Screencap,
            };
            // A word a line, at most four: every language's words for these are three words or fewer (quick.rs `word`).
            let text = ferros_lang::text(Lang::En, m);
            let mut lines = [""; 4];
            let mut nl = 0;
            for w in text.split(' ').filter(|w| !w.is_empty()) {
                // WHY the test: the fifth word of a phrase longer than any here has no line; it is left out, as the display leaves it.
                if nl < lines.len() {
                    lines[nl] = w;
                    nl += 1;
                }
            }
            let rw = r * if share.is_some() { RING_INNER } else { 1. };
            let pitch = rw * if nl == 1 { 0.5 } else { 1.2 / nl as f32 };
            stack(l, glyphs, &lines[..nl], &|_| 1., pitch, 0.9, x, y, rw, ink);
        }
        vessel(l, x, y, r, (grey, grey, grey));
    }
}

/// The helm (display main.rs `helm_draw`), the bottom rows from empty: Deck's ring and Back's arrow, each stroke 2 pixels wide and lit toward white by its button's level; the dark glow under each mark; then each button's whole wedge, the rows outside the app's circle at an eighth of opacity, black at rest and white by the level.
/// `level` is (deck, back), 0 to 1. No note rides the Deck button here (nothing waits in a demo's deck), and no drop target puts the marks away.
pub fn helm(l: &mut Layer, p: &Panel, circles: &[(f32, f32, f32, Corner)], level: [f32; 2]) {
    l.px.fill(0);
    let ink = g2t_colour((LIT_GREY, LIT_GREY, LIT_GREY));
    // A stroke 2 pixels wide: covered whole within 1 pixel of its centre line, the step across the 2 pixels beyond.
    const HALF: f32 = 1.;
    let stroke = |d: f32| bump_step((HALF + 1. - d) * 0.5);
    for &(x, y, r, what) in circles {
        let back = match what {
            Corner::Deck => false,
            Corner::Back => true,
            _ => continue,
        };
        let lvl = level[back as usize];
        let v = LIT_GREY + 7000. * lvl;
        let mark = if lvl > 0. { g2t_colour((v, v, v)) } else { ink };
        // The distance from a point to the mark's centre line.
        let dist = |px: f32, py: f32| -> f32 {
            if !back {
                // The ring's centre line one half-stroke inside the radius, so its outer edge is the tangent circle.
                return libm::fabsf(libm::sqrtf((px - x) * (px - x) + (py - y) * (py - y)) - (r - HALF));
            }
            // The arrow: a shaft across 1.2 r, its tip on the left, and two heads 0.5 r long at 45° back from the tip.
            let seg = |ax: f32, ay: f32, bx: f32, by: f32| {
                let (vx, vy, wx, wy) = (bx - ax, by - ay, px - ax, py - ay);
                let t = (vx * wx + vy * wy) / (vx * vx + vy * vy);
                // The nearest point of the segment: the projection's parameter held to the segment's own ends (the segment's definition).
                let t = if t < 0. { 0. } else if t > 1. { 1. } else { t };
                let (dx, dy) = (wx - vx * t, wy - vy * t);
                libm::sqrtf(dx * dx + dy * dy)
            };
            let (tip, tail, head) = (x - 0.6 * r, x + 0.6 * r, 0.5 * r * core::f32::consts::FRAC_1_SQRT_2);
            // The nearest of the arrow's three strokes: a distance to a shape is the least to its parts.
            seg(tip, y, tail, y).min(seg(tip, y, tip + head, y - head)).min(seg(tip, y, tip + head, y + head))
        };
        let (x0, x1, y0, y1) = ((x - r - 2.) as i64, (x + r + 2.) as i64, (y - r - 2.) as i64, (y + r + 2.) as i64);
        for py in y0..=y1 {
            for px in x0..=x1 {
                let cov = stroke(dist(px as f32 + 0.5, py as f32 + 0.5));
                if cov > 0. {
                    l.under(px, py, mark | alpha(cov));
                }
            }
        }
        // The mark's dark glow: a layer of black at its own α under the mark, `peak` hugging the stroke and nothing `reach` past it, falling off in log distance, on the C∞ step.
        let reach = r * (1. / (1 << 2) as f32);
        let (d0, peak) = (HALF + 1., 1. - 1. / (1 << 2) as f32);
        let octaves = libm::log2f(1. + (reach / d0) * (reach / d0));
        let black = g2t_colour((0., 0., 0.));
        let (x0, x1, y0, y1) = ((x - r - reach - 2.) as i64, (x + r + reach + 2.) as i64, (y - r - reach - 2.) as i64, (y + r + reach + 2.) as i64);
        for py in y0..=y1 {
            for px in x0..=x1 {
                let q = dist(px as f32 + 0.5, py as f32 + 0.5) / d0;
                let a = peak * bump_step(1. - libm::log2f(1. + q * q) / octaves);
                if a > 0. {
                    l.under(px, py, black | alpha(a));
                }
            }
        }
    }
    // Each button's whole wedge, behind the marks: the left half Back's and the right half Deck's, its edge along the circle a pixel wide.
    let shade = |v: f32| g2t_colour((16384. * v, 16384. * v, 16384. * v));
    let wedge = [shade(level[0]), shade(level[1])];
    let (ccx, ccy, cr) = p.circle();
    for row in 0..l.rows {
        let fy = (l.y0 + row as i64) as f32 + 0.5;
        for px in 0..l.w {
            let fx = px as f32 + 0.5;
            let side = (fx < p.w as f32 * 0.5) as usize;
            let out = bump_step((libm::sqrtf((fx - ccx) * (fx - ccx) + (fy - ccy) * (fy - ccy)) - cr) * 0.5 + 0.5);
            if out > 0. {
                let i = row * l.w + px;
                l.px[i] = l.px[i].under(wedge[side] | alpha(out * (1. / (1 << 3) as f32)), BlendMode::Normal);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::layout::GlassOutline;

    /// The trim on husky's own size: opaque outside the glass's outline, clear inside it, opaque over the camera hole, and the top-left corner cut deeper than the top-right.
    #[test]
    fn the_trim_masks_outside_the_outline_and_the_hole() {
        let p = Panel::new(1344, 2992);
        let (t, o) = (trim(&p), GlassOutline::new(&p));
        let at = |x: usize, y: usize| t[y * p.w + x];
        for y in (0..p.h).step_by(7) {
            for x in (0..p.w).step_by(5) {
                let d = o.dist(x as f32 + 0.5, y as f32 + 0.5);
                let (hx, hy, hr) = p.hole;
                let hole = libm::sqrtf((x as f32 + 0.5 - hx) * (x as f32 + 0.5 - hx) + (y as f32 + 0.5 - hy) * (y as f32 + 0.5 - hy)) - hr;
                if d < -1.5 || hole < -1. {
                    assert_eq!(at(x, y), 0xFFFF, "({x}, {y}) is {d} outside the glass and not masked");
                } else if d > 2.5 && hole > 1. {
                    assert_eq!(at(x, y), 0, "({x}, {y}) is {d} inside the glass and masked");
                }
            }
        }
        // The hairline: the outermost pixel of each straight edge.
        assert_eq!(at(p.w / 2, 0), 0xFFFF);
        assert_eq!(at(0, p.h / 2), 0xFFFF);
        assert_eq!(at(p.w / 2, 1), 0);
        // The 2:1: along each top corner's diagonal, the big corner (top left) is masked further in than the small one (top right).
        let cut = |left: bool| (0..400).find(|&i| at(if left { i } else { p.w - 1 - i }, i) < 0x8000).unwrap();
        assert!(cut(true) > cut(false) + 4, "top left cuts {} and top right {}", cut(true), cut(false));
    }

    /// The clock's words in each base at one moment: 2026-12-16 15:07:30 in a zone eight hours west.
    #[test]
    fn the_clock_reads_the_moment() {
        let now = ferros_tide::eagle_from_unix(1_797_462_450);
        let c = clock(now, -8 * 3600, 10);
        assert_eq!((c.time.as_str(), c.date.as_str()), ("3:07", "Dec Wed"));
        assert_eq!(c.next - now, 30.);
        let c = clock(now, -8 * 3600, 12);
        // 15:07:30 is 54450 s: 13068 units of 50/12 s, the dozenal hour 7 and its twelfth 6.
        assert_eq!(c.time, "\u{17}:\u{16}");
        assert_eq!(c.date, "\u{1B} Wed");
        let c = clock(now, -8 * 3600, 16);
        assert_eq!(c.time, "D4B2");
    }
}
