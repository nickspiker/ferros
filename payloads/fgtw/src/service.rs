//! Where a service answers (docs/SERVICES.md): a key's signed address set for a label, kept in the vault, handed to the process that asks, and read again from the phonebook when every address of it failed.
//! The record, its set, every check, the kept document and the rule for which copy stands are the fgtw crate's (`fgtw::service`, the same code Photon runs elsewhere); this file is the vault under it (`Hold`) and the op that asks.
//! No timer: a set is read from the network when none is kept, or when its asker says every address of it failed.

use crate::Client;
use alloc::vec::Vec;
use core::cell::Cell;
use fgtw::client::PbError;
use fgtw::phonebook::{EggPolicy, Key, SERVICE_EGGS};
use fgtw::pq::KeyBundle;
use fgtw::service::{KeptService, ServiceHold, Wanted};

/// The op: `[49][flags][service key 32][label 32][of u64 LE][bundle length u16 LE][the bundle][the rest]`.
/// Flags: bit 0 every address of the set handed before failed, so the phonebook is read again; bit 1 `of` is stated; bit 2 the service key's bundle follows (`KeyBundle::to_bytes`); bit 3 the rest is `[published i64 LE][which u8]`, the address that answered, by its place in the set as written, of the set published then.
/// Without bit 3 the rest is a first copy, the phonebook's answer as a release or a capsule ships it (`kistcat service put --out`), or nothing.
/// The answer: `[status][published i64 LE][which address answered last, its place in the set as written, G#FF for none][the set as written, fgtw::phonebook::service_set_blob]` for 0 and 1, the status alone for the rest. The asker tries the one that answered last first, then the rest as written.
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
    /// The address that answered: the set's time and the address's place in it.
    pub answered: Option<(i64, usize)>,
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
    let rest = &req[HEAD + n..];
    if flags & 8 != 0 {
        // WHY/PROOF: the caller's bytes again, sliced at fixed offsets.
        if rest.len() != 9 {
            return Err(BAD_ASK);
        }
        return Ok(Ask { anew: flags & 1 != 0, service, label, of, bundle, answered: Some((i64::from_le_bytes(rest[..8].try_into().unwrap()), rest[8] as usize)), first: &[] });
    }
    Ok(Ask { anew: flags & 1 != 0, service, label, of, bundle, answered: None, first: rest })
}

/// The vault under `fgtw::service`: a service's kept document under its own phonebook address, in this service's scope of the device vault.
struct Hold {
    cap: u64,
    /// A write the vault did not take, said by the caller after (this trait's `keep` answers nothing).
    refused: Cell<bool>,
}

impl ServiceHold for Hold {
    fn kept(&self, key: &Key) -> Option<Vec<u8>> {
        let mut piece = alloc::vec![0u8; crate::STORE_PIECE];
        let total = ferros_sys::store_get_addr_at(self.cap, key, 0, &mut piece)?;
        let mut v = Vec::with_capacity(total);
        let mut at = 0;
        while at < total {
            // WHY the min: the last piece is shorter than a transfer, and only what the value holds is read into the copy.
            let n = (total - at).min(crate::STORE_PIECE);
            if at > 0 {
                ferros_sys::store_get_addr_at(self.cap, key, at, &mut piece[..n])?;
            }
            v.extend_from_slice(&piece[..n]);
            at += n;
        }
        Some(v)
    }
    /// The vault's answer comes once the value is written, so the record is kept before this returns.
    fn keep(&self, key: &Key, doc: Vec<u8>) {
        if !ferros_sys::store_set_addr(self.cap, key, &doc) {
            self.refused.set(true);
        }
    }
}

fn answer(status: u8, k: &KeptService) -> Vec<u8> {
    let set = k.parts().2;
    // The place of the address that answered last in the set as written: the kept set verified, so it reads.
    let which = k.answered().and_then(|a| fgtw::phonebook::service_set_entries(set).and_then(|e| e.iter().position(|x| x == a))).map_or(0xFF, |n| n as u8);
    let mut r = Vec::with_capacity(10 + set.len());
    r.push(status);
    r.extend_from_slice(&k.published().to_le_bytes());
    r.push(which);
    r.extend_from_slice(set);
    r
}

impl Client {
    fn service_say(&mut self, ask: &Ask<'_>, what: &[u8]) {
        self.log.put(b"fgtw: service ");
        self.log.fp(&ask.service);
        self.log.put(b" label ");
        self.log.fp(&ask.label);
        self.log.put(b": ");
        self.log.put(what);
        self.log.line();
    }

    /// Op 49 answered from `fgtw::service`: the kept record with no network when there is one; a first copy the asker ships offered to it; fgtw.org read when none is kept or the asker's addresses all failed; the address that answered noted.
    pub fn service_ask(&mut self, req: &[u8]) -> Vec<u8> {
        let ask = match parse(req) {
            Ok(a) => a,
            Err(why) => return alloc::vec![why],
        };
        let hold = Hold { cap: ferros_sys::cap(self.log.grants, crate::S_STORE), refused: Cell::new(false) };
        let policy = EggPolicy { for_signer: &|who| (who == &ask.service).then(|| (ask.bundle.clone(), SERVICE_EGGS)) };
        let want = Wanted { service: &ask.service, label: &ask.label, of: ask.of, policy: &policy };
        let before = fgtw::service::kept(&hold, &want);
        let mut said: Vec<&'static [u8]> = Vec::new();
        if !ask.first.is_empty() {
            match fgtw::client::pb_service_parts(ask.first) {
                Some((rec, eggs, set)) => {
                    if fgtw::service::offer(&hold, &want, &rec, &eggs, &set) {
                        said.push(b"the asker's first copy kept");
                    }
                }
                None => said.push(b"the asker's first copy does not read, so it is not used"),
            }
        }
        if let (Some((published, which)), Some(k)) = (ask.answered, &before) {
            // The place is in the set the asker was handed: only while that set is still the one kept, and only a place the set has.
            let at = (k.published() == published).then(|| fgtw::phonebook::service_set_entries(k.parts().2)).flatten().and_then(|e| e.into_iter().nth(which));
            if let Some(addr) = at {
                fgtw::service::answered(&hold, &want, &addr);
            }
        }
        let mut none = NONE;
        if ask.anew || (before.is_none() && fgtw::service::kept(&hold, &want).is_none()) {
            match fgtw::service::reread(&hold, &self.seed(), &want) {
                Ok(true) => said.push(b"a set read from fgtw.org and kept"),
                Ok(false) => said.push(b"fgtw.org holds no later set than the one kept"),
                Err(PbError::NotFound) => said.push(b"fgtw.org holds no set"),
                Err(PbError::Network(_)) => {
                    none = UNREACHED;
                    said.push(b"fgtw.org was not reached");
                }
                Err(_) => said.push(b"fgtw.org's answer does not check, so it is not used"),
            }
        }
        if hold.refused.get() {
            said.push(b"the vault did not take the record");
        }
        let now = fgtw::service::kept(&hold, &want);
        for line in said {
            self.service_say(&ask, line);
        }
        match now {
            Some(k) => answer(if before.as_ref().map(|b| b.published()) == Some(k.published()) { KEPT } else { NEWER }, &k),
            None => alloc::vec![none],
        }
    }
}
