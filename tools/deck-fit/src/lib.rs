//! The map's camera geometry on the host: payloads/map/src/camera.rs itself, tested; and the steps of the deck's undo, payloads/map/src/steps.rs itself (`steps_tests`); and the fingers' reference, speed and fit, payloads/map/src/gesture.rs itself (its own `tests`).
//! `cargo test --release --manifest-path tools/deck-fit/Cargo.toml -- --nocapture` prints what the fit before 2026-11-15 lost on the same layouts.

#[path = "../../../payloads/map/src/camera.rs"]
#[allow(dead_code)]
pub mod camera;

#[path = "../../../payloads/map/src/jam.rs"]
#[allow(dead_code)]
pub mod jam;

extern crate alloc;

#[path = "../../../payloads/map/src/steps.rs"]
#[allow(dead_code)]
pub mod steps;

// Fingers and the content they move (docs/SHELL.md "Fingers and the content"): payloads/map/src/gesture.rs itself, its tests in the file.
#[path = "../../../payloads/map/src/gesture.rs"]
#[allow(dead_code)]
pub mod gesture;

#[cfg(test)]
mod tests {
    use super::camera::{self, Disc, Room, Spiral};
    use super::jam;
    use core::f64::consts::{LN_2, PI};

    /// The map's turn, Q14.
    const ONE: f64 = 16384.;

    /// A screen as the map sees it: width, height, and the big circle (ferros_sys::active_circle: tangent to the camera cutout's bottom and the screen's bottom), its centre's row and its radius truncated to whole pixels as `Map::arrived` takes them.
    struct Screen {
        w: i64,
        h: i64,
        ay: i64,
        ar: i64,
    }
    fn screen(w: i64, h: i64, cut: f32) -> Screen {
        let r = (h as f32 - cut) * 0.5;
        Screen { w, h, ay: (cut + r) as i64, ar: r as i64 }
    }
    /// The 8a (akita) and the Pro (husky), their cutouts' bottoms (ferros_sys CUTOUT_BOTTOM_AKITA, CUTOUT_BOTTOM).
    fn screens() -> [Screen; 2] {
        [screen(1080, 2400, 101.8303), screen(1344, 2992, 118.5610)]
    }
    fn room(s: &Screen) -> Room {
        Room { half_w: s.w as f64 * 0.5, radius: s.ar as f64 }
    }

    /// A layout as the map keeps it: centres in world units ×256 (any sub-unit bits), radii in whole world units.
    struct Layout {
        xs: Vec<i64>,
        ys: Vec<i64>,
        rs: Vec<i64>,
    }
    impl Layout {
        /// The discs the map's `deck_fit_at` hands the fit: the scene's whole world units, as the display draws them.
        fn discs(&self) -> Vec<Disc> {
            (0..self.xs.len()).map(|i| (((self.xs[i] >> 8) << 8) as f64, ((self.ys[i] >> 8) << 8) as f64, (self.rs[i] << 8) as f64)).collect()
        }
    }

    struct Rng(u64);
    impl Rng {
        fn unit(&mut self) -> f64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    /// Random layouts of 2 to 9 circles that do not overlap, as a person's deck might be after dragging: 40 to 240 world units across a radius, within 600 of the origin and a random offset from it (the plane is panned anywhere).
    fn layouts(count: usize) -> Vec<Layout> {
        let mut g = Rng(0x6465_636b_2066_6974);
        let mut out = Vec::new();
        while out.len() < count {
            let n = 2 + (g.unit() * 8.) as usize;
            let (ox, oy) = ((g.unit() - 0.5) * 8000., (g.unit() - 0.5) * 8000.);
            let mut l = Layout { xs: vec![], ys: vec![], rs: vec![] };
            let mut tries = 0;
            while l.xs.len() < n && tries < 1 << 12 {
                tries += 1;
                let (x, y, r) = ((g.unit() - 0.5) * 1200. + ox, (g.unit() - 0.5) * 1200. + oy, 40. + g.unit() * 200.);
                let r = r as i64;
                if (0..l.xs.len()).all(|j| {
                    let (dx, dy) = (x - l.xs[j] as f64 / 256., y - l.ys[j] as f64 / 256.);
                    (dx * dx + dy * dy).sqrt() >= (r + l.rs[j]) as f64
                }) {
                    l.xs.push((x * 256.) as i64);
                    l.ys.push((y * 256.) as i64);
                    l.rs.push(r);
                }
            }
            out.push(l);
        }
        out
    }

    /// The scale (world ×256 a pixel) the circles need with the room's centre on the world point (wx, wy) at the turn (c, s): the definition, straight.
    fn need(discs: &[Disc], c: f64, s: f64, room: Room, wx: f64, wy: f64) -> f64 {
        let (cu, cv) = (c * wx - s * wy, s * wx + c * wy);
        discs.iter().fold(0f64, |g, &(x, y, r)| {
            let (u, v) = (c * x - s * y - cu, s * x + c * y - cv);
            g.max((u.abs() + r) / room.half_w).max(((u * u + v * v).sqrt() + r) / room.radius)
        })
    }

    /// Brute force: the least scale over centres by a coarse grid over a box well past the circles, then shrinking pattern steps from its best (the scale is convex in the centre, so the steps reach its least).
    fn brute(discs: &[Disc], c: f64, s: f64, room: Room) -> f64 {
        let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for &(x, y, r) in discs {
            x0 = x0.min(x - r);
            y0 = y0.min(y - r);
            x1 = x1.max(x + r);
            y1 = y1.max(y + r);
        }
        let n = 1 << 6;
        let (mut bx, mut by, mut bg) = (0., 0., f64::MAX);
        for i in 0..=n {
            for j in 0..=n {
                let (x, y) = (x0 + (x1 - x0) * i as f64 / n as f64, y0 + (y1 - y0) * j as f64 / n as f64);
                let g = need(discs, c, s, room, x, y);
                if g < bg {
                    (bx, by, bg) = (x, y, g);
                }
            }
        }
        let mut step = (x1 - x0).max(y1 - y0) / n as f64;
        while step > 1e-6 {
            let mut moved = false;
            for k in 0..16 {
                let a = PI * k as f64 / 8.;
                let (x, y) = (bx + step * a.cos(), by + step * a.sin());
                let g = need(discs, c, s, room, x, y);
                if g < bg {
                    (bx, by, bg) = (x, y, g);
                    moved = true;
                }
            }
            if !moved {
                step *= 0.5;
            }
        }
        bg
    }

    fn q14(a: f64) -> (f64, f64) {
        ((a.cos() * ONE).round(), (a.sin() * ONE).round())
    }

    /// The fit before 2026-11-15: the room's centre on the middle of the circles' extent, both ways.
    fn old_fit(discs: &[Disc], c: f64, s: f64, room: Room) -> f64 {
        let (mut u0, mut v0, mut u1, mut v1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for &(x, y, r) in discs {
            let (u, v) = (c * x - s * y, s * x + c * y);
            u0 = u0.min(u - r);
            v0 = v0.min(v - r);
            u1 = u1.max(u + r);
            v1 = v1.max(v + r);
        }
        let (um, vm) = ((u0 + u1) * 0.5, (v0 + v1) * 0.5);
        let d = c * c + s * s;
        (1u64 << 24) as f64 / need(discs, c, s, room, (c * um + s * vm) / d, (c * vm - s * um) / d)
    }

    /// The fit's zoom is the best any centre gives, to a millionth, at every turn; never less than the old fit's; and the centre it says gives that zoom.
    #[test]
    fn fit_is_the_best_centre() {
        let (mut short, mut worst, mut n) = (0, 0f64, 0);
        for sc in screens() {
            let room = room(&sc);
            for l in layouts(1 << 6) {
                let discs = l.discs();
                for k in 0..1 << 4 {
                    let (c, s) = q14(PI * k as f64 / 16. + 0.1);
                    let (c, s) = (c / ONE, s / ONE);
                    let (wx, wy, z) = camera::fit_at(&discs, c, s, room);
                    let best = (1u64 << 24) as f64 / brute(&discs, c, s, room);
                    assert!(z >= best * (1. - 1e-6), "fit {z} under the best {best}");
                    let at = (1u64 << 24) as f64 / need(&discs, c, s, room, wx, wy);
                    assert!((at / z - 1.).abs() < 1e-9, "the centre gives {at}, the fit says {z}");
                    let old = old_fit(&discs, c, s, room);
                    assert!(z >= old * (1. - 1e-9), "fit {z} under the old {old}");
                    n += 1;
                    if old < z * (1. - 1e-4) {
                        short += 1;
                    }
                    worst = worst.max(1. - old / z);
                }
            }
        }
        println!("the old fit's centre: short at {short} of {n} turns, by up to {:.2}% of the zoom", worst * 100.);
    }

    /// The circles on the glass as the display draws them (display main.rs, op 14: whole world units, Q14 turn, 16.16 zoom, centres on whole pixels, radius in 256ths): every one within the width and the big circle, the outermost touching, to a pixel, with the map's camera made as `deck_fit_at` makes it.
    #[test]
    fn circles_land_in_the_room_on_the_glass() {
        for sc in screens() {
            let room = room(&sc);
            for l in layouts(1 << 6) {
                let discs = l.discs();
                for k in 0..1 << 3 {
                    let (cq, sq) = q14(PI * k as f64 / 8. + 0.3);
                    let (c, s) = (cq as i64, sq as i64);
                    let (wx, wy, z) = camera::fit_at(&discs, cq / ONE, sq / ONE, room);
                    let z = z as i64;
                    // Cam::delta(0, h/2 − ay): the panel's centre off the big circle's.
                    let dy = sc.h / 2 - sc.ay;
                    let (cx, cy) = (wx.round() as i64 + ((s * dy) << 10) / z, wy.round() as i64 + ((c * dy) << 10) / z);
                    let (wq, hq) = (sc.w << 7, sc.h << 7);
                    let mut touch = f64::MAX;
                    for i in 0..l.xs.len() {
                        let (dx, dy) = (((l.xs[i] >> 8) << 8) - cx, ((l.ys[i] >> 8) << 8) - cy);
                        let sx = ((((c * dx - s * dy) >> 14) * z / 65536 + wq) & !255) | 128;
                        let sy = ((((s * dx + c * dy) >> 14) * z / 65536 + hq) & !255) | 128;
                        let sr = l.rs[i] * z >> 8;
                        let (px, py, pr) = (sx as f64 / 256., sy as f64 / 256., sr as f64 / 256.);
                        let across = room.half_w - ((px - sc.w as f64 * 0.5).abs() + pr);
                        let (ex, ey) = (px - sc.w as f64 * 0.5, py - sc.ay as f64);
                        let round = room.radius - ((ex * ex + ey * ey).sqrt() + pr);
                        assert!(across > -1. && round > -1., "a circle past the room: {across} px across, {round} px round");
                        touch = touch.min(across).min(round);
                    }
                    assert!(touch < 1., "nothing touches: {touch} px of air");
                }
            }
        }
    }

    /// The turn: within `TURN_TIE` of the best zoom a dense search finds (4096 turns across the half turn); the camera's own turn kept when it fits as well; and what the turn before 2026-11-15 lost (x⁴ / (1 + x⁴) of the way, x the gain over an eighth).
    #[test]
    fn turn_is_the_best() {
        let reach = |z: f64| z;
        let (mut worst_old, mut sum_old, mut turn_left, mut n, mut short, mut spent) = (0f64, 0f64, 0f64, 0, 0, 0u128);
        for sc in screens() {
            let room = room(&sc);
            for l in layouts(1 << 5) {
                let discs = l.discs();
                let fit = |a: f64| {
                    let (c, s) = q14(a);
                    camera::fit_at(&discs, c / ONE, s / ONE, room).2 * c.hypot(s) / ONE
                };
                let m = 1 << 12;
                let mut dense = 0f64;
                for j in 0..m {
                    dense = dense.max(fit(PI * j as f64 / m as f64));
                }
                for a0d in [0., 17., 45., 90., 133.] {
                    let a0 = (a0d as f64).to_radians();
                    let t0 = std::time::Instant::now();
                    let (a, z, best) = camera::best_turn(a0, fit, reach);
                    spent = spent.max(t0.elapsed().as_micros());
                    assert!(z >= dense * (1. - camera::TURN_TIE) * (1. - 1e-6), "turn {a} gives {z}, a dense search {dense}");
                    // The Q14 turn steps the angle by up to 3·10⁻⁵ of a radian: at a peak that is a kink, a few parts in a million of the zoom.
                    assert!(best >= dense * (1. - 1e-5), "best {best} under the dense search's {dense}");
                    assert!((fit(a) / z - 1.).abs() < 1e-12);
                    let (_, z_kept, _) = camera::best_turn(a, fit, reach);
                    assert!(z_kept >= z * (1. - 1e-12), "from the turn it chose, it chose again worse");
                    // The old swipe: x⁴ / (1 + x⁴) of the way to the best turn, with the old centre.
                    let old = |a: f64| {
                        let (c, s) = q14(a);
                        old_fit(&discs, c / ONE, s / ONE, room) * c.hypot(s) / ONE
                    };
                    let (ob, _, _) = camera::best_turn(a0, old, reach);
                    let x = (old(ob) / old(a0)).ln() * 8.;
                    let x4 = x * x * x * x;
                    let left = (1. - x4 / (1. + x4)) * (ob - a0);
                    let lands = old(ob - left);
                    n += 1;
                    if lands < dense * (1. - 1e-3) {
                        short += 1;
                        turn_left += left.abs().to_degrees();
                    }
                    worst_old = worst_old.max(1. - lands / dense);
                    sum_old += 1. - lands / dense;
                }
            }
        }
        println!("the longest search took {spent} us on this host");
        println!("the old swipe: short of the best by over a thousandth at {short} of {n} swipes, by {:.1}% of the zoom on average and up to {:.1}%; those stopped {:.1} degrees short of its own best turn on average", sum_old / n as f64 * 100., worst_old * 100., turn_left / short as f64);
    }

    /// The map's own camera (`Cam`): centre world ×256, zoom 16.16, turn Q14.
    #[derive(Debug, PartialEq, Clone, Copy)]
    struct Cam {
        x: i64,
        y: i64,
        z: i64,
        c: i64,
        s: i64,
    }

    fn isqrt(v: i64) -> i64 {
        if v <= 0 {
            return 0;
        }
        let (mut x, mut y) = (v, (v + 1) / 2);
        while y < x {
            x = y;
            y = (x + v / x) / 2;
        }
        x
    }

    /// `Map::zoom_limits`, as the map has it.
    fn zoom_limits(sc: &Screen, rs: &[i64]) -> (i64, i64) {
        let sum_r2: i64 = rs.iter().map(|r| r * r).sum();
        let r_min = *rs.iter().min().unwrap();
        let den = (sum_r2 * 804 * 256 / 256).max(1);
        let z_out = isqrt((sc.w * sc.h / den) << 32).max(1);
        let z_in = (sc.w.min(sc.h) << 16) / (2 * r_min);
        (z_out.min(z_in), z_in.max(z_out))
    }

    /// `Map::deck_fit_at` and `Map::deck_turned`, step for step, from the camera `from`; the old pair (the extent's middle, x⁴ / (1 + x⁴) of the way) beside them.
    fn deck_turned(sc: &Screen, l: &Layout, from: Cam, old: bool) -> (Cam, f64) {
        let discs = l.discs();
        let room = room(sc);
        let (lo, hi) = zoom_limits(sc, &l.rs);
        let fit_at = |c: i64, s: i64| {
            let (c0, s0) = (c as f64 / ONE, s as f64 / ONE);
            let (wx, wy, z) = if old {
                let z = old_fit(&discs, c0, s0, room);
                let (mut u0, mut v0, mut u1, mut v1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
                for &(x, y, r) in &discs {
                    let (u, v) = (c0 * x - s0 * y, s0 * x + c0 * y);
                    (u0, v0, u1, v1) = (u0.min(u - r), v0.min(v - r), u1.max(u + r), v1.max(v + r));
                }
                let (um, vm) = ((u0 + u1) * 0.5, (v0 + v1) * 0.5);
                (c0 * um + s0 * vm, c0 * vm - s0 * um, z)
            } else {
                camera::fit_at(&discs, c0, s0, room)
            };
            let z_cam = (z as i64).clamp(lo, hi);
            let dy = sc.h / 2 - sc.ay;
            (Cam { x: wx.round() as i64 + ((s * dy) << 10) / z_cam, y: wy.round() as i64 + ((c * dy) << 10) / z_cam, z: z_cam, c, s }, z)
        };
        let a0 = (from.s as f64).atan2(from.c as f64);
        let turn = |a: f64| ((a.cos() * ONE).round() as i64, (a.sin() * ONE).round() as i64);
        let fit = |a: f64| {
            let (c, s) = turn(a);
            let z = fit_at(c, s).1;
            if old { z } else { z * (c as f64).hypot(s as f64) / ONE }
        };
        let hi = hi as f64;
        let reach = |z: f64| {
            let a = z / hi;
            let a4 = a * a * a * a;
            z / (1. + a4 * a4).powf(1. / 8.)
        };
        let (a, z, best) = camera::best_turn(a0, fit, reach);
        let a = if old {
            let x = (reach(best) / reach(fit(a0))).ln() * 8.;
            let x4 = x * x * x * x;
            a0 + x4 / (1. + x4) * (a - a0)
        } else {
            a
        };
        let (c, s) = turn(a);
        let _ = z;
        (fit_at(c, s).0, fit(a))
    }

    /// The owner's 8a on 2026-11-15 (the deck as she keeps it, four circles): the swipe the device logged ("map: deck: from ... circles ...") lands where the device landed, and what the swipe before would have done.
    #[test]
    fn the_8a_swipe() {
        let sc = screens().into_iter().next().unwrap();
        let l = Layout { xs: vec![633055, 690524, 782330, 806152], ys: vec![-527450, -663945, -550807, -412226], rs: vec![343, 229, 240, 301] };
        let from = Cam { x: 727545, y: -491321, z: 1 << 16, c: -14506, s: -7616 };
        let (to, z) = deck_turned(&sc, &l, from, false);
        // The device: "landing at x A#729075 y A#-493147 zoom G#FE3B turn A#-12530 A#-10557".
        assert_eq!(to, Cam { x: 729075, y: -493147, z: 0xFE3B, c: -12530, s: -10557 });
        let (old, oz) = deck_turned(&sc, &l, from, true);
        let deg = |c: Cam| (c.s as f64).atan2(c.c as f64).to_degrees();
        println!("the 8a's deck: from {:.1} degrees; now {:.1} degrees at zoom {:.0}; the old swipe {:.1} degrees at zoom {:.0} ({:.1}% smaller)", deg(from), deg(to), z, deg(old), oz, (1. - oz / z) * 100.);
        // On the glass, thru the display's transform: each circle's air to the width's edge and to the big circle's, in pixels.
        let (wq, hq) = (sc.w << 7, sc.h << 7);
        for i in 0..4 {
            let (dx, dy) = (((l.xs[i] >> 8) << 8) - to.x, ((l.ys[i] >> 8) << 8) - to.y);
            let sx = ((((to.c * dx - to.s * dy) >> 14) * to.z / 65536 + wq) & !255) | 128;
            let sy = ((((to.s * dx + to.c * dy) >> 14) * to.z / 65536 + hq) & !255) | 128;
            let (px, py, pr) = (sx as f64 / 256., sy as f64 / 256., (l.rs[i] * to.z >> 8) as f64 / 256.);
            let (ex, ey) = (px - sc.w as f64 * 0.5, py - sc.ay as f64);
            println!("  circle {i}: centre ({px:.1}, {py:.1}) radius {pr:.1}: {:.1} px to the width's edge, {:.1} px to the big circle's", sc.w as f64 * 0.5 - ex.abs() - pr, sc.ar as f64 - (ex * ex + ey * ey).sqrt() - pr);
        }
        // And again from where it landed: nothing to gain, nothing turned.
        let (again, _) = deck_turned(&sc, &l, to, false);
        assert_eq!(again, to);
    }

    /// The largest zoom any turn and any centre give, as the glass shows it (the Q14 turn's length in), by brute force alone: `m` turns across the half turn, each with the brute-force centre, then the best one's neighbourhood at 64 times the density.
    /// Nothing of `fit_at` or `best_turn` in it, so it checks the two together.
    fn truth(discs: &[Disc], room: Room, m: usize) -> (f64, f64) {
        let f = |a: f64| {
            let (c, s) = q14(a);
            (1u64 << 24) as f64 / brute(discs, c / ONE, s / ONE, room) * c.hypot(s) / ONE
        };
        let (mut ba, mut bz) = (0., 0.);
        for j in 0..m {
            let a = PI * j as f64 / m as f64;
            let z = f(a);
            if z > bz {
                (ba, bz) = (a, z);
            }
        }
        let step = PI / m as f64;
        for k in -64..=64 {
            let a = ba + step * k as f64 / 64.;
            let z = f(a);
            if z > bz {
                (ba, bz) = (a, z);
            }
        }
        (ba, bz)
    }

    /// The swipe against brute force alone (`truth`), from several turns, on random decks of 2 to 9 circles on both screens: never short of it by more than a tie.
    #[test]
    fn swipe_is_the_brute_force_best() {
        let (mut worst, mut n) = (0f64, 0);
        for sc in screens() {
            for l in layouts(1 << 4) {
                let (_, best) = truth(&l.discs(), room(&sc), 1 << 9);
                for a0 in [0f64, 0.6, 1.3, 2.4] {
                    let from = Cam { x: 0, y: 0, z: 1 << 16, c: (a0.cos() * ONE).round() as i64, s: (a0.sin() * ONE).round() as i64 };
                    let (_, z) = deck_turned(&sc, &l, from, false);
                    worst = worst.max(1. - z / best);
                    n += 1;
                }
            }
        }
        println!("the swipe against brute force: at most {:.4}% short over {n} swipes (a tie is within {:.4}%)", worst * 100., camera::TURN_TIE * 100.);
        // Short only by a tie: a turn nearer the camera's own that fits within `TURN_TIE` (a quarter pixel across the widest screen), taken by design.
        assert!(worst < camera::TURN_TIE + 1. / ((1 << 20) as f64), "the swipe lands {:.4}% short of the brute-force best", worst * 100.);
    }

    /// The Pro's deck as its vault held it on 2026-11-15 (`map.place.*`: settings, Mahere, Clock, Photon, Lumis; `map.view`'s turn), read with `store get`.
    /// The map stored on the Pro then was from before e3b00a55 (its capsule has the console line "the best turn gains" but not "searched in"): the extent's middle, x⁴ / (1 + x⁴) of the way.
    /// The swipe now lands on the brute-force best from every turn; the Pro's map lands short, as printed.
    #[test]
    fn the_pro_deck() {
        let sc = screens().into_iter().nth(1).unwrap();
        let l = Layout { xs: vec![744320, 738498, 625547, 574699, 706301], ys: vec![-395786, -615761, -502759, -677145, -806154], rs: vec![336, 336, 280, 332, 381] };
        let (ta, best) = truth(&l.discs(), room(&sc), 1 << 11);
        let deg = |a: f64| (a.to_degrees() % 180. + 180.) % 180.;
        println!("the Pro's deck: the brute-force best at {:.2} degrees, zoom {best:.0}", deg(ta));
        for (c, s) in [(-16336, -1249), (16384, 0), (14379, 7853), (5925, 15275), (-6620, 14987), (-12530, 10557)] {
            let from = Cam { x: 661603, y: -587342, z: 1 << 16, c, s };
            let a0 = (s as f64).atan2(c as f64);
            let (to, z) = deck_turned(&sc, &l, from, false);
            let (old, oz) = deck_turned(&sc, &l, from, true);
            let a = |c: Cam| (c.s as f64).atan2(c.c as f64);
            println!("  from {:5.1} degrees: now {:.2} degrees, {:+.4}% of the best; the Pro's map {:.2} degrees, {:+.2}%", deg(a0), deg(a(to)), (z / best - 1.) * 100., deg(a(old)), (oz / best - 1.) * 100.);
            assert!(z >= best * (1. - 1. / ((1 << 16) as f64)), "from {a0}: {z} under the best {best}");
        }
    }

    /// A camera as a complex similarity: the world point under screen offset f is x + f·q, q = e^(−(L + iθ)).
    fn under(x: (f64, f64), l: f64, a: f64, f: (f64, f64)) -> (f64, f64) {
        let m = (-l).exp();
        let q = (m * a.cos(), -m * a.sin());
        (x.0 + f.0 * q.0 - f.1 * q.1, x.1 + f.0 * q.1 + f.1 * q.0)
    }

    /// A flight from rest, frame by frame as `Map::step_cam` steps it: the zoom and the turn left in one proportion every frame, the one screen point both cameras show alike showing the same world point every frame, and the camera at the target at the end.
    #[test]
    fn flight_is_one_spiral() {
        // From a camera to the deck's fit: a 50 degree turn, the zoom halved, the centre far off.
        let (x0, l0, a0) = ((310_000., -95_000.), 0.4, 1.1);
        let (x1, l1, a1) = ((-120_000., 260_000.), 0.4 - LN_2, 1.1 - 50f64.to_radians());
        let d = (x0.0 - x1.0, x0.1 - x1.1);
        let (sp, po, pv) = Spiral::start(d, (0., 0.), l0 - l1, a0 - a1, 0., 0.);
        assert!(po.0.abs() < 1e-6 && po.1.abs() < 1e-6 && pv == (0., 0.));
        // The pivot: x₀ + f·q₀ = x₁ + f·q₁.
        let q = |l: f64, a: f64| ((-l).exp() * a.cos(), -(-l).exp() * a.sin());
        let (q0, q1) = (q(l0, a0), q(l1, a1));
        let m = (q0.0 - q1.0, q0.1 - q1.1);
        let mm = m.0 * m.0 + m.1 * m.1;
        let dx = (x1.0 - x0.0, x1.1 - x0.1);
        let f = ((dx.0 * m.0 + dx.1 * m.1) / mm, (dx.1 * m.0 - dx.0 * m.1) / mm);
        let p = under(x0, l0, a0, f);
        let off = [po.0, po.1, l0 - l1, a0 - a1];
        for t in 1..1 << 6 {
            let s: Vec<(f64, f64)> = (0..4).map(|i| camera::spring_at(off[i], 0., t, LN_2)).collect();
            assert!((s[2].0 / off[2] - s[3].0 / off[3]).abs() < 1e-12, "zoom and turn apart at frame {t}");
            let (co, _) = sp.centre(s[0], s[1], s[2], s[3]);
            let x = (x1.0 + co.0, x1.1 + co.1);
            let w = under(x, l1 + s[2].0, a1 + s[3].0, f);
            assert!((w.0 - p.0).abs() < 1e-6 && (w.1 - p.1).abs() < 1e-6, "the pivot moved at frame {t}: {w:?} against {p:?}");
        }
        let s: Vec<(f64, f64)> = (0..4).map(|i| camera::spring_at(off[i], 0., 1 << 7, LN_2)).collect();
        let (co, cv) = sp.centre(s[0], s[1], s[2], s[3]);
        assert!(co.0.abs() < 1e-9 && co.1.abs() < 1e-9 && cv.0.abs() < 1e-9 && cv.1.abs() < 1e-9);
    }

    /// A flight turned round mid-way (a second tap) keeps the camera's place and speed: the new spiral starts where the old one is, at its speed.
    #[test]
    fn flight_turned_round_keeps_its_speed() {
        let off = [0., 0., 0.9, -0.7];
        let (sp, po, pv) = Spiral::start((200_000., 50_000.), (0., 0.), off[2], off[3], 0., 0.);
        let off = [po.0, po.1, off[2], off[3]];
        let s: Vec<(f64, f64)> = (0..4).map(|i| camera::spring_at(off[i], [pv.0, pv.1, 0., 0.][i], 7, LN_2)).collect();
        let (co, cv) = sp.centre(s[0], s[1], s[2], s[3]);
        // A new target, 30 000 off the old one's centre, its zoom and turn elsewhere.
        let (nd, nl, na) = ((co.0 - 30_000., co.1 + 12_000.), s[2].0 + 0.3, s[3].0 - 0.4);
        let (sp2, po2, pv2) = Spiral::start(nd, cv, nl, na, s[2].1, s[3].1);
        let (c2, v2) = sp2.centre((po2.0, pv2.0), (po2.1, pv2.1), (nl, s[2].1), (na, s[3].1));
        assert!((c2.0 - nd.0).abs() < 1e-6 && (c2.1 - nd.1).abs() < 1e-6, "the centre jumped");
        assert!((v2.0 - cv.0).abs() < 1e-6 && (v2.1 - cv.1).abs() < 1e-6, "the speed jumped: {v2:?} against {cv:?}");
    }

    /// With no zoom or turn to go the centre rides its own spring in a line; a hair of either and the spiral's path is that line to within a hair: no step where the pivot is dropped.
    #[test]
    fn spiral_meets_the_line() {
        let d = (400_000., -300_000.);
        let (line, lo, lv) = Spiral::start(d, (0., 0.), 0., 0., 0., 0.);
        assert!(line.k == (0., 0.) && lo == d && lv == (0., 0.));
        let w = 1e-9;
        let (sp, po, pv) = Spiral::start(d, (0., 0.), w, w, 0., 0.);
        for t in 0..1 << 5 {
            let s: Vec<(f64, f64)> = [po.0, po.1, w, w].iter().zip([pv.0, pv.1, 0., 0.]).map(|(&o, v)| camera::spring_at(o, v, t, LN_2)).collect();
            let (co, _) = sp.centre(s[0], s[1], s[2], s[3]);
            let (lx, ly) = (camera::spring_at(d.0, 0., t, LN_2).0, camera::spring_at(d.1, 0., t, LN_2).0);
            assert!((co.0 - lx).abs() < 1. && (co.1 - ly).abs() < 1., "frame {t}: {co:?} against the line's ({lx}, {ly})");
        }
    }

    /// The pack's start, as the map makes it (`Map::pack_deck`): the deck's fit at the turn `a` (`camera::fit_at`), each centre in pixels from the room's centre in the turned frame, the radii in world units ×256, the fit's zoom in pixels a world unit ×256.
    fn pack_start(l: &Layout, s: &Screen, a: f64) -> (Vec<f64>, Vec<(f64, f64)>, f64, Room) {
        let room = Room { half_w: s.w as f64 * 0.5, radius: s.ar as f64 };
        let (c, sn) = (a.cos(), a.sin());
        let discs: Vec<Disc> = (0..l.xs.len()).map(|i| (l.xs[i] as f64, l.ys[i] as f64, (l.rs[i] << 8) as f64)).collect();
        let (wx, wy, z) = camera::fit_at(&discs, c, sn, room);
        let k0 = z / (1u64 << 24) as f64;
        let (cu, cv) = (c * wx - sn * wy, sn * wx + c * wy);
        let p = discs.iter().map(|&(x, y, _)| (k0 * (c * x - sn * y - cu), k0 * (sn * x + c * y - cv))).collect();
        (discs.iter().map(|d| d.2).collect(), p, k0, room)
    }

    /// Which walls a pack touches (within a sixteenth of a pixel): the left edge, the right edge, the big circle's arc above its centre, below it.
    fn walls_touched(r: &[f64], p: &[(f64, f64)], k: f64, room: Room) -> [bool; 4] {
        let near = 1. / 16.;
        let mut w = [false; 4];
        for i in 0..r.len() {
            let rho = k * r[i];
            w[0] |= p[i].0 - rho + room.half_w < near;
            w[1] |= room.half_w - p[i].0 - rho < near;
            let d = (p[i].0 * p[i].0 + p[i].1 * p[i].1).sqrt();
            let on = room.radius - d - rho < near;
            w[2] |= on && p[i].1 < 0.;
            w[3] |= on && p[i].1 > 0.;
        }
        w
    }

    /// The pack never overlaps (circle on circle, circle past a wall: a 256th of a pixel at most), every circle touches a neighbour or a wall (a sixteenth of a pixel, `jam::LOOSE`), and it is never smaller than the fit it started from; on random decks of 2 to 9 circles, both screens, three turns.
    #[test]
    fn pack_never_overlaps_and_touches() {
        let (mut gain, mut n, mut most_sweeps, mut most_trials, mut loose) = (0f64, 0, 0, 0, 0);
        let mut sides = [0u32; 4];
        let t0 = std::time::Instant::now();
        for s in &screens() {
            for l in layouts(256) {
                for a in [0., 0.7, 2.3] {
                    let (r, mut p, k0, room) = pack_start(&l, s, a);
                    let got = jam::pack(&r, &mut p, k0, room, &mut vec![(0., 0.); 2 * r.len()]);
                    let over = jam::overlap(&r, &p, got.k, room);
                    assert!(over <= 1. / 256., "an overlap of {over} pixels ({} circles, {}x{})", r.len(), s.w, s.h);
                    for i in 0..r.len() {
                        let g = jam::gap(&r, &p, got.k, room, i);
                        assert!(g <= 1. / 16. + 1. / 256., "circle {i} of {} is {g} pixels from everything", r.len());
                    }
                    assert!(got.k >= k0, "smaller than the fit");
                    let w = walls_touched(&r, &p, got.k, room);
                    for k in 0..4 {
                        sides[k] += w[k] as u32;
                    }
                    gain += (got.k / k0).ln();
                    n += 1;
                    most_sweeps = most_sweeps.max(got.sweeps);
                    most_trials = most_trials.max(got.trials);
                    loose += got.loose;
                }
            }
        }
        let el = t0.elapsed();
        println!("pack: A#{n} decks, the zoom A#{:.3}x the fit's on average (geometric), at most A#{most_trials} zooms tried and A#{most_sweeps} sweeps a deck, A#{loose} rattlers moved; walls touched (left, right, top arc, bottom arc) {sides:?} of A#{n}; A#{} us a deck on the host", (gain / n as f64).exp(), el.as_micros() / n as u128);
    }

    /// No count of circles is fixed (owner, 2026-12-03: the Pro had 16 kists and the map held 16 circles with settings, so the newest had none): decks of A#19 to A#64 circles fit and pack as the small ones do, no overlap, nothing loose, never smaller than the fit.
    #[test]
    fn large_decks_fit_and_pack() {
        let mut g = Rng(0x6c61_7267_6520_6465);
        for s in &screens() {
            for n in [19usize, 32, 64] {
                let mut l = Layout { xs: vec![], ys: vec![], rs: vec![] };
                let mut tries = 0;
                while l.xs.len() < n && tries < 1 << 16 {
                    tries += 1;
                    let (x, y, r) = ((g.unit() - 0.5) * 4000., (g.unit() - 0.5) * 4000., 40. + g.unit() * 200.);
                    let r = r as i64;
                    if (0..l.xs.len()).all(|j| {
                        let (dx, dy) = (x - l.xs[j] as f64 / 256., y - l.ys[j] as f64 / 256.);
                        (dx * dx + dy * dy).sqrt() >= (r + l.rs[j]) as f64
                    }) {
                        l.xs.push((x * 256.) as i64);
                        l.ys.push((y * 256.) as i64);
                        l.rs.push(r);
                    }
                }
                assert_eq!(l.xs.len(), n, "the layout's circles placed");
                let (r, mut p, k0, room) = pack_start(&l, s, 0.7);
                assert!(jam::overlap(&r, &p, k0, room) <= 1. / 256., "the fit of A#{n} circles leaves the room");
                let got = jam::pack(&r, &mut p, k0, room, &mut vec![(0., 0.); 2 * n]);
                assert!(jam::overlap(&r, &p, got.k, room) <= 1. / 256., "the pack of A#{n} circles overlaps");
                assert!(got.k >= k0, "the pack of A#{n} circles is smaller than the fit");
                println!("A#{n} circles on {}x{}: the pack A#{:.3}x the fit, A#{} zooms tried, A#{} rattlers", s.w, s.h, got.k / k0, got.trials, got.loose);
            }
        }
    }

    /// The same deck packs the same, bit for bit (a fixed order, no randomness), and a packed deck packed again stays where it is to within a sixteenth of a pixel.
    #[test]
    fn pack_is_deterministic() {
        for s in &screens() {
            for l in layouts(64) {
                let (r, p0, k0, room) = pack_start(&l, s, 0.3);
                let (mut p, mut q) = (p0.clone(), p0.clone());
                let a = jam::pack(&r, &mut p, k0, room, &mut vec![(0., 0.); 2 * r.len()]);
                let b = jam::pack(&r, &mut q, k0, room, &mut vec![(0., 0.); 2 * r.len()]);
                assert!(a.k.to_bits() == b.k.to_bits() && p.iter().zip(&q).all(|(x, y)| x.0.to_bits() == y.0.to_bits() && x.1.to_bits() == y.1.to_bits()), "two packs of one deck differ");
            }
        }
    }

    /// The 8a's deck as its map logged it on 2026-11-21 (`map: deck: from ... circles`, x and y world ×256, r world units), at its turn: the pack's zoom against the fit's, the walls it touches, and the host's time.
    #[test]
    fn the_8a_deck() {
        let c: [(i64, i64, i64); 12] = [(765149, -713735, 115), (958280, -685932, 109), (1024100, -783557, 203), (816503, -679874, 122), (840028, -899779, 83), (891443, -856861, 176), (892508, -667400, 154), (756336, -802752, 120), (804478, -851950, 146), (870413, -758901, 210), (969690, -859342, 127), (741217, -755728, 70)];
        let l = Layout { xs: c.iter().map(|v| v.0).collect(), ys: c.iter().map(|v| v.1).collect(), rs: c.iter().map(|v| v.2).collect() };
        let s = &screens()[0];
        let (r, mut p, k0, room) = pack_start(&l, s, (15992f64).atan2(3562.));
        let t0 = std::time::Instant::now();
        let got = jam::pack(&r, &mut p, k0, room, &mut vec![(0., 0.); 2 * r.len()]);
        let el = t0.elapsed();
        assert!(jam::overlap(&r, &p, got.k, room) <= 1. / 256.);
        println!("the 8a's deck: zoom A#{:.4}x the fit's (fit G#{:X}, pack G#{:X} Q16), A#{} zooms tried, A#{} sweeps, pressure at the jam A#{:.4} px, A#{} rattlers; walls {:?}; A#{} us on the host", got.k / k0, (k0 * 65536. * 256.) as i64, (got.k * 65536. * 256.) as i64, got.trials, got.sweeps, got.pressure, got.loose, walls_touched(&r, &p, got.k, room), el.as_micros());
        for i in 0..r.len() {
            println!("  circle A#{i}: at ({:.2}, {:.2}) px, radius {:.2} px, gap {:.4} px", p[i].0, p[i].1, got.k * r[i], jam::gap(&r, &p, got.k, room, i));
        }
        let arc = |below: bool| (0..r.len()).filter(|&i| (p[i].1 > 0.) == below).map(|i| room.radius - (p[i].0 * p[i].0 + p[i].1 * p[i].1).sqrt() - got.k * r[i]).fold(f64::MAX, f64::min);
        println!("  the big circle: A#{:.2} px above, A#{:.2} px below", arc(false), arc(true));
        // The largest empty circle inside the room (a grid of 2 px): the void the pack left.
        let mut hole = 0f64;
        for gy in -(room.radius as i64)..(room.radius as i64) {
            if gy % 2 != 0 { continue; }
            for gx in -(room.half_w as i64)..(room.half_w as i64) {
                if gx % 2 != 0 { continue; }
                let (x, y) = (gx as f64, gy as f64);
                let mut m = (room.half_w - x.abs()).min(room.radius - (x * x + y * y).sqrt());
                for i in 0..r.len() { m = m.min(((x - p[i].0).powi(2) + (y - p[i].1).powi(2)).sqrt() - got.k * r[i]); }
                hole = hole.max(m);
            }
        }
        println!("  the largest hole: radius A#{hole:.1} px (the smallest circle A#{:.1} px)", r.iter().fold(f64::MAX, |a, &b| a.min(b)) * got.k);
    }
}

/// The deck's undo on the host: payloads/map/src/steps.rs itself, driven by the edges the map's loop gives it (a finger down, a finger up, a motion's end) and by Back and Again.
#[cfg(test)]
mod steps_tests {
    use super::steps::{Did, Edge, Stood, Steps};

    /// A deck for the test: a place for each circle and the camera, as numbers.
    #[derive(Clone, PartialEq, Debug)]
    struct Deck {
        circles: Vec<i64>,
        cam: i64,
    }
    impl Stood for Deck {
        fn same(&self, other: &Self) -> bool {
            self == other
        }
        fn did(from: &Self, to: &Self, pack: bool) -> Did {
            if pack {
                Did::Pack
            } else if from.circles != to.circles {
                Did::Move
            } else {
                Did::Zoom
            }
        }
    }
    fn deck(a: i64, b: i64, cam: i64) -> Deck {
        Deck { circles: vec![a, b], cam }
    }

    /// The map's loop as the undo sees it: the deck on the glass, and the edges the loop calls at.
    struct Bench {
        s: Steps<Deck>,
        deck: Deck,
    }
    impl Bench {
        fn new(deck: Deck) -> Bench {
            Bench { s: Steps::default(), deck }
        }
        /// A finger lands.
        fn down(&mut self) {
            self.s.edge(self.deck.clone(), Edge::Down);
        }
        /// The fingers take the deck to `to`.
        fn drag(&mut self, to: Deck) {
            self.s.gesture = true;
            self.deck = to;
        }
        /// One of several fingers lifts.
        fn up_one(&mut self) {
            self.s.edge(self.deck.clone(), Edge::Up);
        }
        /// The last finger lifts: with the deck still coasting the lift alone, else its rest too.
        fn lift(&mut self, coasting: bool) {
            self.s.edge(self.deck.clone(), if coasting { Edge::Up } else { Edge::Rest });
        }
        /// The deck coasts to `to` and rests there.
        fn coast(&mut self, to: Deck) {
            self.deck = to;
            self.s.edge(self.deck.clone(), Edge::Rest);
        }
        /// One drag by one finger, at rest at its lift.
        fn gesture(&mut self, to: Deck) {
            self.down();
            self.drag(to);
            self.lift(false);
        }
        /// A still tap on the plane that moves nothing.
        fn tap(&mut self) {
            self.down();
            self.lift(false);
        }
        /// Back's tap: its finger lands, the step is taken at its lift, the deck travels there and rests.
        fn back(&mut self) -> Option<(Deck, Did)> {
            self.down();
            let r = self.s.back(self.deck.clone());
            if let Some((to, _)) = &r {
                self.deck = to.clone();
            }
            self.s.edge(self.deck.clone(), Edge::Rest);
            r
        }
        /// Again's swipe, likewise.
        fn again(&mut self) -> Option<(Deck, Did)> {
            self.down();
            let r = self.s.again(self.deck.clone());
            if let Some((to, _)) = &r {
                self.deck = to.clone();
            }
            self.s.edge(self.deck.clone(), Edge::Rest);
            r
        }
        fn back_to(&mut self) -> Option<Deck> {
            self.back().map(|r| r.0)
        }
        fn again_to(&mut self) -> Option<Deck> {
            self.again().map(|r| r.0)
        }
    }

    /// Three drags, each at rest at its lift: Back walks all three and stops, Again walks them forward.
    #[test]
    fn back_walks_every_gesture() {
        let (a, b, c, d) = (deck(0, 0, 0), deck(1, 0, 0), deck(1, 2, 0), deck(1, 2, 3));
        let mut m = Bench::new(a.clone());
        m.gesture(b.clone());
        m.gesture(c.clone());
        m.gesture(d.clone());
        assert_eq!(m.back_to(), Some(c.clone()));
        assert_eq!(m.back_to(), Some(b.clone()));
        assert_eq!(m.back_to(), Some(a.clone()));
        assert_eq!(m.back_to(), None);
        assert_eq!(m.again_to(), Some(b));
        assert_eq!(m.again_to(), Some(c));
        assert_eq!(m.again_to(), Some(d));
        assert_eq!(m.again_to(), None);
    }

    /// A drag let go coasting is two edges, the lift and the fling's end: Back goes to where the finger lifted, then to before the drag.
    #[test]
    fn a_fling_is_the_lift_and_its_end() {
        let (a, b, c) = (deck(0, 0, 0), deck(0, 0, 4), deck(0, 0, 9));
        let mut m = Bench::new(a.clone());
        m.down();
        m.drag(b.clone());
        m.lift(true);
        m.coast(c);
        assert_eq!(m.back_to(), Some(b));
        assert_eq!(m.back_to(), Some(a));
        assert_eq!(m.back_to(), None);
    }

    /// Fingers added and lifted within one session are edges: a drag, a second finger's pinch, one finger lifted, a drag on.
    #[test]
    fn every_finger_down_and_up_is_an_edge() {
        let (a, b, c, d) = (deck(0, 0, 0), deck(5, 0, 0), deck(5, 0, 7), deck(6, 0, 7));
        let mut m = Bench::new(a.clone());
        m.down();
        m.drag(b.clone());
        m.down();
        m.drag(c.clone());
        m.up_one();
        m.drag(d);
        m.lift(false);
        assert_eq!(m.back_to(), Some(c));
        assert_eq!(m.back_to(), Some(b));
        assert_eq!(m.back_to(), Some(a));
        assert_eq!(m.back_to(), None);
    }

    /// Edges with the deck as it was add nothing: taps between gestures take no level from Back.
    #[test]
    fn taps_take_no_level() {
        let (a, b, c) = (deck(0, 0, 0), deck(1, 0, 0), deck(1, 1, 0));
        let mut m = Bench::new(a.clone());
        m.tap();
        assert_eq!(m.back_to(), None);
        m.gesture(b.clone());
        for _ in 0..1 << 4 {
            m.tap();
        }
        m.gesture(c);
        for _ in 0..1 << 4 {
            m.tap();
        }
        assert_eq!(m.back_to(), Some(b));
        assert_eq!(m.back_to(), Some(a));
        assert_eq!(m.back_to(), None);
    }

    /// Back and Again move along the steps and add none; a new gesture after a Back lets go of what Again held and keeps what is behind.
    #[test]
    fn back_adds_nothing_and_a_gesture_ends_again() {
        let (a, b, c, e) = (deck(0, 0, 0), deck(1, 0, 0), deck(1, 1, 0), deck(8, 8, 8));
        let mut m = Bench::new(a.clone());
        m.gesture(b.clone());
        m.gesture(c.clone());
        assert_eq!(m.back_to(), Some(b.clone()));
        assert_eq!(m.again_to(), Some(c.clone()));
        assert_eq!(m.back_to(), Some(b.clone()));
        assert_eq!(m.back_to(), Some(a.clone()));
        assert_eq!(m.again_to(), Some(b.clone()));
        m.gesture(e);
        assert_eq!(m.again_to(), None);
        assert_eq!(m.back_to(), Some(b));
        assert_eq!(m.back_to(), Some(a));
        assert_eq!(m.back_to(), None);
    }

    /// The helm's pack: set going by a swipe, its finger lifting while the circles travel (the deck taken as where it is headed), then its rest. One step, a pack.
    #[test]
    fn a_pack_is_one_step() {
        let (a, b, p) = (deck(0, 0, 0), deck(3, 0, 0), deck(7, 7, 7));
        let mut m = Bench::new(a.clone());
        m.gesture(b.clone());
        m.down();
        m.s.gesture = true;
        m.s.pack = true;
        m.deck = p.clone();
        m.lift(true);
        m.coast(p.clone());
        assert_eq!(m.back(), Some((b.clone(), Did::Pack)));
        assert_eq!(m.back_to(), Some(a));
        assert_eq!(m.back_to(), None);
        assert_eq!(m.again_to(), Some(b));
        assert_eq!(m.again(), Some((p, Did::Pack)));
    }

    /// A finger that catches a fling: the place it was caught is an edge.
    #[test]
    fn a_fling_caught_is_an_edge() {
        let (a, b, c) = (deck(0, 0, 0), deck(0, 0, 4), deck(0, 0, 6));
        let mut m = Bench::new(a.clone());
        m.down();
        m.drag(b.clone());
        m.lift(true);
        m.deck = c;
        m.tap();
        assert_eq!(m.back_to(), Some(b));
        assert_eq!(m.back_to(), Some(a));
        assert_eq!(m.back_to(), None);
    }

    /// A motion that is no gesture (a tap's flight) is no step: the start moves along with it, so the step before it is undone from where the flight landed.
    #[test]
    fn a_flight_is_no_step() {
        let (a, b, f, c) = (deck(0, 0, 0), deck(1, 0, 0), deck(1, 0, 5), deck(2, 0, 5));
        let mut m = Bench::new(a.clone());
        m.gesture(b);
        m.down();
        m.deck = f.clone();
        m.lift(true);
        m.coast(f.clone());
        m.gesture(c);
        assert_eq!(m.back_to(), Some(f));
        assert_eq!(m.back_to(), Some(a));
        assert_eq!(m.back_to(), None);
    }

    /// No ceiling: a long run of gestures is walked back whole.
    #[test]
    fn a_long_run_walks_back_whole() {
        let n = 1 << 10;
        let mut m = Bench::new(deck(0, 0, 0));
        for i in 1..=n {
            m.gesture(deck(i, 0, 0));
        }
        for i in (0..n).rev() {
            assert_eq!(m.back_to(), Some(deck(i, 0, 0)));
        }
        assert_eq!(m.back_to(), None);
    }
}
