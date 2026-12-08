//! ONE SOURCE'S STANDING ESTIMATOR: kohi's measure (`kohi::estimate::Estimator`) with the counts the document needs beside it.
//! Measurement only: a reading goes into the estimator and nowhere else; no hash, no pool, no key.
//!
//! What a reading costs (`feed`): the estimator's 2^6 byte compares against its ring of the last symbols, three stores and four counts; and once every 2^10 readings the window's close, a pass over 2^8 + 2^6 counts, one logarithm and the counts' clearing (640 bytes).
//! It holds about 800 bytes and never allocates, so it can stand in a `static` and be fed under a lock.

use crate::{Kind, Line, State};
use alloc::string::String;
use kohi::estimate::{Estimator, DERATE_LOG2, WINDOW_LOG2};

/// log2 of the readings a window, and of the part of the measure credited: kohi's own, for the document's head.
pub const WINDOW: u64 = WINDOW_LOG2 as u64;
pub const DERATE: u64 = DERATE_LOG2 as u64;

pub struct Standing {
    estimator: Estimator,
    readings: u64,
    /// What kohi's pool would have credited for every window so far, bits in Q16.
    credit_q16: u64,
    /// The counter at the first reading and at the last.
    first: u64,
    last: u64,
}

impl Default for Standing {
    fn default() -> Self {
        Self::new()
    }
}

impl Standing {
    pub const fn new() -> Self {
        Self { estimator: Estimator::new(), readings: 0, credit_q16: 0, first: 0, last: 0 }
    }

    /// One reading, taken when the counter read `at`.
    pub fn feed(&mut self, reading: u64, at: u64) {
        if self.readings == 0 {
            self.first = at;
        }
        self.last = at;
        self.readings += 1;
        self.credit_q16 += self.estimator.feed(reading);
    }

    pub fn readings(&self) -> u64 {
        self.readings
    }

    /// The source as the document says it. `hz` is the counter's ticks a second, the hardware's own word and never 0.
    pub fn line(&self, name: &str, family: &str, kind: Kind, hz: u64) -> Line {
        let windows = self.readings >> WINDOW_LOG2;
        let state = if self.readings == 0 {
            State::Silent
        } else if windows == 0 {
            State::Filling
        } else if self.estimator.stuck {
            State::Stuck
        } else {
            State::Measured
        };
        Line {
            name: String::from(name),
            family: String::from(family),
            kind,
            state,
            readings: self.readings,
            windows,
            measured_q16: self.estimator.last_q16 as u64,
            credited_bits: self.credit_q16 >> 16,
            // WHY wrapping: the two are counter reads handed in by the caller, the last never before the first on one counter; a pair that ever came the other way round must read as a nonsense span in a report, not stop the kernel that builds it.
            // PROOF it is needed: this runs in the kernel's service loop, where a subtraction that panics takes the device down.
            over_microseconds: microseconds(self.last.wrapping_sub(self.first), hz),
            bytes: None,
            healthy: None,
        }
    }
}

/// Counter ticks as microseconds, the whole seconds and the rest apart so that days of ticks times a million never leave a u64.
pub fn microseconds(ticks: u64, hz: u64) -> u64 {
    (ticks / hz) * 1_000_000 + (ticks % hz) * 1_000_000 / hz
}
