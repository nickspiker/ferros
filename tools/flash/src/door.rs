//! The install door as the stations use it (docs/FLASHER.md "The installer", station 3; the wire is ferros-link's `door`): a trait, so the stations run against a device thru ferros-link (`LinkDoor`, with the `usb` feature) and against a device made of memory in the tests.

/// LU 0's GPT as `Gpt::read` takes it.
#[derive(Clone, Debug, PartialEq)]
pub struct GptEnds {
    pub head: Vec<u8>,
    pub tail: Vec<u8>,
    pub tail_lba: u64,
}

/// The door's state, as the device tells it whatever the state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DoorState {
    pub open: bool,
    pub ferros_partition: bool,
    pub vault: bool,
    pub init: bool,
    /// The board the door names (its state bits 4-5), so a device found running ferros needs no question; None from a door that names none.
    pub board: Option<crate::board::Board>,
    /// The bootloader's lock as the device's bootloader told this boot (state bits 6-7): Some(true) locked, Some(false) unlocked, None not known or not said (a kernel before the bits).
    pub locked: Option<bool>,
    pub words: String,
}

/// One process as the door's typed records give it (the kernel's process.rs `status_records`).
#[derive(Clone, Debug, PartialEq)]
pub struct Process {
    pub name: String,
    pub state: ProcState,
    pub kist: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ProcState {
    /// Alive, not petting its watchdog.
    Alive,
    /// Running, petting it.
    Running,
    Ending,
    Held,
    /// A state this installer does not know (a newer kernel): its number.
    Other(u8),
}

impl ProcState {
    pub fn of(b: u8) -> ProcState {
        match b {
            0 => ProcState::Alive,
            1 => ProcState::Running,
            2 => ProcState::Ending,
            3 => ProcState::Held,
            n => ProcState::Other(n),
        }
    }

    pub fn words(self) -> String {
        match self {
            ProcState::Alive => "alive, not petting its watchdog".into(),
            ProcState::Running => "running".into(),
            ProcState::Ending => "ending".into(),
            ProcState::Held => "held".into(),
            ProcState::Other(n) => format!("state A#{n}"),
        }
    }
}

/// The A/B updater's state as the device holds it (the door's Read [11]; the kernel's update.rs): its phase (`ferros_link::door::phase`'s numbers, mirrored in `phase` here), the bytes taken and in all, the release's and the running kernel's commits, the approve's number while it waits, the slot booted, the image's BLAKE3 and the kernel's words.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UpdateState {
    pub phase: u8,
    pub got: u64,
    pub size: u64,
    pub release: [u8; 20],
    pub running: [u8; 20],
    pub arg: u64,
    pub booted: u8,
    pub image: [u8; 32],
    pub words: String,
}

/// One of ferros's programs the device asks for (the door's Read [15]): its capsule's BLAKE3, its length, the bytes the device holds of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wanted {
    pub blake3: [u8; 32],
    pub size: u64,
    pub got: u64,
}

/// The programs a release carries as the device holds them (the door's Read [15]; the kernel's update.rs `programs`; docs/FLASHER.md "The programs ride with the kernel"): the running set's id (zeros on the plain names), the release's, how many in all and here, and the ones still to send.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Programs {
    pub phase: u8,
    pub running: [u8; 32],
    pub release: [u8; 32],
    pub all: u32,
    pub here: u32,
    pub wanted: Vec<Wanted>,
}

/// What a door from before the programs answers Read [15] with (ferros-link `door::NO_PROGRAMS`): the caller sends the boot image alone, the way that kernel takes an update.
pub const NO_PROGRAMS: &str = "the ferros on this device takes the boot image alone (a kernel from before 2026-12-07)";

/// The update's phases (the kernel's update.rs).
pub mod phase {
    pub const NONE: u8 = 0;
    pub const STAGING: u8 = 1;
    pub const CHECKING: u8 = 2;
    pub const READY: u8 = 3;
    pub const WRITING: u8 = 4;
    pub const DONE: u8 = 5;
    pub const REFUSED: u8 = 6;
}

/// Why a door call ended without its answer.
#[derive(Clone, Debug, PartialEq)]
pub enum DoorError {
    /// The device answered and refused, or the cable failed: the words.
    Said(String),
    /// No answer within the door's deadline (ferros-link `door::DEADLINE`): its seconds.
    Silent(u64),
}

impl From<String> for DoorError {
    fn from(s: String) -> DoorError {
        DoorError::Said(s)
    }
}

impl From<&str> for DoorError {
    fn from(s: &str) -> DoorError {
        DoorError::Said(s.to_string())
    }
}

/// What a device running ferros that is not yet installed answers.
pub trait Door {
    fn state(&mut self) -> Result<DoorState, DoorError>;
    /// A partition, whole, by its GPT name; `progress(done, total)` in blocks.
    fn read_part(&mut self, name: &str, progress: &mut dyn FnMut(u64, u64)) -> Result<Vec<u8>, DoorError>;
    /// LU 0's GPT.
    fn read_gpt(&mut self) -> Result<GptEnds, DoorError>;
    /// The carved table (the same two ends as `read_gpt`, changed) checked by the device against its flash, and with `write` written, read back and the new partition's fresh regions zeroed; the device's words.
    fn carve(&mut self, carved: &GptEnds, write: bool) -> Result<String, DoorError>;
    fn put(&mut self, key: &str, value: &[u8]) -> Result<(), DoorError>;
    fn get(&mut self, key: &str) -> Result<Option<Vec<u8>>, DoorError>;
    /// False when there was nothing under the key.
    fn remove(&mut self, key: &str) -> Result<bool, DoorError>;
    /// A masked capsule installed (checked once, its seal into the vault's `sealed` list): its seal.
    fn seal(&mut self, capsule: &[u8]) -> Result<[u8; 32], DoorError>;
    /// The processes, typed (Read [6]): what `install::status` reads.
    fn processes(&mut self) -> Result<Vec<Process>, DoorError>;
    /// The processes and their threads in the device's words (Read [7]): for the run's log only.
    fn threads(&mut self) -> Result<String, DoorError>;
    fn reboot(&mut self) -> Result<(), DoorError>;
    /// A restart into the bootloader (the lock request is sent there).
    fn reboot_bootloader(&mut self) -> Result<(), DoorError>;
    /// The A/B updater (answered whatever the door's state; docs/FLASHER.md "Updating while locked" (a)): a release offered (Write [8]), the device's words. A door without it (a device before the updater, a test door) refuses each.
    fn update_offer(&mut self, _release: &[u8]) -> Result<String, DoorError> {
        Err("this door has no A/B updater".into())
    }
    /// A piece of the boot image at byte `at`, in order (Write [9]): the bytes the device holds after it. The last piece is checked before the answer.
    fn update_piece(&mut self, _at: u64, _bytes: &[u8]) -> Result<u64, DoorError> {
        Err("this door has no A/B updater".into())
    }
    /// The approve asked on the device's attest screen (Exec [10]), the device's words.
    fn update_ask(&mut self) -> Result<String, DoorError> {
        Err("this door has no A/B updater".into())
    }
    /// The update's state (Read [11]).
    fn update_state(&mut self) -> Result<UpdateState, DoorError> {
        Err("this door has no A/B updater".into())
    }
    /// The programs the offered release carries as the device holds them (Read [15]); a door without them (a kernel before 2026-12-07, a test door) answers `NO_PROGRAMS`.
    fn update_programs(&mut self) -> Result<Programs, DoorError> {
        Err(NO_PROGRAMS.into())
    }
    /// A piece of a wanted program (Write [16]) at byte `at` of it, in order: the bytes of it the device holds after it.
    fn update_program_piece(&mut self, _blake3: &[u8; 32], _at: u64, _bytes: &[u8]) -> Result<u64, DoorError> {
        Err(NO_PROGRAMS.into())
    }
    /// The person's device log (Read [14], devlog.rs): one VSF document, answered while a person is attested on the device; a door without it (a kernel before the read, a test door) refuses.
    fn log(&mut self, _entries: u32) -> Result<Vec<u8>, DoorError> {
        Err("this door has no log read".into())
    }
    /// How many capsules are about to be stored (Write [13]), for the device's line under its ring; a door without it (a kernel before the op, a test door) takes it as said.
    fn programs(&mut self, _n: u32) -> Result<(), DoorError> {
        Ok(())
    }
}

/// The door over USB (ferros-link), one session held for the station; every exchange under ferros-link's `door::DEADLINE`.
#[cfg(feature = "usb")]
pub struct LinkDoor {
    rt: tokio::runtime::Runtime,
    link: ferros_link::usb::UsbLink,
}

#[cfg(feature = "usb")]
fn link_err(e: ferros_link::door::Error) -> DoorError {
    match e {
        ferros_link::door::Error::Said(s) => DoorError::Said(s),
        ferros_link::door::Error::Silent => DoorError::Silent(ferros_link::door::DEADLINE.as_secs()),
    }
}

#[cfg(feature = "usb")]
impl LinkDoor {
    /// The device running ferros on this computer, a session started on it.
    pub fn open() -> Result<LinkDoor, DoorError> {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| DoorError::Said(e.to_string()))?;
        let link = rt.block_on(ferros_link::door::open()).map_err(link_err)?;
        Ok(LinkDoor { rt, link })
    }
}

#[cfg(feature = "usb")]
impl Door for LinkDoor {
    fn state(&mut self) -> Result<DoorState, DoorError> {
        let s = self.rt.block_on(ferros_link::door::state(&self.link)).map_err(link_err)?;
        let board = s.board.and_then(|b| crate::board::Board::for_product(b.product()));
        Ok(DoorState { open: s.open, ferros_partition: s.ferros_partition, vault: s.vault, init: s.init, board, locked: s.locked, words: format!("{}{}", s.words, if s.development { " (the development override)" } else { "" }) })
    }
    fn read_part(&mut self, name: &str, progress: &mut dyn FnMut(u64, u64)) -> Result<Vec<u8>, DoorError> {
        self.rt.block_on(ferros_link::door::read_part(&self.link, name, progress)).map_err(link_err)
    }
    fn read_gpt(&mut self) -> Result<GptEnds, DoorError> {
        let (head, tail, tail_lba) = self.rt.block_on(ferros_link::door::read_gpt(&self.link)).map_err(link_err)?;
        Ok(GptEnds { head, tail, tail_lba })
    }
    fn carve(&mut self, carved: &GptEnds, write: bool) -> Result<String, DoorError> {
        self.rt.block_on(ferros_link::door::carve(&self.link, &carved.head, &carved.tail, write)).map_err(link_err)
    }
    fn put(&mut self, key: &str, value: &[u8]) -> Result<(), DoorError> {
        self.rt.block_on(ferros_link::door::put(&self.link, key, value)).map_err(link_err)
    }
    fn get(&mut self, key: &str) -> Result<Option<Vec<u8>>, DoorError> {
        self.rt.block_on(ferros_link::door::get(&self.link, key)).map_err(link_err)
    }
    fn remove(&mut self, key: &str) -> Result<bool, DoorError> {
        self.rt.block_on(ferros_link::door::remove(&self.link, key)).map_err(link_err)
    }
    fn seal(&mut self, capsule: &[u8]) -> Result<[u8; 32], DoorError> {
        self.rt.block_on(ferros_link::door::seal(&self.link, capsule)).map_err(link_err)
    }
    fn processes(&mut self) -> Result<Vec<Process>, DoorError> {
        let p = self.rt.block_on(ferros_link::door::processes(&self.link)).map_err(link_err)?;
        Ok(p.into_iter().map(|p| Process { name: p.name, state: ProcState::of(p.state), kist: p.kist }).collect())
    }
    fn threads(&mut self) -> Result<String, DoorError> {
        self.rt.block_on(ferros_link::door::threads(&self.link)).map_err(link_err)
    }
    fn reboot(&mut self) -> Result<(), DoorError> {
        self.rt.block_on(ferros_link::door::reboot(&self.link)).map_err(link_err)
    }
    fn reboot_bootloader(&mut self) -> Result<(), DoorError> {
        self.rt.block_on(ferros_link::door::reboot_bootloader(&self.link)).map_err(link_err)
    }
    fn update_offer(&mut self, release: &[u8]) -> Result<String, DoorError> {
        self.rt.block_on(ferros_link::door::update_offer(&self.link, release)).map_err(link_err)
    }
    fn update_piece(&mut self, at: u64, bytes: &[u8]) -> Result<u64, DoorError> {
        self.rt.block_on(ferros_link::door::update_piece(&self.link, at, bytes)).map_err(link_err)
    }
    fn update_ask(&mut self) -> Result<String, DoorError> {
        self.rt.block_on(ferros_link::door::update_ask(&self.link)).map_err(link_err)
    }
    fn update_state(&mut self) -> Result<UpdateState, DoorError> {
        let s = self.rt.block_on(ferros_link::door::update_state(&self.link)).map_err(link_err)?;
        Ok(UpdateState { phase: s.phase, got: s.got, size: s.size, release: s.release, running: s.running, arg: s.arg, booted: s.booted, image: s.image, words: s.words })
    }
    fn programs(&mut self, n: u32) -> Result<(), DoorError> {
        self.rt.block_on(ferros_link::door::programs(&self.link, n)).map_err(link_err)
    }
    fn update_programs(&mut self) -> Result<Programs, DoorError> {
        let p = self.rt.block_on(ferros_link::door::update_programs(&self.link)).map_err(link_err)?;
        Ok(Programs { phase: p.phase, running: p.running, release: p.release, all: p.all, here: p.here, wanted: p.wanted.into_iter().map(|w| Wanted { blake3: w.blake3, size: w.size, got: w.got }).collect() })
    }
    fn update_program_piece(&mut self, blake3: &[u8; 32], at: u64, bytes: &[u8]) -> Result<u64, DoorError> {
        self.rt.block_on(ferros_link::door::update_program_piece(&self.link, blake3, at, bytes)).map_err(link_err)
    }
    fn log(&mut self, entries: u32) -> Result<Vec<u8>, DoorError> {
        self.rt.block_on(ferros_link::door::log(&self.link, entries)).map_err(link_err)
    }
}
