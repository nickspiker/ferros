//! The update station (docs/FLASHER.md "Updating while locked" (a); the owner, 2026-12-06: "Updates with the locked bootloader, we got that handled? OTA would be nice"): a release's boot image handed to a device running ferros thru its door, whose kernel checks it, asks its person to approve on the attest screen, writes the boot slot not running, reads it back and switches to it. The window calls it later; ferros-bridge's `update` speaks the same door ops.
//!
//! Checked here first exactly as the kernel checks it (ferros_kist::update: the release against the ferros key, the board's boot image against the release, its AVB footer read), so a wrong file stops before 64 MiB cross the cable; the device checks it all again and more (the running slot, the rollback index against the running image's, devinfo), and only the device's check counts.
//! Nothing here writes anything on the device: the write follows the person's approve there, and the restart into it is a reboot the caller asks after (`Door::reboot`).

use crate::door::{phase, Door, DoorError, UpdateState};
use crate::release::{self, Role};

/// The bytes one piece carries (ferros-link `door::UPDATE_PIECE`).
pub const PIECE: usize = 1 << 20;

/// Why the station stopped.
#[derive(Clone, Debug, PartialEq)]
pub enum Stop {
    /// Refused on this computer before anything was sent: the release or the image is not what the device would take.
    Here(String),
    /// The device refused: its words.
    Device(String),
    /// The door failed.
    Door(DoorError),
}

impl core::fmt::Display for Stop {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        match self {
            Stop::Here(s) => write!(f, "not sent: {s}"),
            Stop::Device(s) => write!(f, "the device refused the update: {s}"),
            Stop::Door(DoorError::Said(s)) => write!(f, "the door: {s}"),
            Stop::Door(DoorError::Silent(n)) => write!(f, "the device did not answer thru its door in A#{n} s"),
        }
    }
}

impl From<DoorError> for Stop {
    fn from(e: DoorError) -> Stop {
        Stop::Door(e)
    }
}

/// The release and the board's boot image from a release host (a URL, or a staged directory as publish.sh leaves one): the document checked against the ferros key, the image against the document's BLAKE3.
pub fn fetch(base: &str, board: &str) -> Result<(Vec<u8>, Vec<u8>), String> {
    let doc = release::get(base, "release.vsf")?;
    let r = release::Release::verify(&doc, &release::FERROS_PUB)?;
    let a = r.find(Role::Boot, board, "").ok_or_else(|| format!("the release has no boot image for {board}"))?;
    let image = release::file(base, a)?;
    Ok((doc, image))
}

/// The release and its boot image handed to the device behind `door` (running ferros, on `board`): checked here, offered, sent a piece at a time (`progress(bytes sent, bytes in all)`), the device's check read, then its approve asked on the attest screen.
/// The state after the ask: READY, the approve waiting on the device; the person types their handle there, and the device writes, reads back and switches (`status` reads how it went).
pub fn send(door: &mut dyn Door, doc: &[u8], image: &[u8], board: &str, progress: &mut dyn FnMut(u64, u64)) -> Result<UpdateState, Stop> {
    send_for(door, doc, image, board, progress, &release::FERROS_PUB)
}

/// `send` with `key` as the one trusted here (the tests stand a key of their own in for the ferros key).
fn send_for(door: &mut dyn Door, doc: &[u8], image: &[u8], board: &str, progress: &mut dyn FnMut(u64, u64), key: &[u8; 32]) -> Result<UpdateState, Stop> {
    let o = ferros_kist::update::release_for(doc, board, false, key).map_err(|e| Stop::Here(e.into()))?;
    if image.len() as u64 != o.size || blake3::hash(image).as_bytes() != &o.blake3 {
        return Err(Stop::Here("the image is not the release's boot image for this board (its length or its BLAKE3)".into()));
    }
    ferros_kist::update::image_rollback(image).map_err(|e| Stop::Here(format!("the image's AVB footer: {e}")))?;
    door.update_offer(doc)?;
    let mut at = 0u64;
    for piece in image.chunks(PIECE) {
        let held = door.update_piece(at, piece)?;
        if held != at + piece.len() as u64 {
            return Err(Stop::Device(format!("the device holds A#{held} bytes after a piece ending at A#{}", at + piece.len() as u64)));
        }
        at = held;
        progress(at, o.size);
    }
    let st = door.update_state()?;
    match st.phase {
        phase::READY => {}
        phase::REFUSED => return Err(Stop::Device(st.words)),
        p => return Err(Stop::Device(format!("its update is at phase A#{p} after the last piece, not checked ({})", st.words))),
    }
    door.update_ask().map_err(|e| match e {
        DoorError::Said(s) => Stop::Device(s),
        e => Stop::Door(e),
    })?;
    Ok(door.update_state()?)
}

/// The update's state as the device holds it now (after the person's approve there: WRITING, DONE or REFUSED).
pub fn status(door: &mut dyn Door) -> Result<UpdateState, Stop> {
    Ok(door.update_state()?)
}

/// A state in words for the person and the log: the phase, the commits, the device's own words.
pub fn words(st: &UpdateState) -> String {
    let c = |c: &[u8; 20]| if c == &[0; 20] { "not named".to_string() } else { format!("G#{:02X}{:02X}{:02X}{:02X}", c[0], c[1], c[2], c[3]) };
    let what = match st.phase {
        phase::NONE => "nothing offered",
        phase::STAGING => "taking the image",
        phase::CHECKING => "checking the image",
        phase::READY => "checked; approve it on the device's attest screen (type your handle there)",
        phase::WRITING => "approved; writing the other slot",
        phase::DONE => "written and switched to; restart the device to start it",
        phase::REFUSED => "refused",
        _ => "a phase this tool does not know",
    };
    let slot = match st.booted {
        0 => "a",
        1 => "b",
        _ => "not known",
    };
    format!("update: {what}; the release {}, the device runs {} from slot {slot}{}{}", c(&st.release), c(&st.running), if st.words.is_empty() { "" } else { "; the device says: " }, st.words)
}

#[cfg(all(test, feature = "publish"))]
mod tests {
    use super::*;
    use crate::door::{DoorState, GptEnds, Process};
    use crate::release::{Artefact, Release};

    const SEED: [u8; 32] = [21; 32];

    fn key() -> [u8; 32] {
        ed25519_dalek::SigningKey::from_bytes(&SEED).verifying_key().to_bytes()
    }

    /// A boot partition image as avb-footer lays one out: `blocks` 4 KiB blocks, a vbmeta two blocks from the end (rollback index 7, location 1), the footer in the last 64 bytes.
    fn image(blocks: usize) -> Vec<u8> {
        let mut img: Vec<u8> = (0..blocks << 12).map(|i| (i * 13 % 251) as u8).collect();
        let off = (blocks - 2) << 12;
        img[off..off + 256].fill(0);
        img[off..off + 4].copy_from_slice(b"AVB0");
        img[off + 112..off + 120].copy_from_slice(&7u64.to_be_bytes());
        img[off + 124..off + 128].copy_from_slice(&1u32.to_be_bytes());
        let n = img.len();
        img[n - 64..].fill(0);
        img[n - 64..n - 60].copy_from_slice(b"AVBf");
        img[n - 44..n - 36].copy_from_slice(&(off as u64).to_be_bytes());
        img[n - 36..n - 28].copy_from_slice(&256u64.to_be_bytes());
        img
    }

    /// The release as publish.sh signs one (release.rs), naming `image` as husky's boot image: the published shape the kernel reads.
    fn release_doc(image: &[u8], seed: &[u8; 32]) -> Vec<u8> {
        Release {
            channel: "production".into(),
            made: vsf::eagle_time_oscillations(),
            commit: [0x5A; 20],
            artefacts: vec![Artefact { role: Role::Boot, name: "boot".into(), board: "husky".into(), platform: String::new(), size: image.len() as u64, blake3: *blake3::hash(image).as_bytes() }],
            bases: vec![],
        }
        .sign(seed)
        .unwrap()
    }

    /// A device's update door made of memory, as the kernel's update.rs answers: the release checked against the test key, the pieces in order, the check when whole (its BLAKE3; `refuse` stands for a check the device fails, the rollback index say), the ask only when checked.
    #[derive(Default)]
    struct Dev {
        offered: bool,
        size: u64,
        hash: [u8; 32],
        image: Vec<u8>,
        phase: u8,
        words: String,
        asked: bool,
        refuse: Option<String>,
        pieces: u32,
    }

    impl Door for Dev {
        fn state(&mut self) -> Result<DoorState, DoorError> {
            Ok(DoorState { open: false, words: "shut: installed".into(), ..Default::default() })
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
        fn put(&mut self, _: &str, _: &[u8]) -> Result<(), DoorError> {
            Err("not here".into())
        }
        fn get(&mut self, _: &str) -> Result<Option<Vec<u8>>, DoorError> {
            Err("not here".into())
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
        fn update_offer(&mut self, doc: &[u8]) -> Result<String, DoorError> {
            let o = ferros_kist::update::release_for(doc, "husky", true, &key()).map_err(|e| DoorError::Said(format!("refused: {e}")))?;
            *self = Dev { offered: true, size: o.size, hash: o.blake3, phase: phase::STAGING, refuse: self.refuse.take(), ..Default::default() };
            Ok("staging".into())
        }
        fn update_piece(&mut self, at: u64, bytes: &[u8]) -> Result<u64, DoorError> {
            if self.phase != phase::STAGING || at != self.image.len() as u64 || at + bytes.len() as u64 > self.size {
                return Err("refused: a piece out of order".into());
            }
            self.image.extend_from_slice(bytes);
            self.pieces += 1;
            if self.image.len() as u64 == self.size {
                (self.phase, self.words) = match (&self.refuse, blake3::hash(&self.image).as_bytes() == &self.hash) {
                    (Some(why), _) => (phase::REFUSED, why.clone()),
                    (None, false) => (phase::REFUSED, "the image's BLAKE3 is not the release's".into()),
                    (None, true) => (phase::READY, "checked".into()),
                };
            }
            Ok(self.image.len() as u64)
        }
        fn update_ask(&mut self) -> Result<String, DoorError> {
            if self.phase != phase::READY {
                return Err("refused: no checked update waits for an approve".into());
            }
            self.asked = true;
            Ok("asked".into())
        }
        fn update_state(&mut self) -> Result<UpdateState, DoorError> {
            Ok(UpdateState { phase: self.phase, got: self.image.len() as u64, size: self.size, release: [0x5A; 20], running: [0x11; 20], arg: 0, booted: 0, image: self.hash, words: self.words.clone() })
        }
    }

    /// A release and its image go thru: offered, a piece a MiB (the last one short), the device's check READY, the approve asked; the progress ends at the image's length.
    #[test]
    fn sent_checked_and_asked() {
        let img = image((PIECE >> 12) * 2 + 3);
        let doc = release_doc(&img, &SEED);
        let mut d = Dev::default();
        let mut last = (0, 0);
        let st = send_for(&mut d, &doc, &img, "husky", &mut |a, b| last = (a, b), &key()).unwrap();
        assert_eq!(st.phase, phase::READY);
        assert!(d.asked);
        assert_eq!(d.pieces, 3);
        assert_eq!(last, (img.len() as u64, img.len() as u64));
        assert!(words(&st).contains("approve it on the device"), "{}", words(&st));
        assert!(words(&st).contains("G#5A5A5A5A") && words(&st).contains("from slot a"), "{}", words(&st));
    }

    /// Refused on this computer, nothing offered: an image not the release's, an image with no AVB footer, a release another key signed, a board the release has no image for.
    #[test]
    fn refused_here() {
        let img = image(4);
        let doc = release_doc(&img, &SEED);
        let mut changed = img.clone();
        changed[9] ^= 1;
        let mut d = Dev::default();
        assert!(matches!(send_for(&mut d, &doc, &changed, "husky", &mut |_, _| {}, &key()), Err(Stop::Here(s)) if s.contains("not the release's boot image")));
        let mut bare = img.clone();
        let n = bare.len();
        bare[n - 64] = 0;
        let bare_doc = release_doc(&bare, &SEED);
        assert!(matches!(send_for(&mut d, &bare_doc, &bare, "husky", &mut |_, _| {}, &key()), Err(Stop::Here(s)) if s.contains("AVB footer")));
        let other = release_doc(&img, &[22; 32]);
        assert!(matches!(send_for(&mut d, &other, &img, "husky", &mut |_, _| {}, &key()), Err(Stop::Here(s)) if s.contains("another key")));
        assert!(matches!(send_for(&mut d, &doc, &img, "akita", &mut |_, _| {}, &key()), Err(Stop::Here(s)) if s.contains("no boot image for this board")));
        // The real key: this test's release is not the ferros key's.
        assert!(matches!(send(&mut d, &doc, &img, "husky", &mut |_, _| {}), Err(Stop::Here(s)) if s.contains("another key")));
        assert!(!d.offered);
    }

    /// The device's own check refuses (the rollback index below the running image's, say): its words come back, and no approve is asked.
    #[test]
    fn refused_by_the_device() {
        let img = image(4);
        let doc = release_doc(&img, &SEED);
        let mut d = Dev { refuse: Some("the image's rollback index is below the running image's".into()), ..Default::default() };
        let r = send_for(&mut d, &doc, &img, "husky", &mut |_, _| {}, &key());
        assert_eq!(r, Err(Stop::Device("the image's rollback index is below the running image's".into())));
        assert!(!d.asked);
        assert!(r.unwrap_err().to_string().starts_with("the device refused the update: "));
    }

    /// A door without the updater (a device before it) says so, and nothing else happens.
    #[test]
    fn a_door_without_the_updater() {
        struct Old;
        impl Door for Old {
            fn state(&mut self) -> Result<DoorState, DoorError> {
                Ok(DoorState::default())
            }
            fn read_part(&mut self, _: &str, _: &mut dyn FnMut(u64, u64)) -> Result<Vec<u8>, DoorError> {
                Err("no".into())
            }
            fn read_gpt(&mut self) -> Result<GptEnds, DoorError> {
                Err("no".into())
            }
            fn carve(&mut self, _: &GptEnds, _: bool) -> Result<String, DoorError> {
                Err("no".into())
            }
            fn put(&mut self, _: &str, _: &[u8]) -> Result<(), DoorError> {
                Err("no".into())
            }
            fn get(&mut self, _: &str) -> Result<Option<Vec<u8>>, DoorError> {
                Err("no".into())
            }
            fn remove(&mut self, _: &str) -> Result<bool, DoorError> {
                Err("no".into())
            }
            fn seal(&mut self, _: &[u8]) -> Result<[u8; 32], DoorError> {
                Err("no".into())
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
        let img = image(4);
        let doc = release_doc(&img, &SEED);
        assert_eq!(send_for(&mut Old, &doc, &img, "husky", &mut |_, _| {}, &key()), Err(Stop::Door(DoorError::Said("this door has no A/B updater".into()))));
    }

    /// A staged release (publish.sh's directory) fetched for a board: the document verified against the ferros key, so this test's own release is refused there; the file named by its BLAKE3.
    #[test]
    fn fetch_checks_the_key() {
        let img = image(4);
        let dir = std::env::temp_dir().join(format!("ferros-flash-test-update-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("release.vsf"), release_doc(&img, &SEED)).unwrap();
        let e = fetch(dir.to_str().unwrap(), "husky").unwrap_err();
        assert!(e.contains("another key"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
