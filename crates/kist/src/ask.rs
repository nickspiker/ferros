//! Asking the person for a right, and asking again (docs/KISTS.md "Asking again"; owner, 2026-12-11: "I also wanted to make a point on the requesting permissions repeatedly, no limit. Do put an option in to disable permission requests tho so they can manually go in and tell it to stop if they want."; "the permissions is meant for kists, pucks, anything that needs to ask me for something.").
//!
//! The rule, in one place, for whatever asks the person for a right of a kist or a puck:
//! - **A yes is asked once, ever.** A right the person granted is never asked for again, here or on any device of theirs.
//! - **A no is not final.** A right the person refused may be asked for again when their own action in that kist next needs it, with no count kept and no wait between.
//! - **The person can stop the asking**, a kist at a time ([`Kist::again`], its switch on the kist's card, on while they never chose): off, a refused right stays refused and nothing is asked, until they change it in settings.
//! - **One question a gesture.** A question is put only against the one-shot [`Ticket`] the input path hands a kist with a fresh gesture, and putting it spends the ticket: no gesture, no question, and no second question from the same gesture. So a kist can never ask at its launch, from behind, or twice for one touch, and that is the whole limit: no counter and no timer.
//!
//! [`ask`] is that rule.
//! The first-start question (the map's, at the tap that launches a kist) is not under it: it shows the wants never answered ([`Kist::unanswered`]) and nothing refused, so a launch never asks again.

use crate::{asked_right, Kist};

/// The one-shot ticket of a gesture (owner, 2026-11-10: a kist can put a question only while holding the one-shot ticket the input path hands it with a fresh gesture).
/// Handed when a finger lands in the kist's own window or on its puck; spent by the one question it lets thru; a gesture that follows hands another, and one never spent is replaced, never added to.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Ticket(bool);

impl Ticket {
    /// A fresh gesture of the person's in the kist: one ticket, whether or not one was already held (two gestures with no question between are one ticket still).
    pub fn hand(&mut self) {
        self.0 = true;
    }

    /// Whether a ticket is held.
    pub fn held(&self) -> bool {
        self.0
    }

    /// The ticket taken for a question: true once, then false until the next gesture.
    fn spend(&mut self) -> bool {
        core::mem::take(&mut self.0)
    }
}

/// What becomes of a kist's ask for one right.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ask {
    /// Not a right the person is asked for by this kist: one its capsule does not declare, or of the implicit set. Nothing is asked.
    Never,
    /// The person granted it: the kist holds it (from its next start when the yes came while it ran). Nothing is asked.
    Held,
    /// The question is put to the person, and the ticket is spent. `again` when they refused this right before (a first ask otherwise).
    Put { again: bool },
    /// Refused, and the person stopped this kist's asking: the right stays an empty slot and nothing is shown.
    Silent,
    /// A question would be put, but no ticket is held: no gesture of the person's since the last question (the kist is behind, just launched, or already asked for this touch). Nothing is shown.
    NoGesture,
}

/// The rule: what becomes of `kist` asking for `right` now, with the ticket its last gesture left it.
/// The ticket is spent only by a question put, so an ask that needs none (granted, silent, never) leaves the gesture's one question for a right that can still be asked for.
pub fn ask(kist: &Kist, right: u8, ticket: &mut Ticket) -> Ask {
    let Some(want) = kist.wants.iter().find(|w| w.right == right).filter(|_| asked_right(right)) else { return Ask::Never };
    let again = match want.answer {
        Some((true, _)) => return Ask::Held,
        Some((false, _)) if !kist.asks_again() => return Ask::Silent,
        Some((false, _)) => true,
        None => false,
    };
    if ticket.spend() {
        Ask::Put { again }
    } else {
        Ask::NoGesture
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Decl, Kists, PUCK};
    use alloc::string::String;
    use alloc::vec::Vec;

    const GPS: u8 = 6;
    const UDP: u8 = 7;
    const CAMERA: u8 = 9;

    /// A list with one kist that wants GPS, the network and the camera, all three answered as given.
    fn list(answers: [Option<bool>; 3]) -> Kists {
        let mut k = Kists::default();
        let d = Decl { name: String::from("Mahere"), wants: [GPS, UDP, CAMERA].iter().map(|r| (*r, String::from("why"))).collect(), marks: alloc::vec::Vec::new() };
        let i = k.stow([1; 32], [2; 32], [3; 32], &d);
        for (w, a) in k.kists[i].wants.iter_mut().zip(answers) {
            w.answer = a.map(|g| (g, 5));
        }
        k
    }

    /// A gesture's ticket.
    fn gesture() -> Ticket {
        let mut t = Ticket::default();
        t.hand();
        t
    }

    /// A yes is asked once, ever: with a ticket or without, switch on or off, nothing is asked and the ticket stays.
    #[test]
    fn a_yes_is_never_asked_again() {
        let mut k = list([Some(true), Some(false), None]);
        for again in [None, Some((true, 9)), Some((false, 9))] {
            k.kists[0].again = again;
            let mut t = gesture();
            assert_eq!(ask(&k.kists[0], GPS, &mut t), Ask::Held);
            assert!(t.held(), "a granted right spends no gesture");
            assert_eq!(ask(&k.kists[0], GPS, &mut Ticket::default()), Ask::Held);
        }
    }

    /// A no, then a new gesture: asked again, each time the person's action needs it, with no count and no wait.
    #[test]
    fn a_no_then_a_new_gesture_asks_again() {
        let mut k = list([Some(true), None, Some(true)]);
        // The first ask, at the person's first action that needs the network.
        let mut t = gesture();
        assert_eq!(ask(&k.kists[0], UDP, &mut t), Ask::Put { again: false });
        // They say no.
        k.kists[0].wants[1].answer = Some((false, 6));
        // The same gesture asks nothing more.
        assert_eq!(ask(&k.kists[0], UDP, &mut t), Ask::NoGesture);
        // Every gesture after it may ask again, as often as the person acts: 2^8 times here, the answer no each time.
        for n in 0..1 << 8 {
            t.hand();
            assert_eq!(ask(&k.kists[0], UDP, &mut t), Ask::Put { again: true }, "ask {n}");
            k.kists[0].wants[1].answer = Some((false, 7 + n));
        }
        // Until a yes: never again.
        k.kists[0].wants[1].answer = Some((true, 1 << 10));
        t.hand();
        assert_eq!(ask(&k.kists[0], UDP, &mut t), Ask::Held);
    }

    /// The switch off: a refused right stays refused with nothing shown, gesture or not, and the gesture is not spent; on again, the next gesture asks.
    #[test]
    fn the_switch_off_keeps_it_silent() {
        let mut k = list([Some(false), Some(true), Some(false)]);
        assert!(k.kists[0].asks_again(), "on while the person never chose");
        k.kists[0].again = Some((false, 9));
        assert!(!k.kists[0].asks_again());
        let mut t = gesture();
        assert_eq!(ask(&k.kists[0], GPS, &mut t), Ask::Silent);
        assert_eq!(ask(&k.kists[0], CAMERA, &mut t), Ask::Silent);
        assert!(t.held());
        // A want never answered is still asked: the switch stops the asking again, not a first question.
        k.kists[0].wants[2].answer = None;
        assert_eq!(ask(&k.kists[0], CAMERA, &mut t), Ask::Put { again: false });
        // Switched on again.
        k.kists[0].again = Some((true, 10));
        t.hand();
        assert_eq!(ask(&k.kists[0], GPS, &mut t), Ask::Put { again: true });
    }

    /// One question a gesture: a kist that asks for every refused right at one touch puts one question, and with no gesture (at launch, behind) none.
    #[test]
    fn one_question_a_gesture_and_none_without() {
        let k = list([Some(false), Some(false), Some(false)]);
        let mut none = Ticket::default();
        for r in [GPS, UDP, CAMERA] {
            assert_eq!(ask(&k.kists[0], r, &mut none), Ask::NoGesture);
        }
        let mut t = gesture();
        // Two gestures with no question between are one ticket.
        t.hand();
        let put: Vec<Ask> = [GPS, UDP, CAMERA, GPS].iter().map(|r| ask(&k.kists[0], *r, &mut t)).collect();
        assert_eq!(put, [Ask::Put { again: true }, Ask::NoGesture, Ask::NoGesture, Ask::NoGesture]);
    }

    /// Only a declared, asked right is ever asked for: the implicit set, a puck's circle and a right the capsule does not declare are never, and spend nothing.
    #[test]
    fn only_a_declared_asked_right_is_asked_for() {
        let mut k = list([None, None, None]);
        let d = Decl { name: String::from("Tide"), wants: [PUCK, GPS].iter().map(|r| (*r, String::from("why"))).collect(), marks: alloc::vec::Vec::new() };
        let p = k.stow([4; 32], [5; 32], [6; 32], &d);
        let mut t = gesture();
        // Display (0) is implicit, Bluetooth (14) undeclared, the puck's circle never asked.
        assert_eq!(ask(&k.kists[0], 0, &mut t), Ask::Never);
        assert_eq!(ask(&k.kists[0], crate::BLUETOOTH, &mut t), Ask::Never);
        assert_eq!(ask(&k.kists[p], PUCK, &mut t), Ask::Never);
        assert!(t.held());
        // A puck asks as a kist does.
        k.kists[p].wants[1].answer = Some((false, 3));
        assert_eq!(ask(&k.kists[p], GPS, &mut t), Ask::Put { again: true });
    }

    /// The switch is the kist's in the person's list: it round trips, an update keeps it, an unstow keeps it with the answers and a stow again finds it, and forgetting the answers forgets it.
    #[test]
    fn the_switch_is_kept_with_the_kist() {
        let mut k = list([Some(false), Some(true), None]);
        // Never chosen: nothing written, and a list from before reads the same.
        let doc = k.build(1).unwrap();
        assert_eq!(Kists::parse(&doc).unwrap().kists[0].again, None);
        k.kists[0].again = Some((false, 40));
        let back = Kists::parse(&k.build(2).unwrap()).unwrap();
        assert_eq!(back, k);
        assert_eq!(back.kists[0].again, Some((false, 40)));
        // An update (a new capsule of the same kist) keeps it.
        let d = Decl { name: String::from("Mahere"), wants: [GPS, UDP].iter().map(|r| (*r, String::from("why"))).collect(), marks: alloc::vec::Vec::new() };
        let i = k.stow([9; 32], [2; 32], [3; 32], &d);
        assert_eq!(k.kists[i].again, Some((false, 40)));
        // An unstow keeps it with the answers, and it round trips there.
        k.remove(&[2; 32], &[3; 32]).unwrap();
        assert_eq!(k.kept[0].again, Some((false, 40)));
        let back = Kists::parse(&k.build(3).unwrap()).unwrap();
        assert_eq!(back.kept, k.kept);
        // A stow again finds it.
        let mut again = k.clone();
        let i = again.stow([9; 32], [2; 32], [3; 32], &d);
        assert_eq!(again.kists[i].again, Some((false, 40)));
        assert!(again.kept.is_empty());
        // Forgotten with the answers (the unstow sheet's "your answers" unticked): a stow again starts with the asking on.
        assert!(k.forget(&[2; 32], &[3; 32]));
        let i = k.stow([9; 32], [2; 32], [3; 32], &d);
        assert_eq!(k.kists[i].again, None);
        assert!(k.kists[i].asks_again());
        // Switched off for a kist with no answer given at all: the unstow keeps the switch alone.
        let mut lone = list([None, None, None]);
        lone.kists[0].again = Some((false, 41));
        lone.remove(&[2; 32], &[3; 32]).unwrap();
        assert_eq!(lone.kept.len(), 1);
        assert!(lone.kept[0].answers.is_empty());
        assert_eq!(Kists::parse(&lone.build(4).unwrap()).unwrap().kept[0].again, Some((false, 41)));
    }
}
