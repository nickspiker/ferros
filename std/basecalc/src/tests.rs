//! Host tests: the engine as the kist builds it (basecalc without its terminal), one expression per feature; each base's keypad; the keys' model; what the vault keeps.

use crate::calc::{Calc, Shown};
use crate::keys::{self, Key};
use crate::layout::{digit_grid, panel_circle, Layout, Rect};
use crate::store::Saved;
use basecalc::{coloured_vec_to_string, evaluate, BasecalcState};

/// The engine at a base, a precision and an angle unit, as the kist sets them.
fn engine(base: u8, digits: usize, radians: bool) -> BasecalcState {
    let mut s = BasecalcState::new();
    s.base = base;
    s.digits = digits;
    s.radians = radians;
    s.set_precision();
    s
}

/// An expression's result as the engine writes it (ASCII, as basecalc's own self test compares).
fn shown(base: u8, expr: &str) -> String {
    let (_, spans) = evaluate(expr, &mut engine(base, 12, true)).unwrap_or_else(|e| panic!("{expr}: {e}"));
    coloured_vec_to_string(&spans)
}

/// An expression's value, real and imaginary parts as doubles.
fn value(base: u8, radians: bool, expr: &str) -> (f64, f64) {
    let (v, _) = evaluate(expr, &mut engine(base, 12, radians)).unwrap_or_else(|e| panic!("{expr}: {e}"));
    (v.r().to_f64(), v.i().to_f64())
}

fn near(got: (f64, f64), want: (f64, f64)) -> bool {
    (got.0 - want.0).abs() < 1e-12 && (got.1 - want.1).abs() < 1e-12
}

#[test]
fn engine_arithmetic_and_bases() {
    assert_eq!(shown(10, "2+3*4"), "  14.");
    assert_eq!(shown(10, "7%3"), "  1.");
    assert_eq!(shown(10, "2^10"), "  1 024.");
    assert_eq!(shown(2, "1+1"), "  10.");
    assert_eq!(shown(8, "7+1"), "  10.");
    assert_eq!(shown(12, "B*2"), "  1A.");
    assert_eq!(shown(16, "FF+1"), "  100.");
    assert_eq!(shown(36, "Z+1"), "  10.");
    assert_eq!(shown(7, "6+1"), "  10.");
}

#[test]
fn engine_complex_numbers() {
    assert!(near(value(10, true, "[3,4]*[1,-1]"), (7., 1.)));
    // i, as the key writes it.
    assert!(near(value(10, true, "[0,1]*[0,1]"), (-1., 0.)));
    assert!(near(value(10, true, "#sqrt(-4)"), (0., 2.)));
    assert!(near(value(10, true, "#re([3,4])"), (3., 0.)));
    assert!(near(value(10, true, "#im([3,4])"), (4., 0.)));
    assert!(near(value(10, true, "#abs([3,4])"), (5., 0.)));
    assert!(near(value(10, true, "#angle([0,1])"), (core::f64::consts::FRAC_PI_2, 0.)));
}

#[test]
fn engine_precision() {
    let at = |digits: usize| {
        let (_, spans) = evaluate("1/3", &mut engine(10, digits, true)).unwrap();
        coloured_vec_to_string(&spans)
    };
    let (four, many) = (at(4), at(1 << 5));
    assert!(four.starts_with("  0.333"), "{four}");
    assert!(many.starts_with("  0.333 333 333 333 333"), "{many}");
    assert!(many.len() > four.len() + 20, "{four} / {many}");
}

#[test]
fn engine_trig() {
    assert!(near(value(10, true, "#sin(@pi/2)"), (1., 0.)));
    assert!(near(value(10, true, "#cos(0)"), (1., 0.)));
    assert!(near(value(10, true, "#tan(@pi/4)"), (1., 0.)));
    assert!(near(value(10, true, "#asin(1)*2-@pi"), (0., 0.)));
    assert!(near(value(10, true, "#acos(1)"), (0., 0.)));
    assert!(near(value(10, true, "#atan(1)*4-@pi"), (0., 0.)));
    // Degrees.
    assert!(near(value(10, false, "#sin(90)"), (1., 0.)));
    assert!(near(value(10, false, "#atan(1)"), (45., 0.)));
}

#[test]
fn engine_logs_powers_roots() {
    assert!(near(value(10, true, "#ln(@e)"), (1., 0.)));
    // log is in the base in use.
    assert!(near(value(10, true, "#log(100)"), (2., 0.)));
    assert!(near(value(16, true, "#log(100)"), (2., 0.)));
    assert!(near(value(10, true, "8$2"), (3., 0.)));
    assert!(near(value(10, true, "#sqrt(81)"), (9., 0.)));
    assert!(near(value(10, true, "2^-1"), (0.5, 0.)));
}

#[test]
fn engine_rounding_and_parts() {
    assert!(near(value(10, true, "#ceil(2.1)"), (3., 0.)));
    assert!(near(value(10, true, "#floor(2.9)"), (2., 0.)));
    assert!(near(value(10, true, "#round(2.6)"), (3., 0.)));
    // basecalc's integer part is the floor, and the fraction what is left above it.
    assert!(near(value(10, true, "#int(-2.5)"), (-3., 0.)));
    assert!(near(value(10, true, "#frac(-2.25)"), (0.75, 0.)));
    assert!(near(value(10, true, "#frac(2.25)"), (0.25, 0.)));
    assert!(near(value(10, true, "#sign(-7)"), (-1., 0.)));
    assert!(near(value(10, true, "#erf(0)"), (0., 0.)));
}

#[test]
fn engine_constants_and_previous() {
    assert!(near(value(10, true, "@pi"), (core::f64::consts::PI, 0.)));
    assert!(near(value(10, true, "@e"), (core::f64::consts::E, 0.)));
    assert!((value(10, true, "@phi").0 - 1.618_033_988_749_895).abs() < 1e-12);
    assert!((value(10, true, "@gamma").0 - 0.577_215_664_901_532_9).abs() < 1e-12);
    assert!((value(10, true, "@catalan").0 - 0.915_965_594_177_219).abs() < 1e-12);
    let r = value(10, true, "@rand").0;
    assert!((0. ..1.).contains(&r));
    value(10, true, "@grand");
    let mut s = engine(10, 12, true);
    evaluate("6*7", &mut s).unwrap();
    let (v, _) = evaluate("&+1", &mut s).unwrap();
    assert_eq!(v.r().to_f64(), 43.);
}

/// Each base's digit block: the grid holds every digit with no empty row, digits in reading order, and every base of a family puts each digit where the family's largest base does.
#[test]
fn every_base_has_its_grid() {
    for base in 2..=36u8 {
        let (cols, rows) = digit_grid(base);
        let cells = cols as usize * rows as usize;
        assert!(cells >= base as usize && cells - (base as usize) < cols as usize, "base {base}: {cols} x {rows}");
    }
    let named = [(2, (2, 1)), (4, (2, 2)), (8, (4, 2)), (10, (3, 4)), (12, (3, 4)), (16, (4, 4)), (20, (6, 4)), (36, (6, 6))];
    for (base, grid) in named {
        assert_eq!(digit_grid(base), grid, "base {base}");
    }
    for family in [&[2u8, 4][..], &[3, 5, 6, 9, 10, 11, 12], &[7, 8, 13, 14, 15, 16], &(17..=36).collect::<Vec<u8>>()] {
        let widest = *family.last().unwrap();
        for &base in family {
            assert_eq!(digit_grid(base).0, digit_grid(widest).0, "base {base} keeps base {widest}'s places");
        }
    }
}

fn overlap(a: &Rect, b: &Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

/// Every key of every base, layer and picker, on the Pro's and the 8a's glass: inside the frame and inside the app's circle (corners included), no two overlapping, each digit of the base once and in its grid's reading order.
#[test]
fn every_key_stays_inside_the_circle() {
    for (w, h) in [(1344., 2992.), (1080., 2400.)] {
        let circle = panel_circle(w, h);
        let layout = Layout::new(w, h, circle);
        for base in 2..=36u8 {
            for second in [false, true] {
                for picking in [false, true] {
                    let placed = layout.place(base, second, picking);
                    for p in &placed {
                        let r = p.rect;
                        assert!(r.w > 0. && r.h > 0., "{:?}", p);
                        for (x, y) in [(r.x, r.y), (r.x + r.w, r.y), (r.x, r.y + r.h), (r.x + r.w, r.y + r.h)] {
                            assert!(x >= 0. && x <= w && y >= 0. && y <= h, "{w}x{h} base {base}: {:?} leaves the frame", p.key);
                            assert!(circle.contains(x, y), "{w}x{h} base {base}: {:?} leaves the circle at ({x}, {y})", p.key);
                        }
                    }
                    for (i, a) in placed.iter().enumerate() {
                        for b in &placed[i + 1..] {
                            assert!(!overlap(&a.rect, &b.rect), "{w}x{h} base {base}: {:?} overlaps {:?}", a.key, b.key);
                        }
                    }
                    if !picking {
                        let digits: Vec<_> = placed.iter().filter_map(|p| if let Key::Digit(d) = p.key { Some((d, p.rect)) } else { None }).collect();
                        assert_eq!(digits.len(), base as usize);
                        let cols = digit_grid(base).0 as usize;
                        for (d, r) in &digits {
                            let (row, col) = (*d as usize / cols, *d as usize % cols);
                            let first = digits[0].1;
                            let left = digits[row * cols].1;
                            assert!((r.y - (first.y + row as f32 * (r.h + layout.gap))).abs() < 0.01, "base {base} digit {d} row");
                            assert!((r.x - (left.x + col as f32 * (r.w + layout.gap))).abs() < 0.01, "base {base} digit {d} column");
                        }
                    } else {
                        let bases = placed.iter().filter(|p| matches!(p.key, Key::Base(_))).count();
                        // The picker's 35 and the quick strip's six.
                        assert_eq!(bases, 35 + 6);
                    }
                }
            }
        }
    }
}

fn press(c: &mut Calc, keys: &[Key]) {
    for k in keys {
        c.press(*k);
    }
}

#[test]
fn keys_write_the_engines_syntax() {
    let mut c = Calc::new();
    press(&mut c, &[Key::Digit(2), Key::Write(keys::PI)]);
    assert_eq!(c.expr, "2*@pi");
    press(&mut c, &[Key::Clear, Key::Write(keys::SIN), Key::Digit(0)]);
    assert_eq!(c.expr, "#sin(0");
    assert!(matches!(c.shown, Shown::Preview(_)));
    press(&mut c, &[Key::Equals]);
    assert_eq!(c.expr, "#sin(0)");
    assert_eq!(c.value.as_ref().unwrap().r().to_f64(), 0.);
    // An operator after a result goes on from it.
    press(&mut c, &[Key::Write(keys::ADD), Key::Digit(5), Key::Equals]);
    assert_eq!(c.history.last().unwrap().line.expr, "&+5");
    assert_eq!(c.value.as_ref().unwrap().r().to_f64(), 5.);
    // The delete key takes a unit back whole.
    press(&mut c, &[Key::Write(keys::ASIN), Key::Back]);
    assert_eq!(c.expr, "");
    // i next to a number is a product.
    press(&mut c, &[Key::Digit(3), Key::Write(keys::I), Key::Equals]);
    assert_eq!(c.history.last().unwrap().line.expr, "3*[0,1]");
    assert_eq!(c.value.as_ref().unwrap().i().to_f64(), 3.);
    // Half an expression is an error only at `=`.
    press(&mut c, &[Key::Digit(1), Key::Write(keys::ADD)]);
    assert_eq!(c.shown, Shown::Nothing);
    press(&mut c, &[Key::Equals]);
    assert_eq!(c.shown, Shown::Error("Incomplete expression!".into()));
}

#[test]
fn the_square_writes_two_in_the_base() {
    let mut c = Calc::new();
    press(&mut c, &[Key::Base(2), Key::Digit(1), Key::Digit(1), Key::Square]);
    assert_eq!(c.expr, "11^10");
    press(&mut c, &[Key::Equals]);
    assert_eq!(c.value.as_ref().unwrap().r().to_f64(), 9.);
}

#[test]
fn a_base_finishes_the_expression_first() {
    let mut c = Calc::new();
    press(&mut c, &[Key::Base(16), Key::Digit(15), Key::Digit(15)]);
    let change = c.press(Key::Base(10));
    assert!(change.relayout && change.save);
    assert_eq!(c.history.last().unwrap().line.base, 16);
    match &c.shown {
        Shown::Value(spans) => assert_eq!(coloured_vec_to_string(spans), "  255."),
        other => panic!("{other:?}"),
    }
    // The picker opens, and a base from it closes it.
    press(&mut c, &[Key::Bases]);
    assert!(c.picking);
    press(&mut c, &[Key::Base(7)]);
    assert!(!c.picking);
    assert_eq!(c.state.base, 7);
}

#[test]
fn the_precision_steps_in_half_stops() {
    let mut c = Calc::new();
    assert_eq!(c.state.digits, 12);
    press(&mut c, &[Key::More]);
    assert_eq!(c.state.digits, 16);
    press(&mut c, &[Key::Fewer, Key::Fewer]);
    assert_eq!(c.state.digits, 8);
    for _ in 0..64 {
        c.press(Key::More);
    }
    // The last stop is what the engine's fraction holds in base ten: 480 bits' worth.
    assert_eq!(c.state.digits, 144);
    assert_eq!(c.state.digits, c.state.digits_most());
    press(&mut c, &[Key::Fewer]);
    assert_eq!(c.state.digits, 128);
    for _ in 0..64 {
        c.press(Key::Fewer);
    }
    assert_eq!(c.state.digits, 1);
}

#[test]
fn the_vault_document_round_trips() {
    let mut c = Calc::new();
    press(&mut c, &[Key::Digit(6), Key::Write(keys::MUL), Key::Digit(7), Key::Equals]);
    press(&mut c, &[Key::Base(12), Key::Write(keys::ADD), Key::Write(keys::RAND), Key::Equals]);
    press(&mut c, &[Key::Angle, Key::More, Key::Write(keys::SIN), Key::Digit(7), Key::Digit(6), Key::Equals]);
    let saved = c.saved();
    let doc = saved.build(vsf::types::eagle_time::eagle_time_oscillations()).unwrap();
    let back = Saved::parse(&doc).unwrap();
    assert_eq!(back, saved);
    assert_eq!(back.lines.len(), 3);
    // Run again, every line gives what it gave, the random draw included.
    let again = Calc::restore(&back);
    assert_eq!(again.history.len(), 3);
    for (a, b) in again.history.iter().zip(&c.history) {
        assert_eq!(a.value, b.value, "{}", a.line.expr);
        assert_eq!(a.spans, b.spans);
    }
    assert_eq!((again.state.base, again.state.digits, again.state.radians), (12, 16, false));
    assert_eq!(again.shown, c.shown);
}

/// The dozenal dial's geometry (hex.rs): every key's middle is its own key's, the disc holds nothing but the 37 cells, and the keys sit where the drawing has them.
#[test]
fn hex_dial_geometry() {
    use crate::hex::{self, Place};
    let (mut digits, mut outer, mut readout) = ([0u32; 12], [0u32; 18], 0u32);
    for a in -3i32..=3 {
        for b in -3i32..=3 {
            if hex::ring(a, b) > 3 {
                continue;
            }
            match hex::place(a, b) {
                Place::Readout => readout += 1,
                Place::Digit(k) => digits[k] += 1,
                Place::Outer(j) => outer[j] += 1,
            }
            // A middle taken to the disc and back is in its own cell, and inside the disc.
            let (cx, cy) = hex::centre(a, b);
            if hex::ring(a, b) > 0 {
                let (x, y) = hex::unwarp(cx, cy);
                assert!(x * x + y * y < 1., "cell {a},{b} lies outside the disc");
                let (qx, qy, _) = hex::warp(x, y);
                assert!((qx - cx).abs() < 1e-4 && (qy - cy).abs() < 1e-4, "cell {a},{b} comes back at {qx},{qy}");
                assert_eq!(hex::cell(qx, qy), (a, b));
            }
        }
    }
    // Each ring's middles lie at one radius of the disc (the squish's A and B).
    for n in [2, 3] {
        let radii: Vec<f32> = (-3i32..=3).flat_map(|a| (-3i32..=3).map(move |b| (a, b))).filter(|&(a, b)| hex::ring(a, b) == n).map(|(a, b)| {
            let (cx, cy) = hex::centre(a, b);
            let (x, y) = hex::unwarp(cx, cy);
            f32::sqrt(x * x + y * y)
        }).collect();
        let (lo, hi) = radii.iter().fold((f32::MAX, 0f32), |(lo, hi), r| (lo.min(*r), hi.max(*r)));
        println!("six: ring {n} at {lo} to {hi}");
        assert!(hi - lo < 1e-4, "ring {n} lies from {lo} to {hi}");
    }
    assert_eq!(readout, 7);
    assert_eq!(digits, [1; 12]);
    assert_eq!(outer, [1; 18]);
    // 0 at twelve o'clock, 3 at three; the outer ring's key 0 just clockwise of twelve, its key 4 at three o'clock (y is down).
    assert_eq!(hex::place(1, -2), Place::Digit(0));
    assert_eq!(hex::place(2, 0), Place::Digit(3));
    assert_eq!(hex::place(2, -3), Place::Outer(0));
    assert_eq!(hex::place(3, 0), Place::Outer(4));
    assert_eq!(hex::place(1, -3), Place::Outer(17));
    // Every point of the disc is a cell of the three rings, and each key has a fair share of it: none under 3/4 of an even share, none over 5/4.
    let n = 1 << 9;
    let mut area = [0u32; 49];
    let mut all = 0u32;
    for j in 0..n {
        for i in 0..n {
            let (x, y) = ((i as f32 + 0.5) / (n / 2) as f32 - 1., (j as f32 + 0.5) / (n / 2) as f32 - 1.);
            if x * x + y * y > 1. {
                continue;
            }
            let (qx, qy, scale) = hex::warp(x, y);
            assert!(scale > 1., "the squish folds at {x},{y}");
            let (a, b) = hex::cell(qx, qy);
            assert!(hex::ring(a, b) <= 3, "{x},{y} is in no key");
            area[hex::slot(a, b)] += 1;
            all += 1;
        }
    }
    for a in -3i32..=3 {
        for b in -3i32..=3 {
            if hex::ring(a, b) <= 3 {
                let share = area[hex::slot(a, b)] as f32 * 37. / all as f32;
                assert!(share > 0.75 && share < 1.25, "cell {a},{b} has {share} of an even share");
            }
        }
    }
}

/// The decimal dial's geometry (hex.rs `five`): every key's middle is its own key's, the ten and the fifteen are each there once and where a clock has them, every point of the disc is a key with a fair share of it.
#[test]
fn five_dial_geometry() {
    use crate::hex::{self, five, Place};
    let (mut digits, mut outer) = ([0u32; 10], [0u32; 15]);
    for s in 0..5 {
        for (a, b) in five::CELLS {
            match five::place(s, a, b) {
                Place::Readout => assert_eq!(hex::ring(a, b), 1),
                Place::Digit(k) => digits[k] += 1,
                Place::Outer(j) => outer[j] += 1,
            }
            let (x, y) = five::middle(s, a, b);
            assert!(x * x + y * y < 1., "key {s} {a},{b} lies outside the disc");
            let (qx, qy, _, s2) = five::warp(x, y);
            assert_eq!(five::at(qx, qy, s2), (s, a, b), "key {s} {a},{b} at {x},{y}");
            // Where a clock has it: a digit k at k tenths of a turn, an outer key j in the j-th fifteenth.
            let t = f32::atan2(x, -y) / core::f32::consts::TAU;
            let t = if t < -0.01 { t + 1. } else { t };
            match five::place(s, a, b) {
                Place::Digit(k) => assert!((t * 10. - k as f32).abs() < 0.01, "digit {k} at turn {t}"),
                Place::Outer(j) => assert_eq!((t * 15.) as usize, j, "outer {j} at turn {t}"),
                Place::Readout => {}
            }
        }
    }
    assert_eq!(digits, [1; 10]);
    assert_eq!(outer, [1; 15]);
    for n in [2, 3] {
        let radii: Vec<f32> = (0..5).flat_map(|s| five::CELLS.iter().map(move |&(a, b)| (s, a, b))).filter(|&(_, a, b)| hex::ring(a, b) == n).map(|(s, a, b)| {
            let (x, y) = five::middle(s, a, b);
            f32::sqrt(x * x + y * y)
        }).collect();
        let (lo, hi) = radii.iter().fold((f32::MAX, 0f32), |(lo, hi), r| (lo.min(*r), hi.max(*r)));
        println!("five: ring {n} at {lo} to {hi}");
        assert!(hi - lo < 1e-4, "ring {n} lies from {lo} to {hi}");
    }
    let n = 1 << 9;
    let mut area = [0u32; 81];
    let mut all = 0u32;
    for j in 0..n {
        for i in 0..n {
            let (x, y) = ((i as f32 + 0.5) / (n / 2) as f32 - 1., (j as f32 + 0.5) / (n / 2) as f32 - 1.);
            if x * x + y * y > 1. {
                continue;
            }
            let (qx, qy, scale, s) = five::warp(x, y);
            assert!(scale > 0., "the squish folds at {x},{y}");
            let (s, a, b) = five::at(qx, qy, s);
            assert!(hex::ring(a, b) <= 3 && (hex::ring(a, b) == 0 || (a >= 1 && b >= 0)), "{x},{y} is in no key: {s} {a},{b}");
            area[five::slot(s, a, b)] += 1;
            all += 1;
        }
    }
    let mut shares = alloc_shares(&area, all);
    shares.sort_by(|p, q| p.partial_cmp(q).unwrap());
    println!("five: readout {} of 31; keys {} to {}", area[80] as f32 * 31. / all as f32, shares[0], shares[shares.len() - 1]);
    assert!(shares[0] > 0.6 && shares[shares.len() - 1] < 1.4, "a key has {} or {} of an even share", shares[0], shares[shares.len() - 1]);
}

/// Each key's share of the disc against an even one (31 cells: the pentagon, and six a fifth), the readout left out.
fn alloc_shares(area: &[u32; 81], all: u32) -> Vec<f32> {
    area[..80].iter().filter(|n| **n != 0).map(|n| *n as f32 * 31. / all as f32).collect()
}

/// The dials' face (hex.rs `Face`): every key's middle is its own key, every point of the disc is a key it lies inside, and the digits are of one size.
#[test]
fn faces_hold_every_point() {
    use crate::hex::{Face, Place};
    for five in [false, true] {
        let f = Face::new(five);
        for (k, (x, y)) in f.digits.iter().enumerate() {
            assert_eq!(f.at(*x, *y).0, Place::Digit(k), "five {five}");
        }
        for (j, ((x, y), _)) in f.outer.iter().enumerate() {
            assert_eq!(f.at(*x, *y).0, Place::Outer(j), "five {five}");
        }
        let n = 1 << 9;
        let (mut digit, mut outer, mut all) = (vec![0u32; f.digits.len()], vec![0u32; f.outer.len()], 0u32);
        for j in 0..n {
            for i in 0..n {
                let (x, y) = ((i as f32 + 0.5) / (n / 2) as f32 - 1., (j as f32 + 0.5) / (n / 2) as f32 - 1.);
                if x * x + y * y > 1. {
                    continue;
                }
                all += 1;
                let (place, e) = f.at(x, y);
                assert!(e.iter().all(|d| *d > -1e-3), "{x},{y} lies outside its key {place:?}: {e:?}");
                match place {
                    Place::Digit(k) => digit[k] += 1,
                    Place::Outer(j) => outer[j] += 1,
                    Place::Readout => {}
                }
            }
        }
        let share = |v: &[u32]| (*v.iter().min().unwrap() as f32 / all as f32, *v.iter().max().unwrap() as f32 / all as f32);
        let ((dl, dh), (ol, oh)) = (share(&digit), share(&outer));
        println!("five {five}: readout to {}, digits {dl} to {dh} of the disc, outer {ol} to {oh}", f.core);
        assert!(dh < dl * 1.03125, "the digits run from {dl} to {dh} of the disc");
        assert!(oh < ol * 1.5, "the outer keys run from {ol} to {oh} of the disc");
    }
}

/// A state in base twelve carries no sign that is a digit and no arrow down but its class's; in the other bases it is as Spirix writes it.
#[test]
fn a_state_in_base_twelve_has_the_dials_signs() {
    use crate::keys::state;
    for (expr, ten, twelve) in [
        ("1/0", "\u{221E}", "\u{221E}"),
        ("0/0", "\u{2118}\u{2B07}/\u{2B07}", "\u{2118}\u{2B07}/\u{2B07}"),
    ] {
        assert_eq!(state(shown(10, expr).trim(), 10), ten, "{expr}");
        assert_eq!(state(shown(12, expr).trim(), 12), twelve, "{expr}");
    }
    assert_eq!(state("+\u{2191}", 12), "\u{2192}\u{2191}");
    assert_eq!(state("-\u{2191}", 12), "\u{2190}\u{2191}");
    assert_eq!(state("+\u{2193}", 12), "\u{2192}\u{2193}");
    assert_eq!(state("-\u{2193}", 12), "\u{2190}\u{2193}");
    assert_eq!(state("\u{2118}\u{2B06}-\u{2B06}", 12), "\u{2118}\u{2B06}\u{2190}\u{2B06}");
    assert_eq!(state("\u{2118}\u{2B06}\u{D7}\u{2B07}", 12), "\u{2118}\u{2B06}*\u{2B07}");
    assert_eq!(state("\u{2987}\u{2191}+0.86,\u{2191}-0.86\u{2988}", 12), "\u{2987}\u{2191}\u{2192}\u{10}.\u{18}\u{16},\u{2191}\u{2190}\u{10}.\u{18}\u{16}\u{2988}");
    assert_eq!(state("-\u{2193}", 10), "-\u{2193}");
}
