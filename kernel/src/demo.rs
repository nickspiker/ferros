//! Ferros kernel, the demo build: the same kernel for a browser page (owner, 2026-12-18: "Production, development and demo").
//! main.rs is the device's root (the vectors, the boot from ABL, the hardware's own files); this is the page's root over the same files, each named here as it is there.
//! What stands under them is `machine` (machine/page.rs) and the stand-ins in page/, each offering only what the kept files call.

#![no_std]
#![no_main]

extern crate alloc;

mod machine;
mod process;
mod frames;
mod settings;
mod zone;
mod lang;
mod base;
mod follow;
mod devsched;
mod schedrule;
mod oracle;
mod system;
mod kheap;
mod kvault;
mod flashlog;
mod update;
mod session;
mod proving;
mod onevault;
mod frp;
mod sources;
mod text;
mod ufs_device;
mod vault_boot;
mod sensorlink;
#[path = "page/platform.rs"]
mod platform;
#[path = "page/board.rs"]
mod board;
#[path = "page/keys.rs"]
mod keys;
mod rtc;
mod glass;
mod wairua;
mod slot;
mod partfs;
mod irqarm;
#[path = "page/ira.rs"]
mod ira;
#[path = "page/kohi.rs"]
mod kohi;
#[path = "page/thermal.rs"]
mod thermal;
#[path = "page/cachemap.rs"]
mod cachemap;
#[path = "page/absent.rs"]
mod absent;
use absent::{acpm, modem, ready, install, restart, amp, bt, camera_power, display, dpu_power, ffa, gps, idle, killswitch, nfc, panel_power, pcie_guard, prof, ptlink, s2mpu, smp, torch, touch};

/// The kernel's heap, the device's own allocator (main.rs `KERNEL_HEAP`): its first region is given at the page's start, and it grows by frames as on the device (kheap.rs).
#[global_allocator]
pub(crate) static KERNEL_HEAP: ferros_heap::kernel::LockedTlsf = ferros_heap::kernel::LockedTlsf::empty();

/// The kernel heap's largest free block in bytes; `usize::MAX` when the heap is busy on another core (main.rs `heap_largest_free`).
pub fn heap_largest_free() -> usize {
    KERNEL_HEAP.report().map_or(usize::MAX, |r| r.largest)
}

/// The core showing the kernel's own words on the glass (main.rs `GLASS_CORE`): 0, none.
pub static GLASS_CORE: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
mod service;
mod checklist;
mod doorwords;
mod bootlock;

/// A panic of the kernel: its words to the page's console, then the page starts the kernel again, as the device's reset does after its panic screen.
#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    // Formatted without the heap: a panic may be the heap's own.
    struct Line([u8; 1 << 10], usize);
    impl core::fmt::Write for Line {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            // WHY: the line is fixed and a message can be longer; what does not fit is dropped, as the device's panic screen drops what runs past its glass.
            let n = s.len().min(self.0.len() - self.1);
            self.0[self.1..self.1 + n].copy_from_slice(&s.as_bytes()[..n]);
            self.1 += n;
            Ok(())
        }
    }
    let mut l = Line([0; 1 << 10], 0);
    let _ = core::fmt::Write::write_fmt(&mut l, format_args!("ferros: PANIC: {info}\n"));
    platform::pstore(&l.0[..l.1]);
    platform::reboot()
}
