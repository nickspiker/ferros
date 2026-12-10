//! The try-once mark, and the seed's one write (the owner, 2026-12-10: "add the try once mark"; docs/VAULT_ROOT.md "The try-once mark").
//!
//! Before an unproven kernel is started, a root entry is appended that is the newest root entry again with one field more: `tried`, the kernel's hash.
//! A boot that finds the active kernel unproven and named there passes it over for the kernel before (`first_choice`).
//! The entry is made here from the newest entry's own bytes, with no allocator and no encoder but three small forms (a name, an unsigned, a 32-byte hash), and it is byte for byte the entry the engine makes for the same thing (manifestus `append_tried`; tests/mark.rs holds the two together).
//! It is written as the engine's `append_root` writes: the page its generation names, its erase block erased first when that page is the block's first, a page that is not erased passed over, half 0 then half 1, each write flushed, read back and compared, tried twice.

use crate::entry::{self, Geometry, Root};
use crate::walk::{Block, Fields, BLOCK, BODY};
use crate::{Blocks, Event, Half, Watch};

/// A write that is not on the medium.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unwritten;

/// Storage the seed may write: the root ring's pages, and nothing else is ever written thru it.
pub trait Writes: Blocks {
    /// `from` to block `block` of `half`.
    fn write(&mut self, half: Half, block: u64, from: &Block) -> Result<(), Unwritten>;
    /// Every write so far is on the medium, past the device's own write cache.
    fn flush(&mut self) -> Result<(), Unwritten>;
}

/// An erased page, as the rings read one: all zeros.
static ERASED: Block = [0; BLOCK];

/// Bytes laid into a block one after another.
struct Put<'a> {
    out: &'a mut Block,
    at: usize,
}

impl Put<'_> {
    fn bytes(&mut self, bytes: &[u8]) -> Option<()> {
        // WHY: the pairs copied are another entry's, read from storage, and the new entry is longer than it (the mark, and a generation that may take a byte more). PROOF: `at` is at most the block's length (this check, every time), so the subtraction cannot wrap, and an entry already near 4 KiB would otherwise be copied past the block.
        if bytes.len() > BLOCK - self.at {
            return None;
        }
        self.out[self.at..self.at + bytes.len()].copy_from_slice(bytes);
        self.at += bytes.len();
        Some(())
    }

    /// A `d` name: these names are a few letters, so the length is one byte under the marker `3`.
    fn name(&mut self, name: &[u8]) -> Option<()> {
        self.bytes(&[b'd', b'3', name.len() as u8])?;
        self.bytes(name)
    }

    /// A `u` value: the narrowest of 1, 2, 4 and 8 big-endian bytes that holds it, under its marker `3` to `6`.
    fn unsigned(&mut self, v: u64) -> Option<()> {
        let log2 = if v >> 8 == 0 {
            0
        } else if v >> 16 == 0 {
            1
        } else if v >> 32 == 0 {
            2
        } else {
            3
        };
        let width = 1usize << log2;
        self.bytes(&[b'u', b'3' + log2])?;
        self.bytes(&v.to_be_bytes()[8 - width..])
    }

    /// A 32-byte hash of letter `kind`.
    fn hash(&mut self, kind: u8, hash: &[u8]) -> Option<()> {
        self.bytes(&[b'h', kind, b'3', 31])?;
        self.bytes(hash)
    }
}

/// The root entry after `newest`, saying the same and naming `tried`: generation `generation`, chained to `newest` by its seal, every other pair as it stands and in its order, an older mark dropped, the new one last. None for a block that is no root entry, or one with no room for the mark.
pub fn marked(newest: &Block, generation: u64, tried: &[u8; 32], out: &mut Block) -> Option<()> {
    let mut fields = Fields::open(newest, b"manifestus.root")?;
    *out = ERASED;
    let mut put = Put { out, at: 0 };
    // The header, whose seal is written below, and the schema's name.
    put.bytes(&newest[..fields.position()])?;
    loop {
        let from = fields.position();
        let Some((name, _)) = fields.next() else { break };
        match name {
            b"gen" => {
                put.name(name)?;
                put.unsigned(generation)?;
            }
            // The chain: a sealed block's seal is the hash of its body, which is what the engine chains by (`RootEntry::body_hash`).
            b"prev" => {
                put.name(name)?;
                put.hash(b'p', &newest[8..40])?;
            }
            b"tried" => {}
            _ => put.bytes(&newest[from..fields.position()])?,
        }
    }
    if fields.malformed {
        return None;
    }
    put.name(b"tried")?;
    put.hash(b'b', tried)?;
    let seal = *blake3::hash(&out[BODY..]).as_bytes();
    out[8..40].copy_from_slice(&seal);
    Some(())
}

/// One page written to one half and held to what was asked: write, flush, read back, compare; once more if that fails.
/// `back` is where the page is read back to.
fn write_held<D: Writes>(dev: &mut D, half: Half, block: u64, from: &Block, back: &mut Block) -> Result<(), Unwritten> {
    for _ in 0..2 {
        if dev.write(half, block, from).is_ok() && dev.flush().is_ok() && dev.read(half, block, back).is_ok() && back == from {
            return Ok(());
        }
    }
    Err(Unwritten)
}

/// Record that this boot is about to try the kernel of hash `tried`: the seed's one write. The generation of the root entry written.
/// `root` is the newest root entry, as `find_root` gave it. Both of `scratch`'s blocks are used; nothing of the kernel's is in them (it is in the destination by now).
/// Half 0 must hold every step, or nothing more is written and the mark is not recorded. Half 1 failing leaves the mark on half 0 alone, which is the half every boot reads first; it is said (`Event::MarkOnOneHalf`).
/// A power cut at any write leaves the newest entry before this one valid and findable: the page written is never its page, and the erase block erased is never its block (a ring is two erase blocks at the least).
pub fn record<D: Writes, W: Watch>(dev: &mut D, watch: &mut W, geometry: Geometry, root: &Root, tried: &[u8; 32], scratch: &mut crate::Scratch) -> Result<u64, Unwritten> {
    let pages = geometry.pages();
    let block_pages = 1u64 << geometry.block_pages_log2();
    // The newest entry again, into the buffer it is copied from: the search's buffer went on to other slots after it.
    crate::read_good(dev, watch, root.generation & (pages - 1), &mut scratch.head, &mut |b| entry::root(b, geometry).filter(|r| r.generation == root.generation)).ok_or(Unwritten)?;
    // The page: the one the next generation names, unless it is in the middle of an erase block and does not read erased on both halves (an append torn there before a power cut), in which case the entry takes the generation after, until an erased page or a block's first.
    // It ends: the generation rises a page at a time and meets a block's first page within one erase block.
    let mut generation = root.generation;
    let (slot, first) = loop {
        // WHY: the generation is read from storage. PROOF: at 2^64 - 1 the sum wraps to generation 0, an entry every search would take for the oldest.
        generation = generation.checked_add(1).ok_or(Unwritten)?;
        let slot = generation & (pages - 1);
        if slot & (block_pages - 1) == 0 {
            break (slot, true);
        }
        let erased = [Half::Zero, Half::One].into_iter().all(|half| dev.read(half, slot, &mut scratch.block).is_ok() && scratch.block == ERASED);
        if erased {
            break (slot, false);
        }
    };
    let (old, new) = (&scratch.head, &mut scratch.block);
    marked(old, generation, tried, new).ok_or(Unwritten)?;
    let (new, back) = (&scratch.block, &mut scratch.head);
    // Whether half 1 still takes writes.
    let mut second = true;
    if first {
        for half in [Half::Zero, Half::One] {
            let done = (0..block_pages).try_for_each(|page| write_held(dev, half, slot + page, &ERASED, back));
            match (half, done) {
                (_, Ok(())) => {}
                (Half::Zero, Err(e)) => return Err(e),
                (Half::One, Err(_)) => second = false,
            }
        }
    }
    write_held(dev, Half::Zero, slot, new, back)?;
    if !second || write_held(dev, Half::One, slot, new, back).is_err() {
        watch.note(Event::MarkOnOneHalf);
    }
    Ok(generation)
}
