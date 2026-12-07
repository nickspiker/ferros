//! The device's own log, kept on this computer beside the run logs (docs/FLASHER.md "The device's own log"; the owner, 2026-12-06, on his locked production Pro after its first install: no wallpaper, kists not stowing from the identity's restore, and no way to read why).
//! The door's Read [14] (ferros-link `door::log`, the kernel's install.rs) answers one VSF document, section `device_log` (ferros_ledger devlog.rs): the device's process console as it keeps it and the ledger's newest system entries, opened, the person's words left out; a production build answers it while a person is attested on the device, and nobody present is refused in the device's words.
//! The document is checked whole by its provenance hash and kept as it came, one file a read, `<data>/ferros-flash/runs/<Eagle time, hex>.device.vsf`, so a person on Windows or macOS sends it with their report; `ferros-bridge log-render` shows it.
//! It holds no handle, key or place by the device's construction (devlog.rs), the rule the run log follows; this computer adds nothing to it.

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::door::{Door, DoorError};

/// The ledger entries the window asks for, counted from the newest: 2^12, about the last day of a device at rest, well inside what the device sends in one answer (its room, 2 MiB of entries).
pub const ENTRIES: u32 = 1 << 12;

/// The document's one section (ferros_ledger devlog.rs `SECTION`).
pub const SECTION: &str = "device_log";

/// A device log's file name: its read's Eagle time in hex, as the runs are named, its own ending so a run log is never taken for it (runlog `newest` takes `.log.vsf`).
pub fn file_name(at: i64) -> String {
    format!("{at:016x}.device.vsf")
}

/// A device log kept: where, how long, its BLAKE3 (for the run's log).
#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    pub path: PathBuf,
    pub size: u64,
    pub blake3: [u8; 32],
}

/// Whether bytes are a whole device log: a VSF document that verifies by its provenance hash, its section `device_log`.
pub fn check(doc: &[u8]) -> Result<(), String> {
    let (h, _) = vsf::verification::read_verified(doc, None).map_err(|e| format!("the device's answer does not verify: {e}"))?;
    match h.fields.first() {
        Some(f) if f.name == SECTION => Ok(()),
        Some(f) => Err(format!("the device answered a `{}` document, not its log", f.name)),
        None => Err("the device answered a document with no section".into()),
    }
}

/// The device's log read thru its door (`entries` asked) and kept in `dir` as it came, on the disk before this returns; named by `at`.
/// The device's refusal (nobody present, a kernel before the read) is its words; nothing is written then.
pub fn save(door: &mut dyn Door, dir: &Path, entries: u32, at: i64) -> Result<Saved, String> {
    let doc = door.log(entries).map_err(|e| match e {
        DoorError::Said(why) => why,
        DoorError::Silent(secs) => format!("the device did not answer thru its door in A#{secs} s; unplug it and plug it back in"),
    })?;
    check(&doc)?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join(file_name(at));
    let mut f = std::fs::OpenOptions::new().create_new(true).write(true).open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    f.write_all(&doc).and_then(|_| f.sync_data()).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Saved { path, size: doc.len() as u64, blake3: *blake3::hash(&doc).as_bytes() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::door::{DoorState, GptEnds, Process};

    /// A device made of memory for the log alone: the kernel's gate (a person attested or not) and its document, built by the device's own code (ferros_ledger devlog.rs).
    struct Device {
        person: bool,
        asked: Vec<u32>,
        answer: Vec<u8>,
    }

    impl Door for Device {
        fn state(&mut self) -> Result<DoorState, DoorError> {
            Ok(DoorState { words: "shut: installed".into(), init: true, vault: true, ferros_partition: true, ..Default::default() })
        }
        fn read_part(&mut self, _: &str, _: &mut dyn FnMut(u64, u64)) -> Result<Vec<u8>, DoorError> {
            Err("shut".into())
        }
        fn read_gpt(&mut self) -> Result<GptEnds, DoorError> {
            Err("shut".into())
        }
        fn carve(&mut self, _: &GptEnds, _: bool) -> Result<String, DoorError> {
            Err("shut".into())
        }
        fn put(&mut self, _: &str, _: &[u8]) -> Result<(), DoorError> {
            Err("shut".into())
        }
        fn get(&mut self, _: &str) -> Result<Option<Vec<u8>>, DoorError> {
            Err("shut".into())
        }
        fn remove(&mut self, _: &str) -> Result<bool, DoorError> {
            Err("shut".into())
        }
        fn seal(&mut self, _: &[u8]) -> Result<[u8; 32], DoorError> {
            Err("shut".into())
        }
        fn processes(&mut self) -> Result<Vec<Process>, DoorError> {
            Ok(vec![])
        }
        fn threads(&mut self) -> Result<String, DoorError> {
            Ok(String::new())
        }
        fn reboot(&mut self) -> Result<(), DoorError> {
            Ok(())
        }
        fn reboot_bootloader(&mut self) -> Result<(), DoorError> {
            Ok(())
        }
        // The kernel's Read [14] (install.rs `device_log`): nobody present is status 5 with its words, which ferros-link hands on as they are.
        fn log(&mut self, entries: u32) -> Result<Vec<u8>, DoorError> {
            self.asked.push(entries);
            if !self.person {
                return Err("nobody is present on this device: attest on its own screen first, then ask again".into());
            }
            Ok(self.answer.clone())
        }
    }

    /// A device log as a device builds one: an empty ring's state and a console of two lines, one of them a join's pairing words.
    fn document() -> Vec<u8> {
        let state = ferros_ledger::view::State { boot: 3, next_seq: 0, block: 0, half: 1 << 14, preboot_held: 0, preboot_lost: 0, personal_dropped: 0, write_fails: 0, person: true };
        let ledger = ferros_ledger::devlog::Ledger { run: ferros_ledger::view::state(&state, None).unwrap(), personal: 0, redacted: 0 };
        let parts = ferros_ledger::devlog::Parts { kernel: [1; 20], board: "husky", console: b"kernel: spawned init\nfgtw: pairing words - amber river stone\n", console_whole: true, ledger: &ledger, asked: ENTRIES as u64, time: Some(5) };
        ferros_ledger::devlog::document(&parts).unwrap()
    }

    #[test]
    fn kept_only_while_a_person_is_present() {
        let dir = std::env::temp_dir().join(format!("ferros-flash-test-devlog-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let doc = document();
        // Nobody present: the device's words, nothing written.
        let mut d = Device { person: false, asked: vec![], answer: doc.clone() };
        let e = save(&mut d, &dir, ENTRIES, 0x10).unwrap_err();
        assert!(e.starts_with("nobody is present"), "{e}");
        assert!(!dir.join(file_name(0x10)).exists());
        // Present: the document kept as it came, under its read's time, and it reads back as the device made it, the pairing words left out.
        d.person = true;
        let s = save(&mut d, &dir, ENTRIES, 0x10).unwrap();
        assert_eq!(d.asked, [ENTRIES, ENTRIES]);
        assert_eq!(s.path, dir.join("0000000000000010.device.vsf"));
        assert_eq!((std::fs::read(&s.path).unwrap(), s.size, s.blake3), (doc.clone(), doc.len() as u64, *blake3::hash(&doc).as_bytes()));
        let back = ferros_ledger::devlog::read(&doc).unwrap();
        assert_eq!(back.console, "kernel: spawned init\nfgtw: pairing words - (left out of the device log)\n");
        assert!(crate::runlog::newest(&dir).is_none(), "a device log is never taken for a run");
        // A second read at the same moment never overwrites the first.
        assert!(save(&mut d, &dir, ENTRIES, 0x10).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_a_whole_device_log_is_kept() {
        let dir = std::env::temp_dir().join(format!("ferros-flash-test-devlog-bad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut doc = document();
        let k = doc.len() / 2;
        doc[k] ^= 1;
        let mut d = Device { person: true, asked: vec![], answer: doc };
        assert!(save(&mut d, &dir, ENTRIES, 1).unwrap_err().contains("does not verify"));
        // Another document, whole: named, not kept.
        let mut s = vsf::VsfSection::new("report");
        s.set_uint("records", 0);
        d.answer = vsf::VsfBuilder::new().provenance_only().add_section_direct(s).build().unwrap();
        assert!(save(&mut d, &dir, ENTRIES, 1).unwrap_err().contains("a `report` document"));
        assert!(!dir.exists());
    }
}
