//! The update station (docs/FLASHER.md "Updating while locked" (a); the owner, 2026-12-06: "Updates with the locked bootloader, we got that handled? OTA would be nice"): a release's boot image handed to a device running ferros thru its door, whose kernel checks it, asks its person to approve on the attest screen, writes the boot slot not running, reads it back and switches to it. The window calls it later; ferros-bridge's `update` speaks the same door ops.
//!
//! Checked here first exactly as the kernel checks it (ferros_kist::update: the release against the ferros key, the board's boot image against the release, its AVB footer read), so a wrong file stops before 64 MiB cross the cable; the device checks it all again and more (the running slot, the rollback index against the running image's, devinfo), and only the device's check counts.
//! Nothing here writes anything on the device: the write follows the person's approve there, and the restart into it is a reboot the caller asks after (`Door::reboot`).

use crate::board::Board;
use crate::door::{phase, Door, DoorError, UpdateState};
use crate::install::{self, Report, Resume};
use crate::release::{self, Release, Role};
use crate::runlog::Ev;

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
    let image = image_for(base, &doc, board)?;
    Ok((doc, image))
}

/// The board's boot image for a release document already fetched (the window holds the one it showed, so the image is that release's and no other): the document checked against the ferros key again, the image fetched by its BLAKE3 as the capsules are and checked against it.
pub fn image_for(base: &str, doc: &[u8], board: &str) -> Result<Vec<u8>, String> {
    let r = release::Release::verify(doc, &release::FERROS_PUB)?;
    let a = r.find(Role::Boot, board, "").ok_or_else(|| format!("the release has no boot image for {board}"))?;
    release::file(base, a)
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

/// A release's number as this window shows it (the owner, 2026-12-06: "a number, no release names"): its dozenal name, every digit named as tatau names them (Zil, Zila, Zilor, Ter, Tera, Teror, Lun, Luna, Lunor, Stel, Stela, Stelor; twelve is "Zila Zil"), then the number in the house form: `Ter (A#3)`.
/// The device's own screens say a number in the person's base; this computer has none chosen, so the house prefix stands beside the name.
pub fn ordinal_words(n: u64) -> String {
    let mut s = String::new();
    tatau::dozenal_whole(&mut s, tatau::Style::Words, n).expect("a String takes every write");
    format!("{s} (A#{n})")
}

/// A commit's first eight hex digits, `G#` and four bytes (ferros_kist::update `commit_words`, the device's own About page's words): the version said when no number is known, and the one every log record keeps.
pub fn commit_words(c: &[u8; 20]) -> String {
    ferros_kist::update::commit_words(c)
}

/// A release's version: its ordinal (the release section's `ordinal`, release.rs), or its commit's words for a release published before the field.
pub fn version(r: &Release) -> String {
    match r.ordinal {
        Some(n) => ordinal_words(n),
        None => commit_words(&r.commit),
    }
}

/// The commit the release's boot image for `board` was built at, the one a device running that image reports thru its door: the boot artefact's `built` (publish.sh, release.rs), else the release's own commit for a release published before the field.
/// The release's commit is the tools' (the owner's run, 2026-12-06: a release at f06ae541 carried the image built at 10ecf136), so the fallback can offer a device the image it runs; the device's own check then refuses it as the image it runs, and nothing is written.
pub fn image_commit(release: &Release, board: Option<&Board>) -> [u8; 20] {
    board.and_then(|b| release.find(Role::Boot, &b.product, "")).and_then(|a| a.built).unwrap_or(release.commit)
}

/// The version of the ferros a device runs, from the commit its door names: the door says only the commit (the kernel's build stamps COMMIT; the ordinal is given at the publish, after the kernel is built, so the kernel cannot name it until the publish's number goes into its build), so the commit is matched against the fetched release's boot image for the device's board (`image_commit`) and then against the releases this computer's runs have read (runlog `releases_known`: the one the device was installed or updated from here, by its own commit and its boot images'), and said as a commit when no number is known.
pub fn named(r: &Running, release: &Release, known: &[([u8; 20], u64)]) -> String {
    if r.commit == image_commit(release, r.board.as_ref()) {
        return version(release);
    }
    match known.iter().rev().find(|(c, _)| c == &r.commit) {
        Some((_, n)) => ordinal_words(*n),
        None => commit_words(&r.commit),
    }
}

/// What the ferros on the cable says of itself thru its door: the commit it was built from, whether it is installed (the door shut), the board it names, the door's words, and an update's phase if one is staged.
#[derive(Clone, Debug, PartialEq)]
pub struct Running {
    /// Zeros for a development build that named none (kernel build.rs).
    pub commit: [u8; 20],
    pub installed: bool,
    pub board: Option<Board>,
    pub words: String,
    pub phase: u8,
    /// The bootloader's lock: the door's word (its state bits 6-7) when it says, else what this computer's runs last saw of a device of this board (runlog `lock_seen`, filled in by the window), else None.
    pub locked: Option<bool>,
}

/// The ferros on the cable read thru its door (Read [0], then the updater's Read [11], whose record carries the running kernel's commit whatever the phase); a record into the run's log.
/// A door without the updater (a kernel before 2026-12-06) names no commit: that is its refusal, said back.
pub fn running(door: &mut dyn Door, r: &mut dyn Report) -> Result<Running, Stop> {
    let st = door.state()?;
    let installed = install::resume(&st) == Resume::Installed;
    let up = door.update_state()?;
    let lock = match st.locked {
        Some(true) => "locked",
        Some(false) => "unlocked",
        None => "not said",
    };
    let board_word = st.board.as_ref().map_or("board not said".to_string(), |b| b.product.clone());
    let mut ev = Ev::info("version", "the ferros on the device: commit {} ({}), {}; its bootloader: {}; the door: {}").t(&commit_words(&up.running)).t(&board_word).t(if installed { "installed" } else { "not installed" }).t(lock).t(&st.words).commit("commit", &up.running).flag("installed", installed).u("phase", up.phase as u64);
    if let Some(l) = st.locked {
        ev = ev.flag("locked", l);
    }
    r.ev(ev);
    Ok(Running { commit: up.running, installed, board: st.board, words: st.words, phase: up.phase, locked: st.locked })
}

/// Where the ferros on the device stands against the release.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Standing {
    /// The commit the release's boot image for its board was built at (`image_commit`): nothing to update.
    Current,
    /// Another commit: the release is offered.
    /// Commits do not order, so this says other, never older; the device's own check refuses an image whose rollback index is below the running one's.
    Other,
    /// A development build that names no commit: the release is offered.
    Unnamed,
}

pub fn standing(r: &Running, release: &Release) -> Standing {
    if r.commit == [0; 20] {
        Standing::Unnamed
    } else if same_commit(&r.commit, &image_commit(release, r.board.as_ref())) || release.artefacts.iter().filter(|a| a.role == Role::Boot).filter_map(|a| a.built).any(|b| same_commit(&r.commit, &b)) {
        // The board's own boot image first; else any boot image of the release built at the running commit (a door whose state named no board, as the owner's Pro answered on 2026-12-06 and was offered its own image as an update: an image's commit says which build it is whatever the board word).
        Standing::Current
    } else {
        Standing::Other
    }
}

/// Two commits the same: equal over the bytes the device stamped (a kernel that stamps a shorter hash leaves zeros after it; at least four bytes must be there to say anything).
fn same_commit(device: &[u8; 20], built: &[u8; 20]) -> bool {
    let n = device.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
    n >= 4 && device[..n] == built[..n]
}

/// What the welcome offers an installed device.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Offer {
    /// Up to date and locked (or its lock not known, or this release unable to lock its board): the line, no button.
    Current,
    /// Up to date and its bootloader unlocked, the release carrying the ferros-signed vbmeta its lock needs: "Lock the bootloader", the lock station the install ends with.
    /// Offered only on the release's own image: that image is signed with the ferros key, so the locked bootloader starts it; an image this computer cannot vouch for (another commit, a development build) is updated first, and the lock is offered on the release's image after.
    Lock,
    /// Behind the release (or a development build): "Update to ...".
    Update,
}

/// The welcome's choice for an installed device (`r`, its lock filled in): the lock first when it is up to date and still unlocked, else up to date, else the update.
pub fn offer(r: &Running, release: &Release) -> Offer {
    let can_lock = r.board.as_ref().is_some_and(|b| release.find(Role::Vbmeta, &b.product, "").is_some());
    match standing(r, release) {
        Standing::Current if r.locked == Some(false) && can_lock => Offer::Lock,
        Standing::Current => Offer::Current,
        Standing::Other | Standing::Unnamed => Offer::Update,
    }
}

/// The button the lock is offered under.
pub const LOCK_LABEL: &str = "Lock the bootloader";

/// The welcome's line for the choice (`offer`): the standing's words, and for a device still unlocked, that it is.
pub fn offer_words(r: &Running, release: &Release, known: &[([u8; 20], u64)]) -> String {
    match offer(r, release) {
        Offer::Lock => format!("ferros {} is on this device; its bootloader is still unlocked.", version_channel(release)),
        Offer::Update if r.locked == Some(false) => format!("{} Its bootloader is still unlocked; the lock is offered once this release runs.", standing_words(r, release, known)),
        Offer::Current | Offer::Update => standing_words(r, release, known),
    }
}

/// The release's version with its channel when it has no number (a commit alone does not say which channel built it).
fn version_channel(release: &Release) -> String {
    match release.ordinal {
        Some(_) => version(release),
        None => format!("{} ({})", version(release), release.channel),
    }
}

/// The welcome's line for a device running ferros: up to date, or what it runs and what the release is (`named` for the running one, `known` the releases this computer's runs have read).
pub fn standing_words(r: &Running, release: &Release, known: &[([u8; 20], u64)]) -> String {
    match standing(r, release) {
        Standing::Current => format!("ferros {} is on this device, up to date.", version_channel(release)),
        Standing::Other => format!("ferros {} is on this device; this release is {}.", named(r, release, known), version(release)),
        Standing::Unnamed => format!("A development build of ferros that names no commit is on this device; this release is {}.", version(release)),
    }
}

/// The button in place of "Install ferros" when the release is offered.
pub fn update_label(release: &Release) -> String {
    format!("Update to {}", version(release))
}

/// The device back on USB after the restart, read again: the release's commit running, its words; any other, the device fell back to the slot it had (its bootloader found the new one would not start), and that is said.
pub fn after_words(r: &Running, release: &Release, known: &[([u8; 20], u64)]) -> Result<String, String> {
    match standing(r, release) {
        Standing::Current => Ok(format!("ferros {} is running on this device.", version_channel(release))),
        _ => Err(format!("the device came back running {}, not this release's {}: the new slot did not start, and the device went back to the slot it had", named(r, release, known), version(release))),
    }
}

/// What a press of Restart found.
#[derive(Clone, Debug, PartialEq)]
pub enum Restart {
    /// The update is written and switched to: the restart was sent.
    Restarting,
    /// Not written yet: what the device is waiting for, in words; nothing was sent.
    NotYet(String),
}

/// The restart into a written update, on the person's press: the update's state read once (the kernel rings no doorbell at the write's end, so nothing here waits on it), the restart sent only when it is DONE.
pub fn restart(door: &mut dyn Door) -> Result<Restart, Stop> {
    let st = door.update_state()?;
    match st.phase {
        phase::DONE => {
            door.reboot()?;
            Ok(Restart::Restarting)
        }
        phase::READY => Ok(Restart::NotYet("The device is still waiting for the approve: type your handle on its screen, then press Restart.".into())),
        phase::WRITING => Ok(Restart::NotYet("The device is still writing the update. Press Restart again when its screen says it is written.".into())),
        phase::REFUSED => Err(Stop::Device(st.words)),
        p => Err(Stop::Device(format!("the device holds no written update (its update is at phase A#{p}: it restarted, or the update was dropped)"))),
    }
}

#[cfg(test)]
mod standing_tests {
    use super::*;
    use crate::door::{DoorState, GptEnds, Process};

    struct Quiet(Vec<String>);
    impl Report for Quiet {
        fn ev(&mut self, ev: Ev) {
            self.0.push(ev.step().to_string());
        }
        fn progress(&mut self, _: &str, _: u64, _: u64) {}
    }

    fn release(commit: [u8; 20]) -> Release {
        Release { channel: "production".into(), made: 0, commit, ordinal: Some(3), artefacts: vec![], bases: vec![] }
    }

    fn artefact(role: Role, board: &str, built: Option<[u8; 20]>) -> crate::release::Artefact {
        crate::release::Artefact { role, name: "x".into(), board: board.into(), platform: String::new(), size: 1, blake3: [0; 32], built }
    }

    /// A release as publish.sh now makes one: its own commit the tools' (`tools`), husky's boot image built at `image`, and husky's ferros-signed vbmeta (so the lock can be offered).
    fn release_built(tools: [u8; 20], image: [u8; 20]) -> Release {
        Release { artefacts: vec![artefact(Role::Boot, "husky", Some(image)), artefact(Role::Vbmeta, "husky", None)], ..release(tools) }
    }

    /// What the door read of an installed husky running `commit`, its lock as given.
    fn ran(commit: [u8; 20], locked: Option<bool>) -> Running {
        Running { commit, installed: true, board: Some(Board::husky()), words: String::new(), phase: phase::NONE, locked }
    }

    /// An installed device's door made of memory: shut, naming husky and its lock, its updater answering `phase` and this kernel's commit; `rebooted` set by a restart.
    struct Shut {
        commit: [u8; 20],
        phase: u8,
        updater: bool,
        rebooted: bool,
        locked: Option<bool>,
    }

    impl Door for Shut {
        fn state(&mut self) -> Result<DoorState, DoorError> {
            Ok(DoorState { open: false, ferros_partition: true, vault: true, init: true, board: Some(Board::husky()), locked: self.locked, words: "shut: installed".into() })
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
            self.rebooted = true;
            Ok(())
        }
        fn reboot_bootloader(&mut self) -> Result<(), DoorError> {
            Err("not here".into())
        }
        fn update_state(&mut self) -> Result<UpdateState, DoorError> {
            if !self.updater {
                return Err("this door has no A/B updater".into());
            }
            Ok(UpdateState { phase: self.phase, running: self.commit, words: if self.phase == phase::REFUSED { "the image's rollback index is below the running image's".into() } else { String::new() }, ..Default::default() })
        }
    }

    fn shut(commit: [u8; 20], phase: u8) -> Shut {
        Shut { commit, phase, updater: true, rebooted: false, locked: None }
    }

    /// The running commit read thru the door, installed, its board named, a version record in the log.
    #[test]
    fn running_read() {
        let mut q = Quiet(vec![]);
        let r = running(&mut shut([0xAB; 20], phase::NONE), &mut q).unwrap();
        assert_eq!((r.commit, r.installed, r.board.map(|b| b.product), r.locked), ([0xAB; 20], true, Some("husky".to_string()), None));
        assert_eq!(q.0, vec!["version"]);
        // The lock as the door says it (state bits 6-7).
        let r = running(&mut Shut { locked: Some(false), ..shut([0xAB; 20], phase::NONE) }, &mut q).unwrap();
        assert_eq!(r.locked, Some(false));
        assert_eq!(commit_words(&r.commit), "G#ABABABAB");
        let old = &mut Shut { updater: false, ..shut([0; 20], phase::NONE) };
        assert_eq!(running(old, &mut q), Err(Stop::Door(DoorError::Said("this door has no A/B updater".into()))));
    }

    /// The number's words: tatau's digit names, every digit named, and the house form beside them.
    #[test]
    fn ordinal_named() {
        assert_eq!(ordinal_words(0), "Zil (A#0)");
        assert_eq!(ordinal_words(2), "Zilor (A#2)");
        assert_eq!(ordinal_words(3), "Ter (A#3)");
        assert_eq!(ordinal_words(11), "Stelor (A#11)");
        assert_eq!(ordinal_words(12), "Zila Zil (A#12)");
        assert_eq!(ordinal_words(157), "Zila Zila Zila (A#157)");
    }

    /// The compare and the welcome's words: the release's own commit is up to date, another commit and a development build's zeros are offered the release, the button names its number; a running commit takes the number of a release this computer has read, else it is said as a commit; a release with no number is said by its commit and channel.
    #[test]
    fn standing_and_words() {
        let mut c = [0x5A; 20];
        c[..4].copy_from_slice(&[0x10, 0x2E, 0xCF, 0x13]);
        let rel = release(c);
        let at = |c: [u8; 20]| ran(c, None);
        assert_eq!(standing(&at(c), &rel), Standing::Current);
        assert_eq!(standing_words(&at(c), &rel, &[]), "ferros Ter (A#3) is on this device, up to date.");
        assert_eq!(standing(&at([0x11; 20]), &rel), Standing::Other);
        assert_eq!(standing_words(&at([0x11; 20]), &rel, &[]), "ferros G#11111111 is on this device; this release is Ter (A#3).");
        assert_eq!(standing_words(&at([0x11; 20]), &rel, &[([0x22; 20], 1), ([0x11; 20], 2)]), "ferros Zilor (A#2) is on this device; this release is Ter (A#3).");
        assert_eq!(standing(&at([0; 20]), &rel), Standing::Unnamed);
        assert!(standing_words(&at([0; 20]), &rel, &[]).ends_with("this release is Ter (A#3)."));
        assert_eq!(update_label(&rel), "Update to Ter (A#3)");
        assert_eq!(after_words(&at(c), &rel, &[]), Ok("ferros Ter (A#3) is running on this device.".into()));
        assert!(after_words(&at([0x11; 20]), &rel, &[]).unwrap_err().starts_with("the device came back running G#11111111, not this release's Ter (A#3)"));
        let old = Release { ordinal: None, ..rel };
        assert_eq!(standing_words(&at(c), &old, &[]), "ferros G#102ECF13 (production) is on this device, up to date.");
        assert_eq!(update_label(&old), "Update to G#102ECF13");
    }

    /// The owner's run, 2026-12-06: a release whose own commit (the tools', f06ae541) is past its boot image's (10ecf136), the device running that image. Compared with the image's commit it is up to date; with the release's, as before the field, it was offered its own image and the device refused it.
    #[test]
    fn up_to_date_by_the_image_not_the_release() {
        let (tools, image) = ([0xF0; 20], [0x10; 20]);
        let rel = release_built(tools, image);
        assert_eq!(image_commit(&rel, Some(&Board::husky())), image);
        assert_eq!(standing(&ran(image, Some(true)), &rel), Standing::Current);
        assert_eq!(standing(&ran(tools, Some(true)), &rel), Standing::Other);
        assert_eq!(offer_words(&ran(image, Some(true)), &rel, &[]), "ferros Ter (A#3) is on this device, up to date.");
        assert_eq!(after_words(&ran(image, None), &rel, &[]), Ok("ferros Ter (A#3) is running on this device.".into()));
        // A board the release has no image for, or none named, falls back to the release's commit; so does a release before the field.
        assert_eq!(image_commit(&rel, Some(&Board::akita())), tools);
        assert_eq!(image_commit(&rel, None), tools);
        assert_eq!(image_commit(&release(tools), Some(&Board::husky())), tools);
        // A run here that read this release names the image's commit by its number (runlog `releases_known` keeps both).
        let newer = release_built([0xF1; 20], [0x20; 20]);
        assert_eq!(named(&ran(image, None), &newer, &[(tools, 3), (image, 3)]), "Ter (A#3)");
    }

    /// The choice: up to date and unlocked is offered the lock (when the release can lock the board), up to date and locked or not known shows the line alone, behind is offered the update whatever its lock, the lock then offered on the release's own image.
    #[test]
    fn the_choice() {
        let (tools, image) = ([0xF0; 20], [0x10; 20]);
        let rel = release_built(tools, image);
        assert_eq!(offer(&ran(image, Some(false)), &rel), Offer::Lock);
        assert_eq!(offer_words(&ran(image, Some(false)), &rel, &[]), "ferros Ter (A#3) is on this device; its bootloader is still unlocked.");
        assert_eq!(offer(&ran(image, Some(true)), &rel), Offer::Current);
        assert_eq!(offer(&ran(image, None), &rel), Offer::Current);
        assert_eq!(offer(&ran([0x11; 20], Some(true)), &rel), Offer::Update);
        assert_eq!(offer(&ran([0x11; 20], Some(false)), &rel), Offer::Update);
        assert_eq!(offer_words(&ran([0x11; 20], Some(false)), &rel, &[]), "ferros G#11111111 is on this device; this release is Ter (A#3). Its bootloader is still unlocked; the lock is offered once this release runs.");
        assert_eq!(offer(&ran([0; 20], Some(false)), &rel), Offer::Update);
        // A release with no ferros-signed vbmeta for the board cannot lock it: the line alone.
        let no_vbmeta = Release { artefacts: vec![artefact(Role::Boot, "husky", Some(image))], ..release(tools) };
        assert_eq!(offer(&ran(image, Some(false)), &no_vbmeta), Offer::Current);
        assert_eq!(LOCK_LABEL, "Lock the bootloader");
    }

    /// The choice from the mock door: its state's lock bits and its updater's commit read thru `running`, then offered.
    #[test]
    fn the_choice_thru_the_door() {
        let rel = release_built([0xF0; 20], [0x10; 20]);
        let mut q = Quiet(vec![]);
        let mut d = Shut { locked: Some(false), ..shut([0x10; 20], phase::NONE) };
        assert_eq!(offer(&running(&mut d, &mut q).unwrap(), &rel), Offer::Lock);
        d.locked = Some(true);
        assert_eq!(offer(&running(&mut d, &mut q).unwrap(), &rel), Offer::Current);
        d.commit = [0x0F; 20];
        assert_eq!(offer(&running(&mut d, &mut q).unwrap(), &rel), Offer::Update);
    }

    /// The restart is sent only once the update is written (DONE); while it waits for the approve or is writing, the words say so and nothing is sent; a refused update stops with the device's words.
    #[test]
    fn restart_only_when_written() {
        let mut d = shut([1; 20], phase::READY);
        assert!(matches!(restart(&mut d), Ok(Restart::NotYet(w)) if w.contains("approve")));
        d.phase = phase::WRITING;
        assert!(matches!(restart(&mut d), Ok(Restart::NotYet(w)) if w.contains("writing")));
        assert!(!d.rebooted);
        d.phase = phase::DONE;
        assert_eq!(restart(&mut d), Ok(Restart::Restarting));
        assert!(d.rebooted);
        let mut r = shut([1; 20], phase::REFUSED);
        assert_eq!(restart(&mut r), Err(Stop::Device("the image's rollback index is below the running image's".into())));
        assert!(matches!(restart(&mut shut([1; 20], phase::NONE)), Err(Stop::Device(w)) if w.contains("no written update")));
        assert!(!r.rebooted);
    }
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
            ordinal: Some(2),
            artefacts: vec![Artefact { role: Role::Boot, name: "boot".into(), board: "husky".into(), platform: String::new(), size: image.len() as u64, blake3: *blake3::hash(image).as_bytes(), built: Some([0x5A; 20]) }],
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
