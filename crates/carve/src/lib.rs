//! Regions of addresses carved as they are asked for, in place of slots of a fixed count and size (owner, 2026-12-09: "sixteen and hard divisions when my thermometer puck needs 3kb of memory"; 2026-12-29: "Need to make slots. fixed sizes is a no go").
//!
//! A region is a run of whole frames' addresses in one window. This crate decides only where each run lies; the kernel maps frames there.
//! The unit is a frame (2 MiB on the device), and nothing here knows its size.
//!
//! # The layout
//! The window is cut into classes. Class k holds places of 2^k frames each, side by side, so a place of a class never breaks another's run: there is no fragmentation inside a class.
//! A region holding `h` frames lies in the class whose place is the least power of two that holds `h`, and it moves only at its holder's own call:
//! - up, when it asks for more than its place holds (the least class that holds the ask);
//! - down, when it asks for a quarter of its place or less (again the least class that holds the ask).
//! Between a quarter and the whole of its place it stays where it is, so a region whose size wavers about a power of two does not move at each call.
//! A region holding no frame has no place at all: addresses are spent only on frames held.
//!
//! # Why the window never runs out before the frame pool (the proof)
//! Let `P` be the frames of the pool. Every region with a place in class k holds more than 2^k / 4 frames: it entered the class holding more than half its place, and it leaves when it holds a quarter or less.
//! (Class 0 and class 1: a region with a place holds at least one frame.)
//! The frames regions hold are frames of the pool, each held by one region, so the regions of class k together hold at most `P` frames, and there are fewer than `4P / 2^k` of them (at most `P` in classes 0 and 1).
//! Class k is therefore given `4P / 2^k` places (`P` in classes 0 and 1), which is `4P` frames of addresses a class (`P` and `2P` for the first two), and a place is always free for a region whose frames the pool could give.
//! The classes run to the least power of two that holds `P`, since no region holds more than the pool.
//! So the window is under `4P * (log2(P) + 2)` frames of addresses, reckoned from the device's own pool at boot and from no constant: for a pool of 6144 frames of 2 MiB (12 GiB, about husky's), 14 classes and 319488 frames of addresses (each class begun on a multiple of its own place), 624 GiB of the kernel's 256 TiB (48-bit addresses since docs/NO-CEILINGS.md step 2).
//! `carve` and `resize` therefore refuse nothing: the only refusal is the frame pool's, before either is called. A full class is this file's own mistake or a caller holding frames the pool did not give, and panics.

#![no_std]

extern crate alloc;

use alloc::vec::Vec;

/// Where a region lies: its class (a place of 2^class frames) and which place of the class.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Place {
    pub class: u8,
    pub index: u32,
}

/// One class's places: those given back, and the first never given.
struct Class {
    free: Vec<u32>,
    next: u32,
}

/// The window's layout for one frame pool, and which places are taken.
pub struct Carver {
    /// The frames of the pool the regions' frames come from (`P`).
    pool: u64,
    classes: Vec<Class>,
}

/// The least class whose place holds `frames` (at least one): the power of two at or above it.
fn class_of(frames: u64) -> u8 {
    frames.next_power_of_two().trailing_zeros() as u8
}

impl Carver {
    /// The layout for a pool of `pool` frames (at least one).
    pub fn new(pool: u64) -> Carver {
        assert!(pool > 0, "a pool of no frames carves nothing");
        let classes = (0..=class_of(pool)).map(|_| Class { free: Vec::new(), next: 0 }).collect();
        Carver { pool, classes }
    }

    /// How many places class `k` has: `4P / 2^k` rounded up, and `P` for classes 0 and 1 (the proof at the top).
    pub fn places(&self, k: u8) -> u64 {
        if k < 2 { self.pool } else { (4 * self.pool).div_ceil(1 << k) }
    }

    /// Class `k`'s first frame in the window: the classes lie one after another, each a whole number of its places, and each begins on a multiple of its own place.
    /// So every place lies at a multiple of its length from the window's start, and a window that itself starts on a multiple of its largest place gives every region a base aligned to its place: what a masked holder's handle needs (a power of two at a base aligned to it).
    /// The gaps this leaves are under one place a class, under twice the pool in all.
    pub fn class_base(&self, k: u8) -> u64 {
        (0..k).fold(0, |base, j| (base + (self.places(j) << j)).next_multiple_of(1 << (j + 1)))
    }

    /// The window's length in frames of addresses.
    pub fn frames(&self) -> u64 {
        let last = self.classes.len() as u8 - 1;
        self.class_base(last) + (self.places(last) << last)
    }

    /// A place's first frame in the window.
    pub fn at(&self, p: Place) -> u64 {
        self.class_base(p.class) + ((p.index as u64) << p.class)
    }

    /// A place's length in frames of addresses.
    pub fn room(p: Place) -> u64 {
        1 << p.class
    }

    fn take(&mut self, k: u8) -> Place {
        let places = self.places(k);
        let c = &mut self.classes[k as usize];
        let index = match c.free.pop() {
            Some(i) => i,
            None => {
                // Never reached while every region's frames are frames of the pool (the proof at the top): fail loud, a bounds check here would hide the caller's or this file's mistake.
                assert!((c.next as u64) < places, "class {k} of the carved window is full: regions hold frames the pool did not give");
                c.next += 1;
                c.next - 1
            }
        };
        Place { class: k, index }
    }

    /// A place for a region that held nothing and now holds `frames` (at least one, at most the pool).
    pub fn carve(&mut self, frames: u64) -> Place {
        assert!(frames > 0 && frames <= self.pool, "a region holds between one frame and the pool");
        self.take(class_of(frames))
    }

    /// A place given back: its region holds no frame any more.
    pub fn give(&mut self, p: Place) {
        self.classes[p.class as usize].free.push(p.index);
    }

    /// The place of a region at `p` once it holds `frames` (at least one): `p` itself while `frames` is more than a quarter of its place and no more than the whole, else a new place of the least class that holds `frames`, `p` then given back.
    /// The caller moves the region's frames to the new place and tells its holder the new address, in the answer to the call that asked.
    pub fn resize(&mut self, p: Place, frames: u64) -> Place {
        assert!(frames > 0 && frames <= self.pool, "a region holds between one frame and the pool");
        let room = Self::room(p);
        if frames <= room && 4 * frames > room {
            return p;
        }
        // Down from class 1 or 0 is not possible: one frame is more than a quarter of two, and of one.
        let q = self.take(class_of(frames));
        self.give(p);
        q
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Husky's pool: the window is under 4P(log2 P + 2) frames of addresses, and the classes do not overlap.
    #[test]
    fn the_window_for_a_pool_is_reckoned_from_the_pool() {
        let c = Carver::new(6144);
        assert_eq!(c.classes.len(), 14);
        assert_eq!(c.frames(), 319488);
        assert!(c.frames() <= 4 * 6144 * 15);
        for k in 0..14u8 {
            // Each class begins past the one before and on a multiple of its own place.
            assert!(c.class_base(k + 1) >= c.class_base(k) + (c.places(k) << k));
            assert_eq!(c.class_base(k) % (1 << k), 0);
        }
        let odd = Carver::new(6143);
        for k in 0..13u8 {
            assert_eq!(odd.class_base(k) % (1 << k), 0);
            assert!(odd.class_base(k + 1) >= odd.class_base(k) + (odd.places(k) << k));
        }
        let small = Carver::new(1);
        assert_eq!((small.classes.len(), small.frames()), (1, 1));
    }

    #[test]
    fn a_region_stays_between_a_quarter_and_the_whole_of_its_place() {
        let mut c = Carver::new(1 << 10);
        let p = c.carve(5);
        assert_eq!(Carver::room(p), 8);
        assert_eq!(c.resize(p, 8), p);
        assert_eq!(c.resize(p, 3), p);
        let up = c.resize(p, 9);
        assert_eq!(Carver::room(up), 16);
        let down = c.resize(up, 4);
        assert_eq!(Carver::room(down), 4);
        // The place given back is the next one given.
        assert_eq!(c.carve(16), up);
    }

    #[test]
    fn places_of_one_class_never_overlap_and_classes_never_meet() {
        let mut c = Carver::new(1 << 8);
        let mut runs: Vec<(u64, u64)> = Vec::new();
        for frames in [1u64, 1, 2, 3, 4, 5, 8, 9, 16, 31, 64, 100] {
            let p = c.carve(frames);
            assert!(Carver::room(p) >= frames);
            runs.push((c.at(p), c.at(p) + Carver::room(p)));
        }
        runs.sort();
        assert!(runs.windows(2).all(|w| w[0].1 <= w[1].0));
        assert!(runs.last().unwrap().1 <= c.frames());
    }

    /// The proof's worst case in each class: as many regions as the pool could back, each holding the fewest frames a region of that class may, all find a place.
    #[test]
    fn every_region_the_pool_could_back_finds_a_place() {
        let pool = 1u64 << 9;
        for k in 0..=9u8 {
            let mut c = Carver::new(pool);
            // The fewest frames a region of class k holds while it stays: one more than a quarter of its place (one frame in classes 0 and 1).
            let least = if k < 2 { 1 } else { (1u64 << k) / 4 + 1 };
            let most = pool / least;
            // Each enters holding more than half (or the whole, for the first classes), then shrinks to the least without moving.
            let enter = if k == 0 { 1 } else { (1u64 << k) / 2 + 1 };
            for _ in 0..most {
                let p = c.carve(enter);
                assert_eq!(p.class, k);
                assert_eq!(c.resize(p, least), p);
            }
        }
    }

    #[test]
    #[should_panic(expected = "is full")]
    fn frames_the_pool_did_not_give_are_caught() {
        let mut c = Carver::new(4);
        for _ in 0..5 {
            c.carve(1);
        }
    }
}
