//! The device's own log, for its person (docs/FLASHER.md "The device's own log"; the owner, 2026-12-06, on his locked production Pro: no wallpaper, kists not stowing from the identity's restore, and no way to read why).
//!
//! One complete VSF document, section `device_log`, that a production build answers over USB while a person is attested (the kernel's install.rs, the door's Read [14]):
//! - `console`: the process console as the kernel keeps it (ferros_console's ring, the last 256 KiB, read without draining it), from its first whole line, as text (`entry::lean`);
//! - `entry`: the ledger's newest entries, each document whole as raw bytes (`v` b) in the form `diag log` answers (view.rs): the ring's state first, then each system entry as the flash holds it (sealed) followed by its opening, and each finding where it was found;
//! - the counts beside them: the entries asked, the personal entries left out, the lines whose words were left out (`redact`), the console's characters outside the text table, whether the console is whole since boot; the running kernel's commit (`hs`) and the board's name.
//!
//! What it never holds, by construction, the rule the installer's run log follows (FLASHER.md "Logging"): a handle, a key or a place.
//! - The ledger's personal entries (which kists were opened, aliases, peers, places: category.rs) are left out whole, sealed and opened alike, and only counted; a system entry is about the device, never the person.
//! - A system entry's sealed document carries its key's id (a one-way hash, LEDGER.md), its nonce and its tag, never a key: off this device nobody can open it, and its opening beside it is the kernel's own.
//! - The console and the system entries' words are the device's lines, and no line class prints a handle or a key (the handle never reaches the device, payloads/fgtw; ahau says what it did with one, never the text). Three line classes carry something else of the person's, and `redact` leaves those words out, counting each line: the pairing words of a join (a binding credential, payloads/fgtw `show_words`), a GPS first fix's latitude and longitude (payloads/gps, payloads/gnss_kepler), and the names of the networks a WiFi scan heard (payloads/pcie1 `bss`).

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use vsf::schema::{SectionBuilder, SectionSchema, TypeConstraint};
use vsf::{VsfBuilder, VsfType};

use crate::category::Class;
use crate::entry::{self, lean, uint, Error, SealKey};
use crate::ring::{Blocks, Item, Ring};
use crate::view;

/// The document's one section.
pub const SECTION: &str = "device_log";

const KERNEL: &str = "kernel";
const BOARD: &str = "board";
const CONSOLE: &str = "console";
const WHOLE: &str = "console_whole";
const REFUSED: &str = "console_refused";
const REDACTED: &str = "redacted";
const ASKED: &str = "asked";
const PERSONAL: &str = "personal_left_out";
const ENTRY: &str = "entry";

fn schema() -> SectionSchema {
    SectionSchema::new(SECTION)
        .field(KERNEL, TypeConstraint::ShaHash)
        .field(BOARD, TypeConstraint::DictKey)
        .field(CONSOLE, entry::text_constraint())
        .field(WHOLE, TypeConstraint::AnyUnsigned)
        .field(REFUSED, TypeConstraint::AnyUnsigned)
        .field(REDACTED, TypeConstraint::AnyUnsigned)
        .field(ASKED, TypeConstraint::AnyUnsigned)
        .field(PERSONAL, TypeConstraint::AnyUnsigned)
        .field(ENTRY, TypeConstraint::Wrapped(b'b'))
}

/// What stands where `redact` left words out.
pub const LEFT_OUT: &str = "(left out of the device log)";

/// The console's lines with the person's words left out (module docs), and how many lines had words left out.
/// A line is matched by its writer's own fixed words, never by guessing at what looks like a secret: a line class the table does not name is kept whole.
pub fn redact(text: &str) -> (String, u64) {
    let mut out = String::with_capacity(text.len());
    let mut n = 0u64;
    for (k, line) in text.split('\n').enumerate() {
        if k > 0 {
            out.push('\n');
        }
        match redact_line(line) {
            Some(l) => {
                out.push_str(&l);
                n += 1;
            }
            None => out.push_str(line),
        }
    }
    (out, n)
}

/// One line with its person's words left out, or None when the line class carries none.
fn redact_line(line: &str) -> Option<String> {
    // The pairing words of a join (payloads/fgtw `show_words`): "fgtw: pairing words - <words>".
    const PAIRING: &str = "fgtw: pairing words - ";
    if let Some(at) = line.find(PAIRING) {
        return Some(alloc::format!("{}{LEFT_OUT}", &line[..at + PAIRING.len()]));
    }
    // A GPS first fix (payloads/gps, payloads/gnss_kepler): "gps: first fix <ms> ms after power-up, ±<m> m (lat <a>.<b> lon <c>.<d>)".
    if line.contains("gps: first fix ") {
        if let Some(at) = line.find("(lat ") {
            let end = line[at..].find(')').map(|e| at + e + 1).unwrap_or(line.len());
            return Some(alloc::format!("{}{LEFT_OUT}{}", &line[..at], &line[end..]));
        }
    }
    // A network a WiFi scan heard (payloads/pcie1 `bss`): "<2G|5G|6G> ch <n> rssi -<n> <security> \"<name>\"".
    if ["2G ch ", "5G ch ", "6G ch "].iter().any(|b| line.starts_with(b)) && line.contains(" rssi -") {
        if let Some(at) = line.find('"') {
            return Some(alloc::format!("{}{LEFT_OUT}", &line[..at]));
        }
    }
    None
}

/// The ledger's part (module docs): the ring's state, then the newest `n` entries counted from the newest, kept newest first while their documents fit `room` bytes.
/// System entries come as the flash holds them followed by their opening under `sys` (the words redacted), or followed by a finding when the seal does not open; personal entries are left out whole and counted.
/// Returns the documents back to back (a run `view::render` reads), the personal entries left out, and the kept openings whose words were left out in part.
pub fn entries<D: Blocks>(ring: &Ring, dev: &mut D, n: usize, room: usize, sys: Option<&SealKey>, state: &view::State, now: Option<i64>) -> Ledger {
    let head = view::state(state, now).unwrap_or_default();
    // Each item's documents, and whether its opening had words left out.
    let mut chunks: Vec<(Vec<u8>, bool)> = Vec::new();
    let mut personal = 0u64;
    for item in ring.newest_within(dev, n, room) {
        let mut c = Vec::new();
        let mut cut = false;
        match item {
            Item::Entry { block, at, doc, stored } => {
                if stored.class != Class::System.number() {
                    personal += 1;
                    continue;
                }
                c.extend_from_slice(&doc);
                if let Some(key) = sys {
                    match entry::open(&stored, key) {
                        Ok(mut p) => {
                            let (words, lines) = redact(&p.words);
                            p.words = words;
                            cut = lines > 0;
                            c.extend_from_slice(&view::opened(&stored, &p).unwrap_or_default());
                        }
                        Err(e) => c.extend_from_slice(&view::finding(&crate::ring::Finding { block, at, why: crate::ring::Why::Shut(e) }, Some(stored.place.seq), now).unwrap_or_default()),
                    }
                }
            }
            Item::Finding(f) => c.extend_from_slice(&view::finding(&f, None, now).unwrap_or_default()),
        }
        chunks.push((c, cut));
    }
    let mut total = head.len();
    let mut keep = 0usize;
    for (c, _) in chunks.iter().rev() {
        if total + c.len() > room {
            break;
        }
        total += c.len();
        keep += 1;
    }
    let mut run = head;
    let mut redacted = 0u64;
    for (c, cut) in &chunks[chunks.len() - keep..] {
        run.extend_from_slice(c);
        redacted += *cut as u64;
    }
    Ledger { run, personal, redacted }
}

/// The ledger's part of the document (`entries`).
pub struct Ledger {
    /// The documents back to back.
    pub run: Vec<u8>,
    /// Personal entries among the newest asked, left out.
    pub personal: u64,
    /// Kept openings whose words were left out in part (`redact`).
    pub redacted: u64,
}

/// What the document is made of: the kernel's side hands these in.
pub struct Parts<'a> {
    /// The running kernel's commit (zeros for a development build that names none).
    pub kernel: [u8; 20],
    /// The board's product name (`husky`, `akita`).
    pub board: &'a str,
    /// The console's kept bytes, oldest first.
    pub console: &'a [u8],
    /// Whether those are every byte written since boot (the ring has not gone round): else the first line is cut and is dropped.
    pub console_whole: bool,
    /// The ledger's part, from `entries`.
    pub ledger: &'a Ledger,
    pub asked: u64,
    /// The document's creation time, None before the device has read its clock.
    pub time: Option<i64>,
}

/// The document (module docs).
pub fn document(p: &Parts) -> Result<Vec<u8>, Error> {
    let console = if p.console_whole {
        p.console
    } else {
        // The ring's oldest line is cut where the ring went round: from the first whole line.
        match p.console.iter().position(|&c| c == b'\n') {
            Some(at) => &p.console[at + 1..],
            None => &[],
        }
    };
    let (text, redacted) = redact(&String::from_utf8_lossy(console));
    let (text, refused) = lean(&text);
    let board = vsf::types::Ascii::new(p.board).map_err(|_| Error::Build("a board name that is not ASCII".to_string()))?;
    let mut b = schema()
        .build()
        .set(KERNEL, VsfType::hs(p.kernel.to_vec()))
        .and_then(|b| b.set(BOARD, VsfType::d(board)))
        .and_then(|b| b.set(CONSOLE, text))
        .and_then(|b| b.set(WHOLE, VsfType::u0(p.console_whole)))
        .and_then(|b| b.set(REFUSED, uint(refused)))
        .and_then(|b| b.set(ASKED, uint(p.asked)))
        .and_then(|b| b.set(PERSONAL, uint(p.ledger.personal)))
        .and_then(|b| b.set(REDACTED, uint(redacted + p.ledger.redacted)));
    // Each of the ledger's documents whole: each is itself a complete VSF document a reader opens on its own.
    for d in view::split(&p.ledger.run).map_err(|(_, e)| e)? {
        b = b.and_then(|b| b.append_multi(ENTRY, alloc::vec![VsfType::v(b'b', d.to_vec())]));
    }
    let section = b.and_then(|b| b.encode()).map_err(|e| Error::Schema(e.to_string()))?;
    let mut doc = VsfBuilder::new();
    if let Some(t) = p.time {
        doc = doc.creation_time_oscillations(t);
    }
    doc.provenance_only().add_unboxed(SECTION, section).build().map_err(Error::Build)
}

/// The document read back (a host's side: the bridge prints it, the installer checks it before it keeps it).
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceLog {
    pub kernel: [u8; 20],
    pub board: String,
    pub console: String,
    pub console_whole: bool,
    pub console_refused: u64,
    pub redacted: u64,
    pub asked: u64,
    pub personal: u64,
    /// The ledger's documents back to back, as `diag log` answers them: `view::render` shows them.
    pub run: Vec<u8>,
    pub time: Option<i64>,
}

/// A device log verified by its provenance hash and read.
pub fn read(doc: &[u8]) -> Result<DeviceLog, String> {
    let (h, _) = vsf::verification::read_verified(doc, None)?;
    let f = h.fields.first().ok_or("a document with no section")?;
    if f.name != SECTION {
        return Err(alloc::format!("a `{}` document, not a device log", f.name));
    }
    // WHY checked: the range is the document's own, from the host's input; a sum that wraps would pass the bound check.
    let end = f.offset_bytes.checked_add(f.size_bytes).filter(|&e| e <= doc.len()).ok_or("a section outside the document")?;
    let s = SectionBuilder::parse(schema(), &doc[f.offset_bytes..end]).map_err(|e| e.to_string())?;
    let num = |n: &str| s.get_value::<u64>(n).unwrap_or(0);
    let mut run = Vec::new();
    for e in s.get_fields(ENTRY) {
        match e.values.first() {
            Some(VsfType::v(b'b', d)) => run.extend_from_slice(d),
            _ => return Err("an entry that is not raw bytes".into()),
        }
    }
    let time = match &h.creation_time {
        Some(VsfType::e(vsf::EtType::e6(t))) => Some(*t),
        _ => None,
    };
    Ok(DeviceLog {
        kernel: s.get_value::<Vec<u8>>(KERNEL).ok().and_then(|k| k.as_slice().try_into().ok()).unwrap_or([0; 20]),
        board: s.get_value::<String>(BOARD).unwrap_or_default(),
        console: s.get_value::<String>(CONSOLE).unwrap_or_default(),
        console_whole: num(WHOLE) != 0,
        console_refused: num(REFUSED),
        redacted: num(REDACTED),
        asked: num(ASKED),
        personal: num(PERSONAL),
        run,
        time,
    })
}
