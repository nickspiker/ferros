//! The seed core against vaults the engine wrote: it finds and verifies the kernel a boot should start, and says why when it cannot.

mod common;

use common::*;
use ferros_seedcore::{Event, Fail, Halt, Mark, Trust, Which, FURROW_CAPACITY};
use manifestus::{BlockDev, KernelPlace, Kernels, Migration, SpineEntry, Vault};
use vsf::types::VsfType;

const R_LOG2: u8 = 4;

/// The blocks of each half one kernel's furrows lie in, in order.
fn furrow_blocks(geometry: (u8, u8), place: &KernelPlace) -> Vec<u64> {
    let base = engine_geometry(geometry).pages();
    place.runs.iter().flat_map(|&(s, c)| (0..c).map(move |j| base + s + j)).collect()
}

/// The block the newest root entry lies in.
fn root_block(v: &Vault<Ram, Ram>, geometry: (u8, u8)) -> u64 {
    v.root().unwrap().r#gen & (engine_geometry(geometry).pages() - 1)
}

/// The block the newest spine entry lies in.
fn head_block(v: &Vault<Ram, Ram>) -> u64 {
    let root = v.root().unwrap();
    root.at + (v.generation().unwrap() & ((1 << root.ring_log2) - 1))
}

/// Store a kernel, sign its hash with `key` and make it active.
fn install(v: &mut Vault<Ram, Ram>, key: &ed25519_compact::KeyPair, kernel: &[u8], now: i64) -> [u8; 32] {
    let hash = v.store_kernel(kernel, now).unwrap();
    v.activate_kernel(&hash, sign(key, &hash), now + 1).unwrap();
    hash
}

/// A vault holding a proven kernel k0 and, active and unproven, k1.
fn two_kernels(blocks: u64) -> (Vault<Ram, Ram>, Ram, Ram, ed25519_compact::KeyPair, Vec<u8>, Vec<u8>) {
    let kp = keypair(1);
    let (mut v, a, b) = vault(blocks, SMALLEST, R_LOG2, 2);
    let (k0, k1) = (kernel(0, 9 * 3900 + 777), kernel(1, 12 * 3900 + 5));
    install(&mut v, &kp, &k0, 2);
    v.prove_kernel(4).unwrap();
    install(&mut v, &kp, &k1, 5);
    (v, a, b, kp, k0, k1)
}

#[test]
fn the_constants_are_the_engines() {
    assert_eq!(FURROW_CAPACITY, manifestus::hamt::furrow_capacity() as u64);
    assert_eq!(ferros_seedcore::kernel_key(&[7; 32]), manifestus::kernel_key(&[7; 32]));
    assert_eq!(ferros_seedcore::BLOCK, manifestus::BLOCK);
    for (e, b) in [(0, 1), (2, 2), (5, 3), (0, 32), (32, 0), (0, 0), (20, 13)] {
        assert_eq!(ferros_seedcore::Geometry::new(e, b).map(|g| g.pages()), manifestus::RootGeometry::new(e, b).ok().map(|g| g.pages()), "geometry {e} {b}");
    }
}

/// Kernels from the smallest the engine stores (two furrows) up, at sizes on and beside a whole number of furrows: each found, read and verified, by reads of half 0 alone.
#[test]
fn kernels_of_several_sizes_are_found_and_verified() {
    let kp = keypair(1);
    let cap = FURROW_CAPACITY as usize;
    for (n, bytes) in [cap + 1, 2 * cap, 2 * cap + 1, 7 * cap - 1, 40 * cap, 100 * cap + 333].into_iter().enumerate() {
        let (mut v, a, b) = vault(4096, SMALLEST, R_LOG2, 2);
        v.put(&key(0), b"x", 1).unwrap();
        let k = kernel(n as u8, bytes);
        let hash = install(&mut v, &kp, &k, 2);
        let ran = run(&a, &b, SMALLEST, &kp.pk, Mark::Untried);
        let start = ran.result.unwrap();
        assert_eq!((start.which, start.hash, start.size), (Which::Active, hash, bytes as u64), "{bytes} bytes");
        assert_eq!(ran.kernel, k, "{bytes} bytes");
        assert_eq!(start.spine_generation, v.generation().unwrap());
        assert_eq!(start.root_generation, v.root().unwrap().r#gen);
        assert_eq!(ran.reads[1], 0, "half 1 was read with half 0 whole");
        assert!(start.marked, "an unproven kernel started untried is marked");
    }
}

/// A vault with no kernel, a blank device, a vault of another geometry and a ring longer than the half: each its own typed halt.
#[test]
fn nothing_to_start_is_said_by_kind() {
    let kp = keypair(1);
    let (mut v, a, b) = vault(1024, SMALLEST, R_LOG2, 2);
    v.put(&key(0), b"x", 1).unwrap();
    assert_eq!(run(&a, &b, SMALLEST, &kp.pk, Mark::Untried).result, Err(Halt::NoKernel));
    // Stored is not placed.
    v.store_kernel(&kernel(0, 9000), 2).unwrap();
    assert_eq!(run(&a, &b, SMALLEST, &kp.pk, Mark::Untried).result, Err(Halt::NoKernel));
    let (blank_a, blank_b) = (Ram::new(64), Ram::new(64));
    assert_eq!(run(&blank_a, &blank_b, SMALLEST, &kp.pk, Mark::Untried).result, Err(Halt::NoRoot));
    // The seed built with another board's geometry finds no root entry of its own.
    assert_eq!(run(&a, &b, (2, 2), &kp.pk, Mark::Untried).result, Err(Halt::NoRoot));
    let (tiny_a, tiny_b) = (Ram::new(8), Ram::new(8));
    assert_eq!(run(&tiny_a, &tiny_b, (2, 2), &kp.pk, Mark::Untried).result, Err(Halt::RootRingPastHalf));
}

/// The reap moves the kernels' furrows and the spine moves from residence to residence: after every commit the seed reads both kernels from the newest entry, as the engine's own test of this reads them with its allocating reader.
#[test]
fn the_kernels_are_found_across_reap_moves_and_spine_migrations() {
    let kp = keypair(1);
    let (mut v, a, b) = vault(1024, SMALLEST, R_LOG2, 2);
    let (k0, k1) = (kernel(0, 40 * 3900 + 777), kernel(1, 50 * 3900 + 777));
    install(&mut v, &kp, &k0, 1);
    v.prove_kernel(3).unwrap();
    install(&mut v, &kp, &k1, 4);
    let first = v.kernels().unwrap().clone();
    let (mut moved, mut spine_moves, mut most_runs) = (false, 0, 0);
    for i in 0..1500u64 {
        v.put(&key(i % 23), &vec![i as u8; 5000], 10 + i as i64).unwrap();
        spine_moves += matches!(v.migration(), Migration::Moved { .. }) as u32;
        let now = v.kernels().unwrap();
        moved |= now.active.as_ref().unwrap().runs != first.active.as_ref().unwrap().runs && now.before.as_ref().unwrap().runs != first.before.as_ref().unwrap().runs;
        most_runs = most_runs.max(now.active.as_ref().unwrap().runs.len()).max(now.before.as_ref().unwrap().runs.len());
        if i % 16 == 0 || i > 1480 {
            let untried = run(&a, &b, SMALLEST, &kp.pk, Mark::Untried);
            assert_eq!((untried.result.unwrap().which, &untried.kernel), (Which::Active, &k1), "after put {i}");
            assert_eq!(untried.result.unwrap().spine_generation, v.generation().unwrap(), "after put {i}");
            let tried = run(&a, &b, SMALLEST, &kp.pk, Mark::Tried);
            assert_eq!((tried.result.unwrap().which, &tried.kernel), (Which::Before, &k0), "after put {i}");
            assert_eq!(untried.reads[1] + tried.reads[1], 0, "after put {i}: half 1 read with half 0 whole");
        }
    }
    assert!(moved, "the reap never moved both kernels: the test did not test");
    assert!(spine_moves >= 3, "{spine_moves} moves of the spine");
    assert!(most_runs >= 2, "no kernel was ever in more than one run: the test did not test fragments");
}

/// A larger root ring (four erase blocks of four pages): the seed finds the newest root entry at every commit while the ring fills, laps and is erased block by block ahead of its head.
#[test]
fn a_larger_root_ring_is_searched_thru_its_laps() {
    let kp = keypair(1);
    let geometry = (2, 2);
    let (mut v, a, b) = vault(4096, geometry, R_LOG2, 1);
    let k = kernel(5, 30000);
    install(&mut v, &kp, &k, 2);
    let mut root_generations = std::collections::BTreeSet::new();
    for i in 0..(1u64 << 9) {
        v.put(&key(i % 5), &i.to_le_bytes(), 10 + i as i64).unwrap();
        let ran = run(&a, &b, geometry, &kp.pk, Mark::Untried);
        let start = ran.result.unwrap();
        assert_eq!(ran.kernel, k, "after put {i}");
        assert_eq!((start.root_generation, start.spine_generation), (v.root().unwrap().r#gen, v.generation().unwrap()), "after put {i}");
        root_generations.insert(start.root_generation);
    }
    assert!(root_generations.len() as u64 > 16, "the root ring of 16 pages never lapped: {} root entries", root_generations.len());
}

/// One bit turned over in each structure on half 0: the same block of half 1 serves, and only that block is read from it.
#[test]
fn a_bad_block_on_half_0_is_served_by_half_1() {
    let (v, a, b, kp, _k0, k1) = two_kernels(4096);
    let active = v.kernels().unwrap().active.clone().unwrap();
    let furrows = furrow_blocks(SMALLEST, &active);
    let cases = [("the root entry", root_block(&v, SMALLEST)), ("the spine entry", head_block(&v)), ("furrow 0", furrows[0]), ("a furrow in the middle", furrows[5]), ("the last furrow", *furrows.last().unwrap())];
    for (what, block) in cases {
        for byte in [9, 41, 300, 4095] {
            let (fa, fb) = (a.fork(), b.fork());
            fa.flip(block, byte);
            let ran = run(&fa, &fb, SMALLEST, &kp.pk, Mark::Untried);
            assert_eq!((ran.result.unwrap().which, &ran.kernel), (Which::Active, &k1), "{what}, byte {byte}");
            let served = ran.seen.second_half();
            assert!(!served.is_empty() && served.iter().all(|&s| s == block), "{what}, byte {byte}: half 1 served {served:?}");
        }
        // The same block unreadable (the device's own error) rather than damaged.
        let mut halves = Halves::of(&a.fork(), &b.fork());
        halves.unreadable.push(block);
        let ran = run_with(&mut halves, SMALLEST, Trust::Pinned(&kp.pk));
        assert_eq!(ran.kernel, k1, "{what} unreadable");
        assert!(ran.seen.second_half().contains(&block), "{what} unreadable");
    }
}

/// A furrow of the active kernel bad on both halves: the kernel before is started (the policy `after_failure`), and with no kernel before the seed halts and says which furrow.
#[test]
fn a_kernel_bad_on_both_halves_falls_to_the_one_before_or_halts() {
    let (v, a, b, kp, k0, _k1) = two_kernels(4096);
    let active = v.kernels().unwrap().active.clone().unwrap();
    let block = furrow_blocks(SMALLEST, &active)[3];
    a.flip(block, 2000);
    b.flip(block, 2001);
    let ran = run(&a, &b, SMALLEST, &kp.pk, Mark::Untried);
    assert_eq!((ran.result.unwrap().which, &ran.kernel), (Which::Before, &k0));
    assert!(ran.seen.0.contains(&Event::Failed(Which::Active, Fail::Furrow(3))) && ran.seen.0.contains(&Event::BothHalvesFailed(block)));
    assert!(ran.writes.is_empty() && !ran.result.unwrap().marked, "a kernel that was not started is not marked tried");
    // The kernel before bad on both halves as well: nothing to start.
    let before = v.kernels().unwrap().before.clone().unwrap();
    let block = furrow_blocks(SMALLEST, &before)[0];
    a.flip(block, 100);
    b.flip(block, 100);
    assert_eq!(run(&a, &b, SMALLEST, &kp.pk, Mark::Untried).result, Err(Halt::Kernel(Which::Before, Fail::Furrow(0))));
    // And the kernel before, chosen first because the active one was tried, is not answered with the tried one.
    assert_eq!(run(&a, &b, SMALLEST, &kp.pk, Mark::Tried).result, Err(Halt::Kernel(Which::Before, Fail::Furrow(0))));

    // A lone kernel: the halt names it.
    let (mut v, a, b) = vault(1024, SMALLEST, R_LOG2, 2);
    install(&mut v, &kp, &kernel(3, 20000), 2);
    let block = furrow_blocks(SMALLEST, &v.kernels().unwrap().active.clone().unwrap())[1];
    a.flip(block, 77);
    b.flip(block, 77);
    assert_eq!(run(&a, &b, SMALLEST, &kp.pk, Mark::Untried).result, Err(Halt::Kernel(Which::Active, Fail::Furrow(1))));
}

/// The newest spine entry bad on both halves: the entry before it is the newest valid one, and the kernels it places are read.
#[test]
fn a_spine_entry_bad_on_both_halves_leaves_the_entry_before_it() {
    let (v, a, b, kp, k0, _k1) = two_kernels(4096);
    let block = head_block(&v);
    a.flip(block, 500);
    b.flip(block, 500);
    let ran = run(&a, &b, SMALLEST, &kp.pk, Mark::Untried);
    // The activation was the last commit, so the entry before it places k0 alone, proven: the state before the activation.
    let start = ran.result.unwrap();
    assert_eq!(start.spine_generation, v.generation().unwrap() - 1);
    assert_eq!((start.which, &ran.kernel), (Which::Active, &k0));
    assert!(!start.marked, "k0 stands proven in that entry");
}

/// The newest root entry torn (an append cut short): on half 0 alone half 1 serves; torn on both, and a torn page ahead of the newest, leave the entry before, as after any cut append.
#[test]
fn a_torn_root_entry_leaves_the_root_before_it() {
    let kp = keypair(1);
    let (mut v, a, b) = vault(4096, SMALLEST, R_LOG2, 1);
    let k = kernel(5, 30000);
    install(&mut v, &kp, &k, 2);
    // Up to the spine's first move: root entry 1 is written and the spine's entries go on at the new residence.
    let mut i = 0u64;
    while !matches!(v.migration(), Migration::Moved { .. }) {
        v.put(&key(i % 5), &i.to_le_bytes(), 10 + i as i64).unwrap();
        i += 1;
    }
    let root = v.root().unwrap().clone();
    assert!(root.r#gen >= 1 && root.at != root.was);
    let block = root_block(&v, SMALLEST);
    let mut torn = a.peek(block);
    torn[1 << 11..(1 << 11) + (1 << 6)].fill(0xFF);
    // Torn on half 0: half 1's copy serves.
    let (fa, fb) = (a.fork(), b.fork());
    fa.poke(block, &torn);
    let ran = run(&fa, &fb, SMALLEST, &kp.pk, Mark::Untried);
    assert_eq!((ran.result.unwrap().root_generation, &ran.kernel), (root.r#gen, &k));
    // Twice: found by the search, and read again as the entry the try-once mark is made from (the kernel is unproven and untried).
    assert_eq!(ran.seen.second_half(), vec![block, block]);
    // Torn on both: the root entry before it names the residence the spine left, whose newest entry is the last one written there.
    fb.poke(block, &torn);
    let ran = run(&fa, &fb, SMALLEST, &kp.pk, Mark::Untried);
    let start = ran.result.unwrap();
    assert_eq!((start.root_generation, &ran.kernel), (root.r#gen - 1, &k));
    assert!(ran.seen.0.iter().any(|e| matches!(e, Event::SpineHead { residence, .. } if *residence == root.was)));
    assert_eq!(start.spine_generation, root.since - 1, "the last entry written at the residence before");
    // A torn page where the next root entry would go (the append cut before it was whole): the newest entry stands.
    let (fa, fb) = (a.fork(), b.fork());
    let next = (root.r#gen + 1) & (engine_geometry(SMALLEST).pages() - 1);
    fa.poke(next, &torn);
    let ran = run(&fa, &fb, SMALLEST, &kp.pk, Mark::Untried);
    assert_eq!((ran.result.unwrap().root_generation, &ran.kernel), (root.r#gen, &k));
    fb.poke(next, &torn);
    let ran = run(&fa, &fb, SMALLEST, &kp.pk, Mark::Untried);
    assert_eq!((ran.result.unwrap().root_generation, &ran.kernel), (root.r#gen, &k));
}

/// The root names a residence that holds no entry yet (the move recorded, the spine's first entry there not written): the seed reads the residence before it.
#[test]
fn an_empty_residence_falls_back_to_the_one_before() {
    let kp = keypair(1);
    let (mut v, a, b) = vault(4096, SMALLEST, R_LOG2, 1);
    let k = kernel(5, 30000);
    install(&mut v, &kp, &k, 2);
    let mut i = 0u64;
    while !matches!(v.migration(), Migration::Moved { .. }) {
        v.put(&key(i % 5), &i.to_le_bytes(), 10 + i as i64).unwrap();
        i += 1;
    }
    let root = v.root().unwrap().clone();
    // The new residence as it was between the root's append and the spine's first entry there: erased.
    for slot in 0..(1u64 << root.ring_log2) {
        a.poke(root.at + slot, &manifestus::ZERO_BLOCK);
        b.poke(root.at + slot, &manifestus::ZERO_BLOCK);
    }
    let ran = run(&a, &b, SMALLEST, &kp.pk, Mark::Untried);
    let start = ran.result.unwrap();
    assert_eq!(ran.kernel, k);
    assert!(ran.seen.0.contains(&Event::SpineHead { residence: root.was, was: true, generation: root.since - 1 }), "{:?}", ran.seen.0);
    assert_eq!(start.spine_generation, root.since - 1);
    // Neither residence holding an entry: no spine.
    for slot in 0..(1u64 << root.ring_log2) {
        a.poke(root.was + slot, &manifestus::ZERO_BLOCK);
        b.poke(root.was + slot, &manifestus::ZERO_BLOCK);
    }
    assert_eq!(run(&a, &b, SMALLEST, &kp.pk, Mark::Untried).result, Err(Halt::NoSpine));
}

/// A signature by another key, a signature of another kind, and no key built in.
#[test]
fn the_signature_is_held_to_the_pinned_key() {
    let (owner, other) = (keypair(1), keypair(2));
    let (mut v, a, b) = vault(4096, SMALLEST, R_LOG2, 2);
    let (k0, k1) = (kernel(0, 20000), kernel(1, 30000));
    install(&mut v, &owner, &k0, 2);
    v.prove_kernel(4).unwrap();
    // The active kernel signed by another key: refused before a furrow of it is read, and the kernel before starts.
    install(&mut v, &other, &k1, 5);
    let ran = run(&a, &b, SMALLEST, &owner.pk, Mark::Untried);
    assert_eq!((ran.result.unwrap().which, &ran.kernel), (Which::Before, &k0));
    assert!(ran.seen.0.contains(&Event::Failed(Which::Active, Fail::Signature)));
    // Read under the other key, the active one verifies and the one before would not.
    let ran = run(&a, &b, SMALLEST, &other.pk, Mark::Untried);
    assert_eq!((ran.result.unwrap().which, &ran.kernel), (Which::Active, &k1));
    assert_eq!(run(&a, &b, SMALLEST, &other.pk, Mark::Tried).result, Err(Halt::Kernel(Which::Before, Fail::Signature)));
    // A key that signed neither: nothing starts.
    assert_eq!(run(&a, &b, SMALLEST, &keypair(3).pk, Mark::Untried).result, Err(Halt::Kernel(Which::Before, Fail::Signature)));
    // A development seed with no key built in checks the hash alone.
    let ran = run_with(&mut Halves::of(&a.fork(), &b.fork()), SMALLEST, Trust::Unsigned);
    assert_eq!((ran.result.unwrap().which, &ran.kernel), (Which::Active, &k1));

    // A signature of a kind the seed does not check (the engine carries any of VSF's): refused by kind.
    let (mut v, a, b) = vault(1024, SMALLEST, R_LOG2, 2);
    let hash = v.store_kernel(&k0, 2).unwrap();
    v.activate_kernel(&hash, VsfType::gm(vec![9; 200]), 3).unwrap();
    assert_eq!(run(&a, &b, SMALLEST, &owner.pk, Mark::Untried).result, Err(Halt::Kernel(Which::Active, Fail::SignatureKind)));
    // An Ed25519 signature of the wrong length.
    let (mut v, a, b) = vault(1024, SMALLEST, R_LOG2, 2);
    let hash = v.store_kernel(&k0, 2).unwrap();
    v.activate_kernel(&hash, VsfType::ge(vec![9; 63]), 3).unwrap();
    assert_eq!(run(&a, &b, SMALLEST, &owner.pk, Mark::Untried).result, Err(Halt::Kernel(Which::Active, Fail::SignatureKind)));
}

/// A kernel's signature is over the label, a zero byte and the hash: the owner's signature over the bare hash, or over the seed's label, starts nothing.
#[test]
fn a_signature_without_the_kernels_label_is_no_signature() {
    use ferros_seedcore::{message, signed, KERNEL_LABEL, SEED_LABEL};
    let owner = keypair(1);
    let k0 = kernel(0, 20000);
    let hash = *blake3::hash(&k0).as_bytes();
    // The bytes signed, spelled out: this is the form, and a change to it fails here.
    let mut expected = b"ferros kernel zil\0".to_vec();
    expected.extend_from_slice(&hash);
    assert_eq!(message(KERNEL_LABEL, &hash).as_bytes(), &expected[..]);
    let mut expected = b"ferros seed zil\0".to_vec();
    expected.extend_from_slice(&hash);
    assert_eq!(message(SEED_LABEL, &hash).as_bytes(), &expected[..]);

    let bare = owner.sk.sign(hash, None);
    let as_seed = owner.sk.sign(message(SEED_LABEL, &hash).as_bytes(), None);
    let as_kernel = owner.sk.sign(message(KERNEL_LABEL, &hash).as_bytes(), None);
    assert!(signed(KERNEL_LABEL, &owner.pk, &hash, &*as_kernel));
    assert!(signed(SEED_LABEL, &owner.pk, &hash, &*as_seed));
    for (label, signature) in [(KERNEL_LABEL.as_slice(), &bare), (KERNEL_LABEL.as_slice(), &as_seed), (SEED_LABEL.as_slice(), &bare), (SEED_LABEL.as_slice(), &as_kernel)] {
        assert!(!signed(label, &owner.pk, &hash, &**signature));
    }

    // In a vault: the old unlabelled signature and a seed's signature are refused before a furrow is read.
    for signature in [bare, as_seed] {
        let (mut v, a, b) = vault(1024, SMALLEST, R_LOG2, 2);
        let stored = v.store_kernel(&k0, 2).unwrap();
        v.activate_kernel(&stored, VsfType::ge(signature.to_vec()), 3).unwrap();
        assert_eq!(run(&a, &b, SMALLEST, &owner.pk, Mark::Untried).result, Err(Halt::Kernel(Which::Active, Fail::Signature)));
    }
}

/// The newest spine entry as the engine decodes it, changed by `change`, sealed again by the engine's own encoder and put on both halves as the next generation.
fn forge(v: &Vault<Ram, Ram>, a: &Ram, b: &Ram, change: impl FnOnce(&mut SpineEntry)) -> manifestus::Block {
    let root = v.root().unwrap();
    let head = SpineEntry::decode(&a.peek(head_block(v))).unwrap();
    let mut next = SpineEntry { r#gen: head.r#gen + 1, prev_hash: head.body_hash(), ..head };
    change(&mut next);
    let block = next.encode();
    let slot = next.r#gen & ((1 << root.ring_log2) - 1);
    a.poke(root.at + slot, &block);
    b.poke(root.at + slot, &block);
    block
}

fn active(e: &mut SpineEntry) -> &mut KernelPlace {
    e.kernels.active.as_mut().unwrap()
}

/// Sealed entries no engine wrote (anyone who can write the medium can seal a block): runs past the tract, runs past the half inside a tract said to be longer, a size the furrows do not carry.
#[test]
fn a_forged_entry_reads_nothing_outside_the_half_and_starts_nothing_unverified() {
    let kp = keypair(1);
    let fresh = || {
        let (mut v, a, b) = vault(1024, SMALLEST, R_LOG2, 2);
        let k = kernel(3, 6 * 3900);
        install(&mut v, &kp, &k, 2);
        (v, a, b, k)
    };
    // Runs past the tract: the engine's decoder refuses the entry and so does the seed, so the entry before it is still the newest.
    let (v, a, b, k) = fresh();
    let tract = v.tract_blocks();
    let block = forge(&v, &a, &b, |e| active(e).runs = vec![(tract - 3, 6)]);
    assert!(SpineEntry::decode(&block).is_err() && ferros_seedcore::spine(&block).is_none());
    let ran = run(&a, &b, SMALLEST, &kp.pk, Mark::Untried);
    assert_eq!((ran.result.unwrap().spine_generation, &ran.kernel), (v.generation().unwrap(), &k));
    // A run that wraps past the end of numbers.
    let block = forge(&v, &a, &b, |e| active(e).runs = vec![(u64::MAX - 2, 6)]);
    assert!(SpineEntry::decode(&block).is_err() && ferros_seedcore::spine(&block).is_none());
    assert_eq!(run(&a, &b, SMALLEST, &kp.pk, Mark::Untried).kernel, k);

    // A tract said to be far longer than the half, and runs inside it past the half: the engine's decoder takes the entry (it does not know the device), the seed takes it as the newest and refuses the kernel without a read past the half (`Halves::read` asserts every block number).
    let (v, a, b, _k) = fresh();
    let half = a.block_count();
    for runs in [vec![(half - 2, 6)], vec![(half - 4, 6)], vec![(1 << 40, 6)], vec![(half * 2, 3), (half - 1, 3)]] {
        let block = forge(&v, &a, &b, |e| {
            e.tract_blocks = 1 << 50;
            active(e).runs = runs.clone();
        });
        assert!(SpineEntry::decode(&block).is_ok() && ferros_seedcore::spine(&block).is_some());
        assert_eq!(run(&a, &b, SMALLEST, &kp.pk, Mark::Untried).result, Err(Halt::Kernel(Which::Active, Fail::RunPastHalf)), "runs {runs:?}");
    }

    // A size the furrows do not carry: one byte less (the last furrow's payload runs past it), one more and a furrow's worth more with the right count of furrows named twice (the payloads fall short or the index is wrong).
    for (delta, fail) in [(-1i64, Fail::Size), (1, Fail::Size)] {
        let (v, a, b, _k) = fresh();
        let block = forge(&v, &a, &b, |e| active(e).size = (active(e).size as i64 + delta) as u64);
        assert!(SpineEntry::decode(&block).is_ok(), "the engine's decoder takes a size one byte out: its furrow count is the same");
        assert_eq!(run(&a, &b, SMALLEST, &kp.pk, Mark::Untried).result, Err(Halt::Kernel(Which::Active, fail)), "size {delta:+}");
    }
    let (v, a, b, _k) = fresh();
    forge(&v, &a, &b, |e| {
        let first = active(e).runs[0];
        active(e).size += FURROW_CAPACITY;
        active(e).runs.push((first.0, 1));
    });
    assert_eq!(run(&a, &b, SMALLEST, &kp.pk, Mark::Untried).result, Err(Halt::Kernel(Which::Active, Fail::Furrow(6))), "furrow 0 read again as furrow 6 fails its index");

    // A kernel longer than the destination the board gives it.
    let (v, a, b, _k) = fresh();
    let mut scratch = Box::new(ferros_seedcore::Scratch::new());
    let mut small = vec![0u8; 6 * 3900 - 1];
    let got = ferros_seedcore::boot(&mut Halves::of(&a, &b), seed_geometry(SMALLEST), Trust::Pinned(&kp.pk), &mut scratch, &mut small, &mut ferros_seedcore::Unwatched);
    assert_eq!(got, Err(Halt::Kernel(Which::Active, Fail::Destination)));
    drop(v);
}

/// A furrow whose payload was changed and whose seal was written again: every furrow passes, the size holds, and the hash of the whole does not.
#[test]
fn a_resealed_furrow_fails_the_kernels_hash() {
    let (v, a, b, kp, k0, _k1) = two_kernels(4096);
    let active = v.kernels().unwrap().active.clone().unwrap();
    let block = furrow_blocks(SMALLEST, &active)[2];
    let mut forged = a.peek(block);
    forged[2000] ^= 1;
    reseal(&mut forged);
    assert!(manifestus::block_is_sealed(&forged));
    a.poke(block, &forged);
    // Half 0's copy passes every check of a furrow, so half 1's is never asked for: the whole fails its hash and the kernel before starts.
    let ran = run(&a, &b, SMALLEST, &kp.pk, Mark::Untried);
    assert_eq!((ran.result.unwrap().which, &ran.kernel), (Which::Before, &k0));
    assert!(ran.seen.0.contains(&Event::Failed(Which::Active, Fail::Hash)));
}

/// A small generator for the differential test: xorshift, seeded.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

/// The seed's two entry readers against the engine's decoders, over sealed blocks changed a byte or a few at a time: the seed never takes an entry the engine refuses, and what both take they read alike.
#[test]
fn the_seed_reads_no_entry_the_engine_refuses() {
    let (v, a, _b, _kp, _k0, _k1) = two_kernels(4096);
    let spine_block = a.peek(head_block(&v));
    let root_block = a.peek(root_block(&v, SMALLEST));
    let geometry = seed_geometry(SMALLEST);
    // A second spine entry with every kernel field and many runs.
    let head = SpineEntry::decode(&spine_block).unwrap();
    let place = KernelPlace { hash: [1; 32], sig: VsfType::ge(vec![5; 64]), size: 40 * FURROW_CAPACITY - 9, runs: (0..40).map(|i| (10 + 3 * i, 1)).collect() };
    let full = SpineEntry { kernels: Kernels { active: Some(place.clone()), proven: true, before: Some(KernelPlace { sig: VsfType::gm(vec![9; 200]), ..place }) }, ..head }.encode();
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let (mut both, mut neither, mut engine_only) = (0u32, 0u32, 0u32);
    for round in 0..60_000u32 {
        let mut block = [spine_block, full, root_block][round as usize % 3];
        // Where the entry's own bytes end: changes land there, not in the padding.
        let used = 4096 - block.iter().rev().take_while(|&&x| x == 0).count();
        for _ in 0..1 + rng.next() % 3 {
            let at = 41 + (rng.next() as usize % (used - 41 + 2));
            block[at] = match rng.next() % 4 {
                0 => block[at] ^ (1 << (rng.next() % 8)),
                1 => rng.next() as u8,
                2 => block[at].wrapping_add(1),
                _ => 0,
            };
        }
        reseal(&mut block);
        if round % 3 == 2 {
            let (engine, seed) = (manifestus::RootEntry::decode(&block).ok().filter(|e| e.geometry == engine_geometry(SMALLEST)), ferros_seedcore::root(&block, geometry));
            match (&engine, &seed) {
                (Some(e), Some(s)) => {
                    assert_eq!((e.r#gen, e.ring_log2, e.at, e.was, e.since), (s.generation, s.ring_log2, s.at, s.was, s.since), "round {round}");
                    both += 1;
                }
                (None, Some(_)) => panic!("round {round}: the seed took a root entry the engine refuses"),
                (Some(_), None) => engine_only += 1,
                (None, None) => neither += 1,
            }
            continue;
        }
        let (engine, seed) = (SpineEntry::decode(&block).ok(), ferros_seedcore::spine(&block));
        match (&engine, &seed) {
            (Some(e), Some(s)) => {
                assert_eq!((e.r#gen, e.ring_log2, e.tract_blocks, e.kernels.proven), (s.generation, s.ring_log2, s.tract_blocks, s.proven), "round {round}");
                for (which, theirs, ours) in [(Which::Active, &e.kernels.active, &s.active), (Which::Before, &e.kernels.before, &s.before)] {
                    assert_eq!(theirs.is_some(), ours.is_some(), "round {round}");
                    let (Some(theirs), Some(ours)) = (theirs, ours) else { continue };
                    assert_eq!((theirs.hash, theirs.size), (ours.hash, ours.size), "round {round}");
                    assert_eq!(theirs.runs, ferros_seedcore::Runs::of(&block, which).collect::<Vec<_>>(), "round {round}");
                    let flat = theirs.sig.flatten();
                    assert_eq!(flat[flat.len() - ours.signature_len..], block[ours.signature_at..ours.signature_at + ours.signature_len], "round {round}");
                    assert_eq!(flat[1], ours.signature_kind, "round {round}");
                }
                both += 1;
            }
            (None, Some(_)) => panic!("round {round}: the seed took a spine entry the engine refuses"),
            (Some(_), None) => engine_only += 1,
            (None, None) => neither += 1,
        }
    }
    println!("both took {both}, neither {neither}, the engine alone {engine_only}");
    assert!(both > 1000 && neither > 1000, "the changes did not exercise both outcomes: {both} taken, {neither} refused");
    // The engine alone: a value of a type the seed's walker does not read, or a ring exponent above 32 that the engine narrows to eight bits. Few, and each a block no engine writes.
    assert!(engine_only < both / 8, "the seed refuses too much of what the engine takes: {engine_only} of {both}");
}

/// The halving every writer of a vault shares with the seed: the length halved and rounded down, half 1 right after half 0, an odd partition's last block in neither.
#[test]
fn a_partition_is_halved_rounding_down() {
    use ferros_seedcore::{half_blocks, half_first, Half};
    // The Pro's partition is odd (A#33554427 blocks).
    for (blocks, half) in [(2u64, 1u64), (3, 1), (4096, 2048), (4097, 2048), (33_554_427, 16_777_213), (1 << 32, 1 << 31)] {
        assert_eq!(half_blocks(blocks), half, "{blocks} blocks");
        assert_eq!(half_first(blocks, Half::Zero), 0);
        assert_eq!(half_first(blocks, Half::One), half);
        // Both halves end inside the partition, and at most one block is left over.
        let end = half_first(blocks, Half::One) + half_blocks(blocks);
        assert!(end <= blocks && blocks - end <= 1, "{blocks} blocks");
        assert_eq!(blocks - end, blocks & 1);
    }
    // The getters give the engine's exponents back.
    let g = ferros_seedcore::Geometry::new(5, 3).unwrap();
    let e = manifestus::RootGeometry::new(g.block_pages_log2(), g.blocks_log2()).unwrap();
    assert_eq!((e.block_pages_log2(), e.blocks_log2(), e.pages()), (5, 3, g.pages()));
}

/// The reader says what it is about to fill before a byte of a kernel lands, once a kernel tried, and only for a kernel whose size fits the destination and whose signature passed: the device prepares that memory's cache lines on it (seed/src/main.rs).
#[test]
fn the_fill_is_announced_before_the_first_byte_and_only_for_a_kernel_that_fits() {
    let (v, a, b, kp, k0, k1) = two_kernels(4096);
    let fills = |ran: &Ran| ran.seen.0.iter().filter_map(|e| if let Event::Filling(w, s) = e { Some((*w, *s)) } else { None }).collect::<Vec<_>>();
    assert_eq!(fills(&run(&a, &b, SMALLEST, &kp.pk, Mark::Untried)), vec![(Which::Active, k1.len() as u64)]);
    assert_eq!(fills(&run(&a, &b, SMALLEST, &kp.pk, Mark::Tried)), vec![(Which::Before, k0.len() as u64)]);
    // The active kernel bad on both halves part way: both fills are said, the active one's first.
    let block = furrow_blocks(SMALLEST, &v.kernels().unwrap().active.clone().unwrap())[3];
    a.flip(block, 2000);
    b.flip(block, 2000);
    let ran = run(&a, &b, SMALLEST, &kp.pk, Mark::Untried);
    assert_eq!(fills(&ran), vec![(Which::Active, k1.len() as u64), (Which::Before, k0.len() as u64)]);
    let at = |e: &Event| ran.seen.0.iter().position(|x| x == e).unwrap();
    assert!(at(&Event::Filling(Which::Active, k1.len() as u64)) < at(&Event::BothHalvesFailed(block)));
    // A key that signed neither: no fill is said, since nothing is written.
    assert!(fills(&run(&a, &b, SMALLEST, &keypair(3).pk, Mark::Untried)).is_empty());
    // A kernel longer than the destination: refused before any fill.
    let mut scratch = Box::new(ferros_seedcore::Scratch::new());
    let mut seen = Seen::default();
    let mut small = vec![0u8; 1000];
    let key: [u8; 32] = *kp.pk;
    let hash = active_hash(&a, &b, SMALLEST).unwrap();
    manifestus::append_tried(&mut manifestus::Mirror::new(a.clone(), b.clone()), engine_geometry(SMALLEST), &hash).unwrap();
    let result = ferros_seedcore::boot(&mut Halves::of(&a, &b), seed_geometry(SMALLEST), Trust::Pinned(&key), &mut scratch, &mut small, &mut seen);
    assert_eq!(result, Err(Halt::Kernel(Which::Before, Fail::Destination)));
    assert!(!seen.0.iter().any(|e| matches!(e, Event::Filling(..))));
}

/// A woven vault's spine entry (manifestus `SpineEntry::woven`: the tract in one copy with row and column parity) is the same schema with one more field, a boolean the seed steps over: the seed reads from it exactly what it reads from the entry without it.
/// The seed knows nothing of the profile and needs nothing of it: it reads the root ring, the spine and the kernels' furrows, which a woven vault keeps twice.
#[test]
fn the_seed_reads_a_woven_vaults_entry_as_any_other() {
    let (v, a, _b, _kp, _k0, _k1) = two_kernels(4096);
    let plain = SpineEntry::decode(&a.peek(head_block(&v))).unwrap();
    assert!(plain.woven == 0);
    let woven = SpineEntry { woven: 2, tract_blocks: plain.tract_blocks & !(manifestus::parity::SPAN - 1), ..plain.clone() };
    let plain = SpineEntry { tract_blocks: woven.tract_blocks, ..plain };
    let (p, w) = (plain.encode(), woven.encode());
    assert!(p != w && SpineEntry::decode(&w).unwrap().woven == 2);
    let (sp, sw) = (ferros_seedcore::spine(&p).unwrap(), ferros_seedcore::spine(&w).unwrap());
    assert_eq!(sp, sw);
    assert!(sw.active.is_some() && sw.before.is_some());
}
