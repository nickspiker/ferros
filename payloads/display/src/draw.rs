//! The scene's rasteriser, all integer (owner, 2026-10-22: "keep it integer"): damage rectangles, antialiased discs without a square root, icons sampled through a mip chain with bilinear filtering and their own alpha, and front-to-back compositing on premultiplied pixels.
//!
//! Pixels are 64-bit (the 16-bit canvas, owner, 2026-10-24): R, G, B in bits 0-15, 16-31, 32-47 and alpha in bits 48-63, colour premultiplied by it; the same layout as an app's surface. Since 2026-11-12 the channels are baked (bake.rs; COMPOSITOR.md "Baked"): the panel's own codes, the roll-off, its primaries and its gamma applied, in Q16 of its top. Composited front to back: what is drawn first is on top, and a pixel takes only what its alpha leaves room for. An empty pixel is 0 and shows black. Colours handed in (the theme's) are 8-bit VSF RGB gamma 2 codes G#RRGGBB, white at 255, baked here once a colour (`opaque`), and a draw covers its baked colour per pixel (`cover`).

/// A half-open pixel rectangle; empty when x0 >= x1 or y0 >= y1.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl Rect {
    pub const EMPTY: Rect = Rect { x0: i32::MAX, y0: i32::MAX, x1: i32::MIN, y1: i32::MIN };
    pub fn full(w: usize, h: usize) -> Rect {
        Rect { x0: 0, y0: 0, x1: w as i32, y1: h as i32 }
    }
    pub fn is_empty(&self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }
    pub fn union(self, o: Rect) -> Rect {
        if self.is_empty() {
            return o;
        }
        if o.is_empty() {
            return self;
        }
        Rect { x0: self.x0.min(o.x0), y0: self.y0.min(o.y0), x1: self.x1.max(o.x1), y1: self.y1.max(o.y1) }
    }
    pub fn intersect(self, o: Rect) -> Rect {
        let r = Rect { x0: self.x0.max(o.x0), y0: self.y0.max(o.y0), x1: self.x1.min(o.x1), y1: self.y1.min(o.y1) };
        if r.is_empty() { Rect::EMPTY } else { r }
    }
    pub fn clip(self, w: usize, h: usize) -> Rect {
        let r = Rect { x0: self.x0.max(0), y0: self.y0.max(0), x1: self.x1.min(w as i32), y1: self.y1.min(h as i32) };
        if r.is_empty() { Rect::EMPTY } else { r }
    }
    /// Widened to multiples of 4 horizontally (the publish skips empty pixels four at a time).
    pub fn align4(self, w: usize) -> Rect {
        if self.is_empty() {
            return self;
        }
        Rect { x0: self.x0 & !3, y0: self.y0, x1: ((self.x1 + 3) & !3).min(w as i32), y1: self.y1 }
    }
}

/// Empty the rectangle (transparent, 0).
/// The rectangle every primitive here draws inside: the whole surface, except while a box alone is redrawn (a puck's between frames) — then only that region is cleared and drawn, so what lies outside it is left exactly as the last full frame made it.
pub static mut CLIP: Rect = Rect { x0: 0, y0: 0, x1: i32::MAX, y1: i32::MAX };

/// The scene drawn by rows across the publish threads (main.rs `scene_split`, COMPOSITOR.md): while `BANDED`, each thread draws inside its own clip, told by its stack (the workers' stacks lie from `WORKER_STACKS.0`, `WORKER_STACKS.1` bytes each, `WORKER_STACKS.2` of them; any other thread is the render thread, the last clip).
pub static mut BANDED: bool = false;
pub static mut WORKER_STACKS: (usize, usize, usize) = (0, 1, 0);
pub static mut BAND_CLIP: [Rect; 8] = [Rect::EMPTY; 8];
/// The circles' thread's stack (sized.rs `worker`), its base and its bytes: a thread on it draws inside no clip but its buffer's own (`bounds`). No bytes until that thread is started.
pub static mut OWN_STACK: (usize, usize) = (0, 0);

/// This thread's place among the publish threads: a worker by its stack, else the render thread (the one past the workers).
#[inline(always)]
pub fn thread_slot() -> usize {
    let sp = ferros_sys::stack_pointer();
    let (base, size, n) = unsafe { WORKER_STACKS };
    let i = sp.wrapping_sub(base) / size;
    // WHY the test: a thread outside the workers' stacks lands past the last of them; it is the render thread.
    if i < n { i } else { n }
}

/// `CLIP` on this surface: (x0, y0, x1, y1), half-open; while the scene is drawn by rows, this thread's own band of it.
#[inline(always)]
pub fn bounds(width: usize, height: usize) -> (i64, i64, i64, i64) {
    let sp = ferros_sys::stack_pointer();
    let (base, size) = unsafe { OWN_STACK };
    // WHY the test: the circles' thread draws a circle's own buffer, whole, while the render thread's clip and the workers' bands are whatever the scene under way set them to; they are not its.
    let c = if sp.wrapping_sub(base) < size { Rect { x0: 0, y0: 0, x1: i32::MAX, y1: i32::MAX } } else { unsafe { if BANDED { BAND_CLIP[thread_slot()] } else { CLIP } } }.clip(width, height);
    (c.x0 as i64, c.y0 as i64, c.x1 as i64, c.y1 as i64)
}

/// A canvas pixel: R, G, B, A, 16 bits each (module doc).
pub type Px = u64;
const ALPHA: u64 = 0xFFFF << 48;

/// G#RRGGBB (8-bit VSF RGB gamma 2 codes, the theme's and the ops') as an opaque pixel, baked (bake.rs): once per colour, so a draw takes its colour here once and covers it per pixel (`cover`).
#[inline(always)]
pub fn opaque(colour: u32) -> Px {
    ALPHA | crate::bake::now().rgb8(colour)
}

/// G#RRGGBB as an opaque pixel of working values, not baked (VSF RGB at gamma 2, white at Q14: the code over 255 of 2^14, rounded): for a frame that goes out thru the bake a row at a time, as the screenshot's offer does (main.rs `degauss_rows`, `notice_draw`).
#[inline(always)]
pub fn working(colour: u32) -> Px {
    let ch = |sh: u32| ((((colour >> sh & 0xFF) as u64) << 14) + 127) / 255;
    ALPHA | ch(16) | ch(8) << 16 | ch(0) << 32
}

pub fn clear(px: &mut [Px], width: usize, r: Rect) {
    if r.is_empty() {
        return;
    }
    for y in r.y0..r.y1 {
        let row = y as usize * width;
        px[row + r.x0 as usize..row + r.x1 as usize].fill(0);
    }
}

/// `src` (premultiplied) under `dst` (premultiplied): dst keeps what it has and takes src in the room its alpha leaves, fluor's kernel at 16 bits: each lane d + (s · (65536 − α_d) >> 16), floored, a plain add (gpu_deck.rs `under` has the proof and why 65535 is a marker and not one whole; until 2026-12-14 a rounded divide by 65535 and a hold).
/// The two early returns are the walk's ends and change no value: the sum gives the same pixels.
#[inline(always)]
pub fn under(dst: Px, src: Px) -> Px {
    let da = dst >> 48;
    if da == 0xFFFF {
        return dst;
    }
    if dst == 0 {
        return src;
    }
    let room = 0x1_0000 - da;
    let mix = |sh: u32| -> u64 {
        let d = dst >> sh & 0xFFFF;
        let s = src >> sh & 0xFFFF;
        (d + (s * room >> 16)) << sh
    };
    mix(48) | mix(32) | mix(16) | mix(0)
}

/// A 16-bit field's code as a count of 65536ths: the field's 65535 is the marker for one whole, 65536, and every other code is itself.
#[inline(always)]
pub fn whole(code: u32) -> u32 {
    code + ((code + 1) >> 16)
}

/// A count of 65536ths (at most one whole) as a 16-bit field's code: one whole is the marker 65535, every other count itself.
#[inline(always)]
pub fn field(count: u32) -> u32 {
    count - (count >> 16)
}

/// Two fields' product as a field (a coverage at an opacity): each as its count of 65536ths, the product floored by the shift.
#[inline(always)]
pub fn both(a: u32, b: u32) -> u32 {
    field((whole(a) as u64 * whole(b) as u64 >> 16) as u32)
}

/// An 8-bit field's code (255 the marker for one whole) as a 16-bit field's: 255 is 65535, every other code its 256ths.
#[inline(always)]
pub fn field8(code: u32) -> u32 {
    (code << 8) + ((code + 1) >> 8) * 0xFF
}

/// An opaque pixel (`opaque`) at 16-bit coverage `cov` (a field, 65535 the marker for whole: the glyph engine's), premultiplied: each channel by the coverage's count of 65536ths, floored by the shift, and α the coverage.
/// A lane never passes α, which `under` rests on: below the marker floor(lane · cov / 65536) is under cov, and at the marker the lane is itself beside α = 65535.
/// Until 2026-12-14 a divide by 65535 to the nearest (owner: "256 is fully opaque ... there's a reason 255 isn't quite opaque"; "convert cover and opaque").
/// Blending after the bake, in the panel's codes (owner, 2026-11-12, on edges and glows mixed after the roll-off: "meh. doubt anyone will notice").
#[inline(always)]
pub fn cover(solid: Px, cov: u32) -> Px {
    let w = whole(cov) as u64;
    let m = |sh: u32| ((solid >> sh & 0xFFFF) * w >> 16) << sh;
    (cov as u64) << 48 | m(0) | m(16) | m(32)
}

/// `cover` at an 8-bit coverage (a field, 255 the marker for whole).
#[inline(always)]
pub fn cover8(solid: Px, cov: u32) -> Px {
    cover(solid, field8(cov))
}

/// The rows a disc covers, with each row's horizontal reach found without a square root: the reach only shrinks moving away from the centre row, so it is walked down a pixel at a time as the rows go (O(r) for the whole disc). Calls `row(y, x_outer_lo, x_outer_hi, x_inner_lo, x_inner_hi)` with the outer span (every pixel the edge may touch) and the inner span (pixels wholly inside), both inclusive, unclipped.
fn spans(cx: i64, cy: i64, r: i64, mut row: impl FnMut(i64, i64, i64, i64, i64)) {
    // All in Q8 pixels; a pixel's centre is (x·256 + 128).
    let (ro, ri) = (r + 256, (r - 256).max(0));
    let (ro2, ri2) = (ro * ro, ri * ri);
    let ytop = (cy - ro) >> 8;
    let ybot = (cy + ro) >> 8;
    let ymid = cy >> 8;
    // Walk up from the middle row, then down from it, each side with its own shrinking reach.
    for dir in [-1i64, 1] {
        let (mut ho, mut hi) = ((ro >> 8) + 2, (ri >> 8) + 2);
        let mut y = if dir < 0 { ymid } else { ymid + 1 };
        while (dir < 0 && y >= ytop) || (dir > 0 && y <= ybot) {
            let dy = (y << 8) + 128 - cy;
            let dy2 = dy * dy;
            if dy2 > ro2 {
                break;
            }
            // Shrink the outer reach until the pixel past it is outside the outer radius; the same for the inner.
            let fits = |h: i64, r2: i64| {
                let dx = (h << 8).max(0);
                dx * dx + dy2 <= r2
            };
            while ho > 0 && !fits(ho - 1, ro2) {
                ho -= 1;
            }
            while hi > 0 && !fits(hi, ri2) {
                hi -= 1;
            }
            let c = cx >> 8;
            let inner = dy2 <= ri2;
            row(y, c - ho - 1, c + ho + 1, if inner { c - hi + 1 } else { 1 }, if inner { c + hi - 1 } else { 0 });
            y += dir;
        }
    }
}

/// A disc of `colour` (opaque G#RRGGBB) centred at (cx, cy) with radius r, all in Q8 pixels, drawn under what is there, antialiased: an edge pixel's coverage is ½ − (d² − r²)/(2r), the first-order distance from the edge, with one reciprocal per disc and no division or root per pixel. Returns the rectangle it touched.
pub fn disc(px: &mut [Px], width: usize, height: usize, cx: i64, cy: i64, r: i64, colour: u32) -> Rect {
    if r < 128 {
        return Rect::EMPTY;
    }
    let (bx0, by0, bx1, by1) = bounds(width, height);
    let r2 = r * r;
    // 255 / (2r · 256) in Q24, so cov = 128 − ((d² − r²) · k >> 24).
    let k = ((255i64 << 24) / (2 * r)) >> 8;
    let solid = opaque(colour);
    spans(cx, cy, r, |y, xo0, xo1, xi0, xi1| {
        if y < by0 || y >= by1 {
            return;
        }
        let rowb = y as usize * width;
        let dy = (y << 8) + 128 - cy;
        let dy2 = dy * dy;
        for x in xo0.max(bx0)..=xo1.min(bx1 - 1) {
            let p = &mut px[rowb + x as usize];
            if *p >> 48 == 0xFFFF {
                continue;
            }
            if x >= xi0 && x <= xi1 {
                *p = if *p == 0 { solid } else { under(*p, solid) };
                continue;
            }
            let dx = (x << 8) + 128 - cx;
            let cov = 128 - ((dx * dx + dy2 - r2) * k >> 24);
            if cov <= 0 {
                continue;
            }
            *p = under(*p, cover8(solid, cov.min(255) as u32));
        }
    });
    Rect { x0: ((cx - r) >> 8) as i32 - 2, y0: ((cy - r) >> 8) as i32 - 2, x1: ((cx + r) >> 8) as i32 + 3, y1: ((cy + r) >> 8) as i32 + 3 }.clip(width, height)
}

/// A capsule of `colour` (opaque G#RRGGBB): every point within r of the segment from (ax, ay) to (bx, by), all in Q8 pixels, drawn under what is there and antialiased as `disc` is, by the first-order distance from the edge (½ − (d² − r²)/2r, no root). Its boundary is two half circles and the straight sides tangent to them, C¹ where they meet. The slider's track and the checkbox's tick (display ops 48 and 50).
pub fn capsule(px: &mut [Px], width: usize, height: usize, ax: i64, ay: i64, bx: i64, by: i64, r: i64, colour: u32) {
    if r < 128 {
        return;
    }
    let (bx0, by0, bx1, by1) = bounds(width, height);
    // In pixels from here, the segment's start the origin.
    let q = 1.0 / 256.0;
    let (dx, dy, rf) = ((bx - ax) as f32 * q, (by - ay) as f32 * q, r as f32 * q);
    let len2 = dx * dx + dy * dy;
    let (r2, inv2r) = (rf * rf, 0.5 / rf);
    // A pixel wholly inside: its centre half a pixel or more inside the edge.
    let ri2 = if rf > 0.5 { (rf - 0.5) * (rf - 0.5) } else { -1.0 };
    let solid = opaque(colour);
    let (lo_x, hi_x, lo_y, hi_y) = (ax.min(bx) - r, ax.max(bx) + r, ay.min(by) - r, ay.max(by) + r);
    // WHY the bounds: the capsule is placed by the page and may run past the screen or the redraw's clip; outside them the index is another row or past the buffer.
    for y in ((lo_y >> 8) - 1).max(by0)..=((hi_y >> 8) + 1).min(by1 - 1) {
        let rowb = y as usize * width;
        let qy = ((y << 8) + 128 - ay) as f32 * q;
        for x in ((lo_x >> 8) - 1).max(bx0)..=((hi_x >> 8) + 1).min(bx1 - 1) {
            let p = &mut px[rowb + x as usize];
            if *p >> 48 == 0xFFFF {
                continue;
            }
            let qx = ((x << 8) + 128 - ax) as f32 * q;
            // The distance² to the segment: to its start before it, to its end past it, else across it (the capsule is the points within r of the segment, so the cases are its shape, not a guard).
            let s = qx * dx + qy * dy;
            let d2 = if s <= 0.0 {
                qx * qx + qy * qy
            } else if s >= len2 {
                (qx - dx) * (qx - dx) + (qy - dy) * (qy - dy)
            } else {
                let c = qx * dy - qy * dx;
                c * c / len2
            };
            if d2 <= ri2 {
                *p = if *p == 0 { solid } else { under(*p, solid) };
                continue;
            }
            let cov = 0.5 - (d2 - r2) * inv2r;
            if cov <= 0.0 {
                continue;
            }
            // A pixel is never more than covered: the cast to a byte's range is the coverage's own limit.
            *p = under(*p, cover(solid, (cov * 65536.) as u16 as u32));
        }
    }
}

/// A ring of `colour` (opaque G#RRGGBB) centred at (cx, cy), radius r, its stroke `w` wide centred on the radius (all Q8 pixels), drawn under what is there: a pixel's coverage by the band, w/2 + ½ − |e| for its centre's distance e from the radius, first order (e = (d² − r²)/2r, no root). The radio button's ring (display op 49); at one pixel wide it weighs as the app circle's hairline.
pub fn ring(px: &mut [Px], width: usize, height: usize, cx: i64, cy: i64, r: i64, w: i64, colour: u32) {
    if r < 256 || w < 16 {
        return;
    }
    let (bx0, by0, bx1, by1) = bounds(width, height);
    let q = 1.0 / 256.0;
    let (rf, hw) = (r as f32 * q, w as f32 * q * 0.5);
    let (r2, inv2r) = (rf * rf, 0.5 / rf);
    let solid = opaque(colour);
    let reach = r + w / 2 + 256;
    // WHY the bounds: the ring is placed by the page and may run past the screen or the redraw's clip; outside them the index is another row or past the buffer.
    for y in (((cy - reach) >> 8) - 1).max(by0)..=(((cy + reach) >> 8) + 1).min(by1 - 1) {
        let rowb = y as usize * width;
        let qy = ((y << 8) + 128 - cy) as f32 * q;
        for x in (((cx - reach) >> 8) - 1).max(bx0)..=(((cx + reach) >> 8) + 1).min(bx1 - 1) {
            let p = &mut px[rowb + x as usize];
            if *p >> 48 == 0xFFFF {
                continue;
            }
            let qx = ((x << 8) + 128 - cx) as f32 * q;
            let e = (qx * qx + qy * qy - r2) * inv2r;
            // The band's coverage of the pixel by the distance's size either side of the radius (its definition, not a guard).
            let cov = hw + 0.5 - if e < 0.0 { -e } else { e };
            if cov <= 0.0 {
                continue;
            }
            // A pixel is never more than covered: the cast to a byte's range is the coverage's own limit.
            *p = under(*p, cover(solid, (cov * 65536.) as u16 as u32));
        }
    }
}


/// A glow around a disc of radius r centred at (cx, cy) (Q8 pixels): emitted light added behind whatever is already there (alpha stays as it is, so drawn after the circles it lands only where they leave room), falling off as 1/(distance from the edge) — `peak` one pixel out, half that two out, a quarter four out: a step down for every doubling of the distance (owner, 2026-10-23: "imgpx-FF0000-770000-330000"). No root anywhere, as in `disc`: with q = d² − r² = e·(2r + e) for an edge distance e, the brightness is peak · 2r · s / q — exactly peak·s/e near the edge, and a little faster far out, which bounds the reach. `scale_q8` is s, the distance at which the glow is still at peak, in Q8 pixels (256 = one pixel); `floor` the brightness (0-255) below which it stops. Gamma-space values, as the canvas holds them. Returns the rectangle it touched.
/// log2 of q > 0 in Q16 octaves, without a divide or a table (Mitchell): the top bit's place is the integer part, the bits under it the fraction, plus m·(1 − m)·0.3466 (one multiply), which takes the straight-line fraction's kinks at each octave down to under a hundredth of an octave.
#[inline(always)]
fn log2_q16(q: u64) -> i64 {
    let lz = q.leading_zeros();
    let m = ((q << lz) << 1 >> 48) as i64;
    (((63 - lz) as i64) << 16) + m + ((m * (65536 - m) >> 16) * 89 >> 8)
}

/// The glow, falling off in log distance (owner, 2026-10-24: no divide, no table): down by the same step every octave of q = d² − r² (the squared distance past the edge), from full `peak` to exactly zero over 2^`oct_log2` octaves — no floor, no tail cut — and reaching 1/`frac` of the radius past the edge, whatever the size (owner: smaller circle, thinner glow; the glow is part of the circle's shape at every zoom). At d = r(1 + 1/frac), q = r²·(2·frac + 1)/frac², which fixes where it ends; full light holds to that over 2^(2^oct_log2). A layer of the glow's colour at α = its intensity, put under what is there (`under`, gamma-2 values), so a circle's opaque interior takes nothing and needs no test (the linear-light try looked worse, 2026-10-24).
/// `dark` (Q16, 0 none) is a kist state's multiply (ferros_glow, display op 57; owner, 2026-11-11: "add the multiply for the negative channel"): a second layer in the same pixel, behind the glow's light, black at α = `dark` times the same profile (1 at the rim, nothing at the reach), so what goes under it later (the wallpaper, another circle's glow) is darkened by that share and the glow's own light is not. A neutral filter: the canvas has one α a pixel (main.rs `state_glow`).
pub fn glow_log(px: &mut [Px], width: usize, height: usize, cx: i64, cy: i64, r: i64, colour: u32, peak: u32, frac: i64, oct_log2: u32, dark: u32) -> Rect {
    if r < 128 || (peak == 0 && dark == 0) {
        return Rect::EMPTY;
    }
    let dark = dark as i64;
    let (bx0, by0, bx1, by1) = bounds(width, height);
    let r2 = r * r;
    // Zero at q_max (1/frac of the radius past the edge), full light to q_max over 2^octaves.
    let q_max = r2 * (2 * frac + 1) / (frac * frac);
    let q0 = (q_max >> (1 << oct_log2)).max(1);
    let l0 = log2_q16(q0 as u64);
    let span = 1i64 << (16 + oct_log2);
    let reach = r + r / frac + 256;
    // The peak as a count of 256ths: its field's 255 is the marker for one whole.
    let peak = (peak + ((peak + 1) >> 8)) as i64;
    let solid = opaque(colour);
    spans(cx, cy, reach, |y, xo0, xo1, _, _| {
        if y < by0 || y >= by1 {
            return;
        }
        let rowb = y as usize * width;
        let dy = (y << 8) + 128 - cy;
        let dy2 = dy * dy;
        let (x0, x1) = (xo0.max(bx0), xo1.min(bx1 - 1));
        let mut put = |x: i64| -> bool {
            let dx = (x << 8) + 128 - cx;
            let q = dx * dx + dy2 - r2;
            if q <= 0 {
                return false;
            }
            let t = (log2_q16(q as u64) - l0).clamp(0, span);
            // The intensity in 2⁻⁸ steps of `peak`'s (16 bits, as the canvas): whole steps of 1/255 banded the glows' long gradients.
            let i = (peak << 8) * (span - t) >> (16 + oct_log2);
            // The glow is a layer of its own colour at α = its intensity (i in 65536ths, at most one whole, which `field` hands on as the marker), under what is there (owner, 2026-11-07, option 3): over black the light is what the additive glow gave, overlapping glows stack as 1 − (1 − a)(1 − b) and never pass white, and the pixel carries the glow's opacity, so whatever goes under it later (a wallpaper) shows in exactly the room it leaves.
            let p = &mut px[rowb + x as usize];
            *p = under(*p, cover(solid, field(i as u32)));
            // The multiply behind the light, on the same profile: black at α = dark · (span − t) / span, Q16 (the product at most 2³² · 2^oct_log2 before the shift).
            *p = under(*p, (((dark * (span - t)) >> (16 + oct_log2)) as u64) << 48);
            true
        };
        let mut left_stop = x1 + 1;
        let mut x = x0;
        while x <= x1 {
            if !put(x) {
                left_stop = x;
                break;
            }
            x += 1;
        }
        let mut x = x1;
        while x > left_stop {
            if !put(x) {
                break;
            }
            x -= 1;
        }
    });
    Rect { x0: ((cx - reach) >> 8) as i32 - 1, y0: ((cy - reach) >> 8) as i32 - 1, x1: ((cx + reach) >> 8) as i32 + 2, y1: ((cy + reach) >> 8) as i32 + 2 }.clip(width, height)
}

pub fn glow(px: &mut [Px], width: usize, height: usize, cx: i64, cy: i64, r: i64, colour: u32, peak: u32, scale_q8: i64, floor: u32) -> Rect {
    if r < 128 || peak == 0 {
        return Rect::EMPTY;
    }
    let (bx0, by0, bx1, by1) = bounds(width, height);
    let r2 = r * r;
    // The peak as a count of 256ths: its field's 255 is the marker for one whole.
    let peak = (peak + ((peak + 1) >> 8)) as i64;
    let num = peak * 2 * r * scale_q8;
    // The farthest q that is still at or above the floor, and a radius that surely contains it: q ≥ 2r·e, so e ≤ q / 2r.
    let q_max = num / floor.max(1) as i64;
    let reach = r + q_max / (2 * r) + 256;
    let solid = opaque(colour);
    spans(cx, cy, reach, |y, xo0, xo1, _, _| {
        if y < by0 || y >= by1 {
            return;
        }
        let rowb = y as usize * width;
        let dy = (y << 8) + 128 - cy;
        let dy2 = dy * dy;
        let (x0, x1) = (xo0.max(bx0), xo1.min(bx1 - 1));
        // One pixel of glow; false once the walk has reached the circle (q ≤ 0), where it stops.
        let mut put = |x: i64| -> bool {
            let dx = (x << 8) + 128 - cx;
            let q = dx * dx + dy2 - r2;
            if q <= 0 {
                return false;
            }
            if q > q_max {
                return true;
            }
            let p = &mut px[rowb + x as usize];
            // The intensity in 2⁻⁸ steps of `peak`'s (16 bits, as the canvas): whole steps of 1/255 banded the glows' long gradients. The `min` is the falloff's own peak: 1/distance grows without bound toward the edge and the glow holds its peak there.
            let i = ((num << 8) / q).min(peak << 8);
            // A layer of its own colour at α = its intensity, under what is there, as in `glow_log` (owner, 2026-11-07, option 3).
            *p = under(*p, cover(solid, field(i as u32)));
            true
        };
        // From each end of the row inward to the circle's edge: the interior is never visited (zoomed in, it is most of the screen, and visiting it pixel by pixel was the lag, 2026-10-23).
        let mut left_stop = x1 + 1;
        let mut x = x0;
        while x <= x1 {
            if !put(x) {
                left_stop = x;
                break;
            }
            x += 1;
        }
        let mut x = x1;
        while x > left_stop {
            if !put(x) {
                break;
            }
            x -= 1;
        }
    });
    Rect { x0: ((cx - reach) >> 8) as i32 - 1, y0: ((cy - reach) >> 8) as i32 - 1, x1: ((cx + reach) >> 8) as i32 + 2, y1: ((cy + reach) >> 8) as i32 + 2 }.clip(width, height)
}

/// One icon's mip chain: level 0 is the bundle's size, each next one half that, averaged 2×2, down to 4×4. Texels are canvas pixels (`Px`: 16 bits a channel, premultiplied) with a transparent border of two texels around every level so the sampler never tests bounds: `rgba` in the icon's colours, `grey` in its photopic grey (the map at rest). Sixteen bits all the way down (owner, 2026-10-24: an 8-bit image averaged down gains precision — 256×256 to 8×8 averages 1024 samples a texel): level 0 is the bundle's 8-bit codes widened, and every 2×2 average keeps its fraction instead of rounding back to 8 bits.
/// Baked (bake.rs): level 0 is each texel's straight colour baked, then premultiplied by its α, and the levels below average those; a brightness change bakes the chain again in place from the bundle (`fill`).
#[derive(Clone, Copy)]
pub struct Mips {
    pub size: usize,
    pub levels: usize,
    /// Level l starts at `offset[l]` texels; its rows are `size >> l` + 4 texels long (the border).
    pub offset: [usize; 8],
    rgba: *mut Px,
    total: usize,
}

const PAD: usize = 2;

impl Mips {
    /// The chain in the icon's colours.
    pub fn rgba(&self) -> &[Px] {
        // SAFETY: `build` allocated `total` texels for the process; `fill` writes them only on the render thread between frames, when nothing samples them.
        unsafe { core::slice::from_raw_parts(self.rgba, self.total) }
    }

    /// From the icon's straight-alpha RGBA, at its own size.
    /// `decode`: each code's 16-bit working value (gamma2tanh codes to working values, white at Q14, highlights above it kept), baked here.
    pub fn build(rgba_in: &[u8], size: usize, decode: &[u16; 256]) -> Mips {
        let rgba = alloc::vec![0u64; Mips::texels(size)].leak().as_mut_ptr();
        // SAFETY: the run just made holds `texels(size)` texels and lives for the process.
        unsafe { Mips::build_at(rgba, rgba_in, size, decode) }
    }

    /// The texels a chain of an icon `size` across holds, borders included.
    pub fn texels(size: usize) -> usize {
        let (mut total, mut levels, mut s) = (0, 0, size);
        while s >= 4 && levels < 8 {
            total += (s + 2 * PAD) * (s + 2 * PAD);
            levels += 1;
            s /= 2;
        }
        total
    }

    /// `build` into memory the caller holds.
    /// SAFETY: `rgba` is the start of `texels(size)` texels, zeroed (the borders are never written), aligned for `Px`, held for the process and by this chain alone.
    pub unsafe fn build_at(rgba: *mut Px, rgba_in: &[u8], size: usize, decode: &[u16; 256]) -> Mips {
        let mut total = 0;
        let mut offset = [0usize; 8];
        let mut levels = 0;
        let mut s = size;
        while s >= 4 && levels < 8 {
            offset[levels] = total;
            total += (s + 2 * PAD) * (s + 2 * PAD);
            levels += 1;
            s /= 2;
        }
        let m = Mips { size, levels, offset, rgba, total };
        m.fill(rgba_in, decode);
        m
    }

    /// The chain made (again) from the icon's texels with the bake in use: level 0 a row at a time, each texel's straight working value baked (`Bake::working_row`) and then premultiplied by its α, and every level below from it.
    /// The photopic grey chain is gone (2026-11-20): nothing has drawn it since a circle stays in its own colours (2026-11-08), and it was half of every chain.
    pub fn fill(&self, rgba_in: &[u8], decode: &[u16; 256]) {
        let (size, levels, offset) = (self.size, self.levels, self.offset);
        // SAFETY: as `rgba`; nothing else holds this slice while the chain is made.
        let rgba = unsafe { core::slice::from_raw_parts_mut(self.rgba, self.total) };
        let dec = |c: u8| decode[c as usize] as u64;
        let at = |l: usize, x: usize, y: usize| offset[l] + (y + PAD) * ((size >> l) + 2 * PAD) + x + PAD;
        let bake = crate::bake::now();
        let mut row = alloc::vec![0u64; size];
        for y in 0..size {
            for x in 0..size {
                let i = y * size + x;
                row[x] = dec(rgba_in[i * 4]) | dec(rgba_in[i * 4 + 1]) << 16 | dec(rgba_in[i * 4 + 2]) << 32;
            }
            bake.working_row(&mut row);
            for x in 0..size {
                let a = rgba_in[(y * size + x) * 4 + 3] as u64;
                // Premultiplied in 16 bits: the baked code times alpha.
                let pm = |p: u64, sh: u32| ((p >> sh & 0xFFFF) * a + 127) / 255 << sh;
                let c = row[x];
                rgba[at(0, x, y)] = (a * 257) << 48 | pm(c, 0) | pm(c, 16) | pm(c, 32);
            }
        }
        let mut s = size;
        for l in 1..levels {
            let n = s / 2;
            for y in 0..n {
                for x in 0..n {
                    let mut acc = [0u64; 4];
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        let t = rgba[at(l - 1, 2 * x + dx, 2 * y + dy)];
                        for c in 0..4 {
                            acc[c] += t >> (16 * c) & 0xFFFF;
                        }
                    }
                    rgba[at(l, x, y)] = (0..4).fold(0u64, |w, c| w | ((acc[c] + 2) / 4) << (16 * c));
                }
            }
            s = n;
        }
    }
}

/// Bilinear between four texels, two channels per multiply (R and B, then G and A, each pair riding one word's two 32-bit halves); `fu`, `fv` in 256ths.
#[inline(always)]
fn bilerp(p00: Px, p10: Px, p01: Px, p11: Px, fu: u32, fv: u32) -> Px {
    let (fu, fv) = (fu as u64, fv as u64);
    let (w00, w10, w01, w11) = ((256 - fu) * (256 - fv) >> 8, fu * (256 - fv) >> 8, (256 - fu) * fv >> 8, fu * fv >> 8);
    const M: u64 = 0x0000_FFFF_0000_FFFF;
    let rb = (p00 & M) * w00 + (p10 & M) * w10 + (p01 & M) * w01 + (p11 & M) * w11;
    let ga = (p00 >> 16 & M) * w00 + (p10 >> 16 & M) * w10 + (p01 >> 16 & M) * w01 + (p11 >> 16 & M) * w11;
    (rb >> 8 & M) | (ga >> 8 & M) << 16
}

/// One mip level as `icon` samples it: its texels, row stride, the inverse turn's four steps (texels per screen pixel, Q16), the centre's texel coordinate, and the end of the range its bilinear taps stay inside.
struct Level<'a> {
    tex: &'a [Px],
    stride: usize,
    du_dx: i64,
    dv_dx: i64,
    du_dy: i64,
    dv_dy: i64,
    half: i64,
    hi: i64,
}

impl<'a> Level<'a> {
    /// Level `l` of `m` for a disc of radius `r` (Q8) turned by (c, s): the art sampled as if its circle were larger than the one drawn, by 2 px or 2 texels of this level if that is more, so the drawn edge always lands on fully opaque art: the icon's own antialiased rim never reaches the screen, and the edge's antialiasing is the disc's coverage alone (owner, 2026-10-23: "come in at least 2 px before you start drawing, so there's a trim").
    fn new(m: &'a Mips, l: usize, r: i64, c: i64, s: i64) -> Level<'a> {
        let size = (m.size >> l) as i64;
        let stride = size as usize + 2 * PAD;
        let texel = (2 * r) / size.max(1);
        let r_art = r + (2 * 256i64).max(2 * texel);
        let k = (size << 24) / (2 * r_art);
        Level {
            tex: &m.rgba()[m.offset[l]..m.offset[l] + stride * stride],
            stride,
            du_dx: c * k >> 14,
            dv_dx: -s * k >> 14,
            du_dy: s * k >> 14,
            dv_dy: c * k >> 14,
            // Texel space with the border: centre at size/2 + PAD, bilinear taps at −½.
            half: ((size << 16) >> 1) + ((PAD as i64) << 16) - (1 << 15),
            hi: (size + 2 * PAD as i64 - 1) << 16,
        }
    }

    /// The texel coordinate (Q16) of the pixel offset (ox, oy) (Q8) from the disc's centre.
    #[inline(always)]
    fn start(&self, ox: i64, oy: i64) -> (i64, i64) {
        (self.half + ((ox * self.du_dx + oy * self.du_dy) >> 8), self.half + ((ox * self.dv_dx + oy * self.dv_dy) >> 8))
    }

    /// The bilinear sample at (u, v) in Q16 texels; transparent outside the level.
    #[inline(always)]
    fn at(&self, u: i64, v: i64) -> Px {
        // WHY: the coordinates follow the turned disc's pixels, which reach past the level's square at its corners; the taps stay inside its border there.
        if u < 0 || v < 0 || u >= self.hi || v >= self.hi {
            return 0;
        }
        let (t, s) = (self.tex, self.stride);
        let i = (v >> 16) as usize * s + (u >> 16) as usize;
        bilerp(t[i], t[i + 1], t[i + s], t[i + s + 1], (u >> 8 & 0xFF) as u32, (v >> 8 & 0xFF) as u32)
    }
}

/// `a` toward `b` by `w` 256ths, every channel, two per multiply (as `bilerp`): a lane is at most 2^16 × 2^8, inside its 32 bits.
#[inline(always)]
fn mix(a: Px, b: Px, w: u64) -> Px {
    const M: u64 = 0x0000_FFFF_0000_FFFF;
    let rb = (a & M) * (256 - w) + (b & M) * w;
    let ga = (a >> 16 & M) * (256 - w) + (b >> 16 & M) * w;
    (rb >> 8 & M) | (ga >> 8 & M) << 16
}

/// An icon inside the disc of radius `r` (Q8) at (cx, cy), turned by (c, s) Q14 — screen to icon is the inverse turn — under what is there, always in its own colours: a circle's graphic stays the same for recognisability, and its glow says its state (owner, 2026-11-08; until then a quiet circle drew its grey). Returns the rectangle it touched.
/// Scaled as it is drawn from the icon at its own size, never kept at the circle's (2026-11-20), and smooth in the circle's size: the two mip levels about the disc's width, each bilinear, mixed by a C∞ step of where the width sits between them (`bump_step` of the fraction of λ = log2(level 0's side / the disc's width)), so a circle growing or shrinking never steps from one level to the next. Level 0 alone at or above its own width; the last level alone below its width.
pub fn icon(px: &mut [Px], width: usize, height: usize, cx: i64, cy: i64, r: i64, c: i64, s: i64, m: &Mips) -> Rect {
    layer(px, width, height, cx, cy, r, c, s, Some(m), 0, None)
}

/// The not-loaded look's curves (ferros_glow::look `Tables`), filled once at the display's start (`look_init`), before any thread draws.
static mut LOOK: Option<ferros_glow::look::Tables<'static>> = None;

/// The look's curves filled, on the heap (two tables of `look::TABLE` f32, 32 KiB together; the first thread's stack is 64 KiB).
/// Called once at the start, before the workers and the first frame, as the bake is set.
pub fn look_init() {
    use ferros_glow::look::{Tables, TABLE};
    let (light, code) = (alloc::vec![0f32; TABLE].leak(), alloc::vec![0f32; TABLE].leak());
    // SAFETY: the one write, at the start, before any reader exists.
    unsafe { LOOK = Some(Tables::fill(light, code)) };
}

/// The look's curves; a circle drawn before `look_init` is a bug at the start, and panics.
#[inline]
fn look() -> &'static ferros_glow::look::Tables<'static> {
    // SAFETY: written once at the start (`look_init`) and only read after.
    unsafe { (*(&raw const LOOK)).as_ref() }.expect("look_init runs at the display's start")
}

/// A circle that is not ready (ferros_glow::pie and ::look, docs/KISTS.md "The loading pie", "The not-loaded look"): its icon, or the slate where it has none (`crate::SLATE`, what such a circle is once ready), inside the disc of radius `r` (Q8) at (cx, cy), turned by (c, s) Q14 as `icon` is, under what is there.
/// Where a stage's sweep has passed (from the circle's own top, clockwise: red the final steps, green the checks, blue the download) that channel is the icon's; where it has not, it is the not-loaded look's, the icon with no colour mixed half and half with a grey two stops under white (owner, 2026-12-12).
/// With every share 0 the whole circle is the look and there is no pie: a kist known but not on this device, nothing arriving.
/// The sweeps turn with the icon, so a circle turned on the deck starts its pie at the icon's top.
/// Until 2026-12-12 an unswept channel was black, and a circle with no icon swept a neutral grey (`PIE_GREY`, G#808080).
/// Returns the rectangle it touched.
pub fn pie(px: &mut [Px], width: usize, height: usize, cx: i64, cy: i64, r: i64, c: i64, s: i64, m: Option<&Mips>, shares: ferros_glow::pie::Shares) -> Rect {
    layer(px, width, height, cx, cy, r, c, s, m, opaque(crate::SLATE), Some(shares.turns()))
}

/// `icon`'s and `pie`'s one loop: the icon `m` sampled (or `solid` where there is none), each channel the not-loaded look's wherever its sweep of `turns` has not passed when it is not ready, scaled by the disc's coverage, and put under the pixel.
fn layer(px: &mut [Px], width: usize, height: usize, cx: i64, cy: i64, r: i64, c: i64, s: i64, m: Option<&Mips>, solid: Px, turns: Option<[f32; 3]>) -> Rect {
    if r < 256 {
        return Rect::EMPTY;
    }
    let (l, w) = match m {
        None => (0, 0),
        Some(m) => {
            // Octaves from level 0 down to the disc's width (2r/256 pixels).
            let lambda = libm::log2f(m.size as f32 * 128. / r as f32);
            if lambda <= 0. {
                (0, 0)
            } else {
                // WHY the min: past the last level's octave there is no level below to take; the last level is drawn alone, as the chain's end.
                let l = (lambda as usize).min(m.levels - 1);
                // `lambda - l` is in [0, 1) while a next level exists, the step's own domain.
                (l, if l + 1 < m.levels { (bump_step(lambda - l as f32) * 256. + 0.5) as u64 } else { 0 })
            }
        }
    };
    let fine = m.map(|m| Level::new(m, l, r, c, s));
    let coarse = m.filter(|_| w > 0).map(|m| Level::new(m, l + 1, r, c, s));
    // The turn as floats, for the sweeps' frame: the circle's own (u right, v down), the inverse turn of the screen's offset as the icon's texels take it.
    let (cf, sf) = (c as f32 * (1. / (1 << 14) as f32), s as f32 * (1. / (1 << 14) as f32));
    let look = look();
    let (bx0, by0, bx1, by1) = bounds(width, height);
    // The edge's coverage, as `disc` computes it: 128 − (d² − r²)·k >> 24, with k = 255 / 2r in Q24.
    let r2 = r * r;
    let kc = ((255i64 << 24) / (2 * r)) >> 8;
    spans(cx, cy, r, |y, xo0, xo1, xi0, xi1| {
        if y < by0 || y >= by1 {
            return;
        }
        let rowb = y as usize * width;
        let x0 = xo0.max(bx0);
        let x1 = xo1.min(bx1 - 1);
        if x0 > x1 {
            return;
        }
        let (ox, oy) = ((x0 << 8) + 128 - cx, (y << 8) + 128 - cy);
        let dy2 = oy * oy;
        let (mut u, mut v) = fine.as_ref().map_or((0, 0), |f| f.start(ox, oy));
        let (mut u1, mut v1) = coarse.as_ref().map_or((0, 0), |k| k.start(ox, oy));
        let row = &mut px[rowb + x0 as usize..=rowb + x1 as usize];
        for (n, p) in row.iter_mut().enumerate() {
            if *p >> 48 != 0xFFFF {
                let mut t = match &fine {
                    Some(f) => f.at(u, v),
                    None => solid,
                };
                if let Some(k) = &coarse {
                    t = mix(t, k.at(u1, v1), w);
                }
                // Not ready: each channel the look's, moved toward the icon's by its sweep's coverage at this pixel's place in the circle's own frame.
                // Where all three sweeps have passed the pixel is the icon's as sampled, and the look is not worked out.
                if let Some(turns) = turns {
                    let (dx, dy) = ((ox + ((n as i64) << 8)) as f32 * (1. / 256.), oy as f32 * (1. / 256.));
                    let swept = ferros_glow::pie::cover(cf * dx + sf * dy, cf * dy - sf * dx, turns);
                    if swept != [1.; 3] {
                        t = ferros_glow::look::assemble(t, look.not_loaded(t), swept);
                    }
                }
                // Outside the inner span: the pixel straddles the edge, so the texel is scaled by the disc's coverage (premultiplied: every channel).
                let x = x0 + n as i64;
                let cov = if x < xi0 || x > xi1 {
                    let dx = (x << 8) + 128 - cx;
                    128 - ((dx * dx + dy2 - r2) * kc >> 24)
                } else {
                    255
                };
                if cov > 0 {
                    if cov < 255 {
                        let c = cov as u64;
                        let sc = |sh: u32| ((t >> sh & 0xFFFF) * c + 127) / 255 << sh;
                        t = sc(48) | sc(32) | sc(16) | sc(0);
                    }
                    if t >> 48 != 0 {
                        *p = if *p == 0 { t } else { under(*p, t) };
                    }
                }
            }
            if let Some(f) = &fine {
                u += f.du_dx;
                v += f.dv_dx;
            }
            if let Some(k) = &coarse {
                u1 += k.du_dx;
                v1 += k.dv_dx;
            }
        }
    });
    Rect { x0: ((cx - r) >> 8) as i32 - 2, y0: ((cy - r) >> 8) as i32 - 2, x1: ((cx + r) >> 8) as i32 + 3, y1: ((cy + r) >> 8) as i32 + 3 }.clip(width, height)
}

/// A C∞ step from 0 at t ≤ 0 to 1 at t ≥ 1: the bump exp(−1/t) against its mirror. Every derivative is zero at both ends, so a disc's edge has no kink and leaves nothing past itself (the bump is defined as 0 for t ≤ 0; the two tests are its definition, not a clamp).
#[inline]
pub fn bump_step(t: f32) -> f32 {
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    let (a, b) = (libm::expf(-1.0 / t), libm::expf(-1.0 / (1.0 - t)));
    a / (a + b)
}


include!(concat!(env!("OUT_DIR"), "/logo.rs"));

/// A piece's colour (`LOGO`'s working values, white at Q14) baked, its three channels.
fn baked(c: [u16; 3]) -> [u16; 3] {
    let p = crate::bake::now().px(c.map(|v| v as f32 * (1. / 16384.)));
    [p as u16, (p >> 16) as u16, (p >> 32) as u16]
}

/// The ferros mark inside the disc of radius `r` (Q8) at (cx, cy), turned by (c, s) Q14 (screen to mark is the inverse turn, as `icon` has it), under what is there: its pieces (`LOGO`, build.rs from logo.vsf) drawn from their geometry at this size, so it is sharp at every zoom, in place of the bundle's raster (owner, 2026-11-07).
/// A piece's coverage at a pixel is the product of its edges' C∞ steps (`bump_step` across two pixels centred on the edge, slope 1 there as area coverage rises): its outer arc, its inner arc if it is a ring, and its two radial sides if it does not go all the way round, each side a half-plane through the centre (both for a piece under half a turn, either for one over). Where two pieces meet they share the edge and their steps sum to exactly one, and pieces never overlap, so their coverages add into one layer (premultiplied, its α their sum) and that layer goes under the pixel: no seam, and nothing laid over anything.
/// By spans, row by row: only the pixels within a step of some edge (an arc's band, a side's band) are worked out one by one; between them nothing changes, so each run takes the value of its first pixel and is filled. The first cut worked out every pixel with an arctangent and a sine per piece, about 46 ms a frame at a large zoom (2026-11-07).
/// `lit`: the mark's own colours, else its grey (the map at rest). Returns the rectangle it touched.
pub fn logo(px: &mut [Px], width: usize, height: usize, cx: i64, cy: i64, r: i64, c: i64, s: i64, lit: bool) -> Rect {
    const N: usize = LOGO.len();
    // The edge map's columns: a row longer than this is worked in stretches of it, one after another (a run ends at a stretch's end and the next starts at the same value, since nothing changes between edges).
    // Until 2026-12-16 a row wider than the map stopped the thread ("logo: a row wider than its edge map"): the circles' thread draws the mark into a buffer of the circle's own side, which passes 2048 pixels when the mark is zoomed into (the Pro, three times at each of that day's two starts).
    const ROW: usize = 2048;
    if r < 256 {
        return Rect::EMPTY;
    }
    let (rf, cxf, cyf) = (r as f32 * (1.0 / 256.0), cx as f32 * (1.0 / 256.0), cy as f32 * (1.0 / 256.0));
    let (cf, sf) = (c as f32 * (1.0 / 16384.0), s as f32 * (1.0 / 16384.0));
    let edge = |d: f32| bump_step((d + 1.0) * 0.5);
    // Each piece in screen pixels: its radii, its sides' inward normals turned onto the screen (start side toward increasing angle, end side toward decreasing; d = n · (dx, dy)), whether it goes all the way round, whether its sides are a union (over half a turn), and its colour.
    let turn = |nx: f32, ny: f32| (cf * nx - sf * ny, sf * nx + cf * ny);
    let mut pieces = [(0f32, 0f32, (0f32, 0f32), (0f32, 0f32), false, false, [0u16; 3]); N];
    for (k, &(inner, outer, start, sweep, colour, grey)) in LOGO.iter().enumerate() {
        let (a0, a1) = (start * core::f32::consts::TAU, (start + sweep) * core::f32::consts::TAU);
        let n0 = turn(-libm::sinf(a0), libm::cosf(a0));
        let n1 = turn(libm::sinf(a1), -libm::cosf(a1));
        pieces[k] = (inner * rf, outer * rf, n0, n1, sweep >= 1.0, sweep > 0.5, baked(if lit { colour } else { [grey; 3] }));
    }
    // The exact layer at an offset from the centre.
    let exact = |dx: f32, dy: f32| -> Px {
        let rho = libm::sqrtf(dx * dx + dy * dy);
        let (mut lr, mut lg, mut lb, mut la) = (0f32, 0f32, 0f32, 0f32);
        for &(rin, rout, n0, n1, whole, union, col) in &pieces {
            if rho > rout + 1.0 || rho < rin - 1.0 {
                continue;
            }
            let mut cov = edge(rout - rho);
            if rin > 0.0 {
                cov *= edge(rho - rin);
            }
            if !whole {
                let (e0, e1) = (edge(n0.0 * dx + n0.1 * dy), edge(n1.0 * dx + n1.1 * dy));
                cov *= if union { e0 + e1 - e0 * e1 } else { e0 * e1 };
            }
            lr += cov * col[0] as f32;
            lg += cov * col[1] as f32;
            lb += cov * col[2] as f32;
            la += cov;
        }
        // The casts saturate (a float to an integer stops at the type's ends): the steps sum to one only to the float's last bit, and α must not carry past its field.
        (lr as u16 as u64) | (lg as u16 as u64) << 16 | (lb as u16 as u64) << 32 | ((la * 65536.) as u16 as u64) << 48
    };
    // The arcs' radii, each once, and the sides' normals, each once (pieces that meet share them).
    let (mut radii, mut nr) = ([0f32; 2 * N], 0);
    let (mut sides, mut ns) = ([(0f32, 0f32); 2 * N], 0);
    for &(rin, rout, n0, n1, whole, _, _) in &pieces {
        for rr in [rin, rout] {
            if rr > 0.0 && !radii[..nr].iter().any(|&q| libm::fabsf(q - rr) < 1e-3) {
                radii[nr] = rr;
                nr += 1;
            }
        }
        if !whole {
            for n in [n0, n1] {
                // A side's line, either way round: the end side of one piece is the start side of the next, its normal reversed.
                if !sides[..ns].iter().any(|&q| libm::fabsf(q.0 - n.0) + libm::fabsf(q.1 - n.1) < 1e-3 || libm::fabsf(q.0 + n.0) + libm::fabsf(q.1 + n.1) < 1e-3) {
                    sides[ns] = n;
                    ns += 1;
                }
            }
        }
    }
    // WHY the bounds: the disc follows the map's camera and is often partly off the screen (or the clip); its box is cut to them so no index lands outside the canvas.
    let (bx0, by0, bx1, by1) = bounds(width, height);
    let (y0, y1) = (((cyf - rf - 2.0) as i64).max(by0), ((cyf + rf + 2.0) as i64).min(by1 - 1));
    let (mut tx0, mut tx1) = (i64::MAX, i64::MIN);
    let mut near = [false; ROW];
    for y in y0..=y1 {
        let dy = y as f32 + 0.5 - cyf;
        let reach = rf + 1.0;
        if dy * dy >= reach * reach {
            continue;
        }
        let half = libm::sqrtf(reach * reach - dy * dy);
        let (xa, xb) = (((cxf - half - 1.0) as i64).max(bx0), ((cxf + half + 1.0) as i64).min(bx1 - 1));
        if xa > xb {
            continue;
        }
        let (xa, xb) = (xa as usize, xb as usize);
        let mut xs = xa;
        while xs <= xb {
            // This stretch of the row: `ROW` columns, or what is left of it.
            let xe = if xb - xs < ROW { xb } else { xs + ROW - 1 };
            near[..=xe - xs].fill(false);
            // The columns within a step of an edge, a pixel wider each way: x's centre is at dx = x + 0.5 − cx.
            let mut mark = |lo: f32, hi: f32| {
                let (a, b) = ((cxf + lo - 1.5) as i64, (cxf + hi + 0.5) as i64);
                let (a, b) = (a.max(xs as i64), b.min(xe as i64));
                if a <= b {
                    near[a as usize - xs..=b as usize - xs].fill(true);
                }
            };
            for &rr in &radii[..nr] {
                // The band ρ ∈ (rr − 1, rr + 1) on this row: |dx| from √((rr − 1)² − dy²) to √((rr + 1)² − dy²).
                let (o2, i2) = ((rr + 1.0) * (rr + 1.0) - dy * dy, (rr - 1.0) * (rr - 1.0) - dy * dy);
                if o2 > 0.0 {
                    let (o, i) = (libm::sqrtf(o2), if i2 > 0.0 { libm::sqrtf(i2) } else { 0.0 });
                    mark(-o, -i);
                    mark(i, o);
                }
            }
            for &(nx, ny) in &sides[..ns] {
                // The band |nx·dx + ny·dy| < 1 on this row; a side nearly along the row covers it whole where it is within a step.
                if libm::fabsf(nx) > 1e-6 {
                    let (p, q) = ((-1.0 - ny * dy) / nx, (1.0 - ny * dy) / nx);
                    if p < q { mark(p, q) } else { mark(q, p) }
                } else if libm::fabsf(ny * dy) < 1.0 {
                    mark(-half - 1.0, half + 1.0);
                }
            }
            // Runs: a pixel near an edge on its own, else the run to the next one at its first pixel's value.
            let row = y as usize * width;
            let mut x = xs;
            while x <= xe {
                let dx = x as f32 + 0.5 - cxf;
                if near[x - xs] {
                    let l = exact(dx, dy);
                    if l >> 48 != 0 {
                        px[row + x] = under(px[row + x], l);
                    }
                    x += 1;
                    continue;
                }
                let mut e = x;
                while e + 1 <= xe && !near[e + 1 - xs] {
                    e += 1;
                }
                let l = exact(dx, dy);
                if l >> 48 != 0 {
                    for p in &mut px[row + x..=row + e] {
                        *p = under(*p, l);
                    }
                }
                x = e + 1;
            }
            xs = xe + 1;
        }
        tx0 = tx0.min(xa as i64);
        tx1 = tx1.max(xb as i64);
    }
    if tx0 > tx1 {
        return Rect::EMPTY;
    }
    Rect { x0: tx0 as i32, y0: y0 as i32, x1: tx1 as i32 + 1, y1: y1 as i32 + 1 }
}

/// The ferros mark while something moves (owner, 2026-11-07: "a simple distance squared check to determine the ring and then a segment based on angle instead of rendering and filling shapes"; no antialiasing in motion), as `logo` places it. Each row is cut at its breakpoints — where it crosses each piece's arcs (a root per arc a row, from the squared radii) and each piece's sides (lines through the centre: one division a side a row, no angle) — and each run between two breakpoints is one piece's colour throughout, found once at its middle by the squared distance and the sides' signs, and filled straight under what is there (the pieces are opaque). The mark at rest is `logo`'s, antialiased.
pub fn logo_hard(px: &mut [Px], width: usize, height: usize, cx: i64, cy: i64, r: i64, c: i64, s: i64, lit: bool) -> Rect {
    const N: usize = LOGO.len();
    if r < 256 {
        return Rect::EMPTY;
    }
    let (rf, cxf, cyf) = (r as f32 * (1.0 / 256.0), cx as f32 * (1.0 / 256.0), cy as f32 * (1.0 / 256.0));
    let (cf, sf) = (c as f32 * (1.0 / 16384.0), s as f32 * (1.0 / 16384.0));
    let turn = |nx: f32, ny: f32| (cf * nx - sf * ny, sf * nx + cf * ny);
    // Each piece in screen pixels: its squared radii, its sides' inward normals turned onto the screen, whether it goes all the way round, whether its sides are a union (over half a turn), and its colour as an opaque pixel.
    let mut pieces = [(0f32, 0f32, (0f32, 0f32), (0f32, 0f32), false, false, [0u64; 2]); N];
    let mut bps_r = [0f32; 2 * N];
    let mut nr = 0;
    let mut sides = [(0f32, 0f32); 2 * N];
    let mut ns = 0;
    for (k, &(inner, outer, start, sweep, colour, grey)) in LOGO.iter().enumerate() {
        let (a0, a1) = (start * core::f32::consts::TAU, (start + sweep) * core::f32::consts::TAU);
        let n0 = turn(-libm::sinf(a0), libm::cosf(a0));
        let n1 = turn(libm::sinf(a1), -libm::cosf(a1));
        let col = baked(if lit { colour } else { [grey; 3] });
        let p = ALPHA | col[0] as u64 | (col[1] as u64) << 16 | (col[2] as u64) << 32;
        let (rin, rout) = (inner * rf, outer * rf);
        pieces[k] = (rin * rin, rout * rout, n0, n1, sweep >= 1.0, sweep > 0.5, [p, p]);
        for rr in [rin, rout] {
            if rr > 0.0 && !bps_r[..nr].iter().any(|&q| libm::fabsf(q - rr) < 1e-3) {
                bps_r[nr] = rr;
                nr += 1;
            }
        }
        if sweep < 1.0 {
            for n in [n0, n1] {
                if !sides[..ns].iter().any(|&q| libm::fabsf(q.0 - n.0) + libm::fabsf(q.1 - n.1) < 1e-3 || libm::fabsf(q.0 + n.0) + libm::fabsf(q.1 + n.1) < 1e-3) {
                    sides[ns] = n;
                    ns += 1;
                }
            }
        }
    }
    // The piece a point (offset from the centre) is in, by its squared distance and its sides' signs.
    let at = |dx: f32, dy: f32| -> Option<[u64; 2]> {
        let d2 = dx * dx + dy * dy;
        for &(ri2, ro2, n0, n1, whole, union, p) in &pieces {
            if d2 < ri2 || d2 >= ro2 {
                continue;
            }
            if !whole {
                let (s0, s1) = (n0.0 * dx + n0.1 * dy >= 0.0, n1.0 * dx + n1.1 * dy >= 0.0);
                if !(if union { s0 || s1 } else { s0 && s1 }) {
                    continue;
                }
            }
            return Some(p);
        }
        None
    };
    // WHY the bounds: the disc follows the map's camera and is often partly off the screen (or the clip); its rows and columns are cut to them so no index lands outside the canvas.
    let (bx0, by0, bx1, by1) = bounds(width, height);
    let (y0, y1) = (((cyf - rf - 1.0) as i64).max(by0), ((cyf + rf + 1.0) as i64).min(by1 - 1));
    let (mut tx0, mut tx1) = (i64::MAX, i64::MIN);
    for y in y0..=y1 {
        let dy = y as f32 + 0.5 - cyf;
        if dy * dy >= rf * rf {
            continue;
        }
        // The breakpoints on this row, as offsets from the centre: the arcs' crossings and the sides'.
        let mut b = [0f32; 4 * N + 2];
        let mut nb = 0;
        for &rr in &bps_r[..nr] {
            let q = rr * rr - dy * dy;
            if q > 0.0 {
                let h = libm::sqrtf(q);
                b[nb] = -h;
                b[nb + 1] = h;
                nb += 2;
            }
        }
        for &(nx, ny) in &sides[..ns] {
            // The line nx·dx + ny·dy = 0 crosses the row at dx = −ny·dy / nx; one along the row (nx near 0) crosses it nowhere that matters.
            if libm::fabsf(nx) > 1e-6 {
                b[nb] = -ny * dy / nx;
                nb += 1;
            }
        }
        // In order: a short list, by insertion.
        for i in 1..nb {
            let v = b[i];
            let mut j = i;
            while j > 0 && b[j - 1] > v {
                b[j] = b[j - 1];
                j -= 1;
            }
            b[j] = v;
        }
        let row = y as usize * width;
        // Never empty: the outermost arc is the disc's own, crossed by every row inside it.
        for i in 1..nb {
            let (lo, hi) = (b[i - 1], b[i]);
            let Some(p) = at((lo + hi) * 0.5, dy) else { continue };
            // The run's pixels: those whose centres fall in [lo, hi), cut to the bounds.
            let (xa, xb) = ((libm::ceilf(cxf + lo - 0.5) as i64).max(bx0), (libm::ceilf(cxf + hi - 0.5) as i64).min(bx1));
            if xa >= xb {
                continue;
            }
            let run = &mut px[row + xa as usize..row + xb as usize];
            let n2 = run.len() & !1;
            let mut k = 0;
            while k < n2 {
                unsafe { crate::neon::under2(run.as_mut_ptr().add(k), p.as_ptr()) };
                k += 2;
            }
            for q in &mut run[n2..] {
                *q = under(*q, p[0]);
            }
            tx0 = tx0.min(xa);
            tx1 = tx1.max(xb);
        }
    }
    if tx0 > tx1 {
        return Rect::EMPTY;
    }
    Rect { x0: tx0 as i32, y0: y0 as i32, x1: tx1 as i32, y1: y1 as i32 + 1 }
}

/// A disc while something moves (owner, 2026-11-07: no antialiasing in motion): every pixel whose centre is inside the radius, solid, under what is there, each row one run (its reach from one root); the disc at rest is `disc`'s, antialiased. Q8 pixels as `disc`.
pub fn disc_hard(px: &mut [Px], width: usize, height: usize, cx: i64, cy: i64, r: i64, colour: u32) -> Rect {
    if r < 128 {
        return Rect::EMPTY;
    }
    let (bx0, by0, bx1, by1) = bounds(width, height);
    let p = [opaque(colour); 2];
    let (rf, cxf, cyf) = (r as f32 * (1.0 / 256.0), cx as f32 * (1.0 / 256.0), cy as f32 * (1.0 / 256.0));
    // WHY the bounds: the disc follows the camera and is often partly off the screen (or the clip); its rows and columns are cut to them.
    let (y0, y1) = (((cyf - rf) as i64 - 1).max(by0), ((cyf + rf) as i64 + 1).min(by1 - 1));
    for y in y0..=y1 {
        let dy = y as f32 + 0.5 - cyf;
        let q = rf * rf - dy * dy;
        if q <= 0.0 {
            continue;
        }
        let h = libm::sqrtf(q);
        // The pixels whose centres fall in [cx − h, cx + h].
        let (xa, xb) = ((libm::ceilf(cxf - h - 0.5) as i64).max(bx0), (libm::floorf(cxf + h - 0.5) as i64 + 1).min(bx1));
        if xa >= xb {
            continue;
        }
        let run = &mut px[y as usize * width + xa as usize..y as usize * width + xb as usize];
        let n2 = run.len() & !1;
        let mut k = 0;
        while k < n2 {
            unsafe { crate::neon::under2(run.as_mut_ptr().add(k), p.as_ptr()) };
            k += 2;
        }
        for q in &mut run[n2..] {
            *q = under(*q, p[0]);
        }
    }
    Rect { x0: ((cx - r) >> 8) as i32 - 2, y0: ((cy - r) >> 8) as i32 - 2, x1: ((cx + r) >> 8) as i32 + 3, y1: ((cy + r) >> 8) as i32 + 3 }.clip(width, height)
}
