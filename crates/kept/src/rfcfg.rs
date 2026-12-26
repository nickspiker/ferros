//! The modem's RF configuration choice (`modem.rfcfg`; payloads/modem, komodo's S5400): which RF_CFG file of the radio image this board takes, and the two numbers the CP is told with it (owner, 2026-12-26: the host reads the radio image's `hardware_config.json` once per radio image and the device keeps three values and the JSON's hash, so no JSON is read on the device).
//! Section `rf_config`: `file`, the RF_CFG file's name in the radio image's directory (`a`); `rfid` and `hwinfo`, the row's numbers (unsigned), which go to the CP's handover block as rf_config and revision; `json`, the BLAKE3 of the `hardware_config.json` the row was read from (`hb`).
//! The driver hashes the JSON on the modem partition and uses the values only when the hash is this one: a radio image that changed is refused until the host reads its table again.
//!
//! This file is shared by path with the host's tool (tools/modem-rfcfg, which writes the document placed with `store put modem.rfcfg`), so it uses only `vsf` and `alloc`.

use alloc::string::String;
use alloc::vec::Vec;
use vsf::schema::{SectionBuilder, SectionSchema, TypeConstraint};
use vsf::VsfType;

pub const SECTION: &str = "rf_config";

/// The choice: the file's name, rfid, hwinfo, and the hash of the JSON it came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub file: String,
    pub rfid: u32,
    pub hwinfo: u32,
    pub json: [u8; 32],
}

fn schema() -> SectionSchema {
    SectionSchema::new(SECTION).field("file", TypeConstraint::AsciiText).field("rfid", TypeConstraint::AnyUnsigned).field("hwinfo", TypeConstraint::AnyUnsigned).field("json", TypeConstraint::Blake3Rolling)
}

/// The document for `c`, stamped at `eagle` (oscillations). None for a file name that is not ASCII.
pub fn build(c: &Choice, eagle: i64) -> Option<Vec<u8>> {
    let file = vsf::Ascii::new(c.file.clone()).ok()?;
    let section = schema().build().set("file", VsfType::a(file)).ok()?.set("rfid", c.rfid).ok()?.set("hwinfo", c.hwinfo).ok()?.set("json", VsfType::hb(c.json.to_vec())).ok()?.encode().ok()?;
    vsf::VsfBuilder::new().creation_time_oscillations(eagle).provenance_only().add_unboxed(SECTION, section).build().ok()
}

/// A choice document read back. None for anything that is not one.
pub fn parse(doc: &[u8]) -> Option<Choice> {
    let s = SectionBuilder::parse_document(schema(), doc, None).ok()?;
    let first = |field: &str| s.get_fields(field).first().and_then(|f| f.values.first()).cloned();
    let uint = |v: VsfType| -> Option<u32> {
        match v {
            VsfType::u3(x) => Some(x as u32),
            VsfType::u4(x) => Some(x as u32),
            VsfType::u5(x) => Some(x),
            _ => None,
        }
    };
    let VsfType::a(file) = first("file")? else { return None };
    let VsfType::hb(h) = first("json")? else { return None };
    Some(Choice { file: String::from(file.as_str()), rfid: uint(first("rfid")?)?, hwinfo: uint(first("hwinfo")?)?, json: h.as_slice().try_into().ok()? })
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    #[test]
    fn a_choice_round_trips() {
        let c = Choice { file: String::from("RF_CFG_0123abcd.gz"), rfid: 225, hwinfo: 321, json: [7; 32] };
        let doc = build(&c, 1 << 46).unwrap();
        assert_eq!(parse(&doc), Some(c.clone()));
        assert_eq!(parse(&[4; 19]), None);
        assert_eq!(parse(&crate::sponsor::build(&(4, [1; 16], 9), 1).unwrap()), None);
        assert_eq!(build(&Choice { file: String::from("RF_CFG_\u{e9}"), ..c }, 1), None);
        std::println!("an RF choice: {} bytes", doc.len());
    }
}
