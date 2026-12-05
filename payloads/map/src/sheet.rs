//! A settings page laid out as cards (owner, 2026-11-28: "I like what we did with the deck management. maybe not exactly but you can at least see some separation and items better"; COMPOSITOR.md "Cards").
//! Each thing on a page is a card on the page's ground: the rows of one group in one card, left-aligned from one gutter, a hairline between rows, the control at the row's edge, the whole row (as wide as the card) its tap.
//! A card opens at its first row and closes at a section label, a split, or the page's end; its ground is sent when it closes, after what is on it, so it lies behind its rows (what is sent first is in front).

use super::look::Look;
use super::{Batch, Choice, Map, dim, white};
use core::cell::Cell;

/// A page's card layout as it is drawn: its column, its unit, its family's colours, and the card open now.
pub(super) struct Sheet {
    /// The page's centre (pixels), the screen's size, and the unit in 256ths of a pixel (`Map::unit`).
    pub cx: i64,
    pub uq: i64,
    w: i64,
    h: i64,
    /// Whether this page's rows take taps (the page on show, settled).
    pub hit: bool,
    /// The cards' left and right edges: a unit in from the page's.
    pub cl: i64,
    pub cr: i64,
    /// The page's family's colours (look.rs).
    pub look: Look,
    /// The open card's top, and the baseline of the last words drawn on it (its hairlines and its bottom stand off from them).
    open: Cell<Option<i64>>,
    last: Cell<i64>,
}

impl Sheet {
    /// The cards of a page centred on `cx` and `half` wide either side.
    pub fn new(cx: i64, half: i64, uq: i64, w: i64, h: i64, hit: bool, look: Look) -> Sheet {
        let u = uq >> 8;
        Sheet { cx, uq, w, h, hit, cl: cx - half + u, cr: cx + half - u, look, open: Cell::new(None), last: Cell::new(0) }
    }
    /// n/d of the unit, in pixels.
    pub fn uu(&self, n: i64, d: i64) -> i64 {
        n * self.uq / (d << 8)
    }
    /// Where a row's words start: a unit inside the card.
    pub fn gutter(&self) -> i64 {
        self.cl + self.uu(1, 1)
    }
    /// Where a row's value or chevron ends: a unit inside the card.
    pub fn edge(&self) -> i64 {
        self.cr - self.uu(1, 1)
    }
    /// Whether a card is open (a row drawn now lands on it).
    pub fn in_card(&self) -> bool {
        self.open.get().is_some()
    }
    /// A colour for words: on a card the theme's secondary and faint text colours are the family's note colour (owner, 2026-11-28: "straight grey is difficult to read"; on the card's lighter ground the faint grey sinks), white stays white.
    pub fn ink(&self, c: u32) -> u32 {
        if self.in_card() && (c == dim() || c == super::grey()) { self.look.note } else { c }
    }
    /// A new row with its baseline at `y` (its band from two units over it to one under, as the rows have always had): a card opened at it when none is, else a hairline over it.
    pub fn row(&self, b: &mut Batch, y: i64) {
        match self.open.get() {
            None => self.open.set(Some(y - self.uu(2, 1))),
            Some(_) => {
                // The hairline between two rows: halfway between the last words' baseline and this row's tallest letters (a unit over its baseline), so rows of any pitch (a fact's two and a quarter units, a row's three) part evenly; the card's ground a lift down (the page's own ground), a sixteenth of a unit high (op 3 draws a nought-high rule a pixel high, so it never vanishes at a small scale), from the gutter to the edge.
                let t = (self.last.get() + y - self.uu(1, 1)) / 2;
                self.rect(b, self.gutter(), t, self.edge(), t + self.uu(1, 16), self.look.ground);
            }
        }
        self.last.set(y);
    }
    /// Words drawn on the open card down to baseline `y` (a row's later lines, a note under it, a slider's knob): its next hairline and its bottom stand off from them.
    pub fn at(&self, y: i64) {
        self.last.set(y);
    }
    /// More of the row above (a note under its control, a slider under its name): on its card with no hairline, a card opened at it when none is.
    pub fn more(&self, b: &mut Batch, y: i64) {
        if !self.in_card() {
            self.row(b, y);
        }
    }
    /// The open card closed: its ground from its top to a unit and a half under its last words, and `y` (the next row's baseline) where the next card's top is a unit under it. Any room the page left after its last row is taken back: the card's own padding stands for it.
    pub fn close(&self, b: &mut Batch, y: &mut i64) {
        if let Some(t) = self.open.take() {
            let bottom = self.last.get() + self.uu(3, 2);
            self.ground(b, t, bottom, false, None);
            *y = bottom + self.uu(3, 1);
        }
    }
    /// A section label over the next card (as the deck page's "kists · 6"): the open card closed, the words at a unit's size in the secondary colour at the cards' left, the next card a unit under them.
    pub fn label(&self, b: &mut Batch, y: &mut i64, t: &str) {
        self.close(b, y);
        b.text(self.cl + self.uu(1, 2), *y, self.uu(1, 1) as u16, super::grey(), 0, t);
        *y += self.uu(3, 1);
    }
    /// A row's tap from `top` to `bottom`, as wide as the card.
    pub fn tap(&self, m: &mut Map, top: i64, bottom: i64, what: Choice) {
        if self.hit {
            m.push_row(self.cl, self.cr, top, bottom, what);
        }
    }
    /// The chevron at the row's edge on baseline `y`: the row opens something (a kist's card, a link's page).
    pub fn chevron(&self, b: &mut Batch, y: i64) {
        b.text(self.edge(), y + self.uu(1, 4), self.uu(3, 2) as u16, self.look.note, 2, "\u{203A}");
    }
    /// The for-you bead's 400 nm mark at the edge of the row on baseline `y` (a right in use now; owner, 2026-11-28: in place of the words "using now"): a disc a third of a unit across in the for-you glow's colour (look.rs `glow`), inside a ring of the theme's text colour a twelfth of a unit wide, so it stands out on a card of any family, the device's blue among them (the violet alone is as dark as that card). Sent front first: the bead, then the ring's disc behind it.
    pub fn bead(&self, b: &mut Batch, y: i64) {
        let (x, c) = (self.edge() - self.uu(1, 3), y - self.uu(1, 2));
        b.disc(x, c, self.uu(1, 3), super::look::glow(ferros_glow::Glow::ForYou));
        b.disc(x, c, self.uu(1, 3) + self.uu(1, 12), white());
    }
    /// A card's ground from y0 to y1, the cards' width: fluor's pill in the family's card colour inside its two-tone edge (the light tone the family's control colour, or `light` when given, the shadow the page's ground), the control colour while `down`.
    /// A card up to two caps high is one pill, as the deck page's are; a taller one is a pill's top half, a body and a pill's bottom half, so its corners stay a cap's and do not grow with its height (a pill's corners are half its height): the body's sides are the edge's two tones as rules a pill's edge wide, meeting the caps where their sides run straight.
    pub fn ground(&self, b: &mut Batch, y0: i64, y1: i64, down: bool, light: Option<u32>) {
        let (x0, x1) = (self.cl, self.cr);
        let fill = if down { self.look.control } else { self.look.card };
        let look = [fill, light.unwrap_or(self.look.control), self.look.ground, white()];
        let px = self.uu(7, 8);
        let cap = self.uu(4, 1);
        let xm = (x0 + x1) / 2;
        if y1 - y0 <= 2 * cap {
            b.button(xm, (y0 + y1) / 2, x1 - x0, y1 - y0, px, look, "");
            return;
        }
        // The edge's width as the display draws a pill's (a 32nd of the label's size, plus a pixel).
        let e = (px >> 5) + 1;
        let (m0, m1) = (y0 + cap / 2, y1 - cap / 2);
        // The body first, in front, covering each cap's inner half.
        self.rect(b, x0 + e, m0, x1 - e, m1, fill);
        self.rect(b, x0, m0, x0 + e, m1, look[1]);
        self.rect(b, x1 - e, m0, x1, m1, look[2]);
        b.button(xm, y0 + cap / 2, x1 - x0, cap, px, look, "");
        b.button(xm, y1 - cap / 2, x1 - x0, cap, px, look, "");
    }
    /// A rectangle (display op 3) from (x0, y0) to (x1, y1) in `colour`.
    pub fn rect(&self, b: &mut Batch, x0: i64, y0: i64, x1: i64, y1: i64, colour: u32) {
        // WHY the bounds: op 3's fields are unsigned (u16); a page sliding off either edge or scrolled past the top has its rectangles past the screen, and only the part on it can be sent. PROOF: a negative x or y cast to u16 wraps to the far side of the screen and draws there.
        let (a, z) = (x0.max(0), x1.min(self.w));
        // In a scroll band (`Batch::scroll_band`) the rows are the page's own, `dy` added, never cut to the screen: a card's rectangle is then the same bytes frame after frame however far it is scrolled (cut to the screen it changed every frame and the display drew it again). The page's rows are at or below the band's top, so its coordinates are not negative; the top bound is the field's.
        let (t, u) = if b.scrolled { ((y0 + b.dy).max(0), (y1 + b.dy).min(u16::MAX as i64)) } else { (y0.max(0), y1.min(self.h)) };
        if a >= z || t > u {
            return;
        }
        let mut m = [0u8; 13];
        m[0] = 3;
        m[1..3].copy_from_slice(&(a as u16).to_le_bytes());
        m[3..5].copy_from_slice(&(t as u16).to_le_bytes());
        m[5..7].copy_from_slice(&((z - a) as u16).to_le_bytes());
        m[7..9].copy_from_slice(&((u - t) as u16).to_le_bytes());
        m[9..13].copy_from_slice(&colour.to_le_bytes());
        b.op(&m);
    }
}
