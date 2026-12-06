//! The A/B updater (docs/FLASHER.md "Updating while locked" (a); the owner, 2026-12-06: "Updates with the locked bootloader, we got that handled? OTA would be nice"): a release and its boot image taken in, checked, written whole to the boot slot not running, read back, and that slot made the one the next boot starts, in a production build too.
//!
//! The only way a boot partition is written by the kernel. Nothing else can be written thru it: only `boot_a` or `boot_b`, the one this boot did not come from, and only an image the ferros key's release names for this board (ferros_kist::update, the checks host-tested there).
//!
//! The steps, each said on the flash log (the ledger):
//! 0. **Offered**: the release document, its Ed25519 signature verified against the ferros key compiled in (ferros_kist::native `FERROS_KEY`); the board's boot image read from it (its length and BLAKE3). A production build takes only the production channel. Room for the image is made in the kernel heap.
//! 1. **Staged**: the image in pieces, in order, up to its length (the install door's Write [9] over USB, or the stower's fetch over the network: SYS_UNLOCK op 26).
//! 2. **Checked** by the service loop, off the kernel lock: the boot slot this boot came from (ABL's bootconfig, slot.rs `booted`), the other slot's partition by its GPT name and its length, the image's BLAKE3 against the release's, its AVB rollback index not below the running image's (ferros_kist::update module docs: the bootloader's own store is not readable from here, and the running image's index is a proven bound on it), the running image not already this one, devinfo naming the running slot active and successful. Then READY, the image's request number (ahau_core::approve `image_arg`) waiting for an approve.
//! 3. **Approved** on the attest screen (ahau_core::approve `UPDATE`, asked by the Settings page or the door's Exec [10]; only while a person is present on a bound device): the approve's number must be this image's.
//! 4. **Written** by the service loop, off the kernel lock: the image to the other slot's partition a run at a time, the flash's cache flushed, read back whole and its BLAKE3 checked against the release's again; the pending record kept in the kernel's vault (`PENDING_KEY`) and read back; then slot.rs `switch_for_update` (devinfo and the boot LU). DONE: the restart into it is a separate request (the door's reboot, the Settings page's Restart, SYS_UNLOCK op 28).
//! 5. **At the next boot** (main.rs, `boot_check`): the record read and removed; the slot booted the new one, the update is logged as started; the old one, ABL fell back, and the failed update is logged with the slot it came from and the release's commit.
//!
//! Every function but `step`, `check_staged` and `boot_check` runs under the kernel lock (a syscall, or `with_lock` from the service loop's door); those three take the lock only to move the stage in and out, and do their flash work without it.

use alloc::string::String;
use alloc::vec::Vec;
use ferros_kist::update::{Offer, Rollback};

/// The commit this kernel was built from (build.rs: FERROS_COMMIT or FERROS_FLASH_COMMIT, else the checkout's HEAD for a production build; zeros a development build that named none).
pub const COMMIT: [u8; 20] = include!(concat!(env!("OUT_DIR"), "/commit.rs"));

/// The stage's phases: op 24's and the door's Read [11]'s first byte.
pub const NONE: u8 = 0;
pub const STAGING: u8 = 1;
pub const CHECKING: u8 = 2;
pub const READY: u8 = 3;
pub const WRITING: u8 = 4;
pub const DONE: u8 = 5;
pub const REFUSED: u8 = 6;

/// The kernel vault's record of an update written and switched to, for the next boot (a kernel-only name: no process lists or reaches it).
const PENDING_KEY: &str = "\0update.pending";

/// A UFS block (4 KiB on both boards).
const BLOCK: usize = 1 << 12;

struct Stage {
    offer: Offer,
    /// The image as it came; empty while the service loop holds it (CHECKING, WRITING) and after DONE or REFUSED.
    image: Vec<u8>,
    /// Bytes taken so far.
    got: u64,
    phase: u8,
    /// What the last step said (a refusal's reason, the write's account).
    words: String,
    /// Checked: the partition it goes to and the slot (0 a, 1 b), the image's rollback index.
    target: Option<(&'static str, u8, Rollback)>,
}

/// Under the kernel lock only.
static mut STAGE: Option<Stage> = None;
/// The restart into a written update asked (SYS_UNLOCK op 28): taken by the service loop, which logs and resets.
pub static RESTART: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

fn stage() -> &'static mut Option<Stage> {
    // SAFETY: only under the kernel lock (module docs), one core at a time.
    unsafe { &mut *&raw mut STAGE }
}

fn board() -> &'static str {
    if crate::board::akita() { "akita" } else { "husky" }
}

/// The release offered: checked against the ferros key and read for this board; any stage before it dropped (one at a time). Refused while the service loop holds an image (CHECKING, WRITING).
pub fn offer(doc: &[u8]) -> Result<String, &'static str> {
    if let Some(s) = stage().as_ref() {
        if s.phase == CHECKING || s.phase == WRITING {
            return Err("an update is being checked or written: wait for its end");
        }
    }
    let o = ferros_kist::update::release(doc, board(), cfg!(ferros_production)).inspect_err(|e| crate::flashlog::line(&alloc::format!("update: a release refused: {e}")))?;
    *stage() = None;
    // WHY the bound: the length is the release's, checked by the signature to be the ferros key's word, and the boot partitions are 64 MiB; a length past what the partition can be is refused at the check, but the heap is asked for it here, so a length no 32-bit LBA run could hold is refused before any room is made.
    if o.size == 0 || o.size % BLOCK as u64 != 0 || o.size > (u32::MAX as u64) << 12 {
        return Err("the release's boot image is not a whole number of blocks");
    }
    if !crate::kheap::room(o.size as usize) {
        return Err("kernel out of memory for the image");
    }
    let mut image = Vec::new();
    if image.try_reserve_exact(o.size as usize).is_err() {
        return Err("kernel out of memory for the image");
    }
    let words = alloc::format!("release {} ({}) for {}: boot image A#{} bytes, BLAKE3 G#{:02X}{:02X}{:02X}{:02X}; staging", ferros_kist::update::commit_words(&o.commit), if o.production { "production" } else { "development" }, board(), o.size, o.blake3[0], o.blake3[1], o.blake3[2], o.blake3[3]);
    crate::flashlog::line(&alloc::format!("update: {words}"));
    *stage() = Some(Stage { offer: o, image, got: 0, phase: STAGING, words: words.clone(), target: None });
    Ok(words)
}

/// A piece of the image at byte `at`, in order: the bytes taken so far after it. The last piece makes it whole, and the service loop checks it.
pub fn piece(at: u64, bytes: &[u8]) -> Result<u64, &'static str> {
    let s = stage().as_mut().ok_or("no release offered")?;
    if s.phase != STAGING {
        return Err("not taking pieces: offer the release again");
    }
    // WHY each check: `at` and the length are the sender's (USB or the stower's fetch).
    if at != s.got {
        return Err("a piece out of order");
    }
    if bytes.len() as u64 > s.offer.size - s.got {
        return Err("past the image's length");
    }
    s.image.extend_from_slice(bytes);
    s.got += bytes.len() as u64;
    if s.got == s.offer.size {
        s.phase = CHECKING;
        unsafe { core::arch::asm!("sev") };
    }
    Ok(s.got)
}

/// The stage dropped (a cancel, or a new fetch): refused while the service loop holds its image.
pub fn drop_stage() -> bool {
    match stage().as_ref() {
        Some(s) if s.phase == CHECKING || s.phase == WRITING => false,
        _ => {
            *stage() = None;
            true
        }
    }
}

/// The checked image's request number, while it waits for its approve.
pub fn ready_arg() -> Option<u64> {
    stage().as_ref().filter(|s| s.phase == READY).map(|s| ahau_core::approve::image_arg(&s.offer.blake3))
}

/// The approve settled for request number `arg` (process.rs `approve_settle`): the write goes ahead when it names the image that waits. Whether it did.
pub fn approved(arg: u64) -> bool {
    match stage().as_mut() {
        Some(s) if s.phase == READY && ahau_core::approve::image_arg(&s.offer.blake3) == arg => {
            s.phase = WRITING;
            unsafe { core::arch::asm!("sev") };
            true
        }
        _ => false,
    }
}

/// The restart into a written update (SYS_UNLOCK op 28): only once it is DONE. Whether it was taken.
pub fn restart() -> bool {
    if stage().as_ref().is_some_and(|s| s.phase == DONE) {
        RESTART.store(true, core::sync::atomic::Ordering::Release);
        unsafe { core::arch::asm!("sev") };
        true
    } else {
        false
    }
}

/// The state record (op 24, the door's Read [11]): [phase u8][bytes taken u64 LE][bytes in all u64 LE][the release's commit 20][this kernel's commit 20][the request number u64 LE, 0 unless READY][the slot booted u8: 0 a, 1 b, G#FF not known][the image's BLAKE3 32, the release's word for it, zeros before one is offered][words].
pub fn state(out: &mut Vec<u8>) {
    let s = stage().as_ref();
    out.push(s.map_or(NONE, |s| s.phase));
    out.extend_from_slice(&s.map_or(0, |s| s.got).to_le_bytes());
    out.extend_from_slice(&s.map_or(0, |s| s.offer.size).to_le_bytes());
    out.extend_from_slice(&s.map_or([0; 20], |s| s.offer.commit));
    out.extend_from_slice(&COMMIT);
    out.extend_from_slice(&ready_arg().unwrap_or(0).to_le_bytes());
    out.push(crate::slot::booted().unwrap_or(0xFF));
    out.extend_from_slice(&s.map_or([0; 32], |s| s.offer.blake3));
    if let Some(s) = s {
        out.extend_from_slice(s.words.as_bytes());
    }
}

/// An image made whole checked now (step 2), off the kernel lock: by the piece that made it whole (the door's Write [9] from the service loop, SYS_UNLOCK op 26 with the lock let go), so its sender hears the check in that answer; else by the service loop's next pass. Nothing when no whole image waits.
pub fn check_staged() {
    let take = crate::process::with_lock(|| match stage().as_mut() {
        Some(s) if s.phase == CHECKING && !s.image.is_empty() => Some((s.offer.clone(), core::mem::take(&mut s.image))),
        _ => None,
    });
    let Some((offer, image)) = take else { return };
    let r = check(&offer, &image);
    crate::process::with_lock(|| {
        if let Some(s) = stage().as_mut() {
            match r {
                Ok((part, slot, rb, words)) => {
                    s.phase = READY;
                    s.target = Some((part, slot, rb));
                    s.image = image;
                    s.words = words;
                }
                Err(why) => {
                    s.phase = REFUSED;
                    s.words = why;
                }
            }
        }
    });
}

/// Whether the stage's image is whole and waits for its check (`check_staged`).
pub fn whole() -> bool {
    stage().as_ref().is_some_and(|s| s.phase == CHECKING && !s.image.is_empty())
}

/// The service loop's pass: an image made whole is checked, an approved one written, a restart asked taken. Off the kernel lock.
pub fn step(store: &mut Option<crate::vault_boot::ShimStore>) {
    if RESTART.swap(false, core::sync::atomic::Ordering::AcqRel) {
        crate::flashlog::line("update: restarting into the slot the update wrote");
        crate::platform::reboot();
    }
    check_staged();
    let take = crate::process::with_lock(|| match stage().as_mut() {
        Some(s) if s.phase == WRITING && !s.image.is_empty() => Some((s.offer.clone(), core::mem::take(&mut s.image), s.target)),
        _ => None,
    });
    let Some((offer, image, target)) = take else { return };
    let r = match target {
        Some((part, slot, rb)) => write(&offer, &image, part, slot, rb, store),
        None => Err(String::from("no checked target")),
    };
    drop(image);
    crate::process::with_lock(|| {
        if let Some(s) = stage().as_mut() {
            match r {
                Ok(words) => {
                    s.phase = DONE;
                    s.words = words;
                }
                Err(why) => {
                    s.phase = REFUSED;
                    s.words = why;
                }
            }
        }
    });
}

/// Step 2 (module docs): Ok((the partition, its slot, the image's rollback index, the words)) or the refusal's words, each on the flash log.
fn check(offer: &Offer, image: &[u8]) -> Result<(&'static str, u8, Rollback, String), String> {
    let refuse = |why: &str| {
        crate::flashlog::line(&alloc::format!("update: refused at the check: {why}"));
        String::from(why)
    };
    let running = crate::slot::booted().ok_or_else(|| refuse("the slot this boot came from is not known (no ABL bootconfig: a reload or a handoff)"))?;
    let target = ferros_kist::update::other_boot(running).unwrap();
    let mine = if running == 0 { "boot_a" } else { "boot_b" };
    let part = crate::partfs::find(target).ok_or_else(|| refuse("no partition of the other slot's boot name"))?;
    let bytes = (part.last - part.first + 1) * BLOCK as u64;
    let vb = crate::partfs::avb_vbmeta(mine).map_err(|e| refuse(&alloc::format!("the running image's AVB vbmeta unreadable ({e}): its rollback index cannot be read, so none is guessed")))?;
    let running_rb = ferros_kist::update::vbmeta_rollback(&vb).map_err(|e| refuse(&alloc::format!("the running image's vbmeta: {e}")))?;
    let rb = ferros_kist::update::check(offer, image, bytes, running_rb).map_err(refuse)?;
    // The running image already this one: nothing to update (its partition read and hashed once, a run at a time).
    let me = crate::partfs::find(mine).ok_or_else(|| refuse("no partition of the running slot's boot name"))?;
    if (me.last - me.first + 1) * BLOCK as u64 == offer.size && hash_part(me.lun, me.first, me.last - me.first + 1).as_ref() == Some(&offer.blake3) {
        return Err(refuse("the release's boot image is the one this device runs: nothing to update"));
    }
    crate::slot::update_ready(running as usize).map_err(refuse)?;
    let words = alloc::format!("checked: {target} (LU A#{} LBA A#{}..=A#{}), the image's BLAKE3 the release's, rollback index A#{} at location A#{} (the running image's A#{}); approve on the attest screen to write it", part.lun, part.first, part.last, rb.index, rb.location, running_rb.index);
    crate::flashlog::line(&alloc::format!("update: {words}"));
    Ok((target, 1 - running, rb, words))
}

/// A partition's blocks hashed a run at a time; None when a read is refused.
fn hash_part(lun: u8, first: u64, blocks: u64) -> Option<[u8; 32]> {
    let mut h = blake3::Hasher::new();
    let mut buf = alloc::vec![0u8; ferros_hal::ufs::RUN_MAX * BLOCK];
    let mut k = 0u64;
    while k < blocks {
        // WHY the smaller: the last run is what is left.
        let n = if blocks - k < ferros_hal::ufs::RUN_MAX as u64 { blocks - k } else { ferros_hal::ufs::RUN_MAX as u64 };
        crate::platform::pet_watchdogs();
        if !crate::process::ufs_read_run(lun, (first + k) as u32, &mut buf[..n as usize * BLOCK]) {
            return None;
        }
        h.update(&buf[..n as usize * BLOCK]);
        k += n;
    }
    Some(*h.finalize().as_bytes())
}

/// Step 4 (module docs): the image written, read back and checked, the record kept, the slot switched. The words, or the refusal's.
fn write(offer: &Offer, image: &[u8], target: &'static str, slot: u8, rb: Rollback, store: &mut Option<crate::vault_boot::ShimStore>) -> Result<String, String> {
    let fail = |why: String| {
        crate::flashlog::line(&alloc::format!("update: NOT written to the end: {why}"));
        why
    };
    // The slot and the partition found again: the check was a pass ago, and the running slot must still be what it was.
    let running = crate::slot::booted().ok_or_else(|| fail(String::from("the running slot is not known")))?;
    if 1 - running != slot {
        return Err(fail(String::from("the running slot is not the one the check saw")));
    }
    crate::slot::update_ready(running as usize).map_err(|e| fail(String::from(e)))?;
    let p = crate::partfs::find(target).ok_or_else(|| fail(alloc::format!("{target} not found")))?;
    let blocks = p.last - p.first + 1;
    if blocks * BLOCK as u64 != image.len() as u64 {
        return Err(fail(alloc::format!("{target} is not the image's length")));
    }
    // WHY the bound: WRITE(10) and READ(10) take a 32-bit LBA; a partition past it (none on these devices) is refused rather than wrapped onto other blocks.
    if p.last > u32::MAX as u64 {
        return Err(fail(alloc::format!("{target} lies past a 32-bit LBA")));
    }
    crate::flashlog::line(&alloc::format!("update: approved by the person's attest; writing {target} (A#{blocks} blocks)"));
    let t0 = crate::platform::cntpct();
    let run = ferros_hal::ufs::RUN_MAX as u64;
    let mut k = 0u64;
    while k < blocks {
        // WHY the smaller: the last run is what is left.
        let n = if blocks - k < run { blocks - k } else { run };
        crate::platform::pet_watchdogs();
        if !crate::process::ufs_write_run(p.lun, (p.first + k) as u32, &image[k as usize * BLOCK..(k + n) as usize * BLOCK]) {
            return Err(fail(alloc::format!("the flash refused a write of {target} at its block A#{k}; the slot is not switched, and the running slot stays the one that boots")));
        }
        k += n;
    }
    if !crate::process::ufs_sync(p.lun) {
        return Err(fail(alloc::format!("the flash did not flush {target}; the slot is not switched")));
    }
    let written = crate::platform::cntpct();
    match hash_part(p.lun, p.first, blocks) {
        Some(h) if h == offer.blake3 => {}
        Some(_) => return Err(fail(alloc::format!("{target} did not read back as the release's BLAKE3; the slot is not switched"))),
        None => return Err(fail(alloc::format!("{target} unreadable after the write; the slot is not switched"))),
    }
    let read = crate::platform::cntpct();
    // The record for the next boot before the switch: a boot after the switch always finds it.
    let kept = crate::process::VAULT.with(|| store.as_mut().is_some_and(|s| keep(s, running, slot, offer)));
    if !kept {
        return Err(fail(String::from("the kernel's vault did not keep the update's record; the slot is not switched")));
    }
    let r = crate::slot::switch_for_update(slot as usize);
    if r != crate::slot::MARKED {
        // Nothing switched (or devinfo alone, which ABL undoes by the boot LU): the record would name a failed update that never was.
        let gone = crate::process::VAULT.with(|| store.as_mut().is_some_and(|s| s.remove_key(PENDING_KEY).is_ok()));
        return Err(fail(alloc::format!("the switch to slot {} refused (G#{r:X}); the record {}", if slot == 0 { 'a' } else { 'b' }, if gone { "removed" } else { "NOT removed: the next boot logs a failed update that was never switched to" })));
    }
    let f = crate::platform::cntfrq();
    let ms = |a: u64, b: u64| b.wrapping_sub(a) * 1000 / f;
    let words = alloc::format!(
        "{target} written (A#{blocks} blocks in A#{} ms), read back in A#{} ms, its BLAKE3 the release's; release {} (rollback index A#{}) is slot {} and boots next; the slot this came from stays the fallback; restart to start it",
        ms(t0, written),
        ms(written, read),
        ferros_kist::update::commit_words(&offer.commit),
        rb.index,
        if slot == 0 { 'a' } else { 'b' }
    );
    crate::flashlog::line(&alloc::format!("update: {words}"));
    Ok(words)
}

fn pending_schema() -> vsf::schema::SectionSchema {
    use vsf::schema::TypeConstraint;
    vsf::schema::SectionSchema::new("update").field("from", TypeConstraint::AnyUnsigned).field("to", TypeConstraint::AnyUnsigned).field("commit", TypeConstraint::ShaHash).field("image", TypeConstraint::Blake3Rolling).field("from_boot", TypeConstraint::AnyUnsigned)
}

/// The record kept and read back: the slot it came from, the slot written, the release's commit, the image's BLAKE3, this boot's number.
fn keep(store: &mut crate::vault_boot::ShimStore, from: u8, to: u8, offer: &Offer) -> bool {
    let b = pending_schema().build();
    let Some(section) = b
        .set("from", vsf::VsfType::u(from as usize, false))
        .and_then(|b| b.set("to", vsf::VsfType::u(to as usize, false)))
        .and_then(|b| b.set("commit", vsf::VsfType::hs(offer.commit.to_vec())))
        .and_then(|b| b.set("image", vsf::VsfType::hb(offer.blake3.to_vec())))
        .and_then(|b| b.set("from_boot", vsf::VsfType::u(crate::flashlog::boot() as usize, false)))
        .ok()
        .and_then(|b| b.encode().ok())
    else {
        return false;
    };
    let Some(doc) = vsf::VsfBuilder::new().creation_time_oscillations(crate::settings::eagle_now()).provenance_only().add_unboxed("update", section).build().ok() else { return false };
    store.set(PENDING_KEY, &doc).is_ok() && store.get_by_key(PENDING_KEY).ok().flatten().as_deref() == Some(&doc[..])
}

/// At a cold boot (main.rs, after the slot is marked): an update the last boots wrote and switched to, judged by the slot this boot came from, logged to the ledger and its record removed (read back gone). Nothing when there is none; kept for a later boot when the slot booted is not known.
pub fn boot_check(store: &mut crate::vault_boot::ShimStore) {
    let Some(doc) = store.get_by_key(PENDING_KEY).ok().flatten() else { return };
    let Some(booted) = crate::slot::booted() else {
        crate::flashlog::line("update: a pending update's record kept: this boot's slot is not known, so it is not judged");
        return;
    };
    let read = vsf::schema::SectionBuilder::parse_document(pending_schema(), &doc, None).ok();
    let field = |name: &str| read.as_ref().and_then(|s| s.get_fields(name).first().and_then(|f| f.values.first()).cloned());
    let num = |name: &str| field(name).and_then(|v| v.as_u64());
    let commit = match field("commit") {
        Some(vsf::VsfType::hs(c)) if c.len() == 20 => ferros_kist::update::commit_words(&c[..].try_into().unwrap()),
        _ => String::from("(unread)"),
    };
    let letter = |s: Option<u64>| match s {
        Some(0) => 'a',
        Some(1) => 'b',
        _ => '?',
    };
    let (from, to) = (num("from"), num("to"));
    crate::flashlog::line(&if to == Some(booted as u64) {
        alloc::format!("update: release {commit} started from slot {} (written by boot b{}; the slot it came from, {}, stays the fallback)", letter(to), num("from_boot").unwrap_or(0), letter(from))
    } else if from == Some(booted as u64) {
        alloc::format!("update FAILED: release {commit} written to slot {} did not boot; the bootloader fell back to slot {}, the one it came from, which runs now", letter(to), letter(from))
    } else {
        alloc::format!("update: a pending record for release {commit} (slot {} to {}) does not name this boot's slot {}; dropped", letter(from), letter(to), letter(Some(booted as u64)))
    });
    let gone = store.remove_key(PENDING_KEY).is_ok() && store.get_by_key(PENDING_KEY).ok().flatten().is_none();
    if !gone {
        crate::flashlog::line("update: the pending record could not be removed; the next boot judges it again");
    }
}
