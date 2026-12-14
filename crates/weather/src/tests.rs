use super::*;
use alloc::vec;
use grid::{DEPTH_DEFAULT, DEPTH_FINEST};

/// An hour in Eagle oscillations.
const HOUR: i64 = 3600 * vsf::OSCILLATIONS_PER_SECOND as i64;

/// The great-circle distance in km between two places in degrees (mean Earth radius).
fn km(a: (f64, f64), b: (f64, f64)) -> f64 {
    let r = core::f64::consts::PI / 180.;
    let (la, lb) = (a.0 * r, b.0 * r);
    let dlat = lb - la;
    let dlon = (b.1 - a.1) * r;
    let h = libm::pow(libm::sin(dlat / 2.), 2.) + libm::cos(la) * libm::cos(lb) * libm::pow(libm::sin(dlon / 2.), 2.);
    2. * 6371.0088 * libm::asin(libm::sqrt(h))
}

/// The cell of a place at the default depth.
fn at(lat: f64, lon: f64) -> Cell {
    Cell::of(lat, lon, DEPTH_DEFAULT).unwrap()
}

#[test]
fn a_place_is_near_its_cell_and_the_centre_is_its_own_cell() {
    extern crate std;
    for depth in [6u8, DEPTH_DEFAULT, 14] {
        let mut worst: f64 = 0.;
        let mut lat = -90.;
        while lat <= 90. {
            let mut lon = -180.;
            while lon <= 180. {
                let c = Cell::of(lat, lon, depth).unwrap();
                assert!(c.is_real(), "{lat} {lon}");
                let centre = c.centre();
                assert_eq!(Cell::of(centre.0, centre.1, depth), Some(c), "{lat} {lon}");
                worst = worst.max(km((lat, lon), centre));
                lon += 0.371;
            }
            lat += 0.293;
        }
        // A diamond's edge is some 7087 km and a cell 2^-depth of it across by name; on the sphere the cells by a diamond's obtuse corners are stretched, so the farthest place from its cell's centre is measured here and held to a width and an eighth.
        let across = 7087. / (1u64 << depth) as f64;
        std::println!("depth {depth}: a cell {across:.3} km across, a place at most {worst:.3} km from its centre");
        assert!(worst < across * 1.125, "depth {depth}: {worst} km");
    }
}

#[test]
fn a_coarser_cell_is_a_prefix() {
    for (lat, lon) in [(47.6062, -122.3321), (-41.29, 174.78), (0., 0.), (89.9, 10.), (-89.9, -170.)] {
        let fine = Cell::of(lat, lon, 20).unwrap();
        for depth in 0..=20 {
            assert_eq!(fine.coarser(depth), Cell::of(lat, lon, depth).unwrap(), "{lat} {lon} {depth}");
        }
        // Never finer than it was.
        assert_eq!(fine.coarser(25), fine);
        assert_eq!(Cell::from_word(fine.word()), Some(fine));
    }
}

#[test]
fn the_antimeridian_has_no_seam() {
    for lat in [-89.95, -60., -12.3, 0., 33.3, 64.2, 89.95] {
        // 180 east and 180 west are one place on a diamond's edge: the same cell or the two either side of the edge.
        assert!(km(at(lat, 180.).centre(), at(lat, -180.).centre()) < 14., "{lat}");
        let (e, w) = (at(lat, 179.9999), at(lat, -179.9999));
        assert!(km((lat, 179.9999), e.centre()) < 7. && km((lat, -179.9999), w.centre()) < 7.);
        // The same cell or neighbours across the line: their centres no more than two cells apart.
        assert!(km(e.centre(), w.centre()) < 14., "{lat}: {e:?} {w:?}");
    }
    assert_eq!(at(10., 360.), at(10., 0.));
}

#[test]
fn a_bad_fix_names_no_cell() {
    assert_eq!(Cell::of(f64::NAN, 0., DEPTH_DEFAULT), None);
    assert_eq!(Cell::of(90.0001, 0., DEPTH_DEFAULT), None);
    assert_eq!(Cell::of(0., f64::INFINITY, DEPTH_DEFAULT), None);
    assert_eq!(Cell::of(0., 0., DEPTH_FINEST + 1), None);
    assert!(Cell::of(90., 123., DEPTH_FINEST).is_some());
    let c = at(47.6062, -122.3321);
    // A depth past the finest, a diamond past the ten, bits past the depth: no cell.
    assert_eq!(Cell::from_parts(c.at().raw(), DEPTH_FINEST as u64 + 1), None);
    assert_eq!(Cell::from_parts(10 << 60, 0), None);
    assert_eq!(Cell::from_parts(c.at().raw() | 1, DEPTH_DEFAULT as u64), None);
    assert_eq!(Cell::from_parts(c.at().raw(), DEPTH_DEFAULT as u64), Some(c));
    assert_eq!(Cell::from_word(0), None);
}

#[test]
fn an_ask_round_trips_and_a_damaged_one_is_refused() {
    let ask = Ask { cell: at(47.6062, -122.3321), day_start: 77 * HOUR };
    let doc = ask.build(78 * HOUR).unwrap();
    assert_eq!(Ask::parse(&doc), Ok(ask));
    let (header, _) = VsfHeader::decode(&doc).unwrap();
    assert_eq!(header.fields.first().map(|f| f.name.as_str()), Some(ASK), "fgtw.org routes by the first section's name");
    let mut bad = doc.clone();
    let at = bad.len() - 3;
    bad[at] ^= 1;
    assert!(Ask::parse(&bad).is_err());
    // A cell with bits past its depth, or of another type, is none.
    let with = |cell: VsfType, depth: u64| {
        let mut s = VsfSection::new(ASK);
        s.add_field("cell", cell);
        s.add_field("depth", unsigned_value(depth));
        s.add_field("day_start", time(0));
        vsf::VsfBuilder::new().creation_time_oscillations(1).provenance_only().add_section_direct(s).build().unwrap()
    };
    assert!(Ask::parse(&with(VsfType::wm(ask.cell.at()), DEPTH_DEFAULT as u64)).is_ok());
    assert_eq!(Ask::parse(&with(VsfType::wm(vsf::WorldCell::from_raw(ask.cell.at().raw() | 1)), DEPTH_DEFAULT as u64)), Err("a cell that is none"));
    assert_eq!(Ask::parse(&with(unsigned_value(ask.cell.at().raw()), DEPTH_DEFAULT as u64)), Err("no cell"));
}

pub(crate) fn sample() -> Forecast {
    let t0 = 1_000 * HOUR;
    Forecast {
        cell: at(-41.29, 174.78),
        now: Now { time: t0, temperature_mk: 285_150, symbol: Symbol::PartlyCloudy, wind_mm_s: 7_400, wind_from_q16: 49_152, precipitation_um_h: 200, cloud_q16: 40_000 },
        hours: (1..5).map(|k| Hour { time: t0 + k * HOUR, temperature_mk: 285_150 + k as u64 * 300, symbol: Symbol::Showers, precipitation_um: 100 * k as u64, probability_q16: if k == 2 { None } else { Some(1 << 14) } }).collect(),
        high_mk: 288_000,
        low_mk: 281_000,
        issued: t0 - HOUR / 2,
        next_update: t0 + HOUR / 4,
        source: "MET Norway Locationforecast 2.0".to_string(),
        licence: "CC BY 4.0".to_string(),
    }
}

#[test]
fn a_forecast_round_trips() {
    let f = sample();
    let doc = f.build(5).unwrap();
    assert_eq!(Forecast::parse(&doc), Ok(f.clone()));
    let empty = Forecast { hours: vec![], ..f };
    assert_eq!(Forecast::parse(&empty.build(5).unwrap()), Ok(empty));
}

#[test]
fn a_damaged_forecast_is_refused() {
    let f = sample();
    let doc = f.build(5).unwrap();
    // Any byte changed after the build fails the provenance hash or the parse.
    for at in (0..doc.len()).step_by(7) {
        let mut bad = doc.clone();
        bad[at] ^= 1 << 2;
        assert!(Forecast::parse(&bad).is_err(), "byte {at}");
    }
    assert!(Forecast::parse(&doc[..doc.len() - 1]).is_err());
    let mut late = f.clone();
    late.hours.swap(0, 1);
    assert_eq!(Forecast::parse(&late.build(5).unwrap()), Err("hours out of time order"));
    let mut many = f.clone();
    many.hours = (1..18).map(|k| Hour { time: f.now.time + k * HOUR, ..f.hours[0] }).collect();
    assert_eq!(Forecast::parse(&many.build(5).unwrap()), Err("more hours than an answer carries"));
    let mut wind = f.clone();
    wind.now.wind_from_q16 = Q16;
    assert_eq!(Forecast::parse(&wind.build(5).unwrap()), Err("now with a fraction past a whole"));
    let mut text = f;
    text.source = "M\u{e9}t".to_string();
    assert!(text.build(5).is_err());
}

#[test]
fn a_document_missing_a_field_or_typed_wrong_is_refused() {
    let f = sample();
    let build = |forecast: VsfSection| {
        let mut n = VsfSection::new("now");
        n.add_field("time", time(f.now.time));
        n.add_field("temperature_mk", unsigned_value(1));
        n.add_field("symbol", unsigned_value(0));
        n.add_field("wind_mm_s", unsigned_value(1));
        n.add_field("wind_from_q16", unsigned_value(1));
        n.add_field("precipitation_um_h", unsigned_value(1));
        n.add_field("cloud_q16", unsigned_value(1));
        vsf::VsfBuilder::new().creation_time_oscillations(1).add_section_direct(forecast).add_section_direct(n).build().unwrap()
    };
    let forecast = |skip: &str, low: VsfType| {
        let mut s = VsfSection::new("forecast");
        let fields = [
            ("cell", VsfType::wm(f.cell.at())),
            ("depth", unsigned_value(f.cell.depth() as u64)),
            ("issued", time(1)),
            ("next_update", time(2)),
            ("high_mk", unsigned_value(3)),
            ("low_mk", low),
            ("source", text("s").unwrap()),
            ("licence", text("l").unwrap()),
        ];
        for (name, v) in fields {
            if name != skip {
                s.add_field(name, v);
            }
        }
        s
    };
    assert!(Forecast::parse(&build(forecast("", unsigned_value(4)))).is_ok());
    assert_eq!(Forecast::parse(&build(forecast("low_mk", unsigned_value(4)))), Err("a forecast without its low"));
    assert_eq!(Forecast::parse(&build(forecast("next_update", unsigned_value(4)))), Err("a forecast without its next update"));
    // A temperature written as a time is not a temperature.
    assert_eq!(Forecast::parse(&build(forecast("", time(4)))), Err("a forecast without its low"));
    let error = vsf::VsfBuilder::new().add_section("error", vec![("reason".to_string(), text("bad_place").unwrap())]).build().unwrap();
    assert_eq!(Forecast::parse(&error), Err("fgtw.org answered with an error"));
}

#[test]
fn the_deadline_is_the_next_hour_or_the_update() {
    let f = sample();
    let t0 = f.now.time;
    // The update (t0 + 15 min) comes before the next hour.
    assert_eq!(f.next_deadline(t0), t0 + HOUR / 4);
    let later = Forecast { next_update: t0 + 3 * HOUR, ..f.clone() };
    assert_eq!(later.next_deadline(t0), t0 + HOUR);
    assert_eq!(later.next_deadline(t0 + HOUR), t0 + 2 * HOUR);
    assert_eq!(later.next_deadline(t0 + 10 * HOUR), t0 + 3 * HOUR);
    // An update already past means ask now.
    assert!(f.next_deadline(t0 + HOUR) <= t0 + HOUR);
}

/// The two documents shared with fgtw-bootstrap's src/weather.rs, both ways.
/// The ask is this crate's, and that worker's tests read it (its tests/fixtures/weather-ask.vsf): the bytes here are what `Ask::build` makes, so a change on either side shows.
/// The answer is the worker's build_reply output for a real MET Norway forecast (Seattle, 2026-11-18 06:04 UTC), read here by the device's parser; its cell written again on 2026-12-13 as the Morton cell the device now asks by (the worker, fgtw-bootstrap's branch, is not deployed and has yet to follow).
#[test]
fn the_workers_documents_are_read() {
    extern crate std;
    let ask = Ask { cell: at(47.6062, -122.3321), day_start: 77 * HOUR }.build(78 * HOUR).unwrap();
    if let Ok(path) = std::env::var("WEATHER_ASK_OUT") {
        std::fs::write(path, &ask).unwrap();
    }
    assert_eq!(&ask[..], &include_bytes!("../tests/fixtures/weather-ask.vsf")[..]);

    let f = Forecast::parse(include_bytes!("../tests/fixtures/fgtw-reply.vsf")).unwrap();
    assert_eq!(f.cell, at(47.6062, -122.3321));
    assert!(f.source.contains("MET Norway") && f.licence.contains("CC BY 4.0"));
    // 6.3 C at 06:00 UTC, from 62 degrees at 1.8 m/s, fair.
    assert_eq!((f.now.temperature_mk, f.now.wind_mm_s, f.now.symbol), (279_450, 1_800, Symbol::Fair));
    assert_eq!(f.hours.len(), MAX_HOURS);
    assert!(f.hours.iter().all(|h| h.probability_q16.is_none()));
    assert!(f.low_mk <= f.now.temperature_mk && f.now.temperature_mk <= f.high_mk);
    // MET's Expires (06:34:46) comes before the next hour (07:00): that is the deadline.
    assert_eq!(f.next_deadline(f.now.time + HOUR / 16), f.next_update);
    assert!(f.next_update < f.hours[0].time && f.hours[0].time == f.now.time + HOUR);
}

#[test]
fn a_kept_place_round_trips_and_refuses_damage() {
    let c = at(-36.8485, 174.7633);
    let doc = kept_build(c, 5 << 40, 6 << 40).unwrap();
    assert_eq!(kept_parse(&doc), Ok((c, 5 << 40)));
    let mut bad = doc.clone();
    let at = bad.len() - 2;
    bad[at] ^= 1;
    assert!(kept_parse(&bad).is_err());
    // Another document is no place.
    assert!(kept_parse(&Ask { cell: c, day_start: 0 }.build(1).unwrap()).is_err());
}
