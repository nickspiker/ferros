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
    pub words: String,
}

/// What a device running ferros that is not yet installed answers.
pub trait Door {
    fn state(&mut self) -> Result<DoorState, String>;
    /// A partition, whole, by its GPT name; `progress(done, total)` in blocks.
    fn read_part(&mut self, name: &str, progress: &mut dyn FnMut(u64, u64)) -> Result<Vec<u8>, String>;
    /// LU 0's GPT.
    fn read_gpt(&mut self) -> Result<GptEnds, String>;
    /// The carved table (the same two ends as `read_gpt`, changed) checked by the device against its flash, and with `write` written, read back and the new partition's fresh regions zeroed; the device's words.
    fn carve(&mut self, carved: &GptEnds, write: bool) -> Result<String, String>;
    fn put(&mut self, key: &str, value: &[u8]) -> Result<(), String>;
    fn get(&mut self, key: &str) -> Result<Option<Vec<u8>>, String>;
    /// False when there was nothing under the key.
    fn remove(&mut self, key: &str) -> Result<bool, String>;
    /// A masked capsule installed (checked once, its seal into the vault's `sealed` list): its seal.
    fn seal(&mut self, capsule: &[u8]) -> Result<[u8; 32], String>;
    /// The processes and their threads, in the device's words.
    fn status(&mut self) -> Result<String, String>;
    fn reboot(&mut self) -> Result<(), String>;
    /// A restart into the bootloader (the lock request is sent there).
    fn reboot_bootloader(&mut self) -> Result<(), String>;
}

/// The door over USB (ferros-link), one session held for the station.
#[cfg(feature = "usb")]
pub struct LinkDoor {
    rt: tokio::runtime::Runtime,
    link: ferros_link::usb::UsbLink,
}

#[cfg(feature = "usb")]
impl LinkDoor {
    /// The device running ferros on this computer, a session started on it.
    pub fn open() -> Result<LinkDoor, String> {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
        let link = rt.block_on(ferros_link::usb::UsbLink::open())?;
        Ok(LinkDoor { rt, link })
    }
}

#[cfg(feature = "usb")]
impl Door for LinkDoor {
    fn state(&mut self) -> Result<DoorState, String> {
        let s = self.rt.block_on(ferros_link::door::state(&self.link))?;
        Ok(DoorState { open: s.open, ferros_partition: s.ferros_partition, vault: s.vault, init: s.init, words: format!("{}{}", s.words, if s.development { " (the development override)" } else { "" }) })
    }
    fn read_part(&mut self, name: &str, progress: &mut dyn FnMut(u64, u64)) -> Result<Vec<u8>, String> {
        self.rt.block_on(ferros_link::door::read_part(&self.link, name, progress))
    }
    fn read_gpt(&mut self) -> Result<GptEnds, String> {
        let (head, tail, tail_lba) = self.rt.block_on(ferros_link::door::read_gpt(&self.link))?;
        Ok(GptEnds { head, tail, tail_lba })
    }
    fn carve(&mut self, carved: &GptEnds, write: bool) -> Result<String, String> {
        self.rt.block_on(ferros_link::door::carve(&self.link, &carved.head, &carved.tail, write))
    }
    fn put(&mut self, key: &str, value: &[u8]) -> Result<(), String> {
        self.rt.block_on(ferros_link::door::put(&self.link, key, value))
    }
    fn get(&mut self, key: &str) -> Result<Option<Vec<u8>>, String> {
        self.rt.block_on(ferros_link::door::get(&self.link, key))
    }
    fn remove(&mut self, key: &str) -> Result<bool, String> {
        self.rt.block_on(ferros_link::door::remove(&self.link, key))
    }
    fn seal(&mut self, capsule: &[u8]) -> Result<[u8; 32], String> {
        self.rt.block_on(ferros_link::door::seal(&self.link, capsule))
    }
    fn status(&mut self) -> Result<String, String> {
        self.rt.block_on(ferros_link::door::threads(&self.link))
    }
    fn reboot(&mut self) -> Result<(), String> {
        self.rt.block_on(ferros_link::door::reboot(&self.link))
    }
    fn reboot_bootloader(&mut self) -> Result<(), String> {
        self.rt.block_on(ferros_link::door::reboot_bootloader(&self.link))
    }
}
