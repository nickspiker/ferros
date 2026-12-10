//! What the seed core's tests share: two RAM devices the engine writes a vault to (the two halves), the same two as the seed reads them, a test signing key, and the hands that damage a block.
#![allow(dead_code)]

use ferros_seedcore::{boot, find_root, find_spine, Blocks, Event, Geometry, Half, Halt, Mark, Scratch, Start, Trust, Unread, Unwatched, Unwritten, Watch, Writes};
use manifestus::{Block, BlockDev, DeletePolicy, Mirror, RootGeometry, Vault, ZERO_BLOCK};
use std::sync::{Arc, Mutex};
use vsf::types::VsfType;

/// One half, in RAM: a device of a fixed size, as a partition's half is.
#[derive(Clone)]
pub struct Ram(pub Arc<Mutex<Vec<Block>>>);

impl Ram {
    pub fn new(blocks: u64) -> Ram {
        Ram(Arc::new(Mutex::new(vec![ZERO_BLOCK; blocks as usize])))
    }

    pub fn peek(&self, block: u64) -> Block {
        self.0.lock().unwrap()[block as usize]
    }

    pub fn poke(&self, block: u64, b: &Block) {
        self.0.lock().unwrap()[block as usize] = *b;
    }

    /// One bit of one block turned over: the block no longer passes its seal.
    pub fn flip(&self, block: u64, byte: usize) {
        self.0.lock().unwrap()[block as usize][byte] ^= 1 << 3;
    }

    /// A copy of the device as it stands.
    pub fn fork(&self) -> Ram {
        Ram(Arc::new(Mutex::new(self.0.lock().unwrap().clone())))
    }
}

impl BlockDev for Ram {
    fn block_count(&self) -> u64 {
        self.0.lock().unwrap().len() as u64
    }

    fn max_blocks(&self) -> u64 {
        self.block_count()
    }

    fn read(&mut self, lba: u64, buf: &mut Block) -> manifestus::Result<()> {
        *buf = *self.0.lock().unwrap().get(lba as usize).ok_or(manifestus::Error::Bounds(lba))?;
        Ok(())
    }

    fn write(&mut self, lba: u64, buf: &Block) -> manifestus::Result<()> {
        *self.0.lock().unwrap().get_mut(lba as usize).ok_or(manifestus::Error::Bounds(lba))? = *buf;
        Ok(())
    }

    fn flush(&mut self) -> manifestus::Result<()> {
        Ok(())
    }
}

/// The two halves as the seed reads and writes them, counting its reads of each and refusing the reads and writes a test asks it to.
pub struct Halves {
    pub a: Ram,
    pub b: Ram,
    /// Reads of each half made before the seed's first write: the reads that find and verify a kernel.
    pub reads: [u64; 2],
    /// Blocks of half 0 whose read fails outright (a medium error).
    pub unreadable: Vec<u64>,
    /// Every write the seed made, in order: the half and the block.
    pub writes: Vec<(Half, u64)>,
    /// A half whose writes fail outright.
    pub unwritable: Option<Half>,
}

impl Halves {
    /// The two devices themselves: the seed's writes land on them.
    pub fn of(a: &Ram, b: &Ram) -> Halves {
        Halves { a: a.clone(), b: b.clone(), reads: [0; 2], unreadable: Vec::new(), writes: Vec::new(), unwritable: None }
    }
}

impl Blocks for Halves {
    fn half_blocks(&self) -> u64 {
        self.a.block_count()
    }

    fn read(&mut self, half: Half, block: u64, into: &mut ferros_seedcore::Block) -> Result<(), Unread> {
        assert!(block < self.half_blocks(), "the core read block {block} of a half of {} blocks", self.half_blocks());
        let counted = self.writes.is_empty() as u64;
        let dev = match half {
            Half::Zero => {
                self.reads[0] += counted;
                if self.unreadable.contains(&block) {
                    return Err(Unread);
                }
                &self.a
            }
            Half::One => {
                self.reads[1] += counted;
                &self.b
            }
        };
        *into = dev.peek(block);
        Ok(())
    }
}

impl Writes for Halves {
    fn write(&mut self, half: Half, block: u64, from: &ferros_seedcore::Block) -> Result<(), Unwritten> {
        assert!(block < self.half_blocks(), "the core wrote block {block} of a half of {} blocks", self.half_blocks());
        self.writes.push((half, block));
        if self.unwritable == Some(half) {
            return Err(Unwritten);
        }
        match half {
            Half::Zero => self.a.poke(block, from),
            Half::One => self.b.poke(block, from),
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), Unwritten> {
        Ok(())
    }
}

#[derive(Default)]
pub struct Seen(pub Vec<Event>);

impl Watch for Seen {
    fn note(&mut self, event: Event) {
        self.0.push(event);
    }
}

impl Seen {
    pub fn second_half(&self) -> Vec<u64> {
        self.0.iter().filter_map(|e| if let Event::SecondHalfServed(b) = e { Some(*b) } else { None }).collect()
    }
}

/// A test signing key: made here, used nowhere else.
pub fn keypair(n: u8) -> ed25519_compact::KeyPair {
    ed25519_compact::KeyPair::from_seed(ed25519_compact::Seed::new([n; 32]))
}

/// The signature the seed checks: Ed25519 over the kernel's labelled message, as a VSF `ge`.
pub fn sign(key: &ed25519_compact::KeyPair, hash: &[u8; 32]) -> VsfType {
    VsfType::ge(key.sk.sign(ferros_seedcore::message(ferros_seedcore::KERNEL_LABEL, hash).as_bytes(), None).to_vec())
}

/// A kernel of `bytes` bytes, every byte a function of `seed` and its place.
pub fn kernel(seed: u8, bytes: usize) -> Vec<u8> {
    (0..bytes).map(|i| (i as u32).wrapping_mul(2654435761).to_le_bytes()[2] ^ seed).collect()
}

pub fn key(i: u64) -> [u8; 32] {
    *blake3::hash(&i.to_le_bytes()).as_bytes()
}

/// The engine's geometry for the seed's.
pub fn engine_geometry(g: (u8, u8)) -> RootGeometry {
    RootGeometry::new(g.0, g.1).unwrap()
}

pub fn seed_geometry(g: (u8, u8)) -> Geometry {
    Geometry::new(g.0, g.1).unwrap()
}

/// The smallest geometry: one page an erase block, two erase blocks.
pub const SMALLEST: (u8, u8) = (0, 1);

/// A fresh vault of the migrating profile on two RAM halves.
pub fn vault(blocks: u64, geometry: (u8, u8), ring_log2: u8, residency: u64) -> (Vault<Ram, Ram>, Ram, Ram) {
    let (a, b) = (Ram::new(blocks), Ram::new(blocks));
    let v = Vault::open_migrating(Mirror::new(a.clone(), b.clone()), engine_geometry(geometry), ring_log2, residency, 1, DeletePolicy::UnlinkOnly).unwrap();
    (v, a, b)
}

/// What one run of the seed core gave: its answer, the destination's bytes up to the kernel's size, what it saw, its reads of each half before its first write, its writes, and the two halves as it left them.
pub struct Ran {
    pub result: Result<Start, Halt>,
    pub kernel: Vec<u8>,
    pub seen: Seen,
    pub reads: [u64; 2],
    pub writes: Vec<(Half, u64)>,
    pub a: Ram,
    pub b: Ram,
}

/// The seed core over the two halves as they stand; its writes land on them.
pub fn run_with(halves: &mut Halves, geometry: (u8, u8), trust: Trust) -> Ran {
    let mut scratch = Box::new(Scratch::new());
    let mut destination = vec![0xEEu8; 1 << 20];
    let mut seen = Seen::default();
    let result = boot(halves, seed_geometry(geometry), trust, &mut scratch, &mut destination, &mut seen);
    let kernel = match &result {
        Ok(s) => destination[..s.size as usize].to_vec(),
        Err(_) => Vec::new(),
    };
    Ran { result, kernel, seen, reads: halves.reads, writes: halves.writes.clone(), a: halves.a.clone(), b: halves.b.clone() }
}

/// The hash of the active kernel the newest spine entry places, read as the seed reads it.
pub fn active_hash(a: &Ram, b: &Ram, geometry: (u8, u8)) -> Option<[u8; 32]> {
    let mut scratch = Box::new(Scratch::new());
    let mut halves = Halves::of(a, b);
    let root = find_root(&mut halves, &mut Unwatched, seed_geometry(geometry), &mut scratch.block).ok()?;
    Some(find_spine(&mut halves, &mut Unwatched, &root, &mut scratch).ok()?.active?.hash)
}

/// The seed core over copies of the two halves, so a vault can be run again and again from the same state.
/// `Mark::Tried`: a boot before this one tried the active kernel, recorded here by the engine's own append (manifestus `append_tried`) on the copies.
pub fn run(a: &Ram, b: &Ram, geometry: (u8, u8), public: &[u8; 32], mark: Mark) -> Ran {
    let (a, b) = (a.fork(), b.fork());
    if mark == Mark::Tried {
        if let Some(hash) = active_hash(&a, &b, geometry) {
            manifestus::append_tried(&mut Mirror::new(a.clone(), b.clone()), engine_geometry(geometry), &hash).unwrap();
        }
    }
    run_with(&mut Halves::of(&a, &b), geometry, Trust::Pinned(public))
}

/// A block's seal written again over its body as it now stands: a damaged block that still passes its seal, as anyone who can write the medium can make.
pub fn reseal(block: &mut Block) {
    let hash = *blake3::hash(&block[41..]).as_bytes();
    block[8..40].copy_from_slice(&hash);
}
