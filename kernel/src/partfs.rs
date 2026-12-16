//! Files on Android's partitions, read-only: GPT lookup by partition name on any UFS LU, and an ext4 (ferros_ext4) or f2fs (ferros_f2fs) mount of it.
//!
//! The modem needs this (docs/oracle/MODEM-BOOT-RECON.md): its firmware is `images/default/modem.bin` in the `modem_a` partition (ext4) and its per-unit NV images are `nv_normal.bin` / `nv_protected.bin` in `efs` and `replay_region.bin` in `modem_userdata` (both f2fs).
//! An ext4 file's blocks go in UFS runs, up to 1 MiB a command thru the vault's run bounce (`process::ufs_read_run`, since 2026-11-11); the GPT and LP lookups and the f2fs reader still read a block a command thru the HAL's one-block buffer.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use ferros_hal::ufs::UfsController;

const UFS_BASE: usize = 0x1320_0000;

/// No UFS link this boot (main.rs sets it where the bring-up is skipped or fails): nothing on storage can be read, and a command to a controller with no link does not come back.
/// Measured on komodo, 2026-12-16: the service loop's first pass stopped inside `find` holding the UFS lock with its interrupts masked (the stall line named partfs.rs line 23), nothing petted the watchdogs, and the chip reset 76 s in.
pub static NO_LINK: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// A partition: the LU it lives on and its first and last LBA (4 KiB blocks).
#[derive(Clone, Copy, Debug)]
pub struct Part {
    pub lun: u8,
    pub first: u64,
    pub last: u64,
}

/// Find a partition by GPT name on LUs 0-7. Its reads hold the UFS lock (process.rs `UFS`), as every UFS command must while processes use the vault: they read the controller's one data block between commands.
/// With no link (`NO_LINK`) there is no partition to find.
pub fn find(name: &str) -> Option<Part> {
    if NO_LINK.load(core::sync::atomic::Ordering::Relaxed) {
        return None;
    }
    crate::process::UFS.with(|| find_locked(name))
}

fn find_locked(name: &str) -> Option<Part> {
    let mut found = None;
    walk(|n, part| {
        if n == name {
            found = Some(part);
        }
        found.is_some()
    });
    found
}

/// Every partition's name on LUs 0-7 with its LU, as one line: what a board's flash holds, for a bring-up's log.
pub fn names_line() -> String {
    if NO_LINK.load(core::sync::atomic::Ordering::Relaxed) {
        return String::from("partitions: no UFS link");
    }
    let mut s = String::from("partitions (name@LU):");
    crate::process::UFS.with(|| {
        walk(|n, part| {
            s.push(' ');
            s.push_str(n);
            s.push('@');
            s.push((b'0' + part.lun) as char);
            false
        })
    });
    s
}

/// Every GPT entry on LUs 0-7 handed to `each` with its name, until `each` answers true. The caller holds the UFS lock.
fn walk(mut each: impl FnMut(&str, Part) -> bool) {
    let ufs = UfsController::new(UFS_BASE);
    for lun in 0..8u8 {
        if ufs.read_block_lun(lun, 1) != 0 || ufs.last_response_status() != 0 {
            continue;
        }
        let h = *ufs.data_buffer();
        if &h[0..8] != b"EFI PART" {
            continue;
        }
        let entry_lba = u64::from_le_bytes(h[0x48..0x50].try_into().unwrap());
        let count = u32::from_le_bytes(h[0x50..0x54].try_into().unwrap()).min(256) as usize;
        let esize = u32::from_le_bytes(h[0x54..0x58].try_into().unwrap()) as usize;
        if esize < 128 || esize > 4096 {
            continue;
        }
        let per_block = 4096 / esize;
        let mut i = 0usize;
        while i < count {
            if ufs.read_block_lun(lun, (entry_lba as usize + i / per_block) as u32) != 0 {
                break;
            }
            let blk = *ufs.data_buffer();
            for e in 0..per_block {
                if i >= count {
                    break;
                }
                let ent = &blk[e * esize..(e + 1) * esize];
                i += 1;
                if ent[..16].iter().all(|&b| b == 0) {
                    continue;
                }
                let n: String = ent[56..128].chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).filter_map(|c| char::from_u32(c as u32)).collect();
                if each(&n, Part { lun, first: u64::from_le_bytes(ent[32..40].try_into().unwrap()), last: u64::from_le_bytes(ent[40..48].try_into().unwrap()) }) {
                    return;
                }
            }
        }
    }
}

/// The slot whose Android firmware the drivers read, `modem_<s>` and `vendor_<s>` (service.rs grants): the one whose `vendor` super's metadata lists. The installer's base flash writes the slot the device runs at install (it never switches slots) and `fastboot update` leaves only that slot's logical partitions in super, so that is where the base build's firmware is; an A/B update of ferros later boots the other slot, and the firmware stays where it was put (docs/FLASHER.md "Which slot's vendor"). When both slots list one (a development device Android still updates), or neither reads, the board's development slot: akita b, husky a, as the grants were fixed before 2026-12-04.
/// Found once, at the first spawn that needs it, and kept: 1 a, 2 b.
pub fn firmware_slot() -> u8 {
    use core::sync::atomic::{AtomicU8, Ordering};
    static SLOT: AtomicU8 = AtomicU8::new(0);
    match SLOT.load(Ordering::Acquire) {
        1 => return b'a',
        2 => return b'b',
        _ => {}
    }
    // A slot's vendor counts when super lists it with blocks of its own: `fastboot update` names the other slot's partitions too and leaves them empty, and an empty one read as ext4 is "Corrupt" (the Pro after its factory flash onto slot b, 2026-12-10: the board's default a was taken, and the GPU and WiFi found no firmware).
    // komodo: its storage is not brought up yet (main.rs), and a read of super with no link did not come back (probe 173 reached, probe 174 not, 2026-12-15): neither slot is read there.
    let (a, b) = if crate::board::komodo() { (false, false) } else { (logical_extents("vendor_a").is_ok_and(|e| !e.is_empty()), logical_extents("vendor_b").is_ok_and(|e| !e.is_empty())) };
    let s = match (a, b) {
        (true, false) => b'a',
        (false, true) => b'b',
        // Both hold one (a development device whose Android was flashed on each slot in turn): the slot this boot came from, where the gate's Android runs; not known (a reload), or neither reads, the board's.
        (true, true) if crate::slot::booted().is_some() => b'a' + crate::slot::booted().unwrap_or(0),
        _ if crate::board::akita() => b'b',
        _ => b'a',
    };
    crate::flashlog::line(&alloc::format!("firmware slot: {} (vendor_a in super {a}, vendor_b {b}): the modem and vendor partitions the drivers read", s as char));
    SLOT.store(if s == b'a' { 1 } else { 2 }, Ordering::Release);
    s
}

/// The extents of a logical partition inside `super` (Android's dynamic partitions, liblp metadata_format.h), read-only: the geometry at byte 4096 (magic "gDla"), slot 0's metadata header at byte 12288 (magic "0PLA": tables descriptors at 80 partitions, 92 extents, each {offset, count, entry size}, the tables after the header), the partition entry by name (name[36], attributes, first extent, extent count, group), and its extents (u64 sectors, u32 type, u64 first sector, u32 source; 512-byte sectors). Each extent must be linear, on `super` itself, 4 KiB aligned; anything else is refused, not guessed at. The metadata's checksums are not checked: it is read only to find an ext4 filesystem that checks itself.
pub fn logical_extents(name: &str) -> Result<Vec<Part>, String> {
    crate::process::UFS.with(|| logical_extents_locked(name))
}

fn logical_extents_locked(name: &str) -> Result<Vec<Part>, String> {
    let sup = find("super").ok_or_else(|| String::from("partition super not found"))?;
    let ufs = UfsController::new(UFS_BASE);
    let block = |lba: u64| -> Result<[u8; 4096], String> {
        // The metadata names blocks inside super: outside it is malformed metadata, not a read to make.
        if lba > sup.last - sup.first || ufs.read_block_lun(sup.lun, (sup.first + lba) as u32) != 0 || ufs.last_response_status() != 0 {
            return Err(alloc::format!("super: read of block {lba} failed"));
        }
        Ok(*ufs.data_buffer())
    };
    let u32at = |b: &[u8], o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
    let u64at = |b: &[u8], o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap());
    let geo = block(1)?;
    if u32at(&geo, 0) != 0x616C_4467 {
        return Err(String::from("super: no LP geometry"));
    }
    // The metadata copy of the name's slot (liblp: slot s at 12 KiB + s × metadata_max_size, geometry +40): a `_b` name is in slot 1's, where its extents are listed (akita runs Android from slot b; its vendor_b was "not in super's metadata" read from slot 0's, 2026-11-09).
    let slot = name.ends_with("_b") as u64;
    let first = 3 + slot * (u32at(&geo, 40) as u64 / 4096);
    let hdr = block(first)?;
    if u32at(&hdr, 0) != 0x414C_5030 {
        return Err(String::from("super: no LP metadata header"));
    }
    let (hsize, tsize) = (u32at(&hdr, 8) as usize, u32at(&hdr, 44) as usize);
    // The header and its tables, read whole: they are a few KiB (metadata_max_size bounds them; 64 KiB here).
    if hsize + tsize > 1 << 16 {
        return Err(alloc::format!("super: metadata of A#{} bytes", hsize + tsize));
    }
    let mut meta = Vec::with_capacity(hsize + tsize + 4096);
    for k in 0..(hsize + tsize).div_ceil(4096) as u64 {
        meta.extend_from_slice(&block(first + k)?);
    }
    let table = |d: usize| (hsize + u32at(&meta, d) as usize, u32at(&meta, d + 4) as usize, u32at(&meta, d + 8) as usize);
    let (poff, pcount, psize) = table(80);
    let (eoff, ecount, esize) = table(92);
    if psize < 52 || esize < 24 || poff + pcount * psize > meta.len() || eoff + ecount * esize > meta.len() {
        return Err(String::from("super: LP tables outside the metadata"));
    }
    for p in 0..pcount {
        let e = &meta[poff + p * psize..poff + (p + 1) * psize];
        let n = &e[..36];
        let n = &n[..n.iter().position(|&c| c == 0).unwrap_or(36)];
        if n != name.as_bytes() {
            continue;
        }
        let (first, count) = (u32at(e, 40) as usize, u32at(e, 44) as usize);
        if first + count > ecount {
            return Err(alloc::format!("{name}: extents {first}..{} outside the table", first + count));
        }
        let mut out = Vec::new();
        for k in first..first + count {
        let x = &meta[eoff + k * esize..eoff + (k + 1) * esize];
        let (sectors, ty, start, source) = (u64at(x, 0), u32at(x, 8), u64at(x, 12), u32at(x, 20));
        if ty != 0 || source != 0 || start % 8 != 0 || sectors % 8 != 0 || sectors == 0 {
            return Err(alloc::format!("{name}: extent type {ty} source {source} start {start} sectors {sectors} not a 4 KiB-aligned linear extent on super"));
        }
        let (first_lba, last_lba) = (sup.first + start / 8, sup.first + start / 8 + sectors / 8 - 1);
        if last_lba > sup.last {
            return Err(alloc::format!("{name}: extent runs past super"));
        }
        out.push(Part { lun: sup.lun, first: first_lba, last: last_lba });
        }
        return Ok(out);
    }
    Err(alloc::format!("{name}: not in super's metadata"))
}

/// A logical partition laid out as one extent, as a plain `Part` (vendor_a on this build).
pub fn find_logical(name: &str) -> Result<Part, String> {
    let x = logical_extents(name)?;
    match x.as_slice() {
        [p] => Ok(*p),
        _ => Err(alloc::format!("{name}: A#{} extents (one handled here)", x.len())),
    }
}

/// `diag "part vermagic <logical>"`: the first `vermagic=` string in a logical partition's raw blocks, across all its extents — the kernel the modules in it were built for (every .ko carries one). Read-only; no filesystem is mounted, so a partition laid out in many extents (vendor_dlkm_a is) needs no extent-aware mount.
pub fn vermagic(rep: &mut Vec<u8>, name: &str) {
    crate::process::UFS.with(|| vermagic_locked(rep, name))
}

fn vermagic_locked(rep: &mut Vec<u8>, name: &str) {
    let run = || -> Result<String, String> {
        let parts = logical_extents(name)?;
        let ufs = UfsController::new(UFS_BASE);
        let (mut blocks, mut carry) = (0u64, Vec::new());
        for p in parts.iter() {
            for lba in p.first..=p.last {
                if ufs.read_block_lun(p.lun, lba as u32) != 0 || ufs.last_response_status() != 0 {
                    return Err(alloc::format!("read of LBA {lba} failed"));
                }
                blocks += 1;
                // The last 64 bytes of the previous block ride along, so a string split across two blocks is still found.
                let mut buf = core::mem::take(&mut carry);
                buf.extend_from_slice(ufs.data_buffer());
                if let Some(at) = buf.windows(9).position(|w| w == b"vermagic=") {
                    let end = buf[at..].iter().position(|&c| c == 0).map(|e| at + e).unwrap_or(buf.len());
                    return Ok(alloc::format!("{name}: A#{} extents, found after A#{blocks} blocks: {}\n", parts.len(), String::from_utf8_lossy(&buf[at..end])));
                }
                carry = buf[buf.len() - 64..].to_vec();
            }
        }
        Err(alloc::format!("no vermagic in A#{blocks} blocks over A#{} extents", parts.len()))
    };
    let s = run().unwrap_or_else(|e| alloc::format!("{name}: {e}\n"));
    rep.extend_from_slice(s.as_bytes());
}

/// An ext4 mount of a partition already found (a logical one from `find_logical`, say).
/// An ext4 filesystem over a logical partition's extents, in order (`logical_extents`).
pub fn mount_extents(name: &str, parts: Vec<Part>) -> Result<Mount, String> {
    let mut scratch = vec![0u8; 4096];
    let fs = ferros_ext4::Fs::mount(PartDisk::extents(parts), &mut scratch).map_err(|e| alloc::format!("{name}: {e:?}"))?;
    if fs.block_size != 4096 {
        return Err(alloc::format!("{name}: block size {} (only 4 KiB handled)", fs.block_size));
    }
    Ok(Mount { fs, scratch, block: vec![0u8; 4096] })
}

pub fn mount_part(name: &str, part: Part) -> Result<Mount, String> {
    let mut scratch = vec![0u8; 4096];
    let fs = ferros_ext4::Fs::mount(PartDisk::new(part), &mut scratch).map_err(|e| alloc::format!("{name}: {e:?}"))?;
    if fs.block_size != 4096 {
        return Err(alloc::format!("{name}: block size {} (only 4 KiB handled)", fs.block_size));
    }
    Ok(Mount { fs, scratch, block: vec![0u8; 4096] })
}

/// A partition as a disk: filesystem block n is the n-th 4 KiB block across its extents, in order (one for a GPT partition; a logical partition in super may have several: akita's vendor_b has nine, 2026-11-09).
pub struct PartDisk {
    ufs: UfsController,
    parts: Vec<Part>,
}

impl PartDisk {
    pub fn new(part: Part) -> Self {
        PartDisk { ufs: UfsController::new(UFS_BASE), parts: vec![part] }
    }
    pub fn extents(parts: Vec<Part>) -> Self {
        PartDisk { ufs: UfsController::new(UFS_BASE), parts }
    }
    /// Block n's LU and LBA, or None past the last extent (the filesystem's numbers are read from the disk itself: past the end is corrupt metadata).
    fn lba(&self, n: u64) -> Option<(u8, u64)> {
        self.lba_run(n).map(|(lun, lba, _)| (lun, lba))
    }
    /// Block n's LU and LBA and how many blocks from it lie on in the same extent, or None past the last extent. An extent must end within READ(10)'s 32-bit LBA (one past it would wrap to other blocks), as each block's LBA had to before runs; a 4 KiB-block UFS under 16 TiB never comes near.
    fn lba_run(&self, mut n: u64) -> Option<(u8, u64, u64)> {
        for p in &self.parts {
            let len = p.last - p.first + 1;
            if n < len {
                return Some((p.lun, p.first + n, len - n)).filter(|_| p.last <= u32::MAX as u64);
            }
            n -= len;
        }
        None
    }
}

impl ferros_ext4::Disk for PartDisk {
    /// The blocks in UFS runs (`process::ufs_read_run`, up to 1 MiB a command), split only where an extent of the partition ends; a tail shorter than a block thru the one-block buffer. A command a block, as this was until 2026-11-11, held a 98 MB read to about 33 MB/s.
    fn read_blocks(&mut self, block: u64, buf: &mut [u8]) -> Result<(), ferros_ext4::Error> {
        let whole = buf.len() >> 12;
        let mut k = 0usize;
        while k < whole {
            let Some((lun, lba, left)) = self.lba_run(block + k as u64) else { return Err(ferros_ext4::Error::Corrupt) };
            let m = ((whole - k) as u64).min(left).min(ferros_hal::ufs::RUN_MAX as u64) as usize;
            let chunk = &mut buf[k << 12..(k + m) << 12];
            // Under the UFS lock, as the vault's commands are: the modem service reads files here while processes use the vault.
            if !crate::process::UFS.with(|| crate::process::ufs_read_run(lun, lba as u32, chunk)) {
                return Err(ferros_ext4::Error::Io);
            }
            k += m;
        }
        if buf.len() & 4095 != 0 {
            let Some((lun, lba)) = self.lba(block + whole as u64) else { return Err(ferros_ext4::Error::Corrupt) };
            let ufs = &mut self.ufs;
            let tail = &mut buf[whole << 12..];
            let n = tail.len();
            let ok = crate::process::UFS.with(|| {
                let ok = ufs.read_block_lun(lun, lba as u32) == 0 && ufs.last_response_status() == 0;
                if ok {
                    tail.copy_from_slice(&ufs.data_buffer()[..n]);
                }
                ok
            });
            if !ok {
                return Err(ferros_ext4::Error::Io);
            }
        }
        Ok(())
    }
}

impl ferros_f2fs::Disk for PartDisk {
    fn read_block(&mut self, block: u64, buf: &mut [u8; ferros_f2fs::BLOCK]) -> Result<(), ferros_f2fs::Error> {
        let Some((lun, lba)) = self.lba(block) else { return Err(ferros_f2fs::Error::Corrupt) };
        // One UFS command under the UFS lock, as in the ext4 reader above.
        let ufs = &mut self.ufs;

        let ok = crate::process::UFS.with(|| {
            let ok = ufs.read_block_lun(lun, lba as u32) == 0 && ufs.last_response_status() == 0;
            if ok {
                buf.copy_from_slice(&ufs.data_buffer()[..ferros_f2fs::BLOCK]);
            }
            ok
        });
        if !ok {
            return Err(ferros_f2fs::Error::Io);
        }
        Ok(())
    }
}

/// An f2fs mount of a named partition.
pub fn mount_f2fs(name: &str) -> Result<ferros_f2fs::Fs<PartDisk>, String> {
    let part = find(name).ok_or_else(|| alloc::format!("partition {name} not found"))?;
    ferros_f2fs::Fs::mount(PartDisk::new(part)).map_err(|e| alloc::format!("{name}: {e:?}"))
}

/// A whole file from an f2fs partition.
pub fn read_f2fs(name: &str, path: &str) -> Result<Vec<u8>, String> {
    let mut fs = mount_f2fs(name)?;
    let ino = fs.open(path.as_bytes()).map_err(|e| alloc::format!("{name}{path}: {e:?}"))?;
    if !ino.is_file() || ino.size > 64 << 20 {
        return Err(alloc::format!("{name}{path}: not a file of a sane size"));
    }
    let mut v = vec![0u8; ino.size as usize];
    let n = fs.read_at(&ino, 0, &mut v).map_err(|e| alloc::format!("{name}{path}: {e:?}"))?;
    v.truncate(n);
    Ok(v)
}

/// An ext4 mount of a named partition, with its two working blocks.
pub struct Mount {
    pub fs: ferros_ext4::Fs<PartDisk>,
    pub scratch: Vec<u8>,
    pub block: Vec<u8>,
}

pub fn mount(name: &str) -> Result<Mount, String> {
    let part = find(name).ok_or_else(|| alloc::format!("partition {name} not found"))?;
    let mut scratch = vec![0u8; 4096];
    let fs = ferros_ext4::Fs::mount(PartDisk::new(part), &mut scratch).map_err(|e| alloc::format!("{name}: {e:?}"))?;
    if fs.block_size != 4096 {
        return Err(alloc::format!("{name}: block size {} (only 4 KiB handled)", fs.block_size));
    }
    Ok(Mount { fs, scratch, block: vec![0u8; 4096] })
}

impl Mount {
    pub fn open(&mut self, path: &str) -> Result<ferros_ext4::Inode, String> {
        self.fs.open(path.as_bytes(), &mut self.scratch, &mut self.block).map_err(|e| alloc::format!("{path}: {e:?}"))
    }
    /// Read `buf.len()` bytes from block-aligned `offset`.
    pub fn read(&mut self, ino: &ferros_ext4::Inode, offset: u64, buf: &mut [u8]) -> Result<usize, String> {
        self.fs.read(ino, offset, buf, &mut self.scratch).map_err(|e| alloc::format!("read: {e:?}"))
    }
}

/// A partition's AVB `vbmeta`, read-only (`diag part avb <name>`, BOOT.md "Locked-bootloader endgame"): behind the AVB footer in its last 64 bytes (a partition that carries its own, as `boot`, `vendor_boot`, `dtbo` do), or at its start (a `vbmeta_*` partition). What the owner's re-signed top-level `vbmeta` must copy, so it vouches for the build actually installed rather than a factory image's.
pub fn avb_vbmeta(name: &str) -> Result<Vec<u8>, String> {
    crate::process::UFS.with(|| avb_vbmeta_locked(name))
}

fn avb_vbmeta_locked(name: &str) -> Result<Vec<u8>, String> {
    let part = find(name).ok_or_else(|| alloc::format!("no partition {name}"))?;
    let ufs = UfsController::new(UFS_BASE);
    let read = |lba: u64| -> Result<[u8; 4096], String> {
        if lba > part.last || lba > u32::MAX as u64 || ufs.read_block_lun(part.lun, lba as u32) != 0 || ufs.last_response_status() != 0 {
            return Err(alloc::format!("read of LBA {lba} failed"));
        }
        Ok(*ufs.data_buffer())
    };
    let span = |off: u64, len: usize| -> Result<Vec<u8>, String> {
        let mut out = Vec::with_capacity(len);
        let mut at = off;
        while out.len() < len {
            let b = read(part.first + at / 4096)?;
            let s = (at % 4096) as usize;
            let n = (4096 - s).min(len - out.len());
            out.extend_from_slice(&b[s..s + n]);
            at += n as u64;
        }
        Ok(out)
    };
    let last = read(part.last)?;
    let f = &last[4096 - 64..];
    if &f[0..4] == b"AVBf" {
        let be = |at: usize| u64::from_be_bytes(f[at..at + 8].try_into().unwrap());
        let (off, size) = (be(20), be(28) as usize);
        if size > 1 << 16 {
            return Err(alloc::format!("footer's vbmeta is {size} bytes"));
        }
        return span(off, size);
    }
    let head = read(part.first)?;
    if &head[0..4] == b"AVB0" {
        // Header, then the two blocks it sizes (big-endian at 12 and 20).
        let be = |at: usize| u64::from_be_bytes(head[at..at + 8].try_into().unwrap()) as usize;
        let size = 256 + be(12) + be(20);
        if size > 1 << 16 {
            return Err(alloc::format!("vbmeta is {size} bytes"));
        }
        return span(0, size);
    }
    Err(alloc::format!("{name}: no AVB footer and no vbmeta at its start"))
}

// ---------------------------------------------------------------------------
// Read-only files for a process (process.rs `Object::Part`, granted by partition name from `PARTS`): what the modem driver reads off Android's partitions — its firmware image and UE-capability files (modem_a, ext4), its NV (efs, modem_userdata: f2fs), the handover signature (persist: f2fs), the carrier configs (vendor_a: ext4 in super). Never a write (owner, 2026-10-29).

/// The file last opened, kept so a long file read in chunks (the modem's 98 MB MAIN) is mounted and walked once: an ext4 file by its inode, an f2fs file whole (NV files are a few MB).
enum Open {
    Ext4(Mount, ferros_ext4::Inode),
    F2fs(Vec<u8>),
}
static mut PART_OPEN: Option<(&'static str, Vec<u8>, Open)> = None;

/// The largest chunk one read returns while reads go a block a command: 64 KiB keeps each call's hold on the UFS (the kernel lock until 2026-11-18) to a couple of milliseconds (a 1 MiB chunk held it ~30 ms, a stall for every other process while the modem driver read its 98 MB image).
const PART_CHUNK: usize = 1 << 16;
/// The largest chunk once reads go in runs (`process::ufs_runs_on`): 1 MiB, one UFS command (RUN_MAX blocks), about the lock hold 64 KiB a block a command had.
const PART_CHUNK_RUNS: usize = ferros_hal::ufs::RUN_MAX << 12;

/// One request on partition `part` (the caller holds the partition reader's lock, process.rs `PART`, and not the kernel lock since 2026-11-18): [1] + path → the file's size (u64 LE), or nothing when it is not there; [2] + offset (u64 LE) + path → the bytes from there, as many as `cap` and `PART_CHUNK` allow (fewer at the end, none past it). Paths are absolute in the partition's filesystem; `..` is refused.
pub fn part_call(part: &'static str, req: &[u8], cap: usize) -> Vec<u8> {
    let (op, off, path) = match req.first() {
        Some(1) => (1, 0u64, &req[1..]),
        Some(2) if req.len() >= 9 => (2, u64::from_le_bytes(req[1..9].try_into().unwrap()), &req[9..]),
        _ => return Vec::new(),
    };
    if path.first() != Some(&b'/') || path.windows(2).any(|w| w == b"..") {
        return Vec::new();
    }
    let cached = unsafe { (*(&raw const PART_OPEN)).as_ref().is_some_and(|(p, q, _)| *p == part && q.as_slice() == path) };
    if !cached {
        let Ok(name) = core::str::from_utf8(path) else { return Vec::new() };
        let opened = match part {
            "efs" | "persist" | "modem_userdata" => read_f2fs(part, name).map(Open::F2fs),
            // vendor_b too: akita runs Android from slot b, and its vendor partition (the Bluetooth patch, 2026-11-09) is there.
            "vendor_a" | "vendor_b" => logical_extents(part).and_then(|x| mount_extents(part, x)).and_then(|mut m| m.open(name).map(|i| Open::Ext4(m, i))),
            _ => mount(part).and_then(|mut m| m.open(name).map(|i| Open::Ext4(m, i))),
        };
        match opened {
            Ok(o) => unsafe { *(&raw mut PART_OPEN) = Some((part, path.to_vec(), o)) },
            // Said in the flash log (`diag log`): a driver sees only an empty answer (2026-11-09: akita's Bluetooth patch, "not on vendor_a" with no reason).
            Err(e) => {
                crate::flashlog::line(&alloc::format!("partfs: {part} {name}: {e:?}"));
                return Vec::new();
            }
        }
    }
    let Some((_, _, open)) = (unsafe { (*(&raw mut PART_OPEN)).as_mut() }) else { return Vec::new() };
    let size = match open {
        Open::Ext4(_, ino) => ino.size,
        Open::F2fs(v) => v.len() as u64,
    };
    if op == 1 {
        return size.to_le_bytes().to_vec();
    }
    if off >= size {
        return Vec::new();
    }
    let n = ((size - off) as usize).min(cap).min(if crate::process::ufs_runs_on() { PART_CHUNK_RUNS } else { PART_CHUNK });
    match open {
        Open::F2fs(v) => v[off as usize..off as usize + n].to_vec(),
        Open::Ext4(m, ino) => {
            // ext4 reads from a block boundary: from the block holding `off`, then the part asked for.
            let lead = (off % 4096) as usize;
            let mut buf = vec![0u8; lead + n];
            match m.read(ino, off - lead as u64, &mut buf) {
                Ok(got) if got > lead => buf[lead..got].to_vec(),
                _ => Vec::new(),
            }
        }
    }
}
