//! The honeycomb keyboard (Claude memories/input_rhe_on_glass.md): a flush honeycomb of four rows alternating 10 and 9 keys (the digits from 0, then the layout's three letter rows), and a bar under it (map, shift, alt, space, del, enter). Pure: it draws into a 64-bit surface (R, G, B working values in bits 0-15, 16-31, 32-47, gamma 2, white = Q14) and hands each label to the host, which owns the display, the touches and the text. Hive (payloads/hive) and the attest screen (payloads/ahau) host it. Every label leaves thru the `label` callback and no other road: the letters, the digits, a page's symbols, the bar's words.
//!
//! Drawing without a square root per pixel: the hexes are pointy-topped, so their sides are vertical and their caps are 30° from horizontal. Each is drawn column by column: a column's top and bottom are straight-line crossings (one multiply per column), the span between them is filled flat, and only the two end pixels (and the side columns) are partly covered. A partly covered pixel gets the key's value times the square root of its coverage, because the surface holds gamma-2 working values and light adds linearly (the integer root of a 16-bit coverage is the 8-bit factor). The keys never overlap, so nothing is blended and nothing needs a clamp: the layout keeps every key inside the screen.
//!
//! The bar (owner, 2026-12-11: "I feel we need irregular buttons for space, clear, enter, that bottom row. right now it's a double circle strip. ideally it only be the bottom circle strip and the top traces up against the honeycomb so the gap stroke is uniform. Hard ask I know and to moke it even harder ideally we line up the verticals with a downward honeycomb point."): the bar is the honeycomb's next row down, the ten cells a fifth row would have, joined sideways into six keys and run down to the circle. So a bar key's top is that row's caps, a tooth up into each gap between two letter keys and a notch under each letter key's downward point, one gutter from the letter keys everywhere, as two hexes are from each other; its sides are that row's vertical sides, so the gutter between two bar keys stands under a letter key's downward point; its foot is the circle. Its corners are a hex's: plain polygon corners, antialiased by coverage as the hexes are.
//!
//! Hit testing: a point belongs to the nearest key centre (the honeycomb is exactly the nearest-centre map of its centres, the gaps included), the bar's ten cells among the centres, each standing for the bar key it is part of. The point's row and the row below are the only candidates, and on each row the nearest column is one division; the closer of the two by squared distance wins. A key at a row's end owns the margin beyond it.
//!
//! Alt (owner, 2026-12-11: "We also need to add one more key to bring up the alt keyboard which in my mind brings up symbols and the 0-9 number row turns into ten pages of symbols, most common first, don't have to go crazy, as far as feels good there, you do not have to fill out all ten."): the bar's alt key turns the three letter rows into a page of symbols (`PAGES`) and the digit row into the pages' chooser, digit n bringing page n, the page on show lit, a digit with no page blank. Alt again brings the letters back, the digits typing digits. It replaced the extent (rows of symbols stacked above the letters, scrolled by two fingers and a page key), which is gone: the four rows on show are the only rows. The whole keyboard sits inside the circle an app lives in (owner, 2026-10-27; the host passes it, ferros_sys::active_circle): the bar's foot is where the circle's chord first spans the screen, so the corners stay the system's.
//!
//! The keyboard's bottom lies on the circle (owner, 2026-11-07: "vertically offset the honeycomb so it touches the circle ... so the bottom of the keyboard touches the whole big circle rather than the bottom two corners"): every pixel column of the keys and the bar is moved down by the circle's bottom at that column less its bottom at the screen's edge (`sag`), so the bar's foot follows the circle's bottom arc edge to edge, the keys above it moved with their column. The labels and the shift key's ▲ are not bent ("text itself will still render unskewed"): each is placed by its key's centre column, moved by that column's sag. Hit testing undoes the same sag first, so a pixel drawn is still its own key's.
//!
//! For a second renderer (the GPU's): everything it needs is integer Q8 and public. `hex_at` and `hex_radii` give a hex (its top at column x is cy − r + |x − cx|/√3, its bottom the mirror, its sides cx ± a); `bar_sides` and `bar_span` give a bar key (its columns, and its top and foot at a column); `sag` is added to every column's rows; `hit` is the key of a pixel; `cell`, `face` and the labels thru `draw_key`'s callback say what is on each key.
#![no_std]

pub mod shape;
pub use shape::Lexicon;

/// White, as a working value (gamma 2, Q14).
pub const WHITE: u64 = 16384;
/// A key at rest, lit by a finger, and the bar's keys at rest (working values: about 2.5 %, 18 % and 1.2 % of white's light).
pub const KEY: u64 = 2600;
pub const LIT: u64 = 7000;
pub const BAR_KEY: u64 = 1800;
pub const LABEL: u16 = 13000;
/// A hex key's bevel (owner, 2026-11-04): a line a pixel thick inside its top-left side, and at half that light inside its left and top-right sides, as if lit from the top left; and its mirror in shadow (owner, the same day): the bottom-right side as much darker than the face as the top-left is lighter, the right and bottom-left sides as the half lines. Added to the key's own light in linear light: the top-left line is √(k² + BEVEL²) for a key of grey k, the half lines √(k² + BEVEL²/2); the shadows k²/that.
pub const BEVEL: u64 = 1 << 12;
/// 1/√3 and 2/√3 in Q16: a pointy-topped hex's cap slope, and its circumradius over its half width. √3/2 in Q16: the row pitch over the column pitch.
const INV_SQRT3: i64 = 37837;
const TWO_OVER_SQRT3: i64 = 75674;
const HALF_SQRT3: i64 = 56756;

/// A key with nothing on it: a digit in the pages' chooser that has no page.
pub const BLANK: char = '\u{0}';
/// The letter rows of each layout, bottom row first, 9, 10 and 9 keys on the flush honeycomb (the preference `device.layout`, ferros_sys::PREF_LAYOUT, numbers them):
/// - 0 Dvorak, the default (owner, 2026-10-27): its letters fit the grid exactly, with Z where Dvorak's ; sits ("careful. z and ; get swapped") and ; and ' on the symbols' page 0.
/// - 1 QWERTY with Q moved to the bottom row, so the 9-cell rows stay flush with the 10-cell one.
pub const LETTERS: [[&[char]; 3]; 2] = [
    [&['z', 'q', 'j', 'k', 'x', 'b', 'm', 'w', 'v'], &['a', 'o', 'e', 'u', 'i', 'd', 'h', 't', 'n', 's'], &[',', '.', 'p', 'y', 'f', 'g', 'c', 'r', 'l']],
    [&['z', 'x', 'c', 'v', 'b', 'n', 'm', 'q', ','], &['a', 's', 'd', 'f', 'g', 'h', 'j', 'k', 'l', '.'], &['w', 'e', 'r', 't', 'y', 'u', 'i', 'o', 'p']],
];
/// How many layouts there are (the preference's valid range).
pub const LAYOUTS: usize = LETTERS.len();
/// The top row: the digits from 0. With alt on, the pages' chooser.
pub const DIGITS: [char; 10] = ['0', '1', '2', '3', '4', '5', '6', '7', '8', '9'];
/// The pages of symbols alt brings in place of the letters, the commonest page first and on each page the commonest first, read as text is: the top row, the middle, the bottom. Page 0 is ASCII's punctuation (all of it but the comma and the full stop, which the letters carry, and the braces, which lead page 1), page 1 money and the marks of print, page 2 arithmetic. The digits past the last page are blank in the chooser (owner: "you do not have to fill out all ten").
/// Every character here is one the keyboard's face draws (assets/fonts/Oxanium-Regular+glyphs.ttf, by its cmap) and one vsf's codebook has a code for (ahau_core build.rs fails the build otherwise).
pub const PAGES: [([char; 9], [char; 10], [char; 9]); 3] = [
    (['\'', '"', '?', '!', '-', '(', ')', '/', ':'], ['@', '#', '&', '*', '_', '+', '=', '%', ';', '$'], ['<', '>', '[', ']', '~', '`', '^', '|', '\\']),
    (['{', '}', '€', '£', '¥', '¢', '₽', '°', '§'], ['•', '…', '·', '–', '‘', '’', '“', '”', '¡', '¿'], ['«', '»', '‹', '›', '©', '®', '™', '¶', '†']),
    (['±', '×', '÷', '≠', '≈', '≤', '≥', '∞', '√'], ['π', 'µ', '∆', '∑', '∏', '∫', '∂', '‰', '¬', '↑'], ['↓', '¹', '²', '³', '¼', '½', '¾', '‡', '¦']),
];

/// Every character this keyboard can type, on any layout, shifted or not, alt or not: the letters and their capitals, the digits, every page's symbols, space, and the newline its enter key types. The attest screen's encoder is generated from this list (ahau_core build.rs): a key added here gets its exact code, or the build fails.
pub fn typeable() -> impl Iterator<Item = char> {
    let letters = LETTERS.iter().flat_map(|l| l.iter().copied()).flat_map(|row| row.iter().copied()).flat_map(|c| [c, c.to_uppercase().next().unwrap_or(c)]);
    let symbols = PAGES.iter().flat_map(|p| p.0.iter().chain(p.1.iter()).chain(p.2.iter()).copied());
    letters.chain(DIGITS).chain(symbols).chain([' ', '\n'])
}

/// Rows on show: the digits and the three letter rows (or a page's three).
pub const VIS: usize = 4;
/// Each row's keys, top row first.
const ROW_LEN: [usize; VIS] = [10, 9, 10, 9];
/// Each row's first hex.
const ROW_START: [usize; VIS] = [0, 10, 19, 29];
/// The bar's keys, left to right, with their English (the alt key's label is not a word: the symbols it brings).
pub const BAR_KEYS: [&str; 6] = ["map", "shift", "!?#", "space", "del", "enter"];
/// The alt key's label while the symbols are up: what it brings back.
pub const ALT_LETTERS: &str = "abc";
pub const B_MAP: usize = 0;
pub const B_SHIFT: usize = 1;
pub const B_ALT: usize = 2;
pub const B_SPACE: usize = 3;
pub const B_DEL: usize = 4;
pub const B_ENTER: usize = 5;
/// The bar key each of the bar's ten cells is part of (the cells are the honeycomb's next row down, column pitches wide): one cell each for the left key, shift, alt and del, four for space, in the middle of the screen, two for enter. So the five gutters between the bar's keys stand under the bottom letter row's downward points 0, 1, 2, 6 and 7 (of its nine, from the left).
pub const BAR_OF: [usize; 10] = [B_MAP, B_SHIFT, B_ALT, B_SPACE, B_SPACE, B_SPACE, B_SPACE, B_DEL, B_ENTER, B_ENTER];

/// A key: a hex on show (numbered top row first), a bar key, or none (above the keyboard).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Hex(usize),
    Bar(usize),
    None,
}

/// No key, as a constant for hosts that keep a key per finger.
pub const NONE_KEY: Key = Key::None;

/// What a tap did.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Event {
    /// A character typed.
    Char(char),
    /// Delete the last character.
    Back,
    Enter,
    /// The bar's left key (`Keyboard::left` names it: map in Hive, where the host leaves; show in the attest screen).
    Leave,
    /// The keys changed (shift, alt, a page): the host redraws the keyboard.
    Redraw,
}

/// The shift key's three states, cycled by its taps (owner, 2026-11-01): off; once, the next letter capital and then off; caps lock, every letter capital until the next tap. Its ▲ shows which: the label's grey, white, black.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shift {
    Off,
    Once,
    Lock,
}

/// The keyboard: its geometry (Q8 pixels unless named) and its state.
#[derive(Clone)]
pub struct Keyboard {
    w: usize,
    /// The column pitch and the row pitch.
    px: i64,
    py: i64,
    /// The top row's centre line.
    cy0: i64,
    /// A drawn key's half width and circumradius (the cell's, less half the gap).
    a: i64,
    r: i64,
    gap: i64,
    /// The bar's top at its lowest (its notches, under the letter keys' downward points) and its foot, at the screen's edges (unmoved: a column's sag adds to both).
    bar0: i64,
    bar1: i64,
    /// The app's circle: its centre's x, its radius squared (Q16), and its half chord at the screen's edge (how far below its centre the bar's foot sits there).
    ccx: i64,
    rr: i64,
    edge: i64,
    /// The glass the eye sees at the bar's height, Q8 (the screen's width until `fit_bar`): the end keys' labels are centred on what shows of them, since the bottom corners differ (the big one at the right) and cover part of each (owner, 2026-11-08, of enter's label off its key's visible part: "go off center intersect of squircle for divisions"). The keys themselves are divided by the honeycomb since 2026-12-11.
    bar_l: i64,
    bar_r: i64,
    /// The keyboard's top edge, in pixels: everything from here down is the keyboard's (the top row at the screen's edges, where nothing is moved down).
    pub top: usize,
    /// The row after the keyboard's lowest, in pixels: the circle's bottom, where the bar's foot sags to at the circle's centre column.
    pub bottom: usize,
    /// Alt: the letter rows show page `page` of `PAGES`, the digit row chooses the page.
    pub alt: bool,
    /// The page of symbols alt shows (an index into `PAGES`; it stays while alt is off, so alt comes back to the page last used).
    pub page: usize,
    pub shift: Shift,
    /// The layout: an index into `LETTERS` (a value out of range is the caller's bug and panics on the first draw).
    pub layout: usize,
    /// The bar's left key's label (the host decides what it does: `Event::Leave`).
    pub left: &'static str,
    /// The bar's other keys' labels in `BAR_KEYS` order (the left one is `left`; shift's is its ▲ and never read): the English until the host gives its words (the person's language, ferros_lang). The host's words are drawn as given, made smaller where a word is wider than its key.
    pub bar: [&'static str; 6],
    /// Per-key tints (owner, 2026-10-29: the attest screen's keys each their own colour, a rainbow that changes with every stroke): a multiplier per channel (Q14, 2¹⁴ = as drawn) on a key's grey, at rest and lit alike, indexed by `tint_index`; None draws every key grey.
    pub tint: Option<[[u16; 3]; 64]>,
}

impl Keyboard {
    /// A keyboard for a screen `w` pixels wide inside the app's `circle` (centre x, centre y, radius, in pixels: ferros_sys::active_circle): ten columns across, the bar's foot on the circle where its chord spans the screen, the honeycomb over it, every column then sagged onto the circle (`sag`). The circle is wider than the screen's half width at its centre row and its bottom is on the screen, so every column's sag is a real chord and the keyboard stays on the screen.
    pub fn new(w: usize, circle: (f32, f32, f32)) -> Keyboard {
        let q8 = |v: f32| (v * (1 << 8) as f32) as i64;
        let (ccx, ccy, cr) = (q8(circle.0), q8(circle.1), q8(circle.2));
        let rr = cr * cr;
        let edge = ((rr - ccx * ccx) as u64).isqrt() as i64;
        let px = ((w as i64) << 8) / 10;
        let py = px * HALF_SQRT3 >> 16;
        let cell_r = px * INV_SQRT3 >> 16;
        let gap = px >> 4;
        let a = px / 2 - gap / 2;
        let r = a * TWO_OVER_SQRT3 >> 16;
        // The bar's cells are a fifth row's: their centre line a cell's circumradius above the foot, the letter rows a row pitch apart above it.
        let bar1 = ccy + edge;
        let cy0 = bar1 - cell_r - VIS as i64 * py;
        // A bar cell's cap at its cell's edge, half a column from its centre: the notch between two cells of one key.
        let bar0 = bar1 - cell_r - r + (px / 2 * INV_SQRT3 >> 16);
        let bottom = ((ccy + cr - 1) >> 8) as usize + 1;
        Keyboard { w, px, py, cy0, a, r, gap, bar0, bar1, ccx, rr, edge, bar_l: 0, bar_r: (w as i64) << 8, top: ((cy0 - cell_r) >> 8) as usize, bottom, alt: false, page: 0, shift: Shift::Off, layout: 0, left: BAR_KEYS[B_MAP], bar: BAR_KEYS, tint: None }
    }

    /// How far column `fx` (Q8) is moved down: the circle's bottom there less its bottom at the screen's edge. 0 at the edges, the circle's bottom less the bar's foot at its centre column, smooth between (a circle's arc). One root a column, never one a pixel.
    pub fn sag(&self, fx: i64) -> i64 {
        let dx = fx - self.ccx;
        ((self.rr - dx * dx) as u64).isqrt() as i64 - self.edge
    }

    /// The least and the most sag over columns `x0` to `x1` (Q8): the sag is least at the end farther from the circle's centre and most at its centre column if the span holds it, else at the nearer end. The min and max pick an extreme of the interval, they constrain nothing.
    fn sags(&self, x0: i64, x1: i64) -> (i64, i64) {
        let (s0, s1) = (self.sag(x0), self.sag(x1));
        (s0.min(s1), if x0 <= self.ccx && self.ccx <= x1 { self.sag(self.ccx) } else { s0.max(s1) })
    }

    /// What the keys show, as one number: 0 the letters, 1 + the page with alt on. A host that keeps drawn boards keys them by this (with the layout and the shift).
    pub fn face(&self) -> usize {
        if self.alt { 1 + self.page } else { 0 }
    }

    /// Hex `k`: its row and column.
    fn place(&self, k: usize) -> (usize, usize) {
        let row = ROW_START.iter().rposition(|&s| s <= k).unwrap();
        assert!(k - ROW_START[row] < ROW_LEN[row], "hex {k} is not on show");
        (row, k - ROW_START[row])
    }

    /// How many hexes there are.
    pub fn hexes(&self) -> usize {
        ROW_START[VIS - 1] + ROW_LEN[VIS - 1]
    }

    fn centre(&self, row: usize, col: usize) -> (i64, i64) {
        let n = ROW_LEN[row] as i64;
        ((10 - n) * self.px / 2 + self.px / 2 + col as i64 * self.px, self.cy0 + row as i64 * self.py)
    }

    /// Hex `k`'s centre, Q8, unmoved by the sag (a column's sag adds to its rows).
    pub fn hex_at(&self, k: usize) -> (i64, i64) {
        let (row, col) = self.place(k);
        self.centre(row, col)
    }

    /// A drawn hex's half width and circumradius, Q8: its sides stand at cx ± a, its top at column x is cy − r + |x − cx|/√3 and its bottom the mirror.
    pub fn hex_radii(&self) -> (i64, i64) {
        (self.a, self.r)
    }

    /// The character on hex `k`, as typed now: a letter (shift capitalises it), a digit, or with alt on the page's symbol; in the top row with alt on, the digit of the page the key brings, `BLANK` where there is none.
    pub fn cell(&self, k: usize) -> char {
        let (row, col) = self.place(k);
        if row == 0 {
            return if self.alt && col >= PAGES.len() { BLANK } else { DIGITS[col] };
        }
        if self.alt {
            let p = &PAGES[self.page];
            return [&p.0[..], &p.1[..], &p.2[..]][row - 1][col];
        }
        let c = LETTERS[self.layout][VIS - 1 - row][col];
        if self.shift != Shift::Off { c.to_uppercase().next().unwrap_or(c) } else { c }
    }

    /// The bar's rows at the screen's edges, its top (at its notches) and its foot (pixels): where a host asks the glass's columns for `fit_bar`.
    pub fn bar_rows(&self) -> (usize, usize) {
        ((self.bar0 >> 8) as usize, ((self.bar1 - 1) >> 8) as usize)
    }

    /// The glass the eye sees at the bar, from `left` to `right` (pixels, the glass's first and last columns at the bar, averaged over its top and foot): the end keys' labels are centred on the part of each that shows. The end keys still reach the screen's edges, under the mask.
    pub fn fit_bar(&mut self, left: f32, right: f32) {
        self.bar_l = (left * (1 << 8) as f32) as i64;
        self.bar_r = (right * (1 << 8) as f32) as i64;
    }

    /// Bar key `b`'s cells: its first, and the one after its last.
    fn bar_cells(b: usize) -> (i64, i64) {
        (BAR_OF.iter().position(|&k| k == b).unwrap() as i64, BAR_OF.iter().rposition(|&k| k == b).unwrap() as i64 + 1)
    }

    /// Bar key `b`'s left and right sides as drawn, Q8: its first cell's left side and its last cell's right, where hexes in those cells would have theirs. Two bar keys are one gutter apart, about a letter key's downward point.
    pub fn bar_sides(&self, b: usize) -> (i64, i64) {
        let (c0, c1) = Self::bar_cells(b);
        (self.px / 2 + c0 * self.px - self.a, self.px / 2 + (c1 - 1) * self.px + self.a)
    }

    /// The bar's top and foot at column `fx` (Q8, inside a bar key), moved by the column's sag as drawn, and whether the top rises to the right there. The top is the cap of the cell the column is in: a hex's cap from the cell's centre out to the cell's edge, where the next cell's cap meets it in a notch (inside a key) or the key's side cuts it (between two keys). The foot is the circle.
    pub fn bar_span(&self, fx: i64) -> (i64, i64, bool) {
        let cx = self.px / 2 + fx.div_euclid(self.px) * self.px;
        let d = self.sag(fx);
        (self.bar1 - (self.px * INV_SQRT3 >> 16) - self.r + ((fx - cx).abs() * INV_SQRT3 >> 16) + d, self.bar1 + d, fx < cx)
    }

    /// Row `row`'s key nearest (`fx`, `fy`) (Q8, the sag undone), with the point's place from that key's centre: the hexes' rows 0 to 3, the bar's ten cells row 4 (`VIS`), each cell standing for its bar key. One division, no walk over the keys.
    fn near(&self, row: i64, fx: i64, fy: i64) -> (Key, i64, i64) {
        let bar = row == VIS as i64;
        let n = if bar { 10 } else { ROW_LEN[row as usize] as i64 };
        let ox = (10 - n) * self.px / 2;
        // The nearest column on this row; a row's end key owns the margin beyond it (a finger at the glass's edge, and the ten columns' rounding short of the screen's width, land past the end keys' cells, where a column's number would name no key).
        let c = (fx - ox).div_euclid(self.px);
        let c = if c < 0 { 0 } else if c >= n { n - 1 } else { c };
        (if bar { Key::Bar(BAR_OF[c as usize]) } else { Key::Hex(ROW_START[row as usize] + c as usize) }, fx - (ox + self.px / 2 + c * self.px), fy - (self.cy0 + row * self.py))
    }

    /// The key the point (`fx`, `fy`) (Q8, as on the glass) belongs to, and how far inside its edge the point is (Q8; negative outside it, in a gutter): the two things a renderer needs of a point, in integers, with no walk over the keys. `hit` is its key for a pixel's centre.
    /// The key: the nearest centre of the point's row and the row below (the bar's cells the row after the last), after the column's sag is undone.
    /// The distance, as the least of a few half planes' (a convex shape's edge distance; where two meet the corner is the plain one the keys are drawn with, and a renderer that wants it rounded by ρ takes the same distance of the shape shrunk by ρ, hex and bar alike):
    /// - a hex: a − max(|dx|, |dx|/2 + |dy|·√3/2), its two vertical sides and its four caps;
    /// - a bar key: the least of x − its left side, its right side − x, the cap of the cell the point is in (a − (|dx|/2 + dy·√3/2) from that cell's centre, dy upward: the teeth and the notches, a notch being where two cells' caps give the same distance), and the circle's radius less the point's distance from its centre (the foot, on the glass as it is, no sag).
    /// The sides and the caps are measured with the sag undone, so near the screen's edges, where the sag leans the keys, a cap's distance is its upright one (longer than the true one by the lean's secant, a seventh at the Pro's edge).
    pub fn nearest(&self, fx: i64, fy: i64) -> (Key, i64) {
        let uy = fy - self.sag(fx);
        let rf = (uy - self.cy0).div_euclid(self.py);
        // WHY the two ends: above the top row's centre line there is no row over it, below the bar's cells' no row under; the point is the end row's.
        let r0 = if rf < 0 { 0 } else if rf > VIS as i64 { VIS as i64 } else { rf };
        let r1 = if rf + 1 > VIS as i64 { VIS as i64 } else if rf + 1 < 0 { 0 } else { rf + 1 };
        let (p, q) = (self.near(r0, fx, uy), self.near(r1, fx, uy));
        let (key, dx, dy) = if q.1 * q.1 + q.2 * q.2 < p.1 * p.1 + p.2 * p.2 { q } else { p };
        let half = dx.abs() / 2;
        let d = match key {
            Key::Bar(b) => {
                let (x0, x1) = self.bar_sides(b);
                let cap = self.a - (half - (dy * HALF_SQRT3 >> 16));
                let (cx, cy) = (fx - self.ccx, fy - (self.bar1 - self.edge));
                let foot = (self.rr as u64).isqrt() as i64 - ((cx * cx + cy * cy) as u64).isqrt() as i64;
                (fx - x0).min(x1 - fx).min(cap).min(foot)
            }
            _ => self.a - dx.abs().max(half + (dy.abs() * HALF_SQRT3 >> 16)),
        };
        (key, d)
    }

    /// The key under a finger at pixel (x, y): the nearest key (`nearest`), from the keyboard's top row of pixels to its foot's.
    pub fn hit(&self, x: i64, y: i64) -> Key {
        let (fx, fy) = ((x << 8) + 128, (y << 8) + 128);
        let uy = fy - self.sag(fx);
        // Past the foot's own pixel row (its antialiased edge, on the circle since the foot lost its gap, 2026-11-09), or above the keyboard's top: nothing of the keyboard.
        if uy >= self.bar1 + 256 || uy < ((self.top as i64) << 8) + 128 {
            return Key::None;
        }
        self.nearest(fx, fy).0
    }

    /// A tap on `key`: what it typed, and the keyboard's own changes (shift, alt, the page). None for a key with nothing on it.
    pub fn tap(&mut self, key: Key) -> Option<Event> {
        match key {
            Key::Hex(k) => {
                let c = self.cell(k);
                if c == BLANK {
                    return None;
                }
                // The pages' chooser: the digit's page.
                if self.alt && k < ROW_LEN[0] {
                    self.page = k;
                    return Some(Event::Redraw);
                }
                // Once: the next letter capital, then off (the shift changed: the host redraws the board). Caps lock stays. A symbol or a digit leaves it waiting for a letter.
                if self.shift == Shift::Once && c.is_alphabetic() {
                    self.shift = Shift::Off;
                }
                Some(Event::Char(c))
            }
            Key::Bar(B_MAP) => Some(Event::Leave),
            Key::Bar(B_SHIFT) => {
                self.shift = match self.shift {
                    Shift::Off => Shift::Once,
                    Shift::Once => Shift::Lock,
                    Shift::Lock => Shift::Off,
                };
                Some(Event::Redraw)
            }
            Key::Bar(B_ALT) => {
                self.alt = !self.alt;
                Some(Event::Redraw)
            }
            Key::Bar(B_SPACE) => Some(Event::Char(' ')),
            Key::Bar(B_DEL) => Some(Event::Back),
            Key::Bar(B_ENTER) => Some(Event::Enter),
            _ => None,
        }
    }

    /// The whole keyboard: its area cleared (the surface's rows from `top` to `bottom`), every key, every label through `label(x, baseline, size px, value, text)`, x the label's centre: the host centres it by its ink (ferros_sys window::text_centred).
    pub fn draw(&self, s: &mut [u64], label: &mut dyn FnMut(i64, i64, u16, u16, &str)) {
        // See-through between the keys (bit 63, the display's clear working pixel): what lies under the keyboard shows in its gaps (owner, 2026-11-09: "we need to sort out the keyboard transparency").
        s[self.top * self.w..self.bottom * self.w].fill(CLEAR);
        for k in 0..self.hexes() {
            self.draw_key(s, Key::Hex(k), false, label);
        }
        for b in 0..BAR_KEYS.len() {
            self.draw_key(s, Key::Bar(b), false, label);
        }
        // One slab under its top edge (owner, 2026-11-09: "whatever relevant top mask to obscure once it goes past the top edge"): in each column, from the first pixel a key reaches down, nothing is see-through, the gaps black and the keys' edges on black, so what lies under the keyboard shows only above its outline. The first pixel keeps its share, the outline's antialiasing.
        for x in 0..self.w {
            let mut inside = false;
            for y in self.top..self.bottom {
                let p = &mut s[y * self.w + x];
                if inside {
                    *p &= (1 << 48) - 1;
                } else if *p >> 63 == 0 {
                    inside = true;
                }
            }
        }
    }

    /// The top at column `fx` (Q8) of hex (`cx`, `cy`) grown by one gutter (`gap`, the black between two keys), unmoved by the sag; i64::MAX past its reach.
    /// The hex grown by a disc of radius g (its Minkowski sum): over the top vertex an arc of radius g about it, then each cap moved out by g (2g/√3 straight up, the cap being 30° from level), then an arc of radius g about the cap's corner down to the corner's height, where the grown vertical side starts. The pieces meet with one tangent (the arcs end where their normal is the cap's), so the grown outline is C1 everywhere but between two keys.
    fn grown_top(&self, cx: i64, cy: i64, fx: i64) -> i64 {
        let (g, a, r) = (self.gap, self.a, self.r);
        let dx = (fx - cx).abs();
        let cap = |d: i64| cy - r + (d * INV_SQRT3 >> 16);
        if dx <= g / 2 {
            cy - r - ((g * g - dx * dx) as u64).isqrt() as i64
        } else if dx <= a + g / 2 {
            cap(dx) - (g * TWO_OVER_SQRT3 >> 16)
        } else if dx < a + g {
            let e = dx - a;
            cap(a) - ((g * g - e * e) as u64).isqrt() as i64
        } else {
            i64::MAX
        }
    }

    /// The keyboard's black surround's top at column `fx` (Q8): the hexes, each grown by one gutter, their outline's highest point in that column, moved down by the column's sag as the keys are (owner, 2026-11-21: "The black around the keyboard is fine except for the top section"). Above it the app shows; below it, black under the keys. Every column meets a ten-key row (they alternate with the nine-key ones), whose end keys stand half a gutter from the screen's edges, so every column has a top.
    /// The min picks the highest of the grown keys' tops in the column (their union's outline); it constrains nothing.
    pub fn surround_top(&self, fx: i64) -> i64 {
        let mut t = i64::MAX;
        for row in 0..VIS {
            for col in 0..ROW_LEN[row] {
                let (cx, cy) = self.centre(row, col);
                t = t.min(self.grown_top(cx, cy, fx));
            }
        }
        t + self.sag(fx)
    }

    /// Pixel column `x`'s surround tops at four sub-columns (its eighths 1, 3, 5, 7, Q8): `surround_under` takes the pixel's share below them, so a steep or vertical stretch of the outline (a nine-key row's end, where the row under it reaches higher) is shaded across the column too.
    pub fn surround_tops(&self, x: usize) -> [i64; 4] {
        core::array::from_fn(|k| self.surround_top(((x as i64) << 8) + 32 + ((k as i64) << 6)))
    }

    /// A key's slot in `tint`: the hexes by index, the bar's keys from 48.
    pub fn tint_index(key: Key) -> usize {
        match key {
            Key::Hex(k) => k,
            Key::Bar(b) => 48 + b,
            Key::None => 0,
        }
    }

    /// A key's colour from its grey `v`: the grey itself, or tinted channel by channel.
    fn colour(&self, key: Key, v: u64) -> [u64; 3] {
        match &self.tint {
            Some(t) => t[Self::tint_index(key)].map(|f| v * f as u64 >> 14),
            None => [v; 3],
        }
    }

    /// The rows `draw_key` draws `key` into, its label included: a hex's height (cy ± r, Q8) or the bar's from its teeth's tips, from its columns' least sag to their most, with a row either side for the edge's antialiasing.
    pub fn key_rows(&self, key: Key) -> (usize, usize) {
        let (y0, y1) = match key {
            Key::Hex(k) => {
                let (cx, cy) = self.hex_at(k);
                let (lo, hi) = self.sags(cx - self.a, cx + self.a);
                (cy - self.r + lo, cy + self.r + hi)
            }
            Key::Bar(b) => {
                let (x0, x1) = self.bar_sides(b);
                let (lo, hi) = self.sags(x0, x1);
                (self.bar1 - (self.px * INV_SQRT3 >> 16) - self.r + lo, self.bar1 + hi)
            }
            Key::None => return (0, 0),
        };
        // WHY the min: the bar's foot reaches the circle's bottom, the screen's last row at the centre column; the two rows of slack after it would be past the surface.
        (((y0 >> 8) - 1) as usize, (((y1 >> 8) + 2) as usize).min(self.bottom))
    }

    /// What `key` shows as the keyboard stands (`Shown`): the one place its label, its label's place and its state are worked out, for `draw_key` and for a host that hands the keys on to another renderer. `keys` is every key's.
    pub fn shown(&self, key: Key) -> Shown {
        let size = (self.px * 107 >> 16) as u16;
        match key {
            Key::Hex(k) => {
                let (cx, cy) = self.hex_at(k);
                let c = self.cell(k);
                // The pages' chooser (the top row with alt on): the page on show stays lit, a digit with no page is a dark key with nothing on it.
                Shown { key, cx, cy: cy + self.sag(cx), label: if c == BLANK { Label::None } else { Label::Char(c) }, size, on: self.alt && k == self.page }
            }
            Key::Bar(b) => {
                // The label on the key's visible part, the end keys' from the glass's edge, not their reach under the mask; and midway between the key's top and its foot in the label's own column, so a one-cell key's label sits under its tooth, higher than one under a notch.
                let (c0, c1) = Self::bar_cells(b);
                let (v0, v1) = (if c0 == 0 { self.bar_l } else { c0 * self.px }, if c1 == 10 { self.bar_r } else { c1 * self.px });
                let cx = (v0 + v1) / 2;
                let (top, foot, _) = self.bar_span(cx);
                let cy = (top + foot) / 2;
                if b == B_SHIFT {
                    return Shown { key, cx, cy, label: Label::Up(self.shift), size: ((self.bar1 - self.bar0) * 3 >> 11) as u16, on: self.shift != Shift::Off };
                }
                let t = if b == B_MAP { self.left } else if b == B_ALT && self.alt { ALT_LETTERS } else { self.bar[b] };
                // The word made to fit its key: the bar's size, or the size at which the word is as wide as the key's visible part less a gutter each side, by the face's mean advance (9/16 em, the hosts' estimate).
                // WHY the lesser of the two: the words are the person's language's (ferros_lang) and some are wider than a one-cell key at the bar's size ("temizle", "nascondi"); drawn at that size they would run over the next key. PROOF it is needed: 8 characters at 5/7 of the hex size are 0.36 of a column each × 9/16, 1.6 columns, on a key one column wide. Nothing here moves with a finger or a frame, so the size's corner at the fit is seen by no one.
                let n = t.chars().count() as i64;
                let room = ((v1 - v0 - 2 * self.gap) >> 8) * 16 / (9 * n);
                let bar_size = size as i64 * 5 / 7;
                Shown { key, cx, cy, label: Label::Word(t), size: if room < bar_size { room } else { bar_size } as u16, on: false }
            }
            Key::None => Shown { key, cx: 0, cy: 0, label: Label::None, size: 0, on: false },
        }
    }

    /// Every key as it stands, the hexes then the bar's: the table a host hands to another renderer.
    pub fn keys(&self) -> impl Iterator<Item = Shown> + '_ {
        (0..self.hexes()).map(Key::Hex).chain((0..BAR_KEYS.len()).map(Key::Bar)).map(|k| self.shown(k))
    }

    /// One key, lit or at rest, with its label.
    pub fn draw_key(&self, s: &mut [u64], key: Key, lit: bool, label: &mut dyn FnMut(i64, i64, u16, u16, &str)) {
        let sh = self.shown(key);
        let on = lit || sh.on;
        let rest = if matches!(key, Key::Hex(_)) && sh.label != Label::None { KEY } else { BAR_KEY };
        // A key with nothing on it is lit by no finger.
        let g = if on && !(matches!(key, Key::Hex(_)) && sh.label == Label::None) { LIT } else { rest };
        let face = self.colour(key, g);
        // The bevel's lights, and their mirror in ratio as shadows: the bottom-right line as much darker than the face as the top-left is lighter (g²/tl), the right and bottom-left as the half lines (g²/half). The bar's keys are lit as the hexes are.
        let (tl, half) = ((g * g + BEVEL * BEVEL).isqrt(), (g * g + BEVEL * BEVEL / 2).isqrt());
        let lights = [tl, half, g * g / half, g * g / tl].map(|v| self.colour(key, v));
        match key {
            Key::Hex(k) => {
                let (cx, cy) = self.hex_at(k);
                hex(s, self.w, cx, cy, self.a, self.r, face, lights, &|fx| self.sag(fx));
            }
            Key::Bar(b) => {
                // The foot on the circle itself, no gap under it (owner, 2026-11-09: "the spacebar should touch the bottom of the screen rather than leave a few px gap for the circle hairline"): the circle meets the screen's bottom at its centre column.
                let (x0, x1) = self.bar_sides(b);
                bar_shape(s, self.w, x0, x1, face, lights, |fx| self.bar_span(fx));
            }
            Key::None => return,
        }
        // The label unbent, at its key's centre column's sag: handed to the host, the one road a label leaves by. The shift's ▲ is no text and is drawn here.
        match sh.label {
            Label::Char(c) => centred(sh.cx, sh.cy, sh.size, c.encode_utf8(&mut [0u8; 4]), label),
            Label::Word(t) => centred(sh.cx, sh.cy, sh.size, t, label),
            Label::Up(shift) => {
                // ▲ (owner, 2026-11-01): the label's grey off, white once, black in caps lock (on the lit key all three).
                let g = match shift {
                    Shift::Off => LABEL as u64,
                    Shift::Once => WHITE,
                    Shift::Lock => 0,
                };
                up_triangle(s, self.w, sh.cx, sh.cy, (sh.size as i64) << 8, g, face);
            }
            Label::None => {}
        }
    }
}

/// What is on a key.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Label {
    /// Nothing: a digit of the pages' chooser with no page.
    None,
    /// A hex's character.
    Char(char),
    /// A bar key's word (the host's, or the alt key's marks).
    Word(&'static str),
    /// The shift key's ▲, by its state: the label's grey off, white once, black in caps lock.
    Up(Shift),
}

/// A key as it stands (`Keyboard::shown`): its label, the label's centre on the glass (Q8, the key's centre column's sag in it; a hex's is its own centre), the label's size in pixels (the ▲'s height for shift), and whether the key is drawn lit with no finger on it (shift on, the page on show in the chooser).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Shown {
    pub key: Key,
    pub cx: i64,
    pub cy: i64,
    pub label: Label,
    pub size: u16,
    pub on: bool,
}

/// What the fingers did to the keyboard in one poll.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Touch {
    /// A finger landed on this key: draw it lit.
    Light(Key),
    /// The finger left the key or moved off as a drag: draw it at rest.
    Unlight(Key),
    /// A finger lifted from this key without moving and outside a scroll: a tap (pass it to `Keyboard::tap`).
    Tap(Key),
    /// A finger tracing a word is here now: draw the trail.
    Trail(i64, i64),
    /// The tracing finger lifted: decode `Touches::trace` (`Keyboard::decode`), then redraw the keys under the trail.
    Traced,
    /// A finger lifted without moving where there is no key (above the keyboard, on the host's own things).
    TapAt(i64, i64),
    /// One of the host's fingers that landed where there is no key has moved past the slop: where it landed and where it is now, every poll while it moves (TEXT.md: a drag on the text pans it). It lifts as nothing: no TapAt.
    Drag(i64, i64, i64, i64),
}

/// Fingers on the keyboard, each on its own (owner, 2026-10-27): a key is lit at a finger's landing, whatever else is down, and is a tap when that finger lifts without moving past the slop. Once two of the host's fingers have been down together no lift is a tap until every finger is up, as it was while two fingers scrolled the extent (gone 2026-12-11): the hosts that type at the landing (the attest screen, the system keyboard) take a lift's tap they did not press as a stroke, so a tap after a roll would type its key twice. A finger that moves alone traces a word (`trace_words`).
pub struct Touches {
    /// Per contact id: down, where it landed, the key under it, moved past the slop, the host's (not another window's).
    f: [(bool, i64, i64, Key, bool, bool); 16],
    /// Two of the host's fingers have been down together since every finger was last up: no lift is a tap.
    together: bool,
    slop: i64,
    /// The finger tracing a word, if one is, and its path in pixels (at most 256 points; a longer trace keeps its first 256).
    tracer: Option<usize>,
    trace: [(i64, i64); 256],
    traced: usize,
    /// Whether a moving finger traces a word (Hive). Off (the attest screen, where every key is exact): a finger that rolls past the slop still types the key it landed on, since there is no gesture for the movement to mean (2026-10-27: the attest screen dropped letters a rolling tap moved off).
    pub trace_words: bool,
}

impl Touches {
    /// For a screen `w` pixels wide: the slop is a 56th of it (the map's 24 pixels on this panel).
    pub fn new(w: usize) -> Touches {
        Touches { f: [(false, 0, 0, Key::None, false, false); 16], together: false, slop: (w / 56) as i64, tracer: None, trace: [(0, 0); 256], traced: 0, trace_words: true }
    }

    /// The last trace's path.
    pub fn trace(&self) -> &[(i64, i64)] {
        &self.trace[..self.traced]
    }

    /// One poll: `held` is every contact down now (id, x, y). `mine` is asked once per contact as it lands (is the point the host's window's?). Each change goes to `out`.
    pub fn poll(&mut self, kb: &Keyboard, held: &[(u8, i64, i64)], mine: &mut dyn FnMut(i64, i64) -> bool, out: &mut dyn FnMut(Touch)) {
        let mut here = 0u16;
        let mut ours = 0;
        for &(id, x, y) in held {
            let id = (id & 15) as usize;
            here |= 1 << id;
            let f = &mut self.f[id];
            if !f.0 {
                let m = mine(x, y);
                *f = (true, x, y, if m { kb.hit(x, y) } else { Key::None }, false, m);
                if f.3 != Key::None {
                    out(Touch::Light(f.3));
                }
            } else if (self.trace_words || f.3 == Key::None) && !f.4 && (x - f.1).pow(2) + (y - f.2).pow(2) > self.slop * self.slop {
                f.4 = true;
                if f.3 != Key::None {
                    out(Touch::Unlight(f.3));
                }
                // A word being traced: one of the host's fingers, alone, that started on a key.
                if f.5 && f.3 != Key::None && !self.together && self.tracer.is_none() {
                    self.tracer = Some(id);
                    self.trace[0] = (f.1, f.2);
                    self.traced = 1;
                }
            }
            if self.tracer == Some(id) && self.traced < self.trace.len() {
                self.trace[self.traced] = (x, y);
                self.traced += 1;
                out(Touch::Trail(x, y));
            }
            // An off-key finger of the host's, moved, alone: a drag (a keyed finger that moves stays its key's, or traces).
            if f.4 && f.5 && f.3 == Key::None && !self.together {
                out(Touch::Drag(f.1, f.2, x, y));
            }
            ours += f.5 as usize;
        }
        // Two of the host's fingers: a trace is one finger's, so a second ends it (nothing commits before the lift).
        if ours == 2 {
            if self.tracer.take().is_some() {
                self.traced = 0;
                out(Touch::Traced);
            }
            self.together = true;
        }
        for id in 0..16 {
            let f = self.f[id];
            if f.0 && here >> id & 1 == 0 {
                self.f[id].0 = false;
                if f.3 != Key::None && !f.4 {
                    out(Touch::Unlight(f.3));
                    if !self.together {
                        out(Touch::Tap(f.3));
                    }
                } else if f.3 == Key::None && f.5 && !f.4 && !self.together {
                    out(Touch::TapAt(f.1, f.2));
                }
                if self.tracer == Some(id) {
                    self.tracer = None;
                    out(Touch::Traced);
                }
            }
        }
        if self.f.iter().all(|f| !f.0) {
            self.together = false;
        }
    }
}

/// A label centred on (cx, cy) in Q8: the centre handed on as x (the host centres it by its ink, ferros_sys window::text_centred), the baseline by an estimate of the cap height (0.7 em; owner, 2026-11-01: across by the ink box, not up and down).
fn centred(cx: i64, cy: i64, px: u16, s: &str, label: &mut dyn FnMut(i64, i64, u16, u16, &str)) {
    let (cx, cy, p) = (cx >> 8, cy >> 8, px as i64);
    label(cx, cy + p * 35 / 100, px, LABEL, s);
}

/// A round dot of radius `r` pixels at (x, y) (a tracing finger's trail), a layer in front of what the surface holds: coverage from the squared distance, roots only on the one-pixel edge band (inside it the dot is opaque and nothing behind is read). The caller keeps it on the surface.
pub fn dot(s: &mut [u64], w: usize, x: i64, y: i64, r: i64, v: u64) {
    let (cx, cy, rq) = ((x << 8) + 128, (y << 8) + 128, r << 8);
    let (lo, hi) = (rq - 128, rq + 128);
    for py in y - r - 1..=y + r + 1 {
        for px in x - r - 1..=x + r + 1 {
            let (dx, dy) = ((px << 8) + 128 - cx, (py << 8) + 128 - cy);
            let d2 = dx * dx + dy * dy;
            let cov = if d2 <= lo * lo {
                256
            } else if d2 >= hi * hi {
                continue;
            } else {
                hi - (d2 as u64).isqrt() as i64
            };
            // A finger near the glass's edge puts part of its dot off the screen: those pixels do not exist (the position is the touch controller's, not ours).
            if px < 0 || py < 0 || px >= w as i64 || (py as usize + 1) * w > s.len() {
                continue;
            }
            // Front to back: the trail is a layer in front of the keys, grey `v` at α = cov/256 in linear light (the working values are gamma 2, so light is the square). It goes into the empty accumulator first, then what is behind (the keys, their labels, the trail's earlier dots) under it through what the dot leaves, 256 − cov.
            let p = &mut s[py as usize * w + px as usize];
            // Opaque stops the walk.
            if cov == 256 {
                *p = grey(v);
                continue;
            }
            let (front, left) = (v * v * cov as u64, 256 - cov as u64);
            let under = |c: u64| ((front + c * c * left) >> 8).isqrt();
            *p = under(*p & 0xFFFF) | under(*p >> 16 & 0xFFFF) << 16 | under(*p >> 32 & 0xFFFF) << 32;
        }
    }
}

fn grey(v: u64) -> u64 {
    v | v << 16 | v << 32
}

/// A working pixel's see-through part (the display's transparency, Q14 in bits 49-62, 0 opaque) for the key's share `area` of it (Q16: its column's cover by its row's, each Q8): what the key leaves uncovered, through which what is under the keyboard shows. A whole pixel is 2¹⁶, so the share never exceeds it.
fn see_through(area: u64) -> u64 {
    (16384 - (area >> 2)) << 49
}

/// The display's clear working pixel: see-through whatever its channels hold.
pub const CLEAR: u64 = 1 << 63;

/// Working pixel `p` on row `y` of a column whose surround tops are `tops` (`Keyboard::surround_tops`), with the keyboard's black surround under it, front to back: the pixel is the front layer as it stands, the surround goes under it through what the pixel leaves, black at α = the pixel's share below the tops. Black adds no light, so the channels stay; the transparency is the pixel's times what the surround leaves. A clear pixel's channels are nothing, whatever it held under the bit.
/// The share: each sub-column's overlap of the pixel's rows with the surround below its top (Q8, an interval's length, the coverage itself as `hex` takes it, not a bound), the four summed (Q10). The transparency keeps Q14: a whole one (2¹⁴) lands on bit 63 at bit 49, the clear bit, as `CLEAR` is.
pub fn surround_under(p: u64, y: usize, tops: &[i64; 4]) -> u64 {
    let (y0, y1) = ((y as i64) << 8, (y as i64 + 1) << 8);
    let cover: i64 = tops.iter().map(|&t| (y1 - t.max(y0)).max(0)).sum();
    let clear = p >> 63;
    let t = if clear != 0 { 16384 } else { p >> 49 & 0x3FFF };
    let light = if clear != 0 { 0 } else { p & ((1 << 49) - 1) };
    light | (t * (1024 - cover) as u64 >> 10) << 49
}

/// The shift key's ▲: an equilateral triangle pointing up, centred at (`cx`, `cy`) and `h` high (Q8), in grey `g`, composed front to back with the key's face `key` behind it: the ▲ first into an empty accumulator at α = its coverage (4 × 4 samples, in sixteenths), then the face under it through what the ▲ leaves, in linear light. The ▲ stands well inside the face's flat span (3/8 of its height, centred), so the face behind it is `key` and the surface is not read: each pixel is written whole, after `shape` has drawn the face. Not text: the host's labels can only brighten what is under them, and the caps-lock ▲ is black.
fn up_triangle(s: &mut [u64], w: usize, cx: i64, cy: i64, h: i64, g: u64, key: [u64; 3]) {
    // Half the base: h/√3 (37/64).
    let hw = h * 37 >> 6;
    let (top, bot) = (cy - h / 2, cy + h / 2);
    for y in top >> 8..=bot >> 8 {
        for x in (cx - hw) >> 8..=(cx + hw) >> 8 {
            let mut n = 0u64;
            for k in 0..16 {
                let (px, py) = ((x << 8) + (k & 3) * 64 + 32, (y << 8) + (k >> 2) * 64 + 32);
                n += (py >= top && py < bot && (px - cx).abs() * h <= (py - top) * hw) as u64;
            }
            if n == 0 {
                continue;
            }
            // The ▲'s light premultiplied by its coverage, and what it leaves for the face behind.
            let (front, left) = (g * g * n, 16 - n);
            let under = |c: u64| ((front + c * c * left) >> 4).isqrt();
            s[y as usize * w + x as usize] = under(key[0]) | under(key[1]) << 16 | under(key[2]) << 32;
        }
    }
}

/// A pointy-topped hex key at (`cx`, `cy`), half width `a` and circumradius `r` (Q8), in colour `key`, with its bevel (BEVEL), a line a pixel thick inside each side: `lit` = [top-left, left and top-right, right and bottom-left, bottom-right]. Every pixel is its areas' light added in linear light against black (the way `column` covers an edge): the top side's line, the bottom side's, the left or right line, and the key's face.
/// Each pixel column is moved down by `sag` at its centre (`Keyboard::sag`: the keyboard bent onto the circle).
/// The overlaps below are lengths of intervals (a pixel's span against the key's, a line's), the coverage itself, not a bound on anything.
fn hex(s: &mut [u64], w: usize, cx: i64, cy: i64, a: i64, r: i64, key: [u64; 3], lit: [[u64; 3]; 4], sag: &dyn Fn(i64) -> i64) {
    let (left, right) = (cx - a, cx + a);
    // Down a 30° side, a line one pixel thick across it is 2/√3 of a pixel tall.
    let th = 256 * TWO_OVER_SQRT3 >> 16;
    let sq = |v: [u64; 3]| v.map(|c| c * c);
    let (k2, [tl2, h2, d2, br2]) = (sq(key), lit.map(sq));
    let ov = |a0: i64, a1: i64, b0: i64, b1: i64| (a1.min(b1) - a0.max(b0)).max(0) as u64;
    for x in (left >> 8)..=((right - 1) >> 8) {
        let (x0, x1) = (x << 8, (x + 1) << 8);
        let cov_x = ov(x0, x1, left, right);
        // The left and right sides' lines: the first pixel's width in from each (inside the key, and the key many pixels wide, so together never more than cov_x).
        let (lx, rx) = (ov(x0, x1, left, left + 256), ov(x0, x1, right - 256, right));
        let fx = x0 + 128;
        let t = (fx - cx).abs() * INV_SQRT3 >> 16;
        let d = sag(fx);
        let (top, bot) = (cy - r + t + d, cy + r - t + d);
        let (up, down) = if fx < cx { (tl2, d2) } else { (h2, br2) };
        for y in (top >> 8)..=((bot - 1) >> 8) {
            let (y0, y1) = (y << 8, (y + 1) << 8);
            let face = ov(y0, y1, top, bot);
            let (above, below) = (ov(y0, y1, top, top + th), ov(y0, y1, bot - th, bot));
            // The two lines lie a whole side apart (the vertical sides are r long, many pixels), so they never share a pixel's area.
            let rest = face - above - below;
            let c = |i: usize| ((cov_x * (above * up[i] + below * down[i]) + rest * (lx * h2[i] + rx * d2[i] + (cov_x - lx - rx) * k2[i])) >> 16).isqrt();
            s[y as usize * w + x as usize] = c(0) | c(1) << 16 | c(2) << 32 | see_through(cov_x * face);
        }
    }
}

/// A bar key `left` to `right` (Q8) wide, each pixel column's top and bottom from `span` at its centre (`Keyboard::bar_span`: the top a zigzag of caps, the foot the circle, and whether the top rises to the right there), in colour `key`, with the hexes' bevel (owner, 2026-11-09: "key accents on the TL and BR of our bottom round keys too, ... match the bright/dark edges of the letters"): a line a pixel thick inside each side, `lit` = [top-left, left and top-right, right and bottom-left, bottom-right] as `hex` takes them. Each cap of the top that rises to the right takes the top-left light and each that falls the half light, as a hex's two top caps do, the line 2/√3 of a pixel tall down a cap as a hex's is; the foot's left half takes the half shadow and its right half the full shadow, the left side the half light and the right side the half shadow, as a hex's sides are lit.
fn bar_shape(s: &mut [u64], w: usize, left: i64, right: i64, key: [u64; 3], lit: [[u64; 3]; 4], span: impl Fn(i64) -> (i64, i64, bool)) {
    let sq = |v: [u64; 3]| v.map(|c| c * c);
    let (k2, [tl2, h2, d2, br2]) = (sq(key), lit.map(sq));
    let ov = |a0: i64, a1: i64, b0: i64, b1: i64| (a1.min(b1) - a0.max(b0)).max(0) as u64;
    let mid = (left + right) / 2;
    let th = 256 * TWO_OVER_SQRT3 >> 16;
    for x in (left >> 8)..=((right - 1) >> 8) {
        let (x0, x1) = (x << 8, (x + 1) << 8);
        let cov_x = ov(x0, x1, left, right);
        // The side lines: the first pixel's width in from each side (the key is many pixels wide, so together never more than cov_x).
        let (lx, rx) = (ov(x0, x1, left, left + 256), ov(x0, x1, right - 256, right));
        let fx = x0 + 128;
        let (top, bot, rising) = span(fx);
        let (up, down) = (if rising { tl2 } else { h2 }, if fx < mid { d2 } else { br2 });
        for y in (top >> 8)..=((bot - 1) >> 8) {
            let (y0, y1) = (y << 8, (y + 1) << 8);
            let face = ov(y0, y1, top, bot);
            let (above, below) = (ov(y0, y1, top, top + th), ov(y0, y1, bot - 256, bot));
            // The two lines lie the key's height apart (many pixels), so they never share a pixel's area.
            let rest = face - above - below;
            let c = |i: usize| ((cov_x * (above * up[i] + below * down[i]) + rest * (lx * h2[i] + rx * d2[i] + (cov_x - lx - rx) * k2[i])) >> 16).isqrt();
            s[y as usize * w + x as usize] = c(0) | c(1) << 16 | c(2) << 32 | see_through(cov_x * face);
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    /// The app's circle on husky's 1344 × 2992 panel, as ferros_sys::active_circle gives it: tangent to the cutout's bottom (row 118.25) and the screen's bottom.
    pub const HUSKY: (f32, f32, f32) = (672., 118.25 + 1436.875, 1436.875);

    /// The shift cycles off, once, caps lock, off; once lasts one letter, caps lock every letter.
    #[test]
    fn shift_cycle() {
        let mut kb = Keyboard::new(1344, HUSKY);
        let letter = (0..kb.hexes()).find(|&k| kb.cell(k).is_alphabetic()).unwrap();
        assert_eq!(kb.tap(Key::Bar(B_SHIFT)), Some(Event::Redraw));
        assert_eq!(kb.shift, Shift::Once);
        assert!(matches!(kb.tap(Key::Hex(letter)), Some(Event::Char(c)) if c.is_uppercase()));
        assert_eq!(kb.shift, Shift::Off);
        kb.tap(Key::Bar(B_SHIFT));
        kb.tap(Key::Bar(B_SHIFT));
        assert_eq!(kb.shift, Shift::Lock);
        assert!(matches!(kb.tap(Key::Hex(letter)), Some(Event::Char(c)) if c.is_uppercase()));
        assert!(matches!(kb.tap(Key::Hex(letter)), Some(Event::Char(c)) if c.is_uppercase()));
        assert_eq!(kb.shift, Shift::Lock);
        kb.tap(Key::Bar(B_SHIFT));
        assert_eq!(kb.shift, Shift::Off);
    }

    /// Every lit pixel's nearest key is the key that drew it, on the letters and on a page, and no pixel is drawn by two keys.
    #[test]
    fn drawing_matches_hit_testing() {
        let (w, h) = (1344usize, 2992usize);
        let mut kb = Keyboard::new(w, HUSKY);
        let mut none = |_: i64, _: i64, _: u16, _: u16, _: &str| {};
        for (layout, alt) in [(0, false), (1, false), (0, true)] {
            kb.layout = layout;
            kb.alt = alt;
            let mut owner = std::vec![false; w * h];
            for k in 0..kb.hexes() + BAR_KEYS.len() {
                let key = if k < kb.hexes() { Key::Hex(k) } else { Key::Bar(k - kb.hexes()) };
                let mut one = std::vec![0u64; w * h];
                kb.draw_key(&mut one, key, false, &mut none);
                for (i, &p) in one.iter().enumerate() {
                    if p != 0 {
                        assert_eq!(kb.hit((i % w) as i64, (i / w) as i64), key, "layout {layout} alt {alt}");
                        assert!(!owner[i], "({}, {}) drawn by two keys", i % w, i / w);
                        owner[i] = true;
                    }
                }
            }
        }
    }

    /// The drawn keys are the shape `nearest` measures, on the Pro's panel and a smaller one: a pixel whose centre is a pixel or more inside its key's edge is covered whole by that key (opaque), and one a pixel or more outside every key is drawn by none. Near the screen's edges the sag leans the caps, so the band left unjudged is a pixel and a quarter.
    #[test]
    fn drawing_matches_the_distance() {
        for (w, h, circle) in [(1344usize, 2992usize, HUSKY), (720, 1600, (360., 64. + 768., 768.))] {
            let kb = Keyboard::new(w, circle);
            let mut s = std::vec![0u64; w * h];
            // Each key by itself onto black, so the surround's slab does not hide the gutters.
            for k in kb.keys() {
                kb.draw_key(&mut s, k.key, false, &mut |_, _, _, _, _| {});
            }
            let band = 256 + 64;
            for y in kb.top..kb.bottom {
                for x in 0..w {
                    let (key, d) = kb.nearest(((x as i64) << 8) + 128, ((y as i64) << 8) + 128);
                    let p = s[y * w + x];
                    if d >= band {
                        assert!(p != 0 && p >> 49 == 0, "{w}: ({x}, {y}) is {d} inside {key:?} and not covered whole");
                    } else if d <= -band {
                        assert_eq!(p, 0, "{w}: ({x}, {y}) is {d} outside {key:?} and drawn");
                    }
                }
            }
        }
    }

    /// The gutter between the bar and the letter keys is the gutter between two letter keys, everywhere along it, and the gutters between the bar's keys stand under the bottom letter row's downward points.
    #[test]
    fn bar_gutter_is_uniform() {
        for (w, circle) in [(1344usize, HUSKY), (1080, (540., 100. + 1150., 1150.)), (720, (360., 64. + 768., 768.))] {
            let kb = Keyboard::new(w, circle);
            let (a, r, g) = (kb.a as f64, kb.r as f64, kb.gap as f64);
            // The bottom letter row's hexes as polygons (unmoved by the sag: the bar's top is measured the same way), and a point's distance to the nearest.
            let hexes: std::vec::Vec<[(f64, f64); 6]> = (0..ROW_LEN[VIS - 1]).map(|c| kb.centre(VIS - 1, c)).map(|(cx, cy)| (cx as f64, cy as f64)).map(|(cx, cy)| [(cx, cy - r), (cx + a, cy - r / 2.), (cx + a, cy + r / 2.), (cx, cy + r), (cx - a, cy + r / 2.), (cx - a, cy - r / 2.)]).collect();
            let seg = |p: (f64, f64), u: (f64, f64), v: (f64, f64)| {
                let (ex, ey) = (v.0 - u.0, v.1 - u.1);
                let t = (((p.0 - u.0) * ex + (p.1 - u.1) * ey) / (ex * ex + ey * ey)).max(0.).min(1.);
                ((p.0 - u.0 - t * ex).powi(2) + (p.1 - u.1 - t * ey).powi(2)).sqrt()
            };
            let to_hexes = |p: (f64, f64)| hexes.iter().flat_map(|h| (0..6).map(move |i| seg(p, h[i], h[(i + 1) % 6]))).fold(f64::MAX, f64::min);
            let (mut least, mut most) = (f64::MAX, 0f64);
            let mut tops = std::vec::Vec::new();
            for b in 0..BAR_KEYS.len() {
                let (x0, x1) = kb.bar_sides(b);
                // The top's own points, every sixteenth of a pixel from side to side; measured to the letter keys where they are under the letter row (the end keys' outer half cells have the screen's edge over them, no letter key).
                let (lo, hi) = (hexes[0][4].0 as i64, hexes[ROW_LEN[VIS - 1] - 1][1].0 as i64);
                for fx in (x0..=x1).step_by(16) {
                    let top = (kb.bar_span(fx).0 - kb.sag(fx)) as f64;
                    tops.push((fx as f64, top));
                    if lo <= fx && fx <= hi {
                        let d = to_hexes((fx as f64, top));
                        least = least.min(d);
                        most = most.max(d);
                    }
                }
                // The gutter to the next key: one gap wide, its middle a letter key's downward point.
                if b + 1 < BAR_KEYS.len() {
                    let next = kb.bar_sides(b + 1).0;
                    assert!((next - x1 - kb.gap).abs() <= 1, "{w}: the gutter after bar key {b} is {} wide, a gap is {}", next - x1, kb.gap);
                    let mid = (x1 + next) / 2;
                    assert!(hexes.iter().any(|h| (h[3].0 - mid as f64).abs() <= 1.), "{w}: the gutter after bar key {b} stands under no downward point");
                }
            }
            // From the bar's top to the letter keys: one gap along every cap and at every tooth's tip, and in a notch's corner the mitre's 2/√3 of it, as where three letter keys meet (a twelfth of a pixel for the Q16 slopes' and the Q8 radii's rounding).
            assert!((least - g).abs() < 22. && most < g * 2. / 3f64.sqrt() + 22., "{w}: from the bar's top the letter keys are {least} to {most} away, a gap is {g}");
            // From the letter keys' lower caps to the bar: one gap everywhere, their downward points and side corners included.
            let (mut least, mut most) = (f64::MAX, 0f64);
            for h in &hexes {
                for (u, v) in [(h[2], h[3]), (h[3], h[4])] {
                    for i in 0..=64 {
                        let t = i as f64 / 64.;
                        let p = (u.0 + (v.0 - u.0) * t, u.1 + (v.1 - u.1) * t);
                        let d = tops.iter().map(|q| ((p.0 - q.0).powi(2) + (p.1 - q.1).powi(2)).sqrt()).fold(f64::MAX, f64::min);
                        least = least.min(d);
                        most = most.max(d);
                    }
                }
            }
            assert!((least - g).abs() < 22. && (most - g).abs() < 22., "{w}: from the letter keys' lower caps the bar is {least} to {most} away, a gap is {g}");
            // Space is the widest key and sits in the middle of the screen.
            let (x0, x1) = kb.bar_sides(B_SPACE);
            assert!((0..BAR_KEYS.len()).all(|b| b == B_SPACE || kb.bar_sides(b).1 - kb.bar_sides(b).0 < x1 - x0));
            assert!(((x0 + x1) / 2 - 5 * kb.px).abs() <= 1);
        }
    }

    /// The bar's foot lies on the app's circle in every column: the foot is the circle's bottom at that column (within the root's rounding), from the screen's edges to the circle's bottom row at its centre, and the keyboard ends on the screen.
    #[test]
    fn bar_on_the_circle() {
        let (w, h) = (1344usize, 2992usize);
        let kb = Keyboard::new(w, HUSKY);
        let q8 = |v: f32| (v * 256.) as i64;
        let (cx, cy, r) = (q8(HUSKY.0), q8(HUSKY.1), q8(HUSKY.2));
        for x in 0..w as i64 {
            let fx = (x << 8) + 128;
            let foot = kb.bar_span(fx).1;
            let arc = cy + ((r * r - (fx - cx).pow(2)) as u64).isqrt() as i64;
            assert!((foot - arc).abs() <= 1, "column {x}: foot {foot}, circle {arc}");
        }
        assert_eq!(kb.bottom, h);
        assert_eq!(kb.sag(cx), cy + r - kb.bar1);
    }

    /// The black surround (`surround_top`, `surround_under`), on the letters and a page: it stays inside the keyboard's rows (its window starts at `top`), every key pixel and everything below the keys' outline is opaque over it, and above the outline it reaches no farther than a gutter from a key (owner, 2026-11-21: the black above the top row's arc cut the app's content).
    #[test]
    fn surround_follows_the_keys() {
        let (w, h) = (1344usize, 2992usize);
        let mut kb = Keyboard::new(w, HUSKY);
        let mut none = |_: i64, _: i64, _: u16, _: u16, _: &str| {};
        let reach = (kb.gap >> 8) + 2;
        for alt in [false, true] {
            kb.alt = alt;
            let mut s = std::vec![0u64; w * h];
            kb.draw(&mut s, &mut none);
            for x in 0..w {
                let tops = kb.surround_tops(x);
                assert!(tops.iter().all(|&t| t >= (kb.top as i64) << 8), "alt {alt} column {x}: the surround above the keyboard's top");
                let mut first = None;
                for y in kb.top..kb.bottom {
                    let p = s[y * w + x];
                    let q = surround_under(p, y, &tops);
                    if p >> 63 == 0 {
                        first.get_or_insert(y);
                        assert_eq!(q >> 49, 0, "alt {alt} ({x}, {y}): a key or the slab under it not opaque");
                    } else if first.is_none() && q >> 63 == 0 {
                        // WHY the saturating start and the min: the square around a pixel at the screen's edge reaches past it, and those pixels do not exist.
                        let near = (y.saturating_sub(reach as usize)..y + reach as usize + 1).any(|yy| (x.saturating_sub(reach as usize)..(x + reach as usize + 1).min(w)).any(|xx| s[yy * w + xx] >> 63 == 0));
                        assert!(near, "alt {alt} ({x}, {y}): the surround more than a gutter from any key");
                    }
                }
            }
        }
    }

    /// Alt brings a page of symbols over the letters and makes the digits the pages' chooser; alt again brings the letters back with the digits typing digits.
    #[test]
    fn alt_pages() {
        let mut kb = Keyboard::new(1344, HUSKY);
        assert_eq!(kb.tap(Key::Hex(3)), Some(Event::Char('3')));
        assert_eq!(kb.tap(Key::Hex(10)), Some(Event::Char(',')));
        assert_eq!(kb.tap(Key::Bar(B_ALT)), Some(Event::Redraw));
        assert!(kb.alt && kb.page == 0 && kb.face() == 1);
        // Page 0 in reading order from the first hex under the digits.
        assert_eq!(kb.tap(Key::Hex(10)), Some(Event::Char('\'')));
        assert_eq!(kb.tap(Key::Hex(37)), Some(Event::Char('\\')));
        // Every page's digit brings it, lit in the chooser; a digit past the last page is blank and does nothing.
        for p in 0..10 {
            let was = kb.page;
            let e = kb.tap(Key::Hex(p));
            if p < PAGES.len() {
                assert_eq!((e, kb.page), (Some(Event::Redraw), p));
                assert!(kb.shown(Key::Hex(p)).on && kb.shown(Key::Hex(p)).label == Label::Char(DIGITS[p]));
                assert_eq!(kb.cell(10), PAGES[p].0[0]);
            } else {
                assert_eq!((e, kb.page), (None, was));
                assert_eq!(kb.shown(Key::Hex(p)).label, Label::None);
            }
        }
        // A symbol does not spend a one-letter shift, and no page's symbol changes under shift.
        kb.shift = Shift::Once;
        for p in 0..PAGES.len() {
            kb.page = p;
            for k in 10..kb.hexes() {
                let c = kb.cell(k);
                kb.shift = Shift::Off;
                assert_eq!(kb.cell(k), c);
                kb.shift = Shift::Once;
            }
        }
        kb.shift = Shift::Off;
        // The alt key says what it brings; the page stays for the next time.
        assert_eq!(kb.shown(Key::Bar(B_ALT)).label, Label::Word(ALT_LETTERS));
        assert_eq!(kb.tap(Key::Bar(B_ALT)), Some(Event::Redraw));
        assert_eq!(kb.shown(Key::Bar(B_ALT)).label, Label::Word(BAR_KEYS[B_ALT]));
        assert_eq!(kb.tap(Key::Hex(3)), Some(Event::Char('3')));
        assert_eq!(kb.tap(Key::Hex(10)), Some(Event::Char(',')));
    }

    /// Everything a key can type is in `typeable` (the attest screen's encoder is built from it), each symbol is on one key only, and none is a control or the blank.
    #[test]
    fn every_key_is_typeable() {
        let all: std::vec::Vec<char> = typeable().collect();
        let mut kb = Keyboard::new(1344, HUSKY);
        for (layout, alt, page, shift) in (0..LAYOUTS).flat_map(|l| [(l, false, 0, Shift::Off), (l, false, 0, Shift::Lock)]).chain((0..PAGES.len()).map(|p| (0, true, p, Shift::Off))) {
            (kb.layout, kb.alt, kb.page, kb.shift) = (layout, alt, page, shift);
            for k in 0..kb.hexes() {
                if let Some(Event::Char(c)) = kb.clone().tap(Key::Hex(k)) {
                    assert!(all.contains(&c), "{c:?} is typed and not in typeable");
                }
            }
        }
        let symbols: std::vec::Vec<char> = PAGES.iter().flat_map(|p| p.0.iter().chain(p.1.iter()).chain(p.2.iter()).copied()).collect();
        for (i, &c) in symbols.iter().enumerate() {
            assert!(!c.is_control() && !c.is_alphanumeric() || "πµ¹²³¼½¾".contains(c), "{c:?}");
            assert!(!symbols[..i].contains(&c), "{c:?} is on two keys");
        }
    }

    /// Two fingers down together: neither lift is a tap, and the next lone finger's is.
    #[test]
    fn two_fingers_are_no_taps() {
        let kb = Keyboard::new(1344, HUSKY);
        let mut t = Touches::new(1344);
        let (ax, ay) = { let s = kb.shown(Key::Hex(20)); (s.cx >> 8, s.cy >> 8) };
        let (bx, by) = { let s = kb.shown(Key::Bar(B_SPACE)); (s.cx >> 8, s.cy >> 8) };
        let mut got = std::vec::Vec::new();
        for held in [&[(0u8, ax, ay)][..], &[(0, ax, ay), (1, bx, by)], &[(1, bx, by)], &[], &[(0, ax, ay)], &[]] {
            t.poll(&kb, held, &mut |_, _| true, &mut |e| got.push(e));
        }
        let taps: std::vec::Vec<_> = got.iter().filter(|e| matches!(e, Touch::Tap(_))).collect();
        assert_eq!(taps, [&Touch::Tap(Key::Hex(20))]);
        assert_eq!(got.iter().filter(|e| matches!(e, Touch::Light(_))).count(), 3);
    }
}
