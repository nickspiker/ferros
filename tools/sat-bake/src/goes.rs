//! One GOES ABI full-disk scan from NOAA's public bucket: the listing, the bands' files read lazily over HTTP range requests, and the fixed grid (GOES-R Product User Guide, 4.2.8).
//! The reader's shape is the trial tool's (c6-amoled tools/goes `abi.rs`), which chose the daylight view.

use hdf5_reader::storage::{BlockCacheStorage, RangeRequestStorage};
use hdf5_reader::{Dataset, Hdf5File, SliceInfo, SliceInfoElem};
use mahere_tiles::CellKey;
use rayon::prelude::*;
use std::sync::Arc;

/// The dual-stack endpoint of the bird's bucket.
fn bucket(bird: &str) -> String {
    format!("https://noaa-goes{bird}.s3.dualstack.us-east-1.amazonaws.com")
}

/// One HTTP agent for every request, with a limit on each: a connection that goes quiet would otherwise block for good.
pub(crate) fn agent() -> &'static ureq::Agent {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    AGENT.get_or_init(|| ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(120))).build().into())
}

/// One request to a bucket, asked again when it fails: up to eight times, half a second apart.
/// The bucket resets a connection now and then, more when a hundred are open at once ("Connection reset by peer", 2026-12-24 and 25, which lost a survey of 48 scans at its first), and four tries at once in a row were seen to fail together.
/// WHY the wait, where this tree keeps no timers: the refusal is the far end's, nothing here rings when it relents, and the tool is a batch job on the host with no one waiting on a frame.
pub(crate) fn again<T, E>(mut ask: impl FnMut() -> Result<T, E>) -> Result<T, E> {
    let mut got = ask();
    for _ in 1..1 << 3 {
        if got.is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1 << 9));
        got = ask();
    }
    got
}

/// The object keys under a prefix (an hour's folder is well under the listing's page of 1000).
fn list(bird: &str, prefix: &str) -> Result<Vec<String>, String> {
    keys(&bucket(bird), prefix)
}

/// The object keys under a prefix of a bucket, by the bucket's address.
pub(crate) fn keys(bucket: &str, prefix: &str) -> Result<Vec<String>, String> {
    let xml = again(|| agent().get(&format!("{bucket}/?list-type=2&prefix={prefix}")).call().map_err(|e| e.to_string())?.body_mut().read_to_string().map_err(|e| e.to_string()))?;
    Ok(xml.split("<Key>").skip(1).filter_map(|s| s.split("</Key>").next()).map(str::to_string).collect())
}

/// A scan: NOAA's own name for its start (the year, the day of the year, the time and tenths, as its keys spell it) and the keys of the bands asked, in the order asked.
pub struct Scan {
    pub start: String,
    pub keys: Vec<String>,
}

/// A radiance key's band and its scan start as the key spells it: `...M6C05_G18_s20263571200212_e...`.
fn parse<'a>(bird: &str, key: &'a str) -> Option<(u8, &'a str)> {
    let m = format!("_G{bird}_s");
    let c = key.find(&m)?;
    Some((key.get(c - 2..c)?.parse().ok()?, key.get(c + m.len()..c + m.len() + 14)?))
}

/// The scan that starts at `start`, or the latest that holds every band of `bands`: the bucket's hour folders from this hour back three.
/// The clock is read only to name NOAA's folders, which are spelled in UTC.
pub fn find_scan(bird: &str, start: Option<&str>, bands: &[u8]) -> Result<Scan, String> {
    let now = chrono::Utc::now();
    let mut keys: Vec<String> = Vec::new();
    match start {
        Some(s) => {
            let (year, day, hour) = (s.get(0..4).ok_or("--scan: too short")?, s.get(4..7).ok_or("--scan: too short")?, s.get(7..9).ok_or("--scan: too short")?);
            keys.extend(list(bird, &format!("ABI-L1b-RadF/{year}/{day}/{hour}/"))?);
        }
        None => {
            for back in 0..4 {
                keys.extend(list(bird, &format!("ABI-L1b-RadF/{}/", (now - chrono::Duration::hours(back)).format("%Y/%j/%H")))?);
            }
        }
    }
    let mut starts: Vec<&str> = keys.iter().filter_map(|k| parse(bird, k)).map(|(_, s)| s).filter(|s| start.is_none_or(|w| s.starts_with(w))).collect();
    starts.sort();
    starts.dedup();
    for s in starts.into_iter().rev() {
        let of: Vec<Option<&String>> = bands.iter().map(|&b| keys.iter().find(|k| parse(bird, k) == Some((b, s)))).collect();
        if of.iter().all(Option::is_some) {
            return Ok(Scan { start: s.to_string(), keys: of.into_iter().flatten().cloned().collect() });
        }
    }
    Err("no scan with every band in the folders looked at".into())
}

/// Set once when band files are to be fetched whole, each in one request, and the folder they are kept in if one is named.
static WHOLE: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();

/// From here on a band's file is fetched whole in one request, and with a folder kept there under its own name and read from there the next time.
/// For a bake of the whole disc, which reads every block of the file anyway: one request in place of a request a block (four bands took 12 to 26 s by blocks from the owner's line, 2026-12-27).
/// The folder is for trials on a metered line: a scan fetched once is baked as often as wanted.
pub fn whole(keep: Option<std::path::PathBuf>) {
    WHOLE.set(keep).unwrap_or_else(|_| panic!("the whole-file fetch is set once"));
}

/// An HDF5 file from the bird's bucket: whole in memory when `whole` was called, else read lazily over HTTP in 1 MiB blocks, fetched as asked for and kept.
fn open(bird: &str, key: &str) -> Result<Hdf5File, String> {
    let url = format!("{}/{key}", bucket(bird));
    if let Some(keep) = WHOLE.get() {
        let kept = keep.as_ref().map(|dir| dir.join(key.rsplit('/').next().unwrap()));
        if let Some(bytes) = kept.as_ref().and_then(|p| std::fs::read(p).ok()) {
            return Hdf5File::from_vec(bytes).map_err(|e| e.to_string());
        }
        let bytes = again(|| -> Result<Vec<u8>, String> { agent().get(&url).call().map_err(|e| e.to_string())?.body_mut().with_config().limit(u64::MAX).read_to_vec().map_err(|e| e.to_string()) })?;
        if let Some(p) = kept {
            // Written beside its place and renamed: a bake stopped midway leaves no half file under the name.
            let part = p.with_extension("part");
            std::fs::write(&part, &bytes).and_then(|_| std::fs::rename(&part, &p)).map_err(|e| format!("{}: {e}", p.display()))?;
        }
        return Hdf5File::from_vec(bytes).map_err(|e| e.to_string());
    }
    let len: u64 = again(|| agent().head(&url).call().map_err(|e| e.to_string()))?.headers().get("content-length").and_then(|v| v.to_str().ok()?.parse().ok()).ok_or("no length")?;
    let remote = RangeRequestStorage::new(len, move |off, n| {
        let got = again(|| -> std::io::Result<Vec<u8>> {
            let mut r = agent().get(&url).header("Range", format!("bytes={}-{}", off, off + n as u64 - 1)).call().map_err(|e| std::io::Error::other(e.to_string()))?;
            r.body_mut().with_config().limit(u64::MAX).read_to_vec().map_err(|e| std::io::Error::other(e.to_string()))
        });
        Ok(got?)
    });
    Hdf5File::from_storage(Arc::new(BlockCacheStorage::new(Arc::new(remote), 1 << 20, 1 << 10))).map_err(|e| e.to_string())
}

fn attr(d: &Dataset, name: &str) -> Option<f64> {
    d.attribute(name).ok()?.read_as_f64().ok()
}

/// A one-value dataset (32-bit floats, a few 64-bit).
fn scalar(f: &Hdf5File, name: &str) -> Option<f64> {
    let d = f.dataset(name).ok()?;
    match d.read_array::<f32>() {
        Ok(a) => a.iter().next().map(|&v| v as f64),
        Err(_) => d.read_array::<f64>().ok()?.iter().next().copied(),
    }
}

fn e(s: &'static str) -> impl Fn(hdf5_reader::error::Error) -> String {
    move |err| format!("{s}: {err}")
}

/// Where a bird looks from and the ellipsoid it looks at: what `Band::angles` needs, with the sine and cosine of the longitude below the bird worked out once.
pub struct Sight {
    /// The ellipsoid's lesser axis over its greater, squared.
    ratio: f64,
    b: f64,
    h: f64,
    sin0: f64,
    cos0: f64,
    cgms: bool,
}

impl Sight {
    /// The scan angles (x, y; radians) at which the bird sees a place: None where it does not see it.
    /// The place is a unit vector: its z the sine of the geodetic latitude, its x and y the cosine of the latitude times the longitude's cosine and sine (what Mahere's grid hands out before it takes the two inverse functions).
    /// The PUG's own steps (4.2.8.2) with the angles left out: the geocentric latitude's tangent is `ratio` times the geodetic's, so with c the vector's reach in the equator's plane, its cosine and sine are c / m and ratio z / m, m = sqrt(c^2 + ratio^2 z^2); the longitude's turn to the bird's is one rotation of (x, y).
    /// m is above nothing for any unit vector (c and z are not both nothing), so nothing here divides by nothing.
    pub fn angles(&self, [x, y, z]: [f64; 3]) -> Option<(f64, f64)> {
        let c2 = x * x + y * y;
        let m = (c2 + self.ratio * self.ratio * z * z).sqrt();
        let rc = self.b / (1. - (1. - self.ratio) * c2 / (m * m)).sqrt() / m;
        let (sx, sy, sz) = (self.h - rc * (x * self.cos0 + y * self.sin0), -rc * (y * self.cos0 - x * self.sin0), rc * self.ratio * z);
        // Behind the limb: the PUG's own test.
        if self.h * (self.h - sx) < sy * sy + sz * sz / self.ratio {
            return None;
        }
        let s = (sx * sx + sy * sy + sz * sz).sqrt();
        Some(if self.cgms { ((-sy / sx).atan(), (sz / s).asin()) } else { ((-sy / s).asin(), (sz / sx).atan()) })
    }
}

/// One band of a scan over the rows and columns the asked cells reach: reflectance factor a sample, NaN where the file holds none.
pub struct Band {
    /// The ellipsoid's axes (m), the bird's distance from the Earth's centre (m), the longitude below it (radians).
    a: f64,
    b: f64,
    h: f64,
    lon0: f64,
    /// Which mirror axis the other rides on.
    /// ABI's fixed grid: x is the angle off the plane thru the poles and y is measured within that plane's turn about the east-west axis (PUG 4.2.8).
    /// The CGMS normalised projection, Himawari's: the other way about, y the angle off the equator's plane and x measured within it (CGMS LRIT/HRIT Global Specification, 4.4.3.2).
    cgms: bool,
    /// Scan angle of index i is offset + i times step, for the columns (x) and the rows (y).
    x: (f64, f64),
    y: (f64, f64),
    /// The window read: its first row and column, its rows and columns.
    r0: i64,
    c0: i64,
    rows: i64,
    cols: i64,
    refl: Vec<f32>,
    /// The band's central wavelength (um), as its file names it.
    pub um: f64,
}

impl Band {
    /// The scan angles (x, y; radians) at which the bird sees a place, geodetic degrees (PUG 4.2.8.2): None where it does not see it.
    /// They are the bird's, not the band's: every band of one scan has the same ellipsoid, height and longitude, so a bake works them out once a place and asks each band with them (`place`).
    pub fn angles(&self, lat: f64, lon: f64) -> Option<(f64, f64)> {
        let ((sa, ca), (so, co)) = (lat.to_radians().sin_cos(), lon.to_radians().sin_cos());
        self.sight().angles([ca * co, ca * so, sa])
    }

    /// The bird's view of the ellipsoid, for many places in a row (`Sight::angles`).
    pub fn sight(&self) -> Sight {
        let (sin0, cos0) = self.lon0.sin_cos();
        Sight { ratio: (self.b * self.b) / (self.a * self.a), b: self.b, h: self.h, sin0, cos0, cgms: self.cgms }
    }

    /// Whether `other` is seen from the same place over the same ellipsoid: its scan angles are then this band's.
    pub fn same_view(&self, other: &Band) -> bool {
        (self.a, self.b, self.h, self.lon0, self.cgms) == (other.a, other.b, other.h, other.lon0, other.cgms)
    }

    /// A thermal band (its samples brightness temperatures, K) with every sample the temperature of the mean radiance of the samples within `half` of it each way, at the band's own wavelength (Planck's law at one wavelength: a sample's radiance goes as 1 / (e^(x / T) - 1), x = 14387.77 um K over the wavelength).
    /// For a ratio of two bands, taken after the mean (owner, 2026-12-26: "divide after average"): two bands of one scan lie a few hundredths of a sample apart and are not equally sharp, and at a coast the ratio of single samples draws that as a dark line on one side and a bright one on the other.
    /// A sample with no value stays none; a neighbour with none is left out of its mean.
    pub fn widened(&self, half: i64) -> Band {
        let x = 14387.77 / self.um as f32;
        // Each sample's radiance once (no value stays none), then each row's means on its own thread: an exponential a sample in place of one a neighbour.
        let rad: Vec<f64> = self.refl.par_iter().map(|&t| 1. / ((x / t).exp() as f64 - 1.)).collect();
        let mut refl = vec![f32::NAN; self.refl.len()];
        refl.par_chunks_mut(self.cols as usize).enumerate().for_each(|(r, row)| {
            let r = r as i64;
            for c in 0..self.cols {
                if !rad[(r * self.cols + c) as usize].is_finite() {
                    continue;
                }
                let (mut sum, mut held) = (0f64, 0u32);
                // WHY the two bounds a way: a sample at the window's edge has no neighbour past it, and the index would be before the slice or in another row.
                for rr in (r - half).max(0)..=(r + half).min(self.rows - 1) {
                    for cc in (c - half).max(0)..=(c + half).min(self.cols - 1) {
                        let l = rad[(rr * self.cols + cc) as usize];
                        if l.is_finite() {
                            sum += l;
                            held += 1;
                        }
                    }
                }
                // The sample itself holds a value, so the mean is of one at least.
                row[c as usize] = x / ((held as f64 / sum) as f32 + 1.).ln();
            }
        });
        Band { a: self.a, b: self.b, h: self.h, lon0: self.lon0, cgms: self.cgms, x: self.x, y: self.y, r0: self.r0, c0: self.c0, rows: self.rows, cols: self.cols, refl, um: self.um }
    }

    /// The same grid and window holding other values, one a sample: a picture's channel worked out once a sample of the scan, for `place` and `held` to read.
    pub fn with(&self, refl: Vec<f32>) -> Band {
        assert_eq!(refl.len(), self.refl.len());
        Band { a: self.a, b: self.b, h: self.h, lon0: self.lon0, cgms: self.cgms, x: self.x, y: self.y, r0: self.r0, c0: self.c0, rows: self.rows, cols: self.cols, refl, um: self.um }
    }

    /// The band at half the samples each way: each sample the mean of the four it covers that hold a value, none where none does.
    /// For the 1 km bands, brought to the 2 km grid every thermal band lies on (owner, 2026-12-27: "2km ceiling, I don't see any reason to increase it."): a reflectance factor is linear in light, so the mean of four is the light of the larger sample.
    /// Sample j of the half grid covers samples 2j and 2j + 1 of the file's, so its angle is the file's offset plus half a step, plus j double steps: ABI's 2 km fixed grid exactly (its first angle is the 1 km grid's plus 14 urad, half of 28).
    /// The window starts at the first even row and column and ends at the last whole pair, so every index below lies in the window read.
    pub fn halved(&self) -> Band {
        let (r0, c0) = ((self.r0 + 1) / 2, (self.c0 + 1) / 2);
        let (rows, cols) = ((self.r0 + self.rows) / 2 - r0, (self.c0 + self.cols) / 2 - c0);
        let mut refl = vec![f32::NAN; (rows * cols) as usize];
        refl.par_chunks_mut(cols as usize).enumerate().for_each(|(j, row)| {
            let r = 2 * (r0 + j as i64) - self.r0;
            for (i, out) in row.iter_mut().enumerate() {
                let c = 2 * (c0 + i as i64) - self.c0;
                let (mut sum, mut held) = (0f32, 0u32);
                for (dr, dc) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                    let v = self.refl[((r + dr) * self.cols + c + dc) as usize];
                    if v.is_finite() {
                        sum += v;
                        held += 1;
                    }
                }
                // No sample held: 0 / 0, no value.
                *out = sum / held as f32;
            }
        });
        Band { a: self.a, b: self.b, h: self.h, lon0: self.lon0, cgms: self.cgms, x: (self.x.0 + self.x.1 / 2., self.x.1 * 2.), y: (self.y.0 + self.y.1 / 2., self.y.1 * 2.), r0, c0, rows, cols, refl, um: self.um }
    }

    /// Where scan angles (x, y) fall among the window's samples: the index of the sample above and left of them, and how far toward the next row and the next column they lie (0 to 1).
    /// None where the four samples about them are not all in the window.
    /// Every band of one grid and window shares the answer, so a bake asks once a place and reads each channel with it (`held`).
    pub fn place(&self, (ax, ay): (f64, f64)) -> Option<(usize, f32, f32)> {
        let (r, c) = ((ay - self.y.0) / self.y.1 - self.r0 as f64, (ax - self.x.0) / self.x.1 - self.c0 as f64);
        let (r0, c0) = (r.floor(), c.floor());
        // WHY the bounds: a place the bird sees can lie outside the window read (the window is the asked cells' reach, cut to the file's shape), and the index comes from geometry, not from a loop over the window.
        if r0 < 0. || c0 < 0. || r0 as i64 + 1 >= self.rows || c0 as i64 + 1 >= self.cols {
            return None;
        }
        Some(((r0 as i64 * self.cols + c0 as i64) as usize, (r - r0) as f32, (c - c0) as f32))
    }

    /// The value at a `place` between the four samples about it, each weighed by its nearness, a sample with no value left out and the rest's weights made whole again: None where none of the four holds a value.
    /// At the limb and at a hole the picture then reaches as far as its samples do, where `between` gives up a sample early.
    pub fn held(&self, (i, fr, fc): (usize, f32, f32)) -> Option<f32> {
        let cols = self.cols as usize;
        let (mut sum, mut weight) = (0f32, 0f32);
        for (k, w) in [(i, (1. - fr) * (1. - fc)), (i + 1, (1. - fr) * fc), (i + cols, fr * (1. - fc)), (i + cols + 1, fr * fc)] {
            let v = self.refl[k];
            if v.is_finite() {
                sum += v * w;
                weight += w;
            }
        }
        (weight > 0.).then(|| sum / weight)
    }

    /// The mean reflectance factor over rows [r0, r1) and columns [c0, c1) of the window, a sample with no value counted as no light.
    /// Space past the limb holds no value, so a block the limb crosses comes out as the share of it the Earth covers: the limb is smooth at any size, where a mean of only the samples that hold a value drew it as a stair of whole blocks (owner, 2026-12-24: "the edge looks like someone hacked it off with a chisel").
    /// WHY the range test: a caller's rectangle comes from the picture's geometry and may reach past the window; what lies outside is no light, as space is.
    pub fn mean(&self, r0: i64, r1: i64, c0: i64, c1: i64) -> f32 {
        let mut sum = 0f64;
        for r in r0.max(0)..r1.min(self.rows) {
            for c in c0.max(0)..c1.min(self.cols) {
                let v = self.refl[(r * self.cols + c) as usize];
                if v.is_finite() {
                    sum += v as f64;
                }
            }
        }
        (sum / ((r1 - r0) * (c1 - c0)) as f64) as f32
    }

    /// The value at scan angles (x, y) between the four samples about them, each weighed by its nearness: None outside the window, or where any of the four holds none.
    /// For a view drawn finer than the samples, which the nearest sample would draw as blocks.
    pub fn between(&self, (ax, ay): (f64, f64)) -> Option<f32> {
        let (r, c) = ((ay - self.y.0) / self.y.1 - self.r0 as f64, (ax - self.x.0) / self.x.1 - self.c0 as f64);
        let (r0, c0) = (r.floor(), c.floor());
        // WHY the bounds: a place the bird sees can lie outside the window read (the window is the asked cells' reach, cut to the file's shape), and the index comes from geometry, not from a loop over the window.
        if r0 < 0. || c0 < 0. || r0 as i64 + 1 >= self.rows || c0 as i64 + 1 >= self.cols {
            return None;
        }
        let (fr, fc) = ((r - r0) as f32, (c - c0) as f32);
        let at = |dr: i64, dc: i64| self.refl[((r0 as i64 + dr) * self.cols + c0 as i64 + dc) as usize];
        let v = (at(0, 0) * (1. - fc) + at(0, 1) * fc) * (1. - fr) + (at(1, 0) * (1. - fc) + at(1, 1) * fc) * fr;
        v.is_finite().then_some(v)
    }

    /// Every sample of the window, row after row.
    pub fn values(&self) -> &[f32] {
        &self.refl
    }

    /// The mean of the samples that hold a value over rows [r0, r1) and columns [c0, c1) of the window, and the share of the rectangle they are.
    /// For a quantity that is not light, a temperature: no value cannot count as zero in its mean, so the share is given beside it for the caller to weigh the light it makes of the mean.
    /// WHY the range test: as `mean`'s.
    pub fn mean_held(&self, r0: i64, r1: i64, c0: i64, c1: i64) -> (f32, f32) {
        let (mut sum, mut held) = (0f64, 0u64);
        for r in r0.max(0)..r1.min(self.rows) {
            for c in c0.max(0)..c1.min(self.cols) {
                let v = self.refl[(r * self.cols + c) as usize];
                if v.is_finite() {
                    sum += v as f64;
                    held += 1;
                }
            }
        }
        // No sample held: the mean has no value (0 / 0), and the share is nothing.
        ((sum / held as f64) as f32, (held as f64 / ((r1 - r0) * (c1 - c0)) as f64) as f32)
    }

    /// The window's rows and columns.
    pub fn shape(&self) -> (i64, i64) {
        (self.rows, self.cols)
    }

    /// How far the samples that hold a value reach from the point under the bird, in samples: up and down its column, left and right along its row.
    /// Beside `disc`'s radii it says how near the limb the scan's values go.
    pub fn reach(&self) -> (i64, i64, i64, i64) {
        let (r, c, _, _) = self.disc();
        let (r, c) = (r as i64, c as i64);
        let held = |r: i64, c: i64| self.refl[(r * self.cols + c) as usize].is_finite();
        let up = (0..=r).rev().take_while(|&k| held(k, c)).count() as i64;
        let down = (r..self.rows).take_while(|&k| held(k, c)).count() as i64;
        let left = (0..=c).rev().take_while(|&k| held(r, k)).count() as i64;
        let right = (c..self.cols).take_while(|&k| held(r, k)).count() as i64;
        (up, down, left, right)
    }

    /// The scan angle between two rows and between two columns, radians.
    pub fn steps(&self) -> (f64, f64) {
        (self.y.1, self.x.1)
    }

    /// The Earth's disc in the window's samples: the row and column of the point under the bird, and the disc's radius toward the pole (rows) and along the equator (columns).
    /// The limb is where the line of sight touches the ellipsoid: sin x = a / h in the equator's plane, tan y = b / sqrt(h^2 - a^2) in the plane thru the poles.
    pub fn disc(&self) -> (f64, f64, f64, f64) {
        let polar = (self.b / (self.h * self.h - self.a * self.a).sqrt()).atan();
        let equator = (self.a / self.h).asin();
        (-self.y.0 / self.y.1 - self.r0 as f64, -self.x.0 / self.x.1 - self.c0 as f64, (polar / self.y.1).abs(), (equator / self.x.1).abs())
    }

    /// A band read whole by another bird's reader, on the CGMS projection: the ellipsoid's axes and the bird's distance from the Earth's centre (m), the longitude below it (radians), each axis's scan angle (offset, step; radians) and the samples, `rows` rows of `cols`.
    pub fn cgms(a: f64, b: f64, h: f64, lon0: f64, x: (f64, f64), y: (f64, f64), rows: i64, cols: i64, refl: Vec<f32>, um: f64) -> Band {
        assert_eq!(refl.len() as i64, rows * cols);
        Band { a, b, h, lon0, cgms: true, x, y, r0: 0, c0: 0, rows, cols, refl, um }
    }

    /// The band's file opened and the window under `keys` read; with no keys, the whole of it.
    /// A thermal band's samples are brightness temperature in kelvin, or with `radiance` the radiance itself, W / (m^2 sr um).
    pub fn read(bird: &str, key: &str, keys: Option<&[CellKey]>, radiance: bool) -> Result<Band, String> {
        let f = open(bird, key)?;
        let rad = f.dataset("Rad").map_err(e("Rad"))?;
        let proj = f.dataset("goes_imager_projection").map_err(e("projection"))?;
        let (x, y) = (f.dataset("x").map_err(e("x"))?, f.dataset("y").map_err(e("y"))?);
        let a = attr(&proj, "semi_major_axis").ok_or("no semi_major_axis")?;
        let shape = rad.shape().to_vec();
        let mut band = Band {
            a,
            b: attr(&proj, "semi_minor_axis").ok_or("no semi_minor_axis")?,
            h: attr(&proj, "perspective_point_height").ok_or("no perspective_point_height")? + a,
            lon0: attr(&proj, "longitude_of_projection_origin").ok_or("no longitude_of_projection_origin")?.to_radians(),
            cgms: false,
            x: (attr(&x, "add_offset").unwrap_or(0.), attr(&x, "scale_factor").ok_or("no x scale")?),
            y: (attr(&y, "add_offset").unwrap_or(0.), attr(&y, "scale_factor").ok_or("no y scale")?),
            r0: 0,
            c0: 0,
            rows: 0,
            cols: 0,
            refl: Vec::new(),
            um: scalar(&f, "band_wavelength").ok_or("no band_wavelength")?,
        };
        // The window: the rows and columns the cells' edges and insides reach, on a lattice of sixteen steps a side, and a margin; cut to the file's shape.
        let (mut r0, mut r1, mut c0, mut c1) = (i64::MAX, i64::MIN, i64::MAX, i64::MIN);
        const STEPS: usize = 1 << 4;
        for k in keys.unwrap_or(&[]) {
            let (u0, v0, size) = k.uv_rect();
            for j in 0..=STEPS {
                for i in 0..=STEPS {
                    let (lat, lon) = mahere_coord::uv_to_lat_lon(k.diamond(), u0 + size * i as f64 / STEPS as f64, v0 + size * j as f64 / STEPS as f64);
                    if let Some((r, c)) = band.angles(lat, lon).map(|(ax, ay)| ((ay - band.y.0) / band.y.1, (ax - band.x.0) / band.x.1)) {
                        (r0, r1, c0, c1) = (r0.min(r as i64), r1.max(r as i64), c0.min(c as i64), c1.max(c as i64));
                    }
                }
            }
        }
        if keys.is_some() && r0 > r1 {
            return Err("none of the cells asked is on the bird's disc".into());
        }
        const MARGIN: i64 = 1 << 5;
        let (r0, r1, c0, c1) = match keys {
            Some(_) => ((r0 - MARGIN).max(0), (r1 + MARGIN).min(shape[0] as i64), (c0 - MARGIN).max(0), (c1 + MARGIN).min(shape[1] as i64)),
            None => (0, shape[0] as i64, 0, shape[1] as i64),
        };
        let sel = SliceInfo { selections: vec![SliceInfoElem::Slice { start: r0 as u64, end: r1 as u64, step: 1 }, SliceInfoElem::Slice { start: c0 as u64, end: c1 as u64, step: 1 }] };
        let raw = rad.read_slice::<i16>(&sel).map_err(e("Rad slice"))?;
        let dqf = f.dataset("DQF").map_err(e("DQF"))?.read_slice::<i8>(&sel).map_err(e("DQF slice"))?;
        let unsigned = rad.attribute("_Unsigned").ok().and_then(|a| a.read_string().ok()).is_some_and(|s| s == "true");
        let (scale, offset, fill) = (attr(&rad, "scale_factor").unwrap_or(1.), attr(&rad, "add_offset").unwrap_or(0.), attr(&rad, "_FillValue"));
        // Radiance to reflectance factor: the file's own kappa0 (bands 1 to 6).
        // A thermal band's file holds the Planck coefficients in its place: its radiance (mW / (m^2 sr cm^-1)) becomes brightness temperature in kelvin, (fk2 / ln(fk1 / L + 1) - bc1) / bc2 (PUG volume 3, 7.1.3.6.1.3).
        // Every file names both sets, and the set that is not the band's holds a fill value, which is not above nothing: fk1 above nothing says thermal, else kappa0 above nothing says reflective.
        let kappa = scalar(&f, "kappa0").filter(|&k| k > 0.);
        let planck = ["planck_fk1", "planck_fk2", "planck_bc1", "planck_bc2"].map(|n| scalar(&f, n).filter(|v| v.is_finite()));
        let value: Box<dyn Fn(f64) -> f32 + Sync> = match (planck, kappa) {
            // No radiance has no temperature: the logarithm has no value there.
            ([Some(fk1), ..], _) if fk1 > 0. && radiance => {
                // The file's radiance is a wavenumber's (mW / (m^2 sr cm^-1)); a um at the band's wavelength l um holds 10^4 / l^2 wavenumbers, and a mW is a thousandth: 10 / l^2 makes it W / (m^2 sr um), the unit Himawari's files hold.
                let l = scalar(&f, "band_wavelength").ok_or("no band_wavelength")?;
                Box::new(move |rad| (rad * 10. / (l * l)) as f32)
            }
            ([Some(fk1), Some(fk2), Some(bc1), Some(bc2)], _) if fk1 > 0. => Box::new(move |rad| if rad > 0. { ((fk2 / (fk1 / rad + 1.).ln() - bc1) / bc2) as f32 } else { f32::NAN }),
            (_, Some(k)) => Box::new(move |rad| (rad * k) as f32),
            _ => return Err("neither kappa0 nor the Planck coefficients: not a band this reads".into()),
        };
        band.refl = raw
            .iter()
            .zip(dqf.iter())
            .map(|(&q, &dq)| {
                let v = if unsigned { q as u16 as f64 } else { q as f64 };
                // DQF 0 good, 1 conditionally usable, 2 out of range: a saturated sample still holds the count the detector stopped at, a floor on the truth and better than a hole.
                // 3 is no value and 4 the focal plane too warm to trust.
                if Some(v) == fill || dq as u8 > 2 { f32::NAN } else { value(v * scale + offset) }
            })
            .collect();
        (band.r0, band.c0, band.rows, band.cols) = (r0, c0, r1 - r0, c1 - c0);
        Ok(band)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `Sight::angles` against the PUG's steps written out with their angles (4.2.8.2), over the hemisphere under GOES-18, both mirror orders.
    #[test]
    fn sight_is_the_pug_s() {
        for cgms in [false, true] {
            let band = Band { a: 6378137., b: 6356752.31414, h: 42164160., lon0: (-137f64).to_radians(), cgms, x: (0., 1.), y: (0., 1.), r0: 0, c0: 0, rows: 0, cols: 0, refl: Vec::new(), um: 1. };
            let mut seen = 0;
            for lat in (-88..=88).step_by(4) {
                for lon in (-220..=-50).step_by(5) {
                    let (la, lo) = ((lat as f64).to_radians(), (lon as f64).to_radians() - band.lon0);
                    let ratio = (band.b * band.b) / (band.a * band.a);
                    let lc = (ratio * la.tan()).atan();
                    let rc = band.b / (1. - (1. - ratio) * lc.cos() * lc.cos()).sqrt();
                    let (sx, sy, sz) = (band.h - rc * lc.cos() * lo.cos(), -rc * lc.cos() * lo.sin(), rc * lc.sin());
                    let s = (sx * sx + sy * sy + sz * sz).sqrt();
                    let want = (band.h * (band.h - sx) >= sy * sy + sz * sz / ratio).then(|| if cgms { ((-sy / sx).atan(), (sz / s).asin()) } else { ((-sy / s).asin(), (sz / sx).atan()) });
                    let got = band.angles(lat as f64, lon as f64);
                    match (want, got) {
                        (Some(w), Some(g)) => {
                            // A scan sample is 56 urad: a billionth of that is far under anything a picture holds.
                            assert!((w.0 - g.0).abs() < 1e-13 && (w.1 - g.1).abs() < 1e-13, "{lat} {lon}: {w:?} {g:?}");
                            seen += 1;
                        }
                        (None, None) => {}
                        _ => panic!("{lat} {lon}: one sees the place and the other does not"),
                    }
                }
            }
            assert!(seen > 1 << 8);
        }
    }
}
