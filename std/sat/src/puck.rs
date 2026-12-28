//! The puck: while its circle is on the glass and a place is kept, the newest scan's cells around that place fetched (the library's `gather`: the bird and the face from the place, the face's spans, each cell's newest block by its hash and checked), painted once upright at a pixel a texel, then turned and sized into the square at every change of the circle's view (the library's `turned`), so a pinch or a turn fetches and walks nothing.
//! The view is the widest the bird's disc holds well (ten degrees inside its limb) with the place in the middle (the library's `widest`; owner, 2026-12-26: "as zoomed out as we can get whilist keeping me center and not going off the disk edge").
//! A tap goes to the next of the scan's three pictures (the library's `Picture`: daylight, the emitted glow, the crossover; owner, 2026-12-26: "a tap to cycle thru the three views of my location"). Which one is shown is kept in the puck's own domain, and each picture fetched stays held while the puck runs, so going round costs a fetch only the first time.
//! The place is the kept one every place-bound puck shares the rule of (ferros_puck `rt::place`): a fix only when the person granted GPS, cut to its coarse cell before it is kept; the view is centred on that cell's middle, and nothing finer leaves the process. Nothing of the place is ever said on the console, and so neither the view's width nor its depth, which follow from the place.
//! What it asks the source for names the bird, the face (one of twenty), the picture and cells of hundreds of km: the source learns the region, never the place.
//! It asks again only while shown: when the next scan is due (a scan every ten minutes; `AGAIN_S`), paying one spans document when the scan is still the one held, and after a failure (`RETRY_S`, or at once when the circle comes back onto the glass: nothing rings when the network comes back).
//! The source is the build's (`FERROS_SAT_SOURCE`, `http://host[:port]`): no address is the puck's own until the owner names one, and a build without one says so on the console.
//! Its place and the network are asked for at the person's tap on its circle while it lacks them (docs/KISTS.md "Asking at use"; owner, 2026-12-26: "Both"): that tap asks and goes no picture on, and a yes reaches the running puck on its rights' bell.
//! While a tap's picture is fetched the one on the glass stays up under the deck's loading pie (ferros_glow `pie`, `look`; owner, 2026-12-26: "no text, whatever makes sense for the pie load"): the share of its cells asked for is swept from the top in colour, the rest wears the not-loaded look. A newer scan of the picture shown is fetched with no pie.
//! Until it has a picture it shows nothing, so its circle keeps the icon its capsule was signed with (owner, 2026-12-24: "icon if nothing has rendered on the puck yet, no text, no grey"): no source, no place yet and a source that does not answer are said on the console only.
//! Words go on its face in two cases: no satellite sees the place (owner, 2026-12-19: an out-of-coverage message), and a picture already shown is for a place left behind while the source does not answer.
//! While its circle is large it plays the day (owner, 2026-12-26: "a real 60fps loop"): a thread fetches the day of the picture shown from its newest span back (the library's `Blocks`, `gather_span`: each cell's two hours one AV1 block), each scan held as a frame of its cells' bytes, and the circle shows what is held oldest to newest and round again, 60 scans a second, stepped by the frames the deck shows (`Reel`, `Play`; docs/PUCKS.md "The day's loop").

use crate::net::Net;
use ferros_puck::rt::{self, Link};
use ferros_puck::{call, square, theme, Colour, Writer, LIST_MAX, ONE};
use ferros_rt::tcp::Ip;
use ferros_sat::{gather, gather_span, pixel, source, turned, widest, Blocks, Frame, Gathered, Picture, Refused};
use vsf::{VsfSection, VsfType};
use std::sync::{Arc, Condvar, Mutex};

/// Its circle (`puck`), its place (`gps`), the network (`udp`): its wants in the order its capsule declares them (tools/sat-kist.sh).
const S_PUCK: u64 = ferros_sys::kist::asked(0);
const S_GPS: u64 = ferros_sys::kist::asked(1);
const S_UDP: u64 = ferros_sys::kist::asked(2);

/// The codes of `gps` and `udp` in ferros_kist::RIGHTS, what an ask names.
const RIGHT_GPS: u64 = 6;
const RIGHT_UDP: u64 = 7;
/// The word the kernel rings at every end of a question of this puck's and at every slot filled while it runs (`ferros_sys::BELL_RIGHTS`).
static RIGHTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Whether the want in `slot` is given: an empty slot's token is 32 zero bytes.
fn given(slot: u64) -> bool {
    let token = ferros_sys::cap(0, slot);
    (0..32).any(|i| ferros_sys::arc_u8(token + i) != 0)
}

/// Ask the person for a right at their tap (docs/KISTS.md "Asking at use"), and say what came of the call; the answer comes on the rights' bell.
fn ask(right: u64, name: &str) {
    match ferros_sys::claim::ask(right) {
        Some(true) => println!("sat: asked for {name} at the person's tap"),
        Some(false) => println!("sat: holds {name} already, nothing asked"),
        None => println!("sat: the kernel took no ask for {name}"),
    }
}

/// `picture` turned into the square `px` (`n` a side) as `turned` draws it, then worn as a loading circle: where the sweep of `share` of a turn (from the picture's own top, clockwise) has not passed, the not-loaded look.
/// A pixel is α and darkness (ferros_sat `pixel`), so the look and the mix are the darkness ones (`not_loaded_darkness`, `assemble_darkness`); a pixel of no α is left nothing.
fn loading(look: &ferros_glow::look::Tables, picture: &[u64], m: usize, px: &mut [u64], n: usize, turn: (f32, f32), share: f32) {
    turned(picture, m, px, n, turn);
    let (c, s) = turn;
    let half = n as f32 * 0.5;
    for y in 0..n {
        for x in 0..n {
            let p = px[y * n + x];
            let alpha = (p >> 48) as u16;
            if alpha == 0 {
                continue;
            }
            // The pixel's place in the picture's own frame: the turn undone.
            let (sx, sy) = (x as f32 + 0.5 - half, y as f32 + 0.5 - half);
            let (u, v) = (c * sx + s * sy, c * sy - s * sx);
            let swept = ferros_glow::pie::cover(u, v, [share; 3]);
            let d = [(p >> 32) as u16, (p >> 16) as u16, p as u16];
            let d = ferros_glow::look::assemble_darkness(d, look.not_loaded_darkness(alpha, d), swept);
            px[y * n + x] = (alpha as u64) << 48 | (d[0] as u64) << 32 | (d[1] as u64) << 16 | d[2] as u64;
        }
    }
}

/// How long after a fetch the next scan is asked for: 2^9 s, inside the ten minutes between GOES's full discs.
const AGAIN_S: u64 = 1 << 9;
/// How long after a failed fetch the next is tried: 2^8 s, the weather puck's.
const RETRY_S: u64 = 1 << 8;
/// Where the spans and the blocks are, when the build names it.
const SOURCE: Option<&str> = option_env!("FERROS_SAT_SOURCE");

/// What is held of the last fetch: the place it was for, what was gathered, and its picture upright, `m` a side.
struct Held {
    at: (f64, f64),
    g: Gathered,
    m: usize,
    picture: Vec<u64>,
}

/// What is held and known of one picture: its last fetch, the counter tick before which it is not fetched again (a fetch's `AGAIN_S` or a failure's `RETRY_S`), whether its last fetch came back with nothing (a size that wants another depth then waits for `not_before` like any other ask), the place its last fetch was tried for (another place is asked for at once, whatever the last answer was), and what the face says in its place.
#[derive(Default)]
struct Per {
    held: Option<Held>,
    not_before: u64,
    refused: bool,
    tried: Option<(f64, f64)>,
    says: Option<[&'static str; 2]>,
}

/// The domain key the shown picture is kept under.
const KEY: &[u8] = b"picture";

/// Keep which picture is shown in the puck's own domain, stamped now (nothing where the clock is not yet read).
fn keep(domain: u64, picture: Picture) -> bool {
    let mut s = VsfSection::new("satellite");
    s.add_field("picture", VsfType::u(picture as usize, false));
    vsf::VsfBuilder::new().creation_time_oscillations(rt::eagle_now().unwrap_or(0)).provenance_only().add_section_direct(s).build().is_ok_and(|d| ferros_sys::store_set(domain, KEY, &d))
}

/// The picture kept, if one is and its document is whole and names one of the three.
fn kept(domain: u64) -> Option<Picture> {
    let mut b = [0u8; 1 << 10];
    let n = ferros_sys::store_get(domain, KEY, &mut b)?;
    // WHY: the document is under 2^8 bytes; a longer value is none of this puck's, and the slice below would be past the buffer.
    if n > b.len() {
        return None;
    }
    let doc = &b[..n];
    vsf::verification::is_original(doc).ok()?;
    let fields = mahere_tiles::section_fields(doc, "satellite")?;
    match fields.get("picture")?.first()? {
        VsfType::u(v, _) => Picture::from_number(*v),
        VsfType::u3(v) => Picture::from_number(*v as usize),
        _ => None,
    }
}

/// The day's scans of one picture about one place, as frames (the library's `Frame`), oldest first: what the circle plays while it is large (owner, 2026-12-26: "we load 24h of images every 10 min so we can loop it at 60fps", and "let's see it on the Husky with a real 60fps loop").
/// `of` is what the loop below wants loaded (the picture, the place, the depth its still was drawn at and the side the depth was picked for) and `job` counts each change of it; the loader works for the job it took and drops what it holds when the job has moved on.
struct Reel {
    job: u64,
    of: Option<(Picture, (f64, f64), u8, usize)>,
    /// Each frame with its scan's start, Eagle seconds, in that order.
    frames: Vec<(f64, Arc<Frame>)>,
}

static REEL: Mutex<Reel> = Mutex::new(Reel { job: 0, of: None, frames: Vec::new() });
/// Woken when `REEL.job` moves.
static REEL_JOB: Condvar = Condvar::new();

/// The scans a second the loop plays (the owner's, of the host's clip at 60: "I think that's the right fps too").
const LOOP_HZ: u64 = 60;

/// The loader's thread: for each job, the day's spans from the newest back, each span's blocks fetched by their hashes and decoded (the library's `gather_span`), its scans cut to frames and put in the reel, the loop rung for each span.
/// A day the source does not hold leaves the reel empty, and the circle stays on its still.
fn loader(base: &'static str) {
    let mut done = 0;
    loop {
        let (job, picture, (lat, lon), depth, d) = {
            let mut reel = REEL.lock().unwrap();
            loop {
                match reel.of {
                    Some((picture, at, depth, d)) if reel.job != done => break (reel.job, picture, at, depth, d),
                    _ => reel = REEL_JOB.wait(reel).unwrap(),
                }
            }
        };
        done = job;
        let began = std::time::Instant::now();
        let mut get = source(base);
        let Some((view, mut blocks)) = widest(lat, lon).and_then(|v| Some((v, Blocks::of(&v, picture)?))) else { continue };
        let starts = blocks.starts(&view, &mut get);
        println!("sat: the day of the {picture:?} picture: A#{} spans named", starts.len());
        // Which texel is under each pixel, the same for every scan: worked out at the first one.
        let mut map = None;
        let (mut held, mut failed, mut bytes, mut cut_ms) = (0usize, 0usize, 0usize, 0u128);
        for start in starts.iter().rev() {
            if REEL.lock().unwrap().job != job {
                break;
            }
            let got = gather_span(&view, d, start, &mut blocks, |path| {
                let b = get(path);
                bytes += b.as_ref().map_or(0, Vec::len);
                b
            }, |_, _| {});
            // A span at another depth than the still's would not lie pixel on pixel with the others, and one short of a block would show a hole: left out.
            let Some(g) = got.ok().filter(|g| g.depth == depth && g.failed == 0) else {
                failed += 1;
                continue;
            };
            let cut = std::time::Instant::now();
            let map = map.get_or_insert_with(|| view.map(depth));
            let frames: Vec<(f64, Arc<Frame>)> = g.scans.iter().map(|(start, cells)| (vsf::EagleTime::new_from_vsf(start.clone()).to_seconds_f64(), Arc::new(map.frame(cells)))).collect();
            cut_ms += cut.elapsed().as_millis();
            let mut reel = REEL.lock().unwrap();
            if reel.job != job {
                break;
            }
            held += frames.len();
            for (at, frame) in frames {
                let i = reel.frames.partition_point(|(t, _)| *t < at);
                reel.frames.insert(i, (at, frame));
            }
            drop(reel);
            rt::ring();
        }
        println!("sat: the day of the {picture:?} picture: A#{held} frames held, A#{failed} spans left out, A#{bytes} bytes, in A#{} ms, A#{cut_ms} of them the map and the frames' cut{}", began.elapsed().as_millis(), if REEL.lock().unwrap().job != job { "; given up for another" } else { "" });
    }
}

/// Where the loop stands: the view's count at the last frame drawn (it moves with every frame the deck shows), the counter's tick then, the least gap between two shown frames seen (the panel's period, in ticks), the panel frames gone by since the loop began, and what the console was last told (the scans held and the panel frames each is on for).
struct Play {
    count: u32,
    tick: u64,
    period: u64,
    gone: u64,
    told: (usize, u64),
    /// The draws since the console was last told, and the microseconds they took in all.
    draws: (u64, u64),
}

pub fn main() {
    std::panic::set_hook(Box::new(|info| {
        let at = info.location().map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column())).unwrap_or_default();
        println!("sat: PANIC at {at}: {info}");
    }));
    println!("sat: the satellite puck {} on ferros, {}", env!("CARGO_PKG_VERSION"), if SOURCE.is_some() { "its source named by the build" } else { "built with no source" });
    // A std process's grants page is the arc's start: offset 0.
    let link = Link { grants: 0, slot: S_PUCK, square: ferros_sys::kist::SURFACE };
    let domain = ferros_sys::cap(0, ferros_sys::kist::DOMAIN);
    // Every frame the deck shows is heard: the loop's step. A still's circle hears them too and draws nothing for them.
    rt::watch(link, true);
    // A right given while the puck runs fills its slot and rings this word; each ring is handed to the puck's own bell, so the place thread and the loop below look again.
    if ferros_sys::bell(ferros_sys::BELL_RIGHTS, &RIGHTS) {
        let handed = std::thread::Builder::new().name("sat-rights".into()).spawn(|| loop {
            let seen = RIGHTS.load(std::sync::atomic::Ordering::Acquire);
            ferros_sys::wait_world(&RIGHTS, seen, 0);
            if RIGHTS.load(std::sync::atomic::Ordering::Acquire) != seen {
                println!("sat: the rights' bell rang: its place {}, the network {}", if given(S_GPS) { "given" } else { "not given" }, if given(S_UDP) { "given" } else { "not given" });
                rt::ring();
            }
        });
        if handed.is_err() {
            println!("sat: no thread for the rights' bell: a right given shows at the next view");
        }
    } else {
        println!("sat: no rights' bell from this kernel: a right given at a tap relaunches the puck");
    }
    rt::place::start(0, domain, Some(S_GPS));
    let Some(mut glyphs) = ferros_glyphs::Glyphs::with_arena(ferros_glyphs::FONT, 1 << 16) else {
        println!("sat: ferros's face does not load");
        return;
    };
    mahere_engine::plain_http::set_dial(Arc::new(Net(Ip::at(S_UDP))));
    // The picture shown, the kept one or daylight, and what is held of each of the three.
    let mut which = kept(domain).unwrap_or(Picture::Daylight);
    let mut pers: [Per; Picture::ALL.len()] = Default::default();
    // Which picture's square is on the glass, if one is: what a tap's fetch wears its pie over.
    let mut glass: Option<Picture> = None;
    // The not-loaded look's two curves, on the heap.
    let (mut look_light, mut look_code) = (vec![0f32; ferros_glow::look::TABLE], vec![0f32; ferros_glow::look::TABLE]);
    let look = ferros_glow::look::Tables::fill(&mut look_light, &mut look_code);
    // Whether a square has ever been shown: until one is, the circle is the capsule's icon and stays so.
    let mut shown = false;
    // Whether the circle was on the glass at the last look.
    let mut on = false;
    // The view last drawn, and whether what it shows has changed since.
    let (mut drawn, mut dirty) = (None, true);
    // What the console was last told of the puck's state (on the glass, a place kept): said again only when it changes, and never where the place is.
    let mut told: Option<(bool, bool)> = None;
    // The loop's place while it plays, None while the circle is on a still.
    let mut play: Option<Play> = None;
    if let Some(base) = SOURCE {
        if std::thread::Builder::new().name("sat-day".into()).spawn(move || loader(base)).is_err() {
            println!("sat: no thread for the day's scans: the circle stays on its still");
        }
    }
    // A view but for its count, which moves with every shown frame and changes nothing drawn.
    let still = |v: rt::View| rt::View { count: 0, ..v };
    loop {
        let seen = rt::bell();
        let v = rt::view();
        let state = (v.shown && v.d != 0, rt::place::current().is_some());
        if told != Some(state) {
            told = Some(state);
            println!("sat: {}, {}", if state.0 { format!("its circle on the glass at A#{} pixels", v.d) } else { "its circle not on the glass".into() }, if state.1 { "a place kept" } else { "no place kept" });
        }
        // Each tap since the last look goes one picture on; the one landed on is kept before anything is fetched for it.
        let mut taps = [(0i16, 0i16); call::TAPS];
        let tapped = rt::taps(&mut taps);
        // A tap that finds the puck without what a picture needs asks for it and goes no picture on: its place where none is kept, then the network. One question a gesture, and the card names the other want too.
        let lacks = if !state.1 && !given(S_GPS) { Some((RIGHT_GPS, "its place")) } else if !given(S_UDP) { Some((RIGHT_UDP, "the network")) } else { None };
        match (tapped > 0, lacks) {
            (false, _) => {}
            (true, Some((right, name))) => ask(right, name),
            (true, None) => {
                for _ in 0..tapped {
                    which = which.next();
                }
                let saved = keep(domain, which);
                println!("sat: tapped to the {which:?} picture{}", if saved { "" } else { ", which the store did not keep" });
                dirty = true;
            }
        }
        if !v.shown || v.d == 0 {
            // Off the glass it fetches and draws nothing; the next view rings.
            on = false;
            rt::wait_ticks(seen, u64::MAX);
            continue;
        }
        // The circle has just come onto the glass: a person opened it, and a fetch that failed before is asked again now and not when its wait ends.
        // Seen on the Pro, 2026-12-27: the puck's first fetch a restart, 22.8 s after it, failed in 0 ms with no link up yet, and the circle opened a minute later kept its icon for the rest of the 256 s.
        let came = !on;
        on = true;
        // The picture on the glass when it is another than the one wanted now, lent out of its place for the fetch to wear the pie over, and put back at the loop's end.
        let lent = glass.filter(|&g| g != which).and_then(|g| pers[g as usize].held.take().map(|h| (g, h)));
        let per = &mut pers[which as usize];
        let place = rt::place::current().map(|(cell, _)| cell.centre());
        let now = ferros_sys::now();
        let before = (per.held.is_some(), per.says);
        // What the wait below is held to: the next fetch's tick when there is something to fetch, else nothing but the bell.
        let mut wake = u64::MAX;
        match (SOURCE, place) {
            // Nothing to fetch and nothing new to say: what is on the circle stays, the icon if nothing was ever shown.
            (None, _) | (_, None) => {}
            // No network given: nothing is asked of the source, and the rights' bell wakes the loop when it is.
            (Some(_), Some(_)) if !given(S_UDP) => {}
            (Some(base), Some((lat, lon))) => {
                let view = widest(lat, lon);
                let d = v.d as usize;
                // Held for this place at the depth this size wants: the same scan costs one spans document.
                let fits = view.is_some_and(|view| per.held.as_ref().is_some_and(|h| h.at == (lat, lon) && view.depth(d, h.g.deepest) == h.g.depth));
                if now >= per.not_before || per.tried != Some((lat, lon)) || (!fits && !per.refused) || (came && per.refused) {
                    per.tried = Some((lat, lon));
                    let began = std::time::Instant::now();
                    let (mut asked, mut bytes) = (0usize, 0usize);
                    let mut get = source(base);
                    // No bird sees the place well: no view, and nothing is asked of the source.
                    let got = match view {
                        None => Err(Refused::OutOfCoverage),
                        Some(view) => gather(&view, which, d, per.held.as_ref().filter(|_| fits).map(|h| &h.g.start), |path| {
                            let b = get(path);
                            asked += 1;
                            bytes += b.as_ref().map_or(0, Vec::len);
                            b
                        }, |done, of| {
                            // The pie over the picture on the glass: the share of the cells asked for. A fetch of no cells says nothing, so nothing is divided by 0.
                            if let (Some((_, h)), true) = (&lent, of > 0) {
                                let share = done as f32 / of as f32;
                                rt::show_with(link, &rt::view(), |px, n, turn| loading(&look, &h.picture, h.m, px, n, turn, share));
                            }
                        })
                        .map(|g| (view, g)),
                    };
                    // A fetch that brought no picture leaves the one on the glass as it was, its pie taken off.
                    if let (Some((_, h)), false) = (&lent, matches!(got, Ok(_))) {
                        rt::show_with(link, &rt::view(), |px, n, turn| turned(&h.picture, h.m, px, n, turn));
                    }
                    per.not_before = ferros_sys::now() + AGAIN_S * ferros_sys::freq();
                    match got {
                        Ok((view, g)) => {
                            let fetched = began.elapsed().as_millis();
                            let m = view.full(g.depth);
                            let theme = rt::theme();
                            let plane = square::solid(theme[theme::PLANE as usize] & 0xFF_FFFF);
                            // A pixel no cell has a value for is the theme's plane, as behind every puck's face.
                            let picture: Vec<u64> = view.paint(m, g.depth, &g.cells).into_iter().map(|l| l.map_or(plane, pixel)).collect();
                            println!("sat: GOES-{}, the {which:?} picture: A#{} of A#{} cells, A#{} fetches, A#{} bytes in A#{} ms; painted in A#{} ms", g.bird.number, g.wanted - g.failed, g.wanted, asked, bytes, fetched, began.elapsed().as_millis() - fetched);
                            per.held = Some(Held { at: (lat, lon), g, m, picture });
                            per.says = None;
                            per.refused = false;
                            dirty = true;
                        }
                        Err(Refused::Same) => println!("sat: the scan held is still the newest (A#{} ms)", began.elapsed().as_millis()),
                        Err(Refused::OutOfCoverage) => {
                            // No bird will see the place later either: nothing to ask again until the place changes, which rings.
                            per.not_before = u64::MAX;
                            per.refused = true;
                            per.held = None;
                            per.says = Some(["no satellite", "sees this place"]);
                        }
                        Err(Refused::NoList) => {
                            println!("sat: no spans of the {which:?} picture (A#{} fetches in A#{} ms); again in A#{} s", asked, began.elapsed().as_millis(), RETRY_S);
                            per.not_before = ferros_sys::now() + RETRY_S * ferros_sys::freq();
                            per.refused = true;
                            // A picture held for this place stays up, whatever depth this size wants.
                            // One for another place goes, and the face says why only where a square was shown before: over the icon nothing is written.
                            if per.held.as_ref().is_some_and(|h| h.at != (lat, lon)) {
                                per.held = None;
                            }
                            per.says = (per.held.is_none() && shown).then_some(["no picture", "the source did not answer"]);
                        }
                    }
                }
                wake = per.not_before;
            }
        }
        // What the face says changed, or a picture went: drawn again.
        dirty |= before != (per.held.is_some(), per.says);
        // The view as it is now: a fetch takes seconds and the circle may have moved.
        let v = rt::view();
        // The day wanted: this picture about this place at the depth its still was drawn at, once the circle is large. A change of any of them is another job, and the frames of the last go.
        if let (true, Some(h)) = (v.large, &per.held) {
            let of = Some((which, h.at, h.g.depth, v.d as usize));
            let mut reel = REEL.lock().unwrap();
            if reel.of.map(|(p, at, depth, _)| (p, at, depth)) != of.map(|(p, at, depth, _)| (p, at, depth)) {
                reel.of = of;
                reel.job += 1;
                reel.frames = Vec::new();
                REEL_JOB.notify_all();
            }
        }
        // The loop plays while the circle is large and the reel holds two frames or more of what is wanted.
        let frames: Vec<Arc<Frame>> = {
            let reel = REEL.lock().unwrap();
            let wanted = per.held.as_ref().is_some_and(|h| reel.of.map(|(p, at, depth, _)| (p, at, depth)) == Some((which, h.at, h.g.depth)));
            if v.large && wanted && reel.frames.len() >= 2 { reel.frames.iter().map(|(_, f)| f.clone()).collect() } else { Vec::new() }
        };
        if frames.is_empty() {
            if play.take().is_some() {
                // Back to the still, and the deck's own rate.
                rt::moving(false);
                dirty = true;
            }
        } else {
            let now = ferros_sys::now();
            // Each new square at the next panel frame, as a picture in motion is shown (ferros_puck `call::MOVING`).
            rt::moving(true);
            let first = play.is_none();
            let pl = play.get_or_insert(Play { count: v.count, tick: now, period: u64::MAX, gone: 0, told: (0, 0), draws: (0, 0) });
            if first || v.count != pl.count {
                if !first {
                    let gap = now - pl.tick;
                    if drawn != Some(still(v)) {
                        // The view changed, and its telling moves the count too, close on a shown frame's: such a gap is no period. The period is measured again from here, and this step is one frame.
                        pl.period = u64::MAX;
                        pl.gone += 1;
                    } else {
                        // WHY the least: the gap between two shown frames is the panel's period or a whole number of them, so the least seen is the period itself.
                        pl.period = pl.period.min(gap);
                        // The panel frames gone by in the gap, to the nearest whole one (the gap is a whole number of periods give or take the wake's lateness).
                        pl.gone += (gap + pl.period / 2) / pl.period;
                    }
                }
                (pl.count, pl.tick) = (v.count, now);
                // The panel frames a scan is on for: the scan's sixtieth of a second in periods, to the nearest whole one.
                // WHY at least one: until two frames have been shown at one view the period is not known (the greatest value), the quotient is 0, and the division below would be by 0.
                let each = ((ferros_sys::freq() / LOOP_HZ + pl.period / 2) / pl.period).max(1);
                let frame = &frames[(pl.gone / each) as usize % frames.len()];
                let dark = frame.darkness();
                let theme = rt::theme();
                let plane = square::solid(theme[theme::PLANE as usize] & 0xFF_FFFF);
                let began = std::time::Instant::now();
                let status = rt::show_with(link, &v, |px, n, turn| {
                    let base = px.as_mut_ptr() as usize;
                    rt::stripes(n, &|y0, y1| {
                        // SAFETY: rows y0 to y1 of the n by n square, which `stripes` hands to one call only; no other stripe touches them, and `px` outlives `stripes`, which returns once every stripe has run.
                        let rows = unsafe { core::slice::from_raw_parts_mut((base as *mut u64).add(y0 * n), (y1 - y0) * n) };
                        frame.rows(&dark, plane, rows, n, y0, y1, turn);
                    });
                });
                pl.draws = (pl.draws.0 + 1, pl.draws.1 + began.elapsed().as_micros() as u64);
                if status.is_some() {
                    glass = Some(which);
                    drawn = Some(still(v));
                    dirty = false;
                    shown = true;
                }
                // Said when the scans held or the panel frames each is on for change, with what the draws since took.
                if !first && pl.told != (frames.len(), each) {
                    pl.told = (frames.len(), each);
                    println!("sat: the loop: A#{} scans held, each on for A#{each} panel frames of A#{} us; A#{} draws since, A#{} us each", frames.len(), pl.period * 1_000_000 / ferros_sys::freq(), pl.draws.0, pl.draws.1 / pl.draws.0);
                    pl.draws = (0, 0);
                }
            }
        }
        if frames.is_empty() && (dirty || drawn != Some(still(v))) {
            let status = match (&per.held, per.says) {
                (Some(h), _) => {
                    glass = Some(which);
                    rt::show_with(link, &v, |px, n, turn| turned(&h.picture, h.m, px, n, turn))
                }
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
                drawn = Some(still(v));
                dirty = false;
                shown = true;
            }
        }
        if let Some((g, h)) = lent {
            pers[g as usize].held = Some(h);
        }
        // Until the view changes, the place does, or the next fetch is due.
        rt::wait_ticks(seen, wake);
    }
}
