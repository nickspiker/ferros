//! What the kernel keeps of itself for a restart with no bootloader (restart.rs) on a boot no hv kept anything for: how the kept copy is laid out, what its record says, and how the device tree's initrd words are re-pointed.
//! Arithmetic and byte slices only, no hardware and nothing of the kernel's, so the host test runs this file as it is (tools/keep-check).
//! The copy is one run of memory: page 0 the record, then the image as the bootloader loaded it (text, read-only data, and the data as it was before the first write), the device tree, and the bootconfig with its trailer, each from a page's start, the whole rounded up to the map's 2 MiB block so it can be sealed read-only.
//! Nothing here is a preset size: every length is the thing's own (the linker's for the image, the tree's header for the tree, the trailer's for the bootconfig), and the one bound is the room the caller really has.

/// The record's first word: "FERROSKN".
pub const MAGIC: u64 = u64::from_le_bytes(*b"FERROSKN");
/// A page, and the 2 MiB block the kernel's map is cut in (cachemap.rs).
pub const PAGE: usize = 1 << 12;
pub const BLOCK: usize = 1 << 21;
/// The bootconfig's trailer: the text's size and checksum (u32 LE each), then "#BOOTCONFIG\n".
pub const TRAILER: usize = 20;
/// The most a bootconfig's text may be, the bound every reader of it holds (modem.rs `bootconfig`, slot.rs).
pub const BOOTCONFIG_TEXT_MOST: usize = 1 << 16;
/// A device tree's header, the least a tree is.
pub const TREE_LEAST: usize = 40;

/// The record's words, from word 0: the magic, the image's length, the device tree's, the bootconfig's (text and trailer), the restarts this power-on has taken from this copy, and whether a restart is on its way (1 between the old kernel's last step and the new one's entry, else 0).
pub const W_MAGIC: usize = 0;
pub const W_IMAGE: usize = 1;
pub const W_TREE: usize = 2;
pub const W_BOOTCONFIG: usize = 3;
pub const W_GENERATION: usize = 4;
pub const W_ARMED: usize = 5;
pub const WORDS: usize = 6;

/// Where each piece lies from the copy's start, and the whole.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Layout {
    pub image: usize,
    pub image_len: usize,
    pub tree: usize,
    pub tree_len: usize,
    pub bootconfig: usize,
    pub bootconfig_len: usize,
    pub total: usize,
}

fn up(n: usize, to: usize) -> usize {
    (n + to - 1) & !(to - 1)
}

/// The layout for these three lengths.
pub fn layout(image_len: usize, tree_len: usize, bootconfig_len: usize) -> Layout {
    let image = PAGE;
    let tree = up(image + image_len, PAGE);
    let bootconfig = up(tree + tree_len, PAGE);
    Layout { image, image_len, tree, tree_len, bootconfig, bootconfig_len, total: up(bootconfig + bootconfig_len, BLOCK) }
}

/// The layout a record names, when the record is whole and its copy lies inside `room` bytes.
pub fn read(rec: &[u64; WORDS], room: usize) -> Option<Layout> {
    if rec[W_MAGIC] != MAGIC {
        return None;
    }
    let (image_len, tree_len, bootconfig_len) = (rec[W_IMAGE] as usize, rec[W_TREE] as usize, rec[W_BOOTCONFIG] as usize);
    // WHY: these words are read out of DRAM at entry, before anything is known of who wrote them, and they size the copy over the running kernel; each is held to the room first so the sums below cannot wrap.
    // PROOF: a torn or foreign record with a length past the room would have the copy stub read past the kept copy into the heap, and the image's length is its loop's count, which must be a whole number of 8-byte words and not zero (service.rs `ferros_reload_stub`).
    if image_len == 0 || image_len % 8 != 0 || image_len > room || tree_len < TREE_LEAST || tree_len > room || bootconfig_len <= TRAILER || bootconfig_len > room {
        return None;
    }
    let l = layout(image_len, tree_len, bootconfig_len);
    if l.total > room {
        return None;
    }
    Some(l)
}

/// Whether an entry with `x0` is a restart this record sent on its way: the record whole, armed, and `x0` the kept device tree's own address, which no bootloader passes (the copy lies in memory the kernel takes for its heap, and the bootloader's tree is read long after the heap has it).
/// The restarts taken so far, this one included, when it is.
pub fn warm(rec: &[u64; WORDS], base: usize, room: usize, x0: u64) -> Option<u64> {
    let l = read(rec, room)?;
    if rec[W_ARMED] != 1 || x0 != (base + l.tree) as u64 {
        return None;
    }
    Some(rec[W_GENERATION])
}

/// The bootconfig's whole length (its text and trailer) from the 20 bytes that end the initrd at `end`; None when they are not a bootconfig's.
pub fn bootconfig_len(tail: &[u8; TRAILER], end: usize) -> Option<usize> {
    if &tail[8..] != b"#BOOTCONFIG\n" {
        return None;
    }
    let size = u32::from_le_bytes([tail[0], tail[1], tail[2], tail[3]]) as usize;
    // WHY: the size is the bootloader's word, external input, and it sizes a copy that reads downward from the initrd's end.
    // PROOF: a size past the initrd's own end would read below address 0's side of it, and one past the readers' bound is no bootconfig any of them takes.
    if size == 0 || size > BOOTCONFIG_TEXT_MOST || end < TRAILER || size > end - TRAILER {
        return None;
    }
    Some(size + TRAILER)
}

/// A device tree address value (big endian, one cell or two) set to `v`; false when the value is neither width, or is one cell and `v` does not fit it.
pub fn cell_put(cell: &mut [u8], v: u64) -> bool {
    match cell.len() {
        // WHY the range: one cell holds 32 bits, and an address cut to them would point the readers somewhere else.
        4 if v <= u32::MAX as u64 => {
            cell.copy_from_slice(&(v as u32).to_be_bytes());
            true
        }
        8 => {
            cell.copy_from_slice(&v.to_be_bytes());
            true
        }
        _ => false,
    }
}
