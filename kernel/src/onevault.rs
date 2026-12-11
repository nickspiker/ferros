//! The one vault on the device (docs/ONE-VAULT.md): the kernel opens the vault the seed starts it from, says what it holds, keeps its own store in it, and marks its own image proven there once this boot has given its proofs.
//!
//! First stage, 2026-12-10: the open, the lines and the proof. Second, the same day: the kernel's own store (kvault.rs) lives in the one vault when the partition holds one. The flash log, the vault process's window and the clips window stay where they are, and a one-vault write that would land in a region of the older layout that is still written is refused (ferros_onevault `HalfDev`, the table `OLD_LAYOUT`).
//! This file is the part that needs the device: the flash as the engine's blocks, the running image's pieces, and the log. Everything decided from them is ferros_onevault's, host-tested there (crates/onevault tests/hold.rs).
//!
//! - **At boot** (`boot`, main.rs after the flash log is up and the clock is read): the partition is read as the seed reads it; with no one vault there, one line and nothing else, and the store opens on its older regions. With one, the engine opens it, one line says the root entry, the spine entry and the kernels, and one more says where this kernel stands among them.
//! - **One open a boot, one holder.** The open vault goes to the kernel's store (vault_boot.rs, kvault.rs `open_in`), which holds it until the power goes: the boot's lines, the store and the proof are the same engine, so there is never a second one on the vault. Only where no store takes it (no ira this boot) is it let go, and the proof then opens it for itself as the first stage did.
//! - **The proof** (`prove`, proving.rs `step`): when the running image is the vault's active kernel, unproven, the engine's `prove_kernel` commits it, thru the store's vault under the vault's lock. Once a boot.
//! - **A vault is never made here.** The engine's open is given an exponent it refuses before it writes a block wherever it would make one (ferros_onevault `open`).

use alloc::boxed::Box;
use core::sync::atomic::{AtomicU32, AtomicU64, AtomicU8, Ordering};
use ferros_onevault::{Flash, Standing};
use manifestus::Block;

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
fn running() -> Option<([u8; 32], u64)> {
    let (s, ds, de, snap, be) = (&raw const _start as usize, &raw const __data_start as usize, &raw const __data_end as usize, &raw const __data_snap as usize, &raw const __bss_end as usize);
    if de == ds {
        return None;
    }
    // SAFETY: the kernel's own text and read-only data, and the snapshot of its data, at the lengths the linker gives; mapped for as long as the kernel runs, and neither is written after `_entry`.
    let (head, data) = unsafe { (core::slice::from_raw_parts(s as *const u8, ds - s), core::slice::from_raw_parts(snap as *const u8, de - ds)) };
    Some(ferros_onevault::image_hash(head, data, be - de))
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
            alloc::format!("one vault: {me}: the vault's active kernel, unproven; it is marked proven there when this boot's proofs are in")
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
    let mut hash = [0u8; 32];
    for (word, bytes) in RUNNING.iter().zip(hash.chunks_exact_mut(8)) {
        bytes.copy_from_slice(&word.load(Ordering::Acquire).to_le_bytes());
    }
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

/// The state in words, for `diag slot` beside the boot slot's.
pub fn words() -> &'static str {
    match STATE.load(Ordering::Acquire) {
        OWES => "one vault: this kernel is the active one, unproven; marked when this boot's proofs are in",
        DONE => "one vault: this kernel's proof was made or tried this boot (the flash log says which)",
        _ => "one vault: nothing to prove this boot (no one vault, or this kernel is not its unproven active one)",
    }
}
