//! The deck: the pucks as circles packed into the canvas by the device's own pack (payloads/map/src/jam.rs, the same file), with the press, drag and tap the device's display would sort between the deck and a puck's face.
//! As on the device (payloads/map main.rs): a carried circle pushes the others as it goes and stays where it is dropped; a drag on the plane moves all of it; Deck's swipe packs the deck into the screen and its tap fits every circle to it; Back's tap goes back a gesture and its swipe forward again.
//! A tap on a puck the glass does not show centred centres it, as wide as the glass, and goes no further; only the centred puck's face takes a tap or a drag, and Deck's tap goes back to the view before (payloads/map `centred`, `shows_centred`, `drags_puck`; owner, 2026-12-15: "if not focused, we should probably not accept taps since it then focuses after the tap").
//! Two fingers move and size the plane together.
//! The device's plane has a camera over world places; here the canvas is the camera, so a pan, a zoom, a fit and a pack move the circles themselves, and the places kept are those.
//! No browser here: places are pixels of the canvas, x across and y down, and the host's tests drive it.

use crate::puck::{Env, Face};
use ferros_kept::deck::{At, CircleId, Kept, Place, Turn};

#[allow(dead_code)]
#[path = "../../../payloads/map/src/camera.rs"]
mod camera;
#[allow(dead_code)]
#[path = "../../../payloads/map/src/gesture.rs"]
#[allow(dead_code)]
mod gesture;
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

/// The air a push leaves between two circles: the canvas's height over this (the device's 4 world units at a deck that fills its glass).
const AIR_SHIFT: u32 = 10;

/// Sixteenths of a pixel, the fineness the fingers' places are handed to the map's fit at; and how far up and left of the glass its corner is put, pixels, so every place is positive.
const FINE: f64 = (1 << 4) as f64;
const FAR: f64 = (1 << 20) as f64;
/// The least spread, pixels, at which fingers size and turn the plane (the map's eight).
const APART: f64 = (1 << 3) as f64;

/// The rounds a push gets to settle, the device's eight.
const PUSH_ROUNDS: u32 = 1 << 3;

/// The columns of the glass a kept place is measured on (the Pro's): a world unit is a pixel of a canvas this wide, so a place kept on one canvas stands in the same spot of another.
/// By the width and not the height: the Glyph's glass is twice as tall as wide where the Pro's is taller, and a place kept on the taller canvas this page first had is the same number either way.
const WORLD_COLUMNS: f64 = 1344.;

/// What a demo puck's thing is derived under, from its face's name: the demo's pucks have no developer's key to be named by (ferros_thing `kist`).
const THING_CONTEXT: &str = "ferros.org demo 2026-12-16 puck thing";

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
    /// Pressed on the plane, where no puck is: every move carries all of it. `moved` once it has.
    Plane { last: (f64, f64), moved: bool },
}

/// The deck at a rest: the zoom, the plane's turn and every circle's place, what Back's tap goes back to.
type Shot = (f64, (f64, f64), Vec<(f64, f64)>);

pub struct Deck {
    pub pucks: Vec<Puck>,
    /// The pucks front to back: the compose walks this.
    pub order: Vec<usize>,
    pub w: f64,
    pub h: f64,
    /// The room's middle on the canvas (the app's circle's centre), which every place is measured from, and that circle's radius.
    pub mid: (f64, f64),
    pub radius: f64,
    /// The pack's zoom: pixels a unit of `size`.
    pub k: f64,
    /// The plane's turn on the glass as (cos, sin), clockwise as the glass is seen, and the turn it is easing to: every face is turned by it, as under the device's camera (payloads/map `Cam`).
    /// The device keeps a turn a circle; here the circles have none of their own, so the one turn is every circle's.
    pub turn: (f64, f64),
    pub goal_turn: (f64, f64),
    /// The atlas the squares stand in, and whether its layout changed since the last `painted`.
    pub atlas: (u32, u32),
    pub relaid: bool,
    hold: Option<Hold>,
    /// The rests before this one, the oldest first, and the ones Back's tap left: its swipe goes forward thru them.
    past: Vec<Shot>,
    ahead: Vec<Shot>,
    /// The last gesture was a zoom: the next step of the same one is not a rest of its own.
    zooming: bool,
    /// The deck as it stood before the first puck was centred: what Deck's tap goes back to (the map's `puck_view`).
    before: Option<Shot>,
    /// The places changed by hand and are to be kept; the page keeps them and clears this.
    pub arranged: bool,
    /// The faces a lift left changed, to be kept likewise.
    pub touched: Vec<usize>,
}

impl Deck {
    /// The faces on a canvas `w` by `h` pixels whose room is the circle of `radius` about `mid`, laid on a sunflower's spiral and packed.
    pub fn new(faces: Vec<Box<dyn Face>>, sizes: &[f64], w: f64, h: f64, mid: (f64, f64), radius: f64) -> Deck {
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
        let mut deck = Deck { pucks, order, w, h, mid, radius, k: 0., turn: (1., 0.), goal_turn: (1., 0.), atlas: (0, 0), relaid: false, hold: None, past: Vec::new(), ahead: Vec::new(), zooming: false, before: None, arranged: false, touched: Vec::new() };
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

    /// The walls: the canvas's left and right edges, and the app's circle, which on the device is tangent to the camera's knockout and the screen's bottom (payloads/map `pack_deck`).
    fn room(&self) -> Room {
        Room { half_w: self.w * 0.5, radius: self.radius }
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
        }
        self.sized();
    }

    /// Every circle's radius at the zoom as it stands, and its square that size: painted again and laid in the atlas again where it changed.
    fn sized(&mut self) {
        for puck in &mut self.pucks {
            puck.goal_r = puck.size * self.k;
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

    /// The canvas is now `w` by `h` and its room the circle of `radius` about `mid`: the deck as it stood, larger or smaller by the height's ratio (the glass keeps its shape, so the width's is the same).
    pub fn resize(&mut self, w: f64, h: f64, mid: (f64, f64), radius: f64) {
        let f = h / self.h;
        for p in &mut self.pucks {
            p.pos = (p.pos.0 * f, p.pos.1 * f);
            p.goal = (p.goal.0 * f, p.goal.1 * f);
            p.r *= f;
        }
        for shot in self.past.iter_mut().chain(&mut self.ahead) {
            shot.0 *= f;
            for at in &mut shot.2 {
                *at = (at.0 * f, at.1 * f);
            }
        }
        self.k *= f;
        (self.w, self.h, self.mid, self.radius) = (w, h, mid, radius);
        self.hold = None;
        self.sized();
    }

    /// The deck as it rests now (every circle where it is going).
    fn shot(&self) -> Shot {
        (self.k, self.goal_turn, self.pucks.iter().map(|p| p.goal).collect())
    }

    /// A gesture begins: the deck as it rests is what Back's tap goes back to, and nothing is ahead of it any more (payloads/map undo.rs).
    fn gesture(&mut self) {
        self.past.push(self.shot());
        self.ahead.clear();
        self.zooming = false;
    }

    /// The deck travels to a rest: every circle eases to its place and size there.
    fn travel(&mut self, shot: Shot) {
        (self.k, self.goal_turn) = (shot.0, shot.1);
        for (p, at) in self.pucks.iter_mut().zip(shot.2) {
            p.goal = at;
        }
        self.sized();
        self.arranged = true;
    }

    /// Back's tap: the deck as it was before the last gesture. True when there was one.
    pub fn undo(&mut self) -> bool {
        let Some(shot) = self.past.pop() else { return false };
        self.ahead.push(self.shot());
        self.zooming = false;
        self.travel(shot);
        true
    }

    /// Back's swipe: the gesture Back's tap took away, again. True when there was one.
    pub fn again(&mut self) -> bool {
        let Some(shot) = self.ahead.pop() else { return false };
        self.past.push(self.shot());
        self.zooming = false;
        self.travel(shot);
        true
    }

    /// Deck's swipe on the deck: the circles packed into the screen from where they stand (payloads/map `pack_deck`).
    pub fn packed(&mut self) {
        self.gesture();
        // The deck goes to the pack: Deck's tap no longer goes back to a view before a centred puck (the map's `pack_deck`).
        self.before = None;
        for p in &mut self.pucks {
            p.pos = p.goal;
        }
        self.pack();
        self.arranged = true;
    }

    /// Where a centred circle's middle stands, from the room's: the glass's own middle.
    fn centre(&self) -> (f64, f64) {
        (self.w * 0.5 - self.mid.0, self.h * 0.5 - self.mid.1)
    }

    /// Whether the glass shows (or is on its way to showing) circle `i` centred: its middle within a pixel of the glass's, its radius within a pixel of half the glass's width, its face within a pixel of level at the rim and not upside down (the map's `shows_centred`, judged by where the camera is going).
    fn shows_centred(&self, i: usize) -> bool {
        let (p, c) = (&self.pucks[i], self.centre());
        let (dx, dy, dr) = (p.goal.0 - c.0, p.goal.1 - c.1, p.goal_r - self.w * 0.5);
        let off = self.goal_turn.1 * self.w * 0.5;
        dx * dx <= 1. && dy * dy <= 1. && dr * dr <= 1. && self.goal_turn.0 > 0. && off * off <= 1.
    }

    /// Circle `i` centred on the glass, tangent to its left and right edges (the map's `centred`; owner, 2026-11-28: "tap to center and rotate in frame so it's tangent left/right"): the whole deck travels, as under the device's camera.
    fn centred(&mut self, i: usize) {
        if self.before.is_none() {
            self.before = Some(self.shot());
        }
        self.gesture();
        let (c, at, f) = (self.centre(), self.pucks[i].goal, self.w * 0.5 / self.pucks[i].goal_r);
        // Upright: the plane turned back by its own turn about the circle, so its face is level.
        let (tc, ts) = self.goal_turn;
        let place = |p: &Puck| {
            let (x, y) = (p.goal.0 - at.0, p.goal.1 - at.1);
            (c.0 + (tc * x + ts * y) * f, c.1 + (tc * y - ts * x) * f)
        };
        let to = (self.k * f, (1., 0.), self.pucks.iter().map(place).collect());
        self.travel(to);
    }

    /// Deck's tap on the deck: back to the view before a puck was centred when one was, else every circle fitted to the screen, the deck's shape kept (the map's `helm_tap`; the device's camera flies, here the circles go).
    pub fn fit(&mut self) {
        self.gesture();
        if let Some(shot) = self.before.take() {
            return self.travel(shot);
        }
        let discs: Vec<camera::Disc> = self.pucks.iter().map(|p| (p.goal.0, p.goal.1, p.size * self.k)).collect();
        let (wx, wy, z) = camera::fit_at(&discs, 1., 0., self.room());
        // The fit's zoom is Q24 (camera.rs), a ratio here: the discs are in pixels already.
        let k = z / (1u64 << 24) as f64;
        // The places here are the glass's own, the turn already in them, so the fit is at no turn and the plane's is kept.
        let to = (self.k * k, self.goal_turn, discs.iter().map(|d| ((d.0 - wx) * k, (d.1 - wy) * k)).collect());
        self.travel(to);
    }

    /// The wheel at (x, y), canvas pixels: the plane larger or smaller by `f` about that point, where the device has two fingers.
    /// Refused where the kept form could not hold a circle (ferros_kept::deck `radius_ok`: a radius of 1 to 2^16 - 1 world units).
    pub fn zoom(&mut self, x: f64, y: f64, f: f64) -> bool {
        let world = WORLD_COLUMNS / self.w;
        // WHY the test: a radius outside that range has no kept form, and the deck's document would not be written at all (`document` returns None); PROOF: the wheel has no end of its own, so a few hundred notches reach either bound.
        if self.pucks.iter().any(|p| !ferros_kept::deck::radius_ok(libm::floor(p.size * self.k * f * world) as i64)) {
            return false;
        }
        if !self.zooming {
            self.gesture();
            self.zooming = true;
        }
        let c = (x - self.mid.0, y - self.mid.1);
        for p in &mut self.pucks {
            p.goal = (c.0 + (p.goal.0 - c.0) * f, c.1 + (p.goal.1 - c.1) * f);
            p.pos = (c.0 + (p.pos.0 - c.0) * f, c.1 + (p.pos.1 - c.1) * f);
            p.r *= f;
        }
        self.k *= f;
        self.sized();
        self.arranged = true;
        true
    }

    /// The fingers on the deck moved, `before` and `after` the same fingers at two moments (canvas pixels): the plane follows them, moved with their middle, sized by their spread and turned by their twist about it, so what is under the fingers stays under them.
    /// The fit is the map's own (payloads/map gesture.rs `fit`, and its use in the map's loop): the best fit of every finger down, two of them the point between, the distance between and the turn of the line thru them; one finger alone moves the plane and nothing else.
    /// One gesture from the second finger's landing to `rest`; the squares keep their size until then (the compose scales and turns them meanwhile), so it paints no face.
    pub fn follow(&mut self, before: &[(f64, f64)], after: &[(f64, f64)]) {
        if !self.zooming {
            self.gesture();
            self.zooming = true;
        }
        // The plane is taken elsewhere: Deck's tap no longer goes back to a view before a centred puck (the map's `puck_view`).
        self.before = None;
        // The fit's whole numbers, here sixteenths of a pixel from a corner far up and left of the glass, so no place is negative (a captured pointer may be anywhere, and the fit's middle is floored for places that are not).
        let whole = |ps: &[(f64, f64)]| -> Vec<(i64, i64)> { ps.iter().map(|p| (libm::floor((p.0 + FAR) * FINE) as i64, libm::floor((p.1 + FAR) * FINE) as i64)).collect() };
        let f = gesture::fit(&whole(before), &whole(after));
        let back = |m: (i64, i64)| (m.0 as f64 / FINE - FAR - self.mid.0, m.1 as f64 / FINE - FAR - self.mid.1);
        let (m0, m1) = (back(f.from), back(f.to));
        let (mut ratio, mut c, mut s) = (1., 1., 0.);
        // Fingers at least eight pixels apart size and turn the plane, as the map has it; nearer than that their spread and their line say nothing.
        let apart = (APART * FINE * 16.) as i64;
        if f.d0 > apart && f.d1 > apart {
            let world = WORLD_COLUMNS / self.w;
            let by = f.d1 as f64 / f.d0 as f64;
            // A size the kept form could not hold is not taken (`zoom`'s test); the move and the turn still are.
            if self.pucks.iter().all(|p| ferros_kept::deck::radius_ok(libm::floor(p.size * self.k * by * world) as i64)) {
                ratio = by;
            }
            // WHY the test: the turn's length divides, and offsets that cancel in the sums (three fingers turned against each other) leave it 0. PROOF: without it that pass makes a turn of no length and every circle's place is not a number.
            if f.len > 0 {
                (c, s) = (f.dot as f64 / f.len as f64, f.cross as f64 / f.len as f64);
            }
        }
        self.k *= ratio;
        for p in &mut self.pucks {
            let (x, y) = (p.goal.0 - m0.0, p.goal.1 - m0.1);
            p.goal = (m1.0 + (c * x - s * y) * ratio, m1.1 + (s * x + c * y) * ratio);
            p.pos = p.goal;
            p.goal_r = p.size * self.k;
            p.r = p.goal_r;
        }
        // The twist composed onto the plane's own turn and brought back to unit length, as the map's camera's.
        let t = (self.turn.0 * c - self.turn.1 * s, self.turn.1 * c + self.turn.0 * s);
        let len = libm::sqrt(t.0 * t.0 + t.1 * t.1);
        self.turn = (t.0 / len, t.1 / len);
        self.goal_turn = self.turn;
        self.arranged = true;
    }

    /// The fingers are off: the squares take the size the deck came to rest at, and the next zoom is a gesture of its own.
    pub fn rest(&mut self) {
        self.zooming = false;
        self.sized();
    }

    /// The name face `i`'s puck keeps `key` under: its scope, the face's name, then the key, as the device's vault names a puck's value.
    pub fn kept_name(&self, i: usize, key: &[u8]) -> Vec<u8> {
        [self.pucks[i].face.name().as_bytes(), b".", key].concat()
    }

    /// A demo puck's thing, by its face's name.
    fn thing(name: &str) -> CircleId {
        CircleId::Puck(vsf::types::Ht::from_bytes(blake3::derive_key(THING_CONTEXT, name.as_bytes())))
    }

    /// Every circle's place as the device's deck document keeps one (ferros_kept::deck): by its thing, its centre in world units x256 from the room's middle, its radius in world units, upright.
    pub fn places(&self) -> Kept {
        let world = WORLD_COLUMNS / self.w;
        let mut kept = Kept::default();
        for p in &self.pucks {
            let at = At { x: libm::floor(p.goal.0 * world * 256.) as i64, y: libm::floor(p.goal.1 * world * 256.) as i64 };
            // The plane's turn, as each circle's own (Q14, floored: the reader takes any turn near the unit circle and this deck brings it back to length).
            let turn = Turn { c: libm::floor(self.goal_turn.0 * ferros_kept::map::ONE as f64) as i64, s: libm::floor(self.goal_turn.1 * ferros_kept::map::ONE as f64) as i64 };
            kept.set(Self::thing(p.face.name()), Place { at, r: libm::floor(p.goal_r * world) as i64, turn });
        }
        kept
    }

    /// The deck as the kept places say it stood: each circle of this deck that has one stands there, at once.
    /// The demo's circles share one zoom, so it is read from the radii: each was floored to a whole world unit, so the largest zoom any of them gives is the nearest to the one kept.
    /// Then no two overlap (the device's `push_apart(None)` after its places load): the floors can leave a pixel's share of overlap.
    pub fn restore(&mut self, kept: &Kept) {
        let world = WORLD_COLUMNS / self.w;
        let mut k = 0f64;
        for p in &mut self.pucks {
            let Some(place) = kept.get(&Self::thing(p.face.name())) else { continue };
            p.goal = (place.at.x as f64 / (256. * world), place.at.y as f64 / (256. * world));
            p.pos = p.goal;
            // Every circle was kept with the plane's one turn: any of them says it.
            let len = libm::sqrt((place.turn.c * place.turn.c + place.turn.s * place.turn.s) as f64);
            if place.turn.ok() {
                self.goal_turn = (place.turn.c as f64 / len, place.turn.s as f64 / len);
                self.turn = self.goal_turn;
            }
            let own = place.r as f64 / (world * p.size);
            // Not a limit on anything: which of the circles' own readings of the one zoom is taken.
            if own > k {
                k = own;
            }
        }
        // No circle of this deck was kept: the deck stays as it was laid.
        if k == 0. {
            return;
        }
        self.k = k;
        self.sized();
        for p in &mut self.pucks {
            p.r = p.goal_r;
        }
        self.push_apart(None);
        (self.past, self.ahead) = (Vec::new(), Vec::new());
    }

    /// The frontmost puck under (x, y), canvas pixels.
    fn hit(&self, x: f64, y: f64) -> Option<usize> {
        let (x, y) = (x - self.mid.0, y - self.mid.1);
        self.order.iter().copied().find(|&i| {
            let p = &self.pucks[i];
            let (dx, dy) = (x - p.pos.0, y - p.pos.1);
            dx * dx + dy * dy < p.r * p.r
        })
    }

    /// A canvas point in puck `i`'s square: pixels from its centre, y down, at the size it was painted, in the face's own frame (the plane's turn taken back out).
    fn within(&self, i: usize, at: (f64, f64)) -> (f32, f32) {
        let p = &self.pucks[i];
        let s = p.d as f64 / (p.r * 2.);
        let (x, y) = (at.0 - self.mid.0 - p.pos.0, at.1 - self.mid.1 - p.pos.1);
        (((self.turn.0 * x + self.turn.1 * y) * s) as f32, ((self.turn.0 * y - self.turn.1 * x) * s) as f32)
    }

    /// The pointer went down at (x, y): on a puck, or on the plane.
    pub fn press(&mut self, x: f64, y: f64) {
        self.hold = Some(self.hit(x, y).map_or(Hold::Plane { last: (x, y), moved: false }, |i| Hold::Pressed { i, from: (x, y) }));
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
                // Past the slop: the centred puck's drag is its face's own, whatever the face makes of it; any other circle's is the deck's move of it (the map's `drags_puck`).
                if self.shows_centred(i) {
                    let (a, b, d) = (self.within(i, from), self.within(i, (x, y)), self.pucks[i].d);
                    self.pucks[i].stale |= self.pucks[i].face.drag(a, b, d, env);
                    self.hold = Some(Hold::Face { i, last: (x, y) });
                } else {
                    let p = &self.pucks[i];
                    let grip = (from.0 - self.mid.0 - p.pos.0, from.1 - self.mid.1 - p.pos.1);
                    self.gesture();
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
            Some(Hold::Plane { last, moved }) => {
                if !moved {
                    self.gesture();
                }
                let by = (x - last.0, y - last.1);
                for p in &mut self.pucks {
                    p.pos = (p.pos.0 + by.0, p.pos.1 + by.1);
                    p.goal = (p.goal.0 + by.0, p.goal.1 + by.1);
                }
                self.hold = Some(Hold::Plane { last: (x, y), moved: true });
                true
            }
        }
    }

    /// Puck `i` under the pointer at (x, y), held by `grip`.
    fn carry(&mut self, i: usize, grip: (f64, f64), x: f64, y: f64) {
        let pos = (x - self.mid.0 - grip.0, y - self.mid.1 - grip.1);
        self.pucks[i].pos = pos;
        self.pucks[i].goal = pos;
        self.push_apart(Some(i));
    }

    /// No two circles overlap after circle `held` moved (None: none held), the device's rule restated (payloads/map main.rs `push_apart`, there in whole 256ths of a world unit, here in pixels): every overlapping pair is pushed apart along the line between their centres until they touch with a hair of air, the held one never moving and two others each giving half, so a push carries on thru the neighbours.
    /// The pushed circles are moved where they are shown and their goals with them, as the device moves them at once; the plane has no walls, and a circle pushed off the glass is brought back by Deck's tap, as on the device.
    fn push_apart(&mut self, held: Option<usize>) {
        let air = self.h / (1u32 << AIR_SHIFT) as f64;
        for _ in 0..PUSH_ROUNDS {
            let mut any = false;
            for a in 0..self.pucks.len() {
                for b in a + 1..self.pucks.len() {
                    let (pa, pb) = (self.pucks[a].pos, self.pucks[b].pos);
                    let (dx, dy) = (pb.0 - pa.0, pb.1 - pa.1);
                    let want = self.pucks[a].r + self.pucks[b].r + air;
                    let d2 = dx * dx + dy * dy;
                    if d2 >= want * want {
                        continue;
                    }
                    any = true;
                    let d = libm::sqrt(d2);
                    // WHY the test: two centres in one place have no line between them (a divide by zero); the device pushes along x there, and so does this.
                    let (ux, uy) = if d > 0. { (dx / d, dy / d) } else { (1., 0.) };
                    let gap = want - d;
                    let (ka, kb) = if Some(a) == held { (0., gap) } else if Some(b) == held { (gap, 0.) } else { (gap * 0.5, gap * 0.5) };
                    self.pucks[a].pos = (pa.0 - ux * ka, pa.1 - uy * ka);
                    self.pucks[b].pos = (pb.0 + ux * kb, pb.1 + uy * kb);
                    self.pucks[a].goal = self.pucks[a].pos;
                    self.pucks[b].goal = self.pucks[b].pos;
                }
            }
            if !any {
                break;
            }
        }
    }

    /// The pointer came up at (x, y): a press that never moved is the face's tap, and a carried circle stays where it was let go. True when a frame is wanted.
    pub fn release(&mut self, x: f64, y: f64, env: &mut Env) -> bool {
        match self.hold.take() {
            None => false,
            Some(Hold::Pressed { i, .. }) => {
                // A puck the glass does not show centred takes no tap: the tap centres it.
                if !self.shows_centred(i) {
                    self.centred(i);
                    return true;
                }
                let (at, d) = (self.within(i, (x, y)), self.pucks[i].d);
                let took = self.pucks[i].face.tap(at.0, at.1, d, env);
                self.pucks[i].stale |= took;
                if took {
                    self.touched.push(i);
                }
                took
            }
            Some(Hold::Face { i, .. }) => {
                self.touched.push(i);
                false
            }
            Some(Hold::Circle { .. }) => {
                self.arranged = true;
                true
            }
            Some(Hold::Plane { moved, .. }) => {
                self.arranged |= moved;
                false
            }
        }
    }

    /// The pointer was taken away (the browser's cancel): what it carried stays where it is, as at a lift, and no tap is made.
    pub fn cancel(&mut self) {
        match self.hold.take() {
            Some(Hold::Face { i, .. }) => self.touched.push(i),
            Some(Hold::Circle { .. }) => self.arranged = true,
            Some(Hold::Plane { moved, .. }) => self.arranged |= moved,
            Some(Hold::Pressed { .. }) | None => {}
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
        // The turn eases as the places do, and is brought back to unit length; a half turn's straight line passes thru no length at all, and there the turn is simply the one it was going to.
        let (tx, ty) = (self.goal_turn.0 - self.turn.0, self.goal_turn.1 - self.turn.1);
        let t = (self.turn.0 + tx * part, self.turn.1 + ty * part);
        let len = libm::sqrt(t.0 * t.0 + t.1 * t.1);
        if (tx * tx + ty * ty) * self.w * self.w < SETTLED * SETTLED || len == 0. {
            self.turn = self.goal_turn;
        } else {
            self.turn = (t.0 / len, t.1 / len);
            moving = true;
        }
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

    /// A face of one grey, named by its number: a deck keeps each circle by its name's thing.
    struct Blank(usize);
    impl Face for Blank {
        fn name(&self) -> &'static str {
            ["zero", "one", "two", "three", "four", "five", "six"][self.0]
        }
        fn paint(&mut self, px: &mut [u64], _d: usize, _env: &mut Env) {
            px.fill(ferros_puck::square::solid(0x2A2A2A));
        }
        fn deadline(&self, _d: usize, _env: &Env) -> f64 {
            f64::INFINITY
        }
    }

    fn deck(n: usize, w: f64, h: f64) -> Deck {
        let faces: Vec<Box<dyn Face>> = (0..n).map(|i| Box::new(Blank(i)) as Box<dyn Face>).collect();
        let sizes: Vec<f64> = (0..n).map(|i| 1. + (i % 3) as f64 * 0.25).collect();
        Deck::new(faces, &sizes, w, h, (w * 0.5, h * 0.5), h * 0.5)
    }

    /// Two fingers turned a quarter about the glass's middle and spread to twice as far apart: every circle goes a quarter round the point between them and twice as far from it, twice as large, and the faces turn with the plane; a tap then centres a circle upright.
    #[test]
    fn the_plane_follows_two_fingers() {
        let mut d = deck(7, 1080., 2400.);
        let mut glyphs = ferros_glyphs::Glyphs::with_arena(ferros_glyphs::FONT, 1 << 15).unwrap();
        let mut env = Env { now: 0., zone: 0, base: 10, place: ferros_sky::Place::deg(0., 0.), theme: 0, glyphs: &mut glyphs };
        let was: Vec<((f64, f64), f64)> = d.pucks.iter().map(|p| (p.goal, p.goal_r)).collect();
        // The fingers left and right of the middle, then above and below it, twice as far: a quarter turn clockwise on the glass.
        d.follow(&[(440., 1200.), (640., 1200.)], &[(540., 1000.), (540., 1400.)]);
        assert!(d.turn.0.abs() < 1e-9 && (d.turn.1 - 1.).abs() < 1e-9, "the turn is {:?}", d.turn);
        for (p, (at, r)) in d.pucks.iter().zip(&was) {
            assert!((p.goal.0 + 2. * at.1).abs() < 0.5 && (p.goal.1 - 2. * at.0).abs() < 0.5, "{at:?} went to {:?}", p.goal);
            assert!((p.goal_r - 2. * r).abs() < 1e-6);
        }
        // One finger left of two carries the plane and neither sizes nor turns it.
        let at = d.pucks[0].goal;
        d.follow(&[(540., 1000.)], &[(560., 1010.)]);
        assert!((d.pucks[0].goal.0 - at.0 - 20.).abs() < 0.1 && (d.pucks[0].goal.1 - at.1 - 10.).abs() < 0.1 && d.turn.1 > 0.99);
        d.rest();
        // Kept and read back, the turn with the places.
        let kept = d.places();
        let mut e = deck(7, 1080., 2400.);
        e.restore(&kept);
        assert!(e.turn.0.abs() < 1e-3 && e.turn.1 > 0.999);
        // A tap on a circle centres it level: the plane's turn goes back to none.
        let p = (d.pucks[2].pos.0 + 540., d.pucks[2].pos.1 + 1200.);
        d.press(p.0, p.1);
        assert!(d.release(p.0, p.1, &mut env));
        assert_eq!(d.goal_turn, (1., 0.));
        assert!(d.shows_centred(2));
        while d.step(1. / 60.) {}
        assert_eq!(d.turn, (1., 0.));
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
        d.press(at.0, at.1);
        assert!(d.moved(at.0 + 300., at.1 + 300., &mut env));
        assert_eq!(d.order[0], 3);
        // Carried onto another circle's place: that one is pushed off it, and nothing lies over the held one.
        let onto = (d.pucks[5].pos.0 + 540., d.pucks[5].pos.1 + 1200.);
        assert!(d.moved(onto.0, onto.1, &mut env));
        for o in 0..7 {
            if o != 3 {
                let (dx, dy) = (d.pucks[o].pos.0 - d.pucks[3].pos.0, d.pucks[o].pos.1 - d.pucks[3].pos.1);
                assert!(libm::sqrt(dx * dx + dy * dy) >= d.pucks[o].r + d.pucks[3].r, "circle {o} lies over the carried one");
            }
        }
        assert!(d.release(onto.0, onto.1, &mut env));
        // Dropped, it stays where it was let go and the places are to be kept.
        assert!(d.arranged && d.pucks[3].goal == d.pucks[3].pos);
        // The places as the vault keeps them, on a deck of another size: each circle in the same spot of its glass, to a world unit.
        let doc = ferros_kept::deck::document(&d.places(), 1).expect("the places make a document");
        let mut half = deck(7, 540., 1200.);
        half.restore(&ferros_kept::deck::read(&doc).expect("the document reads back"));
        for (a, b) in d.pucks.iter().zip(&half.pucks) {
            assert!((a.goal.0 * 0.5 - b.goal.0).abs() < 2. && (a.goal.1 * 0.5 - b.goal.1).abs() < 2. && (a.goal_r * 0.5 - b.goal_r).abs() < 1.);
        }
        // Back's tap: the deck as it was before the carry; its swipe: the carry again.
        let dropped = d.pucks[3].goal;
        assert!(d.undo());
        assert!(d.pucks[3].goal != dropped);
        assert!(d.again());
        assert!(d.pucks[3].goal == dropped);
        // Deck's swipe packs what the carry scattered, and the eased circles arrive with none over another or past a wall.
        d.packed();
        let mut frames = 0;
        while d.step(1. / 120.) {
            frames += 1;
            assert!(frames < 1 << 12, "the ease never settles");
        }
        let r: Vec<f64> = d.pucks.iter().map(|p| p.size).collect();
        let p: Vec<(f64, f64)> = d.pucks.iter().map(|p| p.pos).collect();
        assert!(jam::overlap(&r, &p, d.k, d.room()) < 1.);
        // A tap on a puck centres it and does not reach its face; Deck's tap goes back to the view before.
        let stood = d.shot();
        let at = (d.pucks[2].goal.0 + d.mid.0, d.pucks[2].goal.1 + d.mid.1);
        d.press(at.0, at.1);
        assert!(d.release(at.0, at.1, &mut env));
        assert!(d.shows_centred(2) && d.touched.is_empty());
        assert!((d.pucks[2].goal_r - 540.).abs() < 1e-6 && d.pucks[2].goal == d.centre());
        d.fit();
        assert!(d.shot().2.iter().zip(&stood.2).all(|(a, b)| (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6));
        // Two fingers spread to twice as far apart while their middle moves: every circle twice the size about it, moved with it, and no square painted until the rest.
        while d.step(1. / 120.) {}
        let (was, side) = (d.pucks[0].goal, d.pucks[0].d);
        d.follow(&[(440., 1200.), (640., 1200.)], &[(350., 1200.), (750., 1200.)]);
        assert!((d.pucks[0].goal.0 - (was.0 * 2. + 10.)).abs() < 0.1 && d.pucks[0].d == side && d.turn == (1., 0.));
        d.rest();
        assert!(d.pucks[0].d > side);
        d.undo();
        while d.step(1. / 120.) {}
        // Zoomed out by the wheel and then fitted by Deck's tap: every circle inside the walls again, larger than the zoom left them.
        assert!(d.zoom(540., 1200., 0.5));
        let small = d.k;
        d.fit();
        let p: Vec<(f64, f64)> = d.pucks.iter().map(|p| p.goal).collect();
        assert!(d.k > small && jam::overlap(&r, &p, d.k, d.room()) < 1.);
    }
}
