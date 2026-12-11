//! A fill's words for the deck's kernel (gpu_layout.rs `fill`, gpu_deck.rs `fill`) from what a puck sent with its square (ferros_puck::fill): on the device for the arrow table (puck.rs `table`), on the host for the kernel's check against `WeekSpiral::px` (tools/compose-check).

use crate::gpu_layout::{fill as f, FILL_WORDS};
use ferros_puck::fill::WeekSpiral;

/// The week spiral `s` under a square `side` pixels a side shown at `per_glass` glass pixels a square pixel: the sum's constants (`WeekSpiral::consts`, the same the CPU's sum runs on), the lines' pixel premultiplied here (the puck's opacity cannot pass its light's lanes), the square's centre, the grounds.
pub fn words(s: &WeekSpiral, side: u32, per_glass: f32) -> [u32; FILL_WORDS as usize] {
    let k = s.consts(per_glass);
    let mut w = [0u32; FILL_WORDS as usize];
    for (i, v) in [(f::HOLE2, k.hole2), (f::RIM2, k.rim2), (f::KH, k.kh), (f::KR, k.kr), (f::PER_HOLE2, k.per_hole2), (f::RIM, k.rim), (f::PER_RING, k.per_ring), (f::TURN, k.turn), (f::PER_THICK, k.per_thick), (f::KS, k.ks), (f::KD, k.kd), (f::RC, k.rc), (f::RS, k.rs), (f::OFF, 0.5 - side as f32 * 0.5)] {
        w[i as usize] = v.to_bits();
    }
    let l = s.line_light().map(|v| v as u32);
    w[f::LINE_LO as usize] = l[0] | l[1] << 16;
    w[f::LINE_HI as usize] = l[2] | l[3] << 16;
    for (p, row) in s.ground.iter().enumerate() {
        for (c, v) in row.iter().enumerate() {
            w[f::G as usize + 3 * p + c] = v.to_bits();
        }
    }
    w
}
