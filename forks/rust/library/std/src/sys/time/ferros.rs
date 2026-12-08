//! `Instant` from the generic counter; `SystemTime` is Eagle time, the duration since the Eagle epoch (1969-07-20 20:17:40 UTC), from the kernel's Eagle base once it has read the PMIC's clock.
//! Rust's API names one other instant, `UNIX_EPOCH`, and it is that instant as Eagle time: the only place this target says where 1970 falls, and only because std's interface defines the constant.
//! Until the clock is read, `now` is `UNIX_EPOCH` plus the time since the counter started (a device whose clock is not yet set says what a box without an RTC says), so a program's `duration_since(UNIX_EPOCH)` never fails for want of a clock.

use crate::time::Duration;

#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Debug, Hash)]
pub struct Instant(Duration);

#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Debug, Hash)]
pub struct SystemTime(Duration);

/// 1970-01-01 00:00:00 UTC as Eagle time: 164 days and 13340 seconds after the Eagle epoch (ferros_tz `eagle_from_civil(1970, 1, 1, 0, 0, 0)`, tested there).
pub const UNIX_EPOCH: SystemTime = SystemTime(Duration::from_secs(164 * 86_400 + 13_340));

impl Instant {
    pub fn now() -> Instant {
        Instant(ferros_rt::time::duration(ferros_rt::time::now()))
    }

    pub fn checked_sub_instant(&self, other: &Instant) -> Option<Duration> {
        self.0.checked_sub(other.0)
    }

    pub fn checked_add_duration(&self, other: &Duration) -> Option<Instant> {
        Some(Instant(self.0.checked_add(*other)?))
    }

    pub fn checked_sub_duration(&self, other: &Duration) -> Option<Instant> {
        Some(Instant(self.0.checked_sub(*other)?))
    }
}

impl SystemTime {
    pub const MAX: SystemTime = SystemTime(Duration::MAX);

    pub const MIN: SystemTime = SystemTime(Duration::ZERO);

    pub fn now() -> SystemTime {
        match ferros_rt::time::eagle() {
            Some((secs, nanos)) => SystemTime(Duration::new(secs, nanos)),
            None => SystemTime(UNIX_EPOCH.0 + ferros_rt::time::duration(ferros_rt::time::now())),
        }
    }

    pub fn sub_time(&self, other: &SystemTime) -> Result<Duration, Duration> {
        self.0.checked_sub(other.0).ok_or_else(|| other.0 - self.0)
    }

    pub fn checked_add_duration(&self, other: &Duration) -> Option<SystemTime> {
        Some(SystemTime(self.0.checked_add(*other)?))
    }

    pub fn checked_sub_duration(&self, other: &Duration) -> Option<SystemTime> {
        Some(SystemTime(self.0.checked_sub(*other)?))
    }
}
