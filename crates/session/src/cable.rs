//! The `cable` verb's answer ([`crate::verbs::CABLE`]): one complete VSF document, section `cable_reply`, the device's reply to the cable command the request carried.
//! The reply is the bytes the cable would have carried back, unread by anything on the way.
//! A command the device answers with no reply at all (a reload's or a reboot's act) has a document with no reply in it, which is not a failure of the verb.

use alloc::vec::Vec;
use vsf::schema::{SectionBuilder, SectionSchema, TypeConstraint};
use vsf::{VsfBuilder, VsfType};

/// The document's one section.
pub const SECTION: &str = "cable_reply";

const REPLY: &str = "reply";

fn schema() -> SectionSchema {
    SectionSchema::new(SECTION).field(REPLY, TypeConstraint::Wrapped(b'b'))
}

/// The document. `reply` is None for a command the device gave no reply to. `time` is its creation time in Eagle oscillations, None before the device has read its clock.
pub fn document(reply: Option<&[u8]>, time: Option<i64>) -> Result<Vec<u8>, alloc::string::String> {
    use alloc::string::ToString;
    let mut b = schema().build();
    if let Some(r) = reply {
        b = b.set(REPLY, VsfType::v(b'b', r.to_vec())).map_err(|e| e.to_string())?;
    }
    let section = b.encode().map_err(|e| e.to_string())?;
    let mut doc = VsfBuilder::new();
    if let Some(t) = time {
        doc = doc.creation_time_oscillations(t);
    }
    doc.provenance_only().add_unboxed(SECTION, section).build()
}

/// A reply document verified by its provenance hash and read: the reply, None when the device gave none.
pub fn read(doc: &[u8]) -> Result<Option<Vec<u8>>, alloc::string::String> {
    use alloc::string::ToString;
    let (h, _) = vsf::verification::read_verified(doc, None)?;
    let f = h.fields.first().ok_or("a document with no section")?;
    if f.name != SECTION {
        return Err(alloc::format!("a `{}` document, not a cable command's reply", f.name));
    }
    // WHY checked: the range is the document's own, from the wire; a sum that wraps would pass the bound check. PROOF it is needed: the slice below indexes the document by it.
    let end = f.offset_bytes.checked_add(f.size_bytes).filter(|&e| e <= doc.len()).ok_or("a section outside the document")?;
    let s = SectionBuilder::parse(schema(), &doc[f.offset_bytes..end]).map_err(|e| e.to_string())?;
    match s.get_fields(REPLY).first().map(|e| e.values.first()) {
        None => Ok(None),
        Some(Some(VsfType::v(b'b', r))) => Ok(Some(r.clone())),
        Some(_) => Err("a reply that is not raw bytes".into()),
    }
}
