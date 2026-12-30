//! The stower as the map's Deck page knows it (payloads/kists, its `kists` endpoint; docs/KISTS.md "The stower"): the directory's kists, and each stow, update, unstow and restore under way with its stage and bytes. Read on a thread of its own each time the stower's doorbell rings (op 0), never on a timer; the main loop takes a copy (`take`).

use alloc::string::String;
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::fmt::Write;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use ferros_sys::{cap, freq, now, sleep_until, ERR};

use crate::{say, tr, Line, S_STOWER};
use ferros_lang::{Msg, Say};

/// A job's stages and why one failed, as the stower counts them (payloads/kists `STAGE_*`, `WHY_*`).
pub const QUEUED: u8 = 0;
pub const FETCHING: u8 = 1;
pub const SIGNATURE: u8 = 2;
pub const CODE: u8 = 3;
pub const SEALING: u8 = 4;
pub const STORING: u8 = 5;
pub const DONE: u8 = 6;
pub const FAILED: u8 = 7;
/// An offer to stow, checked and waiting on the person's Stow or Cancel (payloads/kists `STAGE_ASKING`): neither under way nor finished.
pub const ASKING: u8 = 8;
pub const KIND_STOW: u8 = 0;
pub const KIND_UNSTOW: u8 = 1;
/// A restore: a capsule the person's list names that this device lacks, brought back (docs/KISTS.md "Restoring from the web").
pub const KIND_RESTORE: u8 = 2;
/// A kist offered over USB to stow (docs/KISTS.md "Stowing").
pub const KIND_OFFER: u8 = 3;
/// A clear: what a stowed kist or puck kept for itself erased, the kist left stowed (payloads/kists op 11; docs/KISTS.md "The unstow sheet").
pub const KIND_CLEAR: u8 = 4;

/// A kist offered over USB, checked and waiting on the person (the stower's op 6): what the Kists page shows above everything, with Stow and Cancel.
#[derive(Clone)]
pub struct Offer {
    pub capsule: [u8; 32],
    pub size: u64,
    /// Native, unchecked machine code: a development build stows it, and the page says so plainly.
    pub native: bool,
    pub developer: [u8; 32],
    pub version: ferros_kist::Version,
    pub name: String,
    /// The developer's name as the capsule gives it (empty when it gives none: the page shows the key's first bytes).
    pub developer_name: String,
    /// Each right it declares and the developer's reason, in its slot order.
    pub wants: Vec<(u8, String)>,
}

/// One stow, update, unstow or restore.
#[derive(Clone)]
pub struct Job {
    pub kind: u8,
    pub stage: u8,
    pub why: u8,
    pub capsule: [u8; 32],
    pub got: u64,
    pub total: u64,
    pub name: String,
    /// For a kist refused as signed by another key than its developer's other kists (why 17): that developer, as the person's pin names them.
    pub who: String,
    /// The thing it brings, as the stower says (its op 0's last trailer, docs/KISTS.md "The loading pie"): its kind and its `ht`; None from a stower that sends none, or while it does not know yet (all-zero).
    pub thing: Option<(ferros_thing::Hi, ferros_thing::Ht)>,
    /// Its three stages' shares as the stower reports them, with `thing`; None from a stower that sends none (the map works them out from the stage, `pie`).
    pub shares: Option<ferros_glow::pie::Shares>,
}

/// One kist the directory lists.
#[derive(Clone)]
pub struct Row {
    pub capsule: [u8; 32],
    pub developer: [u8; 32],
    pub option: [u8; 32],
    pub size: u64,
    /// As its capsule's signed declaration writes it (leading zeros and all): shown and compared by its significant parts (ferros_kist `Version`, `write_version`).
    pub version: ferros_kist::Version,
    /// Its channel (`ferros_kist::channel`: release or development), as its developer signed it; which of a kist's two is offered is ferros_kist `update_of`'s.
    pub channel: u8,
    pub name: String,
    pub about: String,
    /// Its icon by its content identity, as its developer's signed entry names it (owner, 2026-12-29); None for an entry that names none. Decoded, it lies in `kists.` under this `hp` once the stower has brought it.
    pub icon: Option<ferros_thing::Hp>,
}

/// The stower's state: whether it answered at all, the directory (0 not read, 1 reading, 2 read, 3 not reachable; its signature checked or not), its rows and the jobs.
#[derive(Clone, Default)]
pub struct Stower {
    pub here: bool,
    pub dir_state: u8,
    pub dir_checked: bool,
    /// The stower's directory generation (op 0's last word): the rows are read again whenever it moves.
    pub dir_gen: u32,
    pub dir: Vec<Row>,
    pub jobs: Vec<Job>,
    /// The offer waiting on the person, if one is.
    pub offer: Option<Offer>,
    /// The stower's deck generation (op 0's last word, after the jobs' trailer): the missing capsules and the icon index are read again whenever it moves. 0 from a stower that sends none.
    pub deck_gen: u32,
    /// The capsules the person's list names that this device lacks (the stower's op 10): each one's circle is not ready, in the not-loaded look until a job brings it (docs/KISTS.md "The loading pie and the not-loaded look"). Empty from a stower without the op.
    pub missing: Vec<[u8; 32]>,
}

impl Stower {
    /// The latest job for `capsule` when it is a restore that failed: its kist is not on this device, and the stower said why (`words`).
    pub fn restore_failed(&self, capsule: &[u8; 32]) -> Option<&Job> {
        self.job_for(capsule).filter(|j| j.kind == KIND_RESTORE && j.stage == FAILED)
    }

    /// The latest job for a capsule.
    pub fn job_for(&self, capsule: &[u8; 32]) -> Option<&Job> {
        self.jobs.iter().rev().find(|j| j.capsule == *capsule)
    }

    /// A word for the finished jobs: it moves when one more finishes, so the map reads the person's list and its circles again.
    pub fn finished(&self) -> u64 {
        self.jobs.iter().filter(|j| j.stage == DONE).fold(0u64, |a, j| a.wrapping_mul(31).wrapping_add(u64::from_le_bytes(j.capsule[..8].try_into().unwrap()) ^ j.kind as u64))
    }
}

struct Snap(UnsafeCell<Option<Stower>>, AtomicBool);
unsafe impl Sync for Snap {}
static SNAP: Snap = Snap(UnsafeCell::new(None), AtomicBool::new(false));
/// Moved on each time the watcher publishes.
static SEQ: AtomicU32 = AtomicU32::new(0);

fn with<R>(f: impl FnOnce(&mut Option<Stower>) -> R) -> R {
    while SNAP.1.swap(true, Ordering::Acquire) {
        core::hint::spin_loop();
    }
    let r = f(unsafe { &mut *SNAP.0.get() });
    SNAP.1.store(false, Ordering::Release);
    r
}

/// The copy the watcher last published, when it moved from `seen`.
pub fn take(seen: u32) -> Option<(u32, Stower)> {
    let s = SEQ.load(Ordering::Acquire);
    if s == seen {
        return None;
    }
    with(|x| x.clone()).map(|i| (s, i))
}

/// Developer mode as the map has it (a development build, or Developer made a page by the twelve taps, `map.dev`): set by the main loop before the watcher starts and at the twelfth tap, said to the stower by `tell_developer` (docs/KISTS.md "Stowing", auto-stow).
pub static DEVELOPER: AtomicBool = AtomicBool::new(false);

/// Developer mode said to the stower (its op 8; ferros_kist::offer::developer), which then stows an offer over USB that passes every check without the person's tap.
/// The stower's answer is a VSF document in the reply form; Some(developer mode as the stower has it now), None when it is not serving or refused it (said on the console).
pub fn tell_developer(grants: u64) -> Option<bool> {
    let on = DEVELOPER.load(Ordering::Acquire);
    let mut out = [0u8; ferros_kist::offer::developer::MAX];
    let n = ferros_sys::call_live(cap(grants, S_STOWER), &[ferros_kist::offer::developer::OP, on as u8], &mut out);
    if n == ERR {
        return None;
    }
    // WHY: the length is the stower's, at most what the buffer took.
    let r = ferros_kist::offer::developer::parse(&out[..(n as usize).min(out.len())]);
    let mut l = Line::new();
    let _ = match &r {
        Some(r) if !r.error => write!(l, "map: the stower has developer mode {}\n", if r.on { "on: an offer over USB that passes its checks is stowed without the tap" } else { "off" }),
        Some(r) => write!(l, "map: the stower did not take developer mode: {}\n", r.why),
        None => write!(l, "map: the stower's answer to developer mode does not read\n"),
    };
    ferros_sys::console(grants, l.as_str().as_bytes());
    r.filter(|r| !r.error).map(|r| r.on)
}

/// An op to the stower, its one-byte answer (None when it is not serving: it starts once a person has attested).
pub fn ask(grants: u64, msg: &[u8]) -> Option<u8> {
    let mut r = [0u8; 4];
    let n = ferros_sys::call_live(cap(grants, S_STOWER), msg, &mut r);
    (n != ERR && n >= 1).then_some(r[0])
}

fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

/// Op 0's status read into `into` (the directory's rows kept as they were). False when it does not parse.
fn read_status(b: &[u8], into: &mut Stower) -> bool {
    if b.len() < 7 {
        return false;
    }
    into.dir_state = b[4];
    into.dir_checked = b[5] == 1;
    into.jobs.clear();
    let mut p = 7;
    for _ in 0..b[6] {
        // WHY: the bytes are the stower's; a record cut short ends the list.
        if p + 52 > b.len() {
            return false;
        }
        let r = &b[p..];
        let nl = r[51] as usize;
        if p + 52 + nl > b.len() {
            return false;
        }
        into.jobs.push(Job { kind: r[0], stage: r[1], why: r[2], capsule: r[3..35].try_into().unwrap(), got: u64_at(r, 35), total: u64_at(r, 43), name: String::from(core::str::from_utf8(&r[52..52 + nl]).unwrap_or("")), who: String::new(), thing: None, shares: None });
        p += 52 + nl;
    }
    // Then per job its `who` (a stower from before sends none: the names stay empty).
    for j in into.jobs.iter_mut() {
        // WHY: the bytes are the stower's; a record cut short ends the names.
        if p >= b.len() || p + 1 + b[p] as usize > b.len() {
            break;
        }
        let n = b[p] as usize;
        j.who = String::from(core::str::from_utf8(&b[p + 1..p + 1 + n]).unwrap_or(""));
        p += 1 + n;
    }
    // Last, the directory's generation (a stower from before sends none: it stays as it was).
    // WHY: the bytes are the stower's; four must be there to read.
    if p + 4 <= b.len() {
        into.dir_gen = u32::from_le_bytes(b[p..p + 4].try_into().unwrap());
    }
    p += 4;
    // Then per job its thing and its stages (docs/KISTS.md "The loading pie": [kind hi 32][thing ht 32][blue u16][green u16][red u16], Q15); a stower from before sends none, and the map works the stages out itself (`pie`).
    let mut trailers = 0;
    for j in into.jobs.iter_mut() {
        // WHY: the bytes are the stower's; a record cut short ends the trailer, and a share past whole is refused (`Shares::read`).
        if p + 70 > b.len() {
            break;
        }
        let (hi, ht) = (ferros_thing::Hi::from_bytes(b[p..p + 32].try_into().unwrap()), ferros_thing::Ht::from_bytes(b[p + 32..p + 64].try_into().unwrap()));
        j.thing = (b[p + 32..p + 64].iter().any(|&x| x != 0)).then_some((hi, ht));
        j.shares = ferros_glow::pie::Shares::read(b[p + 64..p + 70].try_into().unwrap());
        p += 70;
        trailers += 1;
    }
    // Last, the deck's generation, after every job's trailer (a stower from before sends none: it stays as it was).
    // WHY: the bytes are the stower's; the word is read only where it lies, after a trailer for every job, with four bytes there.
    if trailers == into.jobs.len() && p + 4 <= b.len() {
        into.deck_gen = u32::from_le_bytes(b[p..p + 4].try_into().unwrap());
    }
    true
}

/// The capsules the person's list names that this device lacks, op 10 a reply at a time from the first. None when the stower does not answer it (one from before, or gone).
fn read_missing(svc: u64) -> Option<Vec<[u8; 32]>> {
    let mut all = Vec::new();
    let mut out = [0u8; 4096];
    loop {
        let mut m = [10u8, 0, 0, 0, 0];
        m[1..].copy_from_slice(&(all.len() as u32).to_le_bytes());
        let n = ferros_sys::call_live(svc, &m, &mut out);
        if n == ERR || n < 5 {
            return None;
        }
        let total = u32::from_le_bytes(out[..4].try_into().unwrap()) as usize;
        let count = out[4] as usize;
        // WHY: the bytes are the stower's; a count past what the reply holds is no list.
        if 5 + count * 32 > (n as usize).min(out.len()) {
            return None;
        }
        for c in out[5..5 + count * 32].chunks_exact(32) {
            all.push(c.try_into().unwrap());
        }
        // WHY the test on the count: a reply that brings none while more are owed (the list shrank between two replies) would be asked for ever.
        if all.len() >= total || count == 0 {
            return Some(all);
        }
    }
}

/// The directory's rows, op 2 a reply at a time from the first.
fn read_directory(svc: u64) -> Option<Vec<Row>> {
    let mut rows = Vec::new();
    let mut out = [0u8; 4096];
    loop {
        // WHY: one byte counts the rows asked from; a directory past 255 is shown to 255.
        let from = rows.len().min(255) as u8;
        let n = ferros_sys::call_live(svc, &[2, from], &mut out);
        if n == ERR || n < 2 {
            return None;
        }
        // WHY: the length is the stower's, at most what the buffer took.
        let b = &out[..(n as usize).min(out.len())];
        let (all, got) = (b[0] as usize, b[1] as usize);
        let mut p = 2;
        let first = rows.len();
        for _ in 0..got {
            // WHY (each length check here): the bytes are the stower's; a record cut short ends the read rather than indexing past the reply.
            // The fixed head: capsule, developer, option, size, the version's part count.
            if p + 32 * 3 + 8 + 1 > b.len() {
                return None;
            }
            let r = &b[p..];
            let parts = r[104] as usize;
            // The parts (u64 LE each), then the name's length.
            let v_end = 105 + (parts << 3);
            if p + v_end + 1 > b.len() {
                return None;
            }
            let version = ferros_kist::Version((0..parts).map(|k| u64_at(r, 105 + (k << 3))).collect());
            let nl = r[v_end] as usize;
            if p + v_end + 1 + nl + 1 > b.len() {
                return None;
            }
            let al = r[v_end + 1 + nl] as usize;
            if p + v_end + 2 + nl + al > b.len() {
                return None;
            }
            rows.push(Row {
                capsule: r[..32].try_into().unwrap(),
                developer: r[32..64].try_into().unwrap(),
                option: r[64..96].try_into().unwrap(),
                size: u64_at(r, 96),
                version,
                channel: ferros_kist::channel::RELEASE,
                name: String::from(core::str::from_utf8(&r[v_end + 1..v_end + 1 + nl]).unwrap_or("")),
                about: String::from(core::str::from_utf8(&r[v_end + 2 + nl..v_end + 2 + nl + al]).unwrap_or("")),
                icon: None,
            });
            p += v_end + 2 + nl + al;
        }
        // The rows' channels after them (the stower's op 2 trailer, since 2026-11-28).
        // WHY the length check: the bytes are the stower's, and one from before sends none, its rows all releases.
        if b.len() >= p + got {
            for (row, &c) in rows[first..].iter_mut().zip(&b[p..p + got]) {
                row.channel = c;
            }
            // Then their icons, 33 bytes a row: `[1][hp]`, or `[0]` and zeros for none.
            // WHY the length check: the bytes are the stower's; a reply cut short names no icons rather than indexing past it.
            let q = p + got;
            if b.len() >= q + got * 33 {
                for (k, row) in rows[first..].iter_mut().enumerate() {
                    let at = q + k * 33;
                    row.icon = (b[at] == 1).then(|| ferros_thing::Hp::from_bytes(b[at + 1..at + 33].try_into().unwrap()));
                }
            }
        }
        if got == 0 || rows.len() >= all {
            return Some(rows);
        }
    }
}

/// The directory's row to offer as a stowed kist's update (docs/KISTS.md "The development channel"): of its rows, the releases, and its development builds while this device follows them (`follow`), by ferros_kist `update_of` (the newer by the signed version; the release again when a development build is stowed and no longer followed).
pub fn update_for(dir: &[Row], k: &ferros_kist::Kist, follow: bool) -> Option<usize> {
    ferros_kist::update_of(dir.iter().enumerate().filter(|(_, e)| e.developer == k.developer && e.option == k.option).map(|(i, e)| (i, &e.version, e.channel, &e.capsule)), k, follow)
}

/// An offer waiting on the person, as the stower's op 6 gives it; None when that capsule is no longer one (answered meanwhile) or the reply does not parse.
fn read_offer(svc: u64, capsule: &[u8; 32]) -> Option<Offer> {
    let mut m = [0u8; 33];
    m[0] = 6;
    m[1..].copy_from_slice(capsule);
    let mut out = [0u8; 4096];
    let n = ferros_sys::call_live(svc, &m, &mut out);
    if n == ERR {
        return None;
    }
    // WHY (each length check here): the bytes are the stower's; a reply cut short is no offer rather than an index past it.
    let b = &out[..(n as usize).min(out.len())];
    if b.len() < 43 || b[0] != 0 {
        return None;
    }
    let size = u64_at(b, 1);
    let native = b[9] & 1 == 1;
    let developer: [u8; 32] = b[10..42].try_into().unwrap();
    let parts = b[42] as usize;
    let mut p = 43 + (parts << 3);
    if p + 1 > b.len() {
        return None;
    }
    let version = ferros_kist::Version((0..parts).map(|k| u64_at(b, 43 + (k << 3))).collect());
    let text = |p: &mut usize| -> Option<String> {
        let l = *b.get(*p)? as usize;
        let t = b.get(*p + 1..*p + 1 + l)?;
        *p += 1 + l;
        Some(String::from(core::str::from_utf8(t).unwrap_or("")))
    };
    let name = text(&mut p)?;
    let developer_name = text(&mut p)?;
    let n = *b.get(p)? as usize;
    p += 1;
    let mut wants = Vec::with_capacity(n);
    for _ in 0..n {
        let right = *b.get(p)?;
        p += 1;
        wants.push((right, text(&mut p)?));
    }
    Some(Offer { capsule: *capsule, size, native, developer, version, name, developer_name, wants })
}

/// The stower's doorbell, held on a thread of its own: answered with its status whenever anything the page shows changes, the directory's rows read again each time it has been read afresh. While the stower is not serving (the kernel starts it once a person has attested) it is asked again after a wait that doubles to a second, as `fgtw_poller` asks fgtw: no doorbell exists for a server coming up.
pub extern "C" fn watch(grants: u64) -> ! {
    let svc = cap(grants, S_STOWER);
    let mut count = u32::MAX;
    let mut absent = freq() >> 6;
    let mut snap = Stower::default();
    // The directory generation the rows were last read at.
    let mut rows_gen: Option<u32> = None;
    // The deck generation the missing capsules were last read at.
    let mut missing_gen: Option<u32> = None;
    let mut out = [0u8; 4096];
    // Whether developer mode was said to the stower serving now: said at the first answer after it was not serving, since a stower that started (again) holds none.
    let mut told = false;
    loop {
        let mut m = [0u8; 5];
        m[1..].copy_from_slice(&count.to_le_bytes());
        let n = ferros_sys::call_live(svc, &m, &mut out);
        if n == ERR || n < 7 {
            told = false;
            sleep_until(now() + absent);
            if absent < freq() {
                absent <<= 1;
            }
            continue;
        }
        absent = freq() >> 6;
        if !told {
            told = tell_developer(grants).is_some();
        }
        let was = snap.dir_state;
        // WHY: the length is the stower's, at most what the buffer took.
        if !read_status(&out[..(n as usize).min(out.len())], &mut snap) {
            continue;
        }
        count = u32::from_le_bytes(out[..4].try_into().unwrap());
        snap.here = true;
        // The rows read again when the directory was read afresh: on the way into "read", or when its generation moved (a read again between two doorbells, which once left the page the rows it had), or when the last read of them failed.
        if snap.dir_state == 2 && (was != 2 || rows_gen != Some(snap.dir_gen)) {
            if let Some(rows) = read_directory(svc) {
                snap.dir = rows;
                rows_gen = Some(snap.dir_gen);
            }
        }
        // The missing capsules read again when the deck's generation moved (a restore pass found another set, a restore landed), at the first answer, or when the last read of them failed.
        if missing_gen != Some(snap.deck_gen) {
            if let Some(missing) = read_missing(svc) {
                snap.missing = missing;
                missing_gen = Some(snap.deck_gen);
            }
        }
        // An offer to stow that has reached the person (checked, waiting on their answer): what it is read once, when it comes; gone from the page as soon as it is answered or ended.
        let asking = snap.jobs.iter().find(|j| j.kind == KIND_OFFER && j.stage == ASKING).map(|j| j.capsule);
        snap.offer = match asking {
            Some(c) if snap.offer.as_ref().is_some_and(|o| o.capsule == c) => snap.offer.take(),
            Some(c) => {
                let o = read_offer(svc, &c);
                // One line as each offer reaches the map (or does not), so a run shows whether the page was ever told.
                let mut l = Line::new();
                let _ = match o.as_ref() {
                    Some(o) => write!(l, "map: a kist offered over USB waits on the person: {}\n", o.name),
                    None => write!(l, "map: the stower has a kist offered over USB waiting, but its offer did not read\n"),
                };
                ferros_sys::console(grants, l.as_str().as_bytes());
                o
            }
            None => None,
        };
        with(|x| *x = Some(snap.clone()));
        SEQ.fetch_add(1, Ordering::AcqRel);
    }
}

/// Why a job failed, in the person's words: ferros_kist's table, which `ferros send` prints too.
fn why(w: u8) -> &'static str {
    ferros_kist::offer::words(w)
}

/// A job's stage in words, in the person's language (ferros_lang; English alone until 2026-11-12): what it is doing now, with its bytes while it fetches (in the person's number base).
pub fn words(j: &Job, f: tatau::Fmt) -> Line {
    let size = |bytes: u64| {
        let mut s = Line::new();
        let _ = tatau::size_bits(&mut s, f, bytes << 3, 1);
        s
    };
    let mut l = Line::new();
    match j.stage {
        QUEUED => {
            l.s(tr(Msg::WaitingItsTurn));
        }
        FETCHING => {
            let got = size(j.got);
            l = if j.total != 0 { say(Say::FetchingOf { name: &j.name, got: got.as_str(), total: size(j.total).as_str() }) } else { say(Say::Fetching { name: &j.name, got: got.as_str() }) };
        }
        SIGNATURE => {
            l.s(tr(Msg::CheckingSignature));
        }
        CODE => {
            l.s(tr(Msg::CheckingCode));
        }
        SEALING => {
            l.s(tr(Msg::SealingToDevice));
        }
        // An unstow's one long stage: what it kept for itself being erased (docs/KISTS.md "The unstow sheet").
        STORING if j.kind == KIND_UNSTOW || j.kind == KIND_CLEAR => {
            l.s(tr(Msg::ClearingWhatItKept));
        }
        STORING => {
            l.s(tr(Msg::StoringIt));
        }
        ASKING => {
            l.s(tr(Msg::OfferedOverUsb));
        }
        DONE => {
            l.s(tr(match j.kind {
                KIND_STOW | KIND_OFFER => Msg::Stowed,
                KIND_UNSTOW => Msg::Unstowed,
                KIND_CLEAR => Msg::Cleared,
                _ => Msg::Restored,
            }));
        }
        _ => {
            let not = tr(match j.kind {
                KIND_STOW | KIND_OFFER => Msg::NotStowed,
                KIND_UNSTOW => Msg::NotUnstowed,
                KIND_CLEAR => Msg::NotCleared,
                _ => Msg::NotRestored,
            });
            let _ = if j.why == 17 && !j.who.is_empty() {
                write!(l, "{not}: this kist is signed by a different key than {}'s other kists", j.who)
            } else {
                write!(l, "{not}: {}", why(j.why))
            };
        }
    }
    l
}

/// A job's loading pie (docs/KISTS.md "The loading pie"): its three stages' shares while it brings a kist (a stow, an update, a restore, an offer being checked); None when it brings nothing to a circle (an unstow, an offer waiting on the person) or has ended (done: the circle's own icon; a failed stow or update: the circle as it was, its kist still the one stowed).
/// A failed restore keeps its pie where it stood (owner, 2026-12-06: a kist that cannot be fetched says so on its circle, never a silent grey): its circle has nothing else to show, the capsule not being here, and the stage it stopped at is the pie's colour (no blue: it was not brought; blue and part of green: its checks refused it).
/// The stower's own shares when it sends them; until it does, worked out from today's stages: blue the fetch's bytes (whole from the start for an offer, carried in over USB); green the checks, its signature the first half (an offer's read back by its bytes, else a step) and its code the second (the kernel's read back by its bytes); red the final steps, sealing then storing, each a step.
/// A stage that reports no bytes shows as a step: nothing moves until it ends.
pub fn pie(j: &Job) -> Option<ferros_glow::pie::Shares> {
    use ferros_glow::pie::{Shares, WHOLE};
    if j.stage == FAILED && j.kind == KIND_RESTORE {
        return Some(j.shares.unwrap_or(Shares { blue: 0, green: 0, red: 0 }));
    }
    if j.kind == KIND_UNSTOW || j.kind == KIND_CLEAR || matches!(j.stage, DONE | FAILED | ASKING) {
        return None;
    }
    if let Some(s) = j.shares {
        return Some(s);
    }
    // Bytes so far of all, in Q15; 0 while the whole is not known.
    // WHY the test: both counts are the stower's, and more than the whole would be a share past whole, outside the sweep's proven range; such a count reads as not known.
    let part = |got: u64, total: u64| if total != 0 && got <= total { ((got << 15) / total) as u16 } else { 0 };
    let blue = if j.kind == KIND_OFFER { WHOLE } else { 0 };
    Some(match j.stage {
        QUEUED => Shares { blue, green: 0, red: 0 },
        FETCHING => Shares { blue: part(j.got, j.total), green: 0, red: 0 },
        SIGNATURE if j.kind == KIND_OFFER => Shares { blue: WHOLE, green: part(j.got, j.total) >> 1, red: 0 },
        SIGNATURE => Shares { blue: WHOLE, green: 0, red: 0 },
        CODE => Shares { blue: WHOLE, green: (WHOLE >> 1) + (part(j.got, j.total) >> 1), red: 0 },
        SEALING => Shares { blue: WHOLE, green: WHOLE, red: 0 },
        STORING => Shares { blue: WHOLE, green: WHOLE, red: WHOLE >> 1 },
        // A stage this build does not know (a later stower's): nothing it can say.
        _ => return None,
    })
}

/// How far a job under way is, 0 to 1, for its bar: its bytes while it fetches and while the kernel reads it back to check it, whole after.
pub fn share(j: &Job) -> f64 {
    match j.stage {
        FETCHING | CODE if j.total != 0 => j.got as f64 / j.total as f64,
        QUEUED | FETCHING => 0.,
        _ => 1.,
    }
}

/// The unstow sheet's size of what a kist kept for itself (docs/KISTS.md "The unstow sheet"; the stower's op 7, which waits on the vault process summing the domain's heads), asked on a thread of its own so the page never waits on it: the kist asked last (its capsule and identity) and the stower's answer, published with a count the main loop takes (`size_take`).
struct SizeSlot(UnsafeCell<([u8; 32], [u8; 32], [u8; 32], Option<(u64, u64)>)>, AtomicBool);
unsafe impl Sync for SizeSlot {}
static SIZE: SizeSlot = SizeSlot(UnsafeCell::new(([0; 32], [0; 32], [0; 32], None)), AtomicBool::new(false));
/// Moved on each ask (the sizer wakes on it) and each answer (the main loop takes it).
static SIZE_ASK: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static SIZE_GOT: AtomicU32 = AtomicU32::new(0);

fn with_size<R>(f: impl FnOnce(&mut ([u8; 32], [u8; 32], [u8; 32], Option<(u64, u64)>)) -> R) -> R {
    while SIZE.1.swap(true, Ordering::Acquire) {
        core::hint::spin_loop();
    }
    let r = f(unsafe { &mut *SIZE.0.get() });
    SIZE.1.store(false, Ordering::Release);
    r
}

/// Ask what this kist kept for itself.
pub fn size_ask(capsule: &[u8; 32], developer: &[u8; 32], option: &[u8; 32]) {
    with_size(|s| *s = (*capsule, *developer, *option, None));
    SIZE_ASK.fetch_add(1, Ordering::AcqRel);
    ferros_sys::wake(&SIZE_ASK, 1);
}

/// The last answer, when it moved from `seen`: (its count, the kist's capsule, its bytes and values or None when the stower or the vault did not say).
pub fn size_take(seen: u32) -> Option<(u32, [u8; 32], Option<(u64, u64)>)> {
    let n = SIZE_GOT.load(Ordering::Acquire);
    if n == seen {
        return None;
    }
    with_size(|s| Some((n, s.0, s.3)))
}

/// The sizer: asleep on `SIZE_ASK` until the sheet opens, then the stower's op 7 for the kist asked last.
pub extern "C" fn sizer(grants: u64) -> ! {
    let mut seen = 0u64;
    loop {
        let n = SIZE_ASK.load(Ordering::Acquire);
        if n == seen {
            ferros_sys::wait_world(&SIZE_ASK, n, 0);
            continue;
        }
        seen = n;
        let (capsule, developer, option) = with_size(|s| (s.0, s.1, s.2));
        let mut m = [0u8; 65];
        m[0] = 7;
        m[1..33].copy_from_slice(&developer);
        m[33..].copy_from_slice(&option);
        let mut r = [0u8; 17];
        let got = ferros_sys::call_live(cap(grants, S_STOWER), &m, &mut r);
        let size = (got == 17 && r[0] == 0).then(|| (u64::from_le_bytes(r[1..9].try_into().unwrap()), u64::from_le_bytes(r[9..17].try_into().unwrap())));
        // An answer for a kist asked before the last is dropped: the next pass asks for the one on the sheet.
        with_size(|s| {
            if s.0 == capsule {
                s.3 = size;
            }
        });
        SIZE_GOT.fetch_add(1, Ordering::AcqRel);
    }
}
