//! The page's body of `crate::machine`: the same names as `device.rs`, each answered by the page that holds the kernel (the `machine` imports, tools/web-kernel/host) or by nothing where a page has nothing to do.
//! A core here is a worker of the page: all of them share one memory, each runs one thread of the kernel at a time, and none is ever interrupted, so the interrupt names do nothing and the slice timer never fires.

#[link(wasm_import_module = "machine")]
unsafe extern "C" {
    /// The page's clock in the counter's ticks.
    #[link_name = "ticks"]
    safe fn host_ticks() -> u64;
    /// The number of the worker this call runs on.
    #[link_name = "core"]
    safe fn host_core() -> u32;
    /// Every worker asleep in `nap` or `doze` wakes and looks.
    #[link_name = "wake"]
    safe fn host_wake();
    /// Worker `c` wakes and looks.
    #[link_name = "poke"]
    safe fn host_poke(c: u32);
    /// This worker asleep until woken, or `ticks` from now at the latest.
    #[link_name = "sleep"]
    safe fn host_sleep(ticks: u64);
}

/// The counter, in its own ticks.
#[inline(always)]
pub fn ticks() -> u64 {
    host_ticks()
}

/// This core, as the device's processor would name it: the worker's number in the second affinity field, where `mpidr_el1` carries a core's.
#[inline(always)]
pub fn core_name() -> u64 {
    (host_core() as u64) << 8
}

/// Nothing interrupts a worker: these four do nothing, and `irq_hold` has nothing to hand back.
#[inline(always)]
pub fn irq_open() {}

#[inline(always)]
pub fn irq_shut() {}

#[inline(always)]
pub fn irq_hold() -> u64 {
    0
}

#[inline(always)]
pub fn irq_back(_daif: u64) {}

/// Every core waiting for an event wakes and looks.
#[inline(always)]
pub fn wake() {
    host_wake()
}

/// Core `c` woken to look at its queue.
#[inline(always)]
pub fn poke(c: usize) {
    host_poke(c as u32)
}

/// Every other core woken to look at its queue: a wake of all, which this one, awake, does not feel.
#[inline(always)]
pub fn poke_others() {
    host_wake()
}

/// One shared memory with no cache of the kernel's to write back: these two do nothing.
#[inline(always)]
pub fn settle() {}

#[inline(always)]
pub fn line_out(_x: usize) {}

/// The slice timer never fires on a page (a worker runs a thread until it calls): it reads as off and takes no setting.
#[inline(always)]
pub fn slice_ctl() -> u64 {
    0
}

macro_rules! slice_ctl_into {
    ($v:ident) => {
        $v = 0
    };
}
pub(crate) use slice_ctl_into;

#[inline(always)]
pub fn slice_end() -> u64 {
    0
}

#[inline(always)]
pub fn slice_arm(_ticks: u64) {}

#[inline(always)]
pub fn slice_off() {}

/// No event stream on a page: `doze` wakes by `wake`, `poke` or its own limit.
#[inline(always)]
pub fn stream_ctl() -> u64 {
    0
}

#[inline(always)]
pub fn stream_set(_v: u64) {}

/// This core asleep until woken, or `ticks` from now at the latest.
#[inline(always)]
pub fn nap(ticks: u64) {
    host_sleep(ticks)
}

/// The same as `nap` on a page, where a wake and an interrupt are one thing.
#[inline(always)]
pub fn doze(ticks: u64) {
    host_sleep(ticks)
}

/// The 64 bytes of the line holding address `x` zeroed: the device's one instruction does the same to its cache line, and its callers step by 64.
#[inline(always)]
pub fn line_zero(x: usize) {
    unsafe { core::ptr::write_bytes((x & !63) as *mut u8, 0, 64) };
}

#[inline(always)]
pub fn line_back(_x: usize) {}
