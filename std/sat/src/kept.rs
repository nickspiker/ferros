//! What the puck keeps in its own vault domain of what it fetched (owner, 2026-12-29: "we should keep those on disk. Killswitch ready and all.").
//! Until then every block lived in memory alone, and each start of the puck fetched its whole day again.
//!
//! - **A block** is kept under its address, the BLAKE3 of its document (ferros_sys `store_set_addr_at`): the hash a face's spans name it by, so a block held is found with no name made of it. It is written as it is fetched, once its bytes are what the hash says, and read back the same way: a block that is not is removed and fetched again.
//! - **A face's spans** are kept under `spans.` and the list's own name, as the library's document (`Spans::document`), cut to the cells whose blocks are held: what a start with no network plays from. The server's word comes first when it answers; what was kept from before its oldest span goes in front (`Spans::after`).
//! - **Aging** (owner: "Aging out, yes, mark free"; "keep that 48h+"): a span older than `KEEP_S` before the newest span of any list goes from its list, and a block no list names any more is removed from the vault. So a picture not looked at ages out against the one that is.
//! - Only what was fetched is kept, and only the shown picture's day is fetched (owner: "Just the single view, users rarely switch").
//!
//! Two threads fetch (the stills' and the day's): the lists and the addresses held are behind one lock, never held across a fetch.

use ferros_sat::{seconds, Picture, Span, Spans, Want};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

/// How long before the newest span a span is kept, seconds: 2^18, a little over three days, the first power of two past the owner's "48h+".
const KEEP_S: f64 = (1u32 << 18) as f64;
/// What a kept list's key begins with, in front of the list's own name.
const LIST: &[u8] = b"spans.";

/// One face's spans as held: its key in the domain, what it is of, the spans (the server's whole word while this run has it, else what was kept), and whether the vault's copy is behind.
struct List {
    key: Vec<u8>,
    bird: usize,
    face: usize,
    picture: Picture,
    spans: Spans,
    behind: bool,
}

/// The lists, the addresses of the blocks held (sorted), whether the vault has been read yet, and whether a look for blocks no list names is due.
struct Kept {
    lists: Vec<List>,
    held: Vec<[u8; 32]>,
    read: bool,
    sweep: bool,
}

static KEPT: Mutex<Kept> = Mutex::new(Kept { lists: Vec::new(), held: Vec::new(), read: false, sweep: true });
/// The puck's domain grant, set once at the start.
static DOMAIN: AtomicU64 = AtomicU64::new(0);
/// Counted since the last `tally`: blocks read from the vault and their bytes, blocks written and their bytes and microseconds, blocks removed, lists written and their bytes, and the microseconds the blocks' reads took, and those the settles took.
static TALLY: [AtomicU64; 10] = [const { AtomicU64::new(0) }; 10];

/// The domain everything here is kept in.
pub fn start(domain: u64) {
    DOMAIN.store(domain, Ordering::Release);
}

/// What was counted since the last call, as one line's worth for the console.
pub fn tally() -> String {
    let t: Vec<u64> = TALLY.iter().map(|c| c.swap(0, Ordering::AcqRel)).collect();
    format!("A#{} blocks of A#{} bytes from the vault in A#{} ms; A#{} of A#{} bytes written to it in A#{} ms; A#{} removed; A#{} lists of A#{} bytes written, the settles A#{} ms", t[0], t[1], t[8] / 1000, t[2], t[3], t[4] / 1000, t[5], t[6], t[7], t[9] / 1000)
}

/// A whole value from the vault, read a transfer at a time: `at(offset, buf)` is the vault's read, which answers the value's whole length whatever it copies.
fn whole(at: impl Fn(usize, &mut [u8]) -> Option<usize>) -> Option<Vec<u8>> {
    let mut probe = [0u8; 1];
    let total = at(0, &mut probe)?;
    let mut value = vec![0u8; total];
    let mut offset = 0;
    for piece in value.chunks_mut(ferros_sys::STORE_MAX) {
        // The value changed between two reads (another writer): not read.
        if at(offset, piece)? != total {
            return None;
        }
        offset += piece.len();
    }
    Some(value)
}

/// A whole value to the vault in pieces of one transfer, the last one committing it: `put(offset, piece, more)` is the vault's write.
fn pieces(value: &[u8], put: impl Fn(usize, &[u8], bool) -> bool) -> bool {
    let n = value.len().div_ceil(ferros_sys::STORE_MAX);
    value.chunks(ferros_sys::STORE_MAX).enumerate().all(|(i, piece)| put(i * ferros_sys::STORE_MAX, piece, i + 1 < n))
}

/// The vault's lists and addresses, read once: every key under `spans.` that is a spans document, and every address held.
fn read(kept: &mut Kept, domain: u64) {
    if kept.read {
        return;
    }
    kept.read = true;
    // The keys come one a line, as the kernel lists a scope (ferros_sys `store_keys`).
    let mut listing = Vec::new();
    let mut buf = [0u8; 1 << 12];
    while let Some(total) = ferros_sys::store_keys(domain, listing.len(), &mut buf) {
        // WHY the test: the listing's length is the kernel's word at each call, and one that is not past what is read ends the read (all of it is in, or keys went meanwhile); the subtraction below would otherwise pass nothing.
        if total <= listing.len() {
            break;
        }
        // WHY the lesser: the kernel answers the listing's whole length, and copies what of it is left from the offset into a buffer of 2^12 bytes.
        let n = (total - listing.len()).min(buf.len());
        listing.extend_from_slice(&buf[..n]);
    }
    for key in listing.split(|b| *b == b'\n').filter(|k| k.starts_with(LIST)) {
        let Some((bird, face, picture, spans)) = whole(|at, buf| ferros_sys::store_get_at(domain, key, at, buf)).and_then(|doc| Spans::read(&doc)) else { continue };
        kept.lists.push(List { key: key.to_vec(), bird, face, picture, spans, behind: false });
    }
    let mut addrs = Vec::new();
    let mut buf = vec![0u8; 1 << 12];
    while let Some(total) = ferros_sys::store_addrs(domain, addrs.len(), &mut buf) {
        // WHY the test and the lesser: as the keys' listing above.
        if total <= addrs.len() {
            break;
        }
        let n = (total - addrs.len()).min(buf.len());
        addrs.extend_from_slice(&buf[..n]);
    }
    kept.held = addrs.chunks_exact(32).map(|a| a.try_into().unwrap()).collect();
    kept.held.sort();
    println!("sat: kept in the vault: A#{} blocks, A#{} faces' spans", kept.held.len(), kept.lists.len());
}

/// What a fetch wants, from the vault where it is held and from `net` where it is not, kept as it comes.
/// A block: the vault's when it is held and is what its hash says, else the network's, written once it is.
/// A face's spans: the network's word, taken into the list held; with no answer, what is kept.
pub fn get(want: &Want, net: &mut dyn FnMut(&Want) -> Option<Vec<u8>>) -> Option<Vec<u8>> {
    let domain = DOMAIN.load(Ordering::Acquire);
    match want {
        Want::Block(hash) => {
            let hash: &[u8; 32] = hash;
            let held = {
                let mut kept = KEPT.lock().unwrap();
                read(&mut kept, domain);
                kept.held.binary_search(hash).is_ok()
            };
            if held {
                let began = std::time::Instant::now();
                match whole(|at, buf| ferros_sys::store_get_addr_at(domain, hash, at, buf)) {
                    Some(b) if blake3::hash(&b).as_bytes() == hash => {
                        TALLY[8].fetch_add(began.elapsed().as_micros() as u64, Ordering::Relaxed);
                        TALLY[0].fetch_add(1, Ordering::Relaxed);
                        TALLY[1].fetch_add(b.len() as u64, Ordering::Relaxed);
                        return Some(b);
                    }
                    // Not read, or not what was written: it goes, and the network is asked.
                    _ => {
                        println!("sat: a block held in the vault did not read back as itself: removed, and fetched again");
                        let _ = ferros_sys::store_delete_addr(domain, hash);
                        let mut kept = KEPT.lock().unwrap();
                        if let Ok(i) = kept.held.binary_search(hash) {
                            kept.held.remove(i);
                        }
                    }
                }
            }
            // Fetched and waiting on its write: the writer's copy, no second fetch.
            if let Some(b) = WAITING.lock().unwrap().iter().find(|(h, _)| h == hash).map(|(_, b)| b.clone()) {
                return Some(b.to_vec());
            }
            let b = net(want)?;
            // Only a block that is what the spans said is kept: anything else is the caller's to refuse, and is not written.
            if blake3::hash(&b).as_bytes() == hash {
                match writer_queue() {
                    Some(to) => {
                        WAITING.lock().unwrap().push((*hash, std::sync::Arc::new(b.clone())));
                        // The writer lives as long as the puck: a send cannot fail while its thread runs.
                        let _ = to.send(Job::Block(*hash));
                    }
                    // No thread for the writer: written here, as before it was one.
                    None => write(domain, hash, &b),
                }
            }
            Some(b)
        }
        Want::List { bird, face, picture } => {
            let got = net(want);
            let server = got.as_ref().and_then(|doc| Spans::parse(doc, *bird, *face, *picture));
            let mut kept = KEPT.lock().unwrap();
            read(&mut kept, domain);
            let at = kept.lists.iter().position(|l| (l.bird, l.face, l.picture) == (*bird, *face, *picture));
            match (server, at) {
                (Some(server), Some(at)) => {
                    let list = &mut kept.lists[at];
                    // Taken out to be merged and compared: the clone is of one face's spans, a few thousand cells.
                    let before = core::mem::replace(&mut list.spans, Spans { spans: Vec::new() });
                    let was = Spans { spans: before.spans.iter().map(|s| Span { start: s.start.clone(), cells: s.cells.clone() }).collect() };
                    list.spans = server.after(before);
                    // The same word as before changes nothing in the vault: no list written again, no look for blocks to remove.
                    if list.spans != was {
                        list.behind = true;
                        kept.sweep = true;
                    }
                    got
                }
                (Some(server), None) => {
                    let mut key = LIST.to_vec();
                    key.extend_from_slice(ferros_sat::list_name(*bird, *face, *picture).as_bytes());
                    kept.lists.push(List { key, bird: *bird, face: *face, picture: *picture, spans: server, behind: true });
                    got
                }
                // No answer, or not this face's spans: what is kept, as its document.
                (None, Some(at)) => kept.lists[at].spans.document(*bird, *face, *picture),
                (None, None) => None,
            }
        }
    }
}

/// The blocks fetched and not yet written, each with its bytes, in the order they came: read from here until the vault has them.
static WAITING: Mutex<Vec<([u8; 32], std::sync::Arc<Vec<u8>>)>> = Mutex::new(Vec::new());
/// The writer's queue, made at the first block fetched; None where its thread could not be made.
static WRITER: std::sync::OnceLock<Option<std::sync::mpsc::Sender<Job>>> = std::sync::OnceLock::new();
/// The settles asked of the writer and not yet reached in its queue: one that finds another behind it leaves the work to that one.
static SETTLES: AtomicU64 = AtomicU64::new(0);

/// What the writer is given, in order: a block fetched to write, or the lists to bring level once the blocks before it are written.
enum Job {
    Block([u8; 32]),
    Settle,
}

/// The writer's queue, its thread made at the first call.
fn writer_queue() -> Option<&'static std::sync::mpsc::Sender<Job>> {
    WRITER
        .get_or_init(|| {
            let (to, from) = std::sync::mpsc::channel::<Job>();
            std::thread::Builder::new().name("sat-write".into()).spawn(move || writer(from)).ok().map(|_| to)
        })
        .as_ref()
}

/// The vault brought level with what is held (`settle_now`), by the writer once the blocks fetched before this call are written: the caller does not wait on the vault (2026-12-31).
/// Until then the stills' and the day's threads settled themselves: read on the Pro that day, a still fetched in 3.4 s reached the glass 31.5 s later, its settle waiting on the vault, and a day's settles came to 49.6 s of its 52 s.
pub fn settle() {
    match writer_queue() {
        Some(to) => {
            SETTLES.fetch_add(1, Ordering::AcqRel);
            let _ = to.send(Job::Settle);
        }
        // No thread for the writer: done here.
        None => settle_now(),
    }
}

/// A block written to the vault under its hash, counted, and told to the lists that name it.
fn write(domain: u64, hash: &[u8; 32], b: &[u8]) {
    let began = std::time::Instant::now();
    if pieces(b, |at, piece, more| ferros_sys::store_set_addr_at(domain, hash, at, piece, more)) {
        TALLY[2].fetch_add(1, Ordering::Relaxed);
        TALLY[3].fetch_add(b.len() as u64, Ordering::Relaxed);
        TALLY[4].fetch_add(began.elapsed().as_micros() as u64, Ordering::Relaxed);
        let mut kept = KEPT.lock().unwrap();
        if let Err(i) = kept.held.binary_search(hash) {
            kept.held.insert(i, *hash);
        }
        // Every list that names it now has a block more to say it holds.
        for list in kept.lists.iter_mut().filter(|l| l.spans.spans.iter().any(|s| s.cells.iter().any(|(_, h)| h == hash))) {
            list.behind = true;
        }
    }
}

/// The blocks' writes, on a thread of their own, in the order they were fetched (2026-12-30).
/// Until then a block was written where it was fetched, and the fetch waited on the vault: read on the Pro that day, 105 blocks of 17.5 MB took 65 s to write where 255 of 34 MB took 2.4 s to read, and a day from the network took 84 s.
/// A block waits in memory from its fetch to its write, read from there meanwhile; the lists are brought level where a caller asked (`settle`), after the blocks queued before the ask, so they name what was just written.
fn writer(from: std::sync::mpsc::Receiver<Job>) {
    let domain = DOMAIN.load(Ordering::Acquire);
    while let Ok(job) = from.recv() {
        match job {
            Job::Block(hash) => {
                let b = WAITING.lock().unwrap().iter().find(|(h, _)| *h == hash).map(|(_, b)| b.clone());
                if let Some(b) = b {
                    write(domain, &hash, &b);
                    WAITING.lock().unwrap().retain(|(h, _)| *h != hash);
                }
            }
            // The last ask in the queue does the work: one with another behind it would write lists that one writes again.
            Job::Settle => {
                if SETTLES.fetch_sub(1, Ordering::AcqRel) == 1 {
                    settle_now();
                }
            }
        }
    }
}

/// How many blocks are fetched at once (owner, 2026-12-30, of a first fill with nothing kept: "Several at once, yes plz"): 2^2, each on a thread of its own for the fetch's length, Mahere's HTTP client giving each a connection.
const AT_ONCE: usize = 1 << 2;

/// The blocks of `hashes` that are not held, fetched from `base` several at once and kept as they come (`get`, each on its own thread with its own fetch): what one entry of the day needs, brought before it is gathered, so the gather reads them from the vault.
/// Until then they came one after another on one connection, about two a second (the Pro, 2026-12-30: a day on an empty vault still filling after 22 minutes). The network's bytes fetched.
pub fn warm(hashes: &[[u8; 32]], base: &str) -> usize {
    let domain = DOMAIN.load(Ordering::Acquire);
    let lacking: Vec<[u8; 32]> = {
        let mut kept = KEPT.lock().unwrap();
        read(&mut kept, domain);
        let waiting = WAITING.lock().unwrap();
        hashes.iter().filter(|h| kept.held.binary_search(h).is_err() && !waiting.iter().any(|(w, _)| w == *h)).copied().collect()
    };
    // One to fetch is the gather's own fetch: no thread for it.
    if lacking.len() < 2 {
        return 0;
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let bytes = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|s| {
        // WHY the lesser: no more threads than blocks to fetch.
        for _ in 0..AT_ONCE.min(lacking.len()) {
            s.spawn(|| {
                let mut net = ferros_sat::source(base);
                // Each thread takes the next block nobody has taken, until none is left.
                while let Some(hash) = lacking.get(next.fetch_add(1, Ordering::AcqRel)) {
                    let _ = get(&Want::Block(hash), &mut |want: &Want| {
                        let b = net(want);
                        bytes.fetch_add(b.as_ref().map_or(0, Vec::len), Ordering::Relaxed);
                        b
                    });
                }
            });
        }
    });
    bytes.load(Ordering::Acquire)
}

/// One `settle` at a time: two would write one list's pieces in between each other.
static SETTLING: Mutex<()> = Mutex::new(());

/// The vault brought level with what is held: spans past `KEEP_S` dropped, each list that is behind written again (cut to the cells whose blocks are held), and the blocks no list names removed.
/// Called after each entry gathered, so a puck stopped at any moment has lost one entry's blocks at most: a block written whose list was not is one no list names, and goes at the next look.
/// What to write and what to remove is worked out under the lists' lock; the vault's writes and removals are made with it let go (2026-12-31).
/// Until then the lock was held across them, and a fetch waited on it: read on the Pro that day, a still of 20 fetches took 24.6 s while the network's own line gave 8 fetches in 21 s at 0.1 s to the first byte, the writer's thread settling after each block it wrote.
/// A block removed here while another thread fetches it again is written and then removed: the next read of it finds it gone and fetches it (`get`), so nothing wrong is ever read.
fn settle_now() {
    let domain = DOMAIN.load(Ordering::Acquire);
    let _one = SETTLING.lock().unwrap();
    let began = std::time::Instant::now();
    // Each list behind: its key and its document, None for a list with nothing left to say (its key is removed).
    let mut writes: Vec<(Vec<u8>, Option<Vec<u8>>)> = Vec::new();
    let mut removes: Vec<[u8; 32]> = Vec::new();
    {
        let mut kept = KEPT.lock().unwrap();
        if !kept.read {
            return;
        }
        let kept = &mut *kept;
        // The newest span of any list: what every list ages against.
        let newest = kept.lists.iter().filter_map(|l| l.spans.spans.last().map(|s| seconds(&s.start))).fold(f64::MIN, |a, t| if t > a { t } else { a });
        for list in &mut kept.lists {
            let before = list.spans.spans.len();
            list.spans.spans.retain(|s| seconds(&s.start) >= newest - KEEP_S);
            if list.spans.spans.len() != before {
                list.behind = true;
                kept.sweep = true;
            }
        }
        for list in kept.lists.iter_mut().filter(|l| l.behind) {
            let cut = Spans { spans: list.spans.spans.iter().map(|s| Span { start: s.start.clone(), cells: s.cells.iter().filter(|(_, h)| kept.held.binary_search(h).is_ok()).cloned().collect() }).filter(|s| !s.cells.is_empty()).collect() };
            // Taken as written here; a write the vault refuses puts it behind again below.
            list.behind = false;
            if cut.spans.is_empty() {
                writes.push((list.key.clone(), None));
            } else if let Some(doc) = cut.document(list.bird, list.face, list.picture) {
                writes.push((list.key.clone(), Some(doc)));
            } else {
                list.behind = true;
            }
        }
        if kept.sweep {
            kept.sweep = false;
            let mut named: Vec<&[u8; 32]> = kept.lists.iter().flat_map(|l| l.spans.spans.iter().flat_map(|s| s.cells.iter().map(|(_, h)| h))).collect();
            named.sort();
            removes = kept.held.iter().filter(|h| named.binary_search(h).is_err()).copied().collect();
            drop(named);
            kept.held.retain(|h| removes.binary_search(h).is_err());
        }
    }
    let mut refused: Vec<Vec<u8>> = Vec::new();
    for (key, doc) in &writes {
        let ok = match doc {
            None => ferros_sys::store_delete(domain, key).is_some(),
            Some(doc) => {
                TALLY[6].fetch_add(1, Ordering::Relaxed);
                TALLY[7].fetch_add(doc.len() as u64, Ordering::Relaxed);
                pieces(doc, |at, piece, more| ferros_sys::store_set_at(domain, key, at, piece, more))
            }
        };
        if !ok {
            refused.push(key.clone());
        }
    }
    for h in &removes {
        let _ = ferros_sys::store_delete_addr(domain, h);
    }
    TALLY[5].fetch_add(removes.len() as u64, Ordering::Relaxed);
    let mut kept = KEPT.lock().unwrap();
    // A write the vault refused stays behind, and is tried at the next call.
    for list in kept.lists.iter_mut().filter(|l| refused.contains(&l.key)) {
        list.behind = true;
    }
    // A list with no span left is of nothing: forgotten here too, its key removed above.
    kept.lists.retain(|l| !l.spans.spans.is_empty() || l.behind);
    TALLY[9].fetch_add(began.elapsed().as_micros() as u64, Ordering::Relaxed);
}
