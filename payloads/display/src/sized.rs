//! A circle's buffer at its own size, which the GPU's item points at (owner, 2026-12-13: "We maintain at the VERY LEAST two buffers that has the icon in it, the first is the original 256x256 ... then a second buffer that tracks the size of the deck item we draw the outer circle colour and trim first, then sample the image underneath the circle. This second buffer is what the live deck circle interior points to. We then make another buffer when the size changes, draw into that with the ring and icon to size and repeat until we get a buffer from the puck that's sized, ringed and ready.").
//!
//! Every circle of the deck that is not a puck's square (a kist's icon, a puck's own icon until its square is ready, a loading pie, the slate, the ferros mark) is drawn once into a square of canvas pixels at the circle's side d, in the sprite arena (the display's GPU block), and the deck's kernel composes it as it composes a puck's square (gpu_layout.rs `item::OWN`): one to one while the circle is shown at the buffer's side and turn, sampled thru the entry's transform while it is not. Nothing of such a circle is in the canvas, and a frame that moves it (a pan, a pinch, a turn, a drag) draws no pixel of it on the CPU.
//! A buffer is drawn when its circle has none, when what it shows changes (`key`: the icon, the theme, lit, the pie), and, in a frame the map does not call moving, when the circle's side or turn is no longer the buffer's: a new buffer at the new side, and the arrow goes to it. While the circle moves the GPU samples the buffer it has.
//! The render thread's: a scene places each circle (`place`), `gpu::deck` reads the entries before each job (`entries`), and every deck job is waited for, so no job reads a buffer the render thread draws.
//! A circle at rest whose buffer is of another size is not drawn by the render thread (owner, 2026-12-14: "the CPU can only touch unpointed memory and when it's ready we change the pointer ... if it took 1s, would it freeze?"; until then it was, in place, 28 ms for seven circles in the frame a pack landed): each circle has a second buffer's room, the circles' thread (`worker`) draws into the one no arrow points at, and the scene after it is drawn takes it (`place`), the other becoming the spare. Only a circle with no buffer of what it shows is still drawn where it is placed, since it has nothing to show meanwhile.

use crate::draw::{self, Px};
use core::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use crate::gpu_layout::{glow as gl, item as e, item_box, item_place, GLOW_WORDS, ITEMS_AT, ITEMS_MAX, ITEM_WORDS};

/// A scene's circles (main.rs `SCENE`: a circle's index is a byte).
const CIRCLES: usize = 1 << 8;

/// Circle i's buffer: its place in the arena (words) and the words it holds there, its side, the circle as it lies in it (centre and radius, Q8 texels) and the turn (Q14) it was drawn at, the circle it was drawn for (`want`: where in its square's corner pixel the centre lay, and the radius, Q8 pixels; the buffer's own unless the arena had no room for that side), what it shows (`key`), and whether it is drawn.
#[derive(Clone, Copy)]
struct Buf {
    off: usize,
    cap: usize,
    d: u32,
    at: (i64, i64, i64),
    want: (i64, i64, i64),
    c: i16,
    s: i16,
    key: [i64; 3],
    valid: bool,
    /// The circle's other room in the arena (place and words), which no arrow points at: where the circles' thread draws its next buffer.
    spare: (usize, usize),
}
const NONE: Buf = Buf { off: 0, cap: 0, d: 0, at: (0, 0, 0), want: (0, 0, 0), c: 0, s: 0, key: [0; 3], valid: false, spare: (0, 0) };
static mut BUFS: [Buf; CIRCLES] = [NONE; CIRCLES];

/// What a circle's buffer shows, as whoever draws it needs it: its pie over its icon while it loads, the ferros mark on black, its icon, or a disc of one colour (the slate, or the theme's lit).
#[derive(Clone, Copy)]
pub enum What {
    Pie(Option<&'static draw::Mips>, ferros_glow::pie::Shares),
    Logo,
    Icon(&'static draw::Mips),
    Disc(u32),
}

/// A buffer drawn: cleared, then the circle where it lies in its square (`at`: centre and radius, Q8 texels), its art two pixels past its edge, its face turned (tc, ts).
fn paint(px: &mut [Px], stride: usize, side: usize, at: (i64, i64, i64), tc: i64, ts: i64, what: What) {
    px.fill(0);
    let r = at.2 + 512;
    match what {
        What::Pie(mp, shares) => {
            draw::pie(px, stride, side, at.0, at.1, r, tc, ts, mp, shares);
        }
        What::Logo => {
            draw::logo(px, stride, side, at.0, at.1, r, tc, ts, true);
            draw::disc(px, stride, side, at.0, at.1, r, 0);
        }
        What::Icon(mp) => {
            draw::icon(px, stride, side, at.0, at.1, r, tc, ts, mp);
        }
        What::Disc(fill) => {
            draw::disc(px, stride, side, at.0, at.1, r, fill);
        }
    }
}

/// Circle i's buffer for the circles' thread to draw: its room in the arena (the circle's spare), the buffer as `Buf` holds one, and what it shows.
#[derive(Clone, Copy)]
struct Job {
    off: usize,
    cap: usize,
    d: u32,
    at: (i64, i64, i64),
    want: (i64, i64, i64),
    c: i16,
    s: i16,
    key: [i64; 3],
    what: What,
}
const NO_JOB: Job = Job { off: 0, cap: 0, d: 0, at: (0, 0, 0), want: (0, 0, 0), c: 0, s: 0, key: [0; 3], what: What::Logo };
/// By circle: written by the render thread while the circle's `STATE` is `IDLE`, read by the circles' thread while it is `ASKED`, and by the render thread again once it is `DRAWN`.
static mut JOBS: [Job; CIRCLES] = [NO_JOB; CIRCLES];
const IDLE: u8 = 0;
const ASKED: u8 = 1;
const DRAWN_NOW: u8 = 2;
static STATE: [AtomicU8; CIRCLES] = [const { AtomicU8::new(IDLE) }; CIRCLES];
/// The circles asked for, in order: the render thread writes a circle and its asking's generation at `ASKS & 255` and moves `ASKS`; the circles' thread takes from `TAKEN & 255` and moves `TAKEN`. A circle is asked for once until its buffer is taken, so at most `CIRCLES` lie between the two.
static mut RING: [(u8, u64); CIRCLES] = [(0, 0); CIRCLES];
static ASKS: AtomicU64 = AtomicU64::new(0);
static TAKEN: AtomicU64 = AtomicU64::new(0);
/// Moved by `settle`: an asking of an earlier generation is not drawn.
static AGE: AtomicU64 = AtomicU64::new(0);
/// The circles' thread's stack, 32 KiB as a publish worker's.
static mut STACK: [u8; 1 << 15] = [0; 1 << 15];
/// Measuring: the buffers the circles' thread drew since its queue was last empty, their time and the longest, counter ticks.
static mut WORKED: (u64, u64, u64) = (0, 0, 0);

/// The circles' thread: asleep until a circle is asked for, then each asked circle's buffer drawn into its spare room, the render thread rung when one is ready (`puck::redraw`: the deck's last frame again, which takes it).
/// An asking older than `AGE` is passed over. A buffer drawn across a change of the bake is not handed over (its colours are of two bakes): the circle is idle again and the next resting scene asks anew.
extern "C" fn worker(_: u64) -> ! {
    loop {
        let (t, a) = (TAKEN.load(Ordering::SeqCst), ASKS.load(Ordering::SeqCst));
        if t == a {
            // Measuring: what the queue's run came to, said as it empties.
            let (n, ticks, longest) = unsafe { WORKED };
            if n != 0 {
                unsafe { WORKED = (0, 0, 0) };
                let us = |v: u64| v * 1_000_000 / ferros_sys::freq();
                ferros_sys::console(unsafe { super::PANIC_GRANTS }, alloc::format!("display: circles' buffers: A#{n} drawn off the render thread in A#{} us, the longest A#{} us\n", us(ticks), us(longest)).as_bytes());
            }
            ferros_sys::wait(&ASKS, a, 0);
            continue;
        }
        // SAFETY: the render thread wrote this place before it moved `ASKS` past it, and writes it again only after `TAKEN` has passed it by a whole ring.
        let (i, age) = unsafe { RING[(t & 255) as usize] };
        let i = i as usize;
        if age == AGE.load(Ordering::SeqCst) {
            // SAFETY: the circle is `ASKED`, so the render thread leaves its job and its spare room alone until this thread says `DRAWN_NOW` or `settle` has seen `TAKEN` pass it; the room lies inside the arena (`place` gave it out) and no arrow points at it.
            let j = unsafe { JOBS[i] };
            let stride = ferros_puck::row(j.d as u64) as usize;
            let px = unsafe { core::slice::from_raw_parts_mut((super::ARENA as *mut Px).add(j.off), stride * j.d as usize) };
            let (bake, t0) = (crate::bake::generation(), ferros_sys::now());
            paint(px, stride, j.d as usize, j.at, j.c as i64, j.s as i64, j.what);
            let ticks = ferros_sys::now() - t0;
            unsafe { WORKED = (WORKED.0 + 1, WORKED.1 + ticks, if ticks > WORKED.2 { ticks } else { WORKED.2 }) };
            STATE[i].store(if crate::bake::generation() == bake { DRAWN_NOW } else { IDLE }, Ordering::SeqCst);
            crate::puck::redraw();
        }
        TAKEN.store(t + 1, Ordering::SeqCst);
        ferros_sys::wake(&TAKEN, 1);
    }
}

/// The circles' thread started, at the display's start with the publish workers; false when the kernel gave none (every buffer is then drawn where it is placed, as before).
pub fn start() -> bool {
    // SAFETY: the one use of the stack, before the thread exists.
    let stack = unsafe { &mut *(&raw mut STACK) };
    unsafe { draw::OWN_STACK = (stack.as_ptr() as usize, stack.len()) };
    let up = ferros_sys::thread_spawn(worker, stack, 0) == 0;
    unsafe { THREAD = up };
    up
}
static mut THREAD: bool = false;

/// The circles' thread at rest with nothing asked: what it was drawing is finished, and what was asked and not begun is passed over. Before the render thread changes what that thread reads or writes (the arena given out anew, an icon's texels, every buffer forgotten).
/// Asleep on the thread's own count meanwhile: at most the one buffer it has begun.
pub fn settle() {
    AGE.fetch_add(1, Ordering::SeqCst);
    loop {
        let t = TAKEN.load(Ordering::SeqCst);
        if t == ASKS.load(Ordering::SeqCst) {
            break;
        }
        ferros_sys::wait(&TAKEN, t, 0);
    }
    for s in &STATE {
        s.store(IDLE, Ordering::SeqCst);
    }
}
/// The circles the last scene left to the GPU: each one's side and its entry of the arrow table (`entries`), and by circle its square on the glass (corner and side), None where the scene draws it into the canvas or it is not on the glass.
static mut ENTRIES: [(u32, [u32; ITEM_WORDS as usize]); ITEMS_MAX as usize] = [(0, [0; ITEM_WORDS as usize]); ITEMS_MAX as usize];
static mut ENTRIES_N: usize = 0;
static mut SQUARE: [Option<(i64, i64, i64)>; CIRCLES] = [None; CIRCLES];
/// By circle, the entry it last had and a count that goes up each time its entry changes or its buffer is drawn again (`serial`): while the count stands the circle's pixels on the glass are the same, and its box is not owed (main.rs, the scene's damage).
static mut LAST_ENTRY: [[u32; ITEM_WORDS as usize]; CIRCLES] = [[0; ITEM_WORDS as usize]; CIRCLES];
static mut SERIAL: [u64; CIRCLES] = [0; CIRCLES];
/// Measuring: the buffers drawn in the scene under way and the time they took, said at its end (`scene_end`).
static mut DRAWN: (u32, u64, u32, u32) = (0, 0, 0, 0);
/// The arena started over at this scene's start (main.rs `arena_turn`): a scene that still finds no room does not ask for it to start over again, which would draw every buffer anew each scene and change nothing.
static mut TURNED: bool = false;

/// The glows of the last scene, for the deck's kernel (owner, 2026-12-13: "glows need worked out on a GPU kernel"): each an entry of the glow table (gpu_layout.rs `glow`), in the scene's order (the first in front). A scene has at most `CIRCLES` circles and a circle one glow, so the table's `ITEMS_MAX` hold them.
static mut GLOWS: [[u32; GLOW_WORDS as usize]; ITEMS_MAX as usize] = [[0; GLOW_WORDS as usize]; ITEMS_MAX as usize];
static mut GLOWS_N: usize = 0;
/// The GPU composes the glows (the last scene's `on`): the canvas holds none.
static mut GLOWS_ON: bool = false;

/// A flight to or from an open page (main.rs `FLY`; owner, 2026-12-13, of the CPU's paths behind the compose: "All the things"): the page's circle, an entry of the arrow table in front of every other (its buffer the page's text layer, its plane the page's ground), and how much of the deck shows behind it, Q15. None and whole for every other scene.
static mut FRONT: Option<[u32; ITEM_WORDS as usize]> = None;
static mut WHOLE: u32 = 1 << 15;

/// This scene is a flight's frame: the page's circle `entry` in front (None when this frame shows none of it: under a pixel across), and `whole` (Q15) of every other circle and glow showing. Said after `scene_start`, which takes both back.
pub fn front(entry: Option<[u32; ITEM_WORDS as usize]>, whole: u32) {
    unsafe {
        FRONT = entry;
        WHOLE = whole;
    }
}

/// The last scene's flight (`front`): the page's circle, and how much of the deck shows (2^15, whole, with no flight).
pub fn flight() -> (Option<[u32; ITEM_WORDS as usize]>, u32) {
    unsafe { (FRONT, WHOLE) }
}

/// The arena started over because it was full (main.rs `arena_turn`).
pub fn turned() {
    forget();
    unsafe { TURNED = true };
}

/// The arena's room is given out from its start again, or what the buffers show is no longer right (main.rs: `arena_turn`, a scene handed over, an icon put): every buffer is drawn again when a scene next places its circle. The circles the last scene left to the GPU stay as they are until then: their buffers' pixels are still there (nothing writes the arena before the next scene's `place`), and a deck job before that scene (a bar's rect, a puck's flip) composes them as the glass shows them.
pub fn forget() {
    settle();
    unsafe { BUFS = [NONE; CIRCLES] };
}

/// A scene's start: no circle is left to the GPU until `place` says so, no glow until `glow` does, and no flight until `front` does. `on`: the GPU composes the deck's circles now and no page stands open at rest, so the glows are its too.
pub fn scene_start(on: bool) {
    unsafe {
        SQUARE = [None; CIRCLES];
        ENTRIES_N = 0;
        GLOWS_N = 0;
        GLOWS_ON = on && super::DECK_BLOCK != 0;
        DRAWN = (0, 0, 0, 0);
        FRONT = None;
        WHOLE = 1 << 15;
    }
}

/// Whether the GPU composes the glows (the scene draws none into the canvas).
pub fn glows_on() -> bool {
    unsafe { GLOWS_ON }
}

/// A glow of this scene, as `draw::glow_log` takes it (centre and radius Q8 pixels, the colour a theme's G#RRGGBB, the peak of 255, the reach 1/`frac` of the radius, the fade over 2^`oct_log2` octaves, the multiply Q16), into the table the deck's kernel reads (gpu_deck.rs `glow`), in the scene's order. One that reaches no pixel of the glass is left out: the kernel tests every glow at every pixel.
pub fn glow(width: usize, height: usize, cx: i64, cy: i64, r: i64, colour: u32, peak: u32, frac: i64, oct_log2: u32, dark: u32) {
    // As `glow_log`: no glow for a circle under half a pixel, nor one with neither light nor multiply.
    if r < 128 || (peak == 0 && dark == 0) {
        return;
    }
    let reach = r + r / frac + 256;
    let (x0, y0, x1, y1) = ((cx - reach) >> 8, (cy - reach) >> 8, ((cx + reach) >> 8) + 1, ((cy + reach) >> 8) + 1);
    if x1 <= 0 || y1 <= 0 || x0 >= width as i64 || y0 >= height as i64 {
        return;
    }
    // In half pixels: the radius, and q at the reach, r² (2 frac + 1) / frac² (the glow ends 1/frac of the radius past the edge), q0 the fade's octaves below it.
    let rad = r as f32 * (1. / (1 << 7) as f32);
    let f = frac as f32;
    let q_max = rad * rad * (2. * f + 1.) / (f * f);
    let octaves = (1u32 << oct_log2) as f32;
    let solid = draw::opaque(colour);
    let mut w = [0u32; GLOW_WORDS as usize];
    w[gl::CX2 as usize] = (cx as f32 * (1. / (1 << 7) as f32)).to_bits();
    w[gl::CY2 as usize] = (cy as f32 * (1. / (1 << 7) as f32)).to_bits();
    w[gl::RAD as usize] = rad.to_bits();
    w[gl::REACH as usize] = q_max.to_bits();
    w[gl::L0 as usize] = (libm::log2f(q_max) - octaves).to_bits();
    w[gl::PER_SPAN as usize] = (1. / octaves).to_bits();
    w[gl::PEAK as usize] = (peak as f32 * ((1 << 15) as f32 / 255.)).to_bits();
    w[gl::DARK as usize] = (dark as f32).to_bits();
    w[gl::COLOUR_LO as usize] = solid as u32;
    w[gl::COLOUR_HI as usize] = (solid >> 32) as u32;
    w[gl::X0 as usize] = x0 as u32;
    w[gl::Y0 as usize] = y0 as u32;
    w[gl::SIDE as usize] = (x1 - x0) as u32;
    unsafe {
        GLOWS[GLOWS_N] = w;
        GLOWS_N += 1;
    }
}

/// The last scene's glows, for the glow table (gpu.rs `deck`).
pub fn glows() -> &'static [[u32; GLOW_WORDS as usize]] {
    unsafe { &(&*(&raw const GLOWS))[..GLOWS_N] }
}

/// Circle i in this scene, centre (sx, sy) and radius sr (Q8 pixels), its face turned (tc, ts) (Q14), showing `key`: left to the GPU (true) from its buffer, which shows `what`, drawn when one is owed (`paint`: `stride` × d canvas pixels, clear, rows `stride` apart): here when the circle has none of what it shows, by the circles' thread when it rests at another size or turn than its buffer's.
/// `on`: the GPU composes the deck's circles now and no page stands open at rest. `moving`: the map says this frame is one of a motion, so a buffer at another side or turn is sampled as it is and none is drawn for the size.
/// With no room in the arena for the side: a circle that has a buffer of what it shows goes on being sampled from it; one that has none is drawn at half the side, and half again, until it fits, and sampled up from that. At rest the arena is then marked full and starts over at the next scene (main.rs `arena_turn`), which is asked for (`scene_end`).
/// False: the scene draws the circle into the canvas as before (the GPU's circles off, or an arena with no room for it at any side).
pub fn place(i: usize, on: bool, moving: bool, width: usize, height: usize, sx: i64, sy: i64, sr: i64, tc: i64, ts: i64, key: [i64; 3], what: What) -> bool {
    let block = unsafe { super::DECK_BLOCK };
    let arena = unsafe { super::ARENA };
    // The arena lies in the block past the arrow table (gpu_layout.rs `deck_layout`'s `text`, the circles' alone since the open page's text has a layer of its own) whenever the GPU composes the deck; with no block there is no deck job to read a buffer.
    if !on || block == 0 || arena < block + ITEMS_AT {
        return false;
    }
    // The whole pixels that hold the circle (gpu_layout.rs `item_box`), and the circle in them: where its centre lies from the corner, and its radius, to a 256th of a pixel (owner, 2026-12-13: "do implement the subpixel").
    // A circle too large for the kernel's test (gpu_layout.rs `item_room`: its edge crosses the glass at a radius past some 160000 pixels on this one) is not the GPU's: the scene draws it into the canvas.
    if !crate::gpu_layout::item_fits(width as i64, height as i64, sx, sy, sr) {
        return false;
    }
    let (x0, y0, d) = item_box(sx, sy, sr);
    let want = (sx - ((x0 as i64) << 8), sy - ((y0 as i64) << 8), sr);
    let b = unsafe { &mut *(&raw mut BUFS[i]) };
    let mut drawn = false;
    // The buffer the circles' thread drew for this circle: taken when it shows what the circle shows now, the arrow going to it and the one it had becoming the spare. One of something else (the circle changed while it was drawn) is left where it is, the spare still.
    if STATE[i].load(Ordering::SeqCst) == DRAWN_NOW {
        // SAFETY: `DRAWN_NOW` is the circles' thread's last word on this job, which is the render thread's again.
        let j = unsafe { JOBS[i] };
        STATE[i].store(IDLE, Ordering::SeqCst);
        if b.valid && j.key == key {
            *b = Buf { off: j.off, cap: j.cap, d: j.d, at: j.at, want: j.want, c: j.c, s: j.s, key, valid: true, spare: (b.off, b.cap) };
            drawn = true;
        }
    }
    let fresh = !b.valid || b.key != key;
    // At rest a buffer is drawn for the circle as it lies now, part of a pixel and all, so the sampler reads texels' centres and the circle is sharp; while it moves the buffer it has is sampled where the circle is.
    let resized = b.want != want || b.c as i64 != tc || b.s as i64 != ts;
    let next = unsafe { super::ARENA_NEXT }.next_multiple_of(8);
    let words_of = |side: u32| ferros_puck::row(side as u64) as usize * side as usize;
    // No room for a side: counted, and at rest the arena is marked full.
    // WHY not while moving, nor twice running: starting over draws every buffer again, which a motion's frames must not pay for, and an arena that was just started over and is full again is too small for this view, not cluttered.
    let refused = || unsafe {
        DRAWN.2 += 1;
        if !moving && !TURNED {
            super::ARENA_FULL = true;
        }
    };
    if fresh || (resized && !moving && !unsafe { THREAD }) {
        // Drawn here, by the render thread: the circle has no buffer of what it shows and must show something in this frame (or there is no circles' thread).
        // Its own room when that holds the side, else new room past what is taken, at a multiple of 64 bytes as a puck's square lies.
        let fits = |side: u32| b.cap >= words_of(side) || next + words_of(side) <= unsafe { super::ARENA_WORDS };
        let mut side = d;
        if !fits(side) {
            refused();
            // WHY the halving: a circle with nothing to show must show something, and the canvas is not where circles are drawn any more; a buffer of half the side is a quarter of the room, sampled up by the GPU.
            // A buffer of what it shows at another side stays as it is.
            while fresh && side > 2 && !fits(side) {
                side >>= 1;
            }
        }
        if fits(side) {
            let t0 = ferros_sys::now();
            let stride = ferros_puck::row(side as u64) as usize;
            let words = words_of(side);
            if b.cap < words {
                unsafe { super::ARENA_NEXT = next + words };
                b.off = next;
                b.cap = words;
            }
            // SAFETY: `words` words at `b.off` lie inside the arena (`fits`: the buffer's own room, or past what is taken and under the arena's end), no deck job is in flight (each is waited for), and the circles' thread writes a circle's spare room alone, never this.
            let px = unsafe { core::slice::from_raw_parts_mut((arena as *mut Px).add(b.off), words) };
            // Drawn whole, in its own coordinates: the screen's clip does not apply (as a sprite's, main.rs `sprite`).
            let clip = unsafe { draw::CLIP };
            unsafe { draw::CLIP = draw::Rect { x0: 0, y0: 0, x1: i32::MAX, y1: i32::MAX } };
            // The circle in the buffer: as it lies in its square on the glass, or scaled with a side cut for want of room.
            let at = (want.0 * side as i64 / d as i64, want.1 * side as i64 / d as i64, want.2 * side as i64 / d as i64);
            paint(px, stride, side as usize, at, tc, ts, what);
            unsafe { draw::CLIP = clip };
            *b = Buf { off: b.off, cap: b.cap, d: side, at, want, c: tc as i16, s: ts as i16, key, valid: true, spare: b.spare };
            drawn = true;
            unsafe {
                DRAWN.0 += 1;
                DRAWN.1 += crate::us_since(t0);
            }
        } else if fresh {
            b.valid = false;
            return false;
        }
    } else if resized && !moving && STATE[i].load(Ordering::SeqCst) == IDLE {
        // At rest at another size or turn than its buffer's: the circles' thread draws the new one into the spare room, and the arrow stays on the buffer the circle has until that is done.
        let words = words_of(d);
        if b.spare.1 >= words || next + words <= unsafe { super::ARENA_WORDS } {
            if b.spare.1 < words {
                unsafe { super::ARENA_NEXT = next + words };
                b.spare = (next, words);
            }
            // SAFETY: the circle is `IDLE`, so its job and its place in the ring are the render thread's to write; `ASKS` moves after both.
            unsafe {
                JOBS[i] = Job { off: b.spare.0, cap: b.spare.1, d, at: want, want, c: tc as i16, s: ts as i16, key, what };
                let a = ASKS.load(Ordering::SeqCst);
                RING[(a & 255) as usize] = (i as u8, AGE.load(Ordering::SeqCst));
                STATE[i].store(ASKED, Ordering::SeqCst);
                ASKS.store(a + 1, Ordering::SeqCst);
                DRAWN.3 += 1;
            }
            ferros_sys::wake(&ASKS, 1);
        } else {
            refused();
        }
    }
    let mut w = [0u32; ITEM_WORDS as usize];
    // Always sampled (owner, 2026-12-13: "Force all thru the sampler always"), from where the circle lies in its buffer to where it lies on the glass, thru the turn between the two (`item_place`). The same turn is exactly none, whatever the turn's Q14 words round to (c² + s² is not 1 to the bit).
    let (fc, fs) = (tc as f32 / 16384., ts as f32 / 16384.);
    let (sc, ss) = (b.c as f32 / 16384., b.s as f32 / 16384.);
    let (kc, ks) = if b.c as i64 == tc && b.s as i64 == ts { (1., 0.) } else { (sc * fc + ss * fs, ss * fc - sc * fs) };
    item_place(&mut w, width as i64, height as i64, sx, sy, sr, b.at.0, b.at.1, b.at.2, kc, ks);
    // Its pixel 0 as a u64 index from the arrow table's start, where gpu.rs's plane reckons it from.
    w[e::SQUARE as usize] = ((arena + b.off * 8 - (block + ITEMS_AT)) / 8) as u32;
    w[e::SIDE as usize] = b.d;
    w[e::RESAMPLE as usize] |= e::OWN;
    unsafe {
        // A scene holds at most `CIRCLES` circles and each is placed once, so the list has room for every one (`ITEMS_MAX` is that count).
        ENTRIES[ENTRIES_N] = (d, w);
        ENTRIES_N += 1;
        SQUARE[i] = Some((sx, sy, sr));
        if drawn || LAST_ENTRY[i] != w {
            LAST_ENTRY[i] = w;
            SERIAL[i] += 1;
        }
    }
    true
}

/// Whether the GPU composes circle i from its buffer (the canvas holds nothing of it).
pub fn is_arrow(i: usize) -> bool {
    unsafe { SQUARE[i] }.is_some()
}

/// Circle i's count of changes (`SERIAL`): the same as at the last scene, its entry and its buffer's pixels are the same.
pub fn serial(i: usize) -> u64 {
    unsafe { SERIAL[i] }
}

/// Where circle i lies when the GPU composes it: centre and radius, Q8 pixels (its square's, so its glow meets the ring the GPU makes, as puck.rs `arrow_circle`).
pub fn circle(i: usize) -> Option<(i64, i64, i64)> {
    unsafe { SQUARE[i] }
}

/// The circles the last scene left to the GPU, each its side and its entry, for the arrow table (puck.rs `table`).
pub fn entries() -> &'static [(u32, [u32; ITEM_WORDS as usize])] {
    unsafe { &(&*(&raw const ENTRIES))[..ENTRIES_N] }
}

/// The scene is placed. An arena found full at rest starts over at the next scene, which is asked for here (`puck::redraw`: the pass draws the deck's last frame again), so the circles left on a buffer of another side get theirs.
/// Measuring: the buffers it drew, on the console (a scene that drew none says nothing).
pub fn scene_end(moving: bool) {
    let (n, us, refused, asked) = unsafe { DRAWN };
    if unsafe { super::ARENA_FULL } && refused != 0 {
        crate::puck::redraw();
    }
    unsafe { TURNED = false };
    if n != 0 || refused != 0 || asked != 0 {
        ferros_sys::console(unsafe { super::PANIC_GRANTS }, alloc::format!("display: circles' buffers: A#{n} drawn at their size in A#{us} us in a {} frame, A#{asked} asked of the circles' thread, A#{refused} with no room in the arena; A#{} circles left to the GPU\n", if moving { "moving" } else { "resting" }, unsafe { ENTRIES_N }).as_bytes());
    }
}

/// The pass's top, with `puck::check`: while any circle or the glows are left to the GPU and the GPU does not compose them now, the deck is drawn again with each in the canvas.
pub fn check(on: bool) {
    if !on && unsafe { ENTRIES_N != 0 || GLOWS_ON } {
        unsafe {
            SQUARE = [None; CIRCLES];
            ENTRIES_N = 0;
            GLOWS_N = 0;
            GLOWS_ON = false;
        }
        crate::puck::redraw();
    }
}
