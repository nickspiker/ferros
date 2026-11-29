//! The host loop (docs/APK.md "The library"): the app's launcher activity made and created, its content view sized, drawn after each `invalidate` and handed each touch, on the display's app surface and the touch server.
//!
//! It is ferros_fluor's run loop in what a masked no_std process can reach (ferros_fluor is a std crate, and fluor's ferros host writes the surface by pointer, which the mask forbids, SANDBOX.md "Handles"): the display's op 5 for the panel, the surface reached thru its handle, a full-panel window shown with op 22 (`window::show_full`, fluor's G2T16 pixels, opaque), the touch server's op 2 for its range and op 0 for its contacts, display op 27 for whether a contact that enters is this window's.
//! The loop is the touch server's doorbell (owner, 2026-11-28: "Touch, ideally doorbelled or event related of course"): op 0 with its `WAIT` byte is held by the server until a contact event lands, so between touches the pad sits in that call and costs nothing; each answer's records go to the view, and an `invalidate` among them is drawn before the next call.
//! The kist's grant slots are the implicit set's (KISTS.md "The implicit set"): 1 the display, 2 the touch server, 3 the surface.
//! Calls into the app go thru the app table toka emits (toka/src/dex/abi.rs): the override's address from the receiver's vtable at the slot the table names for its class, called thru that callback's trampoline; a class that does not override a callback gets the library's own (for these four, nothing to do).
//! Every finger down on the window is passed, as Android's pointers: each gets the lowest pointer id free when it lands, a second finger down is a POINTER_DOWN with its index, a finger up while others stay a POINTER_UP, and each event carries every finger down.
//! What is not here yet: being put behind and brought back (display op 62, which fluor's host holds on a thread of its own), the keyboard, the safe area.
//! An exception no handler caught ends the process, said on the console, as an uncaught exception ends an Android app.

use crate::gc;
use crate::canvas::{self, Op};
use crate::graphics;
use crate::object::{self, set_word};
use crate::{Ret, abi, app, view};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};
use ferros_sys::{ERR, Handle, call, cap, console, dma, exit, window};

/// The grants, for the collector's report (a plain function pointer, so it reads them from here).
static GRANTS: AtomicU64 = AtomicU64::new(0);

const S_DISPLAY: u64 = 1;
const S_TOUCH: u64 = 2;
const S_SURFACE: u64 = 3;
type Surface = Handle<S_SURFACE>;

/// The touch server's contact record (payloads/touch: id, phase, kind, pressure, x u16, y u16, major, minor), and its phases.
const RECORD: usize = 12;
const ENTER: u8 = 0;
const MOVE: u8 = 1;
const LEAVE: u8 = 2;
/// Op 0's second byte: held while nothing is new, answered when the next contact event lands (payloads/touch).
const WAIT: u8 = 1;

/// A trampoline into the app (abi.rs `APP_CALLS`): (method, receiver, a, b, c, d) to (value, thrown).
type Call = extern "C" fn(i64, i64, i64, i64, i64, i64) -> Ret;

/// The app table toka emitted, at its address.
struct App {
    at: u64,
}

impl App {
    fn u32_at(&self, off: usize) -> u32 {
        unsafe { ((self.at as usize + off) as *const u32).read() }
    }
    fn i32_at(&self, off: usize) -> i32 {
        self.u32_at(off) as i32
    }
    /// The address an i32 cell names, an offset from the table.
    fn addr(&self, off: usize) -> u64 {
        self.at.wrapping_add(self.i32_at(off) as i64 as u64)
    }

    /// The method that runs for callback `cb` on `obj`: its class's override from its vtable, or None where the class keeps the library's.
    /// Every object's first word is a class id of this image (toka writes it at every allocation, and so does `object::new`), so its row of slots is the table's.
    fn method(&self, obj: i64, cb: usize) -> Option<i64> {
        let class = unsafe { object::class_of(obj) } as usize;
        let slot = self.i32_at(abi::APP_SLOTS + 4 * (class * abi::CALLBACKS.len() + cb));
        if slot < 0 {
            return None;
        }
        let classes = self.addr(abi::APP_CLASSES);
        let entry = classes as usize + class * abi::CLASS_ENTRY;
        let vtable = classes.wrapping_add(unsafe { ((entry + 4) as *const i32).read() } as i64 as u64);
        let rel = unsafe { ((vtable as usize + 4 * slot as usize) as *const i32).read() };
        Some(classes.wrapping_add(rel as i64 as u64) as i64)
    }

    /// Callback `cb` on `obj` with up to four words: its value and thrown word, or (0, 0) where the class keeps the library's (each of these does nothing).
    fn call(&self, cb: usize, obj: i64, args: [i64; 4]) -> Ret {
        match self.method(obj, cb) {
            Some(f) => {
                let t: Call = unsafe { core::mem::transmute(self.addr(abi::APP_CALLS + 4 * cb) as usize) };
                t(f, obj, args[0], args[1], args[2], args[3])
            }
            None => Ret::of(0),
        }
    }
}

/// `v` in decimal after `A#`, into `out` at `at`.
fn decimal(out: &mut [u8; 1 << 7], at: &mut usize, v: u64) {
    out[*at..*at + 2].copy_from_slice(b"A#");
    *at += 2;
    // A u64 has at most 20 decimal digits (u64::MAX is A#18446744073709551615).
    let mut digits = [0u8; 20];
    let (mut n, mut k) = (v, 0);
    loop {
        digits[k] = b'0' + (n % 10) as u8;
        n /= 10;
        k += 1;
        if n == 0 {
            break;
        }
    }
    while k > 0 {
        k -= 1;
        out[*at] = digits[k];
        *at += 1;
    }
}

/// A line of words and numbers, each number in decimal after `A#`, said on the console.
fn say(grants: u64, parts: &[(&[u8], Option<u64>)]) {
    let mut line = [0u8; 1 << 7];
    let mut at = 0;
    for &(words, number) in parts {
        line[at..at + words.len()].copy_from_slice(words);
        at += words.len();
        if let Some(v) = number {
            decimal(&mut line, &mut at, v);
        }
    }
    line[at] = b'\n';
    console(grants, &line[..at + 1]);
}

/// The collector's numbers after each collection, for the first eight and then every 64th: what stayed live, what was freed, the heap's bytes, the time.
fn report_gc(s: &gc::Stats) {
    let n = s.collections - 1;
    if n >= 8 && n & 63 != 0 {
        return;
    }
    let us = s.ticks * 1_000_000 / ferros_sys::freq();
    say(GRANTS.load(Ordering::Relaxed), &[(b"android: gc ", Some(n)), (b": live ", Some(s.live_bytes as u64)), (b" bytes in ", Some(s.live_objects as u64)), (b" objects, freed ", Some(s.freed_bytes as u64)), (b" bytes in ", Some(s.freed_objects as u64)), (b", heap ", Some(s.heap_bytes as u64)), (b" bytes, ", Some(us)), (b" us", None)]);
}

/// An exception no handler caught, from `what`: said, and the process ends.
fn uncaught(grants: u64, thrown: i64, what: &[u8]) {
    if thrown == 0 {
        return;
    }
    let mut line = [0u8; 1 << 7];
    let head = b"android: an uncaught exception of class ";
    line[..head.len()].copy_from_slice(head);
    let mut at = head.len();
    decimal(&mut line, &mut at, u64::from(unsafe { object::class_of(thrown) }));
    let from = b" from ";
    line[at..at + from.len()].copy_from_slice(from);
    at += from.len();
    line[at..at + what.len()].copy_from_slice(what);
    at += what.len();
    line[at] = b'\n';
    console(grants, &line[..at + 1]);
    exit(5)
}

/// Whether the panel point (x, y) is this window's (display op 27): a contact that entered on another window, or a corner the system holds, is not the app's.
fn mine(display: u64, base: u64, x: u16, y: u16) -> bool {
    let mut m = [0u8; 13];
    m[0] = 27;
    m[1..9].copy_from_slice(&base.to_le_bytes());
    m[9..11].copy_from_slice(&x.to_le_bytes());
    m[11..13].copy_from_slice(&y.to_le_bytes());
    let mut r = [0u8; 4];
    call(display, &m, &mut r) >= 1 && r[0] == 1
}

/// The box a present draws for what the view says is dirty, in the `w` × `h` panel: (x, y, width, height), its left edge and width even (so each row starts on a 16-byte boundary of the surface: the porch is 64 bytes and a pixel 8), cut to the panel; None for nothing to draw.
/// WHY the cut: the box is the app's (`invalidate(Rect)` takes any ints), and a row or column outside the panel would be written past the frame's rows, onto other rows under the handle's mask.
/// PROOF it is needed: an app's box is Java's ints, and PadView's stroke boxes reach past the edges by the stroke's half width wherever a finger runs off the glass.
fn present_box(dirty: view::Dirty, w: usize, h: usize) -> Option<(usize, usize, usize, usize)> {
    let (l, t, r, b) = match dirty {
        view::Dirty::Clean => return None,
        view::Dirty::Whole => (0, 0, w as i64, h as i64),
        view::Dirty::Box(l, t, r, b) => (l, t, r, b),
    };
    let (l, t, r, b) = (l.max(0) & !1, t.max(0), ((r.min(w as i64) + 1) & !1).min(w as i64), b.min(h as i64));
    if r <= l || b <= t {
        return None;
    }
    Some((l as usize, t as usize, (r - l) as usize, (b - t) as usize))
}

/// Launch the app the table describes and run it until it ends.
pub fn run(grants: u64, table: u64) -> ! {
    ferros_sys::panic_grants(grants);
    let app = App { at: table };
    let mut ids = [0u32; abi::LIBRARY_CLASSES.len()];
    for (k, id) in ids.iter_mut().enumerate() {
        *id = app.u32_at(abi::APP_LIBRARY_IDS + 4 * k);
    }
    object::set_ids(ids);
    graphics::set_constant_classes(ids[abi::PAINT_CAP], ids[abi::PAINT_STYLE], ids[abi::BITMAP_CONFIG]);
    // The collector reads the app's class table, statics and shadow stack from here on (docs/APK.md "The collector").
    GRANTS.store(grants, Ordering::Relaxed);
    let heap = gc::global();
    heap.set_types(unsafe { gc::Types::from_app(table as usize) });
    heap.now = Some(ferros_sys::now);
    heap.report = Some(report_gc);

    let display = cap(grants, S_DISPLAY);
    let touch = cap(grants, S_TOUCH);
    let mut r = [0u8; 1 << 8];
    if call(display, &[5], &mut r) < 4 {
        console(grants, b"android: no display server behind the display grant\n");
        exit(1);
    }
    let (w, h) = (u16::from_le_bytes([r[0], r[1]]) as usize, u16::from_le_bytes([r[2], r[3]]) as usize);
    let base = dma(cap(grants, S_SURFACE));
    if base == 0 || base == ERR {
        console(grants, b"android: no app surface behind the surface grant\n");
        exit(2);
    }
    // WHY: the surface is the kernel's region and the frame the panel's size; a surface smaller than the frame would have the frame's rows wrap inside it under the handle's mask, drawn over each other.
    if Surface::len() < window::PORCH + (w * h * 8) as u64 {
        console(grants, b"android: the surface's handle is smaller than the panel\n");
        exit(3);
    }
    // The touch panel's range, scaled to the panel's pixels, as fluor's ferros host scales it.
    // WHY the tests on 0: the range is the touch server's word, and a server that answers 0 (no panel read yet) would divide by zero; its records are then taken as panel pixels, which its own doc says they are.
    let (sx, sy) = if call(touch, &[2], &mut r) >= 4 {
        let (xm, ym) = (u16::from_le_bytes([r[0], r[1]]) as f32, u16::from_le_bytes([r[2], r[3]]) as f32);
        (if xm > 0. { (w as f32 - 1.) / xm } else { 1. }, if ym > 0. { (h as f32 - 1.) / ym } else { 1. })
    } else {
        (1., 1.)
    };

    // The activity: made, created (a null Bundle: nothing saved), its view taken and sized once, as Android's first layout does.
    let new: extern "C" fn() -> Ret = unsafe { core::mem::transmute(app.addr(abi::APP_NEW_ACTIVITY) as usize) };
    let Ret { value: activity, thrown } = new();
    uncaught(grants, thrown, b"the activity's constructor");
    // The host's handles are the collector's roots: the activity (its content view traced from it), the canvas and the motion event below.
    gc::global().root(activity);
    uncaught(grants, app.call(abi::ON_CREATE, activity, [0; 4]).thrown, b"onCreate");
    let view = unsafe { app::content_view(activity) };
    if view == 0 {
        console(grants, b"android: the activity set no content view; nothing to show\n");
        exit(4);
    }
    // Traced from the activity too; rooted for itself, as the host keeps it.
    gc::global().root(view);
    uncaught(grants, app.call(abi::ON_SIZE_CHANGED, view, [w as i64, h as i64, 0, 0]).thrown, b"onSizeChanged");

    // The canvas the view draws on, its record the frame's calls (reached only thru its pointer: the canvas holds it while the app draws); the motion event each touch fills; the box's pixels (no frame of the whole panel: the surface keeps every pixel it was given, so only a box that changed is drawn and written).
    let ops: *mut Vec<Op> = Box::into_raw(Box::new(Vec::new()));
    let canvas = object::new(object::id(abi::CANVAS));
    gc::global().root(canvas);
    unsafe { set_word(canvas, canvas::RECORD, ops as i64) };
    let event = object::new(object::id(abi::MOTION_EVENT));
    gc::global().root(event);
    let mut scratch: Vec<u64> = Vec::new();
    // The fingers down on this window, in pointer-index order, each with the touch server's contact id it follows.
    let mut pointers: Vec<view::Pointer> = Vec::new();
    let mut contacts: Vec<u8> = Vec::new();
    let mut first = true;
    let mut failed = false;
    let mut invalidates: u64 = 0;
    loop {
        // The first frame (the whole view, the ground painted once), and the view's dirty box after an `invalidate` (onCreate's, or a touch's below), before the next call waits.
        let dirty = if first { view::Dirty::Whole } else { unsafe { view::take_dirty(view) } };
        first = false;
        if let Some((bx, by, bw, bh)) = present_box(dirty, w, h) {
            unsafe { (*ops).clear() };
            uncaught(grants, app.call(abi::ON_DRAW, view, [canvas, 0, 0, 0]).thrown, b"onDraw");
            let t0 = ferros_sys::now();
            // The box's rows at a 16-byte boundary of the scratch (a Vec<u64> is only 8-aligned), so with the box's even left edge and even width every row is written by `write_words`' q-register run.
            scratch.resize(bw * bh + 1, 0);
            let lead = (scratch.as_ptr() as usize >> 3) & 1;
            let px = &mut scratch[lead..lead + bw * bh];
            canvas::render_box(unsafe { &*ops }, px, bx, by, bw, bh, true);
            let t1 = ferros_sys::now();
            for y in 0..bh {
                Surface::write_words(window::PORCH + (((by + y) * w + bx) * 8) as u64, &px[y * bw..(y + 1) * bw]);
            }
            let t2 = ferros_sys::now();
            // The present's cost, said for the first eight frames and then every 64th (the owner, 2026-11-28: "Talk to me on the 32MB frame"): the replay of the draws that touch the box into it, then the box's rows thru the handle to the surface, the record's length, the box.
            if invalidates < 8 || invalidates & 63 == 0 {
                let us = |ticks: u64| ticks * 1_000_000 / ferros_sys::freq();
                let n = unsafe { (*ops).len() } as u64;
                say(grants, &[(b"android: present ", Some(invalidates)), (b": replay ", Some(us(t1 - t0))), (b" us, write ", Some(us(t2 - t1))), (b" us, ops ", Some(n)), (b", box ", Some(bw as u64)), (b" x ", Some(bh as u64)), (b"", None)]);
            }
            invalidates += 1;
            if !window::show_full(display, base, 0, 0, w as u16, h as u16, window::APP, window::G2T16, (bx as u16, by as u16, bw as u16, bh as u16), window::OPAQUE) {
                console(grants, b"android: the display refused the window\n");
                exit(6);
            }
        }
        // A touch server from before the doorbell (op 2's features byte without bit 0) answers this at once and the loop would spin: that pairing is wrong, and the fix is the stow order (the touch server first on every device), not a poll here.
        let n = call(touch, &[0, WAIT], &mut r);
        // A touch server that ended holding the call fails it once, and the next call waits for the one after it; two failures in a row, or a reply with no count byte, is no touch server behind the grant, and nothing more will ever reach the view.
        if n == ERR || n == 0 {
            if failed {
                console(grants, b"android: no touch server answers; the app ends\n");
                exit(7);
            }
            failed = true;
            continue;
        }
        failed = false;
        // The touch server says how many records it sent; a reply shorter than its count is a bug there, and the slice panics on it.
        for k in 0..r[0] as usize {
            let rec = &r[1 + k * RECORD..1 + (k + 1) * RECORD];
            let (id, phase) = (rec[0], rec[1]);
            let x = u16::from_le_bytes([rec[4], rec[5]]) as f32 * sx;
            let y = u16::from_le_bytes([rec[6], rec[7]]) as f32 * sy;
            // Android's pressure is 0 to 1; the touch server passes its controller's byte.
            let pressure = rec[3] as f32 / 255.;
            let at = contacts.iter().position(|&c| c == id);
            let action = match (phase, at) {
                // WHY the 32: Android's pointer ids are 0 to 31 by its contract, and apps index arrays by them (Toddler draw's are 32 long); a contact past 32 at once is not passed.
                (ENTER, None) if pointers.len() < 32 && mine(display, base, x as u16, y as u16) => {
                    // The lowest id no finger down holds, as Android gives them.
                    let pid = (0..32).find(|k| !pointers.iter().any(|p| p.id == *k)).unwrap();
                    pointers.push(view::Pointer { id: pid, x, y, pressure });
                    contacts.push(id);
                    if pointers.len() == 1 { view::ACTION_DOWN } else { view::ACTION_POINTER_DOWN | ((pointers.len() as i64 - 1) << view::INDEX_SHIFT) }
                }
                (MOVE, Some(k)) => {
                    pointers[k] = view::Pointer { id: pointers[k].id, x, y, pressure };
                    view::ACTION_MOVE
                }
                (LEAVE, Some(k)) => {
                    pointers[k] = view::Pointer { id: pointers[k].id, x, y, pressure };
                    if pointers.len() == 1 { view::ACTION_UP } else { view::ACTION_POINTER_UP | ((k as i64) << view::INDEX_SHIFT) }
                }
                _ => continue,
            };
            unsafe { view::set_event(event, action, &pointers) };
            uncaught(grants, app.call(abi::ON_TOUCH_EVENT, view, [event, 0, 0, 0]).thrown, b"onTouchEvent");
            // A finger that left is gone once the app has seen its last event.
            if phase == LEAVE && let Some(k) = at {
                pointers.remove(k);
                contacts.remove(k);
            }
        }
    }
}
