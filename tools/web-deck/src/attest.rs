//! The attest screen on the demo's glass: the mark, the screen's words, the handle as it is typed, the attest button and the honeycomb keyboard.
//!
//! - **What is the device's**: the mark (tapuwae's `render_fresh`, the Mandelbrot set with the attest ball in every component, following the handle; `render_button_pack16` on a bound device), the keyboard (crates/honeycomb: its keys, its hit test, its taps), the words (ferros_lang), the typeface (ferros_glyphs), and the handle's identity seed (ahau_core::identity_seed).
//! - **What is this file's**: the screen itself. On the device it is payloads/ahau, a process's main loop over the display server's calls, its threads and the GPU service; here the same layout (each place below names ahau's function for it) drawn whole into one surface at every change.
//! - **What is left out**: the fleet and the identity service. A handle typed here is looked up nowhere and minted nowhere: it is taken as it stands (owner, 2026-12-16: "let them type in whatever they want, no network checks"). The network page, the join, the approvals and the update's screen have nothing to do here.
//! - **The mark's second pass**: the device clears the mark up with 4 x 4 samples a moment after each keystroke, on a thread of its own. `Mark::fine` is that pass; the page runs it where it does not hold the keys (web.rs).
//!
//! The pixels: the shapes go into `surf` as working pixels, as ahau draws its surface; the words go into `text` as G2t16, in front, as the display lays a window's text; `out` is the two composed, text first and the surface under it (pixel.rs), which the GPU takes as the ground under everything.

use crate::pixel::Codes;
use ferros_glyphs::Glyphs;
use ferros_lang::{Lang, Msg};
use ferros_puck::square::{cover, under};
use honeycomb::{Event, Key, Keyboard};
use tapuwae::FreshCell;

/// The most characters a handle holds (ahau's MAX_CHARS).
const MAX_CHARS: usize = 64;
/// Text at full white, and the status line's quieter grey (ahau's TEXT and QUIET), working values.
const TEXT: u16 = 16384;
const QUIET: u16 = 7000;
/// The attest button's grey at rest and under a finger (ahau's `button`).
const PILL: u64 = 2600;
const PRESSED: u64 = 1 << 13;

/// The screen's words, in English: the page does not ask the browser its reader's language yet.
fn t(m: Msg) -> &'static str {
    ferros_lang::text(Lang::En, m)
}

/// A grey working pixel (ahau's `grey`).
fn grey(v: u64) -> u64 {
    v | v << 16 | v << 32
}

/// The mark's own pixels (`pack16`: light over black, coverage in the top 16 bits), a square `side` across, and what tapuwae keeps between passes.
pub struct Mark {
    r: usize,
    side: usize,
    buf: Vec<u64>,
    /// tapuwae::render_fresh's mask of the pixels inside a component, and its two maps of where their samples fall in the set.
    inside: Vec<u64>,
    coarse: Vec<FreshCell>,
    fine: Vec<FreshCell>,
    /// The outline is drawn: a new handle redraws the components alone.
    whole: bool,
}

impl Mark {
    /// A mark of radius `r` pixels, nothing drawn: ahau's FRESH, FRESH_MASK, FRESH_COARSE and FRESH_MAP, sized by the mark where the device's are sized for its panel.
    pub fn new(r: usize) -> Mark {
        let side = 2 * r + 4;
        Mark { r, side, buf: vec![0; side * side], inside: vec![0; (side * side).div_ceil(64)], coarse: vec![[0; 4]; side * side], fine: vec![[0; 4]; side * side << 2], whole: false }
    }

    /// The quick pass for `handle`, one sample a pixel (ahau's `render_fresh_mark` with `fine` false): the whole mark the first time, the components alone after; on a bound device the attest button's quick pass.
    pub fn quick(&mut self, salt: &[u8; 32], handle: &str, bound: bool) {
        self.pass(salt, handle, bound, false);
    }

    /// The pass that clears it up, 4 x 4 samples a pixel (the same with `fine` true).
    pub fn fine(&mut self, salt: &[u8; 32], handle: &str, bound: bool) {
        self.pass(salt, handle, bound, true);
    }

    fn pass(&mut self, salt: &[u8; 32], handle: &str, bound: bool, fine: bool) {
        let (side, mid) = (self.side, self.side as f32 * 0.5);
        if bound {
            let p = tapuwae::Params::new_placed(salt, handle, true);
            tapuwae::render_button_pack16(&mut self.buf, side, mid, mid, self.r as f32, &p, &tapuwae::Look::attest(), if fine { 4 } else { 1 }, (0, 1), &|| false);
        } else {
            let full = !self.whole;
            tapuwae::render_fresh(&mut self.buf, side, mid, mid, self.r as f32, salt, handle, &tapuwae::Look::fresh(), 4, &mut self.inside, &mut self.coarse, &mut self.fine, full, fine, &|| false);
            self.whole = true;
        }
    }

    pub fn radius(&self) -> usize {
        self.r
    }

    /// The mark's pixels, for a pass drawn elsewhere to be taken in (web.rs: the fine pass's result).
    pub fn pixels(&self) -> &[u64] {
        &self.buf
    }

    /// A pass drawn elsewhere, taken as this mark's pixels. A buffer of another size is another mark's (the canvas changed meanwhile) and is left.
    pub fn take(&mut self, px: &[u64]) -> bool {
        if px.len() != self.buf.len() {
            return false;
        }
        self.buf.copy_from_slice(px);
        true
    }
}

/// What a touch or a key did.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Did {
    Nothing,
    /// The screen changed and is drawn again.
    Drew,
    /// The handle was presented: its identity seed (ahau_core::identity_seed). Whether a bound device takes it is the vault's to say (keep.rs), and `Attest::deny` is told when it does not.
    Attested([u8; 32]),
}

/// What a finger is down on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Held {
    Key(Key),
    Button,
}

pub struct Attest {
    w: usize,
    h: usize,
    kb: Keyboard,
    handle: String,
    /// The key the mark and the keys' rainbow are drawn from: on the device a key its ira derives for the attest mark; here the demo's own (web.rs).
    salt: [u8; 32],
    /// The device is bound to an identity (ahau's `bound`): the mark is the attest button and the words say so.
    bound: bool,
    /// The last handle presented was denied: the status line says so until the handle changes.
    denied: bool,
    held: Option<Held>,
    pub mark: Mark,
    surf: Vec<u64>,
    text: Vec<u64>,
    /// The screen composed, G2t16, `w` x `h`: the GPU's ground.
    pub out: Vec<u64>,
}

impl Attest {
    pub fn new(w: usize, h: usize, salt: [u8; 32]) -> Attest {
        let mut a = Attest { w, h, kb: Self::keyboard(w, h), handle: String::new(), salt, bound: false, denied: false, held: None, mark: Mark::new(w / 3), surf: vec![0; w * h], text: vec![0; w * h], out: vec![0; w * h] };
        a.retint();
        a.mark.quick(&a.salt, "", false);
        a
    }

    /// The canvas is now `w` x `h`: every place again from the new size, the handle kept.
    pub fn resize(&mut self, w: usize, h: usize) {
        (self.w, self.h) = (w, h);
        let (shift, alt, page) = (self.kb.shift, self.kb.alt, self.kb.page);
        self.kb = Self::keyboard(w, h);
        (self.kb.shift, self.kb.alt, self.kb.page) = (shift, alt, page);
        self.retint();
        self.mark = Mark::new(w / 3);
        self.mark.quick(&self.salt, &self.handle, self.bound);
        self.surf = vec![0; w * h];
        self.text = vec![0; w * h];
        self.out = vec![0; w * h];
        self.held = None;
    }

    /// The device is bound: the mark becomes the attest button and the words say the device is bound.
    pub fn bind(&mut self) {
        self.bound = true;
        self.mark = Mark::new(self.w / 3);
        self.mark.quick(&self.salt, &self.handle, true);
    }

    pub fn salt(&self) -> &[u8; 32] {
        &self.salt
    }

    pub fn handle(&self) -> &str {
        &self.handle
    }

    pub fn is_bound(&self) -> bool {
        self.bound
    }

    /// The handle last presented does not unlock this device: the status line says so until the handle changes.
    pub fn deny(&mut self) {
        self.denied = true;
    }

    /// The keyboard in the circle an app lives in (ferros_sys::active_circle: tangent to the camera cutout's bottom and the screen's), its bar's words the attest screen's (ahau's start: the left key clears).
    /// The cutout's bottom is husky's 118.25 px of 1344 (ahau's `mark_at`), as a share of this canvas's width.
    fn keyboard(w: usize, h: usize) -> Keyboard {
        let c = w as f32 * (473. / 5376.);
        let r = (h as f32 - c) * 0.5;
        let mut kb = Keyboard::new(w, (w as f32 * 0.5, c + r, r));
        kb.left = t(Msg::KeyClear);
        kb.bar = [t(Msg::KeyClear), t(Msg::KeyShift), honeycomb::BAR_KEYS[honeycomb::B_ALT], t(Msg::KeySpace), t(Msg::KeyDel), t(Msg::KeyEnter)];
        kb
    }

    /// The keys' rainbow for the handle as it stands (ahau's `tint_for`, the same arithmetic): the slots shuffled by a keyed hash of the handle, each key a hue of a smooth rainbow in linear VSF RGB, a quarter of the way from grey at the hue's own photopic share.
    fn retint(&mut self) {
        let mut deal = [0u8; 64];
        blake3::Hasher::new_keyed(&self.salt).update(b"attest keys").update(self.handle.as_bytes()).finalize_xof().fill(&mut deal);
        let hexes = self.kb.hexes();
        let n = hexes + honeycomb::BAR_KEYS.len();
        let mut order = [0u8; 64];
        for (i, o) in order[..n].iter_mut().enumerate() {
            *o = i as u8;
        }
        for i in (1..n).rev() {
            order.swap(i, deal[i] as usize % (i + 1));
        }
        let turn = deal[0] as f32 * (1. / (1 << 8) as f32);
        let quarter = 1. / (1 << 2) as f32;
        let mut tint = [[1u16 << 14; 3]; 64];
        for k in 0..n {
            let hue = (order[k] as f32 + turn) / n as f32;
            let lin = [0, 1, 2].map(|c| {
                let v = 0.5 + 0.5 * libm::cosf(core::f32::consts::TAU * (hue - c as f32 / 3.));
                v * v
            });
            let luma = vsf::colour::convert::vsf_rgb_to_photopic_f32(lin[0], lin[1], lin[2]);
            let slot = if k < hexes { k } else { 48 + k - hexes };
            tint[slot] = lin.map(|l| (libm::sqrtf(1. - quarter + quarter * l / luma) * (1u32 << 14) as f32) as u16);
        }
        self.kb.tint = Some(tint);
    }

    /// The mark's centre and radius (ahau's `mark_at`): two thirds of the width across, its top a sixty-fourth of the width under the cutout.
    fn mark_at(&self) -> (usize, usize, usize) {
        let r = self.w / 3;
        (self.w / 2, self.w * 473 / 5376 + self.w / 64 + r, r)
    }

    /// The status line's first baseline and size (ahau's `status_at`).
    fn status_at(&self) -> (usize, usize) {
        let (_, cy, r) = self.mark_at();
        (cy + r + self.w / 16, self.w / 34)
    }

    /// The button row's top (ahau's `button_top`), and the button's rectangle (`button_at`).
    fn button_top(&self) -> usize {
        self.kb.top - self.w * 3 / 20 - self.w / 10
    }

    fn button_at(&self) -> (usize, usize, usize, usize) {
        let (y0, half) = (self.button_top(), self.w * 3 / 16);
        (self.w / 2 - half, y0, self.w / 2 + half, y0 + self.w / 10)
    }

    /// The entry's baseline and size (ahau's `entry_at`).
    fn entry_at(&self) -> (usize, usize) {
        let px = self.w / 16;
        (self.button_top() - px, px)
    }

    /// The handle changed: the keys' colours and the mark's quick pass follow it, as ahau's do at every stroke.
    fn changed(&mut self) {
        self.denied = false;
        self.retint();
        self.mark.quick(&self.salt, &self.handle, self.bound);
    }

    /// A character typed, on the glass's keyboard or the reader's own: taken when the honeycomb keyboard has it (so every handle typed here can be typed on a device) and the handle has room.
    pub fn typed(&mut self, c: char) -> Did {
        if self.handle.chars().count() >= MAX_CHARS || !honeycomb::typeable().any(|k| k == c) {
            return Did::Nothing;
        }
        self.handle.push(c);
        self.changed();
        Did::Drew
    }

    /// The character before the caret deleted.
    pub fn back(&mut self) -> Did {
        if self.handle.pop().is_none() {
            return Did::Nothing;
        }
        self.changed();
        Did::Drew
    }

    /// The handle cleared (the bar's left key).
    pub fn clear(&mut self) -> Did {
        if self.handle.is_empty() {
            return Did::Nothing;
        }
        self.handle.clear();
        self.changed();
        Did::Drew
    }

    /// The handle presented: its identity seed. Nothing typed presents nothing.
    pub fn attest(&mut self) -> Did {
        if self.handle.is_empty() {
            return Did::Nothing;
        }
        // Every character came thru `typed`, so the keyboard has it and the encoding does too.
        let seed = ahau_core::identity_seed(&self.handle).expect("a handle typed on the honeycomb keyboard encodes");
        Did::Attested(seed)
    }

    /// A finger down at (x, y): the key or the button under it lights.
    pub fn press(&mut self, x: i64, y: i64) -> Did {
        let (x0, y0, x1, y1) = self.button_at();
        self.held = if (x0 as i64..x1 as i64).contains(&x) && (y0 as i64..y1 as i64).contains(&y) {
            Some(Held::Button)
        } else {
            match self.kb.hit(x, y) {
                Key::None => None,
                k => Some(Held::Key(k)),
            }
        };
        if self.held.is_some() { Did::Drew } else { Did::Nothing }
    }

    /// The finger lifted at (x, y): a tap when it is still on what it came down on.
    pub fn release(&mut self, x: i64, y: i64) -> Did {
        let Some(held) = self.held.take() else {
            return Did::Nothing;
        };
        match held {
            Held::Button => {
                let (x0, y0, x1, y1) = self.button_at();
                if (x0 as i64..x1 as i64).contains(&x) && (y0 as i64..y1 as i64).contains(&y) {
                    match self.attest() {
                        Did::Nothing => Did::Drew,
                        d => d,
                    }
                } else {
                    Did::Drew
                }
            }
            Held::Key(k) if self.kb.hit(x, y) == k => {
                let did = match self.kb.tap(k) {
                    Some(Event::Char(c)) => self.typed(c),
                    Some(Event::Back) => self.back(),
                    Some(Event::Leave) => self.clear(),
                    Some(Event::Enter) => self.attest(),
                    Some(Event::Redraw) | None => Did::Drew,
                };
                // The key's light goes out whatever its tap did.
                if did == Did::Nothing { Did::Drew } else { did }
            }
            Held::Key(_) => Did::Drew,
        }
    }

    /// The touch was taken away: nothing tapped.
    pub fn cancel(&mut self) -> Did {
        if self.held.take().is_some() { Did::Drew } else { Did::Nothing }
    }

    /// Words into the text layer, their left end at `x` on `baseline`, in the grey `value`; each pixel's coverage by `fade(column)` (a field, 65535 whole).
    fn words(text: &mut [u64], w: usize, h: usize, glyphs: &mut Glyphs, codes: &Codes, x: f32, baseline: f32, px: f32, value: u16, s: &str, fade: impl Fn(i64) -> u32) {
        let p = codes.grey(value);
        glyphs.cover(s, x, baseline, px, (1., 0.), |gx, gy, a| {
            // WHY the bounds: a glyph's pixels are the typeface's and the text's, and a long handle or a low descender reaches past the screen; one past the surface would be written into another row or past the buffer's end (ferros_puck::square `words` guards the same).
            if gx >= 0 && gy >= 0 && (gx as usize) < w && (gy as usize) < h {
                let i = gy as usize * w + gx as usize;
                text[i] = under(text[i], cover(p, ferros_puck::square::both(a, fade(gx))));
            }
        });
    }

    /// `s` broken into lines no wider than `width` at `px` (ahau's `wrap`): at each newline, and between words where the next would not fit.
    fn wrap<'a>(glyphs: &Glyphs, s: &'a str, px: f32, width: f32) -> Vec<&'a str> {
        let mut lines = Vec::new();
        for para in s.split('\n') {
            let (mut start, mut end) = (0, 0);
            for (i, _) in para.match_indices(' ').chain(core::iter::once((para.len(), ""))) {
                if end > start && glyphs.width(&para[start..i], px) > width {
                    lines.push(&para[start..end]);
                    start = end + 1;
                }
                end = i;
            }
            lines.push(&para[start..]);
        }
        lines
    }

    /// The whole screen drawn again into `out`, as ahau's `all` draws it: the mark, the status, the entry, the button, the keyboard.
    pub fn draw(&mut self, glyphs: &mut Glyphs, codes: &Codes) {
        let (w, h) = (self.w, self.h);
        self.surf.fill(0);
        self.text.fill(0);
        let whole = |_: i64| 0xFFFFu32;

        // The mark (ahau's `draw_mark`): its light where it has any coverage.
        let (cx, cy, _) = self.mark_at();
        let side = self.mark.side;
        let (mx, my) = (cx - side / 2, cy - side / 2);
        for y in 0..side {
            for x in 0..side {
                let d = self.mark.buf[y * side + x];
                if d >> 48 != 0 {
                    self.surf[(my + y) * w + mx + x] = d & ((1 << 48) - 1);
                }
            }
        }

        // The status (ahau's `status` and `prompt`): the state line, or that the handle was denied.
        let (b, px) = self.status_at();
        let line = if self.denied { t(Msg::DeniedNotThisIdentity) } else if self.bound { t(Msg::AttestBound) } else { t(Msg::AttestUnbound) };
        for (k, l) in Self::wrap(glyphs, line, px as f32, (w * 13 / 16) as f32).iter().enumerate() {
            let x = w as f32 * 0.5 - glyphs.width(l, px as f32) * 0.5;
            Self::words(&mut self.text, w, h, glyphs, codes, x, (b + k * px * 13 / 10) as f32, px as f32, QUIET, l, whole);
        }

        // The entry (ahau's `entry_line`): the handle centred while it fits its window, its end kept in the window when it does not; over the window's last half em each side it fades by a C∞ smooth step, exactly 0 at the window's edge.
        let (b, px) = self.entry_at();
        let tw = glyphs.width(&self.handle, px as f32);
        let (w0, w1) = ((w / 8) as f32, (w * 7 / 8) as f32);
        let f = (px / 2) as f32;
        let (in0, in1) = (w0 + f, w1 - f);
        let x = if tw <= in1 - in0 { w as f32 * 0.5 - tw * 0.5 } else { in1 - tw };
        let fade = |col: i64| -> u32 {
            let c = col as f32 + 0.5;
            let e = |u: f32| if u > 0. { libm::expf(-1. / u) } else { 0. };
            let step = |u: f32| e(u) / (e(u) + e(1. - u));
            (step((c - w0) / f) * step((w1 - c) / f) * 65535.) as u32
        };
        Self::words(&mut self.text, w, h, glyphs, codes, x, b as f32, px as f32, TEXT, &self.handle, fade);
        self.caret((x + tw) as usize, b - px * 7 / 8, px * 17 / 16, px);

        // The button (ahau's `button`): the pill, lit under a finger, its word in front.
        let (x0, y0, x1, y1) = self.button_at();
        let lpx = w / 24;
        pill(&mut self.surf, w, x0, y0, x1, y1, if self.held == Some(Held::Button) { PRESSED } else { PILL }, lpx);
        let word = t(Msg::Attest);
        let lx = (x0 + x1) as f32 * 0.5 - glyphs.width(word, lpx as f32) * 0.5;
        Self::words(&mut self.text, w, h, glyphs, codes, lx, ((y0 + y1) / 2 + lpx * 35 / 100) as f32, lpx as f32, TEXT, word, whole);

        // The keyboard (ahau's `show_board`, the slow way: every key and label drawn in its tint), a held key lit.
        let mut labels: Vec<(i64, i64, u16, u16, String)> = Vec::new();
        self.kb.draw(&mut self.surf, &mut |x, y, px, v, s| labels.push((x, y, px, v, s.into())));
        if let Some(Held::Key(k)) = self.held {
            self.kb.draw_key(&mut self.surf, k, true, &mut |x, y, px, v, s| labels.push((x, y, px, v, s.into())));
        }
        // A lit key's label was handed over twice, the second over the first: the later one is drawn first, so it is in front.
        for (x, y, px, v, s) in labels.iter().rev() {
            let lx = *x as f32 - glyphs.width(s, *px as f32) * 0.5;
            Self::words(&mut self.text, w, h, glyphs, codes, lx, *y as f32, *px as f32, *v, s, whole);
        }

        // Front to back: the words, then the surface under them.
        for i in 0..w * h {
            self.out[i] = under(self.text[i], codes.opaque(self.surf[i]));
        }
    }

    /// The caret where the handle ends (ahau's `blinkey`, at its brighter-top wave): a white light falling off to each side, the front layer, the letters going under what it leaves.
    /// It stands still: the device's blinks at a real deadline of its own, which the page does not run yet.
    fn caret(&mut self, x: usize, top: usize, hgt: usize, px: usize) {
        let step = px as f32 / (1 << 5) as f32;
        let reach = (7. * step) as usize;
        // WHY/PROOF: the caret follows the typed text, and its smear near the screen's edge would index into the next row (ahau guards the same).
        if x < reach || x + reach >= self.w || hgt < 2 {
            return;
        }
        let half = hgt / 2;
        for y in top..top + hgt {
            let u = (y as f32 - top as f32 - half as f32) / half as f32;
            let wave = (1. - u * u) * (1. - u) * (1. - u) * 100. * (1 << 6) as f32;
            for dx in -(reach as i64)..=reach as i64 {
                let v = (wave * libm::exp2f(-(dx.unsigned_abs() as f32) / step)) as u64;
                if v == 0 {
                    continue;
                }
                let i = y * self.w + (x as i64 + dx) as usize;
                // In the surface's own form, as ahau has it: white light at α = v² / WHITE², what is there under it thru what it leaves.
                let p = self.surf[i];
                let (front, left) = (v * v, honeycomb::WHITE * honeycomb::WHITE - v * v);
                let lane = |c: u64| (front + (c * c * left >> 28)).isqrt();
                self.surf[i] = lane(p & 0xFFFF) | lane(p >> 16 & 0xFFFF) << 16 | lane(p >> 32 & 0xFFFF) << 32;
            }
        }
    }
}

/// Photon's attest button in grey (ahau's `pill`, the same arithmetic): the outer squircle rounded rectangle in the two edge greys, the inner one, inset by the hairline, in `fill`; each corner a superellipse of power 3 with fluor's asymmetric radii, every edge antialiased by its distance across the curve.
fn pill(s: &mut [u64], w: usize, x0: usize, y0: usize, x1: usize, y1: usize, fill: u64, label_px: usize) {
    let (bw, bh) = ((x1 - x0) as f32, (y1 - y0) as f32);
    let stroke = (label_px / (1 << 5) + 1) as f32;
    let big = bh * 0.5;
    let light = (fill * fill + honeycomb::BEVEL * honeycomb::BEVEL).isqrt();
    let shadow = fill * fill / light;
    let cover = |fx: f32, fy: f32, inset: f32| -> f32 {
        let (x, y, w, h) = (fx - inset, fy - inset, bw - 2. * inset, bh - 2. * inset);
        if x <= 0. || y <= 0. || x >= w || y >= h {
            return 0.;
        }
        let r_big = big - inset;
        let radii = [r_big, r_big * 0.5, r_big, r_big * 0.5];
        let corner = [(x, y, radii[0]), (w - x, y, radii[1]), (w - x, h - y, radii[2]), (x, h - y, radii[3])];
        for (dx, dy, r) in corner {
            if dx < r && dy < r {
                let (u, v) = (r - dx, r - dy);
                let rho = libm::sqrtf(u * u + v * v);
                let f = (u * u * u + v * v * v) / (r * r * r);
                let to_edge = rho / libm::cbrtf(f) - rho;
                // WHY: a coverage is a fraction of the pixel, 0 to 1 by what it means; the edge's one-pixel ramp is held to that (ahau's own line).
                return (to_edge + 0.5).max(0.).min(1.);
            }
        }
        1.
    };
    for y in y0..y1 {
        for x in x0..x1 {
            let (fx, fy) = ((x - x0) as f32 + 0.5, (y - y0) as f32 + 0.5);
            let outer = cover(fx, fy, 0.);
            if outer <= 0. {
                continue;
            }
            let inner = cover(fx, fy, stroke);
            let edge = if fx / bw + fy / bh <= 1. { light } else { shadow };
            s[y * w + x] = grey((fill as f32 * inner + edge as f32 * outer * (1. - inner)) as u64);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glyphs() -> Glyphs {
        Glyphs::with_arena(ferros_glyphs::FONT, 1 << 15).expect("the typeface loads")
    }

    /// A canvas of the demo's shape, small.
    const W: usize = 336;
    const H: usize = 748;

    #[test]
    fn draws_and_follows_the_handle() {
        let (mut g, codes) = (glyphs(), Codes::new());
        let mut a = Attest::new(W, H, [7; 32]);
        a.draw(&mut g, &codes);
        let empty = a.out.clone();
        // Opaque everywhere, and not all black: the mark, the words and the keys are there.
        assert!(empty.iter().all(|&p| p >> 48 == 0xFFFF));
        assert!(empty.iter().filter(|&&p| p != codes.opaque(0)).count() > W * H / 8);
        assert_eq!(a.typed('n'), Did::Drew);
        a.draw(&mut g, &codes);
        assert!(a.out != empty);
        // A character the keyboard does not have is not taken.
        assert_eq!(a.typed('\u{7}'), Did::Nothing);
    }

    #[test]
    fn a_tap_types_and_the_button_attests() {
        let mut a = Attest::new(W, H, [7; 32]);
        // Nothing typed presents nothing.
        assert_eq!(a.attest(), Did::Nothing);
        // The first hex's centre: the top row's first key, a digit.
        let (kx, ky) = a.kb.hex_at(0);
        let (x, y) = (kx >> 8, (ky + a.kb.sag(kx)) >> 8);
        assert_eq!(a.press(x, y), Did::Drew);
        assert_eq!(a.release(x, y), Did::Drew);
        assert_eq!(a.handle(), "0");
        // A press that lifts elsewhere types nothing.
        a.press(x, y);
        a.release(x, 0);
        assert_eq!(a.handle(), "0");
        let (x0, y0, x1, y1) = a.button_at();
        let (bx, by) = (((x0 + x1) / 2) as i64, ((y0 + y1) / 2) as i64);
        a.press(bx, by);
        assert_eq!(a.release(bx, by), Did::Attested(ahau_core::identity_seed("0").unwrap()));
    }

    #[test]
    fn a_bound_device_says_so_and_says_denied() {
        let (mut g, codes) = (glyphs(), Codes::new());
        let mut a = Attest::new(W, H, [7; 32]);
        a.draw(&mut g, &codes);
        let unbound = a.out.clone();
        a.bind();
        a.draw(&mut g, &codes);
        let bound = a.out.clone();
        // Another mark and other words.
        assert!(bound != unbound);
        for c in "nock".chars() {
            a.typed(c);
        }
        a.draw(&mut g, &codes);
        let typed = a.out.clone();
        a.deny();
        a.draw(&mut g, &codes);
        assert!(a.out != typed);
        // The next stroke takes the denial away.
        a.back();
        assert!(!a.denied);
    }
}
