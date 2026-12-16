//! The deck: the pucks as circles packed into the canvas by the device's own pack (payloads/map/src/jam.rs, the same file), with the press, drag and tap the device's display would sort between the deck and a puck's face.
//! No browser here: places are pixels of the canvas, x across and y down, and the host's tests drive it.

use crate::puck::{Env, Face};

#[allow(dead_code)]
#[path = "../../../payloads/map/src/camera.rs"]
mod camera;
#[allow(dead_code)]
#[path = "../../../payloads/map/src/jam.rs"]
mod jam;

use camera::Room;

/// The golden angle, the turn between one seed and the next in the first layout (a sunflower's): any start inside the walls serves the pack, and this one has no two circles in one place.
const GOLDEN_ANGLE: f64 = 2.399_963_229_728_653;

/// How fast a circle closes on its packed place, a second: each shown frame it covers 1 − e^(−rate·dt) of what is left, smooth in time at every order.
const EASE_RATE: f64 = (1 << 4) as f64;

/// A circle this near its place (pixels) is there: a step too fine to see.
const SETTLED: f64 = 1. / ((1 << 4) as f64);

/// A press that has moved less than the canvas's span over this is still a tap.
const SLOP_SHIFT: u32 = 6;

/// The empty texels kept around each square in the atlas, so the compose's four-texel read at a circle's rim reads nothing instead of the next square.
pub const GUTTER: u32 = 1;

pub struct Puck {
    pub face: Box<dyn Face>,
    /// The radius in the pack's own unit: a puck's share of the deck beside the others.
    pub size: f64,
    /// The shown centre, pixels from the canvas's middle, and the shown radius.
    pub pos: (f64, f64),
    pub r: f64,
    /// Where the pack put it, and its radius there.
    pub goal: (f64, f64),
    pub goal_r: f64,
    /// The painted square: `d` pixels a side, where its first texel stands in the atlas, and the Eagle second its face next changes.
    pub d: usize,
    pub px: Vec<u64>,
    pub slot: (u32, u32),
    pub deadline: f64,
    pub stale: bool,
}

/// What the pointer holds between a press and its release.
enum Hold {
    /// Pressed on puck `i` at `from` (canvas pixels), not yet moved past the slop.
    Pressed { i: usize, from: (f64, f64) },
    /// The face took the drag: every move goes to it.
    Face { i: usize, last: (f64, f64) },
    /// The deck moves the circle: the pointer's offset from its centre.
    Circle { i: usize, grip: (f64, f64) },
}

pub struct Deck {
    pub pucks: Vec<Puck>,
    /// The pucks front to back: the compose walks this.
    pub order: Vec<usize>,
    pub w: f64,
    pub h: f64,
    /// The pack's zoom: pixels a unit of `size`.
    pub k: f64,
    /// The atlas the squares stand in, and whether its layout changed since the last `painted`.
    pub atlas: (u32, u32),
    pub relaid: bool,
    hold: Option<Hold>,
}

impl Deck {
    /// The faces on a canvas `w` by `h` pixels, laid on a sunflower's spiral and packed.
    pub fn new(faces: Vec<Box<dyn Face>>, sizes: &[f64], w: f64, h: f64) -> Deck {
        let pucks: Vec<Puck> = faces
            .into_iter()
            .zip(sizes)
            .enumerate()
            .map(|(i, (face, &size))| {
                let (a, m) = (i as f64 * GOLDEN_ANGLE, libm::sqrt(i as f64));
                let pos = (m * libm::cos(a), m * libm::sin(a));
                Puck { face, size, pos, r: 0., goal: pos, goal_r: 0., d: 0, px: Vec::new(), slot: (0, 0), deadline: 0., stale: true }
            })
            .collect();
        let order = (0..pucks.len()).collect();
        let mut deck = Deck { pucks, order, w, h, k: 0., atlas: (0, 0), relaid: false, hold: None };
        // The spiral in pixels at a zoom that stands every circle inside both walls: the farthest reach, a centre's distance and its radius, at a quarter of the narrower wall.
        let reach = deck.pucks.iter().fold(0f64, |m, p| m.max(libm::sqrt(p.pos.0 * p.pos.0 + p.pos.1 * p.pos.1) + p.size));
        let room = deck.room();
        let narrow = if room.half_w < room.radius { room.half_w } else { room.radius };
        deck.k = narrow / (reach * 4.);
        for p in &mut deck.pucks {
            p.pos = (p.pos.0 * deck.k * 2., p.pos.1 * deck.k * 2.);
        }
        deck.pack();
        for p in &mut deck.pucks {
            p.pos = p.goal;
            p.r = p.goal_r;
        }
        deck
    }

    /// The walls: the canvas's left and right edges, and the circle tangent to its top and bottom, as the device's big circle is to the camera's knockout and the screen's bottom.
    fn room(&self) -> Room {
        Room { half_w: self.w * 0.5, radius: self.h * 0.5 }
    }

    /// The circles packed from where they are shown: every `goal` and `goal_r` set, the squares' sizes with them.
    fn pack(&mut self) {
        let r: Vec<f64> = self.pucks.iter().map(|p| p.size).collect();
        let mut p: Vec<(f64, f64)> = self.pucks.iter().map(|p| p.pos).collect();
        let mut scratch = vec![(0., 0.); p.len() * 2];
        let out = jam::pack(&r, &mut p, self.k, self.room(), &mut scratch);
        self.k = out.k;
        for (puck, &place) in self.pucks.iter_mut().zip(&p) {
            puck.goal = place;
            puck.goal_r = puck.size * out.k;
            let d = libm::ceil(puck.goal_r * 2.) as usize;
            if d != puck.d {
                puck.d = d;
                puck.px = vec![0; d * d];
                puck.stale = true;
                self.relaid = true;
            }
        }
        if self.relaid {
            self.lay();
        }
    }

    /// The squares on shelves in the atlas, each with its gutter: a shelf as wide as the widest square or 2^12 texels, whichever is more, so the atlas is as large as its squares need.
    fn lay(&mut self) {
        let widest = self.pucks.iter().fold(0u32, |m, p| m.max(p.d as u32 + 2 * GUTTER));
        let shelf = if widest > 1 << 12 { widest } else { 1 << 12 };
        let (mut x, mut y, mut tall, mut wide) = (0u32, 0u32, 0u32, 0u32);
        for p in &mut self.pucks {
            let cell = p.d as u32 + 2 * GUTTER;
            if x + cell > shelf {
                x = 0;
                y += tall;
                tall = 0;
            }
            p.slot = (x + GUTTER, y + GUTTER);
            x += cell;
            if cell > tall {
                tall = cell;
            }
            if x > wide {
                wide = x;
            }
        }
        self.atlas = (wide, y + tall);
        for p in &mut self.pucks {
            p.stale = true;
        }
    }

    /// The canvas is now `w` by `h`: the circles keep their places as fractions of it and are packed again.
    pub fn resize(&mut self, w: f64, h: f64) {
        let (fx, fy) = (w / self.w, h / self.h);
        let f = if fx < fy { fx } else { fy };
        for p in &mut self.pucks {
            p.pos = (p.pos.0 * fx, p.pos.1 * fy);
            p.r *= f;
        }
        self.k *= f;
        self.w = w;
        self.h = h;
        self.hold = None;
        self.pack();
    }

    /// The frontmost puck under (x, y), canvas pixels.
    fn hit(&self, x: f64, y: f64) -> Option<usize> {
        let (x, y) = (x - self.w * 0.5, y - self.h * 0.5);
        self.order.iter().copied().find(|&i| {
            let p = &self.pucks[i];
            let (dx, dy) = (x - p.pos.0, y - p.pos.1);
            dx * dx + dy * dy < p.r * p.r
        })
    }

    /// A canvas point in puck `i`'s square: pixels from its centre, y down, at the size it was painted.
    fn within(&self, i: usize, at: (f64, f64)) -> (f32, f32) {
        let p = &self.pucks[i];
        let s = p.d as f64 / (p.r * 2.);
        (((at.0 - self.w * 0.5 - p.pos.0) * s) as f32, ((at.1 - self.h * 0.5 - p.pos.1) * s) as f32)
    }

    /// The pointer went down at (x, y). True when a puck is under it.
    pub fn press(&mut self, x: f64, y: f64) -> bool {
        self.hold = self.hit(x, y).map(|i| Hold::Pressed { i, from: (x, y) });
        self.hold.is_some()
    }

    /// The pointer moved to (x, y) while down. True when something changed and a frame is wanted.
    pub fn moved(&mut self, x: f64, y: f64, env: &mut Env) -> bool {
        match self.hold {
            None => false,
            Some(Hold::Pressed { i, from }) => {
                let span = 2. * self.w * self.h / (self.w + self.h);
                let slop = span / (1u32 << SLOP_SHIFT) as f64;
                let (dx, dy) = (x - from.0, y - from.1);
                if dx * dx + dy * dy < slop * slop {
                    return false;
                }
                // Past the slop: the face is asked first, and what it refuses moves the circle.
                let (a, b, d) = (self.within(i, from), self.within(i, (x, y)), self.pucks[i].d);
                if self.pucks[i].face.drag(a, b, d, env) {
                    self.pucks[i].stale = true;
                    self.hold = Some(Hold::Face { i, last: (x, y) });
                } else {
                    let p = &self.pucks[i];
                    let grip = (from.0 - self.w * 0.5 - p.pos.0, from.1 - self.h * 0.5 - p.pos.1);
                    self.order.retain(|&o| o != i);
                    self.order.insert(0, i);
                    self.hold = Some(Hold::Circle { i, grip });
                    self.carry(i, grip, x, y);
                }
                true
            }
            Some(Hold::Face { i, last }) => {
                let (a, b, d) = (self.within(i, last), self.within(i, (x, y)), self.pucks[i].d);
                self.hold = Some(Hold::Face { i, last: (x, y) });
                let took = self.pucks[i].face.drag(a, b, d, env);
                self.pucks[i].stale |= took;
                took
            }
            Some(Hold::Circle { i, grip }) => {
                self.carry(i, grip, x, y);
                true
            }
        }
    }

    /// Puck `i` under the pointer at (x, y), held by `grip`.
    fn carry(&mut self, i: usize, grip: (f64, f64), x: f64, y: f64) {
        let pos = (x - self.w * 0.5 - grip.0, y - self.h * 0.5 - grip.1);
        self.pucks[i].pos = pos;
        self.pucks[i].goal = pos;
    }

    /// The pointer came up at (x, y): a press that never moved is the face's tap, a carried circle is dropped and the deck packed around it. True when a frame is wanted.
    pub fn release(&mut self, x: f64, y: f64, env: &mut Env) -> bool {
        match self.hold.take() {
            None => false,
            Some(Hold::Pressed { i, .. }) => {
                let (at, d) = (self.within(i, (x, y)), self.pucks[i].d);
                let took = self.pucks[i].face.tap(at.0, at.1, d, env);
                self.pucks[i].stale |= took;
                took
            }
            Some(Hold::Face { .. }) => false,
            Some(Hold::Circle { .. }) => {
                self.pack();
                true
            }
        }
    }

    /// The pointer was taken away (the browser's cancel): a carried circle is dropped where it is.
    pub fn cancel(&mut self) -> bool {
        match self.hold.take() {
            Some(Hold::Circle { .. }) => {
                self.pack();
                true
            }
            _ => false,
        }
    }

    /// `dt` seconds on: every circle closer to its place. True while any is still on its way.
    pub fn step(&mut self, dt: f64) -> bool {
        let part = 1. - libm::exp(-EASE_RATE * dt);
        let held = match self.hold {
            Some(Hold::Circle { i, .. }) => Some(i),
            _ => None,
        };
        let mut moving = false;
        for (i, p) in self.pucks.iter_mut().enumerate() {
            if held == Some(i) {
                continue;
            }
            let (dx, dy, dr) = (p.goal.0 - p.pos.0, p.goal.1 - p.pos.1, p.goal_r - p.r);
            if dx * dx + dy * dy + dr * dr < SETTLED * SETTLED {
                p.pos = p.goal;
                p.r = p.goal_r;
            } else {
                p.pos = (p.pos.0 + dx * part, p.pos.1 + dy * part);
                p.r += dr * part;
                moving = true;
            }
        }
        moving
    }

    /// Every square whose face changed painted again, and `each` called with its puck (the upload). Returns the Eagle second the soonest face next changes.
    pub fn paint(&mut self, env: &mut Env, mut each: impl FnMut(&Puck)) -> f64 {
        let mut soonest = f64::INFINITY;
        for p in &mut self.pucks {
            if p.stale || p.deadline <= env.now {
                p.px.fill(0);
                p.face.paint(&mut p.px, p.d, env);
                p.deadline = p.face.deadline(p.d, env);
                p.stale = false;
                each(p);
            }
            if p.deadline < soonest {
                soonest = p.deadline;
            }
        }
        soonest
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Blank;
    impl Face for Blank {
        fn name(&self) -> &'static str {
            "blank"
        }
        fn paint(&mut self, px: &mut [u64], _d: usize, _env: &mut Env) {
            px.fill(ferros_puck::square::solid(0x2A2A2A));
        }
        fn deadline(&self, _d: usize, _env: &Env) -> f64 {
            f64::INFINITY
        }
    }

    fn deck(n: usize, w: f64, h: f64) -> Deck {
        let faces: Vec<Box<dyn Face>> = (0..n).map(|_| Box::new(Blank) as Box<dyn Face>).collect();
        let sizes: Vec<f64> = (0..n).map(|i| 1. + (i % 3) as f64 * 0.25).collect();
        Deck::new(faces, &sizes, w, h)
    }

    /// Seven circles packed into a tall canvas and a wide one: none over another or past a wall by a pixel, every square in the atlas clear of the others, and the deck larger than a loose fit.
    #[test]
    fn packs_inside() {
        for (w, h) in [(1080., 2400.), (1600., 900.), (700., 700.)] {
            let d = deck(7, w, h);
            let r: Vec<f64> = d.pucks.iter().map(|p| p.size).collect();
            let p: Vec<(f64, f64)> = d.pucks.iter().map(|p| p.goal).collect();
            let over = jam::overlap(&r, &p, d.k, d.room());
            assert!(over < 1., "{w} x {h}: overlap {over}");
            let area: f64 = d.pucks.iter().map(|p| p.goal_r * p.goal_r * core::f64::consts::PI).sum();
            let room = d.room();
            let free = if room.half_w < room.radius { 4. * room.half_w * room.radius } else { core::f64::consts::PI * room.radius * room.radius };
            assert!(area > free * 0.25, "{w} x {h}: the circles cover {area} of {free}");
            for a in 0..7 {
                for b in a + 1..7 {
                    let (pa, pb) = (&d.pucks[a], &d.pucks[b]);
                    let apart = |a0: u32, al: usize, b0: u32, bl: usize| a0 + al as u32 + GUTTER <= b0 || b0 + bl as u32 + GUTTER <= a0;
                    assert!(apart(pa.slot.0, pa.d, pb.slot.0, pb.d) || apart(pa.slot.1, pa.d, pb.slot.1, pb.d));
                }
                assert!(d.pucks[a].slot.0 + d.pucks[a].d as u32 + GUTTER <= d.atlas.0 && d.pucks[a].slot.1 + d.pucks[a].d as u32 + GUTTER <= d.atlas.1);
            }
        }
    }

    /// A circle carried across the deck and dropped: it comes to the front, the pack makes room, and the eased circles arrive.
    #[test]
    fn carried_and_dropped() {
        let mut d = deck(7, 1080., 2400.);
        let mut glyphs = ferros_glyphs::Glyphs::with_arena(ferros_glyphs::FONT, 1 << 15).unwrap();
        let mut env = Env { now: 0., zone: 0, base: 10, place: ferros_sky::Place::deg(0., 0.), theme: 0, glyphs: &mut glyphs };
        let at = (d.pucks[3].pos.0 + 540., d.pucks[3].pos.1 + 1200.);
        assert!(d.press(at.0, at.1));
        assert!(d.moved(at.0 + 300., at.1 + 300., &mut env));
        assert_eq!(d.order[0], 3);
        assert!(d.release(at.0 + 300., at.1 + 300., &mut env));
        let mut frames = 0;
        while d.step(1. / 120.) {
            frames += 1;
            assert!(frames < 1 << 12, "the ease never settles");
        }
        let r: Vec<f64> = d.pucks.iter().map(|p| p.size).collect();
        let p: Vec<(f64, f64)> = d.pucks.iter().map(|p| p.pos).collect();
        assert!(jam::overlap(&r, &p, d.k, d.room()) < 1.);
    }
}
