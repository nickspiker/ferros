//! The seed core allocates nothing: a whole boot (the root ring, the spine, a kernel of many furrows read and verified, BLAKE3 and Ed25519 with it) under an allocator that counts.
//! On the device the same is held by the link: the seed binary names no global allocator, and a binary with the `alloc` crate anywhere beneath it does not link without one.

mod common;

use common::*;
use ferros_seedcore::{boot, Blocks, Half, Mark, Scratch, Trust, TryOnce, Unread, Unwatched, Which};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};

thread_local! {
    /// Whether this thread's allocations are being counted: the test's own thread, for the length of the boot.
    static COUNTING: Cell<bool> = const { Cell::new(false) };
}
static ALLOCATIONS: AtomicU64 = AtomicU64::new(0);

struct Counting;

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if COUNTING.with(|c| c.get()) {
            ALLOCATIONS.fetch_add(1, Ordering::SeqCst);
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// The two halves as plain slices of blocks: a read is a copy.
struct Still<'a>(&'a [manifestus::Block], &'a [manifestus::Block]);

impl Blocks for Still<'_> {
    fn half_blocks(&self) -> u64 {
        self.0.len() as u64
    }

    fn read(&mut self, half: Half, block: u64, into: &mut ferros_seedcore::Block) -> Result<(), Unread> {
        let from = match half {
            Half::Zero => self.0,
            Half::One => self.1,
        };
        *into = from[block as usize];
        Ok(())
    }
}

/// A mark that keeps its one record in place.
struct OneMark(Option<[u8; 32]>);

impl TryOnce for OneMark {
    fn read(&mut self, _: &[u8; 32]) -> Mark {
        Mark::Untried
    }

    fn record(&mut self, active: &[u8; 32]) -> Result<(), Unread> {
        self.0 = Some(*active);
        Ok(())
    }
}

#[test]
fn a_whole_boot_allocates_nothing() {
    let kp = keypair(1);
    let (mut v, a, b) = vault(4096, SMALLEST, 4, 2);
    let (k0, k1) = (kernel(0, 150_000), kernel(1, 200_000));
    for (i, k) in [&k0, &k1].into_iter().enumerate() {
        let hash = v.store_kernel(k, 2 + 4 * i as i64).unwrap();
        v.activate_kernel(&hash, sign(&kp, &hash), 3 + 4 * i as i64).unwrap();
        if i == 0 {
            v.prove_kernel(4).unwrap();
        }
    }
    // A furrow of the active kernel bad on both halves, so the run also takes the second-half reads, the failure and the kernel before.
    let place = v.kernels().unwrap().active.clone().unwrap();
    let bad = engine_geometry(SMALLEST).pages() + place.runs[0].0 + 30;
    a.flip(bad, 99);
    b.flip(bad, 99);
    let (half0, half1) = (a.0.lock().unwrap().clone(), b.0.lock().unwrap().clone());
    let mut scratch = Box::new(Scratch::new());
    let mut destination = vec![0u8; 1 << 20];
    let mut mark = OneMark(None);
    let mut dev = Still(&half0, &half1);

    COUNTING.with(|c| c.set(true));
    let result = boot(&mut dev, seed_geometry(SMALLEST), Trust::Pinned(&kp.pk), &mut mark, &mut scratch, &mut destination, &mut Unwatched);
    COUNTING.with(|c| c.set(false));

    let start = result.unwrap();
    assert_eq!(start.which, Which::Before);
    assert_eq!(&destination[..start.size as usize], &k0[..]);
    assert_eq!(ALLOCATIONS.load(Ordering::SeqCst), 0, "the seed core allocated");
    // The counter counts: the same boot's setup, counted, is not zero.
    COUNTING.with(|c| c.set(true));
    let v = vec![1u8; 64];
    COUNTING.with(|c| c.set(false));
    assert!(ALLOCATIONS.load(Ordering::SeqCst) > 0 && v.len() == 64);
}
