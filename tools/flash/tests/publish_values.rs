//! Board values from the publish to the vault (docs/FLASHER.md "Board values"), on the host, with made-up bytes and a test key (the ferros key's seed is never here): `release make --values` over a directory of them, the signed release read back, its staged files installed thru a door made of memory; a staged file changed after the signing is refused; a name outside the allowlist stops the publish; an absent directory gives a release with none.
#![cfg(feature = "publish")]

use ferros_flash::board::Board;
use ferros_flash::door::{Door, DoorError, DoorState, GptEnds, Process};
use ferros_flash::install::{self, Report, Stop};
use ferros_flash::release::Release;
use ferros_flash::runlog::Ev;
use std::path::{Path, PathBuf};
use std::process::Command;

const SEED: [u8; 32] = [0x3C; 32];

/// The test key's three public halves, derived as `release make` derives them from the key file (its seed under its label).
fn public() -> fgtw::pq::KeyBundle {
    ferros_flash::eggs::Signer::derive(&SEED, ferros_kist::secret::FERROS_LABEL).bundle()
}

/// A fresh directory for one test, with a test signing key in it as `release make` reads one (ferros_kist::secret).
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ferros-flash-publish-values-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("out")).unwrap();
    std::fs::write(dir.join("test.key.vsf"), ferros_kist::secret::document(ferros_kist::secret::FERROS_LABEL, &SEED, vsf::eagle_time_oscillations()).unwrap()).unwrap();
    std::fs::write(dir.join("logo"), b"a file every release names").unwrap();
    dir
}

/// `ferros-flash release make` into `<dir>/out`, with `values` as (board, directory): whether it ended well, and what it printed.
fn make(dir: &Path, values: &[(&str, &Path)]) -> (bool, String) {
    let mut c = Command::new(env!("CARGO_BIN_EXE_ferros-flash"));
    c.args(["release", "make", "--channel", "development", "--commit", &"ab".repeat(20), "--ordinal", "A#0", "--key"]).arg(dir.join("test.key.vsf")).arg("--out").arg(dir.join("out/release.vsf"));
    c.args(["--file", "logo", "-", "-", "logo"]).arg(dir.join("logo"));
    for (board, from) in values {
        c.args(["--values", board]).arg(from);
    }
    let o = c.output().unwrap();
    (o.status.success(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

/// A device's vault behind its install door, of memory: the puts it took, in order.
#[derive(Default)]
struct Vault(Vec<(String, Vec<u8>)>);

impl Door for Vault {
    fn state(&mut self) -> Result<DoorState, DoorError> {
        Ok(DoorState { open: true, ..Default::default() })
    }
    fn read_part(&mut self, _: &str, _: &mut dyn FnMut(u64, u64)) -> Result<Vec<u8>, DoorError> {
        Err("not here".into())
    }
    fn read_gpt(&mut self) -> Result<GptEnds, DoorError> {
        Err("not here".into())
    }
    fn carve(&mut self, _: &GptEnds, _: bool) -> Result<String, DoorError> {
        Err("not here".into())
    }
    fn put(&mut self, key: &str, value: &[u8]) -> Result<(), DoorError> {
        self.0.retain(|(k, _)| k != key);
        self.0.push((key.into(), value.to_vec()));
        Ok(())
    }
    fn get(&mut self, key: &str) -> Result<Option<Vec<u8>>, DoorError> {
        Ok(self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone()))
    }
    fn remove(&mut self, _: &str) -> Result<bool, DoorError> {
        Err("not here".into())
    }
    fn seal(&mut self, _: &[u8]) -> Result<[u8; 32], DoorError> {
        Err("not here".into())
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
}

struct Quiet;
impl Report for Quiet {
    fn ev(&mut self, _: Ev) {}
    fn progress(&mut self, _: &str, _: u64, _: u64) {}
}

#[test]
fn published_verified_installed_and_a_tampered_one_refused() {
    let dir = scratch("whole");
    let values = dir.join("husky-values");
    std::fs::create_dir_all(&values).unwrap();
    let (fw, config, xtalk, nvm) = (vec![0x5Au8; 86016], vec![0xC3u8; 972], vec![0x99u8; 776], vec![0x77u8; 40]);
    for (name, bytes) in [("cam.tof.fw", &fw), ("cam.tof.config", &config), ("cam.tof.xtalk", &xtalk), ("cam.tof.nvm", &nvm)] {
        std::fs::write(values.join(name), bytes).unwrap();
    }
    let (ok, said) = make(&dir, &[("husky", &values), ("akita", &dir.join("no-such-directory"))]);
    assert!(ok, "{said}");
    assert!(said.contains("board value cam.tof.fw for husky, A#86016 bytes"), "{said}");
    assert!(said.contains("no board values for akita"), "{said}");
    assert!(said.contains("A#4 board values"), "{said}");
    // The release verifies under the key that signed it, and names the four by their BLAKE3; the ferros key did not sign it.
    let out = dir.join("out");
    let doc = std::fs::read(out.join("release.vsf")).unwrap();
    let release = Release::verify(&doc, &public()).unwrap();
    assert!(Release::read(&doc).is_err());
    let named: Vec<(&str, &str, u64)> = release.values.iter().map(|v| (v.board.as_str(), v.name.as_str(), v.size)).collect();
    assert_eq!(named, [("husky", "cam.tof.config", 972), ("husky", "cam.tof.fw", 86016), ("husky", "cam.tof.nvm", 40), ("husky", "cam.tof.xtalk", 776)]);
    for v in &release.values {
        assert_eq!(blake3::hash(&std::fs::read(out.join(v.file_name())).unwrap()).as_bytes(), &v.blake3);
    }
    // A changed byte in the signed document (a value's hash among them) no longer verifies.
    let mut changed = doc.clone();
    let at = changed.len() - 5;
    changed[at] ^= 1;
    assert!(Release::verify(&changed, &public()).is_err());
    // Installed from the staged directory: each stored under its vault name and read back; akita gets none.
    let base = out.to_str().unwrap();
    let mut d = Vault::default();
    assert_eq!(install::values(&mut d, &release, base, &Board::husky(), &mut Quiet), Ok(4));
    assert_eq!(d.0, vec![("cam.tof.config".to_string(), config.clone()), ("cam.tof.fw".to_string(), fw.clone()), ("cam.tof.nvm".to_string(), nvm.clone()), ("cam.tof.xtalk".to_string(), xtalk.clone())]);
    let mut a = Vault::default();
    assert_eq!(install::values(&mut a, &release, base, &Board::akita(), &mut Quiet), Ok(0));
    assert!(a.0.is_empty());
    // The host's copy of the firmware changed after the signing: refused by the release's BLAKE3, and never stored.
    let fw_file = out.join(release.values.iter().find(|v| v.name == "cam.tof.fw").unwrap().file_name());
    let mut tampered = fw.clone();
    tampered[1 << 12] ^= 1;
    std::fs::write(&fw_file, &tampered).unwrap();
    let mut d = Vault::default();
    assert_eq!(install::values(&mut d, &release, base, &Board::husky(), &mut Quiet), Err(Stop::Computer("cam.tof.fw: its BLAKE3 is not the release's".into())));
    assert_eq!(d.0.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["cam.tof.config"]);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_name_outside_the_allowlist_stops_the_publish() {
    let dir = scratch("outside");
    let values = dir.join("husky-values");
    std::fs::create_dir_all(&values).unwrap();
    std::fs::write(values.join("cam.tof.fw"), [1u8; 64]).unwrap();
    std::fs::write(values.join("fgtw.identity_seed"), [2u8; 32]).unwrap();
    let (ok, said) = make(&dir, &[("husky", &values)]);
    assert!(!ok, "{said}");
    assert!(said.contains("fgtw.identity_seed") && said.contains("not a board value's name"), "{said}");
    assert!(!dir.join("out/release.vsf").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_absent_or_empty_directory_is_a_release_as_before() {
    let dir = scratch("none");
    let empty = dir.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let (ok, said) = make(&dir, &[("husky", &dir.join("absent")), ("akita", &empty)]);
    assert!(ok, "{said}");
    assert!(said.contains("no board values for husky") && said.contains("no board values for akita") && said.contains("A#0 board values"), "{said}");
    let with_flag = Release::verify(&std::fs::read(dir.join("out/release.vsf")).unwrap(), &public()).unwrap();
    // And with no `--values` at all: the same release but for its stamp, no `value` section in either.
    let (ok, said) = make(&dir, &[]);
    assert!(ok, "{said}");
    let without = Release::verify(&std::fs::read(dir.join("out/release.vsf")).unwrap(), &public()).unwrap();
    assert!(with_flag.values.is_empty() && without.values.is_empty());
    assert_eq!(Release { made: 0, ..with_flag }, Release { made: 0, ..without.clone() });
    let mut d = Vault::default();
    assert_eq!(install::values(&mut d, &without, dir.join("out").to_str().unwrap(), &Board::husky(), &mut Quiet), Ok(0));
    assert!(d.0.is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}
