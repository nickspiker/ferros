//! basecalc as a puck (docs/PUCKS.md; owner, 2026-11-18: "basecalc calculator! Well, a nice GUI puck version anyway"): the pad (window.rs's `Pad`: the same keys, layout, display and vault) drawn into the puck's square at the size its circle has on the deck, upright (the display turns it with the circle), and every key pressed by a tap that passes thru to it from the deck (owner: "a simple tap passes thru so we can make our dozenal calculator work too"; one finger dragging moves the circle, two size and turn it, both the deck's).
//! Built with `--features puck` (tools/basecalc-kist.sh), its capsule declaring `puck`: its square is in its surface's slot (3), its link to the display the first asked slot (7).

use crate::sys;
use crate::dial::{label_in, negative, paint, Act, Dial, Drawn, Kept, Screen, QUICK};
use crate::window::{open_vault, restore, writer, Pad};
use basecalc::{Role, Span};
use basecalc_kist::calc::Shown;
use basecalc_kist::keys::{self, digits, state, Key};
use std::sync::{Arc, Condvar, Mutex};

/// The square's slot (its surface's) and the `puck` endpoint (the first asked want).
const SQUARE: u64 = 3;
const PUCK: u64 = 7;
/// The calls (ferros_puck `call`).
const WATCH: u8 = 1;
const SHOW: u8 = 3;
const OK: u8 = 0;
const TAPS: usize = 1 << 3;
/// The most drag points a WATCH answer carries, and a drag point's phases (ferros_puck `call::DRAGS`, `DRAG_DOWN`, `DRAG_MOVE`, `DRAG_UP`): where the finger landed, where it is now, where it lifted; any other is the touch taken away (`DRAG_CANCEL`).
const DRAGS: usize = 1 << 3;
const DRAG_DOWN: u8 = 0;
const DRAG_MOVE: u8 = 1;
const DRAG_UP: u8 = 2;
/// WATCH's `wants`: a finger's landing said at once (ferros_puck `call::PRESS`).
const PRESS: u8 = 1 << 2;
/// The most pixels a side of a square has (ferros_puck `SIDE_MOST`): what a side's 16 bits hold, no room's limit.
const SIDE_MOST: u16 = 0xFFFE;

/// What the display last said: the view's count, on the glass, its diameter; and the taps not yet taken (Q14 of the radius, the face's frame).
#[derive(Default)]
struct Heard {
    count: u32,
    shown: bool,
    d: u16,
    taps: Vec<(i16, i16)>,
    /// The points of a finger on the dial not yet taken, as a tap's, each with its phase.
    drags: Vec<(i16, i16, u8)>,
    /// A display ended with the watch held: the one that comes next has no square of this puck's, so the face is drawn and handed over again whether or not the view changed (2026-12-13, the Pro: after a display restart the dial stayed its icon until a pinch changed its size, since a face is drawn again only on a change).
    renewed: bool,
}

/// The watch: held on the display until the circle's view moves or a tap comes, its answer handed to the main loop.
fn watcher(heard: Arc<(Mutex<Heard>, Condvar)>) {
    let mut seen = 0u32;
    let (mut failed, mut answered) = (false, false);
    loop {
        let mut m = [0u8; 6];
        m[0] = WATCH;
        m[1..5].copy_from_slice(&seen.to_le_bytes());
        m[5] = PRESS;
        let mut r = [0u8; 14 + 4 * TAPS + 1 + 5 * DRAGS];
        let n = sys::call(PUCK, &m, &mut r);
        // A display that ended holding the watch fails it; the next call waits for the display that comes after (ferros_puck::rt `watcher`, whose rule this is): once one has answered, every failure is a display ending and is called again; never answered, a second failure in a row is no display behind the grant.
        if n == sys::ERR && (answered || !failed) {
            failed = true;
            if answered {
                let (lock, bell) = &*heard;
                lock.lock().unwrap().renewed = true;
                bell.notify_all();
            }
            continue;
        }
        failed = false;
        // No display that knows this puck: nothing will ever be shown; asking again would only spin.
        if n == sys::ERR || n < 14 || r[0] != 0 {
            println!("basecalc: the display does not answer the puck's watch");
            return;
        }
        answered = true;
        seen = u32::from_le_bytes(r[1..5].try_into().unwrap());
        let (lock, bell) = &*heard;
        let mut h = lock.lock().unwrap();
        h.count = seen;
        h.shown = r[5] != 0;
        h.d = u16::from_le_bytes([r[7], r[8]]);
        // WHY the bound: the count is the display's word and the reply holds at most `TAPS`.
        let k = (r[13] as usize).min(TAPS).min((n as usize - 14) / 4);
        for j in 0..k {
            let at = 14 + 4 * j;
            h.taps.push((i16::from_le_bytes([r[at], r[at + 1]]), i16::from_le_bytes([r[at + 2], r[at + 3]])));
        }
        // The drag points follow the taps the reply holds, only when there are any (ferros_puck::rt `watcher`).
        // WHY the bound: the count is the display's word and the reply holds at most `DRAGS`, in the `n` bytes it says it wrote.
        let dat = 14 + 4 * k;
        if n as usize > dat {
            let m = (r[dat] as usize).min(DRAGS).min((n as usize - dat - 1) / 5);
            for j in 0..m {
                let at = dat + 1 + 5 * j;
                h.drags.push((i16::from_le_bytes([r[at], r[at + 1]]), i16::from_le_bytes([r[at + 2], r[at + 3]]), r[at + 4]));
            }
        }
        bell.notify_all();
    }
}

/// Where the next square of `bytes` goes, clear of the one the display has (the two never overlap, so the display reads a whole square while the next is drawn). ferros_puck::rt's rule, the same function.
/// At the square's start when the shown one lies past that many bytes. With the shown one at the start: past it, and farther out, at twice the new square's bytes, so that the square after this one, up to twice this one's bytes, fits at the start again.
/// No place is past the square's room: there is no slot, the kernel gives what is asked while the pool has it, and its refusal is taken in `paint`.
fn next_offset(shown: Option<(u64, u64)>, bytes: u64) -> u64 {
    let Some((off, len)) = shown else { return 0 };
    if bytes <= off {
        return 0;
    }
    let after = (off + len + 63) & !63;
    if off == 0 {
        // WHY the max: `far` is the place wanted and `after` the first one clear of the shown square; the greater is clear of it too.
        return after.max((2 * bytes) & !63);
    }
    after
}

/// The largest square, of `d` a side at most, that lies in the `held` bytes clear of the shown one, and where: before the shown one or after it, whichever has the more room. None when not one pixel fits. ferros_puck::rt's `fit`.
fn fit(shown: Option<(u64, u64)>, held: u64, d: usize, size: impl Fn(usize) -> u64) -> Option<(usize, u64)> {
    let (before, after) = shown.map_or((0, 0), |(off, len)| (off, (off + len + 63) & !63));
    // WHY the test: `after` is past `held` when the shown square ends in its last 64 bytes; no room lies there then.
    let behind = if held > after { held - after } else { 0 };
    let (room, off) = if shown.is_some() && before >= behind { (before, 0) } else { (behind, after) };
    let mut less = d;
    // Ends: a side of 0 takes no bytes.
    while size(less) > room {
        less -= 1;
    }
    (less > 0).then_some((less, off))
}

pub fn main() {
    std::panic::set_hook(Box::new(|info| {
        let at = info.location().map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column())).unwrap_or_default();
        println!("basecalc: PANIC at {at}: {info}");
    }));
    println!("basecalc: basecalc {} on ferros as a puck, {} grants", env!("CARGO_PKG_VERSION"), sys::grant_count());
    let vault = open_vault();
    let calc = vault.as_deref().map(restore).unwrap_or_default();
    let mut pad = Pad::new(calc, vault.map(writer));
    // ferros's face, a small cache (the dial's words are a few sizes of a few dozen labels).
    let Some(mut glyphs) = ferros_glyphs::Glyphs::with_arena(ferros_glyphs::FONT, 1 << 18) else {
        println!("basecalc: ferros's face does not load");
        return;
    };
    let heard = Arc::new((Mutex::new(Heard::default()), Condvar::new()));
    {
        let heard = heard.clone();
        if let Err(e) = std::thread::Builder::new().name("basecalc-watch".into()).spawn(move || watcher(heard)) {
            println!("basecalc: no watch thread ({e}); nothing will be shown");
        }
    }
    let base = sys::dma(SQUARE);
    if base == sys::ERR {
        println!("basecalc: no square (a capsule without `puck`, or a kernel from before 2026-11-18)");
        return;
    }
    let mut face = Face { base, held: 0, shown: None, kept: Kept::default(), squares: Vec::new(), glyphs, owed: false };
    let mut seen = 0u32;
    // The dial's state: the inner ring's layer (Shift), the outer ring's page of digits, (whether the base follows the device's is the calculator's own, kept: `Calc::base_overridden`), the side last drawn, and a key pressed since.
    let (mut layer, mut page) = (0usize, 0usize);
    let (mut drawn_d, mut dirty, mut copied) = (0usize, true, false);
    // The key a finger is on (`Press`), from its landing to its lift.
    let mut press: Option<Press> = None;
    loop {
        let (count, on, d, taps, drags) = {
            let (lock, bell) = &*heard;
            let mut h = lock.lock().unwrap();
            while h.count == seen && h.taps.is_empty() && h.drags.is_empty() && !h.renewed && !face.owed {
                h = bell.wait(h).unwrap();
            }
            // A square drawn smaller than its circle for want of a place: drawn again at the circle's size.
            if std::mem::take(&mut face.owed) {
                dirty = true;
            }
            // A new display: the face again, at the size last heard (the hand-over waits for the display that comes; its own view follows by the watch).
            if std::mem::take(&mut h.renewed) {
                dirty = true;
            }
            (h.count, h.shown, h.d, std::mem::take(&mut h.taps), std::mem::take(&mut h.drags))
        };
        seen = count;
        // WHY the bound: the side is the display's word, and a side travels as 16 bits less one value (ferros_puck `SIDE_MOST`).
        let d = d.min(SIDE_MOST) as usize;
        if !on || d == 0 {
            continue;
        }
        // The device's base followed until overridden (the settings layer's base keys), its digits paged when it is past the ring.
        let dev = sys::device_base();
        if press.is_none() && !pad.calc.base_overridden && dev != 0 && pad.calc.state.base != dev {
            let change = pad.calc.press(Key::Base(dev));
            if change.save {
                pad.save();
            }
            page = 0;
            dirty = true;
        }
        // A finger on the dial (owner, 2026-12-15: "Ideally act at touch down but remember the previous state, we also render it but don't point the buffer to the new one until release. if drag off-cancel then we just repaint only the button"). Where it lands: the key lit, shown at once; then the key done, what was before it kept, and what it gives painted into the square not shown. Where it lifts on that key: that square shown. Off the key, or the touch taken away (a second finger): what was before is put back and the key drawn unlit.
        for (x, y, phase) in drags {
            let at = (x as f32 / 16384., y as f32 / 16384.);
            match (phase, press.take()) {
                (DRAG_DOWN, None) => {
                    let dial = Dial::new(pad.calc.state.base, layer, page);
                    let (Some(key), Some(act)) = (dial.key_at(at.0, at.1), dial.hit(at.0, at.1)) else { continue };
                    let began = std::time::Instant::now();
                    if let Some(s) = face.paint(d, &pad.calc, &dial, layer, copied, Some(key)) {
                        face.show(s);
                    }
                    let lit = began.elapsed().as_micros();
                    let before = (pad.calc.clone(), layer, page, copied);
                    let save = act_on(act, &mut pad.calc, &mut layer, &mut page, &mut copied, dev, &dial);
                    let staged = face.paint(d, &pad.calc, &Dial::new(pad.calc.state.base, layer, page), layer, copied, None);
                    println!("basecalc: press at Q14 {x},{y}: {act:?}; lit in {lit} us, what it gives painted in {} us more", began.elapsed().as_micros() - lit);
                    (drawn_d, dirty) = (d, false);
                    press = Some(Press { key, before, save, staged });
                }
                (DRAG_MOVE | DRAG_UP, Some(p)) => {
                    // The key is the one under the finger on the dial as it stood at the landing.
                    let on = Dial::new(p.before.0.state.base, p.before.1, p.before.2).key_at(at.0, at.1) == Some(p.key);
                    if on && phase == DRAG_MOVE {
                        press = Some(p);
                    } else if on {
                        // Lifted on its key: the square painted at the landing, if it is still the one to show (the circle's size has not changed since).
                        match p.staged.filter(|s| s.d == d && drawn_d == d) {
                            Some(s) => face.show(s),
                            None => dirty = true,
                        }
                        if p.save {
                            pad.save();
                        }
                    } else {
                        (pad.calc, layer, page, copied) = p.before;
                        dirty = true;
                    }
                }
                // The touch taken away, or a phase from a later display: what was before.
                (_, Some(p)) => {
                    (pad.calc, layer, page, copied) = p.before;
                    dirty = true;
                }
                // A move or a lift of a touch that is on no key (it landed off the dial, or left its key already).
                (_, None) => {}
            }
        }
        // Each tap on the dial as it was last drawn (a display or a deck from before presses, which says a touch at its lift): its point in the face's frame (Q14 of the radius from the centre, the dial upright in it), the key whose cell holds it.
        let tapped = !taps.is_empty();
        for (tx, ty) in taps {
            let dial = Dial::new(pad.calc.state.base, layer, page);
            let Some(act) = dial.hit(tx as f32 / 16384., ty as f32 / 16384.) else { continue };
            println!("basecalc: tap at Q14 {tx},{ty}: {act:?}");
            if act_on(act, &mut pad.calc, &mut layer, &mut page, &mut copied, dev, &dial) {
                pad.save();
            }
            dirty = true;
        }
        // Drawn again only for a new size or a key pressed: a turn alone is the display's to show (the square is upright and it turns it with the circle).
        if !dirty && face.shown.is_some() && drawn_d == d {
            continue;
        }
        dirty = false;
        drawn_d = d;
        // A size that changed under a finger: the square painted at the landing is no longer the one to show (`Press`), and the dial is drawn as it will be, its key lit still.
        if let Some(p) = press.as_mut() {
            p.staged = None;
        }
        let began = std::time::Instant::now();
        let Some(s) = face.paint(d, &pad.calc, &Dial::new(pad.calc.state.base, layer, page), layer, copied, press.as_ref().map(|p| p.key)) else { continue };
        // What a key press costs to draw, said at a person's rate only (a tap), never per frame of a resize.
        if tapped {
            println!("basecalc: the dial drawn at {} pixels in {} us", s.d, began.elapsed().as_micros());
        }
        face.show(s);
    }
}

/// A key under a finger: which (dial.rs `Dial::key_at`), the calculator and the dial's state as they were before it (the layer, the page, "copied"), whether the vault is owed a save when it lifts there, and the square that holds what the key gives, painted and not shown; None when no square had room or the size has changed since.
struct Press {
    key: usize,
    before: (basecalc_kist::calc::Calc, usize, usize, bool),
    save: bool,
    staged: Option<Staged>,
}

/// A square painted and not yet handed to the display: where in the slot, its bytes, its side.
#[derive(Clone, Copy)]
struct Staged {
    off: u64,
    bytes: u64,
    d: usize,
}

/// What a key does to the calculator and to the dial's state. Whether the vault is owed a save.
fn act_on(act: Act, pad: &mut basecalc_kist::calc::Calc, layer: &mut usize, page: &mut usize, copied: &mut bool, dev: u8, dial: &Dial) -> bool {
    let base = pad.state.base;
    let key = match act {
        Act::Calc(k) => Some(k),
        // The readout: its value copied (the clipboard is only partly built: said for now).
        Act::Copy => {
            *copied = true;
            println!("basecalc: copied {}", value_text(&pad.shown));
            None
        }
        Act::Shift => {
            *layer = (*layer + 1) % dial.layers;
            None
        }
        Act::BaseNext => {
            pad.base_overridden = true;
            let next = QUICK.iter().copied().find(|&b| b > base).unwrap_or(QUICK[0]);
            *page = 0;
            Some(Key::Base(next))
        }
        Act::BaseDevice => {
            pad.base_overridden = false;
            *page = 0;
            (dev != 0).then_some(Key::Base(dev))
        }
        Act::DigitPage => {
            let per = dial.n - 1;
            *page = (*page + 1) % (base as usize).div_ceil(per);
            None
        }
        Act::None => None,
    };
    let Some(k) = key else { return false };
    *copied = false;
    // A key pressed: the first page again (owner, 2026-12-15: "when a button is pressed it goes back to zero/zil"). The keys a person presses several times running stay on their page: the digits shown, fewer or more, and the next base.
    if !matches!(k, Key::Fewer | Key::More) && act != Act::BaseNext {
        *layer = 0;
    }
    pad.press(k).save
}

/// The puck's slot and what is drawn in it: its address, the bytes it holds, the square the display reads, what the last paint left for the next (dial.rs `Kept`), what each of the slot's squares holds by its offset (`Drawn`: two at most, the one the display reads and the one drawn next; forgotten whenever the slot is resized, since frames given back hold nothing when they return), ferros's face, and whether the last square was drawn smaller than its circle for want of a place (`next_offset`).
struct Face {
    base: u64,
    held: u64,
    shown: Option<(u64, u64)>,
    kept: Kept,
    squares: Vec<(u64, Drawn)>,
    glyphs: ferros_glyphs::Glyphs,
    owed: bool,
}

impl Face {
    /// The dial painted into the square clear of the one the display reads, at `d` pixels (or the largest that has a place), `pressed` lit. Not shown: `show` hands it over. None when the slot has no room.
    fn paint(&mut self, d: usize, calc: &basecalc_kist::calc::Calc, dial: &Dial, layer: usize, copied: bool, pressed: Option<usize>) -> Option<Staged> {
        // The square's rows a multiple of 8 pixels apart in the slot (ferros_puck `row`, `call::SHOW`: the GPU's sampler reads the square where it lies, and its rows must be a multiple of 64 bytes).
        let size = |d: usize| (((d + 7) & !7) * d * 8) as u64;
        let (mut d, mut off) = (d, next_offset(self.shown, size(d)));
        if off + size(d) > self.held {
            // The room asked of the kernel, which gives it while the pool has it. Refused: straight after the shown square, which asks less; refused again: the largest square that fits what is held, which the display shows at the circle's size until the next view asks again.
            let after = self.shown.map_or(0, |(o, len)| (o + len + 63) & !63);
            let want = size(d);
            let got = sys::square_size(SQUARE, off + want).map(|n| (n, off)).or_else(|| (after < off).then(|| sys::square_size(SQUARE, after + want)).flatten().map(|n| (n, after)));
            match got {
                Some((n, at)) => {
                    // The squares painted before are where they were (a move keeps the bytes), but the base is the kernel's answer after the resize.
                    (self.held, off) = (n, at);
                    self.base = sys::dma(SQUARE);
                    self.squares.clear();
                }
                None => match fit(self.shown, self.held, d, size) {
                    Some((less, at)) => {
                        println!("basecalc: no room for a {d} pixel square: drawn at {less}");
                        (d, off) = (less, at);
                        // Not owed again: the pool's refusal stands until something gives memory back, and asking at once would ask without end; the next view asks.
                        self.owed = false;
                    }
                    None => {
                        println!("basecalc: no room for a {d} pixel square");
                        // Nothing was drawn, so nothing is owed: the next view asks again.
                        self.owed = false;
                        return None;
                    }
                },
            }
        }
        let row = (d + 7) & !7;
        let bytes = size(d);
        // SAFETY: [base + off, base + off + bytes) lies inside the frames this puck's slot holds (`held`, the kernel's answer), which nothing else writes; the display reads only the square it was last handed, which `next_offset` keeps clear of.
        let px = unsafe { std::slice::from_raw_parts_mut((self.base + off) as *mut u64, row * d) };
        // The expression and the value with their digits in ferros's glyphs (digit runs only: a function's name keeps its letters), each unit's label in the face's characters.
        let radix = calc.state.base;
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
        let screen = Screen { expr: &expr, value: &value, error, dim, base: radix, radians: calc.state.radians, following: !calc.base_overridden, copied };
        // Into the square as the last paint there left it: only what changed since is drawn (dial.rs `paint`). Its rows lie `row` apart in the slot as they are painted (ferros_puck `row`), the pixels past `d` in a row nothing.
        let mut at = self.squares.iter().position(|s| s.0 == off).map(|i| self.squares.swap_remove(i).1);
        paint(px, d, row, dial, layer, &screen, &mut self.glyphs, &mut self.kept, pressed, &mut at);
        // WHY two: the display reads one square and the next is drawn in another; a third offset is a size that changed, whose squares are drawn whole.
        if self.squares.len() >= 2 {
            self.squares.remove(0);
        }
        self.squares.extend(at.map(|a| (off, a)));
        Some(Staged { off, bytes, d })
    }

    /// A painted square handed to the display, upright (the display turns it with the circle, and the touches come back in the same frame).
    fn show(&mut self, s: Staged) {
        let mut m = [0u8; 11];
        m[0] = SHOW;
        m[1..5].copy_from_slice(&(s.off as u32).to_le_bytes());
        m[5..7].copy_from_slice(&(s.d as u16).to_le_bytes());
        m[7..9].copy_from_slice(&(1i16 << 14).to_le_bytes());
        let mut r = [0u8; 1];
        let n = sys::call(PUCK, &m, &mut r);
        if n != sys::ERR && n > 0 && r[0] == OK {
            self.shown = Some((s.off, s.bytes));
            // The slot back down once the display holds a square at its start and the slot is more than four times what two of this size need.
            if s.off == 0 && self.held > 8 * s.bytes {
                if let Some(n) = sys::square_size(SQUARE, 2 * s.bytes) {
                    self.held = n;
                    self.base = sys::dma(SQUARE);
                    self.squares.retain(|q| q.0 == s.off);
                }
            }
        }
    }
}

/// A value's spans as the readout shows them: the digits (integer, fraction and exponent runs) in ferros's glyphs, the rest as written.
fn value_of(spans: &[Span], base: u8) -> String {
    let mut s = String::new();
    for p in spans {
        match p.role {
            Role::LoneInteger | Role::LoneFraction | Role::RealInteger | Role::RealFraction | Role::ImaginaryInteger | Role::ImaginaryFraction => s.push_str(&digits(&p.text, base)),
            // The only minus signs the engine writes: a value's own and its exponent's.
            Role::Exponent => s.push_str(&negative(&digits(&p.text, base), base)),
            Role::Sign => s.push_str(&negative(&p.text, base)),
            // A result that is no number: Spirix's own marks, with the dial's signs in base twelve.
            Role::State => s.push_str(&state(&p.text, base)),
            _ => s.push_str(&p.text),
        }
    }
    s.trim_start().to_string()
}

/// The value as text to copy (basecalc's own digits: what a paste is typed as), or nothing.
fn value_text(shown: &Shown) -> String {
    match shown {
        Shown::Value(s) | Shown::Preview(s) => basecalc::spans_text(s).trim_start().to_string(),
        _ => String::new(),
    }
}
