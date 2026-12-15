//! basecalc as a puck (docs/PUCKS.md; owner, 2026-11-18: "basecalc calculator! Well, a nice GUI puck version anyway"): the pad (window.rs's `Pad`: the same keys, layout, display and vault) drawn into the puck's square at the size its circle has on the deck, upright (the display turns it with the circle), and every key pressed by a tap that passes thru to it from the deck (owner: "a simple tap passes thru so we can make our dozenal calculator work too"; one finger dragging moves the circle, two size and turn it, both the deck's).
//! Built with `--features puck` (tools/basecalc-kist.sh), its capsule declaring `puck`: its square is in its surface's slot (3), its link to the display the first asked slot (7).

use crate::sys;
use crate::dial::{digits, label_in, negative, paint, Act, Dial, Drawn, Kept, Screen, QUICK};
use crate::window::{open_vault, restore, writer, Pad};
use basecalc::{Role, Span};
use basecalc_kist::calc::Shown;
use basecalc_kist::keys::{self, Key};
use std::sync::{Arc, Condvar, Mutex};

/// The square's slot (its surface's) and the `puck` endpoint (the first asked want).
const SQUARE: u64 = 3;
const PUCK: u64 = 7;
/// The calls (ferros_puck `call`).
const WATCH: u8 = 1;
const SHOW: u8 = 3;
const OK: u8 = 0;
const TAPS: usize = 1 << 3;
/// The most drag points a WATCH answer carries, and the phase of a finger lifting (ferros_puck `call::DRAGS`, `DRAG_UP`; the others are where it landed and where it is now).
const DRAGS: usize = 1 << 3;
const DRAG_UP: u8 = 2;
/// The most pixels a side of a square has (ferros_puck `SIDE_MAX`).
const SIDE_MAX: u16 = (1 << 11) - 1;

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

/// The bytes a puck's slot holds past its porch (ferros_sys `PUCK_BYTES`, 64 MiB, less the 64-byte porch).
const ROOM: u64 = (64 << 20) - 64;

/// Where the next square of `bytes` goes, clear of the one the display has (the two never overlap, so the display reads a whole square while the next is drawn); None when neither side of that one has the room. ferros_puck::rt's rule, the same function.
/// At the slot's start when the shown one lies past that many bytes. With the shown one at the start: past it, and farther out when the slot has the room, as far as twice the new square's bytes, so that the square after this one, up to twice this one's bytes, fits at the start again. Until 2026-12-15 it went straight after the shown one, and a circle pinched larger step by step needed a third place past both (the Pro: basecalc asked for 78 MB at 2014 pixels, 31 times, and showed no square at those sizes).
/// WHY the two limits: `far` is a place, the lesser of the headroom wanted and the last place the square still ends inside the slot; the greater of it and `after` keeps the square clear of the shown one. PROOF it fits: a square is at most half the slot (`SIDE_MAX`), so `after` + bytes and `far` + bytes are each at most the slot.
fn next_offset(shown: Option<(u64, u64)>, bytes: u64) -> Option<u64> {
    let Some((off, len)) = shown else { return Some(0) };
    if bytes <= off {
        return Some(0);
    }
    let after = (off + len + 63) & !63;
    if off == 0 {
        let far = (2 * bytes).min(ROOM - bytes) & !63;
        return Some(after.max(far));
    }
    // The shown one is not at the start and the new one is larger than what lies before it: past the shown one, if the slot reaches (WHY: the slot's addresses end there, and a square past them is refused by the kernel).
    (after + bytes <= ROOM).then_some(after)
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
    let (mut held, mut shown): (u64, Option<(u64, u64)>) = (0, None);
    let mut seen = 0u32;
    // The dial's state: the inner ring's layer (Shift), the outer ring's page of digits, (whether the base follows the device's is the calculator's own, kept: `Calc::base_overridden`), the side last drawn, and a key pressed since.
    let (mut layer, mut page) = (0usize, 0usize);
    let (mut drawn_d, mut dirty, mut copied) = (0usize, true, false);
    // What the last paint left for the next (the dial's outline, the keys as drawn), and the key a finger is on, drawn lit (owner, 2026-12-15: "keys should brighten upon press").
    let mut kept = Kept::default();
    let mut pressed: Option<usize> = None;
    // The last square was drawn smaller than its circle for want of a place in the slot (`next_offset`).
    let mut owed = false;
    // What each of the slot's squares holds from the last paint into it, by its offset (`Drawn`): two at most, the one the display reads and the one drawn next. Forgotten whenever the slot is resized (frames given back hold nothing when they return).
    let mut squares: Vec<(u64, Drawn)> = Vec::new();
    loop {
        let (count, on, d, taps, drags) = {
            let (lock, bell) = &*heard;
            let mut h = lock.lock().unwrap();
            while h.count == seen && h.taps.is_empty() && h.drags.is_empty() && !h.renewed && !owed {
                h = bell.wait(h).unwrap();
            }
            // A square drawn smaller than its circle for want of a place: drawn again at the circle's size.
            if std::mem::take(&mut owed) {
                dirty = true;
            }
            // A new display: the face again, at the size last heard (the hand-over waits for the display that comes; its own view follows by the watch).
            if std::mem::take(&mut h.renewed) {
                dirty = true;
            }
            (h.count, h.shown, h.d, std::mem::take(&mut h.taps), std::mem::take(&mut h.drags))
        };
        seen = count;
        // WHY the bound: the side is the display's word; past `SIDE_MAX` two squares would not fit the slot.
        let d = d.min(SIDE_MAX) as usize;
        if !on || d == 0 {
            continue;
        }
        // The device's base followed until overridden (the settings layer's base keys), its digits paged when it is past the ring.
        let dev = sys::device_base();
        if !pad.calc.base_overridden && dev != 0 && pad.calc.state.base != dev {
            let change = pad.calc.press(Key::Base(dev));
            if change.save {
                pad.save();
            }
            page = 0;
            dirty = true;
        }
        // Each tap on the dial as it was last drawn: its point in the face's frame (Q14 of the radius from the centre, the dial upright in it), the key whose cell holds it.
        let mut dial = Dial::new(pad.calc.state.base, layer, page);
        // A finger on the dial: the key under it is lit from where it lands, as it moves, until it lifts.
        for (x, y, phase) in drags {
            let on = if phase == DRAG_UP { None } else { dial.key_at(x as f32 / 16384., y as f32 / 16384.) };
            dirty |= on != pressed;
            pressed = on;
        }
        let tapped = !taps.is_empty();
        for (tx, ty) in taps {
            let Some(act) = dial.hit(tx as f32 / 16384., ty as f32 / 16384.) else { continue };
            println!("basecalc: tap at Q14 {tx},{ty}: {act:?}");
            let base = pad.calc.state.base;
            let key = match act {
                Act::Calc(k) => Some(k),
                // The readout: its value copied (the clipboard is only partly built: said for now).
                Act::Copy => {
                    copied = true;
                    println!("basecalc: copied {}", value_text(&pad.calc.shown));
                    None
                }
                Act::Shift => {
                    layer = (layer + 1) % dial.layers;
                    None
                }
                Act::BaseNext => {
                    pad.calc.base_overridden = true;
                    let next = QUICK.iter().copied().find(|&b| b > base).unwrap_or(QUICK[0]);
                    page = 0;
                    Some(Key::Base(next))
                }
                Act::BaseDevice => {
                    pad.calc.base_overridden = false;
                    page = 0;
                    (dev != 0).then_some(Key::Base(dev))
                }
                Act::DigitPage => {
                    let per = dial.n - 1;
                    page = (page + 1) % (base as usize).div_ceil(per);
                    None
                }
                Act::None => None,
            };
            if let Some(k) = key {
                copied = false;
                // A key pressed: the first page again (owner, 2026-12-15: "when a button is pressed it goes back to zero/zil"). The keys a person presses several times running stay on their page: the digits shown, fewer or more, and the next base.
                if !matches!(k, Key::Fewer | Key::More) && act != Act::BaseNext {
                    layer = 0;
                }
                let change = pad.calc.press(k);
                if change.save {
                    pad.save();
                }
            }
            dirty = true;
            dial = Dial::new(pad.calc.state.base, layer, page);
        }
        // Drawn again only for a new size or a key pressed: a turn alone is the display's to show (the square is upright and it turns it with the circle).
        if !dirty && shown.is_some() && drawn_d == d {
            continue;
        }
        dirty = false;
        drawn_d = d;
        // The square's rows a multiple of 8 pixels apart in the slot (ferros_puck `row`, `call::SHOW`: the GPU's sampler reads the square where it lies, and its rows must be a multiple of 64 bytes).
        let size = |d: usize| (((d + 7) & !7) * d * 8) as u64;
        // No place for a square this size (the circle more than doubled its pixels in one step while large, the shown square not at the slot's start): the largest that fits before the shown one now, which the display shows at the circle's size, and the square at the circle's own size straight after it (`owed`), when the shown one is at the start and the place past it is free.
        let (d, off) = match next_offset(shown, size(d)) {
            Some(off) => (d, off),
            None => {
                let before = shown.map_or(0, |s| s.0);
                let mut less = d;
                // Ends above 0: `before` is past 0 here and a multiple of 64 (`next_offset`), and a square of one pixel is 64 bytes.
                while size(less) > before {
                    less -= 1;
                }
                owed = true;
                (less, 0)
            }
        };
        let row = (d + 7) & !7;
        let bytes = size(d);
        if off + bytes > held {
            squares.clear();
            match sys::puck_size(SQUARE, off + bytes) {
                Some(n) => held = n,
                None => {
                    println!("basecalc: no room for a {d} pixel square");
                    // Nothing was drawn, so nothing is owed: the next view asks again.
                    owed = false;
                    continue;
                }
            }
        }
        // SAFETY: [base + off, base + off + bytes) lies inside the frames this puck's slot holds (`held`, the kernel's answer), which nothing else writes; the display reads only the square it was last handed, which `next_offset` keeps clear of.
        let px = unsafe { std::slice::from_raw_parts_mut((base + off) as *mut u64, row * d) };
        let calc = &pad.calc;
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
        let began = std::time::Instant::now();
        // Into the square as the last paint there left it: only what changed since is drawn (dial.rs `paint`). Its rows lie `row` apart in the slot as they are painted (ferros_puck `row`), the pixels past `d` in a row nothing.
        let mut at = squares.iter().position(|s| s.0 == off).map(|i| squares.swap_remove(i).1);
        paint(px, d, row, &dial, layer, &screen, &mut glyphs, &mut kept, pressed, &mut at);
        // WHY two: the display reads one square and the next is drawn in another; a third offset is a size that changed, whose squares are drawn whole.
        if squares.len() >= 2 {
            squares.remove(0);
        }
        squares.extend(at.map(|a| (off, a)));
        // What a key press costs to draw, said at a person's rate only (a tap), never per frame of a resize.
        if tapped {
            println!("basecalc: the dial drawn at {d} pixels in {} us", began.elapsed().as_micros());
        }
        // Upright: the display turns it with the circle, and the taps come back in the same frame.
        let mut m = [0u8; 11];
        m[0] = SHOW;
        m[1..5].copy_from_slice(&(off as u32).to_le_bytes());
        m[5..7].copy_from_slice(&(d as u16).to_le_bytes());
        m[7..9].copy_from_slice(&(1i16 << 14).to_le_bytes());
        let mut r = [0u8; 1];
        let n = sys::call(PUCK, &m, &mut r);
        if n != sys::ERR && n > 0 && r[0] == OK {
            shown = Some((off, bytes));
            // The slot back down once the display holds a square at its start and the slot is more than four times what two of this size need.
            if off == 0 && held > 8 * bytes {
                if let Some(n) = sys::puck_size(SQUARE, 2 * bytes) {
                    held = n;
                    squares.retain(|s| s.0 == off);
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
