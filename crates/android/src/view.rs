//! android.view: `View` (its context and its invalidated flag, which the host reads) and `MotionEvent` (the host fills one per touch).

use crate::Ret;
use crate::RetF;
use crate::object::{set_word, word};

/// `View`'s area: word 0 its context, word 1 whether it is invalidated (1 after `invalidate`, cleared by the host when it draws).
const CONTEXT: usize = 0;
const INVALID: usize = 1;
/// `MotionEvent`'s area: its action, x and y (each float's 32 bits).
const ACTION: usize = 0;
const X: usize = 1;
const Y: usize = 2;

/// `MotionEvent`'s actions (Android's constants).
pub const ACTION_DOWN: i64 = 0;
pub const ACTION_UP: i64 = 1;
pub const ACTION_MOVE: i64 = 2;

/// `android.view.View.<init>(Landroid/content/Context;)V`.
///
/// # Safety
/// `this` is a View object (all these View members: their receiver is one).
pub unsafe fn view_init(this: i64, context: i64) -> i64 {
    unsafe {
        set_word(this, CONTEXT, context);
        set_word(this, INVALID, 0);
    }
    0
}

/// `android.view.View.invalidate()V`: drawn again at the host's next pass.
///
/// # Safety
/// As `view_init`.
pub unsafe fn view_invalidate(this: i64) -> i64 {
    unsafe { set_word(this, INVALID, 1) };
    0
}

/// Whether the view was invalidated since the last call, the flag cleared.
///
/// # Safety
/// As `view_init`.
pub unsafe fn take_invalidated(view: i64) -> bool {
    unsafe {
        let was = word(view, INVALID) != 0;
        set_word(view, INVALID, 0);
        was
    }
}

/// Fill the host's motion event for the next `onTouchEvent`.
///
/// # Safety
/// `event` is a MotionEvent object.
pub unsafe fn set_event(event: i64, action: i64, x: f32, y: f32) {
    unsafe {
        set_word(event, ACTION, action);
        set_word(event, X, i64::from(x.to_bits()));
        set_word(event, Y, i64::from(y.to_bits()));
    }
}

/// `android.view.MotionEvent.getActionMasked()I`: the action without its pointer index (the low byte).
///
/// # Safety
/// `this` is a MotionEvent object (all these: their receiver is one).
pub unsafe fn motion_event_get_action_masked(this: i64) -> Ret {
    Ret::of(unsafe { word(this, ACTION) } & 0xFF)
}

/// `android.view.MotionEvent.getX()F`.
///
/// # Safety
/// As `motion_event_get_action_masked`.
pub unsafe fn motion_event_get_x(this: i64) -> RetF {
    RetF { value: f64::from(f32::from_bits(unsafe { word(this, X) } as u32)), thrown: 0 }
}

/// `android.view.MotionEvent.getY()F`.
///
/// # Safety
/// As `motion_event_get_action_masked`.
pub unsafe fn motion_event_get_y(this: i64) -> RetF {
    RetF { value: f64::from(f32::from_bits(unsafe { word(this, Y) } as u32)), thrown: 0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object;

    #[test]
    fn an_event_reads_back() {
        let e = object::new(0);
        unsafe {
            set_event(e, ACTION_MOVE, 12.5, 700.25);
            assert_eq!(motion_event_get_action_masked(e), Ret::of(ACTION_MOVE));
            assert_eq!(motion_event_get_x(e), RetF { value: 12.5, thrown: 0 });
            assert_eq!(motion_event_get_y(e), RetF { value: 700.25, thrown: 0 });
        }
    }

    #[test]
    fn invalidate_is_taken_once() {
        let v = object::new(0);
        unsafe {
            view_init(v, 42);
            assert!(!take_invalidated(v));
            view_invalidate(v);
            assert!(take_invalidated(v));
            assert!(!take_invalidated(v));
            assert_eq!(word(v, CONTEXT), 42);
        }
    }
}
