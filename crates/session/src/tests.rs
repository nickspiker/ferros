//! Two ends wired in memory: a real chain, a real signed fan-out kept where fgtw.org would keep it, real keys made here.
//! No device, no socket: the carrier is a function that hands each document across, and may drop, repeat or alter it.

extern crate std;

use crate::facts::{self, Facts};
use crate::host::{Fleet, HostEnd, Step};
use crate::operator::{Got, OperatorEnd};
use crate::verbs::{self, What};
use crate::wire::{self, Way, Why};
use alloc::vec::Vec;
use fgtw::bridge::{self, Verdict};
use fgtw::client::{self, FgtwResponse, FgtwTransport};
use fgtw::fleet::{bindreq_signing_bytes, scheme, MembershipBlob};
use fgtw::keys::Keypair;
use fgtw::pq::{self, FleetSigner, KeyBundle};
use std::cell::RefCell;
use std::string::String;

const HP: [u8; 32] = [0xab; 32];
const IDENTITY_SEED: [u8; 32] = [0xcd; 32];
/// A carrier that carries a blob whole.
const WHOLE: usize = 1 << 20;

fn key(seed: u8) -> Keypair {
    Keypair::from_seed(&[seed; 32])
}
fn pk(k: &Keypair) -> [u8; 32] {
    k.public.to_bytes()
}

/// A fleet founded by `a`, each of `others` joined by its own consent.
fn fleet(a: &Keypair, others: &[&Keypair]) -> MembershipBlob {
    let mut chain = MembershipBlob::genesis(a, HP, &IDENTITY_SEED, 100);
    for (k, b) in others.iter().enumerate() {
        let t = 200 + 100 * k as i64;
        let consent = b.eggs(&bindreq_signing_bytes(&HP, &pk(b), t - 10), scheme::MASK_BASE);
        chain.add(a, pk(b), t, t - 10, consent);
    }
    chain
}

/// Where fgtw.org keeps a fleet's fan-out: the signed document as its rotating member posted it, served back verbatim.
#[derive(Default)]
struct Seed(RefCell<Option<Vec<u8>>>);

impl FgtwTransport for Seed {
    fn post(&self, body: Vec<u8>) -> Result<FgtwResponse, String> {
        let name = vsf::file_format::VsfHeader::decode(&body).ok().and_then(|(h, end)| h.primary_section(&body, end).ok()).map(|s| s.name);
        if name.as_deref() == Some("fanout_get") {
            return Ok(FgtwResponse { status: 200, body: self.0.borrow().clone().expect("a fan-out was published first") });
        }
        *self.0.borrow_mut() = Some(body);
        Ok(FgtwResponse { status: 200, body: Vec::new() })
    }
}

/// A rotation: a fresh fleet key sealed to `members` and published at `revision`, signed by `rotator`.
fn rotate(seed: &Seed, rotator: &Keypair, revision: u64, members: &[[u8; 32]]) -> [u8; 32] {
    let key = fgtw::fanout::new_fleet_key();
    let wraps = fgtw::fanout::fanout_seal(&HP, &key, members, &IDENTITY_SEED).unwrap();
    client::post_fanout(seed, &HP, rotator, revision, &key, &wraps).unwrap();
    key
}

/// What a device does at its attest: the fleet key out of the published fan-out, with its own device key and the identity seed.
fn attest(seed: &Seed, device: &Keypair) -> Option<[u8; 32]> {
    client::recover_fleet_key(seed, &HP, device, &IDENTITY_SEED).unwrap()
}

fn stand_in(section: &str) -> Vec<u8> {
    vsf::VsfBuilder::new().creation_time_oscillations(fgtw::now_oscillations()).provenance_only().add_section(section, alloc::vec![(String::from("rows"), vsf::VsfType::u(2992, false))]).build().unwrap()
}

fn device_log(console: &[u8], asked: u64) -> Vec<u8> {
    let ledger = ferros_ledger::devlog::Ledger { run: Vec::new(), personal: 0, redacted: 0 };
    ferros_ledger::devlog::document(&ferros_ledger::devlog::Parts { kernel: [7; 20], board: "husky", console, console_whole: true, ledger: &ledger, asked, time: Some(fgtw::now_oscillations()) }).unwrap()
}

fn the_facts() -> Facts {
    Facts { kernel: Some([7; 20]), board: Some(1), slot: Some(1), programs: Some([9; 32]), up_microseconds: Some(123_456), person_present: Some(true), processes: Some(40), vault_keys: Some(300), battery_percent: Some(80), usb_link: Some(false), route_ipv4: Some(true), route_ipv6: None }
}

/// What a far device's kernel would measure, made up: a standing source that earned credit, one stuck, one asked for, a generator.
fn the_sources() -> ferros_sources::Sources {
    use ferros_sources::{Kind, Line, State};
    use std::string::ToString;
    let line = |name: &str, family: &str, kind, state, readings: u64, measured_q16, credited_bits| Line { name: name.to_string(), family: family.to_string(), kind, state, readings, windows: readings >> 10, measured_q16, credited_bits, over_microseconds: readings * 2_000_000, bytes: None, healthy: None };
    ferros_sources::Sources {
        kernel: Some([7; 20]),
        up_microseconds: 123_456_789,
        window_log2: 10,
        derate_log2: 2,
        lines: alloc::vec![
            line("gauge CURRENT", "battery", Kind::Standing, State::Measured, 5 << 10, 2 << 16, 2048),
            line("zone BIG", "SoC thermal", Kind::Standing, State::Stuck, 9 << 10, 0, 0),
            line("cycle counter around 4 loads", "processor", Kind::Asked, State::Measured, 1 << 13, 5 << 16, 8960),
            Line { bytes: Some(24), healthy: Some(true), ..line("firmware TRNG", "firmware generator", Kind::Generator, State::Answered, 0, 0, 0) },
        ],
    }
}

/// The far device: its end of the session, what it holds while attested, and what it was asked to do.
struct Far {
    end: HostEnd<u8>,
    key: Keypair,
    chain: MembershipBlob,
    /// The public bundle of the epoch its own fleet key derives; None with nobody attested on it.
    epoch: Option<KeyBundle>,
    did: Vec<What>,
    /// Whether the display hands a screen over.
    screen: bool,
    /// The screen it answers with, when a test gives it one (else a stand-in document).
    shown: Option<Vec<u8>>,
    /// The capsules a stow handed over, opened.
    stowed: Vec<Vec<u8>>,
    /// The cable commands a session carried, opened.
    carried: Vec<Vec<u8>>,
}

impl Far {
    fn new(key: Keypair, chain: &MembershipBlob, fleet_key: Option<[u8; 32]>, piece: usize) -> Self {
        let mut end = HostEnd::new(piece, key.public.to_bytes());
        // Device remote control on, as its person turned it on behind an approve: a far device of these tests answers sessions unless a test turns it off.
        end.control(true);
        Self { end, key, chain: chain.clone(), epoch: fleet_key.map(|k| pq::epoch_bundle(&k).public()), did: Vec::new(), screen: true, shown: None, stowed: Vec::new(), carried: Vec::new() }
    }

    /// One document from carrier peer `from`: what goes back.
    fn take(&mut self, from: u8, doc: &[u8]) -> Vec<Vec<u8>> {
        let fleet = self.epoch.as_ref().map(|epoch| Fleet { signer: &self.key, chain: &self.chain, epoch });
        match self.end.on_message(&from, doc, fleet.as_ref()) {
            Step::Send(out) => out,
            Step::Dropped | Step::Held => Vec::new(),
            Step::Do(job) => {
                self.did.push(job.what);
                match job.what {
                    What::Log => self.end.answer_blob(&job, Some(&device_log(b"kernel: up\nfgtw: bound\n", 1 << 8))),
                    What::Console => self.end.answer_blob(&job, Some(&device_log(b"kernel: up\n", 0))),
                    What::Screen => self.end.answer_blob(&job, self.screen.then(|| self.shown.clone().unwrap_or_else(|| stand_in("screen_stand_in"))).as_deref()),
                    What::Facts => self.end.answer_blob(&job, Some(&facts::document(&the_facts(), Some(fgtw::now_oscillations())).unwrap())),
                    What::Sources => self.end.answer_blob(&job, Some(&ferros_sources::document(&the_sources(), Some(fgtw::now_oscillations())).unwrap())),
                    What::Restart => self.end.answer(&job, true),
                    What::Stow => {
                        // A stower that refuses an empty capsule, so a test sees a failure too.
                        let capsule = job.argument.clone().expect("a stow carries its capsule");
                        let done = !capsule.is_empty();
                        self.stowed.push(capsule);
                        self.end.answer(&job, done)
                    }
                    What::Cable => {
                        // A kernel that answers a command with its own bytes turned round, gives no reply to an empty one, and refuses one that begins with G#FF.
                        let cmd = job.argument.clone().expect("a carried command is the request's blob");
                        self.carried.push(cmd.clone());
                        let reply: Vec<u8> = cmd.iter().rev().copied().collect();
                        let doc = (cmd.first() != Some(&0xFF)).then(|| crate::cable::document((!cmd.is_empty()).then_some(&reply[..]), Some(fgtw::now_oscillations())).unwrap());
                        self.end.answer_blob(&job, doc.as_deref())
                    }
                    What::Offers => unreachable!("the session answers offers itself"),
                }
            }
        }
    }
}

/// Hand `docs` to the far device and its replies to the origin: the last thing the origin made of them.
fn carry(op: &mut OperatorEnd, far: &mut Far, docs: Vec<Vec<u8>>) -> Got {
    let mut got = Got::Noise;
    for d in docs {
        for reply in far.take(0, &d) {
            got = op.on_message(&reply);
        }
    }
    got
}

/// An origin `a` attested with `fleet_key`, opened to the far device.
fn opened(a: &Keypair, fleet_key: &[u8; 32], chain: &MembershipBlob, far: &mut Far, piece: usize) -> OperatorEnd {
    let (mut op, hello) = OperatorEnd::open(a, fleet_key, chain, &pk(&far.key), piece).unwrap();
    assert_eq!(carry(&mut op, far, alloc::vec![hello]), Got::Open);
    assert!(op.ready());
    op
}

fn ask(op: &mut OperatorEnd, far: &mut Far, name: &str) -> Got {
    let (verb, _) = verbs::named(name).unwrap();
    let docs = op.ask(&verb, None).unwrap();
    carry(op, far, docs)
}

fn blob_of(got: Got) -> Vec<u8> {
    match got {
        Got::Answer { verdict: Verdict::Done, blob: Some(b), .. } => b,
        other => panic!("not a done answer with a blob: {other:?}"),
    }
}

/// Two devices of one fleet, both attested on the fleet's current key: the origin `a` (a computer) and the far device `b`.
fn two_attested(piece: usize) -> (Keypair, [u8; 32], MembershipBlob, Far, Seed) {
    let (a, b) = (key(1), key(2));
    let chain = fleet(&a, &[&b]);
    let seed = Seed::default();
    rotate(&seed, &a, 1, &chain.fold().unwrap());
    // Each device opens its own wrap at its own attest: the same key, never sent from one to the other.
    let (ka, kb) = (attest(&seed, &a).unwrap(), attest(&seed, &b).unwrap());
    assert_eq!(ka, kb);
    let far = Far::new(b, &chain, Some(kb), piece);
    (a, ka, chain, far, seed)
}

#[test]
fn a_member_attested_opens_a_session_and_every_verb_answers() {
    let (a, fleet_key, chain, mut far, _) = two_attested(WHOLE);
    let mut op = opened(&a, &fleet_key, &chain, &mut far, WHOLE);

    // The table, as the far device offers it: every identity of the one list, in its order.
    let offers = blob_of(ask(&mut op, &mut far, "offers"));
    let table = verbs::table();
    assert_eq!(offers.len(), table.len() * 32);
    for (k, (verb, _)) in table.iter().enumerate() {
        assert_eq!(&offers[k * 32..k * 32 + 32], &verb.id());
    }

    // The device's log: a whole `device_log` document, verified by its provenance hash on this side.
    let log = ferros_ledger::devlog::read(&blob_of(ask(&mut op, &mut far, "log"))).unwrap();
    assert_eq!((log.board.as_str(), log.console.as_str(), log.asked), ("husky", "kernel: up\nfgtw: bound\n", 1 << 8));
    // The console alone: the same document with no entries asked.
    let console = ferros_ledger::devlog::read(&blob_of(ask(&mut op, &mut far, "console"))).unwrap();
    assert_eq!((console.console.as_str(), console.asked), ("kernel: up\n", 0));
    // The facts, read back field for field.
    assert_eq!(facts::read(&blob_of(ask(&mut op, &mut far, "facts"))).unwrap(), the_facts());
    // The sources: the `device_sources` document, every source read back as the device said it, and the tally a person is shown.
    let sources = ferros_sources::read(&blob_of(ask(&mut op, &mut far, "sources"))).unwrap();
    assert_eq!(sources, the_sources());
    assert_eq!(sources.tally(ferros_sources::KEY_EACH), ferros_sources::Tally { bits: 2048 + 8960, families: 2 });
    // The screen: the document as the device made it, byte for byte (its time stamp is the device's).
    let screen = blob_of(ask(&mut op, &mut far, "screen"));
    assert!(vsf::verification::read_verified(&screen, None).is_ok());
    // The restart: answered done before the device goes.
    assert_eq!(ask(&mut op, &mut far, "restart"), Got::Answer { verdict: Verdict::Done, value: [0; 32], blob: None });

    assert_eq!(far.did, [What::Log, What::Console, What::Facts, What::Sources, What::Screen, What::Restart]);
}

#[test]
fn a_verb_that_did_not_succeed_says_failed_and_the_session_goes_on() {
    let (a, fleet_key, chain, mut far, _) = two_attested(WHOLE);
    // A device whose display hands no screen over (every device today).
    far.screen = false;
    let mut op = opened(&a, &fleet_key, &chain, &mut far, WHOLE);
    assert_eq!(ask(&mut op, &mut far, "screen"), Got::Answer { verdict: Verdict::Failed, value: [0; 32], blob: None });
    assert_eq!(facts::read(&blob_of(ask(&mut op, &mut far, "facts"))).unwrap(), the_facts());
}

#[test]
fn a_verb_outside_the_table_is_nothing() {
    let (a, fleet_key, chain, mut far, _) = two_attested(WHOLE);
    let mut op = opened(&a, &fleet_key, &chain, &mut far, WHOLE);
    // The shell is in the fleet's list and not in this device's table: the same nothing as a verb never written.
    let docs = op.ask(bridge::verb("shell.reset").unwrap(), None).unwrap();
    assert_eq!(carry(&mut op, &mut far, docs), Got::Answer { verdict: Verdict::Nothing, value: [0; 32], blob: None });
    assert!(far.did.is_empty());
    // A miss used no count: the next request is found.
    assert_eq!(facts::read(&blob_of(ask(&mut op, &mut far, "facts"))).unwrap(), the_facts());
}

#[test]
fn a_device_not_in_the_chain_is_refused() {
    let (_, fleet_key, chain, mut far, _) = two_attested(WHOLE);
    // A stranger holding the fleet's current key (it leaked) and the public chain is still not a member.
    let stranger = key(9);
    let (mut op, hello) = OperatorEnd::open(&stranger, &fleet_key, &chain, &pk(&far.key), WHOLE).unwrap();
    assert_eq!(carry(&mut op, &mut far, alloc::vec![hello]), Got::Refused(Why::NotMember));
    assert_eq!(far.end.sessions(), 0);
    // Nothing it asks after that is a request.
    assert!(op.ask(&verbs::named("facts").unwrap().0, None).is_none());
    assert!(far.did.is_empty());
}

/// The sources are the device's own measure of what its keys could rest on: asked by anyone but an attested member of the fleet, nothing is measured and nothing is said.
#[test]
fn the_sources_are_answered_to_no_caller_the_session_refused() {
    let (a, fleet_key, chain, mut far, _) = two_attested(WHOLE);
    // A stranger with the fleet's current key and the public chain: no session, so no request.
    let stranger = key(9);
    let (mut op, hello) = OperatorEnd::open(&stranger, &fleet_key, &chain, &pk(&far.key), WHOLE).unwrap();
    assert_eq!(carry(&mut op, &mut far, alloc::vec![hello]), Got::Refused(Why::NotMember));
    assert!(op.ask(&verbs::named("sources").unwrap().0, None).is_none());
    // A request for the sources sent with no session open at all: answered "no session", and the device does nothing.
    let mut member = opened(&a, &fleet_key, &chain, &mut far, WHOLE);
    let docs = member.ask(&verbs::named("sources").unwrap().0, None).unwrap();
    // The same request arriving from a carrier peer that opened nothing (peer 7; the member's session is peer 0's).
    let back: Vec<Vec<u8>> = docs.iter().flat_map(|d| far.take(7, d)).collect();
    assert_eq!(back.len(), 1);
    assert_eq!(wire::read_refused(&back[0]), Some(Why::NoSession));
    // A member whose far device has nobody attested on it: refused at the hello.
    let mut empty = Far::new(key(2), &chain, None, WHOLE);
    let (mut op, hello) = OperatorEnd::open(&a, &fleet_key, &chain, &pk(&empty.key), WHOLE).unwrap();
    assert_eq!(carry(&mut op, &mut empty, alloc::vec![hello]), Got::Refused(Why::NobodyHere));
    assert!(op.ask(&verbs::named("sources").unwrap().0, None).is_none());
    assert!(far.did.is_empty() && empty.did.is_empty());
}

#[test]
fn a_member_on_an_older_epoch_after_a_rotation_is_refused_until_it_attests_again() {
    let (a, old_key, chain, mut far, seed) = two_attested(WHOLE);
    // The fleet rotates its key (as a revoke does): the far device, attested, holds the new one.
    let new_key = rotate(&seed, &far.key.clone(), 2, &chain.fold().unwrap());
    far.epoch = Some(pq::epoch_bundle(&new_key).public());
    // The origin still signs with the key of its last attest.
    let (mut op, hello) = OperatorEnd::open(&a, &old_key, &chain, &pk(&far.key), WHOLE).unwrap();
    assert_eq!(carry(&mut op, &mut far, alloc::vec![hello]), Got::Refused(Why::LockedOut));
    assert_eq!(far.end.sessions(), 0);
    // Attested again, it opens its wrap of the new fan-out and is in.
    let fresh = attest(&seed, &a).unwrap();
    assert_eq!(fresh, new_key);
    let mut op = opened(&a, &fresh, &chain, &mut far, WHOLE);
    assert_eq!(facts::read(&blob_of(ask(&mut op, &mut far, "facts"))).unwrap(), the_facts());
}

#[test]
fn a_member_the_fleet_locked_out_has_no_key_to_open_and_no_way_in_with_the_old_one() {
    let (a, b, c) = (key(1), key(2), key(3));
    let mut chain = fleet(&a, &[&b, &c]);
    let seed = Seed::default();
    let old_key = rotate(&seed, &a, 1, &chain.fold().unwrap());
    // The fleet locks `c` out: the chain says so, and the key rotates to the members left.
    chain.lock(&a, pk(&c), 900);
    let left: Vec<[u8; 32]> = chain.fold().unwrap().into_iter().filter(|m| !chain.locked_out().unwrap().contains(m)).collect();
    let new_key = rotate(&seed, &a, 2, &left);
    let mut far = Far::new(b, &chain, Some(new_key), WHOLE);
    // The new fan-out holds no wrap for it: its attest yields no key, and with no key there is no hello to make.
    assert_eq!(attest(&seed, &c), None);
    // With the key it still remembers, the chain refuses it before the epoch is even looked at.
    let (mut op, hello) = OperatorEnd::open(&c, &old_key, &chain, &pk(&far.key), WHOLE).unwrap();
    assert_eq!(carry(&mut op, &mut far, alloc::vec![hello]), Got::Refused(Why::LockedOut));
    assert_eq!(far.end.sessions(), 0);
}

#[test]
fn a_replayed_request_names_nothing() {
    let (a, fleet_key, chain, mut far, _) = two_attested(WHOLE);
    let mut op = opened(&a, &fleet_key, &chain, &mut far, WHOLE);
    let docs = op.ask(bridge::verb("restart").unwrap(), None).unwrap();
    let captured = docs.clone();
    assert_eq!(carry(&mut op, &mut far, docs), Got::Answer { verdict: Verdict::Done, value: [0; 32], blob: None });
    // The same bytes again, from the same carrier peer: the last request's second copy, which gets no answer and does nothing twice.
    assert!(far.take(0, &captured[0]).is_empty());
    assert_eq!(far.did, [What::Restart]);
    // Once a later request has been taken, those bytes are no longer the last request: one answer, the miss, and still nothing done.
    assert_eq!(ask(&mut op, &mut far, "restart"), Got::Answer { verdict: Verdict::Done, value: [0; 32], blob: None });
    let replies = far.take(0, &captured[0]);
    assert_eq!(replies.len(), 1);
    assert_eq!(op.on_message(&replies[0]), Got::Noise);
    assert_eq!(far.did, [What::Restart, What::Restart]);
    // From another carrier peer they are a request with no session.
    assert_eq!(wire::read_refused(&far.take(1, &captured[0])[0]), Some(Why::NoSession));
    // And a hello replayed opens a session nobody holds the keys of: the request captured with it still names nothing there.
    assert_eq!(far.did, [What::Restart, What::Restart]);
}

#[test]
fn one_request_delivered_twice_is_answered_once_and_the_next_request_still_answers() {
    let (a, fleet_key, chain, mut far, _) = two_attested(WHOLE);
    let mut op = opened(&a, &fleet_key, &chain, &mut far, WHOLE);
    let docs = op.ask(&verbs::named("facts").unwrap().0, None).unwrap();
    // The carrier delivers the request by two paths: the far device answers the first copy and says nothing to the second.
    let first = far.take(0, &docs[0]);
    assert!(far.take(0, &docs[0]).is_empty());
    assert_eq!(far.did, [What::Facts]);
    let mut got = Got::Noise;
    for reply in first {
        got = op.on_message(&reply);
    }
    assert_eq!(facts::read(&blob_of(got)).unwrap(), the_facts());
    // The two ends still count alike.
    assert_eq!(ask(&mut op, &mut far, "restart"), Got::Answer { verdict: Verdict::Done, value: [0; 32], blob: None });
}

#[test]
fn a_replayed_hello_opens_nothing_its_sender_can_use() {
    let (a, fleet_key, chain, mut far, _) = two_attested(WHOLE);
    let (mut op, hello) = OperatorEnd::open(&a, &fleet_key, &chain, &pk(&far.key), WHOLE).unwrap();
    assert_eq!(carry(&mut op, &mut far, alloc::vec![hello.clone()]), Got::Open);
    let docs = op.ask(bridge::verb("restart").unwrap(), None).unwrap();
    // An eavesdropper replays the hello from its own carrier address, then the request it captured.
    assert_eq!(wire::kind(&far.take(7, &hello)[0]), Some(wire::Kind::Welcome));
    // The far device made fresh keys for that session; the captured request was made under the first session's.
    let replies = far.take(7, &docs[0]);
    assert_eq!(replies.len(), 1);
    assert!(far.did.is_empty(), "the replayed request did nothing");
    // The origin's own session is untouched.
    assert_eq!(carry(&mut op, &mut far, docs), Got::Answer { verdict: Verdict::Done, value: [0; 32], blob: None });
}

#[test]
fn a_request_with_a_wrong_count_names_nothing() {
    let (a, fleet_key, chain, mut far, _) = two_attested(WHOLE);
    // The bridge's own operator, so the test holds the count: the hello and welcome by hand.
    let (opening, hello) = bridge::hello(&a, &fleet_key, &chain, &pk(&far.key)).unwrap();
    let welcome = far.take(0, &hello).remove(0);
    let mut raw = opening.finish(&chain, &welcome).unwrap();
    // Count zero is taken and done; its answer is lost on the way, so this side never moves its count.
    let first = raw.ask(bridge::verb("restart").unwrap(), None).unwrap();
    assert_eq!(far.take(0, &first.request).len(), 1);
    assert_eq!(far.did, [What::Restart]);
    // Asked again at zero while the far device waits at one: nothing, whatever the verb.
    let again = raw.ask(&verbs::named("facts").unwrap().0, None).unwrap();
    assert_eq!(again.count, 0);
    let miss = far.take(0, &again.request);
    assert_eq!(raw.answered(&miss[0]), Some((Verdict::Nothing, [0; 32])));
    assert_eq!(far.did, [What::Restart]);
    // The counts stand apart for good: the session is dropped and another opened (BRIDGE.md section 4).
    let mut op = opened(&a, &fleet_key, &chain, &mut far, WHOLE);
    assert_eq!(facts::read(&blob_of(ask(&mut op, &mut far, "facts"))).unwrap(), the_facts());
}

#[test]
fn after_the_origins_lock_nothing_is_asked() {
    let (a, fleet_key, chain, mut far, _) = two_attested(WHOLE);
    let mut op = opened(&a, &fleet_key, &chain, &mut far, WHOLE);
    assert_eq!(facts::read(&blob_of(ask(&mut op, &mut far, "facts"))).unwrap(), the_facts());
    // The lock: the session's keys are overwritten with it.
    op.lock();
    assert!(!op.ready());
    assert!(op.ask(&verbs::named("facts").unwrap().0, None).is_none());
    assert!(op.ask(bridge::verb("restart").unwrap(), None).is_none());
    // A welcome or an answer that arrives late is read as nothing.
    let (_, hello) = OperatorEnd::open(&a, &fleet_key, &chain, &pk(&far.key), WHOLE).unwrap();
    let welcome = far.take(0, &hello).remove(0);
    assert_eq!(op.on_message(&welcome), Got::Noise);
    assert_eq!(far.did, [What::Facts]);
}

#[test]
fn after_the_far_devices_lock_its_sessions_are_gone() {
    let (a, fleet_key, chain, mut far, _) = two_attested(WHOLE);
    let mut op = opened(&a, &fleet_key, &chain, &mut far, WHOLE);
    // The far device locks: its identity service drops every session and holds no fleet key.
    far.end.lock();
    far.epoch = None;
    assert_eq!(far.end.sessions(), 0);
    assert_eq!(ask(&mut op, &mut far, "facts"), Got::Refused(Why::NoSession));
    // A hello finds nobody attested, and (until the anchor is built) nothing to check it with.
    let (mut again, hello) = OperatorEnd::open(&a, &fleet_key, &chain, &pk(&far.key), WHOLE).unwrap();
    assert_eq!(carry(&mut again, &mut far, alloc::vec![hello]), Got::Refused(Why::NobodyHere));
    assert!(far.did.is_empty());
}

/// Device remote control (the owner, 2026-12-08: "hence why it's off by default for a new device."): a far device's end starts with it off and opens no session, whoever asks and whatever it proves; the origin is told why.
#[test]
fn with_remote_control_off_no_session_opens_and_the_origin_is_told_why() {
    let (a, fleet_key, chain, mut far, _) = two_attested(WHOLE);
    // A new device: the end as it is made, before anything says the switch is on.
    far.end = HostEnd::new(WHOLE, pk(&far.key));
    assert!(!far.end.controlled());
    let (mut op, hello) = OperatorEnd::open(&a, &fleet_key, &chain, &pk(&far.key), WHOLE).unwrap();
    assert_eq!(carry(&mut op, &mut far, alloc::vec![hello.clone()]), Got::Refused(Why::RemoteOff));
    assert!(!op.ready());
    assert_eq!(far.end.sessions(), 0);
    // With nobody attested there the answer is the same: the switch is said first.
    far.epoch = None;
    let (mut locked, again) = OperatorEnd::open(&a, &fleet_key, &chain, &pk(&far.key), WHOLE).unwrap();
    assert_eq!(carry(&mut locked, &mut far, alloc::vec![again]), Got::Refused(Why::RemoteOff));
    // Which device this is stays answered: it is public, and the hello that must name it opens nothing here.
    assert_eq!(wire::read_here(&far.take(0, &wire::who()).remove(0)), Some(pk(&far.key)));
    assert!(far.did.is_empty());
    // The words the bridge prints say where it is turned on.
    assert!(Why::RemoteOff.words().contains("device remote control is off on that device"));
    assert_eq!(wire::read_refused(&wire::refused(Why::RemoteOff)), Some(Why::RemoteOff));
}

/// Turned on (its person's approve on that device), the same hello's sender opens a session with a fresh hello and is answered.
#[test]
fn with_remote_control_on_a_session_opens() {
    let (a, fleet_key, chain, mut far, _) = two_attested(WHOLE);
    far.end = HostEnd::new(WHOLE, pk(&far.key));
    let (mut op, hello) = OperatorEnd::open(&a, &fleet_key, &chain, &pk(&far.key), WHOLE).unwrap();
    assert_eq!(carry(&mut op, &mut far, alloc::vec![hello]), Got::Refused(Why::RemoteOff));
    far.end.control(true);
    assert!(far.end.controlled());
    // On opens nothing by itself.
    assert_eq!(far.end.sessions(), 0);
    let mut op = opened(&a, &fleet_key, &chain, &mut far, WHOLE);
    assert_eq!(far.end.sessions(), 1);
    assert_eq!(facts::read(&blob_of(ask(&mut op, &mut far, "facts"))).unwrap(), the_facts());
    assert_eq!(far.did, [What::Facts]);
}

/// Turned off while a session is open, that session ends at once: its keys are dropped with it, a request of it is refused with the reason, and a job it had under way answers nothing.
#[test]
fn remote_control_turned_off_ends_an_open_session_at_once() {
    let (a, fleet_key, chain, mut far, _) = two_attested(WHOLE);
    let mut op = opened(&a, &fleet_key, &chain, &mut far, WHOLE);
    assert_eq!(facts::read(&blob_of(ask(&mut op, &mut far, "facts"))).unwrap(), the_facts());
    // A job taken before the switch went off, answered after it.
    let docs = op.ask(bridge::verb("log").unwrap(), None).unwrap();
    let Step::Do(job) = far.end.on_message(&0u8, &docs[0], Some(&Fleet { signer: &far.key, chain: &far.chain, epoch: far.epoch.as_ref().unwrap() })) else { panic!("the log is a job") };
    far.end.control(false);
    assert_eq!(far.end.sessions(), 0);
    assert!(far.end.answer_blob(&job, Some(b"a log")).is_empty());
    assert!(far.end.answer(&job, true).is_empty());
    // A request of the session that was open is refused with the reason, and so is a fresh hello; nothing is done for either.
    assert_eq!(wire::read_refused(&far.take(0, &docs[0]).remove(0)), Some(Why::RemoteOff));
    assert_eq!(opened_fresh(&a, &fleet_key, &chain, &mut far), Got::Refused(Why::RemoteOff));
    assert_eq!(far.did, [What::Facts]);
    // On again: the old session stays gone (a request of it names no session), and a fresh hello opens one.
    far.end.control(true);
    assert_eq!(wire::read_refused(&far.take(0, &docs[0]).remove(0)), Some(Why::NoSession));
    let mut again = opened(&a, &fleet_key, &chain, &mut far, WHOLE);
    assert_eq!(facts::read(&blob_of(ask(&mut again, &mut far, "facts"))).unwrap(), the_facts());
}

/// A fresh hello from `a` carried to the far device: what the origin makes of the reply.
fn opened_fresh(a: &Keypair, fleet_key: &[u8; 32], chain: &MembershipBlob, far: &mut Far) -> Got {
    let (mut op, hello) = OperatorEnd::open(a, fleet_key, chain, &pk(&far.key), WHOLE).unwrap();
    carry(&mut op, far, alloc::vec![hello])
}

#[test]
fn an_answer_altered_on_the_wire_is_not_an_answer() {
    let (a, fleet_key, chain, mut far, _) = two_attested(WHOLE);
    let mut op = opened(&a, &fleet_key, &chain, &mut far, WHOLE);
    let docs = op.ask(bridge::verb("restart").unwrap(), None).unwrap();
    let answer = far.take(0, &docs[0]).remove(0);
    // Any one byte of the answer changed: never an answer, and nothing moves.
    for at in 0..answer.len() {
        let mut bent = answer.clone();
        bent[at] ^= 1;
        match op.on_message(&bent) {
            Got::Noise => {}
            // A changed byte outside what the answer says (the document's own stamp) leaves it saying the same thing.
            Got::Answer { verdict: Verdict::Done, value, blob: None } if value == [0; 32] => {
                assert!(op.ready());
                return;
            }
            other => panic!("byte {at} changed made {other:?}"),
        }
    }
    // The answer itself, unaltered, is still good afterwards.
    assert_eq!(op.on_message(&answer), Got::Answer { verdict: Verdict::Done, value: [0; 32], blob: None });
}

#[test]
fn a_blob_altered_on_the_wire_breaks_the_session_and_is_never_handed_over() {
    let (a, fleet_key, chain, mut far, _) = two_attested(WHOLE);
    let mut op = opened(&a, &fleet_key, &chain, &mut far, WHOLE);
    let docs = op.ask(&verbs::named("facts").unwrap().0, None).unwrap();
    let mut replies = far.take(0, &docs[0]);
    assert_eq!(replies.len(), 2, "one piece, then the answer");
    // The sealed bytes with one bit changed, carried in a well-formed piece.
    let s = {
        let (h, end) = vsf::file_format::VsfHeader::decode(&replies[0]).unwrap();
        h.primary_section(&replies[0], end).unwrap()
    };
    let Some(vsf::VsfType::v(b'e', sealed)) = s.get_field("b").and_then(|f| f.values.first()) else { panic!("a piece carries its bytes") };
    let mut bent = sealed.clone();
    bent[0] ^= 1;
    replies[0] = wire::pieces(0, Way::Answer, &bent, WHOLE).remove(0);
    assert_eq!(op.on_message(&replies[0]), Got::Waiting);
    assert!(matches!(op.on_message(&replies[1]), Got::Broken(_)));
    // Broken is closed: nothing more is asked on it.
    assert!(op.ask(&verbs::named("facts").unwrap().0, None).is_none());
}

#[test]
fn a_blob_travels_in_pieces_in_whatever_order_the_carrier_delivers_them() {
    // A carrier whose frames hold 64 bytes of a blob.
    let (a, fleet_key, chain, mut far, _) = two_attested(1 << 6);
    let mut op = opened(&a, &fleet_key, &chain, &mut far, 1 << 6);
    let docs = op.ask(bridge::verb("log").unwrap(), None).unwrap();
    let mut replies = far.take(0, &docs[0]);
    assert!(replies.len() > 4, "the log went out in several pieces and an answer");
    // The answer first, then the pieces last to first, one of them twice.
    replies.reverse();
    let repeat = replies[1].clone();
    replies.insert(2, repeat);
    let mut got = Got::Noise;
    for (k, r) in replies.iter().enumerate() {
        got = op.on_message(r);
        if k + 1 < replies.len() {
            assert!(matches!(got, Got::Waiting | Got::Noise), "piece {k}: {got:?}");
        }
    }
    let log = ferros_ledger::devlog::read(&blob_of(got)).unwrap();
    assert_eq!(log.console, "kernel: up\nfgtw: bound\n");
}

#[test]
fn a_carrier_that_does_not_say_which_device_it_reached_is_asked() {
    let (a, fleet_key, chain, mut far, _) = two_attested(WHOLE);
    // Asked attested or not: the key is public, and the welcome is what proves it.
    let here = far.take(0, &wire::who()).remove(0);
    assert_eq!(wire::read_here(&here), Some(pk(&far.key)));
    // A carrier that lies about it gets a hello made for another device, and nothing opens.
    let (mut op, hello) = OperatorEnd::open(&a, &fleet_key, &chain, &pk(&a), WHOLE).unwrap();
    assert_eq!(carry(&mut op, &mut far, alloc::vec![hello]), Got::Refused(Why::BadSignature));
}

#[test]
fn a_piece_that_lies_about_the_whole_is_dropped() {
    let mut blob = wire::Incoming::new(3, Way::Answer);
    let good = wire::pieces(3, Way::Answer, &[1, 2, 3, 4, 5, 6], 4);
    assert_eq!(good.len(), 2);
    assert!(blob.take(&good[1]));
    // Another request's piece, the other way's, and one of another length than the first said.
    assert!(!blob.take(&wire::pieces(4, Way::Answer, &[9; 6], 8)[0]));
    assert!(!blob.take(&wire::pieces(3, Way::Argument, &[9; 6], 8)[0]));
    assert!(!blob.take(&wire::pieces(3, Way::Answer, &[9; 7], 8)[0]));
    assert!(blob.whole().is_none());
    assert!(blob.take(&good[0]));
    assert_eq!(blob.whole().as_deref(), Some(&[1u8, 2, 3, 4, 5, 6][..]));
    // An empty blob is one piece and is whole.
    let mut empty = wire::Incoming::new(0, Way::Answer);
    assert!(empty.take(&wire::pieces(0, Way::Answer, &[], 4)[0]));
    assert_eq!(empty.whole().as_deref(), Some(&[][..]));
}

#[test]
fn a_hello_is_good_at_the_device_it_names_only() {
    let (a, b, c) = (key(1), key(2), key(3));
    let chain = fleet(&a, &[&b, &c]);
    let seed = Seed::default();
    let fleet_key = rotate(&seed, &a, 1, &chain.fold().unwrap());
    let mut far_c = Far::new(c, &chain, Some(fleet_key), WHOLE);
    // Made for `b`, carried to `c`: `c` is a member too, attested too, and the signature still does not fit.
    let (mut op, hello) = OperatorEnd::open(&a, &fleet_key, &chain, &pk(&b), WHOLE).unwrap();
    assert_eq!(carry(&mut op, &mut far_c, alloc::vec![hello]), Got::Refused(Why::BadSignature));
    // And a welcome from `c` to a hello it was sent for `c` is no welcome to the session opened for `b`.
    let (_, to_c) = OperatorEnd::open(&a, &fleet_key, &chain, &pk(&far_c.key), WHOLE).unwrap();
    let from_c = far_c.take(0, &to_c).remove(0);
    assert!(matches!(op.on_message(&from_c), Got::Broken(_)));
}

#[test]
fn one_hello_delivered_twice_is_one_session_and_the_second_copy_gets_the_same_welcome() {
    let (a, fleet_key, chain, mut far, _) = two_attested(WHOLE);
    let (mut op, hello) = OperatorEnd::open(&a, &fleet_key, &chain, &pk(&far.key), WHOLE).unwrap();
    // The carrier delivers the hello by two paths: the far device answers both copies with one welcome.
    let first = far.take(0, &hello);
    let second = far.take(0, &hello);
    assert_eq!(wire::kind(&first[0]), Some(wire::Kind::Welcome));
    assert_eq!(first, second);
    assert_eq!(far.end.sessions(), 1);
    // The origin takes the first welcome, and its request is answered: both ends hold the same keys.
    assert_eq!(op.on_message(&first[0]), Got::Open);
    assert_eq!(ask(&mut op, &mut far, "restart"), Got::Answer { verdict: Verdict::Done, value: [0; 32], blob: None });
}

#[test]
fn a_new_hello_from_a_peer_replaces_its_session_and_a_job_of_the_old_one_answers_nothing() {
    let (a, fleet_key, chain, mut far, _) = two_attested(WHOLE);
    let mut op = opened(&a, &fleet_key, &chain, &mut far, WHOLE);
    let docs = op.ask(&verbs::named("facts").unwrap().0, None).unwrap();
    // The far device takes the request and is still at work on it.
    let fleet_epoch = far.epoch.clone().unwrap();
    let fleet = Fleet { signer: &far.key, chain: &far.chain, epoch: &fleet_epoch };
    let Step::Do(job) = far.end.on_message(&0u8, &docs[0], Some(&fleet)) else { panic!("facts is a job") };
    // The origin gave up and opened again from the same carrier peer.
    let (_, hello) = OperatorEnd::open(&a, &fleet_key, &chain, &pk(&far.key), WHOLE).unwrap();
    assert!(matches!(far.end.on_message(&0u8, &hello, Some(&fleet)), Step::Send(_)));
    assert_eq!(far.end.sessions(), 1);
    // The old job's answer goes nowhere: it would be sealed under keys nobody holds any more.
    assert!(far.end.answer_blob(&job, Some(b"late")).is_empty());
}

#[test]
fn every_verb_of_the_table_has_its_own_identity() {
    let table = verbs::table();
    for (k, (a, _)) in table.iter().enumerate() {
        for (b, _) in &table[k + 1..] {
            assert_ne!(a.id(), b.id(), "{} and {}", a.name, b.name);
        }
    }
    // Every row is a line of the fleet's list, but ferros's one own under its own domain.
    assert!(table.iter().all(|(v, _)| bridge::verb(v.name).map(|f| f.id()) == Some(v.id()) || (*v == verbs::CABLE && v.domain == verbs::DOMAIN)));
    assert_eq!(table.len(), 9);
}

/// A network of two homes for the wide-area test: each device behind its own address-translating router, which lets a datagram in only from an address its device has sent to (a punched hole).
struct Homes {
    /// (the device's own address, its router's public address for it), the origin's then the far device's.
    at: [(std::net::SocketAddr, std::net::SocketAddr); 2],
    /// Holes open: (the device, the far public address it sent to).
    holes: Vec<(usize, std::net::SocketAddr)>,
}

impl Homes {
    /// `who` sends to `to`: Some(the address the receiver sees it from) when it arrives at the other device, None when a router dropped it.
    fn send(&mut self, who: usize, to: std::net::SocketAddr) -> Option<std::net::SocketAddr> {
        let other = 1 - who;
        self.holes.push((who, to));
        // Delivered only at the other's public address, and only thru a hole the other opened toward this one's public address; a private address of another home goes nowhere.
        (to == self.at[other].1 && self.holes.contains(&(other, self.at[who].1))).then_some(self.at[who].1)
    }
}

#[test]
fn a_session_opens_over_the_address_a_punch_proved_between_two_homes() {
    use fgtw::traverse::gather::{gather_own_candidates, gather_peer_candidates, LanPolicy, PeerEndpoint};
    use fgtw::traverse::{PunchMessage, ReflexiveState};
    use std::net::{Ipv4Addr, SocketAddr};

    let (a, fleet_key, chain, mut far, _) = two_attested(1 << 10);
    let keys = [&a, &far.key.clone()];
    let lan = [Ipv4Addr::new(10, 0, 0, 5), Ipv4Addr::new(192, 168, 1, 20)];
    let port = 4383;
    let public: [SocketAddr; 2] = ["198.51.100.9:50000".parse().unwrap(), "203.0.113.7:40001".parse().unwrap()];
    let mut homes = Homes { at: [(SocketAddr::new(lan[0].into(), port), public[0]), (SocketAddr::new(lan[1].into(), port), public[1])], holes: Vec::new() };

    // What each device publishes of itself (a phonebook record, signed by its device key): its reflexive address and its own.
    let own: Vec<PeerEndpoint> = (0..2).map(|k| {
        let set = gather_own_candidates(Some(public[k]), Some(lan[k]), port);
        assert_eq!(set.best_pair().unwrap().0.ip(), std::net::IpAddr::V4(lan[k]), "a device's own address outranks its reflexive one");
        PeerEndpoint { public: Some(public[k]), lan: Some(SocketAddr::new(lan[k].into(), port)) }
    }).collect();
    // What each punches toward: the other's record, its private address left out because it is of another home's network.
    let toward: Vec<SocketAddr> = (0..2).map(|k| {
        let set = gather_peer_candidates(&[own[1 - k]], None, LanPolicy::SameSubnetAs(Some(lan[k])));
        assert_eq!(set.best_pair(), Some((public[1 - k], None)));
        public[1 - k]
    }).collect();

    // A probe, a whole file signed by the device key (fgtw's `PunchMessage`, a signed frame since 2026-12-22); `ask` is the value its acknowledgement echoes.
    let probe = |k: usize| PunchMessage::Probe { timestamp: 0, sender_pubkey: pk(keys[k]), ask: [k as u8 + 1; 32] }.to_vsf_bytes(keys[k]).unwrap();
    // The origin's first probe is dropped at the far router (no hole yet), and opens the origin's own hole.
    assert_eq!(homes.send(0, toward[0]), None);
    // The far device's probe passes thru that hole, and opens its own.
    let seen = homes.send(1, toward[1]).expect("the far device's probe passes the hole the origin opened");
    // The reader verifies the file's signature and names its signer as the sender.
    let Some(PunchMessage::Probe { sender_pubkey, ask, .. }) = PunchMessage::from_vsf_bytes(&probe(1)).unwrap() else { panic!("not a probe") };
    // The origin holds the probe to the chain: a current member's device key.
    assert_eq!(sender_pubkey, pk(keys[1]));
    assert!(chain.fold().unwrap().contains(&sender_pubkey));
    // A probe with a byte changed is refused.
    let mut bent = probe(1);
    let last = bent.len() - 1;
    bent[last] ^= 1;
    assert!(!matches!(PunchMessage::from_vsf_bytes(&bent), Ok(Some(_))));
    // Its acknowledgement echoes the probe's `ask`, says where the probe came from, and goes back the way it came.
    let ack = PunchMessage::ProbeAck { timestamp: 0, responder_pubkey: pk(keys[0]), ask, observed_addr: seen }.to_vsf_bytes(keys[0]).unwrap();
    assert!(homes.send(0, seen).is_some(), "the acknowledgement passes the hole the far device opened");
    let Some(PunchMessage::ProbeAck { observed_addr, responder_pubkey, .. }) = PunchMessage::from_vsf_bytes(&ack).unwrap() else { panic!("not an acknowledgement") };
    // The far device learns its own public address from a member of its fleet.
    let mut reflexive = ReflexiveState::new();
    assert_eq!(reflexive.record(observed_addr, responder_pubkey, true), Some(public[1]));
    assert_eq!(reflexive.v4(), Some(public[1]));

    // The path is proved both ways: the session's documents go over it, each one a datagram's worth or cut to the carrier's piece, and every verb answers as on a cable.
    let (mut op, hello) = OperatorEnd::open(&a, &fleet_key, &chain, &pk(&far.key), 1 << 10).unwrap();
    let mut over = |op: &mut OperatorEnd, far: &mut Far, docs: Vec<Vec<u8>>| {
        let mut got = Got::Noise;
        for d in docs {
            let from = homes.send(0, toward[0]).expect("the origin's documents pass");
            assert_eq!(from, public[0]);
            for reply in far.take(0, &d) {
                assert!(homes.send(1, from).is_some(), "the far device's documents pass");
                got = op.on_message(&reply);
            }
        }
        got
    };
    assert_eq!(over(&mut op, &mut far, alloc::vec![hello]), Got::Open);
    let (verb, _) = verbs::named("facts").unwrap();
    let docs = op.ask(&verb, None).unwrap();
    assert_eq!(facts::read(&blob_of(over(&mut op, &mut far, docs))).unwrap(), the_facts());
    let (verb, _) = verbs::named("log").unwrap();
    let docs = op.ask(&verb, None).unwrap();
    assert!(ferros_ledger::devlog::read(&blob_of(over(&mut op, &mut far, docs))).is_ok());
}

/// A frame as the display holds one: a u64 a pixel, R, G, B, A at 16 bits from the low end, white at 2^14, rows top first.
fn synthetic_frame(width: usize, height: usize) -> Vec<u8> {
    let mut out = Vec::new();
    for i in 0..(width * height) as u64 {
        // Every channel its own ramp, past white in places (the headroom), alpha opaque.
        let (r, g, b) = (i * 997 % 40000, i * 613 % 16385, (i * 31 + 7) % 65536);
        out.extend_from_slice(&(r | g << 16 | b << 32 | 1u64 << 62).to_le_bytes());
    }
    out
}

#[test]
fn the_screen_is_the_visual_screencap_writes_and_rides_the_session_in_pieces() {
    use crate::screen::Screen;
    use vsf::colour::convert::delinearize_gamma2tanh_bits_f32;
    let (w, h) = (37, 23);
    let frame = synthetic_frame(w, h);
    // Taken in as the display's replies hand it over: runs that end inside a pixel.
    let mut screen = Screen::new(w, h).unwrap();
    assert_eq!(screen.bytes(), frame.len());
    for run in frame.chunks(1001) {
        assert!(screen.feed(run));
    }
    let doc = screen.document().unwrap();

    // Over the session, a carrier of 2^9 byte pieces, the far device answering with this very document.
    let (a, fleet_key, chain, mut far, _) = two_attested(1 << 9);
    far.shown = Some(doc.clone());
    let mut op = opened(&a, &fleet_key, &chain, &mut far, 1 << 9);
    let got = blob_of(ask(&mut op, &mut far, "screen"));
    assert_eq!(got, doc);
    assert_eq!(far.did, [What::Screen]);

    // Read as any viewer reads it: one Display plane, VSF RGB, gamma2tanh at 16 bits, planar, each sample the code tools/screencap computes for that working value.
    let v = vsf::visual::Visual::read(&got).unwrap();
    assert_eq!((v.title.as_str(), v.planes.len()), ("ferros screen", 1));
    let plane = &v.planes[0];
    assert_eq!((plane.width, plane.height, plane.name.as_str()), (w, h, "canvas"));
    let packed = plane.packed_samples().unwrap();
    assert_eq!((packed.bit_depth, packed.shape.as_slice()), (16, &[3, h, w][..]));
    let samples = packed.unpack().into_u64();
    for i in 0..w * h {
        let p = u64::from_le_bytes(frame[i * 8..i * 8 + 8].try_into().unwrap());
        for c in 0..3 {
            let x = (p >> (16 * c)) as u16 as f32 / 16384.;
            assert_eq!(samples[c * w * h + i], delinearize_gamma2tanh_bits_f32(x * x, 16) as u64, "pixel {i} channel {c}");
        }
    }
}

#[test]
fn a_frame_that_comes_short_or_long_is_no_screen() {
    use crate::screen::Screen;
    let frame = synthetic_frame(4, 4);
    let mut short = Screen::new(4, 4).unwrap();
    assert!(short.feed(&frame[..frame.len() - 3]));
    assert!(short.document().is_err());
    let mut long = Screen::new(4, 4).unwrap();
    assert!(long.feed(&frame));
    assert!(!long.feed(&[0]));
    assert!(Screen::new(0, 9).is_none());
    assert!(Screen::new(usize::MAX, 2).is_none());
}

#[test]
fn a_session_rides_an_attest_held_by_another_process_and_holds_none_of_its_keys() {
    let (a, fleet_key, chain, mut far, seed) = two_attested(WHOLE);
    let host = pk(&far.key);
    let fan = seed.0.borrow().clone().unwrap();
    // The session's holder: a fresh half, and a request naming the host. The attest's holder (`a`, with the fleet key) reads it and signs.
    let (half, public) = bridge::Half::new();
    let request = bridge::sign_request(&host, &public).unwrap();
    let (asked_host, asked_x) = bridge::sign_asked(&request).unwrap();
    assert_eq!((asked_host, asked_x), (host, public));
    let hello = bridge::hello_for(&a, &fleet_key, &chain, &asked_host, &asked_x, &fan).unwrap();
    let mut op = OperatorEnd::riding(half, &hello, &host, WHOLE).unwrap();
    assert_eq!(carry(&mut op, &mut far, alloc::vec![hello.clone()]), Got::Open);
    let f = facts::read(&blob_of(ask(&mut op, &mut far, "facts"))).unwrap();
    assert_eq!(f.board, Some(1));

    // A hello signed over another half's key opens nothing here: its session is not this process's to hold.
    let (other, _) = bridge::Half::new();
    assert!(OperatorEnd::riding(other, &hello, &host, WHOLE).is_err());
    // A hello that carries no chain is not one the holder makes for another process.
    let (half, _) = bridge::Half::new();
    let (_, bare) = OperatorEnd::open(&a, &fleet_key, &chain, &host, WHOLE).unwrap();
    assert!(OperatorEnd::riding(half, &bare, &host, WHOLE).is_err());
    // The holder that signs nothing says why, and that answer is no hello.
    for why in [bridge::Unsigned::NobodyAttested, bridge::Unsigned::BridgeOff, bridge::Unsigned::Refused] {
        let answer = bridge::unsigned(why).unwrap();
        assert_eq!(bridge::unsigned_why(&answer), Some(why));
        let (half, _) = bridge::Half::new();
        assert!(OperatorEnd::riding(half, &answer, &host, WHOLE).is_err());
    }
    assert_eq!(bridge::unsigned_why(&hello), None);
}

/// A capsule's stand-in: bytes that are no VSF, long enough to travel in many pieces.
fn a_capsule(len: usize) -> Vec<u8> {
    (0..len).map(|k| (k * 7 + k / 251) as u8).collect()
}

#[test]
fn a_stow_carries_its_capsule_whole_and_is_answered_once_the_far_device_has_it() {
    let piece = 1 << 8;
    let (a, fleet_key, chain, mut far, _) = two_attested(piece);
    let mut op = opened(&a, &fleet_key, &chain, &mut far, piece);
    let capsule = a_capsule(5 << 8);
    let (stow, _) = verbs::named("stow").unwrap();
    // The origin sends the pieces, then the request: nothing comes back until the request names the blob.
    let docs = op.ask(&stow, Some(&capsule)).unwrap();
    assert!(docs.len() > 5, "the capsule travels in pieces");
    let (request, pieces) = docs.split_last().unwrap();
    for p in pieces {
        assert!(far.take(0, p).is_empty());
    }
    assert!(far.stowed.is_empty());
    let replies = far.take(0, request);
    assert_eq!(far.stowed, [capsule.clone()]);
    assert_eq!(op.on_message(&replies[0]), Got::Answer { verdict: Verdict::Done, value: [0; 32], blob: None });

    // The other order, as a carrier may deliver it: the request first, the pieces after, the last one first.
    let docs = op.ask(&stow, Some(&capsule)).unwrap();
    let (request, pieces) = docs.split_last().unwrap();
    assert!(far.take(0, request).is_empty());
    let mut last = Vec::new();
    for p in pieces.iter().rev() {
        assert_eq!(far.stowed.len(), 1, "nothing is handed over before the last piece");
        last = far.take(0, p);
    }
    assert_eq!(far.stowed.len(), 2);
    assert_eq!(far.stowed[1], capsule);
    assert_eq!(op.on_message(&last[0]), Got::Answer { verdict: Verdict::Done, value: [0; 32], blob: None });

    // The stower's refusal is the verb's failure, and the session goes on.
    let docs = op.ask(&stow, Some(&[])).unwrap();
    assert_eq!(carry(&mut op, &mut far, docs), Got::Answer { verdict: Verdict::Failed, value: [0; 32], blob: None });
    assert_eq!(facts::read(&blob_of(ask(&mut op, &mut far, "facts"))).unwrap(), the_facts());
}

#[test]
fn a_stow_asked_with_no_capsule_is_no_request_and_one_altered_on_the_wire_is_never_handed_over() {
    let (a, fleet_key, chain, mut far, _) = two_attested(WHOLE);
    let mut op = opened(&a, &fleet_key, &chain, &mut far, WHOLE);
    let (stow, _) = verbs::named("stow").unwrap();
    // A verb that takes a blob is asked with one or not at all.
    assert!(op.ask(&stow, None).is_none());

    // The sealed argument with one bit changed, carried in a well-formed piece: the far device answers failed and stows nothing.
    let capsule = a_capsule(1 << 9);
    let docs = op.ask(&stow, Some(&capsule)).unwrap();
    assert_eq!(docs.len(), 2);
    let s = {
        let (h, end) = vsf::file_format::VsfHeader::decode(&docs[0]).unwrap();
        h.primary_section(&docs[0], end).unwrap()
    };
    let Some(vsf::VsfType::v(b'e', sealed)) = s.get_field("b").and_then(|f| f.values.first()) else { panic!("a piece carries its bytes") };
    let mut bent = sealed.clone();
    bent[0] ^= 1;
    let count = wire::piece_names(&docs[0]).unwrap().0;
    assert!(far.take(0, &wire::pieces(count, Way::Argument, &bent, WHOLE).remove(0)).is_empty());
    let replies = far.take(0, &docs[1]);
    assert!(far.stowed.is_empty());
    assert_eq!(op.on_message(&replies[0]), Got::Answer { verdict: Verdict::Failed, value: [0; 32], blob: None });

    // A piece from a peer with no session is dropped, and so is one going the answer's way.
    assert!(far.take(9, &docs[0]).is_empty());
    assert!(far.take(0, &wire::pieces(count + 1, Way::Answer, &bent, WHOLE).remove(0)).is_empty());
    assert_eq!(facts::read(&blob_of(ask(&mut op, &mut far, "facts"))).unwrap(), the_facts());
}

#[test]
fn the_far_devices_lock_drops_a_stow_waiting_on_its_capsule() {
    let piece = 1 << 8;
    let (a, fleet_key, chain, mut far, _) = two_attested(piece);
    let mut op = opened(&a, &fleet_key, &chain, &mut far, piece);
    let (stow, _) = verbs::named("stow").unwrap();
    let docs = op.ask(&stow, Some(&a_capsule(3 << 8))).unwrap();
    let (request, pieces) = docs.split_last().unwrap();
    assert!(far.take(0, request).is_empty());
    assert!(far.take(0, &pieces[0]).is_empty());
    far.end.lock();
    for p in &pieces[1..] {
        assert!(far.take(0, p).is_empty());
    }
    assert!(far.stowed.is_empty());
}

#[test]
fn a_cable_command_is_carried_whole_and_its_reply_comes_back_as_the_device_gave_it() {
    let piece = 1 << 8;
    let (a, fleet_key, chain, mut far, _) = two_attested(piece);
    let mut op = opened(&a, &fleet_key, &chain, &mut far, piece);
    // The verb is ferros's own, under its own domain, and no line of the fleet's list.
    assert_eq!(verbs::CABLE.domain, "ferros");
    assert!(fgtw::bridge::VERBS.iter().all(|v| v.id() != verbs::CABLE.id()));
    // A command longer than a piece, and its reply longer than one.
    let command = a_capsule(3 << 8);
    let docs = op.ask(&verbs::CABLE, Some(&command)).unwrap();
    let reply = crate::cable::read(&blob_of(carry(&mut op, &mut far, docs))).unwrap();
    assert_eq!(far.carried, [command.clone()]);
    assert_eq!(reply, Some(command.iter().rev().copied().collect::<Vec<u8>>()));
    // A short one, in one piece.
    let docs = op.ask(&verbs::CABLE, Some(&[1, 2, 3])).unwrap();
    assert_eq!(crate::cable::read(&blob_of(carry(&mut op, &mut far, docs))).unwrap(), Some(alloc::vec![3, 2, 1]));
    // A command the device handed to nothing is the verb's failure, and the session goes on.
    let docs = op.ask(&verbs::CABLE, Some(&[0xFF, 1])).unwrap();
    assert_eq!(carry(&mut op, &mut far, docs), Got::Answer { verdict: Verdict::Failed, value: [0; 32], blob: None });
    assert_eq!(facts::read(&blob_of(ask(&mut op, &mut far, "facts"))).unwrap(), the_facts());
}

#[test]
fn a_reply_document_says_no_reply_apart_from_an_empty_one() {
    let none = crate::cable::document(None, None).unwrap();
    let empty = crate::cable::document(Some(&[]), None).unwrap();
    assert_eq!(crate::cable::read(&none).unwrap(), None);
    assert_eq!(crate::cable::read(&empty).unwrap(), Some(Vec::new()));
    // Another document is not a reply.
    assert!(crate::cable::read(&facts::document(&the_facts(), None).unwrap()).is_err());
}
