//! sat-bake: the satellite puck's daylight layer, baked on the host.
//!
//! Owner, 2026-12-20: "0.86 as green it is! That's our daylight." Red is ABI band 5 (1.6 um), green band 3 (0.86 um), blue band 1 (0.47 um), each a reflectance factor, stored in Mahere's imagery tone.
//! The same day: "the standard fix is for you to read Mahere." So the layer is Mahere imagery cells (mahere-tiles `ImgCell`, its tone and its pyramid), one set a bird a scan, and never a grid or a tile of this tool's own.
//!
//! `sat-bake bake` reads one full-disk scan from NOAA's public bucket and writes cells; `sat-bake view` draws baked cells top down around a point as a VSF visual, the puck's view, to look at before anything is served or signed.
//! `sat-bake blocks` turns bakes into what a device fetches (owner, 2026-12-20: the device asks for a bird and one of the icosahedron's twenty faces, gets what that face holds by hash, then fetches by hash): each cell's scans as AV1 blocks and each face's spans naming them. Until 2026-12-27 a `list` command also served each scan as lossless cells; it went with them (owner: "I'd say drop the lossless").
//! Nothing here signs or uploads: the lists are unsigned until the weather key exists, and they are read from a folder or a server on this machine.

mod goes;
mod himawari;

use mahere_tiles::{CellKey, ImgCell, TEX, TRI, cells_covering, img_pyramid, tone, tri_idx, tri_off};
use rayon::prelude::*;
use std::path::PathBuf;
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
        Some("day") => day(&args[1..]),
        Some("blocks") => blocks(&args[1..]),
        Some("disc") => disc(&args[1..]),
        Some("mix") => mix(&args[1..]),
        Some("range") => range(&args[1..]),
        Some("latest") => latest(&args[1..]),
        _ => die("usage:\n  sat-bake latest --bird 18|19\n  sat-bake bake --bird 18|19 --out DIR [--picture daylight|emitted|crossover] [--depth D] [--min-depth M] [--white R] (--box LAT0 LON0 LAT1 LON1 | --about LAT LON | --north | --all) [--scan START] [--keep DIR]\n  sat-bake blocks --bakes DIR --out DIR [--quantizer Q] [--scan-quantizer Q] [--speed S]\n  sat-bake day --served DIR --lat LAT --lon LON --picture 0|1|2 --px N --out DIR\n  sat-bake view (--cells DIR --depth D | --served DIR | --served http://HOST[:PORT]) --lat LAT --lon LON [--km SPAN] [--picture 0|1|2] --px N --out FILE.vsf\n  sat-bake disc --bird 18|19|h9 (--px N | --icon [--over F]) --out FILE.vsf [--white R] [--scan START] [--half-turn]\n  sat-bake range --bird 18|19|h9 --bands N,N,... --scans START,START,... [--radiance]\n  sat-bake mix --bird 18|19|h9 --px N --out DIR [--scan START] [--lat LAT --lon LON --km SPAN] [--radiance] [--code] NAME=CHANNEL,CHANNEL,CHANNEL ...   (a channel: VALUE:DARK:BRIGHT, the value a band, A-B, A/B, ~A/B, or weighted parts W*PART+W*PART)"),
    }
}

/// The bands of the daylight view in the cell's order: red, green, blue.
const BANDS: [u8; 3] = [5, 3, 1];
/// The same three wavelengths on Himawari's imager: its bands 5, 4 and 1.
const AHI_BANDS: [u8; 3] = [5, 4, 1];

/// The two pictures of the ground's and the air's own glow, each three channels (red, green, blue) as `channel` reads them: `VALUE:DARK:BRIGHT:GAIN:POWER` (owner, 2026-12-26, from the trial mixer: "Red=-1 * vap-high + 2 * vap-mid, Green=temp, Blue=phase" with the temperature turned over, and "red=split inverted, green=phase, blue=sun").
/// The ends are where all but a ten-thousandth of a year's samples of GOES-18 lie (`range`, 48 scans of 2026): 10.3 um's temperature 317.0 to 193.2 K, the 6.2 um ratio 0.08 to 1.38, the 7.3 um ratio 0.23 to 1.17, the 8.4 um ratio 0.82 to 1.26, the 12.3 um ratio 0.70 to 1.03, the 3.9 um ratio turned over 0 to 1.30.
/// Emitted's red is the two water vapour ratios, each as its share of its range, the 7.3 um one twice less the 6.2 um one, written out as one sum of the ratios and its two ends.
/// The gains bring a year's mean colour to grey at the mean's own lightness (owner, 2026-12-26: "scale them all so the whitepoint is white"), the mean of the three birds' (GOES-18, GOES-19, Himawari-9: within 4 percent of each other but the 12.3 um channel, where Himawari's band is 12.4 um).
/// Each share is squared before its gain (owner, 2026-12-29, of the two pictures shown both ways: "square the two!"; daylight stays as it is), and the gains are of the squared shares, over the same 48 scans a bird (`range` with each channel typed).
/// Above paper white the tone rolls off and nothing is cut: with these gains a thousandth of GOES-18's samples pass 1.5 in the crossover's red and 1.1 in emitted's green, and the brightest ten-thousandth begin at 2.7 in the crossover's red, where the top byte is from 2.8, and under 1.9 in every other channel.
/// How far each way a ratio's bands are averaged before it is taken, in the bird's samples: one, so the mean of nine (6 km at the point below the bird).
/// Measured over Baja by day (GOES-18, 2026-12-26 19:30 UTC, the 8.4 um ratio): the ratio's fine detail along strong edges fell by a third with one and by more than half with two; one is under two pixels of the puck's widest view.
const WIDE: i64 = 1;
const EMITTED: [&str; 3] = ["-0.76923*8/13+2.12766*10/13:0.459029:1.459029:0.6206:2", "13:317.0:193.2:1.2387:2", "11/13:0.82:1.26:1.7234:2"];
const CROSSOVER: [&str; 3] = ["15/13:1.03:0.70:2.6973:2", "11/13:0.82:1.26:1.8373:2", "~7/13:0:1.30:0.4819:2"];

/// The start of the bird's latest scan that holds every band the three pictures read, as NOAA's keys spell it and as `bake --scan` takes it: one line, for the job that bakes each scan as it lands (tools/sat-job.sh).
/// One scan for all three pictures: asked a picture at a time, a scan still arriving could be the latest for one and not for the next.
fn latest(args: &[String]) {
    let bird = arg(args, "--bird").unwrap_or_else(|| die("--bird 18 or 19"));
    let mut numbers: Vec<u8> = EMITTED.iter().chain(&CROSSOVER).flat_map(|c| channel(c).terms.iter().flat_map(Term::bands).collect::<Vec<u8>>()).chain(BANDS).collect();
    numbers.sort();
    numbers.dedup();
    println!("{}", goes::find_scan(&bird, None, &numbers).unwrap_or_else(|e| die(e)).start);
}

fn bake(args: &[String]) {
    let bird = arg(args, "--bird").unwrap_or_else(|| die("--bird 18 or 19"));
    let out = PathBuf::from(arg(args, "--out").unwrap_or_else(|| die("--out DIR")));
    // Depth 4: texels of about 1.7 km, under the 2 km every picture is held to (owner, 2026-12-27: "2km ceiling, I don't see any reason to increase it."), so nothing a 2 km sample holds is thrown away at the point below the bird.
    let depth = num(args, "--depth").map_or(4, |d| d as u8);
    let min_depth = num(args, "--min-depth").map_or(0, |d| d as u8);
    // The reflectance factor stored as paper white (the tone's byte 223): 1, a flat white diffuser under an overhead sun.
    // Mahere's ground imagery puts white at 0.3; cloud tops reach 1 and would all share the top byte there.
    let white = num(args, "--white").unwrap_or(1.) as f32;
    // The whole disc reads every block of every band's file, and a kept file is a whole one: either way a file comes in one request.
    let keep = arg(args, "--keep").map(PathBuf::from);
    if keep.is_some() || args.iter().any(|a| a == "--all") {
        goes::whole(keep);
    }
    // `--north`: the cells with a corner on or north of the equator, and none of the rest (owner, 2026-12-28, of the half no view from the west coast of the United States reaches: "Hawaii does not matter. Equator first, yes.").
    // A cell is under two degrees across at depth 4, so its corners say which side it is on; one the equator crosses is kept whole.
    // Without `--keep` the bands are then read by ranges, the rows these cells reach and no others.
    let north = args.iter().any(|a| a == "--north");
    let keys: Vec<CellKey> = if north || args.iter().any(|a| a == "--all") {
        (0..10u8).flat_map(|d| (0..1u64 << depth).flat_map(move |cu| (0..1u64 << depth).map(move |cv| CellKey::from_grid(d, depth, cu, cv)))).filter(|k| !north || k.corners().iter().any(|c| c.0 >= 0.)).collect()
    } else if let Some(i) = args.iter().position(|a| a == "--about") {
        // The cells of the puck's widest view about a place, and no others: what a device there asks for.
        let v: Vec<f64> = (1..=2).map(|k| args.get(i + k).and_then(|s| s.parse().ok()).unwrap_or_else(|| die("--about takes two numbers"))).collect();
        ferros_sat::widest(v[0], v[1]).unwrap_or_else(|| die("no bird sees the place well")).map(depth).keys
    } else {
        let i = args.iter().position(|a| a == "--box").unwrap_or_else(|| die("--box LAT0 LON0 LAT1 LON1, --about LAT LON, --north or --all"));
        let v: Vec<f64> = (1..=4).map(|k| args.get(i + k).and_then(|s| s.parse().ok()).unwrap_or_else(|| die("--box takes four numbers"))).collect();
        cells_covering(v[0], v[1], v[2], v[3], depth)
    };
    // Which picture: the daylight one, or one of the two of the glow (ferros_sat `Picture`).
    let picture = match arg(args, "--picture").as_deref() {
        None | Some("daylight") => ferros_sat::Picture::Daylight,
        Some("emitted") => ferros_sat::Picture::Emitted,
        Some("crossover") => ferros_sat::Picture::Crossover,
        Some(p) => die(format!("--picture {p}: daylight, emitted or crossover")),
    };
    let channels: Vec<Channel> = match picture {
        ferros_sat::Picture::Daylight => Vec::new(),
        ferros_sat::Picture::Emitted => EMITTED.iter().map(|c| channel(c)).collect(),
        ferros_sat::Picture::Crossover => CROSSOVER.iter().map(|c| channel(c)).collect(),
    };
    // A trial's channels in place of the picture's own, three with commas between: for a look before the picture's constants change.
    let channels: Vec<Channel> = match arg(args, "--channels") {
        Some(typed) if !channels.is_empty() => typed.split(',').map(channel).collect(),
        _ => channels,
    };
    if !channels.is_empty() && channels.len() != 3 {
        die("--channels: three channels, red, green and blue, with commas between");
    }
    // The bands read: daylight's three, or every band the picture's channels name.
    let mut numbers: Vec<u8> = channels.iter().flat_map(|c| c.terms.iter().flat_map(Term::bands)).collect();
    numbers.sort();
    numbers.dedup();
    if channels.is_empty() {
        numbers = BANDS.to_vec();
    }
    let scan = goes::find_scan(&bird, arg(args, "--scan").as_deref(), &numbers).unwrap_or_else(|e| die(e));
    println!("scan {} of GOES-{bird}, the {picture:?} picture, {} cells asked at depth {depth}", scan.start, keys.len());
    let t0 = std::time::Instant::now();
    let bands: Vec<goes::Band> = scan.keys.par_iter().map(|k| goes::Band::read(&bird, k, Some(&keys), false).unwrap_or_else(|e| die(format!("{k}: {e}")))).collect();
    println!("{} bands read in {} ms", bands.len(), t0.elapsed().as_millis());
    if !bands.iter().all(|b| b.same_view(&bands[0])) {
        die("the scan's bands are not of one view: their files disagree on the ellipsoid, the height or the longitude");
    }
    // Each band a ratio names, as the mean of the samples about each of its own (`Band::widened`): a ratio is taken of these, a band alone of the samples as they are (owner, 2026-12-26: "divide after average").
    let ratio = |c: &Channel| c.terms.iter().any(|t| t.over.is_some());
    let wide: Vec<Option<goes::Band>> = numbers.par_iter().zip(&bands).map(|(&n, band)| channels.iter().any(|c| ratio(c) && c.terms.iter().flat_map(Term::bands).any(|b| b == n)).then(|| band.widened(WIDE))).collect();
    let t1 = std::time::Instant::now();
    // The picture's three lights worked out once a sample of the scan, on the 2 km grid, each no value where its bands hold none; a cell's texel then reads them at one place (`bake_cell`).
    // Before this a texel took sixteen places, and at each the bird's angles and every channel's sums and exponentials: 712 to 738 s a picture of the whole disc at depth 5 on ten threads (2026-12-27).
    let lights: [goes::Band; 3] = if channels.is_empty() {
        // Daylight's bands are 1 km: each brought to the 2 km grid first.
        let half: Vec<goes::Band> = bands.par_iter().map(goes::Band::halved).collect();
        [0, 1, 2].map(|b| half[b].with(half[b].values().par_iter().map(|r| r / white).collect()))
    } else {
        if !bands.iter().all(|b| b.shape() == bands[0].shape() && b.steps() == bands[0].steps()) {
            die("the picture's bands are not on one grid");
        }
        let at = |b: u8| numbers.iter().position(|&n| n == b).unwrap();
        [0, 1, 2].map(|c| {
            let ch = &channels[c];
            let ratio = ratio(ch);
            let light: Vec<f32> = (0..bands[0].values().len())
                .into_par_iter()
                .map(|i| {
                    // A band's value at the sample, no value where it holds none: the sum of the parts is then no value either, and the channel has none.
                    // A ratio reads the widened bands: every band a ratio names has one (`wide`).
                    let of = |b: u8| if ratio { wide[at(b)].as_ref().unwrap().values()[i] } else { bands[at(b)].values()[i] };
                    ch.light(value(&ch.terms, of, |b| bands[at(b)].um as f32))
                })
                .collect();
            bands[0].with(light)
        })
    };
    println!("the lights of {} samples in {} ms", lights[0].values().len(), t1.elapsed().as_millis());
    // Each light's mean over the samples that hold a value: what a gain is worked out from.
    let mean = |l: &goes::Band| {
        let (sum, n) = l.values().iter().filter(|v| v.is_finite()).fold((0f64, 0u64), |(s, n), &v| (s + v as f64, n + 1));
        sum / n as f64
    };
    println!("the lights' means: red {:.4}, green {:.4}, blue {:.4}", mean(&lights[0]), mean(&lights[1]), mean(&lights[2]));
    let t1 = std::time::Instant::now();
    let base: Vec<(CellKey, ImgCell)> = keys.par_iter().map(|&key| (key, bake_cell(key, &lights))).filter(|(_, c)| !c.is_empty()).collect();
    println!("{} cells hold the disc, baked in {} ms", base.len(), t1.elapsed().as_millis());
    let t15 = std::time::Instant::now();
    let above = img_pyramid(&base, min_depth);
    let t2 = std::time::Instant::now();
    // Each cell is a file of its own: written on every thread.
    base.par_iter().chain(above.par_iter()).for_each(|(key, img)| {
        write_plain(&out, *key, img);
    });
    println!("the levels above in {} ms, written in {} ms", t2.duration_since(t15).as_millis(), t2.elapsed().as_millis());
    // What was baked, beside the cells: the bird and the scan's start, for the lists.
    let mut s = vsf::VsfSection::new("sat_scan");
    s.add_field("bird", VsfType::u(bird.parse().unwrap_or_else(|_| die("--bird: a number")), false));
    s.add_field("start", VsfType::e(scan_time(&scan.start).unwrap_or_else(|| die("the scan's start is not a time")).et_type().clone()));
    s.add_field("picture", VsfType::u(picture as usize, false));
    let doc = VsfBuilder::new().add_section_direct(s).build().unwrap_or_else(|e| die(format!("scan: {e:?}")));
    std::fs::write(out.join(SCAN_FILE), doc).unwrap_or_else(|e| die(format!("{SCAN_FILE}: {e}")));
    println!("{} cells written under {} ({} above the base depth)", base.len() + above.len(), out.display(), above.len());
}

/// The Earth as a bird sees it, one scan, in the daylight view's light: the three bands read whole and each pixel the mean of its block of samples, a sample with no value no light, so space and the night side are dark and the limb is smooth.
/// Without `--icon`: the whole window, `--px` a side, written as `view` writes (one Display plane, VSF RGB, gamma2tanh at 16 bits), for a look at a scan.
/// With `--icon`: the source of the puck's icon for tools/app-icons, 256 a side as 8-bit codes (section `image`, a tensor [256, 256, 3]: what that tool takes in place of Photon's resize, its codes read as gamma2tanh by its default). The icon is cut to its circle, and the Earth's lesser radius, the pole's, is that circle's (owner, 2026-12-24: "cut right to the edge"): the circle's edge is the limb, the equator's 0.3 percent more reaching 0.4 of a pixel past it. `--over F` draws the Earth that share larger, for a circle that must cut inside the limb.
fn disc(args: &[String]) {
    let bird = arg(args, "--bird").unwrap_or_else(|| die("--bird 18, 19 or h9"));
    let out = arg(args, "--out").unwrap_or_else(|| die("--out FILE.vsf"));
    let icon = args.iter().any(|a| a == "--icon");
    let px = if icon { ICON } else { num(args, "--px").unwrap_or_else(|| die("--px N, or --icon")) as usize };
    let white = num(args, "--white").unwrap_or(1.) as f32;
    // How much larger than the icon's circle the Earth's lesser radius is drawn, as a share of that radius: nothing unless asked.
    let over = num(args, "--over").unwrap_or(0.);
    // South at the top: the picture turned half a turn, never mirrored (owner, 2026-12-24, of the Australia icon: "180").
    let half_turn = args.iter().any(|a| a == "--half-turn");
    // A bird named `h9` is Himawari-9, whose imager's 1.6, 0.86 and 0.47 um bands are its 5, 4 and 1; a bare number is a GOES.
    let (name, start, numbers, bands): (String, String, [u8; 3], Vec<goes::Band>) = match bird.strip_prefix('h') {
        Some(h) => {
            let scan = himawari::find_scan(h, arg(args, "--scan").as_deref(), &AHI_BANDS).unwrap_or_else(|e| die(e));
            println!("scan {} of Himawari-{h}", scan.start);
            let bands = AHI_BANDS.par_iter().zip(&scan.bands).map(|(&b, k)| himawari::read(h, b, k, false).unwrap_or_else(|e| die(format!("band {b}: {e}")))).collect();
            (format!("Himawari-{h}"), scan.start, AHI_BANDS, bands)
        }
        None => {
            let scan = goes::find_scan(&bird, arg(args, "--scan").as_deref(), &BANDS).unwrap_or_else(|e| die(e));
            println!("scan {} of GOES-{bird}", scan.start);
            let bands = scan.keys.par_iter().map(|k| goes::Band::read(&bird, k, None, false).unwrap_or_else(|e| die(format!("{k}: {e}")))).collect();
            (format!("GOES-{bird}"), scan.start, BANDS, bands)
        }
    };
    for (b, band) in numbers.iter().zip(&bands) {
        let (_, _, polar, equator) = band.disc();
        let (up, down, left, right) = band.reach();
        println!("  band {b}: values reach {up} up, {down} down, {left} left, {right} right of the point under the bird; the ellipsoid's limb is {polar:.1} toward a pole and {equator:.1} along the equator (samples)");
    }
    // Each band's light, `px` rows of `px`: its own grid's rectangle under each pixel (the three have one grid here, and need not).
    let lights: Vec<Vec<f32>> = bands
        .par_iter()
        .map(|band| {
            let (rows, cols) = band.shape();
            // The square of the window the picture shows, in samples: all of it, or for the icon the square about the point under the bird whose half side is the disc's lesser radius less the overfill.
            let (r_mid, c_mid, r_half, c_half) = if icon {
                let (r, c, polar, equator) = band.disc();
                // The pole's radius is the lesser (the Earth is flattened), so it sets the square; the columns' half side is the same angle in the columns' own step.
                let _ = equator;
                let half = polar / (1. + over);
                let (y_step, x_step) = band.steps();
                (r, c, half, half * (y_step / x_step).abs())
            } else {
                (rows as f64 * 0.5, cols as f64 * 0.5, rows as f64 * 0.5, cols as f64 * 0.5)
            };
            let edge = |mid: f64, half: f64, k: usize| (mid - half + 2. * half * k as f64 / px as f64).floor() as i64;
            let mut light = vec![0f32; px * px];
            for j in 0..px {
                for i in 0..px {
                    light[j * px + i] = band.mean(edge(r_mid, r_half, j), edge(r_mid, r_half, j + 1), edge(c_mid, c_half, i), edge(c_mid, c_half, i + 1)) / white;
                }
            }
            // Half a turn is the same pixels read from the far end.
            if half_turn {
                light.reverse();
            }
            light
        })
        .collect();
    if icon {
        let mut codes = vec![0u8; px * px * 3];
        for (c, light) in lights.iter().enumerate() {
            for (i, &l) in light.iter().enumerate() {
                codes[i * 3 + c] = vsf::colour::convert::delinearize_gamma2tanh_u8_f32(l);
            }
        }
        let mut s = vsf::VsfSection::new("image");
        s.add_field("pixels", VsfType::t_u3(vsf::Tensor { shape: vec![px, px, 3], data: codes }));
        let doc = VsfBuilder::new().add_section_direct(s).build().unwrap_or_else(|e| die(format!("icon source: {e:?}")));
        std::fs::write(&out, doc).unwrap_or_else(|e| die(format!("{out}: {e}")));
        println!("{out}: the icon's source, {px} a side");
        return;
    }
    let mut samples = vec![0u16; 3 * px * px];
    for (c, light) in lights.iter().enumerate() {
        for (i, &l) in light.iter().enumerate() {
            samples[c * px * px + i] = vsf::colour::convert::delinearize_gamma2tanh_u16_f32(l);
        }
    }
    use vsf::types::BitPackedTensor;
    use vsf::visual::{Encoding, Plane, Primaries, Visual};
    let plane = Plane::encoded("display", "disc", px, px, Primaries::Vsf, Encoding::Gamma2Tanh, BitPackedTensor::pack(16, vec![3, px, px], &samples));
    let v = Visual { title: format!("{name} daylight, scan {start}"), text: format!("The Earth as the bird sees it: bands {}, {} and {} as red, green and blue.", numbers[0], numbers[1], numbers[2]), planes: vec![plane], ..Default::default() };
    std::fs::write(&out, v.write().unwrap_or_else(|e| die(format!("visual: {e:?}")))).unwrap_or_else(|e| die(format!("{out}: {e}")));
    println!("{out}: {px} px a side");
}

/// The bands asked of one scan, each whole and in the order asked: a bird named `h9` is Himawari-9, a bare number a GOES.
fn read_bands(bird: &str, start: Option<&str>, numbers: &[u8], radiance: bool) -> Vec<goes::Band> {
    match bird.strip_prefix('h') {
        Some(h) => {
            let scan = himawari::find_scan(h, start, numbers).unwrap_or_else(|e| die(e));
            println!("scan {} of Himawari-{h}, bands {numbers:?}", scan.start);
            numbers.par_iter().zip(&scan.bands).map(|(&b, k)| himawari::read(h, b, k, radiance).unwrap_or_else(|e| die(format!("band {b}: {e}")))).collect()
        }
        None => {
            let scan = goes::find_scan(bird, start, numbers).unwrap_or_else(|e| die(e));
            println!("scan {} of GOES-{bird}, bands {numbers:?}", scan.start);
            scan.keys.par_iter().map(|k| goes::Band::read(bird, k, None, radiance).unwrap_or_else(|e| die(format!("{k}: {e}")))).collect()
        }
    }
}

/// How each band's values lie over many scans: the least and the most, and the values a ten-thousandth, a thousandth and a hundredth of the samples lie below and above, to set a view's ends where nothing clips (owner, 2026-12-25: "sample thru a year or what so we have good saturation but no clipping").
/// `--bands` are band numbers with commas between, and `A-B` is band A less band B, sample by sample (two bands of one grid).
/// `--scans` are scan starts with commas between; a scan that is not there is said and passed over.
fn range(args: &[String]) {
    let bird = arg(args, "--bird").unwrap_or_else(|| die("--bird 18, 19 or h9"));
    let typed = arg(args, "--bands").unwrap_or_else(|| die("--bands N,N,..."));
    // Each as `mix` reads a channel's value (`channel`), with ends that are not used here; or a whole channel as typed (VALUE:DARK:BRIGHT and on), whose mean light over the scans is then said too, what a gain is worked out from.
    let wanted: Vec<(&str, Channel)> = typed.split(',').map(|b| (b, if b.contains(':') { channel(b) } else { channel(&format!("{b}:0:1")) })).collect();
    let mut numbers: Vec<u8> = wanted.iter().flat_map(|(_, c)| c.terms.iter().flat_map(Term::bands)).collect();
    numbers.sort();
    numbers.dedup();
    let scans = arg(args, "--scans").unwrap_or_else(|| die("--scans START,START,..."));
    let radiance = args.iter().any(|a| a == "--radiance");
    // A count for every hundredth of a unit from 100 below nothing to 400 above: kelvin for a thermal band, a difference of two either side of nothing, and a reflective band's factor well inside.
    const LOW: f32 = -100.;
    const STEPS: usize = 50_000;
    let mut counts = vec![vec![0u64; STEPS]; wanted.len()];
    let mut outside = vec![0u64; wanted.len()];
    // Every value added up, for the mean: a sum of a billion values of a few hundred at most, well inside what a double holds exactly enough.
    let mut sums = vec![0f64; wanted.len()];
    for start in scans.split(',') {
        let found = match bird.strip_prefix('h') {
            Some(h) => himawari::find_scan(h, Some(start), &numbers).map(|_| ()),
            None => goes::find_scan(&bird, Some(start), &numbers).map(|_| ()),
        };
        if let Err(e) = found {
            println!("scan {start}: {e}");
            continue;
        }
        let bands = read_bands(&bird, Some(start), &numbers, radiance);
        // A band's place among those read: every band wanted is in `numbers`, which was made from them.
        let of = |b: u8| bands[numbers.iter().position(|&n| n == b).unwrap()].values();
        let um = |b: u8| bands[numbers.iter().position(|&n| n == b).unwrap()].um as f32;
        for ((name, ch), ((count, out), sum)) in wanted.iter().zip(counts.iter_mut().zip(&mut outside).zip(&mut sums)) {
            let len = of(ch.terms[0].band).len();
            if ch.terms.iter().flat_map(Term::bands).any(|b| of(b).len() != len) {
                die(format!("{name}: its bands are not on one grid"));
            }
            for i in 0..len {
                let v = value(&ch.terms, |b| of(b)[i], um);
                let at = (v - LOW) * 100.;
                // WHY the test: a value comes from a file, and one outside the table is counted apart, where an index made of it would be out of the table; no value at all is not a sample.
                if at >= 0. && at < STEPS as f32 {
                    count[at as usize] += 1;
                    *sum += v as f64;
                } else if v.is_finite() {
                    *out += 1;
                    *sum += v as f64;
                }
            }
        }
    }
    for ((name, _), ((count, out), sum)) in wanted.iter().zip(counts.iter().zip(&outside).zip(&sums)) {
        let total: u64 = count.iter().sum();
        // The value the share `q` of the samples lies below.
        let below = |q: f64| {
            let (mut sum, want) = (0u64, (total as f64 * q) as u64);
            count.iter().position(|&c| { sum += c; sum > want }).map_or(f64::NAN, |i| i as f64 / 100. + LOW as f64)
        };
        // The mean of the samples between the two ten-thousandth tails, from the table: a ratio's few wild samples (a radiance near nothing under it) would carry the plain mean off.
        let (lo, hi) = (below(1e-4), below(1. - 1e-4));
        let (mut n, mut s) = (0u64, 0f64);
        for (i, &c) in count.iter().enumerate() {
            let v = i as f64 / 100. + LOW as f64;
            if v >= lo && v <= hi {
                n += c;
                s += c as f64 * (v + 0.005);
            }
        }
        println!("{name}: {total} samples, {out} outside the table; least {:.2}, most {:.2}; a ten-thousandth below {:.2} and above {:.2}; a thousandth below {:.2} and above {:.2}; a hundredth below {:.2} and above {:.2}; middle {:.2}; mean {:.4}, between the ten-thousandths {:.4}", below(0.), below(1. - 0.5 / total as f64), below(1e-4), below(1. - 1e-4), below(1e-3), below(1. - 1e-3), below(1e-2), below(1. - 1e-2), below(0.5), sum / (total + out) as f64, s / n as f64);
        // A typed channel's mean light, from the same table between the same tails: each step's light at its middle.
        if name.contains(':') {
            let ch = &wanted.iter().find(|(n, _)| n == name).unwrap().1;
            let light: f64 = count.iter().enumerate().map(|(i, &c)| (i as f64 / 100. + LOW as f64, c)).filter(|(v, _)| *v >= lo && *v <= hi).map(|(v, c)| c as f64 * ch.light((v + 0.005) as f32) as f64).sum();
            // The light at a value's share from each end, the brighter of the two: a channel may run either way, and the light follows the value one way all along.
            let top = |q: f64| ch.light(below(q) as f32).max(ch.light(below(1. - q) as f32));
            println!("{name}: mean light {:.5}; its brightest hundredth from {:.4}, thousandth from {:.4}, ten-thousandth from {:.4} (paper white 1, the top byte from 2.8)", light / n as f64, top(1e-2), top(1e-3), top(1e-4));
        }
    }
}

/// One part of a channel's value and its weight: a band's own value (a reflectance factor, or kelvin for a thermal band), or with `over` a ratio of radiances.
/// The ratio is the band's radiance over a black body's at that band's wavelength and the other band's temperature, a pure number; turned (the flag), the black body's over the band's.
#[derive(Clone, Copy)]
struct Term {
    weight: f32,
    band: u8,
    over: Option<(u8, bool)>,
}

impl Term {
    /// The bands the term reads.
    fn bands(&self) -> impl Iterator<Item = u8> {
        std::iter::once(self.band).chain(self.over.map(|(b, _)| b))
    }
    fn said(&self) -> String {
        match self.over {
            None => format!("{} of band {}", self.weight, self.band),
            Some((b, false)) => format!("{} of band {}'s radiance over a black body's at band {b}'s temperature", self.weight, self.band),
            Some((b, true)) => format!("{} of a black body's radiance at band {b}'s temperature over band {}'s", self.weight, self.band),
        }
    }
}

/// A value as typed: `13` is band 13, `15-13` band 15 less band 13, `8/13` a ratio and `~8/13` that ratio turned over, and `-1*13+2*8/13` each part times its weight, added.
/// Channel mixing and nothing else.
fn terms(spec: &str) -> Option<Vec<Term>> {
    if !spec.contains(['*', '+', '/']) {
        if let Some((a, b)) = spec.split_once('-') {
            return Some(vec![Term { weight: 1., band: a.parse().ok()?, over: None }, Term { weight: -1., band: b.parse().ok()?, over: None }]);
        }
    }
    spec.split('+')
        .map(|t| {
            let (weight, part) = match t.split_once('*') {
                Some((w, p)) => (w.parse().ok()?, p),
                None => (1., t),
            };
            let (turned, part) = part.strip_prefix('~').map_or((false, part), |p| (true, p));
            Some(match part.split_once('/') {
                Some((a, b)) => Term { weight, band: a.parse().ok()?, over: Some((b.parse().ok()?, turned)) },
                None => Term { weight, band: part.parse().ok()?, over: None },
            })
        })
        .collect()
}

/// The value of weighted parts, from a band's value (`of`) and its central wavelength in um (`um`).
fn value(terms: &[Term], of: impl Fn(u8) -> f32, um: impl Fn(u8) -> f32) -> f32 {
    terms
        .iter()
        .map(|t| {
            t.weight
                * match t.over {
                    None => of(t.band),
                    Some((b, turned)) => {
                        // Planck's law at one wavelength for both temperatures: the radiances' ratio is (e^(x / Tb) - 1) / (e^(x / Ta) - 1) with x = h c / (k wavelength), 14387.77 um K over the wavelength.
                        // The band's width is left out (each bird's file corrects for it by its own numbers): a trial view.
                        let x = 14387.77 / um(t.band);
                        let v = ((x / of(b)).exp() - 1.) / ((x / of(t.band)).exp() - 1.);
                        if turned { 1. / v } else { v }
                    }
                }
        })
        .sum()
}

/// One channel of a trial mix: a value (`terms`) and the two values that are no light and full light.
/// The light is linear between the two: one subtraction and one division, the same for every pixel of every scan.
struct Channel {
    terms: Vec<Term>,
    dark: f32,
    bright: f32,
    /// What the light between the two ends is multiplied by: 1 unless typed.
    gain: f32,
    /// The power the share between the two ends is raised to before the gain: 1 unless typed (owner, 2026-12-29, of the crossover picture: "it's like the values need squared ... it's very pastel").
    /// At 2 the share is read as a gamma 2 code and its square is the light, so a value midway between the ends is a quarter of full light and not half.
    power: f32,
}

impl Channel {
    /// The channel's light for `value`: its share of the way from `dark` to `bright`, to `power`, times `gain`.
    /// A value on the dark side of `dark` is no light (WHY: a negative share has no real power but a whole one, and an even one would fold it back up as light; the test is false for no value, which stays no value).
    fn light(&self, value: f32) -> f32 {
        let share = (value - self.dark) / (self.bright - self.dark);
        if self.power == 1. { share * self.gain } else if share <= 0. { 0. } else { share.powf(self.power) * self.gain }
    }
}

/// A channel as typed: `13:320:180` is band 13 with 320 as no light and 180 as full light; `15-13:-4:2` is band 15 less band 13.
fn channel(spec: &str) -> Channel {
    let bad = || -> ! { die(format!("{spec}: a channel is VALUE:DARK:BRIGHT, VALUE:DARK:BRIGHT:GAIN or VALUE:DARK:BRIGHT:GAIN:POWER, the value a band, A-B, A/B, ~A/B, or weighted parts W*PART+W*PART")) };
    let parts: Vec<&str> = spec.split(':').collect();
    let number = |t: &str| t.parse().unwrap_or_else(|_| bad());
    match parts[..] {
        [value, dark, bright] => Channel { terms: terms(value).unwrap_or_else(|| bad()), dark: number(dark), bright: number(bright), gain: 1., power: 1. },
        [value, dark, bright, gain] => Channel { terms: terms(value).unwrap_or_else(|| bad()), dark: number(dark), bright: number(bright), gain: number(gain), power: 1. },
        [value, dark, bright, gain, power] => Channel { terms: terms(value).unwrap_or_else(|| bad()), dark: number(dark), bright: number(bright), gain: number(gain), power: number(power) },
        _ => bad(),
    }
}

/// Trial pictures of one scan, to choose a view from: each named mix is three channels, red, green and blue, written to DIR/NAME.vsf; the bird's whole frame as `disc` draws it, or with `--lat --lon --km` the ground about a place, north up, as the puck would show it.
/// Every band any mix names is read once. A pixel is each band's mean over its block of samples (`Band::mean_held`), the channel's light from that, weighed by the share of the block that holds a value: space and the frame's corners are no light.
fn mix(args: &[String]) {
    let bird = arg(args, "--bird").unwrap_or_else(|| die("--bird h9"));
    let out = PathBuf::from(arg(args, "--out").unwrap_or_else(|| die("--out DIR")));
    let px = num(args, "--px").unwrap_or_else(|| die("--px N")) as usize;
    let mixes: Vec<(&str, Vec<Channel>)> = args
        .iter()
        .filter_map(|a| a.split_once('='))
        .map(|(name, spec)| {
            let c: Vec<Channel> = spec.split(',').map(channel).collect();
            if c.len() != 3 {
                die(format!("{name}: a mix is three channels"));
            }
            (name, c)
        })
        .collect();
    let mut numbers: Vec<u8> = mixes.iter().flat_map(|(_, c)| c.iter().flat_map(|c| c.terms.iter().flat_map(Term::bands))).collect();
    numbers.sort();
    numbers.dedup();
    let bands = read_bands(&bird, arg(args, "--scan").as_deref(), &numbers, args.iter().any(|a| a == "--radiance"));
    // What a channel's share between its two ends is: light itself, or with `--code` the gamma 2 code, so the light is its square (owner, 2026-12-19, of a band picture: a recipe value is a gamma 2 code).
    let code = args.iter().any(|a| a == "--code");
    // Around a place, as the puck draws: north up, `--km` a side, the place in the middle; else the bird's whole frame.
    let about = num(args, "--lat").map(|lat| (lat, num(args, "--lon").unwrap_or_else(|| die("--lon with --lat")), num(args, "--km").unwrap_or_else(|| die("--km with --lat"))));
    // Each band's value and the share of the pixel that holds one, `px` rows of `px`.
    let means: Vec<Vec<(f32, f32)>> = bands
        .par_iter()
        .map(|band| {
            let mut m = Vec::with_capacity(px * px);
            match about {
                Some((lat, lon, km)) => {
                    // A pixel's place: so far east and north of the middle along the ground, by the sphere's great circles (a trial view; the puck's own is Mahere's cells).
                    const EARTH_KM: f64 = 6371.;
                    let (la, lo) = (lat.to_radians(), lon.to_radians());
                    for j in 0..px {
                        for i in 0..px {
                            let (e, n) = (((i as f64 + 0.5) / px as f64 - 0.5) * km, (0.5 - (j as f64 + 0.5) / px as f64) * km);
                            let (d, bearing) = (e.hypot(n) / EARTH_KM, e.atan2(n));
                            let la2 = (la.sin() * d.cos() + la.cos() * d.sin() * bearing.cos()).asin();
                            let lo2 = lo + (bearing.sin() * d.sin() * la.cos()).atan2(d.cos() - la.sin() * la2.sin());
                            m.push(band.angles(la2.to_degrees(), lo2.to_degrees()).and_then(|a| band.between(a)).map_or((f32::NAN, 0.), |v| (v, 1.)));
                        }
                    }
                }
                None => {
                    let (rows, cols) = band.shape();
                    let edge = |n: i64, k: usize| (n as f64 * k as f64 / px as f64).floor() as i64;
                    for j in 0..px {
                        for i in 0..px {
                            m.push(band.mean_held(edge(rows, j), edge(rows, j + 1), edge(cols, i), edge(cols, i + 1)));
                        }
                    }
                }
            }
            m
        })
        .collect();
    // A band's place among those read: every band a mix names is in `numbers`, which was made from the mixes.
    let of = |b: u8| &means[numbers.iter().position(|&n| n == b).unwrap()];
    let um = |b: u8| bands[numbers.iter().position(|&n| n == b).unwrap()].um as f32;
    std::fs::create_dir_all(&out).unwrap_or_else(|e| die(format!("{}: {e}", out.display())));
    use vsf::types::BitPackedTensor;
    use vsf::visual::{Encoding, Plane, Primaries, Visual};
    for (name, channels) in &mixes {
        let mut samples = vec![0u16; 3 * px * px];
        for (c, ch) in channels.iter().enumerate() {
            let read: Vec<u8> = ch.terms.iter().flat_map(Term::bands).collect();
            for i in 0..px * px {
                // The channel's value, and the share of the pixel every band it reads holds a value in.
                let v = value(&ch.terms, |b| of(b)[i].0, um);
                let share: f32 = read.iter().map(|&b| of(b)[i].1).product();
                // Where nothing is held the mean has no value and the share is nothing: no light, said outright, since nothing times no value is no value.
                let part = ch.light(v);
                // A code's light is its square; a share below nothing stays below nothing (its square would not).
                let light = if share > 0. { if code { part * part.abs() * share } else { part * share } } else { 0. };
                samples[c * px * px + i] = vsf::colour::convert::delinearize_gamma2tanh_u16_f32(light);
            }
        }
        let plane = Plane::encoded("display", "disc", px, px, Primaries::Vsf, Encoding::Gamma2Tanh, BitPackedTensor::pack(16, vec![3, px, px], &samples));
        let text = channels.iter().map(|c| format!("{} from {} to {}", c.terms.iter().map(Term::said).collect::<Vec<_>>().join(" and "), c.dark, c.bright)).collect::<Vec<_>>().join("; ");
        let v = Visual { title: format!("bird {bird} trial mix {name}"), text: format!("Red, green and blue: {text}."), planes: vec![plane], ..Default::default() };
        let file = out.join(format!("{name}.vsf"));
        std::fs::write(&file, v.write().unwrap_or_else(|e| die(format!("visual: {e:?}")))).unwrap_or_else(|e| die(format!("{}: {e}", file.display())));
        println!("{}: {text}", file.display());
    }
}

/// An icon's side (the one icon format: 256).
const ICON: usize = 1 << 8;
/// The bake's own record in its folder.
const SCAN_FILE: &str = "scan.vsf";
/// A day, and a span of it (owner, 2026-12-26: "a two hour keyframe"), seconds.
const DAY_S: f64 = 86400.;
const SPAN_S: f64 = 7200.;
/// rav1e's quantizer for a block unless `--quantizer` names one (0 the finest, 255 the coarsest): the middle of the three tried on 2026-12-26, where a crop of the crossover picture was hard to tell from the cells.
const QUANTIZER: usize = 80;
/// rav1e's quantizer for a filling span's scan, a picture on its own: the newest of them is the still picture a person looks at, so it is coded finer than a day's loop that passes at 60 scans a second.
/// Measured on one scan of a view against its plain cells, mean error in 8-bit display steps for daylight, emitted and crossover (2026-12-27): 80 gave 1.34, 0.83 and 0.96 and showed as bands in smooth sky; 32 gave 0.76, 0.53 and 0.59 for four fifths more bytes; 24 gave 0.63, 0.45 and 0.51 for eleven tenths more.
const SCAN_QUANTIZER: usize = 1 << 5;

/// A scan's start as NOAA's keys spell it (the year, the day of the year, the hour, minute and second, and tenths; UTC) as Eagle time.
fn scan_time(start: &str) -> Option<vsf::EagleTime> {
    let n = |a: usize, b: usize| start.get(a..b)?.parse::<u32>().ok();
    let at = chrono::NaiveDate::from_yo_opt(n(0, 4)? as i32, n(4, 7)?)?.and_hms_milli_opt(n(7, 9)?, n(9, 11)?, n(11, 13)?, n(13, 14)? * 100)?;
    Some(vsf::datetime_to_eagle_time(at.and_utc()))
}

/// Bakes as what a device plays (ferros_sat `block`, `Spans`): `--bakes` holds one folder a scan and picture, each as `bake` wrote it; under `out`, `blocks/` holds the blocks, each named by the BLAKE3 of its document, and `spans/` one document a face and picture naming every entry's blocks, oldest first.
/// A span is two hours of Eagle time counted from its epoch, so every bake of the same scans cuts them alike. A span that is over is one entry: each cell's scans as one block (an AV1 stream, the scans coded against each other). The span still filling is one entry a scan, each cell's block that scan alone, so a device plays it scan by scan with the reader it has.
/// Run again after every scan, it makes only what is new: the newest scan's blocks, and once a span is over its one block a cell in place of its scans'. What an earlier run made is read back from `out` and kept, so only the bakes of the filling span and the one just over need be at hand.
/// Blocks no entry names any more (a span's scans once it is over, a span past the day) are left where they are: nothing here deletes.
fn blocks(args: &[String]) {
    let dir = PathBuf::from(arg(args, "--bakes").unwrap_or_else(|| die("--bakes DIR")));
    let out = PathBuf::from(arg(args, "--out").unwrap_or_else(|| die("--out DIR")));
    let quantizer = num(args, "--quantizer").map_or(QUANTIZER, |q| q as usize);
    let speed = num(args, "--speed").map_or(ferros_sat::block::SPEED, |s| s as u8);
    let scan_quantizer = num(args, "--scan-quantizer").map_or(SCAN_QUANTIZER, |q| q as usize);
    // The workers' stacks: rav1e's encode is deep, and a worker that takes another cell's work while it waits stands one encode on another.
    // With the default 2 MiB a whole disc's blocks overflowed the stack (2026-12-27), where a view's 68 cells had not; with 64 MiB the same 23,936 blocks were made.
    rayon::ThreadPoolBuilder::new().stack_size(1 << 26).build_global().unwrap_or_else(|e| die(format!("the workers: {e}")));
    for d in ["blocks", "spans"] {
        std::fs::create_dir_all(out.join(d)).unwrap_or_else(|e| die(format!("{d}: {e}")));
    }
    let number = |v: &VsfType| match v {
        VsfType::u(n, _) => *n,
        VsfType::u3(n) => *n as usize,
        VsfType::u4(n) => *n as usize,
        _ => die("scan.vsf: a bird or a picture that is no number"),
    };
    let secs = |s: &VsfType| vsf::EagleTime::new_from_vsf(s.clone()).to_seconds_f64();
    // Every bake: its bird, its picture, its start and its folder.
    let mut bakes: Vec<(usize, usize, VsfType, PathBuf)> = Vec::new();
    for e in std::fs::read_dir(&dir).unwrap_or_else(|e| die(format!("{}: {e}", dir.display()))).filter_map(|e| e.ok()) {
        let Ok(scan) = std::fs::read(e.path().join(SCAN_FILE)) else { continue };
        let fields = mahere_tiles::section_fields(&scan, "sat_scan").unwrap_or_else(|| die(format!("{}: scan.vsf holds no sat_scan", e.path().display())));
        let one = |n: &str| fields.get(n).and_then(|v| v.first()).cloned().unwrap_or_else(|| die(format!("scan.vsf: no {n}")));
        bakes.push((number(&one("bird")), number(&one("picture")), one("start"), e.path()));
    }
    bakes.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)).then(secs(&a.2).total_cmp(&secs(&b.2))));
    let (mut written, mut bytes, mut docs) = (0usize, 0usize, 0usize);
    // One bird and picture at a time: its bakes are one run of the sorted list.
    for group in bakes.chunk_by(|a, b| (a.0, a.1) == (b.0, b.1)) {
        let (bird, picture) = (group[0].0, ferros_sat::Picture::from_number(group[0].1).unwrap_or_else(|| die("scan.vsf: no such picture")));
        // What the last run left: every entry the faces' documents name, its start and its cells (a cell on two faces is in both documents and kept once), and the scans its blocks hold, read from one of them.
        let mut before: Vec<(VsfType, Vec<(CellKey, [u8; 32])>, Vec<VsfType>)> = Vec::new();
        for f in 0..mahere_coord::FACE_COUNT {
            let Some(old) = std::fs::read(out.join("spans").join(ferros_sat::list_name(bird, f, picture))).ok().and_then(|d| ferros_sat::Spans::parse(&d, bird, f, picture)) else { continue };
            for span in old.spans {
                match before.iter_mut().find(|(s, _, _)| *s == span.start) {
                    Some((_, cells, _)) => {
                        for c in span.cells {
                            if !cells.iter().any(|(k, _)| *k == c.0) {
                                cells.push(c);
                            }
                        }
                    }
                    None => before.push((span.start, span.cells, Vec::new())),
                }
            }
        }
        for (_, cells, scans) in &mut before {
            *scans = cells.first().and_then(|(_, hash)| std::fs::read(out.join("blocks").join(ferros_sat::block_name(hash))).ok()).and_then(|d| ferros_sat::block::starts(&d)).unwrap_or_default();
        }
        // An entry whose block is gone or names no scan is as if it had never been made.
        before.retain(|(_, _, scans)| !scans.is_empty());
        let span_of = |s: &VsfType| (secs(s) / SPAN_S).floor();
        let newest = before.iter().flat_map(|(_, _, scans)| scans.iter()).chain(group.iter().map(|b| &b.2)).map(secs).fold(f64::MIN, f64::max);
        // The bakes at hand by span, each kept while its last scan is within the day: the day's oldest span is whole, so a day is 24 to 26 hours.
        let spans: Vec<&[(usize, usize, VsfType, PathBuf)]> = group.chunk_by(|a, b| span_of(&a.2) == span_of(&b.2)).filter(|span| newest - secs(&span.last().unwrap().2) < DAY_S).collect();
        // What is wanted of the bakes: the span still filling (the newest scan's) as one block a scan, each a picture on its own and never coded again, so a new scan costs one picture a cell; every earlier span as one block of all its scans, coded against each other.
        // rav1e gives no picture out until a stream is ended, so a stream cannot be left open between scans; a span's scans coded in order again at every scan was measured at six and a half times the work (2026-12-27).
        let units: Vec<&[(usize, usize, VsfType, PathBuf)]> = spans.iter().flat_map(|span| if span_of(&span[0].2) == (newest / SPAN_S).floor() { span.chunks(1).collect::<Vec<_>>() } else { vec![*span] }).collect();
        let (mut built, mut kept) = (0usize, 0usize);
        let mut made: Vec<(VsfType, Vec<(CellKey, [u8; 32])>)> = units
            .iter()
            .map(|unit| {
                // Blocks the last run made that hold every scan the bakes have of this unit are not made again: a closed span's are final, and a filling span's scan is one block for good.
                // A filling span's block must hold that scan alone: one that held more would be a closed span's, and there is none while it fills.
                let open = unit.len() == 1 && span_of(&unit[0].2) == (newest / SPAN_S).floor();
                if let Some((start, cells, _)) = before.iter().find(|(_, _, scans)| unit.iter().all(|b| scans.contains(&b.2)) && (!open || scans.len() == 1)) {
                    kept += 1;
                    return (start.clone(), cells.clone());
                }
                built += 1;
                // The cells any scan of the unit holds.
                let mut keys: Vec<CellKey> = unit.iter().flat_map(|b| std::fs::read_dir(&b.3).into_iter().flatten().filter_map(|e| CellKey::from_name(&e.ok()?.file_name().into_string().ok()?))).collect();
                keys.sort_by_key(|k| (k.depth, k.prefix));
                keys.dedup();
                let cells: Vec<(CellKey, [u8; 32], usize)> = keys
                    .par_iter()
                    .filter_map(|key| {
                        // The cell as each scan of the unit has it; a scan without it is not in the cell's block.
                        let scans: Vec<(VsfType, ImgCell)> = unit.iter().filter_map(|b| Some((b.2.clone(), read_plain(&b.3, *key)?))).collect();
                        if scans.is_empty() {
                            return None;
                        }
                        let borrowed: Vec<(VsfType, &ImgCell)> = scans.iter().map(|(s, c)| (s.clone(), c)).collect();
                        let doc = ferros_sat::block::build(bird, picture, *key, &borrowed, if open { scan_quantizer } else { quantizer }, speed).unwrap_or_else(|e| die(e));
                        let hash = *blake3::hash(&doc).as_bytes();
                        std::fs::write(out.join("blocks").join(ferros_sat::block_name(&hash)), &doc).unwrap_or_else(|e| die(format!("a block: {e}")));
                        Some((*key, hash, doc.len()))
                    })
                    .collect();
                written += cells.len();
                bytes += cells.iter().map(|c| c.2).sum::<usize>();
                (unit[0].2.clone(), cells.into_iter().map(|(k, h, _)| (k, h)).collect())
            })
            .collect();
        // What the last run made of spans no bake is at hand for (a baker keeps only the newest spans' bakes) stays as it is while its last scan is within the day; so does a filling span's scan whose bake is gone.
        // A span that is over and has bakes at hand is its one block now, and its scans' own blocks are named no more.
        let carried: Vec<_> = before
            .iter()
            .filter(|(start, _, scans)| newest - scans.iter().map(secs).fold(f64::MIN, f64::max) < DAY_S && !made.iter().any(|(s, _)| s == start) && !spans.iter().any(|span| span_of(&span[0].2) == span_of(start) && (scans.len() > 1 || span_of(start) != (newest / SPAN_S).floor())))
            .map(|(start, cells, _)| (start.clone(), cells.clone()))
            .collect();
        let carry = carried.len();
        made.extend(carried);
        made.sort_by(|a, b| secs(&a.0).total_cmp(&secs(&b.0)));
        // A face's document: every span, each its start and then the cells of it that touch the face (as `list` sorts a cell onto its faces).
        for f in 0..mahere_coord::FACE_COUNT {
            let m = mahere_coord::face_map(f);
            let mut values: Vec<VsfType> = Vec::new();
            let mut any = false;
            for (start, cells) in &made {
                values.push(start.clone());
                for (key, hash) in cells {
                    let (n, (cu, cv)) = (1u64 << key.depth, key.grid());
                    let (lower, upper) = (cu + cv < n, cu + cv + 2 > n);
                    if m.diamond == key.diamond() && if m.upper { upper } else { lower } {
                        values.extend([VsfType::u(key.depth as usize, false), VsfType::wm(vsf::types::WorldCell::from_raw(key.raw())), VsfType::hb(hash.to_vec())]);
                        any = true;
                    }
                }
            }
            if !any {
                continue;
            }
            let mut s = vsf::VsfSection::new("sat_spans");
            s.add_field("bird", VsfType::u(bird, false));
            s.add_field("face", VsfType::u(f, false));
            s.add_field("picture", VsfType::u(picture as usize, false));
            s.add_field_multi("spans", values);
            let doc = VsfBuilder::new().add_section_direct(s).build().unwrap_or_else(|e| die(format!("spans: {e:?}")));
            std::fs::write(out.join("spans").join(ferros_sat::list_name(bird, f, picture)), &doc).unwrap_or_else(|e| die(format!("spans: {e}")));
            docs += 1;
        }
        println!("GOES-{bird}, the {picture:?} picture: {} entries, {built} made, {kept} kept as they were, {carry} carried with no bake at hand", made.len());
    }
    println!("{written} blocks, {bytes} bytes in all; {docs} faces' spans; under {}", out.display());
}

/// A served day as a device plays it (the puck's loader, on the host): every span the day names, from the newest back, its blocks gathered by their hashes and decoded, each scan cut to a frame by the view's map (ferros_sat `gather_span`, `Map::frame`) and written under `--out` as `view` writes, named by its place in the day from 0, the oldest.
fn day(args: &[String]) {
    let need = |n: &str| num(args, n).unwrap_or_else(|| die(format!("{n} is needed")));
    let root = PathBuf::from(arg(args, "--served").unwrap_or_else(|| die("--served DIR")));
    let out = PathBuf::from(arg(args, "--out").unwrap_or_else(|| die("--out DIR")));
    std::fs::create_dir_all(&out).unwrap_or_else(|e| die(format!("{}: {e}", out.display())));
    let px = need("--px") as usize;
    let picture = ferros_sat::Picture::from_number(need("--picture") as usize).unwrap_or_else(|| die("--picture: 0 daylight, 1 emitted, 2 crossover"));
    let view = ferros_sat::widest(need("--lat"), need("--lon")).unwrap_or_else(|| die("no bird sees the place well"));
    let mut blocks = ferros_sat::Blocks::of(&view, picture).unwrap_or_else(|| die("no bird sees the place well"));
    let (mut asked, mut bytes) = (0usize, 0usize);
    let mut get = |path: &str| {
        let b = std::fs::read(root.join(path)).ok();
        asked += 1;
        bytes += b.as_ref().map_or(0, Vec::len);
        b
    };
    let starts = blocks.starts(&view, &mut get);
    println!("{} spans named", starts.len());
    let t0 = std::time::Instant::now();
    let mut map: Option<(u8, ferros_sat::Map)> = None;
    // Each span's frames, newest span first as the device fetches them; then written oldest first.
    let mut frames: Vec<Vec<ferros_sat::Frame>> = Vec::new();
    let mut left = 0usize;
    for start in starts.iter().rev() {
        let Some(g) = ferros_sat::gather_span(&view, px, start, &mut blocks, &mut get, |_, _| {}).ok().filter(|g| g.failed == 0 && map.as_ref().is_none_or(|(d, _)| *d == g.depth)) else {
            left += 1;
            continue;
        };
        let (_, map) = map.get_or_insert_with(|| (g.depth, view.map(g.depth)));
        frames.push(g.scans.iter().map(|(_, cells)| map.frame(cells)).collect());
    }
    let took = t0.elapsed().as_millis();
    let mut held = 0usize;
    for frame in frames.iter().rev().flatten() {
        let dark = frame.darkness();
        let m = frame.m;
        // The frame's codes as the puck's pixels hold them: each channel's darkness turned back to its gamma 2 tanh code.
        let mut samples = vec![0u16; 3 * m * m];
        for (j, c) in frame.codes.chunks_exact(3).enumerate() {
            if c[0] != 0 {
                for k in 0..3 {
                    samples[k * m * m + j] = 65535 - dark[c[k] as usize];
                }
            }
        }
        use vsf::types::BitPackedTensor;
        use vsf::visual::{Encoding, Plane, Primaries, Visual};
        let plane = Plane::encoded("display", "view", m, m, Primaries::Vsf, Encoding::Gamma2Tanh, BitPackedTensor::pack(16, vec![3, m, m], &samples));
        let v = Visual { title: format!("satellite {picture:?} picture"), text: "A day's scan seen from straight above, north up.".into(), planes: vec![plane], ..Default::default() };
        let file = v.write().unwrap_or_else(|e| die(format!("visual: {e:?}")));
        // The name counts in base 36, three places: a day holds under 160 scans, and a longer one would only sort out of order.
        let name: String = [held / 1296 % 36, held / 36 % 36, held % 36].iter().map(|&d| char::from_digit(d as u32, 36).unwrap()).collect();
        std::fs::write(out.join(format!("{name}.vsf")), &file).unwrap_or_else(|e| die(format!("{name}: {e}")));
        held += 1;
    }
    println!("{held} frames held, {left} spans left out; {asked} fetches, {bytes} bytes, fetched and decoded in {took} ms; {} bytes a frame held", map.as_ref().map_or(0, |(_, m)| 3 * m.m * m.m));
}

/// A baked cell as the baker keeps it between runs, under its Mahere name in the bake's folder: a VSF document, section `sat_cell`, the tone and the three planes as they lie in memory, a byte a texel, nothing coded.
/// Until 2026-12-27 a bake wrote Mahere's lossless cells, whose coding and decoding were a third of a scan's work and whose only reader left was `blocks` (owner: "I'd say drop the lossless"); a plain cell is 393 kB where a coded one was about 100.
fn write_plain(dir: &std::path::Path, key: CellKey, img: &ImgCell) {
    let mut s = vsf::VsfSection::new("sat_cell");
    s.add_field("tone", VsfType::u(img.tone as usize, false));
    for (name, plane) in [("red", &img.red), ("green", &img.green), ("blue", &img.blue)] {
        s.add_field(name, VsfType::t_u3(vsf::Tensor::new(vec![TRI], plane.clone())));
    }
    let doc = VsfBuilder::new().add_section_direct(s).build().unwrap_or_else(|e| die(format!("a cell: {e:?}")));
    std::fs::write(dir.join(key.path()), doc).unwrap_or_else(|e| die(format!("{}: {e}", key.path())));
}

/// A cell `write_plain` wrote, None where the folder has none of that key or the file is not one.
fn read_plain(dir: &std::path::Path, key: CellKey) -> Option<ImgCell> {
    let fields = mahere_tiles::section_fields(&std::fs::read(dir.join(key.path())).ok()?, "sat_cell")?;
    let plane = |n: &str| match fields.get(n)?.first()? {
        VsfType::t_u3(t) if t.shape == [TRI] => Some(t.data.clone()),
        _ => None,
    };
    let tone = match fields.get("tone")?.first()? {
        VsfType::u(v, _) => u8::try_from(*v).ok()?,
        VsfType::u3(v) => *v,
        _ => return None,
    };
    let mut cell = ImgCell::new();
    (cell.red, cell.green, cell.blue, cell.tone) = (plane("red")?, plane("green")?, plane("blue")?, tone);
    Some(cell)
}

/// One of a diamond's two faces as a plane: the point of the face at diamond (u, v) is `o + u du + v dv`, and its direction from the Earth's centre is the place's (Mahere's `uv_to_lat_lon` before its normalise and its two inverse functions, which a bake of a hundred million texels has no use for).
/// Made from Mahere's own `face_map`: each of the face's three vertices has its (u, v) by the map's projective form, and (u, v) is affine on the face's plane, so three points fix the plane's point for any (u, v).
struct Face {
    o: [f64; 3],
    du: [f64; 3],
    dv: [f64; 3],
}

impl Face {
    fn of(diamond: u8, upper: bool) -> Face {
        let m = mahere_coord::face_map(2 * diamond as usize + upper as usize);
        assert!(m.diamond == diamond && m.upper == upper, "Mahere numbers a diamond's lower face 2 d and its upper 2 d + 1");
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let uv = m.verts.map(|p| (dot(m.gu, p) / dot(m.n, p), dot(m.gv, p) / dot(m.n, p)));
        // Vertex 1 less vertex 0 is a.0 du + a.1 dv, vertex 2 less vertex 0 is b.0 du + b.1 dv: two equations a coordinate, solved by their determinant (the face's area in (u, v), a half, never nothing).
        let (a, b) = ((uv[1].0 - uv[0].0, uv[1].1 - uv[0].1), (uv[2].0 - uv[0].0, uv[2].1 - uv[0].1));
        let det = a.0 * b.1 - a.1 * b.0;
        let (e1, e2): ([f64; 3], [f64; 3]) = (std::array::from_fn(|k| m.verts[1][k] - m.verts[0][k]), std::array::from_fn(|k| m.verts[2][k] - m.verts[0][k]));
        let du: [f64; 3] = std::array::from_fn(|k| (b.1 * e1[k] - a.1 * e2[k]) / det);
        let dv: [f64; 3] = std::array::from_fn(|k| (a.0 * e2[k] - b.0 * e1[k]) / det);
        Face { o: std::array::from_fn(|k| m.verts[0][k] - uv[0].0 * du[k] - uv[0].1 * dv[k]), du, dv }
    }

    /// The place at diamond (u, v) as a unit vector.
    fn place(&self, u: f64, v: f64) -> [f64; 3] {
        let p: [f64; 3] = std::array::from_fn(|k| self.o[k] + u * self.du[k] + v * self.dv[k]);
        let m = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
        [p[0] / m, p[1] / m, p[2] / m]
    }
}

/// One cell: every texel the picture's three lights at its triangle's centroid, each between the four samples of the scan about it (`Band::held`); a light with no sample there stays no data (0).
/// One place a texel is enough: a depth 4 texel is 1.7 km and a sample 2 km or more, so every sample is read by a texel and none is passed over.
/// The three lights are of one grid and window (`bake` makes them so): the place among the samples is found once.
fn bake_cell(key: CellKey, lights: &[goes::Band; 3]) -> ImgCell {
    let (u0, v0, size) = key.uv_rect();
    let faces = [Face::of(key.diamond(), false), Face::of(key.diamond(), true)];
    let sight = lights[0].sight();
    let step = size / TEX as f64;
    let mut cell = ImgCell::new();
    for ty in 0..TEX {
        for tx in 0..TEX {
            for half in 0..2 {
                let off = tri_off(half);
                let (u, v) = (u0 + (tx as f64 + off) * step, v0 + (ty as f64 + off) * step);
                // The diamond's upper face past its diagonal, as Mahere divides it.
                let Some(place) = sight.angles(faces[(u + v > 1.) as usize].place(u, v)).and_then(|a| lights[0].place(a)) else { continue };
                let i = tri_idx(tx, ty, half);
                let planes = [&mut cell.red, &mut cell.green, &mut cell.blue];
                for (b, plane) in planes.into_iter().enumerate() {
                    if let Some(l) = lights[b].held(place) {
                        plane[i] = tone::roll(tone::IMG_TAG, l);
                    }
                }
            }
        }
    }
    cell
}

/// Baked cells seen from straight above a point, drawn by the puck's own code (std/sat): a square `km` across, north up, written as one Display plane, VSF RGB, gamma2tanh at 16 bits (tools/screencap's form).
/// With `--cells` the cells are a bake's folder read at `--depth`; with `--served` they are a `list` folder and everything goes the device's way: the bird and the face from the place, the list, the cells by hash, each checked.
fn view(args: &[String]) {
    let need = |n: &str| num(args, n).unwrap_or_else(|| die(format!("{n} is needed")));
    let out = arg(args, "--out").unwrap_or_else(|| die("--out FILE.vsf"));
    let px = need("--px") as usize;
    // `--km SPAN`, or without it the widest view the bird's disc holds about the place, as the puck draws.
    let v = match num(args, "--km") {
        Some(km) => ferros_sat::View { lat: need("--lat"), lon: need("--lon"), km },
        None => ferros_sat::widest(need("--lat"), need("--lon")).unwrap_or_else(|| die("no bird sees the place well")),
    };
    let picture = num(args, "--picture").map_or(ferros_sat::Picture::Daylight, |n| ferros_sat::Picture::from_number(n as usize).unwrap_or_else(|| die("--picture: 0 daylight, 1 emitted, 2 crossover")));
    let (depth, cells) = if let Some(root) = arg(args, "--served") {
        let root = std::path::Path::new(&root);
        let (mut asked, mut bytes) = (0usize, 0usize);
        // A folder, or with `http://` in front a server of one (the device's own fetch, over the host's sockets).
        let mut web = root.to_str().filter(|r| r.starts_with("http://")).map(|r| {
            ferros_sat::dial_host();
            ferros_sat::source(r)
        });
        let g = ferros_sat::gather(&v, picture, px, None, |path| {
            let b = match web.as_mut() {
                Some(get) => get(path),
                None => std::fs::read(root.join(path)).ok(),
            };
            asked += 1;
            bytes += b.as_ref().map_or(0, Vec::len);
            b
        }, |_, _| {})
        .unwrap_or_else(|e| die(format!("nothing to show: {e:?}")));
        println!("  GOES-{}, depth {}: {} cells wanted, {} failed; {asked} fetches, {bytes} bytes", g.bird.number, g.depth, g.wanted, g.failed);
        (g.depth, g.cells)
    } else {
        let dir = PathBuf::from(arg(args, "--cells").unwrap_or_else(|| die("--cells DIR or --served DIR")));
        let depth = need("--depth") as u8;
        let cells = v.cells(px, depth).into_iter().filter_map(|key| Some((key, read_plain(&dir, key)?))).collect();
        (depth, cells)
    };
    let lights = v.paint(px, depth, &cells);
    let mut samples = vec![0u16; 3 * px * px];
    let mut lit = 0usize;
    // Each channel's light inside the square's inscribed circle, to set beside the trial tool's numbers for the same disc.
    let mut seen: [Vec<f32>; 3] = Default::default();
    for (i, light) in lights.iter().enumerate() {
        let Some(light) = light else { continue };
        lit += 1;
        let (dx, dy) = ((i % px) as f64 + 0.5 - px as f64 * 0.5, (i / px) as f64 + 0.5 - px as f64 * 0.5);
        for c in 0..3 {
            samples[c * px * px + i] = vsf::colour::convert::delinearize_gamma2tanh_u16_f32(light[c]);
            if dx * dx + dy * dy <= (px * px) as f64 * 0.25 {
                seen[c].push(light[c]);
            }
        }
    }
    let held = cells.len();
    use vsf::types::BitPackedTensor;
    use vsf::visual::{Encoding, Plane, Primaries, Visual};
    let plane = Plane::encoded("display", "view", px, px, Primaries::Vsf, Encoding::Gamma2Tanh, BitPackedTensor::pack(16, vec![3, px, px], &samples));
    let v = Visual { title: format!("satellite {picture:?} picture"), text: "Baked cells seen from straight above, north up.".into(), planes: vec![plane], ..Default::default() };
    let file = v.write().unwrap_or_else(|e| die(format!("visual: {e:?}")));
    std::fs::write(&out, &file).unwrap_or_else(|e| die(format!("{out}: {e}")));
    for (name, v) in ["red", "green", "blue"].into_iter().zip(seen.iter_mut()) {
        v.sort_by(f32::total_cmp);
        if let (Some(lo), Some(hi)) = (v.first(), v.last()) {
            println!("  {name}: light {lo:.4} to {hi:.4} in the circle, middle {:.4} (paper white 1)", v[v.len() / 2]);
        }
    }
    println!("{out}: {px} px a side at depth {depth}, {held} cells, {lit} of {} pixels lit", px * px);
}

#[cfg(test)]
mod tests {
    use super::*;
    use mahere_coord::uv_to_lat_lon;

    /// A face's plane gives Mahere's own place for every diamond, both faces and the diagonal between them.
    #[test]
    fn face_is_mahere_s() {
        for d in 0..10u8 {
            let faces = [Face::of(d, false), Face::of(d, true)];
            for j in 0..=1 << 4 {
                for i in 0..=1 << 4 {
                    let (u, v) = (i as f64 / (1 << 4) as f64, j as f64 / (1 << 4) as f64);
                    let (lat, lon) = uv_to_lat_lon(d, u, v);
                    let ((sa, ca), (so, co)) = (lat.to_radians().sin_cos(), lon.to_radians().sin_cos());
                    let p = faces[(u + v > 1.) as usize].place(u, v);
                    let far = (p[0] - ca * co).abs().max((p[1] - ca * so).abs()).max((p[2] - sa).abs());
                    assert!(far < 1e-12, "diamond {d} at ({u}, {v}): {far}");
                }
            }
        }
    }
}
