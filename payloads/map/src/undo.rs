//! The deck's undo (owner, 2026-12-04: "back button def needs to reverse whatever just happened on the deck, zoom, rotate, move, whatever"; docs/WINDOWS.md "Back undoes on the deck").
//!
//! A gesture on the plane makes steps: a circle moved, sized or turned (one finger or two), the plane panned, turned or zoomed, the helm's pack or fit.
//! A step is the deck as it stood at an edge (owner, 2026-12-10: "Edges being any finger up or down or at the end of a motion"), where a gesture changed it since the edge before: every circle's place by what it is (its centre, radius and own turn) and the camera (centre, zoom and turn).
//! Back's tap on the plane goes back a step, and again for the one before, as many as there are; Again (Back's swipe set to forward) goes forward over the steps undone; each by the travel: the circles on their springs (`Travel`) and the camera on its flight (`Map::fly`), never a cut.
//! The steps themselves, with no map in them, are steps.rs, which the host tests (tools/deck-fit); here is what a deck is to them and where the map takes its edges.
//! Until 2026-12-10 one step was kept (`STEPS`), taken only when the whole deck came to rest: a second Back found nothing and went a level back instead (out to every circle), and a finger added or lifted within a session, or a fling's start, was no step (owner: "the back button doesn't actually go back thru the deck arrangement edges").
//! The vault keeps the deck as it is at every lift and every rest, as before; the steps live in this process alone.
//! The scatter a pack came from (until 2026-12-04 `Map::scatter`, its own special case) is such a step.

use super::*;
pub use steps::{Did, Edge};

/// The deck as it stood: each circle's place by what it is, and the camera.
/// Kept in the world's scale of the moment: `Map::renormalise` rescales every kept step with the circles, so a step taken at one scale is equal to the deck it was taken from at any later one.
#[derive(Clone)]
pub struct Step {
    pub places: Vec<(CircleId, deck::Place)>,
    pub cam: Cam,
}

impl steps::Stood for Step {
    /// The same deck: every circle in both in the same place, and the same camera.
    fn same(&self, other: &Step) -> bool {
        self.cam == other.cam && self.places.iter().all(|(id, p)| other.places.iter().find(|(k, _)| k.same(id)).is_none_or(|(_, q)| q == p))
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
}

/// The deck's steps (steps.rs).
pub type Undo = steps::Steps<Step>;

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

    /// The deck placed afresh (the person's list or arrangement read again): the next edge takes its start from what is on the glass then. The steps kept stay; each finds its circles by what they are.
    pub fn undo_forget_rest(&mut self) {
        self.undo.at = None;
    }

    /// An edge on the plane (steps.rs): a finger landed or lifted, or the deck came to rest after a lift. The deck is taken as it stands or where it is headed (`heading`), so a travel or a flight a finger lands on or lifts from is taken once, by where it lands.
    /// Not with a circle open, an app in front or a launch flight under way: those are not the deck's arrangement, and the edge after them takes the deck as it finds it.
    pub fn undo_edge(&mut self, e: Edge) {
        if self.view != View::Map || self.app_front || self.launching.is_some() {
            return;
        }
        let now = self.heading();
        self.undo.edge(now, e);
    }

    /// Back's tap on the plane: the last step undone, the deck travelling back to it. What was undone, for the console; None with nothing to undo (Back then goes a level back, `back_step`).
    pub fn undo_step(&mut self) -> Option<&'static str> {
        if self.view != View::Map || self.app_front || self.launching.is_some() {
            return None;
        }
        let now = self.heading();
        let (to, d) = self.undo.back(now)?;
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
        let now = self.heading();
        let (to, d) = self.undo.again(now)?;
        self.go_to(&to, "where they went again");
        Some(match d {
            Did::Move => "map: again: redid the last move",
            Did::Turn => "map: again: redid the last turn",
            Did::Zoom => "map: again: redid the last zoom",
            Did::Pack => "map: again: redid the last pack",
        })
    }

    /// The deck travels to `s`: each circle to its place there (a circle it holds no place for stays), its radius and its own turn on the same spring (`travel_to`), and the camera flies to its camera (`fly`).
    /// That is where the next step starts, with no step of its own (`Steps::back`, `Steps::again`): Back and Again move along the steps, they do not add to them.
    fn go_to(&mut self, s: &Step, what: &'static str) {
        // The camera goes elsewhere: Deck no longer goes back to a view before a centred puck, and a fling stops where it is.
        self.puck_view = None;
        self.ghosts = [None; gesture::SLOTS];
        self.thrown.clear();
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
        for s in self.undo.each_mut() {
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
