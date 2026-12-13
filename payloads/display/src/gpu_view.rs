//! The hit map's development view's kernel (display op 58, the Developer page's switch; owner, 2026-11-11: "draw the map with the same ID and make sure that fourth frame gets updated completely so I can see the whole map proper with fresh colours per rotate"), on the GPU since 2026-12-13 (owner, of the CPU's paths behind the compose: "All the things").
//! Recorded thru valhall::ssa on the host (build.rs) and shipped as words in the display's image, as the display's other kernels are.
//!
//! One invocation a pixel of the view's phase: invocation n reads word n of the hit map (hit.rs `MAP`, in the display's GPU block) and stores its colour as word n of the phase, so there is no rect, no row and no float.
//! The colour is hit.rs `colour`, step for step: a hash of the word and the palette's seed, one channel full so no owner reads as black, every code halved, packed as the panel's word and masked to the channels that are on.
//! One writer a word: the job is waited for before the layer shows the phase, and no other job is in flight (the render thread's alone).

use crate::gpu_layout::view as slot;
use valhall::ssa::{self, Compiled, U};

/// The kernel, compiled.
pub fn record() -> Compiled {
    ssa::begin();
    ssa::reserve(slot::RESERVED);
    ssa::uniform_slots(64);
    let at = ssa::gid();
    // The job's groups are 16 invocations each, so the last one may run past the phase's last word: those do nothing.
    // WHY the compare: it guards memory. PROOF it is needed: a glass whose pixels are not a multiple of 16 has up to 15 invocations past its last word, which would read past the map and be written into whatever lies after the phase.
    ssa::when(at.lt(ssa::uniform(slot::COUNT, 0)), (), || {
        let id = ssa::load(slot::MAP, at, 2, 0);
        // `SEED`'s low word is the seed already turned 16 bits (hit.rs `colour`'s `rotate_left`), its high word the channels' mask (main.rs `word_mask`).
        let h = (id ^ ssa::uniform(slot::SEED, 0)).wrapping_mul(U::splat(0x9E37_79B9));
        let h = h ^ (h >> 15);
        let h = h.wrapping_mul(U::splat(0x85EB_CA6B));
        let h = h ^ (h >> 13);
        let ten = U::splat(1023);
        let top = h >> 30;
        // The full channel by the hash's top two bits: red at 0, green at 1 and 3, blue at 2.
        let r = U::select(top.eq(U::splat(0)), ten, h & ten);
        let g = U::select((top & U::splat(1)).ne(U::splat(0)), ten, (h >> 10) & ten);
        let b = U::select(top.eq(U::splat(2)), ten, (h >> 20) & ten);
        let word = ((b >> 1) << 22) | ((g >> 1) << 12) | ((r >> 1) << 2) | U::splat(3);
        ssa::store_at(slot::PHASE, at, 2, 0, word & ssa::uniform(slot::SEED, 1));
    });
    ssa::compile()
}
