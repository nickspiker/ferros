//! A boot slot proves itself before it is marked successful (owner, 2026-12-09: "I'd do 1"; docs/BOOT.md "The slot proves itself"; the rules and their host tests are ferros_kist::proving).
//!
//! - **Armed at a cold boot** (main.rs `arm`) when the slot is not marked yet and this boot runs the programs released with this kernel: the slot is left unmarked, so every reset before the mark costs it a retry and the bootloader falls back when they are gone.
//! - **The proofs** come as events (SYS_PROVED, process.rs): the GPU service's first job run to its end, the display's first frame of its present stage started on the panel, the attest screen's process up. Each is taken only from the system process whose job it is, never a kist.
//! - **A failure** is an event too: one of those says its proof failed, or ends by itself (an exit, a panic, a fault; never a kill from outside) before it gave its proof (`ended`, from process.rs `end_process`).
//! - **The service loop** (`step`) acts on them, woken by the event, never a timer: every proof in, the slot is marked (slot.rs `mark_proven`) and a pending update settled (update.rs `proved`, system.rs `drop_after_update`); a failure with a proven slot to fall back to, the reason goes to the flash log (outside the vault, shared by both slots, so the boot after the fallback holds it) and the device restarts at once; a failure with none, it is said and the device stays up.
//! - **Never armed** on a slot an earlier boot marked, on the plain names, after a jump, a reload or a handoff: those boots are as they were. A marked slot is never unmarked and never restarted by this.
//! - **The one vault's kernel** (2026-12-10, docs/ONE-VAULT.md): when the running image is the active kernel of the one vault and stands unproven there, the same proofs, all in, mark it proven in the vault (onevault.rs `prove`, the engine's `prove_kernel`), armed or not: the seed starts an unproven kernel once and passes it over after, so this is what lets it start again. A development build waits for one proof more there, a host's command answered over the cable (onevault.rs `host_proved`; owner, 2026-12-11).
//! - **No deadline:** a boot where nothing reports and nothing ends stays up, unmarked (docs/BOOT.md has what that leaves and the choices put to the owner).

use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use ferros_kist::proving::{self as rules, Step};

/// This boot's slot is proving itself (`arm`). Never cleared: `DONE` ends it.
static ARMED: AtomicBool = AtomicBool::new(false);
/// The mark was tried (every proof came in), or the proving is otherwise over for this boot.
static DONE: AtomicBool = AtomicBool::new(false);
/// The other slot's devinfo word as the boot read it: whether there is a proven slot to fall back to (ferros_kist::proving `fallback`).
static OTHER: AtomicU32 = AtomicU32::new(0);
/// The boot that wrote the update this slot came from (its pending record, update.rs `pending_from_boot`), u64::MAX when no record names this slot: a failure restarts the device only inside the boots the slot's retries allow (ferros_kist::proving `within`).
static UPDATE_FROM: AtomicU64 = AtomicU64::new(u64::MAX);
/// The proofs reported, a bit each (ferros_kist::proving `GPU_JOB`, `FRAME`, `ATTEST`). Kept whether or not the boot is armed, for `words`.
static PROOFS: AtomicU8 = AtomicU8::new(0);
/// A failure waiting for the service loop: 0 none, else bit 8 set, bit 4 "its process ended" (else "it said so"), bits 0 to 3 the proof. Written under the kernel lock after `FAIL_DETAIL`; taken by `step`.
static FAIL: AtomicU32 = AtomicU32::new(0);
/// The waiting failure's number: the process's exit value, or the word it reported.
static FAIL_DETAIL: AtomicU64 = AtomicU64::new(0);

fn name(what: u8) -> &'static str {
    core::str::from_utf8(rules::WHO[what as usize]).unwrap_or("?")
}

/// At a cold boot, the slot left unmarked to prove itself (main.rs, `m.result` is slot.rs `UNPROVEN`). Before any process runs.
pub fn arm(m: &crate::slot::SlotMark) {
    OTHER.store(m.other, Ordering::Release);
    ARMED.store(true, Ordering::Release);
    crate::flashlog::line(&alloc::format!(
        "proving: slot {} is not marked successful (its word G#{:04X}) and is left so until this boot has proven itself: {}; {}; {}. The other slot's word G#{:04X}: {}",
        if m.slot == 0 { 'a' } else { 'b' },
        m.before,
        rules::WORDS[0],
        rules::WORDS[1],
        rules::WORDS[2],
        m.other,
        if rules::fallback(m.other) { "a slot the bootloader falls back to" } else { "not a slot proven to fall back to, so a failed proof is said and the device stays up" }
    ));
}

/// The pending update's writing boot, when its record names this slot (main.rs, after `arm`). Before any process runs.
pub fn update_from(from: Option<u64>) {
    let now = crate::flashlog::boot();
    crate::flashlog::line(&match from {
        Some(f) => {
            UPDATE_FROM.store(f, Ordering::Release);
            alloc::format!("proving: this slot was written by the update of boot b{f}, this is boot b{now}, and the switch gave it A#{} retries: a failed proof restarts the device {}", crate::slot::UPDATE_RETRIES, if rules::within(from, now, crate::slot::UPDATE_RETRIES) { "(inside the count)" } else { "NOT: this boot is outside the count, so the bootloader is not counting or the numbers do not follow" })
        }
        None => alloc::string::String::from("proving: no pending update's record names this slot, so nothing bounds restarts: a failed proof is said and the device stays up"),
    });
}

/// Whether a restart on a failure leads to a fallback: the other slot is one the bootloader falls back to, and this boot is inside the boots the update's retries allow.
fn restartable() -> bool {
    let from = match UPDATE_FROM.load(Ordering::Acquire) {
        u64::MAX => None,
        f => Some(f),
    };
    rules::fallback(OTHER.load(Ordering::Acquire)) && rules::within(from, crate::flashlog::boot(), crate::slot::UPDATE_RETRIES)
}

/// The proofs this boot has been given, a bit each, armed or not (restart.rs `refusal`).
pub fn proofs() -> u8 {
    PROOFS.load(Ordering::Acquire)
}

/// Whether this boot's slot is still proving itself.
pub fn proving() -> bool {
    ARMED.load(Ordering::Acquire) && !DONE.load(Ordering::Acquire)
}

/// A failure kept for the service loop, the first one only, and the loop woken. Under the kernel lock.
fn fail(what: u8, ended: bool, detail: u64) {
    if FAIL.load(Ordering::Acquire) == 0 {
        FAIL_DETAIL.store(detail, Ordering::Release);
        FAIL.store(1 << 8 | (ended as u32) << 4 | what as u32, Ordering::Release);
    }
    unsafe { core::arch::asm!("sev") };
}

/// SYS_PROVED from the process that owes proof `what` (process.rs has checked who calls): `ok` its proof, else its failure with `detail`. Under the kernel lock.
/// A proof given is kept on any boot. A failure counts only while this boot's slot is proving itself and that proof is not in.
pub fn report(what: u8, ok: bool, detail: u64) {
    let bit = 1u8 << what;
    if ok {
        if PROOFS.fetch_or(bit, Ordering::AcqRel) & bit == 0 {
            if proving() {
                crate::flashlog::line(&alloc::format!("proving: {}: {}", name(what), rules::WORDS[what as usize]));
            }
            // The service loop woken for `step` when either waits on the proofs: the boot slot's mark, or the one vault's.
            if proving() || crate::onevault::owes() {
                unsafe { core::arch::asm!("sev") };
            }
        }
        return;
    }
    if proving() && rules::end_fails(what, PROOFS.load(Ordering::Acquire)) {
        fail(what, false, detail);
    } else {
        crate::flashlog::line(&alloc::format!("proving: {} says its proof failed (G#{detail:X}); this boot's slot is not proving itself (marked before, or its proof was in), so nothing follows", name(what)));
    }
}

/// A process ended by itself (process.rs `end_process`: an exit, a panic, a fault; never a kill). A failure when it owes a proof it has not given and this boot's slot is proving itself. Under the kernel lock.
pub fn ended(who: &[u8], kist: bool, value: u64) {
    if !proving() {
        return;
    }
    let Some(what) = rules::proof_of(who, kist) else { return };
    if rules::end_fails(what, PROOFS.load(Ordering::Acquire)) {
        fail(what, true, value);
    }
}

/// The service loop's pass (service.rs, off the kernel lock): the decision (ferros_kist::proving `decide`) on what has come in, and its act.
pub fn step(store: &mut Option<crate::vault_boot::ShimStore>) {
    // The one vault's active kernel proves itself by the same proofs, whether or not the boot slot is proving itself: a boot the seed started runs from a slot marked long ago (onevault.rs `prove`, once a boot, and only when the running image is that kernel).
    // A development build's kernel also waits for a host's command answered over the cable (onevault.rs `host_proved`; owner, 2026-12-11): the boot slot's own proving below asks for no such thing.
    if PROOFS.load(Ordering::Acquire) & rules::ALL == rules::ALL && crate::onevault::host_proved() {
        crate::onevault::prove(store);
    }
    if !proving() {
        return;
    }
    let f = FAIL.swap(0, Ordering::AcqRel);
    let proofs = PROOFS.load(Ordering::Acquire);
    let other = OTHER.load(Ordering::Acquire);
    let why = || {
        let what = (f & 0xF) as u8;
        let detail = FAIL_DETAIL.load(Ordering::Acquire);
        let owed: alloc::vec::Vec<&str> = (0..rules::PROOFS).filter(|k| proofs >> k & 1 == 0).map(|k| rules::WORDS[k]).collect();
        alloc::format!(
            "{} {} (G#{detail:X}) before its proof ({}); still owed: {}",
            name(what),
            if f >> 4 & 1 == 1 { "ended" } else { "said its proof failed" },
            rules::WORDS[what as usize],
            if owed.is_empty() { alloc::string::String::from("nothing") } else { owed.join("; ") }
        )
    };
    match rules::decide(proofs, f != 0, restartable()) {
        Step::Wait => {}
        Step::Stay => crate::flashlog::line(&alloc::format!("proving: FAILED: {}. Not restarted: the other slot (its word G#{other:04X}) is not one proven to fall back to, or no pending update bounds the restarts (said at boot). The device stays up, its slot unmarked", why())),
        Step::Restart => {
            // On the flash before the reset (flashlog.rs: both copies written and the first read back before `line` returns, off the kernel lock as here).
            crate::flashlog::line(&alloc::format!("proving: FAILED: {}. The slot is not marked successful; restarting now, which costs it a retry, and the bootloader falls back to the other slot (its word G#{other:04X}) when they are gone", why()));
            crate::platform::reboot();
        }
        Step::Mark => {
            // One try a boot: a mark that does not take is said, and the next boot proves itself again.
            DONE.store(true, Ordering::Release);
            let m = crate::slot::mark_proven();
            if m.result == crate::slot::MARKED || m.result == crate::slot::ALREADY {
                crate::flashlog::line(&alloc::format!("proving: every proof is in; slot {} marked successful (its word G#{:04X} -> G#{:04X})", if m.slot == 0 { 'a' } else { 'b' }, m.before, m.after));
                // A pending update this slot started from is settled now, and only now is what it left unreferenced dropped (the fallback needed it until the mark).
                crate::process::VAULT.with(|| {
                    if let Some(s) = store.as_mut() {
                        if crate::update::proved(s) {
                            crate::system::drop_after_update(s);
                        }
                    }
                });
            } else {
                crate::flashlog::line(&alloc::format!("proving: every proof is in, but the slot was NOT marked (G#{:X}, its word G#{:04X}); it stays unmarked this boot, and the next boot proves itself again", m.result, m.before));
            }
        }
    }
}

/// The state in words, for `diag slot`.
pub fn words() -> alloc::string::String {
    let proofs = PROOFS.load(Ordering::Acquire);
    let got: alloc::vec::Vec<&str> = (0..rules::PROOFS).filter(|k| proofs >> k & 1 == 1).map(|k| name(k as u8)).collect();
    alloc::format!(
        "proving: {}; proofs in: {}",
        match (ARMED.load(Ordering::Acquire), DONE.load(Ordering::Acquire)) {
            (false, _) => "not armed this boot (the slot was marked before, or this boot marks as before)",
            (true, false) => "this boot's slot is proving itself, unmarked",
            (true, true) => "every proof came in and the mark was made or tried (the flash log says which)",
        },
        if got.is_empty() { alloc::string::String::from("none") } else { got.join(" ") }
    )
}
