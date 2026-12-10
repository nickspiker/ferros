//! The census as one complete VSF document (header, Eagle time, provenance hash), the kernel's typed answer where `diag frames` and `diag arcs` were text for the development bridge.
//!
//! Section `census`: the frame's size, the device's facts, and nested in order:
//! - `bank`: a run of DRAM, [start, end), in address order. The cells of the picture are the banks' frames in that order, cell 0 the first frame of bank 0.
//! - `process`: a process alive at the snapshot: its name as the kernel holds it when that is ASCII (a system program's always is), and for a kist its thing (`ht`, ferros_thing `kist`), by which the reader names it from the person's own list (a kist's name may be any text, which the kernel's VSF does not encode: it has no text tables).
//! - `run`: so many cells in a row held alike: their class, and for a class a process holds, which process (its place among the `process` sections, from 0).
//! The runs cover every cell once, in order.
//! Every count a process's memory comes to is a sum over the runs, so the list under the picture and the picture cannot disagree.

use alloc::string::String;
use alloc::vec::Vec;
use vsf::schema::{SectionBuilder, SectionSchema, TypeConstraint};
use vsf::{VsfSection, VsfType};

/// Who holds a cell.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Class {
    /// A frame of the pool nobody holds.
    Free = 0,
    /// The kernel's own: its image, stack and heap, and the frames of the pool it keeps (the frames' tables, the windows' tables, its heap's growth, the fences' tables, the blank frame).
    Kernel = 1,
    /// A process's arc: its code, stack and heap.
    Arc = 2,
    /// A window's surface.
    Surface = 3,
    /// A puck's square.
    Puck = 4,
    /// A GPU block a process holds, or a frame of the GPU service's own.
    Gpu = 5,
    /// The camera driver's run.
    Camera = 6,
    /// Memory shared between processes: a server's pool, a mailbox.
    Shared = 7,
    /// A fixed region a system program was given at its start (the display's buffers, the USB driver's, the GPU's and the modem's shared memory, the audio rings).
    System = 8,
    /// DRAM that is not ferros's to use: firmware, the secure world, a carve-out. Never read.
    Reserved = 9,
    /// A frame given back, waiting to be wiped.
    Returning = 10,
    /// A frame held out of the pool after a jump from Android.
    Held = 11,
}

impl Class {
    pub const ALL: [Class; 12] = [Class::Free, Class::Kernel, Class::Arc, Class::Surface, Class::Puck, Class::Gpu, Class::Camera, Class::Shared, Class::System, Class::Reserved, Class::Returning, Class::Held];
    /// The class a document's number names, None for one this reader does not know.
    pub fn of(n: u64) -> Option<Class> {
        Class::ALL.iter().copied().find(|c| *c as u64 == n)
    }
}

/// So many cells in a row held alike.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Run {
    pub cells: u64,
    pub class: Class,
    /// The process that holds them (its place in `Census::processes`), None for a class no process holds or a holder that has ended.
    pub owner: Option<u64>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Process {
    /// The kernel's name for it, None when that is not ASCII.
    pub name: Option<String>,
    /// A kist's thing, None for a process that is no kist.
    pub thing: Option<[u8; 32]>,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Census {
    /// A cell's bytes (the kernel's frame, 2 MiB).
    pub frame: u64,
    /// The commit the kernel was built from (git SHA-1), None for a development build that named none.
    pub commit: Option<[u8; 20]>,
    /// The boot slot (0 a, 1 b), None when it is not known.
    pub slot: Option<u8>,
    /// This boot's number in the flash log.
    pub boot: u64,
    /// Nanoseconds the device's counter has run (from the SoC's reset).
    pub uptime_ns: u64,
    pub banks: Vec<(u64, u64)>,
    pub processes: Vec<Process>,
    pub runs: Vec<Run>,
}

impl Census {
    /// Cells in all: the banks' frames.
    pub fn cells(&self) -> u64 {
        self.banks.iter().map(|&(lo, hi)| (hi - lo) / self.frame).sum()
    }
    /// The address of cell `c`'s first byte, None past the last cell.
    pub fn address(&self, c: u64) -> Option<u64> {
        let mut k = c;
        for &(lo, hi) in &self.banks {
            let n = (hi - lo) / self.frame;
            if k < n {
                return Some(lo + k * self.frame);
            }
            k -= n;
        }
        None
    }
    /// The run cell `c` lies in, None past the last cell.
    pub fn run_of(&self, c: u64) -> Option<&Run> {
        let mut k = c;
        for r in &self.runs {
            if k < r.cells {
                return Some(r);
            }
            k -= r.cells;
        }
        None
    }
    /// Cells of `class`, held by `owner` when one is named (any holder's, and no one's, for None).
    pub fn count(&self, class: Class, owner: Option<u64>) -> u64 {
        self.runs.iter().filter(|r| r.class == class && (owner.is_none() || r.owner == owner)).map(|r| r.cells).sum()
    }
    /// Cells as runs: equal neighbours joined. The kernel's writer, and the test's.
    pub fn runs_of(cells: impl Iterator<Item = (Class, Option<u64>)>) -> Vec<Run> {
        let mut runs: Vec<Run> = Vec::new();
        for (class, owner) in cells {
            match runs.last_mut() {
                Some(r) if r.class == class && r.owner == owner => r.cells += 1,
                _ => runs.push(Run { cells: 1, class, owner }),
            }
        }
        runs
    }
}

fn bank_schema() -> SectionSchema {
    SectionSchema::new("bank").field("start", TypeConstraint::AnyUnsigned).field("end", TypeConstraint::AnyUnsigned)
}
fn process_schema() -> SectionSchema {
    SectionSchema::new("process").field("name", TypeConstraint::AsciiText).field("thing", TypeConstraint::Thing)
}
fn run_schema() -> SectionSchema {
    SectionSchema::new("run").field("cells", TypeConstraint::AnyUnsigned).field("class", TypeConstraint::AnyUnsigned).field("owner", TypeConstraint::AnyUnsigned)
}
fn schema() -> SectionSchema {
    SectionSchema::new("census")
        .field("frame", TypeConstraint::AnyUnsigned)
        .field("commit", TypeConstraint::ShaHash)
        .field("slot", TypeConstraint::AnyUnsigned)
        .field("boot", TypeConstraint::AnyUnsigned)
        .field("uptime_ns", TypeConstraint::AnyUnsigned)
        .nested(bank_schema())
        .nested(process_schema())
        .nested(run_schema())
}

/// The document, made at `eagle` (Eagle time in oscillations; 0 before the clock was read: the document then says it was made at the epoch). None when a value does not fit its schema (none can: the types are the schema's own).
pub fn build(c: &Census, eagle: i64) -> Option<Vec<u8>> {
    let mut b = schema().build().set("frame", c.frame).ok()?.set("boot", c.boot).ok()?.set("uptime_ns", c.uptime_ns).ok()?;
    if let Some(h) = c.commit {
        b = b.set("commit", VsfType::hs(h.to_vec())).ok()?;
    }
    if let Some(s) = c.slot {
        b = b.set("slot", s as u64).ok()?;
    }
    for &(lo, hi) in &c.banks {
        b = b.add_nested(bank_schema().build().set("start", lo).ok()?.set("end", hi).ok()?).ok()?;
    }
    for p in &c.processes {
        let mut s = process_schema().build();
        if let Some(a) = p.name.as_deref().and_then(|n| vsf::Ascii::from_bytes(n.as_bytes())) {
            s = s.set("name", VsfType::a(a)).ok()?;
        }
        if let Some(t) = p.thing {
            s = s.set("thing", VsfType::ht(t.to_vec())).ok()?;
        }
        b = b.add_nested(s).ok()?;
    }
    for r in &c.runs {
        let mut s = run_schema().build().set("cells", r.cells).ok()?.set("class", r.class as u64).ok()?;
        if let Some(o) = r.owner {
            s = s.set("owner", o).ok()?;
        }
        b = b.add_nested(s).ok()?;
    }
    let section = b.encode().ok()?;
    vsf::VsfBuilder::new().creation_time_oscillations(eagle).provenance_only().add_unboxed(String::from("census"), section).build().ok()
}

/// A nested section's field as an unsigned number, None when it is absent or of another type.
fn number(s: &VsfSection, name: &str) -> Option<u64> {
    let v = s.fields.iter().find(|f| f.name == name)?.values.first()?;
    <u64 as vsf::schema::FromVsfType>::from_vsf_type(v).ok()
}

/// A document read back, verified (its provenance hash) and held to the schema. None for one that does not verify, names a class this reader does not know, an owner past its processes, or whose runs do not cover its banks' cells exactly.
pub fn parse(doc: &[u8]) -> Option<Census> {
    let b = SectionBuilder::parse_document(schema(), doc, None).ok()?;
    let mut c = Census { frame: b.get_value("frame").ok()?, boot: b.get_value("boot").ok()?, uptime_ns: b.get_value("uptime_ns").ok()?, ..Census::default() };
    // WHY: the cells are counted by dividing by the frame, and the document is read from outside this crate. PROOF: a frame of 0 divides by zero in `cells`.
    if c.frame == 0 {
        return None;
    }
    c.commit = match b.get("commit").ok().and_then(|v| v.first()) {
        Some(VsfType::hs(h)) => Some(h.as_slice().try_into().ok()?),
        _ => None,
    };
    c.slot = b.get_value::<u64>("slot").ok().map(|s| s as u8);
    for s in b.get_nested("bank") {
        let (lo, hi) = (number(s, "start")?, number(s, "end")?);
        // WHY: `cells` and `address` subtract a bank's start from its end. PROOF: a bank that ends before it starts wraps the subtraction.
        if hi < lo {
            return None;
        }
        c.banks.push((lo, hi));
    }
    for s in b.get_nested("process") {
        let value = |name: &str| s.fields.iter().find(|f| f.name == name).and_then(|f| f.values.first());
        let name = match value("name") {
            Some(VsfType::a(t)) => Some(String::from(t.as_str())),
            _ => None,
        };
        let thing = match value("thing") {
            Some(VsfType::ht(t)) => Some(t.as_slice().try_into().ok()?),
            _ => None,
        };
        c.processes.push(Process { name, thing });
    }
    let mut covered = 0u64;
    for s in b.get_nested("run") {
        let r = Run { cells: number(s, "cells")?, class: Class::of(number(s, "class")?)?, owner: number(s, "owner") };
        // WHY: the page indexes its processes by a run's owner. PROOF: an owner past them would index past the list.
        if r.owner.is_some_and(|o| o >= c.processes.len() as u64) {
            return None;
        }
        covered = covered.checked_add(r.cells)?;
        c.runs.push(r);
    }
    (covered == c.cells()).then_some(c)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use alloc::vec;

    fn sample() -> Census {
        let cells = [(Class::Kernel, None), (Class::Kernel, None), (Class::Free, None), (Class::Arc, Some(0)), (Class::Arc, Some(0)), (Class::Arc, Some(1)), (Class::Surface, Some(1)), (Class::Reserved, None)];
        Census {
            frame: 1 << 21,
            commit: Some([7; 20]),
            slot: Some(1),
            boot: 42,
            uptime_ns: 123_456_789_000,
            banks: vec![(0x8000_0000, 0x8080_0000), (0x8_8000_0000, 0x8_8080_0000)],
            processes: vec![Process { name: Some(String::from("display")), thing: None }, Process { name: None, thing: Some([9; 32]) }],
            runs: Census::runs_of(cells.into_iter()),
        }
    }

    #[test]
    fn round_trip() {
        let c = sample();
        assert_eq!(c.cells(), 8);
        assert_eq!(c.runs.len(), 6);
        let doc = build(&c, 1).unwrap();
        assert_eq!(parse(&doc), Some(c));
    }

    #[test]
    fn a_development_build_names_no_commit_or_slot() {
        let c = Census { commit: None, slot: None, ..sample() };
        assert_eq!(parse(&build(&c, 0).unwrap()), Some(c));
    }

    #[test]
    fn counts_and_addresses() {
        let c = sample();
        assert_eq!(c.count(Class::Arc, None), 3);
        assert_eq!(c.count(Class::Arc, Some(0)), 2);
        assert_eq!(c.count(Class::Surface, Some(1)), 1);
        assert_eq!(c.address(0), Some(0x8000_0000));
        assert_eq!(c.address(3), Some(0x8060_0000));
        assert_eq!(c.address(4), Some(0x8_8000_0000));
        assert_eq!(c.address(8), None);
        assert_eq!(c.run_of(4).map(|r| (r.class, r.owner)), Some((Class::Arc, Some(0))));
        assert_eq!(c.run_of(8), None);
    }

    #[test]
    fn refused() {
        let c = sample();
        let doc = build(&c, 1).unwrap();
        // A byte changed: the provenance hash no longer holds.
        let mut bad = doc.clone();
        let at = bad.len() - 8;
        bad[at] ^= 1;
        assert_eq!(parse(&bad), None);
        // Runs that do not cover the banks.
        let mut short = c.clone();
        short.runs.pop();
        assert_eq!(parse(&build(&short, 1).unwrap()), None);
        // An owner past the processes.
        let mut stray = c.clone();
        stray.runs[2].owner = Some(2);
        assert_eq!(parse(&build(&stray, 1).unwrap()), None);
        assert_eq!(parse(b"not a document"), None);
    }

    #[test]
    fn a_board_sized_document() {
        // husky's 6144 cells with every other cell another owner: the most runs there can be.
        let cells = (0..6144u64).map(|k| if k % 2 == 0 { (Class::Free, None) } else { (Class::Arc, Some(k % 3)) });
        let c = Census { frame: 1 << 21, banks: vec![(0x8000_0000, 0x1_0000_0000), (0x8_8000_0000, 0xB_0000_0000)], processes: (0..3).map(|k| Process { name: Some(std::format!("p{k}")), thing: None }).collect(), runs: Census::runs_of(cells), ..Census::default() };
        assert_eq!(c.cells(), 6144);
        let doc = build(&c, 1).unwrap();
        assert_eq!(parse(&doc), Some(c));
    }
}
