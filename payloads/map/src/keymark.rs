//! A signing key's picture on a kist's card (owner, 2026-12-29: "show the words and the fractal representation"; of a Julia set made for it, "yeahnah, use the real mandelbrot GPU code we have for the attest screen"; of the candidate looks, "2", the medal).
//!
//! The picture is the attest mark's own renderer (tapuwae) with the key as its salt and no text, in the signer's look (`ferros_keyface::look`), a disc on the card's colour.
//! It is drawn on the GPU and nowhere else (owner, 2026-12-29: "I'd pull the CPU version and implement the GPU straight ... A hang and a no render is fine until we get it working"): tapuwae's disc kernels, recorded here and run by the GPU service into the map's own block of GPU memory, as ahau draws the attest button.
//! Without the GPU service or the block (a kernel that grants the map neither) the picture's place stays the card's colour, and the console says why once.
//!
//! What stays on the CPU: the key's placement (`Params::new`, as ahau places a handle), and the hand-over, which reads the GPU's pixels from the block, lays the card's colour under them and sends them to the display as the page's one picture (ops 95 to 98, device.rs `hand`).
//! That place is the Device page's picture's too: whichever page handed over last holds it, and each asks again when it is shown (`forget`).
//! A display that takes a picture from the block where it lies would end the copy; it has no such op yet.

use super::{cap, console, device, Batch, S_DISPLAY};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use ferros_sys::{now, us_since};

/// The GPU service (`use gpu`) and the map's own block of GPU memory, as the kernel grants them to ahau and wallgen.
/// The two slots after the microphones' (devtest.rs `S_MIC`), which the kernel adds after the map's last as it adds the torch's: init's grants page is full.
/// A kernel that adds neither leaves them empty: the block's length reads 0 and no picture is drawn.
const S_GPU: u64 = 14;
const S_BLOCK: u64 = 15;
/// The block through its handle: every access `base + (offset & mask)`, offsets into the block.
type Block = ferros_sys::Handle<S_BLOCK>;
/// The GPU's view of the block's start.
const BLOCK_VA: u64 = ferros_sys::gpu::ARENA_VA;
/// The kernel's words at the block's start, the pixels a mebibyte in (a kernel is a few thousand words, G#2000 of them a 16th of that room); the stage and the sums follow the pixels, each as long as the picture makes it.
const CODE: u64 = 0;
const FRAME: u64 = 1 << 20;

/// What a picture is of: the key, its side in pixels, and the colour around its disc.
type Of = ([u8; 32], u32, u32);

/// The picture the card last asked for, until the worker takes it.
static WANT: ferros_heap::SpinLock<Option<Of>> = ferros_heap::SpinLock::new(None);
/// The picture the worker has in hand.
static MAKING: ferros_heap::SpinLock<Option<Of>> = ferros_heap::SpinLock::new(None);
/// The picture the display holds, by what it is of and its name.
static SENT: ferros_heap::SpinLock<Option<(Of, [u8; 32])>> = ferros_heap::SpinLock::new(None);
/// The picture the GPU could not draw, so each draw of the card does not ask for it again; a new display, or another key or size, asks afresh.
static REFUSED: ferros_heap::SpinLock<Option<Of>> = ferros_heap::SpinLock::new(None);
/// Moved at each picture asked for: the worker sleeps on it.
static ASK: AtomicU64 = AtomicU64::new(0);
/// Moved at each picture handed over: the main loop draws the card again (`done`).
static DONE: AtomicU32 = AtomicU32::new(0);
/// Whether the console has been told there is no GPU for the map.
static SAID: AtomicBool = AtomicBool::new(false);

/// The key's picture with its top left at (x, y), `side` pixels square, on `ground`: drawn when the display holds it, else asked of the worker, its place left the card's own colour until it comes.
/// Only for a batch that is drawn (a page's height is laid out first into one that is thrown away).
pub(super) fn show(b: &mut Batch, x: i64, y: i64, side: i64, key: &[u8; 32], ground: u32) {
    if !b.scrolled {
        return;
    }
    let of: Of = (*key, side as u32, ground);
    if let Some((_, name)) = SENT.lock().as_ref().filter(|s| s.0 == of) {
        b.picture(x, y, side as u32, side as u32, name);
        return;
    }
    if *MAKING.lock() != Some(of) && *REFUSED.lock() != Some(of) && WANT.lock().replace(of) != Some(of) {
        ASK.fetch_add(1, Ordering::AcqRel);
        ferros_sys::wake(&ASK, 1);
    }
}

/// The display's one picture is another's now (the Device page handed its own over, or the display started again): the next card shown asks again.
pub(super) fn forget() {
    *SENT.lock() = None;
    *REFUSED.lock() = None;
}

/// The worker's count of pictures handed over, when it moved from `seen`: the main loop's cue to draw the card again.
pub(super) fn done(seen: u32) -> Option<u32> {
    let n = DONE.load(Ordering::Acquire);
    (n != seen).then_some(n)
}

/// The page's form with its constants apart (docs/TOKA.md, the demo build), as ahau asks for its mark's kernels.
#[cfg(target_arch = "wasm32")]
fn valhall_loose() {
    valhall::ssa::wgsl::loose(true);
}

/// One kernel through the GPU service, as ahau runs the attest mark's (payloads/ahau `gpu_run`): recorded and compiled by `make`, its words into the block's start, its uniforms `addrs` then the kernel's constants.
/// The compile's and the job's times in microseconds, or None when there is no service receiving or the job did not run.
fn run(grants: u64, what: &str, addrs: &[u64], groups: u32, make: impl FnOnce() -> tapuwae::gpu::Compiled) -> Option<(u64, u64)> {
    use ferros_sys::gpu::request::{run_head, Code, RUN_HEAD};
    let t0 = now();
    #[cfg(target_arch = "wasm32")]
    valhall_loose();
    let k = make();
    let compile = us_since(t0);
    #[cfg(not(target_arch = "wasm32"))]
    let words = &k.words;
    #[cfg(target_arch = "wasm32")]
    let words = {
        ferros_sys::gpu::shader(k.page[1], k.wgsl.as_bytes());
        &k.page
    };
    Block::write_words(CODE, words);
    // A run's head, its uniforms, then [n u8]["map"][n u8][the kernel's name] (payloads/gpu `label`: a failure says whose job it was).
    let nu = addrs.len() + k.consts.len();
    let mut msg = alloc::vec![0u8; RUN_HEAD + 8 * nu];
    run_head(&Code { preload: 0x1000u16 | if k.regs64 { 0x8000 } else { 0 }, at: CODE, words: words.len() as u64 }, (groups, 1), nu as u8, &mut msg);
    for (i, a) in addrs.iter().chain(k.consts.iter()).enumerate() {
        msg[RUN_HEAD + 8 * i..RUN_HEAD + 8 + 8 * i].copy_from_slice(&a.to_le_bytes());
    }
    for name in [&b"map"[..], what.as_bytes()] {
        msg.push(name.len() as u8);
        msg.extend_from_slice(name);
    }
    drop(k);
    let mut reply = [1u8, 0, 0, 0, 0];
    let n = ferros_sys::call_live(cap(grants, S_GPU), &msg, &mut reply);
    (n != ferros_sys::ERR && reply[0] == 0).then(|| (compile, u32::from_le_bytes([reply[1], reply[2], reply[3], reply[4]]) as u64))
}

/// The frame as the display's texels (3 bytes a pixel, row by row), the card's colour under it.
/// The mark in front, the ground under it: each channel is the mark's code times its coverage (tapuwae `pack16`, white and whole coverage at 2^14), and the ground takes the coverage left.
fn texels(side: usize, ground: u32) -> Vec<u8> {
    let g = [(ground >> 16) & 0xFF, (ground >> 8) & 0xFF, ground & 0xFF];
    let mut t = Vec::with_capacity(side * side * 3);
    for i in 0..(side * side) as u64 {
        let v = Block::read64(FRAME + 8 * i);
        let left = (1u64 << 14) - (v >> 48);
        for ch in 0..3 {
            // The mark's share as an 8-bit code (2^14 to 256 by the shift), the ground's by the coverage left.
            let code = (((v >> (16 * ch)) & 0xFFFF) >> 6) + ((g[ch] as u64 * left) >> 14);
            // WHY the lesser: white at whole coverage is 2^14 exactly, which the shift makes 256, one past a byte.
            t.push(code.min(255) as u8);
        }
    }
    t
}

/// The picture's making and its hand-over, on a thread of its own: asleep on `ASK` until a card asks.
pub(super) extern "C" fn worker(grants: u64) -> ! {
    let display = cap(grants, S_DISPLAY);
    loop {
        let n = ASK.load(Ordering::Acquire);
        let Some(of) = WANT.lock().take() else {
            ferros_sys::wait_world(&ASK, n, 0);
            continue;
        };
        *MAKING.lock() = Some(of);
        let held = make(grants, display, of);
        *MAKING.lock() = None;
        if !held && WANT.lock().is_none() {
            *REFUSED.lock() = Some(of);
        }
    }
}

/// One picture drawn and handed over: the quick pass shown first, then the 16 fine passes' picture in its place. False when the GPU did not draw it or the display did not take it.
fn make(grants: u64, display: u64, of: Of) -> bool {
    let (key, side, ground) = of;
    // The disc in tapuwae's square of side 2r + 4, so r from the side asked for; the square is `n` across, a pixel or less inside the place the card left.
    let r = (side as usize - 4) / 2;
    let n = 2 * r + 4;
    let mut stage = Vec::new();
    tapuwae::gpu::button_stage(r as f32, |i| stage.push(i));
    let at_stage = FRAME + 8 * (n * n) as u64;
    let at_sums = at_stage + 4 * stage.len() as u64;
    let end = at_sums + 16 * stage.len() as u64;
    // WHY: the handle masks every offset by the block's size, so past its end the stage and the sums would wrap onto the kernel's words and the pixels without a fault; and a block not granted is length 0.
    if Block::len() < end {
        if !SAID.swap(true, Ordering::AcqRel) {
            console(grants, alloc::format!("map: no key pictures: the GPU block granted is G#{:X} bytes and a picture A#{n} pixels a side takes G#{end:X}\n", Block::len()).as_bytes());
        }
        return false;
    }
    let t0 = now();
    let p = tapuwae::Params::new(&key, "");
    let placed = us_since(t0);
    // No pass writes outside the circle: the frame zeroed once, then the stage.
    Block::fill64(FRAME, (n * n) as u64, 0);
    for (i, s) in stage.iter().enumerate() {
        Block::write32(at_stage + 4 * i as u64, *s);
    }
    let look = ferros_keyface::look();
    let groups = (stage.len() / 16) as u32;
    let addrs = [BLOCK_VA + FRAME, BLOCK_VA + at_stage, BLOCK_VA + at_sums];
    let gone = || WANT.lock().is_some();
    let Some(quick) = run(grants, "key quick", &addrs[..2], groups, || tapuwae::gpu::disc_quick_staged_kernel(r as f32, &p, &look)) else {
        if !SAID.swap(true, Ordering::AcqRel) {
            console(grants, b"map: no key pictures: the GPU service did not run the quick pass\n");
        }
        return false;
    };
    let show = |t: Vec<u8>| {
        let name = ferros_kept::picture::name(&t);
        // Another picture asked for meanwhile ends this hand-over: the display then holds a part of this one, which the next whole picture replaces.
        if device::hand(display, grants, &gone, &name, &t) != Some(true) {
            return false;
        }
        *SENT.lock() = Some((of, name));
        device::forget();
        DONE.fetch_add(1, Ordering::AcqRel);
        true
    };
    let t1 = now();
    if !show(texels(n, ground)) {
        return false;
    }
    let handed = us_since(t1);
    let t2 = now();
    let (mut compile, mut job) = (0, 0);
    for m in 0..16u32 {
        if gone() {
            return true;
        }
        let Some((c, j)) = run(grants, "key fine", &addrs, groups, || tapuwae::gpu::disc_fine_kernel(r as f32, &p, &look, m)) else {
            console(grants, alloc::format!("map: a key's picture stays at its quick pass: the GPU service did not run fine pass A#{m}\n").as_bytes());
            return true;
        };
        compile += c;
        job += j;
    }
    let fine = us_since(t2);
    let shown = show(texels(n, ground));
    console(grants, alloc::format!("map: a key's picture A#{n} pixels a side, A#{} pixels staged, on the GPU: placed in A#{placed} us; quick pass compiled in A#{} us, run in A#{} us, handed to the display in A#{handed} us; 16 fine passes in A#{fine} us (compiles A#{compile} us, jobs A#{job} us){}\n", stage.len(), quick.0, quick.1, if shown { "" } else { ", not handed over" }).as_bytes());
    true
}
