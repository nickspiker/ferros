//! The kernel's hold of the one vault (docs/ONE-VAULT.md), the part with nothing of the device in it.
//!
//! - `HalfDev`: one half of the ferros partition as the engine's device, over whatever moves the partition's blocks (`Flash`: the kernel's UFS, a test's image).
//! - `OLD_LAYOUT`: the older layout's regions, the one table of them (tools/onevault-image holds it to the kernel's sources and checks an image against it); a one-vault write into one that is still live is refused here.
//! - `holds`: whether the partition holds a one vault, by the seed's own reader, before the engine is given the partition: the engine's open makes a vault where it finds none, and this stage makes none.
//! - `open_over`, `open`: the engine's open of a vault that is there, over the devices the caller gives (the kernel's store gives its own, and holds the vault for the whole boot) or over the two halves.
//! - `image_hash`, `standing`, `prove`: whether the running kernel is the vault's active one, and its proof.

#![no_std]

extern crate alloc;

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
pub use ferros_seedcore::{half_blocks, half_first, Half};
use ferros_seedcore::{find_root, find_spine, Blocks, Halt, Scratch, Unread, Unwatched};
use manifestus::{Block, BlockDev, DeletePolicy, Error, EventSink, Kernels, Mirror, RootGeometry, Vault, BLOCK};

/// The seed's board values, the very file the seed is built from: the root ring's geometry the kernel opens with is the one the seed reads with.
#[allow(dead_code)]
#[path = "../../../seed/src/board.rs"]
pub mod board;

// ---------------------------------------------------------------------------------------------------------------------------------- the older layout

/// A region of the partition the layout before the one vault uses, in blocks from the partition's first block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region {
    pub name: &'static str,
    pub first: u64,
    pub blocks: u64,
    /// Whether today's kernel writes it: a one-vault write inside such a region is refused (`HalfDev`), and an image that writes inside one is refused without `--force` (tools/onevault-image).
    pub written_today: bool,
    /// Where the kernel places it.
    pub source: &'static str,
}

/// The older layout, as the kernel's code places it today (docs/ONE-VAULT.md section 0; kernel/src/process.rs's comment over `WINDOWS` lists the same).
/// A test holds every number here to the constant's text in the kernel's source (tools/onevault-image tests/accept.rs `the_older_layout_is_the_kernels`).
/// In rising order and apart, so a block lies in at most one.
pub const OLD_LAYOUT: &[Region] = &[
    Region { name: "the old ferros_vault file", first: 0, blocks: 1 << 8, written_today: false, source: "kernel/src/shim.rs: only a Linux handoff build opens it, thru UfsDevice::ferros_windowed; the kernel's store has been kvault.rs since 2026-10-20" },
    Region { name: "the old text log", first: 1 << 18, blocks: 1 << 14, written_today: true, source: "kernel/src/flashlog.rs OLD_OFFSET, OLD_BLOCKS: read for the converter, then erased" },
    Region { name: "the flash log's ring, two copies", first: (1 << 18) + (1 << 14), blocks: 2 << 14, written_today: true, source: "kernel/src/flashlog.rs OFFSET, HALF" },
    Region { name: "the kernel's own vault, two regions", first: 1 << 19, blocks: 2 << 16, written_today: true, source: "kernel/src/kvault.rs MIRROR_OFFSET, REGION_BLOCKS" },
    Region { name: "the vault process's window", first: 1 << 20, blocks: 1 << 22, written_today: true, source: "kernel/src/process.rs WINDOWS `vault`" },
    Region { name: "the clips window (RAW video extents)", first: 6 << 20, blocks: 3 << 20, written_today: true, source: "kernel/src/process.rs CLIPS_OFFSET, CLIPS_BLOCKS" },
];

/// The first region of the older layout still written today that shares a block with `blocks` blocks from partition block `first`.
pub fn live_region(first: u64, blocks: u64) -> Option<&'static Region> {
    // Two ranges share a block where each begins before the other ends.
    OLD_LAYOUT.iter().find(|r| r.written_today && first < r.first + r.blocks && r.first < first + blocks)
}

// ------------------------------------------------------------------------------------------------------------------------------------------ the flash

/// What moves the partition's blocks: the kernel's UFS driver on the device, an image in RAM in the tests.
/// A block's number counts from the partition's first block. Every call is inside the partition: `HalfDev` and the probe hold their blocks inside a half before they ask.
pub trait Flash: Clone + Send {
    /// `into.len()` blocks from `block`. False: the read failed.
    fn read(&mut self, block: u64, into: &mut [Block]) -> bool;
    /// `from.len()` blocks from `block`. False: the write failed.
    fn write(&mut self, block: u64, from: &[&Block]) -> bool;
    /// The device's write cache to the medium. False: it failed.
    fn flush(&mut self) -> bool;
    /// A line for the device's log: a refused write is said where a person reads it, whatever the engine does with the error.
    fn say(&mut self, line: &str);
}

/// One half of the partition as the engine's device: block b of the device is block `first + b` of the partition.
pub struct HalfDev<F: Flash> {
    flash: F,
    half: Half,
    first: u64,
    blocks: u64,
}

impl<F: Flash> HalfDev<F> {
    /// `half` of a partition of `partition_blocks` blocks, by the seed's own halving.
    pub fn of(flash: F, partition_blocks: u64, half: Half) -> HalfDev<F> {
        HalfDev { flash, half, first: half_first(partition_blocks, half), blocks: half_blocks(partition_blocks) }
    }

    /// WHY: the engine reads and writes where the entries it decoded say. PROOF: a block past the half's end is the other half's block or one past the partition, and the flash below would move it.
    fn inside(&self, lba: u64, count: u64) -> manifestus::Result<()> {
        if lba >= self.blocks || count > self.blocks - lba {
            return Err(Error::Bounds(lba));
        }
        Ok(())
    }

    /// The development guard: a write that would land in a region the older layout still writes is refused, with a line.
    /// WHY: the one vault and the older regions share the partition until each is moved in (docs/ONE-VAULT.md section 5). PROOF: without it the engine's plow, a spine move or a root ring repair would write over the flash log, the kernel's own vault, the vault process's mirrors or a clip, each of them live data another engine believes it alone writes.
    fn clear_of_the_older_layout(&mut self, lba: u64, count: u64) -> manifestus::Result<()> {
        let Some(region) = live_region(self.first + lba, count) else { return Ok(()) };
        let line = format!(
            "one vault: a write of A#{count} blocks at block A#{lba} of half {} (partition block A#{}) REFUSED: it lies in {} (partition blocks A#{} to A#{}), which the older layout still writes",
            match self.half {
                Half::Zero => 0,
                Half::One => 1,
            },
            self.first + lba,
            region.name,
            region.first,
            region.first + region.blocks
        );
        self.flash.say(&line);
        Err(Error::Corrupt(line))
    }
}

fn failed(what: &str, lba: u64) -> Error {
    Error::Corrupt(format!("one vault: the flash's {what} failed at block A#{lba} of the half"))
}

impl<F: Flash> BlockDev for HalfDev<F> {
    fn block_count(&self) -> u64 {
        self.blocks
    }

    /// A partition's half does not grow: full is full (manifestus TractFull).
    fn max_blocks(&self) -> u64 {
        self.blocks
    }

    fn read(&mut self, lba: u64, buf: &mut Block) -> manifestus::Result<()> {
        self.inside(lba, 1)?;
        if !self.flash.read(self.first + lba, core::slice::from_mut(buf)) {
            return Err(failed("read", lba));
        }
        Ok(())
    }

    fn write(&mut self, lba: u64, buf: &Block) -> manifestus::Result<()> {
        self.inside(lba, 1)?;
        self.clear_of_the_older_layout(lba, 1)?;
        if !self.flash.write(self.first + lba, &[buf]) {
            return Err(failed("write", lba));
        }
        Ok(())
    }

    fn read_run(&mut self, lba: u64, out: &mut [Block]) -> manifestus::Result<()> {
        self.inside(lba, out.len() as u64)?;
        if !self.flash.read(self.first + lba, out) {
            return Err(failed("read", lba));
        }
        Ok(())
    }

    fn write_run(&mut self, lba: u64, blocks: &[&Block]) -> manifestus::Result<()> {
        self.inside(lba, blocks.len() as u64)?;
        self.clear_of_the_older_layout(lba, blocks.len() as u64)?;
        if !self.flash.write(self.first + lba, blocks) {
            return Err(failed("write", lba));
        }
        Ok(())
    }

    fn flush(&mut self) -> manifestus::Result<()> {
        if !self.flash.flush() {
            return Err(Error::Corrupt(String::from("one vault: the flash's cache flush failed")));
        }
        Ok(())
    }
}

// ------------------------------------------------------------------------------------------------------------------------------------------ the open

/// The engine's geometry for the seed's board value: the same two exponents.
pub fn geometry() -> manifestus::Result<RootGeometry> {
    RootGeometry::new(board::ROOT_GEOMETRY.block_pages_log2(), board::ROOT_GEOMETRY.blocks_log2())
}

/// The partition as the seed's reader sees it.
struct Seen<F: Flash> {
    flash: F,
    partition_blocks: u64,
}

impl<F: Flash> Blocks for Seen<F> {
    fn half_blocks(&self) -> u64 {
        half_blocks(self.partition_blocks)
    }

    /// The seed's reader reads only blocks below `half_blocks` (ferros_seedcore `Blocks`), so the block is the partition's.
    fn read(&mut self, half: Half, block: u64, into: &mut ferros_seedcore::Block) -> Result<(), Unread> {
        if self.flash.read(half_first(self.partition_blocks, half) + block, core::slice::from_mut(into)) { Ok(()) } else { Err(Unread) }
    }
}

/// Why a partition holds no one vault.
pub fn none_words(halt: Halt) -> &'static str {
    match halt {
        Halt::RootRingPastHalf => "the partition's half is shorter than the board's root ring",
        Halt::NoRoot => "no root entry of the board's geometry on either half",
        Halt::NoSpine => "a root entry, but neither spine residence it names holds an entry (a genesis cut short, or an older vault's remains)",
        // Never answered by the two reads `holds` makes: they ask nothing of a kernel.
        Halt::NoKernel | Halt::Kernel(..) => "no kernel",
    }
}

/// Whether the partition holds a one vault: a root entry of the board's geometry and a spine entry where it points, read as the seed reads them (half 0 first, half 1 where half 0's copy fails).
/// Reads only. Ok: the root entry's and the spine entry's generations as the seed would find them.
pub fn holds<F: Flash>(flash: &F, partition_blocks: u64) -> Result<(u64, u64), Halt> {
    let mut seen = Seen { flash: flash.clone(), partition_blocks };
    // The reader's two blocks, off the stack: the kernel calls this on a boot stack that carries main's whole frame.
    let mut scratch = Box::new(Scratch::new());
    let mut block = Box::new([0u8; BLOCK]);
    let root = find_root(&mut seen, &mut Unwatched, board::ROOT_GEOMETRY, &mut block)?;
    let spine = find_spine(&mut seen, &mut Unwatched, &root, &mut scratch)?;
    Ok((root.generation, spine.generation))
}

/// The one vault over the two halves as plain devices: what the tests hold, and what the kernel opens for a proof when no store holds the vault.
pub type OneVault<F> = Vault<HalfDev<F>, HalfDev<F>>;

/// The engine's open of a one vault that is there (`holds` said so), over the two devices its halves are (`zero` the first copy, `one` the second): the board's root ring, the engine's storage events to `events`.
/// The kernel's store gives the halves inside its own device type (kernel/src/kvault.rs `Dev`), so the vault the boot opens is the one the store then holds.
/// The spine's exponent and the residency are given as 0, which the engine refuses before it writes a block wherever its open would make a new vault (a partition with no root entry, a genesis cut short): an existing vault's are in its root entry and these two are never read.
/// So this opens or refuses and never creates. The open may still write inside the vault's own blocks: a root ring copy brought level with the other, a spine move finished.
pub fn open_over<A: BlockDev, B: BlockDev>(zero: A, one: B, now: i64, events: Box<dyn EventSink>) -> manifestus::Result<Vault<A, B>> {
    Vault::open_migrating(Mirror::new(zero, one).with_events(events), geometry()?, 0, 0, now, DeletePolicy::UnlinkOnly)
}

/// `open_over` the two halves of the partition `flash` moves.
pub fn open<F: Flash>(flash: &F, partition_blocks: u64, now: i64, events: Box<dyn EventSink>) -> manifestus::Result<OneVault<F>> {
    open_over(HalfDev::of(flash.clone(), partition_blocks, Half::Zero), HalfDev::of(flash.clone(), partition_blocks, Half::One), now, events)
}

/// The first eight bytes of a hash as the seed's lines print them.
pub fn prefix(hash: &[u8; 32]) -> String {
    hash[..8].iter().map(|b| format!("{b:02X}")).collect()
}

/// What the open vault holds, in one line: the root entry's and the spine entry's generations, and the kernels.
pub fn describe<A: BlockDev, B: BlockDev>(vault: &mut Vault<A, B>) -> String {
    let root = vault.root();
    let kernels = vault.kernels().cloned().unwrap_or_default();
    let tried = root.and_then(|r| r.tried);
    let active = match &kernels.active {
        Some(a) => format!(
            "active kernel {} of A#{} bytes, {}{}",
            prefix(&a.hash),
            a.size,
            if kernels.proven { "proven" } else { "unproven" },
            match tried {
                Some(t) if t == a.hash => String::from(", and the root entry's mark says a boot has tried it"),
                Some(t) => format!(", and the root entry's mark names another kernel ({})", prefix(&t)),
                None => String::from(", no tried mark"),
            }
        ),
        None => String::from("no active kernel"),
    };
    let before = match &kernels.before {
        Some(b) => format!("the kernel before {} of A#{} bytes", prefix(&b.hash), b.size),
        None => String::from("no kernel before"),
    };
    format!(
        "root entry A#{}, spine entry A#{}; {active}; {before}{}",
        root.map_or(0, |r| r.r#gen),
        vault.generation().unwrap_or(0),
        if vault.degraded() { "; DEGRADED: one half dropped" } else { "" }
    )
}

// ------------------------------------------------------------------------------------------------------------------------------- the running kernel

/// BLAKE3 of a kernel's flat image, and the image's length, from the three pieces a running kernel has of it.
/// The flat image (tools/mkimg `elf_to_flat`, which `sign-kernel` hashes and the seed loads) is the ELF's loaded segments at their addresses from the first one's start to the last one's end in memory, every byte no segment's file part covers being zero.
/// - `head`: from the image's first byte up to .data: the text and the read-only data, with the zeros between them.
/// - `data`: .data as the loader left it, before the kernel wrote any of it.
/// - `zeros`: the bytes from .data's end to the image's end, which the file does not carry: the gap up to .bss, and .bss.
pub fn image_hash(head: &[u8], data: &[u8], zeros: usize) -> ([u8; 32], u64) {
    const ZEROS: [u8; BLOCK] = [0; BLOCK];
    let mut h = blake3::Hasher::new();
    h.update(head);
    h.update(data);
    for _ in 0..zeros / BLOCK {
        h.update(&ZEROS);
    }
    h.update(&ZEROS[..zeros % BLOCK]);
    (*h.finalize().as_bytes(), (head.len() + data.len() + zeros) as u64)
}

/// Where the running kernel stands among the kernels the vault places.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// It is the active kernel, proven or not yet.
    Active { proven: bool },
    /// It is the kernel before: the seed passed the active one over, or something else started this one.
    Before,
    /// The vault places kernels and it is neither: a development gate's kernel, a reload.
    Neither,
    /// The vault places no kernel.
    NoKernel,
}

/// The running kernel, by the hash of its flat image, among `kernels`.
pub fn standing(kernels: &Kernels, running: &[u8; 32]) -> Standing {
    match (&kernels.active, &kernels.before) {
        (Some(a), _) if a.hash == *running => Standing::Active { proven: kernels.proven },
        (_, Some(b)) if b.hash == *running => Standing::Before,
        (None, None) => Standing::NoKernel,
        _ => Standing::Neither,
    }
}

/// Mark the active kernel proven (the engine's `prove_kernel`, one commit), only where the running kernel is the active one and is not proven yet.
/// Returns where the running kernel stood before the call: anything but `Active { proven: false }` wrote nothing.
pub fn prove<A: BlockDev, B: BlockDev>(vault: &mut Vault<A, B>, running: &[u8; 32], now: i64) -> manifestus::Result<Standing> {
    let stood = standing(&vault.kernels().cloned().unwrap_or_default(), running);
    if stood == (Standing::Active { proven: false }) {
        vault.prove_kernel(now)?;
    }
    Ok(stood)
}
