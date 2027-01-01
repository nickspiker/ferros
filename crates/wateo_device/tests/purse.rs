//! The purse against three custodians in this process: the claim, a crash in the middle of one, a custodian off, the spend, the send and the ticket.

use ferros_wateo::{Call, Kept, Purse, Reach, Record, Stop, cut};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use wateo::board::{Block, Board};
use wateo::custodian::{self, Custodian, Slot};
use wateo::gateway::{self, Gateway};
use wateo::haul::{EIGHT, EIGHTH, ONE, Origin};
use wateo::roll::{self, Roll};
use wateo::ticket::{ALLOWANCE, Reach as TicketReach};
use wateo::{Refusal, eggs, wire};

static DRAWN: AtomicU64 = AtomicU64::new(0);
const BITS: usize = 1 << 11;

fn draw() -> [u8; 32] {
    *blake3::hash(&DRAWN.fetch_add(1, Ordering::Relaxed).to_le_bytes()).as_bytes()
}

/// The identity space, in memory. `fail_after` writes from now, a write fails: the crash.
#[derive(Default)]
struct Memory {
    records: Vec<(Record, [u8; 32], Vec<u8>)>,
}

impl Kept for Memory {
    fn put(&mut self, record: Record, id: [u8; 32], doc: &[u8]) -> Result<(), String> {
        self.records.retain(|(r, i, _)| !(*r == record && *i == id));
        self.records.push((record, id, doc.to_vec()));
        Ok(())
    }
    fn remove(&mut self, record: Record, id: &[u8; 32]) -> Result<(), String> {
        self.records.retain(|(r, i, _)| !(*r == record && i == id));
        Ok(())
    }
    fn get(&self, record: Record, id: &[u8; 32]) -> Result<Option<Vec<u8>>, String> {
        Ok(self.records.iter().find(|(r, i, _)| *r == record && i == id).map(|(_, _, doc)| doc.clone()))
    }
    fn all(&self, record: Record) -> Result<Vec<([u8; 32], Vec<u8>)>, String> {
        Ok(self.records.iter().filter(|(r, _, _)| *r == record).map(|(_, i, doc)| (*i, doc.clone())).collect())
    }
}

/// The custodians, in this process; `off` are the ones that do not answer.
#[derive(Clone)]
struct Room {
    custodians: Rc<Vec<Custodian>>,
    off: Rc<RefCell<Vec<usize>>>,
    asked: Rc<Cell<u64>>,
}

impl Reach for Room {
    fn ask(&self, custodian: &[u8; 32], call: Call, docs: &[Vec<u8>]) -> Option<Result<Vec<u8>, Refusal>> {
        let place = self.custodians.iter().position(|c| &c.public == custodian)?;
        if self.off.borrow().contains(&place) {
            return None;
        }
        self.asked.set(self.asked.get() + 1);
        let c = &self.custodians[place];
        Some(match call {
            Call::Claim => c.claim(&docs[0]),
            Call::Rekey => c.rekey(&docs[0]),
            Call::Spend => c.spend(&docs[0]),
            Call::Admit => c.admit(&docs[0]),
            Call::Confirm => c.confirm(docs),
            Call::Ticket => c.ticket(&docs[0]),
            Call::Carried => c.carried(&docs[0]).map(|()| Vec::new()),
        })
    }
}

struct Bench {
    room: Room,
    board: Board,
    roll: Roll,
    slot: Cell<u64>,
    previous: Cell<Option<[u8; 32]>>,
    gate: RefCell<Gateway>,
}

fn bench() -> Bench {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("purse-{}", std::process::id()));
    let (primary, shadow) = (dir.join("primary"), dir.join("shadow"));
    std::fs::create_dir_all(&primary).unwrap();
    std::fs::create_dir_all(&shadow).unwrap();
    kete::set_vault_dirs_override(primary.to_str().unwrap().into(), shadow.to_str().unwrap().into());
    let roll = Roll::open(draw(), draw(), BITS).unwrap();
    let seeds = [draw(), draw(), draw()];
    let bundles = seeds.map(|seed| eggs::public(&eggs::signer(&seed, custodian::LABEL)));
    let mut board = Board::new(bundles);
    let mut custodians = Vec::new();
    for seed in seeds {
        custodians.push(Custodian::open(seed, draw(), BITS, board.clone(), roll.invite_key.clone()).unwrap());
    }
    for i in 0..3 {
        for post in custodians[i].turn(0).unwrap() {
            board.accept(&post).unwrap();
            for c in custodians.iter_mut() {
                c.learn(&post).unwrap();
            }
        }
    }
    // One block wide enough for the whole run, priced so an amount is a count of bytes.
    let block = Block { number: 0, bytes: 1 << 50, price: 1 << 30 };
    for i in 0..3 {
        let post = custodians[i].issue(&block).unwrap();
        board.accept(&post).unwrap();
        for c in custodians.iter_mut() {
            c.learn(&post).unwrap();
        }
    }
    let gate = Gateway::open(draw(), draw(), board.custodians().clone()).unwrap();
    for c in custodians.iter_mut() {
        c.trust(gate.bundle());
    }
    Bench { room: Room { custodians: Rc::new(custodians), off: Rc::default(), asked: Rc::default() }, board, roll, slot: Cell::new(0), previous: Cell::new(None), gate: RefCell::new(gate) }
}

impl Bench {
    /// The fake edge: an address bound to the claim key and a payment of `bytes` landed in the block's next slot.
    fn pay(&self, claim: [u8; 32], bytes: u64) -> [u8; 32] {
        let (address, payment) = (draw(), draw());
        let slot = Slot { block: 0, number: self.slot.get(), previous: self.previous.get() };
        for c in self.room.custodians.iter() {
            c.bind(address, claim).unwrap();
            c.payment(address, payment, slot, bytes).unwrap();
        }
        self.slot.set(slot.number + 1);
        self.previous.set(Some(payment));
        payment
    }
    fn purse(&self) -> Purse<Memory, Room> {
        Purse::new(Memory::default(), self.room.clone(), self.board.clone())
    }
}

#[test]
fn the_cut() {
    assert_eq!(cut(0), (vec![], 0));
    assert_eq!(cut(EIGHTH.bytes() - 1), (vec![], EIGHTH.bytes() - 1));
    assert_eq!(cut(EIGHT.bytes() + 2 * ONE.bytes() + 3 * EIGHTH.bytes() + 7), (vec![EIGHT, ONE, ONE, EIGHTH, EIGHTH, EIGHTH], 7));
}

#[test]
fn a_person_buys_spends_sends_and_rides() {
    let bench = bench();
    let mut nick = bench.purse();
    let nick_seed = draw();

    // He is the root: on the roll by hand, admitted by an invite of his own.
    let member_seed = draw();
    bench.roll.seed_root(wire::public_of(&member_seed)).unwrap();
    let serial = draw();
    let (request, blinding) = roll::invite_request(&bench.roll.invite_key, &member_seed, serial).unwrap();
    let invite = roll::invite_answer(&bench.roll.invite_key, &bench.roll.bundle(), serial, &blinding, &bench.roll.invite(&request).unwrap()).unwrap();
    assert!(nick.admit(&invite, &nick_seed).unwrap().admitted);

    // A payment too small for any haul leaves the claim open.
    let claim = nick.claim_begin(draw()).unwrap();
    let dust = bench.pay(claim, EIGHTH.bytes() - 1);
    assert_eq!(nick.claim(&claim, dust, EIGHTH.bytes() - 1, draw).err(), Some(Stop::TooSmall));
    assert_eq!(nick.claims().unwrap(), vec![claim]);

    // A payment that realised two hauls and an eighth, claimed with one custodian answering: a wait, and the batch is kept.
    let claim = nick.claim_begin(draw()).unwrap();
    let realised = 2 * ONE.bytes() + EIGHTH.bytes() + 5;
    let payment = bench.pay(claim, realised);
    *bench.room.off.borrow_mut() = vec![1, 2];
    assert_eq!(nick.claim(&claim, payment, realised, draw).err(), Some(Stop::Waiting));
    assert!(nick.held().unwrap().is_empty());

    // The device stops here and starts again with only what it kept: the same batch is finished, never a second one.
    let mut nick = Purse::new(std::mem::take(&mut nick.kept), bench.room.clone(), bench.board.clone());
    *bench.room.off.borrow_mut() = vec![2];
    let kinds = nick.claim(&claim, payment, 0, || panic!("a kept batch draws no new serial")).unwrap();
    assert_eq!(kinds.iter().map(|kind| (kind.size, kind.origin)).collect::<Vec<_>>(), vec![(ONE, Origin::Bought), (ONE, Origin::Bought), (EIGHTH, Origin::Bought)]);
    assert_eq!(nick.held().unwrap().len(), 3);
    assert!(!nick.claims().unwrap().contains(&claim));
    assert_eq!(nick.claim(&claim, payment, realised, draw).err(), Some(Stop::Unknown));
    bench.room.off.borrow_mut().clear();

    // He spends one haul: credit at the custodians, the haul gone from the purse.
    let one = nick.held().unwrap().iter().find(|(_, kind)| kind.size == ONE).unwrap().0.serial;
    let standing = nick.spend(&one, &nick_seed).unwrap();
    assert_eq!((standing.admitted, standing.bytes), (true, ONE.bytes()));
    assert_eq!(nick.held().unwrap().len(), 2);
    assert_eq!(nick.spend(&one, &nick_seed).err(), Some(Stop::Unknown));

    // A ticket from two custodians, as a gateway joins them.
    let (ticket, [a, b]) = nick.ticket(&nick_seed, TicketReach::Open, 0).unwrap();
    assert_eq!((ticket.wateo_key, ticket.allowance, ticket.number), (wire::public_of(&nick_seed), ALLOWANCE, 0));

    // The gateway takes the pair, carries a quarter of the allowance and ends the ticket; its word goes to all three custodians.
    let (key, now, quarter) = (wire::public_of(&nick_seed), vsf::eagle_time_oscillations(), ALLOWANCE >> 2);
    let word = {
        let mut gate = bench.gate.borrow_mut();
        gate.admit((&a.0, a.1), (&b.0, b.1), now).unwrap();
        gate.carry(&key, quarter, now).unwrap();
        gate.end(&key, 0).unwrap()
    };
    assert_eq!(gateway::read(&word, &bench.gate.borrow().bundle()).unwrap().carried, quarter);
    // The device's own count beside the gateway's: nothing claimed beyond it, and a byte when the device counted one fewer.
    let bundle = bench.gate.borrow().bundle();
    assert_eq!(wateo::device::check_carried(&bundle, &word, &key, 0, quarter), Ok(0));
    assert_eq!(wateo::device::check_carried(&bundle, &word, &key, 0, quarter - 1), Ok(1));
    // One custodian off: a wait, the word kept; with all three it is given and dropped.
    *bench.room.off.borrow_mut() = vec![2];
    assert_eq!(nick.carried(&word).err(), Some(Stop::Waiting));
    bench.room.off.borrow_mut().clear();
    let waiting = nick.carried_waiting().unwrap();
    assert_eq!(waiting, vec![word]);
    nick.carried(&waiting[0]).unwrap();
    assert!(nick.carried_waiting().unwrap().is_empty());
    // Every custodian now holds the haul less the quarter carried, with ticket 1 next: ticket 1 is given by the two that were not asked for ticket 0 first.
    *bench.room.off.borrow_mut() = vec![0];
    assert_eq!(nick.ticket(&nick_seed, TicketReach::Open, 1).unwrap().0.number, 1);
    bench.room.off.borrow_mut().clear();

    // He sends the other whole haul to Jeff, whose device takes it with one custodian off.
    let other = nick.held().unwrap().iter().find(|(_, kind)| kind.size == ONE).unwrap().0.serial;
    let sent = nick.send(&other).unwrap();
    assert_eq!(nick.held().unwrap().len(), 1);
    assert_eq!(nick.spend(&other, &nick_seed).err(), Some(Stop::Unknown));
    let mut jeff = bench.purse();
    *bench.room.off.borrow_mut() = vec![0];
    let kind = jeff.receive(&sent, draw()).unwrap();
    assert_eq!((kind.size, kind.origin), (ONE, Origin::Received));
    bench.room.off.borrow_mut().clear();

    // What Jeff received he may spend, and may not send on.
    let jeffs = jeff.held().unwrap()[0].0.serial;
    assert_eq!(jeff.send(&jeffs).err(), Some(Stop::Refused(Refusal::NotSendable)));
    assert_eq!(jeff.held().unwrap().len(), 1);

    // Jeff rolls it forward: a new serial, the same size and origin, and still one haul held.
    let rolled = jeff.roll(&jeffs, draw()).unwrap();
    assert_eq!((rolled.size, rolled.origin), (ONE, Origin::Received));
    let now = jeff.held().unwrap();
    assert_eq!(now.len(), 1);
    assert_ne!(now[0].0.serial, jeffs);
    assert!(jeff.receiving().unwrap().is_empty());
    // Nick's eighth rolls and stays one he may send.
    let eighth = nick.held().unwrap()[0].0.serial;
    assert_eq!(nick.roll(&eighth, draw()).unwrap().origin, Origin::Bought);

    // The haul Nick sent is gone at the custodians: a second taker is refused.
    let mut wife = bench.purse();
    assert_eq!(wife.receive(&sent, draw()).err(), Some(Stop::Refused(Refusal::Spent)));
    nick.clear_sent(&other).unwrap();
}
