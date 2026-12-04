//! "Allow unlocking" (docs/FLASHER.md "Updating while locked" (b); owner, 2026-12-04: the production builds "with the bootloader unlock feature built in"): the OEM-unlocking flag Android keeps for the bootloader, which ferros must keep itself, since a locked device whose flag is off can never be unlocked again.
//!
//! Where it lives (measured on the Pro, 2026-12-04, its frp as Android left it with OEM unlocking on): the `frp` partition (Android's persistent data block, 512 KiB on LU 0), its last byte the flag (1 on, 0 off), its first 32 bytes a SHA-256 over the whole partition with those 32 bytes taken as zeros (the Pro's matched exactly; not SHA-256 of the rest alone, as AOSP's comments read). The rest: G#19901873 at byte 32 (the block's type marker), the FRP secret's magic G#DAC2FCCD near the end.
//! Whether the bootloader reads this byte or asks Titan's own device lock is not proven (FLASHER.md (b)'s measurement, on the 8a: `fastboot flashing get_unlock_ability` before and after a change).
//!
//! The flag is read once at the service loop's start and after every write (`FLAG`), so SYS_UNLOCK op 23 answers from memory under the kernel lock; a change is approved on the attest screen (ahau_core::approve::ALLOW_UNLOCK) and written by the service loop outside the kernel lock (`WANT`, `step`).

use alloc::vec::Vec;
use core::sync::atomic::{AtomicU8, Ordering};

/// The flag as last read: 0 not read yet, 1 off, 2 on, 3 unreadable (no `frp`, a read refused, a partition not as above).
static FLAG: AtomicU8 = AtomicU8::new(0);
/// A change the approve settled (process.rs `approve_settle`): 0 none, 1 off, 2 on; taken by the service loop.
static WANT: AtomicU8 = AtomicU8::new(0);

const BLOCK: usize = 1 << 12;
/// The most blocks a `frp` is taken at: 2^8 (1 MiB; both Pixels' is 128 blocks). WHY: the length is the GPT's (read off the flash), and the whole partition is read into the heap to hash it.
const MOST: u64 = 1 << 8;

/// The flag for SYS_UNLOCK op 23: Some(on), None while it is not read or does not read.
pub fn flag() -> Option<bool> {
    match FLAG.load(Ordering::Acquire) {
        1 => Some(false),
        2 => Some(true),
        _ => None,
    }
}

/// The approve settled a change (under the kernel lock): kept for the service loop, which writes it on its next pass.
pub fn want(on: bool) {
    WANT.store(1 + on as u8, Ordering::Release);
    unsafe { core::arch::asm!("sev") };
}

/// The whole partition: (its LU, its first LBA, its bytes).
fn read_all() -> Result<(u8, u64, Vec<u8>), &'static str> {
    let p = crate::partfs::find("frp").ok_or("no frp partition")?;
    let n = p.last - p.first + 1;
    if n < 1 || n > MOST {
        return Err("frp is not a size this reads");
    }
    let mut b = alloc::vec![0u8; n as usize * BLOCK];
    if !crate::process::ufs_read_run(p.lun, p.first as u32, &mut b) {
        return Err("frp unreadable");
    }
    Ok((p.lun, p.first, b))
}

/// The digest Android keeps in the first 32 bytes: SHA-256 over the partition with those bytes as zeros.
fn digest(part: &[u8]) -> [u8; 32] {
    use sha2::Digest;
    let mut h = sha2::Sha256::new();
    h.update([0u8; 32]);
    h.update(&part[32..]);
    h.finalize().into()
}

/// Read the flag into `FLAG`; the words for the flash log.
pub fn read() -> alloc::string::String {
    match read_all() {
        Ok((_, _, b)) => {
            let on = b[b.len() - 1] != 0;
            FLAG.store(1 + on as u8, Ordering::Release);
            alloc::format!("allow unlocking (frp's last byte): {} (G#{:02X}), its digest {}", if on { "on" } else { "off" }, b[b.len() - 1], if digest(&b) == b[..32] { "matches" } else { "does NOT match" })
        }
        Err(e) => {
            FLAG.store(3, Ordering::Release);
            alloc::format!("allow unlocking: not read: {e}")
        }
    }
}

/// Write the flag: the last byte and the digest, the last block then the first, the cache flushed, both read back. Nothing is written when the flag and the digest are already so, unless `again` (the development test: the same bytes written over themselves). The words for the flash log.
pub fn write(on: bool, again: bool) -> Result<alloc::string::String, &'static str> {
    let (lun, first, mut b) = read_all()?;
    let was = b[b.len() - 1];
    let n = b.len();
    b[n - 1] = on as u8;
    let d = digest(&b);
    let same = was == on as u8 && b[..32] == d;
    if same && !again {
        read();
        return Ok(alloc::format!("allow unlocking: already {}, nothing written", if on { "on" } else { "off" }));
    }
    b[..32].copy_from_slice(&d);
    let last = first + (n / BLOCK) as u64 - 1;
    // The flag's block first, then the digest's: torn between them, Android would find the digest wrong and clear frp, which leaves the flag off (the safe way); ferros reads the byte alone.
    if !crate::process::ufs_write_run(lun, last as u32, &b[n - BLOCK..]) || !crate::process::ufs_write_run(lun, first as u32, &b[..BLOCK]) {
        read();
        return Err("the flash refused the write");
    }
    if !crate::process::ufs_sync(lun) {
        read();
        return Err("the flash did not flush");
    }
    let (_, _, back) = read_all()?;
    read();
    if back != b {
        return Err("frp did not read back as written");
    }
    Ok(alloc::format!("allow unlocking: {} -> {} (G#{was:02X} -> G#{:02X}), digest written and read back{}", if was != 0 { "on" } else { "off" }, if on { "on" } else { "off" }, on as u8, if same { "; the same bytes over themselves" } else { "" }))
}

/// The service loop's pass: the flag read once, and an approved change written.
pub fn step() {
    if FLAG.load(Ordering::Acquire) == 0 {
        crate::flashlog::line(&read());
    }
    match WANT.swap(0, Ordering::AcqRel) {
        0 => {}
        w => {
            let on = w == 2;
            crate::flashlog::line(&match write(on, false) {
                Ok(words) => words,
                Err(e) => alloc::format!("allow unlocking: {} NOT written: {e}", if on { "on" } else { "off" }),
            });
        }
    }
}
