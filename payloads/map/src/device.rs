//! The Device page (docs/DEVICE-PAGE.md; owner, 2026-12-09: "proper system monitor, vault, all the things", "literally tracing out the entire disk and same for ram into the GUI under a view button", "RAM, RRRGGGBB is generally what I assign for bits, then make an image and sample it down so you can literally see the RAM in colour. Should have a refresh button too").
//! The system's own view of itself lives in the system (the same evening: "keep the system shit in system"), so this is a settings page and no kist.
//!
//! Everything here is a typed answer to SYS_CENSUS (kernel census.rs, ferros_census): the kernel's census document for who holds each 2 MiB frame, its RAM image for what is in them (read by the kernel and averaged before it leaves it), and the vault process's two documents, its census (its disk by tenant, as runs) and its plaintext scan.
//! This page asks for no pixel finer than a frame cut `sub` times each way, a pixel a panel pixel (8 KiB a pixel on husky); the call itself goes down to a byte a pixel (the zoom to come), and its gate, not the averaging, is what keeps it the deck's program's alone.
//!
//! A snapshot is taken when the page opens and at each tap on Refresh, and is dropped when the page is left (`leave`): no timer, no polling.
//! The vault's scan rings no bell when it ends, so its row says where it stood when the page last asked, and says so.
//! The picture is texels, one a panel pixel (owner, 2026-12-10: "I just expected way more resolution. It's super chunky", then "just always use the screen width for the image in pixels and literally draw it 1:1"): made here (ferros_census `page`), handed to the display once by their BLAKE3 (its ops 95 and 96, ferros_kept::picture) and named by one short page op (98), the same bytes every frame, so a scroll draws only the rows coming into view.
//! The display holds one picture, so the page shows one: who holds the RAM, what is in it, or the vault's disk, by the choice over it; each is as many pixels across as the widest cut of the curve the page holds, centred, never scaled; the display lets it go when this page is left (op 97, `leave`).
//!
//! What takes long is not the main loop's (`worker`; measured on the Pro, 2026-12-10: the contents pass 3.1 to 3.3 s for 10.3 GB, the deck taking no touch for all of it): the contents pass, the vault's documents (calls the vault process answers when it is free), and the picture's making and hand-over run on a thread of their own, asleep until asked, and the main loop draws the page again when one is done (`done`), as it does for the stower's sizer.

use super::sheet::Sheet;
use super::{call, cap, console, look, mark_look, tr, white, wrap_lines, Batch, Choice, Map, S_DISPLAY};
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::fmt::Write;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use ferros_census::doc::{self, Census, Class};
use ferros_census::hilbert::Layout;
use ferros_census::vault::{self, Area, Found, Scan, ScanState, Tenant, VaultCensus};
use ferros_census::{op, page, PIXEL};
use ferros_lang::Msg;
use ferros_sys::{freq, now};
use tatau::Style;

/// What a tap on the page does.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Act {
    /// The RAM's contents read into the picture.
    View,
    /// The census taken again, the vault asked again, and the contents read again when they were on show.
    Refresh,
    /// The picture's form: `HOLDERS`, `CONTENTS` or `DISK`.
    Form(u8),
    /// A tap on the picture: what is under the finger is named.
    Picture,
    /// The vault's plaintext scan started.
    Scan,
}

/// The picture's forms: who holds each frame of RAM, what is in it, and the vault's disk by tenant.
const HOLDERS: u8 = 0;
const CONTENTS: u8 = 1;
const DISK: u8 = 2;

/// Where a piece of the worker's work stands: not wanted, asked of it, or under way.
#[derive(Clone, Copy, PartialEq)]
enum Step {
    Idle,
    Asked,
    Busy,
}

/// The contents picture as the kernel gave it.
struct Image {
    /// How many times a cell is cut in two each way: a pixel is the mean of a frame's 4^sub-th part.
    sub: u32,
    /// `PIXEL` bytes a pixel, in the curve's order.
    px: Vec<u8>,
    /// Bytes of RAM read for it, and the timer's ticks the pass took.
    read: u64,
    ticks: u64,
}

/// The disk's picture for a page `wide` pixels across: 2^`cut` blocks a cell (ferros_census `page::cut`), the cells' layout and its rows, and how many times a cell is cut to a pixel.
#[derive(Clone, Copy)]
struct Fit {
    wide: u64,
    cut: u32,
    layout: Layout,
    rows: u64,
    sub: u32,
}

/// The vault as its process last answered: its census, the timer's ticks the asking took, and its picture's measure for the page's width, found once.
struct Disk {
    census: VaultCensus,
    ticks: u64,
    fit: Option<Fit>,
}

/// Where the picture was last drawn on the page on show, in screen pixels: its left and top, the form and the `sub` it was drawn at (a pixel of it is a panel pixel), and the `sub` this page's width takes for the RAM (`Layout::sub_fit`: what a contents pass is read at).
#[derive(Clone, Copy)]
struct Place {
    x: i64,
    y: i64,
    form: u8,
    sub: u32,
    fit: u32,
}

/// What a picture's texels were made for: the form, the theme, the page's ground, the `sub`, the `cut`.
type Key = (u8, usize, u32, u32, u32);

/// A picture for the worker to make: the runs as so many units (frames, or blocks) and their colour, found here on the main loop's thread so the worker's part is whole numbers alone, and the contents to lay over them.
struct Want {
    key: Key,
    layout: Layout,
    rows: u64,
    cut: u32,
    sub: u32,
    runs: Vec<(u64, [u8; 3])>,
    none: [u8; 3],
    image: Option<Arc<Image>>,
}

/// Display ops for a page's picture (payloads/display, ferros_kept::picture): whether it holds one whole, by its name; a piece of one's texels; the one held let go; and the page op that draws it.
const OP_PICTURE_HAVE: u8 = 95;
const OP_PICTURE_PUT: u8 = 96;
const OP_PICTURE_DROP: u8 = 97;
pub(super) const OP_PICTURE: u8 = 98;
/// The texels in one `OP_PICTURE_PUT`: 64 KiB, so a picture of some MiB is some tens of calls, each waited on (the display answers a piece once its render thread has taken it).
/// The display takes a message at its length (its `Room`s, as a long page's batch).
const PICTURE_PIECE: usize = 1 << 16;

/// One snapshot.
struct Shot {
    /// Which snapshot this is (`TURN` when it was taken): the worker's answer for another is dropped.
    turn: u64,
    census: Census,
    layout: Layout,
    /// The picture's rows of cells (`Layout::height(0)`, a walk of the curve done once).
    rows: u64,
    /// The timer's ticks the census took, call and parse.
    ticks: u64,
    /// The contents pass: where it stands, and the `sub` it is read at.
    reading: Step,
    read_sub: u32,
    image: Option<Arc<Image>>,
    /// The vault's two documents: where the asking stands, and what came (None: not asked yet, or the vault did not answer).
    asking: Step,
    disk: Option<Disk>,
    scan: Option<Scan>,
    /// The scan's start: where it stands.
    starting: Step,
    /// The form the person chose; `shown` is the one drawn.
    form: u8,
    /// The cell last tapped, of the RAM's picture and of the disk's.
    picked: Option<u64>,
    picked_disk: Option<u64>,
    place: Option<Place>,
    /// The picture asked of the worker and not yet taken by it, and the one it is making.
    want: Option<Want>,
    making: Option<Key>,
    /// The picture last made: what for, its name, and whether the display holds it (false: refused, said once, and not tried again for the same texels).
    sent: Option<(Key, [u8; 32], bool)>,
}

impl Shot {
    /// The form drawn: the one chosen when there is something to draw it from, else who holds the RAM.
    fn shown(&self) -> u8 {
        match self.form {
            CONTENTS if self.image.is_some() => CONTENTS,
            DISK if self.disk.is_some() => DISK,
            _ => HOLDERS,
        }
    }
}

/// The snapshot on show, None off the page.
/// A static and no field of `Map`: the page is this file's alone.
static SHOT: ferros_heap::SpinLock<Option<Shot>> = ferros_heap::SpinLock::new(None);

/// A picture was handed to the display and not yet let go.
static HANDED: AtomicBool = AtomicBool::new(false);
/// Counts the snapshots taken and the page's leavings: the worker's work for a snapshot is let go when it moves.
static TURN: AtomicU64 = AtomicU64::new(0);
/// Counts the displays started (`display_new`): a hand-over one started in the middle of is not believed.
static DISPLAYS: AtomicU32 = AtomicU32::new(0);
/// Moved at each thing asked of the worker, which sleeps on it.
static ASK: AtomicU64 = AtomicU64::new(0);
/// Moved at each thing the worker finished: the main loop draws the page again (`done`).
static DONE: AtomicU32 = AtomicU32::new(0);

/// The worker woken: something in the snapshot is asked of it.
fn ask() {
    ASK.fetch_add(1, Ordering::AcqRel);
    ferros_sys::wake(&ASK, 1);
}

/// The worker's count of things finished, when it moved from `seen`: the main loop's cue to draw the page again while it shows.
pub(super) fn done(seen: u32) -> Option<u32> {
    let n = DONE.load(Ordering::Acquire);
    (n != seen).then_some(n)
}

/// The page left: the snapshot let go, so the next visit takes its own, and the display told to let go of the picture (op 97: it wipes the texels), once.
/// The picture is the person's memory: it is in the display only while this page is the one on show.
pub(super) fn leave(display: u64) {
    {
        let mut g = SHOT.lock();
        if g.is_some() {
            TURN.fetch_add(1, Ordering::AcqRel);
        }
        *g = None;
    }
    if HANDED.swap(false, Ordering::AcqRel) {
        drop_picture(display);
    }
}

/// The display told to let go of whatever picture it holds.
/// Also said at this program's own start: a map that ended on this page left its picture in the display, and the one started in its place lets it go.
pub(super) fn drop_picture(display: u64) {
    let mut r = [0u8; 1];
    call(display, &[OP_PICTURE_DROP], &mut r);
}

/// The display started again: it holds no picture, so the next draw asks for it anew.
pub(super) fn display_new() {
    DISPLAYS.fetch_add(1, Ordering::AcqRel);
    HANDED.store(false, Ordering::Release);
    super::keymark::forget();
    if let Some(s) = SHOT.lock().as_mut() {
        s.sent = None;
    }
}

/// The display's one picture is a kist's card's now (keymark.rs handed a key's over): this page hands its own again when it is next shown.
pub(super) fn forget() {
    HANDED.store(false, Ordering::Release);
    if let Some(s) = SHOT.lock().as_mut() {
        s.sent = None;
    }
}

/// The census, taken now, the vault's documents asked of the worker.
/// None from a kernel without the call or one that refuses this program.
fn take() -> Option<Shot> {
    let t0 = now();
    let mut room = 1usize << 12;
    let census = loop {
        let mut buf = alloc::vec![0u8; room];
        let n = ferros_sys::census(op::DOCUMENT, &mut buf, room as u64, 0, 0)? as usize;
        // The call's contract: the answer is the document's length, and it was written only when it fit.
        if n <= room {
            break doc::parse(&buf[..n])?;
        }
        // Twice what it said, so a census a little longer the next time still fits: the room is the document's, whatever its length.
        room = n << 1;
    };
    let ticks = now() - t0;
    // A device with no frame of RAM runs nothing: `Layout::of` panics on none, loud.
    let layout = Layout::of(census.cells());
    let turn = TURN.fetch_add(1, Ordering::AcqRel) + 1;
    Some(Shot { turn, rows: layout.height(0), census, layout, ticks, reading: Step::Idle, read_sub: 0, image: None, asking: Step::Asked, disk: None, scan: None, starting: Step::Idle, form: HOLDERS, picked: None, picked_disk: None, place: None, want: None, making: None, sent: None })
}

/// The contents picture at `sub`, read now: one call, the whole of RAM, the worker waiting in it.
/// A pixel is 2^`log` bytes, a frame's over 4^sub; the kernel refuses a `sub` that leaves a pixel no byte (its `log` check), which `Layout::sub_fit` never asks.
fn image(layout: Layout, log: u32, sub: u32) -> Option<Image> {
    let n = layout.pixels(sub);
    let mut px = Vec::new();
    px.try_reserve_exact(n as usize * PIXEL).ok()?;
    px.resize(n as usize * PIXEL, 0u8);
    let t0 = now();
    let read = ferros_sys::census(op::IMAGE, &mut px, n, 0, log as u64)?;
    Some(Image { sub, px, read, ticks: now() - t0 })
}

/// One of the vault's two documents (`op::VAULT`, `op::SCAN`), fetched whole a piece a call.
fn fetch(which: u64) -> Option<Vec<u8>> {
    vault::fetch(|at, buf| {
        let room = buf.len() as u64;
        ferros_sys::census(which, buf, room, at, 0)
    })
}

/// The vault's census, asked now.
/// None when the kernel or the vault refuses, the document does not hold to its schema, or it describes no disk.
fn disk() -> Option<Disk> {
    let t0 = now();
    let census = vault::parse(&fetch(op::VAULT)?)?;
    // WHY: the document is the vault process's, and the picture is laid out over its blocks and sized by a block's bytes. PROOF: `Layout::of` of no cell and `ilog2` of a block of no byte both panic, and this thread's panic is the deck's.
    if census.block == 0 || census.capacity() == 0 {
        return None;
    }
    Some(Disk { census, ticks: now() - t0, fit: None })
}

/// What the worker does next.
enum Job {
    Scan(u64),
    Vault(u64),
    Image { turn: u64, layout: Layout, log: u32, sub: u32 },
    Picture(u64, Want),
}

/// The next thing asked in the snapshot on show, marked under way: the scan's start, the vault's documents, the contents pass, then the picture (last: each of the others changes it).
fn next() -> Option<Job> {
    let mut g = SHOT.lock();
    let s = g.as_mut()?;
    if s.starting == Step::Asked {
        s.starting = Step::Busy;
        return Some(Job::Scan(s.turn));
    }
    if s.asking == Step::Asked {
        s.asking = Step::Busy;
        return Some(Job::Vault(s.turn));
    }
    if s.reading == Step::Asked {
        s.reading = Step::Busy;
        return Some(Job::Image { turn: s.turn, layout: s.layout, log: s.census.frame.ilog2() - 2 * s.read_sub, sub: s.read_sub });
    }
    let w = s.want.take()?;
    s.making = Some(w.key);
    Some(Job::Picture(s.turn, w))
}

/// `f` on the snapshot `turn`, when it is still the one on show; whether it was.
fn settle(turn: u64, f: impl FnOnce(&mut Shot)) -> bool {
    match SHOT.lock().as_mut().filter(|s| s.turn == turn) {
        Some(s) => {
            f(s);
            true
        }
        None => false,
    }
}

/// The page's long work, on a thread of its own so the main loop never waits in it: asleep on `ASK` until the page asks, then each thing asked done in turn (`next`), its answer put in the snapshot it was asked for (dropped when that one is gone) and `DONE` moved for the main loop.
/// Every call it makes is one the main loop made itself until 2026-12-10: the kernel's census calls, and the display's picture ops, which another thread of this program may make beside the main loop's own calls as each call is answered to its caller.
pub(super) extern "C" fn worker(grants: u64) -> ! {
    let display = cap(grants, S_DISPLAY);
    loop {
        let n = ASK.load(Ordering::Acquire);
        let Some(job) = next() else {
            ferros_sys::wait_world(&ASK, n, 0);
            continue;
        };
        match job {
            Job::Scan(turn) => {
                // Answered 0 started, 1 one is running already: either way the scan's document says where it stands.
                let r = ferros_sys::census(op::SCAN_START, &mut [0u8; 1], 0, 0, 0);
                let scan = fetch(op::SCAN).and_then(|d| vault::parse_scan(&d));
                if r.is_none() || scan.is_none() {
                    console(grants, b"map: device: the vault did not answer the scan\n");
                }
                settle(turn, |s| {
                    s.starting = Step::Idle;
                    s.scan = scan;
                });
            }
            Job::Vault(turn) => {
                let d = disk();
                let scan = fetch(op::SCAN).and_then(|d| vault::parse_scan(&d));
                match &d {
                    Some(d) => console(grants, alloc::format!("map: device: the vault's census, A#{} runs over A#{} blocks, in A#{} us\n", d.census.runs.len(), d.census.capacity(), ns(d.ticks) / 1000).as_bytes()),
                    None => console(grants, b"map: device: the vault's census was not answered\n"),
                }
                settle(turn, |s| {
                    s.asking = Step::Idle;
                    s.disk = d;
                    s.scan = scan;
                });
            }
            Job::Image { turn, layout, log, sub } => {
                let i = image(layout, log, sub);
                settle(turn, |s| {
                    s.reading = Step::Idle;
                    s.image = i.map(Arc::new);
                });
            }
            Job::Picture(turn, w) => {
                let t0 = now();
                let displays = DISPLAYS.load(Ordering::Acquire);
                let (wide, high) = (w.layout.width(w.sub), w.rows << w.sub);
                let made = page::texels(w.layout, w.rows, w.cut, w.sub, w.runs.iter().copied(), w.none).map(|mut t| {
                    // The contents were read at the `sub` their picture is drawn at (`draw`).
                    if let Some(i) = &w.image {
                        page::contents(&mut t, w.layout, w.sub, &i.px);
                    }
                    (ferros_kept::picture::name(&t), t)
                });
                // None: the snapshot went while its picture was on the way, and nothing is said of it.
                let held = match &made {
                    Some((name, t)) => hand(display, grants, &|| TURN.load(Ordering::Acquire) != turn, name, t),
                    None => {
                        console(grants, alloc::format!("map: device: no room for a picture A#{wide} by A#{high}\n").as_bytes());
                        Some(false)
                    }
                };
                if let (Some(h), Some((_, t))) = (held, &made) {
                    console(grants, alloc::format!("map: device: picture A#{wide} by A#{high}, A#{} bytes, {} in A#{} us\n", t.len(), if h { "handed to the display" } else { "not held by the display" }, ns(now() - t0) / 1000).as_bytes());
                }
                let name = made.map_or([0; 32], |m| m.0);
                let kept = settle(turn, |s| {
                    s.making = None;
                    // A display started since holds nothing of it: the next draw asks again.
                    if let (Some(h), true) = (held, DISPLAYS.load(Ordering::Acquire) == displays) {
                        s.sent = Some((w.key, name, h));
                        // Inside the snapshot's lock: `leave` empties the snapshot first and reads this after, so a picture handed over is let go by one of the two.
                        if h {
                            HANDED.store(true, Ordering::Release);
                            // The display's one picture is this page's now: a kist's card asks for its own again.
                            super::keymark::forget();
                        }
                    }
                });
                // The page was left, or took another snapshot, while its picture went over: the display lets go of what it has of it, whole or in part (the person's memory stays there only while the page shows it; a snapshot since asks for its own, and the worker hands over one picture at a time, so none of a later snapshot is there yet).
                if !kept {
                    drop_picture(display);
                }
            }
        }
        DONE.fetch_add(1, Ordering::AcqRel);
    }
}

/// The colours that are the theme's.
struct Paint {
    free: u32,
    kernel: u32,
    reserved: u32,
    held: u32,
    /// The luminance the hues are drawn at: the theme's secondary text's, as a page's accent.
    y: f32,
}

fn paint(sh: &Sheet) -> Paint {
    let th = ferros_sys::theme::current();
    Paint { free: sh.look.ground, kernel: th.text2, reserved: th.text3, held: look::blend(th.text3, sh.look.ground, 0.5), y: look::luminance(th.text2) }
}

/// The golden ratio's fraction: steps of it round a circle never fall near an earlier one, so each process's hue stands apart from its neighbours' however many there are.
const GOLDEN: f32 = 0.618_034;

/// Process `i`'s hue, and a clip's owner's: a wavelength from 448 nm to 640 nm.
fn holder(i: u64, y: f32) -> u32 {
    let t = i as f32 * GOLDEN;
    let nm = (7 << 6) as f32 + (3 << 6) as f32 * (t - libm::floorf(t));
    look::code(ferros_glow::at_luminance(look::hue(nm), y))
}

/// A class's hue, and a tenant's: a wavelength of 32 nm times `k`, half of it white, so none reads as a process.
fn soft(k: u32, y: f32) -> u32 {
    look::code(ferros_glow::at_luminance(look::hue((k << 5) as f32).map(|v| v * 0.5 + 0.5), y))
}

/// A cell's colour: a process's own hue for its arc, a class's for the rest.
fn colour(p: &Paint, class: Class, owner: Option<u64>) -> u32 {
    match (class, owner) {
        (Class::Free, _) => p.free,
        (Class::Kernel, _) => p.kernel,
        (Class::Reserved, _) => p.reserved,
        (Class::Held, _) => p.held,
        (Class::Arc, Some(i)) => holder(i, p.y),
        // An arc whose process has ended since.
        (Class::Arc, None) => p.held,
        (Class::Shared, _) => soft(14, p.y),
        (Class::Surface, _) => soft(15, p.y),
        (Class::Camera, _) => soft(16, p.y),
        (Class::Puck, _) => soft(17, p.y),
        (Class::System, _) => soft(18, p.y),
        (Class::Gpu, _) => soft(19, p.y),
        (Class::Returning, _) => soft(20, p.y),
    }
}

/// A block's colour on the disk's picture: free space the page's ground (a tract's clean blocks and the clips area's alike), the vault's own records and what it could not read the theme's greys, the part of a ring not grown into a faint grey, what is kept one soft hue, and a clip its owner's own hue.
fn tenant_colour(p: &Paint, t: Tenant, owner: Option<u64>) -> u32 {
    match (t, owner) {
        (Tenant::Free | Tenant::ClipFree, _) => p.free,
        (Tenant::Spine, _) => p.kernel,
        (Tenant::Unread, _) => p.reserved,
        (Tenant::Ungrown, _) => p.held,
        (Tenant::Held, _) => soft(16, p.y),
        (Tenant::Clip, Some(i)) => holder(i, p.y),
        // A clip the census names no owner for.
        (Tenant::Clip, None) => soft(19, p.y),
    }
}

/// A class's name.
fn name(class: Class) -> &'static str {
    match class {
        Class::Free => tr(Msg::KuahaFree),
        Class::Kernel => tr(Msg::DeviceKernel),
        Class::Arc => tr(Msg::DeviceArc),
        Class::Surface => tr(Msg::DeviceWindows),
        Class::Puck => tr(Msg::DeckPucks),
        Class::Gpu => "GPU",
        Class::Camera => tr(Msg::DeviceCamera),
        Class::Shared => tr(Msg::DeviceShared),
        Class::System => tr(Msg::DeviceSystem),
        Class::Reserved => tr(Msg::DeviceReserved),
        Class::Returning => tr(Msg::DeviceWiping),
        Class::Held => tr(Msg::DeviceHeld),
    }
}

/// A tenant's name.
fn tenant_name(t: Tenant) -> &'static str {
    match t {
        Tenant::Free => tr(Msg::KuahaFree),
        Tenant::Spine => tr(Msg::DeviceSpine),
        Tenant::Held => tr(Msg::DeviceKept),
        Tenant::Ungrown => tr(Msg::DeviceUngrown),
        Tenant::Clip => tr(Msg::DeviceClips),
        Tenant::ClipFree => tr(Msg::DeviceClipsFree),
        Tenant::Unread => tr(Msg::NotRead),
    }
}

/// An area's name.
fn area_name(a: Area) -> &'static str {
    match a {
        Area::RingA => tr(Msg::DeviceRingA),
        Area::RingB => tr(Msg::DeviceRingB),
        Area::Clips => tr(Msg::KuahaClipsArea),
    }
}

/// A hash's first four bytes, as a kist's card shortens a developer's key (main.rs `short_key`).
/// A clip's owner is shown so: the vault names it by the BLAKE3 of its domain's address key, which this program has no way to turn into a kist's name (docs/DEVICE-PAGE.md "What is not attributed").
fn short(t: &mut String, k: &[u8; 32]) {
    let _ = write!(t, "G#{:02X}{:02X}{:02X}{:02X}", k[0], k[1], k[2], k[3]);
}

/// A picture's texels to the display under their name: asked first whether it holds them (op 95), else handed over in pieces, in order (op 96).
/// Whether the display holds them now; a refusal (no room in the display, or not the system's) is said on the console with the display's status.
/// None when `gone` says the picture is wanted no more (the Device page's snapshot went: the page left, or refreshed; a kist's card asked for another key's, keymark.rs): the rest is not sent, and a piece the display refused after the page's own op 97 is no fault.
pub(super) fn hand(display: u64, grants: u64, gone: &dyn Fn() -> bool, name: &[u8; 32], t: &[u8]) -> Option<bool> {
    let mut q = [0u8; 33];
    q[0] = OP_PICTURE_HAVE;
    q[1..].copy_from_slice(name);
    let mut r = [0u8; 1];
    if call(display, &q, &mut r) >= 1 && r[0] == 1 {
        return Some(true);
    }
    let mut msg = alloc::vec![0u8; 49 + PICTURE_PIECE];
    msg[0] = OP_PICTURE_PUT;
    msg[1..33].copy_from_slice(name);
    msg[33..41].copy_from_slice(&(t.len() as u64).to_le_bytes());
    // The answer: 0 more due, 1 whole, 2 no room, 3 refused, 4 not the system's.
    for (k, piece) in t.chunks(PICTURE_PIECE).enumerate() {
        if gone() {
            return None;
        }
        msg[41..49].copy_from_slice(&((k * PICTURE_PIECE) as u64).to_le_bytes());
        msg[49..49 + piece.len()].copy_from_slice(piece);
        let n = call(display, &msg[..49 + piece.len()], &mut r);
        if n < 1 || r[0] > 1 {
            if gone() {
                return None;
            }
            console(grants, alloc::format!("map: device: the display refused the picture at piece A#{k} of A#{} bytes: answer A#{n} bytes, status A#{}\n", t.len(), r[0]).as_bytes());
            return Some(false);
        }
    }
    Some(r[0] == 1)
}

/// A size in the person's base.
fn size(f: tatau::Fmt, bytes: u64) -> String {
    let mut s = String::new();
    if let Ok(tatau::Out::Nothing) = tatau::size_bits(&mut s, f, bytes << 3, 1) {
        s.push('0');
    }
    s
}

/// A count in the person's base.
fn count(f: tatau::Fmt, n: u64) -> String {
    let mut s = String::new();
    if let Ok(tatau::Out::Nothing) = tatau::count(&mut s, f, n, 1) {
        s.push('0');
    }
    s
}

/// A time in the person's base, from nanoseconds.
fn time(f: tatau::Fmt, ns: u64) -> String {
    let mut s = String::new();
    if let Ok(tatau::Out::Nothing) = tatau::duration_ns(&mut s, f, ns, 1) {
        s.push('0');
    }
    s
}

/// The timer's ticks as nanoseconds (a second's nanoseconds over the timer's rate).
fn ns(ticks: u64) -> u64 {
    (ticks as u128 * 1_000_000_000 / freq() as u128) as u64
}

/// `blocks` blocks from block `first`, as the numbers of the first and the last, in the person's base.
fn range(f: tatau::Fmt, first: u64, blocks: u64) -> String {
    let mut t = count(f, first);
    // A run and a find hold a block at least (`vault::parse` refuses a run of none; the scan joins blocks it found), so the last is at or past the first.
    if blocks > 1 {
        t.push_str(" \u{2013} ");
        t.push_str(&count(f, first + blocks - 1));
    }
    t
}

/// A process's name: a kist's from the person's own list by its thing, a system program's as the kernel holds it.
fn name_of(m: &Map, p: &doc::Process) -> String {
    if let Some(t) = p.thing {
        if let Some(k) = m.kists.kists.iter().find(|k| *k.thing().as_bytes() == t) {
            return k.name.clone();
        }
    }
    p.name.clone().unwrap_or_else(|| String::from(tr(Msg::NoName)))
}

/// A button, a row of its card (main.rs `button`).
fn button(m: &mut Map, b: &mut Batch, sh: &Sheet, y: &mut i64, t: &str, what: Choice) {
    sh.row(b, *y);
    let plain = ferros_sys::theme::current().button[0];
    let down = m.pressed == Some(what);
    b.button(sh.cx, *y - sh.uu(1, 2), sh.uu(16, 1), sh.uu(2, 1), sh.uu(5, 4), [if down { plain } else { sh.look.control }, sh.look.rim, sh.look.ground, white()], t);
    sh.tap(m, *y - sh.uu(2, 1), *y + sh.uu(1, 1), what);
    *y += sh.uu(3, 1);
}

/// A fact (main.rs `fact`): its name at the gutter, after a disc of `swatch` when one is given, its value at the edge.
fn fact(b: &mut Batch, sh: &Sheet, y: &mut i64, swatch: Option<u32>, name: &str, value: &str) {
    sh.row(b, *y);
    let px = sh.uu(5, 4);
    let x = match swatch {
        Some(c) => {
            let r = sh.uu(3, 8);
            b.disc(sh.gutter() + r, *y - r, r, c);
            sh.gutter() + sh.uu(3, 2)
        }
        None => sh.gutter(),
    };
    b.text(x, *y, px as u16, sh.look.note, 0, name);
    b.text(sh.edge(), *y, px as u16, white(), 2, value);
    sh.at(*y);
    *y += sh.uu(2, 1) + sh.uu(1, 4);
}

/// Words as a row of their own, wrapped to the card, in the note colour.
fn words(b: &mut Batch, sh: &Sheet, y: &mut i64, t: &str) {
    sh.row(b, *y);
    let px = sh.uu(5, 4);
    for (k, l) in wrap_lines(t, sh.edge() - sh.gutter(), px).iter().enumerate() {
        if k > 0 {
            *y += sh.uu(3, 2);
        }
        b.text(sh.gutter(), *y, px as u16, sh.look.note, 0, l);
    }
    sh.at(*y);
    *y += sh.uu(3, 1);
}

/// Smaller words under the fact above, on its row.
fn under(b: &mut Batch, sh: &Sheet, y: &mut i64, t: &str) {
    let px = sh.uu(7, 8);
    for l in wrap_lines(t, sh.edge() - sh.gutter(), px) {
        b.text(sh.gutter(), *y - sh.uu(1, 2), px as u16, sh.look.note, 0, l);
        sh.at(*y - sh.uu(1, 2));
        *y += sh.uu(3, 2);
    }
}

/// The disk's picture measured for a page `wide` pixels across, once for a census and a width.
fn fit(d: &mut Disk, wide: u64) -> Fit {
    if let Some(f) = d.fit.filter(|f| f.wide == wide) {
        return f;
    }
    // The census holds a block at least and a block a byte at least (`disk`), and a page has a width: what `page::cut` and `Layout::of` ask.
    let blocks = d.census.capacity();
    let cut = page::cut(blocks, wide);
    let layout = Layout::of(page::cells(blocks, cut));
    // A cell is 2^cut blocks: cut again only while a pixel still holds a byte, the rule the RAM's picture keeps.
    let sub = layout.sub_fit(wide, d.census.block.ilog2() + cut);
    let f = Fit { wide, cut, layout, rows: layout.height(0), sub };
    d.fit = Some(f);
    f
}

/// The page `p`, drawn from baseline `y` down (main.rs `draw_page`, which closes the last card and takes the height).
pub(super) fn draw(m: &mut Map, b: &mut Batch, sh: &Sheet, y: &mut i64, p: usize) {
    let f = ferros_sys::numbers(Style::Glyphs);
    let gut = sh.gutter();
    let current = p == m.page;
    let mut g = SHOT.lock();
    // The page on show with no snapshot has just been opened: its census is taken here, once, and the vault's asked of the worker.
    // A neighbour laid out beside another page takes none.
    if current && g.is_none() {
        *g = take();
        if g.is_some() {
            ask();
        }
    }
    button(m, b, sh, y, tr(Msg::DeviceRefresh), Choice::Device(Act::Refresh));
    let Some(s) = g.as_mut() else {
        if current {
            words(b, sh, y, tr(Msg::NotRead));
        }
        return;
    };
    // The contents: the button until they are asked for, and while the pass runs the word that it does.
    if s.reading != Step::Idle {
        words(b, sh, y, tr(Msg::DeviceReading));
    } else if s.image.is_none() {
        button(m, b, sh, y, tr(Msg::DeviceViewRam), Choice::Device(Act::View));
    }
    fact(b, sh, y, None, tr(Msg::DeviceSnapshot), &time(f, ns(s.ticks)));
    if let Some(i) = &s.image {
        fact(b, sh, y, None, tr(Msg::DeviceRamRead), &size(f, i.read));
        fact(b, sh, y, None, tr(Msg::DeviceRamTook), &time(f, ns(i.ticks)));
    }
    sh.close(b, y);
    // The picture's form, once there is more than one to show (main.rs `radios`): the display holds one picture, so the page shows one.
    let form = s.shown();
    let forms = [(HOLDERS, true, Msg::DeviceHolders), (CONTENTS, s.image.is_some(), Msg::DeviceContents), (DISK, s.disk.is_some(), Msg::DeviceDisk)];
    if forms.iter().filter(|v| v.1).count() > 1 {
        let (px, mk) = (sh.uu(5, 4), sh.uu(1, 1));
        let (sw, colours, _) = mark_look(px, sh.look.accent);
        for (v, _, n) in forms.iter().filter(|v| v.1) {
            sh.row(b, *y);
            let on = *v == form;
            b.mark(49, gut, *y - sh.uu(1, 2), px, mk, sw, on as u8 | 4, [colours[0], colours[1], if on { white() } else { sh.look.note }, colours[3]], tr(*n));
            sh.tap(m, *y - sh.uu(2, 1), *y + sh.uu(1, 1), Choice::Device(Act::Form(*v)));
            *y += sh.uu(3, 1);
        }
        sh.close(b, y);
    }
    // The picture: the frames, or the disk's blocks, on the curve (ferros_census `hilbert`), one of its pixels one panel pixel, as many across as the widest cut the page's width holds, centred on the page's ground between two cards.
    // Never scaled: a page narrower than the cells themselves shows the middle of it.
    sh.close(b, y);
    let pt = paint(sh);
    // The page's width: the cards' and the unit each side of them (sheet.rs `Sheet::new`), the cards' right past their left.
    let page_wide = (sh.cr - sh.cl + 2 * (sh.uq >> 8)) as u64;
    let ram_fit = s.layout.sub_fit(page_wide, s.census.frame.ilog2());
    // The contents are drawn at the cut they were read at, which is the page's own unless its width has changed since.
    let (layout, rows, cut, sub) = match (form, &s.image, s.disk.as_mut()) {
        (DISK, _, Some(d)) => {
            let v = fit(d, page_wide);
            (v.layout, v.rows, v.cut, v.sub)
        }
        (CONTENTS, Some(i), _) => (s.layout, s.rows, 0, i.sub),
        _ => (s.layout, s.rows, 0, ram_fit),
    };
    let (wide, high, side) = (layout.width(sub) as i64, (rows << sub) as i64, 1i64 << sub);
    let (left, top) = (sh.cx - wide / 2, *y - sh.uu(2, 1));
    // The cell last tapped, in front of the picture (what is sent first is in front): a white dot in a ring of the page's ground, so it shows on any colour, a quarter of its cell and an eighth of a unit across at the least (a disk's cell may be one pixel).
    if let Some(c) = if form == DISK { s.picked_disk } else { s.picked } {
        let (x, r) = layout.at(0, c);
        let (px, py, dot) = (left + x as i64 * side + side / 2, top + r as i64 * side + side / 2, side / 4 + sh.uu(1, 8));
        b.disc(px, py, dot, white());
        b.disc(px, py, dot + sh.uu(1, 8), sh.look.ground);
    }
    // Asked for only by a batch that is drawn: a page's height is laid out first into one that is thrown away (main.rs `settings`), which no scroll band opens.
    if b.scrolled {
        let key: Key = (form, ferros_sys::theme::index(), sh.look.ground, sub, cut);
        let have = |k: Option<Key>| k == Some(key);
        if !have(s.sent.as_ref().map(|x| x.0)) && !have(s.making) && !have(s.want.as_ref().map(|w| w.key)) {
            // The texels are made and handed over once for this snapshot, form and theme, by the worker; after that the op alone names them.
            // The colours are found here, a run at a time: the worker's part is whole numbers.
            let rgb = |c: u32| [(c >> 16) as u8, (c >> 8) as u8, c as u8];
            let runs = match (form, &s.disk) {
                (DISK, Some(d)) => d.census.runs.iter().map(|r| (r.blocks, rgb(tenant_colour(&pt, r.tenant, r.owner)))).collect(),
                _ => s.census.runs.iter().map(|r| (r.cells, rgb(colour(&pt, r.class, r.owner)))).collect(),
            };
            s.want = Some(Want { key, layout, rows, cut, sub, runs, none: rgb(sh.look.ground), image: s.image.clone().filter(|_| form == CONTENTS) });
            ask();
        }
        // Until the worker has handed it over the picture's place is the page's ground, at its size, so nothing below it moves when it comes.
        if let Some((_, name, true)) = s.sent.as_ref().filter(|x| x.0 == key) {
            b.picture(left, top, wide as u32, high as u32, name);
        }
        if current {
            s.place = Some(Place { x: left, y: top, form, sub, fit: ram_fit });
        }
    }
    if sh.hit {
        m.push_row(left, left + wide, top, top + high, Choice::Device(Act::Picture));
    }
    *y = top + high + sh.uu(3, 1);
    // What one pixel stands for: of the RAM a frame's bytes over the pixels it is cut into, of the disk a cell's blocks over the same.
    let frame = s.census.frame;
    let pixel = match (form, &s.disk) {
        (DISK, Some(d)) => (d.census.block << cut) >> (2 * sub),
        _ => frame >> (2 * sub),
    };
    fact(b, sh, y, None, tr(Msg::DevicePixel), &size(f, pixel));
    // What is under the finger: of the disk the run holding most of the cell, its tenant and a clip's owner, where it lies and its size; of the RAM the frame's address, its number, its holder.
    match (form, &s.disk) {
        (DISK, Some(d)) => match s.picked_disk.and_then(|c| page::under(&d.census, c, cut)) {
            Some(u) => {
                let mut t = String::from(tenant_name(u.run.tenant));
                // A run's owner is one of the census's owners: `vault::parse` refuses a document where it is not.
                if let Some(o) = u.run.owner {
                    t.push_str(" \u{B7} ");
                    short(&mut t, &d.census.owners[o as usize]);
                }
                fact(b, sh, y, None, tr(Msg::DeviceHeldBy), &t);
                fact(b, sh, y, None, area_name(u.area), &range(f, u.first, u.run.blocks));
                fact(b, sh, y, None, tr(Msg::Size), &size(f, u.run.blocks * d.census.block));
            }
            None => words(b, sh, y, tr(Msg::DeviceTapNote)),
        },
        _ => match s.picked.and_then(|c| Some((c, s.census.address(c)?, *s.census.run_of(c)?))) {
            Some((c, a, r)) => {
                let mut t = String::new();
                let _ = write!(t, "G#{a:X}");
                fact(b, sh, y, None, tr(Msg::Address), &t);
                fact(b, sh, y, None, tr(Msg::DeviceFrame), &count(f, c));
                let mut t = String::new();
                // A run's holder is one of the census's processes: `doc::parse` refuses a document where it is not.
                if let Some(i) = r.owner {
                    t.push_str(&name_of(m, &s.census.processes[i as usize]));
                    t.push_str(" \u{B7} ");
                }
                t.push_str(name(r.class));
                fact(b, sh, y, None, tr(Msg::DeviceHeldBy), &t);
            }
            None => words(b, sh, y, tr(Msg::DeviceTapNote)),
        },
    }
    // The memory by class, each a sum over the census's runs, so the list and the picture cannot disagree.
    sh.label(b, y, tr(Msg::DeviceMemory));
    for class in Class::ALL {
        let n = s.census.count(class, None);
        if n == 0 && class != Class::Free {
            continue;
        }
        // The arcs have no one colour: each process's is its own, under Processes.
        let swatch = (class != Class::Arc).then(|| colour(&pt, class, None));
        fact(b, sh, y, swatch, name(class), &size(f, n * frame));
    }
    fact(b, sh, y, None, tr(Msg::KuahaTotal), &size(f, s.census.cells() * frame));
    // Each process, the one holding most first: all it holds, and under it each class when it holds more than one.
    sh.label(b, y, tr(Msg::Processes));
    let mut list: Vec<(u64, u64)> = (0..s.census.processes.len() as u64).map(|i| (s.census.runs.iter().filter(|r| r.owner == Some(i)).map(|r| r.cells).sum(), i)).collect();
    list.sort_by(|a, b| b.0.cmp(&a.0));
    for (cells, i) in list {
        fact(b, sh, y, Some(holder(i, pt.y)), &name_of(m, &s.census.processes[i as usize]), &size(f, cells * frame));
        let mut t = String::new();
        for class in Class::ALL {
            let n = s.census.count(class, Some(i));
            if n != 0 && n != cells {
                if !t.is_empty() {
                    t.push_str(" \u{B7} ");
                }
                t.push_str(name(class));
                t.push(' ');
                t.push_str(&size(f, n * frame));
            }
        }
        if !t.is_empty() {
            under(b, sh, y, &t);
        }
    }
    // The vault, as its own process counts it (docs/DEVICE-PAGE.md "The vault and disk half"): what it holds in all, what of it nothing is kept in, how many copies it keeps, then every tenant, the rows a regrouping of the runs the picture is drawn from (ferros_census `page::rows`), so they come to the capacity and cannot disagree with it.
    sh.label(b, y, tr(Msg::DeviceVault));
    match (&s.disk, s.asking) {
        (Some(d), _) => {
            let (c, block) = (&d.census, d.census.block);
            fact(b, sh, y, None, tr(Msg::DeviceCapacity), &size(f, c.capacity() * block));
            fact(b, sh, y, None, tr(Msg::KuahaFree), &size(f, c.free() * block));
            // Two copies of every value, or one while a ring is lost, said plainly.
            let mut t = count(f, c.copies);
            if c.copies < 2 {
                t.push_str(", ");
                t.push_str(tr(Msg::DeviceDegraded));
            }
            fact(b, sh, y, None, tr(Msg::DeviceCopies), &t);
            sh.close(b, y);
            for r in page::rows(c) {
                match r.owner {
                    // A tenant with no block is left out, free space aside.
                    None if r.blocks != 0 || r.tenant == Tenant::Free => fact(b, sh, y, Some(tenant_colour(&pt, r.tenant, None)), tenant_name(r.tenant), &size(f, r.blocks * block)),
                    None => {}
                    // A clip's owner, under the clips: its hue on the picture and its hash's start.
                    Some(o) => {
                        let mut t = String::new();
                        short(&mut t, &c.owners[o as usize]);
                        fact(b, sh, y, Some(holder(o, pt.y)), &t, &size(f, r.blocks * block));
                    }
                }
            }
            // The plaintext scan (docs/DEVICE-PAGE.md "The plaintext scan"): started here, run by the vault process, and read when this page asks the vault (as it opens, at Refresh, at the start): nothing rings when it ends and nothing here polls, so the row says to refresh.
            // It cannot be stopped, so no stop is offered; while one runs no second start is either.
            sh.close(b, y);
            let running = s.scan.as_ref().is_some_and(|x| x.state == ScanState::Running);
            if s.starting != Step::Idle {
                words(b, sh, y, tr(Msg::Working));
            } else if !running {
                button(m, b, sh, y, tr(Msg::DeviceScan), Choice::Device(Act::Scan));
            }
            if let Some(x) = &s.scan {
                match x.state {
                    ScanState::Never => {}
                    ScanState::Running => {
                        let mut t = size(f, x.read * block);
                        t.push_str(" / ");
                        t.push_str(&size(f, x.total * block));
                        fact(b, sh, y, None, tr(Msg::DeviceScanRunning), &t);
                        words(b, sh, y, tr(Msg::DeviceScanNote));
                    }
                    ScanState::Done | ScanState::Failed | ScanState::Refused => {
                        fact(b, sh, y, None, tr(Msg::DeviceScanned), &size(f, x.read * block));
                        match x.state {
                            ScanState::Failed => words(b, sh, y, tr(Msg::DeviceScanFailed)),
                            ScanState::Refused => words(b, sh, y, tr(Msg::DeviceScanRefused)),
                            _ => {}
                        }
                        if x.found.is_empty() && x.state == ScanState::Done {
                            words(b, sh, y, tr(Msg::DeviceScanClean));
                        }
                        // Each find: what it is and the area it lies in, and under it its blocks and, for a value, the start of the engine's key it is kept under.
                        for n in &x.found {
                            let kind = match n.kind {
                                Found::Bare => Msg::DeviceFoundBare,
                                Found::Value => Msg::DeviceFoundValue,
                                Found::Table => Msg::DeviceFoundTable,
                            };
                            fact(b, sh, y, None, tr(kind), area_name(n.area));
                            let mut t = String::from(tr(Msg::DeviceBlocks));
                            t.push(' ');
                            t.push_str(&range(f, n.first, n.blocks));
                            if let Some(k) = &n.key {
                                t.push_str(" \u{B7} ");
                                short(&mut t, k);
                            }
                            under(b, sh, y, &t);
                        }
                    }
                }
            }
        }
        (None, Step::Idle) => words(b, sh, y, tr(Msg::NotRead)),
        (None, _) => words(b, sh, y, tr(Msg::Working)),
    }
    // The device: the commit its kernel was built from, the slot it started from, this boot's number, and how long it has run.
    sh.close(b, y);
    match s.census.commit {
        Some(c) => {
            let mut t = String::new();
            let _ = write!(t, "G#{:02X}{:02X}{:02X}{:02X}", c[0], c[1], c[2], c[3]);
            fact(b, sh, y, None, tr(Msg::DeviceCommit), &t);
        }
        None => words(b, sh, y, tr(Msg::UpdateDevBuild)),
    }
    let slot = match s.census.slot {
        Some(0) => "a",
        Some(1) => "b",
        _ => tr(Msg::NotRead),
    };
    fact(b, sh, y, None, tr(Msg::DeviceBootSlot), slot);
    fact(b, sh, y, None, tr(Msg::DeviceBoot), &count(f, s.census.boot));
    fact(b, sh, y, None, tr(Msg::SincePowerOn), &time(f, s.census.uptime_ns));
}

/// A tap on the page, at (`sx`, `sy`) on the screen.
/// Nothing here waits: what takes long is asked of the worker, and the page drawn again when it is done.
pub(super) fn tap(a: Act, sx: i64, sy: i64) {
    let mut g = SHOT.lock();
    match a {
        Act::Refresh => {
            let old = g.take();
            *g = take();
            if let (Some(s), Some(o)) = (g.as_mut(), old) {
                // A cell is the same address in every census (the banks are the device's), so the one tapped stays named; a disk's cell is the same blocks while the page's width is.
                (s.picked, s.picked_disk, s.place, s.form) = (o.picked, o.picked_disk, o.place, o.form);
                // What was read before stays on the page until its like comes (the vault's rows, the contents), so the page does not fold up and open again; the contents are read again when they were read or being read.
                (s.disk, s.scan) = (o.disk, o.scan);
                if o.image.is_some() || o.reading != Step::Idle {
                    (s.reading, s.read_sub) = (Step::Asked, o.image.as_ref().map_or(o.read_sub, |i| i.sub));
                }
                s.image = o.image;
            }
            if g.is_some() {
                ask();
            }
        }
        Act::View => {
            if let Some(s) = g.as_mut() {
                // The button is on a page that was drawn, so the picture has a place, and it is not shown while a pass is asked or runs.
                if let (Some(pl), Step::Idle) = (s.place, s.reading) {
                    (s.reading, s.read_sub, s.form) = (Step::Asked, pl.fit, CONTENTS);
                    ask();
                }
            }
        }
        Act::Form(v) => {
            if let Some(s) = g.as_mut() {
                s.form = v;
            }
        }
        Act::Scan => {
            if let Some(s) = g.as_mut() {
                if s.starting == Step::Idle {
                    s.starting = Step::Asked;
                    ask();
                }
            }
        }
        Act::Picture => {
            if let Some(s) = g.as_mut() {
                if let Some(pl) = s.place {
                    // The tap is inside the picture's own rectangle, laid out by the draw that kept this place: neither difference is negative, and a panel pixel from its corner is that pixel of the picture.
                    let (x, y) = ((sx - pl.x) as u32, (sy - pl.y) as u64);
                    // None where no cell lies: the rows past the last frame, or the last block.
                    match (pl.form, s.disk.as_ref().and_then(|d| d.fit)) {
                        (DISK, Some(v)) => s.picked_disk = v.layout.pixel(pl.sub, x, y).map(|q| q >> (2 * pl.sub)),
                        (DISK, None) => {}
                        _ => s.picked = s.layout.pixel(pl.sub, x, y).map(|q| q >> (2 * pl.sub)),
                    }
                }
            }
        }
    }
}
