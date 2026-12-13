//! The ledger kept in the vault (LEDGER.md "In the vault"): every entry one value under its sequence number, and one small record of the two ends.
//!
//! Nothing here has a size: no region, no half, no wrap.
//! An entry is the same sealed, chained document the flash ring holds (entry.rs), any length; the vault keeps its copies, verifies what it reads and commits a write whole or not at all, so there is no torn entry to find and no mirror to compare.
//! The embedder names entry `n` by a key that sorts by `n` (manifestus `ordered_key`), so entries that are neighbours share an index node and the vault's reap packs them into shared blocks.
//!
//! The ends record is a complete VSF document: the oldest entry kept, the next sequence number, and the bytes of the entries kept.
//! It is written in the same commit as the entry it counts ([`Values::put`]), so the two never disagree; the head is read from it at open, one value, and the chain is checked against the entry it names.
//! Why a record and not a search of the keys: an entry lost in the middle would turn a search by presence to a head before it, and the next entries would be written over the ones after.
//!
//! Keeping: [`Store::trim`] drops the oldest entries until what is kept is within the bytes asked.
//! The record is moved past them first, then they are deleted; a cut between the two leaves entries below the oldest, which the next open deletes.

use alloc::string::ToString;
use alloc::vec::Vec;
use vsf::schema::{SectionBuilder, SectionSchema, TypeConstraint};
use vsf::VsfBuilder;

use crate::category::Class;
use crate::entry::{self, Error, Hash, Payload, Place, SealKey, Stored};

/// The ends record's section, and its fields.
pub const ENDS: &str = "ledger_ends";
pub const OLDEST: &str = "oldest";
pub const NEXT: &str = "next";
pub const BYTES: &str = "bytes";

/// The vault said no to a read or a write (its own error is the embedder's to log).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refused;

/// The vault under the store: entries by number and the one ends record.
pub trait Values {
    /// Entry `n`'s document; None where the vault holds none.
    fn entry(&mut self, n: u64) -> Result<Option<Vec<u8>>, Refused>;
    /// The ends record; None in a vault the ledger has never written.
    fn ends(&mut self) -> Result<Option<Vec<u8>>, Refused>;
    /// Entry `n` and the ends record in one commit: both on the flash when this answers true, neither changed when it answers false.
    fn put(&mut self, n: u64, doc: &[u8], ends: &[u8]) -> bool;
    /// The ends record alone.
    fn put_ends(&mut self, ends: &[u8]) -> bool;
    /// Delete entry `n`; true where it is gone (or was never there).
    fn delete(&mut self, n: u64) -> bool;
}

/// What a read found that was not a clean entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The ends say this entry is kept and the vault holds no value for it.
    Missing,
    /// The value is not an entry.
    Corrupt(Error),
    /// The value is an entry of another number.
    Misplaced { found: u64 },
    /// The entry does not name the one before it (`prev`).
    ChainBreak,
    /// The vault refused the read.
    Refused,
}

/// A finding, at the entry it is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub seq: u64,
    pub why: Fault,
}

/// What a read of the store gives, oldest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Entry { doc: Vec<u8>, stored: Stored },
    Finding(Finding),
}

/// Why the store did not open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenError {
    /// The vault refused the read of the ends record.
    Refused,
    /// The ends record is not one: nothing is appended over a ledger whose head is not known.
    Ends(Error),
}

/// Why an entry was not appended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppendError {
    Build(Error),
    /// The vault did not take the commit: nothing changed.
    Write,
}

fn ends_schema() -> SectionSchema {
    SectionSchema::new(ENDS).field(OLDEST, TypeConstraint::AnyUnsigned).field(NEXT, TypeConstraint::AnyUnsigned).field(BYTES, TypeConstraint::AnyUnsigned)
}

fn schema_err(e: vsf::schema::ValidationError) -> Error {
    Error::Schema(e.to_string())
}

/// The ends as a complete VSF document.
fn ends_doc(oldest: u64, next: u64, bytes: u64) -> Result<Vec<u8>, Error> {
    let section = ends_schema()
        .build()
        .set(OLDEST, entry::uint(oldest))
        .and_then(|b| b.set(NEXT, entry::uint(next)))
        .and_then(|b| b.set(BYTES, entry::uint(bytes)))
        .and_then(|b| b.encode())
        .map_err(schema_err)?;
    VsfBuilder::new().provenance_only().add_unboxed(ENDS, section).build().map_err(Error::Build)
}

/// Read an ends record: verified against its provenance hash, its section to the schema; (oldest, next, bytes).
fn ends_read(doc: &[u8]) -> Result<(u64, u64, u64), Error> {
    let (header, _) = vsf::verification::read_verified(doc, None).map_err(Error::Provenance)?;
    let field = header.fields.iter().find(|f| f.name == ENDS).ok_or_else(|| Error::Schema("no ledger_ends section".to_string()))?;
    // WHY checked: the offset and size are read from the document's own table; their sum can wrap and pass the bound below unchecked.
    let end = field.offset_bytes.checked_add(field.size_bytes).ok_or_else(|| Error::Schema("a section range that overflows".to_string()))?;
    if end > doc.len() {
        return Err(Error::Schema(alloc::format!("a section ending at A#{end} in a document of A#{}", doc.len())));
    }
    let s = SectionBuilder::parse(ends_schema(), &doc[field.offset_bytes..end]).map_err(schema_err)?;
    let n = |name: &str| s.get_value::<u64>(name).map_err(schema_err);
    let (oldest, next, bytes) = (n(OLDEST)?, n(NEXT)?, n(BYTES)?);
    if oldest > next {
        return Err(Error::Schema(alloc::format!("an oldest entry A#{oldest} past the next A#{next}")));
    }
    Ok((oldest, next, bytes))
}

/// Entry `seq` read and checked to be that entry.
fn load<D: Values>(dev: &mut D, seq: u64) -> Result<(Vec<u8>, Stored), Fault> {
    let doc = dev.entry(seq).map_err(|_| Fault::Refused)?.ok_or(Fault::Missing)?;
    let stored = entry::parse(&doc).map_err(Fault::Corrupt)?;
    if stored.place.seq != seq {
        return Err(Fault::Misplaced { found: stored.place.seq });
    }
    Ok((doc, stored))
}

/// The ledger as the writer holds it: the two ends, the bytes kept, and what the next entry chains to.
pub struct Store {
    /// The oldest entry kept; equal to `next` in an empty ledger.
    oldest: u64,
    next: u64,
    /// The bytes of the documents of the entries kept.
    bytes: u64,
    last: Hash,
    /// The boot the newest entry carries (None: an empty ledger, or a newest entry that did not read).
    last_boot: Option<u64>,
}

impl Store {
    /// Open the ledger in `dev`: the ends read, the newest entry read for the chain, and entries a cut-off trim left below the oldest deleted.
    pub fn open<D: Values>(dev: &mut D) -> Result<(Store, Vec<Finding>), OpenError> {
        let mut findings = Vec::new();
        let Some(doc) = dev.ends().map_err(|_| OpenError::Refused)? else {
            return Ok((Store { oldest: 0, next: 0, bytes: 0, last: entry::genesis(), last_boot: None }, findings));
        };
        let (oldest, next, bytes) = ends_read(&doc).map_err(OpenError::Ends)?;
        let mut store = Store { oldest, next, bytes, last: entry::genesis(), last_boot: None };
        if next > oldest {
            match load(dev, next - 1) {
                Ok((_, s)) => {
                    store.last = s.hash;
                    store.last_boot = Some(s.place.boot);
                }
                // The newest entry does not read: named, and the next entry chains to the genesis hash, which a reader names as a break there.
                Err(why) => findings.push(Finding { seq: next - 1, why }),
            }
        }
        // What a trim cut off between its record and its deletes left behind: entries just below the oldest, downward until one is not there.
        let mut below = oldest;
        while below > 0 && matches!(dev.entry(below - 1), Ok(Some(_))) && dev.delete(below - 1) {
            below -= 1;
        }
        Ok((store, findings))
    }

    /// The boot the newest entry carries.
    pub fn last_boot(&self) -> Option<u64> {
        self.last_boot
    }

    /// The next entry's sequence number.
    pub fn next_seq(&self) -> u64 {
        self.next
    }

    /// The oldest entry kept.
    pub fn oldest(&self) -> u64 {
        self.oldest
    }

    /// The bytes of the entries kept.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// The newest entry's provenance hash (the genesis hash for an empty ledger).
    pub fn head_hash(&self) -> Hash {
        self.last
    }

    pub fn is_empty(&self) -> bool {
        self.oldest == self.next
    }

    /// Seal `payload` under `key` as the next entry and commit it with the ends that count it, before returning.
    /// Returns the entry's provenance hash.
    pub fn append<D: Values>(&mut self, dev: &mut D, boot: u64, time: Option<i64>, class: Class, key: &SealKey, payload: &Payload) -> Result<Hash, AppendError> {
        let place = Place { seq: self.next, boot, prev: self.last, time };
        let doc = entry::build(&place, class, key, payload).map_err(AppendError::Build)?;
        let hash = entry::hash_of_built(&doc).map_err(AppendError::Build)?;
        let bytes = self.bytes + doc.len() as u64;
        let ends = ends_doc(self.oldest, self.next + 1, bytes).map_err(AppendError::Build)?;
        if !dev.put(self.next, &doc, &ends) {
            return Err(AppendError::Write);
        }
        self.next += 1;
        self.bytes = bytes;
        self.last = hash;
        self.last_boot = Some(boot);
        Ok(hash)
    }

    /// Drop the oldest entries until what is kept is within `keep` bytes; the newest entry is always kept.
    /// Returns how many were dropped.
    pub fn trim<D: Values>(&mut self, dev: &mut D, keep: u64) -> Result<u64, Refused> {
        let (mut oldest, mut bytes) = (self.oldest, self.bytes);
        while bytes > keep && oldest + 1 < self.next {
            // An entry the vault does not hold counted nothing when it was lost, and counts nothing now.
            let len = dev.entry(oldest)?.map_or(0, |d| d.len() as u64);
            bytes -= len;
            oldest += 1;
        }
        if oldest == self.oldest {
            return Ok(0);
        }
        // The record first: a cut after it leaves entries below the oldest for the next open to delete, never a record naming entries that are gone.
        let ends = ends_doc(oldest, self.next, bytes).map_err(|_| Refused)?;
        if !dev.put_ends(&ends) {
            return Err(Refused);
        }
        let from = self.oldest;
        self.oldest = oldest;
        self.bytes = bytes;
        for n in from..oldest {
            if !dev.delete(n) {
                return Err(Refused);
            }
        }
        Ok(oldest - from)
    }

    /// Every entry that reads, newest first, until `f` answers false: a search, not a read of the chain (`newest` checks the chain and names what is wrong; this passes over what does not read).
    pub fn back<D: Values>(&self, dev: &mut D, mut f: impl FnMut(&[u8], &Stored) -> bool) {
        for seq in (self.oldest..self.next).rev() {
            if let Ok((doc, s)) = load(dev, seq) {
                if !f(&doc, &s) {
                    return;
                }
            }
        }
    }

    /// Up to `max` of the newest entries, oldest first, with what was found wrong among them (the chain checked between every two).
    pub fn newest<D: Values>(&self, dev: &mut D, max: u64) -> Vec<Item> {
        self.newest_within(dev, max, u64::MAX)
    }

    /// `newest`, read back from the head only until the entries read hold `bytes` of documents: a reader whose answer holds at most `bytes` never holds more of the ledger in memory than that and one entry.
    pub fn newest_within<D: Values>(&self, dev: &mut D, max: u64, bytes: u64) -> Vec<Item> {
        let mut back: Vec<(u64, Result<(Vec<u8>, Stored), Fault>)> = Vec::new();
        let mut held = 0u64;
        for seq in (self.oldest..self.next).rev() {
            if back.len() as u64 >= max || held >= bytes {
                break;
            }
            let r = load(dev, seq);
            if let Ok((doc, _)) = &r {
                held += doc.len() as u64;
            }
            back.push((seq, r));
        }
        let mut items = Vec::new();
        // The entry before: what the next must name; None at the first shown and after one that did not read.
        let mut last: Option<Hash> = None;
        for (seq, r) in back.into_iter().rev() {
            match r {
                Ok((doc, stored)) => {
                    if last.is_some_and(|h| stored.place.prev != h) {
                        items.push(Item::Finding(Finding { seq, why: Fault::ChainBreak }));
                    }
                    last = Some(stored.hash);
                    items.push(Item::Entry { doc, stored });
                }
                Err(why) => {
                    last = None;
                    items.push(Item::Finding(Finding { seq, why }));
                }
            }
        }
        items
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::category;
    use alloc::collections::BTreeMap;
    use alloc::string::String;

    /// A vault in RAM: the entries by number and the ends. `fail` refuses the n-th write call (a put, a put of the ends or a delete) and every one after, the way a device gone does; a refused put changes nothing, as the vault's one commit promises.
    #[derive(Clone, Default)]
    struct Mem {
        entries: BTreeMap<u64, Vec<u8>>,
        ends: Option<Vec<u8>>,
        writes: u64,
        reads: u64,
        fail: Option<u64>,
    }

    impl Mem {
        fn ok(&mut self) -> bool {
            self.writes += 1;
            self.fail.is_none_or(|n| self.writes < n)
        }
        /// The same flash after a restart: what was written stays, the device answers again.
        fn rebooted(&self) -> Mem {
            Mem { fail: None, writes: 0, reads: 0, ..self.clone() }
        }
    }

    impl Values for Mem {
        fn entry(&mut self, n: u64) -> Result<Option<Vec<u8>>, Refused> {
            self.reads += 1;
            Ok(self.entries.get(&n).cloned())
        }
        fn ends(&mut self) -> Result<Option<Vec<u8>>, Refused> {
            Ok(self.ends.clone())
        }
        fn put(&mut self, n: u64, doc: &[u8], ends: &[u8]) -> bool {
            if !self.ok() {
                return false;
            }
            self.entries.insert(n, doc.to_vec());
            self.ends = Some(ends.to_vec());
            true
        }
        fn put_ends(&mut self, ends: &[u8]) -> bool {
            if !self.ok() {
                return false;
            }
            self.ends = Some(ends.to_vec());
            true
        }
        fn delete(&mut self, n: u64) -> bool {
            if !self.ok() {
                return false;
            }
            self.entries.remove(&n);
            true
        }
    }

    fn sys() -> SealKey {
        SealKey::new(&[7u8; 32])
    }

    fn words(n: u64) -> String {
        alloc::format!("line {n}: camera on in A#{} ms, module A#2", n * 3)
    }

    fn put(s: &mut Store, m: &mut Mem, n: u64) -> Result<Hash, AppendError> {
        s.append(m, 1 + n / 64, Some(1_000_000 + n as i64), Class::System, &sys(), &Payload::new(category::TEXT, "kernel", &words(n)))
    }

    fn read(items: &[Item]) -> Vec<String> {
        items.iter().filter_map(|i| if let Item::Entry { stored, .. } = i { Some(entry::open(stored, &sys()).unwrap().words) } else { None }).collect()
    }

    fn faults(items: &[Item]) -> Vec<&Finding> {
        items.iter().filter_map(|i| if let Item::Finding(f) = i { Some(f) } else { None }).collect()
    }

    #[test]
    fn the_chain_holds_across_a_reopen() {
        let mut m = Mem::default();
        let (mut s, f) = Store::open(&mut m).unwrap();
        assert!(f.is_empty() && s.is_empty() && s.head_hash() == entry::genesis());
        for n in 0..100 {
            put(&mut s, &mut m, n).unwrap();
        }
        let head = s.head_hash();
        let (mut s, f) = Store::open(&mut m).unwrap();
        assert!(f.is_empty());
        assert_eq!((s.oldest(), s.next_seq(), s.head_hash(), s.last_boot()), (0, 100, head, Some(2)));
        put(&mut s, &mut m, 100).unwrap();
        let items = s.newest(&mut m, u64::MAX);
        assert!(faults(&items).is_empty());
        assert_eq!(read(&items), (0..=100).map(words).collect::<Vec<_>>());
        // The bytes counted are the bytes held.
        assert_eq!(s.bytes(), m.entries.values().map(|d| d.len() as u64).sum::<u64>());
    }

    #[test]
    fn a_refused_append_changes_nothing_at_any_write() {
        for cut in 1..=40 {
            let mut m = Mem { fail: Some(cut), ..Mem::default() };
            let (mut s, _) = Store::open(&mut m).unwrap();
            let mut landed = 0;
            for n in 0..40 {
                match put(&mut s, &mut m, n) {
                    Ok(_) => landed += 1,
                    Err(e) => {
                        assert_eq!(e, AppendError::Write);
                        break;
                    }
                }
            }
            assert_eq!(landed, cut - 1);
            assert_eq!(s.next_seq(), landed);
            let mut m = m.rebooted();
            let (mut s, f) = Store::open(&mut m).unwrap();
            assert!(f.is_empty());
            assert_eq!(s.next_seq(), landed);
            put(&mut s, &mut m, landed).unwrap();
            let items = s.newest(&mut m, u64::MAX);
            assert!(faults(&items).is_empty());
            assert_eq!(read(&items).len() as u64, landed + 1);
        }
    }

    #[test]
    fn a_trim_keeps_the_newest_within_the_bytes() {
        let mut m = Mem::default();
        let (mut s, _) = Store::open(&mut m).unwrap();
        for n in 0..200 {
            put(&mut s, &mut m, n).unwrap();
        }
        let keep = s.bytes() / 4;
        let dropped = s.trim(&mut m, keep).unwrap();
        assert!(dropped > 0 && s.bytes() <= keep);
        assert_eq!(s.oldest(), dropped);
        assert_eq!(m.entries.len() as u64, 200 - dropped);
        assert_eq!(s.bytes(), m.entries.values().map(|d| d.len() as u64).sum::<u64>());
        // One more of the oldest would have fitted: nothing more than asked was dropped.
        let (mut s, f) = Store::open(&mut m).unwrap();
        assert!(f.is_empty());
        let items = s.newest(&mut m, u64::MAX);
        assert!(faults(&items).is_empty());
        assert_eq!(read(&items), (dropped..200).map(words).collect::<Vec<_>>());
        // Asked for nothing kept, the newest stays.
        s.trim(&mut m, 0).unwrap();
        assert_eq!((s.oldest(), s.next_seq(), m.entries.len()), (199, 200, 1));
        assert_eq!(s.trim(&mut m, 0).unwrap(), 0);
    }

    #[test]
    fn a_trim_cut_off_at_any_write_is_finished_by_the_next_open() {
        let mut full = Mem::default();
        let (mut s, _) = Store::open(&mut full).unwrap();
        for n in 0..64 {
            put(&mut s, &mut full, n).unwrap();
        }
        let keep = s.bytes() / 2;
        let mut whole = full.rebooted();
        let (mut t, _) = Store::open(&mut whole).unwrap();
        let dropped = t.trim(&mut whole, keep).unwrap();
        // The trim is one write of the ends and one delete an entry dropped.
        for cut in 1..=dropped + 1 {
            let mut m = Mem { fail: Some(cut), ..full.rebooted() };
            let (mut s, _) = Store::open(&mut m).unwrap();
            assert_eq!(s.trim(&mut m, keep), Err(Refused));
            let mut m = m.rebooted();
            let (s, f) = Store::open(&mut m).unwrap();
            assert!(f.is_empty());
            // Cut at the record: nothing dropped. Cut after it: the open deleted what the trim had not.
            let expect = if cut == 1 { 0 } else { dropped };
            assert_eq!(s.oldest(), expect, "cut at write {cut}");
            assert_eq!(m.entries.keys().copied().collect::<Vec<_>>(), (expect..64).collect::<Vec<_>>(), "cut at write {cut}");
            let items = s.newest(&mut m, u64::MAX);
            assert!(faults(&items).is_empty());
            assert_eq!(read(&items), (expect..64).map(words).collect::<Vec<_>>());
        }
    }

    #[test]
    fn what_is_wrong_is_named_at_its_entry() {
        let mut m = Mem::default();
        let (mut s, _) = Store::open(&mut m).unwrap();
        for n in 0..10 {
            put(&mut s, &mut m, n).unwrap();
        }
        // An entry gone, an entry that is not one, an entry in another's place.
        m.entries.remove(&3);
        m.entries.insert(5, alloc::vec![1u8; 64]);
        let seven = m.entries[&7].clone();
        m.entries.insert(8, seven);
        let items = s.newest(&mut m, u64::MAX);
        let f = faults(&items);
        assert_eq!(f.len(), 3);
        assert_eq!((f[0].seq, &f[0].why), (3, &Fault::Missing));
        assert!(f[1].seq == 5 && matches!(f[1].why, Fault::Corrupt(_)));
        assert_eq!((f[2].seq, &f[2].why), (8, &Fault::Misplaced { found: 7 }));
        assert_eq!(read(&items), [0, 1, 2, 4, 6, 7, 9].map(words));
        // An entry of the right number that does not follow the one before: built by a second ledger of the same lines.
        let mut other = Mem::default();
        let (mut o, _) = Store::open(&mut other).unwrap();
        for _ in 0..3 {
            o.append(&mut other, 9, None, Class::System, &sys(), &Payload::new(category::TEXT, "kernel", "another ledger's line")).unwrap();
        }
        m.entries.insert(2, other.entries[&2].clone());
        let items = s.newest(&mut m, u64::MAX);
        assert!(faults(&items).iter().any(|f| f.seq == 2 && f.why == Fault::ChainBreak));
        // A newest entry that does not read is named at open, and the ledger goes on.
        m.entries.remove(&9);
        let (mut s, f) = Store::open(&mut m).unwrap();
        assert_eq!(f, [Finding { seq: 9, why: Fault::Missing }]);
        put(&mut s, &mut m, 10).unwrap();
        assert_eq!(s.next_seq(), 11);
    }

    #[test]
    fn an_ends_record_that_is_not_one_refuses_the_open() {
        let mut m = Mem::default();
        let (mut s, _) = Store::open(&mut m).unwrap();
        put(&mut s, &mut m, 0).unwrap();
        let good = m.ends.clone().unwrap();
        let mut bad = good.clone();
        let at = bad.len() - 1;
        bad[at] ^= 1;
        m.ends = Some(bad);
        assert!(matches!(Store::open(&mut m), Err(OpenError::Ends(_))));
        m.ends = Some(ends_doc(5, 2, 0).unwrap());
        assert!(matches!(Store::open(&mut m), Err(OpenError::Ends(Error::Schema(_)))));
        assert_eq!(ends_read(&good).unwrap().1, 1);
    }

    #[test]
    fn a_bounded_read_reads_no_more_than_it_answers() {
        let mut m = Mem::default();
        let (mut s, _) = Store::open(&mut m).unwrap();
        for n in 0..300 {
            put(&mut s, &mut m, n).unwrap();
        }
        let one = m.entries[&299].len() as u64;
        m.reads = 0;
        let items = s.newest_within(&mut m, u64::MAX, 8 * one);
        assert!(read(&items).len() <= 9 && m.reads <= 9, "{} entries in {} reads", read(&items).len(), m.reads);
        assert_eq!(read(&items).last().unwrap(), &words(299));
        m.reads = 0;
        assert_eq!(read(&s.newest(&mut m, 4)), (296..300).map(words).collect::<Vec<_>>());
        assert_eq!(m.reads, 4);
        // A search back stops where it is told.
        let mut seen = 0;
        s.back(&mut m, |_, st| {
            seen += 1;
            st.place.seq > 290
        });
        assert_eq!(seen, 10);
    }
}
