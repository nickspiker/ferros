//! Kist icons in the one icon format, and the display's bundle made from them.
//!
//! **The format** (owner, 2026-11-20: "I'd just use the exact same format and process as the Photon avatars so we have a consistent 256x256 g2t ... icon everywhere. friends, kists, except for pucks of course"): a Photon avatar's picture, tagged `g2t`.
//! - A complete VSF document, one section `image`: `pixels` (`v'a'`, an AV1 key frame, 256 x 256, 8 bits, VSF YCbCr 4:2:0 as Photon's avatars and vsf::image have it) and `encoding` (`a`, `g2t`): vsf's flat image section (`builders::compressed_image_encoded`), the form Photon keeps an avatar's picture in.
//! - Made by Photon's own avatar process, called as a library (photon_messenger::ui::avatar), never a second encoder here: the source's codes taken as VSF RGB as they stand (no ICC profile, no sRGB, nothing converted; owner, 2026-11-20: "Assign it VSF RGB g2t instead of sRGB"), the square taken, Lanczos-3 resized in linear VSF RGB to 256, kept out to the circle grown by 3 pixels and black past it (the circle is cut where it is drawn), gamma 2, then rav1e at Photon's settings (quantizer 32, speed 6).
//! - The square is the source's art ([`AvatarFrame::Art`]): the box of every pixel at least half opaque, made square about its centre, colour onto black by its opacity; for a picture with no alpha (a photo, Kūaha's lintel) that is the centred square, as a picked avatar.
//! - **What the codes mean**, chosen per icon (owner, 2026-11-20: "Assign it VSF RGB g2t instead of sRGB when you do the icon VSF generation"):
//!   - assigned (the default): the codes are VSF RGB `g2t`, so a code c holds atanh(c/256)² of diffuse white: codes above 194 are light above white, up to 3.28 stops at 255. Photon's resize runs in that light, and the icon's codes are the g2t of the resized light, so a picture its own size keeps its codes;
//!   - `--srgb`: the codes are the picture's profile's, or sRGB's without one, and are converted to VSF RGB by Photon's own avatar conversion (the profile, or sRGB's transfer and vsf's `SRGB2VSF_RGB`), nothing extended; the icon holds the g2t of that light and names no primaries, VSF RGB being untagged, so a device keeps its codes (owner, 2026-12-13);
//!   - `--gamma2`, with `--place` or `--srgb`: the icon holds the gamma 2 of the light and names no encoding either: VSF RGB gamma 2, the plain kind, with no tag at all (owner, 2026-12-13: "the OS needs to be able to handle the most common colour type there is. VSF RGB g2", "and do so with the tag missing"); a device takes it to g2t when it makes the icon's texels. Light above gamma 2's top code is cut (a converted sRGB white's green and blue, 1.03 and 1.09 of diffuse white);
//!   - `--extend`, with `--srgb`: the picture's sRGB numbers converted with their highlights extended, the owner's steps of 2026-11-24 (decurve, L = tan(x · π/2), the matrix, g2t), on the host; asked for by name, an icon at a time (owner, 2026-12-13: "for ones that have highlights do the extension but that's explicit and on a case by case basis"). It is what a device did to every assigned icon's texels until then, so Photon's, Mahere's and Lumis's are made again with it and keep their look;
//!   - `--g2-as-g2t`, with `--srgb`: the picture converted to VSF RGB gamma 2, and those codes assigned `g2t` (owner, 2026-12-13, of Photon's icon: "Photon assigns sRGB to the generated image, then converts to g2, then assigns g2t to extend highlights, then sets the center four pixels to MAX"): a code c that was (c/256)² of white is read as atanh(c/256)², so diffuse white's code 256 is the top and everything under it rises with it; a channel above diffuse white after the matrix (sRGB white's green and blue, 1.03 and 1.09) is at the top code by the encoder's cast;
//!   - `--peak`, with any mapping: the centre four pixels at the top code in all three channels, the brightest light the format holds (his word above);
//!   - `--peak-cross`, the same four pixels where the picture's brightest column meets its brightest row (Photon's cross of light crosses below the picture's centre; owner, 2026-12-13: "Move the dot");
//!   - no device converts a colour space: every icon made here is VSF RGB and names no primaries (owner, 2026-12-13: "ZERO sRGB code in ferros");
//!   - `--place`: the codes are VSF RGB gamma 2, (c/256)² of white, so the source's white is diffuse white and nothing is above it; the icon holds the g2t of that light;
//!   - `--assign-inside x,y,...`: assigned inside a polygon of the source's pixels and placed outside it, the two mixed across a feathered edge (Kūaha's lintel, owner 2026-11-20: the cosmos in the doorway assigned, the frame, wall and floor placed, by a mask).
//! - Photon's encoder writes a value v as the truncation of v x 255; VSF's codes are the value x 256, bucket bottom. So every value goes in as (v + 1/512) x 256/255, and the encoder's codes are VSF's, rounded.
//!
//! **The bundle** (the display's `icons.bin`, ICN3): each app's icon made as above (or taken as it is when its source already is one), decoded by Photon's decoder (the one Photon on ferros draws avatars with), then on the host, once, what the display draws: its codes as `g2t`, the inscribed circle cut with its exact coverage per pixel, and the photopic grey. So the display decodes nothing and draws exactly the pixels the AV1 icon holds.
//! - ICN3: b"ICN3", count (u8), size (u16 LE), then per icon size x size RGBA (straight alpha) followed by size x size grey, one byte each, the colours and the grey VSF RGB gamma2tanh codes (tanh(√L), 8 bits). The order is the map's (payloads/map `BUNDLED`): icon n is the n-th app, 0 none.
//! - The grey (for the map at rest, where colour means only "changed") is photopic luminance: VSF RGB to cone space by vsf's `VSF_RGB2LMS` (Stockman–Sharpe 10°), then CIE 170-2's V*₁₀ weights (`LMS2PHOTOPIC`): R 0.258, G 0.635, B 0.107, E white exactly 1.
//! - Beside it `<name>.vsf` per app (its icon) and `sheet.vsf`, the colours over the greys on black as one VSF visual (8-bit `g2t` plane) Opsin opens.
//!
//! Usage:
//! - `app-icons icon <source> <out.vsf> [--srgb | --place | --assign-inside x,y,x,y,...] [--inset N]`: one icon (JPEG, PNG, WebP, TIFF; or a 256 x 256 VSF picture of codes such as Opsin's orb, which enters at the stage Photon's resize leaves, its codes read as the icon's are).
//! - `app-icons compare <out.vsf> <icon.vsf>...`: the icons side by side, each cut to its circle on black, as one VSF visual (8-bit `g2t`) for Opsin.
//! - `app-icons bundle <out dir>`: every app's icon and the bundle.
use photon_messenger::ui::avatar::{decode_avatar, encode_avatar_rgb_f32, image_to_avatar_rgb_f32_framed, AvatarCodes, AvatarFrame, AVATAR_SIZE};
use std::{env, fs, path::Path, process};
use vsf::colour::convert::{apply_matrix_3x3_f32, delinearize_gamma2tanh_u8_f32, linearize_gamma2tanh_u8_f32};
use vsf::colour::spectral::constants::{LMS2PHOTOPIC, VSF_RGB2LMS};
use vsf::file_format::{VsfHeader, VsfSection};
use vsf::visual::{Encoding, Plane, Primaries, Visual};
use vsf::{BitPackedTensor, VsfType};

const SIZE: usize = AVATAR_SIZE;
const CODE: &str = "/mnt/Harbor/Code";

/// The map's apps, in its order (payloads/map `BUNDLED`), and where each keeps its icon's source: an image made into an icon here, or an icon already (Kūaha's, final, kept in its own repo).
const APPS: [(&str, &str); 6] = [
    // Photon's logo (owner, 2026-11-20: "logo original.jpeg" is Photon's icon).
    ("Photon", "photon/assets/logo original.jpeg"),
    ("Mahere", "mahere/installers/icon-1024.png"),
    ("Lumis", "lumis/app/src/main/res/mipmap-xxxhdpi/ic_launcher_round.webp"),
    ("Opsin", "opsin/assets/opsin_orb.vsf"),
    // The present stage's test screen (payloads/ramps): its bands, as an icon.
    ("Ramps", "ferros/assets/ramps-icon.png"),
    // The device's own circle (SHELL.md), ferros's mark, is not here: the display draws it from logo.vsf's geometry at any size (draw::logo), as the number one past the bundle, 7.
    ("Kuaha", "kuaha/assets/icon.vsf"),
];

fn fail(msg: String) -> ! {
    eprintln!("app-icons: {msg}");
    process::exit(1);
}

/// What the source's codes mean (module docs).
#[derive(Clone, PartialEq)]
enum Mapping {
    /// VSF RGB `g2t`.
    Assign,
    /// VSF RGB gamma 2.
    Place,
    /// Its profile's, or sRGB's without one: converted to VSF RGB (`--srgb`).
    Convert,
    /// sRGB numbers converted to VSF RGB with their highlights extended (`--srgb --extend`).
    ConvertExtended,
    /// Converted to VSF RGB gamma 2, those codes assigned `g2t` (`--srgb --g2-as-g2t`).
    ConvertAssigned,
    /// Assigned inside a polygon of the source's pixels, placed outside it, with a feathered edge between ([`assign_mask`]).
    AssignInside(Vec<(f32, f32)>),
}

/// The feather's width, source pixels: the Gaussian's σ the polygon's inside is blurred by, so its edge is erf(d / (σ√2)) of the distance d across it, about 2.6 σ from 10 to 90 % (5 pixels at σ = 2).
const FEATHER: f32 = (1 << 1) as f32;

/// Whether (x, y) is inside the polygon (even-odd crossings of a ray toward +x).
fn inside(poly: &[(f32, f32)], x: f32, y: f32) -> bool {
    let mut odd = false;
    for k in 0..poly.len() {
        let ((x0, y0), (x1, y1)) = (poly[k], poly[(k + 1) % poly.len()]);
        if (y0 > y) != (y1 > y) && x < x0 + (y - y0) * (x1 - x0) / (y1 - y0) {
            odd = !odd;
        }
    }
    odd
}

/// How much of the assigned mapping each of the icon's pixels takes (0 placed, 1 assigned), from a polygon in the source's pixels (owner, 2026-11-20, Kūaha's lintel: the cosmos in the doorway assigned, its highlights unrolled; the frame, wall and floor placed; "a mask over a brightness blend").
/// The polygon's inside, sampled at every source pixel of Photon's square, blurred by a Gaussian of σ [`FEATHER`], then averaged over each icon pixel's block. The edge is a C∞ sigmoid of the distance across it (erf, the Gaussian's integral), with no clamp and no step; unlike a sigmoid of the distance to the nearest edge, it has no kink where two edges' nearest regions meet, at the corners.
/// The square is Photon's for a source without alpha, the centred one; a source with alpha (whose square is its art's) is refused, as its square is not known here.
fn assign_mask(path: &Path, poly: &[(f32, f32)]) -> Vec<f32> {
    use image::ImageDecoder;
    let decoder = image::ImageReader::open(path).and_then(|r| r.with_guessed_format()).map_err(|e| e.to_string()).and_then(|r| r.into_decoder().map_err(|e| e.to_string())).unwrap_or_else(|e| fail(format!("{}: {e}", path.display())));
    if decoder.color_type().has_alpha() {
        fail(format!("{}: a source with alpha frames by its art, so a polygon in its pixels has no known place in the icon", path.display()));
    }
    let (w, h) = decoder.dimensions();
    let side = w.min(h) as usize;
    let (ox, oy) = (((w as usize - side) / 2) as f32, ((h as usize - side) / 2) as f32);
    // The kernel, out to 4 σ each side, and the inside sampled that far past the square, so the blur needs no edge rule.
    let r = (4. * FEATHER).ceil() as usize;
    let kernel: Vec<f32> = (0..2 * r + 1).map(|i| (-((i as f32 - r as f32).powi(2)) / (2. * FEATHER * FEATHER)).exp()).collect();
    let sum: f32 = kernel.iter().sum();
    let kernel: Vec<f32> = kernel.iter().map(|k| k / sum).collect();
    let n = side + 2 * r;
    let mut ind = vec![0f32; n * n];
    for j in 0..n {
        for i in 0..n {
            let (x, y) = (ox + i as f32 - r as f32 + 0.5, oy + j as f32 - r as f32 + 0.5);
            ind[j * n + i] = inside(poly, x, y) as u32 as f32;
        }
    }
    // Separable: rows over the padded grid, then columns into the square.
    let mut rows = vec![0f32; n * side];
    for j in 0..n {
        for i in 0..side {
            rows[j * side + i] = (0..2 * r + 1).map(|k| kernel[k] * ind[j * n + i + k]).sum();
        }
    }
    let mut blurred = vec![0f32; side * side];
    for j in 0..side {
        for i in 0..side {
            blurred[j * side + i] = (0..2 * r + 1).map(|k| kernel[k] * rows[(j + k) * side + i]).sum();
        }
    }
    // Each icon pixel: the mean over the source pixels it covers.
    let mut m = vec![0f32; SIZE * SIZE];
    for y in 0..SIZE {
        let (y0, y1) = (y * side / SIZE, (y + 1) * side / SIZE);
        for x in 0..SIZE {
            let (x0, x1) = (x * side / SIZE, (x + 1) * side / SIZE);
            let mut acc = 0.;
            for j in y0..y1 {
                for i in x0..x1 {
                    acc += blurred[j * side + i];
                }
            }
            m[y * SIZE + x] = acc / ((y1 - y0) * (x1 - x0)) as f32;
        }
    }
    m
}

/// A polygon from the command line: `x,y,x,y,...`, at least three points, in the source's pixels.
fn parse_polygon(s: &str) -> Vec<(f32, f32)> {
    let v: Vec<f32> = s.split(',').map(|t| t.trim().parse().unwrap_or_else(|_| fail(format!("--assign-inside: {t:?} is not a number")))).collect();
    if v.len() < 6 || v.len() % 2 != 0 {
        fail("--assign-inside takes x,y pairs, at least three".to_string());
    }
    v.chunks(2).map(|p| (p[0], p[1])).collect()
}

/// The `image` section of a VSF image document, by its table of contents.
fn image_section(doc: &[u8]) -> Result<VsfSection, String> {
    let (header, _) = VsfHeader::decode(doc)?;
    let entry = header.fields.iter().find(|f| f.name == "image").ok_or("no `image` section")?;
    let mut at = entry.offset_bytes;
    VsfSection::parse(doc, &mut at)
}

/// What a VSF image source holds: an icon's AV1 and its encoding, or plain gamma 2 codes (a `t_u3` tensor [h, w, 3], Opsin's orb).
enum VsfSource {
    Icon(Vec<u8>, Encoding),
    Codes(usize, usize, Vec<u8>),
}

fn read_vsf_source(doc: &[u8]) -> Result<VsfSource, String> {
    let s = image_section(doc)?;
    let mut encoding = Encoding::Gamma2;
    let mut found = None;
    for f in &s.fields {
        for v in &f.values {
            match v {
                VsfType::a(t) if f.name == "encoding" => encoding = Encoding::parse(t).map_err(|e| format!("encoding: {e}"))?,
                VsfType::v(b'a', av1) if found.is_none() => found = Some(VsfSource::Icon(av1.clone(), Encoding::Gamma2)),
                VsfType::t_u3(t) if found.is_none() && t.shape.len() == 3 && t.shape[2] == 3 => found = Some(VsfSource::Codes(t.shape[1], t.shape[0], t.data.clone())),
                _ => {}
            }
        }
    }
    match found.ok_or("no AV1 or [h, w, 3] tensor in the `image` section")? {
        VsfSource::Icon(av1, _) => {
            if !encoding.is_vsf() {
                return Err(format!("encoding `{}`: an icon is VSF RGB", encoding.as_str()));
            }
            Ok(VsfSource::Icon(av1, encoding))
        }
        VsfSource::Codes(w, h, px) if encoding == Encoding::Gamma2 => Ok(VsfSource::Codes(w, h, px)),
        VsfSource::Codes(..) => Err(format!("a `{}` tensor: only gamma 2 codes enter as a prepared picture", encoding.as_str())),
    }
}

/// Photon's prepared picture (256 x 256, the gamma 2 of the light in VSF RGB, f32, black past the circle grown by 3 pixels) from a source whose codes mean `codes` (G2t or Gamma2), its art's square cut by `inset` 1024ths of its side at each edge (0: none).
fn prepare(path: &Path, codes: AvatarCodes, inset: u16) -> Vec<f32> {
    let bytes = fs::read(path).unwrap_or_else(|e| fail(format!("{}: {e}", path.display())));
    if !bytes.starts_with("RÅ<".as_bytes()) {
        // The art's square, cut by `inset` 1024ths of its side at each edge when asked (`--inset`, Photon's `AvatarFrame::ArtInset`: before its one resize).
        let frame = if inset == 0 { AvatarFrame::Art } else { AvatarFrame::ArtInset(inset) };
        return image_to_avatar_rgb_f32_framed(&bytes, frame, codes).unwrap_or_else(|e| fail(format!("{}: {e}", path.display())));
    }
    // A VSF picture of codes already 256 square is what Photon's resize leaves; it enters there, its codes read as `codes` says, with the same black past the grown circle.
    let (w, h, px) = match read_vsf_source(&bytes).unwrap_or_else(|e| fail(format!("{}: {e}", path.display()))) {
        VsfSource::Codes(w, h, c) => (w, h, c),
        VsfSource::Icon(..) => fail(format!("{}: already an icon", path.display())),
    };
    if (w, h) != (SIZE, SIZE) {
        fail(format!("{}: a VSF source is {w} x {h}; only {SIZE} square enters without Photon's resize", path.display()));
    }
    let half = (SIZE / 2) as f32;
    let keep2 = (half + 3.) * (half + 3.);
    let mut out = vec![0f32; SIZE * SIZE * 3];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let (dx, dy) = (x as f32 + 0.5 - half, y as f32 + 0.5 - half);
            if dx * dx + dy * dy <= keep2 {
                let at = (y * SIZE + x) * 3;
                for c in 0..3 {
                    // The gamma 2 of the code's light: the code over 256 itself for gamma 2, its atanh for g2t.
                    let s = px[at + c] as f32 / 256.;
                    out[at + c] = if codes == AvatarCodes::G2t { s.atanh() } else { s };
                }
            }
        }
    }
    out
}

/// The owner's highlight extension (2026-11-24): sRGB's linear light x, 0 to 1, as unbounded light L = tan(x · π/2), so sRGB's white is light without end and g2t's tanh brings it back to the top code; nothing clips, and no white is balanced.
/// In f64: f32's π/2 rounds up past the true π/2, where tan turns a huge negative, while f64's rounds down, where tan(π/2) is 1.6 × 10^16, positive and finite.
fn extend_tan(x: f64) -> f64 {
    (x * std::f64::consts::FRAC_PI_2).tan()
}

/// The comparison extension (`looks`): g2t's exact inverse of x's gamma 2, L = atanh(√x)², so a grey keeps the gamma 2 code it had and only highlights and hue differ.
fn extend_g2t_inverse(x: f64) -> f64 {
    let a = x.sqrt().atanh();
    a * a
}

/// An sRGB triple, each its code over 256, as the g2t of its light in VSF RGB with its highlights extended by `extend`, the owner's steps (2026-11-24): "2. Decurve to sRGB linear x, in 0..1, float. 3. Extend the highlights: L = tan(x · π/2), so x = 1 → ∞ (white), all in float. 4. Convert sRGB primaries to VSF RGB linear with the matrix, in float. 5. Encode g2t properly: code = tanh(sqrt(L))".
/// sRGB is only the space a picture arrives in (the owner's exception for decoding foreign pictures at ingest): decoded once, here on the host, never encoded to, and never on a device.
/// Step 4 is vsf's `SRGB2VSF_RGB`, every entry positive, so light of any size, even infinite, stays light of the same sign; step 5's tanh of an infinite root is 1.
#[allow(deprecated)]
fn srgb_extended(c: [f32; 3], extend: impl Fn(f64) -> f64) -> [f32; 3] {
    // The code over 255 is sRGB's value (the picture's codes came as codes over 256, VSF's reading).
    let l = c.map(|v| extend(vsf::colour::legacy::convert::linearize_srgb(v * (256. / 255.)) as f64) as f32);
    apply_matrix_3x3_f32(&vsf::colour::legacy::constants::SRGB2VSF_RGB, &l).map(|v| v.sqrt().tanh())
}

/// [`srgb_extended`] on 8-bit codes, to g2t's 8-bit codes (vsf's encode, the top code the bucket of all light from about 9.6 times diffuse white up), for `looks`.
#[allow(deprecated)]
fn from_srgb_extended(c: [u8; 3], extend: impl Fn(f64) -> f64) -> [u8; 3] {
    let l = c.map(|v| extend(vsf::colour::legacy::convert::linearize_srgb_u8(v) as f64) as f32);
    apply_matrix_3x3_f32(&vsf::colour::legacy::constants::SRGB2VSF_RGB, &l).map(delinearize_gamma2tanh_u8_f32)
}

/// Where `--peak` and `--peak-cross` put the four pixels at the top code (`make_icon`).
#[derive(Clone, Copy)]
enum Peak {
    Centre,
    Cross,
}

/// One icon from its source: Photon's prepared picture with the codes read as the mapping says (module docs), the g2t of its light, Photon's AV1 encoder, vsf's flat image section tagged `g2t`.
fn make_icon(path: &Path, mapping: &Mapping, primaries: Option<Primaries>, inset: u16, gamma2: bool, peak: Option<Peak>) -> Vec<u8> {
    // Photon's values are √L (the gamma 2 of the light), so the g2t of the light, tanh(√L), is tanh of the value; a gamma 2 icon (`--gamma2`) holds the value itself.
    let g2t = |codes: AvatarCodes| -> Vec<f32> { prepare(path, codes, inset).into_iter().map(|v| if gamma2 { v } else { v.tanh() }).collect() };
    let mut px = match mapping {
        Mapping::Assign => g2t(AvatarCodes::G2t),
        Mapping::Place => g2t(AvatarCodes::Gamma2),
        // Photon's own conversion, the one a picked avatar takes: the picture's ICC profile, or sRGB's transfer and vsf's `SRGB2VSF_RGB` without one, then its resize in that light. Nothing is extended and nothing clipped: sRGB's white is D65, (0.91, 1.03, 1.09) of diffuse white in VSF RGB, which `g2t` holds and gamma 2's top code would not.
        Mapping::Convert => g2t(AvatarCodes::Profile),
        // The owner's steps of 2026-11-24, here on the host and nowhere on a device (2026-12-13: "ZERO sRGB code in ferros"; "for ones that have highlights do the extension but that's explicit and on a case by case basis"), on each pixel of the picture Photon resized with its codes taken as they stand: the value's tanh is the sRGB code over 256 again, which goes thru [`srgb_extended`]. These are the steps a device ran on every such icon's texels from 2026-11-24 until then, so an icon made again this way keeps the look it had.
        Mapping::ConvertExtended => {
            if gamma2 {
                fail("--extend holds light above diffuse white, which gamma 2 cannot: without --gamma2".to_string());
            }
            let c = g2t(AvatarCodes::G2t);
            c.chunks_exact(3).flat_map(|p| srgb_extended([p[0], p[1], p[2]], extend_tan)).collect()
        }
        // The owner's steps for Photon's icon (2026-12-13): Photon's conversion gives √L, the gamma 2 of the light in VSF RGB, and that value is the icon's `g2t` code as it stands. A value past 1 (light above diffuse white after the matrix) is held at the top code by the encoder's cast.
        Mapping::ConvertAssigned => prepare(path, AvatarCodes::Profile, inset),
        Mapping::AssignInside(poly) => {
            // The mask's share of the assigned picture, the rest of the placed one.
            let (a, p, mask) = (g2t(AvatarCodes::G2t), g2t(AvatarCodes::Gamma2), assign_mask(path, poly));
            (0..a.len()).map(|i| mask[i / 3] * a[i] + (1. - mask[i / 3]) * p[i]).collect()
        }
    };
    // The peak: four pixels, a 2 by 2 block, at the top code in all three channels. The picture is SIZE square, three values a pixel.
    if let Some(peak) = peak {
        let n = SIZE as usize;
        let sum = |x: usize, y: usize| px[(y * n + x) * 3..(y * n + x) * 3 + 3].iter().sum::<f32>();
        let (x0, y0) = match peak {
            // `--peak`: the four about the picture's centre, rows and columns SIZE/2 − 1 and SIZE/2.
            Peak::Centre => (n / 2 - 1, n / 2 - 1),
            // `--peak-cross` (owner, 2026-12-13, of Photon's: "the center of the cross is below center, whoops ... Move the dot"): where the two arms of a cross of light meet, and of the 2 by 2 blocks that hold that pixel the brightest.
            // The arms are first found as the column and the row with the most light along them. An arm may bend (Photon's across one is an arc, 7 rows lower at the picture's sides than where it crosses the upright), so the sum's row lies past the crossing (owner, 2026-12-13, of the dot placed by the sums alone: "still low 1-2 px"): the crossing's row is the brightest pixel along the upright arm's column, and its column the brightest along that row.
            Peak::Cross => {
                let best = |of: &dyn Fn(usize) -> f32| (0..n).max_by(|&a, &b| of(a).total_cmp(&of(b))).unwrap();
                let col = best(&|x| (0..n).map(|y| sum(x, y)).sum());
                let row = best(&|y| sum(col, y));
                let col = best(&|x| sum(x, row));
                // WHY the ranges: the brightest column or row may be the picture's first or last, and a block of two needs both of its columns and rows inside the picture; the candidates are the blocks that start one before the pixel and at it, kept where they fit.
                let starts = |c: usize| [c.wrapping_sub(1), c].into_iter().filter(move |&a| a < n - 1);
                starts(row).flat_map(|y| starts(col).map(move |x| (x, y))).max_by(|&(ax, ay), &(bx, by)| (sum(ax, ay) + sum(ax + 1, ay) + sum(ax, ay + 1) + sum(ax + 1, ay + 1)).total_cmp(&(sum(bx, by) + sum(bx + 1, by) + sum(bx, by + 1) + sum(bx + 1, by + 1)))).unwrap()
            }
        };
        eprintln!("the peak: columns A#{x0} and A#{}, rows A#{y0} and A#{} of A#{n} (the centre's are A#{} and A#{})", x0 + 1, y0 + 1, n / 2 - 1, n / 2);
        for (y, x) in [(y0, x0), (y0, x0 + 1), (y0 + 1, x0), (y0 + 1, x0 + 1)] {
            px[(y * n + x) * 3..(y * n + x) * 3 + 3].fill(1.);
        }
    }
    // Into Photon's encoder, which truncates v x 255, as VSF's codes (v x 256, rounded): module docs.
    for v in px.iter_mut() {
        *v = (*v + 1. / ((1 << 9) as f32)) * (256. / 255.);
    }
    let av1 = encode_avatar_rgb_f32(&px).unwrap_or_else(|e| fail(format!("{}: {e}", path.display())));
    icon_doc(av1, primaries, gamma2).unwrap_or_else(|e| fail(format!("{}: {e}", path.display())))
}

/// An icon document: vsf's flat image section (`pixels` the AV1, `encoding` `g2t`) and, when the icon says what its codes are, `primaries` (vsf::visual `Primaries`' word; owner, 2026-11-24: Kūaha's and Aemulus's say `vsf`, kept as they are; an icon naming none is taken as the source's sRGB numbers and converted on the device, ferros_kept::icon `Source`).
fn icon_doc(av1: Vec<u8>, primaries: Option<Primaries>, gamma2: bool) -> Result<Vec<u8>, String> {
    let mut fields = vec![("pixels".to_string(), VsfType::v(b'a', av1))];
    // Gamma 2 is VSF RGB's untagged encoding (vsf's rule, ferros_kist `icon_from`): only another is named.
    if !gamma2 {
        fields.push(("encoding".to_string(), VsfType::a(vsf::Ascii::new(Encoding::Gamma2Tanh.as_str()).map_err(|e| format!("encoding: {e}"))?)));
    }
    if let Some(p) = primaries {
        fields.push(("primaries".to_string(), VsfType::a(vsf::Ascii::new(p.as_str()).map_err(|e| format!("primaries: {e}"))?)));
    }
    vsf::vsf_builder::VsfBuilder::new().provenance_only().add_section("image", fields).build()
}

/// An icon document decoded by Photon's decoder to `g2t` codes, RGB, 256 square: an untagged (gamma 2) icon's codes are taken to `g2t` (bucket bottom to light, then the 8-bit `g2t` code).
fn decode_icon(doc: &[u8], name: &str) -> Vec<u8> {
    let (av1, encoding) = match read_vsf_source(doc).unwrap_or_else(|e| fail(format!("{name}: {e}"))) {
        VsfSource::Icon(a, e) => (a, e),
        VsfSource::Codes(..) => fail(format!("{name}: not an icon (no AV1)")),
    };
    let (w, h, rgb) = decode_avatar(&av1).unwrap_or_else(|e| fail(format!("{name}: {e}")));
    if (w, h) != (SIZE, SIZE) {
        fail(format!("{name}: an icon is {SIZE} square, this one {w} x {h}"));
    }
    match encoding {
        Encoding::Gamma2Tanh => rgb,
        Encoding::Gamma2 => rgb.iter().map(|&c| delinearize_gamma2tanh_u8_f32((c as f32 / 256.) * (c as f32 / 256.))).collect(),
        e => fail(format!("{name}: a `{}` icon", e.as_str())),
    }
}

/// The share of each pixel inside the inscribed circle, measured on a 16 x 16 grid.
fn coverage() -> Vec<f32> {
    let r = SIZE as f32 / 2.;
    let mut k = vec![0f32; SIZE * SIZE];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let mut inside = 0;
            for j in 0..16 {
                for i in 0..16 {
                    let (dx, dy) = (x as f32 + (i as f32 + 0.5) / 16. - r, y as f32 + (j as f32 + 0.5) / 16. - r);
                    inside += (dx * dx + dy * dy <= r * r) as u32;
                }
            }
            k[y * SIZE + x] = inside as f32 / 256.;
        }
    }
    k
}

/// Photopic luminance of linear VSF RGB, E white = 1: cone space by vsf's matrix, applied as vsf lays it out (column-major, a column per primary), then the V*₁₀ weights. vsf's own `vsf_rgb_to_photopic_f32` reads the same matrix by rows and weights red 0.61, blue 0.008 (2026-10-21, reported, not yet fixed there).
fn photopic(rgb: [f32; 3]) -> f32 {
    let lms = apply_matrix_3x3_f32(&VSF_RGB2LMS, &rgb);
    let white = apply_matrix_3x3_f32(&VSF_RGB2LMS, &[1.; 3]);
    let y = |v: [f32; 3]| LMS2PHOTOPIC[0] * v[0] + LMS2PHOTOPIC[1] * v[1] + LMS2PHOTOPIC[2] * v[2];
    y(lms) / y(white)
}

/// `g2t` codes over black at coverage `k`: the light times k, encoded again.
fn over_black(code: u8, k: f32) -> u8 {
    delinearize_gamma2tanh_u8_f32(linearize_gamma2tanh_u8_f32(code) * k)
}

/// A picture of `w` x `h` `g2t` codes (RGB interleaved) as a VSF visual: one still, an 8-bit planar `g2t` plane in VSF RGB, which Opsin opens.
fn write_visual(out: &Path, w: usize, h: usize, rgb: &[u8]) {
    let mut planar = vec![0u8; w * h * 3];
    for i in 0..w * h {
        for c in 0..3 {
            planar[c * w * h + i] = rgb[i * 3 + c];
        }
    }
    let plane = Plane::encoded("b0", "s0", w, h, Primaries::Vsf, Encoding::Gamma2Tanh, BitPackedTensor::pack_u8(8, vec![3, h, w], &planar));
    let doc = Visual::still(plane, None, None, &[]).write().unwrap_or_else(|e| fail(format!("{}: {e}", out.display())));
    fs::write(out, doc).unwrap_or_else(|e| fail(format!("{}: {e}", out.display())));
}

fn icon_cmd(args: &[String]) {
    let mut mapping = Mapping::Assign;
    let mut primaries = None;
    let mut inset: u16 = 0;
    let mut gamma2 = false;
    let mut extend = false;
    let mut as_g2t = false;
    let mut peak: Option<Peak> = None;
    let mut rest: Vec<&String> = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--place" => mapping = Mapping::Place,
            "--srgb" => mapping = Mapping::Convert,
            "--gamma2" => gamma2 = true,
            "--extend" => extend = true,
            "--g2-as-g2t" => as_g2t = true,
            "--peak" => peak = Some(Peak::Centre),
            "--peak-cross" => peak = Some(Peak::Cross),
            // `--inset N`: the art's square cut by N 1024ths of its side at each edge (Lumis's, 2026-11-24, the owner: "crop 3% off the edges, the border is showing": 31).
            "--inset" => inset = it.next().and_then(|n| n.parse().ok()).unwrap_or_else(|| usage()),
            "--primaries" => primaries = Some(Primaries::parse(it.next().unwrap_or_else(|| usage())).unwrap_or_else(|e| fail(format!("--primaries: {e}")))),
            "--assign-inside" => mapping = Mapping::AssignInside(parse_polygon(it.next().unwrap_or_else(|| usage()))),
            _ => rest.push(a),
        }
    }
    let [src, out] = rest[..] else { usage() };
    // What an icon's tags say (owner, 2026-12-13: "VSF RGB g2 is untagged ... anything else NEEDS a tag ... We gotta tag that shit man"): every icon made here is VSF RGB and names no primaries; one holding light above diffuse white says `g2t`, and gamma 2 (`--gamma2`) names no encoding, an icon with no tag at all. A device converts no colour space (ferros_kept::icon), so a picture in sRGB is converted here, by `--srgb`.
    // The extension is asked for by name, an icon at a time, and only of a converted picture.
    if extend {
        if mapping != Mapping::Convert {
            fail("--extend goes with --srgb: it extends an sRGB picture's highlights as it is converted".to_string());
        }
        mapping = Mapping::ConvertExtended;
    }
    if as_g2t {
        if mapping != Mapping::Convert {
            fail("--g2-as-g2t goes with --srgb alone: the converted picture's gamma 2 codes are assigned g2t, one extension and not two".to_string());
        }
        mapping = Mapping::ConvertAssigned;
    }
    // WHY refused: an assigned picture holds light above diffuse white, which gamma 2's top code would cut.
    if gamma2 && !matches!(mapping, Mapping::Place | Mapping::Convert) {
        fail("--gamma2 goes with --place or --srgb: an assigned or extended icon holds light above diffuse white, which gamma 2 cannot".to_string());
    }
    if peak.is_some() && gamma2 {
        fail("--peak is light above diffuse white, which gamma 2 cannot hold: without --gamma2".to_string());
    }
    let doc = make_icon(Path::new(src), &mapping, primaries, inset, gamma2, peak);
    fs::write(out, &doc).unwrap_or_else(|e| fail(format!("{out}: {e}")));
    let how = match mapping {
        Mapping::Assign => "codes as g2t",
        Mapping::Place => "codes as gamma 2, white at diffuse white",
        Mapping::Convert => "its profile's codes, or sRGB's, converted to VSF RGB",
        Mapping::ConvertExtended => "sRGB numbers converted to VSF RGB, highlights extended (tan)",
        Mapping::ConvertAssigned => "converted to VSF RGB gamma 2, those codes assigned g2t",
        Mapping::AssignInside(_) => "codes as g2t inside the polygon, as gamma 2 outside",
    };
    println!("app-icons: {src} -> {out} ({} bytes, {SIZE} x {SIZE} AV1, {}, primaries {}; {how})", doc.len(), if gamma2 { "gamma 2 (untagged)" } else { "g2t" }, primaries.map_or("VSF RGB (untagged)", |p| p.as_str()));
}

fn compare_cmd(args: &[String]) {
    let [out, icons @ ..] = args else { usage() };
    if icons.is_empty() {
        usage();
    }
    let gap = SIZE >> 5;
    let (w, h) = (icons.len() * (SIZE + gap) + gap, SIZE + 2 * gap);
    let mut rgb = vec![0u8; w * h * 3];
    let k = coverage();
    for (n, path) in icons.iter().enumerate() {
        let doc = fs::read(path).unwrap_or_else(|e| fail(format!("{path}: {e}")));
        let codes = decode_icon(&doc, path);
        for y in 0..SIZE {
            for x in 0..SIZE {
                let (i, at) = (y * SIZE + x, ((gap + y) * w + gap + n * (SIZE + gap) + x) * 3);
                for c in 0..3 {
                    rgb[at + c] = over_black(codes[i * 3 + c], k[i]);
                }
            }
        }
    }
    write_visual(Path::new(out), w, h, &rgb);
    println!("app-icons: {} icons side by side -> {out}", icons.len());
}

/// `tag <in.vsf> <out.vsf> --primaries <p>`: an icon document again with `primaries` set, its AV1 and encoding as they were (Kūaha's, owner 2026-11-24: "I like that one the way it is").
fn tag_cmd(args: &[String]) {
    let [src, out, flag, p] = args else { usage() };
    if flag != "--primaries" {
        usage();
    }
    let p = Primaries::parse(p).unwrap_or_else(|e| fail(format!("--primaries: {e}")));
    let doc = fs::read(src).unwrap_or_else(|e| fail(format!("{src}: {e}")));
    let av1 = match read_vsf_source(&doc).unwrap_or_else(|e| fail(format!("{src}: {e}"))) {
        VsfSource::Icon(a, Encoding::Gamma2Tanh) => a,
        _ => fail(format!("{src}: not a g2t icon")),
    };
    let tagged = icon_doc(av1, Some(p), false).unwrap_or_else(|e| fail(format!("{out}: {e}")));
    fs::write(out, &tagged).unwrap_or_else(|e| fail(format!("{out}: {e}")));
    println!("app-icons: {src} -> {out} (primaries {})", p.as_str());
}

/// `looks <out.vsf> <name>=<path>[:keep|:gamma2]...`: three rows, each icon cut to its circle on black, as one VSF visual (8-bit `g2t`): the gamma 2 build (7c76fd89: vsf's colorimetric `SRGB2VSF_RGB`, then gamma 2, each value cast as it came); the owner's highlight extension (`from_srgb_extended` here, what `icon --srgb --extend` makes: L = tan(x · π/2), the matrix, g2t); and the comparison extension (`extend_g2t_inverse`: L = atanh(√x)², a grey keeping its gamma 2 code).
/// `:keep` an icon kept as it is (Kūaha's, `primaries: vsf`); `:gamma2` a VSF RGB gamma 2 source picture (Aemulus's, already through the owner's steps 1 to 3 by its own tool): before, the `--place` icon made of it, after, its codes assigned as they stand (`icon <source> <out> --primaries vsf`), what an sRGB picture becomes thru `--srgb --extend`.
fn looks_cmd(args: &[String]) {
    let [out, icons @ ..] = args else { usage() };
    if icons.is_empty() {
        usage();
    }
    let gap = SIZE >> 5;
    let (w, h) = (icons.len() * (SIZE + gap) + gap, 3 * SIZE + 4 * gap);
    let mut rgb = vec![0u8; w * h * 3];
    let k = coverage();
    for (n, arg) in icons.iter().enumerate() {
        let (name, rest) = arg.split_once('=').unwrap_or_else(|| usage());
        let (path, how) = rest.split_once(':').unwrap_or((rest, ""));
        let doc = fs::read(path).unwrap_or_else(|e| fail(format!("{path}: {e}")));
        let (before, after, inverse): (Vec<u8>, Vec<u8>, Vec<u8>) = match how {
            "gamma2" => {
                let px = match read_vsf_source(&doc).unwrap_or_else(|e| fail(format!("{path}: {e}"))) {
                    VsfSource::Codes(..) => prepare(Path::new(path), AvatarCodes::Gamma2, 0),
                    VsfSource::Icon(..) => fail(format!("{path}: :gamma2 takes a gamma 2 source picture")),
                };
                let kept: Vec<u8> = px.iter().map(|&v| (v * 256.) as u8).collect();
                (kept.clone(), kept.clone(), kept)
            }
            "keep" => {
                let c = decode_icon(&doc, path);
                (c.clone(), c.clone(), c)
            }
            "" => {
                let c = decode_icon(&doc, path);
                let (mut b, mut a, mut v) = (Vec::with_capacity(c.len()), Vec::with_capacity(c.len()), Vec::with_capacity(c.len()));
                for p in c.chunks_exact(3) {
                    let t = [p[0], p[1], p[2]];
                    // The gamma 2 build on the Pro now, for the comparison only.
                    #[allow(deprecated)]
                    let s = t.map(vsf::colour::legacy::convert::linearize_srgb_u8);
                    let l = apply_matrix_3x3_f32(&vsf::colour::legacy::constants::SRGB2VSF_RGB, &s);
                    b.extend(l.map(|x| (x.sqrt() * 256.) as u8));
                    a.extend_from_slice(&from_srgb_extended(t, extend_tan));
                    v.extend_from_slice(&from_srgb_extended(t, extend_g2t_inverse));
                }
                let white = |x: &[u8]| x.chunks_exact(3).zip(&k).filter(|(p, kk)| **kk >= 1. && p.iter().all(|&q| q == 255)).count();
                println!("  {name}: pixels at code 255 in all three: on the Pro now {}, tan {}, atanh {} (of {} inside)", white(&b), white(&a), white(&v), k.iter().filter(|&&kk| kk >= 1.).count());
                (b, a, v)
            }
            _ => usage(),
        };
        for (row, codes) in [&before, &after, &inverse].into_iter().enumerate() {
            for y in 0..SIZE {
                for x in 0..SIZE {
                    let (i, at) = (y * SIZE + x, ((gap + row * (SIZE + gap) + y) * w + gap + n * (SIZE + gap) + x) * 3);
                    for c in 0..3 {
                        rgb[at + c] = over_black(codes[i * 3 + c], k[i]);
                    }
                }
            }
        }
        // How far the two rows are apart inside the circle, per channel: the mean and the most of |after − before| in codes, and the mean code of each.
        let mut stat = [(0f64, 0u8, 0f64, 0f64); 3];
        let mut n_in = 0f64;
        for i in 0..SIZE * SIZE {
            if k[i] < 1. {
                continue;
            }
            n_in += 1.;
            for c in 0..3 {
                let (b, a) = (before[i * 3 + c], after[i * 3 + c]);
                let d = b.abs_diff(a);
                stat[c].0 += d as f64;
                stat[c].1 = stat[c].1.max(d);
                stat[c].2 += b as f64;
                stat[c].3 += a as f64;
            }
        }
        let line: Vec<String> = ["R", "G", "B"].iter().zip(stat).map(|(ch, (sum, most, b, a))| format!("{ch} mean |diff| {:.1} most {most}, mean code {:.1} -> {:.1}", sum / n_in, b / n_in, a / n_in)).collect();
        println!("  {name}: {path}{}; {}", if how.is_empty() { String::new() } else { format!(" ({how})") }, line.join("; "));
    }
    write_visual(Path::new(out), w, h, &rgb);
    println!("app-icons: {} icons, before over after -> {out}", icons.len());
}

fn bundle_cmd(args: &[String]) {
    let [out] = args else { usage() };
    let out = Path::new(out);
    fs::create_dir_all(out).unwrap_or_else(|e| fail(format!("{}: {e}", out.display())));
    let mut blob = b"ICN3".to_vec();
    blob.push(APPS.len() as u8);
    blob.extend_from_slice(&(SIZE as u16).to_le_bytes());
    let k = coverage();
    let gap = SIZE >> 5;
    let (sw, sh) = (APPS.len() * (SIZE + gap) + gap, 2 * SIZE + 3 * gap);
    let mut sheet = vec![0u8; sw * sh * 3];
    for (n, (name, rel)) in APPS.iter().enumerate() {
        let path = Path::new(CODE).join(rel);
        let bytes = fs::read(&path).unwrap_or_else(|e| fail(format!("{}: {e}", path.display())));
        // A source that is already a g2t icon is taken as it is (Kūaha's); an untagged one is from before 2026-11-20 and is refused, to be made again; anything else is made into one by Photon's process, its codes as g2t.
        let doc = match bytes.starts_with("RÅ<".as_bytes()).then(|| read_vsf_source(&bytes)) {
            Some(Ok(VsfSource::Icon(_, Encoding::Gamma2Tanh))) => bytes,
            Some(Ok(VsfSource::Icon(..))) => fail(format!("{}: an icon not tagged g2t (the form before 2026-11-20): make it again with app-icons icon", path.display())),
            // Photon's is made by the owner's steps for it, the ones tools/photon-capsule.sh names (2026-12-13: converted to gamma 2, those codes assigned `g2t`, and "Move the dot": the four pixels at the top code where the cross's arms meet).
            // Until 2026-12-29 it was made here as the others are, with no dot, into the same photon.vsf the capsule script signs when it finds one: the owner, of the Husky, "photons icon seems to not have the bright white center dot".
            _ if *name == "Photon" => make_icon(&path, &Mapping::ConvertAssigned, None, 0, false, Some(Peak::Cross)),
            _ => make_icon(&path, &Mapping::ConvertExtended, None, 0, false, None),
        };
        fs::write(out.join(format!("{}.vsf", name.to_ascii_lowercase())), &doc).unwrap_or_else(|e| fail(format!("{name}: {e}")));
        let codes = decode_icon(&doc, name);
        let mut rgba = Vec::with_capacity(SIZE * SIZE * 4);
        let mut grey = Vec::with_capacity(SIZE * SIZE);
        for i in 0..SIZE * SIZE {
            let c = [codes[i * 3], codes[i * 3 + 1], codes[i * 3 + 2]];
            let g = delinearize_gamma2tanh_u8_f32(photopic(c.map(linearize_gamma2tanh_u8_f32)));
            rgba.extend_from_slice(&[c[0], c[1], c[2], (k[i] * 255.).round() as u8]);
            grey.push(g);
            let (x, y) = (gap + n * (SIZE + gap) + i % SIZE, gap + i / SIZE);
            for (ch, v) in c.iter().enumerate() {
                sheet[(y * sw + x) * 3 + ch] = over_black(*v, k[i]);
                sheet[((y + SIZE + gap) * sw + x) * 3 + ch] = over_black(g, k[i]);
            }
        }
        blob.extend_from_slice(&rgba);
        blob.extend_from_slice(&grey);
        println!("  {name}: {} -> {SIZE} x {SIZE}, {} bytes as an icon", path.display(), doc.len());
    }
    fs::write(out.join("icons.bin"), &blob).unwrap_or_else(|e| fail(format!("icons.bin: {e}")));
    write_visual(&out.join("sheet.vsf"), sw, sh, &sheet);
    println!("app-icons: {} icons, {} bytes -> {}", APPS.len(), blob.len(), out.join("icons.bin").display());
}

fn usage() -> ! {
    eprintln!("usage:\n  app-icons icon <source> <out.vsf> [--srgb [--extend | --g2-as-g2t] | --place | --assign-inside x,y,x,y,...] [--gamma2] [--peak | --peak-cross] [--primaries vsf] [--inset N]\n  app-icons tag <icon.vsf> <out.vsf> --primaries vsf\n  app-icons compare <out.vsf> <icon.vsf>...\n  app-icons looks <out.vsf> <name>=<path>[:keep|:gamma2]...\n  app-icons bundle <out dir>");
    process::exit(2);
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("icon") => icon_cmd(&args[1..]),
        Some("compare") => compare_cmd(&args[1..]),
        Some("bundle") => bundle_cmd(&args[1..]),
        Some("tag") => tag_cmd(&args[1..]),
        Some("looks") => looks_cmd(&args[1..]),
        _ => usage(),
    }
}
