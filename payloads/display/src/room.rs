//! The room's light as a running estimate, taken at every read of the chip's FIFO (owner, 2026-12-07, the Pro in paper: "I turn off the light, wait 1/10th of a second. no change. Wait 1 second, still no change."; his rule of 2026-12-04: "the newest sample, the next composed frame; nothing animated, no ramps, no timers").
//!
//! Until now ambient.rs summed 2^7 integrations into one estimate and began the sum again at every gain code step: one estimate each 5.6 s at the 23 integrations a second the dark window gives, and none for 9.5 s when the light went off and clear's code stepped twice (the Pro's console, 2026-12-07).
//! Here each channel keeps a level and that level's own variance, and every read moves both: a room that stands still is averaged over some 2^12 integrations, and a room that moved is taken at once, by how far the read stands from the level against the noise a read has.
//! No sum, no timer, no threshold: every weight below is a rational function of the reads, smooth everywhere, so a smooth change of the room is a smooth change of the level.
//!
//! Every channel is kept in one unit whatever its gain code and window (`unit`: ambient.rs `to_gain8` times the window's rate), so a code step changes a read's noise and nothing else.
//! A read is held against the level twice, first as a brightness and then channel by channel, because the two are known very differently: all five channels together give the room's brightness to about 4 % in one read of the Pro's dim room, while its colour (blue at 7 counts, 2 of the FIFO's quanta) is known to a third.
//! The parts, per read (`Room::take`):
//! 0. the read's noise, one integration's variance by channel (`FLOOR`, `SHOT_LOG2`), and that as the reads themselves have shown it where the chip is louder than the model (`loud`);
//! 1. the brightness: the read as one multiple of the level over all channels, each weighed by its noise; the multiple's own variance-weighted mean (gain P / (P + R), which is 1 / n for the n-th read after a step and settles near 2^-12), and its gate: T = (multiple − 1)² over its variance, 1 for noise, and the share g = u / (1 + u), u = (T / 2^5)^8, of the way to the read taken at once, so a light switched (T in the hundreds) is in the level at that read whole, at its brightness with the colour the level had;
//! 2. the channels: what is left, each channel's read against its level, the same mean and a gate on the mean over the channels of e² / (P + R) (`GATE`): a change of colour, or light where the level was nothing;
//! 3. the slower changes: four running means of what the reads left over (`EMA_LOG2`: a quarter, a 16th, a 64th and a 256th a read), each held against the level the same two ways with its own smaller noise. A mean whose brightness stands off the level widens the brightness's variance by that distance squared times its gate, so the reads after it are followed closely for as long as the room keeps moving; a mean whose channels stand off moves the level to it. A change too small for one read to show is so taken once 4, 16, 64 or 256 reads have shown it.
//! 4. the means' memory: when a gate or the mean's own gain moves the level, the slower means go with the move and keep of their own distance only the share the move left: what they held was the room from before it, and they must neither pull the level back nor count the same change again.
//!
//! WHY the gates' high powers and halves (measured in tools/room-check, `steady`): the share a gate takes for noise alone sets the level's memory, since each such share lets a noisy read or mean in. In a still room the channels' gate at the read takes 5e-9 a read on average and the brightness's means 2e-5 and less, and the level stays a mean of over 2^12 integrations; with the means' half at 2^4 the same room sent its white 2.4 times as often.
//! Pure arithmetic on f32 with libm's square root and power, no allocation, nothing of the device: tools/room-check runs this file on the host (a still room, a light switched, a slow dimming, a gain code step).

/// The channels: clear, red, green, blue, wideband (the chip's 0 to 3 and 5).
pub const CH: usize = 5;
/// The gates: the read itself, then the running means.
pub const SCALES: usize = 5;
/// The running means' weights a read, as shifts: 2^-2, 2^-4, 2^-6, 2^-8.
const EMA_LOG2: [u32; SCALES - 1] = [2, 4, 6, 8];
/// A read's noise floor in chip counts squared, one integration: the FIFO's counts are multiples of 4 (docs/SENSORS.md "ferros drives the TMD3719", 2026-12-05), and a level between two of them reads one or the other, a variance of up to (4 / 2)², 2^2.
/// Measured, not only reasoned: the Pro's reads of one or two integrations in a still room (2026-12-07, the pair lines) spread 1.7 to 6 counts squared in green, blue and clear, blue at 7 counts and clear at 31 alike; and the 2026-12-05 captures (/mnt/Harbor/Android/husky/cal-2026-12-05/illuminants.raw, 97000 pair lines, each a read) 1.3 to 6 from 1 count to 150 at codes 3 to 11.
const FLOOR: f32 = (1 << 2) as f32;
/// The part that grows with the count, as photon noise does, at the chip's own gain: count · 2^(code − 14) counts squared, an eighth of the count at code 11 and a 128th at code 7.
/// Fitted to the same reads within their own factor of two (code 11: red at 50 counts 6 to 11 a read, wideband at 32 6 to 8; code 7 at 120 counts under 3): the chip is far quieter than one count a photon, so the count itself is not the variance. None of those captures holds single integrations in a row, hence `loud`.
const SHOT_LOG2: u32 = 14;
/// The level's drift allowance a read, a share of the read's noise: 2^-24, under which the gain would settle near 2^-12; the gates take what moves faster.
const DRIFT_LOG2: u32 = 24;
/// The gates' halves, the T at which half the distance is taken, noise's mean being 1: the channels' (the mean of five), the brightness's at the read and at the running means (one number, whose T runs higher by chance: 2^5 is passed by noise alone about once in 2^26 reads).
const GATE: f32 = (1 << 4) as f32;
const GATE_LEVEL: f32 = (1 << 5) as f32;
const GATE_LEVEL_MEANS: f32 = (1 << 5) as f32;
/// The brightness's soft term, in units of signal over noise squared: 2^-10 (`take`).
const SOFT_LOG2: u32 = 10;
/// The reads `loud` is a mean over: 2^10, a little over a minute.
const LOUD_LOG2: u32 = 10;

/// The estimate's state.
#[derive(Clone, Copy)]
pub struct Room {
    /// The level by channel, in the caller's unit; never under 0: every move is a weighted mean of counts or a multiple that is one.
    pub x: [f32; CH],
    /// The level's variance.
    pub p: [f32; CH],
    /// The running means of the reads (`EMA_LOG2`).
    ema: [[f32; CH]; SCALES - 1],
    /// Each running mean's own variance: a read's share at each read, less what a move of the level took of it.
    var: [[f32; CH]; SCALES - 1],
    /// The brightness's variance, as a share of the level squared.
    pub pl: f32,
    /// The chip's noise as the reads show it, by channel, in the model's variances: 1 where the model holds.
    pub loud: [f32; CH],
    /// False until the first read.
    pub seen: bool,
}

/// What one read did, for the caller's lines.
#[derive(Clone, Copy)]
pub struct Took {
    /// Each gate's T (1 for noise) and the share it took: the channels' (`t`, `gate`) and the brightness's (`tl`, `gatel`).
    pub t: [f32; SCALES],
    pub gate: [f32; SCALES],
    pub tl: [f32; SCALES],
    pub gatel: [f32; SCALES],
    /// One over the integrations behind each channel's level now: the level's variance over one integration's (0 for a level of nothing just taken).
    pub thin: [f32; CH],
}

impl Room {
    pub const fn new() -> Room {
        Room { x: [0.; CH], p: [0.; CH], ema: [[0.; CH]; SCALES - 1], var: [[0.; CH]; SCALES - 1], pl: 0., loud: [1.; CH], seen: false }
    }

    /// One read of the FIFO: each channel's counts summed over its `frames` integrations (more than 0), the gain code they were taken at, and what one count at that code is in the level's unit.
    pub fn take(&mut self, sums: &[f32; CH], frames: f32, codes: &[u8; CH], unit: &[f32; CH]) -> Took {
        let per = 1. / frames;
        let z: [f32; CH] = core::array::from_fn(|c| sums[c] * per * unit[c]);
        // One integration's variance in the level's unit by the model: the floor and the count's share, the count the level's own in this read's counts (the first read's from itself).
        let model: [f32; CH] = core::array::from_fn(|c| {
            let count = if self.seen { self.x[c] / unit[c] } else { sums[c] * per };
            (FLOOR + count * ((1u32 << codes[c]) as f32 * (1. / (1u32 << SHOT_LOG2) as f32))) * unit[c] * unit[c]
        });
        // The same as the reads have shown it (`loud`): (1 + loud⁴)^¼ of the model's, the model's where the chip is as quiet as it or quieter and the measured where it is louder, with no corner between.
        let one: [f32; CH] = core::array::from_fn(|c| {
            let l2 = self.loud[c] * self.loud[c];
            model[c] * libm::sqrtf(libm::sqrtf(1. + l2 * l2))
        });
        let r: [f32; CH] = core::array::from_fn(|c| one[c] * per);
        if !self.seen {
            self.seen = true;
            self.x = z;
            self.p = r;
            self.pl = 0.;
            self.ema = [z; SCALES - 1];
            self.var = [[0.; CH]; SCALES - 1];
            return Took { t: [0.; SCALES], gate: [0.; SCALES], tl: [0.; SCALES], gatel: [0.; SCALES], thin: [per; CH] };
        }
        let (mut t, mut gate, mut tl, mut gatel) = ([0f32; SCALES], [0f32; SCALES], [0f32; SCALES], [0f32; SCALES]);
        // A gate's share for a T over its half: u / (1 + u), u = (T / half)^(2^squarings), written 1 / (1 + 1 / u).
        // WHY that form: a read far from the level (a saturated channel reads G#FF_FFFF, a T of 2.8e12 on the Pro, 2026-12-08) squares u past f32's top to infinity, and infinity / (1 + infinity) is no number, which every level then was for good; 1 / (1 + 1 / infinity) is 1, the share such a read takes, and at u = 0 it is 1 / infinity, 0. The same function, with nothing limited.
        let share = |t: f32, half: f32, squarings: u32| {
            let mut u = t * (1. / half);
            for _ in 0..squarings {
                u *= u;
            }
            1. / (1. + 1. / u)
        };
        let drift = 1. / (1u32 << DRIFT_LOG2) as f32;
        let soft = 1. / (1u32 << SOFT_LOG2) as f32;
        // The gates, the read itself first and then each running mean, the quickest first; `v` is what stands against the level and `var` its noise.
        for j in 0..SCALES {
            let (v, var): ([f32; CH], [f32; CH]) = if j == 0 { (z, r) } else { (self.ema[j - 1], self.var[j - 1]) };
            let was = self.x;
            // The level's own drift allowance, at the read.
            if j == 0 {
                for c in 0..CH {
                    self.p[c] += r[c] * drift;
                }
            }
            // The brightness: `v` as a multiple of the level over all channels, each weighed by its noise; d is the square of the level's signal over that noise, and 1 / d the multiple's variance.
            let w: [f32; CH] = core::array::from_fn(|c| 1. / (var[c] + self.p[c]));
            let d = (0..CH).map(|c| self.x[c] * self.x[c] * w[c]).sum::<f32>();
            let n = (0..CH).map(|c| self.x[c] * v[c] * w[c]).sum::<f32>();
            // WHY the soft term: a level of nothing (a dark room read as zeros) has no multiple; with it the multiple is 1 there, its variance 2^10, and the channels' own gate below takes the light when it comes.
            let (l, vl) = ((n - d) / (d + soft), 1. / (d + soft));
            let pl = if j == 0 { self.pl + vl * drift } else { self.pl };
            tl[j] = l * l / (pl + vl);
            let g = if j == 0 { share(tl[j], GATE_LEVEL, 3) } else { share(tl[j], GATE_LEVEL_MEANS, 2) };
            gatel[j] = g;
            // The read's own update is the variance-weighted mean (k) and its gate.
            let k = if j == 0 { pl / (pl + vl) } else { 0. };
            let took_l = if j == 0 { k + g * (1. - k) } else { 0. };
            let f = 1. + took_l * l;
            for c in 0..CH {
                self.x[c] *= f;
                self.p[c] *= f * f;
            }
            // The brightness's variance after. At the read: the mean's, and where the gate took the multiple, the multiple's own as a share of the new level (1 where the new level is nothing). At a running mean: wider by its distance squared, by its gate, and the level itself not moved, so the reads to come are followed by that much.
            self.pl = if j == 0 { (1. - g) * (1. - k) * pl + g * vl / (f * f + vl) } else { pl + g * l * l };
            // The channels each: `v` against the level, T the mean of e² over its variance, 1 for noise.
            let e: [f32; CH] = core::array::from_fn(|c| v[c] - self.x[c]);
            let q: [f32; CH] = core::array::from_fn(|c| e[c] * e[c] / (var[c] + self.p[c]));
            t[j] = q.iter().sum::<f32>() * (1. / CH as f32);
            let g = share(t[j], GATE, 3);
            gate[j] = g;
            let mut took = [0f32; CH];
            for c in 0..CH {
                let k = if j == 0 { self.p[c] / (self.p[c] + var[c]) } else { 0. };
                took[c] = k + g * (1. - k);
                self.x[c] += took[c] * e[c];
                self.p[c] = (1. - g) * (1. - k) * self.p[c] + g * var[c];
            }
            // The running means slower than this gate go with the level's move, and keep of their own distance from it only the share the move left: what they held was the room from before it.
            for i in j..SCALES - 1 {
                for c in 0..CH {
                    let keep = (1. - took_l) * (1. - took[c]);
                    self.ema[i][c] = self.x[c] + keep * (self.ema[i][c] - was[c]);
                    self.var[i][c] *= keep * keep;
                }
            }
            if j == 0 {
                // The chip's noise against the model's, by channel, from the reads no gate took: a mean over about 2^10 reads of e² over the model's variance for it.
                let calm = (1. - gatel[0]) * (1. - gate[0]) * (1. / (1u32 << LOUD_LOG2) as f32);
                for c in 0..CH {
                    let seen = e[c] * e[c] / (self.p[c] + model[c] * per);
                    self.loud[c] += calm * (seen - self.loud[c]);
                }
                // The running means take the read.
                for (i, &s) in EMA_LOG2.iter().enumerate() {
                    let a = 1. / (1u32 << s) as f32;
                    for c in 0..CH {
                        self.ema[i][c] += a * (z[c] - self.ema[i][c]);
                        self.var[i][c] = (1. - a) * (1. - a) * self.var[i][c] + a * a * r[c];
                    }
                }
            }
        }
        Took { t, gate, tl, gatel, thin: core::array::from_fn(|c| self.p[c] / one[c]) }
    }
}

/// The panel's codes at a channel's top: 2^10.
const CODES_LOG2: u32 = 10;

/// Whether the room's white moved by a whole code of the panel's 2^10 since the one held: `new` and `held` are the white's light by working channel (its luminance times the illuminant's gain).
/// WHY a test and not every estimate: a present set owes every phase the whole screen (GPU-COMPOSE.md 6.13, a full publish 5.5 to 5.8 ms of the GPU), and an estimate lands at every read of the FIFO, some 15 a second.
/// PROOF that nothing visible is held back: the panel's light is its code to the power γ, and the present scales a working channel's light by this ratio, so a pixel at code c of one working channel moves to c · ratio^(1/γ); c is at most 2^10, so with every ratio inside ((1 − 2^-10)^γ, (1 + 2^-10)^γ) no such pixel moves by a whole code, the white and every grey among them. (A pixel the ODT mixes to near nothing on a primary can move more codes there for less light than one code at the top.)
/// The decision is by the output alone, never by time; the held white is the last one sent, so the white on the glass is never a code from the estimate.
/// A ratio that is no number compares as not moved, so an estimate that is no number is never sent.
pub fn code_moved(new: &[f32; 3], held: &[f32; 3], gamma: f32) -> bool {
    let step = 1. / (1u32 << CODES_LOG2) as f32;
    let (lo, hi) = (libm::powf(1. - step, gamma), libm::powf(1. + step, gamma));
    (0..3).any(|k| {
        let ratio = new[k] / held[k];
        ratio <= lo || ratio >= hi
    })
}
