//! The GPU service's growing room (docs/GPU.md "The kernels' room", 2026-12-09; the owner chose way A): pages for what grows with its clients, taken a 2 MiB frame at a time from the kernel as they are needed and given back as they empty, and the GPU page tables built from them.
//!
//! Everything the service keeps a client by is a 4 KiB page: a table of its address space, a page of its kernels' code, a page of their descriptors.
//! So the allocator hands out single pages and nothing else: no size classes, no table of extents, no fragmentation, and its whole state lies in the frames themselves (a frame's first page is its header, a free page's first word the next free one).
//! A page freed is the next one handed out; a frame with every page free goes back to the kernel while another frame still has room (one is kept, so a page taken and freed in turn asks the kernel nothing).
//!
//! The memory is reached at its own address (the kernel maps each frame for the service where it lies, as `gpu-mem` is), so a page's address is both the pointer the service writes thru and the bus address a table entry names, and a tree is walked by reading an entry and going where it points.
//! Host-tested over frames from the host's allocator (tests/room.rs), where the same holds.
//!
//! No lock here: the service calls every function under its own.

use crate::PAGE;

/// A frame as the kernel gives one.
pub const FRAME: usize = 1 << 21;
/// A frame's pages; its first is the header, so one fewer hold anything.
const PAGES: usize = FRAME / PAGE;

/// A frame's header, by u64 index in its first page: the next and the last frame of the frames with room (0 none), the first page never handed out yet (an index, from 1), the first freed page (its address, 0 none), and the pages handed out now.
const NEXT: usize = 0;
const PREV: usize = 1;
const FRESH: usize = 2;
const FREE: usize = 3;
const USED: usize = 4;

/// Where frames come from and go back to: the kernel for the service (ferros_sys `gpu_frame_take`), the host's allocator for the tests.
///
/// # Safety
/// `take` answers the address of `FRAME` bytes aligned to `FRAME`, readable and writable by this process at that address until `give` is answered true for it, and no one else's meanwhile.
pub unsafe trait Source {
    /// One more frame, or None: the device has none to give.
    fn take(&mut self) -> Option<usize>;
    /// The frame given back; false when it was not taken (it stays the caller's).
    fn give(&mut self, frame: usize) -> bool;
}

fn rd(a: usize) -> u64 {
    // SAFETY: every address read here lies in a frame a `Source` gave (its contract), 8-aligned.
    unsafe { core::ptr::read_volatile(a as *const u64) }
}
fn wr(a: usize, v: u64) {
    // SAFETY: as `rd`.
    unsafe { core::ptr::write_volatile(a as *mut u64, v) }
}

/// The pages: the frames with room in a list from `roomy`, and what is held, for the log.
pub struct Room {
    roomy: usize,
    frames: usize,
    pages: usize,
}

impl Default for Room {
    fn default() -> Room {
        Room::new()
    }
}

impl Room {
    pub const fn new() -> Room {
        Room { roomy: 0, frames: 0, pages: 0 }
    }

    /// Frames held from the source, and pages handed out of them.
    pub fn frames(&self) -> usize {
        self.frames
    }
    pub fn pages(&self) -> usize {
        self.pages
    }

    fn link(&mut self, f: usize) {
        wr(f + 8 * NEXT, self.roomy as u64);
        wr(f + 8 * PREV, 0);
        if self.roomy != 0 {
            wr(self.roomy + 8 * PREV, f as u64);
        }
        self.roomy = f;
    }

    fn unlink(&mut self, f: usize) {
        let (n, p) = (rd(f + 8 * NEXT) as usize, rd(f + 8 * PREV) as usize);
        if p != 0 {
            wr(p + 8 * NEXT, n as u64);
        } else {
            self.roomy = n;
        }
        if n != 0 {
            wr(n + 8 * PREV, p as u64);
        }
        wr(f + 8 * NEXT, 0);
        wr(f + 8 * PREV, 0);
    }

    /// One page, zeroed: a freed one first, else one never handed out, else the first of a new frame from `src`. None when `src` has no frame to give; nothing is changed then.
    pub fn alloc(&mut self, src: &mut impl Source) -> Option<usize> {
        if self.roomy == 0 {
            let f = src.take()?;
            wr(f + 8 * FRESH, 1);
            wr(f + 8 * FREE, 0);
            wr(f + 8 * USED, 0);
            self.link(f);
            self.frames += 1;
        }
        let f = self.roomy;
        let free = rd(f + 8 * FREE) as usize;
        let page = if free != 0 {
            wr(f + 8 * FREE, rd(free));
            free
        } else {
            // A frame in the list has a freed page or one never handed out (it leaves the list as its last is taken, below), so the index is under `PAGES`.
            let i = rd(f + 8 * FRESH) as usize;
            wr(f + 8 * FRESH, i as u64 + 1);
            f + i * PAGE
        };
        let used = rd(f + 8 * USED) as usize + 1;
        wr(f + 8 * USED, used as u64);
        if used == PAGES - 1 {
            self.unlink(f);
        }
        for w in 0..PAGE / 8 {
            wr(page + 8 * w, 0);
        }
        self.pages += 1;
        Some(page)
    }

    /// `page` (one `alloc` answered, not freed since) free again: the next its frame hands out. Its frame goes back to `src` when this was its last page out and another frame has room.
    pub fn free(&mut self, src: &mut impl Source, page: usize) {
        let f = page & !(FRAME - 1);
        let used = rd(f + 8 * USED) as usize;
        wr(page, rd(f + 8 * FREE));
        wr(f + 8 * FREE, page as u64);
        wr(f + 8 * USED, used as u64 - 1);
        self.pages -= 1;
        if used == PAGES - 1 {
            self.link(f);
        }
        if used == 1 && (rd(f + 8 * NEXT) != 0 || rd(f + 8 * PREV) != 0) {
            self.unlink(f);
            if src.give(f) {
                self.frames -= 1;
            } else {
                // Not taken back: still this room's, empty. Its header is as a new frame's but for its freed pages, which stay good.
                self.link(f);
            }
        }
    }
}

/// A table entry's address bits (48-bit, 4 KiB pages), and what marks an entry as naming a table (levels 0 to 2) or a page (level 3): its low two bits both set. A level-2 block's end in 01 (the service's `BLOCK_RW`), an empty entry's in 0.
const ADDRESS: u64 = 0x0000_FFFF_FFFF_F000;
fn is_table(e: u64) -> bool {
    e & 3 == 3
}

/// The table at `level` (1 to 3) that `va` walks thru from `root`, each table on the way made when missing (its entry the new page's address with `table`'s bits). None when the room has no page for one: the tables made before it stay, empty, and go with the tree.
fn walk_make(room: &mut Room, src: &mut impl Source, root: usize, va: u64, level: usize, table: u64) -> Option<usize> {
    let mut t = root;
    for l in 0..level {
        let at = t + 8 * ((va >> (39 - 9 * l)) & 511) as usize;
        let e = rd(at);
        t = if is_table(e) {
            (e & ADDRESS) as usize
        } else {
            let n = room.alloc(src)?;
            wr(at, n as u64 | table);
            n
        };
    }
    Some(t)
}

/// The level-3 table `va` walks thru from `root`, None where a level has none.
fn walk(root: usize, va: u64) -> Option<usize> {
    let mut t = root;
    for l in 0..3 {
        let e = rd(t + 8 * ((va >> (39 - 9 * l)) & 511) as usize);
        if !is_table(e) {
            return None;
        }
        t = (e & ADDRESS) as usize;
    }
    Some(t)
}

/// `pages` pages from GPU address `va` mapped to `pa` on, each leaf `pa | leaf` (the service's page bits and attributes, ending in 11). False when the room ran out: what was mapped before it stays, for the caller to let go with the tree.
pub fn map(room: &mut Room, src: &mut impl Source, root: usize, va: u64, pa: usize, pages: usize, leaf: u64, table: u64) -> bool {
    for k in 0..pages {
        let v = va + (k * PAGE) as u64;
        let Some(t) = walk_make(room, src, root, v, 3, table) else { return false };
        wr(t + 8 * ((v >> 12) & 511) as usize, (pa + k * PAGE) as u64 | leaf);
    }
    true
}

/// One 2 MiB block at `va` mapped to `pa` (both 2 MiB aligned) by a level-2 entry `pa | leaf` (a block's bits, ending in 01). False when the room ran out.
pub fn map_block(room: &mut Room, src: &mut impl Source, root: usize, va: u64, pa: usize, leaf: u64, table: u64) -> bool {
    let Some(t) = walk_make(room, src, root, va, 2, table) else { return false };
    wr(t + 8 * ((va >> 21) & 511) as usize, pa as u64 | leaf);
    true
}

/// The page mapped at `va` under `root` (its address), None where none is.
pub fn page_at(root: usize, va: u64) -> Option<usize> {
    let e = rd(walk(root, va)? + 8 * ((va >> 12) & 511) as usize);
    is_table(e).then_some((e & ADDRESS) as usize)
}

/// The page at `va` unmapped (its entry emptied): its address, None where none was. The tables above it stay.
pub fn unmap(root: usize, va: u64) -> Option<usize> {
    let at = walk(root, va)? + 8 * ((va >> 12) & 511) as usize;
    let e = rd(at);
    if !is_table(e) {
        return None;
    }
    wr(at, 0);
    Some((e & ADDRESS) as usize)
}

/// Everything under the table at `table` of `level` (0 the root) back to the room, and the table itself: every table below it, and with `leaves` every level-3 page too (the service's own region, whose pages are the room's; never a client's, whose pages are its block's and its surfaces').
/// A level-2 block is no table and is passed by.
pub fn free_tree(room: &mut Room, src: &mut impl Source, table: usize, level: usize, leaves: bool) {
    for i in 0..512 {
        let e = rd(table + 8 * i);
        if !is_table(e) {
            continue;
        }
        if level < 3 {
            free_tree(room, src, (e & ADDRESS) as usize, level + 1, leaves);
        } else if leaves {
            room.free(src, (e & ADDRESS) as usize);
        }
    }
    room.free(src, table);
}

/// `n` words read from `words` and written at GPU address `va` (page aligned) on under `root`, then zeros to the end of the last page, and at least `pad` of them (a page more when the words end nearer the page's end than that): the service's own copy of a client's code.
/// A page already mapped there is written in place (a call's code, kept from the call before); one missing is taken from the room and mapped with `leaf`.
/// The pages the range holds, or None when the room ran out: the pages mapped before that stay, for the caller to drop (`drop_pages`) or keep.
///
/// # Safety
/// `words` to `words + n` is readable memory, 8-aligned. It may be another process's to write meanwhile: each word is read once, and what was read is what runs.
pub unsafe fn put_words(room: &mut Room, src: &mut impl Source, root: usize, va: u64, words: *const u64, n: usize, pad: usize, leaf: u64, table: u64) -> Option<usize> {
    let pages = (8 * (n + pad)).div_ceil(PAGE);
    for k in 0..pages {
        let v = va + (k * PAGE) as u64;
        let page = match page_at(root, v) {
            Some(p) => p,
            None => {
                let t = walk_make(room, src, root, v, 3, table)?;
                let p = room.alloc(src)?;
                wr(t + 8 * ((v >> 12) & 511) as usize, p as u64 | leaf);
                p
            }
        };
        for w in 0..PAGE / 8 {
            let i = k * (PAGE / 8) + w;
            // SAFETY: `i < n` words from `words`, the caller's contract.
            wr(page + 8 * w, if i < n { unsafe { core::ptr::read_volatile(words.add(i)) } } else { 0 });
        }
    }
    Some(pages)
}

/// The pages mapped in the `pages` pages from `va` under `root` made unreachable and kept: each entry loses what makes it a page's and keeps its address, so the GPU maps nothing there once it has dropped its walks, and `drop_pages` still finds the pages. How many there were.
/// Between the two the service has the GPU take the space again, so no walk it kept still reaches a page by the time the page is anyone else's.
pub fn retire_pages(root: usize, va: u64, pages: usize) -> usize {
    let mut n = 0;
    for k in 0..pages {
        let v = va + (k * PAGE) as u64;
        let Some(t) = walk(root, v) else { continue };
        let at = t + 8 * ((v >> 12) & 511) as usize;
        let e = rd(at);
        if is_table(e) {
            wr(at, e & ADDRESS);
            n += 1;
        }
    }
    n
}

/// The pages in the `pages` pages from `va` under `root`, mapped or retired (`retire_pages`), back to the room and their entries emptied; how many there were. The tables above them stay.
pub fn drop_pages(room: &mut Room, src: &mut impl Source, root: usize, va: u64, pages: usize) -> usize {
    let mut n = 0;
    for k in 0..pages {
        let v = va + (k * PAGE) as u64;
        let Some(t) = walk(root, v) else { continue };
        let at = t + 8 * ((v >> 12) & 511) as usize;
        let e = rd(at);
        // A page's entry or a retired one: both hold the page's address, and an empty entry holds none (no page of the room lies at address 0).
        if e & ADDRESS != 0 {
            wr(at, 0);
            room.free(src, (e & ADDRESS) as usize);
            n += 1;
        }
    }
    n
}

/// Word `w` of what is mapped from `va` under `root`, None where no page is: what the GPU fetched, for a failure's line.
pub fn word_at(root: usize, va: u64, w: usize) -> Option<u64> {
    Some(rd(page_at(root, va + (8 * w / PAGE * PAGE) as u64)? + 8 * w % PAGE))
}
