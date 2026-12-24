//! The satellite puck's own code, the device's and the host's alike (docs: memory owner_decision_2026_12_19_satellite_puck; tools/sat-bake makes what this reads).
//!
//! - **The bird** (`bird_for`): one bird for a place, never two blended (owner, 2026-12-20: "so we don't have seams between birds"): the nearer of the GOES pair by the angle between the place and the point below each, and none where neither sees the place well (owner, 2026-12-19: "show an out of coverage error for shit like the south pole or japan").
//! - **The face** (`face_for`): the icosahedron's face the place is on, Mahere's own.
//! - **The list** (`List::parse`): a face's cells for the current scan, each its depth, its world cell and the BLAKE3 of its published imagery layer.
//! - **The view** (`View`): a square of ground seen from straight above its middle, north up; `depth` picks the cells' depth for a square's pixels, `cells` names the cells it touches, `paint` gives each pixel the light of the texel under its centre.
//! - **The fetch** (`gather`): the list, then each cell the view needs that the list names, by hash, each checked against its hash before it is decoded. How bytes are fetched is the caller's (a folder on the host, the ip server on the device).

use mahere_coord::Coord;
use mahere_tiles::{CellKey, ImgCell, TEX, TEX_BITS, tone, tri_at, tri_idx};
use vsf::VsfType;

/// A bird: its number as NOAA names it, and the longitude below it, degrees east.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Bird {
    pub number: usize,
    pub lon: f64,
}

/// The GOES pair: east and west.
pub const BIRDS: [Bird; 2] = [Bird { number: 19, lon: -75.2 }, Bird { number: 18, lon: -137. }];

/// The cosine of the widest angle between a place and the point below a bird at which the bird's picture of it is still used: 65 degrees.
/// The limb is at 81.3 degrees, and toward it a sample's footprint stretches without end; at 65 a 1 km sample is about 3 km long.
const REACH_COS: f64 = 0.422_618_261_740_699_44;

/// The bird for a place (degrees): the one whose point below is nearer, or None where neither is within reach, the puck's "out of coverage".
pub fn bird_for(lat: f64, lon: f64) -> Option<Bird> {
    let (la, lo) = (lat.to_radians(), lon.to_radians());
    // The cosine of the angle between the place and the equator's point at the bird's longitude.
    let cos_to = |b: &Bird| la.cos() * (lo - b.lon.to_radians()).cos();
    let best = BIRDS.iter().fold(BIRDS[0], |a, b| if cos_to(b) > cos_to(&a) { *b } else { a });
    (cos_to(&best) >= REACH_COS).then_some(best)
}

/// The icosahedron's face a place is on (0 to 19, mahere-coord `face_map`'s): the one whose centre is nearest, as Mahere's encoder picks it.
pub fn face_for(lat: f64, lon: f64) -> usize {
    let (la, lo) = (lat.to_radians(), lon.to_radians());
    let p = [la.cos() * lo.cos(), la.cos() * lo.sin(), la.sin()];
    let dot = |f: usize| {
        let c = mahere_coord::face_map(f).centroid;
        c[0] * p[0] + c[1] * p[1] + c[2] * p[2]
    };
    (1..mahere_coord::FACE_COUNT).fold(0, |best, f| if dot(f) > dot(best) { f } else { best })
}

/// A list's address under a server's `lists/`: its bird and face as VSF values spelled base64url, as tools/sat-bake names it.
pub fn list_name(bird: usize, face: usize) -> String {
    let mut address = VsfType::u(bird, false).flatten();
    address.extend(VsfType::u(face, false).flatten());
    format!("{}.vsf", mahere_tiles::base64url(&address))
}

/// A cell's address under a server's `cells/`: its hash in hex.
pub fn cell_name(hash: &[u8; 32]) -> String {
    let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
    format!("{hex}.vsf")
}

/// A face's list: the scan's start (the VSF value as the list holds it, Eagle time) and each cell with its hash.
pub struct List {
    pub start: VsfType,
    pub cells: Vec<(CellKey, [u8; 32])>,
}

impl List {
    /// The list from its document, checked to be the one asked for (its bird and its face); None for anything else.
    /// The values are told by their types, never by their place alone: a cell is a depth, then a world cell, then a hash, and an entry short of one of them ends the list as refused.
    pub fn parse(doc: &[u8], bird: usize, face: usize) -> Option<List> {
        let fields = mahere_tiles::section_fields(doc, "sat_list")?;
        let number = |n: &str| match fields.get(n)?.first()? {
            VsfType::u(v, _) => Some(*v),
            VsfType::u3(v) => Some(*v as usize),
            VsfType::u4(v) => Some(*v as usize),
            _ => None,
        };
        if number("bird")? != bird || number("face")? != face {
            return None;
        }
        let start = fields.get("start")?.first()?.clone();
        if !matches!(start, VsfType::e(_)) {
            return None;
        }
        let mut cells = Vec::new();
        let mut values = fields.get("cells")?.iter();
        while let Some(first) = values.next() {
            let depth = match first {
                VsfType::u(d, _) => *d as u8,
                VsfType::u3(d) => *d,
                _ => return None,
            };
            let VsfType::wm(cell) = values.next()? else { return None };
            let VsfType::hb(hash) = values.next()? else { return None };
            // WHY the depth's bound: it is a server's byte, and a cell's prefix is a shift by twice it; Mahere's cells end at depth 30.
            if depth > 30 {
                return None;
            }
            cells.push((CellKey { depth, prefix: cell.raw() >> (60 - 2 * depth as u32) }, hash.as_slice().try_into().ok()?));
        }
        Some(List { start, cells })
    }
}

/// A square of ground seen from straight above its middle, north up: the middle (degrees) and the square's side on the ground, km.
#[derive(Clone, Copy)]
pub struct View {
    pub lat: f64,
    pub lon: f64,
    pub km: f64,
}

/// The sphere the grid is laid on (Mahere's datum rule: geodetic angles taken as a sphere's), km.
const EARTH_KM: f64 = 6371.;

impl View {
    /// The place under pixel (x, y)'s centre of a square `px` a side: that far east and north of the middle as an arc from it.
    fn place(&self, px: usize, x: usize, y: usize) -> (f64, f64) {
        let (lat0, lon0) = (self.lat.to_radians(), self.lon.to_radians());
        let (e, n) = ((x as f64 + 0.5 - px as f64 * 0.5) * self.km / px as f64, (px as f64 * 0.5 - y as f64 - 0.5) * self.km / px as f64);
        let (arc, bearing) = ((e * e + n * n).sqrt() / EARTH_KM, e.atan2(n));
        let lat = (lat0.sin() * arc.cos() + lat0.cos() * arc.sin() * bearing.cos()).asin();
        let lon = lon0 + (bearing.sin() * arc.sin() * lat0.cos()).atan2(arc.cos() - lat0.sin() * lat.sin());
        (lat.to_degrees(), lon.to_degrees())
    }

    /// The depth to draw a square of `px` pixels from: the deepest whose texels are no finer than a pixel's ground, and no deeper than `deepest` (the bake's base depth).
    /// A texel finer than a pixel would be picked one in several, which shimmers; the pyramid's means are the filter.
    pub fn depth(&self, px: usize, deepest: u8) -> u8 {
        let pixel_m = self.km * 1000. / px as f64;
        (0..=deepest).rev().find(|&d| mahere_tiles::texel_m(d) >= pixel_m).unwrap_or(0)
    }

    /// The cells at `depth` the square touches: those under a lattice of its pixels fine enough that none between two lattice points is missed (a step of a quarter of a cell or less).
    pub fn cells(&self, px: usize, depth: u8) -> Vec<CellKey> {
        let mut out: Vec<CellKey> = Vec::new();
        self.lattice(px, depth, |lat, lon| {
            let key = CellKey::containing(Coord::from_lat_lon(lat, lon), depth);
            if !out.contains(&key) {
                out.push(key);
            }
        });
        out
    }

    /// The faces the square touches, by the same lattice.
    pub fn faces(&self, px: usize, depth: u8) -> Vec<usize> {
        let mut out: Vec<usize> = Vec::new();
        self.lattice(px, depth, |lat, lon| {
            let f = face_for(lat, lon);
            if !out.contains(&f) {
                out.push(f);
            }
        });
        out
    }

    /// The places under a lattice of the square's pixels, a quarter of a cell of `depth` apart or less, its last row and column the square's own.
    fn lattice(&self, px: usize, depth: u8, mut at: impl FnMut(f64, f64)) {
        let cell_px = mahere_tiles::texel_m(depth) * TEX as f64 / (self.km * 1000. / px as f64);
        // WHY the least step of 1: a cell smaller than four pixels gives a step of 0, and the walk would never leave its first pixel.
        let step = ((cell_px / 4.) as usize).max(1);
        let mut y = 0;
        loop {
            let mut x = 0;
            loop {
                // WHY the hold at the last pixel: the walk's last step lands on or past the edge, and the edge itself is the point wanted.
                let (lat, lon) = self.place(px, x.min(px - 1), y.min(px - 1));
                at(lat, lon);
                if x >= px - 1 {
                    break;
                }
                x += step;
            }
            if y >= px - 1 {
                break;
            }
            y += step;
        }
    }

    /// Each pixel's light from the texel under its centre, three channels a pixel in rows (paper white 1); None where no cell given holds a value there.
    /// `cells` are the cells at `depth` at hand.
    pub fn paint(&self, px: usize, depth: u8, cells: &[(CellKey, ImgCell)]) -> Vec<Option<[f32; 3]>> {
        let mut out = vec![None; px * px];
        let scale = 1. / (1u64 << (30 - depth as u32 - TEX_BITS as u32)) as f64;
        // The cell found for the pixel before: a row's neighbours are nearly always in one cell.
        let mut last = 0;
        for y in 0..px {
            for x in 0..px {
                let (lat, lon) = self.place(px, x, y);
                let c = Coord::from_lat_lon(lat, lon);
                let key = CellKey::containing(c, depth);
                if cells.get(last).is_none_or(|(k, _)| *k != key) {
                    let Some(at) = cells.iter().position(|(k, _)| *k == key) else { continue };
                    last = at;
                }
                let cell = &cells[last].1;
                let (iu, iv) = c.uv();
                let (tx, ty, half) = tri_at(iu as f64 * scale, iv as f64 * scale);
                let i = tri_idx(tx & (TEX - 1), ty & (TEX - 1), half);
                // A band with no data at the texel (0) leaves the pixel without a value: the three are one colour.
                if cell.red[i] != 0 && cell.green[i] != 0 && cell.blue[i] != 0 {
                    let table = tone::table(cell.tone);
                    out[y * px + x] = Some([table[cell.red[i] as usize], table[cell.green[i] as usize], table[cell.blue[i] as usize]]);
                }
            }
        }
        out
    }
}

/// Why a view has nothing to show.
#[derive(Debug, PartialEq)]
pub enum Refused {
    /// No bird sees the place well: the puck says so.
    OutOfCoverage,
    /// No list of a face the square touches could be fetched, or none was that face's.
    NoList,
}

/// What a view is painted from: the bird, the scan's start, the depth and the cells of it that were fetched and are what their list says.
pub struct Gathered {
    pub bird: Bird,
    pub start: VsfType,
    pub depth: u8,
    pub cells: Vec<(CellKey, ImgCell)>,
    /// The cells the view touches that the list names, and of them those that could not be fetched or were not what the list said.
    pub wanted: usize,
    pub failed: usize,
}

/// Everything a square of `px` pixels needs, fetched: `get(path)` gives the bytes at a path under the server's root (`lists/...`, `cells/...`) or None.
/// The depth is the view's own, held to the deepest the list has; a cell is decoded only when its bytes hash to what the list names, so a server can withhold a cell and never swap one.
pub fn gather(view: &View, px: usize, mut get: impl FnMut(&str) -> Option<Vec<u8>>) -> Result<Gathered, Refused> {
    let bird = bird_for(view.lat, view.lon).ok_or(Refused::OutOfCoverage)?;
    // The middle's face first: its list says how deep the scan goes, and so the view's depth; then the lists of the other faces the square touches at that depth.
    let mut fetch = |face: usize| get(&format!("lists/{}", list_name(bird.number, face))).and_then(|d| List::parse(&d, bird.number, face));
    let middle = face_for(view.lat, view.lon);
    let mut list = fetch(middle).ok_or(Refused::NoList)?;
    let deepest = list.cells.iter().map(|(k, _)| k.depth).fold(0, |a, d| if d > a { d } else { a });
    let depth = view.depth(px, deepest);
    for face in view.faces(px, depth) {
        if face != middle {
            // A neighbour's list that cannot be had leaves its part of the square empty; lists of one scan only, so no seam in time crosses the square.
            if let Some(more) = fetch(face).filter(|m| m.start == list.start) {
                list.cells.extend(more.cells);
            }
        }
    }
    let mut out = Gathered { bird, start: list.start.clone(), depth, cells: Vec::new(), wanted: 0, failed: 0 };
    for key in view.cells(px, depth) {
        let Some((_, hash)) = list.cells.iter().find(|(k, _)| *k == key) else { continue };
        out.wanted += 1;
        let img = get(&format!("cells/{}", cell_name(hash))).filter(|b| blake3::hash(b).as_bytes() == hash).and_then(|b| mahere_tiles::publish::decode_layers(None, None, Some(&b), None).ok()).and_then(|p| p.img);
        match img {
            Some(img) => out.cells.push((key, img)),
            None => out.failed += 1,
        }
    }
    Ok(out)
}
