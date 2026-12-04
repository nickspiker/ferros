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
        Ok(DoorState { open: s.open, ferros_partition: s.ferros_partition, vault: s.vault, init: s.init, board, words: format!("{}{}", s.words, if s.development { " (the development override)" } else { "" }) })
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
}
