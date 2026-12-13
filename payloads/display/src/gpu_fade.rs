//! The fade view's kernel (display op 101, the Developer page's "redraw fade"; owner, 2026-12-11: "a debug option next to the hitmap view toggle to do a .saturating_sub(1) for every time we show that phase so I see redraws come up bright and anything not redrawn slowly clips off to black"), on the GPU since 2026-12-13 (owner: "let's move the redraw fade in dev options a GPU step. the CPU takes fucking forever").
//! Recorded thru valhall::ssa on the host (build.rs) and shipped as words in the display's image, as the display's other kernels are.
//!
//! One invocation a pixel of a phase, the phase's words one after another: invocation n is word n, so there is no rect, no row and no float. Each word's three 10-bit channels go down a step, held at zero, and its two low bits stay.
//! One writer a word: the job is waited for before the layer shows the phase, and no other job is in flight (the render thread's alone, as every deck job).

use crate::gpu_layout::fade::{self as slot, STEP};
use valhall::ssa::{self, Compiled, U};

/// The kernel, compiled.
pub fn record() -> Compiled {
    ssa::begin();
    ssa::reserve(slot::RESERVED);
    ssa::uniform_slots(64);
    let at = ssa::gid();
    // The job's groups are 16 invocations each, so the last one may run past the phase's last word: those do nothing.
    // WHY the compare: it guards memory. PROOF it is needed: a glass whose pixels are not a multiple of 16 has up to 15 invocations past its last word, which would be written into whatever lies after the phase.
    ssa::when(at.lt(ssa::uniform(slot::COUNT, 0)), (), || {
        let v = ssa::load(slot::PHASE, at, 2, 0);
        let zero = U::splat(0);
        // WHY held at zero: it is the view itself, in the owner's words above ("clips off to black"); a wrapping subtract would turn a dark pixel bright. Each channel is taken out of the word alone, so its subtract cannot borrow from the one beside it.
        let down = |shift: u32| {
            let c = v & U::splat(0x3FF << shift);
            U::select(c.ne(zero), c - U::splat(STEP << shift), zero)
        };
        ssa::store_at(slot::PHASE, at, 2, 0, down(22) | down(12) | down(2) | (v & U::splat(3)));
    });
    ssa::compile()
}
