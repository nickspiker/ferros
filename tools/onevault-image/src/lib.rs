//! The first one-vault contents of a device's `ferros` partition, as an image `fastboot flash ferros` writes (docs/SEED.md "The order to prove it on the Pro", step 3).
//!
//! A development bring-up tool for the seed's proof, not the installer's genesis: who writes the first genesis on a production install is open (docs/ONE-VAULT.md "Open, the owner's", item 14).
//!
//! How an image is made:
//! 0. The partition is halved by the seed's own function (ferros_seedcore `half_blocks`, `half_first`).
//! 1. The engine (manifestus) runs a genesis of the migrating profile over two devices in RAM that keep only the blocks written, then stores, activates and proves the kernels as asked.
//! 2. Every block the engine wrote, its zeros too, becomes a raw chunk of an Android sparse image at its place in the partition; everything else is don't-care, so the flash writes those blocks and no others.
//! 3. The image is parsed back over a background of random bytes, standing for whatever an older layout left, and the seed's reader (ferros_seedcore `boot`) is run on it, twice, the second boot over what the first wrote (the try-once mark): what each starts is what the device will start.

use ferros_flash::superimg::{sparse_overhead, sparse_runs, unsparse};
use ferros_seedcore::{boot, half_blocks, half_first, Blocks, Event, Geometry, Half, Halt, Scratch, Start, Trust, Unread, Unwritten, Watch, Writes};
use manifestus::{Block, BlockDev, DeletePolicy, Mirror, RootGeometry, TryOnceMark, Vault, BLOCK, ZERO_BLOCK};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use vsf::types::VsfType;

/// The seed's board values, the very file the seed is built from: the root ring's geometry and the load address are read here from the one definition.
#[allow(dead_code)]
#[path = "../../../seed/src/board.rs"]
pub mod board;

/// The room the seed has for a kernel: from the load address up to the seed's own link address (seed/aarch64.ld `SEED_BASE`; seed/src/main.rs takes the same difference from its `_start`).
/// A test holds this number to the linker script's.
pub const SEED_BASE: usize = 0x8408_0000;
pub const SEED_ROOM: usize = SEED_BASE - board::LOAD;

/// The spine ring's exponent where the caller gives none: 2^8 entries, the Pro's (docs/ONE-VAULT.md decision 4).
pub const SPINE_LOG2: u8 = 8;

/// The rotations a residence serves where the caller gives none.
/// A placeholder: the Pro's value is the owner's to give (docs/ONE-VAULT.md open item 6); this is docs/RING.md's "R about P/E" at its example's P/E of 3000, as the power of two below it.
pub const RESIDENCY: u64 = 1 << 11;

/// The largest sparse image made where the caller gives no `max-download-size`: 256 MiB.
pub const MAX_DOWNLOAD: usize = 1 << 28;

/// The engine's geometry for the seed's: the same two exponents, and the two constructors refuse the same ones (crates/seedcore tests/boot.rs `the_constants_are_the_engines`).
pub fn engine_geometry(g: Geometry) -> Result<RootGeometry, String> {
    RootGeometry::new(g.block_pages_log2(), g.blocks_log2()).map_err(|e| format!("the root ring's geometry: {e:?}"))
}

// ------------------------------------------------------------------------------------------------------------------------------------- the two devices

/// One half of the partition in RAM, keeping only the blocks written: a block never written reads as `under` gives it.
/// At the making, `under` is nothing and such a block reads as zeros, which is the blank device the engine's genesis asks for; at the read back it is the random background.
#[derive(Clone)]
pub struct HalfDev {
    blocks: u64,
    written: Arc<Mutex<BTreeMap<u64, Block>>>,
    under: Option<Arc<dyn Fn(u64) -> Block + Send + Sync>>,
}

impl HalfDev {
    /// A blank half of `blocks` blocks.
    pub fn blank(blocks: u64) -> HalfDev {
        HalfDev { blocks, written: Arc::new(Mutex::new(BTreeMap::new())), under: None }
    }

    /// The blocks written so far, by block number within the half.
    pub fn written(&self) -> BTreeMap<u64, Block> {
        self.written.lock().unwrap().clone()
    }
}

impl BlockDev for HalfDev {
    fn block_count(&self) -> u64 {
        self.blocks
    }

    /// A partition's half does not grow.
    fn max_blocks(&self) -> u64 {
        self.blocks
    }

    fn read(&mut self, lba: u64, buf: &mut Block) -> manifestus::Result<()> {
        // WHY: the engine reads where the entries it decoded say. PROOF: a block past the half is no block of this device, and answering it would hide the engine reading outside its half.
        if lba >= self.blocks {
            return Err(manifestus::Error::Bounds(lba));
        }
        *buf = match (self.written.lock().unwrap().get(&lba), &self.under) {
            (Some(b), _) => *b,
            (None, Some(under)) => under(lba),
            (None, None) => ZERO_BLOCK,
        };
        Ok(())
    }

    fn write(&mut self, lba: u64, buf: &Block) -> manifestus::Result<()> {
        // WHY and PROOF as the read's: a write past the half would be a block of the image outside the half.
        if lba >= self.blocks {
            return Err(manifestus::Error::Bounds(lba));
        }
        self.written.lock().unwrap().insert(lba, *buf);
        Ok(())
    }

    fn flush(&mut self) -> manifestus::Result<()> {
        Ok(())
    }
}

// ------------------------------------------------------------------------------------------------------------------------------------------ the making

/// One kernel to store: the flat image the seed hashes and its Ed25519 signature over the 32 bytes of that hash.
#[derive(Clone)]
pub struct Kernel {
    pub image: Vec<u8>,
    pub signature: [u8; 64],
}

impl Kernel {
    pub fn hash(&self) -> [u8; 32] {
        *blake3::hash(&self.image).as_bytes()
    }

    /// Whether the signature is the one the seed takes under `public`.
    pub fn signed_by(&self, public: &[u8; 32]) -> bool {
        let (Ok(key), Ok(signature)) = (ed25519_compact::PublicKey::from_slice(public), ed25519_compact::Signature::from_slice(&self.signature)) else { return false };
        key.verify(self.hash(), &signature).is_ok()
    }

    /// A kernel from `ferros-mkimg sign-kernel`'s package: the flat image, then its length (four bytes, low byte first), its BLAKE3, the signature and the eight letters FERROSIG.
    pub fn from_signed_package(package: &[u8]) -> Result<Kernel, String> {
        const TRAILER: usize = 4 + 32 + 64 + 8;
        // WHY: the package is a file. PROOF: one shorter than its trailer has no trailer to cut off (the subtraction would wrap), and one whose length or hash is not its image's is not what sign-kernel wrote, so its signature is over other bytes.
        if package.len() <= TRAILER || &package[package.len() - 8..] != b"FERROSIG" {
            return Err("not a package from ferros-mkimg sign-kernel (no FERROSIG at its end)".into());
        }
        let (image, trailer) = package.split_at(package.len() - TRAILER);
        let length = u32::from_le_bytes(trailer[..4].try_into().unwrap()) as usize;
        if length != image.len() || blake3::hash(image).as_bytes() != &trailer[4..36] {
            return Err("the package's length or hash is not its image's".into());
        }
        Ok(Kernel { image: image.to_vec(), signature: trailer[36..100].try_into().unwrap() })
    }
}

/// What to make.
pub struct Spec {
    /// The `ferros` partition's length in 4 KiB blocks, as `fastboot getvar partition-size:ferros` gives it in bytes.
    pub partition_blocks: u64,
    /// The board's root ring.
    pub geometry: Geometry,
    /// The spine ring's exponent.
    pub ring_log2: u8,
    /// Rotations a residence serves.
    pub residency: u64,
    /// The kernel left active.
    pub active: Kernel,
    /// Whether the active kernel is marked proven.
    pub proven: bool,
    /// The kernel before it: stored, made active and proven first, so that it is kept when `active` is activated.
    pub before: Option<Kernel>,
    /// The time every commit is stamped with, in Eagle oscillations.
    pub now: i64,
}

impl Spec {
    /// The board's defaults around one kernel.
    pub fn of(partition_blocks: u64, active: Kernel, now: i64) -> Spec {
        Spec { partition_blocks, geometry: board::ROOT_GEOMETRY, ring_log2: SPINE_LOG2, residency: RESIDENCY, active, proven: false, before: None, now }
    }
}

/// A vault made: each half's written blocks, and what the engine's newest entries say.
pub struct Built {
    pub partition_blocks: u64,
    pub geometry: Geometry,
    /// The blocks written to each half, by block number within the half. The two are the same blocks with the same bytes: the engine's mirror.
    pub halves: [BTreeMap<u64, Block>; 2],
    pub active: [u8; 32],
    pub before: Option<[u8; 32]>,
    pub proven: bool,
    pub root_generation: u64,
    pub spine_generation: u64,
    /// The spine's residence, its first block within a half, and the one reserved after it.
    pub residence: u64,
    pub next_residence: Option<u64>,
    pub ring_log2: u8,
    pub tract_blocks: u64,
}

fn engine<T>(what: &str, r: manifestus::Result<T>) -> Result<T, String> {
    r.map_err(|e| format!("{what}: {e:?}"))
}

/// Run the engine: a genesis over two blank halves, then the kernels.
pub fn build(spec: &Spec) -> Result<Built, String> {
    // WHY: the partition's length is the caller's number. PROOF: the seed reads with READ(10) and refuses a partition whose last block is past 2^32 (seed/src/cold.rs), and a sparse image counts its blocks in 32 bits; a partition under two blocks has halves of none.
    if spec.partition_blocks < 2 || spec.partition_blocks > 1 << 32 {
        return Err(format!("a partition of A#{} blocks: the seed reads one of 2 to 2^32 blocks", spec.partition_blocks));
    }
    if let Some(before) = &spec.before {
        if before.hash() == spec.active.hash() {
            return Err("the kernel before and the active kernel are the same bytes: the engine keeps one kernel under one hash".into());
        }
    }
    let geometry = engine_geometry(spec.geometry)?;
    let half = half_blocks(spec.partition_blocks);
    let (a, b) = (HalfDev::blank(half), HalfDev::blank(half));
    let mut v = engine("genesis", Vault::open_migrating(Mirror::new(a.clone(), b.clone()), geometry, spec.ring_log2, spec.residency, spec.now, DeletePolicy::UnlinkOnly))?;
    if let Some(before) = &spec.before {
        let hash = engine("storing the kernel before", v.store_kernel(&before.image, spec.now))?;
        engine("activating the kernel before", v.activate_kernel(&hash, VsfType::ge(before.signature.to_vec()), spec.now))?;
        engine("proving the kernel before", v.prove_kernel(spec.now))?;
    }
    let active = engine("storing the kernel", v.store_kernel(&spec.active.image, spec.now))?;
    engine("activating the kernel", v.activate_kernel(&active, VsfType::ge(spec.active.signature.to_vec()), spec.now))?;
    if spec.proven {
        engine("proving the kernel", v.prove_kernel(spec.now))?;
    }
    // What the engine's own newest entry says, held to what was asked before a block of it is believed.
    let kernels = v.kernels().cloned().ok_or("the engine committed no entry")?;
    let before = spec.before.as_ref().map(|k| k.hash());
    if kernels.active.as_ref().map(|k| k.hash) != Some(active) || kernels.before.as_ref().map(|k| k.hash) != before || kernels.proven != spec.proven {
        return Err("the engine's newest entry does not place the kernels as asked".into());
    }
    if v.try_once_mark() != TryOnceMark::Untried || kernels.to_start(v.try_once_mark()).map(|k| k.hash) != Some(active) {
        return Err("the engine would not start the active kernel".into());
    }
    if v.degraded() {
        return Err("the engine dropped the second half during the making".into());
    }
    let root = v.root().cloned().ok_or("the engine wrote no root entry")?;
    let built = Built {
        partition_blocks: spec.partition_blocks,
        geometry: spec.geometry,
        halves: [a.written(), b.written()],
        active,
        before,
        proven: spec.proven,
        root_generation: root.r#gen,
        spine_generation: v.generation().ok_or("the engine committed no entry")?,
        residence: root.at,
        next_residence: root.next,
        ring_log2: root.ring_log2,
        tract_blocks: v.tract_blocks(),
    };
    drop(v);
    if built.halves[0] != built.halves[1] {
        return Err("the two halves were not written alike".into());
    }
    Ok(built)
}

// ------------------------------------------------------------------------------------------------------------------------------------------- the image

/// A run of written blocks: its first block and its bytes.
pub type Run = (u64, Vec<u8>);

/// Blocks by number as runs of neighbours, in rising order.
fn runs_of(blocks: &BTreeMap<u64, Block>, offset: u64) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::new();
    for (&block, bytes) in blocks {
        match out.last_mut() {
            Some((first, run)) if *first + (run.len() / BLOCK) as u64 == offset + block => run.extend_from_slice(bytes),
            _ => out.push((offset + block, bytes.to_vec())),
        }
    }
    out
}

impl Built {
    /// One half's written runs, by block number within the partition: half 0's from the partition's first block, half 1's from where the seed's halving puts it.
    pub fn half_runs(&self, half: Half) -> Vec<Run> {
        let blocks = match half {
            Half::Zero => &self.halves[0],
            Half::One => &self.halves[1],
        };
        runs_of(blocks, half_first(self.partition_blocks, half))
    }

    /// Every written run of the partition, in rising order: half 0's, then half 1's (half 1 begins where half 0 ends, so the two never interleave).
    pub fn runs(&self) -> Vec<Run> {
        let mut out = self.half_runs(Half::Zero);
        out.extend(self.half_runs(Half::One));
        out
    }

    /// The sparse images that write these runs and nothing else, each of at most `max` bytes (the bootloader's `max-download-size`) and each covering the whole partition with don't-care outside its own runs.
    /// They are in rising order of the blocks they carry, and may be flashed in any order: each writes only its own blocks.
    pub fn images(&self, max: usize) -> Result<Vec<Vec<u8>>, String> {
        images(self.partition_blocks, &self.runs(), max)
    }
}

/// `runs` (rising, apart) as sparse images of at most `max` bytes each.
pub fn images(partition_blocks: u64, runs: &[Run], max: usize) -> Result<Vec<Vec<u8>>, String> {
    // Checked in `build` for a vault made here; again for runs from anywhere: a sparse image counts its blocks in 32 bits.
    let total: u32 = partition_blocks.try_into().map_err(|_| format!("a partition of A#{partition_blocks} blocks is too large for a sparse image"))?;
    // The pieces: each a list of (first block, bytes) cut from the runs.
    let mut pieces: Vec<Vec<(u32, &[u8])>> = vec![Vec::new()];
    let mut held = 0usize;
    for (first, bytes) in runs {
        let mut done = 0usize;
        while done < bytes.len() {
            let piece = pieces.last_mut().unwrap();
            // WHY: `max` is the bootloader's answer, given by the caller. PROOF: one smaller than the headers a piece needs would wrap this subtraction into a room the bootloader never gave.
            let room = max.checked_sub(sparse_overhead(piece.len() + 1) + held).map_or(0, |r| r / BLOCK * BLOCK);
            if room == 0 {
                if piece.is_empty() {
                    return Err(format!("a download of A#{max} bytes takes no block"));
                }
                pieces.push(Vec::new());
                held = 0;
                continue;
            }
            // The smaller of what is left of the run and what the piece still takes: a run longer than a piece's room goes on in the next piece.
            let take = room.min(bytes.len() - done);
            piece.push(((first + (done / BLOCK) as u64) as u32, &bytes[done..done + take]));
            held += take;
            done += take;
        }
    }
    Ok(pieces.iter().filter(|p| !p.is_empty()).map(|p| sparse_runs(total, p)).collect())
}

// ---------------------------------------------------------------------------------------------------------------------------------- the older layout

/// A region of the partition the layout before the one vault uses, in blocks from the partition's first block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region {
    pub name: &'static str,
    pub first: u64,
    pub blocks: u64,
    /// Whether today's development kernel writes it: an image that writes inside such a region is refused without `--force`.
    pub written_today: bool,
    /// Where the kernel places it.
    pub source: &'static str,
}

/// The older layout, as the kernel's code places it today (docs/ONE-VAULT.md section 0; kernel/src/process.rs's comment over `WINDOWS` lists the same).
/// A test holds every number here to the constant's text in the kernel's source.
pub const OLD_LAYOUT: &[Region] = &[
    Region { name: "the old ferros_vault file", first: 0, blocks: 1 << 8, written_today: false, source: "kernel/src/shim.rs: only a Linux handoff build opens it, thru UfsDevice::ferros_windowed; the kernel's store has been kvault.rs since 2026-10-20" },
    Region { name: "the old text log", first: 1 << 18, blocks: 1 << 14, written_today: true, source: "kernel/src/flashlog.rs OLD_OFFSET, OLD_BLOCKS: read for the converter, then erased" },
    Region { name: "the flash log's ring, two copies", first: (1 << 18) + (1 << 14), blocks: 2 << 14, written_today: true, source: "kernel/src/flashlog.rs OFFSET, HALF" },
    Region { name: "the kernel's own vault, two regions", first: 1 << 19, blocks: 2 << 16, written_today: true, source: "kernel/src/kvault.rs MIRROR_OFFSET, REGION_BLOCKS" },
    Region { name: "the vault process's window", first: 1 << 20, blocks: 1 << 22, written_today: true, source: "kernel/src/process.rs WINDOWS `vault`" },
    Region { name: "the clips window (RAW video extents)", first: 6 << 20, blocks: 12 << 20, written_today: true, source: "kernel/src/process.rs CLIPS_OFFSET, CLIPS_BLOCKS" },
    Region { name: "the rawbench window (development builds)", first: 18 << 20, blocks: 1 << 23, written_today: true, source: "kernel/src/process.rs RAWBENCH_OFFSET" },
];

/// A written run that lies in part or whole inside a region of the older layout: the blocks the two share.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Overlap {
    pub region: Region,
    pub first: u64,
    pub blocks: u64,
}

/// Every stretch the written runs share with the older layout's regions.
pub fn overlaps(runs: &[Run]) -> Vec<Overlap> {
    let mut out = Vec::new();
    for (first, bytes) in runs {
        let end = first + (bytes.len() / BLOCK) as u64;
        for region in OLD_LAYOUT {
            // The shared stretch of two ranges: from the later start to the earlier end, and none where that is empty.
            let (lo, hi) = ((*first).max(region.first), end.min(region.first + region.blocks));
            if lo < hi {
                out.push(Overlap { region: *region, first: lo, blocks: hi - lo });
            }
        }
    }
    out
}

// --------------------------------------------------------------------------------------------------------------------------------------- the read back

/// A partition as it stands after the images are flashed over whatever was there: the images' blocks, and under them a background that is random bytes, a function of `stale` and the block's number.
pub struct Flashed {
    pub partition_blocks: u64,
    written: BTreeMap<u64, Block>,
    stale: [u8; 32],
}

impl Flashed {
    /// The images parsed back and laid over the background. Each image must cover exactly the partition, as fastboot holds it to.
    pub fn of(partition_blocks: u64, images: &[&[u8]], stale: [u8; 32]) -> Result<Flashed, String> {
        let mut written = BTreeMap::new();
        for image in images {
            // WHY: the image is a file. PROOF: bytes 16 to 20 are read here, and `unsparse` below is what checks the length; a shorter file would be indexed past its end.
            if image.len() < 28 {
                return Err("not a sparse image".into());
            }
            let total = u32::from_le_bytes(image[16..20].try_into().unwrap()) as u64;
            if total != partition_blocks {
                return Err(format!("the image covers A#{total} blocks and the partition has A#{partition_blocks}"));
            }
            for (first, bytes) in unsparse(image)? {
                for (i, block) in bytes.chunks_exact(BLOCK).enumerate() {
                    written.insert(first as u64 + i as u64, block.try_into().unwrap());
                }
            }
        }
        Ok(Flashed { partition_blocks, written, stale })
    }

    /// The runs the images write, by block number within the partition.
    pub fn runs(&self) -> Vec<Run> {
        runs_of(&self.written, 0)
    }

    /// One block of the partition as the device would read it.
    pub fn block(&self, block: u64) -> Block {
        match self.written.get(&block) {
            Some(b) => *b,
            None => background(&self.stale, block),
        }
    }

    /// One half as a device the engine can open and write: the flashed blocks over the background, writes kept in RAM.
    pub fn half_dev(self: &Arc<Self>, half: Half) -> HalfDev {
        let first = half_first(self.partition_blocks, half);
        let this = self.clone();
        HalfDev { blocks: half_blocks(self.partition_blocks), written: Arc::new(Mutex::new(BTreeMap::new())), under: Some(Arc::new(move |block| this.block(first + block))) }
    }
}

/// The stale bytes of one block: random, and the same at every read.
fn background(stale: &[u8; 32], block: u64) -> Block {
    let mut out = ZERO_BLOCK;
    blake3::Hasher::new_keyed(stale).update(&block.to_le_bytes()).finalize_xof().fill(&mut out);
    out
}

/// The flashed partition as a device: the two halves as the seed reads and writes them (seed/src/cold.rs `Disk`: the same halving, block for block), and as the engine opens them.
/// Writes are kept in RAM over the flashed blocks, so a second boot reads what the first wrote, and the engine opens what the seed left.
pub struct Device {
    partition_blocks: u64,
    halves: [HalfDev; 2],
}

impl Device {
    pub fn of(flashed: &Arc<Flashed>) -> Device {
        Device { partition_blocks: flashed.partition_blocks, halves: [flashed.half_dev(Half::Zero), flashed.half_dev(Half::One)] }
    }

    /// One half, for the engine: the same blocks the seed reads and writes.
    pub fn half(&self, half: Half) -> HalfDev {
        match half {
            Half::Zero => self.halves[0].clone(),
            Half::One => self.halves[1].clone(),
        }
    }

    /// The blocks written since the flash, by block number within the partition.
    pub fn written(&self) -> BTreeMap<u64, Block> {
        let mut out = self.halves[0].written();
        let first = half_first(self.partition_blocks, Half::One);
        out.extend(self.halves[1].written().into_iter().map(|(block, bytes)| (first + block, bytes)));
        out
    }

    fn dev(&mut self, half: Half) -> &mut HalfDev {
        match half {
            Half::Zero => &mut self.halves[0],
            Half::One => &mut self.halves[1],
        }
    }
}

impl Blocks for Device {
    fn half_blocks(&self) -> u64 {
        half_blocks(self.partition_blocks)
    }

    fn read(&mut self, half: Half, block: u64, into: &mut ferros_seedcore::Block) -> Result<(), Unread> {
        // The seed's reader reads only blocks below `half_blocks`; one past it would be a block of the other half or of no half, and the read back must say so, not answer it.
        assert!(block < self.half_blocks(), "the seed's reader read block {block} of a half of {} blocks", self.half_blocks());
        self.dev(half).read(block, into).map_err(|_| Unread)
    }
}

impl Writes for Device {
    fn write(&mut self, half: Half, block: u64, from: &ferros_seedcore::Block) -> Result<(), Unwritten> {
        assert!(block < self.half_blocks(), "the seed's reader wrote block {block} of a half of {} blocks", self.half_blocks());
        self.dev(half).write(block, from).map_err(|_| Unwritten)
    }

    fn flush(&mut self) -> Result<(), Unwritten> {
        Ok(())
    }
}

#[derive(Default)]
struct Events(Vec<Event>);

impl Watch for Events {
    fn note(&mut self, event: Event) {
        self.0.push(event);
    }
}

/// What one boot of the seed's reader did with the device.
pub struct Read {
    pub result: Result<Start, Halt>,
    /// The kernel it loaded, where it started one.
    pub kernel: Vec<u8>,
    pub events: Vec<Event>,
}

/// One boot: the seed's reader over the device as it stands, with `room` bytes for the kernel. What it writes (the try-once mark) stays on the device for the boot after.
pub fn seed_boots(device: &mut Device, geometry: Geometry, trust: Trust, room: usize) -> Read {
    let mut scratch = Box::new(Scratch::new());
    let mut destination = vec![0u8; room];
    let mut events = Events::default();
    let result = boot(device, geometry, trust, &mut scratch, &mut destination, &mut events);
    let kernel = match &result {
        Ok(start) => destination[..start.size as usize].to_vec(),
        Err(_) => Vec::new(),
    };
    Read { result, kernel, events: events.0 }
}
