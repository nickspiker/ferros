//! The person's identity space on ferros (docs/IDENTITY-SPACE.md; owner, 2026-11-08: "when I attest, the key matches, it syncs with my fleet, pulls a kist roster … and throws it on my home screen in the same exact spot and rotation it was before I factory reset this thing"; "on all my ferros devices the homescreen layout should sync, unless of course I go into settings and uncheck that").
//!
//! The space itself (facts, merge, seal, reconcile) is fgtw's (`fgtw::space`), shared by every client of a fleet. This crate is ferros's vocabulary for it and the sync between it and the device's own copy, the files ferros's programs read and write:
//!
//! | Kind (its words, [`kinds`]) | Id | Value | The device's copy |
//! |---|---|---|---|
//! | kist | developer `ke`, option `hp` | capsule `hb`, name `a`, then per want (slot order) right `u`, reason `a` | a `kist` section of `kists.list` |
//! | kist answer | developer, option, right `u` | granted `u` (1 or 0); the entry's stamp is when | a want's answer in `kists.list`, or an unstowed kist's kept answer (its `kept` section) |
//! | kist may ask again | developer, option | on `u` (1 or 0); the entry's stamp is when; on while unset | the kist's `ask_again` in `kists.list`, or an unstowed kist's kept one (docs/KISTS.md "Asking again") |
//! | right default | right `u` | on `u` | `kists.list`'s `defaults` |
//! | deck place | scope `ke`, then `d` "settings" or developer, option | x, y `i` (world ×256), radius `i`, turn cos, sin `i` (Q14) | the map's deck document (`map.deck`, ferros_kept::deck: the map its one writer), read; the fleet's places written to `map.deck.synced` for the map to take. The id stays (developer, option) so a fleet device on an older build still syncs; moving it to the circle's `ht` is a later step (coordinator, 2026-11-20) |
//! | deck view | scope `ke` | x, y, cos, sin `i` | `map.view`, a `view` document |
//! | deck sync | a device `ke` | on `u` | none: the space's own, set from settings |
//! | fleet departure | the leaving device `ke` | its signed departure request `v`, or once denied the signed deny | none: the identity service's own (payloads/fgtw), so a member answers it wherever it is |
//! | time zone | the fleet's scope `ke` | automatic `u` (1 or 0), then the IANA id by hand `a` when there is one | none: the identity service writes it to the kernel (SYS_ZONE op 4) on each device, which follows it unless its settings say otherwise |
//! | language | the fleet's scope `ke` | the language `wl` (its ISO 639-3 code) | none: the identity service writes it to the kernel (SYS_LANG op 2) on each device, which follows it unless its settings say otherwise |
//! | do not disturb | the fleet's scope `ke` | on `u` (1 or 0) | none: the identity service writes it to the kernel (preference 40) on each device |
//! | number base | the fleet's scope `ke` | the number base `u` (tatau's code: 10 arabic, 12 DMS, 16 hex) | none: the identity service writes it to the kernel (SYS_BASE op 2) on each device, which follows it unless its settings say otherwise |
//! | developer pin | developer `ke` | the bundle's commitment `hp`, then the developer's name `a` when their first kist gave one; the entry's stamp is when it was pinned | a `pin` section of `kists.list` (trust on first stow) |
//! | person | the handle proof `hP` | the person (fgtw::people::Person) wrapped `v'W'`: the pinned identity key, the genesis, the fleet it folded to, the name the person gave them | none: the identity service's own (payloads/fgtw), written by the system's add-a-person sheet, served to a kist granted `people` (docs/FACETS.md "People") |
//! | kist people | developer `ke`, option `hp` | all `u` (1) or chosen (0); all while unset | none: the kist's card |
//! | chosen person | developer, option, the person's handle proof `hP` | `u` 1 while picked, a tombstone once unpicked | none: the kist's card's chooser |
//! | person key (fgtw::person) | the person key's id `hb` | when it was minted `e`, the fleet key's fingerprint `hb`, the key sealed under the fleet key `v'X'` | none: the identity service's own (payloads/fgtw), opened at attest and handed to the kernel (docs/FACETS.md D0) |
//! | the settings that follow the person ([`settings`]: keyboard layout, display white, theme, app scale, display dither, light scope, sound mode, helm buttons, proximity wake, the torch's four, the place depth, the two sound rules; sound class level by its class `u`; require attest guard by its guard `u`) | the fleet's scope `ke`, or the class or the guard `u` | the value `u` (the app scale and the torch's duty `i`) | none: the identity service writes each to the kernel (SYS_FOLLOW op 0) on each device, which puts it into effect when it differs from the one last kept and the device follows (docs/SETTINGS.md "What follows the person") |
//! | kist sound | the kist's thing `ht` | its level under its class `u`, muted `u` | none: the identity service writes it to the kernel (SYS_FOLLOW op 3), the kist's node of the sound's level tree |
//! | kept NFC tag | the tag's UID `vb` (4, 7 or 10 bytes) | when it was kept `e`; a tombstone once forgotten | none: the kernel's own wrap on each device (SYS_UNLOCK op 7), made by the identity service for every tag in the list (docs/AUTH.md "A tag is the person's") |
//! | WiFi network ([`wifi`]) | the name's keyed hash under a key of the fleet key `hb` | the fleet key's fingerprint `hb`, then the name, the passphrase when it has one and the "joined only when asked" mark sealed under a key of the fleet key `v'X'`; a tombstone once forgotten | the person's list of the WiFi driver's scope, `wifi.cred` (docs/WIFI.md "Networks that travel with the identity") |
//!
//! Every kind is fgtw's registry's (`fgtw::space::kinds`): its id in the space the BLAKE3 keyed hash of its words under the person's kind key, derived one way from the fleet key (owner, 2026-12-01: no numbered kinds), so every reader and writer here takes the kind key ([`KindKey`]) the identity service derives where it holds the fleet key.
//!
//! The scope of a place and the view is the fleet's (`FLEET`, 32 zero bytes) on every device whose deck sync is on (the default), and the device's own key on one where the person switched it off, so that device keeps an arrangement of its own, which follows it through a reset all the same.
//!
//! Device firmware is never here: it is the device's, re-read from its own partitions.

#![no_std]

extern crate alloc;

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use ferros_kist::{Kist, Kists, RIGHTS};
use fgtw::people::Person;
use fgtw::space::{reconcile, Baseline, Fact, Kind, Space, Write};
use vsf::VsfType;

pub use fgtw::space;
pub use fgtw::space::kinds::{self, kind_key, KindKey};

/// The device settings that follow the person, as facts (docs/SETTINGS.md "What follows the person").
pub mod settings;
/// The person's WiFi networks, each sealed inside its fact, and the join of a device's list to them (docs/WIFI.md "Networks that travel with the identity").
pub mod wifi;

/// A write stamped past the fact's last write (`now`, or one past the entry it replaces), so the person's latest choice wins the merge whatever the clocks say (a Lamport step: see fgtw::space::reconcile).
fn stamp(space: &Space, key: &KindKey, kind: &Kind, id: &[VsfType], now: i64) -> i64 {
    space.get(&kind.id(key), id).map_or(now, |e| now.max(e.updated + 1))
}

/// The scope of the fleet's shared arrangement.
pub const FLEET: [u8; 32] = [0; 32];

/// The two vault scopes the device's copy lives in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scope {
    /// `kists.`: the person's list (ferros_kist).
    Kists,
    /// `map.`: the arrangement and the view (payloads/map).
    Map,
}

/// The device's vault as the sync sees it. A read refused (nobody present, no grant) is an error, never "absent": an absent fact the device once had is a removal, and a sync that took a locked vault for an empty one would remove everything the person has across their fleet.
pub trait Store {
    /// The whole value, Ok(None) when absent, Err when refused.
    fn get(&mut self, scope: Scope, key: &[u8]) -> Result<Option<Vec<u8>>, ()>;
    /// True when the vault took it.
    fn set(&mut self, scope: Scope, key: &[u8], value: &[u8]) -> bool;
    /// True when it is gone (or never was).
    fn remove(&mut self, scope: Scope, key: &[u8]) -> bool;
}

/// Which circle a place is of.
#[derive(Clone, Debug, PartialEq)]
pub enum Circle {
    /// The system's settings circle (the one built in).
    Settings,
    /// A kist's circle, by the kist's identity (developer, option).
    Kist([u8; 32], [u8; 32]),
}

fn k32(v: &VsfType) -> Option<[u8; 32]> {
    v.as_bytes().and_then(|b| <[u8; 32]>::try_from(b).ok())
}

pub fn kist_id(developer: &[u8; 32], option: &[u8; 32]) -> Vec<VsfType> {
    vec![VsfType::ke(developer.to_vec()), VsfType::hp(option.to_vec())]
}

pub fn answer_id(developer: &[u8; 32], option: &[u8; 32], right: u8) -> Vec<VsfType> {
    vec![VsfType::ke(developer.to_vec()), VsfType::hp(option.to_vec()), VsfType::u(right as usize, false)]
}

/// A pin's id: the developer's key.
pub fn pin_id(developer: &[u8; 32]) -> Vec<VsfType> {
    vec![VsfType::ke(developer.to_vec())]
}

/// A pin's fact value: the bundle's commitment, then the developer's name when there is one.
fn pin_value(p: &ferros_kist::Pin) -> Vec<VsfType> {
    let mut v = vec![VsfType::hp(p.bundle.to_vec())];
    if let Some(n) = &p.name {
        v.push(VsfType::a(vsf::Ascii::checked("name", n.clone())));
    }
    v
}

pub fn default_id(right: u8) -> Vec<VsfType> {
    vec![VsfType::u(right as usize, false)]
}

pub fn place_id(scope: &[u8; 32], c: &Circle) -> Vec<VsfType> {
    let mut id = vec![VsfType::ke(scope.to_vec())];
    match c {
        Circle::Settings => id.push(VsfType::d(vsf::Ascii::lit("settings"))),
        Circle::Kist(d, o) => id.extend(kist_id(d, o)),
    }
    id
}

pub fn view_id(scope: &[u8; 32]) -> Vec<VsfType> {
    vec![VsfType::ke(scope.to_vec())]
}

pub fn deck_sync_id(device: &[u8; 32]) -> Vec<VsfType> {
    vec![VsfType::ke(device.to_vec())]
}

/// A departure's id: the leaving device's key.
pub fn depart_id(device: &[u8; 32]) -> Vec<VsfType> {
    vec![VsfType::ke(device.to_vec())]
}

/// `device`'s departure request into the space (written by that device). Whether the space changed.
pub fn put_depart(space: &mut Space, key: &KindKey, device: &[u8; 32], request: &[u8], now: i64) -> bool {
    let value = vec![VsfType::v(b'b', request.to_vec())];
    if space.get(&kinds::FLEET_DEPARTURE.id(key), &depart_id(device)).is_some_and(|e| !e.gone && e.value == value) {
        return false;
    }
    let updated = stamp(space, key, &kinds::FLEET_DEPARTURE, &depart_id(device), now);
    space.put(kinds::FLEET_DEPARTURE.entry(key, depart_id(device), value, updated, *device, false))
}

/// The departures in the space: each leaving device and its entry's bytes, its signed request or, once denied, the signed deny (the reader tells them apart by the frame's section name).
pub fn departures(space: &Space, key: &KindKey) -> Vec<([u8; 32], Vec<u8>)> {
    space.live(&kinds::FLEET_DEPARTURE.id(key)).filter_map(|e| Some((e.id.first().and_then(k32)?, e.value.first()?.as_bytes()?.to_vec()))).collect()
}

/// `device`'s departure denied by `by` (owner, 2026-11-10): the entry's value becomes the signed `depart_deny` frame, so every fleet device that joins the space clears the request and the leaving device learns of it, wherever each is. A new request from the leaving device (a new salt) replaces it, as the newer write. Whether the space changed.
pub fn deny_depart(space: &mut Space, key: &KindKey, device: &[u8; 32], by: &[u8; 32], deny: &[u8], now: i64) -> bool {
    let value = vec![VsfType::v(b'b', deny.to_vec())];
    let Some(e) = space.get(&kinds::FLEET_DEPARTURE.id(key), &depart_id(device)) else { return false };
    if e.gone || e.value == value {
        return false;
    }
    let updated = now.max(e.updated + 1);
    space.put(kinds::FLEET_DEPARTURE.entry(key, depart_id(device), value, updated, *by, false))
}

/// `device`'s departure marked gone (by `by`): published, or no longer a member. Whether the space changed.
pub fn drop_depart(space: &mut Space, key: &KindKey, device: &[u8; 32], by: &[u8; 32], now: i64) -> bool {
    let Some(e) = space.get(&kinds::FLEET_DEPARTURE.id(key), &depart_id(device)) else { return false };
    if e.gone {
        return false;
    }
    let updated = now.max(e.updated + 1);
    space.put(kinds::FLEET_DEPARTURE.entry(key, depart_id(device), Vec::new(), updated, *by, true))
}

/// When `device`'s departure was marked gone, if it was.
pub fn depart_gone(space: &Space, key: &KindKey, device: &[u8; 32]) -> Option<i64> {
    space.get(&kinds::FLEET_DEPARTURE.id(key), &depart_id(device)).filter(|e| e.gone).map(|e| e.updated)
}

/// A place's id read back: (scope, circle).
fn place_of(id: &[VsfType]) -> Option<([u8; 32], Circle)> {
    let scope = k32(id.first()?)?;
    match id.get(1)? {
        VsfType::d(n) if n == "settings" => Some((scope, Circle::Settings)),
        d => Some((scope, Circle::Kist(k32(d)?, k32(id.get(2)?)?))),
    }
}

/// Whether this device's deck follows the fleet's (on until the person switches it off for this device).
pub fn deck_sync(space: &Space, key: &KindKey, device: &[u8; 32]) -> bool {
    match space.get(&kinds::DECK_SYNC.id(key), &deck_sync_id(device)) {
        Some(e) if !e.gone => e.value.first().and_then(|v| v.as_u64()) != Some(0),
        _ => true,
    }
}

/// The person switched this device's deck sync on or off (settings): written straight into the space, stamped past everything it holds. True when the space changed.
pub fn set_deck_sync(space: &mut Space, key: &KindKey, device: &[u8; 32], on: bool, now: i64) -> bool {
    if deck_sync(space, key, device) == on && space.get(&kinds::DECK_SYNC.id(key), &deck_sync_id(device)).is_some() {
        return false;
    }
    let updated = stamp(space, key, &kinds::DECK_SYNC, &deck_sync_id(device), now);
    space.put(kinds::DECK_SYNC.entry(key, deck_sync_id(device), vec![VsfType::u(on as usize, false)], updated, *device, false))
}

/// The zone's id: the fleet's scope, one choice for the person.
pub fn zone_id() -> Vec<VsfType> {
    vec![VsfType::ke(FLEET.to_vec())]
}

/// The person's zone choice: (automatic, the IANA id by hand, empty for none); None until they have made one.
pub fn zone(space: &Space, key: &KindKey) -> Option<(bool, String)> {
    let e = space.get(&kinds::TIME_ZONE.id(key), &zone_id()).filter(|e| !e.gone)?;
    let auto = e.value.iter().find_map(|v| v.as_u64())? == 1;
    let id = e.value.iter().find_map(|v| v.as_string()).map(String::from).unwrap_or_default();
    Some((auto, id))
}

/// The person chose their zone on one of their devices (its settings, following them): written straight into the space, stamped past its last write so it wins the merge whatever the clocks say. True when the space changed.
pub fn set_zone(space: &mut Space, key: &KindKey, by: &[u8; 32], auto: bool, id: &str, now: i64) -> bool {
    if zone(space, key).is_some_and(|z| z.0 == auto && z.1 == id) {
        return false;
    }
    let mut value = vec![VsfType::u(auto as usize, false)];
    if !id.is_empty() {
        value.push(VsfType::a(vsf::Ascii::checked("zone", String::from(id))));
    }
    let updated = stamp(space, key, &kinds::TIME_ZONE, &zone_id(), now);
    space.put(kinds::TIME_ZONE.entry(key, zone_id(), value, updated, *by, false))
}

/// The language's id: the fleet's scope, one choice for the person (fgtw::prefs, the one codec Photon reads too).
pub fn language_id() -> Vec<VsfType> {
    fgtw::prefs::fleet_id()
}

/// The person's language, its ISO 639-3 code; None until they have chosen one (fgtw::prefs).
pub fn language(space: &Space, key: &KindKey) -> Option<[u8; 3]> {
    fgtw::prefs::language(space, key)
}

/// The person chose their language on one of their devices (its settings, following them): fgtw::prefs's writer, a vsf `wl` stamped past its last write so it wins the merge whatever the clocks say. `code` is three lowercase letters (an ISO 639-3 code: fgtw::text::Lang::iso); anything else is refused (false). True when the space changed.
pub fn set_language(space: &mut Space, key: &KindKey, by: &[u8; 32], code: [u8; 3], now: i64) -> bool {
    fgtw::prefs::set_language(space, key, by, code, now)
}

/// The number base's id: the fleet's scope, one choice for the person (fgtw::prefs).
pub fn base_id() -> Vec<VsfType> {
    fgtw::prefs::fleet_id()
}

/// The person's number base, tatau's code; None until they have chosen one, or one this build does not know (fgtw::prefs, the one codec Photon reads too).
pub fn base(space: &Space, key: &KindKey) -> Option<u8> {
    fgtw::prefs::base(space, key)
}

/// The person chose their number base on one of their devices (its settings page, following them): fgtw::prefs's writer, a vsf `u` stamped past its last write. `code` is tatau's (10, 12, 16); anything else is refused (false). True when the space changed.
pub fn set_base(space: &mut Space, key: &KindKey, by: &[u8; 32], code: u8, now: i64) -> bool {
    fgtw::prefs::set_base(space, key, by, code, now)
}

/// Do not disturb's id: the fleet's scope, one switch for the person.
pub fn dnd_id() -> Vec<VsfType> {
    vec![VsfType::ke(FLEET.to_vec())]
}

/// Whether the person has do not disturb on; None until they have ever switched it.
pub fn dnd(space: &Space, key: &KindKey) -> Option<bool> {
    let e = space.get(&kinds::DO_NOT_DISTURB.id(key), &dnd_id()).filter(|e| !e.gone)?;
    e.value.iter().find_map(|v| v.as_u64()).map(|v| v == 1)
}

/// The person switched do not disturb on one of their devices (its quick row): written straight into the space, stamped past its last write so it wins the merge whatever the clocks say. True when the space changed.
pub fn set_dnd(space: &mut Space, key: &KindKey, by: &[u8; 32], on: bool, now: i64) -> bool {
    if dnd(space, key) == Some(on) {
        return false;
    }
    let updated = stamp(space, key, &kinds::DO_NOT_DISTURB, &dnd_id(), now);
    space.put(kinds::DO_NOT_DISTURB.entry(key, dnd_id(), vec![VsfType::u(on as usize, false)], updated, *by, false))
}

// ── The person's people (docs/FACETS.md "People"; D5) ──

/// A person's id: their handle proof.
pub fn person_id(handle_proof: &[u8; 32]) -> Vec<VsfType> {
    vec![VsfType::hP(handle_proof.to_vec())]
}

/// A person added on one of the person's devices (the system's add-a-person sheet, the only writer: no kist adds a person), or their name changed: written straight into the space, stamped past its last write. Whether the space changed.
pub fn put_person(space: &mut Space, key: &KindKey, by: &[u8; 32], p: &Person, now: i64) -> bool {
    let id = person_id(&p.handle_proof);
    let value = vec![p.to_value()];
    if space.get(&kinds::PERSON.id(key), &id).is_some_and(|e| !e.gone && e.value == value) {
        return false;
    }
    let updated = stamp(space, key, &kinds::PERSON, &id, now);
    space.put(kinds::PERSON.entry(key, id, value, updated, *by, false))
}

/// A person removed from the person's people (the People page): a tombstone, so the removal reaches every device and sticks. Whether the space changed.
pub fn drop_person(space: &mut Space, key: &KindKey, by: &[u8; 32], handle_proof: &[u8; 32], now: i64) -> bool {
    let id = person_id(handle_proof);
    let Some(e) = space.get(&kinds::PERSON.id(key), &id) else { return false };
    if e.gone {
        return false;
    }
    let updated = now.max(e.updated + 1);
    space.put(kinds::PERSON.entry(key, id, Vec::new(), updated, *by, true))
}

/// The person's people, in the space's order (by handle proof). A fact this build cannot read (a newer form) is skipped.
pub fn people(space: &Space, key: &KindKey) -> Vec<Person> {
    space.live(&kinds::PERSON.id(key)).filter_map(|e| Person::from_value(e.value.first()?).ok()).collect()
}

/// One of the person's people, by handle proof.
pub fn person(space: &Space, key: &KindKey, handle_proof: &[u8; 32]) -> Option<Person> {
    let e = space.get(&kinds::PERSON.id(key), &person_id(handle_proof)).filter(|e| !e.gone)?;
    Person::from_value(e.value.first()?).ok()
}

/// Whether the kist (`developer`, `option`) granted `people` knows all of them (true) or only the chosen ones. All until the person says otherwise on its card: the question they answered yes to reads "all of them, or the ones you choose", all first.
pub fn people_all(space: &Space, key: &KindKey, developer: &[u8; 32], option: &[u8; 32]) -> bool {
    match space.get(&kinds::KIST_PEOPLE.id(key), &kist_id(developer, option)) {
        Some(e) if !e.gone => e.value.first().and_then(|v| v.as_u64()) != Some(0),
        _ => true,
    }
}

/// The person set a kist's people to all or chosen (its card). Whether the space changed.
pub fn set_people_all(space: &mut Space, key: &KindKey, by: &[u8; 32], developer: &[u8; 32], option: &[u8; 32], all: bool, now: i64) -> bool {
    let id = kist_id(developer, option);
    if people_all(space, key, developer, option) == all && space.get(&kinds::KIST_PEOPLE.id(key), &id).is_some_and(|e| !e.gone) {
        return false;
    }
    let updated = stamp(space, key, &kinds::KIST_PEOPLE, &id, now);
    space.put(kinds::KIST_PEOPLE.entry(key, id, vec![VsfType::u(all as usize, false)], updated, *by, false))
}

/// A chosen person's id: the kist (developer `ke`, option `hp`) and the person's handle proof (`hP`).
pub fn chosen_id(developer: &[u8; 32], option: &[u8; 32], handle_proof: &[u8; 32]) -> Vec<VsfType> {
    vec![VsfType::ke(developer.to_vec()), VsfType::hp(option.to_vec()), VsfType::hP(handle_proof.to_vec())]
}

/// The person picked (`on`) or unpicked a person for a kist (its card's chooser): a fact while picked, a tombstone once unpicked. Whether the space changed.
pub fn set_chosen(space: &mut Space, key: &KindKey, by: &[u8; 32], developer: &[u8; 32], option: &[u8; 32], handle_proof: &[u8; 32], on: bool, now: i64) -> bool {
    let id = chosen_id(developer, option, handle_proof);
    let held = space.get(&kinds::CHOSEN_PERSON.id(key), &id).is_some_and(|e| !e.gone);
    if held == on {
        return false;
    }
    let updated = stamp(space, key, &kinds::CHOSEN_PERSON, &id, now);
    let value = if on { vec![VsfType::u(1, false)] } else { Vec::new() };
    space.put(kinds::CHOSEN_PERSON.entry(key, id, value, updated, *by, !on))
}

/// The handle proofs the person picked for a kist.
pub fn chosen(space: &Space, key: &KindKey, developer: &[u8; 32], option: &[u8; 32]) -> Vec<[u8; 32]> {
    space
        .live(&kinds::CHOSEN_PERSON.id(key))
        .filter(|e| e.id.first().and_then(k32) == Some(*developer) && e.id.get(1).and_then(k32) == Some(*option))
        .filter_map(|e| e.id.get(2).and_then(k32))
        .collect()
}

/// The people a kist granted `people` is handed: all of them, or the chosen ones that are still the person's people (a removed person leaves every kist's list with them).
pub fn people_for(space: &Space, key: &KindKey, developer: &[u8; 32], option: &[u8; 32]) -> Vec<Person> {
    let all = people(space, key);
    if people_all(space, key, developer, option) {
        return all;
    }
    let picked = chosen(space, key, developer, option);
    all.into_iter().filter(|p| picked.contains(&p.handle_proof)).collect()
}

// ── The person's kept tags (docs/AUTH.md "A tag is the person's"; owner, 2026-12-06: "my glasses should likely unlock my phone unless I re-register") ──

/// The context a kept tag's name on the NFC page is derived under (`tag_name`).
pub const TAG_NAME_CONTEXT: &str = "ferros 2026-12-06 kept NFC tag name";

/// A kept tag's id: its UID, raw bytes (`vb`).
pub fn tag_id(uid: &[u8]) -> Vec<VsfType> {
    vec![VsfType::v(b'b', uid.to_vec())]
}

/// Whether `uid` is the length of an NFC-A UID (ISO/IEC 14443-3: 4, 7 or 10 bytes), the only ones the kernel takes.
pub fn tag_uid_len(uid: &[u8]) -> bool {
    matches!(uid.len(), 4 | 7 | 10)
}

/// A tag fact's UID, read back from its id; None for anything that is not one (another build's form, a length no NFC-A UID has).
fn tag_uid(id: &[VsfType]) -> Option<Vec<u8>> {
    match id.first()? {
        VsfType::v(b'b', u) if tag_uid_len(u) => Some(u.clone()),
        _ => None,
    }
}

/// A kept tag's name as the NFC page shows it and a forget names it: the first 8 bytes of a BLAKE3 derive_key over its UID, the same on every device of the person's (the page shows the first four).
/// WHY a hash and not the UID: the page and the logs never show the UID itself, as before (AUTH.md); a UID is no secret, so this is no protection, only the one name every device agrees on.
pub fn tag_name(uid: &[u8]) -> [u8; 8] {
    let h = blake3::derive_key(TAG_NAME_CONTEXT, uid);
    let mut n = [0u8; 8];
    n.copy_from_slice(&h[..8]);
    n
}

/// The person kept a tag on `by`, one of their devices (the NFC page's add): a fact of the space with when it was kept, stamped past a forget of the same tag, so keeping it again after a forget wins.
/// False for a length no NFC-A UID has, or a tag the space keeps already.
/// Whether the space changed.
pub fn keep_tag(space: &mut Space, key: &KindKey, by: &[u8; 32], uid: &[u8], now: i64) -> bool {
    if !tag_uid_len(uid) {
        return false;
    }
    let id = tag_id(uid);
    if space.get(&kinds::KEPT_NFC_TAG.id(key), &id).is_some_and(|e| !e.gone) {
        return false;
    }
    let updated = stamp(space, key, &kinds::KEPT_NFC_TAG, &id, now);
    space.put(kinds::KEPT_NFC_TAG.entry(key, id, vec![VsfType::e(vsf::EtType::e6(now))], updated, *by, false))
}

/// The person forgot a tag on `by` (the NFC page's remove): a tombstone, so every device lets its wrap go and the forget sticks.
/// Whether the space changed.
pub fn forget_tag(space: &mut Space, key: &KindKey, by: &[u8; 32], uid: &[u8], now: i64) -> bool {
    let id = tag_id(uid);
    let Some(e) = space.get(&kinds::KEPT_NFC_TAG.id(key), &id) else { return false };
    if e.gone {
        return false;
    }
    let updated = now.max(e.updated + 1);
    space.put(kinds::KEPT_NFC_TAG.entry(key, id, Vec::new(), updated, *by, true))
}

/// The person's kept tags in the space's order (the same on every device): each UID and when it was kept (Eagle time, 0 when the fact does not say).
pub fn tags(space: &Space, key: &KindKey) -> Vec<(Vec<u8>, i64)> {
    space
        .live(&kinds::KEPT_NFC_TAG.id(key))
        .filter_map(|e| {
            let added = e.value.iter().find_map(|v| match v {
                VsfType::e(vsf::EtType::e6(t)) => Some(*t),
                _ => None,
            });
            Some((tag_uid(&e.id)?, added.unwrap_or(0)))
        })
        .collect()
}

/// The tags the person forgot (the space's tombstones), each UID.
pub fn forgotten_tags(space: &Space, key: &KindKey) -> Vec<Vec<u8>> {
    let kind = kinds::KEPT_NFC_TAG.id(key);
    space.entries().iter().filter(|e| e.kind == kind && e.gone).filter_map(|e| tag_uid(&e.id)).collect()
}

/// One device following the person's kept tags (the identity service, at each join while the person is present): a wrap made here for every tag in the list this device has not yet made or found one for this session, and its wrap let go for every tag forgotten.
/// The wraps are the kernel's (SYS_UNLOCK op 7, the same `tag_keep` the NFC page's add uses; op 8 by UID); this keeps what was done, so each tag costs the kernel one call a session, and starts empty at every attest (the identity service's state goes with the lock).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TagFollow {
    /// The UIDs the kernel has a wrap for here, made or found.
    wrapped: Vec<Vec<u8>>,
    /// The forgotten UIDs whose wrap here the kernel let go (or never had).
    unwrapped: Vec<Vec<u8>>,
}

/// What one pass of `TagFollow::step` did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TagStep {
    /// Wraps made here.
    pub made: usize,
    /// Wraps found here already.
    pub had: usize,
    /// Wraps let go here.
    pub removed: usize,
    /// Calls the kernel refused (nobody present, no ira): tried again at the next pass.
    pub refused: usize,
}

impl TagFollow {
    /// One pass: `keep` asks the kernel for a wrap (Some(true) made, Some(false) one that opens was here, None refused), `forget` for a wrap let go (Some(n) how many went, None refused).
    pub fn step(&mut self, space: &Space, key: &KindKey, mut keep: impl FnMut(&[u8]) -> Option<bool>, mut forget: impl FnMut(&[u8]) -> Option<u64>) -> TagStep {
        let mut s = TagStep::default();
        for (uid, _) in tags(space, key) {
            if self.wrapped.contains(&uid) {
                continue;
            }
            match keep(&uid) {
                Some(made) => {
                    if made {
                        s.made += 1;
                    } else {
                        s.had += 1;
                    }
                    self.unwrapped.retain(|u| *u != uid);
                    self.wrapped.push(uid);
                }
                None => s.refused += 1,
            }
        }
        for uid in forgotten_tags(space, key) {
            if self.unwrapped.contains(&uid) {
                continue;
            }
            match forget(&uid) {
                Some(n) => {
                    s.removed += n as usize;
                    self.wrapped.retain(|u| *u != uid);
                    self.unwrapped.push(uid);
                }
                None => s.refused += 1,
            }
        }
        s
    }

    /// A wrap made or let go outside a pass (the NFC page's add or remove, thru the identity service): the next pass need not ask the kernel again.
    pub fn did(&mut self, uid: &[u8], wrapped: bool) {
        self.wrapped.retain(|u| u != uid);
        self.unwrapped.retain(|u| u != uid);
        if wrapped {
            self.wrapped.push(uid.to_vec());
        } else {
            self.unwrapped.push(uid.to_vec());
        }
    }
}

#[cfg(test)]
mod tag_tests {
    use super::*;

    const PRO: [u8; 32] = [1; 32];
    const AKITA: [u8; 32] = [2; 32];
    const GLASSES: [u8; 7] = [4, 0x8A, 0x21, 0x5C, 0x7E, 0x31, 0x90];
    const RING: [u8; 10] = [0x80, 1, 2, 3, 4, 5, 6, 7, 8, 9];

    fn kk() -> KindKey {
        kind_key(&[0x46; 32])
    }

    /// A space as another device holds it: thru its document, as the fleet carries it.
    fn hand_over(s: &Space) -> Space {
        Space::from_doc(&s.to_doc(0).unwrap()).unwrap()
    }

    /// The kernel of one device, as far as tags go: the UIDs it holds a wrap for, and every call it took.
    #[derive(Default)]
    struct Kernel {
        wraps: Vec<Vec<u8>>,
        keeps: usize,
        forgets: usize,
        locked: bool,
    }

    impl Kernel {
        fn follow(&mut self, f: &mut TagFollow, space: &Space) -> TagStep {
            let k = core::cell::RefCell::new(self);
            f.step(
                space,
                &kk(),
                |uid| {
                    let mut k = k.borrow_mut();
                    k.keeps += 1;
                    if k.locked {
                        return None;
                    }
                    if k.wraps.iter().any(|w| w == uid) {
                        return Some(false);
                    }
                    k.wraps.push(uid.to_vec());
                    Some(true)
                },
                |uid| {
                    let mut k = k.borrow_mut();
                    k.forgets += 1;
                    if k.locked {
                        return None;
                    }
                    let before = k.wraps.len();
                    k.wraps.retain(|w| w != uid);
                    Some((before - k.wraps.len()) as u64)
                },
            )
        }
    }

    #[test]
    fn the_fact_is_the_uid_and_when_it_was_kept_and_nothing_of_a_device() {
        let k = kk();
        let mut s = Space::new();
        assert!(keep_tag(&mut s, &k, &PRO, &GLASSES, 5000));
        assert!(!keep_tag(&mut s, &k, &PRO, &GLASSES, 5001), "kept already");
        assert!(!keep_tag(&mut s, &k, &PRO, &[1, 2, 3, 4, 5, 6, 7, 8], 5002), "no NFC-A UID is 8 bytes");
        let e = &s.entries()[0];
        assert_eq!(e.kind, kinds::KEPT_NFC_TAG.id(&k));
        assert_eq!(e.what, "kept NFC tag");
        assert_eq!(e.id, vec![VsfType::v(b'b', GLASSES.to_vec())]);
        assert_eq!(e.value, vec![VsfType::e(vsf::EtType::e6(5000))]);
        assert!(!e.gone);
        // Its document carries it whole to another device, under the same kind key only.
        let b = hand_over(&s);
        assert_eq!(tags(&b, &k), vec![(GLASSES.to_vec(), 5000)]);
        assert!(tags(&b, &kind_key(&[0x47; 32])).is_empty(), "another fleet key names another kind");
        // The name is the UID's alone: the same on every device, and not the UID.
        assert_eq!(tag_name(&GLASSES), tag_name(&GLASSES.to_vec()));
        assert_ne!(tag_name(&GLASSES), tag_name(&RING));
        assert_ne!(&tag_name(&GLASSES)[..7], &GLASSES[..]);
    }

    #[test]
    fn a_device_makes_its_wrap_once_and_a_new_device_gets_every_tag_at_its_first_join() {
        let k = kk();
        let mut pro = Space::new();
        assert!(keep_tag(&mut pro, &k, &PRO, &GLASSES, 5000));
        // The Pro kept it from its page: its wrap made there, said to its follower.
        let (mut pro_kernel, mut pro_follow) = (Kernel::default(), TagFollow::default());
        pro_kernel.wraps.push(GLASSES.to_vec());
        pro_follow.did(&GLASSES, true);
        assert_eq!(pro_kernel.follow(&mut pro_follow, &pro), TagStep::default(), "nothing asked of the kernel again");
        // A reinstalled device (a fresh vault, no wraps): its first join after the typed attest makes the wrap, once.
        let akita_space = hand_over(&pro);
        let (mut akita, mut follow) = (Kernel::default(), TagFollow::default());
        assert_eq!(akita.follow(&mut follow, &akita_space), TagStep { made: 1, ..TagStep::default() });
        assert_eq!(akita.wraps, vec![GLASSES.to_vec()]);
        for _ in 0..3 {
            assert_eq!(akita.follow(&mut follow, &akita_space), TagStep::default());
        }
        assert_eq!(akita.keeps, 1, "one kernel call a session");
        // The next session (the lock wiped the follower): the kernel says it holds one already, and nothing is written.
        let mut next = TagFollow::default();
        assert_eq!(akita.follow(&mut next, &akita_space), TagStep { had: 1, ..TagStep::default() });
        assert_eq!(akita.wraps.len(), 1);
        // A second tag kept on the other device arrives in a merge: only it is wrapped.
        let mut akita_space = akita_space;
        assert!(keep_tag(&mut pro, &k, &PRO, &RING, 6000));
        akita_space.merge(hand_over(&pro));
        assert_eq!(akita.follow(&mut next, &akita_space), TagStep { made: 1, ..TagStep::default() });
        assert_eq!(akita.wraps, vec![GLASSES.to_vec(), RING.to_vec()]);
    }

    #[test]
    fn a_refused_wrap_is_asked_again_at_the_next_pass() {
        let k = kk();
        let mut s = Space::new();
        assert!(keep_tag(&mut s, &k, &PRO, &GLASSES, 5000));
        let (mut kernel, mut f) = (Kernel { locked: true, ..Kernel::default() }, TagFollow::default());
        assert_eq!(kernel.follow(&mut f, &s), TagStep { refused: 1, ..TagStep::default() });
        kernel.locked = false;
        assert_eq!(kernel.follow(&mut f, &s), TagStep { made: 1, ..TagStep::default() });
    }

    #[test]
    fn a_forget_on_one_device_lets_every_wrap_go_and_a_keep_again_wins() {
        let k = kk();
        let mut pro = Space::new();
        assert!(keep_tag(&mut pro, &k, &PRO, &GLASSES, 5000));
        let mut akita_space = hand_over(&pro);
        let (mut akita, mut follow) = (Kernel::default(), TagFollow::default());
        akita.follow(&mut follow, &akita_space);
        assert_eq!(akita.wraps.len(), 1);
        // Forgotten on the Pro, whose clock runs behind: the tombstone still wins, and reaches the other device.
        assert!(forget_tag(&mut pro, &k, &PRO, &GLASSES, 100));
        assert!(!forget_tag(&mut pro, &k, &PRO, &GLASSES, 101), "forgotten already");
        assert!(tags(&pro, &k).is_empty());
        assert_eq!(forgotten_tags(&pro, &k), vec![GLASSES.to_vec()]);
        akita_space.merge(hand_over(&pro));
        assert_eq!(akita.follow(&mut follow, &akita_space), TagStep { removed: 1, ..TagStep::default() });
        assert!(akita.wraps.is_empty());
        assert_eq!(akita.follow(&mut follow, &akita_space), TagStep::default(), "the forget asked once a session");
        // A device that never had a wrap: the kernel says none went, and nothing more is asked.
        let (mut fresh, mut ff) = (Kernel::default(), TagFollow::default());
        assert_eq!(fresh.follow(&mut ff, &akita_space), TagStep::default());
        assert_eq!(fresh.forgets, 1);
        // Kept again on the other device: stamped past the tombstone, so it wins on every device, and the wrap is made again.
        assert!(keep_tag(&mut akita_space, &k, &AKITA, &GLASSES, 50));
        pro.merge(hand_over(&akita_space));
        assert_eq!(tags(&pro, &k).len(), 1);
        assert_eq!(akita.follow(&mut follow, &akita_space), TagStep { made: 1, ..TagStep::default() });
    }
}

// ── The map's own copy (payloads/map: `save_deck`, `save_view`; the documents are ferros_kept's, the one definition) ──

/// A circle's old vault name (until 2026-11-20), read once to migrate to the deck document.
pub use ferros_kept::map::place_key;
use ferros_kept::deck::{self, CircleId, Kept, Place};

/// A place or the view of the map's copy that the sync leaves out: present, but not a document this build reads (its vault name, and why).
/// Never taken for absent: absent where the baseline had it would read as the person removing it, and that would go out over the whole fleet.
#[derive(Clone, Debug, PartialEq)]
pub struct KeptOut {
    pub key: Vec<u8>,
    pub why: &'static str,
}

/// One value of the map's copy as the sync reads it.
enum Held<T> {
    Absent,
    Read(T),
    /// Present, but not a document this build reads: why.
    Out(&'static str),
}

/// A place or the view from the map's scope: absent, read, or present and not a document of this build (an old form left by a conversion that failed, or another build's; the caller keeps it out of the sync).
fn held<T>(store: &mut impl Store, key: &[u8], read: fn(&[u8]) -> Option<T>) -> Result<Held<T>, ()> {
    Ok(match store.get(Scope::Map, key)? {
        None => Held::Absent,
        Some(b) => match read(&b) {
            Some(v) => Held::Read(v),
            None => Held::Out("not a document this build reads"),
        },
    })
}

fn ints(v: &[i64]) -> Vec<VsfType> {
    v.iter().map(|&x| VsfType::i(x as isize)).collect()
}

fn ints_of<const N: usize>(v: &[VsfType]) -> Option<[i64; N]> {
    if v.len() != N {
        return None;
    }
    let mut out = [0i64; N];
    for (o, x) in out.iter_mut().zip(v) {
        *o = x.as_i64()?;
    }
    Some(out)
}

// ── The device's copy as facts, and back ──

/// Which of the kinds the device's copy mirrors a fact is (resolved from its hash, [`Ids::of`]), or another.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Is {
    Kist,
    Answer,
    Again,
    Default,
    Pin,
    Place,
    View,
    Other,
}

/// The kinds the device's copy mirrors, their ids resolved once a pass under the person's kind key.
struct Ids {
    kist: [u8; 32],
    answer: [u8; 32],
    again: [u8; 32],
    default: [u8; 32],
    pin: [u8; 32],
    place: [u8; 32],
    view: [u8; 32],
}

impl Ids {
    fn new(key: &KindKey) -> Ids {
        Ids { kist: kinds::KIST.id(key), answer: kinds::KIST_ANSWER.id(key), again: kinds::KIST_MAY_ASK_AGAIN.id(key), default: kinds::RIGHT_DEFAULT.id(key), pin: kinds::DEVELOPER_PIN.id(key), place: kinds::DECK_PLACE.id(key), view: kinds::DECK_VIEW.id(key) }
    }

    /// Which mirrored kind `kind` is.
    fn of(&self, kind: &[u8; 32]) -> Is {
        [(self.kist, Is::Kist), (self.answer, Is::Answer), (self.again, Is::Again), (self.default, Is::Default), (self.pin, Is::Pin), (self.place, Is::Place), (self.view, Is::View)].into_iter().find(|(k, _)| k == kind).map_or(Is::Other, |(_, is)| is)
    }

    /// A fact of the device's copy, of the mirrored kind `is` (never `Other`).
    fn fact(&self, is: Is, id: Vec<VsfType>, value: Vec<VsfType>, stamp: Option<i64>) -> Fact {
        let (kind, k) = match is {
            Is::Kist => (self.kist, &kinds::KIST),
            Is::Answer => (self.answer, &kinds::KIST_ANSWER),
            Is::Again => (self.again, &kinds::KIST_MAY_ASK_AGAIN),
            Is::Default => (self.default, &kinds::RIGHT_DEFAULT),
            Is::Pin => (self.pin, &kinds::DEVELOPER_PIN),
            Is::Place => (self.place, &kinds::DECK_PLACE),
            Is::View => (self.view, &kinds::DECK_VIEW),
            Is::Other => unreachable!("a fact of the device's copy is of a kind it mirrors"),
        };
        Fact { kind, what: String::from(k.what), id, value, stamp }
    }
}

impl Is {
    /// The kind's words, for the identity service's line.
    fn what(self) -> &'static str {
        match self {
            Is::Kist => kinds::KIST.what,
            Is::Answer => kinds::KIST_ANSWER.what,
            Is::Again => kinds::KIST_MAY_ASK_AGAIN.what,
            Is::Default => kinds::RIGHT_DEFAULT.what,
            Is::Pin => kinds::DEVELOPER_PIN.what,
            Is::Place => kinds::DECK_PLACE.what,
            Is::View => kinds::DECK_VIEW.what,
            Is::Other => "another kind",
        }
    }
}

/// A kist's fact value: its capsule, name, and wants in slot order (each right and the developer's reason), then where its capsule was fetched from when the stower fetched it (`nu`, last: a reader from before 2026-11-10 takes no URL for a name or a reason and skips it), then its version, a `z` per part as written (a reader from before takes no `z` for a right, a name or a reason and skips them), then its icon's content identity when a device holding the capsule has read it (`hp`, since 2026-12-12, icons ahead of capsules: a reader from before takes no `hp` for anything and skips it).
fn kist_value(k: &Kist) -> Vec<VsfType> {
    let wants: Vec<(u8, String)> = k.wants.iter().map(|w| (w.right, w.reason.clone())).collect();
    value_of(&k.capsule, &k.name, &wants, k.source.as_ref(), k.version.as_ref(), k.icon.as_ref())
}

/// A kist fact's value from its parts ([`kist_value`]).
fn value_of(capsule: &[u8; 32], name: &str, wants: &[(u8, String)], source: Option<&String>, version: Option<&ferros_kist::Version>, icon: Option<&vsf::types::Hp>) -> Vec<VsfType> {
    let mut v = vec![VsfType::hb(capsule.to_vec()), VsfType::a(vsf::Ascii::checked("name", String::from(name)))];
    for (right, reason) in wants {
        v.push(VsfType::u(*right as usize, false));
        v.push(VsfType::a(vsf::Ascii::checked("reason", reason.clone())));
    }
    if let Some(u) = source {
        v.push(VsfType::nu(u.clone()));
    }
    if let Some(ver) = version {
        v.extend(ver.values());
    }
    if let Some(hp) = icon {
        v.push(hp.to_vsf());
    }
    v
}

/// A kist fact's value as this build reads it and would write it back: the rights it cannot name and any value of a later build left out.
/// Equal to this device's own value when the device holds everything of the fact it can read.
fn as_read(v: &[VsfType]) -> Option<Vec<VsfType>> {
    let (capsule, name, wants) = kist_of(v)?;
    Some(value_of(&capsule, &name, &wants, source_of(v).as_ref(), version_of_fact(v).as_ref(), icon_of_fact(v).as_ref()))
}

/// A kist fact's version: its `z` values in order, or None when it carries none.
fn version_of_fact(v: &[VsfType]) -> Option<ferros_kist::Version> {
    let parts: Vec<u64> = v
        .iter()
        .filter_map(|x| match x {
            VsfType::z(n) => Some(*n as u64),
            _ => None,
        })
        .collect();
    (!parts.is_empty()).then_some(ferros_kist::Version(parts))
}

/// A kist fact's icon: the content identity (`hp`) of the icon its capsule carries, if it says.
fn icon_of_fact(v: &[VsfType]) -> Option<vsf::types::Hp> {
    v.iter().find_map(|x| vsf::types::Hp::from_vsf(x).ok())
}

/// Where a kist fact's capsule was fetched from, if it says.
fn source_of(v: &[VsfType]) -> Option<String> {
    v.iter().find_map(|x| match x {
        VsfType::nu(u) => Some(u.clone()),
        _ => None,
    })
}

/// A kist fact's value read back: (capsule, name, wants), each value by its type marker and the wants as (right, reason) pairs in order.
fn kist_of(v: &[VsfType]) -> Option<([u8; 32], String, Vec<(u8, String)>)> {
    let capsule = v.iter().find_map(|x| match x {
        VsfType::hb(b) => <[u8; 32]>::try_from(b.as_slice()).ok(),
        _ => None,
    })?;
    let mut name = None;
    let mut wants = Vec::new();
    let mut right: Option<u8> = None;
    for x in v {
        if let Some(n) = x.as_u64() {
            right = u8::try_from(n).ok().filter(|r| (*r as usize) < RIGHTS.len());
        } else if let Some(t) = x.as_string() {
            match right.take() {
                Some(r) => wants.push((r, String::from(t))),
                None if name.is_none() => name = Some(String::from(t)),
                None => {}
            }
        }
    }
    Some((capsule, name?, wants))
}

/// The circle a place is of on this device's deck (ferros_kept::deck): settings, or its kist by its thing (a puck's kind when it is one); None for a kist not in the person's list here.
fn circle_of(list: &Kists, c: &Circle) -> Option<CircleId> {
    match c {
        Circle::Settings => Some(CircleId::Settings),
        Circle::Kist(d, o) => list.by_identity(d, o).map(|k| if k.is_puck() { CircleId::Puck(k.thing()) } else { CircleId::Kist(k.thing()) }),
    }
}

/// Every circle of the deck here with the label it had before the deck document: settings, then each kist by its name (what `map.place.<label>` was named by).
fn labelled(list: &Kists) -> Vec<(CircleId, &str)> {
    let mut v = vec![(CircleId::Settings, "settings")];
    v.extend(list.kists.iter().filter_map(|k| Some((circle_of(list, &Circle::Kist(k.developer, k.option))?, k.name.as_str()))));
    v
}

/// The map's deck document (`map.deck`), read only: absent, read, or present and not one this build reads. Absent with places kept the old way (`map.place.<label>`, until 2026-11-20): those read as the deck, until the map migrates them (it is the deck document's one writer); an old value that does not read keeps every place out. A copy that kept no place has no deck still.
fn deck_held(list: &Kists, store: &mut impl Store) -> Result<Held<Kept>, ()> {
    if let Some(b) = store.get(Scope::Map, deck::KEY)? {
        return Ok(match deck::read(&b) {
            Some(k) => Held::Read(k),
            None => Held::Out("not a deck this build reads"),
        });
    }
    let circles = labelled(list);
    // A refused read is no old place: the migration waits for a vault that answers.
    let mut refused = false;
    let migrated = deck::migrate(&circles, |k| match store.get(Scope::Map, k) {
        Ok(v) => v,
        Err(()) => {
            refused = true;
            None
        }
    });
    if refused {
        return Err(());
    }
    // An old value that is no place document: every place kept out until it reads.
    let Some((kept, old)) = migrated else { return Ok(Held::Out("an old place this build does not read")) };
    Ok(if old.is_empty() { Held::Absent } else { Held::Read(kept) })
}

/// The fleet's places the map has not taken yet (`map.deck.synced`, ferros_kept::deck `SYNCED`: this sync is its one writer), and when that copy was written. A copy that does not read is none: this sync wrote it, and writes it again whole.
fn synced(store: &mut impl Store) -> Result<(Kept, Option<i64>), ()> {
    Ok(match store.get(Scope::Map, deck::SYNCED)? {
        Some(b) => (deck::read(&b).unwrap_or_default(), ferros_kept::created(&b)),
        None => (Kept::default(), None),
    })
}

/// The synced copy written whole, or dropped when nothing waits. False when the vault refused.
fn synced_write(store: &mut impl Store, kept: &Kept, now: i64) -> bool {
    if kept.places.is_empty() {
        return store.remove(Scope::Map, deck::SYNCED);
    }
    // Every radius in it is one the map takes (`deck_write`), so the builder refusing is the vault's kind of failure: refused.
    deck::document(kept, now).is_some_and(|doc| store.set(Scope::Map, deck::SYNCED, &doc))
}

/// One circle's place from the fleet, for the map to take (owner, 2026-11-20: the map is `map.deck`'s one writer; the sync hands it the fleet's changes and never writes it): set in the synced copy. A removal changes nothing here: a place the device holds outranks a removal (`sync` stamps it past the tombstone), so a removal reaches only a circle this device has no place for, and one waiting in the copy is dropped. False when the vault refused.
fn deck_write(store: &mut impl Store, id: CircleId, place: Option<Place>, now: i64) -> bool {
    // A place whose radius the map does not take has no document: the copy keeps what it has, and next pass offers it to the space.
    if place.is_some_and(|p| !deck::radius_ok(p.r)) {
        return true;
    }
    let Ok((mut kept, _)) = synced(store) else { return false };
    let changed = match place {
        Some(p) => kept.set(id, p),
        None => kept.remove(&id),
    };
    !changed || synced_write(store, &kept, now)
}

/// The places on the device as the sync reads them: the map's deck document, overlaid with the fleet's places still waiting for the map in the synced copy (they are the device's from the moment they were handed over, so the map's older place never reads as the person's change); and what of the copy the map has taken dropped from it first (ferros_kept::deck `taken`).
fn device_places(list: &Kists, store: &mut impl Store, now: i64) -> Result<Held<Kept>, ()> {
    let held = deck_held(list, store)?;
    let deck_made = match store.get(Scope::Map, deck::KEY)? {
        Some(b) => ferros_kept::created(&b),
        None => None,
    };
    let (mut waiting, made) = synced(store)?;
    let base = match &held {
        Held::Read(k) => k.clone(),
        Held::Absent => Kept::default(),
        Held::Out(why) => return Ok(Held::Out(why)),
    };
    if deck::taken(&mut waiting, &base, deck_made, made) && !synced_write(store, &waiting, now) {
        return Err(());
    }
    if waiting.places.is_empty() {
        return Ok(held);
    }
    let mut over = base;
    deck::take(&mut over, &waiting);
    Ok(Held::Read(over))
}

/// What the device's copy holds now: every fact, in `scope` for the arrangement, and the places and view kept out of the sync (their ids for `managed`, and what each is).
struct Snapshot {
    facts: Vec<Fact>,
    out_ids: Vec<Vec<VsfType>>,
    out: Vec<KeptOut>,
}

/// Every fact the device's copy holds now, in `scope` for the arrangement.
fn snapshot(list: &Kists, space: &Space, ids: &Ids, store: &mut impl Store, scope: &[u8; 32], now: i64) -> Result<Snapshot, ()> {
    let mut facts = Vec::new();
    for k in &list.kists {
        let id = kist_id(&k.developer, &k.option);
        let mut value = kist_value(k);
        // The space's value whole wherever this build reads in it exactly what the device holds.
        // A want of a right this build cannot name (a later build's, on another device of the fleet) is never read here, and without this the device's own value, short of it, would read as the person's change and go out over the fleet's (2026-11-13: an older build dropped `be_you` and `people` from Photon's entry).
        if let Some(e) = space.get(&ids.kist, &id).filter(|e| !e.gone && e.value != value) {
            if as_read(&e.value).as_ref() == Some(&value) {
                value = e.value.clone();
            }
        }
        // Stamped with when it was stowed: a stow after an unstow (here or on another device) is newer than the unstow's tombstone and wins it; with no stamp the tombstone took it straight back out.
        facts.push(ids.fact(Is::Kist, id, value, (k.stowed != 0).then_some(k.stowed)));
        for w in &k.wants {
            if let Some((granted, when)) = w.answer {
                facts.push(ids.fact(Is::Answer, answer_id(&k.developer, &k.option, w.right), vec![VsfType::u(granted as usize, false)], Some(when)));
            }
        }
        // Whether it may ask again, once the person chose (a kist they never chose for holds no fact: it may), stamped with when they did.
        if let Some((on, when)) = k.again {
            facts.push(ids.fact(Is::Again, kist_id(&k.developer, &k.option), vec![VsfType::u(on as usize, false)], Some(when)));
        }
    }
    // The answers kept for an unstowed kist are the person's still: facts like any answer, so one forgotten on an unstow sheet is a removal the fleet follows.
    for k in list.kept.iter().filter(|k| list.by_identity(&k.developer, &k.option).is_none()) {
        for (right, granted, when) in &k.answers {
            facts.push(ids.fact(Is::Answer, answer_id(&k.developer, &k.option, *right), vec![VsfType::u(*granted as usize, false)], Some(*when)));
        }
        if let Some((on, when)) = k.again {
            facts.push(ids.fact(Is::Again, kist_id(&k.developer, &k.option), vec![VsfType::u(on as usize, false)], Some(when)));
        }
    }
    for p in &list.pins {
        // No stamp of its own: a device that pinned another bundle for a developer the space already pins takes the space's (the first to reach the person's space stands, as trust on first use wants), rather than the later pin winning by its time. Two pins made apart and merged before either device synced are the space's merge to settle (the later write).
        facts.push(ids.fact(Is::Pin, pin_id(&p.developer), pin_value(p), None));
    }
    for r in 0..RIGHTS.len() as u8 {
        facts.push(ids.fact(Is::Default, default_id(r), vec![VsfType::u((list.defaults >> r & 1) as usize, false)], None));
    }
    let (mut out_ids, mut out) = (Vec::new(), Vec::new());
    let mut circles = vec![Circle::Settings];
    circles.extend(list.kists.iter().map(|k| Circle::Kist(k.developer, k.option)));
    // Every place is in the one deck document: read whole, or every place kept out of the sync while it is not one this build reads.
    match device_places(list, store, now)? {
        Held::Absent => {}
        Held::Read(kept) => {
            for c in &circles {
                if let Some(p) = circle_of(list, c).and_then(|id| kept.get(&id).copied()) {
                    facts.push(ids.fact(Is::Place, place_id(scope, c), ints(&p.ints()), None));
                }
            }
        }
        Held::Out(why) => {
            out_ids.extend(circles.iter().map(|c| place_id(scope, c)));
            out.push(KeptOut { key: deck::KEY.to_vec(), why });
        }
    }
    match held(store, b"view", ferros_kept::map::read_view)? {
        Held::Absent => {}
        Held::Read(v) => facts.push(ids.fact(Is::View, view_id(scope), ints(&v), None)),
        Held::Out(why) => {
            out_ids.push(view_id(scope));
            out.push(KeptOut { key: b"view".to_vec(), why });
        }
    }
    Ok(Snapshot { facts, out_ids, out })
}

/// Which of the space's entries this device's copy mirrors: every kist and default; an answer for a want its kist declares here (an answer to a want an older capsule lacks waits in the space, untouched, for the update that brings it), or of a kist no longer in the list whose answers the list keeps (`kept`) or that is stowed nowhere (`live`: the kists the space holds live, read before the pass), so the person's answers forgotten on an unstow sheet go from the space and from every device's kept answers (docs/KISTS.md "The unstow sheet"); a place only in this device's scope and only for a circle it has; the view in its scope.
/// A place or the view in `out` (present here, not a document this build reads: `snapshot`) is not mirrored at all, so its absence from the facts is never read as a removal and the space's value is never written over it.
fn managed(list: &Kists, live: &[([u8; 32], [u8; 32])], scope: &[u8; 32], out: &[Vec<VsfType>], k: Is, id: &[VsfType]) -> bool {
    if (k == Is::Place || k == Is::View) && out.iter().any(|o| o.as_slice() == id) {
        return false;
    }
    match k {
        Is::Kist | Is::Pin => true,
        // A right this build cannot name (a later build's, on another device of the fleet): its default and every answer to it are left in the space as they are.
        // The device's copy never holds one as a fact, so mirrored they would read as the person removing them (2026-11-13).
        Is::Default => id.first().and_then(|v| v.as_u64()).is_some_and(|r| (r as usize) < RIGHTS.len()),
        Is::Answer => match (id.first().and_then(k32), id.get(1).and_then(k32), id.get(2).and_then(|v| v.as_u64()).filter(|&r| (r as usize) < RIGHTS.len())) {
            (Some(d), Some(o), Some(r)) => match list.by_identity(&d, &o) {
                Some(x) => x.wants.iter().any(|w| w.right as u64 == r),
                None => list.kept.iter().any(|x| x.developer == d && x.option == o) || !live.contains(&(d, o)),
            },
            _ => false,
        },
        // Whether a kist may ask again goes as its answers do: the kist's in the list, else kept with an unstowed kist's answers, or of a kist stowed nowhere (forgotten with the answers on an unstow sheet).
        Is::Again => match (id.first().and_then(k32), id.get(1).and_then(k32)) {
            (Some(d), Some(o)) => list.by_identity(&d, &o).is_some() || list.kept.iter().any(|x| x.developer == d && x.option == o) || !live.contains(&(d, o)),
            _ => false,
        },
        Is::Place => place_of(id).is_some_and(|(s, c)| s == *scope && circle_of(list, &c).is_some()),
        Is::View => id.first().and_then(k32) == Some(*scope),
        Is::Other => false,
    }
}

/// What a sync did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    /// The places and the view of this device's copy left out of the sync (present, not a document this build reads), for the identity service's line; empty when every one was read.
    pub kept_out: Vec<KeptOut>,
    /// The space gained a change made on this device: it goes to the fleet.
    pub space_changed: bool,
    /// Writes made to the device's copy from the space: the map reads its places again.
    pub wrote: usize,
    /// The kinds written, their words, each once, for the identity service's line: a sync that writes on every pass names what does not stay (2026-11-10: four writes every cycle on the Pro, its copy unchanged).
    pub kinds: Vec<&'static str>,
}

/// One write from the space applied to the device's copy (the list in hand; places and the view straight to the vault, as their documents stamped `now`). False when the vault refused.
fn apply(is: Is, w: Write, list: &mut Kists, list_changed: &mut bool, store: &mut impl Store, now: i64) -> bool {
    match (is, w) {
        (Is::Kist, Write::Set { id, value, .. }) => {
            let (Some(d), Some(o), Some((capsule, name, wants))) = (id.first().and_then(k32), id.get(1).and_then(k32), kist_of(&value)) else { return true };
            // A kist renamed on another device keeps its place here: the deck knows a circle by its thing, never its name.
            // The answers it had here, or kept from an unstow here (Kists::stow); its source the space's. Its stow time stays this device's own (none for a kist that only arrived): the stamp matters only to a stow made here, which sets it.
            let decl = ferros_kist::Decl { name, wants, marks: alloc::vec::Vec::new() };
            let i = list.stow(capsule, d, o, &decl);
            list.kists[i].source = source_of(&value);
            list.kists[i].version = version_of_fact(&value);
            // Its icon's identity the space's too: the hash this device checks an icon fetched ahead of the capsule against (payloads/kists `icons_ahead`).
            list.kists[i].icon = icon_of_fact(&value);
            *list_changed = true;
            true
        }
        (Is::Kist, Write::Remove { id, .. }) => {
            let (Some(d), Some(o)) = (id.first().and_then(k32), id.get(1).and_then(k32)) else { return true };
            // Unstowed on another device: gone from this list too, its answers kept here for a stow again (Kists::remove).
            list.remove(&d, &o);
            *list_changed = true;
            true
        }
        (Is::Answer, Write::Set { id, value, updated, .. }) => {
            let granted = value.first().and_then(|v| v.as_u64()) == Some(1);
            set_answer(list, &id, Some((granted, updated)));
            *list_changed = true;
            true
        }
        (Is::Answer, Write::Remove { id, .. }) => {
            set_answer(list, &id, None);
            *list_changed = true;
            true
        }
        (Is::Again, Write::Set { id, value, updated, .. }) => {
            let on = value.first().and_then(|v| v.as_u64()) == Some(1);
            set_again(list, &id, Some((on, updated)));
            *list_changed = true;
            true
        }
        // Removed (forgotten with the kist's answers): it may ask again, as before the person chose.
        (Is::Again, Write::Remove { id, .. }) => {
            set_again(list, &id, None);
            *list_changed = true;
            true
        }
        (Is::Default, Write::Set { id, value, .. }) => {
            if let Some(r) = id.first().and_then(|v| v.as_u64()).filter(|r| (*r as usize) < RIGHTS.len()) {
                let on = value.first().and_then(|v| v.as_u64()) == Some(1);
                list.defaults = (list.defaults & !(1 << r)) | ((on as u32) << r);
                *list_changed = true;
            }
            true
        }
        (Is::Pin, Write::Set { id, value, updated, .. }) => {
            // Each value by its type marker: the commitment `hp`, the name `a`. WHY `try_from`: the length is the space's (another device wrote it); it refuses any but 32 bytes.
            let bundle = value.iter().find_map(|v| match v {
                VsfType::hp(h) => <[u8; 32]>::try_from(h.as_slice()).ok(),
                _ => None,
            });
            let (Some(developer), Some(bundle)) = (id.first().and_then(k32), bundle) else { return true };
            let name = value.iter().find_map(|v| match v {
                VsfType::a(t) => Some(String::from(t.as_str())),
                _ => None,
            });
            match list.pins.iter_mut().find(|x| x.developer == developer) {
                // What this build does not read of the pin stays as it was.
                Some(x) => (x.bundle, x.name, x.pinned) = (bundle, name, updated),
                None => list.pins.push(ferros_kist::Pin { developer, bundle, name, pinned: updated, unread: Vec::new() }),
            }
            *list_changed = true;
            true
        }
        (Is::Pin, Write::Remove { id, .. }) => {
            if let Some(d) = id.first().and_then(k32) {
                list.pins.retain(|p| p.developer != d);
                *list_changed = true;
            }
            true
        }
        // Into the deck document, the circle by its thing (`deck_write`).
        (Is::Place, Write::Set { id, value, .. }) => match (place_of(&id).and_then(|(_, c)| circle_of(list, &c)), ints_of::<5>(&value)) {
            (Some(c), Some(p)) => deck_write(store, c, Some(Place::from_ints(&p)), now),
            _ => true,
        },
        (Is::Place, Write::Remove { id, .. }) => match place_of(&id).and_then(|(_, c)| circle_of(list, &c)) {
            Some(c) => deck_write(store, c, None, now),
            None => true,
        },
        (Is::View, Write::Set { value, .. }) => match ints_of::<4>(&value).map(|v| ferros_kept::map::view(&v, now)) {
            Some(Some(doc)) => store.set(Scope::Map, b"view", &doc),
            // A view whose document does not build is not written: refused like a write the vault did not take.
            Some(None) => false,
            None => true,
        },
        (Is::View, Write::Remove { .. }) => store.remove(Scope::Map, b"view"),
        // A default is never removed (every right has one); other kinds are not the device's copy.
        _ => true,
    }
}

/// An answer from the space into the device's copy: the want of a kist in the list, else the answers kept for an unstowed one (made when the first comes; gone with its last).
fn set_answer(list: &mut Kists, id: &[VsfType], answer: Option<(bool, i64)>) {
    let (Some(d), Some(o), Some(r)) = (id.first().and_then(k32), id.get(1).and_then(k32), id.get(2).and_then(|v| v.as_u64())) else { return };
    if let Some(k) = list.kists.iter_mut().find(|k| k.developer == d && k.option == o) {
        if let Some(w) = k.wants.iter_mut().find(|w| w.right as u64 == r) {
            w.answer = answer;
        }
        return;
    }
    // WHY: the right is the space's (another device wrote it); one past the rights this build knows is no answer to keep.
    if r as usize >= RIGHTS.len() {
        return;
    }
    let r = r as u8;
    let at = match list.kept.iter().position(|k| k.developer == d && k.option == o) {
        Some(i) => i,
        None if answer.is_some() => {
            list.kept.push(ferros_kist::Kept { developer: d, option: o, answers: Vec::new(), again: None, unread: Vec::new() });
            list.kept.len() - 1
        }
        None => return,
    };
    let kept = &mut list.kept[at].answers;
    kept.retain(|a| a.0 != r);
    if let Some((granted, when)) = answer {
        kept.push((r, granted, when));
    }
    if list.kept[at].empty() {
        list.kept.swap_remove(at);
    }
}

/// Whether a kist may ask again, from the space into the device's copy: the kist's own in the list, else kept with the answers of an unstowed one (made when it comes; gone when nothing is kept).
fn set_again(list: &mut Kists, id: &[VsfType], again: Option<(bool, i64)>) {
    let (Some(d), Some(o)) = (id.first().and_then(k32), id.get(1).and_then(k32)) else { return };
    if let Some(k) = list.kists.iter_mut().find(|k| k.developer == d && k.option == o) {
        k.again = again;
        return;
    }
    let at = match list.kept.iter().position(|k| k.developer == d && k.option == o) {
        Some(i) => i,
        None if again.is_some() => {
            list.kept.push(ferros_kist::Kept { developer: d, option: o, answers: Vec::new(), again: None, unread: Vec::new() });
            list.kept.len() - 1
        }
        None => return,
    };
    list.kept[at].again = again;
    if list.kept[at].empty() {
        list.kept.swap_remove(at);
    }
}

/// The person's list from the vault: an empty one when none was written; Err when refused or unreadable (never written over).
pub fn read_list(store: &mut impl Store) -> Result<Kists, ()> {
    match store.get(Scope::Kists, ferros_kist::LIST)? {
        None => Ok(Kists::default()),
        Some(doc) => Kists::parse(&doc).map_err(|_| ()),
    }
}

/// Join the device's copy to the space: the person's changes made here go into the space, the space's into the device's copy. A pass at a time until nothing moves: a kist that arrives in one pass has its answers and its circle's place in the next (at most four; a fifth would mean the copy does not keep what it is given). `me` is this device's key, `now` the Eagle time.
///
/// Fails without writing anything more when the vault refuses a read or a write; the baseline is then left as it was before the pass, so the next sync sees the copy as it really is and never mistakes a write that did not land for the person removing something.
pub fn sync(space: &mut Space, key: &KindKey, base: &mut Baseline, store: &mut impl Store, me: &[u8; 32], now: i64) -> Result<Outcome, &'static str> {
    let start = space.digest();
    // Every kind under this fleet key's kind key first: facts written under the key before a rotation are the person's still, and with their kinds hashed again they are found (and the change goes out to the fleet).
    space.rekey(key);
    let ids = Ids::new(key);
    let mut wrote = 0;
    let mut kinds: Vec<&'static str> = Vec::new();
    let mut kept_out = Vec::new();
    for _ in 0..4 {
        let mut list = read_list(store).map_err(|_| "the person's list is not readable")?;
        let scope = if deck_sync(space, key, me) { FLEET } else { *me };
        let Snapshot { mut facts, out_ids, out } = snapshot(&list, space, &ids, store, &scope, now).map_err(|_| "the map's places are not readable")?;
        kept_out = out;
        // A place or the view this device holds where the space holds a removal: the device's, stamped past the removal (owner, 2026-11-12, on the 8a: "sometimes that ferros logo just BOOP!").
        // A circle's place goes with its circle: an unstowed kist's is left alone by every device (`managed`), so a place's tombstone only ever came from a copy that lost its place while the circle stood, and it must not stick.
        // Until this a place has no stamp of its own, so a removal stuck: the settings circle's (in the space since a copy lost it) took map.place.settings back out of the 8a's vault within 4 s of every save, the generation moved, and the map placed every circle again with settings at its seed, far off the deck and at whatever size it last had.
        for f in facts.iter_mut().filter(|f| f.kind == ids.place || f.kind == ids.view) {
            if let Some(e) = space.get(&f.kind, &f.id).filter(|e| e.gone) {
                f.stamp = Some(e.updated + 1);
            }
        }
        let before = base.clone();
        let live: Vec<([u8; 32], [u8; 32])> = space.entries().iter().filter(|e| e.kind == ids.kist && !e.gone).filter_map(|e| Some((e.id.first().and_then(k32)?, e.id.get(1).and_then(k32)?))).collect();
        let writes = reconcile(space, base, &facts, |k, id| managed(&list, &live, &scope, &out_ids, ids.of(k), id), *me, now);
        if writes.is_empty() {
            break;
        }
        let mut list_changed = false;
        // Kists before answers and places: an answer or a place names a kist the list must already hold.
        let kind_of = |w: &Write| match w {
            Write::Set { kind, .. } | Write::Remove { kind, .. } => ids.of(kind),
        };
        let (first, rest): (Vec<Write>, Vec<Write>) = writes.into_iter().partition(|w| kind_of(w) == Is::Kist);
        for w in first.into_iter().chain(rest) {
            let is = kind_of(&w);
            if !kinds.contains(&is.what()) {
                kinds.push(is.what());
            }
            if !apply(is, w, &mut list, &mut list_changed, store, now) {
                *base = before;
                return Err("the vault did not take a write");
            }
            wrote += 1;
        }
        if list_changed {
            let doc = list.build(now).map_err(|_| "the person's list does not build")?;
            if !store.set(Scope::Kists, ferros_kist::LIST, &doc) {
                *base = before;
                return Err("the vault did not take the person's list");
            }
        }
    }
    Ok(Outcome { kept_out, space_changed: space.digest() != start, wrote, kinds })
}

/// The capsules the person's list names that this device lacks (`has` asks the device's `capsules.`), in list order: what the fetch must bring (docs/IDENTITY-SPACE.md "Capsules").
pub fn missing_capsules(list: &Kists, mut has: impl FnMut(&[u8; 32]) -> bool) -> Vec<[u8; 32]> {
    list.kists.iter().map(|k| k.capsule).filter(|c| !has(c)).collect()
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use ferros_kept::map::{read_place, read_view};
    use std::collections::BTreeMap;

    const ONE: i64 = ferros_kept::map::ONE;

    /// A place's document as the map writes it (stamped at some Eagle time: the sync reads what a document says, not when it was made).
    fn encode_place(p: &[i64; 5]) -> Vec<u8> {
        ferros_kept::map::place(p, 1 << 40).unwrap()
    }

    fn encode_view(v: &[i64; 4]) -> Vec<u8> {
        ferros_kept::map::view(v, 1 << 40).unwrap()
    }

    /// The map's copy as what it says: each place by its circle's thing (settings by its name) or by its old name before the deck document, and the view, their values (two copies made at different times, or written in another order, say the same).
    fn said(m: &BTreeMap<Vec<u8>, Vec<u8>>) -> BTreeMap<Vec<u8>, Vec<i64>> {
        let mut out = BTreeMap::new();
        for (k, v) in m {
            if k == b"view" {
                out.insert(k.clone(), read_view(v).unwrap().to_vec());
            } else if k == deck::SYNCED {
                // What the fleet sent and the map has not taken: the map takes it (`map_runs`) before anything is compared.
                continue;
            } else if k == deck::KEY {
                for (id, p) in deck::read(v).unwrap().places {
                    out.insert(id.thing().map_or(b"settings".to_vec(), |t| t.as_bytes().to_vec()), p.ints().to_vec());
                }
            } else {
                out.insert(k.clone(), read_place(v).unwrap().to_vec());
            }
        }
        out
    }

    /// A kist's circle as the map names it.
    fn kc(k: ([u8; 32], [u8; 32])) -> CircleId {
        CircleId::Kist(ferros_thing::kist(&k.0, &k.1))
    }

    /// The Eagle time after the deck document and the synced copy: what the map stamps a write with (its clock moves on; the tests' other documents carry made-up times).
    fn after(v: &Vault) -> i64 {
        [deck::KEY, deck::SYNCED].iter().filter_map(|k| v.map.get(*k).and_then(|d| ferros_kept::created(d))).max().unwrap_or(0) + 1
    }

    /// The map, as payloads/map `load_deck` does it, the deck document's one writer: its deck read (or the old per-label places migrated once, the old values deleted), the fleet's places waiting in the synced copy taken, and the deck written when anything changed.
    fn map_runs(v: &mut Vault) {
        let list = read_list(v).unwrap();
        let (mut kept, mut changed) = match v.map.get(deck::KEY) {
            Some(d) => (deck::read(d).unwrap_or_default(), false),
            None => match deck::migrate(&labelled(&list), |k| v.map.get(k).cloned()) {
                Some((k, old)) => {
                    for o in &old {
                        v.map.remove(o);
                    }
                    (k, !old.is_empty())
                }
                None => return,
            },
        };
        let synced = v.map.get(deck::SYNCED).and_then(|d| deck::read(d)).unwrap_or_default();
        changed |= deck::take(&mut kept, &synced);
        if changed {
            let at = after(v);
            v.map.insert(deck::KEY.to_vec(), deck::document(&kept, at).unwrap());
        }
    }

    /// A circle's place on the device as the person sees it: the map run first (it takes what the fleet sent), then its deck document.
    fn place_at(v: &mut Vault, id: CircleId) -> Option<[i64; 5]> {
        map_runs(v);
        v.map.get(deck::KEY).and_then(|d| deck::read(d)).and_then(|k| k.get(&id).map(|p| p.ints()))
    }

    /// A circle's place set (or dropped) by the person, as the map writes it: what the fleet sent taken first, the deck stamped after everything before.
    fn put_place(v: &mut Vault, id: CircleId, p: Option<[i64; 5]>) {
        map_runs(v);
        let mut k = v.map.get(deck::KEY).and_then(|d| deck::read(d)).unwrap_or_default();
        match p {
            Some(p) => k.set(id, Place::from_ints(&p)),
            None => k.remove(&id),
        };
        let at = after(v);
        v.map.insert(deck::KEY.to_vec(), deck::document(&k, at).unwrap());
    }

    /// A vault in memory: its two scopes by name. `locked` refuses every read, as a vault with nobody present does.
    #[derive(Default, Clone)]
    struct Vault {
        kists: BTreeMap<Vec<u8>, Vec<u8>>,
        map: BTreeMap<Vec<u8>, Vec<u8>>,
        locked: bool,
    }

    impl Vault {
        fn scope(&mut self, s: Scope) -> &mut BTreeMap<Vec<u8>, Vec<u8>> {
            match s {
                Scope::Kists => &mut self.kists,
                Scope::Map => &mut self.map,
            }
        }
    }

    impl Store for Vault {
        fn get(&mut self, s: Scope, key: &[u8]) -> Result<Option<Vec<u8>>, ()> {
            if self.locked {
                return Err(());
            }
            Ok(self.scope(s).get(key).cloned())
        }
        fn set(&mut self, s: Scope, key: &[u8], value: &[u8]) -> bool {
            assert!(!(s == Scope::Map && (key == deck::KEY || key.starts_with(b"place."))), "the sync never writes the map's deck (owner, 2026-11-20: the map is its one writer)");
            self.scope(s).insert(key.to_vec(), value.to_vec());
            true
        }
        fn remove(&mut self, s: Scope, key: &[u8]) -> bool {
            assert!(!(s == Scope::Map && (key == deck::KEY || key.starts_with(b"place."))), "the sync never removes the map's deck or its old places");
            self.scope(s).remove(key);
            true
        }
    }

    const PRO: [u8; 32] = [0x11; 32];
    const FRESH: [u8; 32] = [0x22; 32];
    const OTHER: [u8; 32] = [0x33; 32];
    const MAHERE: ([u8; 32], [u8; 32]) = ([0x4D; 32], [0x01; 32]);
    const PHOTON: ([u8; 32], [u8; 32]) = ([0x50; 32], [0x02; 32]);

    fn decl(name: &str, wants: &[(u8, &str)]) -> ferros_kist::Decl {
        ferros_kist::Decl { name: String::from(name), wants: wants.iter().map(|(r, s)| (*r, String::from(*s))).collect(), marks: alloc::vec::Vec::new() }
    }

    /// The Pro as the owner had it: Mahere and Photon stowed and answered, a default on, every circle moved and turned by hand, the view turned.
    fn arranged_pro() -> Vault {
        let mut l = Kists::default();
        l.defaults = 1 << 7;
        let m = l.stow([0xA1; 32], MAHERE.0, MAHERE.1, &decl("Mahere", &[(0, "to draw the map"), (6, "to show where you are")]));
        l.kists[m].wants[0].answer = Some((true, 1000));
        l.kists[m].wants[1].answer = Some((false, 1001));
        let p = l.stow([0xA2; 32], PHOTON.0, PHOTON.1, &decl("Photon", &[(0, "to draw"), (7, "to reach your friends")]));
        l.kists[p].wants[0].answer = Some((true, 1002));
        l.kists[p].wants[1].answer = Some((true, 1003));
        let mut v = Vault::default();
        v.set(Scope::Kists, ferros_kist::LIST, &l.build(1004).unwrap());
        v.map.insert(place_key("settings"), encode_place(&[-5 << 8, 7 << 8, 300, 0, ONE]));
        v.map.insert(place_key("Mahere"), encode_place(&[900 << 8, -40 << 8, 180, -ONE, 0]));
        v.map.insert(place_key("Photon"), encode_place(&[-700 << 8, 650 << 8, 220, 11585, -11585]));
        v.set(Scope::Map, b"view", &encode_view(&[12 << 8, -3 << 8, 11585, 11585]));
        v
    }

    /// The device's copy as the person sees it: the list (answers and defaults), every place and the view.
    fn seen(v: &mut Vault) -> (Kists, BTreeMap<Vec<u8>, Vec<i64>>) {
        map_runs(v);
        (read_list(v).unwrap(), said(&v.map))
    }

    /// The test fleet's kind key, from the fleet key `hand_over` seals under.
    fn kk() -> KindKey {
        kind_key(&[0x88; 32])
    }

    /// Sealed on one device, opened on another: the bytes that cross the fleet (or sit at fgtw.org).
    fn hand_over(space: &Space) -> Space {
        let (hp, key) = ([0x77; 32], [0x88; 32]);
        let sealed = fgtw::space::seal(&space.to_doc(5000).unwrap(), &hp, &key).unwrap();
        Space::from_doc(&fgtw::space::open(&sealed, &hp, &key).unwrap()).unwrap()
    }

    /// 2026-11-13, on the 8a: a build that cannot name a right must leave everything of it in the person's space as it is, however often it syncs and whatever the person changes on it.
    /// A later device's Photon wants the right after this build's last (`RIGHTS.len()`, between be you and people), the person answered it, turned its default on, and answered it for a kist stowed nowhere; this device syncs, takes Photon, changes an answer of its own, unstows and stows nothing, and every one of those entries is the later device's still, byte for byte.
    #[test]
    fn a_right_this_build_cannot_name_stays_in_the_space() {
        let later = RIGHTS.len() as u8;
        let reason = |s: &str| VsfType::a(vsf::Ascii::checked("reason", String::from(s)));
        let mut sp = Space::new();
        let put = |sp: &mut Space, kind: &Kind, id: Vec<VsfType>, value: Vec<VsfType>, updated: i64| {
            sp.put(kind.entry(&kk(), id, value, updated, OTHER, false));
        };
        let photon = vec![VsfType::hb(vec![0xA2; 32]), VsfType::a(vsf::Ascii::checked("name", String::from("Photon"))), VsfType::u(7, false), reason("to reach your people"), VsfType::u(ferros_kist::BE_YOU as usize, false), reason("to be you"), VsfType::u(later as usize, false), reason("a later reason"), VsfType::u(ferros_kist::PEOPLE as usize, false), reason("to know your people")];
        put(&mut sp, &kinds::KIST, kist_id(&PHOTON.0, &PHOTON.1), photon, 1000);
        for (r, t) in [(7, 1001), (ferros_kist::BE_YOU, 1002), (later, 1003), (ferros_kist::PEOPLE, 1004)] {
            put(&mut sp, &kinds::KIST_ANSWER, answer_id(&PHOTON.0, &PHOTON.1, r), vec![VsfType::u(1, false)], t);
        }
        put(&mut sp, &kinds::RIGHT_DEFAULT, default_id(later), vec![VsfType::u(1, false)], 1005);
        put(&mut sp, &kinds::KIST_ANSWER, answer_id(&MAHERE.0, &MAHERE.1, later), vec![VsfType::u(0, false)], 1006);
        let theirs: Vec<fgtw::space::Entry> = sp.entries().to_vec();
        let unchanged = |sp: &Space| {
            for e in theirs.iter().filter(|e| e.kind != kinds::KIST_ANSWER.id(&kk()) || e.id.get(2).and_then(|v| v.as_u64()) != Some(7)) {
                let now = sp.get(&e.kind, &e.id).unwrap();
                assert_eq!((fgtw::space::bytes_of(&now.value), now.updated, now.gone, now.by), (fgtw::space::bytes_of(&e.value), e.updated, e.gone, e.by), "{} {:?}", e.what, e.id);
            }
        };
        let mut v = Vault::default();
        let mut b = Baseline::default();
        sync(&mut sp, &kk(), &mut b, &mut v, &PRO, 2000).unwrap();
        unchanged(&sp);
        // Photon in this device's list with the wants it can name, answered; the later right nowhere in it.
        let l = read_list(&mut v).unwrap();
        let k = l.by_identity(&PHOTON.0, &PHOTON.1).unwrap();
        assert_eq!(k.wants.iter().map(|w| (w.right, w.answer.map(|a| a.0))).collect::<Vec<_>>(), vec![(7, Some(true)), (ferros_kist::BE_YOU, Some(true)), (ferros_kist::PEOPLE, Some(true))]);
        // Settled: nothing moves on a second pass.
        assert_eq!(sync(&mut sp, &kk(), &mut b, &mut v, &PRO, 2001).unwrap(), Outcome::default());
        // The person turns Photon's network off here: that answer goes out, nothing of the later right moves.
        let mut l = read_list(&mut v).unwrap();
        l.kists[0].wants[0].answer = Some((false, 2100));
        v.set(Scope::Kists, ferros_kist::LIST, &l.build(2100).unwrap());
        assert!(sync(&mut sp, &kk(), &mut b, &mut v, &PRO, 2101).unwrap().space_changed);
        assert_eq!(sp.get(&kinds::KIST_ANSWER.id(&kk()), &answer_id(&PHOTON.0, &PHOTON.1, 7)).unwrap().value, vec![VsfType::u(0, false)]);
        unchanged(&sp);
        // Across the fleet and back, then a fresh pass from no baseline (a restart): still theirs.
        let mut sp = hand_over(&sp);
        sync(&mut sp, &kk(), &mut Baseline::default(), &mut v, &PRO, 2200).unwrap();
        unchanged(&sp);
    }

    /// The end test on the host: arrange, reset, attest. The Pro's arrangement goes into its space; a factory-reset device (an empty vault) takes the sealed space and comes back with the same kists, the same answers (nothing to ask), the same defaults, every circle in the same spot and turn, the same view.
    #[test]
    fn a_reset_device_comes_back_as_it_was() {
        let mut pro = arranged_pro();
        let (mut sp, mut bp) = (Space::new(), Baseline::default());
        let o = sync(&mut sp, &kk(), &mut bp, &mut pro, &PRO, 2000).unwrap();
        assert!(o.space_changed);
        assert_eq!(o.wrote, 0, "the first device's copy is the space");
        let mut fresh = Vault::default();
        let (mut sf, mut bf) = (hand_over(&sp), Baseline::default());
        let o = sync(&mut sf, &kk(), &mut bf, &mut fresh, &FRESH, 3000).unwrap();
        assert!(!o.space_changed, "a fresh device adds nothing of its own");
        assert!(o.wrote > 0);
        let (lp, mp) = seen(&mut pro);
        let (lf, mf) = seen(&mut fresh);
        assert_eq!(lf, lp, "the same kists, answers and defaults");
        assert_eq!(mf, mp, "every place and the view, the same values");
        assert!(lf.kists.iter().all(|k| !k.unanswered()), "nothing asked again");
        assert_eq!(missing_capsules(&lf, |_| false), vec![[0xA1; 32], [0xA2; 32]]);
        // Settled: a second sync moves nothing.
        assert_eq!(sync(&mut sf, &kk(), &mut bf, &mut fresh, &FRESH, 3001).unwrap(), Outcome::default());
    }

    /// A rotation of the fleet key (a shrink) moves every kind's id, and no device keeps the key before: a reset device that holds only the new key takes the space written under the old one, its kinds hashed again from their words, and comes back as it was.
    #[test]
    fn a_rotated_fleet_key_keeps_every_fact() {
        let mut pro = arranged_pro();
        let (mut sp, mut bp) = (Space::new(), Baseline::default());
        sync(&mut sp, &kk(), &mut bp, &mut pro, &PRO, 2000).unwrap();
        let later = kind_key(&[0x99; 32]);
        let mut fresh = Vault::default();
        let (mut sf, mut bf) = (hand_over(&sp), Baseline::default());
        assert!(sf.get(&kinds::KIST.id(&later), &kist_id(&MAHERE.0, &MAHERE.1)).is_none(), "under the new key's ids before the sync");
        let o = sync(&mut sf, &later, &mut bf, &mut fresh, &FRESH, 3000).unwrap();
        assert!(o.space_changed, "the rekeyed space goes out to the fleet");
        assert!(sf.get(&kinds::KIST.id(&later), &kist_id(&MAHERE.0, &MAHERE.1)).is_some());
        assert_eq!(seen(&mut fresh), seen(&mut pro));
        assert_eq!(sync(&mut sf, &later, &mut bf, &mut fresh, &FRESH, 3001).unwrap(), Outcome::default());
    }

    /// Two devices with the sync on: a move on one reaches the other; an answer changed on the other reaches the first; one switched off keeps its own arrangement while kists and answers still follow.
    #[test]
    fn the_fleet_shares_one_deck_unless_a_device_opts_out() {
        let mut a = arranged_pro();
        let (mut sa, mut ba) = (Space::new(), Baseline::default());
        sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2000).unwrap();
        let mut b = Vault::default();
        let (mut sb, mut bb) = (sa.clone(), Baseline::default());
        sync(&mut sb, &kk(), &mut bb, &mut b, &OTHER, 2100).unwrap();
        // The Pro moves Mahere; the other device revokes Photon's network.
        put_place(&mut a, kc(MAHERE), Some([1 << 8, 2 << 8, 190, 0, ONE]));
        let mut lb = read_list(&mut b).unwrap();
        lb.kists[1].wants[1].answer = Some((false, 2200));
        b.set(Scope::Kists, ferros_kist::LIST, &lb.build(2200).unwrap());
        assert!(sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2300).unwrap().space_changed);
        assert!(sync(&mut sb, &kk(), &mut bb, &mut b, &OTHER, 2201).unwrap().space_changed);
        sa.merge(hand_over(&sb));
        sb.merge(hand_over(&sa));
        sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2400).unwrap();
        sync(&mut sb, &kk(), &mut bb, &mut b, &OTHER, 2401).unwrap();
        assert_eq!(seen(&mut a), seen(&mut b));
        assert_eq!(read_list(&mut a).unwrap().kists[1].wants[1].answer, Some((false, 2200)));
        assert_eq!(place_at(&mut a, kc(MAHERE)).unwrap()[0], 1 << 8);
        // The other device switches its deck sync off, then the Pro moves settings: the other keeps its own.
        set_deck_sync(&mut sb, &kk(), &OTHER, false, 2500);
        sync(&mut sb, &kk(), &mut bb, &mut b, &OTHER, 2501).unwrap();
        put_place(&mut a, CircleId::Settings, Some([0, 0, 300, 0, ONE]));
        sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2600).unwrap();
        sa.merge(hand_over(&sb));
        sb.merge(hand_over(&sa));
        sync(&mut sb, &kk(), &mut bb, &mut b, &OTHER, 2700).unwrap();
        assert_ne!(place_at(&mut b, CircleId::Settings), place_at(&mut a, CircleId::Settings), "opted out: its own arrangement");
        assert_eq!(read_list(&mut b).unwrap(), read_list(&mut a).unwrap(), "kists and answers still follow");
        // Its own arrangement is in the space too: reset that device and it comes back to its own, not the fleet's.
        let mut reset = Vault::default();
        let (mut sr, mut br) = (hand_over(&sb), Baseline::default());
        sync(&mut sr, &kk(), &mut br, &mut reset, &OTHER, 2800).unwrap();
        assert_eq!(seen(&mut reset).1, seen(&mut b).1);
    }

    /// The 8a, 2026-11-12: the space held a removal of the settings circle's place (a copy had lost it while the circle stood), and the 8a's place for it was taken back out within one sync of every save. A place the device holds wins over a removal now: back in the space, kept on the device, and handed to a sibling.
    #[test]
    fn a_place_removal_does_not_stick() {
        let mut a = arranged_pro();
        let (mut sa, mut ba) = (Space::new(), Baseline::default());
        sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2000).unwrap();
        // A copy that lost settings' place: the removal goes into the space.
        put_place(&mut a, CircleId::Settings, None);
        assert!(sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2100).unwrap().space_changed);
        assert!(sa.get(&kinds::DECK_PLACE.id(&kk()), &place_id(&FLEET, &Circle::Settings)).is_some_and(|e| e.gone));
        // The map keeps settings' place again (a move, the release's rescale).
        let kept = [3 << 8, 4 << 8, 120, 0, ONE];
        put_place(&mut a, CircleId::Settings, Some(kept));
        let o = sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2200).unwrap();
        assert!(o.space_changed, "the place goes back into the space");
        assert_eq!(o.wrote, 0, "and is not taken back out");
        assert_eq!(place_at(&mut a, CircleId::Settings), Some(kept));
        assert_eq!(sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2300).unwrap(), Outcome::default(), "settled");
        // A sibling that had taken the removal gets the place.
        let mut b = Vault::default();
        let (mut sb, mut bb) = (hand_over(&sa), Baseline::default());
        sync(&mut sb, &kk(), &mut bb, &mut b, &OTHER, 2400).unwrap();
        assert_eq!(place_at(&mut b, CircleId::Settings), Some(kept));
    }

    /// Unstowed on one device: gone from the other too, the answers kept on both and in the space; stowed again later (the stower stamps when), it wins over the unstow's tombstone and asks nothing anywhere. Its source and version travel with it.
    #[test]
    fn an_unstow_travels_and_a_stow_again_asks_nothing() {
        let mut a = arranged_pro();
        let (mut sa, mut ba) = (Space::new(), Baseline::default());
        sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2000).unwrap();
        let mut b = Vault::default();
        let (mut sb, mut bb) = (sa.clone(), Baseline::default());
        sync(&mut sb, &kk(), &mut bb, &mut b, &OTHER, 2100).unwrap();
        // The Pro unstows Photon.
        let mut la = read_list(&mut a).unwrap();
        assert!(la.remove(&PHOTON.0, &PHOTON.1).is_some());
        a.set(Scope::Kists, ferros_kist::LIST, &la.build(2200).unwrap());
        assert!(sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2201).unwrap().space_changed);
        sb.merge(hand_over(&sa));
        sync(&mut sb, &kk(), &mut bb, &mut b, &OTHER, 2300).unwrap();
        let lb = read_list(&mut b).unwrap();
        assert!(lb.by_identity(&PHOTON.0, &PHOTON.1).is_none(), "gone on the other device");
        assert_eq!(lb.kept.len(), 1, "its answers kept there");
        assert!(sa.live(&kinds::KIST_ANSWER.id(&kk())).any(|e| e.id.first().and_then(k32) == Some(PHOTON.0)), "and in the space");
        // Stowed again on the Pro from the directory, after the unstow: a newer capsule, its source, its stow time.
        let mut la = read_list(&mut a).unwrap();
        let p = la.stow([0xB2; 32], PHOTON.0, PHOTON.1, &decl("Photon", &[(0, "to draw"), (7, "to reach your friends")]));
        assert!(!la.kists[p].unanswered(), "its answers back from the kept ones");
        la.kists[p].source = Some(String::from("http://kists.fgtw.org/capsules/b2.vsf"));
        la.kists[p].stowed = 2400;
        la.kists[p].version = Some(ferros_kist::Version(vec![0, 2, 0]));
        a.set(Scope::Kists, ferros_kist::LIST, &la.build(2400).unwrap());
        sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2401).unwrap();
        assert!(read_list(&mut a).unwrap().by_identity(&PHOTON.0, &PHOTON.1).is_some(), "not taken back out by the tombstone");
        sb.merge(hand_over(&sa));
        sync(&mut sb, &kk(), &mut bb, &mut b, &OTHER, 2500).unwrap();
        let lb = read_list(&mut b).unwrap();
        let k = lb.by_identity(&PHOTON.0, &PHOTON.1).expect("back on the other device");
        assert_eq!(k.capsule, [0xB2; 32]);
        assert_eq!(k.source.as_deref(), Some("http://kists.fgtw.org/capsules/b2.vsf"));
        assert_eq!(k.version.as_ref().map(|v| v.0.clone()), Some(vec![0, 2, 0]), "its version, as written");
        assert!(!k.unanswered(), "nothing asked on the other device either");
        assert!(lb.kept.is_empty());
        // A fresh device restored from the space: the source comes with the list, for its restore to fetch from.
        let mut fresh = Vault::default();
        let (mut sf, mut bf) = (hand_over(&sa), Baseline::default());
        sync(&mut sf, &kk(), &mut bf, &mut fresh, &FRESH, 2600).unwrap();
        let lf = read_list(&mut fresh).unwrap();
        assert_eq!(lf.by_identity(&PHOTON.0, &PHOTON.1).and_then(|k| k.source.clone()).as_deref(), Some("http://kists.fgtw.org/capsules/b2.vsf"));
        assert_eq!(missing_capsules(&lf, |c| *c == [0xA1; 32]), vec![[0xB2; 32]]);
        // Settled on every device.
        assert_eq!(sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2700).unwrap().wrote, 0);
        assert_eq!(sync(&mut sb, &kk(), &mut bb, &mut b, &OTHER, 2700).unwrap().wrote, 0);
    }

    /// The unstow sheet with "your answers" unticked (docs/KISTS.md "The unstow sheet"): the Pro unstows Photon and forgets its answers; once the unstow has reached the space they go from it, from the other device's kept answers, and from a fresh device; stowed again anywhere, it asks afresh.
    #[test]
    fn answers_forgotten_on_an_unstow_go_everywhere() {
        let mut a = arranged_pro();
        let (mut sa, mut ba) = (Space::new(), Baseline::default());
        sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2000).unwrap();
        let mut b = Vault::default();
        let (mut sb, mut bb) = (sa.clone(), Baseline::default());
        sync(&mut sb, &kk(), &mut bb, &mut b, &OTHER, 2100).unwrap();
        let mut la = read_list(&mut a).unwrap();
        assert!(la.remove(&PHOTON.0, &PHOTON.1).is_some());
        assert!(la.forget(&PHOTON.0, &PHOTON.1));
        a.set(Scope::Kists, ferros_kist::LIST, &la.build(2200).unwrap());
        // The unstow reaches the space, then the answers' removal (the kist no longer live there).
        sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2201).unwrap();
        sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2202).unwrap();
        let photon_answers = |s: &Space| s.live(&kinds::KIST_ANSWER.id(&kk())).filter(|e| e.id.first().and_then(k32) == Some(PHOTON.0)).count();
        assert_eq!(photon_answers(&sa), 0, "gone from the space");
        assert!(read_list(&mut a).unwrap().kept.is_empty(), "and not brought back into the Pro's list");
        sb.merge(hand_over(&sa));
        sync(&mut sb, &kk(), &mut bb, &mut b, &OTHER, 2300).unwrap();
        sync(&mut sb, &kk(), &mut bb, &mut b, &OTHER, 2301).unwrap();
        let lb = read_list(&mut b).unwrap();
        assert!(lb.by_identity(&PHOTON.0, &PHOTON.1).is_none());
        assert!(lb.kept.is_empty(), "the other device forgot them too");
        // Mahere's answers stand everywhere.
        assert!(!lb.by_identity(&MAHERE.0, &MAHERE.1).unwrap().unanswered());
        // A fresh device restored from the space knows none of Photon's.
        let mut fresh = Vault::default();
        let (mut sf, mut bf) = (hand_over(&sa), Baseline::default());
        sync(&mut sf, &kk(), &mut bf, &mut fresh, &FRESH, 2400).unwrap();
        assert!(read_list(&mut fresh).unwrap().kept.is_empty());
        // Stowed again on the other device: asked afresh.
        let mut lb = read_list(&mut b).unwrap();
        let p = lb.stow([0xB2; 32], PHOTON.0, PHOTON.1, &decl("Photon", &[(0, "to draw"), (7, "to reach your friends")]));
        // No answer came back with it: each asked want is unanswered, and is asked when it is used.
        assert!(lb.kists[p].wants.iter().filter(|w| w.asked()).all(|w| w.answer.is_none()));
        // Settled.
        assert_eq!(sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2500).unwrap().wrote, 0);
    }

    /// Whether a kist may ask again travels with the person (owner, 2026-12-11; docs/KISTS.md "Asking again"): never chosen, no fact and "it may" everywhere; switched off on the Pro, off on the other device and on a reset one, Mahere alone; switched on again on the other device, on at the Pro; each choice the later one, whichever device made it.
    #[test]
    fn the_ask_again_switch_travels() {
        let again_fact = |s: &Space, k: &([u8; 32], [u8; 32])| s.get(&kinds::KIST_MAY_ASK_AGAIN.id(&kk()), &kist_id(&k.0, &k.1)).filter(|e| !e.gone).and_then(|e| e.value.first().and_then(|v| v.as_u64()));
        let asks = |v: &mut Vault, k: &([u8; 32], [u8; 32])| read_list(v).unwrap().by_identity(&k.0, &k.1).unwrap().asks_again();
        let choose = |v: &mut Vault, k: &([u8; 32], [u8; 32]), on: bool, when: i64| {
            let mut l = read_list(v).unwrap();
            l.kists.iter_mut().find(|x| x.developer == k.0 && x.option == k.1).unwrap().again = Some((on, when));
            v.set(Scope::Kists, ferros_kist::LIST, &l.build(when).unwrap());
        };
        let mut a = arranged_pro();
        let (mut sa, mut ba) = (Space::new(), Baseline::default());
        sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2000).unwrap();
        // Never chosen: no fact at all, and it may.
        assert_eq!(again_fact(&sa, &MAHERE), None);
        assert!(asks(&mut a, &MAHERE));
        let mut b = Vault::default();
        let (mut sb, mut bb) = (hand_over(&sa), Baseline::default());
        sync(&mut sb, &kk(), &mut bb, &mut b, &OTHER, 2100).unwrap();
        assert!(asks(&mut b, &MAHERE));
        // The person stops Mahere's asking on the Pro.
        choose(&mut a, &MAHERE, false, 2200);
        assert!(sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2201).unwrap().space_changed);
        assert_eq!(again_fact(&sa, &MAHERE), Some(0));
        assert_eq!(again_fact(&sa, &PHOTON), None, "a switch per kist");
        // It reaches their other device, Mahere's alone, with nothing of Mahere's answers moved.
        sb.merge(hand_over(&sa));
        let o = sync(&mut sb, &kk(), &mut bb, &mut b, &OTHER, 2300).unwrap();
        assert_eq!(o.kinds, vec![kinds::KIST_MAY_ASK_AGAIN.what]);
        assert!(!asks(&mut b, &MAHERE));
        assert!(asks(&mut b, &PHOTON));
        assert_eq!(read_list(&mut b).unwrap().by_identity(&MAHERE.0, &MAHERE.1).unwrap().wants, read_list(&mut a).unwrap().by_identity(&MAHERE.0, &MAHERE.1).unwrap().wants);
        // And a device reset and attested again.
        let mut fresh = Vault::default();
        let (mut sf, mut bf) = (hand_over(&sa), Baseline::default());
        sync(&mut sf, &kk(), &mut bf, &mut fresh, &FRESH, 2400).unwrap();
        assert!(!asks(&mut fresh, &MAHERE));
        assert_eq!(read_list(&mut fresh).unwrap().by_identity(&MAHERE.0, &MAHERE.1).unwrap().again, read_list(&mut a).unwrap().by_identity(&MAHERE.0, &MAHERE.1).unwrap().again, "with when they chose");
        // Switched on again on the other device, its clock behind the Pro's: the later choice still wins, at the Pro too.
        choose(&mut b, &MAHERE, true, 2150);
        assert!(sync(&mut sb, &kk(), &mut bb, &mut b, &OTHER, 2500).unwrap().space_changed);
        sa.merge(hand_over(&sb));
        sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2600).unwrap();
        assert!(asks(&mut a, &MAHERE));
        assert_eq!(again_fact(&sa, &MAHERE), Some(1));
        // Settled on both.
        assert_eq!(sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2601).unwrap(), Outcome::default());
        sb.merge(hand_over(&sa));
        assert_eq!(sync(&mut sb, &kk(), &mut bb, &mut b, &OTHER, 2602).unwrap(), Outcome::default());
    }

    /// The switch goes as the kist's answers do at an unstow: kept with them and found by a stow again on any device; forgotten with them (the sheet's "your answers" unticked), gone from the space and from every device, and a stow again starts with the asking on and can be switched off anew.
    #[test]
    fn the_ask_again_switch_is_kept_or_forgotten_with_the_answers() {
        let fact = |s: &Space| s.get(&kinds::KIST_MAY_ASK_AGAIN.id(&kk()), &kist_id(&PHOTON.0, &PHOTON.1)).map(|e| e.gone);
        let photon = decl("Photon", &[(0, "to draw"), (7, "to reach your friends")]);
        let mut a = arranged_pro();
        let mut la = read_list(&mut a).unwrap();
        la.kists[1].again = Some((false, 1500));
        a.set(Scope::Kists, ferros_kist::LIST, &la.build(1500).unwrap());
        let (mut sa, mut ba) = (Space::new(), Baseline::default());
        sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2000).unwrap();
        let mut b = Vault::default();
        let (mut sb, mut bb) = (hand_over(&sa), Baseline::default());
        sync(&mut sb, &kk(), &mut bb, &mut b, &OTHER, 2100).unwrap();
        // Unstowed on the Pro, the answers kept: the switch is kept with them here, stays in the space, and is kept on the other device.
        let mut la = read_list(&mut a).unwrap();
        la.remove(&PHOTON.0, &PHOTON.1);
        a.set(Scope::Kists, ferros_kist::LIST, &la.build(2200).unwrap());
        sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2201).unwrap();
        sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2202).unwrap();
        assert_eq!(fact(&sa), Some(false));
        assert_eq!(read_list(&mut a).unwrap().kept[0].again, Some((false, 1500)));
        sb.merge(hand_over(&sa));
        sync(&mut sb, &kk(), &mut bb, &mut b, &OTHER, 2300).unwrap();
        sync(&mut sb, &kk(), &mut bb, &mut b, &OTHER, 2301).unwrap();
        let mut lb = read_list(&mut b).unwrap();
        assert!(lb.by_identity(&PHOTON.0, &PHOTON.1).is_none());
        // Stowed again there: still silent.
        let p = lb.stow([0xA2; 32], PHOTON.0, PHOTON.1, &photon);
        assert!(!lb.kists[p].asks_again());
        // Forgotten on the Pro with the answers: gone from the space and from the other device's kept.
        let mut la = read_list(&mut a).unwrap();
        assert!(la.forget(&PHOTON.0, &PHOTON.1));
        a.set(Scope::Kists, ferros_kist::LIST, &la.build(2400).unwrap());
        sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2401).unwrap();
        assert_eq!(fact(&sa), Some(true), "a removal in the space");
        sb.merge(hand_over(&sa));
        sync(&mut sb, &kk(), &mut bb, &mut b, &OTHER, 2500).unwrap();
        assert!(read_list(&mut b).unwrap().kept.is_empty());
        // Stowed again on the Pro: the asking is on; switched off anew, that choice is later than the removal and stands everywhere.
        let mut la = read_list(&mut a).unwrap();
        let p = la.stow([0xA2; 32], PHOTON.0, PHOTON.1, &photon);
        la.kists[p].stowed = 2600;
        assert!(la.kists[p].asks_again());
        la.kists[p].again = Some((false, 2601));
        a.set(Scope::Kists, ferros_kist::LIST, &la.build(2601).unwrap());
        sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2602).unwrap();
        sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2603).unwrap();
        assert_eq!(fact(&sa), Some(false));
        assert!(!read_list(&mut a).unwrap().by_identity(&PHOTON.0, &PHOTON.1).unwrap().asks_again());
        sb.merge(hand_over(&sa));
        sync(&mut sb, &kk(), &mut bb, &mut b, &OTHER, 2700).unwrap();
        sync(&mut sb, &kk(), &mut bb, &mut b, &OTHER, 2701).unwrap();
        assert!(!read_list(&mut b).unwrap().by_identity(&PHOTON.0, &PHOTON.1).unwrap().asks_again());
    }

    /// An unstow that keeps the answers (the sheet's default): a device that never had the kist learns its kept answers from the space, so a stow there asks nothing either.
    #[test]
    fn kept_answers_reach_a_fresh_device() {
        let mut a = arranged_pro();
        let (mut sa, mut ba) = (Space::new(), Baseline::default());
        sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2000).unwrap();
        let mut la = read_list(&mut a).unwrap();
        la.remove(&PHOTON.0, &PHOTON.1);
        a.set(Scope::Kists, ferros_kist::LIST, &la.build(2200).unwrap());
        sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2201).unwrap();
        sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2202).unwrap();
        assert_eq!(read_list(&mut a).unwrap().kept.len(), 1, "kept on the Pro, untouched by its own syncs");
        let mut fresh = Vault::default();
        let (mut sf, mut bf) = (hand_over(&sa), Baseline::default());
        sync(&mut sf, &kk(), &mut bf, &mut fresh, &FRESH, 2400).unwrap();
        let mut lf = read_list(&mut fresh).unwrap();
        assert_eq!(lf.kept.len(), 1, "kept on the fresh device too");
        let p = lf.stow([0xB2; 32], PHOTON.0, PHOTON.1, &decl("Photon", &[(0, "to draw"), (7, "to reach your friends")]));
        assert!(!lf.kists[p].unanswered());
        assert_eq!(sync(&mut sf, &kk(), &mut bf, &mut fresh, &FRESH, 2500).unwrap().wrote, 0);
    }

    /// Icons ahead of capsules (owner, 2026-12-12): the icon's content identity a device read from the capsule it holds travels with the kist's fact, so a fresh device knows which icon to ask the fleet for before it has the capsule; a device that only syncs changes nothing of it, and one that has not read it yet takes it from the space.
    #[test]
    fn a_kists_icon_identity_reaches_a_fresh_device() {
        let mut a = arranged_pro();
        let (mut sa, mut ba) = (Space::new(), Baseline::default());
        sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2000).unwrap();
        // A fresh device before any icon is known: its entries name none.
        let mut early = Vault::default();
        let (mut se, mut be) = (hand_over(&sa), Baseline::default());
        sync(&mut se, &kk(), &mut be, &mut early, &FRESH, 2050).unwrap();
        assert!(read_list(&mut early).unwrap().kists.iter().all(|k| k.icon.is_none()));
        // The Pro's stower reads Photon's icon from its capsule and writes its identity into the list.
        let hp = ferros_thing::icon(b"photon's icon section");
        let mut la = read_list(&mut a).unwrap();
        let p = la.kists.iter().position(|k| k.developer == PHOTON.0).unwrap();
        la.kists[p].icon = Some(hp);
        a.set(Scope::Kists, ferros_kist::LIST, &la.build(2100).unwrap());
        assert!(sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2101).unwrap().space_changed, "the identity goes out");
        let fact = sa.get(&kinds::KIST.id(&kk()), &kist_id(&PHOTON.0, &PHOTON.1)).unwrap();
        assert_eq!(icon_of_fact(&fact.value), Some(hp));
        // Settled: another pass writes nothing either way.
        let o = sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2102).unwrap();
        assert!(!o.space_changed && o.wrote == 0);
        // A device reset since: the list comes back naming the icon, Mahere's (never read) none.
        let mut fresh = Vault::default();
        let (mut sf, mut bf) = (hand_over(&sa), Baseline::default());
        sync(&mut sf, &kk(), &mut bf, &mut fresh, &FRESH, 2400).unwrap();
        let lf = read_list(&mut fresh).unwrap();
        assert_eq!(lf.by_identity(&PHOTON.0, &PHOTON.1).unwrap().icon, Some(hp));
        assert_eq!(lf.by_identity(&MAHERE.0, &MAHERE.1).unwrap().icon, None);
        let o = sync(&mut sf, &kk(), &mut bf, &mut fresh, &FRESH, 2401).unwrap();
        assert!(!o.space_changed && o.wrote == 0, "and it stays");
        // The device that synced before the icon was known takes it from the space, and sends nothing back over it.
        let mut se = hand_over(&sa);
        let o = sync(&mut se, &kk(), &mut be, &mut early, &FRESH, 2500).unwrap();
        assert!(!o.space_changed);
        assert_eq!(read_list(&mut early).unwrap().by_identity(&PHOTON.0, &PHOTON.1).unwrap().icon, Some(hp));
        assert_eq!(icon_of_fact(&se.get(&kinds::KIST.id(&kk()), &kist_id(&PHOTON.0, &PHOTON.1)).unwrap().value), Some(hp));
    }

    /// Trust on first stow follows the person: a developer pinned on one device is pinned on the others and on a reset one; an unstow keeps it; a device that pinned another bundle for that developer before it synced takes the space's, the first to reach it.
    #[test]
    fn a_pin_travels_and_the_first_one_stands() {
        let mut a = arranged_pro();
        let mut la = read_list(&mut a).unwrap();
        assert_eq!(la.trust(&MAHERE.0, &[0xC1; 32], Some("Mahere's developer"), 1500), ferros_kist::Trust::First);
        a.set(Scope::Kists, ferros_kist::LIST, &la.build(1500).unwrap());
        let (mut sa, mut ba) = (Space::new(), Baseline::default());
        sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2000).unwrap();
        // Another device pinned another bundle for the same key while apart (an attacker's capsule reached it first there).
        let mut b = Vault::default();
        let mut lb = Kists::default();
        lb.trust(&MAHERE.0, &[0xEE; 32], Some("someone"), 1900);
        b.set(Scope::Kists, ferros_kist::LIST, &lb.build(1900).unwrap());
        let (mut sb, mut bb) = (hand_over(&sa), Baseline::default());
        sync(&mut sb, &kk(), &mut bb, &mut b, &OTHER, 2100).unwrap();
        let lb = read_list(&mut b).unwrap();
        assert_eq!(lb.pin_of(&MAHERE.0).map(|p| p.bundle), Some([0xC1; 32]), "the space's pin stands");
        assert_eq!(lb.pin_of(&MAHERE.0).and_then(|p| p.name.clone()).as_deref(), Some("Mahere's developer"));
        // Unstowed on the Pro: the pin stays there, in the space and on the other device.
        let mut la = read_list(&mut a).unwrap();
        la.remove(&MAHERE.0, &MAHERE.1);
        a.set(Scope::Kists, ferros_kist::LIST, &la.build(2200).unwrap());
        sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2201).unwrap();
        assert!(read_list(&mut a).unwrap().pin_of(&MAHERE.0).is_some());
        sb.merge(hand_over(&sa));
        sync(&mut sb, &kk(), &mut bb, &mut b, &OTHER, 2300).unwrap();
        assert_eq!(read_list(&mut b).unwrap().pin_of(&MAHERE.0).map(|p| p.bundle), Some([0xC1; 32]));
        // A reset device comes back with it.
        let mut fresh = Vault::default();
        let (mut sf, mut bf) = (hand_over(&sa), Baseline::default());
        sync(&mut sf, &kk(), &mut bf, &mut fresh, &FRESH, 2400).unwrap();
        assert_eq!(read_list(&mut fresh).unwrap().pin_of(&MAHERE.0).map(|p| p.bundle), Some([0xC1; 32]));
        // Settled.
        assert_eq!(sync(&mut sf, &kk(), &mut bf, &mut fresh, &FRESH, 2500).unwrap().wrote, 0);
        assert_eq!(sync(&mut sb, &kk(), &mut bb, &mut b, &OTHER, 2500).unwrap().wrote, 0);
    }

    /// A vault that will not read (nobody present) syncs nothing and removes nothing.
    #[test]
    fn a_locked_vault_is_never_taken_for_an_empty_one() {
        let mut a = arranged_pro();
        let (mut sa, mut ba) = (Space::new(), Baseline::default());
        sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2000).unwrap();
        let digest = sa.digest();
        a.locked = true;
        assert!(sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2100).is_err());
        assert_eq!(sa.digest(), digest);
        assert!(sa.entries().iter().all(|e| !e.gone));
    }

    /// A cut label names the map's entry (the documents' own round trips are ferros_kept's tests).
    #[test]
    fn a_cut_label_names_the_maps_entry() {
        assert_eq!(place_key("a very long kist name that goes on"), b"place.a_very_long_kist_name_that".to_vec());
    }

    /// A place or the view as the map kept it before its documents (payloads/map `save_place`, `save_view`): zigzag EWE integers, built here exactly so.
    fn old_ewe(signed: &[(i64, bool)]) -> Vec<u8> {
        let mut b = [0u8; 64];
        let mut n = 0;
        for &(v, zigged) in signed {
            n += ferros_ledger::ewe::encode_u64(&mut b[n..], if zigged { ((v << 1) ^ (v >> 63)) as u64 } else { v as u64 });
        }
        b[..n].to_vec()
    }

    fn old_place(p: &[i64; 5]) -> Vec<u8> {
        old_ewe(&[(p[0], true), (p[1], true), (p[2], false), (p[3], true), (p[4], true)])
    }

    fn old_view(v: &[i64; 4]) -> Vec<u8> {
        old_ewe(&[(v[0], true), (v[1], true), (v[2], true), (v[3], true)])
    }

    /// The Pro's arrangement as an old build kept it: the same places and view as `arranged_pro`, each in its old form.
    fn arranged_pro_old() -> Vault {
        let mut v = arranged_pro();
        let keys: Vec<Vec<u8>> = v.map.keys().cloned().collect();
        for k in keys {
            let old = if k == b"view" { old_view(&read_view(&v.map[&k]).unwrap()) } else { old_place(&read_place(&v.map[&k]).unwrap()) };
            v.map.insert(k, old);
        }
        v
    }

    /// A device whose copy is still in the old forms (its conversion failed, or it skipped the converting build): every place and the view are kept out of the sync, nothing reads as removed, nothing is written over them, and the space does not change.
    #[test]
    fn an_old_copy_is_kept_out_and_nothing_is_removed() {
        let mut a = arranged_pro();
        let (mut sa, mut ba) = (Space::new(), Baseline::default());
        sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2000).unwrap();
        let digest = sa.digest();
        let mut old = arranged_pro_old();
        let held = old.map.clone();
        assert!(held.values().all(|v| read_place(v).is_none() && read_view(v).is_none()), "the old forms are not documents");
        let o = sync(&mut sa, &kk(), &mut ba, &mut old, &PRO, 2100).unwrap();
        // The places do not migrate to a deck (an old value is no place document): all of them out as one, and the view.
        assert_eq!(o.kept_out.iter().map(|k| k.key.clone()).collect::<Vec<_>>(), vec![deck::KEY.to_vec(), b"view".to_vec()]);
        assert!(!o.space_changed && o.wrote == 0);
        assert_eq!(sa.digest(), digest);
        assert!(sa.entries().iter().all(|e| !e.gone));
        assert_eq!(old.map, held, "nothing written over them");
    }

    /// A copy present but not a document this build reads (here a value no build wrote) is kept out of the sync: never read as the person removing it, never written over from the space, said in the outcome; the rest syncs as ever. Once it is a document again it is read.
    /// The places are one deck document, so one that does not read keeps every place out, and the view, a value of its own, apart.
    #[test]
    fn a_copy_that_is_not_a_document_is_kept_out_never_removed() {
        let mut a = arranged_pro();
        let (mut sa, mut ba) = (Space::new(), Baseline::default());
        sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2000).unwrap();
        let mahere = place_id(&FLEET, &Circle::Kist(MAHERE.0, MAHERE.1));
        let (was, view_was) = (sa.get(&kinds::DECK_PLACE.id(&kk()), &mahere).unwrap().clone(), sa.get(&kinds::DECK_VIEW.id(&kk()), &view_id(&FLEET)).unwrap().clone());
        map_runs(&mut a);
        let deck_was = a.map[deck::KEY].clone();
        a.map.insert(deck::KEY.to_vec(), b"not a deck".to_vec());
        a.set(Scope::Map, b"view", &[1, 2, 3]);
        // The person answers something here at the same time: that still goes out.
        let mut l = read_list(&mut a).unwrap();
        l.kists[0].wants[0].answer = Some((false, 2050));
        a.set(Scope::Kists, ferros_kist::LIST, &l.build(2050).unwrap());
        let o = sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2100).unwrap();
        assert_eq!(o.kept_out.iter().map(|k| k.key.clone()).collect::<Vec<_>>(), vec![deck::KEY.to_vec(), b"view".to_vec()]);
        assert!(o.space_changed, "the answer went out");
        assert_eq!(sa.get(&kinds::DECK_PLACE.id(&kk()), &mahere), Some(&was), "Mahere's place stands in the space");
        assert_eq!(sa.get(&kinds::DECK_VIEW.id(&kk()), &view_id(&FLEET)), Some(&view_was), "and the view");
        // A sibling moves Mahere: the space's newer value is not written over what this copy holds.
        sa.put(kinds::DECK_PLACE.entry(&kk(), mahere.clone(), ints(&[7, 8, 90, ONE, 0]), 3000, OTHER, false));
        let o = sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 3100).unwrap();
        assert_eq!(o.kept_out.len(), 2);
        assert_eq!(a.map[deck::KEY], b"not a deck".to_vec());
        // Readable again: read, and the space's newer place is taken.
        a.map.insert(deck::KEY.to_vec(), deck_was);
        a.set(Scope::Map, b"view", &encode_view(&[12 << 8, -3 << 8, 11585, 11585]));
        let o = sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 3200).unwrap();
        assert!(o.kept_out.is_empty());
        assert_eq!(place_at(&mut a, kc(MAHERE)), Some([7, 8, 90, ONE, 0]));
        assert!(sa.entries().iter().all(|e| !e.gone));
    }

    /// The map is the deck document's one writer (owner, 2026-11-20; every sync here runs on a vault that refuses the sync a write to it): a move from the fleet waits in the synced copy, reads as the device's own until the map takes it (never pushed back as the map's older place), and goes from the copy once taken. A move the person makes while one waits wins and goes out.
    #[test]
    fn the_map_is_the_decks_one_writer() {
        let mut a = arranged_pro();
        let (mut sa, mut ba) = (Space::new(), Baseline::default());
        sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2000).unwrap();
        map_runs(&mut a);
        let (mut sb, mut bb, mut b) = (hand_over(&sa), Baseline::default(), Vault::default());
        sync(&mut sb, &kk(), &mut bb, &mut b, &OTHER, 2100).unwrap();
        // The other device moves Mahere; the Pro syncs it in.
        put_place(&mut b, kc(MAHERE), Some([5 << 8, 6 << 8, 170, ONE, 0]));
        assert!(sync(&mut sb, &kk(), &mut bb, &mut b, &OTHER, 2200).unwrap().space_changed);
        sa.merge(hand_over(&sb));
        let deck_was = a.map[deck::KEY].clone();
        sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2300).unwrap();
        assert_eq!(a.map[deck::KEY], deck_was, "the sync left the map's deck alone");
        assert!(a.map.contains_key(deck::SYNCED), "the move waits for the map");
        // Before the map takes it, a sync reads it as the device's: nothing goes back out.
        assert_eq!(sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2400).unwrap(), Outcome::default());
        // The map takes it; the next sync drops it from the copy.
        assert_eq!(place_at(&mut a, kc(MAHERE)), Some([5 << 8, 6 << 8, 170, ONE, 0]));
        sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2500).unwrap();
        assert!(!a.map.contains_key(deck::SYNCED));
        // A move from the fleet waiting while the person moves the same circle here: the person's goes out and stays.
        put_place(&mut b, kc(MAHERE), Some([1 << 8, 1 << 8, 160, ONE, 0]));
        sync(&mut sb, &kk(), &mut bb, &mut b, &OTHER, 2600).unwrap();
        sa.merge(hand_over(&sb));
        sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2700).unwrap();
        put_place(&mut a, kc(MAHERE), Some([9 << 8, 9 << 8, 150, ONE, 0]));
        assert!(sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2800).unwrap().space_changed);
        assert!(!a.map.contains_key(deck::SYNCED));
        assert_eq!(place_at(&mut a, kc(MAHERE)), Some([9 << 8, 9 << 8, 150, ONE, 0]));
        sb.merge(hand_over(&sa));
        sync(&mut sb, &kk(), &mut bb, &mut b, &OTHER, 2900).unwrap();
        assert_eq!(place_at(&mut b, kc(MAHERE)), Some([9 << 8, 9 << 8, 150, ONE, 0]));
    }

    /// The places kept the old way (`map.place.<label>`) become the deck document at the first sync, the old values dropped; a kist renamed afterwards keeps its place, and the other device sees the same deck.
    #[test]
    fn the_old_places_become_the_deck_once() {
        let mut a = arranged_pro();
        assert!(a.map.keys().any(|k| k.starts_with(b"place.")));
        let (mut sa, mut ba) = (Space::new(), Baseline::default());
        sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2000).unwrap();
        assert!(a.map.keys().any(|k| k.starts_with(b"place.")), "the sync only reads the old values: the map is the deck's one writer");
        assert!(!a.map.contains_key(deck::KEY));
        map_runs(&mut a);
        assert!(!a.map.keys().any(|k| k.starts_with(b"place.")), "the map migrated them, the old values dropped");
        assert!(sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2050).unwrap() == Outcome::default(), "the migration is no change to the space");
        assert_eq!(place_at(&mut a, CircleId::Settings), Some([-5 << 8, 7 << 8, 300, 0, ONE]));
        assert_eq!(place_at(&mut a, kc(MAHERE)), Some([900 << 8, -40 << 8, 180, -ONE, 0]));
        assert_eq!(place_at(&mut a, kc(PHOTON)), Some([-700 << 8, 650 << 8, 220, 11585, -11585]));
        assert_eq!(seen(&mut a).1, said(&arranged_pro().map).into_iter().map(|(k, v)| (if k == place_key("Mahere") { ferros_thing::kist(&MAHERE.0, &MAHERE.1).as_bytes().to_vec() } else if k == place_key("Photon") { ferros_thing::kist(&PHOTON.0, &PHOTON.1).as_bytes().to_vec() } else if k == place_key("settings") { b"settings".to_vec() } else { k }, v)).collect(), "every place and the view as they were");
        // Renamed on another device: the place stays with the kist.
        let (mut sb, mut bb, mut b) = (hand_over(&sa), Baseline::default(), Vault::default());
        sync(&mut sb, &kk(), &mut bb, &mut b, &OTHER, 2100).unwrap();
        let mut l = read_list(&mut b).unwrap();
        l.kists[0].name = String::from("Mahere Maps");
        b.set(Scope::Kists, ferros_kist::LIST, &l.build(2150).unwrap());
        assert!(sync(&mut sb, &kk(), &mut bb, &mut b, &OTHER, 2150).unwrap().space_changed);
        sa.merge(hand_over(&sb));
        sync(&mut sa, &kk(), &mut ba, &mut a, &PRO, 2200).unwrap();
        assert_eq!(read_list(&mut a).unwrap().kists[0].name, "Mahere Maps");
        assert_eq!(place_at(&mut a, kc(MAHERE)), Some([900 << 8, -40 << 8, 180, -ONE, 0]));
        assert_eq!(seen(&mut a).1, seen(&mut b).1);
    }

    /// The person's zone: none until chosen; chosen on one device, it crosses the fleet sealed; the later choice wins even from a device whose clock runs behind; the device's own copy is never touched by the sync (identity to device only, by the identity service).
    #[test]
    fn the_persons_zone_follows_them() {
        let mut sa = Space::new();
        assert_eq!(zone(&sa, &kk()), None);
        assert!(set_zone(&mut sa, &kk(), &PRO, false, "Pacific/Auckland", 2000));
        assert!(!set_zone(&mut sa, &kk(), &PRO, false, "Pacific/Auckland", 2001), "the same choice changes nothing");
        let mut sb = hand_over(&sa);
        assert_eq!(zone(&sb, &kk()), Some((false, String::from("Pacific/Auckland"))));
        // The other device's clock is behind: its choice is stamped past the last write all the same.
        assert!(set_zone(&mut sb, &kk(), &OTHER, true, "", 1500));
        sa.merge(hand_over(&sb));
        assert_eq!(zone(&sa, &kk()), Some((true, String::new())));
        // A sync of the device's copy neither reads nor writes the zone.
        let mut v = arranged_pro();
        let mut b = Baseline::default();
        let o = sync(&mut sa, &kk(), &mut b, &mut v, &PRO, 3000).unwrap();
        assert!(!o.kinds.contains(&kinds::TIME_ZONE.what));
        assert_eq!(zone(&sa, &kk()), Some((true, String::new())));
    }

    /// The person's language, as the zone: none until chosen; chosen on one device, it crosses the fleet sealed as a vsf `wl`; the later choice wins even from a device whose clock runs behind; a code that is not three letters is refused; the device's own copy is never touched by the sync.
    #[test]
    fn the_persons_language_follows_them() {
        let mut sa = Space::new();
        assert_eq!(language(&sa, &kk()), None);
        assert!(set_language(&mut sa, &kk(), &PRO, *b"mri", 2000));
        assert!(!set_language(&mut sa, &kk(), &PRO, *b"mri", 2001), "the same choice changes nothing");
        assert!(!set_language(&mut sa, &kk(), &PRO, *b"MRI", 2002), "not a code");
        let mut sb = hand_over(&sa);
        assert_eq!(language(&sb, &kk()), Some(*b"mri"));
        assert!(set_language(&mut sb, &kk(), &OTHER, *b"spa", 1500));
        sa.merge(hand_over(&sb));
        assert_eq!(language(&sa, &kk()), Some(*b"spa"));
        let mut v = arranged_pro();
        let mut b = Baseline::default();
        let o = sync(&mut sa, &kk(), &mut b, &mut v, &PRO, 3000).unwrap();
        assert!(!o.kinds.contains(&kinds::LANGUAGE.what));
        assert_eq!(language(&sa, &kk()), Some(*b"spa"));
    }

    /// The person's number base, as the language: none until chosen; chosen on one device, it crosses the fleet sealed; the later choice wins even from a device whose clock runs behind; a code tatau does not know is refused; the device's own copy is never touched by the sync.
    #[test]
    fn the_persons_base_follows_them() {
        let mut sa = Space::new();
        assert_eq!(base(&sa, &kk()), None);
        assert!(set_base(&mut sa, &kk(), &PRO, 10, 2000));
        assert!(!set_base(&mut sa, &kk(), &PRO, 10, 2001), "the same choice changes nothing");
        assert!(!set_base(&mut sa, &kk(), &PRO, 8, 2002), "not a base");
        let mut sb = hand_over(&sa);
        assert_eq!(base(&sb, &kk()), Some(10));
        assert!(set_base(&mut sb, &kk(), &OTHER, 16, 1500));
        sa.merge(hand_over(&sb));
        assert_eq!(base(&sa, &kk()), Some(16));
        let mut v = arranged_pro();
        let mut b = Baseline::default();
        let o = sync(&mut sa, &kk(), &mut b, &mut v, &PRO, 3000).unwrap();
        assert!(!o.kinds.contains(&kinds::NUMBER_BASE.what));
        assert_eq!(base(&sa, &kk()), Some(16));
    }

    /// Do not disturb, as the language: never switched until it is; switched on one device, it crosses the fleet sealed; the later switch wins even from a device whose clock runs behind; the device's own copy is never touched by the sync.
    #[test]
    fn do_not_disturb_follows_the_person() {
        let mut sa = Space::new();
        assert_eq!(dnd(&sa, &kk()), None);
        assert!(set_dnd(&mut sa, &kk(), &PRO, true, 2000));
        assert!(!set_dnd(&mut sa, &kk(), &PRO, true, 2001), "the same switch changes nothing");
        let mut sb = hand_over(&sa);
        assert_eq!(dnd(&sb, &kk()), Some(true));
        assert!(set_dnd(&mut sb, &kk(), &OTHER, false, 1500));
        sa.merge(hand_over(&sb));
        assert_eq!(dnd(&sa, &kk()), Some(false));
        let mut v = arranged_pro();
        let mut b = Baseline::default();
        let o = sync(&mut sa, &kk(), &mut b, &mut v, &PRO, 3000).unwrap();
        assert!(!o.kinds.contains(&kinds::DO_NOT_DISTURB.what));
        assert_eq!(dnd(&sa, &kk()), Some(false));
    }

    fn ana() -> Person {
        Person { handle_proof: [0xA0; 32], identity: [0xA1; 32], genesis: [0xA2; 32], members: vec![[0xA3; 32]], name: String::from("Ana") }
    }

    fn ben() -> Person {
        Person { handle_proof: [0xB0; 32], identity: [0xB1; 32], genesis: [0xB2; 32], members: vec![[0xB3; 32], [0xB4; 32]], name: String::new() }
    }

    /// The person's people follow them: added on one device, they cross the fleet sealed with every field; a name changed later wins; a removal sticks against an older copy; the sync with the device's own copy never touches them.
    #[test]
    fn the_persons_people_follow_them() {
        let mut sa = Space::new();
        assert!(people(&sa, &kk()).is_empty());
        assert!(put_person(&mut sa, &kk(), &PRO, &ana(), 2000));
        assert!(!put_person(&mut sa, &kk(), &PRO, &ana(), 2001), "the same person changes nothing");
        assert!(put_person(&mut sa, &kk(), &PRO, &ben(), 2002));
        let mut sb = hand_over(&sa);
        assert_eq!(people(&sb, &kk()), vec![ana(), ben()]);
        assert_eq!(person(&sb, &kk(), &[0xA0; 32]), Some(ana()));
        // Renamed on the other device, whose clock runs behind: still the person's latest act.
        let renamed = Person { name: String::from("Ana M"), ..ana() };
        assert!(put_person(&mut sb, &kk(), &OTHER, &renamed, 1000));
        sa.merge(hand_over(&sb));
        assert_eq!(person(&sa, &kk(), &[0xA0; 32]).map(|p| p.name), Some(String::from("Ana M")));
        // Removed on one device: gone everywhere, and an older copy merged in later does not bring them back.
        let old = hand_over(&sa);
        assert!(drop_person(&mut sa, &kk(), &PRO, &[0xB0; 32], 3000));
        assert!(!drop_person(&mut sa, &kk(), &PRO, &[0xB0; 32], 3001));
        sa.merge(old);
        assert_eq!(people(&sa, &kk()), vec![renamed]);
        let mut v = arranged_pro();
        let mut b = Baseline::default();
        let o = sync(&mut sa, &kk(), &mut b, &mut v, &PRO, 4000).unwrap();
        assert!(!o.kinds.contains(&kinds::PERSON.what));
    }

    /// A kist's people: all until the person chooses; chosen, only those picked and still the person's; the choice crosses the fleet; a removed person leaves every kist's list.
    #[test]
    fn a_kists_people_are_all_or_the_chosen() {
        let mut s = Space::new();
        put_person(&mut s, &kk(), &PRO, &ana(), 2000);
        put_person(&mut s, &kk(), &PRO, &ben(), 2001);
        let (d, o) = PHOTON;
        assert!(people_all(&s, &kk(), &d, &o));
        assert_eq!(people_for(&s, &kk(), &d, &o), vec![ana(), ben()]);
        assert!(set_people_all(&mut s, &kk(), &PRO, &d, &o, false, 2002));
        assert!(!set_people_all(&mut s, &kk(), &PRO, &d, &o, false, 2003));
        assert!(people_for(&s, &kk(), &d, &o).is_empty(), "chosen with nobody picked is nobody");
        assert!(set_chosen(&mut s, &kk(), &PRO, &d, &o, &[0xB0; 32], true, 2004));
        assert!(!set_chosen(&mut s, &kk(), &PRO, &d, &o, &[0xB0; 32], true, 2005));
        let mut t = hand_over(&s);
        assert_eq!(people_for(&t, &kk(), &d, &o), vec![ben()]);
        // Another kist knows nothing of this choice: all, its own default.
        assert_eq!(people_for(&t, &kk(), &MAHERE.0, &MAHERE.1), vec![ana(), ben()]);
        assert!(set_chosen(&mut t, &kk(), &OTHER, &d, &o, &[0xB0; 32], false, 2006));
        s.merge(hand_over(&t));
        assert!(people_for(&s, &kk(), &d, &o).is_empty());
        set_chosen(&mut s, &kk(), &PRO, &d, &o, &[0xA0; 32], true, 2007);
        drop_person(&mut s, &kk(), &PRO, &[0xA0; 32], 2008);
        assert!(people_for(&s, &kk(), &d, &o).is_empty(), "a removed person leaves the chosen list too");
        assert_eq!(chosen(&s, &kk(), &d, &o), vec![[0xA0; 32]], "the pick itself stays, harmless, until unpicked");
    }
}

/// The end test on the host with a real device's data: `FERROS_SPACE_DUMP=<dir> cargo test -p ferros_space -- --ignored --nocapture`, the directory holding what `ferros-bridge store get` read off the device (`kists.list`, `map.place.<label>` for settings and each kist, `map.view`). The device's copy goes into a space, sealed and opened as it crosses the fleet, and an empty vault (a reset device) is brought back from it; the two copies must match byte for byte. Reads the device's files only; writes nothing to it.
#[cfg(test)]
mod device_dump {
    extern crate std;
    use super::*;
    use std::collections::BTreeMap;

    struct Files(BTreeMap<(u8, Vec<u8>), Vec<u8>>);

    impl Store for Files {
        fn get(&mut self, s: Scope, key: &[u8]) -> Result<Option<Vec<u8>>, ()> {
            Ok(self.0.get(&(s as u8, key.to_vec())).cloned())
        }
        fn set(&mut self, s: Scope, key: &[u8], value: &[u8]) -> bool {
            self.0.insert((s as u8, key.to_vec()), value.to_vec());
            true
        }
        fn remove(&mut self, s: Scope, key: &[u8]) -> bool {
            self.0.remove(&(s as u8, key.to_vec()));
            true
        }
    }

    #[test]
    #[ignore]
    fn a_devices_own_copy_comes_back_from_its_space() {
        let Ok(dir) = std::env::var("FERROS_SPACE_DUMP") else { return };
        let mut device = Files(BTreeMap::new());
        for e in std::fs::read_dir(&dir).unwrap() {
            let e = e.unwrap();
            let name = e.file_name().into_string().unwrap();
            let bytes = std::fs::read(e.path()).unwrap();
            let (scope, key) = match name.split_once('.') {
                Some(("kists", k)) => (Scope::Kists, k),
                Some(("map", k)) => (Scope::Map, k),
                _ => continue,
            };
            device.set(scope, key.as_bytes(), &bytes);
        }
        let me = [0x11; 32];
        let (mut space, mut base) = (Space::new(), Baseline::default());
        let (hp, key) = ([0x77; 32], [0x88; 32]);
        let kk = kind_key(&key);
        let o = sync(&mut space, &kk, &mut base, &mut device, &me, 1 << 40).unwrap();
        let list = read_list(&mut device).unwrap();
        std::println!("the device's copy: {} kist(s) ({}), {} fact(s) in its space, {} place(s) and the view", list.kists.len(), list.kists.iter().map(|k| k.name.as_str()).collect::<Vec<_>>().join(", "), space.entries().len(), device.0.keys().filter(|k| k.1.starts_with(b"place.")).count());
        assert!(o.space_changed && o.wrote == 0);
        let doc = space.to_doc(1 << 40).unwrap();
        let sealed = fgtw::space::seal(&doc, &hp, &key).unwrap();
        std::println!("sealed: {} bytes of document, {} sealed", doc.len(), sealed.wrap.len());
        let mut fresh = Files(BTreeMap::new());
        let (mut sf, mut bf) = (Space::from_doc(&fgtw::space::open(&sealed, &hp, &key).unwrap()).unwrap(), Baseline::default());
        let o = sync(&mut sf, &kk, &mut bf, &mut fresh, &[0x22; 32], (1 << 40) + 1).unwrap();
        std::println!("the reset device: {} write(s)", o.wrote);
        assert_eq!(read_list(&mut fresh).unwrap(), list, "the same kists, answers and defaults");
        for (k, v) in device.0.iter().filter(|(k, _)| k.0 == Scope::Map as u8) {
            let label = std::string::String::from_utf8_lossy(&k.1);
            match fresh.0.get(k) {
                Some(w) if ferros_kept::map::read_place(w).is_some() && ferros_kept::map::read_place(w) == ferros_kept::map::read_place(v) || k.1 == b"view" && ferros_kept::map::read_view(w) == ferros_kept::map::read_view(v) => std::println!("  {label}: the same"),
                other => panic!("{label}: {:?} on the device, {:?} restored", v, other),
            }
        }
    }
}
