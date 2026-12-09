//! A boot slot proves itself before it is marked successful (owner, 2026-12-09: "I'd do 1"; docs/BOOT.md "The slot proves itself").
//!
//! - **The proofs** are events, each reported to the kernel once by the process whose job it is (kernel proving.rs, SYS_PROVED): the GPU service ran a job to its end, the display saw a frame of its present stage's start on the panel, the attest screen's process showed its first window (or stands as the keyboard on a device unlocked at boot).
//! - **A failure** is an event too: one of those processes says its proof failed, or ends before it gave its proof.
//! - **The decision** is `decide`, here so the host tests every case: mark when every proof is in, restart at once on a failure when the bootloader has a proven slot to fall back to, stay up unmarked on a failure when it has none, wait otherwise.
//! - **Never a timer:** a boot where nothing reports and nothing ends stays up unmarked (docs/BOOT.md says what that leaves, and the choices put to the owner).

/// The GPU service ran a job to its end (payloads/gpu `reap`).
pub const GPU_JOB: u8 = 0;
/// The display saw a frame of its present stage's start on the panel (payloads/display, the panel thread).
pub const FRAME: u8 = 1;
/// The attest screen's process showed its first window, or stands as the keyboard on a device unlocked at boot (payloads/ahau).
pub const ATTEST: u8 = 2;
/// How many proofs there are.
pub const PROOFS: usize = 3;
/// Every proof's bit.
pub const ALL: u8 = (1 << PROOFS) - 1;
/// The system process that reports each proof, by the proof's number: the kernel takes a report from no other name, and never from a kist.
pub const WHO: [&[u8]; PROOFS] = [b"gpu", b"display", b"ahau"];
/// Each proof in words, for the flash log.
pub const WORDS: [&str; PROOFS] = ["the GPU ran a job to its end", "a frame of the display's present stage started on the panel", "the attest screen's process is up"];

/// The proof a system process of this name gives, None for any other name and for every kist.
pub fn proof_of(name: &[u8], kist: bool) -> Option<u8> {
    if kist {
        return None;
    }
    WHO.iter().position(|w| *w == name).map(|i| i as u8)
}

/// devinfo's slot flags as slot.rs reads them (the word is retries | flags << 8).
const FLAG_UNBOOTABLE: u8 = 1 << 0;
const FLAG_SUCCESSFUL: u8 = 1 << 1;
const FLAG_ACTIVE: u8 = 1 << 2;
const FLAG_DEACTIVATED: u8 = 1 << 3;
const FLAG_KNOWN: u8 = 0x0F;

/// Whether the other slot, by its devinfo word, is one the bootloader's fallback is proven onto (docs/BOOT.md, the A/B fallback test): marked successful by a boot of its own, not unbootable, not de-activated, not the active one, retries left, no flag this code does not know.
/// A restart on a failure is taken only then: with no such slot a restart would only spend this slot's retries and end in the bootloader's own screen.
pub fn fallback(other: u32) -> bool {
    let (retries, flags) = (other as u8, (other >> 8) as u8);
    other >> 16 == 0 && flags & !FLAG_KNOWN == 0 && flags & FLAG_SUCCESSFUL != 0 && flags & (FLAG_UNBOOTABLE | FLAG_DEACTIVATED | FLAG_ACTIVE) == 0 && retries != 0
}

/// Whether a restart on a failure is still inside what the bootloader's count allows, judged without the bootloader: the update that wrote this slot was written by boot `from` (its pending record, None when no record names this slot), this is boot `now` (the flash log's numbers, one a boot), and the switch gave the slot `given` retries.
/// The bootloader takes a retry at every boot of an unmarked slot (docs/BOOT.md, measured), so it boots the slot at most `given` times; a boot past that says it is not counting, and a restart then would be a loop nothing ends. No record, or numbers that do not follow, is no restart.
pub fn within(from: Option<u64>, now: u64, given: u8) -> bool {
    // WHY the order test: `from` is a number read from the vault's record; PROOF: with `now` not past it the difference would wrap to a huge count (refused anyway) or to a small one after a flash log made anew (a restart allowed on a wrong count).
    matches!(from, Some(f) if now > f && now - f <= given as u64)
}

/// What a cold boot does with a slot that is not marked successful yet.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Boot {
    /// Marked at once, as every boot before 2026-12-09 did.
    Mark,
    /// Left unmarked until it has proven itself (`decide`).
    Prove,
}

/// The boot's choice for an unmarked slot. It proves itself only when the programs this boot starts are the set released with this kernel (`own_set`: they are known to report) and the bootloader started this boot itself (`jumped` false).
/// A boot on the plain names (a development build, a device installed by the door, the first update from a release before sets) runs programs that may be older than the reports, which would never prove it; a jump is Android's boot of the slot, not this image's.
pub fn at_boot(own_set: bool, jumped: bool) -> Boot {
    if own_set && !jumped {
        Boot::Prove
    } else {
        Boot::Mark
    }
}

/// What the kernel does next for a slot that is proving itself.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    /// Nothing yet: proofs are still owed and nothing has failed.
    Wait,
    /// Every proof is in: mark the slot successful.
    Mark,
    /// A proof failed and the bootloader has a proven slot to fall back to: say why in the flash log and restart at once, which costs this slot a retry.
    Restart,
    /// A proof failed and there is no proven slot to fall back to: say so and stay up, unmarked.
    Stay,
}

/// The decision. `proofs` is the bits of the proofs reported, `failed` whether a failure event is waiting, `fallback` whether a restart leads to a fallback: the other slot is one to fall back to (`fallback`) and the restarts are still inside the bootloader's count (`within`).
/// A failure is judged before the proofs: one that came in beside the last proof still restarts, since not marking is the safe side.
pub fn decide(proofs: u8, failed: bool, fallback: bool) -> Step {
    if failed {
        return if fallback { Step::Restart } else { Step::Stay };
    }
    if proofs & ALL == ALL { Step::Mark } else { Step::Wait }
}

/// Whether the end of the process that owes proof `what` is a failure: only while its proof is not in.
pub fn end_fails(what: u8, proofs: u8) -> bool {
    (what as usize) < PROOFS && proofs >> what & 1 == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decide_every_case() {
        // Every input there is: 2^8 proof bytes (bits past the three are ignored), failed or not, a fallback or not.
        for proofs in 0..=u8::MAX {
            for failed in [false, true] {
                for fb in [false, true] {
                    let want = match (failed, fb, proofs & 7 == 7) {
                        (true, true, _) => Step::Restart,
                        (true, false, _) => Step::Stay,
                        (false, _, true) => Step::Mark,
                        (false, _, false) => Step::Wait,
                    };
                    assert_eq!(decide(proofs, failed, fb), want, "proofs G#{proofs:X} failed {failed} fallback {fb}");
                }
            }
        }
    }

    #[test]
    fn marks_only_with_every_proof_and_no_failure() {
        for proofs in 0..=u8::MAX {
            for failed in [false, true] {
                for fb in [false, true] {
                    if decide(proofs, failed, fb) == Step::Mark {
                        assert!(!failed);
                        for k in 0..PROOFS {
                            assert!(proofs >> k & 1 == 1);
                        }
                    }
                }
            }
        }
        // Each proof alone, and each pair, is not enough.
        for missing in 0..PROOFS {
            assert_eq!(decide(ALL & !(1 << missing), false, true), Step::Wait);
            assert_eq!(decide(1 << missing, false, false), Step::Wait);
        }
        assert_eq!(decide(0, false, true), Step::Wait);
        assert_eq!(decide(ALL, false, false), Step::Mark);
        assert_eq!(decide(ALL, false, true), Step::Mark);
    }

    #[test]
    fn restarts_only_onto_a_proven_slot() {
        for proofs in 0..=u8::MAX {
            assert_eq!(decide(proofs, true, true), Step::Restart);
            assert_eq!(decide(proofs, true, false), Step::Stay);
            assert_ne!(decide(proofs, false, true), Step::Restart);
            assert_ne!(decide(proofs, false, false), Step::Restart);
        }
    }

    #[test]
    fn fallback_every_word() {
        // Every retries byte and every flags byte, and words with anything above them.
        for retries in 0..=u8::MAX {
            for flags in 0..=u8::MAX {
                let word = retries as u32 | (flags as u32) << 8;
                let want = retries != 0 && flags == FLAG_SUCCESSFUL;
                assert_eq!(fallback(word), want, "word G#{word:04X}");
                assert!(!fallback(word | 1 << 16));
                assert!(!fallback(word | 1 << 31));
            }
        }
        // The words measured on husky (docs/BOOT.md): a clean spare, the old slot after an update's switch, a slot whose retries ran out, a slot a switch de-activated, the active slot.
        assert!(fallback(0x0207));
        assert!(fallback(0x0203));
        assert!(!fallback(0x0800));
        assert!(!fallback(0x0A07));
        assert!(!fallback(0x0603));
        assert!(!fallback(0x0403));
        assert!(!fallback(0x0200));
        assert!(!fallback(0));
    }

    #[test]
    fn within_the_count() {
        // No record: never.
        for now in [0, 1, 5, u64::MAX] {
            for given in [0, 1, 3, 7, u8::MAX] {
                assert!(!within(None, now, given));
            }
        }
        // Three retries, the update written by boot 100: boots 101, 102 and 103 are the slot's three; 104 says the bootloader is not counting.
        assert!(!within(Some(100), 100, 3));
        assert!(within(Some(100), 101, 3));
        assert!(within(Some(100), 102, 3));
        assert!(within(Some(100), 103, 3));
        assert!(!within(Some(100), 104, 3));
        assert!(!within(Some(100), u64::MAX, 3));
        // Numbers that do not follow (a flash log made anew): never, and no wrap.
        assert!(!within(Some(100), 99, 3));
        assert!(!within(Some(100), 0, 3));
        assert!(!within(Some(u64::MAX), 0, 3));
        assert!(!within(Some(u64::MAX), 2, u8::MAX));
        // Every small case against the plain rule.
        for from in 0..40u64 {
            for now in 0..40u64 {
                for given in 0..9u8 {
                    assert_eq!(within(Some(from), now, given), now > from && now - from <= given as u64);
                }
            }
        }
        // No retries given: never.
        assert!(!within(Some(5), 6, 0));
    }

    #[test]
    fn boot_choice() {
        assert_eq!(at_boot(true, false), Boot::Prove);
        assert_eq!(at_boot(true, true), Boot::Mark);
        assert_eq!(at_boot(false, false), Boot::Mark);
        assert_eq!(at_boot(false, true), Boot::Mark);
    }

    #[test]
    fn who_reports() {
        assert_eq!(proof_of(b"gpu", false), Some(GPU_JOB));
        assert_eq!(proof_of(b"display", false), Some(FRAME));
        assert_eq!(proof_of(b"ahau", false), Some(ATTEST));
        for name in [&b"gpu"[..], b"display", b"ahau"] {
            assert_eq!(proof_of(name, true), None);
        }
        for name in [&b""[..], b"gp", b"gpu ", b"Display", b"init", b"usb", b"map"] {
            assert_eq!(proof_of(name, false), None);
        }
        assert_eq!(WHO.len(), PROOFS);
        assert_eq!(WORDS.len(), PROOFS);
        assert_eq!(ALL, 7);
    }

    #[test]
    fn an_end_fails_only_before_its_proof() {
        for proofs in 0..=u8::MAX {
            for what in 0..=u8::MAX {
                let want = what < 3 && proofs & (1 << what) == 0;
                assert_eq!(end_fails(what, proofs), want);
            }
        }
    }
}
