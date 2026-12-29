//! A sheet of pictures for looking at on the host: `cargo run --example sheet -- N COLS ROWS > sheet.rgb` writes COLS by ROWS pictures of N texels a side as raw red, green, blue bytes, and says each key's words on the error stream.
//! The keys are made here from a counter and are nobody's.
use std::io::Write;

fn main() {
    let a: Vec<usize> = std::env::args().skip(1).map(|v| v.parse().expect("N COLS ROWS")).collect();
    let [n, cols, rows] = a[..] else { panic!("N COLS ROWS") };
    let ground = [24u8, 26, 30];
    let mut sheet = vec![0u8; n * cols * n * rows * 3];
    let mut one = vec![0u8; n * n * 3];
    for k in 0..cols * rows {
        // A spread of bytes from the counter: a multiply and a fold a byte, enough to give every field its own value.
        let key: [u8; 32] = core::array::from_fn(|i| { let v = (k as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(i as u32 * 7) ^ (i as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F); (v >> 32) as u8 });
        ferros_keyface::picture(&key, n, ground, &mut one);
        eprintln!("{k}: {}", ferros_keyface::words(&key).join(" "));
        let (cx, cy) = (k % cols, k / cols);
        for y in 0..n {
            let to = ((cy * n + y) * cols * n + cx * n) * 3;
            sheet[to..to + n * 3].copy_from_slice(&one[y * n * 3..(y + 1) * n * 3]);
        }
    }
    std::io::stdout().write_all(&sheet).unwrap();
}
