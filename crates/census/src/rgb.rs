//! A byte as a colour, RRRGGGBB (owner, 2026-12-09: "RRRGGGBB is generally what I assign for bits, then make an image and sample it down so you can literally see the RAM in colour"): its top three bits red, the next three green, its low two blue.
//! A pixel of the RAM image is the mean of each channel over the bytes under it.
//!
//! The sums are taken eight bytes at a time in one 64-bit word, a channel of each byte in its own 8-bit lane: three shifts and masks a word, no table and no branch.

const LOW3: u64 = 0x0707_0707_0707_0707;
const LOW2: u64 = 0x0303_0303_0303_0303;
const EVEN: u64 = 0x00FF_00FF_00FF_00FF;

/// The most words whose lanes may be added before a `fold`: a lane grows by at most 7 a word, and 2^5 words reach 224, under the lane's 255.
pub const RUN: usize = 1 << 5;

/// The three channels of the eight bytes of `w` (red, green, blue), each byte's value in that byte's lane.
#[inline(always)]
pub const fn lanes(w: u64) -> [u64; 3] {
    [(w >> 5) & LOW3, (w >> 2) & LOW3, w & LOW2]
}

/// The sum of a word's eight lanes.
/// Pairs of lanes first, into four 16-bit lanes (each at most 510), then those four by one multiply (their sum, at most 2040, lands in the top 16 bits).
#[inline(always)]
pub const fn fold(x: u64) -> u64 {
    let p = ((x >> 8) & EVEN) + (x & EVEN);
    p.wrapping_mul(0x0001_0001_0001_0001) >> 48
}

/// The channels' sums over some bytes, and how many bytes.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Sum {
    pub ch: [u64; 3],
    pub bytes: u64,
}

impl Sum {
    /// One byte more.
    #[inline(always)]
    pub fn byte(&mut self, b: u8) {
        self.ch[0] += (b >> 5) as u64;
        self.ch[1] += (b >> 2 & 7) as u64;
        self.ch[2] += (b & 3) as u64;
        self.bytes += 1;
    }
    /// The eight bytes of each word more.
    /// The lanes are folded every `RUN` words, before one could carry into the next.
    #[inline(always)]
    pub fn words(&mut self, words: impl Iterator<Item = u64>) {
        let mut acc = [0u64; 3];
        let mut held = 0;
        for w in words {
            let l = lanes(w);
            acc[0] += l[0];
            acc[1] += l[1];
            acc[2] += l[2];
            held += 1;
            if held == RUN {
                self.take(&mut acc, &mut held);
            }
        }
        self.take(&mut acc, &mut held);
    }
    #[inline(always)]
    fn take(&mut self, acc: &mut [u64; 3], held: &mut usize) {
        for c in 0..3 {
            self.ch[c] += fold(acc[c]);
        }
        self.bytes += 8 * *held as u64;
        *acc = [0; 3];
        *held = 0;
    }
    /// Another sum's bytes more.
    pub fn add(&mut self, o: &Sum) {
        for c in 0..3 {
            self.ch[c] += o.ch[c];
        }
        self.bytes += o.bytes;
    }
    /// The mean colour, each channel scaled to 0 to 255 and rounded (red and green from 0 to 7, blue from 0 to 3); black for no bytes.
    /// A channel's sum is at most its top value times the bytes, so each quotient is at most 255: the casts cut nothing.
    pub fn pixel(&self) -> [u8; 3] {
        if self.bytes == 0 {
            return [0; 3];
        }
        let q = |sum: u64, top: u64| ((sum * 255 + top * self.bytes / 2) / (top * self.bytes)) as u8;
        [q(self.ch[0], 7), q(self.ch[1], 7), q(self.ch[2], 3)]
    }
}

/// One byte's colour at full scale, as `Sum::pixel` gives it for that byte alone.
pub fn of_byte(b: u8) -> [u8; 3] {
    let mut s = Sum::default();
    s.byte(b);
    s.pixel()
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    /// A small generator, so the test bytes are the same every run.
    fn bytes(n: usize, mut s: u64) -> Vec<u8> {
        (0..n)
            .map(|_| {
                s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                (s >> 56) as u8
            })
            .collect()
    }

    fn by_bytes(b: &[u8]) -> Sum {
        let mut s = Sum::default();
        b.iter().for_each(|&x| s.byte(x));
        s
    }

    fn by_words(b: &[u8]) -> Sum {
        let mut s = Sum::default();
        s.words(b.chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())));
        s
    }

    #[test]
    fn a_byte_is_rrrgggbb() {
        assert_eq!(of_byte(0), [0, 0, 0]);
        assert_eq!(of_byte(0xFF), [255, 255, 255]);
        assert_eq!(of_byte(0b111_000_00), [255, 0, 0]);
        assert_eq!(of_byte(0b000_111_00), [0, 255, 0]);
        assert_eq!(of_byte(0b000_000_11), [0, 0, 255]);
        assert_eq!(of_byte(0b100_010_01), [146, 73, 85]);
    }

    #[test]
    fn words_sum_as_bytes_do() {
        for n in [0usize, 8, 16, 8 * 31, 8 * 32, 8 * 33, 8 * 1000, 1 << 17] {
            let b = bytes(n, n as u64 + 1);
            assert_eq!(by_words(&b), by_bytes(&b), "A#{n} bytes");
        }
        // The lanes at their fullest: every byte all ones, across several folds.
        let b = std::vec![0xFFu8; 8 * 100];
        assert_eq!(by_words(&b), by_bytes(&b));
        assert_eq!(by_words(&b).pixel(), [255, 255, 255]);
    }

    #[test]
    fn fold_sums_the_lanes() {
        assert_eq!(fold(0), 0);
        assert_eq!(fold(u64::MAX), 8 * 255);
        assert_eq!(fold(0x0102_0304_0506_0708), 36);
    }

    #[test]
    fn a_pixel_is_the_mean() {
        // Half red, half black: red at half scale, rounded.
        let mut b = std::vec![0b111_000_00u8; 512];
        b.extend(std::vec![0u8; 512]);
        assert_eq!(by_words(&b).pixel(), [128, 0, 0]);
        // Sums add: two halves summed apart are the whole.
        let x = bytes(4096, 7);
        let (mut a, c) = (by_words(&x[..1024]), by_words(&x[1024..]));
        a.add(&c);
        assert_eq!(a, by_words(&x));
        assert_eq!(Sum::default().pixel(), [0, 0, 0]);
    }
}
