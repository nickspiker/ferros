//! android.graphics.Canvas: the view's canvas, which records an `onDraw`'s calls for the host to replay thru fluor, and a canvas made on a bitmap, which draws each call into it at once.
//!
//! Android's canvas is painter's order (each call over the last); ferros composes front to back thru fluor's `under` only (AGENT.md).
//! So the view's canvas records each call as an `Op`, and `render_box` walks the record from its last call to its first, each one composed `under` what is already there: the same picture, since a stack of source-over layers is the same stack read front to back, and an opaque pixel stops the walk.
//! A bitmap's canvas has no record: each call is drawn alone into a box of its own and the bitmap's pixels go under it there (`flatten_premult`, the bitmap a composite already), the call in front of everything drawn before, as painter's order has it.
//! A filled shape is fluor's: a rect `draw_rect`, a circle `draw_circle`, a line a rotated rect with circles for round caps; a stroked circle is a ring (`draw_ring_segments`, one segment), a stroked rect four bands; a bitmap is its pixels under what is there, scaled by nearest or bilinear sampling when the paint filters.

use crate::graphics::{self, FILL_AND_STROKE, ROUND, SQUARE, STROKE};
use crate::object::{self, set_word, word};
use crate::{abi, bitmap};
use alloc::vec;
use alloc::vec::Vec;
use fluor::canvas::{Canvas as Plane, Damage};
use fluor::paint::{flatten_premult, shape};
use fluor::pixel::{Blend, BlendMode, G2t16, Pixel};
use fluor::theme;

/// `Canvas`'s area: word 0 the record its draws go into (a `*mut Vec<Op>` the host sets), word 1 the bitmap it draws into (a reference, which the collector traces), one of the two; word 2 its saved translations (a `*mut Vec<(f32, f32)>`, the current one last; none for a canvas that never translated).
pub const RECORD: usize = 0;
pub const BITMAP: usize = 1;
const SAVES: usize = 2;

/// A canvas's saved translations, made at first use (the current translation the last; the first (0, 0) is the canvas's own and never restored past).
unsafe fn saves<'a>(canvas: i64) -> &'a mut Vec<(f32, f32)> {
    let p = unsafe { word(canvas, SAVES) } as *mut Vec<(f32, f32)>;
    if p.is_null() {
        let v = alloc::boxed::Box::into_raw(alloc::boxed::Box::new(vec![(0f32, 0f32)]));
        unsafe { set_word(canvas, SAVES, v as i64) };
        return unsafe { &mut *v };
    }
    unsafe { &mut *p }
}

/// The current translation, (0, 0) for a canvas that never translated.
unsafe fn offset(canvas: i64) -> (f32, f32) {
    let p = unsafe { word(canvas, SAVES) } as *const Vec<(f32, f32)>;
    if p.is_null() { (0., 0.) } else { *unsafe { &*p }.last().unwrap() }
}

/// An op moved by (dx, dy).
fn shifted(op: Op, dx: f32, dy: f32) -> Op {
    let (ix, iy) = (libm::roundf(dx) as i32, libm::roundf(dy) as i32);
    match op {
        Op::Fill { .. } => op,
        Op::Rect { cx, cy, w, h, colour } => Op::Rect { cx: cx + dx, cy: cy + dy, w, h, colour },
        Op::Frame { l, t, r, b, stroke, colour } => Op::Frame { l: l + dx, t: t + dy, r: r + dx, b: b + dy, stroke, colour },
        Op::Line { x0, y0, x1, y1, width, cap, colour } => Op::Line { x0: x0 + dx, y0: y0 + dy, x1: x1 + dx, y1: y1 + dy, width, cap, colour },
        Op::Circle { cx, cy, r, colour } => Op::Circle { cx: cx + dx, cy: cy + dy, r, colour },
        Op::Ring { cx, cy, r, stroke, colour } => Op::Ring { cx: cx + dx, cy: cy + dy, r, stroke, colour },
        Op::Bitmap { pixels, bw, bh, x, y } => Op::Bitmap { pixels, bw, bh, x: x + ix, y: y + iy },
        Op::Scaled { pixels, bw, bh, src, dst, filter } => Op::Scaled { pixels, bw, bh, src, dst: [dst[0] + ix, dst[1] + iy, dst[2] + ix, dst[3] + iy], filter },
        Op::Text { slot, x, y, px, width, colour } => Op::Text { slot, x: x + dx, y: y + dy, px, width, colour },
    }
}

/// `Canvas.translate(FF)V`: every later call moved by (dx, dy), until the save it was made after is restored.
pub unsafe fn translate(this: i64, dx: f64, dy: f64) -> i64 {
    let v = unsafe { saves(this) };
    let (x, y) = *v.last().unwrap();
    *v.last_mut().unwrap() = (x + dx as f32, y + dy as f32);
    0
}
/// `Canvas.save()I`: the translation saved; the count of saves before it (Android's).
pub unsafe fn save(this: i64) -> crate::Ret {
    let v = unsafe { saves(this) };
    let top = *v.last().unwrap();
    v.push(top);
    crate::Ret::of(v.len() as i64 - 1)
}
/// `Canvas.restore()V`: the last save's translation back; IllegalStateException past the canvas's own, as Android's.
pub unsafe fn restore(this: i64) -> i64 {
    let v = unsafe { saves(this) };
    if v.len() <= 1 {
        return object::throw_named("java.lang.IllegalStateException", crate::jstring::from_str("Underflow in restore"));
    }
    v.pop();
    0
}
/// `Canvas.restoreToCount(I)V`, `getSaveCount()I`.
pub unsafe fn restore_to_count(this: i64, count: i64) -> i64 {
    let v = unsafe { saves(this) };
    if count < 1 {
        return object::throw_named("java.lang.IllegalArgumentException", 0);
    }
    v.truncate((count as usize).max(1));
    0
}
pub unsafe fn get_save_count(this: i64) -> crate::Ret {
    crate::Ret::of(unsafe { saves(this) }.len() as i64)
}
/// `Canvas.clipRect(IIII)Z`, `clipRect(FFFF)Z`, `clipRect(Landroid/graphics/Rect;)Z`: not kept yet (every later call draws whole: said here), true (the clip not empty) as Android answers for a non-empty one.
pub fn clip_rect(_this: i64, _l: i64, _t: i64, _r: i64, _b: i64) -> crate::Ret {
    crate::Ret::of(1)
}
pub fn clip_rect_f(_this: i64, _l: f64, _t: f64, _r: f64, _b: f64) -> crate::Ret {
    crate::Ret::of(1)
}
pub fn clip_rect_r(_this: i64, _rect: i64) -> crate::Ret {
    crate::Ret::of(1)
}

/// One recorded call, each colour already fluor's α + darkness; a bitmap by its pixels (alive while the record is: the record is replayed before any Java code runs again).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Fill { colour: u32 },
    Rect { cx: f32, cy: f32, w: f32, h: f32, colour: u32 },
    /// A stroked rect: its edges' band `stroke` wide, centred on them.
    Frame { l: f32, t: f32, r: f32, b: f32, stroke: f32, colour: u32 },
    Line { x0: f32, y0: f32, x1: f32, y1: f32, width: f32, cap: i64, colour: u32 },
    Circle { cx: f32, cy: f32, r: f32, colour: u32 },
    /// A stroked circle: the band `stroke` wide centred on radius `r`.
    Ring { cx: f32, cy: f32, r: f32, stroke: f32, colour: u32 },
    /// A bitmap's pixels with their top-left at (x, y).
    Bitmap { pixels: *const u64, bw: u32, bh: u32, x: i32, y: i32 },
    /// The bitmap's `src` box (left, top, right, bottom) stretched over `dst`, sampled bilinearly where `filter`, else by the nearest pixel.
    Scaled { pixels: *const u64, bw: u32, bh: u32, src: [i32; 4], dst: [i32; 4], filter: bool },
    /// Words in ferros's typeface: the text's place among the frame's texts (`TEXTS`), its baseline's start, its size in pixels, its width (for its box), its colour.
    Text { slot: u32, x: f32, y: f32, px: f32, width: f32, colour: u32 },
}

/// The words the frame's text ops draw, by slot (cleared with the record, `clear_texts`).
static mut TEXTS: Vec<alloc::string::String> = Vec::new();

/// The glyph engine, made at first use (its cache kept for the process).
static mut GLYPHS: Option<ferros_glyphs::Glyphs> = None;

/// The glyph engine.
pub fn glyphs() -> &'static mut ferros_glyphs::Glyphs {
    let g = unsafe { &mut *core::ptr::addr_of_mut!(GLYPHS) };
    g.get_or_insert_with(|| ferros_glyphs::Glyphs::new(ferros_glyphs::FONT).expect("ferros's typeface reads"))
}

/// The frame's texts let go (the host, as it clears the record).
pub fn clear_texts() {
    unsafe { (*core::ptr::addr_of_mut!(TEXTS)).clear() };
}

/// Words drawn on a canvas at (x, baseline y), `px` pixels high, in an Android colour.
///
/// # Safety
/// `canvas` is a Canvas.
pub unsafe fn draw_text_at(canvas: i64, text: &str, x: f32, y: f32, px: f32, argb: u32) {
    let texts = unsafe { &mut *core::ptr::addr_of_mut!(TEXTS) };
    let width = glyphs().width(text, px);
    texts.push(alloc::string::String::from(text));
    unsafe { draw(canvas, Op::Text { slot: (texts.len() - 1) as u32, x, y, px, width, colour: graphics::colour_of(i64::from(argb as i32)) }) };
}

/// An op's box in the plane's pixels (x0, y0, x1, y1): every pixel it can touch lies inside, its anti-aliased fringe included; a whole-canvas fill is the whole plane.
fn bounds(op: &Op) -> (f32, f32, f32, f32) {
    // One pixel past the shape's edge: fluor's coverage ramps over half a pixel each side of it, and a pixel is touched by its centre's distance.
    let fringe = 1.;
    match *op {
        Op::Fill { .. } => (f32::NEG_INFINITY, f32::NEG_INFINITY, f32::INFINITY, f32::INFINITY),
        Op::Rect { cx, cy, w, h, .. } => (cx - w * 0.5 - fringe, cy - h * 0.5 - fringe, cx + w * 0.5 + fringe, cy + h * 0.5 + fringe),
        Op::Frame { l, t, r, b, stroke, .. } => (l - stroke * 0.5 - fringe, t - stroke * 0.5 - fringe, r + stroke * 0.5 + fringe, b + stroke * 0.5 + fringe),
        Op::Line { x0, y0, x1, y1, width, cap, .. } => {
            let thick = if width == 0. { 1. } else { width };
            // A butt line's corners lie half the width off its ends, and a round cap's circles as far: each axis within half the width; a square cap's corners are half the width along and half across, √2 times that from the end.
            let r = if cap == SQUARE { thick * 0.5 * core::f32::consts::SQRT_2 } else { thick * 0.5 } + fringe;
            (x0.min(x1) - r, y0.min(y1) - r, x0.max(x1) + r, y0.max(y1) + r)
        }
        Op::Circle { cx, cy, r, .. } => (cx - r - fringe, cy - r - fringe, cx + r + fringe, cy + r + fringe),
        Op::Ring { cx, cy, r, stroke, .. } => {
            let o = r + stroke * 0.5 + fringe;
            (cx - o, cy - o, cx + o, cy + o)
        }
        Op::Bitmap { bw, bh, x, y, .. } => (x as f32, y as f32, (x + bw as i32) as f32, (y + bh as i32) as f32),
        Op::Scaled { dst, .. } => (dst[0] as f32, dst[1] as f32, dst[2] as f32, dst[3] as f32),
        // A line of text reaches the size above its baseline and half of it below (every glyph of the face within), a pixel of fringe each side.
        Op::Text { x, y, px, width, .. } => (x - fringe, y - px - fringe, x + width + fringe, y + px * 0.5 + fringe),
    }
}

/// The ops rendered into the box (`bx`, `by`, `bw` × `bh`) of a plane, into `pixels` (the box's `bw` × `bh`, every pixel replaced): the calls that touch the box, from the last to the first, each composed under the ones after it and cut to the box (the ops moved by the box's corner, fluor clipping to the box's plane), then, with `ground`, the window's ground (opaque black, the device theme's `ground`) under everything, so the box is opaque.
/// Every other call misses the box, so the box's pixels are what the whole record would leave there.
pub fn render_box(ops: &[Op], pixels: &mut [G2t16], bx: usize, by: usize, bw: usize, bh: usize, ground: bool) {
    pixels.fill(G2t16::EMPTY);
    let mut damage = Damage::new();
    let mut c = Plane::new(pixels, bw, bh, &mut damage);
    let (ox, oy) = (bx as f32, by as f32);
    let (ex, ey) = ((bx + bw) as f32, (by + bh) as f32);
    for op in ops.iter().rev() {
        let (x0, y0, x1, y1) = bounds(op);
        if x1 <= ox || y1 <= oy || x0 >= ex || y0 >= ey {
            continue;
        }
        match *op {
            Op::Fill { colour } => G2t16::under_chunk_const(c.pixels, G2t16::from_g2t8(colour)),
            Op::Rect { cx, cy, w, h, colour } => shape::draw_rect(&mut c, cx - ox, cy - oy, w, h, colour, None),
            Op::Frame { l, t, r, b, stroke, colour } => {
                // Four bands that meet without overlapping: the top and bottom the full outer width, the sides between them.
                let (l, t, r, b, s) = (l - ox, t - oy, r - ox, b - oy, stroke);
                let (ol, ot, or, ob) = (l - s * 0.5, t - s * 0.5, r + s * 0.5, b + s * 0.5);
                let (it, ib) = (t + s * 0.5, b - s * 0.5);
                shape::draw_rect(&mut c, (ol + or) * 0.5, (ot + it) * 0.5, or - ol, it - ot, colour, None);
                shape::draw_rect(&mut c, (ol + or) * 0.5, (ib + ob) * 0.5, or - ol, ob - ib, colour, None);
                shape::draw_rect(&mut c, l, (it + ib) * 0.5, s, ib - it, colour, None);
                shape::draw_rect(&mut c, r, (it + ib) * 0.5, s, ib - it, colour, None);
            }
            Op::Line { x0, y0, x1, y1, width, cap, colour } => {
                let (x0, y0, x1, y1) = (x0 - ox, y0 - oy, x1 - ox, y1 - oy);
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
            Op::Circle { cx, cy, r, colour } => shape::draw_circle(&mut c, cx - ox, cy - oy, r, colour, None),
            Op::Ring { cx, cy, r, stroke, colour } => shape::draw_ring_segments(&mut c, cx - ox, cy - oy, r, stroke, 0., &[colour], None),
            Op::Bitmap { pixels: src, bw: sw, bh: sh, x, y } => {
                // The bitmap's rows and columns inside the box (signed: a bitmap may start left of or above the plane).
                let (x0, x1) = ((x as i64).max(bx as i64), (x as i64 + sw as i64).min((bx + bw) as i64));
                let (y0, y1) = ((y as i64).max(by as i64), (y as i64 + sh as i64).min((by + bh) as i64));
                let src = unsafe { core::slice::from_raw_parts(src, sw as usize * sh as usize) };
                for row in y0..y1 {
                    let d = (row as usize - by) * bw + (x0 as usize - bx);
                    let s = (row - y as i64) as usize * sw as usize + (x0 - x as i64) as usize;
                    let n = (x1 - x0) as usize;
                    flatten_premult(&mut c.pixels[d..d + n], &src[s..s + n]);
                }
            }
            Op::Text { slot, x, y, px, colour, .. } => {
                // Each covered pixel inside the box: the colour at its α times the coverage, under what is already there (front to back).
                let text = unsafe { &*core::ptr::addr_of!(TEXTS) }.get(slot as usize).cloned().unwrap_or_default();
                let p = G2t16::from_g2t8(colour);
                let a = u64::from(p.alpha());
                let pixels = &mut *c.pixels;
                glyphs().cover(&text, x - ox, y - oy, px, (1., 0.), |gx, gy, cov| {
                    // WHY the bounds: the glyphs' pixels are wherever the app's coordinates put them; one outside the box is not this box's.
                    if gx >= 0 && gy >= 0 && (gx as usize) < bw && (gy as usize) < bh {
                        let at = gy as usize * bw + gx as usize;
                        let layer = p.with_alpha((a * u64::from(cov) / 0xFFFF) as u32);
                        pixels[at] = pixels[at].under(layer, BlendMode::Normal);
                    }
                });
            }
            Op::Scaled { pixels: src, bw: sw, bh: sh, src: sr, dst, filter } => {
                let src = unsafe { core::slice::from_raw_parts(src, sw as usize * sh as usize) };
                let (x0, x1) = ((dst[0] as i64).max(bx as i64), (dst[2] as i64).min((bx + bw) as i64));
                let (y0, y1) = ((dst[1] as i64).max(by as i64), (dst[3] as i64).min((by + bh) as i64));
                // Each plane pixel's centre mapped into the source box, in source pixels; its sample taken from the pixels nearest that point.
                let sx = (sr[2] - sr[0]) as f32 / (dst[2] - dst[0]) as f32;
                let sy = (sr[3] - sr[1]) as f32 / (dst[3] - dst[1]) as f32;
                for row in y0..y1 {
                    let v = sr[1] as f32 + (row as f32 + 0.5 - dst[1] as f32) * sy - 0.5;
                    for col in x0..x1 {
                        let u = sr[0] as f32 + (col as f32 + 0.5 - dst[0] as f32) * sx - 0.5;
                        let p = sample(src, sw as usize, sr, u, v, filter);
                        let at = (row as usize - by) * bw + (col as usize - bx);
                        c.pixels[at] = c.pixels[at].under_premult(p, BlendMode::Normal);
                    }
                }
            }
        }
    }
    if ground {
        G2t16::under_chunk_const(c.pixels, G2t16::from_g2t8(theme::dark(theme::fmt(theme::vsf(theme::from_gamma2(0))))));
    }
}

/// A bitmap's pixel at the point (u, v) in its pixels' centres, within the box `sr` (left, top, right, bottom): the nearest, or the four around it weighted by distance (bilinear, on the premultiplied fields, which is how a composite interpolates).
/// WHY the clamps: a point within half a pixel of the box's edge has neighbours past it, and the box's edge pixel stands in for them (Android's clamp-to-edge sampling); unclamped the read would leave the box, and past the bitmap's buffer at its border.
/// PROOF they are needed: the first and last rows and columns of every stretched draw map to points half a source pixel outside the box's pixel centres.
fn sample(src: &[u64], sw: usize, sr: [i32; 4], u: f32, v: f32, filter: bool) -> G2t16 {
    let (l, t, r, b) = (sr[0] as f32, sr[1] as f32, (sr[2] - 1) as f32, (sr[3] - 1) as f32);
    let (u, v) = (u.clamp(l, r), v.clamp(t, b));
    if !filter {
        return src[(v + 0.5) as usize * sw + (u + 0.5) as usize];
    }
    let (u0, v0) = (u as usize, v as usize);
    let (u1, v1) = (((u0 + 1) as f32).min(r) as usize, ((v0 + 1) as f32).min(b) as usize);
    let (fu, fv) = (u - u0 as f32, v - v0 as f32);
    let px = [src[v0 * sw + u0], src[v0 * sw + u1], src[v1 * sw + u0], src[v1 * sw + u1]];
    let w = [(1. - fu) * (1. - fv), fu * (1. - fv), (1. - fu) * fv, fu * fv];
    let field = |shift: u32| (0..4).map(|k| ((px[k] >> shift) & 0xFFFF) as f32 * w[k]).sum::<f32>() as u64;
    (field(48) << 48) | (field(32) << 32) | (field(16) << 16) | field(0)
}

/// `android.graphics.Canvas.<init>(Landroid/graphics/Bitmap;)V`: a canvas that draws into the bitmap; a null bitmap throws a NullPointerException.
///
/// # Safety
/// `this` is a new Canvas object; `bitmap` is null or a Bitmap object.
pub unsafe fn canvas_init_bitmap(this: i64, bitmap: i64) -> i64 {
    if bitmap == 0 {
        return object::throw(abi::NULL_POINTER);
    }
    unsafe {
        set_word(this, RECORD, 0);
        set_word(this, BITMAP, bitmap);
    }
    0
}

/// The bitmap a canvas draws into (a reference the collector traces), 0 for the view's canvas.
///
/// # Safety
/// `canvas` is a Canvas object.
pub unsafe fn target(canvas: i64) -> i64 {
    unsafe { word(canvas, BITMAP) }
}

/// One call drawn on a canvas: into its record (the view's), or at once into its bitmap, in front of what is there; a canvas with neither draws nothing.
///
/// # Safety
/// `canvas` is a Canvas object: the host's (its record set) or one made on a bitmap.
unsafe fn draw(canvas: i64, op: Op) {
    let (dx, dy) = unsafe { offset(canvas) };
    let op = if dx == 0. && dy == 0. { op } else { shifted(op, dx, dy) };
    let record = unsafe { word(canvas, RECORD) } as *mut Vec<Op>;
    if !record.is_null() {
        unsafe { (*record).push(op) };
        return;
    }
    let bitmap = unsafe { word(canvas, BITMAP) };
    if bitmap != 0 {
        unsafe { draw_into(bitmap, op) };
    }
}

/// `op` drawn into the bitmap at once: rendered alone into the box it touches, the bitmap's pixels there put under it, the box written back.
///
/// # Safety
/// `bitmap` is a Bitmap object.
unsafe fn draw_into(bitmap: i64, op: Op) {
    let (w, h, px) = unsafe { bitmap::pixels(bitmap) };
    let (x0, y0, x1, y1) = bounds(&op);
    // The op's box cut to the bitmap (a fill's is the whole bitmap): WHY, the op's coordinates are the app's floats, and a box outside the bitmap would index past its buffer; PROOF, an app stamps a dot wherever a finger is, and one at an edge reaches past it.
    let (l, t) = (libm::floorf(x0).max(0.) as usize, libm::floorf(y0).max(0.) as usize);
    let (r, b) = (libm::ceilf(x1).min(w as f32).max(0.) as usize, libm::ceilf(y1).min(h as f32).max(0.) as usize);
    if r <= l || b <= t {
        return;
    }
    let (bw, bh) = (r - l, b - t);
    let mut scratch = vec![G2t16::EMPTY; bw * bh];
    render_box(&[op], &mut scratch, l, t, bw, bh, false);
    for y in 0..bh {
        let row = (t + y) * w + l;
        let s = &mut scratch[y * bw..(y + 1) * bw];
        flatten_premult(s, &px[row..row + bw]);
        px[row..row + bw].copy_from_slice(s);
    }
}

/// A null paint throws a NullPointerException, as Android's draws do.
fn need_paint(paint: i64) -> Option<i64> {
    if paint == 0 { Some(object::throw(abi::NULL_POINTER)) } else { None }
}

/// `android.graphics.Canvas.drawColor(I)V`: the whole canvas in the colour.
///
/// # Safety
/// As `draw`.
pub unsafe fn draw_color(this: i64, colour: i64) -> i64 {
    unsafe { draw(this, Op::Fill { colour: graphics::colour_of(colour) }) };
    0
}

/// `android.graphics.Canvas.drawLine(FFFFLandroid/graphics/Paint;)V`.
///
/// # Safety
/// As `draw`; `paint` is null or a Paint object.
pub unsafe fn draw_line(this: i64, x0: f64, y0: f64, x1: f64, y1: f64, paint: i64) -> i64 {
    if let Some(t) = need_paint(paint) {
        return t;
    }
    let k = unsafe { graphics::ink(paint) };
    unsafe { draw(this, Op::Line { x0: x0 as f32, y0: y0 as f32, x1: x1 as f32, y1: y1 as f32, width: k.width, cap: k.cap, colour: k.colour }) };
    0
}

/// `android.graphics.Canvas.drawRect(FFFFLandroid/graphics/Paint;)V`: filled, or its edges' band where the paint strokes.
///
/// # Safety
/// As `draw_line`.
pub unsafe fn draw_rect(this: i64, left: f64, top: f64, right: f64, bottom: f64, paint: i64) -> i64 {
    if let Some(t) = need_paint(paint) {
        return t;
    }
    let k = unsafe { graphics::ink(paint) };
    // Skia sorts a rect's edges before it draws one, so a rect given right-to-left is the same rect.
    let (l, r) = ((left as f32).min(right as f32), (left as f32).max(right as f32));
    let (t, b) = ((top as f32).min(bottom as f32), (top as f32).max(bottom as f32));
    let stroke = if k.width == 0. { 1. } else { k.width };
    let op = match k.style {
        STROKE => Op::Frame { l, t, r, b, stroke, colour: k.colour },
        FILL_AND_STROKE => Op::Rect { cx: (l + r) * 0.5, cy: (t + b) * 0.5, w: r - l + k.width, h: b - t + k.width, colour: k.colour },
        _ => Op::Rect { cx: (l + r) * 0.5, cy: (t + b) * 0.5, w: r - l, h: b - t, colour: k.colour },
    };
    unsafe { draw(this, op) };
    0
}

/// `android.graphics.Canvas.drawCircle(FFFLandroid/graphics/Paint;)V`: filled, or a ring the stroke wide centred on the radius where the paint strokes.
///
/// # Safety
/// As `draw_line`.
pub unsafe fn draw_circle(this: i64, cx: f64, cy: f64, r: f64, paint: i64) -> i64 {
    if let Some(t) = need_paint(paint) {
        return t;
    }
    let k = unsafe { graphics::ink(paint) };
    let (cx, cy, r) = (cx as f32, cy as f32, r as f32);
    let op = match k.style {
        STROKE => Op::Ring { cx, cy, r, stroke: if k.width == 0. { 1. } else { k.width }, colour: k.colour },
        FILL_AND_STROKE => Op::Circle { cx, cy, r: r + k.width * 0.5, colour: k.colour },
        _ => Op::Circle { cx, cy, r, colour: k.colour },
    };
    unsafe { draw(this, op) };
    0
}

/// `android.graphics.Canvas.drawBitmap(Landroid/graphics/Bitmap;FFLandroid/graphics/Paint;)V`: the bitmap with its top-left at (left, top), each pixel at the nearest whole pixel (as Skia draws an unscaled bitmap); a null bitmap throws a NullPointerException, a null paint is the default.
///
/// # Safety
/// As `draw`; `bitmap` is null or a Bitmap object.
pub unsafe fn draw_bitmap(this: i64, bitmap: i64, left: f64, top: f64, _paint: i64) -> i64 {
    if bitmap == 0 {
        return object::throw(abi::NULL_POINTER);
    }
    let (bw, bh, px) = unsafe { bitmap::pixels(bitmap) };
    let (x, y) = (libm::floor(left + 0.5) as i32, libm::floor(top + 0.5) as i32);
    unsafe { draw(this, Op::Bitmap { pixels: px.as_ptr(), bw: bw as u32, bh: bh as u32, x, y }) };
    0
}

/// A Rect object's edges (left, top, right, bottom).
///
/// # Safety
/// `rect` is a Rect object.
unsafe fn edges(rect: i64) -> [i32; 4] {
    unsafe { [word(rect, 0) as i32, word(rect, 1) as i32, word(rect, 2) as i32, word(rect, 3) as i32] }
}

/// `android.graphics.Canvas.drawBitmap(Landroid/graphics/Bitmap;Landroid/graphics/Rect;Landroid/graphics/Rect;Landroid/graphics/Paint;)V`: the bitmap's `src` box (null for all of it) stretched over `dst`, filtered where the paint says so; a null bitmap or `dst` throws a NullPointerException.
/// WHY the cut of `src` to the bitmap: the box is the app's ints, and a box past the bitmap would be read past its buffer (Android draws only the part inside); an empty one, or an empty `dst`, draws nothing.
/// PROOF it is needed: Java code may pass any box, and a stretched draw reads every pixel of it.
///
/// # Safety
/// As `draw`; `bitmap` null or a Bitmap, `src` and `dst` null or Rect objects, `paint` null or a Paint.
pub unsafe fn draw_bitmap_scaled(this: i64, bitmap: i64, src: i64, dst: i64, paint: i64) -> i64 {
    if bitmap == 0 || dst == 0 {
        return object::throw(abi::NULL_POINTER);
    }
    let (bw, bh, px) = unsafe { bitmap::pixels(bitmap) };
    let whole = [0, 0, bw as i32, bh as i32];
    let s = if src == 0 { whole } else { unsafe { edges(src) } };
    let s = [s[0].max(0), s[1].max(0), s[2].min(bw as i32), s[3].min(bh as i32)];
    let d = unsafe { edges(dst) };
    if s[2] <= s[0] || s[3] <= s[1] || d[2] <= d[0] || d[3] <= d[1] {
        return 0;
    }
    let filter = paint != 0 && unsafe { graphics::ink(paint) }.filter;
    unsafe { draw(this, Op::Scaled { pixels: px.as_ptr(), bw: bw as u32, bh: bh as u32, src: s, dst: d, filter }) };
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphics::{BUTT, color_argb, color_rgb, colour_of};

    fn solid(c: u32) -> G2t16 {
        G2t16::EMPTY.under(G2t16::from_g2t8(c), BlendMode::Normal)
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
        render_box(&ops, &mut px, 0, 0, w, h, true);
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

    /// A box's pixels are the whole frame's there, whichever calls it leaves out.
    #[test]
    fn a_box_is_the_frame_cut_to_it() {
        let (w, h) = (96, 64);
        let bg = colour_of(color_rgb(8, 8, 8).value);
        let ink = colour_of(color_rgb(224, 232, 240).value);
        let red = colour_of(color_rgb(200, 0, 0).value);
        let img: Vec<u64> = (0..12 * 10).map(|k| solid(colour_of(color_argb(128 + k, 3 * k, 0, 200).value))).collect();
        let ops = [
            Op::Fill { colour: bg },
            Op::Line { x0: 8., y0: 16., x1: 40., y1: 20., width: 6., cap: ROUND, colour: ink },
            Op::Line { x0: 70., y0: 50., x1: 90., y1: 10., width: 3., cap: SQUARE, colour: ink },
            Op::Line { x0: 20., y0: 50., x1: 60., y1: 52., width: 0., cap: BUTT, colour: red },
            Op::Bitmap { pixels: img.as_ptr(), bw: 12, bh: 10, x: 50, y: 30 },
            Op::Scaled { pixels: img.as_ptr(), bw: 12, bh: 10, src: [0, 0, 12, 10], dst: [-5, 40, 30, 70], filter: true },
            Op::Circle { cx: 60., cy: 20., r: 7.5, colour: red },
            Op::Ring { cx: 30., cy: 40., r: 9., stroke: 3., colour: ink },
            Op::Frame { l: 4., t: 4., r: 92., b: 60., stroke: 4., colour: red },
            Op::Rect { cx: 40., cy: 16., w: 8., h: 8., colour: red },
        ];
        let mut whole = vec![0u64; w * h];
        render_box(&ops, &mut whole, 0, 0, w, h, true);
        for (bx, by, bw, bh) in [(0, 0, w, h), (30, 10, 20, 12), (2, 12, 10, 10), (64, 4, 32, 60), (18, 46, 46, 8), (0, 0, 2, 2), (48, 28, 16, 14)] {
            let mut part = vec![0u64; bw * bh];
            render_box(&ops, &mut part, bx, by, bw, bh, true);
            for y in 0..bh {
                assert_eq!(part[y * bw..(y + 1) * bw], whole[(by + y) * w + bx..(by + y) * w + bx + bw], "box ({bx}, {by}, {bw}, {bh}) row {y}");
            }
        }
    }

    #[test]
    fn a_canvas_records_its_calls() {
        let mut ops: Vec<Op> = Vec::new();
        let canvas = object::new(0);
        let p = object::new(0);
        unsafe {
            set_word(canvas, RECORD, &mut ops as *mut Vec<Op> as i64);
            graphics::paint_init(p);
            graphics::paint_set_stroke_width(p, 3.);
            assert_eq!(draw_color(canvas, color_rgb(8, 8, 8).value), 0);
            assert_eq!(draw_line(canvas, 1., 2., 3., 4., p), 0);
            assert_eq!(draw_rect(canvas, 30., 10., 20., 20., p), 0);
            graphics::paint_set_style(p, graphics::style_stroke().value);
            assert_eq!(draw_circle(canvas, 5., 6., 7., p), 0);
            assert_eq!(object::class_of(draw_line(canvas, 0., 0., 1., 1., 0)), abi::NULL_POINTER);
        }
        let black = colour_of(i64::from(0xFF00_0000_u32 as i32));
        assert_eq!(ops.len(), 4);
        assert_eq!(ops[1], Op::Line { x0: 1., y0: 2., x1: 3., y1: 4., width: 3., cap: BUTT, colour: black });
        assert_eq!(ops[2], Op::Rect { cx: 25., cy: 15., w: 10., h: 10., colour: black });
        assert_eq!(ops[3], Op::Ring { cx: 5., cy: 6., r: 7., stroke: 3., colour: black });
    }

    /// A bitmap's canvas draws each call at once, in front of what the bitmap holds: a translucent dot over an opaque one shows both, as painter's order does.
    #[test]
    fn a_bitmap_canvas_draws_in_front() {
        let b = bitmap::create_bitmap(16, 16, graphics::config_argb_8888().value).value;
        let canvas = object::new(0);
        let p = object::new(0);
        unsafe {
            canvas_init_bitmap(canvas, b);
            graphics::paint_init(p);
            graphics::paint_set_color(p, color_rgb(200, 0, 0).value);
            draw_circle(canvas, 8., 8., 6., p);
            let red = bitmap::pixels(b).2[8 * 16 + 8];
            assert_eq!(red, solid(colour_of(color_rgb(200, 0, 0).value)));
            graphics::paint_set_color(p, color_argb(128, 0, 0, 255).value);
            draw_circle(canvas, 8., 8., 3., p);
            let mixed = bitmap::pixels(b).2[8 * 16 + 8];
            // Opaque still, and neither the red nor the blue alone: the blue half in front of the red.
            assert_eq!(mixed.alpha(), G2t16::ONE);
            assert_ne!(mixed, red);
            assert_ne!(mixed, solid(colour_of(color_rgb(0, 0, 255).value)));
            // Outside both, still transparent.
            assert_eq!(bitmap::pixels(b).2[0], G2t16::EMPTY);
            // Drawn by the view's canvas, the bitmap is its pixels.
            let mut ops: Vec<Op> = Vec::new();
            let view = object::new(0);
            set_word(view, RECORD, &mut ops as *mut Vec<Op> as i64);
            draw_bitmap(view, b, 0., 0., 0);
            let mut px = vec![0u64; 16 * 16];
            render_box(&ops, &mut px, 0, 0, 16, 16, false);
            assert_eq!(px[8 * 16 + 8], mixed);
            assert_eq!(px[0], G2t16::EMPTY);
            bitmap::free(b);
        }
    }

    /// A stretched bitmap: nearest keeps each source pixel's value in blocks, the filtered one blends between neighbours, and the edges clamp.
    #[test]
    fn a_stretched_bitmap_samples_its_source() {
        let (a, b) = (solid(colour_of(color_rgb(0, 0, 0).value)), solid(colour_of(color_rgb(255, 255, 255).value)));
        let img = [a, b];
        let draw = |filter| {
            let ops = [Op::Scaled { pixels: img.as_ptr(), bw: 2, bh: 1, src: [0, 0, 2, 1], dst: [0, 0, 8, 2], filter }];
            let mut px = vec![0u64; 8 * 2];
            render_box(&ops, &mut px, 0, 0, 8, 2, false);
            px
        };
        let near = draw(false);
        assert_eq!(&near[..8], &[a, a, a, a, b, b, b, b]);
        let soft = draw(true);
        assert_eq!((soft[0], soft[7]), (a, b));
        assert!(soft[3] != a && soft[3] != b);
        assert_eq!(&soft[..8], &soft[8..]);
    }
}

/// A dead canvas's saved translations freed (the collector's finaliser).
///
/// # Safety
/// `canvas` is a dead Canvas.
pub unsafe fn free_saves(canvas: i64) {
    let p = unsafe { word(canvas, SAVES) } as *mut Vec<(f32, f32)>;
    if !p.is_null() {
        drop(unsafe { alloc::boxed::Box::from_raw(p) });
        unsafe { set_word(canvas, SAVES, 0) };
    }
}

/// The host's canvas back at its own translation before a frame's draw (a draw that threw may have left saves).
///
/// # Safety
/// `canvas` is a Canvas.
pub unsafe fn reset(canvas: i64) {
    unsafe { saves(canvas) }.truncate(1);
    *unsafe { saves(canvas) }.last_mut().unwrap() = (0., 0.);
}

/// A rect filled with an Android colour (`ColorDrawable`'s, a view's background colour), as `drawRect` with a filling paint.
///
/// # Safety
/// `canvas` is a Canvas.
pub unsafe fn fill_rect(canvas: i64, l: f64, t: f64, r: f64, b: f64, argb: u32) {
    let (l, r) = ((l as f32).min(r as f32), (l as f32).max(r as f32));
    let (t, b) = ((t as f32).min(b as f32), (t as f32).max(b as f32));
    unsafe { draw(canvas, Op::Rect { cx: (l + r) * 0.5, cy: (t + b) * 0.5, w: r - l, h: b - t, colour: graphics::colour_of(i64::from(argb as i32)) }) };
}
