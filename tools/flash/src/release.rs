//! The signed release manifest (docs/FLASHER.md "Distribution"): one VSF document, Ed25519-signed with the ferros key, naming every published file by its BLAKE3.
//! The tool fetches it first, checks the signature against the key it was built with, and checks every file it later downloads against the manifest's hash before writing anything.
//! Files live on the host under their own hash (`<base>/<blake3 hex>`), so a host can swap nothing without the manifest changing, and the manifest cannot change without the key.
//! The owner, 2026-11-24: hosted images are production builds only, with every Android path compiled out; the manifest's `channel` says which a release is.
//! Each board's base (owner, 2026-12-04, docs/FLASHER.md "The agreed road"): the one Android build ferros is validated against, named by Google's own download URL, the file's SHA-256 as Google publishes it, its size and its build id. The tool fetches that file from Google, never from us, and checks it before reading anything out of it (factory.rs).

use vsf::{VsfBuilder, VsfHeader, VsfSection, VsfType};

/// The key a release must be signed with: the ferros key (keys/ferros.pub), the one the kernel pins for native capsules (ferros_kist::native `FERROS_KEY`).
pub const FERROS_PUB: [u8; 32] = ferros_kist::native::FERROS_KEY;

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
    Release::verify(&get(base, "release.vsf")?, &FERROS_PUB)
}

/// One of the release's files, checked against its BLAKE3 before it is handed over.
pub fn file(base: &str, art: &Artefact) -> Result<Vec<u8>, String> {
    let b = get(base, &art.file_name())?;
    art.check(&b)?;
    Ok(b)
}

const RELEASE: &str = "release";
const ARTEFACT: &str = "artefact";
const BASE: &str = "base";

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
}

fn a(s: &str) -> VsfType {
    VsfType::a(vsf::types::Ascii::new(s).expect("release names are ASCII"))
}

impl Release {
    /// The unsigned document, with the signer's key in the header and its signature slot zeroed for `sign_file`.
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
            .signature_ed25519(*signer, [0; 64]);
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
        b.build()
    }

    /// The signed document (the publisher's side; the seed comes from keys/, never from this repo).
    #[cfg(feature = "publish")]
    pub fn sign(&self, seed: &[u8; 32]) -> Result<Vec<u8>, String> {
        let public = ed25519_dalek::SigningKey::from_bytes(seed)
            .verifying_key()
            .to_bytes();
        vsf::verification::sign_file(self.document(&public)?, seed)
    }

    /// A release read from its document, only if it is signed by `key` and the signature holds.
    pub fn verify(doc: &[u8], key: &[u8; 32]) -> Result<Release, String> {
        let (h, end) = VsfHeader::decode_strict(doc)?;
        match &h.signer_pubkey {
            Some(VsfType::ke(k)) if k.as_slice() == key => {}
            Some(_) => return Err("the release is signed by another key".into()),
            None => return Err("the release is not signed".into()),
        }
        if !vsf::verification::verify_file_signature(doc)? {
            return Err("the release's signature does not hold".into());
        }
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
        })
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
        }
    }

    #[test]
    fn signed_round_trip() {
        let seed = [42u8; 32];
        let public = ed25519_dalek::SigningKey::from_bytes(&seed)
            .verifying_key()
            .to_bytes();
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
        let seed = [42u8; 32];
        let public = ed25519_dalek::SigningKey::from_bytes(&seed)
            .verifying_key()
            .to_bytes();
        let doc = sample().sign(&seed).unwrap();
        assert!(Release::verify(&doc, &FERROS_PUB).is_err());
        // A changed byte anywhere past the header (an artefact's hash, say) breaks the signature.
        let mut bad = doc.clone();
        let last = bad.len() - 2;
        bad[last] ^= 1;
        assert!(Release::verify(&bad, &public).is_err());
    }
}
