//! android.graphics: `Color`, `Paint` and the enum constants its members take (`Paint.Cap`, `Paint.Style`, `Bitmap.Config`); the canvas is canvas.rs, the bitmap bitmap.rs.
//!
//! A colour is Android's ARGB int, its RGB sRGB codes (owner, 2026-11-28: "assume sRGB"): converted once where it comes in (`Paint.setColor`, `Canvas.drawColor`, `Bitmap.setPixel`), never per pixel drawn, thru vsf's colorimetric path (the one the icon tools and ferros_kept::icon take): each code to sRGB's linear light, the light to VSF RGB linear by `SRGB2VSF_RGB`, then VSF's g2t code, the code every fluor palette colour is authored in, which fluor::theme's `vsf`, `fmt` and `dark` take to the buffer's α + darkness; the alpha byte kept as it is.
//! fluor's shapes are always anti-aliased, so `setAntiAlias` is kept in the paint and changes nothing yet.

use crate::object::{self, set_word, word};
use crate::{Ret, abi};
use core::sync::atomic::{AtomicI64, Ordering};
use fluor::theme;

/// `Paint`'s area: its colour (the ARGB int, as `getColor` would give it back), anti-alias (0 or 1), stroke width (the float's 32 bits), cap (`BUTT`, `ROUND`, `SQUARE`), the colour converted (`colour_of`, done at `setColor`), the style (`FILL`, `STROKE`, `FILL_AND_STROKE`), whether a bitmap drawn with it is filtered.
const COLOUR: usize = 0;
const ANTI_ALIAS: usize = 1;
const WIDTH: usize = 2;
const CAP: usize = 3;
const INK: usize = 4;
const STYLE: usize = 5;
const FILTER: usize = 6;
/// `Paint.Cap`'s ordinals, as Android's enum declares them; a cap object's area word 0.
pub const BUTT: i64 = 0;
pub const ROUND: i64 = 1;
pub const SQUARE: i64 = 2;
/// `Paint.Style`'s ordinals.
pub const FILL: i64 = 0;
pub const STROKE: i64 = 1;
pub const FILL_AND_STROKE: i64 = 2;
/// `Paint`'s flags the constructor takes (Android's constants): anti-alias, and a bitmap filtered when it is drawn scaled.
const ANTI_ALIAS_FLAG: i64 = 1;
const FILTER_BITMAP_FLAG: i64 = 2;

/// An enum constant of the library's (the app reads it as a static field): an object outside the Java heap, its class id set by the host from the app table, its ordinal in area word 0.
pub struct Constant([AtomicI64; object::WORDS]);

impl Constant {
    const fn new(ordinal: i64) -> Constant {
        let mut o = [const { AtomicI64::new(0) }; object::WORDS];
        o[1] = AtomicI64::new(ordinal);
        Constant(o)
    }
    /// The object, as a reference.
    pub fn get(&self) -> Ret {
        Ret::of(self.0.as_ptr() as i64)
    }
    fn set_class(&self, id: u32) {
        // A class the app names not is Object's, as `object::new` has it.
        self.0[0].store(i64::from(if id == 0 { abi::OBJECT } else { id }), Ordering::Relaxed);
    }
}

pub static CAP_ROUND: Constant = Constant::new(ROUND);
pub static STYLE_FILL: Constant = Constant::new(FILL);
pub static STYLE_STROKE: Constant = Constant::new(STROKE);
pub static CONFIG_ARGB_8888: Constant = Constant::new(0);

/// Give the constants their class ids (the app table's).
pub fn set_constant_classes(cap: u32, style: u32, config: u32) {
    CAP_ROUND.set_class(cap);
    STYLE_FILL.set_class(style);
    STYLE_STROKE.set_class(style);
    CONFIG_ARGB_8888.set_class(config);
}

/// `android.graphics.Paint$Cap.ROUND`.
pub fn cap_round() -> Ret {
    CAP_ROUND.get()
}

/// `android.graphics.Paint$Style.FILL`.
pub fn style_fill() -> Ret {
    STYLE_FILL.get()
}

/// `android.graphics.Paint$Style.STROKE`.
pub fn style_stroke() -> Ret {
    STYLE_STROKE.get()
}

/// `android.graphics.Bitmap$Config.ARGB_8888`.
pub fn config_argb_8888() -> Ret {
    CONFIG_ARGB_8888.get()
}

/// Android's ARGB int as fluor's authored 8-bit α + darkness (`Pixel::from_g2t8`'s input): the RGB sRGB codes thru vsf's colorimetric conversion to VSF RGB, then the palette's path to the buffer; the alpha byte as it stands.
/// sRGB is only the space Android's colours arrive in (the owner's exception for foreign input at the ingest edge): decoded here, once per colour, never encoded to.
pub fn colour_of(argb: i64) -> u32 {
    let c = argb as u32;
    let ink = theme::dark(theme::fmt(theme::vsf(srgb_to_g2t(c))));
    (c & 0xFF00_0000) | (ink & 0x00FF_FFFF)
}

/// An int's sRGB codes (its low 24 bits) as VSF RGB g2t codes (`0x00RRGGBB`): sRGB's linear light thru `SRGB2VSF_RGB`, then g2t's encode.
/// Every entry of the matrix is positive, so no light comes out negative; sRGB's white (its D65) is not VSF RGB's, so it lands a little off VSF's grey (codes 189, 196, 199), as colorimetry says it should.
#[allow(deprecated)]
pub fn srgb_to_g2t(c: u32) -> u32 {
    use vsf::colour::convert::{apply_matrix_3x3_f32, delinearize_gamma2tanh_u8_f32};
    use vsf::colour::legacy::{constants::SRGB2VSF_RGB, convert::linearize_srgb_u8};
    let srgb = [(c >> 16) as u8, (c >> 8) as u8, c as u8].map(linearize_srgb_u8);
    let v = apply_matrix_3x3_f32(&SRGB2VSF_RGB, &srgb).map(delinearize_gamma2tanh_u8_f32);
    (u32::from(v[0]) << 16) | (u32::from(v[1]) << 8) | u32::from(v[2])
}

/// `android.graphics.Color.rgb(III)I`: opaque, `0xff << 24 | red << 16 | green << 8 | blue` as Android computes it (the arguments not masked, as there), as an int.
pub fn color_rgb(red: i64, green: i64, blue: i64) -> Ret {
    color_argb(0xFF, red, green, blue)
}

/// `android.graphics.Color.argb(IIII)I`: `alpha << 24 | red << 16 | green << 8 | blue`, as Android computes it.
pub fn color_argb(alpha: i64, red: i64, green: i64, blue: i64) -> Ret {
    let c = ((alpha as u32) << 24) | ((red as u32) << 16) | ((green as u32) << 8) | blue as u32;
    Ret::of(i64::from(c as i32))
}

/// `android.graphics.Paint.<init>()V`: Android's defaults, opaque black, no anti-alias, a hairline (width 0), butt caps, filled, unfiltered.
///
/// # Safety
/// `this` is a Paint object (all these members: their receiver is one).
pub unsafe fn paint_init(this: i64) -> i64 {
    unsafe { paint_init_flags(this, 0) }
}

/// `android.graphics.Paint.<init>(I)V`: the defaults with the flags' anti-alias and bitmap filtering.
///
/// # Safety
/// As `paint_init`.
pub unsafe fn paint_init_flags(this: i64, flags: i64) -> i64 {
    unsafe {
        paint_set_color(this, i64::from(0xFF00_0000_u32 as i32));
        set_word(this, ANTI_ALIAS, i64::from(flags & ANTI_ALIAS_FLAG != 0));
        set_word(this, WIDTH, i64::from(0f32.to_bits()));
        set_word(this, CAP, BUTT);
        set_word(this, STYLE, FILL);
        set_word(this, FILTER, i64::from(flags & FILTER_BITMAP_FLAG != 0));
    }
    0
}

/// `android.graphics.Paint.setColor(I)V`: the int kept, and its conversion made here, once (`colour_of`), for every draw that takes this paint.
///
/// # Safety
/// As `paint_init`.
pub unsafe fn paint_set_color(this: i64, colour: i64) -> i64 {
    unsafe {
        set_word(this, COLOUR, colour);
        set_word(this, INK, i64::from(colour_of(colour)));
    }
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

/// `android.graphics.Paint.setStyle(Landroid/graphics/Paint$Style;)V`: the style's ordinal; a null style throws a NullPointerException.
///
/// # Safety
/// As `paint_init`; `style` is null or a style object.
pub unsafe fn paint_set_style(this: i64, style: i64) -> i64 {
    if style == 0 {
        return object::throw(abi::NULL_POINTER);
    }
    unsafe { set_word(this, STYLE, word(style, 0)) };
    0
}

/// What a draw takes from its paint, read at the call (as Android records it).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ink {
    pub colour: u32,
    pub width: f32,
    pub cap: i64,
    pub style: i64,
    pub filter: bool,
}

/// A paint's ink.
///
/// # Safety
/// `paint` is a Paint object.
pub unsafe fn ink(paint: i64) -> Ink {
    unsafe { Ink { colour: word(paint, INK) as u32, width: f32::from_bits(word(paint, WIDTH) as u32), cap: word(paint, CAP), style: word(paint, STYLE), filter: word(paint, FILTER) != 0 } }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgb_packs_as_android_does() {
        assert_eq!(color_rgb(8, 8, 8), Ret::of(i64::from(0xFF08_0808_u32 as i32)));
        assert_eq!(color_rgb(224, 232, 240), Ret::of(i64::from(0xFFE0_E8F0_u32 as i32)));
        assert_eq!(color_argb(140, 220, 220, 220), Ret::of(i64::from(0x8CDC_DCDC_u32 as i32)));
        // Negative as an int, held sign-extended (the opaque alpha byte is the int's sign).
        assert!(color_rgb(0, 0, 0).value < 0);
    }

    #[test]
    fn a_paint_keeps_its_fields() {
        let p = object::new(0);
        unsafe {
            paint_init(p);
            assert_eq!(ink(p), Ink { colour: colour_of(i64::from(0xFF00_0000_u32 as i32)), width: 0., cap: BUTT, style: FILL, filter: false });
            paint_set_color(p, color_rgb(224, 232, 240).value);
            paint_set_anti_alias(p, 1);
            paint_set_stroke_width(p, f64::from(14.75f32));
            assert_eq!(paint_set_stroke_cap(p, cap_round().value), 0);
            assert_eq!(paint_set_style(p, style_stroke().value), 0);
            assert_eq!(word(p, ANTI_ALIAS), 1);
            assert_eq!(ink(p), Ink { colour: colour_of(color_rgb(224, 232, 240).value), width: 14.75, cap: ROUND, style: STROKE, filter: false });
            assert_eq!(object::class_of(paint_set_stroke_cap(p, 0)), abi::NULL_POINTER);
            assert_eq!(object::class_of(paint_set_style(p, 0)), abi::NULL_POINTER);
            let f = object::new(0);
            paint_init_flags(f, ANTI_ALIAS_FLAG | FILTER_BITMAP_FLAG);
            assert!(ink(f).filter && word(f, ANTI_ALIAS) == 1);
        }
    }

    #[test]
    fn colours_are_srgb_converted() {
        // sRGB black is fluor's black; sRGB white is near VSF's diffuse white (g2t 194 in all three), a little warm in red and cool in blue, its D65 not VSF's white.
        assert_eq!(colour_of(i64::from(0xFF00_0000_u32 as i32)), theme::dark(theme::fmt(theme::vsf(0))));
        let w = srgb_to_g2t(0xFF_FFFF);
        let (r, g, b) = (w >> 16, (w >> 8) & 0xFF, w & 0xFF);
        assert!(r < g && g < b && (r, b) > (184, 0) && b < 204, "{w:06X}");
        // The alpha byte passes as it stands.
        assert_eq!(colour_of(i64::from(0x8012_3456_u32 as i32)) >> 24, 0x80);
        // A primary is not taken as a VSF code: sRGB's red is less saturated than VSF RGB's, so its green and blue are lit.
        let red = colour_of(i64::from(0xFFFF_0000_u32 as i32));
        assert_ne!(red, theme::dark(theme::fmt(theme::vsf(0xC2_0000))));
        assert!(srgb_to_g2t(0xFF_0000) & 0xFFFF != 0, "{red:08X}");
    }
}
