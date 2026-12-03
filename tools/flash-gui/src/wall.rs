//! The window's ground: a ferros wallpaper (crates/wallpaper, the picture a device makes a person from a seed; owner, 2026-11-30: "that attest screen and the user wallpapers, use some of that for the background"), from this computer's own seed, so every computer's installer has its own picture, each of the family the device itself draws.
//! Drawn at the window's size on a thread of its own, once a size, and composed under the page; until it lands the page sits on the plain canvas colour.

use fluor::pixel::{G2t16, Pixel};
use vsf::colour::convert::delinearize_gamma2tanh_bits_f32;

/// The seed's number (`wallpaper::seed_of`) when this computer has no identity to read: the violet field with the pink lace, the family of the owner's own wallpaper.
const SEED_NUMBER: u64 = 7;

/// This computer's own seed (owner, 2026-12-03: "the machine id determines the background so it's unique per windows/mac/whatever installer"): tohu's machine identity (Linux /etc/machine-id, Windows MachineGuid, macOS IOPlatformUUID) under a derivation of its own, so the picture is this computer's and the identity itself goes nowhere, not even into the run log.
/// A computer that cannot say who it is gets the chosen seed.
fn seed() -> [u8; 32] {
    match tohu::device::machine_fingerprint() {
        Ok(id) => blake3::derive_key("ferros flasher ground 2026-12-03", &id),
        Err(_) => wallpaper::seed_of(SEED_NUMBER),
    }
}

/// The wallpaper drawn at one size, fluor's pixels, opaque.
pub struct Wall {
    pub w: usize,
    pub h: usize,
    pub pixels: Vec<G2t16>,
}

/// The picture at `w` by `h`: the wallpaper's own survey and render (about 0.6 s at a desktop window on one core), then each working value back to light and into the 16-bit g2t code, whose complement is fluor's darkness.
pub fn render(w: usize, h: usize) -> Wall {
    let seed = seed();
    let p = wallpaper::params(&seed, w, h);
    let mut px = vec![0u64; w * h];
    wallpaper::render_rows(&p, 0..h, &mut px);
    let pixels = px
        .iter()
        .map(|&q| {
            // The display's working value is gamma 2 at 14 bits (wallpaper::pack): squared it is light.
            let dark = [0, 1, 2].map(|c| {
                let v = ((q >> (16 * c)) & 0xFFFF) as f32 / 16384.;
                G2t16::ONE - delinearize_gamma2tanh_bits_f32(v * v, 16)
            });
            G2t16::from_channels(G2t16::ONE, dark)
        })
        .collect();
    Wall { w, h, pixels }
}

/// The render on its own thread, `done` called with the picture.
pub fn start(w: usize, h: usize, done: impl FnOnce(Wall) + Send + 'static) {
    std::thread::spawn(move || done(render(w, h)));
}
