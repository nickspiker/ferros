//! The signed release manifest (docs/FLASHER.md "Distribution"): one VSF document, signed with the ferros key's three eggs (Ed25519, FN-DSA-512 in Spirix arithmetic, SLH-DSA; owner, 2026-12-17: "make sure the sig is not one egg"), naming every published file by its BLAKE3.
//! The tool fetches it first, checks every egg against the bundle it was built with (ferros_kist::update `signed_by`, the device's own rule), and checks every file it later downloads against the manifest's hash before writing anything.
//! Files live on the host under their own hash (`<base>/<blake3 hex>`), so a host can swap nothing without the manifest changing, and the manifest cannot change without the key.
//! The owner, 2026-11-24: hosted images are production builds only, with every Android path compiled out; the manifest's `channel` says which a release is.
//! Board values (docs/FLASHER.md "Board values", 2026-12-09): the files a driver reads from the vault that no production device can be handed (the laser ranger's firmware and buffers, `cam.tof.*`), one `value` section each (`board`, `name` the full vault name, `size`, `hash`), in the same signed document as everything else and hosted under their BLAKE3 as the artefacts are. A section of its own, not an artefact's role, so a tool or a kernel from before them reads the rest of the release as it always did. They come from a directory outside the repository at publish time (`values_dir`; publish.sh), never from the repository, and only under the scopes ferros_kist::system `VALUE_SCOPES` names.
//! Each board's base (owner, 2026-12-04, docs/FLASHER.md "The agreed road"): the one Android build ferros is validated against, named by Google's own download URL, the file's SHA-256 as Google publishes it, its size and its build id. The tool fetches that file from Google, never from us, and checks it before reading anything out of it (factory.rs).

use vsf::{VsfBuilder, VsfHeader, VsfSection, VsfType};

/// The keys a release must be signed with: the ferros key's three public halves, as the kernel pins them (ferros_kist::native `FERROS_BUNDLE`). The reason when this build pins none, and so takes no release.
pub fn ferros_bundle() -> Result<fgtw::pq::KeyBundle, String> {
    ferros_kist::native::ferros_bundle().ok_or_else(|| "this build pins no bundle for the ferros key (ferros_kist::native FERROS_BUNDLE is not set yet), so it takes no release".to_string())
}

/// A release's capsule as a production kernel takes it (ferros_kist::native; owner, 2026-12-04): masked code is stored and then sealed thru the door; native code is stored only when the ferros key signed it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capsule {
    Masked,
    /// The ferros key's signature verified over every byte, here as on the device (at the store thru the door and at every launch).
    Native,
}

/// What a release's capsule is, checked as a production kernel checks it; the reason when it would be refused there.
pub fn capsule_of(bytes: &[u8]) -> Result<Capsule, String> {
    use ferros_kist::native::{check, kind, Kind};
    match kind(bytes) {
        Kind::Masked => Ok(Capsule::Masked),
        Kind::Native => check(bytes, None, true).map(|_| Capsule::Native).map_err(String::from),
        Kind::Other => Err("not a capsule (no code section)".into()),
    }
}

/// Where people's releases are served (R2 bucket `ferros`, publish.sh `--upload`).
pub const HOST: &str = "https://get.ferros.org";

/// One file of a release's host by its name: `base` a URL, or a directory a staged release sits in (publish.sh's output, for a run against a release before it is published).
pub fn get(base: &str, name: &str) -> Result<Vec<u8>, String> {
    if base.starts_with("http://") || base.starts_with("https://") {
        let r = ureq::get(&format!("{base}/{name}")).call().map_err(|e| format!("{base}/{name}: {e}"))?;
        let mut b = Vec::new();
        std::io::Read::read_to_end(&mut r.into_reader(), &mut b).map_err(|e| format!("{base}/{name}: {e}"))?;
        Ok(b)
    } else {
        std::fs::read(std::path::Path::new(base).join(name)).map_err(|e| format!("{base}/{name}: {e}"))
    }
}

/// The release at `base`, checked against the ferros key.
pub fn fetch(base: &str) -> Result<Release, String> {
    Release::read(&get(base, "release.vsf")?)
}

/// One of the release's files, checked against its BLAKE3 before it is handed over.
pub fn file(base: &str, art: &Artefact) -> Result<Vec<u8>, String> {
    let b = get(base, &art.file_name())?;
    art.check(&b)?;
    Ok(b)
}

/// One of the release's board values, checked against its BLAKE3 before it is handed over.
pub fn value_file(base: &str, v: &Value) -> Result<Vec<u8>, String> {
    let b = get(base, &v.file_name())?;
    v.check(&b)?;
    Ok(b)
}

/// A board's values as the publisher keeps them (publish.sh: `/mnt/Harbor/Code/keys/<board>/board-values/` unless FERROS_FLASH_VALUES_<BOARD> names another): one file a value, the file's name the full vault name, in name order.
/// An absent directory, or an empty one, is a board with none (Ok and empty): the release is then as a release was before them.
/// Everything in the directory is a value or the publish stops, so nothing is left out by a slip of its name: a name outside ferros_kist::system `VALUE_SCOPES`, a directory, an empty file.
pub fn values_dir(dir: &std::path::Path) -> Result<Vec<(String, Vec<u8>)>, String> {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("{}: {e}", dir.display())),
    };
    let mut out = Vec::new();
    for e in entries {
        let e = e.map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = e.path();
        let name = e.file_name().into_string().map_err(|_| format!("{}: a file's name is not text", path.display()))?;
        if !ferros_kist::system::value_ok(&name) {
            return Err(format!("{}: not a board value's name (a vault name under one of: {}); every file here is a value, so move it out or name it right", path.display(), ferros_kist::system::VALUE_SCOPES.join(" ")));
        }
        if !path.is_file() {
            return Err(format!("{}: not a file", path.display()));
        }
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        if bytes.is_empty() {
            return Err(format!("{}: an empty file is no value", path.display()));
        }
        out.push((name, bytes));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

const RELEASE: &str = "release";
const ARTEFACT: &str = "artefact";
const BASE: &str = "base";
const VALUE: &str = "value";

/// What a published file is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// This tool's own executable for one platform (`platform` names it).
    Tool = 0,
    /// A board manifest (board.rs).
    Board = 1,
    /// The whole boot partition, footer included, flashed to both slots.
    Boot = 2,
    /// A shell process's signed capsule, stored into the vault at provisioning.
    Capsule = 3,
    /// The AVB public key blob for `fastboot flash avb_custom_key`, which the re-lock needs.
    AvbKey = 4,
    /// The ferros mark as analytic VSF shapes (logo.vsf): the installer draws it from here, never from a copy baked into its executable.
    Logo = 5,
    /// The board's top-level `vbmeta` re-signed with the ferros AVB key for the board's base build (tools/mkimg `avb-sign`): flashed in place of Google's, so a locked bootloader verifies ferros's boot. Without one the tool refuses the lock.
    Vbmeta = 6,
}

impl Role {
    fn from_u64(v: u64) -> Option<Role> {
        [
            Role::Tool,
            Role::Board,
            Role::Boot,
            Role::Capsule,
            Role::AvbKey,
            Role::Logo,
            Role::Vbmeta,
        ]
        .into_iter()
        .find(|r| *r as u64 == v)
    }
}

/// One published file.
#[derive(Clone, Debug, PartialEq)]
pub struct Artefact {
    pub role: Role,
    /// Its name in words of the build (`ferros-flash.exe`, `boot`, `vault`): shown to the person and in the log, never used to find it.
    pub name: String,
    /// The board it is for (empty for the tool and anything any board takes).
    pub board: String,
    /// The tool's platform (`windows-x86_64`, `linux-x86_64`, `macos-arm64`); empty otherwise.
    pub platform: String,
    pub size: u64,
    pub blake3: [u8; 32],
    /// The ferros commit the file was built at (git SHA-1, 20 bytes, `hs` as the release's own `commit`), when the publisher names it: a boot image's is the commit its kernel stamps (kernel build.rs) and its door reports, so a device running exactly this image is told apart from one behind it (update.rs `standing`); the release's own commit is the tools', which a publish of new tools moves past an image built earlier.
    /// None for a file the publisher named none for, and in a release published before the field.
    pub built: Option<[u8; 20]>,
}

impl Artefact {
    /// The file's name on the host: its BLAKE3 in hex.
    pub fn file_name(&self) -> String {
        self.blake3.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Whether `bytes` are this file.
    pub fn check(&self, bytes: &[u8]) -> Result<(), String> {
        if bytes.len() as u64 != self.size {
            return Err(format!(
                "{}: A#{} bytes, the release says A#{}",
                self.name,
                bytes.len(),
                self.size
            ));
        }
        if blake3::hash(bytes).as_bytes() != &self.blake3 {
            return Err(format!("{}: its BLAKE3 is not the release's", self.name));
        }
        Ok(())
    }
}

/// One board value (module docs): a file a driver reads from the vault, carried by the release.
#[derive(Clone, Debug, PartialEq)]
pub struct Value {
    /// The board it is for (empty for one every board takes).
    pub board: String,
    /// Its full vault name (`cam.tof.fw`), under one of ferros_kist::system `VALUE_SCOPES`, or one of its `VALUE_NAMES` whole (`zones`).
    pub name: String,
    pub size: u64,
    pub blake3: [u8; 32],
}

impl Value {
    /// The value of `bytes` under `name` for `board`.
    pub fn of(board: &str, name: &str, bytes: &[u8]) -> Value {
        Value { board: board.to_string(), name: name.to_string(), size: bytes.len() as u64, blake3: *blake3::hash(bytes).as_bytes() }
    }

    /// The file's name on the host: its BLAKE3 in hex.
    pub fn file_name(&self) -> String {
        self.blake3.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Whether `bytes` are this value.
    pub fn check(&self, bytes: &[u8]) -> Result<(), String> {
        if bytes.len() as u64 != self.size {
            return Err(format!("{}: A#{} bytes, the release says A#{}", self.name, bytes.len(), self.size));
        }
        if blake3::hash(bytes).as_bytes() != &self.blake3 {
            return Err(format!("{}: its BLAKE3 is not the release's", self.name));
        }
        Ok(())
    }
}

/// A board's base: Google's factory image of the build ferros is validated against on that board, fetched from Google's own URL and checked by Google's own SHA-256.
#[derive(Clone, Debug, PartialEq)]
pub struct Base {
    pub board: String,
    /// Google's build id, lower case as in its file names (`cp2a.260805.005`); a device's `ro.build.id` is the same in upper case.
    pub build: String,
    /// Google's download URL (developers.google.com/android/images), never one of ours.
    pub url: String,
    /// The file's SHA-256, as Google's page lists it.
    pub sha256: [u8; 32],
    pub size: u64,
}

impl Base {
    /// Whether a device's `ro.build.id` is this build.
    pub fn is_build(&self, build_id: &str) -> bool {
        build_id.trim().eq_ignore_ascii_case(&self.build)
    }
}

/// A release: which channel, when, from which commit, its files, and each board's base.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    /// `production` (the only channel hosted for people, owner 2026-11-24) or `development`.
    pub channel: String,
    pub made: i64,
    /// The ferros commit it was built from (git SHA-1, 20 bytes).
    pub commit: [u8; 20],
    /// The release's number, counted from zero, one more each publish (the owner, 2026-12-06: "a number, no release names"): the version a person is shown, in the house form and its dozenal name (update.rs `version`).
    /// None in a release published before the field (2026-12-05's).
    pub ordinal: Option<u64>,
    pub artefacts: Vec<Artefact>,
    pub bases: Vec<Base>,
    /// The board values (module docs); empty in a release with none, and in one published before them.
    pub values: Vec<Value>,
}

fn a(s: &str) -> VsfType {
    VsfType::a(vsf::types::Ascii::new(s).expect("release names are ASCII"))
}

impl Release {
    /// The unsigned document, with the signer's Ed25519 key in the header and a zeroed slot for each of the release's eggs (`vsf::verification::sign_file_with` fills them).
    pub fn document(&self, signer: &[u8; 32]) -> Result<Vec<u8>, String> {
        let mut s = VsfSection::new(RELEASE);
        s.add_field("channel", a(&self.channel));
        s.add_field("commit", VsfType::hs(self.commit.to_vec()));
        if let Some(n) = self.ordinal {
            s.set_uint("ordinal", n);
        }
        let mut b = VsfBuilder::new()
            .creation_time_oscillations(self.made)
            .add_section_direct(s)
            .signed_only_eggs(VsfType::ke(signer.to_vec()), &fgtw::pq::reserve_eggs(ferros_kist::update::RELEASE_MASK));
        for f in &self.artefacts {
            let mut s = VsfSection::new(ARTEFACT);
            s.set_uint("role", f.role as u64);
            s.add_field("name", a(&f.name));
            if !f.board.is_empty() {
                s.add_field("board", a(&f.board));
            }
            if !f.platform.is_empty() {
                s.add_field("platform", a(&f.platform));
            }
            s.set_uint("size", f.size);
            s.add_field("hash", VsfType::hb(f.blake3.to_vec()));
            if let Some(c) = f.built {
                s.add_field("built", VsfType::hs(c.to_vec()));
            }
            b = b.add_section_direct(s);
        }
        for base in &self.bases {
            let mut s = VsfSection::new(BASE);
            s.add_field("board", a(&base.board));
            s.add_field("build", a(&base.build));
            s.add_field("url", a(&base.url));
            s.add_field("sha256", VsfType::hs(base.sha256.to_vec()));
            s.set_uint("size", base.size);
            b = b.add_section_direct(s);
        }
        for v in &self.values {
            if !ferros_kist::system::value_ok(&v.name) {
                return Err(format!("{}: not a board value's name (a vault name under one of: {})", v.name, ferros_kist::system::VALUE_SCOPES.join(" ")));
            }
            let mut s = VsfSection::new(VALUE);
            if !v.board.is_empty() {
                s.add_field("board", a(&v.board));
            }
            s.add_field("name", a(&v.name));
            s.set_uint("size", v.size);
            s.add_field("hash", VsfType::hb(v.blake3.to_vec()));
            b = b.add_section_direct(s);
        }
        b.build()
    }

    /// The signed document, every egg of `signer`'s (the publisher's side; the seed comes from keys/, never from this repo).
    /// Checked here as a reader checks it before it is handed back: a signer whose eggs its own bundle does not pass publishes nothing.
    #[cfg(feature = "publish")]
    pub fn sign(&self, signer: &crate::eggs::Signer) -> Result<Vec<u8>, String> {
        let doc = vsf::verification::sign_file_with(self.document(&signer.public())?, |hash| signer.eggs(hash))?;
        ferros_kist::update::signed_by(&doc, &signer.bundle()).map_err(|e| format!("the release just signed does not pass its own check: {e}"))?;
        Ok(doc)
    }

    /// A release read from its document, only if it passes the ferros key's bundle ([`ferros_bundle`]).
    pub fn read(doc: &[u8]) -> Result<Release, String> {
        Release::verify(doc, &ferros_bundle()?)
    }

    /// A release read from its document, only if it carries every egg of `bundle`'s and each holds (ferros_kist::update `signed_by`, the rule the device applies).
    pub fn verify(doc: &[u8], bundle: &fgtw::pq::KeyBundle) -> Result<Release, String> {
        ferros_kist::update::signed_by(doc, bundle)?;
        let (h, end) = VsfHeader::decode_strict(doc)?;
        let sections = h.sections(doc, end)?;
        let r = sections
            .iter()
            .find(|s| s.name == RELEASE)
            .ok_or("no release section")?;
        let commit: [u8; 20] = r
            .bytes("commit")
            .and_then(|b| b.try_into().ok())
            .ok_or("release: no 20-byte `commit`")?;
        let artefacts = sections
            .iter()
            .filter(|s| s.name == ARTEFACT)
            .map(|s| {
                Ok(Artefact {
                    role: s
                        .uint("role")
                        .and_then(Role::from_u64)
                        .ok_or("artefact: no `role`")?,
                    name: s.text("name").ok_or("artefact: no `name`")?.to_string(),
                    board: s.text("board").unwrap_or("").to_string(),
                    platform: s.text("platform").unwrap_or("").to_string(),
                    size: s.uint("size").ok_or("artefact: no `size`")?,
                    blake3: s.bytes32("hash").ok_or("artefact: no 32-byte `hash`")?,
                    built: match s.get_field("built").and_then(|f| f.values.first()) {
                        None => None,
                        Some(VsfType::hs(b)) if b.len() == 20 => Some(<[u8; 20]>::try_from(&b[..]).unwrap()),
                        Some(_) => return Err("artefact: `built` is not a 20-byte commit (`hs`)".to_string()),
                    },
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let bases = sections
            .iter()
            .filter(|s| s.name == BASE)
            .map(|s| {
                let sha256 = match s.get_field("sha256").and_then(|f| f.values.first()) {
                    Some(VsfType::hs(b)) if b.len() == 32 => <[u8; 32]>::try_from(&b[..]).unwrap(),
                    _ => return Err("base: no 32-byte SHA-256 (`hs`) `sha256`".to_string()),
                };
                Ok(Base {
                    board: s.text("board").ok_or("base: no `board`")?.to_string(),
                    build: s.text("build").ok_or("base: no `build`")?.to_string(),
                    url: s.text("url").ok_or("base: no `url`")?.to_string(),
                    sha256,
                    size: s.uint("size").ok_or("base: no `size`")?,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let values = sections
            .iter()
            .filter(|s| s.name == VALUE)
            .map(|s| {
                let name = s.text("name").ok_or("value: no `name`")?;
                // The allowlist, here as on the device (ferros_kist::update `release_for`): a release naming a value outside it is refused whole.
                if !ferros_kist::system::value_ok(name) {
                    return Err(format!("value: {name} is outside the scopes a release may write ({})", ferros_kist::system::VALUE_SCOPES.join(" ")));
                }
                Ok(Value { board: s.text("board").unwrap_or("").to_string(), name: name.to_string(), size: s.uint("size").ok_or("value: no `size`")?, blake3: s.bytes32("hash").ok_or("value: no 32-byte `hash`")? })
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(Release {
            channel: r
                .text("channel")
                .ok_or("release: no `channel`")?
                .to_string(),
            made: h
                .creation_time
                .as_ref()
                .and_then(|v| v.as_eagle())
                .unwrap_or(0),
            commit,
            ordinal: r.uint("ordinal"),
            artefacts,
            bases,
            values,
        })
    }

    /// The release's values for `board` (its own and every board's), in the release's order.
    pub fn values_for<'a>(&'a self, board: &'a str) -> impl Iterator<Item = &'a Value> {
        self.values.iter().filter(move |v| v.board == board || v.board.is_empty())
    }

    /// The board's base, when the release names one.
    pub fn base(&self, board: &str) -> Option<&Base> {
        self.bases.iter().find(|b| b.board == board)
    }

    /// The release's file of `role` for `board` (and `platform`, for the tool), when it has one.
    pub fn find(&self, role: Role, board: &str, platform: &str) -> Option<&Artefact> {
        self.artefacts
            .iter()
            .find(|f| f.role == role && f.board == board && f.platform == platform)
    }
}

#[cfg(all(test, feature = "publish"))]
mod tests {
    use super::*;

    fn sample() -> Release {
        let boot = vec![7u8; 1 << 12];
        Release {
            channel: "production".into(),
            made: vsf::eagle_time_oscillations(),
            commit: [0xAB; 20],
            ordinal: Some(0),
            artefacts: vec![
                Artefact {
                    role: Role::Boot,
                    name: "boot".into(),
                    board: "akita".into(),
                    platform: String::new(),
                    size: boot.len() as u64,
                    blake3: *blake3::hash(&boot).as_bytes(),
                    built: Some([0x10; 20]),
                },
                Artefact {
                    role: Role::Tool,
                    name: "ferros-flash.exe".into(),
                    board: String::new(),
                    platform: "windows-x86_64".into(),
                    size: 3,
                    blake3: *blake3::hash(b"exe").as_bytes(),
                    built: None,
                },
            ],
            bases: vec![Base {
                board: "akita".into(),
                build: "cp2a.260805.005".into(),
                url: "https://dl.google.com/dl/android/aosp/akita-cp2a.260805.005-factory-b143bf41.zip".into(),
                sha256: [0xB1; 32],
                size: 3_960_523_466,
            }],
            values: vec![],
        }
    }

    /// A test key's signer and its public bundle, as the ferros key has them.
    fn keys() -> (crate::eggs::Signer, fgtw::pq::KeyBundle) {
        let signer = crate::eggs::Signer::derive(&[42u8; 32], "FERROS_FLASH_RELEASE_TEST");
        let bundle = signer.bundle();
        (signer, bundle)
    }

    /// The kernel's own value (2026-12-17): the time zones named for every board, signed and read back, and found for each board.
    #[test]
    fn the_time_zones_go_to_every_board() {
        let (seed, public) = keys();
        let r = Release { values: vec![Value::of("", "zones", b"made-up zones")], ..sample() };
        let back = Release::verify(&r.sign(&seed).unwrap(), &public).unwrap();
        for board in ["husky", "akita", "komodo"] {
            assert_eq!(back.values_for(board).map(|v| v.name.as_str()).collect::<Vec<_>>(), ["zones"], "{board}");
        }
    }

    /// Board values with made-up bytes: signed and read back; each held to its BLAKE3; another board's left out; a changed hash in the document breaks the signature.
    #[test]
    fn board_values_signed_round_trip() {
        let (seed, public) = keys();
        let (fw, config) = (vec![0x5Au8; 86016], vec![0xC3u8; 972]);
        let r = Release { values: vec![Value::of("husky", "cam.tof.fw", &fw), Value::of("husky", "cam.tof.config", &config), Value::of("akita", "cam.leshen.init", b"akita's"), Value::of("", "cam.frame", b"every board's")], ..sample() };
        let doc = r.sign(&seed).unwrap();
        let back = Release::verify(&doc, &public).unwrap();
        assert_eq!(back, r);
        let names: Vec<&str> = back.values_for("husky").map(|v| v.name.as_str()).collect();
        assert_eq!(names, ["cam.tof.fw", "cam.tof.config", "cam.frame"]);
        let v = back.values_for("husky").next().unwrap();
        assert!(v.check(&fw).is_ok());
        let mut tampered = fw.clone();
        tampered[7] ^= 1;
        assert_eq!(v.check(&tampered), Err("cam.tof.fw: its BLAKE3 is not the release's".to_string()));
        assert!(v.check(&fw[..100]).is_err());
        // The device reads the same document the same way (ferros_kist::update): the same names, lengths and hashes.
        let boot = vec![7u8; 1 << 12];
        let mut with_boot = r.clone();
        with_boot.artefacts.push(Artefact { role: Role::Boot, name: "boot".into(), board: "husky".into(), platform: String::new(), size: boot.len() as u64, blake3: *blake3::hash(&boot).as_bytes(), built: Some([0x10; 20]) });
        with_boot.artefacts.push(Artefact { role: Role::Capsule, name: "camera".into(), board: "husky".into(), platform: String::new(), size: 3, blake3: [9; 32], built: None });
        let o = ferros_kist::update::release_for(&with_boot.sign(&seed).unwrap(), "husky", true, &public).unwrap();
        assert_eq!(o.values.iter().map(|v| (v.name.as_str(), v.size, v.blake3)).collect::<Vec<_>>(), back.values_for("husky").map(|v| (v.name.as_str(), v.size, v.blake3)).collect::<Vec<_>>());
        // A release with none reads back with none.
        assert!(Release::verify(&sample().sign(&seed).unwrap(), &public).unwrap().values.is_empty());
    }

    /// A name outside the allowlist never gets into a release, and a release that carries one anyway (signed by hand) is refused whole when read.
    #[test]
    fn a_value_outside_the_allowlist_is_refused() {
        let (seed, public) = keys();
        for name in ["fgtw.identity_seed", "kists.list", "init", "wifi.cred", "cam.", "cam.Tof"] {
            let r = Release { values: vec![Value::of("husky", name, b"x")], ..sample() };
            assert!(r.sign(&seed).unwrap_err().contains("not a board value's name"), "{name}");
        }
        // The document made around `document`'s own check, as a signer of another tool might make it.
        let mut s = VsfSection::new(VALUE);
        s.add_field("board", a("husky"));
        s.add_field("name", a("fgtw.identity_seed"));
        s.set_uint("size", 1);
        s.add_field("hash", VsfType::hb(blake3::hash(b"x").as_bytes().to_vec()));
        let mut rel = VsfSection::new(RELEASE);
        rel.add_field("channel", a("production"));
        rel.add_field("commit", VsfType::hs(vec![0xAB; 20]));
        let doc = VsfBuilder::new().add_section_direct(rel).signed_only_eggs(VsfType::ke(seed.public().to_vec()), &fgtw::pq::reserve_eggs(ferros_kist::update::RELEASE_MASK)).add_section_direct(s).build().unwrap();
        let doc = vsf::verification::sign_file_with(doc, |hash| seed.eggs(hash)).unwrap();
        let e = Release::verify(&doc, &public).unwrap_err();
        assert!(e.contains("fgtw.identity_seed is outside the scopes a release may write"), "{e}");
    }

    /// The publisher's directory: one file a value, its name the vault name, in name order; an absent or empty directory is none; anything that is not a value stops the publish.
    #[test]
    fn the_values_directory() {
        let dir = std::env::temp_dir().join(format!("ferros-flash-test-values-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(values_dir(&dir), Ok(vec![]));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(values_dir(&dir), Ok(vec![]));
        std::fs::write(dir.join("cam.tof.xtalk"), [3u8; 776]).unwrap();
        std::fs::write(dir.join("cam.tof.fw"), [1u8; 86016]).unwrap();
        let v = values_dir(&dir).unwrap();
        assert_eq!(v.iter().map(|(n, b)| (n.as_str(), b.len())).collect::<Vec<_>>(), [("cam.tof.fw", 86016), ("cam.tof.xtalk", 776)]);
        std::fs::write(dir.join("LICENSE"), b"a notice").unwrap();
        assert!(values_dir(&dir).unwrap_err().contains("not a board value's name"));
        std::fs::remove_file(dir.join("LICENSE")).unwrap();
        std::fs::write(dir.join("cam.tof.nvm"), b"").unwrap();
        assert!(values_dir(&dir).unwrap_err().contains("an empty file is no value"));
        std::fs::remove_file(dir.join("cam.tof.nvm")).unwrap();
        std::fs::create_dir(dir.join("cam.dir")).unwrap();
        assert!(values_dir(&dir).unwrap_err().contains("not a file"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn signed_round_trip() {
        let (seed, public) = keys();
        let r = sample();
        let doc = r.sign(&seed).unwrap();
        let back = Release::verify(&doc, &public).unwrap();
        assert_eq!(back, r);
        assert!(back
            .find(Role::Boot, "akita", "")
            .unwrap()
            .check(&[7u8; 1 << 12])
            .is_ok());
        assert!(back
            .find(Role::Boot, "akita", "")
            .unwrap()
            .check(&[8u8; 1 << 12])
            .is_err());
        assert!(back.find(Role::Boot, "husky", "").is_none());
        // The boot image's commit, typed, apart from the release's own; a file named with none reads none.
        assert_eq!(back.find(Role::Boot, "akita", "").unwrap().built, Some([0x10; 20]));
        assert_eq!(back.find(Role::Tool, "", "windows-x86_64").unwrap().built, None);
        let base = back.base("akita").unwrap();
        assert!(base.is_build("CP2A.260805.005"));
        assert!(!base.is_build("CP3A.261005.005"));
        assert!(back.base("husky").is_none());
    }

    #[test]
    fn another_key_or_a_changed_byte_is_refused() {
        let (seed, public) = keys();
        let doc = sample().sign(&seed).unwrap();
        // The ferros key's own bundle (or none pinned): a test key's release is never taken.
        assert!(Release::read(&doc).is_err());
        // A changed byte anywhere past the header (an artefact's hash, say) breaks the signature.
        let mut bad = doc.clone();
        let last = bad.len() - 2;
        bad[last] ^= 1;
        assert!(Release::verify(&bad, &public).is_err());
    }
}
