//! The seed's reader: from a block device in two halves to a verified kernel in memory, or a typed reason there is none (docs/SEED.md "Execution Flow", steps 3 to 7).
//!
//! What it does, in order:
//! 0. Searches the root ring at block 0 of a half, of the geometry the board gives, for the newest valid root entry.
//! 1. Searches the spine's residence the root entry names (`at`), from the slot its first entry went to; if nothing valid is there, the residence before it (`was`).
//! 2. Reads the kernels' places from that one spine entry.
//! 3. Chooses a kernel as the engine's `Kernels::to_start` does (`first_choice`), the try-once mark read from the root entry of step 0.
//! 4. Reads its furrows in order into the destination, each held to its seal, its owner key and its index, then the whole to the place's size, BLAKE3 and Ed25519 signature.
//! 5. For an unproven active kernel not tried before: appends the root entry that marks it tried (mark.rs), before it is returned to be started.
//!
//! No allocator: two 4 KiB buffers the caller gives (`Scratch`), the destination slice, and small values on the stack.
//! No keys beyond the pinned public key. One write: the try-once mark, a root entry appended before an unproven kernel is started (mark.rs).
//!
//! The two halves (docs/ONE-VAULT.md open item 10, not answered): a block is read from half 0, and from half 1 only when half 0's copy cannot be read or fails its checks (the boot read path's rule).
//! An erased block on half 0 is not a failure, so a half 0 that is validly behind half 1 is believed; the engine's own open reads both root rings and keeps the higher generation.
//!
//! Every length, count and position read from storage is external input: a block's seal is an unkeyed hash, so each is bounded where it is used.

#![no_std]

mod entry;
mod mark;
mod walk;

pub use mark::{marked, record, Unwritten, Writes};
pub use entry::{root, search_head, spine, Geometry, Place, Probe, Root, Runs, Spine, Which, FURROW_CAPACITY};
pub use walk::{sealed, Block, BLOCK};

use walk::{Fields, Value};

/// One of the two halves of the ferros partition: each holds a root ring copy at its block 0 and the tract after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Half {
    Zero,
    One,
}

/// The length in blocks of each half of a partition of `partition_blocks` blocks: the length halved, rounded down.
/// An odd partition's last block belongs to neither half.
/// The one place the halving is written: the seed reads its halves thru it (seed/src/cold.rs) and whatever writes a vault for the seed to read places its halves thru it too (tools/onevault-image).
pub const fn half_blocks(partition_blocks: u64) -> u64 {
    partition_blocks >> 1
}

/// The first block of `half`, counted from the partition's first block: half 0 at the start, half 1 right after half 0.
pub const fn half_first(partition_blocks: u64, half: Half) -> u64 {
    match half {
        Half::Zero => 0,
        Half::One => half_blocks(partition_blocks),
    }
}

/// A read that did not return a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unread;

/// The seed's whole view of storage: 4 KiB blocks of two halves, read only.
pub trait Blocks {
    /// The length of one half in blocks: every block the core reads is below it.
    fn half_blocks(&self) -> u64;
    /// Block `block` of `half` into `into`.
    fn read(&mut self, half: Half, block: u64, into: &mut Block) -> Result<(), Unread>;
}

/// Whether a boot has already tried the active kernel while it stands unproven (manifestus `TryOnceMark`): `Tried` where the newest root entry's mark names the active kernel's hash (`Root::tried`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Untried,
    Tried,
}

/// How a kernel's signature is checked.
#[derive(Debug, Clone, Copy)]
pub enum Trust<'a> {
    /// Ed25519 under the public key the seed is built with.
    Pinned(&'a [u8; 32]),
    /// A development seed with no key built in (the key bytes all zero, as the seed has always treated them): the hash alone is checked.
    /// Not in a production seed (cfg ferros_production, build.rs): there every kernel is held to the built-in key.
    #[cfg(not(ferros_production))]
    Unsigned,
}

/// Why one kernel could not be started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fail {
    /// The place's signature is not Ed25519 of 64 bytes.
    SignatureKind,
    /// The signature does not verify under the pinned key.
    Signature,
    /// The kernel is longer than the destination.
    Destination,
    /// A run reaches past the half.
    RunPastHalf,
    /// This furrow failed its seal, owner, index or read on both halves.
    Furrow(u64),
    /// The furrows' payloads do not add up to the place's size.
    Size,
    /// The bytes read do not hash to the place's hash.
    Hash,
}

/// Why the seed cannot start anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Halt {
    /// The board's root ring is longer than the half.
    RootRingPastHalf,
    /// No valid root entry of the board's geometry on either half.
    NoRoot,
    /// Neither residence the root entry names holds a valid spine entry inside the half.
    NoSpine,
    /// The newest spine entry places no kernel.
    NoKernel,
    /// The last kernel the policy allowed could not be started.
    Kernel(Which, Fail),
}

/// What the core saw, for the device's breadcrumbs and for the tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// A block's copy on half 0 could not be read or failed its checks, and half 1's served.
    SecondHalfServed(u64),
    /// Both copies of a block the core needed failed.
    BothHalvesFailed(u64),
    Root(Root),
    /// The spine's newest entry: its residence's first block, whether that is the residence before (`was`), its generation.
    SpineHead { residence: u64, was: bool, generation: u64 },
    Trying(Which),
    /// The first `size` bytes of the destination are about to be written with this kernel: its size fits the destination and its signature has passed.
    /// The device prepares that memory's cache lines on this (seed/src/main.rs), before the first byte lands.
    Filling(Which, u64),
    Failed(Which, Fail),
    /// The try-once mark is recorded: the root entry of this generation, appended by this boot.
    Marked(u64),
    /// The mark is on half 0 and half 1 did not take it.
    MarkOnOneHalf,
    /// The mark's write failed.
    MarkUnrecorded,
}

/// Where the core reports what it saw.
pub trait Watch {
    fn note(&mut self, event: Event);
}

/// A watch that keeps nothing.
pub struct Unwatched;

impl Watch for Unwatched {
    fn note(&mut self, _: Event) {}
}

/// The two blocks the core works in: on the device they lie in the seed's own memory, in the tests on the stack.
pub struct Scratch {
    /// The block being read.
    pub block: Block,
    /// The spine's newest entry, kept while the kernel's runs are walked from it.
    pub head: Block,
}

impl Scratch {
    pub const fn new() -> Scratch {
        Scratch { block: [0; BLOCK], head: [0; BLOCK] }
    }
}

impl Default for Scratch {
    fn default() -> Scratch {
        Scratch::new()
    }
}

/// A kernel loaded at the start of the destination and verified.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Start {
    pub which: Which,
    pub hash: [u8; 32],
    /// Its length in bytes: the destination's first `size` bytes are the kernel.
    pub size: u64,
    pub root_generation: u64,
    pub spine_generation: u64,
    /// The mark was recorded by this boot for this start (an unproven active kernel, not tried before).
    pub marked: bool,
}

// ---------------------------------------------------------------------------------------------------------------------------------------------- policy

/// The kernel a boot tries first, from the entry and the mark alone: manifestus `Kernels::to_start`.
/// The active one if it is proven or has not been tried; the one before it if the active one was tried and never proved itself; the active one again where there is none before it.
pub fn first_choice(spine: &Spine, mark: Mark) -> Option<Which> {
    match (spine.active.is_some(), spine.before.is_some()) {
        (true, true) if !spine.proven && mark == Mark::Tried => Some(Which::Before),
        (true, _) => Some(Which::Active),
        _ => None,
    }
}

/// POLICY, the owner's to change (docs/ONE-VAULT.md open item 11, not answered): what follows a kernel that cannot be started on either half.
/// As built: the active kernel failing goes to the kernel before, when there is one; anything else halts.
/// A failed kernel before is never answered with an active kernel that was already tried and never proved itself.
pub fn after_failure(failed: Which, before_exists: bool) -> Option<Which> {
    match (failed, before_exists) {
        (Which::Active, true) => Some(Which::Before),
        _ => None,
    }
}

/// POLICY, the owner's to change: what follows a mark that could not be recorded for an unproven active kernel that is otherwise ready to start.
/// As built: the kernel before is started instead when there is one (an unrecorded trial could repeat at every boot); the only kernel there is starts all the same.
pub fn after_unrecorded_mark(before_exists: bool) -> Which {
    if before_exists { Which::Before } else { Which::Active }
}

// ------------------------------------------------------------------------------------------------------------------------------------------------ reads

/// Read one block and hold it to `good`: half 0's copy, and half 1's only when half 0's cannot be read or is not good.
/// The buffer holds the copy the answer is about.
pub(crate) fn read_good<D: Blocks, W: Watch, T>(dev: &mut D, watch: &mut W, block: u64, buffer: &mut Block, good: &mut dyn FnMut(&Block) -> Option<T>) -> Option<T> {
    if dev.read(Half::Zero, block, buffer).is_ok() {
        if let Some(t) = good(buffer) {
            return Some(t);
        }
    }
    if dev.read(Half::One, block, buffer).is_ok() {
        if let Some(t) = good(buffer) {
            watch.note(Event::SecondHalfServed(block));
            return Some(t);
        }
    }
    None
}

/// One ring slot, classified for the head search: Empty for a zero block on half 0, Valid for a block that passes `valid` on either half, else Corrupt.
fn probe<D: Blocks, W: Watch, T>(dev: &mut D, watch: &mut W, block: u64, buffer: &mut Block, valid: &dyn Fn(&Block) -> Option<(u64, T)>) -> Probe<T> {
    enum Seen<T> {
        Empty,
        Valid(u64, T),
    }
    let seen = read_good(dev, watch, block, buffer, &mut |b| {
        if b.iter().all(|&x| x == 0) {
            return Some(Seen::Empty);
        }
        valid(b).map(|(g, t)| Seen::Valid(g, t))
    });
    match seen {
        Some(Seen::Empty) => Probe::Empty,
        Some(Seen::Valid(g, t)) => Probe::Valid(g, t),
        None => Probe::Corrupt,
    }
}

/// The newest valid root entry of the board's geometry.
pub fn find_root<D: Blocks, W: Watch>(dev: &mut D, watch: &mut W, geometry: Geometry, buffer: &mut Block) -> Result<Root, Halt> {
    let pages = geometry.pages();
    // WHY: the half's length comes from the partition table, and the geometry from the board. PROOF: a ring longer than the half would have its upper slots read from past the half's end.
    if pages > dev.half_blocks() {
        return Err(Halt::RootRingPastHalf);
    }
    let found = search_head(0, pages - 1, &mut |slot| {
        probe(dev, watch, slot, buffer, &|b| {
            let r = root(b, geometry)?;
            (r.generation & (pages - 1) == slot).then_some((r.generation, r))
        })
    });
    found.map(|(_, _, r)| r).ok_or(Halt::NoRoot)
}

/// The newest valid spine entry in the residence at `base`, searched from the slot `since` names, left in `head`: its generation, or None where the residence holds none or does not lie inside the half.
fn find_spine_at<D: Blocks, W: Watch>(dev: &mut D, watch: &mut W, ring_log2: u8, base: u64, since: u64, scratch: &mut Scratch) -> Option<Spine> {
    let n = 1u64 << ring_log2;
    // WHY: the residence's first block is read from the root entry. PROOF: a residence that ends past the half (or whose end wraps past 2^64) would be read from blocks that are not the half's.
    if base.checked_add(n).is_none_or(|end| end > dev.half_blocks()) {
        return None;
    }
    let mask = n - 1;
    let first = since & mask;
    let valid = |slot: u64| {
        move |b: &Block| {
            let s = spine(b)?;
            (s.ring_log2 == ring_log2 && s.generation & mask == slot).then_some((s.generation, ()))
        }
    };
    let (place, generation, ()) = search_head(0, mask, &mut |place| {
        let slot = (place + first) & mask;
        probe(dev, watch, base + slot, &mut scratch.block, &valid(slot))
    })?;
    // The head again, into the buffer it is kept in: the search's buffer went on to other slots after it.
    let slot = (place + first) & mask;
    read_good(dev, watch, base + slot, &mut scratch.head, &mut |b| spine(b).filter(|s| s.ring_log2 == ring_log2 && s.generation == generation))
}

/// The spine's newest entry, left in `scratch.head`: at the root entry's `at`, or at `was` when `at` holds nothing valid.
/// The residence at `was` served its whole residency before the spine left it (the engine refuses a residency of no rotations), so every slot of it is written and it is searched from slot 0.
pub fn find_spine<D: Blocks, W: Watch>(dev: &mut D, watch: &mut W, root: &Root, scratch: &mut Scratch) -> Result<Spine, Halt> {
    if let Some(s) = find_spine_at(dev, watch, root.ring_log2, root.at, root.since, scratch) {
        watch.note(Event::SpineHead { residence: root.at, was: false, generation: s.generation });
        return Ok(s);
    }
    if root.was != root.at {
        if let Some(s) = find_spine_at(dev, watch, root.ring_log2, root.was, 0, scratch) {
            watch.note(Event::SpineHead { residence: root.was, was: true, generation: s.generation });
            return Ok(s);
        }
    }
    Err(Halt::NoSpine)
}

/// The vault key a kernel is stored under (manifestus `kernel_key`).
pub fn kernel_key(hash: &[u8; 32]) -> [u8; 32] {
    blake3::derive_key("manifestus 2026-12-10 kernel", hash)
}

/// One furrow of the value under `key`, at index `index`: where its payload lies in the block, or None for a block that is not that furrow (manifestus `check_furrows`).
fn furrow(block: &Block, key: &[u8; 32], index: u64) -> Option<(usize, usize)> {
    let mut f = Fields::open(block, b"manifestus.furrow")?;
    let (mut owner, mut i, mut payload) = (None, None, None);
    for (name, value) in &mut f {
        match (name, value) {
            (b"key", Value::Hash(b'p', h)) => owner = Some(<[u8; 32]>::try_from(h).ok()?),
            (b"i", Value::Unsigned(v)) => i = Some(v),
            (b"v", Value::Wrapped(bytes, at)) => payload = Some((at, bytes.len())),
            _ => {}
        }
    }
    if f.malformed || owner? != *key || i? != index {
        return None;
    }
    payload
}

/// The label in the bytes a seed's signature is over: English, the version word last (zil, the first).
pub const SEED_LABEL: &[u8; 15] = b"ferros seed zil";
/// The label in the bytes a kernel's signature is over.
pub const KERNEL_LABEL: &[u8; 17] = b"ferros kernel zil";

/// The bytes a ferros signature is over: the label, one zero byte, then the 32 bytes of the BLAKE3 of the thing signed.
/// A signature made for one kind of thing is then no signature on another, and none on a bare hash signed for some other purpose under the same key.
/// The zero byte ends the label (no label holds one), so no label's message is the start of another's.
pub struct Message {
    bytes: [u8; 64],
    length: usize,
}

impl Message {
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.length]
    }
}

/// The message for `label` (SEED_LABEL or KERNEL_LABEL) and `hash`.
/// A label longer than 31 bytes does not fit the 64 and panics here, at the first use of a new label, in a test.
pub fn message(label: &[u8], hash: &[u8; 32]) -> Message {
    let mut bytes = [0u8; 64];
    bytes[..label.len()].copy_from_slice(label);
    bytes[label.len() + 1..label.len() + 33].copy_from_slice(hash);
    Message { bytes, length: label.len() + 33 }
}

/// Whether `signature` is `public`'s Ed25519 signature over the labelled message for `hash`.
/// The one check, for the seed's own bytes and for a kernel's; there is no reader for a signature over the bare hash.
pub fn signed(label: &[u8], public: &[u8; 32], hash: &[u8; 32], signature: &[u8]) -> bool {
    let (Ok(key), Ok(signature)) = (ed25519_compact::PublicKey::from_slice(public), ed25519_compact::Signature::from_slice(signature)) else { return false };
    key.verify(message(label, hash).as_bytes(), &signature).is_ok()
}

/// Read and verify one kernel a spine entry places, into the start of `destination`.
/// The signature first (it is over the place's hash, so an unsigned place costs no read), then every furrow, then the size and the hash of what was read.
/// On any failure the destination holds bytes that must not be started.
pub fn load<D: Blocks, W: Watch>(dev: &mut D, watch: &mut W, geometry: Geometry, trust: Trust, scratch: &mut Scratch, which: Which, place: &Place, destination: &mut [u8]) -> Result<(), Fail> {
    // WHY: the size is from the spine entry, the destination is the memory the board gives the kernel. PROOF: every copy below is inside `..size`, so a size above the destination would write past it.
    if place.size > destination.len() as u64 {
        return Err(Fail::Destination);
    }
    let size = place.size as usize;
    match trust {
        Trust::Pinned(public) => {
            if place.signature_kind != b'e' || place.signature_len != 64 {
                return Err(Fail::SignatureKind);
            }
            // The place's position and length were taken from this same block's walk (`spine`), inside it.
            if !signed(KERNEL_LABEL, public, &place.hash, &scratch.head[place.signature_at..place.signature_at + place.signature_len]) {
                return Err(Fail::Signature);
            }
        }
        #[cfg(not(ferros_production))]
        Trust::Unsigned => {}
    }
    watch.note(Event::Filling(which, place.size));
    let key = kernel_key(&place.hash);
    let tract_base = geometry.pages();
    let mut hasher = blake3::Hasher::new();
    let (mut index, mut filled) = (0u64, 0usize);
    for (start, count) in Runs::of(&scratch.head, which) {
        // WHY: `spine` held the run to the tract's length, and that length is itself a field of the entry. PROOF: a tract said to be longer than the half would put this run's blocks past the half's end; `start + count` cannot wrap (`spine` checked it), and the tract's base added to it is checked here.
        if tract_base.checked_add(start + count).is_none_or(|end| end > dev.half_blocks()) {
            return Err(Fail::RunPastHalf);
        }
        for j in 0..count {
            let (at, len) = read_good(dev, watch, tract_base + start + j, &mut scratch.block, &mut |b| furrow(b, &key, index)).ok_or_else(|| {
                watch.note(Event::BothHalvesFailed(tract_base + start + j));
                Fail::Furrow(index)
            })?;
            // WHY: a furrow's payload length is from the furrow. PROOF: `filled` is at most `size` (this check, every time round), so the subtraction cannot wrap, and a payload longer than what is left of the size would be copied past it.
            if len > size - filled {
                return Err(Fail::Size);
            }
            destination[filled..filled + len].copy_from_slice(&scratch.block[at..at + len]);
            hasher.update(&destination[filled..filled + len]);
            filled += len;
            index += 1;
        }
    }
    if filled != size {
        return Err(Fail::Size);
    }
    if hasher.finalize().as_bytes() != &place.hash {
        return Err(Fail::Hash);
    }
    Ok(())
}

/// Everything, in order: the root ring, the spine, the choice, the kernel read and verified into `destination`, the mark recorded for an unproven kernel (the one write: `record`).
/// `root_generation` in the answer is the root entry the boot read, not the mark's own entry (`Event::Marked` has that).
/// `Ok`: the destination's first `size` bytes are a kernel to start. `Err`: nothing in the destination may be started.
pub fn boot<D: Writes, W: Watch>(dev: &mut D, geometry: Geometry, trust: Trust, scratch: &mut Scratch, destination: &mut [u8], watch: &mut W) -> Result<Start, Halt> {
    let root = find_root(dev, watch, geometry, &mut scratch.block)?;
    watch.note(Event::Root(root));
    let spine = find_spine(dev, watch, &root, scratch)?;
    let active = spine.active.ok_or(Halt::NoKernel)?;
    let before_exists = spine.before.is_some();
    // The mark: tried where the newest root entry names the active kernel. It matters only to an unproven active kernel.
    let seen = if root.tried == Some(active.hash) { Mark::Tried } else { Mark::Untried };
    let mut which = first_choice(&spine, seen).ok_or(Halt::NoKernel)?;
    // Whether the mark's write has failed: the kernel before is then being started in the active one's place, and a failure of it ends the boot.
    let mut unrecorded = false;
    loop {
        // `first_choice` and the two policies name the kernel before only where the entry places one.
        let place = match which {
            Which::Active => active,
            Which::Before => spine.before.ok_or(Halt::NoKernel)?,
        };
        watch.note(Event::Trying(which));
        match load(dev, watch, geometry, trust, scratch, which, &place, destination) {
            Ok(()) => {
                let mut marked = false;
                if which == Which::Active && !spine.proven && seen == Mark::Untried && !unrecorded {
                    // The kernel is whole in the destination and both of the scratch's blocks are free: the spine entry's runs have been walked.
                    if let Ok(generation) = record(dev, watch, geometry, &root, &active.hash, scratch) {
                        watch.note(Event::Marked(generation));
                        marked = true;
                    } else {
                        watch.note(Event::MarkUnrecorded);
                        unrecorded = true;
                        if after_unrecorded_mark(before_exists) == Which::Before {
                            // The spine's newest entry again: the mark's write worked in both of the scratch's blocks, and the kernel before is read by the runs in that entry.
                            if find_spine(dev, watch, &root, scratch)?.generation != spine.generation {
                                return Err(Halt::NoSpine);
                            }
                            which = Which::Before;
                            continue;
                        }
                    }
                }
                return Ok(Start { which, hash: place.hash, size: place.size, root_generation: root.generation, spine_generation: spine.generation, marked });
            }
            Err(fail) => {
                watch.note(Event::Failed(which, fail));
                match after_failure(which, before_exists) {
                    Some(next) if !unrecorded => which = next,
                    _ => return Err(Halt::Kernel(which, fail)),
                }
            }
        }
    }
}
