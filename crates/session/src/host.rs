//! THE FAR DEVICE'S END: the identity service's on a ferros device (fgtw BRIDGE.md "the host").
//! It answers a hello only with a fleet in hand (its device key, the chain it holds, the current epoch's public bundle), takes requests against the one table ([`crate::verbs::table`]), and hands the embedding each thing to do.
//! Nothing is pressed on this device: the origin's proof of the fleet's current key is the consent (FLEET-SESSION.md section 0).
//!
//! One session a carrier peer: a new hello from a peer replaces the session it had.
//! [`HostEnd::lock`] drops every session, which overwrites their keys: the embedding calls it at the edge that ends this device's attest (BRIDGE.md section 5).
//!
//! DEVICE REMOTE CONTROL (docs/FLEET-SESSION.md "Device remote control, the switch"; the owner, 2026-12-08: "If I'm attested, it should be able to control my entire fleet, hence why it's off by default for a new device."): this end opens no session until the embedding says the device's switch is on ([`HostEnd::control`]), and it starts off.
//! The embedding reads the device's setting and says it before each document it hands over; off drops every session at once, as the lock does.

use crate::verbs::{self, What};
use crate::wire::{self, Incoming, Kind, Way, Why};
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
    /// The hello that opened it, by its document's hash, and the welcome that answered it.
    /// A carrier may deliver one hello twice (Photon races its paths): the second copy is answered with this welcome and the session stands, so both ends keep the keys of the first.
    hello: [u8; 32],
    welcome: Vec<u8>,
    /// A request taken whose verb takes a blob, waiting on that blob: one at a time, as the origin asks.
    pending: Option<(Hit, What)>,
    /// The argument's pieces as they come, before or after the request that names it (fgtw BRIDGE.md 5a: either order).
    /// It holds only bytes that arrived, so a peer costs this end what it sent and no more; the seal refuses whatever is not the origin's blob.
    arg: Option<Incoming>,
}

impl<P: Clone> Open<P> {
    /// The request waiting on its argument, done if the argument is whole: the job with the argument opened, or the failure's answer when the bytes are not the blob the request named.
    fn argued(&mut self) -> Option<Step<P>> {
        let (hit, what) = self.pending?;
        let sealed = self.arg.as_ref().filter(|a| a.count() == hit.count)?.whole()?;
        self.pending = None;
        self.arg = None;
        Some(match self.host.open_argument(&hit, &sealed) {
            Some(argument) => Step::Do(Job { peer: self.peer.clone(), serial: self.serial, hit, what, operator: self.operator, argument: Some(argument) }),
            None => Step::Send(alloc::vec![self.host.answer(&hit, Verdict::Failed, &[0u8; 32])]),
        })
    }
}

/// A request that named a row of the table: the embedding does it and answers ([`HostEnd::answer_blob`], [`HostEnd::answer`]).
pub struct Job<P> {
    peer: P,
    serial: u64,
    hit: Hit,
    pub what: What,
    /// The asker's device key.
    pub operator: [u8; 32],
    /// The blob the request carried, opened, for a verb that takes one.
    pub argument: Option<Vec<u8>>,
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
    /// Taken, and nothing to send or do yet: a request waiting on its argument, or a piece of an argument not whole yet.
    Held,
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
    /// Device remote control as the embedding last said it ([`HostEnd::control`]): off until it says on.
    control: bool,
}

impl<P: PartialEq + Clone> HostEnd<P> {
    /// `me` is this device's key, said to a carrier that asks which device it reached.
    pub fn new(piece: usize, me: [u8; 32]) -> Self {
        let table = verbs::table();
        let rows = table.iter().map(|(v, _)| *v).collect();
        Self { table, rows, open: Vec::new(), next_serial: 0, piece, me, control: false }
    }

    /// How many sessions are open.
    pub fn sessions(&self) -> usize {
        self.open.len()
    }

    /// THE LOCK: every session dropped, its keys overwritten (`fgtw::bridge` drops them so). After it every request is answered `NoSession` and every hello needs a fleet in hand again.
    pub fn lock(&mut self) {
        self.open.clear();
    }

    /// DEVICE REMOTE CONTROL, as the device's own setting stands now: the embedding reads it and says it here before each document it hands over, and when it hears the setting changed.
    /// Off, every session is dropped at once and its keys overwritten, with no closing message (as [`HostEnd::lock`]); a hello and a request are then answered [`Why::RemoteOff`]. On opens nothing by itself: the next hello is checked as any.
    pub fn control(&mut self, on: bool) {
        if !on {
            self.open.clear();
        }
        self.control = on;
    }

    /// Whether device remote control is on, as last said.
    pub fn controlled(&self) -> bool {
        self.control
    }

    /// One document from `from`. `fleet` is what this device holds while a person is attested on it, None otherwise.
    pub fn on_message<S: FleetSigner>(&mut self, from: &P, bytes: &[u8], fleet: Option<&Fleet<S>>) -> Step<P> {
        match wire::kind(bytes) {
            // Which device this is: public, and answered attested or not, device remote control on or off.
            Some(Kind::Who) => Step::Send(alloc::vec![wire::here(&self.me)]),
            // Device remote control off: no session is opened and none is open ([`HostEnd::control`] dropped them), whoever asks and whatever it proves.
            Some(Kind::Hello | Kind::Ask) if !self.control => Step::Send(alloc::vec![wire::refused(Why::RemoteOff)]),
            Some(Kind::Hello) => {
                // A hello with nobody attested here: there is no chain or epoch in hand to hold it to, and no anchor yet (FLEET-SESSION.md build steps 1 and 2).
                let Some(fleet) = fleet else { return Step::Send(alloc::vec![wire::refused(Why::NobodyHere)]) };
                // The same hello again from the same peer: a second copy of one document, by another path or a replay.
                // It is answered with the welcome already made and nothing changes; a fresh welcome would leave the origin holding the first one's keys and this end the second's (seen between two Photons, 2027-01-01).
                let hello = *blake3::hash(bytes).as_bytes();
                if let Some(o) = self.open.iter().find(|o| o.peer == *from && o.hello == hello) {
                    return Step::Send(alloc::vec![o.welcome.clone()]);
                }
                match bridge::welcome(fleet.signer, fleet.chain, fleet.epoch, bytes) {
                    Ok((host, operator, welcome)) => {
                        self.open.retain(|o| o.peer != *from);
                        self.open.push(Open { peer: from.clone(), serial: self.next_serial, operator, host, hello, welcome: welcome.clone(), pending: None, arg: None });
                        self.next_serial += 1;
                        Step::Send(alloc::vec![welcome])
                    }
                    Err(r) => Step::Send(alloc::vec![wire::refused(Why::of(r))]),
                }
            }
            Some(Kind::Ask) => {
                let Some(o) = self.open.iter_mut().find(|o| o.peer == *from) else { return Step::Send(alloc::vec![wire::refused(Why::NoSession)]) };
                // The last request taken, arriving again (a second copy by another path): nothing is said to it, its answer is already on its way.
                // Taken, it would be a miss at the count the origin still waits on, which can reach the origin before the real answer and leave the two ends a count apart (seen between two Photons, 2027-01-01).
                if o.host.repeated(bytes) {
                    return Step::Dropped;
                }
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
                if hit.argument.is_some() {
                    // A verb that takes a blob: done once the blob the request names is whole here. Pieces that came for another count are not this request's.
                    o.pending = Some((hit, what));
                    if o.arg.as_ref().is_some_and(|a| a.count() != hit.count) {
                        o.arg = None;
                    }
                    return o.argued().unwrap_or(Step::Held);
                }
                Step::Do(Job { peer: from.clone(), serial: o.serial, hit, what, operator: o.operator, argument: None })
            }
            // A piece of an argument, from a peer with a session open: kept until its request names it.
            Some(Kind::Blob) => {
                let Some(o) = self.open.iter_mut().find(|o| o.peer == *from) else { return Step::Dropped };
                let Some((count, Way::Argument)) = wire::piece_names(bytes) else { return Step::Dropped };
                // A request waits on the blob of its own count alone; with none waiting, the pieces of the newest count heard are the ones kept.
                if o.pending.is_some_and(|(hit, _)| hit.count != count) {
                    return Step::Dropped;
                }
                if o.arg.as_ref().is_none_or(|a| a.count() != count) {
                    o.arg = Some(Incoming::new(count, Way::Argument));
                }
                if !o.arg.as_mut().is_some_and(|a| a.take(bytes)) {
                    return Step::Dropped;
                }
                o.argued().unwrap_or(Step::Held)
            }
            // The rest are the origin's to read, not this end's.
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
