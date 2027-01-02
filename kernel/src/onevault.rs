//! The one vault on the device (docs/ONE-VAULT.md): the kernel opens the vault the seed starts it from, says what it holds, keeps its own store in it, and marks its own image proven there once this boot has given its proofs.
//!
//! First stage, 2026-12-10: the open, the lines and the proof. Second, the same day: the kernel's own store (kvault.rs) lives in the one vault when the partition holds one. The flash log, the vault process's window and the clips window stay where they are, and a one-vault write that would land in a region of the older layout that is still written is refused (ferros_onevault `HalfDev`, the table `OLD_LAYOUT`).
//! This file is the part that needs the device: the flash as the engine's blocks, the running image's pieces, and the log. Everything decided from them is ferros_onevault's, host-tested there (crates/onevault tests/hold.rs).
//!
//! - **At boot** (`boot`, main.rs after the flash log is up and the clock is read): the partition is read as the seed reads it; with no one vault there, one line and nothing else, and the store opens on its older regions. With one, the engine opens it, one line says the root entry, the spine entry and the kernels, and one more says where this kernel stands among them.
//! - **One open a boot, one holder.** The open vault goes to the kernel's store (vault_boot.rs, kvault.rs `open_in`), which holds it until the power goes: the boot's lines, the store and the proof are the same engine, so there is never a second one on the vault. Only where no store takes it (no ira this boot) is it let go, and the proof then opens it for itself as the first stage did.
//! - **The proof** (`prove`, proving.rs `step`): when the running image is the vault's active kernel, unproven, the engine's `prove_kernel` commits it, thru the store's vault under the vault's lock. Once a boot.
//! - **A kernel update** (`install`, service.rs: a development Exec beside RELOAD's): the staged flat image, its signature and its signer go to ferros_onevault `install` thru the store's vault under the vault's lock. `status` says the kernels in one line.
//! - **A host's proof, development builds** (owner, 2026-12-11): the vault's proof also waits for a host's command answered over the cable, so a kernel that starts and cannot take another is never marked proven and never becomes the one to fall back to. The command is the status read (`status`), which comes thru the same door as a kernel update. Production builds wait for the boot's proofs alone, as before.
//! - **A vault is never made here.** The engine's open is given an exponent it refuses before it writes a block wherever it would make one (ferros_onevault `open`).

use alloc::boxed::Box;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use ferros_onevault::{Flash, Standing};
use manifestus::Block;

#[cfg(not(ferros_demo))]
unsafe extern "C" {
    static _start: u8;
    static __data_start: u8;
    static __data_end: u8;
    static __data_snap: u8;
    static __bss_end: u8;
}

/// The most blocks one UFS command moves here: kvault.rs `KV_RUN`'s number, for its reason (a run holds the UFS lock for one command).
const RUN: usize = 1 << 5;

/// Block operations since the last feed of the watchdogs, fed every 2^6 as kvault.rs `feed` does: the engine's open walks the index and a proof's commit is read back, however many blocks that is.
static OPS: AtomicU32 = AtomicU32::new(0);
fn feed() {
    if OPS.fetch_add(1, Ordering::Relaxed) & ((1 << 6) - 1) == 0 {
        crate::platform::pet_watchdogs();
    }
}

/// The ferros partition on LU 0, by blocks from its first: the flash the one vault's two halves lie on.
#[derive(Clone)]
pub struct Ufs {
    /// The partition's first block on the unit (ufs_device.rs `part`).
    first: u64,
}

impl Flash for Ufs {
    fn read(&mut self, block: u64, into: &mut [Block]) -> bool {
        for (k, chunk) in into.chunks_mut(RUN).enumerate() {
            feed();
            // SAFETY: a Block is 4096 bytes with no padding, so the chunk is chunk.len() x 4096 contiguous bytes.
            let bytes = unsafe { core::slice::from_raw_parts_mut(chunk.as_mut_ptr() as *mut u8, chunk.len() << 12) };
            if !crate::process::ufs_read_run(0, (self.first + block + (k * RUN) as u64) as u32, bytes) {
                return false;
            }
        }
        true
    }

    fn write(&mut self, block: u64, from: &[&Block]) -> bool {
        for (k, chunk) in from.chunks(RUN).enumerate() {
            feed();
            let mut bytes = alloc::vec::Vec::with_capacity(chunk.len() << 12);
            for b in chunk {
                bytes.extend_from_slice(&b[..]);
            }
            if !crate::process::ufs_write_run(0, (self.first + block + (k * RUN) as u64) as u32, &bytes) {
                return false;
            }
        }
        true
    }

    fn flush(&mut self) -> bool {
        crate::process::ufs_sync(0)
    }

    fn say(&mut self, line: &str) {
        crate::flashlog::line(line);
    }
}

/// The engine's storage events (a verify retried, a half dropped) into the flash log, as kvault.rs sends its own.
struct LogSink;
impl manifestus::EventSink for LogSink {
    fn emit(&mut self, e: manifestus::StorageEvent) {
        crate::flashlog::line(&alloc::format!("one vault: manifestus event: {e:?}"));
    }
}

/// The flash and the partition's length in blocks, once the partition is found.
fn partition() -> Option<(Ufs, u64)> {
    crate::ufs_device::part().map(|(first, blocks)| (Ufs { first: first as u64 }, blocks as u64))
}

/// BLAKE3 of this kernel's flat image as `ferros-mkimg sign-kernel` hashes it and the seed checks it, and the image's length; None on a build whose linker script keeps no first values of .data (aarch64.ld, aarch64-shim.ld: the range is empty there, and .data as it runs is not the image's).
/// The flat image is the ELF's loaded bytes from `_start` to `__bss_end` (tools/mkimg `elf_to_flat`: from the first segment's start to the last one's end in memory, zeros wherever the file has no byte). Its pieces here:
/// - `_start` to `__data_start`: the text and the read-only data as they run. Nothing writes them after the loader (restart.rs keeps the same bytes for the kernel's own restart, and `whole` compares them).
/// - `__data_start` to `__data_end`: .data as the loader left it, which `_entry` copied to `__data_snap` before the first write (main.rs).
/// - `__data_end` to `__bss_end`: the linker's gap up to .bss and .bss itself, which the file does not carry, so zeros in the image whatever they hold now.
#[cfg(not(ferros_demo))]
fn running() -> Option<([u8; 32], u64)> {
    let (s, ds, de, snap, be) = (&raw const _start as usize, &raw const __data_start as usize, &raw const __data_end as usize, &raw const __data_snap as usize, &raw const __bss_end as usize);
    if de == ds {
        return None;
    }
    // SAFETY: the kernel's own text and read-only data, and the snapshot of its data, at the lengths the linker gives; mapped for as long as the kernel runs, and neither is written after `_entry`.
    let (head, data) = unsafe { (core::slice::from_raw_parts(s as *const u8, ds - s), core::slice::from_raw_parts(snap as *const u8, de - ds)) };
    Some(ferros_onevault::image_hash(head, data, be - de))
}

/// A demo's kernel is a module the page loads, not a flat image a seed starts from a vault: it has no image hash, as a build whose linker script keeps no first values of .data has none.
#[cfg(ferros_demo)]
fn running() -> Option<([u8; 32], u64)> {
    None
}

/// Nothing to prove: no one vault, or this kernel is not its active one, or it is proven already.
const IDLE: u8 = 0;
/// This kernel is the vault's active one, unproven: `prove` marks it once the boot's proofs are in.
const OWES: u8 = 1;
/// The proof was made or tried this boot.
const DONE: u8 = 2;
static STATE: AtomicU8 = AtomicU8::new(IDLE);
/// The running image's hash as `boot` took it, for `prove`.
static RUNNING: [AtomicU64; 4] = [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)];

fn ms_since(t0: u64) -> u64 {
    (crate::platform::cntpct() - t0) / (crate::platform::cntfrq() / 1000)
}

/// What the boot found of the one vault on the partition.
pub enum Found {
    /// None: the kernel's store opens on its older regions, as before.
    None,
    /// One the seed's reader finds and the engine did not open: the store is in it, so there is no store this boot.
    Shut,
    /// One, open: the store takes it and holds it for the whole boot.
    Open(crate::kvault::Held),
}

/// At boot, once the partition is found, the flash log is up and the clock is read: what the partition holds of the one vault, where this kernel stands in it, and the open vault for the store to hold.
pub fn boot() -> Found {
    use crate::kvault::Dev;
    use ferros_onevault::{Half, HalfDev};
    let Some((flash, blocks)) = partition() else {
        crate::flashlog::line("one vault: not looked for, no ferros partition");
        return Found::None;
    };
    let t0 = crate::platform::cntpct();
    if let Err(why) = ferros_onevault::holds(&flash, blocks) {
        crate::flashlog::line(&alloc::format!("one vault: none on the ferros partition (A#{blocks} blocks, halves of A#{}): {}; read in A#{} ms, nothing written, the older regions as before", ferros_onevault::half_blocks(blocks), ferros_onevault::none_words(why), ms_since(t0)));
        return Found::None;
    }
    let (zero, one) = (Dev::Half(HalfDev::of(flash.clone(), blocks, Half::Zero)), Dev::Half(HalfDev::of(flash.clone(), blocks, Half::One)));
    let mut vault = match ferros_onevault::open_over(zero, one, crate::settings::eagle_now(), Box::new(LogSink)) {
        Ok(v) => v,
        Err(e) => {
            crate::flashlog::line(&alloc::format!("one vault: the seed's reader finds one on the ferros partition, but the engine did NOT open it ({e}); left as it is. The kernel's store is in that vault and nowhere else, so this boot has NO store"));
            return Found::Shut;
        }
    };
    crate::flashlog::line(&alloc::format!("one vault: open in A#{} ms on halves of A#{} blocks: {}", ms_since(t0), ferros_onevault::half_blocks(blocks), ferros_onevault::describe(&mut vault)));
    let kernels = vault.kernels().cloned().unwrap_or_default();
    let t1 = crate::platform::cntpct();
    let Some((hash, size)) = running() else {
        crate::flashlog::line("one vault: this build keeps no first values of its data, so it cannot take its own image's hash: it proves nothing in the vault");
        return Found::Open(vault);
    };
    for (word, bytes) in RUNNING.iter().zip(hash.chunks_exact(8)) {
        word.store(u64::from_le_bytes(bytes.try_into().unwrap()), Ordering::Release);
    }
    let me = alloc::format!("this kernel's image is {} of A#{size} bytes (hashed in A#{} ms)", ferros_onevault::prefix(&hash), ms_since(t1));
    crate::flashlog::line(&match ferros_onevault::standing(&kernels, &hash) {
        Standing::Active { proven: false } => {
            STATE.store(OWES, Ordering::Release);
            alloc::format!("one vault: {me}: the vault's active kernel, unproven; it is marked proven there when this boot's proofs are in{}", if cfg!(ferros_production) { "" } else { " and a host has been answered `ferros-bridge kernel status` (a development build's extra proof)" })
        }
        Standing::Active { proven: true } => alloc::format!("one vault: {me}: the vault's active kernel, proven before; nothing to prove"),
        Standing::Before => alloc::format!("one vault: {me}: NOT the vault's active kernel but the one before it; this boot proves nothing in the vault"),
        Standing::Neither => alloc::format!("one vault: {me}: NOT a kernel the vault holds (a development gate's, or a reload); this boot proves nothing in the vault"),
        Standing::NoKernel => alloc::format!("one vault: {me}: the vault places no kernel; this boot proves nothing in the vault"),
    });
    Found::Open(vault)
}

/// Whether this boot's kernel still owes the vault its proof: a proof that comes in wakes the service loop for it (proving.rs `report`).
pub fn owes() -> bool {
    STATE.load(Ordering::Acquire) == OWES
}

/// Every proof of this boot is in (proving.rs `step`, off the kernel lock): the vault's active kernel, which is this one, is marked proven. One try a boot: a proof that does not take is said, and the next boot proves itself again.
/// The commit is made by the engine that holds the vault: the store's (`store`, under the vault's lock, as every use of the store is). Where no store holds it (no ira this boot: vault_boot.rs let the boot's open go), nothing else is on the vault and it is opened here for the one commit.
pub fn prove(store: &mut Option<crate::vault_boot::ShimStore>) {
    if STATE.compare_exchange(OWES, DONE, Ordering::AcqRel, Ordering::Acquire).is_err() {
        return;
    }
    // `boot` stored the hash before it set OWES, so there is one.
    let hash = running_hash().expect("a kernel that owes its proof took its image's hash at boot");
    let t0 = crate::platform::cntpct();
    let now = crate::settings::eagle_now();
    let done = match store.as_mut().filter(|s| s.in_one_vault()) {
        Some(s) => crate::process::VAULT.with(|| {
            let vault = s.one_vault().expect("the store is in the one vault");
            let stood = ferros_onevault::prove(vault, &hash, now)?;
            Ok((stood, ferros_onevault::describe(vault)))
        }),
        None => {
            let Some((flash, blocks)) = partition() else { return };
            ferros_onevault::open(&flash, blocks, now, Box::new(LogSink)).and_then(|mut vault| {
                let stood = ferros_onevault::prove(&mut vault, &hash, now)?;
                Ok((stood, ferros_onevault::describe(&mut vault)))
            })
        }
    };
    crate::flashlog::line(&match done {
        Ok((Standing::Active { proven: false }, now_holds)) => alloc::format!("one vault: every proof is in; the active kernel {} marked proven in A#{} ms: {now_holds}", ferros_onevault::prefix(&hash), ms_since(t0)),
        Ok((stood, now_holds)) => alloc::format!("one vault: every proof is in, but nothing was marked: this kernel ({}) no longer stands as the unproven active one ({stood:?}): {now_holds}", ferros_onevault::prefix(&hash)),
        Err(e) => alloc::format!("one vault: every proof is in, but the active kernel {} was NOT marked proven ({e}); the next boot proves itself again", ferros_onevault::prefix(&hash)),
    });
}

/// Whether a host's command has been answered over the cable this boot (`status`): a development build's extra proof.
static HOST: AtomicBool = AtomicBool::new(false);

/// Whether the host's proof is in: always on a production build, which asks for none.
/// A development build's kernel is marked proven only once it has answered a host (owner, 2026-12-11): one that starts, draws and cannot be reached over the cable could never take the next kernel, and proven it would be the kernel every later one falls back to.
pub fn host_proved() -> bool {
    cfg!(ferros_production) || HOST.load(Ordering::Acquire)
}

/// This kernel's image hash as `boot` took it; None where the boot took none (no one vault opened, or a build that cannot hash itself).
fn running_hash() -> Option<[u8; 32]> {
    let mut hash = [0u8; 32];
    for (word, bytes) in RUNNING.iter().zip(hash.chunks_exact_mut(8)) {
        bytes.copy_from_slice(&word.load(Ordering::Acquire).to_le_bytes());
    }
    (hash != [0u8; 32]).then_some(hash)
}

/// The store's one vault, or why there is none to reach, in words.
#[cfg(not(ferros_production))]
fn held(store: &mut Option<crate::vault_boot::ShimStore>) -> Result<&mut crate::kvault::Held, &'static str> {
    match store.as_mut() {
        None => Err("the kernel has no store this boot (no ira, or the one vault did not open)"),
        Some(s) => s.one_vault().ok_or("the kernel's store is on the older regions: this partition holds no one vault"),
    }
}

/// `ferros-bridge kernel status` (service.rs, development builds): the kernels the vault places, in one line, and where this kernel stands among them.
/// An answer that reached the vault is the host's proof (`host_proved`): the command came over the cable, thru the service loop and the vault's lock to the store's engine, which is the way a kernel update comes.
/// The service loop's next pass makes the vault's proof when the boot's own proofs are in (proving.rs `step`).
#[cfg(not(ferros_production))]
pub fn status(store: &mut Option<crate::vault_boot::ShimStore>) -> (bool, alloc::string::String) {
    let answer = crate::process::VAULT.with(|| {
        let vault = held(store)?;
        let kernels = vault.kernels().cloned().unwrap_or_default();
        Ok::<_, &'static str>((ferros_onevault::describe(vault), running_hash().map(|h| (h, ferros_onevault::standing(&kernels, &h)))))
    });
    match answer {
        Err(why) => (false, alloc::format!("one vault: no status: {why}")),
        Ok((holds, me)) => {
            let first = !HOST.swap(true, Ordering::AcqRel);
            let me = match me {
                Some((h, Standing::Active { proven: true })) => alloc::format!("this kernel ({}) is the active one, proven", ferros_onevault::prefix(&h)),
                Some((h, Standing::Active { proven: false })) => alloc::format!(
                    "this kernel ({}) is the active one, unproven; {}",
                    ferros_onevault::prefix(&h),
                    match (STATE.load(Ordering::Acquire), crate::proving::proofs() & ferros_kist::proving::ALL == ferros_kist::proving::ALL) {
                        (OWES, true) => "this answer was the proof it waited for, and it is marked proven now: ask again",
                        (OWES, false) => "this answer is the host's proof, and it is marked proven when the boot's own proofs are in",
                        _ => "its proof was tried this boot and did not take (the flash log says why)",
                    }
                ),
                Some((h, Standing::Before)) => alloc::format!("this kernel ({}) is the one before: the seed passed the active one over, or something else started this one", ferros_onevault::prefix(&h)),
                Some((h, Standing::Neither)) => alloc::format!("this kernel ({}) is not one the vault places (a development gate's, or a reload)", ferros_onevault::prefix(&h)),
                Some((h, Standing::NoKernel)) => alloc::format!("this kernel ({}) runs, and the vault places none", ferros_onevault::prefix(&h)),
                None => alloc::string::String::from("this kernel's own image hash was not taken this boot"),
            };
            if first {
                crate::flashlog::line("one vault: a host's `kernel status` answered over the cable: the host's proof is in (development builds)");
                // The service loop woken for proving.rs `step`, as a proof's report wakes it.
                crate::machine::wake();
            }
            (true, alloc::format!("one vault: {holds}; {me}"))
        }
    }
}

/// Which restart goes thru the seed onto this vault (`restart_words`): a plain one, by a jump to the hv's kept seed; a cold one alone, thru the bootloader; or neither.
#[cfg(not(ferros_production))]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Restart {
    Jump,
    Cold,
    Neither,
}

/// Whether a restart asked for now is a jump to the seed onto this vault, in words (service.rs, development builds: `KERNEL Read [1]`, which `ferros-bridge reload` asks before it sends a byte, and `ferros-bridge reboot` to say which way it goes).
/// Yes only where both hold: the store is in the one vault, so the kernel a `kernel` install writes is the one the seed reads; and restart.rs `seed_refusal` has nothing against the jump.
/// It changes nothing and is no proof: `status` is the answer a new kernel waits for.
#[cfg(not(ferros_production))]
pub fn restart_words(store: &mut Option<crate::vault_boot::ShimStore>) -> (Restart, alloc::string::String) {
    let seed = crate::restart::seed_refusal();
    let vault = crate::process::VAULT.with(|| held(store).err());
    match (seed, vault) {
        (None, None) => (Restart::Jump, alloc::string::String::from("restart: thru the seed: a restart asked for now is a jump to the hv's kept seed, which starts the kernel this device's one vault places")),
        (Some(why), None) if crate::restart::cold_is_thru_seed() => (Restart::Cold, alloc::format!("restart: thru the seed by a cold restart only (REBOOT [2], `ferros-bridge reboot cold`): the bootloader starts the seed this device's slot holds, which starts the kernel its one vault places; a plain restart is not one ({why})")),
        (seed, vault) => (Restart::Neither, alloc::format!("restart: NOT thru the seed: {}{}{}", seed.unwrap_or(""), if seed.is_some() && vault.is_some() { "; and " } else { "" }, vault.unwrap_or(""))),
    }
}

/// Which kernel runs, typed for a host that has to compare (service.rs, development builds: `KERNEL Read [2]`, the last step of `ferros-bridge reload`): this kernel's image hash and where it stands among the kernels the vault places.
/// The standing's byte: 0 the active one and proven, 1 the active one and unproven, 2 the one before, 3 neither, 4 the vault places none.
/// It changes nothing and is no proof.
#[cfg(not(ferros_production))]
pub fn which_runs(store: &mut Option<crate::vault_boot::ShimStore>) -> Result<([u8; 32], u8), &'static str> {
    let hash = running_hash().ok_or("this kernel's own image hash was not taken this boot")?;
    let kernels = crate::process::VAULT.with(|| held(store).map(|vault| vault.kernels().cloned().unwrap_or_default()))?;
    Ok((
        hash,
        match ferros_onevault::standing(&kernels, &hash) {
            Standing::Active { proven: true } => 0,
            Standing::Active { proven: false } => 1,
            Standing::Before => 2,
            Standing::Neither => 3,
            Standing::NoKernel => 4,
        },
    ))
}

/// A kernel update (service.rs, development builds): `flat` is the image RELOAD's Write staged and held to its hash, `signature` and `signer` the host's.
/// Every check is ferros_onevault `install`'s, made before the first block is written; the engine is the store's, under the vault's lock, as for the proof.
/// The answer: whether it was installed, and the words for the host and the flash log, with the time it took under the lock.
/// The watchdogs are fed by the flash's own block operations (`feed`, every 2^6 commands); between them lie the image's BLAKE3 (twice: the check's and the engine's), two signature checks and the furrows' seals, none of which feeds.
#[cfg(not(ferros_production))]
pub fn install(store: &mut Option<crate::vault_boot::ShimStore>, flat: &[u8], signature: &[u8; 64], signer: &[u8; 32]) -> (bool, alloc::string::String) {
    let Some((_, blocks)) = partition() else {
        return (false, alloc::string::String::from("one vault: kernel NOT installed: no ferros partition"));
    };
    let t0 = crate::platform::cntpct();
    let now = crate::settings::eagle_now();
    let done = crate::process::VAULT.with(|| {
        let vault = held(store).map_err(alloc::string::String::from)?;
        let (plow, generation) = (vault.engine_stats().plow, vault.generation().unwrap_or(0));
        let installed = ferros_onevault::install(vault, blocks, flat, signature, signer, now).map_err(|e| alloc::format!("{e}"))?;
        Ok::<_, alloc::string::String>((installed, vault.engine_stats().plow - plow, generation, ferros_onevault::describe(vault)))
    });
    let (ok, line) = match done {
        Ok((k, moved, generation, holds)) => (
            true,
            alloc::format!(
                "one vault: kernel {} of A#{} bytes installed in A#{} ms under the vault's lock ({}; the plow moved A#{moved} blocks from spine entry A#{generation}): {holds}. The seed starts it at the next start, once, and the kernel before after that unless it proves itself",
                ferros_onevault::prefix(&k.hash),
                k.size,
                ms_since(t0),
                match k.was {
                    ferros_onevault::Was::New => "new to the vault",
                    ferros_onevault::Was::Active => "the active kernel already: nothing stored, a try-once mark naming it dropped",
                    ferros_onevault::Was::Before => "the kernel before: the two swapped back",
                }
            ),
        ),
        Err(why) => (false, alloc::format!("one vault: kernel NOT installed (A#{} bytes staged, A#{} ms): {why}", flat.len(), ms_since(t0))),
    };
    crate::flashlog::line(&line);
    (ok, line)
}

/// The state in words, for `diag slot` beside the boot slot's.
pub fn words() -> &'static str {
    match STATE.load(Ordering::Acquire) {
        OWES if !host_proved() => "one vault: this kernel is the active one, unproven; marked when this boot's proofs are in and a host has been answered `ferros-bridge kernel status` (a development build's extra proof, not in yet)",
        OWES => "one vault: this kernel is the active one, unproven; marked when this boot's proofs are in",
        DONE => "one vault: this kernel's proof was made or tried this boot (the flash log says which)",
        _ => "one vault: nothing to prove this boot (no one vault, or this kernel is not its unproven active one)",
    }
}
