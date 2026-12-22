//! The keys on the GPU, the display's side (docs/GPU.md "The keys"; owner, 2026-12-22: "I'd like as much as possible on the GPU unless timings say otherwise").
//! Here: the keys' face as the build made it (build.rs `keys_face`: Oxanium's table of signed distances, tools/glyph-table), and its page laid in the display's GPU block with the texture the keys' kernel samples it thru.
//! The kernel is loaded beside it (gpu.rs `setup`); nothing draws with either yet.

use crate::gpu_layout::KeysLayout;
use crate::keys_fill::Metric;

/// The face's table's numbers and its glyphs' records; `EM` and `SPAN` are the fill's (keys_fill.rs `Face`), read once the display draws the keys.
#[allow(dead_code)]
pub mod face {
    use super::Metric;
    include!(concat!(env!("OUT_DIR"), "/keys_face.rs"));
}
pub use face::{GLYPHS, PAGE_ROWS, PAGE_W};

/// The page as it ships: each texel's difference from the one before in reading order, two bytes a texel, low byte first.
static DIFFERENCES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/keys_page.bin"));
/// The page's bytes in the block: two a texel.
pub const PAGE_BYTES: usize = 2 * PAGE_W * PAGE_ROWS;
const _: () = assert!(DIFFERENCES.len() == PAGE_BYTES, "the shipped differences are the page's size");

/// The face's page summed into the block from its differences, and the job's resource table, the page's texture, its sampler and its plane written (valhall::tex), as tools/compose-check lays them for the same kernel: the texture descriptor 0 of table 0, the sampler descriptor 1, linear, held at the page's edge, places in texels.
/// `block` the block's address here, `va` its address as the GPU sees it, `l` the keys' tables' places in it.
/// SAFETY: `l` lies in the block (gpu_layout.rs `deck_layout` sized the block to hold `keys_layout`'s end for a page of `PAGE_BYTES`), each start a multiple of 64, and the caller is the block's one writer with no job in flight.
pub unsafe fn load(block: usize, va: u64, l: &KeysLayout) {
    use valhall::tex;
    let page = unsafe { core::slice::from_raw_parts_mut((block + l.page) as *mut u16, PAGE_W * PAGE_ROWS) };
    let mut t = 0u16;
    for (o, d) in page.iter_mut().zip(DIFFERENCES.chunks_exact(2)) {
        // WHY the wrapping sum: the differences were taken modulo 2^16 (tools/glyph-table table.rs `differences`), so the running sum modulo 2^16 is each texel back exactly; the build checks that it is.
        t = t.wrapping_add(u16::from_le_bytes([d[0], d[1]]));
        *o = t;
    }
    let put = |at: usize, w: &[u32]| unsafe { core::slice::from_raw_parts_mut((block + at) as *mut u32, w.len()) }.copy_from_slice(w);
    put(l.table, &tex::entry(va + l.descs as u64, 2 * tex::DESC as u64));
    put(l.descs, &tex::Texture { format: tex::Format::R16, width: PAGE_W as u32, height: PAGE_ROWS as u32, plane: va + l.plane as u64 }.words());
    put(l.descs + tex::DESC, &tex::Sampler { nearest: false, wrap: tex::Wrap::Edge, normalized: false }.words());
    put(l.plane, &tex::Plane { format: tex::Format::R16, width: PAGE_W as u32, height: PAGE_ROWS as u32, row_bytes: 2 * PAGE_W as u32, texels: va + l.page as u64 }.words());
    ferros_sys::gpu::wrote((block + l.table) as *const u8, l.keys - l.table);
    ferros_sys::gpu::wrote((block + l.page) as *const u8, PAGE_BYTES);
}
