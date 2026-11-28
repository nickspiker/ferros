//! android.graphics: `Color`, `Paint` and its `Cap`, and `Canvas`, which records an `onDraw`'s calls and renders them thru fluor.
//!
//! Android's canvas is painter's order (each call over the last); ferros composes front to back thru fluor's `under` only (AGENT.md).
//! So the canvas records each call as an `Op`, and `render` walks the record from its last call to its first, each one composed `under` what is already there: the same picture, since a stack of source-over layers is the same stack read front to back, and an opaque pixel stops the walk.
//! A colour is Android's ARGB int; its RGB is taken as a VSF RGB code at gamma 2, as every display op's colour and the device theme's are, and turned into fluor's α + darkness by the path ferros_fluor's `ink` takes (fluor::theme `from_gamma2`, `vsf`, `fmt`, `dark`), its alpha kept.
//! fluor's shapes are always anti-aliased, so `setAntiAlias` is kept in the paint and changes nothing yet; a stroke style (`setStyle`) is not in the pad's surface: every rect is filled.

use crate::object::{self, set_word, word};
use crate::{Ret, abi};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicI64, Ordering};
use fluor::canvas::{Canvas, Damage};
use fluor::paint::shape;
use fluor::pixel::{G2t16, Pixel};
use fluor::theme;

/// `Paint`'s area: its colour (the ARGB int), anti-alias (0 or 1), stroke width (the float's 32 bits), cap (`BUTT`, `ROUND`, `SQUARE`).
const COLOUR: usize = 0;
const ANTI_ALIAS: usize = 1;
const WIDTH: usize = 2;
const CAP: usize = 3;
/// `Paint.Cap`'s ordinals, as Android's enum declares them; a cap object's area word 0.
pub const BUTT: i64 = 0;
pub const ROUND: i64 = 1;
pub const SQUARE: i64 = 2;
/// `Canvas`'s area: word 0 the record its draws go into (a `*mut Vec<Op>` the host sets).
pub const RECORD: usize = 0;

/// `Paint.Cap.ROUND`, the one cap object (the app reads it as a static field): its class id set by the host from the app table, its ordinal in area word 0.
static CAP_ROUND: [AtomicI64; object::WORDS] = {
    let mut o = [const { AtomicI64::new(0) }; object::WORDS];
    o[1] = AtomicI64::new(ROUND);
    o
};

/// Give the cap objects their class id (the app table's `Paint$Cap` id).
pub fn set_cap_class(id: u32) {
    CAP_ROUND[0].store(i64::from(id), Ordering::Relaxed);
}

/// One recorded call: a whole-canvas colour, a filled rect (centre and size), a line (its ends, its stroke width, its cap), each colour already fluor's α + darkness.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Fill { colour: u32 },
    Rect { cx: f32, cy: f32, w: f32, h: f32, colour: u32 },
    Line { x0: f32, y0: f32, x1: f32, y1: f32, width: f32, cap: i64, colour: u32 },
}

/// Android's ARGB int as fluor's authored 8-bit α + darkness (`Pixel::from_g2t8`'s input): the RGB as a VSF RGB code at gamma 2 thru ferros_fluor's `ink` path, the alpha byte as it stands.
pub fn colour_of(argb: i64) -> u32 {
    let c = argb as u32;
    let ink = theme::dark(theme::fmt(theme::vsf(theme::from_gamma2(c & 0x00FF_FFFF))));
    (c & 0xFF00_0000) | (ink & 0x00FF_FFFF)
}

/// `android.graphics.Color.rgb(III)I`: opaque, `0xff << 24 | red << 16 | green << 8 | blue` as Android computes it (the arguments not masked, as there), as an int.
pub fn color_rgb(red: i64, green: i64, blue: i64) -> Ret {
    let c = (0xFF_u32 << 24) | ((red as u32) << 16) | ((green as u32) << 8) | blue as u32;
    Ret::of(i64::from(c as i32))
}

/// `android.graphics.Paint.<init>()V`: Android's defaults, opaque black, no anti-alias, a hairline (width 0), butt caps.
///
/// # Safety
/// `this` is a Paint object (all these members: their receiver is one).
pub unsafe fn paint_init(this: i64) -> i64 {
    unsafe {
        set_word(this, COLOUR, i64::from(0xFF00_0000_u32 as i32));
        set_word(this, ANTI_ALIAS, 0);
        set_word(this, WIDTH, i64::from(0f32.to_bits()));
        set_word(this, CAP, BUTT);
    }
    0
}

/// `android.graphics.Paint.setColor(I)V`.
///
/// # Safety
/// As `paint_init`.
pub unsafe fn paint_set_color(this: i64, colour: i64) -> i64 {
    unsafe { set_word(this, COLOUR, colour) };
    0
}

/// `android.graphics.Paint.setAntiAlias(Z)V`.
///
/// # Safety
/// As `paint_init`.
pub unsafe fn paint_set_anti_alias(this: i64, on: i64) -> i64 {
    unsafe { set_word(this, ANTI_ALIAS, on) };
    0
}

/// `android.graphics.Paint.setStrokeWidth(F)V`: the float's 32 bits kept (toka promotes it to an f64 to pass it, exactly).
///
/// # Safety
/// As `paint_init`.
pub unsafe fn paint_set_stroke_width(this: i64, width: f64) -> i64 {
    unsafe { set_word(this, WIDTH, i64::from((width as f32).to_bits())) };
    0
}

/// `android.graphics.Paint.setStrokeCap(Landroid/graphics/Paint$Cap;)V`: the cap's ordinal; a null cap throws a NullPointerException, as Android's does.
///
/// # Safety
/// As `paint_init`; `cap` is null or a cap object.
pub unsafe fn paint_set_stroke_cap(this: i64, cap: i64) -> i64 {
    if cap == 0 {
        return object::throw(abi::NULL_POINTER);
    }
    unsafe { set_word(this, CAP, word(cap, 0)) };
    0
}

/// `android.graphics.Paint$Cap.ROUND`: the round cap object.
pub fn cap_round() -> Ret {
    Ret::of(CAP_ROUND.as_ptr() as i64)
}

/// A paint's colour, stroke width and cap, as a draw takes them (the paint is read at the call, as Android records it).
///
/// # Safety
/// `paint` is a Paint object.
unsafe fn paint_of(paint: i64) -> (u32, f32, i64) {
    unsafe { (colour_of(word(paint, COLOUR)), f32::from_bits(word(paint, WIDTH) as u32), word(paint, CAP)) }
}

/// The record a canvas draws into.
///
/// # Safety
/// `canvas` is the host's canvas object, its record set.
unsafe fn record<'a>(canvas: i64) -> &'a mut Vec<Op> {
    unsafe { &mut *(word(canvas, RECORD) as *mut Vec<Op>) }
}

/// `android.graphics.Canvas.drawColor(I)V`: the whole canvas in the colour.
///
/// # Safety
/// As `record`.
pub unsafe fn draw_color(this: i64, colour: i64) -> i64 {
    unsafe { record(this) }.push(Op::Fill { colour: colour_of(colour) });
    0
}

/// `android.graphics.Canvas.drawLine(FFFFLandroid/graphics/Paint;)V`: a null paint throws a NullPointerException, as Android's does.
///
/// # Safety
/// As `record`; `paint` is null or a Paint object.
pub unsafe fn draw_line(this: i64, x0: f64, y0: f64, x1: f64, y1: f64, paint: i64) -> i64 {
    if paint == 0 {
        return object::throw(abi::NULL_POINTER);
    }
    let (colour, width, cap) = unsafe { paint_of(paint) };
    unsafe { record(this) }.push(Op::Line { x0: x0 as f32, y0: y0 as f32, x1: x1 as f32, y1: y1 as f32, width, cap, colour });
    0
}

/// `android.graphics.Canvas.drawRect(FFFFLandroid/graphics/Paint;)V`: filled (the default style); a null paint throws a NullPointerException.
///
/// # Safety
/// As `draw_line`.
pub unsafe fn draw_rect(this: i64, left: f64, top: f64, right: f64, bottom: f64, paint: i64) -> i64 {
    if paint == 0 {
        return object::throw(abi::NULL_POINTER);
    }
    let (colour, _, _) = unsafe { paint_of(paint) };
    let (l, t, r, b) = (left as f32, top as f32, right as f32, bottom as f32);
    // Skia sorts a rect's edges before it fills one, so a rect given right-to-left is the same rect.
    unsafe { record(this) }.push(Op::Rect { cx: (l + r) * 0.5, cy: (t + b) * 0.5, w: libm::fabsf(r - l), h: libm::fabsf(b - t), colour });
    0
}

/// The record rendered into `pixels` (`w` × `h`, every pixel replaced): the calls from the last to the first, each composed under the ones after it, then the window's ground (opaque black, the device theme's `ground`) under everything, so the frame is opaque.
pub fn render(ops: &[Op], pixels: &mut [G2t16], w: usize, h: usize) {
    pixels.fill(G2t16::EMPTY);
    let mut damage = Damage::new();
    let mut c = Canvas::new(pixels, w, h, &mut damage);
    for op in ops.iter().rev() {
        match *op {
            Op::Fill { colour } => G2t16::under_chunk_const(c.pixels, G2t16::from_g2t8(colour)),
            Op::Rect { cx, cy, w, h, colour } => shape::draw_rect(&mut c, cx, cy, w, h, colour, None),
            Op::Line { x0, y0, x1, y1, width, cap, colour } => {
                let (dx, dy) = (x1 - x0, y1 - y0);
                // Android's width 0 is a hairline: one pixel at any scale.
                let thick = if width == 0. { 1. } else { width };
                // A square cap reaches half the width past each end; a butt or round one stops at the ends (the round one's halves are the circles below).
                let reach = if cap == SQUARE { thick } else { 0. };
                shape::draw_rect_rotated(&mut c, (x0 + x1) * 0.5, (y0 + y1) * 0.5, libm::hypotf(dx, dy) + reach, thick, libm::atan2f(dy, dx), colour, None);
                if cap == ROUND {
                    shape::draw_circle(&mut c, x0, y0, thick * 0.5, colour, None);
                    shape::draw_circle(&mut c, x1, y1, thick * 0.5, colour, None);
                }
            }
        }
    }
    G2t16::under_chunk_const(c.pixels, G2t16::from_g2t8(theme::dark(theme::fmt(theme::vsf(theme::from_gamma2(0))))));
}

#[cfg(test)]
mod tests {
    use super::*;
    use fluor::pixel::{Blend, BlendMode};

    #[test]
    fn rgb_packs_as_android_does() {
        assert_eq!(color_rgb(8, 8, 8), Ret::of(i64::from(0xFF08_0808_u32 as i32)));
        assert_eq!(color_rgb(224, 232, 240), Ret::of(i64::from(0xFFE0_E8F0_u32 as i32)));
        // Negative as an int, held sign-extended (the opaque alpha byte is the int's sign).
        assert!(color_rgb(0, 0, 0).value < 0);
    }

    #[test]
    fn a_paint_keeps_its_fields() {
        let p = object::new(0);
        unsafe {
            paint_init(p);
            assert_eq!(paint_of(p), (colour_of(i64::from(0xFF00_0000_u32 as i32)), 0., BUTT));
            paint_set_color(p, color_rgb(224, 232, 240).value);
            paint_set_anti_alias(p, 1);
            paint_set_stroke_width(p, f64::from(14.75f32));
            assert_eq!(paint_set_stroke_cap(p, cap_round().value), 0);
            assert_eq!(word(p, ANTI_ALIAS), 1);
            assert_eq!(paint_of(p), (colour_of(color_rgb(224, 232, 240).value), 14.75, ROUND));
            let t = paint_set_stroke_cap(p, 0);
            assert_eq!(object::class_of(t), abi::NULL_POINTER);
        }
    }

    #[test]
    fn colours_take_the_ink_path() {
        // Opaque black and white at gamma 2 are fluor's own black and diffuse-white codes' ink.
        assert_eq!(colour_of(i64::from(0xFF00_0000_u32 as i32)), theme::dark(theme::fmt(theme::vsf(theme::from_gamma2(0)))));
        assert_eq!(colour_of(i64::from(0x8012_3456_u32 as i32)) >> 24, 0x80);
    }

    /// The pad's frame in miniature: the background, a line, a rect on top; the record replayed front to back is what painter's order would show.
    #[test]
    fn render_is_painters_order_composed_front_to_back() {
        let (w, h) = (64, 32);
        let mut px = vec![0u64; w * h];
        let bg = colour_of(color_rgb(8, 8, 8).value);
        let ink = colour_of(color_rgb(224, 232, 240).value);
        let red = colour_of(color_rgb(200, 0, 0).value);
        let ops = [
            Op::Fill { colour: bg },
            Op::Line { x0: 8., y0: 16., x1: 40., y1: 16., width: 6., cap: ROUND, colour: ink },
            Op::Rect { cx: 40., cy: 16., w: 8., h: 8., colour: red },
        ];
        render(&ops, &mut px, w, h);
        let solid = |c: u32| G2t16::EMPTY.under(G2t16::from_g2t8(c), BlendMode::Normal);
        // The rect drawn last is in front of the line where they overlap.
        assert_eq!(px[16 * w + 40], solid(red));
        // The line's middle, and its round cap past its first end, over the background.
        assert_eq!(px[16 * w + 20], solid(ink));
        assert_eq!(px[16 * w + 6], solid(ink));
        // The background everywhere nothing else is.
        assert_eq!(px[2 * w + 60], solid(bg));
        // Every pixel opaque: the ground under it all.
        assert!(px.iter().all(|&p| p.alpha() == G2t16::ONE));
    }

    #[test]
    fn a_canvas_records_its_calls() {
        let mut ops: Vec<Op> = Vec::new();
        let canvas = object::new(0);
        let p = object::new(0);
        unsafe {
            set_word(canvas, RECORD, &mut ops as *mut Vec<Op> as i64);
            paint_init(p);
            paint_set_stroke_width(p, 3.);
            assert_eq!(draw_color(canvas, color_rgb(8, 8, 8).value), 0);
            assert_eq!(draw_line(canvas, 1., 2., 3., 4., p), 0);
            assert_eq!(draw_rect(canvas, 30., 10., 20., 20., p), 0);
            assert_eq!(object::class_of(draw_line(canvas, 0., 0., 1., 1., 0)), abi::NULL_POINTER);
        }
        assert_eq!(ops.len(), 3);
        assert_eq!(ops[1], Op::Line { x0: 1., y0: 2., x1: 3., y1: 4., width: 3., cap: BUTT, colour: colour_of(i64::from(0xFF00_0000_u32 as i32)) });
        assert_eq!(ops[2], Op::Rect { cx: 25., cy: 15., w: 10., h: 10., colour: colour_of(i64::from(0xFF00_0000_u32 as i32)) });
    }
}
