//! The time anchor: how the kernel publishes Eagle time and how everything reads it, with no division and no syscall on a read (owner, 2026-12-08, on the 128-bit divide every read once made: "that / has to go"; on correcting the clock: "clock drift is real so I'm not opposed to doing a continuous tracking adjustment but not a hard cut. We can get into deails."; to the design: "Deal. Approved!").
//!
//! The read is `remainder + high 64 bits of (((counter - base) << shift) × multiplier)`: a subtraction, a shift, one 64 × 64 multiply's high half and an addition.
//! - `base` is the counter's value at the Eagle epoch at the present rate (a value the counter never had: it is where the present line crosses zero), so the counter less the base is Eagle time in ticks.
//! - `multiplier / 2^(64 - shift)` is the oscillations a counter tick, the true ratio floored; the shift is the bits the ratio has above the binary point.
//! - `remainder` is the oscillations a set or a rate change left over below one tick, so the time at a move is exactly what it was: never more than the ratio rounded up, 12 bits.
//!
//! Floor, never round (owner, 2026-12-08: "I wouldn't round, I'd always floor. that way we are never in the future. It also simplifies a bunch of crap to not round."): the multiplier is the true ratio floored and the product's low half is dropped, so a read is never ahead of exact arithmetic on the same base, remainder and counter.
//!
//! The anchor does not move on a cadence (owner, 2026-12-08: "the anchor moving every 20s is a no-go"): it moves only when the rate changes or the time is set, and a move makes the new anchor from the old one exactly ([`Anchor::set`]: wide arithmetic and a division, in the kernel, rarely), so nothing accumulates and nothing is cut.
//!
//! PROOF of the bound and of the floor's error:
//! - The shift `l` is chosen so the ratio R is below 2^l with a part in 2^8 to spare for steering ([`Rate::nominal`]), so the multiplier, R × 2^(64 - l) floored, is below 2^64.
//! - Eagle time as an i64 of oscillations is below 2^63 (the range of VSF's `e6`, to the year 2175), so the ticks since the epoch, D, are below 2^63 / R. R is at least 2^(l - 1) less the spare, so `D << l` is inside 64 bits until Eagle time is within a part in 2^8 of that range's end (the year 2174 at the worst; on the Pro, where R is 57.8 and l is 6, the shifted ticks would last to 2341 and the i64 ends first).
//! - The multiplier is short of the true R × 2^(64 - l) by less than 1, so the product is short by less than D / 2^(64 - l), under one oscillation, and the dropped half is under one more: a read is less than two oscillations (1.4 picoseconds) behind exact arithmetic, and never ahead.
//! - No cadence is needed for any of it: the bound is the time since 1969, not the time since a move.
//!
//! Three values, one set for the one clock: it never grows, so its size is fixed, 20 bytes.
//! - `AUX`, 32 bits: the remainder in bits 0 to 11, the shift in bits 12 to 16, the generation in bits 17 to 31, odd while the kernel writes the other two values, even and two on when they are whole. All of it 0 before the clock has been read (a generation is never 0).
//! - `BASE` and `MULTIPLIER`, 64 bits each.
//!
//! Why 20 bytes in three places and not a struct of whole words: a grants page is full to its last token (init holds 109, ending at G#FA4, and its arc cannot grow for token pages), so the anchor takes what the page has left, the 12 bytes from G#FA4 to the second preferences block and the 8 the retired wall clock's base held (kernel process.rs `TIME_AUX`, `TIME_MULTIPLIER`, `TIME_BASE`).
//! The remainder's 12 bits hold a ratio up to 2^11, a counter of 694 kHz or faster; the kernel refuses a slower one at boot (`Rate::holds`).
//!
//! The generation is a seqlock, as the mailboxes' is (ferros_mailbox): a reader that finds it odd, or `AUX` changed after its loads, reads again. No lock and no syscall.
//! It is 15 bits and comes round after 2^14 writes: a reader is fooled only if exactly that many land between its two loads of `AUX` with the same remainder, and a write is a rate change, at most one a check, an hour or more apart (1.9 years with one thread stopped between two instructions). A policy that writes more often must look at this again.
//!
//! Steering ([`Steer`]) is the owner's description, 2026-12-08: "My view on the tracking is if we're ahead a second now and we check in an hour or two, random between those of course so we don't spike traffic, then figure out what our adjustment would be to land on that with the second offset linearly expanded to that point, then check and repeat. if we can't check, we adjust it back to what we think is linear."

use core::sync::atomic::{fence, Ordering};

/// Eagle time's oscillations in one second: the hydrogen-1 hyperfine periods (vsf's `OSCILLATIONS_PER_SECOND`, the definition; the kernel checks the two agree at build).
pub const OSCILLATIONS_PER_SECOND: u64 = 1_420_407_826;

/// The three values, as a loader and a storer number them.
pub const AUX: usize = 0;
pub const BASE: usize = 1;
pub const MULTIPLIER: usize = 2;
/// How many values.
pub const VALUES: usize = 3;

const REMAINDER_BITS: u32 = 12;
const SHIFT_AT: u32 = 12;
const SHIFT_BITS: u32 = 5;
const GENERATION_AT: u32 = 17;
const GENERATION_BITS: u32 = 15;

/// How far the rate may be steered from nominal, as a shift: a part in 2^10 either way for the estimate, and as much again for a catch-up (the module's spare of a part in 2^8 holds both).
pub const STEER_BITS: u32 = 10;

/// Oscillations a counter tick, as multiplier / 2^(64 - shift).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rate {
    pub multiplier: u64,
    pub shift: u32,
}

impl Rate {
    /// The nominal rate for a counter of `frequency` ticks a second: the true ratio floored, with the smallest shift that leaves a part in 2^8 above it.
    /// The kernel makes it once; a frequency of 0 is not a counter and divides by zero, loudly.
    pub fn nominal(frequency: u64) -> Rate {
        let spare = OSCILLATIONS_PER_SECOND as u128 + (OSCILLATIONS_PER_SECOND as u128 >> 8);
        // The oscillations are below 2^31, so a shift of 32 is above any ratio of a counter of 1 Hz or faster.
        let mut shift = 0;
        while (frequency as u128) << shift <= spare {
            shift += 1;
        }
        Rate { multiplier: (((OSCILLATIONS_PER_SECOND as u128) << (64 - shift)) / frequency as u128) as u64, shift }
    }

    /// Whether the anchor's fixed fields hold this rate (the module's proof): the remainder's 12 bits take a ratio up to 2^11.
    /// For the kernel at boot, which refuses a counter that fails it: one slower than 694 kHz.
    pub fn holds(self) -> bool {
        self.shift < REMAINDER_BITS
    }

    /// The oscillations `ticks` counter ticks are, floored: the read's arithmetic, one multiply's high half.
    /// `ticks << shift` is inside 64 bits for any Eagle time an i64 holds (the module's proof).
    #[inline(always)]
    pub fn oscillations(self, ticks: u64) -> u64 {
        (((ticks << self.shift) as u128 * self.multiplier as u128) >> 64) as u64
    }
}

/// An anchor: the counter's value at the Eagle epoch at this rate, the oscillations left over, and the rate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Anchor {
    pub base: u64,
    pub remainder: u32,
    pub rate: Rate,
}

impl Anchor {
    /// Eagle time, in oscillations, when the counter reads `now`: the read. Good for any counter value of this boot, before the anchor was made as well as after: the line it describes runs both ways.
    /// WHY the wrapping subtraction: the base is a counter value from before the counter began (the Eagle epoch), kept modulo 2^64, and the difference of two readings of one counter is modular arithmetic by its nature: it is the ticks since the epoch whatever the counter's absolute value.
    #[inline(always)]
    pub fn at(&self, now: u64) -> i64 {
        (self.rate.oscillations(now.wrapping_sub(self.base)) + self.remainder as u64) as i64
    }

    /// The anchor that reads exactly `eagle` (oscillations since the epoch, not negative: the clock is never set before 1969) when the counter reads `now`, running at `rate`.
    /// Wide arithmetic and the one division: a set of the time or a change of rate, in the kernel, never a read.
    pub fn set(eagle: i64, now: u64, rate: Rate) -> Anchor {
        // The whole ticks `eagle` is at this rate, floored: their oscillations are at most `eagle`, and short of it by less than one tick's worth and one, which is the remainder (at most the ratio rounded up: 12 bits, `Rate::holds`).
        let ticks = (((eagle as u128) << (64 - rate.shift)) / rate.multiplier as u128) as u64;
        let remainder = (eagle as u64 - rate.oscillations(ticks)) as u32;
        Anchor { base: now.wrapping_sub(ticks), remainder, rate }
    }

    /// This anchor running at `rate` from the counter's value `now` on: the same time at `now`, exactly, so nothing is cut and time never goes backward across the change.
    pub fn with_rate(&self, now: u64, rate: Rate) -> Anchor {
        Anchor::set(self.at(now), now, rate)
    }

    /// The `AUX` value: the remainder, the shift and `generation` (15 bits).
    pub fn aux(&self, generation: u32) -> u64 {
        (self.remainder | self.rate.shift << SHIFT_AT | (generation & ((1 << GENERATION_BITS) - 1)) << GENERATION_AT) as u64
    }
}

/// The anchor as it stands, each value loaded by `load` (a single aligned load of value `i`: `AUX` 32 bits, `BASE` and `MULTIPLIER` 64), and the counter read with it; None before the clock has been read (`AUX` 0).
/// The seqlock's reader: an odd generation, or an `AUX` that changed while the values were loaded, is read again.
/// `now` reads the counter, after the values and before `AUX` is looked at again.
#[inline(always)]
pub fn read(load: impl Fn(usize) -> u64, now: impl Fn() -> u64) -> Option<(Anchor, u64)> {
    loop {
        let x = load(AUX) as u32;
        if x == 0 {
            return None;
        }
        // `AUX` is seen before any other value is read (the acquire of Boehm's first load).
        fence(Ordering::Acquire);
        if x >> GENERATION_AT & 1 == 0 {
            let a = Anchor { base: load(BASE), remainder: x & ((1 << REMAINDER_BITS) - 1), rate: Rate { multiplier: load(MULTIPLIER), shift: x >> SHIFT_AT & ((1 << SHIFT_BITS) - 1) } };
            let t = now();
            // The values are read before `AUX` is looked at again.
            fence(Ordering::Acquire);
            if load(AUX) as u32 == x {
                return Some((a, t));
            }
        }
        core::hint::spin_loop();
    }
}

/// Eagle time now, in oscillations, from the anchor's values: the whole read. None before the clock has been read.
#[inline(always)]
pub fn now(load: impl Fn(usize) -> u64, counter: impl Fn() -> u64) -> Option<i64> {
    let (a, t) = read(load, counter)?;
    Some(a.at(t))
}

/// The generation an `AUX` value holds.
pub fn generation(aux: u64) -> u32 {
    aux as u32 >> GENERATION_AT
}

/// The generation a write after the one `aux` holds takes: two on, even, never 0 (so `AUX` is 0 only before the clock is read), from 2 for an `aux` of 0; an odd one (a write that never finished) is counted on from, never reused.
pub fn next_generation(aux: u64) -> u32 {
    let g = ((aux as u32 >> GENERATION_AT & !1) + 2) & ((1 << GENERATION_BITS) - 1);
    if g == 0 { 2 } else { g }
}

/// Write an anchor into its values, each stored by `store` (a single aligned store of value `i`: 32 bits for `AUX`, 64 for the others), under the seqlock: the generation odd, the values, the generation `generation` (even).
/// One writer, the kernel.
pub fn write(store: impl Fn(usize, u64), a: &Anchor, generation: u32) {
    store(AUX, a.aux(generation | 1));
    // The odd generation is seen before any other value changes (Boehm's writer).
    fence(Ordering::SeqCst);
    store(BASE, a.base);
    store(MULTIPLIER, a.rate.multiplier);
    fence(Ordering::Release);
    store(AUX, a.aux(generation));
}

/// The families of time sources, grouped as kohi groups entropy's: sources of one family can fail or lie together, so only agreement across families counts (owner, 2026-12-08, to that proposal: "Yup. that's what I had in mind."; his count of the sources: "we have six eggs and I don't think any of them are nunc. Four from space, one from our carrier/SIM and one from a network time server, say an ET stamp from a random cloudflare packet we get.").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    /// The GNSS constellations' own system times, each constellation a source.
    Space,
    /// The carrier's network time, from the modem.
    Carrier,
    /// A server's stamp on an answer that came anyway.
    Network,
    /// The device's own clock chip, the RTC.
    LocalClock,
    /// Another device of the person's fleet.
    Fleet,
}

/// One source's reading at a check: the Eagle time it claims for the check's instant (oscillations) and its bound, how far either side of that the true time may be by the source's own account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reading<'a> {
    pub family: Family,
    pub name: &'a str,
    pub time: i64,
    pub bound: u64,
}

/// What a check's readings come to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Agreement {
    /// Nothing was read.
    None,
    /// One family alone, however many sources of it and however far off the clock they say it is: logged, moving nothing.
    Lone,
    /// Two or more families whose readings do not all overlap: someone is wrong and nothing says who, so nothing is steered.
    Disagree,
    /// Two or more families, every reading's interval overlapping every other's: the reference is the middle of what they share, and its grain half the width of it.
    Agreed { reference: i64, grain: u64 },
}

/// The readings of one check judged: the clock is steered only on `Agreed`.
/// Every reading must share the overlap: one that stands apart makes the check a disagreement, not a vote (which sources may be outvoted is the owner's to say, docs/TIME.md "Open").
pub fn agree(readings: &[Reading]) -> Agreement {
    let Some(first) = readings.first() else { return Agreement::None };
    if readings.iter().all(|r| r.family == first.family) {
        return Agreement::Lone;
    }
    // What every interval shares: from the latest start to the earliest end.
    let low = readings.iter().map(|r| r.time - r.bound as i64).fold(i64::MIN, |a, b| if b > a { b } else { a });
    let high = readings.iter().map(|r| r.time + r.bound as i64).fold(i64::MAX, |a, b| if b < a { b } else { a });
    if low > high {
        return Agreement::Disagree;
    }
    let grain = ((high - low) / 2) as u64;
    Agreement::Agreed { reference: low + grain as i64, grain }
}

/// How fast a held reading's bound widens: a part in 2^14 of the counter time since it was taken.
/// WHY this figure: the reading is carried forward by the device's own counter, whose crystal is specified to some 50 parts in a million at worst; a part in 2^14 is 61, the next power of two above it, so the bound is never narrower than the truth.
pub const DRIFT_BITS: u32 = 14;

impl Family {
    /// Whether the family is a witness of the time. The local clock is not (owner, 2026-12-13: "yes on the ferros writing to the hardware clock, that should be as close as we can get it"): it is the device's own memory of the time, written from the witnesses' agreement, so it is measured and said at a check and never counted in one.
    pub const fn witness(self) -> bool {
        !matches!(self, Family::LocalClock)
    }
}

/// A witness's reading as the kernel holds it between checks: what it claimed, its own bound, and the counter when it was true.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Held<'a> {
    pub family: Family,
    pub name: &'a str,
    pub time: i64,
    pub bound: u64,
    pub tick: u64,
}

impl Held<'_> {
    /// The reading carried to counter `now` at `rate`: the time moved by the counter's own count, the bound widened by a part in 2^`DRIFT_BITS` of it, so an old reading says less and is never dropped for its age.
    pub fn at(&self, now: u64, rate: Rate) -> Reading<'_> {
        let ran = rate.oscillations(now.wrapping_sub(self.tick));
        Reading { family: self.family, name: self.name, time: self.time + ran as i64, bound: self.bound + (ran >> DRIFT_BITS) }
    }
}

/// What a check made of its measurement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The offset is within the reference's grain: not a measurement, so nothing is caught up and the clock runs at the estimate.
    Hold,
    /// The clock runs so that the offset is gone at the next check.
    Slew,
    /// The offset is more than a part in 2^10 of the time to the next check: not slewed, the clock runs at the estimate. Whether to set the time is the person's and the owner's question, not this function's.
    TooLarge,
}

/// The steering (the module's last paragraph, the owner's words): a pure function of what each check measured, kept by the kernel beside the anchor.
/// - **The estimate** is "what we think is linear": the rate that would have held the offset still, learned from two checks, the reference's own elapsed time over the counter's. A reference's reading that moved the offset by no more than its grain since the baseline is not a measurement of drift and the baseline is kept, so a coarse reference learns over a long baseline or not at all. A measured rate further than a part in 2^10 from nominal is no crystal's (the reference jumped): refused, and the baseline begun again.
/// - **The catch-up** is the offset, less the grain it cannot be known within, spread linearly over the ticks to the next check: ahead, the clock runs slower than the estimate; behind, faster.
/// - **The floor on the rate:** an offset over a part in 2^10 of the period is not slewed, so the rate is never below the estimate less a part in 2^10 of it, and the estimate never below nominal less a part in 2^10: always forward, never near zero.
/// - **A missed check** drops the catch-up: the rate is the estimate alone, so a correction is never carried past the point it was made for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Steer {
    pub nominal: Rate,
    /// The estimate's multiplier (the nominal shift).
    pub estimate: u64,
    /// The check the estimate is measured from: the counter, the published time and the offset there.
    baseline: Option<(u64, i64, i64)>,
}

impl Steer {
    /// Nothing learned yet: the estimate is the nominal rate.
    pub const fn new(nominal: Rate) -> Steer {
        Steer { nominal, estimate: nominal.multiplier, baseline: None }
    }

    /// A check at counter `now`: the published time there (oscillations), its `offset` from the reference (published less reference: positive is ahead), the reference's `grain` (oscillations it cannot resolve), and the ticks to the next check, `period` (not 0: an hour or more).
    /// The rate to run at from `now`, and what was made of the measurement. Wide arithmetic and divisions: a check, never a read.
    pub fn check(&mut self, now: u64, published: i64, offset: i64, grain: u64, period: u64) -> (Rate, Verdict) {
        let fraction = 64 - self.nominal.shift;
        match self.baseline {
            None => self.baseline = Some((now, published, offset)),
            Some((then, published_then, offset_then)) => {
                let moved = offset - offset_then;
                // WHY the comparison: a change within the grain is the reference's own step, not the clock's drift (an RTC's reading moves a whole second at a time).
                if moved.unsigned_abs() > grain || grain == 0 {
                    let ticks = now.wrapping_sub(then);
                    // The reference's elapsed time over the counter's: what the published time ran, less how far it pulled ahead.
                    let reference = (published - published_then - moved) as i128;
                    let measured = (reference << fraction) / ticks as i128;
                    let nominal = self.nominal.multiplier as i128;
                    // WHY the bound: the reference is outside the kernel (a clock chip, later a radio or a network), and a rate a part in 2^10 from nominal is a thousand times any crystal's error: the reference jumped, and following it would steer the clock by a lie.
                    if (measured - nominal).abs() <= nominal >> STEER_BITS {
                        self.estimate = measured as u64;
                    }
                    self.baseline = Some((now, published, offset));
                }
            }
        }
        let estimate = Rate { multiplier: self.estimate, shift: self.nominal.shift };
        if offset.unsigned_abs() <= grain {
            return (estimate, Verdict::Hold);
        }
        // The part of the offset that is known: the reading less its grain, toward zero.
        let known = if offset > 0 { offset - grain as i64 } else { offset + grain as i64 };
        // WHY the bound (and the PROOF of the rate's floor): the catch-up is `known` over the period's own oscillations, so held to a part in 2^10 of them the rate stays within a part in 2^10 of the estimate, above zero and inside the multiplier's spare.
        if known.unsigned_abs() > estimate.oscillations(period) >> STEER_BITS {
            return (estimate, Verdict::TooLarge);
        }
        // Ahead: the catch-up rounded up, so the clock is never left ahead at the next check; behind: floored, for the same reason.
        let step = ((known.unsigned_abs() as u128) << fraction) / period as u128;
        let multiplier = if known > 0 { self.estimate - step as u64 - 1 } else { self.estimate + step as u64 };
        (Rate { multiplier, shift: self.nominal.shift }, Verdict::Slew)
    }

    /// The time was set (the anchor moved to the reference whole): the offsets measured before it are of another clock, so the estimate's baseline starts again at the next check. The estimate itself is kept, the crystal being the same one.
    pub fn set(&mut self) {
        self.baseline = None;
    }

    /// The check that was due could not be made: the rate to run at is the estimate alone.
    pub fn missed(&self) -> Rate {
        Rate { multiplier: self.estimate, shift: self.nominal.shift }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;
    use core::sync::atomic::AtomicU64;

    const OPS: i64 = OSCILLATIONS_PER_SECOND as i64;
    /// The Pro's counter (Tensor G3's arch timer, kernel platform.rs), and others a device could have.
    const PRO: u64 = 24_576_000;
    const FREQUENCIES: [u64; 8] = [PRO, 19_200_000, 24_000_000, 26_000_000, 38_400_000, 62_500_000, 1_000_000_000, 1_000_000];
    /// 2026-12-08 00:00:00 UTC in oscillations.
    const TODAY: i64 = 1_810_870_940 * OPS;

    /// The exact oscillations of `ticks` at `frequency`, floored: rational arithmetic in 128 bits, the test's alone.
    fn exact(ticks: u128, frequency: u64) -> u128 {
        ticks * OSCILLATIONS_PER_SECOND as u128 / frequency as u128
    }

    #[test]
    fn the_rate_is_the_ratio_floored() {
        for f in FREQUENCIES {
            let r = Rate::nominal(f);
            assert!(r.holds(), "{f}: {r:?}");
            // Floored: the multiplier is the largest whose rate is not above the true ratio.
            let (ours, want) = (r.multiplier as u128 * f as u128, (OSCILLATIONS_PER_SECOND as u128) << (64 - r.shift));
            assert!(ours <= want && want - ours < f as u128);
        }
        // The Pro: 57.8 oscillations a tick, six bits above the point.
        assert_eq!(Rate::nominal(PRO), Rate { multiplier: (((OSCILLATIONS_PER_SECOND as u128) << 58) / PRO as u128) as u64, shift: 6 });
        // A counter too slow for the remainder's field is refused.
        assert!(!Rate::nominal(500_000).holds());
    }

    #[test]
    fn a_read_is_never_ahead_of_exact_arithmetic_and_under_two_oscillations_behind() {
        for f in FREQUENCIES {
            let r = Rate::nominal(f);
            let mut worst = 0;
            // Ticks since the epoch across the whole of an i64's Eagle time: every power of two and its neighbours up to the year 2175, and a stride thru today's neighbourhood.
            let most = ((1u128 << 63) * f as u128 / OSCILLATIONS_PER_SECOND as u128) as u64;
            let mut check = |ticks: u64| {
                let (got, want) = (r.oscillations(ticks) as u128, exact(ticks as u128, f));
                assert!(got <= want, "{f} Hz, {ticks} ticks: {got} is ahead of {want}");
                assert!(want - got < 2, "{f} Hz, {ticks} ticks: {got} is {} behind {want}", want - got);
                // The shifted ticks never leave 64 bits: the same product from 128-bit ticks.
                assert_eq!(got, ((ticks as u128) << r.shift) * r.multiplier as u128 >> 64);
                worst = worst.max(want - got);
            };
            let mut b = 0;
            while 1u64 << b < most {
                for t in [(1u64 << b) - 1, 1 << b, (1 << b) + 1] {
                    check(t);
                }
                b += 1;
            }
            check(most);
            let today = (TODAY as u128 * f as u128 / OSCILLATIONS_PER_SECOND as u128) as u64;
            for k in 0..100_000u64 {
                check(today + k * 104_729);
                check(most / 100_000 * k);
            }
            assert!(worst <= 1);
        }
    }

    #[test]
    fn a_set_is_exact_and_a_rate_change_cuts_nothing() {
        for f in FREQUENCIES {
            let nominal = Rate::nominal(f);
            let mut counter = 0xFFFF_FFFF_F000_0000u64;
            let mut a = Anchor::set(TODAY + 12_345, counter, nominal);
            assert_eq!(a.at(counter), TODAY + 12_345);
            assert!(a.remainder < 1 << REMAINDER_BITS);
            // Never ahead of exact arithmetic on the same base, remainder and counter, at the true ratio.
            for ahead in [0u64, 1, 2, 1000, f, 3600 * f, 86_400 * f] {
                let ticks = counter.wrapping_add(ahead).wrapping_sub(a.base);
                assert!(a.at(counter.wrapping_add(ahead)) as u128 <= a.remainder as u128 + exact(ticks as u128, f));
            }
            // And against the time it was set to, a second on: within an oscillation of exact (the floor of a sum is under one more than the sum of the floors).
            let second = a.at(counter.wrapping_add(f));
            assert!((second - (TODAY + 12_345 + OPS)).abs() <= 2, "{f}: {second}");
            // Rate changes at uneven distances, across the counter's wrap, faster and slower, with a read just before and just after each: the same time, then on, never back.
            let mut last = a.at(counter);
            for k in 0..4096u64 {
                counter = counter.wrapping_add(f / 3 + k * 7919);
                let before = a.at(counter);
                let step = nominal.multiplier >> (STEER_BITS + 1 + (k % 5) as u32);
                let rate = Rate { multiplier: if k % 2 == 0 { nominal.multiplier - step } else { nominal.multiplier + step }, shift: nominal.shift };
                a = a.with_rate(counter, rate);
                assert_eq!(a.at(counter), before);
                assert!(before >= last);
                assert!(a.at(counter.wrapping_add(1)) >= before);
                assert!(a.remainder < 1 << REMAINDER_BITS);
                last = before;
            }
        }
    }

    #[test]
    fn a_line_made_before_the_anchor_is_stamped_too() {
        // The kernel's log stamps lines from before the clock was read: the anchor's line runs backward as well.
        let a = Anchor::set(TODAY, 5 * PRO, Rate::nominal(PRO));
        assert!((a.at(4 * PRO) - (TODAY - OPS)).abs() <= 2);
        assert!((a.at(0) - (TODAY - 5 * OPS)).abs() <= 2);
    }

    #[test]
    fn the_aux_value() {
        let a = Anchor::set(TODAY + 40, 99, Rate::nominal(PRO));
        assert_ne!(a.aux(2), 0);
        assert_eq!(next_generation(0), 2);
        assert_eq!(next_generation(a.aux(2)), 4);
        // A write that never finished (odd) is counted on from, never reused; and the 15 bits come round to 2, never 0.
        assert_eq!(next_generation(a.aux(5)), 6);
        assert_eq!(next_generation(a.aux(0x7FFE)), 2);
    }

    #[test]
    fn the_seqlock_reads_whole_anchors_and_tries_again() {
        let words: [AtomicU64; VALUES] = core::array::from_fn(|_| AtomicU64::new(0));
        let load = |i: usize| words[i].load(Ordering::Relaxed);
        let store = |i: usize, v: u64| words[i].store(v, Ordering::Relaxed);
        // Nothing published: no time.
        assert_eq!(now(load, || 5), None);
        let rate = Rate::nominal(PRO);
        let first = Anchor::set(TODAY, 1000, rate);
        write(store, &first, next_generation(load(AUX)));
        assert_eq!(load(AUX), first.aux(2));
        assert_eq!(read(load, || 1000 + PRO), Some((first, 1000 + PRO)));
        assert_eq!(now(load, || 1000), Some(TODAY));

        // A write lands while the reader holds the first anchor's values (its counter read is where the test steps in): `AUX` moved, so it reads again and returns the second anchor whole, never a mix.
        let second = first.with_rate(1000 + PRO, Rate { multiplier: rate.multiplier - 12_345, shift: rate.shift });
        let calls = Cell::new(0);
        let got = read(load, || {
            calls.set(calls.get() + 1);
            if calls.get() == 1 {
                write(store, &second, next_generation(load(AUX)));
            }
            7
        });
        assert_eq!(got, Some((second, 7)));
        assert_eq!(calls.get(), 2);

        // A write under way (the generation odd) is waited out: the reader's loads see it odd twice, then whole.
        let third = second.with_rate(1000 + 2 * PRO, rate);
        store(AUX, third.aux(5));
        store(BASE, third.base);
        let looks = Cell::new(0);
        let got = read(
            |i| {
                if i == AUX {
                    looks.set(looks.get() + 1);
                    if looks.get() == 3 {
                        store(MULTIPLIER, third.rate.multiplier);
                        store(AUX, third.aux(6));
                    }
                }
                load(i)
            },
            || 9,
        );
        assert_eq!(got, Some((third, 9)));
        assert!(looks.get() >= 4);
    }

    /// A device for the steering's tests: a counter whose true rate is `true_frequency` ticks a second while the kernel believes `PRO`, a reference that is exact, and the anchor steered at each check.
    struct Bench {
        anchor: Anchor,
        steer: Steer,
        counter: u64,
        /// Counter and true time at the start.
        origin: (u64, i64),
        true_frequency: u64,
        last: i64,
    }

    impl Bench {
        fn new(true_frequency: u64, ahead: i64) -> Bench {
            let nominal = Rate::nominal(PRO);
            let counter = 0xFFFF_FFFF_0000_0000u64;
            Bench { anchor: Anchor::set(TODAY + ahead, counter, nominal), steer: Steer::new(nominal), counter, origin: (counter, TODAY), true_frequency, last: TODAY + ahead }
        }
        /// The true time now: exact arithmetic at the counter's true rate.
        fn reference(&self) -> i64 {
            self.origin.1 + exact(self.counter.wrapping_sub(self.origin.0) as u128, self.true_frequency) as i64
        }
        fn offset(&self) -> i64 {
            self.anchor.at(self.counter) - self.reference()
        }
        /// Run `ticks` on, reading on the way: time never goes backward.
        fn run(&mut self, ticks: u64) {
            for _ in 0..64 {
                self.counter = self.counter.wrapping_add(ticks / 64);
                let t = self.anchor.at(self.counter);
                assert!(t >= self.last);
                self.last = t;
            }
        }
        /// A check against the exact reference, then on to the next, `period` ticks ahead.
        fn check(&mut self, grain: u64, period: u64) -> Verdict {
            let (rate, verdict) = self.steer.check(self.counter, self.anchor.at(self.counter), self.offset(), grain, period);
            self.rated(rate);
            self.run(period);
            verdict
        }
        fn rated(&mut self, rate: Rate) {
            let before = self.anchor.at(self.counter);
            self.anchor = self.anchor.with_rate(self.counter, rate);
            assert_eq!(self.anchor.at(self.counter), before);
        }
    }

    /// An hour and a half of the Pro's ticks: a period between the one and two hours a check is drawn from.
    const PERIOD: u64 = 5400 * PRO;

    #[test]
    fn a_second_ahead_lands_at_the_next_check() {
        let mut b = Bench::new(PRO, OPS);
        assert_eq!(b.check(0, PERIOD), Verdict::Slew);
        // Landed, and not ahead: within the arithmetic's grain (the catch-up's multiplier is a whole number, one unit of it over the period).
        let grain = (PERIOD >> (58 - 6)) as i64 + 4;
        assert!(b.offset() <= 0 && b.offset() >= -grain, "{}", b.offset());
        // The next check finds nothing to catch up and learns the rate that held: the clock stays there.
        b.check(0, PERIOD);
        assert!(b.offset().abs() <= 2 * grain, "{}", b.offset());
    }

    #[test]
    fn a_second_behind_lands_at_the_next_check() {
        let mut b = Bench::new(PRO, -OPS);
        assert_eq!(b.check(0, 2 * PERIOD), Verdict::Slew);
        let grain = (2 * PERIOD >> (58 - 6)) as i64 + 4;
        assert!(b.offset() <= 0 && b.offset() >= -grain, "{}", b.offset());
    }

    #[test]
    fn a_missed_check_goes_back_to_the_estimate() {
        let mut b = Bench::new(PRO, OPS);
        let (rate, verdict) = b.steer.check(b.counter, b.anchor.at(b.counter), b.offset(), 0, PERIOD);
        assert_eq!(verdict, Verdict::Slew);
        assert!(rate.multiplier < b.steer.estimate);
        b.rated(rate);
        b.run(PERIOD);
        // The check that was due cannot be made: the catch-up is dropped, and the offset stays where it had got to, however long the next check takes.
        let missed = b.steer.missed();
        assert_eq!(missed, Rate::nominal(PRO));
        b.rated(missed);
        let at = b.offset();
        b.run(8 * PERIOD);
        assert!((b.offset() - at).abs() <= 4);
    }

    #[test]
    fn the_estimate_converges_under_a_constant_drift() {
        // The crystal runs 20 parts in a million fast: 24576000 believed, 24576491.52 true (to the nearest tick).
        let mut b = Bench::new(PRO + 492, 0);
        // The first check has no baseline: the estimate is nominal, and an hour and a half of drift builds up ahead of the reference (a fast counter counts more ticks).
        b.check(0, PERIOD);
        let drifted = b.offset();
        assert!((drifted - 108_000 * OPS / 1_000_000).abs() < OPS / 1000, "{drifted}");
        // The second measures the rate from the two and slews the offset out; from the third on the clock sits on the reference.
        assert_eq!(b.check(0, PERIOD), Verdict::Slew);
        let learned = b.steer.estimate as i128;
        let want = ((OSCILLATIONS_PER_SECOND as u128) << 58) / (PRO + 492) as u128;
        assert!((learned - want as i128).abs() < 1 << 20, "{learned} against {want}");
        for _ in 0..6 {
            b.check(0, PERIOD + (b.counter % PERIOD));
            assert!(b.offset().abs() < 64, "{}", b.offset());
        }
    }

    #[test]
    fn only_two_families_that_agree_steer() {
        let reading = |family, name, time, bound| Reading { family, name, time, bound };
        let (ms, s) = (OSCILLATIONS_PER_SECOND / 1000, OSCILLATIONS_PER_SECOND);
        assert_eq!(agree(&[]), Agreement::None);
        // One family alone moves nothing, however far off it says the clock is and however many sources of it speak.
        let rtc = reading(Family::LocalClock, "rtc", TODAY + 3600 * OPS, s);
        assert_eq!(agree(&[rtc]), Agreement::Lone);
        let (gps, galileo) = (reading(Family::Space, "gps", TODAY, ms), reading(Family::Space, "galileo", TODAY + 10, ms));
        assert_eq!(agree(&[gps, galileo]), Agreement::Lone);
        // Two families that agree: the reference is the middle of what they share, here the tighter reading's own interval.
        let coarse = reading(Family::LocalClock, "rtc", TODAY + OPS / 3, s);
        assert_eq!(agree(&[gps, coarse]), Agreement::Agreed { reference: TODAY, grain: ms });
        let carrier = reading(Family::Carrier, "nitz", TODAY + ms as i64, ms);
        assert_eq!(agree(&[gps, galileo, carrier]), Agreement::Agreed { reference: TODAY + ms as i64 / 2, grain: ms / 2 });
        // Two families that disagree steer nothing, and say so; a third that sides with one does not outvote the other.
        let off = reading(Family::Network, "stamp", TODAY + 5 * OPS, s);
        assert_eq!(agree(&[gps, off]), Agreement::Disagree);
        assert_eq!(agree(&[gps, carrier, off]), Agreement::Disagree);

        // Steered to the overlap: a clock a second ahead of two agreeing families lands inside what they share at the next check.
        let mut b = Bench::new(PRO, OPS);
        let now = b.reference();
        let Agreement::Agreed { reference, grain } = agree(&[reading(Family::Space, "gps", now, ms), reading(Family::Carrier, "nitz", now + 2 * ms as i64, 2 * ms)]) else { panic!() };
        assert_eq!((reference, grain), (now + ms as i64 / 2, ms / 2));
        let (rate, verdict) = b.steer.check(b.counter, b.anchor.at(b.counter), b.anchor.at(b.counter) - reference, grain, PERIOD);
        assert_eq!(verdict, Verdict::Slew);
        b.rated(rate);
        b.run(PERIOD);
        assert!(b.offset() >= 0 && b.offset() <= ms as i64 + 64, "{}", b.offset());
        // A lone family at the next check: the kernel calls nothing but `missed`, and the rate is the estimate.
        assert_eq!(b.steer.missed(), Rate::nominal(PRO));
    }

    #[test]
    fn the_local_clock_is_no_witness_and_a_held_reading_widens_with_its_age() {
        assert!(!Family::LocalClock.witness());
        assert!([Family::Space, Family::Carrier, Family::Network, Family::Fleet].iter().all(|f| f.witness()));
        let rate = Rate::nominal(24_576_000);
        let held = Held { family: Family::Carrier, name: "nitz", time: 1 << 50, bound: OSCILLATIONS_PER_SECOND, tick: 1000 };
        // At its own tick it is the reading as it was taken.
        assert_eq!(held.at(1000, rate), Reading { family: Family::Carrier, name: "nitz", time: 1 << 50, bound: OSCILLATIONS_PER_SECOND });
        // Two hours on: moved by two hours of the counter (never ahead of it, within a tick), wider by a part in 2^14 of them (0.44 s).
        let r = held.at(1000 + 7200 * 24_576_000, rate);
        let ran = (r.time - (1 << 50)) as u64;
        assert!(ran <= 7200 * OSCILLATIONS_PER_SECOND && 7200 * OSCILLATIONS_PER_SECOND - ran < OSCILLATIONS_PER_SECOND / 1000);
        assert_eq!(r.bound, OSCILLATIONS_PER_SECOND + (ran >> DRIFT_BITS));
        // The RTC five minutes behind beside two witnesses that agree: counted, it would stop the agreement; left out, they agree.
        let now = 1i64 << 50;
        let witnesses = [Reading { family: Family::Carrier, name: "nitz", time: now, bound: 2 * OSCILLATIONS_PER_SECOND }, Reading { family: Family::Fleet, name: "cable", time: now + 1000, bound: OSCILLATIONS_PER_SECOND / 10 }];
        let all = [witnesses[0], witnesses[1], Reading { family: Family::LocalClock, name: "rtc", time: now - 306 * OSCILLATIONS_PER_SECOND as i64, bound: OSCILLATIONS_PER_SECOND }];
        assert_eq!(agree(&all), Agreement::Disagree);
        assert!(all.iter().filter(|r| r.family.witness()).eq(witnesses.iter()));
        assert!(matches!(agree(&witnesses), Agreement::Agreed { reference, grain } if (reference - now - 1000).unsigned_abs() <= grain && grain == OSCILLATIONS_PER_SECOND / 10));
    }

    #[test]
    fn a_set_starts_the_estimates_baseline_again_and_keeps_the_estimate() {
        let rate = Rate::nominal(24_576_000);
        let mut s = Steer::new(rate);
        let hour = 3600 * 24_576_000u64;
        let _ = s.check(0, 0, 0, 0, hour);
        let estimate = s.estimate;
        // Five minutes behind: too far to slew.
        let behind = -306 * OSCILLATIONS_PER_SECOND as i64;
        assert_eq!(s.check(hour, 3600 * OSCILLATIONS_PER_SECOND as i64, behind, 0, hour).1, Verdict::TooLarge);
        let learned = s.estimate;
        s.set();
        // The first check after the set measures no drift from offsets taken before it.
        let _ = s.check(2 * hour, 7200 * OSCILLATIONS_PER_SECOND as i64, 0, 0, hour);
        assert_eq!(s.estimate, learned);
        let _ = estimate;
    }

    #[test]
    fn a_coarse_reference_steers_nothing_inside_its_grain() {
        // An RTC's grain is a second: an offset of 0.9 s is not a measurement.
        let mut b = Bench::new(PRO, 9 * OPS / 10);
        assert_eq!(b.check(OSCILLATIONS_PER_SECOND, PERIOD), Verdict::Hold);
        assert_eq!(b.anchor.rate, Rate::nominal(PRO));
        assert_eq!(b.offset(), 9 * OPS / 10);
        // Three seconds ahead: the two it is known to be off are slewed, and it lands inside the grain.
        let mut b = Bench::new(PRO, 3 * OPS);
        assert_eq!(b.check(OSCILLATIONS_PER_SECOND, PERIOD), Verdict::Slew);
        assert!(b.offset() <= OPS && b.offset() > OPS - 64, "{}", b.offset());
    }

    #[test]
    fn too_large_an_offset_is_not_slewed_and_a_jumping_reference_is_not_learned() {
        // A minute ahead with an hour and a half to the next check is over a part in 2^10: left for a set.
        let mut b = Bench::new(PRO, 60 * OPS);
        assert_eq!(b.check(0, PERIOD), Verdict::TooLarge);
        assert_eq!(b.anchor.rate, Rate::nominal(PRO));
        // The reference then jumps a minute the other way: the rate that would explain it is no crystal's, and the estimate stays.
        let jumped = b.offset() - 120 * OPS;
        let (rate, verdict) = b.steer.check(b.counter, b.anchor.at(b.counter), jumped, 0, PERIOD);
        assert_eq!((rate, verdict), (Rate::nominal(PRO), Verdict::TooLarge));
        assert_eq!(b.steer.estimate, Rate::nominal(PRO).multiplier);
        // The slowest rate a slew can ask for is a part in 2^10 under the estimate: far above zero.
        let mut b = Bench::new(PRO, (Rate::nominal(PRO).oscillations(PERIOD) >> STEER_BITS) as i64);
        let (rate, verdict) = b.steer.check(b.counter, b.anchor.at(b.counter), b.offset(), 0, PERIOD);
        assert_eq!(verdict, Verdict::Slew);
        assert!(rate.multiplier > b.steer.estimate - (b.steer.estimate >> (STEER_BITS - 1)));
    }
}
