//! android.graphics.drawable as far as a view's background reaches it: `Drawable`'s state (its bounds, its alpha, its callback), `ColorDrawable`, and the app's own drawables (Material's shapes and the like), drawn thru their `draw` override.
//! A drawable of the platform's other kinds (a gradient, a vector, a layer list, a ripple, a state list) draws nothing yet: said here, the next piece of the view work.

use crate::object::{self, set_word, word};
use crate::{Ret, abi};

/// `Drawable`'s area: words 0 to 3 its bounds, word 4 its alpha (0 to 255), word 5 a ColorDrawable's colour (ARGB), word 6 1 where its colour was set, word 7 its callback (a reference, traced).
const BOUNDS: usize = 0;
const ALPHA: usize = 4;
const COLOUR: usize = 5;
const HAS_COLOUR: usize = 6;
const CALLBACK: usize = 7;
/// The callback word, for the collector.
pub const REFS: u8 = 1 << CALLBACK;

/// `Drawable.<init>()V`: no bounds, opaque, no callback.
pub unsafe fn init(this: i64) -> i64 {
    for k in 0..abi::AREA_WORDS {
        unsafe { set_word(this, k, 0) };
    }
    unsafe { set_word(this, ALPHA, 255) };
    0
}
/// `ColorDrawable.<init>()V`, `<init>(I)V`, `getColor()I`, `setColor(I)V`.
pub unsafe fn colour_init(this: i64) -> i64 {
    unsafe { init(this) }
}
pub unsafe fn colour_init_argb(this: i64, argb: i64) -> i64 {
    unsafe { init(this) };
    unsafe { set_colour(this, argb) }
}
pub unsafe fn get_colour(this: i64) -> Ret {
    Ret::of(unsafe { word(this, COLOUR) })
}
pub unsafe fn set_colour(this: i64, argb: i64) -> i64 {
    unsafe {
        set_word(this, COLOUR, i64::from(argb as i32));
        set_word(this, HAS_COLOUR, 1);
    }
    0
}
/// `Drawable.setBounds(IIII)V`, `getBounds()Landroid/graphics/Rect;` (a new Rect each time: Android's is the drawable's own, which the app may change, said), `setAlpha(I)V`, `getAlpha()I`, `setCallback(…)V`, `getCallback()…`, `mutate()…` (itself: nothing is shared here), `getIntrinsicWidth()I` and `getIntrinsicHeight()I` (-1: no size of its own), `isStateful()Z` (no), `setState([I)Z` (no change), `invalidateSelf()V` (its callback's view drawn again).
pub unsafe fn set_bounds(this: i64, l: i64, t: i64, r: i64, b: i64) -> i64 {
    for (k, v) in [l, t, r, b].into_iter().enumerate() {
        unsafe { set_word(this, BOUNDS + k, v) };
    }
    0
}
pub unsafe fn get_bounds(this: i64) -> Ret {
    let rect = object::new(object::id_named("android.graphics.Rect"));
    unsafe { crate::view::rect_init_ltrb(rect, word(this, 0), word(this, 1), word(this, 2), word(this, 3)) };
    Ret::of(rect)
}
pub unsafe fn set_alpha(this: i64, a: i64) -> i64 {
    unsafe { set_word(this, ALPHA, a & 255) };
    0
}
pub unsafe fn get_alpha(this: i64) -> Ret {
    Ret::of(unsafe { word(this, ALPHA) })
}
pub unsafe fn set_callback(this: i64, cb: i64) -> i64 {
    unsafe { set_word(this, CALLBACK, cb) };
    0
}
pub unsafe fn get_callback(this: i64) -> Ret {
    Ret::of(unsafe { word(this, CALLBACK) })
}
pub fn mutate(this: i64) -> Ret {
    Ret::of(this)
}
pub fn intrinsic_size(_this: i64) -> Ret {
    Ret::of(-1)
}
pub fn answer_false(_this: i64) -> Ret {
    Ret::of(0)
}
pub fn set_state(_this: i64, _state: i64) -> Ret {
    Ret::of(0)
}
pub unsafe fn invalidate_self(this: i64) -> i64 {
    let cb = unsafe { word(this, CALLBACK) };
    let view = object::id(abi::VIEW);
    if cb != 0 && object::extends(unsafe { object::class_of(cb) }, view) {
        return unsafe { crate::view::view_invalidate(cb) };
    }
    0
}
/// `ColorDrawable.draw(Landroid/graphics/Canvas;)V`, and `Drawable.draw` of the platform's other kinds: a colour fills the bounds (its alpha times the drawable's); the rest draw nothing yet (the module's note).
pub unsafe fn draw(this: i64, canvas: i64) -> i64 {
    if unsafe { word(this, HAS_COLOUR) } == 0 {
        return 0;
    }
    let c = unsafe { word(this, COLOUR) } as u32;
    let a = ((c >> 24) * unsafe { word(this, ALPHA) } as u32 / 255) << 24;
    let b: [f64; 4] = core::array::from_fn(|k| unsafe { word(this, BOUNDS + k) } as f64);
    unsafe { crate::canvas::fill_rect(canvas, b[0], b[1], b[2], b[3], (c & 0x00FF_FFFF) | a) };
    0
}
/// A view's background drawn over its frame: its bounds the view's size, then its class's `draw` (the app's override, else the platform's own).
pub unsafe fn draw_background(d: i64, canvas: i64, frame: [i32; 4]) -> i64 {
    unsafe { set_bounds(d, 0, 0, i64::from(frame[2] - frame[0]), i64::from(frame[3] - frame[1])) };
    match unsafe { object::call(abi::DRAW, d, [canvas, 0, 0, 0]) } {
        Some(r) => r.thrown,
        None => unsafe { draw(d, canvas) },
    }
}
