//! The satellite puck's own code, the device's and the host's alike (docs: memory owner_decision_2026_12_19_satellite_puck; tools/sat-bake makes what this reads).
//!
//! - **The bird** (`bird_for`): one bird for a place, never two blended (owner, 2026-12-20: "so we don't have seams between birds"): the nearer of the GOES pair by the angle between the place and the point below each, and none where neither sees the place well (owner, 2026-12-19: "show an out of coverage error for shit like the south pole or japan").
//! - **The face** (`face_for`): the icosahedron's face the place is on, Mahere's own.
//! - **The picture** (`Picture`): which of the pictures a scan is baked into is shown, a daylight one and two of the ground's and the air's own glow; a face's spans are one picture's.
//! - **The view** (`View`): a square of ground seen from straight above its middle, north up; `depth` picks the cells' depth for a square's pixels, `cells` names the cells it touches, `paint` gives each pixel the light of the texel under its centre.
//! - **The day** (`Spans`, `Blocks`, `gather_span`; module `block`): a face's day as entries, oldest first, each cell's scans of an entry one block (an AV1 stream, the scans coded against each other), named by its hash: a span of two hours that is over is one entry, and the span still filling one entry a scan.
//! - **The fetch** (`gather`): the newest entry's newest scan, each block the view needs by hash, checked against its hash before it is decoded. How bytes are fetched is the caller's (a folder on the host, the ip server on the device). Until 2026-12-27 it read a list of lossless cells; that reader is gone with what it read (owner: "I'd say drop the lossless").
//! - **The frame** (`Map`, `Frame`): a scan of a view as its cells' own bytes, three a pixel, the texel under each pixel worked out once a view; what a day of scans is held as and drawn from.

pub mod block;

use mahere_coord::Coord;
use mahere_tiles::{CellKey, ImgCell, TEX, TEX_BITS, TRI, tone, tri_at, tri_idx};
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

/// A face's address under a server's `spans/`: its bird, face and picture as VSF values spelled base64url, as tools/sat-bake names it.
pub fn list_name(bird: usize, face: usize, picture: Picture) -> String {
    let mut address = VsfType::u(bird, false).flatten();
    address.extend(VsfType::u(face, false).flatten());
    address.extend(VsfType::u(picture as usize, false).flatten());
    format!("{}.vsf", mahere_tiles::base64url(&address))
}

/// A block's address under a server's `blocks/`: its document's hash in hex (`block`).
pub fn block_name(hash: &[u8; 32]) -> String {
    let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
    format!("{hex}.vsf")
}

/// What a fetch asks a source for: a face's spans, or a block by the BLAKE3 of its document.
/// A source that is a server spells it as a path (`path`); one that keeps what it fetched (the puck's `kept`) finds a block by the hash itself.
pub enum Want<'a> {
    List { bird: usize, face: usize, picture: Picture },
    Block(&'a [u8; 32]),
}

impl Want<'_> {
    /// Where a server holds it, under its root: `spans/` and the list's name, or `blocks/` and the block's.
    pub fn path(&self) -> String {
        match self {
            Want::List { bird, face, picture } => format!("spans/{}", list_name(*bird, *face, *picture)),
            Want::Block(hash) => format!("blocks/{}", block_name(hash)),
        }
    }
}

/// A span's or a scan's start as Eagle seconds.
pub fn seconds(start: &VsfType) -> f64 {
    vsf::EagleTime::new_from_vsf(start.clone()).to_seconds_f64()
}

/// One span of a face's day: its start (Eagle time, the VSF value as held) and each cell that has a block for it, with the BLAKE3 of that block's document.
#[derive(PartialEq)]
pub struct Span {
    pub start: VsfType,
    pub cells: Vec<(CellKey, [u8; 32])>,
}

/// A face's day as spans, oldest first: every block a server holds of one bird, face and picture.
/// Its address under a server's `spans/` is the list's own name (`list_name`).
#[derive(PartialEq)]
pub struct Spans {
    pub spans: Vec<Span>,
}

impl Spans {
    /// The spans from their document, checked to be the ones asked for; None for anything else.
    /// The values are told by their types: a time opens a span, and each cell after it is a depth, then a world cell, then a hash; an entry short of one of them, or a cell before any time, refuses the whole.
    pub fn parse(doc: &[u8], bird: usize, face: usize, picture: Picture) -> Option<Spans> {
        let (b, f, p, spans) = Spans::read(doc)?;
        (b == bird && f == face && p == picture).then_some(spans)
    }

    /// The spans from their document with the bird, face and picture it says it is of: what a keeper of several faces' spans reads each back by.
    pub fn read(doc: &[u8]) -> Option<(usize, usize, Picture, Spans)> {
        let fields = mahere_tiles::section_fields(doc, "sat_spans")?;
        let number = |n: &str| match fields.get(n)?.first()? {
            VsfType::u(v, _) => Some(*v),
            VsfType::u3(v) => Some(*v as usize),
            VsfType::u4(v) => Some(*v as usize),
            _ => None,
        };
        let (bird, face, picture) = (number("bird")?, number("face")?, Picture::from_number(number("picture")?)?);
        let mut spans: Vec<Span> = Vec::new();
        let mut values = fields.get("spans")?.iter();
        while let Some(first) = values.next() {
            let depth = match first {
                VsfType::e(_) => {
                    spans.push(Span { start: first.clone(), cells: Vec::new() });
                    continue;
                }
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
            spans.last_mut()?.cells.push((CellKey { depth, prefix: cell.raw() >> (60 - 2 * depth as u32) }, hash.as_slice().try_into().ok()?));
        }
        Some((bird, face, picture, Spans { spans }))
    }

    /// The spans as their document, the one `read` reads: section `sat_spans`, its bird, face and picture, and `spans`, each span's start then its cells, a depth, a world cell and a hash each.
    /// The baker's (tools/sat-bake) and a keeper's (the puck's `kept`) are this one writer's.
    pub fn document(&self, bird: usize, face: usize, picture: Picture) -> Option<Vec<u8>> {
        let mut values: Vec<VsfType> = Vec::new();
        for span in &self.spans {
            values.push(span.start.clone());
            for (key, hash) in &span.cells {
                values.extend([VsfType::u(key.depth as usize, false), VsfType::wm(vsf::types::WorldCell::from_raw(key.raw())), VsfType::hb(hash.to_vec())]);
            }
        }
        let mut s = vsf::VsfSection::new("sat_spans");
        s.add_field("bird", VsfType::u(bird, false));
        s.add_field("face", VsfType::u(face, false));
        s.add_field("picture", VsfType::u(picture as usize, false));
        s.add_field_multi("spans", values);
        vsf::VsfBuilder::new().add_section_direct(s).build().ok()
    }

    /// These spans, a server's as they are now, with what was kept of the same face from before it: the kept spans older than the server's oldest go in front, and every kept span inside the server's own range gives way to the server's word for that time.
    /// So a filling span's scans, kept one entry each, go when the server names the closed span in their place, and a server that baked its day again replaces what was kept of it.
    /// A server that names nothing leaves the kept spans as they were.
    pub fn after(self, kept: Spans) -> Spans {
        let Some(oldest) = self.spans.first().map(|s| seconds(&s.start)) else { return kept };
        let mut spans: Vec<Span> = kept.spans.into_iter().filter(|s| seconds(&s.start) < oldest).collect();
        spans.extend(self.spans);
        Spans { spans }
    }
}

/// The spans of one bird and picture as they are fetched, a face's once: what `gather_span` finds a span's blocks in.
pub struct Blocks {
    bird: Bird,
    picture: Picture,
    faces: Vec<(usize, Option<Spans>)>,
}

impl Blocks {
    /// The blocks a view of `picture` is drawn from, none fetched yet; None where no bird sees the view's middle well.
    pub fn of(view: &View, picture: Picture) -> Option<Blocks> {
        Some(Blocks { bird: bird_for(view.lat, view.lon)?, picture, faces: Vec::new() })
    }

    /// A face's spans, fetched the first time they are asked for; a face whose spans could not be had stays without.
    fn face(&mut self, face: usize, get: &mut dyn FnMut(&Want) -> Option<Vec<u8>>) -> Option<&Spans> {
        let at = match self.faces.iter().position(|(f, _)| *f == face) {
            Some(at) => at,
            None => {
                let spans = get(&Want::List { bird: self.bird.number, face, picture: self.picture }).and_then(|d| Spans::parse(&d, self.bird.number, face, self.picture));
                self.faces.push((face, spans));
                self.faces.len() - 1
            }
        };
        self.faces[at].1.as_ref()
    }

    /// The starts of the spans of the face the view's middle is on, oldest first.
    pub fn starts(&mut self, view: &View, get: &mut dyn FnMut(&Want) -> Option<Vec<u8>>) -> Vec<VsfType> {
        self.face(face_for(view.lat, view.lon), get).map_or(Vec::new(), |s| s.spans.iter().map(|s| s.start.clone()).collect())
    }
}

/// What a span of a view is painted from: the depth, and each of its scans oldest first, its start and the cells of it.
pub struct Spanned {
    pub depth: u8,
    /// The deepest depth the entry names: what `View::depth` is held to.
    pub deepest: u8,
    pub scans: Vec<(VsfType, Vec<(CellKey, ImgCell)>)>,
    /// The blocks the view touches that the spans name, and of them those that could not be fetched, were not what the spans said or did not decode.
    pub wanted: usize,
    pub failed: usize,
}

/// How many blocks of a span are decoded at once: 2^2, each on a thread of its own for the span's length.
const DECODES: usize = 1 << 2;

/// Everything a square of `px` pixels needs of one span of the day, the one that began at `start`: each cell's block fetched by its hash, checked against it and decoded (`block::parse`), and the cells sorted into their scans.
/// The depth is picked as `gather` picks it, from the deepest cell the span names. A scan is given only when every block fetched holds it, so every frame of a span is whole or absent.
pub fn gather_span(view: &View, px: usize, start: &VsfType, blocks: &mut Blocks, mut get: impl FnMut(&Want) -> Option<Vec<u8>>, mut progress: impl FnMut(usize, usize)) -> Result<Spanned, Refused> {
    let (bird, picture) = (blocks.bird, blocks.picture);
    let get: &mut dyn FnMut(&Want) -> Option<Vec<u8>> = &mut get;
    let (depth, deepest, wanted) = span_wanted(view, px, start, blocks, get)?;
    let mut out = Spanned { depth, deepest, scans: Vec::new(), wanted: 0, failed: 0 };
    progress(0, wanted.len());
    // Each block's document first, one after another (the caller's `get` is one fetch at a time), then the decodes several at once: a block's decode is its own, of its bytes alone.
    // Read on the Pro, 2026-12-30, a day of 16 entries all held in the vault: 1.4 s in the vault's reads and 29.75 s in the gathers, so the wait for a day was its decodes, one after another on one thread.
    let docs: Vec<Option<Vec<u8>>> = wanted
        .iter()
        .map(|(_, hash)| {
            out.wanted += 1;
            let doc = get(&Want::Block(hash)).filter(|b| blake3::hash(b).as_bytes() == hash);
            progress(out.wanted, wanted.len());
            doc
        })
        .collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let parsed: Vec<std::sync::Mutex<Option<block::Block>>> = docs.iter().map(|_| std::sync::Mutex::new(None)).collect();
    std::thread::scope(|s| {
        // WHY the lesser: no more threads than blocks to decode.
        for _ in 0..DECODES.min(docs.len()) {
            s.spawn(|| loop {
                // Each thread takes the next block nobody has taken, until none is left.
                let i = next.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
                // WHY the `get`: the count runs past the end once for each thread, which is how each learns there is none left.
                let Some(doc) = docs.get(i) else { break };
                let block = doc.as_ref().and_then(|b| block::parse(b, bird.number, picture, wanted[i].0));
                *parsed[i].lock().unwrap() = block;
            });
        }
    });
    let mut held: Vec<block::Block> = Vec::new();
    for slot in parsed {
        match slot.into_inner().unwrap() {
            Some(b) => held.push(b),
            None => out.failed += 1,
        }
    }
    // The first block's scans, in its order, each kept when every other block holds a scan of the same start.
    let Some((first, rest)) = held.split_first_mut() else { return Ok(out) };
    for (start, cell) in first.scans.drain(..) {
        let mut cells = vec![(first.key, cell)];
        for b in rest.iter_mut() {
            if let Some(at) = b.scans.iter().position(|(s, _)| *s == start) {
                cells.push((b.key, b.scans.swap_remove(at).1));
            }
        }
        if cells.len() == rest.len() + 1 {
            out.scans.push((start, cells));
        }
    }
    Ok(out)
}

/// The blocks one span of the day needs for a square of `px` pixels, by their hashes: what `gather_span` will ask for, so a caller can bring several at once before it does (the puck's `kept::warm`).
pub fn span_blocks(view: &View, px: usize, start: &VsfType, blocks: &mut Blocks, mut get: impl FnMut(&Want) -> Option<Vec<u8>>) -> Vec<[u8; 32]> {
    span_wanted(view, px, start, blocks, &mut get).map_or(Vec::new(), |(_, _, wanted)| wanted.into_iter().map(|(_, hash)| hash).collect())
}

/// The depth a span is drawn from, the deepest its cells go, and the cells the view touches that the span names, each with its block's hash.
fn span_wanted(view: &View, px: usize, start: &VsfType, blocks: &mut Blocks, get: &mut dyn FnMut(&Want) -> Option<Vec<u8>>) -> Result<(u8, u8, Vec<(CellKey, [u8; 32])>), Refused> {
    let cells_of = |blocks: &mut Blocks, face: usize, get: &mut dyn FnMut(&Want) -> Option<Vec<u8>>| blocks.face(face, get).and_then(|s| s.spans.iter().find(|s| s.start == *start)).map(|s| s.cells.clone());
    let middle = face_for(view.lat, view.lon);
    let mut named = cells_of(blocks, middle, get).ok_or(Refused::NoList)?;
    let deepest = named.iter().map(|(k, _)| k.depth).fold(0, |a, d| if d > a { d } else { a });
    let depth = view.depth(px, deepest);
    for face in view.faces(px, depth) {
        if face != middle {
            named.extend(cells_of(blocks, face, get).unwrap_or_default());
        }
    }
    let wanted: Vec<_> = view.cells(px, depth).into_iter().filter_map(|key| named.iter().find(|(k, _)| *k == key).map(|(_, hash)| (key, *hash))).collect();
    Ok((depth, deepest, wanted))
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

/// Crosshairs over the place, the middle of a puck's square `px` (`d` a side), drawn on the finished picture (owner, 2026-12-30: "a horizontal and vertical 1px line that takes all the pixels along said lines and *'s by 1.41~ so they are all 1/2 stop brighter. Center px would be *2 or 1 stop brighter ... a (cosine + 1)/2 blend so it tapers down to invisible at the edges").
/// One row and one column of the square's own pixels, upright on the glass whatever the picture's turn: row and column `d / 2`, the middle one of an odd side and the one after the middle of an even side.
/// A pixel's light is multiplied by 2 to the power of its stops: half a stop at the middle, tapered by (cos + 1) / 2 of its distance from the middle over half the side, so it reaches nothing with no slope at the square's edge (and the circle's) and is level at the middle.
/// The two diagonals thru the same middle pixel are a whole stop darker, by the same taper (owner, 2026-12-30: "the same but diagonals and make those *0.707 so they're darker", then "* 0.5 on the diagonals instead of *0.7, makes sense since we're doing single px diagonals that they don't hit as hard"): a diagonal's pixel is the square root of two times its step from the middle, so its taper ends on the circle's edge, where the diagonal stops.
/// The middle pixel, on all four lines, is paper white (owner, the same day: "make the center px white (not MAX, just 1,1,1)").
/// The lift is of the light: a darkness back to its gamma 2 tanh code, to light, lifted, and coded again; the tanh shoulder takes a light past paper white, so nothing clips.
/// An opaque pixel alone is lifted: one of part α holds darkness scaled by that α, which this arithmetic would misread, and those lie at a turned picture's rim where the taper is next to nothing.
pub fn cross(px: &mut [u64], d: usize) {
    use vsf::colour::convert::{delinearize_gamma2tanh_u16_f32, linearize_gamma2tanh_u16_f32};
    let half = d as f32 * 0.5;
    let mid = d / 2;
    let stops = |i: usize| 0.25 + 0.25 * (core::f32::consts::PI * (i as f32 + 0.5 - half) / half).cos();
    let lift = |p: u64, stops: f32| -> u64 {
        if p >> 48 != 0xFFFF {
            return p;
        }
        let gain = stops.exp2();
        let ch = |sh: u32| 65535 - delinearize_gamma2tanh_u16_f32(linearize_gamma2tanh_u16_f32(65535 - (p >> sh) as u16) * gain) as u64;
        0xFFFF << 48 | ch(32) << 32 | ch(16) << 16 | ch(0)
    };
    for i in 0..d {
        if i != mid {
            px[mid * d + i] = lift(px[mid * d + i], stops(i));
            px[i * d + mid] = lift(px[i * d + mid], stops(i));
        }
    }
    // The diagonals, out to the circle's edge and no further: step k from the middle is k times the square root of two pixels away, so the last step inside half the side is the floor of half over that root.
    // That is at most `mid` and under three eighths of the side, so each index below is inside the square.
    let reach = (half * core::f32::consts::FRAC_1_SQRT_2) as usize;
    for k in 1..=reach {
        let s = -0.5 - 0.5 * (core::f32::consts::PI * k as f32 * core::f32::consts::SQRT_2 / half).cos();
        for (x, y) in [(mid + k, mid + k), (mid - k, mid - k), (mid + k, mid - k), (mid - k, mid + k)] {
            px[y * d + x] = lift(px[y * d + x], s);
        }
    }
    if px[mid * d + mid] >> 48 == 0xFFFF {
        px[mid * d + mid] = pixel([1.; 3]);
    }
}

/// The upright square `from` (`m` a side, north up) drawn into `out` (`d` a side) filling it, turned by `turn` (cos, sin) about the middle, as a puck's square is: a point of the picture at (fx, fy) from the middle lands at (c fx - s fy, s fx + c fy).
/// Each pixel is the mean of the four of `from` around its place, weighted by nearness, every lane alike (the pixels are premultiplied, so a lane's mean is the light's); a pixel whose place has no value is nothing (0), as a neighbour outside `from` is.
pub fn turned(from: &[u64], m: usize, out: &mut [u64], d: usize, turn: (f32, f32)) {
    turned_rows(|x, y| from[y * m + x], m, out, d, 0, d, turn);
}

/// `turned` for rows `y0` to `y1` of the square alone, written to `rows` (those rows and no others), the picture given as `at(x, y)`, its pixel at column x of row y, asked only inside its `m` a side.
/// A square drawn in stripes on several threads calls this once a stripe (ferros_puck `Stripes`).
pub fn turned_rows(at: impl Fn(usize, usize) -> u64, m: usize, rows: &mut [u64], d: usize, y0: usize, y1: usize, turn: (f32, f32)) {
    let (c, s) = turn;
    let scale = m as f32 / d as f32;
    let half = d as f32 * 0.5;
    // WHY the range test: a turned square's corners lie outside the upright one, and the pixels along its edge have neighbours outside it; those are nothing. Without it the index wraps into another row or past the slice.
    let at = |x: i64, y: i64| -> u64 { if x >= 0 && y >= 0 && x < m as i64 && y < m as i64 { at(x as usize, y as usize) } else { 0 } };
    for y in y0..y1 {
        for x in 0..d {
            let (dx, dy) = (x as f32 + 0.5 - half, y as f32 + 0.5 - half);
            // Back from the square to the picture: the turn undone, then the picture's own pixels, its middle at m / 2.
            let (fx, fy) = ((c * dx + s * dy) * scale + m as f32 * 0.5 - 0.5, (c * dy - s * dx) * scale + m as f32 * 0.5 - 0.5);
            let (x0, y0f) = (fx.floor(), fy.floor());
            // The nearness to the far pair, in 256ths: four weights that come to one whole (65536).
            let (wx, wy) = (((fx - x0) * 256.) as u64, ((fy - y0f) * 256.) as u64);
            let (x0, y0i) = (x0 as i64, y0f as i64);
            let (p00, p10, p01, p11) = (at(x0, y0i), at(x0 + 1, y0i), at(x0, y0i + 1), at(x0 + 1, y0i + 1));
            let (w00, w10, w01, w11) = ((256 - wx) * (256 - wy), wx * (256 - wy), (256 - wx) * wy, wx * wy);
            let lane = |sh: u32| -> u64 { ((p00 >> sh & 0xFFFF) * w00 + (p10 >> sh & 0xFFFF) * w10 + (p01 >> sh & 0xFFFF) * w01 + (p11 >> sh & 0xFFFF) * w11 >> 16) << sh };
            rows[(y - y0) * d + x] = lane(48) | lane(32) | lane(16) | lane(0);
        }
    }
}

/// Which texel of which cell lies under each pixel of a view's full square (`View::full`): worked out once for a view and a depth, since every scan of a day is cut into the same cells.
/// `keys` are the cells the square touches, and `at` holds for each pixel, in rows, its cell's place in `keys` times `TRI` plus its texel in that cell.
pub struct Map {
    pub m: usize,
    pub keys: Vec<CellKey>,
    at: Vec<usize>,
}

/// One scan of a view as the cells' own bytes: `m` a side, three bytes a pixel in rows (red, green, blue, each a code of tone `tone`), all three 0 where the scan has no value.
/// A third of a painted picture's bytes and exact, so a day of scans is held as these and each is turned into pixels as it is shown (`Frame::rows`).
pub struct Frame {
    pub m: usize,
    pub tone: u8,
    pub codes: Vec<u8>,
}

impl View {
    /// The map of this view's full square at `depth`.
    pub fn map(&self, depth: u8) -> Map {
        let m = self.full(depth);
        let scale = 1. / (1u64 << (30 - depth as u32 - TEX_BITS as u32)) as f64;
        let mut keys: Vec<CellKey> = Vec::new();
        let mut at = vec![0usize; m * m];
        // The cell found for the pixel before: a row's neighbours are nearly always in one cell.
        let mut last = 0;
        for y in 0..m {
            for x in 0..m {
                let (lat, lon) = self.place(m, x, y);
                let c = Coord::from_lat_lon(lat, lon);
                let key = CellKey::containing(c, depth);
                if keys.get(last) != Some(&key) {
                    last = keys.iter().position(|k| *k == key).unwrap_or_else(|| {
                        keys.push(key);
                        keys.len() - 1
                    });
                }
                let (iu, iv) = c.uv();
                let (tx, ty, half) = tri_at(iu as f64 * scale, iv as f64 * scale);
                at[y * m + x] = last * TRI + tri_idx(tx & (TEX - 1), ty & (TEX - 1), half);
            }
        }
        Map { m, keys, at }
    }
}

impl Map {
    /// A scan's frame from its cells at the map's depth: each pixel the bytes of the texel under it, as `View::paint` picks them.
    /// The frame's tone is the first cell's; a cell of another tone is left out, since a frame holds one (a bake writes one tone).
    pub fn frame(&self, cells: &[(CellKey, ImgCell)]) -> Frame {
        let tone = cells.first().map_or(tone::IMG_TAG, |(_, c)| c.tone);
        // Each of the map's cells as the scan has it, or none.
        let have: Vec<Option<&ImgCell>> = self.keys.iter().map(|k| cells.iter().find(|(key, c)| key == k && c.tone == tone).map(|(_, c)| c)).collect();
        let mut codes = vec![0u8; 3 * self.m * self.m];
        for (px, &at) in codes.chunks_exact_mut(3).zip(&self.at) {
            let Some(cell) = have[at / TRI] else { continue };
            let i = at % TRI;
            // A band with no data at the texel (0) leaves the pixel without a value: the three are one colour.
            if cell.red[i] != 0 && cell.green[i] != 0 && cell.blue[i] != 0 {
                px.copy_from_slice(&[cell.red[i], cell.green[i], cell.blue[i]]);
            }
        }
        Frame { m: self.m, tone, codes }
    }
}

impl Frame {
    /// Each byte's darkness under the frame's tone (the complement of its light's gamma 2 tanh code at 16 bits, as `pixel` stores it): the table `rows` reads.
    pub fn darkness(&self) -> [u16; 256] {
        let table = tone::table(self.tone);
        core::array::from_fn(|b| 65535 - vsf::colour::convert::delinearize_gamma2tanh_u16_f32(table[b]))
    }

    /// Rows `y0` to `y1` of this frame turning into `to`, `share` parts of 2^16 of the way there, drawn as `rows` draws one frame: the loop's wrap, its last scan into its first.
    /// Front to back in the pixel's own α and darkness: this frame goes in first at α (2^16 - share) / 2^16, its darkness scaled by that, and `to` lands under it in what is left, `share` / 2^16; the two parts add, and the pixel is opaque.
    /// Each part is a table read: a code's darkness times its frame's part, made once a call (`dark` and `dark_to`: each frame's own `darkness`).
    /// The sum never carries from one channel into the next: each part is floored, and the two parts of 2^16 add to 2^16, so a channel's sum is 65535 at most.
    /// A pixel with no value is `plane` in either frame, as `rows` draws it, in that frame's part.
    pub fn rows_between(&self, to: &Frame, share: u32, dark: &[u16; 256], dark_to: &[u16; 256], plane: u64, rows: &mut [u64], d: usize, y0: usize, y1: usize, turn: (f32, f32)) {
        // The frames of one reel are cut by one map, so of one side; two of different sides would read each other's texels at the wrong places.
        assert_eq!(self.m, to.m, "the two frames of a blend are of one side");
        let m = self.m;
        let (wa, wb) = ((1u32 << 16) - share, share);
        let ta: [u16; 256] = core::array::from_fn(|b| ((dark[b] as u32 * wa) >> 16) as u16);
        let tb: [u16; 256] = core::array::from_fn(|b| ((dark_to[b] as u32 * wb) >> 16) as u16);
        // The plane's three darknesses in each part.
        let part = |w: u32| {
            let ch = |s: u32| ((((plane >> s) & 0xFFFF) as u32 * w) >> 16) as u64;
            ch(32) << 32 | ch(16) << 16 | ch(0)
        };
        let (pa, pb) = (part(wa), part(wb));
        let of = |codes: &[u8], t: &[u16; 256], p: u64, i: usize| {
            let (r, g, b) = (codes[i], codes[i + 1], codes[i + 2]);
            if r == 0 { p } else { (t[r as usize] as u64) << 32 | (t[g as usize] as u64) << 16 | t[b as usize] as u64 }
        };
        turned_rows(
            |x, y| {
                let i = 3 * (y * m + x);
                0xFFFF << 48 | (of(&self.codes, &ta, pa, i) + of(&to.codes, &tb, pb, i))
            },
            m,
            rows,
            d,
            y0,
            y1,
            turn,
        );
    }

    /// Rows `y0` to `y1` of the frame drawn into a square `d` a side at `turn`, as `turned_rows` draws a picture; a pixel with no value is `plane`.
    pub fn rows(&self, dark: &[u16; 256], plane: u64, rows: &mut [u64], d: usize, y0: usize, y1: usize, turn: (f32, f32)) {
        let m = self.m;
        turned_rows(
            |x, y| {
                let i = 3 * (y * m + x);
                let (r, g, b) = (self.codes[i], self.codes[i + 1], self.codes[i + 2]);
                if r == 0 { plane } else { 0xFFFF << 48 | (dark[r as usize] as u64) << 32 | (dark[g as usize] as u64) << 16 | dark[b as usize] as u64 }
            },
            m,
            rows,
            d,
            y0,
            y1,
            turn,
        );
    }
}

/// The fetch a puck and the host's tool share: a GET of `base` and the want's path thru Mahere's plain HTTP client (its kept connections, its one dial a platform), the body of a 200 or nothing.
pub fn source(base: &str) -> impl FnMut(&Want) -> Option<Vec<u8>> + '_ {
    move |want| match mahere_engine::plain_http::get(&format!("{base}/{}", want.path()), None) {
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

    /// The crosshairs on an even grey: the middle a stop up, its neighbours on the lines near half a stop, the lines' ends and every pixel off them as they were, and nothing of part α touched.
    #[test]
    fn the_cross_lifts_its_lines() {
        let light = |p: u64| vsf::colour::convert::linearize_gamma2tanh_u16_f32(65535 - (p >> 32) as u16);
        for d in [64usize, 65] {
            let grey = pixel([0.125; 3]);
            let mut px = vec![grey; d * d];
            px[0] = 0x8000 << 48;
            cross(&mut px, d);
            let mid = d / 2;
            let near = |got: f32, want: f32| (got / want - 1.).abs() < 1. / (1 << 6) as f32;
            assert!(near(light(px[mid * d + mid]), 1.), "the middle is paper white");
            for (x, y) in [(mid + 1, mid + 1), (mid - 1, mid - 1), (mid + 1, mid - 1), (mid - 1, mid + 1)] {
                assert!(near(light(px[y * d + x]), 0.0625), "a diagonal beside the middle is a stop down");
            }
            let reach = (d as f32 * 0.5 * core::f32::consts::FRAC_1_SQRT_2) as usize;
            assert!(near(light(px[(mid + reach) * d + mid + reach]), 0.125) && px[(mid + reach + 1) * d + mid + reach + 1] == grey, "a diagonal ends at nothing on the circle's edge");
            assert!(near(light(px[mid * d + mid + 1]), 0.125 * core::f32::consts::SQRT_2), "the row beside the middle is half a stop up");
            assert!(near(light(px[(mid - 1) * d + mid]), 0.125 * core::f32::consts::SQRT_2), "the column beside the middle is half a stop up");
            assert!(near(light(px[mid * d]), 0.125) && near(light(px[(d - 1) * d + mid]), 0.125), "the lines end at nothing");
            assert_eq!(px[0], 0x8000 << 48);
            assert!((0..d * d).all(|i| i / d == mid || i % d == mid || (i / d).abs_diff(mid) == (i % d).abs_diff(mid) || i == 0 || px[i] == grey), "nothing off the lines moves");
        }
    }

    /// The loop's blend at its two ends is each frame alone to the bit, and between them every channel lies between the two frames' and the pixel is opaque.
    #[test]
    fn a_blend_ends_on_each_frame() {
        let m = 8;
        let codes = |seed: u32| -> Vec<u8> { (0..3 * m * m).map(|i| ((i as u32).wrapping_mul(2654435761).wrapping_add(seed) >> 13) as u8).collect() };
        let (a, b) = (Frame { m, tone: 0, codes: codes(1) }, Frame { m, tone: 0, codes: codes(77) });
        let (da, db) = (a.darkness(), b.darkness());
        let plane = 0xFFFF_1234_5678_9ABCu64;
        let draw = |f: &dyn Fn(&mut [u64])| {
            let mut px = vec![0u64; m * m];
            f(&mut px);
            px
        };
        let turn = (1., 0.);
        let alone_a = draw(&|px| a.rows(&da, plane, px, m, 0, m, turn));
        let alone_b = draw(&|px| b.rows(&db, plane, px, m, 0, m, turn));
        assert_eq!(draw(&|px| a.rows_between(&b, 0, &da, &db, plane, px, m, 0, m, turn)), alone_a);
        assert_eq!(draw(&|px| a.rows_between(&b, 1 << 16, &da, &db, plane, px, m, 0, m, turn)), alone_b);
        let half = draw(&|px| a.rows_between(&b, 1 << 15, &da, &db, plane, px, m, 0, m, turn));
        for i in 0..m * m {
            assert_eq!(half[i] >> 48, 0xFFFF);
            for s in [32, 16, 0] {
                let ch = |p: u64| (p >> s) & 0xFFFF;
                let (lo, hi) = (ch(alone_a[i]).min(ch(alone_b[i])), ch(alone_a[i]).max(ch(alone_b[i])));
                // Each part is floored, so the sum may sit one under the lower of the two.
                assert!(ch(half[i]) + 1 >= lo && ch(half[i]) <= hi, "{i} {s}: {} not in {lo}..{hi}", ch(half[i]));
            }
        }
    }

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

    /// A frame from the map is the picture `paint` makes of the same cells, pixel for pixel, and a pixel no cell covers is the plane.
    #[test]
    fn frame_is_the_painted_picture() {
        let view = View { lat: 27.5, lon: -113., km: 150. };
        let depth = 5;
        let map = view.map(depth);
        assert_eq!(map.m, view.full(depth));
        // Every cell but the last the map names, each texel its own bytes.
        let cells: Vec<(CellKey, ImgCell)> = map.keys[..map.keys.len() - 1]
            .iter()
            .enumerate()
            .map(|(n, k)| {
                let mut c = ImgCell::new();
                for i in 0..TRI {
                    c.red[i] = (i * 7 + n) as u8;
                    c.green[i] = (i * 13 + 5 * n) as u8;
                    c.blue[i] = (i * 3 + 11 * n) as u8;
                }
                (*k, c)
            })
            .collect();
        let frame = map.frame(&cells);
        let plane = 0xFFFF_0123_4567_89AB;
        let painted: Vec<u64> = view.paint(map.m, depth, &cells).into_iter().map(|l| l.map_or(plane, pixel)).collect();
        let mut rows = vec![0u64; map.m * map.m];
        frame.rows(&frame.darkness(), plane, &mut rows, map.m, 0, map.m, (1., 0.));
        assert!(rows == painted);
        assert!(painted.iter().any(|&p| p == plane) && painted.iter().any(|&p| p != plane));
    }

    /// A tap goes round the three pictures, and a number that names none is none.
    #[test]
    fn kept_spans_stand_before_the_server_s() {
        let at = |s: f64| VsfType::e(vsf::EagleTime::from_seconds_f64(s).et_type().clone());
        let cell = |n: u8| (CellKey { depth: 2, prefix: n as u64 }, [n; 32]);
        let spans = |v: &[(f64, u8)]| Spans { spans: v.iter().map(|&(s, n)| Span { start: at(s), cells: vec![cell(n)] }).collect() };
        // Kept: two old spans, and two scans of a span the server now names closed.
        let kept = spans(&[(1000., 1), (8200., 2), (15400., 3), (16000., 4)]);
        let server = spans(&[(15400., 5), (22600., 6)]);
        let doc = server.after(kept).document(18, 7, Picture::Emitted).unwrap();
        let (bird, face, picture, got) = Spans::read(&doc).unwrap();
        assert_eq!((bird, face, picture), (18, 7, Picture::Emitted));
        assert!(Spans::parse(&doc, 18, 7, Picture::Daylight).is_none());
        let seen: Vec<(f64, u8)> = got.spans.iter().map(|s| (seconds(&s.start), s.cells[0].1[0])).collect();
        assert_eq!(seen, vec![(1000., 1), (8200., 2), (15400., 5), (22600., 6)]);
        assert_eq!(got.spans[0].cells[0].0, CellKey { depth: 2, prefix: 1 });
        // A server with nothing leaves what was kept.
        assert_eq!(Spans { spans: Vec::new() }.after(spans(&[(1000., 1)])).spans.len(), 1);
    }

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
    /// The spans of the face the view's middle is on could not be fetched, were not that face's, or name nothing.
    NoList,
    /// The newest entry is the one the caller already holds: nothing new to fetch.
    Same,
}

/// What a view is painted from: the bird, the newest entry's start, the depth and the cells of its newest scan that were fetched and are what the spans say.
pub struct Gathered {
    pub bird: Bird,
    /// The start of the entry the scan came from: what a later `gather` is told as `unless`.
    pub start: VsfType,
    pub depth: u8,
    /// The deepest depth the entry has: what `View::depth` is held to.
    pub deepest: u8,
    pub cells: Vec<(CellKey, ImgCell)>,
    /// The blocks the view touches that the entry names, and of them those that could not be fetched or were not what the spans said.
    pub wanted: usize,
    pub failed: usize,
}

/// Everything a square of `px` pixels needs of one picture as it is now, fetched: `get(want)` gives the bytes of a face's spans or of a block (`Want`), or None.
/// The newest entry of the face's spans is gathered as any other (`gather_span`) and its newest scan given: while a span fills that entry is one scan, so the fetch is a picture a cell.
/// `unless`: the start of the entry the caller holds for this same view; spans whose newest entry is that one end the fetch there (`Refused::Same`), at the cost of the one document.
/// `progress(done, of)`: how many of the blocks the square needs have been asked for, said once the spans are read (0) and after each block, had or not.
pub fn gather(view: &View, picture: Picture, px: usize, unless: Option<&VsfType>, mut get: impl FnMut(&Want) -> Option<Vec<u8>>, progress: impl FnMut(usize, usize)) -> Result<Gathered, Refused> {
    let bird = bird_for(view.lat, view.lon).ok_or(Refused::OutOfCoverage)?;
    let mut blocks = Blocks { bird, picture, faces: Vec::new() };
    let start = blocks.starts(view, &mut get).pop().ok_or(Refused::NoList)?;
    if unless == Some(&start) {
        return Err(Refused::Same);
    }
    let mut span = gather_span(view, px, &start, &mut blocks, &mut get, progress)?;
    // No scan whole (a block withheld from every one, or none fetched): nothing to paint, and every block wanted counts as failed.
    let cells = span.scans.pop().map(|(_, cells)| cells);
    let failed = if cells.is_some() { span.failed } else { span.wanted };
    Ok(Gathered { bird, start, depth: span.depth, deepest: span.deepest, cells: cells.unwrap_or_default(), wanted: span.wanted, failed })
}
