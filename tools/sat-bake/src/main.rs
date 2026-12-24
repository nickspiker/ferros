//! sat-bake: the satellite puck's daylight layer, baked on the host.
//!
//! Owner, 2026-12-20: "0.86 as green it is! That's our daylight." Red is ABI band 5 (1.6 um), green band 3 (0.86 um), blue band 1 (0.47 um), each a reflectance factor, stored in Mahere's imagery tone.
//! The same day: "the standard fix is for you to read Mahere." So the layer is Mahere imagery cells (mahere-tiles `ImgCell`, its tone and its pyramid), one set a bird a scan, and never a grid or a tile of this tool's own.
//!
//! `sat-bake bake` reads one full-disk scan from NOAA's public bucket and writes cells; `sat-bake view` draws baked cells top down around a point as a VSF visual, the puck's view, to look at before anything is served or signed.
//! `sat-bake list` turns a bake into what a device fetches (owner, 2026-12-20: the device asks for a bird and one of the icosahedron's twenty faces, gets that face's list of cell hashes for the current scan, every depth in one list, then fetches cells by hash): each cell's published imagery layer under its BLAKE3, and a list a face.
//! Nothing here signs or uploads: the lists are unsigned until the weather key exists, and they are read from a folder or a server on this machine.

mod goes;

use mahere_coord::{Coord, uv_to_lat_lon};
use mahere_tiles::{Cell, CellKey, ImgCell, Loss, TEX, TEX_BITS, cells_covering, decode_cell, img_pyramid, tone, tri_at, tri_children, tri_idx, tri_off, write_cell};
use rayon::prelude::*;
use std::path::{Path, PathBuf};
use vsf::VsfType;
use vsf::vsf_builder::VsfBuilder;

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
        Some("list") => list(&args[1..]),
        _ => die("usage:\n  sat-bake bake --bird 18|19 --out DIR [--depth D] [--min-depth M] [--white R] (--box LAT0 LON0 LAT1 LON1 | --all) [--scan START]\n  sat-bake list --cells DIR --out DIR\n  sat-bake view --cells DIR --lat LAT --lon LON --km SPAN --px N --depth D --out FILE.vsf"),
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
    // What was baked, beside the cells: the bird and the scan's start, for the lists.
    let mut s = vsf::VsfSection::new("sat_scan");
    s.add_field("bird", VsfType::u(bird.parse().unwrap_or_else(|_| die("--bird: a number")), false));
    s.add_field("start", VsfType::e(scan_time(&scan.start).unwrap_or_else(|| die("the scan's start is not a time")).et_type().clone()));
    let doc = VsfBuilder::new().add_section_direct(s).build().unwrap_or_else(|e| die(format!("scan: {e:?}")));
    std::fs::write(out.join(SCAN_FILE), doc).unwrap_or_else(|e| die(format!("{SCAN_FILE}: {e}")));
    println!("{} cells written under {} ({} above the base depth)", base.len() + above.len(), out.display(), above.len());
}

/// The bake's own record in its folder.
const SCAN_FILE: &str = "scan.vsf";

/// A scan's start as NOAA's keys spell it (the year, the day of the year, the hour, minute and second, and tenths; UTC) as Eagle time.
fn scan_time(start: &str) -> Option<vsf::EagleTime> {
    let n = |a: usize, b: usize| start.get(a..b)?.parse::<u32>().ok();
    let at = chrono::NaiveDate::from_yo_opt(n(0, 4)? as i32, n(4, 7)?)?.and_hms_milli_opt(n(7, 9)?, n(9, 11)?, n(11, 13)?, n(13, 14)? * 100)?;
    Some(vsf::datetime_to_eagle_time(at.and_utc()))
}

/// A bake's folder as what a device fetches: under `out`, `cells/` holds each cell's published imagery layer (mahere-tiles `publish::split`: green and blue coded against red) named by the BLAKE3 of its bytes, and `lists/` one document a face.
/// A face's list names every cell of the scan that touches the face, every depth, each as its depth, its world cell and its hash; a cell the diamond's diagonal crosses is on both of its faces' lists.
/// A list's file name is its bird and face as VSF values spelled base64url, as Mahere names a cell.
fn list(args: &[String]) {
    let dir = PathBuf::from(arg(args, "--cells").unwrap_or_else(|| die("--cells DIR")));
    let out = PathBuf::from(arg(args, "--out").unwrap_or_else(|| die("--out DIR")));
    let scan = std::fs::read(dir.join(SCAN_FILE)).unwrap_or_else(|e| die(format!("{SCAN_FILE}: {e}")));
    let fields = mahere_tiles::section_fields(&scan, "sat_scan").unwrap_or_else(|| die("scan.vsf holds no sat_scan"));
    let one = |n: &str| fields.get(n).and_then(|v| v.first()).cloned().unwrap_or_else(|| die(format!("scan.vsf: no {n}")));
    let (bird, start) = (one("bird"), one("start"));
    for d in ["cells", "lists"] {
        std::fs::create_dir_all(out.join(d)).unwrap_or_else(|e| die(format!("{d}: {e}")));
    }
    let mut names: Vec<String> = std::fs::read_dir(&dir).unwrap_or_else(|e| die(format!("{}: {e}", dir.display()))).filter_map(|e| e.ok()?.file_name().into_string().ok()).collect();
    names.sort();
    let mut faces: Vec<Vec<VsfType>> = vec![Vec::new(); mahere_coord::FACE_COUNT];
    let (mut cells, mut bytes) = (0usize, 0usize);
    for name in names {
        let Some(key) = CellKey::from_name(&name) else { continue };
        let doc = std::fs::read(dir.join(&name)).unwrap_or_else(|e| die(format!("{name}: {e}")));
        let layers = mahere_tiles::publish::split(&doc).unwrap_or_else(|e| die(format!("{name}: {e}")));
        let Some(img) = layers.get(&mahere_tiles::publish::Layer::Img) else { continue };
        let hash = blake3::hash(img);
        let hex: String = hash.as_bytes().iter().map(|b| format!("{b:02x}")).collect();
        std::fs::write(out.join("cells").join(format!("{hex}.vsf")), img).unwrap_or_else(|e| die(format!("{hex}: {e}")));
        cells += 1;
        bytes += img.len();
        // The faces the cell touches: its square's least corner under the diagonal u + v = 1 is the lower face, its greatest corner over it the upper.
        let (n, (cu, cv)) = (1u64 << key.depth, key.grid());
        let (lower, upper) = (cu + cv < n, cu + cv + 2 > n);
        for (f, entries) in faces.iter_mut().enumerate() {
            let m = mahere_coord::face_map(f);
            if m.diamond == key.diamond() && if m.upper { upper } else { lower } {
                entries.extend([VsfType::u(key.depth as usize, false), VsfType::wm(vsf::types::WorldCell::from_raw(key.raw())), VsfType::hb(hash.as_bytes().to_vec())]);
            }
        }
    }
    let (mut lists, mut most) = (0usize, 0usize);
    for (f, entries) in faces.into_iter().enumerate() {
        if entries.is_empty() {
            continue;
        }
        let face = VsfType::u(f, false);
        let mut s = vsf::VsfSection::new("sat_list");
        s.add_field("bird", bird.clone());
        s.add_field("face", face.clone());
        s.add_field("start", start.clone());
        s.add_field_multi("cells", entries);
        let doc = VsfBuilder::new().add_section_direct(s).build().unwrap_or_else(|e| die(format!("list: {e:?}")));
        let mut address = bird.flatten();
        address.extend(face.flatten());
        std::fs::write(out.join("lists").join(format!("{}.vsf", mahere_tiles::base64url(&address))), &doc).unwrap_or_else(|e| die(format!("list: {e}")));
        lists += 1;
        most = most.max(doc.len());
    }
    println!("{cells} cells, {bytes} bytes in all; {lists} faces' lists, the longest {most} bytes; under {}", out.display());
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
