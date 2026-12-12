//! The person's WiFi networks, as facts of their space (docs/WIFI.md "Networks that travel with the identity"; owner, 2026-12-07: "Obviously that stays with our identiy once connected", and 2026-12-11: "why did we not put that shit in our identity?").
//!
//! - **What travels**: a network the person joined on one of their devices while attested (its entry in that device's `wifi.cred` carries a time joined): its name, its passphrase when it has one (an open network travels as its name), and whether it is joined only when asked (the person's Disconnect). When a device last joined it stays that device's own.
//! - **Sealed inside its fact**, as the person key is (fgtw::person): the name, the passphrase and the mark are XChaCha20-Poly1305 ciphertext under a key derived from the fleet key for this one use, so the space a device keeps in its vault, the copies its fleet hands round and the copy at fgtw.org hold a network only sealed, and name no place the person has been.
//! - **The fact's id** is the name's BLAKE3 keyed hash under a second key of the fleet key, so two devices that join the same network write the same fact, and the id says nothing without the fleet key.
//! - **The nonce is derived**, never drawn: BLAKE3 keyed with a third key of the fleet key over the id and the plaintext. The same network with the same passphrase therefore seals to the same bytes on every device, which is what lets the space's merge and its baseline (fgtw::space `reconcile`) see "unchanged" as unchanged; two different plaintexts under one id get two nonces. The person key's seal draws its nonce: it is written once, where this is compared at every join.
//! - **The plaintext** is the network's typed values flattened as the space flattens a fact's values (`fgtw::space::bytes_of`): the name `nw`, the passphrase `a` when there is one, `u0` true when it is joined only when asked. Told apart by their type markers when read back, never their places.
//! - **A forget** is the fact's tombstone, the space's own removal: the network goes from every device's list that has not joined it since.
//! - **The later join or forget stands** (owner, 2026-12-11: "Timestamp of join newer? JOIN!"): every fact's stamp is the Eagle time its network was joined (or disconnected from), every tombstone's the time it was forgotten, and both the space's merge and the join of a device's list to it (`sync`) compare those. A network forgotten on one device and joined later on another stays; a forget later than the last join takes it from every list.
//! - **Clocks**: the stamps are each device's own Eagle time, so a device whose clock is wrong writes wrong stamps. One that runs ahead wins merges it should lose until the others' time passes its stamp; one that runs behind loses merges it should win. A change the person makes on a device to the very fact that device last agreed to is stamped past that fact (`sync`), so it stands whatever the clocks; nothing else is corrected, and stamps later than this device's clock are counted for the log (`Plan::future`), never refused or pulled back.
//! - **A temporary join** (the driver's JOIN ONCE) is in neither list, so nothing here ever sees it: it is in no fact, on this device or any other.
//! - **A rotated fleet key** changes the three keys, so the ids too. No device keeps a replaced key, so nothing is opened and sealed again: every device that has joined a network holds it in its own list and writes its fact again under the current key at its next join. A fact sealed under another fleet key, or one this build cannot read, is never landed and never removed.
//! - **One typed and not yet joined** is not the person's yet: it is left out until its join keys, so a mistyped passphrase never leaves the device.
//! - **The device's own networks** (`wifi.net`, joined while nobody was attested) are every person's who attests on it (owner, 2026-12-11: "everyone that attests must have the same experience"): at each join every one of them that has joined and that the person does not hold is copied into the person's list (`take`), and is sealed from there as any network of theirs. Copied, never moved, and nothing records who took one. The other way only a passphrase goes: a device's entry takes the person's when theirs is the later (`give`), so the device joins before attest after a router's passphrase changed.
//!
//! Pure: the identity service (payloads/fgtw) reads and writes the list; this decides.

use alloc::vec;
use alloc::vec::Vec;
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305};
use fgtw::space::{bytes_of, reconcile, Baseline, Fact, Space, Write};
use vsf::VsfType;

use crate::{kinds, KindKey};

/// A device's list of networks as its vault keeps it (`wifi.cred`): the driver's own document, shared by path with the driver's crate (ferros_detail) and the host's bridge, so one definition reads and writes it.
#[path = "../../detail/src/network.rs"]
pub mod network;

pub use network::Kept;

/// The context of the key a network's fact id is hashed under, from the fleet key.
const ID_CONTEXT: &str = "ferros 2026-12-11 WiFi network id v0";
/// The context of the key a network is sealed under, from the fleet key.
const SEAL_CONTEXT: &str = "ferros 2026-12-11 WiFi network XChaCha20-Poly1305 v0";
/// The context of the key a seal's nonce is derived under, from the fleet key.
const NONCE_CONTEXT: &str = "ferros 2026-12-11 WiFi network nonce v0";

/// The three keys of one fleet key, the fleet key's fingerprint and the identity's handle proof: what seals, opens and names a network's fact. Held only for a join's length; overwritten when dropped.
pub struct Keys {
    hp: [u8; 32],
    kfp: [u8; 32],
    id: [u8; 32],
    seal: [u8; 32],
    nonce: [u8; 32],
}

impl Keys {
    pub fn new(fleet_key: &[u8; 32], handle_proof: &[u8; 32]) -> Keys {
        Keys { hp: *handle_proof, kfp: fgtw::fanout::fleet_key_fingerprint(fleet_key), id: blake3::derive_key(ID_CONTEXT, fleet_key), seal: blake3::derive_key(SEAL_CONTEXT, fleet_key), nonce: blake3::derive_key(NONCE_CONTEXT, fleet_key) }
    }
}

impl Drop for Keys {
    fn drop(&mut self) {
        for k in [&mut self.id, &mut self.seal, &mut self.nonce] {
            k.fill(0);
            core::hint::black_box(k);
        }
    }
}

/// What of a kept network travels: its SSID's octets, its passphrase (empty: an open network; never printed) and whether it is joined only when the person asks.
#[derive(Clone, PartialEq, Eq)]
pub struct Net {
    pub name: Vec<u8>,
    pub pass: Vec<u8>,
    pub manual: bool,
}

impl Net {
    fn of(k: &Kept) -> Net {
        Net { name: k.name.clone(), pass: k.pass.clone(), manual: k.manual }
    }
}

impl Drop for Net {
    fn drop(&mut self) {
        self.pass.fill(0);
        core::hint::black_box(&self.pass);
    }
}

/// Every passphrase of a list overwritten where it lies: the identity service holds a list only for a join's length.
pub fn wipe(nets: &mut [Kept]) {
    for k in nets.iter_mut() {
        k.pass.fill(0);
    }
    core::hint::black_box(nets);
}

/// A network's fact id: its name's keyed hash under the fleet's id key.
pub fn fact_id(keys: &Keys, name: &[u8]) -> Vec<VsfType> {
    vec![VsfType::hb(blake3::keyed_hash(&keys.id, name).as_bytes().to_vec())]
}

/// The associated data a network is sealed with: the identity's handle proof, the fleet key's fingerprint and the fact's id, so a wrap opens only for its own identity, under its own fleet key, as its own fact.
fn aad(keys: &Keys, id: &[u8]) -> Vec<u8> {
    let mut a = Vec::with_capacity(96);
    a.extend_from_slice(&keys.hp);
    a.extend_from_slice(&keys.kfp);
    a.extend_from_slice(id);
    a
}

/// A network's fact value: the fleet key's fingerprint and the sealed name, passphrase and mark. None for a network a list cannot keep (`network::keepable`) or a passphrase that is not ASCII.
pub fn seal(keys: &Keys, net: &Net) -> Option<Vec<VsfType>> {
    if !network::keepable(&net.name, &net.pass) {
        return None;
    }
    let mut vals = vec![VsfType::nw(vsf::Ssid::new(&net.name)?)];
    if !net.pass.is_empty() {
        vals.push(VsfType::a(vsf::Ascii::from_bytes(&net.pass)?));
    }
    if net.manual {
        vals.push(VsfType::u0(true));
    }
    let mut plain = bytes_of(&vals);
    let id = blake3::keyed_hash(&keys.id, &net.name);
    // The nonce from the id and the plaintext: the same network seals to the same bytes on every device, and another plaintext under the same id to another nonce.
    let mut h = blake3::Hasher::new_keyed(&keys.nonce);
    h.update(id.as_bytes());
    h.update(&plain);
    let nonce: [u8; 24] = h.finalize().as_bytes()[..24].try_into().unwrap();
    let ct = XChaCha20Poly1305::new((&keys.seal).into()).encrypt((&nonce).into(), Payload { msg: &plain, aad: &aad(keys, id.as_bytes()) });
    plain.fill(0);
    core::hint::black_box(&plain);
    let mut wrap = nonce.to_vec();
    wrap.extend_from_slice(&ct.ok()?);
    Some(vec![VsfType::hb(keys.kfp.to_vec()), VsfType::v(vsf::crypto_algorithms::WRAP_XCHACHA20POLY1305, wrap)])
}

/// A network's fact as this device reads it with the keys it holds.
#[derive(PartialEq, Eq)]
pub enum Read {
    /// Opened: the network.
    Net(Net),
    /// Sealed under a fleet key this device does not hold (a rotation): nothing here can open it.
    Foreign,
    /// Under this fleet key's fingerprint and not a network this build reads: altered, another identity's, or a later build's form.
    Unreadable,
}

/// The fact (`id`, `value`) opened with `keys`.
/// WHY every check: the fact came from another device or fgtw.org; one that is not exactly a network sealed by `seal` is no network, and is never written into the device's list.
pub fn open(keys: &Keys, id: &[VsfType], value: &[VsfType]) -> Read {
    let id = match id {
        [VsfType::hb(b)] if b.len() == 32 => b.as_slice(),
        _ => return Read::Unreadable,
    };
    let (mut kfp, mut wrap) = (None, None);
    for v in value {
        match v {
            VsfType::hb(b) => kfp = Some(b.as_slice()),
            VsfType::v(w, b) if *w == vsf::crypto_algorithms::WRAP_XCHACHA20POLY1305 => wrap = Some(b.as_slice()),
            _ => {}
        }
    }
    let (Some(kfp), Some(wrap)) = (kfp, wrap) else { return Read::Unreadable };
    if kfp != keys.kfp {
        return Read::Foreign;
    }
    // Shorter than a nonce and a tag it is not a wrap, and the split below would panic.
    if wrap.len() < 24 + 16 {
        return Read::Unreadable;
    }
    let (nonce, ct) = wrap.split_at(24);
    let nonce: [u8; 24] = nonce.try_into().unwrap();
    let Ok(mut plain) = XChaCha20Poly1305::new((&keys.seal).into()).decrypt((&nonce).into(), Payload { msg: ct, aad: &aad(keys, id) }) else { return Read::Unreadable };
    let (mut name, mut pass, mut manual) = (None, Vec::new(), false);
    let mut at = 0;
    let mut whole = true;
    while at < plain.len() {
        match vsf::parse(&plain, &mut at) {
            Ok(VsfType::nw(s)) => name = Some(s.as_bytes().to_vec()),
            Ok(VsfType::a(s)) => pass = s.as_bytes().to_vec(),
            Ok(VsfType::u0(b)) => manual = b,
            _ => {
                whole = false;
                break;
            }
        }
    }
    plain.fill(0);
    core::hint::black_box(&plain);
    let net = Net { name: name.unwrap_or_default(), pass, manual };
    // The name under its own id, and a network a list keeps: else the fact is not one this build reads.
    if whole && network::keepable(&net.name, &net.pass) && blake3::keyed_hash(&keys.id, &net.name).as_bytes() == id {
        Read::Net(net)
    } else {
        Read::Unreadable
    }
}

/// What one join decided (`sync`): the space and its baseline as they stand once the list is written, the list to write when it changed, and what moved.
/// The caller writes the list first and takes the space and the baseline only when the vault took it: a baseline that said the list held a network it does not would read as the person's forget at the next join.
pub struct Plan {
    pub space: Space,
    pub base: Baseline,
    /// The device's list as it must be written; None when it stands as it is. Passphrases in it: `wipe` it once written.
    pub nets: Option<Vec<Kept>>,
    /// Whether the space changed (a network joined here, changed here or forgotten here).
    pub space_changed: bool,
    /// Networks written into the list from the space (new here, or changed by a sibling).
    pub landed: usize,
    /// Networks let go from the list (forgotten on a sibling).
    pub let_go: usize,
    /// Facts written into the space (joined here, or changed here).
    pub sent: usize,
    /// Tombstones written into the space (forgotten here).
    pub forgotten: usize,
    /// Facts left alone: sealed under another fleet key, or not a network this build reads.
    pub unread: usize,
    /// The device's list as it must be written (a network the person forgot let go from it too); None when it stands as it is. Passphrases in it: `wipe` it once written.
    pub device: Option<Vec<Kept>>,
    /// Networks of the device's list copied into the person's (new to them, or joined here later than the passphrase they held).
    pub took: usize,
    /// A network of the device's list joined later than the person's forget of it and was left there: the caller joins again, and that join takes it.
    pub again: bool,
    /// Entries of the device's list that took the person's newer passphrase (`give`).
    pub gave: usize,
    /// Facts and tombstones of the person's networks stamped later than this device's clock (`now`): taken as written, counted so the caller can say so. A sibling's clock runs ahead, or this one's behind.
    pub future: usize,
}

/// When the person last had this network with this passphrase and mark, as far as this device knows: the later of when this device joined it from their list and, when the space holds exactly it, the fact's stamp (when a sibling joined it). None: typed here and not joined yet.
fn held_since(space: &Space, kind: &[u8; 32], keys: &Keys, k: &Kept) -> Option<i64> {
    let id = fact_id(keys, &k.name);
    let theirs = seal(keys, &Net::of(k)).and_then(|v| space.get(kind, &id).filter(|e| !e.gone && bytes_of(&e.value) == bytes_of(&v)).map(|e| e.updated));
    match (k.joined, theirs) {
        (Some(a), Some(b)) => Some(if b > a { b } else { a }),
        (a, b) => a.or(b),
    }
}

/// The device's networks copied into the person's list at an attest (docs/WIFI.md "The device's networks at attest"): how many were copied.
/// - One that has joined on this device (it carries a time joined) and that the person does not hold is copied whole: its name, its passphrase, when it joined, its mark. The device keeps its own.
/// - One never joined (a mistyped passphrase, a join under way) is never copied.
/// - One the person holds with the same passphrase is theirs already and is left as they have it.
/// - One the person holds with another passphrase: the one that joined later stands (the device's time joined against `held_since`), and when the person's has no time yet (typed, its join under way) nothing is decided at this join.
/// Nothing marks a network as copied: the next person to attest is given the same.
fn take(space: &Space, kind: &[u8; 32], keys: &Keys, person: &mut Vec<Kept>, device: &[Kept]) -> usize {
    let mut took = 0;
    for d in device {
        let Some(t) = d.joined else { continue };
        match person.iter().position(|p| p.name == d.name) {
            None => {
                person.push(d.clone());
                took += 1;
            }
            Some(i) => {
                if person[i].pass != d.pass && held_since(space, kind, keys, &person[i]).is_some_and(|theirs| t > theirs) {
                    person[i].pass.fill(0);
                    person[i] = d.clone();
                    took += 1;
                }
            }
        }
    }
    took
}

/// The device's entries that take the person's newer passphrase (docs/WIFI.md "The device's copy takes the newer passphrase"; owner, 2026-12-11): how many did.
/// - A network both lists keep with two passphrases, the person's held later (`held_since`) than the device last joined with its own: the device's entry takes the person's passphrase, so the device joins it before anyone attests after the router's passphrase changed.
/// - The device's entry keeps its own time joined and its own mark: neither is the person's.
/// - Never for a passphrase the person typed whose join has not keyed (no time yet), and never for a device's entry that has not joined (its join is under way): nothing is decided at this join.
fn give(space: &Space, kind: &[u8; 32], keys: &Keys, person: &[Kept], device: &mut [Kept]) -> usize {
    let mut gave = 0;
    for d in device.iter_mut() {
        let Some(t) = d.joined else { continue };
        let Some(p) = person.iter().find(|p| p.name == d.name) else { continue };
        if p.pass != d.pass && held_since(space, kind, keys, p).is_some_and(|theirs| theirs > t) {
            d.pass.fill(0);
            d.pass = p.pass.clone();
            gave += 1;
        }
    }
    gave
}

/// One join of this device's list of the person's networks (`local`, its `wifi.cred` as read) to the space.
/// Every join and every forget has its Eagle time, and the later one stands (owner, 2026-12-11: "Timestamp of join newer? JOIN!"): a fact's stamp is when its network was joined (this device's time joined, from its list), a tombstone's when it was forgotten, a mark's when the person disconnected.
/// - A network of the list that the space has no entry for is written into it when it has joined here, stamped when it joined; one never joined here that the list last agreed to (it came from the space, and a copy of the space lost it) is put back, stamped now; one typed here and not joined waits for its join.
/// - One the space holds as the list does: nothing moves, whatever the times.
/// - One the space holds otherwise (another passphrase, or the mark), by who moved since they last agreed (`Baseline::agrees`):
///   - only the list (the person typed a passphrase that joined, disconnected, or connected again, on this device): the list's goes into the space, stamped when it joined (a disconnect: now) and past the fact it replaces;
///   - only the space (a sibling's change): the space's is written into the list, unless this device joined the network later than that change, when the list's stands and goes into the space stamped when it joined;
///   - both, or a list never joined to the space before (a fresh device, a network copied from the device's own list): the later stands, the list's time joined (a disconnect: now) against the fact's stamp.
/// - One the space holds a tombstone for: it stays, and is written into the space again stamped when it joined, when this device joined it later than the forget; else it goes from the list. So a join with the same passphrase after a forget made elsewhere stands (until 2026-12-11 it was let go: values were compared where both had agreed, never times).
/// - A live fact the list lacks is written into it (never joined here, the mark as the origin has it), or is forgotten in the space when the list lost it since it last agreed (`reconcile`, which is handed a list that already agrees for every network it holds, and so records what was agreed and decides nothing else).
/// - First the device's own list (`device`, its `wifi.net` as read; empty when it could not be) is copied from (`take`), so a network joined before anyone attested is the person's from this join on. A network the join then lets go (the person forgot it on a sibling) goes from the device's list too when the device has not joined it since that forget; one joined since stays, and the caller's next join takes it (`Plan::again`). Last, a device's entry takes the person's newer passphrase (`give`).
/// `key` is the person's kind key, `keys` the fleet key's (`Keys::new`), `me` this device's key, `now` the Eagle time.
pub fn sync(space: &Space, key: &KindKey, keys: &Keys, base: &Baseline, local: &[Kept], device: &[Kept], me: &[u8; 32], now: i64) -> Plan {
    let kind = kinds::WIFI_NETWORK.id(key);
    let mut nets = local.to_vec();
    let took = take(space, &kind, keys, &mut nets, device);
    let mut dev = device.to_vec();
    let (mut dev_changed, mut again) = (false, false);
    let what = alloc::string::String::from(kinds::WIFI_NETWORK.what);
    // The facts this device cannot read, by their ids: left out of the join altogether.
    let mut out: Vec<Vec<VsfType>> = Vec::new();
    for e in space.live(&kind) {
        if !matches!(open(keys, &e.id, &e.value), Read::Net(_)) {
            out.push(e.id.clone());
        }
    }
    let unread = out.len();
    let future = space.entries().iter().filter(|e| e.kind == kind && e.updated > now).count();
    let (mut s, mut b) = (space.clone(), base.clone());
    let (mut landed, mut let_go) = (0, 0);
    // The networks let go from the list, by name and id, for the device's own entries below.
    let mut gone: Vec<(Vec<u8>, Vec<VsfType>)> = Vec::new();
    let mut facts: Vec<Fact> = Vec::new();
    let mut i = 0;
    while i < nets.len() {
        let k = &nets[i];
        // WHY: a list never keeps a name twice (`network::keep`); one that did would make two facts of one id, so only the first is read.
        if nets[..i].iter().any(|b| b.name == k.name) {
            i += 1;
            continue;
        }
        let id = fact_id(keys, &k.name);
        let Some(value) = seal(keys, &Net::of(k)) else {
            i += 1;
            continue;
        };
        if out.contains(&id) {
            i += 1;
            continue;
        }
        // Whether the list holds this network as it did when it last agreed with the space: it has not moved here since.
        let list_same = base.agrees(&kind, &id, &value);
        // What stands for this network: the list's, written into the space at this stamp; the space's, written into the list; nothing of either yet (typed, its join not keyed); or the network let go.
        enum Stands {
            Agreed,
            List(i64),
            Space(Net),
            Waits,
            Forgotten,
        }
        let stands = match s.get(&kind, &id) {
            None => match k.joined {
                Some(t) => Stands::List(t),
                None if list_same => Stands::List(now),
                None => Stands::Waits,
            },
            Some(e) if !e.gone && bytes_of(&e.value) == bytes_of(&value) => Stands::Agreed,
            Some(e) if !e.gone => {
                // Whether the space holds this network as the list did when they last agreed: no sibling has moved it since.
                let space_same = base.agrees(&kind, &id, &e.value);
                // When the list's came to be as it is: a network marked "joined only when asked" was disconnected from after it joined, at a time the list does not keep, so no later than now; any other, when it joined.
                let moved_at = |t: i64| if k.manual { now } else { t };
                let list = match k.joined {
                    None => None,
                    // A change made here to the very fact this device last agreed to: stamped past it.
                    // WHY the step: the person made this change with that fact in front of them, so it is the later of the two whatever the clocks say; a sibling whose clock runs ahead wrote the fact, and a stamp not past it would lose the merge (`Entry::wins_over` takes the later stamp) and undo the change at the next join. PROOF: `a_change_made_here_wins_over_a_fact_stamped_ahead` joins at 200 over a fact stamped 2^50, and the passphrase reaches the sibling only because its stamp is 2^50 + 1. A Lamport step, as `reconcile` and `ahead` make; with honest clocks the stamp is the event's own time and the step never runs.
                    Some(t) if space_same => Some(if moved_at(t) > e.updated { moved_at(t) } else { e.updated + 1 }),
                    // A sibling's change, the list as it was: this device's join stands only when it is later than that change (a mark is no join).
                    Some(t) if list_same => (!k.manual && t > e.updated).then_some(t),
                    // Both moved, or never joined to the space before: the later stands.
                    Some(t) => (moved_at(t) > e.updated).then_some(moved_at(t)),
                };
                match (list, open(keys, &e.id, &e.value)) {
                    (Some(stamp), _) => Stands::List(stamp),
                    (None, _) if k.joined.is_none() && !list_same => Stands::Waits,
                    (None, Read::Net(n)) => Stands::Space(n),
                    // Every live fact left in the join opened above.
                    (None, _) => Stands::Waits,
                }
            }
            // A tombstone: the forget against this device's last join of the network.
            Some(e) => match k.joined {
                Some(t) if t > e.updated => Stands::List(t),
                None if !list_same => Stands::Waits,
                _ => Stands::Forgotten,
            },
        };
        match stands {
            Stands::Agreed => facts.push(Fact { kind, what: what.clone(), id, value, stamp: None }),
            Stands::List(stamp) => {
                s.put(kinds::WIFI_NETWORK.entry(key, id.clone(), value.clone(), stamp, *me, false));
                facts.push(Fact { kind, what: what.clone(), id, value, stamp: None });
            }
            Stands::Space(n) => {
                // The passphrase and the mark as the space has them; when this device last joined it stays its own.
                let k = &mut nets[i];
                k.pass.fill(0);
                k.pass = n.pass.clone();
                k.manual = n.manual;
                landed += 1;
                if let Some(value) = seal(keys, &n) {
                    facts.push(Fact { kind, what: what.clone(), id, value, stamp: None });
                }
            }
            // Typed here and not joined yet: neither sent nor written over until its join keys or fails.
            Stands::Waits => out.push(id),
            Stands::Forgotten => {
                let mut k = nets.remove(i);
                k.pass.fill(0);
                gone.push((k.name.clone(), id));
                let_go += 1;
                continue;
            }
        }
        i += 1;
    }
    // Every network of the list now agrees with the space or is left out: what is left for `reconcile` is the facts the list lacks (written into it, or forgotten here) and the record of what was agreed.
    let writes = reconcile(&mut s, &mut b, &facts, |k, id| *k == kind && !out.iter().any(|o| o[..] == *id), *me, now);
    for w in writes {
        match w {
            Write::Set { id, value, .. } => {
                // Every fact left in the join opened above; one that does not here is left as it is.
                let Read::Net(n) = open(keys, &id, &value) else { continue };
                match nets.iter_mut().find(|k| k.name == n.name) {
                    Some(k) => {
                        k.pass.fill(0);
                        k.pass = n.pass.clone();
                        k.manual = n.manual;
                    }
                    None => nets.push(Kept { name: n.name.clone(), pass: n.pass.clone(), joined: None, manual: n.manual }),
                }
                landed += 1;
            }
            Write::Remove { id, .. } => {
                if let Some(i) = nets.iter().position(|k| fact_id(keys, &k.name) == id) {
                    let mut k = nets.remove(i);
                    k.pass.fill(0);
                    gone.push((k.name.clone(), id));
                    let_go += 1;
                }
            }
        }
    }
    // The device's own entry for a network the person forgot: let go too when the device has not joined it since the forget (else it would join it before the next attest and hand it back), left when it has (typed again at the attest screen after the forget: the next join takes it, later than the tombstone).
    for (name, id) in &gone {
        let forgot = s.get(&kind, id).filter(|e| e.gone).map(|e| e.updated);
        if let (Some(j), Some(forgot)) = (dev.iter().position(|k| k.name == *name), forgot) {
            if dev[j].joined.is_some_and(|t| t > forgot) {
                again = true;
            } else if dev[j].joined.is_some() {
                let mut k = dev.remove(j);
                k.pass.fill(0);
                dev_changed = true;
            }
        }
    }
    let gave = give(&s, &kind, keys, &nets, &mut dev);
    dev_changed |= gave > 0;
    let (mut sent, mut forgotten) = (0, 0);
    for e in s.entries().iter().filter(|e| e.kind == kind) {
        if space.get(&kind, &e.id) != Some(e) {
            if e.gone {
                forgotten += 1;
            } else {
                sent += 1;
            }
        }
    }
    let changed = landed > 0 || let_go > 0 || took > 0;
    if !changed {
        wipe(&mut nets);
    }
    if !dev_changed {
        wipe(&mut dev);
    }
    Plan { space: s, base: b, nets: changed.then_some(nets), space_changed: sent > 0 || forgotten > 0, landed, let_go, sent, forgotten, unread, device: dev_changed.then_some(dev), took, again, gave, future }
}

/// A forget of the network joined now, or a Disconnect from it, written into the space before the driver acts on it (docs/WIFI.md "A forget goes out before the link drops"; owner, 2026-12-11: "forget network needs to get broadcasted to the fleet bedfore disconnect"), so it can go to the fleet and fgtw.org over the link that is about to drop. The space with it, or None when there is nothing to send first: the space keeps no live fact of the network (never sealed, or forgotten already), the list does not keep it (a Disconnect needs its passphrase to seal the mark), or the mark is there already.
/// - A forget is the fact's tombstone; a Disconnect the fact sealed again with the mark "joined only when asked".
/// - Stamped now, and past the fact it replaces, as a change made here is (`reconcile`).
/// - The baseline is not touched: the list still holds the network as it was, and the join after the driver has acted finds the list and the space agreeing. A join that runs before the driver acts takes it as a sibling's change, which comes to the same list.
pub fn ahead(space: &Space, key: &KindKey, keys: &Keys, local: &[Kept], name: &[u8], forget: bool, me: &[u8; 32], now: i64) -> Option<Space> {
    let id = fact_id(keys, name);
    let live = space.get(&kinds::WIFI_NETWORK.id(key), &id).filter(|e| !e.gone)?;
    let value = if forget {
        Vec::new()
    } else {
        let k = local.iter().find(|k| k.name == name)?;
        let mut marked = Net::of(k);
        marked.manual = true;
        let value = seal(keys, &marked)?;
        if bytes_of(&value) == bytes_of(&live.value) {
            return None;
        }
        value
    };
    // A Lamport step, as `reconcile` makes: a sibling whose clock runs ahead wrote the fact this replaces, and a stamp not past it would lose the merge.
    let stamp = if live.updated >= now { live.updated + 1 } else { now };
    let mut s = space.clone();
    s.put(kinds::WIFI_NETWORK.entry(key, id, value, stamp, *me, forget));
    Some(s)
}

/// A forget of the network joined now, or a Disconnect from it, on its way out while the link is held for it (docs/WIFI.md "A forget goes out before the link drops"; owner, 2026-12-11: "as long as my fleet has it or the bootstrap last case then that should work"): what has been tried and how it ended. The identity service (payloads/fgtw `space_ahead_step`) does the sending and tells this; this decides when the link may drop.
/// - The link may drop (`over`) as soon as the change is held somewhere else: one fleet device acknowledged its frame, or fgtw.org took the space.
/// - fgtw.org is asked (`org_due`) when no fleet device was heard, or when none acknowledged the first send of its frame (the transport sent every frame still out again, or gave every one up).
/// - With nobody holding it, the hold ends when everything has been tried: every frame ended and fgtw.org asked.
#[derive(Default)]
pub struct Hold {
    /// The frames were handed to the transport, one a fleet device heard.
    pushed: bool,
    frames: usize,
    /// Frames that ended, acknowledged or given up on.
    ended: usize,
    /// Frames the transport gave up on.
    failed: usize,
    /// A fleet device acknowledged its frame.
    acked: bool,
    /// fgtw.org: None not asked yet, Some(whether it took the space).
    org: Option<bool>,
}

impl Hold {
    /// The frames were handed to the transport: `frames` of them, one a fleet device heard.
    pub fn pushed(&mut self, frames: usize) {
        self.pushed = true;
        self.frames = frames;
    }

    /// One of the frames ended: acknowledged (`ok`), or given up on by the transport.
    pub fn sent(&mut self, ok: bool) {
        self.ended += 1;
        self.acked |= ok;
        self.failed += !ok as usize;
    }

    /// fgtw.org was asked: whether it took the space.
    pub fn org(&mut self, took: bool) {
        self.org = Some(took);
    }

    /// Whether the frames are still to be handed to the transport.
    pub fn unpushed(&self) -> bool {
        !self.pushed
    }

    /// Whether fgtw.org is to be asked now. `resent`: the transport has sent every frame still out again at least once, its first send unanswered for the transport's own first wait.
    pub fn org_due(&self, resent: bool) -> bool {
        self.pushed && !self.acked && self.org.is_none() && (self.ended >= self.frames || resent)
    }

    /// Whether the link may drop.
    pub fn over(&self) -> bool {
        self.acked || self.org == Some(true) || (self.pushed && self.ended >= self.frames && self.org.is_some())
    }

    /// Whether a fleet device is still owed the change when the hold is over: its frame still out, or given up on. The caller hands the space to the fleet devices heard again at a later pass.
    pub fn fleet_owed(&self) -> bool {
        self.ended < self.frames || self.failed > 0
    }

    /// How many frames went out, how many of those ended, and how many of those were given up on.
    pub fn frames(&self) -> (usize, usize, usize) {
        (self.frames, self.ended, self.failed)
    }

    /// What fgtw.org said: None not asked, Some(whether it took the space).
    pub fn org_took(&self) -> Option<bool> {
        self.org
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kind_key;

    const HP: [u8; 32] = [0x11; 32];
    const FK: [u8; 32] = [0x22; 32];
    const FK1: [u8; 32] = [0x33; 32];
    const PRO: [u8; 32] = [1; 32];
    const AKITA: [u8; 32] = [2; 32];
    const THIRD: [u8; 32] = [3; 32];

    /// One device: its list of the person's networks, its copy of the space and its baseline.
    #[derive(Default)]
    struct Device {
        list: Vec<Kept>,
        /// The device's own list (`wifi.net`): the same whoever attests.
        net: Vec<Kept>,
        space: Space,
        base: Baseline,
    }

    impl Device {
        /// One join under fleet key `fk`, the list written as the identity service writes it.
        fn join(&mut self, me: &[u8; 32], fk: &[u8; 32], now: i64) -> Plan {
            let keys = Keys::new(fk, &HP);
            let kk = kind_key(fk);
            self.space.rekey(&kk);
            let p = sync(&self.space, &kk, &keys, &self.base, &self.list, &self.net, me, now);
            if let Some(n) = &p.nets {
                self.list = n.clone();
            }
            if let Some(n) = &p.device {
                self.net = n.clone();
            }
            self.space = p.space.clone();
            self.base = p.base.clone();
            p
        }

        /// A sibling's copy taken in, as the fleet carries it: thru its document.
        fn take(&mut self, from: &Device) {
            self.space.merge(Space::from_doc(&from.space.to_doc(0).unwrap()).unwrap());
        }

        fn has(&self, name: &str) -> Option<&Kept> {
            self.list.iter().find(|k| k.name == name.as_bytes())
        }
    }

    fn kept(name: &str, pass: &str, joined: Option<i64>) -> Kept {
        Kept { name: name.as_bytes().to_vec(), pass: pass.as_bytes().to_vec(), joined, manual: false }
    }

    fn net(name: &str, pass: &str, manual: bool) -> Net {
        Net { name: name.as_bytes().to_vec(), pass: pass.as_bytes().to_vec(), manual }
    }

    fn holds(hay: &[u8], needle: &[u8]) -> bool {
        hay.windows(needle.len()).any(|w| w == needle)
    }

    #[test]
    fn a_network_seals_and_opens_and_the_same_one_seals_alike() {
        let keys = Keys::new(&FK, &HP);
        for n in [net("pangolin", "a made-up passphrase", false), net("lobby", "", false), net("work", "another made-up one", true), Net { name: vec![0xFF, 0x00, 0x80], pass: b"12345678".to_vec(), manual: false }] {
            let id = fact_id(&keys, &n.name);
            let v = seal(&keys, &n).unwrap();
            assert!(open(&keys, &id, &v) == Read::Net(n.clone()));
            assert_eq!(bytes_of(&seal(&keys, &n).unwrap()), bytes_of(&v), "the same network seals to the same bytes");
            // Thru a document, as it travels: the same value.
            let mut s = Space::new();
            s.put(kinds::WIFI_NETWORK.entry(&kind_key(&FK), id.clone(), v.clone(), 5, PRO, false));
            let back = Space::from_doc(&s.to_doc(0).unwrap()).unwrap();
            assert_eq!(bytes_of(&back.entries()[0].value), bytes_of(&v));
            assert!(open(&keys, &back.entries()[0].id, &back.entries()[0].value) == Read::Net(n.clone()));
        }
        // Another passphrase, or the mark: another nonce and other bytes under the same id.
        let (a, b, c) = (seal(&keys, &net("pangolin", "a made-up passphrase", false)).unwrap(), seal(&keys, &net("pangolin", "b made-up passphrase", false)).unwrap(), seal(&keys, &net("pangolin", "a made-up passphrase", true)).unwrap());
        let wrap = |v: &[VsfType]| match &v[1] {
            VsfType::v(_, w) => w.clone(),
            _ => panic!("no wrap"),
        };
        assert_ne!(wrap(&a)[..24], wrap(&b)[..24]);
        assert_ne!(wrap(&a)[..24], wrap(&c)[..24]);
        assert_eq!(fact_id(&keys, b"pangolin"), fact_id(&Keys::new(&FK, &HP), b"pangolin"));
        // Not a network a list keeps: never sealed.
        assert!(seal(&keys, &net("", "12345678", false)).is_none());
        assert!(seal(&keys, &net("n", "short", false)).is_none());
        assert!(seal(&keys, &net("n", "not ascii é passphrase", false)).is_none());
    }

    #[test]
    fn a_wrong_key_a_wrong_identity_and_an_altered_wrap_are_refused() {
        let keys = Keys::new(&FK, &HP);
        let n = net("pangolin", "a made-up passphrase", false);
        let (id, v) = (fact_id(&keys, &n.name), seal(&keys, &n).unwrap());
        // Another fleet key: its fingerprint says so before anything is opened.
        assert!(open(&Keys::new(&FK1, &HP), &id, &v) == Read::Foreign);
        // This fleet key's fingerprint on a wrap sealed under another: does not open.
        let other = seal(&Keys::new(&FK1, &HP), &n).unwrap();
        let forged = vec![v[0].clone(), other[1].clone()];
        assert!(open(&keys, &id, &forged) == Read::Unreadable);
        // Another identity's handle proof, the same fleet key bytes: does not open.
        assert!(open(&Keys::new(&FK, &[0x12; 32]), &id, &v) == Read::Unreadable);
        // One bit of the wrap, and a wrap cut short.
        let VsfType::v(w, bytes) = &v[1] else { panic!("no wrap") };
        let mut bent = bytes.clone();
        let last = bent.len() - 1;
        bent[last] ^= 1;
        assert!(open(&keys, &id, &[v[0].clone(), VsfType::v(*w, bent)]) == Read::Unreadable);
        assert!(open(&keys, &id, &[v[0].clone(), VsfType::v(*w, bytes[..39].to_vec())]) == Read::Unreadable);
        // Under another network's id (a fact moved): does not open.
        assert!(open(&keys, &fact_id(&keys, b"another"), &v) == Read::Unreadable);
        // No fingerprint, no wrap, an id that is not one.
        assert!(open(&keys, &id, &v[..1]) == Read::Unreadable);
        assert!(open(&keys, &id, &v[1..]) == Read::Unreadable);
        assert!(open(&keys, &[VsfType::u(0, false)], &v) == Read::Unreadable);
    }

    #[test]
    fn a_network_joined_on_one_device_reaches_the_others_sealed() {
        let (mut pro, mut akita) = (Device::default(), Device::default());
        pro.list = vec![kept("pangolin", "a made-up passphrase", Some(1 << 40)), kept("lobby", "", Some(7))];
        let p = pro.join(&PRO, &FK, 100);
        assert!(p.space_changed && p.sent == 2 && p.nets.is_none());
        // Nothing of either network is readable in the space's document: no name, no passphrase.
        let doc = pro.space.to_doc(0).unwrap();
        for plain in [b"pangolin".as_slice(), b"a made-up passphrase", b"lobby"] {
            assert!(!holds(&doc, plain));
        }
        // The other device, which has none: both land, never joined there, the passphrase whole.
        akita.take(&pro);
        let p = akita.join(&AKITA, &FK, 200);
        assert!(p.landed == 2 && !p.space_changed);
        assert_eq!(akita.has("pangolin"), Some(&kept("pangolin", "a made-up passphrase", None)));
        assert_eq!(akita.has("lobby"), Some(&kept("lobby", "", None)));
        // And again: nothing moves either way, and the first device's time joined is its own.
        let p = akita.join(&AKITA, &FK, 300);
        assert!(p.nets.is_none() && !p.space_changed);
        pro.take(&akita);
        let p = pro.join(&PRO, &FK, 400);
        assert!(p.nets.is_none() && !p.space_changed);
        assert_eq!(pro.has("pangolin").unwrap().joined, Some(1 << 40));
    }

    #[test]
    fn one_typed_and_not_joined_yet_stays_on_the_device() {
        let mut pro = Device::default();
        pro.list = vec![kept("pangolin", "a mistyped passphrase", None)];
        let p = pro.join(&PRO, &FK, 100);
        assert!(!p.space_changed && p.nets.is_none() && pro.space.entries().is_empty());
        // The join failed and the driver took it out again: nothing was ever sent, nothing is forgotten.
        pro.list.clear();
        let p = pro.join(&PRO, &FK, 200);
        assert!(!p.space_changed && pro.space.entries().is_empty());
        // Typed right and joined: sent.
        pro.list = vec![kept("pangolin", "a made-up passphrase", Some(300))];
        assert!(pro.join(&PRO, &FK, 300).sent == 1);
        // Another passphrase typed for it, its join not yet keyed: the space keeps the one that joined, and a sibling's copy is not written over.
        pro.list = vec![kept("pangolin", "b made-up passphrase", None)];
        let p = pro.join(&PRO, &FK, 400);
        assert!(!p.space_changed && p.nets.is_none());
        // It keyed: the new passphrase goes out.
        pro.list[0].joined = Some(500);
        assert!(pro.join(&PRO, &FK, 500).sent == 1);
        let mut akita = Device::default();
        akita.take(&pro);
        akita.join(&AKITA, &FK, 600);
        assert_eq!(akita.has("pangolin").unwrap().pass, b"b made-up passphrase");
    }

    #[test]
    fn a_forget_travels_both_ways_and_a_join_again_wins() {
        let (mut pro, mut akita) = (Device::default(), Device::default());
        pro.list = vec![kept("pangolin", "a made-up passphrase", Some(5)), kept("work", "another made-up one", Some(6))];
        pro.join(&PRO, &FK, 100);
        akita.take(&pro);
        akita.join(&AKITA, &FK, 200);
        // Forgotten on the device that joined it: gone from the other's list.
        pro.list.retain(|k| k.name != b"pangolin");
        let p = pro.join(&PRO, &FK, 300);
        assert!(p.forgotten == 1 && p.sent == 0);
        akita.take(&pro);
        let p = akita.join(&AKITA, &FK, 400);
        assert!(p.let_go == 1 && akita.has("pangolin").is_none() && akita.has("work").is_some());
        // Forgotten on a device that never joined it: gone from the one that did.
        akita.list.retain(|k| k.name != b"work");
        assert!(akita.join(&AKITA, &FK, 500).forgotten == 1);
        pro.take(&akita);
        let p = pro.join(&PRO, &FK, 600);
        assert!(p.let_go == 1 && pro.list.is_empty());
        // The tombstone's fact keeps no wrap.
        assert!(pro.space.entries().iter().all(|e| e.gone && e.value.is_empty()));
        // Joined again after the forget: the fact is live again, and reaches the other.
        pro.list = vec![kept("work", "another made-up one", Some(700))];
        assert!(pro.join(&PRO, &FK, 700).sent == 1);
        akita.take(&pro);
        assert!(akita.join(&AKITA, &FK, 800).landed == 1);
        assert!(akita.has("work").is_some());
    }

    #[test]
    fn joined_only_when_asked_is_the_same_on_every_device() {
        let (mut pro, mut akita) = (Device::default(), Device::default());
        pro.list = vec![kept("pangolin", "a made-up passphrase", Some(5))];
        pro.join(&PRO, &FK, 100);
        akita.take(&pro);
        akita.join(&AKITA, &FK, 200);
        // The second device joins it by itself, as the first does.
        akita.list[0].joined = Some(250);
        assert!(!akita.join(&AKITA, &FK, 260).space_changed, "when a device joined is its own");
        // The person disconnects from it on the first: the mark reaches the second, which keeps its own time joined.
        pro.list[0].manual = true;
        assert!(pro.join(&PRO, &FK, 300).sent == 1);
        akita.take(&pro);
        assert!(akita.join(&AKITA, &FK, 400).landed == 1);
        assert_eq!(akita.has("pangolin"), Some(&Kept { manual: true, ..kept("pangolin", "a made-up passphrase", Some(250)) }));
        // A tap on Connect on the second joins it and clears the mark: cleared on the first too.
        akita.list[0].manual = false;
        assert!(akita.join(&AKITA, &FK, 500).sent == 1);
        pro.take(&akita);
        assert!(pro.join(&PRO, &FK, 600).landed == 1);
        assert!(!pro.has("pangolin").unwrap().manual);
    }

    #[test]
    fn a_passphrase_changed_on_a_sibling_lands_on_a_copy_never_joined() {
        let (mut pro, mut akita) = (Device::default(), Device::default());
        pro.list = vec![kept("pangolin", "a made-up passphrase", Some(5))];
        pro.join(&PRO, &FK, 100);
        akita.take(&pro);
        akita.join(&AKITA, &FK, 200);
        pro.list = vec![kept("pangolin", "b made-up passphrase", Some(300))];
        pro.join(&PRO, &FK, 300);
        akita.take(&pro);
        assert!(akita.join(&AKITA, &FK, 400).landed == 1);
        assert_eq!(akita.has("pangolin"), Some(&kept("pangolin", "b made-up passphrase", None)));
        assert_eq!(akita.list.len(), 1);
    }

    #[test]
    fn a_rotated_fleet_key_seals_every_joined_network_again_from_the_list() {
        let (mut pro, mut akita, mut third) = (Device::default(), Device::default(), Device::default());
        pro.list = vec![kept("pangolin", "a made-up passphrase", Some(5)), kept("lobby", "", Some(6))];
        pro.join(&PRO, &FK, 100);
        akita.take(&pro);
        akita.join(&AKITA, &FK, 200);
        // The fleet key is rotated; no device keeps the one before. The first device's next join writes both again under the new key.
        let p = pro.join(&PRO, &FK1, 300);
        assert!(p.sent == 2 && p.forgotten == 0 && p.unread == 2 && p.nets.is_none());
        let (old, new) = (Keys::new(&FK, &HP), Keys::new(&FK1, &HP));
        let kind = kinds::WIFI_NETWORK.id(&kind_key(&FK1));
        for e in pro.space.live(&kind) {
            let (a, b) = (open(&old, &e.id, &e.value), open(&new, &e.id, &e.value));
            assert!(matches!((a, b), (Read::Net(_), Read::Foreign) | (Read::Foreign, Read::Net(_))));
        }
        assert_eq!(pro.space.live(&kind).count(), 4, "the facts under the key before are left as they are");
        assert_ne!(fact_id(&old, b"pangolin"), fact_id(&new, b"pangolin"));
        // The second device under the new key: its copies agree with the new facts, nothing is written or removed, and it does not forget what it never joined.
        akita.take(&pro);
        let p = akita.join(&AKITA, &FK1, 400);
        assert!(p.nets.is_none() && !p.space_changed && akita.list.len() == 2);
        let p = akita.join(&AKITA, &FK1, 450);
        assert!(p.nets.is_none() && !p.space_changed && akita.list.len() == 2);
        // A device that joins the fleet after the rotation holds only the new key: it takes both, and nothing of the facts it cannot open.
        third.take(&pro);
        let p = third.join(&THIRD, &FK1, 500);
        assert!(p.landed == 2 && p.unread == 2 && !p.space_changed);
        assert_eq!(third.has("pangolin"), Some(&kept("pangolin", "a made-up passphrase", None)));
        let p = third.join(&THIRD, &FK1, 550);
        assert!(p.nets.is_none() && !p.space_changed, "a fact it cannot open is never taken for a forget");
        // A forget under the new key still reaches every device.
        pro.list.retain(|k| k.name != b"pangolin");
        assert!(pro.join(&PRO, &FK1, 600).forgotten == 1);
        third.take(&pro);
        assert!(third.join(&THIRD, &FK1, 700).let_go == 1);
        assert!(third.has("pangolin").is_none() && third.has("lobby").is_some());
    }

    #[test]
    fn a_device_that_missed_the_rotation_reads_nothing_of_the_new_key_as_a_forget() {
        // The second device still holds the key before and is handed facts sealed under the new one (they cannot reach it sealed otherwise, but its list must be safe if they do).
        let (mut pro, mut akita) = (Device::default(), Device::default());
        pro.list = vec![kept("pangolin", "a made-up passphrase", Some(5))];
        pro.join(&PRO, &FK, 100);
        akita.take(&pro);
        akita.join(&AKITA, &FK, 200);
        pro.join(&PRO, &FK1, 300);
        let mut handed = pro.space.clone();
        handed.rekey(&kind_key(&FK));
        akita.space.merge(handed);
        let p = akita.join(&AKITA, &FK, 400);
        assert!(p.nets.is_none() && !p.space_changed && p.unread == 1 && akita.list.len() == 1);
    }

    #[test]
    fn a_fact_this_build_cannot_read_is_left_alone_with_the_network_it_names() {
        let mut pro = Device::default();
        pro.list = vec![kept("pangolin", "a made-up passphrase", Some(5))];
        pro.join(&PRO, &FK, 100);
        // A later build wrote the same network's fact in a form this one does not read (the fingerprint the same, the wrap other bytes).
        let keys = Keys::new(&FK, &HP);
        let kk = kind_key(&FK);
        let id = fact_id(&keys, b"pangolin");
        let odd = vec![VsfType::hb(fgtw::fanout::fleet_key_fingerprint(&FK).to_vec()), VsfType::v(vsf::crypto_algorithms::WRAP_XCHACHA20POLY1305, vec![7; 80])];
        pro.space.put(kinds::WIFI_NETWORK.entry(&kk, id.clone(), odd.clone(), 1 << 20, AKITA, false));
        for now in [200, 300] {
            let p = pro.join(&PRO, &FK, now);
            assert!(p.nets.is_none() && !p.space_changed && p.unread == 1);
        }
        assert_eq!(pro.space.get(&kinds::WIFI_NETWORK.id(&kk), &id).unwrap().value, odd);
        assert!(pro.has("pangolin").is_some());
    }

    #[test]
    fn a_network_joined_before_attest_is_copied_to_the_person_and_one_never_joined_is_not() {
        let (mut pro, mut akita) = (Device::default(), Device::default());
        // Typed on the attest screen: one joined, one mistyped and never joined, one open and joined.
        pro.net = vec![kept("pangolin", "a made-up passphrase", Some(50)), kept("mistyped", "a wrong passphrase", None), Kept { manual: true, ..kept("lobby", "", Some(60)) }];
        let device = pro.net.clone();
        let p = pro.join(&PRO, &FK, 100);
        assert!(p.took == 2 && p.sent == 2 && p.space_changed && p.device.is_none() && !p.again);
        // Copied whole, the time it joined and its mark with it; the device's list is as it was.
        assert_eq!(pro.list, vec![device[0].clone(), device[2].clone()]);
        assert_eq!(pro.net, device);
        assert!(pro.has("mistyped").is_none());
        // Sealed from there as any network of theirs: it reaches their other device, and nothing of it is readable in the space.
        let doc = pro.space.to_doc(0).unwrap();
        assert!(!holds(&doc, b"pangolin") && !holds(&doc, b"a made-up passphrase") && !holds(&doc, b"a wrong passphrase"));
        akita.take(&pro);
        assert!(akita.join(&AKITA, &FK, 200).landed == 2);
        assert_eq!(akita.has("pangolin"), Some(&kept("pangolin", "a made-up passphrase", None)));
        assert!(akita.has("mistyped").is_none());
        // The next attest, and the one after: nothing more is copied and nothing is written.
        for now in [300, 400] {
            let p = pro.join(&PRO, &FK, now);
            assert!(p.took == 0 && p.nets.is_none() && p.device.is_none() && !p.space_changed);
        }
        // The mistyped one typed right and joined before a later attest: copied then.
        pro.net[1] = kept("mistyped", "the right passphrase", Some(500));
        let p = pro.join(&PRO, &FK, 600);
        assert!(p.took == 1 && p.sent == 1);
        assert_eq!(pro.has("mistyped").unwrap().pass, b"the right passphrase");
        // With no list of the device's to read, the join is as it was.
        pro.net.clear();
        let p = pro.join(&PRO, &FK, 700);
        assert!(p.took == 0 && p.nets.is_none() && !p.space_changed && pro.list.len() == 3);
    }

    #[test]
    fn everyone_who_attests_on_a_device_is_given_its_networks() {
        // Two people on one device: each their own list, space and fleet key; the device's list is the one both read.
        let (mut ana, mut ben) = (Device::default(), Device::default());
        let device = vec![kept("pangolin", "a made-up passphrase", Some(50))];
        ana.net = device.clone();
        assert!(ana.join(&PRO, &FK, 100).took == 1);
        // The second to attest is given the same, whoever attested before: nothing on the device says the first has it.
        ben.net = ana.net.clone();
        assert_eq!(ben.net, device);
        let p = ben.join(&PRO, &FK1, 200);
        assert!(p.took == 1 && p.sent == 1);
        assert_eq!(ben.has("pangolin"), ana.has("pangolin"));
        // The first forgets it while attested (the driver's FORGET lets it go from their list and the device's): a tombstone in their space, and it is not copied back.
        ana.list.clear();
        ana.net.clear();
        let p = ana.join(&PRO, &FK, 300);
        assert!(p.forgotten == 1 && p.took == 0 && ana.list.is_empty());
        // The second's list and space are theirs and are not reached: they still hold it, with the device's entry gone.
        ben.net = ana.net.clone();
        let p = ben.join(&PRO, &FK1, 400);
        assert!(p.nets.is_none() && !p.space_changed && p.device.is_none());
        assert!(ben.has("pangolin").is_some());
    }

    #[test]
    fn the_passphrase_that_joined_later_stands() {
        // The person holds the network, joined here at 100; the device's list has it with another passphrase.
        let mut pro = Device::default();
        pro.list = vec![kept("pangolin", "a made-up passphrase", Some(100))];
        pro.join(&PRO, &FK, 110);
        // The device's joined earlier: the person's stands, nothing of theirs is written, and the device's entry takes their passphrase (`give`).
        pro.net = vec![kept("pangolin", "b made-up passphrase", Some(90))];
        let p = pro.join(&PRO, &FK, 120);
        assert!(p.took == 0 && p.nets.is_none() && !p.space_changed && p.gave == 1);
        assert_eq!(pro.has("pangolin").unwrap().pass, b"a made-up passphrase");
        assert_eq!(pro.net, vec![kept("pangolin", "a made-up passphrase", Some(90))]);
        // The device's joined later (typed again on the attest screen): it stands, with its time, and goes into the space.
        pro.net = vec![kept("pangolin", "b made-up passphrase", Some(200))];
        let p = pro.join(&PRO, &FK, 210);
        assert!(p.took == 1 && p.sent == 1);
        assert_eq!(pro.list, vec![kept("pangolin", "b made-up passphrase", Some(200))]);
        assert_eq!(pro.net, vec![kept("pangolin", "b made-up passphrase", Some(200))]);
        // The same passphrase on both: nothing moves, whatever the times.
        pro.net[0].joined = Some(300);
        let p = pro.join(&PRO, &FK, 310);
        assert!(p.took == 0 && p.nets.is_none() && !p.space_changed);
        // A sibling joined it with a third passphrase at 400 and this device never joined that one: the fact's stamp is the person's time.
        let mut akita = Device::default();
        akita.take(&pro);
        akita.join(&AKITA, &FK, 320);
        akita.list = vec![kept("pangolin", "c made-up passphrase", Some(400))];
        assert!(akita.join(&AKITA, &FK, 410).sent == 1);
        pro.take(&akita);
        // The device's (joined at 300, before the sibling's 400) does not write over it, and takes it.
        let p = pro.join(&PRO, &FK, 420);
        assert!(p.landed == 1 && p.took == 0 && !p.space_changed && p.gave == 1);
        assert_eq!(pro.has("pangolin").unwrap().pass, b"c made-up passphrase");
        assert_eq!(pro.net, vec![kept("pangolin", "c made-up passphrase", Some(300))]);
        let p = pro.join(&PRO, &FK, 430);
        assert!(p.took == 0 && p.gave == 0 && p.nets.is_none() && p.device.is_none() && !p.space_changed);
        // The second passphrase typed again on the attest screen and joined after that: later than the sibling's, so it stands and reaches the sibling.
        pro.net = vec![kept("pangolin", "b made-up passphrase", Some(1 << 40))];
        let p = pro.join(&PRO, &FK, (1 << 40) + 1);
        assert!(p.took == 1 && p.sent == 1);
        akita.take(&pro);
        assert!(akita.join(&AKITA, &FK, (1 << 40) + 2).landed == 1);
        assert_eq!(akita.has("pangolin").unwrap().pass, b"b made-up passphrase");
        // A passphrase the person typed whose join is under way (no time yet, not in the space): nothing is decided at this join.
        pro.list = vec![kept("pangolin", "d made-up passphrase", None)];
        pro.net[0].joined = Some(1 << 41);
        let p = pro.join(&PRO, &FK, (1 << 41) + 1);
        assert!(p.took == 0 && p.nets.is_none() && !p.space_changed);
    }

    #[test]
    fn a_forget_lets_the_devices_entry_go_too() {
        let (mut pro, mut akita) = (Device::default(), Device::default());
        pro.net = vec![kept("pangolin", "a made-up passphrase", Some(50)), kept("work", "another made-up one", Some(60))];
        pro.join(&PRO, &FK, 100);
        akita.take(&pro);
        akita.join(&AKITA, &FK, 200);
        // Forgotten on this device while attested: the driver lets it go from both lists, so it is a tombstone and is never copied back.
        pro.list.retain(|k| k.name != b"pangolin");
        pro.net.retain(|k| k.name != b"pangolin");
        let p = pro.join(&PRO, &FK, 300);
        assert!(p.forgotten == 1 && p.took == 0 && pro.has("pangolin").is_none());
        assert!(pro.join(&PRO, &FK, 310).nets.is_none());
        // Forgotten on a sibling: let go from the person's list here and from the device's, which would else join it before the next attest and hand it back.
        akita.list.retain(|k| k.name != b"work");
        assert!(akita.join(&AKITA, &FK, 400).forgotten == 1);
        pro.take(&akita);
        let p = pro.join(&PRO, &FK, 500);
        assert!(p.let_go == 1 && p.took == 0 && !p.again && p.device.is_some());
        assert!(pro.list.is_empty() && pro.net.is_empty());
        let p = pro.join(&PRO, &FK, 510);
        assert!(p.nets.is_none() && p.device.is_none() && !p.space_changed);
        // A device that never held it for the person and has it in its own list from before the forget: copied and let go in the one join, the device's entry with it.
        let mut third = Device::default();
        third.net = vec![kept("work", "another made-up one", Some(70))];
        third.take(&pro);
        let p = third.join(&THIRD, &FK, 600);
        assert!(p.let_go == 1 && !p.space_changed && third.list.is_empty() && third.net.is_empty());
        // Typed again on the attest screen after the forget (joined later than the tombstone): the device keeps it, and the next join takes it for the person again.
        pro.list = vec![kept("home", "a third made-up one", Some(700))];
        pro.net = vec![kept("home", "a third made-up one", Some(700))];
        pro.join(&PRO, &FK, 710);
        akita.take(&pro);
        akita.join(&AKITA, &FK, 720);
        akita.list.retain(|k| k.name != b"home");
        assert!(akita.join(&AKITA, &FK, 800).forgotten == 1);
        pro.net[0].joined = Some(1 << 40);
        pro.take(&akita);
        let p = pro.join(&PRO, &FK, (1 << 40) + 1);
        assert!(p.let_go == 1 && p.again && p.device.is_none() && pro.list.is_empty() && pro.net.len() == 1);
        let p = pro.join(&PRO, &FK, (1 << 40) + 2);
        assert!(p.took == 1 && p.sent == 1 && !p.again);
        assert!(pro.has("home").is_some());
        akita.take(&pro);
        assert!(akita.join(&AKITA, &FK, (1 << 40) + 3).landed == 1);
    }

    #[test]
    fn a_forget_of_the_network_joined_goes_out_before_the_driver_lets_it_go() {
        let (mut pro, mut akita) = (Device::default(), Device::default());
        pro.list = vec![kept("pangolin", "a made-up passphrase", Some(50))];
        pro.net = pro.list.clone();
        pro.join(&PRO, &FK, 100);
        akita.take(&pro);
        akita.join(&AKITA, &FK, 200);
        let (keys, kk) = (Keys::new(&FK, &HP), kind_key(&FK));
        // The person taps Forget on the network joined: the tombstone is in the space with the list untouched, and the sibling lets the network go while this device is still on it.
        pro.space = ahead(&pro.space, &kk, &keys, &pro.list, b"pangolin", true, &PRO, 300).unwrap();
        assert!(pro.has("pangolin").is_some() && pro.net.len() == 1);
        akita.take(&pro);
        assert!(akita.join(&AKITA, &FK, 310).let_go == 1 && akita.list.is_empty());
        // A second ask has nothing to send, and neither has one for a network the space never held.
        assert!(ahead(&pro.space, &kk, &keys, &pro.list, b"pangolin", true, &PRO, 320).is_none());
        assert!(ahead(&pro.space, &kk, &keys, &pro.list, b"never sealed", true, &PRO, 320).is_none());
        // The driver then lets it go from both lists, and the join after it finds the space and the list agreeing: nothing more to send, nothing written, now and after.
        pro.list.clear();
        pro.net.clear();
        for now in [330, 340] {
            let p = pro.join(&PRO, &FK, now);
            assert!(!p.space_changed && p.nets.is_none() && p.device.is_none() && p.took == 0);
        }
        // The same with a join of the space falling between the ask and the driver: the join lets it go from both lists itself, as a sibling's forget.
        let mut pro = Device::default();
        pro.list = vec![kept("pangolin", "a made-up passphrase", Some(50))];
        pro.net = pro.list.clone();
        pro.join(&PRO, &FK, 100);
        pro.space = ahead(&pro.space, &kk, &keys, &pro.list, b"pangolin", true, &PRO, 300).unwrap();
        let p = pro.join(&PRO, &FK, 310);
        assert!(p.let_go == 1 && !p.space_changed && !p.again && pro.list.is_empty() && pro.net.is_empty());
    }

    #[test]
    fn a_disconnect_from_the_network_joined_goes_out_before_the_driver_leaves_it() {
        let (mut pro, mut akita) = (Device::default(), Device::default());
        pro.list = vec![kept("pangolin", "a made-up passphrase", Some(50))];
        pro.join(&PRO, &FK, 100);
        akita.take(&pro);
        akita.join(&AKITA, &FK, 200);
        let (keys, kk) = (Keys::new(&FK, &HP), kind_key(&FK));
        pro.space = ahead(&pro.space, &kk, &keys, &pro.list, b"pangolin", false, &PRO, 300).unwrap();
        assert!(!pro.list[0].manual);
        akita.take(&pro);
        assert!(akita.join(&AKITA, &FK, 310).landed == 1 && akita.has("pangolin").unwrap().manual);
        // The mark is there already: nothing to send first. A network the list does not keep: nothing to seal it with.
        assert!(ahead(&pro.space, &kk, &keys, &pro.list, b"pangolin", false, &PRO, 320).is_none());
        assert!(ahead(&pro.space, &kk, &keys, &[], b"pangolin", false, &PRO, 320).is_none());
        // The driver marks its list and leaves: the join after it agrees with the space.
        pro.list[0].manual = true;
        for now in [330, 340] {
            let p = pro.join(&PRO, &FK, now);
            assert!(!p.space_changed && p.nets.is_none());
        }
        // A sibling whose clock runs ahead wrote the fact: the mark is stamped past it and still wins.
        let mut pro = Device::default();
        pro.list = vec![kept("pangolin", "a made-up passphrase", Some(1 << 50))];
        pro.join(&PRO, &FK, 100);
        let s = ahead(&pro.space, &kk, &keys, &pro.list, b"pangolin", false, &PRO, 300).unwrap();
        assert_eq!(s.get(&kinds::WIFI_NETWORK.id(&kk), &fact_id(&keys, b"pangolin")).unwrap().updated, (1 << 50) + 1);
    }

    #[test]
    fn a_forget_made_with_no_link_is_published_at_the_next_join_and_not_lost() {
        let (mut pro, mut akita) = (Device::default(), Device::default());
        pro.list = vec![kept("pangolin", "a made-up passphrase", Some(50)), kept("work", "another made-up one", Some(60))];
        pro.net = vec![kept("pangolin", "a made-up passphrase", Some(50))];
        pro.join(&PRO, &FK, 100);
        akita.take(&pro);
        akita.join(&AKITA, &FK, 200);
        // Offline, or the network is not the one joined: the driver lets it go at once from both lists, and nothing is sent. The space and the baseline go thru a restart as the vault keeps them.
        pro.list.retain(|k| k.name != b"pangolin");
        pro.net.clear();
        pro.space = Space::from_doc(&pro.space.to_doc(0).unwrap()).unwrap();
        pro.base = Baseline::from_doc(&pro.base.to_doc(0).unwrap()).unwrap();
        // The next join of the space, whenever a link is back: the tombstone is written then, and reaches the sibling.
        let p = pro.join(&PRO, &FK, 1 << 40);
        assert!(p.forgotten == 1 && p.space_changed && p.took == 0);
        akita.take(&pro);
        let p = akita.join(&AKITA, &FK, (1 << 40) + 1);
        assert!(p.let_go == 1 && akita.has("pangolin").is_none() && akita.has("work").is_some());
    }

    #[test]
    fn the_devices_copy_takes_the_newer_passphrase() {
        // The network was joined before anyone attested, and the person took it: both lists hold it with one passphrase.
        let (mut pro, mut akita) = (Device::default(), Device::default());
        pro.net = vec![Kept { manual: true, ..kept("pangolin", "a made-up passphrase", Some(50)) }];
        assert!(pro.join(&PRO, &FK, 100).took == 1);
        akita.take(&pro);
        akita.join(&AKITA, &FK, 110);
        // The router's passphrase changed and the person typed the new one on their other device, where it joined at 500.
        akita.list = vec![kept("pangolin", "b made-up passphrase", Some(500))];
        assert!(akita.join(&AKITA, &FK, 510).sent == 1);
        pro.take(&akita);
        // This device's join: the person's list takes it from the space, and the device's own entry takes it from theirs, keeping its own time joined and its own mark, so the device joins before the next attest.
        let p = pro.join(&PRO, &FK, 600);
        assert!(p.landed == 1 && p.gave == 1 && p.took == 0 && !p.space_changed);
        assert_eq!(pro.net, vec![Kept { manual: true, ..kept("pangolin", "b made-up passphrase", Some(50)) }]);
        // And again: nothing moves, and nothing is copied back.
        let p = pro.join(&PRO, &FK, 610);
        assert!(p.gave == 0 && p.took == 0 && p.nets.is_none() && p.device.is_none() && !p.space_changed);
        // A passphrase the person typed here that has not joined (no time) never reaches the device's entry.
        pro.list = vec![kept("pangolin", "c mistyped passphrase", None)];
        let p = pro.join(&PRO, &FK, 620);
        assert!(p.gave == 0 && p.device.is_none() && !p.space_changed);
        // It joined: the person's is the later, and the device's entry takes it.
        pro.list = vec![kept("pangolin", "c made-up passphrase", Some(700))];
        let p = pro.join(&PRO, &FK, 710);
        assert!(p.gave == 1 && p.sent == 1);
        assert_eq!(pro.net[0].pass, b"c made-up passphrase");
        // A device's entry whose join is under way (no time) is left as it is, and one the device joined later than the person's is the one that stands (`take`), never written over.
        pro.net = vec![kept("pangolin", "d made-up passphrase", None)];
        let p = pro.join(&PRO, &FK, 720);
        assert!(p.gave == 0 && p.took == 0 && p.device.is_none());
        pro.net[0].joined = Some(800);
        let p = pro.join(&PRO, &FK, 810);
        assert!(p.took == 1 && p.gave == 0 && p.device.is_none());
        assert_eq!(pro.has("pangolin").unwrap().pass, b"d made-up passphrase");
        // A network only the person keeps is never written into the device's list.
        pro.list.push(kept("work", "another made-up one", Some(900)));
        let p = pro.join(&PRO, &FK, 910);
        assert!(p.device.is_none() && pro.net.len() == 1);
    }

    #[test]
    fn a_forget_then_a_later_join_stays() {
        let (mut pro, mut akita) = (Device::default(), Device::default());
        pro.list = vec![kept("pangolin", "a made-up passphrase", Some(100))];
        pro.join(&PRO, &FK, 110);
        akita.take(&pro);
        akita.join(&AKITA, &FK, 120);
        // Forgotten on the first device at 300; the second, which has not heard, joins it by itself at 400 with the passphrase both agreed to.
        pro.list.clear();
        assert!(pro.join(&PRO, &FK, 300).forgotten == 1);
        akita.list[0].joined = Some(400);
        assert!(!akita.join(&AKITA, &FK, 410).space_changed, "a join of a network the space holds alike is not published");
        // The forget arrives: the join is the later, so the network stays and its fact is live again, stamped when it joined.
        akita.take(&pro);
        let p = akita.join(&AKITA, &FK, 420);
        assert!(p.let_go == 0 && p.sent == 1 && p.nets.is_none());
        assert_eq!(akita.has("pangolin"), Some(&kept("pangolin", "a made-up passphrase", Some(400))));
        let (keys, kk) = (Keys::new(&FK, &HP), kind_key(&FK));
        let e = akita.space.get(&kinds::WIFI_NETWORK.id(&kk), &fact_id(&keys, b"pangolin")).unwrap();
        assert!(!e.gone && e.updated == 400);
        // And is the first device's again.
        pro.take(&akita);
        assert!(pro.join(&PRO, &FK, 430).landed == 1);
        assert!(pro.has("pangolin").is_some());
        for (d, me) in [(&mut pro, &PRO), (&mut akita, &AKITA)] {
            let p = d.join(me, &FK, 440);
            assert!(p.nets.is_none() && !p.space_changed);
        }
    }

    #[test]
    fn a_join_then_a_later_forget_goes() {
        let (mut pro, mut akita, mut third) = (Device::default(), Device::default(), Device::default());
        pro.list = vec![kept("pangolin", "a made-up passphrase", Some(100))];
        pro.join(&PRO, &FK, 110);
        for d in [&mut akita, &mut third] {
            d.take(&pro);
            d.join(&AKITA, &FK, 120);
        }
        // The second joins it at 200 and the third at 250; the first forgets it at 300, later than both.
        akita.list[0].joined = Some(200);
        third.list[0].joined = Some(250);
        pro.list.clear();
        assert!(pro.join(&PRO, &FK, 300).forgotten == 1);
        for (d, me) in [(&mut akita, &AKITA), (&mut third, &THIRD)] {
            d.take(&pro);
            let p = d.join(me, &FK, 310);
            assert!(p.let_go == 1 && !p.space_changed && d.list.is_empty());
        }
        // The tombstone carries the forget's time.
        let (keys, kk) = (Keys::new(&FK, &HP), kind_key(&FK));
        let e = pro.space.get(&kinds::WIFI_NETWORK.id(&kk), &fact_id(&keys, b"pangolin")).unwrap();
        assert!(e.gone && e.updated == 300);
        // A device that never joined its copy to the space, with the network in its list from before the forget: let go there too.
        let mut fresh = Device::default();
        fresh.list = vec![kept("pangolin", "a made-up passphrase", Some(150))];
        fresh.take(&pro);
        let p = fresh.join(&THIRD, &FK, 320);
        assert!(p.let_go == 1 && !p.space_changed && fresh.list.is_empty());
    }

    #[test]
    fn the_same_passphrase_joined_again_after_a_forget_stays() {
        // The edge of before 2026-12-11: both devices had agreed on the network, one forgot it, and the other typed the same passphrase again and joined after that, before it heard of the forget. Its list held the value it had agreed to, so the forget was taken and the join lost.
        let (mut pro, mut akita) = (Device::default(), Device::default());
        pro.list = vec![kept("pangolin", "a made-up passphrase", Some(100))];
        pro.join(&PRO, &FK, 110);
        akita.take(&pro);
        akita.join(&AKITA, &FK, 120);
        akita.list.clear();
        assert!(akita.join(&AKITA, &FK, 300).forgotten == 1);
        pro.list = vec![kept("pangolin", "a made-up passphrase", Some(400))];
        pro.take(&akita);
        let p = pro.join(&PRO, &FK, 410);
        assert!(p.let_go == 0 && p.sent == 1);
        assert!(pro.has("pangolin").is_some());
        akita.take(&pro);
        assert!(akita.join(&AKITA, &FK, 420).landed == 1);
        // The same on the device that forgot it: typed again there with the same passphrase and joined.
        akita.list.clear();
        assert!(akita.join(&AKITA, &FK, 500).forgotten == 1);
        akita.list = vec![kept("pangolin", "a made-up passphrase", Some(600))];
        assert!(akita.join(&AKITA, &FK, 610).sent == 1);
        pro.take(&akita);
        let p = pro.join(&PRO, &FK, 620);
        assert!(p.nets.is_none() && pro.has("pangolin").is_some(), "the first device held it all along, joined before the forget, and the later join keeps it there");
    }

    #[test]
    fn two_passphrases_joined_apart_the_later_join_stands() {
        // Neither device has heard the other: each typed its own passphrase for the network and joined.
        let (mut pro, mut akita) = (Device::default(), Device::default());
        pro.list = vec![kept("pangolin", "a made-up passphrase", Some(100))];
        pro.join(&PRO, &FK, 110);
        akita.list = vec![kept("pangolin", "b made-up passphrase", Some(200))];
        akita.join(&AKITA, &FK, 210);
        // Whichever copy arrives first, both end with the one that joined later.
        pro.take(&akita);
        let p = pro.join(&PRO, &FK, 300);
        assert!(p.landed == 1 && !p.space_changed);
        akita.take(&pro);
        let p = akita.join(&AKITA, &FK, 310);
        assert!(p.nets.is_none() && !p.space_changed);
        assert_eq!(pro.has("pangolin").unwrap().pass, b"b made-up passphrase");
        assert_eq!(akita.has("pangolin").unwrap().pass, b"b made-up passphrase");
        // A sibling disconnects at 400; a device that joined the network by itself at 500, before it heard, keeps it joined by itself, and the mark goes from the sibling too.
        akita.list[0].manual = true;
        assert!(akita.join(&AKITA, &FK, 400).sent == 1);
        pro.list[0].joined = Some(500);
        pro.take(&akita);
        let p = pro.join(&PRO, &FK, 510);
        assert!(p.sent == 1 && p.nets.is_none() && !pro.list[0].manual);
        akita.take(&pro);
        assert!(akita.join(&AKITA, &FK, 520).landed == 1 && !akita.list[0].manual);
        // A disconnect later than every join stays on both.
        akita.list[0].manual = true;
        assert!(akita.join(&AKITA, &FK, 600).sent == 1);
        pro.take(&akita);
        assert!(pro.join(&PRO, &FK, 610).landed == 1 && pro.list[0].manual);
    }

    #[test]
    fn a_change_made_here_wins_over_a_fact_stamped_ahead() {
        // A sibling whose clock runs far ahead joined the network: its fact is stamped in this device's future, and is counted.
        let (mut pro, mut akita) = (Device::default(), Device::default());
        akita.list = vec![kept("pangolin", "a made-up passphrase", Some(1 << 50))];
        akita.join(&AKITA, &FK, (1 << 50) + 1);
        pro.take(&akita);
        let p = pro.join(&PRO, &FK, 100);
        assert!(p.landed == 1 && p.future == 1);
        // The person changes its passphrase on this device and joins at 200, with that fact in front of them: stamped past it, it stands on both.
        pro.list = vec![kept("pangolin", "b made-up passphrase", Some(200))];
        let p = pro.join(&PRO, &FK, 210);
        assert!(p.sent == 1 && p.nets.is_none());
        let (keys, kk) = (Keys::new(&FK, &HP), kind_key(&FK));
        assert_eq!(pro.space.get(&kinds::WIFI_NETWORK.id(&kk), &fact_id(&keys, b"pangolin")).unwrap().updated, (1 << 50) + 1);
        akita.take(&pro);
        assert!(akita.join(&AKITA, &FK, (1 << 50) + 5).landed == 1);
        assert_eq!(akita.has("pangolin").unwrap().pass, b"b made-up passphrase");
        // A forget here is stamped past it too, and stands.
        pro.list.clear();
        assert!(pro.join(&PRO, &FK, 300).forgotten == 1);
        akita.take(&pro);
        assert!(akita.join(&AKITA, &FK, (1 << 50) + 6).let_go == 1);
        // What a stamp from the future costs, as built: the network joined again here at 400 is earlier than that tombstone by the stamps, and is let go at the next join of the space.
        pro.list = vec![kept("pangolin", "b made-up passphrase", Some(400))];
        let p = pro.join(&PRO, &FK, 410);
        assert!(p.let_go == 1 && p.future == 1 && pro.list.is_empty());
    }

    #[test]
    fn a_temporary_join_leaves_the_lists_and_the_space_untouched() {
        // The device as it stands: one network of the person's, one of the device's own, both in the space; a sibling in step.
        let (mut pro, mut akita) = (Device::default(), Device::default());
        pro.list = vec![kept("home", "a made-up passphrase", Some(50))];
        pro.net = vec![kept("lobby", "", Some(60))];
        pro.join(&PRO, &FK, 100);
        akita.take(&pro);
        akita.join(&AKITA, &FK, 110);
        let doc = |nets: &[Kept]| network::build_list(nets, 0).unwrap();
        let before = (doc(&pro.list), doc(&pro.net), pro.space.to_doc(0).unwrap(), akita.space.to_doc(0).unwrap(), doc(&akita.list));
        // A temporary join (the driver's JOIN ONCE): the network and its passphrase are in the driver's memory alone, which this models as a value no list is given. The driver writes neither list at the hand-in, at the join, at the disconnect.
        let ram = kept("pangolin", "a made-up passphrase", Some(200));
        // The identity service is rung as at any join, and joins the lists to the space: before the association, during it and after it, here and on the sibling.
        for now in [210, 220, 230] {
            let p = pro.join(&PRO, &FK, now);
            assert!(p.nets.is_none() && p.device.is_none() && !p.space_changed && p.took == 0 && p.gave == 0 && p.sent == 0);
            akita.take(&pro);
            let p = akita.join(&AKITA, &FK, now + 1);
            assert!(p.nets.is_none() && !p.space_changed && p.landed == 0);
        }
        // All three stores on this device, and the sibling's two, are byte for byte what they were, and none of them holds the network's name.
        let after = (doc(&pro.list), doc(&pro.net), pro.space.to_doc(0).unwrap(), akita.space.to_doc(0).unwrap(), doc(&akita.list));
        assert!(before == after);
        for d in [&after.0, &after.1, &after.2, &after.3, &after.4] {
            assert!(!holds(d, &ram.name));
        }
        let (keys, kk) = (Keys::new(&FK, &HP), kind_key(&FK));
        assert!(pro.space.get(&kinds::WIFI_NETWORK.id(&kk), &fact_id(&keys, &ram.name)).is_none());
        // The same network joined to remember, for contrast: it is in the person's list with its time, and the next join seals it.
        pro.list.push(ram.clone());
        assert!(pro.join(&PRO, &FK, 300).sent == 1);
    }

    #[test]
    fn the_link_drops_on_the_first_acknowledgement() {
        // Three fleet devices heard: the first acknowledgement ends the hold, with the other two frames still out and fgtw.org never asked.
        let mut h = Hold::default();
        assert!(!h.over() && !h.org_due(false));
        h.pushed(3);
        assert!(!h.over() && !h.org_due(false), "frames out, none sent again yet: fgtw.org is not asked");
        h.sent(true);
        assert!(h.over() && h.fleet_owed() && !h.org_due(true));
        // No fleet device acknowledges its first send: fgtw.org is asked, and its taking the space ends the hold.
        let mut h = Hold::default();
        h.pushed(2);
        assert!(h.org_due(true));
        h.org(true);
        assert!(h.over() && h.fleet_owed() && !h.org_due(true));
        // fgtw.org did not take it: the hold goes on for the fleet's frames, and an acknowledgement after that ends it.
        let mut h = Hold::default();
        h.pushed(2);
        h.org(false);
        assert!(!h.over() && !h.org_due(true));
        h.sent(false);
        assert!(!h.over());
        h.sent(true);
        assert!(h.over() && h.fleet_owed() && h.frames() == (2, 2, 1));
        // Nobody holds it: every frame given up on and fgtw.org not reached. The hold ends then, the transport's give-up the longest wait.
        let mut h = Hold::default();
        h.pushed(2);
        h.sent(false);
        h.sent(false);
        assert!(!h.over() && h.org_due(false), "every frame given up on before any was sent again: fgtw.org is asked");
        h.org(false);
        assert!(h.over() && h.fleet_owed() && h.org_took() == Some(false));
        // No fleet device heard: fgtw.org at once, and its answer either way ends the hold.
        for took in [true, false] {
            let mut h = Hold::default();
            h.pushed(0);
            assert!(h.org_due(false) && !h.over());
            h.org(took);
            assert!(h.over() && !h.fleet_owed() && h.org_took() == Some(took));
        }
    }

    #[test]
    fn as_many_as_the_person_keeps() {
        // No count is fixed here; the one ceiling is the space's slot at fgtw.org (1 MiB sealed), so how much of it a network takes is measured.
        let mut pro = Device::default();
        let empty = pro.space.to_doc(0).unwrap().len();
        for k in 0..300u32 {
            // A name and a passphrase of the middle of their ranges: 16 octets, 32 characters.
            pro.list.push(kept(&alloc::format!("network {k:08}"), &alloc::format!("a made-up passphrase {k:011}"), Some(k as i64)));
        }
        assert!(pro.join(&PRO, &FK, 1 << 50).sent == 300);
        let each = (pro.space.to_doc(0).unwrap().len() - empty) / 300;
        assert!((320..=384).contains(&each), "a network of the middle size takes {each} bytes of the space's document");
        let mut akita = Device::default();
        akita.take(&pro);
        assert!(akita.join(&AKITA, &FK, 1 << 51).landed == 300);
        // They land in the space's order (the ids', a hash's), so the lists are compared by name.
        let by_name = |d: &Device| {
            let mut v: Vec<(Vec<u8>, Vec<u8>)> = d.list.iter().map(|k| (k.name.clone(), k.pass.clone())).collect();
            v.sort();
            v
        };
        assert_eq!(by_name(&pro), by_name(&akita));
        // The longest a name and a passphrase can be.
        let mut one = Device::default();
        one.list = vec![kept(&"n".repeat(32), &"p".repeat(63), Some(1))];
        one.join(&PRO, &FK, 1 << 50);
        let most = one.space.to_doc(0).unwrap().len() - empty;
        assert!((384..=448).contains(&most), "the largest network takes {most} bytes");
    }
}
