//! Where a service answers (docs/SERVICES.md): a key's signed address set for a label, kept in the vault, handed to the process that asks, and read again from the phonebook when every address of it failed.
//! The record, its set and every check are the fgtw crate's (`fgtw::phonebook`, `fgtw::client::pb_service_read`); this file keeps the copy and decides which copy stands.
//! No timer: a set is read from the network when none is kept, or when its asker says every address of it failed.

use crate::Client;
use alloc::vec::Vec;
use fgtw::client::{FgtwTransport, PbError, ServiceSet};
use fgtw::phonebook::{EggPolicy, SERVICE_EGGS};
use fgtw::pq::KeyBundle;

/// The op: `[49][flags][service key 32][label 32][of u64 LE][bundle length u16 LE][the bundle][a first copy]`.
/// Flags: bit 0 every address of the set handed before failed, so the phonebook is read again; bit 1 `of` is stated; bit 2 the service key's bundle follows (`KeyBundle::to_bytes`).
/// The first copy is the phonebook's answer as a release or a capsule ships it (`kistcat service put --out`), or nothing.
/// The answer: `[status][published i64 LE][the set, fgtw::phonebook::service_set_blob]` for 0 and 1, the status alone for the rest.
pub const OP: u8 = 49;
/// The fixed part of the ask.
const HEAD: usize = 76;

/// The set kept here, which is also the newest known.
pub const KEPT: u8 = 0;
/// A newer set than the one kept before this ask, now kept.
pub const NEWER: u8 = 1;
/// No set is kept and the phonebook was not reached.
pub const UNREACHED: u8 = 2;
/// No set is kept and the phonebook holds none.
pub const NONE: u8 = 3;
/// The key is not the ferros key and the ask brought no bundle for it, so its three eggs cannot be checked.
pub const NO_BUNDLE: u8 = 4;
/// The ask does not read.
pub const BAD_ASK: u8 = 5;

pub struct Ask<'a> {
    pub anew: bool,
    pub service: [u8; 32],
    pub label: [u8; 32],
    pub of: Option<u64>,
    /// The bundle the eggs are checked against: the ask's own, or the ferros key's pinned one.
    pub bundle: KeyBundle,
    pub first: &'a [u8],
}

/// An ask read: another process's bytes.
pub fn parse(req: &[u8]) -> Result<Ask<'_>, u8> {
    // WHY/PROOF: `req` is another process's message, sliced below at fixed offsets; shorter than the fixed part, those slices would panic this service.
    if req.len() < HEAD {
        return Err(BAD_ASK);
    }
    let flags = req[1];
    let mut service = [0u8; 32];
    service.copy_from_slice(&req[2..34]);
    let mut label = [0u8; 32];
    label.copy_from_slice(&req[34..66]);
    let of = (flags & 2 != 0).then(|| u64::from_le_bytes(req[66..74].try_into().unwrap()));
    let n = u16::from_le_bytes([req[74], req[75]]) as usize;
    // WHY/PROOF: the length is the caller's; past the message's end the slice below would panic.
    if HEAD + n > req.len() {
        return Err(BAD_ASK);
    }
    let bundle = if flags & 4 != 0 {
        // The bundle is the asker's word for the key it names: its Ed25519 half must be that key, and it must hold a key of each family, since a set carries three eggs.
        match KeyBundle::from_bytes(&req[HEAD..HEAD + n]) {
            Ok(b) if b.ed25519() == service && fgtw::fleet::scheme::covers_family(b.mask(), SERVICE_EGGS) => b,
            _ => return Err(BAD_ASK),
        }
    } else if service == ferros_kist::native::FERROS_KEY {
        ferros_kist::native::ferros_bundle()
    } else {
        return Err(NO_BUNDLE);
    };
    Ok(Ask { anew: flags & 1 != 0, service, label, of, bundle, first: &req[HEAD + n..] })
}

/// A copy of the phonebook's answer checked for this ask: the set its key signed with all three eggs, or nothing.
fn read(doc: &[u8], ask: &Ask<'_>) -> Result<ServiceSet, PbError> {
    let policy = EggPolicy { for_signer: &|who| (who == &ask.service).then(|| (ask.bundle.clone(), SERVICE_EGGS)) };
    fgtw::client::pb_service_read(doc, &ask.service, &ask.label, ask.of, &policy)
}

/// Whether a set published at `got` replaces the one held: only a later one does, so a copy from an old release or an old answer never moves a device back.
pub fn later(held: Option<i64>, got: i64) -> bool {
    held.is_none_or(|h| got > h)
}

fn answer(status: u8, set: &ServiceSet) -> Vec<u8> {
    let blob = fgtw::phonebook::service_set_blob(&set.addrs, set.published);
    let mut r = Vec::with_capacity(9 + blob.len());
    r.push(status);
    r.extend_from_slice(&set.published.to_le_bytes());
    r.extend_from_slice(&blob);
    r
}

impl Client {
    /// A value kept by its address, whole, piece by piece; None when absent.
    fn store_get_addr_whole(&self, addr: &[u8; 32]) -> Option<Vec<u8>> {
        let c = ferros_sys::cap(self.log.grants, crate::S_STORE);
        let mut piece = alloc::vec![0u8; crate::STORE_PIECE];
        let total = ferros_sys::store_get_addr_at(c, addr, 0, &mut piece)?;
        let mut v = Vec::with_capacity(total);
        let mut at = 0;
        while at < total {
            // WHY the min: the last piece is shorter than a transfer, and only what the value holds is read into the copy.
            let n = (total - at).min(crate::STORE_PIECE);
            if at > 0 {
                ferros_sys::store_get_addr_at(c, addr, at, &mut piece[..n])?;
            }
            v.extend_from_slice(&piece[..n]);
            at += n;
        }
        Some(v)
    }

    fn service_say(&mut self, ask: &Ask<'_>, what: &[u8]) {
        self.log.put(b"fgtw: service ");
        self.log.fp(&ask.service);
        self.log.put(b" label ");
        self.log.fp(&ask.label);
        self.log.put(b": ");
        self.log.put(what);
        self.log.line();
    }

    /// Op 49 answered: the newest verified set among the one kept, the asker's first copy and, when none is kept or the asker's addresses all failed, the phonebook's; a newer one kept before the answer goes out.
    pub fn service_ask(&mut self, req: &[u8]) -> Vec<u8> {
        let ask = match parse(req) {
            Ok(a) => a,
            Err(why) => return alloc::vec![why],
        };
        let addr = fgtw::phonebook::key_service(&ask.service, &ask.label, ask.of);
        let mut best: Option<(ServiceSet, Option<Vec<u8>>)> = None;
        if let Some(doc) = self.store_get_addr_whole(&addr) {
            match read(&doc, &ask) {
                Ok(set) => best = Some((set, None)),
                Err(_) => self.service_say(&ask, b"the kept copy does not check, so it is not used"),
            }
        }
        if !ask.first.is_empty() {
            match read(ask.first, &ask) {
                Ok(set) if later(best.as_ref().map(|b| b.0.published), set.published) => best = Some((set, Some(ask.first.to_vec()))),
                Ok(_) => {}
                Err(_) => self.service_say(&ask, b"the asker's first copy does not check, so it is not used"),
            }
        }
        let mut none = NONE;
        if best.is_none() || ask.anew {
            let got = fgtw::client::pb_service_doc(&ask.service, &ask.label, ask.of).and_then(|doc| self.seed().post(doc));
            match got.map_err(PbError::Network).and_then(|a| fgtw::client::pb_answer(a.status, a.body)).and_then(|doc| read(&doc, &ask).map(|set| (set, doc))) {
                Ok((set, doc)) if later(best.as_ref().map(|b| b.0.published), set.published) => {
                    self.service_say(&ask, b"a set read from fgtw.org");
                    best = Some((set, Some(doc)));
                }
                Ok(_) => self.service_say(&ask, b"fgtw.org holds no later set than the one held"),
                Err(PbError::NotFound) => self.service_say(&ask, b"fgtw.org holds no set"),
                Err(PbError::Network(_)) => {
                    none = UNREACHED;
                    self.service_say(&ask, b"fgtw.org was not reached");
                }
                Err(_) => self.service_say(&ask, b"fgtw.org's answer does not check, so it is not used"),
            }
        }
        match best {
            Some((set, Some(doc))) => {
                // Kept before the answer goes out: the asker acts on a set this device would hand again after a restart.
                if !ferros_sys::store_set_addr(ferros_sys::cap(self.log.grants, crate::S_STORE), &addr, &doc) {
                    self.service_say(&ask, b"the vault did not take the set; handed on, not kept");
                }
                answer(NEWER, &set)
            }
            Some((set, None)) => answer(KEPT, &set),
            None => alloc::vec![none],
        }
    }
}
