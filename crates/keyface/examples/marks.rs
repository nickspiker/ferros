//! A sheet of the attest mark's renderer (tapuwae) drawing keys, for choosing a signer's look on the host: `cargo run --release --example marks -- R COLS > marks.rgb` writes one row a look, COLS keys across, each a disc of radius R in a square of 2R + 8, as raw red, green, blue bytes over black.
//! The rows: the bound device's attest button (what a signer's picture must not be taken for), Photon's avatar, then the ball with each of the three attest styles forced (medal, enamel, lacquer) and no button or electricity.
//! The keys are made here from a counter and are nobody's.
use std::io::Write;
use tapuwae::{Look, Params, Pick};

fn main() {
    let a: Vec<usize> = std::env::args().skip(1).map(|v| v.parse().expect("R COLS")).collect();
    let [r, cols] = a[..] else { panic!("R COLS") };
    let side = 2 * r + 8;
    let ball = |style: u8| Look { vignette: 2, material: Pick::Device, engrave: Pick::Device, mirror: Pick::Device, style: Pick::Force(style), ..Look::default() };
    let looks = [(Look::attest(), true), (Look::avatar(), false), (ferros_keyface::look(), false), (ball(2), false), (ball(3), false)];
    let mut sheet = vec![0u8; side * cols * side * looks.len() * 3];
    for k in 0..cols {
        let key: [u8; 32] = core::array::from_fn(|i| { let v = (k as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(i as u32 * 7) ^ (i as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F); (v >> 32) as u8 });
        // The key is the salt and there is no text: the picture is the key's alone.
        let p = Params::new(&key, "");
        for (row, (look, button)) in looks.iter().enumerate() {
            let mut buf = vec![0u64; side * side];
            let c = side as f32 / 2.;
            if *button {
                tapuwae::render_button_pack16(&mut buf, side, c, c, r as f32, &p, look, 4, (0, 1), &|| false);
            } else {
                tapuwae::render_disc_pack16(&mut buf, side, c, c, r as f32, &p, look);
            }
            for y in 0..side {
                for x in 0..side {
                    let px = buf[y * side + x];
                    let to = ((row * side + y) * cols * side + k * side + x) * 3;
                    for ch in 0..3 {
                        // A channel is its gamma 2 code times the coverage, white at 2^14: over black that is the code itself, cut to 8 bits by the shift.
                        // WHY the lesser: white is 2^14 exactly, which the shift makes 256, one past a byte.
                        sheet[to + ch] = (((px >> (16 * ch)) & 0xFFFF) >> 6).min(255) as u8;
                    }
                }
            }
        }
    }
    std::io::stdout().write_all(&sheet).unwrap();
}
