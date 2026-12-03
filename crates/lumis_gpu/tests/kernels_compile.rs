//! Every kernel compiles (the compiler's limits are checked at compile, which happens at Lumis's open on the device: 2026-12-03, develop_kernel failed there). One test for all of them: the recorder is the process's, so two compiles must not run at once.
#[test]
fn every_kernel_compiles() {
    let _ = lumis_gpu::menu_kernel();
    let _ = lumis_gpu::layers_kernel();
    let _ = lumis_gpu::stack_kernel(false);
    let _ = lumis_gpu::stack_kernel(true);
    let _ = lumis_gpu::develop_kernel(false);
    let _ = lumis_gpu::develop_kernel(true);
    let _ = lumis_gpu::tiles_kernel();
}
