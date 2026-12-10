//! The steps of the deck's undo (undo.rs), apart from the map so the host can run them (tools/deck-fit, `steps_tests`).
//!
//! A step is the deck as it stood at an edge (owner, 2026-12-10: "Edges being any finger up or down or at the end of a motion"): a finger landing, a finger lifting, a motion coming to rest.
//! Back walks them from the newest to the oldest and Again forward over what Back undid, as many as there are: nothing here counts them or lets an old one go (docs/WINDOWS.md "Back undoes on the deck"; until 2026-12-10 one step was kept, taken only at a rest).
//! An edge that finds the deck as the last edge left it adds nothing, so a tap takes no level from Back; nor does a motion that is not the person's gesture (a tap's flight, Back's own travel), which only moves the start along.
//! No state but the steps and no knowledge of what a deck is: the map hands the deck as it stands (`Stood`).

use alloc::vec::Vec;

/// What a step changed, for the console.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Did {
    Move,
    Turn,
    Zoom,
    Pack,
}

/// Which edge.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Edge {
    /// A finger landed: whatever the gesture before it left moving is caught or no longer its own.
    Down,
    /// A finger lifted: what the gesture set moving (a fling, a pack's travel) is still the gesture, until its rest.
    Up,
    /// The deck came to rest: the gesture is over.
    Rest,
}

/// A deck as it stood, as the steps need it.
pub trait Stood: Clone {
    /// The same deck: nothing between the two for Back to undo.
    fn same(&self, other: &Self) -> bool;
    /// What took the deck from `from` to `to`; `pack` when the gesture was the helm's pack.
    fn did(from: &Self, to: &Self, pack: bool) -> Did;
}

pub struct Steps<S> {
    /// The deck as the last edge found it: where the next step starts.
    pub at: Option<S>,
    /// The steps Back goes back to, oldest first, each with what took the deck from it.
    pub back: Vec<(S, Did)>,
    /// The steps Back undid, the one Again goes to last.
    pub again: Vec<(S, Did)>,
    /// A gesture since the last edge (a finger moved on the plane, the helm's pack or fit) or still coasting from it: the next edge that finds the deck changed makes a step. Any other motion (a tap's flight, Back's own) moves `at` along with no step.
    pub gesture: bool,
    /// That gesture was a pack.
    pub pack: bool,
}

impl<S> Default for Steps<S> {
    fn default() -> Self {
        Steps { at: None, back: Vec::new(), again: Vec::new(), gesture: false, pack: false }
    }
}

impl<S: Stood> Steps<S> {
    /// An edge, the deck standing as `now` (or headed there): changed by a gesture since the last edge, the deck as that edge found it is a step for Back, and Again's steps are let go (a new branch); changed by anything else, or not at all, no step.
    /// The first edge only gives the start.
    pub fn edge(&mut self, now: S, e: Edge) {
        if let Some(was) = self.at.take() {
            if self.gesture && !was.same(&now) {
                let d = S::did(&was, &now, self.pack);
                self.back.push((was, d));
                self.again.clear();
            }
        }
        self.at = Some(now);
        if e != Edge::Up {
            self.gesture = false;
            self.pack = false;
        }
    }

    /// Back, the deck standing as `now`: the step to go back to and what is undone, `now` kept for Again; None with nothing to undo.
    /// A gesture no edge has taken yet is that step, back to where it began.
    /// Where it goes is the deck's place among the steps from here: Back adds none.
    pub fn back(&mut self, now: S) -> Option<(S, Did)> {
        let (to, d) = match &self.at {
            Some(r) if self.gesture && !r.same(&now) => (r.clone(), S::did(r, &now, self.pack)),
            _ => self.back.pop()?,
        };
        self.again.push((now, d));
        self.arrive(&to);
        Some((to, d))
    }

    /// Again, the deck standing as `now`: the step Back undid last and what is redone, `now` kept for Back; None with nothing to redo.
    pub fn again(&mut self, now: S) -> Option<(S, Did)> {
        let (to, d) = self.again.pop()?;
        self.back.push((now, d));
        self.arrive(&to);
        Some((to, d))
    }

    /// The deck is sent to `to` by Back or Again: the next step starts there, and the way there is no gesture.
    fn arrive(&mut self, to: &S) {
        self.at = Some(to.clone());
        self.gesture = false;
        self.pack = false;
    }

    /// Every deck kept, for the map's rescale of its world.
    pub fn each_mut(&mut self) -> impl Iterator<Item = &mut S> {
        self.at.iter_mut().chain(self.back.iter_mut().map(|e| &mut e.0)).chain(self.again.iter_mut().map(|e| &mut e.0))
    }
}
