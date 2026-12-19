//! The page's board: what the kernel's logic files ask of board.rs, answered for a browser page, which is none of the device boards.

pub fn akita() -> bool {
    false
}

pub fn komodo() -> bool {
    false
}

/// The kernel stays on the core it started on: a page has no big core to move to.
pub fn x3() -> bool {
    false
}

pub fn big() -> usize {
    0
}

/// The boot's probes are marks a device leaves for a boot that died; a page's boot says itself on the console.
pub fn probe(_n: u32) {}

pub fn probe_log(_n: u32) {}

/// The reload word's board bit (board.rs): no reload reaches a page, and the name stands for the service loop's reading of its start word.
pub const RELOAD_AKITA: u64 = 1 << 63;
