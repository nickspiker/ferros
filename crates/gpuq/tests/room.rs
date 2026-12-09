//! The GPU service's growing room (ferros_gpuq::room): pages taken and freed, a freed page used again, frames asked of the source as they are needed and given back as they empty, a source with none left refused with nothing changed.
//! And the GPU page tables built of those pages: mapped, read back, unmapped, a client's code copied in and dropped, a whole tree let go.
//! The frames are the host allocator's, 2 MiB aligned, so a page's address is the pointer it is written thru, as on the device.
use ferros_gpuq::room::*;
use ferros_gpuq::PAGE;
use std::alloc::{alloc_zeroed, dealloc, Layout};

/// The page bits the service uses (payloads/gpu main.rs): a table, a read-only page, a 2 MiB read-write block.
const TABLE: u64 = 0x403;
const PAGE_RO: u64 = 0x4C3;
const BLOCK_RW: u64 = 0x441;
/// A frame's pages that hold anything: all but its header.
const HOLD: usize = FRAME / PAGE - 1;

/// A source of at most `most` frames at once, which counts what it gave and took back and fills each frame it gives with a pattern, so a page that came back unzeroed would show.
struct Host {
    out: Vec<usize>,
    most: usize,
    taken: usize,
    given: usize,
}

impl Host {
    fn new(most: usize) -> Host {
        Host { out: Vec::new(), most, taken: 0, given: 0 }
    }
    fn layout() -> Layout {
        Layout::from_size_align(FRAME, FRAME).unwrap()
    }
}

unsafe impl Source for Host {
    fn take(&mut self) -> Option<usize> {
        if self.out.len() == self.most {
            return None;
        }
        let f = unsafe { alloc_zeroed(Self::layout()) } as usize;
        unsafe { core::ptr::write_bytes(f as *mut u8, 0xA5, FRAME) };
        self.out.push(f);
        self.taken += 1;
        Some(f)
    }
    fn give(&mut self, frame: usize) -> bool {
        let Some(i) = self.out.iter().position(|&f| f == frame) else { return false };
        self.out.swap_remove(i);
        self.given += 1;
        unsafe { dealloc(frame as *mut u8, Self::layout()) };
        true
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        for &f in &self.out {
            unsafe { dealloc(f as *mut u8, Self::layout()) };
        }
    }
}

fn word(a: usize) -> u64 {
    unsafe { *(a as *const u64) }
}
fn zeroed(page: usize) -> bool {
    (0..PAGE / 8).all(|w| word(page + 8 * w) == 0)
}

#[test]
fn pages_are_taken_zeroed_and_a_freed_one_is_used_again() {
    let mut src = Host::new(4);
    let mut room = Room::new();
    assert_eq!((room.frames(), room.pages()), (0, 0));
    let a = room.alloc(&mut src).unwrap();
    let b = room.alloc(&mut src).unwrap();
    assert_eq!((src.taken, room.frames(), room.pages()), (1, 1, 2));
    assert!(a != b && a % PAGE == 0 && b % PAGE == 0);
    // Inside the frame, never its header page.
    assert!(a & !(FRAME - 1) == src.out[0] && a != src.out[0] && b != src.out[0]);
    assert!(zeroed(a) && zeroed(b));
    unsafe { core::ptr::write_bytes(a as *mut u8, 0xFF, PAGE) };
    room.free(&mut src, a);
    assert_eq!(room.pages(), 1);
    // The freed page is the next one out, zeroed again.
    let c = room.alloc(&mut src).unwrap();
    assert_eq!(c, a);
    assert!(zeroed(c));
    assert_eq!((src.taken, src.given), (1, 0));
}

#[test]
fn the_room_grows_a_frame_at_a_time_and_gives_empty_frames_back() {
    let mut src = Host::new(8);
    let mut room = Room::new();
    let mut pages = Vec::new();
    // Three frames' worth and one page more: four frames asked, one at a time, each only when the one before is full.
    for n in 0..3 * HOLD + 1 {
        assert_eq!(src.taken, n / HOLD + (n % HOLD != 0) as usize, "before page {n}");
        pages.push(room.alloc(&mut src).unwrap());
    }
    assert_eq!((src.taken, room.frames(), room.pages()), (4, 4, 3 * HOLD + 1));
    // Every page its own, none a header.
    let mut sorted = pages.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), pages.len());
    assert!(pages.iter().all(|&p| p & (FRAME - 1) != 0));
    // The second frame's pages freed: it goes back whole (the fourth still has room), the others stay.
    let second = pages[HOLD] & !(FRAME - 1);
    for &p in pages.iter().filter(|&&p| p & !(FRAME - 1) == second) {
        room.free(&mut src, p);
    }
    assert_eq!((src.given, room.frames(), room.pages()), (1, 3, 2 * HOLD + 1));
    assert!(!src.out.contains(&second));
    pages.retain(|&p| p & !(FRAME - 1) != second);
    // Everything freed: every frame goes back but the last with room, which is kept (a page taken and freed in turn asks the source nothing).
    for &p in &pages {
        room.free(&mut src, p);
    }
    assert_eq!((room.frames(), room.pages(), src.out.len()), (1, 0, 1));
    let (taken, given) = (src.taken, src.given);
    for _ in 0..64 {
        let p = room.alloc(&mut src).unwrap();
        room.free(&mut src, p);
    }
    assert_eq!((src.taken, src.given), (taken, given));
}

#[test]
fn a_source_with_none_left_is_a_refusal_and_changes_nothing() {
    let mut src = Host::new(2);
    let mut room = Room::new();
    let pages: Vec<usize> = (0..2 * HOLD).map(|_| room.alloc(&mut src).unwrap()).collect();
    assert_eq!((room.frames(), room.pages()), (2, 2 * HOLD));
    // Both frames full and the source has no third.
    assert_eq!(room.alloc(&mut src), None);
    assert_eq!(room.alloc(&mut src), None);
    assert_eq!((room.frames(), room.pages(), src.taken), (2, 2 * HOLD, 2));
    // One page back: the next ask is answered with it, with no frame asked.
    room.free(&mut src, pages[HOLD + 3]);
    assert_eq!(room.alloc(&mut src), Some(pages[HOLD + 3]));
    assert_eq!(room.alloc(&mut src), None);
    // A source that takes nothing back leaves the frame the room's: its pages are handed out again.
    struct Keeps(Host);
    unsafe impl Source for Keeps {
        fn take(&mut self) -> Option<usize> {
            self.0.take()
        }
        fn give(&mut self, _: usize) -> bool {
            false
        }
    }
    let mut src = Keeps(Host::new(2));
    let mut room = Room::new();
    let pages: Vec<usize> = (0..HOLD + 1).map(|_| room.alloc(&mut src).unwrap()).collect();
    for &p in &pages[..HOLD] {
        room.free(&mut src, p);
    }
    assert_eq!((room.frames(), room.pages()), (2, 1));
    for _ in 0..HOLD + HOLD - 1 {
        room.alloc(&mut src).unwrap();
    }
    assert_eq!(room.alloc(&mut src), None);
    assert_eq!((room.frames(), room.pages(), src.0.taken), (2, 2 * HOLD, 2));
}

#[test]
fn tables_map_and_unmap_and_go_back_whole() {
    let mut src = Host::new(8);
    let mut room = Room::new();
    let root = room.alloc(&mut src).unwrap();
    // Pages that are not the room's (a client's, by the service's reckoning): any addresses.
    let foreign = 0x8_8000_0000usize;
    // Far apart, so each takes its own three tables: low, past 2^39, and the last page under 2^47.
    let places = [0x1000_0000u64, 1 << 39, (1 << 47) - PAGE as u64];
    for (i, &va) in places.iter().enumerate() {
        assert!(map(&mut room, &mut src, root, va, foreign + i * PAGE, 1, PAGE_RO, TABLE));
        assert_eq!(page_at(root, va), Some(foreign + i * PAGE));
        assert_eq!(page_at(root, va + PAGE as u64), None);
    }
    assert_eq!(room.pages(), 1 + 3 * places.len());
    // A run of pages across a level-3 table's end, and a second mapping in a table that is there already takes no page.
    let run = 0x3FF000u64 + (1 << 30);
    assert!(map(&mut room, &mut src, root, run, foreign, 3, PAGE_RO, TABLE));
    let before = room.pages();
    assert!(map(&mut room, &mut src, root, run + 3 * PAGE as u64, foreign + 3 * PAGE, 1, PAGE_RO, TABLE));
    assert_eq!(room.pages(), before);
    for k in 0..4 {
        assert_eq!(page_at(root, run + (k * PAGE) as u64), Some(foreign + k * PAGE));
    }
    // A 2 MiB block is no page and no table: nothing is read thru it.
    let block = 0x8000_0000u64;
    assert!(map_block(&mut room, &mut src, root, block, 0x9_0000_0000, BLOCK_RW, TABLE));
    assert_eq!(page_at(root, block), None);
    assert_eq!(unmap(root, block), None);
    // Unmapped: gone, once.
    assert_eq!(unmap(root, places[1]), Some(foreign + PAGE));
    assert_eq!(page_at(root, places[1]), None);
    assert_eq!(unmap(root, places[1]), None);
    assert_eq!(unmap(root, 0x7000_0000_0000), None);
    // The whole tree back, leaves left alone (they are not the room's): no page out.
    free_tree(&mut room, &mut src, root, 0, false);
    assert_eq!(room.pages(), 0);
}

#[test]
fn a_tree_that_outgrows_the_source_is_refused_and_can_be_let_go() {
    // One frame: the root and 510 more pages. Each mapping 1 GiB apart needs two tables, so the room runs out part way.
    let mut src = Host::new(1);
    let mut room = Room::new();
    let root = room.alloc(&mut src).unwrap();
    let mut mapped = 0;
    while map(&mut room, &mut src, root, (mapped as u64) << 30, 0x8_0000_0000, 1, PAGE_RO, TABLE) {
        mapped += 1;
        assert!(mapped < 512, "one frame cannot hold this many tables");
    }
    assert!(mapped > 0);
    assert_eq!(room.alloc(&mut src), None);
    // What was mapped before the refusal still is.
    for i in 0..mapped {
        assert_eq!(page_at(root, (i as u64) << 30), Some(0x8_0000_0000));
    }
    free_tree(&mut room, &mut src, root, 0, false);
    assert_eq!(room.pages(), 0);
    assert!(room.alloc(&mut src).is_some());
}

#[test]
fn code_is_copied_padded_dropped_and_its_room_used_again() {
    let mut src = Host::new(8);
    let mut room = Room::new();
    let root = room.alloc(&mut src).unwrap();
    let va = 3u64 << 39;
    // 1000 words: two pages with the 16 words of padding; zeros after the code to the second page's end.
    let code: Vec<u64> = (0..1000u64).map(|i| 0x0110_0000_0000_0000 | i).collect();
    let pages = unsafe { put_words(&mut room, &mut src, root, va, code.as_ptr(), code.len(), 16, PAGE_RO, TABLE) }.unwrap();
    assert_eq!(pages, 2);
    for (i, &w) in code.iter().enumerate() {
        assert_eq!(word_at(root, va, i), Some(w));
    }
    for i in code.len()..2 * PAGE / 8 {
        assert_eq!(word_at(root, va, i), Some(0));
    }
    assert_eq!(word_at(root, va, 2 * PAGE / 8), None);
    // Code that ends within 16 words of a page's end takes a page more for its padding.
    let edge: Vec<u64> = vec![7; PAGE / 8 - 8];
    let va2 = va + (1 << 30);
    assert_eq!(unsafe { put_words(&mut room, &mut src, root, va2, edge.as_ptr(), edge.len(), 16, PAGE_RO, TABLE) }, Some(2));
    assert_eq!(word_at(root, va2, PAGE / 8 + 7), Some(0));
    // Shorter code over the same place (a call after a longer call): written in place, no page taken, the old words past it zeroed to its last page's end.
    let held = room.pages();
    let short = [0x11u64, 0x22, 0x33];
    assert_eq!(unsafe { put_words(&mut room, &mut src, root, va, short.as_ptr(), short.len(), 16, PAGE_RO, TABLE) }, Some(1));
    assert_eq!(room.pages(), held);
    assert_eq!((word_at(root, va, 0), word_at(root, va, 2), word_at(root, va, 3), word_at(root, va, PAGE / 8 - 1)), (Some(0x11), Some(0x33), Some(0), Some(0)));
    // Retired first (unreachable, still held, so the service can have the GPU drop its walks before the pages are anyone's): nothing mapped, no page back yet, and a second retire finds none.
    {
        let va3 = va + (2 << 30);
        unsafe { put_words(&mut room, &mut src, root, va3, code.as_ptr(), code.len(), 16, PAGE_RO, TABLE) }.unwrap();
        let out = room.pages();
        assert_eq!(retire_pages(root, va3, 2), 2);
        assert_eq!((page_at(root, va3), word_at(root, va3, 0), room.pages()), (None, None, out));
        assert_eq!(retire_pages(root, va3, 2), 0);
        assert_eq!(drop_pages(&mut room, &mut src, root, va3, 2), 2);
        assert_eq!(room.pages(), out - 2);
        assert_eq!(drop_pages(&mut room, &mut src, root, va3, 2), 0);
    }
    // The tables that kernel's place took stay with the tree.
    let held = room.pages();
    // Dropped: its two pages back to the room, the tables above them kept; the next kernel there takes those very pages.
    let first = page_at(root, va).unwrap();
    assert_eq!(drop_pages(&mut room, &mut src, root, va, 2), 2);
    assert_eq!((room.pages(), page_at(root, va)), (held - 2, None));
    assert_eq!(drop_pages(&mut room, &mut src, root, va, 2), 0);
    unsafe { put_words(&mut room, &mut src, root, va, code.as_ptr(), code.len(), 16, PAGE_RO, TABLE) }.unwrap();
    assert_eq!(room.pages(), held);
    assert!(page_at(root, va) == Some(first) || page_at(root, va + PAGE as u64) == Some(first));
    // The whole tree with its leaves (the service's own region): nothing left out, and every frame but one back at the source.
    free_tree(&mut room, &mut src, root, 0, true);
    assert_eq!((room.pages(), room.frames()), (0, 1));
}

#[test]
fn code_longer_than_the_source_holds_is_refused_and_leaves_no_page_out() {
    // Two frames: 1022 pages. A kernel of 2000 pages cannot be held.
    let mut src = Host::new(2);
    let mut room = Room::new();
    let root = room.alloc(&mut src).unwrap();
    let va = 3u64 << 39;
    let words = 2000 * PAGE / 8;
    let code = vec![0x5Au64; words];
    assert_eq!(unsafe { put_words(&mut room, &mut src, root, va, code.as_ptr(), words, 16, PAGE_RO, TABLE) }, None);
    assert_eq!(src.taken, 2);
    // The service drops what the refused kernel took; only the root and the tables stay.
    let dropped = drop_pages(&mut room, &mut src, root, va, words.div_ceil(PAGE / 8) + 1);
    assert!(dropped > 900);
    assert!(room.pages() < 16, "the root and a few tables, {} pages", room.pages());
    // A kernel that fits is then taken.
    assert!(unsafe { put_words(&mut room, &mut src, root, va, code.as_ptr(), 500 * PAGE / 8, 16, PAGE_RO, TABLE) }.is_some());
}

#[test]
fn many_kernels_come_and_go_in_the_same_frames() {
    // Kernels of mixed sizes loaded and freed in turn for a long while: the room never asks for more frames than the most held at once needs.
    let mut src = Host::new(64);
    let mut room = Room::new();
    let root = room.alloc(&mut src).unwrap();
    let base = 3u64 << 39;
    let code = vec![0x77u64; 40 * PAGE / 8];
    let mut live: Vec<(u64, usize)> = Vec::new();
    let mut next = base;
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut most = 0;
    for _ in 0..4000 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        if live.len() < 24 && seed & 1 == 0 {
            let words = 1 + (seed >> 8) as usize % (code.len() - 16);
            let pages = unsafe { put_words(&mut room, &mut src, root, next, code.as_ptr(), words, 16, PAGE_RO, TABLE) }.unwrap();
            live.push((next, pages));
            next += (pages * PAGE) as u64;
        } else if !live.is_empty() {
            let (va, pages) = live.swap_remove((seed >> 8) as usize % live.len());
            assert_eq!(drop_pages(&mut room, &mut src, root, va, pages), pages);
        }
        most = most.max(room.pages());
        // A frame is asked for only when every frame held is full, so the frames held never pass what the most pages out at once needed.
        assert!(room.frames() <= most.div_ceil(HOLD), "A#{} frames, the most pages out A#{most}", room.frames());
        assert_eq!(room.frames(), src.out.len());
    }
    // Loaded and freed thousands of times over, in the frames the busiest moment needed.
    assert!(src.out.len() <= most.div_ceil(HOLD) && most > HOLD);
}
