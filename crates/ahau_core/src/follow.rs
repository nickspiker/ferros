//! The device settings that follow the person (docs/SETTINGS.md "What follows the person"; owner, 2026-12-11: a person's choice belongs to the identity and follows them to every device).
//!
//! One table, read by the three that carry a choice: the kernel (kernel follow.rs, which keeps each setting's value, the identity's as last written and the follow switch in the device's document), the identity service (payloads/fgtw, which writes the person's space's facts to the kernel) and the settings pages (payloads/map, which hand the person's choice to the identity service).
//! - **A setting is a number here**: its place in [`ALL`], counted from 0, the word the three pass between them on one device and never kept or sent. In the person's space each is a fact of its own kind, by its English words (the fgtw crate's space/kinds.rs; ferros_space `settings`).
//! - **A value is a u64**: a preference's byte (a signed one as its byte, two's complement), a sound knob's word, a guard's 1 or 0.
//! - **The rule** (kernel follow.rs has it whole): the identity's value is applied to a device that follows when it differs from the one last written there; a choice made on the device stands until then. Nothing of a device's document is read up into the identity.

/// Where the kernel keeps a setting's value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Store {
    /// A byte of the preferences block, by its index (ferros_sys `PREF_*`).
    Pref(u8),
    /// A value knob of a link's control block: the link, the slot (ferros_sys `control`).
    Knob(u8, u8),
    /// A "require attest" guard, by its bit ([`crate::approve::guard`]). Tightened only: the identity's on turns it on, its off turns nothing off (off is an approve on that device).
    Guard(u8),
}

/// One setting that follows the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Setting {
    /// Its name, English: the stem of its two fields in the device's document, `<name>_identity` and `<name>_follow`, and how ferros_space finds its fact.
    pub name: &'static str,
    /// The document's field for the identity's value as its service last wrote it.
    pub identity: &'static str,
    /// The document's field for the follow switch (1, or absent, the device follows).
    pub follow: &'static str,
    pub store: Store,
    /// Whether its byte is a signed one.
    pub signed: bool,
}

const fn s(name: &'static str, identity: &'static str, follow: &'static str, store: Store, signed: bool) -> Setting {
    Setting { name, identity, follow, store, signed }
}

/// The sound's link among the control blocks (ferros_sys control `SOUND`).
pub const SOUND_LINK: u8 = 9;

/// The settings' numbers, their places in [`ALL`].
pub const LAYOUT: u8 = 0;
pub const WHITE: u8 = 1;
pub const THEME: u8 = 2;
pub const SCALE: u8 = 3;
pub const DITHER: u8 = 4;
pub const SCOPE: u8 = 5;
pub const SOUND_MODE: u8 = 6;
pub const HELM: u8 = 7;
pub const PROX_WAKE: u8 = 8;
pub const TORCH_LEVEL: u8 = 9;
pub const TORCH_STROBE: u8 = 10;
pub const TORCH_DUTY: u8 = 11;
pub const TORCH_TIMEOUT: u8 = 12;
/// The four classes' levels, media first: `SOUND_DOWN` + the class.
pub const SOUND_DOWN: u8 = 13;
pub const SOUND_SILENT: u8 = 17;
pub const SOUND_SLEEP: u8 = 18;
/// The two guards, the charge cap's first, then developer mode's; a guard's own place is [`of_guard`], since the guards' numbers ([`crate::approve::guard`]) have a gap where the start-into guard was until 2026-12-12.
pub const GUARD: u8 = 19;
/// Whether an alert's level follows the music's loudness (docs/AUDIO.md "The alert follows the music"; owner, 2026-12-11: "Alerts follow music, sure"), after the guards.
/// It was 22 until 2026-12-12, when the start-into guard's row went: the kernel, the identity service and the settings pages pass these numbers between them, so the three go on a device together.
pub const SOUND_ALERT_MUSIC: u8 = 21;
/// How coarse the place a puck keeps is (ferros_sys `place`, docs/PUCKS.md; owner, 2026-12-13: "let's use morton, pick a default and let the user adjust"), after the rest so no other number moved.
pub const PLACE: u8 = 22;
/// How many there are.
pub const COUNT: usize = 23;
/// Not one of [`ALL`]: every kist's sound level and mute, as many as there are kists, which have one follow switch between them (the kernel's `kist_sound_follow`) and this number in the calls that read and set a switch.
pub const KIST_SOUND: u8 = COUNT as u8;

/// Every setting that follows the person, by its number.
pub const ALL: [Setting; COUNT] = [
    s("layout", "layout_identity", "layout_follow", Store::Pref(12), false),
    s("white", "white_identity", "white_follow", Store::Pref(11), false),
    s("theme", "theme_identity", "theme_follow", Store::Pref(5), false),
    s("scale", "scale_identity", "scale_follow", Store::Pref(14), true),
    s("dither", "dither_identity", "dither_follow", Store::Pref(4), false),
    s("scope", "scope_identity", "scope_follow", Store::Pref(7), false),
    // The mode's own field is `sound`; `sound_follow` is the alerts' follow of the music, a knob, so the mode's two fields take another stem.
    s("sound_mode", "sound_mode_identity", "sound_mode_follow", Store::Pref(39), false),
    s("helm", "helm_identity", "helm_follow", Store::Pref(47), false),
    s("prox_wake", "prox_wake_identity", "prox_wake_follow", Store::Pref(6), false),
    s("torch_level", "torch_level_identity", "torch_level_follow", Store::Pref(42), false),
    s("torch_strobe", "torch_strobe_identity", "torch_strobe_follow", Store::Pref(43), false),
    s("torch_duty", "torch_duty_identity", "torch_duty_follow", Store::Pref(44), true),
    s("torch_timeout", "torch_timeout_identity", "torch_timeout_follow", Store::Pref(45), false),
    s("sound_down_media", "sound_down_media_identity", "sound_down_media_follow", Store::Knob(SOUND_LINK, 1), false),
    s("sound_down_alert", "sound_down_alert_identity", "sound_down_alert_follow", Store::Knob(SOUND_LINK, 2), false),
    s("sound_down_voice", "sound_down_voice_identity", "sound_down_voice_follow", Store::Knob(SOUND_LINK, 3), false),
    s("sound_down_alarm", "sound_down_alarm_identity", "sound_down_alarm_follow", Store::Knob(SOUND_LINK, 4), false),
    s("sound_silent", "sound_silent_identity", "sound_silent_follow", Store::Knob(SOUND_LINK, 5), false),
    s("sound_sleep", "sound_sleep_identity", "sound_sleep_follow", Store::Knob(SOUND_LINK, 6), false),
    s("guard_charge_cap", "guard_charge_cap_identity", "guard_charge_cap_follow", Store::Guard(crate::approve::guard::CHARGE_CAP), false),
    s("guard_developer", "guard_developer_identity", "guard_developer_follow", Store::Guard(crate::approve::guard::DEVELOPER), false),
    // The device document's own field for it is `sound_follow`, which reads as a follow switch here, so its two fields take another stem (as the mode's).
    s("sound_alert_music", "sound_alert_music_identity", "sound_alert_music_follow", Store::Knob(SOUND_LINK, 9), false),
    // The device document's own field is `place_depth`.
    s("place_depth", "place_depth_identity", "place_depth_follow", Store::Pref(10), false),
];

/// The kists' sound's two fields in the device's document: the identity's nodes as last written (one field a kist: its thing, its level, muted) and the one follow switch.
pub const KIST_SOUND_IDENTITY: &str = "kist_sound_identity";
pub const KIST_SOUND_FOLLOW: &str = "kist_sound_follow";

/// The setting kept in preference `index`, if one follows the person.
pub fn of_pref(index: u64) -> Option<u8> {
    ALL.iter().position(|a| matches!(a.store, Store::Pref(i) if i as u64 == index)).map(|i| i as u8)
}

/// The setting that is guard `g`, if one follows the person.
pub fn of_guard(g: u8) -> Option<u8> {
    ALL.iter().position(|a| matches!(a.store, Store::Guard(x) if x == g)).map(|i| i as u8)
}

/// The setting kept in knob `slot` of `link`, if one follows the person.
pub fn of_knob(link: u64, slot: u64) -> Option<u8> {
    ALL.iter().position(|a| matches!(a.store, Store::Knob(l, k) if l as u64 == link && k as u64 == slot)).map(|i| i as u8)
}

/// Whether `value` is one setting `setting` can hold.
/// WHY: a value reaches a device from the person's space, which another device wrote, and from a settings page's request; one outside its setting's range is refused at each, never cut to fit.
/// The ranges are the kernel's own (process.rs `pref_valid`, which the kernel checks as well) and the sound's (ferros_sys audio: a level a byte, a rule a bit for each of four classes).
pub fn ok(setting: u8, value: u64) -> bool {
    match setting {
        LAYOUT => value < 2,
        WHITE => value < 3,
        THEME => value < 4,
        // A signed byte within 64 either side of 0.
        SCALE => value <= 0xFF && (value as u8 as i8).unsigned_abs() <= 64,
        DITHER => value < 2,
        SCOPE => value <= 6,
        SOUND_MODE => value < 3,
        // Five choices, a bit each.
        HELM => value < 1 << 5,
        PROX_WAKE => value < 2,
        TORCH_LEVEL => value <= 0xFF,
        TORCH_STROBE => value <= 6 * (1 << 5) + 1,
        // A signed byte within 120 either side of 0.
        TORCH_DUTY => value <= 0xFF && (value as u8 as i8).unsigned_abs() <= 120,
        TORCH_TIMEOUT => value <= 10 * (1 << 4) + 1,
        // SOUND_DOWN's four: a level is a byte.
        13..=16 => value <= 0xFF,
        // Four classes, a bit each.
        SOUND_SILENT | SOUND_SLEEP => value < 1 << 4,
        // GUARD's two: on or off.
        19..=20 => value < 2,
        // On or off.
        SOUND_ALERT_MUSIC => value < 2,
        // The default, or a depth from the coarsest to the finest (ferros_sys `place`).
        PLACE => value == 0 || (value >= 6 && value <= 14),
        _ => false,
    }
}

/// The rule, whole: the identity's value `new` arrives for `setting` at a device that last kept `was` as the identity's and keeps its own (`own`) or follows. The value to put into effect there, or None for nothing.
/// - Nothing on a device that keeps its own, and nothing when the identity's value is the one last kept: a choice made on the device since then stands until the identity's next changes.
/// - A fresh device has kept none (`was` None), so the identity's first value is always put into effect; a device told to follow again asks with `was` None for the same reason.
/// - A guard is tightened only: its on is put into effect, its off never.
pub fn arrives(setting: u8, was: Option<u64>, new: Option<u64>, own: bool) -> Option<u64> {
    if own || new == was {
        return None;
    }
    let v = new?;
    // WHY `get`: the number is the caller's (the kernel's syscall, checked there too); one past the table is no setting and puts nothing into effect.
    match ALL.get(setting as usize)?.store {
        Store::Guard(_) if v != 1 => None,
        _ => Some(v),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_numbers_are_the_tables_places() {
        assert_eq!(ALL[LAYOUT as usize].name, "layout");
        assert_eq!(ALL[SOUND_MODE as usize].name, "sound_mode");
        assert_eq!(ALL[TORCH_TIMEOUT as usize].name, "torch_timeout");
        for class in 0..4u8 {
            assert_eq!(ALL[(SOUND_DOWN + class) as usize].store, Store::Knob(SOUND_LINK, 1 + class));
        }
        assert_eq!(ALL[SOUND_SILENT as usize].name, "sound_silent");
        assert_eq!(ALL[SOUND_SLEEP as usize].name, "sound_sleep");
        for g in [crate::approve::guard::CHARGE_CAP, crate::approve::guard::DEVELOPER] {
            assert_eq!(ALL[of_guard(g).unwrap() as usize].store, Store::Guard(g));
        }
        assert_eq!(of_guard(crate::approve::guard::CHARGE_CAP), Some(GUARD));
        assert_eq!(of_guard(crate::approve::guard::DEVELOPER), Some(GUARD + 1));
        // The start-into guard went with its setting (2026-12-12): its number is no setting.
        assert_eq!(of_guard(1), None);
        assert!(ALL.iter().all(|a| !a.name.contains("start_into")));
        assert_eq!(ALL[SOUND_ALERT_MUSIC as usize].store, Store::Knob(SOUND_LINK, 9));
        assert_eq!(ALL[PLACE as usize].store, Store::Pref(10));
        assert_eq!(of_pref(10), Some(PLACE));
        assert!(ok(PLACE, 0) && ok(PLACE, 6) && ok(PLACE, 14) && !ok(PLACE, 5) && !ok(PLACE, 15));
        assert_eq!(PLACE as usize + 1, COUNT);
    }

    #[test]
    fn every_name_and_field_is_its_own() {
        for (i, a) in ALL.iter().enumerate() {
            assert!(a.identity.starts_with(a.name) && a.identity.ends_with("_identity") && a.identity.len() == a.name.len() + 9, "{}", a.name);
            assert!(a.follow.starts_with(a.name) && a.follow.ends_with("_follow") && a.follow.len() == a.name.len() + 7, "{}", a.name);
            // The alerts' follow of the music is a knob of the device's document by this very name.
            assert_ne!(a.follow, "sound_follow");
            for b in &ALL[i + 1..] {
                assert_ne!(a.name, b.name);
                assert_ne!(a.store, b.store);
            }
        }
    }

    #[test]
    fn a_fresh_device_takes_the_identitys_and_a_choice_here_stands_until_it_changes() {
        // A fresh device, nothing of the identity's kept: its first value is put into effect.
        assert_eq!(arrives(LAYOUT, None, Some(1), false), Some(1));
        // The same value again (the next boot's attest): nothing, so a choice made on the device since stands.
        assert_eq!(arrives(LAYOUT, Some(1), Some(1), false), None);
        // The person chose again on a sibling: put into effect.
        assert_eq!(arrives(LAYOUT, Some(1), Some(0), false), Some(0));
        // A device that keeps its own takes nothing; told to follow again (asked with nothing kept) it takes the identity's.
        assert_eq!(arrives(LAYOUT, Some(1), Some(0), true), None);
        assert_eq!(arrives(LAYOUT, None, Some(0), false), Some(0));
        // The identity has none: nothing changes here.
        assert_eq!(arrives(THEME, Some(2), None, false), None);
        assert_eq!(arrives(THEME, None, None, false), None);
        assert_eq!(arrives(200, None, Some(1), false), None, "no such setting");
    }

    #[test]
    fn a_guard_is_only_ever_turned_on_by_the_identity() {
        for g in 0..2 {
            assert_eq!(arrives(GUARD + g, None, Some(1), false), Some(1), "a fresh device comes up guarded");
            assert_eq!(arrives(GUARD + g, Some(1), Some(0), false), None, "off is an approve on the device itself");
            assert_eq!(arrives(GUARD + g, None, Some(0), false), None);
            assert_eq!(arrives(GUARD + g, Some(0), Some(1), false), Some(1));
            assert_eq!(arrives(GUARD + g, Some(0), Some(1), true), None, "a device told not to follow");
        }
    }

    #[test]
    fn a_setting_is_found_by_where_it_is_kept() {
        assert_eq!(of_pref(14), Some(SCALE));
        assert_eq!(of_pref(3), None, "brightness is the moment's level, this device's");
        assert_eq!(of_pref(46), None, "the volume is the moment's level, this device's");
        assert_eq!(of_knob(9, 3), Some(SOUND_DOWN + 2));
        assert_eq!(of_knob(9, 7), None, "a sink is this device's hardware");
        assert_eq!(of_knob(9, 9), Some(SOUND_ALERT_MUSIC), "the alerts' follow of the music is the person's");
        assert_eq!(of_knob(7, 1), None, "the charge cap is this device's battery");
    }

    #[test]
    fn a_value_outside_its_range_is_refused() {
        assert!(ok(SCALE, 64) && ok(SCALE, (-64i8) as u8 as u64) && !ok(SCALE, 65) && !ok(SCALE, (-65i8) as u8 as u64) && !ok(SCALE, 0x1_00));
        assert!(ok(TORCH_DUTY, (-120i8) as u8 as u64) && !ok(TORCH_DUTY, 121));
        assert!(ok(THEME, 3) && !ok(THEME, 4));
        assert!(ok(HELM, 31) && !ok(HELM, 32));
        assert!(ok(SOUND_DOWN + 3, 255) && !ok(SOUND_DOWN + 3, 256));
        assert!(ok(SOUND_SLEEP, 15) && !ok(SOUND_SLEEP, 16));
        assert!(ok(GUARD + 1, 1) && !ok(GUARD + 1, 2));
        assert!(ok(SOUND_ALERT_MUSIC, 0) && ok(SOUND_ALERT_MUSIC, 1) && !ok(SOUND_ALERT_MUSIC, 2));
        assert!(!ok(KIST_SOUND, 0) && !ok(200, 0));
    }
}
