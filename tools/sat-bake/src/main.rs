//! sat-bake: the satellite puck's daylight layer, baked on the host.
//!
//! Owner, 2026-12-20: "0.86 as green it is! That's our daylight." Red is ABI band 5 (1.6 um), green band 3 (0.86 um), blue band 1 (0.47 um), each a reflectance factor, stored in Mahere's imagery tone.
//! The same day: "the standard fix is for you to read Mahere." So the layer is Mahere imagery cells (mahere-tiles `ImgCell`, its tone and its pyramid), one set a bird a scan, and never a grid or a tile of this tool's own.
//!
//! `sat-bake bake` reads one full-disk scan from NOAA's public bucket and writes cells; `sat-bake view` draws baked cells top down around a point as a VSF visual, the puck's view, to look at before anything is served or signed.
//! Nothing here signs, lists or uploads: those come after the bands and the sampling are right.

mod goes;

use mahere_coord::{Coord, uv_to_lat_lon};
use mahere_tiles::{Cell, CellKey, ImgCell, Loss, TEX, TEX_BITS, cells_covering, decode_cell, img_pyramid, tone, tri_at, tri_children, tri_idx, tri_off, write_cell};
use rayon::prelude::*;
use std::path::{Path, PathBuf};

fn die(s: impl AsRef<str>) -> ! {
    eprintln!("sat-bake: {}", s.as_ref());
    std::process::exit(1)
}

/// The value after `name` among the arguments.
fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn num(args: &[String], name: &str) -> Option<f64> {
    arg(args, name).map(|s| s.parse().unwrap_or_else(|_| die(format!("{name}: not a number"))))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("bake") => bake(&args[1..]),
        Some("view") => view(&args[1..]),
        _ => die("usage:\n  sat-bake bake --bird 18|19 --out DIR [--depth D] [--min-depth M] [--white R] (--box LAT0 LON0 LAT1 LON1 | --all) [--scan START]\n  sat-bake view --cells DIR --lat LAT --lon LON --km SPAN --px N --depth D --out FILE.vsf"),
    }
}

/// The bands of the daylight view in the cell's order: red, green, blue.
const BANDS: [u8; 3] = [5, 3, 1];

fn bake(args: &[String]) {
    let bird = arg(args, "--bird").unwrap_or_else(|| die("--bird 18 or 19"));
    let out = PathBuf::from(arg(args, "--out").unwrap_or_else(|| die("--out DIR")));
    // Depth 5: texels of about 860 m, under the bands' 1 km at the point below the bird, so nothing the scan holds is thrown away there.
    let depth = num(args, "--depth").map_or(5, |d| d as u8);
    let min_depth = num(args, "--min-depth").map_or(0, |d| d as u8);
    // The reflectance factor stored as paper white (the tone's byte 223): 1, a flat white diffuser under an overhead sun.
    // Mahere's ground imagery puts white at 0.3; cloud tops reach 1 and would all share the top byte there.
    let white = num(args, "--white").unwrap_or(1.) as f32;
    let keys: Vec<CellKey> = if args.iter().any(|a| a == "--all") {
        (0..10u8).flat_map(|d| (0..1u64 << depth).flat_map(move |cu| (0..1u64 << depth).map(move |cv| CellKey::from_grid(d, depth, cu, cv)))).collect()
    } else {
        let i = args.iter().position(|a| a == "--box").unwrap_or_else(|| die("--box LAT0 LON0 LAT1 LON1, or --all"));
        let v: Vec<f64> = (1..=4).map(|k| args.get(i + k).and_then(|s| s.parse().ok()).unwrap_or_else(|| die("--box takes four numbers"))).collect();
        cells_covering(v[0], v[1], v[2], v[3], depth)
    };
    let scan = goes::find_scan(&bird, arg(args, "--scan").as_deref(), &BANDS).unwrap_or_else(|e| die(e));
    println!("scan {} of GOES-{bird}, {} cells asked at depth {depth}", scan.start, keys.len());
    let t0 = std::time::Instant::now();
    let bands: Vec<goes::Band> = scan.keys.iter().map(|k| goes::Band::read(&bird, k, &keys).unwrap_or_else(|e| die(format!("{k}: {e}")))).collect();
    println!("three bands read in {} s", t0.elapsed().as_secs());
    let t1 = std::time::Instant::now();
    let base: Vec<(CellKey, ImgCell)> = keys.par_iter().map(|&key| (key, bake_cell(key, &bands, white))).filter(|(_, c)| !c.is_empty()).collect();
    println!("{} cells hold the disc, baked in {} s", base.len(), t1.elapsed().as_secs());
    let above = img_pyramid(&base, min_depth);
    for (key, img) in base.iter().chain(above.iter()) {
        write_cell(&out, *key, &Cell { img: Some(img.clone()), ..Default::default() }, &Loss::LOSSLESS).unwrap_or_else(|e| die(e));
    }
    println!("{} cells written under {} ({} above the base depth)", base.len() + above.len(), out.display(), above.len());
}

/// One cell: every texel the mean of sixteen samples of each band's reflectance at the centroids of its grandchild triangles, as Mahere's own imagery bake (`bake_img_filtered`), each sample the scan's nearest; a band with no sample there stays no data (0).
fn bake_cell(key: CellKey, bands: &[goes::Band], white: f32) -> ImgCell {
    let (u0, v0, size) = key.uv_rect();
    let d = key.diamond();
    let step = size / TEX as f64;
    let mut cell = ImgCell::new();
    for ty in 0..TEX {
        for tx in 0..TEX {
            for half in 0..2 {
                let (mut acc, mut hits) = ([0f32; 3], [0u32; 3]);
                for (cx, cy, ch) in tri_children(0, 0, half) {
                    for (gx, gy, gh) in tri_children(cx, cy, ch) {
                        let off = tri_off(gh);
                        let u = u0 + (tx as f64 + (gx as f64 + off) * 0.25) * step;
                        let v = v0 + (ty as f64 + (gy as f64 + off) * 0.25) * step;
                        let (lat, lon) = uv_to_lat_lon(d, u, v);
                        for (b, band) in bands.iter().enumerate() {
                            if let Some(r) = band.at(lat, lon) {
                                acc[b] += r;
                                hits[b] += 1;
                            }
                        }
                    }
                }
                let i = tri_idx(tx, ty, half);
                let planes = [&mut cell.red, &mut cell.green, &mut cell.blue];
                for (b, plane) in planes.into_iter().enumerate() {
                    if hits[b] > 0 {
                        plane[i] = tone::roll(tone::IMG_TAG, acc[b] / hits[b] as f32 / white);
                    }
                }
            }
        }
    }
    cell
}

/// The texel of `c` in its cell at `depth`: the cell and the texel's memory index.
fn texel(c: Coord, depth: u8) -> (CellKey, usize) {
    let (iu, iv) = c.uv();
    let scale = 1. / (1u64 << (30 - depth as u32 - TEX_BITS as u32)) as f64;
    let (tx, ty, half) = tri_at(iu as f64 * scale, iv as f64 * scale);
    (CellKey::containing(c, depth), tri_idx(tx & (TEX - 1), ty & (TEX - 1), half))
}

/// A cell of the directory, read once: None where the bake wrote none.
fn cell_of<'a>(dir: &Path, held: &'a mut Vec<(CellKey, Option<ImgCell>)>, key: CellKey) -> Option<&'a ImgCell> {
    let at = held.iter().position(|(k, _)| *k == key).unwrap_or_else(|| {
        let img = std::fs::read(dir.join(key.path())).ok().and_then(|b| decode_cell(&b).ok()).and_then(|p| p.img);
        held.push((key, img));
        held.len() - 1
    });
    held[at].1.as_ref()
}

/// Baked cells seen from straight above a point: a square `km` across, north up, each pixel the texel under its centre, unrolled to light and written as one Display plane, VSF RGB, gamma2tanh at 16 bits (tools/screencap's form).
fn view(args: &[String]) {
    let need = |n: &str| num(args, n).unwrap_or_else(|| die(format!("{n} is needed")));
    let dir = PathBuf::from(arg(args, "--cells").unwrap_or_else(|| die("--cells DIR")));
    let out = arg(args, "--out").unwrap_or_else(|| die("--out FILE.vsf"));
    let (lat0, lon0, km, px, depth) = (need("--lat").to_radians(), need("--lon").to_radians(), need("--km"), need("--px") as usize, need("--depth") as u8);
    // The sphere the grid is laid on (Mahere's datum rule: geodetic angles taken as a sphere's); its radius only sets the view's scale.
    const EARTH_KM: f64 = 6371.;
    let mut held: Vec<(CellKey, Option<ImgCell>)> = Vec::new();
    let mut samples = vec![0u16; 3 * px * px];
    let mut lit = 0usize;
    // Each channel's light inside the square's inscribed circle, to set beside the trial tool's numbers for the same disc.
    let mut seen: [Vec<f32>; 3] = Default::default();
    for y in 0..px {
        for x in 0..px {
            // The pixel's centre east and north of the middle, as an arc from it: the point that far along that bearing.
            let (e, n) = ((x as f64 + 0.5 - px as f64 * 0.5) * km / px as f64, (px as f64 * 0.5 - y as f64 - 0.5) * km / px as f64);
            let (arc, bearing) = ((e * e + n * n).sqrt() / EARTH_KM, e.atan2(n));
            let lat = (lat0.sin() * arc.cos() + lat0.cos() * arc.sin() * bearing.cos()).asin();
            let lon = lon0 + (bearing.sin() * arc.sin() * lat0.cos()).atan2(arc.cos() - lat0.sin() * lat.sin());
            let (key, i) = texel(Coord::from_lat_lon(lat.to_degrees(), lon.to_degrees()), depth);
            let Some(cell) = cell_of(&dir, &mut held, key) else { continue };
            let table = tone::table(cell.tone);
            for (c, plane) in [&cell.red, &cell.green, &cell.blue].into_iter().enumerate() {
                if plane[i] != 0 {
                    samples[c * px * px + y * px + x] = vsf::colour::convert::delinearize_gamma2tanh_u16_f32(table[plane[i] as usize]);
                    lit += 1;
                    if e * e + n * n <= km * km * 0.25 {
                        seen[c].push(table[plane[i] as usize]);
                    }
                }
            }
        }
    }
    use vsf::types::BitPackedTensor;
    use vsf::visual::{Encoding, Plane, Primaries, Visual};
    let plane = Plane::encoded("display", "view", px, px, Primaries::Vsf, Encoding::Gamma2Tanh, BitPackedTensor::pack(16, vec![3, px, px], &samples));
    let v = Visual { title: "satellite daylight layer".into(), text: "Baked cells seen from straight above, north up.".into(), planes: vec![plane], ..Default::default() };
    let file = v.write().unwrap_or_else(|e| die(format!("visual: {e:?}")));
    std::fs::write(&out, &file).unwrap_or_else(|e| die(format!("{out}: {e}")));
    for (name, v) in ["red", "green", "blue"].into_iter().zip(seen.iter_mut()) {
        v.sort_by(f32::total_cmp);
        if let (Some(lo), Some(hi)) = (v.first(), v.last()) {
            println!("  {name}: light {lo:.4} to {hi:.4} in the circle, middle {:.4} (paper white 1)", v[v.len() / 2]);
        }
    }
    println!("{out}: {px} px a side, {} cells read, {lit} of {} samples lit", held.iter().filter(|(_, c)| c.is_some()).count(), 3 * px * px);
}
