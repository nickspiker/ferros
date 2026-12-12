//! Attest to approve (owner, 2026-11-24; docs/AUTH.md "Approve on the attest screen"): a protective change, and a change to a setting under a "require attest" guard, is approved on the attest screen itself, never on a second handle-entry screen.
//!
//! The owner, 2026-11-24: asking for such a setting "should immediately lock the device anyways and drop to the attest screen, pending success to apply the setting and the button instead of attest ... should say 'approve' or similar and keep the user locked out if fail." The screen and its button stand; the lock at the ask ended on 2026-12-08 (below).
//! And: "for any debatable settings you could add a toggle that requires attest, and to untoggle, of course requires an attest but then after that your kid can change it all day long until you toggle 'require attest' on again."
//!
//! A failed try does not cancel (owner, 2026-12-08: "the failed approval, if they type it wrong or tap it shouldn't cancel. just back should cancel. Approve should be the dominant button that gives infinite tries and no timers for entering the correct handle."): a wrong handle or a tag that does not open leaves the request waiting, for any number of tries, nothing counted and nothing timed (`after_try`). Back cancels it (`back_cancels`): nothing applied.
//! This replaces two parts of the 2026-11-24 rule, under which a failed attest dropped the request and there was no Decline ("You can toggle off again if you screw up.").
//!
//! An ask does not lock (owner, 2026-12-08: "So back button needs to actually go back, not drop the user at the attest screen if they decide not to approve a change."). The person stays present while the request waits: the approve's screen comes up over what they were doing, the handle typed there is compared with the seed the kernel holds for the person present (`how`, `Try::Compare`; the compare in registers of retype.rs), and nothing is locked or unlocked for it. Back, and a good approve, each leave the person where they were, present (`settle`, `back`, `screen_goes`).
//! This replaces the rest of the 2026-11-24 rule ("should immediately lock the device anyways and drop to the attest screen", "keep the user locked out if fail"): until 2026-12-08 the ask locked at once, so Back left the person on the plain attest screen with the handle to type just to be where they were.
//! A request that waits while nobody is present (the identity locked for another reason after the ask) is approved as before that day, by the attest's own unlock (`Try::Unlock`).
//!
//! Shared by the kernel, which holds the request and applies it, the attest screen (ahau), which shows what it approves, and the settings pages (payloads/map), which ask.
//! A request is a kind and one number, never text: the screen says what it approves in the person's own words from the kind (ferros_lang), so the requester cannot put words of its own on the attest screen.

/// No request.
pub const NONE: u8 = 0;
/// Attest at boot on: the kernel keeps the seed of the handle typed at the approve and turns the setting on.
pub const ATTEST_AT_BOOT_ON: u8 = 1;
/// Attest at boot off.
pub const ATTEST_AT_BOOT_OFF: u8 = 2;
/// Android on for this device: the person's acceptance of the disclaimer kept (if it is not yet) and Android allowed.
pub const ANDROID_ON: u8 = 3;
/// Remove this device from its identity (docs/AUTH.md "Remove this device"): approved here, carried out by the identity service, which the kernel lets erase only with this approval held.
pub const REMOVE_DEVICE: u8 = 4;
/// A "require attest" guard off: the number is the guard (`guard`).
pub const GUARD_OFF: u8 = 5;
/// The battery's charge cap, under its guard: the number is the cap in mV.
pub const CHARGE_CAP: u8 = 6;
// Kind 7 was what this device starts into until 2026-12-12, when the owner removed that setting ("ferros should always be default"): no kind now, refused as any unknown one.
/// Developer mode on, under its guard: approved here, carried out by the settings pages, which take the approval from the kernel.
pub const DEVELOPER: u8 = 8;
/// Bind a new device to the identity (owner, 2026-11-24: "the fleet page does nothing unique until you press 'bind new device' or similar, then it does the scan/tap enable, all that"): approved here, the add flow opened by the identity service once it holds the roots again, which takes the approval from the kernel as it opens it (one approve, one opening).
pub const FLEET_ADD: u8 = 9;
/// Shred this device's copy of the identity (fgtw::security, the Security page; owner, 2026-11-24): its keys destroyed and its data deleted, the device staying in the fleet so the next attest brings everything back from it. Approved here, carried out by the identity service, which the kernel lets erase only with this approval held (SYS_UNLOCK op 15, the shred bit); the device restarts at the attest screen.
pub const SHRED: u8 = 10;
/// Revoke another device of the fleet (fgtw::security): the number is the first seven bytes of its key, big-endian (`device_arg`). Approved here, carried out by the identity service, which takes the approval and signs the chain's Lock op, the worker's refusal and a fresh fleet key without it.
pub const REVOKE: u8 = 11;
/// Reinstate a revoked device of the fleet: the number as for `REVOKE`. Carried out by the identity service as a revoke is.
pub const REINSTATE: u8 = 12;

/// "Allow unlocking" (docs/FLASHER.md "Updating while locked" (b), the Security page): the number is 1 for on, 0 for off. The OEM-unlocking flag the bootloader reads, kept in `frp`; applied by the kernel (ferros_kernel frp.rs), which writes it once the approve settles.
pub const ALLOW_UNLOCK: u8 = 13;

/// Install an update (docs/FLASHER.md "Updating while locked" (a)): the boot image the kernel holds checked (the release signed by the ferros key, the image's BLAKE3 the release's, its rollback index not below the running one) written to the slot not running, read back and made the slot the next boot starts. The number is the image's (`image_arg`), so an approve given for one image never writes another. Applied by the kernel (ferros_kernel update.rs), off the kernel lock once the approve settles; the restart into it is a separate request after.
pub const UPDATE: u8 = 14;

/// Device remote control on (docs/FLEET-SESSION.md "Device remote control, the switch"; the owner, 2026-12-08: "If I'm attested, it should be able to control my entire fleet, hence why it's off by default for a new device."): this device then answers a fleet session from the person's other attested devices. Applied by the kernel, which keeps it in the device's settings document (ferros_kernel settings.rs `REMOTE_CONTROL`).
pub const REMOTE_CONTROL_ON: u8 = 15;
/// Device remote control off: a pair with on, as attest at boot's two are (the owner as relayed by the Photon session, 2026-12-08: "attest gated both ways"). Applied by the kernel; every open session ends as it is.
pub const REMOTE_CONTROL_OFF: u8 = 16;

/// Admit a computer (docs/KISTS.md "A signed offer", ferros_kist::host; owner, 2026-12-09: "get that tap to stow thing gone so you can do it without me"): its signed offers of an update to a kist the person already stowed are then stowed with no tap. The number is the first seven bytes of the computer's Ed25519 key (`host_arg`), which the attest screen shows (`host_words`) for the person to compare with what the computer shows. Asked only by the kernel, for a key whose possession it has checked (the cable's `ferros.host`); applied by the kernel, which keeps the key in the device's settings document.
pub const HOST_ADMIT: u8 = 17;
/// Every admitted computer forgotten: after it no offer is stowed without the person's tap. A pair with `HOST_ADMIT`, behind the approve as device remote control's off is. Applied by the kernel.
pub const HOST_OFF: u8 = 18;

/// An admitted computer's request number: the first seven bytes of its key, big-endian, as a device's is (`device_arg`).
pub const fn host_arg(key: &[u8; 32]) -> u64 {
    device_arg(key)
}

/// A computer's request number in the words the attest screen, the Fleet page and the computer itself all show: `G#` and the seven bytes as fourteen hexadecimal digits in groups of four, the first byte first.
/// One function for every place it is shown, so the person compares like with like.
pub fn host_words(arg: u64, o: &mut impl core::fmt::Write) -> core::fmt::Result {
    o.write_str("G#")?;
    // The seven bytes are bits 55 to 0 of the number (`device_arg`), four bits a digit, fourteen digits.
    for digit in 0..14u32 {
        if digit != 0 && digit & 3 == 0 {
            o.write_char(' ')?;
        }
        let nibble = (arg >> (52 - digit * 4)) as u8 & 15;
        o.write_char(b"0123456789ABCDEF"[nibble as usize] as char)?;
    }
    Ok(())
}

/// An image's request number: the first seven bytes of its BLAKE3, big-endian, as a device's is of its key (`device_arg`). Seven bytes tell two images apart but by a 2^-56 chance a pair, and the kernel checks the whole BLAKE3 against the release besides.
pub const fn image_arg(blake3: &[u8; 32]) -> u64 {
    device_arg(blake3)
}

/// A device's request number: the first seven bytes of its key, big-endian, which fit a request's number (`ARG_MAX`). Seven bytes name one device among a fleet's members (a collision among them is a 2^-56 chance a pair); the identity service matches it against the fold and acts only on a single match.
pub const fn device_arg(key: &[u8; 32]) -> u64 {
    u64::from_be_bytes([0, key[0], key[1], key[2], key[3], key[4], key[5], key[6]])
}

/// Whether `key` is the device a request number names.
pub const fn device_is(arg: u64, key: &[u8; 32]) -> bool {
    device_arg(key) == arg
}

/// The "require attest" guards (each a bit of the device setting `guards`, kept in the device's settings document): which setting each protects.
/// Turning a guard on needs nothing (tightening is always safe); turning it off is an approve (`GUARD_OFF`); while it is on, changing its setting is an approve too.
pub mod guard {
    /// The battery's charge cap (`super::CHARGE_CAP`).
    pub const CHARGE_CAP: u8 = 0;
    // Guard 1 was what this device starts into until 2026-12-12, when the owner removed that setting: no guard now (`known` refuses it), and the other two keep their numbers, which the person's space names their facts by.
    /// Developer mode (`super::DEVELOPER`).
    pub const DEVELOPER: u8 = 2;
    /// Every guard there is, as bits.
    pub const ALL: u64 = 1 << CHARGE_CAP | 1 << DEVELOPER;

    /// Whether `g` names a guard.
    pub const fn known(g: u64) -> bool {
        g < 64 && ALL >> g & 1 == 1
    }

    /// Whether guard `g` is on in `bits`.
    pub const fn on(bits: u64, g: u8) -> bool {
        bits >> g & 1 == 1
    }
}

/// One request: what is to change, and its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request {
    pub kind: u8,
    pub arg: u64,
}

/// The largest number a request carries: the word keeps the kind in its low byte.
pub const ARG_MAX: u64 = u64::MAX >> 8;

impl Request {
    /// A request, when the kind is one and its number is one that kind takes; None otherwise.
    /// The kernel checks again what only it can know (a cap the battery takes, the image an update names).
    pub const fn new(kind: u8, arg: u64) -> Option<Request> {
        let ok = match kind {
            ATTEST_AT_BOOT_ON | ATTEST_AT_BOOT_OFF | ANDROID_ON | REMOVE_DEVICE | DEVELOPER | FLEET_ADD | SHRED | REMOTE_CONTROL_ON | REMOTE_CONTROL_OFF | HOST_OFF => arg == 0,
            REVOKE | REINSTATE | UPDATE | HOST_ADMIT => arg <= ARG_MAX,
            GUARD_OFF => guard::known(arg),
            // A cap in mV: the battery's own range is the kernel's check (process.rs `charge_cv_ok`); here only that it is a number a word carries.
            CHARGE_CAP => arg != 0 && arg <= ARG_MAX,
            ALLOW_UNLOCK => arg <= 1,
            _ => false,
        };
        if ok { Some(Request { kind, arg }) } else { None }
    }

    /// The request as one word: the kind in bits 0-7, the number above.
    pub const fn word(self) -> u64 {
        self.kind as u64 | self.arg << 8
    }

    /// A word read back; None for 0 (no request) and for anything `new` refuses.
    pub const fn from_word(w: u64) -> Option<Request> {
        Request::new(w as u8, w >> 8)
    }

    /// Whether the kernel carries the change out itself as the approve settles.
    /// The others (the removal, developer mode, the add flow's opening, a shred, a revoke, a reinstatement) are carried out by a process, which the kernel lets act only while the approval is held for it (`kernel` false: held until taken or until the next lock).
    pub const fn kernel(self) -> bool {
        !matches!(self.kind, REMOVE_DEVICE | DEVELOPER | FLEET_ADD | SHRED | REVOKE | REINSTATE)
    }

    /// Whether the attest screen hands the identity's roots to the identity service again once this is approved with the person present all along (an approve after a lock hands them always, as any attest does).
    /// A revoke and a reinstatement: the identity service looks for the approval the kernel holds once after each handing of the roots, on that edge alone (payloads/fgtw security.rs `security_step`), so without the handing an approved one would never be taken.
    /// The removal and a shred hand them on their own way (payloads/ahau `remove_approved`), and are not named here.
    /// Every other request is settled with the identity service left as it is. Attest at boot's two need no handing: the service follows the setting itself at its next pass and keeps or forgets its own copy of the roots it holds (payloads/fgtw `follow_persist`).
    pub const fn hands_roots(self) -> bool {
        matches!(self.kind, REVOKE | REINSTATE)
    }

    /// The guard this request is the change of, when it is a guarded setting's: changing it needs the approve only while that guard is on.
    pub const fn guard(self) -> Option<u8> {
        match self.kind {
            CHARGE_CAP => Some(guard::CHARGE_CAP),
            DEVELOPER => Some(guard::DEVELOPER),
            _ => None,
        }
    }
}

/// How the kernel takes a try at an attest (a handle typed, a tag held).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Try {
    /// The attest's own unlock: no request waits (a plain attest), or one waits and nobody is present (the identity locked for another reason after the ask), where the unlock is also the approve, as every approve was until 2026-12-08.
    Unlock,
    /// A request waits and the person is present: the seed is compared with the one held for them, in registers, and nothing is locked or unlocked, whichever way it comes out.
    /// `keep`: the request is attest at boot on, and a seed that is the person's is kept for the next boot (never a tag's: the kernel refuses a tag for it before any try).
    Compare { keep: bool },
}

/// How a try is taken with `waiting` the request and `present` whether a person is (owner, 2026-12-08: "So back button needs to actually go back").
pub const fn how(waiting: Option<Request>, present: bool) -> Try {
    match waiting {
        Some(r) if present => Try::Compare { keep: r.kind == ATTEST_AT_BOOT_ON },
        _ => Try::Unlock,
    }
}

/// What a try or a Back leaves: the request still waiting, the request to apply now (at most this one, at most once: it is the one that waited, and it waits no longer), and whether a person is present after.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct After {
    pub waiting: Option<Request>,
    pub apply: Option<Request>,
    pub present: bool,
}

/// A try settled: `present` whether a person was present before it, `good` whether it was the person's (the seed compared the same, or the unlock opened).
/// Good: the request is applied and waits no longer, and the person is present. Not good: it waits as it was with nothing applied, and whoever was present still is (a compare locks nothing; an unlock that fails leaves the device locked as it was).
/// No count of tries and no time is an input.
pub const fn settle(waiting: Option<Request>, present: bool, good: bool) -> After {
    After { waiting: after_try(waiting, good), apply: if good { waiting } else { None }, present: present || good }
}

/// The helm's Back on the approve's screen: the request dropped when Back cancels (`back_cancels`), nothing applied either way, and whoever was present still is.
pub const fn back(waiting: Option<Request>, entry: bool, present: bool) -> After {
    After { waiting: if back_cancels(waiting, entry) { None } else { waiting }, apply: None, present }
}

/// Whether the approve's screen leaves the glass once its request is settled or cancelled, back to what was under it: a person is present and the identity service holds their roots (`service` its state byte, as `crate::attest_screen` reads it).
/// Otherwise it stays as the plain attest screen: nobody present is a locked device, and a service with no roots needs the handle typed to hand them over.
pub const fn screen_goes(present: bool, service: u8) -> bool {
    present && service != crate::SERVICE_NO_ROOTS
}

/// The request that waits after a try at its approve (a handle typed, a tag held): none once the try was the person's (the kernel took the request and applied it, or holds it for the process that carries it out), the same request after any try that was not.
/// No count of tries and no time is an input: there is nothing here a limit or a delay could be made from.
pub const fn after_try(waiting: Option<Request>, opened: bool) -> Option<Request> {
    if opened { None } else { waiting }
}

/// Whether the helm's Back cancels a request on the attest screen: one waits and the screen is at its entry (`entry`: the handle's box and the Approve button, no later step of an attest in front, whose own step back Back is then).
pub const fn back_cancels(waiting: Option<Request>, entry: bool) -> bool {
    waiting.is_some() && entry
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    /// A request waits thru any number of failed tries, as it was, and is gone at the try that opens.
    #[test]
    fn a_failed_try_never_cancels() {
        for r in [Request { kind: UPDATE, arg: image_arg(&[G; 32]) }, Request { kind: ATTEST_AT_BOOT_ON, arg: 0 }, Request { kind: REMOVE_DEVICE, arg: 0 }, Request { kind: CHARGE_CAP, arg: 4300 }, Request { kind: REMOTE_CONTROL_ON, arg: 0 }] {
            let mut waiting = Some(r);
            for _ in 0..1 << 12 {
                waiting = after_try(waiting, false);
                assert_eq!(waiting, Some(r));
            }
            assert_eq!(after_try(waiting, true), None);
        }
        // With none waiting a try makes none: a plain attest stays plain.
        assert_eq!(after_try(None, false), None);
        assert_eq!(after_try(None, true), None);
    }

    /// Back cancels only a request that waits, and only at the entry; after any failed try it still does.
    #[test]
    fn back_cancels_a_waiting_request_at_the_entry() {
        let r = Some(Request { kind: UPDATE, arg: 1 });
        assert!(back_cancels(r, true));
        assert!(back_cancels(after_try(r, false), true));
        // A later step of an attest in front: Back is that step's own.
        assert!(!back_cancels(r, false));
        // The plain attest screen: nothing to cancel.
        assert!(!back_cancels(None, true));
        assert!(!back_cancels(after_try(r, true), true));
    }

    /// Every kind there is, with a number it takes.
    const EVERY: [Request; 18] = [
        Request { kind: HOST_ADMIT, arg: host_arg(&[G; 32]) },
        Request { kind: HOST_OFF, arg: 0 },
        Request { kind: ATTEST_AT_BOOT_ON, arg: 0 },
        Request { kind: ATTEST_AT_BOOT_OFF, arg: 0 },
        Request { kind: ANDROID_ON, arg: 0 },
        Request { kind: REMOVE_DEVICE, arg: 0 },
        Request { kind: GUARD_OFF, arg: guard::DEVELOPER as u64 },
        Request { kind: CHARGE_CAP, arg: 4300 },
        Request { kind: DEVELOPER, arg: 0 },
        Request { kind: FLEET_ADD, arg: 0 },
        Request { kind: SHRED, arg: 0 },
        Request { kind: REVOKE, arg: 5 },
        Request { kind: REINSTATE, arg: 5 },
        Request { kind: ALLOW_UNLOCK, arg: 1 },
        Request { kind: UPDATE, arg: image_arg(&[G; 32]) },
        Request { kind: REMOTE_CONTROL_ON, arg: 0 },
        Request { kind: REMOTE_CONTROL_OFF, arg: 0 },
        Request { kind: ALLOW_UNLOCK, arg: 0 },
    ];

    /// The kernel's side as these functions make it: who is present, what waits, and every request applied, in order.
    struct Device {
        present: bool,
        waiting: Option<Request>,
        applied: std::vec::Vec<Request>,
        /// Locks and unlocks made, to show a compare makes none.
        cycles: usize,
    }

    impl Device {
        /// A person present and `r` asked: an ask locks nothing.
        fn asked(r: Request) -> Device {
            Device { present: true, waiting: Some(r), applied: std::vec::Vec::new(), cycles: 0 }
        }

        /// A try at the attest: `right` whether the handle typed (or the tag held) is the person's.
        fn attest(&mut self, right: bool) -> Try {
            let t = how(self.waiting, self.present);
            if t == Try::Unlock {
                // An unlock locks whatever was open first.
                self.cycles += 1;
                self.present = false;
            }
            let a = settle(self.waiting, self.present, right);
            self.waiting = a.waiting;
            self.present = a.present;
            self.applied.extend(a.apply);
            t
        }

        fn back(&mut self, entry: bool) {
            let a = back(self.waiting, entry, self.present);
            self.waiting = a.waiting;
            self.present = a.present;
            self.applied.extend(a.apply);
        }
    }

    /// Back with a request waiting (owner, 2026-12-08: "So back button needs to actually go back, not drop the user at the attest screen if they decide not to approve a change."): the person is present as they were, nothing is applied, nothing waits, and the screen goes.
    #[test]
    fn back_leaves_the_person_present_and_nothing_applied() {
        for r in EVERY {
            let mut d = Device::asked(r);
            d.back(true);
            assert!(d.present, "{}", r.kind);
            assert_eq!(d.waiting, None);
            assert!(d.applied.is_empty());
            assert_eq!(d.cycles, 0);
            assert!(screen_goes(d.present, 3));
            // After wrong tries too.
            let mut d = Device::asked(r);
            for _ in 0..1 << 4 {
                d.attest(false);
            }
            d.back(true);
            assert!(d.present && d.waiting.is_none() && d.applied.is_empty() && d.cycles == 0);
            // A handle typed after Back approves nothing: it is a plain attest.
            assert_eq!(how(d.waiting, d.present), Try::Unlock);
            assert_eq!(settle(d.waiting, d.present, true).apply, None);
        }
    }

    /// A wrong handle: the request waits as it was, the person is present as they were, nothing is applied and nothing locked, for any number of tries.
    #[test]
    fn a_wrong_handle_leaves_the_request_waiting_and_the_person_present() {
        for r in EVERY {
            let mut d = Device::asked(r);
            for _ in 0..1 << 12 {
                assert_eq!(d.attest(false), Try::Compare { keep: r.kind == ATTEST_AT_BOOT_ON });
                assert!(d.present, "{}", r.kind);
                assert_eq!(d.waiting, Some(r));
                assert!(d.applied.is_empty());
                assert_eq!(d.cycles, 0);
                // The approve's screen stays up: its request waits.
                assert!(!back_cancels(d.waiting, false));
            }
        }
    }

    /// A right handle: exactly the request that waited is applied, once, the person present as they were with no lock and no unlock; a second right handle applies nothing more.
    #[test]
    fn a_right_handle_applies_once_and_leaves_the_person_present() {
        for r in EVERY {
            let mut d = Device::asked(r);
            d.attest(false);
            assert_eq!(d.attest(true), Try::Compare { keep: r.kind == ATTEST_AT_BOOT_ON });
            assert!(d.present, "{}", r.kind);
            assert_eq!(d.waiting, None);
            assert_eq!(d.applied, [r]);
            assert_eq!(d.cycles, 0);
            assert!(screen_goes(d.present, 3));
            // Nothing waits: the next attest is a plain one and applies nothing.
            assert_eq!(d.attest(true), Try::Unlock);
            assert_eq!(d.applied, [r]);
        }
    }

    /// Only attest at boot on keeps the seed typed at its approve.
    #[test]
    fn only_attest_at_boot_on_keeps_the_seed() {
        for r in EVERY {
            assert_eq!(how(Some(r), true), Try::Compare { keep: r.kind == ATTEST_AT_BOOT_ON }, "{}", r.kind);
        }
    }

    /// A request that waits with nobody present (locked for another reason after the ask) is approved by the attest's own unlock, as before 2026-12-08: it waits thru a failed unlock, the device locked, and a good one applies it once and leaves the person present.
    #[test]
    fn a_request_waiting_while_locked_is_approved_by_the_unlock() {
        for r in EVERY {
            let mut d = Device::asked(r);
            d.present = false;
            assert_eq!(d.attest(false), Try::Unlock);
            assert!(!d.present);
            assert_eq!(d.waiting, Some(r));
            assert!(d.applied.is_empty());
            // Back there cancels and leaves the device locked on the plain attest screen.
            let b = back(d.waiting, true, d.present);
            assert_eq!(b, After { waiting: None, apply: None, present: false });
            assert!(!screen_goes(b.present, 3));
            assert_eq!(d.attest(true), Try::Unlock);
            assert!(d.present);
            assert_eq!(d.applied, [r]);
        }
        // No request: a plain attest, present or not.
        assert_eq!(how(None, true), Try::Unlock);
        assert_eq!(how(None, false), Try::Unlock);
    }

    /// The screen goes only for a person present whose roots the identity service holds; with none there it stays for the handle that hands them over.
    #[test]
    fn the_screen_goes_only_over_a_person_in_the_services_hands() {
        for service in 0..=255u8 {
            assert!(!screen_goes(false, service));
            assert_eq!(screen_goes(true, service), service != crate::SERVICE_NO_ROOTS, "{service}");
        }
    }

    /// The roots are handed again for a revoke and a reinstatement, and for nothing else.
    #[test]
    fn who_hands_roots() {
        for r in EVERY {
            assert_eq!(r.hands_roots(), matches!(r.kind, REVOKE | REINSTATE), "{}", r.kind);
        }
    }

    /// Every request a settings page makes reads back from its word as it was made.
    const G: u8 = 167;

    /// A device key's number names it and no other key with other first seven bytes.
    #[test]
    fn device_numbers() {
        let mut k = [G; 32];
        assert!(device_is(device_arg(&k), &k));
        assert!(device_arg(&k) <= ARG_MAX);
        let a = device_arg(&k);
        k[6] ^= 1;
        assert!(!device_is(a, &k));
        k[6] ^= 1;
        k[7] ^= 1;
        assert!(device_is(a, &k), "the eighth byte on is not in the number");
    }

    #[test]
    fn word_round_trip() {
        let all = [
            Request { kind: ATTEST_AT_BOOT_ON, arg: 0 },
            Request { kind: ATTEST_AT_BOOT_OFF, arg: 0 },
            Request { kind: ANDROID_ON, arg: 0 },
            Request { kind: REMOVE_DEVICE, arg: 0 },
            Request { kind: GUARD_OFF, arg: guard::CHARGE_CAP as u64 },
            Request { kind: GUARD_OFF, arg: guard::DEVELOPER as u64 },
            Request { kind: CHARGE_CAP, arg: 4300 },
            Request { kind: DEVELOPER, arg: 0 },
            Request { kind: FLEET_ADD, arg: 0 },
            Request { kind: SHRED, arg: 0 },
            Request { kind: REVOKE, arg: device_arg(&[G; 32]) },
            Request { kind: REINSTATE, arg: ARG_MAX },
            Request { kind: ALLOW_UNLOCK, arg: 0 },
            Request { kind: ALLOW_UNLOCK, arg: 1 },
            Request { kind: UPDATE, arg: image_arg(&[G; 32]) },
            Request { kind: REMOTE_CONTROL_ON, arg: 0 },
            Request { kind: REMOTE_CONTROL_OFF, arg: 0 },
            Request { kind: HOST_ADMIT, arg: host_arg(&[G; 32]) },
            Request { kind: HOST_ADMIT, arg: 0 },
            Request { kind: HOST_OFF, arg: 0 },
        ];
        for r in all {
            assert_eq!(Request::new(r.kind, r.arg), Some(r));
            assert_eq!(Request::from_word(r.word()), Some(r));
        }
    }

    /// No request, an unknown kind, and a number its kind does not take are refused.
    #[test]
    fn refused() {
        assert_eq!(Request::from_word(0), None);
        // 7 was what the device starts into until 2026-12-12.
        for kind in [NONE, 7, 19, 255] {
            assert_eq!(Request::new(kind, 0), None, "{kind}");
        }
        assert_eq!(Request::new(ATTEST_AT_BOOT_ON, 1), None);
        assert_eq!(Request::new(REMOVE_DEVICE, 7), None);
        assert_eq!(Request::new(SHRED, 1), None);
        // Device remote control's two take no number.
        assert_eq!(Request::new(REMOTE_CONTROL_ON, 1), None);
        assert_eq!(Request::new(REMOTE_CONTROL_OFF, 1), None);
        // Admitting a computer takes a key's number, no more than seven bytes of it; forgetting them all takes none.
        assert_eq!(Request::new(HOST_ADMIT, ARG_MAX + 1), None);
        assert_eq!(Request::new(HOST_OFF, 1), None);
        assert_eq!(Request::new(REVOKE, ARG_MAX + 1), None);
        assert_eq!(Request::new(GUARD_OFF, 3), None);
        assert_eq!(Request::new(GUARD_OFF, 64), None);
        assert_eq!(Request::new(GUARD_OFF, u64::MAX), None);
        // Guard 1 was the start-into guard until 2026-12-12: no guard now.
        assert_eq!(Request::new(GUARD_OFF, 1), None);
        assert_eq!(Request::new(ALLOW_UNLOCK, 2), None);
        assert_eq!(Request::new(UPDATE, ARG_MAX + 1), None);
        assert_eq!(Request::new(CHARGE_CAP, 0), None);
        assert_eq!(Request::new(CHARGE_CAP, ARG_MAX + 1), None);
    }

    /// The guarded changes name their guards, the protective ones none, and every guard is one `ALL` holds.
    #[test]
    fn guards() {
        for (kind, arg, g) in [(CHARGE_CAP, 4200, Some(guard::CHARGE_CAP)), (DEVELOPER, 0, Some(guard::DEVELOPER)), (ATTEST_AT_BOOT_ON, 0, None), (ANDROID_ON, 0, None), (REMOVE_DEVICE, 0, None), (GUARD_OFF, 0, None), (REMOTE_CONTROL_ON, 0, None), (REMOTE_CONTROL_OFF, 0, None)] {
            let r = Request::new(kind, arg).unwrap();
            assert_eq!(r.guard(), g, "{kind}");
            if let Some(g) = g {
                assert!(guard::known(g as u64));
            }
        }
        assert!(guard::on(guard::ALL, guard::DEVELOPER));
        assert!(!guard::on(0, guard::CHARGE_CAP));
        assert!(!guard::known(63));
        assert!(!guard::known(1), "the start-into guard went with its setting, and its number is no guard");
        assert_eq!(guard::ALL, 1 | 1 << 2);
    }

    /// Only the removal, developer mode and the add flow's opening are a process's to carry out.
    #[test]
    fn who_applies() {
        assert!(!Request::new(REMOVE_DEVICE, 0).unwrap().kernel());
        assert!(!Request::new(FLEET_ADD, 0).unwrap().kernel());
        assert!(!Request::new(DEVELOPER, 0).unwrap().kernel());
        assert!(!Request::new(SHRED, 0).unwrap().kernel());
        assert!(!Request::new(REVOKE, 5).unwrap().kernel());
        assert!(!Request::new(REINSTATE, 5).unwrap().kernel());
        for kind in [ATTEST_AT_BOOT_ON, ATTEST_AT_BOOT_OFF, ANDROID_ON, REMOTE_CONTROL_ON, REMOTE_CONTROL_OFF] {
            assert!(Request::new(kind, 0).unwrap().kernel());
        }
        assert!(Request::new(CHARGE_CAP, 4200).unwrap().kernel());
        assert!(Request::new(GUARD_OFF, 2).unwrap().kernel());
        assert!(Request::new(ALLOW_UNLOCK, 1).unwrap().kernel());
        assert!(Request::new(UPDATE, 1).unwrap().kernel());
        // Admitting a computer and forgetting them all: the kernel's own, never held for a process, and under no guard.
        assert!(Request::new(HOST_ADMIT, 5).unwrap().kernel());
        assert!(Request::new(HOST_OFF, 0).unwrap().kernel());
        assert_eq!(Request::new(HOST_ADMIT, 5).unwrap().guard(), None);
        assert_eq!(Request::new(HOST_OFF, 0).unwrap().guard(), None);
    }

    /// A computer's number in words: the key's first seven bytes, the first byte first, the same for every key that shares them and different for one that does not.
    #[test]
    fn host_numbers_in_words() {
        let mut key = [0u8; 32];
        for (i, b) in key.iter_mut().enumerate() {
            *b = (i as u8) << 4 | (15 - (i as u8 & 15));
        }
        let words = |k: &[u8; 32]| {
            let mut s = std::string::String::new();
            host_words(host_arg(k), &mut s).unwrap();
            s
        };
        assert_eq!(words(&key), "G#0F1E 2D3C 4B5A 69");
        assert_eq!(words(&[0xFF; 32]), "G#FFFF FFFF FFFF FF");
        assert_eq!(words(&[0; 32]), "G#0000 0000 0000 00");
        let was = words(&key);
        key[7] ^= 1;
        assert_eq!(words(&key), was, "the eighth byte on is not in the number");
        key[6] ^= 1;
        assert_ne!(words(&key), was);
        // The word round trip keeps the number, so the screen shows what the kernel was asked.
        let r = Request::new(HOST_ADMIT, host_arg(&key)).unwrap();
        assert_eq!(Request::from_word(r.word()).unwrap().arg, host_arg(&key));
    }
}
