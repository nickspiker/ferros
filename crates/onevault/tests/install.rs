//! A kernel update as a vault write (docs/ONE-VAULT.md decisions 0, 7 and 9; "A kernel update is a vault write, as built"): `ferros_onevault::install` over a vault of the Pro's shape made by tools/onevault-image's library and flashed, and the seed's own reader (ferros_seedcore `boot`, the pinned key, every byte held to the hash and the signature) saying what the next start is.

use ferros_onevault::{board, half_blocks, half_first, install, kernels_words, live_region, open, prefix, prove, reach, room, signer_known, Flash, Half, Installed, OneVault, Refused, Standing, Was, OLD_LAYOUT};
use ferros_onevault_image::{build, Flashed, Kernel, Spec};
use ferros_seedcore::{boot, Blocks, Halt, Scratch, Trust, Unread, Unwatched, Unwritten, Which, Writes};
use manifestus::{kernel_key, Block, NullSink};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

// ------------------------------------------------------------------------------------------------------------------------------------- the partition

/// A partition in RAM: what was flashed, and over it the blocks written since. Every clone is the same partition.
/// The power can be cut: after `budget` more blocks nothing is written and every write and flush fails, a run being cut where the budget ends.
#[derive(Clone)]
struct Ram {
    partition_blocks: u64,
    under: Arc<Flashed>,
    written: Arc<Mutex<BTreeMap<u64, Block>>>,
    budget: Arc<Mutex<Option<u64>>>,
    /// Blocks the engine has written thru the flash since the making (the seed's own write, the mark, is not counted).
    writes: Arc<Mutex<u64>>,
    lines: Arc<Mutex<Vec<String>>>,
}

impl Ram {
    /// The same flashed partition with a copy of the blocks written since: what one more boot would find, written apart from this one.
    fn copy(&self) -> Ram {
        Ram { partition_blocks: self.partition_blocks, under: self.under.clone(), written: Arc::new(Mutex::new(self.written.lock().unwrap().clone())), budget: Default::default(), writes: Default::default(), lines: Default::default() }
    }

    fn cut_after(&self, blocks: u64) {
        *self.budget.lock().unwrap() = Some(blocks);
    }

    fn power_back(&self) {
        *self.budget.lock().unwrap() = None;
    }

    fn writes(&self) -> u64 {
        *self.writes.lock().unwrap()
    }

    fn block(&self, block: u64) -> Block {
        assert!(block < self.partition_blocks, "block {block} is past the partition's {}", self.partition_blocks);
        match self.written.lock().unwrap().get(&block) {
            Some(b) => *b,
            None => self.under.block(block),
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
            let mut budget = self.budget.lock().unwrap();
            match &mut *budget {
                Some(0) => return false,
                Some(n) => *n -= 1,
                None => {}
            }
            self.written.lock().unwrap().insert(block + k as u64, **b);
            *self.writes.lock().unwrap() += 1;
        }
        true
    }

    fn flush(&mut self) -> bool {
        *self.budget.lock().unwrap() != Some(0)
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

/// A throwaway key, made here from a fixed seed: no key of the owner's is read.
fn keypair(seed: u8) -> ed25519_compact::KeyPair {
    ed25519_compact::KeyPair::from_seed(ed25519_compact::Seed::new([seed; 32]))
}

fn public(key: &ed25519_compact::KeyPair) -> [u8; 32] {
    key.pk.as_ref().try_into().unwrap()
}

/// A flat kernel image of `len` bytes, signed as `ferros-mkimg sign-kernel` signs one.
fn kernel(seed: u8, len: usize, key: &ed25519_compact::KeyPair) -> Kernel {
    let image: Vec<u8> = (0..len).map(|i| (i as u32).wrapping_mul(2654435761).to_le_bytes()[2] ^ seed).collect();
    let signature = key.sk.sign(ferros_seedcore::message(ferros_seedcore::KERNEL_LABEL, blake3::hash(&image).as_bytes()).as_bytes(), None);
    Kernel { image, signature: signature.as_ref().try_into().unwrap() }
}

/// The Pro's ferros partition, in blocks.
const PRO: u64 = 33_554_427;

/// A vault made by the tool, as sparse images over a background of random bytes: the partition a device holds after `fastboot flash ferros`.
fn flashed(spec: &Spec) -> Ram {
    let built = build(spec).unwrap();
    let images = built.images(1 << 20).unwrap();
    let views: Vec<&[u8]> = images.iter().map(|i| i.as_slice()).collect();
    let under = Arc::new(Flashed::of(spec.partition_blocks, &views, *blake3::hash(b"stale").as_bytes()).unwrap());
    Ram { partition_blocks: spec.partition_blocks, under, written: Default::default(), budget: Default::default(), writes: Default::default(), lines: Default::default() }
}

/// One boot of the seed's reader over the partition as it stands: which kernel it starts, its hash (the reader has held the bytes to it and to the signature), and whether this boot wrote the try-once mark.
fn seed_boots(ram: &mut Ram, key: &ed25519_compact::KeyPair) -> Result<(Which, [u8; 32], bool), Halt> {
    let mut scratch = Box::new(Scratch::new());
    let mut destination = vec![0u8; 1 << 23];
    let start = boot(ram, board::ROOT_GEOMETRY, Trust::Pinned(&public(key)), &mut scratch, &mut destination, &mut Unwatched)?;
    assert_eq!(*blake3::hash(&destination[..start.size as usize]).as_bytes(), start.hash);
    Ok((start.which, start.hash, start.marked))
}

fn opened(ram: &Ram) -> OneVault<Ram> {
    open(ram, ram.partition_blocks, 2_000, Box::new(NullSink)).unwrap()
}

/// `install` of `k` under `key`.
fn installs(vault: &mut OneVault<Ram>, ram: &Ram, k: &Kernel, key: &ed25519_compact::KeyPair, now: i64) -> Result<Installed, Refused> {
    install(vault, ram.partition_blocks, &k.image, &k.signature, &public(key), now)
}

/// The kernels as (active hash, proven, the hash before).
fn placed(vault: &OneVault<Ram>) -> (Option<[u8; 32]>, bool, Option<[u8; 32]>) {
    let k = vault.kernels().cloned().unwrap_or_default();
    (k.active.map(|a| a.hash), k.proven, k.before.map(|b| b.hash))
}

/// Each half's blocks written since the flash are the other half's, block for block: the engine's mirror.
fn halves_alike(ram: &Ram) {
    let (half, one) = (half_blocks(ram.partition_blocks), half_first(ram.partition_blocks, Half::One));
    let blocks: Vec<u64> = ram.written.lock().unwrap().keys().copied().collect();
    for block in blocks {
        // The block's number within its half: half 0's blocks come first, half 1's from `one`.
        let p = if block < one { block } else { block - one };
        assert!(p < half, "block A#{block} is in neither half");
        assert!(ram.block(p) == ram.block(one + p), "block A#{p} differs between the halves");
    }
}

// ----------------------------------------------------------------------------------------------------------------------------------------- the tests

/// A kernel of the Pro's size installed into a vault of the Pro's shape that holds a proven one: the seed starts the new kernel and marks it tried; a second start with no proof made starts the one before; a proof made by the new kernel keeps it.
#[test]
fn the_seed_starts_an_installed_kernel_once_and_then_the_one_before() {
    let key = keypair(7);
    let (old, new) = (kernel(1, 6_622_456, &key), kernel(2, 6_700_001, &key));
    let mut ram = flashed(&Spec { proven: true, ..Spec::of(PRO, old.clone(), 1_000) });
    assert_eq!(seed_boots(&mut ram, &key), Ok((Which::Active, old.hash(), false)));

    let mut vault = opened(&ram);
    assert_eq!(kernels_words(&vault), format!("active kernel {} of A#6622456 bytes, proven, no tried mark; no kernel before", prefix(&old.hash())));
    let (plow, generation, root) = (vault.engine_stats().plow, vault.generation().unwrap(), vault.root().unwrap().r#gen);
    let bound = reach(&vault, new.image.len() as u64);
    assert_eq!(installs(&mut vault, &ram, &new, &key, 3_000).unwrap(), Installed { hash: new.hash(), size: 6_700_001, was: Was::New });
    let moved = vault.engine_stats().plow - plow;
    println!("a kernel of A#6700001 bytes installed beside one of A#6622456: the plow moved A#{moved} blocks (the bound said at most A#{bound}), A#{} blocks written in all to the two halves, spine entry A#{generation} to A#{}, root entry A#{root} to A#{}", ram.writes(), vault.generation().unwrap(), vault.root().unwrap().r#gen);
    assert!(moved <= bound, "the plow moved A#{moved} blocks, past the bound A#{bound}");
    assert_eq!(placed(&vault), (Some(new.hash()), false, Some(old.hash())));
    assert_eq!(kernels_words(&vault), format!("active kernel {} of A#6700001 bytes, unproven, no tried mark; the kernel before {} of A#6622456 bytes", prefix(&new.hash()), prefix(&old.hash())));
    assert!(!vault.degraded());
    drop(vault);
    halves_alike(&ram);
    assert!(ram.lines.lock().unwrap().is_empty(), "{:?}", ram.lines.lock().unwrap());

    // The next start: the new kernel, whole, marked tried before it runs.
    assert_eq!(seed_boots(&mut ram, &key), Ok((Which::Active, new.hash(), true)));
    // Had it proven itself (the kernel's own proof, by the engine that holds the vault), every later start is its own and writes no mark.
    {
        let mut proven = ram.copy();
        let mut vault = opened(&proven);
        assert!(kernels_words(&vault).contains("unproven, and the root entry's mark says a boot has tried it"), "{}", kernels_words(&vault));
        assert_eq!(prove(&mut vault, &new.hash(), 4_000).unwrap(), Standing::Active { proven: false });
        drop(vault);
        assert_eq!(seed_boots(&mut proven, &key), Ok((Which::Active, new.hash(), false)));
        assert_eq!(seed_boots(&mut proven, &key), Ok((Which::Active, new.hash(), false)));
    }
    // It never did: the second start is the kernel before, whole, and so is every start after.
    assert_eq!(seed_boots(&mut ram, &key), Ok((Which::Before, old.hash(), false)));
    assert_eq!(seed_boots(&mut ram, &key), Ok((Which::Before, old.hash(), false)));
}

/// The power cut after every block an install sends to the flash, onto a proven active kernel with one before it and onto an unproven one: the seed starts the old kernel or the new one, whole, never neither; once a cut leaves the new one it is the new one at every later cut; and the install then runs to its end.
#[test]
fn a_power_cut_at_any_block_of_an_install_leaves_the_old_kernel_or_the_new() {
    let key = keypair(7);
    let (first, second, new) = (kernel(1, 90_000, &key), kernel(2, 120_000, &key), kernel(3, 150_000, &key));
    for unproven in [false, true] {
        // Proven: `first` is the one before and `second` the proven active. Unproven: `second` is active and has never proven itself.
        let base = flashed(&Spec { before: Some(first.clone()), proven: !unproven, ..Spec::of(PRO, second.clone(), 1_000) });
        // What the seed starts with no install at all: the active kernel, marked first where it is unproven.
        let old = Ok((Which::Active, second.hash(), unproven));
        assert_eq!(seed_boots(&mut base.copy(), &key), old);
        let (mut cut, mut landed) = (0u64, None);
        loop {
            let mut ram = base.copy();
            ram.cut_after(cut);
            let done = installs(&mut opened(&ram), &ram, &new, &key, 3_000);
            let finished = done.is_ok();
            ram.power_back();

            // The next start, on a copy: what the seed makes of the vault exactly as the cut left it.
            let started = seed_boots(&mut ram.copy(), &key);
            let is_new = started == Ok((Which::Active, new.hash(), true));
            assert!(is_new || started == old, "cut after A#{cut} blocks (unproven active: {unproven}): the seed started {started:?}");
            if is_new && landed.is_none() {
                landed = Some(cut);
            }
            assert!(is_new || landed.is_none(), "cut after A#{cut} blocks: the old kernel again after the new one had landed at A#{landed:?}");
            assert!(!finished || is_new, "the install said done and the seed started {started:?}");

            // The engine opens what the cut left, and the same install runs to its end: the new kernel active, the proven one kept before it.
            let mut vault = open(&ram, PRO, 4_000, Box::new(NullSink)).unwrap_or_else(|e| panic!("cut after A#{cut} blocks: the engine did not open: {e}"));
            let again = installs(&mut vault, &ram, &new, &key, 4_000).unwrap_or_else(|e| panic!("cut after A#{cut} blocks: installed again: {e}"));
            assert_eq!(again.was, if is_new { Was::Active } else { Was::New }, "cut after A#{cut} blocks");
            assert_eq!(placed(&vault), (Some(new.hash()), false, Some(if unproven { first.hash() } else { second.hash() })), "cut after A#{cut} blocks");
            drop(vault);
            assert_eq!(seed_boots(&mut ram, &key), Ok((Which::Active, new.hash(), true)), "cut after A#{cut} blocks, installed again");
            assert_eq!(seed_boots(&mut ram, &key).map(|s| s.0), Ok(Which::Before), "cut after A#{cut} blocks, installed again, never proven");
            if finished {
                break;
            }
            cut += 1;
        }
        let landed = landed.unwrap();
        assert!(landed > 1 << 6 && landed < cut, "the new kernel landed at A#{landed} of A#{cut} blocks");
        println!("unproven active {unproven}: the power was cut after each of A#{cut} blocks; the seed started the old kernel up to A#{landed} and the new one from there");
    }
}

/// A signature that is not the signer's over this kernel, as the seed checks it, writes no block: a flipped bit, another kernel's signature, and a signature over the bare hash with no label.
#[test]
fn a_wrong_signature_writes_no_block() {
    let key = keypair(7);
    let (old, new, other) = (kernel(1, 90_000, &key), kernel(2, 120_000, &key), kernel(3, 120_000, &key));
    let ram = flashed(&Spec { proven: true, ..Spec::of(PRO, old.clone(), 1_000) });
    let mut vault = opened(&ram);
    let before = placed(&vault);
    let mut flipped = new.signature;
    flipped[17] ^= 1;
    let bare: [u8; 64] = key.sk.sign(new.hash(), None).as_ref().try_into().unwrap();
    for signature in [flipped, other.signature, bare, [0; 64]] {
        let refused = install(&mut vault, PRO, &new.image, &signature, &public(&key), 3_000).unwrap_err();
        assert!(matches!(refused, Refused::Signature), "{refused}");
        assert!(refused.to_string().ends_with("nothing written"), "{refused}");
    }
    // The right signature under a public key that is not a key at all.
    assert!(matches!(install(&mut vault, PRO, &new.image, &new.signature, &[0xFF; 32], 3_000), Err(Refused::Signature)));
    // And a kernel of no bytes.
    assert!(matches!(install(&mut vault, PRO, &[], &new.signature, &public(&key), 3_000), Err(Refused::Empty)));
    assert_eq!((ram.writes(), placed(&vault)), (0, before));
    drop(vault);
    assert_eq!(seed_boots(&mut ram.copy(), &key), Ok((Which::Active, old.hash(), false)));
}

/// THE SIGNER RULE as built: a kernel well signed by a key that signed no proven kernel of this vault writes no block; a vault whose only kernel has not proven itself takes no install, from its own signer either, until that kernel is proven.
#[test]
fn an_unknown_signer_writes_no_block() {
    let (key, stranger) = (keypair(7), keypair(8));
    let (old, new, theirs) = (kernel(1, 90_000, &key), kernel(2, 120_000, &key), kernel(2, 120_000, &stranger));
    assert!(theirs.signed_by(&public(&stranger)) && !theirs.signed_by(&public(&key)));

    // A proven kernel signed by `key`: the stranger's kernel is refused, the key's own is taken.
    let ram = flashed(&Spec { proven: true, ..Spec::of(PRO, old.clone(), 1_000) });
    let mut vault = opened(&ram);
    assert!(signer_known(vault.kernels().unwrap(), &public(&key)) && !signer_known(vault.kernels().unwrap(), &public(&stranger)));
    let refused = installs(&mut vault, &ram, &theirs, &stranger, 3_000).unwrap_err();
    assert!(matches!(refused, Refused::Signer), "{refused}");
    assert_eq!((ram.writes(), placed(&vault)), (0, (Some(old.hash()), true, None)));
    assert_eq!(installs(&mut vault, &ram, &new, &key, 3_000).unwrap().was, Was::New);
    // The new kernel is unproven: the signer is still known by the proven one before it.
    assert!(signer_known(vault.kernels().unwrap(), &public(&key)));
    drop(vault);

    // The only kernel there is, never proven: no signer is known, its own included.
    let ram = flashed(&Spec::of(PRO, old.clone(), 1_000));
    let mut vault = opened(&ram);
    assert!(matches!(installs(&mut vault, &ram, &new, &key, 3_000), Err(Refused::Signer)));
    assert_eq!((ram.writes(), placed(&vault)), (0, (Some(old.hash()), false, None)));
    // Proven (by itself, once it has run), its signer is the one to take the next kernel from.
    assert_eq!(prove(&mut vault, &old.hash(), 3_500).unwrap(), Standing::Active { proven: false });
    assert_eq!(installs(&mut vault, &ram, &new, &key, 4_000).unwrap().was, Was::New);
    assert_eq!(placed(&vault), (Some(new.hash()), false, Some(old.hash())));
}

/// An install onto an active kernel that never proved itself: the proven kernel before it is kept, the unproven one is removed from the vault, and the seed starts the new one once and then the proven one.
#[test]
fn an_install_onto_an_unproven_kernel_keeps_the_proven_one_before() {
    let key = keypair(7);
    let (proven, unproven, new) = (kernel(1, 90_000, &key), kernel(2, 120_000, &key), kernel(3, 150_000, &key));
    let mut ram = flashed(&Spec { before: Some(proven.clone()), ..Spec::of(PRO, unproven.clone(), 1_000) });
    // The unproven kernel is tried once and passed over: the state a kernel update most likely meets after a bad one.
    assert_eq!(seed_boots(&mut ram, &key), Ok((Which::Active, unproven.hash(), true)));
    assert_eq!(seed_boots(&mut ram, &key), Ok((Which::Before, proven.hash(), false)));

    let mut vault = opened(&ram);
    assert!(vault.get(&kernel_key(&unproven.hash())).unwrap().is_some());
    assert_eq!(installs(&mut vault, &ram, &new, &key, 3_000).unwrap().was, Was::New);
    assert_eq!(placed(&vault), (Some(new.hash()), false, Some(proven.hash())));
    assert!(vault.get(&kernel_key(&unproven.hash())).unwrap().is_none(), "the kernel that never proved itself is still in the vault");
    assert_eq!(vault.get(&kernel_key(&proven.hash())).unwrap().as_deref(), Some(&proven.image[..]));
    // The mark still names the kernel that is gone: it says nothing of the new one.
    assert!(kernels_words(&vault).contains(&format!("the root entry's mark names another kernel ({})", prefix(&unproven.hash()))), "{}", kernels_words(&vault));
    drop(vault);
    halves_alike(&ram);
    assert_eq!(seed_boots(&mut ram, &key), Ok((Which::Active, new.hash(), true)));
    assert_eq!(seed_boots(&mut ram, &key), Ok((Which::Before, proven.hash(), false)));
}

/// The same kernel installed twice, and the kernel before installed again.
/// - Twice with nothing between: the second writes no block.
/// - Again after a start tried it and it never proved itself: one root entry drops the mark, and the seed tries it once more.
/// - The kernel before: the two are swapped back, the one that never proved itself removed.
#[test]
fn the_same_kernel_installed_twice() {
    let key = keypair(7);
    let (old, new) = (kernel(1, 90_000, &key), kernel(2, 120_000, &key));
    let mut ram = flashed(&Spec { proven: true, ..Spec::of(PRO, old.clone(), 1_000) });
    let mut vault = opened(&ram);
    assert_eq!(installs(&mut vault, &ram, &new, &key, 3_000).unwrap().was, Was::New);
    let (writes, generation, root) = (ram.writes(), vault.generation(), vault.root().unwrap().r#gen);
    assert_eq!(installs(&mut vault, &ram, &new, &key, 3_001).unwrap(), Installed { hash: new.hash(), size: 120_000, was: Was::Active });
    assert_eq!((ram.writes(), vault.generation(), vault.root().unwrap().r#gen), (writes, generation, root), "the same kernel installed twice wrote to the vault");
    drop(vault);

    // Tried, never proven, passed over.
    assert_eq!(seed_boots(&mut ram, &key), Ok((Which::Active, new.hash(), true)));
    assert_eq!(seed_boots(&mut ram, &key), Ok((Which::Before, old.hash(), false)));
    let mut vault = opened(&ram);
    let (writes, generation, root) = (ram.writes(), vault.generation(), vault.root().unwrap().r#gen);
    assert_eq!(installs(&mut vault, &ram, &new, &key, 4_000).unwrap().was, Was::Active);
    // One root entry and no spine entry: the mark is gone and the kernels are as they were.
    assert_eq!((vault.generation(), vault.root().unwrap().r#gen, vault.root().unwrap().tried), (generation, root + 1, None));
    assert!(ram.writes() > writes);
    assert_eq!(placed(&vault), (Some(new.hash()), false, Some(old.hash())));
    drop(vault);
    assert_eq!(seed_boots(&mut ram, &key), Ok((Which::Active, new.hash(), true)));
    assert_eq!(seed_boots(&mut ram, &key), Ok((Which::Before, old.hash(), false)));

    // The kernel before, installed: active and proven again, and the one that never proved itself is gone.
    let mut vault = opened(&ram);
    assert_eq!(installs(&mut vault, &ram, &old, &key, 5_000).unwrap().was, Was::Before);
    assert_eq!(placed(&vault), (Some(old.hash()), true, None));
    assert!(vault.get(&kernel_key(&new.hash())).unwrap().is_none());
    drop(vault);
    halves_alike(&ram);
    assert_eq!(seed_boots(&mut ram, &key), Ok((Which::Active, old.hash(), false)));
}

/// The room refusal, on a partition whose second half meets the old text log a few thousand blocks into its tract (the Pro's own half 0 meets it 2^18 blocks in, which is 1 GiB of writes away from a fresh vault).
/// - A kernel whose reach passes the region is refused in words with no block written; every value reads whole on the same engine and the seed starts the kernel.
/// - A small kernel still fits and is installed.
/// - Without the check, the engine's own store of a kernel that does not fit meets the guard in the middle of its work. Here the region is on half 1, so the guard's refusal is the second copy's and the engine drops that half and goes on with one copy; on half 0 (the Pro's case) the same refusal fails the write (tests/store.rs `the_stores_writes_end_at_the_old_text_log`). Either is what the check keeps an install out of.
#[test]
fn an_install_with_no_room_is_refused_whole() {
    let key = keypair(7);
    let (old, small, large) = (kernel(1, 90_000, &key), kernel(2, 100_000, &key), kernel(3, 2_400_000, &key));
    // Half 1 begins 5 x 2^10 blocks below the old text log.
    let wall = OLD_LAYOUT.iter().find(|r| r.written_today).unwrap();
    assert_eq!((wall.name, wall.first), ("the old text log", 1 << 18));
    let partition = 2 * (wall.first - (5 << 10));
    let mut ram = flashed(&Spec { proven: true, ..Spec::of(partition, old.clone(), 1_000) });
    assert_eq!(half_first(partition, Half::One) + (5 << 10), wall.first);
    assert!(ram.under.runs().iter().all(|(first, bytes)| live_region(*first, (bytes.len() >> 12) as u64).is_none()), "the made vault already lies in a live region");

    let mut vault = opened(&ram);
    let (key_a, key_b, value) = ([0xA1; 32], [0xB2; 32], vec![0x5A; 30_000]);
    vault.put(&key_a, &value, 2_000).unwrap();
    vault.put(&key_b, b"a small value", 2_001).unwrap();
    let (writes, generation, before) = (ram.writes(), vault.generation(), placed(&vault));

    // The large kernel: its furrows alone (about 600 blocks) would fit below the region, and the install's reach (the bound, four times that and the residences) does not; refused, whole.
    let refused = installs(&mut vault, &ram, &large, &key, 3_000).unwrap_err();
    let words = refused.to_string();
    assert!(matches!(refused, Refused::Room(_)) && words.starts_with("no room: the install's reach") && words.contains("of half 1") && words.contains("meets the old text log") && words.ends_with("nothing written"), "{words}");
    assert_eq!((ram.writes(), vault.generation(), placed(&vault)), (writes, generation, before));
    assert!(room(&vault, partition, large.image.len() as u64).is_err() && room(&vault, partition, small.image.len() as u64).is_ok());
    // Every read whole, on the same engine: nothing was begun.
    assert_eq!(vault.get(&key_a).unwrap(), Some(value.clone()));
    assert_eq!(vault.get(&key_b).unwrap().as_deref(), Some(&b"a small value"[..]));
    assert_eq!(vault.get(&kernel_key(&old.hash())).unwrap().as_deref(), Some(&old.image[..]));
    vault.put(&key_b, b"and a write after it", 3_001).unwrap();
    assert_eq!(seed_boots(&mut ram.copy(), &key), Ok((Which::Active, old.hash(), false)));

    // The small kernel: room, installed, and its writes stay clear of the region.
    let (plow, bound) = (vault.engine_stats().plow, reach(&vault, small.image.len() as u64));
    assert_eq!(installs(&mut vault, &ram, &small, &key, 3_002).unwrap().was, Was::New);
    assert!(vault.engine_stats().plow - plow <= bound);
    assert_eq!(vault.get(&key_a).unwrap(), Some(value.clone()));
    drop(vault);
    assert!(ram.written.lock().unwrap().keys().all(|&b| live_region(b, 1).is_none()), "a block of a live older region was written");
    assert!(ram.lines.lock().unwrap().is_empty(), "{:?}", ram.lines.lock().unwrap());
    halves_alike(&ram);
    assert_eq!(seed_boots(&mut ram, &key), Ok((Which::Active, small.hash(), true)));

    // Without the check: a kernel that truly does not fit below the region (24 MB against under 20 MB), stored by the engine directly. The guard refuses in the middle and says so, no block of the region is written, and the vault is left on one half.
    let unfit = kernel(4, 24_000_000, &key);
    let mut vault = opened(&ram);
    assert!(matches!(installs(&mut vault, &ram, &unfit, &key, 4_000), Err(Refused::Room(_))));
    let writes = ram.writes();
    assert!(!vault.degraded());
    let stored = vault.store_kernel(&unfit.image, 4_001);
    println!("the engine's own store of a kernel that does not fit below the region on half 1: {:?}; degraded: {}", stored.as_ref().map(|_| "stored").map_err(|e| e.to_string()), vault.degraded());
    assert!(vault.degraded(), "the guard refused half 1's write and the vault still has both halves");
    assert!(ram.writes() > writes, "the engine's own store wrote nothing before the guard refused it");
    assert!(ram.lines.lock().unwrap().iter().all(|l| l.contains("REFUSED") && l.contains("the old text log")) && !ram.lines.lock().unwrap().is_empty());
    assert!(ram.written.lock().unwrap().keys().all(|&b| live_region(b, 1).is_none()));
    drop(vault);
    // The seed is not disturbed by it either way: the kernels a spine entry places are untouched.
    assert_eq!(seed_boots(&mut ram, &key), Ok((Which::Before, old.hash(), false)));
}
