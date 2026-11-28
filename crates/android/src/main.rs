//! The library's masked image (docs/APK.md "The library"): every member build.rs generates from its table, exported by symbol for toka to bind an app's calls to, and the host loop's entry, which toka's image entry calls after the app's static initialisers.
//! Built by `tools/ferros-masked-build.sh crates/android android --entry ferros_android_main`; on the host it is an empty program, so the workspace's host builds and the library's tests never need the device's target.

#![cfg_attr(target_os = "none", no_std, no_main)]

#[cfg(target_os = "none")]
mod device {
    extern crate alloc;

    use ferros_android::abi;

    /// The library's own heap (its lists' buffers, the frame, the objects it makes): past the app's Java heap, growing as it needs (ferros_heap::ArcHeap over SYS_ARC; toka's header says the heap grows, its ceiling ferros_sys::HEAP_DEVICE).
    #[global_allocator]
    static ALLOC: ferros_heap::ArcHeap<ferros_heap::Kernel> = ferros_heap::ArcHeap::new(ferros_heap::Kernel);

    /// The host loop's entry (abi.rs `MAIN`): the kernel's grants, input and its length as toka's entry received them, and the app table's address.
    #[unsafe(no_mangle)]
    pub extern "C" fn ferros_android_main(grants: u64, input: u64, input_len: u64, app: u64) -> ! {
        // The library's own absolute words (its vtables, its string tables), from its own image's start (payload.ld's `__image_start`, wherever toka placed it).
        unsafe { ferros_sys::relocate() };
        // The Java heap is the zeroed tail toka's header declares, from the heap's first byte for its reserve: the library's heap starts where it ends.
        let at = |off: usize| unsafe { ((app as usize + off) as *const u32).read() };
        let heap = app.wrapping_add(at(abi::APP_HEAP) as i32 as i64 as u64);
        let reserve = unsafe { ((app as usize + abi::APP_RESERVE) as *const u64).read() };
        unsafe { ALLOC.init((heap + reserve) as usize, input as usize, input_len as usize) };
        ferros_android::host::run(grants, app)
    }

    #[panic_handler]
    fn panic(info: &core::panic::PanicInfo) -> ! {
        ferros_sys::panic_report("android", info)
    }

    include!(concat!(env!("OUT_DIR"), "/exports.rs"));
}

#[cfg(not(target_os = "none"))]
fn main() {}
