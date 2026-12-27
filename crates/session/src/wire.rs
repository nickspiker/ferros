//! What a carrier carries: whole documents, each one complete VSF file.
//! Four are the bridge's own (fgtw BRIDGE.md section 2 and 4): the hello, the welcome, a request, an answer.
//! Two are this binding's:
//! - `session_blob`: a piece of a sealed blob (an argument or an answer), so a carrier with a size of its own carries a blob of any size;
//! - `session_refused`: the far device's word that a hello opened nothing, and why;
//! - `session_who` and `session_here`: which device is on a carrier that does not say (a cable, a bare address), asked before the hello that must name it.
//!
//! A piece is sealed bytes and says nothing of them; a refusal is signed by nobody and is advice only (a forged one stops what a dropped packet stops).

use alloc::string::ToString;
use alloc::vec::Vec;
use vsf::file_format::VsfHeader;
use vsf::VsfType;

/// The bridge's own documents, by fgtw's names for them (public there since fgtw 8078980).
pub use fgtw::bridge::{ANSWER, ASK, HELLO, WELCOME};
/// This binding's documents.
pub const BLOB: &str = "session_blob";
pub const REFUSED: &str = "session_refused";
pub const WHO: &str = "session_who";
pub const HERE: &str = "session_here";

/// Which of the session's documents a carrier handed over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Hello,
    Welcome,
    Ask,
    Answer,
    Blob,
    Refused,
    /// "Which device is on this carrier?": asked before a hello, which must name the device it is for.
    Who,
    /// The answer: a device key. Signed by nobody; the welcome is what proves it.
    Here,
}

/// Whether a section name is one of the session's (a shared port sorts its frames by name before it reads them).
pub fn kind_of(name: &str) -> Option<Kind> {
    [(HELLO, Kind::Hello), (WELCOME, Kind::Welcome), (ASK, Kind::Ask), (ANSWER, Kind::Answer), (BLOB, Kind::Blob), (REFUSED, Kind::Refused), (WHO, Kind::Who), (HERE, Kind::Here)].into_iter().find(|(n, _)| *n == name).map(|(_, k)| k)
}

fn section(bytes: &[u8]) -> Option<vsf::VsfSection> {
    let (header, end) = VsfHeader::decode(bytes).ok()?;
    header.primary_section(bytes, end).ok()
}

/// Which document these bytes are, or None for anything else.
pub fn kind(bytes: &[u8]) -> Option<Kind> {
    kind_of(&section(bytes)?.name)
}

fn doc(name: &str, fields: Vec<(alloc::string::String, VsfType)>) -> Option<Vec<u8>> {
    vsf::VsfBuilder::new().creation_time_oscillations(fgtw::now_oscillations()).provenance_only().add_section(name, fields).build().ok()
}

fn unsigned(s: &vsf::VsfSection, name: &str) -> Option<u64> {
    s.get_field(name).and_then(|f| f.values.first()).and_then(|v| v.as_u64())
}

/// Which way a blob goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// From the origin, with a request.
    Argument = 0,
    /// From the far device, with an answer.
    Answer = 1,
}

/// A sealed blob as the documents that carry it: pieces of at most `most` bytes, each naming the request's count, the way, where it lies and how long the whole is.
/// `most` is the carrier's own size (what one of its frames carries well), never a limit on the blob.
pub fn pieces(count: u64, way: Way, sealed: &[u8], most: usize) -> Vec<Vec<u8>> {
    // A blob with no bytes is still one piece: the other end waits for what the answer names.
    let mut out = Vec::new();
    let mut at = 0usize;
    loop {
        let end = if sealed.len() - at > most { at + most } else { sealed.len() };
        let fields = alloc::vec![
            ("n".to_string(), VsfType::u(count as usize, false)),
            ("w".to_string(), VsfType::u(way as usize, false)),
            ("o".to_string(), VsfType::u(at, false)),
            ("t".to_string(), VsfType::u(sealed.len(), false)),
            ("b".to_string(), VsfType::v(b'e', sealed[at..end].to_vec())),
        ];
        // The five fields are fixed shapes: a build failure is a bug in this file, and the other end sees a blob that never comes whole.
        out.extend(doc(BLOB, fields));
        at = end;
        if at == sealed.len() {
            return out;
        }
    }
}

/// One piece as read off the carrier.
struct Piece {
    count: u64,
    way: u64,
    at: u64,
    total: u64,
    bytes: Vec<u8>,
}

fn piece(bytes: &[u8]) -> Option<Piece> {
    let s = section(bytes)?;
    if s.name != BLOB {
        return None;
    }
    let b = match s.get_field("b").and_then(|f| f.values.first()) {
        Some(VsfType::v(b'e', b)) => b.clone(),
        _ => return None,
    };
    Some(Piece { count: unsigned(&s, "n")?, way: unsigned(&s, "w")?, at: unsigned(&s, "o")?, total: unsigned(&s, "t")?, bytes: b })
}

/// A blob coming in, in whatever order its carrier delivers the pieces.
/// It holds only bytes that arrived: nothing is allocated from a length a piece claims, so a piece that lies about the whole costs its sender's own bytes and no more.
pub struct Incoming {
    count: u64,
    way: Way,
    total: Option<u64>,
    /// The pieces held, each with where it lies, kept in order of place.
    held: Vec<(u64, Vec<u8>)>,
}

/// The request's count and the way of a piece, for an end that hears pieces before the request that names their blob. None for anything that is not a piece.
pub fn piece_names(bytes: &[u8]) -> Option<(u64, Way)> {
    let p = piece(bytes)?;
    let way = match p.way {
        0 => Way::Argument,
        1 => Way::Answer,
        _ => return None,
    };
    Some((p.count, way))
}

impl Incoming {
    /// A blob expected for the request at `count`, going `way`.
    pub fn new(count: u64, way: Way) -> Self {
        Self { count, way, total: None, held: Vec::new() }
    }

    /// The count of the request this blob belongs to.
    pub fn count(&self) -> u64 {
        self.count
    }

    /// Take one document off the carrier. False when it is no piece of this blob (another count, the other way, another length than the first piece said, a place already held): it is dropped and nothing changes.
    pub fn take(&mut self, bytes: &[u8]) -> bool {
        let Some(p) = piece(bytes) else { return false };
        // WHY these checks: every field is the wire's (external input). PROOF they are needed: a piece of another request or the other way would be joined into this blob, and two lengths for one blob leave `whole` with no end to reach.
        if p.count != self.count || p.way != self.way as u64 || self.total.is_some_and(|t| t != p.total) {
            return false;
        }
        // WHY checked: the place and the length are the wire's; their sum must not wrap past the whole it is held against.
        let Some(end) = p.at.checked_add(p.bytes.len() as u64) else { return false };
        if end > p.total {
            return false;
        }
        // In order of place, and a place held once: a piece sent twice changes nothing.
        let slot = self.held.partition_point(|(at, _)| *at < p.at);
        if self.held.get(slot).is_some_and(|(at, _)| *at == p.at) {
            return false;
        }
        self.total = Some(p.total);
        self.held.insert(slot, (p.at, p.bytes));
        true
    }

    /// The sealed blob once every byte of it is held, each piece ending where the next begins.
    /// None while pieces are missing; pieces that overlap never come whole, and the seal refuses whatever a forger joined.
    pub fn whole(&self) -> Option<Vec<u8>> {
        let total = self.total?;
        let mut out = Vec::new();
        for (at, bytes) in &self.held {
            if *at != out.len() as u64 {
                return None;
            }
            out.extend_from_slice(bytes);
        }
        (out.len() as u64 == total).then_some(out)
    }
}

/// Why a hello opened no session, as the far device says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Nobody is attested on the far device, and it keeps no anchor to check a hello with yet (FLEET-SESSION.md build steps 1 and 2).
    NobodyHere = 0,
    /// Not a hello of the bridge.
    BadDocument = 1,
    /// The chain the far device holds does not fold.
    Chain = 2,
    /// The hello names a fleet the far device is not a current member of.
    ForeignFleet = 3,
    /// The asker is not a current member of the fleet.
    NotMember = 4,
    /// The asker is a member the chain has locked, or it did not prove the fleet's current key: locked out, or nobody attested on it since the key last rotated.
    LockedOut = 5,
    BadSignature = 6,
    /// A request came with no session open for its carrier: the far device locked or restarted since the hello. Open another.
    NoSession = 7,
    /// Device remote control is off on the far device (docs/FLEET-SESSION.md "Device remote control, the switch"; the owner, 2026-12-08: "hence why it's off by default for a new device."): it opens no session until its person turns the switch on there, behind an approve on its own attest screen.
    RemoteOff = 8,
}

impl Why {
    const ALL: [Why; 9] = [Why::NobodyHere, Why::BadDocument, Why::Chain, Why::ForeignFleet, Why::NotMember, Why::LockedOut, Why::BadSignature, Why::NoSession, Why::RemoteOff];

    /// The bridge's own refusal, as this document says it.
    pub fn of(r: fgtw::bridge::Refusal) -> Self {
        use fgtw::bridge::Refusal;
        match r {
            Refusal::BadDocument => Why::BadDocument,
            Refusal::Chain => Why::Chain,
            Refusal::ForeignFleet => Why::ForeignFleet,
            Refusal::NotMember => Why::NotMember,
            Refusal::LockedOut => Why::LockedOut,
            Refusal::BadSignature => Why::BadSignature,
        }
    }

    /// The words a person reads.
    pub fn words(self) -> &'static str {
        match self {
            Why::NobodyHere => "nobody is attested on that device, and a device nobody is attested on answers no session yet",
            Why::BadDocument => "that device did not read the hello as one of the bridge's",
            Why::Chain => "the chain that device holds does not fold",
            Why::ForeignFleet => "that device is not a current member of this fleet",
            Why::NotMember => "this device is not a current member of the fleet",
            Why::LockedOut => "this device did not prove the fleet's current key: locked out, or the key rotated since it last attested",
            Why::BadSignature => "a signature in the hello did not verify",
            Why::NoSession => "that device holds no session for this carrier: it locked or restarted; open another",
            Why::RemoteOff => "device remote control is off on that device: its person turns it on there, on its Fleet page, with an approve on its attest screen",
        }
    }
}

/// The far device's refusal of a hello.
pub fn refused(why: Why) -> Vec<u8> {
    doc(REFUSED, alloc::vec![("why".to_string(), VsfType::u(why as usize, false))]).unwrap_or_default()
}

/// A refusal read off the carrier; None for anything else, or a reason this build does not know.
pub fn read_refused(bytes: &[u8]) -> Option<Why> {
    let s = section(bytes)?;
    if s.name != REFUSED {
        return None;
    }
    let why = unsigned(&s, "why")?;
    Why::ALL.into_iter().find(|w| *w as u64 == why)
}

/// "Which device is on this carrier?"
pub fn who() -> Vec<u8> {
    doc(WHO, alloc::vec![("v".to_string(), VsfType::u(0, false))]).unwrap_or_default()
}

/// "This one": the far device's key. It is public (the chain lists it) and proves nothing here: a hello made for a key that is not the answerer's gets a welcome that does not verify.
pub fn here(device: &[u8; 32]) -> Vec<u8> {
    doc(HERE, alloc::vec![("dk".to_string(), VsfType::ke(device.to_vec()))]).unwrap_or_default()
}

/// The device key a `session_here` names; None for anything else.
pub fn read_here(bytes: &[u8]) -> Option<[u8; 32]> {
    let s = section(bytes)?;
    if s.name != HERE {
        return None;
    }
    match s.get_field("dk").and_then(|f| f.values.first()) {
        // WHY the length: the field is the wire's, and a device key is 32 bytes.
        Some(VsfType::ke(b)) if b.len() == 32 => b.as_slice().try_into().ok(),
        _ => None,
    }
}
