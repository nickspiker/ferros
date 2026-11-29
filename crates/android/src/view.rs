//! android.view: `View` (its context and its dirty box, which the host reads) and `MotionEvent` (the host fills one per touch, every finger down in it); android.graphics.Rect, the box `invalidate(Rect)` carries.

use crate::object::{self, set_word, word};
use crate::{Ret, RetF, abi};

/// `View`'s area: word 0 its context, word 1 its dirty state (`CLEAN`, `BOX`, `WHOLE`), words 2 to 5 the dirty box's left, top, right and bottom while the state is `BOX` (the union of every `invalidate(Rect)` since the host last drew).
const CONTEXT: usize = 0;
const DIRTY: usize = 1;
const LEFT: usize = 2;
const TOP: usize = 3;
const RIGHT: usize = 4;
const BOTTOM: usize = 5;
const CLEAN: i64 = 0;
const BOX: i64 = 1;
const WHOLE: i64 = 2;
/// `MotionEvent`'s area: its action (the masked action in the low byte, the pointer index in the next, as Android packs them), its pointer count, and its pointers (a `*const Pointer` the host keeps).
const ACTION: usize = 0;
const COUNT: usize = 1;
const POINTERS: usize = 2;

/// One finger of an event: its pointer id (Android's, 0 to 31, the lowest free when it touched), where it is, its pressure (0 to 1).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pointer {
    pub id: i64,
    pub x: f32,
    pub y: f32,
    pub pressure: f32,
}
/// `Rect`'s area: left, top, right, bottom, each an int held sign-extended.
const R_LEFT: usize = 0;
const R_TOP: usize = 1;
const R_RIGHT: usize = 2;
const R_BOTTOM: usize = 3;

/// `MotionEvent`'s actions (Android's constants), and where an action keeps its pointer index.
pub const ACTION_DOWN: i64 = 0;
pub const ACTION_UP: i64 = 1;
pub const ACTION_MOVE: i64 = 2;
pub const ACTION_POINTER_DOWN: i64 = 5;
pub const ACTION_POINTER_UP: i64 = 6;
pub const INDEX_SHIFT: i64 = 8;

/// What a view needs drawn: nothing, a box (left, top, right, bottom, in the view's pixels, right and bottom exclusive as Android's `Rect` has them), or the whole view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dirty {
    Clean,
    Box(i64, i64, i64, i64),
    Whole,
}

/// `android.view.View.<init>(Landroid/content/Context;)V`.
///
/// # Safety
/// `this` is a View object (all these View members: their receiver is one).
pub unsafe fn view_init(this: i64, context: i64) -> i64 {
    unsafe {
        set_word(this, CONTEXT, context);
        set_word(this, DIRTY, CLEAN);
        crate::widget::state(this);
    }
    0
}

/// The view's context (a reference the collector traces).
///
/// # Safety
/// As `view_init`.
pub unsafe fn context(view: i64) -> i64 {
    unsafe { word(view, CONTEXT) }
}

/// `android.view.View.invalidate()V`: the whole view drawn again at the host's next pass.
///
/// # Safety
/// As `view_init`.
pub unsafe fn view_invalidate(this: i64) -> i64 {
    // In a tree, the view's whole frame at its place in the root (the root is what the host draws); a view alone (the root itself, or one in no tree) its whole self.
    let (root, dx, dy) = unsafe { placed(this) };
    if root == this {
        unsafe { set_word(this, DIRTY, WHOLE) };
        return 0;
    }
    let f = unsafe { crate::widget::state(this) }.frame;
    unsafe { dirty_join_here(root, dx, dy, dx + i64::from(f[2] - f[0]), dy + i64::from(f[3] - f[1])) };
    0
}

/// A view's root and its place in the root's coordinates: the sum of the frames' corners up its parents.
unsafe fn placed(view: i64) -> (i64, i64, i64) {
    let (mut v, mut x, mut y) = (view, 0i64, 0i64);
    loop {
        let s = unsafe { crate::widget::state(v) };
        if s.parent == 0 {
            return (v, x, y);
        }
        x += i64::from(s.frame[0]) + s.translation[0] as i64;
        y += i64::from(s.frame[1]) + s.translation[1] as i64;
        v = s.parent;
    }
}

/// The box (l, t, r, b) joined to the view's dirty area: the union of the boxes since the last draw, or the whole view where that was asked.
/// An empty box (right not past left, or bottom not past top) asks for nothing, as Android's `invalidate` ignores one.
///
/// # Safety
/// As `view_init`.
unsafe fn dirty_join(view: i64, l: i64, t: i64, r: i64, b: i64) {
    let (root, dx, dy) = unsafe { placed(view) };
    unsafe { dirty_join_here(root, l + dx, t + dy, r + dx, b + dy) };
}

/// The box joined to `view`'s own dirty area (the root's, in its coordinates).
unsafe fn dirty_join_here(view: i64, l: i64, t: i64, r: i64, b: i64) {
    if r <= l || b <= t {
        return;
    }
    unsafe {
        match word(view, DIRTY) {
            CLEAN => {
                set_word(view, DIRTY, BOX);
                set_word(view, LEFT, l);
                set_word(view, TOP, t);
                set_word(view, RIGHT, r);
                set_word(view, BOTTOM, b);
            }
            BOX => {
                // The union of two boxes is the smallest box holding both: each edge the outer of the two.
                set_word(view, LEFT, word(view, LEFT).min(l));
                set_word(view, TOP, word(view, TOP).min(t));
                set_word(view, RIGHT, word(view, RIGHT).max(r));
                set_word(view, BOTTOM, word(view, BOTTOM).max(b));
            }
            _ => {}
        }
    }
}

/// `android.view.View.invalidate(Landroid/graphics/Rect;)V`: that box drawn again at the host's next pass; a null box throws a NullPointerException, as Android's does.
///
/// # Safety
/// As `view_init`; `rect` is null or a Rect object.
pub unsafe fn view_invalidate_rect(this: i64, rect: i64) -> i64 {
    if rect == 0 {
        return object::throw(abi::NULL_POINTER);
    }
    unsafe { dirty_join(this, word(rect, R_LEFT), word(rect, R_TOP), word(rect, R_RIGHT), word(rect, R_BOTTOM)) };
    0
}

/// `android.view.View.invalidate(IIII)V`: the box (l, t, r, b), as `invalidate(Rect)`.
///
/// # Safety
/// As `view_init`.
pub unsafe fn view_invalidate_ltrb(this: i64, l: i64, t: i64, r: i64, b: i64) -> i64 {
    unsafe { dirty_join(this, l, t, r, b) };
    0
}

/// What the view needs drawn since the last call, its state cleared.
///
/// # Safety
/// As `view_init`.
pub unsafe fn take_dirty(view: i64) -> Dirty {
    unsafe {
        let d = match word(view, DIRTY) {
            BOX => Dirty::Box(word(view, LEFT), word(view, TOP), word(view, RIGHT), word(view, BOTTOM)),
            WHOLE => Dirty::Whole,
            _ => Dirty::Clean,
        };
        set_word(view, DIRTY, CLEAN);
        d
    }
}

/// `android.graphics.Rect.<init>()V`: the empty box at the origin.
///
/// # Safety
/// `this` is a Rect object (all these Rect members: their receiver is one).
pub unsafe fn rect_init(this: i64) -> i64 {
    unsafe { rect_set(this, 0, 0, 0, 0) }
}

/// `android.graphics.Rect.<init>(IIII)V`.
///
/// # Safety
/// As `rect_init`.
pub unsafe fn rect_init_ltrb(this: i64, l: i64, t: i64, r: i64, b: i64) -> i64 {
    unsafe { rect_set(this, l, t, r, b) }
}

/// `android.graphics.Rect.set(IIII)V`: the four edges as given, not sorted, as Android's.
///
/// # Safety
/// As `rect_init`.
pub unsafe fn rect_set(this: i64, l: i64, t: i64, r: i64, b: i64) -> i64 {
    unsafe {
        set_word(this, R_LEFT, l);
        set_word(this, R_TOP, t);
        set_word(this, R_RIGHT, r);
        set_word(this, R_BOTTOM, b);
    }
    0
}

/// Fill the host's motion event for the next `onTouchEvent`: its action (with its pointer index packed in) and every finger down.
///
/// # Safety
/// `event` is a MotionEvent object; `pointers` lives while the event is handed to the app.
pub unsafe fn set_event(event: i64, action: i64, pointers: &[Pointer]) {
    unsafe {
        set_word(event, ACTION, action);
        set_word(event, COUNT, pointers.len() as i64);
        set_word(event, POINTERS, pointers.as_ptr() as i64);
    }
}

/// The event's pointers.
///
/// # Safety
/// `event` is a MotionEvent object the host filled.
unsafe fn pointers<'a>(event: i64) -> &'a [Pointer] {
    unsafe { core::slice::from_raw_parts(word(event, POINTERS) as *const Pointer, word(event, COUNT) as usize) }
}

/// The pointer at `index`, or an IllegalArgumentException as Android's `pointerIndex out of range`.
/// WHY the bounds test: the index is the app's int, and past the count the read would land past the host's pointers.
/// PROOF it is needed: an app may pass any int, and an app passes `findPointerIndex`'s answer after testing it, which a slip in its test would not.
///
/// # Safety
/// As `pointers`.
unsafe fn pointer(event: i64, index: i64) -> Result<Pointer, i64> {
    let p = unsafe { pointers(event) };
    if index < 0 || index as usize >= p.len() {
        return Err(object::throw(abi::ILLEGAL_ARGUMENT));
    }
    Ok(p[index as usize])
}

fn float(v: f32) -> RetF {
    RetF { value: f64::from(v), thrown: 0 }
}

fn thrown_f(t: i64) -> RetF {
    RetF { value: 0., thrown: t }
}

/// `android.view.MotionEvent.getActionMasked()I`: the action without its pointer index (the low byte).
///
/// # Safety
/// `this` is a MotionEvent object the host filled (all these: their receiver is one).
pub unsafe fn motion_event_get_action_masked(this: i64) -> Ret {
    Ret::of(unsafe { word(this, ACTION) } & 0xFF)
}

/// `android.view.MotionEvent.getActionIndex()I`: the index of the pointer a POINTER_DOWN or POINTER_UP is about.
///
/// # Safety
/// As `motion_event_get_action_masked`.
pub unsafe fn motion_event_get_action_index(this: i64) -> Ret {
    Ret::of((unsafe { word(this, ACTION) } >> INDEX_SHIFT) & 0xFF)
}

/// `android.view.MotionEvent.getPointerCount()I`.
///
/// # Safety
/// As `motion_event_get_action_masked`.
pub unsafe fn motion_event_get_pointer_count(this: i64) -> Ret {
    Ret::of(unsafe { word(this, COUNT) })
}

/// `android.view.MotionEvent.getPointerId(I)I`.
///
/// # Safety
/// As `motion_event_get_action_masked`.
pub unsafe fn motion_event_get_pointer_id(this: i64, index: i64) -> Ret {
    match unsafe { pointer(this, index) } {
        Ok(p) => Ret::of(p.id),
        Err(t) => Ret::throw(t),
    }
}

/// `android.view.MotionEvent.findPointerIndex(I)I`: the index of the pointer with that id, -1 for none.
///
/// # Safety
/// As `motion_event_get_action_masked`.
pub unsafe fn motion_event_find_pointer_index(this: i64, id: i64) -> Ret {
    Ret::of(unsafe { pointers(this) }.iter().position(|p| p.id == id).map_or(-1, |k| k as i64))
}

/// `android.view.MotionEvent.getX(I)F`.
///
/// # Safety
/// As `motion_event_get_action_masked`.
pub unsafe fn motion_event_get_x_at(this: i64, index: i64) -> RetF {
    match unsafe { pointer(this, index) } {
        Ok(p) => float(p.x),
        Err(t) => thrown_f(t),
    }
}

/// `android.view.MotionEvent.getY(I)F`.
///
/// # Safety
/// As `motion_event_get_action_masked`.
pub unsafe fn motion_event_get_y_at(this: i64, index: i64) -> RetF {
    match unsafe { pointer(this, index) } {
        Ok(p) => float(p.y),
        Err(t) => thrown_f(t),
    }
}

/// `android.view.MotionEvent.getPressure(I)F`.
///
/// # Safety
/// As `motion_event_get_action_masked`.
pub unsafe fn motion_event_get_pressure_at(this: i64, index: i64) -> RetF {
    match unsafe { pointer(this, index) } {
        Ok(p) => float(p.pressure),
        Err(t) => thrown_f(t),
    }
}

/// `android.view.MotionEvent.getX()F`: the first pointer's, as Android's.
///
/// # Safety
/// As `motion_event_get_action_masked`.
pub unsafe fn motion_event_get_x(this: i64) -> RetF {
    unsafe { motion_event_get_x_at(this, 0) }
}

/// `android.view.MotionEvent.getY()F`: the first pointer's.
///
/// # Safety
/// As `motion_event_get_action_masked`.
pub unsafe fn motion_event_get_y(this: i64) -> RetF {
    unsafe { motion_event_get_y_at(this, 0) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object;

    #[test]
    fn an_event_reads_back() {
        let e = object::new(0);
        let ps = [Pointer { id: 0, x: 12.5, y: 700.25, pressure: 0.5 }, Pointer { id: 3, x: 1., y: 2., pressure: 1. }];
        unsafe {
            set_event(e, ACTION_MOVE, &ps[..1]);
            assert_eq!(motion_event_get_action_masked(e), Ret::of(ACTION_MOVE));
            assert_eq!(motion_event_get_x(e), RetF { value: 12.5, thrown: 0 });
            assert_eq!(motion_event_get_y(e), RetF { value: 700.25, thrown: 0 });
            set_event(e, ACTION_POINTER_DOWN | 1 << INDEX_SHIFT, &ps);
            assert_eq!((motion_event_get_action_masked(e), motion_event_get_action_index(e)), (Ret::of(ACTION_POINTER_DOWN), Ret::of(1)));
            assert_eq!(motion_event_get_pointer_count(e), Ret::of(2));
            assert_eq!(motion_event_get_pointer_id(e, 1), Ret::of(3));
            assert_eq!(motion_event_find_pointer_index(e, 3), Ret::of(1));
            assert_eq!(motion_event_find_pointer_index(e, 9), Ret::of(-1));
            assert_eq!(motion_event_get_pressure_at(e, 1), RetF { value: 1., thrown: 0 });
            assert_eq!(object::class_of(motion_event_get_x_at(e, 2).thrown), abi::ILLEGAL_ARGUMENT);
            assert_eq!(object::class_of(motion_event_get_pointer_id(e, -1).thrown), abi::ILLEGAL_ARGUMENT);
        }
    }

    #[test]
    fn invalidate_is_taken_once() {
        let v = object::new(0);
        unsafe {
            view_init(v, 42);
            assert_eq!(take_dirty(v), Dirty::Clean);
            view_invalidate(v);
            assert_eq!(take_dirty(v), Dirty::Whole);
            assert_eq!(take_dirty(v), Dirty::Clean);
            assert_eq!(context(v), 42);
        }
    }

    #[test]
    fn boxes_join_and_the_whole_wins() {
        let v = object::new(0);
        let r = object::new(0);
        unsafe {
            view_init(v, 0);
            rect_init_ltrb(r, 10, 20, 30, 40);
            assert_eq!(view_invalidate_rect(v, r), 0);
            view_invalidate_ltrb(v, 5, 25, 12, 60);
            // An empty box asks for nothing.
            view_invalidate_ltrb(v, 100, 100, 100, 200);
            assert_eq!(take_dirty(v), Dirty::Box(5, 20, 30, 60));
            view_invalidate_ltrb(v, 1, 1, 2, 2);
            view_invalidate(v);
            view_invalidate_ltrb(v, 1, 1, 2, 2);
            assert_eq!(take_dirty(v), Dirty::Whole);
            assert_eq!(object::class_of(view_invalidate_rect(v, 0)), abi::NULL_POINTER);
        }
    }
}
