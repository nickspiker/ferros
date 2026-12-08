//! THE ORIGIN'S END: the device in hand, attested now (fgtw BRIDGE.md "the operator").
//! It can speak only with the fleet's current key, which a device holds only while a person is attested on it: with no key there is no hello to make.
//! One request in flight; an answer lost means the session is dropped and another opened, never repaired (BRIDGE.md section 4).

use crate::wire::{self, Incoming, Kind, Way, Why};
use alloc::vec::Vec;
use fgtw::bridge::{self, Answers, Refusal, Verb, Verdict};
use fgtw::fleet::MembershipBlob;
use fgtw::pq::FleetSigner;

struct Flight {
    count: u64,
    answers: Answers,
    /// The answer, once it came.
    answer: Option<(Verdict, [u8; 32])>,
    /// The answer's blob, as its pieces come.
    blob: Incoming,
}

enum State {
    /// The hello is out; the welcome has not come.
    Opening(Option<bridge::Opening>),
    Open(bridge::Operator, Option<Flight>),
    /// Locked or broken: nothing more is asked or read.
    Closed,
}

/// What one document off the carrier comes to.
#[derive(Debug, PartialEq, Eq)]
pub enum Got {
    /// The session is open: the far device is a current member of the chain and signed this session.
    Open,
    /// The far device says the hello or the request opened nothing. Signed by nobody: advice for the person, never a fact acted on.
    Refused(Why),
    /// Part of an answer; the rest is on its way.
    Waiting,
    /// The request in flight is answered. `blob` is the verb's blob, opened and held to the name the answer gave it.
    Answer { verdict: Verdict, value: [u8; 32], blob: Option<Vec<u8>> },
    /// Not a document of this session at this point: dropped, nothing changed.
    Noise,
    /// The session cannot go on (a welcome that did not verify, a blob that is not the one its answer names): it is closed, and another is opened.
    Broken(&'static str),
}

/// The origin's end of one session with one far device.
pub struct OperatorEnd {
    chain: MembershipBlob,
    state: State,
    /// The most bytes of a sealed blob one document carries: the carrier's own size.
    piece: usize,
}

impl OperatorEnd {
    /// OPEN: the hello for `host`, a current member of the fleet `chain` folds, to send over the carrier.
    /// `signer` is this device; `fleet_key` is the fleet's current key, held only while a person is attested here.
    pub fn open(signer: &impl FleetSigner, fleet_key: &[u8; 32], chain: &MembershipBlob, host: &[u8; 32], piece: usize) -> Result<(Self, Vec<u8>), Refusal> {
        let (opening, hello) = bridge::hello(signer, fleet_key, chain, host)?;
        Ok((Self { chain: chain.clone(), state: State::Opening(Some(opening)), piece }, hello))
    }

    /// OPEN ON AN ATTEST HELD BY ANOTHER PROCESS of the same computer (fgtw `bridge::Half`; docs/FLEET-SESSION.md, the owner 2026-12-08: "have it ride on the local auth/attest").
    /// `half` is this process's own fresh secret; `hello` is what the attest's holder signed over its public key, for `host`, and it carries the chain.
    /// This process never holds a handle, a seed, the fleet key or a device key; the hello goes to the far device as it came.
    /// The chain is the holder's word, and the welcome is held to it: a far device that is not a current member of that chain opens nothing.
    /// Refused when the hello carries no chain or was signed over another key than this half's.
    pub fn riding(half: bridge::Half, hello: &[u8], host: &[u8; 32], piece: usize) -> Result<Self, Refusal> {
        let carried = bridge::carried(hello)?.ok_or(Refusal::BadDocument)?;
        let opening = half.opening(hello, host)?;
        Ok(Self { chain: carried.chain, state: State::Opening(Some(opening)), piece })
    }

    /// Whether the session is open and nothing is in flight.
    pub fn ready(&self) -> bool {
        matches!(self.state, State::Open(_, None))
    }

    /// THE LOCK: the session dropped, its keys overwritten. The embedding calls it at the edge that ends this device's attest; nothing is asked after it.
    pub fn lock(&mut self) {
        self.state = State::Closed;
    }

    /// ASK for `verb`: the documents to send, an argument's pieces first. `argument` is given exactly when the verb takes one.
    /// None when the session is not open, a request is in flight, or the verb is not asked for in its own shape.
    pub fn ask(&mut self, verb: &Verb, argument: Option<&[u8]>) -> Option<Vec<Vec<u8>>> {
        let State::Open(op, flight @ None) = &mut self.state else { return None };
        let asked = op.ask(verb, argument)?;
        let mut out = match &asked.argument {
            Some(sealed) => wire::pieces(asked.count, Way::Argument, sealed, self.piece),
            None => Vec::new(),
        };
        out.push(asked.request);
        *flight = Some(Flight { count: asked.count, answers: verb.answers, answer: None, blob: Incoming::new(asked.count, Way::Answer) });
        Some(out)
    }

    /// One document off the carrier.
    pub fn on_message(&mut self, bytes: &[u8]) -> Got {
        let kind = wire::kind(bytes);
        // A refusal is read in any state and changes none: it is unsigned, so a real welcome or answer may still follow it.
        if kind == Some(Kind::Refused) {
            return match wire::read_refused(bytes) {
                Some(why) => Got::Refused(why),
                None => Got::Noise,
            };
        }
        match &mut self.state {
            State::Opening(opening) => {
                if kind != Some(Kind::Welcome) {
                    return Got::Noise;
                }
                // `finish` takes the opening whole: a welcome that does not verify ends it, and another hello is made.
                let Some(o) = opening.take() else { return Got::Noise };
                match o.finish(&self.chain, bytes) {
                    Ok(op) => {
                        self.state = State::Open(op, None);
                        Got::Open
                    }
                    Err(_) => {
                        self.state = State::Closed;
                        Got::Broken("the welcome did not verify against the chain: not the device the hello named, or not a current member")
                    }
                }
            }
            State::Open(op, flight) => {
                let Some(f) = flight.as_mut() else { return Got::Noise };
                match kind {
                    Some(Kind::Blob) => {
                        if !f.blob.take(bytes) {
                            return Got::Noise;
                        }
                    }
                    Some(Kind::Answer) => {
                        if f.answer.is_some() {
                            return Got::Noise;
                        }
                        match op.answered(bytes) {
                            Some(a) => f.answer = Some(a),
                            None => return Got::Noise,
                        }
                    }
                    _ => return Got::Noise,
                }
                let Some((verdict, value)) = f.answer else { return Got::Waiting };
                if verdict != Verdict::Done || f.answers != Answers::Blob {
                    *flight = None;
                    return Got::Answer { verdict, value, blob: None };
                }
                let Some(sealed) = f.blob.whole() else { return Got::Waiting };
                match op.open_answer(f.count, &value, &sealed) {
                    Some(blob) => {
                        *flight = None;
                        Got::Answer { verdict, value, blob: Some(blob) }
                    }
                    None => {
                        self.state = State::Closed;
                        Got::Broken("the blob that came is not the one the answer names: altered on the way, or not this session's")
                    }
                }
            }
            State::Closed => Got::Noise,
        }
    }
}
