//! The A/B updater (docs/FLASHER.md "Updating while locked" (a); the owner, 2026-12-06: "Updates with the locked bootloader, we got that handled? OTA would be nice"): a release and its boot image taken in, checked, written whole to the boot slot not running, read back, and that slot made the one the next boot starts, in a production build too.
//!
//! The only way a boot partition is written by the kernel. Nothing else can be written thru it: only `boot_a` or `boot_b`, the one this boot did not come from, and only an image the ferros key's release names for this board (ferros_kist::update, the checks host-tested there).
//!
//! The steps, each said on the flash log (the ledger):
//! 0. **Offered**: the release document, its three eggs (Ed25519, FN-DSA-512 in Spirix arithmetic, SLH-DSA; owner, 2026-12-17) each verified against the ferros key's bundle compiled in (ferros_kist::native `FERROS_BUNDLE`, update `signed_by`); the board's boot image read from it (its length and BLAKE3). A production build takes only the production channel. Room for the image is made in the kernel heap.
//! 1. **Staged**: the image in pieces, in order, up to its length (the install door's Write [9] over USB, or the stower's fetch over the network: SYS_UNLOCK op 26).
//! 2. **Checked** by the service loop, off the kernel lock: the boot slot this boot came from (ABL's bootconfig, slot.rs `booted`), the other slot's partition by its GPT name and its length, the image's BLAKE3 against the release's, its AVB rollback index not below the running image's (ferros_kist::update module docs: the bootloader's own store is not readable from here, and the running image's index is a proven bound on it), the running image not already this one, devinfo naming the running slot active and successful. Then READY, the image's request number (ahau_core::approve `image_arg`) waiting for an approve.
//! 3. **Approved** on the attest screen (ahau_core::approve `UPDATE`, asked by the Settings page or the door's Exec [10]; only while a person is present on a bound device): the approve's number must be this image's.
//! 4. **Written** by the service loop, off the kernel lock: the image to the other slot's partition a run at a time, the flash's cache flushed, read back whole and its BLAKE3 checked against the release's again; the pending record kept in the kernel's vault (`PENDING_KEY`) and read back; then slot.rs `switch_for_update` (devinfo and the boot LU). DONE: the restart into it is a separate request (the door's reboot, the Settings page's Restart, SYS_UNLOCK op 28).
//! 5. **At the next boot** (main.rs, `boot_check`): the record read and removed; the slot booted the new one, the update is logged as started; the old one, ABL fell back, and the failed update is logged with the slot it came from and the release's commit.
//!
//! **The programs ride with the kernel** (docs/FLASHER.md "The programs ride with the kernel", 2026-12-07; ferros_kist::system, system.rs): the release names the board's capsules, and the update carries them.
//! - At the offer they are read against the vault (`resolve`, off the kernel lock): one kept as an object at its BLAKE3, or under its plain name with the same bytes, is held and not asked for; the rest are wanted, each sent in pieces in order (the door's Write [16], SYS_UNLOCK op 30). A release lacking a program the device runs is refused there, before anything is written.
//! - The check (step 2) waits for the image and every wanted program whole; each is checked against the release's BLAKE3 and then as the vault's store checks a capsule (service.rs `native_store`): native code by the ferros key's rule, masked code by the gate and the sandbox checker, its seal kept for the write. The running image already this one is nothing to update only when the running set is the release's too (a device on its plain names takes the same image again, with its programs).
//! - The write (step 4), after the approve: each wanted program kept as an object (kvault `object_put`, read back whole against its hash), a held plain one copied to its object, the seals added; then the image; then the set bound to the slot written (system.rs `bind`, read back); then the record and the switch. The running system reads none of it until the restart (system.rs `CHOSEN`).
//! - The words count them as they go ("ferros's programs: A#12 of A#22"), in the state and on the flash log.
//!
//! **The write's progress** (the owner, 2026-12-09, of the amber line the kernel wrote over the glass: "can we keep the attest screen but nix the keyboard and the blinkie/words and put a progress bar and centered text below it"): what step 4 has done so far, as numbers (`Progress`: the step, the programs kept of all, the blocks written and read back of all), read by op 33 and rung on the update's bell (process.rs `BELL_UPDATE`) at each change, a push and never a poll.
//! - The attest screen registers the bell before the approve's try and draws the bar and its line itself (payloads/ahau `update_screen`; the fraction and its weights are ahau_core::update's, host-tested). Every process runs on during the write: it is the service loop's, off the kernel lock, the vault's lock held a program at a time and the UFS lock a run at a time.
//! - With no word registered for the bell (an attest screen from before 2026-12-09, or one that ended), the kernel writes the line on the glass itself as it did (glass.rs `notice_update`), and one more when the write fails.
//!
//! **Board values ride with the programs** (docs/FLASHER.md "Board values", 2026-12-09; ferros_kist::update, ferros_kist::system): the release's `value` sections for the board, each a full vault name under an allowed scope (`cam.`), its length and its BLAKE3, signed with everything else in the release.
//! - They stand in the stage beside the programs (`Program::value`), each object once: one the vault holds as an object at its BLAKE3 is held and neither sent nor written again; the rest are asked for and sent by the same record and the same pieces (the door's Read [15] and Write [16], SYS_UNLOCK op 29 and 30), any length.
//! - The check holds each that came to the release's length and BLAKE3 and to nothing else (a value is bytes for a driver, never code the kernel runs).
//! - The write keeps each as an object beside the capsules and names them in the set bound to the slot written. Nothing is stored under the value's plain name and nothing a person or a driver stored is written over: a boot on that set reads the name from the set's object (process.rs `store_route`), a boot of the other slot reads its own set's, and the count the words give is the programs and the values together.
//!
//! Every function but `step`, `check_staged` and `boot_check` runs under the kernel lock (a syscall, or `with_lock` from the service loop's door); those three take the lock only to move the stage in and out, and do their flash work without it.

use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::AtomicU64;
use core::sync::atomic::Ordering::{Acquire, Release};
use ferros_kist::system::{Held, OBJECTS};
use ferros_kist::update::{Capsule, Offer, Rollback};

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
    /// The release's programs, each with what the device has of it, in the release's order.
    programs: Vec<Program>,
    /// The programs read against the vault (`resolve`): until then none is asked for and none taken.
    resolved: bool,
    /// A heal (`heal`): no image, no approve, no slot written; only what the device lacks, kept as soon as it is checked.
    heal: bool,
}

/// One of the release's programs in the stage.
struct Program {
    c: Capsule,
    have: Have,
    /// A board value (module docs), not a program: held only as an object, checked by its BLAKE3 alone.
    value: bool,
}

/// What the device has of a program.
enum Have {
    /// Not yet read against the vault (`resolve`).
    Unread,
    /// Kept as the object at its BLAKE3, or under its plain name with the same bytes (the copy to its object is made at the write): not sent.
    Held(Held),
    /// Wanted: the bytes taken so far (room for the whole made at its first piece). Empty while the service loop holds it.
    Coming(Vec<u8>),
    /// Whole and checked, and for masked code its seal: kept at the write.
    Checked(Vec<u8>, Option<[u8; 32]>),
}

impl Program {
    /// Here: held, or taken whole.
    fn here(&self) -> bool {
        match &self.have {
            Have::Unread => false,
            Have::Held(_) | Have::Checked(..) => true,
            Have::Coming(b) => b.len() as u64 == self.c.size,
        }
    }
}

impl Stage {
    fn here(&self) -> u64 {
        self.programs.iter().filter(|p| p.here()).count() as u64
    }

    /// The image and every wanted program whole: the check may run.
    fn whole(&self) -> bool {
        self.resolved && (self.heal || self.got == self.offer.size) && self.programs.iter().all(Program::here)
    }

    /// The count in words, the state's and the flash log's.
    fn count_words(&self) -> String {
        ferros_kist::system::programs_words(self.here(), self.programs.len() as u64)
    }
}

/// The write's steps (`Progress::step`, op 33's first byte; ahau_core::update reads the same numbers).
pub const P_NONE: u8 = 0;
pub const P_PROGRAMS: u8 = 1;
pub const P_WRITE: u8 = 2;
pub const P_READ: u8 = 3;
pub const P_SWITCH: u8 = 4;
pub const P_WRITTEN: u8 = 5;
pub const P_REFUSED: u8 = 6;

/// What the write has done so far (module docs "The write's progress"): the step, the programs kept and in all, the boot image's blocks written, read back and in all.
/// Stored by the service loop alone (and `approved`, under the kernel lock, before the service loop takes the stage), read by anyone: each a whole word, so a reader sees numbers that were each true at some moment, and the step last.
struct Progress {
    step: AtomicU64,
    kept: AtomicU64,
    programs: AtomicU64,
    written: AtomicU64,
    read: AtomicU64,
    blocks: AtomicU64,
}
static PROGRESS: Progress = Progress { step: AtomicU64::new(P_NONE as u64), kept: AtomicU64::new(0), programs: AtomicU64::new(0), written: AtomicU64::new(0), read: AtomicU64::new(0), blocks: AtomicU64::new(0) };

/// The progress record (op 33): [step u8][programs kept u64 LE][programs in all u64 LE][blocks written u64 LE][blocks read back u64 LE][blocks in all u64 LE].
pub fn progress(out: &mut Vec<u8>) {
    out.push(PROGRESS.step.load(Acquire) as u8);
    for w in [&PROGRESS.kept, &PROGRESS.programs, &PROGRESS.written, &PROGRESS.read, &PROGRESS.blocks] {
        out.extend_from_slice(&w.load(Acquire).to_le_bytes());
    }
}

/// The write moved: `step` kept and the update's bell rung, so the attest screen draws it (module docs "The write's progress"). Whether a screen listens: with none, the caller writes its line on the glass. Takes the kernel lock.
fn tell(step: u8) -> bool {
    PROGRESS.step.store(step as u64, Release);
    crate::process::with_lock(crate::process::update_bell)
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
    let words = alloc::format!("release {} ({}) for {}: boot image A#{} bytes, BLAKE3 G#{:02X}{:02X}{:02X}{:02X}, its kernel {}; A#{} programs; staging", ferros_kist::update::commit_words(&o.commit), if o.production { "production" } else { "development" }, board(), o.size, o.blake3[0], o.blake3[1], o.blake3[2], o.blake3[3], ferros_kist::update::commit_words(&o.built), o.capsules.len());
    let words = if o.values.is_empty() { words } else { alloc::format!("{words}, with A#{} board values ({})", o.values.len(), o.values.iter().map(|v| v.name.as_str()).collect::<Vec<_>>().join(" ")) };
    crate::flashlog::line(&alloc::format!("update: {words}"));
    let programs = o.carried().into_iter().map(|(c, value)| Program { c: c.clone(), have: Have::Unread, value }).collect();
    *stage() = Some(Stage { offer: o, image, got: 0, phase: STAGING, words: words.clone(), target: None, programs, resolved: false, heal: false });
    Ok(words)
}

/// A heal offered (SYS_UNLOCK op 36; docs/FLASHER.md "A fresh device comes up whole"; owner, 2026-12-17: "Can't be having someone flash a new OS, mint an identity, then get a blank screen", and of the source "If it's someone I don't even know and the hash checks out? We good."): what this device lacks (system.rs `lacks_now`) staged to be taken, each by its BLAKE3, from whoever has it.
/// With a release (`doc`): checked against the ferros key as an update's is, and taken only when its boot image is this kernel's own (`built` is `COMMIT`), so the programs it names are the ones released with the kernel that runs; a release of another kernel is the update's to bring, behind its approve.
/// With none (`doc` empty): from the running set, which names each lacked object's BLAKE3 already.
/// No image is taken, no slot written and no approve asked: every byte is held to a BLAKE3 the ferros key signed, and a capsule to the vault's own check, before it is kept (`heal_keep`).
/// A person's update in hand is never dropped for a heal.
pub fn heal(doc: &[u8]) -> Result<String, &'static str> {
    if let Some(s) = stage().as_ref() {
        if s.phase == CHECKING || s.phase == WRITING || (!s.heal && (s.phase == STAGING || s.phase == READY)) {
            return Err("an update is in hand: the heal waits for its end");
        }
    }
    let lacks = crate::system::lacks_now();
    if lacks.is_empty() {
        return Err("this device lacks nothing");
    }
    let o = if doc.is_empty() {
        let set = crate::system::chosen().ok_or("this boot runs the plain names: a heal needs the release")?;
        Offer { commit: set.release, built: set.kernel, production: cfg!(ferros_production), size: 0, blake3: [0; 32], capsules: set.capsules.clone(), values: set.values.clone() }
    } else {
        let o = ferros_kist::update::release(doc, board(), cfg!(ferros_production)).inspect_err(|e| crate::flashlog::line(&alloc::format!("heal: a release refused: {e}")))?;
        if COMMIT == [0; 20] || o.built != COMMIT {
            crate::flashlog::line(&alloc::format!("heal: the release's kernel is {}, this one is {}: its programs are not this kernel's, so nothing is taken (the update brings that release)", ferros_kist::update::commit_words(&o.built), ferros_kist::update::commit_words(&COMMIT)));
            return Err("the release is another kernel's");
        }
        o
    };
    let programs: Vec<Program> = ferros_kist::system::heal(&lacks, &o.capsules, &o.values).into_iter().map(|(c, value)| Program { c: c.clone(), have: Have::Coming(Vec::new()), value }).collect();
    if programs.is_empty() {
        crate::flashlog::line(&alloc::format!("heal: nothing this device lacks ({}) is named for it", lacks.iter().map(|l| l.name.as_str()).collect::<Vec<_>>().join(" ")));
        return Err("nothing this device lacks is named for it");
    }
    let words = alloc::format!("heal: A#{} of the A#{} lacked to fetch ({}), named by {}", programs.len(), lacks.len(), programs.iter().map(|p| p.c.name.as_str()).collect::<Vec<_>>().join(" "), if doc.is_empty() { "the running set" } else { "the release of this kernel" });
    crate::flashlog::line(&words);
    *stage() = Some(Stage { offer: o, image: Vec::new(), got: 0, phase: STAGING, words: words.clone(), target: None, programs, resolved: true, heal: true });
    Ok(words)
}

/// A heal's objects, whole and off the kernel lock: each checked as an update's is (`check_programs`), then kept at once and read back. On a set, as its object (`keep_program`); on the plain names, under each lacked name these bytes answer, as the install door stores one.
/// Each name kept is no longer lacked (system.rs `healed`); the time zones are read again (zone.rs); a program is started when next asked for, or at the next start.
fn heal_keep(offer: &Offer, came: Vec<(Capsule, bool, Vec<u8>)>) -> Result<String, String> {
    let items: Vec<(Capsule, bool)> = came.iter().map(|(c, v, _)| (c.clone(), *v)).collect();
    let checked = check_programs(came)?;
    let lacks = crate::process::with_lock(crate::system::lacks_now);
    let on_set = crate::system::chosen().is_some();
    let mut kept: Vec<String> = Vec::new();
    for ((c, value), got) in items.iter().zip(checked) {
        let Some((bytes, seal)) = got else { return Err(alloc::format!("{} did not come whole", c.name)) };
        let names: Vec<String> = ferros_kist::system::heal_names(&lacks, &offer.capsules, &offer.values, &c.blake3).into_iter().map(String::from).collect();
        let r = crate::service::with_store(|st| -> Result<(), &'static str> {
            if on_set {
                return keep_program(st, c, &Have::Checked(bytes, seal));
            }
            for n in &names {
                st.set(n, &bytes).map_err(|_| "the vault did not keep it")?;
                if !matches!(st.value_blake3(n), Ok(Some(h)) if h == c.blake3) {
                    return Err("it did not read back as its BLAKE3");
                }
            }
            match seal {
                Some(seal) => crate::service::seal_add(st, &seal),
                None => Ok(()),
            }
        });
        match r {
            Some(Ok(())) => {}
            Some(Err(why)) => {
                crate::flashlog::line(&alloc::format!("heal: {} NOT kept: {why}", c.name));
                return Err(alloc::format!("{} not kept: {why}", c.name));
            }
            None => return Err(String::from("no vault open")),
        }
        crate::process::with_lock(|| names.iter().for_each(|n| crate::system::healed(n)));
        if *value && names.iter().any(|n| n == "zones") {
            crate::zone::table_stale();
        }
        crate::flashlog::line(&alloc::format!("heal: {} kept (A#{} bytes, BLAKE3 G#{:02X}{:02X}{:02X}{:02X}), {}", names.join(" "), c.size, c.blake3[0], c.blake3[1], c.blake3[2], c.blake3[3], if on_set { "as the set's object" } else { "under its plain name" }));
        kept.extend(names);
    }
    Ok(alloc::format!("heal: kept {}", kept.join(" ")))
}

/// The offered release's programs read against the vault (module docs), off the kernel lock, right after the offer (the door's Write [8], SYS_UNLOCK op 25): which the device holds (an object at the BLAKE3, or a plain name of the same bytes) and which it wants; a release lacking a program the device runs refused here, before anything is written. The words, or the refusal's.
pub fn resolve() -> Result<String, String> {
    let take = crate::process::with_lock(|| match stage().as_ref() {
        Some(s) if s.phase == STAGING && !s.resolved => Some((s.offer.blake3, s.offer.capsules.clone(), s.programs.iter().map(|p| (p.c.clone(), p.value)).collect::<Vec<_>>())),
        _ => None,
    });
    let Some((image, capsules, items)) = take else { return Err(String::from("no release waits to be read against the vault")) };
    let read = crate::service::with_store(|st| {
        let needs = crate::system::needs(st);
        let held: Vec<Option<Held>> = items
            .iter()
            .map(|(c, value)| {
                if matches!(st.object_len(OBJECTS, &c.blake3), Ok(Some(n)) if n as u64 == c.size) {
                    Some(Held::Object)
                } else if *value {
                    // A board value is held only as an object: its plain name is a driver's scope, which the vault process takes from the kernel's vault when it serves, so a copy seen here may be gone by the write.
                    None
                } else if matches!(st.value_blake3(&c.name), Ok(Some(h)) if h == c.blake3) {
                    Some(Held::Plain(c.name.clone()))
                } else {
                    None
                }
            })
            .collect();
        (needs, held)
    });
    let refuse = |why: String| {
        crate::flashlog::line(&alloc::format!("update: refused before anything was written: {why}"));
        crate::process::with_lock(|| {
            if let Some(s) = stage().as_mut().filter(|s| s.offer.blake3 == image) {
                s.phase = REFUSED;
                s.words = why.clone();
            }
        });
        why
    };
    let Some((needs, held)) = read else { return Err(refuse(String::from("no vault open: the programs cannot be read against it"))) };
    if let Some(n) = ferros_kist::system::missing(&capsules, needs.iter().map(String::as_str)) {
        return Err(refuse(alloc::format!("the release lacks {n}, which this device runs")));
    }
    crate::process::with_lock(|| {
        let Some(s) = stage().as_mut().filter(|s| s.offer.blake3 == image && s.phase == STAGING && !s.resolved) else { return Err(String::from("the release was dropped or replaced meanwhile")) };
        for (p, h) in s.programs.iter_mut().zip(held) {
            p.have = match h {
                Some(h) => Have::Held(h),
                None => Have::Coming(Vec::new()),
            };
        }
        s.resolved = true;
        let send = s.programs.iter().filter(|p| !p.here()).count();
        s.words = alloc::format!("{}; A#{send} to send, the rest held", s.count_words());
        crate::flashlog::line(&alloc::format!("update: read against the vault: {}", s.words));
        if s.whole() {
            s.phase = CHECKING;
            unsafe { core::arch::asm!("sev") };
        }
        Ok(s.words.clone())
    })
}

/// A piece of the program whose capsule is `blake3`, at byte `at`, in order (the door's Write [16], SYS_UNLOCK op 30): the bytes of it taken so far. The last piece of the last thing wanted makes the stage whole, and the service loop checks it.
pub fn program_piece(blake3: &[u8; 32], at: u64, bytes: &[u8]) -> Result<u64, &'static str> {
    let s = stage().as_mut().ok_or("no release offered")?;
    if s.phase != STAGING || !s.resolved {
        return Err("not taking programs: offer the release again");
    }
    let p = s.programs.iter_mut().find(|p| &p.c.blake3 == blake3).ok_or("the release names no program with that capsule")?;
    let size = p.c.size;
    let Have::Coming(b) = &mut p.have else { return Err("that program is held already: it is not sent") };
    // A heal's object asked again from its start: another source took over from one that broke off, so what came so far is let go.
    if s.heal && at == 0 {
        b.clear();
    }
    // WHY each check: `at` and the length are the sender's (USB or the stower's fetch); the size is the release's.
    if at != b.len() as u64 {
        return Err("a piece out of order");
    }
    if bytes.len() as u64 > size - at {
        return Err("past the program's length");
    }
    if b.capacity() == 0 && size > 0 {
        // WHY the bound: the size is the release's word for it (signed by the ferros key); a length no allocation can be is refused before the heap is asked.
        if size > isize::MAX as u64 || !crate::kheap::room(size as usize) || b.try_reserve_exact(size as usize).is_err() {
            return Err("kernel out of memory for the program");
        }
    }
    b.extend_from_slice(bytes);
    let n = b.len() as u64;
    if n == size {
        s.words = alloc::format!("{}; taking them", s.count_words());
        if s.whole() {
            s.phase = CHECKING;
            unsafe { core::arch::asm!("sev") };
        }
    }
    Ok(n)
}

/// The programs' record (the door's Read [15], SYS_UNLOCK op 29): [phase u8][the running set's id 32, zeros on the plain names][the release's set id 32, zeros before an offer][programs in all u32 LE][here u32 LE][wanted u32 LE][per wanted: its BLAKE3 32, its length u64 LE, the bytes taken u64 LE].
pub fn programs(out: &mut Vec<u8>) {
    let s = stage().as_ref();
    out.push(s.map_or(NONE, |s| s.phase));
    out.extend_from_slice(&crate::system::running_id());
    out.extend_from_slice(&s.map_or([0; 32], |s| s.offer.set_id()));
    out.extend_from_slice(&(s.map_or(0, |s| s.programs.len()) as u32).to_le_bytes());
    out.extend_from_slice(&(s.map_or(0, |s| s.here()) as u32).to_le_bytes());
    let wanted: Vec<&Program> = s.map(|s| s.programs.iter().filter(|p| matches!(p.have, Have::Coming(_)) && !p.here()).collect()).unwrap_or_default();
    out.extend_from_slice(&(wanted.len() as u32).to_le_bytes());
    for p in wanted {
        out.extend_from_slice(&p.c.blake3);
        out.extend_from_slice(&p.c.size.to_le_bytes());
        let got = if let Have::Coming(b) = &p.have { b.len() as u64 } else { 0 };
        out.extend_from_slice(&got.to_le_bytes());
    }
}

/// A piece of the image at byte `at`, in order: the bytes taken so far after it. The last piece makes it whole, and the service loop checks it.
pub fn piece(at: u64, bytes: &[u8]) -> Result<u64, &'static str> {
    let s = stage().as_mut().ok_or("no release offered")?;
    if s.phase != STAGING || s.heal {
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
        if s.whole() {
            s.phase = CHECKING;
            unsafe { core::arch::asm!("sev") };
        } else {
            s.words = alloc::format!("the boot image whole; {}: waiting for the rest", s.count_words());
        }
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

/// The checked update's request number, while it waits for its approve: its image and its programs together (ferros_kist::update `approve_id`).
pub fn ready_arg() -> Option<u64> {
    stage().as_ref().filter(|s| s.phase == READY).map(|s| ahau_core::approve::image_arg(&s.offer.approve_id()))
}

/// The approve settled for request number `arg` (process.rs `approve_settle`): the write goes ahead when it names the image that waits. Whether it did.
pub fn approved(arg: u64) -> bool {
    match stage().as_mut() {
        Some(s) if s.phase == READY && ahau_core::approve::image_arg(&s.offer.approve_id()) == arg => {
            s.phase = WRITING;
            // The progress from nothing, with what is to do, before the service loop takes the stage: the attest screen reads the totals as its try returns.
            PROGRESS.kept.store(0, Release);
            PROGRESS.programs.store(s.programs.len() as u64, Release);
            PROGRESS.written.store(0, Release);
            PROGRESS.read.store(0, Release);
            PROGRESS.blocks.store(s.offer.size / BLOCK as u64, Release);
            PROGRESS.step.store(P_PROGRAMS as u64, Release);
            crate::process::update_bell();
            unsafe { core::arch::asm!("sev") };
            true
        }
        _ => {
            // Nothing is written: a screen that waits for this approve's write is told so, with nothing done, never left reading the last write's end.
            for w in [&PROGRESS.kept, &PROGRESS.programs, &PROGRESS.written, &PROGRESS.read, &PROGRESS.blocks] {
                w.store(0, Release);
            }
            PROGRESS.step.store(P_REFUSED as u64, Release);
            crate::process::update_bell();
            false
        }
    }
}

/// Whether an update is being written into the other slot or is written there (WRITING, DONE): a restart then goes thru the bootloader, which is what boots the new slot (restart.rs `refusal`). Takes the kernel lock.
pub fn in_the_slot() -> bool {
    crate::process::with_lock(|| stage().as_ref().is_some_and(|s| s.phase == WRITING || s.phase == DONE))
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
        Some(s) if s.phase == CHECKING && (s.heal || !s.image.is_empty()) => {
            let came: Vec<(Capsule, bool, Vec<u8>)> = s.programs.iter_mut().map(|p| (p.c.clone(), p.value, if let Have::Coming(b) = &mut p.have { core::mem::take(b) } else { Vec::new() })).collect();
            // A heal is marked taken here (its bytes are out of the stage), so a second pass finds nothing to check.
            if s.heal {
                s.phase = WRITING;
            }
            Some((s.offer.clone(), core::mem::take(&mut s.image), came, s.heal))
        }
        _ => None,
    });
    let Some((offer, image, came, heal)) = take else { return };
    if heal {
        let r = heal_keep(&offer, came);
        crate::process::with_lock(|| {
            if let Some(s) = stage().as_mut().filter(|s| s.heal) {
                (s.phase, s.words) = match r {
                    Ok(words) => (DONE, words),
                    Err(why) => (REFUSED, why),
                };
            }
        });
        return;
    }
    let r = check(&offer, &image);
    // The programs checked only when the image passed: a refusal says one reason.
    let progs = match &r {
        Ok(_) => check_programs(came),
        Err(_) => Ok(Vec::new()),
    };
    crate::process::with_lock(|| {
        if let Some(s) = stage().as_mut() {
            match (r, progs) {
                (Ok((part, slot, rb, words)), Ok(checked)) => {
                    for (p, c) in s.programs.iter_mut().zip(checked) {
                        if let Some((bytes, seal)) = c {
                            p.have = Have::Checked(bytes, seal);
                        }
                    }
                    s.phase = READY;
                    s.target = Some((part, slot, rb));
                    s.image = image;
                    s.words = alloc::format!("{words}; {}, each checked", s.count_words());
                }
                (Err(why), _) | (_, Err(why)) => {
                    // Nothing kept: a refused update is offered again whole.
                    for p in s.programs.iter_mut() {
                        if matches!(p.have, Have::Coming(_)) {
                            p.have = Have::Coming(Vec::new());
                        }
                    }
                    s.phase = REFUSED;
                    s.words = why;
                }
            }
        }
    });
}

/// A board value that came is held to the release's length and BLAKE3 (ferros_kist::update `is_object`) and to nothing more: it is bytes for a driver, and no seal.
/// Each program that came (`came`, in the stage's order, with whether it is a board value; empty for one held) checked as the vault's store checks a capsule: its BLAKE3 the release's, then native code by the ferros key's rule (ferros_kist::native `check`, as service.rs `native_store`), masked code thru the gate and the sandbox checker (process.rs `install_capsule`), whose seal the write adds. Some((the bytes, the seal)) for each that came, None for one held.
fn check_programs(came: Vec<(Capsule, bool, Vec<u8>)>) -> Result<Vec<Option<(Vec<u8>, Option<[u8; 32]>)>>, String> {
    let refuse = |name: &str, why: &str| {
        let w = alloc::format!("the program {name}: {why}");
        crate::flashlog::line(&alloc::format!("update: refused at the check: {w}"));
        w
    };
    let mut out = Vec::with_capacity(came.len());
    for (c, value, bytes) in came {
        let c = &c;
        if bytes.is_empty() && c.size > 0 {
            out.push(None);
            continue;
        }
        crate::platform::pet_watchdogs();
        if value {
            if !ferros_kist::update::is_object(c, &bytes) {
                let w = alloc::format!("the board value {}: its BLAKE3 is not the release's", c.name);
                crate::flashlog::line(&alloc::format!("update: refused at the check: {w}"));
                return Err(w);
            }
            out.push(Some((bytes, None)));
            continue;
        }
        if bytes.len() as u64 != c.size || blake3::hash(&bytes).as_bytes() != &c.blake3 {
            return Err(refuse(&c.name, "its BLAKE3 is not the release's"));
        }
        let seal = match ferros_kist::native::kind(&bytes) {
            ferros_kist::native::Kind::Native => match ferros_kist::native::check(&bytes, None, cfg!(ferros_production)) {
                Ok(v) => {
                    crate::flashlog::line(&alloc::format!("update: the program {}: {}", c.name, crate::process::native_words(&v)));
                    None
                }
                Err(why) => return Err(refuse(&c.name, why)),
            },
            ferros_kist::native::Kind::Masked => Some(crate::process::install_capsule(&bytes).map_err(|why| refuse(&c.name, why))?),
            ferros_kist::native::Kind::Other => return Err(refuse(&c.name, "not a capsule (no code section)")),
        };
        out.push(Some((bytes, seal)));
    }
    Ok(out)
}

/// Whether the stage is whole and waits for its check (`check_staged`).
pub fn whole() -> bool {
    stage().as_ref().is_some_and(|s| s.phase == CHECKING && (s.heal || !s.image.is_empty()))
}

/// The service loop's pass: an image made whole is checked, an approved one written, a restart asked taken. Off the kernel lock.
pub fn step(store: &mut Option<crate::vault_boot::ShimStore>) {
    if RESTART.swap(false, core::sync::atomic::Ordering::AcqRel) {
        crate::flashlog::line("update: restarting into the slot the update wrote");
        crate::platform::reboot();
    }
    check_staged();
    let take = crate::process::with_lock(|| match stage().as_mut() {
        Some(s) if s.phase == WRITING && !s.heal && !s.image.is_empty() => {
            let progs: Vec<(Capsule, Have)> = s.programs.iter_mut().map(|p| (p.c.clone(), core::mem::replace(&mut p.have, Have::Unread))).collect();
            Some((s.offer.clone(), core::mem::take(&mut s.image), s.target, progs))
        }
        _ => None,
    });
    let Some((offer, image, target, progs)) = take else { return };
    let r = match target {
        Some((part, slot, rb)) => write(&offer, &image, &progs, part, slot, rb, store),
        None => {
            // No write began: the screen that waits for it is told so (a write that began told its own end).
            tell(P_REFUSED);
            Err(String::from("no checked target"))
        }
    };
    drop(image);
    drop(progs);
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
    // The running image already this one and the running set the release's: nothing to update (its partition read and hashed once, a run at a time). The same image with other programs (a device on its plain names, the first update that carries them) is written to the other slot again with its set, so the bootloader's fallback still has the slot it came from.
    let me = crate::partfs::find(mine).ok_or_else(|| refuse("no partition of the running slot's boot name"))?;
    let same_set = crate::system::running_id() == offer.set_id();
    if same_set && (me.last - me.first + 1) * BLOCK as u64 == offer.size && hash_part(me.lun, me.first, me.last - me.first + 1, |_| {}).as_ref() == Some(&offer.blake3) {
        return Err(refuse("the release's boot image and programs are the ones this device runs: nothing to update"));
    }
    crate::slot::update_ready(running as usize).map_err(refuse)?;
    let words = alloc::format!("checked: {target} (LU A#{} LBA A#{}..=A#{}), the image's BLAKE3 the release's, rollback index A#{} at location A#{} (the running image's A#{}); approve on the attest screen to write it", part.lun, part.first, part.last, rb.index, rb.location, running_rb.index);
    crate::flashlog::line(&alloc::format!("update: {words}"));
    Ok((target, 1 - running, rb, words))
}

/// A partition's blocks hashed a run at a time, `done` told the blocks read after each run; None when a read is refused.
fn hash_part(lun: u8, first: u64, blocks: u64, mut done: impl FnMut(u64)) -> Option<[u8; 32]> {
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
        done(k);
    }
    Some(*h.finalize().as_bytes())
}

/// Step 4 (module docs): the programs kept, the image written, read back and checked, the set bound to the slot written, the record kept, the slot switched. The words, or the refusal's.
fn write(offer: &Offer, image: &[u8], progs: &[(Capsule, Have)], target: &'static str, slot: u8, rb: Rollback, store: &mut Option<crate::vault_boot::ShimStore>) -> Result<String, String> {
    let fail = |why: String| {
        crate::flashlog::line(&alloc::format!("update: NOT written to the end: {why}"));
        // The attest screen says it, the bar left where it stopped; with no screen listening, the glass (the reason is the flash log's, above).
        if !tell(P_REFUSED) {
            crate::process::with_lock(|| crate::glass::notice_update(crate::glass::Note::words("updating ferros: NOT written; the slot running now stays the one that boots")));
        }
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
    // The programs first, a program at a time under the vault's lock: kept as objects the running system does not read (it reads its own set, or its plain names, until the restart).
    crate::flashlog::line(&alloc::format!("update: approved by the person's attest; keeping ferros's programs, then writing {target} (A#{blocks} blocks)"));
    let t_p = crate::platform::cntpct();
    let all = progs.len() as u64;
    say_count(0, all);
    for (k, (c, have)) in progs.iter().enumerate() {
        crate::platform::pet_watchdogs();
        // A plain name's copy is read whole: room for it in the kernel heap first, holding no lock, where the window can grow (kheap.rs `room`).
        if matches!(have, Have::Held(Held::Plain(_))) {
            crate::kheap::room(c.size as usize);
        }
        let r = crate::process::VAULT.with(|| match store.as_mut() {
            Some(st) => keep_program(st, c, have),
            None => Err("no vault open"),
        });
        r.map_err(|why| fail(alloc::format!("the program {}: {why}; the slot is not written, and the running slot stays the one that boots", c.name)))?;
        say_count(k as u64 + 1, all);
    }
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
        PROGRESS.written.store(k, Release);
        tell(P_WRITE);
    }
    if !crate::process::ufs_sync(p.lun) {
        return Err(fail(alloc::format!("the flash did not flush {target}; the slot is not switched")));
    }
    let written = crate::platform::cntpct();
    let back = hash_part(p.lun, p.first, blocks, |k| {
        PROGRESS.read.store(k, Release);
        tell(P_READ);
    });
    match back {
        Some(h) if h == offer.blake3 => {}
        Some(_) => return Err(fail(alloc::format!("{target} did not read back as the release's BLAKE3; the slot is not switched"))),
        None => return Err(fail(alloc::format!("{target} unreadable after the write; the slot is not switched"))),
    }
    let read = crate::platform::cntpct();
    tell(P_SWITCH);
    // The set bound to the slot just written (its kernel's commit and the release's programs), read back, before the switch: a boot of that slot always finds it.
    let set = ferros_kist::system::Set { slot, kernel: offer.built, release: offer.commit, capsules: offer.capsules.clone(), values: offer.values.clone() };
    crate::process::VAULT.with(|| match store.as_mut() {
        Some(st) => crate::system::bind(st, &set),
        None => Err("no vault open"),
    })
    .map_err(|why| fail(alloc::format!("the programs' set for slot {}: {why}; the slot is not switched", if slot == 0 { 'a' } else { 'b' })))?;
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
        "{} kept in A#{} ms; {target} written (A#{blocks} blocks in A#{} ms), read back in A#{} ms, its BLAKE3 the release's; release {} (rollback index A#{}) is slot {} with its programs and boots next; the slot this came from stays the fallback with its own; restart to start it",
        ferros_kist::system::programs_words(all, all),
        ms(t_p, t0),
        ms(t0, written),
        ms(written, read),
        ferros_kist::update::commit_words(&offer.commit),
        rb.index,
        if slot == 0 { 'a' } else { 'b' }
    );
    crate::flashlog::line(&alloc::format!("update: {words}"));
    if !tell(P_WRITTEN) {
        crate::process::with_lock(|| crate::glass::notice_update(crate::glass::Note::words("updating ferros: written; restart to start it")));
    }
    Ok(words)
}

/// One program kept for the set (`write`), under the vault's lock: one checked kept as its object and read back whole against its hash, and its seal added when masked; one held under its plain name copied to its object the same way (read, its BLAKE3 the release's again); one held as an object, nothing.
fn keep_program(st: &mut crate::vault_boot::ShimStore, c: &Capsule, have: &Have) -> Result<(), &'static str> {
    let put = |st: &mut crate::vault_boot::ShimStore, bytes: &[u8]| -> Result<(), &'static str> {
        if !matches!(st.object_len(OBJECTS, &c.blake3), Ok(Some(n)) if n as u64 == c.size) {
            st.object_put(OBJECTS, &c.blake3, bytes).map_err(|_| "the vault did not keep it")?;
        }
        // Read back whole: every piece opened and the whole held to the hash its address is (kvault `object_read`).
        match st.object_read(OBJECTS, &c.blake3, |_, _| {}) {
            Ok(Some(n)) if n as u64 == c.size => Ok(()),
            _ => Err("it did not read back as its BLAKE3"),
        }
    };
    match have {
        Have::Held(Held::Object) => Ok(()),
        Have::Held(Held::Plain(name)) => match st.get_by_key(name) {
            Ok(Some(v)) if blake3::hash(&v).as_bytes() == &c.blake3 => put(st, &v),
            _ => Err("its plain name no longer holds the release's bytes"),
        },
        Have::Checked(bytes, seal) => {
            put(st, bytes)?;
            match seal {
                Some(seal) => crate::service::seal_add(st, seal),
                None => Ok(()),
            }
        }
        Have::Unread | Have::Coming(_) => Err("neither held nor checked"),
    }
}

/// The programs kept so far, said in the stage's words and on the flash log, and told to the attest screen (`tell`); on the glass by the kernel (system.rs `programs_note`) only when no screen listens.
fn say_count(done: u64, all: u64) {
    let w = ferros_kist::system::programs_words(done, all);
    crate::flashlog::line(&alloc::format!("update: {w}"));
    PROGRESS.kept.store(done, Release);
    let heard = tell(P_PROGRAMS);
    crate::process::with_lock(|| {
        if let Some(s) = stage().as_mut() {
            s.words = alloc::format!("approved; keeping {w}, then the boot slot");
        }
        if !heard {
            crate::glass::notice_update(crate::system::programs_note(done, all));
        }
    });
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

/// At a cold boot (main.rs, after the slot's mark is decided): an update the last boots wrote and switched to, judged by the slot this boot came from, logged to the ledger and its record removed (read back gone). Nothing when there is none; kept for a later boot when the slot booted is not known.
/// True when this boot is the slot the update wrote, started and marked successful (`marked`): the old set may be dropped then (system.rs `drop_after_update`), and only then.
/// `proving`: the slot is not marked and this boot is to prove itself first (proving.rs). When it is the slot the update wrote, the record is kept and nothing is dropped: `proved` settles it at the mark, and a boot that falls back finds the record and says the update failed.
pub fn boot_check(store: &mut crate::vault_boot::ShimStore, marked: bool, proving: bool) -> bool {
    let Some(doc) = store.get_by_key(PENDING_KEY).ok().flatten() else { return false };
    let Some(booted) = crate::slot::booted() else {
        crate::flashlog::line("update: a pending update's record kept: this boot's slot is not known, so it is not judged");
        return false;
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
    let started = to == Some(booted as u64);
    if started && proving {
        crate::flashlog::line(&alloc::format!("update: release {commit} started from slot {} (written by boot b{}); the slot is not marked successful until this boot has proven itself, and until then the record, the old programs and the slot it came from, {}, stay as they are", letter(to), num("from_boot").unwrap_or(0), letter(from)));
        return false;
    }
    crate::flashlog::line(&if started {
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
    if started && !marked {
        crate::flashlog::line("update: this slot was not marked successful this boot, so the old programs are kept");
    }
    started && marked
}

/// The boot that wrote the pending update, when its record names the slot this boot came from as the one written (main.rs, for proving.rs: its restarts are held to the boots the slot's retries allow). None with no record, one unread, or one for another slot.
pub fn pending_from_boot(store: &mut crate::vault_boot::ShimStore) -> Option<u64> {
    let doc = store.get_by_key(PENDING_KEY).ok().flatten()?;
    let booted = crate::slot::booted()?;
    let read = vsf::schema::SectionBuilder::parse_document(pending_schema(), &doc, None).ok()?;
    let num = |name: &str| read.get_fields(name).first().and_then(|f| f.values.first()).and_then(|v| v.as_u64());
    (num("to") == Some(booted as u64)).then(|| num("from_boot")).flatten()
}

/// The slot this boot came from has proven itself and is marked successful (proving.rs `step`, the service loop, under the vault's lock): when it is the slot a pending update wrote, that is said on the ledger and the record removed (read back gone).
/// True then: the old set may be dropped (system.rs `drop_after_update`). False with no record, or one that names another slot (left for the next boot's `boot_check`).
pub fn proved(store: &mut crate::vault_boot::ShimStore) -> bool {
    let Some(doc) = store.get_by_key(PENDING_KEY).ok().flatten() else { return false };
    let Some(booted) = crate::slot::booted() else { return false };
    let read = vsf::schema::SectionBuilder::parse_document(pending_schema(), &doc, None).ok();
    let field = |name: &str| read.as_ref().and_then(|s| s.get_fields(name).first().and_then(|f| f.values.first()).cloned());
    if field("to").and_then(|v| v.as_u64()) != Some(booted as u64) {
        return false;
    }
    let commit = match field("commit") {
        Some(vsf::VsfType::hs(c)) if c.len() == 20 => ferros_kist::update::commit_words(&c[..].try_into().unwrap()),
        _ => String::from("(unread)"),
    };
    crate::flashlog::line(&alloc::format!("update: release {commit} proved itself on slot {} and the slot is marked successful", if booted == 0 { 'a' } else { 'b' }));
    let gone = store.remove_key(PENDING_KEY).is_ok() && store.get_by_key(PENDING_KEY).ok().flatten().is_none();
    if !gone {
        crate::flashlog::line("update: the pending record could not be removed; the next boot judges it again");
    }
    true
}
