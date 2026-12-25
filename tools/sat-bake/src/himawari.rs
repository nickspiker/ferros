//! One Himawari AHI full-disk scan from NOAA's public bucket: Himawari Standard Data, a band cut into segments north to south, each a bzip2 file of header blocks and 16-bit counts (JMA, Himawari Standard Data User's Guide, version 1.3).
//! A header block says its own number and length, and is found by that number, never by where it sits.

use crate::goes::{Band, agent, keys};
use rayon::prelude::*;
use std::io::Read;

/// The dual-stack endpoint of the bird's bucket.
fn bucket(bird: &str) -> String {
    format!("https://noaa-himawari{bird}.s3.dualstack.us-east-1.amazonaws.com")
}

/// A scan: its start as the keys spell it (`20261224_0230`, the day and the time in UTC) and each asked band's segment keys, north to south.
pub struct Scan {
    pub start: String,
    pub bands: Vec<Vec<String>>,
}

/// A band's segment keys in a scan's folder, in the order the names sort, which is north to south: `..._B05_FLDK_R20_S0110.DAT.bz2`.
fn segments(all: &[String], band: u8) -> Vec<String> {
    let mark = format!("_B{band:02}_FLDK_");
    let mut k: Vec<String> = all.iter().filter(|k| k.contains(&mark) && k.ends_with(".DAT.bz2")).cloned().collect();
    k.sort();
    k
}

/// The scan that starts at `start`, or the latest whose folder holds segments of every band asked: the ten-minute folders from now back thru 32.
/// The clock is read only to name NOAA's folders, which are spelled in UTC.
/// A folder still filling can pass here with a band's last segments missing; `read` checks the count against the header's own and refuses.
pub fn find_scan(bird: &str, start: Option<&str>, bands: &[u8]) -> Result<Scan, String> {
    let folder = |day: &str, time: &str| -> Result<Vec<Vec<String>>, String> {
        let all = keys(&bucket(bird), &format!("AHI-L1b-FLDK/{}/{}/{}/{time}/", &day[..4], &day[4..6], &day[6..8]))?;
        Ok(bands.iter().map(|&b| segments(&all, b)).collect())
    };
    if let Some(s) = start {
        // WHY the shape test: the start is typed by a person and is sliced by position below.
        let (day, time) = s.split_once('_').filter(|(d, t)| d.len() == 8 && t.len() == 4 && s.is_ascii()).ok_or("a Himawari scan's start is spelled YYYYMMDD_HHMM")?;
        let found = folder(day, time)?;
        if found.iter().any(Vec::is_empty) {
            return Err(format!("scan {s} of Himawari-{bird} does not hold every band asked (02:40 and 14:40 are never scanned)"));
        }
        return Ok(Scan { start: s.to_string(), bands: found });
    }
    let now = chrono::Utc::now();
    for back in 0..1i64 << 5 {
        let t = now - chrono::Duration::minutes(10 * back);
        let (day, time) = (t.format("%Y%m%d").to_string(), t.format("%H%M").to_string());
        // The folder's name is the scan's start, on the ten minutes.
        let time = format!("{}0", &time[..3]);
        let found = folder(&day, &time)?;
        if found.iter().all(|k| !k.is_empty()) {
            return Ok(Scan { start: format!("{day}_{time}"), bands: found });
        }
    }
    Err(format!("no scan of Himawari-{bird} in the last 32 folders"))
}

/// Little-endian values out of a header block.
/// WHY `get`: the bytes are a file from the network, and a block shorter than the guide says must be a refusal, not a panic.
fn bytes<const N: usize>(b: &[u8], at: usize) -> Result<[u8; N], String> {
    b.get(at..at + N).and_then(|s| s.try_into().ok()).ok_or_else(|| format!("a header block of {} bytes has no value at {at}", b.len()))
}
fn u16_at(b: &[u8], at: usize) -> Result<u16, String> {
    bytes(b, at).map(u16::from_le_bytes)
}
fn u32_at(b: &[u8], at: usize) -> Result<u32, String> {
    bytes(b, at).map(u32::from_le_bytes)
}
fn f32_at(b: &[u8], at: usize) -> Result<f32, String> {
    bytes(b, at).map(f32::from_le_bytes)
}
fn f64_at(b: &[u8], at: usize) -> Result<f64, String> {
    bytes(b, at).map(f64::from_le_bytes)
}

/// One segment: what its header says and its counts.
struct Segment {
    cols: usize,
    lines: usize,
    /// The longitude below the bird (degrees), the column and line scaling factors, the column and line offsets, the bird's distance from the Earth's centre and the ellipsoid's axes (km).
    lon0: f64,
    fac: (u32, u32),
    off: (f32, f32),
    rs: f64,
    a: f64,
    b: f64,
    band: u16,
    /// The counts that mean an error and a sample outside the scan.
    error: u16,
    outside: u16,
    /// Count to radiance (slope, intercept; W / (m^2 sr um)) and, for a reflective band, radiance to reflectance factor.
    slope: f64,
    intercept: f64,
    albedo: f64,
    /// A thermal band's own numbers: its central wavelength (um), the correction from the Planck temperature at that wavelength to brightness temperature (c0 + c1 T + c2 T^2), and the file's own c, h and k.
    wave: f64,
    fix: [f64; 3],
    chk: [f64; 3],
    /// How many segments the band has, and the first line of this one, counted from 1.
    total: u8,
    first: usize,
    counts: Vec<u8>,
}

fn segment(bird: &str, key: &str) -> Result<Segment, String> {
    // The bucket drops a connection now and then among the hundred a scan's bands open at once (seen 2026-12-24: "Connection reset by peer"): a file is asked for up to four times before the scan is given up.
    let fetch = || -> Result<Vec<u8>, String> { agent().get(&format!("{}/{key}", bucket(bird))).call().map_err(|e| e.to_string())?.body_mut().with_config().limit(u64::MAX).read_to_vec().map_err(|e| e.to_string()) };
    let mut packed = fetch();
    for _ in 1..1 << 2 {
        if packed.is_ok() {
            break;
        }
        packed = fetch();
    }
    let packed = packed?;
    let mut d = Vec::new();
    // The files are packed as many bzip2 streams end to end, 900 kB each.
    bzip2::read::MultiBzDecoder::new(&packed[..]).read_to_end(&mut d).map_err(|e| format!("bzip2: {e}"))?;
    // Block 1 holds the whole header's length and the data's.
    let (header, data) = (u32_at(&d, 70)? as usize, u32_at(&d, 74)? as usize);
    if d.len() != header + data {
        return Err(format!("{} bytes, where the header says {header} and {data}", d.len()));
    }
    let mut s = Segment { cols: 0, lines: 0, lon0: 0., fac: (0, 0), off: (0., 0.), rs: 0., a: 0., b: 0., band: 0, error: 0, outside: 0, slope: 0., intercept: 0., albedo: 0., wave: 0., fix: [0.; 3], chk: [0.; 3], total: 0, first: 0, counts: Vec::new() };
    let (mut at, mut seen) = (0usize, 0u32);
    while at < header {
        let len = u16_at(&d, at + 1)? as usize;
        // WHY: a length of nothing would walk forever, and one past the header would read the counts as a block.
        if len < 3 || at + len > header {
            return Err(format!("a header block of {len} bytes at {at}"));
        }
        let b = &d[at..at + len];
        match b[0] {
            2 => (s.cols, s.lines) = (u16_at(b, 5)? as usize, u16_at(b, 7)? as usize),
            3 => {
                (s.lon0, s.fac, s.off) = (f64_at(b, 3)?, (u32_at(b, 11)?, u32_at(b, 15)?), (f32_at(b, 19)?, f32_at(b, 23)?));
                (s.rs, s.a, s.b) = (f64_at(b, 27)?, f64_at(b, 35)?, f64_at(b, 43)?);
            }
            5 => {
                (s.band, s.error, s.outside) = (u16_at(b, 3)?, u16_at(b, 15)?, u16_at(b, 17)?);
                (s.slope, s.intercept, s.albedo) = (f64_at(b, 19)?, f64_at(b, 27)?, f64_at(b, 35)?);
                // The block's tail is the band kind's own: a reflective band's ends with the albedo coefficient just read, a thermal band's (7 and up) holds these in the same place and after.
                if s.band >= THERMAL {
                    s.wave = f64_at(b, 5)?;
                    s.fix = [f64_at(b, 35)?, f64_at(b, 43)?, f64_at(b, 51)?];
                    s.chk = [f64_at(b, 83)?, f64_at(b, 91)?, f64_at(b, 99)?];
                }
            }
            7 => (s.total, s.first) = (bytes::<1>(b, 3)?[0], u16_at(b, 5)? as usize),
            _ => {}
        }
        // Blocks 2, 3, 5 and 7 are the ones read; every one of them must have been there.
        seen |= 1 << (b[0] & 31);
        at += len;
    }
    if seen & G_NEEDED != G_NEEDED {
        return Err("a header without its data, projection, calibration or segment block".into());
    }
    if data != s.cols * s.lines * 2 {
        return Err(format!("{data} bytes of counts for {} lines of {}", s.lines, s.cols));
    }
    s.counts = d.split_off(header);
    Ok(s)
}

/// AHI's first thermal band: 1 to 6 are reflective, 7 (3.9 um) to 16 are read as temperature.
const THERMAL: u16 = 7;

/// The blocks a segment must hold: 2 (data), 3 (projection), 5 (calibration), 7 (segment).
const G_NEEDED: u32 = 1 << 2 | 1 << 3 | 1 << 5 | 1 << 7;

/// A band of a scan, whole: its segments fetched together, checked against one another and joined north to south, each count a reflectance factor (bands 1 to 6) or a brightness temperature in kelvin (7 to 16), and NaN where the file holds none.
/// Space inside the scan holds a count like anywhere else, so in a reflective band the air above the limb is in the picture; only the frame's corners, outside the scan, hold none.
/// A thermal band holds no value past the ellipsoid's limb: space's radiance is noise about nothing, and noise has no temperature.
pub fn read(bird: &str, band: u8, keys: &[String]) -> Result<Band, String> {
    let mut segs: Vec<Segment> = keys.par_iter().map(|k| segment(bird, k).map_err(|e| format!("{k}: {e}"))).collect::<Result<_, _>>()?;
    segs.sort_by_key(|s| s.first);
    let s0 = &segs[0];
    if s0.band != band as u16 {
        return Err(format!("band {} in a file named for band {band}", s0.band));
    }
    if segs.len() != s0.total as usize {
        return Err(format!("{} segments of {}: the scan is not all there yet", segs.len(), s0.total));
    }
    let (cols, mut rows) = (s0.cols, 0usize);
    for s in &segs {
        if (s.cols, s.lon0, s.fac, s.off, s.rs, s.a, s.b, s.band) != (cols, s0.lon0, s0.fac, s0.off, s0.rs, s0.a, s0.b, s0.band) || s.first != rows + 1 {
            return Err("the segments are not one band's, one after another".into());
        }
        rows += s.lines;
    }
    let thermal = s0.band >= THERMAL;
    let mut refl = Vec::with_capacity(rows * cols);
    for s in &segs {
        // Every count's value once, then each sample a lookup: a count is 16 bits.
        let table: Vec<f32> = (0..=u16::MAX)
            .map(|q| {
                let rad = q as f64 * s.slope + s.intercept;
                if q == s.error || q == s.outside {
                    f32::NAN
                } else if !thermal {
                    (rad * s.albedo) as f32
                } else if rad <= 0. {
                    // No radiance has no temperature (the logarithm below has no value there).
                    f32::NAN
                } else {
                    // Planck's law turned about at the band's central wavelength, then the file's correction for the band's width (User's Guide, block 5).
                    // The wavelength is in um and the radiance a um: metres and a metre for the constants, which are SI.
                    let ([c, h, k], l) = (s.chk, s.wave * 1e-6);
                    let te = h * c / (k * l) / (2. * h * c * c / (l.powi(5) * rad * 1e6) + 1.).ln();
                    (s.fix[0] + s.fix[1] * te + s.fix[2] * te * te) as f32
                }
            })
            .collect();
        refl.extend(s.counts.chunks_exact(2).map(|c| table[u16::from_le_bytes([c[0], c[1]]) as usize]));
    }
    // The CGMS scaling: column = COFF + x times CFAC / 2^16 with x in degrees and the columns counted from 1, lines the same and counted from the north.
    // So a column's step is 2^16 / CFAC degrees and index 0 sits at (1 - COFF) steps; the lines run south, a negative step from (LOFF - 1) steps.
    let step = |fac: u32| ((1u64 << 16) as f64 / fac as f64).to_radians();
    let (sx, sy) = (step(s0.fac.0), step(s0.fac.1));
    let (a, b, h) = (s0.a * 1000., s0.b * 1000., s0.rs * 1000.);
    let (x, y) = (((1. - s0.off.0 as f64) * sx, sx), ((s0.off.1 as f64 - 1.) * sy, -sy));
    if thermal {
        // A line of sight at scan angles (x, y) leaves the bird along (cos y cos x, cos y sin x, sin y), the first toward the Earth's centre.
        // It meets the ellipsoid where the quadratic in the distance along it has a root: the discriminant is not negative.
        refl.par_chunks_mut(cols).enumerate().for_each(|(r, row)| {
            let ay = y.0 + r as f64 * y.1;
            for (c, v) in row.iter_mut().enumerate() {
                let ax = x.0 + c as f64 * x.1;
                let (dx, dy, dz) = (ay.cos() * ax.cos(), ay.cos() * ax.sin(), ay.sin());
                let (qa, qb, qc) = ((dx * dx + dy * dy) / (a * a) + dz * dz / (b * b), -2. * h * dx / (a * a), h * h / (a * a) - 1.);
                if qb * qb - 4. * qa * qc < 0. {
                    *v = f32::NAN;
                }
            }
        });
    }
    Ok(Band::cgms(a, b, h, s0.lon0.to_radians(), x, y, rows as i64, cols as i64, refl))
}
