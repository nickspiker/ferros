//! The update station (docs/FLASHER.md "Updating while locked" (a); the owner, 2026-12-06: "Updates with the locked bootloader, we got that handled? OTA would be nice"): a release's boot image handed to a device running ferros thru its door, whose kernel checks it, asks its person to approve on the attest screen, writes the boot slot not running, reads it back and switches to it. The window calls it later; ferros-bridge's `update` speaks the same door ops.
//!
//! Checked here first exactly as the kernel checks it (ferros_kist::update: the release against the ferros key, the board's boot image against the release, its AVB footer read), so a wrong file stops before 64 MiB cross the cable; the device checks it all again and more (the running slot, the rollback index against the running image's, devinfo), and only the device's check counts.
//! The programs ride with the kernel (docs/FLASHER.md "The programs ride with the kernel", 2026-12-07): after the offer the device says which of the release's programs it lacks (Read [15]; the ones it holds by the same BLAKE3 are not sent), each is fetched by its BLAKE3, checked here and handed over a piece at a time (Write [16]), then the image. A kernel from before them (`NO_PROGRAMS`) takes the image alone: its device then runs the new kernel on its old programs until it is updated once more, which brings them.
//! Board values ride with them (docs/FLASHER.md "Board values", 2026-12-09): the device's list of what it lacks names a value's object as it names a program's, and it is fetched, checked and handed over the same way; the device's count is of both.
//! Nothing here writes anything on the device: the write follows the person's approve there, and the restart into it is a reboot the caller asks after (`Door::reboot`).

use crate::board::Board;
use crate::door::{phase, Door, DoorError, UpdateState, NO_PROGRAMS};
use ferros_kist::update::Capsule;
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
    let r = release::Release::read(doc)?;
    let a = r.find(Role::Boot, board, "").ok_or_else(|| format!("the release has no boot image for {board}"))?;
    release::file(base, a)
}

/// The release's programs fetched one at a time by their BLAKE3 from `base` (a URL, or a staged directory), as the capsules station fetches them: `send`'s source of the ones the device asks for.
pub fn programs_from<'a>(base: &'a str, doc: &[u8]) -> Result<impl FnMut(&Capsule) -> Result<Vec<u8>, String> + 'a, String> {
    let r = release::Release::read(doc)?;
    Ok(move |c: &Capsule| {
        // A board value is asked for by its BLAKE3 as a program is, and fetched from the same host under it.
        if let Some(v) = r.values.iter().find(|v| v.blake3 == c.blake3 && v.name == c.name) {
            return release::value_file(base, v);
        }
        let a = r.artefacts.iter().find(|a| a.role == Role::Capsule && a.blake3 == c.blake3).ok_or_else(|| format!("the release lists no file for the program {}", c.name))?;
        release::file(base, a)
    })
}

/// What an update carried.
#[derive(Clone, Debug, PartialEq)]
pub enum Carried {
    /// The programs: how many were sent, how many the device held already (not sent), of how many.
    Programs { sent: u32, held: u32, all: u32 },
    /// The boot image alone: the device's kernel is from before the programs rode with it (`NO_PROGRAMS`); once the new kernel runs, the same update again brings them.
    ImageAlone,
}

/// What `send` leaves: the device's state after the ask, and what went.
#[derive(Clone, Debug, PartialEq)]
pub struct Sent {
    pub state: UpdateState,
    pub carried: Carried,
}

/// The release, its programs and its boot image handed to the device behind `door` (running ferros, on `board`): checked here, offered, the programs the device asks for fetched (`program(capsule)`: its bytes) and sent a piece at a time, then the image, `progress(what, bytes sent, bytes in all)` as each goes; the device's check read, then its approve asked on the attest screen.
/// The state after the ask: READY, the approve waiting on the device; the person types their handle there, and the device keeps the programs, writes, reads back and switches (`status` reads how it went).
pub fn send(door: &mut dyn Door, doc: &[u8], image: &[u8], board: &str, program: &mut dyn FnMut(&Capsule) -> Result<Vec<u8>, String>, progress: &mut dyn FnMut(&str, u64, u64)) -> Result<Sent, Stop> {
    send_for(door, doc, image, board, program, progress, &release::ferros_bundle().map_err(Stop::Here)?)
}

/// `send` with `key` as the bundle trusted here (the tests stand a key of their own in for the ferros key).
fn send_for(door: &mut dyn Door, doc: &[u8], image: &[u8], board: &str, program: &mut dyn FnMut(&Capsule) -> Result<Vec<u8>, String>, progress: &mut dyn FnMut(&str, u64, u64), key: &fgtw::pq::KeyBundle) -> Result<Sent, Stop> {
    let o = ferros_kist::update::release_for(doc, board, false, key).map_err(|e| Stop::Here(e.into()))?;
    if image.len() as u64 != o.size || blake3::hash(image).as_bytes() != &o.blake3 {
        return Err(Stop::Here("the image is not the release's boot image for this board (its length or its BLAKE3)".into()));
    }
    ferros_kist::update::image_rollback(image).map_err(|e| Stop::Here(format!("the image's AVB footer: {e}")))?;
    door.update_offer(doc).map_err(|e| match e {
        DoorError::Said(s) => Stop::Device(s),
        e => Stop::Door(e),
    })?;
    let carried = match door.update_programs() {
        Ok(p) => {
            let (all, held) = (p.all, p.here);
            let mut here = p.here;
            let sent = p.wanted.len() as u32;
            for w in &p.wanted {
                let c = o.object(&w.blake3).ok_or_else(|| Stop::Device("the device asks for a program this release does not name".into()))?;
                let bytes = program(c).map_err(|e| Stop::Here(format!("the program {}: {e}", c.name)))?;
                if bytes.len() as u64 != c.size || blake3::hash(&bytes).as_bytes() != &c.blake3 {
                    return Err(Stop::Here(format!("the program {} is not the release's (its length or its BLAKE3)", c.name)));
                }
                let what = format!("sending {}", ferros_kist::system::programs_words(here as u64, all as u64));
                // The device's word for where to go on from (a piece cut short leaves it there); past the program's length it is no word this tool takes.
                if w.got > c.size {
                    return Err(Stop::Device(format!("the device says it holds A#{} bytes of {}, past its A#{}", w.got, c.name, c.size)));
                }
                let mut at = w.got;
                progress(&what, at, c.size);
                for piece in bytes[at as usize..].chunks(PIECE) {
                    let held = door.update_program_piece(&c.blake3, at, piece)?;
                    if held != at + piece.len() as u64 {
                        return Err(Stop::Device(format!("the device holds A#{held} bytes of {} after a piece ending at A#{}", c.name, at + piece.len() as u64)));
                    }
                    at = held;
                    progress(&what, at, c.size);
                }
                here += 1;
            }
            progress(&ferros_kist::system::programs_words(here as u64, all as u64), 1, 1);
            Carried::Programs { sent, held, all }
        }
        Err(DoorError::Said(s)) if s == NO_PROGRAMS => Carried::ImageAlone,
        Err(e) => return Err(Stop::Door(e)),
    };
    let mut at = 0u64;
    for piece in image.chunks(PIECE) {
        let held = door.update_piece(at, piece)?;
        if held != at + piece.len() as u64 {
            return Err(Stop::Device(format!("the device holds A#{held} bytes after a piece ending at A#{}", at + piece.len() as u64)));
        }
        at = held;
        progress("sending the boot image", at, o.size);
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
    Ok(Sent { state: door.update_state()?, carried })
}

/// What went, in words for the person and the log.
pub fn carried_words(c: &Carried) -> String {
    match c {
        Carried::Programs { sent, held, all } => format!("{}: A#{sent} sent, A#{held} on the device already", ferros_kist::system::programs_words(*all as u64, *all as u64)),
        Carried::ImageAlone => "the boot image alone: the ferros on the device is from before its programs rode with the kernel; once this release runs, update once more to bring them".into(),
    }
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
    /// The set of programs it runs (ferros_kist::system `set_id`; zeros on its plain names), None from a door that does not say (a kernel from before 2026-12-07).
    pub set: Option<[u8; 32]>,
}

/// The ferros on the cable read thru its door (Read [0], then the updater's Read [11], whose record carries the running kernel's commit whatever the phase); a record into the run's log.
/// A door without the updater (a kernel before 2026-12-06) names no commit: that is its refusal, said back.
pub fn running(door: &mut dyn Door, r: &mut dyn Report) -> Result<Running, Stop> {
    let st = door.state()?;
    let installed = install::resume(&st) == Resume::Installed;
    let up = door.update_state()?;
    // The programs it runs, when its door says (Read [15]); a door before them says nothing, and the commit alone decides as before.
    let set = door.update_programs().ok().map(|p| p.running);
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
    if let Some(s) = &set {
        r.ev(Ev::info("version", "its programs: {}").t(&if s == &[0; 32] { "by their plain names (no set bound to its slot)".to_string() } else { format!("the set G#{:02X}{:02X}{:02X}{:02X}", s[0], s[1], s[2], s[3]) }));
    }
    Ok(Running { commit: up.running, installed, board: st.board, words: st.words, phase: up.phase, locked: st.locked, set })
}

/// The set id (ferros_kist::system `set_id_with`) of the programs and board values `release` carries for `board`: the device's running set is compared with it.
/// A device whose kernel is from before board values runs a set without them, so its id is not the release's and the release is offered once more (`Standing::Programs`), which brings them.
pub fn release_set(release: &Release, board: &Board) -> [u8; 32] {
    let caps: Vec<Capsule> = release.artefacts.iter().filter(|a| a.role == Role::Capsule && (a.board == board.product || a.board.is_empty())).map(|a| Capsule { name: a.name.clone(), size: a.size, blake3: a.blake3 }).collect();
    let values: Vec<Capsule> = release.values_for(&board.product).map(|v| Capsule { name: v.name.clone(), size: v.size, blake3: v.blake3 }).collect();
    ferros_kist::system::set_id_with(&caps, &values)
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
    /// The release's kernel, running other programs than the release's (the first update from a kernel before the programs rode with it took the kernel alone, so the device runs its plain names): the release is offered again, and brings them.
    Programs,
}

pub fn standing(r: &Running, release: &Release) -> Standing {
    if r.commit == [0; 20] {
        Standing::Unnamed
    } else if same_commit(&r.commit, &image_commit(release, r.board.as_ref())) || release.artefacts.iter().filter(|a| a.role == Role::Boot).filter_map(|a| a.built).any(|b| same_commit(&r.commit, &b)) {
        // The board's own boot image first; else any boot image of the release built at the running commit (a door whose state named no board, as the owner's Pro answered on 2026-12-06 and was offered its own image as an update: an image's commit says which build it is whatever the board word).
        // Then its programs, when the door says them and the board is known: the release's set, or the release is offered again for them.
        match (&r.set, &r.board) {
            (Some(s), Some(b)) if s != &release_set(release, b) => Standing::Programs,
            _ => Standing::Current,
        }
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
        Standing::Other | Standing::Unnamed | Standing::Programs => Offer::Update,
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
        Standing::Programs => format!("ferros {} is on this device, its programs not yet this release's.", version_channel(release)),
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
        // The kernel came up; the ferros it was sent to took the kernel alone (`Carried::ImageAlone`).
        Standing::Programs => Ok(format!("ferros {}'s kernel is running on this device; update once more to bring its programs.", version_channel(release))),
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
        Release { channel: "production".into(), made: 0, commit, ordinal: Some(3), artefacts: vec![], bases: vec![], values: vec![] }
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
        Running { commit, installed: true, board: Some(Board::husky()), words: String::new(), phase: phase::NONE, locked, set: None }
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

    /// The programs in the compare (2026-12-07): the release's kernel on its plain names (the Pro after its first update, which took the kernel alone) is offered the release again, said as such, and its restart into the kernel alone is no fallback; on the release's set it is up to date; a door that does not say its set is judged by the commit alone.
    #[test]
    fn the_programs_decide_up_to_date_too() {
        let (tools, image) = ([0xF0; 20], [0x10; 20]);
        let mut rel = release_built(tools, image);
        rel.artefacts.push(crate::release::Artefact { role: Role::Capsule, name: "init".into(), board: "husky".into(), platform: String::new(), size: 3, blake3: [7; 32], built: None });
        let set = release_set(&rel, &Board::husky());
        let plain = Running { set: Some([0; 32]), ..ran(image, Some(true)) };
        assert_eq!(standing(&plain, &rel), Standing::Programs);
        assert_eq!(offer(&plain, &rel), Offer::Update);
        assert_eq!(standing_words(&plain, &rel, &[]), "ferros Ter (A#3) is on this device, its programs not yet this release's.");
        assert_eq!(after_words(&plain, &rel, &[]), Ok("ferros Ter (A#3)'s kernel is running on this device; update once more to bring its programs.".into()));
        assert_eq!(standing(&Running { set: Some(set), ..ran(image, Some(true)) }, &rel), Standing::Current);
        assert_eq!(standing(&ran(image, Some(true)), &rel), Standing::Current);
        // The set is the board's: another board's programs do not count.
        rel.artefacts.push(crate::release::Artefact { role: Role::Capsule, name: "map".into(), board: "akita".into(), platform: String::new(), size: 3, blake3: [8; 32], built: None });
        assert_eq!(release_set(&rel, &Board::husky()), set);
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

    /// A test key's signer, as the ferros key has one.
    fn signer(seed: &[u8; 32]) -> crate::eggs::Signer {
        crate::eggs::Signer::derive(seed, "FERROS_FLASH_UPDATE_TEST")
    }

    fn key() -> fgtw::pq::KeyBundle {
        signer(&SEED).bundle()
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

    /// The programs `release_doc` names for husky: (name, bytes).
    fn progs() -> Vec<(&'static str, Vec<u8>)> {
        vec![("init", vec![1u8; 3000]), ("gpu", vec![2u8; PIECE + 5]), ("pcie1", vec![3u8; 10])]
    }

    /// The release as publish.sh signs one (release.rs), naming `image` as husky's boot image and `progs` as its programs: the published shape the kernel reads.
    fn release_doc(image: &[u8], seed: &[u8; 32]) -> Vec<u8> {
        release_doc_with(image, seed, &[])
    }

    /// `release_doc` with husky's board values (name, bytes).
    fn release_doc_with(image: &[u8], seed: &[u8; 32], values: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let values = values.iter().map(|(n, b)| release::Value::of("husky", n, b)).collect();
        let mut artefacts = vec![Artefact { role: Role::Boot, name: "boot".into(), board: "husky".into(), platform: String::new(), size: image.len() as u64, blake3: *blake3::hash(image).as_bytes(), built: Some([0x5A; 20]) }];
        for (n, b) in progs() {
            artefacts.push(Artefact { role: Role::Capsule, name: n.into(), board: "husky".into(), platform: String::new(), size: b.len() as u64, blake3: *blake3::hash(&b).as_bytes(), built: None });
        }
        Release { channel: "production".into(), made: vsf::eagle_time_oscillations(), commit: [0x5A; 20], ordinal: Some(2), artefacts, bases: vec![], values }.sign(&signer(seed)).unwrap()
    }

    /// The programs' source a test hands `send`: by BLAKE3 from `progs`, counting each fetch.
    fn source(fetched: &mut Vec<String>) -> impl FnMut(&Capsule) -> Result<Vec<u8>, String> + '_ {
        move |c: &Capsule| {
            fetched.push(c.name.clone());
            progs().into_iter().find(|(_, b)| blake3::hash(b).as_bytes() == &c.blake3).map(|(_, b)| b).ok_or_else(|| "not here".to_string())
        }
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
        /// The capsules the device holds already (by BLAKE3), and the programs the offer wants: (BLAKE3, length, bytes taken).
        holds: Vec<[u8; 32]>,
        wants: Vec<([u8; 32], u64, Vec<u8>)>,
        all: u32,
        /// A kernel from before the programs: Read [15] not answered.
        old: bool,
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
            let (holds, old) = (core::mem::take(&mut self.holds), self.old);
            // The programs and the board values, each object once, as the kernel's stage lists them (ferros_kist::update `carried`).
            let carried = o.carried();
            let wants = carried.iter().filter(|(c, _)| !holds.contains(&c.blake3)).map(|(c, _)| (c.blake3, c.size, Vec::new())).collect();
            *self = Dev { offered: true, size: o.size, hash: o.blake3, phase: phase::STAGING, refuse: self.refuse.take(), holds, wants, all: carried.len() as u32, old, ..Default::default() };
            Ok("staging".into())
        }
        fn update_programs(&mut self) -> Result<crate::door::Programs, DoorError> {
            if self.old {
                return Err(NO_PROGRAMS.into());
            }
            let wanted: Vec<crate::door::Wanted> = self.wants.iter().filter(|w| (w.2.len() as u64) < w.1).map(|w| crate::door::Wanted { blake3: w.0, size: w.1, got: w.2.len() as u64 }).collect();
            Ok(crate::door::Programs { phase: self.phase, all: self.all, here: self.all - wanted.len() as u32, wanted, ..Default::default() })
        }
        fn update_program_piece(&mut self, blake3: &[u8; 32], at: u64, bytes: &[u8]) -> Result<u64, DoorError> {
            let w = self.wants.iter_mut().find(|w| &w.0 == blake3).ok_or("refused: not wanted")?;
            if at != w.2.len() as u64 || at + bytes.len() as u64 > w.1 {
                return Err("refused: a piece out of order".into());
            }
            w.2.extend_from_slice(bytes);
            Ok(w.2.len() as u64)
        }
        fn update_piece(&mut self, at: u64, bytes: &[u8]) -> Result<u64, DoorError> {
            if self.phase != phase::STAGING || at != self.image.len() as u64 || at + bytes.len() as u64 > self.size {
                return Err("refused: a piece out of order".into());
            }
            self.image.extend_from_slice(bytes);
            self.pieces += 1;
            if self.image.len() as u64 == self.size && (self.old || self.wants.iter().all(|w| w.2.len() as u64 == w.1 && blake3::hash(&w.2).as_bytes() == &w.0)) {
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

    /// A release and its image go thru: offered, the programs the device lacks sent (one held already is neither fetched nor sent; one past a MiB goes in two pieces), a piece a MiB of the image (the last one short), the device's check READY, the approve asked; the progress counts the programs and ends at the image's length.
    #[test]
    fn sent_checked_and_asked() {
        let img = image((PIECE >> 12) * 2 + 3);
        let doc = release_doc(&img, &SEED);
        let mut d = Dev { holds: vec![*blake3::hash(&progs()[0].1).as_bytes()], ..Default::default() };
        let mut last = (String::new(), 0, 0);
        let mut said = Vec::new();
        let mut fetched = Vec::new();
        let sent = send_for(&mut d, &doc, &img, "husky", &mut source(&mut fetched), &mut |w, a, b| {
            said.push(w.to_string());
            last = (w.to_string(), a, b)
        }, &key()).unwrap();
        assert_eq!(fetched, ["gpu", "pcie1"]);
        assert_eq!(sent.carried, Carried::Programs { sent: 2, held: 1, all: 3 });
        assert!(said.contains(&"sending ferros's programs: A#1 of A#3".to_string()) && said.contains(&"sending ferros's programs: A#2 of A#3".to_string()) && said.contains(&"ferros's programs: A#3 of A#3".to_string()), "{said:?}");
        assert!(d.wants.iter().all(|w| w.2.len() as u64 == w.1));
        assert_eq!(carried_words(&sent.carried), "ferros's programs: A#3 of A#3: A#2 sent, A#1 on the device already");
        let st = sent.state;
        assert_eq!(st.phase, phase::READY);
        assert!(d.asked);
        assert_eq!(d.pieces, 3);
        assert_eq!(last, ("sending the boot image".to_string(), img.len() as u64, img.len() as u64));
        assert!(words(&st).contains("approve it on the device"), "{}", words(&st));
        assert!(words(&st).contains("G#5A5A5A5A") && words(&st).contains("from slot a"), "{}", words(&st));
    }

    /// Board values go with the programs (made-up bytes): the device asks for each by its BLAKE3, one it holds is neither fetched nor sent, two names of the same bytes go once, and bytes that are not the release's stop here; the release's set id moves with them, so a device running the same kernel and programs without them is offered the release again.
    #[test]
    fn board_values_sent_with_the_programs() {
        let img = image(4);
        let (fw, config, nvm) = (vec![0x5Au8; 86016], vec![0xC3u8; 972], vec![0x77u8; 40]);
        let values = [("cam.tof.fw", fw.clone()), ("cam.tof.config", config.clone()), ("cam.tof.nvm", nvm.clone()), ("cam.tof.nvm.copy", nvm.clone())];
        let doc = release_doc_with(&img, &SEED, &values);
        let all: Vec<(String, Vec<u8>)> = progs().into_iter().map(|(n, b)| (n.to_string(), b)).chain(values.iter().map(|(n, b)| (n.to_string(), b.clone()))).collect();
        let mut fetched = Vec::new();
        let mut d = Dev { holds: progs().iter().map(|(_, b)| *blake3::hash(b).as_bytes()).chain([*blake3::hash(&config).as_bytes()]).collect(), ..Default::default() };
        let sent = send_for(&mut d, &doc, &img, "husky", &mut |c: &Capsule| {
            fetched.push(c.name.clone());
            all.iter().find(|(_, b)| blake3::hash(b).as_bytes() == &c.blake3).map(|(_, b)| b.clone()).ok_or_else(|| "not here".to_string())
        }, &mut |_, _, _| {}, &key()).unwrap();
        assert_eq!(fetched, ["cam.tof.fw", "cam.tof.nvm"]);
        assert_eq!(sent.carried, Carried::Programs { sent: 2, held: 4, all: 6 });
        assert_eq!(sent.state.phase, phase::READY);
        assert_eq!(d.wants.iter().map(|w| w.2.clone()).collect::<Vec<_>>(), [fw.clone(), nvm.clone()]);
        // A tampered value: stopped on this computer.
        let mut d = Dev::default();
        let r = send_for(&mut d, &doc, &img, "husky", &mut |c: &Capsule| {
            let mut b = all.iter().find(|(_, b)| blake3::hash(b).as_bytes() == &c.blake3).map(|(_, b)| b.clone()).ok_or_else(|| "not here".to_string())?;
            if c.name == "cam.tof.fw" {
                b[9] ^= 1;
            }
            Ok(b)
        }, &mut |_, _, _| {}, &key());
        assert!(matches!(r, Err(Stop::Here(s)) if s.contains("cam.tof.fw is not the release's")));
        // The set id: the programs' alone for a release with none, another with values.
        let with = Release::verify(&doc, &key()).unwrap();
        let bare = Release::verify(&release_doc(&img, &SEED), &key()).unwrap();
        assert_ne!(release_set(&with, &Board::husky()), release_set(&bare, &Board::husky()));
        let caps: Vec<Capsule> = progs().into_iter().map(|(n, b)| Capsule { name: n.into(), size: b.len() as u64, blake3: *blake3::hash(&b).as_bytes() }).collect();
        assert_eq!(release_set(&bare, &Board::husky()), ferros_kist::system::set_id(&caps));
        let running = Running { commit: [0x5A; 20], installed: true, board: Some(Board::husky()), words: String::new(), phase: 0, locked: Some(true), set: Some(release_set(&bare, &Board::husky())) };
        assert_eq!(standing(&running, &with), Standing::Programs);
        assert_eq!(standing(&Running { set: Some(release_set(&with, &Board::husky())), ..running }, &with), Standing::Current);
    }

    /// A kernel from before the programs rode with it (the Pro's first update): its door answers Read [15] as it never heard of it, the image goes alone, nothing is fetched, and the words say to update once more.
    #[test]
    fn a_kernel_before_programs_takes_the_image_alone() {
        let img = image(4);
        let doc = release_doc(&img, &SEED);
        let mut d = Dev { old: true, ..Default::default() };
        let mut fetched = Vec::new();
        let sent = send_for(&mut d, &doc, &img, "husky", &mut source(&mut fetched), &mut |_, _, _| {}, &key()).unwrap();
        assert_eq!((sent.carried.clone(), sent.state.phase), (Carried::ImageAlone, phase::READY));
        assert!(fetched.is_empty());
        assert!(carried_words(&sent.carried).contains("update once more"));
    }

    /// A program whose bytes are not the release's stops here, before a byte of it crosses the cable.
    #[test]
    fn a_wrong_program_stops_here() {
        let img = image(4);
        let doc = release_doc(&img, &SEED);
        let mut d = Dev::default();
        let r = send_for(&mut d, &doc, &img, "husky", &mut |_| Ok(vec![9u8; 3]), &mut |_, _, _| {}, &key());
        assert!(matches!(r, Err(Stop::Here(s)) if s.contains("is not the release's")));
        assert!(d.wants.iter().all(|w| w.2.is_empty()));
    }

    /// Refused on this computer, nothing offered: an image not the release's, an image with no AVB footer, a release another key signed, a board the release has no image for.
    #[test]
    fn refused_here() {
        let img = image(4);
        let doc = release_doc(&img, &SEED);
        let mut changed = img.clone();
        changed[9] ^= 1;
        let mut d = Dev::default();
        assert!(matches!(send_for(&mut d, &doc, &changed, "husky", &mut |_| Err("no".into()), &mut |_, _, _| {}, &key()), Err(Stop::Here(s)) if s.contains("not the release's boot image")));
        let mut bare = img.clone();
        let n = bare.len();
        bare[n - 64] = 0;
        let bare_doc = release_doc(&bare, &SEED);
        assert!(matches!(send_for(&mut d, &bare_doc, &bare, "husky", &mut |_| Err("no".into()), &mut |_, _, _| {}, &key()), Err(Stop::Here(s)) if s.contains("AVB footer")));
        let other = release_doc(&img, &[22; 32]);
        assert!(matches!(send_for(&mut d, &other, &img, "husky", &mut |_| Err("no".into()), &mut |_, _, _| {}, &key()), Err(Stop::Here(s)) if s.contains("another key")));
        assert!(matches!(send_for(&mut d, &doc, &img, "akita", &mut |_| Err("no".into()), &mut |_, _, _| {}, &key()), Err(Stop::Here(s)) if s.contains("no boot image for this board")));
        // The real key: this test's release is not the ferros key's, and before that key's bundle is pinned no release is taken at all.
        let want = if ferros_kist::native::FERROS_BUNDLE.is_empty() { "pins no bundle for the ferros key" } else { "another key" };
        assert!(matches!(send(&mut d, &doc, &img, "husky", &mut |_| Err("no".into()), &mut |_, _, _| {}), Err(Stop::Here(s)) if s.contains(want)));
        assert!(!d.offered);
    }

    /// The device's own check refuses (the rollback index below the running image's, say): its words come back, and no approve is asked.
    #[test]
    fn refused_by_the_device() {
        let img = image(4);
        let doc = release_doc(&img, &SEED);
        let mut d = Dev { refuse: Some("the image's rollback index is below the running image's".into()), ..Default::default() };
        let mut fetched = Vec::new();
        let r = send_for(&mut d, &doc, &img, "husky", &mut source(&mut fetched), &mut |_, _, _| {}, &key()).map(|s| s.state);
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
        assert_eq!(send_for(&mut Old, &doc, &img, "husky", &mut |_| Err("no".into()), &mut |_, _, _| {}, &key()), Err(Stop::Device("this door has no A/B updater".into())));
    }

    /// A staged release (publish.sh's directory) fetched for a board: the document verified against the ferros key, so this test's own release is refused there; the file named by its BLAKE3.
    #[test]
    fn fetch_checks_the_key() {
        let img = image(4);
        let dir = std::env::temp_dir().join(format!("ferros-flash-test-update-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("release.vsf"), release_doc(&img, &SEED)).unwrap();
        let e = fetch(dir.to_str().unwrap(), "husky").unwrap_err();
        // Before the ferros key's bundle is pinned no release is taken at all; once it is, this one is another key's.
        let want = if ferros_kist::native::FERROS_BUNDLE.is_empty() { "pins no bundle for the ferros key" } else { "another key" };
        assert!(e.contains(want), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
