//! The largest circle the display's GPU test holds wherever its edge crosses the glass (payloads/display gpu_layout.rs `item_room`), so the map's zoom can stop under it.
//! No dependency: tools/compose-check takes this file itself and tries circles up to the reach against the display's own `item_fits`.

/// The whole root of n, by bits (no float).
fn root(n: u64) -> u64 {
    let (mut r, mut bit) = (0u64, 1u64 << 31);
    while bit != 0 {
        if (r | bit) * (r | bit) <= n {
            r |= bit;
        }
        bit >>= 1;
    }
    r
}

/// The radius, in pixels, under which every circle has a place in the display's 32-bit window on a glass w by h pixels.
/// The window holds while E = R² − q, in half pixels squared, spans under 2^32 less the top's 2^17 over the pixels of the glass the circle's square holds. Two of those pixels are at most the glass's diagonal G apart, and where the square is not wholly outside the circle the nearest is at most R from the centre, so q spans at most G (2R + G) pixels squared, four times that in half pixels: 4G (2R + G) < 2^32 − 2^18 (a second 2^17 for the centre's and the radius's floors to half pixels) gives R < ((2^32 − 2^18) / 4G − G) / 2, with G rounded up and two pixels more for the pixels' own halves.
/// On the Pro's glass (1344 by 2992) that is 161879 pixels; the display's own reckoning there refuses none under 163769 (tools/compose-check).
pub fn reach(w: u64, h: u64) -> u64 {
    let g = root(w * w + h * h) + 3;
    (((1u64 << 32) - (1 << 18)) / (4 * g) - g) / 2
}
