//! A circle's buffer at its own size, which the GPU's item points at (owner, 2026-12-13: "We maintain at the VERY LEAST two buffers that has the icon in it, the first is the original 256x256 ... then a second buffer that tracks the size of the deck item we draw the outer circle colour and trim first, then sample the image underneath the circle. This second buffer is what the live deck circle interior points to. We then make another buffer when the size changes, draw into that with the ring and icon to size and repeat until we get a buffer from the puck that's sized, ringed and ready.").
//!
//! Every circle of the deck that is not a puck's square (a kist's icon, a puck's own icon until its square is ready, a loading pie, the slate, the ferros mark) is drawn once into a square of canvas pixels at the circle's side d, in the circles' room (layers of the display's GPU block, `room`), and the deck's kernel composes it as it composes a puck's square (gpu_layout.rs `item::OWN`): one to one while the circle is shown at the buffer's side and turn, sampled thru the entry's transform while it is not. Nothing of such a circle is in the canvas, and a frame that moves it (a pan, a pinch, a turn, a drag) draws no pixel of it on the CPU.
//! A buffer is drawn when its circle has none, when what it shows changes (`key`: the icon, the theme, lit, the pie), and, in a frame the map does not call moving, when the circle's side or turn is no longer the buffer's: a new buffer at the new side, and the arrow goes to it. While the circle moves the GPU samples the buffer it has.
//! The render thread's: a scene places each circle (`place`), `gpu::deck` reads the entries before each job (`entries`), and every deck job is waited for, so no job reads a buffer the render thread draws.
//! A circle at rest whose buffer is of another size is not drawn by the render thread (owner, 2026-12-14: "the CPU can only touch unpointed memory and when it's ready we change the pointer ... if it took 1s, would it freeze?"; until then it was, in place, 28 ms for seven circles in the frame a pack landed): each circle has a second buffer's room, the circles' thread (`worker`) draws into the one no arrow points at, and the scene after it is drawn takes it (`place`), the other becoming the spare. A circle with no buffer of its own art shows a base buffer meanwhile (owner, 2026-12-14: "or the image instead of slate?"; "for any case where it's too soon to show the icon, the grey is good"): its icon, or its icon in the not-loaded look while it loads or waits, drawn once at `BASE` pixels a side by the same thread when the icon comes, or the slate's grey where there is no icon or its base is not drawn yet; the GPU samples it to the circle's size as it samples a moving circle's. The render thread draws a circle itself only where there is no base to show either (the first moments after the start) or no circles' thread.

use crate::draw::{self, Px};
use core::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use crate::gpu_layout::{glow as gl, item as e, item_box, item_place, GLOW_WORDS, ITEMS_AT, ITEMS_MAX, ITEM_WORDS};

/// A scene's circles (main.rs `SCENE`: a circle's index is a byte).
const CIRCLES: usize = 1 << 8;

/// Circle i's buffer, the one its arrow points at: its place in the arena (words), its side, the circle as it lies in it (centre and radius, Q8 texels) and the turn (Q14) it was drawn at, the circle it was drawn for (`want`: where in its square's corner pixel the centre lay, and the radius, Q8 pixels; the buffer's own unless the arena had no room for that side), what it shows (`key`), and whether there is one.
/// `on`: the base buffer it is (`NO_BASE`: one of the circle's own). `rooms`: the circle's own two rooms in the arena (place and words), `cur` the one the arrow points at when the buffer is its own; the other is where the circles' thread draws its next.
#[derive(Clone, Copy)]
struct Buf {
    off: usize,
    d: u32,
    at: (i64, i64, i64),
    want: (i64, i64, i64),
    c: i16,
    s: i16,
    key: [i64; 3],
    valid: bool,
    on: u16,
    rooms: [(usize, usize); 2],
    cur: usize,
}
const NO_BASE: u16 = u16::MAX;
const NONE: Buf = Buf { off: 0, d: 0, at: (0, 0, 0), want: (0, 0, 0), c: 0, s: 0, key: [0; 3], valid: false, on: NO_BASE, rooms: [(0, 0); 2], cur: 0 };
static mut BUFS: [Buf; CIRCLES] = [NONE; CIRCLES];

/// The circles' buffers' room: its own layers of the display's GPU block (gpu_layout.rs `deck_layout`'s `circles`), its address and its size in words; none (0) with no block, where no circle is the GPU's.
/// Its own since 2026-12-15 (measured on the Pro that morning, boot 162: every rest of a deck packed to the glass said "A#7 with no room in the arena", started the arena over and drew every circle again from its base buffer, since a second room for each circle did not fit one screen of room shared with the sprites, and room once given out was never given back).
static mut ROOM_AT: usize = 0;
static mut ROOM_WORDS: usize = 0;
/// The room not given out: stretches (place, words) in order of place, no two touching. The render thread's alone.
/// `FREE_N` of them in an arc run of the list's own (`Room`), never the heap.
/// Until 2026-12-16 the list was a `Vec` on the render thread's heap, which is a bump the render thread takes back to its mark after every pass (main.rs `Bump::reset`): the list's first four places were made before the mark and lasted, but once more than four stretches lay free the `Vec` grew into the pass's scratch, and the next passes' scratch was written over the list.
/// A place read from it was then whatever lay there, and the circles' thread was handed a buffer at no address (the Pro, 2026-12-16 19:57:29: a fault in display.10 clearing a 625-pixel buffer at G#D3CB0BBB953B4B20, the pass after a restarted puck's rooms were given back).
static mut FREE: super::Room = super::NO_ROOM;
static mut FREE_N: usize = 0;
const STRETCH: usize = core::mem::size_of::<(usize, usize)>();

/// The free stretches.
fn free() -> &'static mut [(usize, usize)] {
    unsafe {
        // WHY: a list never grown has no run, and a slice of none must not be made from a null pointer.
        if FREE_N == 0 {
            return &mut [];
        }
        // SAFETY: the run is the list's alone, starts on a page (an arc grow) and holds `FREE_N` stretches (`free_insert` fitted it); the render thread's alone.
        core::slice::from_raw_parts_mut((*(&raw const FREE)).at as *mut (usize, usize), FREE_N)
    }
}

/// A stretch put at place k of the list, those from k on moved up one. False when the arc has no memory for a longer list: the list is as it was.
fn free_insert(k: usize, stretch: (usize, usize)) -> bool {
    let n = unsafe { FREE_N };
    if !unsafe { (*(&raw mut FREE)).fit_keep((n + 1) * STRETCH, n * STRETCH) } {
        return false;
    }
    unsafe { FREE_N = n + 1 };
    let list = free();
    list.copy_within(k..n, k + 1);
    list[k] = stretch;
    true
}

/// The stretch at place k taken out of the list, those past it moved down one.
fn free_remove(k: usize) {
    let list = free();
    let n = list.len();
    list.copy_within(k + 1..n, k);
    unsafe { FREE_N = n - 1 };
}
/// A buffer found no stretch long enough though enough is free in all: the room is given out afresh at the next scene's start (`scene_start`).
static mut PACK: bool = false;

/// The circles' room is `words` words at `at` (main.rs, once, before any scene).
pub fn room(at: usize, words: usize) {
    unsafe {
        ROOM_AT = at;
        ROOM_WORDS = words;
        FREE_N = 0;
    }
    // With no memory for the list nothing is free, and every circle is refused its room (`place`).
    free_insert(0, (0, words));
}

/// `words` of the room, from the first stretch that holds them; None when no stretch does.
fn take(words: usize) -> Option<usize> {
    let free = free();
    let k = free.iter().position(|f| f.1 >= words)?;
    let at = free[k].0;
    if free[k].1 == words {
        free_remove(k);
    } else {
        free[k] = (at + words, free[k].1 - words);
    }
    Some(at)
}

/// A room given back, joined to the free stretches it touches. A room of no words is none.
fn give(room: (usize, usize)) {
    if room.1 == 0 {
        return;
    }
    let list = free();
    let k = list.iter().position(|f| f.0 > room.0).unwrap_or(list.len());
    if !free_insert(k, room) {
        // The stretch is lost to the room until the next start: said, never guessed at.
        ferros_sys::console(unsafe { super::PANIC_GRANTS }, b"display: circles' room: no memory for the list of free stretches, one is lost\n");
        return;
    }
    let list = free();
    if k + 1 < list.len() && list[k].0 + list[k].1 == list[k + 1].0 {
        list[k].1 += list[k + 1].1;
        free_remove(k + 1);
    }
    let list = free();
    if k > 0 && list[k - 1].0 + list[k - 1].1 == list[k].0 {
        list[k - 1].1 += list[k].1;
        free_remove(k);
    }
}

/// `slot` made a room of at least `words`: its own when that is long enough, else a new one, the old given back. `spare`: nothing shows the old room, so it may be given back first when that is what makes the new one fit. False when the room has no such stretch (the slot is then as it was, or empty where its room was given back).
fn roomy(slot: &mut (usize, usize), words: usize, spare: bool) -> bool {
    if slot.1 >= words {
        return true;
    }
    if let Some(at) = take(words) {
        give(*slot);
        *slot = (at, words);
        return true;
    }
    if spare && slot.1 != 0 {
        give(*slot);
        *slot = (0, 0);
        if let Some(at) = take(words) {
            *slot = (at, words);
            return true;
        }
    }
    false
}

/// A base buffer's side, pixels: what a circle with no buffer of its own art is sampled from until its own is drawn, made once an icon.
/// The icon's own side (ferros_kept::icon `SIDE`, 512 KiB a buffer), so a circle on its base shows all the art has (owner, 2026-12-13: "the first is the original 256x256"; 2026-12-26, of icons seen blocky: "before that happens the 256x256 icon gets sampled directly"). Until 2026-12-26 half that. An icon shown larger than this has no other buffer (`place`'s `large`).
const BASE: u32 = 1 << 8;
/// The circle in a base buffer: centred, its radius three pixels inside the half side, so its art two pixels past its edge (`paint`) lies inside the buffer.
const BASE_AT: (i64, i64, i64) = ((BASE as i64) << 7, (BASE as i64) << 7, ((BASE as i64 >> 1) - 3) << 8);
/// The base buffers: for icon slot k its icon at 2k and its not-loaded look at 2k + 1, then the slate's grey, and last the ferros mark.
const BASES: usize = 2 * super::ICON_SLOTS + 2;
const SLATE_BASE: usize = 2 * super::ICON_SLOTS;
const LOGO_BASE: usize = SLATE_BASE + 1;
/// A base buffer: its room in the circles' room (`base_room`), whether it is drawn, and the theme and bake it was drawn under (`stamp`).
#[derive(Clone, Copy)]
struct Base {
    off: usize,
    held: bool,
    ready: bool,
    stamp: u64,
    /// What it shows, as it was last asked for: what `rebase` asks for again.
    what: What,
}
static mut BASE_BUFS: [Base; BASES] = [Base { off: 0, held: false, ready: false, stamp: 0, what: What::Logo }; BASES];

/// What a base buffer is drawn under: the theme and the bake, either of which changes its pixels.
fn stamp() -> u64 {
    (ferros_sys::theme::index() as u64) << 32 | crate::bake::generation() as u64
}

/// A base buffer's room: its own once it has one, else a `BASE` square of the circles' room, kept for the display's life (`forget` gives back the circles' rooms only).
/// None when the room has no such stretch: no base then, and the circle is drawn where it is placed.
fn base_room(k: usize) -> Option<usize> {
    unsafe {
        if BASE_BUFS[k].held {
            return Some(BASE_BUFS[k].off);
        }
        let off = take(ferros_puck::row(BASE as u64) as usize * BASE as usize)?;
        BASE_BUFS[k] = Base { off, held: true, ready: false, stamp: 0, what: What::Logo };
        Some(off)
    }
}

/// Base buffer k, drawn and of this theme and bake: its place. Else None, and it is asked of the circles' thread (showing `what`) unless it is asked already.
fn base(k: usize, what: What) -> Option<usize> {
    let now = stamp();
    let st = &STATE[CIRCLES + k];
    // SAFETY: the render thread's alone; the circles' thread writes a base's pixels and its `STATE`, never this.
    let b = unsafe { &mut *(&raw mut BASE_BUFS[k]) };
    base_seen(k);
    if b.ready && b.stamp == now {
        return Some(b.off);
    }
    if unsafe { THREAD } && st.load(Ordering::SeqCst) == IDLE {
        if let Some(off) = base_room(k) {
            // No arrow points at it from here on: a circle on a base of another stamp is placed as one with no buffer (`place`).
            b.ready = false;
            b.what = what;
            ask(CIRCLES + k, Job { off, d: BASE, at: BASE_AT, want: (0, 0, 0), c: 1 << 14, s: 0, key: [now as i64, 0, 0], what });
        }
    }
    None
}

/// Base buffer k's job, if the circles' thread has drawn it: the base is ready, under the stamp it was asked under (one drawn across a change of theme is not of this one).
/// Until 2026-12-14's second step a finished base was only noticed when a circle next wanted it, and `settle` between the two forgot it: every base was then asked for again at each scene handed over, and every kist showed the grey for a frame (owner: "occasional flickers of 1 frame grey on all the kists ... immediately upon release of a two finger orient").
fn base_seen(k: usize) {
    let st = &STATE[CIRCLES + k];
    if st.load(Ordering::SeqCst) == DRAWN_NOW {
        // SAFETY: the render thread's alone, and `DRAWN_NOW` is the circles' thread's last word on the job.
        unsafe { (BASE_BUFS[k].ready, BASE_BUFS[k].stamp) = (true, JOBS[CIRCLES + k].key[0] as u64) };
        st.store(IDLE, Ordering::SeqCst);
    }
}

/// Every base buffer that has room and is not drawn (its job passed over by `settle`, or drawn under another theme or bake) asked for again, showing what it showed: after `settle`, so a scene finds them drawn.
fn rebase() {
    for k in 0..BASES {
        // SAFETY: the render thread's alone.
        let b = unsafe { BASE_BUFS[k] };
        if b.held {
            base(k, b.what);
        }
    }
}

/// Whether base buffer k may be pointed at: drawn, under this theme and bake.
fn base_ok(k: usize) -> bool {
    let b = unsafe { BASE_BUFS[k] };
    b.ready && b.stamp == stamp() && STATE[CIRCLES + k].load(Ordering::SeqCst) == IDLE
}

/// An icon slot's art changed (main.rs op 79, after `settle`): its two base buffers are of the art it had, and are asked for anew, so they are there before a scene wants them.
pub fn icon_put(k: usize, mips: &'static draw::Mips) {
    unsafe {
        BASE_BUFS[2 * k].ready = false;
        BASE_BUFS[2 * k + 1].ready = false;
    }
    base(2 * k, What::Icon(mips));
    base(2 * k + 1, What::Pie(Some(mips), ferros_glow::pie::Shares::default()));
}

/// The base buffer a circle showing `what` (its art in icon slot `slot`) is sampled from until its own is drawn: its icon, or its icon in the not-loaded look while a pie is over it, the ferros mark, else the slate's grey; None when not even that is drawn.
fn base_for(what: What, slot: Option<usize>) -> Option<(usize, usize)> {
    let own = match (what, slot) {
        (What::Icon(mp), Some(k)) => base(2 * k, What::Icon(mp)).map(|off| (2 * k, off)),
        (What::Pie(Some(mp), _), Some(k)) => base(2 * k + 1, What::Pie(Some(mp), ferros_glow::pie::Shares::default())).map(|off| (2 * k + 1, off)),
        (What::Logo, _) => base(LOGO_BASE, What::Logo).map(|off| (LOGO_BASE, off)),
        _ => None,
    };
    own.or_else(|| base(SLATE_BASE, What::Disc(crate::SLATE)).map(|off| (SLATE_BASE, off)))
}

/// Job `id` asked of the circles' thread. The caller has seen its `STATE` `IDLE`, so the job and its place in the ring are the render thread's to write; `ASKS` moves after both.
fn ask(id: usize, job: Job) {
    unsafe {
        JOBS[id] = job;
        let a = ASKS.load(Ordering::SeqCst);
        RING[(a % RING_LEN as u64) as usize] = (id as u16, AGE.load(Ordering::SeqCst));
        STATE[id].store(ASKED, Ordering::SeqCst);
        ASKS.store(a + 1, Ordering::SeqCst);
    }
    ferros_sys::wake(&ASKS, 1);
}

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

/// A buffer for the circles' thread to draw: its room in the arena (a circle's other room, or a base buffer's), the buffer as `Buf` holds one, and what it shows.
#[derive(Clone, Copy)]
struct Job {
    off: usize,
    d: u32,
    at: (i64, i64, i64),
    want: (i64, i64, i64),
    c: i16,
    s: i16,
    key: [i64; 3],
    what: What,
}
const NO_JOB: Job = Job { off: 0, d: 0, at: (0, 0, 0), want: (0, 0, 0), c: 0, s: 0, key: [0; 3], what: What::Logo };
/// The jobs: a circle's by its index, then the base buffers'. Each written by the render thread while its `STATE` is `IDLE`, read by the circles' thread while it is `ASKED`, and by the render thread again once it is `DRAWN_NOW`.
const JOBS_LEN: usize = CIRCLES + BASES;
static mut JOBS: [Job; JOBS_LEN] = [NO_JOB; JOBS_LEN];
const IDLE: u8 = 0;
const ASKED: u8 = 1;
const DRAWN_NOW: u8 = 2;
static STATE: [AtomicU8; JOBS_LEN] = [const { AtomicU8::new(IDLE) }; JOBS_LEN];
/// The jobs asked for, in order: the render thread writes a job's index and its asking's generation at `ASKS` (modulo the ring) and moves `ASKS`; the circles' thread takes from `TAKEN` and moves `TAKEN`. A job is asked for once until it is taken, so at most `JOBS_LEN` lie between the two, which the ring holds.
const RING_LEN: usize = JOBS_LEN;
static mut RING: [(u16, u64); RING_LEN] = [(0, 0); RING_LEN];
static ASKS: AtomicU64 = AtomicU64::new(0);
static TAKEN: AtomicU64 = AtomicU64::new(0);
/// Moved by `settle`: an asking of an earlier generation is not drawn.
static AGE: AtomicU64 = AtomicU64::new(0);
/// The circles' thread's stack, 32 KiB as a publish worker's.
static mut STACK: [u8; 1 << 15] = [0; 1 << 15];
/// Measuring: the buffers the circles' thread drew since its queue was last empty, their time and the longest, counter ticks.
static mut WORKED: (u64, u64, u64) = (0, 0, 0);

/// A console line built on a thread's own stack.
/// The one line written into it is 77 characters and three numbers of at most 20 digits each, under its 256 bytes; a longer one would stop the thread at the index, loudly.
struct Line {
    text: [u8; 1 << 8],
    n: usize,
}
impl core::fmt::Write for Line {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        self.text[self.n..self.n + s.len()].copy_from_slice(s.as_bytes());
        self.n += s.len();
        Ok(())
    }
}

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
                // On this thread's stack, never the heap: the heap is the render thread's bump, which no other thread may move (main.rs `Bump`), and until 2026-12-16 this line was a `format!` on it.
                let mut line = Line { text: [0; 1 << 8], n: 0 };
                let _ = core::fmt::write(&mut line, format_args!("display: circles' buffers: A#{n} drawn off the render thread in A#{} us, the longest A#{} us\n", us(ticks), us(longest)));
                ferros_sys::console(unsafe { super::PANIC_GRANTS }, &line.text[..line.n]);
            }
            ferros_sys::wait(&ASKS, a, 0);
            continue;
        }
        // SAFETY: the render thread wrote this place before it moved `ASKS` past it, and writes it again only after `TAKEN` has passed it by a whole ring.
        let (i, age) = unsafe { RING[(t % RING_LEN as u64) as usize] };
        let i = i as usize;
        if age == AGE.load(Ordering::SeqCst) {
            // SAFETY: the job is `ASKED`, so the render thread leaves it and its room alone until this thread says `DRAWN_NOW` or `settle` has seen `TAKEN` pass it; the room lies inside the arena (`place` gave it out) and no arrow points at it (a circle's other room; a base buffer no circle is on, `base`).
            let j = unsafe { JOBS[i] };
            let stride = ferros_puck::row(j.d as u64) as usize;
            let px = unsafe { core::slice::from_raw_parts_mut((ROOM_AT as *mut Px).add(j.off), stride * j.d as usize) };
            let (bake, t0) = (crate::bake::generation(), ferros_sys::now());
            paint(px, stride, j.d as usize, j.at, j.c as i64, j.s as i64, j.what);
            ferros_sys::gpu::wrote(px.as_ptr() as *const u8, core::mem::size_of_val(px));
            let ticks = ferros_sys::now() - t0;
            unsafe { WORKED = (WORKED.0 + 1, WORKED.1 + ticks, if ticks > WORKED.2 { ticks } else { WORKED.2 }) };
            STATE[i].store(if crate::bake::generation() == bake { DRAWN_NOW } else { IDLE }, Ordering::SeqCst);
            crate::puck::redraw(6);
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
    // The slate's grey, the base every circle can fall back on, and the ferros mark, asked for at once: the arena and the bake are set before the threads start.
    base(SLATE_BASE, What::Disc(crate::SLATE));
    base(LOGO_BASE, What::Logo);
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
    // A base the thread finished is kept (`base_seen`); every other job is idle again, a circle's drawn buffer with it, which its circle no longer has a claim on.
    for k in 0..BASES {
        base_seen(k);
    }
    for s in &STATE {
        s.store(IDLE, Ordering::SeqCst);
    }
}
/// The circles the last scene left to the GPU: each one's side and its entry of the arrow table (`entries`), and by circle its square on the glass (corner and side), None where the scene draws it into the canvas or it is not on the glass.
static mut ENTRIES: [(u32, [u32; ITEM_WORDS as usize]); ITEMS_MAX as usize] = [(0, [0; ITEM_WORDS as usize]); ITEMS_MAX as usize];
static mut ENTRIES_N: usize = 0;
/// Each of those entries' scene circle, in the same order (`entry_of`).
static mut ENTRY_SCENE: [u8; ITEMS_MAX as usize] = [0; ITEMS_MAX as usize];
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
    unsafe {
        for b in (*(&raw const BUFS)).iter() {
            give(b.rooms[0]);
            give(b.rooms[1]);
        }
        BUFS = [NONE; CIRCLES];
    }
    rebase();
}

/// A scene's start: no circle is left to the GPU until `place` says so, no glow until `glow` does, and no flight until `front` does. `on`: the GPU composes the deck's circles now and no page stands open at rest, so the glows are its too.
pub fn scene_start(on: bool) {
    unsafe {
        SQUARE = [None; CIRCLES];
        ENTRIES_N = 0;
        GLOWS_N = 0;
        GLOWS_ON = on && super::DECK_BLOCK != 0;
        DRAWN = (0, 0, 0, 0);
        if PACK {
            PACK = false;
            turned();
        }
        for k in 0..BASES {
            base_seen(k);
        }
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
pub fn place(i: usize, on: bool, moving: bool, width: usize, height: usize, sx: i64, sy: i64, sr: i64, tc: i64, ts: i64, key: [i64; 3], what: What, slot: Option<usize>) -> bool {
    let block = unsafe { super::DECK_BLOCK };
    let arena = unsafe { ROOM_AT };
    // The arena lies in the block past the arrow table (gpu_layout.rs `deck_layout`'s `text`, the circles' alone since the open page's text has a layer of its own) whenever the GPU composes the deck; with no block there is no deck job to read a buffer.
    if !on || block == 0 || arena < block + ITEMS_AT || unsafe { ROOM_WORDS } == 0 {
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
    // The same art under the same theme: a buffer of it is the circle's own picture, a moment old at worst (its pie a step behind, its lit as it was), and is shown until the next is drawn. Any other is another thing's and is never shown for this one.
    let kin = |k: [i64; 3]| k[0] == key[0] && k[2] == key[2];
    // On a base buffer that is no longer what it was drawn as (the theme or the bake moved, its icon changed): as a circle with none, before that base is drawn again.
    if b.valid && b.on != NO_BASE && !base_ok(b.on as usize) {
        b.valid = false;
    }
    // The buffer the circles' thread drew for this circle: taken when it is of the circle's art still, the arrow going to it and the room it had becoming the other. One of something else (the circle changed hands while it was drawn) is left where it is.
    if STATE[i].load(Ordering::SeqCst) == DRAWN_NOW {
        // SAFETY: `DRAWN_NOW` is the circles' thread's last word on this job, which is the render thread's again.
        let j = unsafe { JOBS[i] };
        STATE[i].store(IDLE, Ordering::SeqCst);
        if b.valid && kin(j.key) {
            b.cur ^= 1;
            // The room it showed until now goes back: nothing points at it (this scene's entry is written below, and every deck job is waited for).
            give(b.rooms[b.cur ^ 1]);
            b.rooms[b.cur ^ 1] = (0, 0);
            *b = Buf { off: j.off, d: j.d, at: j.at, want: j.want, c: j.c, s: j.s, key: j.key, valid: true, on: NO_BASE, rooms: b.rooms, cur: b.cur };
            drawn = true;
        }
    }
    let thread = unsafe { THREAD };
    // Nothing of its own art to show: a base buffer, sampled to its size until its own is drawn.
    if !(b.valid && kin(b.key)) {
        b.valid = false;
        if let Some((k, off)) = if thread { base_for(what, slot) } else { None } {
            *b = Buf { off, d: BASE, at: BASE_AT, want: (i64::MIN, 0, 0), c: 1 << 14, s: 0, key, valid: true, on: k as u16, rooms: b.rooms, cur: b.cur };
            drawn = true;
        }
    }
    // An icon larger on the glass than its art is sampled from its base, the art at its own side, and has no buffer of its own: one drawn at the circle's size would hold the same art sampled up, and nothing more (owner, 2026-12-26: "If we're sampling against the icon, there's no reason to create a larger buffer").
    // The circle's edge is the GPU's own at the glass's pixels (the art runs two pixels past it in every buffer), so it is as sharp from a base as from a buffer at size.
    // Only with the circles' thread, which draws the bases; without it every buffer is drawn where it is placed, as before.
    let large = thread && matches!(what, What::Icon(_)) && d > BASE;
    // On a buffer of its own, or on the grey while its base was not drawn: to its base once that is, its rooms given back. Not while the circles' thread holds a job of this circle's, whose room it writes.
    // Nothing points at the rooms given back: this scene's entry is written below from the base, and every deck job is waited for.
    if large && b.valid && (b.on == NO_BASE || b.on as usize == SLATE_BASE) && STATE[i].load(Ordering::SeqCst) == IDLE {
        if let Some((k, off)) = base_for(what, slot).filter(|&(k, _)| k != SLATE_BASE) {
            give(b.rooms[0]);
            give(b.rooms[1]);
            b.rooms = [(0, 0); 2];
            *b = Buf { off, d: BASE, at: BASE_AT, want: (i64::MIN, 0, 0), c: 1 << 14, s: 0, key, valid: true, on: k as u16, rooms: b.rooms, cur: b.cur };
            drawn = true;
        }
    }
    // At rest a buffer is drawn for the circle as it lies now, part of a pixel and all, so the sampler reads texels' centres and the circle is sharp; while it moves the buffer it has is sampled where the circle is.
    let resized = b.want != want || b.c as i64 != tc || b.s as i64 != ts;
    let words_of = |side: u32| ferros_puck::row(side as u64) as usize * side as usize;
    // No room for a side: counted. At rest, when the room holds that many words free but in no one stretch, it is given out afresh at the next scene.
    // WHY not while moving, nor twice running, nor when too little is free: giving it out afresh draws every buffer again, which a motion's frames must not pay for, and which changes nothing where the room is too small for this view and not cluttered.
    let refused = |words: usize| unsafe {
        DRAWN.2 += 1;
        if !moving && !TURNED && free().iter().map(|f| f.1).sum::<usize>() >= words {
            PACK = true;
        }
    };
    // A buffer of its own is owed: it shows a base, or its own is of an earlier state (a pie's step, lit), or it rests at another size or turn.
    // A large icon on a buffer it can show is owed none: its base is what it shows.
    let owed = !b.valid || (!large && (b.on != NO_BASE || b.key != key || (resized && !moving)));
    if !b.valid || (owed && !thread) {
        // Drawn here, by the render thread: the circle has nothing to show and no base is drawn yet (the first moments after the start), or there is no circles' thread.
        // Into the room its arrow is on, never the other, which the circles' thread may be writing: its own when that holds the side, else new room past what is taken, at a multiple of 64 bytes as a puck's square lies.
        let fresh = !b.valid;
        let mut slot = b.rooms[b.cur];
        let mut side = d;
        let mut fits = roomy(&mut slot, words_of(side), fresh);
        if !fits {
            refused(words_of(side));
            // WHY the halving: a circle with nothing to show must show something, and the canvas is not where circles are drawn any more; a buffer of half the side is a quarter of the room, sampled up by the GPU.
            // A buffer of what it shows at another side stays as it is.
            while fresh && side > 2 && !fits {
                side >>= 1;
                fits = roomy(&mut slot, words_of(side), fresh);
            }
        }
        b.rooms[b.cur] = slot;
        if fits {
            let t0 = ferros_sys::now();
            let stride = ferros_puck::row(side as u64) as usize;
            let words = words_of(side);
            let off = slot.0;
            // SAFETY: `words` words at `off` lie inside the circles' room (`roomy`: the slot's own stretch, which `take` gave out of it), no deck job is in flight (each is waited for), and the circles' thread writes a circle's other room alone, never this.
            let px = unsafe { core::slice::from_raw_parts_mut((arena as *mut Px).add(off), words) };
            // Drawn whole, in its own coordinates: the screen's clip does not apply (as a sprite's, main.rs `sprite`).
            let clip = unsafe { draw::CLIP };
            unsafe { draw::CLIP = draw::Rect { x0: 0, y0: 0, x1: i32::MAX, y1: i32::MAX } };
            // The circle in the buffer: as it lies in its square on the glass, or scaled with a side cut for want of room.
            let at = (want.0 * side as i64 / d as i64, want.1 * side as i64 / d as i64, want.2 * side as i64 / d as i64);
            paint(px, stride, side as usize, at, tc, ts, what);
            ferros_sys::gpu::wrote(px.as_ptr() as *const u8, core::mem::size_of_val(px));
            unsafe { draw::CLIP = clip };
            *b = Buf { off, d: side, at, want, c: tc as i16, s: ts as i16, key, valid: true, on: NO_BASE, rooms: b.rooms, cur: b.cur };
            drawn = true;
            unsafe {
                DRAWN.0 += 1;
                DRAWN.1 += crate::us_since(t0);
            }
        } else if fresh {
            return false;
        }
    } else if owed && STATE[i].load(Ordering::SeqCst) == IDLE {
        // The circles' thread draws the new one into the circle's other room, and the arrow stays where it is until that is done.
        let other = b.cur ^ 1;
        let mut slot = b.rooms[other];
        let mut side = d;
        let mut fits = roomy(&mut slot, words_of(side), true);
        if !fits {
            refused(words_of(side));
            // WHY the halving: a circle on a base buffer has nothing sharper to show, and a buffer of half the side is a quarter of the room, sampled up by the GPU; down to the base's own side, under which the base is as good.
            // A circle with a buffer of its own keeps that one.
            while b.on != NO_BASE && side > BASE && !fits {
                side >>= 1;
                fits = roomy(&mut slot, words_of(side), true);
            }
        }
        b.rooms[other] = slot;
        if fits {
            let at = (want.0 * side as i64 / d as i64, want.1 * side as i64 / d as i64, want.2 * side as i64 / d as i64);
            ask(i, Job { off: b.rooms[other].0, d: side, at, want, c: tc as i16, s: ts as i16, key, what });
            unsafe { DRAWN.3 += 1 };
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
        ENTRY_SCENE[ENTRIES_N] = i as u8;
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

/// Scene circle `i`'s place among the entries the last scene left to the GPU (`entries`), None when it left none for it (puck.rs `table`, the lifted circle).
pub fn entry_of(i: usize) -> Option<usize> {
    unsafe { (&(&*(&raw const ENTRY_SCENE))[..ENTRIES_N]).iter().position(|&s| s as usize == i) }
}

/// The circles the last scene left to the GPU, each its side and its entry, for the arrow table (puck.rs `table`).
pub fn entries() -> &'static [(u32, [u32; ITEM_WORDS as usize])] {
    unsafe { &(&*(&raw const ENTRIES))[..ENTRIES_N] }
}

/// The scene is placed. An arena found full at rest starts over at the next scene, which is asked for here (`puck::redraw`: the pass draws the deck's last frame again), so the circles left on a buffer of another side get theirs.
/// Measuring: the buffers it drew, on the console (a scene that drew none says nothing).
pub fn scene_end(moving: bool) {
    let (n, us, refused, asked) = unsafe { DRAWN };
    if unsafe { PACK } && refused != 0 {
        crate::puck::redraw(7);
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
        crate::puck::redraw(8);
    }
}
