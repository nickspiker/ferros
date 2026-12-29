//! A signing key's picture on a kist's card (owner, 2026-12-29: "show the words and the fractal representation"; of a Julia set made for it, "yeahnah, use the real mandelbrot GPU code we have for the attest screen"; of the candidate looks, "2", the medal).
//!
//! The picture is the attest mark's own renderer (tapuwae) with the key as its salt and no text, in the signer's look (`ferros_keyface::look`).
//! It is an orb (docs/PUCK-LAYERS.md "An orb"; owner, the same day, of the gap while the card changed size: "we just sampler it like a deck item"; of the plan, "Go!"):
//! - **Drawn on the GPU and nowhere else.** tapuwae's disc kernels, recorded here and run by the GPU service, write a square of the map's own puck slot: a quick pass, then 16 fine passes into a second square.
//! - **Handed over as an arrow.** Each finished square is named to the display on the puck endpoint (`ferros_puck::call::ORB`), which answers a token; the card's page op 106 says where that orb's circle is. The display samples the square where it lies, every frame, at whatever size the card gives the circle: no pixel is copied, and a circle whose size moved shows the last square stretched until the next is drawn.
//! - **One at a time.** A square is drawn for the size the card last asked; a size asked while one is being drawn is drawn after it, so a card changing size costs no more squares than the GPU has time for.
//!
//! Without the GPU service, the map's GPU block or its puck slot (a kernel that grants the map none, or sixteen squares already held) nothing is drawn, the place stays the card's colour, and the console says why once.
//! Still on the CPU: the key's placement (`Params::new`, as ahau places a handle), and the stage's list of pixels.

use super::{cap, console, Batch};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use ferros_puck::call;
use ferros_sys::{now, us_since};

/// The GPU service (`use gpu`), the map's own block of GPU memory, its puck slot and the puck endpoint: the slots the kernel adds after the microphones' (devtest.rs `S_MIC`), as it adds the torch's, since init's grants page is full.
/// A kernel that adds none leaves them empty: the block's length reads 0 and no picture is drawn.
const S_GPU: u64 = 14;
const S_BLOCK: u64 = 15;
const S_SQUARE: u64 = 16;
/// The porch a square's memory starts with: its place's first 64 bytes, before the first byte a holder draws in (ferros_puck's and the display's offsets are past it).
const PORCH: u64 = 64;
const S_PUCK: u64 = 17;
/// The block through its handle: every access `base + (offset & mask)`, offsets into the block.
type Block = ferros_sys::Handle<S_BLOCK>;
/// The GPU's view of the block's start.
const BLOCK_VA: u64 = ferros_sys::gpu::ARENA_VA;
/// In the block: the kernel's words at its start, the stage a mebibyte in (a kernel is a few hundred words), the fine passes' sums after the stage, each as long as the picture makes it.
const CODE: u64 = 0;
const STAGE: u64 = 1 << 20;

/// What a picture is of: the key and its side in pixels.
type Of = ([u8; 32], u32);

/// The picture the card last asked for, until the worker takes it.
static WANT: ferros_heap::SpinLock<Option<Of>> = ferros_heap::SpinLock::new(None);
/// The picture the worker has in hand.
static MAKING: ferros_heap::SpinLock<Option<Of>> = ferros_heap::SpinLock::new(None);
/// The orb the display holds: what its newest square is of, and its token.
static SHOWN: ferros_heap::SpinLock<Option<(Of, u32)>> = ferros_heap::SpinLock::new(None);
/// The picture the GPU could not draw, so each draw of the card does not ask for it again; a new display, or another key or size, asks afresh.
static REFUSED: ferros_heap::SpinLock<Option<Of>> = ferros_heap::SpinLock::new(None);
/// Moved at each picture asked for: the worker sleeps on it.
static ASK: AtomicU64 = AtomicU64::new(0);
/// Moved when the orb the display holds becomes another (a key's first square, a new token after the display started again, none after a refusal): the main loop draws the card again (`done`) with that orb's op, or with none.
static DONE: AtomicU32 = AtomicU32::new(0);
/// Whether the console has been told why no picture is drawn.
static SAID: AtomicBool = AtomicBool::new(false);
/// The display started again: its orbs are gone, and the next square asks for a new one.
static FORGOT: AtomicBool = AtomicBool::new(false);

/// The key's picture as a circle `side` pixels across with its top left at (x, y): the orb's op when the display holds a square of this key (of any size: the display samples it to the circle), and a square at this size asked of the worker when the newest is of another.
/// Only for a batch that is drawn (a page's height is laid out first into one that is thrown away).
pub(super) fn show(b: &mut Batch, x: i64, y: i64, side: i64, key: &[u8; 32]) {
    if !b.scrolled {
        return;
    }
    // A whole count of pixel pairs, so the circle's centre lies between pixels and its square's centre between texels.
    let of: Of = (*key, side as u32 & !1);
    let shown = *SHOWN.lock();
    if let Some((_, token)) = shown.filter(|s| s.0 .0 == of.0) {
        b.orb(x + side / 2, y + side / 2, of.1, token);
    }
    if shown.map(|s| s.0) != Some(of) && *MAKING.lock() != Some(of) && *REFUSED.lock() != Some(of) && WANT.lock().replace(of) != Some(of) {
        ASK.fetch_add(1, Ordering::AcqRel);
        ferros_sys::wake(&ASK, 1);
    }
}

/// The display started again: it holds no orb of the map's, and the next card shown asks for its picture anew.
pub(super) fn forget() {
    // The flag first: a worker that reads it under `SHOWN`'s lock (`told`) names no orb of the display that went.
    FORGOT.store(true, Ordering::Release);
    *SHOWN.lock() = None;
    *REFUSED.lock() = None;
}

/// The orb the display holds now, after a hand-over it took: the card drawn again (`DONE`) when it is another key's or another token's.
/// A display that started again since that hand-over began (`FORGOT` still set: `hand` takes it at its start) holds nothing this worker knows of, so no orb is named and the card's next draw asks anew.
fn told(of: Of, token: u32) {
    let mut s = SHOWN.lock();
    let changed = if FORGOT.load(Ordering::Acquire) { s.take().is_some() } else { s.replace((of, token)).is_none_or(|p| p.0 .0 != of.0 || p.1 != token) };
    drop(s);
    if changed {
        DONE.fetch_add(1, Ordering::AcqRel);
    }
}

/// No orb named: a hand-over the display refused leaves the card with a token the display does not hold (the Pro, 2026-12-29, after a display's restart: "the first left out: no orb of its token" for as long as the card stood).
fn untold() {
    if SHOWN.lock().take().is_some() {
        DONE.fetch_add(1, Ordering::AcqRel);
    }
}

/// The worker's count of first squares handed over, when it moved from `seen`: the main loop's cue to draw the card again.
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

/// The map's square as the worker keeps it: its base (the CPU's address of its first byte past the porch) and its place in the squares' window (`ferros_sys::square`, both read again after every resize: the kernel moves a square that outgrows its place, its bytes kept), the bytes it holds, the square the display reads (offset and bytes), and the orb's token there.
struct Slot {
    base: u64,
    at: u64,
    held: u64,
    shown: Option<(u64, u64)>,
    token: u32,
}

impl Slot {
    /// A place for a square of `bytes` clear of the one the display reads: the start when it ends before that one begins, else straight after that one. The map's square grown to hold it; None when the kernel gives no more (the pool is out, said on its console) or the map was granted no square.
    fn place(&mut self, grants: u64, bytes: u64) -> Option<u64> {
        let off = match self.shown {
            Some((at, len)) if bytes > at => at + len,
            _ => 0,
        };
        if off + bytes > self.held {
            // The service makes the map's tables again at its next call, which the job that follows is; the square's base and place are the kernel's answer after the resize, never the ones from before it.
            ferros_sys::square_size(cap(grants, S_SQUARE), off + bytes)?;
            (self.base, self.at, self.held) = ferros_sys::square(cap(grants, S_SQUARE))?;
            // WHY the test: the bytes held are the kernel's answer; fewer than asked is no room for this square.
            if off + bytes > self.held {
                return None;
            }
        }
        Some(off)
    }

    /// Where the map's GPU jobs find byte `off` of the square past its porch: the squares' window in a GPU view, the square's place, its porch.
    fn gpu(&self, off: u64) -> u64 {
        ferros_sys::squares::GPU_BASE + self.at + PORCH + off
    }

    /// The square at `off`, `d` a side, filled with opaque black (all ones: what the disc has tapered to at its rim, and the passes write only the staged pixels).
    fn black(&self, off: u64, d: u32) {
        let n = (ferros_puck::square_bytes(d as u64) / 8) as usize;
        // SAFETY: the square lies inside the bytes the kernel says the slot holds (`place`), mapped read-write for this process from `base`, and the display reads another square (`place` keeps clear of the shown one).
        unsafe { core::slice::from_raw_parts_mut((self.base + off) as *mut u64, n) }.fill(u64::MAX);
        ferros_sys::gpu::wrote((self.base + off) as *const u8, 8 * n);
    }

    /// The square at `off` handed to the display as the orb's newest (`call::ORB`), answered once the display has taken it. A display that knows no such orb (it started again) is asked for a new one. True when it took it.
    fn hand(&mut self, grants: u64, off: u64, d: u32) -> bool {
        if FORGOT.swap(false, Ordering::AcqRel) {
            self.token = 0;
        }
        for _ in 0..2 {
            let mut m = [0u8; call::ORB_BYTES];
            m[0] = call::ORB;
            m[1..5].copy_from_slice(&self.token.to_le_bytes());
            m[5..9].copy_from_slice(&(off as u32).to_le_bytes());
            m[9..11].copy_from_slice(&(d as u16).to_le_bytes());
            let mut r = [call::REFUSED; call::ORB_REPLY];
            // A plain call, not a live one: while the display is starting again nobody receives on the endpoint, a live call is answered ERR at once, and the map took that for the display's no (on the Pro, 2026-12-29: "no key pictures: the display did not take the square" after a display restart). A plain call waits on the endpoint for the display that comes.
            let n = ferros_sys::call(cap(grants, S_PUCK), &m, &mut r);
            if n != ferros_sys::ERR && r[0] == call::OK {
                self.token = u32::from_le_bytes([r[1], r[2], r[3], r[4]]);
                self.shown = Some((off, ferros_puck::square_bytes(d as u64)));
                return true;
            }
            // Refused under a token: the display's orbs are not the ones this map was told of. Once more as a new orb.
            if self.token == 0 {
                break;
            }
            self.token = 0;
        }
        false
    }
}

/// The picture's making and its hand-over, on a thread of its own: asleep on `ASK` until a card asks.
pub(super) extern "C" fn worker(grants: u64) -> ! {
    // No base and no place until the first resize gives the square its first frames (`place`).
    let mut slot = Slot { base: 0, at: 0, held: 0, shown: None, token: 0 };
    loop {
        let n = ASK.load(Ordering::Acquire);
        let Some(of) = WANT.lock().take() else {
            ferros_sys::wait_world(&ASK, n, 0);
            continue;
        };
        *MAKING.lock() = Some(of);
        let made = make(grants, &mut slot, of);
        *MAKING.lock() = None;
        // Made, and the display holds no orb of it (it started again meanwhile, `told`): the card drawn again, which asks anew now that this picture is no longer in hand.
        if made.is_ok() && SHOWN.lock().map(|s| s.0) != Some(of) {
            DONE.fetch_add(1, Ordering::AcqRel);
        }
        if let Err(why) = made {
            if WANT.lock().is_none() {
                *REFUSED.lock() = Some(of);
            }
            if !SAID.swap(true, Ordering::AcqRel) {
                console(grants, alloc::format!("map: no key pictures: {why}\n").as_bytes());
            }
        }
    }
}

/// One picture drawn and handed over: the quick pass's square first, then the 16 fine passes' in a second square in its place. An error's words when nothing of it reached the display.
fn make(grants: u64, slot: &mut Slot, of: Of) -> Result<(), alloc::string::String> {
    let (key, d) = of;
    // WHY the test: a side past a square's 16 bits or under a pixel pair is no square the display takes.
    if d < 2 || d > ferros_puck::SIDE_MOST as u32 {
        return Err(alloc::format!("a side of A#{d} pixels is no square"));
    }
    let row = ferros_puck::row(d as u64) as u32;
    let bytes = ferros_puck::square_bytes(d as u64);
    let mut stage = Vec::new();
    tapuwae::gpu::disc_square_stage(d, row, |i| stage.push(i));
    let at_sums = STAGE + 4 * stage.len() as u64;
    let end = at_sums + 16 * stage.len() as u64;
    // WHY: the handle masks every offset by the block's size, so past its end the stage and the sums would wrap onto the kernel's words without a fault; and a block not granted is length 0.
    if Block::len() < end {
        return Err(alloc::format!("the GPU block granted is G#{:X} bytes and a picture A#{d} pixels a side takes G#{end:X}", Block::len()));
    }
    let t0 = now();
    let p = tapuwae::Params::new(&key, "");
    let placed = us_since(t0);
    for (i, s) in stage.iter().enumerate() {
        Block::write32(STAGE + 4 * i as u64, *s);
    }
    let look = ferros_keyface::look();
    let groups = (stage.len() / 16) as u32;
    let gone = || WANT.lock().is_some();
    // The quick pass, into a square the display does not read, and shown.
    let Some(q) = slot.place(grants, bytes) else { return Err(alloc::format!("the map's square holds G#{:X} bytes and the kernel gave no more for a square of G#{bytes:X} (the pool is out, or the map was granted no square)", slot.held)) };
    slot.black(q, d);
    let Some(quick) = run(grants, "key quick", &[slot.gpu(q), BLOCK_VA + STAGE], groups, || tapuwae::gpu::disc_square_quick_kernel(d, row, &p, &look)) else { return Err("the GPU service did not run the quick pass".into()) };
    let t1 = now();
    if !slot.hand(grants, q, d) {
        untold();
        return Err("the display did not take the square".into());
    }
    let handed = us_since(t1);
    told(of, slot.token);
    // The fine passes, into the other square while the display shows the quick one, then that one shown; left at the quick pass when another picture is asked for meanwhile.
    let Some(f) = slot.place(grants, bytes) else { return Ok(()) };
    slot.black(f, d);
    let t2 = now();
    let (mut compile, mut job) = (0, 0);
    for m in 0..16u32 {
        if gone() {
            return Ok(());
        }
        let Some((c, j)) = run(grants, "key fine", &[slot.gpu(f), BLOCK_VA + STAGE, BLOCK_VA + at_sums], groups, || tapuwae::gpu::disc_square_fine_kernel(d, row, &p, &look, m)) else {
            console(grants, alloc::format!("map: a key's picture stays at its quick pass: the GPU service did not run fine pass A#{m}\n").as_bytes());
            return Ok(());
        };
        compile += c;
        job += j;
    }
    let fine = us_since(t2);
    let t3 = now();
    let shown = slot.hand(grants, f, d);
    // The fine square may be a new orb's (the display started again between the two hand-overs), and a refusal leaves none.
    if shown {
        told(of, slot.token);
    } else {
        untold();
    }
    console(grants, alloc::format!("map: a key's orb A#{d} pixels a side, A#{} pixels staged: placed in A#{placed} us; quick pass compiled in A#{} us, run in A#{} us, taken by the display in A#{handed} us; 16 fine passes in A#{fine} us (compiles A#{compile} us, jobs A#{job} us), {} in A#{} us; the square holds G#{:X} bytes\n", stage.len(), quick.0, quick.1, if shown { "taken" } else { "not taken" }, us_since(t3), slot.held).as_bytes());
    if !shown {
        return Err("the display did not take the fine passes' square".into());
    }
    Ok(())
}
