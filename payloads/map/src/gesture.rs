//! Fingers and the content they move (docs/SHELL.md "Fingers and the content"; owner, 2026-12-12: "Should always track the release, not jump when you raise a finger."): the rule that the content's transform is continuous across every change in the set of fingers down.
//! While the set is unchanged the content follows it from a reference (the set's centroid and spread, taken with the content as it stood); when a finger lands or lifts the reference is taken again from the fingers now down, at their places now, so nothing steps.
//! Pure, so tools/deck-fit tests it on the host.

/// The contact slots the touch server keeps.
pub const SLOTS: usize = 16;
/// A contact slot as the map's loop keeps it: held, and its panel pixel.
pub type Spot = (bool, i64, i64);

/// A set of fingers as one: how many, their centroid, and their spread (the mean distance from the centroid), in panel pixels.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Pose {
    pub n: usize,
    pub x: f64,
    pub y: f64,
    pub spread: f64,
}

/// The pose of the fingers of `set` (bit s: slot s) at `at`.
pub fn pose(at: &[Spot; SLOTS], set: u16) -> Pose {
    let (mut n, mut sx, mut sy) = (0i64, 0i64, 0i64);
    for (id, spot) in at.iter().enumerate() {
        if set >> id & 1 != 0 {
            n += 1;
            sx += spot.1;
            sy += spot.2;
        }
    }
    // WHY: an empty set has no centroid, and the division below would be 0 / 0.
    // PROOF: `Hold::pass` gives up the reference on an empty set before it asks, so only a caller's own mistake reaches this, and it gets a pose that moves nothing.
    if n == 0 {
        return Pose { n: 0, x: 0., y: 0., spread: 0. };
    }
    // Each finger's offset from the centroid times n is whole: n·p less the sum.
    let mut far = 0.;
    for (id, spot) in at.iter().enumerate() {
        if set >> id & 1 != 0 {
            let (ox, oy) = ((n * spot.1 - sx) as f64, (n * spot.2 - sy) as f64);
            far += libm::sqrt(ox * ox + oy * oy);
        }
    }
    let k = n as f64;
    Pose { n: n as usize, x: sx as f64 / k, y: sy as f64 / k, spread: far / (k * k) }
}

/// Where the fingers stand against the reference: how many, the centroid's travel since it was taken, the spread now over the spread then (1 with one finger), and the centroid now.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Move {
    pub n: usize,
    pub dx: f64,
    pub dy: f64,
    pub ratio: f64,
    pub x: f64,
    pub y: f64,
}

/// What the fingers move.
pub trait Content {
    /// The reference is taken, the fingers at `at`: the content keeps what it is now as what `follow` measures from.
    fn anchor(&mut self, at: &Pose);
    /// The content set from what it was at the reference and the fingers' move since.
    /// True when it did not go all the way (an end of a page, a limit of a scale) or changed what it follows: the reference is taken again where the fingers are, so a turn back acts at once.
    fn follow(&mut self, m: &Move) -> bool;
}

/// The reference the content is measured against: the set of fingers it was taken from and their pose then.
#[derive(Clone, Copy)]
pub struct Hold {
    pub set: u16,
    pub at: Pose,
}

impl Hold {
    pub const fn new() -> Hold {
        Hold { set: 0, at: Pose { n: 0, x: 0., y: 0., spread: 0. } }
    }

    /// One pass of the loop: the fingers of `set` are at `cur`, and were at `prev` the pass before (those of them down then).
    /// The set unchanged, the content follows it.
    /// The set changed, the fingers that stayed first carry the content from where they were to where they are, and the reference is then taken from every finger now down: the content is the same before and after the taking, so a finger landed or lifted moves nothing.
    pub fn pass<C: Content>(&mut self, c: &mut C, prev: &[Spot; SLOTS], cur: &[Spot; SLOTS], set: u16) {
        if set == 0 {
            self.set = 0;
            return;
        }
        if set == self.set {
            self.go(c, cur);
            return;
        }
        // The fingers down both this pass and the one before.
        // WHY the look at `prev`: a pass that went another way round the loop (a helm's session, an app in front) leaves `self.set` from an older pass, and a finger of it may have lifted and landed again since.
        // PROOF: without it that finger's place in `prev` is not a place it was at, and the content would step by it.
        let was = prev.iter().enumerate().fold(0u16, |m, (id, p)| m | (p.0 as u16) << id);
        let stayed = set & self.set & was;
        if stayed != 0 {
            self.take(c, prev, stayed);
            self.go(c, cur);
        }
        self.take(c, cur, set);
    }

    fn take<C: Content>(&mut self, c: &mut C, at: &[Spot; SLOTS], set: u16) {
        self.set = set;
        self.at = pose(at, set);
        c.anchor(&self.at);
    }

    fn go<C: Content>(&mut self, c: &mut C, cur: &[Spot; SLOTS]) {
        let p = pose(cur, self.set);
        // WHY the floor of a pixel under each spread: fingers on one spot have no spread, and the ratio would be 0 / 0 or a division by 0.
        // PROOF: two contacts a pixel apart are closer than the controller tells apart, so the floor never alters a pinch a person makes.
        let ratio = if p.n >= 2 { p.spread.max(1.) / self.at.spread.max(1.) } else { 1. };
        let m = Move { n: p.n, dx: p.x - self.at.x, dy: p.y - self.at.y, ratio, x: p.x, y: p.y };
        if c.follow(&m) {
            self.at = p;
            c.anchor(&p);
        }
    }
}

/// The row of a page's content under a point of the glass: the point's row, less the band's top, plus the scroll.
pub fn row_under(scroll: f64, top: f64, y: f64) -> f64 {
    y - top + scroll
}

/// The scroll that puts the content row `row`, measured when the page was `ratio` times smaller, under the glass's row `y`, the band's top at `top`.
pub fn scroll_for(row: f64, ratio: f64, top: f64, y: f64) -> f64 {
    top + row * ratio - y
}

/// The samples a speed is taken over.
const SAMPLES: usize = 1 << 2;

/// How fast the content went under the fingers: its travel between the last touch reports the loop saw and the time between them by the touch driver's own clock (ferros_sys `touch::at`), so the speed at a lift is the fingers', whatever the passes took.
/// Until 2026-12-22 a pass's travel over the shown frames it took: a place had no time of its own, the controller reports twice a frame (240 a second, measured on komodo), and a pass counted as one frame held between half a frame's travel and a frame and a half's.
/// At the lift the fastest and the slowest sample are dropped and the rest averaged (owner, 2026-12-22: "sampling the last four frames at 120fps and dropping the fast and slowest, then averaging the middle"): the report as a finger peels off the glass, and one that came late, are the ones that go.
#[derive(Clone, Copy)]
pub struct Speed {
    moves: [(f64, f64, u64); SAMPLES],
}

impl Speed {
    pub const fn new() -> Speed {
        Speed { moves: [(0., 0., 0); SAMPLES] }
    }

    /// A sample: the content went (`dx`, `dy`) pixels in `ticks` of the timer.
    pub fn push(&mut self, dx: f64, dy: f64, ticks: u64) {
        // WHY: a pass with no time behind it (the pass a touch begins in: no place before it) says nothing of a speed, and its travel over 0 would be a division by 0.
        // PROOF: the deck's loop gives 0 for exactly that pass; kept, a flick of three passes would be read with a still sample in front of it.
        if ticks == 0 {
            return;
        }
        self.moves.rotate_left(1);
        self.moves[SAMPLES - 1] = (dx, dy, ticks);
    }

    /// The samples kept, oldest first (travel across and down in pixels, ticks; 0 ticks an empty slot): for the line the deck says at a lift.
    pub fn samples(&self) -> [(f64, f64, u64); SAMPLES] {
        self.moves
    }

    /// Pixels a shown frame, across and down, a frame being `frame` ticks: the samples kept, each its travel over its own time, without the fastest and the slowest when three or more are kept, averaged.
    pub fn get(&self, frame: f64) -> (f64, f64) {
        let (mut x, mut y, mut n) = (0., 0., 0u32);
        // The fastest and the slowest so far: (speed squared, across, down).
        let (mut fast, mut slow) = ((f64::NEG_INFINITY, 0., 0.), (f64::INFINITY, 0., 0.));
        for m in self.moves {
            // A slot nothing was pushed into (`push` keeps no sample of no time).
            if m.2 == 0 {
                continue;
            }
            let (vx, vy) = (m.0 / m.2 as f64, m.1 / m.2 as f64);
            let v = vx * vx + vy * vy;
            if v > fast.0 {
                fast = (v, vx, vy);
            }
            if v < slow.0 {
                slow = (v, vx, vy);
            }
            x += vx;
            y += vy;
            n += 1;
        }
        // Three or more: the two ends leave the sum (of equal samples, two of them).
        if n >= 3 {
            x -= fast.1 + slow.1;
            y -= fast.2 + slow.2;
            n -= 2;
        }
        // WHY: no sample has been kept since the touch began, and the division would be by 0.
        // PROOF: a tap lifts with nothing pushed; it has no speed.
        if n == 0 {
            return (0., 0.);
        }
        (x / n as f64 * frame, y / n as f64 * frame)
    }
}

/// Hard round things knocking each other (owner, 2026-12-23: "we either make proper momentum transfer with sizes or we don't do it. a tiny pck thrown thru a big stack knocks everything out of the way"; "a teency puck can destroy a big ass kist").
/// `p` the centres, `v` each one's speed a frame, `r` the radii, all in one unit; `air` the gap kept between two rims.
/// A thing's mass is its area, the radius squared. Two that overlap are set apart along the line between their centres, each by the other's share of the two masses, so the heavy one gives way least; and if they were closing, they trade momentum along that line as two hard balls do, none of it lost: the sum of mass times speed is the same after as before, and so is the sum of mass times speed squared.
/// `moved` is set for each one touched. Eight rounds at most, as the deck's push has, for a chain of touching things.
pub fn knock(p: &mut [(f64, f64)], v: &mut [(f64, f64)], r: &[f64], air: f64, moved: &mut [bool]) {
    for _ in 0..8 {
        let mut any = false;
        for a in 0..p.len() {
            for b in a + 1..p.len() {
                let (dx, dy) = (p[b].0 - p[a].0, p[b].1 - p[a].1);
                let want = r[a] + r[b] + air;
                let d2 = dx * dx + dy * dy;
                if d2 >= want * want {
                    continue;
                }
                any = true;
                let d = libm::sqrt(d2);
                // WHY: two centres on one point have no line between them, and the division would make every place of both not a number; they part along x, as the deck's push parts them.
                let (ux, uy) = if d > 0. { (dx / d, dy / d) } else { (1., 0.) };
                let (ma, mb) = (r[a] * r[a], r[b] * r[b]);
                // Each one's share is the other's mass over both: the light one moves most.
                let (sa, sb) = (mb / (ma + mb), ma / (ma + mb));
                let gap = want - d;
                p[a] = (p[a].0 - ux * gap * sa, p[a].1 - uy * gap * sa);
                p[b] = (p[b].0 + ux * gap * sb, p[b].1 + uy * gap * sb);
                // How fast they close along the line; parting already, they keep their speeds.
                let vn = (v[b].0 - v[a].0) * ux + (v[b].1 - v[a].1) * uy;
                if vn < 0. {
                    let j = -2. * vn;
                    v[a] = (v[a].0 - ux * j * sa, v[a].1 - uy * j * sa);
                    v[b] = (v[b].0 + ux * j * sb, v[b].1 + uy * j * sb);
                }
                moved[a] = true;
                moved[b] = true;
            }
        }
        if !any {
            break;
        }
    }
}

/// A finger that lifted from the plane, going on (owner, 2026-12-22: "the finger motion continues and subtracts one pixel per frame from the velocity (or adds, if it's negative)"; "if the first finger is moving at ten ... and the other is at fifteen, it goes 14,13,12,11,10,10,10,10 upon second finger up"): where it is on the glass and how fast it goes, in pixels and pixels a shown frame.
/// The plane follows it with the fingers still down as if it were one of them, so the move, the zoom and the turn they were making together all carry on and die away together; with none down it is the fling.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Ghost {
    pub x: f64,
    pub y: f64,
    pub vx: f64,
    pub vy: f64,
}

impl Ghost {
    /// `frames` shown frames on: its speed brought toward (`ax`, `ay`), the speed of the fingers still down (nought with none), by `friction` pixels a frame each frame, then moved at it. Whether it still goes its own way: false once it goes as they do, when it is one finger with them and no more use.
    pub fn step(&mut self, ax: f64, ay: f64, frames: f64, friction: f64) -> bool {
        let (dx, dy) = (self.vx - ax, self.vy - ay);
        let m = libm::sqrt(dx * dx + dy * dy);
        let cut = friction * frames;
        // WHY: friction ends at the fingers' own speed; past it the ghost would be pushed the other way and never settle.
        // PROOF: at 10.5 against 10 with a pixel a frame of friction, the step without this leaves it at 9.5, then 10.5 again, for good.
        let own = m > cut;
        (self.vx, self.vy) = if own { (ax + dx * (m - cut) / m, ay + dy * (m - cut) / m) } else { (ax, ay) };
        self.x += self.vx * frames;
        self.y += self.vy * frames;
        own
    }
}

/// The best-fit similarity between the same fingers at two times, in the integers the deck's camera is moved by: the centroid before and after (whole pixels, to the nearest), the spread before and after as the fingers' mean distance across their centroid in sixteenths of a pixel (two fingers: the distance between them), and the turn as the sums of the dot and the cross of each finger's offset from the centroid before and after, with their length.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Fit {
    pub from: (i64, i64),
    pub to: (i64, i64),
    pub d0: i64,
    pub d1: i64,
    pub dot: i64,
    pub cross: i64,
    pub len: i64,
}

/// The fit over `n` fingers, `before[i]` and `after[i]` the same finger; `n` at least 1 (the deck's loop asks only with fingers in both passes).
pub fn fit(before: &[(i64, i64)], after: &[(i64, i64)]) -> Fit {
    let n = before.len() as i64;
    let sum = |ps: &[(i64, i64)]| ps.iter().fold((0i64, 0i64), |s, p| (s.0 + p.0, s.1 + p.1));
    let (s0, s1) = (sum(before), sum(after));
    // To the nearest pixel; panel coordinates are never negative, so the division rounds one way.
    let mid = |s: (i64, i64)| ((2 * s.0 + n) / (2 * n), (2 * s.1 + n) / (2 * n));
    let (mut far0, mut far1, mut dot, mut cross) = (0., 0., 0i64, 0i64);
    for (p, q) in before.iter().zip(after) {
        // Offsets from the centroids times n, whole.
        let (ax, ay) = (n * p.0 - s0.0, n * p.1 - s0.1);
        let (bx, by) = (n * q.0 - s1.0, n * q.1 - s1.1);
        far0 += libm::sqrt((ax * ax + ay * ay) as f64);
        far1 += libm::sqrt((bx * bx + by * by) as f64);
        dot += ax * bx + ay * by;
        cross += ax * by - ay * bx;
    }
    // Twice the mean distance from the centroid, in sixteenths: each sum is n times the distances' sum, so over n².
    let across = |far: f64| libm::round(far * 32. / (n * n) as f64) as i64;
    let len = libm::round(libm::sqrt((dot as f64) * (dot as f64) + (cross as f64) * (cross as f64))) as i64;
    Fit { from: mid(s0), to: mid(s1), d0: across(far0), d1: across(far1), dot, cross, len }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A plane that pans and zooms about the fingers, as the rule says: its offset and its scale's logarithm, and the references' values.
    struct Plane {
        x: f64,
        y: f64,
        log: f64,
        base: (f64, f64, f64),
        at: (f64, f64),
        anchors: usize,
    }
    impl Plane {
        fn new() -> Plane {
            Plane { x: 0., y: 0., log: 0., base: (0., 0., 0.), at: (0., 0.), anchors: 0 }
        }
        /// The glass point a content point shows at.
        fn show(&self, p: (f64, f64)) -> (f64, f64) {
            let k = libm::exp2(self.log);
            (self.x + p.0 * k, self.y + p.1 * k)
        }
        /// The content point under a glass point.
        fn under(&self, g: (f64, f64)) -> (f64, f64) {
            let k = libm::exp2(self.log);
            ((g.0 - self.x) / k, (g.1 - self.y) / k)
        }
    }
    impl Content for Plane {
        fn anchor(&mut self, at: &Pose) {
            self.base = (self.x, self.y, self.log);
            self.at = (at.x, at.y);
            self.anchors += 1;
        }
        fn follow(&mut self, m: &Move) -> bool {
            // The content point under the reference's centroid goes under the centroid now, the scale by the spread.
            self.log = self.base.2 + libm::log2(m.ratio);
            self.x = m.x - (self.at.0 - self.base.0) * m.ratio;
            self.y = m.y - (self.at.1 - self.base.1) * m.ratio;
            false
        }
    }

    fn spots(ps: &[(usize, i64, i64)]) -> ([Spot; SLOTS], u16) {
        let mut at = [(false, 0, 0); SLOTS];
        let mut set = 0u16;
        for &(id, x, y) in ps {
            at[id] = (true, x, y);
            set |= 1 << id;
        }
        (at, set)
    }

    /// A touch played pass by pass: each entry the fingers down in that pass.
    fn play<C: Content>(c: &mut C, passes: &[&[(usize, i64, i64)]], mut each: impl FnMut(&C, usize)) {
        let mut hold = Hold::new();
        let mut prev = [(false, 0, 0); SLOTS];
        for (k, p) in passes.iter().enumerate() {
            let (cur, set) = spots(p);
            hold.pass(c, &prev, &cur, set);
            each(c, k);
            prev = cur;
        }
    }

    fn near(a: (f64, f64), b: (f64, f64)) -> bool {
        (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9
    }

    #[test]
    fn one_finger_is_its_travel_exactly() {
        let mut c = Plane::new();
        let path: [&[(usize, i64, i64)]; 5] = [&[(0, 500, 900)], &[(0, 503, 880)], &[(0, 510, 700)], &[(0, 400, 701)], &[(0, 399, 1500)]];
        play(&mut c, &path, |c, k| {
            let f = path[k][0];
            assert_eq!((c.x, c.y), ((f.1 - 500) as f64, (f.2 - 900) as f64), "pass {k}");
            assert_eq!(c.log, 0.);
        });
    }

    #[test]
    fn a_finger_landing_or_lifting_with_none_moving_moves_nothing() {
        let mut c = Plane::new();
        // One finger drags; a second lands; a third lands; the first lifts; the second lifts: the fingers that stay never move in those passes.
        let path: [&[(usize, i64, i64)]; 7] = [
            &[(0, 500, 900)],
            &[(0, 520, 800)],
            &[(0, 520, 800), (1, 900, 2000)],
            &[(0, 520, 800), (1, 900, 2000), (2, 100, 1500)],
            &[(1, 900, 2000), (2, 100, 1500)],
            &[(2, 100, 1500)],
            &[(2, 100, 1500)],
        ];
        let mut was = (0., 0., 0.);
        play(&mut c, &path, |c, k| {
            if k >= 2 {
                assert_eq!((c.x, c.y, c.log), was, "a step at pass {k}");
            }
            was = (c.x, c.y, c.log);
        });
        assert_eq!((c.x, c.y), (20., -100.));
    }

    #[test]
    fn a_lift_during_motion_takes_only_what_the_staying_fingers_moved() {
        let mut c = Plane::new();
        // Two fingers; in the pass the second lifts, the first has gone 7 right and 11 down since the pass before.
        let path: [&[(usize, i64, i64)]; 4] = [&[(0, 400, 1000), (1, 800, 1400)], &[(0, 410, 1010), (1, 810, 1410)], &[(0, 417, 1021)], &[(0, 420, 1030)]];
        let mut seen = [(0., 0.); 4];
        play(&mut c, &path, |c, k| seen[k] = (c.x, c.y));
        assert!(near(seen[1], (10., 10.)));
        // The pass of the lift: the content goes on by the staying finger's own travel, not back to anything measured from where that finger landed.
        assert!(near(seen[2], (17., 21.)), "{:?}", seen[2]);
        assert!(near(seen[3], (20., 30.)));
    }

    #[test]
    fn many_fingers_are_their_centroid_and_their_spread() {
        let mut c = Plane::new();
        // Three fingers moved as one, then spread to twice as far from their centroid about it.
        let a = [(0usize, 300i64, 600i64), (1, 900, 600), (2, 600, 1200)];
        let b = a.map(|(id, x, y)| (id, x + 40, y - 70));
        let cen = (640., 730.);
        let d = b.map(|(id, x, y)| (id, 2 * x - 640, 2 * y - 730));
        let path: [&[(usize, i64, i64)]; 3] = [&a, &b, &d];
        let mut under = (0., 0.);
        play(&mut c, &path, |c, k| {
            if k == 1 {
                assert!(near((c.x, c.y), (40., -70.)));
                assert_eq!(c.log, 0.);
                under = c.under(cen);
            }
            if k == 2 {
                assert!((c.log - 1.).abs() < 1e-9, "{}", c.log);
                // What was under the centroid is still under it, and every finger still has its own content point under it.
                assert!(near(c.under(cen), under));
            }
        });
        for (i, &(_, x, y)) in d.iter().enumerate() {
            let content = ((a[i].1) as f64, (a[i].2) as f64);
            assert!(near(c.show(content), (x as f64, y as f64)));
        }
    }

    #[test]
    fn a_swap_of_fingers_in_one_pass_moves_nothing() {
        let mut c = Plane::new();
        // The only finger lifts and another lands in the same pass: none stayed, so the reference is the new finger's and the content stays.
        let path: [&[(usize, i64, i64)]; 4] = [&[(0, 100, 100)], &[(0, 150, 160)], &[(1, 1000, 2000)], &[(1, 1001, 2002)]];
        let mut seen = [(0., 0.); 4];
        play(&mut c, &path, |c, k| seen[k] = (c.x, c.y));
        assert_eq!(seen[2], seen[1]);
        assert!(near(seen[3], (51., 62.)));
    }

    /// A page that only scrolls, between two ends, as the map's pages do: the row under the reference kept, an end stopping it and taking the reference again.
    struct Page {
        scroll: i64,
        max: i64,
        row: f64,
    }
    impl Content for Page {
        fn anchor(&mut self, at: &Pose) {
            self.row = row_under(self.scroll as f64, 0., at.y);
        }
        fn follow(&mut self, m: &Move) -> bool {
            let want = libm::round(scroll_for(self.row, 1., 0., m.y)) as i64;
            self.scroll = want.clamp(0, self.max);
            self.scroll != want
        }
    }

    #[test]
    fn a_page_scrolls_by_the_travel_and_turns_back_at_once_from_an_end() {
        let mut c = Page { scroll: 300, max: 1000, row: 0. };
        let path: [&[(usize, i64, i64)]; 6] = [&[(3, 600, 2000)], &[(3, 600, 1900)], &[(3, 600, 1000)], &[(3, 600, 400)], &[(3, 600, 410)], &[(3, 600, 500)]];
        let want = [300, 400, 1000, 1000, 990, 900];
        play(&mut c, &path, |c, k| assert_eq!(c.scroll, want[k], "pass {k}"));
    }

    #[test]
    fn a_page_under_several_fingers_follows_their_centroid() {
        let mut c = Page { scroll: 500, max: 4000, row: 0. };
        // Two fingers, one still and one going up 100: the centroid goes up 50; then the still one lifts and the other goes up 30 more.
        let path: [&[(usize, i64, i64)]; 4] = [&[(0, 300, 1500), (1, 900, 1500)], &[(0, 300, 1500), (1, 900, 1400)], &[(1, 900, 1400)], &[(1, 900, 1370)]];
        let want = [500, 550, 550, 580];
        play(&mut c, &path, |c, k| assert_eq!(c.scroll, want[k], "pass {k}"));
    }

    #[test]
    fn a_scale_keeps_the_row_under_the_fingers() {
        // The page half again as large, the band's top moved with the scale: the row that was under the centroid is under it still.
        let (scroll, top, y) = (700., 260., 1500.);
        let row = row_under(scroll, top, y);
        let (ratio, top_now) = (1.5, 310.);
        let s = scroll_for(row, ratio, top_now, y);
        assert_eq!(row_under(s, top_now, y), row * ratio);
        // No scale and no travel: the scroll it was.
        assert_eq!(scroll_for(row, 1., top, y), scroll);
    }

    #[test]
    fn the_speed_is_the_fingers_own() {
        // A frame of 8 ticks. The same finger speed, 12 pixels a frame, read by samples a frame long and by samples three frames long: the same speed at the lift.
        let (mut a, mut b) = (Speed::new(), Speed::new());
        for _ in 0..SAMPLES {
            a.push(0., 12., 8);
            b.push(0., 36., 24);
        }
        assert_eq!(a.get(8.), (0., 12.));
        assert_eq!(b.get(8.), (0., 12.));
        // Reports half a frame and a frame and a half apart, each with its own travel: the same again, where a count of whole frames read 6 and 18.
        let mut c = Speed::new();
        for k in 0..SAMPLES {
            if k & 1 == 0 { c.push(0., 6., 4) } else { c.push(0., 18., 12) }
        }
        assert_eq!(c.get(8.), (0., 12.));
        // One sample far too fast (a report that came late) and one too slow (the finger peeling off) among four: both dropped.
        let mut d = Speed::new();
        d.push(12., 0., 8);
        d.push(40., 0., 8);
        d.push(12., 0., 8);
        d.push(1., 0., 8);
        assert_eq!(d.get(8.), (12., 0.));
        // Nothing kept, and the pass a touch begins in (no time): no speed.
        assert_eq!(Speed::new().get(8.), (0., 0.));
        let mut e = Speed::new();
        e.push(5., 5., 0);
        assert_eq!(e.get(8.), (0., 0.));
        // Two samples: both count.
        e.push(0., 8., 8);
        e.push(0., 16., 8);
        assert_eq!(e.get(8.), (0., 12.));
        // A finger that stopped for the samples kept leaves none.
        for _ in 0..SAMPLES {
            a.push(0., 0., 8);
        }
        assert_eq!(a.get(8.), (0., 0.));
    }

    #[test]
    fn a_small_thing_bounces_off_a_big_one() {
        // Radius 1 at 101 a frame into radius 10 at rest, head on: masses 1 and 100, so the big one leaves at 2 and the small one comes back at 99.
        let mut p = [(0., 0.), (10., 0.)];
        let mut v = [(101., 0.), (0., 0.)];
        let r = [1., 10.];
        let mut moved = [false; 2];
        knock(&mut p, &mut v, &r, 0., &mut moved);
        assert!((v[0].0 + 99.).abs() < 1e-9 && (v[1].0 - 2.).abs() < 1e-9, "{v:?}");
        assert_eq!(moved, [true, true]);
        // Set apart to touching, the small one giving 100 parts of 101 of the overlap.
        assert!((p[1].0 - p[0].0 - 11.).abs() < 1e-9, "{p:?}");
        assert!((p[1].0 - 10. - 1. / 101.).abs() < 1e-9, "{p:?}");
        // Momentum and energy as before: 101 and 101 squared.
        let (m, e) = (v[0].0 + 100. * v[1].0, v[0].0 * v[0].0 + 100. * v[1].0 * v[1].0);
        assert!((m - 101.).abs() < 1e-9 && (e - 101. * 101.).abs() < 1e-6, "{m} {e}");
    }

    #[test]
    fn two_alike_trade_speeds_and_the_parting_keep_theirs() {
        let mut p = [(0., 0.), (1.5, 0.)];
        let mut v = [(4., 0.), (0., 0.)];
        let mut moved = [false; 2];
        knock(&mut p, &mut v, &[1., 1.], 0., &mut moved);
        assert_eq!(v, [(0., 0.), (4., 0.)]);
        // Overlapping but parting: set apart, the speeds untouched.
        let mut p = [(0., 0.), (1.5, 0.)];
        let mut v = [(-1., 0.), (2., 0.)];
        knock(&mut p, &mut v, &[1., 1.], 0., &mut moved);
        assert_eq!(v, [(-1., 0.), (2., 0.)]);
        assert_eq!(p, [(-0.25, 0.), (1.75, 0.)]);
        // Apart: nothing touched.
        let mut moved = [false; 2];
        let mut p = [(0., 0.), (3., 0.)];
        knock(&mut p, &mut v, &[1., 1.], 0.5, &mut moved);
        assert_eq!((p, moved), ([(0., 0.), (3., 0.)], [false, false]));
    }

    #[test]
    fn a_lifted_finger_goes_on_and_comes_to_the_others_speed() {
        // The owner's own case: the finger left at 10 a frame, the one that lifted at 15, a pixel a frame of friction: 14, 13, 12, 11, 10, and with them from there.
        let mut g = Ghost { x: 0., y: 0., vx: 15., vy: 0. };
        let mut went = Vec::new();
        let mut own = true;
        while own {
            let was = g.x;
            own = g.step(10., 0., 1., 1.);
            went.push(g.x - was);
        }
        assert_eq!(went, vec![14., 13., 12., 11., 10.]);
        assert_eq!((g.vx, g.vy), (10., 0.));
        // Slower than the finger left: it gains, as far and no further.
        let mut g = Ghost { x: 0., y: 0., vx: 0., vy: 7.5 };
        assert!(g.step(0., 10., 1., 1.));
        assert_eq!(g.vy, 8.5);
        assert!(g.step(0., 10., 1., 1.));
        assert!(!g.step(0., 10., 1., 1.));
        assert_eq!(g.vy, 10.);
        // No finger left: the fling, to rest. Half frames lose half as much each.
        let mut g = Ghost { x: 0., y: 0., vx: -3., vy: 0. };
        let mut n = 0;
        while g.step(0., 0., 0.5, 1.) {
            n += 1;
        }
        assert_eq!((n, g.vx), (5, 0.));
        assert_eq!(g.x, -(2.5 + 2. + 1.5 + 1. + 0.5) * 0.5);
    }

    #[test]
    fn two_fingers_fit_as_the_deck_measured_them() {
        // The distance between two fingers in sixteenths, the point between them, and the turn of the line thru them.
        let f = fit(&[(100, 100), (400, 500)], &[(100, 100), (700, 900)]);
        assert_eq!((f.d0, f.d1), (500 * 16, 1000 * 16));
        assert_eq!((f.from, f.to), ((250, 300), (400, 500)));
        assert_eq!(f.cross, 0);
        assert!(f.dot > 0);
        // A quarter turn about the point between them.
        let f = fit(&[(100, 300), (500, 300)], &[(300, 100), (300, 500)]);
        assert_eq!(f.dot, 0);
        assert_eq!(f.cross, f.len);
        assert_eq!(f.d0, f.d1);
    }

    #[test]
    fn three_fingers_fit_as_one() {
        let a = [(300, 600), (900, 600), (600, 1200)];
        // Moved as one: no zoom, no turn, the centroid's travel.
        let b = a.map(|(x, y)| (x + 33, y - 57));
        let f = fit(&a, &b);
        assert_eq!((f.to.0 - f.from.0, f.to.1 - f.from.1), (33, -57));
        assert_eq!(f.d0, f.d1);
        assert_eq!(f.cross, 0);
        // Spread to twice as far about the centroid (600, 800): twice the spread, no turn, the centroid still.
        let c = a.map(|(x, y)| (2 * x - 600, 2 * y - 800));
        let f = fit(&a, &c);
        assert_eq!(f.from, f.to);
        assert!((f.d1 - 2 * f.d0).abs() <= 1, "{} {}", f.d0, f.d1);
        assert_eq!(f.cross, 0);
        // A quarter turn about the centroid: (x, y) to (cx − (y − cy), cy + (x − cx)).
        let d = a.map(|(x, y)| (600 - (y - 800), 800 + (x - 600)));
        let f = fit(&a, &d);
        assert_eq!(f.dot, 0);
        assert_eq!(f.cross, f.len);
        assert_eq!(f.d0, f.d1);
        // One finger: its travel, and nothing to zoom or turn by.
        let f = fit(&[(10, 20)], &[(13, 15)]);
        assert_eq!((f.from, f.to, f.d0, f.d1, f.len), ((10, 20), (13, 15), 0, 0, 0));
    }
}
