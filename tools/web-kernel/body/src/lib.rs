//! The device's body round its glass, for the page of the demo build to draw (tools/web-kernel/host/os-gpu.js, its present pass).
//! A module of its own with its own memory: the page calls `body` once a size and reads the pixels where it says.

use fluor::paint::edge::{compute_squircle_crossings, glass_corner_params, walk_window_edges, EdgeSide};

/// The last body walked, kept for the page to read.
static mut BODY: Vec<[u8; 4]> = Vec::new();

/// The device's body round a glass `w` by `h` whose corners have glass radius `radius` (payloads/display main.rs `glass_radius`), `rim` pixels wider on every side: where its pixels are, four bytes a pixel, row by row.
/// The bytes: the body's edge's coverage, its hairline's α, and the glass's own edge's coverage (nothing outside the glass's curve, whole inside it), each a 256th; the fourth is not used.
/// The glass's own corners carried out by the rim, as tools/web-deck chrome/paint.rs `body` carried them (owner, 2026-12-16: "Body too, yes, ideally with our own curve drawing code since I want the device to have a continuous derivitive so just like the inset trim"): each corner the trim's superellipse with the rim added to its radius, at the trim's exponent, walked by the fluor walk the trim is walked by.
#[unsafe(no_mangle)]
pub extern "C" fn body(w: u32, h: u32, rim: u32, radius: f32) -> *const u8 {
    let (bw, bh) = (w + 2 * rim, h + 2 * rim);
    let (rs, rb, n) = glass_corner_params(radius, w as f32, h as f32);
    let px = core::cell::RefCell::new(vec![[0xFFu8, 0, 0, 0]; (bw * bh) as usize]);
    {
        let (ss, cs) = compute_squircle_crossings(rs + rim as f32, n);
        let (sb, cb) = compute_squircle_crossings(rb + rim as f32, n);
        let mut on_clip = |i: usize, cov: u32| px.borrow_mut()[i][0] = (cov >> 8) as u8;
        // A pixel the walk reports twice carries both hairline alphas, one under the other, as the trim's does.
        let mut on_hair = |i: usize, _side: EdgeSide, a: u32| {
            let u = px.borrow()[i][1] as u32;
            let a = a >> 8;
            px.borrow_mut()[i][1] = (u + a - ((u * a + 0xFF) >> 8)) as u8;
        };
        walk_window_edges(bw, bh, sb, &cb, ss, &cs, &mut on_clip, &mut on_hair);
    }
    // The glass's own edge, walked as the display walks it (main.rs `plan_glass`), into the glass's place in the body: the walk says the pixels the curve cuts, and every other pixel of the glass is whole.
    let (ss, cs) = compute_squircle_crossings(rs, n);
    let (sb, cb) = compute_squircle_crossings(rb, n);
    let mut glass = vec![0xFFu8; (w * h) as usize];
    walk_window_edges(w, h, sb, &cb, ss, &cs, &mut |i: usize, cov: u32| glass[i] = (cov >> 8) as u8, &mut |_, _, _| {});
    let mut px = px.into_inner();
    for y in 0..h as usize {
        let row = (y + rim as usize) * bw as usize + rim as usize;
        for x in 0..w as usize {
            px[row + x][2] = glass[y * w as usize + x];
        }
    }
    // SAFETY: the page is one thread and calls this once at a time; the pixels stay until the next call.
    unsafe {
        BODY = px;
        (*(&raw const BODY)).as_ptr() as *const u8
    }
}
