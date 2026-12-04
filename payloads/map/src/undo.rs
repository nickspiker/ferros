//! The deck's undo (owner, 2026-12-04: "back button def needs to reverse whatever just happened on the deck, zoom, rotate, move, whatever"; docs/WINDOWS.md "Back undoes on the deck").
//!
//! Every gesture on the plane that comes to rest is a step: a circle moved, sized or turned (one finger or two), the plane panned, turned or zoomed, the helm's pack or fit.
//! The step kept is the deck as it stood before the gesture: every circle's place by what it is (its centre, radius and own turn) and the camera (centre, zoom and turn).
//! Back's tap on the plane goes back to it, Again (Back's swipe set to forward) goes forward to the step undone, each by the travel: the circles on their springs (`Travel`) and the camera on its flight (`Map::fly`), never a cut.
//! The vault keeps the deck as it is at every lift and every rest, as before; the step is taken from what the deck was at its last rest, so the vault holds the step's end and the ring its start.
//! The scatter a pack came from (until 2026-12-04 `Map::scatter`, its own special case) is this same step.

use super::*;

/// How many steps Back takes back on the deck: one to start (owner, 2026-12-04); a longer ring is this constant made larger, nothing else.
pub const STEPS: usize = 1;

/// What a step changed, for the console.
#[derive(Clone, Copy, PartialEq)]
pub enum Did {
    Move,
    Turn,
    Zoom,
    Pack,
}

/// The deck as it stood: each circle's place by what it is, and the camera.
/// Kept in the world's scale of the moment: `Map::renormalise` rescales every kept step with the circles, so a step taken at one scale is equal to the deck it was taken from at any later one.
#[derive(Clone)]
pub struct Step {
    pub places: Vec<(CircleId, deck::Place)>,
    pub cam: Cam,
}

impl Step {
    /// The same deck: every circle in both in the same place, and the same camera.
    fn same(&self, other: &Step) -> bool {
        self.cam == other.cam && self.places.iter().all(|(id, p)| other.places.iter().find(|(k, _)| k.same(id)).is_none_or(|(_, q)| q == p))
    }
}

#[derive(Default)]
pub struct Undo {
    /// The deck as it last came to rest on the plane: the start of the next gesture's step.
    pub rested: Option<Step>,
    /// The steps Back goes back to, oldest first, at most `STEPS`, each with what took the deck from it.
    pub back: Vec<(Step, Did)>,
    /// The steps Back undid, the one Again goes to last, at most `STEPS`.
    pub again: Vec<(Step, Did)>,
    /// A gesture since the deck last rested (a finger moved on the plane, the helm's pack or fit): its rest makes a step. Any other motion (a tap's flight, Back's own) moves `rested` along with no step.
    pub gesture: bool,
    /// That gesture was a pack.
    pub pack: bool,
}

/// `e` onto the ring, its oldest dropped past `STEPS`.
fn keep(ring: &mut Vec<(Step, Did)>, e: (Step, Did)) {
    ring.push(e);
    if ring.len() > STEPS {
        ring.remove(0);
    }
}

/// What took the deck from `from` to `to`: a pack, or any circle's place changed (a move); else the camera's turn or zoom, whichever is the larger (a radian of turn against an e-fold of zoom), or its centre alone (a move).
fn did(from: &Step, to: &Step, pack: bool) -> Did {
    if pack {
        return Did::Pack;
    }
    if to.places.iter().any(|(id, p)| from.places.iter().find(|(k, _)| k.same(id)).is_some_and(|(_, q)| q != p)) {
        return Did::Move;
    }
    let (a, b) = (from.cam, to.cam);
    let (ac, as_, bc, bs) = (a.c as f64, a.s as f64, b.c as f64, b.s as f64);
    let turn = libm::fabs(libm::atan2(ac * bs - as_ * bc, ac * bc + as_ * bs));
    let zoom = libm::fabs(libm::log(b.z as f64 / a.z as f64));
    if turn == 0. && zoom == 0. {
        Did::Move
    } else if turn > zoom {
        Did::Turn
    } else {
        Did::Zoom
    }
}

impl Map {
    /// The deck as it stands, or where it is headed: each travelling circle where its travel lands it, the camera where its flight lands.
    pub fn heading(&self) -> Step {
        let mut places = self.placed();
        if let Some(t) = &self.travel {
            // WHY the least: a circle stowed or unstowed since the travel began is on one list and not the other (as `step_travel`).
            for i in 0..t.n.min(places.len()) {
                places[i].1.at = deck::At { x: t.land[i].0, y: t.land[i].1 };
                places[i].1.r = t.size[i].0;
                places[i].1.turn = t.size[i].1;
            }
        }
        Step { places, cam: self.target.unwrap_or(self.cam) }
    }

    /// A finger landed: the deck as it stands is where the next step starts, once one was never taken (the map's start, the deck placed afresh).
    pub fn undo_seed(&mut self) {
        if self.undo.rested.is_none() && self.view == View::Map && !self.app_front {
            self.undo.rested = Some(self.heading());
        }
    }

    /// The deck placed afresh (the person's list or arrangement read again): the next touch takes its start from what is on the glass then. The steps kept stay; each finds its circles by what they are.
    pub fn undo_forget_rest(&mut self) {
        self.undo.rested = None;
    }

    /// The deck came to rest on the plane (the lift with nothing coasting, or the motion after it ended): a gesture since the last rest is a step, the deck as it stood before it kept for Back, and Again's steps let go (a new branch); any other motion only moves the start along.
    pub fn undo_rest(&mut self) {
        if self.view != View::Map || self.app_front || self.target.is_some() || self.travel.is_some() || self.launching.is_some() || self.pan.is_some() {
            return;
        }
        let now = self.heading();
        if let Some(was) = self.undo.rested.take() {
            if self.undo.gesture && !was.same(&now) {
                let d = did(&was, &now, self.undo.pack);
                keep(&mut self.undo.back, (was, d));
                self.undo.again.clear();
            }
        }
        self.undo.rested = Some(now);
        self.undo.gesture = false;
        self.undo.pack = false;
    }

    /// Back's tap on the plane: the last step undone, the deck travelling back to it; a gesture still on its way (a pack landing, a fling coasting) is that step, back to where it began. What was undone, for the console; None with nothing to undo (Back then goes a level back, `back_step`).
    pub fn undo_step(&mut self) -> Option<&'static str> {
        if self.view != View::Map || self.app_front || self.launching.is_some() {
            return None;
        }
        let now = self.heading();
        let (to, d) = match &self.undo.rested {
            Some(r) if self.undo.gesture && !r.same(&now) => (r.clone(), did(r, &now, self.undo.pack)),
            _ => self.undo.back.pop()?,
        };
        keep(&mut self.undo.again, (now, d));
        self.go_to(&to, "back where they stood");
        Some(match d {
            Did::Move => "map: back: undid the last move",
            Did::Turn => "map: back: undid the last turn",
            Did::Zoom => "map: back: undid the last zoom",
            Did::Pack => "map: back: undid the last pack",
        })
    }

    /// Whether Again has a step to go forward to.
    pub fn redo_waits(&self) -> bool {
        self.view == View::Map && !self.app_front && self.launching.is_none() && !self.undo.again.is_empty()
    }

    /// Again on the plane: the step Back undid last done again, the deck travelling forward to it. What was redone, for the console; None with nothing to redo.
    pub fn again_step(&mut self) -> Option<&'static str> {
        if !self.redo_waits() {
            return None;
        }
        let (to, d) = self.undo.again.pop()?;
        let now = self.heading();
        keep(&mut self.undo.back, (now, d));
        self.go_to(&to, "where they went again");
        Some(match d {
            Did::Move => "map: again: redid the last move",
            Did::Turn => "map: again: redid the last turn",
            Did::Zoom => "map: again: redid the last zoom",
            Did::Pack => "map: again: redid the last pack",
        })
    }

    /// The deck travels to `s`: each circle to its place there (a circle it holds no place for stays), its radius and its own turn on the same spring (`travel_to`), and the camera flies to its camera (`fly`).
    /// That is the deck's new rest, with no step of its own: Back and Again move along the ring, they do not add to it.
    fn go_to(&mut self, s: &Step, what: &'static str) {
        self.undo.rested = Some(s.clone());
        self.undo.gesture = false;
        self.undo.pack = false;
        // The camera goes elsewhere: Deck no longer goes back to a view before a centred puck, and a fling stops where it is.
        self.puck_view = None;
        self.pan = None;
        let n = self.deck.n();
        let mut land = Vec::with_capacity(n);
        let mut size = Vec::with_capacity(n);
        let mut differs = self.travel.is_some();
        for i in 0..n {
            let c = self.deck.circles[i];
            let p = s.places.iter().find(|(k, _)| k.same(&c.id)).map_or(c.place(), |(_, p)| *p);
            differs |= p != c.place();
            land.push((p.at.x, p.at.y));
            size.push((p.r, p.turn));
        }
        if differs {
            self.travel_to(&land, &size, s.cam, what);
        }
        if s.cam != self.cam || self.target.is_some() {
            self.fly(s.cam);
        }
        self.settling = true;
        self.frame_seen = None;
        self.draw();
    }

    /// The world rescaled by `z` (`renormalise`): every kept step with it, as the circles are (`near` on places and radii, `rez` on the camera), so each stays equal to the deck it was taken from.
    pub fn undo_rescale(&mut self, near: impl Fn(i64) -> i64, rez: impl Fn(Cam) -> Cam) {
        let Undo { rested, back, again, .. } = &mut self.undo;
        for s in rested.iter_mut().chain(back.iter_mut().map(|e| &mut e.0)).chain(again.iter_mut().map(|e| &mut e.0)) {
            for (_, p) in s.places.iter_mut() {
                p.at.x = near(p.at.x);
                p.at.y = near(p.at.y);
                // As the circles' own radius is rescaled (`renormalise`), so the two stay equal.
                p.r = near(p.r).max(1);
            }
            s.cam = rez(s.cam);
        }
    }
}
