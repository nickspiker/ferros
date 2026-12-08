//! THE FAR DEVICE'S END: the identity service's on a ferros device (fgtw BRIDGE.md "the host").
//! It answers a hello only with a fleet in hand (its device key, the chain it holds, the current epoch's public bundle), takes requests against the one table ([`crate::verbs::table`]), and hands the embedding each thing to do.
//! Nothing is pressed on this device: the origin's proof of the fleet's current key is the consent (FLEET-SESSION.md section 0).
//!
//! One session a carrier peer: a new hello from a peer replaces the session it had.
//! [`HostEnd::lock`] drops every session, which overwrites their keys: the embedding calls it at the edge that ends this device's attest (BRIDGE.md section 5).

use crate::verbs::{self, What};
use crate::wire::{self, Kind, Way, Why};
use alloc::vec::Vec;
use fgtw::bridge::{self, Hit, Verb, Verdict};
use fgtw::fleet::MembershipBlob;
use fgtw::pq::{FleetSigner, KeyBundle};

/// What a far device checks a hello with: this device's key, the chain it holds, and the public bundle of the fleet's current epoch.
/// In this slice the far device is attested, so the bundle is the one its own fleet key derives (`fgtw::pq::epoch_bundle(key).public()`): the asker must hold the very key this device holds now.
pub struct Fleet<'a, S: FleetSigner> {
    pub signer: &'a S,
    pub chain: &'a MembershipBlob,
    pub epoch: &'a KeyBundle,
}

struct Open<P> {
    peer: P,
    /// Which session of this end it is, counted from zero: a job answered after its session was replaced answers nothing.
    serial: u64,
    /// The asker's device key, proved by the hello.
    operator: [u8; 32],
    host: bridge::Host,
}

/// A request that named a row of the table: the embedding does it and answers ([`HostEnd::answer_blob`], [`HostEnd::answer`]).
pub struct Job<P> {
    peer: P,
    serial: u64,
    hit: Hit,
    pub what: What,
    /// The asker's device key.
    pub operator: [u8; 32],
}

impl<P> Job<P> {
    /// The carrier peer the answer goes to.
    pub fn peer(&self) -> &P {
        &self.peer
    }
}

/// What one document off a carrier comes to.
pub enum Step<P> {
    /// Documents to send back to the peer it came from, in this order.
    Send(Vec<Vec<u8>>),
    /// A thing to do, then to answer.
    Do(Job<P>),
    /// Not a document this end takes: dropped, nothing changed.
    Dropped,
}

/// The far device's end, for carrier peers of type `P` (an address on a network, the one cable).
pub struct HostEnd<P> {
    table: Vec<(Verb, What)>,
    /// The table's verbs alone, as the bridge's `take` reads them.
    rows: Vec<Verb>,
    open: Vec<Open<P>>,
    next_serial: u64,
    /// The most bytes of a sealed blob one document carries: the carrier's own size, never a limit on the blob.
    piece: usize,
    me: [u8; 32],
}

impl<P: PartialEq + Clone> HostEnd<P> {
    /// `me` is this device's key, said to a carrier that asks which device it reached.
    pub fn new(piece: usize, me: [u8; 32]) -> Self {
        let table = verbs::table();
        let rows = table.iter().map(|(v, _)| *v).collect();
        Self { table, rows, open: Vec::new(), next_serial: 0, piece, me }
    }

    /// How many sessions are open.
    pub fn sessions(&self) -> usize {
        self.open.len()
    }

    /// THE LOCK: every session dropped, its keys overwritten (`fgtw::bridge` drops them so). After it every request is answered `NoSession` and every hello needs a fleet in hand again.
    pub fn lock(&mut self) {
        self.open.clear();
    }

    /// One document from `from`. `fleet` is what this device holds while a person is attested on it, None otherwise.
    pub fn on_message<S: FleetSigner>(&mut self, from: &P, bytes: &[u8], fleet: Option<&Fleet<S>>) -> Step<P> {
        match wire::kind(bytes) {
            // Which device this is: public, and answered attested or not.
            Some(Kind::Who) => Step::Send(alloc::vec![wire::here(&self.me)]),
            Some(Kind::Hello) => {
                // A hello with nobody attested here: there is no chain or epoch in hand to hold it to, and no anchor yet (FLEET-SESSION.md build steps 1 and 2).
                let Some(fleet) = fleet else { return Step::Send(alloc::vec![wire::refused(Why::NobodyHere)]) };
                match bridge::welcome(fleet.signer, fleet.chain, fleet.epoch, bytes) {
                    Ok((host, operator, welcome)) => {
                        self.open.retain(|o| o.peer != *from);
                        self.open.push(Open { peer: from.clone(), serial: self.next_serial, operator, host });
                        self.next_serial += 1;
                        Step::Send(alloc::vec![welcome])
                    }
                    Err(r) => Step::Send(alloc::vec![wire::refused(Why::of(r))]),
                }
            }
            Some(Kind::Ask) => {
                let Some(o) = self.open.iter_mut().find(|o| o.peer == *from) else { return Step::Send(alloc::vec![wire::refused(Why::NoSession)]) };
                let hit = match o.host.take(&self.rows, bytes) {
                    Ok(hit) => hit,
                    // The one answer every miss gets.
                    Err(miss) => return Step::Send(alloc::vec![miss]),
                };
                // The hit's verb is a row of `rows`, which is `table` in the same order: found by its identity.
                let Some(what) = self.table.iter().find(|(v, _)| v.id() == hit.verb).map(|(_, w)| *w) else { return Step::Dropped };
                if what == What::Offers {
                    return Step::Send(blob_answer(&o.host, &hit, Some(&bridge::offers(&self.rows)), self.piece));
                }
                Step::Do(Job { peer: from.clone(), serial: o.serial, hit, what, operator: o.operator })
            }
            // No verb of this slice takes an argument, so no piece is expected from an origin; the rest are the origin's to read, not this end's.
            _ => Step::Dropped,
        }
    }

    fn session(&self, job: &Job<P>) -> Option<&Open<P>> {
        self.open.iter().find(|o| o.peer == job.peer && o.serial == job.serial)
    }

    /// Answer a job whose verb answers a blob: the documents to send to its peer, the blob's pieces first. `None` for the blob is the verb's failure (it exists here and did not succeed).
    /// Empty when the job's session is gone (locked, or replaced by a new hello): nothing is sent.
    pub fn answer_blob(&self, job: &Job<P>, blob: Option<&[u8]>) -> Vec<Vec<u8>> {
        match self.session(job) {
            Some(o) => blob_answer(&o.host, &job.hit, blob, self.piece),
            None => Vec::new(),
        }
    }

    /// Answer a job whose verb answers nothing: done, or failed.
    pub fn answer(&self, job: &Job<P>, done: bool) -> Vec<Vec<u8>> {
        match self.session(job) {
            Some(o) => alloc::vec![o.host.answer(&job.hit, if done { Verdict::Done } else { Verdict::Failed }, &[0u8; 32])],
            None => Vec::new(),
        }
    }
}

fn blob_answer(host: &bridge::Host, hit: &Hit, blob: Option<&[u8]>, piece: usize) -> Vec<Vec<u8>> {
    match blob.and_then(|b| host.answer_blob(hit, b)) {
        Some((sealed, answer)) => {
            let mut out = wire::pieces(hit.count, Way::Answer, &sealed, piece);
            out.push(answer);
            out
        }
        None => alloc::vec![host.answer(hit, Verdict::Failed, &[0u8; 32])],
    }
}
