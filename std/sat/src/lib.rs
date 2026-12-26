//! The satellite puck's own code, the device's and the host's alike (docs: memory owner_decision_2026_12_19_satellite_puck; tools/sat-bake makes what this reads).
//!
//! - **The bird** (`bird_for`): one bird for a place, never two blended (owner, 2026-12-20: "so we don't have seams between birds"): the nearer of the GOES pair by the angle between the place and the point below each, and none where neither sees the place well (owner, 2026-12-19: "show an out of coverage error for shit like the south pole or japan").
//! - **The face** (`face_for`): the icosahedron's face the place is on, Mahere's own.
//! - **The list** (`List::parse`): a face's cells for the current scan, each its depth, its world cell and the BLAKE3 of its published imagery layer.
//! - **The picture** (`Picture`): which of the pictures a scan is baked into is shown, a daylight one and two of the ground's and the air's own glow; a list is one picture's.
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

/// The Earth's limb as a bird sees it, as the angle at the Earth's centre between the point below the bird and the limb: the arc cosine of the Earth's radius over the bird's distance from the centre, 6371 km over 42164 km, 81.3 degrees.
const LIMB_RAD: f64 = 1.419_115;
/// How far inside the limb a view stops, as the same angle: ten degrees (owner, 2026-12-26, of the smeared and coloured ground at the disc's edge: "should we make sure it's always within say ten degrees instead of 0 at the edge").
/// At the limb the bird looks along the ground; ten degrees inside it the bird stands about ten degrees above the horizon.
const INSIDE_RAD: f64 = 10. * core::f64::consts::PI / 180.;

/// The widest view about a place that a bird's disc holds well: the place in the middle and the circle about it reaching `INSIDE_RAD` short of the limb at its far side (owner, 2026-12-26: "as zoomed out as we can get whilist keeping me center and not going off the disk edge").
/// A point an arc r from the place is at most the place's own angle from the point below the bird plus r from that point, so the circle of arc (limb less the margin less the place's angle) is all that far inside the disc, and comes nearest the limb where it is farthest from the bird.
/// None where no bird sees the place well (`bird_for`).
pub fn widest(lat: f64, lon: f64) -> Option<View> {
    let bird = bird_for(lat, lon)?;
    let (la, lo) = (lat.to_radians(), lon.to_radians());
    let to = (la.cos() * (lo - bird.lon.to_radians()).cos()).acos();
    // `bird_for` gave a bird, so the place is within 65 degrees of the point below it and the arc left is 6 degrees or more: never nothing.
    Some(View { lat, lon, km: 2. * (LIMB_RAD - INSIDE_RAD - to) * EARTH_KM })
}

/// Which picture of a scan: the bake makes each from the scan's bands by its own sums (tools/sat-bake `PICTURES`), and a list is one picture's.
/// A tap on the puck goes to the next.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Picture {
    /// Sunlight off the ground and the cloud, three reflective bands: dark at night.
    Daylight = 0,
    /// The ground's and the air's own glow, thermal bands only: the same day and night.
    Emitted = 1,
    /// Thermal bands with the one that also takes sunlight (3.9 um): the day shows as a cast.
    Crossover = 2,
}

impl Picture {
    pub const ALL: [Picture; 3] = [Picture::Daylight, Picture::Emitted, Picture::Crossover];
    /// The picture a number names, as a list or a kept setting holds it; None for any other number.
    pub fn from_number(n: usize) -> Option<Picture> {
        Picture::ALL.into_iter().find(|p| *p as usize == n)
    }
    /// The one a tap goes to.
    pub fn next(self) -> Picture {
        Picture::ALL[(self as usize + 1) % Picture::ALL.len()]
    }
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

/// A list's address under a server's `lists/`: its bird, face and picture as VSF values spelled base64url, as tools/sat-bake names it.
pub fn list_name(bird: usize, face: usize, picture: Picture) -> String {
    let mut address = VsfType::u(bird, false).flatten();
    address.extend(VsfType::u(face, false).flatten());
    address.extend(VsfType::u(picture as usize, false).flatten());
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
    /// The list from its document, checked to be the one asked for (its bird, its face and its picture); None for anything else.
    /// The values are told by their types, never by their place alone: a cell is a depth, then a world cell, then a hash, and an entry short of one of them ends the list as refused.
    pub fn parse(doc: &[u8], bird: usize, face: usize, picture: Picture) -> Option<List> {
        let fields = mahere_tiles::section_fields(doc, "sat_list")?;
        let number = |n: &str| match fields.get(n)?.first()? {
            VsfType::u(v, _) => Some(*v),
            VsfType::u3(v) => Some(*v as usize),
            VsfType::u4(v) => Some(*v as usize),
            _ => None,
        };
        if number("bird")? != bird || number("face")? != face || number("picture")? != picture as usize {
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

impl View {
    /// The side, in pixels, of the square that holds everything `depth` has of this view: one pixel a texel.
    /// A puck paints that once a fetch and turns and sizes it for the glass (`turned`), so a pinch or a turn costs no walk over the grid.
    pub fn full(&self, depth: u8) -> usize {
        (self.km * 1000. / mahere_tiles::texel_m(depth)) as usize
    }
}

/// A light (VSF RGB, paper white 1) as an opaque pixel of a puck's square: fluor's G2t16, α in bits 48 to 63, then each channel's darkness (the complement of its gamma 2 tanh code at 16 bits), red in bits 32 to 47 (ferros_puck `square`).
pub fn pixel(light: [f32; 3]) -> u64 {
    let dark = |l: f32| 65535 - vsf::colour::convert::delinearize_gamma2tanh_u16_f32(l) as u64;
    0xFFFF << 48 | dark(light[0]) << 32 | dark(light[1]) << 16 | dark(light[2])
}

/// The upright square `from` (`m` a side, north up) drawn into `out` (`d` a side) filling it, turned by `turn` (cos, sin) about the middle, as a puck's square is: a point of the picture at (fx, fy) from the middle lands at (c fx - s fy, s fx + c fy).
/// Each pixel is the mean of the four of `from` around its place, weighted by nearness, every lane alike (the pixels are premultiplied, so a lane's mean is the light's); a pixel whose place has no value is nothing (0), as a neighbour outside `from` is.
pub fn turned(from: &[u64], m: usize, out: &mut [u64], d: usize, turn: (f32, f32)) {
    let (c, s) = turn;
    let scale = m as f32 / d as f32;
    let half = d as f32 * 0.5;
    // WHY the range test: a turned square's corners lie outside the upright one, and the pixels along its edge have neighbours outside it; those are nothing. Without it the index wraps into another row or past the slice.
    let at = |x: i64, y: i64| -> u64 { if x >= 0 && y >= 0 && x < m as i64 && y < m as i64 { from[y as usize * m + x as usize] } else { 0 } };
    for y in 0..d {
        for x in 0..d {
            let (dx, dy) = (x as f32 + 0.5 - half, y as f32 + 0.5 - half);
            // Back from the square to the picture: the turn undone, then the picture's own pixels, its middle at m / 2.
            let (fx, fy) = ((c * dx + s * dy) * scale + m as f32 * 0.5 - 0.5, (c * dy - s * dx) * scale + m as f32 * 0.5 - 0.5);
            let (x0, y0) = (fx.floor(), fy.floor());
            // The nearness to the far pair, in 256ths: four weights that come to one whole (65536).
            let (wx, wy) = (((fx - x0) * 256.) as u64, ((fy - y0) * 256.) as u64);
            let (x0, y0) = (x0 as i64, y0 as i64);
            let (p00, p10, p01, p11) = (at(x0, y0), at(x0 + 1, y0), at(x0, y0 + 1), at(x0 + 1, y0 + 1));
            let (w00, w10, w01, w11) = ((256 - wx) * (256 - wy), wx * (256 - wy), (256 - wx) * wy, wx * wy);
            let lane = |sh: u32| -> u64 { ((p00 >> sh & 0xFFFF) * w00 + (p10 >> sh & 0xFFFF) * w10 + (p01 >> sh & 0xFFFF) * w01 + (p11 >> sh & 0xFFFF) * w11 >> 16) << sh };
            out[y * d + x] = lane(48) | lane(32) | lane(16) | lane(0);
        }
    }
}

/// The fetch a puck and the host's tool share: a GET of `base`/path thru Mahere's plain HTTP client (its kept connections, its one dial a platform), the body of a 200 or nothing.
pub fn source(base: &str) -> impl FnMut(&str) -> Option<Vec<u8>> + '_ {
    move |path| match mahere_engine::plain_http::get(&format!("{base}/{path}"), None) {
        Ok(got) if got.status == 200 => Some(got.body),
        _ => None,
    }
}

/// The host's dial for `source`: std's own sockets (a device dials thru the ip server, the puck's `net`).
#[cfg(not(target_os = "ferros"))]
pub fn dial_host() {
    struct Stream(std::net::TcpStream);
    impl std::io::Read for Stream {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.0.read(buf)
        }
    }
    impl std::io::Write for Stream {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.write(buf)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            self.0.flush()
        }
    }
    impl mahere_engine::plain_http::Conn for Stream {}
    struct Host;
    impl mahere_engine::plain_http::Dial for Host {
        fn dial(&self, host: &str, port: u16) -> std::io::Result<Box<dyn mahere_engine::plain_http::Conn>> {
            Ok(Box::new(Stream(std::net::TcpStream::connect((host, port))?)))
        }
    }
    mahere_engine::plain_http::set_dial(std::sync::Arc::new(Host));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture turned by nothing at its own size is itself, and a quarter turn moves its right edge to the bottom.
    #[test]
    fn turned_places() {
        let m = 4;
        let from: Vec<u64> = (0..16).map(|i| 0xFFFF << 48 | (i as u64) << 8).collect();
        let mut out = vec![0u64; 16];
        turned(&from, m, &mut out, m, (1., 0.));
        assert_eq!(out, from);
        turned(&from, m, &mut out, m, (0., 1.));
        // (fx, fy) lands at (-fy, fx): the picture's top right pixel (3, 0) is the square's bottom right (3, 3).
        assert_eq!(out[3 * m + 3], from[3]);
        assert_eq!(out[3], from[0]);
    }

    /// The widest view holds the place in its middle and reaches the limb: under the bird it is the whole disc's width, and at the edge of a bird's reach 16 degrees of arc a side.
    #[test]
    fn widest_stops_inside_the_limb() {
        let reach = LIMB_RAD - 10f64.to_radians();
        let under = widest(0., BIRDS[1].lon).unwrap();
        assert!((under.km - 2. * reach * EARTH_KM).abs() < 1e-6);
        let edge = widest(0., BIRDS[1].lon - 64.9).unwrap();
        assert!((edge.km - 2. * (reach - 64.9f64.to_radians()) * EARTH_KM).abs() < 1e-6);
        assert!(edge.km > 0.);
        assert!(widest(0., 140.).is_none());
        // The limb's angle is the arc cosine it is said to be.
        assert!((LIMB_RAD - (EARTH_KM / 42164.16f64).acos()).abs() < 1e-5);
    }

    /// A tap goes round the three pictures, and a number that names none is none.
    #[test]
    fn pictures_go_round() {
        assert_eq!(Picture::Daylight.next().next().next(), Picture::Daylight);
        assert_eq!(Picture::from_number(2), Some(Picture::Crossover));
        assert_eq!(Picture::from_number(3), None);
    }

    /// White is no darkness and black all of it, both opaque.
    #[test]
    fn pixel_ends() {
        assert_eq!(pixel([0., 0., 0.]), 0xFFFF_FFFF_FFFF_FFFF);
        assert_eq!(pixel([0., 0., 0.]) >> 48, 0xFFFF);
        assert!(pixel([1., 1., 1.]) & 0xFFFF < 1 << 14);
    }
}

/// Why a view has nothing to show.
#[derive(Debug, PartialEq)]
pub enum Refused {
    /// No bird sees the place well: the puck says so.
    OutOfCoverage,
    /// No list of a face the square touches could be fetched, or none was that face's.
    NoList,
    /// The list is of the scan the caller already holds: nothing new to fetch.
    Same,
}

/// What a view is painted from: the bird, the scan's start, the depth and the cells of it that were fetched and are what their list says.
pub struct Gathered {
    pub bird: Bird,
    pub start: VsfType,
    pub depth: u8,
    /// The deepest depth the list has: what `View::depth` is held to.
    pub deepest: u8,
    pub cells: Vec<(CellKey, ImgCell)>,
    /// The cells the view touches that the list names, and of them those that could not be fetched or were not what the list said.
    pub wanted: usize,
    pub failed: usize,
}

/// Everything a square of `px` pixels needs of one picture, fetched: `get(path)` gives the bytes at a path under the server's root (`lists/...`, `cells/...`) or None.
/// The depth is the view's own, held to the deepest the list has; a cell is decoded only when its bytes hash to what the list names, so a server can withhold a cell and never swap one.
/// `unless`: the start of the scan the caller holds for this same view; a list of that scan ends the fetch there (`Refused::Same`), at the cost of the one list.
/// `progress(done, of)`: how many of the cells the square needs have been asked for, said once the lists are read (0) and after each cell, had or not.
pub fn gather(view: &View, picture: Picture, px: usize, unless: Option<&VsfType>, mut get: impl FnMut(&str) -> Option<Vec<u8>>, mut progress: impl FnMut(usize, usize)) -> Result<Gathered, Refused> {
    let bird = bird_for(view.lat, view.lon).ok_or(Refused::OutOfCoverage)?;
    // The middle's face first: its list says how deep the scan goes, and so the view's depth; then the lists of the other faces the square touches at that depth.
    let mut fetch = |face: usize| get(&format!("lists/{}", list_name(bird.number, face, picture))).and_then(|d| List::parse(&d, bird.number, face, picture));
    let middle = face_for(view.lat, view.lon);
    let mut list = fetch(middle).ok_or(Refused::NoList)?;
    if unless == Some(&list.start) {
        return Err(Refused::Same);
    }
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
    let mut out = Gathered { bird, start: list.start.clone(), depth, deepest, cells: Vec::new(), wanted: 0, failed: 0 };
    // The cells the lists name of those the square touches: what is fetched, and the whole the progress is a share of.
    let named: Vec<_> = view.cells(px, depth).into_iter().filter_map(|key| list.cells.iter().find(|(k, _)| *k == key).map(|(_, hash)| (key, hash))).collect();
    progress(0, named.len());
    for (key, hash) in named.iter().copied() {
        out.wanted += 1;
        let img = get(&format!("cells/{}", cell_name(hash))).filter(|b| blake3::hash(b).as_bytes() == hash).and_then(|b| mahere_tiles::publish::decode_layers(None, None, Some(&b), None).ok()).and_then(|p| p.img);
        match img {
            Some(img) => out.cells.push((key, img)),
            None => out.failed += 1,
        }
        progress(out.wanted, named.len());
    }
    Ok(out)
}
