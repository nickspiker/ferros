//! The system's controls in front of the deck: the glass's trim, the console, the helm and the quick row (the drawer), as the device's display draws them and its map moves them.
//! - **What is the device's**: where everything stands (chrome/layout.rs, the display's solves over fluor's corners) and how it looks (chrome/paint.rs, the display's drawing over orb's vessel, fluor's `under`, the device's typeface and words); the gestures here are the map's (payloads/map/src/main.rs, its corner sessions; quick.rs `Quick`, `Flick`, `ease`, `level_at`).
//! - **What is this file's**: one layer the canvas's size, `out`, composed front to back as docs/PUCK-LAYERS.md orders the stack (the trim, then the console and the helm, then the quick row behind the console and clipped to the app's circle), for the compose to put in front of the pucks; on the device the display's render pass folds the same layers a row at a time.
//! - **What a browser changes**: nothing is switched but a number. The torch lights nothing, no radio stops, no sound plays; `sys` holds what the person set, and the page keeps it.
//!   As on the device since its trial of 2026-12-12, a switch is switched by a drag down on its circle and a ring is set by a drag down from it; a tap opens that thing's page on the device, and the demo has no pages, so a tap does nothing (owner, 2026-12-16, of the taps: "Whatever ferros normally does").
//! No timer: the drawer's settle and the helm's light move a step each shown frame (`step`).

pub mod layout;
pub mod paint;

use crate::puck::Env;
use core::ops::Range;
use fluor::pixel::{Blend, BlendMode};
use layout::{radio_of, Corner, GlassOutline, Panel, Zone, QUICK_N};
use paint::{Layer, QuickLook};

/// The glass's trim alone for a canvas `w` by `h`, as a layer (G2t16): the mask is black, its darkness whole, premultiplied its α in every lane.
/// What a device shows of its glass before anything runs on it, and all the front the boot's ring and the attest screen have.
pub fn trim_of(w: usize, h: usize) -> Vec<u64> {
    paint::trim(&Panel::new(w, h)).iter().map(|&a| (a as u64) * 0x0001_0001_0001_0001).collect()
}

/// The device's body round a glass `w` by `h` (paint.rs `body`), with no chrome made: the first thing drawn, before the device has power.
pub fn body_of(w: usize, h: usize, rim: usize, fill: u64, line: u64) -> (usize, usize, Vec<u64>) {
    paint::body(&Panel::new(w, h), rim, fill, line)
}

/// The camera's knockout on a glass `w` by `h`: centre and radius, canvas pixels.
pub fn hole_of(w: usize, h: usize) -> (f32, f32, f32) {
    Panel::new(w, h).hole
}

/// The settings the chrome shows and changes; the page keeps them in the vault.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sys {
    /// Preference 3: 32nds of a stop below the brightest, 0 the brightest.
    pub brightness: u8,
    /// Preference 39: 0 sound, 1 vibrate, 2 silent.
    pub sound: u8,
    /// The torch's level, 0 off to 255.
    pub torch: u8,
    pub dnd: bool,
    /// Preference 15: a bit a radio switched off, in the facts' order (cellular, WiFi, Bluetooth, NFC, GPS).
    pub radios_off: u8,
}

impl Default for Sys {
    /// A device no one has set: sound on, the torch off, every radio on, and the brightness a third of the way down its range.
    /// The page spreads the range over three stops of the picture's light (web.rs `dim`), so that is one stop under white with one above it and two below (owner, 2026-12-16: "start it out at one stop under 1:1=white brightness and let them go minus two stops and plus one from there").
    fn default() -> Sys {
        Sys { brightness: ((1u32 << 8) / 3) as u8, sound: 0, torch: 0, dnd: false, radios_off: 0 }
    }
}

/// What the helm asks of the deck.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
    DeckTap,
    DeckSwipe,
    BackTap,
    BackSwipe,
}

/// A switch's drag down (map quick.rs `Flick`): whether it took hold, and whether the pointer is outside the slop of where it landed now.
#[derive(Clone, Copy, Default)]
struct Flick {
    held: bool,
    out: bool,
}

/// A pointer dragging down from a ring (map quick.rs `Pull`).
#[derive(Clone, Copy)]
struct Pull {
    k: usize,
    bottom: f32,
    started: bool,
    below: bool,
}

/// What the pointer holds between a press and its release: the map's corner sessions.
enum Hold {
    /// A helm button: where the pointer landed, whether its swipe acted, and whether it went further than a roll.
    Helm { back: bool, from: (f64, f64), done: bool, far: bool },
    /// The quick row itself: from the doorway (a still tap there opens or shuts it) or from a quick circle dragged up.
    Row { door: bool, from: (f64, f64), moved: bool },
    /// A console circle, its place in the layout.
    Console { i: usize, from: (f64, f64), moved: bool, flick: Flick },
    /// A quick circle.
    Item { k: usize, from: (f64, f64), moved: bool, flick: Flick },
    /// Behind the row while it shows: the touch shut it and goes no further.
    Behind,
}

/// The helm's swipe and roll, as shares of the screen's harmonic span (map main.rs `HELM_SWIPE`, `HELM_ROLL`).
const HELM_SWIPE: f64 = 6.;
const HELM_ROLL: f64 = 12.;
/// The slop a press may move and still be a tap: the map's 24 pixels of husky's 1344 columns, a 56th of the width.
const SLOP_SHARE: f64 = 24. / 1344.;
/// A circle's drawing reaches past its radius (display quick.rs `SPRITE_REACH`).
const SPRITE_REACH: f32 = 3.;
/// Half the width of `ease`'s ends, and Simpson's slices for its ramp (map quick.rs `EASE_HALF`, `SLICES`).
const EASE_HALF: f32 = 1. / (1 << 3) as f32;
const SLICES: u32 = 1 << 4;
/// A helm light this near its goal is there: nothing more would show (display main.rs `helm_draw`, a 256th).
const LIGHT_REST: f32 = 1. / (1 << 8) as f32;

/// The bump step integrated from 0 to t (map quick.rs `bump_ramp`): 0 at t ≤ 0, t − ½ at t ≥ 1, between them by Simpson's rule; the tests are its definition, as the step's are.
fn bump_ramp(t: f32) -> f32 {
    if t <= 0. {
        return 0.;
    }
    if t >= 1. {
        return t - 0.5;
    }
    let h = t * (1. / SLICES as f32);
    let mut sum = paint::bump_step(t);
    for k in 1..SLICES {
        sum += paint::bump_step(k as f32 * h) * if k & 1 == 1 { 4. } else { 2. };
    }
    sum * h * (1. / 3.)
}

/// A ring's share eased at its ends (map quick.rs `ease`): the value itself thru the middle, exactly 0 from −EASE_HALF down and exactly 1 from 1 + EASE_HALF up, C∞.
fn ease(p: f32) -> f32 {
    let corner = |x: f32| 2. * EASE_HALF * bump_ramp(x * (1. / (2. * EASE_HALF)) + 0.5);
    1. - corner(1. - corner(p))
}

/// A ring's share with the pointer at row `y` (map quick.rs `level_at`): exactly 0 at and above `bottom` (the circle's bottom edge), exactly 1 at and below `mid` (the screen's vertical middle).
fn level_at(y: f32, bottom: f32, mid: f32) -> f32 {
    ease(-EASE_HALF + (y - bottom) / (mid - bottom) * (1. + 2. * EASE_HALF))
}

/// A drag that is a circle's own and not the row's (map quick.rs `down`): down, and more down than across.
fn down(dx: f64, dy: f64) -> bool {
    dy > 0. && dy.abs() > dx.abs()
}

pub struct Chrome {
    /// The front layer, the canvas's size: α + premultiplied darkness at 16 bits, to go in front of the pucks by `under`.
    pub out: Vec<u64>,
    pub sys: Sys,
    /// Set whenever `sys` changed and is to be kept (at a lift, as the device keeps); the page clears it.
    pub changed: bool,
    panel: Panel,
    circles: Vec<(f32, f32, f32, Corner)>,
    row: [(f32, f32, f32); QUICK_N],
    /// The trim alone, the canvas's size, as a layer.
    trim: Vec<u64>,
    /// The console (the top rows), the quick row at rest (its band) and the helm (the bottom rows).
    top: Layer,
    quick: Layer,
    bot: Layer,
    /// The quick row's offset, whole pixels: 0 hidden, `slide` open; where it is headed, and whether it is on its way (map quick.rs `Quick`).
    off: i64,
    slide: i64,
    target: i64,
    settling: bool,
    grab: Option<(i64, i64)>,
    from_open: bool,
    held: Option<usize>,
    pull: Option<Pull>,
    bright_arc: Option<f32>,
    torch_arc: Option<f32>,
    /// The radios that were off before every radio was switched off (the device's preference 41), and the level the torch last had on.
    before: u8,
    /// The helm's light, deck then back: where it is and where it is headed.
    level: [f32; 2],
    goal: [f32; 2],
    hold: Option<Hold>,
    /// A swipe that acted while the pointer was still down, for `acted` or the release to hand on.
    act: Option<Act>,
    /// What each layer was last drawn from, and the offset `out` was last composed at; None not drawn.
    con_drawn: Option<(u8, String, String)>,
    quick_drawn: Option<QuickLook>,
    helm_drawn: Option<[f32; 2]>,
    off_drawn: i64,
    /// The Eagle second the console's words next change, as its last draw found it.
    next: f64,
}

impl Chrome {
    /// The device's body round this glass (paint.rs `body`), `rim` pixels wide along the straights: its width, height and pixels.
    pub fn body(&self, rim: usize, fill: u64, line: u64) -> (usize, usize, Vec<u64>) {
        paint::body(&self.panel, rim, fill, line)
    }

    /// The chrome for a canvas `w` by `h`: everything solved once for the size, the trim and the middle rows composed.
    pub fn new(w: usize, h: usize, sys: Sys) -> Chrome {
        let panel = Panel::new(w, h);
        let outline = GlassOutline::new(&panel);
        let circles = layout::corners(&panel, &outline);
        let (row, floor) = layout::quick(&panel, &outline);
        let trim = trim_of(w, h);
        let (chrome_top, chrome_bot) = panel.chrome_rows();
        // The console's rows (display quick.rs `rows`): the app circle's chrome rows, or down to the quick row's floor and its circles' reach, whichever is lower.
        let need = floor as usize + (1 << 2);
        let top_rows = if need > chrome_top { need } else { chrome_top };
        // The rows the seven circles cover at rest, open (display quick.rs `init`'s band).
        let band = row.iter().fold((i64::MAX, i64::MIN), |(a, b), &(_, y, r)| (a.min(libm::floorf(y - r - SPRITE_REACH) as i64), b.max(libm::ceilf(y + r + SPRITE_REACH) as i64)));
        let (_, cy, rr) = panel.circle();
        // The slide's length (display quick.rs `slide_len`): from hidden, every pixel of the row above the app circle's top, to open.
        let slide = band.1 - libm::floorf(cy - rr) as i64;
        Chrome {
            out: trim.clone(),
            sys,
            changed: false,
            panel,
            circles,
            row,
            trim,
            top: Layer::new(w, 0, top_rows),
            quick: Layer::new(w, band.0, (band.1 - band.0) as usize),
            bot: Layer::new(w, (h - chrome_bot) as i64, chrome_bot),
            off: 0,
            slide,
            target: 0,
            settling: false,
            grab: None,
            from_open: false,
            held: None,
            pull: None,
            bright_arc: None,
            torch_arc: None,
            before: 0,
            level: [0.; 2],
            goal: [0.; 2],
            hold: None,
            act: None,
            con_drawn: None,
            quick_drawn: None,
            helm_drawn: None,
            off_drawn: 0,
            next: f64::NEG_INFINITY,
        }
    }

    pub fn size(&self) -> (usize, usize) {
        (self.panel.w, self.panel.h)
    }

    /// The app's circle (ferros_sys `active_circle`): centre x, y and radius, canvas pixels.
    pub fn circle(&self) -> (f64, f64, f64) {
        let (x, y, r) = self.panel.circle();
        (x as f64, y as f64, r as f64)
    }

    /// The trim alone (the glass's edge mask, its hairline, the camera hole's knockout) as a layer the canvas's size: what is in front of a screen with no controls, the attest screen's.
    pub fn trim(&self) -> &[u64] {
        &self.trim
    }

    /// The corners' circles as solved: centre, radius and what each is.
    pub fn corners(&self) -> &[(f32, f32, f32, Corner)] {
        &self.circles
    }

    /// The quick row's circles at rest, open, left to right: radios off, sound, brightness, permissions, torch, do not disturb, screencap.
    pub fn quick_row(&self) -> &[(f32, f32, f32); QUICK_N] {
        &self.row
    }

    /// The camera hole's knockout: centre and radius, canvas pixels.
    pub fn hole(&self) -> (f32, f32, f32) {
        self.panel.hole
    }

    /// How far open the drawer is, 0 hidden to 1 open.
    pub fn open(&self) -> f64 {
        self.off as f64 / self.slide as f64
    }

    /// A helm button's light set (the display's op 54): it jumps up at once and halves on the way down each shown frame (`step`).
    fn light(&mut self, back: bool, to: f32) {
        let k = back as usize;
        self.goal[k] = to;
        if to >= self.level[k] {
            self.level[k] = to;
        }
    }

    /// Head open (1) or hidden (0), from wherever it is (map quick.rs `settle_to`).
    fn settle_to(&mut self, open: i64) {
        self.grab = None;
        self.target = open * self.slide;
        self.settling = self.off != self.target;
    }

    /// The pointer went down at (x, y), canvas pixels. True when the chrome takes it: the helm, the console, the doorway, the open drawer or a touch behind it; false leaves it to the deck.
    /// Whose a pixel is, is the display's hit map (hit.rs `bars_row`): outside the app's circle the helm's halves at the bottom and the dash's zones at the top; inside it the quick circles while the row stands open, behind the row while any of it shows, and the scene's otherwise.
    pub fn press(&mut self, x: f64, y: f64) -> bool {
        let (w, h) = (self.panel.w as f64, self.panel.h as f64);
        let (cx, cy, rr) = self.circle();
        let from = (x, y);
        let hold = if (x - cx) * (x - cx) + (y - cy) * (y - cy) > rr * rr {
            if y > h * 0.5 {
                // Deck right of the middle, Back left of it; lit at once, half.
                let back = x < libm::floor((w + 1.) * 0.5);
                self.light(back, 0.5);
                self.act = None;
                Hold::Helm { back, from, done: false, far: false }
            } else {
                match layout::dash(&self.panel, &self.circles, x as f32, y as f32) {
                    Zone::Doorway => {
                        self.take(y as i64);
                        Hold::Row { door: true, from, moved: false }
                    }
                    Zone::Circle(i) => Hold::Console { i, from, moved: false, flick: Flick::default() },
                }
            }
        } else if self.off == self.slide && !self.settling {
            let on = self.row.iter().position(|&(qx, qy, qr)| {
                let (dx, dy) = (x as f32 - qx, y as f32 - qy);
                dx * dx + dy * dy <= qr * qr
            });
            match on {
                Some(k) => {
                    // Held (lighter), and on a ring its drag readied, from its bottom edge (map quick.rs `hold`).
                    self.held = Some(k);
                    if k == paint::BRIGHTNESS || k == paint::TORCH {
                        self.pull = Some(Pull { k, bottom: self.row[k].1 + self.row[k].2, started: false, below: false });
                    }
                    Hold::Item { k, from, moved: false, flick: Flick::default() }
                }
                None => {
                    self.settle_to(0);
                    Hold::Behind
                }
            }
        } else if self.off > 0 || self.settling {
            self.settle_to(0);
            Hold::Behind
        } else {
            return false;
        };
        self.hold = Some(hold);
        true
    }

    /// A pointer took hold of the row at screen row `y` (map quick.rs `take`): the stepping lets go of it, and it follows the pointer from where it is.
    fn take(&mut self, y: i64) {
        self.settling = false;
        self.grab = Some((self.off, y));
        self.from_open = self.off * 2 >= self.slide;
    }

    /// The pointer, now at row `y`: the row moves with it one to one (map quick.rs `drag`).
    /// WHY the bounds: the row slides between hidden and open and has nowhere to be past either (its layer holds its rows only between); the map holds it the same way.
    fn drag(&mut self, y: i64) {
        let Some((o0, y0)) = self.grab else { return };
        let o = o0 + y - y0;
        self.off = if o < 0 { 0 } else if o > self.slide { self.slide } else { o };
    }

    /// The pointer dragging down from a ring is at row `y` (map quick.rs `pull_to`): nothing until it first goes below the circle's bottom edge; from then the level is where the pointer is, set live and kept at the lift.
    fn pull_to(&mut self, y: f32) {
        let Some(mut p) = self.pull else { return };
        p.started = true;
        p.below |= y > p.bottom;
        self.pull = Some(p);
        if !p.below {
            return;
        }
        let share = level_at(y, p.bottom, self.panel.h as f32 * 0.5);
        // The share as a byte, to the nearest: `level_at` is exactly 0 and 1 at its ends, so the byte runs 0 to 255.
        if p.k == paint::BRIGHTNESS {
            self.bright_arc = Some(share);
            self.sys.brightness = (255. * (1. - share) + 0.5) as u8;
        } else {
            self.torch_arc = Some(share);
            self.sys.torch = (255. * share + 0.5) as u8;
        }
    }

    /// The pointer moved to (x, y) while down. True when a frame is wanted.
    pub fn moved(&mut self, x: f64, y: f64) -> bool {
        let (w, h) = (self.panel.w as f64, self.panel.h as f64);
        let slop = w * SLOP_SHARE;
        let past = |from: (f64, f64)| (x - from.0) * (x - from.0) + (y - from.1) * (y - from.1) > slop * slop;
        let Some(hold) = self.hold.take() else { return false };
        let (hold, frame) = match hold {
            Hold::Helm { back, from, mut done, mut far } => {
                // The swipe inward (map main.rs): the pointer's travel along the line from where it landed toward the screen's centre, and across it.
                let (ux, uy) = (w * 0.5 - from.0, h * 0.5 - from.1);
                let (dx, dy) = (x - from.0, y - from.1);
                let ul = libm::sqrt(ux * ux + uy * uy);
                let (inward, across) = ((dx * ux + dy * uy) / ul, (dx * uy - dy * ux) / ul);
                let span = 2. * w * h / (w + h);
                let reach = span / HELM_SWIPE;
                // Gone further than a roll any way: no longer a tap, whatever it does next.
                far |= dx * dx + dy * dy > (span / HELM_ROLL) * (span / HELM_ROLL);
                // Past a sixth of the span and more along the line than across, the button acts, once a touch.
                if !done && inward > reach && inward > across.abs() {
                    done = true;
                    self.act = Some(if back { Act::BackSwipe } else { Act::DeckSwipe });
                }
                // The light follows the swipe: half at the landing, toward full as the pointer comes in, full once it acted.
                self.light(back, if done { 1. } else { (0.5 * (1. + libm::tanh(inward / reach))) as f32 });
                (Hold::Helm { back, from, done, far }, true)
            }
            Hold::Row { door, from, moved } => {
                let was = self.off;
                self.drag(y as i64);
                (Hold::Row { door, from, moved: moved || past(from) }, self.off != was)
            }
            Hold::Console { i, from, moved, mut flick } => {
                let moved = moved || past(from);
                // A radio's circle dragged down (the trial of 2026-12-12): read once the touch is past the slop; where the pointer is now decides at the lift.
                if moved && radio_of(self.circles[i].3).is_some_and(|r| r < 5) {
                    let (dx, dy) = (x - from.0, y - from.1);
                    flick.held |= down(dx, dy);
                    flick.out = flick.held && dx * dx + dy * dy > slop * slop;
                }
                (Hold::Console { i, from, moved, flick }, false)
            }
            Hold::Item { k, from, moved, mut flick } => {
                let moved = moved || past(from);
                let (dx, dy) = (x - from.0, y - from.1);
                let level = k == paint::BRIGHTNESS || k == paint::TORCH;
                let switch = k == paint::RADIOS_OFF || k == paint::SOUND || k == paint::DND;
                if !moved {
                    (Hold::Item { k, from, moved, flick }, false)
                } else if self.pull.is_some_and(|p| p.started) || level && down(dx, dy) {
                    // A ring dragged down is its level; once the drag took hold it keeps the pointer whichever way it goes.
                    self.pull_to(y as f32);
                    (Hold::Item { k, from, moved, flick }, true)
                } else if flick.held || switch && down(dx, dy) {
                    flick.held |= down(dx, dy);
                    flick.out = flick.held && dx * dx + dy * dy > slop * slop;
                    (Hold::Item { k, from, moved, flick }, false)
                } else if dy.abs() > dx.abs() {
                    // Up from a ring or a switch, or up or down from screencap or permissions, moves the row (pushed back up, it shuts).
                    self.held = None;
                    self.pull = None;
                    self.take(y as i64);
                    (Hold::Row { door: false, from, moved: true }, true)
                } else {
                    (Hold::Item { k, from, moved, flick }, false)
                }
            }
            Hold::Behind => (Hold::Behind, false),
        };
        self.hold = Some(hold);
        frame
    }

    /// A helm swipe that acted while the pointer is still down, as the device acts on it (the map acts the moment the swipe goes far enough): taken once; one not taken here comes back from `release`.
    pub fn acted(&mut self) -> Option<Act> {
        self.act.take()
    }

    /// The pointer came up at (x, y). The helm's taps and swipes come back for the deck to act on: a swipe went inward past a sixth of the span and more inward than across, a tap never moved past a twelfth of it.
    pub fn release(&mut self, _x: f64, _y: f64) -> Option<Act> {
        match self.hold.take()? {
            Hold::Helm { back, done, far, .. } => {
                // The button let go: its light out, by halves.
                self.light(back, 0.);
                let swiped = self.act.take();
                if done {
                    swiped
                } else if !far {
                    Some(if back { Act::BackTap } else { Act::DeckTap })
                } else {
                    None
                }
            }
            Hold::Row { door, moved, .. } => {
                if !moved && door {
                    // A still tap in the doorway: open from hidden, hidden from open (map quick.rs `toggle`).
                    let open = !(self.target == self.slide && self.off > 0);
                    self.settle_to(open as i64);
                } else if self.grab.take().is_some() {
                    // Open when pulled past a third of the way, or pushed from open and not back past a third (map quick.rs `release`).
                    let third = self.slide / 3;
                    let open = if self.from_open { self.off > self.slide - third } else { self.off >= third };
                    self.settle_to(open as i64);
                }
                None
            }
            Hold::Console { i, flick, .. } => {
                if let (true, Some(r)) = (flick.out, radio_of(self.circles[i].3).filter(|&r| r < 5)) {
                    self.sys.radios_off ^= 1 << r;
                    self.changed = true;
                }
                None
            }
            Hold::Item { k, moved, flick, .. } => {
                // A ring's drag ends: its level kept now, once (map quick.rs `let_go`).
                if self.pull.take().is_some_and(|p| p.below) {
                    self.changed = true;
                }
                self.held = None;
                let pulled = self.bright_arc.take().is_some() | self.torch_arc.take().is_some();
                let switch = k == paint::RADIOS_OFF || k == paint::SOUND || k == paint::DND;
                // A switch dragged down is switched at the lift; a still tap is the page's on the device, and nothing here.
                if !pulled && switch && flick.out {
                    self.switch(k);
                } else if !pulled && !moved && k == paint::SCREENCAP {
                    // The row shuts, as it does before the device takes its picture; no picture is taken here.
                    self.settle_to(0);
                }
                None
            }
            Hold::Behind => None,
        }
    }

    /// Switch circle `k` switched (map quick.rs `switch`).
    fn switch(&mut self, k: usize) {
        match k {
            paint::RADIOS_OFF => {
                // Every radio off, the set that was off kept; from all off, that set back (all on when it was all of them).
                let off = self.sys.radios_off & 0x1F;
                if off == 0x1F {
                    self.sys.radios_off = if self.before == 0x1F { 0 } else { self.before };
                } else {
                    self.before = off;
                    self.sys.radios_off = 0x1F;
                }
            }
            // Sound, vibrate, silent, round again.
            paint::SOUND => self.sys.sound = (self.sys.sound + 1) % 3,
            _ => self.sys.dnd = !self.sys.dnd,
        }
        self.changed = true;
    }

    /// The pointer was taken away (the browser's cancel): nothing acts; the helm's light goes out, a pulled row settles where a lift would send it, and a ring keeps the level it was dragged to.
    pub fn cancel(&mut self) {
        match self.hold.take() {
            Some(Hold::Helm { back, .. }) => {
                self.light(back, 0.);
                self.act = None;
            }
            Some(Hold::Row { .. }) => {
                if self.grab.take().is_some() {
                    let third = self.slide / 3;
                    let open = if self.from_open { self.off > self.slide - third } else { self.off >= third };
                    self.settle_to(open as i64);
                }
            }
            Some(Hold::Item { .. }) => {
                self.changed |= self.pull.take().is_some_and(|p| p.below);
                self.held = None;
                self.bright_arc = None;
                self.torch_arc = None;
            }
            _ => {}
        }
    }

    /// One shown frame: what is left of the drawer's way halves (map quick.rs `step`, the half of a pixel dropped), and each helm light above its goal halves toward it (display main.rs `helm_draw`). True while anything still moves.
    /// The device tunes both at 60 shown frames a second and steps by 2^(−60/rate) on a faster panel; here each shown frame is one tuned frame, so a 120 Hz screen settles in half the time.
    pub fn step(&mut self) -> bool {
        let mut moving = false;
        if self.settling {
            let left = self.target - self.off;
            self.off = self.target - left.signum() * (left.abs() >> 1);
            self.settling = self.off != self.target;
            moving |= self.settling;
        }
        for k in 0..2 {
            let (cur, goal) = (self.level[k], self.goal[k]);
            let mut next = if goal >= cur { goal } else { goal + (cur - goal) * 0.5 };
            if libm::fabsf(next - goal) < LIGHT_REST {
                next = goal;
            }
            self.level[k] = next;
            moving |= next != goal;
        }
        moving
    }

    /// What changed drawn again and composed into `out`: the top rows that changed and the bottom rows that changed, None where nothing did.
    pub fn draw_parts(&mut self, env: &mut Env) -> [Option<Range<usize>>; 2] {
        let (w, h) = (self.panel.w, self.panel.h);
        let mut top = false;
        // The console: drawn again when its words or a switch changed.
        let clock = paint::clock(env.now, env.zone, env.base);
        self.next = clock.next;
        if !self.con_drawn.as_ref().is_some_and(|k| k.0 == self.sys.radios_off && k.1 == clock.time && k.2 == clock.date) {
            paint::console(&mut self.top, env.glyphs, &self.circles, h, self.sys.radios_off, &clock);
            self.con_drawn = Some((self.sys.radios_off, clock.time, clock.date));
            top = true;
        }
        // The quick row: drawn again when its look changed, and only while any of it shows.
        let look = QuickLook { radios_off: self.sys.radios_off, sound: self.sys.sound, brightness: self.sys.brightness, torch: self.sys.torch, dnd: self.sys.dnd, held: self.held, bright_arc: self.bright_arc, torch_arc: self.torch_arc };
        if self.off > 0 && self.quick_drawn != Some(look) {
            paint::quick(&mut self.quick, env.glyphs, &self.row, &look);
            self.quick_drawn = Some(look);
            top = true;
        }
        top |= self.off != self.off_drawn;
        self.off_drawn = self.off;
        let mut parts = [None, None];
        if top {
            self.compose_top();
            parts[0] = Some(0..self.top.rows);
        }
        if self.helm_drawn != Some(self.level) {
            paint::helm(&mut self.bot, &self.panel, &self.circles, self.level);
            self.helm_drawn = Some(self.level);
            let y0 = h - self.bot.rows;
            for (o, (&t, &b)) in self.out[y0 * w..].iter_mut().zip(self.trim[y0 * w..].iter().zip(&self.bot.px)) {
                *o = t.under_premult(b, BlendMode::Normal);
            }
            parts[1] = Some(y0..h);
        }
        parts
    }

    /// `draw_parts` as one span of rows: from the first row that changed to the last, None when nothing did. When the top and the bottom both changed that is every row; `draw_parts` names the two apart.
    pub fn draw(&mut self, env: &mut Env) -> Option<Range<usize>> {
        match self.draw_parts(env) {
            [Some(a), Some(b)] => Some(a.start..b.end),
            [a, b] => a.or(b),
        }
    }

    /// The top rows of `out`, front to back: the trim, the console under it, then the quick row under both at its offset, clipped to the app's circle so it comes out from behind the circle's top (display quick.rs `compose`).
    fn compose_top(&mut self) {
        let w = self.panel.w;
        let (cx, cy, rr) = self.panel.circle();
        let d = self.off - self.slide;
        for y in 0..self.top.rows {
            let r = y * w..(y + 1) * w;
            let out = &mut self.out[r.clone()];
            for (o, (&t, &c)) in out.iter_mut().zip(self.trim[r.clone()].iter().zip(&self.top.px[r])) {
                *o = t.under_premult(c, BlendMode::Normal);
            }
            // The row of the quick layer that stands on this screen row now, and the app circle's chord here.
            let j = y as i64 - d - self.quick.y0;
            let dy = y as f32 + 0.5 - cy;
            let h2 = rr * rr - dy * dy;
            if self.off <= 0 || j < 0 || j >= self.quick.rows as i64 || h2 <= 0. {
                continue;
            }
            let half = libm::sqrtf(h2);
            let (cl, cr) = (cx - half, cx + half);
            let src = &self.quick.px[j as usize * w..(j as usize + 1) * w];
            // WHY the bounds: the chord's columns are float geometry and the screen holds columns 0 to w; on these rows the chord lies inside them, and a canvas where it did not would index past the row.
            let (a, b) = (if cl > 0. { libm::floorf(cl) as usize } else { 0 }, if cr < w as f32 { libm::ceilf(cr) as usize } else { w });
            for x in a..b {
                let s = src[x];
                if s == 0 {
                    continue;
                }
                // The share of the pixel inside the chord: the overlap of [x, x + 1] with it, a share by definition; whole everywhere but the two columns the arc crosses.
                let (p, q) = (if x as f32 > cl { x as f32 } else { cl }, if ((x + 1) as f32) < cr { (x + 1) as f32 } else { cr });
                let cov = q - p;
                let s = if cov >= 1. { s } else { ferros_puck::square::cover(s, (cov * 65535.) as u32) };
                out[x] = out[x].under_premult(s, BlendMode::Normal);
            }
        }
    }

    /// Eagle seconds at which the chrome next looks different with no input: the clock's words' next change, as the last draw found it (now, before the first).
    pub fn deadline(&self, env: &Env) -> f64 {
        if self.con_drawn.is_some() { self.next } else { env.now }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glyphs() -> ferros_glyphs::Glyphs {
        ferros_glyphs::Glyphs::with_arena(ferros_glyphs::FONT, 1 << 15).unwrap()
    }

    /// Noon in a zone eight hours west, 2026-12-16.
    fn env(glyphs: &mut ferros_glyphs::Glyphs) -> Env<'_> {
        Env { now: ferros_tide::eagle_from_unix(1_797_451_200), zone: -8 * 3600, base: 10, place: ferros_sky::Place::deg(47.6, -122.3), theme: 0, glyphs }
    }

    const W: usize = 672;
    const H: usize = 1496;

    /// The first draw composes the top and the bottom; the trim stands in front (the corner outside the glass opaque black), a console circle and the Deck ring show, the middle of the glass is clear, and nothing more is drawn until something changes.
    #[test]
    fn draws_the_trim_the_console_and_the_helm() {
        let mut g = glyphs();
        let mut c = Chrome::new(W, H, Sys::default());
        assert_eq!(c.trim().len(), W * H);
        assert_eq!(c.draw(&mut env(&mut g)), Some(0..H));
        assert_eq!(c.out[0], u64::MAX, "the corner outside the glass is the mask");
        assert_eq!(c.out[H / 2 * W + W / 2], 0, "the middle of the glass is clear");
        let alpha = |x: f32, y: f32| c.out[y as usize * W + x as usize] >> 48;
        for what in [Corner::Clock, Corner::Wifi, Corner::Battery] {
            let &(x, y, r, _) = c.corners().iter().find(|k| k.3 == what).unwrap();
            assert!(alpha(x + r * 0.5, y + r * 0.5) > 0xE000, "{what:?}'s body is not drawn");
        }
        let &(x, y, r, _) = c.corners().iter().find(|k| k.3 == Corner::Deck).unwrap();
        assert!(alpha(x + r - 1., y) > 0x8000, "Deck's ring is not drawn");
        // Darkness never passes α anywhere: the layer is a premultiplied composite.
        assert!(c.out.iter().all(|&p| (0..3).all(|k| p >> (16 * k) & 0xFFFF <= p >> 48)));
        assert_eq!(c.draw(&mut env(&mut g)), None);
        let e = env(&mut g);
        assert_eq!(c.deadline(&e), e.now + 60.);
    }

    /// The doorway: a drag down from the camera pulls the drawer one to one, a lift past a third lets it settle open by halves, and a touch behind it shuts it.
    #[test]
    fn the_doorway_opens_the_drawer() {
        let mut g = glyphs();
        let mut c = Chrome::new(W, H, Sys::default());
        let (hx, hy, _) = c.hole();
        assert!(!c.press(W as f64 * 0.5, H as f64 * 0.5), "the middle of the glass is the deck's");
        assert!(c.press(hx as f64, hy as f64));
        assert!(c.moved(hx as f64, hy as f64 + 100.));
        assert_eq!(c.off, 100);
        assert_eq!(c.release(hx as f64, hy as f64 + 100.), None);
        let mut frames = 0;
        while c.step() {
            frames += 1;
            assert!(frames < 1 << 6, "the drawer never settles");
        }
        assert_eq!(c.open(), 1.);
        assert!(c.draw(&mut env(&mut g)).is_some());
        // Open, the middle circle's body is on the glass inside the app's circle.
        let (x, y, r) = c.quick_row()[3];
        assert!(c.out[(y + r * 0.5) as usize * W + x as usize] >> 48 > 0xE000);
        // A still tap in the doorway shuts it; open again, a touch behind it shuts it too.
        assert!(c.press(hx as f64, hy as f64));
        c.release(hx as f64, hy as f64);
        while c.step() {}
        assert_eq!(c.open(), 0.);
        assert!(c.press(hx as f64, hy as f64));
        c.release(hx as f64, hy as f64);
        while c.step() {}
        assert_eq!(c.open(), 1.);
        assert!(c.press(W as f64 * 0.5, H as f64 * 0.75));
        c.release(W as f64 * 0.5, H as f64 * 0.75);
        while c.step() {}
        assert_eq!(c.open(), 0.);
    }

    fn opened() -> Chrome {
        let mut c = Chrome::new(W, H, Sys::default());
        let (hx, hy, _) = c.hole();
        c.press(hx as f64, hy as f64);
        c.release(hx as f64, hy as f64);
        while c.step() {}
        c
    }

    /// The rings: a drag down from brightness sets it live from the circle's bottom edge to the screen's middle and is kept at the lift; the torch likewise.
    #[test]
    fn a_ring_dragged_down_is_its_level() {
        let mut c = opened();
        let (x, y, r) = c.quick_row()[paint::BRIGHTNESS];
        let (x, y, bottom) = (x as f64, y as f64, (y + r) as f64);
        assert!(c.press(x, y));
        // Still above the circle's bottom edge: nothing changes.
        c.moved(x, bottom - 2.);
        assert_eq!(c.sys.brightness, Sys::default().brightness);
        // At the bottom edge the dimmest, at the screen's middle the brightest, between them between.
        c.moved(x, bottom + 1.);
        assert_eq!(c.sys.brightness, 255);
        c.moved(x, (bottom + H as f64 * 0.5) * 0.5);
        assert!((c.sys.brightness as i32 - 128).abs() < 3, "half way is {}", c.sys.brightness);
        assert!(!c.changed);
        c.release(x, 0.);
        assert!(c.changed);
        assert!((c.sys.brightness as i32 - 128).abs() < 3);
        c.changed = false;
        let (x, y, r) = c.quick_row()[paint::TORCH];
        let (x, y) = (x as f64, y as f64);
        c.press(x, y);
        c.moved(x, H as f64 * 0.5);
        c.release(x, H as f64 * 0.5);
        assert_eq!((c.sys.torch, c.changed), (255, true));
        let _ = r;
        // A tap is its page's on the device: here it leaves the torch as it is.
        c.press(x, y);
        c.release(x, y);
        assert_eq!(c.sys.torch, 255);
    }

    /// The switches: sound goes round its three modes by a drag down and a tap leaves it, do not disturb and radios off switch, and a console radio dragged down flips its own bit.
    #[test]
    fn the_switches_switch() {
        let mut c = opened();
        let at = |c: &Chrome, k: usize| (c.quick_row()[k].0 as f64, c.quick_row()[k].1 as f64);
        let (x, y) = at(&c, paint::SOUND);
        let down = |c: &mut Chrome, x: f64, y: f64| {
            c.press(x, y);
            c.moved(x, y + 40.);
            c.release(x, y + 40.);
        };
        c.press(x, y);
        c.release(x, y);
        assert_eq!(c.sys.sound, 0, "a tap is the page's, and switches nothing");
        c.press(x, y);
        c.moved(x, y + 40.);
        assert_eq!(c.sys.sound, 0, "nothing is switched before the lift");
        c.release(x, y + 40.);
        assert_eq!(c.sys.sound, 1);
        for want in [2, 0] {
            down(&mut c, x, y);
            assert_eq!(c.sys.sound, want);
        }
        let (x, y) = at(&c, paint::DND);
        down(&mut c, x, y);
        assert!(c.sys.dnd);
        // A console radio dragged down: WiFi's bit, 1.
        let &(wx, wy, _, _) = c.corners().iter().find(|k| k.3 == Corner::Wifi).unwrap();
        // The drawer is open, and the console is not behind it: its circle takes the press.
        assert!(c.press(wx as f64, wy as f64));
        c.moved(wx as f64, wy as f64 + 40.);
        c.release(wx as f64, wy as f64 + 40.);
        assert_eq!(c.sys.radios_off, 2);
        // Radios off: every radio, and back to the set that was off.
        let (x, y) = at(&c, paint::RADIOS_OFF);
        down(&mut c, x, y);
        assert_eq!(c.sys.radios_off, 0x1F);
        down(&mut c, x, y);
        assert_eq!(c.sys.radios_off, 2);
        assert!(c.changed);
    }

    /// The helm: a still tap on Deck is its tap, lit half at the landing and out by halves after; a swipe inward from Back is its swipe, once, and no tap follows.
    #[test]
    fn the_helm_taps_and_swipes() {
        let mut c = Chrome::new(W, H, Sys::default());
        let &(dx, dy, _, _) = c.corners().iter().find(|k| k.3 == Corner::Deck).unwrap();
        let &(bx, by, _, _) = c.corners().iter().find(|k| k.3 == Corner::Back).unwrap();
        assert!(c.press(dx as f64, dy as f64));
        assert_eq!(c.level[0], 0.5);
        assert_eq!(c.release(dx as f64, dy as f64), Some(Act::DeckTap));
        let mut frames = 0;
        while c.step() {
            frames += 1;
        }
        assert!(frames > 2 && c.level[0] == 0.);
        // Back, swiped toward the screen's centre past a sixth of the span.
        assert!(c.press(bx as f64, by as f64));
        let (ux, uy) = (W as f64 * 0.5 - bx as f64, H as f64 * 0.5 - by as f64);
        let ul = libm::sqrt(ux * ux + uy * uy);
        let span = 2. * (W * H) as f64 / (W + H) as f64;
        let far = span / 6. + 4.;
        c.moved(bx as f64 + ux / ul * far, by as f64 + uy / ul * far);
        assert_eq!(c.level[1], 1.);
        assert_eq!(c.release(0., 0.), Some(Act::BackSwipe));
        // A roll past a twelfth that never went inward far enough is neither.
        assert!(c.press(bx as f64, by as f64));
        c.moved(bx as f64 + span / 10., by as f64);
        assert_eq!(c.release(0., 0.), None);
    }
}
