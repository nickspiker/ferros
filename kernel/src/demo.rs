//! Ferros kernel, the demo build: the same kernel for a browser page (owner, 2026-12-18: "Production, development and demo").
//! main.rs is the device's root (the vectors, the boot from ABL, the hardware's own files); this is the page's root over the same files, each named here as it is there.
//! What stands under them is `machine` (machine/page.rs) and the stand-ins in page/, each offering only what the kept files call.

#![no_std]
#![no_main]
// The wait and notify instructions a core and a thread sleep by (page/cores.rs).
#![feature(stdarch_wasm_atomic_wait)]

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
#[path = "page/cores.rs"]
mod cores;
use absent::{aoc, coresight, odpm, pd, trusty, acpm, modem, ready, install, restart, amp, bt, camera_power, display, dpu_power, ffa, gps, idle, killswitch, nfc, panel_power, pcie_guard, prof, ptlink, s2mpu, smp, torch, touch};

/// The kernel's heap, the device's own allocator (main.rs `KERNEL_HEAP`): its first region is given at the page's start, and it grows by frames as on the device (kheap.rs).
/// The kists a demo's page may carry, by the names tools/web-demo.sh stores them under: ferros's own pucks (tools/pucks-kist.sh has the same list for a device).
const KISTS: [&str; 11] = ["puck_tide", "puck_sun", "puck_moon", "puck_compass", "puck_gps", "puck_weather", "puck_thermo", "puck_battery", "puck_timer", "puck_depth", "puck_calendar"];
/// How many of the page's kists (`KISTS`) the service loop has taken.
static KISTS_TAKEN: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

/// The next of the page's kists for the service loop to carry in and offer, as a host does over the cable (service.rs `demo_kists`): its capsule whole, and its icon as the host decoded it (tools/web-demo.sh, std/icondec's seed) when the page carries one. None once every one was taken.
/// Each is asked of the page as its turn comes: all eleven held from the boot were 12 MiB of a kernel heap whose fixed part is 64 MiB, and a kist's start then found no free MiB for its read (2026-12-18).
pub fn kist_next() -> Option<(alloc::vec::Vec<u8>, Option<alloc::vec::Vec<u8>>)> {
    loop {
        // WHY `get`: the count runs one past the list when every kist was taken, which is this function's None.
        let name = KISTS.get(KISTS_TAKEN.fetch_add(1, core::sync::atomic::Ordering::Relaxed))?;
        // A name the page does not carry is passed over.
        if let Some(capsule) = platform::component(name) {
            return Some((capsule, platform::component(&alloc::format!("{name}_icon"))));
        }
    }
}

#[global_allocator]
pub(crate) static KERNEL_HEAP: ferros_heap::kernel::LockedTlsf = ferros_heap::kernel::LockedTlsf::empty();

/// The kernel heap's largest free block in bytes; `usize::MAX` when the heap is busy on another core (main.rs `heap_largest_free`).
pub fn heap_largest_free() -> usize {
    KERNEL_HEAP.report().map_or(usize::MAX, |r| r.largest)
}

/// The core showing the kernel's own words on the glass (main.rs `GLASS_CORE`): 0, none.
pub static GLASS_CORE: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
mod service;
// The key chords and the I2C buses, the device's files as they are: the chords are logic over three keys the page says are up, and a bus whose controller is not up answers so at once.
mod chord;
mod hsi2c;

/// The names the service loop reads of the device's root (main.rs): the heap's first region and its end, the power key's press and the interrupt count its vectors keep, the exceptions taken.
pub const HEAP_SIZE: usize = 1 << 26;
#[unsafe(no_mangle)]
pub static __stack_top: u8 = 0;
pub static mut __power_pressed: u64 = 0;
pub static mut __irq_count: u64 = 0;

pub fn exception_count() -> u64 {
    0
}

/// The heap's second region is the device's, joined late for its cache lines: a page's heap is whole from the start.
pub fn heap2_join() {}

pub fn heap_report() -> Option<ferros_heap::kernel::Report> {
    KERNEL_HEAP.report()
}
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

/// The kernel's start on a page, on core 0's worker: main.rs `kernel_main` less everything it does for a board (the caches, the killswitch's pin, the panel's bring-up, the flash's link, the bootloader's slot), in its order, and then the kernel's loop. `heap` and `heap_len`: the kernel heap's first region, the part of its own memory the page keeps for it (main.rs adds the bytes after its image the same way).
/// It does not return: the page's reset ends it (page/platform.rs `reboot`).
#[unsafe(no_mangle)]
pub extern "C" fn boot(heap: usize, heap_len: usize) -> ! {
    use core::sync::atomic::Ordering::Relaxed;
    cores::core_enter(0);
    platform::pstore(b"ferros: the demo build, on a page\n");
    checklist::ENTRY.store(platform::cntpct(), Relaxed);
    // SAFETY: the page gives this range to the heap alone, once.
    unsafe { KERNEL_HEAP.add(heap, heap_len) };
    kheap::open();
    // The cores the page gave workers to beside this one (tools/web-kernel/host/demo.js starts one for each of 1 to 7).
    smp::UP.store(0xFE, Relaxed);
    checklist::PRESS.store(platform::cntpct(), Relaxed);
    checklist::set_reason(checklist::Reason::Cold);
    checklist::start(platform::cntfrq(), &[checklist::Item::Killswitch]);
    checklist::step(checklist::Step::Panel);
    checklist::at("checklist drawn");
    platform::pstore(b"ferros: checklist drawn\n");
    checklist::step(checklist::Step::Board);
    checklist::mark(checklist::Item::CacheMap);
    // The page's file is the flash, and it is always there.
    let link_up = true;
    partfs::NO_LINK.store(false, Relaxed);
    checklist::step(checklist::Step::Disk);
    checklist::mark(checklist::Item::Disk);
    platform::pstore(if ufs_device::locate() { b"ferros: the ferros partition found\n" as &[u8] } else { b"ferros: NO ferros partition\n" });
    let ok = flashlog::init();
    flashlog::line(&alloc::format!("boot cold, on a page, flash log init {ok}"));
    checklist::step(checklist::Step::Log);
    let clock = rtc::sync_early();
    flashlog::line(&match clock {
        Ok(eagle) => alloc::format!("wall clock read before the vault opens: Eagle second A#{eagle}"),
        Err(e) => alloc::format!("wall clock NOT read before the vault opens (G#{e:X}): its commits are stamped 0, the Eagle epoch, until the service reads it"),
    });
    let one = onevault::boot();
    let (probe, mut store) = vault_boot::vault_probe(link_up, one);
    if let Some(doc) = store.as_mut().and_then(|s| s.get_by_key(checklist::SPAN_KEY).ok().flatten()) {
        checklist::span_from_disk(&doc);
    }
    if probe.opened == 1 {
        checklist::mark(checklist::Item::VaultOpen);
    }
    if probe.verified == 1 {
        checklist::mark(checklist::Item::VaultVerified);
    }
    if probe.ira_fail == 0 {
        checklist::mark_interim(checklist::Item::Ira);
    }
    checklist::step(checklist::Step::Protect);
    platform::pstore(alloc::format!("ferros: vault probe: opened {} verified {} sealed {} stage {}\n", probe.opened, probe.verified, probe.sealed, probe.stage).as_bytes());
    // The programs the page carries, into the vault under their plain names, as a device's install stores them thru its door: each whose bytes the vault does not hold already. The kernel then starts them from the vault as it does on a device, by the same gate.
    if let Some(s) = store.as_mut() {
        // And two that list does not name: the vault process (a device's is stored under its plain name over the cable) and the page's own pointers (tools/web-kernel/pointer).
        for name in ferros_kist::system::NAMES.iter().chain(ferros_kist::system::VALUE_NAMES.iter()).chain(["vault", "pointer"].iter()) {
            let Some(capsule) = platform::component(name) else { continue };
            if s.value_blake3(name).ok().flatten() == Some(*blake3::hash(&capsule).as_bytes()) {
                continue;
            }
            flashlog::line(&match s.set(name, &capsule) {
                Ok(_) => alloc::format!("demo: {name} from the page into the vault, A#{} bytes", capsule.len()),
                Err(e) => alloc::format!("demo: {name} from the page NOT stored: {e:?}"),
            });
        }
    }
    // No bootloader's slot on a page: the programs are the plain names' (system.rs `boot`), and there is nothing to mark.
    let _ = store.as_mut().is_some_and(system::boot);
    checklist::step(checklist::Step::Slot);
    if let Some(s) = store.as_mut() {
        if update::boot_check(s, false, false) {
            system::drop_after_update(s);
        }
    }
    base::load(tatau::base().code(), 0, false, false);
    // A page's panel is the person's own screen, whose brightness is theirs to set on it: the display is asked for its brightest, so its white is the screen's.
    process::set_pref(process::PREF_BRIGHTNESS, 0);
    if let Some(doc) = store.as_mut().and_then(|s| s.get_by_key(settings::KEY).ok().flatten()) {
        let _ = settings::apply(&doc, false);
    }
    if let Some(s) = store.as_mut() {
        match s.boot_unlock(process::pref(process::PREF_UNLOCK_AT_BOOT) == 1) {
            Ok(true) => flashlog::line("identity unlocked at boot (unlock at boot on)"),
            Ok(false) => {}
            Err(e) => flashlog::line(&alloc::format!("unlock at boot failed: {e:?}")),
        }
    }
    // A demo's person: no one mints or attests on a page (owner, 2026-12-18), so the identity of a seed anyone can read is unlocked here and the device bound to it, as a device with unlock at boot on comes up for its own person. Init then starts the map with no attest screen before it.
    if let Some(s) = store.as_mut() {
        if !s.unlocked() {
            let seed = *blake3::hash(b"ferros demo: the person of a page").as_bytes();
            match s.unlock(&seed, false).and_then(|()| s.bind()) {
                Ok(()) => flashlog::line("the demo's identity unlocked and the device bound to it"),
                Err(e) => flashlog::line(&alloc::format!("the demo's identity did not unlock: {e:?}")),
            }
        }
    }
    checklist::step(checklist::Step::Settings);
    checklist::at("service start");
    platform::pstore(b"ferros: boot done; the service loop\n");
    // The device's own loop (service.rs `run`), told what a cold boot tells it. The reload's three addresses are the cable's (a kernel sent over it, staged and copied), which a demo leaves out: nothing reads them.
    service::run(service::Boot { kind: service::BootKind::Cold, link_base: 0, stage: 0, stub: 0, x0: 0, probe: Some(probe), store, prev: None, extras: alloc::vec::Vec::new() })
}
