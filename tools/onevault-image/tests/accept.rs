//! The tool's acceptance: an image made by the engine, written as sparse images, parsed back over random bytes, starts the expected kernel under the seed's own reader, for every case of the seed's choice.

use ferros_onevault_image::{board, build, engine_geometry, images, overlaps, seed_boots, Built, Device, Flashed, Kernel, Spec, OLD_LAYOUT, SEED_BASE, SEED_ROOM};
use ferros_seedcore::{half_blocks, half_first, Event, Fail, Half, Halt, Trust, Which, FURROW_CAPACITY};
use manifestus::{append_tried, kernel_key, DeletePolicy, Mirror, TryOnceMark, Vault, BLOCK, ZERO_BLOCK};
use std::sync::Arc;

/// A test signing key: made here from a fixed seed, used nowhere else.
fn keypair(n: u8) -> ed25519_compact::KeyPair {
    ed25519_compact::KeyPair::from_seed(ed25519_compact::Seed::new([n; 32]))
}

/// A kernel of `bytes` bytes, every byte a function of `seed` and its place, signed as the seed checks: Ed25519 over the 32 bytes of its BLAKE3.
fn kernel(key: &ed25519_compact::KeyPair, seed: u8, bytes: usize) -> Kernel {
    let image: Vec<u8> = (0..bytes).map(|i| (i as u32).wrapping_mul(2654435761).to_le_bytes()[2] ^ seed).collect();
    let signature = key.sk.sign(ferros_seedcore::message(ferros_seedcore::KERNEL_LABEL, blake3::hash(&image).as_bytes()).as_bytes(), None);
    Kernel { image, signature: signature.as_ref().try_into().unwrap() }
}

fn stale(n: u8) -> [u8; 32] {
    *blake3::hash(&[n]).as_bytes()
}

/// The built vault as sparse images of at most `max` bytes, read back over a random background.
fn flash(built: &Built, max: usize, background: u8) -> Arc<Flashed> {
    let images = built.images(max).unwrap();
    assert!(images.iter().all(|i| i.len() <= max), "an image longer than the download limit");
    let views: Vec<&[u8]> = images.iter().map(|i| i.as_slice()).collect();
    Arc::new(Flashed::of(built.partition_blocks, &views, stale(background)).unwrap())
}

/// One boot of the seed's reader over the device under the pinned test key: which kernel it starts, its bytes, and whether this boot wrote the try-once mark.
fn boots(device: &mut Device, public: &ed25519_compact::PublicKey) -> (Which, Vec<u8>, bool) {
    let key: [u8; 32] = public.as_ref().try_into().unwrap();
    let read = seed_boots(device, board::ROOT_GEOMETRY, Trust::Pinned(&key), SEED_ROOM);
    let start = read.result.unwrap_or_else(|halt| panic!("the seed's reader halted: {halt:?}, having seen {:?}", read.events));
    assert_eq!(start.hash, *blake3::hash(&read.kernel).as_bytes());
    assert_eq!(start.size, read.kernel.len() as u64);
    assert_eq!(start.marked, read.events.iter().any(|e| matches!(e, Event::Marked(_))));
    (start.which, read.kernel, start.marked)
}

/// The engine over the device as the seed left it.
fn engine(device: &Device) -> Vault<ferros_onevault_image::HalfDev, ferros_onevault_image::HalfDev> {
    Vault::open_migrating(Mirror::new(device.half(Half::Zero), device.half(Half::One)), engine_geometry(board::ROOT_GEOMETRY).unwrap(), 1, 1, 10, DeletePolicy::UnlinkOnly).unwrap()
}

/// Every case of the seed's choice, on an even and an odd partition, with kernels of one furrow and of many: the image starts the expected kernel, the try-once mark is written when and only when an unproven kernel is first started, and the same vault read again starts what the mark says.
#[test]
fn the_image_starts_the_expected_kernel_in_every_case() {
    let key = keypair(1);
    let cap = FURROW_CAPACITY as usize;
    let pages = engine_geometry(board::ROOT_GEOMETRY).unwrap().pages();
    // An even partition, an odd one (its last block in neither half), and one whose halves are not a power of two.
    for (n, partition_blocks) in [1u64 << 13, (1 << 13) + 1, 20_357].into_iter().enumerate() {
        let (k0, k1) = (kernel(&key, 0, 9 * cap + 777), kernel(&key, 1, 23 * cap + 5));
        // A kernel of one furrow, and of one byte: the smallest the engine stores.
        let (small, byte) = (kernel(&key, 2, cap), kernel(&key, 3, 1));
        let spec = |active: &Kernel, proven: bool, before: Option<&Kernel>| Spec { proven, before: before.cloned(), ..Spec::of(partition_blocks, active.clone(), 1_000) };
        let second = half_first(partition_blocks, Half::One);
        // The blocks of the partition a mark's write may touch: the root ring's pages of each half.
        let in_root_rings = |device: &Device| device.written().keys().all(|&b| b < pages || (b >= second && b < second + pages));

        for k in [&k1, &small, &byte] {
            // One kernel, proven: started at every boot, and the seed writes nothing.
            let built = build(&spec(k, true, None)).unwrap();
            let mut device = Device::of(&flash(&built, 1 << 28, n as u8));
            for boot in 0..3 {
                assert_eq!(boots(&mut device, &key.pk), (Which::Active, k.image.clone(), false), "one proven kernel of {} bytes, boot {boot}", k.image.len());
            }
            assert!(device.written().is_empty(), "a proven kernel got a mark");

            // One kernel, unproven: marked at its first boot and started; it is the only kernel there is, so it is started again at every boot, and nothing more is written.
            let built = build(&spec(k, false, None)).unwrap();
            let mut device = Device::of(&flash(&built, 1 << 28, n as u8));
            assert_eq!(boots(&mut device, &key.pk), (Which::Active, k.image.clone(), true), "one unproven kernel of {} bytes", k.image.len());
            let written = device.written();
            assert!(!written.is_empty() && in_root_rings(&device));
            for boot in 1..3 {
                assert_eq!(boots(&mut device, &key.pk), (Which::Active, k.image.clone(), false), "one unproven kernel of {} bytes, boot {boot}", k.image.len());
            }
            assert_eq!(device.written(), written);
        }

        // Two kernels, the active one proven: the active one at every boot, no mark; and with a mark naming it all the same (a proven kernel is started whatever the mark).
        let built = build(&spec(&k1, true, Some(&k0))).unwrap();
        let mut device = Device::of(&flash(&built, 1 << 28, n as u8));
        for boot in 0..2 {
            assert_eq!(boots(&mut device, &key.pk), (Which::Active, k1.image.clone(), false), "two kernels, the active proven, boot {boot}");
        }
        assert!(device.written().is_empty(), "a proven kernel got a mark");
        append_tried(&mut Mirror::new(device.half(Half::Zero), device.half(Half::One)), engine_geometry(board::ROOT_GEOMETRY).unwrap(), &k1.hash()).unwrap();
        assert_eq!(boots(&mut device, &key.pk), (Which::Active, k1.image.clone(), false), "two kernels, the active proven and marked");

        // Two kernels, the active one unproven: untried, it gets the mark written and is started; the same vault read again starts the one before; and again.
        for (active, before) in [(&k1, &k0), (&byte, &k0), (&k1, &small)] {
            let built = build(&spec(active, false, Some(before))).unwrap();
            let mut device = Device::of(&flash(&built, 1 << 28, n as u8));
            assert_eq!(boots(&mut device, &key.pk), (Which::Active, active.image.clone(), true), "two kernels, the active unproven and untried");
            let written = device.written();
            // The mark is on both halves, in the root rings and nowhere else.
            assert!(written.keys().any(|&b| b < pages) && written.keys().any(|&b| b >= second) && in_root_rings(&device));
            for boot in 1..3 {
                assert_eq!(boots(&mut device, &key.pk), (Which::Before, before.image.clone(), false), "two kernels, the active unproven and tried, boot {boot}");
            }
            assert_eq!(device.written(), written, "a boot after the mark wrote again");
            // The engine opens what the seed wrote, reads the mark as the seed does, and a proof makes the active kernel the one to start.
            let mut v = engine(&device);
            assert_eq!(v.root().unwrap().r#gen, built.root_generation + 1);
            assert_eq!(v.root().unwrap().tried, Some(active.hash()));
            assert_eq!(v.try_once_mark(), TryOnceMark::Tried);
            assert_eq!(v.kernel_to_start(v.try_once_mark()).unwrap().hash, before.hash());
            v.prove_kernel(2_000).unwrap();
            drop(v);
            assert_eq!(boots(&mut device, &key.pk), (Which::Active, active.image.clone(), false), "proven after its trial");
        }
    }
}

/// The read back checks signatures as the seed does: under another key nothing starts, and a kernel whose signature is not over its hash is refused by name.
#[test]
fn another_key_starts_nothing() {
    let (key, other) = (keypair(1), keypair(2));
    let k = kernel(&key, 0, 30_000);
    let built = build(&Spec::of(1 << 13, k.clone(), 5)).unwrap();
    let flashed = flash(&built, 1 << 28, 0);
    let wrong: [u8; 32] = other.pk.as_ref().try_into().unwrap();
    let mut device = Device::of(&flashed);
    let read = seed_boots(&mut device, board::ROOT_GEOMETRY, Trust::Pinned(&wrong), SEED_ROOM);
    assert_eq!(read.result.unwrap_err(), Halt::Kernel(Which::Active, Fail::Signature));
    assert!(k.signed_by(key.pk.as_ref().try_into().unwrap()) && !k.signed_by(&wrong));
    // A kernel longer than the room the seed has is refused by the reader, never cut.
    let read = seed_boots(&mut device, board::ROOT_GEOMETRY, Trust::Unsigned, 29_999);
    assert_eq!(read.result.unwrap_err(), Halt::Kernel(Which::Active, Fail::Destination));
    assert!(device.written().is_empty(), "a kernel that was not started was marked tried");
}

/// The image writes the engine's blocks and no others: each half's root ring and whole residence are in it, zeros and all, both halves alike at the places the seed's halving gives, and everything else is left as it was.
#[test]
fn the_image_writes_what_the_engine_wrote_and_nothing_else() {
    let key = keypair(1);
    // An odd partition: half 1 begins at the length halved and rounded down.
    let partition_blocks = (1u64 << 13) + 1;
    let built = build(&Spec::of(partition_blocks, kernel(&key, 0, 50_000), 7)).unwrap();
    let half = half_blocks(partition_blocks);
    assert_eq!((half, half_first(partition_blocks, Half::One)), (1 << 12, 1 << 12));
    assert_eq!(built.halves[0], built.halves[1]);
    let pages = engine_geometry(board::ROOT_GEOMETRY).unwrap().pages();
    // The root ring's every page and the residence's every slot were written, the erased ones as zeros: over an older layout's bytes a slot left alone would be read as a damaged entry.
    for block in (0..pages).chain(built.residence..built.residence + (1 << built.ring_log2)) {
        assert!(built.halves[0].contains_key(&block), "block {block} of the half is not in the image");
    }
    assert!(built.halves[0].values().any(|b| b == &ZERO_BLOCK), "no block of zeros in the image: the erased slots are missing");
    // Every written block is inside a half; the odd last block is in neither and is not written.
    assert!(built.halves[0].keys().all(|&b| b < half));
    let flashed = flash(&built, 1 << 28, 3);
    assert_eq!(flashed.runs(), built.runs());
    let written: std::collections::BTreeSet<u64> = built.runs().iter().flat_map(|(first, bytes)| (0..(bytes.len() / BLOCK) as u64).map(move |i| first + i)).collect();
    assert!(!written.contains(&(partition_blocks - 1)));
    // A block the image does not name reads as the background did before the flash, whatever the background.
    let other = flash(&built, 1 << 28, 4);
    let mut untouched = 0;
    for block in 0..partition_blocks {
        if written.contains(&block) {
            assert_eq!(flashed.block(block), other.block(block), "a written block differs with the background");
            let within = if block >= half { block - half } else { block };
            assert_eq!(flashed.block(block), built.halves[0][&within]);
        } else {
            assert_ne!(flashed.block(block), other.block(block), "block {block} is not in the image and yet does not follow the background");
            untouched += 1;
        }
    }
    assert_eq!(untouched, partition_blocks - written.len() as u64);
    assert!(untouched > partition_blocks - 2 * (1 << 9), "the image writes more than a first vault needs");
}

/// A download limit smaller than the image: several images, each within the limit and each covering the whole partition, that together write the same blocks and start the same kernel.
#[test]
fn a_small_download_limit_splits_the_image() {
    let key = keypair(1);
    let (k0, k1) = (kernel(&key, 0, 200_000), kernel(&key, 1, 300_000));
    let built = build(&Spec { before: Some(k0.clone()), ..Spec::of((1 << 14) + 1, k1.clone(), 9) }).unwrap();
    let whole = built.images(1 << 28).unwrap();
    assert_eq!(whole.len(), 1);
    for max in [1usize << 16, (1 << 17) + 123, 1 << 20] {
        let pieces = built.images(max).unwrap();
        assert!(pieces.len() > 1 && pieces.iter().all(|p| p.len() <= max), "limit {max}");
        let flashed = flash(&built, max, 1);
        assert_eq!(flashed.runs(), built.runs(), "limit {max}");
        let mut device = Device::of(&flashed);
        assert_eq!(boots(&mut device, &key.pk), (Which::Active, k1.image.clone(), true));
        assert_eq!(boots(&mut device, &key.pk), (Which::Before, k0.image.clone(), false));
        // Any one piece missing, and the partition is not the vault: the pieces carry different blocks.
        let views: Vec<&[u8]> = pieces[1..].iter().map(|p| p.as_slice()).collect();
        assert_ne!(Flashed::of(built.partition_blocks, &views, stale(1)).unwrap().runs(), built.runs());
    }
    // A limit that takes no block is said, not looped on.
    assert!(built.images(1 << 10).is_err());
    assert!(images(1 << 14, &built.runs(), 64).is_err());
    // An image made for a partition of another length is refused at the read back.
    let views: Vec<&[u8]> = whole.iter().map(|p| p.as_slice()).collect();
    assert!(Flashed::of(built.partition_blocks + 2, &views, stale(1)).is_err());
}

/// The engine opens the flashed vault over the random background and goes on: the kernel that will run from it finds its kernels placed, reads them as values, and stores and activates another.
#[test]
fn the_engine_opens_the_flashed_vault_and_goes_on() {
    let key = keypair(1);
    let (k0, k1, k2) = (kernel(&key, 0, 90_000), kernel(&key, 1, 1), kernel(&key, 2, 120_000));
    let built = build(&Spec { before: Some(k0.clone()), ..Spec::of((1 << 13) + 1, k1.clone(), 9) }).unwrap();
    let flashed = flash(&built, 1 << 28, 5);
    let geometry = engine_geometry(board::ROOT_GEOMETRY).unwrap();
    let open = |a, b| Vault::open_migrating(Mirror::new(a, b), geometry, 1, 1, 10, DeletePolicy::UnlinkOnly).unwrap();
    let (a, b) = (flashed.half_dev(Half::Zero), flashed.half_dev(Half::One));
    let mut v = open(a.clone(), b.clone());
    let kernels = v.kernels().unwrap().clone();
    assert_eq!((kernels.active.as_ref().unwrap().hash, kernels.proven, kernels.before.as_ref().unwrap().hash), (k1.hash(), false, k0.hash()));
    assert_eq!(v.get(&kernel_key(&k0.hash())).unwrap(), Some(k0.image.clone()));
    assert_eq!(v.get(&kernel_key(&k1.hash())).unwrap(), Some(k1.image.clone()));
    assert_eq!(v.generation(), Some(built.spine_generation));
    // Ordinary writes over the stale bytes, a proof, and a third kernel: the first is deleted, the second becomes the one before.
    for i in 0..64u64 {
        v.put(blake3::hash(&i.to_le_bytes()).as_bytes(), &vec![i as u8; 6000], 11).unwrap();
    }
    v.prove_kernel(12).unwrap();
    let h2 = v.store_kernel(&k2.image, 13).unwrap();
    v.activate_kernel(&h2, vsf::types::VsfType::ge(k2.signature.to_vec()), 14).unwrap();
    assert!(!v.degraded());
    drop(v);
    let mut v = open(a, b);
    assert_eq!(v.get(&kernel_key(&h2)).unwrap(), Some(k2.image.clone()));
    assert_eq!(v.kernels().unwrap().before.as_ref().unwrap().hash, k1.hash());
    assert_eq!(v.get(&kernel_key(&k0.hash())).unwrap(), None);
}

/// A package from `ferros-mkimg sign-kernel` is read as that tool writes it, and anything else is refused.
#[test]
fn a_signed_package_is_read_and_a_damaged_one_refused() {
    let key = keypair(1);
    let k = kernel(&key, 0, 12_345);
    let mut package = k.image.clone();
    package.extend_from_slice(&(k.image.len() as u32).to_le_bytes());
    package.extend_from_slice(&k.hash());
    package.extend_from_slice(&k.signature);
    package.extend_from_slice(b"FERROSIG");
    let read = Kernel::from_signed_package(&package).unwrap();
    assert_eq!((read.image, read.signature), (k.image.clone(), k.signature));
    assert!(Kernel::from_signed_package(&package[..package.len() - 1]).is_err());
    assert!(Kernel::from_signed_package(&package[package.len() - 108..]).is_err(), "a trailer and no image");
    assert!(Kernel::from_signed_package(b"FERROSIG").is_err());
    let mut spoiled = package.clone();
    spoiled[100] ^= 1;
    assert!(Kernel::from_signed_package(&spoiled).is_err(), "an image that is not the hash's");
}

/// What `build` refuses: a partition the seed cannot read, the same kernel twice, a kernel of no bytes, a device too small.
#[test]
fn what_cannot_be_made_is_said() {
    let key = keypair(1);
    let k = kernel(&key, 0, 10_000);
    assert!(build(&Spec::of(1, k.clone(), 1)).is_err());
    assert!(build(&Spec::of((1 << 32) + 1, k.clone(), 1)).is_err());
    assert!(build(&Spec::of(1 << 8, k.clone(), 1)).is_err(), "a half shorter than a residence");
    assert!(build(&Spec { before: Some(k.clone()), ..Spec::of(1 << 13, k.clone(), 1) }).is_err());
    assert!(build(&Spec::of(1 << 13, Kernel { image: Vec::new(), signature: [0; 64] }, 1)).is_err());
}

/// The older layout's table is the kernel's code: each number here is the constant's own text in the file that places the region.
#[test]
fn the_older_layout_is_the_kernels() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../");
    let source = |path: &str| std::fs::read_to_string(format!("{root}{path}")).unwrap();
    let (flashlog, kvault, process) = (source("kernel/src/flashlog.rs"), source("kernel/src/kvault.rs"), source("kernel/src/process.rs"));
    for line in ["const OLD_OFFSET: u32 = 1 << 18;", "const OLD_BLOCKS: u32 = 1 << 14;", "const OFFSET: u32 = OLD_OFFSET + OLD_BLOCKS;", "const HALF: u32 = 1 << 14;"] {
        assert!(flashlog.contains(line), "kernel/src/flashlog.rs no longer says `{line}`: the older layout moved");
    }
    for line in ["const REGION_BLOCKS: u64 = 65_536;", "const MIRROR_OFFSET: u64 = 524_288;"] {
        assert!(kvault.contains(line), "kernel/src/kvault.rs no longer says `{line}`: the older layout moved");
    }
    for line in [
        "BlockWindow { name: \"vault\", offset: 1 << 20, blocks: 1 << 22 }",
        "BlockWindow { name: \"clips\", offset: CLIPS_OFFSET, blocks: CLIPS_BLOCKS }];",
        "pub const CLIPS_OFFSET: u64 = 6 << 20;",
        "pub const CLIPS_BLOCKS: u64 = 3 << 20;",
    ] {
        assert!(process.contains(line), "kernel/src/process.rs no longer says `{line}`: the older layout moved");
    }
    // The old vault file at the partition's start: opened by the Linux handoff's code alone, in 256 blocks.
    assert!(source("kernel/src/shim.rs").contains("UfsDevice::ferros_windowed(UfsController::new(UFS_BASE), 256)"));
    for file in ["main.rs", "service.rs", "kvault.rs", "vault_boot.rs", "process.rs", "flashlog.rs"] {
        assert!(!source(&format!("kernel/src/{file}")).contains("ferros_windowed("), "kernel/src/{file} opens the old vault file: it is written today after all");
    }
    assert_eq!((OLD_LAYOUT[0].first, OLD_LAYOUT[0].blocks, OLD_LAYOUT[0].written_today), (0, 256, false));
    let region = |name: &str| *OLD_LAYOUT.iter().find(|r| r.name.contains(name)).unwrap();
    assert_eq!((region("text log").first, region("text log").blocks), (1 << 18, 1 << 14));
    assert_eq!((region("flash log").first, region("flash log").blocks), ((1 << 18) + (1 << 14), 2 * (1 << 14)));
    assert_eq!((region("kernel's own vault").first, region("kernel's own vault").blocks), (524_288, 2 * 65_536));
    assert_eq!((region("vault process").first, region("vault process").blocks), (1 << 20, 1 << 22));
    assert_eq!((region("clips").first, region("clips").blocks), (6 << 20, 3 << 20));
    // The rawbench window is gone (2026-12-10): no window of that name, and the table has no region past the clips window.
    assert!(!process.contains("name: \"rawbench\"") && !process.contains("RAWBENCH_OFFSET"), "kernel/src/process.rs has a rawbench window again: the older layout moved");
    assert_eq!(OLD_LAYOUT.last().unwrap().name, region("clips").name);
    // No region the kernel still writes reaches the middle of the smallest partition (akita's), so half 1 of every partition is clear of them.
    assert!(OLD_LAYOUT.iter().all(|r| r.first + r.blocks <= half_blocks(20_357_627)));
    // The regions are apart and in rising order, so a written block lies in at most one.
    assert!(OLD_LAYOUT.windows(2).all(|w| w[0].first + w[0].blocks <= w[1].first));
    // The room for a kernel is the seed's own: its link address in the linker script, less the load address.
    assert!(source("seed/aarch64.ld").contains("SEED_BASE = 0x84080000;") && SEED_BASE == 0x8408_0000);
    assert_eq!(SEED_ROOM, 1 << 26);
}

/// The overlap check on the two boards' partitions: half 0's start lies in the old ferros_vault file's place, which nothing writes today, and half 1's start lies past every region.
#[test]
fn a_written_range_inside_the_older_layout_is_found() {
    let one = |block: u64, blocks: usize| vec![(block, vec![0u8; blocks * BLOCK])];
    // Half 0: the first blocks of the partition, the old vault file's place and nothing written today.
    let found = overlaps(&one(0, 300));
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].first, found[0].blocks, found[0].region.written_today), (0, 256, false));
    // The Pro (A#33554427 blocks): half 1 begins at block A#16777213, past every region of the older layout since the clips window was cut (2026-12-10).
    let pro = half_first(33_554_427, Half::One);
    assert_eq!(pro, 16_777_213);
    assert!(overlaps(&one(pro, 300)).is_empty());
    // akita (A#20357627 blocks): half 1 begins at block A#10178813, past them too.
    assert!(overlaps(&one(half_first(20_357_627, Half::One), 300)).is_empty());
    // The clips window itself, at its last block and the block after.
    let found = overlaps(&one((9 << 20) - 1, 2));
    assert!(found.len() == 1 && found[0].region.name.contains("clips") && found[0].region.written_today);
    assert_eq!((found[0].first, found[0].blocks), ((9 << 20) - 1, 1));
    // A run across a region's edge shares only the blocks inside it, and a run across two regions is found in both.
    let found = overlaps(&one((1 << 18) - 10, 30));
    assert_eq!((found.len(), found[0].first, found[0].blocks), (1, 1 << 18, 20));
    let found = overlaps(&one((1 << 18) + (1 << 14) - 5, 10));
    assert_eq!(found.iter().map(|o| o.blocks).collect::<Vec<_>>(), vec![5, 5]);
    // Between the regions, nothing.
    assert!(overlaps(&one(1 << 10, 1 << 10)).is_empty());
    assert!(overlaps(&one((1 << 19) + (1 << 17), 1 << 10)).is_empty());
}
