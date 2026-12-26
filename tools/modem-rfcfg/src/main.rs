//! modem-rfcfg: the modem's RF configuration choice as VSF (owner, 2026-12-26).
//!
//! A radio image for the S5400 carries a table, `hardware_config.json`, of which RF_CFG file each board takes and two numbers (rfid, hwinfo) the CP is told with it.
//! Android's cbd reads that JSON at every modem boot; ferros reads it here, once per radio image, and the device keeps the answer (ferros_kept rfcfg.rs) with the JSON's BLAKE3.
//! The modem driver hashes the JSON on its partition and takes the answer only when the hash is the same.
//!
//! - `make`: the table and the board's seven fields (as `ferros-bridge diag "modem hwcfg"` prints them) to the document for `ferros-bridge store put modem.rfcfg @out.vsf`.
//! - `show`: a document read back as the device reads it.
//!
//! JSON is read here, on the host, and never on the device.

use serde_json::Value;

/// The choice document, shared by path with the device's crate (it uses only vsf and alloc).
#[path = "../../../crates/kept/src/rfcfg.rs"]
mod rfcfg;

extern crate alloc;

fn die(msg: impl std::fmt::Display) -> ! {
    eprintln!("modem-rfcfg: {msg}");
    std::process::exit(1);
}

fn usage() -> ! {
    eprintln!("usage:\n  modem-rfcfg make <hardware_config.json> --platform N --product N --stage N --major N --minor N --rf-sub N --rf-sku N --out <rfcfg.vsf>\n  modem-rfcfg show <rfcfg.vsf>");
    std::process::exit(2);
}

/// A row's or a board's number by name.
fn num(v: &Value, name: &str) -> u64 {
    v.get(name).and_then(Value::as_u64).unwrap_or_else(|| die(format!("the table has an entry with no number `{name}`")))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("show") => {
            let path = args.get(1).unwrap_or_else(|| usage());
            let doc = std::fs::read(path).unwrap_or_else(|e| die(format!("{path}: {e}")));
            let c = rfcfg::parse(&doc).unwrap_or_else(|| die(format!("{path}: not an RF choice document")));
            println!("file {}\nrfid A#{}\nhwinfo A#{}\njson {}", c.file, c.rfid, c.hwinfo, blake3::Hash::from_bytes(c.json).to_hex());
        }
        Some("make") => {
            let table = args.get(1).unwrap_or_else(|| usage());
            let mut want: [Option<u64>; 7] = [None; 7];
            const NAMES: [&str; 7] = ["--platform", "--product", "--stage", "--major", "--minor", "--rf-sub", "--rf-sku"];
            let mut out = None;
            let mut rest = args[2..].iter();
            while let Some(a) = rest.next() {
                let v = rest.next().unwrap_or_else(|| usage());
                if a == "--out" {
                    out = Some(v.clone());
                } else if let Some(k) = NAMES.iter().position(|n| n == a) {
                    want[k] = Some(v.parse().unwrap_or_else(|_| die(format!("{a} {v}: not a number"))));
                } else {
                    usage()
                }
            }
            let out = out.unwrap_or_else(|| usage());
            let want = want.map(|w| w.unwrap_or_else(|| usage()));
            let bytes = std::fs::read(table).unwrap_or_else(|e| die(format!("{table}: {e}")));
            let json: Value = serde_json::from_slice(&bytes).unwrap_or_else(|e| die(format!("{table}: not JSON: {e}")));
            let boards = json.get("configurations").and_then(Value::as_array).unwrap_or_else(|| die("the table has no `configurations`"));
            // Every row for this board, as cbd matches them: platform and product on the board's entry, the other five on the row.
            let mut rows = Vec::new();
            for b in boards.iter().filter(|b| num(b, "platform") == want[0] && num(b, "product") == want[1]) {
                let table = b.get("config_table").and_then(Value::as_array).unwrap_or_else(|| die("a board's entry has no `config_table`"));
                rows.extend(table.iter().filter(|r| ["stage", "major", "minor", "rf_sub", "rf_sku"].iter().zip(&want[2..]).all(|(n, w)| num(r, n) == *w)));
            }
            // One row, or no answer: two rows that match would be a guess.
            if rows.len() != 1 {
                die(format!("A#{} rows of the table match this board; one is needed", rows.len()));
            }
            let row = rows[0];
            let path = row.get("config_file").and_then(Value::as_str).unwrap_or_else(|| die("the row has no `config_file`"));
            // The file's name alone: the directory is the radio image's, which the driver knows.
            let file = path.rsplit('/').next().unwrap();
            let narrow = |name: &str| u32::try_from(num(row, name)).unwrap_or_else(|_| die(format!("the row's `{name}` is wider than the handover block's word")));
            let c = rfcfg::Choice { file: file.to_string(), rfid: narrow("rfid"), hwinfo: narrow("hwinfo"), json: *blake3::hash(&bytes).as_bytes() };
            let doc = rfcfg::build(&c, vsf::eagle_time_oscillations()).unwrap_or_else(|| die("the row's file name is not ASCII"));
            assert_eq!(rfcfg::parse(&doc).as_ref(), Some(&c), "the document reads back as written");
            std::fs::write(&out, &doc).unwrap_or_else(|e| die(format!("{out}: {e}")));
            println!("{out}: file {}, rfid A#{}, hwinfo A#{}, json {}", c.file, c.rfid, c.hwinfo, blake3::hash(&bytes).to_hex());
        }
        _ => usage(),
    }
}
