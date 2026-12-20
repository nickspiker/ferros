//! A recording run on the host, one invocation at a time, in Rust's own f32 (feature `eval`; host tests only, it needs std).
//! What it is for: a third reading of a recording beside the Valhall words and the WebGPU shader, node by node, so a back end that draws a different picture can be asked which node it first differs at (the attest mark on the page's GPU, 2026-12-20).
//! The special function unit's values are sim.rs's: FRCP and FRSQ correctly rounded, FLOGD, FADD_LSCALE and FREXPE's `log` form one split of x as m times 2 to the e with m in [0.75, 1.5).
//! Not evaluated yet, each a panic that names itself: the v2f16 operations, a texture sample, the workgroup's storage and a barrier.

extern crate std;

use super::{Op, Rec, SHARED};
use crate::Cond;
use alloc::vec;
use alloc::vec::Vec;

/// A recording kept as recorded ([`super::Compiled::graph`]).
#[derive(Clone)]
pub struct Graph {
    pub(super) rec: Rec,
}

/// The memory a run reads and writes, a 32-bit word at a time, by GPU address (always a multiple of 4).
pub trait Memory {
    fn word(&mut self, at: u64) -> u32;
    fn set(&mut self, at: u64, value: u32);
}

/// x as m times 2 to the e with m in [0.75, 1.5); 0 and the specials as they are, with e 0 (sim.rs `split`).
fn split(x: f32) -> (f32, i32) {
    if x == 0. || !x.is_finite() {
        return (x, 0);
    }
    let mut e = x.abs().log2().floor() as i32;
    let mut m = x / (e as f32).exp2();
    if m.abs() >= 1.5 {
        m *= 0.5;
        e += 1;
    }
    (m, e)
}

/// FMAX's and FMIN's order (sim.rs): a NaN operand gives the other, and -0 is below +0.
fn fmax(a: f32, b: f32) -> f32 {
    if a.is_nan() || b > a || (b == a && a.is_sign_negative()) { b } else { a }
}
fn fmin(a: f32, b: f32) -> f32 {
    if a.is_nan() || b < a || (b == a && a.is_sign_positive()) { b } else { a }
}

impl Graph {
    /// How many nodes the recording has: the length of what [`Graph::run`] returns.
    pub fn nodes(&self) -> usize {
        self.rec.nodes.len()
    }

    /// Invocation `gid` with these uniform slots: every node's value as the invocation leaves it (a node in a loop its last pass's, a node in a block no invocation entered 0).
    pub fn run(&self, gid: u32, uniforms: &[u64], mem: &mut dyn Memory) -> Vec<u32> {
        let r = &self.rec;
        let n = r.nodes.len();
        // Each block's end, each loop's head, break and end, and each loop's number (the order its end was recorded in, as `Rec::loops` holds them).
        let mut jump = vec![0usize; n];
        let mut number = vec![0usize; n];
        let mut open: Vec<(usize, Option<usize>)> = Vec::new();
        let mut loops = 0;
        for (i, op) in r.nodes.iter().enumerate() {
            match op {
                Op::BlockBegin(_) | Op::LoopHead => open.push((i, None)),
                Op::LoopBreak(_) => open.last_mut().expect("valhall::ssa::eval: a break outside a loop").1 = Some(i),
                Op::BlockEnd => jump[open.pop().expect("valhall::ssa::eval: an end with no block").0] = i,
                Op::LoopEnd(_) => {
                    let (head, brk) = open.pop().expect("valhall::ssa::eval: an end with no loop");
                    jump[i] = head;
                    number[i] = loops;
                    if let Some(b) = brk {
                        jump[b] = i;
                        number[b] = loops;
                    }
                    loops += 1;
                }
                _ => {}
            }
        }
        let mut v = vec![0u32; n];
        let f = f32::from_bits;
        let mask = |t: bool| if t { u32::MAX } else { 0 };
        let moves = |v: &mut Vec<u32>, pairs: &[(u32, u32)]| {
            let new: Vec<u32> = pairs.iter().map(|p| v[p.1 as usize]).collect();
            for (p, x) in pairs.iter().zip(new) {
                v[p.0 as usize] = x;
            }
        };
        let address = |v: &[u32], slot: u8, shift: u8, offset: i16, index: u32| {
            let base = uniforms[slot as usize];
            let lo = (base as u32).wrapping_add(v[index as usize] << shift).wrapping_add(offset as i32 as u32);
            (base >> 32 << 32) | lo as u64
        };
        let shift = |s: u32| {
            assert!(s < 32, "valhall::ssa::eval: a shift by {s}, which no back end is known to agree on");
            s
        };
        let mut pc = 0;
        while pc < n {
            let i = pc;
            pc += 1;
            use Op::*;
            let a = |x: u32| v[x as usize];
            v[i] = match r.nodes[i] {
                Const(b) => b,
                Param(p) => r.params[p as usize],
                Gid => gid,
                Phi(x) => a(x),
                FAdd(x, y) => (f(a(x)) + f(a(y))).to_bits(),
                FMul(x, y) => (f(a(x)) * f(a(y))).to_bits(),
                FFma(x, y, z) => f(a(x)).mul_add(f(a(y)), f(a(z))).to_bits(),
                FNeg(x) => a(x) ^ 0x8000_0000,
                FMin(x, y) => fmin(f(a(x)), f(a(y))).to_bits(),
                FMax(x, y) => fmax(f(a(x)), f(a(y))).to_bits(),
                FRcp(x) => ((1. / f(a(x)) as f64) as f32).to_bits(),
                FRsq(x) => ((1. / (f(a(x)) as f64).sqrt()) as f32).to_bits(),
                FFloor(x) => f(a(x)).floor().to_bits(),
                FCmp(c, x, y) => {
                    let (x, y) = (f(a(x)), f(a(y)));
                    mask(match c {
                        Cond::Eq => x == y,
                        Cond::Ne => x != y,
                        Cond::Gt => x > y,
                        Cond::Ge => x >= y,
                        Cond::Lt => x < y,
                        Cond::Le => x <= y,
                        Cond::GtLt | Cond::Total => panic!("valhall::ssa::eval: a compare the recorder does not make"),
                    })
                }
                ICmp(c, x, y) => {
                    let (x, y) = (a(x), a(y));
                    mask(match c {
                        Cond::Eq => x == y,
                        Cond::Ne => x != y,
                        Cond::Gt => x > y,
                        Cond::Ge => x >= y,
                        Cond::Lt => x < y,
                        Cond::Le => x <= y,
                        Cond::GtLt | Cond::Total => panic!("valhall::ssa::eval: a compare the recorder does not make"),
                    })
                }
                Sel(m, x, y) => (a(x) & a(m)) | (a(y) & !a(m)),
                IMul(x, y) => a(x).wrapping_mul(a(y)),
                IAdd(x, y) => a(x).wrapping_add(a(y)),
                ISub(x, y) => a(x).wrapping_sub(a(y)),
                Uniform(slot, word) => (uniforms[slot as usize] >> (32 * word as u32)) as u32,
                And(x, y) => a(x) & a(y),
                Or(x, y) => a(x) | a(y),
                Xor(x, y) => a(x) ^ a(y),
                Shl(x, s) => a(x) << shift(a(s)),
                Shr(x, s) => a(x) >> shift(a(s)),
                ShiftOp { left, kind, a: x, s, b } => {
                    let t = if left { a(x) << shift(a(s)) } else { a(x) >> shift(a(s)) };
                    match kind {
                        0 => t & a(b),
                        1 => t | a(b),
                        _ => t ^ a(b),
                    }
                }
                F2U(x) => f(a(x)) as u32,
                F2I(x) => f(a(x)) as i32 as u32,
                U2F(x) => (a(x) as f32).to_bits(),
                S2F(x) => (a(x) as i32 as f32).to_bits(),
                FrexpE(x, sqrt, log) => {
                    assert!(log && !sqrt, "valhall::ssa::eval: FREXPE other than the log form");
                    split(f(a(x))).1 as u32
                }
                FLogd(x) => {
                    let m = split(f(a(x))).0 as f64;
                    (if m == 1. { core::f64::consts::LOG2_E } else { m.log2() / (m - 1.) } as f32).to_bits()
                }
                FAddLscale(x, y) => (f(a(x)) + split(f(a(y))).0).to_bits(),
                FExp(fixed, _) => ((a(fixed) as i32 as f64 / (1u32 << 24) as f64).exp2() as f32).to_bits(),
                Load { slot, .. } | Store { slot, .. } if slot == SHARED => panic!("valhall::ssa::eval: the workgroup's storage is not evaluated yet"),
                Load { slot, shift, offset, index, size } => {
                    let at = address(&v, slot, shift, offset, index);
                    let w = mem.word(at & !3);
                    match size {
                        0 => w >> (8 * (at & 3)) & 0xFF,
                        1 => w >> (8 * (at & 2)) & 0xFFFF,
                        _ => w,
                    }
                }
                Store { slot, shift, offset, index, value, atom } => {
                    let at = address(&v, slot, shift, offset, index);
                    let x = if atom { mem.word(at).wrapping_add(a(value)) } else { a(value) };
                    mem.set(at, x);
                    0
                }
                BlockBegin(m) => {
                    if a(m) == 0 {
                        pc = jump[i];
                    }
                    0
                }
                BlockEnd | LoopHead => 0,
                LoopBreak(running) => {
                    if a(running) == 0 {
                        moves(&mut v, &r.loops[number[i]].exits);
                        pc = jump[i] + 1;
                    }
                    0
                }
                LoopEnd(more) => {
                    let more = a(more);
                    moves(&mut v, &r.loops[number[i]].carried);
                    if more != 0 {
                        pc = jump[i] + 1;
                    }
                    0
                }
                HAdd(..) | HMul(..) | HFma(..) | HMin(..) | HMax(..) | HNeg(..) | HPack(..) | HNarrow(..) | HBroadcast(..) | HWiden(..) => panic!("valhall::ssa::eval: the v2f16 operations are not evaluated yet"),
                Sample { .. } | Sample4 { .. } | Chan { .. } => panic!("valhall::ssa::eval: a texture sample is not evaluated yet"),
                Barrier => panic!("valhall::ssa::eval: a barrier is not evaluated yet"),
            };
        }
        v
    }
}
