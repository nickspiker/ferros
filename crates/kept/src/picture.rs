//! A picture a page shows one texel a panel pixel (docs/DEVICE-PAGE.md "The picture op"; owner, 2026-12-10, on the Device page's RAM picture drawn as rectangles: "I just expected way more resolution. It's super chunky", then "just always use the screen width for the image in pixels and literally draw it 1:1").
//!
//! The pure halves of the display's ops 95 to 98, shared by the display (which holds the texels and draws them) and the deck's program (which makes them), tested on the host:
//! - the texels: [`TEXEL`] bytes each (red, green, blue: the 8-bit codes a page op's colour carries), row by row from the top left, named by the BLAKE3 of those bytes ([`name`]);
//! - [`Held`]: the texels arriving in pieces, in order, into room their holder gave, checked against their name when the last piece lands, and wiped when let go;
//! - [`draw`]: the rows and columns of the picture a clip lets thru, each texel one pixel, under what is there.
//!
//! Nothing is scaled: a texel never straddles two pixels and never repeats, so a picture's place on the page is its top left alone.

/// The bytes of one texel: red, green, blue.
pub const TEXEL: usize = 3;

/// A picture's name: the BLAKE3 of its texels.
pub fn name(texels: &[u8]) -> [u8; 32] {
    *blake3::hash(texels).as_bytes()
}

/// What a piece did.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Took {
    /// Taken; more are due.
    More,
    /// The last piece: the picture is whole and its bytes are the ones its name says.
    Whole,
    /// Not the next piece of this picture, past its length, a length of nought, or whole with bytes that are not its name's: the picture let go.
    Refused,
}

/// The one picture a display holds: whose it is, how long, how much of it has come.
/// The texels themselves lie in room the holder gives each call (`store`), so this asks for no memory and sets no size.
pub struct Held {
    name: [u8; 32],
    len: usize,
    got: usize,
}

impl Held {
    /// No picture.
    pub const NONE: Held = Held { name: [0; 32], len: 0, got: 0 };

    /// The length of the picture held or arriving, 0 with none: how much of the store is its.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether no picture is held or arriving.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Whether the picture `name` is held whole.
    pub fn whole(&self, name: &[u8; 32]) -> bool {
        self.len != 0 && self.got == self.len && self.name == *name
    }

    /// The picture let go: its bytes in `store` (the room it was taken into, at least `len` long) wiped, so no texel outlives it.
    pub fn drop(&mut self, store: &mut [u8]) {
        store[..self.len].fill(0);
        *self = Held::NONE;
    }

    /// A picture of `len` bytes named `name` begun: what was held is let go first by the caller (`drop`, into the old room), then the room fitted to `len`.
    /// A length of nought is no picture: refused.
    pub fn begin(&mut self, name: &[u8; 32], len: usize) -> bool {
        *self = Held { name: *name, len, got: 0 };
        len != 0
    }

    /// One piece at `offset` of the picture `name`, `len` long in all, into `store` (the room fitted at `begin`, at least `len` long).
    pub fn take(&mut self, store: &mut [u8], name: &[u8; 32], len: usize, offset: usize, piece: &[u8]) -> Took {
        // WHY the tests: the piece is the client's. PROOF: one for another picture or out of order would be copied over texels that are not its own, and one past the length would be copied past the room fitted to that length.
        if self.len == 0 || self.name != *name || self.len != len || offset != self.got || piece.len() > self.len - self.got {
            self.drop(store);
            return Took::Refused;
        }
        store[self.got..self.got + piece.len()].copy_from_slice(piece);
        self.got += piece.len();
        if self.got < self.len {
            return Took::More;
        }
        // Whole: held only if its bytes are its name's, so the name in a page's op says what is drawn.
        if crate::picture::name(&store[..self.len]) != self.name {
            self.drop(store);
            return Took::Refused;
        }
        Took::Whole
    }
}

/// A picture `cols` by `rows` with its top left at (`x`, `y`) drawn into `px` (a surface `width` across), one texel a pixel, inside `clip` (x0, y0, x1, y1, half open, itself inside the surface): each pixel takes `under(what is there, colour(its texel))`.
/// `texels` is `cols * rows * TEXEL` bytes (the caller's to have checked).
/// Only the rows and columns the clip lets thru are walked, so a few rows of a tall picture cost those rows.
#[allow(clippy::too_many_arguments)]
pub fn draw<P: Copy>(px: &mut [P], width: usize, clip: (i64, i64, i64, i64), x: i64, y: i64, cols: usize, rows: usize, texels: &[u8], mut colour: impl FnMut(u32) -> P, under: impl Fn(P, P) -> P) {
    // WHY the bounds: the picture is placed by the page and may run past the screen or the redraw's clip. PROOF: outside them the index is another row's pixel or past the buffer.
    let (a, b) = (x.max(clip.0), (x + cols as i64).min(clip.2));
    let (t, u) = (y.max(clip.1), (y + rows as i64).min(clip.3));
    for yy in t..u {
        let (dst, src) = (yy as usize * width, (yy - y) as usize * cols);
        // The last texel's colour kept: a run of one colour (a frame held by one process, a page of zeros) is made into a pixel once.
        let mut last: Option<(u32, P)> = None;
        for xx in a..b {
            let i = (src + (xx - x) as usize) * TEXEL;
            let c = (texels[i] as u32) << 16 | (texels[i + 1] as u32) << 8 | texels[i + 2] as u32;
            let p = match last {
                Some((c0, p)) if c0 == c => p,
                _ => {
                    let p = colour(c);
                    last = Some((c, p));
                    p
                }
            };
            let q = &mut px[dst + xx as usize];
            *q = under(*q, p);
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    /// A picture whose texel (c, r) is the colour c << 8 | r, so each pixel drawn says which texel it came from.
    fn picture(cols: usize, rows: usize) -> Vec<u8> {
        let mut t = Vec::new();
        for r in 0..rows {
            for c in 0..cols {
                t.extend_from_slice(&[0, c as u8, r as u8]);
            }
        }
        t
    }

    /// Front to back in the test's own pixels: what is there stays, an empty pixel (0) takes the texel's.
    fn under(dst: u32, src: u32) -> u32 {
        if dst != 0 { dst } else { src }
    }

    #[test]
    fn one_texel_one_pixel() {
        let (w, h) = (16usize, 12usize);
        let t = picture(5, 4);
        let mut px = std::vec![0u32; w * h];
        draw(&mut px, w, (0, 0, w as i64, h as i64), 3, 2, 5, 4, &t, |c| c | 1 << 24, under);
        for y in 0..h as i64 {
            for x in 0..w as i64 {
                let inside = (3..8).contains(&x) && (2..6).contains(&y);
                let want = if inside { 1 << 24 | ((x - 3) as u32) << 8 | (y - 2) as u32 } else { 0 };
                assert_eq!(px[y as usize * w + x as usize], want, "pixel ({x}, {y})");
            }
        }
    }

    #[test]
    fn cut_by_the_clip_and_the_screen() {
        let (w, h) = (8usize, 8usize);
        let t = picture(20, 20);
        // The picture hangs off every side of the screen; the clip is rows 2 to 5, columns 1 to 7.
        let mut px = std::vec![0u32; w * h];
        let mut made = 0;
        draw(
            &mut px,
            w,
            (1, 2, 7, 5),
            -6,
            -9,
            20,
            20,
            &t,
            |c| {
                made += 1;
                c | 1 << 24
            },
            under,
        );
        for y in 0..h as i64 {
            for x in 0..w as i64 {
                let inside = (1..7).contains(&x) && (2..5).contains(&y);
                let want = if inside { 1 << 24 | ((x + 6) as u32) << 8 | (y + 9) as u32 } else { 0 };
                assert_eq!(px[y as usize * w + x as usize], want, "pixel ({x}, {y})");
            }
        }
        // Only the clip's pixels were walked: three rows of six, each texel its own colour.
        assert_eq!(made, 18);
    }

    #[test]
    fn rows_drawn_apart_are_the_whole() {
        // A ring draws a picture a few rows at a time as they come into view: the same pixels as one draw.
        let (w, h) = (10usize, 30usize);
        let t = picture(7, 23);
        let mut whole = std::vec![0u32; w * h];
        draw(&mut whole, w, (0, 0, w as i64, h as i64), 2, 4, 7, 23, &t, |c| c | 1 << 24, under);
        let mut parts = std::vec![0u32; w * h];
        for (a, b) in [(0, 5), (5, 6), (6, 19), (19, 30)] {
            draw(&mut parts, w, (0, a, w as i64, b), 2, 4, 7, 23, &t, |c| c | 1 << 24, under);
        }
        assert_eq!(whole, parts);
    }

    #[test]
    fn under_what_is_there_and_a_run_made_once() {
        let t = std::vec![9u8; 6 * TEXEL];
        let mut px = std::vec![0u32; 6];
        px[2] = 77;
        let mut made = 0;
        draw(
            &mut px,
            6,
            (0, 0, 6, 1),
            0,
            0,
            6,
            1,
            &t,
            |c| {
                made += 1;
                c
            },
            under,
        );
        assert_eq!(px, [0x090909, 0x090909, 77, 0x090909, 0x090909, 0x090909]);
        assert_eq!(made, 1);
    }

    #[test]
    fn nothing_seen_draws_nothing() {
        let t = picture(4, 4);
        let mut px = std::vec![0u32; 16];
        draw(&mut px, 4, (0, 0, 4, 4), 4, 0, 4, 4, &t, |c| c | 1, under);
        draw(&mut px, 4, (0, 0, 4, 4), 0, -4, 4, 4, &t, |c| c | 1, under);
        draw(&mut px, 4, (2, 2, 2, 2), 0, 0, 4, 4, &t, |c| c | 1, under);
        assert!(px.iter().all(|&p| p == 0));
    }

    #[test]
    fn pieces_in_order_make_it_whole() {
        let t = picture(9, 7);
        let n = name(&t);
        let mut store = std::vec![0u8; t.len() + 5];
        let mut h = Held::NONE;
        assert!(!h.whole(&n));
        assert!(h.begin(&n, t.len()));
        let mut at = 0;
        for piece in t.chunks(50) {
            let last = at + piece.len() == t.len();
            assert_eq!(h.take(&mut store, &n, t.len(), at, piece), if last { Took::Whole } else { Took::More });
            assert_eq!(h.whole(&n), last);
            at += piece.len();
        }
        assert_eq!(&store[..t.len()], &t[..]);
        assert!(!h.whole(&[0; 32]));
        h.drop(&mut store);
        assert!(!h.whole(&n));
        assert!(h.is_empty());
        assert!(store.iter().all(|&b| b == 0));
    }

    #[test]
    fn refused_pieces_let_it_go_and_wipe() {
        let t = picture(8, 8);
        let n = name(&t);
        let mut other = n;
        other[0] ^= 1;
        // Out of order, another picture's, another length, past the end: each refused, the bytes that had come wiped.
        let cases: [(&[u8; 32], usize, usize, usize); 4] = [(&n, t.len(), 60, 10), (&other, t.len(), 50, 10), (&n, t.len() + 1, 50, 10), (&n, t.len(), 50, t.len())];
        for (name, len, offset, piece) in cases {
            let mut store = std::vec![0u8; t.len() * 2];
            let mut h = Held::NONE;
            assert!(h.begin(&n, t.len()));
            assert_eq!(h.take(&mut store, &n, t.len(), 0, &t[..50]), Took::More);
            assert_eq!(h.take(&mut store, name, len, offset, &std::vec![7u8; piece]), Took::Refused);
            assert!(h.is_empty());
            assert!(store.iter().all(|&b| b == 0));
        }
        // With none begun, and of no length.
        let mut store = std::vec![0u8; 16];
        let mut h = Held::NONE;
        assert_eq!(h.take(&mut store, &n, t.len(), 0, &t[..8]), Took::Refused);
        assert!(!h.begin(&n, 0));
        assert_eq!(h.take(&mut store, &n, 0, 0, &[]), Took::Refused);
    }

    #[test]
    fn bytes_that_are_not_the_name_are_refused() {
        let t = picture(4, 4);
        let n = name(&t);
        let mut bad = t.clone();
        bad[5] ^= 1;
        let mut store = std::vec![0u8; t.len()];
        let mut h = Held::NONE;
        assert!(h.begin(&n, t.len()));
        assert_eq!(h.take(&mut store, &n, t.len(), 0, &bad), Took::Refused);
        assert!(!h.whole(&n));
        assert!(store.iter().all(|&b| b == 0));
    }
}
