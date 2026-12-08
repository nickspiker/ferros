//! The install door (docs/FLASHER.md "The installer", station 3; the kernel's install.rs): what an installer asks of a device running ferros that is not yet installed (no `ferros` partition, or a vault with no `init`), answered by a production build too and refused once the device is installed.
//! The wire is the kernel's capability `ferros.install.door` (ferros_cable caps::DOOR), every answer [status][...]: 0 done, 1 the door is shut, 2 refused (words), 3 a request not as the kernel takes it, 4 the flash refused, 5 nobody present (the device log). While the door is open the store capability's put, get and remove are answered too. One function an operation.

use crate::pt;
use crate::usb::UsbLink;
use ferros_cable::command::caps;
use ferros_cable::Op;

/// The door's capability name, the kernel's own constant (its hash is the command's capability: ferros_cable `dev_cap`).
pub const DOOR: &[u8] = caps::DOOR;
/// A UFS logical block (husky and akita: 4 KiB).
pub const BLOCK: usize = 1 << 12;
/// Blocks a partition read takes a command: the kernel's most (install.rs `READ_MOST`).
pub const PER_READ: u64 = 1 << 8;

/// How long one exchange with the door may take before the installer stops and says so: 2^5 s.
/// WHY this long: the device's USB driver (payloads/usb) gives up on any command the kernel has not answered in 16 s, and a long store command answers `STILL` at its 8 s lease (ferros_cable `held::LEASE_SECONDS`), so a door that answers at all answers inside 16 s.
/// The longest legitimate exchanges sit well inside it: the carve's write (the table's changed blocks, the flush, both ends read back, then the new partition's fresh regions zeroed: 2^15 + 2^17 + 2^18 blocks, 1.6 GiB, about 3 s at the 556 MB/s the flash writes) and a 256-block read (1 MiB back, under a second at Photon Transport's rate); a 6 MiB capsule sent for its seal is about 2 s on the wire.
/// Twice the driver's own limit leaves the wire's time on top of the device's; past it the door is not coming back on this plug.
pub const DEADLINE: std::time::Duration = std::time::Duration::from_secs(1 << 5);

/// Why a door call ended without its answer.
#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    /// The device answered and refused, or the link failed: the words.
    Said(String),
    /// Nothing within `DEADLINE`.
    Silent,
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        match self {
            Error::Said(s) => f.write_str(s),
            Error::Silent => write!(f, "the phone did not answer thru its install door in A#{} s; unplug it and plug it back in", DEADLINE.as_secs()),
        }
    }
}

impl Error {
    /// The same error, its words put in context.
    fn about(self, what: &str) -> Error {
        match self {
            Error::Said(s) => Error::Said(format!("{what}: {s}")),
            e => e,
        }
    }
}

/// One exchange, under the deadline.
async fn within<T>(f: impl std::future::Future<Output = Result<T, String>>) -> Result<T, Error> {
    match tokio::time::timeout(DEADLINE, f).await {
        Ok(r) => r.map_err(Error::Said),
        Err(_) => Err(Error::Silent),
    }
}

/// The device found and a session started on it, under the deadline (the session's control request is answered by the device's USB driver, which a wedged device may never do).
pub async fn open() -> Result<UsbLink, Error> {
    within(UsbLink::open()).await
}

/// What the door answered, by its status byte.
fn answer(r: &[u8]) -> Result<Vec<u8>, String> {
    match r.first() {
        Some(0) => Ok(r[1..].to_vec()),
        Some(1) => Err(format!("the install door is shut: this device is installed ({})", String::from_utf8_lossy(&r[1..]))),
        Some(2) => Err(format!("refused: {}", String::from_utf8_lossy(&r[1..]))),
        Some(3) => Err(format!("the device does not take the request as sent (an older or newer door): {}", String::from_utf8_lossy(&r[1..]))),
        Some(4) => Err(format!("the flash refused: {}", String::from_utf8_lossy(&r[1..]))),
        Some(5) => Err(String::from_utf8_lossy(&r[1..]).into_owned()),
        Some(s) => Err(format!("status A#{s}: {}", String::from_utf8_lossy(&r[1..]))),
        None => Err("an empty answer".into()),
    }
}

/// A command sent and its answer read, under the deadline. The kernel answers every door op itself, never `STILL` (install.rs `command`), so this is one exchange.
/// A transfer the device's COMPLETE marks failed is refused, as the bridge's door client has it (the kernel queues no answer for a command it never took).
async fn exchange(link: &UsbLink, cmd: &[u8]) -> Result<Vec<u8>, Error> {
    within(async {
        if !pt::send(link, cmd).await?.success {
            return Err("the device refused the transfer".to_string());
        }
        pt::recv(link).await
    })
    .await
}

async fn call(link: &UsbLink, op: Op, params: &[u8]) -> Result<Vec<u8>, Error> {
    answer(&exchange(link, &pt::command(DOOR, op, params)).await?).map_err(Error::Said)
}

/// A store command (put, get, remove), which the vault may hold past one answer: each exchange under the deadline, the device's `STILL` (at most every 8 s, its lease) followed by a held read of its end, as `pt::call_held` does.
async fn held(link: &UsbLink, cmd: &[u8]) -> Result<Vec<u8>, Error> {
    let mut r = exchange(link, cmd).await?;
    while r.first() == Some(&ferros_cable::command::held::STILL) {
        r = exchange(link, &pt::command(caps::HELD, Op::Read, &[])).await?;
    }
    Ok(r)
}

/// The board the door names (state bits 4-5).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Board {
    Husky,
    Akita,
}

impl Board {
    /// Its product name (Android's `ro.product.device`, the flasher's board manifests' key).
    pub fn product(self) -> &'static str {
        match self {
            Board::Husky => "husky",
            Board::Akita => "akita",
        }
    }
}

/// The door's state: whether it is open, and why (the device's own words).
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub open: bool,
    pub ferros_partition: bool,
    pub vault: bool,
    pub init: bool,
    /// A development build's override (the door open on an installed device).
    pub development: bool,
    /// The board, when the door names it (a kernel from 2026-12-04 on always does).
    pub board: Option<Board>,
    /// The bootloader's lock as ABL told this boot (state bits 6-7, the kernel's bootlock.rs `androidboot.vbmeta.device_state`): Some(true) locked, Some(false) unlocked.
    /// None when the device does not know (a reload, no bootconfig) or does not say (a kernel before the bits, which sends zeros there).
    pub locked: Option<bool>,
    pub words: String,
}

/// Read [0]'s answer: [0 open, 1 shut][bits: 0 a ferros partition, 1 the vault opened, 2 `init` stored, 3 the development override, 4-5 the board (1 husky, 2 akita), 6-7 the bootloader's lock (0 not known, 1 locked, 2 unlocked, 3 not understood)][words].
pub fn parse_state(r: &[u8]) -> Result<State, String> {
    if r.len() < 2 {
        return Err(format!("an answer of A#{} bytes: a kernel without the install door", r.len()));
    }
    let b = r[1];
    let board = match b >> 4 & 3 {
        1 => Some(Board::Husky),
        2 => Some(Board::Akita),
        _ => None,
    };
    let locked = match b >> 6 {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    };
    Ok(State { open: r[0] == 0, ferros_partition: b & 1 != 0, vault: b & 2 != 0, init: b & 4 != 0, development: b & 8 != 0, board, locked, words: String::from_utf8_lossy(&r[2..]).into_owned() })
}

/// Read [0]: answered whatever the door's state.
pub async fn state(link: &UsbLink) -> Result<State, Error> {
    parse_state(&exchange(link, &pt::command(DOOR, Op::Read, &[0])).await?).map_err(Error::Said)
}

/// Read [1][name]: a partition by its GPT name, on any LU: (LU, first LBA, last LBA).
pub async fn find(link: &UsbLink, name: &str) -> Result<(u8, u64, u64), Error> {
    let mut p = vec![1u8];
    p.extend_from_slice(name.as_bytes());
    let r = call(link, Op::Read, &p).await.map_err(|e| e.about(name))?;
    if r.len() != 17 {
        return Err(Error::Said(format!("{name}: an answer of A#{} bytes", r.len())));
    }
    Ok((r[0], u64::from_le_bytes(r[1..9].try_into().unwrap()), u64::from_le_bytes(r[9..17].try_into().unwrap())))
}

/// Read [2][first u64][blocks u32][name], `PER_READ` blocks a command, each under the deadline: a partition whole; `progress(done, total)` in blocks.
pub async fn read_part(link: &UsbLink, name: &str, progress: &mut dyn FnMut(u64, u64)) -> Result<Vec<u8>, Error> {
    let (_, first, last) = find(link, name).await?;
    let total = last + 1 - first;
    let mut out = Vec::with_capacity(total as usize * BLOCK);
    let mut at = 0u64;
    while at < total {
        let n = PER_READ.min(total - at);
        let mut p = vec![2u8];
        p.extend_from_slice(&at.to_le_bytes());
        p.extend_from_slice(&(n as u32).to_le_bytes());
        p.extend_from_slice(name.as_bytes());
        let b = call(link, Op::Read, &p).await.map_err(|e| e.about(&format!("{name} block A#{at}")))?;
        if b.len() != n as usize * BLOCK {
            return Err(Error::Said(format!("{name} block A#{at}: A#{} bytes for A#{n} blocks", b.len())));
        }
        out.extend_from_slice(&b);
        at += n;
        progress(at, total);
    }
    Ok(out)
}

/// Read [3]'s answer: LU 0's GPT as (head from LBA 0 to the first usable, tail past the last usable to the backup header, the tail's first LBA).
pub fn parse_gpt(r: &[u8]) -> Result<(Vec<u8>, Vec<u8>, u64), String> {
    if r.len() < 12 {
        return Err("a short GPT answer".into());
    }
    let hn = u32::from_le_bytes(r[0..4].try_into().unwrap()) as usize * BLOCK;
    let tail_lba = u64::from_le_bytes(r[4..12].try_into().unwrap());
    let body = &r[12..];
    if body.len() < hn || (body.len() - hn) % BLOCK != 0 {
        return Err("the GPT answer is cut short".into());
    }
    Ok((body[..hn].to_vec(), body[hn..].to_vec(), tail_lba))
}

pub async fn read_gpt(link: &UsbLink) -> Result<(Vec<u8>, Vec<u8>, u64), Error> {
    parse_gpt(&call(link, Op::Read, &[3]).await?).map_err(Error::Said)
}

/// Write [4][mode][head blocks u32][head][tail]: the carved LU 0 table (the same two ends Read [3] gives) checked by the kernel against the flash's, and with `write` written, read back and the new partition's fresh regions zeroed. The device's words on success.
pub async fn carve(link: &UsbLink, head: &[u8], tail: &[u8], write: bool) -> Result<String, Error> {
    let mut p = vec![4u8, write as u8];
    p.extend_from_slice(&((head.len() / BLOCK) as u32).to_le_bytes());
    p.extend_from_slice(head);
    p.extend_from_slice(tail);
    call(link, Op::Write, &p).await.map(|w| String::from_utf8_lossy(&w).into_owned())
}

/// Write [4][mode 2 or 3][head blocks u32][head][tail]: an uncarved LU 0 table (ferros-flash lib.rs `uncarve`: the ferros entry gone, userdata to the end) checked by the kernel against the flash's, and with `write` written and read back. The device's words on success.
pub async fn uncarve(link: &UsbLink, head: &[u8], tail: &[u8], write: bool) -> Result<String, Error> {
    let mut p = vec![4u8, 2 | write as u8];
    p.extend_from_slice(&((head.len() / BLOCK) as u32).to_le_bytes());
    p.extend_from_slice(head);
    p.extend_from_slice(tail);
    call(link, Op::Write, &p).await.map(|w| String::from_utf8_lossy(&w).into_owned())
}

/// Exec [5][capsule]: a masked capsule installed (the gate and the sandbox checker once, its seal into the vault's `sealed` list); its seal.
pub async fn seal(link: &UsbLink, capsule: &[u8]) -> Result<[u8; 32], Error> {
    let mut p = vec![5u8];
    p.extend_from_slice(capsule);
    let r = call(link, Op::Exec, &p).await?;
    r.as_slice().try_into().map_err(|_| Error::Said(format!("a seal of A#{} bytes", r.len())))
}

/// One process as Read [6] gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct Process {
    /// 0 alive and not petting its watchdog, 1 running (petting it), 2 ending, 3 held.
    pub state: u8,
    /// A kist (flags bit 0).
    pub kist: bool,
    pub name: String,
}

/// Read [6]'s answer: [per process: state u8, flags u8, name length u8, name].
pub fn parse_processes(r: &[u8]) -> Result<Vec<Process>, String> {
    let mut out = Vec::new();
    let mut at = 0usize;
    while at < r.len() {
        // WHY each check: the device's answer (external input).
        if at + 3 > r.len() || at + 3 + r[at + 2] as usize > r.len() {
            return Err(format!("a process record cut short at byte A#{at}"));
        }
        let n = r[at + 2] as usize;
        out.push(Process { state: r[at], kist: r[at + 1] & 1 != 0, name: String::from_utf8_lossy(&r[at + 3..at + 3 + n]).into_owned() });
        at += 3 + n;
    }
    Ok(out)
}

/// Read [6]: the processes, typed.
pub async fn processes(link: &UsbLink) -> Result<Vec<Process>, Error> {
    parse_processes(&call(link, Op::Read, &[6]).await?).map_err(Error::Said)
}

/// Read [7]: the processes and their threads, in the device's words (for the run's log).
pub async fn threads(link: &UsbLink) -> Result<String, Error> {
    call(link, Op::Read, &[7]).await.map(|w| String::from_utf8_lossy(&w).into_owned())
}

/// Write [13]: how many capsules are about to be stored, so the device's line under its ring counts them as "storing ferros's programs: 12 of 21" (docs/FLASHER.md "The door on the glass").
/// A kernel before the op answers that it does not take it (status 3), which the caller lets pass: the line then counts the puts so far.
pub async fn programs(link: &UsbLink, n: u32) -> Result<(), Error> {
    let mut p = vec![13u8];
    p.extend_from_slice(&n.to_le_bytes());
    call(link, Op::Write, &p).await.map(|_| ())
}

/// Read [14][entries u32 LE]: the person's device log (docs/FLASHER.md "The device's own log"; the kernel's install.rs, ferros_ledger devlog.rs), one VSF document: the process console as kept and the ledger's newest `entries` system entries, opened, the person's words left out.
/// Answered whatever the door's state, in a production build too, and only while a person is attested on the device (status 5 and the device's words otherwise).
/// A kernel before the op answers its door shut (an installed device) or the request not as it takes it, said here as such.
pub async fn log(link: &UsbLink, entries: u32) -> Result<Vec<u8>, Error> {
    let mut p = vec![14u8];
    p.extend_from_slice(&entries.to_le_bytes());
    let r = exchange(link, &pt::command(DOOR, Op::Read, &p)).await?;
    match r.first() {
        Some(1) | Some(3) => Err(Error::Said("the ferros on this device has no log read over USB (a kernel from before 2026-12-06)".into())),
        _ => answer(&r).map_err(Error::Said),
    }
}

/// The bytes of a boot image one update piece carries (Write [9]): 1 MiB, inside the kernel's large-command region (6 MiB, ptlink.rs `BIG`) with room to spare, about a third of a second on the wire.
pub const UPDATE_PIECE: usize = 1 << 20;

/// The update's phases (the kernel's update.rs; `UpdateState::phase`).
pub mod phase {
    pub const NONE: u8 = 0;
    pub const STAGING: u8 = 1;
    pub const CHECKING: u8 = 2;
    pub const READY: u8 = 3;
    pub const WRITING: u8 = 4;
    pub const DONE: u8 = 5;
    pub const REFUSED: u8 = 6;
}

/// The A/B updater's state as the device holds it (Read [11]).
#[derive(Clone, Debug, PartialEq)]
pub struct UpdateState {
    pub phase: u8,
    pub got: u64,
    pub size: u64,
    /// The release's commit, zeros before one is offered.
    pub release: [u8; 20],
    /// The running kernel's commit, zeros for a development build that named none.
    pub running: [u8; 20],
    /// The approve's number while READY.
    pub arg: u64,
    /// The slot the device booted from: 0 a, 1 b, G#FF not known.
    pub booted: u8,
    /// The boot image's BLAKE3 as the release gives it.
    pub image: [u8; 32],
    /// The kernel's words for its last step.
    pub words: String,
}

impl UpdateState {
    /// The phase in words.
    pub fn phase_words(&self) -> &'static str {
        match self.phase {
            phase::NONE => "nothing offered",
            phase::STAGING => "taking the image",
            phase::CHECKING => "checking the image",
            phase::READY => "checked, waiting for the approve on the device",
            phase::WRITING => "approved, writing the other slot",
            phase::DONE => "written and switched to: a restart starts it",
            phase::REFUSED => "refused",
            _ => "a phase this tool does not know",
        }
    }
}

/// Read [11]'s answer: [phase][got u64][size u64][release commit 20][running commit 20][number u64][booted u8][image BLAKE3 32][words].
pub fn parse_update_state(r: &[u8]) -> Result<UpdateState, String> {
    const HEAD: usize = 1 + 8 + 8 + 20 + 20 + 8 + 1 + 32;
    if r.len() < HEAD {
        return Err(format!("an update state of A#{} bytes: a kernel without the A/B updater", r.len()));
    }
    let u = |a: usize| u64::from_le_bytes(r[a..a + 8].try_into().unwrap());
    Ok(UpdateState { phase: r[0], got: u(1), size: u(9), release: r[17..37].try_into().unwrap(), running: r[37..57].try_into().unwrap(), arg: u(57), booted: r[65], image: r[66..98].try_into().unwrap(), words: String::from_utf8_lossy(&r[HEAD..]).into_owned() })
}

/// Write [8][the release]: offered to the A/B updater (answered whatever the door's state); the device's words.
pub async fn update_offer(link: &UsbLink, release: &[u8]) -> Result<String, Error> {
    let mut p = vec![8u8];
    p.extend_from_slice(release);
    call(link, Op::Write, &p).await.map(|w| String::from_utf8_lossy(&w).into_owned()).map_err(|e| e.about("the release"))
}

/// Write [9][byte u64][bytes]: a piece of the boot image, in order; the bytes the device holds after it. The last piece is checked before the answer.
pub async fn update_piece(link: &UsbLink, at: u64, bytes: &[u8]) -> Result<u64, Error> {
    let mut p = Vec::with_capacity(9 + bytes.len());
    p.push(9u8);
    p.extend_from_slice(&at.to_le_bytes());
    p.extend_from_slice(bytes);
    let r = call(link, Op::Write, &p).await.map_err(|e| e.about(&format!("the image at byte A#{at}")))?;
    r.as_slice().try_into().map(u64::from_le_bytes).map_err(|_| Error::Said(format!("a piece's answer of A#{} bytes", r.len())))
}

/// Exec [10]: the approve asked on the device's attest screen (a person present there); the device's words.
pub async fn update_ask(link: &UsbLink) -> Result<String, Error> {
    call(link, Op::Exec, &[10]).await.map(|w| String::from_utf8_lossy(&w).into_owned()).map_err(|e| e.about("the approve"))
}

/// Read [11]: the update's state.
pub async fn update_state(link: &UsbLink) -> Result<UpdateState, Error> {
    parse_update_state(&call(link, Op::Read, &[11]).await?).map_err(Error::Said)
}

/// Exec [12]: the update dropped (refused while it is being checked or written).
pub async fn update_drop(link: &UsbLink) -> Result<(), Error> {
    call(link, Op::Exec, &[12]).await.map(|_| ())
}

/// One of ferros's programs the device asks for (Read [15]): its capsule's BLAKE3, its length, the bytes the device holds of it already.
#[derive(Clone, Debug, PartialEq)]
pub struct Wanted {
    pub blake3: [u8; 32],
    pub size: u64,
    pub got: u64,
}

/// The programs a release carries as the device holds them (Read [15]; the kernel's update.rs `programs`; docs/FLASHER.md "The programs ride with the kernel").
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Programs {
    pub phase: u8,
    /// The set of programs the device runs (ferros_kist::system `set_id`), zeros when it runs them by their plain names.
    pub running: [u8; 32],
    /// The offered release's set, zeros before an offer.
    pub release: [u8; 32],
    pub all: u32,
    /// Held already or taken whole.
    pub here: u32,
    /// The ones still to send.
    pub wanted: Vec<Wanted>,
}

/// Read [15]'s answer: [phase][running set 32][release set 32][in all u32][here u32][wanted u32][per wanted: BLAKE3 32, length u64, taken u64].
pub fn parse_programs(r: &[u8]) -> Result<Programs, String> {
    const HEAD: usize = 1 + 32 + 32 + 4 + 4 + 4;
    // WHY each check: the device's answer (external input).
    if r.len() < HEAD {
        return Err(format!("a programs record of A#{} bytes", r.len()));
    }
    let u = |a: usize| u32::from_le_bytes(r[a..a + 4].try_into().unwrap());
    let n = u(73) as usize;
    if r.len() != HEAD + n * 48 {
        return Err(format!("a programs record of A#{} bytes for A#{n} wanted", r.len()));
    }
    let wanted = r[HEAD..].chunks_exact(48).map(|w| Wanted { blake3: w[..32].try_into().unwrap(), size: u64::from_le_bytes(w[32..40].try_into().unwrap()), got: u64::from_le_bytes(w[40..48].try_into().unwrap()) }).collect();
    Ok(Programs { phase: r[0], running: r[1..33].try_into().unwrap(), release: r[33..65].try_into().unwrap(), all: u(65), here: u(69), wanted })
}

/// Read [15]: the programs. A kernel from before them (the updater wrote the boot image alone until 2026-12-07) answers its door shut, or the request not as it takes it: said as such.
pub async fn update_programs(link: &UsbLink) -> Result<Programs, Error> {
    let r = exchange(link, &pt::command(DOOR, Op::Read, &[15])).await?;
    match r.first() {
        Some(1) | Some(3) => Err(Error::Said(NO_PROGRAMS.into())),
        _ => parse_programs(&answer(&r).map_err(Error::Said)?).map_err(Error::Said),
    }
}

/// What a kernel from before the programs rode with it says, as the door's callers match it.
pub const NO_PROGRAMS: &str = "the ferros on this device takes the boot image alone (a kernel from before 2026-12-07)";

/// Write [16][BLAKE3 32][byte u64][bytes]: a piece of a wanted program, in order; the bytes of it the device holds after it. The last piece of the last thing wanted is checked before the answer.
pub async fn update_program_piece(link: &UsbLink, blake3: &[u8; 32], at: u64, bytes: &[u8]) -> Result<u64, Error> {
    let mut p = Vec::with_capacity(41 + bytes.len());
    p.push(16u8);
    p.extend_from_slice(blake3);
    p.extend_from_slice(&at.to_le_bytes());
    p.extend_from_slice(bytes);
    let r = call(link, Op::Write, &p).await.map_err(|e| e.about(&format!("a program at byte A#{at}")))?;
    r.as_slice().try_into().map(u64::from_le_bytes).map_err(|_| Error::Said(format!("a piece's answer of A#{} bytes", r.len())))
}

/// The store's answer: 0 done, 1 not found, else the vault's refusal.
fn store_status(r: &[u8]) -> Result<bool, String> {
    match r.first().copied() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        // The kernel's words, not a status: a shut door answers a sentence ("closed: a production build answers only ..."), whose first byte is a letter; a status is a small number (the owner's install on the Pro, 2026-12-06: the init store's read-back after the door shut on init came out as "unknown status: losed").
        Some(s) if s >= b' ' => Err(String::from_utf8_lossy(r).into_owned()),
        Some(s) => {
            let what = match s {
                2 => "vault error",
                3 => "bad request",
                4 => "no vault open on the device",
                5 => "refused: over 3 MiB",
                6 => "refused: a native capsule the ferros key did not sign",
                _ => "unknown status",
            };
            Err(if r.len() > 1 { format!("{what}: {}", String::from_utf8_lossy(&r[1..])) } else { what.to_string() })
        }
        None => Err("an empty answer".into()),
    }
}

/// A vault value by its key (a capsule is stored as one, under its process's name).
pub async fn put(link: &UsbLink, key: &str, value: &[u8]) -> Result<(), Error> {
    let k = key.as_bytes();
    let mut p = Vec::with_capacity(2 + k.len() + value.len());
    p.extend_from_slice(&(k.len() as u16).to_be_bytes());
    p.extend_from_slice(k);
    p.extend_from_slice(value);
    let r = held(link, &pt::command(caps::STORE, Op::Write, &p)).await?;
    match store_status(&r) {
        Ok(true) => Ok(()),
        Ok(false) => Err(Error::Said(format!("{key}: not found"))),
        Err(e) => Err(Error::Said(format!("{key}: {e}"))),
    }
}

/// A vault value by its key; None when there is none.
pub async fn get(link: &UsbLink, key: &str) -> Result<Option<Vec<u8>>, Error> {
    let r = held(link, &pt::command(caps::STORE, Op::Read, key.as_bytes())).await?;
    match store_status(&r).map_err(|e| Error::Said(format!("{key}: {e}")))? {
        true => Ok(Some(r[1..].to_vec())),
        false => Ok(None),
    }
}

/// A vault value removed; false when there was none.
pub async fn remove(link: &UsbLink, key: &str) -> Result<bool, Error> {
    let r = held(link, &pt::command(caps::STORE, Op::Exec, key.as_bytes())).await?;
    store_status(&r).map_err(|e| Error::Said(format!("{key}: {e}")))
}

/// A plain restart (mode 0), open in production. The device drops off the bus as it goes, so a pipe that breaks after the request is the request taken.
pub async fn reboot(link: &UsbLink) -> Result<(), Error> {
    reboot_mode(link, 0).await
}

/// A restart into the bootloader (mode 1), for the lock request.
pub async fn reboot_bootloader(link: &UsbLink) -> Result<(), Error> {
    reboot_mode(link, 1).await
}

/// The request under the deadline too; a silent one is an error like any other, and the caller's wait for the device to come back (the flasher's `COME_BACK`) is what says whether it restarted.
async fn reboot_mode(link: &UsbLink, mode: u8) -> Result<(), Error> {
    match within(pt::send(link, &pt::command(caps::REBOOT, Op::Exec, &[mode]))).await {
        Ok(_) => Ok(()),
        Err(Error::Said(e)) if e.contains("recv") || e.contains("transfer") || e.contains("Timeout") => Ok(()),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers() {
        assert_eq!(answer(&[0, 7]), Ok(vec![7]));
        assert!(answer(&[1]).unwrap_err().contains("shut"));
        assert!(answer(&[2, b'n', b'o']).unwrap_err().contains("refused: no"));
        assert!(answer(&[]).is_err());
        // Nobody present for the device log: the device's own words, as they are.
        assert_eq!(answer(&[5, b'a', b't']), Err("at".to_string()));
        assert_eq!(store_status(&[0]), Ok(true));
        assert_eq!(store_status(&[1]), Ok(false));
        assert!(store_status(&[2, b'x']).unwrap_err().contains("vault error: x"));
    }

    #[test]
    fn update_state_read() {
        let mut r = vec![phase::READY];
        r.extend_from_slice(&5u64.to_le_bytes());
        r.extend_from_slice(&6u64.to_le_bytes());
        r.extend_from_slice(&[0xAA; 20]);
        r.extend_from_slice(&[0xBB; 20]);
        r.extend_from_slice(&77u64.to_le_bytes());
        r.push(1);
        r.extend_from_slice(&[0xCC; 32]);
        r.extend_from_slice(b"checked");
        let s = parse_update_state(&r).unwrap();
        assert_eq!((s.phase, s.got, s.size, s.release, s.running, s.arg, s.booted, s.image, s.words.as_str()), (phase::READY, 5, 6, [0xAA; 20], [0xBB; 20], 77, 1, [0xCC; 32], "checked"));
        assert!(s.phase_words().contains("approve"));
        assert!(parse_update_state(&r[..97]).unwrap_err().contains("without the A/B updater"));
    }

    #[test]
    fn programs_read() {
        let mut r = vec![phase::STAGING];
        r.extend_from_slice(&[0; 32]);
        r.extend_from_slice(&[0xAA; 32]);
        r.extend_from_slice(&22u32.to_le_bytes());
        r.extend_from_slice(&19u32.to_le_bytes());
        r.extend_from_slice(&1u32.to_le_bytes());
        r.extend_from_slice(&[0xCC; 32]);
        r.extend_from_slice(&700u64.to_le_bytes());
        r.extend_from_slice(&5u64.to_le_bytes());
        let p = parse_programs(&r).unwrap();
        assert_eq!((p.phase, p.running, p.release, p.all, p.here), (phase::STAGING, [0; 32], [0xAA; 32], 22, 19));
        assert_eq!(p.wanted, [Wanted { blake3: [0xCC; 32], size: 700, got: 5 }]);
        assert!(parse_programs(&r[..r.len() - 1]).is_err());
        assert!(parse_programs(&r[..76]).is_err());
    }

    #[test]
    fn state_and_gpt() {
        let s = parse_state(&[0, 0b0110, b'o', b'k']).unwrap();
        assert_eq!((s.open, s.ferros_partition, s.vault, s.init, s.development, s.board, s.words.as_str()), (true, false, true, true, false, None, "ok"));
        // The Pro as it answered 2026-12-04: shut, partition, vault and init, husky.
        let s = parse_state(&[1, 0b0001_0111]).unwrap();
        assert_eq!((s.open, s.init, s.board), (false, true, Some(Board::Husky)));
        assert_eq!(parse_state(&[0, 0b0010_0000]).unwrap().board, Some(Board::Akita));
        // The lock in bits 6-7: a kernel before them sends zeros (not said), 1 locked, 2 unlocked, 3 a value ABL gave that the kernel did not understand.
        assert_eq!(parse_state(&[1, 0b0001_0111]).unwrap().locked, None);
        assert_eq!(parse_state(&[1, 0b0101_0111]).unwrap().locked, Some(true));
        assert_eq!(parse_state(&[1, 0b1001_0111]).unwrap().locked, Some(false));
        assert_eq!(parse_state(&[1, 0b1101_0111]).unwrap().locked, None);
        let p = parse_processes(&[1, 0, 3, b'u', b's', b'b', 3, 1, 1, b'x']).unwrap();
        assert_eq!(p, [Process { state: 1, kist: false, name: "usb".into() }, Process { state: 3, kist: true, name: "x".into() }]);
        assert!(parse_processes(&[1, 0, 4, b'u']).is_err());
        assert!(Error::Silent.to_string().contains("did not answer thru its install door in A#32 s"));
        assert!(parse_state(&[0]).is_err());
        let mut r = 2u32.to_le_bytes().to_vec();
        r.extend_from_slice(&1000u64.to_le_bytes());
        r.extend_from_slice(&vec![1u8; 2 * BLOCK]);
        r.extend_from_slice(&vec![2u8; BLOCK]);
        let (h, t, lba) = parse_gpt(&r).unwrap();
        assert_eq!((h.len(), t.len(), lba), (2 * BLOCK, BLOCK, 1000));
        assert!(parse_gpt(&r[..r.len() - 1]).is_err());
    }
}
