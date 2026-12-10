//! The vault's census and the plaintext scan run against a real vault on the host: two ring files and a clips file laid out as the vault process's windows are, values sealed into the vault as the vault process seals them (ferros_store), and the same `engine` code the vault process runs.
//! The scan here reads the files themselves, with no help from the engine, as the vault process's scan reads its windows by block.
//! `cargo test -p ferros_census --features engine --test vault_host -- --nocapture` prints both documents' contents.

use ferros_census::engine::{classify, take, Seen, Tally};
use ferros_census::vault::{self, Area, Events, Found, ScanState, Tenant};
use ferros_store::{Domain, Nonces, Store};
use manifestus::{Block, BlockDev, DeletePolicy, Extents, FileDev, Mirror, Vault};
use std::path::{Path, PathBuf};

/// A ring's half of the window, the blocks the engine may use of it, and the clips area: small, the shapes the device's.
const HALF: u64 = 1 << 12;
const BOUND: u64 = 3 << 10;
const CLIPS: u64 = 1 << 10;

/// One ring as the vault process's `Half` is: a file of `HALF` blocks of which the engine is given `BOUND`.
struct Ring(FileDev);
impl BlockDev for Ring {
    fn block_count(&self) -> u64 {
        BOUND
    }
    fn max_blocks(&self) -> u64 {
        BOUND
    }
    fn read(&mut self, lba: u64, buf: &mut Block) -> manifestus::Result<()> {
        self.0.read(lba, buf)
    }
    fn write(&mut self, lba: u64, buf: &Block) -> manifestus::Result<()> {
        self.0.write(lba, buf)
    }
    fn flush(&mut self) -> manifestus::Result<()> {
        self.0.flush()
    }
}

struct Counter(u64);
impl Nonces for Counter {
    fn nonce(&mut self) -> [u8; 24] {
        self.0 += 1;
        let mut n = [0u8; 24];
        n[..8].copy_from_slice(&self.0.to_le_bytes());
        n
    }
}

/// Bytes that look like nothing: a hash's output stream.
fn noise(seed: u8, n: usize) -> Vec<u8> {
    let mut out = vec![0u8; n];
    blake3::Hasher::new().update(&[seed]).finalize_xof().fill(&mut out);
    out
}

fn dir() -> PathBuf {
    let d = std::env::temp_dir().join(format!("ferros-vault-census-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Every block of a file fed to the tally, as the vault process feeds its windows.
fn scan_file(t: &mut Tally, area: Area, path: &Path) {
    let bytes = std::fs::read(path).unwrap();
    assert_eq!(bytes.len() % 4096, 0);
    for (k, b) in bytes.chunks_exact(4096).enumerate() {
        assert!(t.feed(area, k as u64, b.try_into().unwrap()));
    }
}

#[test]
fn a_vault_on_the_host() {
    let d = dir();
    let (pa, pb, pc) = (d.join("ring-a"), d.join("ring-b"), d.join("clips"));
    let mirror = Mirror::new(Ring(FileDev::create(&pa, HALF).unwrap()), Ring(FileDev::create(&pb, HALF).unwrap()));
    let v = Vault::open(mirror, manifestus::HOST_RING_LOG2, 1, DeletePolicy::UnlinkOnly).unwrap();
    let mut store = Store::new(v, Counter(0), || 1);

    // Sealed values of two domains, small and large, one of them rewritten and one deleted so the tract holds dead blocks too.
    let (kist, settings) = (Domain { addr: [1; 32], seal: [2; 32] }, Domain { addr: [3; 32], seal: [4; 32] });
    store.put(&settings, b"theme", b"dark").unwrap();
    store.put(&kist, b"capsule", &noise(1, 3 << 20)).unwrap();
    store.put(&kist, b"notes", &noise(2, 70_000)).unwrap();
    store.put(&kist, b"notes", &noise(3, 90_000)).unwrap();
    store.put(&settings, b"gone", &noise(4, 200_000)).unwrap();
    assert!(store.delete(&settings, b"gone").unwrap());
    // A value a VSF document in the clear, sealed by the store like any other: its ciphertext must not be named.
    let clear = vault::build(&vault::VaultCensus::default(), 1).unwrap();
    store.put(&kist, b"document", &clear).unwrap();

    // The clips area: two extents of one domain and one of another, the table kept by the engine as the vault process keeps it.
    let mut table = Extents::new(CLIPS);
    let owner = |dom: &Domain| *blake3::hash(&dom.addr).as_bytes();
    let first = table.reserve([10; 32], owner(&kist), 300, 1).unwrap();
    let second = table.reserve([11; 32], owner(&settings), 100, 1).unwrap();
    let third = table.reserve([12; 32], owner(&kist), 50, 1).unwrap();
    table.store(store.engine(), 1).unwrap();
    // The clips' bytes: the first a clip that starts with a VSF document in the clear, the second noise, the third never written.
    let mut clips = vec![0u8; (CLIPS as usize) << 12];
    let at = |e: &manifestus::Extent| (e.first as usize) << 12;
    clips[at(&first)..at(&first) + clear.len()].copy_from_slice(&clear);
    let body = noise(5, 20 << 12);
    clips[at(&first) + 4096..at(&first) + 4096 + body.len()].copy_from_slice(&body);
    let body = noise(6, 100 << 12);
    clips[at(&second)..at(&second) + body.len()].copy_from_slice(&body);
    let _ = third;
    std::fs::write(&pc, &clips).unwrap();

    // One thing no part of the vault process does, to show the scan names it: a value put into the engine in the clear.
    store.engine().put(&[0xEE; 32], &clear, 1).unwrap();

    // The census, from the engine's bookkeeping alone.
    let events = Events { retried: 0, relocated: 0, averted: 0, reaps: 0 };
    let c = take(store.engine(), HALF, CLIPS, Some(&table), events).unwrap();
    let doc = vault::build(&c, 1).unwrap();
    assert_eq!(vault::parse(&doc).as_ref(), Some(&c));
    let stats = store.engine().engine_stats();
    println!("the census: a document of {} bytes, {} runs", doc.len(), c.runs.len());
    println!("  block {} B, generation {}, copies {}, settled {}", c.block, c.generation, c.copies, c.settled);
    println!("  a tract of {} blocks: plow {}, reap {}, {} live (the engine's count), {} held", c.tract, c.plow, c.reap, c.live, c.plow - c.reap);
    println!("  capacity {} blocks ({} B), free {} blocks", c.capacity(), c.capacity() * c.block, c.free());
    for (area, n) in &c.areas {
        println!("  area {:?}: {} blocks", area, n);
    }
    for (tenant, who, n) in c.tenants() {
        println!("  tenant {:?}{}: {} blocks", tenant, who.map(|o| format!(" of owner {} (G#{:02X}{:02X}..)", o, c.owners[o as usize][0], c.owners[o as usize][1])).unwrap_or_default(), n);
    }
    let mut at = 0;
    for r in &c.runs {
        let (area, k) = c.place(at).unwrap();
        println!("  run {:?} from {}: {} blocks {:?}{}", area, k, r.blocks, r.tenant, r.owner.map(|o| format!(" owner {o}")).unwrap_or_default());
        at += r.blocks;
    }
    // The tenants come to the capacity, and the runs cover every block once.
    assert_eq!(c.capacity(), 2 * HALF + CLIPS);
    assert_eq!(c.tenants().iter().map(|t| t.2).sum::<u64>(), c.capacity());
    assert_eq!(at, c.capacity());
    assert_eq!(c.copies, 2);
    assert_eq!(c.count(Tenant::Spine, None), 2 * 256);
    assert_eq!(c.count(Tenant::Held, None), 2 * (stats.plow - stats.reap));
    assert_eq!(c.count(Tenant::Ungrown, None), 2 * (HALF - BOUND));
    assert_eq!(c.count(Tenant::Clip, None), 450);
    assert_eq!(c.owners, vec![owner(&kist), owner(&settings)]);
    assert_eq!(c.count(Tenant::Clip, Some(0)), 350);
    assert_eq!(c.count(Tenant::Clip, Some(1)), 100);
    assert_eq!(c.count(Tenant::ClipFree, None), CLIPS - 450);
    // The engine's live blocks are among the held ones, and some held blocks are dead (a value was rewritten, one deleted).
    assert!(c.live < stats.plow - stats.reap, "{} live of {} held", c.live, stats.plow - stats.reap);
    // A table that did not read: the clips area is its own honest tenant.
    let unread = take(store.engine(), HALF, CLIPS, None, events).unwrap();
    assert_eq!(unread.count(Tenant::Unread, None), CLIPS);
    assert_eq!(vault::parse(&vault::build(&unread, 1).unwrap()), Some(unread));

    // The scan: every block of the three files, read from the files.
    drop(store);
    let mut t = Tally::new(c.capacity(), 100);
    scan_file(&mut t, Area::RingA, &pa);
    scan_file(&mut t, Area::RingB, &pb);
    scan_file(&mut t, Area::Clips, &pc);
    t.end(200);
    let s = t.scan;
    let sdoc = vault::build_scan(&s, 1).unwrap();
    assert_eq!(vault::parse_scan(&sdoc).as_ref(), Some(&s));
    println!("the scan: a document of {} bytes; state {:?}, {} of {} blocks read", sdoc.len(), s.state, s.read, s.total);
    println!("  {} all zeros, {} not VSF-headed, {} the engine's sealed blocks, {} named in {} finds", s.zero, s.opaque, s.sealed, s.named(), s.found.len());
    for f in &s.found {
        println!("  found {:?} in {:?} at block {}: {} blocks{}", f.kind, f.area, f.first, f.blocks, f.key.map(|k| format!(", key G#{:02X}{:02X}..", k[0], k[1])).unwrap_or_default());
    }
    assert_eq!(s.state, ScanState::Done);
    assert_eq!(s.read, c.capacity());
    assert_eq!(s.zero + s.opaque + s.sealed + s.named(), s.read);
    // Named: the value put in the clear and the engine's table, alike in both rings; and the clip's first block.
    let of = |area: Area, kind: Found| s.found.iter().filter(|f| f.area == area && f.kind == kind).map(|f| (f.first, f.blocks, f.key)).collect::<Vec<_>>();
    assert_eq!(of(Area::RingA, Found::Value), of(Area::RingB, Found::Value));
    assert_eq!(of(Area::RingA, Found::Table), of(Area::RingB, Found::Table));
    assert_eq!(of(Area::RingA, Found::Value).len(), 1);
    assert_eq!(of(Area::RingA, Found::Value)[0].2, Some([0xEE; 32]));
    assert_eq!(of(Area::RingA, Found::Table).len(), 1);
    assert_eq!(of(Area::Clips, Found::Bare), vec![(first.first, 1, None)]);
    assert_eq!(s.found.len(), 5);
    // Nothing sealed by the store was named: its blocks are the engine's sealed blocks, in both rings alike, every held block of the tract and the spine's entries.
    assert!(s.sealed >= 2 * c.live, "{} sealed, {} live a ring", s.sealed, c.live);
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn what_a_block_is() {
    let zero = [0u8; 4096];
    assert_eq!(classify(&zero), Seen::Zero);
    let mut b = zero;
    b[4095] = 1;
    assert_eq!(classify(&b), Seen::Opaque);
    let mut b: Block = noise(7, 4096).try_into().unwrap();
    assert_eq!(classify(&b), Seen::Opaque);
    // The magic over noise: no seal of the engine's.
    b[..4].copy_from_slice(&manifestus::ring::MAGIC);
    assert_eq!(classify(&b), Seen::Bare);
    // A whole VSF document in the clear is not the engine's block either: its header does not begin with the body's hash.
    let doc = vault::build(&vault::VaultCensus::default(), 1).unwrap();
    let mut b = zero;
    b[..doc.len()].copy_from_slice(&doc);
    assert_eq!(classify(&b), Seen::Bare);
    // The magic alone and zeros after it.
    let mut b = zero;
    b[..4].copy_from_slice(&manifestus::ring::MAGIC);
    assert_eq!(classify(&b), Seen::Bare);
}

#[test]
fn finds_join_and_part() {
    let mut bare = [0u8; 4096];
    bare[..4].copy_from_slice(&manifestus::ring::MAGIC);
    let zero = [0u8; 4096];
    let mut t = Tally::new(8, 1);
    for (area, at, b) in [(Area::RingA, 0, &bare), (Area::RingA, 1, &bare), (Area::RingA, 2, &zero), (Area::RingA, 3, &bare), (Area::RingB, 0, &bare), (Area::RingB, 1, &bare), (Area::Clips, 0, &bare)] {
        assert!(t.feed(area, at, b));
    }
    // Neighbours in one area join; a gap, and another area, part them.
    assert_eq!(t.scan.found.iter().map(|f| (f.area, f.first, f.blocks)).collect::<Vec<_>>(), vec![(Area::RingA, 0, 2), (Area::RingA, 3, 1), (Area::RingB, 0, 2), (Area::Clips, 0, 1)]);
    assert_eq!((t.scan.read, t.scan.zero, t.scan.named()), (7, 1, 6));
    // Ended a block short: failed where it stands, and its document still reads.
    t.end(2);
    assert_eq!(t.scan.state, ScanState::Failed);
    assert_eq!(vault::parse_scan(&vault::build_scan(&t.scan, 3).unwrap()), Some(t.scan));
}
