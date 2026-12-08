//! Time from the generic counter (monotonic) and the kernel's Eagle base in the preferences block (Eagle time, once the kernel has read the PMIC's clock).

use core::time::Duration;

use crate::sys;

const NANOS: u128 = 1_000_000_000;

/// The counter's rate.
#[inline]
pub fn hz() -> u64 {
    sys::freq()
}

/// Counter ticks now.
#[inline]
pub fn now() -> u64 {
    sys::now()
}

/// A duration in counter ticks, saturating.
pub fn ticks(d: Duration) -> u64 {
    let hz = hz() as u128;
    let t = d.as_secs() as u128 * hz + d.subsec_nanos() as u128 * hz / NANOS;
    t.min(u64::MAX as u128) as u64
}

/// Counter ticks as a duration.
pub fn duration(t: u64) -> Duration {
    let hz = hz();
    Duration::new(t / hz, ((t % hz) as u128 * NANOS / hz as u128) as u32)
}

/// Park this thread until the counter reaches `deadline` (a deadline already passed is a yield).
pub fn sleep_until(deadline: u64) {
    sys::svc(sys::nr::SLEEP, deadline, 0, 0, 0, 0);
}

/// Eagle time now as (Eagle seconds, since 1969-07-20 20:17:40 UTC, and nanoseconds into the second), None until the kernel has read the clock.
/// The read of the kernel's time anchor in the grants page (ferros_tz `anchor` is the definition, its proof and its host tests; this crate is under std and takes no crate but core, so the read is written out here and must stay the same): `AUX` at arc offset G#FA4 (the remainder in bits 0 to 11, the shift in bits 12 to 16, the generation above, odd while the kernel writes; 0 = no clock), the multiplier at G#FA8, the base at G#FD0.
/// Eagle oscillations = remainder + the high 64 bits of (((counter - base) << shift) × multiplier): no division by anything but a constant, no syscall.
pub fn eagle() -> Option<(u64, u32)> {
    use core::sync::atomic::{Ordering, fence};
    /// Eagle time's oscillations in one second (vsf's `OSCILLATIONS_PER_SECOND`).
    const OPS: u64 = 1_420_407_826;
    let arc = sys::arc_base();
    let aux = || unsafe { core::ptr::read_volatile((arc + 0xFA4) as *const u32) };
    let osc = loop {
        let x = aux();
        if x == 0 {
            return None;
        }
        fence(Ordering::Acquire);
        if x >> 17 & 1 == 0 {
            let multiplier = unsafe { core::ptr::read_volatile((arc + 0xFA8) as *const u64) };
            let base = unsafe { core::ptr::read_volatile((arc + 0xFD0) as *const u64) };
            let t = now();
            fence(Ordering::Acquire);
            if aux() == x {
                // WHY the wrapping subtraction: the base is the counter's value at the Eagle epoch, kept modulo 2^64; the difference of two counter values is modular by its nature (ferros_tz anchor `Anchor::at`, where the product's bound is proved).
                break (((t.wrapping_sub(base) << (x >> 12 & 31)) as u128 * multiplier as u128) >> 64) as u64 + (x & 0xFFF) as u64;
            }
        }
        core::hint::spin_loop();
    };
    // Both divisions are by a constant, which the compiler makes multiplies; the oscillations into a second are below 2^31, so their product with 10^9 is inside 64 bits.
    Some((osc / OPS, ((osc % OPS) * NANOS as u64 / OPS) as u32))
}
