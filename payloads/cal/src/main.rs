//! Cal, the light sensors' calibration kist (owner, 2026-12-03: calibrated lights and a Sekonic spectrometer on the bench, the device's light sensors read beside them; then "Need readouts too and likely a cute auto expose would be fine too. I'm not super keen on flying blind. you can make them scale with the RU's and keep them near the bottom buttons.").
//!
//! - **The screen**: the upper two thirds black, always (the front sensor sits under the top of the panel), the meter in a band at the bottom, and under it four buttons, "capture", "sweep" (version 9), "white" (version 10: the whole window white at full code until a tap anywhere, for the i1 Pro on the glass; version 12: each tap then the next field, red, green, blue, the fifth releasing) and "ladder" (version 14, ladder.rs: a square at the sensor stepped down a quarter stop at a time, white then each primary, for the light sensor's gain steps), in fluor's look (a squircle in fluor's button fill, lit in its held fill while a finger is down on it; owner, 2026-12-04: "why do I have two buttons?", so the capture button went, the sweep's floor and full fields logging what a capture did).
//!   Every size is in the RU: the span (2wh/(w+h)) over 2^6, times the person's app scale (preference 14, 2^(s/64), as fluor's).
//!   The button sits inside the app's circle (`window::circle`), where nothing of the system's covers it.
//! - **The meter**: each block's newest floats, small and dim, a row or two a block (raw light, light, the fusion's info, proximity, the spectral counts and the rest), the raw report's named by the measured map (`RAW_NAMES`: lux, clear, red, green, blue, IR, wide), then the exposure row: its gain word and integration time and which values sit at their full scale (`sat`).
//!   Redrawn when the light mailbox's sequence moves (a worker thread waits on it, a push wake), only while the window is in front.
//! - **Auto exposure** is the AoC driver's own (its gain table and ASTEP/ATIME, which ferros cannot write yet), so the meter shows its state instead of setting it.
//! - **A tap on sweep** maps the panel's own light at the sensor, whole, with no further taps (sweep.rs; owner, 2026-12-03, a dark room at the brightest): the floor, the full fields, then a grid of red, green and blue squares about the sensor's measured centre. A finger anywhere stops it.
//!   The floats are the AoC's, in its order, unnamed: what each is the calibration establishes; a whole number is written whole (the raw counts, exact up to 2^24), any other at 6 significant digits, a value at its full scale followed by `sat`.
//! - **Kept** (version 26, keep.rs): each capture and each sweep step is one item in the person's hold the moment it is read, a complete VSF file of typed fields with the console line beside, so the console (256 KiB shared with every process, about six minutes of lines) is the live readout only; tools/cal-pull.sh brings them to the host.
//! - **No timer, no polling**: three threads each held in one wait (the touch server's op 0 with its `WAIT` byte, the display's window events, the mailbox's sequence) ring the main thread's bell, and the main thread draws only what changed.
//!
//! Grant slots (ferros_kist `slots` for a capsule that declares one asked want, since version 26): 0 console, 1 display, 2 touch, 3 its surface, 4 to 6 its key, its domain and entropy, 7 the person's things (`items`, keep.rs), 8 to 10 the GPU's, 11 sound; the light mailbox's view at 12, the first pair past them (the kernel writes it at the open, `mbox_open`).
//! Stow: tools/cal-kist.sh.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::string::String;
use core::fmt::Write;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use ferros_sys::mailbox::{light, Got, View, LIGHT};
use ferros_sys::{call, cap, kist, window};

mod keep;
mod ladder;
mod sweep;
/// The panel's brightness law, the display's own file (payloads/display panel.rs), as the sensors process includes it: the DBV the AoC is told, which the ladder checks.
#[path = "../../display/src/panel.rs"]
mod panel;

/// Where the kernel puts the light mailbox's view: the first pair past the slots the build wrote (sound, `kist::audio(1)` after the one asked want, is the last).
const S_VIEW: u64 = kist::audio(1) + 1;
/// The surface, reached thru its handle (masked code reaches a granted region no other way).
type Surf = ferros_sys::Handle<{ kist::SURFACE }>;

/// The heap the kernel maps at spawn, as a log2: 2^21, the console lines' strings and the button's rows.
const HEAP_START_LOG2: usize = 21;
unsafe extern "C" {
    /// The end of .bss (payload.ld): the heap starts there.
    static __bss_end: u8;
}
#[global_allocator]
static ALLOC: ferros_heap::ArcHeap<ferros_heap::Kernel> = ferros_heap::ArcHeap::new(ferros_heap::Kernel);

/// fluor's button fills (fluor theme.rs `BUTTON_FILL`, `BUTTON_HELD`), VSF RGB, and its label's grey (Q14 of white).
const FILL: u32 = 0x1A_21_4B;
const HELD: u32 = 0x3B_4A_93;
const LABEL: u16 = (1 << 14) - (1 << 11);
/// The meter's greys (Q14 of white): its values dim, its block names dimmer, a value at full scale bright.
const METER: u16 = 1 << 13;
const NAMES: u16 = 1 << 12;
const SAT: u16 = (1 << 14) - (1 << 11);
/// The squircle's exponent: |x|^4 + |y|^4 = r^4 at the button's ends.
const SQUIRCLE: f32 = 4.;
/// The touch server's op 0 `WAIT` byte (payloads/touch: held until a contact event lands), and its records' bytes.
const TOUCH_WAIT: u8 = 1;
const RECORD: usize = 12;
/// The most records one reply carries (payloads/touch, CHANGES).
const BATCH: usize = 1 << 4;
/// The raw report's floats (USF type 54) by name, measured (version 8): the grid sweep of 2026-12-04 (keys/husky/cal-2026-12-04/), in which each primary raised the channels named (red patches float 2, green 3, blue 4; every patch clear 1 and wide 6; the IR 5 apart), float 0 the AoC's lux, float 7 the packed gain word (the four channel pairs' gains as decimal digit pairs, 05 05 05 05 at the start, 07 08 09 10 under a white field), float 8 the integration time (200000, microseconds by the reading). Floats past 8 are shown by number.
const RAW_NAMES: [&str; 9] = ["lux", "clear", "red", "green", "blue", "ir", "wide", "gains", "itime"];
/// The raw floats the exposure row shows: the gain word and the integration time.
const GAINS: usize = 7;
const ITIME: usize = 8;
/// A TMD3719 channel's full-scale count (its 16-bit ADC): a raw or light float at it is saturated.
const ALS_FULL: f32 = 65535.;
/// The spectral report's float that carries its counts' ceiling (2^24 - 1 on the Pro, the VD6282's 24-bit count): a count at it is saturated.
const SPECTRAL_CEILING: usize = 13;
/// The meter's significant digits (the sweep's lines carry 6).
const METER_DIGITS: i32 = 4;

/// The main thread's bell: every thread rings it (`ring`) when something it watches moved, and the main thread waits on it.
static BELL: AtomicU64 = AtomicU64::new(0);
/// The window is behind (the display's op 62): nothing is drawn and no touch is read.
static BEHIND: AtomicBool = AtomicBool::new(false);
/// The button a finger is down on (the touch thread's): 0 none, else its index plus one.
static LIT: AtomicU8 = AtomicU8::new(0);
/// The taps on sweep so far.
static SWEEPS: AtomicU32 = AtomicU32::new(0);
/// The taps on capture so far.
static TAPS: AtomicU32 = AtomicU32::new(0);
/// The taps on white so far.
static WHITES: AtomicU32 = AtomicU32::new(0);
/// The taps on ladder so far.
static LADDERS: AtomicU32 = AtomicU32::new(0);
/// A sweep is running (the touch thread then takes any finger landing in the window as its stop), and one was asked to stop.
static SWEEPING: AtomicBool = AtomicBool::new(false);
static STOP: AtomicBool = AtomicBool::new(false);
/// What the threads share, set before they start and never written after: the grants, the surface's base, the buttons, the view.
static mut SHARED: Option<(u64, u64, [Button; 4], Option<View<S_VIEW>>)> = None;
static mut TOUCH_STACK: [u8; 1 << 13] = [0; 1 << 13];
static mut EVENTS_STACK: [u8; 1 << 13] = [0; 1 << 13];
static mut BOX_STACK: [u8; 1 << 13] = [0; 1 << 13];

fn ring() {
    BELL.fetch_add(1, Ordering::Release);
    ferros_sys::wake(&BELL, 1 << 4);
}

fn shared() -> (u64, u64, [Button; 4], Option<View<S_VIEW>>) {
    unsafe { *(&raw const SHARED) }.unwrap()
}

/// Asleep on the bell while the window is behind.
fn while_behind() {
    loop {
        let b = BELL.load(Ordering::Acquire);
        if !BEHIND.load(Ordering::Acquire) {
            return;
        }
        ferros_sys::wait_world(&BELL, b, 0);
    }
}

/// The buttons, by index, and their labels: sweep alone in version 7 (owner, 2026-12-04: "why do I have two buttons?"), capture back beside it in version 9 for the illuminant calibration, white in version 10 (a full white field held for the i1 Pro on the glass), ladder in version 14 (the light sensor's gain steps, ladder.rs).
const CAPTURE: usize = 0;
const SWEEP: usize = 1;
const WHITE: usize = 2;
const LADDER: usize = 3;
const LABELS: [&[u8]; 4] = [b"capture", b"sweep", b"white", b"ladder"];

/// A button's place on the glass, from its size and the RU.
#[derive(Clone, Copy)]
struct Button {
    x0: usize,
    y0: usize,
    w: usize,
    h: usize,
    /// The RU in pixels.
    ru: usize,
}

impl Button {
    /// Button `k` (capture, sweep, white, ladder, left to right), each a fifth of the window's width and 4 RU high, a twentieth of the width apart, the row centred (a fortieth each side), their bottoms 8 RU above the glass's bottom: inside the app's circle and above the helm's wedges on the Pro (they take the rows below 2825 of 2992).
    /// The widths come from the window, not the RU (version 15): at the owner's scale the RU is 45 px and four buttons of 10 RU were 1935 px on a 1344 px glass, so the centring subtraction wrapped, the row drew off both edges and no tap ever hit (2026-12-04 night, the ladder run from the host).
    fn place(w: usize, h: usize, k: usize) -> Button {
        let span = 2 * w * h / (w + h);
        let ru = ((span >> 6) as f32 * libm::exp2f(ferros_sys::pref(ferros_sys::PREF_SCALE) as i8 as f32 / (1 << 6) as f32)) as usize;
        let (bw, bh) = (w / 5, ru << 2);
        let gap = w / 20;
        let x0 = w / 40 + k * (bw + gap);
        Button { x0, y0: h - (ru << 3) - bh, w: bw, h: bh, ru }
    }
    fn holds(&self, x: usize, y: usize) -> bool {
        x >= self.x0 && x < self.x0 + self.w && y >= self.y0 && y < self.y0 + self.h
    }
}

/// A working pixel (the display's `WORKING`: R, G, B in bits 0-15, 16-31, 32-47, Q14 of white, gamma 2, opaque) from a VSF RGB colour scaled by `a` (0 to 1) over black.
fn working(rgb: u32, a: f32) -> u64 {
    let ch = |s: u32| (((rgb >> s) & 0xFF) as f32 * a * (1 << 14) as f32 / 255.) as u64;
    ch(16) | ch(8) << 16 | ch(0) << 32
}

/// A button painted into the surface in `fill`, its label over it, and shown (that box alone changed).
fn draw_button(display: u64, base: u64, w: usize, h: usize, b: &Button, label: &[u8], fill: u32) {
    let r = b.h as f32 / 2.;
    let mut row = alloc::vec![0u64; b.w];
    for y in 0..b.h {
        let fy = (y as f32 + 0.5 - r).abs();
        for (x, px) in row.iter_mut().enumerate() {
            // The distance past the squircle's end caps: along the straight middle only the height counts.
            let fx = (x as f32 + 0.5 - b.w as f32 / 2.).abs() - (b.w as f32 / 2. - r);
            let fx = if fx > 0. { fx } else { 0. };
            let d = libm::powf(libm::powf(fx, SQUIRCLE) + libm::powf(fy, SQUIRCLE), 1. / SQUIRCLE) - r;
            // Coverage by the algebraic sigmoid of the edge distance (AGENT.md "Calculus or else": C-infinity, no clamp), a pixel wide.
            let t = -2. * d;
            let a = 0.5 + 0.5 * t / libm::sqrtf(1. + t * t);
            *px = working(fill, a);
        }
        Surf::write_words(window::PORCH + (((b.y0 + y) * w + b.x0) * 8) as u64, &row);
    }
    window::text_centred(display, base, (b.x0 + b.w / 2) as i16, (b.y0 + b.h / 2 + b.h / 6) as i16, (b.h >> 1) as u16, LABEL, label);
    window::show_full(display, base, 0, 0, w as u16, h as u16, window::APP, window::WORKING, (b.x0 as u16, b.y0 as u16, b.w as u16, b.h as u16), window::OPAQUE);
}

/// Whether float `i` of block `k` sits at its full scale: a TMD3719 count at 2^16 - 1 (raw light and light), a spectral count (floats 0 to 5) at the report's own ceiling.
fn saturated(k: usize, i: usize, b: &light::Block) -> bool {
    match k {
        light::RAW | light::LIGHT => b.raw[i] == ALS_FULL,
        light::SPECTRAL => i < 6 && b.raw[SPECTRAL_CEILING] > 0. && b.raw[i] >= b.raw[SPECTRAL_CEILING],
        _ => false,
    }
}

/// The meter's rows: a block, its first float and how many.
const ROWS: [(usize, &str, usize, usize); 10] = [
    (light::RAW, "raw", 0, 4),
    (light::RAW, "", 4, 3),
    (light::RAW, "", 9, 7),
    (light::LIGHT, "light", 0, 8),
    (light::LIGHT, "", 8, 8),
    (light::FUSION, "fusion", 0, 8),
    (light::PROX, "prox", 0, 8),
    (light::PROX, "", 8, 8),
    (light::SPECTRAL, "spectral", 0, 6),
    (light::SPECTRAL, "", 6, 10),
];

/// The meter's band: its top row's top and its rows' pitch; the exposure row is its last, just above the button.
fn band(b: &Button) -> (usize, usize) {
    let pitch = b.ru + (b.ru >> 1);
    (b.y0 - b.ru - (ROWS.len() + 1) * pitch, pitch)
}

/// The meter drawn from the blocks (None: what the mailbox said instead), in the band above the button, and shown; the upper two thirds of the glass are never written.
fn draw_meter(display: u64, base: u64, w: usize, h: usize, b: &Button, blocks: Result<&[light::Block; light::BLOCKS], &str>) {
    let (top, pitch) = band(b);
    // WHY the bound: the band grows with the person's app scale, and the owner keeps the upper two thirds black (the front sensor is under the top of the panel): a row that would reach past it is left out.
    let first = h * 2 / 3;
    let y0 = if top > first { top } else { first };
    Surf::fill64(window::PORCH + (y0 * w * 8) as u64, ((b.y0 - y0) * w) as u64, 0);
    let px = b.ru as u16;
    let (xl, xv) = (b.ru as i16, (b.ru * 6) as i16);
    let row = |i: usize, name: &str, value: u16, text: &str| {
        let baseline = top + (i + 1) * pitch;
        if baseline >= first + pitch {
            if !name.is_empty() {
                window::text(display, base, xl, baseline as i16, px, NAMES, name.as_bytes());
            }
            window::text(display, base, xv, baseline as i16, px, value, text.as_bytes());
        }
    };
    let mut s = String::new();
    match blocks {
        Err(why) => row(ROWS.len(), "", METER, why),
        Ok(blocks) => {
            let mut sat = String::new();
            for (i, &(k, name, from, n)) in ROWS.iter().enumerate() {
                s.clear();
                let blk = &blocks[k];
                for (f, &v) in blk.kept().iter().enumerate().skip(from).take(n) {
                    if k == light::RAW {
                        match RAW_NAMES.get(f) {
                            Some(name) => s.push_str(name),
                            None => {
                                let _ = write!(s, "f{f}");
                            }
                        }
                        s.push(' ');
                    }
                    float(&mut s, v, METER_DIGITS);
                    if saturated(k, f, blk) {
                        s.push_str(" sat");
                        let _ = write!(sat, " {}{f}", light::BLOCK_NAMES[k]);
                    }
                    s.push(' ');
                }
                row(i, name, METER, &s);
            }
            s.clear();
            let raw = &blocks[light::RAW];
            for i in [GAINS, ITIME] {
                let _ = write!(s, "{} ", RAW_NAMES[i]);
                float(&mut s, raw.raw[i], METER_DIGITS);
                s.push(' ');
            }
            let value = if sat.is_empty() {
                s.push_str(" none at full scale");
                METER
            } else {
                let _ = write!(s, " sat:{sat}");
                SAT
            };
            row(ROWS.len(), "exposure", value, &s);
        }
    }
    window::show_full(display, base, 0, 0, w as u16, h as u16, window::APP, window::WORKING, (0, y0 as u16, w as u16, (b.y0 - y0) as u16), window::OPAQUE);
}

/// A float as the console and the meter say it: whole when it is a whole number under 2^24 (an f32 holds every such integer exactly: the raw counts), else at `digits` significant digits, trailing zeros dropped.
fn float(out: &mut String, v: f32, digits: i32) {
    if !v.is_finite() {
        let _ = write!(out, "{v}");
        return;
    }
    if libm::truncf(v) == v && libm::fabsf(v) < (1u32 << 24) as f32 {
        let _ = write!(out, "{}", v as i32);
        return;
    }
    let e = libm::floorf(libm::log10f(libm::fabsf(v))) as i32;
    // WHY the branch: a value of 10^digits or more has its significant digits before the point, and a precision is never negative.
    let places = if e < digits - 1 { (digits - 1 - e) as usize } else { 0 };
    let start = out.len();
    let _ = write!(out, "{v:.places$}");
    if out[start..].contains('.') {
        while out.ends_with('0') {
            out.pop();
        }
        if out.ends_with('.') {
            out.pop();
        }
    }
}

/// The mailbox read once: its blocks, or what it said instead.
fn read_box(view: &Option<View<S_VIEW>>) -> Result<[light::Block; light::BLOCKS], &'static str> {
    let mut words = [0u64; light::WORDS];
    let got = match view {
        Some(v) => v.read(&mut words),
        None => return Err("no light mailbox (a kernel from before 2026-12-03)"),
    };
    match got {
        Got::Fresh { kind: light::KIND, .. } => light::decode(&words).ok_or("the light mailbox holds another layout"),
        Got::Dead { .. } => Err("the light mailbox has no writer (the sensors process ended)"),
        Got::Never => Err("nothing published in the light mailbox yet"),
        _ => Err("the light mailbox holds another layout"),
    }
}

/// The touches (payloads/touch op 0), held in the server's call with `WAIT` until a contact event lands: a finger that lands on a button lights it, one that lifts there is a tap; while a sweep runs, a finger landing anywhere in the window stops it. Behind, it holds no call; in front again it drops what queued meanwhile (another window's touches).
extern "C" fn touch_thread(_: u64) -> ! {
    let (grants, base, buttons, _) = shared();
    let (display, touch) = (cap(grants, kist::DISPLAY), cap(grants, kist::TOUCH));
    let mut r = [0u8; 1 + RECORD * BATCH];
    // Each contact that landed on a button in this window, by its id: the button it is still on, plus one (0 none).
    let mut on = [0u8; 1 << 4];
    let mut failed = false;
    let hit = |x: usize, y: usize| buttons.iter().position(|b| b.holds(x, y)).map_or(0, |k| k as u8 + 1);
    loop {
        if BEHIND.load(Ordering::Acquire) {
            on = [0; 1 << 4];
            LIT.store(0, Ordering::Release);
            while_behind();
            // Read until a reply carries less than a full batch: what queued while behind was made on another window.
            loop {
                let n = call(touch, &[0], &mut r);
                if n == 0 || n == ferros_sys::ERR || (r[0] as usize) < BATCH {
                    break;
                }
            }
        }
        let n = call(touch, &[0, TOUCH_WAIT], &mut r);
        if n == ferros_sys::ERR || n == 0 {
            // A touch server that ended holding the call fails it once; two in a row is no touch server.
            if failed {
                ferros_sys::console(grants, b"cal: the touch server failed two calls in a row; no taps from here on\n");
                loop {
                    ferros_sys::sleep_until(u64::MAX);
                }
            }
            failed = true;
            continue;
        }
        failed = false;
        if BEHIND.load(Ordering::Acquire) {
            continue;
        }
        let mut rang = false;
        // The touch server says how many records it sent; a reply shorter than its count is a bug there, and the slice panics on it.
        for rec in r[1..1 + r[0] as usize * RECORD].chunks_exact(RECORD) {
            let (id, phase) = ((rec[0] & 15) as usize, rec[1]);
            let (x, y) = (u16::from_le_bytes([rec[4], rec[5]]) as usize, u16::from_le_bytes([rec[6], rec[7]]) as usize);
            if SWEEPING.load(Ordering::Acquire) {
                on[id] = 0;
                if phase == 0 && window::mine(display, base, x as u16, y as u16) {
                    STOP.store(true, Ordering::Release);
                    rang = true;
                }
                continue;
            }
            match phase {
                // Landed: a button's only on it and in this window (in front, not under the system's controls).
                0 => on[id] = if window::mine(display, base, x as u16, y as u16) { hit(x, y) } else { 0 },
                // Moved off: let go without a tap.
                1 => on[id] = if hit(x, y) == on[id] { on[id] } else { 0 },
                _ => {
                    if on[id] != 0 && hit(x, y) == on[id] {
                        [&TAPS, &SWEEPS, &WHITES, &LADDERS][on[id] as usize - 1].fetch_add(1, Ordering::Release);
                        rang = true;
                    }
                    on[id] = 0;
                }
            }
        }
        let lit = on.iter().copied().find(|&o| o != 0).unwrap_or(0);
        if LIT.swap(lit, Ordering::AcqRel) != lit {
            rang = true;
        }
        if rang {
            ring();
        }
    }
}

/// The window's events (display op 62), held until the display puts it behind, brings it to the front, or tells it anything: behind or not into `BEHIND`, and the bell rung when that changed.
extern "C" fn events_thread(_: u64) -> ! {
    let (grants, base, _, _) = shared();
    let display = cap(grants, kist::DISPLAY);
    let mut ev = [0u16; window::EVENTS];
    let mut seen = 0u32;
    loop {
        match window::events(display, base, seen, &mut ev) {
            Some((count, behind, _)) => {
                seen = count;
                if BEHIND.swap(behind, Ordering::AcqRel) != behind {
                    ring();
                }
            }
            None => {
                ferros_sys::console(grants, b"cal: the display has no window events (op 62); the meter redraws behind too\n");
                loop {
                    ferros_sys::sleep_until(u64::MAX);
                }
            }
        }
    }
}

/// The light mailbox's sequence, waited on while the window is in front (a push wake at each publish, and at the writer's end): the bell rung at each move. Behind, asleep on the bell instead.
extern "C" fn box_thread(_: u64) -> ! {
    let (_, _, _, view) = shared();
    let Some(v) = view else {
        loop {
            ferros_sys::sleep_until(u64::MAX);
        }
    };
    let mut seq = v.seq();
    loop {
        while_behind();
        seq = v.wait(seq, 0);
        ring();
    }
}

/// The whole window drawn again in working values: black, the button, the meter on its next look.
fn draw_rest(display: u64, base: u64, w: usize, h: usize, buttons: &[Button; 4], lit: u8) {
    Surf::fill64(window::PORCH, (w * h) as u64, 0);
    window::show_full(display, base, 0, 0, w as u16, h as u16, window::APP, window::WORKING, (0, 0, w as u16, h as u16), window::OPAQUE);
    for (k, b) in buttons.iter().enumerate() {
        draw_button(display, base, w, h, b, LABELS[k], if lit as usize == k + 1 { HELD } else { FILL });
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn payload_main(grants: u64, input: u64, input_len: u64) -> ! {
    unsafe { ferros_sys::relocate() };
    ferros_sys::panic_grants(grants);
    unsafe { ALLOC.init((&raw const __bss_end) as usize, input as usize, input_len as usize) };
    let display = cap(grants, kist::DISPLAY);
    let mut r = [0u8; 8];
    if call(display, &[5], &mut r) < 4 {
        ferros_sys::console(grants, b"cal: no display server\n");
        ferros_sys::exit(1);
    }
    let (w, h) = (u16::from_le_bytes([r[0], r[1]]) as usize, u16::from_le_bytes([r[2], r[3]]) as usize);
    let base = ferros_sys::dma(cap(grants, kist::SURFACE));
    if Surf::len() < window::PORCH + (w * h * 8) as u64 {
        ferros_sys::console(grants, b"cal: no surface the size of the panel\n");
        ferros_sys::exit(2);
    }
    let mut token = [0u8; 32];
    let view = View::<S_VIEW>::open(LIGHT, 0, &mut token);
    if view.is_none() {
        ferros_sys::console(grants, b"cal: no light mailbox (a kernel from before 2026-12-03, or no handle at slot 11): the meter and a sweep say so\n");
    }
    let buttons = [Button::place(w, h, CAPTURE), Button::place(w, h, SWEEP), Button::place(w, h, WHITE), Button::place(w, h, LADDER)];
    unsafe { SHARED = Some((grants, base, buttons, view)) };
    // Black everywhere, the buttons and the meter over it, the whole window shown once.
    Surf::fill64(window::PORCH, (w * h) as u64, 0);
    if !window::show_full(display, base, 0, 0, w as u16, h as u16, window::APP, window::WORKING, (0, 0, w as u16, h as u16), window::OPAQUE) {
        ferros_sys::console(grants, b"cal: the display refused the window\n");
        ferros_sys::exit(3);
    }
    draw_rest(display, base, w, h, &buttons, 0);
    for (entry, stack) in [(touch_thread as extern "C" fn(u64) -> !, unsafe { &mut *(&raw mut TOUCH_STACK) }), (events_thread, unsafe { &mut *(&raw mut EVENTS_STACK) }), (box_thread, unsafe { &mut *(&raw mut BOX_STACK) })] {
        if ferros_sys::thread_spawn(entry, stack, 0) != 0 {
            ferros_sys::console(grants, b"cal: a thread did not start\n");
        }
    }
    ferros_sys::console(grants, b"cal: shown; a tap on capture reads the light sensors with the glass black, a tap on sweep maps the panel's own light at the sensor, a tap on white holds white, red, green and blue fields in turn, a tap each, a tap on ladder steps a square at the sensor down a quarter stop at a time, white then each primary, for the gain steps (version 27: each capture and sweep step kept in the hold as it is read, a capture's lost the driver's counter's growth)\n");
    let mut keeper = keep::Keeper::new(grants);
    // The sweeps run since Cal started, counted from 0 (what each kept step names).
    let mut runs = 0u32;
    let mut lit = 0u8;
    let (mut swept, mut captured, mut whited, mut laddered) = (0u32, 0u32, 0u32, 0u32);
    // The sequence the meter shows (none yet, and none again after the window was behind or a sweep: drawn whole then).
    let mut shown: Option<u64> = None;
    loop {
        let seen = BELL.load(Ordering::Acquire);
        let (sweeps, taps, whites, ladders) = (SWEEPS.load(Ordering::Acquire), TAPS.load(Ordering::Acquire), WHITES.load(Ordering::Acquire), LADDERS.load(Ordering::Acquire));
        if swept != sweeps || captured != taps || whited != whites || laddered != ladders {
            // A capture counts from 0 since Cal started (the owner's Sekonic scans match by order).
            let k = (captured != taps).then_some(captured);
            let white = k.is_none() && whited != whites;
            let ladder = k.is_none() && !white && laddered != ladders;
            swept = sweeps;
            captured = taps;
            whited = whites;
            laddered = ladders;
            if !BEHIND.load(Ordering::Acquire) {
                STOP.store(false, Ordering::Release);
                SWEEPING.store(true, Ordering::Release);
                match k {
                    Some(k) => sweep::capture_chip(grants, display, base, w, h, &view, k, &mut keeper),
                    None if white => sweep::white(grants, display, base, w, h, &view),
                    None if ladder => ladder::run(grants, display, base, w, h, &view, &buttons[CAPTURE]),
                    None => {
                        sweep::run(grants, display, base, w, h, &view, &mut keeper, runs);
                        runs += 1;
                    }
                }
                SWEEPING.store(false, Ordering::Release);
                lit = LIT.load(Ordering::Acquire);
                draw_rest(display, base, w, h, &buttons, lit);
                shown = None;
                // A tap that stopped a run is not a press of anything.
                SWEEPS.store(swept, Ordering::Release);
                TAPS.store(captured, Ordering::Release);
                WHITES.store(whited, Ordering::Release);
                LADDERS.store(laddered, Ordering::Release);
            }
        }
        let l = LIT.load(Ordering::Acquire);
        if l != lit {
            for (k, b) in buttons.iter().enumerate() {
                if lit as usize == k + 1 || l as usize == k + 1 {
                    draw_button(display, base, w, h, b, LABELS[k], if l as usize == k + 1 { HELD } else { FILL });
                }
            }
            lit = l;
        }
        if BEHIND.load(Ordering::Acquire) {
            shown = None;
        } else {
            let seq = view.map(|v| v.seq()).unwrap_or(0);
            if shown != Some(seq) {
                shown = Some(seq);
                match read_box(&view) {
                    Ok(b) => draw_meter(display, base, w, h, &buttons[CAPTURE], Ok(&b)),
                    Err(why) => draw_meter(display, base, w, h, &buttons[CAPTURE], Err(why)),
                }
            }
        }
        ferros_sys::wait_world(&BELL, seen, 0);
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    ferros_sys::panic_report(env!("CARGO_BIN_NAME"), info)
}

ferros_sys::entry!(payload_main, grows ferros_sys::HEAP_DEVICE, starts HEAP_START_LOG2);
