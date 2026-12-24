//! Google's factory image for a board's base build (docs/FLASHER.md "The agreed road": the base comes from Google), and what the installer reads out of it.
//! The file is fetched from Google's own URL into the tool's state (`<data>/ferros-flash/google/<its SHA-256>.zip`, never hosted by us), resumed when a download was cut, and checked against the SHA-256 Google publishes before anything is read out of it.
//! Its layout (akita-cp2a.260805.005, read 2026-12-04): one folder holding the bootloader bundle (`bootloader-*.img`), the radio bundle (`radio-*.img`), Google's flash scripts, and the image zip (`image-*.zip`, stored, so it is read in place: no copy of 3.9 GB) holding every partition image and `android-info.txt` (the bootloader and baseband versions the images require).
//! The firmware ingest (what tools/akita-aoc.sh did by script): vendor's ext4 read with ferros_ext4 (the kernel's own reader; Windows has no debugfs), `/firmware/aoc.bin` and the sensor registry's scripts in the order the AoC expects them, then the device's factory calibration out of its persist backup with ferros_f2fs (the kernel's own reader, as tools/f2fs-cat).

use crate::release::Base;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Where the tool keeps Google's files it fetched, under its own state.
pub fn cache_dir() -> PathBuf {
    crate::runlog::tool_dir().join("google")
}

/// The SHA-256 of a whole file, read in pieces; `progress` hears the bytes done so far.
pub fn sha256_file(path: &Path, progress: &mut dyn FnMut(u64)) -> Result<[u8; 32], String> {
    let mut f = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 22];
    let mut done = 0u64;
    loop {
        let n = f.read(&mut buf).map_err(|e| format!("{}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        done += n as u64;
        progress(done);
    }
    Ok(h.finalize().into())
}

/// What a fetch did, for the log.
#[derive(Clone, Debug, PartialEq)]
pub enum Fetched {
    /// Already on this computer, its SHA-256 checked again.
    Kept,
    /// Downloaded, `resumed_from` bytes of an earlier cut download kept.
    Downloaded { resumed_from: u64 },
}

/// Google's file for `base`, on this computer and checked: fetched from Google when it is not here (resuming a cut download), its size and SHA-256 checked before it is named. `progress(stage, done, total)`: stage 0 is the download, 1 the check.
pub fn fetch(base: &Base, dir: &Path, progress: &mut dyn FnMut(u8, u64, u64)) -> Result<(PathBuf, Fetched), String> {
    let name = hex(&base.sha256);
    let path = dir.join(format!("{name}.zip"));
    let part = dir.join(format!("{name}.zip.part"));
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if std::fs::metadata(&path).ok().map(|m| m.len()) == Some(base.size) {
        let got = sha256_file(&path, &mut |d| progress(1, d, base.size))?;
        if got == base.sha256 {
            return Ok((path, Fetched::Kept));
        }
        // A kept file that no longer checks (a disk fault, a hand's edit): fetched again.
        std::fs::remove_file(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    let mut have = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    // Checked because the cut download is a file on disk the tool did not just write: one longer than Google's file is no prefix of it.
    if have > base.size {
        std::fs::remove_file(&part).map_err(|e| format!("{}: {e}", part.display()))?;
        have = 0;
    }
    let resumed_from = have;
    if have < base.size {
        let mut req = ureq::get(&base.url);
        if have > 0 {
            req = req.set("Range", &format!("bytes={have}-"));
        }
        let r = req.call().map_err(|e| format!("{}: {e}", base.url))?;
        // A server that ignores the range sends the whole file from its start: begun again.
        if have > 0 && r.status() != 206 {
            have = 0;
        }
        let mut out = std::fs::OpenOptions::new().create(true).write(true).truncate(have == 0).open(&part).map_err(|e| format!("{}: {e}", part.display()))?;
        out.seek(SeekFrom::Start(have)).map_err(|e| e.to_string())?;
        let mut body = r.into_reader();
        let mut buf = vec![0u8; 1 << 20];
        loop {
            let n = body.read(&mut buf).map_err(|e| format!("downloading {}: {e} (A#{have} bytes kept; it resumes from there)", base.url))?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n]).map_err(|e| format!("{}: {e}", part.display()))?;
            have += n as u64;
            progress(0, have, base.size);
        }
        out.sync_all().map_err(|e| format!("{}: {e}", part.display()))?;
    }
    if have != base.size {
        return Err(format!("Google's file is A#{have} bytes, the release says A#{}", base.size));
    }
    let got = sha256_file(&part, &mut |d| progress(1, d, base.size))?;
    if got != base.sha256 {
        std::fs::remove_file(&part).map_err(|e| format!("{}: {e}", part.display()))?;
        return Err(format!("the file from {} is not the one Google publishes (SHA-256 {}, expected {})", base.url, hex(&got), name));
    }
    std::fs::rename(&part, &path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((path, Fetched::Downloaded { resumed_from }))
}

/// What the install leaves on this computer beyond Google's file: the device's calibration backup (install.rs `backup`: persist, efs, efs_backup, modem_userdata and devinfo) and the run logs, with room to spare.
/// Nothing of Google's file is unpacked to disk: its image zip is stored and read in place (`Factory::open`), each partition image read into memory as it goes on, and the cut download becomes the kept file by a rename in the same folder, so the disk holds the file once.
/// The rule: the need is what of Google's file is not here yet, plus this.
pub const ROOM: u64 = 1 << 30;

/// The bytes the install still needs where the download goes (`dir`): what of Google's file for `base` is not on this computer yet (none for a kept file of the right size, the rest for a cut download), plus `ROOM`.
pub fn need(base: &Base, dir: &Path) -> u64 {
    let name = hex(&base.sha256);
    let len = |p: PathBuf| std::fs::metadata(p).map(|m| m.len()).ok();
    // WHY: a file on disk the tool did not just write can be longer than Google's file (fetch removes such a cut download); kept as here, `base.size - here` would wrap. PROOF: `fetch` checks the same before it resumes.
    let here = len(dir.join(format!("{name}.zip"))).filter(|&n| n == base.size).or_else(|| len(dir.join(format!("{name}.zip.part"))).filter(|&n| n <= base.size)).unwrap_or(0);
    base.size - here + ROOM
}

/// The bytes free to this user on the disk that holds `dir`, asked of its nearest folder that exists (the cache is made at the first download).
pub fn free(dir: &Path) -> Result<u64, String> {
    let mut at = dir;
    while !at.exists() {
        at = at.parent().ok_or_else(|| format!("{}: no folder of it exists", dir.display()))?;
    }
    free_at(at)
}

/// statvfs thru libc (already in the tool's tree under nusb and tokio): the blocks free to an unprivileged user times the fragment size.
#[cfg(unix)]
fn free_at(at: &Path) -> Result<u64, String> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(at.as_os_str().as_bytes()).map_err(|e| format!("{}: {e}", at.display()))?;
    // SAFETY: statvfs is plain data; the call below fills every field it reads back.
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` is a NUL-terminated path alive across the call, and `s` is a statvfs the call writes.
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
        return Err(format!("{}: {}", at.display(), std::io::Error::last_os_error()));
    }
    Ok(s.f_bavail as u64 * s.f_frsize as u64)
}

/// GetDiskFreeSpaceExW from kernel32, which every Windows program links: the bytes free to this user (quotas counted).
#[cfg(windows)]
fn free_at(at: &Path) -> Result<u64, String> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(dir: *const u16, free_to_caller: *mut u64, total: *mut u64, total_free: *mut u64) -> i32;
    }
    let w: Vec<u16> = at.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut free = 0u64;
    // SAFETY: `w` is a NUL-terminated UTF-16 path alive across the call; the one out pointer is a live u64, the other two null (the call allows it).
    if unsafe { GetDiskFreeSpaceExW(w.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) } == 0 {
        return Err(format!("{}: {}", at.display(), std::io::Error::last_os_error()));
    }
    Ok(free)
}

/// Bytes in the person's units: GB of 2^30 bytes (what Windows shows as GB), one decimal, the nearest tenth.
pub fn gb(bytes: u64) -> String {
    let tenths = (bytes as u128 * 10 + (1 << 29)) >> 30;
    format!("A#{}.{} GB", tenths / 10, tenths % 10)
}

/// A range of a file as a file of its own (the stored image zip inside the factory zip).
struct Sub {
    f: File,
    start: u64,
    len: u64,
    pos: u64,
}

impl Read for Sub {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let left = self.len - self.pos;
        let n = (buf.len() as u64).min(left) as usize;
        if n == 0 {
            return Ok(0);
        }
        self.f.seek(SeekFrom::Start(self.start + self.pos))?;
        let n = self.f.read(&mut buf[..n])?;
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for Sub {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let p = match to {
            SeekFrom::Start(p) => p as i128,
            SeekFrom::End(d) => self.len as i128 + d as i128,
            SeekFrom::Current(d) => self.pos as i128 + d as i128,
        };
        if p < 0 {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "a seek before the start"));
        }
        self.pos = p as u64;
        Ok(self.pos)
    }
}

/// An opened factory image.
pub struct Factory {
    outer: zip::ZipArchive<File>,
    inner: zip::ZipArchive<Sub>,
    pub bootloader_name: String,
    pub radio_name: String,
    pub image_name: String,
}

fn read_entry<R: Read + Seek>(z: &mut zip::ZipArchive<R>, name: &str) -> Result<Vec<u8>, String> {
    let mut e = z.by_name(name).map_err(|e| format!("{name}: {e}"))?;
    let mut out = Vec::with_capacity(e.size() as usize);
    e.read_to_end(&mut out).map_err(|e| format!("{name}: {e}"))?;
    Ok(out)
}

impl Factory {
    /// The zip at `path` (already checked by `fetch`), its three parts found by Google's own file names.
    pub fn open(path: &Path) -> Result<Factory, String> {
        let f = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut outer = zip::ZipArchive::new(f).map_err(|e| format!("{}: {e}", path.display()))?;
        let names: Vec<String> = outer.file_names().map(|n| n.map(|c| c.into_owned())).collect::<Result<_, _>>().map_err(|e| format!("{}: {e}", path.display()))?;
        let one = |prefix: &str, suffix: &str| -> Result<String, String> {
            let m: Vec<&String> = names.iter().filter(|n| n.rsplit('/').next().is_some_and(|b| b.starts_with(prefix) && b.ends_with(suffix))).collect();
            match m.as_slice() {
                [n] => Ok((*n).clone()),
                _ => Err(format!("the factory image holds A#{} files named {prefix}*{suffix}, not one", m.len())),
            }
        };
        let bootloader_name = one("bootloader-", ".img")?;
        let radio_name = one("radio-", ".img")?;
        let image_name = one("image-", ".zip")?;
        let (start, len) = {
            let e = outer.by_name(&image_name).map_err(|e| format!("{image_name}: {e}"))?;
            if e.compression() != zip::CompressionMethod::Stored {
                return Err(format!("{image_name} is compressed inside the factory image; the tool reads it only stored"));
            }
            (e.data_start().ok_or_else(|| format!("{image_name}: no data offset"))?, e.size())
        };
        let sub = Sub { f: File::open(path).map_err(|e| format!("{}: {e}", path.display()))?, start, len, pos: 0 };
        let inner = zip::ZipArchive::new(sub).map_err(|e| format!("{image_name}: {e}"))?;
        Ok(Factory { outer, inner, bootloader_name, radio_name, image_name })
    }

    pub fn bootloader(&mut self) -> Result<Vec<u8>, String> {
        let n = self.bootloader_name.clone();
        read_entry(&mut self.outer, &n)
    }

    pub fn radio(&mut self) -> Result<Vec<u8>, String> {
        let n = self.radio_name.clone();
        read_entry(&mut self.outer, &n)
    }

    /// One file of the image zip (`vendor.img`, `dtbo.img`, `android-info.txt`).
    pub fn image(&mut self, name: &str) -> Result<Vec<u8>, String> {
        read_entry(&mut self.inner, name)
    }

    /// The image zip's file names.
    pub fn images(&self) -> Result<Vec<String>, String> {
        self.inner.file_names().map(|n| n.map(|c| c.into_owned())).collect::<Result<_, _>>().map_err(|e| e.to_string())
    }

    /// What `android-info.txt` requires of the bootloader before these images go on (`board`, `version-bootloader`, `version-baseband`): Google's own lines, `require name=value`.
    pub fn requires(&mut self) -> Result<Vec<(String, String)>, String> {
        let t = self.image("android-info.txt")?;
        Ok(String::from_utf8_lossy(&t)
            .lines()
            .filter_map(|l| l.trim().strip_prefix("require ")?.split_once('=').map(|(k, v)| (k.trim().to_string(), v.trim().to_string())))
            .collect())
    }
}

// ==================== ext4: vendor's files, in the order a directory lists them ====================

/// An ext4 image held in memory, as ferros_ext4 reads a disk: 4 KiB blocks, as every Android ext4 image has (and as ferros_ext4's mount assumes for its first read; `Ext4::mount` checks it).
pub struct Ext4Mem<'a>(pub &'a [u8]);

const EXT4_BLOCK: usize = 1 << 12;

impl ferros_ext4::Disk for Ext4Mem<'_> {
    fn read_blocks(&mut self, block: u64, buf: &mut [u8]) -> Result<(), ferros_ext4::Error> {
        // Checked because the block numbers come from the image's own structures (Google's file): one past its end is a damaged image, refused rather than read out of bounds.
        let at = (block as usize).checked_mul(EXT4_BLOCK).ok_or(ferros_ext4::Error::Corrupt)?;
        let src = self.0.get(at..at + buf.len()).ok_or(ferros_ext4::Error::Io)?;
        buf.copy_from_slice(src);
        Ok(())
    }
}

/// The half-MD4 transform of ext4's directory hash (Linux fs/ext4/hash.c `half_md4_transform`).
fn half_md4(buf: &mut [u32; 4], x: &[u32; 8]) {
    const K2: u32 = 0o13240474631;
    const K3: u32 = 0o15666365641;
    let f = |x: u32, y: u32, z: u32| z ^ (x & (y ^ z));
    let g = |x: u32, y: u32, z: u32| (x & y).wrapping_add((x ^ y) & z);
    let h = |x: u32, y: u32, z: u32| x ^ y ^ z;
    let [mut a, mut b, mut c, mut d] = *buf;
    macro_rules! r {
        ($f:expr, $a:ident, $b:ident, $c:ident, $d:ident, $x:expr, $s:expr) => {
            $a = $a.wrapping_add($f($b, $c, $d)).wrapping_add($x).rotate_left($s)
        };
    }
    r!(f, a, b, c, d, x[0], 3);
    r!(f, d, a, b, c, x[1], 7);
    r!(f, c, d, a, b, x[2], 11);
    r!(f, b, c, d, a, x[3], 19);
    r!(f, a, b, c, d, x[4], 3);
    r!(f, d, a, b, c, x[5], 7);
    r!(f, c, d, a, b, x[6], 11);
    r!(f, b, c, d, a, x[7], 19);
    r!(g, a, b, c, d, x[1].wrapping_add(K2), 3);
    r!(g, d, a, b, c, x[3].wrapping_add(K2), 5);
    r!(g, c, d, a, b, x[5].wrapping_add(K2), 9);
    r!(g, b, c, d, a, x[7].wrapping_add(K2), 13);
    r!(g, a, b, c, d, x[0].wrapping_add(K2), 3);
    r!(g, d, a, b, c, x[2].wrapping_add(K2), 5);
    r!(g, c, d, a, b, x[4].wrapping_add(K2), 9);
    r!(g, b, c, d, a, x[6].wrapping_add(K2), 13);
    r!(h, a, b, c, d, x[3].wrapping_add(K3), 3);
    r!(h, d, a, b, c, x[7].wrapping_add(K3), 9);
    r!(h, c, d, a, b, x[2].wrapping_add(K3), 11);
    r!(h, b, c, d, a, x[6].wrapping_add(K3), 15);
    r!(h, a, b, c, d, x[1].wrapping_add(K3), 3);
    r!(h, d, a, b, c, x[5].wrapping_add(K3), 9);
    r!(h, c, d, a, b, x[0].wrapping_add(K3), 11);
    r!(h, b, c, d, a, x[4].wrapping_add(K3), 15);
    buf[0] = buf[0].wrapping_add(a);
    buf[1] = buf[1].wrapping_add(b);
    buf[2] = buf[2].wrapping_add(c);
    buf[3] = buf[3].wrapping_add(d);
}

/// ext4's `str2hashbuf_signed` / `_unsigned`: up to 32 bytes of the name into eight words, padded with the length.
fn str2hashbuf(msg: &[u8], signed: bool) -> [u32; 8] {
    let len = msg.len() as u32;
    let mut pad = len | len << 8;
    pad |= pad << 16;
    let mut out = [pad; 8];
    let mut val = pad;
    let mut k = 0usize;
    for (i, &c) in msg.iter().take(32).enumerate() {
        let c = if signed { c as i8 as i32 as u32 } else { c as u32 };
        val = c.wrapping_add(val << 8);
        if i % 4 == 3 {
            out[k] = val;
            k += 1;
            val = pad;
        }
    }
    if k < 8 && msg.len() % 4 != 0 {
        out[k] = val;
    }
    out
}

/// A name's directory hash (major, minor) under half-MD4, as ext4's readdir orders an indexed directory.
pub fn dx_hash(name: &[u8], seed: [u32; 4], signed: bool) -> (u32, u32) {
    let mut buf = if seed == [0; 4] { [0x6745_2301, 0xEFCD_AB89, 0x98BA_DCFE, 0x1032_5476] } else { seed };
    let mut p = name;
    loop {
        half_md4(&mut buf, &str2hashbuf(p, signed));
        if p.len() <= 32 {
            break;
        }
        p = &p[32..];
    }
    let mut hash = buf[1] & !1;
    if hash == 0x7FFF_FFFF << 1 {
        hash = (0x7FFF_FFFF - 1) << 1;
    }
    (hash, buf[2])
}

/// One directory entry.
#[derive(Clone, Debug, PartialEq)]
pub struct DirEntry {
    pub name: String,
    pub inode: u32,
    pub dir: bool,
}

/// A mounted ext4 image with what its readdir order needs.
pub struct Ext4<'a> {
    fs: ferros_ext4::Fs<Ext4Mem<'a>>,
    scratch: Vec<u8>,
    block: Vec<u8>,
    dir_index: bool,
    seed: [u32; 4],
    signed: bool,
}

impl<'a> Ext4<'a> {
    pub fn mount(img: &'a [u8]) -> Result<Ext4<'a>, String> {
        let mut scratch = vec![0u8; ferros_ext4::MAX_BLOCK];
        let fs = ferros_ext4::Fs::mount(Ext4Mem(img), &mut scratch).map_err(|e| format!("ext4: {e:?}"))?;
        if fs.block_size != EXT4_BLOCK {
            return Err(format!("ext4: blocks of A#{} bytes (only 4 KiB read here)", fs.block_size));
        }
        let sb = &img[1024..2048];
        let u32at = |o: usize| u32::from_le_bytes(sb[o..o + 4].try_into().unwrap());
        let dir_index = u32at(0x5C) & 0x20 != 0;
        let seed = [u32at(0xEC), u32at(0xF0), u32at(0xF4), u32at(0xF8)];
        let version = sb[0xFC];
        // Half-MD4 is the only directory hash Android's images use (e2fsdroid's default); another is refused rather than ordered wrongly.
        if dir_index && version != 1 {
            return Err(format!("ext4: directory hash version A#{version}, not half-MD4"));
        }
        let signed = u32at(0x160) & 2 == 0;
        Ok(Ext4 { fs, scratch, block: vec![0u8; ferros_ext4::MAX_BLOCK], dir_index, seed, signed })
    }

    /// A file's bytes, whole.
    pub fn read(&mut self, path: &str) -> Result<Vec<u8>, String> {
        let ino = self.fs.open(path.as_bytes(), &mut self.scratch, &mut self.block).map_err(|e| format!("{path}: {e:?}"))?;
        if !ino.is_file() {
            return Err(format!("{path}: not a file"));
        }
        self.read_inode(&ino).map_err(|e| format!("{path}: {e}"))
    }

    fn read_inode(&mut self, ino: &ferros_ext4::Inode) -> Result<Vec<u8>, String> {
        let bs = self.fs.block_size as u64;
        let mut out = vec![0u8; ino.size.div_ceil(bs) as usize * bs as usize];
        let n = self.fs.read(ino, 0, &mut out, &mut self.scratch).map_err(|e| format!("{e:?}"))?;
        out.truncate(n);
        Ok(out)
    }

    /// A directory's entries (not `.` or `..`) in the order Linux's readdir gives them: by (hash, minor hash) for a directory ext4 reads as indexed (dir_index on, and one block long or carrying an index root), else as they lie.
    pub fn list(&mut self, path: &str) -> Result<Vec<DirEntry>, String> {
        let dir = self.fs.open(path.as_bytes(), &mut self.scratch, &mut self.block).map_err(|e| format!("{path}: {e:?}"))?;
        if !dir.is_dir() {
            return Err(format!("{path}: not a directory"));
        }
        let bytes = self.read_inode(&dir).map_err(|e| format!("{path}: {e}"))?;
        let bs = self.fs.block_size;
        let mut out = Vec::new();
        let mut indexed_root = false;
        for (k, blk) in bytes.chunks(bs).enumerate() {
            let mut p = 0usize;
            while p + 8 <= blk.len() {
                let ino = u32::from_le_bytes(blk[p..p + 4].try_into().unwrap());
                let rec = u16::from_le_bytes([blk[p + 4], blk[p + 5]]) as usize;
                let nlen = blk[p + 6] as usize;
                // Checked because the entries are read off Google's image: a record running past its block is a damaged directory.
                if rec < 8 || p + rec > blk.len() || 8 + nlen > rec {
                    return Err(format!("{path}: a damaged directory entry in block A#{k}"));
                }
                let name = &blk[p + 8..p + 8 + nlen];
                if k == 0 && name == b".." && p == 12 && rec == bs - 12 {
                    indexed_root = true;
                }
                if ino != 0 && name != b"." && name != b".." {
                    let i = self.fs.inode(ino, &mut self.scratch).map_err(|e| format!("{path}: inode A#{ino}: {e:?}"))?;
                    out.push(DirEntry { name: String::from_utf8_lossy(name).into_owned(), inode: ino, dir: i.is_dir() });
                }
                p += rec;
            }
        }
        if self.dir_index && (bytes.len() == bs || indexed_root) {
            let (seed, signed) = (self.seed, self.signed);
            out.sort_by_key(|e| dx_hash(e.name.as_bytes(), seed, signed));
        }
        Ok(out)
    }
}

/// The AoC's firmware and the board's sensor registry, as the kernel and the sensors process take them from the vault.
#[derive(Clone, Debug, PartialEq)]
pub struct Aoc {
    /// `/firmware/aoc.bin`.
    pub firmware: Vec<u8>,
    /// The registry's scripts in the order the AoC is given them, each with its path under the registry.
    pub registry: Vec<(String, Vec<u8>)>,
}

/// Where vendor keeps them.
pub const AOC_FW: &str = "/firmware/aoc.bin";
pub const REGISTRY: &str = "/etc/sensors/registry";
/// The calibration's directory on persist (f2fs).
pub const CALIBRATION: &str = "/sensors/registry";

/// A directory's `.reg` scripts in readdir order, then each subdirectory's after them, the same way (tools/akita-aoc.sh's order on cp2a.260805.005: akita_pvt, common, dvt, proto, dev, then append/'s motion_state and power).
fn registry_walk(fs: &mut Ext4, dir: &str, under: &str, out: &mut Vec<(String, Vec<u8>)>) -> Result<(), String> {
    let entries = fs.list(dir)?;
    for e in entries.iter().filter(|e| !e.dir && e.name.ends_with(".reg")) {
        out.push((format!("{under}{}", e.name), fs.read(&format!("{dir}/{}", e.name))?));
    }
    for e in entries.iter().filter(|e| e.dir) {
        registry_walk(fs, &format!("{dir}/{}", e.name), &format!("{under}{}/", e.name), out)?;
    }
    Ok(())
}

/// What a vendor image holds of the board's files its drivers read from the device's own vendor partition (the manifest's `firmware` entries on `vendor` taken from the partition, docs/FLASHER.md section 0): each entry's name and path, then its size and BLAKE3 (a directory: its entry count and no hash), or why it is not there.
/// The installer logs it at the firmware station, so a base build that lacks a file a driver reads is in the run's log before the device ever starts that driver.
pub fn vendor_files(vendor: &[u8], board: &crate::board::Board) -> Result<Vec<(String, String, Result<(u64, Option<[u8; 32]>), String>)>, String> {
    let mut fs = Ext4::mount(vendor)?;
    let mut out = Vec::new();
    for f in board.firmware.iter().filter(|f| f.part == "vendor" && f.today == crate::board::Source::Partition) {
        let got = match fs.read(&f.path) {
            Ok(b) => Ok((b.len() as u64, Some(*blake3::hash(&b).as_bytes()))),
            Err(e) if e.ends_with("not a file") => fs.list(&f.path).map(|l| (l.len() as u64, None)),
            Err(e) => Err(e),
        };
        out.push((f.name.clone(), f.path.clone(), got));
    }
    Ok(out)
}

/// aoc.bin and the registry out of a vendor image.
pub fn aoc(vendor: &[u8]) -> Result<Aoc, String> {
    let mut fs = Ext4::mount(vendor)?;
    let firmware = fs.read(AOC_FW)?;
    let mut registry = Vec::new();
    registry_walk(&mut fs, REGISTRY, "", &mut registry)?;
    if registry.is_empty() {
        return Err(format!("vendor holds no scripts under {REGISTRY}"));
    }
    Ok(Aoc { firmware, registry })
}

struct F2fsMem<'a>(&'a [u8]);

impl ferros_f2fs::Disk for F2fsMem<'_> {
    fn read_block(&mut self, block: u64, buf: &mut [u8; ferros_f2fs::BLOCK]) -> Result<(), ferros_f2fs::Error> {
        // Checked because the block numbers come from the partition's own structures (read off the device): one past its end is a damaged filesystem.
        let at = (block as usize).checked_mul(ferros_f2fs::BLOCK).ok_or(ferros_f2fs::Error::Io)?;
        buf.copy_from_slice(self.0.get(at..at + ferros_f2fs::BLOCK).ok_or(ferros_f2fs::Error::Io)?);
        Ok(())
    }
}

/// The device's own factory calibration: persist's `/sensors/registry` `.reg` files in their directory's entry order (the order f2fs's readdir gives Android), each with its name.
pub fn calibration(persist: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut fs = ferros_f2fs::Fs::mount(F2fsMem(persist)).map_err(|e| format!("persist: {e:?}"))?;
    let dir = fs.open(CALIBRATION.as_bytes()).map_err(|e| format!("persist {CALIBRATION}: {e:?}"))?;
    let mut names = Vec::new();
    fs.list(&dir, &mut |name, ino| names.push((name.to_vec(), ino))).map_err(|e| format!("persist {CALIBRATION}: {e:?}"))?;
    let mut out = Vec::new();
    for (name, ino) in names {
        let i = fs.inode(ino).map_err(|e| format!("persist inode A#{ino}: {e:?}"))?;
        if !i.is_file() || !name.ends_with(b".reg") {
            continue;
        }
        let mut bytes = Vec::with_capacity(i.size as usize);
        let mut buf = [0u8; ferros_f2fs::BLOCK];
        while (bytes.len() as u64) < i.size {
            let n = fs.read_at(&i, bytes.len() as u64, &mut buf).map_err(|e| format!("persist read: {e:?}"))?;
            if n == 0 {
                return Err(format!("persist {}: short", String::from_utf8_lossy(&name)));
            }
            bytes.extend_from_slice(&buf[..n]);
        }
        out.push((String::from_utf8_lossy(&name).into_owned(), bytes));
    }
    Ok(out)
}

/// The vault's piece of the AoC firmware: 2 MiB (tools/husky-aoc-fw.sh: a PT transfer over 1 MiB lands in the kernel's 6 MiB big-transfer region, and a 4 MiB piece reset the device on 2026-10-23).
pub const AOC_PIECE: usize = 1 << 21;

/// Every vault value the ingest stores, by the keys the scripts used: `aoc.fw.0`.. (the firmware in 2 MiB pieces), then `aoc.reg.0`.. (the board's scripts, then the device's calibration).
pub fn vault_values(aoc: &Aoc, calibration: &[(String, Vec<u8>)]) -> Vec<(String, Vec<u8>)> {
    let mut v: Vec<(String, Vec<u8>)> = aoc.firmware.chunks(AOC_PIECE).enumerate().map(|(i, c)| (format!("aoc.fw.{i}"), c.to_vec())).collect();
    for (i, (_, b)) in aoc.registry.iter().chain(calibration.iter()).enumerate() {
        v.push((format!("aoc.reg.{i}"), b.clone()));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_space_a_download_needs() {
        assert_eq!(gb(0), "A#0.0 GB");
        assert_eq!(gb(1 << 30), "A#1.0 GB");
        assert_eq!(gb((1 << 30) * 38 / 10 + 1), "A#3.8 GB");
        let dir = std::env::temp_dir().join(format!("ferros-flash-test-space-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let base = Base { board: "akita".into(), build: "cp2a.260805.005".into(), url: String::new(), sha256: [7; 32], size: 1 << 12 };
        let name = hex(&base.sha256);
        // Nothing here: the whole file and the room.
        assert_eq!(need(&base, &dir), (1 << 12) + ROOM);
        // A cut download: its remainder.
        std::fs::write(dir.join(format!("{name}.zip.part")), vec![0u8; 1 << 10]).unwrap();
        assert_eq!(need(&base, &dir), (1 << 12) - (1 << 10) + ROOM);
        // One longer than Google's file counts as nothing kept.
        std::fs::write(dir.join(format!("{name}.zip.part")), vec![0u8; 1 << 13]).unwrap();
        assert_eq!(need(&base, &dir), (1 << 12) + ROOM);
        // The kept file: the room alone.
        std::fs::write(dir.join(format!("{name}.zip")), vec![0u8; 1 << 12]).unwrap();
        assert_eq!(need(&base, &dir), ROOM);
        // The free space is read for a folder not made yet, from the one above it.
        assert!(free(&dir.join("not").join("made")).unwrap() > 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The factory image of akita's base (cp2a.260805.005), when it is on this computer: FERROS_FLASH_TEST_FACTORY=<the zip>.
    fn factory() -> Option<PathBuf> {
        std::env::var_os("FERROS_FLASH_TEST_FACTORY").map(PathBuf::from)
    }

    #[test]
    fn dx_hash_vectors() {
        // e2fsprogs `debugfs dx_hash -h half_md4` on vendor.img's seed (2d65332b-cb3b-563a-84a4-6ebc5ae287df) is the check run by hand; here the hash's own properties: the low bit clear, the seed changing it, the sign of a high byte mattering.
        let seed = [1, 2, 3, 4];
        let (h, _) = dx_hash(b"akita_pvt.reg", seed, true);
        assert_eq!(h & 1, 0);
        assert_ne!(dx_hash(b"akita_pvt.reg", seed, true), dx_hash(b"akita_pvt.reg", [0; 4], true));
        assert_ne!(dx_hash(&[0xC3, 0xA9], seed, true), dx_hash(&[0xC3, 0xA9], seed, false));
        assert_eq!(dx_hash(b"plain", seed, true), dx_hash(b"plain", seed, false));
        // A name longer than 32 bytes takes a second transform.
        assert_ne!(dx_hash(&[b'a'; 40], seed, true), dx_hash(&[b'a'; 32], seed, true));
    }

    #[test]
    fn str2hashbuf_pads_with_the_length() {
        let b = str2hashbuf(b"ab", true);
        let pad = 2u32 | 2 << 8 | (2 | 2 << 8) << 16;
        assert_eq!(b[0], ((pad << 8).wrapping_add(b'a' as u32) << 8).wrapping_add(b'b' as u32));
        assert!(b[1..].iter().all(|&w| w == pad));
        let b = str2hashbuf(b"abcd", true);
        assert_eq!(b[1], 4 | 4 << 8 | (4 | 4 << 8) << 16);
    }

    #[test]
    fn values_follow_the_scripts_keys() {
        let aoc = Aoc { firmware: vec![1u8; AOC_PIECE * 2 + 5], registry: vec![("a.reg".into(), vec![2]), ("append/b.reg".into(), vec![3])] };
        let v = vault_values(&aoc, &[("cal.reg".into(), vec![4])]);
        let keys: Vec<&str> = v.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["aoc.fw.0", "aoc.fw.1", "aoc.fw.2", "aoc.reg.0", "aoc.reg.1", "aoc.reg.2"]);
        assert_eq!(v[2].1.len(), 5);
        assert_eq!(v[5].1, vec![4]);
    }

    /// The whole read against Google's file: the three parts found, android-info's requirements, vendor's aoc.bin at the size BOARDS.md gives (29,076,160 bytes) and the registry in tools/akita-aoc.sh's order.
    #[test]
    fn akita_factory_image() {
        let Some(path) = factory() else { return };
        let mut f = Factory::open(&path).unwrap();
        assert_eq!(f.bootloader_name, "akita-cp2a.260805.005/bootloader-akita-akita-17.0-15199481.img");
        assert!(f.radio_name.ends_with("radio-akita-g5300o-260317-260505-b-15346003.img"));
        let req = f.requires().unwrap();
        assert!(req.contains(&("board".into(), "akita".into())));
        assert!(req.contains(&("version-bootloader".into(), "akita-17.0-15199481".into())));
        assert!(req.contains(&("version-baseband".into(), "g5300o-260317-260505-B-15346003".into())));
        let vendor = f.image("vendor.img").unwrap();
        let a = aoc(&vendor).unwrap();
        assert_eq!(a.firmware.len(), 29_076_160);
        let order: Vec<&str> = a.registry.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(order, ["akita_pvt.reg", "akita_common.reg", "akita_dvt.reg", "akita_proto.reg", "akita_dev.reg", "append/motion_state.reg", "append/power.reg"]);
        assert_eq!(a.registry[0].1.len(), 5763);
        assert_eq!(a.registry[6].1.len(), 143);
        // aoc.bin in 2 MiB pieces: the 14 BOARDS.md names.
        assert_eq!(vault_values(&a, &[]).iter().filter(|(k, _)| k.starts_with("aoc.fw.")).count(), 14);
        // Byte for byte what the bench's debugfs dumped (FERROS_FLASH_TEST_VENDOR_DUMP=<dir with aoc.bin and the registry's files>), when given.
        if let Some(d) = std::env::var_os("FERROS_FLASH_TEST_VENDOR_DUMP") {
            let d = PathBuf::from(d);
            assert!(std::fs::read(d.join("aoc.bin")).unwrap() == a.firmware);
            for (n, b) in &a.registry {
                assert!(&std::fs::read(d.join(n)).unwrap() == b, "{n}");
            }
        }
    }

    /// Every file each board's drivers read from vendor is in that board's base (FERROS_FLASH_TEST_FACTORY=<akita's zip>, FERROS_FLASH_TEST_FACTORY_HUSKY=<husky's zip>): the WiFi chip's set, the GPU's CSF image on husky, Bluetooth's patch, the carrier configs; husky's WiFi files the very bytes data/firmware/husky/MANIFEST.md pins.
    #[test]
    fn vendor_files_on_each_base() {
        for (var, board) in [("FERROS_FLASH_TEST_FACTORY", crate::board::Board::akita()), ("FERROS_FLASH_TEST_FACTORY_HUSKY", crate::board::Board::husky())] {
            let Some(path) = std::env::var_os(var) else { continue };
            let mut f = Factory::open(&PathBuf::from(path)).unwrap();
            let vendor = f.image("vendor.img").unwrap();
            let got = vendor_files(&vendor, &board).unwrap();
            let names: Vec<&str> = got.iter().map(|(n, _, _)| n.as_str()).collect();
            assert!(names.contains(&"wifi.fw") && names.contains(&"wifi.nvram") && names.contains(&"wifi.clm") && names.contains(&"wifi.txcap") && names.contains(&"BCM.hcd"), "{}: {names:?}", board.product);
            for (name, path, g) in &got {
                assert!(g.is_ok(), "{}: {name} {path}: {g:?}", board.product);
            }
            let hash = |n: &str| got.iter().find(|g| g.0 == n).and_then(|g| g.2.as_ref().ok()).and_then(|g| g.1).map(|h| h.iter().map(|b| format!("{b:02x}")).collect::<String>());
            if board.product == "husky" {
                assert!(names.contains(&"gpu.fw"));
                assert_eq!(hash("wifi.fw").unwrap(), "15db418741a74f21e4347abb26f10bd0999936839ce4301d58d759398cf95f78");
                assert_eq!(hash("wifi.nvram").unwrap(), "1e13981e450207471ef6d5cb89072425d1ec9f0b0244ca5c1786ada1da059180");
                assert_eq!(hash("wifi.clm").unwrap(), "a6528936b7d1d32df198e28850b9f8028b9d29331c085598c69020b6cb7579dd");
                assert_eq!(hash("wifi.txcap").unwrap(), "aa704a51d173610f1550a3b22af47db6331cd1beadee7dad09b9050caf3586f3");
            } else {
                // akita's vendor has no r52p0, the interface the GPU service speaks: its gpu.fw stays the vault's.
                assert!(!names.contains(&"gpu.fw"));
            }
        }
    }

    /// The device's calibration out of a persist backup (FERROS_FLASH_TEST_PERSIST=<persist.img>, the bench's in /mnt/Harbor/Android/akita/): the five files BOARDS.md names.
    #[test]
    fn akita_persist_calibration() {
        let Some(p) = std::env::var_os("FERROS_FLASH_TEST_PERSIST") else { return };
        let img = std::fs::read(p).unwrap();
        let c = calibration(&img).unwrap();
        assert_eq!(c.len(), 5, "{:?}", c.iter().map(|(n, _)| n).collect::<Vec<_>>());
        assert!(c.iter().all(|(n, b)| n.ends_with(".reg") && !b.is_empty()));
    }
}
