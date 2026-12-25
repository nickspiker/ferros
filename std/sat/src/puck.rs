//! The puck: while its circle is on the glass and a place is kept, the scan's cells around that place fetched (the library's `gather`: the bird and the face from the place, the face's list, each cell by its hash and checked), painted once upright at a pixel a texel, then turned and sized into the square at every change of the circle's view (the library's `turned`), so a pinch or a turn fetches and walks nothing.
//! The place is the kept one every place-bound puck shares the rule of (ferros_puck `rt::place`): a fix only when the person granted GPS, cut to its coarse cell before it is kept; the view is centred on that cell's middle, and nothing finer leaves the process. Nothing of the place is ever said on the console.
//! What it asks the source for names the bird, the face (one of twenty) and cells of some hundreds of km: the source learns the region, never the place.
//! It asks again only while shown: when the next scan is due (a scan every ten minutes; `AGAIN_S`), paying one list when the scan is still the one held, and after a failure (`RETRY_S`: nothing rings when the network comes back).
//! The source is the build's (`FERROS_SAT_SOURCE`, `http://host[:port]`): no address is the puck's own until the owner names one, and a build without one says so on the console.
//! Until it has a picture it shows nothing, so its circle keeps the icon its capsule was signed with (owner, 2026-12-24: "icon if nothing has rendered on the puck yet, no text, no grey"): no source, no place yet and a source that does not answer are said on the console only.
//! Words go on its face in two cases: no satellite sees the place (owner, 2026-12-19: an out-of-coverage message), and a picture already shown is for a place left behind while the source does not answer.

use crate::net::Net;
use ferros_puck::rt::{self, Link};
use ferros_puck::{square, theme, Colour, Writer, LIST_MAX, ONE};
use ferros_rt::tcp::Ip;
use ferros_sat::{gather, pixel, source, turned, Gathered, Refused, View};
use std::sync::Arc;

/// Its circle (`puck`), its place (`gps`), the network (`udp`): its wants in the order its capsule declares them (tools/sat-kist.sh).
const S_PUCK: u64 = ferros_sys::kist::asked(0);
const S_GPS: u64 = ferros_sys::kist::asked(1);
const S_UDP: u64 = ferros_sys::kist::asked(2);

/// The square's side on the ground: 2^10 km, the weather a day brings. One knob.
const SPAN_KM: f64 = (1 << 10) as f64;
/// How long after a fetch the next scan is asked for: 2^9 s, inside the ten minutes between GOES's full discs.
const AGAIN_S: u64 = 1 << 9;
/// How long after a failed fetch the next is tried: 2^8 s, the weather puck's.
const RETRY_S: u64 = 1 << 8;
/// Where the lists and the cells are, when the build names it.
const SOURCE: Option<&str> = option_env!("FERROS_SAT_SOURCE");

/// What is held of the last fetch: the place it was for, what was gathered, and its picture upright, `m` a side.
struct Held {
    at: (f64, f64),
    g: Gathered,
    m: usize,
    picture: Vec<u64>,
}

pub fn main() {
    std::panic::set_hook(Box::new(|info| {
        let at = info.location().map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column())).unwrap_or_default();
        println!("sat: PANIC at {at}: {info}");
    }));
    println!("sat: the satellite puck {} on ferros, {}", env!("CARGO_PKG_VERSION"), if SOURCE.is_some() { "its source named by the build" } else { "built with no source" });
    // A std process's grants page is the arc's start: offset 0.
    let link = Link { grants: 0, slot: S_PUCK, square: ferros_sys::kist::SURFACE };
    rt::watch(link, false);
    rt::place::start(0, ferros_sys::cap(0, ferros_sys::kist::DOMAIN), Some(S_GPS));
    let Some(mut glyphs) = ferros_glyphs::Glyphs::with_arena(ferros_glyphs::FONT, 1 << 16) else {
        println!("sat: ferros's face does not load");
        return;
    };
    mahere_engine::plain_http::set_dial(Arc::new(Net(Ip::at(S_UDP))));
    let mut held: Option<Held> = None;
    // The counter tick before which nothing is fetched again (a fetch's `AGAIN_S` or a failure's `RETRY_S`), and what the face says in place of a picture.
    let mut not_before = 0u64;
    let mut says: Option<[&str; 2]> = None;
    // Whether the last fetch came back with nothing: a size that wants another depth then waits for `not_before` like any other ask.
    let mut refused = false;
    // Whether a square has ever been shown: until one is, the circle is the capsule's icon and stays so.
    let mut shown = false;
    // The place the last fetch was tried for: another place is asked for at once, whatever the last answer was.
    let mut tried: Option<(f64, f64)> = None;
    // The view last drawn, and whether what it shows has changed since.
    let (mut drawn, mut dirty) = (None, true);
    // What the console was last told of the puck's state (on the glass, a place kept): said again only when it changes, and never where the place is.
    let mut told: Option<(bool, bool)> = None;
    loop {
        let seen = rt::bell();
        let v = rt::view();
        let state = (v.shown && v.d != 0, rt::place::current().is_some());
        if told != Some(state) {
            told = Some(state);
            println!("sat: {}, {}", if state.0 { format!("its circle on the glass at A#{} pixels", v.d) } else { "its circle not on the glass".into() }, if state.1 { "a place kept" } else { "no place kept" });
        }
        if !v.shown || v.d == 0 {
            // Off the glass it fetches and draws nothing; the next view rings.
            rt::wait_ticks(seen, u64::MAX);
            continue;
        }
        let place = rt::place::current().map(|(cell, _)| cell.centre());
        let now = ferros_sys::now();
        let before = (held.is_some(), says);
        // What the wait below is held to: the next fetch's tick when there is something to fetch, else nothing but the bell.
        let mut wake = u64::MAX;
        match (SOURCE, place) {
            // Nothing to fetch and nothing new to say: what is on the circle stays, the icon if nothing was ever shown.
            (None, _) | (_, None) => {}
            (Some(base), Some((lat, lon))) => {
                let view = View { lat, lon, km: SPAN_KM };
                let d = v.d as usize;
                // Held for this place at the depth this size wants: the same scan costs one list.
                let fits = held.as_ref().is_some_and(|h| h.at == (lat, lon) && view.depth(d, h.g.deepest) == h.g.depth);
                if now >= not_before || tried != Some((lat, lon)) || (!fits && !refused) {
                    tried = Some((lat, lon));
                    let began = std::time::Instant::now();
                    let (mut asked, mut bytes) = (0usize, 0usize);
                    let mut get = source(base);
                    let got = gather(&view, d, held.as_ref().filter(|_| fits).map(|h| &h.g.start), |path| {
                        let b = get(path);
                        asked += 1;
                        bytes += b.as_ref().map_or(0, Vec::len);
                        b
                    });
                    not_before = ferros_sys::now() + AGAIN_S * ferros_sys::freq();
                    match got {
                        Ok(g) => {
                            let fetched = began.elapsed().as_millis();
                            let m = view.full(g.depth);
                            let theme = rt::theme();
                            let plane = square::solid(theme[theme::PLANE as usize] & 0xFF_FFFF);
                            // A pixel no cell has a value for is the theme's plane, as behind every puck's face.
                            let picture: Vec<u64> = view.paint(m, g.depth, &g.cells).into_iter().map(|l| l.map_or(plane, pixel)).collect();
                            println!("sat: GOES-{} at depth A#{}: A#{} of A#{} cells, A#{} fetches, A#{} bytes in A#{} ms; painted A#{} a side in A#{} ms", g.bird.number, g.depth, g.wanted - g.failed, g.wanted, asked, bytes, fetched, m, began.elapsed().as_millis() - fetched);
                            held = Some(Held { at: (lat, lon), g, m, picture });
                            says = None;
                            refused = false;
                            dirty = true;
                        }
                        Err(Refused::Same) => println!("sat: the scan held is still the newest (A#{} ms)", began.elapsed().as_millis()),
                        Err(Refused::OutOfCoverage) => {
                            // No bird will see the place later either: nothing to ask again until the place changes, which rings.
                            not_before = u64::MAX;
                            refused = true;
                            held = None;
                            says = Some(["no satellite", "sees this place"]);
                        }
                        Err(Refused::NoList) => {
                            println!("sat: no list (A#{} fetches in A#{} ms); again in A#{} s", asked, began.elapsed().as_millis(), RETRY_S);
                            not_before = ferros_sys::now() + RETRY_S * ferros_sys::freq();
                            refused = true;
                            // A picture held for this place stays up, whatever depth this size wants.
                            // One for another place goes, and the face says why only where a square was shown before: over the icon nothing is written.
                            if held.as_ref().is_some_and(|h| h.at != (lat, lon)) {
                                held = None;
                            }
                            says = (held.is_none() && shown).then_some(["no picture", "the source did not answer"]);
                        }
                    }
                }
                wake = not_before;
            }
        }
        // What the face says changed, or a picture went: drawn again.
        dirty |= before != (held.is_some(), says);
        // The view as it is now: a fetch takes seconds and the circle may have moved.
        let v = rt::view();
        if dirty || drawn != Some(v) {
            let status = match (&held, says) {
                (Some(h), _) => rt::show_with(link, &v, |px, n, turn| turned(&h.picture, h.m, px, n, turn)),
                (None, Some(lines)) => {
                    let mut buf = [0u8; LIST_MAX];
                    let mut w = Writer::new(&mut buf);
                    let size = (ONE >> 3) as u16;
                    let ink = [Colour::theme(theme::TEXT), Colour::theme(theme::TEXT2)];
                    // Two lines about the middle, the second smaller under the first; too long for a list cannot happen with two short lines, and would only leave one out.
                    let _ = w.text(0, -(size as i16), size, ink[0], lines[0]);
                    let _ = w.text(0, size as i16, size - (size >> 2), ink[1], lines[1]);
                    rt::show(link, &v, w.bytes(), &rt::theme(), &mut glyphs)
                }
                (None, None) => None,
            };
            if let Some(status) = status {
                if status != 0 {
                    println!("sat: the display answered its square with status A#{status}");
                }
                drawn = Some(v);
                dirty = false;
                shown = true;
            }
        }
        // Until the view changes, the place does, or the next fetch is due.
        rt::wait_ticks(seen, wake);
    }
}
