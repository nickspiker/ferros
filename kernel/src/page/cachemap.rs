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

/// The pucks' squares' window (docs/PUCK-LAYERS.md; owner, 2026-12-29: "Need to make slots. fixed sizes is a no go"): 512 MiB of the page's addresses between the surfaces and the GPU blocks, carved into places as squares ask (`square_carve`), with no count of squares and no size of one.
/// The device reckons its window from its frame pool by ferros_carve's proof, which for the page's pool would be 188 GiB of addresses; a 32-bit memory has no such run, so the page carves the run it has and refuses a place it cannot hold, which process.rs says as the pool's refusal.
pub const SQUARES_VA: (usize, usize) = (0x3000_0000, 0x5000_0000);
/// The window's frames of addresses.
const SQUARE_FRAMES: usize = (SQUARES_VA.1 - SQUARES_VA.0) / MIB2;
/// The most frames of addresses one place has: the window begins on a multiple of 256 MiB and no more, and a place must begin on a multiple of its own length (a masked holder's handle bounds it by a base and a mask), so no place is longer.
const SQUARE_MOST: usize = (1 << SQUARES_VA.0.trailing_zeros()) / MIB2;
const _: () = assert!(SQUARE_MOST.is_power_of_two() && SQUARE_FRAMES % SQUARE_MOST == 0, "the squares' window: whole places of the longest length, each on a multiple of that length");

/// The GPU blocks: four slots of 256 MiB of addresses, where a device has sixteen of 512 (process.rs `DMA` lists as many): the display's, the attest screen's, wallgen's and one more.
/// The display's block grows with its raster, and 256 MiB holds it up to a glass of 1080 by 2160, which is the largest the page makes (web/alumina/index.html `WIDEST`; owner, 2026-12-20: "Fine by me if you want to restrict it to 1080x2160").
pub const GPU_BLOCK_MOST: usize = 256 << 20;
pub const GPU_BLOCK_SLOTS: usize = 4;
pub const GPUB_VA: (usize, usize) = (0x5000_0000, 0x5000_0000 + GPU_BLOCK_SLOTS * GPU_BLOCK_MOST);
const _: () = assert!(SURF_VA.1 <= SQUARES_VA.0 && SQUARES_VA.1 <= GPUB_VA.0 && GPUB_VA.1 <= DISPLAY_PHASES.0, "the pucks, the GPU blocks and the display's larger windows follow one another");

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

/// Where a square lies in the squares' window: its first frame of the window and its class, a place of 2^class frames of addresses beginning on a multiple of its own length (the device's is ferros_carve's `Place`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SquarePlace {
    start: u16,
    class: u8,
}

/// The window's frames of addresses a place holds now. Under the kernel lock, as every call below is.
static TAKEN: [AtomicBool; SQUARE_FRAMES] = [const { AtomicBool::new(false) }; SQUARE_FRAMES];

/// The squares' window as (base, bytes): the page's is its memory's own, there from the start.
pub fn squares_window() -> Option<(usize, usize)> {
    Some((SQUARES_VA.0, SQUARES_VA.1 - SQUARES_VA.0))
}

/// The first address of place `p`.
pub fn square_va(p: SquarePlace) -> usize {
    SQUARES_VA.0 + p.start as usize * MIB2
}

/// The frames of addresses place `p` has.
pub fn square_room(p: SquarePlace) -> usize {
    1 << p.class
}

fn square_mark(p: SquarePlace, taken: bool) {
    for f in p.start as usize..p.start as usize + square_room(p) {
        TAKEN[f].store(taken, Ordering::Relaxed);
    }
}

/// A free place of the least power of two of frames that holds `frames`, taken: the first of its class's places (each a multiple of its own length from the window's start) with no frame of another place in it.
/// None when the window has no such place free, or `frames` is more than the whole window.
fn square_take(frames: usize) -> Option<SquarePlace> {
    let room = frames.next_power_of_two();
    // WHY the test: `frames` is a holder's ask in whole frames, and the page's window is its memory's run, not the pool's reckoning; a place longer than `SQUARE_MOST` would not begin on a multiple of its own length. PROOF: without it an ask of 129 to 256 frames is given the whole window at G#30000000, which is no multiple of 512 MiB, and a masked holder's handle (base and mask) then reaches outside its place.
    if room > SQUARE_MOST {
        return None;
    }
    let start = (0..SQUARE_FRAMES).step_by(room).find(|&s| (s..s + room).all(|f| !TAKEN[f].load(Ordering::Relaxed)))?;
    let p = SquarePlace { start: start as u16, class: room.trailing_zeros() as u8 };
    square_mark(p, true);
    Some(p)
}

/// Place `p` made ready: every block of it the blank frame at `blank` (a place that reads as nothing, `put`).
fn square_ready(p: SquarePlace, blank: usize) {
    let va = square_va(p);
    for b in 0..square_room(p) {
        square_blank(va + b * MIB2, blank);
    }
}

/// A place for a square that held no frame and now holds `frames` (at least one), every block of it the blank frame, until the caller maps its frames (`square_map`). None when the window has no place that large free.
pub fn square_carve(frames: usize, blank: usize) -> Option<SquarePlace> {
    let p = square_take(frames)?;
    square_ready(p, blank);
    Some(p)
}

/// The place of the square at `p` once it holds `frames` (at least one), by the device's rule (ferros_carve `resize`): `p` itself while `frames` is more than a quarter of its place and no more than the whole, else a new place made ready as `square_carve`'s, `p` then free again with its blocks left as they are for the caller. None when the window has no such place, the square then still at `p`.
/// The new place is taken before `p` is freed, so the two never share a frame of addresses and the caller's move of each frame (`square_map`) copies between two places.
pub fn square_resize(p: SquarePlace, frames: usize, blank: usize) -> Option<SquarePlace> {
    let room = square_room(p);
    if frames <= room && 4 * frames > room {
        return Some(p);
    }
    let q = square_take(frames)?;
    square_mark(p, false);
    square_ready(q, blank);
    Some(q)
}

/// Place `p` free again: its square holds no frame any more.
pub fn square_give(p: SquarePlace) {
    square_mark(p, false);
}

/// A place's taking undone, for a caller that could not finish what it took it for: `new` free again, and `old` (the place the square had, freed by `square_resize` when it moved) taken again. With nothing carved between, so `old` is still free.
pub fn square_back(old: Option<SquarePlace>, new: SquarePlace) {
    if old == Some(new) {
        return;
    }
    square_mark(new, false);
    if let Some(p) = old {
        square_mark(p, true);
    }
}

/// The frame named `pa` at the block `va` of a square's place.
/// A frame the square brings from the place it is leaving (its name is then that place, frames.rs `pa`) cannot be shown at two addresses on a page, so it is moved: its bytes copied to `va`, the frame's place `va` from now, and the block it left nothing, to be zeroed when the next frame comes to it. The device maps the same frame at the new address and copies nothing; what the holder reads after the move is the same.
pub fn square_map(va: usize, pa: usize) {
    match (pa & 1 == 0 && pa != va && pa != 0).then(|| frame_at(pa)).flatten() {
        Some(f) => {
            // The block's last occupant goes, as `put` has it.
            put(va, 0);
            // SAFETY: two whole places of the page's memory, `pa` the frame's own and `va` a block of a place taken before the one being left was freed (`square_resize`), so they do not overlap.
            unsafe { core::ptr::copy_nonoverlapping(pa as *const u8, va as *mut u8, MIB2) };
            DIRTY[va / MIB2].store(false, Ordering::Relaxed);
            MAP[va / MIB2].store(f + 1, Ordering::Relaxed);
            BOUND[f].store(va, Ordering::Relaxed);
            MAP[pa / MIB2].store(0, Ordering::Relaxed);
            DIRTY[pa / MIB2].store(true, Ordering::Relaxed);
        }
        None => put(va, pa),
    }
}

/// The block at `va` the blank frame: a read past a square's frames, or of a place its square left, reads zeros of nobody's. A page has no read-only memory, so a write there lands in the page's memory at that place and is zeroed when the next frame comes to it.
pub fn square_blank(va: usize, blank: usize) {
    put(va, blank);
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
