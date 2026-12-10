//! `super` as ferros needs it, flashed from the bootloader: vendor alone, written once and named for the slot the device runs, the other slot's logical partitions left out as Google's `fastboot update` leaves them (docs/FLASHER.md "Which slot's vendor": the kernel takes the modem and vendor of the slot whose `vendor` super lists, partfs.rs `firmware_slot`, which is then the slot the base flash wrote).
//! Google's `fastboot update` flashes super's logical partitions from fastbootd, which runs in Android's recovery ramdisk out of `boot`; ferros is in `boot`, so the installer builds the whole of super on this computer (liblp's metadata, metadata_format.h) and sends it to the bootloader as Android sparse images, as AOSP's fastboot does when it flashes super in the bootloader ("optimized flashing").
//! The metadata starts from the build's own `super_empty.img` (its groups, its partition names and attributes, its block device): every partition is kept and empty but vendor's two names, which share one linear extent at the first logical sector. Nothing ferros never reads (system, product, vendor_dlkm) is written.
//! Sparse images (libsparse's format): a header, then chunks of raw blocks or don't-care; each piece sent covers the whole partition, its own bytes raw and the rest don't-care, so the bootloader writes only what each piece carries.

use sha2::{Digest, Sha256};

pub const SECTOR: u64 = 512;
pub const BLOCK: usize = 4096;
/// liblp: the bytes before the geometry, and the geometry's size on disk (each copy one 4 KiB block).
const RESERVED: usize = 4096;
const GEOMETRY: usize = 4096;
const GEOMETRY_MAGIC: u32 = 0x616C_4467;
const HEADER_MAGIC: u32 = 0x414C_5030;

fn u16at(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn u32at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn u64at(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}

/// One table of the metadata, as its descriptor gives it.
#[derive(Clone, Debug, PartialEq)]
struct Table {
    entry_size: usize,
    entries: Vec<Vec<u8>>,
}

/// liblp metadata: the geometry and one slot's header and tables.
#[derive(Clone, Debug, PartialEq)]
pub struct Metadata {
    pub max_size: u32,
    pub slots: u32,
    pub block_size: u32,
    /// The header's own bytes (header_size of them): the version and the reserved tail survive.
    header: Vec<u8>,
    partitions: Table,
    extents: Table,
    groups: Table,
    devices: Table,
}

fn name36(e: &[u8]) -> String {
    let n = &e[..36];
    String::from_utf8_lossy(&n[..n.iter().position(|&c| c == 0).unwrap_or(36)]).into_owned()
}

impl Metadata {
    /// A `super_empty.img` (geometry at byte 0, the metadata at 4096): every size and offset checked against the bytes, the checksums verified.
    pub fn parse_empty(img: &[u8]) -> Result<Metadata, String> {
        if img.len() < GEOMETRY + 256 {
            return Err("super_empty: too short".into());
        }
        let g = &img[..GEOMETRY];
        if u32at(g, 0) != GEOMETRY_MAGIC || u32at(g, 4) != 52 {
            return Err("super_empty: no LP geometry".into());
        }
        let mut gc = g[..52].to_vec();
        gc[8..40].fill(0);
        if Sha256::digest(&gc)[..] != g[8..40] {
            return Err("super_empty: the geometry's checksum does not match".into());
        }
        let (max_size, slots, block_size) = (u32at(g, 40), u32at(g, 44), u32at(g, 48));
        let m = &img[GEOMETRY..];
        if u32at(m, 0) != HEADER_MAGIC || u16at(m, 4) != 10 {
            return Err("super_empty: no LP metadata header of major version 10".into());
        }
        let hsize = u32at(m, 8) as usize;
        let tsize = u32at(m, 44) as usize;
        if hsize < 128 || hsize + tsize > m.len() {
            return Err("super_empty: the metadata runs past the file".into());
        }
        let mut h = m[..hsize].to_vec();
        h[12..44].fill(0);
        if Sha256::digest(&h)[..] != m[12..44] {
            return Err("super_empty: the header's checksum does not match".into());
        }
        let tables = &m[hsize..hsize + tsize];
        if Sha256::digest(tables)[..] != m[48..80] {
            return Err("super_empty: the tables' checksum does not match".into());
        }
        let table = |d: usize, min: usize| -> Result<Table, String> {
            let (off, n, size) = (u32at(m, d) as usize, u32at(m, d + 4) as usize, u32at(m, d + 8) as usize);
            if size < min || off + n * size > tsize {
                return Err(format!("super_empty: a table at A#{d} outside the tables"));
            }
            Ok(Table { entry_size: size, entries: (0..n).map(|i| tables[off + i * size..off + (i + 1) * size].to_vec()).collect() })
        };
        Ok(Metadata {
            max_size,
            slots,
            block_size,
            header: m[..hsize].to_vec(),
            partitions: table(80, 52)?,
            extents: table(92, 24)?,
            groups: table(104, 48)?,
            devices: table(116, 64)?,
        })
    }

    pub fn partition_names(&self) -> Vec<String> {
        self.partitions.entries.iter().map(|e| name36(e)).collect()
    }

    /// The super block device's first logical sector (where data may start) and its size in bytes.
    pub fn device(&self) -> Result<(u64, u64), String> {
        let d = self.devices.entries.first().ok_or("no block device in the metadata")?;
        Ok((u64at(d, 0), u64at(d, 16)))
    }

    /// The metadata for slot `slot` ('a' or 'b') alone: every partition named for the other slot left out, every one kept empty but `name`, which gets one linear extent of `bytes` at the first logical sector (`with_one_image`).
    pub fn for_slot(&self, slot: char, name: &str, bytes: u64, super_bytes: u64) -> Result<Metadata, String> {
        let other = match slot {
            'a' => "_b",
            'b' => "_a",
            _ => return Err(format!("slot `{slot}`: a or b")),
        };
        let mut m = self.clone();
        m.partitions.entries.retain(|p| !name36(p).ends_with(other));
        m.with_one_image(&[name], bytes, super_bytes)
    }

    /// The metadata with every partition empty but `names`, which all get one linear extent of `bytes` at the first logical sector, and the block device sized to the device's `super` (`getvar partition-size:super`).
    pub fn with_one_image(&self, names: &[&str], bytes: u64, super_bytes: u64) -> Result<Metadata, String> {
        let mut m = self.clone();
        let (first, _) = m.device()?;
        if bytes % BLOCK as u64 != 0 {
            return Err(format!("an image of A#{bytes} bytes is not whole 4 KiB blocks"));
        }
        if first * SECTOR + bytes > super_bytes {
            return Err(format!("A#{bytes} bytes do not fit in super (A#{super_bytes})"));
        }
        m.devices.entries[0][16..24].copy_from_slice(&super_bytes.to_le_bytes());
        let mut x = vec![0u8; m.extents.entry_size.max(24)];
        x[0..8].copy_from_slice(&(bytes / SECTOR).to_le_bytes());
        // target_type 0 (linear), target_data the first logical sector, target_source 0 (super itself).
        x[12..20].copy_from_slice(&first.to_le_bytes());
        m.extents.entries = vec![x];
        let mut found = 0;
        for p in m.partitions.entries.iter_mut() {
            let named = names.contains(&name36(p).as_str());
            p[40..44].copy_from_slice(&0u32.to_le_bytes());
            p[44..48].copy_from_slice(&(named as u32).to_le_bytes());
            found += named as usize;
        }
        if found != names.len() {
            return Err(format!("super_empty names A#{found} of {names:?}"));
        }
        // Each group's partitions must fit its maximum (0 = no maximum).
        for (gi, g) in m.groups.entries.iter().enumerate() {
            let max = u64at(g, 40);
            let used: u64 = m.partitions.entries.iter().filter(|p| u32at(p, 48) as usize == gi && u32at(p, 44) == 1).count() as u64 * bytes;
            if max != 0 && used > max {
                return Err(format!("group {} holds A#{used} bytes, its maximum A#{max}", name36(g)));
            }
        }
        Ok(m)
    }

    /// One slot's metadata as written: the header with its tables' descriptors, size and checksums recomputed, then the tables.
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        let mut tables = Vec::new();
        let mut h = self.header.clone();
        for (d, t) in [(80usize, &self.partitions), (92, &self.extents), (104, &self.groups), (116, &self.devices)] {
            h[d..d + 4].copy_from_slice(&(tables.len() as u32).to_le_bytes());
            h[d + 4..d + 8].copy_from_slice(&(t.entries.len() as u32).to_le_bytes());
            h[d + 8..d + 12].copy_from_slice(&(t.entry_size as u32).to_le_bytes());
            for e in &t.entries {
                tables.extend_from_slice(e);
            }
        }
        h[44..48].copy_from_slice(&(tables.len() as u32).to_le_bytes());
        h[48..80].copy_from_slice(&Sha256::digest(&tables));
        h[12..44].fill(0);
        let c = Sha256::digest(&h);
        h[12..44].copy_from_slice(&c);
        let mut out = h;
        out.extend_from_slice(&tables);
        if out.len() > self.max_size as usize {
            return Err(format!("metadata of A#{} bytes is over its A#{} maximum", out.len(), self.max_size));
        }
        Ok(out)
    }

    fn geometry(&self) -> Vec<u8> {
        let mut g = vec![0u8; GEOMETRY];
        g[0..4].copy_from_slice(&GEOMETRY_MAGIC.to_le_bytes());
        g[4..8].copy_from_slice(&52u32.to_le_bytes());
        g[40..44].copy_from_slice(&self.max_size.to_le_bytes());
        g[44..48].copy_from_slice(&self.slots.to_le_bytes());
        g[48..52].copy_from_slice(&self.block_size.to_le_bytes());
        let c = Sha256::digest(&g[..52]);
        g[8..40].copy_from_slice(&c);
        g
    }

    /// super's first bytes as liblp lays them out: 4 KiB reserved, the geometry and its backup, every slot's metadata (the same in each, so either slot's names read alike), then every slot's backup copy.
    pub fn head(&self) -> Result<Vec<u8>, String> {
        let one = self.encode()?;
        let max = self.max_size as usize;
        let mut out = vec![0u8; RESERVED];
        let g = self.geometry();
        out.extend_from_slice(&g);
        out.extend_from_slice(&g);
        for _ in 0..2 * self.slots {
            let at = out.len();
            out.extend_from_slice(&one);
            out.resize(at + max, 0);
        }
        Ok(out)
    }
}

const SPARSE_MAGIC: u32 = 0xED26_FF3A;
const CHUNK_RAW: u16 = 0xCAC1;
const CHUNK_DONT_CARE: u16 = 0xCAC3;

/// One sparse image of a partition of `total_blocks`, carrying `bytes` (whole blocks) at block `at` and nothing elsewhere.
pub fn sparse(total_blocks: u32, at: u32, bytes: &[u8]) -> Vec<u8> {
    sparse_runs(total_blocks, &[(at, bytes)])
}

/// The bytes a sparse image of `runs` runs takes beyond the blocks it carries, at most: the header, a raw chunk a run, and a don't-care chunk before each run and after the last.
pub const fn sparse_overhead(runs: usize) -> usize {
    28 + 12 * (2 * runs + 1)
}

/// One sparse image of a partition of `total_blocks`, carrying each run's bytes (whole blocks) raw at its block and don't-care everywhere else, so the bootloader writes the runs and nothing between them.
/// The runs are in rising order and do not touch or overlap: the caller's to give so, and a run that does not follow the one before it is a bug in the caller, said at once.
pub fn sparse_runs(total_blocks: u32, runs: &[(u32, &[u8])]) -> Vec<u8> {
    let mut chunks: Vec<(u16, u32, &[u8])> = Vec::new();
    let mut at = 0u32;
    for &(start, bytes) in runs {
        assert!(bytes.len() % BLOCK == 0 && start >= at, "sparse runs: whole blocks, in rising order");
        let n = (bytes.len() / BLOCK) as u32;
        if start > at {
            chunks.push((CHUNK_DONT_CARE, start - at, &[]));
        }
        if n > 0 {
            chunks.push((CHUNK_RAW, n, bytes));
        }
        at = start + n;
    }
    assert!(at <= total_blocks, "sparse runs: past the partition's end");
    if at < total_blocks {
        chunks.push((CHUNK_DONT_CARE, total_blocks - at, &[]));
    }
    let mut out = Vec::with_capacity(28 + 12 * chunks.len() + runs.iter().map(|r| r.1.len()).sum::<usize>());
    out.extend_from_slice(&SPARSE_MAGIC.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&28u16.to_le_bytes());
    out.extend_from_slice(&12u16.to_le_bytes());
    out.extend_from_slice(&(BLOCK as u32).to_le_bytes());
    out.extend_from_slice(&total_blocks.to_le_bytes());
    out.extend_from_slice(&(chunks.len() as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    for (ty, blocks, data) in chunks {
        out.extend_from_slice(&ty.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&blocks.to_le_bytes());
        out.extend_from_slice(&(12 + data.len() as u32).to_le_bytes());
        out.extend_from_slice(data);
    }
    out
}

/// super's whole write as sparse pieces of at most `max` bytes each (the bootloader's `max-download-size`): the image's blocks first, in order, and the metadata last, so a write cut short never leaves new metadata naming blocks not yet written.
pub fn pieces(meta: &Metadata, image: &[u8], super_bytes: u64, max: usize) -> Result<Vec<Vec<u8>>, String> {
    let total = super_bytes / BLOCK as u64;
    // Checked because the size comes from the bootloader's answer: a super past 2^32 blocks (16 TiB) cannot be one sparse image.
    let total: u32 = total.try_into().map_err(|_| format!("super of A#{super_bytes} bytes is too large for a sparse image"))?;
    let (first, _) = meta.device()?;
    let start = (first * SECTOR / BLOCK as u64) as u32;
    // Checked because `max` is the bootloader's answer: one smaller than a sparse header and its three chunk headers would wrap the subtraction into a piece size the bootloader never took.
    let per = (max.checked_sub(28 + 3 * 12).ok_or_else(|| format!("a download of A#{max} bytes is smaller than a sparse header"))? / BLOCK) * BLOCK;
    if per == 0 {
        return Err(format!("a download of A#{max} bytes takes no block"));
    }
    let mut head = meta.head()?;
    if head.len() as u64 > first * SECTOR {
        return Err(format!("the metadata (A#{} bytes) does not fit before the first logical sector", head.len()));
    }
    head.resize(head.len().div_ceil(BLOCK) * BLOCK, 0);
    let mut out = Vec::new();
    for (at, bytes) in [(start, image), (0, &head[..])] {
        for (k, c) in bytes.chunks(per).enumerate() {
            out.push(sparse(total, at + (k * per / BLOCK) as u32, c));
        }
    }
    Ok(out)
}

/// A sparse image read back into the blocks it carries (for the tests, to check a piece before it is sent, and to read an image file back).
/// The image may be a file from anywhere, so every length in it is held to the bytes there are.
pub fn unsparse(img: &[u8]) -> Result<Vec<(u32, Vec<u8>)>, String> {
    if img.len() < 28 || u32at(img, 0) != SPARSE_MAGIC {
        return Err("not a sparse image".into());
    }
    // WHY: the header is the file's own. PROOF: every chunk below is walked in strides of the sizes this reader knows (a header of 28 bytes, a chunk header of 12, blocks of 4 KiB); an image that says others would be read at the wrong places.
    if u16at(img, 8) != 28 || u16at(img, 10) != 12 || u32at(img, 12) as usize != BLOCK {
        return Err("a sparse image of another header or block size".into());
    }
    let (count, mut p, mut at) = (u32at(img, 20), 28usize, 0u32);
    let mut out = Vec::new();
    for _ in 0..count {
        // WHY: the chunk's header and size are the file's. PROOF: a header past the end, or a size that is less than a header or reaches past the end, would index outside the image (a panic), and a raw chunk whose bytes are not its blocks would put later bytes at the wrong blocks.
        if img.len() - p < 12 {
            return Err("a sparse chunk's header is cut short".into());
        }
        let (ty, blocks, size) = (u16at(img, p), u32at(img, p + 4), u32at(img, p + 8) as usize);
        if size < 12 || size > img.len() - p {
            return Err("a sparse chunk reaches past the image".into());
        }
        match ty {
            CHUNK_RAW => {
                if (size - 12) as u64 != blocks as u64 * BLOCK as u64 {
                    return Err("a raw sparse chunk's bytes are not its blocks".into());
                }
                out.push((at, img[p + 12..p + size].to_vec()));
            }
            CHUNK_DONT_CARE => {}
            // A fill or a checksum chunk: this writer makes neither, and reading one as don't-care would lose what it writes.
            _ => return Err(format!("a sparse chunk of a type this reader does not take (G#{ty:X})")),
        }
        // WHY: the block counts are the file's. PROOF: their sum is compared with the header's total below, and a sum that wraps 32 bits could pass that comparison with chunks that lie about where they are.
        at = at.checked_add(blocks).ok_or("the sparse chunks cover more than 2^32 blocks")?;
        p += size;
    }
    if at != u32at(img, 16) || p != img.len() {
        return Err("the chunks do not cover the image".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A super_empty.img made here as liblp lays one out: two groups, four partitions, one block device.
    fn empty() -> Vec<u8> {
        let mut parts = Vec::new();
        for (n, g) in [("system_a", 1u32), ("system_b", 2), ("vendor_a", 1), ("vendor_b", 2)] {
            let mut e = vec![0u8; 52];
            e[..n.len()].copy_from_slice(n.as_bytes());
            e[36..40].copy_from_slice(&1u32.to_le_bytes());
            e[48..52].copy_from_slice(&g.to_le_bytes());
            parts.push(e);
        }
        let mut groups = Vec::new();
        for (n, max) in [("default", 0u64), ("group_a", 1 << 30), ("group_b", 1 << 30)] {
            let mut e = vec![0u8; 48];
            e[..n.len()].copy_from_slice(n.as_bytes());
            e[40..48].copy_from_slice(&max.to_le_bytes());
            groups.push(e);
        }
        let mut dev = vec![0u8; 64];
        dev[0..8].copy_from_slice(&2048u64.to_le_bytes());
        dev[8..12].copy_from_slice(&(1u32 << 20).to_le_bytes());
        dev[16..24].copy_from_slice(&(1u64 << 32).to_le_bytes());
        dev[24..29].copy_from_slice(b"super");
        let mut header = vec![0u8; 256];
        header[0..4].copy_from_slice(&HEADER_MAGIC.to_le_bytes());
        header[4..6].copy_from_slice(&10u16.to_le_bytes());
        header[6..8].copy_from_slice(&2u16.to_le_bytes());
        header[8..12].copy_from_slice(&256u32.to_le_bytes());
        let m = Metadata {
            max_size: 1 << 16,
            slots: 3,
            block_size: 4096,
            header,
            partitions: Table { entry_size: 52, entries: parts },
            extents: Table { entry_size: 24, entries: vec![] },
            groups: Table { entry_size: 48, entries: groups },
            devices: Table { entry_size: 64, entries: vec![dev] },
        };
        let mut img = m.geometry();
        img.extend_from_slice(&m.encode().unwrap());
        img
    }

    #[test]
    fn vendor_under_both_names() {
        let m = Metadata::parse_empty(&empty()).unwrap();
        assert_eq!(m.partition_names(), ["system_a", "system_b", "vendor_a", "vendor_b"]);
        let n = m.with_one_image(&["vendor_a", "vendor_b"], 1 << 24, 1 << 33).unwrap();
        let head = n.head().unwrap();
        // As the kernel reads it (partfs.rs): the geometry at block 1, slot 0 at block 3, slot 1 at 3 + max/4096; each names vendor's extent at sector 2048.
        assert_eq!(u32at(&head, 4096), GEOMETRY_MAGIC);
        for slot in [0usize, 1, 2] {
            let at = 3 * 4096 + slot * (1 << 16);
            let meta = &head[at..];
            assert_eq!(u32at(meta, 0), HEADER_MAGIC);
            let hsize = u32at(meta, 8) as usize;
            let (poff, pcount) = (hsize + u32at(meta, 80) as usize, u32at(meta, 84) as usize);
            let eoff = hsize + u32at(meta, 92) as usize;
            for p in 0..pcount {
                let e = &meta[poff + p * 52..poff + (p + 1) * 52];
                let named = name36(e).starts_with("vendor");
                assert_eq!(u32at(e, 44), named as u32);
                if named {
                    let x = &meta[eoff + u32at(e, 40) as usize * 24..];
                    assert_eq!((u64at(x, 0), u32at(x, 8), u64at(x, 12), u32at(x, 20)), ((1 << 24) / 512, 0, 2048, 0));
                }
            }
        }
        // The written metadata is liblp's own: it parses back with every checksum good.
        let mut back = n.geometry();
        back.extend_from_slice(&n.encode().unwrap());
        assert_eq!(Metadata::parse_empty(&back).unwrap().encode().unwrap(), n.encode().unwrap());
        // A name the build does not have, an image too big for its group or for super: refused.
        assert!(m.with_one_image(&["vendor_c"], 1 << 24, 1 << 33).is_err());
        // One slot's: the other slot's names gone, so the kernel finds vendor under that slot alone.
        let b = m.for_slot('b', "vendor_b", 1 << 24, 1 << 33).unwrap();
        assert_eq!(b.partition_names(), ["system_b", "vendor_b"]);
        let mut back = b.geometry();
        back.extend_from_slice(&b.encode().unwrap());
        assert_eq!(Metadata::parse_empty(&back).unwrap().partition_names(), ["system_b", "vendor_b"]);
        assert!(m.for_slot('a', "vendor_b", 1 << 24, 1 << 33).is_err());
        assert!(m.with_one_image(&["vendor_a"], (1 << 30) + 4096, 1 << 33).is_err());
        assert!(m.with_one_image(&["vendor_a"], 1 << 24, 1 << 24).is_err());
    }

    #[test]
    fn several_runs_in_one_sparse_image() {
        let (a, b) = (vec![1u8; 2 * BLOCK], vec![2u8; BLOCK]);
        let img = sparse_runs(100, &[(0, &a), (7, &b), (99, &b)]);
        assert!(img.len() <= sparse_overhead(3) + 4 * BLOCK);
        assert_eq!(unsparse(&img).unwrap(), vec![(0, a.clone()), (7, b.clone()), (99, b.clone())]);
        // One run is the image `sparse` always made.
        assert_eq!(sparse(100, 7, &b), sparse_runs(100, &[(7, &b)]));
        // No run at all is one don't-care chunk over the whole partition.
        assert_eq!(unsparse(&sparse_runs(100, &[])).unwrap(), vec![]);
    }

    #[test]
    fn a_malformed_sparse_image_is_refused_not_indexed() {
        let b = vec![2u8; BLOCK];
        let img = sparse_runs(100, &[(7, &b)]);
        // Cut anywhere, it is refused.
        for cut in [0, 27, 28, 39, 40, 52, 60, img.len() - 13, img.len() - 1] {
            assert!(unsparse(&img[..cut]).is_err(), "cut at {cut}");
        }
        // A chunk size under a header, one past the end, a raw chunk whose bytes are not its blocks, a block size that is not 4 KiB, a fill chunk.
        let patched = |at: usize, v: u32| {
            let mut i = img.clone();
            i[at..at + 4].copy_from_slice(&v.to_le_bytes());
            unsparse(&i)
        };
        assert!(patched(28 + 8, 4).is_err());
        assert!(patched(40 + 8, u32::MAX).is_err());
        assert!(patched(40 + 4, 2).is_err());
        assert!(patched(12, 512).is_err());
        let mut fill = img.clone();
        fill[40..42].copy_from_slice(&0xCAC2u16.to_le_bytes());
        assert!(unsparse(&fill).is_err());
        assert!(unsparse(&img).is_ok());
    }

    #[test]
    fn pieces_cover_super_and_carry_every_byte_once() {
        let m = Metadata::parse_empty(&empty()).unwrap();
        let image: Vec<u8> = (0..(5 << 12) + 4096 * 3).map(|i| (i * 7 + 3) as u8).collect();
        let n = m.with_one_image(&["vendor_a", "vendor_b"], image.len() as u64, 1 << 30).unwrap();
        let ps = pieces(&n, &image, 1 << 30, 3 * 4096 + 64 + 28 + 36).unwrap();
        let mut disk = vec![0u8; (1 << 20) + image.len()];
        for p in &ps {
            assert!(p.len() <= 3 * 4096 + 64 + 28 + 36);
            assert_eq!(u32at(p, 16), (1u64 << 30) as u32 / 4096);
            for (at, b) in unsparse(p).unwrap() {
                let o = at as usize * 4096;
                disk[o..o + b.len()].copy_from_slice(&b);
            }
        }
        assert_eq!(&disk[1 << 20..], &image[..]);
        // The metadata went last: the image's pieces come before any piece at block 0.
        let first_meta = ps.iter().position(|p| unsparse(p).unwrap()[0].0 == 0).unwrap();
        assert!(ps[..first_meta].iter().all(|p| unsparse(p).unwrap()[0].0 >= 256));
        assert!(ps[first_meta..].iter().all(|p| unsparse(p).unwrap()[0].0 < 256));
        assert_eq!(u32at(&disk, 4096), GEOMETRY_MAGIC);
    }

    /// The build's own super_empty.img, when given (FERROS_FLASH_TEST_SUPER_EMPTY): akita cp2a.260805.005's names vendor_a and vendor_b, a 1 MiB first sector, three slots of 64 KiB.
    #[test]
    fn akita_super_empty() {
        let Some(p) = std::env::var_os("FERROS_FLASH_TEST_SUPER_EMPTY") else { return };
        let m = Metadata::parse_empty(&std::fs::read(p).unwrap()).unwrap();
        assert!(m.partition_names().iter().any(|n| n == "vendor_a"));
        assert_eq!((m.max_size, m.slots), (1 << 16, 3));
        let (first, size) = m.device().unwrap();
        assert_eq!(first * 512, 1 << 20);
        let n = m.for_slot('a', "vendor_a", 866_430_976, size).unwrap();
        assert!(n.head().unwrap().len() < 1 << 20);
    }
}
