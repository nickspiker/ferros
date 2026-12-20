//! ssa/eval.rs: a recording run on the host in Rust's own f32, and the two things the page's shader is held to because of what it found (2026-12-20).
#![cfg(feature = "eval")]

use valhall::ssa::eval::Memory;
use valhall::ssa::{self, F};

/// The recorder is one global per program, so the tests that record take turns.
static RECORDING: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct Words(Vec<u32>);
impl Memory for Words {
    fn word(&mut self, at: u64) -> u32 {
        self.0[at as usize / 4]
    }
    fn set(&mut self, at: u64, value: u32) {
        self.0[at as usize / 4] = value;
    }
}

/// x rounded to a whole number by adding and taking away 1.5 times 2^23, then counted down to 0 in a loop: memory word g holds x, word 16 + g gets the rounded x, word 32 + g the passes.
fn kernel() -> ssa::Compiled {
    ssa::begin();
    ssa::reserve(1);
    let g = ssa::gid();
    let x = F::from_bits(ssa::load(0, g, 2, 0));
    let big = 1.5 * (1u32 << 23) as f32;
    let whole = (x + big) - big;
    let (_, passes) = ssa::iterate(64, (whole, F::splat(0.)), |_, (left, n)| ((left, n), left.gt(F::splat(0.))), |_, (left, n)| (left - 1., n + 1.));
    ssa::store_at(0, g, 2, 64, whole.to_bits());
    ssa::store_at(0, g, 2, 128, passes.to_bits());
    ssa::compile()
}

#[test]
fn a_recording_runs_on_the_host() {
    let _turn = RECORDING.lock().unwrap();
    let k = kernel();
    let g = k.graph.as_ref().unwrap();
    let xs = [0.3f32, 2.5, 3.5, 6.75, 0., 17.2];
    let mut mem = Words(vec![0; 48]);
    for (i, x) in xs.iter().enumerate() {
        mem.0[i] = x.to_bits();
    }
    for i in 0..xs.len() {
        g.run(i as u32, &[0], &mut mem);
    }
    for (i, x) in xs.iter().enumerate() {
        // Ties to even, as the sum rounds.
        let whole = x.round_ties_even();
        assert_eq!(f32::from_bits(mem.0[16 + i]), whole, "x {x}");
        assert_eq!(f32::from_bits(mem.0[32 + i]), whole, "the passes for x {x}");
    }
}

/// The shader keeps each sum as its node names it: without the xor a browser's compiler turned this kernel's rounding into x itself.
#[test]
fn the_shader_keeps_a_sum_apart() {
    let _turn = RECORDING.lock().unwrap();
    let k = kernel();
    assert!(k.wgsl.contains("let z = J[7];"));
    let sums = k.wgsl.lines().filter(|l| l.contains(" + bitcast<f32>(") && l.contains("let v")).count();
    let kept = k.wgsl.lines().filter(|l| l.contains(" + bitcast<f32>(") && l.contains("let v") && l.trim_end().ends_with("^ z;")).count();
    assert!(sums >= 2 && sums == kept, "{sums} sums, {kept} of them kept apart");
}

/// With the constants apart, two kernels that differ in a number alone are one shader, and the form carries the numbers.
#[test]
fn loose_constants_share_a_shader() {
    let _turn = RECORDING.lock().unwrap();
    let make = |c: f32| {
        ssa::begin();
        ssa::reserve(1);
        let g = ssa::gid();
        let x = F::from_bits(ssa::load(0, g, 2, 0));
        ssa::store_at(0, g, 2, 64, (x * c + 0.25).to_bits());
        ssa::compile()
    };
    let (plain_a, plain_b) = (make(3.), make(5.));
    assert_ne!(plain_a.page[1], plain_b.page[1]);
    assert_eq!(plain_a.page.len(), 3);
    ssa::wgsl::loose(true);
    let (a, b) = (make(3.), make(5.));
    ssa::wgsl::loose(false);
    assert_eq!(a.page[1], b.page[1]);
    assert_eq!(a.wgsl, b.wgsl);
    assert_ne!(a.page[1], plain_a.page[1]);
    assert_eq!(a.page[2] >> 33 & 1, 1);
    let values = |k: &ssa::Compiled| -> Vec<u32> { k.page[4..].iter().flat_map(|w| [*w as u32, (*w >> 32) as u32]).take(k.page[3] as usize).collect() };
    assert!(values(&a).contains(&3f32.to_bits()) && values(&b).contains(&5f32.to_bits()));
    assert!(!a.wgsl.contains(&format!("{}u", 3f32.to_bits())));
}
