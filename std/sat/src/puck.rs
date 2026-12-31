//! The puck: while its circle is on the glass and a place is kept, the newest scan's cells around that place fetched (the library's `gather`: the bird and the face from the place, the face's spans, each cell's newest block by its hash and checked), painted once upright at a pixel a texel, then turned and sized into the square at every change of the circle's view (the library's `turned`), so a pinch or a turn fetches and walks nothing.
//! The view is the widest the bird's disc holds well (ten degrees inside its limb) with the place in the middle (the library's `widest`; owner, 2026-12-26: "as zoomed out as we can get whilist keeping me center and not going off the disk edge").
//! A tap goes to the next of the scan's three pictures (the library's `Picture`: daylight, the emitted glow, the crossover; owner, 2026-12-26: "a tap to cycle thru the three views of my location"). Which one is shown is kept in the puck's own domain, and each picture fetched stays held while the puck runs, so going round costs a fetch only the first time.
//! The place is the kept one every place-bound puck shares the rule of (ferros_puck `rt::place`): a fix only when the person granted GPS, cut to its coarse cell before it is kept; the view is centred on that cell's middle, and nothing finer leaves the process. Nothing of the place is ever said on the console, and so neither the view's width nor its depth, which follow from the place.
//! What it asks the source for names the bird, the face (one of twenty), the picture and cells of hundreds of km: the source learns the region, never the place.
//! It asks again only while shown: when the next scan is due (a scan every ten minutes; `AGAIN_S`), paying one spans document when the scan is still the one held, and after a failure (`RETRY_S`, or at once when the circle comes back onto the glass or the network's flags change: `net_watcher`).
//! The source is the build's (`FERROS_SAT_SOURCE`, `http://host[:port]`): no address is the puck's own until the owner names one, and a build without one says so on the console.
//! Its place and the network are asked for at the person's tap on its circle while it lacks them (docs/KISTS.md "Asking at use"; owner, 2026-12-26: "Both"): that tap asks and goes no picture on, and a yes reaches the running puck on its rights' bell.
//! While a tap's picture is fetched the one on the glass stays up under the deck's loading pie (ferros_glow `pie`, `look`; owner, 2026-12-26: "no text, whatever makes sense for the pie load"): the share of its cells asked for is swept from the top in colour, the rest wears the not-loaded look. A newer scan of the picture shown is fetched with no pie.
//! Until it has a picture it shows nothing, so its circle keeps the icon its capsule was signed with (owner, 2026-12-24: "icon if nothing has rendered on the puck yet, no text, no grey"): no source, no place yet and a source that does not answer are said on the console only.
//! Words go on its face in two cases: no satellite sees the place (owner, 2026-12-19: an out-of-coverage message), and a picture already shown is for a place left behind while the source does not answer.
//! While its circle is on the glass it plays the day (owner, 2026-12-26: "a real 60fps loop"; 2026-12-28: "fetch all and play at 10fps when unfocused and preferrably not do anything when not in view, when focused, 60fps", "All three views"; 2026-12-29, of what is kept on disk: "Just the single view, users rarely switch"): a thread fetches the day of the shown picture from its newest entry back, each block from the vault where it is kept (`kept`) (the library's `Blocks`, `gather_span`: each cell's two hours one AV1 block), each scan held as a frame of its cells' bytes, and the circle shows what is held of the shown picture oldest to newest and round again, stepped by the frames the deck shows: 60 scans a second focused, a scan at each of the deck's own flips otherwise, and nothing fetched or drawn off the glass (`Reels`, `Play`; docs/PUCKS.md "The day's loop").

use crate::net::Net;
use ferros_puck::rt::{self, Link};
use ferros_puck::{call, square, theme, Colour, Writer, LIST_MAX, ONE};
use ferros_rt::tcp::Ip;
use crate::kept;
use ferros_sat::{cross, gather, gather_span, pixel, source, turned_rows, widest, Blocks, Frame, Gathered, Picture, Refused, Want};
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
/// Drawn in stripes on the puck's workers, as the loop's scans are: on one thread it was the wait between a tap and the grey (the Pro, 2026-12-30, a square 1510 a side: 126 ms and 221 ms from the tap to this look on the glass, where a scan of the loop took 29 ms to 69 ms).
fn loading(look: &ferros_glow::look::Tables, picture: &[u64], m: usize, px: &mut [u64], n: usize, turn: (f32, f32), share: f32) {
    let (c, s) = turn;
    let half = n as f32 * 0.5;
    let base = px.as_mut_ptr() as usize;
    rt::stripes(n, &|y0, y1| {
        // SAFETY: rows y0 to y1 of the n by n square, which `stripes` hands to one call only; no other stripe touches them, and `px` outlives `stripes`, which returns once every stripe has run.
        let rows = unsafe { core::slice::from_raw_parts_mut((base as *mut u64).add(y0 * n), (y1 - y0) * n) };
        turned_rows(|x, y| picture[y * m + x], m, rows, n, y0, y1, turn);
        for y in y0..y1 {
            for x in 0..n {
                let p = rows[(y - y0) * n + x];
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
                rows[(y - y0) * n + x] = (alpha as u64) << 48 | (d[0] as u64) << 32 | (d[1] as u64) << 16 | d[2] as u64;
            }
        }
    });
    cross(px, n);
}

/// A still drawn into the square in stripes on the puck's workers (`turned`, a stripe a call), then the crosshairs.
fn still_drawn(picture: &[u64], m: usize, px: &mut [u64], n: usize, turn: (f32, f32)) {
    let base = px.as_mut_ptr() as usize;
    rt::stripes(n, &|y0, y1| {
        // SAFETY: as `loading`'s: each stripe has its own rows of the square and no others, and `px` outlives `stripes`.
        let rows = unsafe { core::slice::from_raw_parts_mut((base as *mut u64).add(y0 * n), (y1 - y0) * n) };
        turned_rows(|x, y| picture[y * m + x], m, rows, n, y0, y1, turn);
    });
    cross(px, n);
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

/// A depth deeper than any bake's, to compare two sides' own depths unbounded: the lattice's 30 levels.
const FINEST: u8 = 30;

/// The domain key the shown picture is kept under.
const KEY: &[u8] = b"picture";

/// Keep which picture is shown in the puck's own domain, stamped now (nothing where the clock is not yet read).
/// With it the side the stills' depth is picked for, once one is known (0 until then, and not written): a start draws at the depth the run before did, so its day is the one the vault holds.
/// Read on the Pro, 2026-12-30: a start at a circle of 1344 pixels asked for 15 cells a still where the run before, at 1510, had asked for 42, another depth with other blocks, and the Daylight day came from the network again, 16 MB in 46 s.
fn keep(domain: u64, picture: Picture, side: usize) -> bool {
    let mut s = VsfSection::new("satellite");
    s.add_field("picture", VsfType::u(picture as usize, false));
    if side != 0 {
        s.add_field("side", VsfType::u(side, false));
    }
    vsf::VsfBuilder::new().creation_time_oscillations(rt::eagle_now().unwrap_or(0)).provenance_only().add_section_direct(s).build().is_ok_and(|d| ferros_sys::store_set(domain, KEY, &d))
}

/// The picture kept, if one is and its document is whole and names one of the three, and the side kept with it if one was.
fn kept(domain: u64) -> Option<(Picture, Option<usize>)> {
    let mut b = [0u8; 1 << 10];
    let n = ferros_sys::store_get(domain, KEY, &mut b)?;
    // WHY: the document is under 2^8 bytes; a longer value is none of this puck's, and the slice below would be past the buffer.
    if n > b.len() {
        return None;
    }
    let doc = &b[..n];
    vsf::verification::is_original(doc).ok()?;
    let fields = mahere_tiles::section_fields(doc, "satellite")?;
    let number = |name: &str| match fields.get(name)?.first()? {
        VsfType::u(v, _) => Some(*v),
        VsfType::u3(v) => Some(*v as usize),
        VsfType::u4(v) => Some(*v as usize),
        VsfType::u5(v) => Some(*v as usize),
        _ => None,
    };
    Some((Picture::from_number(number("picture")?)?, number("side")))
}

/// The day's scans of each picture looked at about one place, as frames (the library's `Frame`), oldest first: what the circle plays while it is on the glass (owner, 2026-12-26: "we load 24h of images every 10 min so we can loop it at 60fps"; 2026-12-28: "it should fetch all and play at 10fps when unfocused and preferrably not do anything when not in view, when focused, 60fps", "All three views"; since 2026-12-29 the shown picture's day alone is fetched, "Just the single view").
/// `of` is what the loop below wants loaded (the place, the depth the stills are drawn at and the side that depth was picked for) and `job` counts each change of it; the loader works for the job it took and drops what it holds when the job has moved on.
/// `first` is the picture shown, the only one whose day is fetched (owner, 2026-12-29: "Just the single view"; the two others' reels hold what a tap to them brought); `fresh` counts the newer scans the stills have found, each a look for entries not yet held; `on` is whether the circle is on the glass, and nothing is fetched while it is not.
struct Reels {
    job: u64,
    of: Option<((f64, f64), u8, usize)>,
    first: Picture,
    fresh: u64,
    on: bool,
    /// Each picture's frames (by `Picture`'s number), each with its scan's start, Eagle seconds, in that order.
    frames: [Vec<(f64, Arc<Frame>)>; Picture::ALL.len()],
    /// The frames of the job before, at the same place and another depth: played until this job's are all in, so a change of size does not drop the circle to a still (seen on the Husky, 2026-12-29: a zoom took the loop from 11 scans to 2 for half a minute).
    prev: [Vec<(f64, Arc<Frame>)>; Picture::ALL.len()],
    /// Whether each picture's day is still coming in from nothing (set when a look begins with none of its frames held, cleared when a look ends with every entry in): while it is, the circle plays the frames once as they come and waits on the newest, and loops only after.
    filling: [bool; Picture::ALL.len()],
}

static REELS: Mutex<Reels> = Mutex::new(Reels { job: 0, of: None, first: Picture::Daylight, fresh: 0, on: false, frames: [Vec::new(), Vec::new(), Vec::new()], prev: [Vec::new(), Vec::new(), Vec::new()], filling: [false; Picture::ALL.len()] });
/// Woken when `REELS.job`, `fresh` or `on` moves.
static REEL_JOB: Condvar = Condvar::new();

/// Whether a fetch has failed and the network's watcher is to tell of the next change (`net_watcher`), and the changes it has told of.
/// Seen on the Husky, 2026-12-28: the puck's first fetch 8 s after power-on failed in 8 ms, and the circle kept its icon for the 256 s of `RETRY_S` with the network up long before.
static NET_ARMED: Mutex<bool> = Mutex::new(false);
static NET_ARM: Condvar = Condvar::new();
static NET_CAME: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// The network's doorbell for a failed fetch: armed by the failure, it reads ip's flags as they stand, says them, and holds one watch at ip until they change (a route found, a person back), then rings the loop, which fetches again at once.
/// Held only while a fetch has failed: a watch is one of ip's eight.
/// With a route and a person already there at the failure it holds nothing: the network is not what failed, and `RETRY_S` stands.
fn net_watcher() {
    let ip = Ip::at(S_UDP);
    loop {
        let mut armed = NET_ARMED.lock().unwrap();
        while !*armed {
            armed = NET_ARM.wait(armed).unwrap();
        }
        drop(armed);
        let came = match ip.flags_after(None, ferros_rt::tcp::Until::NEVER) {
            // A route of either family (bits 0 and 1) and a person present (bit 3).
            Ok(f) if f & 3 != 0 && f & 8 != 0 => {
                println!("sat: the network's flags at the failure G#{f:X}: a route and a person, so the wait stands");
                false
            }
            Ok(f) => {
                println!("sat: the network's flags at the failure G#{f:X}: asked again when they change");
                match ip.flags_after(Some(f), ferros_rt::tcp::Until::NEVER) {
                    Ok(g) => {
                        println!("sat: the network's flags are now G#{g:X}");
                        true
                    }
                    Err(e) => {
                        println!("sat: the network's watch did not answer ({e:?}); the wait stands");
                        false
                    }
                }
            }
            Err(e) => {
                println!("sat: the network's flags were not read ({e:?}); the wait stands");
                false
            }
        };
        *NET_ARMED.lock().unwrap() = false;
        if came {
            NET_CAME.fetch_add(1, std::sync::atomic::Ordering::Release);
            rt::ring();
        }
    }
}

/// A still asked of the fetcher's thread: the picture, the place and its view (none where no bird sees it well), the side its depth is picked for, the entry held for this same view if one is, and the theme's plane for a pixel with no value.
struct Ask {
    which: Picture,
    at: (f64, f64),
    d: usize,
    view: Option<ferros_sat::View>,
    unless: Option<VsfType>,
    plane: u64,
}

/// The fetcher's answer: the ask's picture, place and side, and what came, painted (the picture's side, what was gathered, its pixels), with the fetch's count, bytes and times for the console.
struct Answer {
    which: Picture,
    at: (f64, f64),
    d: usize,
    got: Result<(usize, Gathered, Vec<u64>), Refused>,
    asked: usize,
    bytes: usize,
    fetched_ms: u128,
    painted_ms: u128,
    /// The fetch was left part way, the circle having been tapped to another picture: nothing of it is taken.
    left: bool,
}

/// The picture the circle shows now, its number: a still being fetched for another is left at its next fetch, so the one wanted is asked for at once.
/// Read on the Pro, 2026-12-31, with the network failing: the fetcher held the Emitted picture's fetch for the 25 s of the reading, and three taps to the two pictures not held drew nothing ("nothing new is on the glass: the fetcher has Some(Emitted)").
static STILL_WANT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// The share of the still being fetched that has been asked for, an f32's bits: what the pie over the picture on the glass shows.
static STILL_SHARE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// The fetcher's thread: each still the loop asks for, fetched and painted here, so the loop goes on drawing while it comes.
/// Seen on the Husky, 2026-12-29: a tap to the next picture held the loop for 9.9 s and 8.6 s, the still's fetch and paint running inside it.
/// One ask at a time: the loop sends the next only when the last is answered.
fn fetcher(base: &'static str, asks: std::sync::mpsc::Receiver<Ask>, answers: std::sync::mpsc::Sender<Answer>) {
    for a in asks {
        let began = std::time::Instant::now();
        let (mut asked, mut bytes) = (0usize, 0usize);
        // From the vault what is held there, from the source what is not (`kept`).
        // The count and the bytes are the network's alone: what the vault gave is in its own line (`kept::tally`).
        let mut net = source(base);
        // Set once the circle is seen to want another picture: every fetch after it answers nothing, so the gather ends at once.
        let left = core::cell::Cell::new(false);
        let mut get = |want: &Want| {
            if left.get() || STILL_WANT.load(std::sync::atomic::Ordering::Acquire) != a.which as u8 {
                left.set(true);
                return None;
            }
            kept::get(want, &mut |want: &Want| {
                let b = net(want);
                asked += 1;
                bytes += b.as_ref().map_or(0, Vec::len);
                b
            })
        };
        STILL_SHARE.store(0f32.to_bits(), std::sync::atomic::Ordering::Release);
        let got = match a.view {
            // No bird sees the place well: no view, and nothing is asked of the source.
            None => Err(Refused::OutOfCoverage),
            Some(view) => gather(&view, a.which, a.d, a.unless.as_ref(), &mut get, |done, of| {
                // The share of the cells asked for. A fetch of no cells says nothing, so nothing is divided by 0.
                if of > 0 {
                    STILL_SHARE.store((done as f32 / of as f32).to_bits(), std::sync::atomic::Ordering::Release);
                    rt::ring();
                }
            })
            .map(|g| (view, g)),
        };
        let fetched_ms = began.elapsed().as_millis();
        // The vault level with what this fetch brought, before anything is painted.
        kept::settle();
        // A fetch left part way is short of cells: not painted, and answered as left.
        let got = if left.get() { Err(Refused::Same) } else { got };
        let got = got.map(|(view, g)| {
            let m = view.full(g.depth);
            // A pixel no cell has a value for is the theme's plane, as behind every puck's face.
            let picture: Vec<u64> = view.paint(m, g.depth, &g.cells).into_iter().map(|l| l.map_or(a.plane, pixel)).collect();
            (m, g, picture)
        });
        let painted_ms = began.elapsed().as_millis() - fetched_ms;
        // The loop is gone only when the process is: nothing to answer then.
        if answers.send(Answer { which: a.which, at: a.at, d: a.d, got, asked, bytes, fetched_ms, painted_ms, left: left.get() }).is_err() {
            return;
        }
        rt::ring();
    }
}

/// The scans a second the loop plays on the focused circle (the owner's, of the host's clip at 60: "I think that's the right fps too"); an unfocused one plays a scan at each of the deck's own flips, 10 a second.
const LOOP_HZ: u64 = 60;
/// How far back from a picture's newest scan its frames are kept, seconds: a day, the bake's own rule for its entries.
const DAY_S: f64 = 86400.;

/// The longest span the baker makes, seconds (tools/sat-bake `SPAN_S`): a span that began this long before the day's start may still hold a scan inside the day.
const SPAN_S: f64 = 7200.;

/// The loader's thread: for each job, the shown picture's entries the source names and its reel does not hold yet, from its newest back, an entry's blocks had by their hashes (from the vault where they are kept, `kept`) and decoded (the library's `gather_span`), its scans cut to frames and put in the reel, the loop rung for each entry.
/// Only the shown picture's day is fetched (owner, 2026-12-29: "Just the single view, users rarely switch"; until then all three were): a tap to another picture is another look, for that one, and the frames a picture had stay in its reel while the job stands.
/// It looks again at each newer scan a still finds (`fresh`), and sleeps while the circle is off the glass.
/// A day the source does not hold leaves the reel empty, and the circle stays on its still.
fn loader(base: &'static str) {
    let (mut job_done, mut fresh_done) = (0, 0);
    let mut shown_done = None;
    // The entries held of each picture, by their starts; and which texel is under each pixel, the same for every scan of a job.
    let mut had: [Vec<VsfType>; Picture::ALL.len()] = Default::default();
    let mut map = None;
    loop {
        let (job, fresh, p, (lat, lon), depth, d) = {
            let mut reels = REELS.lock().unwrap();
            loop {
                match reels.of {
                    Some((at, depth, d)) if reels.on && (reels.job != job_done || reels.fresh != fresh_done || Some(reels.first) != shown_done) => break (reels.job, reels.fresh, reels.first, at, depth, d),
                    _ => reels = REEL_JOB.wait(reels).unwrap(),
                }
            }
        };
        if job != job_done {
            had = Default::default();
            map = None;
        }
        (job_done, fresh_done, shown_done) = (job, fresh, Some(p));
        let began = std::time::Instant::now();
        // The bytes counted are the network's alone, as the stills'.
        let mut bytes = 0usize;
        let mut net = source(base);
        let mut get = |want: &Want| {
            kept::get(want, &mut |want: &Want| {
                let b = net(want);
                bytes += b.as_ref().map_or(0, Vec::len);
                b
            })
        };
        let Some(view) = widest(lat, lon) else { continue };
        // The picture's blocks, and its entries still to fetch, oldest first.
        let mut blocks = Blocks::of(&view, p);
        let starts = blocks.as_mut().map_or(Vec::new(), |b| b.starts(&view, &mut get));
        // An entry the source no longer names is forgotten, so the record of what is held stays as long as the source's word.
        had[p as usize].retain(|s| starts.contains(s));
        // The day's entries only: with no network the spans are the vault's, kept longer than the day played, and an older one would be decoded and none of its frames kept.
        let newest = starts.last().map(ferros_sat::seconds);
        let mut todo: Vec<VsfType> = starts.into_iter().filter(|s| !had[p as usize].contains(s) && newest.is_some_and(|n| ferros_sat::seconds(s) >= n - DAY_S - SPAN_S)).collect();
        // Oldest first (owner, 2026-12-30: "I'd start with the oldest frame and show it first, then decode the next, then show it at whatever slower rate that is until they are all decoded so the first loop is chunk chunk chunk chunk, etc. then smooooooth"): the entries are taken from the end, so the oldest is put there.
        todo.reverse();
        {
            let mut reels = REELS.lock().unwrap();
            if reels.job == job && reels.frames[p as usize].is_empty() {
                reels.filling[p as usize] = true;
            }
        }
        println!("sat: the day: A#{} entries to fetch of the {p:?} picture", todo.len());
        let (mut held, mut failed, mut cut_ms, mut gather_ms) = (0usize, 0usize, 0u128, 0u128);
        // The network's bytes that came several at once (`kept::warm`), counted with the rest below.
        let mut warm_bytes = 0usize;
        let given_up = loop {
            {
                let mut reels = REELS.lock().unwrap();
                // Off the glass nothing is fetched: asleep until the circle is back or the job has moved on.
                while !reels.on && reels.job == job {
                    reels = REEL_JOB.wait(reels).unwrap();
                }
                // Another job, or a tap to another picture: this look ends, and the next is for what is wanted now.
                if reels.job != job || reels.first != p {
                    break true;
                }
            }
            let (Some(blocks), Some(start)) = (blocks.as_mut(), todo.pop()) else { break false };
            // The entry's blocks this device lacks, several at once, before the gather reads them one by one from the vault.
            let lacking = ferros_sat::span_blocks(&view, d, &start, blocks, &mut get);
            warm_bytes += kept::warm(&lacking, base);
            let gather = std::time::Instant::now();
            let got = gather_span(&view, d, &start, blocks, &mut get, |_, _| {});
            gather_ms += gather.elapsed().as_millis();
            // The vault level with this entry's blocks: a puck stopped now has them at its next start.
            kept::settle();
            // An entry at another depth than the stills' would not lie pixel on pixel with the others, and one short of a block would show a hole: left out, and asked again at the next look.
            let Some(g) = got.ok().filter(|g| g.depth == depth && g.failed == 0) else {
                failed += 1;
                continue;
            };
            let cut = std::time::Instant::now();
            let map = map.get_or_insert_with(|| view.map(depth));
            let frames: Vec<(f64, Arc<Frame>)> = g.scans.iter().map(|(start, cells)| (ferros_sat::seconds(start), Arc::new(map.frame(cells)))).collect();
            cut_ms += cut.elapsed().as_millis();
            let mut reels = REELS.lock().unwrap();
            if reels.job != job {
                break true;
            }
            let reel = &mut reels.frames[p as usize];
            held += frames.len();
            for (at, frame) in frames {
                let i = reel.partition_point(|(t, _)| *t < at);
                // A scan held already is replaced, not doubled: a span that has closed comes again as one entry of all its scans.
                // WHY the `get`: `i` is the reel's length when the scan is newer than every one held, and indexing there would panic.
                if reel.get(i).is_some_and(|(t, _)| *t == at) {
                    reel[i].1 = frame;
                } else {
                    reel.insert(i, (at, frame));
                }
            }
            if let Some(newest) = reel.last().map(|(t, _)| *t) {
                reel.retain(|(t, _)| *t >= newest - DAY_S);
            }
            drop(reels);
            had[p as usize].push(start);
            rt::ring();
        };
        // The look is over: its count of the network's bytes is read below.
        drop(get);
        let bytes = bytes + warm_bytes;
        let mut reels = REELS.lock().unwrap();
        // This picture's day is all in: its frames of the job before have nothing left to stand in for.
        if !given_up && reels.job == job {
            reels.prev[p as usize] = Vec::new();
            // The day is in: the circle loops from here, and is rung to hear it.
            reels.filling[p as usize] = false;
            rt::ring();
        }
        let of = |p: usize| (reels.frames[p].len(), reels.frames[p].iter().map(|(_, f)| f.codes.len()).sum::<usize>());
        println!("sat: the day: A#{held} frames cut, A#{failed} entries left out, A#{bytes} bytes fetched, in A#{} ms, A#{cut_ms} of them the map and the frames' cut, A#{gather_ms} the gathers (their blocks read and decoded); held now A#{} frames of A#{} bytes, A#{} of A#{}, A#{} of A#{}{}", began.elapsed().as_millis(), of(0).0, of(0).1, of(1).0, of(1).1, of(2).0, of(2).1, if given_up { "; given up for another look" } else { "" });
        println!("sat: the vault: {}", kept::tally());
    }
}

/// Where the loop stands: the view's count at the last frame drawn (it moves with every frame the deck shows), the counter's tick then, the least gap between two shown frames seen (the panel's period, in ticks), the panel frames gone by since the scan on the glass came on, which scan that is (counted on without end, the reel's length taken off at the draw), and what the console was last told (the scans held and the panel frames each is on for).
struct Play {
    count: u32,
    tick: u64,
    period: u64,
    gone: u64,
    scan: usize,
    /// The reel's length when the scan on the glass was chosen, and that scan's time (the day's steps) or None in the blend: where the loop stands in a reel that has grown since (`step` below).
    reel: usize,
    at: Option<f64>,
    /// Whether the scan on the glass is the newest held of a day still coming in, the circle waiting on the next.
    waits: bool,
    told: (usize, u64),
    /// The draws since the console was last told, and the microseconds they took in all.
    draws: (u64, u64),
}

pub fn main() {
    std::panic::set_hook(Box::new(|info| {
        let at = info.location().map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column())).unwrap_or_default();
        // One line, the place in it: the kernel keeps a dead process's last line, and the panic's own two lines left it the message alone (the Pro, 2026-12-30: "its last line: attempt to divide by zero", no place on record).
        let said = info.payload().downcast_ref::<&str>().copied().or_else(|| info.payload().downcast_ref::<String>().map(String::as_str)).unwrap_or("no message");
        println!("sat: PANIC at {at}: {said}");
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
    kept::start(domain);
    rt::place::start(0, domain, Some(S_GPS));
    let Some(mut glyphs) = ferros_glyphs::Glyphs::with_arena(ferros_glyphs::FONT, 1 << 16) else {
        println!("sat: ferros's face does not load");
        return;
    };
    mahere_engine::plain_http::set_dial(Arc::new(Net(Ip::at(S_UDP))));
    std::thread::Builder::new().name("sat-net".into()).spawn(net_watcher).expect("the network watcher's thread");
    // The network's changes the loop has acted on (`NET_CAME`).
    let mut net_seen = 0u32;
    // The picture shown, the kept one or daylight, and what is held of each of the three.
    let (mut which, mut side_kept) = kept(domain).unwrap_or((Picture::Daylight, None));
    // The side the vault's copy holds now (0: none).
    let mut side_saved = side_kept.unwrap_or(0);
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
    // The largest side a still's depth was picked for at the place held, with that place: every later fetch there is for that side or a larger one.
    // So the three pictures and their days lie at one depth, and a circle that was focused and is small again draws from what is held and fetches no shallower day.
    let mut deep: Option<((f64, f64), usize)> = None;
    // The loop's place while it plays, None while the circle is on a still.
    let mut play: Option<Play> = None;
    // The stills go to the fetcher's thread and come back painted; `busy` is the picture it has now.
    let (asks, asked_of) = std::sync::mpsc::channel::<Ask>();
    let (answer, answers) = std::sync::mpsc::channel::<Answer>();
    let mut busy: Option<Picture> = None;
    // The share the pie last drawn showed, its bits.
    let mut pie_drawn = 0u32;
    if let Some(base) = SOURCE {
        if std::thread::Builder::new().name("sat-day".into()).spawn(move || loader(base)).is_err() {
            println!("sat: no thread for the day's scans: the circle stays on its still");
        }
        if std::thread::Builder::new().name("sat-still".into()).spawn(move || fetcher(base, asked_of, answer)).is_err() {
            println!("sat: no thread for the stills: the circle keeps its icon");
        }
    }
    // A view but for its count, which moves with every shown frame and changes nothing drawn.
    let still = |v: rt::View| rt::View { count: 0, ..v };
    // A tap not yet answered on the glass, with when it was seen and whether its first pass has been told (the owner, 2026-12-30: "it doesn't immediately go to the muted grey screen, there's a 1-2 second lag"): a measure, told on the console, of what the glass got after a tap and when.
    let mut tap_at: Option<(std::time::Instant, bool)> = None;
    // The picture a tap landed on is kept by a thread of its own, in the taps' order, the last of several waiting alone written.
    // Until 2026-12-30 the loop wrote it before it drew: read on the Pro that day, the one tap made while the day's blocks were being written to the vault was heard 532 ms after the finger lifted, the two made with the vault quiet 17 ms and 24 ms after.
    let (keeps, to_keep) = std::sync::mpsc::channel::<(Picture, usize)>();
    let keeper = std::thread::Builder::new().name("sat-keep".into()).spawn(move || {
        while let Ok(first) = to_keep.recv() {
            let (picture, side) = to_keep.try_iter().last().unwrap_or(first);
            let began = std::time::Instant::now();
            let saved = keep(domain, picture, side);
            println!("sat: the {picture:?} picture {} in A#{} ms", if saved { "kept as the one shown" } else { "not kept by the store" }, began.elapsed().as_millis());
        }
    });
    if keeper.is_err() {
        println!("sat: no thread to keep the shown picture: a start comes back to the last one kept");
    }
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
                // The keeper is gone only if its thread could not be made, said at the start.
                let _ = keeps.send((which, side_saved));
                println!("sat: tapped to the {which:?} picture");
                dirty = true;
                tap_at = Some((std::time::Instant::now(), false));
            }
        }
        STILL_WANT.store(which as u8, std::sync::atomic::Ordering::Release);
        if !v.shown || v.d == 0 {
            // Off the glass it fetches and draws nothing, the day's loader with it; the next view rings.
            on = false;
            REELS.lock().unwrap().on = false;
            if play.take().is_some() {
                rt::moving(false);
            }
            rt::wait_ticks(seen, u64::MAX);
            continue;
        }
        // The circle has just come onto the glass: a person opened it, and a fetch that failed before is asked again now and not when its wait ends.
        // Seen on the Pro, 2026-12-27: the puck's first fetch a restart, 22.8 s after it, failed in 0 ms with no link up yet, and the circle opened a minute later kept its icon for the rest of the 256 s.
        let came = !on;
        // The network changed since a fetch failed: that fetch is asked again now.
        let net = NET_CAME.load(std::sync::atomic::Ordering::Acquire);
        let net_came = net != net_seen;
        net_seen = net;
        on = true;
        let place = rt::place::current().map(|(cell, _)| cell.centre());
        // The side kept by the run before stands for this place until a still of this run says its own.
        if let (None, Some(at), Some(px)) = (deep, place, side_kept) {
            deep = Some((at, px));
            side_kept = None;
        }
        let now = ferros_sys::now();
        let before = (pers[which as usize].held.is_some(), pers[which as usize].says);
        // What the fetcher has answered since the last look: each is its picture's, whichever is shown now.
        while let Ok(a) = answers.try_recv() {
            busy = None;
            dirty = true;
            // Left for another picture: what its picture held and when it is next due stand as they were, so it is asked again when it is shown.
            if a.left {
                println!("sat: the {:?} picture's fetch left after A#{} ms for the {which:?} picture", a.which, a.fetched_ms);
                continue;
            }
            let per = &mut pers[a.which as usize];
            let (lat, lon) = a.at;
            per.not_before = ferros_sys::now() + AGAIN_S * ferros_sys::freq();
            match a.got {
                Ok((m, g, picture)) => {
                    println!("sat: GOES-{}, the {:?} picture: A#{} of A#{} cells, A#{} fetches, A#{} bytes in A#{} ms; painted in A#{} ms", g.bird.number, a.which, g.wanted - g.failed, g.wanted, a.asked, a.bytes, a.fetched_ms, a.painted_ms);
                    // A newer scan than the one held: the loader looks for the entries it does not hold yet.
                    if per.held.as_ref().is_some_and(|h| h.at == (lat, lon) && h.g.start != g.start) {
                        REELS.lock().unwrap().fresh += 1;
                        REEL_JOB.notify_all();
                    }
                    deep = Some(((lat, lon), a.d));
                    // The side kept for the next start, when it has grown.
                    if a.d != side_saved {
                        side_saved = a.d;
                        let _ = keeps.send((which, side_saved));
                    }
                    per.held = Some(Held { at: (lat, lon), g, m, picture });
                    per.says = None;
                    per.refused = false;
                }
                Err(Refused::Same) => println!("sat: the scan held is still the newest (A#{} ms)", a.fetched_ms),
                Err(Refused::OutOfCoverage) => {
                    // No bird will see the place later either: nothing to ask again until the place changes, which rings.
                    per.not_before = u64::MAX;
                    per.refused = true;
                    per.held = None;
                    per.says = Some(["no satellite", "sees this place"]);
                }
                Err(Refused::NoList) => {
                    println!("sat: no spans of the {:?} picture (A#{} fetches in A#{} ms); again in A#{} s", a.which, a.asked, a.fetched_ms, RETRY_S);
                    per.not_before = ferros_sys::now() + RETRY_S * ferros_sys::freq();
                    per.refused = true;
                    *NET_ARMED.lock().unwrap() = true;
                    NET_ARM.notify_all();
                    // A picture held for this place stays up, whatever depth this size wants.
                    // One for another place goes, and the face says why only where a square was shown before: over the icon nothing is written.
                    if per.held.as_ref().is_some_and(|h| h.at != (lat, lon)) {
                        per.held = None;
                    }
                    per.says = (per.held.is_none() && shown).then_some(["no picture", "the source did not answer"]);
                }
            }
        }
        let per = &mut pers[which as usize];
        // What the wait below is held to: the next fetch's tick when there is something to fetch, else nothing but the bell.
        let mut wake = u64::MAX;
        match (SOURCE, place) {
            // Nothing to fetch and nothing new to say: what is on the circle stays, the icon if nothing was ever shown.
            (None, _) | (_, None) => {}
            // No network given: nothing is asked of the source, and the rights' bell wakes the loop when it is.
            (Some(_), Some(_)) if !given(S_UDP) => {}
            (Some(_), Some((lat, lon))) => {
                let view = widest(lat, lon);
                // The side held on to is let go once the circle is two depths or more shallower than it: one depth is a circle centred and let go again (1510 and 1344 pixels on the Pro, either side of a depth's edge), which must not fetch twice; more is a circle that was made large for a look and is small again.
                // Read on the Pro, 2026-12-30: with the side kept across starts and never let go, a start at 1344 pixels drew at the bake's deepest, 149 cells a still where its own depth has 15, 17 s to fetch and 7 s to paint, and each frame of its day sixteen times the bytes.
                // The depths compared are the view's own for each side, before the bake's deepest bounds them (`FINEST`, deeper than any bake).
                if let (Some(view), Some((at, px))) = (view.as_ref(), deep) {
                    if at == (lat, lon) && view.depth(px, FINEST) > view.depth(v.d as usize, FINEST) + 1 {
                        deep = None;
                    }
                }
                // WHY the larger of the two: it is the choice itself (the deepest depth asked for here so far), no bound on either.
                let d = deep.filter(|(at, _)| *at == (lat, lon)).map_or(v.d as usize, |(_, px)| px.max(v.d as usize));
                // Held for this place at the depth this size wants: the same scan costs one spans document.
                let fits = view.is_some_and(|view| per.held.as_ref().is_some_and(|h| h.at == (lat, lon) && view.depth(d, h.g.deepest) == h.g.depth));
                // One still at a time: while the fetcher has one, the next waits for its answer, which rings.
                if busy.is_none() && (now >= per.not_before || per.tried != Some((lat, lon)) || (!fits && !per.refused) || ((came || net_came) && per.refused)) {
                    per.tried = Some((lat, lon));
                    let theme = rt::theme();
                    let plane = square::solid(theme[theme::PLANE as usize] & 0xFF_FFFF);
                    let unless = per.held.as_ref().filter(|_| fits).map(|h| h.g.start.clone());
                    // The fetcher is gone only if its thread could not be made, said at the start: then no still comes and the circle keeps what it has.
                    if asks.send(Ask { which, at: (lat, lon), d, view, unless, plane }).is_ok() {
                        busy = Some(which);
                    } else {
                        // Asked no more: with no fetcher every pass would ask again at once.
                        per.not_before = u64::MAX;
                    }
                }
                // While a still is being fetched its answer rings; else the next fetch's tick.
                if busy.is_none() {
                    wake = per.not_before;
                }
            }
        }
        // What the face says changed, or a picture went: drawn again.
        dirty |= before != (per.held.is_some(), per.says);
        let per = &pers[which as usize];
        // The view as it is now: a fetch takes seconds and the circle may have moved.
        let v = rt::view();
        // The day wanted: the shown picture's about this place at the depth the still was drawn at. Another place or depth is another job, and the frames of the last go.
        if let Some(h) = &per.held {
            let mut reels = REELS.lock().unwrap();
            let mut moved = !reels.on || reels.first != which;
            reels.on = true;
            reels.first = which;
            if reels.of.map(|(at, depth, _)| (at, depth)) != Some((h.at, h.g.depth)) {
                // Another depth at the same place: the frames held stand in until the new ones are in. Another place: they are of somewhere else, and go.
                let same_place = reels.of.is_some_and(|(at, _, _)| at == h.at);
                let old = core::mem::take(&mut reels.frames);
                reels.prev = if same_place { old } else { Default::default() };
                reels.of = Some((h.at, h.g.depth, deep.map_or(v.d as usize, |(_, px)| px)));
                reels.job += 1;
                moved = true;
            }
            if moved {
                REEL_JOB.notify_all();
            }
        }
        // The loop plays while the circle is on the glass and the shown picture's reel holds two frames or more about this place: this job's, or until those are in the job before's.
        // The picture's own still need not be held: a tap to a picture whose day is in plays it at once, its still coming behind.
        // `filling`: the frames are this job's own and its day is still coming in from nothing, so they are played once as they come.
        let (frames, filling): (Vec<(f64, Arc<Frame>)>, bool) = {
            let reels = REELS.lock().unwrap();
            let here = place.is_some() && reels.of.map(|(at, _, _)| at) == place;
            let reel = [&reels.frames[which as usize], &reels.prev[which as usize]].into_iter().find(|r| here && r.len() >= 2);
            (reel.map_or(Vec::new(), |r| r.iter().map(|(t, f)| (*t, f.clone())).collect()), here && reels.filling[which as usize] && reels.frames[which as usize].len() >= 2)
        };
        if frames.is_empty() {
            if play.take().is_some() {
                // Back to the still, and the deck's own rate.
                rt::moving(false);
                dirty = true;
            }
        } else {
            let now = ferros_sys::now();
            // Focused (the circle a tap centred), each new square at the next panel frame, as a picture in motion is shown (ferros_puck `call::MOVING`); unfocused, each waits for the deck's own flip, and the display's rate is not this puck's to set.
            rt::moving(v.focused);
            let first = play.is_none();
            let pl = play.get_or_insert(Play { count: v.count, tick: now, period: u64::MAX, gone: 0, scan: 0, reel: 0, at: None, waits: false, told: (0, 0), draws: (0, 0) });
            // More frames came while the circle waited on the newest of a day still coming in: the next is shown now, whatever the panel's count, since a circle that waits draws nothing and so may see no frame shown.
            // Told by the newest frame's time and not the count held: a scan that comes in as the oldest ages out leaves the count as it was (the Pro, 2026-12-31: a day's last entries, a scan each, came for 22 s with the circle still on the frame it waited on).
            let came = filling && pl.waits && pl.at.is_some_and(|at| frames.last().is_some_and(|(t, _)| *t > at));
            // The day came in while the circle waited on its newest frame: the loop goes on from here, and this pass draws so that a frame is shown and the next is heard.
            let on = pl.waits && !filling;
            if first || v.count != pl.count || came || on || dirty {
                if !first && v.count != pl.count {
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
                // A pass for frames that came, with no frame shown since, leaves the count's tick alone: the gap measured from it would be no period.
                if first || v.count != pl.count {
                    (pl.count, pl.tick) = (v.count, now);
                }
                // The panel frames a scan is on for: the scan's sixtieth of a second in periods, to the nearest whole one.
                // WHY at least one: until two frames have been shown at one view the period is not known (the greatest value), the quotient is 0, and the division below would be by 0.
                let each = ((ferros_sys::freq() / LOOP_HZ + pl.period / 2) / pl.period).max(1);
                // The next scan once the one on the glass has been on for its panel frames, and never more than one on at a shown frame: at the deck's own 10 flips a second a scan a flip, none passed over.
                let step_on = (!first && pl.gone >= each) || came || on;
                // The clip is the day and then as long again of its last scan turning into its first (owner, 2026-12-29: "the last and first frame blended over the whole clip duration so it doubles in length", "sine style ramp, not linear").
                // Step s of 2n: the scans in order for the first n, then the blend, the first scan's share (1 - cos(pi u)) / 2 at u = (s - n + 1) / (n + 1), so no step of it is the last scan or the first whole: those are the steps either side.
                let n = frames.len();
                // The reel grew or shrank since the scan on the glass was chosen (a day coming in grows at its end, entry by entry; a new scan ages the oldest out): the loop stays at the scan it showed, found again by its time, or at the same share of the blend.
                // Until 2026-12-30 the step was the count modulo the new length, so every entry that came in threw the picture to another hour of the day (the owner, on the Pro: "it partial loads weird pieces").
                // Found again at every pass, before the step on: a reel of the same count may still have moved under the scan shown (one in at the end, one out at the front).
                if pl.reel != 0 {
                    match pl.at {
                        // The first scan not before the one shown; past the newest (it aged out with the rest), the blend's start.
                        Some(at) => pl.scan = frames.partition_point(|(t, _)| *t < at),
                        None if pl.reel != n => pl.scan = n + (pl.scan % (2 * pl.reel) - pl.reel) * n / pl.reel,
                        None => {}
                    }
                }
                pl.reel = n;
                if step_on {
                    pl.scan += 1;
                    pl.gone = 0;
                }
                // A day still coming in is played once, oldest first, and waits on the newest frame held until the next comes; the loop and its blend begin when the day is in.
                // WHY the lesser: the wait itself, the newest frame held being the last there is to show; without it the count would run on into the blend back to the first.
                if filling {
                    pl.scan = pl.scan.min(n - 1);
                }
                let step = pl.scan % (2 * n);
                let waits = filling && step == n - 1;
                // Waiting, with that frame on the glass at this view already: nothing new to draw.
                let skip = waits && pl.waits && drawn == Some(still(v)) && !dirty;
                pl.waits = waits;
                pl.at = (step < n).then(|| frames[step].0);
                let (frame, to) = if step < n {
                    (&frames[step].1, None)
                } else {
                    let u = (step - n + 1) as f32 / (n + 1) as f32;
                    // The share as a part of 2^16, floored: u is strictly between 0 and 1 by the steps' count, so the share is too.
                    (&frames[n - 1].1, Some((&frames[0].1, ((0.5 - 0.5 * (core::f32::consts::PI * u).cos()) * (1u32 << 16) as f32) as u32)))
                };
                if !skip {
                    let dark = frame.darkness();
                    let dark_to = to.map(|(f, _)| f.darkness());
                    let theme = rt::theme();
                    let plane = square::solid(theme[theme::PLANE as usize] & 0xFF_FFFF);
                    let began = std::time::Instant::now();
                    let status = rt::show_with(link, &v, |px, n, turn| {
                        let base = px.as_mut_ptr() as usize;
                        rt::stripes(n, &|y0, y1| {
                            // SAFETY: rows y0 to y1 of the n by n square, which `stripes` hands to one call only; no other stripe touches them, and `px` outlives `stripes`, which returns once every stripe has run.
                            let rows = unsafe { core::slice::from_raw_parts_mut((base as *mut u64).add(y0 * n), (y1 - y0) * n) };
                            match (to, &dark_to) {
                                (Some((first, share)), Some(dark_to)) => frame.rows_between(first, share, &dark, dark_to, plane, rows, n, y0, y1, turn),
                                _ => frame.rows(&dark, plane, rows, n, y0, y1, turn),
                            }
                        });
                        // The crosshairs over the place, once the stripes are all in.
                        cross(px, n);
                    });
                    pl.draws = (pl.draws.0 + 1, pl.draws.1 + began.elapsed().as_micros() as u64);
                    if status.is_some() {
                        glass = Some(which);
                        drawn = Some(still(v));
                        dirty = false;
                        shown = true;
                        if let Some((at, _)) = tap_at.take() {
                            println!("sat: A#{} ms from the tap to a scan of the {which:?} loop on the glass", at.elapsed().as_millis());
                        }
                    }
                    // Inside the draw's branch: a draw has just been counted, so the mean below never divides by none (0.1.31 told this outside it, and a pass that waited and drew nothing divided by zero, the Pro, 2026-12-30).
                    // Said when the scans held or the panel frames each is on for change, with what the draws since took.
                    if !first && pl.told != (frames.len(), each) {
                        pl.told = (frames.len(), each);
                        println!("sat: the loop: A#{} scans held, each on for A#{each} panel frames of A#{} us; A#{} draws since, A#{} us each", frames.len(), pl.period * 1_000_000 / ferros_sys::freq(), pl.draws.0, pl.draws.1 / pl.draws.0);
                        pl.draws = (0, 0);
                    }
                }
            }
        }
        // The picture on the glass wears a pie while the still of the one wanted now is fetched and nothing of that one is held: the share of its cells asked for.
        let share = STILL_SHARE.load(std::sync::atomic::Ordering::Acquire);
        // While the fetcher is still on another picture (it leaves that one at its next fetch), the pie is empty: the look comes with the tap, the share when its own fetch begins.
        let share = if busy == Some(which) { share } else { 0f32.to_bits() };
        let pie = if busy.is_some() && per.held.is_none() { glass.filter(|&g| g != which).and_then(|g| pers[g as usize].held.as_ref()) } else { None };
        dirty |= pie.is_some() && share != pie_drawn;
        if frames.is_empty() && (dirty || drawn != Some(still(v))) {
            let status = match (&per.held, pie, per.says) {
                (Some(h), _, _) => {
                    glass = Some(which);
                    rt::show_with(link, &v, |px, n, turn| still_drawn(&h.picture, h.m, px, n, turn))
                }
                (None, Some(h), _) => {
                    pie_drawn = share;
                    rt::show_with(link, &v, |px, n, turn| loading(&look, &h.picture, h.m, px, n, turn, f32::from_bits(share)))
                }
                (None, None, Some(lines)) => {
                    let mut buf = [0u8; LIST_MAX];
                    let mut w = Writer::new(&mut buf);
                    let size = (ONE >> 3) as u16;
                    let ink = [Colour::theme(theme::TEXT), Colour::theme(theme::TEXT2)];
                    // Two lines about the middle, the second smaller under the first; too long for a list cannot happen with two short lines, and would only leave one out.
                    let _ = w.text(0, -(size as i16), size, ink[0], lines[0]);
                    let _ = w.text(0, size as i16, size - (size >> 2), ink[1], lines[1]);
                    rt::show(link, &v, w.bytes(), &rt::theme(), &mut glyphs)
                }
                (None, None, None) => None,
            };
            if let Some(status) = status {
                if status != 0 {
                    println!("sat: the display answered its square with status A#{status}");
                }
                if let Some((at, _)) = tap_at.take() {
                    let what = match (&per.held, pie, per.says) {
                        (Some(_), _, _) => "its still",
                        (None, Some(_), _) => "the picture before in the loading look",
                        _ => "words",
                    };
                    println!("sat: A#{} ms from the tap to {what} on the glass", at.elapsed().as_millis());
                }
                drawn = Some(still(v));
                dirty = false;
                shown = true;
            }
        }
        // A tap whose first pass put nothing new on the glass: told once, with what stood in the way.
        if let Some((at, false)) = tap_at {
            tap_at = Some((at, true));
            println!("sat: A#{} ms after the tap nothing new is on the glass: the fetcher has {busy:?}, the {which:?} still {}, A#{} scans of its loop, the glass has {glass:?}", at.elapsed().as_millis(), if per.held.is_some() { "held" } else { "not held" }, frames.len());
        }
        // Until the view changes, the place does, or the next fetch is due.
        rt::wait_ticks(seen, wake);
    }
}
