//! The kernel's store in the one vault (docs/ONE-VAULT.md "The kernel's store in the one vault, as built"): a vault made by tools/onevault-image's library and flashed, the store's values put into it, read back and removed by the one engine that also makes the kernel's proof, and the seed's reader still starting the kernel afterwards.
//!
//! The store here (`Kept`) does with the engine what kernel/src/kvault.rs does: a name's address is BLAKE3 keyed by its class's address key, a value is the store's envelope document (ferros_pieces `kv::sealed_document`), a value over one piece is kept in pieces under a manifest (ferros_pieces `put`), and each class keeps its list of names under a reserved name.
//! The sealing itself (XChaCha20-Poly1305 under keys from the ira and the person) is the kernel's and is not changed by where the blocks lie, so the envelope here carries the value as it is.

use ferros_onevault::{board, describe, half_blocks, half_first, holds, live_region, open, prove, Flash, Half, HalfDev, OneVault, Standing, OLD_LAYOUT};
use ferros_onevault_image::{build, Flashed, Kernel, Spec};
use ferros_seedcore::{boot, Blocks, Halt, Scratch, Trust, Unread, Unwatched, Unwritten, Which, Writes};
use manifestus::{Block, BlockDev, DeletePolicy, Mirror, NullSink, Vault, ZERO_BLOCK};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

// ------------------------------------------------------------------------------------------------------------------------------------- the partition

/// A partition in RAM: what was flashed (or nothing), and over it the blocks written since. Every clone is the same partition.
/// The power can be cut: after `budget` more blocks nothing is written and every write and flush fails, a run being cut where the budget ends.
#[derive(Clone)]
struct Ram {
    partition_blocks: u64,
    under: Option<Arc<Flashed>>,
    written: Arc<Mutex<BTreeMap<u64, Block>>>,
    budget: Arc<Mutex<Option<u64>>>,
    lines: Arc<Mutex<Vec<String>>>,
}

impl Ram {
    fn over(partition_blocks: u64, under: Option<Arc<Flashed>>) -> Ram {
        Ram { partition_blocks, under, written: Default::default(), budget: Default::default(), lines: Default::default() }
    }

    /// The same flashed partition with a copy of the blocks written since: what one more boot would find, written apart from this one.
    fn copy(&self) -> Ram {
        Ram { partition_blocks: self.partition_blocks, under: self.under.clone(), written: Arc::new(Mutex::new(self.written.lock().unwrap().clone())), budget: Default::default(), lines: Default::default() }
    }

    fn cut_after(&self, blocks: u64) {
        *self.budget.lock().unwrap() = Some(blocks);
    }

    /// Whether the power was cut: the budget ran out.
    fn is_cut(&self) -> bool {
        *self.budget.lock().unwrap() == Some(0)
    }

    fn power_back(&self) {
        *self.budget.lock().unwrap() = None;
    }

    fn block(&self, block: u64) -> Block {
        assert!(block < self.partition_blocks, "block {block} is past the partition's {}", self.partition_blocks);
        match (self.written.lock().unwrap().get(&block), &self.under) {
            (Some(b), _) => *b,
            (None, Some(under)) => under.block(block),
            (None, None) => ZERO_BLOCK,
        }
    }

    /// The blocks written since the flash, as (first block of the partition, bytes) in rising order.
    fn written_blocks(&self) -> Vec<u64> {
        self.written.lock().unwrap().keys().copied().collect()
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
            let mut budget = self.budget.lock().unwrap();
            match &mut *budget {
                Some(0) => return false,
                Some(n) => *n -= 1,
                None => {}
            }
            self.written.lock().unwrap().insert(block + k as u64, **b);
        }
        true
    }

    fn flush(&mut self) -> bool {
        !self.is_cut()
    }

    fn say(&mut self, line: &str) {
        self.lines.lock().unwrap().push(line.to_string());
    }
}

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

// --------------------------------------------------------------------------------------------------------------------------------------- the kernels

fn keypair() -> ed25519_compact::KeyPair {
    ed25519_compact::KeyPair::from_seed(ed25519_compact::Seed::new([7; 32]))
}

/// A flat kernel image of `len` bytes, signed as `ferros-mkimg sign-kernel` signs one.
fn kernel(seed: u8, len: usize, key: &ed25519_compact::KeyPair) -> Kernel {
    let image: Vec<u8> = (0..len).map(|i| (i as u32).wrapping_mul(2654435761).to_le_bytes()[2] ^ seed).collect();
    let signature = key.sk.sign(ferros_seedcore::message(ferros_seedcore::KERNEL_LABEL, blake3::hash(&image).as_bytes()).as_bytes(), None);
    Kernel { image, signature: signature.as_ref().try_into().unwrap() }
}

/// A vault made by the tool, as sparse images over a background of random bytes: the partition a device holds after `fastboot flash ferros`.
fn flashed(spec: &Spec) -> Ram {
    let built = build(spec).unwrap();
    let images = built.images(1 << 20).unwrap();
    let views: Vec<&[u8]> = images.iter().map(|i| i.as_slice()).collect();
    Ram::over(spec.partition_blocks, Some(Arc::new(Flashed::of(spec.partition_blocks, &views, *blake3::hash(b"stale").as_bytes()).unwrap())))
}

/// One boot of the seed's reader over the partition as it stands: which kernel it starts, its hash (the reader has held the bytes to it and to the signature), and whether this boot wrote the try-once mark.
fn seed_boots(ram: &mut Ram, key: &ed25519_compact::KeyPair) -> Result<(Which, [u8; 32], bool), Halt> {
    let public: [u8; 32] = key.pk.as_ref().try_into().unwrap();
    let mut scratch = Box::new(Scratch::new());
    let mut room = vec![0u8; 1 << 23];
    let start = boot(ram, board::ROOT_GEOMETRY, Trust::Pinned(&public), &mut scratch, &mut room, &mut Unwatched)?;
    Ok((start.which, start.hash, start.marked))
}

fn opened(ram: &Ram) -> OneVault<Ram> {
    open(ram, ram.partition_blocks, 2_000, Box::new(NullSink)).unwrap()
}

// ----------------------------------------------------------------------------------------------------------------------------------------- the store

/// The names list's reserved name, as kvault.rs has it.
const NAMES: &str = "\0names";

#[derive(Debug)]
enum Fault {
    Engine(manifestus::Error),
    Pieces(ferros_pieces::Error<Box<Fault>>),
    Document,
}

impl From<manifestus::Error> for Fault {
    fn from(e: manifestus::Error) -> Fault {
        Fault::Engine(e)
    }
}

/// One class of the kernel's store over an engine: its address key is the class's (the device's from the ira, the person's from their keys), and that key is all that tells its names from another class's and from everything else in the vault.
struct Kept<'a, A: BlockDev, B: BlockDev> {
    vault: &'a mut Vault<A, B>,
    key: [u8; 32],
    now: i64,
}

impl<A: BlockDev, B: BlockDev> ferros_pieces::Store for Kept<'_, A, B> {
    type Error = Box<Fault>;
    fn get(&mut self, addr: &[u8; 32]) -> Result<Option<Vec<u8>>, Box<Fault>> {
        match self.vault.get(addr).map_err(|e| Box::new(Fault::Engine(e)))? {
            Some(doc) => {
                let envelope = ferros_pieces::kv::envelope_of(&doc).filter(|e| e.len() >= 40).ok_or(Box::new(Fault::Document))?;
                Ok(Some(envelope[24..envelope.len() - 16].to_vec()))
            }
            None => Ok(None),
        }
    }
    fn put(&mut self, addr: &[u8; 32], value: &[u8]) -> Result<(), Box<Fault>> {
        // The envelope's shape as kvault.rs `seal` makes it: 24 bytes of nonce in front and 16 of tag behind, here zeros around the value as it is.
        let envelope = [&[0u8; 24][..], value, &[0u8; 16][..]].concat();
        let doc = ferros_pieces::kv::sealed_document(envelope, self.now).ok_or(Box::new(Fault::Document))?;
        self.vault.put(addr, &doc, self.now).map_err(|e| Box::new(Fault::Engine(e)))
    }
    fn delete(&mut self, addr: &[u8; 32]) -> Result<bool, Box<Fault>> {
        self.vault.delete(addr, self.now).map_err(|e| Box::new(Fault::Engine(e)))
    }
}

impl<A: BlockDev, B: BlockDev> Kept<'_, A, B> {
    fn addr(&self, name: &str) -> [u8; 32] {
        *blake3::keyed_hash(&self.key, name.as_bytes()).as_bytes()
    }

    fn whole(&mut self, name: &str) -> Result<Option<Vec<u8>>, Fault> {
        let a = self.addr(name);
        ferros_pieces::Store::get(self, &a).map_err(|e| *e)
    }

    fn names(&mut self) -> Result<Vec<String>, Fault> {
        match self.whole(NAMES)? {
            None => Ok(Vec::new()),
            Some(doc) => ferros_pieces::kv::names_of(&doc).ok_or(Fault::Document),
        }
    }

    fn put_names(&mut self, names: &[String]) -> Result<(), Fault> {
        let doc = ferros_pieces::kv::names_document(names, self.now).ok_or(Fault::Document)?;
        let a = self.addr(NAMES);
        ferros_pieces::Store::put(self, &a, &doc).map_err(|e| *e)
    }

    /// kvault.rs `set`: whole or in pieces, the other shape removed, then the name listed.
    fn set(&mut self, name: &str, value: &[u8]) -> Result<(), Fault> {
        let key = self.key;
        let place = ferros_pieces::Place::new(&key, name.as_bytes());
        let a = self.addr(name);
        let now = self.now;
        if value.len() > ferros_pieces::PIECE {
            ferros_pieces::put(self, &place, value, now).map_err(Fault::Pieces)?;
            self.vault.delete(&a, now)?;
        } else {
            ferros_pieces::Store::put(self, &a, value).map_err(|e| *e)?;
            ferros_pieces::remove(self, &place, now).map_err(Fault::Pieces)?;
        }
        let mut names = self.names()?;
        if !names.iter().any(|n| n == name) {
            names.push(name.to_string());
            names.sort();
            self.put_names(&names)?;
        }
        Ok(())
    }

    /// kvault.rs `get_by_key`.
    fn get(&mut self, name: &str) -> Result<Option<Vec<u8>>, Fault> {
        if let Some(v) = self.whole(name)? {
            return Ok(Some(v));
        }
        let key = self.key;
        ferros_pieces::read_whole(self, &ferros_pieces::Place::new(&key, name.as_bytes())).map_err(Fault::Pieces)
    }

    /// kvault.rs `remove_key`.
    fn remove(&mut self, name: &str) -> Result<bool, Fault> {
        let a = self.addr(name);
        let now = self.now;
        let mut existed = self.vault.delete(&a, now)?;
        let key = self.key;
        existed |= ferros_pieces::remove(self, &ferros_pieces::Place::new(&key, name.as_bytes()), now).map_err(Fault::Pieces)?;
        let mut names = self.names()?;
        if let Some(i) = names.iter().position(|n| n == name) {
            names.remove(i);
            self.put_names(&names)?;
        }
        Ok(existed)
    }
}

/// The device class's address key and the person's: two keys, as kvault.rs derives two.
const DEVICE: [u8; 32] = [0xD0; 32];
const PERSON: [u8; 32] = [0x1D; 32];

fn kept<A: BlockDev, B: BlockDev>(vault: &mut Vault<A, B>, key: [u8; 32], now: i64) -> Kept<'_, A, B> {
    Kept { vault, key, now }
}

fn bytes(n: usize, salt: u8) -> Vec<u8> {
    (0..n).map(|i| (i as u32).wrapping_mul(40503).to_le_bytes()[1] ^ salt).collect()
}

const PARTITION: u64 = (1 << 13) + 1;

/// Each half's blocks written since the flash are the other half's, block for block: the engine's mirror, whoever wrote.
fn halves_alike(ram: &Ram) {
    let (half, one) = (half_blocks(ram.partition_blocks), half_first(ram.partition_blocks, Half::One));
    for block in ram.written_blocks() {
        // The block's number within its half: half 0's blocks come first, half 1's from `one`.
        let p = if block < one { block } else { block - one };
        assert!(p < half, "block A#{block} is in neither half");
        assert!(ram.block(p) == ram.block(one + p), "block A#{p} differs between the halves");
    }
}

// ----------------------------------------------------------------------------------------------------------------------------------------- the tests

/// The store in a flashed one vault: empty at first, then its values set, read back and removed, in two classes kept apart by their keys, beside the two kernels; the proof made by the same engine; all of it there at the next open; and the seed's reader starting the kernel at every stage.
#[test]
fn the_store_lives_in_the_one_vault_beside_the_kernels() {
    let key = keypair();
    let (active, before) = (kernel(1, 395_000, &key), kernel(2, 164_000, &key));
    let spec = Spec { before: Some(before.clone()), ..Spec::of(PARTITION, active.clone(), 1_000) };
    let mut ram = flashed(&spec);

    // The seed starts the active kernel, unproven, and marks it tried.
    assert_eq!(seed_boots(&mut ram, &key), Ok((Which::Active, active.hash(), true)));
    assert!(holds(&ram, PARTITION).is_ok());

    // The kernel: one open, and the store is in it. No migration: a one vault that never held the store holds an empty one.
    let mut vault = opened(&ram);
    let kernels = vault.kernels().cloned().unwrap();
    assert_eq!(kept(&mut vault, DEVICE, 2_000).names().unwrap(), Vec::<String>::new());
    assert_eq!(kept(&mut vault, DEVICE, 2_000).get("genesis").unwrap(), None);

    // The boot's first write, as vault_boot.rs makes it: the genesis value.
    let genesis = ferros_pieces::kv::genesis_document(2_000).unwrap();
    let plow = vault.engine_stats().plow;
    kept(&mut vault, DEVICE, 2_000).set("genesis", &genesis).unwrap();
    let first_set = vault.engine_stats().plow - plow;
    // A setting, a capsule in pieces, and a value that changes shape (whole, then in pieces, then whole).
    let (setting, capsule, capsule_two) = (bytes(40, 3), bytes(1_300_000, 4), bytes(ferros_pieces::PIECE + 1, 5));
    let plow = vault.engine_stats().plow;
    kept(&mut vault, DEVICE, 2_001).set("device.brightness", &setting).unwrap();
    let small_set = vault.engine_stats().plow - plow;
    kept(&mut vault, DEVICE, 2_002).set("init", &capsule).unwrap();
    kept(&mut vault, DEVICE, 2_003).set("display", &setting).unwrap();
    kept(&mut vault, DEVICE, 2_004).set("display", &capsule_two).unwrap();
    // The same names in the person's class are other values at other addresses.
    kept(&mut vault, PERSON, 2_005).set("init", &setting).unwrap();
    kept(&mut vault, PERSON, 2_006).set("map.layout", &bytes(9_000, 6)).unwrap();
    println!("a first set of a small value moved the plow A#{first_set} blocks (the value, the index's path, the names list and its path); a later one A#{small_set}");

    let read = |vault: &mut OneVault<Ram>| {
        assert_eq!(kept(vault, DEVICE, 0).get("genesis").unwrap().as_deref().and_then(ferros_pieces::kv::genesis_of), Some(Some(2_000)));
        assert_eq!(kept(vault, DEVICE, 0).get("device.brightness").unwrap(), Some(setting.clone()));
        assert_eq!(kept(vault, DEVICE, 0).get("init").unwrap(), Some(capsule.clone()));
        assert_eq!(kept(vault, DEVICE, 0).get("display").unwrap(), Some(capsule_two.clone()));
        assert_eq!(kept(vault, DEVICE, 0).names().unwrap(), ["device.brightness", "display", "genesis", "init"]);
        assert_eq!(kept(vault, PERSON, 0).get("init").unwrap(), Some(setting.clone()));
        assert_eq!(kept(vault, PERSON, 0).get("map.layout").unwrap(), Some(bytes(9_000, 6)));
        assert_eq!(kept(vault, PERSON, 0).get("genesis").unwrap(), None);
        assert_eq!(kept(vault, PERSON, 0).names().unwrap(), ["init", "map.layout"]);
    };
    read(&mut vault);
    // The kernels are placed as they were: same hashes, sizes and signatures (their runs are the engine's to move).
    let now = vault.kernels().cloned().unwrap();
    assert_eq!((now.active.as_ref().map(|k| (k.hash, k.size)), now.before.as_ref().map(|k| (k.hash, k.size)), now.proven), (kernels.active.as_ref().map(|k| (k.hash, k.size)), kernels.before.as_ref().map(|k| (k.hash, k.size)), false));

    // The seed, were the power to go now: the active kernel, tried and unproven, is passed over for the one before, whose bytes the store's writes have not disturbed.
    assert_eq!(seed_boots(&mut ram.copy(), &key), Ok((Which::Before, before.hash(), false)));

    // The proof, by the engine that holds the store: no second open.
    assert_eq!(prove(&mut vault, &active.hash(), 3_000).unwrap(), Standing::Active { proven: false });
    assert_eq!(seed_boots(&mut ram.copy(), &key), Ok((Which::Active, active.hash(), false)));
    read(&mut vault);

    // Removals: a whole value, one in pieces, and one that is not there.
    assert!(kept(&mut vault, DEVICE, 3_001).remove("device.brightness").unwrap());
    assert!(kept(&mut vault, DEVICE, 3_002).remove("display").unwrap());
    assert!(!kept(&mut vault, DEVICE, 3_003).remove("never").unwrap());
    kept(&mut vault, DEVICE, 3_004).set("display", &setting).unwrap();
    assert!(!vault.degraded());
    assert!(describe(&mut vault).contains(", proven,"));
    drop(vault);

    // The next boot: the seed starts the proven kernel and writes nothing; the store is as it was left.
    assert_eq!(seed_boots(&mut ram, &key), Ok((Which::Active, active.hash(), false)));
    let mut vault = opened(&ram);
    assert_eq!(kept(&mut vault, DEVICE, 0).get("device.brightness").unwrap(), None);
    assert_eq!(kept(&mut vault, DEVICE, 0).get("display").unwrap(), Some(setting.clone()));
    assert_eq!(kept(&mut vault, DEVICE, 0).get("init").unwrap(), Some(capsule.clone()));
    assert_eq!(kept(&mut vault, DEVICE, 0).names().unwrap(), ["display", "genesis", "init"]);
    assert_eq!(kept(&mut vault, PERSON, 0).names().unwrap(), ["init", "map.layout"]);
    assert_eq!(prove(&mut vault, &active.hash(), 4_000).unwrap(), Standing::Active { proven: true });
    drop(vault);
    halves_alike(&ram);
    assert!(ram.lines.lock().unwrap().is_empty(), "{:?}", ram.lines.lock().unwrap());
}

/// The store written for lap after lap of the tract, the spine moving from residence to residence under it and the reap moving the kernels' furrows: at every stage the seed's reader starts the kernel, and the store reads what was last set.
#[test]
fn the_seed_starts_the_kernel_however_long_the_store_is_written() {
    let key = keypair();
    let (active, before) = (kernel(1, 395_000, &key), kernel(2, 164_000, &key));
    // A spine of 2^3 entries that moves every second rotation: the store's commits move it many times here, each a root ring entry.
    let spec = Spec { before: Some(before.clone()), proven: true, ring_log2: 3, residency: 2, ..Spec::of(PARTITION, active.clone(), 1_000) };
    let ram = flashed(&spec);
    let mut vault = opened(&ram);
    let (root, runs, tract) = (vault.root().unwrap().r#gen, vault.kernels().unwrap().active.as_ref().unwrap().runs.clone(), vault.tract_blocks());
    let mut last: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut round = 0u32;
    while vault.engine_stats().plow < 6 * tract {
        let name = format!("setting.{}", round % 23);
        if round % 7 == 3 && last.contains_key(&name) {
            assert!(kept(&mut vault, DEVICE, 2_000 + round as i64).remove(&name).unwrap());
            last.remove(&name);
        } else {
            let value = bytes(20_000 + (round as usize * 977) % 60_000, round as u8);
            kept(&mut vault, DEVICE, 2_000 + round as i64).set(&name, &value).unwrap();
            last.insert(name, value);
        }
        if round % 16 == 0 {
            assert_eq!(seed_boots(&mut ram.copy(), &key), Ok((Which::Active, active.hash(), false)), "round {round}");
            for (name, value) in &last {
                assert_eq!(kept(&mut vault, DEVICE, 0).get(name).unwrap().as_ref(), Some(value), "{name} at round {round}");
            }
        }
        round += 1;
    }
    assert!(vault.root().unwrap().r#gen > root + 4, "the spine did not move");
    assert_ne!(vault.kernels().unwrap().active.as_ref().unwrap().runs, runs, "the reap never moved the kernel");
    assert!(!vault.degraded());
    drop(vault);

    // The next boot, and the kernel before is still there to fall back to: both read whole by the seed's reader.
    assert_eq!(seed_boots(&mut ram.copy(), &key), Ok((Which::Active, active.hash(), false)));
    let mut vault = opened(&ram);
    for (name, value) in &last {
        assert_eq!(kept(&mut vault, DEVICE, 0).get(name).unwrap().as_ref(), Some(value));
    }
    let mut names: Vec<String> = last.keys().cloned().collect();
    names.sort();
    assert_eq!(kept(&mut vault, DEVICE, 0).names().unwrap(), names);
    assert_eq!(vault.kernels().unwrap().before.as_ref().map(|k| k.hash), Some(before.hash()));
    assert_eq!(manifestus::read_kernel_at(&mut HalfDev::of(ram.clone(), PARTITION, Half::One), vault.tract_base(), vault.kernels().unwrap().before.as_ref().unwrap()).unwrap(), before.image);
    drop(vault);
    halves_alike(&ram);
}

/// The power cut after every block the store's writes send to the flash: at the next boot the seed's reader starts the kernel, the engine opens, a value the cut write did not touch is whole, a value it did touch is the old one or the new one, and the store takes writes again.
#[test]
fn a_power_cut_at_any_block_of_a_store_write_costs_the_seed_nothing() {
    let key = keypair();
    let (active, before) = (kernel(1, 120_000, &key), kernel(2, 90_000, &key));
    let spec = Spec { before: Some(before), proven: true, ..Spec::of(PARTITION, active.clone(), 1_000) };
    let base = flashed(&spec);
    let (kept_value, old, new, capsule) = (bytes(30_000, 1), bytes(5_000, 2), bytes(7_000, 3), bytes(ferros_pieces::PIECE + 10_000, 4));
    {
        let mut vault = opened(&base);
        kept(&mut vault, DEVICE, 2_000).set("kept", &kept_value).unwrap();
        kept(&mut vault, DEVICE, 2_001).set("changes", &old).unwrap();
        kept(&mut vault, DEVICE, 2_002).set("goes", &old).unwrap();
    }
    let mut cut = 0u64;
    loop {
        let mut ram = base.copy();
        ram.cut_after(cut);
        // The boot whose writes the power cuts: an overwrite, a value in pieces, a removal.
        let done = open(&ram, PARTITION, 3_000, Box::new(NullSink)).map_err(Fault::Engine).and_then(|mut vault| {
            kept(&mut vault, DEVICE, 3_000).set("changes", &new)?;
            kept(&mut vault, DEVICE, 3_001).set("capsule", &capsule)?;
            kept(&mut vault, DEVICE, 3_002).remove("goes")?;
            Ok(())
        });
        // The writes came to their end only where the budget outlasted them: the last block may be the last the budget allowed.
        let finished = done.is_ok();
        ram.power_back();

        // The next boot.
        assert_eq!(seed_boots(&mut ram, &key), Ok((Which::Active, active.hash(), false)), "cut after A#{cut} blocks");
        let mut vault = open(&ram, PARTITION, 4_000, Box::new(NullSink)).unwrap_or_else(|e| panic!("cut after A#{cut} blocks: the engine did not open: {e}"));
        assert_eq!(kept(&mut vault, DEVICE, 0).get("kept").unwrap(), Some(kept_value.clone()), "cut after A#{cut} blocks");
        let changes = kept(&mut vault, DEVICE, 0).get("changes").unwrap();
        assert!(changes == Some(old.clone()) || changes == Some(new.clone()), "cut after A#{cut} blocks");
        let goes = kept(&mut vault, DEVICE, 0).get("goes").unwrap();
        assert!(goes.is_none() || goes == Some(old.clone()), "cut after A#{cut} blocks");
        // A value in pieces is there whole or not at all: its manifest is written last (ferros_pieces `put`).
        let got = kept(&mut vault, DEVICE, 0).get("capsule").unwrap();
        assert!(got.is_none() || got == Some(capsule.clone()), "cut after A#{cut} blocks");
        if finished {
            assert_eq!((changes, goes, got), (Some(new.clone()), None, Some(capsule.clone())));
        }
        // And the store is written again: the same three, now to their end.
        kept(&mut vault, DEVICE, 4_000).set("changes", &new).unwrap();
        kept(&mut vault, DEVICE, 4_001).set("capsule", &capsule).unwrap();
        kept(&mut vault, DEVICE, 4_002).remove("goes").unwrap();
        assert_eq!(kept(&mut vault, DEVICE, 0).get("capsule").unwrap(), Some(capsule.clone()));
        assert_eq!(kept(&mut vault, DEVICE, 0).names().unwrap(), ["capsule", "changes", "kept"]);
        drop(vault);
        assert_eq!(seed_boots(&mut ram, &key), Ok((Which::Active, active.hash(), false)), "cut after A#{cut} blocks, written again");
        if finished {
            break;
        }
        cut += 1;
    }
    assert!(cut > 1 << 8, "the writes were only A#{cut} blocks");
    println!("the power was cut after each of A#{cut} blocks");
}

/// A partition with no one vault, the kernel's store live in its two older regions: the probe says none, the engine's open refuses, not a block is written, and the older store opens and reads as before.
#[test]
fn a_partition_with_no_one_vault_keeps_the_older_store() {
    /// One of kvault.rs's two regions as the engine's device.
    struct Region(Ram, u64, u64);
    impl BlockDev for Region {
        fn block_count(&self) -> u64 {
            self.2
        }
        fn max_blocks(&self) -> u64 {
            self.2
        }
        fn read(&mut self, lba: u64, buf: &mut Block) -> manifestus::Result<()> {
            assert!(lba < self.2);
            *buf = self.0.block(self.1 + lba);
            Ok(())
        }
        fn write(&mut self, lba: u64, buf: &Block) -> manifestus::Result<()> {
            assert!(lba < self.2);
            assert!(Flash::write(&mut self.0, self.1 + lba, &[buf]));
            Ok(())
        }
        fn flush(&mut self) -> manifestus::Result<()> {
            Ok(())
        }
    }
    // The Pro's partition, random bytes wherever nothing was written.
    let partition = 33_554_427u64;
    let nothing: [&[u8]; 0] = [];
    let ram = Ram::over(partition, Some(Arc::new(Flashed::of(partition, &nothing, *blake3::hash(b"older").as_bytes()).unwrap())));
    let region = OLD_LAYOUT.iter().find(|r| r.name.starts_with("the kernel's own vault")).unwrap();
    let (first, each) = (region.first, region.blocks / 2);
    // The install door's carve zeroes the regions (kernel process.rs `fresh_regions`); the engine's host profile then makes the store there, as kvault.rs `open` does.
    let older = |ram: &Ram| Vault::open(Mirror::new(Region(ram.clone(), first, each), Region(ram.clone(), first + each, each)), manifestus::HOST_RING_LOG2, 1_000, DeletePolicy::UnlinkOnly).unwrap();
    {
        let mut ram = ram.clone();
        for block in first..first + (1 << 9) {
            assert!(Flash::write(&mut ram, block, &[&ZERO_BLOCK]));
            assert!(Flash::write(&mut ram, block + each, &[&ZERO_BLOCK]));
        }
        let mut vault = older(&ram);
        kept(&mut vault, DEVICE, 1_000).set("init", &bytes(700_000, 1)).unwrap();
        kept(&mut vault, DEVICE, 1_001).set("device.brightness", &bytes(40, 2)).unwrap();
    }
    let written = ram.written_blocks();

    // The probe is all the kernel asks of such a partition: with its answer the engine's open of a one vault is never called (kernel onevault.rs `boot`), and the store opens on its regions (tests/hold.rs `no_vault_is_said_and_none_is_made` holds that open to writing nothing all the same).
    assert_eq!(holds(&ram, partition), Err(Halt::NoRoot));
    assert_eq!(ram.written_blocks(), written, "a partition with no one vault was written");

    let mut vault = older(&ram);
    assert_eq!(kept(&mut vault, DEVICE, 0).get("init").unwrap(), Some(bytes(700_000, 1)));
    assert_eq!(kept(&mut vault, DEVICE, 0).names().unwrap(), ["device.brightness", "init"]);
}

/// Where the store's writes end today on the Pro: half 0's tract runs into the old text log 1 GiB into the partition, which the kernel still writes, and the guard refuses the write that would land there.
/// Run with `--ignored` (it writes 1 GiB to each half, in RAM): the store is written until a write fails, and what that failure is and leaves behind is held here.
#[test]
#[ignore = "writes 1 GiB to each half of a partition in RAM"]
fn the_stores_writes_end_at_the_old_text_log() {
    let key = keypair();
    let active = kernel(1, 6_622_456, &key);
    let partition = 33_554_427u64;
    let spec = Spec { proven: true, ..Spec::of(partition, active.clone(), 1_000) };
    let mut ram = flashed(&spec);
    let wall = OLD_LAYOUT.iter().find(|r| r.written_today).unwrap();
    assert_eq!((wall.name, wall.first), ("the old text log", 1 << 18));

    let mut vault = opened(&ram);
    let start = vault.engine_stats().plow;
    kept(&mut vault, DEVICE, 2_000).set("kept", &bytes(30_000, 1)).unwrap();
    // Capsules of 8 MiB, each stored once under its own name (a development loop's `store put`), until one is refused.
    let capsule = bytes(1 << 23, 9);
    let mut stored = 0u32;
    let refusal = loop {
        match kept(&mut vault, DEVICE, 2_001 + stored as i64).set(&format!("capsule.{stored}"), &capsule) {
            Ok(()) => stored += 1,
            Err(e) => break e,
        }
        assert!(stored < 1 << 8, "the store's writes never met the old text log");
    };
    let plow = vault.engine_stats().plow;
    println!("the store took A#{stored} capsules of 8 MiB, the plow from A#{start} to A#{plow} of a tract of A#{} blocks at base A#{}; then: {refusal:?}", vault.tract_blocks(), vault.tract_base());
    // The failure is the guard's refusal, said in the log's line, and it reached no block of the old text log.
    let lines = ram.lines.lock().unwrap().clone();
    assert!(!lines.is_empty() && lines.iter().all(|l| l.contains("REFUSED") && l.contains("the old text log")), "{lines:?}");
    assert!(format!("{refusal:?}").contains("REFUSED"), "{refusal:?}");
    assert!(ram.written_blocks().iter().all(|&b| live_region(b, 1).is_none()), "a block of a live older region was written");
    // The engine that met the refusal, for the rest of that boot: what a read of a value committed long before answers, and a small write. Printed, not held: as measured 2026-12-10 the read fails too (the engine's index in RAM is left naming the blocks the refused write never landed), which is the engine's to mend.
    let read = kept(&mut vault, DEVICE, 0).get("kept").map(|v| v == Some(bytes(30_000, 1)));
    let again = kept(&mut vault, DEVICE, 2_900).set("small", &bytes(40, 7));
    println!("on the same engine after the refusal: a read of a value committed before it: {read:?}; a small value set: {again:?}");
    // Half 1 is not dropped for it: the first copy's refusal fails the write, it does not degrade the mirror.
    assert!(!vault.degraded());
    drop(vault);

    // The next boot: the seed starts the kernel, the engine opens, and everything stored before the refusal reads whole.
    assert_eq!(seed_boots(&mut ram, &key), Ok((Which::Active, active.hash(), false)));
    let mut vault = opened(&ram);
    assert_eq!(kept(&mut vault, DEVICE, 0).get("kept").unwrap(), Some(bytes(30_000, 1)));
    assert_eq!(kept(&mut vault, DEVICE, 0).get(&format!("capsule.{}", stored - 1)).unwrap(), Some(capsule.clone()));
    // What the store can still do there: how many small writes, and whether a removal lands.
    let mut small = 0u32;
    while kept(&mut vault, DEVICE, 5_000).set(&format!("small.{small}"), &bytes(40, 7)).is_ok() {
        small += 1;
        assert!(small < 1 << 16);
    }
    let removed = kept(&mut vault, DEVICE, 5_001).remove("capsule.0");
    println!("after the refusal and a new boot: A#{small} more small values were taken before the next refusal; a removal of the first capsule then: {removed:?}");
    drop(vault);
    assert_eq!(seed_boots(&mut ram, &key), Ok((Which::Active, active.hash(), false)));
    let mut vault = opened(&ram);
    assert_eq!(kept(&mut vault, DEVICE, 0).get("kept").unwrap(), Some(bytes(30_000, 1)));
}
