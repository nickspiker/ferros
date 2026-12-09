//! The installer's stations driven for the window (docs/FLASHER.md "The installer", "The agreed road"): each job a thread on tools/flash's install.rs, telling the window what happened as `Up` and writing every record into the run's own log as it goes.
//! No job waits on the person: a job reads, or acts on the one go the window holds (the person's press of "Install ferros"), and ends; the window starts the next one when the person answers or when the device changes on the cable (detect.rs), so the phone's state is the button.
//! While a job holds the phone the detector opens nothing (detect.rs `hold`), so the two never claim the same interface.

use std::sync::Arc;

use ferros_flash::adb;
use ferros_flash::board::Board;
use ferros_flash::devlog;
use ferros_flash::door::{Door, DoorState, LinkDoor};
use ferros_flash::factory::{self, Factory};
use ferros_flash::fastboot::{self, Fastboot, LockYes};
use ferros_flash::install::{self, Android, Bootloader, Lock, Report, Resume, Stop};
use ferros_flash::release::{Release, Role};
use ferros_flash::runlog::{self, Ev, Level};
use ferros_flash::update::{self, Restart, Running};
use ferros_flash::usb::{self, Seen, Usb};

use crate::{Log, detect, note};

/// What a job tells the window.
pub enum Up {
    /// The phone shows "Allow USB debugging?".
    Prompt,
    /// Station 0's outcome and its words for the person.
    Android(Android, String),
    /// Station 1's outcome, the bootloader named and its lock read before anything is written.
    Bootloader(Bootloader),
    /// The unlock request is on the phone's screen.
    Unlocking,
    /// The phone says it is unlocked.
    Unlocked,
    /// Still locked after the request (declined on its screen): the bootloader's words.
    StillLocked(String),
    /// The phone went off the cable after the unlock request; it comes back in its bootloader.
    Away,
    /// The writing has begun: the install screen.
    Installing,
    /// An install step begins: which station, and its title in the guide's words.
    Step(Station, String),
    Progress { what: String, done: u64, total: u64 },
    /// A device running ferros and where it stands.
    Door(DoorState, Resume),
    /// The door does not name its board and this step needs it.
    NeedBoard,
    /// Everything thru the door is done (the device's own words are in the log, from `install::status`).
    Installed,
    /// The release can lock this board: the window sends the lock when this job ends.
    LockOffer(Board),
    /// The lock request is on the device's own screen.
    Locking,
    /// It cannot, and why: the phone stays unlocked.
    LockNotReady(String),
    Lock(Lock),
    /// What the ferros on the cable runs, read thru its door on the welcome (update.rs `running`), or why it could not be read.
    Version(Result<Running, String>),
    /// The update road began: its screen.
    Updating,
    /// The release and its image are on the device, checked there, and its approve asked on its screen (the device's words are in the log).
    Approve,
    /// Restart was pressed before the update was written: what the device waits for.
    NotYet(String),
    /// The restart into the written update was sent.
    Restarting,
    /// The device back on USB after the restart, read again.
    Updated(Running),
    /// "Save device log": the device's own log kept on this computer (ferros_flash devlog.rs), or why not in the device's or this computer's words.
    DeviceLog(Result<devlog::Saved, String>),
    /// The job stopped here: nothing after it was done.
    Stop(Stop),
    /// A record of level error went into the log (the consent box's "only when something fails").
    Error,
    /// The job ended.
    End,
}

/// The stations a job names as it starts each (`Wire::step`): the install screen says the station's title and the one line of what the person does during it (`hint`), and the whole run's bar weighs it (whole.rs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Station {
    /// Google's factory image: downloaded (or found on this computer) and checked.
    Fetch,
    /// Google's base flashed: its bootloader, its radio, the partitions ferros reads.
    Base,
    /// The ferros key and the signed boot image on both slots, then the restart into ferros.
    Ferros,
    /// The device away while it starts ferros, until ferros is on USB.
    WaitFerros,
    /// The install door's state read.
    Ask,
    /// The device's own partitions read whole and kept on this computer.
    Backup,
    /// Both boot slots read back and checked.
    Slots,
    /// The carve, then the device's restart.
    Carve,
    /// The device away while ferros makes its vault, until it is on USB again.
    WaitVault,
    /// The firmware and the calibration stored in the vault.
    Firmware,
    /// The release's programs stored in the vault.
    Capsules,
    /// The device's own status read into the log.
    Status,
    /// The lock's restart into the bootloader thru the door.
    ToBootloader,
    /// The lock request answered on the device's own screen.
    Confirm,
    /// The update's boot image fetched and checked here.
    Image,
    /// The update handed thru the door.
    Hand,
}

impl Station {
    /// What the person does while the station runs, said under its title on the install (or update) screen; each station its own (the owner, 2026-12-06: the download's line read wrong once the download was past).
    pub fn hint(self) -> &'static str {
        match self {
            Station::Fetch => "Leave the device on the cable. It stays in its bootloader while Google's image downloads and is checked, which can take a while; that is normal.",
            Station::Base | Station::Ferros => "Leave the device on the cable; it restarts by itself.",
            Station::WaitFerros => "The device is starting ferros for the first time. The ring below says restarting until it is back on the cable, then shows the ferros mark.",
            Station::Ask => "ferros says over the cable whether the device has its partition, its vault and its programs yet.",
            Station::Backup => "Leave the device on the cable. These partitions are the device's own (its radio's identity, its sensors' factory calibration), kept on this computer before anything on the device changes.",
            Station::Slots => "Leave the device on the cable. Each boot slot is read back from the device and checked against the release's image.",
            Station::Carve => "Leave the device on the cable. It writes its new partition table, reads it back, and restarts by itself.",
            Station::WaitVault => "The device is restarting into ferros, which makes its vault on the new partition. The ring below says restarting until it is back on the cable.",
            Station::Firmware => "Leave the device on the cable. Each piece goes into ferros's vault and is read back.",
            Station::Capsules => "Leave the device on the cable. Each program is checked against the ferros key here, and again by the device as it is stored.",
            Station::Status => "The device's answer goes into this run's log.",
            Station::ToBootloader => "The device restarts into its bootloader by itself.",
            Station::Confirm => "Answer on the device's own screen.",
            Station::Image => "The release's boot image is fetched and checked against its BLAKE3 here.",
            Station::Hand => "Leave the device on the cable while the update goes to it.",
        }
    }
}

/// The download's progress words, which the whole run's bar reads to tell the download from the check (whole.rs).
pub const DOWNLOADING: &str = "downloading from Google";

/// The window's end of a job: where its words go.
pub type Tell = Arc<dyn Fn(Up) + Send + Sync>;

/// What every job needs: the run's log, the signed release and where its files are, and the way back to the window.
#[derive(Clone)]
pub struct Job {
    pub log: Log,
    pub release: Release,
    pub base: String,
    pub tell: Tell,
}

/// The library's `Report` for a job: each record into the run's log before the station goes on, an error also told to the window, progress told in 2^8 steps a step name so a 4 GB download is a few hundred events and not one a read.
struct Wire {
    log: Log,
    tell: Tell,
    last: (String, u64),
}

impl Wire {
    fn of(j: &Job) -> Wire {
        Wire { log: j.log.clone(), tell: j.tell.clone(), last: (String::new(), u64::MAX) }
    }
    fn step(&mut self, station: Station, words: &str) {
        note(&self.log, Ev::info("step", "{}").t(words));
        (self.tell)(Up::Step(station, words.to_string()));
    }
}

impl Report for Wire {
    fn ev(&mut self, ev: Ev) {
        let error = ev.level() == Level::Error;
        note(&self.log, ev);
        if error {
            (self.tell)(Up::Error);
        }
    }
    fn progress(&mut self, what: &str, done: u64, total: u64) {
        // WHY: a total of zero (an empty partition, a step with nothing to store) would divide by zero. PROOF: `ingest` reports `n` values and `read_part` the partition's blocks, both zero when there is nothing.
        let at = if total == 0 { 1 << 8 } else { (done << 8) / total };
        if self.last.1 != at || self.last.0 != what {
            self.last = (what.to_string(), at);
            (self.tell)(Up::Progress { what: what.to_string(), done, total });
        }
    }
}

/// The library's `Report` for a check the window makes itself (install.rs `space_check`): each record into the run's log, no progress.
pub struct Note(pub Log);

impl Report for Note {
    fn ev(&mut self, ev: Ev) {
        note(&self.0, ev);
    }
    fn progress(&mut self, _: &str, _: u64, _: u64) {}
}

/// Tells the window the job ended and lets the detector open devices again, however the job ended (a panic included).
struct End(Tell);

impl Drop for End {
    fn drop(&mut self) {
        detect::hold(false);
        (self.0)(Up::End);
    }
}

fn spawn(name: &str, j: Job, body: impl FnOnce(&Job) -> Result<(), Stop> + Send + 'static) {
    detect::hold(true);
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let _end = End(j.tell.clone());
            if let Err(s) = body(&j) {
                (j.tell)(Up::Stop(s));
            }
        })
        .expect("a station's thread");
}

/// "Save device log" (docs/FLASHER.md "The device's own log"): the device's log read thru its door and kept beside this computer's runs, on its own thread as a station is, so nothing else opens the device meanwhile; the outcome in the run's own log first, then to the window.
/// It needs no release, so it is not a `Job`: only the run's log and the window's ear.
pub fn device_log(log: Log, tell: Tell) {
    detect::hold(true);
    std::thread::Builder::new()
        .name("device log".into())
        .spawn(move || {
            let _end = End(tell.clone());
            let r = LinkDoor::open()
                .map_err(|e| install::door_stop("device log")(e).to_string())
                .and_then(|mut d| devlog::save(&mut d, &runlog::default_dir(), devlog::ENTRIES, vsf::eagle_time_oscillations()));
            match &r {
                Ok(s) => note(&log, Ev::info("device_log", "the device's log kept: {}, A#{} bytes").t(&s.path.display().to_string()).n(s.size).u("size", s.size).hash("log", &s.blake3)),
                Err(e) => note(&log, Ev::warn("device_log", "the device's log not kept: {}").t(e)),
            }
            tell(Up::DeviceLog(r));
        })
        .expect("the device log's thread");
}

/// The name this computer gives itself on the phone's Allow prompt (the CLI's).
fn computer_name() -> String {
    let host = std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_else(|_| "computer".into());
    format!("ferros-flash@{host}")
}

fn gone(step: &'static str) -> impl Fn(String) -> Stop {
    move |why| Stop::Gone { step, why }
}

fn phone(step: &'static str) -> impl Fn(String) -> Stop {
    move |why| Stop::Phone { step, why }
}

/// Station 0: the phone in Android over ADB (the Allow prompt when this computer is new to it), its facts, and when it is ready, the restart into its bootloader; `refused`: the bootloader refused unlocking earlier in this run (install.rs `judge`).
pub fn android(j: Job, refused: bool) {
    spawn("android", j, move |j| {
        let f = usb::wait_adb(install::COME_BACK).map_err(gone("android"))?;
        let key = adb::Key::load_or_make(&runlog::tool_dir().join("adb.key.vsf")).map_err(Stop::Computer)?;
        let u = Usb::open_noting(&f, &mut |ev| note(&j.log, ev)).map_err(|e| e.stop("android"))?;
        let mut w = Wire::of(j);
        let tell = j.tell.clone();
        let out = install::android(u, &key, &computer_name(), &j.release, refused, || tell(Up::Prompt), &mut w)?;
        let words = out.words(&j.release);
        (j.tell)(Up::Android(out, words));
        Ok(())
    });
}

/// After the person's press of "Install ferros": the bootloader read and told to the window, the unlock request when it is locked, then everything that writes, in order, to the lock's offer.
pub fn erase_and_install(j: Job) {
    spawn("install", j, |j| {
        let f = usb::wait_fastboot("", install::COME_BACK).map_err(gone("name"))?;
        let serial = f.serial.clone();
        let mut fb = Fastboot::new(Usb::open(&f).map_err(phone("name"))?, Board::akita());
        let mut w = Wire::of(j);
        let out = install::bootloader(&mut fb, &serial, &mut w)?;
        (j.tell)(Up::Bootloader(out.clone()));
        let board = match out {
            // A board this release has no Google base for stops here, before the unlock's wipe: nothing is written.
            Bootloader::Locked { board, .. } | Bootloader::Unlocked { board } if j.release.base(&board.product).is_none() => return Err(install::base_of(&j.release, &board).unwrap_err()),
            Bootloader::Locked { board, able: true } => {
                note(&j.log, Ev::info("lock", "sent flashing unlock"));
                (j.tell)(Up::Unlocking);
                match fb.unlock() {
                    Ok(_) => {}
                    Err(fastboot::Error::Pipe(why)) => {
                        note(&j.log, Ev::warn("lock", "the device left the cable after the unlock request: {}").t(&why));
                        (j.tell)(Up::Away);
                        return Ok(());
                    }
                    Err(e) => {
                        note(&j.log, Ev::info("lock", "the unlock request was not taken: {}").t(&e.to_string()));
                        (j.tell)(Up::StillLocked(e.to_string()));
                        return Ok(());
                    }
                }
                match fb.unlocked() {
                    Ok(true) => {
                        note(&j.log, Ev::info("lock", "unlocked"));
                        (j.tell)(Up::Unlocked);
                    }
                    Ok(false) => {
                        note(&j.log, Ev::info("lock", "still locked after the request"));
                        (j.tell)(Up::StillLocked("declined on its screen".into()));
                        return Ok(());
                    }
                    Err(e) => {
                        note(&j.log, Ev::warn("lock", "the device left the cable after the unlock request: {}").t(&e.to_string()));
                        (j.tell)(Up::Away);
                        return Ok(());
                    }
                }
                board
            }
            Bootloader::Unlocked { board } => board,
            // Locked with unlocking off, or not a board: nothing is written; the window says why (told above).
            Bootloader::Locked { able: false, .. } | Bootloader::NotABoard { .. } => return Ok(()),
        };
        (j.tell)(Up::Installing);
        let mut f = fetch(j, &mut w, &board)?;
        w.step(Station::Base, "Google's base: its bootloader, its radio and the parts ferros reads from it");
        let mut reopen = || -> Result<Fastboot<Usb>, String> {
            let found = usb::wait_fastboot(&serial, install::COME_BACK)?;
            Ok(Fastboot::new(Usb::open(&found)?, Board::akita()))
        };
        let (fb, done) = install::base(fb, &mut reopen, &mut f, &j.release, &j.base, &mut w)?;
        note(&j.log, Ev::info("base", "the base is on: bootloader {}, radio {}").t(&done.bootloader).t(&done.baseband));
        w.step(Station::Ferros, "ferros on both boot slots");
        install::ferros(fb, &j.release, &j.base, &mut w)?;
        thru_door(j, &mut w, Some(board), &serial, Some(f))
    });
}

/// A device found already running ferros: thru the door from where it stands (`install::resume`). `board` is what the run knows of it, used only when the door names none.
pub fn resume(j: Job, board: Option<Board>) {
    spawn("resume", j, move |j| {
        (j.tell)(Up::Installing);
        thru_door(j, &mut Wire::of(j), board, "", None)
    });
}

/// The lock, on the person's press of "Install ferros" (`yes`): the device restarted into its bootloader thru the door (or found there), `flashing lock`, the person confirming on the device's own screen, the lock read back; then it starts.
pub fn lock(j: Job, board: Board, yes: LockYes) {
    spawn("lock", j, move |j| {
        let mut w = Wire::of(j);
        let seen = usb::scan().map_err(Stop::Computer)?;
        if seen.iter().any(|s| matches!(s, Seen::Ferros { .. })) {
            w.step(Station::ToBootloader, "Restarting into the bootloader");
            let mut door = LinkDoor::open().map_err(install::door_stop("lock"))?;
            door.reboot_bootloader().map_err(install::door_stop("lock"))?;
        }
        let f = usb::wait_fastboot("", install::COME_BACK).map_err(gone("lock"))?;
        let mut fb = Fastboot::new(Usb::open(&f).map_err(phone("lock"))?, board);
        w.step(Station::Confirm, "Confirm on the device");
        (j.tell)(Up::Locking);
        let out = install::lock(&mut fb, &j.release, yes, &mut w)?;
        (j.tell)(Up::Lock(out));
        let _ = fb.reboot();
        Ok(())
    });
}

/// Google's factory image for the board, from this computer when it is here (checked again) or from Google's own URL, opened in place.
fn fetch(j: &Job, w: &mut Wire, board: &Board) -> Result<Factory, Stop> {
    let base = install::base_of(&j.release, board)?.clone();
    w.step(Station::Fetch, &format!("Google's factory image for the {} ({})", board.model, base.build.to_uppercase()));
    let (path, how) = factory::fetch(&base, &factory::cache_dir(), &mut |stage, d, t| w.progress(if stage == 0 { DOWNLOADING } else { "checking it against Google's SHA-256" }, d, t)).map_err(Stop::Computer)?;
    note(&j.log, Ev::info("base", "Google's factory image ({}) at {}").t(&format!("{how:?}")).t(&path.display().to_string()).id("build", &base.build).u("bytes", base.size));
    Factory::open(&path).map_err(Stop::Computer)
}

/// Station 3 from wherever the device stands: the backup, both slots read back and the carve (a device with no ferros partition), the firmware and the capsules (one with a vault and no init), the status; then the lock's offer.
fn thru_door(j: &Job, w: &mut Wire, board: Option<Board>, serial: &str, given: Option<Factory>) -> Result<(), Stop> {
    w.step(Station::WaitFerros, "Waiting for ferros on USB");
    usb::wait_ferros(install::COME_BACK * 2).map_err(gone("door"))?;
    let mut door = LinkDoor::open().map_err(install::door_stop("door"))?;
    w.step(Station::Ask, "Asking ferros where the install stands");
    let st = door.state().map_err(install::door_stop("door"))?;
    let mut ev = Ev::info("door", "the install door: {}").t(&st.words).flag("open", st.open).flag("ferros_partition", st.ferros_partition).flag("vault", st.vault).flag("init", st.init);
    if let Some(b) = &st.board {
        ev = ev.id("product", &b.product);
    }
    note(&j.log, ev);
    // The board the door names; the run's own (the bootloader's, or the person's answer) only when it names none.
    let board = st.board.clone().or(board);
    let at = install::resume(&st);
    (j.tell)(Up::Door(st.clone(), at.clone()));
    match at {
        Resume::Installed => {
            drop(door);
            return offer_lock(j, board);
        }
        Resume::NoVault => return Err(Stop::Mismatch { step: "door", why: format!("the device has its ferros partition but no vault open ({}): restart it and run this again", st.words) }),
        Resume::Backup | Resume::Firmware => {}
    }
    let Some(board) = board else {
        (j.tell)(Up::NeedBoard);
        return Ok(());
    };
    let mut f = match given {
        Some(f) => f,
        None => fetch(j, w, &board)?,
    };
    let persist = if at == Resume::Backup {
        w.step(Station::Backup, "Copying the device's calibration data to this computer");
        let (b, persist) = install::backup(&mut door, &board, serial, &install::backup_dir(), w)?;
        note(&j.log, Ev::info("backup", "kept: {}, A#{} partitions").t(&b.path.display().to_string()).n(b.parts.len() as u64));
        w.step(Station::Slots, "Both boot slots read back");
        install::check_slots(&mut door, &j.release, &board, w)?;
        w.step(Station::Carve, "The carve: userdata shrinks, ferros takes the rest");
        install::carve(&mut door, &board, w)?;
        drop(door);
        w.step(Station::WaitVault, "Waiting for ferros to make its vault");
        usb::wait_ferros(install::COME_BACK * 2).map_err(gone("carve"))?;
        door = LinkDoor::open().map_err(install::door_stop("door"))?;
        persist
    } else {
        let p = install::latest_backup(&install::backup_dir(), &board.product).ok_or_else(|| Stop::Computer("no backup of this device on this computer: its calibration is needed for the sensors".into()))?;
        let parts = install::read_backup(&std::fs::read(&p).map_err(|e| Stop::Computer(format!("{}: {e}", p.display())))?).map_err(Stop::Computer)?;
        note(&j.log, Ev::info("backup", "persist from {}").t(&p.display().to_string()));
        parts.into_iter().find(|(n, _)| n == "persist").map(|(_, b)| b).ok_or_else(|| Stop::Computer(format!("{} holds no persist", p.display())))?
    };
    w.step(Station::Firmware, "The firmware ferros takes from Google's image and the device's calibration");
    install::ingest(&mut door, &mut f, &board, &persist, w)?;
    // The release's board values (docs/FLASHER.md "Board values"), in the same station: a driver's inputs the release carries, stored as the firmware's pieces are.
    install::values(&mut door, &j.release, &j.base, &board, w)?;
    w.step(Station::Capsules, "ferros's programs, into its vault");
    install::capsules(&mut door, &j.release, &j.base, &board, w)?;
    w.step(Station::Status, "Asking the device how it is");
    install::status(&mut door, w)?;
    (j.tell)(Up::Installed);
    drop(door);
    offer_lock(j, Some(board))
}

/// The CLI's words when the release cannot lock the board.
const CANNOT_LOCK: &str = "This release cannot lock the device yet (it carries no ferros-signed vbmeta for this build), so it stays unlocked.";

/// The lock is offered only when the release carries a ferros-signed vbmeta for the board (install.rs `lock` refuses it otherwise); a board the run does not know is asked for only when some board has one.
fn offer_lock(j: &Job, board: Option<Board>) -> Result<(), Stop> {
    let can = |product: &str| j.release.find(Role::Vbmeta, product, "").is_some();
    match board {
        Some(b) if can(&b.product) => (j.tell)(Up::LockOffer(b)),
        Some(_) => (j.tell)(Up::LockNotReady(CANNOT_LOCK.into())),
        None if j.release.artefacts.iter().any(|a| a.role == Role::Vbmeta) => (j.tell)(Up::NeedBoard),
        None => (j.tell)(Up::LockNotReady(CANNOT_LOCK.into())),
    }
    Ok(())
}

/// The update station's stop as the window's: refused here or by the device (its words), or the door's own error.
fn update_stop(e: update::Stop) -> Stop {
    match e {
        update::Stop::Door(d) => install::door_stop("update")(d),
        e => Stop::Mismatch { step: "update", why: e.to_string() },
    }
}

/// The ferros on the cable read thru its door (update.rs `running`): on the welcome, before anything is pressed, and again when it comes back after an update's restart (`after`).
/// Nothing is written; a door that cannot say is told as words, not as a stop, and the welcome stays the install's.
pub fn version(j: Job, after: bool) {
    spawn("version", j, move |j| {
        let r = LinkDoor::open().map_err(install::door_stop("version")).and_then(|mut d| update::running(&mut d, &mut Wire::of(j)).map_err(update_stop)).map(|r| lock_from_runs(j, r));
        match (r, after) {
            (Ok(r), true) => (j.tell)(Up::Updated(r)),
            (Err(s), true) => return Err(s),
            (r, false) => {
                if let Err(s) = &r {
                    note(&j.log, Ev::warn("version", "the ferros on the device did not say its version: {}").t(&s.to_string()));
                }
                (j.tell)(Up::Version(r.map_err(|s| s.to_string())))
            }
        }
        Ok(())
    });
}

/// A door that does not say the bootloader's lock (a kernel before its state bits 6-7) has it filled from this computer's runs (runlog `lock_seen`): how they last left a device of this board, recorded as such.
fn lock_from_runs(j: &Job, mut r: Running) -> Running {
    if let (None, Some(b)) = (r.locked, &r.board) {
        r.locked = runlog::lock_seen(&runlog::default_dir(), &b.product);
        match r.locked {
            Some(l) => note(&j.log, Ev::info("version", "the device's door does not say its bootloader's lock; this computer's runs last saw a {} {}").t(&b.product).t(if l { "locked" } else { "unlocked" }).flag("locked", l).flag("from_runs", true)),
            None => note(&j.log, Ev::info("version", "the device's door does not say its bootloader's lock, and no run here saw a {}'s").t(&b.product)),
        }
    }
    r
}

/// The update, on the person's press of "Update to G#...": the board's boot image for the release the window showed (`doc`, fetched by its BLAKE3), checked here and handed thru the door a piece at a time with the programs the device asks for (each fetched by its BLAKE3, the count on the progress line: "sending ferros's programs: A#12 of A#22"), the device's own check read, the approve asked on its screen (update.rs `send`; docs/FLASHER.md "The programs ride with the kernel").
pub fn update(j: Job, doc: Vec<u8>, board: Board) {
    spawn("update", j, move |j| {
        (j.tell)(Up::Updating);
        let mut w = Wire::of(j);
        w.step(Station::Image, &format!("The release's boot image for the {}", board.model));
        let image = update::image_for(&j.base, &doc, &board.product).map_err(Stop::Computer)?;
        note(&j.log, Ev::info("update", "the boot image for {}: A#{} bytes").t(&board.product).n(image.len() as u64).id("product", &board.product).hash("image", blake3::hash(&image).as_bytes()));
        w.step(Station::Hand, "Handing it and ferros's programs to ferros on the device");
        let mut door = LinkDoor::open().map_err(install::door_stop("update"))?;
        let mut programs = update::programs_from(&j.base, &doc).map_err(Stop::Computer)?;
        let sent = update::send(&mut door, &doc, &image, &board.product, &mut programs, &mut |what, a, b| w.progress(what, a, b)).map_err(update_stop)?;
        note(&j.log, Ev::info("update", "{}").t(&update::carried_words(&sent.carried)));
        let st = sent.state;
        let words = update::words(&st);
        note(&j.log, Ev::info("update", "{}").t(&words).u("phase", st.phase as u64).hash("image", &st.image));
        (j.tell)(Up::Approve);
        Ok(())
    });
}

/// Restart pressed: the update's state read once and the restart sent only when it is written (update.rs `restart`); then the device waited for off the cable and back on in the new ferros, and read again.
pub fn restart(j: Job) {
    spawn("restart", j, |j| {
        let mut door = LinkDoor::open().map_err(install::door_stop("restart"))?;
        match update::restart(&mut door).map_err(update_stop)? {
            Restart::NotYet(words) => {
                note(&j.log, Ev::info("update", "restart pressed before the update was written: {}").t(&words));
                (j.tell)(Up::NotYet(words));
                return Ok(());
            }
            Restart::Restarting => {
                note(&j.log, Ev::info("update", "written and switched to; the restart sent"));
                (j.tell)(Up::Restarting);
            }
        }
        drop(door);
        usb::wait(install::COME_BACK, |seen| (!seen.iter().any(|s| matches!(s, Seen::Ferros { .. }))).then_some(())).map_err(gone("restart"))?;
        usb::wait_ferros(install::COME_BACK * 2).map_err(gone("restart"))?;
        let mut door = LinkDoor::open().map_err(install::door_stop("restart"))?;
        let r = update::running(&mut door, &mut Wire::of(j)).map_err(update_stop)?;
        (j.tell)(Up::Updated(r));
        Ok(())
    });
}
