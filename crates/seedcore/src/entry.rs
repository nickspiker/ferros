//! The root entry and the spine entry as the seed reads them, each held to what the engine's own decoder holds it to (manifestus src/ring.rs `RootEntry::decode`, `SpineEntry::decode`, `PlaceFields::finish`), and the head search the two rings share (`search_head`).
//!
//! A block the engine's decoder refuses is refused here, so the seed's newest entry is the engine's.
//! The seed is stricter in two places, both on blocks no engine writes: a value of a type the walker does not read (walk.rs), and a spine ring exponent above 32 (the engine narrows it to eight bits before its check, so 264 reads there as 8).

use crate::walk::{Block, Fields, Value, BLOCK, BODY};

/// The root ring's geometry: a board value the seed is built with, never discovered (manifestus `RootGeometry`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Geometry {
    block_pages_log2: u8,
    blocks_log2: u8,
}

impl Geometry {
    /// The least the design allows, and what managed flash uses: two erase blocks of one page each.
    pub const SMALLEST: Geometry = Geometry { block_pages_log2: 0, blocks_log2: 1 };

    /// A ring of `1 << blocks_log2` erase blocks of `1 << block_pages_log2` pages each, or None for one the engine refuses: a single erase block, or more than 2^32 pages.
    pub const fn new(block_pages_log2: u8, blocks_log2: u8) -> Option<Geometry> {
        // WHY: these are a board's constants on the device, and two numbers read from a root entry in `root`. PROOF: the sum is shifted into a u64 in `pages`; 64 or more is a shift past the type.
        if blocks_log2 == 0 || block_pages_log2 as u32 + blocks_log2 as u32 > 32 {
            return None;
        }
        Some(Geometry { block_pages_log2, blocks_log2 })
    }

    /// Pages in one erase block, as an exponent: the engine's `RootGeometry::block_pages_log2`.
    pub const fn block_pages_log2(&self) -> u8 {
        self.block_pages_log2
    }

    /// Erase blocks in the ring, as an exponent: the engine's `RootGeometry::blocks_log2`.
    pub const fn blocks_log2(&self) -> u8 {
        self.blocks_log2
    }

    /// Pages in the whole ring: blocks `0..pages()` of each half, and the tract's first block.
    pub const fn pages(&self) -> u64 {
        1u64 << (self.block_pages_log2 + self.blocks_log2)
    }
}

/// What the seed takes from a root entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Root {
    pub generation: u64,
    /// The spine ring's exponent: 1 to 32.
    pub ring_log2: u8,
    /// The spine's residence now, and the one before it: first blocks, counted from the half's start.
    pub at: u64,
    pub was: u64,
    /// The first spine generation written at `at`.
    pub since: u64,
    /// The try-once mark: the hash of the kernel a boot was about to start while it stood unproven (mark.rs), or None where the entry carries none.
    pub tried: Option<[u8; 32]>,
}

/// A hash that is present must be 32 bytes: the engine refuses the block otherwise (None here), and a field of another type is no hash at all.
fn whole(hash: &[u8]) -> Option<bool> {
    (hash.len() == 32).then_some(true)
}

/// A root entry of the board's geometry, or None for anything else.
pub fn root(block: &Block, geometry: Geometry) -> Option<Root> {
    let mut f = Fields::open(block, b"manifestus.root")?;
    let (mut generation, mut prev, mut erase, mut blocks, mut ring, mut at, mut was, mut since, mut stay, mut time) = (None, false, None, None, None, None, None, None, false, false);
    let mut tried = None;
    for (name, value) in &mut f {
        match (name, value) {
            (b"gen", Value::Unsigned(v)) => generation = Some(v),
            (b"prev", Value::Hash(b'p', h)) => prev = whole(h)?,
            // A mark that is not 32 bytes is no hash, and the engine refuses the entry.
            (b"tried", Value::Hash(b'b', h)) => tried = Some(h.try_into().ok()?),
            (b"erase", Value::Unsigned(v)) => erase = Some(v),
            (b"blocks", Value::Unsigned(v)) => blocks = Some(v),
            (b"ring", Value::Unsigned(v)) => ring = Some(v),
            (b"at", Value::Unsigned(v)) => at = Some(v),
            (b"was", Value::Unsigned(v)) => was = Some(v),
            (b"since", Value::Unsigned(v)) => since = Some(v),
            (b"stay", Value::Unsigned(_)) => stay = true,
            (b"time", Value::Time) => time = true,
            _ => {}
        }
    }
    if f.malformed || !prev || !stay || !time {
        return None;
    }
    let (erase, blocks, ring) = (erase?, blocks?, ring?);
    // WHY: three exponents read from the block, each narrowed to eight bits and shifted by. PROOF: 260 would narrow to 4 and pass for it, and 200 would shift past the type; the engine refuses the same entries.
    if erase > 32 || blocks > 32 || ring == 0 || ring > 32 {
        return None;
    }
    if Geometry::new(erase as u8, blocks as u8)? != geometry {
        return None;
    }
    Some(Root { generation: generation?, ring_log2: ring as u8, at: at?, was: was?, since: since?, tried })
}

/// Which of the two kernels a spine entry places.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    /// The active kernel.
    Active,
    /// The kernel before it: always one that proved itself while it was active.
    Before,
}

/// Where one kernel lies (manifestus `KernelPlace`), without its runs: those are walked from the entry's block (`Runs`), however many there are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    /// BLAKE3 of the kernel's bytes.
    pub hash: [u8; 32],
    /// The kernel's length in bytes.
    pub size: u64,
    /// The signature's letter (`e` for Ed25519), where its bytes start in the entry's block, and how many.
    pub signature_kind: u8,
    pub signature_at: usize,
    pub signature_len: usize,
    /// Its furrows: the sum of its runs' counts.
    pub furrows: u64,
}

/// What the seed takes from a spine entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spine {
    pub generation: u64,
    pub ring_log2: u8,
    /// The tract's length in blocks, as the entry says it.
    pub tract_blocks: u64,
    pub active: Option<Place>,
    /// The active kernel has run and said so.
    pub proven: bool,
    pub before: Option<Place>,
}

/// Payload bytes one furrow carries (manifestus `furrow_capacity`): the block less its header and 1 << 7.
pub const FURROW_CAPACITY: u64 = (BLOCK - BODY - (1 << 7)) as u64;

/// The field names of one kernel's runs: its starts and its counts.
const fn names(which: Which) -> (&'static [u8], &'static [u8]) {
    match which {
        Which::Active => (b"ks", b"kc"),
        Which::Before => (b"bs", b"bc"),
    }
}

/// One kernel's runs, in order, from the entry's block: the i-th start with the i-th count, as the engine pairs them.
/// Two cursors walk the same block, one stopping at each start and one at each count, so no run is ever stored and no count of runs is fixed.
pub struct Runs<'a> {
    starts: Fields<'a>,
    counts: Fields<'a>,
    names: (&'static [u8], &'static [u8]),
}

impl<'a> Runs<'a> {
    /// The runs of `which` in a block `spine` has accepted. A block it would refuse gives runs that mean nothing, and no read outside the block.
    pub fn of(block: &'a Block, which: Which) -> Runs<'a> {
        // A cursor at the block's end, for a block that is no spine entry: it yields nothing.
        let fields = Fields::open(block, b"manifestus.spine").unwrap_or_else(|| Fields::ended(block));
        Runs { starts: fields, counts: fields, names: names(which) }
    }
}

/// The next unsigned field of this name.
fn next_named(fields: &mut Fields, name: &[u8]) -> Option<u64> {
    fields.find_map(|(n, v)| match v {
        Value::Unsigned(x) if n == name => Some(x),
        _ => None,
    })
}

/// What a walk over a place's runs found at one step.
enum Run {
    Pair(u64, u64),
    /// Both lists ended together.
    End,
    /// One list is longer than the other.
    Unpaired,
}

impl Runs<'_> {
    fn step(&mut self) -> Run {
        match (next_named(&mut self.starts, self.names.0), next_named(&mut self.counts, self.names.1)) {
            (Some(s), Some(c)) => Run::Pair(s, c),
            (None, None) => Run::End,
            _ => Run::Unpaired,
        }
    }
}

impl Iterator for Runs<'_> {
    type Item = (u64, u64);

    fn next(&mut self) -> Option<(u64, u64)> {
        match self.step() {
            Run::Pair(s, c) => Some((s, c)),
            _ => None,
        }
    }
}

/// One kernel's place held to the tract and to its size, as the engine's `PlaceFields::finish` holds it.
/// `Ok(None)`: no field of it is written. `Err`: the entry is refused.
fn place(block: &Block, which: Which, tract_blocks: u64, hash: Option<[u8; 32]>, signature: Option<(u8, usize, usize)>, size: Option<u64>) -> Result<Option<Place>, ()> {
    let mut runs = Runs::of(block, which);
    let mut total = 0u64;
    let mut any = false;
    loop {
        match runs.step() {
            Run::End => break,
            Run::Unpaired => return Err(()),
            Run::Pair(start, count) => {
                any = true;
                // WHY: a run's start and count are read from the block, and the seed adds them to find the blocks to read. PROOF: a sum past 2^64 wraps to a small block number; a run past the tract is a read of some other part of the half; a total above the tract names blocks twice.
                let end = start.checked_add(count).ok_or(())?;
                if count == 0 || end > tract_blocks {
                    return Err(());
                }
                total = total.checked_add(count).filter(|&t| t <= tract_blocks).ok_or(())?;
            }
        }
    }
    if hash.is_none() && signature.is_none() && size.is_none() && !any {
        return Ok(None);
    }
    let (Some(hash), Some((signature_kind, signature_at, signature_len)), Some(size)) = (hash, signature, size) else { return Err(()) };
    // The size is what its furrows carry, each one full but the last. WHY: the size is from the block and bounds every copy into the destination. PROOF: with this held, a kernel of `total` furrows is at most `total` capacities long.
    if !any || size == 0 || size.div_ceil(FURROW_CAPACITY) != total {
        return Err(());
    }
    Ok(Some(Place { hash, size, signature_kind, signature_at, signature_len, furrows: total }))
}

/// A spine entry, or None for anything the engine's decoder refuses.
pub fn spine(block: &Block) -> Option<Spine> {
    let mut f = Fields::open(block, b"manifestus.spine")?;
    let (mut generation, mut prev, mut ring, mut tract, mut hamt, mut hamtat, mut plow, mut live, mut time, mut reap) = (None, false, None, None, false, false, None, false, false, None);
    let (mut hashes, mut signatures, mut sizes) = ([None; 2], [None; 2], [None; 2]);
    let mut proven = false;
    for (name, value) in &mut f {
        match (name, value) {
            (b"gen", Value::Unsigned(v)) => generation = Some(v),
            (b"prev", Value::Hash(b'p', h)) => prev = whole(h)?,
            (b"ring", Value::Unsigned(v)) => ring = Some(v),
            (b"tract", Value::Unsigned(v)) => tract = Some(v),
            (b"hamt", Value::Hash(b'p', h)) => hamt = whole(h)?,
            (b"hamtat", Value::Unsigned(_)) => hamtat = true,
            (b"plow", Value::Unsigned(v)) => plow = Some(v),
            (b"reap", Value::Unsigned(v)) => reap = Some(v),
            (b"live", Value::Unsigned(_)) => live = true,
            (b"time", Value::Time) => time = true,
            (b"khash", Value::Hash(b'b', h)) => hashes[0] = Some(h.try_into().ok()?),
            (b"bhash", Value::Hash(b'b', h)) => hashes[1] = Some(h.try_into().ok()?),
            (b"ksig", Value::Signature(kind, bytes, at)) => signatures[0] = Some((kind, at, bytes.len())),
            (b"bsig", Value::Signature(kind, bytes, at)) => signatures[1] = Some((kind, at, bytes.len())),
            (b"ksize", Value::Unsigned(v)) => sizes[0] = Some(v),
            (b"bsize", Value::Unsigned(v)) => sizes[1] = Some(v),
            (b"kproven", Value::Unsigned(v)) => proven = v == 1,
            _ => {}
        }
    }
    if f.malformed || !prev || !hamt || !hamtat || !live || !time {
        return None;
    }
    let (generation, ring, tract_blocks, plow) = (generation?, ring?, tract?, plow?);
    let active = place(block, Which::Active, tract_blocks, hashes[0], signatures[0], sizes[0]).ok()?;
    let before = place(block, Which::Before, tract_blocks, hashes[1], signatures[1], sizes[1]).ok()?;
    if active.is_none() && (before.is_some() || proven) {
        return None;
    }
    // WHY: read from the block, narrowed to eight bits and shifted by. PROOF: as in `root`.
    if ring == 0 || ring > 32 || tract_blocks == 0 {
        return None;
    }
    // The engine's own invariants of the cursors: an entry that breaks them is one it never wrote and will not open.
    if let Some(reap) = reap {
        if reap > plow || plow - reap > tract_blocks {
            return None;
        }
    }
    // WHY: the engine adds the two. PROOF: an entry whose sum wraps is one it refuses, so it is no head there and must be none here.
    plow.checked_add(tract_blocks)?;
    Some(Spine { generation, ring_log2: ring as u8, tract_blocks, active, proven, before })
}

/// What one slot of an append ring holds, to the head search: a valid entry and its generation, nothing (erased or never written: below every generation), or something that cannot be compared.
pub enum Probe<T> {
    Valid(u64, T),
    Empty,
    Corrupt,
}

/// The newest valid entry among slots `lo..=hi` of an append ring, as (slot, generation, entry): manifestus `search_head`, step for step.
/// It bisects on the rotated-maximum invariant and searches both halves of the range around a Corrupt slot, keeping the higher generation.
/// It calls itself only there, each time on a range half as long, so the depth is at most the ring's exponent plus one (33 at the most a geometry allows), and a frame holds no block.
pub fn search_head<T>(mut lo: u64, mut hi: u64, at: &mut dyn FnMut(u64) -> Probe<T>) -> Option<(u64, u64, T)> {
    let mut lo_entry = loop {
        if lo > hi {
            return None;
        }
        match at(lo) {
            Probe::Corrupt => lo += 1,
            Probe::Empty => break None,
            Probe::Valid(g, e) => break Some((g, e)),
        }
    };
    let mut lo_slot = lo;
    while lo < hi {
        let mid = lo + ((hi - lo + 1) >> 1);
        match at(mid) {
            Probe::Corrupt => {
                let left = search_head(lo, mid - 1, at);
                let right = search_head(mid, hi, at);
                return match (left, right) {
                    (Some(x), Some(y)) => Some(if x.1 >= y.1 { x } else { y }),
                    (x, None) => x,
                    (None, y) => y,
                };
            }
            Probe::Valid(g, e) if lo_entry.as_ref().is_none_or(|(l, _)| g > *l) => {
                lo = mid;
                lo_slot = mid;
                lo_entry = Some((g, e));
            }
            _ => hi = mid - 1,
        }
    }
    lo_entry.map(|(g, e)| (lo_slot, g, e))
}
