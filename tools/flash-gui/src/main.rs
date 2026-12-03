//! ferros-flash-gui: the ferros installer as people see it (docs/FLASHER.md "The GUI", docs/BRAND.md).
//! A fluor window on the same library as the ferros-flash CLI: the same detection over nusb, the same signed release, the same VSF run log.
//! Screen 0 is the welcome: the mark, "Consent.", three dim lines, the box that sends this run's log (unticked; ticking it unfolds its two choices and the plain facts), the device silhouette that is the live detector, the honest wipe line.
//! Screen 1, after "Install ferros", says what this does and the steps ahead.
//! Nothing is sent unless the box is ticked: then the run's report goes to fgtw.org at a failure ("only when something fails") or at the run's end ("the whole run"), and the answer shows in a small line at the bottom of whatever screen is up.
//! Everything is drawn front to back into one frame (fluor's `under`): the words first, then the shapes, the glow behind the title, and the near-black canvas last.
//! The glow breathes and the choices unfold with the shown frames (one step a frame, no clock), the silhouette changes on USB events (no poll), and nothing happens on a timer.
//! Usage: ferros-flash-gui [--release <https base or a staged directory>] [--snap <out.vsf>] [--steps] [--pretend <none|noaccess|android|bootloader|ferros>]
//! `--snap` writes the first settled frame as a VSF visual (snap.rs) and keeps running; `--steps` opens on screen 1 and `--pretend` shows a device state in place of the detector (which is not started), both for looking at the screens without a device on the cable.

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod detect;
mod fetch;
mod mark;
mod wall;
mod snap;
mod tick;

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use detect::Device;
use ferros_flash::runlog::{self, Ev, Level, RunLog};
use fluor::canvas::Canvas;
use fluor::coord::Coord;
use fluor::event::{CursorIcon, ElementState, Event, ModifiersState, MouseButton};
use fluor::geom::Viewport;
use fluor::host::WakeSender;
use fluor::host::app::{Context, EventResponse, FluorApp, run_app};
use fluor::host::chrome::{ResizeEdge, get_resize_edge, strip_height};
use fluor::host::chrome_widget::DefaultChrome;
use fluor::host::widget::{Container, Widget, apply_hover, apply_pressed, build_overlay_deltas, dispatch_release};
use fluor::paint::{HIT_NONE, HitId, apply_textbox_glow_bottom, apply_textbox_glow_left, apply_textbox_glow_right, apply_textbox_glow_top, circle_filled, draw_rect, draw_rect_rotated, draw_squircle_rrect, fill_rect};
use fluor::pixel::{Blend, BlendMode, G2t16, Pixel};
use fluor::text::{TextRenderer, TextStyle};
use fluor::widgets::Button;
use mark::{Glow, Mark};
use wall::Wall;
use tick::Tick;

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The mark as the repo keeps it (assets/logo.vsf, tools/logo-vsf from assets/logo.svg): the orb and the front page's mark from the first frame, with no release reached yet; the release's own copy takes over when it comes.
const LOGO: &[u8] = include_bytes!("../../../assets/logo.vsf");
/// Where the release lives unless `--release` names another place (tools/flash/publish.sh).
const BASE: &str = "https://get.ferros.org";

/// A colour from three 8-bit VSF RGB g2t codes, as fluor stores it: α full, darkness the codes' complement ("Claude memories/feedback_vsf_rgb_only.md"; never sRGB).
const fn g2t(r: u32, g: u32, b: u32) -> u32 {
    fluor::theme::dark((r << 16) | (g << 8) | b)
}
/// The canvas: near black, a hair warm.
const BG: u32 = g2t(9, 9, 10);
/// The headline, the sentence and the words inside the silhouette (brighter since 2026-12-03, owner: "Brighter paragraph text").
const TITLE: u32 = g2t(232, 226, 214);
/// The three dim lines.
const BODY: u32 = g2t(150, 146, 138);
/// The bottom line, the log's facts and the answer line.
const QUIET: u32 = g2t(104, 102, 98);
/// The one warm glow.
const GLOW: u32 = g2t(232, 150, 64);
/// The glow behind the mark: VSF red, the primary itself (owner, 2026-11-30: "VSF red for the glow behind the logo").
const MARK_GLOW: u32 = g2t(255, 0, 0);
/// The arrow from the mark to the device: VSF green, the primary.
const ARROW: u32 = g2t(0, 255, 0);
const GREY: u32 = g2t(98, 98, 100);
const AMBER: u32 = g2t(216, 152, 48);
const WARM: u32 = g2t(228, 178, 120);
const ORANGE: u32 = g2t(238, 120, 28);
/// The button's resting fill, the pill as the attest screen has it, a dark warm grey; its hovered and held fills each lighter than the last.
const BUTTON: u32 = g2t(59, 53, 54);
const BUTTON_HOVER: u32 = g2t(84, 76, 78);
const BUTTON_HELD: u32 = g2t(118, 108, 110);
/// The veil over the wallpaper, three quarters dark, so the words stay readable on it.
const VEIL: u32 = (((3 << 6) as u32) << 24) | 0x00FF_FFFF;
/// The dot of a ticked box or a chosen radio button: the warm light's own colour, as a fill.
const TICK: u32 = GLOW;

/// The glow's breathing period in shown frames: 2^9 frames, a slow breath at a desktop's rate.
const BREATH_FRAMES: u32 = 1 << 9;

/// What the window's threads send it: a detector change, the release, the answer to a sent log.
enum UserEvent {
    Device(Device),
    Release(Result<fetch::Fetched, String>),
    /// The wallpaper drawn at a size (wall.rs).
    Wall(Wall),
    Sent(Result<[u8; 32], String>),
}

#[derive(Clone, Copy, PartialEq)]
enum Screen {
    Welcome,
    Steps,
}

/// The box's two choices (the owner, 2026-11-28): send at each failure, or once at the run's end.
#[derive(Clone, Copy, PartialEq)]
enum When {
    Fails,
    Whole,
}

impl When {
    fn words(self) -> &'static str {
        match self {
            When::Fails => "only when something fails",
            When::Whole => "the whole run",
        }
    }
    fn id(self) -> &'static str {
        match self {
            When::Fails => "fails",
            When::Whole => "whole",
        }
    }
}

/// The person's consent as it stands, read by the panic hook as well as the window: SEND_NONE unless the box is ticked.
static CONSENT: AtomicU8 = AtomicU8::new(SEND_NONE);
const SEND_NONE: u8 = 0;
const SEND_FAILS: u8 = 1;
const SEND_WHOLE: u8 = 2;

/// The last send's state, shown in a small line at the bottom of whatever screen is up.
enum Answer {
    Sending,
    Sent([u8; 32]),
    NotSent(String),
}

/// The words the box says next to it, on screen 0.
const CONSENT_WORDS: &str = "Send this run's log if something breaks";
/// The plain facts under the two choices, one short dim line each (docs/BRAND.md "The voice": what it holds and where it goes, said in full).
const FACTS: [&str; 5] = [
    "It goes to fgtw.org/report: one document of what this tool did and what the device answered.",
    "It never holds a handle, a key, a location or your files.",
    "The device's serial is replaced by a short hash.",
    "fgtw.org keeps it 32 days.",
    "Your computer's address is not kept.",
];

/// Everything that takes a click: the chrome's own controls and this window's buttons and boxes.
struct Ui {
    chrome: DefaultChrome<G2t16>,
    /// "Install ferros", present only while a device is seen on the welcome.
    install: Option<Button<G2t16>>,
    /// The box on screen 0, unticked at the start of every run.
    consent: Tick,
    /// Its two choices, unfolded under it while it is ticked; they take hits only then.
    fails: Tick,
    whole: Tick,
}

impl Container for Ui {
    fn visit(&mut self, f: &mut dyn FnMut(&mut dyn Widget)) {
        self.chrome.visit(f);
        if let Some(b) = &mut self.install {
            f(b);
        }
        for t in [&mut self.consent, &mut self.fails, &mut self.whole] {
            f(t);
        }
    }
}

/// The run's log, shared with the panic hook and the threads.
type Log = Arc<Mutex<RunLog>>;

fn platform() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

/// The log, opened as the CLI opens its own: one file a run, the start recorded, a crash recorded before the process ends.
fn open_log() -> Log {
    let start = vsf::eagle_time_oscillations();
    let facts = Ev::info("start", "ferros-flash-gui {} on {}").t(VERSION).t(&platform()).id("tool", VERSION).id("platform", &platform());
    let l = RunLog::create(&runlog::default_dir(), start, facts).unwrap_or_else(|e| {
        eprintln!("ferros-flash-gui: cannot keep a log: {e}");
        std::process::exit(1)
    });
    let path = l.path().to_path_buf();
    let log = Arc::new(Mutex::new(l));
    let hook = log.clone();
    std::panic::set_hook(Box::new(move |p| {
        let at = p.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        let msg = p.payload().downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.payload().downcast_ref::<String>().cloned()).unwrap_or_default();
        if let Ok(mut l) = hook.lock() {
            let _ = l.append(&Ev::error("crash", "the window crashed at {}: {}").t(&at).t(&msg));
            eprintln!("ferros-flash-gui crashed ({msg} at {at}); the log is {}", l.path().display());
        }
        // A crash is a failure and the run's end at once, so either choice covers it.
        // Sent here, on the crashing thread and before the process ends, since no thread outlives the window.
        if CONSENT.load(Ordering::Relaxed) != SEND_NONE {
            let r = post_report(&path);
            if let Ok(mut l) = hook.lock() {
                let _ = l.append(&match &r {
                    Ok(h) => Ev::info("send", "fgtw.org took it").hash("report", h),
                    Err(e) => Ev::error("send", "not sent: {}").t(e),
                });
            }
        }
    }));
    log
}

/// This run's report as it stands, posted to fgtw.org: the report's BLAKE3 when taken, else why not.
fn post_report(path: &std::path::Path) -> Result<[u8; 32], String> {
    let run = std::fs::read(path).map_err(|e| e.to_string())?;
    let doc = runlog::report(&run, &format!("ferros-flash-gui {VERSION} {}", platform()), vsf::eagle_time_oscillations())?;
    // A deadline on the post: from the panic hook it runs on the crashing thread before the process ends, and a stalled connection must not hold the dying window open. 2^4 s, long enough for the report on any live link.
    let agent = ureq::AgentBuilder::new().timeout(std::time::Duration::from_secs(1 << 4)).build();
    let r = agent.post(runlog::REPORT_URL).set("Content-Type", "application/octet-stream").send_bytes(&doc).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    std::io::Read::read_to_end(&mut r.into_reader(), &mut out).map_err(|e| e.to_string())?;
    runlog::reply(&out)
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

/// `c` at a fraction `f` (ZERO to ONE) of its opacity: fluor's `under` takes a colour's darkness and its α apart, so scaling the α alone is the same colour, fainter.
fn fade(c: u32, f: f32) -> u32 {
    ((((c >> 24) as f32 * f) as u32) << 24) | (c & 0xFF_FFFF)
}

fn note(log: &Log, ev: Ev) {
    if let Ok(mut l) = log.lock() {
        let _ = l.append(&ev);
    }
}

/// The window.
struct App {
    ui: Ui,
    hits: HitId,
    proxy: Option<Arc<dyn WakeSender<UserEvent>>>,
    log: Log,
    base: String,
    screen: Screen,
    device: Device,
    mark: Option<Mark>,
    /// The mark again, drawn at the orb's size for the chrome (one Mark holds one size).
    orb: Option<Mark>,
    /// The mark inside the device's ring when the device already runs ferros.
    badge: Option<Mark>,
    /// The glow behind the front page's mark, made once a size.
    mark_glow: Option<Glow>,
    /// The ground (wall.rs), and the size a render is under way at, if one is.
    wall: Option<Wall>,
    wall_at: Option<(usize, usize)>,
    /// The release fetch has answered, one way or the other.
    release_settled: bool,
    /// Shown frames, the glow's phase.
    frame: u32,
    /// The VSF capture still to write, and whether a frame has been drawn since the release settled.
    snap: Option<String>,
    /// The box's choice; it counts only while the box is ticked.
    when: When,
    /// How far the choices under the box have unfolded, ZERO folded to ONE open: each shown frame halves what is left of the way.
    unfold: f32,
    /// A failure was logged while no consent covered it: ticking "only when something fails" sends the run then.
    unsent_fail: bool,
    answer: Option<Answer>,
    viewport: Viewport,
}

/// Where everything sits, from the window's size alone: fractions of the height under the chrome's strip, sizes from the span and the width, never a pixel count.
struct Layout {
    w: f32,
    y0: f32,
    hh: f32,
    span: f32,
    margin: f32,
    body: f32,
    quiet: f32,
}

impl Layout {
    fn of(v: Viewport) -> Layout {
        let (w, h) = (v.width_px as f32, v.height_px as f32);
        let y0 = strip_height(v);
        // Sizes from the effective span, which carries the zoom (Ctrl and plus or minus): the words, the mark and the controls grow with it; the places stay fractions of the window.
        let s = v.effective_span();
        Layout { w, y0, hh: h - y0, span: s, margin: w / (1 << 4) as f32, body: s / 52., quiet: s / 50. }
    }
    fn cx(&self) -> f32 {
        self.w * 0.5
    }
    /// A height fraction under the strip.
    fn y(&self, f: f32) -> f32 {
        self.y0 + self.hh * f
    }
    fn title_size(&self) -> f32 {
        self.span / 9.
    }
    fn mark_side(&self) -> usize {
        (self.span / (1 << 3) as f32) as usize
    }
}

impl App {
    fn new(base: String, snap: Option<String>, screen: Screen, device: Device, log: Log) -> App {
        let mut hits = HIT_NONE;
        let mut chrome = DefaultChrome::with_depth(Viewport::new(1, 1), "ferros flashey tool", None, None, &mut hits);
        // The orb's disc the canvas colour, not the focus white (owner, 2026-11-30: "the white looks like ass"); the mark sits on it.
        chrome.set_orb_tint(fluor::host::chrome::OrbTint::Custom { ring: BG, brighten: false });
        let consent = Tick::new(&mut hits, false, false);
        let fails = Tick::new(&mut hits, true, true);
        let whole = Tick::new(&mut hits, true, false);
        App {
            ui: Ui { chrome, install: None, consent, fails, whole },
            hits,
            proxy: None,
            log,
            base,
            screen,
            device,
            mark: Mark::read(LOGO).ok(),
            orb: Mark::read(LOGO).ok(),
            badge: Mark::read(LOGO).ok(),
            mark_glow: None,
            wall: None,
            wall_at: None,
            release_settled: false,
            frame: 0,
            snap,
            when: When::Fails,
            unfold: 0.,
            unsent_fail: false,
            answer: None,
            viewport: Viewport::new(1, 1),
        }
    }

    /// The buttons for this screen and this device, at this size: made again whenever any of those change (a Button keeps its caches by size, so a fresh one at a new size is the plain way).
    fn place_buttons(&mut self) {
        let l = Layout::of(self.viewport);
        let bh = l.body * 2.4;
        // Present from the start and live once a device is seen (owner, 2026-11-30: the page says what it is for before they plug in; a missing button left them wondering).
        self.ui.install = (self.screen == Screen::Welcome).then(|| {
            let mut b = Button::with_depth(&mut self.hits, l.cx(), l.y(0.845), l.body * 10., bh, l.body * 1.1, "Install ferros");
            b.set_fill(Some(BUTTON));
            // Its hovered and held fills named outright, lighter than the fill (owner's Windows run, 2026-12-03: "mouse hover does not lighten the button", and "sporadic thin speckly bright ringing just at the button edge"): fluor derives them from a custom fill by scaling its darkness up, which on this dark fill lands on black, and the host's overlay then adds that step mod 2^depth to every pixel the button claims, its anti-aliased rim included, where a blend with the near-black ground wraps to a bright speckle. A lightening step wraps only on a pixel brighter than the step, and nothing under the rim is.
            b.set_hover_fill(Some(BUTTON_HOVER));
            b.set_held_fill(Some(BUTTON_HELD));
            b.set_enabled(self.device.seen());
            // Not focused: fluor's focused fill is the theme's own active colour, a dark step from this fill through the same overlay. The live glow is drawn here instead (`button_glow`), the same four smears.
            b
        });
    }

    /// The wallpaper at the window's size, drawn on its thread when none is under way and the one held is another size; the picture comes back as `UserEvent::Wall`.
    fn want_wall(&mut self) {
        let (w, h) = (self.viewport.width_px as usize, self.viewport.height_px as usize);
        if w == 0 || h == 0 || self.wall_at.is_some() || self.wall.as_ref().is_some_and(|k| (k.w, k.h) == (w, h)) {
            return;
        }
        let Some(proxy) = self.proxy.clone() else { return };
        self.wall_at = Some((w, h));
        wall::start(w, h, move |k| {
            let _ = proxy.send(UserEvent::Wall(k));
        });
    }

    /// The chrome's orb from the mark at the orb's own size (owner, 2026-11-30: "use the ferros logo for the top left orb"): the slot is laid out once an icon is there, so a one-pixel icon opens it first, then the mark is drawn at the radius the chrome gives and handed in.
    fn place_orb(&mut self) {
        let Some(m) = &mut self.orb else { return };
        if self.ui.chrome.app_icon.is_none() {
            self.ui.chrome.app_icon = Some(fluor::host::icon::Icon { width: 1, height: 1, pixels: vec![0] });
            self.ui.chrome.resize(self.viewport);
        }
        let Some((_, _, r)) = self.ui.chrome.orb_geometry() else { return };
        let side = (2 * r) as usize;
        if side == 0 || self.ui.chrome.app_icon.as_ref().is_some_and(|i| i.width as usize == side) {
            return;
        }
        m.draw(side);
        // The icon: the mark in front, its red glow under it (the same spread as the page's, a sixteenth of the side a pass), the disc colour last, opaque; the bytes α and the three darknesses at 8 bits from the 16.
        let g = m.glow((side / (1 << 4)).max(1));
        let light = G2t16::from_g2t8(MARK_GLOW).rgb();
        let ground = G2t16::from_g2t8(BG);
        let one = G2t16::ONE as f32;
        let pixels = (0..side * side)
            .map(|i| {
                let (x, y) = (i % side, i / side);
                let a = (g.field[(y + g.pad) * (g.side + 2 * g.pad) + x + g.pad] * one * 0.5) as u32;
                // From empty: the mark's pixel is a paint (straight darkness at its coverage), never an accumulator.
                let p = G2t16::EMPTY.under(m.pixels[i], BlendMode::Normal).under(light.with_alpha(a), BlendMode::Normal).under(ground, BlendMode::Normal);
                let c = p.channels();
                (p.alpha() >> 8) << 24 | (c[0] >> 8) << 16 | (c[1] >> 8) << 8 | (c[2] >> 8)
            })
            .collect();
        self.ui.chrome.app_icon = Some(fluor::host::icon::Icon { width: side as u32, height: side as u32, pixels });
        self.ui.chrome.resize(self.viewport);
    }

    /// The silhouette's colour for the device's state.
    fn device_colour(&self) -> u32 {
        match self.device {
            Device::None | Device::Failed { .. } => GREY,
            Device::NoAccess { .. } => AMBER,
            Device::Android { .. } | Device::Bootloader { .. } => WARM,
            Device::Ferros => ORANGE,
        }
    }

    /// The consent as it stands: none unless the box is ticked, else its choice.
    fn consent(&self) -> Option<When> {
        self.ui.consent.on.then_some(self.when)
    }

    /// A record into the run's log, and a failure (an error of any step but the send's own, so a send that fails does not send again) sent when the person chose "only when something fails".
    fn record(&mut self, ev: Ev) {
        let fail = ev.level() == Level::Error && ev.step() != "send";
        note(&self.log, ev);
        if fail {
            match self.consent() {
                Some(When::Fails) => self.send_log("a failure"),
                _ => self.unsent_fail = true,
            }
        }
    }

    /// The box or a choice changed: the radio buttons follow it, the panic hook sees it, and a failure no consent covered yet goes now if the choice is the failures.
    fn consent_changed(&mut self) {
        self.ui.fails.on = self.when == When::Fails;
        self.ui.whole.on = self.when == When::Whole;
        let c = match self.consent() {
            None => SEND_NONE,
            Some(When::Fails) => SEND_FAILS,
            Some(When::Whole) => SEND_WHOLE,
        };
        CONSENT.store(c, Ordering::Relaxed);
        if self.unsent_fail && self.consent() == Some(When::Fails) {
            self.send_log("a failure before the box was ticked");
        }
    }

    /// The report sent to fgtw.org on its own thread, the answer coming back as a user event; why it is sent goes into the run's own log first.
    fn send_log(&mut self, why: &str) {
        let path = self.log.lock().map(|l| l.path().to_path_buf()).unwrap();
        note(&self.log, Ev::info("send", "sending this run's log to fgtw.org: {}").t(why).id("when", self.when.id()));
        self.unsent_fail = false;
        let Some(proxy) = self.proxy.clone() else { return };
        self.answer = Some(Answer::Sending);
        std::thread::spawn(move || {
            let _ = proxy.send(UserEvent::Sent(post_report(&path)));
        });
    }
}

/// Greedy word wrap by measured width: lines of `words` no wider than `max`, a word wider than that on a line of its own.
fn wrap(text: &mut TextRenderer, words: &str, style: &TextStyle, max: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in words.split_whitespace() {
        let trial = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
        if !line.is_empty() && text.measure_text(&trial, style) > max {
            lines.push(std::mem::take(&mut line));
            line = word.to_string();
        } else {
            line = trial;
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// A soft warm light centred at `(cx, cy)`, `peak` of ONE at its centre, falling as 1 / (1 + d²) with d the elliptical distance in `(sx, sy)`: C∞ everywhere, no edge, no clamp ("GUI continuity" in AGENT.md).
/// Composed under what is already in the canvas, so it lights the words in front of it and nothing behind an opaque pixel.
fn glow(canvas: &mut Canvas<G2t16>, cx: f32, cy: f32, sx: f32, sy: f32, peak: f32, colour: u32) {
    let (w, h) = (canvas.width, canvas.height);
    let light = G2t16::from_g2t8(colour).rgb();
    let peak = peak * G2t16::ONE as f32;
    let (isx, isy) = (1. / sx, 1. / sy);
    canvas.damage.add_bounds(0, 0, w, h);
    for y in 0..h {
        let dy = (y as f32 + 0.5 - cy) * isy;
        let row = &mut canvas.pixels[y * w..(y + 1) * w];
        for (x, px) in row.iter_mut().enumerate() {
            let dx = (x as f32 + 0.5 - cx) * isx;
            // The cast truncates toward zero: a peak below ONE keeps every value inside the α field.
            let a = (peak / (1. + dx * dx + dy * dy)) as u32;
            if a != 0 {
                *px = px.under(light.with_alpha(a), BlendMode::Normal);
            }
        }
    }
}

/// A device's outline as the owner measured it (2026-11-30: "72.5x152.5mm r1cm for the 8a, 76.5x162.5mm r7.5mm for the pro"): (width over height, corner radius over height). Before a device is seen, the mean of the two.
fn shape_of(d: &Device) -> (f32, f32) {
    let akita = (72.5 / 152.5, 10. / 152.5);
    let husky = (76.5 / 162.5, 7.5 / 162.5);
    match d {
        Device::Android { model } | Device::Bootloader { model } if model.contains("8a") => akita,
        Device::Android { model } | Device::Bootloader { model } if model.contains("Pro") => husky,
        _ => ((akita.0 + husky.0) * 0.5, (akita.1 + husky.1) * 0.5),
    }
}

/// A size `x` eased to a ceiling `top`: `top · tanh(x / top)`, which is `x` while `x` is small against `top` and settles under `top` as `x` grows, never past it, C∞ throughout (owner, 2026-11-30: "ease it to max so it doesn't go off the surface"; a mean would still cross the ceiling).
fn eased(x: f32, top: f32) -> f32 {
    top * (x / top).tanh()
}

/// A height the layout leaves for the silhouette, kept positive: `(d + √(d² + e²)) / 2`, which is `d` itself once `d` is a few `e` above zero and falls smoothly toward zero below it, C∞ everywhere (no clamp, AGENT.md "GUI continuity").
/// WHY: the room left is the layout's remainder, and a window much wider than tall (the fonts scale with the width) or the unfolded facts take more than there is, so `d` goes negative.
/// PROOF: at a width three times the height the three lines alone reach past three quarters of it; a negative height would hand the text renderer a negative font size for the silhouette's words.
fn soft_height(d: f32, e: f32) -> f32 {
    (d + (d * d + e * e).sqrt()) * 0.5
}

/// fluor's focus smear (widgets::button, the same numbers): the reach in pixels this seed decays across, as a factor of 256.
fn glow_factor_256(font_size: f32, radius_scale: f32) -> u32 {
    let drop = (1240. / (font_size * radius_scale)) as u32;
    (256. - drop as f32) as u8 as u32
}

/// The live button's glow: fluor's four smears (right and left at a seed of 1/2, top and bottom at 1/4, the reach from the label's size as a Button's own), drawn under the button so the light carries as far as its falloff does.
fn button_glow(canvas: &mut Canvas<G2t16>, cx: f32, cy: f32, bw: f32, bh: f32, font: f32) {
    let (x, y, w, h) = ((cx - bw * 0.5) as isize, (cy - bh * 0.5) as isize, bw as isize, bh as isize);
    let (across, up) = (glow_factor_256(font, 1.5), glow_factor_256(font, 0.75));
    apply_textbox_glow_right(canvas, x, y, w, h, fluor::theme::GLOW_DARK, 0x80, across, None);
    apply_textbox_glow_left(canvas, x, y, w, h, fluor::theme::GLOW_DARK, 0x80, across, None);
    apply_textbox_glow_top(canvas, x, y, w, h, fluor::theme::GLOW_DARK, 0x40, up, None);
    apply_textbox_glow_bottom(canvas, x, y, w, h, fluor::theme::GLOW_DARK, 0x40, up, None);
}

/// Android's green, the robot's own (#A4C639).
const ANDROID: u32 = g2t(164, 198, 57);

/// The Android robot's head, `r` the dome's radius: the dome, two eyes and two antennae, drawn front to back (the eyes in the canvas colour first, then the flat base's mask, the dome, the antennae).
fn android_head(canvas: &mut Canvas<G2t16>, cx: f32, cy: f32, r: f32) {
    let cy_d = cy + r * 0.3;
    for s in [-1., 1.] {
        circle_filled(canvas, (cx + s * r * 0.42) as isize, (cy_d - r * 0.45) as isize, (r * 0.09) as isize, BG, None, None);
    }
    draw_rect(canvas, cx, cy_d + r * 0.6, r * 2.4, r * 1.2, BG, None);
    circle_filled(canvas, cx as isize, cy_d as isize, r as isize, ANDROID, None, None);
    // The antennae lean out at 35 degrees from the dome's top, a tall thin rect each, rotated to lean (fluor's angle runs counter-clockwise).
    let lean = 35f32.to_radians();
    let (sn, cs) = lean.sin_cos();
    for s in [-1., 1.] {
        draw_rect_rotated(canvas, cx + s * 1.2 * r * sn, cy_d - 1.2 * r * cs, r * 0.09, r * 0.5, -s * lean, ANDROID, None);
    }
}

/// A word drawn at `size`, eased to the size at which it would span `room`, so a short word keeps its size and a long one shrinks smoothly, C∞ (AGENT.md "GUI continuity"); the word is never empty, so its measure is above zero.
fn fitted(canvas: &mut Canvas<G2t16>, text: &mut TextRenderer, word: &str, cx: f32, cy: f32, size: f32, room: f32, colour: u32, weight: u16) -> f32 {
    let asked = TextStyle::new(size, colour).weight(weight);
    let size = eased(size, size * room / text.measure_text(word, &asked));
    text.draw_text_center(canvas, word, cx, cy, &TextStyle::new(size, colour).weight(weight), None, None);
    size
}

/// The device silhouette: a soft squircle outline, `stroke` wide, in `colour`, with what runs on the device inside it (owner, 2026-12-03: "the android logo in the device rectangle, or the ferros one if ferros is on it, or fastboot, or whatever options we may encounter", "? if it's not plugged in") and the device's name and state below it ("put the device name below the rectangle").
/// Front to back: the words, the inside's picture, the inside in the canvas colour (so the outline is a ring), then the outline.
fn silhouette(canvas: &mut Canvas<G2t16>, text: &mut TextRenderer, cx: f32, cy: f32, h: f32, device: &Device, colour: u32, badge: Option<&mut Mark>, name_size: f32, shape: (f32, f32)) {
    let w = h * shape.0;
    let stroke = h / (1 << 6) as f32;
    let room = w - stroke * 8.;
    // Below the ring: the name at `name_size` and the state under it, each fitted to twice the ring's width (owner, 2026-12-03: "ixel 8 Pr is all that shows since the words don't wrap inside the device").
    let (name, under) = match device {
        Device::Failed { .. } => ("", ""),
        _ => (device.word(), device.under()),
    };
    let name_y = cy + h * 0.5 + name_size * 1.2;
    let drawn = fitted(canvas, text, name, cx, name_y, name_size, w * 2., colour, 600);
    if !under.is_empty() {
        fitted(canvas, text, under, cx, name_y + drawn * 0.6 + name_size * 0.5, name_size * 0.62, w * 2., BODY, 400);
    }
    // Inside the ring: the OS, or the state.
    match device {
        Device::Android { .. } => android_head(canvas, cx, cy, w * 0.26),
        Device::Ferros => {
            if let Some(m) = badge {
                let side = (w * 0.55) as usize;
                m.draw(side);
                let (x0, y0) = ((cx - side as f32 * 0.5) as usize, (cy - side as f32 * 0.5) as usize);
                let cw = canvas.width;
                for y in 0..side {
                    for x in 0..side {
                        let i = (y0 + y) * cw + x0 + x;
                        canvas.pixels[i] = canvas.pixels[i].under(m.pixels[y * side + x], BlendMode::Normal);
                    }
                }
                canvas.damage.add_bounds(x0, y0, x0 + side, y0 + side);
            }
        }
        Device::Bootloader { .. } => {
            fitted(canvas, text, "fastboot", cx, cy, name_size, room, colour, 600);
        }
        Device::NoAccess { .. } => {
            fitted(canvas, text, "!", cx, cy, name_size * 2.5, room, colour, 600);
        }
        Device::None | Device::Failed { .. } => {
            fitted(canvas, text, "?", cx, cy, name_size * 2.5, room, colour, 600);
        }
    }
    // Each edge placed from the centre in floats and cast once, so the ring is the same width on both sides (an inset of a cast width was a pixel thicker on the right).
    let (x0, x1, y0, y1) = ((cx - w * 0.5) as isize, (cx + w * 0.5) as isize, (cy - h * 0.5) as isize, (cy + h * 0.5) as isize);
    let (ix0, ix1, iy0, iy1) = ((cx - w * 0.5 + stroke) as isize, (cx + w * 0.5 - stroke) as isize, (cy - h * 0.5 + stroke) as isize, (cy + h * 0.5 - stroke) as isize);
    // The corners the device's own, a fraction of its height (`shape`), and circular (power 2): a Pixel's corner is an arc, not the window's squircle.
    let r = h * shape.1;
    draw_squircle_rrect(canvas, ix0, iy0, ix1 - ix0, iy1 - iy0, BG, [r - stroke; 4], 2);
    draw_squircle_rrect(canvas, x0, y0, x1 - x0, y1 - y0, colour, [r; 4], 2);
}

impl FluorApp<G2t16> for App {
    type UserEvent = UserEvent;

    fn title(&self) -> &str {
        "ferros"
    }

    fn initial_size(&self, monitor: (u32, u32)) -> (u32, u32) {
        // A tall card: three quarters of the screen's height, nine tenths as wide as tall.
        let h = monitor.1 * 3 / 4;
        (h * 9 / 10, h)
    }

    fn set_event_proxy(&mut self, proxy: Arc<dyn WakeSender<UserEvent>>) {
        self.proxy = Some(proxy);
    }

    fn init(&mut self, ctx: &mut Context) {
        self.viewport = ctx.viewport;
        self.ui.chrome.resize(ctx.viewport);
        self.place_orb();
        self.place_buttons();
        let Some(proxy) = self.proxy.clone() else { return };
        // A pretended device (`--pretend`) stands in for the detector; otherwise the detector runs for the life of the window.
        if self.device == Device::None {
            let p = proxy.clone();
            detect::start(move |d| p.send(UserEvent::Device(d)).is_ok());
        }
        fetch::start(self.base.clone(), move |r| {
            let _ = proxy.send(UserEvent::Release(r));
        });
        self.want_wall();
    }


    fn on_resize(&mut self, _w: u32, _h: u32, ctx: &mut Context) {
        self.viewport = ctx.viewport;
        self.ui.chrome.resize(ctx.viewport);
        self.place_orb();
        self.place_buttons();
        self.want_wall();
    }

    fn on_event(&mut self, event: &Event, ctx: &mut Context) -> EventResponse {
        match event {
            Event::CursorMoved { x, y } => {
                let hit = self.ui.chrome.hit_at(*x, *y);
                if self.ui.chrome.set_hover(hit) {
                    apply_hover(&mut self.ui, hit);
                    ctx.window.request_redraw();
                }
                EventResponse::Handled
            }
            Event::CursorLeft => {
                if self.ui.chrome.set_hover(HIT_NONE) {
                    apply_hover(&mut self.ui, HIT_NONE);
                    ctx.window.request_redraw();
                }
                EventResponse::Handled
            }
            Event::MouseInput { state: ElementState::Pressed, button: MouseButton::Left } => {
                // Every press goes in the log with what was under it: the one record that tells a dead button from a missed one.
                let hit = self.ui.chrome.hit_at(ctx.cursor_x, ctx.cursor_y);
                note(&self.log, Ev::info("press", "press at {} {} on hit {}").n(ctx.cursor_x as u64).n(ctx.cursor_y as u64).n(hit as u64));
                let edge = get_resize_edge(ctx.viewport, ctx.cursor_x, ctx.cursor_y);
                if edge != ResizeEdge::None {
                    EventResponse::StartResize(edge)
                } else if self.ui.chrome.hit_at(ctx.cursor_x, ctx.cursor_y) == HIT_NONE {
                    EventResponse::StartWindowDrag
                } else {
                    EventResponse::Handled
                }
            }
            _ => EventResponse::Pass,
        }
    }

    fn on_activate(&mut self, hit: HitId, x: Coord, y: Coord, mods: ModifiersState, _ctx: &mut Context) -> EventResponse {
        let r = dispatch_release(&mut self.ui, hit, x, y, mods);
        if self.ui.install.as_mut().is_some_and(|b| b.take_click()) && self.device.seen() {
            note(&self.log, Ev::info("screen", "Install ferros: the steps screen").id("device", self.device.word()));
            self.screen = Screen::Steps;
            self.place_buttons();
            // Today the run ends here: nothing past screen 1 is built ("This build goes no further yet"), so reaching it is the end "the whole run" waits for.
            // When the steps after it are built, this send moves to the real end.
            if self.consent() == Some(When::Whole) {
                self.send_log("the run's end");
            }
        }
        // The consent, each tick and untick recorded in the run's own log as it happens.
        if self.ui.consent.take_click() {
            self.ui.consent.on = !self.ui.consent.on;
            note(
                &self.log,
                if self.ui.consent.on {
                    Ev::info("consent", "the person ticked the box: send this run's log {}").t(self.when.words()).flag("send", true).id("when", self.when.id())
                } else {
                    Ev::info("consent", "the person unticked the box: nothing is sent").flag("send", false)
                },
            );
            self.consent_changed();
        }
        for (picked, when) in [(self.ui.fails.take_click(), When::Fails), (self.ui.whole.take_click(), When::Whole)] {
            if picked && self.when != when {
                self.when = when;
                note(&self.log, Ev::info("consent", "the person chose to send this run's log {}").t(when.words()).flag("send", true).id("when", when.id()));
                self.consent_changed();
            }
        }
        r
    }

    fn on_user_event(&mut self, event: UserEvent, _ctx: &mut Context) -> EventResponse {
        match event {
            UserEvent::Device(d) => {
                let ev = match &d {
                    Device::None => Ev::info("device", "no device on USB"),
                    Device::NoAccess { why } => Ev::warn("device", "a Google device this computer cannot open: {}").t(why),
                    Device::Android { model } => Ev::info("device", "{} in Android").t(model).id("model", model),
                    Device::Bootloader { model } => Ev::info("device", "{} in its bootloader").t(model).id("model", model),
                    Device::Ferros => Ev::info("device", "a device running ferros"),
                    Device::Failed { why } => Ev::error("device", "USB cannot be read: {}").t(why),
                };
                self.record(ev);
                self.device = d;
                self.place_buttons();
            }
            UserEvent::Release(r) => {
                match r {
                    Ok(f) => {
                        let commit: String = f.release.commit.iter().map(|b| format!("{b:02x}")).collect();
                        note(&self.log, Ev::info("release", "the release is signed: channel {}, commit {}, A#{} files").t(&f.release.channel).t(&commit).n(f.release.artefacts.len() as u64).id("channel", &f.release.channel).id("commit", &commit));
                        match f.logo.as_deref().map(Mark::read) {
                            Some(Ok(m)) => {
                                self.mark = Some(m);
                                self.mark_glow = None;
                                // The orb too, drawn again at its size from the release's copy.
                                self.orb = f.logo.as_deref().and_then(|b| Mark::read(b).ok());
                                self.badge = f.logo.as_deref().and_then(|b| Mark::read(b).ok());
                                self.ui.chrome.app_icon = None;
                                self.place_orb();
                            }
                            Some(Err(e)) => note(&self.log, Ev::warn("release", "the mark does not read: {}").t(&e)),
                            None => note(&self.log, Ev::info("release", "no mark in this release")),
                        }
                        match &f.tool {
                            Ok(w) => note(&self.log, Ev::info("tool", "{}").t(w)),
                            Err(e) => note(&self.log, Ev::warn("tool", "the command line tool: {}").t(e)),
                        }
                    }
                    Err(e) => note(&self.log, Ev::warn("release", "no release: {}").t(&e)),
                }
                self.release_settled = true;
            }
            UserEvent::Wall(k) => {
                self.wall = Some(k);
                self.wall_at = None;
                // The window may have changed size while it was drawn.
                self.want_wall();
            }
            UserEvent::Sent(r) => {
                self.answer = Some(match r {
                    Ok(h) => {
                        self.record(Ev::info("send", "fgtw.org took it").hash("report", &h));
                        Answer::Sent(h)
                    }
                    Err(e) => {
                        self.record(Ev::error("send", "not sent: {}").t(&e));
                        Answer::NotSent(e)
                    }
                });
            }
        }
        EventResponse::Handled
    }

    /// Every shown frame: the glow's phase.
    fn wake_at(&self) -> Option<Instant> {
        Some(Instant::now())
    }

    fn tick(&mut self, _ctx: &mut Context) -> bool {
        true
    }

    fn render(&mut self, target: &mut [G2t16], ctx: &mut Context) {
        let (w, h) = (ctx.viewport.width_px as usize, ctx.viewport.height_px as usize);
        self.frame = self.frame.wrapping_add(1);
        let l = Layout::of(ctx.viewport);
        // The chrome first: the window's edge, then its strip and controls, which take their hits before anything of ours.
        self.ui.chrome.rasterize_perimeter(target, w, h, ctx.clip_mask);
        self.ui.chrome.rasterize_chrome(ctx.damage, ctx.text, ctx.clip_mask);
        self.ui.chrome.flatten_chrome_into(target, w, h, None);
        self.ui.chrome.settle_bg();
        apply_pressed(&mut self.ui, ctx.pressed_hit);

        let text = &mut *ctx.text;
        let mut canvas = Canvas::new(target, w, h, &mut *ctx.damage);
        let colour = self.device_colour();
        // The choices under the box unfold while it is ticked and fold while it is not: each shown frame halves what is left of the way, so the motion is smooth and needs no clock.
        let target_unfold = if self.ui.consent.on { 1. } else { 0. };
        self.unfold += (target_unfold - self.unfold) * 0.5;
        let u = self.unfold;
        // The welcome's band: its centre line and the room it has above the sentence (less as the box's choices unfold), the mark's side the harmonic mean of a third of the width and that room, smooth and biased to the smaller.
        let unfolded_now = u * (l.quiet * 1.9 + l.quiet * 1.6 + 5. * l.quiet * 0.85 * 1.45);
        let band_room = (l.y(0.775) - unfolded_now - l.quiet * 2.2 - l.body * 1.6 - l.y(0.06)) - l.body * 2.4;
        let band_cy = l.y(0.06) + band_room * 0.5;
        let (mark_side, mark_cy) = match self.screen {
            // The mark's side a sixth of the effective span, so the zoom scales it with the words (owner, 2026-11-30: "the logo, device and arrow need to scale with the UI stuff"; "half the size"), eased to the third's width and to the room (`eased`) so it never leaves the surface.
            Screen::Welcome => (eased(eased(l.span / 6., l.w / 3. - l.margin), band_room) as usize, band_cy),
            Screen::Steps => (l.mark_side(), l.y(0.085)),
        };
        let mark_cx = match self.screen {
            Screen::Welcome => l.w / 4.,
            Screen::Steps => l.cx(),
        };
        let Ui { chrome, install, consent, fails, whole } = &mut self.ui;
        let hit_map = &mut chrome.hit_test_map;

        // The send's answer, in front, a small line at the bottom of whatever screen is up.
        if let Some(a) = &self.answer {
            let words = match a {
                Answer::Sending => "Sending this run's log.".to_string(),
                Answer::Sent(h) => format!("Sent. Its name at fgtw.org: {}. Quote it to us.", hex(h)),
                Answer::NotSent(e) => format!("Not sent. {}. The log stays on this computer.", e.trim_end_matches('.')),
            };
            let style = TextStyle::new(l.quiet * 0.8, BODY);
            let lines = wrap(text, &words, &style, l.w - 2. * l.margin);
            let step = l.quiet * 0.8 * 1.4;
            // The last line sits a quiet size above the window's bottom edge and the others stack up from it; `words` is never empty, so `lines` is not.
            let mut y = h as f32 - l.quiet * 1.1 - step * (lines.len() as f32 - 1.);
            for line in &lines {
                text.draw_text_center(&mut canvas, line, l.cx(), y, &style, None, None);
                y += step;
            }
        }

        let title_size = match self.screen {
            Screen::Welcome => l.title_size(),
            Screen::Steps => l.title_size() * 0.8,
        };
        // Unfolding lifts the title and its lines by a thirty-second of the height, linear in the unfold, to give the choices room.
        let lift = l.hh * (1. / (1 << 5) as f32) * u;
        let title_cy = match self.screen {
            Screen::Welcome => l.y(0.26) - lift,
            Screen::Steps => l.y(0.16),
        };
        match self.screen {
            Screen::Welcome => {
                // The front page, lean (owner, 2026-11-30: "they're already running the installer so obviously they get what's going on"): the mark, the device as it is seen, one sentence, the button, the log line. The thesis stays on ferros.org, where they came from; the consent that counts is "Erase and install" at the step that erases.
                let q = l.quiet;
                let (side, gap) = (q * 1.1, q * 0.6);
                let style = TextStyle::new(q, BODY);
                let radio = TextStyle::new(q * 0.95, fade(BODY, u));
                let fact = TextStyle::new(q * 0.85, fade(QUIET, u));
                let max = l.w - 2. * l.margin;
                // The choices and the facts under the box rise out of it as it unfolds, lifting the sentence and the box by their height, linear in the unfold; the silhouette gives way above them.
                let fact_lines: Vec<String> = FACTS.iter().flat_map(|words| wrap(text, words, &fact, max)).collect();
                let unfolded = u * (q * 1.9 + q * 1.6 + fact_lines.len() as f32 * q * 0.85 * 1.45);
                let box_y = l.y(0.775) - unfolded;
                let sentence_y = box_y - q * 2.2;
                text.draw_text_center(&mut canvas, "This replaces all things Android, including any data you may have.", l.cx(), sentence_y, &TextStyle::new(l.body, TITLE), None, None);

                let x0 = l.cx() - (side + gap + text.measure_text(CONSENT_WORDS, &style)) * 0.5;
                consent.draw(&mut canvas, text, x0, box_y, side, gap, CONSENT_WORDS, &style, 1., Some(&mut hit_map[..]));
                let (fw, ww) = (text.measure_text(When::Fails.words(), &radio), text.measure_text(When::Whole.words(), &radio));
                let between = q * 2.;
                let rx0 = l.cx() - (2. * (side + gap) + fw + between + ww) * 0.5;
                let radio_y = box_y + u * q * 1.9;
                let ticked = consent.on;
                fails.draw(&mut canvas, text, rx0, radio_y, side, gap, When::Fails.words(), &radio, u, ticked.then_some(&mut hit_map[..]));
                whole.draw(&mut canvas, text, rx0 + side + gap + fw + between, radio_y, side, gap, When::Whole.words(), &radio, u, ticked.then_some(&mut hit_map[..]));
                let mut fy = radio_y + u * q * 1.6;
                for line in &fact_lines {
                    text.draw_text_center(&mut canvas, line, l.cx(), fy, &fact, None, None);
                    fy += u * q * 0.85 * 1.45;
                }

                if let Some(b) = install {
                    let id = b.hit_id();
                    b.render_content_into(&mut canvas, 0., 0., text, None, Some(&mut hit_map[..]), id);
                    // Pressed, it glows as Photon's buttons do: fluor's own four smears, under the button, while the pointer holds it (owner, 2026-12-03: "lighten upon hover and do the Photon style glow when pressed"); hover is its lighter fill.
                    if ctx.pressed_hit == id && self.device.seen() {
                        button_glow(&mut canvas, l.cx(), l.y(0.845), l.body * 10., l.body * 2.4, l.body * 1.1);
                    }
                }
                // The band (owner, 2026-11-30: "the big ferros logo on the left third with the ferros text below it, then a green arrow pointing to the right with the device on the right third"): the mark's word under it, the arrow across the middle third, the device in the right third, all on one centre line in the room above the sentence.
                // The mark and the device at the centres of the halves (owner, 2026-12-01: "center of halves"), the arrow between them.
                let (x_l, x_r) = (l.w / 4., l.w * 3. / 4.);
                // The word under the mark at half again the body size (owner, 2026-11-30: at the title's size it was "MMAASSIIVVEE").
                let word_style = TextStyle::new(l.body * 1.5, TITLE).weight(600);
                text.draw_text_center(&mut canvas, "ferros", x_l, band_cy + mark_side as f32 * 0.5 + l.body * 1.6, &word_style, None, None);
                // The arrow one glyph (owner, 2026-11-30: "is there a unicode symbol for an arrow that isn't ------->"): the heavy round-tipped rightwards arrow, at the title's size, VSF green, centred in the middle third; a glyph, so it zooms as the words do.
                text.draw_text_center(&mut canvas, "\u{279C}", l.cx(), band_cy, &TextStyle::new(l.title_size() * 0.45, ARROW).weight(600), None, None);
                let shape = shape_of(&self.device);
                // The device's height from the span too, eased to the room and to the third's width over its own proportion.
                let sh = eased(eased(l.span * 0.21, band_room), (l.w / 3. - l.margin) / shape.0);
                // The state's word inside at the body size, eased to a seventh of the outline's height so a small outline keeps it inside.
                silhouette(&mut canvas, text, x_r, band_cy, sh, &self.device, colour, self.badge.as_mut(), eased(l.body, sh / 7.), shape);
            }
            Screen::Steps => {
                text.draw_text_center(&mut canvas, "Welcome!", l.cx(), title_cy, &TextStyle::new(title_size, TITLE).weight(600), None, None);
                let body = TextStyle::new(l.body, BODY);
                let mut y = l.y(0.27);
                let max = l.w - 2. * l.margin;
                // Distilled (owner, 2026-12-03: "there's too much"; the Pixel line on a line of its own): what it does, what you need, the steps.
                for words in [
                    "This removes Android, and as much Google as we can, and puts on an operating system that respects you.",
                    "You'll need a Pixel 8a or a Pixel 8 Pro, and a fast cable.",
                ] {
                    for line in wrap(text, words, &body, max) {
                        text.draw_text_center(&mut canvas, &line, l.cx(), y, &body, None, None);
                        y += l.body * 1.6;
                    }
                    y += l.body * 0.8;
                }
                let step = TextStyle::new(l.body, TITLE);
                for line in ["plug in", "turn on unlocking", "unlock on the device (this erases it)", "install", "lock it back", "done"] {
                    text.draw_text_center(&mut canvas, line, l.cx(), y, &step, None, None);
                    y += l.body * 1.5;
                }
                // The owner's line under the steps (2026-11-28), in the quiet style.
                let quiet = TextStyle::new(l.quiet, QUIET);
                y += l.body * 0.4;
                for line in wrap(text, "A fresh OS, a bumpy road. Don't expect it to pair with your DJI goggles and fly your drone today.", &quiet, max) {
                    text.draw_text_center(&mut canvas, &line, l.cx(), y, &quiet, None, None);
                    y += l.quiet * 1.5;
                }
                // The silhouette fills what is left under the words, down to nine tenths of the height.
                let top = y + l.body * 0.4;
                let sh = soft_height(l.y(0.9) - top, l.body * 2.);
                // The ring takes the room less the name and its line below it (three and a half body sizes), kept positive the same way.
                let ring = soft_height(sh - l.body * 3.4, l.body);
                silhouette(&mut canvas, text, l.cx(), top + ring * 0.5, ring, &self.device, colour, self.badge.as_mut(), l.body, shape_of(&self.device));
                text.draw_text_center(&mut canvas, "This build goes no further yet: nothing is written to the device.", l.cx(), l.y(0.935), &TextStyle::new(l.quiet, QUIET), None, None);
            }
        }

        // The mark, under the words, from the release's own logo document: on the front page the centrepiece, as the attest screen's orb is, a third of the span wide with the warm glow breathing behind it; on the steps screen small at the top.
        if let Some(m) = &mut self.mark {
            let side = mark_side;
            m.draw(side);
            // Inside the frame by the layout's own numbers: the side is span/8 and span is at most twice the shorter edge, so half of it is at most an eighth of the height, and the centre sits at the strip (a sixteenth of the span) plus 8.5 % of what is under it, at half the width.
            let (x0, y0) = ((mark_cx - side as f32 * 0.5) as usize, (mark_cy - side as f32 * 0.5) as usize);
            for y in 0..side {
                for x in 0..side {
                    let i = (y0 + y) * w + x0 + x;
                    canvas.pixels[i] = canvas.pixels[i].under(m.pixels[y * side + x], BlendMode::Normal);
                }
            }
            canvas.damage.add_bounds(x0, y0, x0 + side, y0 + side);
        }

        // The one warm glow, breathing with the shown frames (its peak between 1/8 and 1/4 on a sine of the frame count, C∞ in time as in space): behind the big mark on the front page, behind the title on the steps screen.
        let phase = self.frame as f32 * (core::f32::consts::TAU / BREATH_FRAMES as f32);
        let peak = (1. / (1 << 3) as f32) * (1.5 + 0.5 * phase.sin());
        match self.screen {
            // The glow behind the mark: its own coverage spread (Mark::glow, a sixteenth of the side a pass), VSF red, its peak breathing between 3/8 and 1/2.
            Screen::Welcome => {
                if let Some(m) = &self.mark {
                    if self.mark_glow.as_ref().is_none_or(|g| g.side != m.side) {
                        self.mark_glow = Some(m.glow((m.side / (1 << 4)).max(1)));
                    }
                }
                if let Some(g) = &self.mark_glow {
                    let n = g.side + 2 * g.pad;
                    let (x0, y0) = (mark_cx - n as f32 * 0.5, mark_cy - n as f32 * 0.5);
                    let light = G2t16::from_g2t8(MARK_GLOW).rgb();
                    let gain = peak * 3. * G2t16::ONE as f32;
                    let (xa, ya) = (x0.max(0.) as usize, y0.max(0.) as usize);
                    let (xb, yb) = (((x0 + n as f32) as usize).min(w), ((y0 + n as f32) as usize).min(h));
                    canvas.damage.add_bounds(xa, ya, xb, yb);
                    for y in ya..yb {
                        let gy = (y as f32 - y0) as usize;
                        for x in xa..xb {
                            let gx = (x as f32 - x0) as usize;
                            let a = (g.field[gy * n + gx] * gain) as u32;
                            if a != 0 {
                                let i = y * w + x;
                                canvas.pixels[i] = canvas.pixels[i].under(light.with_alpha(a), BlendMode::Normal);
                            }
                        }
                    }
                }
            }
            Screen::Steps => glow(&mut canvas, l.cx(), title_cy, l.w * 0.3, title_size * 2., peak, GLOW),
        }

        // The ground, last: the veil, the wallpaper under it where it has landed (a size behind the window's is stretched to it until the new one comes), then the canvas colour, opaque, so every pixel is finished.
        fill_rect(&mut canvas, 0, 0, w as isize, h as isize, VEIL, None, None);
        if let Some(k) = &self.wall {
            for y in 0..h {
                let row = (y * k.h / h) * k.w;
                for x in 0..w {
                    let i = y * w + x;
                    canvas.pixels[i] = canvas.pixels[i].under(k.pixels[row + x * k.w / w], BlendMode::Normal);
                }
            }
            canvas.damage.add_bounds(0, 0, w, h);
        }
        fill_rect(&mut canvas, 0, 0, w as isize, h as isize, BG, None, None);

        if self.release_settled && self.wall.is_some() {
            if let Some(path) = self.snap.take() {
                match snap::write(&path, target, w, h) {
                    Ok(()) => eprintln!("ferros-flash-gui: the frame is in {path}"),
                    Err(e) => eprintln!("ferros-flash-gui: {e}"),
                }
            }
        }
    }

    fn cursor_for(&self, x: Coord, y: Coord, _ctx: &Context) -> CursorIcon {
        let hit = self.ui.chrome.hit_at(x, y);
        // The inert button (no device seen) takes no pointer (owner, 2026-12-03: "hovering over the install ferros button whilst the device is not plugged in turns it to a hand").
        let inert_button = self.ui.install.as_ref().is_some_and(|b| hit == b.hit_id()) && !self.device.seen();
        if hit != HIT_NONE && !inert_button { CursorIcon::Pointer } else { CursorIcon::Default }
    }

    fn hit_test_map(&mut self) -> Option<(&mut [HitId], usize, usize)> {
        Some(self.ui.chrome.hit_map_mut())
    }

    fn overlay_deltas(&mut self) -> Vec<u32> {
        build_overlay_deltas(&mut self.ui, self.hits as usize + 1)
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut base = BASE.to_string();
    let mut snap = None;
    let mut screen = Screen::Welcome;
    let mut device = Device::None;
    let mut i = 1;
    while i < a.len() {
        match a[i].as_str() {
            "--release" if i + 1 < a.len() => base = a[i + 1].clone(),
            "--snap" if i + 1 < a.len() => snap = Some(a[i + 1].clone()),
            "--steps" => {
                screen = Screen::Steps;
                i += 1;
                continue;
            }
            "--pretend" if i + 1 < a.len() => {
                device = match a[i + 1].as_str() {
                    "noaccess" => Device::NoAccess { why: "pretended".into() },
                    "android" => Device::Android { model: "Pixel 8a".into() },
                    "bootloader" => Device::Bootloader { model: "Pixel 8a".into() },
                    "ferros" => Device::Ferros,
                    _ => Device::None,
                }
            }
            x => {
                eprintln!("ferros-flash-gui: `{x}`? usage: ferros-flash-gui [--release <base>] [--snap <out.vsf>] [--steps]");
                std::process::exit(2)
            }
        }
        i += 2;
    }
    let log = open_log();
    if let Ok(l) = log.lock() {
        eprintln!("ferros-flash-gui: this run's log is {}", l.path().display());
    }
    note(&log, Ev::info("release", "fetching the release from {}").t(&base).id("base", &base));
    run_app(App::new(base, snap, screen, device, log)).expect("the window's event loop");
}
