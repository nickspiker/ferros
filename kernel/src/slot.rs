//! A/B slot marking on husky: tell the bootloader that the slot ferros booted from is good, so ABL stops counting down its retries and the slot stays ferros across power cycles — what Android's boot-control HAL does once boot completes.
//!
//! The record is the `devinfo` partition (UFS LUN 3, 4 KiB LBA 6), measured on hardware (2026-10-14): magic "DEVI", u16 major = 3, then at G#30 one 4-byte word per slot (a, b): byte 0 = retries left, byte 1 = flags (b0 unbootable, b1 successful, b2 active, b3 de-activated by a switch — not booted). `fastboot --set-active` sets retries to 3, every ABL boot of an unmarked slot takes one, a marked slot keeps its count. Nothing else in the partition changed across slot switches and boots (no checksum, no mirror). The rest of the block is factory identity data (serials, MACs, IMEIs): it is rewritten byte-identical and verified, never altered.
//!
//! Which slot booted is taken from two independent sources that must agree: the last `androidboot.slot_suffix` in the bootconfig ABL appends to the initrd (it carries two, `_a` then the real one — `:=` overrides, last wins), and devinfo's active bit. Any disagreement, unknown version or unknown flag bit → nothing is written.

use ferros_hal::ufs::UfsController;

const UFS_BASE: usize = 0x1320_0000;
pub const DEVINFO_LUN: u8 = 3;
pub const DEVINFO_LBA: u32 = 6;
const SLOT_WORDS: usize = 0x30;
const FLAG_SUCCESSFUL: u8 = 1 << 1;
const FLAG_ACTIVE: u8 = 1 << 2;
/// Bit 3: set on the slot that was de-activated by a switch (`fastboot --set-active` leaves it on the old slot and clears it on the new; measured 2026-10-17). A slot carrying it is not booted. Earlier guessed as "fastboot-ok".
const FLAG_DEACTIVATED: u8 = 1 << 3;
const FLAG_KNOWN: u8 = 0x0F;
/// The flags this board's record may carry. komodo's bootloader sets one more bit, G#10, on both slots (its meaning not known; `fastboot getvar` reports the four below it as husky's are read, 2026-12-16), kept as found by every write here.
fn known() -> u8 {
    if crate::board::komodo() { FLAG_KNOWN | 0x10 } else { FLAG_KNOWN }
}
/// The retries `switch_for_update` gives the slot an update wrote (what `fastboot --set-active` gives): the bootloader boots it unmarked at most this many times (proving.rs holds its restarts to that).
pub const UPDATE_RETRIES: u8 = 3;

/// Outcome of `mark_booted_slot`, reported in DIAG as SLOT_MARK.
pub const MARKED: u32 = 0;
pub const ALREADY: u32 = 1;
/// The slot is not marked successful and this boot is to prove itself first (proving.rs; docs/BOOT.md "The slot proves itself"): nothing was written.
pub const UNPROVEN: u32 = 2;
pub const NO_INITRD: u32 = 0x10;
pub const NO_BOOTCONFIG: u32 = 0x11;
pub const NO_SLOT_SUFFIX: u32 = 0x12;
pub const READ_FAILED: u32 = 0x20;
pub const BAD_FORMAT: u32 = 0x21;
pub const UNKNOWN_FLAGS: u32 = 0x22;
pub const NOT_ACTIVE: u32 = 0x23;
pub const WRITE_FAILED: u32 = 0x30;
pub const VERIFY_FAILED: u32 = 0x31;
/// The devinfo write took but the UFS bBootLunEn attribute could not be switched (or did not read back): the bootloader would boot the old slot and re-sync devinfo to it.
pub const BOOTLUN_FAILED: u32 = 0x32;

pub struct SlotMark {
    /// 0 = a, 1 = b, G#FF = unknown.
    pub slot: u32,
    /// The booted slot's devinfo word before and after (LE: retries | flags << 8).
    pub before: u32,
    pub after: u32,
    /// The other slot's devinfo word as read (0 when devinfo was not read): whether the bootloader has a proven slot to fall back to (ferros_kist::proving `fallback`).
    pub other: u32,
    pub result: u32,
}

/// The booted slot from ABL's bootconfig: the trailer "#BOOTCONFIG\n" ends the initrd, preceded by the text size and checksum (u32 LE each).
fn booted_slot(dtb_addr: u64) -> Result<usize, u32> {
    let dtb = unsafe { ferros_hal::dtb::Dtb::from_ptr(dtb_addr as *const u8) }.ok_or(NO_INITRD)?;
    let prop = dtb.find_node_prop(b"chosen", b"linux,initrd-end").ok_or(NO_INITRD)?;
    let end = if prop.data.len() >= 8 { prop.as_u64() } else { prop.as_u32().map(|v| v as u64) }.ok_or(NO_INITRD)? as usize;
    if end < 20 {
        return Err(NO_BOOTCONFIG);
    }
    let tail = unsafe { core::slice::from_raw_parts((end - 20) as *const u8, 20) };
    if &tail[8..] != b"#BOOTCONFIG\n" {
        return Err(NO_BOOTCONFIG);
    }
    let size = u32::from_le_bytes([tail[0], tail[1], tail[2], tail[3]]) as usize;
    if size == 0 || size > 64 * 1024 || size > end - 20 {
        return Err(NO_BOOTCONFIG);
    }
    let text = unsafe { core::slice::from_raw_parts((end - 20 - size) as *const u8, size) };
    let key = b"androidboot.slot_suffix";
    let at = text.windows(key.len()).rposition(|w| w == key).ok_or(NO_SLOT_SUFFIX)?;
    let line = &text[at + key.len()..];
    let line = &line[..line.iter().position(|&c| c == b'\n').unwrap_or(line.len())];
    let eq = line.iter().position(|&c| c == b'=').ok_or(NO_SLOT_SUFFIX)?;
    match line[eq + 1..].iter().filter(|&&c| c != b' ' && c != b'"').copied().collect::<alloc::vec::Vec<u8>>().as_slice() {
        b"_a" => Ok(0),
        b"_b" => Ok(1),
        _ => Err(NO_SLOT_SUFFIX),
    }
}

fn read_devinfo(ufs: &UfsController) -> Option<alloc::vec::Vec<u8>> {
    // A LUN's first command after power-on can report UNIT ATTENTION; it succeeds on retry.
    for _ in 0..4 {
        if ufs.read_block_lun(DEVINFO_LUN, DEVINFO_LBA) == 0 && ufs.last_response_status() == 0 {
            return Some(ufs.data_buffer().to_vec());
        }
    }
    None
}

/// The slot this boot came from, as ABL's bootconfig names it (`remember_booted`): 0 a, 1 b, G#FF not known (a RELOAD, a hot handoff, no bootconfig). The A/B updater writes only the other slot (update.rs).
static BOOTED: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0xFF);

/// Read and keep the slot this boot came from (main.rs, on a real ABL boot, before the marking). `dtb_addr` as `mark_booted_slot` takes it.
pub fn remember_booted(dtb_addr: u64) {
    if let Ok(s) = booted_slot(dtb_addr) {
        BOOTED.store(s as u8, core::sync::atomic::Ordering::Release);
    }
}

/// The slot this boot came from: Some(0) a, Some(1) b, None not known.
pub fn booted() -> Option<u8> {
    match BOOTED.load(core::sync::atomic::Ordering::Acquire) {
        s @ (0 | 1) => Some(s),
        _ => None,
    }
}

/// Mark the slot this boot came from as successful. `dtb_addr` must be ABL's DTB pointer (a real boot, not a RELOAD); the UFS link must be up.
/// With `prove` (main.rs, a boot that proves itself first: ferros_kist::proving `at_boot`), a slot not yet marked is left as it is and the result is `UNPROVEN`: nothing is written, and `mark_proven` marks it once the proofs are in. A slot marked by an earlier boot is treated as ever (`ALREADY`, the spare re-armed).
pub fn mark_booted_slot(dtb_addr: u64, prove: bool) -> SlotMark {
    // Every devinfo read and write here holds the UFS lock (process.rs `UFS`): the controller is one command at a time, and these use its data block between commands.
    crate::process::UFS.with(|| mark_slot_held(booted_slot(dtb_addr), prove))
}

/// Mark the slot this boot came from as successful, now that it has proven itself (proving.rs `step`, the service loop): the slot is the one `remember_booted` kept at boot, and every check `mark_booted_slot` makes is made again on devinfo as it is now.
pub fn mark_proven() -> SlotMark {
    crate::process::UFS.with(|| mark_slot_held(booted().map(|s| s as usize).ok_or(NO_SLOT_SUFFIX), false))
}

fn mark_slot_held(booted: Result<usize, u32>, prove: bool) -> SlotMark {
    let mut m = SlotMark { slot: 0xFF, before: 0, after: 0, other: 0, result: 0 };
    let slot = match booted {
        Ok(s) => s,
        Err(e) => {
            m.result = e;
            return m;
        }
    };
    m.slot = slot as u32;
    let ufs = UfsController::new(UFS_BASE);
    let Some(block) = read_devinfo(&ufs) else {
        m.result = READ_FAILED;
        return m;
    };
    let word = |b: &[u8], s: usize| u32::from_le_bytes([b[SLOT_WORDS + 4 * s], b[SLOT_WORDS + 4 * s + 1], b[SLOT_WORDS + 4 * s + 2], b[SLOT_WORDS + 4 * s + 3]]);
    m.before = word(&block, slot);
    m.after = m.before;
    m.other = word(&block, 1 - slot);
    if &block[0..4] != b"DEVI" || u16::from_le_bytes([block[4], block[5]]) != 3 {
        m.result = BAD_FORMAT;
        return m;
    }
    let flags = [block[SLOT_WORDS + 1], block[SLOT_WORDS + 5]];
    if flags.iter().any(|f| f & !known() != 0) {
        m.result = UNKNOWN_FLAGS;
        return m;
    }
    if flags[slot] & FLAG_ACTIVE == 0 || flags[1 - slot] & FLAG_ACTIVE != 0 {
        m.result = NOT_ACTIVE;
        return m;
    }
    // The other slot stays a spare (owner, 2026-10-28: "if a fails 7 times it goes to b"). A switch leaves it de-activated, and ABL's fallback when this slot's retries run out is proven only onto a slot without that flag (BOOT.md, the A/B fallback test). So once it has booted successfully before, the flag is cleared here, on every boot of this slot, and the spare stays armed.
    let rearm = flags[1 - slot] & FLAG_SUCCESSFUL != 0 && flags[1 - slot] & FLAG_DEACTIVATED != 0;
    if flags[slot] & FLAG_SUCCESSFUL != 0 && !rearm {
        m.result = ALREADY;
        return m;
    }
    // Not marked yet, and this boot proves itself first: nothing written, the other slot left exactly as it is.
    if prove && flags[slot] & FLAG_SUCCESSFUL == 0 {
        m.result = UNPROVEN;
        return m;
    }
    let mut want = block.clone();
    want[SLOT_WORDS + 4 * slot + 1] |= FLAG_SUCCESSFUL;
    if rearm {
        want[SLOT_WORDS + 4 * (1 - slot) + 1] &= !FLAG_DEACTIVATED;
    }
    ufs.data_buffer_mut().copy_from_slice(&want);
    // Every record written here is on the medium before it is read back (the device's write cache flushed, SYNCHRONIZE CACHE; the owner, 2026-11-22).
    if ufs.write_block_lun(DEVINFO_LUN, DEVINFO_LBA) != 0 || ufs.last_response_status() != 0 || !ufs.sync_cache_lun(DEVINFO_LUN) {
        m.result = WRITE_FAILED;
        return m;
    }
    let Some(back) = read_devinfo(&ufs) else {
        m.result = VERIFY_FAILED;
        return m;
    };
    m.after = word(&back, slot);
    m.result = if back == want { MARKED } else { VERIFY_FAILED };
    m
}

/// Set one slot's word as ABL reads it (`diag slot word`, the A/B fallback test): retries left and flags, nothing else in devinfo touched. Refuses unknown flags; read back after writing. Development: what Android's boot control and ferros's marking do in steps, done in one.
pub fn set_word(slot: usize, retries: u8, flags: u8) -> u32 {
    crate::process::UFS.with(|| set_word_held(slot, retries, flags))
}
fn set_word_held(slot: usize, retries: u8, flags: u8) -> u32 {
    if slot > 1 || flags & !known() != 0 {
        return BAD_FORMAT;
    }
    let ufs = UfsController::new(UFS_BASE);
    let Some(block) = read_devinfo(&ufs) else { return READ_FAILED };
    if &block[0..4] != b"DEVI" || u16::from_le_bytes([block[4], block[5]]) != 3 {
        return BAD_FORMAT;
    }
    let mut want = block.clone();
    want[SLOT_WORDS + 4 * slot] = retries;
    want[SLOT_WORDS + 4 * slot + 1] = flags;
    ufs.data_buffer_mut().copy_from_slice(&want);
    if ufs.write_block_lun(DEVINFO_LUN, DEVINFO_LBA) != 0 || ufs.last_response_status() != 0 || !ufs.sync_cache_lun(DEVINFO_LUN) {
        return WRITE_FAILED;
    }
    if !matches!(read_devinfo(&ufs), Some(back) if back == want) {
        return VERIFY_FAILED;
    }
    MARKED
}

/// devinfo's second block (LBA 7): the bootloader's key-value records ("DIUS"/"DIFR" entries: avb_veritymode, avb.managed_verity_mode, avb_verify_error_parts, the boot-time table).
const DEVINFO_KV_LBA: u32 = 7;
/// Set when the block on the device is not the one the host read (its BLAKE3 differs): nothing written.
pub const CHANGED: u32 = 0x24;

/// Put devinfo's key-value block back to `want` (the 8a, 2026-11-18: Android's failed disk check left `avb.managed_verity_mode` there, the bootloader's EIO record behind the red "corrupt" screen; the owner's go to restore the morning's copy).
/// A compare and swap: the block is written only while it still hashes to `now` (what the host read), and both blocks must open with a record ("DIUS"), so a wrong LBA or a stray file never lands.
/// The first block (LBA 6: the slot words and the factory identity data) is never touched here.
pub fn set_kv_block(now: &[u8; 32], want: &[u8]) -> u32 {
    crate::process::UFS.with(|| set_kv_block_held(now, want))
}
fn set_kv_block_held(now: &[u8; 32], want: &[u8]) -> u32 {
    let ufs = UfsController::new(UFS_BASE);
    if want.len() != ufs.data_buffer().len() || &want[0..4] != b"DIUS" {
        return BAD_FORMAT;
    }
    let read = |ufs: &UfsController| -> Option<alloc::vec::Vec<u8>> {
        for _ in 0..4 {
            if ufs.read_block_lun(DEVINFO_LUN, DEVINFO_KV_LBA) == 0 && ufs.last_response_status() == 0 {
                return Some(ufs.data_buffer().to_vec());
            }
        }
        None
    };
    let Some(block) = read(&ufs) else { return READ_FAILED };
    if &block[0..4] != b"DIUS" {
        return BAD_FORMAT;
    }
    if blake3::hash(&block).as_bytes() != now {
        return CHANGED;
    }
    ufs.data_buffer_mut().copy_from_slice(want);
    // Where writes are ruled to one named block (komodo: the slot words' block, main.rs), this write names its own block for its length and puts the name back; the storage lock is held throughout.
    // Measured on komodo, 2026-12-22: without it the driver refused the write (G#30) and the bootloader's EIO record stayed.
    let named = ferros_hal::ufs::WRITE_BLOCK.swap(1 << 63 | (DEVINFO_LUN as u64) << 32 | DEVINFO_KV_LBA as u64, core::sync::atomic::Ordering::Relaxed);
    let wrote = ufs.write_block_lun(DEVINFO_LUN, DEVINFO_KV_LBA) == 0 && ufs.last_response_status() == 0 && ufs.sync_cache_lun(DEVINFO_LUN);
    ferros_hal::ufs::WRITE_BLOCK.store(named, core::sync::atomic::Ordering::Relaxed);
    if !wrote {
        return WRITE_FAILED;
    }
    if !matches!(read(&ufs), Some(back) if back == want) {
        return VERIFY_FAILED;
    }
    MARKED
}

/// Both slots' words as they are now (retries | flags << 8), for `diag slot`.
pub fn words() -> Option<[u32; 2]> {
    crate::process::UFS.with(words_held)
}
fn words_held() -> Option<[u32; 2]> {
    let ufs = UfsController::new(UFS_BASE);
    let b = read_devinfo(&ufs)?;
    Some([b[SLOT_WORDS] as u32 | (b[SLOT_WORDS + 1] as u32) << 8, b[SLOT_WORDS + 4] as u32 | (b[SLOT_WORDS + 5] as u32) << 8])
}

/// Whether this session tried to change which slot the bootloader boots next (`set_active`, `switch_for_update`), whatever came of it: from then on a restart goes thru the bootloader, never from the kernel's kept copy of this slot's image (restart.rs `refusal`).
pub static SWITCHED: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Make `slot` (0 = a, 1 = b) the one ABL boots next: its active flag set with 3 retries (what `fastboot --set-active` writes), the other slot's active flag cleared, everything else byte for byte; verified by reading back. The gate's Android choice (ready.rs) uses it for slot a before a reset. Returns a result code as `mark_booted_slot` does.
pub fn set_active(slot: usize) -> u32 {
    SWITCHED.store(true, core::sync::atomic::Ordering::Release);
    crate::process::UFS.with(|| set_active_held(slot))
}
fn set_active_held(slot: usize) -> u32 {
    if slot > 1 {
        return BAD_FORMAT;
    }
    let ufs = UfsController::new(UFS_BASE);
    let Some(block) = read_devinfo(&ufs) else { return READ_FAILED };
    if &block[0..4] != b"DEVI" || u16::from_le_bytes([block[4], block[5]]) != 3 {
        return BAD_FORMAT;
    }
    let flags = [block[SLOT_WORDS + 1], block[SLOT_WORDS + 5]];
    if flags.iter().any(|f| f & !known() != 0) {
        return UNKNOWN_FLAGS;
    }
    // Exactly what `fastboot --set-active` leaves (measured 2026-10-17 from Android after a switch to a: a = retries 2/3, flags G#06; b = flags G#0A): the new slot gets 3 retries, the active bit, and bit 3 CLEARED; the old slot loses the active bit and GAINS bit 3. Bit 3 marks the de-activated slot; ABL would not boot a slot still carrying it (our first write left it on a: ABL moved active back to b without even trying a).
    let mut want = block.clone();
    want[SLOT_WORDS + 4 * slot] = 3;
    want[SLOT_WORDS + 4 * slot + 1] = (want[SLOT_WORDS + 4 * slot + 1] | FLAG_ACTIVE) & !FLAG_DEACTIVATED;
    want[SLOT_WORDS + 4 * (1 - slot) + 1] = (want[SLOT_WORDS + 4 * (1 - slot) + 1] & !FLAG_ACTIVE) | FLAG_DEACTIVATED;
    ufs.data_buffer_mut().copy_from_slice(&want);
    if ufs.write_block_lun(DEVINFO_LUN, DEVINFO_LBA) != 0 || ufs.last_response_status() != 0 || !ufs.sync_cache_lun(DEVINFO_LUN) {
        return WRITE_FAILED;
    }
    if !matches!(read_devinfo(&ufs), Some(back) if back == want) {
        return VERIFY_FAILED;
    }
    // The part devinfo alone cannot do (measured 2026-10-17, bootloader log): the ROM boots the bootloader chain from the Boot LU named by the UFS attribute bBootLunEn (1 = A, 2 = B), and the bootloader boots the Android slot of that letter — its log prints "boot slot: b" before it reads devinfo, and then writes the active flag back onto that slot ("AB Decision: active slot boot ok"). Three devinfo-only writes were undone that way. So the hand-off switches the Boot LU as well, as `fastboot --set-active` does.
    let lun_en = slot as u32 + 1;
    if ufs.read_attribute(0x00, 0) != Some(lun_en) && (!ufs.write_attribute(0x00, 0, lun_en) || ufs.read_attribute(0x00, 0) != Some(lun_en)) {
        return BOOTLUN_FAILED;
    }
    MARKED
}

/// Whether an update may switch away from `running` now: its word active and successful (this boot marked, so the fallback ABL takes is onto a slot that booted), the other slot not active. Ok(()) or why not, in words.
pub fn update_ready(running: usize) -> Result<(), &'static str> {
    let w = words().ok_or("devinfo unreadable")?;
    let (mine, other) = ((w[running] >> 8) as u8, (w[1 - running] >> 8) as u8);
    if mine & !known() != 0 || other & !known() != 0 {
        return Err("devinfo carries a slot flag this kernel does not know");
    }
    if mine & FLAG_ACTIVE == 0 || other & FLAG_ACTIVE != 0 {
        return Err("devinfo does not name the running slot active and the other not");
    }
    if mine & FLAG_SUCCESSFUL == 0 {
        return Err("the running slot is not marked successful yet (this boot has not proven itself and marked it): an update waits for that, since the other slot is the only one known to boot and an update would write over it");
    }
    Ok(())
}

/// Make `slot` (0 a, 1 b), just written by the A/B updater (update.rs), the one ABL boots next, with the old slot left as the fallback ABL takes when the new one does not boot.
/// What `set_active` writes, but for two bits, each because of the A/B fallback test (BOOT.md, 2026-10-28: ABL tried a slot with retries left and not successful until its retries ran out, then booted the other slot, which was successful and not de-activated):
/// - the new slot's successful flag is cleared (and its unbootable flag): a slot marked successful is never counted down, so a bad image there would never fall back;
/// - the old slot is not marked de-activated (bit 3): ABL refuses a slot carrying it (measured 2026-10-17 and 2026-10-23), and the fallback is proven only onto a slot without it; its successful flag and retries stay as they are.
/// The new slot gets 3 retries and the active flag, the old slot loses the active flag; then the UFS boot LU (bBootLunEn) is switched as `set_active` does, without which ABL boots the old letter and writes devinfo back. Everything else in the block byte for byte, read back. A result code as `set_active`'s.
pub fn switch_for_update(slot: usize) -> u32 {
    SWITCHED.store(true, core::sync::atomic::Ordering::Release);
    crate::process::UFS.with(|| switch_for_update_held(slot))
}
fn switch_for_update_held(slot: usize) -> u32 {
    if slot > 1 {
        return BAD_FORMAT;
    }
    let ufs = UfsController::new(UFS_BASE);
    let Some(block) = read_devinfo(&ufs) else { return READ_FAILED };
    if &block[0..4] != b"DEVI" || u16::from_le_bytes([block[4], block[5]]) != 3 {
        return BAD_FORMAT;
    }
    let flags = [block[SLOT_WORDS + 1], block[SLOT_WORDS + 5]];
    if flags.iter().any(|f| f & !known() != 0) {
        return UNKNOWN_FLAGS;
    }
    let mut want = block.clone();
    want[SLOT_WORDS + 4 * slot] = UPDATE_RETRIES;
    want[SLOT_WORDS + 4 * slot + 1] = FLAG_ACTIVE;
    want[SLOT_WORDS + 4 * (1 - slot) + 1] &= !(FLAG_ACTIVE | FLAG_DEACTIVATED);
    ufs.data_buffer_mut().copy_from_slice(&want);
    if ufs.write_block_lun(DEVINFO_LUN, DEVINFO_LBA) != 0 || ufs.last_response_status() != 0 || !ufs.sync_cache_lun(DEVINFO_LUN) {
        return WRITE_FAILED;
    }
    if !matches!(read_devinfo(&ufs), Some(back) if back == want) {
        return VERIFY_FAILED;
    }
    let lun_en = slot as u32 + 1;
    if ufs.read_attribute(0x00, 0) != Some(lun_en) && (!ufs.write_attribute(0x00, 0, lun_en) || ufs.read_attribute(0x00, 0) != Some(lun_en)) {
        return BOOTLUN_FAILED;
    }
    MARKED
}

/// misc's bootloader message (ferros_hal::bcb: AOSP bootloader_message.h, at the partition's start): `command`, 32 bytes at 0 ("boot-recovery" makes the bootloader start recovery at every boot until recovery clears it), `status` 32 at 32, `recovery`, the arguments, 768 at 64.
use ferros_hal::bcb::{COMMAND as BCB_COMMAND, RECOVERY as BCB_RECOVERY};
/// No partition named `misc` was found.
pub const NO_MISC: u32 = 0x25;

/// misc's first block, which holds the whole bootloader message. Under the UFS lock (the caller's).
fn misc_read(ufs: &UfsController, p: crate::partfs::Part) -> Option<alloc::vec::Vec<u8>> {
    // A LUN's first command after power-on can report UNIT ATTENTION; it succeeds on retry.
    for _ in 0..4 {
        if ufs.read_block_lun(p.lun, p.first as u32) == 0 && ufs.last_response_status() == 0 {
            return Some(ufs.data_buffer().to_vec());
        }
    }
    None
}

/// Android's recovery request in misc as it stands (docs/BOOT.md "Recovery requests from Android"): what it asks (ferros_hal::bcb `ASK_*`) and its arguments as text, for the flash log; or why misc could not be read (NO_MISC, READ_FAILED). Read only.
pub fn misc_request() -> Result<(u8, alloc::vec::Vec<u8>), u32> {
    let Some(p) = crate::partfs::find("misc") else { return Err(NO_MISC) };
    crate::process::UFS.with(|| {
        let ufs = UfsController::new(UFS_BASE);
        let block = misc_read(&ufs, p).ok_or(READ_FAILED)?;
        Ok((ferros_hal::bcb::ask(&block), ferros_hal::bcb::args(&block).to_vec()))
    })
}

/// The first words of misc's vendor area as one line for the flash log, read only (owner, 2026-12-10, on the white Google logo the bootloader shows before ferros: whether it has a dark one to choose comes before any write).
/// Offset A#2048 of misc held the ASCII text `theme-dark` when Android last ran on husky (docs/UFS.md, 2026-08-16); the lead, unverified, is that Android's misc_writer sets it and the bootloader's splash follows it.
/// The A#32 bytes are in the block `misc_read` already reads at every boot, so nothing new is asked of the flash.
pub fn misc_vendor_line() -> alloc::string::String {
    let Some(p) = crate::partfs::find("misc") else { return alloc::string::String::from("misc vendor area: no misc partition") };
    crate::process::UFS.with(|| {
        let ufs = UfsController::new(UFS_BASE);
        let Some(block) = misc_read(&ufs, p) else { return alloc::string::String::from("misc vendor area: misc not read") };
        let v = &block[2048..2048 + 32];
        let text: alloc::string::String = v.iter().map(|&c| if (0x20..0x7F).contains(&c) { c as char } else { '.' }).collect();
        let mut hex = alloc::string::String::new();
        for b in v {
            let _ = core::fmt::Write::write_fmt(&mut hex, format_args!("{b:02X}"));
        }
        alloc::format!("misc vendor area, offset A#2048, A#32 bytes, read only: G#{hex} \"{text}\" (`theme-dark` here is the lead for the bootloader's dark splash)")
    })
}

/// Clear Android's recovery request in misc: the bootloader message's command and its arguments, nothing else in the partition (owner, 2026-11-02: a "no" to a recovery request clears the command and arguments; 2026-11-22: only the person's own "no" on ferros's screen, never a launch of Android on the way past it; docs/BOOT.md "Recovery requests from Android").
/// Without it a recovery request Android left (a `reboot recovery`, RescueParty, a factory reset) makes every boot a recovery boot, which the hv's gate refuses without RECOVERY_ONCE: Android unreachable, every start bounced to ferros (the 8a, 2026-11-21).
/// MARKED when cleared (read back), ALREADY when there was nothing to clear, else why not (READ_FAILED, WRITE_FAILED, VERIFY_FAILED, NO_MISC).
pub fn misc_clear_recovery() -> u32 {
    let Some(p) = crate::partfs::find("misc") else { return NO_MISC };
    crate::process::UFS.with(|| {
        let ufs = UfsController::new(UFS_BASE);
        let Some(block) = misc_read(&ufs, p) else { return READ_FAILED };
        if block[BCB_COMMAND].iter().all(|&b| b == 0) && block[BCB_RECOVERY].iter().all(|&b| b == 0) {
            return ALREADY;
        }
        let mut want = block.clone();
        want[BCB_COMMAND].fill(0);
        want[BCB_RECOVERY].fill(0);
        ufs.data_buffer_mut().copy_from_slice(&want);
        if ufs.write_block_lun(p.lun, p.first as u32) != 0 || ufs.last_response_status() != 0 || !ufs.sync_cache_lun(p.lun) {
            return WRITE_FAILED;
        }
        if !matches!(misc_read(&ufs, p), Some(back) if back == want) {
            return VERIFY_FAILED;
        }
        MARKED
    })
}

/// Write a recovery request into misc: the command "boot-recovery" and `args` as the arguments, nothing else in the partition touched (`diag recovery test`, development builds: a harmless request for testing the question on a device). MARKED when written and read back, else why not.
#[cfg(not(ferros_production))]
pub fn misc_write_request(args: &[u8]) -> u32 {
    let Some(p) = crate::partfs::find("misc") else { return NO_MISC };
    crate::process::UFS.with(|| {
        let ufs = UfsController::new(UFS_BASE);
        let Some(block) = misc_read(&ufs, p) else { return READ_FAILED };
        let mut want = block.clone();
        want[BCB_COMMAND].fill(0);
        want[BCB_COMMAND][..13].copy_from_slice(b"boot-recovery");
        want[BCB_RECOVERY].fill(0);
        // The caller's text, the harmless test's own: it must leave the field's last byte as its NUL.
        want[BCB_RECOVERY][..args.len()].copy_from_slice(args);
        ufs.data_buffer_mut().copy_from_slice(&want);
        if ufs.write_block_lun(p.lun, p.first as u32) != 0 || ufs.last_response_status() != 0 || !ufs.sync_cache_lun(p.lun) {
            return WRITE_FAILED;
        }
        if !matches!(misc_read(&ufs, p), Some(back) if back == want) {
            return VERIFY_FAILED;
        }
        MARKED
    })
}
