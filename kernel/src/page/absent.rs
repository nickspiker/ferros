//! The device's hardware a page does not have, by the names the kernel's logic files call it.
//! Each is a file of its own on the device (a driver's power switch, a guard on a bus, the interrupt controller, the firmware's calls); here each is the few names asked for, answering as hardware that is not there.

/// A power switch for a part the page has none of: asked for, it says no.
macro_rules! no_part {
    ($($m:ident),*) => {
        $(pub mod $m {
            pub fn power(_on: bool) -> bool {
                false
            }
        })*
    };
}
no_part!(gps, nfc, bt, amp, torch);

/// The parts the page plays itself (the glass and its touch layer): their power is the page's, always on.
macro_rules! page_part {
    ($($m:ident),*) => {
        $(pub mod $m {
            pub fn power(_on: bool) -> bool {
                true
            }
        })*
    };
}
page_part!(touch);

/// The display engine's power: the page's, always on. Its fences are the device's, so the boot is told it is not up already and fences nothing.
pub mod dpu_power {
    pub fn power(_on: bool) -> bool {
        true
    }
    pub fn all_on() -> bool {
        false
    }
}

pub mod panel_power {
    /// The panel's supply as last read, for the facts: 2, on.
    pub static VCI: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(2);
    pub fn power(_up: bool) -> bool {
        true
    }
    pub fn vddd(_up: bool) -> bool {
        true
    }
    /// The supply is read from a bootloader's leavings: the page's panel is on, as `VCI` says from the start.
    pub fn read_state() {}
}

pub mod camera_power {
    pub fn power(_on: bool) -> bool {
        false
    }
    pub fn select(_module: u8) {}
    /// The fence around the camera's memory: no camera, nothing fenced.
    pub fn set_region(_pa: usize, _len: usize) -> u32 {
        0
    }
    /// Whether a camera holds the clocks up: never.
    pub fn held() -> bool {
        false
    }
    pub static BTS: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
}

/// The memory fences in front of the device's GPU: the page's GPU service reads the one memory directly.
pub mod s2mpu {
    pub fn gpu_admit(_pa: usize, _on: bool) {}
    pub fn gpu_admit_ro(_pa: usize) {}
    pub fn gpu_sync() {}
    pub fn is_fence(_base: usize) -> bool {
        false
    }
    /// The fences the service loop raises at its start: each answers 1, done, since nothing on a page can reach memory past one.
    pub const CPUCL0_S2MPU: usize = 0x29C5_0000;
    pub const MISC_S2MPU: usize = 0x101F_0000;
    pub fn fence_dpu() -> u32 {
        1
    }
    pub fn fence_modem() -> u32 {
        1
    }
    pub fn fence_gpu() -> u32 {
        1
    }
    pub fn fence_aoc() -> u32 {
        1
    }
    pub fn deny_all(_base: usize) -> u32 {
        1
    }
    pub fn deny_gpu() -> u32 {
        1
    }
    pub fn aoc_fenced() -> bool {
        false
    }
    pub fn aoc_words() -> alloc::string::String {
        alloc::string::String::new()
    }
}

/// The guard on the PCIe links' registers: no link.
pub mod pcie_guard {
    pub fn link_of(_addr: usize) -> Option<u64> {
        None
    }
    pub fn begin(_c: usize, _addr: usize) -> bool {
        true
    }
    pub fn end(_c: usize) {}
    pub fn crowbar(_why: &str) {}
    pub fn release_stuck() {}
}

/// The interrupt controller: nothing interrupts a worker, so nothing is routed, enabled or pending, and the power key is the page's own button.
pub mod killswitch {
    pub fn route_spi(_intid: u32, _core: usize) {}
    pub fn enable_spi_to(_intid: u32, _core: usize) {}
    pub fn enable_ppi(_intid: u32) {}
    pub fn enable_sgi(_intid: u32) {}
    pub fn unmask_spi_if(_intid: u32, _on: u32) {}
    pub fn spi_pending(_intid: u32) -> bool {
        false
    }
    pub fn power_held() -> bool {
        false
    }
    pub fn vol_up_held() -> bool {
        false
    }
    pub fn vol_down_held() -> bool {
        false
    }
}

/// The cores that came up beside the kernel's own, as a mask: the page's workers are not counted here yet.
pub mod smp {
    use core::sync::atomic::AtomicU64;
    pub static UP: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
    /// The idle counts the clock governor reads by core: nothing on a page counts them, and no governor acts on a page.
    pub static IDLE_TICKS: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
    pub static IDLE_WAKES: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
    pub fn busy(_c: usize, _now: u64) -> u64 {
        0
    }
    /// The page starts every core's worker itself (tools/web-kernel/host/os.js), before the kernel's own start: nothing to launch, and what `UP` says is all there is.
    pub fn launch_all() {}
    pub fn launched() -> u32 {
        UP.load(core::sync::atomic::Ordering::Relaxed)
    }
    pub fn stop_all() {}
    pub fn up_mask() -> u32 {
        UP.load(core::sync::atomic::Ordering::Relaxed)
    }
}

/// The always-on sensor core: the page has none, so it is never online and its start ends at the first step.
pub mod aoc {
    use alloc::vec::Vec;
    pub struct Loader {
        pub next: usize,
    }
    impl Loader {
        pub fn begin(_out: &mut Vec<u8>) -> Option<Loader> {
            None
        }
        pub fn piece(&mut self, _get: &mut dyn FnMut(&str) -> Option<Vec<u8>>, _out: &mut Vec<u8>) -> Result<bool, ()> {
            Err(())
        }
        pub fn finish(&self, _out: &mut Vec<u8>) -> bool {
            false
        }
    }
    pub fn rails_settling(_now: u64) -> bool {
        false
    }
    pub fn rails(_out: &mut Vec<u8>) {}
    pub fn gsa_state() -> Option<u32> {
        None
    }
    pub fn online() -> bool {
        false
    }
    pub fn start_by_mailbox(_out: &mut Vec<u8>) -> bool {
        false
    }
    pub fn fresh_armed() -> bool {
        false
    }
    pub fn fresh_take_online() -> bool {
        false
    }
}

/// The secure world's sessions: none under a page.
pub mod trusty {
    pub fn aoc_start(_out: &mut alloc::vec::Vec<u8>, _wait_ms: u64) -> bool {
        false
    }
}

/// The trace system a jump from Android may leave running: no jump, no trace.
pub mod coresight {
    pub fn report(_out: &mut alloc::string::String) {}
    pub fn stop(_out: &mut alloc::string::String) {}
}

/// The power meters: none.
pub mod odpm {
    pub fn poll() {}
}

/// The power domains. The device brings its GPU to its reset before the GPU service may start (pd.rs `gpu_fresh`); the page's GPU is the browser's, which is as it should be whenever there is a page.
pub mod pd {
    #[derive(PartialEq, Clone, Copy)]
    pub enum Power {
        Leave,
        On,
    }
    pub fn gpu_fresh(_out: &mut alloc::vec::Vec<u8>, _power: Power) -> bool {
        true
    }
    pub fn gate_at_boot(_booted_for: u64, _after: u64) {}
}

/// The firmware's calls: no firmware under a page, and every word of the answer is zero.
pub mod ffa {
    pub fn smc8(_a: [u64; 8]) -> [u64; 8] {
        [0; 8]
    }
}

/// The profiler samples by a timer's interrupt: never on, on a page.
pub mod prof {
    #[derive(Clone, Copy)]
    pub struct Ctx {
        pub thread: usize,
        pub epoch: u64,
        pub base: usize,
        pub lo: usize,
        pub hi: usize,
    }
    pub fn on() -> bool {
        false
    }
    pub fn running(_c: usize, _ctx: Option<Ctx>) {}
    pub fn unseen(_t: usize, _epoch: u64) -> bool {
        false
    }
    pub fn seen(_t: usize, _epoch: u64, _base: usize, _process: &[u8], _name: alloc::vec::Vec<u8>) {}
    pub fn enter(_nr: u64, _elr: u64, _fp: u64, _lr: u64) {}
    pub fn leave() {}
}

/// The cable's transport over USB: no cable on a page, so nothing moves and nothing is taken.
pub mod ptlink {
    pub static MOVING_AT: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
    pub fn busy() -> bool {
        false
    }
    pub fn power(_on: bool) -> bool {
        false
    }
    pub fn submit(_len: usize, _act: bool, _fill: impl FnOnce(&mut [u8])) -> bool {
        false
    }
    pub fn take(_offset: usize, _cap: usize, _put: impl FnOnce(&[u8])) -> Option<(usize, bool, bool)> {
        None
    }
    /// A command waits: never, with no cable to bring one.
    pub static INBOX_FULL: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
    pub enum Payload {
        Heap(alloc::vec::Vec<u8>),
        Big(usize),
    }
    impl Payload {
        pub fn bytes(&self) -> &[u8] {
            match self {
                Payload::Heap(v) => v,
                Payload::Big(_) => &[],
            }
        }
    }
    pub struct Submitted {
        pub payload: Payload,
        pub act: bool,
    }
    pub fn hold_big(_held: bool) {}
    pub fn reply(_bytes: alloc::vec::Vec<u8>, _replied: bool, _wants_act: bool) {}
}

/// The service loop's sleep: the names its clock code reads.
pub mod idle {
    pub const TICK_SHIFT: u32 = 2;
    /// Whether the loop may sleep past its tick when dark and alone (idle.rs): the device's default.
    pub static TICKLESS: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(true);
    pub static SHALLOW: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
}

/// The power controller's register calls, which the device's clock chip sits behind: the page's clock is the browser's, read as that chip's seven fields.
pub mod acpm {
    #[link(wasm_import_module = "platform")]
    unsafe extern "C" {
        /// The browser's clock, UTC, by field: 0 second, 1 minute, 2 hour, 3 day of the week, 4 day of the month, 5 month from 1, 6 years since 2000.
        #[link_name = "civil"]
        safe fn host_civil(field: u32) -> u32;
    }
    pub const MAIN: u32 = 0;
    /// The clock chip's first field (rtc.rs `SEC`).
    const SEC: u32 = 6;
    pub fn read(_speedy: u32, _typ: u32, reg: u32) -> Result<u8, u32> {
        // WHY the range: a register below the fields or past the seventh is the chip's control, which reads as nothing here.
        Ok(if (SEC..SEC + 7).contains(&reg) { host_civil(reg - SEC) as u8 } else { 0 })
    }
    /// The browser's clock is not ferros's to set: a write is taken and changes nothing.
    pub fn write(_speedy: u32, _typ: u32, _reg: u32, _val: u8) -> Result<(), u32> {
        Ok(())
    }
    /// The clocks' rates by domain: the browser's cores run at the rate it gives them, so a rate asked is refused (1) and none is read.
    pub static ASKED: [core::sync::atomic::AtomicU32; 17] = [const { core::sync::atomic::AtomicU32::new(0) }; 17];
    pub fn dvfs_set(_domain: u32, _khz: u32) -> Result<u32, u32> {
        Err(1)
    }
    pub fn dvfs_get(_domain: u32) -> Result<u32, u32> {
        Err(1)
    }
}

/// The glass. The device's file adopts the panel from its display engine's registers; the page's glass is a buffer of the one memory (cachemap `DISPLAY_FB`) whose size the page says and which the page shows when told.
pub mod display {
    #[link(wasm_import_module = "glass")]
    unsafe extern "C" {
        /// The page's glass in pixels: 0 its width, 1 its height.
        #[link_name = "size"]
        safe fn host_size(which: u32) -> u32;
        /// The buffer at `fb` (u32 G#00RRGGBB pixels, `stride` a row) is a whole frame: the page shows it.
        #[link_name = "present"]
        safe fn host_present(fb: usize, width: u32, rows: u32, stride: u32);
    }

    /// The kernel's own painting surface (the boot ring's, checklist.rs): u32 G#00RRGGBB pixels the kernel writes directly.
    #[derive(Clone, Copy)]
    pub struct Panel {
        pub fb: usize,
        pub width: usize,
        pub rows: usize,
        pub stride: usize,
    }

    /// The page's glass in pixels, its height from bit 32 and its width below: SYS_FACTS 8 on a page (service.rs `facts`), which a program built for one sizes the panel's facts by (ferros_sys `page_glass`).
    pub fn glass() -> u64 {
        (host_size(1) as u64) << 32 | host_size(0) as u64
    }

    impl Panel {
        pub fn present_nowait(&self) {
            host_present(self.fb, self.width as u32, self.rows as u32, self.stride as u32);
        }
    }

    /// The page's glass as a panel, the same one at every call.
    pub fn adopt_once(_cntfrq: u64, _rep: &mut alloc::vec::Vec<u8>) -> Option<Panel> {
        let (width, rows) = (host_size(0) as usize, host_size(1) as usize);
        // WHY: the buffer is the display window's 32 MiB (cachemap `DISPLAY_FB`); a glass whose pixels would not fit in it gets no panel, and the boot draws nothing, instead of painting past the window.
        let fb = crate::cachemap::DISPLAY_FB;
        (width != 0 && rows != 0 && width * rows * 4 <= fb.1 - fb.0).then_some(Panel { fb: fb.0, width, rows, stride: width })
    }

    /// The display engine is the page: on whenever there is a page.
    pub fn dpu_on() -> bool {
        true
    }

    /// The buffer the glass console writes when nothing else can (glass.rs): not handed over yet, so a notice goes to the console alone.
    #[derive(Clone, Copy, PartialEq, Eq)]
    pub enum Pixels {
        Bgrx8,
        Xrgb8,
        Bgra10,
    }
    #[derive(Clone, Copy)]
    pub struct Scanned {
        pub iova: u64,
        pub width: usize,
        pub height: usize,
        pub stride: usize,
        pub pixels: Pixels,
    }
    impl Scanned {
        pub fn phys(&self, iova: u64) -> Option<u64> {
            Some(iova)
        }
        pub fn translates(&self) -> bool {
            false
        }
        pub fn arm(&self) {}
    }
    pub fn scanned() -> Option<Scanned> {
        None
    }
    /// The kernel's status words on a glass it has no checklist on: the page's boot always has its checklist, so none are drawn.
    pub fn show(_text: &[u8], _cntfrq: u64) -> alloc::vec::Vec<u8> {
        alloc::vec::Vec::new()
    }
}

/// The "Ready?" gate the device shows before it boots: a page is opened on purpose, so there is no gate, and its record says so (4: no gate).
pub mod ready {
    pub static GATE_TELEMETRY: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
    pub static GATE_HOW: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(4);
    pub static mut GATE_PRESENT: Option<alloc::vec::Vec<u8>> = None;
    pub static GATE_END_FRAMES: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
    /// Nothing of a gate is on the glass to erase.
    pub fn erase(_p: &crate::display::Panel) {}
}

/// The kernel's own restart thru the seed: no seed under a page, said in words to whoever asks.
pub mod restart {
    pub fn seed_refusal() -> Option<&'static str> {
        Some("a page has no seed to jump to: the page starts the kernel again itself")
    }
    /// The restart chord's end: the page starts the kernel again.
    pub fn restart(_stub: usize) -> ! {
        crate::platform::reboot()
    }
}

/// The install door: the one name of it the fleet session asks, the device's log as a document. The demo hands none over.
pub mod install {
    pub fn device_log_document(_n: u32) -> Result<alloc::vec::Vec<u8>, alloc::string::String> {
        Err(alloc::string::String::from("the demo build hands over no device log"))
    }
    /// The door's state: shut, always. A demo's programs come with its page.
    pub struct State;
    impl State {
        pub fn read(_store: &mut Option<crate::vault_boot::ShimStore>) -> State {
            State
        }
        pub fn open(&self) -> bool {
            false
        }
    }
}

/// The modem's file also reads the bootloader's boot text; a page has no bootloader, so no key of it is ever found.
pub mod modem {
    pub fn bootconfig_value(_text: &[u8], _key: &[u8]) -> Option<alloc::vec::Vec<u8>> {
        None
    }
    /// A page has no modem lines: every read and write of one is refused, as on a board that has none.
    pub fn line_word(_addr: usize, _write: Option<u32>) -> Option<u32> {
        None
    }
}
