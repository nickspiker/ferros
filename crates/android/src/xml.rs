//! Android's binary XML (aapt's compiled layouts, drawables, colour lists and the manifest; AOSP's ResourceTypes.h): a string pool, a resource map naming each attribute by its resource id, and the elements in document order with their typed attributes.
//! The file is the APK's, untrusted: every offset, size, count and index is checked against the bytes before it is read, and a malformed file is refused with the reason.

use crate::res::{Pool, Value};
use alloc::string::String;
use alloc::vec::Vec;

const XML: u16 = 0x0003;
const STRING_POOL: u16 = 0x0001;
const RESOURCE_MAP: u16 = 0x0180;
const START_ELEMENT: u16 = 0x0102;
const END_ELEMENT: u16 = 0x0103;

/// An attribute: its name (a string), its resource id where the map names one (an android: or app: attribute), its raw string where it has one, its typed value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attr {
    pub name: u32,
    pub id: u32,
    pub raw: Option<u32>,
    pub value: Value,
}

/// An event of the document, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Start { name: u32, attrs: Vec<Attr> },
    End { name: u32 },
}

/// A document read: its strings and its events.
pub struct Doc<'a> {
    pub strings: Pool<'a>,
    pub events: Vec<Event>,
}

fn u16_at(b: &[u8], at: usize) -> Result<u16, String> {
    // WHY: every offset is the file's claim; past the end is a malformed file.
    b.get(at..at + 2).map(|s| u16::from_le_bytes([s[0], s[1]])).ok_or_else(|| alloc::format!("binary XML: 2 bytes at G#{at:X} past its end"))
}
fn u32_at(b: &[u8], at: usize) -> Result<u32, String> {
    // WHY: as `u16_at`.
    b.get(at..at + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]])).ok_or_else(|| alloc::format!("binary XML: 4 bytes at G#{at:X} past its end"))
}

impl<'a> Doc<'a> {
    /// The document in `b`.
    pub fn read(b: &'a [u8]) -> Result<Doc<'a>, String> {
        if u16_at(b, 0)? != XML {
            return Err("binary XML: not an XML chunk".into());
        }
        let header = u16_at(b, 2)? as usize;
        let size = (u32_at(b, 4)? as usize).min(b.len());
        let mut at = header;
        let mut strings = None;
        let mut ids: Vec<u32> = Vec::new();
        let mut events = Vec::new();
        while at + 8 <= size {
            let ty = u16_at(b, at)?;
            let h = u16_at(b, at + 2)? as usize;
            let sz = u32_at(b, at + 4)? as usize;
            if sz < 8 || at.checked_add(sz).is_none_or(|e| e > size) || h > sz {
                return Err(alloc::format!("binary XML: a chunk at G#{at:X} of {sz} bytes runs past the file"));
            }
            match ty {
                STRING_POOL => strings = Some(Pool::read_at(b, at)?),
                RESOURCE_MAP => {
                    ids = (0..(sz - h) / 4).map(|k| u32_at(b, at + h + 4 * k)).collect::<Result<_, _>>()?;
                }
                START_ELEMENT => {
                    let ext = at + h;
                    let name = u32_at(b, ext + 4)?;
                    let start = u16_at(b, ext + 8)? as usize;
                    let each = u16_at(b, ext + 10)? as usize;
                    let count = u16_at(b, ext + 12)? as usize;
                    let mut attrs = Vec::with_capacity(count);
                    for k in 0..count {
                        let a = ext + start + each * k;
                        let aname = u32_at(b, a + 4)?;
                        let raw = u32_at(b, a + 8)?;
                        let value = Value { ty: *b.get(a + 15).ok_or("binary XML: an attribute past the end")?, data: u32_at(b, a + 16)? };
                        let id = ids.get(aname as usize).copied().unwrap_or(0);
                        attrs.push(Attr { name: aname, id, raw: (raw != u32::MAX).then_some(raw), value });
                    }
                    events.push(Event::Start { name, attrs });
                }
                END_ELEMENT => events.push(Event::End { name: u32_at(b, at + h + 4)? }),
                _ => {}
            }
            at += sz;
        }
        Ok(Doc { strings: strings.ok_or("binary XML: no string pool")?, events })
    }

    /// A string of the document as Rust's text.
    pub fn text(&self, k: u32) -> String {
        self.strings.text(k as usize).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Keep's manifest (beside its APK in ferros-ref, never in the repo; absent, the test says so and passes): its application's class, and its first android:theme @0x7f140287, as aapt2's dump has them.
    #[test]
    fn keeps_manifest_reads() {
        let path = "/mnt/Harbor/ferros-ref/apk/keep-5.26.461/AndroidManifest.xml";
        let Ok(bytes) = std::fs::read(path) else {
            std::eprintln!("{path}: absent (unzip it from Keep's APK to run this test)");
            return;
        };
        let d = Doc::read(&bytes).unwrap();
        // The first element with an android:theme (an activity: the application names none).
        let theme = d.events.iter().find_map(|e| match e {
            Event::Start { attrs, .. } => attrs.iter().find(|a| a.id == 0x0101_0000).map(|a| a.value),
            _ => None,
        });
        // The application's own class, a string.
        let app = d.events.iter().find_map(|e| match e {
            Event::Start { name, attrs } if d.text(*name) == "application" => attrs.iter().find(|a| a.id == 0x0101_0003).map(|a| d.text(a.raw.unwrap())),
            _ => None,
        });
        assert_eq!(app.as_deref(), Some("com.google.android.apps.keep.app.BoundKeepApplication"));
        assert_eq!(theme, Some(Value { ty: crate::res::TYPE_REFERENCE, data: 0x7f14_0287 }));
    }
}
