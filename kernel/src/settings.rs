//! The device's settings (SETTINGS.md) as one spec VSF document in the vault, under the key `device`: a section `device` with a typed field per setting, stamped with its Eagle time and a provenance hash. It replaced the raw one-byte `device.*` keys on 2026-10-27 (owner: "All device settings should be proper spec VSF for aid in vault storage").
//!
//! The kernel loads the document right after the vault opens and puts each value into every process's preferences block; a change (SYS_SET_PREF from a process holding Settings, `diag pref`, or a `device` document stored from the bridge) writes the whole document again. A field that is absent, or out of range, keeps its default. The language is kept as a language (vsf `wl`, its ISO 639-3 code), this device's and the identity's, with the switch that says which rules (lang.rs), as the zone is.
use alloc::vec::Vec;
use vsf::schema::{SectionBuilder, SectionSchema, TypeConstraint};
use vsf::VsfType;

use crate::process::{PREF_BRIGHTNESS, PREF_DITHER, PREF_DND, PREF_EDGES, PREF_FILTER, PREF_LABELS, PREF_LAYOUT, PREF_PLACE, PREF_PROX_WAKE, PREF_RADIOS_BEFORE, PREF_RADIOS_OFF, PREF_SCALE, PREF_SCOPE, PREF_SOUND, PREF_THEME, PREF_TORCH_DUTY, PREF_TORCH_LEVEL, PREF_TORCH_STROBE, PREF_TORCH_TIMEOUT, PREF_UNLOCK_AT_BOOT, PREF_VOLUME, PREF_HELM, PREF_WHITE};

/// The vault key and the section name.
pub const KEY: &str = "device";
const SECTION: &str = "device";

/// Each kept preference: its field name and its index in the preferences block. The screen's on/off (preference 2) is not kept: it is the power key's, every boot starts lit. Do not disturb is the identity's as its service last wrote it (`dnd_identity`, as `language_identity`), never read back into the identity.
/// The number base is not among them: preference 0 is the base in effect, and the document keeps this device's own and the identity's (`BASE`, base.rs).
pub const FIELDS: [(&str, usize); 23] = [
    ("labels", PREF_LABELS),
    ("brightness", PREF_BRIGHTNESS),
    ("white", PREF_WHITE),
    ("dither", PREF_DITHER),
    ("circle_edges", PREF_EDGES),
    ("circle_filter", PREF_FILTER),
    ("theme", PREF_THEME),
    ("prox_wake", PREF_PROX_WAKE),
    ("scope", PREF_SCOPE),
    ("layout", PREF_LAYOUT),
    ("unlock_at_boot", PREF_UNLOCK_AT_BOOT),
    ("scale", PREF_SCALE),
    ("radios_off", PREF_RADIOS_OFF),
    ("radios_before", PREF_RADIOS_BEFORE),
    ("sound", PREF_SOUND),
    ("dnd_identity", PREF_DND),
    ("torch_level", PREF_TORCH_LEVEL),
    ("torch_strobe", PREF_TORCH_STROBE),
    ("torch_duty", PREF_TORCH_DUTY),
    ("torch_timeout", PREF_TORCH_TIMEOUT),
    ("volume", PREF_VOLUME),
    ("helm", PREF_HELM),
    ("place_depth", PREF_PLACE),
];
/// The number base (base.rs; 2026-11-22, as the language): this device's own (`base`, tatau's code; absent, DMS), whether the device follows the identity's (`base_follow`, 1 the default), and the identity's as its service last wrote it (`base_identity`; absent, none). Until 2026-11-22 `base` was preference 0 itself, the only choice there was, so a document from before reads as this device's own, followed by default.
const BASE: &str = "base";
const BASE_FOLLOW: &str = "base_follow";
const BASE_IDENTITY: &str = "base_identity";
/// The time zone: seconds east of UTC.
const TZ: &str = "tz";
/// The "require attest" guards (owner, 2026-11-24: "for any debatable settings you could add a toggle that requires attest"; ahau_core::approve::guard; docs/AUTH.md "Require attest"): a bit each, kept as `guards`, absent none.
/// While a guard is on its setting changes only by an approve on the attest screen (process.rs SYS_UNLOCK op 16); on is a plain write (op 19), off an approve.
const GUARDS_FIELD: &str = "guards";
/// The guards in effect: set from the document at boot, by SYS_UNLOCK op 19 (on) and by an approved GUARD_OFF (off).
pub static GUARDS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
/// Device remote control (docs/FLEET-SESSION.md "Device remote control, the switch"; the owner, 2026-12-08: "If I'm attested, it should be able to control my entire fleet, hence why it's off by default for a new device."; which side it gates: "Gate both."; turned on "behind approve."; and the owner as relayed by the Photon session, 2026-12-08: "attest gated both ways", and of the name, "I'd put both under the same setting... terminal access and bridge-device access are becoming the same blob"): whether this device answers a fleet session from the person's other attested devices. Kept as `remote_control`, 1 on, absent off.
/// Kept here and in the kernel alone, as the guards are, never in the preferences block: both blocks are full (process.rs `PREF_WHITE` took the last byte on 2026-12-04), so it has no preference index, and SYS_SET_PREF cannot reach it at all.
const REMOTE_CONTROL_FIELD: &str = "remote_control";
/// The switch in effect: set from the document at boot and by an approved REMOTE_CONTROL_ON (process.rs `approve_settle`); cleared by an approved REMOTE_CONTROL_OFF, and by the kernel itself when the device is newly bound to an identity or its device-only secret is renewed (process.rs `remote_control_off`), so a new person's device starts with it off.
/// Nothing of the identity's writes it: it is this device's own, in the device document alone.
pub static REMOTE_CONTROL: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
/// The zone (owner, 2026-11-10: "Proper zone too"; zone.rs): this device's own choice, its IANA id by hand (`zone`; none: `tz` is the offset) and whether it is automatic (`zone_auto`, 1 the default); whether the device follows the identity's (`zone_follow`, 1 the default); the identity's as its service last wrote it (`zone_identity_auto` present once it has, `zone_identity` its id); the zone last found here and what found it (`zone_found`, `zone_found_by`: 1 the network, 2 a position).
const ZONE: &str = "zone";
const ZONE_AUTO: &str = "zone_auto";
/// Whether the clock follows its witnesses (rtc.rs `SYNC`; owner, 2026-12-13: "time can be set as much as you want as long as the user has it set to sync"): 1 or absent, on; 0, the time is the person's and no check moves it.
const CLOCK_SYNC: &str = "clock_sync";
/// The clock's last agreement of two or more families (rtc.rs `Sync`): when, Eagle time, and by which, a bit a source. Absent until one has stood.
const CLOCK_AGREED: &str = "clock_agreed";
const CLOCK_AGREED_BY: &str = "clock_agreed_by";
const ZONE_FOLLOW: &str = "zone_follow";
const ZONE_IDENTITY: &str = "zone_identity";
const ZONE_IDENTITY_AUTO: &str = "zone_identity_auto";
const ZONE_FOUND: &str = "zone_found";
const ZONE_FOUND_BY: &str = "zone_found_by";
/// The language (lang.rs): this device's own (`language`, a vsf `wl`: its ISO 639-3 code, no script or region; absent, none: English), whether the device follows the identity's (`language_follow`, 1 the default), and the identity's as its service last wrote it (`language_identity`; absent, none).
const LANGUAGE: &str = "language";
const LANGUAGE_FOLLOW: &str = "language_follow";
const LANGUAGE_IDENTITY: &str = "language_identity";

/// A packed code (lang.rs) as the document keeps it, or none for 0.
fn language_of(code: u16) -> Option<vsf::Language> {
    if code == 0 {
        return None;
    }
    // The letters base 26, as vsf packs them (lang.rs keeps only codes below 26³, so each is a letter).
    let l = [b'a' + (code / 676) as u8, b'a' + (code / 26 % 26) as u8, b'a' + (code % 26) as u8];
    Some(vsf::Language::new(l))
}

/// The knobs kept as device settings (docs/RADIO-CONTROLS.md): field name, link (the control blocks' order: 0 cellular, 1 WiFi, …, 7 the battery, 8 the network), slot. Value knobs only: actions are counters and are never kept.
/// `charge_cv` is the battery's charge voltage cap in mV (docs/CHARGING.md, owner 2026-11-24): this device's battery, so a device setting, never the identity's.
/// The sound's (2026-11-29, docs/AUDIO.md "The level tree"; ferros_sys control `SOUND`): each class's level under the volume (media, alert, voice, alarm, sixteenths of an octave), the classes that play in silent and in do not disturb, where media and a call's voice play, and whether an alert follows the music.
pub const KNOBS: [(&str, usize, usize); 14] = [
    ("wifi_power_save", 1, 1),
    ("wifi_band", 1, 2),
    ("charge_cv", crate::process::CONTROL_BATTERY, crate::process::CONTROL_CHARGE_CV),
    ("net_family", 8, 1),
    ("net_link", 8, 2),
    ("sound_down_media", crate::process::CONTROL_SOUND, 1),
    ("sound_down_alert", crate::process::CONTROL_SOUND, 2),
    ("sound_down_voice", crate::process::CONTROL_SOUND, 3),
    ("sound_down_alarm", crate::process::CONTROL_SOUND, 4),
    ("sound_silent", crate::process::CONTROL_SOUND, 5),
    ("sound_sleep", crate::process::CONTROL_SOUND, 6),
    ("sound_media_sink", crate::process::CONTROL_SOUND, 7),
    ("sound_voice_sink", crate::process::CONTROL_SOUND, 8),
    ("sound_follow", crate::process::CONTROL_SOUND, 9),
];

/// A kist's node in the sound's level tree (2026-11-29, docs/AUDIO.md "The level tree"; SYS_SOUND): the kist by its thing (ferros_thing `kist`), how far under its class it plays (sixteenths of an octave) and whether the person muted it.
#[derive(Clone, Copy)]
pub struct SoundNode {
    pub thing: [u8; 32],
    pub down: u8,
    pub muted: bool,
}

impl SoundNode {
    /// As SYS_SOUND and SYS_CALLER write it (ferros_sys `NODE`): [thing 32][down u8][muted u8].
    pub fn bytes(&self) -> [u8; 34] {
        let mut b = [0u8; 34];
        b[..32].copy_from_slice(&self.thing);
        b[32] = self.down;
        b[33] = self.muted as u8;
        b
    }
}

/// Every kist that has ever opened a stream, in the order it first did (process.rs `sound_node_seen`), kept in the document as one `kist_sound` field a kist: its thing (`ht`), its level under its class and muted (`u` each). As many as have played: a list, no table. Touched under the kernel lock.
pub static mut SOUND_NODES: Vec<SoundNode> = Vec::new();
/// The field a node is kept as.
const KIST_SOUND: &str = "kist_sound";

/// The computers the person admitted (docs/KISTS.md "A signed offer", ferros_kist::host; owner, 2026-12-09: "get that tap to stow thing gone so you can do it without me"): a signed offer from one of them, of an update to a kist the person already stowed, is stowed with no tap.
/// The list is the switch: none admitted is off, and there is no boolean beside it. Kept in the document as one `cli_host` field a computer: its Ed25519 key (`ke`), the name it gave (`a`) and when the person admitted it (`e`). As many as the person admitted: a list, no table.
/// Written only by an approved HOST_ADMIT, cleared only by an approved HOST_OFF and by the kernel itself where it turns device remote control off for a device that changes hands (process.rs `approve_settle`, `hosts_off`). This device's own: nothing of the identity's carries it.
/// Read live at every use (the cable's challenge, a signed offer, the stower's question), so off is immediate. Touched under the kernel lock.
pub static mut HOSTS: Vec<ferros_kist::host::Host> = Vec::new();
/// The field an admitted computer is kept as, its values written and read by ferros_kist::host (`kept_values`, `kept_read`), which the host tests.
const CLI_HOST: &str = ferros_kist::host::KEPT;

fn schema() -> SectionSchema {
    let mut s = SectionSchema::new(SECTION);
    for (name, _) in FIELDS {
        s = s.field(name, TypeConstraint::AnyUnsigned);
    }
    for (name, _, _) in KNOBS {
        s = s.field(name, TypeConstraint::AnyUnsigned);
    }
    // A node's thing and its two numbers, in one field a kist.
    s = s.field(KIST_SOUND, TypeConstraint::OneOf(alloc::vec![TypeConstraint::Thing, TypeConstraint::AnyUnsigned]));
    // An admitted computer's key, its name and when it was admitted, in one field a computer.
    s = s.field(CLI_HOST, ferros_kist::host::kept_constraint());
    s = s.field(TZ, TypeConstraint::AnySigned).field(GUARDS_FIELD, TypeConstraint::AnyUnsigned).field(REMOTE_CONTROL_FIELD, TypeConstraint::AnyUnsigned);
    for name in [ZONE, ZONE_IDENTITY, ZONE_FOUND] {
        s = s.field(name, TypeConstraint::AsciiText);
    }
    s = s.field(CLOCK_AGREED, TypeConstraint::AnyEagleTime);
    for name in [ZONE_AUTO, ZONE_FOLLOW, ZONE_IDENTITY_AUTO, ZONE_FOUND_BY, CLOCK_SYNC, CLOCK_AGREED_BY] {
        s = s.field(name, TypeConstraint::AnyUnsigned);
    }
    // The settings that follow the person (follow.rs): the identity's value as last written and the follow switch, a field each a setting, and the kists' sound's two.
    for a in ahau_core::follow::ALL {
        s = s.field(a.identity, TypeConstraint::AnyUnsigned).field(a.follow, TypeConstraint::AnyUnsigned);
    }
    s = s.field(ahau_core::follow::KIST_SOUND_IDENTITY, TypeConstraint::OneOf(alloc::vec![TypeConstraint::Thing, TypeConstraint::AnyUnsigned])).field(ahau_core::follow::KIST_SOUND_FOLLOW, TypeConstraint::AnyUnsigned);
    s.field(LANGUAGE, TypeConstraint::Language).field(LANGUAGE_IDENTITY, TypeConstraint::Language).field(LANGUAGE_FOLLOW, TypeConstraint::AnyUnsigned).field(BASE, TypeConstraint::AnyUnsigned).field(BASE_FOLLOW, TypeConstraint::AnyUnsigned).field(BASE_IDENTITY, TypeConstraint::AnyUnsigned)
}

/// Eagle time now, in oscillations, from the time anchor (rtc.rs `eagle_now`: no division); 0 until the RTC has been read: the document then says it was made at the epoch.
pub fn eagle_now() -> i64 {
    crate::rtc::eagle_now().unwrap_or(0)
}

/// Eagle time at counter tick `tick` (this boot's counter), from the time anchor; 0 until the RTC has been read.
/// The flash log works out an entry's time from the tick it was made at when it waited in the pre-boot buffer (flashlog.rs).
pub fn eagle_at(tick: u64) -> i64 {
    crate::rtc::eagle_at(tick).unwrap_or(0)
}

/// The document for the settings as they are now, with preference `index` at `value` (the change being made; None for none).
pub fn document(change: Option<(usize, u8)>) -> Option<Vec<u8>> {
    let mut b = schema().build();
    for (name, index) in FIELDS {
        let v = match change {
            Some((i, v)) if i == index => v,
            _ => crate::process::pref(index),
        };
        b = b.set(name, VsfType::u(v as usize, false)).ok()?;
    }
    b = b.set(GUARDS_FIELD, VsfType::u(GUARDS.load(core::sync::atomic::Ordering::Relaxed) as usize, false)).ok()?;
    b = b.set(REMOTE_CONTROL_FIELD, VsfType::u(REMOTE_CONTROL.load(core::sync::atomic::Ordering::Relaxed) as usize, false)).ok()?;
    let tz = crate::rtc::TZ.load(core::sync::atomic::Ordering::Relaxed);
    b = b.set(TZ, VsfType::i(tz as isize)).ok()?;
    let z = crate::zone::state();
    let unsigned = |v: u8| VsfType::u(v as usize, false);
    for (name, id) in [(ZONE, z.device.id), (ZONE_IDENTITY, z.identity.map_or(crate::zone::Id::NONE, |c| c.id)), (ZONE_FOUND, z.found)] {
        if !id.is_none() {
            b = b.set(name, VsfType::a(vsf::Ascii::from_bytes(id.as_bytes())?)).ok()?;
        }
    }
    b = b.set(ZONE_AUTO, unsigned(z.device.auto as u8)).ok()?.set(ZONE_FOLLOW, unsigned(z.follow as u8)).ok()?;
    b = b.set(CLOCK_SYNC, unsigned(crate::rtc::SYNC.load(core::sync::atomic::Ordering::Relaxed) as u8)).ok()?;
    let clock = crate::rtc::record_held();
    if clock.agreed != 0 {
        b = b.set(CLOCK_AGREED, VsfType::e(vsf::EtType::e6(clock.agreed))).ok()?.set(CLOCK_AGREED_BY, unsigned(clock.agreed_by)).ok()?;
    }
    if let Some(c) = z.identity {
        b = b.set(ZONE_IDENTITY_AUTO, unsigned(c.auto as u8)).ok()?;
    }
    if !z.found.is_none() {
        b = b.set(ZONE_FOUND_BY, unsigned(z.found_by)).ok()?;
    }
    for (name, code) in [(LANGUAGE, crate::lang::device()), (LANGUAGE_IDENTITY, crate::lang::identity())] {
        if let Some(l) = language_of(code) {
            b = b.set(name, VsfType::wl(l)).ok()?;
        }
    }
    b = b.set(LANGUAGE_FOLLOW, unsigned(!crate::lang::own() as u8)).ok()?;
    b = b.set(BASE, unsigned(crate::base::device())).ok()?.set(BASE_FOLLOW, unsigned(!crate::base::own() as u8)).ok()?;
    if crate::base::identity() != 0 {
        b = b.set(BASE_IDENTITY, unsigned(crate::base::identity())).ok()?;
    }
    // A knob still unset (all ones) is left out: absent means the driver's own default.
    for (name, link, slot) in KNOBS {
        let v = crate::process::CONTROL[link][slot].load(core::sync::atomic::Ordering::Relaxed);
        if v != u64::MAX {
            b = b.set(name, VsfType::u(v as usize, false)).ok()?;
        }
    }
    for n in unsafe { (*(&raw const SOUND_NODES)).iter() } {
        b = b.append_multi(KIST_SOUND, alloc::vec![VsfType::ht(n.thing.to_vec()), VsfType::u(n.down as usize, false), VsfType::u(n.muted as usize, false)]).ok()?;
    }
    // What follows the person: the identity's value where its service has written one, and the switch where the device keeps its own (absent, it follows).
    for (i, a) in ahau_core::follow::ALL.iter().enumerate() {
        if let Some(v) = crate::follow::identity(i) {
            b = b.set(a.identity, VsfType::u(v as usize, false)).ok()?;
        }
        if crate::follow::own(i) {
            b = b.set(a.follow, unsigned(0)).ok()?;
        }
    }
    for n in crate::follow::kist_nodes() {
        b = b.append_multi(ahau_core::follow::KIST_SOUND_IDENTITY, alloc::vec![VsfType::ht(n.thing.to_vec()), VsfType::u(n.down as usize, false), VsfType::u(n.muted as usize, false)]).ok()?;
    }
    if crate::follow::kist_own() {
        b = b.set(ahau_core::follow::KIST_SOUND_FOLLOW, unsigned(0)).ok()?;
    }
    for h in unsafe { (*(&raw const HOSTS)).iter() } {
        b = b.append_multi(CLI_HOST, ferros_kist::host::kept_values(h)?).ok()?;
    }
    let section = b.encode().ok()?;
    vsf::VsfBuilder::new().creation_time_oscillations(eagle_now()).provenance_only().add_unboxed(SECTION, section).build().ok()
}

/// Read a document and put every valid value into the preferences block (`held`: the kernel lock is already held). Returns how many settings it carried, or None if it is not a settings document.
pub fn apply(doc: &[u8], held: bool) -> Option<usize> {
    let section = SectionBuilder::parse_document(schema(), doc, None).ok()?;
    let first = |name: &str| section.get_fields(name).first().and_then(|f| f.values.first()).cloned();
    let mut n = 0;
    for (name, index) in FIELDS {
        let Some(v) = first(name).and_then(|v| v.as_u64()) else { continue };
        if v <= u8::MAX as u64 && crate::process::pref_ok(index, v as u8) {
            if held {
                crate::process::set_pref_held(index, v as u8);
            } else {
                crate::process::set_pref(index, v as u8);
            }
            n += 1;
        }
    }
    // The guards: only bits that name one (the document can be stored from the bridge, and a bit no build knows guards nothing).
    if let Some(v) = first(GUARDS_FIELD).and_then(|v| v.as_u64()) {
        GUARDS.store(v & ahau_core::approve::guard::ALL, core::sync::atomic::Ordering::Relaxed);
        n += 1;
    }
    // Device remote control: on only for exactly 1, off for anything else and for a document without it (one from before 2026-12-08, a new device's).
    // This reads the device's own document (at boot, and one stored from a development build's bridge); no document of the identity's comes thru here.
    if let Some(v) = first(REMOTE_CONTROL_FIELD).and_then(|v| v.as_u64()) {
        REMOTE_CONTROL.store(v == 1, core::sync::atomic::Ordering::Relaxed);
        n += 1;
    }
    // The knobs as kept; a driver ignores a value it cannot use, so none is range-checked here.
    for (name, link, slot) in KNOBS {
        if let Some(v) = first(name).and_then(|v| v.as_u64()) {
            crate::process::CONTROL[link][slot].store(v, core::sync::atomic::Ordering::Relaxed);
            crate::process::CONTROL_GEN[link].fetch_add(1, core::sync::atomic::Ordering::Relaxed);
            n += 1;
        }
    }
    // The sound's nodes, each a thing and its level under its class and its mute; one that is not three such values, or names a thing twice, is no node (the document can be stored from the bridge).
    let nodes = |field: &str| {
        let mut read: Vec<SoundNode> = Vec::new();
        for f in section.get_fields(field) {
            if let [VsfType::ht(t), d, m] = &f.values[..] {
                // WHY the checks: the values are the document's; a thing is 32 bytes and a level a byte, and anything else is no node.
                let (Ok(thing), Some(down), Some(muted)) = (<[u8; 32]>::try_from(&t[..]), d.as_u64().filter(|&v| v <= u8::MAX as u64), m.as_u64()) else { continue };
                if !read.iter().any(|n| n.thing == thing) {
                    read.push(SoundNode { thing, down: down as u8, muted: muted != 0 });
                }
            }
        }
        read
    };
    let read = nodes(KIST_SOUND);
    // What follows the person (follow.rs): the identity's values as last written and the switches, each absent one at its default (none yet, following). Nothing is put into effect by them here: the values in effect are the document's own fields, read above.
    let followed: Vec<(Option<u64>, bool)> = ahau_core::follow::ALL.iter().map(|a| (first(a.identity).and_then(|v| v.as_u64()), first(a.follow).and_then(|v| v.as_u64()) == Some(0))).collect();
    let kist_identity = nodes(ahau_core::follow::KIST_SOUND_IDENTITY);
    let kist_own = first(ahau_core::follow::KIST_SOUND_FOLLOW).and_then(|v| v.as_u64()) == Some(0);
    // The admitted computers, each a key, a name and a time (ferros_kist::host `kept_read`); one that is not three such values, whose key is not 32 bytes, whose name is not one, or that names a key twice, is no computer.
    // WHY the checks: this reads the device's own document, and one stored from a development build's bridge or thru the install door of a device not yet installed; the kernel clears the list when a device is newly bound, so a list put there before a person came admits nothing for them.
    let mut hosts: Vec<ferros_kist::host::Host> = Vec::new();
    for f in section.get_fields(CLI_HOST) {
        if let Some(h) = ferros_kist::host::kept_read(&f.values).filter(|h| !hosts.iter().any(|x| x.key == h.key)) {
            hosts.push(h);
        }
    }
    // The table is the kernel lock's (SYS_SOUND, the audio OPEN's mark): swapped in under it.
    let swap = move || unsafe {
        *(&raw mut SOUND_NODES) = read;
        *(&raw mut HOSTS) = hosts;
        for (i, (identity, own)) in followed.into_iter().enumerate() {
            crate::follow::load(i, identity, own);
        }
        crate::follow::load_kists(kist_identity, kist_own);
    };
    if held {
        swap();
    } else {
        crate::process::with_lock(swap);
    }
    n += 1;
    // The zone's choices, each absent one at its default (automatic, following the identity, nothing from the identity or found yet); an id that is not one is none.
    let id = |name: &str| match first(name) {
        Some(VsfType::a(z)) => crate::zone::Id::new(z.as_bytes()).unwrap_or(crate::zone::Id::NONE),
        _ => crate::zone::Id::NONE,
    };
    let flag = |name: &str| first(name).and_then(|v| v.as_u64()).map(|v| v == 1);
    let device = crate::zone::Choice { auto: flag(ZONE_AUTO).unwrap_or(true), id: id(ZONE) };
    let identity = flag(ZONE_IDENTITY_AUTO).map(|auto| crate::zone::Choice { auto, id: id(ZONE_IDENTITY) });
    // WHY the filter: the document can be stored from the bridge; a finder past 2 (the position) is none zone.rs knows, read as none.
    let found_by = first(ZONE_FOUND_BY).and_then(|v| v.as_u64()).filter(|&b| b <= 2).unwrap_or(0) as u8;
    crate::zone::load(device, identity, flag(ZONE_FOLLOW).unwrap_or(true), id(ZONE_FOUND), found_by);
    crate::rtc::SYNC.store(flag(CLOCK_SYNC).unwrap_or(true), core::sync::atomic::Ordering::Relaxed);
    // The form the document writes it in (`e6`, oscillations), as the admitted computers' times are read (ferros_kist host.rs).
    if let (Some(VsfType::e(vsf::EtType::e6(t))), Some(by)) = (first(CLOCK_AGREED), first(CLOCK_AGREED_BY).and_then(|v| v.as_u64())) {
        let load = || crate::rtc::load_agreed(t, by as u8);
        if held {
            load()
        } else {
            crate::process::with_lock(load)
        }
    }
    n += 1;
    // The language's choices, each absent one at its default (none, following the identity, nothing from it yet); a field that is not a language is none.
    // WHY `valid`: the document can be stored from the bridge, and a packed code past three letters would be handed to every process as one; read as none.
    let language = |name: &str| match first(name) {
        Some(VsfType::wl(l)) if crate::lang::valid(l.packed() as u64) => l.packed(),
        _ => 0,
    };
    crate::lang::load(language(LANGUAGE), language(LANGUAGE_IDENTITY), flag(LANGUAGE_FOLLOW) == Some(false), held);
    n += 1;
    // The base's choices, each absent one at its default (this device's as it stands, DMS at boot; following the identity; nothing from it yet).
    // WHY `valid`: the document can be stored from the bridge, and a code tatau does not know would be handed to every process; read as absent.
    let base = |name: &str| first(name).and_then(|v| v.as_u64()).filter(|&c| crate::base::valid(c)).map(|c| c as u8);
    crate::base::load(base(BASE).unwrap_or(crate::base::device()), base(BASE_IDENTITY).unwrap_or(0), flag(BASE_FOLLOW) == Some(false), held);
    n += 1;
    if let Some(z) = first(TZ).and_then(|v| v.as_i64()) {
        // A zone is within a day of UTC; anything else is not a zone.
        if z.abs() < 86_400 {
            if held {
                crate::rtc::set_tz_held(z);
            } else {
                crate::rtc::set_tz(z);
            }
            n += 1;
        }
    }
    Some(n)
}
