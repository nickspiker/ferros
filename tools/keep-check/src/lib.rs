//! The kernel's kept copy for its own restart on the host: kernel/src/keep.rs itself, tested.
//! `cargo test --manifest-path tools/keep-check/Cargo.toml`.

#[path = "../../../kernel/src/keep.rs"]
pub mod keep;

#[cfg(test)]
mod tests {
    use super::keep::*;

    /// The heap's second region less a block, as restart.rs `room` gives it today, and its base.
    const ROOM: usize = (10 << 20) - BLOCK;
    const BASE: usize = 0x8260_0000;
    /// A production build's image (text, read-only data, data) and lengths like the Pro's tree and bootconfig.
    const IMAGE: usize = 0x1D_CAC0;
    const TREE: usize = 0x5_1234;
    const BOOTCONFIG: usize = 0xB37 + TRAILER;

    fn record(l: &Layout, generation: u64, armed: u64) -> [u64; WORDS] {
        [MAGIC, l.image_len as u64, l.tree_len as u64, l.bootconfig_len as u64, generation, armed]
    }

    #[test]
    fn pieces_lie_apart_on_pages_inside_whole_blocks() {
        let l = layout(IMAGE, TREE, BOOTCONFIG);
        assert_eq!(l.image, PAGE);
        assert!(l.tree >= l.image + l.image_len && l.tree % PAGE == 0);
        assert!(l.bootconfig >= l.tree + l.tree_len && l.bootconfig % PAGE == 0);
        // The tree is copied eight bytes a load: its last word stays inside its own pages.
        assert!(l.tree + l.tree_len.div_ceil(8) * 8 <= l.bootconfig);
        assert!(l.total >= l.bootconfig + l.bootconfig_len && l.total % BLOCK == 0);
        assert_eq!(l.total, 2 * BLOCK);
        // The tree's place does not depend on the bootconfig's length (restart.rs writes the tree before it knows it).
        assert_eq!(layout(IMAGE, TREE, TRAILER).tree, l.tree);
    }

    #[test]
    fn a_record_reads_back_as_its_layout() {
        let l = layout(IMAGE, TREE, BOOTCONFIG);
        assert_eq!(read(&record(&l, 0, 0), ROOM), Some(l));
    }

    #[test]
    fn a_torn_or_foreign_record_is_none() {
        let l = layout(IMAGE, TREE, BOOTCONFIG);
        let good = record(&l, 0, 0);
        let with = |k: usize, v: u64| {
            let mut r = good;
            r[k] = v;
            r
        };
        assert_eq!(read(&[0; WORDS], ROOM), None);
        assert_eq!(read(&with(W_MAGIC, MAGIC ^ 1), ROOM), None);
        assert_eq!(read(&with(W_IMAGE, 0), ROOM), None);
        assert_eq!(read(&with(W_IMAGE, IMAGE as u64 + 4), ROOM), None);
        assert_eq!(read(&with(W_IMAGE, u64::MAX & !7), ROOM), None);
        assert_eq!(read(&with(W_TREE, 39), ROOM), None);
        assert_eq!(read(&with(W_TREE, u64::MAX), ROOM), None);
        assert_eq!(read(&with(W_BOOTCONFIG, TRAILER as u64), ROOM), None);
        assert_eq!(read(&with(W_BOOTCONFIG, u64::MAX), ROOM), None);
        // Each length inside the room, the whole past it.
        assert_eq!(read(&with(W_TREE, (ROOM - PAGE) as u64), ROOM), None);
        // A room smaller than the copy.
        assert_eq!(read(&good, BLOCK), None);
    }

    #[test]
    fn only_the_armed_record_and_its_own_tree_are_a_restart() {
        let l = layout(IMAGE, TREE, BOOTCONFIG);
        let tree = (BASE + l.tree) as u64;
        assert_eq!(warm(&record(&l, 3, 1), BASE, ROOM, tree), Some(3));
        // Not armed: a boot after a reset, the copy still in DRAM.
        assert_eq!(warm(&record(&l, 3, 0), BASE, ROOM, tree), None);
        // Armed and never entered (the hand-over died), then the bootloader's boot with its own tree, or a RELOAD's tag, or no tree.
        assert_eq!(warm(&record(&l, 3, 1), BASE, ROOM, 0xF800_0000), None);
        assert_eq!(warm(&record(&l, 3, 1), BASE, ROOM, tree | 1), None);
        assert_eq!(warm(&record(&l, 3, 1), BASE, ROOM, 0), None);
        // Any other word than 1 is not armed.
        assert_eq!(warm(&record(&l, 3, 2), BASE, ROOM, tree), None);
        let mut torn = record(&l, 3, 1);
        torn[W_MAGIC] = 0;
        assert_eq!(warm(&torn, BASE, ROOM, tree), None);
    }

    fn tail(size: u32) -> [u8; TRAILER] {
        let mut t = [0u8; TRAILER];
        t[..4].copy_from_slice(&size.to_le_bytes());
        t[8..].copy_from_slice(b"#BOOTCONFIG\n");
        t
    }

    #[test]
    fn a_bootconfig_is_its_text_and_trailer() {
        assert_eq!(bootconfig_len(&tail(0xB37), 0x8900_0000), Some(0xB37 + TRAILER));
        assert_eq!(bootconfig_len(&tail(BOOTCONFIG_TEXT_MOST as u32), 0x8900_0000), Some(BOOTCONFIG_TEXT_MOST + TRAILER));
        assert_eq!(bootconfig_len(&tail(0), 0x8900_0000), None);
        assert_eq!(bootconfig_len(&tail(BOOTCONFIG_TEXT_MOST as u32 + 1), 0x8900_0000), None);
        // A text longer than the initrd below its trailer.
        assert_eq!(bootconfig_len(&tail(0x100), 0x100 + TRAILER - 1), None);
        assert_eq!(bootconfig_len(&tail(0x100), 0x100 + TRAILER), Some(0x100 + TRAILER));
        assert_eq!(bootconfig_len(&tail(0x100), TRAILER - 1), None);
        let mut not = tail(0x100);
        not[19] = b' ';
        assert_eq!(bootconfig_len(&not, 0x8900_0000), None);
    }

    #[test]
    fn a_cell_takes_what_fits_it() {
        let mut one = [0u8; 4];
        assert!(cell_put(&mut one, 0x8266_1B4B));
        assert_eq!(one, [0x82, 0x66, 0x1B, 0x4B]);
        assert!(!cell_put(&mut one, 0x1_0000_0000));
        assert_eq!(one, [0x82, 0x66, 0x1B, 0x4B]);
        let mut two = [0u8; 8];
        assert!(cell_put(&mut two, 0xA_FFD0_0000));
        assert_eq!(two, [0, 0, 0, 0x0A, 0xFF, 0xD0, 0, 0]);
        assert!(!cell_put(&mut [0u8; 3], 1));
        assert!(!cell_put(&mut [0u8; 12], 1));
    }
}
