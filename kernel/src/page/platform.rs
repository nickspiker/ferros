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
