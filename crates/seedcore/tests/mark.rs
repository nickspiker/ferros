//! The try-once mark (the owner, 2026-12-10: "add the try once mark"): the seed's one write, against the engine that reads it and whose own append it must equal.

mod common;

use common::*;
use ferros_seedcore::{marked, Blocks, Event, Half, Mark, Trust, Unread, Unwritten, Which, Writes};
use manifestus::{append_tried, read_root, read_root_mirrored, BlockDev, DeletePolicy, Mirror, RootEntry, RootGeometry, TryOnceMark, Vault};

const R_LOG2: u8 = 4;

fn install(v: &mut Vault<Ram, Ram>, key: &ed25519_compact::KeyPair, kernel: &[u8], now: i64) -> [u8; 32] {
    let hash = v.store_kernel(kernel, now).unwrap();
    v.activate_kernel(&hash, sign(key, &hash), now + 1).unwrap();
    hash
}

/// A vault of `geometry` holding a proven kernel k0 and, active and unproven, k1.
fn two_kernels(geometry: (u8, u8)) -> (Vault<Ram, Ram>, Ram, Ram, ed25519_compact::KeyPair, Vec<u8>, Vec<u8>) {
    let kp = keypair(1);
    let (mut v, a, b) = vault(4096, geometry, R_LOG2, 2);
    let (k0, k1) = (kernel(0, 9 * 3900 + 777), kernel(1, 12 * 3900 + 5));
    install(&mut v, &kp, &k0, 2);
    v.prove_kernel(4).unwrap();
    install(&mut v, &kp, &k1, 5);
    (v, a, b, kp, k0, k1)
}

fn open(a: &Ram, b: &Ram, geometry: (u8, u8)) -> Vault<Ram, Ram> {
    Vault::open_migrating(Mirror::new(a.clone(), b.clone()), engine_geometry(geometry), R_LOG2, 2, 50, DeletePolicy::UnlinkOnly).unwrap()
}

fn boot_on(a: &Ram, b: &Ram, geometry: (u8, u8), kp: &ed25519_compact::KeyPair) -> Ran {
    run_with(&mut Halves::of(a, b), geometry, Trust::Pinned(&kp.pk))
}

/// The root ring's pages of both halves.
fn ring(a: &Ram, b: &Ram, geometry: (u8, u8)) -> Vec<manifestus::Block> {
    let pages = engine_geometry(geometry).pages();
    (0..pages).map(|p| a.peek(p)).chain((0..pages).map(|p| b.peek(p))).collect()
}

/// The entry the seed makes is the engine's, byte for byte: at generations on each side of every width an unsigned takes, with and without a reserved residence, over an entry that carries an older mark.
#[test]
fn the_marked_entry_is_the_engines_entry_byte_for_byte() {
    let tried = *blake3::hash(b"the kernel tried").as_bytes();
    for g in [0u64, 1, 254, 255, 256, 65_534, 65_535, 65_536, (1 << 32) - 2, (1 << 32) - 1, 1 << 32, 1 << 40, u64::MAX - 1] {
        for next in [None, Some(7_000_000_000u64)] {
            for older in [None, Some([9u8; 32]), Some(tried)] {
                for geometry in [RootGeometry::SMALLEST, RootGeometry::new(6, 3).unwrap()] {
                    let newest = RootEntry { r#gen: g, prev_hash: [3; 32], geometry, ring_log2: 8, at: 258, was: 2, since: 1 << 20, next, residency: 1 << 11, eagle_time: -77, tried: older };
                    let expect = RootEntry { r#gen: g + 1, prev_hash: newest.body_hash(), tried: Some(tried), ..newest.clone() };
                    let mut out = [0xAAu8; 4096];
                    marked(&newest.encode(), g + 1, &tried, &mut out).unwrap();
                    assert_eq!(out, expect.encode(), "generation {g}, next {next:?}, an older mark {}", older.is_some());
                    assert_eq!(RootEntry::decode(&out).unwrap(), expect);
                }
            }
        }
    }
    // Not a root entry, and an entry with no room left for the mark: refused, nothing made.
    let mut out = [0u8; 4096];
    assert!(marked(&[0u8; 4096], 1, &tried, &mut out).is_none());
    let (v, a, _b, ..) = two_kernels(SMALLEST);
    let head = a.peek(v.root().unwrap().at + (v.generation().unwrap() & 15));
    assert!(marked(&head, 1, &tried, &mut out).is_none(), "a spine entry is no root entry");
}

/// An unproven kernel not tried before is started and the mark is written first, on both halves, as the engine's own append writes it; the same vault read again starts the kernel before and writes nothing; the engine reads the mark; a proof ends it.
#[test]
fn an_untried_kernel_is_marked_and_started_and_the_next_boot_starts_the_one_before() {
    for geometry in [SMALLEST, (2, 2)] {
        let (v, a, b, kp, k0, k1) = two_kernels(geometry);
        let (h0, h1) = (*blake3::hash(&k0).as_bytes(), *blake3::hash(&k1).as_bytes());
        let root = v.root().unwrap().clone();
        drop(v);
        // What the engine's append would leave, on copies.
        let (ea, eb) = (a.fork(), b.fork());
        let engines = append_tried(&mut Mirror::new(ea.clone(), eb.clone()), engine_geometry(geometry), &h1).unwrap();

        // Boot 0: the active kernel, marked.
        let ran = boot_on(&a, &b, geometry, &kp);
        let start = ran.result.unwrap();
        assert_eq!((start.which, &ran.kernel, start.marked, start.root_generation), (Which::Active, &k1, true, root.r#gen));
        assert!(ran.seen.0.contains(&Event::Marked(root.r#gen + 1)) && !ran.seen.0.contains(&Event::MarkOnOneHalf));
        // Half 1 is not read to find and verify the kernel; in the larger ring the mark's page lies inside an erase block, and it is read once on each half to see that it is erased.
        assert_eq!(ran.reads[1], (geometry != SMALLEST) as u64, "half 1 was read before the mark's write with half 0 whole");
        let pages = engine_geometry(geometry).pages();
        assert!(!ran.writes.is_empty() && ran.writes.iter().all(|&(_, block)| block < pages), "the seed wrote outside the root ring: {:?}", ran.writes);
        assert!(ran.writes.iter().any(|w| w.0 == Half::Zero) && ran.writes.iter().any(|w| w.0 == Half::One));
        assert_eq!(ring(&a, &b, geometry), ring(&ea, &eb, geometry), "the root ring is not as the engine's append leaves it");
        assert_eq!(read_root(&mut a.clone(), engine_geometry(geometry)).unwrap().unwrap(), engines);
        // Nothing but the root ring changed.
        for block in pages..a.block_count() {
            assert_eq!((a.peek(block), b.peek(block)), (ea.peek(block), eb.peek(block)));
        }

        // Boot 1, the same vault read again: the kernel before, and no write.
        let ran = boot_on(&a, &b, geometry, &kp);
        let start = ran.result.unwrap();
        assert_eq!((start.which, &ran.kernel, start.marked, start.root_generation), (Which::Before, &k0, false, root.r#gen + 1));
        assert!(ran.writes.is_empty());
        // And again: the same.
        let ran = boot_on(&a, &b, geometry, &kp);
        assert_eq!((ran.result.unwrap().which, ran.writes.len()), (Which::Before, 0));

        // The engine opens the vault the seed wrote, reads the mark, and agrees about the kernel.
        let mut v = open(&a, &b, geometry);
        assert_eq!(v.root().unwrap(), &engines);
        assert_eq!(v.try_once_mark(), TryOnceMark::Tried);
        assert_eq!(v.kernel_to_start(v.try_once_mark()).unwrap().hash, h0);
        // It goes on writing: values, and the spine's moves, each a root entry chained after the seed's.
        for i in 0..200u64 {
            v.put(&key(i % 7), &vec![i as u8; 3000], 60 + i as i64).unwrap();
        }
        assert!(v.root().unwrap().r#gen > engines.r#gen && v.root().unwrap().tried == Some(h1));
        assert_eq!(boot_on(&a, &b, geometry, &kp).result.unwrap().which, Which::Before);
        // The kernel proves itself after all (started by hand, say): the active one from then on, and no write.
        v.prove_kernel(900).unwrap();
        let ran = boot_on(&a, &b, geometry, &kp);
        assert_eq!((ran.result.unwrap().which, &ran.kernel, ran.writes.len()), (Which::Active, &k1, 0));
        drop(v);

        // A kernel activated again is tried again: the engine drops the mark, the seed marks and starts it once more.
        let (v, a, b, kp, k0, k1) = two_kernels(geometry);
        drop(v);
        assert_eq!(boot_on(&a, &b, geometry, &kp).result.unwrap().which, Which::Active);
        assert_eq!(boot_on(&a, &b, geometry, &kp).result.unwrap().which, Which::Before);
        let mut v = open(&a, &b, geometry);
        v.activate_kernel(&h1, sign(&kp, &h1), 70).unwrap();
        drop(v);
        let ran = boot_on(&a, &b, geometry, &kp);
        assert_eq!((ran.result.unwrap().which, &ran.kernel, ran.result.unwrap().marked), (Which::Active, &k1, true));
        let ran = boot_on(&a, &b, geometry, &kp);
        assert_eq!((ran.result.unwrap().which, &ran.kernel), (Which::Before, &k0));
    }
}

/// A proven kernel gets no mark, and the only kernel there is gets one and is started at every boot all the same.
#[test]
fn a_proven_kernel_gets_no_mark_and_a_lone_kernel_is_always_started() {
    let (mut v, a, b, kp, _k0, k1) = two_kernels(SMALLEST);
    v.prove_kernel(9).unwrap();
    let before = ring(&a, &b, SMALLEST);
    for _ in 0..3 {
        let ran = boot_on(&a, &b, SMALLEST, &kp);
        assert_eq!((ran.result.unwrap().which, &ran.kernel, ran.result.unwrap().marked, ran.writes.len()), (Which::Active, &k1, false, 0));
    }
    assert_eq!(ring(&a, &b, SMALLEST), before);
    assert_eq!(v.try_once_mark(), TryOnceMark::Untried);

    // One kernel, unproven: marked at its first boot, started at every boot, and written for once only.
    let kp = keypair(1);
    let (mut v, a, b) = vault(1024, SMALLEST, R_LOG2, 2);
    let k = kernel(3, 20_000);
    install(&mut v, &kp, &k, 2);
    drop(v);
    let ran = boot_on(&a, &b, SMALLEST, &kp);
    assert_eq!((ran.result.unwrap().which, &ran.kernel, ran.result.unwrap().marked), (Which::Active, &k, true));
    for _ in 0..3 {
        let ran = boot_on(&a, &b, SMALLEST, &kp);
        assert_eq!((ran.result.unwrap().which, &ran.kernel, ran.result.unwrap().marked, ran.writes.len()), (Which::Active, &k, false, 0));
    }
    assert_eq!(open(&a, &b, SMALLEST).try_once_mark(), TryOnceMark::Tried);
}

/// The write failing. On half 0: the mark is not recorded, and the kernel before is started in the active one's place (read whole, by the spine entry read again), or the only kernel all the same. On half 1 alone: the mark stands on half 0 and is said to.
#[test]
fn a_mark_that_cannot_be_written_starts_the_kernel_before() {
    let (v, a, b, kp, k0, k1) = two_kernels(SMALLEST);
    drop(v);
    let (fa, fb) = (a.fork(), b.fork());
    let mut halves = Halves { unwritable: Some(Half::Zero), ..Halves::of(&fa, &fb) };
    let ran = run_with(&mut halves, SMALLEST, Trust::Pinned(&kp.pk));
    assert_eq!((ran.result.unwrap().which, &ran.kernel, ran.result.unwrap().marked), (Which::Before, &k0, false));
    assert!(ran.seen.0.contains(&Event::MarkUnrecorded));
    assert!(ran.writes.iter().all(|w| w.0 == Half::Zero), "half 1 was written after half 0 refused");
    assert_eq!(ring(&fa, &fb, SMALLEST), ring(&a, &b, SMALLEST));

    // Half 1 refusing: marked on half 0, and the next boot reads it there.
    let (fa, fb) = (a.fork(), b.fork());
    let mut halves = Halves { unwritable: Some(Half::One), ..Halves::of(&fa, &fb) };
    let ran = run_with(&mut halves, SMALLEST, Trust::Pinned(&kp.pk));
    assert_eq!((ran.result.unwrap().which, &ran.kernel, ran.result.unwrap().marked), (Which::Active, &k1, true));
    assert!(ran.seen.0.contains(&Event::MarkOnOneHalf));
    assert_eq!(boot_on(&fa, &fb, SMALLEST, &kp).result.unwrap().which, Which::Before);
    // The engine takes the higher generation of the two copies.
    assert_eq!(open(&fa, &fb, SMALLEST).try_once_mark(), TryOnceMark::Tried);

    // The only kernel, the write failing: started, unmarked.
    let kp = keypair(1);
    let (mut v, a, b) = vault(1024, SMALLEST, R_LOG2, 2);
    let k = kernel(3, 20_000);
    install(&mut v, &kp, &k, 2);
    let mut halves = Halves { unwritable: Some(Half::Zero), ..Halves::of(&a, &b) };
    let ran = run_with(&mut halves, SMALLEST, Trust::Pinned(&kp.pk));
    assert_eq!((ran.result.unwrap().which, &ran.kernel, ran.result.unwrap().marked), (Which::Active, &k, false));
}

/// Round a larger root ring (four erase blocks of four pages) many times: a mark, the engine's activation that drops it, a mark again. At every step the seed's write leaves the ring as the engine's own append does on a copy, block erases and laps included.
#[test]
fn the_marks_go_round_a_larger_ring_as_the_engines_do() {
    let geometry = (2, 2);
    let (v, a, b, kp, _k0, k1) = two_kernels(geometry);
    let h1 = *blake3::hash(&k1).as_bytes();
    drop(v);
    for step in 0..50 {
        let (ea, eb) = (a.fork(), b.fork());
        append_tried(&mut Mirror::new(ea.clone(), eb.clone()), engine_geometry(geometry), &h1).unwrap();
        let ran = boot_on(&a, &b, geometry, &kp);
        assert_eq!((ran.result.unwrap().which, ran.result.unwrap().marked), (Which::Active, true), "step {step}");
        assert_eq!(ring(&a, &b, geometry), ring(&ea, &eb, geometry), "step {step}");
        assert_eq!(boot_on(&a, &b, geometry, &kp).result.unwrap().which, Which::Before, "step {step}");
        let mut v = open(&a, &b, geometry);
        v.activate_kernel(&h1, sign(&kp, &h1), 100 + step).unwrap();
    }
}

/// A page an append was torn on, in the middle of an erase block, is passed over: the mark takes the generation after and the page after, as the engine's append does, and both find it.
#[test]
fn the_mark_passes_over_a_torn_page() {
    let geometry = (2, 2);
    let (v, a, b, kp, k0, k1) = two_kernels(geometry);
    let h1 = *blake3::hash(&k1).as_bytes();
    let root = v.root().unwrap().clone();
    drop(v);
    let pages = engine_geometry(geometry).pages();
    let next = (root.r#gen + 1) & (pages - 1);
    assert!(next & 3 != 0, "the page after the newest entry is in the middle of its erase block");
    let mut torn = a.peek(root.r#gen & (pages - 1));
    torn[1 << 11..(1 << 11) + (1 << 6)].fill(0xFF);
    for halves in [[true, false], [false, true], [true, true]] {
        let (fa, fb) = (a.fork(), b.fork());
        if halves[0] {
            fa.poke(next, &torn);
        }
        if halves[1] {
            fb.poke(next, &torn);
        }
        let (ea, eb) = (fa.fork(), fb.fork());
        let engines = append_tried(&mut Mirror::new(ea.clone(), eb.clone()), engine_geometry(geometry), &h1).unwrap();
        assert_eq!(engines.r#gen, root.r#gen + 2);
        let ran = boot_on(&fa, &fb, geometry, &kp);
        assert_eq!((ran.result.unwrap().which, &ran.kernel, ran.result.unwrap().marked), (Which::Active, &k1, true));
        assert!(ran.seen.0.contains(&Event::Marked(root.r#gen + 2)));
        assert_eq!(ring(&fa, &fb, geometry), ring(&ea, &eb, geometry));
        let ran = boot_on(&fa, &fb, geometry, &kp);
        assert_eq!((ran.result.unwrap().which, &ran.kernel), (Which::Before, &k0));
        assert_eq!(read_root_mirrored(&mut Mirror::new(fa.clone(), fb.clone()), engine_geometry(geometry)).unwrap().unwrap(), engines);
    }
}

/// The two halves with the power cut at a chosen write: that write is dropped or torn, and every write and read after it fails.
struct Cut {
    halves: Halves,
    left: i64,
    tear: bool,
    dead: bool,
}

impl Blocks for Cut {
    fn half_blocks(&self) -> u64 {
        self.halves.half_blocks()
    }

    fn read(&mut self, half: Half, block: u64, into: &mut ferros_seedcore::Block) -> Result<(), Unread> {
        if self.dead {
            return Err(Unread);
        }
        self.halves.read(half, block, into)
    }
}

impl Writes for Cut {
    fn write(&mut self, half: Half, block: u64, from: &ferros_seedcore::Block) -> Result<(), Unwritten> {
        if self.dead {
            return Err(Unwritten);
        }
        if self.left == 0 {
            self.dead = true;
            if self.tear {
                let dev = if half == Half::Zero { &self.halves.a } else { &self.halves.b };
                let mut page = dev.peek(block);
                page[..1 << 11].copy_from_slice(&from[..1 << 11]);
                page[1 << 11..(1 << 11) + (1 << 6)].fill(0xFF);
                dev.poke(block, &page);
            }
            return Err(Unwritten);
        }
        self.left -= 1;
        self.halves.write(half, block, from)
    }

    fn flush(&mut self) -> Result<(), Unwritten> {
        if self.dead { Err(Unwritten) } else { Ok(()) }
    }
}

/// The power cut at every write of the seed's mark, the write in flight dropped or torn, in both geometries and at a page that begins an erase block and one that does not: the next boot finds a root entry and starts a kernel (the active one again where the mark did not land, the one before where it did), the mark it finds names the kernel tried and nothing else, and the engine opens the vault.
#[test]
fn a_power_cut_at_any_write_of_the_mark_leaves_a_vault_that_boots() {
    for geometry in [SMALLEST, (2, 2)] {
        // The second start is one append further on, so in the larger ring the mark's page moves along its erase block.
        for extra in 0..2 {
            let (mut v, a, b, kp, k0, k1) = two_kernels(geometry);
            let h1 = *blake3::hash(&k1).as_bytes();
            if extra == 1 {
                // An activation of the tried kernel is a root append: made here by marking a copy first.
                append_tried(&mut Mirror::new(a.clone(), b.clone()), engine_geometry(geometry), &h1).unwrap();
                drop(v);
                v = open(&a, &b, geometry);
                v.activate_kernel(&h1, sign(&kp, &h1), 80).unwrap();
            }
            let root = v.root().unwrap().clone();
            drop(v);
            let writes = boot_on(&a.fork(), &b.fork(), geometry, &kp).writes.len() as i64;
            assert!(writes >= 2);
            for tear in [false, true] {
                for cut in 0..writes {
                    let (fa, fb) = (a.fork(), b.fork());
                    let mut dev = Cut { halves: Halves::of(&fa, &fb), left: cut, tear, dead: false };
                    let mut scratch = Box::new(ferros_seedcore::Scratch::new());
                    let mut destination = vec![0u8; 1 << 20];
                    // The boot the power was cut in: whatever it answers, it never ran its kernel.
                    let _ = ferros_seedcore::boot(&mut dev, seed_geometry(geometry), Trust::Pinned(&kp.pk), &mut scratch, &mut destination, &mut ferros_seedcore::Unwatched);
                    assert!(dev.dead, "the cut at write {cut} of {writes} happened");
                    let found = read_root_mirrored(&mut Mirror::new(fa.clone(), fb.clone()), engine_geometry(geometry)).unwrap().unwrap();
                    assert!(found == root || (found.tried == Some(h1) && RootEntry { r#gen: root.r#gen, prev_hash: root.prev_hash, tried: root.tried, ..found.clone() } == root && found.r#gen > root.r#gen), "{geometry:?} extra {extra} tear {tear} cut {cut}: {found:?}");
                    // The next boot, power on.
                    let ran = boot_on(&fa, &fb, geometry, &kp);
                    let start = ran.result.unwrap_or_else(|h| panic!("{geometry:?} extra {extra} tear {tear} cut {cut}: the next boot halted: {h:?}"));
                    assert!((start.which, &ran.kernel) == (Which::Active, &k1) || (start.which, &ran.kernel) == (Which::Before, &k0));
                    // The boot after that starts the one before: the trial is recorded by now, whichever boot recorded it.
                    let ran = boot_on(&fa, &fb, geometry, &kp);
                    assert_eq!((ran.result.unwrap().which, &ran.kernel), (Which::Before, &k0), "{geometry:?} extra {extra} tear {tear} cut {cut}");
                    let v = open(&fa, &fb, geometry);
                    assert_eq!(v.try_once_mark(), TryOnceMark::Tried);
                }
            }
        }
    }
}

/// `Mark` is what the root entry says of the active kernel: a mark naming another kernel is no mark for this one.
#[test]
fn a_mark_naming_another_kernel_is_not_this_kernels() {
    let (v, a, b, kp, _k0, k1) = two_kernels(SMALLEST);
    drop(v);
    append_tried(&mut Mirror::new(a.clone(), b.clone()), engine_geometry(SMALLEST), &[5; 32]).unwrap();
    let ran = boot_on(&a, &b, SMALLEST, &kp);
    assert_eq!((ran.result.unwrap().which, &ran.kernel, ran.result.unwrap().marked), (Which::Active, &k1, true));
    assert_eq!(run(&a, &b, SMALLEST, &kp.pk, Mark::Untried).result.unwrap().which, Which::Before);
}
