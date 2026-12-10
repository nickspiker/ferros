//! The kernel's hold of the one vault over what the device's own tool makes: a vault made by tools/onevault-image's library, written as sparse images, parsed back over random bytes, then opened, described and proven here as the kernel does it, and read again by the seed's reader.

use ferros_onevault::{board, describe, geometry, half_blocks, half_first, holds, image_hash, live_region, open, prefix, prove, standing, Flash, Half, HalfDev, Standing, OLD_LAYOUT};
use ferros_onevault_image::{build, Flashed, Kernel, Spec};
use ferros_seedcore::{boot, Blocks, Halt, Scratch, Trust, Unread, Unwatched, Unwritten, Which, Writes};
use manifestus::{Block, BlockDev, DeletePolicy, Mirror, NullSink, TryOnceMark, Vault, BLOCK, ZERO_BLOCK};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// A partition in RAM: what was flashed (or nothing), and over it the blocks written since. Every clone is the same partition.
#[derive(Clone)]
struct Ram {
    partition_blocks: u64,
    under: Option<Arc<Flashed>>,
    written: Arc<Mutex<BTreeMap<u64, Block>>>,
    /// Blocks written since the making, flushes, and the lines said.
    writes: Arc<Mutex<u64>>,
    lines: Arc<Mutex<Vec<String>>>,
}

impl Ram {
    fn over(partition_blocks: u64, under: Option<Arc<Flashed>>) -> Ram {
        Ram { partition_blocks, under, written: Default::default(), writes: Default::default(), lines: Default::default() }
    }

    fn writes(&self) -> u64 {
        *self.writes.lock().unwrap()
    }

    fn block(&self, block: u64) -> Block {
        assert!(block < self.partition_blocks, "block {block} is past the partition's {}", self.partition_blocks);
        match (self.written.lock().unwrap().get(&block), &self.under) {
            (Some(b), _) => *b,
            (None, Some(under)) => under.block(block),
            (None, None) => ZERO_BLOCK,
        }
    }
}

impl Flash for Ram {
    fn read(&mut self, block: u64, into: &mut [Block]) -> bool {
        for (k, b) in into.iter_mut().enumerate() {
            *b = self.block(block + k as u64);
        }
        true
    }

    fn write(&mut self, block: u64, from: &[&Block]) -> bool {
        for (k, b) in from.iter().enumerate() {
            assert!(block + (k as u64) < self.partition_blocks);
            self.written.lock().unwrap().insert(block + k as u64, **b);
        }
        *self.writes.lock().unwrap() += from.len() as u64;
        true
    }

    fn flush(&mut self) -> bool {
        true
    }

    fn say(&mut self, line: &str) {
        self.lines.lock().unwrap().push(line.to_string());
    }
}

/// The seed's view of the same partition: the halving is the one function both use.
impl Blocks for Ram {
    fn half_blocks(&self) -> u64 {
        half_blocks(self.partition_blocks)
    }

    fn read(&mut self, half: Half, block: u64, into: &mut Block) -> Result<(), Unread> {
        *into = self.block(half_first(self.partition_blocks, half) + block);
        Ok(())
    }
}

impl Writes for Ram {
    fn write(&mut self, half: Half, block: u64, from: &Block) -> Result<(), Unwritten> {
        self.written.lock().unwrap().insert(half_first(self.partition_blocks, half) + block, *from);
        Ok(())
    }

    fn flush(&mut self) -> Result<(), Unwritten> {
        Ok(())
    }
}

fn keypair() -> ed25519_compact::KeyPair {
    ed25519_compact::KeyPair::from_seed(ed25519_compact::Seed::new([7; 32]))
}

/// A kernel in the three pieces a running kernel has of its image, and the flat image they make: `head`, `data`, then `zeros` zero bytes.
struct Pieces {
    head: Vec<u8>,
    data: Vec<u8>,
    zeros: usize,
}

impl Pieces {
    fn of(seed: u8, head: usize, data: usize, zeros: usize) -> Pieces {
        let bytes = |n: usize, salt: u8| (0..n).map(|i| (i as u32).wrapping_mul(2654435761).to_le_bytes()[2] ^ seed ^ salt).collect();
        Pieces { head: bytes(head, 0), data: bytes(data, 0x5A), zeros }
    }

    /// The flat image as tools/mkimg `elf_to_flat` lays it out: a zeroed buffer of the whole length with the file's bytes copied in.
    fn flat(&self) -> Vec<u8> {
        let mut flat = vec![0u8; self.head.len() + self.data.len() + self.zeros];
        flat[..self.head.len()].copy_from_slice(&self.head);
        flat[self.head.len()..self.head.len() + self.data.len()].copy_from_slice(&self.data);
        flat
    }

    /// The kernel as the tool stores it: the flat image and the signature `ferros-mkimg sign-kernel` makes over its hash.
    fn signed(&self, key: &ed25519_compact::KeyPair) -> Kernel {
        let image = self.flat();
        let signature = key.sk.sign(ferros_seedcore::message(ferros_seedcore::KERNEL_LABEL, blake3::hash(&image).as_bytes()).as_bytes(), None);
        Kernel { image, signature: signature.as_ref().try_into().unwrap() }
    }

    fn running(&self) -> [u8; 32] {
        image_hash(&self.head, &self.data, self.zeros).0
    }
}

const PARTITION: u64 = (1 << 13) + 1;

/// A vault made by the tool, as sparse images over a background of random bytes: the partition a device holds after `fastboot flash ferros`.
fn flashed(spec: &Spec) -> Ram {
    let built = build(spec).unwrap();
    let images = built.images(1 << 20).unwrap();
    let views: Vec<&[u8]> = images.iter().map(|i| i.as_slice()).collect();
    Ram::over(spec.partition_blocks, Some(Arc::new(Flashed::of(spec.partition_blocks, &views, *blake3::hash(b"stale").as_bytes()).unwrap())))
}

/// One boot of the seed's reader over the partition as it stands: which kernel it starts, its hash, and whether this boot wrote the try-once mark.
fn seed_boots(ram: &mut Ram, key: &ed25519_compact::KeyPair) -> (Which, [u8; 32], bool) {
    let public: [u8; 32] = key.pk.as_ref().try_into().unwrap();
    let mut scratch = Box::new(Scratch::new());
    let mut room = vec![0u8; 1 << 22];
    let start = boot(ram, board::ROOT_GEOMETRY, Trust::Pinned(&public), &mut scratch, &mut room, &mut Unwatched).unwrap();
    (start.which, start.hash, start.marked)
}

fn opened(ram: &Ram) -> ferros_onevault::OneVault<Ram> {
    open(ram, ram.partition_blocks, 2_000, Box::new(NullSink)).unwrap()
}

/// The hash a running kernel takes of itself from its three pieces is the hash of the flat image the tool signs, whatever the zeros' length is against the block the zeros are hashed in.
#[test]
fn the_running_kernels_hash_is_its_flat_images() {
    for zeros in [0usize, 1, BLOCK - 1, BLOCK, BLOCK + 1, (1 << 20) + 5] {
        for (head, data) in [(0usize, 0usize), (1, 0), (0, 1), (70_001, 4_099)] {
            let p = Pieces::of(zeros as u8, head, data, zeros);
            let flat = p.flat();
            assert_eq!(image_hash(&p.head, &p.data, p.zeros), (*blake3::hash(&flat).as_bytes(), flat.len() as u64), "head {head}, data {data}, zeros {zeros}");
        }
    }
    // A byte of .bss that is not zero in the image would be another hash: the zeros are the image's, not whatever the running kernel has there.
    let p = Pieces::of(1, 5_000, 300, 9_000);
    let mut flat = p.flat();
    *flat.last_mut().unwrap() = 1;
    assert_ne!(p.running(), *blake3::hash(&flat).as_bytes());
}

/// The kernel started by the seed opens the vault the tool made, says what it holds, knows itself for the active kernel and marks itself proven; the seed's reader then starts it as a proven kernel and writes no mark.
#[test]
fn the_active_kernel_opens_the_vault_and_proves_itself() {
    let key = keypair();
    let (active, before) = (Pieces::of(1, 90_000, 5_000, 300_000), Pieces::of(2, 60_000, 4_000, 100_000));
    let spec = Spec { before: Some(before.signed(&key)), ..Spec::of(PARTITION, active.signed(&key), 1_000) };
    let built = build(&spec).unwrap();
    let mut ram = flashed(&spec);

    // The seed starts the active kernel and writes the try-once mark first: it is unproven.
    assert_eq!(seed_boots(&mut ram, &key), (Which::Active, active.running(), true));

    // The kernel: the probe finds the vault (the mark made the root entry one newer), the engine opens it, and the line says what is there.
    assert_eq!(holds(&ram, PARTITION), Ok((built.root_generation + 1, built.spine_generation)));
    let mut vault = opened(&ram);
    let line = describe(&mut vault);
    assert!(line.starts_with(&format!("root entry A#{}, spine entry A#{}; active kernel {} of A#{} bytes, unproven, and the root entry's mark says a boot has tried it; the kernel before {} of A#{} bytes", built.root_generation + 1, built.spine_generation, prefix(&active.running()), active.flat().len(), prefix(&before.running()), before.flat().len())), "{line}");
    assert_eq!(vault.try_once_mark(), TryOnceMark::Tried);
    assert_eq!(standing(vault.kernels().unwrap(), &active.running()), Standing::Active { proven: false });

    // The proof: one commit, and the vault says proven.
    assert_eq!(prove(&mut vault, &active.running(), 3_000).unwrap(), Standing::Active { proven: false });
    assert!(vault.kernels().unwrap().proven);
    drop(vault);
    let writes = ram.writes();
    assert!(writes > 0);

    // Opened again, as the next boot does: proven, and a second proof writes nothing.
    let mut vault = opened(&ram);
    assert!(describe(&mut vault).contains(", proven,"), "{}", describe(&mut vault));
    assert_eq!(prove(&mut vault, &active.running(), 4_000).unwrap(), Standing::Active { proven: true });
    drop(vault);
    assert_eq!(ram.writes(), writes);

    // The seed again: the active kernel, proven, so no mark is written.
    assert_eq!(seed_boots(&mut ram, &key), (Which::Active, active.running(), false));
    assert!(ram.lines.lock().unwrap().is_empty());
}

/// A kernel that is not the vault's active one proves nothing: the kernel before (the seed passed the active one over) and a kernel the vault does not hold (a development gate's) leave every block as it was.
#[test]
fn a_kernel_that_is_not_the_active_one_proves_nothing() {
    let key = keypair();
    let (active, before, other) = (Pieces::of(1, 90_000, 5_000, 300_000), Pieces::of(2, 60_000, 4_000, 100_000), Pieces::of(3, 60_000, 4_000, 100_000));
    let spec = Spec { before: Some(before.signed(&key)), ..Spec::of(PARTITION, active.signed(&key), 1_000) };
    let mut ram = flashed(&spec);
    // Two boots of the seed: the first tries the active kernel, the second passes it over for the one before.
    assert_eq!(seed_boots(&mut ram, &key), (Which::Active, active.running(), true));
    assert_eq!(seed_boots(&mut ram, &key), (Which::Before, before.running(), false));

    let mut vault = opened(&ram);
    assert_eq!(prove(&mut vault, &before.running(), 3_000).unwrap(), Standing::Before);
    assert_eq!(prove(&mut vault, &other.running(), 3_000).unwrap(), Standing::Neither);
    assert!(!vault.kernels().unwrap().proven);
    drop(vault);
    assert_eq!(ram.writes(), 0, "a kernel that is not the active one wrote to the vault");
    // And the seed still passes the unproven kernel over.
    assert_eq!(seed_boots(&mut ram, &key), (Which::Before, before.running(), false));

    // A vault that places no kernel.
    let mut blank = Ram::over(PARTITION, None);
    let g = geometry().unwrap();
    drop(Vault::open_migrating(Mirror::new(HalfDev::of(blank.clone(), PARTITION, Half::Zero), HalfDev::of(blank.clone(), PARTITION, Half::One)), g, 8, 1 << 11, 1, DeletePolicy::UnlinkOnly).unwrap());
    let writes = blank.writes();
    let mut vault = opened(&blank);
    assert!(describe(&mut vault).contains("no active kernel; no kernel before"), "{}", describe(&mut vault));
    assert_eq!(prove(&mut vault, &other.running(), 3_000).unwrap(), Standing::NoKernel);
    drop(vault);
    assert_eq!(blank.writes(), writes);
    assert_eq!(Blocks::half_blocks(&blank), half_blocks(PARTITION));
    let _ = Flash::flush(&mut blank);
}

/// A partition that holds no one vault is said to hold none and is not written: random bytes (an older layout's remains), zeros (a fresh carve), and a genesis the power cut before its first spine entry.
/// The engine's own open, given such a partition all the same, refuses before it writes a block: it is never the kernel that makes a vault at this stage.
#[test]
fn no_vault_is_said_and_none_is_made() {
    let nothing: [&[u8]; 0] = [];
    let random = Ram::over(PARTITION, Some(Arc::new(Flashed::of(PARTITION, &nothing, *blake3::hash(b"older").as_bytes()).unwrap())));
    let zeros = Ram::over(PARTITION, None);
    // A genesis cut short: the engine's genesis on a blank partition, then its first spine entry (the tract's first block, on each half) gone again.
    let mut cut = Ram::over(PARTITION, None);
    let g = geometry().unwrap();
    drop(Vault::open_migrating(Mirror::new(HalfDev::of(cut.clone(), PARTITION, Half::Zero), HalfDev::of(cut.clone(), PARTITION, Half::One)), g, 8, 1 << 11, 1, DeletePolicy::UnlinkOnly).unwrap());
    for half in [Half::Zero, Half::One] {
        assert!(Flash::write(&mut cut, half_first(PARTITION, half) + g.pages(), &[&ZERO_BLOCK]));
    }
    let cut_writes = cut.writes();

    for (ram, why, before) in [(&random, Halt::NoRoot, 0), (&zeros, Halt::NoRoot, 0), (&cut, Halt::NoSpine, cut_writes)] {
        assert_eq!(holds(ram, PARTITION), Err(why));
        assert!(open(ram, PARTITION, 2_000, Box::new(NullSink)).is_err(), "the engine opened a partition with no vault ({why:?})");
        assert_eq!(ram.writes(), before, "a partition with no vault was written ({why:?})");
    }
    // A partition too short for the root ring.
    assert_eq!(holds(&Ram::over(3, None), 3), Err(Halt::RootRingPastHalf));
}

/// The guard: a one-vault write that would land in a region the older layout still writes is refused with a line and reaches no block; everything else is written, and a block past the half is no block of the device.
#[test]
fn a_write_into_a_live_older_region_is_refused() {
    // The two boards' partitions: the Pro's and akita's.
    for partition in [33_554_427u64, 20_357_627] {
        let ram = Ram::over(partition, None);
        let (mut zero, mut one) = (HalfDev::of(ram.clone(), partition, Half::Zero), HalfDev::of(ram.clone(), partition, Half::One));
        let half = half_blocks(partition);
        let block = [0xA5u8; BLOCK];

        // Half 0's first blocks, where the vault begins: the old ferros_vault file's place, which nothing writes today.
        zero.write(0, &block).unwrap();
        zero.write_run(2, &[&block, &block, &block]).unwrap();
        // Every live region, at its first and last block and across its start.
        let mut refused = 0;
        for r in OLD_LAYOUT.iter().filter(|r| r.written_today) {
            assert!(r.first + r.blocks <= half, "{} reaches into half 1 of a partition of {partition} blocks", r.name);
            for at in [r.first, r.first + r.blocks - 1] {
                assert!(zero.write(at, &block).is_err(), "{} written at {at}", r.name);
                refused += 1;
            }
            assert!(zero.write_run(r.first - 2, &[&block, &block, &block]).is_err());
            refused += 1;
            assert!(zero.erase(r.first + 1, 2).is_err());
            refused += 1;
        }
        // Between the regions and past the last, half 0 is the vault's.
        zero.write((1 << 18) - 1, &block).unwrap();
        zero.write((1 << 19) + (2 << 16), &block).unwrap();
        zero.write(9 << 20, &block).unwrap();
        zero.write(half - 1, &block).unwrap();
        // Half 1 lies clear of all of them on both boards: the partition's middle is past the clips window's end.
        one.write(0, &block).unwrap();
        one.write_run(half - 2, &[&block, &block]).unwrap();
        assert!(live_region(half, half).is_none());

        // What was refused reached no block, and each refusal said so once.
        assert_eq!(ram.writes(), 4 + 4 + 3);
        let lines = ram.lines.lock().unwrap();
        assert_eq!(lines.len(), refused);
        assert!(lines.iter().all(|l| l.contains("REFUSED") && l.contains("which the older layout still writes")), "{lines:?}");
        assert!(lines[0].contains("the old text log") && lines[0].contains(&format!("partition block A#{}", 1 << 18)), "{}", lines[0]);
        drop(lines);

        // Past the half: the other half's block, or none.
        for dev in [&mut zero, &mut one] {
            let mut out = [ZERO_BLOCK; 2];
            assert!(matches!(dev.write(half, &block), Err(manifestus::Error::Bounds(_))));
            assert!(matches!(dev.read_run(half - 1, &mut out), Err(manifestus::Error::Bounds(_))));
            assert!(matches!(dev.write_run(half - 1, &[&block, &block]), Err(manifestus::Error::Bounds(_))));
            assert!(matches!(dev.read(u64::MAX, &mut out[0]), Err(manifestus::Error::Bounds(_))));
            assert_eq!((dev.block_count(), dev.max_blocks()), (half, half));
        }
        // Half 1's block 0 is the partition's middle block, read back thru half 1 alone.
        let mut back = ZERO_BLOCK;
        one.read(0, &mut back).unwrap();
        assert_eq!(back, block);
        assert_eq!(ram.block(half), block);
    }
}
