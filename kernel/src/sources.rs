//! WHAT EACH ENTROPY SOURCE IS WORTH, measured on the device (docs/KOHI.md "The measurement verb"; ferros_sources has the document and the estimator).
//! The owner, 2026-12-08: "we just watch the line and if we get all zeros, we assume it contributes none, but if it's something like a mic and only the last few bits differ, we can assume we get some entropy but not much."
//!
//! MEASUREMENT ONLY.
//! Nothing here feeds a key: no reading taken here reaches KOHI (kohi.rs), the wairua, `fresh_secret`, the entropy syscall or any credit a draw rests on, and none of those is changed.
//! A reading goes into kohi's measure (`kohi::estimate::Estimator`, thru ferros_sources `Standing`) and nowhere else; what comes out is counts in a document a person reads (the fleet session's `sources` verb, session.rs op 7).
//!
//! THE TABLE. A source's name and family are this file's, never a caller's.
//! Standing sources, fed at reads the kernel already makes, with no new read and no new timer:
//! - the fuel gauge's six raw words, at the service loop's `gauge_poll` (family "battery");
//! - each TMU zone's temperature, at thermal.rs `poll` (family "SoC thermal");
//! - each granted interrupt line's arrival, the counter `.Lirq` already stamps at entry (`__irq_at`), at the take of its pending byte (process.rs `irq_pending_take`; family "interrupt timing").
//! Asked sources, taken when the verb asks and at no other time: the processor's timing jitter two ways, 2^13 readings each.
//! The firmware TRNG is a generator: nothing of it can be measured, so the document says only whether it answered one call.
//!
//! WHO HOLDS WHAT, and why no lock of its own.
//! - The gauge's and the zones' estimators are the service loop's alone: fed from `gauge_poll` and `thermal::poll` and read by `document`, all three on the service loop's one thread (service.rs `run`), as `GAUGE` there is kept. No lock, no cost to anyone else.
//! - The interrupt lines' estimators are under the kernel lock: `irq_pending_take` runs only under it (a syscall, or `wake_sleepers`), and `document` takes it for the copy out. WHY the kernel lock and not one of their own: the feed sits where the lock is already held, so a second lock would be a second acquire on every device interrupt for nothing.
//!   What it costs there, a reading: a linear search of `IRQS` for the line, then the estimator's 2^6 byte compares and a handful of counts over about 800 bytes of its own state; once every 2^10 readings of a line the window's close (a pass over 2^8 + 2^6 counts and one logarithm). No allocation after a line's first reading of the boot, no call out, nothing that can wait.

use alloc::string::String;
use alloc::vec::Vec;
use ferros_sources::standing::{self, Standing};
use ferros_sources::{Kind, Line, Sources, State};

use crate::platform::{cntfrq, cntpct};

const BATTERY: &str = "battery";
const THERMAL: &str = "SoC thermal";
const INTERRUPT: &str = "interrupt timing";
const PROCESSOR: &str = "processor";
const GENERATOR: &str = "firmware generator";

/// The gauge's words in the order `hsi2c::gauge::sample` reads them (`Sample::raw`).
pub const GAUGE_WORDS: usize = 6;
const GAUGE: [&str; GAUGE_WORDS] = ["gauge REP_SOC", "gauge TEMP", "gauge VCELL", "gauge CURRENT", "gauge AVG_CURRENT", "gauge AVG_VCELL"];
/// The TMU's zones in ACPM's order (acpm::TMU_ZONES).
const ZONE: [&str; crate::thermal::ZONES] = ["zone BIG", "zone MID", "zone LITTLE", "zone G3D", "zone ISP", "zone TPU", "zone AUR"];

/// Readings an asked source takes: 2^13, eight windows, the first of them never credited.
const ASKED_LOG2: u32 = 13;
/// The working set the jitter's loads land in: 1 MiB, past the L2, as KOHI's own (kohi.rs `jitter_words`).
const SPAN: usize = 1 << 20;

/// The service loop's own estimators.
struct Own {
    gauge: [Standing; GAUGE_WORDS],
    zone: [Standing; crate::thermal::ZONES],
}
static mut OWN: Own = Own { gauge: [const { Standing::new() }; GAUGE_WORDS], zone: [const { Standing::new() }; crate::thermal::ZONES] };

fn own() -> &'static mut Own {
    // SAFETY: only the service loop's thread reaches this (module docs): `gauge`, `zone` and `document` are called from its pass and nowhere else.
    unsafe { &mut *&raw mut OWN }
}

/// The interrupt lines' estimators, one a line of `IRQS` in its order; empty until the first interrupt of the boot is taken. Under the kernel lock.
static mut LINES: Vec<Standing> = Vec::new();

/// The gauge's raw words as one `gauge_poll` read them. On the service loop.
pub fn gauge(raw: &[u16; GAUGE_WORDS]) {
    let at = cntpct();
    for (s, w) in own().gauge.iter_mut().zip(raw) {
        s.feed(*w as u64, at);
    }
}

/// One TMU zone's temperature as `thermal::poll` read it. On the service loop.
/// `i` is `poll`'s own loop index over `0..ZONES`, the array's length.
pub fn zone(i: usize, celsius: u8) {
    own().zone[i].feed(celsius as u64, cntpct());
}

/// A granted line's interrupt taken: `at` is the counter `.Lirq` stamped at its entry. Under the kernel lock (`irq_pending_take`).
pub fn irq(intid: u32, at: u64) {
    // WHY the early return: an INTID outside `IRQS` has no line and so no estimator (`irq_stamp` reads the same case as "no line"). PROOF it is needed: the index below is the line's place in `IRQS`.
    let Some(i) = crate::process::IRQS.iter().position(|l| l.intid == intid) else { return };
    // SAFETY: under the kernel lock, one core at a time.
    let lines = unsafe { &mut *&raw mut LINES };
    if lines.is_empty() {
        // Once a boot. WHY try_reserve: with no room for the estimators the lines go unmeasured and the kernel goes on; a plain allocation that failed here would stop the device inside an interrupt's wake.
        if lines.try_reserve_exact(crate::process::IRQS.len()).is_err() {
            return;
        }
        lines.resize_with(crate::process::IRQS.len(), Standing::new);
    }
    // `i` is under `IRQS.len()`, which is `lines.len()` from here on.
    lines[i].feed(at, at);
}

fn refused(name: &str, family: &str, kind: Kind) -> Line {
    Line { name: String::from(name), family: String::from(family), kind, state: State::Refused, readings: 0, windows: 0, measured_q16: 0, credited_bits: 0, over_microseconds: 0, bytes: None, healthy: None }
}

/// The processor's jitter as KOHI reads it, before its parity fold: the cycle counter's whole delta around 4 loads (kohi.rs `jitter_deltas`).
fn jitter_cycles(scratch: &mut [u8], hz: u64) -> Line {
    const NAME: &str = "cycle counter around 4 loads";
    let mut s = Standing::new();
    if !crate::kohi::jitter_deltas(scratch, 1 << ASKED_LOG2, |dt| s.feed(dt, cntpct())) {
        return refused(NAME, PROCESSOR, Kind::Asked);
    }
    s.line(NAME, PROCESSOR, Kind::Asked, hz)
}

/// The processor's jitter as the kohi crate reads it (`kohi::jitter::gather`'s shape): the system counter after 2^5 touches of the working set, each landing where the counter's last value sent it.
/// The system counter ticks far slower than the cycle counter, which is the reason to measure both.
fn jitter_counter(scratch: &mut [u8], hz: u64) -> Line {
    let mask = scratch.len() - 1;
    let mut s = Standing::new();
    let mut at = cntpct() as usize;
    for _ in 0..1usize << ASKED_LOG2 {
        for _ in 0..1 << 5 {
            // WHY wrapping: a step thru the working set mod its size, an index scrambler as kohi's own; the mask keeps it inside, and `scratch` is a power of two bytes (`SPAN`).
            at = at.wrapping_mul(2_654_435_769).wrapping_add(cntpct() as usize) & mask;
            scratch[at] = scratch[at].wrapping_add(1);
        }
        let now = cntpct();
        s.feed(now, now);
    }
    core::hint::black_box(&scratch);
    s.line("system counter around 2^5 touches", PROCESSOR, Kind::Asked, hz)
}

/// The firmware TRNG: one call, A#192 bits, about a millisecond on a cold boot (kohi.rs `trng_words`), and what it read overwritten.
/// A generator, so nothing is measured: whether it answered, and KOHI's own verdict on it from this power session's gather where there is one.
/// Never asked on a session jumped from Android: its words there are the hv's pool, which KOHI's gather waits for, and a call into the firmware after a jump hung (kohi.rs).
fn trng(hz: u64) -> Line {
    let healthy = crate::wairua::peek().filter(|k| k.1[0].present).map(|k| k.1[0].ok());
    let mut line = Line { healthy, ..refused("firmware TRNG", GENERATOR, Kind::Generator) };
    if crate::platform::from_android() {
        line.state = State::NotAsked;
        return line;
    }
    let mut words = [0u64; 3];
    let t0 = cntpct();
    let ok = crate::kohi::trng_words(&mut words);
    // WHY wrapping: two reads of one counter, the second after the first; as everywhere a span of it is taken in this kernel.
    line.over_microseconds = standing::microseconds(cntpct().wrapping_sub(t0), hz);
    for w in words.iter_mut() {
        // SAFETY: a word of this frame's own array; written volatile so the overwrite is not optimised away.
        unsafe { core::ptr::write_volatile(w, 0) };
    }
    if ok {
        line.state = State::Answered;
        line.bytes = Some(core::mem::size_of_val(&words) as u64);
    }
    line
}

/// The `device_sources` document: every standing source as it stands, the asked ones taken now.
/// On the service loop only (session.rs `step`), off the kernel lock but for the interrupt lines' copy.
/// What an ask costs the service loop: the two jitter gathers (2^13 readings each: 2^15 and 2^18 loads into the working set, some tens of milliseconds together, not measured on a device), one call into the firmware, and 1 MiB of the kernel heap for as long.
#[cfg_attr(shim_handoff, allow(dead_code))]
pub fn document() -> Result<Vec<u8>, String> {
    let hz = cntfrq();
    let mut lines = Vec::new();
    let o = own();
    for (s, name) in o.gauge.iter().zip(GAUGE) {
        lines.push(s.line(name, BATTERY, Kind::Standing, hz));
    }
    for (s, name) in o.zone.iter().zip(ZONE) {
        lines.push(s.line(name, THERMAL, Kind::Standing, hz));
    }
    let irqs = crate::process::with_lock(|| {
        // SAFETY: under the kernel lock, as `irq` is.
        let held = unsafe { &*&raw const LINES };
        let silent = Standing::new();
        let mut out = Vec::new();
        for (i, l) in crate::process::IRQS.iter().enumerate() {
            // Before the boot's first interrupt there are no estimators: every line reads silent. After it there is one a line (`irq`), so `i` is in range.
            let s = if held.is_empty() { &silent } else { &held[i] };
            out.push(s.line(&alloc::format!("irq {}", l.name), INTERRUPT, Kind::Standing, hz));
        }
        out
    });
    lines.extend(irqs);
    let mut scratch: Vec<u8> = Vec::new();
    // WHY try_reserve: with no megabyte to spare the jitter is said refused and the rest of the document still answers.
    if scratch.try_reserve_exact(SPAN).is_ok() {
        scratch.resize(SPAN, 0);
        lines.push(jitter_cycles(&mut scratch, hz));
        lines.push(jitter_counter(&mut scratch, hz));
    } else {
        lines.push(refused("cycle counter around 4 loads", PROCESSOR, Kind::Asked));
        lines.push(refused("system counter around 2^5 touches", PROCESSOR, Kind::Asked));
    }
    drop(scratch);
    lines.push(trng(hz));
    let s = Sources { kernel: Some(crate::update::COMMIT), up_microseconds: standing::microseconds(cntpct(), hz), window_log2: standing::WINDOW, derate_log2: standing::DERATE, lines };
    let time = match crate::settings::eagle_now() {
        0 => None,
        t => Some(t),
    };
    ferros_sources::document(&s, time)
}
