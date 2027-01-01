//! The person's purse of hauls: what the device keeps, and the order it does each exchange with the ledger's custodians in.
//! The exchanges' documents are built and read by the ledger's own crate (`wateo::device`); nothing here restates one.
//! Two things are the caller's: where the records are kept ([`Kept`], the identity space on a device) and how a custodian is reached ([`Reach`]).
//! The rule the whole file follows: what a crash must not lose is kept before anything is sent, so the same exchange is finished afterwards and never begun anew with other serials.

use vsf::VsfType;
use vsf::file_format::VsfSection;
use wateo::board::Board;
use wateo::haul::{self, EIGHT, EIGHTH, Haul, ONE, Origin, Pending, QUORUM, Share, Size};
use wateo::ticket::{self, Reach as TicketReach, Ticket};
use wateo::wire::{self, Signer};
use wateo::{Refusal, device};

/// What the purse keeps, each record a complete VSF file under a 32-byte id.
/// On a device each is a kind of the person's identity space, so it follows the person to every device of theirs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Record {
    /// A haul held: the serial is the id.
    Haul,
    /// A claim begun: the claim key's public half is the id.
    /// It holds the claim key's seed and, once a batch is made for a payment, the payment and the batch.
    Claim,
    /// A haul sent to this person and being signed anew for them: the fresh serial is the id.
    Receiving,
    /// A haul handed to another person, kept until this person clears it: the serial is the id.
    Sent,
    /// A gateway's word that a ticket ended, kept until every custodian has been given it: the BLAKE3 of the file is the id.
    Carried,
}

impl Record {
    /// The kind's words, the same on every device (docs/IDENTITY-SPACE.md: a kind is a keyed hash over a few English words).
    pub fn words(self) -> &'static str {
        match self {
            Record::Haul => "Wateo haul",
            Record::Claim => "Wateo claim",
            Record::Receiving => "Wateo haul being received",
            Record::Sent => "Wateo haul sent",
            Record::Carried => "Wateo ticket carried",
        }
    }
}

/// Where the records are kept.
/// A write that returns is on disk: the purse sends nothing before the write it depends on has returned.
pub trait Kept {
    fn put(&mut self, record: Record, id: [u8; 32], doc: &[u8]) -> Result<(), String>;
    fn remove(&mut self, record: Record, id: &[u8; 32]) -> Result<(), String>;
    fn get(&self, record: Record, id: &[u8; 32]) -> Result<Option<Vec<u8>>, String>;
    fn all(&self, record: Record) -> Result<Vec<([u8; 32], Vec<u8>)>, String>;
}

/// How a custodian is reached: a request file in, the custodian's answer file out (`Custodian::ask` at the far end).
/// The request's section name says which word it is, so nothing else travels beside it.
/// `None` is a custodian that did not answer: no refusal, and the exchange is finished with the others or asked again.
pub trait Reach {
    fn ask(&self, custodian: &[u8; 32], request: &[u8]) -> Option<Vec<u8>>;
}

/// Why the purse did not do what was asked.
#[derive(Debug, PartialEq, Eq)]
pub enum Stop {
    /// A custodian, the roll or a reader refused.
    Refused(Refusal),
    /// Fewer than two custodians answered: what was begun is kept and is finished when asked again.
    Waiting,
    /// The store failed; the text is for a person.
    Store(String),
    /// No record of that id.
    Unknown,
    /// The payment realised less than the smallest haul: nothing to claim yet, and the claim stays open for the next payment.
    TooSmall,
}

impl From<Refusal> for Stop {
    fn from(refusal: Refusal) -> Stop {
        Stop::Refused(refusal)
    }
}

fn store(text: String) -> Stop {
    Stop::Store(text)
}

/// A key's standing as each custodian that answered holds it.
#[derive(Debug, PartialEq, Eq)]
pub struct Standing {
    pub admitted: bool,
    /// The least credit any answering custodian holds: what every pair of them will honour.
    pub bytes: u64,
    /// The greatest next ticket number any of them holds.
    pub next_ticket: u64,
}

pub struct Purse<K: Kept, R: Reach> {
    pub kept: K,
    pub reach: R,
    /// The device's copy of the custodians' board: who they are and the keys they sign under.
    pub board: Board,
}

/// The sizes a count of bytes is cut into, largest first, and what is left under the smallest.
pub fn cut(mut bytes: u64) -> (Vec<Size>, u64) {
    let mut sizes = Vec::new();
    for size in [EIGHT, ONE, EIGHTH] {
        // Each pass takes one haul of this size from what is left: the loop ends because `bytes` falls by a fixed positive amount.
        while bytes >= size.bytes() {
            bytes -= size.bytes();
            sizes.push(size);
        }
    }
    (sizes, bytes)
}

fn sealed(section: VsfSection) -> Result<Vec<u8>, Stop> {
    Ok(wire::seal(section)?)
}

fn opened(doc: &[u8], name: &str) -> Result<VsfSection, Stop> {
    Ok(wire::open(doc, name, Signer::Nobody)?.0)
}

/// A claim's record: the seed, and the payment with its batch once one is made.
struct Claim {
    seed: [u8; 32],
    batch: Option<([u8; 32], Vec<Pending>)>,
}

impl Claim {
    fn doc(&self) -> Result<Vec<u8>, Stop> {
        let mut section = VsfSection::new("claim_kept");
        section.add_field("seed", VsfType::hR(self.seed.to_vec()));
        if let Some((payment, batch)) = &self.batch {
            section.add_field("payment", VsfType::hb(payment.to_vec()));
            for pending in batch {
                section.add_nested_section(pending.to_section());
            }
        }
        sealed(section)
    }

    fn read(doc: &[u8]) -> Result<Claim, Stop> {
        let section = opened(doc, "claim_kept")?;
        let seed = wire::random(&section, "seed")?;
        let batch = if section.get_field("payment").is_some() {
            let mut batch = Vec::new();
            for one in section.nested_sections("pending") {
                batch.push(Pending::from_section(one)?);
            }
            Some((wire::hash(&section, "payment")?, batch))
        } else {
            None
        };
        Ok(Claim { seed, batch })
    }
}

impl<K: Kept, R: Reach> Purse<K, R> {
    pub fn new(kept: K, reach: R, board: Board) -> Purse<K, R> {
        Purse { kept, reach, board }
    }

    fn custodians(&self) -> Vec<[u8; 32]> {
        self.board.custodians().iter().map(|bundle| bundle.ed25519()).collect()
    }

    /// Ask one custodian; its signed no comes back as the refusal it names.
    fn asked(&self, custodian: &[u8; 32], request: &[u8]) -> Option<Result<Vec<u8>, Refusal>> {
        let answer = self.reach.ask(custodian, request)?;
        Some(device::refused(&self.board, *custodian, &answer).map_or(Ok(answer), Err))
    }

    fn tick(&self) -> Result<u64, Stop> {
        self.board.tick().ok_or(Stop::Refused(Refusal::NoLiveKey))
    }

    /// A haul made whole from the shares gathered, checked, and kept.
    fn keep_haul(&mut self, haul: &Haul) -> Result<haul::Kind, Stop> {
        let kind = haul::verify(&self.board.keys, haul)?;
        self.kept.put(Record::Haul, haul.serial, &sealed(haul.to_section())?).map_err(store)?;
        Ok(kind)
    }

    /// The hauls held, each with what it is. One that no longer verifies against the board is left out and stays kept.
    pub fn held(&self) -> Result<Vec<(Haul, haul::Kind)>, Stop> {
        let mut held = Vec::new();
        for (_, doc) in self.kept.all(Record::Haul).map_err(store)? {
            let haul = Haul::from_section(&opened(&doc, "haul")?)?;
            if let Ok(kind) = haul::verify(&self.board.keys, &haul) {
                held.push((haul, kind));
            }
        }
        Ok(held)
    }

    /// Begin a claim: a claim key made from `seed` (32 fresh random bytes) and kept. Returns its public half, which the receive address is asked for with.
    pub fn claim_begin(&mut self, seed: [u8; 32]) -> Result<[u8; 32], Stop> {
        let public = wire::public_of(&seed);
        self.kept.put(Record::Claim, public, &Claim { seed, batch: None }.doc()?).map_err(store)?;
        Ok(public)
    }

    /// The claims begun and not yet finished, by their public halves.
    pub fn claims(&self) -> Result<Vec<[u8; 32]>, Stop> {
        Ok(self.kept.all(Record::Claim).map_err(store)?.into_iter().map(|(id, _)| id).collect())
    }

    /// Claim what a payment realised: the batch is cut and kept, then asked of every custodian, and the hauls two or more of them signed are kept.
    /// Asked again after a crash or a wait, it finishes the batch already kept; `realised` and `draw` are then not read.
    /// `draw` gives 32 fresh random bytes a call: a haul's serial.
    pub fn claim(&mut self, claim: &[u8; 32], payment: [u8; 32], realised: u64, mut draw: impl FnMut() -> [u8; 32]) -> Result<Vec<haul::Kind>, Stop> {
        let doc = self.kept.get(Record::Claim, claim).map_err(store)?.ok_or(Stop::Unknown)?;
        let mut kept = Claim::read(&doc)?;
        if kept.batch.is_none() {
            let (sizes, _) = cut(realised);
            if sizes.is_empty() {
                return Err(Stop::TooSmall);
            }
            let tick = self.tick()?;
            let mut batch = Vec::new();
            for size in sizes {
                batch.push(haul::prepare(&self.board.keys, tick, size, Origin::Bought, draw())?);
            }
            kept.batch = Some((payment, batch));
            // Kept before it is sent: the custodians sign one batch a payment, so a batch lost here would lose the payment's hauls.
            self.kept.put(Record::Claim, *claim, &kept.doc()?).map_err(store)?;
        }
        let Some((payment, batch)) = &kept.batch else { return Err(Stop::Unknown) };
        let request = device::claim_request(&kept.seed, *payment, batch)?;
        let mut hauls: Vec<Haul> = batch.iter().map(|pending| Haul { serial: pending.serial, shares: Vec::new() }).collect();
        let mut answered = 0;
        for custodian in self.custodians() {
            let Some(answer) = self.asked(&custodian, &request) else { continue };
            let shares = device::claim_answer(&self.board, custodian, batch, &answer?)?;
            for (haul, share) in hauls.iter_mut().zip(shares) {
                haul.shares.push(share);
            }
            answered += 1;
        }
        if answered < QUORUM {
            return Err(Stop::Waiting);
        }
        let mut kinds = Vec::new();
        for haul in &hauls {
            kinds.push(self.keep_haul(haul)?);
        }
        // The hauls are kept: the claim key has done its one job and goes.
        self.kept.remove(Record::Claim, claim).map_err(store)?;
        Ok(kinds)
    }

    /// Spend a haul held to the credit of the Wāteo key `wateo_seed` signs for: asked of every custodian, their receipts shown back to each that gave one, and the haul gone from the purse once two have confirmed.
    pub fn spend(&mut self, serial: &[u8; 32], wateo_seed: &[u8; 32]) -> Result<Standing, Stop> {
        let doc = self.kept.get(Record::Haul, serial).map_err(store)?.ok_or(Stop::Unknown)?;
        let spent = Haul::from_section(&opened(&doc, "haul")?)?;
        let request = device::spend_request(wateo_seed, &spent)?;
        let standing = self.receipts_then_confirm(&request)?;
        self.kept.remove(Record::Haul, serial).map_err(store)?;
        Ok(standing)
    }

    /// Show an invite for the Wāteo key `wateo_seed` signs for; receipts and confirmation as a spend.
    pub fn admit(&mut self, invite: &wateo::roll::Invite, wateo_seed: &[u8; 32]) -> Result<Standing, Stop> {
        let request = device::admit_request(wateo_seed, invite)?;
        self.receipts_then_confirm(&request)
    }

    /// A spend or an invite shown: a receipt from each custodian that answers, then every receipt shown to each of those.
    /// A custodian's refusal of the request stops it; fewer than two receipts or two confirmations is a wait, and asking again is answered with the same receipts.
    fn receipts_then_confirm(&mut self, request: &[u8]) -> Result<Standing, Stop> {
        let mut gave = Vec::new();
        let mut receipts = Vec::new();
        for custodian in self.custodians() {
            let Some(answer) = self.asked(&custodian, request) else { continue };
            receipts.push(answer?);
            gave.push(custodian);
        }
        if receipts.len() < QUORUM {
            return Err(Stop::Waiting);
        }
        let confirm = device::confirm_request(&receipts)?;
        let mut standings = Vec::new();
        for custodian in gave {
            let Some(answer) = self.asked(&custodian, &confirm) else { continue };
            standings.push(device::standing(&self.board, custodian, &answer?)?);
        }
        if standings.len() < QUORUM {
            return Err(Stop::Waiting);
        }
        Ok(Standing {
            // Every answering custodian said so, or it is not so: a pair of them must agree for a ticket.
            admitted: standings.iter().all(|standing| standing.admitted),
            // WHY the least and the greatest: three records of one key that may differ for a moment (a custodian that was off); the purse says what any pair will honour, and the number none has yet given.
            bytes: standings.iter().map(|standing| standing.bytes).min().unwrap_or(0),
            next_ticket: standings.iter().map(|standing| standing.next_ticket).max().unwrap_or(0),
        })
    }

    /// Hand a haul to another person: its document, for them to take with [`Purse::receive`].
    /// Only a haul that was bought goes; the haul leaves the hauls held and is kept as sent until [`Purse::clear_sent`].
    pub fn send(&mut self, serial: &[u8; 32]) -> Result<Vec<u8>, Stop> {
        let doc = self.kept.get(Record::Haul, serial).map_err(store)?.ok_or(Stop::Unknown)?;
        let haul = Haul::from_section(&opened(&doc, "haul")?)?;
        if haul::verify(&self.board.keys, &haul)?.origin != Origin::Bought {
            return Err(Stop::Refused(Refusal::NotSendable));
        }
        // Kept as sent before it leaves the hauls held, so no crash between the two loses it.
        self.kept.put(Record::Sent, *serial, &doc).map_err(store)?;
        self.kept.remove(Record::Haul, serial).map_err(store)?;
        Ok(doc)
    }

    /// Forget a haul that was sent (the other person has it).
    pub fn clear_sent(&mut self, serial: &[u8; 32]) -> Result<(), Stop> {
        self.kept.remove(Record::Sent, serial).map_err(store)
    }

    /// Take a haul another person sent: a fresh serial (`fresh`, 32 random bytes) is signed for this person by the custodians, who mark the old one gone, and the new haul is kept.
    pub fn receive(&mut self, sent: &[u8], fresh: [u8; 32]) -> Result<haul::Kind, Stop> {
        let old = Haul::from_section(&opened(sent, "haul")?)?;
        let kind = haul::verify(&self.board.keys, &old)?;
        if kind.origin != Origin::Bought {
            return Err(Stop::Refused(Refusal::NotSendable));
        }
        let pending = haul::prepare(&self.board.keys, self.tick()?, kind.size, Origin::Received, fresh)?;
        let mut section = VsfSection::new("receiving");
        section.add_nested_section(old.to_section());
        section.add_nested_section(pending.to_section());
        // Kept before it is asked: the custodians mark the old haul gone at the first asking, and only this blinding opens what they sign.
        self.kept.put(Record::Receiving, fresh, &sealed(section)?).map_err(store)?;
        self.receive_finish(&fresh)
    }

    /// Take a haul held forward to the board's current tick: a fresh serial (`fresh`, 32 random bytes) signed under this tick's keys of the same size and origin, the old one gone.
    /// Never needed for a haul to stay good: a haul under a closed key spends and sends with no limit of time.
    /// It is the person's cover (each tick's hauls are everyone's of that tick) and their place inside a closed key's count, so a device rolls when it sees a new tick and can reach two custodians, and loses nothing when it cannot.
    pub fn roll(&mut self, serial: &[u8; 32], fresh: [u8; 32]) -> Result<haul::Kind, Stop> {
        let doc = self.kept.get(Record::Haul, serial).map_err(store)?.ok_or(Stop::Unknown)?;
        let old = Haul::from_section(&opened(&doc, "haul")?)?;
        let kind = haul::verify(&self.board.keys, &old)?;
        let pending = haul::prepare(&self.board.keys, self.tick()?, kind.size, kind.origin, fresh)?;
        let mut section = VsfSection::new("receiving");
        section.add_nested_section(old.to_section());
        section.add_nested_section(pending.to_section());
        section.add_flag("roll");
        // Kept before it is asked, as a haul being received is; the old haul stays among the hauls held until the new one is whole.
        self.kept.put(Record::Receiving, fresh, &sealed(section)?).map_err(store)?;
        self.receive_finish(&fresh)
    }

    /// The hauls being received and not yet whole, by their fresh serials: each is finished with [`Purse::receive_finish`].
    pub fn receiving(&self) -> Result<Vec<[u8; 32]>, Stop> {
        Ok(self.kept.all(Record::Receiving).map_err(store)?.into_iter().map(|(id, _)| id).collect())
    }

    pub fn receive_finish(&mut self, fresh: &[u8; 32]) -> Result<haul::Kind, Stop> {
        let doc = self.kept.get(Record::Receiving, fresh).map_err(store)?.ok_or(Stop::Unknown)?;
        let section = opened(&doc, "receiving")?;
        let (Some(old), Some(pending)) = (section.nested_sections("haul").next(), section.nested_sections("pending").next()) else {
            return Err(Stop::Refused(Refusal::Document("a haul and its pending serial were wanted".into())));
        };
        let old = Haul::from_section(old)?;
        let pending = Pending::from_section(pending)?;
        // A roll forward keeps the origin and names a haul this purse holds; a haul sent to this person does neither.
        let roll = section.flag("roll");
        let request = device::rekey_request(&old, &pending, !roll)?;
        let mut shares: Vec<Share> = Vec::new();
        for custodian in self.custodians() {
            let Some(answer) = self.asked(&custodian, &request) else { continue };
            shares.push(device::rekey_answer(&self.board, custodian, &pending, &answer?)?);
        }
        if shares.len() < QUORUM {
            return Err(Stop::Waiting);
        }
        let kind = self.keep_haul(&Haul { serial: pending.serial, shares })?;
        if roll {
            // The new haul is kept: the old serial is gone at the custodians and goes from here.
            self.kept.remove(Record::Haul, &old.serial).map_err(store)?;
        }
        self.kept.remove(Record::Receiving, fresh).map_err(store)?;
        Ok(kind)
    }

    /// A gateway's word that a ticket ended, given to every custodian so each returns what was not carried to the key's credit.
    /// The file is kept first and dropped once all three have answered; a custodian that did not answer is a wait, and the same call again finishes it (a custodian told twice returns once).
    /// A refusal is reported after the others were asked, and the file is dropped: no asking again changes a refusal.
    pub fn carried(&mut self, word: &[u8]) -> Result<(), Stop> {
        let id = *blake3::hash(word).as_bytes();
        self.kept.put(Record::Carried, id, word).map_err(store)?;
        let mut silent = false;
        let mut refused = None;
        for custodian in self.custodians() {
            match self.asked(&custodian, word) {
                None => silent = true,
                Some(Err(refusal)) => refused = Some(refusal),
                Some(Ok(_)) => {}
            }
        }
        if silent {
            return Err(Stop::Waiting);
        }
        self.kept.remove(Record::Carried, &id).map_err(store)?;
        refused.map_or(Ok(()), |refusal| Err(Stop::Refused(refusal)))
    }

    /// The gateways' words not yet given to every custodian.
    pub fn carried_waiting(&self) -> Result<Vec<Vec<u8>>, Stop> {
        Ok(self.kept.all(Record::Carried).map_err(store)?.into_iter().map(|(_, word)| word).collect())
    }

    /// A ticket of this number, good at the gateway named and for `allowance` bytes (a power of two the device picks: small for an idle line, doubling as it is used).
    /// Every custodian is asked, since one not asked debits the ticket at the full allowance until the gateway's word puts it right; the first two answers are used, each with its custodian's key as a gateway is shown them, and joined as a gateway joins them.
    /// A refusal is reported only when fewer than two gave a ticket.
    pub fn ticket(&self, wateo_seed: &[u8; 32], reach: TicketReach, number: u64, gateway: [u8; 32], allowance: u64) -> Result<(Ticket, [(Vec<u8>, [u8; 32]); 2]), Stop> {
        let request = device::ticket_request(wateo_seed, reach, number, gateway, allowance)?;
        let mut got: Vec<(Vec<u8>, usize)> = Vec::new();
        let mut refused = None;
        for (place, custodian) in self.custodians().iter().enumerate() {
            match self.asked(custodian, &request) {
                None => {}
                Some(Err(refusal)) => refused = Some(refusal),
                Some(Ok(answer)) => got.push((answer, place)),
            }
        }
        let mut got = got.into_iter();
        let (Some((a, at_a)), Some((b, at_b))) = (got.next(), got.next()) else {
            return Err(refused.map_or(Stop::Waiting, Stop::Refused));
        };
        let bundles = self.board.custodians();
        let joined = ticket::pair((&a, &bundles[at_a]), (&b, &bundles[at_b]), vsf::eagle_time_oscillations())?;
        Ok((joined, [(a, bundles[at_a].ed25519()), (b, bundles[at_b].ed25519())]))
    }
}
