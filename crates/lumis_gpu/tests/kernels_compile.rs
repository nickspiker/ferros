//! Every kernel compiles (the compiler's limits are checked at compile, which happens at Lumis's open on the device: 2026-12-03, develop_kernel failed there), and fits its slot of `CODE_SLOT_LOG` in std/lumis's part of the block (2026-12-12: the quad develop with the display's tone passed its slot of the time, and Lumis 0.2.120 panicked at its open on the Pro). One test for all of them: the recorder is the process's, so two compiles must not run at once.
#[test]
fn every_kernel_compiles_and_fits_its_slot() {
    let kernels = [
        ("menu", lumis_gpu::menu_kernel()),
        ("layers", lumis_gpu::layers_kernel()),
        ("stack", lumis_gpu::stack_kernel(false)),
        ("stack, quad", lumis_gpu::stack_kernel(true)),
        ("develop", lumis_gpu::develop_kernel(false)),
        ("develop, quad", lumis_gpu::develop_kernel(true)),
        ("tiles", lumis_gpu::tiles_kernel()),
    ];
    for (name, k) in kernels {
        assert!(k.words.len() * 8 <= 1 << lumis_gpu::CODE_SLOT_LOG, "the {name} kernel's {} bytes pass its slot of 2^{}", k.words.len() * 8, lumis_gpu::CODE_SLOT_LOG);
    }
}
