//! The `facts` verb's answer: one complete VSF document, section `device_facts`, what a person asks first of a device they cannot see.
//! Every field is a typed value, none is text: the running kernel's commit, the board, the slot it booted, the program set it runs, how long it has been up, whether a person is attested on it, its processes and the vault's keys, the battery, and which network families have a route.
//! A field the device does not know is left out, never guessed.
//! It holds nothing of the person: no handle, no key, no place, no network's name.

use alloc::vec::Vec;
use vsf::schema::{SectionBuilder, SectionSchema, TypeConstraint};
use vsf::{VsfBuilder, VsfType};

/// The document's one section.
pub const SECTION: &str = "device_facts";

const KERNEL: &str = "kernel";
const BOARD: &str = "board";
const SLOT: &str = "slot";
const PROGRAMS: &str = "programs";
const UP: &str = "up_microseconds";
const PRESENT: &str = "person_present";
const PROCESSES: &str = "processes";
const VAULT_KEYS: &str = "vault_keys";
const BATTERY: &str = "battery_percent";
const USB: &str = "usb_link";
const ROUTE4: &str = "route_ipv4";
const ROUTE6: &str = "route_ipv6";

fn schema() -> SectionSchema {
    SectionSchema::new(SECTION)
        .field(KERNEL, TypeConstraint::ShaHash)
        .field(BOARD, TypeConstraint::AnyUnsigned)
        .field(SLOT, TypeConstraint::AnyUnsigned)
        .field(PROGRAMS, TypeConstraint::Blake3Rolling)
        .field(UP, TypeConstraint::AnyUnsigned)
        .field(PRESENT, TypeConstraint::AnyUnsigned)
        .field(PROCESSES, TypeConstraint::AnyUnsigned)
        .field(VAULT_KEYS, TypeConstraint::AnyUnsigned)
        .field(BATTERY, TypeConstraint::AnyUnsigned)
        .field(USB, TypeConstraint::AnyUnsigned)
        .field(ROUTE4, TypeConstraint::AnyUnsigned)
        .field(ROUTE6, TypeConstraint::AnyUnsigned)
}

/// A device's facts. `None` is "not known".
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    /// The running kernel's commit.
    pub kernel: Option<[u8; 20]>,
    /// The board as the kernel numbers it (fact 84): 1 husky, 2 akita.
    pub board: Option<u64>,
    /// The slot this boot came from: 0 a, 1 b.
    pub slot: Option<u64>,
    /// The running program set's id; None on the plain names.
    pub programs: Option<[u8; 32]>,
    /// Since the kernel started its counter, microseconds.
    pub up_microseconds: Option<u64>,
    /// Whether a person is attested on the device.
    pub person_present: Option<bool>,
    pub processes: Option<u64>,
    pub vault_keys: Option<u64>,
    pub battery_percent: Option<u64>,
    /// Whether a host has the USB link.
    pub usb_link: Option<bool>,
    /// Whether the IP stack has a route, by family.
    pub route_ipv4: Option<bool>,
    pub route_ipv6: Option<bool>,
}

fn uint(v: u64) -> VsfType {
    VsfType::u(v as usize, false)
}

/// The document. `time` is its creation time in Eagle oscillations, None before the device has read its clock.
pub fn document(f: &Facts, time: Option<i64>) -> Result<Vec<u8>, alloc::string::String> {
    use alloc::string::ToString;
    let flag = |p: bool| uint(p as u64);
    let fields = [
        (KERNEL, f.kernel.map(|k| VsfType::hs(k.to_vec()))),
        (BOARD, f.board.map(uint)),
        (SLOT, f.slot.map(uint)),
        (PROGRAMS, f.programs.map(|p| VsfType::hb(p.to_vec()))),
        (UP, f.up_microseconds.map(uint)),
        (PRESENT, f.person_present.map(flag)),
        (PROCESSES, f.processes.map(uint)),
        (VAULT_KEYS, f.vault_keys.map(uint)),
        (BATTERY, f.battery_percent.map(uint)),
        (USB, f.usb_link.map(flag)),
        (ROUTE4, f.route_ipv4.map(flag)),
        (ROUTE6, f.route_ipv6.map(flag)),
    ];
    let mut b = schema().build();
    for (name, value) in fields {
        if let Some(v) = value {
            b = b.set(name, v).map_err(|e| e.to_string())?;
        }
    }
    let section = b.encode().map_err(|e| e.to_string())?;
    let mut doc = VsfBuilder::new();
    if let Some(t) = time {
        doc = doc.creation_time_oscillations(t);
    }
    doc.provenance_only().add_unboxed(SECTION, section).build()
}

/// A facts document verified by its provenance hash and read.
pub fn read(doc: &[u8]) -> Result<Facts, alloc::string::String> {
    use alloc::string::ToString;
    let (h, _) = vsf::verification::read_verified(doc, None)?;
    let f = h.fields.first().ok_or("a document with no section")?;
    if f.name != SECTION {
        return Err(alloc::format!("a `{}` document, not a device's facts", f.name));
    }
    // WHY checked: the range is the document's own, from the wire; a sum that wraps would pass the bound check. PROOF it is needed: the slice below indexes the document by it.
    let end = f.offset_bytes.checked_add(f.size_bytes).filter(|&e| e <= doc.len()).ok_or("a section outside the document")?;
    let s = SectionBuilder::parse(schema(), &doc[f.offset_bytes..end]).map_err(|e| e.to_string())?;
    let num = |n: &str| s.get_value::<u64>(n).ok();
    let bytes = |n: &str| s.get_value::<Vec<u8>>(n).ok();
    Ok(Facts {
        kernel: bytes(KERNEL).and_then(|k| k.as_slice().try_into().ok()),
        board: num(BOARD),
        slot: num(SLOT),
        programs: bytes(PROGRAMS).and_then(|k| k.as_slice().try_into().ok()),
        up_microseconds: num(UP),
        person_present: num(PRESENT).map(|v| v != 0),
        processes: num(PROCESSES),
        vault_keys: num(VAULT_KEYS),
        battery_percent: num(BATTERY),
        usb_link: num(USB).map(|v| v != 0),
        route_ipv4: num(ROUTE4).map(|v| v != 0),
        route_ipv6: num(ROUTE6).map(|v| v != 0),
    })
}
