//! The display's estimate of the room's light on the host: payloads/display/src/room.rs itself, fed counts as the chip gives them, against the sum of 2^7 integrations it replaces.
//! `cargo test --release --manifest-path tools/room-check/Cargo.toml -- --nocapture --test-threads 1` prints each case's numbers.
//!
//! The counts are made as the Pro's console showed them on 2026-12-07 (a still room at 42 to 47 lux, paper): clear 32 counts an integration at code 10, red 56, green 10, blue 7 and wideband 33 at code 11, every count a multiple of 4, one or two integrations a read, 23 integrations a second.
//! A count is the level plus noise of variance 1 + level · 2^(code − 14), rounded to the nearest 4: under room.rs's own model (4 + level · 2^(code − 14)) at every level, as the reads were; the `louder` cases make it two and four times the model's.

#[path = "../../../payloads/display/src/room.rs"]
pub mod room;

#[cfg(test)]
mod tests {
    use super::room::{code_moved, Room, CH};

    /// ambient.rs `TO_VSF`, the LEDs' and the sky's piece (the blend is 0.002 at these rooms' wideband over clear).
    const TO_VSF: [[f32; 5]; 3] = [
        [2.823e-4, -1.482e-4, -6.953e-4, 3.926e-4, -4.7e-6],
        [2.376e-4, -1.871e-4, -5.069e-4, 4.112e-4, 1.41e-5],
        [1.691e-4, -2.036e-4, -5.34e-4, 8.127e-4, 3.26e-5],
    ];
    /// ambient.rs `LUX_PER_E`.
    const LUX_PER_E: f32 = 683. * 106.857;
    /// ambient.rs `GAIN_SHARE`'s codes 10 and 11 (clear, red, green, blue; wideband by clear's), and below code 6 the doubling from code 6.
    fn share(c: usize, code: u8) -> f32 {
        const S: [[f32; 6]; 4] = [
            [4.03185775961208, 2.01192204106987, 1., 0.493194253562113, 0.239671782885746, 0.112454043815857],
            [4.04075479687336, 2.0144040858996, 1., 0.49237577488601, 0.238467073442303, 0.111048021355829],
            [4.0429883978271, 2.01530710821323, 1., 0.491816334907285, 0.237599908234773, 0.110130416835213],
            [4.03971141006614, 2.0141120183188, 1., 0.492338627586782, 0.238519151575129, 0.111121334215689],
        ];
        let c = if c == 4 { 0 } else { c };
        if code >= 6 { S[c][code as usize - 6] } else { S[c][0] * (1u32 << (6 - code)) as f32 }
    }
    /// The dim room of the Pro's console, per integration at code 8, and its codes.
    const DIM: [f32; CH] = [7.6, 6.3, 1.1, 0.8, 4.1];
    const DIM_CODES: [u8; CH] = [10, 11, 11, 11, 11];
    /// A room a hundred times as bright, at the codes the sensors' gain control would hold it at (counts 19 to 47).
    const BRIGHT_CODES: [u8; CH] = [4, 4, 6, 6, 4];
    /// The panel's γ (odt.rs `panel_gamma`, husky).
    const GAMMA: f32 = 2.19;
    /// Integrations a second in the dark window (the Pro, 2026-12-07).
    const RATE: f32 = 23.;

    struct Rng(u64);
    impl Rng {
        fn u(&mut self) -> f64 {
            self.0 = self.0.wrapping_add(0x9E3779B97F4A7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
            ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
        }
        fn gauss(&mut self) -> f64 {
            (-2. * (1. - self.u()).ln()).sqrt() * (2. * std::f64::consts::PI * self.u()).cos()
        }
    }

    /// One integration's count for a level in chip counts at `code`: the level and its noise, `loud` times the generator's variance, to the nearest 4, never under 0.
    fn count(rng: &mut Rng, level: f32, code: u8, loud: f32) -> f32 {
        let var = (1. + level * (1u32 << code) as f32 / (1u32 << 14) as f32) * loud;
        let y = level as f64 + (var as f64).sqrt() * rng.gauss();
        (4. * (y / 4.).round()).max(0.) as f32
    }

    /// A read of `frames` integrations of a room `at8` (per integration at code 8): the sums and the units.
    fn read(rng: &mut Rng, at8: &[f32; CH], codes: &[u8; CH], frames: u32, loud: f32) -> ([f32; CH], [f32; CH]) {
        let unit: [f32; CH] = core::array::from_fn(|c| share(c, codes[c]));
        let mut sums = [0f32; CH];
        for _ in 0..frames {
            for c in 0..CH {
                sums[c] += count(rng, at8[c] / unit[c], codes[c], loud);
            }
        }
        (sums, unit)
    }

    /// The room's VSF RGB at unit luminance and its lux, as ambient.rs makes them from the five channels (no leak, the LEDs' piece).
    fn lux(x: &[f32; CH]) -> ([f32; 3], f32) {
        let rgb: [f32; 3] = core::array::from_fn(|r| (0..5).map(|c| TO_VSF[r][c] * x[c]).sum());
        let y = vsf::colour::convert::vsf_rgb_to_photopic_f32(rgb[0], rgb[1], rgb[2]);
        (rgb.map(|v| v / y), LUX_PER_E * y)
    }
    /// The white by working channel, for `code_moved`: the lux times each gain.
    fn white(x: &[f32; CH]) -> [f32; 3] {
        let (g, l) = lux(x);
        g.map(|v| v * l)
    }

    /// The mean and the spread, summed in f64 (2^19 values of 37 pass f32's 24 bits).
    fn sd(v: &[f32]) -> (f32, f32) {
        let m = v.iter().map(|&x| x as f64).sum::<f64>() / v.len() as f64;
        (m as f32, (v.iter().map(|&x| (x as f64 - m) * (x as f64 - m)).sum::<f64>() / v.len() as f64).sqrt() as f32)
    }

    /// A still room for `reads` reads: the filter's lux at every read after the first 2^10, the 2^7 sums' lux, the filter's sends a second (`code_moved`), and the most the lux stood from its mean.
    fn still(at8: &[f32; CH], codes: &[u8; CH], loud: f32, reads: usize, seed: u64) -> ((f32, f32), (f32, f32), [f32; 2], f32, f32, f32) {
        let mut rng = Rng(seed);
        let mut room = Room::new();
        let (mut ours, mut clear, mut sums_lux, mut sums_clear) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let (mut acc, mut acc_frames) = ([0f32; CH], 0u32);
        let (mut held, mut sent, mut frames_all) = (None::<[f32; 3]>, 0u32, 0u32);
        let mut gates = 0f32;
        for i in 0..reads {
            let frames = 1 + (i as u32 & 1);
            let (sums, unit) = read(&mut rng, at8, codes, frames, loud);
            let took = room.take(&sums, frames as f32, codes, &unit);
            for c in 0..CH {
                acc[c] += sums[c] * unit[c];
            }
            acc_frames += frames;
            if acc_frames >= 1 << 7 {
                let x = acc.map(|v| v / acc_frames as f32);
                sums_lux.push(lux(&x).1);
                sums_clear.push(x[0]);
                acc = [0.; CH];
                acc_frames = 0;
            }
            if i >= 1 << 10 {
                ours.push(lux(&room.x).1);
                clear.push(room.x[0]);
                gates = gates.max(took.gate[0]);
                frames_all += frames;
                let w = white(&room.x);
                if held.is_none_or(|h| code_moved(&w, &h, GAMMA)) {
                    held = Some(w);
                    sent += 1;
                }
            }
        }
        let (m, s) = sd(&ours);
        let worst = ours.iter().map(|v| (v - m).abs()).fold(0., f32::max);
        (
            (m, s),
            sd(&sums_lux),
            [sd(&clear).1 / sd(&clear).0, sd(&sums_clear).1 / sd(&sums_clear).0],
            sent as f32 / (frames_all as f32 / RATE),
            worst / m,
            gates,
        )
    }

    /// (a) A still room: the estimate's spread against the 2^7 sum's, in the dim room of the log and one a hundred times as bright, and with the chip louder than the model.
    /// A channel past its analog range reads G#FF_FFFF (payloads/sensors tmd3719.rs `full_scale`); on the Pro, 2026-12-08 15:50:46, one read stood 2.8e12 of noise's 1 from the level, every level after it was no number, and the room's white never moved again.
    #[test]
    fn a_saturated_read_leaves_numbers() {
        let mut room = Room::new();
        let unit = [1f32; CH];
        for _ in 0..1 << 6 {
            room.take(&[32., 24., 8., 4., 16.], 2., &DIM_CODES, &unit);
        }
        room.take(&[0xFF_FFFF as f32; CH], 1., &DIM_CODES, &unit);
        assert!(room.x.iter().all(|v| v.is_finite()), "the levels after the saturated read: {:?}", room.x);
        for _ in 0..1 << 6 {
            room.take(&[32., 24., 8., 4., 16.], 2., &DIM_CODES, &unit);
        }
        // Within 2 counts, the model's own floor for a read (room.rs `FLOOR`).
        assert!(room.x.iter().zip([16f32, 12., 4., 2., 8.]).all(|(v, w)| (v - w).abs() < 2.), "the levels back in the room: {:?}", room.x);
    }

    #[test]
    fn steady() {
        let bright = DIM.map(|v| v * 100.);
        println!("(a) a still room, 2^19 reads (about 9.5 hours of the dark window):");
        for (name, at8, codes, loud) in [("dim 44 lux", DIM, DIM_CODES, 1.), ("bright 4400 lux", bright, BRIGHT_CODES, 1.), ("dim, twice the variance", DIM, DIM_CODES, 2.), ("dim, four times", DIM, DIM_CODES, 4.)] {
            let ((m, s), (m7, s7), clear, sends, worst, gate) = still(&at8, &codes, loud, 1 << 19, 7);
            println!(
                "  {name}: lux {m:.2}, spread {:.3} % (the 2^7 sum {m7:.2}, {:.3} %); clear's spread {:.3} % (the sum {:.3} %); the worst read stood {:.2} % off; sends {sends:.3} a second; the step gate's most {gate:.4}",
                100. * s / m,
                100. * s7 / m7,
                100. * clear[0],
                100. * clear[1],
                100. * worst
            );
            if loud == 1. {
                assert!(s / m <= s7 / m7, "the estimate is no quieter than the 2^7 sum");
                assert!(clear[0] <= clear[1]);
                assert!(sends < 1., "a still room sends more than a present a second");
            }
        }
    }

    /// (b) A light switched: the room from one level to another between two integrations, one integration a read; the level after 1, 2 and 4 integrations, as the share of the step still to go, the mean and the worst of 2^10 runs.
    #[test]
    fn light_off() {
        let dark = DIM.map(|v| v * (1. / 64.));
        let half = DIM.map(|v| v * 0.5);
        let bright = DIM.map(|v| v * 100.);
        println!("(b) a step between two integrations (the lux's distance from the new room, as a share of the step; mean and worst of 2^10 runs):");
        for (name, from, fc, to, tc) in [
            ("44 lux to dark (a 64th)", DIM, DIM_CODES, dark, DIM_CODES),
            ("dark to 44 lux", dark, DIM_CODES, DIM, DIM_CODES),
            ("44 lux to 22", DIM, DIM_CODES, half, DIM_CODES),
            ("4400 lux to 44, the codes still the bright room's", bright, BRIGHT_CODES, DIM, BRIGHT_CODES),
        ] {
            let (l0, l1) = (lux(&from).1, lux(&to).1);
            let mut left = [[0f32; 2]; 7];
            for run in 0..1u64 << 10 {
                let mut rng = Rng(run * 77 + 1);
                let mut room = Room::new();
                for _ in 0..1 << 10 {
                    let (sums, unit) = read(&mut rng, &from, &fc, 1, 1.);
                    room.take(&sums, 1., &fc, &unit);
                }
                for l in left.iter_mut() {
                    let (sums, unit) = read(&mut rng, &to, &tc, 1, 1.);
                    room.take(&sums, 1., &tc, &unit);
                    let d = ((lux(&room.x).1 - l1) / (l0 - l1)).abs();
                    l[0] += d / (1 << 10) as f32;
                    l[1] = l[1].max(d);
                }
            }
            println!("  {name} ({l0:.1} to {l1:.2} lux):");
            for n in [0usize, 1, 3, 6] {
                println!("    after A#{} integrations ({:.0} ms of them): {:.2} % of the step left, worst {:.2} %", n + 1, (n + 1) as f32 * 1000. / RATE, 100. * left[n][0], 100. * left[n][1]);
            }
            if name.starts_with("44 lux to dark") {
                assert!(left[0][0] < 0.05 && left[3][0] < 0.03, "a switched light is not taken at the first read");
            }
        }
    }

    /// (c) A slow dimming: the room to half over ten seconds, and to an eighth; the lux's lag behind the room and the most the white moved in one read, in the panel's codes, against the room's own move a read.
    #[test]
    fn dimming() {
        println!("(c) a room dimmed smoothly over 10 s (230 integrations, one or two a read; 2^8 runs):");
        for (name, end) in [("to a half", 0.5f32), ("to an eighth", 0.125)] {
            let n = (10. * RATE) as usize;
            let (mut lag, mut lag_sq, mut lag_worst, mut jump, mut jump_sq, mut count, mut after) = (0f32, 0f32, 0f32, 0f32, 0f32, 0u32, 0f32);
            // The room's own move in codes between two reads of two integrations, at its fastest.
            let own = (1 << 10) as f32 * (1. - end.powf(2. / n as f32 / GAMMA));
            for run in 0..1u64 << 8 {
                let mut rng = Rng(run * 131 + 5);
                let mut room = Room::new();
                for i in 0..1usize << 10 {
                    let frames = 1 + (i as u32 & 1);
                    let (sums, unit) = read(&mut rng, &DIM, &DIM_CODES, frames, 1.);
                    room.take(&sums, frames as f32, &DIM_CODES, &unit);
                }
                let (mut done, mut i, mut last) = (0usize, 0u32, lux(&room.x).1);
                while done < n + 46 {
                    let frames = 1 + (i & 1);
                    i += 1;
                    // The room at the read's last integration: an exponential fall, a straight line in stops, then still.
                    done += frames as usize;
                    let f = end.powf((done.min(n)) as f32 / n as f32);
                    let now = DIM.map(|v| v * f);
                    let (sums, unit) = read(&mut rng, &now, &DIM_CODES, frames, 1.);
                    room.take(&sums, frames as f32, &DIM_CODES, &unit);
                    let (l, truth) = (lux(&room.x).1, lux(&now).1);
                    if done <= n {
                        let d = l / truth - 1.;
                        lag += d;
                        lag_sq += d * d;
                        lag_worst = lag_worst.max(d.abs());
                        count += 1;
                        let moved = (1 << 10) as f32 * ((l / last).powf(1. / GAMMA) - 1.);
                        jump = jump.max(moved.abs());
                        jump_sq += moved * moved;
                    } else if done >= n + 44 {
                        after += (l / truth - 1.).abs() / (1 << 8) as f32;
                    }
                    last = l;
                }
            }
            println!(
                "  {name}: the lux stood {:+.2} % from the room on average (rms {:.2} %, worst read {:.2} %); the white's move a read A#{:.1} codes of 2^10 rms, the largest A#{:.1} (the room's own move a read of two integrations A#{:.1}); 2 s after the end {:.2} % off",
                100. * lag / count as f32,
                100. * (lag_sq / count as f32).sqrt(),
                100. * lag_worst,
                (jump_sq / count as f32).sqrt(),
                jump,
                own,
                100. * after / 2.
            );
            assert!((lag / count as f32).abs() < 0.25, "a slow dimming is followed more than a quarter behind");
        }
    }

    /// (d) A gain code step mid-run in a still room: clear from code 10 to 11 and green from 11 to 10; the lux around the step against the lux well before it.
    #[test]
    fn gain_step() {
        let stepped: [u8; CH] = [11, 11, 10, 11, 11];
        let (mut before, mut around) = (Vec::new(), Vec::new());
        let (mut gate, mut worst) = (0f32, 0f32);
        for run in 0..1u64 << 10 {
            let mut rng = Rng(run * 31 + 9);
            let mut room = Room::new();
            for i in 0..(1usize << 11) + 64 {
                let codes = if i < 1 << 11 { DIM_CODES } else { stepped };
                let frames = 1 + (i as u32 & 1);
                let (sums, unit) = read(&mut rng, &DIM, &codes, frames, 1.);
                let took = room.take(&sums, frames as f32, &codes, &unit);
                let l = lux(&room.x).1;
                if i >= (1 << 11) - 64 && i < 1 << 11 {
                    before.push(l);
                } else if i >= 1 << 11 {
                    around.push(l);
                    gate = gate.max(took.gate.iter().fold(0., |a: f32, &g| a.max(g)));
                }
                if i == 1 << 11 {
                    worst = worst.max((l / before[before.len() - 1] - 1.).abs());
                }
            }
        }
        let ((mb, sb), (ma, sa)) = (sd(&before), sd(&around));
        println!("(d) a gain code step in a still room (clear 10 to 11, green 11 to 10; 2^10 runs): the lux over the 64 reads before {mb:.3} (spread {:.3} %), over the 64 after {ma:.3} ({:.3} %); the largest move at the step's own read {:.3} %; the largest gate after it {gate:.5}", 100. * sb / mb, 100. * sa / ma, 100. * worst);
        assert!((ma / mb - 1.).abs() < 0.002 && sa < sb * 1.25, "a gain code step disturbed the estimate");
    }
}
