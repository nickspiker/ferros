//! Where a service answers: the ask to the identity service (payloads/fgtw service.rs, op 49; docs/SERVICES.md) and its answer read.

use ferros_rt::sys::{self, ERR, nr, off};
use fgtw::phonebook::ServiceAddr;

/// The identity service's op and its answers (payloads/fgtw service.rs).
const OP: u8 = 49;
pub const KEPT: u8 = 0;
pub const NEWER: u8 = 1;

/// What the identity service said: its status, and for a set its time and its addresses in the signer's order.
pub struct Answer {
    pub status: u8,
    pub published: i64,
    pub addrs: Vec<ServiceAddr>,
    /// The set as its signer wrote it, for naming the address that answered (`answered`).
    pub written: Vec<ServiceAddr>,
}

/// The status in words, for the console.
pub fn status_text(s: u8) -> &'static str {
    match s {
        0 => "the set kept",
        1 => "a newer set, now kept",
        2 => "no set is kept and fgtw.org was not reached",
        3 => "no set is kept and fgtw.org holds none",
        4 => "no bundle for that key",
        5 => "the ask does not read",
        _ => "an answer this build does not know",
    }
}

/// Ask the identity service at grant `slot` where `service`'s `label` answers: `bundle` the key's bundle when it is not the ferros key, `first` a copy shipped with the asker, `anew` once every address handed before has failed.
pub fn ask(slot: u64, service: &[u8; 32], label: &[u8; 32], of: Option<u64>, bundle: Option<&[u8]>, first: &[u8], anew: bool) -> Result<Answer, String> {
    call(slot, service, label, of, bundle, first, anew as u8)
}

/// One call of the op: `flags` its bit 0 (read again) or bit 3 (the rest names the address that answered), the others set here.
fn call(slot: u64, service: &[u8; 32], label: &[u8; 32], of: Option<u64>, bundle: Option<&[u8]>, first: &[u8], flags: u8) -> Result<Answer, String> {
    let bundle_bytes = bundle.unwrap_or(&[]);
    let mut req = Vec::with_capacity(76 + bundle_bytes.len() + first.len());
    req.push(OP);
    req.push(flags | (of.is_some() as u8) << 1 | (bundle.is_some() as u8) << 2);
    req.extend_from_slice(service);
    req.extend_from_slice(label);
    req.extend_from_slice(&of.unwrap_or(0).to_le_bytes());
    req.extend_from_slice(&(bundle_bytes.len() as u16).to_le_bytes());
    req.extend_from_slice(bundle_bytes);
    req.extend_from_slice(first);
    // A set is at most 8 KiB (fgtw's SERVICE_SET_BLOB_MAX), after the status and the time.
    let mut reply = vec![0u8; 10 + fgtw::phonebook::SERVICE_SET_BLOB_MAX];
    let n = sys::svc(nr::CALL, ferros_rt::cap(slot), off(req.as_ptr()), req.len() as u64, off(reply.as_mut_ptr()), reply.len() as u64);
    // WHY the checks: the answer is another process's bytes, and its fixed parts are sliced below.
    if n == ERR || n == 0 || n as usize > reply.len() {
        return Err("the identity service did not answer".into());
    }
    let n = n as usize;
    let status = reply[0];
    if status > NEWER {
        return Ok(Answer { status, published: 0, addrs: Vec::new(), written: Vec::new() });
    }
    // WHY the check: the fixed part of a set's answer, sliced below.
    if n < 10 {
        return Err("the identity service's answer is cut short".into());
    }
    let published = i64::from_le_bytes(reply[1..9].try_into().unwrap());
    let mut addrs = fgtw::phonebook::service_set_entries(&reply[10..n]).ok_or("the set handed over does not read")?;
    let written = addrs.clone();
    // The address that answered last is tried first, then the rest as written (the signer's order).
    // WHY the check: the place is another process's byte; past the set it names nothing (G#FF is "none").
    let last = reply[9] as usize;
    if last < addrs.len() {
        let a = addrs.remove(last);
        addrs.insert(0, a);
    }
    Ok(Answer { status, published, addrs, written })
}

/// Tell the identity service which address of the set it handed answered, so the next tries start there: `addr`'s place in the set as written.
pub fn answered(slot: u64, service: &[u8; 32], label: &[u8; 32], of: Option<u64>, bundle: Option<&[u8]>, a: &Answer, addr: &ServiceAddr) {
    let Some(which) = a.written.iter().position(|w| w == addr) else { return };
    let mut rest = a.published.to_le_bytes().to_vec();
    rest.push(which as u8);
    let _ = call(slot, service, label, of, bundle, &rest, 8);
}
