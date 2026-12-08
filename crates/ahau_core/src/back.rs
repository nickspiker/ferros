//! Who takes the helm's Back (docs/WINDOWS.md "The helm"; owner, 2026-12-07, of the WiFi passphrase's screen: "Back button is already on the device, just make sure it works").
//!
//! The touch driver gives every reader every touch, so a tap on the helm's Back circle is seen by the map and by whatever screen of the system is in front, each deciding alone. These two functions are that decision, here so both sides hold one rule and the host can test it.
//! - **The map** (`goes`): with an app window in front the tap is that app's, sent as Escape (display op 61). The display takes Escape only for an app window; with a screen of the system in front (the keyboard's process showing the words wanted, a WiFi passphrase's screen) it answers that there is none. The tap is then that screen's own, which read the same touch (`screen_takes`), and the map does nothing with it: until 2026-12-07 the map took "no app" as "the app ended" and stepped its own page back under the screen, which stayed up.
//! - **What was in front is read at the finger's landing**, not at its lift: the screen in front acts on the lift and goes, and a map that looked only then would see the glass its own and step back as well, two levels for one tap.
//! - **A screen of the system** (`screen_takes`): a lone finger that landed on the helm's Back circle (the display's op 41 says 9 there) and lifted still is Back for that screen. A finger that moved is the helm's swipe, which is not the screen's.

/// The display's id for the helm's Back circle (op 41).
pub const HELM_BACK: u8 = 9;

/// Where a still tap on the helm's Back goes, for the map.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Back {
    /// The app window in front took Escape.
    App,
    /// Something was in front and took no Escape: a screen of the system, whose own Back this tap is, or an app that ended. Nothing more is done with the tap.
    Screen,
    /// Nothing was in front: the deck's own step back.
    Deck,
}

/// `front`: whether a window was in front of the map when the finger landed (or is now). `escape_taken`: whether the display handed Escape to an app window (asked only when `front`).
pub fn goes(front: bool, escape_taken: bool) -> Back {
    match (front, escape_taken) {
        (false, _) => Back::Deck,
        (true, true) => Back::App,
        (true, false) => Back::Screen,
    }
}

/// Whether a lone finger's tap is Back for the screen of the system in front: it landed where the display says the helm's Back circle is (`hit`, op 41's answer at the landing) and lifted without having moved.
pub fn screen_takes(hit: u8, moved: bool) -> bool {
    hit == HELM_BACK && !moved
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_deck_steps_back_only_when_nothing_was_in_front() {
        assert_eq!(goes(false, false), Back::Deck);
        // Escape is not asked with nothing in front; whatever is passed, the deck's step.
        assert_eq!(goes(false, true), Back::Deck);
    }

    #[test]
    fn an_app_in_front_takes_escape() {
        assert_eq!(goes(true, true), Back::App);
    }

    #[test]
    fn a_screen_of_the_system_in_front_keeps_the_tap_from_the_deck() {
        // The WiFi passphrase's screen up: the display has no app window for Escape, and the map's page under it must not step back.
        assert_eq!(goes(true, false), Back::Screen);
        assert_ne!(goes(true, false), Back::Deck);
    }

    #[test]
    fn one_tap_is_one_level() {
        // The screen acts on the lift and goes; the map, which saw it in front at the landing, still does nothing with that tap.
        let front_at_landing = true;
        let front_at_lift = false;
        assert_eq!(goes(front_at_landing || front_at_lift, false), Back::Screen);
        // The next tap lands with nothing in front: the deck's step (the network's view to its lists).
        assert_eq!(goes(false, false), Back::Deck);
    }

    #[test]
    fn the_screen_takes_a_still_tap_on_back_and_nothing_else() {
        assert!(screen_takes(HELM_BACK, false));
        // A swipe from the Back circle is the helm's, not the screen's.
        assert!(!screen_takes(HELM_BACK, true));
        // Deck (8), a radio's circle (0 to 4), the glass with no place of the system's (255).
        for hit in [0u8, 4, 8, 10, 255] {
            assert!(!screen_takes(hit, false));
        }
    }
}
