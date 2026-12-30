//! The deck's drop targets (owner, 2026-11-18, his design with ferros-52's, accepted): while a kist's circle or a puck is dragged on the deck, three targets grow for the length of the drag (Back and Deck cannot be pressed mid-drag anyway).
//! Their places are the owner's of 2026-12-13: "bottom left target should be stop, top right should be restart and top left should be about or info or something that encompasses all the things, remove, permissions, fleet sharing, etc".
//!
//! - **About**, out of the top-left corner: the item's card on the Deck page, the one place for everything else (its permissions, version, storage, its unstow); the settings circle's is the About page.
//! - **Restart**, out of the top-right corner, for an item that runs: ended and started again at once, no confirm (`Map::restart`).
//! - **Stop**, out of the bottom-left corner, for an item that runs: ended at once by init, no confirm (`Map::stop`; owner, 2026-11-18: ferros apps keep every change as it happens, so there is nothing to shut down, and the camera's driver closes its stream as its holder's process ends).
//! - The Unstow target is gone (it opened the same card About opens, one step further in): unstow is on the card.
//!
//! Dropped on a target, the item and everything it pushed go back exactly where they stood before the drag (owner: "previous deck arrangement should restore after the target is dropped"), then the target acts.
//! The targets grow and shrink on shown frames (`spring`, C¹, no timer), drawn and hit by one rule: a disc about its corner (or the top's centre) of radius `level` × a quarter of the span, the one under the finger lit.
//! Each target's word follows its disc's edge, a letter at a time on an arc a letter's height inside it (owner, 2026-12-23).
//! Lit is a level of its own on the same spring (owner, 2026-12-23: "Would also be nice if it brightened and saturated and got a smidge bigger when you're over it"): as it rises the disc goes from the theme's plane to its lit colour, its edge and word with it, and swells by 2^-SWELL of its radius; the hit rule stays the disc unswollen.
//! The helm's own marks fade as the targets grow (display op 54, corner 10), so nothing is drawn over them.

use super::*;

/// The targets, by what they do.
pub const ABOUT: u8 = 1;
pub const RESTART: u8 = 2;
pub const STOP: u8 = 3;

/// A target's radius whole: the span over 2^SHARE (a quarter).
const SHARE: u32 = 2;

/// How much a lit target swells: its radius over 2^SWELL (a sixteenth).
const SWELL: u32 = 4;

/// A level on the deck's spring: where it is, where it goes, and the spring's start (the offset from the goal and the speed when the goal last changed, and the frames since).
#[derive(Default, Clone, Copy)]
struct Ease {
    level: f64,
    goal: f64,
    seg: (f64, f64, i32),
}

impl Ease {
    /// The spring toward `goal` from where the level is now, at its speed now.
    fn to(&mut self, goal: f64) {
        let (x, v) = spring(self.seg.0, self.seg.1, self.seg.2);
        let level = self.goal + x;
        self.goal = goal;
        self.seg = (level - goal, v, 0);
        self.level = level;
    }

    fn moving(&self) -> bool {
        self.level != self.goal || self.seg.1 != 0.
    }

    /// `steps` shown frames on.
    fn step(&mut self, steps: i32) {
        if !self.moving() {
            return;
        }
        let t = self.seg.2 + steps;
        let (x, v) = spring(self.seg.0, self.seg.1, t);
        // At rest once under a 256th of the way and of a 256th a frame: nothing more would show.
        if x.abs() < 1. / (1 << 8) as f64 && v.abs() < 1. / (1 << 8) as f64 {
            self.level = self.goal;
            self.seg = (0., 0., 0);
        } else {
            self.level = self.goal + x;
            self.seg.2 = t;
        }
    }
}

/// The colour `t` of the way from `a` to `b` (G#RRGGBB codes at gamma 2), mixed as light: each channel's code squared, mixed, and its root taken.
/// A `t` a little outside 0 to 1 (the spring's overshoot) gives a channel a little outside its range, which the cast to a byte ends at the range's end.
fn toward(a: u32, b: u32, t: f64) -> u32 {
    let ch = |sh: u32| {
        let (x, y) = ((a >> sh & 255) as f64, (b >> sh & 255) as f64);
        let l = x * x + (y * y - x * x) * t;
        // WHY the floor at nought: an overshoot under 0 from a dark channel would hand the root a negative.
        (libm::sqrt(l.max(0.)) as u8 as u32) << sh
    };
    ch(16) | ch(8) | ch(0)
}

/// A target's word, by what it does.
fn drop_word(what: u8) -> &'static str {
    tr(match what {
        ABOUT => Msg::PageAbout,
        RESTART => Msg::Restart,
        _ => Msg::Stop,
    })
}

/// The words' size on a target grown whole (radius `rt`): an eighth of it.
fn word_px(rt: f64) -> f64 {
    libm::floor(rt * (1. / (1 << 3) as f64))
}

/// The deck as it stood when a drag began: the circle dragged, and every circle's place and whether it was arranged (the deck's circles in their order then). Until 2026-12-04 the pack's scatter too, which the deck's undo has replaced (undo.rs): the drop puts the deck back as it stood, so its rest is no step.
pub struct Before {
    pub i: usize,
    places: Vec<(deck::At, bool)>,
}

#[derive(Default)]
pub struct Drop {
    /// The drag going on, and the deck before it.
    pub held: Option<Before>,
    /// How far the targets have grown (0 to 1; 1 while a drag goes on).
    grow: Ease,
    /// How lit each target is (0 to 1), by its place in `drop_places`: 1 for the one under the finger.
    glow: [Ease; 3],
    /// The target under the finger, 0 none.
    lit: u8,
    /// The circle the display composes in front of the targets (its op 105), by the scene's byte: the one dragged, from the drag's start until the targets have shrunk to nothing.
    pub lifted: Option<u8>,
    /// Each target's word set along its disc's edge, by its place in `drop_places`: each character's bytes in the word and the angle (radians) from the word's middle to the character's, measured once as the drag begins (`drop_begin`).
    arc: [Vec<(usize, usize, f64)>; 3],
    /// Whether this drag's item runs: Stop and Restart show for it.
    runs: bool,
    /// The panel's frame count last stepped from.
    frame_seen: Option<u32>,
    /// The helm's marks' level last sent (op 54 corner 10).
    hide_sent: u16,
}

impl Drop {
    /// Whether the targets are still growing or shrinking: the loop steps them a shown frame at a time until they rest.
    pub fn moving(&self) -> bool {
        self.grow.moving() || self.glow.iter().any(|g| g.moving())
    }

    /// The target under the finger is `lit` (0 none): each target's glow on its way there.
    fn light(&mut self, lit: u8) {
        if !self.moving() {
            self.frame_seen = None;
        }
        self.lit = lit;
        for (k, g) in self.glow.iter_mut().enumerate() {
            let goal = if lit == k as u8 + 1 { 1. } else { 0. };
            if g.goal != goal {
                g.to(goal);
            }
        }
    }
}

impl Map {
    /// A one-finger drag of circle `i` begins on the deck: the deck as it stands kept, and the targets on their way out. Nothing for a drag with an app in front or a circle open.
    pub fn drop_begin(&mut self, i: usize) {
        if self.view != View::Map || self.app_front {
            return;
        }
        let item = self.kist(i).map(|k| (k.capsule, k.is_puck()));
        self.drop.runs = item.is_some_and(|(c, puck)| if puck { self.pucks_up.contains(&c) && self.live.as_ref().is_none_or(|l| l.contains(&c)) } else { self.kist_state(&c).is_some_and(|s| s.0 == Msg::Running) });
        self.drop.held = Some(Before { i, places: self.deck.circles.iter().map(|c| (c.at, c.arranged)).collect() });
        self.drop.light(0);
        // The dragged circle in front of the targets (owner, 2026-12-23: "whatever is currently being moved on the top so that we can show it over the drop targets").
        // WHY the test: a circle past what the scene's byte names was never sent to the display (`send_scene`), so it has no byte to lift.
        self.drop.lifted = (i < SCENE_MOST).then_some(i as u8);
        self.lift_tell();
        self.drop_goal(1.);
        // Each word's characters placed along the arc their middles ride (`drop_draw`): the display's own advances at the word's size whole, so the kerning is its own.
        // A character's middle is half way between the advance of the word up to it and the advance with it; the angle is that length over the arc's radius.
        let (_, rt) = self.drop_places();
        let px = word_px(rt);
        let wide = |t: &str| if t.is_empty() { 0. } else { ferros_sys::window::width(self.display, px as u16, t.as_bytes()).expect("the display's text advance (op 28)") as f64 * (1. / (1 << 2) as f64) };
        let mut arc: [Vec<(usize, usize, f64)>; 3] = Default::default();
        for (k, a) in arc.iter_mut().enumerate() {
            let word = drop_word(k as u8 + 1);
            let all = wide(word);
            for (i, c) in word.char_indices() {
                let j = i + c.len_utf8();
                a.push((i, j, ((wide(&word[..i]) + wide(&word[..j])) * 0.5 - all * 0.5) / (rt - px)));
            }
        }
        self.drop.arc = arc;
    }

    /// The drag ended without a drop, or became something else (a second finger): the targets go, the deck as the drag left it.
    pub fn drop_cancel(&mut self) {
        if self.drop.held.take().is_some() {
            self.drop.light(0);
            self.drop_goal(0.);
        }
    }

    /// The lifted circle told to the display (op 105): its byte, or none. It takes hold with the next frame drawn.
    pub fn lift_tell(&self) {
        let mut r = [0u8; 1];
        match self.drop.lifted {
            Some(i) => call(self.display, &[105, i], &mut r),
            None => call(self.display, &[105], &mut r),
        };
    }

    /// No drag and the targets shrunk to nothing: the lifted circle goes back among the others. Not before, or it would drop behind a target still on the glass.
    fn lift_end(&mut self) {
        if self.drop.lifted.is_some() && self.drop.held.is_none() && !self.drop.grow.moving() && self.drop.grow.level <= 0. {
            self.drop.lifted = None;
            self.lift_tell();
        }
    }

    /// The spring toward `goal` from where the targets are now, at their speed now.
    fn drop_goal(&mut self, goal: f64) {
        if !self.drop.moving() {
            self.drop.frame_seen = None;
        }
        self.drop.grow.to(goal);
        self.lift_end();
    }

    /// One shown frame of the targets' spring. True while they still move.
    pub fn drop_step(&mut self, frame_count: u32) -> bool {
        if !self.drop.moving() {
            return false;
        }
        let steps = match self.drop.frame_seen {
            Some(f) => frame_count.wrapping_sub(f) as i32,
            None => 1,
        };
        self.drop.frame_seen = Some(frame_count);
        if steps <= 0 {
            return true;
        }
        self.drop.grow.step(steps);
        for g in &mut self.drop.glow {
            g.step(steps);
        }
        self.lift_end();
        // The helm's marks fade as the targets grow (display op 54, corner 10). WHY the bounds: the spring may overshoot a little past 0 or 1; the level sent is the field's range.
        let hide = (self.drop.grow.level.clamp(0., 1.) * 65535.) as u16;
        if hide != self.drop.hide_sent {
            self.drop.hide_sent = hide;
            let l = hide.to_le_bytes();
            let mut r = [0u8; 1];
            call(self.display, &[54, 10, l[0], l[1]], &mut r);
        }
        true
    }

    /// The targets' centres on the glass (pixels) and their radius whole.
    fn drop_places(&self) -> ([(u8, f64, f64); 3], f64) {
        let (w, h) = (self.w as f64, self.h as f64);
        let span = 2. * w * h / (w + h);
        ([(ABOUT, 0., 0.), (RESTART, w, 0.), (STOP, 0., h)], span / (1 << SHARE) as f64)
    }

    /// Which targets this drag shows.
    fn drop_shows(&self, what: u8) -> bool {
        match what {
            ABOUT => true,
            _ => self.drop.runs,
        }
    }

    /// The finger at (x, y) on the glass during the drag: the target under it lit, by the rule the targets are drawn with. True when that changed.
    pub fn drop_over(&mut self, x: i64, y: i64) -> bool {
        if self.drop.held.is_none() {
            return false;
        }
        let (places, rt) = self.drop_places();
        // WHY the floor: a drag that begins while the targets are still shrinking from the last starts from the spring's small overshoot below 0, and a negative radius squared would light a target the glass does not show.
        let r = rt * self.drop.grow.level.max(0.);
        let lit = places.iter().find(|&&(what, cx, cy)| self.drop_shows(what) && (x as f64 - cx) * (x as f64 - cx) + (y as f64 - cy) * (y as f64 - cy) < r * r).map_or(0, |p| p.0);
        let changed = lit != self.drop.lit;
        if changed {
            self.drop.light(lit);
        }
        changed
    }

    /// The fingers lifted. Dropped on a target: the deck back as it stood before the drag, and the target acts; what was said, for the console. None when the drag ended anywhere else (the deck as the drag left it).
    pub fn drop_lift(&mut self) -> Option<&'static str> {
        let lit = self.drop.lit;
        let before = self.drop.held.take()?;
        self.drop.light(0);
        self.drop_goal(0.);
        if lit == 0 {
            return None;
        }
        // Every circle where it stood (owner: "previous deck arrangement should restore after the target is dropped"): the dragged one and every one it pushed.
        // WHY take: a circle added or taken while the drag went on (a stow, an unstow from another device) leaves the two lists apart; only the circles both hold go back.
        for (i, &(at, arranged)) in before.places.iter().enumerate().take(self.deck.n()) {
            self.deck.circles[i].arranged = arranged;
            if self.deck.circles[i].at != at {
                self.deck.circles[i].at = at;
                self.send_move(i);
            }
        }
        let i = before.i;
        Some(match lit {
            ABOUT => self.about(i),
            RESTART => match i.checked_sub(1) {
                Some(k) => self.restart(k),
                None => "map: restart: the settings circle never stops",
            },
            _ => match i.checked_sub(1) {
                Some(k) => self.stop(k),
                None => "map: stop: the settings circle never stops",
            },
        })
    }

    /// Kist k's card on the Deck page, at its top (a row tapped, the deck's About and Unstow); a kist that wants the person's people has their choice read for it (`people_thread`).
    pub fn card_open(&mut self, k: usize) {
        self.card = self.kists.kists.get(k).map(|kist| kist.capsule);
        self.scroll = 0;
        self.clear_armed = None;
        // What it kept for itself, counted by the stower for the card's clear (drawn when it comes).
        if let Some(kist) = self.kists.kists.get(k) {
            if self.sheet_size.is_none_or(|s| s.0 != kist.capsule) {
                self.sheet_size = None;
            }
            stower::size_ask(&kist.capsule, &kist.developer, &kist.option);
        }
        if let Some(kist) = self.kists.kists.get(k).filter(|kist| kist.wants.iter().any(|w| w.right == ferros_kist::PEOPLE)) {
            let mut m = [27u8; 65];
            m[1..33].copy_from_slice(&kist.developer);
            m[33..].copy_from_slice(&kist.option);
            people_ask(&m);
        }
    }

    /// Kist k's Unstow sheet, in its card's place, at its top, at the design's defaults; what it kept for itself counted by the stower meanwhile (stower.rs `size_ask`, drawn when it comes).
    pub fn unstow_sheet(&mut self, k: usize) {
        let Some(kist) = self.kists.kists.get(k) else { return };
        self.sheet = Some(Sheet { capsule: kist.capsule, keep_data: false, keep_made: true, keep_answers: true, here_only: false });
        self.clear_armed = None;
        if self.sheet_size.is_none_or(|s| s.0 != kist.capsule) {
            self.sheet_size = None;
        }
        stower::size_ask(&kist.capsule, &kist.developer, &kist.option);
        self.scroll = 0;
    }

    /// Circle i's page: a kist's or a puck's card on the Deck page; the settings circle's, the About page.
    pub fn about(&mut self, i: usize) -> &'static str {
        let Some(k) = i.checked_sub(1).filter(|&k| k < self.kists.kists.len()) else {
            self.show_page("about");
            return "map: about: the settings";
        };
        self.card_open(k);
        self.sheet = None;
        self.show_page("deck");
        "map: about: its card"
    }

    /// Circle i's unstow asked, never done at once: its card on the Deck page with the unstow sheet open (its choices, then its Unstow), a kist's and a puck's alike.
    pub fn unstow_ask(&mut self, i: usize) -> &'static str {
        let Some(k) = i.checked_sub(1).filter(|&k| k < self.kists.kists.len()) else { return "map: unstow: the settings circle stays" };
        self.card_open(k);
        self.unstow_sheet(k);
        self.show_page("deck");
        "map: unstow: asked on its card"
    }

    /// The person's Stop on kist `k` (its card, its row on the Deck page, the deck's Stop target): one path for all of them, init's OP_STOP at once, one shot dead. A puck stopped stays down (`pucks_held`) until its circle is tapped, its circle showing its name alone meanwhile (the display draws a puck's name while it hands no square; owner: "Stopped puck shows name only").
    pub fn stop(&mut self, k: usize) -> &'static str {
        let Some((capsule, puck)) = self.kists.kists.get(k).map(|kist| (kist.capsule, kist.is_puck())) else { return "map: stop: no such kist" };
        if puck && !self.pucks_held.contains(&capsule) {
            self.pucks_held.push(capsule);
        }
        match (self.stop_now(&capsule), puck) {
            (true, true) => "map: stop: the puck ended, its name alone until tapped",
            (true, false) => "map: stop: ended",
            (false, _) => "map: stop: init did not stop it",
        }
    }

    /// The person's Restart on kist `k` (the deck's Restart target; owner, 2026-12-13): ended and started again at once, no confirm.
    /// A kist by init's OP_RELAUNCH (one shot dead, then launched with its answers as they stand; nothing for one not running).
    /// A puck by init's OP_STOP and no hold: the pucks' own start pass launches it at the kists' next bell, as it does any puck that is down and not held.
    pub fn restart(&mut self, k: usize) -> &'static str {
        let Some((capsule, puck)) = self.kists.kists.get(k).map(|kist| (kist.capsule, kist.is_puck())) else { return "map: restart: no such kist" };
        if !puck {
            self.relaunch(k);
            return "map: restart: asked of init";
        }
        self.pucks_held.retain(|c| *c != capsule);
        match self.stop_now(&capsule) {
            true => "map: restart: the puck ended, started again at the next bell",
            false => "map: restart: init did not stop the puck",
        }
    }

    /// Init's OP_STOP on `capsule`: true when it was running and is ended, or was not running.
    fn stop_now(&self, capsule: &[u8; 32]) -> bool {
        let mut m = [0u8; 33];
        m[0] = ferros_kist::launch::OP_STOP;
        m[1..].copy_from_slice(capsule);
        let mut r = [0u8; 1];
        let n = call(cap(self.grants, S_LAUNCH), &m, &mut r);
        n != ferros_sys::ERR && n >= 1 && (r[0] == ferros_kist::launch::STOPPED || r[0] == ferros_kist::launch::NOT_RUNNING)
    }

    /// Whether any target shows (grown past nothing, held or on its way out): a frame then draws them over the deck.
    pub fn drop_up(&self) -> bool {
        self.drop.grow.level > 0.
    }

    /// The targets into the deck's frame, front to back: each one's word, then its disc, then its edge; nothing at rest.
    /// First in the frame, so in front of every circle but the dragged one, which the display lifts over them (`lift_tell`): the display keeps these ops in a layer in front of the pucks' circles the GPU composes (display main.rs `over_frame`, docs/PUCK-LAYERS.md "The deck's overlay" and "The lifted circle").
    pub fn drop_draw(&self, b: &mut Batch) {
        if self.drop.grow.level <= 0. {
            return;
        }
        let (places, rt) = self.drop_places();
        let level = self.drop.grow.level;
        let th = ferros_sys::theme::current();
        // WHY the bounds: the spring overshoots a little past 1; the opacity is the field's range.
        let alpha = (level.clamp(0., 1.) * 255.) as u8;
        for (k, &(what, cx, cy)) in places.iter().enumerate() {
            if !self.drop_shows(what) {
                continue;
            }
            // How lit this one is, and the disc swollen by it.
            let lit = self.drop.glow[k].level;
            let r = rt * level * (1. + lit / (1 << SWELL) as f64);
            // The word along the disc's edge (owner, 2026-12-23: "move the words in more, make them follow the edge of the circle"), its letters' middles a letter's height inside the edge: clear of the Helm's marks in the corner.
            // Its size and its arc grow with the disc, so each letter keeps its angle (`drop_begin`) and the word its shape from nothing to whole.
            // About and Restart hang under their corners, so their letters' tops point at the corner and the word runs against the angle; Stop stands over its corner, tops outward, and runs with it.
            let grown = level * (1. + lit / (1 << SWELL) as f64);
            let px = (word_px(rt) * grown) as u16;
            let rho = (rt - word_px(rt)) * grown;
            // The word's middle on the line from the corner to the screen's centre (owner, 2026-12-23: "Can we preference the words so the center aligns with center screen, rather than 45 degrees? Should put it closer to horizontal"): on a tall glass that is nearer the disc's foot than the diagonal is, so the word lies flatter.
            let mid = libm::atan2(self.h as f64 * 0.5 - cy, self.w as f64 * 0.5 - cx);
            let (run, lean) = match what {
                STOP => (1., core::f64::consts::FRAC_PI_2),
                _ => (-1., -core::f64::consts::FRAC_PI_2),
            };
            let word = drop_word(what);
            let ink = toward(th.text, th.plane, lit);
            // WHY the size test: a word under a pixel high (the first frames of the growth) has nothing to draw, and the display is not asked for text of no size.
            if px > 0 {
                for &(i, j, a) in &self.drop.arc[k] {
                    let at = mid + run * a;
                    let turn = at + lean;
                    b.turned((cx + rho * libm::cos(at)) as i64, (cy + rho * libm::sin(at)) as i64, px, ink, alpha, (libm::cos(turn) * (1 << 14) as f64) as i16, (libm::sin(turn) * (1 << 14) as f64) as i16, &word[i..j]);
                }
            }
            b.disc(cx as i64, cy as i64, r as i64, toward(th.plane, th.lit, lit));
            b.disc(cx as i64, cy as i64, r as i64 + 2, toward(th.ring, th.text, lit));
        }
    }
}
