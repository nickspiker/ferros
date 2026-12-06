//! Every result kept the moment it exists (version 26; owner, 2026-12-05 evening, when the console ring overwrote fourteen minutes of his captures: "we have gigabytes of memory. I'm confused").
//!
//! The console is the live readout and never the keeper: its ring is 256 KiB shared with every process, about six minutes of lines.
//! So each capture and each sweep step is also one item in the person's hold (docs/HOLD-API.md), kept before the next step starts: kind "light sensor calibration" (ferros_items `kinds::LIGHT_SENSOR_CALIBRATION`), made by Cal, its body one complete VSF file, its title the console line's head.
//! The vault answers a keep only once it has written and read back its copies (`keep_verified`), so a line Cal has said kept survives a crash or a reboot.
//! The host reads them all back with tools/cal-pull.sh (`ferros-bridge items pull`), one file a reading.
//!
//! The right: Cal's capsule wants `items` (tools/cal-kist.sh), asked once at its first launch; its grant is slot 7, the first past the implicit set.
//! Refused (the right answered no, or nobody attested), each run says so once on the console and goes on, the lines still on the console.
//!
//! The document (one a reading, every value typed, the console's words kept beside as text):
//! - Section `capture` (a capture): `session` (e, when this Cal started), `capture` (u, counted from 0 since Cal started, as the console's `capture A#k`), `at` (e, when the reading was complete), `line` (a, the console's line).
//! - Section `sweep` (one step of a sweep: the floor, a full field or a grid patch): `session`, `sweep` (u, the sweeps since Cal started, from 0), `step` (u, from 0 within the run, in the order shown), `at`, `brightness` (u, preference 3 as the run began: stops below the top, 255 unset), `code` (u, what the panel showed, its own codes as a `BAKED` pixel: red in bits 0 to 15, green 16 to 31, blue 32 to 47, 65472 the top, 0 black), `x0` `y0` `x1` `y1` (u, the lit box on the glass in pixels, [x0, x1) by [y0, y1); the whole glass for the floor and the full fields), `width` `height` (u, the glass), `line` (a, the console's lines, the dark window's then the lit window's).
//! - Section `dark`, and for a sweep step `lit` too: one integration window of the TMD3719 (ferros_mailbox `light::Chip`), its settings as the newest read carried them: `integrations` (u, how many were summed), `astep` (u), `atime` (u), `delay` (u, SYNC_DELAY in oscillator cycles after VSYNC), `lost` (u, the FIFO overflows the driver had counted by the newest read, since it started), and a field per channel named as `light::CHIP_NAMES` (clear, red, green, blue, leakage, wideband, ir1, ir2), each two values told apart by their types: the channel's gain code at the newest read (u) and its count summed over the integrations in code 8 units (f5, each read scaled by its own code's share, sweep.rs `to_code8`).

use alloc::string::String;
use alloc::vec::Vec;
use ferros_items::kist::{Hold, Sys};
use ferros_items::{kinds, Proposed, KEEPER_PERSON};
use ferros_sys::mailbox::light;
use vsf::schema::{SectionSchema, TypeConstraint};
use vsf::types::{Ascii, EtType};
use vsf::VsfType;

/// The `items` grant's slot: the first asked want, after the implicit set's six (ferros_kist `slots`).
pub(crate) const S_ITEMS: u64 = ferros_sys::kist::LEADING + 1;

/// One integration window as kept: how many integrations were summed, the newest read (its settings and gain codes) and the sums in code 8 units.
#[derive(Clone, Copy, Default)]
pub(crate) struct Window {
    pub(crate) integrations: u32,
    pub(crate) newest: light::Chip,
    pub(crate) sums: [f32; light::CHIP_CHANNELS],
}

/// What a sweep step showed: the panel's codes and the lit box, with the glass's size.
#[derive(Clone, Copy)]
pub(crate) struct Shown {
    pub(crate) code: u64,
    pub(crate) x0: usize,
    pub(crate) y0: usize,
    pub(crate) x1: usize,
    pub(crate) y1: usize,
    pub(crate) width: usize,
    pub(crate) height: usize,
}

/// The hold as Cal reaches it, and this run's count of what was kept.
pub(crate) struct Keeper {
    hold: Hold<Sys>,
    grants: u64,
    /// When this Cal started (Eagle oscillations): the captures' and sweeps' numbers count from it.
    session: i64,
    /// A refusal was said in this run already.
    said: bool,
    pub(crate) kept: u32,
    pub(crate) tried: u32,
}

fn u(v: u64) -> VsfType {
    VsfType::u(v as usize, false)
}

fn e(t: i64) -> VsfType {
    VsfType::e(EtType::e6(t))
}

/// A console line as kept text: its newline dropped. The lines are Cal's own formats, all ASCII.
fn text(line: &str) -> VsfType {
    VsfType::a(Ascii::new(String::from(line.trim_end_matches('\n'))).unwrap())
}

fn capture_schema() -> SectionSchema {
    SectionSchema::new("capture").field("session", TypeConstraint::AnyEagleTime).field("capture", TypeConstraint::AnyUnsigned).field("at", TypeConstraint::AnyEagleTime).field("line", TypeConstraint::AsciiText)
}

fn sweep_schema() -> SectionSchema {
    let mut s = SectionSchema::new("sweep").field("session", TypeConstraint::AnyEagleTime).field("at", TypeConstraint::AnyEagleTime).field("line", TypeConstraint::AsciiText);
    for f in ["sweep", "step", "brightness", "code", "x0", "y0", "x1", "y1", "width", "height"] {
        s = s.field(f, TypeConstraint::AnyUnsigned);
    }
    s
}

fn window_schema(name: &str) -> SectionSchema {
    let mut s = SectionSchema::new(name);
    for f in ["integrations", "astep", "atime", "delay", "lost"] {
        s = s.field(f, TypeConstraint::AnyUnsigned);
    }
    for ch in light::CHIP_NAMES {
        s = s.field(ch, TypeConstraint::OneOf(alloc::vec![TypeConstraint::AnyUnsigned, TypeConstraint::AnyFloat]));
    }
    s
}

/// A window's section, encoded.
fn window(name: &str, w: &Window) -> Option<Vec<u8>> {
    let c = &w.newest;
    let mut b = window_schema(name).build();
    for (f, v) in [("integrations", w.integrations as u64), ("astep", c.astep as u64), ("atime", c.atime as u64), ("delay", c.sync_delay as u64), ("lost", c.lost as u64)] {
        b = b.set(f, u(v)).ok()?;
    }
    for (k, ch) in light::CHIP_NAMES.iter().enumerate() {
        b = b.set_multi(*ch, alloc::vec![u(c.gains[k] as u64), VsfType::f5(w.sums[k])]).ok()?;
    }
    b.encode().ok()
}

impl Keeper {
    pub(crate) fn new(grants: u64) -> Keeper {
        Keeper { hold: Hold::new(Sys { cap: ferros_sys::cap(grants, S_ITEMS) }, ferros_sys::eagle_now), grants, session: ferros_sys::eagle_now(), said: false, kept: 0, tried: 0 }
    }

    /// A new run: its counts from zero, a refusal said again once.
    pub(crate) fn begin(&mut self) {
        self.said = false;
        self.kept = 0;
        self.tried = 0;
    }

    /// The document kept as a new item: the vault's copies when kept, None when refused (said once a run).
    fn keep(&mut self, title: String, doc: Option<Vec<u8>>) -> Option<u8> {
        self.tried += 1;
        let why = match doc {
            None => String::from("the document did not build"),
            Some(doc) => match self.hold.keep_verified(&Proposed { kind: kinds::LIGHT_SENSOR_CALIBRATION, title: Some(title), keeper: KEEPER_PERSON, ..Default::default() }, &doc) {
                Ok(k) => {
                    self.kept += 1;
                    return Some(k.copies.unwrap_or(0));
                }
                Err(ferros_items::Error::Refused) => String::from("the hold refused it (the items right answered no on Cal's card, or nobody attested)"),
                Err(e) if e.is_full() => String::from("the vault is full"),
                Err(e) => alloc::format!("{e:?}"),
            },
        };
        if !core::mem::replace(&mut self.said, true) {
            ferros_sys::console(self.grants, alloc::format!("cal: not kept in the hold: {why}; the console lines are all there is of this run\n").as_bytes());
        }
        None
    }

    /// Capture `k`, its dark window and its console line, kept now: the vault's copies, or None.
    pub(crate) fn capture(&mut self, k: u32, at: i64, w: &Window, line: &str) -> Option<u8> {
        let head = capture_schema().build().set("session", e(self.session)).and_then(|b| b.set("capture", u(k as u64))).and_then(|b| b.set("at", e(at))).and_then(|b| b.set("line", text(line))).and_then(|b| b.encode()).ok();
        let doc = (|| vsf::VsfBuilder::new().creation_time_oscillations(at).provenance_only().add_unboxed("capture", head?).add_unboxed("dark", window("dark", w)?).build().ok())();
        self.keep(alloc::format!("Cal capture A#{k}"), doc)
    }

    /// Step `step` of sweep `run`, named `name` (the console's), both windows and both lines, kept now: the vault's copies, or None.
    pub(crate) fn sweep(&mut self, run: u32, step: u32, name: &str, brightness: u8, shown: &Shown, windows: &[Window; 2], lines: &[String; 2]) -> Option<u8> {
        let at = ferros_sys::eagle_now();
        let mut b = Some(sweep_schema().build());
        for (f, v) in [("sweep", run as u64), ("step", step as u64), ("brightness", brightness as u64), ("code", shown.code), ("x0", shown.x0 as u64), ("y0", shown.y0 as u64), ("x1", shown.x1 as u64), ("y1", shown.y1 as u64), ("width", shown.width as u64), ("height", shown.height as u64)] {
            b = b.and_then(|b| b.set(f, u(v)).ok());
        }
        let head = b.and_then(|b| b.set("session", e(self.session)).and_then(|b| b.set("at", e(at))).and_then(|b| b.set_multi("line", lines.iter().map(|l| text(l)).collect())).and_then(|b| b.encode()).ok());
        let doc = (|| vsf::VsfBuilder::new().creation_time_oscillations(at).provenance_only().add_unboxed("sweep", head?).add_unboxed("dark", window("dark", &windows[0])?).add_unboxed("lit", window("lit", &windows[1])?).build().ok())();
        self.keep(alloc::format!("Cal sweep A#{run} {name}"), doc)
    }
}
