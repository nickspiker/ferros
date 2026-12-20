//! The page's memory map: what the kernel's logic files ask of cachemap.rs, answered for a browser page.
//! The device's file writes translation tables: a region's frames sit wherever the pool had them and the tables put them side by side at the region's address, read-only for one program and writable for another. A page has one memory and no tables: an address is the place itself.
//! So here a frame is a count of 2 MiB and nothing more until a window takes it, and from then it is that window's place (`bound`; frames.rs `pa` answers with it). The kernel's own code is unchanged by this: it takes a frame, maps it, and whatever it later reads of the frame's address (a mailbox's words, the list of frames it tells the GPU service) is the place the bytes are.
//! A place a frame leaves is marked (`DIRTY`) and zeroed when the next frame comes to it, which is what the device's wipe of a frame given back amounts to for whoever maps there next.
//! One frame at a second place while it is still at its first (the blank frame under every surface slot nobody holds) is a place that reads as nothing: zeroed if marked, and no frame's.
//! The protections (read-only, no-execute, guard pages) are nothing, since a demo ships only its own programs (owner, 2026-12-18: "the rules are for production builds").
//!
//! The windows are the device's names at addresses a 32-bit memory has room for. The device's own hardware windows (the modem's, the USB's, the audio processor's, the GPU's registers) are empty, as cachemap.rs already has them for a board without one.
//! The memory, in order: the kernel's own part under 128 MiB (its image, its cores' stacks, its heap's start); the frames' table words; the display server's windows; a gap from 256 to 512 MiB where the devices' registers are on the boards, which a page plays as memory; then the surfaces, the pucks, the GPU blocks, the display's larger windows, the mailboxes, and the programs' own windows to the end.

use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

const MIB2: usize = 1 << 21;
const GIB: usize = 1 << 30;

/// The frame pool as a count: every 2 MiB from the kernel's part to the memory's end, whichever window comes to hold it.
pub const POOL: (usize, usize) = (0x0800_0000, 0xF000_0000);
pub const POOL_LAYERS: (usize, usize) = (0, 0);
pub const POOL_BIG: (usize, usize) = (0, 0);
pub const POOL_SURF: (usize, usize) = (0, 0);
/// The frames' table words (frames.rs `table`): 4 KiB a frame, which the kernel zeroes as a frame is given back and nothing reads.
pub const TABLES: (usize, usize) = (0x0800_0000, 0x0880_0000);
const _: () = assert!((POOL.1 - POOL.0) / MIB2 * (1 << 12) <= TABLES.1 - TABLES.0, "the table words' place holds one for every frame");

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
pub const DISPLAY_FB: (usize, usize) = (0x0880_0000, 0x0A80_0000);
pub const DISPLAY_HEAP: (usize, usize) = (0x0A80_0000, 0x0C80_0000);
pub const DISPLAY_CANVAS: (usize, usize) = (0x0C80_0000, 0x0E80_0000);
pub const DISPLAY_PHASES: (usize, usize) = (0x9000_0000, 0x9400_0000);
pub const DISPLAY_SPRITES: (usize, usize) = (0x9400_0000, 0x9800_0000);

/// The devices' registers on the boards lie from 256 to 512 MiB: no window is there, and what a program reads or writes of a register is that word of the page's memory, which the page plays.
pub const REGISTERS: (usize, usize) = (0x1000_0000, 0x2000_0000);

/// The mailboxes: a frame each. The readers' view of one is the same place, since a page cannot show one frame at two addresses.
pub const MBOXES: usize = ferros_mailbox::NAMES.len();
pub const MBOX_VA: (usize, usize) = (0x9900_0000, 0x9900_0000 + MBOXES * MIB2);
pub const MBOX_VIEW_VA: (usize, usize) = MBOX_VA;
const _: () = assert!(MBOX_VA.1 <= ARC_VA.0, "the mailboxes end before the programs' windows begin");

/// The surfaces: slots of the device's 32 MiB, eight of them where a device has sixteen (process.rs `DMA` lists as many), so the programs' windows have the addresses the other eight would take.
pub const SURFACE_SIZE: usize = 32 << 20;
pub const SURFACE_PORCH: usize = 64;
pub const SURFACE_SLOTS: usize = 8;
pub const SURF_VA: (usize, usize) = (0x2000_0000, 0x2000_0000 + SURFACE_SLOTS * SURFACE_SIZE);

/// The pucks: the device's sixteen slots, each half the device's 64 MiB of addresses so the GPU blocks fit after them. A square that asks past its slot is refused more, as on a device.
pub const PUCK_SIZE: usize = 32 << 20;
pub const PUCK_SLOTS: usize = 16;
pub const PUCK_VA: (usize, usize) = (0x3000_0000, 0x3000_0000 + PUCK_SLOTS * PUCK_SIZE);

/// The GPU blocks: four slots of 256 MiB of addresses, where a device has sixteen of 512 (process.rs `DMA` lists as many): the display's, the attest screen's, wallgen's and one more.
/// The display's block grows with its raster, and 256 MiB holds it up to a glass of 1080 by 2160, which is the largest the page makes (web/alumina/index.html `WIDEST`; owner, 2026-12-20: "Fine by me if you want to restrict it to 1080x2160").
pub const GPU_BLOCK_MOST: usize = 256 << 20;
pub const GPU_BLOCK_SLOTS: usize = 4;
pub const GPUB_VA: (usize, usize) = (0x5000_0000, 0x5000_0000 + GPU_BLOCK_SLOTS * GPU_BLOCK_MOST);
const _: () = assert!(SURF_VA.1 <= PUCK_VA.0 && PUCK_VA.1 <= GPUB_VA.0 && GPUB_VA.1 <= DISPLAY_PHASES.0, "the pucks, the GPU blocks and the display's larger windows follow one another");

/// The camera: no camera on a page; the windows stand, small, for what is sized by them.
pub const CAM_VA: (usize, usize) = (0x9800_0000, 0x9820_0000);
pub const CAM_VIEW_VA: (usize, usize) = (0x9820_0000, 0x9840_0000);

/// The programs' own windows (process.rs `arcs`).
pub const ARC_VA: (usize, usize) = (0xA000_0000, 0xF000_0000);

/// The shared regions: none yet on a page.
pub const SHARE_VA: (usize, usize) = (0x9840_0000, 0x9840_0000);
pub const SHARE_POOL_MOST: usize = GIB;
pub const SHARE_POOLS: usize = 0;

/// The places of the memory, 2 MiB each: 2^11 of them in a 32-bit memory.
const PLACES: usize = 1 << 11;
/// What is at each place: 0 nothing, `SHOWN` another place's frame shown here, else the frame there plus one.
static MAP: [AtomicUsize; PLACES] = [const { AtomicUsize::new(0) }; PLACES];
const SHOWN: usize = usize::MAX;
/// Each frame's place, 0 while no window holds it.
static BOUND: [AtomicUsize; PLACES] = [const { AtomicUsize::new(0) }; PLACES];
/// An arc's table word for each place (0: none).
static SLOT: [AtomicUsize; PLACES] = [const { AtomicUsize::new(0) }; PLACES];
/// The places a frame has left, whose bytes are the last holder's until the next frame comes.
static DIRTY: [AtomicBool; PLACES] = [const { AtomicBool::new(false) }; PLACES];

/// Frame `f`'s place, 0 while no window holds it (frames.rs `pa`).
pub fn bound(f: usize) -> usize {
    BOUND[f].load(Ordering::Relaxed)
}

/// The frame at place `va`, if one is (frames.rs `of_pa`).
pub fn frame_at(va: usize) -> Option<usize> {
    match MAP[va / MIB2].load(Ordering::Relaxed) {
        0 | SHOWN => None,
        f => Some(f - 1),
    }
}

/// The frame named `pa` (frames.rs `pa`: odd while it has no place, its place once it has) now at place `va`; 0 for none.
/// Under the kernel lock, as every mapping is.
fn put(va: usize, pa: usize) {
    let i = va / MIB2;
    // The frame already there: nothing moves, and nothing is zeroed.
    if pa == va {
        return;
    }
    let old = MAP[i].swap(0, Ordering::Relaxed);
    if old != 0 {
        DIRTY[i].store(true, Ordering::Relaxed);
        if old != SHOWN {
            BOUND[old - 1].store(0, Ordering::Relaxed);
        }
    }
    if pa == 0 {
        return;
    }
    if DIRTY[i].swap(false, Ordering::Relaxed) {
        // SAFETY: a whole place of the page's memory, which no frame holds now.
        unsafe { core::ptr::write_bytes(va as *mut u8, 0, MIB2) };
    }
    if pa & 1 == 1 {
        let f = (pa - POOL.0) / MIB2;
        BOUND[f].store(va, Ordering::Relaxed);
        MAP[i].store(f + 1, Ordering::Relaxed);
    } else {
        MAP[i].store(SHOWN, Ordering::Relaxed);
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

/// A program's code made ready to run: on a page the image is a module the page compiles, so where it lies is kept for the page's start of its threads (page/cores.rs `image_note`).
pub fn sync_code(addr: usize, len: usize) {
    crate::cores::image_note(addr, len);
}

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

/// The frame at `va` by the name frames.rs `of_pa` reads back, whether or not it is still there when asked.
pub fn kheap_pa(va: usize) -> usize {
    frame_at(va).map_or(0, |f| POOL.0 + f * MIB2 + 1)
}

/// A frame lent to the page's GPU service and taken back: the one memory is the service's too.
pub fn frame_service(_pa: usize, _on: bool) {}

/// Every address of the page's memory is ordinary memory the kernel may read.
pub fn own_normal(_pa: usize) -> bool {
    true
}

/// The kernel's own memory, for the census's classes: everything under the frames.
pub fn window() -> (usize, usize) {
    (0, POOL.0)
}
