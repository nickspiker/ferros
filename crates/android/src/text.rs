//! android.widget.TextView's own part (docs/APK.md "Views"): its words, colour, size, gravity, line limits and hint, its attributes from a layout and its text appearance, measured by wrapping its words to the width its parent gives, drawn line by line in ferros's one typeface (the display's glyph engine), every line's colour under the frame.
//! The face is ferros's own (Oxanium): an app's typefaces and font families are accepted and not used yet (said here), as is ellipsizing, spans, links, editing and selection.

use crate::object;
use crate::res::{self, Value};
use crate::{Ret, RetF, abi, jstring, resources, widget};
use alloc::string::String;
use alloc::vec::Vec;

/// A TextView's own state (beside its view's, in its view state's `text` box).
#[derive(Clone)]
pub struct TextState {
    pub text: Vec<u16>,
    pub hint: Vec<u16>,
    pub colour: u32,
    pub hint_colour: u32,
    pub px: f32,
    pub max_lines: i32,
    pub all_caps: bool,
}

impl TextState {
    fn new() -> TextState {
        // Android's defaults: 14 scaled pixels, opaque black where the theme names no textColorPrimary, any number of lines.
        TextState { text: Vec::new(), hint: Vec::new(), colour: 0xFF00_0000, hint_colour: 0x6100_0000, px: 14. * f32::from(resources::density()) / 160., max_lines: i32::MAX, all_caps: false }
    }
}

/// A TextView's text state, made at first use.
///
/// # Safety
/// `view` is a TextView (or below).
pub unsafe fn state<'a>(view: i64) -> &'a mut TextState {
    let s = unsafe { widget::state(view) };
    if s.text.is_none() {
        s.text = Some(alloc::boxed::Box::new(TextState::new()));
    }
    s.text.as_mut().unwrap()
}

/// The platform's attribute ids a TextView reads (android.R.attr's).
const TEXT: u32 = 0x0101_014f;
const TEXT_COLOR: u32 = 0x0101_0098;
const TEXT_SIZE: u32 = 0x0101_0095;
const TEXT_APPEARANCE: u32 = 0x0101_0034;
const HINT: u32 = 0x0101_0150;
const MAX_LINES: u32 = 0x0101_0153;
const SINGLE_LINE: u32 = 0x0101_015d;
const TEXT_ALL_CAPS: u32 = 0x0101_038c;
const TEXT_COLOR_PRIMARY: u32 = 0x0101_0036;

/// A value's text: a layout's own string, or a string resource.
fn text_of(v: Value, e: &crate::inflate::Element) -> Option<Vec<u16>> {
    let s = resources::text_value(v, &e.doc)?;
    Some(unsafe { jstring::units(s) }.to_vec())
}

/// `TextView.<init>(Landroid/content/Context;)V` and the AttributeSet forms: the view's own, then the text's attributes (its text appearance first, then its own, the theme's textColorPrimary where neither names a colour).
pub unsafe fn init(this: i64, context: i64) -> i64 {
    unsafe { crate::view::view_init(this, context) };
    unsafe { theme_colour(this, context) };
    0
}
pub unsafe fn init_attrs(this: i64, context: i64, attrs: i64) -> i64 {
    unsafe { widget::view_init_attrs(this, context, attrs) };
    unsafe { theme_colour(this, context) };
    let Some(e) = (unsafe { crate::inflate::element(attrs) }) else { return 0 };
    let t = unsafe { state(this) };
    if let Some(style) = e.by_id(TEXT_APPEARANCE).filter(|v| v.ty == res::TYPE_REFERENCE) {
        if let Some(v) = resources::style_item(style.data, TEXT_SIZE) {
            if let Some(px) = resources::follow_value(v, 0).filter(|v| v.ty == res::TYPE_DIMENSION) {
                t.px = res::dimension(px.data, resources::density());
            }
        }
        if let Some(c) = resources::style_item(style.data, TEXT_COLOR).and_then(|v| resources::colour_value(v, 0)) {
            t.colour = c;
        }
    }
    if let Some(v) = e.by_id(TEXT) {
        if let Some(u) = text_of(v, e) {
            t.text = u;
        }
    }
    if let Some(v) = e.by_id(HINT) {
        if let Some(u) = text_of(v, e) {
            t.hint = u;
        }
    }
    if let Some(c) = e.by_id(TEXT_COLOR).and_then(|v| resources::colour_value(v, 0)) {
        t.colour = c;
    }
    if let Some(v) = e.by_id(TEXT_SIZE).and_then(|v| resources::follow_value(v, 0)).filter(|v| v.ty == res::TYPE_DIMENSION) {
        t.px = res::dimension(v.data, resources::density());
    }
    if let Some(v) = e.by_id(MAX_LINES) {
        t.max_lines = v.data as i32;
    }
    if e.by_id(SINGLE_LINE).is_some_and(|v| v.data != 0) {
        t.max_lines = 1;
    }
    if e.by_id(TEXT_ALL_CAPS).is_some_and(|v| v.data != 0) {
        t.all_caps = true;
    }
    0
}
pub unsafe fn init_attrs_style(this: i64, context: i64, attrs: i64, _style: i64) -> i64 {
    unsafe { init_attrs(this, context, attrs) }
}
pub unsafe fn init_attrs_style_res(this: i64, context: i64, attrs: i64, _style: i64, _res: i64) -> i64 {
    unsafe { init_attrs(this, context, attrs) }
}
/// The theme's textColorPrimary as the default colour, where the context's theme names one.
unsafe fn theme_colour(this: i64, context: i64) {
    if context == 0 {
        return;
    }
    let theme = unsafe { crate::app::get_theme(context) };
    if theme.thrown != 0 {
        return;
    }
    if let Some(c) = resources::theme_value(theme.value, TEXT_COLOR_PRIMARY).and_then(|v| resources::colour_value(v, theme.value)) {
        unsafe { state(this) }.colour = c;
    }
}

/// A CharSequence's units (a string's, a builder's), none for null.
unsafe fn units_of(s: i64) -> Vec<u16> {
    if s == 0 {
        return Vec::new();
    }
    if unsafe { object::class_of(s) } == abi::STRING {
        return unsafe { jstring::units(s) }.to_vec();
    }
    if object::extends(unsafe { object::class_of(s) }, object::id(abi::STRING_BUILDER)) {
        return unsafe { jstring::builder(s) }.clone();
    }
    // Another CharSequence (a span of the app's): its toString.
    let r = unsafe { jstring::value_of_object(s) };
    if r.thrown != 0 { Vec::new() } else { unsafe { jstring::units(r.value) }.to_vec() }
}

/// `TextView.setText(Ljava/lang/CharSequence;)V` (and with a BufferType), `setText(I)V`, `getText()…` (a new string of its words), `length()I`.
pub unsafe fn set_text(this: i64, s: i64) -> i64 {
    unsafe { state(this) }.text = unsafe { units_of(s) };
    unsafe { widget::request_layout(this) };
    unsafe { crate::view::view_invalidate(this) }
}
pub unsafe fn set_text_buffer(this: i64, s: i64, _kind: i64) -> i64 {
    unsafe { set_text(this, s) }
}
pub unsafe fn set_text_res(this: i64, id: i64) -> i64 {
    match resources::string_of(id) {
        Some(s) => unsafe { set_text(this, s) },
        None => resources::get_string(0, id).thrown,
    }
}
pub unsafe fn get_text(this: i64) -> Ret {
    Ret::of(jstring::new(&unsafe { state(this) }.text))
}
pub unsafe fn length(this: i64) -> Ret {
    Ret::of(unsafe { state(this) }.text.len() as i64)
}
/// `TextView.setHint(Ljava/lang/CharSequence;)V`, `setHint(I)V`, `getHint()…`.
pub unsafe fn set_hint(this: i64, s: i64) -> i64 {
    unsafe { state(this) }.hint = unsafe { units_of(s) };
    unsafe { crate::view::view_invalidate(this) }
}
pub unsafe fn set_hint_res(this: i64, id: i64) -> i64 {
    match resources::string_of(id) {
        Some(s) => unsafe { set_hint(this, s) },
        None => resources::get_string(0, id).thrown,
    }
}
pub unsafe fn get_hint(this: i64) -> Ret {
    Ret::of(jstring::new(&unsafe { state(this) }.hint))
}
/// `TextView.setTextColor(I)V`, `getCurrentTextColor()I`, `setHintTextColor(I)V`.
pub unsafe fn set_text_colour(this: i64, c: i64) -> i64 {
    unsafe { state(this) }.colour = c as u32;
    unsafe { crate::view::view_invalidate(this) }
}
pub unsafe fn get_text_colour(this: i64) -> Ret {
    Ret::of(i64::from(unsafe { state(this) }.colour as i32))
}
pub unsafe fn set_hint_colour(this: i64, c: i64) -> i64 {
    unsafe { state(this) }.hint_colour = c as u32;
    0
}
/// `TextView.setTextSize(F)V` (scaled pixels), `setTextSize(IF)V` (TypedValue's unit: 0 px, 1 dp, 2 sp, 3 pt, 4 in, 5 mm), `getTextSize()F` (pixels).
pub unsafe fn set_text_size(this: i64, sp: f64) -> i64 {
    unsafe { set_text_size_unit(this, 2, sp) }
}
pub unsafe fn set_text_size_unit(this: i64, unit: i64, v: f64) -> i64 {
    let d = f32::from(resources::density());
    let v = v as f32;
    let px = match unit {
        0 => v,
        1 | 2 => v * d / 160.,
        3 => v * d / 72.,
        4 => v * d,
        5 => v * d / 25.4,
        _ => v,
    };
    unsafe { state(this) }.px = px;
    unsafe { widget::request_layout(this) }
}
pub unsafe fn get_text_size(this: i64) -> RetF {
    RetF { value: f64::from(unsafe { state(this) }.px), thrown: 0 }
}
/// `TextView.setGravity(I)V`, `getGravity()I`, `setMaxLines(I)V`, `getMaxLines()I`, `setSingleLine()V`, `setSingleLine(Z)V`, `setLines(I)V`, `setAllCaps(Z)V`.
pub unsafe fn set_gravity(this: i64, g: i64) -> i64 {
    unsafe { widget::state(this) }.gravity = g as i32;
    unsafe { crate::view::view_invalidate(this) }
}
pub unsafe fn get_gravity(this: i64) -> Ret {
    Ret::of(i64::from(unsafe { widget::state(this) }.gravity))
}
pub unsafe fn set_max_lines(this: i64, n: i64) -> i64 {
    unsafe { state(this) }.max_lines = n as i32;
    unsafe { widget::request_layout(this) }
}
pub unsafe fn get_max_lines(this: i64) -> Ret {
    let n = unsafe { state(this) }.max_lines;
    Ret::of(if n == i32::MAX { -1 } else { i64::from(n) })
}
pub unsafe fn set_single_line(this: i64) -> i64 {
    unsafe { set_max_lines(this, 1) }
}
pub unsafe fn set_single_line_flag(this: i64, on: i64) -> i64 {
    unsafe { set_max_lines(this, if on != 0 { 1 } else { i64::from(i32::MAX) }) }
}
pub unsafe fn set_all_caps(this: i64, on: i64) -> i64 {
    unsafe { state(this) }.all_caps = on != 0;
    unsafe { crate::view::view_invalidate(this) }
}
/// What a TextView keeps and ferros's text does not use yet (the module's note): a typeface, an ellipsis, font padding, line spacing, an alignment, a movement method, compound drawables, input types.
pub fn accept(_this: i64, _v: i64) -> i64 {
    0
}
pub fn accept_two(_this: i64, _a: i64, _b: i64) -> i64 {
    0
}
pub fn accept_ff(_this: i64, _a: f64, _b: f64) -> i64 {
    0
}
pub fn accept_four(_this: i64, _a: i64, _b: i64, _c: i64, _d: i64) -> i64 {
    0
}

/// The words a TextView shows: its text, else its hint (in the hint's colour), upper-cased where asked.
unsafe fn shown(this: i64) -> (String, u32, f32, i32) {
    let t = unsafe { state(this) };
    let (u, c) = if t.text.is_empty() { (&t.hint, t.hint_colour) } else { (&t.text, t.colour) };
    let s: String = char::decode_utf16(u.iter().copied()).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).collect();
    (if t.all_caps { s.to_uppercase() } else { s }, c, t.px, t.max_lines)
}

/// The words broken into lines no wider than `width` pixels (at the spaces where it can; a word wider than the line alone on it), each line break kept: at most `max` lines.
fn wrap(text: &str, px: f32, width: f32, max: i32) -> Vec<String> {
    let g = crate::canvas::glyphs();
    let mut lines = Vec::new();
    for para in text.split('\n') {
        let mut line = String::new();
        for word in para.split(' ') {
            let candidate = if line.is_empty() { String::from(word) } else { alloc::format!("{line} {word}") };
            if !line.is_empty() && g.width(&candidate, px) > width {
                lines.push(core::mem::take(&mut line));
                line = String::from(word);
            } else {
                line = candidate;
            }
        }
        lines.push(line);
    }
    lines.truncate(max.max(1) as usize);
    lines
}

/// `TextView.onMeasure(II)V`: its words' widest line and its lines' height with its padding, within its specs (the words wrapped to the width it is given where that is fixed or bounded).
pub unsafe fn on_measure(this: i64, w: i64, h: i64) -> i64 {
    let (text, _, px, max) = unsafe { shown(this) };
    let p = unsafe { widget::state(this) }.padding;
    let (ws, hs) = (w as i32, h as i32);
    let room = if ws & (3 << 30) == 0 { f32::MAX } else { ((ws & !(3 << 30)) - p[0] - p[2]).max(0) as f32 };
    let lines = wrap(&text, px, room, max);
    let g = crate::canvas::glyphs();
    let widest = lines.iter().map(|l| g.width(l, px)).fold(0f32, f32::max);
    let (asc, desc) = g.line_metrics(px);
    let height = (asc + desc) * lines.len() as f32;
    let min = unsafe { widget::state(this) }.min;
    let mw = widget::resolve_size_and_state(i64::from((libm::ceilf(widest) as i32 + p[0] + p[2]).max(min[0])), i64::from(ws), 0).value;
    let mh = widget::resolve_size_and_state(i64::from((libm::ceilf(height) as i32 + p[1] + p[3]).max(min[1])), i64::from(hs), 0).value;
    unsafe { widget::set_measured_dimension(this, mw, mh) }
}

/// `TextView.onDraw(Landroid/graphics/Canvas;)V`: its lines inside its padding, each placed by its gravity (start, centre or end across; top, centre or bottom for the block).
pub unsafe fn on_draw(this: i64, canvas: i64) -> i64 {
    let (text, colour, px, max) = unsafe { shown(this) };
    if text.is_empty() {
        return 0;
    }
    let s = unsafe { widget::state(this) };
    let (p, f, gravity) = (s.padding, s.frame, s.gravity);
    let (w, h) = ((f[2] - f[0] - p[0] - p[2]) as f32, (f[3] - f[1] - p[1] - p[3]) as f32);
    let lines = wrap(&text, px, w, max);
    let g = crate::canvas::glyphs();
    let (asc, desc) = g.line_metrics(px);
    let block = (asc + desc) * lines.len() as f32;
    let top = p[1] as f32
        + match gravity & 0x70 {
            0x50 => h - block,
            0x10 => (h - block) * 0.5,
            _ => 0.,
        };
    for (k, line) in lines.iter().enumerate() {
        let lw = g.width(line, px);
        let x = p[0] as f32
            + match gravity & 0x07 {
                0x05 => w - lw,
                0x01 => (w - lw) * 0.5,
                _ => 0.,
            };
        let y = top + asc + (asc + desc) * k as f32;
        unsafe { crate::canvas::draw_text_at(canvas, line, x, y, px, colour) };
    }
    0
}
/// `TextView.getLineCount()I`: the lines its words take at its width now.
pub unsafe fn get_line_count(this: i64) -> Ret {
    let (text, _, px, max) = unsafe { shown(this) };
    let s = unsafe { widget::state(this) };
    let w = (s.frame[2] - s.frame[0] - s.padding[0] - s.padding[2]) as f32;
    Ret::of(wrap(&text, px, if w > 0. { w } else { f32::MAX }, max).len() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::{self, Op};
    use fluor::pixel::{G2t16, Pixel};

    /// Words wrap at spaces to the width, a line break is kept, the line limit holds.
    #[test]
    fn words_wrap_to_the_width() {
        let g = canvas::glyphs();
        let px = 40.;
        let one = g.width("notes", px);
        let lines = wrap("notes notes notes", px, one * 2. + g.width(" ", px) + 1., i32::MAX);
        assert_eq!(lines, ["notes notes", "notes"]);
        assert_eq!(wrap("a\nb", px, f32::MAX, i32::MAX), ["a", "b"]);
        assert_eq!(wrap("a b c", px, 1., 2).len(), 2);
    }

    /// A text op replayed covers pixels near its baseline in its colour and leaves the rest of the box empty.
    #[test]
    fn text_covers_its_pixels() {
        let c = crate::object::new(0);
        let mut ops: alloc::vec::Vec<Op> = alloc::vec::Vec::new();
        unsafe { crate::object::set_word(c, canvas::RECORD, &mut ops as *mut _ as i64) };
        unsafe { canvas::draw_text_at(c, "Keep", 10., 60., 48., 0xFF00_0000) };
        assert_eq!(ops.len(), 1);
        let (bw, bh) = (200, 100);
        let mut px = alloc::vec![G2t16::EMPTY; bw * bh];
        canvas::render_box(&ops, &mut px, 0, 0, bw, bh, false);
        let covered = px.iter().filter(|p| p.alpha() != 0).count();
        assert!(covered > 100, "{covered} pixels covered");
        // Nothing above the text's top or left of its start.
        assert!((0..bw).all(|x| px[x].alpha() == 0));
        assert!((0..bh).all(|y| px[y * bw].alpha() == 0));
        canvas::clear_texts();
    }
}
