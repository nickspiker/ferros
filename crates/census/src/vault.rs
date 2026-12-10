//! The vault's half of the Device page (docs/DEVICE-PAGE.md "The vault and disk half", docs/KUAHA-DEVICE.md "The vault, whole"): two complete VSF documents the vault process answers with, each written and read by this one definition.
//!
//! - The census (section `vault_census`): the vault process's disk as its own bookkeeping holds it, with no block read for it.
//!   Nested in order: `area` (a stretch of the disk the vault process owns: ring A, ring B, the clips area), `owner` (who holds a clip, as the vault knows them: the BLAKE3 of a domain's address key), `run` (so many blocks in a row held alike: their tenant, and for a clip which owner, its place among the `owner` sections from 0).
//!   The runs cover every block of every area once, in disk order, and no run crosses from one area into the next, so the blocks per tenant are sums over the runs and come to the capacity exactly.
//! - The scan (section `vault_scan`): where the plaintext scan stands and what it found, each find a run of blocks in an area.
//!
//! What the vault's bookkeeping cannot tell apart today is one honest tenant, never a guess: `Tenant::Held` is every block between a tract's reap and its plow, the sealed values of every domain, their index and the blocks dead until the reap passes them.
//! The engine keeps which of them are live, and no domain's name: a block is told from another only by keys the vault holds for the length of one request.

use alloc::string::String;
use alloc::vec::Vec;
use vsf::schema::{SectionBuilder, SectionSchema, TypeConstraint};
use vsf::types::EtType;
use vsf::{VsfSection, VsfType};

/// A stretch of the disk the vault process owns.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Area {
    /// The first copy: its spine, its tract and the rest of its half.
    RingA = 0,
    /// The second copy, laid out as the first.
    RingB = 1,
    /// The single-copy extents' area (RAW video clips).
    Clips = 2,
}

impl Area {
    pub const ALL: [Area; 3] = [Area::RingA, Area::RingB, Area::Clips];
    pub fn of(n: u64) -> Option<Area> {
        Area::ALL.iter().copied().find(|a| *a as u64 == n)
    }
}

/// Who holds a block.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Tenant {
    /// A tract's clean space: nothing live in it, the next writes land there.
    Free = 0,
    /// The vault's own roots and spine ring at a ring's start.
    Spine = 1,
    /// A tract's blocks between its reap and its plow: sealed values, their index, and blocks dead until the reap passes them, not told apart a block at a time.
    Held = 2,
    /// The rest of a ring's half past its tract: the tract grows into it, and the vault has written nothing there.
    Ungrown = 3,
    /// A clip's extent, its owner named.
    Clip = 4,
    /// The clips area's free blocks.
    ClipFree = 5,
    /// An area whose record did not read: the vault cannot say what its blocks hold.
    Unread = 6,
}

impl Tenant {
    pub const ALL: [Tenant; 7] = [Tenant::Free, Tenant::Spine, Tenant::Held, Tenant::Ungrown, Tenant::Clip, Tenant::ClipFree, Tenant::Unread];
    pub fn of(n: u64) -> Option<Tenant> {
        Tenant::ALL.iter().copied().find(|t| *t as u64 == n)
    }
    /// Whether nothing is kept in a block of this tenant.
    pub fn free(self) -> bool {
        matches!(self, Tenant::Free | Tenant::Ungrown | Tenant::ClipFree)
    }
}

/// So many blocks in a row held alike.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Run {
    pub blocks: u64,
    pub tenant: Tenant,
    /// A clip's owner (its place in `VaultCensus::owners`), None for every other tenant.
    pub owner: Option<u64>,
}

/// What the engine noticed and went on past since the vault process started (manifestus `StorageEvent`), counted.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Events {
    /// Writes whose read-back differed and whose retry held.
    pub retried: u64,
    /// Blocks that failed their check and were written again further on.
    pub relocated: u64,
    /// Appends refused because they would have landed on a block the index still names.
    pub averted: u64,
    /// Reap windows finished.
    pub reaps: u64,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct VaultCensus {
    /// A block's bytes.
    pub block: u64,
    /// Commits the vault has lived.
    pub generation: u64,
    /// Copies every value is kept in: 2, or 1 while a ring is lost.
    pub copies: u64,
    /// Whether the count of live blocks is whole (the walk that follows an open has finished).
    pub settled: bool,
    /// A tract's blocks, and of them the live ones as the engine counts them: the rest of the held blocks are dead until the reap passes them.
    pub tract: u64,
    pub live: u64,
    /// Blocks ever appended and ever reaped (the difference is the held blocks; appended over the tract is the laps).
    pub plow: u64,
    pub reap: u64,
    pub events: Events,
    pub areas: Vec<(Area, u64)>,
    pub owners: Vec<[u8; 32]>,
    pub runs: Vec<Run>,
}

impl VaultCensus {
    /// Blocks in all: the areas'.
    pub fn capacity(&self) -> u64 {
        self.areas.iter().map(|a| a.1).sum()
    }
    /// Blocks of `tenant`, held by `owner` when one is named (any owner's for None).
    pub fn count(&self, tenant: Tenant, owner: Option<u64>) -> u64 {
        self.runs.iter().filter(|r| r.tenant == tenant && (owner.is_none() || r.owner == owner)).map(|r| r.blocks).sum()
    }
    /// Blocks nothing is kept in.
    pub fn free(&self) -> u64 {
        self.runs.iter().filter(|r| r.tenant.free()).map(|r| r.blocks).sum()
    }
    /// Every tenant with its blocks, a clip's owners apart, in the order they are first met on the disk: they come to `capacity` exactly, being a regrouping of the runs.
    pub fn tenants(&self) -> Vec<(Tenant, Option<u64>, u64)> {
        let mut out: Vec<(Tenant, Option<u64>, u64)> = Vec::new();
        for r in &self.runs {
            match out.iter_mut().find(|t| t.0 == r.tenant && t.1 == r.owner) {
                Some(t) => t.2 += r.blocks,
                None => out.push((r.tenant, r.owner, r.blocks)),
            }
        }
        out
    }
    /// The area block `c` of the whole lies in and its place in it, None past the last block.
    pub fn place(&self, c: u64) -> Option<(Area, u64)> {
        let mut k = c;
        for &(a, n) in &self.areas {
            if k < n {
                return Some((a, k));
            }
            k -= n;
        }
        None
    }
    /// The run block `c` of the whole lies in, None past the last block.
    pub fn run_of(&self, c: u64) -> Option<&Run> {
        let mut k = c;
        for r in &self.runs {
            if k < r.blocks {
                return Some(r);
            }
            k -= r.blocks;
        }
        None
    }
}

/// A run added to `runs`, joined to the last when it is held alike; a run of no blocks adds nothing.
pub fn push(runs: &mut Vec<Run>, blocks: u64, tenant: Tenant, owner: Option<u64>) {
    if blocks == 0 {
        return;
    }
    match runs.last_mut() {
        Some(r) if r.tenant == tenant && r.owner == owner => r.blocks += blocks,
        _ => runs.push(Run { blocks, tenant, owner }),
    }
}

/// One ring's runs from the engine's own numbers: `half` blocks in all, the tract `tract` blocks from block `base`, its cursors `plow` and `reap` (blocks ever appended and ever reaped).
/// The held blocks are the `plow - reap` positions from `reap` modulo the tract, wrapping at most once (manifestus tract.rs: reap ≤ plow ≤ reap + tract); the rest of the tract is clean.
/// None when the numbers do not describe a ring.
pub fn ring_runs(half: u64, base: u64, tract: u64, plow: u64, reap: u64) -> Option<Vec<Run>> {
    // WHY the checks: the numbers are another crate's (the engine's stats), and every length below is a difference of two of them. PROOF: a tract past its half, or a plow behind its reap or more than a tract ahead of it, wraps a subtraction and the document would name a run of nearly 2^64 blocks, summing to anything.
    let end = base.checked_add(tract)?;
    let held = plow.checked_sub(reap)?;
    if tract == 0 || end > half || held > tract {
        return None;
    }
    let start = reap % tract;
    let mut runs = Vec::new();
    push(&mut runs, base, Tenant::Spine, None);
    if start + held <= tract {
        push(&mut runs, start, Tenant::Free, None);
        push(&mut runs, held, Tenant::Held, None);
        push(&mut runs, tract - start - held, Tenant::Free, None);
    } else {
        // The held blocks wrap: from `start` to the tract's end, and from its first block on.
        let wrapped = start + held - tract;
        push(&mut runs, wrapped, Tenant::Held, None);
        push(&mut runs, start - wrapped, Tenant::Free, None);
        push(&mut runs, tract - start, Tenant::Held, None);
    }
    push(&mut runs, half - end, Tenant::Ungrown, None);
    Some(runs)
}

/// The clips area's runs from its table: `area` blocks, each extent its first block, its blocks and its owner's place, in disk order.
/// None for extents out of order, overlapping or past the area.
pub fn clip_runs(area: u64, extents: impl Iterator<Item = (u64, u64, u64)>) -> Option<Vec<Run>> {
    let mut runs = Vec::new();
    let mut at = 0u64;
    for (first, blocks, owner) in extents {
        // WHY: the table is the engine's, read from the disk. PROOF: an extent that starts before the last one's end, or ends past the area, wraps the gap's subtraction below into a free run of nearly 2^64 blocks.
        let end = first.checked_add(blocks)?;
        if first < at || end > area {
            return None;
        }
        push(&mut runs, first - at, Tenant::ClipFree, None);
        // An extent is never joined to its neighbour, even one of the same owner: each is a clip of its own.
        if blocks != 0 {
            runs.push(Run { blocks, tenant: Tenant::Clip, owner: Some(owner) });
        }
        at = end;
    }
    push(&mut runs, area - at, Tenant::ClipFree, None);
    Some(runs)
}

fn area_schema() -> SectionSchema {
    SectionSchema::new("area").field("kind", TypeConstraint::AnyUnsigned).field("blocks", TypeConstraint::AnyUnsigned)
}
fn owner_schema() -> SectionSchema {
    SectionSchema::new("owner").field("domain", TypeConstraint::Blake3Rolling)
}
fn run_schema() -> SectionSchema {
    SectionSchema::new("run").field("blocks", TypeConstraint::AnyUnsigned).field("tenant", TypeConstraint::AnyUnsigned).field("owner", TypeConstraint::AnyUnsigned)
}
fn schema() -> SectionSchema {
    SectionSchema::new("vault_census")
        .field("block", TypeConstraint::AnyUnsigned)
        .field("generation", TypeConstraint::AnyUnsigned)
        .field("copies", TypeConstraint::AnyUnsigned)
        .field("settled", TypeConstraint::AnyUnsigned)
        .field("tract", TypeConstraint::AnyUnsigned)
        .field("live", TypeConstraint::AnyUnsigned)
        .field("plow", TypeConstraint::AnyUnsigned)
        .field("reap", TypeConstraint::AnyUnsigned)
        .field("retried", TypeConstraint::AnyUnsigned)
        .field("relocated", TypeConstraint::AnyUnsigned)
        .field("averted", TypeConstraint::AnyUnsigned)
        .field("reaps", TypeConstraint::AnyUnsigned)
        .nested(area_schema())
        .nested(owner_schema())
        .nested(run_schema())
}

/// The census document, made at `eagle` (Eagle time in oscillations; 0 before the clock was read). None when a value does not fit its schema (none can: the types are the schema's own).
pub fn build(c: &VaultCensus, eagle: i64) -> Option<Vec<u8>> {
    let mut b = schema().build();
    for (name, v) in [("block", c.block), ("generation", c.generation), ("copies", c.copies), ("settled", c.settled as u64), ("tract", c.tract), ("live", c.live), ("plow", c.plow), ("reap", c.reap), ("retried", c.events.retried), ("relocated", c.events.relocated), ("averted", c.events.averted), ("reaps", c.events.reaps)] {
        b = b.set(name, v).ok()?;
    }
    for &(kind, blocks) in &c.areas {
        b = b.add_nested(area_schema().build().set("kind", kind as u64).ok()?.set("blocks", blocks).ok()?).ok()?;
    }
    for o in &c.owners {
        b = b.add_nested(owner_schema().build().set("domain", VsfType::hb(o.to_vec())).ok()?).ok()?;
    }
    for r in &c.runs {
        let mut s = run_schema().build().set("blocks", r.blocks).ok()?.set("tenant", r.tenant as u64).ok()?;
        if let Some(o) = r.owner {
            s = s.set("owner", o).ok()?;
        }
        b = b.add_nested(s).ok()?;
    }
    let section = b.encode().ok()?;
    vsf::VsfBuilder::new().creation_time_oscillations(eagle).provenance_only().add_unboxed(String::from("vault_census"), section).build().ok()
}

fn value<'a>(s: &'a VsfSection, name: &str) -> Option<&'a VsfType> {
    s.fields.iter().find(|f| f.name == name)?.values.first()
}

/// A nested section's field as an unsigned number, None when it is absent or of another type.
fn number(s: &VsfSection, name: &str) -> Option<u64> {
    <u64 as vsf::schema::FromVsfType>::from_vsf_type(value(s, name)?).ok()
}

/// A census document read back, verified (its provenance hash) and held to the schema.
/// None for one that does not verify, names an area or a tenant this reader does not know, an owner past its owners, or whose runs do not cover each area exactly.
pub fn parse(doc: &[u8]) -> Option<VaultCensus> {
    let b = SectionBuilder::parse_document(schema(), doc, None).ok()?;
    let n = |name: &str| b.get_value::<u64>(name).ok();
    let mut c = VaultCensus { block: n("block")?, generation: n("generation")?, copies: n("copies")?, settled: n("settled")? != 0, tract: n("tract")?, live: n("live")?, plow: n("plow")?, reap: n("reap")?, events: Events { retried: n("retried")?, relocated: n("relocated")?, averted: n("averted")?, reaps: n("reaps")? }, ..VaultCensus::default() };
    let mut capacity = 0u64;
    for s in b.get_nested("area") {
        let blocks = number(s, "blocks")?;
        // WHY: the document is read from outside this crate, and `capacity` and the page's bytes are sums over the areas. PROOF: areas summing past 2^64 would wrap `capacity` to a small number the runs could then match.
        capacity = capacity.checked_add(blocks)?;
        c.areas.push((Area::of(number(s, "kind")?)?, blocks));
    }
    for s in b.get_nested("owner") {
        match value(s, "domain") {
            Some(VsfType::hb(h)) => c.owners.push(h.as_slice().try_into().ok()?),
            _ => return None,
        }
    }
    // The runs partition each area in turn: `left` is what the area being covered still lacks.
    let mut areas = c.areas.iter().map(|a| a.1).filter(|&n| n != 0);
    let mut left = 0u64;
    for s in b.get_nested("run") {
        let r = Run { blocks: number(s, "blocks")?, tenant: Tenant::of(number(s, "tenant")?)?, owner: number(s, "owner") };
        // WHY: the page indexes its owners by a run's owner. PROOF: an owner past them would index past the list.
        if r.owner.is_some_and(|o| o >= c.owners.len() as u64) || r.blocks == 0 {
            return None;
        }
        if left == 0 {
            left = areas.next()?;
        }
        // WHY: a run may not cross from one area into the next (a ring's last run and the clips' first are different places). PROOF: without it the subtraction wraps, and a run longer than its area would pass as covering it.
        if r.blocks > left {
            return None;
        }
        left -= r.blocks;
        c.runs.push(r);
    }
    (left == 0 && areas.next().is_none()).then_some(c)
}

/// Where the plaintext scan stands.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(u8)]
pub enum ScanState {
    /// None has run since the vault process started.
    #[default]
    Never = 0,
    Running = 1,
    /// Every block was read.
    Done = 2,
    /// A read failed at block `read` of the whole: what was found before it stands.
    Failed = 3,
    /// The vault process had no memory left for the list of finds: what was found before stands.
    Refused = 4,
}

impl ScanState {
    pub const ALL: [ScanState; 5] = [ScanState::Never, ScanState::Running, ScanState::Done, ScanState::Failed, ScanState::Refused];
    pub fn of(n: u64) -> Option<ScanState> {
        ScanState::ALL.iter().copied().find(|s| *s as u64 == n)
    }
}

/// What a named block is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Found {
    /// It starts with VSF's magic and is no block of the engine's: a VSF document in the clear, or the remains of one.
    Bare = 0,
    /// A block of the engine's whose value starts with VSF's magic: a value kept in the clear, under the key named.
    Value = 1,
    /// As `Value`, and the key is the engine's own table of the clips' extents, which the engine keeps in the clear: where each clip lies, how long it is, its hash and the hashes that name it and its owner.
    Table = 2,
}

impl Found {
    pub const ALL: [Found; 3] = [Found::Bare, Found::Value, Found::Table];
    pub fn of(n: u64) -> Option<Found> {
        Found::ALL.iter().copied().find(|f| *f as u64 == n)
    }
}

/// Blocks in a row found alike: `blocks` of them from block `first` of `area`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Finding {
    pub area: Area,
    pub first: u64,
    pub blocks: u64,
    pub kind: Found,
    /// The engine's key the value is kept under (a hash, never a name), for `Value` and `Table`.
    pub key: Option<[u8; 32]>,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Scan {
    pub state: ScanState,
    /// When it began and when it ended (Eagle time in oscillations, 0 where the clock was not read or it has not ended).
    pub began: i64,
    pub ended: i64,
    /// Blocks it reads in all, and read so far.
    pub total: u64,
    pub read: u64,
    /// Once it has ended (0 and none while it runs), of the blocks read: all zeros; not starting with VSF's magic and not all zeros (ciphertext, or anything else); the engine's own sealed blocks whose value does not start with the magic.
    pub zero: u64,
    pub opaque: u64,
    pub sealed: u64,
    pub found: Vec<Finding>,
}

impl Scan {
    /// Blocks named in all.
    pub fn named(&self) -> u64 {
        self.found.iter().map(|f| f.blocks).sum()
    }
}

fn found_schema() -> SectionSchema {
    SectionSchema::new("found").field("area", TypeConstraint::AnyUnsigned).field("first", TypeConstraint::AnyUnsigned).field("blocks", TypeConstraint::AnyUnsigned).field("kind", TypeConstraint::AnyUnsigned).field("key", TypeConstraint::Blake3Provenance)
}
fn scan_schema() -> SectionSchema {
    SectionSchema::new("vault_scan")
        .field("state", TypeConstraint::AnyUnsigned)
        .field("began", TypeConstraint::AnyEagleTime)
        .field("ended", TypeConstraint::AnyEagleTime)
        .field("total", TypeConstraint::AnyUnsigned)
        .field("read", TypeConstraint::AnyUnsigned)
        .field("zero", TypeConstraint::AnyUnsigned)
        .field("opaque", TypeConstraint::AnyUnsigned)
        .field("sealed", TypeConstraint::AnyUnsigned)
        .nested(found_schema())
}

/// The scan's document, made at `eagle`. None when a value does not fit its schema (none can).
pub fn build_scan(s: &Scan, eagle: i64) -> Option<Vec<u8>> {
    let mut b = scan_schema().build().set("state", s.state as u64).ok()?.set("began", VsfType::e(EtType::e6(s.began))).ok()?.set("ended", VsfType::e(EtType::e6(s.ended))).ok()?;
    for (name, v) in [("total", s.total), ("read", s.read), ("zero", s.zero), ("opaque", s.opaque), ("sealed", s.sealed)] {
        b = b.set(name, v).ok()?;
    }
    for f in &s.found {
        let mut n = found_schema().build().set("area", f.area as u64).ok()?.set("first", f.first).ok()?.set("blocks", f.blocks).ok()?.set("kind", f.kind as u64).ok()?;
        if let Some(k) = f.key {
            n = n.set("key", VsfType::hp(k.to_vec())).ok()?;
        }
        b = b.add_nested(n).ok()?;
    }
    let section = b.encode().ok()?;
    vsf::VsfBuilder::new().creation_time_oscillations(eagle).provenance_only().add_unboxed(String::from("vault_scan"), section).build().ok()
}

fn eagle_of(v: Option<&VsfType>) -> Option<i64> {
    match v? {
        VsfType::e(EtType::e6(o)) => Some(*o),
        _ => None,
    }
}

/// A scan document read back, verified and held to the schema.
/// None for one that does not verify, names a state, an area or a kind this reader does not know, or whose counts do not come to the blocks read.
pub fn parse_scan(doc: &[u8]) -> Option<Scan> {
    let b = SectionBuilder::parse_document(scan_schema(), doc, None).ok()?;
    let n = |name: &str| b.get_value::<u64>(name).ok();
    let mut s = Scan { state: ScanState::of(n("state")?)?, began: eagle_of(b.get("began").ok().and_then(|v| v.first()))?, ended: eagle_of(b.get("ended").ok().and_then(|v| v.first()))?, total: n("total")?, read: n("read")?, zero: n("zero")?, opaque: n("opaque")?, sealed: n("sealed")?, found: Vec::new() };
    let mut named = 0u64;
    for f in b.get_nested("found") {
        let key = match value(f, "key") {
            Some(VsfType::hp(k)) => Some(k.as_slice().try_into().ok()?),
            _ => None,
        };
        let f = Finding { area: Area::of(number(f, "area")?)?, first: number(f, "first")?, blocks: number(f, "blocks")?, kind: Found::of(number(f, "kind")?)?, key };
        // WHY: the document is read from outside this crate and the page shows the sum. PROOF: finds summing past 2^64 would wrap to a count the check below could match.
        named = named.checked_add(f.blocks)?;
        s.found.push(f);
    }
    // Every block read is one of the four: the page's list and its totals cannot disagree. A running scan says only how far it has read: its counts and finds come when it ends.
    let counted = s.zero.checked_add(s.opaque)?.checked_add(s.sealed)?.checked_add(named)?;
    ((counted == s.read || (s.state == ScanState::Running && counted == 0)) && s.read <= s.total).then_some(s)
}

/// The most one call of `fetch` asks for: 2^16 bytes, under the kernel's bound on one transfer from the vault (process.rs STORE_MAX, 2^18), so what a call brings is the least of what is left and this.
pub const PIECE: usize = 1 << 16;

/// A document of the vault's fetched whole, a piece a call: `call(offset, buffer)` asks for the document's bytes from `offset` and answers its whole length (ferros_sys `census` with `op::VAULT` or `op::SCAN`), None when it is refused.
/// The vault makes the document at offset 0 and hands the same one out from every later offset, so the pieces are one document; a whole length that changes between two calls is refused here.
/// None when a call is refused, or the device has no memory for the document.
pub fn fetch(mut call: impl FnMut(u64, &mut [u8]) -> Option<u64>) -> Option<Vec<u8>> {
    let mut piece = Vec::new();
    piece.try_reserve_exact(PIECE).ok()?;
    piece.resize(PIECE, 0u8);
    let whole = call(0, &mut piece)? as usize;
    let mut doc = Vec::new();
    doc.try_reserve_exact(whole).ok()?;
    loop {
        // WHY the min: a call brings what is left of the document or a piece, the lesser. PROOF: the last piece is shorter than the buffer, and taking the buffer whole would append bytes of an earlier piece.
        let got = (whole - doc.len()).min(PIECE);
        doc.extend_from_slice(&piece[..got]);
        if doc.len() == whole {
            return Some(doc);
        }
        if call(doc.len() as u64, &mut piece)? as usize != whole {
            return None;
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use alloc::vec;

    fn sample() -> VaultCensus {
        let half = 1 << 12;
        let mut runs = ring_runs(half, 256, 2000, 5300, 4100).unwrap();
        runs.extend(ring_runs(half, 256, 2000, 5300, 4100).unwrap());
        runs.extend(clip_runs(9000, [(0, 300, 0), (300, 50, 1), (1000, 10, 0)].into_iter()).unwrap());
        VaultCensus { block: 4096, generation: 77, copies: 2, settled: true, tract: 2000, live: 900, plow: 5300, reap: 4100, events: Events { retried: 1, relocated: 2, averted: 0, reaps: 40 }, areas: vec![(Area::RingA, half), (Area::RingB, half), (Area::Clips, 9000)], owners: vec![[3; 32], [4; 32]], runs }
    }

    #[test]
    fn round_trip() {
        let c = sample();
        let doc = build(&c, 1).unwrap();
        assert_eq!(parse(&doc), Some(c));
    }

    #[test]
    fn tenants_sum_to_the_capacity() {
        let c = sample();
        assert_eq!(c.capacity(), (1 << 13) + 9000);
        assert_eq!(c.tenants().iter().map(|t| t.2).sum::<u64>(), c.capacity());
        assert_eq!(c.runs.iter().map(|r| r.blocks).sum::<u64>(), c.capacity());
        // The held blocks are the plow less the reap, in each ring; a clip's owners are apart.
        assert_eq!(c.count(Tenant::Held, None), 2 * (5300 - 4100));
        assert_eq!(c.count(Tenant::Spine, None), 2 * 256);
        assert_eq!(c.count(Tenant::Free, None), 2 * (2000 - 1200));
        assert_eq!(c.count(Tenant::Ungrown, None), 2 * ((1 << 12) - 2256));
        assert_eq!(c.count(Tenant::Clip, Some(0)), 310);
        assert_eq!(c.count(Tenant::Clip, Some(1)), 50);
        assert_eq!(c.free(), c.count(Tenant::Free, None) + c.count(Tenant::Ungrown, None) + c.count(Tenant::ClipFree, None));
        assert_eq!(c.tenants().len(), 7);
    }

    #[test]
    fn the_runs_cover_every_block_once() {
        let c = sample();
        // Walked a block at a time against the numbers the runs were made from.
        let mut at = 0u64;
        for &(area, n) in &c.areas {
            for k in 0..n {
                assert_eq!(c.place(at + k), Some((area, k)));
                let r = c.run_of(at + k).unwrap();
                let want = match area {
                    Area::Clips => match k {
                        0..300 => (Tenant::Clip, Some(0)),
                        300..350 => (Tenant::Clip, Some(1)),
                        1000..1010 => (Tenant::Clip, Some(0)),
                        _ => (Tenant::ClipFree, None),
                    },
                    _ if k < 256 => (Tenant::Spine, None),
                    _ if k >= 2256 => (Tenant::Ungrown, None),
                    // Reap 4100 and plow 5300 over a tract of 2000: positions 100 to 1299 held.
                    _ if (100..1300).contains(&(k - 256)) => (Tenant::Held, None),
                    _ => (Tenant::Free, None),
                };
                assert_eq!((r.tenant, r.owner), want, "block {k} of {area:?}");
            }
            at += n;
        }
        assert_eq!(c.place(at), None);
        assert_eq!(c.run_of(at), None);
    }

    #[test]
    fn a_ring_in_every_shape() {
        let sum = |r: &[Run]| r.iter().map(|r| r.blocks).sum::<u64>();
        // Empty, full, wrapped, and held to the tract's very end.
        for (plow, reap) in [(0, 0), (1000, 0), (2500, 1500), (1700, 900), (3000, 2500), (2000, 1000)] {
            let r = ring_runs(1500, 100, 1000, plow, reap).unwrap();
            assert_eq!(sum(&r), 1500, "{plow} {reap}");
            assert_eq!(r.iter().filter(|r| r.tenant == Tenant::Held).map(|r| r.blocks).sum::<u64>(), plow - reap);
            assert!(r.windows(2).all(|w| w[0].tenant != w[1].tenant), "neighbours joined");
        }
        // Wrapped: positions 900 to 999 and 0 to 699 held.
        let r = ring_runs(1500, 100, 1000, 1700, 900).unwrap();
        assert_eq!(r.iter().map(|r| (r.blocks, r.tenant)).collect::<Vec<_>>(), vec![(100, Tenant::Spine), (700, Tenant::Held), (200, Tenant::Free), (100, Tenant::Held), (400, Tenant::Ungrown)]);
        // Numbers that are no ring's.
        assert_eq!(ring_runs(1000, 100, 1000, 0, 0), None);
        assert_eq!(ring_runs(1500, 100, 1000, 5, 6), None);
        assert_eq!(ring_runs(1500, 100, 1000, 1001, 0), None);
        assert_eq!(ring_runs(1500, 100, 0, 0, 0), None);
        assert_eq!(ring_runs(u64::MAX, u64::MAX, 2, 0, 0), None);
    }

    #[test]
    fn clips_in_every_shape() {
        assert_eq!(clip_runs(100, core::iter::empty()).unwrap(), vec![Run { blocks: 100, tenant: Tenant::ClipFree, owner: None }]);
        assert_eq!(clip_runs(0, core::iter::empty()).unwrap(), vec![]);
        // Two extents of one owner side by side stay two runs.
        let r = clip_runs(100, [(0, 40, 0), (40, 60, 0)].into_iter()).unwrap();
        assert_eq!(r.len(), 2);
        assert_eq!(clip_runs(100, [(50, 10, 0), (40, 5, 0)].into_iter()), None);
        assert_eq!(clip_runs(100, [(50, 10, 0), (55, 5, 0)].into_iter()), None);
        assert_eq!(clip_runs(100, [(95, 6, 0)].into_iter()), None);
        assert_eq!(clip_runs(100, [(1, u64::MAX, 0)].into_iter()), None);
    }

    #[test]
    fn refused() {
        let c = sample();
        let mut bad = build(&c, 1).unwrap();
        let at = bad.len() - 8;
        bad[at] ^= 1;
        assert_eq!(parse(&bad), None);
        // Runs short of the areas, and past them.
        let mut short = c.clone();
        short.runs.pop();
        assert_eq!(parse(&build(&short, 1).unwrap()), None);
        let mut long = c.clone();
        long.runs.push(Run { blocks: 1, tenant: Tenant::ClipFree, owner: None });
        assert_eq!(parse(&build(&long, 1).unwrap()), None);
        // A run across two areas: ring A's last joined to ring B's first covers the same blocks and is refused.
        let mut across = c.clone();
        let k = across.runs.iter().position(|r| r.tenant == Tenant::Ungrown).unwrap();
        across.runs[k].blocks += 256;
        across.runs.remove(k + 1);
        assert_eq!(across.runs.iter().map(|r| r.blocks).sum::<u64>(), c.capacity());
        assert_eq!(parse(&build(&across, 1).unwrap()), None);
        // An owner past the owners, and a run of nothing.
        let mut stray = c.clone();
        stray.runs.last_mut().unwrap().owner = Some(2);
        assert_eq!(parse(&build(&stray, 1).unwrap()), None);
        let mut empty = c.clone();
        empty.runs.insert(0, Run { blocks: 0, tenant: Tenant::Free, owner: None });
        assert_eq!(parse(&build(&empty, 1).unwrap()), None);
        assert_eq!(parse(b"not a document"), None);
        // The RAM census's document is not this one.
        assert_eq!(parse(&crate::doc::build(&crate::doc::Census { frame: 1 << 21, ..Default::default() }, 1).unwrap()), None);
    }

    #[test]
    fn a_vault_with_no_clips_area() {
        let c = VaultCensus { areas: vec![(Area::RingA, 1 << 12), (Area::RingB, 1 << 12), (Area::Clips, 0)], owners: vec![], runs: [ring_runs(1 << 12, 256, 2000, 0, 0).unwrap(), ring_runs(1 << 12, 256, 2000, 0, 0).unwrap()].concat(), ..sample() };
        assert_eq!(parse(&build(&c, 0).unwrap()), Some(c));
    }

    fn scan() -> Scan {
        Scan { state: ScanState::Done, began: 1 << 40, ended: (1 << 40) + 99, total: 1000, read: 1000, zero: 600, opaque: 300, sealed: 88, found: vec![Finding { area: Area::RingA, first: 300, blocks: 1, kind: Found::Table, key: Some([8; 32]) }, Finding { area: Area::RingB, first: 300, blocks: 1, kind: Found::Table, key: Some([8; 32]) }, Finding { area: Area::Clips, first: 0, blocks: 10, kind: Found::Bare, key: None }] }
    }

    #[test]
    fn the_scan_round_trips() {
        let s = scan();
        assert_eq!(s.named(), 12);
        assert_eq!(parse_scan(&build_scan(&s, 5).unwrap()), Some(s));
        for state in ScanState::ALL {
            let none = Scan { state, ..Scan::default() };
            assert_eq!(parse_scan(&build_scan(&none, 0).unwrap()), Some(none));
        }
        // Part way: fewer read than there are.
        let part = Scan { state: ScanState::Running, read: 400, zero: 0, opaque: 0, sealed: 0, found: vec![], ended: 0, ..scan() };
        assert_eq!(parse_scan(&build_scan(&part, 5).unwrap()), Some(part));
    }

    #[test]
    fn a_scan_whose_counts_disagree_is_refused() {
        let off = Scan { zero: 601, ..scan() };
        assert_eq!(parse_scan(&build_scan(&off, 5).unwrap()), None);
        // Counts short of the blocks read pass only while it runs, and then only as none at all.
        let none = Scan { zero: 0, opaque: 0, sealed: 0, found: vec![], ..scan() };
        assert_eq!(parse_scan(&build_scan(&none, 5).unwrap()), None);
        let some = Scan { state: ScanState::Running, zero: 1, opaque: 0, sealed: 0, found: vec![], ..scan() };
        assert_eq!(parse_scan(&build_scan(&some, 5).unwrap()), None);
        let past = Scan { total: 999, ..scan() };
        assert_eq!(parse_scan(&build_scan(&past, 5).unwrap()), None);
        assert_eq!(parse_scan(&build(&sample(), 1).unwrap()), None);
    }

    #[test]
    fn fetched_in_pieces() {
        // A document of several pieces and a part, handed out as the vault does: at most a piece a call, the whole length the answer.
        let doc: Vec<u8> = (0..PIECE * 3 + 777).map(|k| (k * 7 % 251) as u8).collect();
        let mut calls = 0;
        let got = fetch(|offset, buf| {
            calls += 1;
            let from = offset as usize;
            let n = (doc.len() - from).min(buf.len());
            buf[..n].copy_from_slice(&doc[from..from + n]);
            Some(doc.len() as u64)
        });
        assert_eq!(got.as_deref(), Some(&doc[..]));
        assert_eq!(calls, 4);
        // One piece exactly, and nothing at all.
        let one = vec![9u8; PIECE];
        assert_eq!(fetch(|_, buf| { buf.copy_from_slice(&one); Some(PIECE as u64) }), Some(one.clone()));
        assert_eq!(fetch(|_, _| Some(0)), Some(vec![]));
        // Refused at the start, refused part way, and a document that changed length between two calls.
        assert_eq!(fetch(|_, _| None), None);
        assert_eq!(fetch(|offset, _| (offset == 0).then_some(PIECE as u64 * 2)), None);
        assert_eq!(fetch(|offset, _| Some(PIECE as u64 * 2 + offset)), None);
    }

    #[test]
    fn a_real_document_fetched_in_pieces_parses() {
        // The clips area cut into as many extents as fill several pieces.
        let n = 20_000u64;
        let c = VaultCensus { areas: vec![(Area::Clips, n * 3)], owners: vec![[1; 32]], runs: clip_runs(n * 3, (0..n).map(|k| (k * 3, 2, 0))).unwrap(), ..sample() };
        let doc = build(&c, 1).unwrap();
        assert!(doc.len() > PIECE * 2, "{} bytes", doc.len());
        let got = fetch(|offset, buf| {
            let from = offset as usize;
            let n = (doc.len() - from).min(buf.len());
            buf[..n].copy_from_slice(&doc[from..from + n]);
            Some(doc.len() as u64)
        })
        .unwrap();
        assert_eq!(parse(&got), Some(c));
    }
}
