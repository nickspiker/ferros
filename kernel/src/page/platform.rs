//! The page's platform: what the kernel's logic files ask of platform.rs, answered for a browser page.
//! The device's file is the board's own services (its counters, its watchdogs, the log that outlives a reset, the secure monitor, the USB path); a page has a clock and a console, and no reset to outlive, so most of these are nothing here.

#[link(wasm_import_module = "platform")]
unsafe extern "C" {
    /// Bytes of the kernel's console to the page's.
    #[link_name = "log"]
    fn host_log(at: *const u8, len: usize);
    /// The kernel ended and is started again from nothing, as the device's reset does; does not come back.
    #[link_name = "restart"]
    safe fn host_restart() -> !;
    /// A program the page carries, by name: its capsule's length, and its bytes to `to` when `room` holds them; 0 when the page has none by that name.
    #[link_name = "component"]
    fn host_component(name: *const u8, name_len: usize, to: *mut u8, room: usize) -> usize;
}

/// The device marks a result block in memory that outlives a reset; the names stand so the vault's boot report compiles, and nothing on a page reads them.
pub const RAMOOPS_RESULT: usize = 0;
pub const RESULT_MAGIC: u64 = 0x3153_6655_6F52_6546;
pub static LAST_CRUMB: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// The counter and its rate: the page's clock counts 2^20 ticks a second (machine/page.rs `ticks`).
pub fn cntpct() -> u64 {
    crate::machine::ticks()
}

pub fn cntfrq() -> u64 {
    1 << 20
}

/// The kernel's console: on the device the log that outlives a reset, here the page's console.
pub fn pstore(bytes: &[u8]) {
    unsafe { host_log(bytes.as_ptr(), bytes.len()) };
}

/// The last step reached, kept for whoever asks; the device also writes it where a reset leaves it.
pub fn crumb(c: u64) {
    LAST_CRUMB.store(c, core::sync::atomic::Ordering::Relaxed);
}

/// The notes a reset would leave behind: a page has no reset to read them after.
pub fn note(_slot: usize, _v: u64) {}

pub fn note_mmio(_v: u64) {}

pub fn mark_trail(_m: u8) {}

/// No watchdog runs on a page: nothing to pet, and no stall it would catch.
pub fn pet_watchdogs() {}

pub fn stall_check() {}

/// The device's reset: the page starts the kernel again from nothing.
pub fn reboot() -> ! {
    host_restart()
}

/// A page's kernel never meets hardware another system left running.
pub fn jumped() -> bool {
    false
}

pub fn from_android() -> bool {
    false
}

/// The panic screen's pet: no watchdog.
pub fn pet_for_panic() {}

/// The firmware's register call (a register the device's fences keep from the kernel): no such register on a page.
pub fn priv_reg(_addr: u64, _write: bool, _val: u32) -> u64 {
    0
}

/// Each core's last steps, for the device's stall report (irqarm.rs): the names stand, and nothing on a page writes them.
pub const CORE_CRUMB_N: usize = 8;
pub static CORE_CRUMBS: [[core::sync::atomic::AtomicU64; 2 * CORE_CRUMB_N + 1]; 16] = [const { [const { core::sync::atomic::AtomicU64::new(0) }; 2 * CORE_CRUMB_N + 1] }; 16];

/// What the service loop asks at its start and its end (platform.rs): the last boot's end, the marks, the cable's path, and the ways out. A page keeps nothing over a reset and has one way out, its own restart.
pub struct PreviousEnd {
    pub boot: u64,
    pub core: u64,
    pub crumb: u64,
    pub line: u64,
    pub column: u64,
    pub file: alloc::string::String,
    pub message: alloc::string::String,
    pub heap: [u64; 3],
}

pub fn previous_panic() -> Option<PreviousEnd> {
    None
}

pub fn previous_fault() -> Option<[u64; 3]> {
    None
}

/// What runs before the device's reset (the vault's lock): kept by name, and the page's restart does not call it, since the page's vault is the same file after.
pub static mut BEFORE_RESET: Option<fn()> = None;

pub fn mark(_step: u64) {}

pub fn report_exit(_exit: u8) {}

/// The USB controller's memory path as the bootloader left it: no controller, every word zero.
pub struct DmaPath {
    pub s2mpu_ctrl: u32,
    pub num_vm: usize,
    pub vm_ctrl_before: [u32; 8],
    pub vm_ctrl_after: [u32; 8],
}

pub fn open_usb_dma_path() -> DmaPath {
    DmaPath { s2mpu_ctrl: 0, num_vm: 0, vm_ctrl_before: [0; 8], vm_ctrl_after: [0; 8] }
}

pub fn close_usb_dma_path() -> DmaPath {
    open_usb_dma_path()
}

/// The cable's reply helpers: their callers are the cable's commands, which a demo leaves out, and the names stand for the imports.
pub fn append_hex(_log: &mut alloc::vec::Vec<u8>, _label: &[u8], _val: u32) {}

pub fn queue_pt_response(_out: &mut alloc::vec::Vec<u8>, _payload: &[u8]) {}

pub static RAW_REPLY: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
pub static RAW_REPLIED: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Every way out of the kernel is the page starting it again.
pub const REBOOT_MODE_RECOVERY: u32 = 0xFF;

pub fn reboot_to_bootloader() -> u64 {
    reboot()
}

pub fn reboot_to_mode(_mode: u32) -> u64 {
    reboot()
}

pub fn psci_reset() -> ! {
    reboot()
}

pub fn power_off() -> ! {
    reboot()
}

pub fn android_once() {}

/// The stall report's sources: no watchdog catches a stall on a page, so the count stays 0 and the words are never read.
pub const STALL_WORDS: usize = 6;
pub const CORE_CRUMB_LAST: usize = RAMOOPS_RESULT + 0x400;
pub static PETS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

pub fn stalls() -> u64 {
    0
}

pub fn stall_read(_prev: bool) -> [u64; STALL_WORDS] {
    [0; STALL_WORDS]
}

pub fn note_read(_slot: usize) -> u64 {
    0
}

/// A program the page carries, by its name: its signed capsule, as a device's install is handed it over the cable. None when the page has none by that name.
pub fn component(name: &str) -> Option<alloc::vec::Vec<u8>> {
    // SAFETY: the name is read for its length, and nothing is written with no room given.
    let n = unsafe { host_component(name.as_ptr(), name.len(), core::ptr::null_mut(), 0) };
    if n == 0 {
        return None;
    }
    let mut v = alloc::vec![0u8; n];
    // SAFETY: `v` holds the `n` bytes the page said.
    unsafe { host_component(name.as_ptr(), name.len(), v.as_mut_ptr(), n) };
    Some(v)
}
