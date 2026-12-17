//! The panel's brightness law (DISPLAY-CALIB.md, SETTINGS.md "Brightness"): its measured DBV against its light, E's share of native white, and the brightness preference to the white, the E peak and the panel's setting.
//! Its own file so the sensors process includes it too (`#[path]`, as the GPU driver includes odt.rs): it tells the AoC the panel's DBV as the display sets it (owner, 2026-12-04: the light sensor's integration and gain follow the panel's brightness, so in a dark room it integrates long at its top gain), which no channel from the display reaches, so both work it out from the same preferences by the same law.

/// E's share of native white's light (the panel's measured spectra under VSF's observer).
pub fn e_light() -> f32 {
    if ferros_sys::akita() { 0.811 } else { 0.801 }
}

/// The panel's brightness (DBV) against its light, measured in the 1 cm window (DISPLAY-CALIB.md, 2026-10-22): normal mode to DBV 3307; above that, high brightness mode at its full 1472 cd/m² (native white).
pub const DBV_NITS: [(f32, f32); 7] = [(196.0, 1.9), (400.0, 9.2), (853.0, 49.9), (1353.0, 136.2), (2000.0, 324.6), (2600.0, 588.5), (3307.0, 984.2)];
pub const HBM_NITS: f32 = 1471.9;
/// akita's AK3B, from Google's `ak3b_brightness_capability` (not measured on this unit): normal mode DBV 209-3175 for 2-800 cd/m², high brightness mode 3176-4095 for 800-1400. ABL leaves it at DBV 1437 (read back 2026-11-08). E's share of native white (E_LIGHT) is HK3's measured one until AK3B's spectra are measured.
const AK3B_DBV_TOP: u16 = 3175;
const AK3B_TOP_NITS: f32 = 800.0;
/// akita's high brightness mode peak (Google's capability, 1400 cd/m² at DBV 4095; not measured on this unit): its brightest, and the floor's reference, as husky's measured peak is.
const AK3B_HBM_NITS: f32 = 1400.0;
/// akita's light against DBV in normal mode, a power law: 2.23 end to end on this unit (the i1 Pro, 1.86 cd/m² at DBV 209, 802 at 3175; docs/AK3B.md), Google's two ends both held.
const AK3B_GAMMA: f32 = 2.23;

/// The panel setting that gives a native peak as close to `nits` as it has: (high brightness mode, DBV, the native peak it gives). Between measured points, log-linear.
pub fn panel_for(nits: f32) -> (bool, u16, f32) {
    if nits > DBV_NITS[6].1 {
        return (true, 4095, HBM_NITS);
    }
    if nits <= DBV_NITS[0].1 {
        return (false, DBV_NITS[0].0 as u16, DBV_NITS[0].1);
    }
    for w in DBV_NITS.windows(2) {
        let ((d0, n0), (d1, n1)) = (w[0], w[1]);
        if nits <= n1 {
            let t = libm::logf(nits / n0) / libm::logf(n1 / n0);
            return (false, (d0 + (d1 - d0) * t) as u16, nits);
        }
    }
    (false, 3307, DBV_NITS[6].1)
}

/// Brightness (32nds of a stop below the brightest white, preference 3) to (white, the E peak the table lands on, the panel setting): the brightest white is half the E peak at the panel's top (owner: max white one stop under max); every 32 halve it, continuously between (owner, 2026-11-08: a continuous slider); the panel's own brightness comes down once its peak would be more than 16× white (the working format's headroom), so the codes are never wasted on light no value can reach.
pub fn brightness(v: u8) -> (f32, f32, bool, u16) {
    brightness_f(v as f32)
}

/// `brightness` for any number of 32nds of a stop, whole or not: the paper white's (ambient.rs `target`).
pub fn brightness_f(v: f32) -> (f32, f32, bool, u16) {
    // akita's AK3B by husky's law (owner, 2026-11-08: "Why are we restricting full power mode?"): the brightest white half the panel's peak (its high brightness mode, 1400 cd/m²), the panel following the brightness down to its floor, every finer step in the pixels.
    // komodo's KM4 by the same law from Google's `km4_btr_configs` (not measured on this unit): normal mode DBV 176 to 3271 for 2 to 1250 cd/m2, high brightness mode 3272 to 4095 for 1250 to 2050, the power law taken as 2.2.
    if ferros_sys::komodo() {
        return capability(v, 3271, 1250., 2050., 2.2);
    }
    if ferros_sys::akita() {
        return capability(v, AK3B_DBV_TOP, AK3B_TOP_NITS, AK3B_HBM_NITS, AK3B_GAMMA);
    }
    let top_e = HBM_NITS * e_light();
    let white = top_e * 0.5 * libm::exp2f(-v * (1. / (1 << 5) as f32));
    // (Until 2026-11-08 the panel never went below the normal-mode top, owner 2026-11-03; now never below an eighth of its peak, below.) Below about DBV 1246 the DDIC dims by lengthening each frame's dark window (95 % emission duty at DBV 1490 and above, about 85 % at 1236, under half at 983, measured by eye in Android), so every step under it is the pixel values' (the table and the 12-bit dither), the light's duty staying at the panel's 95 %. High brightness mode only for the steps that need more than DBV 3307 gives.
    let want = (white * 16.0).min(top_e) / e_light();
    // WHY the floor (the owner's, 2026-11-08: "let's be conservative ... 12.5% we cap the dim"): the panel never under an eighth of its peak light (HBM_NITS / 8, 184 cd/m², about DBV 1549), three stops under the top; below DBV 1219-1246 (108-114 cd/m²) the HK3 cuts its emission duty (measured with a photodiode, DISPLAY-CALIB.md), so every dimmer step stays in the pixels at full duty. Was DBV 3307 (984 cd/m²).
    let floor = HBM_NITS * (1. / (1 << 3) as f32);
    let (hbm, dbv, native) = panel_for(if want > floor { want } else { floor });
    (white, native * e_light(), hbm, dbv)
}

/// `brightness_f` for a panel known by Google's capability table: normal mode a power law (`gamma`) up to `top_nits` at DBV `top`, high brightness mode linear from there to `hbm_nits` at DBV 4095.
/// akita's AK3B by husky's law (owner, 2026-11-08: "Why are we restricting full power mode?"): the brightest white half the panel's peak (its high brightness mode), the panel following the brightness down to its floor, every finer step in the pixels.
fn capability(v: f32, top: u16, top_nits: f32, hbm_nits: f32, gamma: f32) -> (f32, f32, bool, u16) {
    let top_e = hbm_nits * e_light();
    let white = top_e * 0.5 * libm::exp2f(-v * (1. / (1 << 5) as f32));
    // WHY the floor (owner, 2026-11-08: "guess it goes the same for both"): never under an eighth of the panel's peak light (akita: 175 cd/m², about DBV 1590), as husky; the emission duty drops below about DBV 1280 on akita (photodiode, about 108 cd/m², where husky's drops too).
    // WHY the min: the panel has no more light than its peak, and the pixels carry what is asked above it (the law's headroom, as husky's `panel_for` ends at its top).
    let want = (white * 16.0).min(top_e) / e_light();
    let floor = hbm_nits * (1. / (1 << 3) as f32);
    let nits = if want > floor { want } else { floor };
    let hbm = nits > top_nits;
    let dbv = if hbm { (top as f32 + 1. + (nits - top_nits) * ((4095 - top - 1) as f32 / (hbm_nits - top_nits))) as u16 } else { (top as f32 * libm::powf(nits / top_nits, 1. / gamma)) as u16 };
    (white, nits * e_light(), hbm, dbv)
}

/// The illuminance's softness at zero, in lux (`paper_v`): a lux of 0 (a dark room) reads as 2^-5 lux (half the softness), a white of 0.01 cd/m², far under what the pixels can show at the panel's dimmest setting, so a dark room's screen is black; and never 0 itself, which has no logarithm.
pub const LUX_SOFT: f32 = 1. / (1 << 4) as f32;
/// The softness of the paper white's top, in 32nds of a stop (`paper_v`): an eighth of a stop.
pub const PAPER_TOP_SOFT: f32 = (1 << 2) as f32;

/// The paper white for an illuminance, in the stops' encoding (`brightness_f`: 32nds of a stop under the brightest slider white): the room's illuminance over π, up to the brightest white absolute has and no further (the owner, 2026-12-08: "paper should def max out where absolute does and have the high end rolloff so we don't crush highlights."), with no limit below.
/// Here, not in the display alone, because the sensors process works the panel's setting out from the same law (the file's first lines).
pub fn paper_v(lux: f32) -> f32 {
    let top = brightness_f(0.).0;
    // WHY the smooth positive part: the lux less the panel's own light can be under 0 (the leak's model over the counts), which has no logarithm; (x + √(x² + h²)) / 2 is the lux where it is well above `LUX_SOFT` and goes toward 0 smoothly under it, never reaching it.
    let lux = (lux + libm::sqrtf(lux * lux + LUX_SOFT * LUX_SOFT)) * 0.5;
    let v = -libm::log2f(lux * (1. / core::f32::consts::PI) / top) * (1 << 5) as f32;
    // WHY the same form at the top: the owner's limit above, a room brighter than absolute's brightest white (v under 0) shows that white and no more.
    // PROOF it is needed: without it a sunlit room asks `brightness_f` for a white past half the panel's peak, which its law has no headroom for, and the roll-off would hold every value near white at the peak (the crushed highlights he names).
    // The smooth positive part and not a clamp: the white against the room's light has no kink at the top (C∞); it is v to within an eighth of a 32nd one stop below the top, and 2 (a sixteenth of a stop under the top) where the room matches the top exactly.
    (v + libm::sqrtf(v * v + PAPER_TOP_SOFT * PAPER_TOP_SOFT)) * 0.5
}
