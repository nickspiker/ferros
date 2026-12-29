//! The forms a puck's square is named by, once squares are carved as they are asked for (docs/PUCK-LAYERS.md; owner, 2026-12-29: "Need to make slots. fixed sizes is a no go").
//!
//! A square has no slot number and no generation.
//! Its name is `id`, a count the kernel never uses again: one value says "this square, this life", and a relaunched puck's square is a new id.
//! Its place is `at`, a byte offset from the base of the squares' window, always a whole number of frames (`FRAME`).
//! A square keeps its id when the kernel moves it to another place (it grew past its place, or shrank to a quarter of it): its bytes stay, `at` changes, and `resizes` counts the change as it counts every change of its frames.
//! The window's base and size are the target's, read from the list's head; in a GPU view a square lies at `GPU_BASE + at`.
//!
//! A writer appends to a `Vec` and needs the `alloc` feature (the kernel and the GPU service); a reader borrows the message and needs nothing, so a payload with no allocator links it.
//! Every form is little endian and has no fixed count of squares in it: a list is as long as the squares that live.
//! A reader checks the whole message before it gives anything out, and a message cut short or with bytes left over is refused whole.
#![no_std]
#[cfg(any(feature = "alloc", test))]
extern crate alloc;
#[cfg(any(feature = "alloc", test))]
use alloc::vec::Vec;

/// A frame of the pool, the unit a square's memory comes in.
pub const FRAME: u64 = 1 << 21;
/// Where the squares' window starts in a GPU view: above the GPU service's own addresses (payloads/gpu serve.rs `CALL_VA` at 2^39 and `KDESC_VA` at 2^40), with 2^47 less 2^42 bytes above it.
pub const GPU_BASE: u64 = 1 << 42;
/// The id of no square: a stamp carries it for a caller that holds none.
pub const NONE: u64 = 0;

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

/// The square's part of the kernel's stamp ahead of a call on the `puck` endpoint, after the caller's kist identity: `[id u64][resizes u32][held u64]`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Held {
    /// The caller's square, `NONE` when it holds none.
    pub id: u64,
    /// How many times its frames or its place changed, wrapping: a count, compared by difference.
    pub resizes: u32,
    /// The bytes it holds past its porch.
    pub bytes: u64,
}

impl Held {
    pub const BYTES: usize = 20;

    #[cfg(any(feature = "alloc", test))]
    pub fn write(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.id.to_le_bytes());
        out.extend_from_slice(&self.resizes.to_le_bytes());
        out.extend_from_slice(&self.bytes.to_le_bytes());
    }

    /// The stamp's square part off the front of `m`, and what follows it.
    pub fn read(m: &[u8]) -> Option<(Held, &[u8])> {
        // WHY the length check: `m` is a message, and one shorter than the form holds no square part.
        if m.len() < Self::BYTES {
            return None;
        }
        Some((Held { id: u64_at(m, 0), resizes: u32_at(m, 8), bytes: u64_at(m, 12) }, &m[Self::BYTES..]))
    }
}

/// One square in the kernel's list (`List`): `[id u64][at u64][frames u32][resizes u32][developer 32][option 32]`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Square {
    pub id: u64,
    /// Its place: bytes from the window's base, a multiple of `FRAME`.
    pub at: u64,
    /// The frames it holds from its place's start.
    pub frames: u32,
    pub resizes: u32,
    /// Its holder's kist identity as the gate found it at launch (the puck stamp's): the developer's Ed25519 key and the option; zeros for a holder that is no kist.
    pub developer: [u8; 32],
    pub option: [u8; 32],
}

impl Square {
    pub const BYTES: usize = 88;

    #[cfg(any(feature = "alloc", test))]
    fn write(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.id.to_le_bytes());
        out.extend_from_slice(&self.at.to_le_bytes());
        out.extend_from_slice(&self.frames.to_le_bytes());
        out.extend_from_slice(&self.resizes.to_le_bytes());
        out.extend_from_slice(&self.developer);
        out.extend_from_slice(&self.option);
    }

    fn read(b: &[u8]) -> Square {
        Square { id: u64_at(b, 0), at: u64_at(b, 8), frames: u32_at(b, 16), resizes: u32_at(b, 20), developer: b[24..56].try_into().unwrap(), option: b[56..88].try_into().unwrap() }
    }
}

/// The squares that live, as the kernel answers the display's read of them: `[base u64][bytes u64][changes u64][n u32][n × Square]`.
/// `base` and `bytes` are the squares' window in the reader's own addresses; `changes` is the count the bell carries (`BELL_PUCKS` says the set changed, this says which set this is).
#[derive(Clone, Copy, Debug)]
pub struct List<'a> {
    pub base: u64,
    pub bytes: u64,
    pub changes: u64,
    squares: &'a [u8],
}

impl<'a> List<'a> {
    pub const HEAD: usize = 28;

    #[cfg(any(feature = "alloc", test))]
    pub fn write(base: u64, bytes: u64, changes: u64, squares: &[Square], out: &mut Vec<u8>) {
        out.extend_from_slice(&base.to_le_bytes());
        out.extend_from_slice(&bytes.to_le_bytes());
        out.extend_from_slice(&changes.to_le_bytes());
        out.extend_from_slice(&(squares.len() as u32).to_le_bytes());
        for s in squares {
            s.write(out);
        }
    }

    /// The whole of `m` as a list, or None: cut short, bytes left over, an id of `NONE` or one named twice, a place off the frame grid or past the window.
    pub fn read(m: &'a [u8]) -> Option<List<'a>> {
        // WHY every check: the bytes come over a call, and a list is taken whole or not at all.
        if m.len() < Self::HEAD {
            return None;
        }
        let n = u32_at(m, 24) as usize;
        if (m.len() - Self::HEAD) % Square::BYTES != 0 || (m.len() - Self::HEAD) / Square::BYTES != n {
            return None;
        }
        let l = List { base: u64_at(m, 0), bytes: u64_at(m, 8), changes: u64_at(m, 16), squares: &m[Self::HEAD..] };
        for (i, s) in l.iter().enumerate() {
            let end = (s.frames as u64) * FRAME + s.at;
            if s.id == NONE || s.at % FRAME != 0 || end > l.bytes || l.iter().take(i).any(|o| o.id == s.id) {
                return None;
            }
        }
        Some(l)
    }

    pub fn iter(&self) -> impl Iterator<Item = Square> + 'a {
        self.squares.chunks_exact(Square::BYTES).map(Square::read)
    }

    pub fn find(&self, id: u64) -> Option<Square> {
        self.iter().find(|s| s.id == id)
    }
}

/// The squares the display composes, as its view request names them to the GPU service: `[q u32][q × id u64]`.
#[cfg(any(feature = "alloc", test))]
pub fn wanted_write(ids: &[u64], out: &mut Vec<u8>) {
    out.extend_from_slice(&(ids.len() as u32).to_le_bytes());
    for id in ids {
        out.extend_from_slice(&id.to_le_bytes());
    }
}

/// How many bytes `wanted_write` makes of `q` ids.
pub const fn wanted_bytes(q: usize) -> usize {
    4 + 8 * q
}

/// `wanted_write`'s bytes into `out`, for a writer that has no heap: `out` is `wanted_bytes(ids.len())` long, and a shorter one panics.
pub fn wanted_put(ids: &[u64], out: &mut [u8]) {
    out[..4].copy_from_slice(&(ids.len() as u32).to_le_bytes());
    for (id, o) in ids.iter().zip(out[4..wanted_bytes(ids.len())].chunks_exact_mut(8)) {
        o.copy_from_slice(&id.to_le_bytes());
    }
}

/// The ids off the front of `m`, and what follows them.
pub fn wanted_read(m: &[u8]) -> Option<(impl Iterator<Item = u64> + '_, &[u8])> {
    // WHY the length checks: the count is the caller's word, and the ids it promises must be there.
    if m.len() < 4 {
        return None;
    }
    let q = u32_at(m, 0) as usize;
    if (m.len() - 4) / 8 < q {
        return None;
    }
    Some((m[4..4 + 8 * q].chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())), &m[4 + 8 * q..]))
}

/// One square in a GPU view's stamp: `[id u64][at u64][frames u32][resizes u32]`, its frames' physical addresses after all the heads.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Viewed {
    pub id: u64,
    pub at: u64,
    pub frames: u32,
    pub resizes: u32,
}

impl Viewed {
    pub const BYTES: usize = 24;
    /// Where the GPU reads it.
    pub const fn gpu_va(&self) -> u64 {
        GPU_BASE + self.at
    }
}

/// The squares in the display's GPU view, as the kernel's stamp carries them: `[q u32][q × Viewed][every square's frames in order, u64 each]`.
#[derive(Clone, Copy, Debug)]
pub struct View<'a> {
    heads: &'a [u8],
    frames: &'a [u8],
}

impl<'a> View<'a> {
    /// A view of no squares.
    pub const EMPTY: View<'static> = View { heads: &[], frames: &[] };

    /// `squares` with each one's frames (physical addresses), in the order given.
    #[cfg(any(feature = "alloc", test))]
    pub fn write(squares: &[(Viewed, &[u64])], out: &mut Vec<u8>) {
        out.extend_from_slice(&(squares.len() as u32).to_le_bytes());
        for (v, _) in squares {
            out.extend_from_slice(&v.id.to_le_bytes());
            out.extend_from_slice(&v.at.to_le_bytes());
            out.extend_from_slice(&v.frames.to_le_bytes());
            out.extend_from_slice(&v.resizes.to_le_bytes());
        }
        for (_, f) in squares {
            for a in *f {
                out.extend_from_slice(&a.to_le_bytes());
            }
        }
    }

    /// The view off the front of `m`, and what follows it; None when it is cut short, names `NONE` or an id twice, or a place off the frame grid.
    pub fn read(m: &'a [u8]) -> Option<(View<'a>, &'a [u8])> {
        // WHY every check: the counts size what the service maps, and a view is mapped whole or not at all.
        if m.len() < 4 {
            return None;
        }
        let q = u32_at(m, 0) as usize;
        if (m.len() - 4) / Viewed::BYTES < q {
            return None;
        }
        let heads = &m[4..4 + Viewed::BYTES * q];
        let rest = &m[4 + Viewed::BYTES * q..];
        let mut total = 0usize;
        for (i, h) in heads.chunks_exact(Viewed::BYTES).enumerate() {
            let (id, at) = (u64_at(h, 0), u64_at(h, 8));
            if id == NONE || at % FRAME != 0 || heads.chunks_exact(Viewed::BYTES).take(i).any(|o| u64_at(o, 0) == id) {
                return None;
            }
            total += u32_at(h, 16) as usize;
        }
        if rest.len() / 8 < total {
            return None;
        }
        Some((View { heads, frames: &rest[..8 * total] }, &rest[8 * total..]))
    }

    /// Each square with its frames' physical addresses, in the stamp's order.
    pub fn iter(&self) -> impl Iterator<Item = (Viewed, impl Iterator<Item = u64> + 'a)> + 'a {
        let frames = self.frames;
        let mut at = 0usize;
        self.heads.chunks_exact(Viewed::BYTES).map(move |h| {
            let v = Viewed { id: u64_at(h, 0), at: u64_at(h, 8), frames: u32_at(h, 16), resizes: u32_at(h, 20) };
            let mine = &frames[8 * at..8 * (at + v.frames as usize)];
            at += v.frames as usize;
            (v, mine.chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())))
        })
    }

    /// The heads alone, as a key of what the view maps: the same bytes, the same squares at the same places with the same frame counts.
    pub fn key(&self) -> &'a [u8] {
        self.heads
    }
}

/// One square as the GPU service's tables map it, in its answer to a view: `[id u64][resizes u32][at u64]`, the resize count and the place the tables were made from.
/// The display writes a square's GPU address from this place and no other: it is the one in the tables of the job it is about to send, so it keeps no history of places.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Mapped {
    pub id: u64,
    pub resizes: u32,
    pub at: u64,
}

impl Mapped {
    pub const BYTES: usize = 20;
    /// Where the GPU reads it.
    pub const fn gpu_va(&self) -> u64 {
        GPU_BASE + self.at
    }
}

/// The GPU service's answer to a view, every square its tables now map: `[q u32][q × Mapped]`.
#[cfg(any(feature = "alloc", test))]
pub fn mapped_write(squares: &[Mapped], out: &mut Vec<u8>) {
    out.extend_from_slice(&(squares.len() as u32).to_le_bytes());
    for s in squares {
        out.extend_from_slice(&s.id.to_le_bytes());
        out.extend_from_slice(&s.resizes.to_le_bytes());
        out.extend_from_slice(&s.at.to_le_bytes());
    }
}

/// The answer off the front of `m`, and what follows it.
pub fn mapped_read(m: &[u8]) -> Option<(impl Iterator<Item = Mapped> + '_, &[u8])> {
    // WHY the length checks: the count is the service's word, and the squares it promises must be there.
    if m.len() < 4 {
        return None;
    }
    let q = u32_at(m, 0) as usize;
    if (m.len() - 4) / Mapped::BYTES < q {
        return None;
    }
    Some((m[4..4 + Mapped::BYTES * q].chunks_exact(Mapped::BYTES).map(|c| Mapped { id: u64_at(c, 0), resizes: u32_at(c, 8), at: u64_at(c, 12) }), &m[4 + Mapped::BYTES * q..]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn sq(id: u64, at: u64, frames: u32) -> Square {
        Square { id, at, frames, resizes: 7, developer: [id as u8; 32], option: [3; 32] }
    }

    #[test]
    fn held_round_trip_and_rest() {
        let h = Held { id: 9, resizes: 2, bytes: 4096 };
        let mut b = Vec::new();
        h.write(&mut b);
        b.extend_from_slice(b"rest");
        assert_eq!(Held::read(&b), Some((h, &b"rest"[..])));
        assert_eq!(Held::read(&b[..19]), None);
    }

    #[test]
    fn list_round_trip() {
        let all = [sq(1, 0, 3), sq(2, 8 * FRAME, 1), sq(40, 64 * FRAME, 0)];
        let mut b = Vec::new();
        List::write(1 << 40, 128 * FRAME, 5, &all, &mut b);
        let l = List::read(&b).unwrap();
        assert_eq!((l.base, l.bytes, l.changes), (1 << 40, 128 * FRAME, 5));
        assert_eq!(l.iter().collect::<Vec<_>>(), all);
        assert_eq!(l.find(2), Some(all[1]));
        assert_eq!(l.find(3), None);
        let mut none = Vec::new();
        List::write(0, 0, 0, &[], &mut none);
        assert_eq!(List::read(&none).unwrap().iter().count(), 0);
    }

    #[test]
    fn a_bad_list_is_refused_whole() {
        let write = |s: &[Square]| {
            let mut b = Vec::new();
            List::write(0, 16 * FRAME, 0, s, &mut b);
            b
        };
        let good = write(&[sq(1, 0, 2)]);
        assert!(List::read(&good).is_some());
        assert!(List::read(&good[..good.len() - 1]).is_none());
        let mut long = good.clone();
        long.push(0);
        assert!(List::read(&long).is_none());
        assert!(List::read(&write(&[sq(NONE, 0, 1)])).is_none());
        assert!(List::read(&write(&[sq(1, 0, 1), sq(1, 2 * FRAME, 1)])).is_none());
        assert!(List::read(&write(&[sq(1, 4096, 1)])).is_none());
        assert!(List::read(&write(&[sq(1, 15 * FRAME, 2)])).is_none());
    }

    #[test]
    fn wanted_and_mapped_round_trip() {
        let mut b = Vec::new();
        wanted_write(&[5, 6, 1 << 40], &mut b);
        // The heapless writer makes the same bytes.
        let mut put = vec![0xAAu8; wanted_bytes(3)];
        wanted_put(&[5, 6, 1 << 40], &mut put);
        assert_eq!(put, b);
        b.push(9);
        let (ids, rest) = wanted_read(&b).unwrap();
        assert_eq!(ids.collect::<Vec<_>>(), vec![5, 6, 1 << 40]);
        assert_eq!(rest, &[9]);
        assert!(wanted_read(&b[..10]).is_none());
        let mut m = Vec::new();
        let both = [Mapped { id: 5, resizes: 1, at: 0 }, Mapped { id: 6, resizes: u32::MAX, at: 6 * FRAME }];
        mapped_write(&both, &mut m);
        let (got, rest) = mapped_read(&m).unwrap();
        assert_eq!(got.collect::<Vec<_>>(), both);
        assert_eq!(both[1].gpu_va(), GPU_BASE + 6 * FRAME);
        assert!(rest.is_empty());
        assert!(mapped_read(&m[..m.len() - 1]).is_none());
    }

    #[test]
    fn view_round_trip_and_refusals() {
        let a = Viewed { id: 3, at: 2 * FRAME, frames: 2, resizes: 1 };
        let b = Viewed { id: 4, at: 64 * FRAME, frames: 0, resizes: 0 };
        let c = Viewed { id: 8, at: 0, frames: 1, resizes: 9 };
        let mut m = Vec::new();
        View::write(&[(a, &[10, 11]), (b, &[]), (c, &[12])], &mut m);
        m.extend_from_slice(b"xy");
        let (v, rest) = View::read(&m).unwrap();
        assert_eq!(rest, b"xy");
        let got: Vec<(Viewed, Vec<u64>)> = v.iter().map(|(h, f)| (h, f.collect())).collect();
        assert_eq!(got, vec![(a, vec![10, 11]), (b, vec![]), (c, vec![12])]);
        assert_eq!(a.gpu_va(), GPU_BASE + 2 * FRAME);
        assert_eq!(v.key().len(), 3 * Viewed::BYTES);
        assert!(View::read(&m[..m.len() - 3]).is_none());
        let mut twice = Vec::new();
        View::write(&[(a, &[10, 11]), (a, &[10, 11])], &mut twice);
        assert!(View::read(&twice).is_none());
        let mut off = Vec::new();
        View::write(&[(Viewed { at: 5, ..a }, &[10, 11])], &mut off);
        assert!(View::read(&off).is_none());
        assert_eq!(View::EMPTY.iter().count(), 0);
    }
}
