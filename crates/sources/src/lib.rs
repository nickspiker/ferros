//! WHAT EACH ENTROPY SOURCE IS WORTH, as measured on the device (docs/KOHI.md "The measurement verb").
//! The owner, 2026-12-08: "we just watch the line and if we get all zeros, we assume it contributes none, but if it's something like a mic and only the last few bits differ, we can assume we get some entropy but not much."
//!
//! MEASUREMENT ONLY.
//! Nothing here feeds a key, a pool or a credit anything draws on: the kernel's KOHI, the wairua, `fresh_secret` and the entropy syscall are as they were.
//! The numbers are what kohi's measure (`kohi::estimate`) says of readings the kernel already takes, kept so a person can read them off a production build.
//!
//! - This file: the `device_sources` document, the answer of the fleet session's `sources` verb (ferros_session `verbs`), written by the kernel and read by the bridge.
//! - [`standing`] (the `measure` feature, the kernel's): one source's estimator with the counts the document needs.
//!
//! The document is one complete VSF file: a head section `device_sources` and one `source` section a source, every value typed.
//! A source's name and family are the kernel's own table's, never a caller's.
#![no_std]

extern crate alloc;

#[cfg(any(test, feature = "measure"))]
pub mod standing;

#[cfg(test)]
mod tests;

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use vsf::schema::{SectionBuilder, SectionSchema, TypeConstraint};
use vsf::{VsfBuilder, VsfType};

/// The document's head section.
pub const SECTION: &str = "device_sources";
/// One source's section.
pub const SOURCE: &str = "source";

/// What kohi's `Rule::KEY` asks, said here so a reader of the document needs no kohi: 2^9 bits in all, from 2 families holding 2^6 bits each.
/// A test holds these to kohi's own.
pub const KEY_BITS: u64 = 1 << 9;
pub const KEY_FAMILIES: u64 = 1 << 1;
pub const KEY_EACH: u64 = 1 << 6;

const KERNEL: &str = "kernel";
const UP: &str = "up_microseconds";
const WINDOW: &str = "window_log2";
const DERATE: &str = "derate_log2";

const NAME: &str = "name";
const FAMILY: &str = "family";
const KIND: &str = "kind";
const STATE: &str = "state";
const READINGS: &str = "readings";
const WINDOWS: &str = "windows";
const MEASURED: &str = "measured_q16";
const CREDITED: &str = "credited_bits";
const OVER: &str = "over_microseconds";
const BYTES: &str = "bytes";
const HEALTHY: &str = "healthy";

fn head_schema() -> SectionSchema {
    SectionSchema::new(SECTION).field(KERNEL, TypeConstraint::ShaHash).field(UP, TypeConstraint::AnyUnsigned).field(WINDOW, TypeConstraint::AnyUnsigned).field(DERATE, TypeConstraint::AnyUnsigned)
}

fn source_schema() -> SectionSchema {
    SectionSchema::new(SOURCE)
        .field(NAME, TypeConstraint::AsciiText)
        .field(FAMILY, TypeConstraint::AsciiText)
        .field(KIND, TypeConstraint::AnyUnsigned)
        .field(STATE, TypeConstraint::AnyUnsigned)
        .field(READINGS, TypeConstraint::AnyUnsigned)
        .field(WINDOWS, TypeConstraint::AnyUnsigned)
        .field(MEASURED, TypeConstraint::AnyUnsigned)
        .field(CREDITED, TypeConstraint::AnyUnsigned)
        .field(OVER, TypeConstraint::AnyUnsigned)
        .field(BYTES, TypeConstraint::AnyUnsigned)
        .field(HEALTHY, TypeConstraint::AnyUnsigned)
}

/// How a source's readings were come by. The number is the document's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Readings the kernel takes anyway, measured as they come since boot.
    Standing = 0,
    /// Readings taken for this ask and no other time.
    Asked = 1,
    /// A generator's output: it looks perfect whatever seeded it, so nothing of it is measured; only whether it answered.
    Generator = 2,
}

/// What a source showed. The number is the document's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// No reading has come.
    Silent = 0,
    /// Readings have come, and no whole window of them yet: nothing is measured.
    Filling = 1,
    /// The last whole window is measured.
    Measured = 2,
    /// The last whole window was one value thruout: a dead line.
    Stuck = 3,
    /// A generator that answered.
    Answered = 4,
    /// A generator that refused, or readings that could not be taken (no memory for the work, a counter that does not run).
    Refused = 5,
    /// A generator not asked: asking would spend what something else waits for.
    NotAsked = 6,
}

impl Kind {
    fn of(v: u64) -> Option<Self> {
        [Kind::Standing, Kind::Asked, Kind::Generator].into_iter().find(|k| *k as u64 == v)
    }
    pub fn words(self) -> &'static str {
        match self {
            Kind::Standing => "standing",
            Kind::Asked => "asked",
            Kind::Generator => "generator",
        }
    }
}

impl State {
    fn of(v: u64) -> Option<Self> {
        [State::Silent, State::Filling, State::Measured, State::Stuck, State::Answered, State::Refused, State::NotAsked].into_iter().find(|s| *s as u64 == v)
    }
    pub fn words(self) -> &'static str {
        match self {
            State::Silent => "silent",
            State::Filling => "filling",
            State::Measured => "measured",
            State::Stuck => "stuck",
            State::Answered => "answered",
            State::Refused => "refused",
            State::NotAsked => "not asked",
        }
    }
}

/// One source as the document says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub name: String,
    /// What the source shares its noise with: two sources of one family are one egg.
    pub family: String,
    pub kind: Kind,
    pub state: State,
    /// Readings taken so far.
    pub readings: u64,
    /// Whole windows of them (2^`window_log2` readings a window).
    pub windows: u64,
    /// The last whole window's measure, bits a reading in Q16, before the derating.
    pub measured_q16: u64,
    /// The credit kohi's pool would have given it for every window since the first, whole bits (the measure derated by 2^`derate_log2`; the first window is never credited).
    pub credited_bits: u64,
    /// The time the readings span, from the first to the last, microseconds; for a generator, how long the ask took.
    pub over_microseconds: u64,
    /// A generator's bytes answered.
    pub bytes: Option<u64>,
    /// A generator's verdict from the kernel's own health tests, where the kernel holds one from this power session (KOHI's, of the wairua's gather).
    pub healthy: Option<bool>,
}

/// A device's sources.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sources {
    /// The running kernel's commit.
    pub kernel: Option<[u8; 20]>,
    /// Since the kernel started its counter, microseconds.
    pub up_microseconds: u64,
    /// log2 of the readings a window (kohi's `WINDOW_LOG2`).
    pub window_log2: u64,
    /// log2 of the part of the measure credited (kohi's `DERATE_LOG2`).
    pub derate_log2: u64,
    pub lines: Vec<Line>,
}

/// What the families hold together, as kohi's report counts them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tally {
    /// Every source's credit together, bits.
    pub bits: u64,
    /// Families holding `each` bits or more.
    pub families: u64,
}

impl Sources {
    /// The credit in all, and how many families hold `each` bits or more: what kohi's rule would look at.
    /// A family is counted at its first source with every source of its name summed, as kohi's `report_for` does.
    /// The sums are of whole bits a source, where kohi sums Q16 and then drops the fraction: this reads under kohi's by less than a bit a source, never over.
    pub fn tally(&self, each: u64) -> Tally {
        let bits = self.lines.iter().map(|l| l.credited_bits).sum();
        let mut families = 0;
        for (i, l) in self.lines.iter().enumerate() {
            if self.lines[..i].iter().any(|e| e.family == l.family) {
                continue;
            }
            let held: u64 = self.lines.iter().filter(|e| e.family == l.family).map(|e| e.credited_bits).sum();
            if held >= each {
                families += 1;
            }
        }
        Tally { bits, families }
    }

    /// Whether kohi's `Rule::KEY` would be met by what the standing and asked sources earned.
    pub fn meets_key(&self) -> bool {
        let t = self.tally(KEY_EACH);
        t.bits >= KEY_BITS && t.families >= KEY_FAMILIES
    }
}

fn uint(v: u64) -> VsfType {
    VsfType::u(v as usize, false)
}

fn text(s: &str) -> Result<VsfType, String> {
    vsf::Ascii::new(s).map(VsfType::a).map_err(|e| e.to_string())
}

/// The document. `time` is its creation time in Eagle oscillations, None before the device has read its clock.
pub fn document(s: &Sources, time: Option<i64>) -> Result<Vec<u8>, String> {
    let fmt = |e: vsf::schema::ValidationError| e.to_string();
    let mut head = head_schema().build().set(UP, uint(s.up_microseconds)).map_err(fmt)?.set(WINDOW, uint(s.window_log2)).map_err(fmt)?.set(DERATE, uint(s.derate_log2)).map_err(fmt)?;
    if let Some(k) = s.kernel {
        head = head.set(KERNEL, VsfType::hs(k.to_vec())).map_err(fmt)?;
    }
    let mut doc = VsfBuilder::new();
    if let Some(t) = time {
        doc = doc.creation_time_oscillations(t);
    }
    doc = doc.provenance_only().add_unboxed(SECTION, head.encode().map_err(fmt)?);
    for l in &s.lines {
        let mut b = source_schema()
            .build()
            .set(NAME, text(&l.name)?)
            .map_err(fmt)?
            .set(FAMILY, text(&l.family)?)
            .map_err(fmt)?
            .set(KIND, uint(l.kind as u64))
            .map_err(fmt)?
            .set(STATE, uint(l.state as u64))
            .map_err(fmt)?
            .set(READINGS, uint(l.readings))
            .map_err(fmt)?
            .set(WINDOWS, uint(l.windows))
            .map_err(fmt)?
            .set(MEASURED, uint(l.measured_q16))
            .map_err(fmt)?
            .set(CREDITED, uint(l.credited_bits))
            .map_err(fmt)?
            .set(OVER, uint(l.over_microseconds))
            .map_err(fmt)?;
        if let Some(n) = l.bytes {
            b = b.set(BYTES, uint(n)).map_err(fmt)?;
        }
        if let Some(h) = l.healthy {
            b = b.set(HEALTHY, uint(h as u64)).map_err(fmt)?;
        }
        doc = doc.add_unboxed(SOURCE, b.encode().map_err(fmt)?);
    }
    doc.build()
}

/// A sources document verified by its provenance hash and read.
/// A source whose kind or state this reader does not know is an error, never a guess.
pub fn read(doc: &[u8]) -> Result<Sources, String> {
    let (h, _) = vsf::verification::read_verified(doc, None)?;
    let first = h.fields.first().ok_or("a document with no section")?;
    if first.name != SECTION {
        return Err(alloc::format!("a `{}` document, not a device's sources", first.name));
    }
    let mut out: Option<Sources> = None;
    for f in &h.fields {
        // WHY checked: the range is the document's own, from the wire; a sum that wraps would pass the bound check. PROOF it is needed: the slice below indexes the document by it.
        let end = f.offset_bytes.checked_add(f.size_bytes).filter(|&e| e <= doc.len()).ok_or("a section outside the document")?;
        let body = &doc[f.offset_bytes..end];
        if f.name == SECTION {
            if out.is_some() {
                return Err("a document with two heads".to_string());
            }
            let s = SectionBuilder::parse(head_schema(), body).map_err(|e| e.to_string())?;
            let num = |n: &str| s.get_value::<u64>(n).map_err(|_| alloc::format!("the head has no `{n}`"));
            // WHY the bound: the two are logarithms off the wire that a reader shifts by (2^n readings a window); one of 64 or more is no size of a u64. PROOF it is needed: a shift by it panics in a checked build and wraps in another.
            let log2 = |n: &str| num(n).and_then(|v| if v < 64 { Ok(v) } else { Err(alloc::format!("the head's `{n}` is no logarithm of a count")) });
            out = Some(Sources {
                kernel: s.get_value::<Vec<u8>>(KERNEL).ok().and_then(|k| k.as_slice().try_into().ok()),
                up_microseconds: num(UP)?,
                window_log2: log2(WINDOW)?,
                derate_log2: log2(DERATE)?,
                lines: Vec::new(),
            });
        } else if f.name == SOURCE {
            let s = SectionBuilder::parse(source_schema(), body).map_err(|e| e.to_string())?;
            let num = |n: &str| s.get_value::<u64>(n).map_err(|_| alloc::format!("a source has no `{n}`"));
            let word = |n: &str| s.get_value::<String>(n).map_err(|_| alloc::format!("a source has no `{n}`"));
            let line = Line {
                name: word(NAME)?,
                family: word(FAMILY)?,
                kind: Kind::of(num(KIND)?).ok_or("a source of a kind this reader does not know")?,
                state: State::of(num(STATE)?).ok_or("a source in a state this reader does not know")?,
                readings: num(READINGS)?,
                windows: num(WINDOWS)?,
                measured_q16: num(MEASURED)?,
                credited_bits: num(CREDITED)?,
                over_microseconds: num(OVER)?,
                bytes: s.get_value::<u64>(BYTES).ok(),
                healthy: s.get_value::<u64>(HEALTHY).ok().map(|v| v != 0),
            };
            // The head is the first section (checked above), so it is read before any source.
            out.as_mut().ok_or("a source before the head")?.lines.push(line);
        } else {
            return Err(alloc::format!("a `{}` section in a device's sources", f.name));
        }
    }
    out.ok_or_else(|| "a document with no head".to_string())
}
