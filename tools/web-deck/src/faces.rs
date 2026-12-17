//! The faces the demo shows, each the device's own drawing code behind `Face`.
//!
//! - **What is the device's**: every pixel (ferros_faces, ferros_puck's `square::paint`, basecalc's dial.rs taken in by path) and every engine (ferros_sky, ferros_tide, basecalc on Spirix).
//! - **What is this file's**: each puck's main loop, which on the device is its binary (payloads/pucks/src/*.rs, std/basecalc/src/puck.rs) and here is a struct holding the same state and calling the same functions with the same arguments.
//! - **The clock is beside this file** (clock.rs): its face is payloads/clock/src/face.rs, taken in by path.
//! - **Units**: a tap and a drag come in pixels from the square's centre, y down, and go to the faces as the display hands them on the device, Q14 of the radius in the face's own frame (`q14`).
//! - **Upright**: `Face` carries no turn, so every square is drawn at the turn (1, 0).

use crate::puck::{Env, Face};
use basecalc::{Role, Span};
use basecalc_kist::calc::{Calc, Shown};
use basecalc_kist::keys::{self, digits, state, Key};
use dial::{label_in, negative, Act, Dial, Kept, Screen, QUICK};
use ferros_faces::timer::{Hit, Timer};
use ferros_faces::{calendar, sky, tide, timer};
use ferros_puck::draw::{next_change, Ctx};
use ferros_puck::square::{self, Theme};
use ferros_puck::{fmt, Full, Writer, LIST_MAX, OSC};
use ferros_sky::{Illumination, MoonDay, Place, SunDay};
use ferros_tide::station::{unit, Catalog, Station};
use ferros_tide::Tide;
use vsf::file_format::{VsfHeader, VsfSection};
use vsf::{EtType, VsfType};

// basecalc's dial as the puck builds it: std/basecalc/src/main.rs has it for ferros alone, so it is taken in here by path, unchanged.
#[allow(dead_code)]
#[path = "../../../std/basecalc/src/dial.rs"]
mod dial;

/// A kept document's section `name`, when the document is whole (its provenance hash holds) and has one: how each puck reads its own value back (payloads/pucks/src/timer.rs `load`, calendar.rs `load`).
fn kept_section(doc: &[u8], name: &str) -> Option<VsfSection> {
    vsf::verification::is_original(doc).ok()?;
    let (h, end) = VsfHeader::decode(doc).ok()?;
    h.sections(doc, end).ok()?.into_iter().find(|s| s.name == name)
}

/// A section's 64-bit float field.
fn kept_float(s: &VsfSection, name: &str) -> Option<f64> {
    s.get_field(name)?.values.iter().find_map(|v| if let VsfType::f6(x) = v { Some(*x) } else { None })
}

/// A section as its puck's whole document, stamped `now`.
fn kept_document(s: VsfSection, now: i64) -> Option<Vec<u8>> {
    vsf::VsfBuilder::new().creation_time_oscillations(now).provenance_only().add_section_direct(s).build().ok()
}

/// Every face the demo has, in deck order.
pub fn all() -> Vec<Box<dyn Face>> {
    vec![Box::new(crate::clock::Clock), Box::new(Sun { wake: f64::NEG_INFINITY }), Box::new(Moon { wake: f64::NEG_INFINITY }), Box::new(TideFace::new()), Box::new(Calendar::new()), Box::new(TimerFace::new()), Box::new(Basecalc::new())]
}

/// The square's turn: upright.
const UP: (f32, f32) = (1., 0.);

/// The circle has room for the fuller face.
/// On the device that is a circle at least half the panel's width across (ferros_puck::rt `View::large`); `Face` says nothing of the panel, so this is the demo's own line, 2^9 pixels.
fn large(d: usize) -> bool {
    d >= 1 << 9
}

/// A length in pixels as Q14 of the radius of a circle `d` pixels across: the frame the device's taps and drag points come in.
fn q14(v: f32, d: usize) -> i16 {
    (v * (1 << 15) as f32 / d as f32) as i16
}

/// The theme's colours a list may name, as ferros_puck::rt `theme` gives them: text, text2, plane, ring, lit.
fn theme(env: &Env) -> Theme {
    let t = &ferros_theme::THEMES[env.theme];
    [t.text, t.text2, t.plane, t.ring, t.lit]
}

/// The earlier of two moments, as two deadlines are joined: both are deadlines, and the first to come is the one to wake for.
fn first(a: f64, b: f64) -> f64 {
    if a < b { a } else { b }
}

/// A face's list drawn into the square, as payloads/pucks common.rs `show` does it: written, drawn at now in the person's zone and base (ferros_puck::rt `show`), and the moment its time-anchored ops next move half a pixel (Eagle seconds, infinity for never).
/// A face too big for its list is a bug in that face, and stops here.
fn show(px: &mut [u64], d: usize, env: &mut Env, face: impl FnOnce(&mut Writer, bool) -> Result<(), Full>) -> f64 {
    let mut buf = [0u8; LIST_MAX];
    let mut w = Writer::new(&mut buf);
    face(&mut w, large(d)).expect("a face did not fit its list");
    let l = w.bytes();
    let now = ferros_faces::osc(env.now);
    let ctx = Ctx { now, zone: env.zone, base: env.base };
    square::paint(px, d, UP, l, &ctx, &theme(env), env.glyphs);
    next_change(l, d as f32 * 0.5, now).map_or(f64::INFINITY, |t| t as f64 / OSC as f64)
}

// ---------------------------------------------------------------- sun and moon

/// The sun puck (payloads/pucks/src/sun.rs): `wake` is when it next draws, set at each paint as its loop sets its wait.
struct Sun {
    wake: f64,
}

impl Face for Sun {
    fn name(&self) -> &'static str {
        "sun"
    }
    fn paint(&mut self, px: &mut [u64], d: usize, env: &mut Env) {
        let (now, p) = (env.now, env.place);
        let day = SunDay::around(now, p, env.zone as f64);
        let next = show(px, d, env, |w, focus| sky::sun(w, &day, focus));
        self.wake = first(ferros_sky::next_deadline(now, p, day.end), next);
    }
    fn deadline(&self, _d: usize, _env: &Env) -> f64 {
        self.wake
    }
}

/// The moon puck (payloads/pucks/src/moon.rs).
struct Moon {
    wake: f64,
}

/// When the share shown as a whole percent next changes, after `now` (moon.rs `percent_turns`, the same arithmetic).
fn percent_turns(now: f64, p: Place) -> f64 {
    let f0 = Illumination::at(now, p).fraction * 100.;
    let dt = (1 << 10) as f64;
    let rate = (Illumination::at(now + dt, p).fraction * 100. - f0) / dt;
    let next = if rate >= 0. { libm::floor(f0 + 0.5) + 0.5 } else { libm::ceil(f0 - 0.5) - 0.5 };
    // WHY: the floor of a minute is moon.rs's own, since at full and new the rate passes thru zero and the time to the next boundary grows without bound or divides by nothing.
    now + ((next - f0) / rate).abs().max(60.)
}

impl Face for Moon {
    fn name(&self) -> &'static str {
        "moon"
    }
    fn paint(&mut self, px: &mut [u64], d: usize, env: &mut Env) {
        let (now, p) = (env.now, env.place);
        let day = MoonDay::around(now, p, env.zone as f64);
        let next = show(px, d, env, |w, focus| sky::moon(w, &day, focus));
        self.wake = first(first(ferros_sky::next_deadline(now, p, day.end), percent_turns(now, p)), next);
    }
    fn deadline(&self, _d: usize, _env: &Env) -> f64 {
        self.wake
    }
}

// ---------------------------------------------------------------- tide

/// The tide puck's stations: every document in crates/tide/stations and their catalog, as payloads/pucks build.rs bundles them.
static STATIONS: &[(&str, &[u8])] = &[
    ("1612340", include_bytes!("../../../crates/tide/stations/1612340.tide.vsf")),
    ("8518750", include_bytes!("../../../crates/tide/stations/8518750.tide.vsf")),
    ("9414290", include_bytes!("../../../crates/tide/stations/9414290.tide.vsf")),
    ("9447130", include_bytes!("../../../crates/tide/stations/9447130.tide.vsf")),
];
static CATALOG: &[u8] = include_bytes!("../../../crates/tide/stations/catalog.vsf");

/// The station in use: its index in the catalog, its tide, its scale, its name.
struct Using {
    k: usize,
    tide: Tide,
    scale: (f32, f32),
    name: String,
}

/// The tide puck (payloads/pucks/src/tide.rs): the nearest station in the catalog to the place, the year of sky and tide kept between squares.
struct TideFace {
    catalog: Catalog,
    using: Option<Using>,
    cache: tide::Cache,
    wake: f64,
}

impl TideFace {
    fn new() -> TideFace {
        // The catalog is this build's own data: one that does not read is a bug in the build, and stops here.
        TideFace { catalog: Catalog::parse(CATALOG).expect("the bundled catalog does not read"), using: None, cache: tide::Cache::new(), wake: f64::NEG_INFINITY }
    }
}

impl Face for TideFace {
    fn name(&self) -> &'static str {
        "tide"
    }
    fn paint(&mut self, px: &mut [u64], d: usize, env: &mut Env) {
        let p = env.place;
        let at = unit(p.lat.to_degrees(), p.lon.to_degrees());
        let Some((k, cos)) = self.catalog.nearest(at) else { return };
        if self.using.as_ref().is_none_or(|u| u.k != k) {
            let id = self.catalog.stations[k].id.as_str();
            self.using = STATIONS.iter().find(|(sid, _)| *sid == id).and_then(|(_, doc)| Station::parse(doc).ok()).map(|(s, _)| {
                let (tide, _) = s.tide();
                Using { k, scale: tide::scale(&tide), tide, name: s.name }
            });
        }
        let Some(u) = self.using.as_ref() else { return };
        // WHY: tide.rs's own bound, since rounding can put a dot product of unit vectors a hair past 1, outside acos's domain.
        let distance_m = libm::acos(cos.min(1.)) * 6_371_000.;
        let chart = tide::Chart { tide: &u.tide, scale: u.scale, place: p, now: env.now, zone: env.zone, base: env.base, station: large(d).then_some((u.name.as_str(), distance_m)) };
        tide::paint(px, d, UP, &chart, &mut self.cache, env.glyphs);
        self.wake = tide::deadline(&chart, d);
    }
    fn deadline(&self, _d: usize, _env: &Env) -> f64 {
        self.wake
    }
}

// ---------------------------------------------------------------- calendar

/// The calendar's view (payloads/pucks/src/calendar.rs `View`): the spiral turned to now + `shift` seconds, its days slid by `slide`, `turns` weeks filling the face.
#[derive(Clone, Copy, PartialEq)]
struct View {
    shift: f64,
    slide: f64,
    turns: f64,
}

/// A drag under way (calendar.rs `Drag`): the finger's last point, whether it began in the hole, the view it began from, and the weeks and days it has moved so far.
struct Drag {
    last: (i16, i16),
    hole: bool,
    from: View,
    weeks: f64,
    days: f64,
}

/// The calendar puck (payloads/pucks/src/calendar.rs), its whole face painted here as the puck paints it for a display that takes no fill.
///
/// `Face` says where a finger moved and never that it landed or lifted, so both are read from the moves.
/// A move that does not start where the last one ended is a landing.
/// Each move leaves the settle a lift there would start, and the settle takes a step at each paint no move came before: the first such paint is the lift.
struct Calendar {
    view: View,
    drag: Option<Drag>,
    settle: Option<View>,
    /// A move came since the last paint.
    moved: bool,
    wake: f64,
}

impl Calendar {
    fn new() -> Calendar {
        Calendar { view: View { shift: 0., slide: 0., turns: calendar::TURNS_FIRST as f64 }, drag: None, settle: None, moved: false, wake: f64::NEG_INFINITY }
    }
}

impl Face for Calendar {
    fn name(&self) -> &'static str {
        "calendar"
    }
    fn paint(&mut self, px: &mut [u64], d: usize, env: &mut Env) {
        // The settle, a step per shown frame, until the view is within half a pixel of its target and takes it.
        if self.moved {
            self.moved = false;
        } else if let Some(t) = self.settle {
            let ((shift, slide, turns), landed) = calendar::settle((self.view.shift, self.view.slide, self.view.turns), (t.shift, t.slide, t.turns), 1, d);
            // Landed, the slide's whole weeks go into the shift: the same picture, and the view at rest has no slide.
            self.view = if landed { View { shift: t.shift + t.slide, slide: 0., turns: t.turns } } else { View { shift, slide, turns } };
            if landed {
                self.settle = None;
            }
            // A finger still down goes on from where the settle left the view.
            if let Some(g) = &mut self.drag {
                (g.from, g.weeks, g.days) = (self.view, 0., 0.);
            }
        }
        let chart = calendar::Chart { now: env.now, shift: self.view.shift, slide: self.view.slide, turns: self.view.turns as f32, zone: env.zone, base: env.base, theme: theme(env) };
        calendar::paint(px, d, UP, &chart, env.glyphs, ferros_puck::one);
        // A settling view is drawn at every shown frame.
        self.wake = if self.settle.is_some() { env.now } else { calendar::deadline(&chart, d) };
    }
    fn deadline(&self, _d: usize, _env: &Env) -> f64 {
        self.wake
    }
    fn tap(&mut self, x: f32, y: f32, d: usize, _env: &mut Env) -> bool {
        if !calendar::in_hole(q14(x, d), q14(y, d)) {
            return false;
        }
        // Back to now by the spiral's own turn, the span kept.
        self.settle = Some(View { shift: 0., slide: 0., turns: self.view.turns });
        self.drag = None;
        true
    }
    fn drag(&mut self, from: (f32, f32), to: (f32, f32), d: usize, _env: &mut Env) -> bool {
        let (a, b) = ((q14(from.0, d), q14(from.1, d)), (q14(to.0, d), q14(to.1, d)));
        let mut g = match self.drag.take() {
            Some(g) if g.last == a => g,
            _ => Drag { last: a, hole: calendar::in_hole(a.0, a.1), from: self.view, weeks: 0., days: 0. },
        };
        if g.hole {
            let (weeks, zoom) = calendar::hole_drag(b.0 - g.last.0, b.1 - g.last.1, self.view.turns);
            g.weeks += weeks;
            self.view.turns *= zoom as f64;
        } else {
            let (weeks, days) = calendar::date_drag(g.last, b, self.view.turns);
            g.weeks += weeks;
            g.days += days;
        }
        g.last = b;
        self.view.shift = g.from.shift + g.days * ferros_sky::DAY;
        self.view.slide = g.from.slide + g.weeks * calendar::WEEK;
        self.drag = Some(g);
        // What a lift here settles to: the turn stays where the finger left it, the slide and the span go to whole weeks.
        self.settle = Some(View { shift: self.view.shift, slide: calendar::snap_slide(self.view.slide / calendar::WEEK), turns: calendar::snap_turns(self.view.turns) });
        self.moved = true;
        true
    }
    /// calendar.rs `keep`: the view at rest, which is where a settle under way lands.
    fn kept(&self, now: i64) -> Option<(&'static [u8], Vec<u8>)> {
        let v = self.settle.map_or(self.view, |t| View { shift: t.shift + t.slide, slide: 0., turns: t.turns });
        let mut s = VsfSection::new("calendar");
        s.add_field("shift", VsfType::f6(v.shift));
        s.add_field("turns", VsfType::f6(v.turns));
        Some((b"calendar", kept_document(s, now)?))
    }
    /// calendar.rs `load`, with its checks: a shift must be a time (finite), the weeks on the face a positive one, or the face has no geometry to draw.
    fn restore(&mut self, doc: &[u8]) {
        let Some(s) = kept_section(doc, "calendar") else { return };
        let (Some(shift), Some(turns)) = (kept_float(&s, "shift").filter(|t| t.is_finite()), kept_float(&s, "turns").filter(|t| t.is_finite() && *t > 0.)) else { return };
        self.view = View { shift, slide: 0., turns };
        (self.drag, self.settle) = (None, None);
    }
}

// ---------------------------------------------------------------- timer

/// The time a timer holds before anyone set one: one turn of the dial, a minute (timer.rs `FIRST`).
const FIRST: f64 = 60.;
/// How near the second of two taps on the ring lands to the first to clear, Q14 of the radius: an eighth of it (timer.rs `NEAR`).
const NEAR: i64 = 1 << 11;
/// How far past a moment a deadline is set (timer.rs `PAST`).
const PAST: i64 = OSC >> 20;

/// The timer (timer.rs `Run`): waiting at its time set, running to an end (Eagle oscillations), or paused with its time left.
#[derive(Clone, Copy, PartialEq)]
enum Run {
    Idle,
    Running { end: i128 },
    Paused { left: f64 },
}

/// The stopwatch (timer.rs `Watch`): stopped at a count (seconds), or running since a moment (Eagle oscillations).
#[derive(Clone, Copy, PartialEq)]
enum Watch {
    Stopped { elapsed: f64 },
    Running { since: i64 },
}

/// The timer puck's state (timer.rs `State`, and its methods as they are there).
#[derive(Clone, Copy, PartialEq)]
struct State {
    stopwatch: bool,
    set: f64,
    run: Run,
    watch: Watch,
}

/// Seconds as Eagle oscillations.
fn osc(secs: f64) -> i128 {
    (secs * OSC as f64) as i128
}

impl State {
    fn left(&self, now: i64) -> f64 {
        match self.run {
            Run::Idle => self.set,
            Run::Paused { left } => left,
            Run::Running { end } if end > now as i128 => (end - now as i128) as f64 / OSC as f64,
            Run::Running { .. } => 0.,
        }
    }
    fn done(&self, now: i64) -> bool {
        matches!(self.run, Run::Running { end } if end <= now as i128)
    }
    fn elapsed(&self, now: i64) -> f64 {
        match self.watch {
            Watch::Stopped { elapsed } => elapsed,
            Watch::Running { since } => (now - since) as f64 / OSC as f64,
        }
    }
    /// A tap in the middle: start, pause, start again; a timer that is done starts again for its time set.
    fn toggle(&mut self, now: i64) {
        if self.stopwatch {
            self.watch = match self.watch {
                Watch::Stopped { elapsed } => Watch::Running { since: now - (elapsed * OSC as f64) as i64 },
                Watch::Running { since } => Watch::Stopped { elapsed: (now - since) as f64 / OSC as f64 },
            };
            return;
        }
        let now = now as i128;
        self.run = match self.run {
            Run::Idle => Run::Running { end: now + osc(self.set) },
            Run::Paused { left } => Run::Running { end: now + osc(left) },
            Run::Running { end } if end > now => Run::Paused { left: (end - now) as f64 / OSC as f64 },
            Run::Running { .. } => Run::Running { end: now + osc(self.set) },
        };
    }
    /// Two taps on the ring: the timer back to its time set, waiting; the stopwatch to zero, stopped.
    fn clear(&mut self) {
        if self.stopwatch {
            self.watch = Watch::Stopped { elapsed: 0. };
        } else {
            self.run = Run::Idle;
        }
    }
    /// The finger turned the dial by `d` turns.
    fn turn(&mut self, d: f64, now: i64) {
        match self.run {
            Run::Running { end } if end > now as i128 => {
                let v = timer::turned(self.left(now), d);
                self.set = v;
                self.run = Run::Running { end: now as i128 + osc(v) };
            }
            Run::Paused { left } => {
                let v = timer::turned(left, d);
                self.set = v;
                self.run = Run::Paused { left: v };
            }
            Run::Idle | Run::Running { .. } => {
                self.set = timer::turned(self.set, d);
                self.run = Run::Idle;
            }
        }
    }
}

/// The timer puck (payloads/pucks/src/timer.rs): its state, and the first of two taps on the ring.
struct TimerFace {
    st: State,
    armed: Option<(i16, i16)>,
    wake: f64,
}

impl TimerFace {
    fn new() -> TimerFace {
        TimerFace { st: State { stopwatch: false, set: FIRST, run: Run::Idle, watch: Watch::Stopped { elapsed: 0. } }, armed: None, wake: f64::NEG_INFINITY }
    }
}

impl Face for TimerFace {
    fn name(&self) -> &'static str {
        "timer"
    }
    fn paint(&mut self, px: &mut [u64], d: usize, env: &mut Env) {
        let (st, now, base) = (self.st, ferros_faces::osc(env.now), env.base);
        let (secs, up, share, running, rate) = if st.stopwatch {
            let e = st.elapsed(now);
            // The fill is the current minute's share, sweeping and starting again each minute.
            (e, false, (e % 60. / 60.) as f32, matches!(st.watch, Watch::Running { .. }), 1. / 60.)
        } else {
            let l = st.left(now);
            (l, true, timer::drain(l, st.set), matches!(st.run, Run::Running { .. }) && !st.done(now), 1. / st.set)
        };
        let mut b = [0u8; fmt::OUT];
        let label = fmt::duration(secs, base, up, &mut b);
        let t = Timer { stopwatch: st.stopwatch, share, running, label };
        let next = show(px, d, env, |w, focus| timer::face(w, &t, focus));
        // Running, the earlier of the two moments the face changes: the fill's end half a pixel on, the digits' next reading.
        let own = if running { (now + (first(timer::half_pixel(rate, d as u16), fmt::duration_next(secs, base, up)) * OSC as f64) as i64 + PAST) as f64 / OSC as f64 } else { f64::INFINITY };
        self.wake = first(own, next);
    }
    fn deadline(&self, _d: usize, _env: &Env) -> f64 {
        self.wake
    }
    fn tap(&mut self, x: f32, y: f32, d: usize, env: &mut Env) -> bool {
        let (x, y, now) = (q14(x, d), q14(y, d), ferros_faces::osc(env.now));
        let before = self.st;
        match timer::hit(x, y, large(d)) {
            Hit::Centre => {
                self.armed = None;
                self.st.toggle(now);
            }
            Hit::Mode(stopwatch) => {
                self.armed = None;
                self.st.stopwatch = stopwatch;
            }
            Hit::Rim => match self.armed {
                Some((ax, ay)) if (x as i64 - ax as i64).pow(2) + (y as i64 - ay as i64).pow(2) < NEAR * NEAR => {
                    self.st.clear();
                    self.armed = None;
                }
                _ => self.armed = Some((x, y)),
            },
        }
        self.st != before
    }
    fn drag(&mut self, from: (f32, f32), to: (f32, f32), d: usize, env: &mut Env) -> bool {
        self.armed = None;
        // The stopwatch is not set by hand: a drag on it does nothing.
        if self.st.stopwatch {
            return false;
        }
        let (a, b) = (timer::angle(q14(from.0, d), q14(from.1, d)), timer::angle(q14(to.0, d), q14(to.1, d)));
        self.st.turn(timer::unwrap(a, b), ferros_faces::osc(env.now));
        true
    }
    /// timer.rs `keep`: the mode, the time set, the timer's end or its time left, the stopwatch's start or its count.
    fn kept(&self, now: i64) -> Option<(&'static [u8], Vec<u8>)> {
        let (st, when) = (&self.st, |t: i128| VsfType::e(i64::try_from(t).map_or(EtType::e7(t), EtType::e6)));
        let mut s = VsfSection::new("timer");
        s.add_field("stopwatch", VsfType::u0(st.stopwatch));
        s.add_field("set", VsfType::f6(st.set));
        match st.run {
            Run::Idle => {}
            Run::Running { end } => s.add_field("end", when(end)),
            Run::Paused { left } => s.add_field("left", VsfType::f6(left)),
        }
        match st.watch {
            Watch::Running { since } => s.add_field("since", when(since as i128)),
            Watch::Stopped { elapsed } => s.add_field("elapsed", VsfType::f6(elapsed)),
        }
        Some((b"timer", kept_document(s, now)?))
    }
    /// timer.rs `load`, with its checks: a time set must be a time (finite, more than zero) for the dial to turn it, a time left likewise, a count not negative.
    /// So a timer started before a reload is still running after it, and one whose end passed meanwhile is done.
    fn restore(&mut self, doc: &[u8]) {
        let Some(s) = kept_section(doc, "timer") else { return };
        let when = |name: &str| {
            s.get_field(name)?.values.iter().find_map(|v| match v {
                VsfType::e(EtType::e5(t)) => Some(*t as i128),
                VsfType::e(EtType::e6(t)) => Some(*t as i128),
                VsfType::e(EtType::e7(t)) => Some(*t),
                _ => None,
            })
        };
        let Some(set) = kept_float(&s, "set").filter(|t| t.is_finite() && *t > 0.) else { return };
        let Some(stopwatch) = s.get_field("stopwatch").and_then(|f| f.values.iter().find_map(|v| v.as_u64())) else { return };
        let run = match (when("end"), kept_float(&s, "left").filter(|t| t.is_finite() && *t > 0.)) {
            (Some(end), _) => Run::Running { end },
            (None, Some(left)) => Run::Paused { left },
            (None, None) => Run::Idle,
        };
        let watch = match (when("since").and_then(|t| i64::try_from(t).ok()), kept_float(&s, "elapsed").filter(|t| t.is_finite() && *t >= 0.)) {
            (Some(since), _) => Watch::Running { since },
            (None, Some(elapsed)) => Watch::Stopped { elapsed },
            (None, None) => Watch::Stopped { elapsed: 0. },
        };
        self.st = State { stopwatch: stopwatch != 0, set, run, watch };
        self.armed = None;
    }
}

// ---------------------------------------------------------------- basecalc

/// basecalc as a puck (std/basecalc/src/puck.rs): the calculator, the inner ring's layer (Shift), the outer ring's page of digits, whether the readout was tapped since the last key, and what the dial's last paint kept for the next.
/// Nothing is saved: the puck's vault is the device's.
struct Basecalc {
    calc: Calc,
    layer: usize,
    page: usize,
    copied: bool,
    kept: Kept,
    wake: f64,
}

impl Basecalc {
    fn new() -> Basecalc {
        Basecalc { calc: Calc::default(), layer: 0, page: 0, copied: false, kept: Kept::default(), wake: f64::NEG_INFINITY }
    }

    /// The device's base followed until overridden (the settings layer's base keys).
    fn follow(&mut self, dev: u8) {
        if !self.calc.base_overridden && dev != 0 && self.calc.state.base != dev {
            self.calc.press(Key::Base(dev));
            self.page = 0;
        }
    }

    /// What a key does to the calculator and to the dial's state (puck.rs `act_on`).
    fn act(&mut self, act: Act, dev: u8, dial: &Dial) {
        let base = self.calc.state.base;
        let key = match act {
            Act::Calc(k) => Some(k),
            // The readout: its value copied (on the device the clipboard is only partly built, and it is said for now).
            Act::Copy => {
                self.copied = true;
                None
            }
            Act::Shift => {
                self.layer = (self.layer + 1) % dial.layers;
                None
            }
            Act::BaseNext => {
                self.calc.base_overridden = true;
                let next = QUICK.iter().copied().find(|&b| b > base).unwrap_or(QUICK[0]);
                self.page = 0;
                Some(Key::Base(next))
            }
            Act::BaseDevice => {
                self.calc.base_overridden = false;
                self.page = 0;
                (dev != 0).then_some(Key::Base(dev))
            }
            Act::DigitPage => {
                let per = dial.n - 1;
                self.page = (self.page + 1) % (base as usize).div_ceil(per);
                None
            }
            Act::None => None,
        };
        let Some(k) = key else { return };
        self.copied = false;
        // A key pressed: the first layer again, but for the keys a person presses several times running.
        if !matches!(k, Key::Fewer | Key::More) && act != Act::BaseNext {
            self.layer = 0;
        }
        self.calc.press(k);
    }
}

/// A value's spans as the readout shows them (puck.rs `value_of`): the digits in ferros's glyphs, the rest as written.
fn value_of(spans: &[Span], base: u8) -> String {
    let mut s = String::new();
    for p in spans {
        match p.role {
            Role::LoneInteger | Role::LoneFraction | Role::RealInteger | Role::RealFraction | Role::ImaginaryInteger | Role::ImaginaryFraction => s.push_str(&digits(&p.text, base)),
            Role::Exponent => s.push_str(&negative(&digits(&p.text, base), base)),
            Role::Sign => s.push_str(&negative(&p.text, base)),
            // A result that is no number: Spirix's own marks, with the dial's signs in base twelve (puck.rs, 2026-12-16).
            Role::State => s.push_str(&state(&p.text, base)),
            _ => s.push_str(&p.text),
        }
    }
    s.trim_start().to_string()
}

impl Face for Basecalc {
    fn name(&self) -> &'static str {
        "basecalc"
    }
    fn paint(&mut self, px: &mut [u64], d: usize, env: &mut Env) {
        self.follow(env.base);
        let calc = &self.calc;
        let radix = calc.state.base;
        let dial = Dial::new(radix, self.layer, self.page);
        let expr: String = keys::units(&calc.expr)
            .iter()
            .map(|u| if u.kind == keys::Kind::Digit { digits(u.label, radix) } else { keys::UNITS.iter().find(|w| w.label == u.label).map_or(u.label.to_string(), |w| label_in(*w, radix).to_string()) })
            .collect();
        let (value, error, dim) = match &calc.shown {
            Shown::Nothing => (String::new(), false, false),
            Shown::Preview(s) => (value_of(s, radix), false, true),
            Shown::Value(s) => (value_of(s, radix), false, false),
            Shown::Error(why) => (why.clone(), true, false),
        };
        let screen = Screen { expr: &expr, value: &value, error, dim, base: radix, radians: calc.state.radians, following: !calc.base_overridden, copied: self.copied };
        // The square comes cleared and holds nothing of the last paint (`held` None), so the kept keys are copied in whole; its rows are `d` apart.
        dial::paint(px, d, d, &dial, self.layer, &screen, env.glyphs, &mut self.kept, None, &mut None);
        // Drawn again only for a key pressed or a new size: no deadline of its own.
        self.wake = f64::INFINITY;
    }
    fn deadline(&self, _d: usize, _env: &Env) -> f64 {
        self.wake
    }
    fn tap(&mut self, x: f32, y: f32, d: usize, env: &mut Env) -> bool {
        self.follow(env.base);
        let dial = Dial::new(self.calc.state.base, self.layer, self.page);
        let Some(act) = dial.hit(q14(x, d) as f32 / 16384., q14(y, d) as f32 / 16384.) else { return false };
        self.act(act, env.base, &dial);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The side every test paints at.
    const D: usize = 1 << 8;
    /// Eagle seconds: noon in Seattle's zone, 2026-12-16.
    const NOW: f64 = 1_811_634_140.;

    fn glyphs() -> ferros_glyphs::Glyphs {
        ferros_glyphs::Glyphs::with_arena(ferros_glyphs::FONT, 1 << 15).expect("the typeface loads")
    }

    fn env(glyphs: &mut ferros_glyphs::Glyphs, now: f64) -> Env<'_> {
        Env { now, zone: -8 * 3600, base: 12, place: Place::deg(47.6, -122.3), theme: 0, glyphs }
    }

    fn lit(px: &[u64]) -> usize {
        px.iter().filter(|p| **p >> 48 != 0).count()
    }

    #[test]
    fn every_face_paints() {
        let mut g = glyphs();
        let mut env = env(&mut g, NOW);
        let mut faces = all();
        let names: Vec<_> = faces.iter().map(|f| f.name()).collect();
        assert_eq!(names, ["clock", "sun", "moon", "tide", "calendar", "timer", "basecalc"]);
        for f in &mut faces {
            let mut px = vec![0u64; D * D];
            f.paint(&mut px, D, &mut env);
            let n = lit(&px);
            assert!(n > 0, "{}: nothing drawn", f.name());
            let wake = f.deadline(D, &env);
            assert!(wake > NOW, "{}: its deadline {wake} is not after now", f.name());
            println!("{}: {n} of {} pixels drawn, the next draw in {} s", f.name(), D * D, wake - NOW);
        }
    }

    #[test]
    fn timer_runs_and_turns() {
        let mut g = glyphs();
        let mut env = env(&mut g, NOW);
        let mut t = TimerFace::new();
        let mut px = vec![0u64; D * D];
        t.paint(&mut px, D, &mut env);
        assert_eq!(t.deadline(D, &env), f64::INFINITY);
        // A quarter turn clockwise from the top: 60 s times 60^(1/4).
        assert!(t.drag((0., -100.), (100., 0.), D, &mut env));
        assert!((t.st.set - 60. * timer::seconds(0.25)).abs() < 1e-9);
        // A tap in the middle starts it, and its next draw is then soon.
        assert!(t.tap(0., 0., D, &mut env));
        px.fill(0);
        t.paint(&mut px, D, &mut env);
        let wake = t.deadline(D, &env);
        assert!(wake > NOW && wake < NOW + 1., "running, the next draw is in {} s", wake - NOW);
    }

    #[test]
    fn calendar_drags_and_settles() {
        let mut g = glyphs();
        let mut env = env(&mut g, NOW);
        let mut c = Calendar::new();
        let mut px = vec![0u64; D * D];
        // A drag on the dates, outward along the bottom ray: the days slide and the face does not turn.
        assert!(c.drag((0., 60.), (0., 80.), D, &mut env));
        assert!(c.drag((0., 80.), (0., 100.), D, &mut env));
        assert!(c.view.slide != 0. && c.view.shift == 0.);
        // The paint after a move takes no step; the ones after it settle the slide to whole weeks, folded into the shift.
        let mut paints = 0;
        while c.settle.is_some() {
            px.fill(0);
            c.paint(&mut px, D, &mut env);
            paints += 1;
            assert!(paints < 1 << 7, "the settle does not land");
        }
        assert!(lit(&px) > 0);
        let weeks = c.view.shift / calendar::WEEK;
        assert!(c.view.slide == 0. && weeks == libm::floor(weeks), "at rest {weeks} weeks from now");
        // A tap in the hole goes back to now.
        assert!(c.tap(0., 0., D, &mut env));
        while c.settle.is_some() {
            c.paint(&mut px, D, &mut env);
        }
        assert_eq!(c.view.shift, 0.);
    }

    /// A timer set running and a calendar turned are kept as their pucks keep them, and a new face takes each back: the timer still running to the same end.
    #[test]
    fn the_timer_and_the_calendar_come_back() {
        let mut t = TimerFace::new();
        t.st.set = 300.;
        t.st.toggle(1 << 40);
        let (name, doc) = t.kept(1 << 40).expect("a timer keeps its state");
        assert_eq!(name, b"timer");
        let mut back = TimerFace::new();
        back.restore(&doc);
        assert!(back.st == t.st && matches!(back.st.run, Run::Running { .. }));
        // A document that is not whole changes nothing.
        let mut cut = TimerFace::new();
        cut.restore(&doc[..doc.len() - 1]);
        assert!(cut.st == TimerFace::new().st);
        let mut c = Calendar::new();
        c.view = View { shift: 86400., slide: 0., turns: 8. };
        let (name, doc) = c.kept(1 << 40).expect("a calendar keeps its view");
        assert_eq!(name, b"calendar");
        let mut back = Calendar::new();
        back.restore(&doc);
        assert!(back.view == c.view);
    }

    #[test]
    fn basecalc_takes_keys() {
        let mut g = glyphs();
        let mut env = env(&mut g, NOW);
        let mut b = Basecalc::new();
        let mut px = vec![0u64; D * D];
        b.paint(&mut px, D, &mut env);
        assert_eq!(b.calc.state.base, 12);
        // The dozenal dial's digits are its ring of twelve at a clock's places: a tap at each one's own middle writes it.
        let dial = Dial::new(12, 0, 0);
        let r = D as f32 * 0.5;
        let at = (0..1 << 12).map(|k| k as f32 / (1 << 12) as f32 * core::f32::consts::TAU).flat_map(|a| [0.3f32, 0.4, 0.5, 0.6].map(|rho| (rho * a.sin(), -rho * a.cos()))).find(|p| dial.hit(q14(p.0 * r, D) as f32 / 16384., q14(p.1 * r, D) as f32 / 16384.) == Some(Act::Calc(Key::Digit(7))));
        let (x, y) = at.expect("the dial has a 7");
        assert!(b.tap(x * r, y * r, D, &mut env));
        assert!(!b.calc.expr.is_empty(), "the 7 was written");
        px.fill(0);
        b.paint(&mut px, D, &mut env);
        assert!(lit(&px) > 0);
    }
}
