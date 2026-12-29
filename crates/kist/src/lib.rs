//! Kists (docs/KISTS.md): what a stowed app may be handed, how its developer declares it, and the person's answers.
//!
//! - **A right** is one thing a kist can be handed at spawn: a grant (owner, 2026-11-08: "a grant is the permission"). The vocabulary is fixed here, a right named and numbered by its place in `RIGHTS`; the kernel hands each one out as its own object (process.rs `kist_object`).
//! - **The declaration** is in the signed capsule: a section `kist` (`name`, the app's own name, text) and a section `wants`, one field per right the kist asks for, named by the right, its value one line of the developer's reason (text, a human's words). The fields' order is the order of its wants in its grant slots ([`slots`]), and a right the person said no to is an empty slot, never a fake. Since 2026-11-12 a kist declares only the rights it is asked for: the implicit set ([`IMPLICIT`]: display, touch, surface, ira, domain, entropy, audio) is handed to every kist in fixed slots without a question, and a capsule that still declares them gets them where it declares them. Nothing undeclared can be granted: the kernel checks every launch against the capsule it runs. Since 2026-11-10 the `kist` section also carries the kist's `version` ([`Version`]: a `z` per part, as many parts as its developer uses), so the version is signed with everything else.
//! - **The list** is the person's (`kists.list`, identity class, so it follows them to every device of their fleet): one VSF document, a section `defaults` (a field per right, 1 on or 0 off: what the first-launch question starts each switch at; out of the box every one is off) and a section `kist` per stowed kist: `capsule` (hb, the blake3 of the signed capsule, its vault address), `developer` (ke) and `option` (hp; in the capsule it is the `kist` section's `option`, hR), together the kist's identity as the gate sees it, `name` (text), and a field per want named by its right: the reason (ASCII text, `a`: vsf encodes UTF-8 text, `x`, only with std, and the map and init are no_std), and once the person answered, the answer (unsigned, 1 granted or 0 not) and when (Eagle time). A want never answered has no answer and is asked at the next launch, once (owner, 2026-11-08: "asked once, ever, per person, per kist, per permission"). Since 2026-11-10 a kist may carry `source` (`nu`, the URL its capsule was fetched from, for a restore) and `installed` (Eagle time, when it was stowed: the stored field keeps its name from before the word was stow, so a list written then keeps its times) and `version` (a `z` per part, the stowed capsule's as its declaration gives it), and a section `kept` per unstowed kist holds its answers (`developer`, `option`, a field per right: the answer and when) for the day it is stowed again; readers from before skip them all. Since 2026-12-11 a `kist` and a `kept` section may carry `ask_again` (unsigned 1 or 0 and when, Eagle time: whether the kist may ask again for a right the person refused, `ask`; absent while they never chose, which reads as "it may"); a reader from before carries it untouched. Since 2026-11-10 (trust on first stow) a section `pin` per developer holds the commitment of the key bundle their first kist carried (`Pin`, `Kists::trust`); readers from before skip it.
//! - **Fetching** a capsule (the stower, payloads/kists) is `fetch`: a plain HTTP GET's response decoded as it arrives, and the capsule hashed and its header read as it streams into the vault, never held whole.
#![no_std]

extern crate alloc;

pub use vsf;
/// The number bases a version is shown in (`write_version`).
pub use tatau;

/// Asking the person for a right, and asking again after a no: the one rule and the gesture's one-shot ticket (docs/KISTS.md "Asking again").
pub mod ask;
/// A kist's icon fetched from the person's fleet ahead of its capsule, checked against the hash the person's list names (docs/KISTS.md "Icons ahead of capsules").
pub mod ahead;
pub mod fetch;
/// A note a kist has waiting on the person (docs/NOTIFY.md): its VSF, read and written the one way.
pub mod note;
/// A signing key kept as VSF: its one reader and writer (the host tools).
pub mod secret;
/// A capsule's address and the hash its signature covers, both in one pass over its bytes (the kernel's kist launch).
pub mod twin;
/// An installed image's seal, by its image (until 2026-11-17) or by its address, and the move from one to the other (the kernel's spawns and launches).
pub mod seal;
/// The kernel starting a system process again at its death: the crash-loop rule and the person's note (docs/KERNEL.md "Restarts").
pub mod restart;
/// A computer the person admitted, whose signed offers are stowed with no tap: the two documents, the challenge, and the update-only rule (docs/KISTS.md "A signed offer"), for the kernel, the stower, `ferros send` and the host's tests alike.
pub mod host;
/// Native code outside the kernel image: the ferros key's signature, the rule production runs it by (owner, 2026-12-04), for the kernel, the installer and the publish alike.
pub mod native;
/// The A/B updater's checks (docs/FLASHER.md "Updating while locked" (a)): the release against the ferros key, the boot image against the release, its AVB rollback index against the running image's, for the kernel, the installer and the bridge alike.
pub mod update;
/// The system's programs bound to the kernel they were released with (docs/FLASHER.md "The programs ride with the kernel"): kept once by BLAKE3, a set per boot slot, the boot's choice, the drop, for the kernel and the host tools alike.
pub mod system;
/// A boot slot proving itself before it is marked successful (docs/BOOT.md "The slot proves itself"): the proofs, who reports each, and the decision, for the kernel and the host's tests.
pub mod proving;

use alloc::string::String;
use alloc::vec::Vec;
use vsf::file_format::{VsfHeader, VsfSection};
use vsf::types::EtType;
use vsf::VsfType;

/// The rights, by code (the index): the screen (`use display`), touch (`use touch`), a surface of its own, a key derived from the device's ira, its own vault domain, randomness, the GPS fix (`use gps`), the network (`use udp`), sound out (`use audio`, docs/AUDIO.md; 2026-11-11, appended so every code before it keeps its meaning), the cameras (`use camera`, docs/CAMERA.md: frames from the camera driver, asked; 2026-11-12 for Lumis, appended the same way), be you and the person's people (`use facets`, the identity service's endpoint, docs/FACETS.md "Be you" and "People": a binding of the kist's alias to the person's identity, and their people, all or chosen; 2026-11-13, appended the same way), Bluetooth (`use bt`, docs/BT.md "The client ops": scans, connections and credit-based channels as an LE central; 2026-11-24 for Lumis's accessories, appended the same way), the microphones (`use mic`, the audio service's second endpoint, docs/AUDIO.md "The mic right": the microphone mailbox and the capture ops, asked, and a privacy indicator while held; the owner, 2026-11-26: "mic will need wired up with a permission grant and an indication when being used", appended the same way), and the sound classes past media (docs/AUDIO.md "The level tree"; the owner, 2026-11-29, building the four classes): `alert` (a notification's or a ring's sound, silenced by do not disturb), `alarm` (a sound that plays thru silent and do not disturb) and `voice` (a call's far end, the earpiece by default), each a send right on `audio` like the implicit one, the class its grant, which the kernel answers the service with (SYS_CALLER), all three asked and appended the same way.
pub const RIGHTS: [&str; 19] = ["display", "touch", "surface", "ira", "domain", "entropy", "gps", "udp", "audio", "camera", "be_you", "people", "puck", "items", "bluetooth", "mic", "alert", "alarm", "voice"];
/// What each right is, in a person's words, for the settings pages and the first-launch question.
pub const MEANS: [&str; 19] = ["the screen", "touch", "a window of its own", "a key of this device", "its own storage", "randomness", "where you are", "the network", "sound", "the cameras", "be you", "your people", "a circle on the deck", "your things", "Bluetooth", "the microphones", "alert sounds", "alarms, even in do not disturb", "a call's voice"];
/// A want the person said no to: an empty slot in the launch (process.rs `Object::Empty`).
pub const EMPTY: u8 = 0xFF;
/// Be you (docs/FACETS.md "Be you"): its code in [`RIGHTS`].
pub const BE_YOU: u8 = 10;
/// The person's people (docs/FACETS.md "People"): its code in [`RIGHTS`].
pub const PEOPLE: u8 = 11;
/// A puck's circle (docs/PUCKS.md, 2026-11-17): its code in [`RIGHTS`]. A capsule that declares it is a puck: a kist that lives on the deck as a live circle and is never opened, the declaration signed with the rest of the capsule (PUCKS.md question 5), so the deck knows a puck by what it declares, never by its name.
/// It is never asked: it grants nothing but drawing into the puck's own circle (the display's `puck` endpoint, keyed by the caller's kist identity), and a puck holds no surface and no GPU memory in its place (the kernel's launch).
/// Handed only to the kists that declare it, unlike the implicit set.
pub const PUCK: u8 = 12;
/// A surface of its own (the implicit right a puck is handed empty).
pub const SURFACE: u8 = 2;
/// The person's things (docs/STORE.md part 1, "keep for you", 2026-11-19): keeping items in the hold for the person, of the kinds the capsule's `items` section declares it makes, and opening the kinds it declares it opens and what it made itself. Asked once, as every right outside the implicit set; appended, so every code before it keeps its meaning.
pub const ITEMS: u8 = 13;
/// Bluetooth (KISTS.md, the asked rights; docs/BT.md "The client ops", 2026-11-24): a send right on the Bluetooth driver's `bt` endpoint, so the kist scans, connects to devices near the person and opens credit-based channels to them as an LE central, from the device's static random address. The driver refuses a kist its own ops (the pairing beacon and the pairing scan). Asked once, as every right outside the implicit set; appended, so every code before it keeps its meaning.
pub const BLUETOOTH: u8 = 14;
/// GPS, where you are: its code in [`RIGHTS`].
pub const GPS: u8 = 6;
/// The cameras: their code in [`RIGHTS`].
pub const CAMERA: u8 = 9;

/// The privacy indicators (the owner, 2026-11-26; docs/KERNEL.md "Rights in use"), by their bit in the kernel's fact 90: the beads round the camera hole and the quick row's permissions circle. ferros_sys::uses decodes the word by the same numbers.
pub mod indicator {
    /// A camera open: the disc behind the hole.
    pub const CAMERA: u32 = 0;
    pub const MIC: u32 = 1;
    /// Fine location (GPS).
    pub const LOCATION: u32 = 2;
    /// Nearby scanning (Bluetooth's scans; WiFi's and UWB's when a kist may ask for them).
    pub const NEARBY: u32 = 3;
    /// Motion (the accelerometer, gyroscope, magnetometers and barometer), once motion is an asked right.
    pub const MOTION: u32 = 4;
    /// A kist seeing the screen, once that is a right.
    pub const SCREEN: u32 = 5;
    /// A kist making sound now (2026-11-29, docs/AUDIO.md "Per-kist dials"): marked by the kernel at its first stream's OPEN on `audio`, ended by the audio service once its last stream has played out (SYS_SOUND op 3), or with either's end.
    pub const SOUND: u32 = 6;
    /// How many there are.
    pub const COUNT: u32 = 7;

    /// The indicator a use of right `right` lights, if any: a Bluetooth use is one only while it scans (the kernel marks no other).
    pub fn of_right(right: u8) -> Option<u32> {
        match right {
            super::CAMERA => Some(CAMERA),
            super::MIC => Some(MIC),
            super::GPS => Some(LOCATION),
            super::BLUETOOTH => Some(NEARBY),
            super::AUDIO => Some(SOUND),
            _ => None,
        }
    }
}

/// The microphones (2026-11-26): a send right on the audio service's `mic` endpoint, the proof that opens the microphone mailbox and the only door to the capture ops; asked, never implicit, as `audio` (sound out) is. The kernel marks it in use for as long as the kist holds the mailbox's view (docs/KERNEL.md "Rights in use").
pub const MIC: u8 = 15;
/// Sound out: the implicit right (a send right on the audio service's `audio` endpoint), the class `media` with it (docs/AUDIO.md "The level tree").
pub const AUDIO: u8 = 8;
/// The alert class (2026-11-29, docs/AUDIO.md "The level tree"): a notification's or a ring's sound, silenced by do not disturb and by silent. Asked, never implicit: a send right on `audio` as the implicit one, the class its grant (the kernel's `Process::sound`, answered to the service by SYS_CALLER).
pub const ALERT: u8 = 16;
/// The alarm class: a sound that plays thru silent and do not disturb (the timer's end, an alarm), so asked apart from alerts.
pub const ALARM: u8 = 17;
/// The voice class: a call's far end, on the earpiece unless the speaker is picked; declared now, the call path to come.
pub const VOICE: u8 = 18;

/// A capsule's `items` section (STORE.md "Kinds, and the question asked"): each kind it makes and each it opens, with the developer's reason, signed with the rest of the capsule. A field `make` or `open` per kind: the kind (an idea, `hi`) and its reason (`a`), told apart by their types.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct ItemsDecl {
    pub makes: Vec<([u8; 32], String)>,
    pub opens: Vec<([u8; 32], String)>,
}

/// The kinds a capsule declares in its `items` section; none for a capsule without one. A field outside `make` and `open`, or one without its kind, refuses it.
pub fn items_of(capsule: &[u8]) -> Result<ItemsDecl, &'static str> {
    let Some(s) = section(capsule, "items")? else { return Ok(ItemsDecl::default()) };
    let mut d = ItemsDecl::default();
    for f in &s.fields {
        let kind = f.values.iter().find_map(|v| match v {
            VsfType::hi(k) if k.len() == 32 => Some(<[u8; 32]>::try_from(&k[..]).unwrap()),
            _ => None,
        });
        let reason = f.values.iter().find_map(|v| match v {
            VsfType::a(t) => Some(String::from(t.as_str())),
            _ => None,
        });
        let (Some(kind), Some(reason)) = (kind, reason) else { return Err("an items field without its kind or its reason") };
        match f.name.as_str() {
            "make" => d.makes.push((kind, reason)),
            "open" => d.opens.push((kind, reason)),
            _ => return Err("an items field that is neither make nor open"),
        }
    }
    Ok(d)
}

/// The `items` section for the signer (ferros-bridge `capsule --kist`), or none for a declaration of no kinds.
pub fn items_section(d: &ItemsDecl) -> Option<VsfSection> {
    if d.makes.is_empty() && d.opens.is_empty() {
        return None;
    }
    let mut s = VsfSection::new("items");
    for (name, list) in [("make", &d.makes), ("open", &d.opens)] {
        for (kind, reason) in list {
            s.fields.push(vsf::VsfField::with_values(name, alloc::vec![VsfType::hi(kind.to_vec()), VsfType::a(vsf::Ascii::checked("reason", reason.clone()))]));
        }
    }
    Some(s)
}

/// Whether the person is ever asked for right `r`: every right but the implicit set and `PUCK`.
pub fn asked_right(r: u8) -> bool {
    !implicit(r) && r != PUCK
}

/// The implicit set, by code: the rights every kist is handed at launch without a question (owner, 2026-11-12, "Yes on the implicit set"): the screen, touch, a surface of its own, its own key sealed to this device (ira), its own vault domain, randomness, sound out. A kist the person chose to run needs a window, their touches in it, its own storage, randomness, its own key and sound; asking about those only teaches people to tap yes. The GPU is handed to every kist as well, and is no right (the kernel's `kist_gpu`). Every other right is asked once ([`Kist::unanswered`]). The codes are the same as before, so an answer the person gave one of these before 2026-11-12 keeps its meaning; it is simply no longer read.
pub const IMPLICIT: [u8; 7] = [0, 1, 2, 3, 4, 5, 8];
/// The implicit rights that lead the slots of a kist whose capsule declares none of them ([`slots`]): the first six of [`IMPLICIT`], codes 0 to 5 in slots 1 to 6 (a right of code c in slot c + 1), the order every kist declared them in before they were implicit.
pub const LEADING: usize = 6;
/// The GPU's slots a kist is handed after its wants (the kernel's `kist_gpu`, ferros_sys::gpu `kist_slots`): the service, a block of the layer arena, a second surface.
pub const GPU_SLOTS: u8 = 3;

/// Whether a right is handed without a question ([`IMPLICIT`]).
pub fn implicit(right: u8) -> bool {
    IMPLICIT.contains(&right)
}

/// What one of a kist's grant slots holds, from slot 1 (slot 0 is its console).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Slot {
    /// An implicit right, by its code: handed always, never asked.
    Implicit(u8),
    /// The capsule's want at this index of its declaration, an asked right: the right where the person granted it, an empty slot where they did not.
    Asked(usize),
    /// The GPU's slot k (0 the service, 1 a block of the layer arena, 2 a second surface; the kernel's `kist_gpu`).
    Gpu(u8),
}

/// A kist's grant slots from its capsule's wants (their codes in declaration order), one layout for every capsule (docs/KISTS.md "The implicit set"):
/// - A capsule that declares no implicit right (every capsule from 2026-11-12): slots 1 to 6 the leading implicit rights ([`LEADING`]: display, touch, surface, ira, domain, entropy), then its wants in order (slots 7 on), then the GPU's three, then the rest of the implicit set (audio).
/// - A capsule that declares any implicit right (every capsule before): its wants in order, as before, each implicit one handed without a question wherever it was declared (so its code finds it where it always did), then the GPU's three, then each implicit right it did not declare, in code order.
///
/// The two agree wherever they meet: a capsule written the old way with the six in code order first has the slots a capsule declaring only the rest of its wants has. Mahere's do (1 display to 6 entropy, 7 gps, 8 udp, 9 to 11 the GPU, 12 audio), so its code reads the same slots either way. A right later added to the implicit set goes after audio.
pub fn slots(wants: &[u8]) -> Vec<Slot> {
    let lead = !wants.iter().any(|&w| implicit(w));
    let mut out = Vec::with_capacity(LEADING + wants.len() + GPU_SLOTS as usize + IMPLICIT.len());
    if lead {
        out.extend(IMPLICIT[..LEADING].iter().map(|&c| Slot::Implicit(c)));
    }
    out.extend(wants.iter().enumerate().map(|(i, &w)| if implicit(w) { Slot::Implicit(w) } else { Slot::Asked(i) }));
    out.extend((0..GPU_SLOTS).map(Slot::Gpu));
    let held = |c: u8| out.iter().any(|s| *s == Slot::Implicit(c));
    let rest: Vec<Slot> = IMPLICIT.iter().filter(|&&c| !held(c)).map(|&c| Slot::Implicit(c)).collect();
    out.extend(rest);
    out
}
/// The person's list's name in its scope (`kists.`).
pub const LIST: &[u8] = b"list";

/// The `launch` endpoint init serves (payloads/init) and the map calls: [OP_LAUNCH][the capsule's 32-byte address] → [one of the answers below].
pub mod launch {
    pub const OP_LAUNCH: u8 = 0;
    /// [OP_RELAUNCH][address]: a running kist killed (one shot dead) and launched again with its answers as they now stand, after the person changed one (a revoke). STARTED relaunched; RUNNING when it was not running (nothing done); ASK, NOT_STOWED, REFUSED as for a launch.
    pub const OP_RELAUNCH: u8 = 1;
    /// [OP_STOP][address]: the person's Stop on the kist's card (owner, 2026-11-12; docs/KISTS.md "The deck and the card"): a running kist killed (one shot dead) and nothing launched, no record kept (the person's own act, as a relaunch's kill). STOPPED when it was running; NOT_RUNNING when it was not (nothing done); NOT_STOWED, REFUSED, UNREADABLE as for a launch.
    pub const OP_STOP: u8 = 2;
    /// [OP_GRANT][address]: the person said yes to a right while the kist runs (docs/KISTS.md "Asking at use": "A yes goes live"): the kernel fills each slot of the running kist that was empty and that the person's list now grants, and rings the kist's own bell. Nothing is killed or launched, and nothing is taken (a revoke is OP_RELAUNCH). GRANTED when a slot was filled; NOT_RUNNING when it was not running, does not listen for its rights' bell, or held everything already (nothing done: the asker relaunches it, as before); NOT_STOWED, UNREADABLE, REFUSED as for a launch.
    pub const OP_GRANT: u8 = 3;
    /// Queued: the kernel streams the capsule from the vault and starts it.
    pub const STARTED: u8 = 0;
    /// A process of that kist is alive, or starting. Followed by [surface u8][generation u8] when it runs on a surface of its own: its window, which the map brings to the front (display op 59, ferros_sys::window::front; owner, 2026-11-11: a running kist's circle tapped raises it).
    pub const RUNNING: u8 = 1;
    /// A want is unanswered: the first-launch question first (init never asks; the map does).
    pub const ASK: u8 = 2;
    /// No such kist in the person's list.
    pub const NOT_STOWED: u8 = 3;
    /// The kernel refused the launch (the reason on the console).
    pub const REFUSED: u8 = 4;
    /// The person's list could not be read (nobody present).
    pub const UNREADABLE: u8 = 5;
    /// OP_STOP: it was running, and is ended.
    pub const STOPPED: u8 = 6;
    /// OP_STOP: it was not running; nothing done.
    pub const NOT_RUNNING: u8 = 7;
    /// OP_GRANT: a slot of the running kist was filled.
    pub const GRANTED: u8 = 8;

    /// Why a launch init answered STARTED did not start after all (owner, 2026-11-11: Mahere's circle tapped, nothing opened, and only the console said "the arc pool has no room for the kist"). The kernel's kist job keeps the reason per capsule until that kist next starts, and rings the Settings holder's word (ferros_sys::not_started).
    pub mod why {
        /// No room in the memory pool for the kist's arc, and nothing is coming back to it.
        pub const ROOM: u8 = 0;
        /// Not stowed on this device: no capsule at its address in the vault, or a masked kist with no seal here.
        pub const NOT_HERE: u8 = 1;
        /// Its checks refused it: its signature or the gate, a right it does not declare, native code in a production build.
        pub const CHECKS: u8 = 2;
        /// Its capsule could not be read: the vault process gone or busy, a read that failed, a length that changed, bytes that do not frame a capsule, or not the capsule its address names.
        pub const READ: u8 = 3;
        /// Anything else (no system secret, an arc of the wrong kind, the process not built).
        pub const OTHER: u8 = 4;
        /// It started, then ended abnormally (owner, 2026-11-11: Mahere started, faulted at once, "no toast or anything, just no indication at all"): a fault (a data or instruction abort, anything not a syscall, or a syscall buffer it does not own).
        pub const FAULT: u8 = 5;
        /// It started, then panicked (its exit value G#DEAD, ferros_sys::panic_exit and std's abort; or 101, std's main panicking).
        pub const PANIC: u8 = 6;
        /// It started, then was ended from outside, not by the person's own relaunch (the bridge's `diag kill`).
        pub const KILLED: u8 = 7;
        /// Whether a reason is a stop after a start (`FAULT`, `PANIC`, `KILLED`) rather than a start that did not happen.
        pub const fn stopped(why: u8) -> bool {
            why >= FAULT
        }
    }
}

/// Stowing a kist (docs/KISTS.md "Stowing"; owner, 2026-11-11: "Can we make a standard method so the end user doesn't have to get them from the [catalog]", "Just seems to me that we should just make a proper checked path and start using it", and "the proper term for installing a kist is stow"). One stower (payloads/kists) for every source, one set of checks: a kist fetched from the directory, and a kist offered to the device over USB (ferros_cable `caps::OFFER`, tools/ferros-send). What the kernel keeps of an offer and answers the host with, why a stow is refused, and those reasons in a person's words, shared by the kernel, the stower, the map and `ferros send`.
pub mod offer {
    /// An offer's states, as the kernel keeps them and answers a host's read (`[state][why][flags]`): carried in whole and waiting for the stower to take it; the stower checking it (its signature with every egg, the person's pin, the kernel's gate, checker and seal); on the glass, waiting for the person's Stow or Cancel; then one of the three ends.
    pub const OFFERED: u8 = 0;
    pub const CHECKING: u8 = 1;
    pub const ASKING: u8 = 2;
    /// In the person's list: their kist now.
    pub const STOWED: u8 = 3;
    /// Refused by a check (the why says which); its bytes dropped.
    pub const REFUSED: u8 = 4;
    /// The person said Cancel; its bytes dropped.
    pub const CANCELLED: u8 = 5;
    /// No such offer: another replaced it, or the device restarted.
    pub const GONE: u8 = 6;
    /// Whether a state is an end (stowed, refused, cancelled, gone): the host stops asking.
    pub const fn finished(state: u8) -> bool {
        state >= STOWED
    }
    /// Flags beside the state: bit 0 its code is native, unchecked machine code, which only a development build stows (SANDBOX.md: production refuses it).
    pub const NATIVE: u8 = 1;
    /// Flags bit 1, beside STOWED: stowed without the person's tap, the device in developer mode (docs/KISTS.md "Stowing", auto-stow; owner, 2026-11-17: "Should be a way to auto-stow in developer mode, just sayin'").
    /// Every check passed as it does before a tap; the stower then said Stow itself, on the same path as the person's Stow.
    pub const AUTO: u8 = 1 << 1;
    /// Flags bit 2, beside STOWED or REFUSED: the offer was signed by a computer the person admitted (`crate::host`; owner, 2026-12-09: "get that tap to stow thing gone so you can do it without me"), so it was stowed without the tap or refused, never put to the person.
    pub const HOST: u8 = 1 << 2;
    /// Flags bit 3, beside STOWED or REFUSED: the offer came by a verified fleet session (docs/FLEET-SESSION.md "The stow verb"; the owner, 2026-12-08: "for stows and things, that shouldn't need a tap on the glass"), so it was stowed without the tap or refused, never put to the person on this device.
    pub const SESSION: u8 = 1 << 3;
    /// The part of a capsule one command carries (the bridge's `store` part form took the same): under the kernel's 6 MiB receive region with room for the command's head.
    pub const PART: usize = 1 << 22;
    /// The longest the kernel holds a host's read of an offer's state before it answers with the state unchanged, in seconds: the USB driver gives up on a kernel reply after 16 (payloads/usb `give_up`), so a hold must end well inside it, and the host asks again at once (a held call with a lease, never a timer of the host's).
    pub const HOLD_SECONDS: u64 = 1 << 3;

    /// Why a stow (offered by a host, from the directory, or a restore) was refused: the stower's reasons (payloads/kists), the map's words for them, and `ferros send`'s.
    pub mod why {
        pub const NETWORK: u8 = 1;
        pub const MISSING: u8 = 2;
        pub const SIZE: u8 = 3;
        pub const NOT_NAMED: u8 = 4;
        pub const EGGS: u8 = 5;
        /// It carries no bundle of its developer's keys (a capsule from before 2026-11-10).
        pub const NO_BUNDLE: u8 = 6;
        /// Native code from the network: a development build, never stowed from the directory.
        pub const NATIVE: u8 = 7;
        pub const CHECKER: u8 = 8;
        pub const SEAL: u8 = 9;
        pub const VAULT: u8 = 10;
        pub const BROKEN: u8 = 11;
        pub const MANIFEST: u8 = 12;
        pub const NOT_LISTED: u8 = 13;
        pub const NOBODY: u8 = 14;
        pub const ROOM: u8 = 15;
        pub const NOT_KIST: u8 = 16;
        /// The person trusted another bundle for this developer key at its first kist.
        pub const OTHER_KEY: u8 = 17;
        /// The bundle it carries is not its developer's (its Ed25519 key is not the kist's).
        pub const NOT_ITS_KEYS: u8 = 18;
        /// Native code offered to a production build, which stows masked kists only.
        pub const NATIVE_HERE: u8 = 19;
        /// An unstow whose kist left the deck but whose own data the vault did not clear (docs/KISTS.md "The unstow sheet").
        pub const NOT_CLEARED: u8 = 20;
        /// A capsule whose own signed declaration disagrees with its developer's entry (developer, option, name, version or bundle: `entry::agrees`; docs/KIST-DISTRIBUTION.md 1.0): refused, the entry dropped.
        pub const ENTRY: u8 = 21;
        /// A signed offer of a kist not yet on this device (`crate::host::rule`): an admitted computer stows only an update of a kist the person already stowed. Send it unsigned once (`ferros send --unsigned`) and say Stow on the device.
        pub const NEEDS_PERSON: u8 = 22;
        /// A signed offer of a version older than the one stowed (`crate::host::rule`).
        pub const OLDER: u8 = 23;
        /// A signed offer whose computer is no longer admitted: the person turned it off while the offer was checked.
        pub const NOT_ADMITTED: u8 = 24;
        /// A fleet session's offer whose session is over: device remote control went off, or the person left, while the offer was checked.
        pub const SESSION_OVER: u8 = 25;
    }

    /// A reason in a person's words (English: the host tool's, and the map's Kists page until it speaks ferros_lang).
    pub fn words(w: u8) -> &'static str {
        match w {
            why::NETWORK => "no network",
            why::MISSING => "it is not where it is kept",
            why::SIZE => "its size is not the one given",
            why::NOT_NAMED => "it is not the capsule it was named as",
            why::EGGS => "its signature does not check out",
            why::NO_BUNDLE => "it does not carry its developer's keys",
            why::NATIVE => "this kist is a development build and can't be stowed from the network",
            why::CHECKER => "its code failed the check",
            why::SEAL => "it could not be sealed to this device",
            why::VAULT => "the vault did not keep it",
            why::BROKEN => "the download broke off",
            why::MANIFEST => "it comes thru its developer's own list, which this device does not read yet",
            why::NOT_LISTED => "it is not in the list of kists",
            why::NOBODY => "nobody is attested",
            why::ROOM => "there is no room to check it now",
            why::NOT_KIST => "it is not a kist",
            why::OTHER_KEY => "this kist is signed by a different key than its developer's other kists",
            why::NOT_ITS_KEYS => "the keys it carries are not its developer's",
            why::NATIVE_HERE => "it is unchecked native code, which a production build does not stow",
            why::NOT_CLEARED => "it is off the deck, but what it kept for itself could not be cleared",
            why::ENTRY => "it is not the kist its developer's entry says",
            why::NEEDS_PERSON => "a signed offer only updates a kist already stowed, and this kist is not on the device: send it unsigned once (ferros send --unsigned) and say Stow on the device",
            why::OLDER => "it is an older version than the one stowed, which a signed offer does not replace",
            why::NOT_ADMITTED => "the computer that signed the offer is no longer admitted on this device",
            why::SESSION_OVER => "device remote control went off on this device, or its person left, before the kist was stowed",
            _ => "something went wrong",
        }
    }

    /// Developer mode, as the map tells the stower (payloads/kists op 8; docs/KISTS.md "Stowing", auto-stow), and the stower's answer.
    /// The request is [8][1 on, 0 off]; the answer a complete VSF document in the reply form (docs/VSF-AUDIT.md "The reply form"), one section `developer`: `error` (u0, true when the stower did not take it), `why` (ASCII, a few words saying why), `on` (u0, developer mode as the stower has it now).
    pub mod developer {
        use alloc::string::String;
        use alloc::vec::Vec;
        use vsf::schema::{SectionBuilder, SectionSchema, TypeConstraint};
        use vsf::VsfType;

        /// The stower's op.
        pub const OP: u8 = 8;
        /// The section's name.
        pub const SECTION: &str = "developer";
        /// The most bytes an answer may have: two booleans and a line of words, with room.
        pub const MAX: usize = 1 << 9;
        /// The most bytes of `why`.
        pub const WHY_MAX: usize = 1 << 6;

        /// The answer's fields.
        #[derive(Clone, PartialEq, Debug)]
        pub struct Reply {
            pub error: bool,
            pub why: String,
            pub on: bool,
        }

        fn schema() -> SectionSchema {
            SectionSchema::new(SECTION).field("error", TypeConstraint::AnyUnsigned).field("why", TypeConstraint::AsciiText).field("on", TypeConstraint::AnyUnsigned)
        }

        /// The answer as a complete VSF file made at `made` (Eagle time). None when `why` is past `WHY_MAX` or not ASCII.
        pub fn build(r: &Reply, made: i64) -> Option<Vec<u8>> {
            if r.why.len() > WHY_MAX {
                return None;
            }
            let section = schema()
                .build()
                .set("error", VsfType::u0(r.error))
                .ok()?
                .set("why", VsfType::a(vsf::Ascii::new(r.why.clone()).ok()?))
                .ok()?
                .set("on", VsfType::u0(r.on))
                .ok()?
                .encode()
                .ok()?;
            let doc = vsf::VsfBuilder::new().creation_time_oscillations(made).provenance_only().add_unboxed(String::from(SECTION), section).build().ok()?;
            (doc.len() <= MAX).then_some(doc)
        }

        /// The answer read back: None for anything not of this shape (each boolean a `u0`, the words ASCII within `WHY_MAX`).
        pub fn parse(doc: &[u8]) -> Option<Reply> {
            // WHY the bound: the document is the stower's, read in the map's heap; past MAX it is no answer of this shape.
            if doc.len() > MAX {
                return None;
            }
            let s = SectionBuilder::parse_document(schema(), doc, None).ok()?;
            let first = |name: &str| s.get_fields(name).first().and_then(|f| f.values.first()).cloned();
            let flag = |name: &str| match first(name) {
                Some(VsfType::u0(b)) => Some(b),
                _ => None,
            };
            let why = match first("why") {
                Some(VsfType::a(a)) if a.len() <= WHY_MAX => String::from(&*a),
                _ => return None,
            };
            Some(Reply { error: flag("error")?, why, on: flag("on")? })
        }
    }

    /// A state's name, for the device's log lines (one a stage, so the next run shows where an offer stopped).
    pub fn state_name(state: u8) -> &'static str {
        match state {
            OFFERED => "offered",
            CHECKING => "checking",
            ASKING => "asking the person",
            STOWED => "stowed",
            REFUSED => "refused",
            CANCELLED => "cancelled",
            GONE => "gone",
            _ => "a state not known",
        }
    }
}

/// A right's code from its name; None for a name outside the vocabulary.
pub fn code(name: &str) -> Option<u8> {
    RIGHTS.iter().position(|r| *r == name).map(|i| i as u8)
}

/// One want: its right, the developer's reason, and the person's answer (granted, and when in Eagle oscillations) once they gave one.
#[derive(Clone, PartialEq, Debug)]
pub struct Want {
    pub right: u8,
    pub reason: String,
    pub answer: Option<(bool, i64)>,
    /// Its marks as the stowed capsule's signed declaration gives them ([`mark`]; the list's nested `marks` section, copied in at the stow): 0 for a want with none, and for a kist stowed before the list held them.
    /// Kept as read, a bit a later build wrote with it.
    pub mark: u8,
    /// The person's answer for while the kist is behind (the list's nested `behind` section; docs/KISTS.md "Asking at use"): granted and when, None while never answered, which is a no.
    pub behind: Option<(bool, i64)>,
}

/// The marks a want may carry in the signed capsule (docs/KISTS.md "Asking at use", the owner, 2026-12-22): bits of one unsigned, a field per marked right in the capsule's `marks` section.
pub mod mark {
    /// Asked at launch: the tap that opens the kist is the gesture that asks.
    pub const LAUNCH: u8 = 1 << 0;
    /// Used while behind: a yes may cover the kist when it is not in front, by the card's second switch.
    pub const BEHIND: u8 = 1 << 1;
    /// Every mark this build reads.
    pub const ALL: u8 = LAUNCH | BEHIND;
}

/// What a capsule declares: its app's name, its wants in slot order, and the marks of those that carry any ([`mark`]: the right, its bits; a want without an entry carries none).
#[derive(Clone, PartialEq, Debug)]
pub struct Decl {
    pub name: String,
    pub wants: Vec<(u8, String)>,
    pub marks: Vec<(u8, u8)>,
}

impl Decl {
    /// The marks of a right ([`mark`]), zero for a want that carries none.
    pub fn mark(&self, right: u8) -> u8 {
        self.marks.iter().find(|m| m.0 == right).map_or(0, |m| m.1)
    }
}

/// The field of the capsule's `kist` section, and of a directory entry, that carries the version.
pub const VERSION: &str = "version";

/// A kist's version: its parts, most significant first, as many as its developer uses (owner, 2026-11-10: "we don't limit the .'s like the major, minor, patch"). Written as one field `version` with a `z` value per part: `z` is VSF's own marker for a version, the one Photon's manifest gives its `major`, `minor` and `patch` in.
///
/// Kept as its developer wrote it (the signed parts); read only thru its significant parts ([`significant`]), so what a person is shown ([`write_version`]) is what is compared. The order (owner, 2026-11-10):
/// - **Leading zero parts mean nothing**: "00000123=123", and 0.1.0 is 1.0.
/// - **The number of parts is the stage, and more parts is newer**: "If I change my clock from ver 12 to ver 1.0 because I think it's ready to go from alpha to beta and then from 45.0 to 1.0.0 when I think it's ready to go mainstream". So 12 < 1.0 < 45.0 < 1.0.0: any two-part version is newer than every one-part version, however large.
/// - **The same number of parts** compares left to right, as numbers.
/// - **Equal** when the significant parts are the same.
#[derive(Clone, Debug, Default)]
pub struct Version(pub Vec<u64>);

/// A version's significant parts: its parts from the first that is not zero; the single part 0 for a version all zeros or with no parts.
pub fn significant(parts: &[u64]) -> &[u64] {
    match parts.iter().position(|&p| p != 0) {
        Some(at) => &parts[at..],
        None => &[0],
    }
}

impl Version {
    /// Its significant parts ([`significant`]): what is shown and what is compared.
    pub fn significant(&self) -> &[u64] {
        significant(&self.0)
    }
}

impl PartialEq for Version {
    fn eq(&self, other: &Version) -> bool {
        self.significant() == other.significant()
    }
}
impl Eq for Version {}

impl Ord for Version {
    fn cmp(&self, other: &Version) -> core::cmp::Ordering {
        let (a, b) = (self.significant(), other.significant());
        a.len().cmp(&b.len()).then_with(|| a.cmp(b))
    }
}
impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Version) -> Option<core::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Version {
    /// A version as a person types it (`0.1.0`): one or more parts of decimal digits, separated by dots. None for anything else: an empty part, a sign, a part past 64 bits.
    pub fn parse(s: &str) -> Option<Version> {
        let mut parts = Vec::new();
        for p in s.split('.') {
            // WHY: `u64::from_str` takes a leading `+`; a version part is digits only.
            if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            parts.push(p.parse().ok()?);
        }
        Some(Version(parts))
    }

    /// The `version` field's values: a `z` per part (usize is 64 bits on every target ferros and its tools build for, so a part is kept whole).
    pub fn values(&self) -> Vec<VsfType> {
        self.0.iter().map(|&p| VsfType::z(p as usize)).collect()
    }

    /// The `version` field's values back, each by its type marker: a value that is not `z`, or no value at all, refuses it.
    pub fn from_values(values: &[VsfType]) -> Result<Version, &'static str> {
        if values.is_empty() {
            return Err("a version with no parts");
        }
        let mut parts = Vec::with_capacity(values.len());
        for v in values {
            match v {
                VsfType::z(n) => parts.push(*n as u64),
                _ => return Err("a version part that is not a version number (z)"),
            }
        }
        Ok(Version(parts))
    }
}

/// A version as a person reads it, in their number base (`f`, tatau; ferros_sys::numbers gives the device's): its significant parts ([`significant`]) joined by dots, leading parts that are zero left out (owner, 2026-11-10: "don't show leading .'s that are 0"), so 0.1.0 reads 1.0 and 0.0.3 reads 3; a version all zeros (or with no parts) reads 0. What is shown is exactly what [`Version`]'s order compares. A part is written whole in the base's digits: decimal for arabic, hexadecimal for hex, dozenal digits for DMS and DLS. It is a name, not a quantity, so DMS's doubling count and DLS's sign and unit do not apply.
pub fn write_version(w: &mut impl core::fmt::Write, f: tatau::Fmt, parts: &[u64]) -> core::fmt::Result {
    for (i, &p) in significant(parts).iter().enumerate() {
        if i > 0 {
            w.write_char('.')?;
        }
        match f.base {
            tatau::Base::Arabic => write!(w, "{p}")?,
            tatau::Base::Hex => write!(w, "{p:X}")?,
            tatau::Base::Dms => tatau::dozenal_whole(w, f.style, p)?,
        }
    }
    Ok(())
}

/// The version a capsule's `kist` section carries; None for a capsule without one (signed before 2026-11-10, or by the bridge without `--version`).
pub fn version_of(capsule: &[u8]) -> Result<Option<Version>, &'static str> {
    match section(capsule, "kist")?.and_then(|s| s.get_field(VERSION).cloned()) {
        Some(f) => Version::from_values(&f.values).map(Some),
        None => Ok(None),
    }
}

/// The field of the capsule's `kist` section, and of a kist's entry, that carries its channel ([`channel`]).
pub const CHANNEL: &str = "channel";

/// A kist build's channel (owner, 2026-11-28: "approve! dev channel needs built and tested anyway"; docs/KISTS.md "The development channel"): a typed unsigned field `channel` in the capsule's signed declaration, so the signer says what a build is and nothing that only lists it can relist a development build as a release.
/// A capsule or an entry without the field is a release. The same signatures and checks hold for both: only the directory's listing (the newest per kist per channel) and the device's offer differ.
pub mod channel {
    /// A release build: what every device is offered.
    pub const RELEASE: u8 = 0;
    /// A development build: offered only to a device that follows that kist's development builds.
    pub const DEVELOPMENT: u8 = 1;
}

/// A `channel` field's value, by its type marker: an unsigned, and one of the channels this build knows ([`channel`]). Anything else refuses it: a build this one cannot place is never taken for a release.
pub fn channel_value(values: &[VsfType]) -> Result<u8, &'static str> {
    match values.first().and_then(|v| v.as_u64()) {
        Some(c) if c == channel::RELEASE as u64 || c == channel::DEVELOPMENT as u64 => Ok(c as u8),
        Some(_) => Err("a channel this build does not know"),
        None => Err("a channel that is not an unsigned number"),
    }
}

/// The channel a capsule's signed declaration gives it (`kist`'s `channel`): [`channel::RELEASE`] for a capsule without the field.
pub fn channel_of(capsule: &[u8]) -> Result<u8, &'static str> {
    match section(capsule, "kist")?.and_then(|s| s.get_field(CHANNEL).cloned()) {
        Some(f) => channel_value(&f.values),
        None => Ok(channel::RELEASE),
    }
}

/// Which listed version of a stowed kist to offer as its update (docs/KISTS.md "The development channel"), from the directory's entries of that kist (`listed`: each its index, version, channel and capsule; any channel) and whether this device follows its development builds (`follow`).
/// - **Weighed**: the releases, and the development builds only while following; of those the newest by its signed version ([`Version`]'s order), a release where a development build has the same version.
/// - **Offered** when it is not the capsule stowed and it is newer than the stowed version (one stowed before versions takes any).
/// - **The hop back**: a development build stowed on a device that no longer follows is offered the release even when the release is older, the person's own choice to go back.
pub fn update_of<'a>(listed: impl IntoIterator<Item = (usize, &'a Version, u8, &'a [u8; 32])>, stowed: &Kist, follow: bool) -> Option<usize> {
    let mut best: Option<(usize, &Version, u8, &[u8; 32])> = None;
    for l in listed {
        if l.2 != channel::RELEASE && !(follow && l.2 == channel::DEVELOPMENT) {
            continue;
        }
        if best.is_none_or(|b| l.1 > b.1 || (l.1 == b.1 && l.2 == channel::RELEASE)) {
            best = Some(l);
        }
    }
    let (at, version, _, capsule) = best?;
    if *capsule == stowed.capsule {
        return None;
    }
    let back = stowed.channel == channel::DEVELOPMENT && !follow;
    (back || stowed.version.as_ref().is_none_or(|v| version > v)).then_some(at)
}

/// One stowed kist in the person's list.
#[derive(Clone, PartialEq, Debug)]
pub struct Kist {
    pub capsule: [u8; 32],
    pub developer: [u8; 32],
    pub option: [u8; 32],
    pub name: String,
    pub wants: Vec<Want>,
    /// Where the capsule was fetched from (`source`, a VSF URL `nu`): a restore on another device, or after a reset, fetches it there again (payloads/kists). None for a capsule that came another way (the bridge).
    pub source: Option<String>,
    /// When this kist was stowed or updated (the stored field `installed`, its name from before the word was stow; Eagle oscillations; 0 unknown, as a list from before 2026-11-10): the stamp of its fact in the person's space (ferros_space), so a stow after an unstow wins over the unstow's tombstone.
    pub stowed: i64,
    /// The stowed capsule's version as its signed declaration gives it (`version`, a `z` per part, kept as written; since 2026-11-10): what the Kists page compares a listed version against, so it offers an update only when the listed one is newer. None for a kist stowed before versions, or from a capsule without one: any listed version is newer.
    pub version: Option<Version>,
    /// The stowed capsule's channel as its signed declaration gives it (`channel`, an unsigned; [`channel`], since 2026-11-28): [`channel::RELEASE`] for a kist stowed before channels or from a capsule without one. Written only for a development build. Set by the stower from the capsule on this device at a stow and a restore, never carried by the person's space: it is the capsule's, which every device reads for itself. What the hop back ([`update_of`]) knows a development build by.
    pub channel: u8,
    /// Whether it may ask again for a right the person refused, and when they chose (the stored field `ask_again`, an unsigned and an Eagle time as a want's answer is; owner, 2026-12-11; [`ask`]). None while they never chose: it may. The person's, kept in their space (ferros_space), so it holds on every device of theirs.
    pub again: Option<(bool, i64)>,
    /// The content identity of the icon its capsule carries (the stored field `icon`, an `hp`: [`icon_hp`], the BLAKE3 of the capsule's signed `icon` section; owner, 2026-12-12, icons ahead of capsules). None for a capsule without an icon, and for an entry no device holding the capsule has written since (a list from before). Set by the stower from the capsule it holds, at a stow, an update and a restore, and carried by the person's space (ferros_space), so a device that has the list and not yet the capsule can ask the person's other devices for the icon alone and check what comes against this hash.
    pub icon: Option<ferros_thing::Hp>,
    /// The entry's fields this build does not read ([`Unread`]), each placed by how many of its wants came before it: a want of a right named after this build keeps its place in the slot order, its reason and the person's answer untouched.
    pub unread: Vec<Unread>,
    /// The fields of its nested `marks` and `behind` sections this build cannot place (a right named after it was built, a right that is no want of this entry, a value it does not read), kept as read and written back in their section.
    pub stray_marks: Vec<Unread>,
    pub stray_behind: Vec<Unread>,
}

/// A field of the person's list this build does not read: a want or an answer of a right named after it was built, or a field a later build adds.
/// Kept as it was read and written back where it was, so every rewrite of the list carries it untouched; nothing is ever re-derived from this build's own [`RIGHTS`] (2026-11-13, on the 8a: a stower built before `be_you` and `people` rewrote the list at an unstow, Photon's entry rebuilt from its own vocabulary lost both wants, and the person's space took the answers as removed).
#[derive(Clone, PartialEq, Debug)]
pub struct Unread {
    /// How many of the fields this build reads in its place came before it when it was read: in a `kist` section its wants, in `kept` its answers, in `defaults` its rights, in a `pin` its fields.
    /// It is written back after as many, so a want keeps its place among the wants (the slot order) whatever else of the entry changed.
    pub after: usize,
    pub name: String,
    pub values: Vec<VsfType>,
}

/// A section of the person's list this build does not read, kept whole and written back after the rest.
#[derive(Clone, PartialEq, Debug)]
pub struct UnreadSection {
    pub name: String,
    pub fields: Vec<(String, Vec<VsfType>)>,
}

/// The fields of a `kist` entry this build reads besides its wants (each a right of [`RIGHTS`]): any other name is a field of a later build, carried as [`Unread`].
const KIST_FIELDS: [&str; 12] = ["capsule", "developer", "option", "name", "source", "installed", VERSION, CHANNEL, ASK_AGAIN, ICON, MARKS, BEHIND];

/// The nested section of a `kist` entry that holds the person's answers for while the kist is behind (owner, 2026-12-22, of this form: "Yes to the form"): a field per right answered, named by the right, the answer (1 or 0) and when, as a want's own answer is written. No field is never answered, a no.
/// Beside it the nested [`MARKS`] section, a field per marked right as the signed capsule carries them. Neither widens a want's own values, so no reader tells a first answer from a second by its place.
const BEHIND: &str = "behind";

/// The field of a `kist` and of a `kept` section that says whether the kist may ask again for a refused right ([`Kist::again`]): 1 or 0, then when the person chose.
const ASK_AGAIN: &str = "ask_again";

/// The person's choice a field holds, as a want's answer and `ask_again` write it: the unsigned (1 or 0) and the Eagle time, each by its type marker. None when it holds no unsigned.
fn chosen(f: &vsf::VsfField) -> Option<(bool, i64)> {
    let (mut on, mut when) = (None, 0i64);
    for v in &f.values {
        if let VsfType::e(_) = v {
            when = v.as_eagle().unwrap_or(0);
        } else if let Some(n) = v.as_u64() {
            on = Some(n == 1);
        }
    }
    on.map(|o| (o, when))
}

/// The fields of a section as this build writes them (`known`, in order), with the ones it did not read put back where they were: each after as many of `known` as came before it when read, and the rest at the end.
fn interleave(s: &mut VsfSection, known: Vec<vsf::VsfField>, unread: &[Unread]) {
    let mut u = unread.iter().peekable();
    for (i, f) in known.into_iter().enumerate() {
        while let Some(x) = u.next_if(|x| x.after <= i) {
            s.fields.push(vsf::VsfField::with_values(x.name.clone(), x.values.clone()));
        }
        s.fields.push(f);
    }
    for x in u {
        s.fields.push(vsf::VsfField::with_values(x.name.clone(), x.values.clone()));
    }
}

/// The answer an unread field holds, as a kept answer writes it (the unsigned, then the Eagle time); None when it holds no unsigned and Eagle time, as every answered want writes them.
fn answered(f: &Unread) -> Option<Vec<VsfType>> {
    let when = f.values.iter().find(|v| matches!(v, VsfType::e(_)))?;
    let answer = f.values.iter().find(|v| !matches!(v, VsfType::e(_)) && v.as_string().is_none() && v.as_u64().is_some())?;
    Some(alloc::vec![answer.clone(), when.clone()])
}

/// The answers of a kist the person unstowed, kept in their list (a section `kept`: `developer`, `option`, then a field per right answered, the answer and when), so stowing the same kist again finds them and asks nothing (owner, 2026-11-07: "asked once, ever").
#[derive(Clone, PartialEq, Debug)]
pub struct Kept {
    pub developer: [u8; 32],
    pub option: [u8; 32],
    /// Each answer: (right, granted, when).
    pub answers: Vec<(u8, bool, i64)>,
    /// Whether it may ask again for a refused right, as the person chose ([`Kist::again`]): kept with the answers, so a stow again finds it.
    pub again: Option<(bool, i64)>,
    /// The answers of rights this build cannot name ([`Unread`], placed by how many answers came before each), kept for the build that can.
    pub unread: Vec<Unread>,
}

impl Kept {
    /// Whether nothing of the person's is kept here any more: the section goes from the list.
    pub fn empty(&self) -> bool {
        self.answers.is_empty() && self.again.is_none() && self.unread.is_empty()
    }
}

/// A developer the person trusted on first stow (owner, 2026-11-10): the commitment of the key bundle (`fgtw::pq::KeyBundle::commit`, every scheme) that developer's first kist carried, kept in their list (a section `pin`: `developer` ke, `bundle` hp, `name` a when the kist named its developer, `pinned` e), so it follows them to every device of theirs. Every later kist or update from that developer key must carry a bundle with the same commitment. An unstow keeps it, as it keeps answers.
#[derive(Clone, PartialEq, Debug)]
pub struct Pin {
    /// The developer's Ed25519 key, as the capsule's header and the kist's identity name it.
    pub developer: [u8; 32],
    /// The commitment of the bundle first seen for it.
    pub bundle: [u8; 32],
    /// The developer's name as their first kist gave it (its declaration's `developer`), for the person's words; None when it gave none.
    pub name: Option<String>,
    /// When it was pinned (Eagle oscillations): its fact's stamp in the person's space.
    pub pinned: i64,
    /// Its fields this build does not read ([`Unread`], placed by how many of its own came before each).
    pub unread: Vec<Unread>,
}

/// The person's list: their defaults (bit k: right k starts on at the first-launch question), their kists, the answers of the kists they unstowed, and the developers they trusted on first stow.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Kists {
    pub defaults: u32,
    pub kists: Vec<Kist>,
    pub kept: Vec<Kept>,
    pub pins: Vec<Pin>,
    /// The defaults of rights this build cannot name ([`Unread`], after its own).
    pub unread_defaults: Vec<Unread>,
    /// The sections this build does not read, written back after the rest.
    pub unread: Vec<UnreadSection>,
}

/// What [`Kists::trust`] found for a developer's bundle.
#[derive(Clone, PartialEq, Debug)]
pub enum Trust {
    /// No pin yet: this is the developer's first kist here, and the bundle is now pinned (the list must be written for it to hold).
    First,
    /// The pin's own bundle.
    Same,
    /// Another bundle is pinned for this developer key: the kist is refused. The pin as it stands, for its words.
    Other(Pin),
}

/// A section of a VSF file by its table of contents, parsed alone: a capsule's code (tens of megabytes) is never read to find its declaration.
fn section(file: &[u8], name: &str) -> Result<Option<VsfSection>, &'static str> {
    let (header, _) = VsfHeader::decode(file).map_err(|_| "not a VSF file")?;
    let Some(entry) = header.fields.iter().find(|f| f.name == name) else { return Ok(None) };
    let mut at = entry.offset_bytes;
    // WHY: the offset is the file's own; one past its end has no section to parse.
    if at >= file.len() {
        return Err("a section past the file's end");
    }
    VsfSection::parse(file, &mut at).map(Some).map_err(|_| "a section that does not parse")
}

/// The wants of a `wants` section in order: each field's name a right of the vocabulary, its value the reason. A name outside it, a right twice or a reason that is not text refuses the whole declaration.
fn wants_of(s: &VsfSection) -> Result<Vec<(u8, String)>, &'static str> {
    let mut out: Vec<(u8, String)> = Vec::with_capacity(s.fields.len());
    for f in &s.fields {
        let c = code(&f.name).ok_or("a want outside the rights' vocabulary")?;
        if out.iter().any(|w| w.0 == c) {
            return Err("a right wanted twice");
        }
        let reason = f.values.iter().find_map(|v| v.as_string()).ok_or("a want without its reason")?;
        out.push((c, String::from(reason)));
    }
    Ok(out)
}

/// The declaration a signed capsule carries (its `kist` and `wants` sections; a capsule without them is a kist that wants nothing, named "kist"). The signature is the gate's to check (the kernel's, or the stower's before it writes the list): this only reads.
pub fn declaration(capsule: &[u8]) -> Result<Decl, &'static str> {
    let name = section(capsule, "kist")?.and_then(|s| s.text("name").map(String::from)).unwrap_or_else(|| String::from("kist"));
    let wants = match section(capsule, "wants")? {
        Some(s) => wants_of(&s)?,
        None => Vec::new(),
    };
    let marks = match section(capsule, MARKS)? {
        Some(s) => marks_of(&s, &wants)?,
        None => Vec::new(),
    };
    Ok(Decl { name, wants, marks })
}

/// The capsule's section that carries its wants' marks.
pub const MARKS: &str = "marks";

/// The marks of a `marks` section: each field's name a right the capsule wants and the person is asked for, its value the unsigned of its bits ([`mark`]). A right not wanted, never asked or marked twice, a value that is not an unsigned, no bit or a bit this build does not read refuses the whole declaration.
/// A build from before 2026-12-22 never reads the section: it runs such a kist as it ran any, its marked wants as the others.
fn marks_of(s: &VsfSection, wants: &[(u8, String)]) -> Result<Vec<(u8, u8)>, &'static str> {
    let mut out: Vec<(u8, u8)> = Vec::with_capacity(s.fields.len());
    for f in &s.fields {
        let c = code(&f.name).filter(|c| asked_right(*c) && wants.iter().any(|w| w.0 == *c)).ok_or("a mark on a right the kist is not asked for")?;
        if out.iter().any(|m| m.0 == c) {
            return Err("a right marked twice");
        }
        let bits = f.values.iter().find_map(|v| v.as_u64()).ok_or("a mark that is not an unsigned")?;
        // WHY: the bits are the capsule's own. PROOF: without it a bit of a later build would be dropped in silence, and a kist would run under marks its developer did not sign.
        if bits == 0 || bits & !(mark::ALL as u64) != 0 {
            return Err("a mark this build does not read");
        }
        out.push((c, bits as u8));
    }
    Ok(out)
}

/// The `marks` section a capsule's declaration adds after `wants`, for the signer, or None for a kist whose wants carry no mark.
pub fn marks_section(d: &Decl) -> Option<VsfSection> {
    if d.marks.is_empty() {
        return None;
    }
    let mut s = VsfSection::new(MARKS);
    for (c, bits) in &d.marks {
        s.add_field(RIGHTS[*c as usize], VsfType::u(*bits as usize, false));
    }
    Some(s)
}

/// Just the codes of a capsule's wants, in slot order (the kernel's check at launch).
pub fn want_codes(capsule: &[u8]) -> Result<Vec<u8>, &'static str> {
    Ok(declaration(capsule)?.wants.into_iter().map(|w| w.0).collect())
}

/// The developer's key (the header's `ke`) and the option (the `kist` section's `option`, `hR`): the kist's identity across its versions. Until 2026-11-10 the option rode in the header's provenance hash, which every VSF reader then called tampered (it is the content's BLAKE3 by definition); a capsule that carries it there is not read.
pub fn identity(capsule: &[u8]) -> Result<([u8; 32], [u8; 32]), &'static str> {
    let (h, _) = VsfHeader::decode(capsule).map_err(|_| "not a VSF file")?;
    let developer = match &h.signer_pubkey {
        Some(VsfType::ke(k)) if k.len() == 32 => k[..].try_into().unwrap(),
        _ => return Err("no Ed25519 developer key"),
    };
    let option = option_of(capsule)?.ok_or("no kist option")?;
    Ok((developer, option))
}

/// The `kist` section's `option` (`hR`, 32 bytes), or None for a capsule with no kist section or no option in it.
pub fn option_of(capsule: &[u8]) -> Result<Option<[u8; 32]>, &'static str> {
    Ok(section(capsule, "kist")?.and_then(|s| s.get_field("option").and_then(|f| f.values.first()).and_then(|v| match v {
        VsfType::hR(o) if o.len() == 32 => Some(o[..].try_into().unwrap()),
        _ => None,
    })))
}

/// The developer's name, when the capsule's `kist` section carries one (`developer`, `a`): what the kist directory shows beside the key (tools/kistcat), and the name a pin keeps for the person's words. `capsule::unsigned` writes it when the signer gives one; a capsule without it is named by its key alone.
pub fn developer_name_of(capsule: &[u8]) -> Result<Option<String>, &'static str> {
    Ok(section(capsule, "kist")?.and_then(|s| s.get_field("developer").and_then(|f| f.values.iter().find_map(|v| match v {
        VsfType::a(t) => Some(String::from(t.as_str())),
        _ => None,
    }))))
}

/// The sections a capsule's declaration adds, for the signer (ferros-bridge `capsule --kist`): `kist` with the name, `wants` with a field per want, or no `wants` at all for a kist that wants nothing (2026-11-10: an empty section was written and did not parse back, so the clock's capsule could not be stowed; a capsule without one already reads as wanting nothing).
pub fn declaration_sections(d: &Decl, option: Option<[u8; 32]>) -> (VsfSection, Option<VsfSection>) {
    let mut k = VsfSection::new("kist");
    k.add_field("name", VsfType::a(vsf::Ascii::checked("name", d.name.clone())));
    // The kist's identity across versions (ORACLE.md §5: minted once by the developer, kept), as its own field: the header's `hp` stays the content's provenance.
    if let Some(o) = option {
        k.add_field("option", VsfType::hR(o.to_vec()));
    }
    if d.wants.is_empty() {
        return (k, None);
    }
    let mut w = VsfSection::new("wants");
    for (c, reason) in &d.wants {
        w.add_field(RIGHTS[*c as usize], VsfType::a(vsf::Ascii::checked("reason", reason.clone())));
    }
    (k, Some(w))
}

/// The capsule's section that carries its icon.
pub const ICON: &str = "icon";

/// A kist's icon, in the one icon format (owner, 2026-11-20: "the exact same format and process as the Photon avatars so we have a consistent 256x256 g2t ... icon everywhere. friends, kists, except for pucks of course"): a Photon avatar's picture, an AV1 key frame of 256 x 256, 8 bits, VSF YCbCr 4:2:0, and what its codes mean, `g2t` (VSF RGB gamma2tanh, light above diffuse white kept) or gamma 2 (untagged).
///
/// In the capsule it is the section `icon`, after the code (so the first 64 KiB the stower keeps and the kernel reads the code's header from are untouched), signed with the rest, so a kist's look is its developer's and nothing on the way can swap it. Its fields are vsf's flat image section's, `pixels` (`v'a'`) and `encoding` (`a`, absent for gamma 2), so the icon document tools/app-icons makes ([`icon_document`]) and the capsule carry the same fields. Read from the capsule by its table of contents, as the declaration is ([`icon_of`]); the person's list does not carry it.
///
/// An icon is VSF RGB (owner, 2026-12-13: "OS sees anything unlabelled and knows its g2 VSF RGB? and all HDR images are tagged g2t VSF RGB and there's ZERO sRGB code in ferros"): the section names no primaries, or `vsf` (Kūaha's and Aemulus's say it, from 2026-11-24, when silence meant a source's sRGB numbers that a device converted). Any other primaries are refused, `srgb` among them: a picture from another space is converted where its icon is made, on the host (tools/app-icons).
#[derive(Clone, PartialEq, Debug)]
pub struct Icon {
    pub av1: Vec<u8>,
    pub encoding: vsf::visual::Encoding,
    /// `vsf` when the section says so; None when it names none, which is VSF RGB too.
    pub primaries: Option<vsf::visual::Primaries>,
}

/// An icon from a section holding `pixels` (`v'a'`) and, unless gamma 2, `encoding` (`a`): AV1 alone, and only VSF's own encodings (an icon is VSF RGB).
fn icon_from(s: &VsfSection) -> Result<Icon, &'static str> {
    let av1 = match s.get_field("pixels").and_then(|f| f.values.first()) {
        Some(VsfType::v(b'a', a)) if !a.is_empty() => a.clone(),
        _ => return Err("an icon without its AV1 picture"),
    };
    let encoding = match s.get_field("encoding").and_then(|f| f.values.first()) {
        None => vsf::visual::Encoding::Gamma2,
        Some(VsfType::a(t)) => match vsf::visual::Encoding::parse(t.as_str()) {
            Ok(e) if e.is_vsf() => e,
            _ => return Err("an icon whose encoding is not VSF RGB's own"),
        },
        Some(_) => return Err("an icon's encoding that is not text"),
    };
    let primaries = match s.get_field("primaries").and_then(|f| f.values.first()) {
        None => None,
        Some(VsfType::a(t)) => match vsf::visual::Primaries::parse(t.as_str()) {
            Ok(p @ vsf::visual::Primaries::Vsf) => Some(p),
            _ => return Err("an icon whose primaries are not VSF RGB's: a picture from another space is converted where its icon is made"),
        },
        Some(_) => return Err("an icon's primaries that are not text"),
    };
    Ok(Icon { av1, encoding, primaries })
}

/// The icon a capsule carries (its `icon` section), or None for a capsule without one.
pub fn icon_of(capsule: &[u8]) -> Result<Option<Icon>, &'static str> {
    section(capsule, ICON)?.as_ref().map(icon_from).transpose()
}

/// The content identity (`hp`) of the icon a capsule carries: the BLAKE3 of its `icon` section's bytes as the capsule holds them, signed with the rest (ferros_thing `icon`), or None for a capsule without one. What the deck and the display know the icon by: the same icon in two builds of a kist is one icon, decoded once.
pub fn icon_hp(capsule: &[u8]) -> Result<Option<ferros_thing::Hp>, &'static str> {
    let Some((at, len)) = icon_span(capsule)? else { return Ok(None) };
    // WHY `get`: the span is the file's own table of contents; one past its end is no icon.
    icon_section_hp(capsule.get(at..at.checked_add(len).ok_or("a section past the file's end")?).ok_or("a section past the file's end")?).map(Some)
}

/// Where a capsule's `icon` section lies (offset and length, by its table of contents), read from its first bytes alone (the header: the stower reads the section itself from the vault, never the whole capsule); None for a capsule without one.
pub fn icon_span(head: &[u8]) -> Result<Option<(usize, usize)>, &'static str> {
    let (header, _) = VsfHeader::decode(head).map_err(|_| "not a VSF file")?;
    Ok(header.fields.iter().find(|f| f.name == ICON).map(|e| (e.offset_bytes, e.size_bytes)))
}

/// An `icon` section's content identity: the bytes of the section as the capsule holds them, from the start of its span ([`icon_span`]) to where it parses to, once they read as an icon; a section that is no icon has none.
pub fn icon_section_hp(span: &[u8]) -> Result<ferros_thing::Hp, &'static str> {
    icon_section_read(span).map(|(hp, _)| hp)
}

/// An `icon` section read from its span: its content identity ([`icon_section_hp`]) and the icon (its AV1 and encoding), for the decoder at stow.
pub fn icon_section_read(span: &[u8]) -> Result<(ferros_thing::Hp, Icon), &'static str> {
    let mut end = 0;
    // The table of contents names it (`icon_span`); its fields say whether it is an icon.
    let icon = icon_from(&VsfSection::parse(span, &mut end).map_err(|_| "a section that does not parse")?)?;
    Ok((ferros_thing::icon(&span[..end]), icon))
}

/// An icon from its own document (tools/app-icons `icon`: a complete VSF file, vsf's flat image section `image`).
pub fn icon_document(doc: &[u8]) -> Result<Icon, &'static str> {
    icon_from(&section(doc, "image")?.ok_or("no `image` section")?)
}

/// The capsule's `icon` section for an icon.
pub fn icon_section(icon: &Icon) -> VsfSection {
    let mut s = VsfSection::new(ICON);
    s.add_field("pixels", VsfType::v(b'a', icon.av1.clone()));
    // Untagged is gamma 2 (vsf's rule), so only another encoding is written.
    if icon.encoding != vsf::visual::Encoding::Gamma2 {
        s.add_field("encoding", VsfType::a(vsf::Ascii::checked("encoding", String::from(icon.encoding.as_str()))));
    }
    if let Some(p) = icon.primaries {
        s.add_field("primaries", VsfType::a(vsf::Ascii::checked("primaries", String::from(p.as_str()))));
    }
    s
}

impl Kists {
    /// The person's list from its document; an empty list for a document that does not parse (a list never written reads as none stowed).
    pub fn parse(doc: &[u8]) -> Result<Kists, &'static str> {
        let (header, end) = VsfHeader::decode(doc).map_err(|_| "not a VSF file")?;
        let sections = header.sections(doc, end).map_err(|_| "sections that do not parse")?;
        let mut out = Kists::default();
        for s in &sections {
            match s.name.as_str() {
                "defaults" => {
                    let mut known = 0;
                    for f in &s.fields {
                        let Some(c) = code(&f.name) else {
                            out.unread_defaults.push(Unread { after: known, name: f.name.clone(), values: f.values.clone() });
                            continue;
                        };
                        known += 1;
                        if f.values.first().and_then(|v| v.as_u64()) == Some(1) {
                            out.defaults |= 1 << c;
                        }
                    }
                }
                "kist" => {
                    let (Some(capsule), Some(developer), Some(option)) = (s.bytes32("capsule"), s.bytes32("developer"), s.bytes32("option")) else {
                        return Err("a kist without its capsule or identity");
                    };
                    let name = String::from(s.text("name").unwrap_or("kist"));
                    // Each by its type marker: the source a URL (`nu`), when it was stowed an Eagle time.
                    let source = s.get_field("source").and_then(|f| f.values.first()).and_then(|v| match v {
                        VsfType::nu(u) => Some(u.clone()),
                        _ => None,
                    });
                    let stowed = s.get_field("installed").and_then(|f| f.values.first()).and_then(|v| v.as_eagle()).unwrap_or(0);
                    let mut wants = Vec::new();
                    let mut unread = Vec::new();
                    for f in &s.fields {
                        let Some(right) = code(&f.name) else {
                            if !KIST_FIELDS.contains(&f.name.as_str()) {
                                unread.push(Unread { after: wants.len(), name: f.name.clone(), values: f.values.clone() });
                            }
                            continue;
                        };
                        // Each value by its type marker (AGENT.md): the text is the reason, the unsigned the answer, the Eagle time when.
                        let mut reason = String::new();
                        let (mut answer, mut when) = (None, 0i64);
                        for v in &f.values {
                            if let Some(t) = v.as_string() {
                                reason = String::from(t);
                            } else if let VsfType::e(_) = v {
                                when = v.as_eagle().unwrap_or(0);
                            } else if let Some(n) = v.as_u64() {
                                answer = Some(n == 1);
                            }
                        }
                        wants.push(Want { right, reason, answer: answer.map(|a| (a, when)), mark: 0, behind: None });
                    }
                    // The nested sections, each field by its name (the right) and each value by its type marker: a mark is one unsigned, an answer for behind an unsigned and an Eagle time.
                    let (mut stray_marks, mut stray_behind) = (Vec::new(), Vec::new());
                    for f in s.nested_section(MARKS).map_or(&[][..], |n| &n.fields[..]) {
                        // WHY `try_from`: the value is the document's; one past a byte is no mark this form holds, and is kept as read.
                        let bits = f.values.iter().find_map(|v| v.as_u64()).and_then(|b| u8::try_from(b).ok());
                        match (code(&f.name).and_then(|r| wants.iter_mut().find(|w| w.right == r)), bits) {
                            (Some(w), Some(b)) => w.mark = b,
                            _ => stray_marks.push(Unread { after: 0, name: f.name.clone(), values: f.values.clone() }),
                        }
                    }
                    for f in s.nested_section(BEHIND).map_or(&[][..], |n| &n.fields[..]) {
                        let (mut answer, mut when) = (None, 0i64);
                        for v in &f.values {
                            if let VsfType::e(_) = v {
                                when = v.as_eagle().unwrap_or(0);
                            } else if let Some(n) = v.as_u64() {
                                answer = Some(n == 1);
                            }
                        }
                        match (code(&f.name).and_then(|r| wants.iter_mut().find(|w| w.right == r)), answer) {
                            (Some(w), Some(a)) => w.behind = Some((a, when)),
                            _ => stray_behind.push(Unread { after: 0, name: f.name.clone(), values: f.values.clone() }),
                        }
                    }
                    let version = match s.get_field(VERSION) {
                        Some(f) => Some(Version::from_values(&f.values)?),
                        None => None,
                    };
                    // Any channel number a later build wrote is kept as it is (the update rule takes only development for one).
                    // WHY `try_from`: the value is the document's; one that is no unsigned or past a byte refuses the list, as a version that does not read does.
                    let channel = match s.get_field(CHANNEL) {
                        Some(f) => f.values.first().and_then(|v| v.as_u64()).and_then(|c| u8::try_from(c).ok()).ok_or("a kist's channel that is not a channel number")?,
                        None => channel::RELEASE,
                    };
                    let again = s.get_field(ASK_AGAIN).and_then(chosen);
                    // By its type marker: the icon's content identity is an `hp`; a field that holds none names no icon.
                    let icon = s.get_field(ICON).and_then(|f| f.values.first()).and_then(|v| ferros_thing::Hp::from_vsf(v).ok());
                    out.kists.push(Kist { capsule, developer, option, name, wants, source, stowed, version, channel, again, icon, unread, stray_marks, stray_behind });
                }
                "kept" => {
                    let (Some(developer), Some(option)) = (s.bytes32("developer"), s.bytes32("option")) else {
                        return Err("kept answers without their kist's identity");
                    };
                    let mut answers = Vec::new();
                    let mut unread = Vec::new();
                    for f in &s.fields {
                        let Some(right) = code(&f.name) else {
                            if f.name != "developer" && f.name != "option" && f.name != ASK_AGAIN {
                                unread.push(Unread { after: answers.len(), name: f.name.clone(), values: f.values.clone() });
                            }
                            continue;
                        };
                        let (mut answer, mut when) = (None, 0i64);
                        for v in &f.values {
                            if let VsfType::e(_) = v {
                                when = v.as_eagle().unwrap_or(0);
                            } else if let Some(n) = v.as_u64() {
                                answer = Some(n == 1);
                            }
                        }
                        if let Some(a) = answer {
                            answers.push((right, a, when));
                        }
                    }
                    let again = s.get_field(ASK_AGAIN).and_then(chosen);
                    out.kept.push(Kept { developer, option, answers, again, unread });
                }
                "pin" => {
                    // Each by its type marker: the developer's key `ke`, the bundle's commitment `hp`. WHY `try_from`: the lengths are the document's; it refuses any but 32 bytes rather than reading past them.
                    let developer = s.get_field("developer").and_then(|f| f.values.iter().find_map(|v| match v {
                        VsfType::ke(k) => <[u8; 32]>::try_from(k.as_slice()).ok(),
                        _ => None,
                    }));
                    let bundle = s.get_field("bundle").and_then(|f| f.values.iter().find_map(|v| match v {
                        VsfType::hp(h) => <[u8; 32]>::try_from(h.as_slice()).ok(),
                        _ => None,
                    }));
                    let (Some(developer), Some(bundle)) = (developer, bundle) else { return Err("a pin without its developer or bundle") };
                    let name = s.get_field("name").and_then(|f| f.values.iter().find_map(|v| match v {
                        VsfType::a(t) => Some(String::from(t.as_str())),
                        _ => None,
                    }));
                    let pinned = s.get_field("pinned").and_then(|f| f.values.first()).and_then(|v| v.as_eagle()).unwrap_or(0);
                    if out.pins.iter().any(|p| p.developer == developer) {
                        return Err("a developer pinned twice");
                    }
                    let mut unread = Vec::new();
                    let mut known = 0;
                    for f in &s.fields {
                        if ["developer", "bundle", "name", "pinned"].contains(&f.name.as_str()) {
                            known += 1;
                        } else {
                            unread.push(Unread { after: known, name: f.name.clone(), values: f.values.clone() });
                        }
                    }
                    out.pins.push(Pin { developer, bundle, name, pinned, unread });
                }
                _ => out.unread.push(UnreadSection { name: s.name.clone(), fields: s.fields.iter().map(|f| (f.name.clone(), f.values.clone())).collect() }),
            }
        }
        Ok(out)
    }

    /// The list as a complete VSF document stamped `now` (Eagle oscillations), with its provenance hash.
    pub fn build(&self, now: i64) -> Result<Vec<u8>, String> {
        let mut d = VsfSection::new("defaults");
        let known = RIGHTS.iter().enumerate().map(|(c, r)| vsf::VsfField::with_values(*r, alloc::vec![VsfType::u((self.defaults >> c & 1) as usize, false)])).collect();
        interleave(&mut d, known, &self.unread_defaults);
        let mut b = vsf::VsfBuilder::new().creation_time_oscillations(now).provenance_only().add_section_direct(d);
        for k in &self.kists {
            let mut s = VsfSection::new("kist");
            s.add_field("capsule", VsfType::hb(k.capsule.to_vec()));
            s.add_field("developer", VsfType::ke(k.developer.to_vec()));
            s.add_field("option", VsfType::hp(k.option.to_vec()));
            s.add_field("name", VsfType::a(vsf::Ascii::checked("name", k.name.clone())));
            if let Some(u) = &k.source {
                s.add_field("source", VsfType::nu(u.clone()));
            }
            if k.stowed != 0 {
                s.add_field("installed", VsfType::e(EtType::e6(k.stowed)));
            }
            if let Some(v) = k.version.as_ref().filter(|v| !v.0.is_empty()) {
                s.add_field_multi(VERSION, v.values());
            }
            if k.channel != channel::RELEASE {
                s.add_field(CHANNEL, VsfType::u(k.channel as usize, false));
            }
            // Written only once the person chose: a list from before reads as "it may", and says so by holding nothing.
            if let Some((on, when)) = k.again {
                s.add_field_multi(ASK_AGAIN, alloc::vec![VsfType::u(on as usize, false), VsfType::e(EtType::e6(when))]);
            }
            if let Some(hp) = &k.icon {
                s.add_field(ICON, hp.to_vsf());
            }
            let wants = k
                .wants
                .iter()
                .map(|w| {
                    let mut values = alloc::vec![VsfType::a(vsf::Ascii::checked("reason", w.reason.clone()))];
                    if let Some((granted, when)) = w.answer {
                        values.push(VsfType::u(granted as usize, false));
                        values.push(VsfType::e(EtType::e6(when)));
                    }
                    vsf::VsfField::with_values(RIGHTS[w.right as usize], values)
                })
                .collect();
            interleave(&mut s, wants, &k.unread);
            // The nested sections, written only when they hold something: a list from before reads as no marks and no answers for behind, and says so by holding neither.
            let mut marks = VsfSection::new(MARKS);
            for w in k.wants.iter().filter(|w| w.mark != 0) {
                marks.add_field(RIGHTS[w.right as usize], VsfType::u(w.mark as usize, false));
            }
            let mut behind = VsfSection::new(BEHIND);
            for w in &k.wants {
                if let Some((granted, when)) = w.behind {
                    behind.add_field_multi(RIGHTS[w.right as usize], alloc::vec![VsfType::u(granted as usize, false), VsfType::e(EtType::e6(when))]);
                }
            }
            for (n, stray) in [(&mut marks, &k.stray_marks), (&mut behind, &k.stray_behind)] {
                for x in stray {
                    n.fields.push(vsf::VsfField::with_values(x.name.clone(), x.values.clone()));
                }
            }
            for n in [marks, behind] {
                if !n.fields.is_empty() {
                    s.add_nested_section(n);
                }
            }
            b = b.add_section_direct(s);
        }
        for k in &self.kept {
            let mut s = VsfSection::new("kept");
            s.add_field("developer", VsfType::ke(k.developer.to_vec()));
            s.add_field("option", VsfType::hp(k.option.to_vec()));
            if let Some((on, when)) = k.again {
                s.add_field_multi(ASK_AGAIN, alloc::vec![VsfType::u(on as usize, false), VsfType::e(EtType::e6(when))]);
            }
            let answers = k.answers.iter().map(|(right, granted, when)| vsf::VsfField::with_values(RIGHTS[*right as usize], alloc::vec![VsfType::u(*granted as usize, false), VsfType::e(EtType::e6(*when))])).collect();
            interleave(&mut s, answers, &k.unread);
            b = b.add_section_direct(s);
        }
        for p in &self.pins {
            let mut s = VsfSection::new("pin");
            let mut known = alloc::vec![vsf::VsfField::with_values("developer", alloc::vec![VsfType::ke(p.developer.to_vec())]), vsf::VsfField::with_values("bundle", alloc::vec![VsfType::hp(p.bundle.to_vec())])];
            if let Some(n) = &p.name {
                known.push(vsf::VsfField::with_values("name", alloc::vec![VsfType::a(vsf::Ascii::checked("name", n.clone()))]));
            }
            if p.pinned != 0 {
                known.push(vsf::VsfField::with_values("pinned", alloc::vec![VsfType::e(EtType::e6(p.pinned))]));
            }
            interleave(&mut s, known, &p.unread);
            b = b.add_section_direct(s);
        }
        for u in &self.unread {
            // WHY try_new: the name is the document's, read back; a name VSF refuses is refused here rather than panicking in `new`.
            let mut s = VsfSection::try_new(u.name.clone())?;
            s.fields = u.fields.iter().map(|(n, v)| vsf::VsfField::with_values(n.clone(), v.clone())).collect();
            b = b.add_section_direct(s);
        }
        b.build()
    }

    /// The pin for this developer key, if the person trusted one.
    pub fn pin_of(&self, developer: &[u8; 32]) -> Option<&Pin> {
        self.pins.iter().find(|p| p.developer == *developer)
    }

    /// Trust on first stow (owner, 2026-11-10): the bundle a kist carries (its commitment, `fgtw::pq::KeyBundle::commit`) set against the pin for its developer key. With no pin it is pinned now, named `name` and stamped `now` (the caller writes the list); the pinned bundle passes; any other is refused, the pin left as it was. The caller has already checked every egg against that bundle and that its Ed25519 key is the developer.
    pub fn trust(&mut self, developer: &[u8; 32], bundle: &[u8; 32], name: Option<&str>, now: i64) -> Trust {
        match self.pin_of(developer) {
            Some(p) if p.bundle == *bundle => Trust::Same,
            Some(p) => Trust::Other(p.clone()),
            None => {
                self.pins.push(Pin { developer: *developer, bundle: *bundle, name: name.map(String::from), pinned: now, unread: Vec::new() });
                Trust::First
            }
        }
    }

    /// The pin as [`trust`](Self::trust) would judge it, changing nothing: a check before anything is kept.
    pub fn judge(&self, developer: &[u8; 32], bundle: &[u8; 32]) -> Trust {
        match self.pin_of(developer) {
            Some(p) if p.bundle == *bundle => Trust::Same,
            Some(p) => Trust::Other(p.clone()),
            None => Trust::First,
        }
    }

    /// The kist whose capsule has this address.
    pub fn by_capsule(&self, capsule: &[u8; 32]) -> Option<&Kist> {
        self.kists.iter().find(|k| k.capsule == *capsule)
    }

    /// A stow (or an update) of a capsule with this identity and declaration: the same kist (developer and option) keeps every answer it had for a right it still wants, and a kist stowed again after an unstow gets back the answers kept for it (`kept`); a want that is new to it is unanswered, off until the person answers (owner, 2026-11-08). Its source and stow time stay as they were (a stower that fetched it sets them). Returns the kist's index.
    pub fn stow(&mut self, capsule: [u8; 32], developer: [u8; 32], option: [u8; 32], d: &Decl) -> usize {
        let old = self.kists.iter().position(|k| k.developer == developer && k.option == option);
        let kept = self.kept.iter().position(|k| k.developer == developer && k.option == option);
        let wants = d
            .wants
            .iter()
            .map(|(right, reason)| {
                let had = old.and_then(|i| self.kists[i].wants.iter().find(|w| w.right == *right)).and_then(|w| w.answer);
                let answer = had.or_else(|| kept.and_then(|i| self.kept[i].answers.iter().find(|a| a.0 == *right)).map(|a| (a.1, a.2)));
                // The marks are the new capsule's; the answer for behind is the person's and stays with the kist, as the answer does.
                let behind = old.and_then(|i| self.kists[i].wants.iter().find(|w| w.right == *right)).and_then(|w| w.behind);
                Want { right: *right, reason: reason.clone(), answer, mark: d.mark(*right), behind }
            })
            .collect();
        // Whether it may ask again is the kist's, not a capsule's: an update keeps it, and a stow again takes back the one kept at the unstow.
        let again = old.map_or_else(|| kept.and_then(|i| self.kept[i].again), |i| self.kists[i].again);
        // Back in the list, the kept answers are its own again; the answers of rights this build cannot name stay kept for the build that can (this one's stow never wants them: `declaration` refuses a right it does not know).
        if let Some(i) = kept {
            if self.kept[i].unread.is_empty() {
                self.kept.swap_remove(i);
            } else {
                self.kept[i].answers.clear();
                self.kept[i].again = None;
            }
        }
        let (source, stowed) = old.map_or((None, 0), |i| (self.kists[i].source.clone(), self.kists[i].stowed));
        // The version is the new capsule's, which the caller sets from its declaration (`version_of`); the one before stays only while the capsule is the same.
        let same = old.filter(|&i| self.kists[i].capsule == capsule);
        let version = same.and_then(|i| self.kists[i].version.clone());
        // What this build cannot read of the entry stays while the capsule is the same (a restow, the space's copy of it): its wants are the same, so each unread field keeps its place among them.
        // A new capsule's entry is its declaration's, which this build reads whole; an answer the old one had to a right this build cannot name stays in the person's space, which leaves such answers alone (ferros_space `managed`), as it does an answer to any right the new capsule no longer wants.
        let unread = same.map(|i| self.kists[i].unread.clone()).unwrap_or_default();
        // The channel, as the version: the new capsule's, which the stower sets from its declaration (`channel_of`).
        let channel = same.map_or(channel::RELEASE, |i| self.kists[i].channel);
        // The icon's identity, as the version: the new capsule's, which the stower sets from the capsule (`icon_hp`) and the space from its fact; the one before stays only while the capsule is the same.
        let icon = same.and_then(|i| self.kists[i].icon);
        // What this build could not place in the nested sections: a mark is the capsule's, so it stays only with the same capsule; an answer for behind is the person's and stays with the kist.
        let stray_marks = same.map(|i| self.kists[i].stray_marks.clone()).unwrap_or_default();
        let stray_behind = old.map(|i| self.kists[i].stray_behind.clone()).unwrap_or_default();
        let k = Kist { capsule, developer, option, name: d.name.clone(), wants, source, stowed, version, channel, again, icon, unread, stray_marks, stray_behind };
        match old {
            Some(i) => {
                self.kists[i] = k;
                i
            }
            None => {
                self.kists.push(k);
                self.kists.len() - 1
            }
        }
    }
}

impl Kists {
    /// An unstow: the kist with this identity out of the list, every answer the person gave it kept (`kept`), so stowing it again asks nothing (owner, 2026-11-07: "1 means 1"). The space keeps them as well (ferros_space leaves alone an answer whose kist is not in the list). The kist removed, or None when it was not in the list.
    pub fn remove(&mut self, developer: &[u8; 32], option: &[u8; 32]) -> Option<Kist> {
        let i = self.kists.iter().position(|k| k.developer == *developer && k.option == *option)?;
        let k = self.kists.remove(i);
        let at = match self.kept.iter().position(|e| e.developer == *developer && e.option == *option) {
            Some(j) => j,
            None => {
                self.kept.push(Kept { developer: *developer, option: *option, answers: Vec::new(), again: None, unread: Vec::new() });
                self.kept.len() - 1
            }
        };
        // Whether it may ask again is kept with the answers, where the person chose.
        if k.again.is_some() {
            self.kept[at].again = k.again;
        }
        // This version's answers win; an answer kept from before stays for a right this version no longer wanted.
        for w in &k.wants {
            let Some((granted, when)) = w.answer else { continue };
            match self.kept[at].answers.iter_mut().find(|e| e.0 == w.right) {
                Some(e) => *e = (w.right, granted, when),
                None => self.kept[at].answers.push((w.right, granted, when)),
            }
        }
        // So do the answers to its wants this build cannot name, as a kept answer writes them (the answer and when).
        for f in &k.unread {
            let Some(values) = answered(f) else { continue };
            let after = self.kept[at].answers.len();
            let kept = &mut self.kept[at].unread;
            match kept.iter_mut().find(|e| e.name == f.name) {
                Some(e) => e.values = values,
                None => kept.push(Unread { after, name: f.name.clone(), values }),
            }
        }
        if self.kept[at].empty() {
            self.kept.swap_remove(at);
        }
        Some(k)
    }

    /// The kist with this identity (developer and option).
    pub fn by_identity(&self, developer: &[u8; 32], option: &[u8; 32]) -> Option<&Kist> {
        self.kists.iter().find(|k| k.developer == *developer && k.option == *option)
    }

    /// The answers kept for an unstowed kist forgotten: the person unticked "your answers" on its unstow sheet (docs/KISTS.md "The unstow sheet"), so a stow again asks every right afresh. The space follows (ferros_space takes an answer the list no longer holds, for a kist no longer stowed anywhere, as the person's removal). Whether any were kept.
    pub fn forget(&mut self, developer: &[u8; 32], option: &[u8; 32]) -> bool {
        let before = self.kept.len();
        self.kept.retain(|k| !(k.developer == *developer && k.option == *option));
        self.kept.len() != before
    }

    /// The list as this device shows it: every kist but those it leaves off its deck (`Hidden`, an unstow "this device only"). The person's list itself keeps them; never write this one back whole.
    pub fn here(&self, hidden: &Hidden) -> Kists {
        let mut out = self.clone();
        out.kists.retain(|k| !hidden.has(&k.developer, &k.option));
        out
    }
}

/// The kists this device leaves off its deck (docs/KISTS.md "The unstow sheet": an unstow "this device only"), in the person's class but in a value of its own (`HIDDEN` in scope `kists.`), which the identity space never reads, so it stays on this device: the person's list keeps the kist and every other device of theirs keeps it on its deck. A section `hidden` per kist: `developer` ke, `option` hp, `unstowed` e (when). A stow of it on this device again (the pandok, an offer, `Kists::stow` thru the stower) takes it off this list.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Hidden {
    /// Each kist left off: (developer, option, when).
    pub kists: Vec<([u8; 32], [u8; 32], i64)>,
}

/// The vault name (scope `kists.`) of this device's `Hidden`.
pub const HIDDEN: &[u8] = b"hidden";

impl Hidden {
    pub fn has(&self, developer: &[u8; 32], option: &[u8; 32]) -> bool {
        self.kists.iter().any(|k| k.0 == *developer && k.1 == *option)
    }

    /// Left off this device's deck from `now`. False when it already was.
    pub fn hide(&mut self, developer: &[u8; 32], option: &[u8; 32], now: i64) -> bool {
        if self.has(developer, option) {
            return false;
        }
        self.kists.push((*developer, *option, now));
        true
    }

    /// Back on this device's deck (stowed here again). Whether it was off.
    pub fn show(&mut self, developer: &[u8; 32], option: &[u8; 32]) -> bool {
        let before = self.kists.len();
        self.kists.retain(|k| !(k.0 == *developer && k.1 == *option));
        self.kists.len() != before
    }

    pub fn parse(doc: &[u8]) -> Result<Hidden, &'static str> {
        let (header, end) = VsfHeader::decode(doc).map_err(|_| "not a VSF file")?;
        let sections = header.sections(doc, end).map_err(|_| "sections that do not parse")?;
        let mut out = Hidden::default();
        for s in sections.iter().filter(|s| s.name == "hidden") {
            // Each by its type marker: the developer's key `ke`, the option `hp`. WHY `try_from`: the lengths are the document's; it refuses any but 32 bytes.
            let developer = s.get_field("developer").and_then(|f| f.values.iter().find_map(|v| match v {
                VsfType::ke(k) => <[u8; 32]>::try_from(k.as_slice()).ok(),
                _ => None,
            }));
            let option = s.get_field("option").and_then(|f| f.values.iter().find_map(|v| match v {
                VsfType::hp(h) => <[u8; 32]>::try_from(h.as_slice()).ok(),
                _ => None,
            }));
            let (Some(developer), Some(option)) = (developer, option) else { return Err("a hidden kist without its identity") };
            let when = s.get_field("unstowed").and_then(|f| f.values.first()).and_then(|v| v.as_eagle()).unwrap_or(0);
            out.kists.push((developer, option, when));
        }
        Ok(out)
    }

    /// As a complete VSF document stamped `now`, with its provenance hash.
    pub fn build(&self, now: i64) -> Result<Vec<u8>, String> {
        let mut b = vsf::VsfBuilder::new().creation_time_oscillations(now).provenance_only();
        for (developer, option, when) in &self.kists {
            let mut s = VsfSection::new("hidden");
            s.add_field("developer", VsfType::ke(developer.to_vec()));
            s.add_field("option", VsfType::hp(option.to_vec()));
            if *when != 0 {
                s.add_field("unstowed", VsfType::e(EtType::e6(*when)));
            }
            b = b.add_section_direct(s);
        }
        b.build()
    }
}

impl Want {
    /// Whether the person is asked for it: every right but the implicit set ([`IMPLICIT`]). A capsule from before 2026-11-12 still declares implicit rights; those are never shown, never asked, and handed whatever answer the list holds for them.
    pub fn asked(&self) -> bool {
        asked_right(self.right)
    }

    /// Whether its question is due before the kist starts (docs/KISTS.md "Asking at use"): an asked want marked asked at launch ([`mark::LAUNCH`]) and never answered. Every other unanswered want is asked when it is used, and the kist starts with its slot empty.
    pub fn due_at_launch(&self) -> bool {
        self.asked() && self.answer.is_none() && self.mark & mark::LAUNCH != 0
    }
}

impl Kists {
    /// Every kist whose own vault domain may hold the person's data on this device, for removing the device from its identity (docs/AUTH.md "Remove this device"): each stowed kist with its name, then each unstowed kist kept with answers (its name empty: an unstow can keep the kist's data), each identity (developer, option) once.
    pub fn domain_owners(&self) -> Vec<([u8; 32], [u8; 32], String)> {
        let mut out: Vec<([u8; 32], [u8; 32], String)> = Vec::new();
        for (d, o, name) in self.kists.iter().map(|k| (k.developer, k.option, k.name.clone())).chain(self.kept.iter().map(|k| (k.developer, k.option, String::new()))) {
            if !out.iter().any(|e| e.0 == d && e.1 == o) {
                out.push((d, o, name));
            }
        }
        out
    }
}

impl Kist {
    /// The kist as a thing (`ht`): from its developer and option, the same across its versions and whether it is a puck now or not (ferros_thing `kist`).
    pub fn thing(&self) -> ferros_thing::Ht {
        ferros_thing::kist(&self.developer, &self.option)
    }

    /// Whether its capsule declares `PUCK`: a puck, a live circle on the deck never opened (docs/PUCKS.md).
    pub fn is_puck(&self) -> bool {
        self.wants.iter().any(|w| w.right == PUCK)
    }

    /// Whether it may ask again for a right the person refused ([`ask`]): yes while they never chose, else as they chose on its card.
    pub fn asks_again(&self) -> bool {
        self.again.is_none_or(|a| a.0)
    }

    /// Whether a question is due before it starts: a want marked asked at launch is still unanswered ([`Want::due_at_launch`]). Until 2026-12-22 every unanswered asked want was.
    pub fn unanswered(&self) -> bool {
        self.wants.iter().any(|w| w.due_at_launch())
    }

    /// The codes of a live grant ([`launch::OP_GRANT`]), one a declared want as [`Kist::launch_codes`] gives them, but with an empty slot for a want never answered: a grant waits on no answer, it hands what the person has said yes to.
    pub fn live_codes(&self) -> Vec<u8> {
        self.wants.iter().map(|w| if !w.asked() || w.answer.is_some_and(|a| a.0) { w.right } else { EMPTY }).collect()
    }

    /// The launch's codes for init, one a declared want: an implicit want's right always, an asked want's right where the person granted it, `EMPTY` where they did not or were never asked (it is asked when it is used, [`ask`]). None while a want marked asked at launch is unanswered ([`Want::due_at_launch`]): that question comes before the start. The kernel lays the slots out from these ([`slots`]) and hands the implicit set itself whatever init sends for it.
    pub fn launch_codes(&self) -> Option<Vec<u8>> {
        self.wants.iter().map(|w| if w.due_at_launch() { None } else if w.asked() { Some(if w.answer.is_some_and(|a| a.0) { w.right } else { EMPTY }) } else { Some(w.right) }).collect()
    }
}

/// A restore pass's choice (payloads/kists `restore_pass`; docs/KISTS.md "Restoring on a production build"): of the capsules the person's list names that this device lacks (`missing`, in list order), those a job is made for now, at most `room` of them, passing by each one this round already tried (`tried`) or with a job under way (`busy`); and whether any were left for want of room, so the round goes on once these end.
/// A round begins afresh (its `tried` emptied) when the person's space moves or the page opens: a capsule that failed is fetched again then, never again and again within one round.
pub fn restore_round(missing: &[[u8; 32]], tried: &[[u8; 32]], busy: &[[u8; 32]], room: usize) -> (Vec<[u8; 32]>, bool) {
    let mut take = Vec::new();
    for c in missing.iter().filter(|c| !tried.contains(c) && !busy.contains(c)) {
        if take.len() == room {
            return (take, true);
        }
        take.push(*c);
    }
    (take, false)
}

/// When a restore that the network failed is tried again (payloads/kists `link_watch`, `run`): never on a clock, only when a link comes up (the owner's Pro, 2026-12-07: "I only see one kist that has loaded thus far. I know the wifi and the cellular ain't that damn slow"; a pass that failed for the network waited for the person's space to move or the Deck page to open, and neither came).
pub mod retry {
    /// ip's flags (payloads/ip op 3 INFO and op 11 WATCH): bit 0 an IPv4 route, which the stower's fetches leave by; bit 3 a person present, without whom ip serves no application.
    pub const ROUTE: u8 = 1;
    pub const PERSON: u8 = 1 << 3;

    /// Whether ip's flags going from `before` (None: none seen yet) to `now` is a link come up for the stower: they changed, and a route and a person are there now.
    /// Any change counts while both are there (the cellular call's bit, an IPv6 address: WiFi joined beside a call that was up moves those and not the route's bit), so a failed pass gets one more try for each change, and none while nothing changes.
    pub fn link_came(before: Option<u8>, now: u8) -> bool {
        before != Some(now) && now & (ROUTE | PERSON) == ROUTE | PERSON
    }

    /// Whether a restore that ended `why` is owed another try when a link comes up: the network was not there (`NETWORK`) or the download broke off (`BROKEN`). Every other end is the capsule's or the host's own (not kept there, refused by a check, no room) and the link coming back changes none of them.
    pub fn owed(why: u8) -> bool {
        matches!(why, crate::offer::why::NETWORK | crate::offer::why::BROKEN)
    }

    /// Whether a restore's end `why` ends its round's queued jobs too: no network at all (`NETWORK`: the last source asked, kists.fgtw.org itself, was not reached). A download that broke off leaves the others their try: the host may be there still.
    pub fn ends_round(why: u8) -> bool {
        why == crate::offer::why::NETWORK
    }

    /// What follows a restore job's end (`why`, None done), given the links that came up counted at its start and now.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Next {
        /// Nothing: the round goes on.
        On,
        /// The network was not there: the jobs still queued in this round would each wait out the resolver and the connection to learn the same, so they end with this one and the round waits for a link (`owed`).
        Wait,
        /// A link came up while the job ran: a fresh round now.
        Again,
    }

    /// The rule: an end the link does not answer for goes on; one it does is tried again at once when a link came up meanwhile (the doorbell rang while nothing was owed yet), else waits for the next.
    pub fn next(why: Option<u8>, ups_at_start: u64, ups_now: u64) -> Next {
        match why {
            Some(w) if owed(w) && ups_now != ups_at_start => Next::Again,
            Some(w) if owed(w) => Next::Wait,
            _ => Next::On,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;

    /// A restore the network failed waits for a link and is tried again when one comes up, once for each time, and nothing else is: no clock, no count of tries.
    #[test]
    fn a_restore_the_network_failed_waits_for_a_link() {
        use offer::why;
        use retry::{link_came, next, owed, Next, PERSON, ROUTE};
        let call = 1 << 2;
        // The first flags seen with a route and a person: a link is up. Without either: none.
        assert!(link_came(None, ROUTE | PERSON));
        assert!(!link_came(None, PERSON));
        assert!(!link_came(None, ROUTE));
        // Nothing changed: no link came, however long.
        assert!(!link_came(Some(ROUTE | PERSON), ROUTE | PERSON));
        // The route went: not a link coming. It came back: one.
        assert!(!link_came(Some(ROUTE | PERSON | call), PERSON));
        assert!(link_came(Some(PERSON), ROUTE | PERSON | call));
        // The call fell under a route that stays (the modem's CP reset with WiFi up) and came back: each a change with a route there.
        assert!(link_came(Some(ROUTE | PERSON | call), ROUTE | PERSON));
        assert!(link_came(Some(ROUTE | PERSON), ROUTE | PERSON | call));
        // The person left: ip serves nobody.
        assert!(!link_came(Some(ROUTE | PERSON), ROUTE));
        // Owed: no network, a download that broke off. Not owed: everything the link does not answer for.
        assert!(owed(why::NETWORK) && owed(why::BROKEN));
        for w in [why::MISSING, why::EGGS, why::NATIVE_HERE, why::VAULT, why::SIZE, why::NOT_LISTED, why::ROOM] {
            assert!(!owed(w));
            assert_eq!(next(Some(w), 3, 4), Next::On);
        }
        assert!(retry::ends_round(why::NETWORK) && !retry::ends_round(why::BROKEN) && !retry::ends_round(why::MISSING));
        // Done: on. Failed for the network with no link since: wait. With one come up while it ran: again, now.
        assert_eq!(next(None, 3, 4), Next::On);
        assert_eq!(next(Some(why::NETWORK), 3, 3), Next::Wait);
        assert_eq!(next(Some(why::BROKEN), 3, 3), Next::Wait);
        assert_eq!(next(Some(why::NETWORK), 3, 4), Next::Again);
        // The Pro's night, replayed: the pass fails at the start with no route (wait); the call comes up (a link: the round again); the download breaks with the call still said up (wait, and no try while the flags stand); the CP resets, the call falls and returns (a link: again).
        let mut ups = 0u64;
        let mut flags = None;
        let mut see = |now: u8, ups: &mut u64| {
            if link_came(flags, now) {
                *ups += 1;
            }
            flags = Some(now);
        };
        see(PERSON, &mut ups);
        assert_eq!(next(Some(why::NETWORK), ups, ups), Next::Wait);
        let at = ups;
        see(ROUTE | PERSON | call, &mut ups);
        assert_eq!(ups, at + 1);
        assert_eq!(next(Some(why::BROKEN), ups, ups), Next::Wait);
        see(ROUTE | PERSON | call, &mut ups);
        assert_eq!(ups, at + 1);
        see(PERSON, &mut ups);
        assert_eq!(ups, at + 1);
        see(ROUTE | PERSON | call, &mut ups);
        assert_eq!(ups, at + 2);
    }

    /// A capsule's marks (docs/KISTS.md "Asking at use") come back as they were signed; a declaration without any writes no section; a mark on a right not wanted, on one never asked, or of a bit this build does not read refuses the declaration.
    #[test]
    fn marks_round_trip_and_refuse() {
        let file = |d: &Decl, marks: Option<VsfSection>| {
            let (kist, wants) = declaration_sections(d, Some([5; 32]));
            let mut b = vsf::VsfBuilder::new().provenance_only().add_section_direct(kist).add_section_direct(wants.unwrap());
            if let Some(m) = marks {
                b = b.add_section_direct(m);
            }
            b.build().unwrap()
        };
        let wants = alloc::vec![(CAMERA, String::from("to show what the camera sees")), (GPS, String::from("to show where you are"))];
        let d = Decl { name: String::from("Lumis"), wants: wants.clone(), marks: alloc::vec![(CAMERA, mark::LAUNCH), (GPS, mark::LAUNCH | mark::BEHIND)] };
        let back = declaration(&file(&d, marks_section(&d))).unwrap();
        assert_eq!(back, d);
        assert_eq!((back.mark(CAMERA), back.mark(GPS), back.mark(MIC)), (mark::LAUNCH, mark::LAUNCH | mark::BEHIND, 0));
        let plain = Decl { name: String::from("Lumis"), wants, marks: Vec::new() };
        assert!(marks_section(&plain).is_none());
        assert_eq!(declaration(&file(&plain, None)).unwrap(), plain);
        let bad = |right: u8, bits: usize| {
            let mut s = VsfSection::new(MARKS);
            s.add_field(RIGHTS[right as usize], VsfType::u(bits, false));
            declaration(&file(&plain, Some(s)))
        };
        assert_eq!(bad(MIC, 1), Err("a mark on a right the kist is not asked for"));
        assert_eq!(bad(0, 1), Err("a mark on a right the kist is not asked for"));
        assert_eq!(bad(CAMERA, 0), Err("a mark this build does not read"));
        assert_eq!(bad(CAMERA, 1 << 2), Err("a mark this build does not read"));
    }

    fn decl() -> Decl {
        Decl { name: String::from("Mahere"), wants: alloc::vec![(0, String::from("to draw the map")), (6, String::from("to show where you are"))], marks: alloc::vec::Vec::new() }
    }

    /// A restore round on a list longer than the stower's job slots: the first pass takes what fits and says more are left, the next passes take the rest, no capsule is taken twice in a round (one that failed stays failed until the next round), and a fresh round takes every capsule still missing again.
    #[test]
    fn a_restore_round_takes_every_missing_capsule_once() {
        let missing: Vec<[u8; 32]> = (0..20u8).map(|i| [i; 32]).collect();
        let mut tried: Vec<[u8; 32]> = Vec::new();
        // One capsule's job under way (a stow of it from the page): passed by.
        let busy = [[3u8; 32]];
        let (first, more) = restore_round(&missing, &tried, &busy, 16);
        assert_eq!(first.len(), 16);
        assert!(more);
        assert!(!first.contains(&[3; 32]));
        assert_eq!(first[0], [0; 32]);
        assert_eq!(first[15], [16; 32]);
        tried.extend_from_slice(&first);
        // Every job of the first pass ended (some failed): the rest, and nothing tried again.
        let (second, more) = restore_round(&missing, &tried, &[], 16);
        assert_eq!(second, alloc::vec![[3; 32], [17; 32], [18; 32], [19; 32]]);
        assert!(!more);
        tried.extend_from_slice(&second);
        // The round is done: a pass of it takes nothing, so failed capsules are not fetched in a loop.
        assert_eq!(restore_round(&missing, &tried, &[], 16), (Vec::new(), false));
        // A fresh round (the space moved, the page opened): every capsule still missing again.
        let still: Vec<[u8; 32]> = missing[..2].to_vec();
        assert_eq!(restore_round(&still, &[], &[], 16), (still.clone(), false));
        // No room at all: nothing taken, more left.
        assert_eq!(restore_round(&still, &[], &[], 0), (Vec::new(), true));
    }

    /// The stower's answer to developer mode (op 8) is a complete VSF document in the reply form: both booleans and the words come back as built, and anything else is refused whole.
    #[test]
    fn developer_reply_round_trips() {
        use offer::developer::{build, parse, Reply, WHY_MAX};
        for (error, why, on) in [(false, "taken", true), (false, "taken", false), (true, "only the system's settings say this", false)] {
            let r = Reply { error, why: String::from(why), on };
            let doc = build(&r, 1 << 40).unwrap();
            assert_eq!(parse(&doc), Some(r));
        }
        let long = Reply { error: true, why: "w".repeat(WHY_MAX + 1), on: false };
        assert!(build(&long, 1).is_none());
        assert!(parse(b"not a document").is_none());
        // The flags beside a state stay apart: auto-stow never reads as native code.
        assert_eq!(offer::NATIVE & offer::AUTO, 0);
    }

    /// Removing a device names every kist's own domain once: the stowed ones with their names, the kept ones (unstowed, answers kept) after them, a kist both stowed and kept once.
    #[test]
    fn domain_owners_names_each_kist_once() {
        let k = |d: u8, o: u8, name: &str| Kist { capsule: [d ^ o; 32], developer: [d; 32], option: [o; 32], name: String::from(name), wants: Vec::new(), source: None, stowed: 0, version: None, channel: channel::RELEASE, again: None, icon: None, unread: Vec::new(), stray_marks: Vec::new(), stray_behind: Vec::new() };
        let kept = |d: u8, o: u8| Kept { developer: [d; 32], option: [o; 32], answers: alloc::vec![(0, true, 1)], again: None, unread: Vec::new() };
        let list = Kists { kists: alloc::vec![k(1, 1, "Photon"), k(2, 1, "Lumis")], kept: alloc::vec![kept(2, 1), kept(3, 4)], ..Kists::default() };
        let owners = list.domain_owners();
        assert_eq!(owners.len(), 3);
        assert_eq!((owners[0].0, owners[0].1, owners[0].2.as_str()), ([1; 32], [1; 32], "Photon"));
        assert_eq!((owners[1].0, owners[1].1, owners[1].2.as_str()), ([2; 32], [1; 32], "Lumis"));
        assert_eq!((owners[2].0, owners[2].1, owners[2].2.as_str()), ([3; 32], [4; 32], ""));
        assert!(Kists::default().domain_owners().is_empty());
    }

    #[test]
    fn list_round_trips_and_updates_keep_answers() {
        let mut k = Kists::default();
        k.defaults = 1 << 7;
        // No want marked asked at launch: nothing is asked before the start, and every asked want's slot is empty until it is asked for at use.
        let i = k.stow([1; 32], [2; 32], [3; 32], &decl());
        assert!(!k.kists[i].unanswered());
        assert_eq!(k.kists[i].launch_codes(), Some(k.kists[i].wants.iter().map(|w| if w.asked() { EMPTY } else { w.right }).collect()));
        // The same capsule with its first asked want marked asked at launch: that question comes before the start, and its answer alone lets it start.
        let first = k.kists[i].wants.iter().position(|w| w.asked()).unwrap();
        let mut marked = decl();
        marked.marks.push((marked.wants[first].0, mark::LAUNCH | mark::BEHIND));
        let i = k.stow([1; 32], [2; 32], [3; 32], &marked);
        assert_eq!(k.kists[i].wants[first].mark, mark::LAUNCH | mark::BEHIND);
        assert!(k.kists[i].unanswered());
        assert_eq!(k.kists[i].launch_codes(), None);
        k.kists[i].wants[first].answer = Some((false, 4));
        assert!(!k.kists[i].unanswered());
        assert!(k.kists[i].launch_codes().is_some());
        k.kists[i].wants[0].answer = Some((true, 5));
        k.kists[i].wants[1].answer = Some((false, 6));
        assert_eq!(k.kists[i].launch_codes(), Some(alloc::vec![0, EMPTY]));
        k.kists[i].version = Some(Version(alloc::vec![0, 1, 0]));
        // The marks and an answer for behind are nested sections of the entry, and come back as written; so does a field of either that this build cannot place.
        k.kists[i].wants[first].behind = Some((true, 9));
        k.kists[i].stray_behind.push(Unread { after: 0, name: String::from("a_right_of_later"), values: alloc::vec![VsfType::u3(1), VsfType::e(EtType::e6(3))] });
        let doc = k.build(7).unwrap();
        let back = Kists::parse(&doc).unwrap();
        assert_eq!(back, k);
        // A stow of the same capsule keeps the answer for behind and the marks.
        let mut again = back.clone();
        let i = again.stow([1; 32], [2; 32], [3; 32], &marked);
        assert_eq!((again.kists[i].wants[first].behind, again.kists[i].wants[first].mark), (Some((true, 9)), mark::LAUNCH | mark::BEHIND));
        assert_eq!(again.kists[i].stray_behind, k.kists[i].stray_behind);
        assert_eq!(back.kists[i].version.as_ref().unwrap().0, alloc::vec![0, 1, 0]);
        // The same capsule again keeps its version; a new capsule's is its own, set by the stower.
        let mut same = back.clone();
        same.stow([1; 32], [2; 32], [3; 32], &decl());
        assert_eq!(same.kists[i].version, Some(Version(alloc::vec![1, 0])));
        // An update that adds a want: the old answers stand, the new want is unanswered.
        let mut d2 = decl();
        d2.wants.push((4, String::from("to keep your places")));
        let mut k2 = back.clone();
        let j = k2.stow([9; 32], [2; 32], [3; 32], &d2);
        assert_eq!(j, i);
        assert_eq!(k2.kists[j].capsule, [9; 32]);
        assert_eq!(k2.kists[j].version, None);
        assert_eq!(k2.kists[j].wants[0].answer, Some((true, 5)));
        assert_eq!(k2.kists[j].wants[1].answer, Some((false, 6)));
        assert_eq!(k2.kists[j].wants[2].answer, None);
        // Another developer's app of the same name is a kist of its own.
        let o = k2.stow([8; 32], [4; 32], [3; 32], &decl());
        assert_ne!(o, j);
    }

    /// The icon's content identity rides the entry as an `hp` (icons ahead of capsules, 2026-12-12): it round trips, an entry without one reads as none, the same capsule stowed again keeps it, and a new capsule's is its own (none until the stower reads it from that capsule).
    #[test]
    fn the_icons_identity_rides_the_entry() {
        let mut k = Kists::default();
        let i = k.stow([1; 32], [2; 32], [3; 32], &decl());
        assert_eq!(Kists::parse(&k.build(7).unwrap()).unwrap().kists[i].icon, None);
        let hp = ferros_thing::icon(b"an icon section");
        k.kists[i].icon = Some(hp);
        let doc = k.build(8).unwrap();
        let back = Kists::parse(&doc).unwrap();
        assert_eq!(back, k);
        assert_eq!(back.kists[i].icon, Some(hp));
        // Written by its type marker, under the field's own name.
        let (h, end) = VsfHeader::decode(&doc).unwrap();
        let sec = h.sections(&doc, end).unwrap().into_iter().find(|s| s.name == "kist").unwrap();
        assert!(matches!(sec.get_field(ICON).and_then(|f| f.values.first()), Some(VsfType::hp(b)) if b.as_slice() == hp.as_bytes()));
        let mut same = back.clone();
        same.stow([1; 32], [2; 32], [3; 32], &decl());
        assert_eq!(same.kists[i].icon, Some(hp));
        let mut new = back.clone();
        new.stow([9; 32], [2; 32], [3; 32], &decl());
        assert_eq!(new.kists[i].icon, None);
    }

    #[test]
    fn the_implicit_set_is_never_asked_and_always_handed() {
        // A capsule from before 2026-11-12, as Photon's: implicit wants beside an asked one, none answered.
        let photon = Decl { name: String::from("Photon"), wants: [0u8, 1, 2, 7, 4, 3, 5].iter().map(|&c| (c, String::from("why"))).collect(), marks: alloc::vec::Vec::new() };
        let mut k = Kists::default();
        let i = k.stow([1; 32], [2; 32], [3; 32], &photon);
        // It declares no marks, so nothing is asked before its start.
        assert!(!k.kists[i].unanswered());
        assert_eq!(k.kists[i].wants.iter().filter(|w| w.asked()).count(), 1);
        // Only udp is asked; said no to, every implicit want is still handed, even one the person said no to before they were implicit.
        k.kists[i].wants[3].answer = Some((false, 1));
        k.kists[i].wants[0].answer = Some((false, 1));
        assert!(!k.kists[i].unanswered());
        assert_eq!(k.kists[i].launch_codes(), Some(alloc::vec![0, 1, 2, EMPTY, 4, 3, 5]));
        // A kist that asks for nothing launches at once.
        let j = k.stow([4; 32], [5; 32], [3; 32], &Decl { name: String::from("Clock"), wants: Vec::new(), marks: alloc::vec::Vec::new() });
        assert!(!k.kists[j].unanswered());
        assert_eq!(k.kists[j].launch_codes(), Some(Vec::new()));
        assert!(IMPLICIT[..LEADING].iter().enumerate().all(|(i, &c)| c as usize == i));
        assert!(IMPLICIT.iter().all(|&c| (c as usize) < RIGHTS.len()));
    }

    #[test]
    fn a_puck_is_known_by_its_declaration_and_never_asked() {
        // The tide puck as declared: its circle, and GPS for its place (asked).
        let tide = Decl { name: String::from("Tide"), wants: alloc::vec![(PUCK, String::from("its circle")), (6, String::from("the tide where you are"))], marks: alloc::vec::Vec::new() };
        let mut k = Kists::default();
        let i = k.stow([1; 32], [2; 32], [3; 32], &tide);
        assert!(k.kists[i].is_puck());
        assert_eq!(k.kists[i].wants.iter().filter(|w| w.asked()).count(), 1);
        assert!(!asked_right(PUCK) && asked_right(6) && !asked_right(SURFACE));
        // GPS said no to: the puck still launches, its circle handed, its GPS slot empty.
        k.kists[i].wants[1].answer = Some((false, 1));
        assert_eq!(k.kists[i].launch_codes(), Some(alloc::vec![PUCK, EMPTY]));
        // A kist named Clock that declares nothing is no puck: the name is no identity.
        let j = k.stow([4; 32], [5; 32], [3; 32], &Decl { name: String::from("Clock"), wants: Vec::new(), marks: alloc::vec::Vec::new() });
        assert!(!k.kists[j].is_puck());
        assert_eq!(code("puck"), Some(PUCK));
    }

    #[test]
    fn slots_lead_with_the_implicit_set_or_keep_a_declared_order() {
        use Slot::*;
        let gpu = [Gpu(0), Gpu(1), Gpu(2)];
        // Mahere as it declared its wants before 2026-11-12 (display, touch, surface, ira, domain, entropy, gps, udp), and as it declares them now (gps, udp): the same slots, so its code reads them where it always did.
        let old = slots(&[0, 1, 2, 3, 4, 5, 6, 7]);
        let mut want = alloc::vec![Implicit(0), Implicit(1), Implicit(2), Implicit(3), Implicit(4), Implicit(5), Asked(6), Asked(7)];
        want.extend(gpu);
        want.push(Implicit(8));
        assert_eq!(old, want);
        let new = slots(&[6, 7]);
        assert_eq!(new.len(), old.len());
        assert!(new.iter().zip(&old).all(|(n, o)| match (n, o) {
            (Asked(a), Asked(b)) => *a + LEADING == *b,
            _ => n == o,
        }));
        // Photon's declared order kept: udp fourth, the ira sixth, then the GPU and the audio it never declared.
        let p = slots(&[0, 1, 2, 7, 4, 3, 5]);
        assert_eq!(&p[..7], &[Implicit(0), Implicit(1), Implicit(2), Asked(3), Implicit(4), Implicit(3), Implicit(5)]);
        assert_eq!(&p[7..], &[Gpu(0), Gpu(1), Gpu(2), Implicit(8)]);
        // A kist that asks for nothing: the six, the GPU, audio.
        let none = slots(&[]);
        assert_eq!(none.len(), LEADING + GPU_SLOTS as usize + 1);
        assert_eq!(none[9], Implicit(8));
        // A capsule that declares audio alone keeps it where declared and gets the other six after the GPU, each right once.
        let a = slots(&[8, 6]);
        assert_eq!(&a[..2], &[Implicit(8), Asked(1)]);
        assert_eq!(&a[5..], &[Implicit(0), Implicit(1), Implicit(2), Implicit(3), Implicit(4), Implicit(5)]);
    }

    /// A list as a later build writes it, in this build's order: a right after `people` this build cannot name (`later_right`), wanted and answered between `be_you` and `people`, a default for it, a field of a later build in the kist entry, a kept answer to it, a field in the pin, and a section of its own.
    pub(crate) fn later_list(now: i64, alias: bool) -> Vec<u8> {
        let f = |n: &str, v: Vec<VsfType>| vsf::VsfField::with_values(n, v);
        let want = |reason: &str, granted: usize, when: i64| alloc::vec![VsfType::a(vsf::Ascii::checked("reason", String::from(reason))), VsfType::u(granted, false), VsfType::e(EtType::e6(when))];
        let mut d = VsfSection::new("defaults");
        for r in RIGHTS {
            d.fields.push(f(r, alloc::vec![VsfType::u(0, false)]));
        }
        d.fields.push(f("later_right", alloc::vec![VsfType::u(1, false)]));
        let mut photon = VsfSection::new("kist");
        photon.fields.push(f("capsule", alloc::vec![VsfType::hb(alloc::vec![1; 32])]));
        photon.fields.push(f("developer", alloc::vec![VsfType::ke(alloc::vec![2; 32])]));
        photon.fields.push(f("option", alloc::vec![VsfType::hp(alloc::vec![3; 32])]));
        photon.fields.push(f("name", alloc::vec![VsfType::a(vsf::Ascii::checked("name", String::from("Photon")))]));
        photon.fields.push(f("installed", alloc::vec![VsfType::e(EtType::e6(40))]));
        photon.fields.push(f("later_field", alloc::vec![VsfType::u(7, false), VsfType::hb(alloc::vec![9; 32])]));
        photon.fields.push(f("udp", want("to reach your people", 1, 41)));
        photon.fields.push(f("be_you", want("to be you", 1, 42)));
        photon.fields.push(f("later_right", want("a later reason", 1, 43)));
        photon.fields.push(f("people", want("to know your people", 1, 44)));
        let mut b = vsf::VsfBuilder::new().creation_time_oscillations(now).provenance_only().add_section_direct(d).add_section_direct(photon);
        if alias {
            let mut a = VsfSection::new("kist");
            a.fields.push(f("capsule", alloc::vec![VsfType::hb(alloc::vec![5; 32])]));
            a.fields.push(f("developer", alloc::vec![VsfType::ke(alloc::vec![6; 32])]));
            a.fields.push(f("option", alloc::vec![VsfType::hp(alloc::vec![3; 32])]));
            a.fields.push(f("name", alloc::vec![VsfType::a(vsf::Ascii::checked("name", String::from("Alias A")))]));
            a.fields.push(f("gps", want("to say where", 0, 45)));
            b = b.add_section_direct(a);
        }
        let mut kept = VsfSection::new("kept");
        kept.fields.push(f("developer", alloc::vec![VsfType::ke(alloc::vec![8; 32])]));
        kept.fields.push(f("option", alloc::vec![VsfType::hp(alloc::vec![3; 32])]));
        kept.fields.push(f("gps", alloc::vec![VsfType::u(1, false), VsfType::e(EtType::e6(46))]));
        kept.fields.push(f("later_right", alloc::vec![VsfType::u(0, false), VsfType::e(EtType::e6(47))]));
        kept.fields.push(f("udp", alloc::vec![VsfType::u(1, false), VsfType::e(EtType::e6(48))]));
        let mut pin = VsfSection::new("pin");
        pin.fields.push(f("developer", alloc::vec![VsfType::ke(alloc::vec![2; 32])]));
        pin.fields.push(f("bundle", alloc::vec![VsfType::hp(alloc::vec![4; 32])]));
        pin.fields.push(f("pinned", alloc::vec![VsfType::e(EtType::e6(39))]));
        pin.fields.push(f("later_pin", alloc::vec![VsfType::u(2, false)]));
        let mut later = VsfSection::new("later_section");
        later.fields.push(f("anything", alloc::vec![VsfType::u(3, false)]));
        b.add_section_direct(kept).add_section_direct(pin).add_section_direct(later).build().unwrap()
    }

    /// One section of a list document, encoded alone, by its name and its place among those of that name.
    fn section_bytes(doc: &[u8], name: &str, nth: usize) -> Vec<u8> {
        let (h, end) = VsfHeader::decode(doc).unwrap();
        h.sections(doc, end).unwrap().into_iter().filter(|s| s.name == name).nth(nth).unwrap().fields.iter().flat_map(|f| f.flatten()).collect()
    }

    /// 2026-11-13, on the 8a: a stower built before `be_you` and `people` rewrote the list at an unstow of Alias A and Photon's entry lost both wants.
    /// Whatever this build cannot read survives a rewrite byte for byte, in its place.
    #[test]
    fn a_right_this_build_cannot_name_survives_every_rewrite() {
        let doc = later_list(50, true);
        let mut k = Kists::parse(&doc).unwrap();
        // Read and written back with nothing changed: the same document, byte for byte.
        assert_eq!(k.build(50).unwrap(), doc);
        // The kist's wants this build knows are read as ever; the later right is not one of them, so nothing launches or asks from it here.
        let photon = k.by_identity(&[2; 32], &[3; 32]).unwrap();
        assert_eq!(photon.wants.iter().map(|w| w.right).collect::<Vec<_>>(), alloc::vec![7, BE_YOU, PEOPLE]);
        // An unstow of another kist (the 8a's rewrite): Photon's entry, the kept answers, the pin and the later section byte for byte, and the whole as the later build writes it without Alias A, beside the kept answers Alias A leaves.
        k.remove(&[6; 32], &[3; 32]).unwrap();
        let after = k.build(50).unwrap();
        assert_eq!(section_bytes(&after, "kist", 0), section_bytes(&doc, "kist", 0));
        assert_eq!(section_bytes(&after, "kept", 0), section_bytes(&doc, "kept", 0));
        assert_eq!(section_bytes(&after, "pin", 0), section_bytes(&doc, "pin", 0));
        assert_eq!(section_bytes(&after, "later_section", 0), section_bytes(&doc, "later_section", 0));
        assert_eq!(section_bytes(&after, "defaults", 0), section_bytes(&doc, "defaults", 0));
        // A restow of the same capsule (the stower's `--stored`, the space's copy): Photon's entry unchanged.
        let decl = Decl { name: String::from("Photon"), wants: photon_decl(), marks: alloc::vec::Vec::new() };
        k.stow([1; 32], [2; 32], [3; 32], &decl);
        assert_eq!(section_bytes(&k.build(50).unwrap(), "kist", 0), section_bytes(&doc, "kist", 0));
        // Photon unstowed: the later right's answer is kept with the others, as a kept answer is written (the answer and when).
        k.remove(&[2; 32], &[3; 32]).unwrap();
        let kept = k.kept.iter().find(|e| e.developer == [2; 32]).unwrap();
        assert_eq!(kept.answers, alloc::vec![(7, true, 41), (BE_YOU, true, 42), (PEOPLE, true, 44)]);
        assert_eq!(kept.unread.len(), 1);
        let f = &kept.unread[0];
        assert_eq!(f.name, "later_right");
        assert_eq!(vsf::VsfField::with_values("x", f.values.clone()).flatten(), vsf::VsfField::with_values("x", alloc::vec![VsfType::u(1, false), VsfType::e(EtType::e6(43))]).flatten());
        let back = Kists::parse(&k.build(51).unwrap()).unwrap();
        assert_eq!(back, k);
        // Stowed again by this build: its answers back, the later right's answer still kept for the build that can name it.
        let i = k.stow([1; 32], [2; 32], [3; 32], &decl);
        assert_eq!(k.kists[i].wants.iter().map(|w| w.answer.map(|a| a.0)).collect::<Vec<_>>(), alloc::vec![Some(true); 3]);
        let kept = k.kept.iter().find(|e| e.developer == [2; 32]).unwrap();
        assert!(kept.answers.is_empty());
        assert_eq!(kept.unread.len(), 1);
    }

    fn photon_decl() -> Vec<(u8, String)> {
        alloc::vec![(7, String::from("to reach your people")), (BE_YOU, String::from("to be you")), (PEOPLE, String::from("to know your people"))]
    }

    #[test]
    fn unstow_keeps_the_answers_and_a_restow_asks_nothing() {
        let mut k = Kists::default();
        let i = k.stow([1; 32], [2; 32], [3; 32], &decl());
        k.kists[i].wants[0].answer = Some((true, 5));
        k.kists[i].source = Some(String::from("http://kists.fgtw.org/mahere.vsf"));
        k.kists[i].stowed = 9;
        // The source and the stow time round trip.
        let back = Kists::parse(&k.build(10).unwrap()).unwrap();
        assert_eq!(back, k);
        let gone = k.remove(&[2; 32], &[3; 32]).unwrap();
        assert_eq!(gone.capsule, [1; 32]);
        assert!(k.kists.is_empty());
        assert!(k.remove(&[2; 32], &[3; 32]).is_none());
        // Only the answered want is kept, and the kept answers round trip.
        assert_eq!(k.kept, alloc::vec![Kept { developer: [2; 32], option: [3; 32], answers: alloc::vec![(0, true, 5)], again: None, unread: Vec::new() }]);
        let back = Kists::parse(&k.build(11).unwrap()).unwrap();
        assert_eq!(back, k);
        // Stowed again (a newer capsule): the kept answer is back, the unanswered want still unanswered, nothing kept any more.
        let j = k.stow([7; 32], [2; 32], [3; 32], &decl());
        assert_eq!(k.kists[j].wants[0].answer, Some((true, 5)));
        assert_eq!(k.kists[j].wants[1].answer, None);
        assert!(k.kept.is_empty());
        // An update keeps the source and stow time it had (the stower sets new ones itself).
        k.kists[j].source = Some(String::from("http://a/b"));
        k.kists[j].stowed = 12;
        let j = k.stow([8; 32], [2; 32], [3; 32], &decl());
        assert_eq!((k.kists[j].source.as_deref(), k.kists[j].stowed), (Some("http://a/b"), 12));
        // Another kist's unstow keeps nothing of one that was never answered.
        let o = k.stow([6; 32], [4; 32], [3; 32], &decl());
        let (d, op) = (k.kists[o].developer, k.kists[o].option);
        k.remove(&d, &op);
        assert!(k.kept.is_empty());
    }

    /// The unstow sheet (docs/KISTS.md "The unstow sheet"): answers unticked are forgotten, so a stow again asks afresh; "this device only" leaves the kist in the person's list and off this device's deck.
    #[test]
    fn the_unstow_sheet_forgets_answers_and_hides_here() {
        let mut k = Kists::default();
        let i = k.stow([1; 32], [2; 32], [3; 32], &decl());
        k.kists[i].wants[0].answer = Some((true, 5));
        k.remove(&[2; 32], &[3; 32]);
        assert!(k.forget(&[2; 32], &[3; 32]));
        assert!(!k.forget(&[2; 32], &[3; 32]));
        let j = k.stow([1; 32], [2; 32], [3; 32], &decl());
        assert_eq!(k.kists[j].wants[0].answer, None);
        // Here only: the list keeps it, the device's view does not.
        let other = k.stow([9; 32], [4; 32], [5; 32], &decl());
        let mut h = Hidden::default();
        assert!(h.hide(&[2; 32], &[3; 32], 7));
        assert!(!h.hide(&[2; 32], &[3; 32], 8));
        let here = k.here(&h);
        assert_eq!(here.kists.len(), 1);
        assert_eq!(here.kists[0].capsule, k.kists[other].capsule);
        assert_eq!(k.kists.len(), 2);
        let back = Hidden::parse(&h.build(9).unwrap()).unwrap();
        assert_eq!(back, h);
        assert!(h.show(&[2; 32], &[3; 32]));
        assert!(!h.has(&[2; 32], &[3; 32]));
    }

    #[test]
    fn declaration_reads_from_a_capsule_without_its_code() {
        let (kist, wants) = declaration_sections(&decl(), Some([5; 32]));
        let mut code = VsfSection::new("aarch64");
        code.add_field("code", VsfType::v(b'b', alloc::vec![7u8; 1 << 12]));
        let file = vsf::VsfBuilder::new().provenance_only().add_section_direct(kist).add_section_direct(wants.unwrap()).add_section_direct(code).build().unwrap();
        let d = declaration(&file).unwrap();
        assert_eq!(d, decl());
        assert_eq!(want_codes(&file).unwrap(), alloc::vec![0, 6]);
        // The option is the kist section's, and the header's provenance hash is the content's own.
        assert_eq!(option_of(&file).unwrap(), Some([5; 32]));
        let (h, _) = VsfHeader::decode(&file).unwrap();
        assert!(matches!(&h.provenance_hash, VsfType::hp(p) if p[..] != [5u8; 32]));
        // A capsule with no declaration wants nothing.
        let mut c = VsfSection::new("aarch64");
        c.add_field("code", VsfType::v(b'b', alloc::vec![1u8; 16]));
        let bare = vsf::VsfBuilder::new().add_section_direct(c).build().unwrap();
        assert_eq!(declaration(&bare).unwrap().wants.len(), 0);
    }

    /// Bluetooth is a right a capsule declares by name (code 14, after the hold's items), asked and never implicit.
    #[test]
    fn bluetooth_is_an_asked_right_by_name() {
        assert_eq!(RIGHTS[BLUETOOTH as usize], "bluetooth");
        assert!(asked_right(BLUETOOTH));
        let (kist, wants) = declaration_sections(&Decl { name: String::from("Lumis"), wants: alloc::vec![(BLUETOOTH, String::from("to drive your camera mount"))], marks: alloc::vec::Vec::new() }, Some([5; 32]));
        let file = vsf::VsfBuilder::new().provenance_only().add_section_direct(kist).add_section_direct(wants.unwrap()).build().unwrap();
        assert_eq!(want_codes(&file).unwrap(), alloc::vec![BLUETOOTH]);
    }

    /// The sound classes past media (2026-11-29) are rights a capsule declares by name (codes 16 to 18, after the microphones), each asked; sound out itself stays implicit and lights the sound bead.
    #[test]
    fn the_sound_classes_are_asked_rights_by_name() {
        assert_eq!((RIGHTS[ALERT as usize], RIGHTS[ALARM as usize], RIGHTS[VOICE as usize]), ("alert", "alarm", "voice"));
        assert!(asked_right(ALERT) && asked_right(ALARM) && asked_right(VOICE) && !asked_right(AUDIO));
        assert_eq!(RIGHTS.len(), MEANS.len());
        let (kist, wants) = declaration_sections(&Decl { name: String::from("Timer"), wants: alloc::vec![(ALARM, String::from("to ring when the time is up")), (ALERT, String::from("a chime at each lap"))], marks: alloc::vec::Vec::new() }, Some([5; 32]));
        let file = vsf::VsfBuilder::new().provenance_only().add_section_direct(kist).add_section_direct(wants.unwrap()).build().unwrap();
        assert_eq!(want_codes(&file).unwrap(), alloc::vec![ALARM, ALERT]);
        assert_eq!(indicator::of_right(AUDIO), Some(indicator::SOUND));
        assert!(indicator::SOUND < indicator::COUNT && indicator::COUNT <= 8);
    }

    /// The `items` section reads back as written, with the capsule's other sections; a capsule without one declares no kinds; a field neither make nor open refuses it.
    #[test]
    fn items_kinds_round_trip_in_a_capsule() {
        let d = ItemsDecl { makes: alloc::vec![([1; 32], String::from("the photos and clips you take"))], opens: alloc::vec![([1; 32], String::from("to show them")), ([2; 32], String::from("your scans"))] };
        let (kist, wants) = declaration_sections(&Decl { name: String::from("Lumis"), wants: alloc::vec![(ITEMS, String::from("to keep what you shoot"))], marks: alloc::vec::Vec::new() }, Some([5; 32]));
        let file = vsf::VsfBuilder::new().provenance_only().add_section_direct(kist).add_section_direct(wants.unwrap()).add_section_direct(items_section(&d).unwrap()).build().unwrap();
        assert_eq!(items_of(&file).unwrap(), d);
        assert_eq!(want_codes(&file).unwrap(), alloc::vec![ITEMS]);
        assert!(asked_right(ITEMS));
        assert_eq!(RIGHTS[ITEMS as usize], "items");
        assert!(items_section(&ItemsDecl::default()).is_none());
        let bare = vsf::VsfBuilder::new().provenance_only().add_section_direct(declaration_sections(&decl(), None).0).build().unwrap();
        assert_eq!(items_of(&bare).unwrap(), ItemsDecl::default());
        let mut bad = VsfSection::new("items");
        bad.add_field("delete", VsfType::hi(alloc::vec![1; 32]));
        let file = vsf::VsfBuilder::new().provenance_only().add_section_direct(bad).build().unwrap();
        assert!(items_of(&file).is_err());
    }

    #[test]
    fn a_want_outside_the_vocabulary_refuses_the_declaration() {
        let mut w = VsfSection::new("wants");
        // The microphone is a proposed right, not one in the vocabulary yet (the camera was the example here until it became one, 2026-11-12).
        w.add_field("microphone", VsfType::a(vsf::Ascii::lit("voice notes")));
        let file = vsf::VsfBuilder::new().add_section_direct(w).build().unwrap();
        assert!(declaration(&file).is_err());
    }

    fn shown(f: tatau::Fmt, parts: &[u64]) -> String {
        let mut s = String::new();
        write_version(&mut s, f, parts).unwrap();
        s
    }

    #[test]
    fn a_version_drops_its_leading_zero_parts_only() {
        let a = tatau::Fmt::new(tatau::Base::Arabic, tatau::Style::Words);
        assert_eq!(shown(a, &[0, 1, 0]), "1.0");
        assert_eq!(shown(a, &[0, 0, 3]), "3");
        assert_eq!(shown(a, &[0, 0, 0]), "0");
        assert_eq!(shown(a, &[]), "0");
        assert_eq!(shown(a, &[1, 2]), "1.2");
        assert_eq!(shown(a, &[2, 0, 1]), "2.0.1");
        assert_eq!(shown(a, &[0, 0, 2, 0, 0, 7, 1, 0, 0, 0, 65536, 0]), "2.0.0.7.1.0.0.0.65536.0");
        assert_eq!(shown(a, &[u64::MAX]), "18446744073709551615");
    }

    #[test]
    fn a_version_reads_in_the_persons_base() {
        assert_eq!(shown(tatau::Fmt::new(tatau::Base::Hex, tatau::Style::Words), &[0, 1, 10, 255]), "1.A.FF");
        // Dozenal digits, whole: twelve is Zila Zil, never a doubling count.
        let w = tatau::Fmt::new(tatau::Base::Dms, tatau::Style::Words);
        assert_eq!(shown(w, &[0, 1, 0]), "Zila.Zil");
        assert_eq!(shown(w, &[0, 0, 12]), "Zila Zil");
        assert_eq!(shown(w, &[0, 0, 0]), "Zil");
        assert_eq!(shown(tatau::Fmt::new(tatau::Base::Dms, tatau::Style::Words), &[1, 23]), "Zila.Zila Stelor");
        // Glyphs: the face's digit characters, packed.
        assert_eq!(shown(tatau::Fmt::new(tatau::Base::Dms, tatau::Style::Glyphs), &[0, 1, 13]), "\u{11}.\u{11}\u{11}");
    }

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    /// The update rule for the two channels (docs/KISTS.md "The development channel"): a device that does not follow is offered releases only; one that follows the newer of the two; one that stops following a development build is offered the release, older or not.
    #[test]
    fn the_update_follows_the_channel_asked() {
        use channel::{DEVELOPMENT as D, RELEASE as R};
        let (rel, dev) = ([1u8; 32], [2u8; 32]);
        let kist = |capsule: [u8; 32], version: &str, channel: u8| Kist { capsule, developer: [9; 32], option: [8; 32], name: String::from("Photon"), wants: Vec::new(), source: None, stowed: 0, version: Some(v(version)), channel, again: None, icon: None, unread: Vec::new(), stray_marks: Vec::new(), stray_behind: Vec::new() };
        let (v1, v2, v3) = (v("0.159.0"), v("0.160.0"), v("0.161.0"));
        // The directory: the release at 0.160.0 (index 0), a development build at 0.161.0 (index 1).
        let listed = [(0, &v2, R, &rel), (1, &v3, D, &dev)];
        let old = kist([7; 32], "0.159.0", R);
        assert_eq!(update_of(listed, &old, false), Some(0), "not following: the release");
        assert_eq!(update_of(listed, &old, true), Some(1), "following: the newer, the development build");
        let on_rel = kist(rel, "0.160.0", R);
        assert_eq!(update_of(listed, &on_rel, false), None, "on the release, not following: nothing");
        assert_eq!(update_of(listed, &on_rel, true), Some(1));
        let on_dev = kist(dev, "0.161.0", D);
        assert_eq!(update_of(listed, &on_dev, true), None, "on the newest, following: nothing");
        assert_eq!(update_of(listed, &on_dev, false), Some(0), "the hop back: the release, though older");
        // Following, and the release is the newer: the release.
        let ahead = [(0, &v3, R, &rel), (1, &v2, D, &dev)];
        assert_eq!(update_of(ahead, &kist([7; 32], "0.159.0", D), true), Some(0));
        // The same version on both: the release.
        let even = [(0, &v2, D, &dev), (1, &v2, R, &rel)];
        assert_eq!(update_of(even, &old, true), Some(1));
        // Only a development build listed: nothing offered to a device that does not follow; and a channel this build does not know is never offered.
        assert_eq!(update_of([(0, &v3, D, &dev)], &old, false), None);
        assert_eq!(update_of([(0, &v3, 2, &dev)], &old, true), None);
        // A release older than the stowed release is no update.
        assert_eq!(update_of([(0, &v1, R, &rel)], &kist([7; 32], "0.160.0", R), true), None);
        // The person's list keeps the channel (written only for a development build).
        let list = Kists { kists: alloc::vec![on_dev.clone(), on_rel.clone()], ..Kists::default() };
        let back = Kists::parse(&list.build(5).unwrap()).unwrap();
        assert_eq!((back.kists[0].channel, back.kists[1].channel), (D, R));
        assert_eq!(back, list);
        // A restow of the same capsule keeps it; a new capsule's is the caller's to set (the release until then).
        let mut l = list.clone();
        let i = l.stow(dev, [9; 32], [8; 32], &Decl { name: String::from("Photon"), wants: Vec::new(), marks: alloc::vec::Vec::new() });
        assert_eq!(l.kists[i].channel, D);
        let i = l.stow([3; 32], [9; 32], [8; 32], &Decl { name: String::from("Photon"), wants: Vec::new(), marks: alloc::vec::Vec::new() });
        assert_eq!(l.kists[i].channel, R);
    }

    #[test]
    fn versions_order_by_stage_then_parts() {
        // The owner's example: alpha 12, beta 1.0, beta 45.0, mainstream 1.0.0.
        assert!(v("12") < v("1.0"));
        assert!(v("1.0") < v("45.0"));
        assert!(v("45.0") < v("1.0.0"));
        assert!(v("9.9") < v("1.0.0"));
        assert!(v("999999") < v("0.1.0"));
        assert!(v("1.2.3") > v("1.2.2"));
        assert!(v("1.10") > v("1.9"));
        // Leading zero parts mean nothing.
        assert_eq!(v("0.1.0"), v("1.0"));
        assert_eq!(v("00000123"), v("123"));
        assert_eq!(v("0.0.0"), v("0"));
        assert_eq!(Version(Vec::new()), v("0"));
        assert_eq!(v("0.0.3").cmp(&v("3")), core::cmp::Ordering::Equal);
        assert!(v("0.0.3") < v("0.1.0"));
        // Inner and trailing zeros do count: 1.0 is a stage past 1.
        assert!(v("1") < v("1.0"));
        assert_ne!(v("1.0.0"), v("1.0"));
        // What is shown is what is compared.
        let a = tatau::Fmt::new(tatau::Base::Arabic, tatau::Style::Words);
        assert_eq!(shown(a, &v("0.1.0").0), shown(a, &v("1.0").0));
    }

    #[test]
    fn a_version_parses_and_round_trips_as_z_values() {
        assert_eq!(Version::parse("0.1.0"), Some(Version(alloc::vec![0, 1, 0])));
        assert_eq!(Version::parse("7"), Some(Version(alloc::vec![7])));
        assert_eq!(Version::parse("1.2.3.4.5.6.7.8.9"), Some(Version((1..10).collect())));
        for bad in ["", "1.", ".1", "1..2", "+1", "-1", "1.a", "1 .2", "18446744073709551616"] {
            assert_eq!(Version::parse(bad), None, "{bad:?}");
        }
        // Kept as written: the leading zeros ride in the signed bytes.
        let v = Version(alloc::vec![0, 1, 0, u64::MAX]);
        assert_eq!(Version::from_values(&v.values()).unwrap().0, v.0);
        assert!(Version::from_values(&[]).is_err());
        assert!(Version::from_values(&[VsfType::z(1), VsfType::u(2, false)]).is_err());
    }
}

/// The person's list through a process's Store grant on `kists.` (init, the map), a transfer at a time through a buffer on the stack (a heap may be a DMA region outside the arc, where a syscall's bytes would not land).
#[cfg(feature = "process")]
pub mod store {
    use super::*;

    /// A document of the `kists.` scope whole: Some(None) absent, None refused (nobody present, no grant).
    fn read_doc(cap: u64, name: &[u8]) -> Option<Option<Vec<u8>>> {
        let mut buf = [0u8; 4096];
        let mut doc = Vec::new();
        let whole = match ferros_sys::store_read_at(cap, name, 0, &mut buf) {
            ferros_sys::NOTHING => return Some(None),
            ferros_sys::ERR => return None,
            n => n as usize,
        };
        loop {
            let at = doc.len();
            // WHY: the length is the vault's; the last piece is shorter than the buffer.
            let n = (whole - at).min(buf.len());
            doc.extend_from_slice(&buf[..n]);
            if doc.len() >= whole {
                break;
            }
            ferros_sys::store_get_at(cap, name, doc.len(), &mut buf)?;
        }
        Some(Some(doc))
    }

    /// A document written whole; false when the vault did not take it.
    fn write_doc(cap: u64, name: &[u8], doc: &[u8]) -> bool {
        let mut buf = [0u8; 4096];
        let mut at = 0;
        while at < doc.len() {
            let n = (doc.len() - at).min(buf.len());
            buf[..n].copy_from_slice(&doc[at..at + n]);
            if !ferros_sys::store_set_at(cap, name, at, &buf[..n], at + n < doc.len()) {
                return false;
            }
            at += n;
        }
        true
    }

    /// The list as the vault holds it now: an empty list when none was ever written; None when the grant is refused (nobody present) or the document does not parse.
    pub fn read(cap: u64) -> Option<Kists> {
        // Absent is an empty list; refused (nobody present, no grant) is None, so nothing is ever written over a list that could not be read.
        match read_doc(cap, LIST)? {
            None => Some(Kists::default()),
            Some(doc) => Kists::parse(&doc).ok(),
        }
    }

    /// The list written whole, stamped `now` (Eagle oscillations); false when the vault did not take it.
    pub fn write(cap: u64, list: &Kists, now: i64) -> bool {
        let Ok(doc) = list.build(now) else { return false };
        write_doc(cap, LIST, &doc)
    }

    /// The kists this device leaves off its deck (`Hidden`): none when none was ever written; None when refused or unreadable.
    pub fn read_hidden(cap: u64) -> Option<Hidden> {
        match read_doc(cap, HIDDEN)? {
            None => Some(Hidden::default()),
            Some(doc) => Hidden::parse(&doc).ok(),
        }
    }

    /// This device's `Hidden` written whole (removed when it leaves nothing off); false when the vault did not take it.
    pub fn write_hidden(cap: u64, hidden: &Hidden, now: i64) -> bool {
        if hidden.kists.is_empty() {
            return ferros_sys::store_delete(cap, HIDDEN).is_some();
        }
        let Ok(doc) = hidden.build(now) else { return false };
        write_doc(cap, HIDDEN, &doc)
    }

    /// The list as this device shows it (`Kists::here`): the person's list less what this device leaves off its deck. None when either is refused. Never write it back whole: the list itself keeps the hidden kists for the person's other devices.
    pub fn read_here(cap: u64) -> Option<Kists> {
        Some(read(cap)?.here(&read_hidden(cap)?))
    }
}

/// A signed capsule from the host, if one was built (tools/mahere-kist.sh writes target/mahere.capsule.vsf): its declaration, identity and code section read as the kernel reads them. `cargo test -p ferros_kist -- --ignored`.
#[cfg(test)]
mod capsule_on_disk {
    extern crate std;
    use super::*;

    #[test]
    #[ignore]
    fn mahere_capsule_reads_as_the_kernel_reads_it() {
        let Ok(c) = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/mahere.capsule.vsf")) else { return };
        let d = declaration(&c).unwrap();
        std::println!("{} wants {:?}", d.name, d.wants.iter().map(|w| RIGHTS[w.0 as usize]).collect::<Vec<_>>());
        let (_, option) = identity(&c).unwrap();
        std::println!("option {:02x?}", &option[..4]);
        let (h, end) = VsfHeader::decode(&c).unwrap();
        let e = h.fields.iter().find(|f| f.name == "aarch64").unwrap();
        let at = (e.offset_bytes..e.offset_bytes + 64).find(|&p| c[p] == b'v' && c[p + 1] == b'b').unwrap();
        std::println!("header ends {end}, code section at {}, vb at {at}", e.offset_bytes);
        assert!(at < 1 << 16);
    }
}

/// A kist's capsule as its developer signs it (docs/KISTS.md "The capsule"; owner, 2026-11-10: "trust on first install"): the declaration, the developer's whole public bundle, the code, and an egg per scheme.
///
/// - **The bundle** rides in the `kist` section as one field `kb`, a value per scheme, each by its own key type: `ke` (Ed25519), `kvf` (Falcon-512), `kvs` (SPHINCS+). Read back by type marker, never by position, it is rebuilt into an `fgtw::pq::KeyBundle` whose commitment (`KeyBundle::commit`) is what the person's list pins for that developer. It is part of the file every egg signs.
/// - **One builder** ([`unsigned`]): the bridge (`capsule --kist`) and tools/kistcat (`kist`) both build a kist thru it, then sign it with `fgtw::release::sign_release`, so the two write the same capsule.
/// - A capsule from before 2026-11-10 carries no `kb`: it still reads (`bundle_of` gives None) and the bridge's development path still stows it as before; the network stower refuses it, as it has no bundle to check.
#[cfg(feature = "bundle")]
pub mod capsule {
    use super::*;
    use fgtw::fleet::scheme;
    use fgtw::pq::KeyBundle;

    /// The `kist` section's field that carries the developer's public bundle.
    pub const BUNDLE: &str = "kb";

    /// The code a capsule carries and how the kernel is to treat it (the bridge's `capsule` options; SANDBOX.md "Modes").
    #[derive(Clone, Copy, Debug)]
    pub struct Code<'a> {
        /// The flat image (`objcopy -O binary`).
        pub image: &'a [u8],
        /// A sandboxed image (tools/ferros-masked-build.sh): section `masked`; else native code, section `aarch64`.
        pub masked: bool,
        /// How many bytes of the image are instructions (the checker covers exactly those).
        pub text: Option<usize>,
        /// Fixed mode at arc size 2^K (masked only).
        pub fixed: Option<u32>,
        /// BTI landing pads (masked only).
        pub bti: bool,
    }

    /// The code's section: `masked` or `aarch64`, the image as `code` (`v` b), then the masked modes the kernel reads.
    pub fn code_section(c: &Code) -> VsfSection {
        let mut s = VsfSection::new(if c.masked { "masked" } else { "aarch64" });
        s.add_field("code", VsfType::v(b'b', c.image.to_vec()));
        if let Some(t) = c.text {
            s.add_field("text", VsfType::u(t, false));
        }
        if let Some(k) = c.fixed.filter(|_| c.masked) {
            s.add_field("fixed", VsfType::u(k as usize, false));
        }
        if c.masked && c.bti {
            s.add_field("bti", VsfType::u(1, false));
        }
        s
    }

    /// Whether a bundle's schemes are every family, with one lattice key: Ed25519, SLH-DSA and Falcon-512 or the Spirix lattice scheme (fgtw `release::verify_signed_by`'s rule). No single eggs, and never both lattice keys.
    pub fn whole(mask: scheme::Mask) -> bool {
        mask == scheme::MASK_ALL || mask == scheme::MASK_SPIRIX
    }

    /// The header slots a document signed by `bundle` reserves: an egg per scheme that bundle holds.
    /// Until 2026-12-23 every builder here reserved fgtw's `release_slots`, the release key's own slots, which were Falcon's for every signer; since the release key signs on the Spirix scheme they are that key's alone, and a Falcon developer's egg does not fit them.
    pub fn slots(bundle: &KeyBundle) -> Vec<(u8, usize)> {
        fgtw::pq::reserve_eggs(bundle.mask())
    }

    /// A bundle's keys as the `kb` field's values, each by its own type: Err for a scheme VSF has no key type for here.
    pub fn bundle_values(b: &KeyBundle) -> Result<Vec<VsfType>, &'static str> {
        let mut v = Vec::with_capacity(3);
        // The lattice key by its own scheme's type (vsf `eggs::key_type`): `kvf` for Falcon-512, `kvn` for the Spirix lattice scheme, which the release key signs with since fgtw 3b0930e (2026-12-23).
        for s in [scheme::ED25519, scheme::FALCON512, scheme::FN_DSA_512_SPIRIX, scheme::SPHINCS_PLUS] {
            let Some(k) = b.pubkey(s) else { continue };
            v.push(vsf::eggs::key_type(s, k.to_vec()).ok_or("a bundle with a scheme a kist cannot carry")?);
        }
        if v.len() as u32 != b.mask().count_ones() {
            return Err("a bundle with a scheme a kist cannot carry");
        }
        Ok(v)
    }

    /// The `kb` field's values back into a bundle, each key by its type marker. Anything else in the field, a scheme twice, a key of the wrong length or a bundle without every scheme refuses it (owner, 2026-11-10: a kist carries its developer's whole bundle, all three schemes).
    pub fn bundle_from_values(values: &[VsfType]) -> Result<KeyBundle, &'static str> {
        let mut keys = Vec::with_capacity(values.len());
        for v in values {
            let (VsfType::ke(k) | VsfType::kvf(k) | VsfType::kvn(k) | VsfType::kvs(k)) = v else { return Err("a value in the bundle that is no signing key") };
            keys.push((vsf::eggs::scheme_of_key(v).ok_or("a value in the bundle that is no signing key")?, k.clone()));
        }
        let b = KeyBundle::new_within(keys, scheme::MASK_KNOWN)?;
        if !whole(b.mask()) {
            return Err("a bundle without every scheme");
        }
        Ok(b)
    }

    /// The developer's bundle a capsule carries (`kist`'s `kb`), read from its first bytes; None for a capsule without one (before 2026-11-10). That the bundle's Ed25519 key is the capsule's developer, and that every egg verifies against it, is the caller's check ([`carried`] does the first).
    pub fn bundle_of(capsule: &[u8]) -> Result<Option<KeyBundle>, &'static str> {
        let Some(s) = section(capsule, "kist")? else { return Ok(None) };
        match s.get_field(BUNDLE) {
            Some(f) => bundle_from_values(&f.values).map(Some),
            None => Ok(None),
        }
    }

    /// The bundle a capsule carries, if it is its developer's: present, every scheme, and its Ed25519 key the header's (the kist's `developer`).
    pub fn carried(capsule: &[u8]) -> Result<KeyBundle, &'static str> {
        let b = bundle_of(capsule)?.ok_or("no developer bundle (kb)")?;
        let (developer, _) = identity(capsule)?;
        if b.ed25519() != developer {
            return Err("its bundle is not its developer's key");
        }
        Ok(b)
    }

    /// A kist's capsule, unsigned: stamped `made` (Eagle oscillations), its header naming the bundle's Ed25519 key with an empty egg slot per scheme the bundle holds (`slots`); then the `kist` section (name, option, the version when given, the developer's name when given, `kb`), the `wants` section, the code, and the `icon` section when given ([`crate::Icon`]). Sign it with `fgtw::release::sign_release` and the developer's `SigningBundle`.
    pub fn unsigned(d: &Decl, option: [u8; 32], version: Option<&Version>, developer_name: Option<&str>, icon: Option<&crate::Icon>, bundle: &KeyBundle, code: &Code, made: i64) -> Result<Vec<u8>, String> {
        unsigned_with_items(d, &ItemsDecl::default(), option, version, channel::RELEASE, developer_name, icon, bundle, code, made)
    }

    /// `unsigned` with the kinds of the hold the kist makes and opens (its `items` section, after `wants`; docs/STORE.md part 1): what a kist asking for the `items` right declares; and its channel ([`channel`]: `channel` after the version, written only for a development build, so a release capsule's bytes are what they were).
    #[allow(clippy::too_many_arguments)]
    pub fn unsigned_with_items(d: &Decl, items: &ItemsDecl, option: [u8; 32], version: Option<&Version>, chan: u8, developer_name: Option<&str>, icon: Option<&crate::Icon>, bundle: &KeyBundle, code: &Code, made: i64) -> Result<Vec<u8>, String> {
        let (mut k, w) = declaration_sections(d, Some(option));
        if let Some(v) = version {
            if v.0.is_empty() {
                return Err(String::from("a version with no parts"));
            }
            k.add_field_multi(VERSION, v.values());
        }
        match chan {
            channel::RELEASE => {}
            channel::DEVELOPMENT => k.add_field(CHANNEL, VsfType::u(chan as usize, false)),
            _ => return Err(alloc::format!("channel A#{chan}: a kist is a release (0) or a development build (1)")),
        }
        if let Some(n) = developer_name {
            k.add_field("developer", VsfType::a(vsf::Ascii::new(n).map_err(|e| alloc::format!("the developer's name {n:?}: {e} (a kist's text is ASCII, read by a no_std stower)"))?));
        }
        k.add_field_multi(BUNDLE, bundle_values(bundle).map_err(String::from)?);
        let mut b = vsf::VsfBuilder::new().creation_time_oscillations(made).signed_only_eggs(VsfType::ke(bundle.ed25519().to_vec()), &slots(bundle)).add_section_direct(k);
        if let Some(w) = w {
            b = b.add_section_direct(w);
        }
        if let Some(s) = marks_section(d) {
            b = b.add_section_direct(s);
        }
        if let Some(s) = items_section(items) {
            b = b.add_section_direct(s);
        }
        b = b.add_section_direct(code_section(code));
        // The icon after the code: the first 64 KiB, which the stower keeps (fetch::HEAD) and the kernel's launch reads the code's header from (process.rs `kist_need`), stay the header, the declaration and the code's start, whatever the icon weighs (up to about 31 KB).
        if let Some(i) = icon {
            b = b.add_section_direct(crate::icon_section(i));
        }
        b.build()
    }

    /// Why [`admit`] refused a capsule.
    #[derive(Clone, PartialEq, Debug)]
    pub enum Refused {
        /// It carries no bundle of its developer (`kb`), or one that does not read: nothing to check its eggs against.
        NoBundle,
        /// The bundle it carries is not its developer's: its Ed25519 key is not the header's, or (for Photon's release key) it is not the bundle fgtw pins.
        NotItsKey,
        /// An egg is missing or does not verify against the bundle.
        Eggs,
        /// The person trusted another bundle for this developer key on its first stow: the pin, for its words ("this kist is signed by a different key than <name>'s other kists").
        OtherKey(Pin),
    }

    /// A capsule admitted: the commitment to pin for its developer (None for Photon's release key, which fgtw pins for everyone) and the developer's name as the capsule gives it.
    #[derive(Clone, PartialEq, Debug)]
    pub struct Admitted {
        pub bundle: Option<[u8; 32]>,
        pub name: Option<String>,
    }

    /// The stow-time check of a kist's signature, the one rule for the network stower (payloads/kists) and the bridge's development path (owner, 2026-11-10: trust on first stow). From the capsule's first bytes (`first`, its header and declaration), its header's signer and eggs, and the hash the eggs sign (`file_hash`):
    /// 0. the bundle is the one the capsule carries (`kb`, every scheme), its Ed25519 key the kist's developer; for Photon's release key, the bundle fgtw pins (a carried one must be that one);
    /// 1. every egg verifies against it (`fgtw::pq::verify_eggs`, the release mask: no single eggs);
    /// 2. its commitment is the one the person's list pins for that developer, or none is pinned yet (then the caller pins it with [`Kists::trust`] when it writes the list).
    ///
    /// A capsule without `kb` (before 2026-11-10) is [`Refused::NoBundle`] unless its developer is the release key.
    pub fn admit(first: &[u8], signer: &[u8; 32], eggs: &[vsf::eggs::Egg], file_hash: &[u8; 32], list: &Kists) -> Result<Admitted, Refused> {
        let (developer, _) = identity(first).map_err(|_| Refused::NoBundle)?;
        if *signer != developer {
            return Err(Refused::NotItsKey);
        }
        let carried = bundle_of(first).map_err(|_| Refused::NoBundle)?;
        let name = developer_name_of(first).ok().flatten();
        let release = developer == fgtw::release::RELEASE_ED25519;
        // Photon's release key has two pinned bundles, one a lattice scheme (fgtw `release_bundles`: Falcon-512 thru v164, the Spirix scheme after): a carried one must be one of them, and a capsule that carries none is held to the one whose schemes its eggs are of.
        let pinned = fgtw::release::release_bundles();
        let laid = fgtw::pq::egg_mask(eggs);
        let bundle = match (release, carried) {
            (true, None) => match pinned.into_iter().find(|p| p.mask() == laid) {
                Some(p) => p,
                None => return Err(Refused::Eggs),
            },
            (true, Some(b)) if pinned.contains(&b) => b,
            (true, Some(_)) => return Err(Refused::NotItsKey),
            (false, None) => return Err(Refused::NoBundle),
            (false, Some(b)) if b.ed25519() == developer => b,
            (false, Some(_)) => return Err(Refused::NotItsKey),
        };
        // Every egg of the bundle's own schemes, which `bundle_of` and the pins hold to every family (`whole`).
        if !whole(bundle.mask()) || !fgtw::pq::verify_eggs(eggs, &bundle, file_hash, bundle.mask()) {
            return Err(Refused::Eggs);
        }
        if release {
            return Ok(Admitted { bundle: None, name });
        }
        let commit = bundle.commit();
        match list.judge(&developer, &commit) {
            Trust::Other(p) => Err(Refused::OtherKey(p)),
            _ => Ok(Admitted { bundle: Some(commit), name }),
        }
    }

    /// The person's words for a refusal, with the pinned developer's name when there is one (else their key's first bytes, G# hex).
    pub fn refusal_words(r: &Refused) -> String {
        match r {
            Refused::NoBundle => String::from("it does not carry its developer's keys"),
            Refused::NotItsKey => String::from("the keys it carries are not its developer's"),
            Refused::Eggs => String::from("its signature does not check out"),
            Refused::OtherKey(p) => alloc::format!("this kist is signed by a different key than {}'s other kists", pin_name(p)),
        }
    }

    /// A pin's developer as the person reads it: the name their first kist gave, or their key's first four bytes.
    pub fn pin_name(p: &Pin) -> String {
        match &p.name {
            Some(n) => n.clone(),
            None => alloc::format!("G#{:02X}{:02X}_{:02X}{:02X}", p.developer[0], p.developer[1], p.developer[2], p.developer[3]),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        extern crate std;
        use fgtw::pq::{FleetSigner, SigningBundle};

        fn decl() -> Decl {
            Decl { name: String::from("Clock"), wants: alloc::vec![(0, String::from("to draw the rings"))], marks: alloc::vec::Vec::new() }
        }

        fn signed(key: &SigningBundle, name: Option<&str>) -> Vec<u8> {
            let code = Code { image: &[7u8; 256], masked: true, text: Some(128), fixed: None, bti: false };
            fgtw::release::sign_release(unsigned(&decl(), [5; 32], Some(&Version(alloc::vec![0, 1, 0])), name, None, &key.public(), &code, 9).unwrap(), key).unwrap()
        }

        #[test]
        fn the_carried_bundle_round_trips_and_verifies() {
            let key = SigningBundle::developer(&[3; 32], "TEST_DEVELOPER");
            let c = signed(&key, Some("Test Developer"));
            let b = carried(&c).unwrap();
            assert_eq!(b, key.public());
            assert_eq!(b.to_bytes(), key.public().to_bytes());
            assert_eq!(b.commit(), key.public().commit());
            // Every egg against the carried bundle, as the stower checks it.
            fgtw::release::verify_signed_by(&c, &b.ed25519(), &b).unwrap();
            assert_eq!(declaration(&c).unwrap(), decl());
            assert_eq!(identity(&c).unwrap(), (key.keypair().public.to_bytes(), [5; 32]));
            assert_eq!(developer_name_of(&c).unwrap().as_deref(), Some("Test Developer"));
            // The version is in the signed declaration.
            assert_eq!(version_of(&c).unwrap(), Some(Version(alloc::vec![0, 1, 0])));
            assert_eq!(want_codes(&c).unwrap(), alloc::vec![0]);
            // No icon given, none carried.
            assert_eq!(crate::icon_of(&c).unwrap(), None);
            assert_eq!(crate::icon_hp(&c).unwrap(), None);
        }

        /// A key on the Spirix lattice scheme, as Photon's release key signs since fgtw 3b0930e: its bundle is carried by its own key type, its capsule reserves its own slots, and the stower's check holds it to every egg of that bundle.
        #[test]
        fn a_key_on_the_spirix_scheme_is_carried_and_admitted() {
            let key = SigningBundle::developer_moved(&[3; 32], "TEST_DEVELOPER");
            assert_eq!(key.public().mask(), scheme::MASK_SPIRIX);
            let c = signed(&key, Some("Test Developer"));
            assert_eq!(carried(&c).unwrap(), key.public());
            let (signer, eggs, file_hash) = vsf::verification::header_eggs(&c).unwrap();
            assert_eq!(fgtw::pq::egg_mask(&eggs), scheme::MASK_SPIRIX);
            assert!(admit(&c, &signer, &eggs, &file_hash, &crate::Kists::default()).is_ok());
            // The same developer's Falcon eggs under the Spirix bundle's capsule are no signature of it.
            let falcon = SigningBundle::developer(&[3; 32], "TEST_DEVELOPER");
            let other = signed(&falcon, Some("Test Developer"));
            let (_, falcon_eggs, falcon_hash) = vsf::verification::header_eggs(&other).unwrap();
            assert!(matches!(admit(&c, &signer, &falcon_eggs, &falcon_hash, &crate::Kists::default()), Err(Refused::Eggs)));
            // A bundle with both lattice keys, or with one family short, is no kist's bundle.
            assert!(!whole(scheme::MASK_ALL | scheme::MASK_SPIRIX));
            assert!(!whole(scheme::MASK_BASE));
        }

        #[test]
        fn the_icon_rides_the_signed_declaration() {
            let key = SigningBundle::developer(&[3; 32], "TEST_DEVELOPER");
            // The icon's own document, as tools/app-icons writes it (vsf's flat image section, `g2t`), read into the capsule's section unchanged.
            let av1 = alloc::vec![0x12u8, 0, 0x0A, 0x0B, 7, 7, 7];
            let doc = vsf::builders::compressed_image_encoded(av1.clone(), vsf::visual::Encoding::Gamma2Tanh).unwrap();
            let icon = crate::icon_document(&doc).unwrap();
            assert_eq!(icon, crate::Icon { av1: av1.clone(), encoding: vsf::visual::Encoding::Gamma2Tanh, primaries: None });
            let code = Code { image: &[7u8; 256], masked: true, text: Some(128), fixed: None, bti: false };
            let c = fgtw::release::sign_release(unsigned(&decl(), [5; 32], None, None, Some(&icon), &key.public(), &code, 9).unwrap(), &key).unwrap();
            fgtw::release::verify_signed_by(&c, &key.public().ed25519(), &key.public()).unwrap();
            assert_eq!(crate::icon_of(&c).unwrap(), Some(icon.clone()));
            // Its content identity is the BLAKE3 of the section as written; another build of the kist with the same icon has the same one, another icon another.
            let hp = crate::icon_hp(&c).unwrap().unwrap();
            assert_eq!(hp, ferros_thing::icon(&crate::icon_section(&icon).encode()));
            let again = fgtw::release::sign_release(unsigned(&decl(), [5; 32], Some(&Version(alloc::vec![0, 2])), None, Some(&icon), &key.public(), &code, 10).unwrap(), &key).unwrap();
            assert_eq!(crate::icon_hp(&again).unwrap(), Some(hp));
            let other = crate::Icon { av1: alloc::vec![0x12u8, 0, 0x0A, 0x0B, 8], encoding: vsf::visual::Encoding::Gamma2Tanh, primaries: None };
            let changed = fgtw::release::sign_release(unsigned(&decl(), [5; 32], None, None, Some(&other), &key.public(), &code, 9).unwrap(), &key).unwrap();
            assert_ne!(crate::icon_hp(&changed).unwrap(), Some(hp));
            // The kist is the same thing in all three.
            assert_eq!(identity(&c).unwrap(), identity(&changed).unwrap());
            // The declaration reads as before, and the icon sits after the code, out of the first bytes the stower and the kernel read.
            assert_eq!(declaration(&c).unwrap(), decl());
            let at = |s: &[u8]| (0..c.len() - s.len()).find(|&i| c[i..i + s.len()] == *s).unwrap();
            assert!(at(&av1) > at(&[7u8; 256]));
            // A gamma 2 icon is untagged, as vsf's flat image section has it, and reads back as gamma 2.
            let plain = crate::Icon { av1: av1.clone(), encoding: vsf::visual::Encoding::Gamma2, primaries: None };
            let s = crate::icon_section(&plain);
            assert!(s.get_field("encoding").is_none());
            assert_eq!(crate::icon_from(&s).unwrap(), plain);
            // A foreign encoding, or pixels that are not AV1, are refused.
            let mut srgb = VsfSection::new(crate::ICON);
            srgb.add_field("pixels", VsfType::v(b'a', av1.clone()));
            srgb.add_field("encoding", VsfType::a(vsf::Ascii::checked("encoding", String::from("srgb"))));
            assert!(crate::icon_from(&srgb).is_err());
            // What its codes are (2026-11-24): `vsf` kept and read back, a changed hp from the untagged icon's; other primaries refused.
            let kept = crate::Icon { av1: av1.clone(), encoding: vsf::visual::Encoding::Gamma2Tanh, primaries: Some(vsf::visual::Primaries::Vsf) };
            let s = crate::icon_section(&kept);
            assert_eq!(crate::icon_from(&s).unwrap(), kept);
            assert_ne!(ferros_thing::icon(&s.encode()), hp);
            let mut wide = VsfSection::new(crate::ICON);
            wide.add_field("pixels", VsfType::v(b'a', av1.clone()));
            wide.add_field("primaries", VsfType::a(vsf::Ascii::checked("primaries", String::from("rec2020"))));
            assert!(crate::icon_from(&wide).is_err());
            let mut foreign = VsfSection::new(crate::ICON);
            foreign.add_field("pixels", VsfType::v(b'a', av1.clone()));
            foreign.add_field("primaries", VsfType::a(vsf::Ascii::checked("primaries", String::from("srgb"))));
            assert!(crate::icon_from(&foreign).is_err());
            let mut raw = VsfSection::new(crate::ICON);
            raw.add_field("pixels", VsfType::v(b'e', av1));
            assert!(crate::icon_from(&raw).is_err());
        }

        /// A kist asking for `items` carries its kinds in the signed capsule, read back by the kernel's `items_of` at launch; the signature still verifies.
        #[test]
        fn the_items_kinds_are_signed_with_the_capsule() {
            let key = SigningBundle::developer(&[3; 32], "TEST_DEVELOPER");
            let code = Code { image: &[7u8; 256], masked: true, text: Some(128), fixed: None, bti: false };
            let d = Decl { name: String::from("Lumis"), wants: alloc::vec![(ITEMS, String::from("to keep what you shoot"))], marks: alloc::vec::Vec::new() };
            let items = ItemsDecl { makes: alloc::vec![([1; 32], String::from("the stills and clips you take"))], opens: alloc::vec![([2; 32], String::from("your scans"))] };
            let c = fgtw::release::sign_release(unsigned_with_items(&d, &items, [5; 32], None, channel::RELEASE, None, None, &key.public(), &code, 9).unwrap(), &key).unwrap();
            fgtw::release::verify_signed_by(&c, &key.public().ed25519(), &key.public()).unwrap();
            assert_eq!(items_of(&c).unwrap(), items);
            assert_eq!(want_codes(&c).unwrap(), alloc::vec![ITEMS]);
            assert_eq!(items_of(&signed(&key, None)).unwrap(), ItemsDecl::default());
        }

        #[test]
        fn a_tampered_bundle_fails() {
            let key = SigningBundle::developer(&[3; 32], "TEST_DEVELOPER");
            let c = signed(&key, None);
            // A byte of the Falcon key in `kb` changed: the eggs no longer verify over the file, and against the changed bundle they never could.
            let falcon = key.public().pubkey(scheme::FALCON512).unwrap().to_vec();
            let at = (0..c.len() - falcon.len()).find(|&i| c[i..i + falcon.len()] == falcon[..]).unwrap() + (falcon.len() >> 1);
            let mut t = c.clone();
            t[at] ^= 1;
            let b = carried(&t).unwrap();
            assert_ne!(b.commit(), key.public().commit());
            assert!(fgtw::release::verify_signed_by(&t, &b.ed25519(), &b).is_err());
            assert!(fgtw::release::verify_signed_by(&t, &key.public().ed25519(), &key.public()).is_err());
            // Another developer's bundle put in whole (signed by them): its Ed25519 key is not the header's.
            let other = SigningBundle::developer(&[4; 32], "TEST_DEVELOPER");
            let code = Code { image: &[7u8; 256], masked: true, text: Some(128), fixed: None, bti: false };
            let mut u = unsigned(&decl(), [5; 32], None, None, None, &other.public(), &code, 9).unwrap();
            // The header names this key, the bundle another: built by hand, as an attacker would.
            let ed_other = other.public().ed25519();
            let ed_mine = key.public().ed25519();
            let h = (0..u.len() - 32).find(|&i| u[i..i + 32] == ed_other[..]).unwrap();
            u[h..h + 32].copy_from_slice(&ed_mine);
            let forged = fgtw::release::sign_release(u, &key).unwrap();
            assert_eq!(carried(&forged), Err("its bundle is not its developer's key"));
        }

        #[test]
        fn an_old_capsule_without_a_bundle_still_reads() {
            let (k, w) = declaration_sections(&decl(), Some([5; 32]));
            let code = Code { image: &[1u8; 16], masked: false, text: None, fixed: None, bti: false };
            let key = SigningBundle::release(&[6; 32]);
            let u = vsf::VsfBuilder::new().signed_only_eggs(VsfType::ke(key.keypair().public.to_bytes().to_vec()), &slots(&key.public())).add_section_direct(k).add_section_direct(w.unwrap()).add_section_direct(code_section(&code)).build().unwrap();
            let c = fgtw::release::sign_release(u, &key).unwrap();
            assert_eq!(bundle_of(&c), Ok(None));
            assert!(carried(&c).is_err());
            assert_eq!(declaration(&c).unwrap(), decl());
            assert_eq!(version_of(&c), Ok(None));
        }

        /// The stower's steps for one capsule: admit, then (as its store stage does) pin and keep the kist in the list.
        fn stow(list: &mut Kists, c: &[u8]) -> Result<Trust, Refused> {
            // vsf's reader checks the Ed25519 egg as it reads the header: a capsule changed anywhere fails here already.
            let Ok((signer, eggs, file_hash)) = vsf::verification::header_eggs(c) else { return Err(Refused::Eggs) };
            let a = admit(c, &signer, &eggs, &file_hash, list)?;
            let (developer, option) = identity(c).unwrap();
            let t = match a.bundle {
                Some(b) => list.trust(&developer, &b, a.name.as_deref(), 7),
                None => Trust::Same,
            };
            list.stow(*blake3::hash(c).as_bytes(), developer, option, &declaration(c).unwrap());
            Ok(t)
        }

        #[test]
        fn trust_on_first_stow() {
            let key = SigningBundle::developer(&[3; 32], "TEST_DEVELOPER");
            let mut list = Kists::default();
            // The first kist by this developer pins its bundle, under the name it gives.
            let first = signed(&key, Some("Test Developer"));
            assert_eq!(stow(&mut list, &first), Ok(Trust::First));
            assert_eq!(list.pins, alloc::vec![Pin { developer: key.public().ed25519(), bundle: key.public().commit(), name: Some(String::from("Test Developer")), pinned: 7, unread: Vec::new() }]);
            // The pin round trips thru the list's document, and a list from before (no pin section) reads as none pinned.
            let back = Kists::parse(&list.build(8).unwrap()).unwrap();
            assert_eq!(back, list);
            // A second kist (an update) with the same bundle stows.
            let update = signed(&key, Some("Someone Else"));
            assert_eq!(stow(&mut list, &update), Ok(Trust::Same));
            assert_eq!(list.pins.len(), 1);
            assert_eq!(list.pins[0].name.as_deref(), Some("Test Developer"), "the first kist's name stands");
            // The same Ed25519 key with other post-quantum halves (another label: another bundle, every egg its own and valid) is refused, named by the pin.
            let other = SigningBundle::developer(&[3; 32], "ANOTHER_LABEL");
            assert_eq!(other.public().ed25519(), key.public().ed25519());
            assert_ne!(other.public().commit(), key.public().commit());
            let c = signed(&other, Some("Test Developer"));
            let r = stow(&mut list, &c).unwrap_err();
            assert_eq!(refusal_words(&r), "this kist is signed by a different key than Test Developer's other kists");
            assert_eq!(list.pins[0].bundle, key.public().commit(), "the pin stands");
            // An unstow keeps the pin, as it keeps answers: the other bundle is still refused.
            let (d, o) = identity(&first).unwrap();
            list.remove(&d, &o);
            assert!(list.kists.is_empty());
            assert!(matches!(stow(&mut list, &c), Err(Refused::OtherKey(_))));
            // Without the bundle the eggs cannot be checked: a capsule with no kb is not admitted (not the release key's).
            let (k, w) = declaration_sections(&decl(), Some([5; 32]));
            let code = Code { image: &[1u8; 16], masked: true, text: Some(16), fixed: None, bti: false };
            let u = vsf::VsfBuilder::new().signed_only_eggs(VsfType::ke(key.public().ed25519().to_vec()), &slots(&key.public())).add_section_direct(k).add_section_direct(w.unwrap()).add_section_direct(code_section(&code)).build().unwrap();
            let bare = fgtw::release::sign_release(u, &key).unwrap();
            assert_eq!(stow(&mut Kists::default(), &bare), Err(Refused::NoBundle));
            // A capsule whose eggs do not verify against the bundle it carries.
            let mut t = first.clone();
            let n = t.len();
            t[n - 1] ^= 1;
            assert_eq!(stow(&mut Kists::default(), &t), Err(Refused::Eggs));
            // The stower's own path (eggs from the streamed head, the hash it computed): eggs over another hash do not verify.
            let (signer, eggs, mut file_hash) = vsf::verification::header_eggs(&first).unwrap();
            file_hash[0] ^= 1;
            assert_eq!(admit(&first, &signer, &eggs, &file_hash, &Kists::default()), Err(Refused::Eggs));
            // Eggs of another bundle over the right hash: the post-quantum eggs do not verify against the carried bundle.
            let (_, other_eggs, other_hash) = vsf::verification::header_eggs(&c).unwrap();
            let (_, _, first_hash) = vsf::verification::header_eggs(&first).unwrap();
            assert_ne!(other_hash, first_hash);
            let mixed: Vec<vsf::eggs::Egg> = eggs.iter().filter(|e| e.scheme == scheme::ED25519).cloned().chain(other_eggs.into_iter().filter(|e| e.scheme != scheme::ED25519)).collect();
            assert_eq!(admit(&first, &signer, &mixed, &first_hash, &Kists::default()), Err(Refused::Eggs));
        }

        /// A development build says so in its signed declaration, and is checked exactly as a release is: the same eggs, the same admit; a channel this build does not know is never signed, nor read as a release.
        #[test]
        fn a_development_build_is_signed_and_checked_as_a_release() {
            let key = SigningBundle::developer(&[3; 32], "TEST_DEVELOPER");
            let code = Code { image: &[7u8; 256], masked: true, text: Some(128), fixed: None, bti: false };
            let build = |chan: u8| unsigned_with_items(&decl(), &ItemsDecl::default(), [5; 32], Some(&Version(alloc::vec![0, 2])), chan, None, None, &key.public(), &code, 9);
            let dev = fgtw::release::sign_release(build(channel::DEVELOPMENT).unwrap(), &key).unwrap();
            assert_eq!(channel_of(&dev), Ok(channel::DEVELOPMENT));
            let (signer, eggs, file_hash) = vsf::verification::header_eggs(&dev).unwrap();
            assert_eq!(admit(&dev, &signer, &eggs, &file_hash, &Kists::default()).unwrap().bundle, Some(key.public().commit()));
            // A release writes no field at all: its bytes are what a release's were before channels.
            let rel = build(channel::RELEASE).unwrap();
            assert_eq!(channel_of(&rel), Ok(channel::RELEASE));
            assert_eq!(rel, unsigned(&decl(), [5; 32], Some(&Version(alloc::vec![0, 2])), None, None, &key.public(), &code, 9).unwrap());
            assert!(build(2).is_err());
            // A channel past the two, or not an unsigned: refused when read.
            assert!(channel_value(&[VsfType::u(2, false)]).is_err());
            assert!(channel_value(&[VsfType::a(vsf::Ascii::checked("x", String::from("development")))]).is_err());
            assert!(channel_value(&[]).is_err());
        }

        #[test]
        fn a_bundle_short_of_a_scheme_is_refused() {
            let key = SigningBundle::developer(&[3; 32], "TEST_DEVELOPER");
            let v = bundle_values(&key.public()).unwrap();
            assert_eq!(v.len(), 3);
            assert!(bundle_from_values(&v[..2]).is_err());
            assert!(bundle_from_values(&[v[0].clone(), v[0].clone(), v[1].clone(), v[2].clone()]).is_err());
            assert!(bundle_from_values(&[v[0].clone(), v[1].clone(), VsfType::hb(alloc::vec![0; 32])]).is_err());
        }

        /// The Clock's capsule as tools/clock-kist.sh writes it (target/kists/clock.capsule.vsf), streamed thru the stower's intake in pieces and admitted as the stower admits it: `cargo test -p ferros_kist --features bundle -- --ignored`.
        #[test]
        #[ignore]
        fn the_clock_capsule_admits_as_the_stower_streams_it() {
            let Ok(c) = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/kists/clock.capsule.vsf")) else { return };
            let mut intake = crate::fetch::Intake::new();
            for piece in c.chunks(1 << 12) {
                intake.update(piece).unwrap();
            }
            let t = intake.finish().unwrap();
            assert_eq!(t.address, *blake3::hash(&c).as_bytes());
            let mut list = Kists::default();
            let a = admit(&t.first, &t.head.signer, &t.head.eggs, &t.file_hash, &list).unwrap();
            let (developer, option) = identity(&t.first).unwrap();
            assert_eq!(list.trust(&developer, &a.bundle.unwrap(), a.name.as_deref(), 1), Trust::First);
            std::println!("{} by {:?}: developer {:02X?}, option {:02X?}, wants {:?}, bundle {:02X?}", declaration(&t.first).unwrap().name, a.name, &developer[..4], &option[..4], want_codes(&t.first).unwrap(), &a.bundle.unwrap()[..4]);
        }
    }
}

/// A kist's entry (docs/KIST-DISTRIBUTION.md 1.0): one kist version as its developer states it, signed with every egg; the one form for every developer.
#[cfg(feature = "bundle")]
pub mod entry;

/// The kist directory (docs/KISTS.md "The directory"; docs/KIST-DISTRIBUTION.md 1.1): the bootstrap copy of the list of kists anyone may stow, at `kists.fgtw.org/kists.vsf` over plain HTTP, built by tools/kistcat from developers' signed entries and read by the device's stower.
///
/// - **It vouches for nothing.** Anyone may list a kist and no account stows one. Each entry is its developer's own signed word ([`crate::entry`]), carried byte for byte, and verifies alone; the device checks the capsule's blake3 against its entry, and the capsule's developer signature and declaration against the entry and the person's pin, at stow.
/// - **One VSF document**, stamped with its Eagle time: per kist a section `kist` holding its entry (`entry`, the signed file as one blob), and a section `metrics` per kist (by developer and option).
/// - **One entry form** (owner, 2026-11-24: "One entry format, yes."): the directory's own per-kist fields and the manifest pointer are gone, and no reader is kept for them.
#[cfg(feature = "directory")]
pub mod directory {
    use super::*;
    pub use crate::entry::Entry;

    /// The host the device fetches from (plain HTTP: the device has no TLS), and the directory's exact path on it.
    pub const HOST: &str = "kists.fgtw.org";
    pub const PATH: &str = "/kists.vsf";

    /// A capsule's own path on a host, by its blake3 (lowercase hex): `/capsules/<blake3>.vsf`. Where tools/kistcat publishes a capsule (kists.fgtw.org for commons kists, the developer's own host for the rest), and where a restore asks for any capsule the person's list names, listed or not (the stower checks the hash and the developer's signature whoever served the bytes).
    pub fn capsule_path(blake3: &[u8; 32]) -> String {
        alloc::format!("/capsules/{}.vsf", crate::entry::hex(blake3))
    }

    #[cfg(test)]
    mod path {
        /// A capsule's path on the directory's host is the one tools/kistcat has published at since 2026-11-10: `/capsules/` and its blake3 in lowercase hex.
        #[test]
        fn capsule_path_is_its_blake3() {
            let mut b = [0u8; 32];
            for (k, x) in b.iter_mut().enumerate() {
                *x = (k as u8).wrapping_mul(37) ^ 0xA5;
            }
            let want: alloc::string::String = b.iter().map(|x| alloc::format!("{x:02x}")).collect();
            assert_eq!(super::capsule_path(&b), alloc::format!("/capsules/{want}.vsf"));
        }
    }

    /// The directory: when it was made (Eagle oscillations), the key that signed it (None for one made unsigned, `build_open`, while the project key is not chosen), its kists' verified entries in listed order, and how many entries it carried that did not verify (left out, never shown).
    #[derive(Clone, PartialEq, Debug)]
    pub struct Directory {
        pub made: i64,
        pub signer: Option<[u8; 32]>,
        pub kists: Vec<Entry>,
        pub skipped: usize,
    }

    /// The `kist` section carrying one entry, byte for byte.
    fn kist_section(doc: &[u8]) -> VsfSection {
        let mut s = VsfSection::new("kist");
        s.add_field("entry", VsfType::v(b'b', doc.to_vec()));
        s
    }

    /// The `metrics` section of one entry: the kist's identity, and no dimension yet (owner, 2026-11-10: "not a single dimensional star system").
    fn metrics_section(e: &Entry) -> VsfSection {
        let mut s = VsfSection::new("metrics");
        s.add_field("developer", VsfType::ke(e.developer.to_vec()));
        s.add_field("option", VsfType::hR(e.option.to_vec()));
        s
    }

    /// The sections for these signed entries, each checked first: one that does not verify is refused here, so a directory is never built with one.
    fn sections(entries: &[Vec<u8>]) -> Result<Vec<VsfSection>, String> {
        let mut out = Vec::with_capacity(entries.len() << 1);
        for doc in entries {
            let e = crate::entry::verify(doc)?;
            out.push(kist_section(doc));
            out.push(metrics_section(&e));
        }
        Ok(out)
    }

    /// The directory as a complete VSF document stamped `made` (Eagle oscillations), its header naming `signer` (the project key's Ed25519 half) with an empty egg slot per scheme of `mask`, the signer's own schemes, for the signer to fill (`fgtw::release::sign_release`).
    pub fn build_unsigned(entries: &[Vec<u8>], made: i64, signer: [u8; 32], mask: fgtw::fleet::scheme::Mask) -> Result<Vec<u8>, String> {
        let mut b = vsf::VsfBuilder::new().creation_time_oscillations(made).signed_only_eggs(VsfType::ke(signer.to_vec()), &fgtw::pq::reserve_eggs(mask));
        for s in sections(entries)? {
            b = b.add_section_direct(s);
        }
        b.build()
    }

    /// The directory UNSIGNED: provenance only, no signer, while the project key is not chosen (owner, 2026-11-10). Every entry in it verifies alone, so the device reads it with each entry checked and nothing else (KIST-DISTRIBUTION.md open question 14).
    pub fn build_open(entries: &[Vec<u8>], made: i64) -> Result<Vec<u8>, String> {
        let mut b = vsf::VsfBuilder::new().creation_time_oscillations(made).provenance_only();
        for s in sections(entries)? {
            b = b.add_section_direct(s);
        }
        b.build()
    }

    /// The directory from entries each already verified when they were taken (fgtw.org's append, KIST-DISTRIBUTION.md 1.6: every egg checked as it came in), read for shape only, so assembling it costs no signature checks however many it lists. The device still verifies each one alone ([`parse_directory`]).
    pub fn build_held(entries: &[Vec<u8>], made: i64) -> Result<Vec<u8>, String> {
        let mut b = vsf::VsfBuilder::new().creation_time_oscillations(made).provenance_only();
        for doc in entries {
            let e = crate::entry::read(doc).map_err(String::from)?;
            b = b.add_section_direct(kist_section(doc)).add_section_direct(metrics_section(&e));
        }
        b.build()
    }

    /// The directory's entries, each verified alone (`entry::verify`: every egg against the bundle it carries); one that does not verify is left out and counted. Two entries of one kist (developer and option) in one channel: the newer version is kept (KIST-DISTRIBUTION.md 1.3); a development entry never replaces the release one, nor the other way (docs/KISTS.md "The development channel"), so a kist lists at most one of each. A section of another name is skipped. Whether the directory as a whole was signed is [`verify_directory`]'s.
    pub fn parse_directory(doc: &[u8]) -> Result<Directory, &'static str> {
        let (header, end) = VsfHeader::decode(doc).map_err(|_| "not a VSF file")?;
        let signer = match &header.signer_pubkey {
            // WHY: the key's length is the document's; anything but 32 bytes is no Ed25519 key.
            Some(VsfType::ke(k)) => Some(k[..].try_into().map_err(|_| "a signer key that is not Ed25519")?),
            Some(_) => return Err("a signer key that is not Ed25519"),
            None => None,
        };
        let made = header.creation_time.as_ref().and_then(|t| t.as_eagle()).ok_or("no creation time")?;
        let sections = header.sections(doc, end).map_err(|_| "sections that do not parse")?;
        let mut kists: Vec<Entry> = Vec::new();
        let mut skipped = 0usize;
        for s in sections.iter().filter(|s| s.name == "kist") {
            let blob = s.get_field("entry").and_then(|f| f.values.iter().find_map(|v| if let VsfType::v(_, b) = v { Some(b) } else { None }));
            let Some(e) = blob.and_then(|b| crate::entry::verify(b).ok()) else {
                skipped += 1;
                continue;
            };
            match kists.iter_mut().find(|k| k.developer == e.developer && k.option == e.option && k.channel == e.channel) {
                Some(k) if e.version > k.version => *k = e,
                Some(_) => {}
                None => kists.push(e),
            }
        }
        Ok(Directory { made, signer, kists, skipped })
    }

    /// The directory, if every egg of `project` (the ferros project key's public bundle, pinned by the reader) verifies over it and its header names that key, then [`parse_directory`].
    pub fn verify_directory(doc: &[u8], project: &fgtw::pq::KeyBundle) -> Result<Directory, String> {
        fgtw::release::verify_signed_by(doc, &project.ed25519(), project)?;
        parse_directory(doc).map_err(String::from)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        extern crate std;
        use fgtw::pq::{FleetSigner, SigningBundle};

        fn entry(key: &SigningBundle, option: u8, version: &[u64]) -> Vec<u8> {
            entry_in(key, option, version, crate::channel::RELEASE)
        }

        fn entry_in(key: &SigningBundle, option: u8, version: &[u64], channel: u8) -> Vec<u8> {
            let e = Entry {
                developer: key.public().ed25519(),
                option: [option; 32],
                name: String::from("Clock"),
                developer_name: None,
                version: Version(version.to_vec()),
                channel,
                capsule: [option ^ 2 ^ channel ^ version[0] as u8; 32],
                size: 700,
                icon: None,
                bundle: key.public(),
                about: String::from("the time, drawn as rings"),
                web: alloc::vec![String::from("http://example.org/capsules/ab.vsf")],
            };
            fgtw::release::sign_release(crate::entry::unsigned(&e, 3).unwrap(), key).unwrap()
        }

        #[test]
        fn build_verify_round_trip() {
            let dev = SigningBundle::developer(&[3; 32], "TEST_DEVELOPER");
            let project = SigningBundle::developer(&[9; 32], "TEST_PROJECT");
            let entries = alloc::vec![entry(&dev, 1, &[0, 1, 0]), entry(&dev, 4, &[2])];
            let unsigned = build_unsigned(&entries, 5, project.keypair().public.to_bytes(), project.public().mask()).unwrap();
            let doc = fgtw::release::sign_release(unsigned, &project).unwrap();
            let d = verify_directory(&doc, &project.public()).unwrap();
            assert_eq!(d.kists.len(), 2);
            assert_eq!(d.kists[0], crate::entry::verify(&entries[0]).unwrap());
            assert_eq!((d.made, d.skipped), (5, 0));
            let other = SigningBundle::developer(&[4; 32], "TEST_PROJECT");
            assert!(verify_directory(&doc, &other.public()).is_err());
        }

        #[test]
        fn an_unsigned_directory_reads_each_entry_checked() {
            let dev = SigningBundle::developer(&[3; 32], "TEST_DEVELOPER");
            let good = entry(&dev, 1, &[1]);
            let doc = build_open(&[good.clone()], 5).unwrap();
            let d = parse_directory(&doc).unwrap();
            assert_eq!((d.signer, d.kists.len(), d.skipped), (None, 1, 0));
            // An entry changed after its developer signed it is refused at build, and left out at read.
            let mut bad = good.clone();
            let n = bad.len();
            bad[n - 1] ^= 1;
            assert!(build_open(&[bad.clone()], 5).is_err());
            let mut b = vsf::VsfBuilder::new().creation_time_oscillations(5).provenance_only();
            b = b.add_section_direct(kist_section(&good)).add_section_direct(kist_section(&bad));
            let d = parse_directory(&b.build().unwrap()).unwrap();
            assert_eq!((d.kists.len(), d.skipped), (1, 1));
        }

        #[test]
        fn the_newer_entry_of_a_kist_is_kept() {
            let dev = SigningBundle::developer(&[3; 32], "TEST_DEVELOPER");
            // 45.0 is newer than 12 by the stage rule, and 1.0.0 newer still.
            let doc = build_open(&[entry(&dev, 1, &[45, 0]), entry(&dev, 1, &[12]), entry(&dev, 1, &[1, 0, 0])], 5).unwrap();
            let d = parse_directory(&doc).unwrap();
            assert_eq!(d.kists.len(), 1);
            assert_eq!(d.kists[0].version.0, alloc::vec![1, 0, 0]);
        }

        /// Per kist per channel: a newer development entry sits beside the release, never in its place, and an older one beside a newer release is kept too.
        #[test]
        fn each_channel_keeps_its_own_newest() {
            let dev = SigningBundle::developer(&[3; 32], "TEST_DEVELOPER");
            let with = |version: &[u64], chan: u8| entry_in(&dev, 1, version, chan);
            let doc = build_open(&[with(&[2], crate::channel::RELEASE), with(&[3], crate::channel::DEVELOPMENT), with(&[4], crate::channel::DEVELOPMENT), with(&[1], crate::channel::RELEASE)], 5).unwrap();
            let d = parse_directory(&doc).unwrap();
            assert_eq!(d.kists.len(), 2);
            assert_eq!((d.kists[0].channel, d.kists[0].version.0.clone()), (crate::channel::RELEASE, alloc::vec![2]));
            assert_eq!((d.kists[1].channel, d.kists[1].version.0.clone()), (crate::channel::DEVELOPMENT, alloc::vec![4]));
        }
    }
}
