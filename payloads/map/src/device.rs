//! The Device page (docs/DEVICE-PAGE.md; owner, 2026-12-09: "proper system monitor, vault, all the things", "literally tracing out the entire disk and same for ram into the GUI under a view button", "RAM, RRRGGGBB is generally what I assign for bits, then make an image and sample it down so you can literally see the RAM in colour. Should have a refresh button too").
//! The system's own view of itself lives in the system (the same evening: "keep the system shit in system"), so this is a settings page and no kist.
//!
//! Everything here is the kernel's typed answer (SYS_CENSUS, kernel census.rs, ferros_census): the census document for who holds each 2 MiB frame, and the RAM image for what is in them, read by the kernel and averaged before it leaves it.
//! This page asks for no pixel finer than a frame cut `sub` times each way, a pixel a panel pixel (8 KiB a pixel on husky); the call itself goes down to a byte a pixel (the zoom to come), and its gate, not the averaging, is what keeps it the deck's program's alone.
//!
//! A snapshot is taken when the page opens and at each tap on Refresh, and is dropped when the page is left (`leave`): no timer, no polling.
//! The picture is texels, one a panel pixel (owner, 2026-12-10: "I just expected way more resolution. It's super chunky", then "just always use the screen width for the image in pixels and literally draw it 1:1"): made here, handed to the display once by their BLAKE3 (its ops 95 and 96, ferros_kept::picture) and named by one short page op (98), the same bytes every frame, so a scroll draws only the rows coming into view.
//! Both forms are that one picture, as many pixels across as the widest cut of the curve the page holds (`Layout::sub_fit`), centred, never scaled; the display lets it go when this page is left (op 97, `leave`).

use super::sheet::Sheet;
use super::{call, console, look, mark_look, tr, white, wrap_lines, Batch, Choice, Map};
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;
use ferros_census::doc::{self, Census, Class};
use ferros_census::hilbert::Layout;
use ferros_census::{op, PIXEL};
use ferros_kept::picture::TEXEL;
use ferros_lang::Msg;
use ferros_sys::{freq, now};
use tatau::Style;

/// What a tap on the page does.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Act {
    /// The RAM's contents read into the picture.
    View,
    /// The census taken again, and the contents with it when they were on show.
    Refresh,
    /// The picture's form: 0 who holds each frame, 1 what is in it.
    Form(u8),
    /// A tap on the picture: what is under the finger is named.
    Picture,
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

/// Where the picture was last drawn on the page on show, in screen pixels: its left, its top, the `sub` it was drawn at (a pixel of it is a panel pixel), and the `sub` this page's width takes (`Layout::sub_fit`: what a contents pass is read at).
#[derive(Clone, Copy)]
struct Place {
    x: i64,
    y: i64,
    sub: u32,
    fit: u32,
}

/// What a picture's texels were made for: the form, the theme, the page's ground, the `sub`.
type Key = (u8, usize, u32, u32);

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
    census: Census,
    layout: Layout,
    /// The picture's rows of cells (`Layout::height(0)`, a walk of the curve done once).
    rows: u64,
    /// The timer's ticks the census took, call and parse.
    ticks: u64,
    image: Option<Image>,
    form: u8,
    /// The cell last tapped.
    picked: Option<u64>,
    place: Option<Place>,
    /// The picture last made: what for, its name, and whether the display holds it (false: refused, said once, and not tried again for the same texels).
    sent: Option<(Key, [u8; 32], bool)>,
}

/// The snapshot on show, None off the page.
/// A static and no field of `Map`: the page is this file's alone.
static SHOT: ferros_heap::SpinLock<Option<Shot>> = ferros_heap::SpinLock::new(None);

/// A picture was handed to the display and not yet let go.
static HANDED: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// The page left: the snapshot let go, so the next visit takes its own, and the display told to let go of the picture (op 97: it wipes the texels), once.
/// The picture is the person's memory: it is in the display only while this page is the one on show.
pub(super) fn leave(display: u64) {
    *SHOT.lock() = None;
    if HANDED.swap(false, core::sync::atomic::Ordering::Relaxed) {
        drop_picture(display);
    }
}

/// The display told to let go of whatever picture it holds.
/// Also said at this program's own start: a map that ended on this page left its picture in the display, and the one started in its place lets it go.
pub(super) fn drop_picture(display: u64) {
    let mut r = [0u8; 1];
    call(display, &[OP_PICTURE_DROP], &mut r);
}

/// The display started again: it holds no picture, so the next draw hands it over anew.
pub(super) fn display_new() {
    HANDED.store(false, core::sync::atomic::Ordering::Relaxed);
    if let Some(s) = SHOT.lock().as_mut() {
        s.sent = None;
    }
}

/// The census, taken now.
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
    Some(Shot { rows: layout.height(0), census, layout, ticks, image: None, form: 0, picked: None, place: None, sent: None })
}

/// The contents picture at `sub`, read now: one call, the whole of RAM, this program waiting in it.
/// A pixel is a frame's bytes over 4^sub; the kernel refuses a `sub` that leaves a pixel no byte (its `log` check), which `Layout::sub_fit` never asks.
fn image(c: &Census, layout: Layout, sub: u32) -> Option<Image> {
    let n = layout.pixels(sub);
    let mut px = alloc::vec![0u8; n as usize * PIXEL];
    let log = c.frame.ilog2() - 2 * sub;
    let t0 = now();
    let read = ferros_sys::census(op::IMAGE, &mut px, n, 0, log as u64)?;
    Some(Image { sub, px, read, ticks: now() - t0 })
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

/// Process `i`'s hue: a wavelength from 448 nm to 640 nm.
fn holder(i: u64, y: f32) -> u32 {
    let t = i as f32 * GOLDEN;
    let nm = (7 << 6) as f32 + (3 << 6) as f32 * (t - libm::floorf(t));
    look::code(ferros_glow::at_luminance(look::hue(nm), y))
}

/// A cell's colour: a process's own hue for its arc, a class's for the rest (a wavelength of 32 nm times `k`, half of it white, so no class reads as a process).
fn colour(p: &Paint, class: Class, owner: Option<u64>) -> u32 {
    let soft = |k: u32| look::code(ferros_glow::at_luminance(look::hue((k << 5) as f32).map(|v| v * 0.5 + 0.5), p.y));
    match (class, owner) {
        (Class::Free, _) => p.free,
        (Class::Kernel, _) => p.kernel,
        (Class::Reserved, _) => p.reserved,
        (Class::Held, _) => p.held,
        (Class::Arc, Some(i)) => holder(i, p.y),
        // An arc whose process has ended since.
        (Class::Arc, None) => p.held,
        (Class::Shared, _) => soft(14),
        (Class::Surface, _) => soft(15),
        (Class::Camera, _) => soft(16),
        (Class::Puck, _) => soft(17),
        (Class::System, _) => soft(18),
        (Class::Gpu, _) => soft(19),
        (Class::Returning, _) => soft(20),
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

/// The picture's texels at `sub`, row by row from the top left (ferros_kept::picture: red, green, blue): each cell's square in its holder's colour, and in the contents form each pixel the kernel read any of in its bytes' mean colour over that.
/// A place past the last frame, where no cell lies, is `none` (the page's ground, which is what lies behind the picture).
/// None when this program's heap has no room for them.
fn texels(s: &Shot, p: &Paint, sub: u32, none: u32) -> Option<Vec<u8>> {
    let rgb = |c: u32| [(c >> 16) as u8, (c >> 8) as u8, c as u8];
    let (w, h, side) = (s.layout.width(sub) as usize, (s.rows << sub) as usize, 1usize << sub);
    let mut t = Vec::new();
    t.try_reserve_exact(w * h * TEXEL).ok()?;
    let none = rgb(none);
    for _ in 0..w * h {
        t.extend_from_slice(&none);
    }
    // Each cell's square by its holder: the census's runs cover every cell once, in order, and a cell cut `sub` times is the square of that side at its own place (ferros_census `a_cell_is_a_square_block_of_the_finer_picture`).
    let mut cell = 0u64;
    for r in &s.census.runs {
        let c = rgb(colour(p, r.class, r.owner));
        for _ in 0..r.cells {
            let (x, y) = s.layout.at(0, cell);
            for j in 0..side {
                let row = ((y as usize * side + j) * w + x as usize * side) * TEXEL;
                for k in 0..side {
                    t[row + k * TEXEL..row + (k + 1) * TEXEL].copy_from_slice(&c);
                }
            }
            cell += 1;
        }
    }
    // The contents over them: a pixel the kernel read none of keeps its holder's colour.
    if let (1, Some(i)) = (s.form, &s.image) {
        for q in 0..s.layout.pixels(sub) {
            let at = q as usize * PIXEL;
            if i.px[at + 3] != 0 {
                let (x, y) = s.layout.at(sub, q);
                let o = (y as usize * w + x as usize) * TEXEL;
                t[o..o + TEXEL].copy_from_slice(&i.px[at..at + TEXEL]);
            }
        }
    }
    Some(t)
}

/// A picture's texels to the display under their name: asked first whether it holds them (op 95), else handed over in pieces, in order (op 96).
/// Whether the display holds them now; a refusal (no room in the display, or not the system's) is said on the console with the display's status.
fn hand(m: &Map, name: &[u8; 32], t: &[u8]) -> bool {
    let mut q = [0u8; 33];
    q[0] = OP_PICTURE_HAVE;
    q[1..].copy_from_slice(name);
    let mut r = [0u8; 1];
    if call(m.display, &q, &mut r) >= 1 && r[0] == 1 {
        return true;
    }
    let mut msg = alloc::vec![0u8; 49 + PICTURE_PIECE];
    msg[0] = OP_PICTURE_PUT;
    msg[1..33].copy_from_slice(name);
    msg[33..41].copy_from_slice(&(t.len() as u64).to_le_bytes());
    // The answer: 0 more due, 1 whole, 2 no room, 3 refused, 4 not the system's.
    for (k, piece) in t.chunks(PICTURE_PIECE).enumerate() {
        msg[41..49].copy_from_slice(&((k * PICTURE_PIECE) as u64).to_le_bytes());
        msg[49..49 + piece.len()].copy_from_slice(piece);
        let n = call(m.display, &msg[..49 + piece.len()], &mut r);
        if n < 1 || r[0] > 1 {
            console(m.grants, alloc::format!("map: device: the display refused the picture at piece A#{k} of A#{} bytes: answer A#{n} bytes, status A#{}\n", t.len(), r[0]).as_bytes());
            return false;
        }
    }
    r[0] == 1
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

/// The page `p`, drawn from baseline `y` down (main.rs `draw_page`, which closes the last card and takes the height).
pub(super) fn draw(m: &mut Map, b: &mut Batch, sh: &Sheet, y: &mut i64, p: usize) {
    let f = ferros_sys::numbers(Style::Glyphs);
    let gut = sh.gutter();
    let current = p == m.page;
    let mut g = SHOT.lock();
    // The page on show with no snapshot has just been opened: its census is taken here, once.
    // A neighbour laid out beside another page takes none.
    if current && g.is_none() {
        *g = take();
    }
    button(m, b, sh, y, tr(Msg::DeviceRefresh), Choice::Device(Act::Refresh));
    let Some(s) = g.as_mut() else {
        if current {
            words(b, sh, y, tr(Msg::NotRead));
        }
        return;
    };
    if s.image.is_none() {
        button(m, b, sh, y, tr(Msg::DeviceViewRam), Choice::Device(Act::View));
    }
    fact(b, sh, y, None, tr(Msg::DeviceSnapshot), &time(f, ns(s.ticks)));
    if let Some(i) = &s.image {
        fact(b, sh, y, None, tr(Msg::DeviceRamRead), &size(f, i.read));
        fact(b, sh, y, None, tr(Msg::DeviceRamTook), &time(f, ns(i.ticks)));
    }
    sh.close(b, y);
    // The picture's form, once there are contents to show (main.rs `radios`).
    if s.image.is_some() {
        let (px, mk) = (sh.uu(5, 4), sh.uu(1, 1));
        let (sw, colours, _) = mark_look(px, sh.look.accent);
        for (v, n) in [tr(Msg::DeviceHolders), tr(Msg::DeviceContents)].iter().enumerate() {
            sh.row(b, *y);
            let on = v as u8 == s.form;
            b.mark(49, gut, *y - sh.uu(1, 2), px, mk, sw, on as u8 | 4, [colours[0], colours[1], if on { white() } else { sh.look.note }, colours[3]], n);
            sh.tap(m, *y - sh.uu(2, 1), *y + sh.uu(1, 1), Choice::Device(Act::Form(v as u8)));
            *y += sh.uu(3, 1);
        }
        sh.close(b, y);
    }
    // The picture: the frames on the curve (ferros_census `hilbert`), one of its pixels one panel pixel, as many across as the widest cut the page's width holds, centred on the page's ground between two cards.
    // Never scaled: a page narrower than the cells themselves shows the middle of it.
    sh.close(b, y);
    let pt = paint(sh);
    // The page's width: the cards' and the unit each side of them (sheet.rs `Sheet::new`), the cards' right past their left.
    let fit = s.layout.sub_fit((sh.cr - sh.cl + 2 * (sh.uq >> 8)) as u64, s.census.frame.ilog2());
    // The contents are drawn at the cut they were read at, which is the page's own unless its width has changed since.
    let sub = match (s.form, &s.image) {
        (1, Some(i)) => i.sub,
        _ => fit,
    };
    let (wide, high, side) = (s.layout.width(sub) as i64, (s.rows << sub) as i64, 1i64 << sub);
    let (left, top) = (sh.cx - wide / 2, *y - sh.uu(2, 1));
    // The cell last tapped, in front of the picture (what is sent first is in front): a white dot in a ring of the page's ground, so it shows on any colour.
    if let Some(c) = s.picked {
        let (x, r) = s.layout.at(0, c);
        let (px, py) = (left + x as i64 * side + side / 2, top + r as i64 * side + side / 2);
        b.disc(px, py, side / 4, white());
        b.disc(px, py, side / 4 + sh.uu(1, 8), sh.look.ground);
    }
    // Made and sent only for a batch that is drawn: a page's height is laid out first into one that is thrown away (main.rs `settings`), which no scroll band opens.
    if b.scrolled {
        let key = (s.form, ferros_sys::theme::index(), sh.look.ground, sub);
        if !s.sent.as_ref().is_some_and(|x| x.0 == key) {
            // The texels made and handed over once for this snapshot, form and theme; after that the op alone names them.
            let t0 = now();
            s.sent = match texels(s, &pt, sub, sh.look.ground) {
                Some(t) => {
                    let name = ferros_kept::picture::name(&t);
                    let held = hand(m, &name, &t);
                    if held {
                        HANDED.store(true, core::sync::atomic::Ordering::Relaxed);
                    }
                    console(m.grants, alloc::format!("map: device: picture A#{wide} by A#{high}, A#{} bytes, {} in A#{} us\n", t.len(), if held { "handed to the display" } else { "not held by the display" }, ns(now() - t0) / 1000).as_bytes());
                    Some((key, name, held))
                }
                None => {
                    console(m.grants, alloc::format!("map: device: no room for a picture A#{wide} by A#{high}\n").as_bytes());
                    Some((key, [0; 32], false))
                }
            };
        }
        if let Some((_, name, true)) = &s.sent {
            b.picture(left, top, wide as u32, high as u32, name);
        }
        if current {
            s.place = Some(Place { x: left, y: top, sub, fit });
        }
    }
    if sh.hit {
        m.push_row(left, left + wide, top, top + high, Choice::Device(Act::Picture));
    }
    *y = top + high + sh.uu(3, 1);
    // What is under the finger: the frame's address, its number, its holder.
    let frame = s.census.frame;
    match s.picked.and_then(|c| Some((c, s.census.address(c)?, *s.census.run_of(c)?))) {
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
pub(super) fn tap(a: Act, sx: i64, sy: i64) {
    let mut g = SHOT.lock();
    match a {
        Act::Refresh => {
            let old = g.take();
            *g = take();
            if let (Some(s), Some(o)) = (g.as_mut(), old) {
                // A cell is the same address in every census (the banks are the device's), so the one tapped stays named.
                s.picked = o.picked;
                s.place = o.place;
                if let Some(i) = o.image {
                    s.image = image(&s.census, s.layout, i.sub);
                    if s.image.is_some() {
                        s.form = o.form;
                    }
                }
            }
        }
        Act::View => {
            if let Some(s) = g.as_mut() {
                // The button is on a page that was drawn, so the picture has a place.
                if let Some(pl) = s.place {
                    s.image = image(&s.census, s.layout, pl.fit);
                    if s.image.is_some() {
                        s.form = 1;
                    }
                }
            }
        }
        Act::Form(v) => {
            if let Some(s) = g.as_mut() {
                s.form = v;
            }
        }
        Act::Picture => {
            if let Some(s) = g.as_mut() {
                if let Some(pl) = s.place {
                    // The tap is inside the picture's own rectangle, laid out by the draw that kept this place: neither difference is negative, and a panel pixel from its corner is that pixel of the picture.
                    let (x, y) = (sx - pl.x, sy - pl.y);
                    // None where no cell lies: the rows past the last frame.
                    s.picked = s.layout.pixel(pl.sub, x as u32, y as u64).map(|q| q >> (2 * pl.sub));
                }
            }
        }
    }
}
