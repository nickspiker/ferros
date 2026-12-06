//! The GPT a carve may write (docs/FLASHER.md "The install door"): the kernel's own check of a table the installer planned (tools/flash lib.rs `carve`) before a block of it reaches the flash.
//! The rule: every byte of both ends of the disk stays as it is, except userdata's last LBA (made smaller), one empty entry slot becoming `ferros` (from past userdata's new end to the last usable LBA), the entry count growing into the room the table already reserves, and the CRCs those changes make.
//! Its inverse, `check_uncarve`, takes a table that gives a device back to Google's own (tools/flash lib.rs `uncarve`): the `ferros` slot emptied, userdata run to the last usable LBA again, the count back to ferros's slot when the carve grew it, and the CRCs.
//! Portable and allocation-free (the images are the caller's), so it is host-tested against the installer's own `carve`.

/// GPT type of a ferros partition: BLAKE3("ferros") truncated to 128 bits (RING.md), in GPT's on-disk order, as tools/flash `FERROS_TYPE`.
pub const FERROS_TYPE: [u8; 16] = [0x25, 0x12, 0xB5, 0xA0, 0xC5, 0x61, 0x5A, 0x0F, 0xFF, 0xE7, 0x1B, 0x64, 0x4F, 0x9C, 0xA9, 0x54];

/// CRC-32 (IEEE 802.3, reflected), as GPT uses.
pub fn crc32(data: &[u8]) -> u32 {
    let mut c = !0u32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = (c >> 1) ^ (0xEDB8_8320 & (c & 1).wrapping_neg());
        }
    }
    !c
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

fn u64_at(b: &[u8], o: usize) -> u64 {
    let mut w = [0u8; 8];
    w.copy_from_slice(&b[o..o + 8]);
    u64::from_le_bytes(w)
}

/// A GPT header's fields (UEFI 5.3.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub size: usize,
    pub my_lba: u64,
    pub alt_lba: u64,
    pub first_usable: u64,
    pub last_usable: u64,
    pub entries_lba: u64,
    pub count: u32,
    pub esize: u32,
}

/// The header in `blk` (one block), its signature, size and own CRC checked.
pub fn header(blk: &[u8]) -> Result<Header, &'static str> {
    // WHY each check: the block is read off the flash or sent by the host (external input).
    if blk.len() < 92 || &blk[0..8] != b"EFI PART" {
        return Err("no GPT header (no \"EFI PART\")");
    }
    let size = u32_at(blk, 12) as usize;
    if size < 92 || size > blk.len() {
        return Err("a GPT header size outside 92 and the block");
    }
    let mut c = crc32(&blk[..16]);
    // The CRC over the header with its own field zeroed: the four zero bytes, then the rest.
    c = crc_more(c, &[0; 4]);
    c = crc_more(c, &blk[20..size]);
    if c != u32_at(blk, 16) {
        return Err("a GPT header's CRC does not match");
    }
    let h = Header { size, my_lba: u64_at(blk, 24), alt_lba: u64_at(blk, 32), first_usable: u64_at(blk, 40), last_usable: u64_at(blk, 48), entries_lba: u64_at(blk, 72), count: u32_at(blk, 80), esize: u32_at(blk, 84) };
    // WHY: an entry size that does not tile the block would misplace every entry after the first block; 128 is the spec's least.
    if h.esize < 128 || h.esize as usize > blk.len() || blk.len() % h.esize as usize != 0 {
        return Err("a GPT entry size not taken");
    }
    Ok(h)
}

/// `crc32` continued over more bytes (the running value as `crc32` returns it).
fn crc_more(crc: u32, data: &[u8]) -> u32 {
    let mut c = !crc;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = (c >> 1) ^ (0xEDB8_8320 & (c & 1).wrapping_neg());
        }
    }
    !c
}

/// A disk's GPT as its two ends hold it: `head` from LBA 0 to the first usable LBA, `tail` from `tail_lba` (the last usable LBA + 1) to the backup header, both checked whole (headers, CRCs, the two copies alike).
#[derive(Clone, Copy, Debug)]
pub struct Table<'a> {
    pub block: usize,
    pub head: &'a [u8],
    pub tail: &'a [u8],
    pub tail_lba: u64,
    pub primary: Header,
    pub backup: Header,
}

impl<'a> Table<'a> {
    pub fn read(block: usize, head: &'a [u8], tail: &'a [u8], tail_lba: u64) -> Result<Table<'a>, &'static str> {
        if head.len() < 2 * block || head.len() % block != 0 || tail.len() < block || tail.len() % block != 0 {
            return Err("the GPT's ends are not whole blocks");
        }
        let primary = header(&head[block..2 * block])?;
        if primary.my_lba != 1 {
            return Err("the primary GPT header is not at LBA 1");
        }
        // The primary array lies before the first usable LBA, inside the head; the head is exactly the blocks before it.
        let arr = primary.count as u64 * primary.esize as u64;
        if primary.entries_lba < 2 || primary.first_usable as usize * block != head.len() || primary.entries_lba * block as u64 + arr > head.len() as u64 {
            return Err("the primary GPT's entries do not lie where its header says");
        }
        if tail_lba != primary.last_usable + 1 || primary.alt_lba < tail_lba || (primary.alt_lba - tail_lba + 1) as usize * block != tail.len() {
            return Err("the tail is not the blocks from past the last usable LBA to the backup header");
        }
        let bo = (primary.alt_lba - tail_lba) as usize * block;
        let backup = header(&tail[bo..bo + block])?;
        if backup.my_lba != primary.alt_lba || backup.alt_lba != 1 || backup.first_usable != primary.first_usable || backup.last_usable != primary.last_usable || backup.count != primary.count || backup.esize != primary.esize {
            return Err("the backup GPT header disagrees with the primary");
        }
        if &head[block + 56..block + 72] != &tail[bo + 56..bo + 72] {
            return Err("the backup GPT's disk GUID disagrees with the primary's");
        }
        if backup.entries_lba < tail_lba || (backup.entries_lba - tail_lba) * block as u64 + arr > bo as u64 {
            return Err("the backup GPT's entries do not lie where its header says");
        }
        let t = Table { block, head, tail, tail_lba, primary, backup };
        if crc32(t.primary_array()) != u32_at(head, block + 88) || crc32(t.backup_array()) != u32_at(tail, bo + 88) {
            return Err("a GPT entry array's CRC does not match");
        }
        if t.primary_array() != t.backup_array() {
            return Err("the backup GPT's entries differ from the primary's");
        }
        Ok(t)
    }

    fn primary_array(&self) -> &'a [u8] {
        let o = self.primary.entries_lba as usize * self.block;
        &self.head[o..o + self.primary.count as usize * self.primary.esize as usize]
    }

    fn backup_array(&self) -> &'a [u8] {
        let o = (self.backup.entries_lba - self.tail_lba) as usize * self.block;
        &self.tail[o..o + self.backup.count as usize * self.backup.esize as usize]
    }

    /// Entry slot `i` (`i` below the count).
    pub fn entry(&self, i: usize) -> &'a [u8] {
        let e = self.primary.esize as usize;
        &self.primary_array()[i * e..(i + 1) * e]
    }

    /// The slot of the partition named `name`, the first such.
    pub fn find(&self, name: &str) -> Option<usize> {
        (0..self.primary.count as usize).find(|&i| !empty(self.entry(i)) && name_is(self.entry(i), name))
    }
}

/// Whether an entry slot is unused (its type all zero).
pub fn empty(e: &[u8]) -> bool {
    e[..16].iter().all(|&b| b == 0)
}

/// Whether an entry's name (UTF-16LE, 36 units) is `name` exactly, the rest of the field zero.
pub fn name_is(e: &[u8], name: &str) -> bool {
    let n = name.as_bytes();
    n.len() <= 36 && (0..36).all(|i| {
        let u = u16::from_le_bytes([e[56 + 2 * i], e[57 + 2 * i]]);
        u == n.get(i).map_or(0, |&b| b as u16)
    })
}

/// What a carve the check took does: the slot that became `ferros` and its extent, userdata's slot and its new last LBA, the entry count after.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Carve {
    pub slot: usize,
    pub ferros_first: u64,
    pub ferros_last: u64,
    pub userdata: usize,
    pub userdata_last: u64,
    pub count: u32,
}

/// The kernel's check of a carve (docs/FLASHER.md "The install door"): `old_*` the table on the flash, `new_*` the table to write, the same blocks of the disk (`tail_lba` where the tail starts). `least` is the fewest blocks the ferros partition may have (what the kernel's windows need).
/// Taken only when both tables are whole and consistent, the old has no `ferros` and ends with userdata, and the new differs from it only by userdata's end made smaller, one empty slot become `ferros` (its own type, name, a GUID of its own, no attributes, from past userdata's new end to the last usable LBA), the count grown into reserved room, and the CRCs; every other byte of both ends the same.
pub fn check_carve(block: usize, old_head: &[u8], old_tail: &[u8], new_head: &[u8], new_tail: &[u8], tail_lba: u64, least: u64) -> Result<Carve, &'static str> {
    let old = Table::read(block, old_head, old_tail, tail_lba)?;
    if new_head.len() != old_head.len() || new_tail.len() != old_tail.len() {
        return Err("the new table's ends are not the same blocks as the old's");
    }
    let new = Table::read(block, new_head, new_tail, tail_lba)?;
    let u = old.find("userdata").ok_or("no userdata partition")?;
    let (u_first, u_last) = (u64_at(old.entry(u), 32), u64_at(old.entry(u), 40));
    // The count: kept, or grown into the room the table reserves before the first usable LBA and before the backup header.
    let (oc, nc, es) = (old.primary.count as usize, new.primary.count as usize, old.primary.esize as usize);
    let room_front = (old.primary.first_usable - old.primary.entries_lba) as usize * block / es;
    let bo = (old.primary.alt_lba - tail_lba) as usize * block;
    let room_back = bo / block - (old.backup.entries_lba - tail_lba) as usize;
    if nc < oc || nc > room_front || nc > room_back * block / es {
        return Err("the entry count shrank, or grew past the room the table reserves");
    }
    // The headers: the same bytes but the count, the entry array's CRC and the header's own CRC (both checked by `read`), and the rest of each header's block the same.
    let same_header = |o: &[u8], n: &[u8]| (0..block).all(|i| o[i] == n[i] || (16..20).contains(&i) || (80..84).contains(&i) || (88..92).contains(&i));
    if !same_header(&old_head[block..2 * block], &new_head[block..2 * block]) || !same_header(&old_tail[bo..bo + block], &new_tail[bo..bo + block]) {
        return Err("a GPT header field other than the count and the CRCs changed");
    }
    // Every other byte of both ends: the same, outside the two entry arrays as the new count lays them.
    let pa = old.primary.entries_lba as usize * block;
    let ba = (old.backup.entries_lba - tail_lba) as usize * block;
    let outside = |o: &[u8], n: &[u8], arr: usize, hdr: usize| (0..o.len()).all(|i| o[i] == n[i] || (arr..arr + nc * es).contains(&i) || (hdr..hdr + block).contains(&i));
    if !outside(old_head, new_head, pa, block) || !outside(old_tail, new_tail, ba, bo) {
        return Err("a byte of the GPT's ends outside its headers and entries changed");
    }
    // The entries, slot by slot: one userdata shrink, one empty slot become ferros, nothing else.
    let mut carve = Carve { slot: usize::MAX, ferros_first: 0, ferros_last: 0, userdata: u, userdata_last: u_last, count: nc as u32 };
    for i in 0..nc {
        // A slot past the old count is the reserved room's bytes as the old table left them.
        let o = &old_head[pa + i * es..pa + (i + 1) * es];
        let n = new.entry(i);
        if o == n || (i >= oc && n.iter().all(|&b| b == 0)) {
            continue;
        }
        if i == u {
            let last = u64_at(n, 40);
            if (0..es).any(|k| o[k] != n[k] && !(40..48).contains(&k)) || last >= u_last || last < u_first {
                return Err("userdata changed other than its last LBA made smaller");
            }
            carve.userdata_last = last;
        } else if empty(o) && o.iter().all(|&b| b == 0) && carve.slot == usize::MAX {
            let (first, last) = (u64_at(n, 32), u64_at(n, 40));
            if n[..16] != FERROS_TYPE || !name_is(n, "ferros") || n[16..32].iter().all(|&b| b == 0) || u64_at(n, 48) != 0 || n[128..].iter().any(|&b| b != 0) {
                return Err("the new entry is not a ferros partition (its type, its name, a GUID of its own, no attributes)");
            }
            carve.slot = i;
            carve.ferros_first = first;
            carve.ferros_last = last;
        } else {
            return Err("an entry other than userdata's end and the new ferros changed");
        }
    }
    // What the old table must be, checked after the differences so a change of anything else is named as such whatever the old table holds.
    if old.find("ferros").is_some() || (0..oc).any(|i| old.entry(i)[..16] == FERROS_TYPE) {
        return Err("there is a ferros partition already");
    }
    if u_last != old.primary.last_usable || (0..oc).any(|i| !empty(old.entry(i)) && u64_at(old.entry(i), 32) > u_first) {
        return Err("userdata is not the last partition, running to the last usable LBA");
    }
    if carve.slot == usize::MAX || carve.userdata_last == u_last {
        return Err("the new table carves nothing: userdata's end and a new ferros both");
    }
    // The new ferros's GUID is its own: no other entry, nor the disk, has it.
    let g = &new.entry(carve.slot)[16..32];
    if (0..nc).any(|i| i != carve.slot && &new.entry(i)[16..32] == g) || g == &new_head[block + 56..block + 72] {
        return Err("the new ferros's GUID is another's");
    }
    if carve.ferros_first <= carve.userdata_last || carve.ferros_last != old.primary.last_usable || carve.ferros_first > carve.ferros_last {
        return Err("ferros does not run from past userdata's new end to the last usable LBA");
    }
    if carve.ferros_last - carve.ferros_first + 1 < least {
        return Err("the ferros partition would be smaller than the kernel's windows need");
    }
    Ok(carve)
}

/// What an uncarve the check took does: the `ferros` slot emptied and the extent it had, userdata's slot and its new last LBA, the entry count after.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Uncarve {
    pub slot: usize,
    pub ferros_first: u64,
    pub ferros_last: u64,
    pub userdata: usize,
    pub userdata_last: u64,
    pub count: u32,
}

/// The kernel's check of an uncarve (tools/flash lib.rs `uncarve`: a device given back to Google's own table): `old_*` the table on the flash, `new_*` the table to write, as `check_carve` takes them.
/// Taken only when both tables are whole and consistent, the old has one `ferros` (its type, running to the last usable LBA) with userdata the last partition before it, and the new differs from it only by the `ferros` slot emptied, userdata's end run to the last usable LBA, the count kept or returned to ferros's slot (every slot from it up empty in the old but ferros, the bytes past the new count zero), and the CRCs; every other byte of both ends the same.
pub fn check_uncarve(block: usize, old_head: &[u8], old_tail: &[u8], new_head: &[u8], new_tail: &[u8], tail_lba: u64) -> Result<Uncarve, &'static str> {
    let old = Table::read(block, old_head, old_tail, tail_lba)?;
    if new_head.len() != old_head.len() || new_tail.len() != old_tail.len() {
        return Err("the new table's ends are not the same blocks as the old's");
    }
    let new = Table::read(block, new_head, new_tail, tail_lba)?;
    let (oc, nc, es) = (old.primary.count as usize, new.primary.count as usize, old.primary.esize as usize);
    let f = old.find("ferros").ok_or("there is no ferros partition")?;
    let u = old.find("userdata").ok_or("no userdata partition")?;
    let (f_first, f_last) = (u64_at(old.entry(f), 32), u64_at(old.entry(f), 40));
    let (u_first, u_last) = (u64_at(old.entry(u), 32), u64_at(old.entry(u), 40));
    if old.entry(f)[..16] != FERROS_TYPE || f_last != old.primary.last_usable {
        return Err("the ferros entry is not of ferros's type running to the last usable LBA");
    }
    if (0..oc).any(|i| i != f && old.entry(i)[..16] == FERROS_TYPE) {
        return Err("more than one ferros partition");
    }
    if u_last >= f_first || (0..oc).any(|i| i != f && !empty(old.entry(i)) && u64_at(old.entry(i), 32) > u_first) {
        return Err("userdata is not the last partition before ferros");
    }
    // The count: kept, or returned to ferros's slot when every old slot from it up is empty but ferros (the carve's growth undone).
    if nc != oc && !(nc == f && (f + 1..oc).all(|i| empty(old.entry(i)))) {
        return Err("the entry count changed other than back to ferros's slot");
    }
    // The headers: the same bytes but the count, the entry array's CRC and the header's own CRC, and the rest of each header's block the same.
    let bo = (old.primary.alt_lba - tail_lba) as usize * block;
    let same_header = |o: &[u8], n: &[u8]| (0..block).all(|i| o[i] == n[i] || (16..20).contains(&i) || (80..84).contains(&i) || (88..92).contains(&i));
    if !same_header(&old_head[block..2 * block], &new_head[block..2 * block]) || !same_header(&old_tail[bo..bo + block], &new_tail[bo..bo + block]) {
        return Err("a GPT header field other than the count and the CRCs changed");
    }
    // Every other byte of both ends: the same, outside the two entry arrays as the old count lays them; inside them past the new count, zero.
    let pa = old.primary.entries_lba as usize * block;
    let ba = (old.backup.entries_lba - tail_lba) as usize * block;
    let outside = |o: &[u8], n: &[u8], arr: usize, hdr: usize| {
        (0..o.len()).all(|i| {
            if (hdr..hdr + block).contains(&i) || (arr..arr + nc * es).contains(&i) {
                // The header (checked above) and the entries below the new count (checked slot by slot below).
                true
            } else if (arr + nc * es..arr + oc * es).contains(&i) {
                n[i] == 0
            } else {
                o[i] == n[i]
            }
        })
    };
    if !outside(old_head, new_head, pa, block) || !outside(old_tail, new_tail, ba, bo) {
        return Err("a byte of the GPT's ends outside its headers and entries changed, or one past the new count is not zero");
    }
    // The entries, slot by slot: userdata run to the end, ferros emptied, nothing else.
    for i in 0..nc {
        let (o, n) = (old.entry(i), new.entry(i));
        if i == u {
            if (0..es).any(|k| o[k] != n[k] && !(40..48).contains(&k)) || u64_at(n, 40) != old.primary.last_usable {
                return Err("userdata changed other than its last LBA run to the last usable LBA");
            }
        } else if i == f {
            if n.iter().any(|&b| b != 0) {
                return Err("the ferros slot is not emptied");
            }
        } else if o != n {
            return Err("an entry other than userdata's end and ferros's slot changed");
        }
    }
    Ok(Uncarve { slot: f, ferros_first: f_first, ferros_last: f_last, userdata: u, userdata_last: old.primary.last_usable, count: nc as u32 })
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec;
    use std::vec::Vec;

    const B: usize = 4096;
    /// A small disk: 2^20 blocks, entries at LBA 2 (34 of 128 bytes, room for 128 before LBA 6), the backup's 5 blocks at the end.
    const LAST: u64 = (1 << 20) - 1;
    const FIRST_USABLE: u64 = 6;
    const LAST_USABLE: u64 = LAST - 5;

    fn entry(t: [u8; 16], g: u8, first: u64, last: u64, attrs: u64, name: &str) -> Vec<u8> {
        let mut e = vec![0u8; 128];
        e[..16].copy_from_slice(&t);
        e[16..32].fill(g);
        e[32..40].copy_from_slice(&first.to_le_bytes());
        e[40..48].copy_from_slice(&last.to_le_bytes());
        e[48..56].copy_from_slice(&attrs.to_le_bytes());
        for (i, b) in name.bytes().enumerate() {
            e[56 + 2 * i] = b;
        }
        e
    }

    /// The two ends of a disk whose last partition is userdata (34 slots, all used, as Pixels ship), as `Table::read` takes them.
    fn disk() -> (Vec<u8>, Vec<u8>, u64) {
        let mut arr = Vec::new();
        let mut at = FIRST_USABLE;
        for i in 0..33u8 {
            arr.extend(entry([i + 1; 16], 0x40 + i, at, at + 7, if i == 3 { 1 << 54 } else { 0 }, if i == 0 { "persist" } else { "boot_a" }));
            at += 8;
        }
        arr.extend(entry([0xEB; 16], 0x99, at, LAST_USABLE, 0, "userdata"));
        let crc = crc32(&arr);
        let hdr = |my: u64, alt: u64, entries: u64| {
            let mut h = vec![0u8; B];
            h[..8].copy_from_slice(b"EFI PART");
            h[8..12].copy_from_slice(&0x0001_0000u32.to_le_bytes());
            h[12..16].copy_from_slice(&92u32.to_le_bytes());
            h[24..32].copy_from_slice(&my.to_le_bytes());
            h[32..40].copy_from_slice(&alt.to_le_bytes());
            h[40..48].copy_from_slice(&FIRST_USABLE.to_le_bytes());
            h[48..56].copy_from_slice(&LAST_USABLE.to_le_bytes());
            h[56..72].fill(0x5A);
            h[72..80].copy_from_slice(&entries.to_le_bytes());
            h[80..84].copy_from_slice(&34u32.to_le_bytes());
            h[84..88].copy_from_slice(&128u32.to_le_bytes());
            h[88..92].copy_from_slice(&crc.to_le_bytes());
            let c = crc32(&h[..92]);
            h[16..20].copy_from_slice(&c.to_le_bytes());
            h
        };
        let mut head = vec![0u8; FIRST_USABLE as usize * B];
        head[510] = 0x55;
        head[511] = 0xAA;
        head[B..2 * B].copy_from_slice(&hdr(1, LAST, 2));
        head[2 * B..2 * B + arr.len()].copy_from_slice(&arr);
        let tail_lba = LAST_USABLE + 1;
        let mut tail = vec![0u8; (LAST - tail_lba + 1) as usize * B];
        tail[..arr.len()].copy_from_slice(&arr);
        let n = tail.len();
        tail[n - B..].copy_from_slice(&hdr(LAST, 1, tail_lba));
        (head, tail, tail_lba)
    }

    /// The installer's own carve (tools/flash lib.rs), applied to copies of the ends.
    fn carved(head: &[u8], tail: &[u8], tail_lba: u64, userdata: u64) -> (Vec<u8>, Vec<u8>) {
        let mut g = ferros_flash::Gpt::read(B, head, tail, tail_lba).unwrap();
        g.carve(userdata).unwrap();
        let (mut h, mut t) = (head.to_vec(), tail.to_vec());
        g.apply(&mut h, &mut t, tail_lba);
        (h, t)
    }

    #[test]
    fn the_installers_carve_is_taken() {
        let (h, t, tl) = disk();
        let (nh, nt) = carved(&h, &t, tl, 1 << 30);
        let c = check_carve(B, &h, &t, &nh, &nt, tl, 1 << 16).unwrap();
        assert_eq!(c.slot, 34, "the full table grows by a slot");
        assert_eq!(c.count, 64);
        assert_eq!(c.ferros_last, LAST_USABLE);
        assert!(c.ferros_first > c.userdata_last);
        // Too small for the kernel: refused.
        assert!(check_carve(B, &h, &t, &nh, &nt, tl, 1 << 20).is_err());
    }

    #[test]
    fn the_same_table_carves_nothing() {
        let (h, t, tl) = disk();
        assert!(check_carve(B, &h, &t, &h, &t, tl, 1).is_err());
    }

    #[test]
    fn a_second_carve_is_refused() {
        let (h, t, tl) = disk();
        let (nh, nt) = carved(&h, &t, tl, 1 << 30);
        assert_eq!(check_carve(B, &nh, &nt, &nh, &nt, tl, 1), Err("there is a ferros partition already"));
    }

    /// Any other entry changed, with every CRC made right again: refused.
    #[test]
    fn another_entry_changed_is_refused() {
        let (h, t, tl) = disk();
        let (nh, nt) = carved(&h, &t, tl, 1 << 30);
        for (at, what) in [(0usize, "the type"), (16, "the GUID"), (32, "the first LBA"), (40, "the last LBA"), (48 + 6, "the attributes"), (56, "the name")] {
            let mut g = ferros_flash::Gpt::read(B, &nh, &nt, tl).unwrap();
            g.entries[3].raw[at] ^= 1;
            let (mut h2, mut t2) = (nh.clone(), nt.clone());
            g.apply(&mut h2, &mut t2, tl);
            assert_eq!(check_carve(B, &h, &t, &h2, &t2, tl, 1), Err("an entry other than userdata's end and the new ferros changed"), "{what}");
        }
    }

    #[test]
    fn userdata_moved_or_grown_is_refused() {
        let (h, t, tl) = disk();
        let (nh, nt) = carved(&h, &t, tl, 1 << 30);
        let u = 33;
        for (at, delta) in [(32usize, 1u8), (16, 1)] {
            let mut g = ferros_flash::Gpt::read(B, &nh, &nt, tl).unwrap();
            g.entries[u].raw[at] ^= delta;
            let (mut h2, mut t2) = (nh.clone(), nt.clone());
            g.apply(&mut h2, &mut t2, tl);
            assert!(check_carve(B, &h, &t, &h2, &t2, tl, 1).is_err(), "byte {at}");
        }
    }

    #[test]
    fn a_header_field_or_the_mbr_changed_is_refused() {
        let (h, t, tl) = disk();
        let (nh, nt) = carved(&h, &t, tl, 1 << 30);
        // The disk GUID, CRC made right.
        let mut g = ferros_flash::Gpt::read(B, &nh, &nt, tl).unwrap();
        g.primary.disk_guid[0] ^= 1;
        g.backup.disk_guid[0] ^= 1;
        let (mut h2, mut t2) = (nh.clone(), nt.clone());
        g.apply(&mut h2, &mut t2, tl);
        assert!(check_carve(B, &h, &t, &h2, &t2, tl, 1).is_err());
        // The protective MBR.
        let mut h3 = nh.clone();
        h3[446] ^= 1;
        assert_eq!(check_carve(B, &h, &t, &h3, &nt, tl, 1), Err("a byte of the GPT's ends outside its headers and entries changed"));
        // A torn table (a CRC wrong).
        let mut h4 = nh.clone();
        h4[2 * B + 5] ^= 1;
        assert!(check_carve(B, &h, &t, &h4, &nt, tl, 1).is_err());
    }

    #[test]
    fn a_ferros_entry_not_as_the_rule_has_it_is_refused() {
        let (h, t, tl) = disk();
        let (nh, nt) = carved(&h, &t, tl, 1 << 30);
        for (at, what) in [(0usize, "type"), (48, "attributes"), (58, "name"), (40, "last LBA")] {
            let mut g = ferros_flash::Gpt::read(B, &nh, &nt, tl).unwrap();
            g.entries[34].raw[at] ^= 1;
            let (mut h2, mut t2) = (nh.clone(), nt.clone());
            g.apply(&mut h2, &mut t2, tl);
            assert!(check_carve(B, &h, &t, &h2, &t2, tl, 1).is_err(), "{what}");
        }
    }

    /// The installer's uncarve (tools/flash lib.rs), applied to copies of the ends.
    fn uncarved(head: &[u8], tail: &[u8], tail_lba: u64) -> (Vec<u8>, Vec<u8>) {
        let mut g = ferros_flash::Gpt::read(B, head, tail, tail_lba).unwrap();
        g.uncarve().unwrap();
        let (mut h, mut t) = (head.to_vec(), tail.to_vec());
        g.apply(&mut h, &mut t, tail_lba);
        (h, t)
    }

    #[test]
    fn the_installers_uncarve_is_taken() {
        let (h, t, tl) = disk();
        let (ch, ct) = carved(&h, &t, tl, 1 << 30);
        let (uh, ut) = uncarved(&ch, &ct, tl);
        assert!(uh == h && ut == t, "the uncarve gives back the original ends");
        let u = check_uncarve(B, &ch, &ct, &uh, &ut, tl).unwrap();
        assert_eq!((u.slot, u.count, u.userdata, u.userdata_last, u.ferros_last), (34, 34, 33, LAST_USABLE, LAST_USABLE));
        // The count kept (64), ferros's slot emptied: taken too.
        let mut g = ferros_flash::Gpt::read(B, &ch, &ct, tl).unwrap();
        let f = g.find("ferros").unwrap();
        let ud = g.find("userdata").unwrap();
        g.entries[ud].set_last(LAST_USABLE);
        g.entries[f].raw.fill(0);
        let (mut kh, mut kt) = (ch.clone(), ct.clone());
        g.apply(&mut kh, &mut kt, tl);
        assert_eq!(check_uncarve(B, &ch, &ct, &kh, &kt, tl).unwrap().count, 64);
    }

    #[test]
    fn an_uncarve_not_as_the_rule_has_it_is_refused() {
        let (h, t, tl) = disk();
        let (ch, ct) = carved(&h, &t, tl, 1 << 30);
        // No ferros on the flash: refused.
        assert_eq!(check_uncarve(B, &h, &t, &h, &t, tl), Err("there is no ferros partition"));
        // The same table: ferros not emptied.
        assert!(check_uncarve(B, &ch, &ct, &ch, &ct, tl).is_err());
        // Another entry changed with every CRC made right, userdata short of the end, or ferros left: refused.
        for what in ["another", "short", "ferros kept"] {
            let mut g = ferros_flash::Gpt::read(B, &ch, &ct, tl).unwrap();
            g.uncarve().unwrap();
            match what {
                "another" => g.entries[3].raw[48 + 6] ^= 1,
                "short" => {
                    let u = g.find("userdata").unwrap();
                    g.entries[u].set_last(LAST_USABLE - 1)
                }
                _ => {
                    let c = ferros_flash::Gpt::read(B, &ch, &ct, tl).unwrap();
                    g.entries.push(c.entries[34].clone());
                    g.primary.count = 35;
                    g.backup.count = 35;
                }
            }
            let (mut h2, mut t2) = (ch.clone(), ct.clone());
            g.apply(&mut h2, &mut t2, tl);
            assert!(check_uncarve(B, &ch, &ct, &h2, &t2, tl).is_err(), "{what}");
        }
        // The protective MBR.
        let (uh, ut) = uncarved(&ch, &ct, tl);
        let mut h3 = uh.clone();
        h3[446] ^= 1;
        assert!(check_uncarve(B, &ch, &ct, &h3, &ut, tl).is_err());
        // A carve is not an uncarve, nor the other way round.
        assert!(check_carve(B, &ch, &ct, &uh, &ut, tl, 1).is_err());
        assert!(check_uncarve(B, &h, &t, &ch, &ct, tl).is_err());
    }

    /// The real tables (tools/ferros-bridge `part gpt` of LU 0, kept under keys/<device>/, never in the repo): `FERROS_GPT=<primary> <backup>`. The installer's carve of a table with no ferros is taken; of one with ferros, refused.
    #[test]
    #[ignore]
    fn a_real_table() {
        let v = std::env::var("FERROS_GPT").unwrap();
        let mut p = v.split(' ');
        let head = std::fs::read(p.next().unwrap()).unwrap();
        let tail = std::fs::read(p.next().unwrap()).unwrap();
        let h = header(&head[B..2 * B]).unwrap();
        let tl = h.last_usable + 1;
        let t = Table::read(B, &head, &tail, tl).unwrap();
        std::println!("count {} first usable {} last usable {} ferros {:?}", t.primary.count, h.first_usable, h.last_usable, t.find("ferros"));
        if let Some(f) = t.find("ferros") {
            assert_eq!(check_carve(B, &head, &tail, &head, &tail, tl, 1), Err("there is a ferros partition already"));
            // The table as it was before its carve (ferros's slot emptied, userdata to the end again), carved again by the installer: taken, and ferros lands where it is today.
            let mut g = ferros_flash::Gpt::read(B, &head, &tail, tl).unwrap();
            let u = g.find("userdata").unwrap();
            let was = (g.entries[f].first(), g.entries[u].last());
            g.entries[f].raw.fill(0);
            g.entries[u].set_last(h.last_usable);
            let (mut bh, mut bt) = (head.clone(), tail.clone());
            g.apply(&mut bh, &mut bt, tl);
            let ud = (was.1 - g.entries[u].first() + 1) * B as u64;
            let (nh, nt) = carved(&bh, &bt, tl, ud);
            let c = check_carve(B, &bh, &bt, &nh, &nt, tl, 1).unwrap();
            std::println!("re-carved: {c:?}; today ferros starts at A#{}", was.0);
            // The installer's uncarve of today's table: taken, and the table before its carve.
            let (uh, ut) = uncarved(&head, &tail, tl);
            std::println!("uncarved: {:?}", check_uncarve(B, &head, &tail, &uh, &ut, tl).unwrap());
            let back = Table::read(B, &uh, &ut, tl).unwrap();
            assert!(back.find("ferros").is_none());
        } else {
            let (nh, nt) = carved(&head, &tail, tl, 1 << 30);
            std::println!("{:?}", check_carve(B, &head, &tail, &nh, &nt, tl, 1).unwrap());
        }
    }
}
