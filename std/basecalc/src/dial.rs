//! basecalc's dial (owner, 2026-11-18: "Think single layer, Warrington or combined wire rope patterns", then "forgot about the middle being the actual readout... I like the staggered two row. Let's go for an optimized warrington so it should be fairly even on the two rows").
//!
//! - **The strand.** The readout is the core; around it an inner row of n keys and an outer row of 2n staggered by half a key: every other outer key sits over an inner key, the ones between over its seams (a Warrington strand's large and small outer wires). n is the base from 10 to 16: the dozenal dial is 1 + 12 + 24, 36 keys.
//! - **Optimized to even.** The keys are annular cells, drawn and hit as their regions, so evenness is area: the rows' boundary lies where the inner row holds a third of the ring (m² = c² + (1 − c²)/3), so all 3n keys have the same area; the readout's radius (1/4 + n/64 of the puck's) keeps the inner keys about as deep as they are wide.
//! - **The keys.** The outer row's keys over the inner ones are the base's digits, 0 at the top and clockwise, so the dial shows its base; the keys between them the arithmetic. The inner row holds Shift (top), AC, = (bottom) and del, its other keys paging thru the rest of basecalc (functions, inverses and parts, constants, the complex keys, the settings) at each Shift.
//! - **The readout.** A tap there copies the value (owner: "tapping in the middle should copy to clipboard"; the clipboard is a capability handed on a gesture and only partly built, so it is said for now).
//! - **The words** are ferros's face (ferros_glyphs, Oxanium with tatau's dozenal digits at G#10-G#1B), so a dozenal digit is its own glyph (owner: "use the lower control set of ascii, not 0-B").
//! - **The base** follows the device's until the settings keys override it; following comes back by its key.
//! - **Base ten is the same dial with a fifth for a sixth** (owner, 2026-12-15: "Can we use the penta soccer ball idea to get ten since it divides like shit?"; hex.rs `five`): the grid with one sextant left out and the rest opened to the whole turn, as the hexagons lie round a football's pentagon, so its rings hold 5, 10 and 15: a pentagon and five cells the readout, ten digits at a clock's tenths, fifteen operators, six of them the layer's (eight layers).
//! - **The hexagon dials' face** (hex.rs `Face`; owner, 2026-12-15, of a picture: "I like that more than I thought. build it right!"): the readout a disc, so every digit has the same inner edge, and the outer keys parted along rays from the middle; drawn and hit thru the one function (`Face::at`).
//! - **Base twelve is its own dial** (owner, 2026-12-14, from his drawing; hex.rs has the geometry): hexagons, the seven middle cells the readout, the ring of twelve the digits at a clock's places, the ring of eighteen the operators, squished smoothly so the outer ring runs to the rim. Its right side is the same on every layer (del, AC, the four of arithmetic, the point, =), Shift is left of twelve o'clock, and the nine keys down the left and along the bottom are the layer's: the brackets and powers, the functions, their inverses and the cuts, the complex numbers, the settings. Every other base keeps the two rows above.

use basecalc_kist::hex::{Face, Place};
use basecalc_kist::keys::{self, Key, Unit};
use ferros_glyphs::Glyphs;
use fluor::pixel::{Blend, BlendMode, G2t16, Pixel};
use fluor::theme::{dark, fmt, vsf};

/// An authored VSF RGB g2t colour, opaque, as fluor stores it (α and darkness, 8 bits).
const fn colour(t: u32) -> u32 {
    dark(fmt(vsf(t)))
}
const GROUND: u32 = colour(0x00_06_08_0C);
const CORE: u32 = colour(0x00_0C_10_16);
const DIGIT: u32 = colour(0x00_22_2A_36);
const OPERATOR: u32 = colour(0x00_1A_36_44);
const FUNCTION: u32 = colour(0x00_2C_24_3C);
const VALUE: u32 = colour(0x00_2C_38_1C);
const GROUP: u32 = colour(0x00_3C_2A_24);
const CONTROL: u32 = colour(0x00_16_1A_22);
const EQUALS: u32 = colour(0x00_8C_54_10);
const SHIFTED: u32 = colour(0x00_2A_62_7C);
const INK: u32 = colour(0x00_C2_C2_C2);
const INK_DIM: u32 = colour(0x00_6C_70_78);
const INK_ERROR: u32 = colour(0x00_D8_40_38);

/// What a key of the dial does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
    /// A key of the calculator itself.
    Calc(Key),
    /// The inner row's next layer.
    Shift,
    /// The next of the quick bases (2, 8, 10, 12, 16, 36), overriding the device's.
    BaseNext,
    /// Following the device's base again.
    BaseDevice,
    /// The next page of digits (a base past the row's count).
    DigitPage,
    /// The readout: copy its value.
    Copy,
    /// Nothing (a cell past the base's digits, or a layer's last cells).
    None,
}

/// The keys between the digits on the outer row, in order of want (the row takes the first n).
const BETWEEN: [Act; 16] = [
    Act::Calc(Key::Write(keys::ADD)),
    Act::Calc(Key::Write(keys::SUB)),
    Act::Calc(Key::Write(keys::MUL)),
    Act::Calc(Key::Write(keys::DIV)),
    Act::Calc(Key::Write(keys::OPEN)),
    Act::Calc(Key::Write(keys::CLOSE)),
    Act::Calc(Key::Write(keys::POW)),
    Act::Calc(Key::Write(keys::POINT)),
    Act::Calc(Key::Write(keys::MOD)),
    Act::Calc(Key::Write(keys::LOGB)),
    Act::Calc(Key::Write(keys::PREV)),
    Act::Calc(Key::Square),
    Act::Calc(Key::Write(keys::SQRT)),
    Act::Calc(Key::Write(keys::RECIP)),
    Act::Calc(Key::Write(keys::PI)),
    Act::Calc(Key::Write(keys::E)),
];

/// Everything basecalc has, paged on the inner row by Shift; a key the outer row already holds is left out.
const MORE: [Act; 44] = [
    Act::Calc(Key::Write(keys::SIN)),
    Act::Calc(Key::Write(keys::COS)),
    Act::Calc(Key::Write(keys::TAN)),
    Act::Calc(Key::Write(keys::LN)),
    Act::Calc(Key::Write(keys::LOG)),
    Act::Calc(Key::Write(keys::SQRT)),
    Act::Calc(Key::Write(keys::PI)),
    Act::Calc(Key::Write(keys::E)),
    Act::Calc(Key::Write(keys::ABS)),
    Act::Calc(Key::Write(keys::RECIP)),
    Act::Calc(Key::Write(keys::ASIN)),
    Act::Calc(Key::Write(keys::ACOS)),
    Act::Calc(Key::Write(keys::ATAN)),
    Act::Calc(Key::Write(keys::CEIL)),
    Act::Calc(Key::Write(keys::FLOOR)),
    Act::Calc(Key::Write(keys::ROUND)),
    Act::Calc(Key::Write(keys::INT)),
    Act::Calc(Key::Write(keys::FRAC)),
    Act::Calc(Key::Write(keys::SIGN)),
    Act::Calc(Key::Write(keys::ERF)),
    Act::Calc(Key::Write(keys::PHI)),
    Act::Calc(Key::Write(keys::GAMMA)),
    Act::Calc(Key::Write(keys::CATALAN)),
    Act::Calc(Key::Write(keys::RAND)),
    Act::Calc(Key::Write(keys::GRAND)),
    Act::Calc(Key::Write(keys::I)),
    Act::Calc(Key::Write(keys::CPLX_OPEN)),
    Act::Calc(Key::Write(keys::CPLX_COMMA)),
    Act::Calc(Key::Write(keys::CPLX_CLOSE)),
    Act::Calc(Key::Write(keys::RE)),
    Act::Calc(Key::Write(keys::IM)),
    Act::Calc(Key::Write(keys::ARG)),
    Act::Calc(Key::Write(keys::MOD)),
    Act::Calc(Key::Write(keys::LOGB)),
    Act::Calc(Key::Write(keys::PREV)),
    Act::Calc(Key::Square),
    Act::Calc(Key::Write(keys::POW)),
    Act::Calc(Key::Write(keys::OPEN)),
    Act::Calc(Key::Write(keys::CLOSE)),
    Act::Calc(Key::Angle),
    Act::Calc(Key::Fewer),
    Act::Calc(Key::More),
    Act::BaseNext,
    Act::BaseDevice,
];

/// The dozenal dial's outer ring (hex.rs; owner, 2026-12-14: "whatever you think fits for the outer operators"), key 0 the first clockwise of twelve o'clock. The right side is the same on every layer, a calculator's own column: del, AC, the four of arithmetic, the point, and = at the lower right corner; Shift is the key left of twelve o'clock.
const HEX_FIXED: [(usize, Act); 9] = [
    (17, Act::Shift),
    (0, Act::Calc(Key::Back)),
    (1, Act::Calc(Key::Clear)),
    (2, Act::Calc(Key::Write(keys::DIV))),
    (3, Act::Calc(Key::Write(keys::MUL))),
    (4, Act::Calc(Key::Write(keys::SUB))),
    (5, Act::Calc(Key::Write(keys::ADD))),
    (6, Act::Calc(Key::Write(keys::POINT))),
    (7, Act::Calc(Key::Equals)),
];
/// The nine keys Shift changes, from the upper left corner down the left side and along the bottom (keys 16 down to 8), a layer a row, and within a layer the keys of one kind together (`kind_colour`), functions first, then operators, values, brackets: the powers and the brackets; the functions; their inverses and the cuts; the complex numbers; the settings.
const HEX_LAYERS: [[Act; 9]; 5] = [
    [
        Act::Calc(Key::Write(keys::SQRT)),
        Act::Calc(Key::Square),
        Act::Calc(Key::Write(keys::RECIP)),
        Act::Calc(Key::Write(keys::POW)),
        Act::Calc(Key::Write(keys::MOD)),
        Act::Calc(Key::Write(keys::PI)),
        Act::Calc(Key::Write(keys::PREV)),
        Act::Calc(Key::Write(keys::OPEN)),
        Act::Calc(Key::Write(keys::CLOSE)),
    ],
    [
        Act::Calc(Key::Write(keys::SIN)),
        Act::Calc(Key::Write(keys::COS)),
        Act::Calc(Key::Write(keys::TAN)),
        Act::Calc(Key::Write(keys::LN)),
        Act::Calc(Key::Write(keys::LOG)),
        Act::Calc(Key::Write(keys::ABS)),
        Act::Calc(Key::Write(keys::ERF)),
        Act::Calc(Key::Write(keys::LOGB)),
        Act::Calc(Key::Write(keys::E)),
    ],
    [
        Act::Calc(Key::Write(keys::ASIN)),
        Act::Calc(Key::Write(keys::ACOS)),
        Act::Calc(Key::Write(keys::ATAN)),
        Act::Calc(Key::Write(keys::CEIL)),
        Act::Calc(Key::Write(keys::FLOOR)),
        Act::Calc(Key::Write(keys::ROUND)),
        Act::Calc(Key::Write(keys::INT)),
        Act::Calc(Key::Write(keys::FRAC)),
        Act::Calc(Key::Write(keys::SIGN)),
    ],
    [
        Act::Calc(Key::Write(keys::RE)),
        Act::Calc(Key::Write(keys::IM)),
        Act::Calc(Key::Write(keys::ARG)),
        Act::Calc(Key::Write(keys::I)),
        Act::Calc(Key::Write(keys::PHI)),
        Act::Calc(Key::Write(keys::GAMMA)),
        Act::Calc(Key::Write(keys::CPLX_OPEN)),
        Act::Calc(Key::Write(keys::CPLX_COMMA)),
        Act::Calc(Key::Write(keys::CPLX_CLOSE)),
    ],
    [
        Act::Calc(Key::Angle),
        Act::Calc(Key::Fewer),
        Act::Calc(Key::More),
        Act::BaseNext,
        Act::BaseDevice,
        Act::Calc(Key::Write(keys::CATALAN)),
        Act::Calc(Key::Write(keys::RAND)),
        Act::Calc(Key::Write(keys::GRAND)),
        Act::None,
    ],
];

/// The decimal dial's outer ring (hex.rs `five`; owner, 2026-12-15: "Can we use the penta soccer ball idea to get ten"), fifteen keys, key 0 the first clockwise of twelve o'clock. As the dozenal dial's: del, AC and arithmetic down the right side, here ending with = at six o'clock, and Shift left of twelve o'clock.
const FIVE_FIXED: [(usize, Act); 9] = [
    (14, Act::Shift),
    (0, Act::Calc(Key::Back)),
    (1, Act::Calc(Key::Clear)),
    (2, Act::Calc(Key::Write(keys::DIV))),
    (3, Act::Calc(Key::Write(keys::MUL))),
    (4, Act::Calc(Key::Write(keys::SUB))),
    (5, Act::Calc(Key::Write(keys::ADD))),
    (6, Act::Calc(Key::Write(keys::POINT))),
    (7, Act::Calc(Key::Equals)),
];
/// The six keys Shift changes, down the left side (keys 13 down to 8), a layer a row, the keys of one kind together as in the dozenal dial.
const FIVE_LAYERS: [[Act; 6]; 8] = [
    [Act::Calc(Key::Write(keys::SQRT)), Act::Calc(Key::Square), Act::Calc(Key::Write(keys::POW)), Act::Calc(Key::Write(keys::PREV)), Act::Calc(Key::Write(keys::OPEN)), Act::Calc(Key::Write(keys::CLOSE))],
    [Act::Calc(Key::Write(keys::RECIP)), Act::Calc(Key::Write(keys::ABS)), Act::Calc(Key::Write(keys::MOD)), Act::Calc(Key::Write(keys::LOGB)), Act::Calc(Key::Write(keys::PI)), Act::Calc(Key::Write(keys::E))],
    [Act::Calc(Key::Write(keys::SIN)), Act::Calc(Key::Write(keys::COS)), Act::Calc(Key::Write(keys::TAN)), Act::Calc(Key::Write(keys::LN)), Act::Calc(Key::Write(keys::LOG)), Act::Calc(Key::Write(keys::ERF))],
    [Act::Calc(Key::Write(keys::ASIN)), Act::Calc(Key::Write(keys::ACOS)), Act::Calc(Key::Write(keys::ATAN)), Act::Calc(Key::Write(keys::INT)), Act::Calc(Key::Write(keys::FRAC)), Act::Calc(Key::Write(keys::SIGN))],
    [Act::Calc(Key::Write(keys::CEIL)), Act::Calc(Key::Write(keys::FLOOR)), Act::Calc(Key::Write(keys::ROUND)), Act::Calc(Key::Write(keys::RAND)), Act::Calc(Key::Write(keys::GRAND)), Act::Calc(Key::Write(keys::CATALAN))],
    [Act::Calc(Key::Write(keys::RE)), Act::Calc(Key::Write(keys::IM)), Act::Calc(Key::Write(keys::ARG)), Act::Calc(Key::Write(keys::I)), Act::Calc(Key::Write(keys::PHI)), Act::Calc(Key::Write(keys::GAMMA))],
    [Act::Calc(Key::Angle), Act::Calc(Key::Fewer), Act::Calc(Key::More), Act::Calc(Key::Write(keys::CPLX_OPEN)), Act::Calc(Key::Write(keys::CPLX_COMMA)), Act::Calc(Key::Write(keys::CPLX_CLOSE))],
    [Act::BaseNext, Act::BaseDevice, Act::None, Act::None, Act::None, Act::None],
];

/// The quick bases the settings layer steps thru.
pub const QUICK: [u8; 6] = [2, 8, 10, 12, 16, 36];

/// The row's count for a base: the base itself from 10 to 16 (the dial is its base); a smaller base keeps ten (its digits and blank keys), a larger one sixteen with its digits paged. The bounds are the design's (fewer than ten leaves the arithmetic no room, more than sixteen makes keys too small to hit), not a guard.
pub fn ring_of(base: u8) -> usize {
    (base as usize).clamp(10, 16)
}

/// The dial for a base, a layer and a page of digits.
pub struct Dial {
    pub n: usize,
    /// The readout's radius and the rows' boundary, of the puck's radius.
    pub core: f32,
    pub mid: f32,
    /// The inner row (n keys, key k centred k/n of a turn from the top, clockwise) and the outer row (2n, key j centred j/2n).
    pub inner: Vec<Act>,
    pub outer: Vec<Act>,
    /// How many layers Shift steps thru.
    pub layers: usize,
    /// The hexagon dials' face (hex.rs `Face`), which `hit` and `paint` both go thru; None for the two rows.
    pub face: Option<Face>,
}

impl Dial {
    pub fn new(base: u8, layer: usize, page: usize) -> Dial {
        if base == 12 {
            let mut outer = vec![Act::None; 18];
            for (j, act) in HEX_FIXED {
                outer[j] = act;
            }
            for (k, act) in HEX_LAYERS[layer % HEX_LAYERS.len()].iter().enumerate() {
                outer[16 - k] = *act;
            }
            return Dial { n: 12, core: 0., mid: 0., inner: (0..12).map(|d| Act::Calc(Key::Digit(d))).collect(), outer, layers: HEX_LAYERS.len(), face: Some(Face::new(false)) };
        }
        if base == 10 {
            let mut outer = vec![Act::None; 15];
            for (j, act) in FIVE_FIXED {
                outer[j] = act;
            }
            for (k, act) in FIVE_LAYERS[layer % FIVE_LAYERS.len()].iter().enumerate() {
                outer[13 - k] = *act;
            }
            return Dial { n: 10, core: 0., mid: 0., inner: (0..10).map(|d| Act::Calc(Key::Digit(d))).collect(), outer, layers: FIVE_LAYERS.len(), face: Some(Face::new(true)) };
        }
        let n = ring_of(base);
        let core = 0.25 + n as f32 / 64.;
        let mid = f32::sqrt(core * core + (1. - core * core) / 3.);
        // The outer row: the digits on the keys over the inner ones (even j), a base past the row paging them with its last such key; the arithmetic between.
        let paged = base as usize > n;
        let per = if paged { n - 1 } else { n };
        let outer: Vec<Act> = (0..2 * n)
            .map(|j| {
                let k = j / 2;
                if j % 2 == 1 {
                    BETWEEN[k]
                } else if paged && k == n - 1 {
                    Act::DigitPage
                } else {
                    let d = page * per + k;
                    if d < base as usize { Act::Calc(Key::Digit(d as u8)) } else { Act::None }
                }
            })
            .collect();
        // The inner row: Shift at the top, = at the bottom with AC before it and del after it, the layer's keys round the rest.
        let pool: Vec<Act> = MORE.iter().copied().filter(|a| !outer.contains(a)).collect();
        let free = n - 4;
        let layers = pool.len().div_ceil(free);
        let mut it = pool.into_iter().skip(layer % layers * free);
        let bottom = n / 2;
        let inner = (0..n)
            .map(|k| {
                if k == 0 {
                    Act::Shift
                } else if k == bottom - 1 {
                    Act::Calc(Key::Clear)
                } else if k == bottom {
                    Act::Calc(Key::Equals)
                } else if k == bottom + 1 {
                    Act::Calc(Key::Back)
                } else {
                    it.next().unwrap_or(Act::None)
                }
            })
            .collect();
        Dial { n, core, mid, inner, outer, layers, face: None }
    }

    /// The key at a point of the unit circle (y down, the dial upright), as `paint` numbers them: 0 the readout, then the inner keys, then the outer; None past the rim.
    pub fn key_at(&self, x: f32, y: f32) -> Option<usize> {
        let r = f32::sqrt(x * x + y * y);
        if r > 1. {
            return None;
        }
        if let Some(f) = &self.face {
            return Some(match f.at(x, y).0 {
                Place::Readout => 0,
                Place::Digit(k) => 1 + k,
                Place::Outer(j) => 1 + self.inner.len() + j,
            });
        }
        if r < self.core {
            return Some(0);
        }
        let (outer, k) = self.cell(r, turn_of(x, y));
        Some(1 + k + if outer { self.inner.len() } else { 0 })
    }

    /// What the key at a point does: Copy in the readout, None past the rim.
    pub fn hit(&self, x: f32, y: f32) -> Option<Act> {
        let k = self.key_at(x, y)?;
        Some(if k == 0 {
            Act::Copy
        } else if k <= self.inner.len() {
            self.inner[k - 1]
        } else {
            self.outer[k - 1 - self.inner.len()]
        })
    }

    /// The cell at radius r and turn t: its row (true for the outer) and its key.
    fn cell(&self, r: f32, t: f32) -> (bool, usize) {
        let outer = r >= self.mid;
        let count = if outer { 2 * self.n } else { self.n };
        // Key k spans half a key either side of k/count: shifted by half a key, the floor is the key (t below 1, so the sum is below count + 1/2 and only count itself wraps).
        let k = (t * count as f32 + 0.5) as usize;
        (outer, if k == count { 0 } else { k })
    }
}

/// A point's turn from the top, clockwise, in [0, 1).
fn turn_of(x: f32, y: f32) -> f32 {
    let t = f32::atan2(x, -y) * (1. / core::f32::consts::TAU);
    if t < 0. { t + 1. } else { t }
}

/// Digits as ferros's face draws them: in base 12, tatau's twelve glyphs at G#10-G#1B (owner: "use the lower control set of ascii, not 0-B"); every other base as basecalc writes them. For digit runs only (a function's name keeps its letters).
pub fn digits(s: &str, base: u8) -> String {
    if base != 12 {
        return s.to_string();
    }
    s.chars()
        .map(|c| match c {
            '0'..='9' => char::from(c as u8 - b'0' + 0x10),
            'A' => '\u{1A}',
            'B' => '\u{1B}',
            _ => c,
        })
        .collect()
}

/// A unit's label in the characters ferros's face has (Oxanium has no superscript n, subscript n, phi or gamma).
pub fn label(u: Unit) -> &'static str {
    match u.text {
        "^" => "x^y",
        "$" => "logb",
        "@phi" => "phi",
        "@gamma" => "gamma",
        _ => u.label,
    }
}

/// A unit's label in a base. In base twelve three of arithmetic's signs are digits (− is Zil's glyph, + is Stela's, × is Stel's), so they are written with the owner's dozenal calculator's signs (spirix fpga/dozenal; owner, 2026-12-15: "for dozenal we'll use different operator symbols since minus and zil are the same and add and stel and multiply are the same"): add an arrow to the right, subtract an arrow to the left, multiply the asterisk.
pub fn label_in(u: Unit, base: u8) -> &'static str {
    if base == 12 {
        match u.text {
            "+" => return "\u{2192}",
            "-" => return "\u{2190}",
            "*" => return "*",
            _ => {}
        }
    }
    label(u)
}

/// A value's minus sign in a base: in base twelve the arrow down, that calculator's sign for negative (the minus is Zil's glyph).
pub fn negative(s: &str, base: u8) -> String {
    if base == 12 { s.replace('-', "\u{2193}") } else { s.to_string() }
}

/// A key's face and its body's colour.
fn face(act: Act, base: u8, layer: usize, radians: bool, following: bool) -> (String, u32) {
    match act {
        Act::Calc(Key::Digit(d)) => (digits(&keys::digit_char(d).to_string(), base), DIGIT),
        Act::Calc(Key::Equals) => ("=".into(), EQUALS),
        Act::Calc(Key::Back) => ("del".into(), CONTROL),
        Act::Calc(Key::Clear) => ("AC".into(), CONTROL),
        Act::Calc(Key::Angle) => ((if radians { "rad" } else { "deg" }).into(), CONTROL),
        Act::Calc(Key::Fewer) => ("\u{2212}dig".into(), CONTROL),
        Act::Calc(Key::More) => ("+dig".into(), CONTROL),
        Act::Calc(Key::Write(u)) => (label_in(u, base).into(), kind_colour(u)),
        Act::Calc(k) => (k.label(), FUNCTION),
        // The page's number always, in the base in use (owner, 2026-12-15: "we should always show the page select/shift key thing ... shows 0 or -": 0, or Zil's glyph in base twelve).
        // WHY the floor on the base: the number is written in the base in use, and a base under 2 has no digits (never: the engine holds 2 to 36).
        Act::Shift => (format!("\u{2191}{}", digits(&keys::in_base(layer, base.max(2)), base)), if layer == 0 { CONTROL } else { SHIFTED }),
        Act::BaseNext => (keys::base_label(base), if following { CONTROL } else { SHIFTED }),
        Act::BaseDevice => ("dev#".into(), if following { SHIFTED } else { CONTROL }),
        Act::DigitPage => ("\u{2026}".into(), CONTROL),
        Act::Copy | Act::None => (String::new(), GROUND),
    }
}

/// A key's colour is what the key is in an expression (owner, 2026-12-15: "the colours don't quite make mathematical sense, can we expand and complete that proper"), by how many values it takes:
/// - a part of a number being written (a digit, the point): `DIGIT`;
/// - a whole value, taking none (a constant, i, the previous result, a random number): `VALUE`;
/// - a function of one value, written before it or after (√, sin, x², 1/x): `FUNCTION`;
/// - an operator between two values (+, xⁿ, mod, logₙ): `OPERATOR`;
/// - a mark that only groups (the brackets, the complex number's and its comma): `GROUP`;
/// - a key that works the machine and writes nothing (del, AC, Shift, the settings): `CONTROL`, or `SHIFTED` while it is on; and `EQUALS`.
fn kind_colour(u: Unit) -> u32 {
    match u.kind {
        // 1/x is written after its value as a power, so the expression holds it as an operator; it takes one value.
        keys::Kind::Infix if u == keys::RECIP => FUNCTION,
        keys::Kind::Infix => OPERATOR,
        keys::Kind::Digit => DIGIT,
        keys::Kind::Value => VALUE,
        keys::Kind::Opens if u == keys::OPEN || u == keys::CPLX_OPEN => GROUP,
        keys::Kind::Opens => FUNCTION,
        keys::Kind::Closes | keys::Kind::Comma => GROUP,
    }
}

/// C¹ coverage across an edge from a signed distance in pixels (positive inside): smoothstep over the pixel straddling it.
fn edge(d: f32) -> f32 {
    let t = d + 0.5;
    if t <= 0. {
        0.
    } else if t >= 1. {
        1.
    } else {
        t * t * (3. - 2. * t)
    }
}

/// A smooth minimum of two distances, `−k·ln(e^(−a/k) + e^(−b/k))` (C∞): rounds a cell's corners by about k with no kink where the nearer edge changes.
fn soft_min(a: f32, b: f32, k: f32) -> f32 {
    let (lo, hi) = if a < b { (a, b) } else { (b, a) };
    lo - k * f32::ln(1. + f32::exp((lo - hi) / k))
}

/// What the readout shows, every digit already in ferros's glyphs (`digits`).
pub struct Screen<'a> {
    pub expr: &'a str,
    pub value: &'a str,
    pub error: bool,
    pub dim: bool,
    pub base: u8,
    pub radians: bool,
    pub following: bool,
    /// The readout was tapped (its value copied) since the last key.
    pub copied: bool,
}

/// The arrows to the right and to the left, which ferros's face does not hold: each is drawn as the face's arrow up turned a quarter, so it is the face's own stroke.
const RIGHT: char = '\u{2192}';
const LEFT: char = '\u{2190}';
/// A turned arrow's room along the line, and its middle's height over the baseline (the face's + and − sit there), of the size.
const ARROW_WIDE: f32 = 0.8;
const ARROW_HIGH: f32 = 0.3;
/// The arrow up's middle over its baseline, of the size (it stands a capital's height, 0.7).
const UP_MIDDLE: f32 = 0.35;

/// The width of words that may hold the turned arrows.
fn run_width(g: &Glyphs, s: &str, size: f32) -> f32 {
    s.split([RIGHT, LEFT]).map(|run| g.width(run, size)).sum::<f32>() + s.chars().filter(|c| *c == RIGHT || *c == LEFT).count() as f32 * ARROW_WIDE * size
}

/// Words centred on (cx, cy) in ferros's face under what is there, `size` pixels, shrunk to `room` wide if wider; `d` the pixels a row of `px`.
fn words(px: &mut [G2t16], d: usize, g: &mut Glyphs, s: &str, cx: f32, cy: f32, size: f32, room: f32, ink: G2t16) {
    if s.is_empty() {
        return;
    }
    // WHY the floor: words with no advance in the face would give a width of 0 to divide by.
    let w = run_width(g, s, size).max(1.);
    let size = if w > room { size * room / w } else { size };
    let w = run_width(g, s, size);
    // `d` is the pixels' row (a square's rows may be wider apart than its side, `paint`); the rows are as many as the pixels hold.
    let (di, rows) = (d as i64, (px.len() / d) as i64);
    let mut put = |x: i64, y: i64, a: u32| {
        // WHY the bounds: a glyph's pixels come from its outline, and words near the rim can reach past the square.
        if x >= 0 && y >= 0 && x < di && y < rows {
            let i = y as usize * d + x as usize;
            px[i] = px[i].under(G2t16::from_cov(ink, a), BlendMode::Normal);
        }
    };
    let (mut pen, base) = (cx - w * 0.5, cy + size * 0.36);
    let mut rest = s;
    while !rest.is_empty() {
        let end = rest.find([RIGHT, LEFT]).unwrap_or(rest.len());
        pen += g.cover(&rest[..end], pen, base, size, (1., 0.), &mut put);
        rest = &rest[end..];
        let Some(c) = rest.chars().next() else { break };
        // The arrow up turned a quarter about its pen: clockwise its middle lies (UP_MIDDLE, half its width) of the size from the pen, the other way the opposite, so the pen is set that far from where the middle is to be.
        let (mx, my) = (pen + ARROW_WIDE * size * 0.5, base - ARROW_HIGH * size);
        let (ox, oy) = (UP_MIDDLE * size, g.width("\u{2191}", size) * 0.5);
        if c == RIGHT {
            g.cover("\u{2191}", mx - ox, my - oy, size, (0., 1.), &mut put);
        } else {
            g.cover("\u{2191}", mx + ox, my + oy, size, (0., -1.), &mut put);
        }
        pen += ARROW_WIDE * size;
        rest = &rest[c.len_utf8()..];
    }
}

/// How much of a pressed key's body its light covers: 1 part in 2^`PRESS`.
const PRESS: u32 = 2;
/// A whole drawing's rows are shared among 2^`SHARE` threads.
const SHARE: u32 = 2;
/// The plate's samples across the dial's diameter, and the samples it carries past the rim on each side so that the four about any point of the disc all exist.
const FINE: usize = 1 << 9;
const PAST: usize = 2;
const SIDE: usize = FINE + 2 * PAST;

/// A dial's outline, worked out once for a base and kept (owner, 2026-12-15: "you better be precomputing that map and masking it out rather than running it each go"): at each sample of a grid over the disc, the key there (0 the readout, then the inner keys, then the outer) and how far in from that key's edges the sample lies, of the dial's radius, the corners already rounded.
/// Which key a point is and how far inside is the costly part of a paint (measured on the host at 1024 pixels: 100 ms and more of a hexagon dial's paint, every key press), and it is the same at every size: a paint reads the distance between the four samples about each pixel and the key at the nearest.
/// WHY a fixed grid is enough at any size: the distance is a smooth field with straight or gently curved level lines, read between samples 1/256 of the radius apart. Its error is the spacing squared over eight times the radius of the curve: under a hundredth of a pixel on the readout's arc and about a tenth on a key's rounded corner (radius 1/64) at a dial 2000 pixels across. Across a seam the field has a crease and the nearest sample may be the other key's, but both lie inside the gutter (1/64 of the radius, four samples wide), where no key is drawn.
struct Plate {
    base: u8,
    slot: Vec<u8>,
    inside: Vec<f32>,
}

impl Plate {
    fn new(base: u8, dial: &Dial) -> Plate {
        let n = dial.n;
        let tau = core::f32::consts::TAU;
        // The gutter between keys and the rounding of their corners, of the radius.
        let gutter = 1. / (1 << 6) as f32;
        let mut p = Plate { base, slot: vec![0; SIDE * SIDE], inside: vec![0.; SIDE * SIDE] };
        for j in 0..SIDE {
            let uy = (j as f32 + 0.5 - PAST as f32) * (2. / FINE as f32) - 1.;
            for i in 0..SIDE {
                let ux = (i as f32 + 0.5 - PAST as f32) * (2. / FINE as f32) - 1.;
                let r = f32::sqrt(ux * ux + uy * uy);
                let (slot, inside) = if let Some(f) = &dial.face {
                    // A hexagon dial: `Face::at`.
                    let (place, e) = f.at(ux, uy);
                    let slot = match place {
                        Place::Readout => 0,
                        Place::Digit(k) => 1 + k,
                        Place::Outer(j) => 1 + dial.inner.len() + j,
                    };
                    (slot, e[1..].iter().fold(e[0], |m, v| soft_min(m, *v, gutter)))
                } else if r < dial.core {
                    (0, dial.core - r)
                } else {
                    // The two rows: the row and the key by radius and turn, the distance across the row to the nearer circle and along it to the nearer seam as an arc at this radius.
                    let t = turn_of(ux, uy);
                    let (outer, k) = dial.cell(r, t);
                    let (count, r0, r1) = if outer { (2 * n, dial.mid, 1.) } else { (n, dial.core, dial.mid) };
                    // The nearer of the row's two circles: a distance, not a guard.
                    let across = f32::min(r - r0, r1 - r);
                    let off = t * count as f32 - k as f32;
                    // The wrapped key 0 sits at t near 1: its offset is past half a key, so one key back.
                    let off = if off > 0.5 { off - count as f32 } else { off };
                    let along = (0.5 - off.abs()) * (tau / count as f32) * r;
                    (1 + k + if outer { n } else { 0 }, soft_min(across, along, gutter * 2.))
                };
                p.slot[j * SIDE + i] = slot as u8;
                p.inside[j * SIDE + i] = inside;
            }
        }
        p
    }

    /// A pixel of a square `d` a side: its key, how much of it the key's body covers and how much the dial does (of 65535); None past the rim.
    #[inline]
    fn at(&self, x: usize, y: usize, d: usize) -> Option<(usize, u32, u32)> {
        let rp = d as f32 * 0.5;
        let (ux, uy) = ((x as f32 + 0.5 - rp) / rp, (y as f32 + 0.5 - rp) / rp);
        let rim = edge((1. - f32::sqrt(ux * ux + uy * uy)) * rp);
        if rim <= 0. {
            return None;
        }
        // The pixel's place among the samples: inside the rim it lies between sample 1 1/2 and sample `SIDE` − 2 1/2, so the four about it and the nearest are all in the grid.
        let (gx, gy) = ((ux + 1.) * (FINE / 2) as f32 + PAST as f32 - 0.5, (uy + 1.) * (FINE / 2) as f32 + PAST as f32 - 0.5);
        let (i, j) = (gx as usize, gy as usize);
        let (fx, fy) = (gx - i as f32, gy - j as f32);
        let at = j * SIDE + i;
        let v = &self.inside;
        let inside = (v[at] * (1. - fx) + v[at + 1] * fx) * (1. - fy) + (v[at + SIDE] * (1. - fx) + v[at + SIDE + 1] * fx) * fy;
        let slot = self.slot[(gy + 0.5) as usize * SIDE + (gx + 0.5) as usize] as usize;
        // Half a gutter in from the key's edge.
        let body = edge(inside * rp - rp * (1. / (1 << 7) as f32)) * rim;
        Some((slot, (body * 65535.) as u32, (rim * 65535.) as u32))
    }
}

/// A pixel past the dial's rim (`Kept`'s `slot`).
const OFF: u8 = u8::MAX;

/// What a paint keeps for the next, at the size last drawn (owner, 2026-12-15: "Store masks and TL/BR corners of each button alpha"): the dial's outline for the base (`Plate`); the keys as drawn with their faces, the readout's disc empty (`keys`); each pixel's key (`slot`) and how much of it that key's body covers (`cover`, of 65535): the masks; each key's corners, columns [0] up to [1] and rows [2] up to [3] (`boxes`); the size all that was drawn at; and a count that goes up each time it is drawn again whole (`made`).
/// With these a paint touches only what changed since the square it draws into was last drawn (`Drawn`): the readout's words when they changed, the key that was lit and the key that is.
#[derive(Default)]
pub struct Kept {
    plate: Option<Plate>,
    keys: Vec<G2t16>,
    slot: Vec<u8>,
    cover: Vec<u16>,
    boxes: Vec<[usize; 4]>,
    of: Option<(usize, usize)>,
    made: u64,
    /// Each key's face and body colour as `keys` holds it, and a count that goes up each time that key alone is drawn again (a layer, a page of digits, a setting it shows).
    faces: Vec<(String, G2t16)>,
    faced: Vec<u64>,
}

/// What a square holds after a paint: which drawing of the keys (`Kept`'s `made`), the readout's words and state, the lit key. A puck's two squares (the one the display reads, the one drawn next) each have one, and each paint goes into the square two paints old.
#[derive(PartialEq)]
pub struct Drawn {
    made: u64,
    /// Each key's count (`Kept`'s `faced`) when this square last took it.
    faced: Vec<u64>,
    readout: (String, String, bool, bool, u8, bool, bool),
    pressed: Option<usize>,
}

impl Kept {
    /// Each pixel of key `k`, by its index in a square whose rows are `row` apart.
    fn each(&self, k: usize, row: usize, mut f: impl FnMut(usize)) {
        let [x0, x1, y0, y1] = self.boxes[k];
        for y in y0..y1 {
            for i in y * row + x0..y * row + x1 {
                if self.slot[i] == k as u8 {
                    f(i);
                }
            }
        }
    }
}

/// A key's face: its words, their middle in pixels, their size and the room they have.
struct Label {
    s: String,
    x: f32,
    y: f32,
    size: f32,
    room: f32,
    body: G2t16,
}

/// Every key's face and body colour, the inner keys then the outer (the plate's keys 1 on).
fn labels(d: usize, dial: &Dial, layer: usize, screen: &Screen) -> Vec<Label> {
    let rp = d as f32 * 0.5;
    let base = screen.base;
    let mut out = Vec::with_capacity(dial.inner.len() + dial.outer.len());
    if let Some(f) = &dial.face {
        // A hexagon dial: each face at its key's middle, as big as the cell is there.
        let keys_at = f.digits.iter().enumerate().map(|(k, m)| (dial.inner[k], false, *m, *m)).chain(f.outer.iter().enumerate().map(|(j, (m, i))| (dial.outer[j], true, *m, *i)));
        for (act, outer, (mut x, mut y), (ix, iy)) in keys_at {
            let (s, colour) = face(act, base, layer, screen.radians, screen.following);
            let mut room = f32::MAX;
            if outer {
                // A key of the outer ring runs from its inner side (half a cell in from its middle) to the rim: its face sits midway between the two, and is no wider than the circle leaves it there.
                let (near, r) = (f32::sqrt(ix * ix + iy * iy), f32::sqrt(x * x + y * y));
                let mid = (near + 1.) * 0.5 / r;
                (x, y) = (x * mid, y * mid);
                room = (f32::sqrt(1. - y * y) - x.abs()) * rp * 1.75;
            }
            let wide = rp / f.scale(x, y);
            // WHY the lesser: the words must fit both the key's width and what the rim leaves beside its middle; neither is a guard, each is a length the face is fitted to (as `words` fits it to `room`).
            out.push(Label { size: wide * if s.chars().count() > 2 { 0.36 } else { 0.55 }, s, x: rp + x * rp, y: rp + y * rp, room: f32::min(wide * 0.8, room), body: G2t16::from_g2t8(colour) });
        }
        return out;
    }
    // The two rows: each face at its cell's middle, as big as the cell allows.
    let (n, tau) = (dial.n, core::f32::consts::TAU);
    for (outer, r0, r1, count) in [(false, dial.core, dial.mid, n), (true, dial.mid, 1., 2 * n)] {
        let rm = (r0 + r1) * 0.5;
        let depth = (r1 - r0) * rp;
        let width = tau * rm * rp / count as f32;
        for k in 0..count {
            let (s, colour) = face(if outer { dial.outer[k] } else { dial.inner[k] }, base, layer, screen.radians, screen.following);
            let t = k as f32 / count as f32 * tau;
            // WHY the lesser: the face is fitted to the cell's depth and its width, whichever is less.
            out.push(Label { size: f32::min(depth, width) * if s.chars().count() > 2 { 0.4 } else { 0.55 }, s, x: rp + rm * rp * f32::sin(t), y: rp - rm * rp * f32::cos(t), room: width * 0.8, body: G2t16::from_g2t8(colour) });
        }
    }
    out
}

/// The readout's words: the value across its middle, the expression small above it, the base (a dot when overridden) or "copied" below, each fitted to the disc's chord where it sits.
fn readout(px: &mut [G2t16], d: usize, row: usize, dial: &Dial, screen: &Screen, g: &mut Glyphs) {
    let rp = d as f32 * 0.5;
    let (ink, dim, error) = (G2t16::from_g2t8(INK), G2t16::from_g2t8(INK_DIM), G2t16::from_g2t8(INK_ERROR));
    // The disc's radius, and each line's place and size, of it: a hexagon dial's disc is the larger of the two.
    let (core, [ey, vs, uy]) = match &dial.face {
        Some(f) => (f.core * rp, [0.52, 0.38, 0.55]),
        None => (dial.core * rp, [0.45, 0.36, 0.5]),
    };
    // Each line sits inside the disc (its chord is taken no more than 0.65 of the radius from the middle), so the root's argument is positive.
    let chord = |y: f32| 2. * f32::sqrt(core * core - y * y) * 0.86;
    words(px, row, g, screen.expr, rp, rp - core * ey, core * 0.2, chord(core * (ey + 0.1)), dim);
    words(px, row, g, screen.value, rp, rp, core * vs, chord(core * 0.2), if screen.error { error } else if screen.dim { dim } else { ink });
    let under = if screen.copied { "copied".to_string() } else { format!("{}{}", keys::base_label(screen.base), if screen.following { "" } else { " \u{2022}" }) };
    words(px, row, g, &under, rp, rp + core * uy, core * 0.15, chord(core * (uy + 0.1)), dim);
}

/// How much of a pixel the dial covers (of 65535), for a pixel inside the rim: whole but within a pixel of the rim, where it is `Plate::at`'s own figure.
#[inline]
fn rim_of(x: usize, y: usize, d: usize) -> u32 {
    let rp = d as f32 * 0.5;
    let (ux, uy) = ((x as f32 + 0.5 - rp) / rp, (y as f32 + 0.5 - rp) / rp);
    let (r2, whole) = (ux * ux + uy * uy, 1. - 1. / rp);
    if r2 < whole * whole { 65535 } else { (edge((1. - f32::sqrt(r2)) * rp) * 65535.) as u32 }
}

/// Each key's corners grown to hold another band's (`paint`).
fn waits_merge(into: &mut [[usize; 4]], from: Vec<[usize; 4]>) {
    for (a, b) in into.iter_mut().zip(from) {
        *a = [a[0].min(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].max(b[3])];
    }
}

/// The dial into `px`, a square `d` pixels a side whose rows are `row` pixels apart, upright; `pressed` is the key a finger is on (`Dial::key_at`), drawn lit; `held` is what `px` holds from the last paint into it, None for pixels never drawn or drawn at another size.
/// Front to back in every part: words first, then the key's body under them, then the ground. Only what changed since `held` is drawn (`Kept`).
pub fn paint(px: &mut [G2t16], d: usize, row: usize, dial: &Dial, layer: usize, screen: &Screen, g: &mut Glyphs, kept: &mut Kept, pressed: Option<usize>, held: &mut Option<Drawn>) {
    if !kept.plate.as_ref().is_some_and(|p| p.base == screen.base) {
        kept.plate = Some(Plate::new(screen.base, dial));
        kept.of = None;
    }
    let faces = labels(d, dial, layer, screen);
    let (core, ground, ink) = (G2t16::from_g2t8(CORE), G2t16::from_g2t8(GROUND), G2t16::from_g2t8(INK));
    // The keys with their faces and the masks, drawn whole for a new size or base (a base's keys are its plate's). Measured on the Pro at 1344 pixels: 52 to 74 ms on one core, so the rows are shared among `1 << SHARE` threads, each a band of whole rows of its own.
    if kept.of != Some((d, row)) || kept.faces.len() != faces.len() {
        let Some(plate) = &kept.plate else { return };
        let (mut keys, mut slot, mut cover) = (core::mem::take(&mut kept.keys), core::mem::take(&mut kept.slot), core::mem::take(&mut kept.cover));
        keys.clear();
        keys.resize(row * d, 0);
        slot.clear();
        slot.resize(row * d, OFF);
        cover.clear();
        cover.resize(row * d, 0);
        for f in &faces {
            words(&mut keys, row, g, &f.s, f.x, f.y, f.size, f.room, ink);
        }
        let band = d.div_ceil(1 << SHARE);
        let faces = &faces;
        let rows = |y0: usize, keys: &mut [G2t16], slot: &mut [u8], cover: &mut [u16]| {
            let mut boxes = vec![[row, 0, d, 0]; 1 + faces.len()];
            for (j, ((keys, slot), cover)) in keys.chunks_mut(row).zip(slot.chunks_mut(row)).zip(cover.chunks_mut(row)).enumerate() {
                let y = y0 + j;
                for x in 0..d {
                    let Some((k, cov, rim)) = plate.at(x, y, d) else { continue };
                    slot[x] = k as u8;
                    cover[x] = cov as u16;
                    // A key's corners grow to hold each of its pixels.
                    let b = &mut boxes[k];
                    *b = [b[0].min(x), b[1].max(x + 1), b[2].min(y), b[3].max(y + 1)];
                    let body = if k == 0 { core } else { faces[k - 1].body };
                    keys[x] = keys[x].under(G2t16::from_cov(body, cov), BlendMode::Normal);
                    keys[x] = keys[x].under(G2t16::from_cov(ground, rim), BlendMode::Normal);
                }
            }
            boxes
        };
        let rows = &rows;
        let mut boxes = vec![[row, 0, d, 0]; 1 + faces.len()];
        {
            // The bands wait in one list; each thread, this one among them, takes the next until none is left, so a thread that does not start costs time and no rows.
            let list = std::sync::Mutex::new(keys.chunks_mut(band * row).zip(slot.chunks_mut(band * row)).zip(cover.chunks_mut(band * row)).enumerate().collect::<Vec<_>>());
            let work = || {
                let mut boxes = vec![[row, 0, d, 0]; 1 + faces.len()];
                loop {
                    let next = list.lock().unwrap().pop();
                    let Some((n, ((keys, slot), cover))) = next else { break };
                    waits_merge(&mut boxes, rows(n * band, keys, slot, cover));
                }
                boxes
            };
            std::thread::scope(|sc| {
                let others: Vec<_> = (1..1 << SHARE).filter_map(|_| std::thread::Builder::new().spawn_scoped(sc, &work).ok()).collect();
                waits_merge(&mut boxes, work());
                for h in others {
                    // A thread that panicked has said so (the puck's panic hook), and the scope panics with it when it ends.
                    if let Ok(b) = h.join() {
                        waits_merge(&mut boxes, b);
                    }
                }
            });
        }
        (kept.keys, kept.slot, kept.cover, kept.boxes) = (keys, slot, cover, boxes);
        kept.of = Some((d, row));
        kept.made += 1;
        kept.faces = faces.iter().map(|f| (f.s.clone(), f.body)).collect();
        kept.faced = vec![0; faces.len()];
    }
    // A key whose face or colour changed (Shift's layer, a page of digits, a setting it shows): that key alone again in the kept picture, its pixels cleared, its words, its body and the ground under them. Measured on the Pro before this: a layer's change drew the whole dial again, 52 to 74 ms, and so did the next key, which goes back to the first layer.
    for (n, f) in faces.iter().enumerate() {
        if kept.faces[n].0 == f.s && kept.faces[n].1 == f.body {
            continue;
        }
        let k = n + 1;
        let mut keys = core::mem::take(&mut kept.keys);
        kept.each(k, row, |i| keys[i] = 0);
        words(&mut keys, row, g, &f.s, f.x, f.y, f.size, f.room, ink);
        kept.each(k, row, |i| {
            keys[i] = keys[i].under(G2t16::from_cov(f.body, kept.cover[i] as u32), BlendMode::Normal);
            keys[i] = keys[i].under(G2t16::from_cov(ground, rim_of(i % row, i / row, d)), BlendMode::Normal);
        });
        kept.keys = keys;
        kept.faces[n] = (f.s.clone(), f.body);
        kept.faced[n] += 1;
    }
    let now = Drawn { made: kept.made, faced: kept.faced.clone(), readout: (screen.expr.to_string(), screen.value.to_string(), screen.error, screen.dim, screen.base, screen.following, screen.copied), pressed };
    // What the square holds: nothing of this drawing of the keys, so all of it copied; else its readout and its lit key as they were left.
    let (was_readout, mut was_pressed) = match held.as_ref().filter(|h| h.made == kept.made) {
        Some(h) => {
            // The keys drawn again since this square took them: each from the kept picture (which leaves it unlit).
            let mut lit = h.pressed;
            for (n, _) in h.faced.iter().zip(&kept.faced).enumerate().filter(|(_, (a, b))| a != b) {
                kept.each(n + 1, row, |i| px[i] = kept.keys[i]);
                if lit == Some(n + 1) {
                    lit = None;
                }
            }
            (Some(&h.readout), lit)
        }
        None => {
            px.copy_from_slice(&kept.keys);
            (None, None)
        }
    };
    // The readout again when its words changed, or when it was lit and is no longer: its pixels cleared, the words, the kept disc under them.
    if was_readout != Some(&now.readout) || (was_pressed == Some(0) && pressed != Some(0)) {
        kept.each(0, row, |i| px[i] = 0);
        readout(px, d, row, dial, screen, g);
        // The kept pixel is itself a finished stack (its darkness already times its α): `under_premult`.
        // A pixel no word touched is the kept one as it is (nothing under anything is that thing), which is nearly all of the disc.
        kept.each(0, row, |i| px[i] = if px[i] == 0 { kept.keys[i] } else { px[i].under_premult(kept.keys[i], BlendMode::Normal) });
        if was_pressed == Some(0) {
            was_pressed = None;
        }
    }
    if was_pressed != pressed {
        // The key that was lit, as kept (the readout was drawn again above).
        if let Some(k) = was_pressed.filter(|k| *k > 0 && *k < kept.boxes.len()) {
            kept.each(k, row, |i| px[i] = kept.keys[i]);
        }
        // The key that is: a layer of the ink's colour over a part of its body (`PRESS`), in front of what is there. Its face is the ink's colour too, so it reads the same under the layer as over it.
        // WHY the bound: the pressed key was numbered on the dial as it stood when the finger landed, and a key can change the base, and so the keys, before it lifts.
        if let Some(k) = pressed.filter(|k| *k < kept.boxes.len()) {
            kept.each(k, row, |i| px[i] = (0 as G2t16).under(G2t16::from_cov(ink, kept.cover[i] as u32 >> PRESS), BlendMode::Normal).under_premult(px[i], BlendMode::Normal));
        }
    }
    *held = Some(now);
}
