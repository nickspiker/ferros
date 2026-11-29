//! The host loop (docs/APK.md "The library"): the app's launcher activity made and created, its content view sized, drawn after each `invalidate` and handed each touch, on the display's app surface and the touch server.
//!
//! It is ferros_fluor's run loop in what a masked no_std process can reach (ferros_fluor is a std crate, and fluor's ferros host writes the surface by pointer, which the mask forbids, SANDBOX.md "Handles"): the display's op 5 for the panel, the surface reached thru its handle, a full-panel window shown with op 22 (`window::show_full`, fluor's G2T16 pixels, opaque), the touch server's op 2 for its range and op 0 for its contacts, display op 27 for whether a contact that enters is this window's.
//! The loop is the touch server's doorbell (owner, 2026-11-28: "Touch, ideally doorbelled or event related of course"): op 0 with its `WAIT` byte is held by the server until a contact event lands, so between touches the pad sits in that call and costs nothing; each answer's records go to the view, and an `invalidate` among them is drawn before the next call.
//! The kist's grant slots are the implicit set's (KISTS.md "The implicit set"): 1 the display, 2 the touch server, 3 the surface.
//! Calls into the app go thru the app table toka emits (toka/src/dex/abi.rs): the override's address from the receiver's vtable at the slot the table names for its class, called thru that callback's trampoline; a class that does not override a callback gets the library's own (for these four, nothing to do).
//! One pointer is followed, the first finger down (`primary`): a second finger is not passed to the app yet (MotionEvent's pointer indices are a later stage).
//! What is not here yet: being put behind and brought back (display op 62, which fluor's host holds on a thread of its own), the keyboard, the safe area.
//! An exception no handler caught ends the process, said on the console, as an uncaught exception ends an Android app.

use crate::graphics::{self, Op};
use crate::object::{self, set_word};
use crate::{Ret, abi, app, view};
use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;
use ferros_sys::{ERR, Handle, call, cap, console, dma, exit, window};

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

/// Launch the app the table describes and run it until it ends.
pub fn run(grants: u64, table: u64) -> ! {
    ferros_sys::panic_grants(grants);
    let app = App { at: table };
    let mut ids = [0u32; abi::LIBRARY_CLASSES.len()];
    for (k, id) in ids.iter_mut().enumerate() {
        *id = app.u32_at(abi::APP_LIBRARY_IDS + 4 * k);
    }
    object::set_ids(ids);
    graphics::set_cap_class(ids[abi::PAINT_CAP]);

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
    uncaught(grants, app.call(abi::ON_CREATE, activity, [0; 4]).thrown, b"onCreate");
    let view = unsafe { app::content_view(activity) };
    if view == 0 {
        console(grants, b"android: the activity set no content view; nothing to show\n");
        exit(4);
    }
    uncaught(grants, app.call(abi::ON_SIZE_CHANGED, view, [w as i64, h as i64, 0, 0]).thrown, b"onSizeChanged");

    // The canvas the view draws on, its record the frame's calls (reached only thru its pointer: the canvas holds it while the app draws); the motion event each touch fills; the frame itself.
    let ops: *mut Vec<Op> = Box::into_raw(Box::new(Vec::new()));
    let canvas = object::new(object::id(abi::CANVAS));
    unsafe { set_word(canvas, graphics::RECORD, ops as i64) };
    let event = object::new(object::id(abi::MOTION_EVENT));
    let mut frame = vec![0u64; w * h];
    let mut primary: Option<u8> = None;
    let mut first = true;
    let mut failed = false;
    let mut invalidates: u64 = 0;
    loop {
        // The first frame, and the view again after an `invalidate` (onCreate's, or a touch's below), before the next call waits.
        if first || unsafe { view::take_invalidated(view) } {
            first = false;
            unsafe { (*ops).clear() };
            uncaught(grants, app.call(abi::ON_DRAW, view, [canvas, 0, 0, 0]).thrown, b"onDraw");
            let t0 = ferros_sys::now();
            graphics::render(unsafe { &*ops }, &mut frame, w, h);
            let t1 = ferros_sys::now();
            Surface::write_words(window::PORCH, &frame);
            let t2 = ferros_sys::now();
            // The present's cost, said for the first eight frames and then every 64th (the owner, 2026-11-28: "Talk to me on the 32MB frame"): the replay of every recorded draw into the frame, then the frame thru the handle to the surface.
            if invalidates < 8 || invalidates & 63 == 0 {
                let us = |ticks: u64| ticks * 1_000_000 / ferros_sys::freq();
                let mut line = [0u8; 1 << 7];
                let head = b"android: present ";
                line[..head.len()].copy_from_slice(head);
                let mut at = head.len();
                decimal(&mut line, &mut at, invalidates);
                let a = b": replay ";
                line[at..at + a.len()].copy_from_slice(a);
                at += a.len();
                decimal(&mut line, &mut at, us(t1 - t0));
                let b = b" us, write ";
                line[at..at + b.len()].copy_from_slice(b);
                at += b.len();
                decimal(&mut line, &mut at, us(t2 - t1));
                let c = b" us, ops ";
                line[at..at + c.len()].copy_from_slice(c);
                at += c.len();
                decimal(&mut line, &mut at, unsafe { (*ops).len() } as u64);
                line[at] = b'\n';
                console(grants, &line[..at + 1]);
            }
            invalidates += 1;
            if !window::show_full(display, base, 0, 0, w as u16, h as u16, window::APP, window::G2T16, (0, 0, w as u16, h as u16), window::OPAQUE) {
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
            let action = match (phase, primary) {
                (ENTER, None) if mine(display, base, x as u16, y as u16) => {
                    primary = Some(id);
                    view::ACTION_DOWN
                }
                (MOVE, Some(p)) if p == id => view::ACTION_MOVE,
                (LEAVE, Some(p)) if p == id => {
                    primary = None;
                    view::ACTION_UP
                }
                _ => continue,
            };
            unsafe { view::set_event(event, action, x, y) };
            uncaught(grants, app.call(abi::ON_TOUCH_EVENT, view, [event, 0, 0, 0]).thrown, b"onTouchEvent");
        }
    }
}
