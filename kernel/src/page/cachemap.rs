//! The page's memory map: what the kernel's logic files ask of cachemap.rs, answered for a browser page.
//! The device's file writes translation tables: a region's frames sit wherever the pool had them and the tables put them side by side at the region's address, read-only for one program and writable for another. A page has one memory and no tables: an address is the place itself.
//! So here a place is mapped by being that place. Every name takes what the device's takes and keeps only a record of it (`MAP`, which frame the kernel said goes where), and the protections (read-only, no-execute, guard pages) are nothing, since a demo ships only its own programs (owner, 2026-12-18: "the rules are for production builds").
//! What the kernel's region code must still do for a page, and does not yet: take the frame that is at the address it maps, so the record is always the identity. Until then a region whose frame is elsewhere says so on the console once.
//!
//! The windows are the device's names at addresses a 32-bit memory has room for. The device's own hardware windows (the modem's, the USB's, the audio processor's, the GPU's registers) are empty, as cachemap.rs already has them for a board without one.

use core::sync::atomic::{AtomicUsize, Ordering};

const MIB2: usize = 1 << 21;
const GIB: usize = 1 << 30;

/// The frame pool: every 2 MiB frame from here up is the pool's, the windows below among them by address.
pub const POOL: (usize, usize) = (0x0800_0000, 0xF000_0000);
pub const POOL_LAYERS: (usize, usize) = (0, 0);
pub const POOL_BIG: (usize, usize) = (0, 0);
pub const POOL_SURF: (usize, usize) = (0, 0);

pub const MODEM_WINDOWS: [(usize, usize); 4] = [(0, 0); 4];
pub const USB_DMA: (usize, usize) = (0, 0);
pub const DMA_POOL: (usize, usize) = (0, 0);
pub const GPU_REGS: (usize, usize) = (0, 0);
pub const GPU_MEM: (usize, usize) = (0, 0);
pub const AOC_IPC: (usize, usize) = (0, 0);
pub const AOC_PLAY_LO: (usize, usize) = (0, 0);
pub const AOC_PLAY_HI: (usize, usize) = (0, 0);
pub const AOC_CAPTURE: (usize, usize) = (0, 0);
pub const AOC_HEAPS: (usize, usize) = (0, 0);

/// The display server's own memory, the device's sizes.
pub const DISPLAY_FB: (usize, usize) = (0x0800_0000, 0x0A00_0000);
pub const DISPLAY_HEAP: (usize, usize) = (0x0A00_0000, 0x0C00_0000);
pub const DISPLAY_PHASES: (usize, usize) = (0x0C00_0000, 0x1000_0000);
pub const DISPLAY_SPRITES: (usize, usize) = (0x1000_0000, 0x1400_0000);
pub const DISPLAY_CANVAS: (usize, usize) = (0x1400_0000, 0x1600_0000);

/// The mailboxes: a frame each, and the view of each for its readers.
pub const MBOXES: usize = ferros_mailbox::NAMES.len();
pub const MBOX_VA: (usize, usize) = (0x1600_0000, 0x1600_0000 + MBOXES * MIB2);
pub const MBOX_VIEW_VA: (usize, usize) = (0x1800_0000, 0x1800_0000 + MBOXES * MIB2);

/// The surfaces: the device's sixteen slots of 32 MiB.
pub const SURFACE_SIZE: usize = 32 << 20;
pub const SURFACE_PORCH: usize = 64;
pub const SURFACE_SLOTS: usize = 16;
pub const SURF_VA: (usize, usize) = (0x2000_0000, 0x2000_0000 + SURFACE_SLOTS * SURFACE_SIZE);

/// The pucks: the device's sixteen slots of 64 MiB.
pub const PUCK_SIZE: usize = 64 << 20;
pub const PUCK_SLOTS: usize = 16;
pub const PUCK_VA: (usize, usize) = (0x4000_0000, 0x4000_0000 + PUCK_SLOTS * PUCK_SIZE);

/// The GPU blocks: sixteen slots as on the device, each a sixteenth of the device's most so they fit.
pub const GPU_BLOCK_MOST: usize = 32 << 20;
pub const GPU_BLOCK_SLOTS: usize = 16;
pub const GPUB_VA: (usize, usize) = (0x8000_0000, 0x8000_0000 + GPU_BLOCK_SLOTS * GPU_BLOCK_MOST);

/// The camera: no camera on a page; the windows stand, small, for what is sized by them.
pub const CAM_VA: (usize, usize) = (0xA000_0000, 0xA020_0000);
pub const CAM_VIEW_VA: (usize, usize) = (0xA020_0000, 0xA040_0000);

/// The programs' own windows (process.rs `arcs`).
pub const ARC_VA: (usize, usize) = (0xB000_0000, 0xF000_0000);

/// The shared regions: one pool and its view.
pub const SHARE_VA: (usize, usize) = (0xA040_0000, 0xA040_0000);
pub const SHARE_POOL_MOST: usize = GIB;
pub const SHARE_POOLS: usize = 0;

/// Which frame the kernel said goes at each 2 MiB place (0: none), and an arc's table word for each (0: none).
static MAP: [AtomicUsize; 1 << 11] = [const { AtomicUsize::new(0) }; 1 << 11];
static SLOT: [AtomicUsize; 1 << 11] = [const { AtomicUsize::new(0) }; 1 << 11];
static ELSEWHERE: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

fn put(va: usize, pa: usize) {
    MAP[va / MIB2].store(pa, Ordering::Relaxed);
    if pa != 0 && pa != va && !ELSEWHERE.swap(true, Ordering::Relaxed) {
        crate::platform::pstore(b"ferros: page: a region's frame is not at the region's own address; a page cannot put it there\n");
    }
}

/// A page has no host and guest levels: programs and the kernel share the one memory, as the device's do under its host mode.
pub fn vhe() -> bool {
    true
}

/// No tables to make ready.
pub fn tables_ready(_lo: usize, _hi: usize) -> bool {
    true
}

pub fn map_slot(va: usize, pa: usize, table: usize, _usable: usize) {
    put(va, pa);
    SLOT[va / MIB2].store(table, Ordering::Relaxed);
}

pub fn slot_table(va: usize) -> Option<usize> {
    let t = SLOT[va / MIB2].load(Ordering::Relaxed);
    (t != 0).then_some(t)
}

pub fn set_slot(va: usize, table: usize) {
    SLOT[va / MIB2].store(table, Ordering::Relaxed);
    if table == 0 {
        put(va, 0);
    }
}

pub fn retable(_from: usize, to: usize, pa: usize) {
    let _ = (to, pa);
}

/// Nothing caches a translation: these are nothing.
pub fn mapped() {}

pub fn unmapped(_va: usize, _len: usize) {}

pub fn surface_unmapped(_va: usize, _len: usize) {}

/// The protections of a program's own pages: nothing on a page.
pub fn pages_open(_va: usize, _len: usize, _open: bool) {}

pub fn grants_page(_base: usize, _writable: bool) {}

pub fn guard_pages(_base: usize, _len: usize) {}

pub fn page_guard(_va: usize) -> Option<u64> {
    None
}

pub fn page_unguard(_va: usize, _attrs: u64) -> bool {
    false
}

pub fn set_arc_wx(_base: usize, _size: usize, _exec_start: usize, _exec_end: usize, _native: bool, _guarded: bool) {}

/// A program's code is the page's own module, not bytes in memory: nothing to make executable.
pub fn sync_code(_addr: usize, _len: usize) {}

pub fn sync_exec(_va: usize, _len: usize) {}

pub fn mbox_map(k: usize, pa: usize) {
    put(MBOX_VA.0 + k * MIB2, pa);
}

pub fn surface_map(va: usize, pa: usize) {
    put(va, pa);
}

pub fn puck_map(va: usize, pa: usize) {
    put(va, pa);
}

pub fn gpub_map(va: usize, pa: usize) {
    put(va, pa);
}

pub fn cam_map(va: usize, pa: Option<usize>) {
    put(va, pa.unwrap_or(0));
}

pub fn cam_view_map(_va: usize, _pa: usize, _cached: bool) {}

pub fn share_map(va: usize, pa: usize) -> bool {
    put(va, pa);
    true
}

pub fn share_view_map(_va: usize, _pa: usize) -> bool {
    true
}

/// The kernel heap's window: the frame said to be at `va`, and that record changed.
pub fn kheap_map(va: usize, pa: Option<usize>) {
    put(va, pa.unwrap_or(0));
}

pub fn kheap_pa(va: usize) -> usize {
    MAP[va / MIB2].load(Ordering::Relaxed)
}

/// A frame lent to the page's GPU service and taken back: the one memory is the service's too.
pub fn frame_service(_pa: usize, _on: bool) {}

/// Every address of the page's memory is ordinary memory the kernel may read.
pub fn own_normal(_pa: usize) -> bool {
    true
}

/// The kernel's own memory, for the census's classes: everything under the pool.
pub fn window() -> (usize, usize) {
    (0, POOL.0)
}
