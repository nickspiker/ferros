//! The emulator (valhall::sim) checked against what the device ran: the Mandelbrot kernel's words, which on the device gave every pixel the CPU's escape count (GPU.md, sum 83000, 1038 pixels at 64), and the same kernel recorded through the SSA layer (gputest's `ssa_test`, 0 of 4096 different on the device).
//! Then what the device has not run yet, checked here first: two loops one after the other in one kernel (the wallpaper's far and near orbits), and a uniform word and an integer add read as values.
#![cfg(all(feature = "sim", feature = "ssa"))]

use valhall::sim::{run, run_marked, Memory};
use valhall::*;

const SIDE_SHIFT: u32 = 6;
const PIXELS: usize = 1 << (2 * SIDE_SHIFT);
const MAX_ITER: u32 = 64;
const OUT: u64 = 0x8000_0000;
const X0: f32 = -2.0;
const Y0: f32 = -1.25;
const STEP: f32 = 0.0390625;

/// gputest's `reference`: the pixel on the CPU in the kernel's order of operations.
fn reference(gid: u32) -> u32 {
    let py = gid >> SIDE_SHIFT;
    let px = gid - (py << SIDE_SHIFT);
    let (cr, ci) = (px as f32 * STEP + X0, py as f32 * STEP + Y0);
    let (mut zx, mut zy, mut k) = (0f32, 0f32, 0u32);
    loop {
        let (x2, y2) = (zx * zx, zy * zy);
        if k == MAX_ITER || !(x2 + y2 <= 4.0) {
            return k;
        }
        zy = (zx + zx) * zy + ci;
        zx = (x2 - y2) + cr;
        k += 1;
    }
}

/// Every pixel through the emulator; the counts read back.
fn counts(words: &[u64], uniforms: &[u64]) -> Vec<u32> {
    let mut mem = Memory { base: OUT, bytes: vec![0xFF; 4 * PIXELS] };
    for g in 0..PIXELS as u32 {
        run(words, uniforms, [g, 0], &mut mem);
    }
    (0..PIXELS).map(|i| mem.read32(OUT + 4 * i as u64)).collect()
}

#[test]
fn the_devices_mandelbrot_words() {
    let mut k = Kernel::<32>::new();
    k.rshift_or_i32(r(13), r(60), u(1).w0(), Byte::B0, Lut::ZERO);
    k.lshift_or_i32(r(12), r(13), u(1).w0(), Byte::B0, Lut::ZERO);
    k.isub_s32(r(12), r(60), r(12));
    k.u32_to_f32(r(12), r(12));
    k.u32_to_f32(r(13), r(13));
    k.mov_i32(r(10), u(3).w0());
    k.fma_f32(r(6), r(12), r(10), u(2).w0());
    k.fma_f32(r(7), r(13), r(10), u(2).w1());
    k.iadd_imm_i32(r(4), Lut::ZERO, 4f32.to_bits());
    k.iadd_imm_i32(r(0), Lut::ZERO, 0);
    k.iadd_imm_i32(r(1), Lut::ZERO, 0);
    k.iadd_imm_i32(r(5), Lut::ZERO, 0).reconverge();
    let top = k.here();
    k.fma_f32(r(8), r(1), r(1), Lut::ZERO.neg());
    k.fma_f32(r(9), r(5), r(5), Lut::ZERO.neg());
    k.fadd_f32(r(10), r(8), r(9));
    k.icmp_or_u32(r(11), Cond::Ne, CmpResult::M1, r(0), u(1).w1(), Lut::ZERO);
    k.fcmp_or_f32(r(12), Cond::Le, CmpResult::M1, r(10), r(4), Lut::ZERO);
    k.lshift_and_i32(r(11), r(11), Lut::ZERO, Byte::B0, r(12));
    k.fadd_f32(r(10), r(1), r(1));
    k.fma_f32(r(5), r(10), r(5), r(7));
    k.fadd_f32(r(10), r(8), r(9).neg());
    k.fadd_f32(r(1), r(10), r(6));
    k.isub_s32(r(0), r(0), r(11));
    k.branchz(r(11), top).reconverge();
    k.shaddx_u64(pair(2), u(0), pair(60), 2);
    k.store_i32(r(0), pair(2), 0, Slot::S0).end();
    let uniforms = [OUT, SIDE_SHIFT as u64 | (MAX_ITER as u64) << 32, X0.to_bits() as u64 | (Y0.to_bits() as u64) << 32, STEP.to_bits() as u64];
    let got = counts(k.finish(), &uniforms);
    // What the device measured (GPU.md "A real kernel"): the sum and the pixels at the cap.
    assert_eq!(got.iter().map(|&c| c as u64).sum::<u64>(), 83000);
    assert_eq!(got.iter().filter(|&&c| c == MAX_ITER).count(), 1038);
    for g in 0..PIXELS as u32 {
        assert_eq!(got[g as usize], reference(g), "pixel {g}");
    }
}

/// The SSA lock: one recording at a time (the recorder is one global).
static RECORDING: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn the_ssa_mandelbrot() {
    use valhall::ssa::{self, F, U};
    let _turn = RECORDING.lock().unwrap_or_else(|e| e.into_inner());
    ssa::begin();
    let g = ssa::gid();
    let py = g >> SIDE_SHIFT;
    let px = g & U::splat((1 << SIDE_SHIFT) - 1);
    let cr = F::from_u32(px) * STEP + X0;
    let ci = F::from_u32(py) * STEP + Y0;
    let z = F::splat(0.);
    let (_, _, kf, _, _, _) = ssa::iterate(
        MAX_ITER,
        (z, z, F::splat(0.), z, z, ssa::M::splat(true)),
        |_, (zx, zy, kf, _, _, _)| {
            let (x2, y2) = (zx * zx, zy * zy);
            let running = !(x2 + y2).gt(F::splat(4.));
            ((zx, zy, kf, x2, y2, running), running)
        },
        |_, (zx, zy, kf, x2, y2, running)| {
            let nzy = (zx + zx) * zy + ci;
            let nzx = (x2 - y2) + cr;
            (F::select(running, nzx, zx), F::select(running, nzy, zy), F::select(running, kf + 1., kf), x2, y2, running)
        },
    );
    ssa::store(0, 2, 0, kf.to_u32());
    let c = ssa::compile();
    let mut uniforms = vec![OUT];
    uniforms.extend_from_slice(&c.consts);
    let got = counts(&c.words, &uniforms);
    // Fast (contracted) as the device ran it: every pixel the CPU's on the device too.
    let wrong = (0..PIXELS as u32).filter(|&g| got[g as usize] != reference(g)).count();
    assert_eq!(wrong, 0);
}

/// Two loops in turn, values carried from the first into the second and out of both, a uniform word and an integer add: per invocation g, the escape count of z² + c from 0 at c = (g/64 − 1.5, b/64 − 0.5) with b uniform 1's low word, and then of the same orbit from that count's z with c halved.
#[test]
fn two_loops_a_uniform_and_an_add() {
    use valhall::ssa::{self, F, M};
    let _turn = RECORDING.lock().unwrap_or_else(|e| e.into_inner());
    let escape = |c: (F, F), z0: (F, F)| {
        let (_, _, k, x, y) = ssa::iterate(
            48,
            (z0.0, z0.1, F::splat(0.), z0.0, z0.1),
            |n, (x, y, _, _, _)| {
                let running: M = F::splat(4.).ge(x * x + y * y);
                ((x, y, n, x, y), running)
            },
            |_, (x, y, k, _, _)| ((x * x - y * y) + c.0, (x * y) * 2. + c.1, k, x, y),
        );
        (k, x, y)
    };
    ssa::begin();
    ssa::reserve(2);
    let g = ssa::gid();
    let b = ssa::uniform(1, 0);
    let gb = g + b;
    let c = (F::from_u32(g) * (1. / 64.) - 1.5, F::from_u32(b) * (1. / 64.) - 0.5);
    let (k0, x0, y0) = escape(c, (F::splat(0.), F::splat(0.)));
    let (k1, _, _) = escape((c.0 * 0.5, c.1 * 0.5), (x0 * 0.5, y0 * 0.5));
    ssa::store(0, 4, 0, k0.to_u32());
    ssa::store(0, 4, 4, k1.to_u32());
    ssa::store(0, 4, 8, gb);
    ssa::store(0, 4, 12, (k0 + k1).to_bits());
    let comp = ssa::compile();
    let bv = 19u32;
    let mut uniforms = vec![OUT, bv as u64 | 0xDEAD_0000_0000_0000];
    uniforms.extend_from_slice(&comp.consts);
    let n = 128u32;
    let mut mem = Memory { base: OUT, bytes: vec![0; 16 * n as usize] };
    for g in 0..n {
        run(&comp.words, &uniforms, [g, 0], &mut mem);
    }
    // The CPU, the same steps (no contraction: the counts are what is compared, and a contracted step moves few if any).
    // The kernel leaves with the head's z: at the escape, or at the last pass (47) before its update.
    let esc = |c: (f32, f32), mut z: (f32, f32)| {
        for k in 0..48u32 {
            if !(4. >= z.0 * z.0 + z.1 * z.1) || k == 47 {
                return (k, z);
            }
            z = ((z.0 * z.0 - z.1 * z.1) + c.0, (z.0 * z.1) * 2. + c.1);
        }
        unreachable!()
    };
    let mut off = 0;
    for g in 0..n {
        let c = (g as f32 * (1. / 64.) - 1.5, bv as f32 * (1. / 64.) - 0.5);
        let (k0, z) = esc(c, (0., 0.));
        let (k1, _) = esc((c.0 * 0.5, c.1 * 0.5), (z.0 * 0.5, z.1 * 0.5));
        let at = OUT + 16 * g as u64;
        let (g0, g1) = (mem.read32(at), mem.read32(at + 4));
        off += (g0 != k0) as u32 + (g1 != k1) as u32;
        assert_eq!(mem.read32(at + 8), g + bv, "g + b at {g}");
        assert_eq!(f32::from_bits(mem.read32(at + 12)), g0 as f32 + g1 as f32, "the sum after both loops at {g}");
    }
    // Contraction may move an escape by a step at the set's edge; most must agree.
    assert!(off <= 4, "{off} of {} counts differ", 2 * n);
}

/// f16 to the nearest even and back: what one f16 operation leaves of an exact result.
fn h16(x: f64) -> f32 {
    f16_to_f32(f32_to_f16(x as f32))
}

/// f16 lanes (pack, a one-instruction narrow read broadcast, broadcast halves, widened halves, fused multiply-add, multiply, max) and the destination clamps folded from max(x, 0) and min(that, 1), against the same steps on the CPU, each rounded to f16 once.
#[test]
fn f16_lanes_and_clamps() {
    use valhall::ssa::{self, F, H};
    let _turn = RECORDING.lock().unwrap_or_else(|e| e.into_inner());
    ssa::begin();
    let g = ssa::gid();
    let x = F::from_u32(g) * (1. / 64.) - 2.;
    let y = F::from_u32(g) * (1. / 128.) - 0.5;
    let h = H::pack(x, y);
    let e = h.mul_add(H::splat2(0.75, -1.25), h.hi());
    let c = e.max(H::splat(0.)).min(H::splat(1.));
    let p = h * h.lo();
    let m = h.max(H::splat_f(x * 0.5));
    for (k, v) in [c.lo_f(), c.hi_f(), p.hi_f(), m.lo_f(), m.hi_f()].into_iter().enumerate() {
        ssa::store(0, 5, 4 * k as i16, v.to_bits());
    }
    let comp = ssa::compile();
    // Both clamps folded into the FMA: no min or max of their own.
    assert!(comp.kinds.iter().all(|k| k.0 != "hmin"), "the clamp to [0, 1] left a min: {:?}", comp.kinds);
    let mut uniforms = vec![OUT];
    uniforms.extend_from_slice(&comp.consts);
    let n = 256u32;
    let mut mem = Memory { base: OUT, bytes: vec![0; 32 * n as usize] };
    for g in 0..n {
        run(&comp.words, &uniforms, [g, 0], &mut mem);
    }
    for g in 0..n {
        let (x, y) = (g as f32 * (1. / 64.) - 2., g as f32 * (1. / 128.) - 0.5);
        let (hx, hy) = (h16(x as f64), h16(y as f64));
        let e = [h16(hx as f64 * 0.75 + hy as f64), h16(hy as f64 * -1.25 + hy as f64)];
        let want = [e[0].clamp(0., 1.), e[1].clamp(0., 1.), h16(hy as f64 * hx as f64), hx.max(h16((x * 0.5) as f64)), hy.max(h16((x * 0.5) as f64))];
        for (k, w) in want.iter().enumerate() {
            let got = f32::from_bits(mem.read32(OUT + 32 * g as u64 + 4 * k as u64));
            assert_eq!(got, *w, "invocation {g}, value {k}");
        }
    }
}

/// A block (`ssa::when`): its values where the mask is set, the others' elsewhere, for a mask that differs within a warp and one that is the same across each; a warp whose invocations all skip it issues fewer instructions than one where any runs it (`run_marked`).
#[test]
fn a_block_runs_only_where_its_mask_is() {
    use valhall::ssa::{self, F, U};
    let _turn = RECORDING.lock().unwrap_or_else(|e| e.into_inner());
    ssa::begin();
    let g = ssa::gid();
    // Odd invocations (within each warp), and whole warps (16 invocations) of every other one.
    let odd = (g & U::splat(1)).ne(U::splat(0));
    let warp = (g & U::splat(16)).ne(U::splat(0));
    let a = ssa::when(odd, F::splat(-1.), || F::from_u32(g) * 3. + 1.);
    let b = ssa::when(warp, (F::splat(-2.), U::splat(7)), || {
        let t = F::from_u32(g).sqrt();
        (t * t + 0.5, g + U::splat(100))
    });
    ssa::store(0, 4, 0, a.to_bits());
    ssa::store(0, 4, 4, b.0.to_bits());
    ssa::store(0, 4, 8, b.1);
    let comp = ssa::compile();
    let mut uniforms = vec![OUT];
    uniforms.extend_from_slice(&comp.consts);
    let n = 64u32;
    let mut mem = Memory { base: OUT, bytes: vec![0; 16 * n as usize] };
    let mut issued = Vec::new();
    for w0 in (0..n).step_by(16) {
        let mut ran = vec![false; comp.words.len()];
        for g in w0..w0 + 16 {
            run_marked(&comp.words, &uniforms, [g, 0], &mut mem, &mut ran);
        }
        issued.push(ran.iter().filter(|&&r| r).count());
    }
    for g in 0..n {
        let at = OUT + 16 * g as u64;
        let a = if g & 1 == 1 { g as f32 * 3. + 1. } else { -1. };
        assert_eq!(f32::from_bits(mem.read32(at)), a, "invocation {g}: the divergent block");
        let (b, c) = if g & 16 != 0 { ((g as f32).sqrt() * (g as f32).sqrt() + 0.5, g + 100) } else { (-2., 7) };
        assert!((f32::from_bits(mem.read32(at + 4)) - b).abs() <= b.abs() * 1e-6, "invocation {g}: the warp's block, {} for {b}", f32::from_bits(mem.read32(at + 4)));
        assert_eq!(mem.read32(at + 8), c, "invocation {g}: the block's integer");
    }
    // Warps 0 and 2 skip the second block, 1 and 3 run it.
    assert!(issued[0] < issued[1] && issued[2] < issued[3], "a skipped block's instructions issued anyway: {issued:?}");
}

/// Params (`ssa::param`): the words do not depend on their values, so a kernel compiled for one run serves another bound with its values (`Compiled::bind`), more of them than the uniform slots hold (the rest patched into immediates); and loads of neighbouring words of one index read from one address.
#[test]
fn params_bind_into_one_kernel() {
    use valhall::ssa::{self, U};
    let _turn = RECORDING.lock().unwrap_or_else(|e| e.into_inner());
    const TABLE: u64 = OUT + (1 << 12);
    let record = |base: u32| {
        ssa::begin();
        ssa::reserve(2);
        let g = ssa::gid();
        // 40 params against 14 uniform slots' 28 words: some must be immediates.
        let mut acc = g;
        for p in 0..40u32 {
            acc = acc + ssa::param(base + p * 3).wrapping_mul(g & U::splat(3));
        }
        // A row of four words of a table at index g & 7, one address for the four.
        let row = (g & U::splat(7)) << 2;
        let t = (0..4u32).fold(U::splat(0), |s, j| s ^ ssa::load(1, row + U::splat(j), 2, 0));
        ssa::store(0, 3, 0, acc);
        ssa::store(0, 3, 4, t);
        ssa::finish()
    };
    let first = record(1000);
    let key = first.key();
    let mut k = first.compile();
    let loads = k.words.iter().filter(|w| (*w >> 48) & 0x1FF == 0x060).count();
    assert_eq!(loads, 4);
    assert!(k.params.iter().any(|p| !p.words.is_empty()), "every param found a uniform word: the patching is not exercised");
    let table: Vec<u32> = (0..32u32).map(|i| i.wrapping_mul(0x9E37_79B1)).collect();
    for base in [1000u32, 77, 123_456] {
        let next = record(base);
        assert_eq!(next.key(), key);
        k.bind(next.params());
        let mut uniforms = vec![OUT, TABLE];
        uniforms.extend_from_slice(&k.consts);
        let n = 64u32;
        let mut bytes = vec![0u8; 1 << 12];
        bytes.extend(table.iter().flat_map(|w| w.to_le_bytes()));
        let mut mem = Memory { base: OUT, bytes };
        for g in 0..n {
            run(&k.words, &uniforms, [g, 0], &mut mem);
        }
        for g in 0..n {
            let want = (0..40u32).fold(g, |a, p| a.wrapping_add((base + p * 3).wrapping_mul(g & 3)));
            assert_eq!(mem.read32(OUT + 8 * g as u64), want, "base {base}, invocation {g}");
            let r = (g & 7) as usize * 4;
            assert_eq!(mem.read32(OUT + 8 * g as u64 + 4), table[r] ^ table[r + 1] ^ table[r + 2] ^ table[r + 3], "base {base}, invocation {g}: the row");
        }
    }
    println!("params: {} words, {loads} loads", k.words.len());
}

/// abs of an f16 half widened to f32, both halves of the word: negative and positive, both zeros, an f16 subnormal, the largest f16, and a lane beside a different one (Mahere's labels, 2026-11-13: |−0.03| widened came out 4.8e-15, the whole 32-bit word read as an f32).
#[test]
fn abs_of_a_widened_half() {
    use valhall::ssa::{self, H};
    let _turn = RECORDING.lock().unwrap_or_else(|e| e.into_inner());
    const TABLE: u64 = OUT + (1 << 12);
    // Each word two f16s, lane 0 low; the subnormals are 2^-20 (G#10) and the smallest, 2^-24 (G#1).
    let halves: [(u16, u16); 8] = [
        (f32_to_f16(-0.03), f32_to_f16(0.03)),
        (f32_to_f16(0.03), f32_to_f16(-0.03)),
        (0x0000, 0x8000),
        (0x8000, 0x0000),
        (0x8010, 0x0010),
        (0x0001, 0x8001),
        (f32_to_f16(-65504.), f32_to_f16(1.5)),
        (f32_to_f16(2.), f32_to_f16(-0.5)),
    ];
    ssa::begin();
    let g = ssa::gid();
    let h = H::from_bits(ssa::load(1, g, 2, 0));
    ssa::store(0, 3, 0, h.lo_f().abs().to_bits());
    ssa::store(0, 3, 4, h.hi_f().abs().to_bits());
    let comp = ssa::compile();
    // Each abs one FMAX.f32 (G#A4, opcode2 3) of the half and its negation: both sources widened from the same half (28:29 and 26:27, H0 = 1, H1 = 2, va_pack.c), the second negated (36), neither abs (39, 37).
    let maxes: Vec<u64> = comp.words.iter().copied().filter(|w| (w >> 48) & 0x1FF == 0x0A4 && (w >> 16) & 0xF == 3).collect();
    assert_eq!(maxes.len(), 2, "{:?}", comp.kinds);
    for w in &maxes {
        let (w0, w1) = ((w >> 28) & 3, (w >> 26) & 3);
        assert!(w0 != 0 && w0 == w1, "an abs's FMAX G#{w:016X}: widens {w0} and {w1}");
        assert_eq!((w >> 36) & 0xF, 1, "an abs's FMAX G#{w:016X}: the negate and abs bits");
    }
    assert_eq!(maxes.iter().map(|w| (w >> 28) & 3).fold(0, |a, b| a | 1 << b), 0b110, "the two lanes' FMAX read H0 and H1");
    let mut uniforms = vec![OUT, TABLE];
    uniforms.extend_from_slice(&comp.consts);
    let mut bytes = vec![0u8; 1 << 12];
    bytes.extend(halves.iter().flat_map(|&(lo, hi)| (lo as u32 | (hi as u32) << 16).to_le_bytes()));
    let mut mem = Memory { base: OUT, bytes };
    for g in 0..halves.len() as u32 {
        run(&comp.words, &uniforms, [g, 0], &mut mem);
    }
    for (g, &(lo, hi)) in halves.iter().enumerate() {
        for (k, half) in [lo, hi].into_iter().enumerate() {
            let want = f16_to_f32(half).abs();
            let got = f32::from_bits(mem.read32(OUT + 8 * g as u64 + 4 * k as u64));
            assert_eq!(got.to_bits(), want.to_bits(), "word {g}, lane {k}: |{}| came out {got}", f16_to_f32(half));
        }
    }
}

/// A negation read thru another keeps what was folded into it first: -(-y) is y, -(h.hi()) is the high half negated in both lanes (read by a v2f16 operation, and widened by an f32 one), and -(-h2) is h2 per lane.
/// Each of these read the negation's source bare before 2026-11-13 (the same fault as the widened abs above).
#[test]
fn negations_keep_their_modifiers() {
    use valhall::ssa::{self, F, H};
    let _turn = RECORDING.lock().unwrap_or_else(|e| e.into_inner());
    const TABLE: u64 = OUT + (1 << 12);
    // Each row: two f32s, then two words of f16 pairs (lane 0 low).
    let rows: [(f32, f32, [f32; 2], [f32; 2]); 4] = [(1.5, 0.25, [0.5, -3.], [2., 0.125]), (-7., 2., [-0.75, 1.25], [-1., 4.]), (0.03, -0.03, [8., 0.0625], [0.5, -0.5]), (100., 1e-3, [-2., -6.], [3., 1.])];
    ssa::begin();
    let g = ssa::gid();
    let x = F::from_bits(ssa::load(1, g, 4, 0));
    let y = F::from_bits(ssa::load(1, g, 4, 4));
    let h = H::from_bits(ssa::load(1, g, 4, 8));
    let h2 = H::from_bits(ssa::load(1, g, 4, 12));
    let a = x + -(-y);
    let b = h * -(h.hi());
    let c = (-(h.hi())).lo_f() + x;
    let d = (-h).hi_f() + x;
    let e = h + -(-h2);
    // A subtraction is an add of a negation: this one read the whole word for the half.
    let f = x - h.lo_f();
    for (k, v) in [a.to_bits(), b.to_bits(), c.to_bits(), d.to_bits(), e.to_bits(), f.to_bits()].into_iter().enumerate() {
        ssa::store(0, 5, 4 * k as i16, v);
    }
    let comp = ssa::compile();
    let mut uniforms = vec![OUT, TABLE];
    uniforms.extend_from_slice(&comp.consts);
    let pair = |l: [f32; 2]| f32_to_f16(l[0]) as u32 | (f32_to_f16(l[1]) as u32) << 16;
    let mut bytes = vec![0u8; 1 << 12];
    bytes.extend(rows.iter().flat_map(|r| [r.0.to_bits(), r.1.to_bits(), pair(r.2), pair(r.3)]).flat_map(|w| w.to_le_bytes()));
    let mut mem = Memory { base: OUT, bytes };
    for g in 0..rows.len() as u32 {
        run(&comp.words, &uniforms, [g, 0], &mut mem);
    }
    let lanes = |w: u32| [f16_to_f32(w as u16), f16_to_f32((w >> 16) as u16)];
    for (g, r) in rows.iter().enumerate() {
        let (x, y) = (r.0, r.1);
        let (hl, h2l) = (lanes(pair(r.2)), lanes(pair(r.3)));
        let at = |k: u64| mem.read32(OUT + 32 * g as u64 + 4 * k);
        assert_eq!(f32::from_bits(at(0)), x + y, "row {g}: x + -(-y)");
        assert_eq!(lanes(at(1)), [h16(hl[0] as f64 * -hl[1] as f64), h16(hl[1] as f64 * -hl[1] as f64)], "row {g}: h * -(h.hi())");
        assert_eq!(f32::from_bits(at(2)), -hl[1] + x, "row {g}: (-(h.hi())).lo_f() + x");
        assert_eq!(f32::from_bits(at(3)), -hl[1] + x, "row {g}: (-h).hi_f() + x");
        assert_eq!(lanes(at(4)), [h16(hl[0] as f64 + h2l[0] as f64), h16(hl[1] as f64 + h2l[1] as f64)], "row {g}: h + -(-h2)");
        assert_eq!(f32::from_bits(at(5)), x - hl[0], "row {g}: x - h.lo_f()");
    }
}

/// Mesa's test vector for the atomic add (assembler-cases.txt: `32 00 80 18 02 4c 68 08    ATOM.i32.slot0.aadd.wait0 @r12, [r50:r51], offset:0x0`), and the narrow loads' lanes and sizes (`80 00 00 00 62 82 60 00    LOAD.i8.w0.slot0 @r2, u0`, `80 00 00 08 22 82 60 00    LOAD.i16.w0.slot0 @r2, u0`; the builder addresses a register pair and sets the unsigned bit, as Mesa's compiler always does).
#[test]
fn the_atomic_and_narrow_loads_encode_as_mesa() {
    let mut k = Kernel::<4>::new();
    k.atom_add_i32(r(12), pair(50), 0, Slot::S0).wait(Slot::S0);
    assert_eq!(k.finish()[0], u64::from_le_bytes([0x32, 0x00, 0x80, 0x18, 0x02, 0x4c, 0x68, 0x08]));
    let lane_size = |w: u64| ((w >> 36) & 7, (w >> 27) & 7, (w >> 48) & 0x1FF);
    let mut k = Kernel::<4>::new();
    k.load_i8_w0(r(2), pair(4), 0, Slot::S0);
    k.load_i16_w0(r(2), pair(4), 0, Slot::S0);
    let w = k.finish();
    let (m8, m16) = (u64::from_le_bytes([0x80, 0, 0, 0, 0x62, 0x82, 0x60, 0]), u64::from_le_bytes([0x80, 0, 0, 0x08, 0x22, 0x82, 0x60, 0]));
    assert_eq!(lane_size(w[0]), lane_size(m8));
    assert_eq!(lane_size(w[1]), lane_size(m16));
}

/// Lumis's back-end needs (2026-11-20): 8- and 16-bit loads, integer multiply-add, shifts (by constants and by values), an atomic add, paired f16; each recorded, compiled and run in the emulator against the same steps on the CPU, over invocations whose loads cross word and half-word boundaries.
#[test]
fn lumis_ops_against_the_cpu() {
    use valhall::ssa::{self, F, H, U};
    let _turn = RECORDING.lock().unwrap_or_else(|e| e.into_inner());
    const N: u32 = 1 << 7;
    // Uniform slots: 0 the output (four words an invocation), 1 the bytes read (an atlas), 2 the histogram (sixteen counters, then a sum).
    const IN: u64 = OUT + 0x10_0000;
    const HIST: u64 = OUT + 0x20_0000;
    ssa::begin();
    ssa::reserve(3);
    let g = ssa::gid();
    let b = ssa::load8(1, g, 0, 3);
    let h = ssa::load16(1, g, 1, 1);
    let w = ssa::load(1, g, 2, 0);
    let m = g.mul_add(U::splat(2_654_435_761), w);
    let s = (m >> 7) ^ (b << 9) ^ h.shl_by(g & U::splat(7)) ^ w.shr_by(U::splat(3));
    // A pair of halves from the byte and the half-word, multiplied and added as v2f16, read back as its two f16 lanes' bits.
    let p = H::pack(F::from_u32(b), F::from_u32(h & U::splat(1023)));
    let q = p.mul_add(H::splat2(0.5, 0.25), H::splat2(1., 2.));
    ssa::store(0, 4, 0, m);
    ssa::store(0, 4, 4, s);
    ssa::store(0, 4, 8, q.to_bits());
    ssa::store(0, 4, 12, b | h << 8);
    ssa::atomic_add(2, b & U::splat(15), 2, 0, U::splat(1));
    ssa::atomic_add(2, U::splat(0), 0, 64, h);
    let comp = ssa::compile();
    let mut uniforms = vec![OUT, IN, HIST];
    uniforms.extend_from_slice(&comp.consts);
    // The input bytes: every invocation's three loads, the byte at g + 3, the half-word at 2g + 1 (odd: across a word's halves), the word at 4g.
    let bytes: Vec<u8> = (0..4 * N as usize + 8).map(|i| (i as u32).wrapping_mul(0x9E37_79B9).rotate_left(13) as u8).collect();
    let mut mem = Memory { base: OUT, bytes: vec![0; (HIST - OUT) as usize + 128] };
    mem.bytes[(IN - OUT) as usize..(IN - OUT) as usize + bytes.len()].copy_from_slice(&bytes);
    for g in 0..N {
        run(&comp.words, &uniforms, [g, 0], &mut mem);
    }
    let (mut hist, mut sum) = ([0u32; 16], 0u32);
    let rd = |o: usize, n: usize| bytes[o..o + n].iter().rev().fold(0u32, |a, &x| a << 8 | x as u32);
    for g in 0..N {
        let (b, h, w) = (rd(g as usize + 3, 1), rd(2 * g as usize + 1, 2), rd(4 * g as usize, 4));
        let m = g.wrapping_mul(2_654_435_761).wrapping_add(w);
        let s = (m >> 7) ^ (b << 9) ^ (h << (g & 7)) ^ (w >> 3);
        let at = OUT + 16 * g as u64;
        assert_eq!(mem.read32(at), m, "multiply-add at {g}");
        assert_eq!(mem.read32(at + 4), s, "shifts at {g}");
        assert_eq!(mem.read32(at + 12), b | h << 8, "the narrow loads at {g}");
        let q = mem.read32(at + 8);
        let lanes = [f16_to_f32(q as u16), f16_to_f32((q >> 16) as u16)];
        assert_eq!(lanes, [h16(b as f64 * 0.5 + 1.), h16((h & 1023) as f64 * 0.25 + 2.)], "the f16 pair at {g}");
        hist[(b & 15) as usize] += 1;
        sum = sum.wrapping_add(h);
    }
    for (j, &c) in hist.iter().enumerate() {
        assert_eq!(mem.read32(HIST + 4 * j as u64), c, "histogram bin {j}");
    }
    assert_eq!(mem.read32(HIST + 64), sum, "the sum's atomic");
}

/// A workgroup's inclusive prefix sum in its shared storage (2026-11-21, the parallel noise's scan): 2^7 invocations, Hillis-Steele over log2 rounds, each round a barrier to read the last round's values and a barrier before writing this one's; every word against the CPU's running sum, over four workgroups of a 2^9 grid.
fn scan_kernel() -> valhall::ssa::Compiled {
    use valhall::ssa::{self, U};
    const WG: u32 = 7;
    ssa::begin();
    ssa::reserve(2);
    ssa::workgroup(WG, 4 << WG);
    let g = ssa::gid();
    let i = ssa::local_id();
    let x = ssa::load(1, g, 2, 0);
    ssa::shared_store(i, 2, 0, x);
    let mut acc = x;
    for k in 0..WG {
        let off = 1u32 << k;
        ssa::barrier();
        let has = i.ge(U::splat(off));
        // An invocation below `off` reads its own word (no neighbour that far back) and adds nothing.
        let from = U::select(has, i - U::splat(off), i);
        let y = ssa::shared_load(from, 2, 0);
        acc = acc + (y & U::from_mask(has));
        ssa::barrier();
        ssa::shared_store(i, 2, 0, acc);
    }
    ssa::store(0, 2, 0, acc);
    ssa::compile()
}

#[test]
fn a_workgroup_scan_in_shared_storage() {
    use valhall::sim::run_group;
    let _turn = RECORDING.lock().unwrap_or_else(|e| e.into_inner());
    let c = scan_kernel();
    assert_eq!((c.wg_log2, c.shared_bytes), (7, 512));
    // Every barrier's slot-0 wait in place: the instruction before each BARRIER waits.
    for (j, &w) in c.words.iter().enumerate() {
        if (w >> 48) & 0x1FF == 0x045 {
            assert_eq!(w, 0x4845_C001_C000_0000, "the BARRIER at {j}");
            let f = (c.words[j - 1] >> 59) & 15;
            assert!(f >= 1 && f <= 7 && f & 1 == 1, "the instruction before the BARRIER at {j} waits on slot 0 (flow {f})");
        }
    }
    const N: usize = 1 << 9;
    const IN: u64 = 0x8000_0000 + 4 * N as u64;
    let mut mem = Memory { base: 0x8000_0000, bytes: vec![0; 8 * N] };
    let input: Vec<u32> = (0..N as u32).map(|k| k.wrapping_mul(0x9E37_79B9) >> 7).collect();
    for (k, &v) in input.iter().enumerate() {
        mem.write32(IN + 4 * k as u64, v);
    }
    let mut uniforms = vec![0x8000_0000u64, IN];
    uniforms.extend_from_slice(&c.consts);
    for grp in 0..(N >> 7) as u32 {
        run_group(&c.words, &uniforms, grp << 7, 0, 1 << 7, 512, &mut mem);
    }
    for k in 0..N {
        let start = k & !127;
        let want = input[start..=k].iter().fold(0u32, |a, &b| a.wrapping_add(b));
        assert_eq!(mem.read32(0x8000_0000 + 4 * k as u64), want, "invocation {k}");
    }
}

/// The same scan without the barrier before each round's write: an invocation overwrites a word its neighbour has yet to read, which the emulator names (the device would give a wrong sum now and then).
#[test]
#[should_panic(expected = "with no barrier between")]
fn a_race_in_shared_storage_is_named() {
    use valhall::sim::run_group;
    use valhall::ssa::{self, U};
    let _turn = RECORDING.lock().unwrap_or_else(|e| e.into_inner());
    ssa::begin();
    ssa::workgroup(4, 64);
    let i = ssa::local_id();
    ssa::shared_store(i, 2, 0, i);
    ssa::barrier();
    let has = i.ge(U::splat(1));
    let y = ssa::shared_load(U::select(has, i - U::splat(1), i), 2, 0);
    ssa::shared_store(i, 2, 0, y + i);
    ssa::store(0, 2, 0, y);
    let c = ssa::compile();
    let mut mem = Memory { base: 0x8000_0000, bytes: vec![0; 64] };
    let mut uniforms = vec![0x8000_0000u64];
    uniforms.extend_from_slice(&c.consts);
    run_group(&c.words, &uniforms, 0, 0, 16, 64, &mut mem);
}
/// A kernel longer than the 16384 words the compiler's array held until 2026-12-09, run to the CPU's values: a block of more than 2^15 instructions that even invocations branch over (a forward branch of that reach), then a loop whose body is as long, round which an invocation goes 0 to 3 times (a backward branch of that reach, and the loop's exit forward over it).
#[test]
fn a_kernel_longer_than_the_old_array() {
    use valhall::ssa::{self, F, M, U};
    const STEPS: usize = 1 << 14;
    const MUL: u32 = 0x9E37_79B1;
    let _turn = RECORDING.lock().unwrap_or_else(|e| e.into_inner());
    ssa::begin();
    let g = ssa::gid();
    // Two instructions a step, each needing the one before.
    let chain = |mut x: U| {
        for _ in 0..STEPS {
            x = (x + g).wrapping_mul(U::splat(MUL));
        }
        x
    };
    let odd = (g & U::splat(1)).ne(U::splat(0));
    let a = ssa::when(odd, g, || chain(g));
    let rounds = F::from_u32(g & U::splat(3));
    let (a, _) = ssa::iterate(
        8,
        (a, M::splat(true)),
        |pass, (a, _)| {
            let running = pass.lt(rounds);
            ((a, running), running)
        },
        |_, (a, running)| (U::select(running, chain(a), a), running),
    );
    ssa::store(0, 2, 0, a);
    let c = ssa::compile();
    assert!(c.words.len() > 4 * STEPS, "A#{} words", c.words.len());
    // The branches' offsets (BRANCHZ, opcode G#01F at 56:48; 27 bits at 34:8, signed): one forward and one back past the old array's length.
    let offsets: Vec<i64> = c.words.iter().filter(|&&w| (w >> 48) & 0x1FF == 0x01F).map(|&w| (((w >> 8) & ((1 << 27) - 1)) as i64) << 37 >> 37).collect();
    assert!(offsets.iter().any(|&o| o > 2 * STEPS as i64) && offsets.iter().any(|&o| o < -2 * STEPS as i64), "the branches' offsets: {offsets:?}");
    let mut uniforms = vec![OUT];
    uniforms.extend_from_slice(&c.consts);
    let n = 16u32;
    let mut mem = Memory { base: OUT, bytes: vec![0xFF; 4 * n as usize] };
    for g in 0..n {
        run(&c.words, &uniforms, [g, 0], &mut mem);
    }
    for g in 0..n {
        let chain = |mut x: u32| {
            for _ in 0..STEPS {
                x = x.wrapping_add(g).wrapping_mul(MUL);
            }
            x
        };
        let mut a = if g & 1 == 1 { chain(g) } else { g };
        for _ in 0..g & 3 {
            a = chain(a);
        }
        assert_eq!(mem.read32(OUT + 4 * g as u64), a, "invocation {g}");
    }
    println!("a kernel of A#{} words, its branches' offsets {offsets:?}", c.words.len());
}

/// A kernel that holds `n` values at once: `n` products of the global id, all made before the first is stored, each stored to its own word of the invocation's 2^8 bytes.
fn many_live(n: usize) -> valhall::ssa::Recording {
    use valhall::ssa::{self, U};
    ssa::begin();
    let g = ssa::gid();
    let values: Vec<U> = (0..n).map(|k| g.wrapping_mul(U::splat(LIVE_MUL + 2 * k as u32))).collect();
    let row = g << 1;
    for (k, &v) in values.iter().enumerate() {
        ssa::store_at(0, row, 7, 4 * k as i16, v);
    }
    ssa::finish()
}
const LIVE_MUL: u32 = 0x9E37_79B1;

/// More values live at once than r0 to r53 hold (the pool until 2026-12-09): 54 products and the stores' row index fill them, and three products more go to r61, r62 and r63.
/// The emulator starts with the global id Y in r61 (the service's preload, a value no recorded kernel reads), which the kernel writes over before it reads the register.
#[test]
fn more_values_than_the_old_pool() {
    const N: usize = 56;
    let _turn = RECORDING.lock().unwrap_or_else(|e| e.into_inner());
    let c = many_live(N).try_compile().expect("57 values at once fit the value registers");
    assert_eq!(c.peak, N + 1, "the values live at once");
    assert!(c.regs64);
    // The three registers are written: each a destination (45:40) of some instruction.
    for reg in [61u64, 62, 63] {
        assert!(c.words.iter().any(|&w| (w >> 40) & 63 == reg && (w >> 46) & 3 != 0), "no instruction writes r{reg}");
    }
    let mut uniforms = vec![OUT];
    uniforms.extend_from_slice(&c.consts);
    let n = 8u32;
    let mut mem = Memory { base: OUT, bytes: vec![0xFF; (n as usize) << 8] };
    for g in 0..n {
        run(&c.words, &uniforms, [g, 0xDEAD_BEEF], &mut mem);
    }
    for g in 0..n {
        for k in 0..N {
            assert_eq!(mem.read32(OUT + ((g as u64) << 8) + 4 * k as u64), g.wrapping_mul(LIVE_MUL + 2 * k as u32), "invocation {g}, value {k}");
        }
    }
}

/// One value more than the value registers hold is refused, with the reason, and nothing is compiled.
#[test]
fn one_value_past_the_pool() {
    let _turn = RECORDING.lock().unwrap_or_else(|e| e.into_inner());
    let r = many_live(57).try_compile();
    assert!(matches!(r, Err(valhall::ssa::Refused::Registers { .. })), "58 values at once: {:?}", r.map(|c| c.peak));
}
