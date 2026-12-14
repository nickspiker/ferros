//! The device settings that follow the person, as facts of their space (docs/SETTINGS.md "What follows the person"; owner, 2026-12-11: a person's choice belongs to the identity and follows them to every device).
//!
//! - **A kind a setting** (the fgtw crate's space/kinds.rs): the keyboard layout, the display's white, the theme, the app scale, the dither, the light scope, the sound mode, the helm's buttons, the proximity wake, the torch's four, the place depth; "sound class level" by its class and "require attest guard" by its guard; "kist sound" by the kist's thing.
//! - **Found by name** ([`by_name`]): the name the kernel's document and the settings pages know a setting by (ahau_core::follow `ALL`), so no order is shared between the two tables.
//! - **A value is a u64 here**, as the kernel takes it: a byte, a signed setting's as its two's complement byte; in the space a signed one is a VSF `i` and the rest a `u`.
//! - **Written** only by a settings page's choice on a device that follows the person, stamped past the fact's last write; read by the identity service of every device, which hands it to its kernel. Nothing reads a device's own document into one.

use alloc::vec;
use alloc::vec::Vec;
use fgtw::space::{Kind, Space};
use vsf::VsfType;

use crate::{kinds, stamp, KindKey, FLEET};

/// One setting's fact: its kind, which fact of the kind when the kind has several (a sound class, a guard), and whether its value is signed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Setting {
    pub name: &'static str,
    pub kind: &'static Kind,
    pub which: Option<u8>,
    pub signed: bool,
}

const fn one(name: &'static str, kind: &'static Kind) -> Setting {
    Setting { name, kind, which: None, signed: false }
}
const fn signed(name: &'static str, kind: &'static Kind) -> Setting {
    Setting { name, kind, which: None, signed: true }
}
const fn of(name: &'static str, kind: &'static Kind, which: u8) -> Setting {
    Setting { name, kind, which: Some(which), signed: false }
}

/// Every setting that follows the person, by the name ahau_core::follow gives it.
pub const ALL: [Setting; 23] = [
    one("layout", &kinds::KEYBOARD_LAYOUT),
    one("white", &kinds::DISPLAY_WHITE),
    one("theme", &kinds::THEME),
    signed("scale", &kinds::APP_SCALE),
    one("dither", &kinds::DISPLAY_DITHER),
    one("scope", &kinds::LIGHT_SCOPE),
    one("sound_mode", &kinds::SOUND_MODE),
    one("helm", &kinds::HELM_BUTTONS),
    one("prox_wake", &kinds::PROXIMITY_WAKE),
    one("torch_level", &kinds::TORCH_LEVEL),
    one("torch_strobe", &kinds::TORCH_STROBE),
    signed("torch_duty", &kinds::TORCH_DUTY),
    one("torch_timeout", &kinds::TORCH_TIMEOUT),
    of("sound_down_media", &kinds::SOUND_CLASS_LEVEL, 0),
    of("sound_down_alert", &kinds::SOUND_CLASS_LEVEL, 1),
    of("sound_down_voice", &kinds::SOUND_CLASS_LEVEL, 2),
    of("sound_down_alarm", &kinds::SOUND_CLASS_LEVEL, 3),
    one("sound_silent", &kinds::SOUND_IN_SILENT),
    one("sound_sleep", &kinds::SOUND_IN_DO_NOT_DISTURB),
    of("guard_charge_cap", &kinds::REQUIRE_ATTEST, 0),
    // Guard 1 was the start-into guard until 2026-12-12, when its setting went: a fact by that number left in a person's space is no setting here, and nothing reads it.
    of("guard_developer", &kinds::REQUIRE_ATTEST, 2),
    one("sound_alert_music", &kinds::SOUND_ALERTS_FOLLOW_MEDIA),
    one("place_depth", &kinds::PLACE_DEPTH),
];

/// The setting of that name, if one follows the person.
pub fn by_name(name: &str) -> Option<&'static Setting> {
    ALL.iter().find(|s| s.name == name)
}

impl Setting {
    /// The fact's id: the fleet's scope for a kind with one fact, else which one.
    pub fn id(&self) -> Vec<VsfType> {
        match self.which {
            None => vec![VsfType::ke(FLEET.to_vec())],
            Some(w) => vec![VsfType::u(w as usize, false)],
        }
    }

    /// The person's choice as the kernel takes it; None until they have made one.
    /// WHY the byte: the fact came from another device; a signed one outside a byte, or an unsigned one that is no u64, is no value and reads as none (the kernel checks its range).
    pub fn get(&self, space: &Space, key: &KindKey) -> Option<u64> {
        let e = space.get(&self.kind.id(key), &self.id()).filter(|e| !e.gone)?;
        let v = e.value.first()?;
        if self.signed {
            i8::try_from(v.as_i64()?).ok().map(|b| b as u8 as u64)
        } else {
            v.as_u64()
        }
    }

    /// The person made this choice on `by`, one of their devices: written into the space stamped past its last write. True when the space changed; false when it was their choice already, or `value` is no byte for a signed setting.
    pub fn set(&self, space: &mut Space, key: &KindKey, by: &[u8; 32], value: u64, now: i64) -> bool {
        if self.get(space, key) == Some(value) {
            return false;
        }
        let v = if self.signed {
            // WHY: a signed setting is a byte at the kernel; a word past a byte is not one.
            let Ok(b) = u8::try_from(value) else { return false };
            VsfType::i(b as i8 as isize)
        } else {
            VsfType::u(value as usize, false)
        };
        let id = self.id();
        let updated = stamp(space, key, self.kind, &id, now);
        space.put(self.kind.entry(key, id, vec![v], updated, *by, false))
    }
}

/// A kist's sound's id: its thing (ferros_thing `kist`, the same across its versions).
pub fn kist_sound_id(thing: &[u8; 32]) -> Vec<VsfType> {
    vec![VsfType::ht(thing.to_vec())]
}

/// Every kist's sound the person has set: its thing, its level under its class (sixteenths of an octave) and whether it is muted.
/// WHY the checks: the facts came from another device; a thing that is not 32 bytes or a level past a byte is no node and is left out.
pub fn kist_sounds(space: &Space, key: &KindKey) -> Vec<([u8; 32], u8, bool)> {
    space
        .live(&kinds::KIST_SOUND.id(key))
        .filter_map(|e| {
            let thing = match e.id.first() {
                Some(VsfType::ht(t)) => <[u8; 32]>::try_from(&t[..]).ok()?,
                _ => return None,
            };
            let (down, muted) = match &e.value[..] {
                [d, m] => (u8::try_from(d.as_u64()?).ok()?, m.as_u64()? != 0),
                _ => return None,
            };
            Some((thing, down, muted))
        })
        .collect()
}

/// The person set a kist's level or mute on `by`: written stamped past its last write. True when the space changed.
pub fn set_kist_sound(space: &mut Space, key: &KindKey, by: &[u8; 32], thing: &[u8; 32], down: u8, muted: bool, now: i64) -> bool {
    let id = kist_sound_id(thing);
    // By its numbers, never its bytes: a value read back from a document comes at another width.
    let same = |e: &fgtw::space::Entry| matches!(&e.value[..], [d, m] if d.as_u64() == Some(down as u64) && m.as_u64() == Some(muted as u64));
    if space.get(&kinds::KIST_SOUND.id(key), &id).is_some_and(|e| !e.gone && same(e)) {
        return false;
    }
    let value = vec![VsfType::u(down as usize, false), VsfType::u(muted as usize, false)];
    let updated = stamp(space, key, &kinds::KIST_SOUND, &id, now);
    space.put(kinds::KIST_SOUND.entry(key, id, value, updated, *by, false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kind_key;

    const PRO: [u8; 32] = [1; 32];
    const OTHER: [u8; 32] = [2; 32];

    fn kk() -> KindKey {
        kind_key(&[0x46; 32])
    }

    /// A space as another device holds it after a hand-over: thru its document, as the fleet carries it.
    fn hand_over(s: &Space) -> Space {
        Space::from_doc(&s.to_doc(0).unwrap()).unwrap()
    }

    #[test]
    fn every_setting_is_a_fact_of_its_own() {
        let k = kk();
        let mut a = Space::new();
        for (i, s) in ALL.iter().enumerate() {
            assert_eq!(s.get(&a, &k), None, "{}", s.name);
            // A value each its own, a signed one negative.
            let v = if s.signed { (-(i as i8) - 1) as u8 as u64 } else { i as u64 % 2 };
            assert!(s.set(&mut a, &k, &PRO, v, 1000), "{}", s.name);
            assert!(!s.set(&mut a, &k, &PRO, v, 1001), "{}: the same choice changes nothing", s.name);
            for b in &ALL[i + 1..] {
                assert_ne!(s.name, b.name);
                assert!(s.kind.what != b.kind.what || s.which != b.which, "{} and {} are one fact", s.name, b.name);
            }
        }
        assert_eq!(a.entries().len(), ALL.len());
        let b = hand_over(&a);
        for (i, s) in ALL.iter().enumerate() {
            let v = if s.signed { (-(i as i8) - 1) as u8 as u64 } else { i as u64 % 2 };
            assert_eq!(s.get(&b, &k), Some(v), "{}", s.name);
            assert_eq!(by_name(s.name), Some(s));
        }
        assert_eq!(by_name("brightness"), None);
        assert_eq!(by_name("volume"), None);
    }

    #[test]
    fn a_fresh_devices_space_takes_the_persons_and_the_later_choice_wins() {
        let k = kk();
        let layout = by_name("layout").unwrap();
        let scale = by_name("scale").unwrap();
        let mut a = Space::new();
        assert!(layout.set(&mut a, &k, &PRO, 1, 2000));
        assert!(scale.set(&mut a, &k, &PRO, (-24i8) as u8 as u64, 2000));
        // A fresh device: an empty space joined to the person's.
        let mut fresh = Space::new();
        fresh.merge(hand_over(&a));
        assert_eq!(layout.get(&fresh, &k), Some(1));
        assert_eq!(scale.get(&fresh, &k), Some((-24i8) as u8 as u64));
        assert_eq!(fresh.get(&kinds::APP_SCALE.id(&k), &scale.id()).unwrap().value[0].as_i64(), Some(-24), "a signed number in the space");
        assert!(!matches!(fresh.get(&kinds::APP_SCALE.id(&k), &scale.id()).unwrap().value[0].as_u64(), Some(_)), "never an unsigned one");
        // A choice on the sibling, its clock behind, still wins.
        assert!(layout.set(&mut fresh, &k, &OTHER, 0, 100));
        a.merge(hand_over(&fresh));
        assert_eq!(layout.get(&a, &k), Some(0));
        assert_eq!(layout.get(&a, &kind_key(&[0x47; 32])), None, "another fleet key names another kind");
    }

    #[test]
    fn a_signed_value_outside_a_byte_is_none() {
        let k = kk();
        let scale = by_name("scale").unwrap();
        let mut a = Space::new();
        a.put(kinds::APP_SCALE.entry(&k, scale.id(), vec![VsfType::i(300)], 1, PRO, false));
        assert_eq!(scale.get(&a, &k), None);
        assert!(!scale.set(&mut a, &k, &PRO, 0x1_00, 2), "no byte");
        assert!(scale.set(&mut a, &k, &PRO, 64, 3));
        assert_eq!(scale.get(&a, &k), Some(64));
    }

    #[test]
    fn the_guards_and_the_classes_are_facts_by_their_number() {
        let k = kk();
        let mut a = Space::new();
        let dev = by_name("guard_developer").unwrap();
        let cap = by_name("guard_charge_cap").unwrap();
        assert!(dev.set(&mut a, &k, &PRO, 1, 10));
        assert_eq!(cap.get(&a, &k), None);
        assert_eq!(dev.get(&a, &k), Some(1));
        assert_eq!(a.entries()[0].what, "require attest guard");
        assert_eq!(a.entries()[0].id, vec![VsfType::u(2, false)]);
        let alarm = by_name("sound_down_alarm").unwrap();
        assert!(alarm.set(&mut a, &k, &PRO, 24, 10));
        assert_eq!(by_name("sound_down_media").unwrap().get(&a, &k), None);
        assert_eq!(alarm.get(&hand_over(&a), &k), Some(24));
        // A fact for guard 1 (the start-into guard until 2026-12-12) left in a person's space: no setting reads it, and the other guards read as before.
        a.put(kinds::REQUIRE_ATTEST.entry(&k, vec![VsfType::u(1, false)], vec![VsfType::u(1, false)], 5, OTHER, false));
        assert_eq!(by_name("guard_start_into"), None);
        assert!(ALL.iter().all(|s| s.kind.what != kinds::REQUIRE_ATTEST.what || s.which != Some(1)));
        let b = hand_over(&a);
        assert_eq!(cap.get(&b, &k), None);
        assert_eq!(dev.get(&b, &k), Some(1));
    }

    #[test]
    fn a_kists_sound_follows_the_person() {
        let k = kk();
        let (photon, lumis) = ([7u8; 32], [8u8; 32]);
        let mut a = Space::new();
        assert!(kist_sounds(&a, &k).is_empty());
        assert!(set_kist_sound(&mut a, &k, &PRO, &photon, 16, false, 100));
        assert!(!set_kist_sound(&mut a, &k, &PRO, &photon, 16, false, 101), "the same choice changes nothing");
        assert!(set_kist_sound(&mut a, &k, &PRO, &lumis, 0, true, 100));
        let mut b = hand_over(&a);
        let mut got = kist_sounds(&b, &k);
        got.sort();
        assert_eq!(got, vec![(photon, 16, false), (lumis, 0, true)]);
        assert!(!set_kist_sound(&mut b, &k, &OTHER, &photon, 16, false, 5), "the same choice read back from a document changes nothing");
        assert!(set_kist_sound(&mut b, &k, &OTHER, &photon, 16, true, 5));
        a.merge(hand_over(&b));
        assert!(kist_sounds(&a, &k).contains(&(photon, 16, true)));
        // A node that is not a thing and two numbers is left out.
        a.put(kinds::KIST_SOUND.entry(&k, vec![VsfType::ht(vec![1; 4])], vec![VsfType::u(1, false), VsfType::u(0, false)], 1, PRO, false));
        a.put(kinds::KIST_SOUND.entry(&k, kist_sound_id(&[9; 32]), vec![VsfType::u(300, false), VsfType::u(0, false)], 1, PRO, false));
        assert_eq!(kist_sounds(&a, &k).len(), 2);
    }
}
