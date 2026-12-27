//! ferros-flash-gui: the ferros installer as people see it (docs/FLASHER.md "The GUI", docs/BRAND.md).
//! A fluor window on the same library as the ferros-flash CLI: the same detection over nusb, the same signed release, the same VSF run log.
//! Screen 0 is the welcome: the mark, "Consent.", three dim lines, the box that sends this run's log (unticked; ticking it unfolds the plain facts under it), the device silhouette that is the live detector, the honest wipe line.
//! The welcome says the erase above "Install ferros" and what Google's download costs this computer; the press is the person's one go for the whole road, the erase, the install and the lock (the owner, 2026-12-05 night: "they already started the installer, they have been warned"), its free space checked before anything happens.
//! After it, the steps of the agreed road (docs/FLASHER.md, owner 2026-12-04), each a screen driving tools/flash's stations (run.rs) with nothing typed: turn on unlocking (the device in Android, the screen moving on by itself when the device is ready), unlock (the request sent, the device's own screen answered as the words say), install (one progress line), lock it back (the request sent, confirmed on the device's own screen), done.
//! A device found already running ferros goes to the station it stands at (install.rs `resume`); one installed has the release it runs read thru its door (and its bootloader's lock), and the welcome says it is up to date (no button), offers "Lock the bootloader" when it runs the release's own image still unlocked (the lock station the install ends with), or offers "Update to" the release's number, whose press runs the update station (update.rs): the release's boot image handed thru the door, the approve on the device's own screen, the restart on the person's press of Restart (or the device's own), and the done screen naming the ferros the device came back with.
//! The box is one choice (the owner, 2026-12-05: "it's the whole thing or no log"): ticked, the whole run's report goes to fgtw.org once, at the run's end (the done screen, a stop, a crash, or the window closed before either); unticked, nothing is sent from this window.
//! A run that ticked it and never reached fgtw.org (a crash whose send failed, a kill, a power cut) is sent at the next start, its own log marked once taken.
//! The end screens (done, stopped) carry one line, "Log sent to fgtw.org" or "Log not sent"; a stopped run whose box was off has the one send button there is, "Send log", beside it.
//! The done screen, and the welcome of a device running ferros, carry "Save device log": the device's own log read thru its door while its person is attested and kept beside this computer's runs (ferros_flash devlog.rs, docs/FLASHER.md "The device's own log"), for the person to send with their report.
//! Everything is drawn front to back into one frame (fluor's `under`): the words first, then the shapes, the glow behind the title, and the near-black canvas last.
//! Nothing is driven by the clock (the owner, 2026-12-06: "let's not use timers and things for animations. Simple half of last for motion like ferros does is fine but nothing else"): the glow holds one peak, a value that moves (the unfold, the progress bar) goes half its remaining way each shown frame, and a frame is drawn only when something asks for one: an event (a press, a hover, a resize, a thread's word) or a value not yet at its target.
//! The silhouette changes on USB events (nusb's hotplug stream, detect.rs), never on a poll.
//! Usage: ferros-flash-gui [--release <https base or a staged directory>] [--snap <out.vsf>] [--stage <unlocking|unlock|install|lock|done|stop|update|approve|restarting|updated>] [--steps] [--pretend <none|noaccess|android|bootloader|ferros>] [--running <same|commit hex>] [--lock <locked|unlocked|unknown>]
//! `--running` (with `--pretend ferros`) is the commit the pretended device runs, installed: `same` is the one the fetched release's husky boot image was built at (up to date), any other hex another commit (the welcome offers the update); `--lock` is its bootloader as its door says it (unlocked and up to date: the lock offered).
//! `--snap` writes the first settled frame as a VSF visual (snap.rs) and keeps running; `--stage` opens on a step screen with a made-up outcome on it (`--steps` is `--stage unlocking`) and `--pretend` shows a device state in place of the detector (which is not started), both for looking at the screens without a device on the cable; either one runs no station.

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod detect;
mod fetch;
mod mark;
mod run;
mod wall;
mod whole;
mod snap;
mod tick;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use detect::Device;
use ferros_flash::board::Board;
use ferros_flash::fastboot::LockYes;
use ferros_flash::install::{self, Android, Bootloader, Lock, Resume, Stop};
use ferros_flash::release::{Release, Role};
use ferros_flash::runlog::{self, Ev, RunLog};
use ferros_flash::update::{self, Offer, Running};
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
use whole::Whole;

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

/// The warm glow's one peak, 3/16 of ONE (the mean of the breath it replaced, which ran between 1/8 and 1/4 on the clock); the mark's red glow is three times it.
const GLOW_PEAK: f32 = 3. / (1 << 4) as f32;

/// The grid a moving value steps on: ONE is 2^16, so a step of the last unit is under a pixel on any window, and halving the remainder by integer division lands on the target exactly (the remainder 1 halves to 0), as the ferros deck's pages do.
const MOVE_ONE: i32 = 1 << 16;

/// One shown frame of motion: `at` goes half its remaining way to `target`, the half truncated toward zero so it arrives; whether it is still moving after the step.
fn halve(at: &mut i32, target: i32) -> bool {
    *at = target - (target - *at) / 2;
    *at != target
}

/// What the window's threads send it: a detector change, the release, the answer to a sent log.
enum UserEvent {
    Device(Device),
    Release(Result<fetch::Fetched, String>),
    /// The wallpaper drawn at a size (wall.rs).
    Wall(Wall),
    Sent(Result<[u8; 32], String>),
    /// A station's word (run.rs).
    Run(run::Up),
}

/// The welcome, then the steps of the agreed road, one screen each.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Screen {
    Welcome,
    /// The phone in Android: Developer options, OEM unlocking, USB debugging, Allow.
    Unlocking,
    /// The bootloader read and, locked, the unlock request answered on the device's own screen.
    Unlock,
    /// Everything that writes, one progress line.
    Install,
    /// The lock request, confirmed on the device's own screen.
    Lock,
    /// The update road (a device already running ferros, installed): the release's boot image going to the device, one progress line.
    Update,
    /// The approve on the device's own screen, and Restart.
    Approve,
    /// The device restarting into the new ferros.
    Restarting,
    Done,
}

/// The steps as the strip under each step screen's title names them (docs/BRAND.md "The steps", plug in being the welcome's).
const STEPS: [&str; 5] = ["turn on unlocking", "unlock", "install", "lock it back", "done"];
/// The update road's steps, the same strip.
const UPDATE_STEPS: [&str; 4] = ["send", "approve on the device", "restart", "done"];

impl Screen {
    /// The screen's place in its road's steps: `STEPS`, or `UPDATE_STEPS` on the update road (`updating`).
    fn index(self, updating: bool) -> usize {
        match self {
            Screen::Welcome | Screen::Unlocking | Screen::Update => 0,
            Screen::Unlock | Screen::Approve => 1,
            Screen::Install | Screen::Restarting => 2,
            Screen::Lock => 3,
            Screen::Done if updating => 3,
            Screen::Done => 4,
        }
    }
    fn title(self) -> &'static str {
        match self {
            Screen::Welcome => "",
            Screen::Unlocking => "Turn on unlocking",
            Screen::Unlock => "Unlock",
            Screen::Install => "Install",
            Screen::Lock => "Lock it back",
            Screen::Update => "Update",
            Screen::Approve => "Approve on the device",
            Screen::Restarting => "Restart",
            Screen::Done => "Done",
        }
    }
}

/// The words a step screen says, a paragraph each, in the order drawn.
struct Para {
    words: String,
    colour: u32,
    /// One of a list: left-aligned behind a bullet, not centred.
    bullet: bool,
}

fn para(words: impl Into<String>, colour: u32) -> Para {
    Para { words: words.into(), colour, bullet: false }
}

/// The Allow prompt, as the CLI says it.
const ALLOW: &str = "The device is asking \"Allow USB debugging?\": tap Allow (tick \"Always allow from this computer\").";
/// What a phone in Android needs to be asked again after a switch changed nothing on the cable.
const REPLUG: &str = "Unplug the device and plug it back in when that's done.";
/// While the phone is away after the unlock request (the coordinator's words, 2026-12-04).
const AWAY: &str = "Put it back on the cable in its bootloader when it's up (power off, then hold power and volume down).";
/// The unlock's own warning, the guide's words.
/// The device's own prompts at the unlock and the lock (Google's bootloader on the Pixel 8: the choice moved with the volume keys, taken with power; the owner at the unlock station, 2026-12-06).
const UNLOCK_KEYS: &str = "The device restarts into its bootloader and will ask on its own screen. Press Volume Up until it says Unlock the bootloader, then press Power; when it shows Start, press Power again. It wipes and restarts; leave it plugged in.";
const LOCK_KEYS: &str = "The device will ask on its own screen once it restarts. Press Volume Up until it says Lock the bootloader, then press Power; when it shows Start, press Power again. It wipes once more and starts ferros; leave it plugged in.";
const DONE: &str = "ferros is on. The device boots to its attest screen.";
/// The device log's button (docs/FLASHER.md "The device's own log"), and where it sits on the welcome: under the welcome's button, a height fraction under the strip.
const DEVICE_LOG: &str = "Save device log";
const DEVICE_LOG_Y: f32 = 0.92;
/// The update road's words: the approve, what follows it, the restart.
const APPROVE: &str = "Approve the update on the device's screen: type your handle there.";
const APPROVE_THEN: &str = "The device writes the update to its other boot slot and reads it back. When its screen says the update is written, press Restart. Restarting it from its own screen does the same.";
const RESTARTING: &str = "Restarting into the new ferros. Leave the device on the cable.";
/// The welcome's sentence when the update is offered, in place of the install's.
const UPDATE_SENTENCE: &str = "An update writes ferros's other boot slot only: nothing on the device is erased.";
/// The welcome's sentence when the lock is offered (install.rs `LOCK_WORDS`, shorter): what the lock does, and the erase that comes with it.
const LOCK_SENTENCE: &str = "Locking makes the device start only ferros signed with the ferros key; the device erases itself once more as it locks.";
/// The done screen's line after the lock alone.
const LOCKED: &str = "The bootloader is locked. The device starts only ferros, signed with the ferros key.";
/// The erase, said on the welcome above "Install ferros", whose press is the consent (the owner, 2026-12-05 night).
const ERASE_WARNING: &str = "This turns your phone into a device. Installing erases it: every app, photo and file on it goes, and so does calling and texting, 911 and every other emergency number included. ferros places no calls. Copy off anything you want to keep, then press Install.";

/// The box as it stands, read by the panic hook as well as the window: true while it is ticked, and then the whole run is sent at its end.
static CONSENT: AtomicBool = AtomicBool::new(false);

/// The last send's state, shown in the end screens' log line.
enum Answer {
    Sending,
    /// Taken; its name (the report's BLAKE3) is in the run's log.
    Sent,
    NotSent(String),
}

/// The words the box says next to it, on screen 0: what is sent and when (the owner's sentence, 2026-12-05).
const CONSENT_WORDS: &str = "Send this run's log to fgtw.org when the run ends, when I close this, or at the next start if it crashed.";
/// The plain facts under the box, one short dim line each (docs/BRAND.md "The voice": what it holds and where it goes, said in full).
const FACTS: [&str; 3] = [
    "One document of what this tool did and what the device answered.",
    "No handle, key, location or file of yours; the device's serial becomes a 32-bit hash.",
    "fgtw.org deletes it after 32 days and never keeps your computer's address.",
];

/// What the welcome says and offers for the device as seen.
enum Welcome {
    /// The install (or its resume): the erase and download lines, "Install ferros".
    Install,
    /// A device running ferros whose release is being read thru its door: no button live yet.
    Reading,
    /// Up to date: the line, no button.
    Current(String),
    /// Another release on the device: the line, and the button's label.
    Update { line: String, label: String },
    /// The release's own image on the device, its bootloader still unlocked: the line, and "Lock the bootloader" (update.rs `Offer::Lock`).
    Lock(String),
}

/// Everything that takes a click: the chrome's own controls and this window's buttons and boxes.
struct Ui {
    chrome: DefaultChrome<G2t16>,
    /// "Install ferros" (or "Update to ..."), on the welcome, live while a device is seen; absent when the device is up to date.
    install: Option<Button<G2t16>>,
    /// "Restart", on the approve screen.
    restart: Option<Button<G2t16>>,
    /// The box on screen 0, unticked at the start of every run.
    consent: Tick,
    /// Which device a ferros device is, asked only when the door must know and the run does not (the door does not name its board).
    akita: Tick,
    husky: Tick,
    /// "Send log", beside the stopped screen's log line when the box was off: the only send button there is.
    send: Option<Button<G2t16>>,
    /// "Save device log", on the done screen and on the welcome of a device running ferros: the device's own log kept beside this computer's runs (ferros_flash devlog.rs), live while ferros is on the cable and nothing else holds it.
    device_log: Option<Button<G2t16>>,
}

impl Container for Ui {
    fn visit(&mut self, f: &mut dyn FnMut(&mut dyn Widget)) {
        self.chrome.visit(f);
        if let Some(b) = &mut self.install {
            f(b);
        }
        if let Some(b) = &mut self.send {
            f(b);
        }
        if let Some(b) = &mut self.restart {
            f(b);
        }
        if let Some(b) = &mut self.device_log {
            f(b);
        }
        for t in [&mut self.consent, &mut self.akita, &mut self.husky] {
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
        // A crash is the run's end, so a ticked box sends the run.
        // Sent here, on the crashing thread and before the process ends, since no thread outlives the window.
        if CONSENT.load(Ordering::Relaxed) {
            answered(&hook, &post_report(&path));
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

/// A send's answer into the run's log, on the disk before anyone is told: the taken record (step `send`, its `report` hash) is what marks a run as sent (`taken`).
fn answered(log: &Log, r: &Result<[u8; 32], String>) {
    note(
        log,
        match r {
            Ok(h) => Ev::info("send", "fgtw.org took it").hash("report", h),
            Err(e) => Ev::error("send", "not sent: {}").t(e),
        },
    );
}

/// A record's own section, for its typed fields.
fn section(raw: &[u8]) -> Option<vsf::VsfSection> {
    let (_, end) = vsf::VsfHeader::decode(raw).ok()?;
    let mut p = end;
    vsf::VsfSection::parse(raw, &mut p).ok()
}

/// Whether a run is owed its send: its last word on sending (the last record with a `send` flag: a tick, an untick, a close, the "Send log" button, the CLI's yes or no) was yes, and its last `send` step record is not fgtw.org's taken answer (the one with the `report` hash).
/// Fields, never the records' words: a record's kind is its `step`, the person's word its `send` flag, and the hash is there only on a taken send.
fn owed(run: &[u8]) -> bool {
    let (recs, _) = runlog::read(run);
    let secs: Vec<(&str, Option<vsf::VsfSection>)> = recs.iter().map(|r| (r.step.as_str(), section(&r.raw))).collect();
    let yes = secs.iter().rev().find_map(|(_, s)| s.as_ref()?.get_field("send").map(|f| matches!(f.values.first(), Some(vsf::VsfType::u0(true)))));
    let taken = secs.iter().rev().find(|(step, _)| *step == "send").is_some_and(|(_, s)| s.as_ref().is_some_and(|s| s.get_field("report").is_some()));
    yes == Some(true) && !taken
}

/// Every earlier run on this computer owed its send (`owed`), oldest first; `own` (this run) left out.
fn unsent_runs(own: &std::path::Path) -> Vec<std::path::PathBuf> {
    let Ok(dir) = std::fs::read_dir(runlog::default_dir()) else { return Vec::new() };
    let mut runs: Vec<std::path::PathBuf> = dir.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p != own && p.to_string_lossy().ends_with(".log.vsf")).collect();
    // The names are the runs' start times in hex, all the same width: their order is the runs' order.
    runs.sort();
    runs.retain(|p| std::fs::read(p).is_ok_and(|b| owed(&b)));
    runs
}

/// At the start, the earlier runs owed their send (the box ticked, then a crash whose own send failed, a kill or a power cut), sent one after another on their own thread: each taken one marked on its own log first, then named in this run's.
/// The first that fails ends the sweep (fgtw.org or the link is down, and every later one would wait out the same deadline); the rest stay owed for the next start.
fn send_earlier(log: Log) {
    let own = log.lock().map(|l| l.path().to_path_buf()).unwrap();
    std::thread::spawn(move || {
        for p in unsent_runs(&own) {
            let id = p.file_name().map(|n| n.to_string_lossy().trim_end_matches(".log.vsf").to_string()).unwrap_or_default();
            match post_report(&p) {
                Ok(h) => {
                    if let Ok(mut l) = RunLog::append_to(&p) {
                        let _ = l.append(&Ev::info("send", "fgtw.org took it").hash("report", &h));
                    }
                    note(&log, Ev::info("send", "an earlier run's log sent: {}").t(&id).id("run", &id).hash("report", &h));
                }
                Err(e) => {
                    note(&log, Ev::warn("send", "an earlier run's log not sent: {}: {}").t(&id).t(&e).id("run", &id));
                    break;
                }
            }
        }
    });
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
    /// The mark again, drawn fitted inside the chrome's orb circle (one Mark holds one size).
    orb: Option<Mark>,
    /// The orb's circle as the chrome's corner rule lays it, `(cx, cy, r)` in the frame's pixels: where the small mark is drawn into the page.
    orb_at: Option<(isize, isize, isize)>,
    /// The mark inside the device's ring when the device already runs ferros.
    badge: Option<Mark>,
    /// The glow behind the front page's mark, made once a size.
    mark_glow: Option<Glow>,
    /// The ground (wall.rs), and the size a render is under way at, if one is.
    wall: Option<Wall>,
    wall_at: Option<(usize, usize)>,
    /// The release fetch has answered, one way or the other.
    release_settled: bool,
    /// The VSF capture still to write, and whether a frame has been drawn since the release settled.
    snap: Option<String>,
    /// This run's end was sent (the done screen or a stop, the box ticked): a close after it sends nothing more.
    sent_end: bool,
    /// Sends under way: a close waits for them, each bounded by `post_report`'s own deadline (2^4 s).
    sending: Vec<std::thread::JoinHandle<()>>,
    /// How far the facts under the box have unfolded, 0 folded to `MOVE_ONE` open: each shown frame halves what is left of the way (`halve`).
    unfold: i32,
    answer: Option<Answer>,
    viewport: Viewport,
    /// The signed release once fetched, or why not: every station reads it.
    release: Option<Release>,
    release_failed: Option<String>,
    /// A pretended device or stage (`--pretend`, `--stage`): no station runs.
    pretend: bool,
    /// A station is running (run.rs); the next waits for its end.
    job: bool,
    /// The device changed since the screen last acted on it: the phone's state is the button.
    fresh: bool,
    /// The board the run knows the device to be (from Android, the bootloader, or the person's choice).
    board: Option<Board>,
    /// The person pressed "Install ferros" under the erase warning: the one go for the erase, the install and the lock (fastboot.rs `LockYes::install_pressed`).
    pressed: bool,
    /// What the download costs this computer (install.rs `space_words`), for the device as seen; worked out when the device or the release changes, not each frame.
    space: Option<String>,
    /// The free space was checked after the press (`drive`).
    space_checked: bool,
    /// The unlock screen's bootloader as read: `Some(true)` locked, `Some(false)` already unlocked, `None` not read yet.
    locked: Option<bool>,
    /// The bootloader refused unlocking (it sent the device back to Android) and the Android station has not run since: its next run gives the switch's words instead of sending the device straight back to its bootloader; the run after, a replug, asks the bootloader again.
    refused: bool,
    /// What the station last said for the person (the outcome's words), and whether it asks for attention.
    status: Option<(String, bool)>,
    /// The install step running, in the guide's words, the station it is (its line of what to do, `Station::hint`), and its progress: what, and how far (ZERO to ONE).
    step: String,
    station: Option<run::Station>,
    what: String,
    progress: f32,
    /// The bar as drawn, 0 to `MOVE_ONE`: each shown frame half the remaining way to `progress` (`halve`), so it moves smoothly with no clock.
    shown: i32,
    /// The whole run's bar (whole.rs) from the install's (or the update's) start, and as drawn, eased as `shown` is.
    whole: Option<Whole>,
    run_shown: i32,
    /// The run stopped: the Stop's words.
    stop: Option<String>,
    /// The done screen's second line (the lock not offered, and why).
    note_done: Option<String>,
    /// A ferros device whose board the door must know and the run does not.
    need_board: bool,
    /// The board the lock is offered for.
    lock_board: Option<Board>,
    /// Where "Send log" was last placed, for the same reason.
    send_at: [f32; 2],
    /// Where "Restart" was last placed.
    restart_at: [f32; 2],
    /// The welcome button's width, for its glow.
    install_w: f32,
    /// The signed release document as fetched: the update hands this one to the device.
    release_doc: Option<Vec<u8>>,
    /// The releases this computer's runs have read, by commit and number (runlog `releases_known`).
    known: Vec<([u8; 20], u64)>,
    /// What the ferros on the cable runs, read thru its door on the welcome, or why it could not be read; None until read.
    running: Option<Result<Running, String>>,
    /// The run is on the update road.
    updating: bool,
    /// The device left the cable while the approve was waiting (restarted from its own screen): when it comes back, it is read again.
    away: bool,
    /// The done screen's line in place of `DONE`: after an update, the ferros the device came back with; after the lock alone, that it is locked.
    update_done: Option<String>,
    /// The run is the lock alone, pressed on the welcome of an installed device still unlocked.
    lock_only: bool,
    /// `--lock`: the pretended device's bootloader, `None` not said.
    pretend_locked: Option<bool>,
    /// `--running`: the pretended device's commit, `None` within for the release's own.
    pretend_running: Option<Option<[u8; 20]>>,
    /// What "Save device log" last came to (the path, or why not), and whether it asks for attention.
    device_log_said: Option<(String, bool)>,
    /// Where "Save device log" was last placed on the done screen.
    device_log_at: [f32; 2],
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
        // A Custom tint keeps the orb's slot in the chrome's layout (the title starts past it) with no icon handed in; the chrome draws no disc there (`place_orb`), the mark is drawn into the page instead.
        chrome.set_orb_tint(fluor::host::chrome::OrbTint::Custom { ring: BG, brighten: false });
        let consent = Tick::new(&mut hits, false, false);
        let akita = Tick::new(&mut hits, true, false);
        let husky = Tick::new(&mut hits, true, false);
        App {
            ui: Ui { chrome, install: None, restart: None, consent, akita, husky, send: None, device_log: None },
            hits,
            proxy: None,
            log,
            base,
            screen,
            device,
            mark: Mark::read(LOGO).ok(),
            orb: Mark::read(LOGO).ok(),
            orb_at: None,
            badge: Mark::read(LOGO).ok(),
            mark_glow: None,
            wall: None,
            wall_at: None,
            release_settled: false,
            snap,
            sent_end: false,
            sending: Vec::new(),
            unfold: 0,
            answer: None,
            viewport: Viewport::new(1, 1),
            release: None,
            release_failed: None,
            pretend: false,
            job: false,
            fresh: false,
            board: None,
            pressed: false,
            space: None,
            space_checked: false,
            locked: None,
            refused: false,
            status: None,
            step: String::new(),
            station: None,
            what: String::new(),
            progress: 0.,
            shown: 0,
            whole: None,
            run_shown: 0,
            stop: None,
            note_done: None,
            need_board: false,
            lock_board: None,
            send_at: [0.; 2],
            restart_at: [0.; 2],
            install_w: 0.,
            release_doc: None,
            known: Vec::new(),
            running: None,
            updating: false,
            away: false,
            update_done: None,
            lock_only: false,
            pretend_locked: None,
            pretend_running: None,
            device_log_said: None,
            device_log_at: [0.; 2],
        }
    }

    /// The buttons for this screen and this device, at this size: made again whenever any of those change (a Button keeps its caches by size, so a fresh one at a new size is the plain way).
    fn place_buttons(&mut self) {
        let l = Layout::of(self.viewport);
        let bh = l.body * 2.4;
        // Present from the start and live once a device is seen (owner, 2026-11-30: the page says what it is for before they plug in; a missing button left them wondering).
        // "Update to ..." is as wide as its letters ask (a number's dozenal name grows with it), "Install ferros" ten body sizes as before.
        let (label, live, wide) = match self.welcome() {
            Welcome::Install => (Some("Install ferros".to_string()), self.device.seen(), 10.),
            Welcome::Reading => (Some("Install ferros".to_string()), false, 10.),
            Welcome::Current(_) => (None, false, 10.),
            Welcome::Update { label, .. } => {
                let wide = label.len() as f32 * 0.55 + 2.;
                (Some(label), true, wide)
            }
            Welcome::Lock(_) => (Some(update::LOCK_LABEL.to_string()), true, update::LOCK_LABEL.len() as f32 * 0.55 + 2.),
        };
        self.install_w = l.body * wide;
        self.ui.install = (self.screen == Screen::Welcome).then_some(label).flatten().map(|label| {
            let mut b = Button::with_depth(&mut self.hits, l.cx(), l.y(0.845), self.install_w, bh, l.body * 1.1, &label);
            b.set_fill(Some(BUTTON));
            // Its hovered and held fills named outright, lighter than the fill (owner's Windows run, 2026-12-03: "mouse hover does not lighten the button", and "sporadic thin speckly bright ringing just at the button edge"): fluor derives them from a custom fill by scaling its darkness up, which on this dark fill lands on black, and the host's overlay then adds that step mod 2^depth to every pixel the button claims, its anti-aliased rim included, where a blend with the near-black ground wraps to a bright speckle. A lightening step wraps only on a pixel brighter than the step, and nothing under the rim is.
            b.set_hover_fill(Some(BUTTON_HOVER));
            b.set_held_fill(Some(BUTTON_HELD));
            b.set_enabled(live);
            // Not focused: fluor's focused fill is the theme's own active colour, a dark step from this fill through the same overlay. The live glow is drawn here instead (`button_glow`), the same four smears.
            b
        });
        // "Restart" on the approve screen, placed under the words as they are drawn (`render`).
        self.ui.restart = (self.screen == Screen::Approve).then(|| {
            let mut b = Button::with_depth(&mut self.hits, l.cx(), l.y(0.6), l.body * 6., bh, l.body * 1.1, "Restart");
            b.set_fill(Some(BUTTON));
            b.set_hover_fill(Some(BUTTON_HOVER));
            b.set_held_fill(Some(BUTTON_HELD));
            b
        });
        self.restart_at = [0.; 2];
        // "Save device log" on the done screen and on the welcome of a device running ferros (the owner, 2026-12-06: a locked device's person reads its own log); on the welcome under the welcome's button, on the done screen placed under the words as they are drawn (`render`).
        let shown = self.screen == Screen::Done || (self.screen == Screen::Welcome && self.device == Device::Ferros);
        self.ui.device_log = shown.then(|| {
            let mut b = Button::with_depth(&mut self.hits, l.cx(), l.y(DEVICE_LOG_Y), l.body * 9., l.body * 2., l.body * 0.95, DEVICE_LOG);
            b.set_fill(Some(BUTTON));
            b.set_hover_fill(Some(BUTTON_HOVER));
            b.set_held_fill(Some(BUTTON_HELD));
            b.set_enabled(self.device_log_live());
            b
        });
        self.device_log_at = [0.; 2];
        // "Send log" made again at the new sizes, as live as it was.
        if let Some(live) = self.ui.send.take().map(|b| b.is_enabled()) {
            self.offer_send();
            if let Some(b) = &mut self.ui.send {
                b.set_enabled(live);
            }
        }
        self.send_at = [0.; 2];
    }

    /// A screen of the road: logged, its buttons made.
    fn go_to(&mut self, screen: Screen) {
        if self.screen != screen {
            note(&self.log, Ev::info("screen", "{}").t(screen.title()).id("screen", screen.title()));
            self.screen = screen;
            self.place_buttons();
        }
    }

    /// The board the welcome knows the device to be: the run's, else the model the detector read (Android's USB product, the bootloader's answer).
    fn seen_board(&self) -> Option<Board> {
        self.board.clone().or_else(|| match &self.device {
            Device::Android { model, .. } | Device::Bootloader { model } => Board::builtin().into_iter().find(|b| &b.model == model),
            _ => None,
        })
    }

    /// What the welcome says and offers: a device running ferros and installed, its release read, is up to date or offered the update; one being read has no live button; everything else is the install's.
    fn welcome(&self) -> Welcome {
        if self.device != Device::Ferros {
            return Welcome::Install;
        }
        match (&self.running, &self.release) {
            (Some(Ok(r)), Some(rel)) if r.installed => {
                let line = update::offer_words(r, rel, &self.known);
                match update::offer(r, rel) {
                    Offer::Current => Welcome::Current(line),
                    Offer::Lock => Welcome::Lock(line),
                    Offer::Update => Welcome::Update { line, label: update::update_label(rel) },
                }
            }
            (None, Some(_)) if !self.pretend => Welcome::Reading,
            _ => Welcome::Install,
        }
    }

    /// Whether the welcome's button takes a press.
    fn button_live(&self) -> bool {
        match self.welcome() {
            Welcome::Install => self.device.seen(),
            Welcome::Update { .. } | Welcome::Lock(_) => true,
            Welcome::Reading | Welcome::Current(_) => false,
        }
    }

    /// What the update road does with the device as it now is, once per change on the cable: on the welcome, a device running ferros has its release read thru its door (nothing written); on the approve screen, a device that left the cable (restarted from its own screen) and came back is read again.
    fn look(&mut self) {
        if self.pretend || self.job || self.stop.is_some() {
            return;
        }
        match self.screen {
            Screen::Welcome if !self.pressed && self.device == Device::Ferros && self.running.is_none() && self.release.is_some() => {
                if let Some(j) = self.job() {
                    run::version(j, false);
                }
            }
            Screen::Approve if self.away && self.device == Device::Ferros => {
                self.away = false;
                self.status = None;
                self.go_to(Screen::Restarting);
                if let Some(j) = self.job() {
                    run::version(j, true);
                }
            }
            _ => {}
        }
    }

    /// The person pressed "Update to ...": recorded, then the update station on the board the door named, with the release document the window showed.
    fn start_update(&mut self) {
        let label = self.release.as_ref().map(update::update_label).unwrap_or_default();
        note(&self.log, Ev::info("consent", "the person pressed {}").t(&label).flag("update", true));
        self.updating = true;
        self.go_to(Screen::Update);
        if self.pretend {
            return;
        }
        let board = self.running.as_ref().and_then(|r| r.as_ref().ok()).and_then(|r| r.board.clone()).or_else(|| self.board.clone());
        let Some(board) = board else {
            self.stopped(Stop::Mismatch { step: "update", why: "the ferros on this device does not name its board over USB, so its boot image cannot be chosen".into() });
            return;
        };
        if let (Some(doc), Some(j)) = (self.release_doc.clone(), self.job()) {
            run::update(j, doc, board);
        }
    }

    /// The person pressed "Lock the bootloader" on the welcome of an installed device still unlocked: recorded, then the lock station the install ends with (run.rs `lock`: the restart into the bootloader thru the door, the request, the person's answer on the device's own screen, the read-back), on the board the door named.
    fn start_lock(&mut self) {
        note(&self.log, Ev::info("consent", "the person pressed {}").t(update::LOCK_LABEL).flag("lock", true));
        self.lock_only = true;
        let board = self.running.as_ref().and_then(|r| r.as_ref().ok()).and_then(|r| r.board.clone()).or_else(|| self.board.clone());
        self.lock_board = board.clone();
        self.go_to(Screen::Lock);
        if self.pretend {
            self.status = Some((install::LOCK_ASKS.into(), true));
            return;
        }
        let Some(board) = board else {
            self.stopped(Stop::Mismatch { step: "lock", why: "the ferros on this device does not name its board over USB, so its lock cannot be asked".into() });
            return;
        };
        self.status = Some(("Restarting the device into its bootloader.".into(), false));
        if let Some(j) = self.job() {
            run::lock(j, board, LockYes::lock_pressed());
        }
    }

    /// Whether "Save device log" takes a press: ferros on the cable, and nothing else holding it (a station, an earlier read).
    fn device_log_live(&self) -> bool {
        self.device == Device::Ferros && !self.job
    }

    /// The person pressed "Save device log": recorded, then the device's log read thru its door and kept beside this computer's runs (run.rs `device_log`); the device refuses while nobody is attested on it, in its own words.
    fn save_device_log(&mut self) {
        note(&self.log, Ev::info("press", "the person pressed {}").t(DEVICE_LOG));
        if self.pretend {
            self.device_log_said = Some(("Pretended: no device to read.".into(), false));
            return;
        }
        let Some(proxy) = self.proxy.clone() else { return };
        self.job = true;
        if let Some(b) = &mut self.ui.device_log {
            b.set_enabled(false);
        }
        self.device_log_said = Some(("Reading the device's log.".into(), false));
        run::device_log(
            self.log.clone(),
            Arc::new(move |u| {
                let _ = proxy.send(UserEvent::Run(u));
            }),
        );
    }

    /// The person pressed Restart: the device's update read once, the restart sent only when it is written (run.rs `restart`).
    fn restart_pressed(&mut self) {
        note(&self.log, Ev::info("press", "the person pressed Restart"));
        if self.pretend || self.job {
            return;
        }
        self.status = Some(("Asking the device whether the update is written.".into(), false));
        if let Some(j) = self.job() {
            run::restart(j);
        }
    }

    /// The welcome's download line, worked out again for the device as now seen.
    fn size_space(&mut self) {
        self.space = self.release.as_ref().and_then(|r| install::space_words(r, self.seen_board().as_ref()));
    }

    /// The person pressed "Install ferros" under the erase warning: that press is the consent to erase, install and lock, recorded as such; then the road starts from wherever the device stands (`drive` checks the free space for Google's file first).
    fn start(&mut self) {
        note(&self.log, Ev::info("screen", "Install ferros, the device {}").t(self.device.word()).id("device", self.device.word()));
        note(&self.log, Ev::info("consent", "the person pressed Install ferros: erase and install").flag("erase", true));
        self.pressed = true;
        self.go_to(Screen::Unlocking);
        self.fresh = true;
        self.drive();
    }

    /// A job's handle on the window: the run's log, the release, and the way back (each word a user event).
    fn job(&mut self) -> Option<run::Job> {
        let release = self.release.clone()?;
        let proxy = self.proxy.clone()?;
        self.job = true;
        // A station holds the device: "Save device log" waits for its end (`Up::End`).
        if let Some(b) = &mut self.ui.device_log {
            b.set_enabled(false);
        }
        Some(run::Job {
            log: self.log.clone(),
            release,
            base: self.base.clone(),
            tell: Arc::new(move |u| {
                let _ = proxy.send(UserEvent::Run(u));
            }),
        })
    }

    /// What the screen does with the device as it now is, once per change on the cable (the phone's state is the button): a phone with debugging on is read over ADB, a bootloader is read (or, after the yes, unlocked and installed), a device running ferros resumes where it stands.
    /// Nothing runs while a station runs, after a stop, or when pretending; a change seen meanwhile is acted on at the station's end.
    fn drive(&mut self) {
        if self.pretend || self.job || self.stop.is_some() || !self.fresh || !self.pressed || !matches!(self.screen, Screen::Unlocking | Screen::Unlock | Screen::Lock) {
            return;
        }
        if self.release.is_none() {
            match self.release_failed.clone() {
                Some(e) => self.stopped(Stop::Computer(format!("the signed release: {e}"))),
                None => self.status = Some(("Fetching the signed release.".into(), false)),
            }
            return;
        }
        // The free space for Google's file, once, the first time the release is here after the press: short, the run stops before anything is downloaded or erased.
        if !self.space_checked {
            self.space_checked = true;
            let (release, board) = (self.release.clone().unwrap(), self.seen_board());
            if let Err(s) = install::space_check(&release, board.as_ref(), &mut run::Note(self.log.clone())) {
                self.stopped(s);
                return;
            }
        }
        self.fresh = false;
        // The lock follows the install with no question (the owner's road ships locked): sent once the install's job has ended, and again when a device that left the cable comes back; the device's own screen is where the person answers.
        if self.screen == Screen::Lock {
            if let (Device::Bootloader { .. } | Device::Ferros, Some(board)) = (&self.device, self.lock_board.clone()) {
                self.status = Some(("Restarting the device into its bootloader.".into(), false));
                if let Some(j) = self.job() {
                    run::lock(j, board, LockYes::install_pressed());
                }
            }
            return;
        }
        match self.device.clone() {
            Device::Android { adb: true, .. } => {
                self.go_to(Screen::Unlocking);
                self.status = Some(("Reading the device.".into(), false));
                let refused = std::mem::take(&mut self.refused);
                if let Some(j) = self.job() {
                    run::android(j, refused);
                }
            }
            Device::Android { adb: false, .. } => {
                self.go_to(Screen::Unlocking);
                let words = Android::DebuggingOff.words(self.release.as_ref().unwrap());
                self.status = Some((words, true));
            }
            // The press was the go: the bootloader is read and, locked, the unlock request sent in the same job (a device that left the cable after it comes back unlocked and goes on).
            Device::Bootloader { .. } => {
                self.locked = None;
                self.go_to(Screen::Unlock);
                self.status = Some(("Reading its bootloader.".into(), false));
                if let Some(j) = self.job() {
                    run::erase_and_install(j);
                }
            }
            Device::Ferros => {
                self.go_to(Screen::Install);
                if let Some(j) = self.job() {
                    run::resume(j, self.board.clone());
                }
            }
            Device::NoAccess { why } => {
                let words = if cfg!(windows) {
                    format!("Windows cannot open the device yet: it has no driver for it ({why}). Install Google's USB driver (ferros-flash guide offers it), then plug the device back in.")
                } else {
                    format!("This computer sees the device but cannot open it ({why}). On Linux, reaching it without root needs a udev rule for USB vendor 18d1 (most distributions' android-udev package has it).")
                };
                self.status = Some((words, true));
            }
            Device::Failed { why } => self.status = Some((format!("USB cannot be read: {why}."), true)),
            // Unplugged (or restarting): the ring says so, and what the station last said stays.
            Device::None => {}
        }
    }

    /// A station's word.
    fn on_up(&mut self, up: run::Up) {
        use run::Up;
        match up {
            Up::Prompt => self.status = Some((ALLOW.into(), true)),
            Up::Android(out, words) => match out {
                Android::Ready { board, .. } => {
                    self.board = Some(board);
                    self.status = Some((format!("{words} The device is restarting into its bootloader."), false));
                }
                Android::NotABoard { .. } => self.stopped(Stop::Mismatch { step: "android", why: words }),
                // The library's words for OEM unlocking already end on the replug (install.rs `UNLOCK_OFF`), so they stand alone; the Allow question's do not, so the replug follows them.
                Android::UnlockOff { .. } => self.status = Some((words, true)),
                Android::NotAllowed => self.status = Some((format!("{words} {REPLUG}"), true)),
                Android::DebuggingOff => self.status = Some((words, true)),
            },
            Up::Bootloader(out) => match out {
                Bootloader::NotABoard { product } => self.stopped(Stop::Mismatch { step: "name", why: format!("this device answers `{product}`: ferros runs on the Pixel 8a (akita) and the Pixel 8 Pro (husky) only; nothing was written") }),
                Bootloader::Locked { board, able: false } => {
                    self.go_to(Screen::Unlocking);
                    self.status = Some((install::refused_words(&board.model), true));
                    self.refused = true;
                    self.board = Some(board);
                }
                Bootloader::Locked { board, able: true } => {
                    self.board = Some(board);
                    self.locked = Some(true);
                    self.status = None;
                    self.go_to(Screen::Unlock);
                }
                Bootloader::Unlocked { board } => {
                    self.board = Some(board);
                    self.locked = Some(false);
                    self.status = None;
                    self.go_to(Screen::Unlock);
                }
            },
            Up::Unlocking => self.status = Some((install::UNLOCK_ASKS.into(), true)),
            Up::Unlocked => self.status = Some(("Unlocked. The device erased itself.".into(), false)),
            // The device stays in its bootloader after a no on its screen: a replug is the person's ask for another request.
            Up::StillLocked(why) => self.status = Some((format!("The device is still locked ({why}). To be asked again, unplug it and plug it back in."), true)),
            Up::Away => self.status = Some((AWAY.into(), true)),
            Up::Installing => {
                self.status = None;
                // One bar for the whole run: a second start of the install job (the board answered after the door named none) keeps it where it stands.
                if !self.whole.as_ref().is_some_and(|w| w.is_install()) {
                    self.whole = Some(Whole::install());
                }
                self.weigh_base();
                self.go_to(Screen::Install);
            }
            Up::Step(station, words) => {
                self.step = words;
                self.station = Some(station);
                self.what.clear();
                self.progress = 0.;
                self.shown = 0;
                if let Some(w) = &mut self.whole {
                    w.step(station);
                }
            }
            Up::Progress { what, done, total } => {
                // A new element's bar starts empty, not eased back from the last one's end.
                if what != self.what {
                    self.shown = 0;
                }
                if let Some(w) = &mut self.whole {
                    w.progress(&what, done, total);
                }
                self.what = what;
                // WHY: a total of zero (nothing to move) would divide by zero. PROOF: run.rs passes the library's totals through, zero for an empty step.
                self.progress = if total == 0 { 1. } else { done as f32 / total as f32 };
            }
            Up::Door(st, at) => {
                // The board the door names (its state bits): the question below is never asked of such a device.
                if let Some(b) = st.board.clone() {
                    self.ui.akita.on = b.product == "akita";
                    self.ui.husky.on = b.product == "husky";
                    self.board = Some(b);
                }
                self.weigh_base();
                if let Some(w) = &mut self.whole {
                    w.resume(&at);
                }
                if at == Resume::Installed {
                    self.step = format!("This device runs ferros and is installed ({}).", st.words);
                    self.station = None;
                }
            }
            Up::NeedBoard => {
                self.need_board = true;
                self.step = "Which device is this? The ferros on it does not say over USB.".into();
                self.station = None;
            }
            Up::Installed => {
                self.step = "ferros is installed.".into();
                self.station = None;
                self.what.clear();
                if let Some(w) = &mut self.whole {
                    w.all_done();
                }
            }
            // The lock goes as soon as the install's job ends (`drive`).
            Up::LockOffer(board) => {
                self.lock_board = Some(board);
                self.status = None;
                self.fresh = true;
                self.go_to(Screen::Lock);
            }
            Up::Locking => self.status = Some((install::LOCK_ASKS.into(), true)),
            Up::LockNotReady(why) => {
                self.note_done = Some(why);
                self.finish();
            }
            Up::Lock(out) => match out {
                Lock::Locked => {
                    if self.lock_only {
                        self.update_done = Some(LOCKED.into());
                    }
                    self.finish()
                }
                // A no on the device's own screen is the person's answer: the run ends there, unlocked, as the CLI's does; another run asks again.
                Lock::StillUnlocked => {
                    self.note_done = Some("Still unlocked: the lock was declined on the device's screen. ferros runs unlocked; run the installer again to lock it.".into());
                    self.finish();
                }
                Lock::NotReady(why) => {
                    self.note_done = Some(why);
                    self.finish();
                }
            },
            Up::Version(r) => {
                if let Ok(Some(b)) = r.as_ref().map(|r| r.board.clone()) {
                    self.board = Some(b);
                }
                self.running = Some(r);
                self.place_buttons();
            }
            Up::Updating => {
                self.status = None;
                self.whole = Some(Whole::update());
                self.go_to(Screen::Update);
            }
            Up::Approve => {
                self.status = None;
                self.go_to(Screen::Approve);
            }
            Up::NotYet(words) => self.status = Some((words, true)),
            Up::Restarting => {
                self.status = None;
                self.go_to(Screen::Restarting);
            }
            Up::Updated(r) => {
                let after = self.release.as_ref().map(|rel| update::after_words(&r, rel, &self.known));
                self.running = Some(Ok(r));
                match after {
                    Some(Ok(words)) => {
                        self.update_done = Some(words);
                        self.finish();
                    }
                    Some(Err(why)) => self.stopped(Stop::Mismatch { step: "update", why }),
                    None => {}
                }
            }
            Up::DeviceLog(r) => {
                self.device_log_said = Some(match r {
                    Ok(saved) => (format!("Device log saved: {}", saved.path.display()), false),
                    Err(why) => (format!("Device log not saved: {why}"), true),
                });
            }
            Up::Stop(s) => self.stopped(s),
            // An error is in the log already (run.rs `Wire`); nothing is sent until the run's end.
            Up::Error => {}
            Up::End => {
                self.job = false;
                if let Some(b) = &mut self.ui.device_log {
                    b.set_enabled(self.device == Device::Ferros);
                }
                self.drive();
                self.look();
            }
        }
    }

    /// Google's image for the board the run knows, told to the whole run's bar: its size from the release, and whether a whole copy is on this computer already (factory.rs `fetch` keeps it under its SHA-256), so the bar weighs no download for it.
    fn weigh_base(&mut self) {
        let Some(b) = self.board.as_ref().and_then(|b| self.release.as_ref()?.base(&b.product)) else { return };
        let name: String = b.sha256.iter().map(|x| format!("{x:02x}")).collect();
        let kept = std::fs::metadata(ferros_flash::factory::cache_dir().join(format!("{name}.zip"))).is_ok_and(|m| m.len() == b.size);
        let size = b.size;
        if let Some(w) = &mut self.whole {
            w.base(size, kept);
        }
    }

    /// The run's end: the done screen, and the whole run's log sent when the box is ticked.
    fn finish(&mut self) {
        self.status = None;
        self.go_to(Screen::Done);
        if self.ui.consent.on {
            self.sent_end = true;
            self.send_log("the run's end");
        }
    }

    /// A station stopped: its words on the screen and in the log, nothing after it done; the run ends here, so a ticked box sends it.
    fn stopped(&mut self, s: Stop) {
        self.stop = Some(s.to_string());
        note(&self.log, Ev::error("stop", "{}").t(&s.to_string()));
        if self.ui.consent.on {
            self.sent_end = true;
            self.send_log("the run's end, at a stop");
        } else {
            self.offer_send();
        }
    }

    /// What the step screen says, in order: the step's own words, then what the station last said, then a stop.
    fn paras(&self) -> Vec<Para> {
        let mut v = Vec::new();
        let model = self.board.as_ref().map(|b| b.model.clone()).unwrap_or_else(|| "device".into());
        match self.screen {
            Screen::Welcome => {}
            // The approved words, verbatim (docs/FLASHER.md "The agreed road", install.rs `FIRST_STEP`).
            Screen::Unlocking => v.extend(install::FIRST_STEP.iter().map(|w| Para { words: w.to_string(), colour: TITLE, bullet: true })),
            Screen::Unlock => {
                if let Some(locked) = self.locked {
                    // The erase was said on the welcome (the owner, 2026-12-06: "which we already said earlier"); here the keys for the device's own prompt, which the window cannot press (the owner: "no instructions about pressing the vol, then pow").
                    v.push(if locked { para(UNLOCK_KEYS, TITLE) } else { para(format!("This {model}'s bootloader is already unlocked; nothing to confirm on it."), TITLE) });
                    v.push(para(format!("Then the installer puts Google's base for the {model} on it and ferros on both boot slots, copies the device's own calibration to this computer, and gives ferros the rest of the flash."), BODY));
                }
            }
            // The install's and the update's words follow the station running (the step block under these: its title, its line of what to do, its bar and the whole run's).
            Screen::Install | Screen::Update => {}
            Screen::Approve => {
                v.push(para(APPROVE, TITLE));
                v.push(para(APPROVE_THEN, BODY));
            }
            Screen::Restarting => v.push(para(RESTARTING, TITLE)),
            Screen::Lock => {
                v.push(para(install::LOCK_WORDS, TITLE));
                v.push(para(LOCK_KEYS, TITLE));
            }
            Screen::Done => {
                v.push(para(self.update_done.clone().unwrap_or_else(|| DONE.into()), TITLE));
                if let Some(n) = &self.note_done {
                    v.push(para(n.clone(), BODY));
                }
            }
        }
        if let Some((words, attention)) = &self.status {
            v.push(para(words.clone(), if *attention { WARM } else { BODY }));
        }
        if let Some(why) = &self.stop {
            v.push(para(format!("Stopped: {why}."), AMBER));
            let path = self.log.lock().map(|l| l.path().display().to_string()).unwrap_or_default();
            v.push(para(format!("This run's log is {path}"), QUIET));
        }
        v
    }

    /// A made-up stage for looking at a step screen without a phone (`--stage`); no station runs.
    fn pretend_stage(&mut self, stage: &str) {
        self.pretend = true;
        self.board = Some(Board::akita());
        let release = Release { channel: String::new(), made: 0, commit: [0; 20], ordinal: None, artefacts: vec![], bases: vec![], values: vec![] };
        match stage {
            "unlocking" => {
                self.screen = Screen::Unlocking;
                self.status = Some((Android::UnlockOff { facts: Default::default() }.words(&release), true));
            }
            "unlock" => {
                self.screen = Screen::Unlock;
                self.locked = Some(true);
                self.status = Some((install::UNLOCK_ASKS.into(), true));
            }
            "install" | "stop" => {
                self.screen = Screen::Install;
                self.step = "Google's base: its bootloader, its radio and the parts ferros reads from it".into();
                self.station = Some(run::Station::Base);
                self.what = "sending vendor_boot".into();
                self.progress = 0.4;
                // The whole run's bar as a real one would stand there: Google's image kept and checked, the base past its first partitions.
                let mut w = Whole::install();
                w.base(3_790_300_209, true);
                w.step(run::Station::Fetch);
                w.step(run::Station::Base);
                w.progress("sending init_boot_a", 8_388_608, 8_388_608);
                w.progress("sending dtbo_a", 16_777_216, 16_777_216);
                w.progress("sending vendor_kernel_boot_a", 67_108_864, 67_108_864);
                w.progress("sending vendor_boot", 26_843_545, 67_108_864);
                self.whole = Some(w);
                if stage == "stop" {
                    self.stop = Some(Stop::Gone { step: "base", why: "nothing came back on USB in A#128 s".into() }.to_string());
                    self.offer_send();
                }
            }
            "lock" => {
                self.screen = Screen::Lock;
                self.lock_board = self.board.clone();
                self.status = Some((install::LOCK_ASKS.into(), true));
            }
            "update" => {
                self.updating = true;
                self.screen = Screen::Update;
                self.step = "Handing it to ferros on the device".into();
                self.station = Some(run::Station::Hand);
                self.what = "sending the boot image".into();
                self.progress = 0.4;
                let mut w = Whole::update();
                w.step(run::Station::Image);
                w.step(run::Station::Hand);
                w.progress("sending the boot image", 26_843_545, 67_108_864);
                self.whole = Some(w);
            }
            "approve" => {
                self.updating = true;
                self.screen = Screen::Approve;
            }
            "restarting" => {
                self.updating = true;
                self.screen = Screen::Restarting;
            }
            "updated" => {
                self.updating = true;
                self.screen = Screen::Done;
                self.update_done = Some(format!("ferros {} is running on this device.", update::ordinal_words(3)));
            }
            "done" => {
                self.screen = Screen::Done;
                self.note_done = Some("This release cannot lock the device yet (it carries no ferros-signed vbmeta for this build), so it stays unlocked.".into());
            }
            x => {
                eprintln!("ferros-flash-gui: `--stage {x}`? unlocking, unlock, install, lock, done, stop, update, approve, restarting or updated");
                std::process::exit(2)
            }
        }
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

    /// The chrome's orb (owner, 2026-11-30: "use the ferros logo for the top left orb"), as the logo fitted inside the orb's circle with no cut, no disc and no glow (owner, 2026-12-06: "the logo fit to circle and a transparent alpha for the inside sections and no glow. The round cut looks bad otherwise").
    /// fluor's orb draws its icon opaque inside a disc of the ring colour (`chrome::draw_app_icon` sets the icon's α to the disc's coverage), so the mark's open sections could never show the window thru it there.
    /// So the chrome keeps the slot and draws nothing in it: its place is moved to a one-pixel orb at the same right edge and centre line, which `draw_app_icon` passes over (its `r < 2` contract) while the title still starts where it did (it starts past `cx + r`); the mark is then drawn into the page at the corner rule's circle, under the chrome, its own α where it has no ink.
    fn place_orb(&mut self) {
        self.ui.chrome.set_orb_place(None);
        let Some((cx, cy, r)) = self.ui.chrome.orb_geometry() else { return };
        self.ui.chrome.set_orb_place(Some(((cx + r - 1) as Coord, cy as Coord, 1.)));
        self.orb_at = Some((cx, cy, r));
        let Some(m) = &mut self.orb else { return };
        let fit = 2 * r as usize;
        // Fitted by the mark's own ink: drawn at the circle's diameter, the farthest inked pixel's outer corner from the box's centre is measured, and the mark drawn again at the side that puts that ink a sixteenth of the radius inside the circle, so nothing reaches the edge.
        m.draw(fit);
        let c = fit as f32 * 0.5;
        let mut reach = 0f32;
        for y in 0..fit {
            for x in 0..fit {
                if m.pixels[y * fit + x].alpha() != 0 {
                    let (dx, dy) = ((x as f32 + 0.5 - c).abs() + 0.5, (y as f32 + 0.5 - c).abs() + 0.5);
                    reach = reach.max((dx * dx + dy * dy).sqrt());
                }
            }
        }
        // WHY/PROOF: the release's logo document is outside input, and one with no ink inside the box leaves `reach` at 0, which the scale divides by; nothing is drawn then.
        if reach > 0. {
            let room = r as f32 * (1. - 1. / (1 << 4) as f32);
            m.draw((fit as f32 * room / reach) as usize);
        }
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

    /// The report sent to fgtw.org on its own thread, the answer coming back as a user event; why it is sent goes into the run's own log first.
    /// The stopped screen's "Send log", when the box was off: the only send button there is.
    fn offer_send(&mut self) {
        if self.ui.send.is_some() {
            return;
        }
        let l = Layout::of(self.viewport);
        let mut b = Button::with_depth(&mut self.hits, l.cx(), l.y(0.6), l.body * 6., l.body * 2.4, l.body * 1.1, "Send log");
        b.set_fill(Some(BUTTON));
        b.set_hover_fill(Some(BUTTON_HOVER));
        b.set_held_fill(Some(BUTTON_HELD));
        self.ui.send = Some(b);
    }

    /// The end screens' one line on the log (done, or stopped): sent, being sent, or not, and why not when a send failed.
    fn log_line(&self) -> Option<String> {
        if self.screen != Screen::Done && self.stop.is_none() {
            return None;
        }
        Some(match &self.answer {
            Some(Answer::Sending) => "Sending the log to fgtw.org.".into(),
            Some(Answer::Sent) => "Log sent to fgtw.org.".into(),
            Some(Answer::NotSent(e)) => format!("Log not sent: {}.", e.trim_end_matches('.')),
            None => "Log not sent.".into(),
        })
    }

    /// The answer goes into the log on the sending thread, so a close that waits for it leaves it on the disk.
    fn send_log(&mut self, why: &str) {
        let path = self.log.lock().map(|l| l.path().to_path_buf()).unwrap();
        note(&self.log, Ev::info("send", "sending this run's log to fgtw.org: {}").t(why));
        let Some(proxy) = self.proxy.clone() else { return };
        self.answer = Some(Answer::Sending);
        let log = self.log.clone();
        self.sending.push(std::thread::spawn(move || {
            let r = post_report(&path);
            answered(&log, &r);
            let _ = proxy.send(UserEvent::Sent(r));
        }));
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
        // A sentence ends its line (the owner, 2026-12-06: "needs a couple line returns ... they wrap weird otherwise due to the window width at the default RU"): a full stop, a semicolon or a colon closing a word starts the next sentence on a line of its own, and each sentence then wraps to the width by itself.
        if word.ends_with('.') || word.ends_with(';') || word.ends_with(':') {
            lines.push(std::mem::take(&mut line));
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
        Device::Android { model, .. } | Device::Bootloader { model } if model.contains("8a") => akita,
        Device::Android { model, .. } | Device::Bootloader { model } if model.contains("Pro") => husky,
        _ => ((akita.0 + husky.0) * 0.5, (akita.1 + husky.1) * 0.5),
    }
}

/// The strip of steps under a step screen's title: the steps done in the body colour, this one in the title's colour and weight, the ones ahead quiet, the whole eased to the room (`eased`) so a narrow window shrinks it smoothly.
fn strip(canvas: &mut Canvas<G2t16>, text: &mut TextRenderer, cx: f32, cy: f32, size: f32, room: f32, steps: &[&str], at: usize) {
    const SEP: &str = "  \u{00B7}  ";
    let style = |i: usize, size: f32| {
        let colour = if i < at { BODY } else if i == at { TITLE } else { QUIET };
        TextStyle::new(size, colour).weight(if i == at { 600 } else { 400 })
    };
    let width = |text: &mut TextRenderer, size: f32| steps.iter().enumerate().map(|(i, s)| text.measure_text(s, &style(i, size))).sum::<f32>() + (steps.len() - 1) as f32 * text.measure_text(SEP, &style(steps.len(), size));
    let size = eased(size, size * room / width(text, size));
    let mut x = cx - width(text, size) * 0.5;
    for (i, name) in steps.iter().enumerate() {
        let st = style(i, size);
        text.draw_text_left(canvas, name, x, cy, &st, None, None);
        x += text.measure_text(name, &st);
        if i + 1 < steps.len() {
            let sep = style(steps.len(), size);
            text.draw_text_left(canvas, SEP, x, cy, &sep, None, None);
            x += text.measure_text(SEP, &sep);
        }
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
/// `waiting`: a station is live and the device is off the cable because the station restarted it, so the words say so instead of asking for a plug (the owner, 2026-12-06: "it says 'plug in your pixel 8a or 8 pro' when it's plugged in, it's just waiting to reboot").
fn silhouette(canvas: &mut Canvas<G2t16>, text: &mut TextRenderer, cx: f32, cy: f32, h: f32, device: &Device, waiting: bool, colour: u32, badge: Option<&mut Mark>, name_size: f32, shape: (f32, f32)) {
    let w = h * shape.0;
    let stroke = h / (1 << 6) as f32;
    let room = w - stroke * 8.;
    // Below the ring: the name at `name_size` and the state under it, each fitted to twice the ring's width (owner, 2026-12-03: "ixel 8 Pr is all that shows since the words don't wrap inside the device").
    let (name, under) = match device {
        Device::Failed { .. } => ("", ""),
        Device::None if waiting => ("restarting", "waiting for it to come back"),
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

    /// The window closed (its X, the system's close): recorded, then a ticked box whose run's end was not sent yet sends it here, on the closing thread, before the process ends.
    /// A send already under way is waited for first; each is bounded by `post_report`'s own deadline (2^4 s), so a close waits at most that a send.
    /// The sweep of earlier runs is not waited for: a run it did not reach stays unsent on the disk and goes at the next tick.
    fn on_close_requested(&mut self) -> bool {
        note(&self.log, Ev::info("close", "closed by the person").flag("send", self.ui.consent.on && !self.sent_end));
        for h in self.sending.drain(..) {
            let _ = h.join();
        }
        if self.ui.consent.on && !self.sent_end {
            self.sent_end = true;
            let path = self.log.lock().map(|l| l.path().to_path_buf()).unwrap();
            note(&self.log, Ev::info("send", "sending this run's log to fgtw.org: {}").t("the run's end, at the window's close"));
            answered(&self.log, &post_report(&path));
        }
        false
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
            Event::CursorMoved { .. } => {
                // The hit under the pointer from the window-relative cursor (`ctx.cursor_x`), as a press reads it: the event carries the surface-local position, which on fluor's full-screen surface is off by the window's place on it (owner, 2026-12-05 night: "No button brighten on hover"; every hover read no hit).
                let hit = self.ui.chrome.hit_at(ctx.cursor_x, ctx.cursor_y);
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
        if self.ui.install.as_mut().is_some_and(|b| b.take_click()) && self.button_live() {
            match self.welcome() {
                Welcome::Update { .. } => self.start_update(),
                Welcome::Lock(_) => self.start_lock(),
                _ => self.start(),
            }
        }
        if self.ui.restart.as_mut().is_some_and(|b| b.take_click()) {
            self.restart_pressed();
        }
        if self.ui.device_log.as_mut().is_some_and(|b| b.take_click()) && self.device_log_live() {
            self.save_device_log();
        }
        // Which device a ferros device is, asked only when its door names no board (a kernel from before 2026-12-04) and the step must know.
        for (picked, board) in [(self.ui.akita.take_click(), Board::akita()), (self.ui.husky.take_click(), Board::husky())] {
            if picked && self.need_board && !self.job {
                note(&self.log, Ev::info("board", "the person said the device is a {}").t(&board.model).id("product", &board.product));
                self.ui.akita.on = board.product == "akita";
                self.ui.husky.on = board.product == "husky";
                self.need_board = false;
                self.board = Some(board.clone());
                if !self.pretend {
                    if let Some(j) = self.job() {
                        run::resume(j, Some(board));
                    }
                }
            }
        }
        // "Send log": the person's yes recorded (its `send` flag, so a crash before the answer leaves the run owed), the run's log sent from the disk as it is.
        if self.ui.send.as_mut().is_some_and(|b| b.take_click()) && !matches!(self.answer, Some(Answer::Sending)) {
            note(&self.log, Ev::info("consent", "the person pressed Send log").flag("send", true));
            if let Some(b) = &mut self.ui.send {
                b.set_enabled(false);
            }
            self.sent_end = true;
            self.send_log("the person pressed Send log");
        }
        // The consent, each tick and untick recorded in the run's own log as it happens, and handed to the panic hook.
        if self.ui.consent.take_click() {
            self.ui.consent.on = !self.ui.consent.on;
            note(
                &self.log,
                if self.ui.consent.on {
                    Ev::info("consent", "the person ticked the box: the whole run's log is sent at its end").flag("send", true)
                } else {
                    Ev::info("consent", "the person unticked the box: nothing is sent").flag("send", false)
                },
            );
            CONSENT.store(self.ui.consent.on, Ordering::Relaxed);
        }
        r
    }

    fn on_user_event(&mut self, event: UserEvent, ctx: &mut Context) -> EventResponse {
        match event {
            UserEvent::Device(d) => {
                let ev = match &d {
                    Device::None => Ev::info("device", "no device on USB"),
                    Device::NoAccess { why } => Ev::warn("device", "a Google device this computer cannot open: {}").t(why),
                    Device::Android { model, adb } => Ev::info("device", "{} in Android, USB debugging {}").t(model).t(if *adb { "on" } else { "off" }).id("model", model).flag("adb", *adb),
                    Device::Bootloader { model } => Ev::info("device", "{} in its bootloader").t(model).id("model", model),
                    Device::Ferros => Ev::info("device", "a device running ferros"),
                    Device::Failed { why } => Ev::error("device", "USB cannot be read: {}").t(why),
                };
                note(&self.log, ev);
                // Another device, or none, on the welcome: the release read off a ferros device is its own, and the next one is read afresh.
                if self.screen == Screen::Welcome && d != Device::Ferros {
                    self.running = None;
                }
                // Off the cable while the approve waits: the device restarting from its own screen (`look` reads it when it is back).
                if self.screen == Screen::Approve && d == Device::None {
                    self.away = true;
                }
                self.device = d;
                self.size_space();
                if matches!(self.screen, Screen::Welcome | Screen::Done) {
                    self.place_buttons();
                }
                self.fresh = true;
                self.drive();
                self.look();
            }
            UserEvent::Release(r) => {
                match r {
                    Ok(f) => {
                        let commit: String = f.release.commit.iter().map(|b| format!("{b:02x}")).collect();
                        let mut ev = Ev::info("release", "the release is signed: channel {}, commit {}, A#{} files, version {}").t(&f.release.channel).t(&commit).n(f.release.artefacts.len() as u64).t(&update::version(&f.release)).id("channel", &f.release.channel).commit("commit", &f.release.commit);
                        // The number, typed, so a later run here names a device's commit by it (runlog `releases_known`).
                        if let Some(n) = f.release.ordinal {
                            ev = ev.u("ordinal", n);
                        }
                        // Each boot image's own commit, typed, so a device running one is named by this release's number too (runlog `releases_known`).
                        for c in f.release.artefacts.iter().filter(|a| a.role == Role::Boot).filter_map(|a| a.built) {
                            ev = ev.commit("built", &c);
                        }
                        note(&self.log, ev);
                        match f.logo.as_deref().map(Mark::read) {
                            Some(Ok(m)) => {
                                self.mark = Some(m);
                                self.mark_glow = None;
                                // The orb too, drawn again at its size from the release's copy.
                                self.orb = f.logo.as_deref().and_then(|b| Mark::read(b).ok());
                                self.badge = f.logo.as_deref().and_then(|b| Mark::read(b).ok());
                                self.place_orb();
                            }
                            Some(Err(e)) => note(&self.log, Ev::warn("release", "the mark does not read: {}").t(&e)),
                            None => note(&self.log, Ev::info("release", "no mark in this release")),
                        }
                        match &f.tool {
                            Ok(w) => note(&self.log, Ev::info("tool", "{}").t(w)),
                            Err(e) => note(&self.log, Ev::warn("tool", "the command line tool: {}").t(e)),
                        }
                        // `--running` stands in for the door's answer: the pretended device installed, on husky, running the commit its boot image in this release was built at (`same`) or the one named, its lock as `--lock` says.
                        if let (true, Device::Ferros, Some(c)) = (self.pretend, &self.device, self.pretend_running) {
                            let same = update::image_commit(&f.release, Some(&Board::husky()));
                            self.running = Some(Ok(Running { commit: c.unwrap_or(same), installed: true, board: Some(Board::husky()), words: "pretended".into(), phase: 0, locked: self.pretend_locked, set: None }));
                        }
                        self.release = Some(f.release);
                        self.release_doc = Some(f.doc);
                        self.known = f.known;
                        self.size_space();
                        self.place_buttons();
                    }
                    Err(e) => {
                        note(&self.log, Ev::warn("release", "no release: {}").t(&e));
                        self.release_failed = Some(e);
                    }
                }
                self.release_settled = true;
                self.drive();
                self.look();
            }
            UserEvent::Wall(k) => {
                self.wall = Some(k);
                self.wall_at = None;
                // The window may have changed size while it was drawn.
                self.want_wall();
            }
            UserEvent::Run(up) => self.on_up(up),
            UserEvent::Sent(r) => {
                // Already in the log: the sending thread wrote it (`send_log`).
                // Taken, the button goes; not, it stays live for another try, the line saying why.
                self.answer = Some(match r {
                    Ok(_) => {
                        self.ui.send = None;
                        Answer::Sent
                    }
                    Err(e) => {
                        if let Some(b) = &mut self.ui.send {
                            b.set_enabled(true);
                        }
                        Answer::NotSent(e)
                    }
                });
            }
        }
        // Every word from a thread (a device change, the release, the wallpaper, a station, a send's answer) may change what is shown: one frame for it.
        ctx.window.request_redraw();
        EventResponse::Handled
    }

    fn render(&mut self, target: &mut [G2t16], ctx: &mut Context) {
        let (w, h) = (ctx.viewport.width_px as usize, ctx.viewport.height_px as usize);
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
        // The facts under the box unfold while it is ticked and fold while it is not: each shown frame halves what is left of the way, so the motion is smooth and needs no clock.
        let mut moving = halve(&mut self.unfold, if self.ui.consent.on { MOVE_ONE } else { 0 });
        let u = self.unfold as f32 * (1. / MOVE_ONE as f32);
        // The welcome's band: its centre line and the room it has above the sentence (less as the box's facts unfold), the mark's side the harmonic mean of a third of the width and that room, smooth and biased to the smaller.
        let unfolded_now = u * (l.quiet * 1.9 + FACTS.len() as f32 * l.quiet * 0.85 * 1.45);
        // The box's sentence wrapped beside it to the text column less the box, each line under the first lifting the box and the sentence above it by a line.
        let label = TextStyle::new(l.quiet, BODY);
        let label_lines = wrap(text, CONSENT_WORDS, &label, l.w - 2. * l.margin - l.quiet * 1.7);
        let label_step = l.quiet * 1.4;
        let label_below = label_step * (label_lines.len() - 1) as f32;
        // The erase warning, then what the download costs this computer, plain body lines just above "Install ferros" (the owner, 2026-12-05 night: the warning before the press, no typed yes after it), wrapped to the text column; the box and everything above it sit over them.
        // A device running ferros, installed: its release said in their place (up to date, or the release offered), and no erase, since an update erases nothing.
        let warn_style = TextStyle::new(l.body, BODY);
        let welcome = self.welcome();
        let mut warn_lines = match &welcome {
            Welcome::Install => wrap(text, ERASE_WARNING, &warn_style, l.w - 2. * l.margin),
            Welcome::Reading => wrap(text, "Asking the ferros on this device which release it runs.", &warn_style, l.w - 2. * l.margin),
            Welcome::Current(line) | Welcome::Update { line, .. } | Welcome::Lock(line) => wrap(text, line, &warn_style, l.w - 2. * l.margin),
        };
        if let (Welcome::Install, Some(s)) = (&welcome, &self.space) {
            warn_lines.extend(wrap(text, s, &warn_style, l.w - 2. * l.margin));
        }
        let sentence = match welcome {
            Welcome::Install => Some("This replaces all things Android, including any data you may have."),
            Welcome::Update { .. } => Some(UPDATE_SENTENCE),
            Welcome::Lock(_) => Some(LOCK_SENTENCE),
            Welcome::Reading | Welcome::Current(_) => None,
        };
        let live = self.button_live();
        let install_w = self.install_w;
        let warn_step = l.body * 1.5;
        let warn_last = l.y(0.845) - l.body * 1.2 - l.body * 1.6;
        let warn_first = warn_last - warn_step * (warn_lines.len() - 1) as f32;
        let stack_bottom = warn_first - l.body * 2.8;
        let band_room = (stack_bottom - unfolded_now - label_below - l.quiet * 2.2 - l.body * 1.6 - l.y(0.06)) - l.body * 2.4;
        let band_cy = l.y(0.06) + band_room * 0.5;
        let (mark_side, mark_cy) = match self.screen {
            // The mark's side a sixth of the effective span, so the zoom scales it with the words (owner, 2026-11-30: "the logo, device and arrow need to scale with the UI stuff"; "half the size"), eased to the third's width and to the room (`eased`) so it never leaves the surface.
            Screen::Welcome => (eased(eased(l.span / 6., l.w / 3. - l.margin), band_room) as usize, band_cy),
            _ => (l.mark_side(), l.y(0.085)),
        };
        let mark_cx = match self.screen {
            Screen::Welcome => l.w / 4.,
            _ => l.cx(),
        };
        // The bar eases toward the progress told: half the remaining way each shown frame.
        moving |= halve(&mut self.shown, (self.progress * MOVE_ONE as f32) as i32);
        let shown = self.shown as f32 * (1. / MOVE_ONE as f32);
        // The whole run's bar the same way, toward its target (whole.rs).
        let run_target = self.whole.as_ref().map_or(0., |w| w.target);
        moving |= halve(&mut self.run_shown, (run_target * MOVE_ONE as f32) as i32);
        let run_shown = self.run_shown as f32 * (1. / MOVE_ONE as f32);
        let paras = self.paras();
        let log_line = self.log_line();
        let device_log_said = self.device_log_said.clone();
        let Ui { chrome, install, restart, consent, akita, husky, send, device_log } = &mut self.ui;
        let hit_map = &mut chrome.hit_test_map;

        let title_size = match self.screen {
            Screen::Welcome => l.title_size(),
            _ => l.title_size() * 0.6,
        };
        // Unfolding lifts the title and its lines by a thirty-second of the height, linear in the unfold, to give the facts room.
        let lift = l.hh * (1. / (1 << 5) as f32) * u;
        let title_cy = match self.screen {
            Screen::Welcome => l.y(0.26) - lift,
            _ => l.y(0.16),
        };
        match self.screen {
            Screen::Welcome => {
                // The front page, lean (owner, 2026-11-30: "they're already running the installer so obviously they get what's going on"): the mark, the device as it is seen, one sentence, the button, the log line. The thesis stays on ferros.org, where they came from; the consent that counts is the press of "Install ferros" under the erase warning.
                let q = l.quiet;
                let (side, gap) = (q * 1.1, q * 0.6);
                let style = TextStyle::new(q, BODY);
                let fact = TextStyle::new(q * 0.85, fade(QUIET, u));
                let max = l.w - 2. * l.margin;
                // The facts under the box rise out of it as it unfolds, lifting the sentence and the box by their height, linear in the unfold; the silhouette gives way above them.
                let fact_lines: Vec<String> = FACTS.iter().flat_map(|words| wrap(text, words, &fact, max)).collect();
                let unfolded = u * (q * 1.9 + fact_lines.len() as f32 * q * 0.85 * 1.45);
                let box_y = stack_bottom - unfolded - label_below;
                for (i, line) in warn_lines.iter().enumerate() {
                    text.draw_text_center(&mut canvas, line, l.cx(), warn_first + warn_step * i as f32, &warn_style, None, None);
                }
                let sentence_y = box_y - q * 2.2;
                if let Some(words) = sentence {
                    text.draw_text_center(&mut canvas, words, l.cx(), sentence_y, &TextStyle::new(l.body, TITLE), None, None);
                }

                let lw = label_lines.iter().map(|w| text.measure_text(w, &style)).fold(0., f32::max);
                let x0 = l.cx() - (side + gap + lw) * 0.5;
                consent.draw_lines(&mut canvas, text, x0, box_y, side, gap, &label_lines, label_step, &style, 1., Some(&mut hit_map[..]));
                let mut fy = box_y + label_below + u * q * 1.9;
                for line in &fact_lines {
                    text.draw_text_center(&mut canvas, line, l.cx(), fy, &fact, None, None);
                    fy += u * q * 0.85 * 1.45;
                }

                if let Some(b) = install {
                    let id = b.hit_id();
                    b.render_content_into(&mut canvas, 0., 0., text, None, Some(&mut hit_map[..]), id);
                    // Pressed, it glows as Photon's buttons do: fluor's own four smears, under the button, while the pointer holds it (owner, 2026-12-03: "lighten upon hover and do the Photon style glow when pressed"); hover is its lighter fill.
                    if ctx.pressed_hit == id && live {
                        button_glow(&mut canvas, l.cx(), l.y(0.845), install_w, l.body * 2.4, l.body * 1.1);
                    }
                }
                // "Save device log" under it for a device running ferros, what it last came to in a quiet line under that.
                if let Some(b) = device_log {
                    let id = b.hit_id();
                    b.render_content_into(&mut canvas, 0., 0., text, None, Some(&mut hit_map[..]), id);
                    if ctx.pressed_hit == id && b.is_enabled() {
                        button_glow(&mut canvas, l.cx(), l.y(DEVICE_LOG_Y), l.body * 9., l.body * 2., l.body * 0.95);
                    }
                    if let Some((words, attention)) = &device_log_said {
                        let style = TextStyle::new(l.quiet * 0.85, if *attention { WARM } else { QUIET });
                        let mut y = l.y(DEVICE_LOG_Y) + l.body + l.quiet;
                        for line in wrap(text, words, &style, l.w - 2. * l.margin) {
                            text.draw_text_center(&mut canvas, &line, l.cx(), y, &style, None, None);
                            y += l.quiet * 1.2;
                        }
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
                silhouette(&mut canvas, text, x_r, band_cy, sh, &self.device, matches!(self.screen, Screen::Unlock | Screen::Install | Screen::Lock) && self.stop.is_none(), colour, self.badge.as_mut(), eased(l.body, sh / 7.), shape);
            }
            _ => {
                let max = l.w - 2. * l.margin;
                // The step's name, eased to the width, and the strip of steps under it with this one lit.
                fitted(&mut canvas, text, self.screen.title(), l.cx(), title_cy, title_size, max, TITLE, 600);
                let steps: &[&str] = if self.updating { &UPDATE_STEPS } else { &STEPS };
                strip(&mut canvas, text, l.cx(), l.y(0.215), l.quiet * 0.9, max, steps, self.screen.index(self.updating));
                let mut y = l.y(0.27);
                for p in &paras {
                    let style = TextStyle::new(l.body, p.colour);
                    if p.bullet {
                        // A list: left-aligned in the text column, each item behind a bullet, its wrapped lines hanging under its first word.
                        let indent = l.body * 1.2;
                        let x0 = l.margin * 1.5;
                        let lines = wrap(text, &p.words, &style, max - l.margin - indent);
                        text.draw_text_left(&mut canvas, "\u{2022}", x0, y, &style, None, None);
                        for line in &lines {
                            text.draw_text_left(&mut canvas, line, x0 + indent, y, &style, None, None);
                            y += l.body * 1.45;
                        }
                        y += l.body * 0.35;
                    } else {
                        let lines: Vec<String> = p.words.lines().flat_map(|w| wrap(text, w.trim(), &style, max)).collect();
                        for line in &lines {
                            text.draw_text_center(&mut canvas, line, l.cx(), y, &style, None, None);
                            y += l.body * 1.5;
                        }
                        y += l.body * 0.6;
                    }
                }
                // The end screens' log line, "Send log" beside it when offered: the words left of the button, the pair centred, the button on the first line's centre.
                if let Some(words) = &log_line {
                    let style = TextStyle::new(l.body, BODY);
                    let (bw, bh, gap) = (l.body * 6., l.body * 2.4, l.body);
                    let room = if send.is_some() { max - bw - gap } else { max };
                    let lines = wrap(text, words, &style, room);
                    let lw = lines.iter().map(|w| text.measure_text(w, &style)).fold(0., f32::max);
                    let row = y + (bh - l.body) * 0.5;
                    match send.as_mut() {
                        Some(b) => {
                            let left = l.cx() - (lw + gap + bw) * 0.5;
                            for (i, line) in lines.iter().enumerate() {
                                text.draw_text_left(&mut canvas, line, left, row + l.body * 1.5 * i as f32, &style, None, None);
                            }
                            let bx = left + lw + gap + bw * 0.5;
                            if [bx, row] != self.send_at {
                                b.set_rect(bx, row, bw, bh);
                                self.send_at = [bx, row];
                            }
                            let id = b.hit_id();
                            b.render_content_into(&mut canvas, 0., 0., text, None, Some(&mut hit_map[..]), id);
                            if ctx.pressed_hit == id && b.is_enabled() {
                                button_glow(&mut canvas, bx, row, bw, bh, l.body * 1.1);
                            }
                            // Under both the last line and the button: the lines under the first, then the button's lower half and a body size.
                            y = row + l.body * 1.5 * (lines.len() - 1) as f32 + bh * 0.5 + l.body;
                        }
                        None => {
                            for line in &lines {
                                text.draw_text_center(&mut canvas, line, l.cx(), y, &style, None, None);
                                y += l.body * 1.5;
                            }
                            y += l.body * 0.6;
                        }
                    }
                }
                // "Restart" under the approve screen's words, centred.
                if let Some(b) = restart.as_mut() {
                    let (bw, bh) = (l.body * 6., l.body * 2.4);
                    let row = y + bh * 0.5;
                    if [l.cx(), row] != self.restart_at {
                        b.set_rect(l.cx(), row, bw, bh);
                        self.restart_at = [l.cx(), row];
                    }
                    let id = b.hit_id();
                    b.render_content_into(&mut canvas, 0., 0., text, None, Some(&mut hit_map[..]), id);
                    if ctx.pressed_hit == id {
                        button_glow(&mut canvas, l.cx(), row, bw, bh, l.body * 1.1);
                    }
                    y = row + bh * 0.5 + l.body;
                }
                // "Save device log" on the done screen, centred under the log line, what it last came to under it.
                if let Some(b) = device_log.as_mut() {
                    let (bw, bh) = (l.body * 9., l.body * 2.);
                    let row = y + bh * 0.5;
                    if [l.cx(), row] != self.device_log_at {
                        b.set_rect(l.cx(), row, bw, bh);
                        self.device_log_at = [l.cx(), row];
                    }
                    let id = b.hit_id();
                    b.render_content_into(&mut canvas, 0., 0., text, None, Some(&mut hit_map[..]), id);
                    if ctx.pressed_hit == id && b.is_enabled() {
                        button_glow(&mut canvas, l.cx(), row, bw, bh, l.body * 0.95);
                    }
                    y = row + bh * 0.5 + l.body;
                    if let Some((words, attention)) = &device_log_said {
                        let style = TextStyle::new(l.quiet, if *attention { WARM } else { QUIET });
                        for line in wrap(text, words, &style, max) {
                            text.draw_text_center(&mut canvas, &line, l.cx(), y, &style, None, None);
                            y += l.quiet * 1.4;
                        }
                        y += l.body * 0.4;
                    }
                }
                // The install's (or the update's) words and bars: the station running by its title, its line of what to do, its own bar with what it is moving, and the whole run's bar; a stop keeps the title and both bars where they stood (the stop's words above them).
                if matches!(self.screen, Screen::Install | Screen::Update) && !self.step.is_empty() {
                    let style = TextStyle::new(l.body, TITLE);
                    for line in wrap(text, &self.step, &style, max) {
                        text.draw_text_center(&mut canvas, &line, l.cx(), y, &style, None, None);
                        y += l.body * 1.5;
                    }
                    if let (Some(st), None) = (self.station, &self.stop) {
                        let style = TextStyle::new(l.body, BODY);
                        for line in wrap(text, st.hint(), &style, max) {
                            text.draw_text_center(&mut canvas, &line, l.cx(), y, &style, None, None);
                            y += l.body * 1.5;
                        }
                    }
                    y += l.body * 0.4;
                    if self.need_board {
                        let q = l.quiet;
                        let radio = TextStyle::new(q, BODY);
                        let (side, gap, between) = (q * 1.1, q * 0.6, q * 2.);
                        let (aw, hw) = (text.measure_text("Pixel 8a", &radio), text.measure_text("Pixel 8 Pro", &radio));
                        let rx0 = l.cx() - (2. * (side + gap) + aw + between + hw) * 0.5;
                        akita.draw(&mut canvas, text, rx0, y, side, gap, "Pixel 8a", &radio, 1., Some(&mut hit_map[..]));
                        husky.draw(&mut canvas, text, rx0 + side + gap + aw + between, y, side, gap, "Pixel 8 Pro", &radio, 1., Some(&mut hit_map[..]));
                        y += q * 2.;
                    } else {
                        // Two bars, always both so nothing shifts between stations: the element the station is moving (empty while it moves none), then the whole run.
                        // A bar: the filled part in front, the track under it; the fill starts as a dot the track's height and grows to the whole track, so its rounded ends never fold.
                        let (bw, bh) = (max * 0.8, l.body * 0.5);
                        let caption = TextStyle::new(l.quiet * 0.9, QUIET);
                        let whole_words = if self.screen == Screen::Update { "the whole update" } else { "the whole install" };
                        for (at, words, colour) in [(shown, self.what.as_str(), WARM), (run_shown, whole_words, GLOW)] {
                            let (x0, y0) = (l.cx() - bw * 0.5, y);
                            let fill = bh + (bw - bh) * at;
                            draw_squircle_rrect(&mut canvas, x0 as isize, y0 as isize, fill as isize, bh as isize, colour, [bh * 0.5; 4], 2);
                            draw_squircle_rrect(&mut canvas, x0 as isize, y0 as isize, bw as isize, bh as isize, BUTTON, [bh * 0.5; 4], 2);
                            y += bh + l.body * 1.2;
                            text.draw_text_center(&mut canvas, words, l.cx(), y, &caption, None, None);
                            y += l.body * 1.2;
                        }
                    }
                }
                // The device ring fills what is left under the words, down to nine tenths of the height.
                let top = y + l.body * 0.4;
                let sh = soft_height(l.y(0.9) - top, l.body * 2.);
                // The ring takes the room less the name and its line below it (three and a half body sizes), kept positive the same way.
                let ring = soft_height(sh - l.body * 3.4, l.body);
                silhouette(&mut canvas, text, l.cx(), top + ring * 0.5, ring, &self.device, matches!(self.screen, Screen::Unlock | Screen::Install | Screen::Lock) && self.stop.is_none(), colour, self.badge.as_mut(), l.body, shape_of(&self.device));
            }
        }

        // The mark, under the words, from the release's own logo document: on the front page the centrepiece, as the attest screen's orb is, a third of the span wide with the red glow behind it; on the steps screen small at the top.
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

        // The small mark in the chrome's corner, at the orb's circle (`place_orb`): under the chrome's title and edge, its open sections the page behind it, no glow.
        if let (Some(m), Some((cx, cy, _))) = (&self.orb, self.orb_at) {
            let side = m.side;
            // Inside the frame: the corner rule puts the orb's centre at least its radius in from the top and left, and the mark is no wider than the circle.
            let (x0, y0) = ((cx - side as isize / 2) as usize, (cy - side as isize / 2) as usize);
            for y in 0..side {
                for x in 0..side {
                    let i = (y0 + y) * w + x0 + x;
                    canvas.pixels[i] = canvas.pixels[i].under(m.pixels[y * side + x], BlendMode::Normal);
                }
            }
            canvas.damage.add_bounds(x0, y0, x0 + side, y0 + side);
        }

        // The glows, held at one peak (`GLOW_PEAK`), nothing in them moving: the mark's red one behind the mark on every screen (the owner, 2026-12-06: "needs to be on all steps"), and on the step screens the warm one behind the title as well.
        let peak = GLOW_PEAK;
        // The mark's glow: its own coverage spread (Mark::glow, a sixteenth of the side a pass, so on the steps' smaller mark it keeps the welcome's proportion), VSF red, its peak three times the warm one's, 9/16.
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
        if self.screen != Screen::Welcome {
            glow(&mut canvas, l.cx(), title_cy, l.w * 0.3, title_size * 2., peak, GLOW);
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
        // A value not yet at its target asks for the next frame, so the motion steps once a shown frame (the present paces it); when everything has arrived, no frame is asked for and the window waits for an event.
        if moving {
            ctx.window.request_redraw();
        }
    }

    fn cursor_for(&self, x: Coord, y: Coord, _ctx: &Context) -> CursorIcon {
        let hit = self.ui.chrome.hit_at(x, y);
        // The inert button (no device seen) takes no pointer (owner, 2026-12-03: "hovering over the install ferros button whilst the device is not plugged in turns it to a hand").
        let inert_button = self.ui.install.as_ref().is_some_and(|b| hit == b.hit_id()) && !self.button_live();
        if hit != HIT_NONE && !inert_button {
            CursorIcon::Pointer
        } else {
            CursorIcon::Default
        }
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
    let mut stage: Option<String> = None;
    let mut device = Device::None;
    let mut running: Option<Option<[u8; 20]>> = None;
    let mut locked: Option<bool> = None;
    let mut i = 1;
    while i < a.len() {
        match a[i].as_str() {
            "--release" if i + 1 < a.len() => base = a[i + 1].clone(),
            "--snap" if i + 1 < a.len() => snap = Some(a[i + 1].clone()),
            "--steps" => {
                stage = Some("unlocking".into());
                i += 1;
                continue;
            }
            "--stage" if i + 1 < a.len() => stage = Some(a[i + 1].clone()),
            "--pretend" if i + 1 < a.len() => {
                device = match a[i + 1].as_str() {
                    "noaccess" => Device::NoAccess { why: "pretended".into() },
                    "android" => Device::Android { model: "Pixel 8a".into(), adb: true },
                    "bootloader" => Device::Bootloader { model: "Pixel 8a".into() },
                    "ferros" => Device::Ferros,
                    _ => Device::None,
                }
            }
            // The pretended device's commit, hex, its missing digits zeros (a pretend's input, for looking at the welcome only).
            "--running" if i + 1 < a.len() => {
                running = Some(match a[i + 1].as_str() {
                    "same" => None,
                    h => Some(core::array::from_fn(|k| h.get(2 * k..2 * k + 2).map_or(0, |d| u8::from_str_radix(d, 16).unwrap_or_else(|_| {
                        eprintln!("ferros-flash-gui: `--running {h}`? same, or a commit in hex");
                        std::process::exit(2)
                    })))),
                })
            }
            // The pretended device's bootloader, as its door would say it.
            "--lock" if i + 1 < a.len() => {
                locked = match a[i + 1].as_str() {
                    "locked" => Some(true),
                    "unlocked" => Some(false),
                    "unknown" => None,
                    x => {
                        eprintln!("ferros-flash-gui: `--lock {x}`? locked, unlocked or unknown");
                        std::process::exit(2)
                    }
                }
            }
            x => {
                eprintln!("ferros-flash-gui: `{x}`? usage: ferros-flash-gui [--release <base>] [--snap <out.vsf>] [--stage <unlocking|unlock|install|lock|done|stop|update|approve|restarting|updated>] [--pretend <none|noaccess|android|bootloader|ferros>] [--running <same|commit hex>] [--lock <locked|unlocked|unknown>]");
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
    // A stage with no pretended device shows the device that stage meets, and no detector runs.
    if let Some(st) = &stage {
        if device == Device::None {
            device = match st.as_str() {
                "unlocking" => Device::Android { model: "Pixel 8a".into(), adb: true },
                "unlock" | "stop" => Device::Bootloader { model: "Pixel 8a".into() },
                _ => Device::Ferros,
            };
        }
    }
    let pretend = device != Device::None;
    // The earlier runs owed their send go first, on their own thread; not from a pretended window, which is for looking.
    if !pretend {
        send_earlier(log.clone());
    }
    let mut app = App::new(base, snap, Screen::Welcome, device, log);
    app.pretend = pretend;
    app.pretend_running = running;
    app.pretend_locked = locked;
    if let Some(st) = &stage {
        app.pretend_stage(st);
    }
    run_app(app).expect("the window's event loop");
}
