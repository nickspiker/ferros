//! One GOES ABI full-disk scan from NOAA's public bucket: the listing, the bands' files read lazily over HTTP range requests, and the fixed grid (GOES-R Product User Guide, 4.2.8).
//! The reader's shape is the trial tool's (c6-amoled tools/goes `abi.rs`), which chose the daylight view.

use hdf5_reader::storage::{BlockCacheStorage, RangeRequestStorage};
use hdf5_reader::{Dataset, Hdf5File, SliceInfo, SliceInfoElem};
use mahere_tiles::CellKey;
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

/// An HDF5 file read lazily over HTTP: 1 MiB blocks, fetched as asked for and kept.
fn open(bird: &str, key: &str) -> Result<Hdf5File, String> {
    let url = format!("{}/{key}", bucket(bird));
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
    /// They are the bird's, not the band's: every band of one scan has the same ellipsoid, height and longitude, so a bake works them out once a place and asks each band with them (`at_angles`).
    pub fn angles(&self, lat: f64, lon: f64) -> Option<(f64, f64)> {
        let (la, lo) = (lat.to_radians(), lon.to_radians() - self.lon0);
        let ratio = (self.b * self.b) / (self.a * self.a);
        let lc = (ratio * la.tan()).atan();
        let rc = self.b / (1. - (1. - ratio) * lc.cos() * lc.cos()).sqrt();
        let (sx, sy, sz) = (self.h - rc * lc.cos() * lo.cos(), -rc * lc.cos() * lo.sin(), rc * lc.sin());
        // Behind the limb: the PUG's own test.
        if self.h * (self.h - sx) < sy * sy + sz * sz / ratio {
            return None;
        }
        let s = (sx * sx + sy * sy + sz * sz).sqrt();
        Some(if self.cgms { ((-sy / sx).atan(), (sz / s).asin()) } else { ((-sy / s).asin(), (sz / sx).atan()) })
    }

    /// Whether `other` is seen from the same place over the same ellipsoid: its scan angles are then this band's.
    pub fn same_view(&self, other: &Band) -> bool {
        (self.a, self.b, self.h, self.lon0, self.cgms) == (other.a, other.b, other.h, other.lon0, other.cgms)
    }

    /// The reflectance factor of the sample nearest scan angles (x, y): None outside the window, or where the file holds no value.
    pub fn at_angles(&self, (ax, ay): (f64, f64)) -> Option<f32> {
        let (r, c) = ((ay - self.y.0) / self.y.1, (ax - self.x.0) / self.x.1);
        // The nearest sample's index: the floor of the place plus a half.
        let (r, c) = ((r + 0.5).floor() as i64 - self.r0, (c + 0.5).floor() as i64 - self.c0);
        // WHY the bounds: a place the bird sees can lie outside the window read (the window is the asked cells' reach, cut to the file's shape), and the index comes from geometry, not from a loop over the window.
        if r < 0 || c < 0 || r >= self.rows || c >= self.cols {
            return None;
        }
        let v = self.refl[(r * self.cols + c) as usize];
        v.is_finite().then_some(v)
    }

    /// A thermal band (its samples brightness temperatures, K) with every sample the temperature of the mean radiance of the samples within `half` of it each way, at the band's own wavelength (Planck's law at one wavelength: a sample's radiance goes as 1 / (e^(x / T) - 1), x = 14387.77 um K over the wavelength).
    /// For a ratio of two bands, taken after the mean (owner, 2026-12-26: "divide after average"): two bands of one scan lie a few hundredths of a sample apart and are not equally sharp, and at a coast the ratio of single samples draws that as a dark line on one side and a bright one on the other.
    /// A sample with no value stays none; a neighbour with none is left out of its mean.
    pub fn widened(&self, half: i64) -> Band {
        let x = 14387.77 / self.um as f32;
        let mut refl = vec![f32::NAN; self.refl.len()];
        for r in 0..self.rows {
            for c in 0..self.cols {
                if !self.refl[(r * self.cols + c) as usize].is_finite() {
                    continue;
                }
                let (mut sum, mut held) = (0f64, 0u32);
                // WHY the two bounds a way: a sample at the window's edge has no neighbour past it, and the index would be before the slice or in another row.
                for rr in (r - half).max(0)..=(r + half).min(self.rows - 1) {
                    for cc in (c - half).max(0)..=(c + half).min(self.cols - 1) {
                        let t = self.refl[(rr * self.cols + cc) as usize];
                        if t.is_finite() {
                            sum += 1. / ((x / t).exp() as f64 - 1.);
                            held += 1;
                        }
                    }
                }
                // The sample itself holds a value, so the mean is of one at least.
                refl[(r * self.cols + c) as usize] = x / ((held as f64 / sum) as f32 + 1.).ln();
            }
        }
        Band { a: self.a, b: self.b, h: self.h, lon0: self.lon0, cgms: self.cgms, x: self.x, y: self.y, r0: self.r0, c0: self.c0, rows: self.rows, cols: self.cols, refl, um: self.um }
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
        // WHY the bounds: as `at_angles`, the place comes from geometry and may lie outside the window read.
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
