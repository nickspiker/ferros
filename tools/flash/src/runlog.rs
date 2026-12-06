//! The run log (the owner, 2026-11-24: "making sure the install process, OS and all of that is logged in proper VSF so that at any point the user can submit a log. I suspect this to be a bumpy road.").
//! One file a run on the person's computer, a stream of complete VSF records in the stack's log shape (vsf::logging: section `log` with `lvl`, a `msg` template and typed `val`s), so `vsflog` reads it as it reads Photon's.
//! Each record also carries the step it belongs to and typed fields of its own (a partition, a size, a hash, a time taken): numbers and hashes stay binary, words stay words.
//! Every record reaches the disk before the step it describes goes on (`sync_data` after each append), so a crash, a pulled cable or a power cut mid-run leaves every record before it; a torn last record is skipped by the reader.
//! What it never holds: a handle, a key, a location, or the contents of a calibration partition (only their names, sizes and BLAKE3).
//! `report` wraps a run's records into ONE VSF document for submitting: the bytes the person's own disk holds, unchanged, with the report's facts beside them.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use vsf::{VsfBuilder, VsfSection, VsfType};

/// Severity, the same numbers as vsf::logging::LogLevel (the on-disk `lvl`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Debug = 1,
    Info = 2,
    Warn = 3,
    Error = 4,
}

/// One record being built: a step, a template in words, typed values for its `{}` slots, and named typed fields.
pub struct Ev {
    level: Level,
    step: String,
    msg: String,
    vals: Vec<VsfType>,
    fields: Vec<(String, VsfType)>,
}

fn ascii_or_text(s: &str) -> VsfType {
    match vsf::types::Ascii::new(s) {
        Ok(a) => VsfType::a(a),
        Err(_) => VsfType::x(s.to_string()),
    }
}

impl Ev {
    pub fn new(level: Level, step: &str, msg: &str) -> Ev {
        Ev {
            level,
            step: step.into(),
            msg: msg.into(),
            vals: Vec::new(),
            fields: Vec::new(),
        }
    }
    pub fn debug(step: &str, msg: &str) -> Ev {
        Ev::new(Level::Debug, step, msg)
    }
    pub fn info(step: &str, msg: &str) -> Ev {
        Ev::new(Level::Info, step, msg)
    }
    pub fn warn(step: &str, msg: &str) -> Ev {
        Ev::new(Level::Warn, step, msg)
    }
    pub fn error(step: &str, msg: &str) -> Ev {
        Ev::new(Level::Error, step, msg)
    }
    /// A number for the template's next `{}`.
    pub fn n(mut self, v: u64) -> Ev {
        self.vals.push(VsfType::u(v as usize, false));
        self
    }
    /// Words for the template's next `{}` (an error's own text, a bootloader's answer).
    pub fn t(mut self, v: &str) -> Ev {
        self.vals.push(VsfType::x(v.to_string()));
        self
    }
    /// A named unsigned field.
    pub fn u(mut self, name: &str, v: u64) -> Ev {
        self.fields
            .push((name.into(), VsfType::u(v as usize, false)));
        self
    }
    /// A named BLAKE3 hash.
    pub fn hash(mut self, name: &str, h: &[u8; 32]) -> Ev {
        self.fields.push((name.into(), VsfType::hb(h.to_vec())));
        self
    }
    /// A named identifier (a partition, a variable, a product): ASCII as `a`, anything else as text.
    pub fn id(mut self, name: &str, v: &str) -> Ev {
        self.fields.push((name.into(), ascii_or_text(v)));
        self
    }
    /// Named words (a bootloader's message, an error's context).
    pub fn words(mut self, name: &str, v: &str) -> Ev {
        self.fields.push((name.into(), VsfType::x(v.to_string())));
        self
    }
    /// A named git commit (SHA-1, 20 bytes), as the release document carries it (`hs`).
    pub fn commit(mut self, name: &str, c: &[u8; 20]) -> Ev {
        self.fields.push((name.into(), VsfType::hs(c.to_vec())));
        self
    }
    /// A named flag.
    pub fn flag(mut self, name: &str, v: bool) -> Ev {
        self.fields.push((name.into(), VsfType::u0(v)));
        self
    }

    /// How severe: the level the reader shows; the window sends the whole run at its end when the box is ticked (tools/flash-gui), never by level.
    pub fn level(&self) -> Level {
        self.level
    }
    pub fn step(&self) -> &str {
        &self.step
    }

    /// The record: one complete VSF document, its creation time the moment it was made.
    pub fn record(&self, at: i64) -> Result<Vec<u8>, String> {
        let mut s = VsfSection::new("log");
        s.set_uint("lvl", self.level as u64);
        s.set_text("msg", &self.msg);
        for v in &self.vals {
            s.add_field("val", v.clone());
        }
        s.add_field("step", ascii_or_text(&self.step));
        for (n, v) in &self.fields {
            s.add_field(n.as_str(), v.clone());
        }
        VsfBuilder::new()
            .creation_time_oscillations(at)
            .provenance_only()
            .add_section_direct(s)
            .build()
    }
}

/// The log of one run, open for appending.
pub struct RunLog {
    path: PathBuf,
    file: File,
}

/// Where this computer keeps the runs: under the person's own application data, never beside the executable.
pub fn default_dir() -> PathBuf {
    tool_dir().join("runs")
}

/// The tool's own state on this computer, under the person's application data: the runs (`runs/`), the ADB key (`adb.key.vsf`), Google's fetched factory images (`google/`) and the devices' calibration backups (`backups/`).
pub fn tool_dir() -> PathBuf {
    #[cfg(windows)]
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    #[cfg(target_os = "macos")]
    let base = std::env::var_os("HOME")
        .map(|h| PathBuf::from(h).join("Library/Application Support"))
        .unwrap_or_else(|| PathBuf::from("."));
    #[cfg(all(unix, not(target_os = "macos")))]
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("ferros-flash")
}

impl RunLog {
    /// A new run's file in `dir`, named by the run's start in Eagle time (hex) and opened with the run's facts as its first record.
    pub fn create(dir: &Path, start: i64, facts: Ev) -> Result<RunLog, String> {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = dir.join(format!("{start:016x}.log.vsf"));
        let file = OpenOptions::new()
            .create_new(true)
            .append(true)
            .open(&path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let mut l = RunLog { path, file };
        l.append_at(&facts, start)?;
        Ok(l)
    }

    /// An existing run's file, opened to append (a send records its consent and its answer in the run it sent).
    pub fn append_to(path: &Path) -> Result<RunLog, String> {
        let file = OpenOptions::new()
            .append(true)
            .open(path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(RunLog {
            path: path.to_path_buf(),
            file,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Appended and on the disk before this returns.
    pub fn append(&mut self, ev: &Ev) -> Result<(), String> {
        self.append_at(ev, vsf::eagle_time_oscillations())
    }

    fn append_at(&mut self, ev: &Ev, at: i64) -> Result<(), String> {
        let r = ev.record(at)?;
        self.file
            .write_all(&r)
            .and_then(|_| self.file.sync_data())
            .map_err(|e| format!("{}: {e}", self.path.display()))
    }
}

/// One record read back: when, how severe, its step, its rendered words, and the record itself.
#[derive(Clone, Debug)]
pub struct Read {
    pub osc: i64,
    pub level: u64,
    pub step: String,
    pub msg: String,
    pub raw: Vec<u8>,
}

/// Every whole record of a run's bytes; a torn last record (a crash mid-append) is left out, and the bytes it starts at are returned.
pub fn read(bytes: &[u8]) -> (Vec<Read>, usize) {
    let (recs, whole) = vsf::logging::parse_log_records(bytes);
    let out = recs
        .into_iter()
        .map(|r| {
            let step = vsf::VsfHeader::decode(&r.raw).ok().and_then(|(_, end)| {
                let mut p = end;
                VsfSection::parse(&r.raw, &mut p)
                    .ok()
                    .and_then(|s| s.text("step").map(str::to_string))
            });
            Read {
                osc: r.osc,
                level: r.level,
                step: step.unwrap_or_default(),
                msg: r.msg,
                raw: r.raw,
            }
        })
        .collect();
    (out, whole)
}

/// The report a person submits: one VSF document holding the run's records as their disk holds them, with the report's own facts.
/// The device's serial is the only identifier a run holds, and it never leaves the computer: every record that names it carries a 32-bit keyed BLAKE3 of it instead (`without_serial`; the owner, 2026-11-28).
pub fn report(run: &[u8], tool: &str, made: i64) -> Result<Vec<u8>, String> {
    let (recs, whole) = read(run);
    let mut s = VsfSection::new("report");
    s.add_field("tool", ascii_or_text(tool));
    s.set_uint("records", recs.len() as u64);
    s.add_field("torn_tail", VsfType::u0(whole < run.len()));
    // Always false: the field stays so the report's layout and fgtw.org's check of it are unchanged.
    s.add_field("serial_kept", VsfType::u0(false));
    // Each record whole, as raw bytes (`v` b): it is itself a complete VSF document a reader opens on its own.
    for r in &recs {
        s.add_field("record", VsfType::v(b'b', without_serial(&r.raw)?));
    }
    VsfBuilder::new()
        .creation_time_oscillations(made)
        .provenance_only()
        .add_section_direct(s)
        .build()
}

/// Where a person's report goes (docs/FLASHER.md "Submitting"): fgtw.org's `/report`, which keeps it 2^5 days and never the sender's address.
pub const REPORT_URL: &str = "https://fgtw.org/report";

/// The releases this computer's runs have read, by commit and ordinal (each run's `release` records: the signed release's `commit` and `ordinal`, typed): the number of a release a device was installed or updated from here, when the door names only its commit (update.rs `named`).
/// A release with no ordinal is left out; the newest run's word for a commit comes last.
pub fn releases_known(dir: &Path) -> Vec<([u8; 20], u64)> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut runs: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.to_string_lossy().ends_with(".log.vsf")).collect();
    runs.sort();
    let mut out = Vec::new();
    for p in runs {
        let Ok(bytes) = std::fs::read(&p) else { continue };
        for r in read(&bytes).0.into_iter().filter(|r| r.step == "release") {
            let Ok((_, end)) = vsf::VsfHeader::decode(&r.raw) else { continue };
            let mut at = end;
            let Ok(sec) = VsfSection::parse(&r.raw, &mut at) else { continue };
            let Some(n) = sec.uint("ordinal") else { continue };
            // The release's own commit and each boot image's (`built`, one field an image: the commit a device running that image reports).
            let built = sec.get_fields("built").into_iter().filter_map(|f| f.values.first()).filter_map(|v| v.as_bytes());
            for c in sec.bytes("commit").into_iter().chain(built).filter_map(|b| <[u8; 20]>::try_from(b).ok()) {
                out.retain(|(k, _)| k != &c);
                out.push((c, n));
            }
        }
    }
    out
}

/// The bootloader's lock as this computer's runs last saw it on a device of `product`, for a ferros whose door does not say it (a kernel before the door's lock bits): Some(true) locked, Some(false) unlocked, None when no run here saw one.
/// Read from the `lock` records (install.rs: the bootloader's `unlocked: yes` before the install, the lock station's read-back after the request), each for the product it names or, in a record from before the product rode on them, the product the run last named (the bootloader's `name` record).
/// What it reads is a device of that board seen from this computer, not this device by its serial (the door gives none): the window says so when it acts on it.
pub fn lock_seen(dir: &Path, product: &str) -> Option<bool> {
    let Ok(rd) = std::fs::read_dir(dir) else { return None };
    let mut runs: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.to_string_lossy().ends_with(".log.vsf")).collect();
    // The names are the runs' start times in hex, all the same width: their order is the runs' order.
    runs.sort();
    let mut seen = None;
    for p in runs {
        let Ok(bytes) = std::fs::read(&p) else { continue };
        let mut named = String::new();
        for r in read(&bytes).0 {
            let Ok((_, end)) = vsf::VsfHeader::decode(&r.raw) else { continue };
            let mut at = end;
            let Ok(sec) = VsfSection::parse(&r.raw, &mut at) else { continue };
            if let Some(p) = sec.text("product") {
                named = p.to_string();
            }
            if r.step != "lock" || named != product {
                continue;
            }
            // A flag field present with its value: `unlocked` (the bootloader's getvar) or `locked` (the lock's read-back); one absent says nothing.
            let has = |name: &str| sec.get_field(name).and_then(|f| f.values.first()).and_then(|v| v.as_u64()).map(|v| v != 0);
            if let Some(u) = has("unlocked") {
                seen = Some(!u);
            }
            if let Some(l) = has("locked") {
                seen = Some(l);
            }
        }
    }
    seen
}

/// The newest run on this computer, the one a person most likely means.
pub fn newest(dir: &Path) -> Option<PathBuf> {
    let mut runs: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.to_string_lossy().ends_with(".log.vsf"))
        .collect();
    // The names are the runs' start times in hex, all the same width: their order is the runs' order.
    runs.sort();
    runs.pop()
}

/// A report's records back as a run log (the bytes the sender's disk held, serial blinding aside), for `log show` and `vsflog`.
pub fn unpack(report: &[u8]) -> Result<Vec<u8>, String> {
    vsf::verification::is_original(report)?;
    let (h, end) = vsf::VsfHeader::decode_strict(report)?;
    let secs = h.sections(report, end)?;
    let r = secs
        .iter()
        .find(|s| s.name == "report")
        .ok_or("not a report")?;
    let mut out = Vec::new();
    for f in r.get_fields("record") {
        match f.values.first() {
            Some(VsfType::v(b'b', rec)) => out.extend_from_slice(rec),
            _ => return Err("a record that is not raw bytes".into()),
        }
    }
    Ok(out)
}

/// fgtw.org's answer to a report: its BLAKE3 when taken, else the refusal's reason and words.
pub fn reply(bytes: &[u8]) -> Result<[u8; 32], String> {
    let (h, end) =
        vsf::VsfHeader::decode(bytes).map_err(|e| format!("the answer is not VSF: {e}"))?;
    let secs = h.sections(bytes, end)?;
    let s = secs.first().ok_or("an empty answer")?;
    match s.name.as_str() {
        "report_taken" => s
            .bytes32("hash")
            .ok_or_else(|| "the answer names no hash".to_string()),
        "error" => Err(format!(
            "refused ({}): {}",
            s.text("reason").unwrap_or("?"),
            s.text("detail").unwrap_or("")
        )),
        n => Err(format!("an answer named `{n}`")),
    }
}

/// A record with its `serial` field replaced by `serial_blind`, the first 4 bytes of the serial's keyed BLAKE3.
/// 32 bits tell one device from another across a handful of reports and no further: too short to look a serial up by, so the report never names the device.
fn without_serial(raw: &[u8]) -> Result<Vec<u8>, String> {
    let (h, end) = vsf::VsfHeader::decode(raw)?;
    // By the TOC, so the section keeps its name (a body alone may be written nameless, its name in the TOC).
    let mut s = h
        .sections(raw, end)?
        .into_iter()
        .next()
        .ok_or("a record with no section")?;
    if s.get_field("serial").is_none() {
        return Ok(raw.to_vec());
    }
    for f in s.fields.iter_mut().filter(|f| f.name == "serial") {
        let v = f
            .values
            .first()
            .and_then(|v| v.as_string())
            .unwrap_or("")
            .to_string();
        let k = blake3::derive_key("ferros-flash report serial", v.as_bytes());
        f.name = "serial_blind".into();
        f.values = vec![VsfType::hb(k[..4].to_vec())];
    }
    let at = h
        .creation_time
        .as_ref()
        .and_then(|v| v.as_eagle())
        .unwrap_or(0);
    VsfBuilder::new()
        .creation_time_oscillations(at)
        .provenance_only()
        .add_section_direct(s)
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("ferros-flash-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn releases_read_by_earlier_runs() {
        let d = scratch("known");
        let mut l = RunLog::create(&d, 1 << 40, Ev::info("start", "x")).unwrap();
        l.append(&Ev::info("release", "the release is signed").commit("commit", &[1; 20]).u("ordinal", 2)).unwrap();
        // A release published before the ordinal: not known by number.
        l.append(&Ev::info("release", "the release is signed").commit("commit", &[2; 20])).unwrap();
        l.append(&Ev::info("version", "x").commit("commit", &[3; 20]).u("ordinal", 9)).unwrap();
        let mut m = RunLog::create(&d, (1 << 40) + 1, Ev::info("start", "y")).unwrap();
        m.append(&Ev::info("release", "the release is signed").commit("commit", &[4; 20]).u("ordinal", 0)).unwrap();
        assert_eq!(releases_known(&d), vec![([1; 20], 2), ([4; 20], 0)]);
        // A release record naming its boot images' commits: each known by the release's number.
        let mut n = RunLog::create(&d, (1 << 40) + 2, Ev::info("start", "z")).unwrap();
        n.append(&Ev::info("release", "the release is signed").commit("commit", &[5; 20]).u("ordinal", 1).commit("built", &[6; 20]).commit("built", &[7; 20])).unwrap();
        assert_eq!(releases_known(&d), vec![([1; 20], 2), ([4; 20], 0), ([5; 20], 1), ([6; 20], 1), ([7; 20], 1)]);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The lock as runs here last saw it a board: the bootloader's `unlocked` before an install (product from the run's `name` record, as 2026-12-06's run logged it), then the lock station's read-back naming its product; another board's records never count.
    #[test]
    fn lock_seen_by_earlier_runs() {
        let d = scratch("lock");
        assert_eq!(lock_seen(&d, "husky"), None);
        let mut l = RunLog::create(&d, 1 << 40, Ev::info("start", "x")).unwrap();
        l.append(&Ev::info("name", "found a Pixel 8 Pro").id("product", "husky")).unwrap();
        l.append(&Ev::info("lock", "unlocked: yes").flag("unlocked", true)).unwrap();
        assert_eq!(lock_seen(&d, "husky"), Some(false));
        assert_eq!(lock_seen(&d, "akita"), None);
        let mut m = RunLog::create(&d, (1 << 40) + 1, Ev::info("start", "y")).unwrap();
        m.append(&Ev::info("lock", "unlocked after the request: no").flag("locked", true).id("product", "husky")).unwrap();
        assert_eq!(lock_seen(&d, "husky"), Some(true));
        m.append(&Ev::info("lock", "unlocked: no").flag("unlocked", false).id("product", "akita")).unwrap();
        assert_eq!((lock_seen(&d, "husky"), lock_seen(&d, "akita")), (Some(true), Some(true)));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn records_survive_a_torn_tail() {
        let d = scratch("torn");
        let mut l = RunLog::create(
            &d,
            1 << 40,
            Ev::info("start", "ferros-flash {} on {}")
                .t("0.0.0")
                .t("windows-x86_64"),
        )
        .unwrap();
        l.append(
            &Ev::info("device", "found {}")
                .t("Pixel 8a")
                .id("product", "akita")
                .id("serial", "TESTSERIAL0"),
        )
        .unwrap();
        l.append(
            &Ev::info("flash", "sent {} bytes to {}")
                .n(1 << 26)
                .t("boot_b")
                .id("part", "boot_b")
                .u("bytes", 1 << 26)
                .hash("blake3", &[3; 32])
                .u("ms", 812),
        )
        .unwrap();
        l.append(
            &Ev::error("flash", "the bootloader answered FAIL: {}").t("Write to device failed"),
        )
        .unwrap();
        let path = l.path().to_path_buf();
        drop(l);
        let bytes = std::fs::read(&path).unwrap();
        let (all, whole) = read(&bytes);
        assert_eq!(whole, bytes.len());
        assert_eq!(all.len(), 4);
        assert_eq!(all[2].msg, "sent 67108864 bytes to boot_b");
        assert_eq!(all[2].step, "flash");
        assert_eq!(all[3].level, Level::Error as u64);
        // A crash mid-append: the last record cut short.
        let cut = &bytes[..bytes.len() - 9];
        let (some, whole) = read(cut);
        assert_eq!(some.len(), 3);
        assert!(whole < cut.len());
        // What fgtw.org's /report checks of every record: a whole document by its provenance hash.
        for r in &all {
            vsf::verification::is_original(&r.raw).unwrap();
        }
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn replies() {
        let taken = VsfBuilder::new()
            .creation_time_oscillations(1)
            .add_section(
                "report_taken",
                vec![
                    ("hash".into(), VsfType::hb(vec![5; 32])),
                    ("keep_days".into(), VsfType::u(32, false)),
                ],
            )
            .build()
            .unwrap();
        assert_eq!(reply(&taken).unwrap(), [5; 32]);
        let refused = VsfBuilder::new()
            .add_section(
                "error",
                vec![
                    (
                        "reason".into(),
                        VsfType::a(vsf::types::Ascii::new("bad_report").unwrap()),
                    ),
                    (
                        "detail".into(),
                        VsfType::a(vsf::types::Ascii::new("no").unwrap()),
                    ),
                ],
            )
            .build()
            .unwrap();
        assert!(reply(&refused).unwrap_err().contains("bad_report"));
    }

    #[test]
    fn report_is_one_document_and_blinds_the_serial() {
        let d = scratch("report");
        let mut l = RunLog::create(&d, 1 << 41, Ev::info("start", "run")).unwrap();
        l.append(&Ev::info("device", "found").id("serial", "TESTSERIAL0"))
            .unwrap();
        let run = std::fs::read(l.path()).unwrap();
        let doc = report(&run, "ferros-flash 0.0.0", 1 << 42).unwrap();
        let (h, end) = vsf::VsfHeader::decode_strict(&doc).unwrap();
        let secs = h.sections(&doc, end).unwrap();
        assert_eq!(secs[0].uint("records"), Some(2));
        assert!(!doc.windows(11).any(|w| w == b"TESTSERIAL0"));
        // What fgtw.org's /report checks: the report and each record whole by their provenance hashes, the count right, never a `serial`.
        vsf::verification::is_original(&doc).unwrap();
        assert_eq!(secs[0].get_field("serial_kept").and_then(|f| f.values.first().cloned()), Some(VsfType::u0(false)));
        let recs: Vec<_> = secs[0].get_fields("record");
        assert_eq!(recs.len(), 2);
        let mut blinds = Vec::new();
        for f in recs {
            let Some(VsfType::v(b'b', rec)) = f.values.first() else {
                panic!("a record is raw bytes")
            };
            vsf::verification::is_original(rec).unwrap();
            let (rh, rend) = vsf::VsfHeader::decode_strict(rec).unwrap();
            let rs = rh.sections(rec, rend).unwrap();
            assert_eq!(rs.len(), 1);
            assert!(rs[0].get_field("serial").is_none());
            if let Some(b) = rs[0].get_field("serial_blind") {
                blinds.push(b.values.clone());
            }
        }
        // One record named the serial: its blind is the keyed BLAKE3's first 4 bytes, 32 bits and no more.
        let k = blake3::derive_key("ferros-flash report serial", b"TESTSERIAL0");
        assert_eq!(blinds, vec![vec![VsfType::hb(k[..4].to_vec())]]);
        assert_eq!(read(&unpack(&doc).unwrap()).0.len(), 2);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
