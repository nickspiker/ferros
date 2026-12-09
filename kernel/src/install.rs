//! The install door (docs/FLASHER.md "The install door"; owner, 2026-11-24: "Yes"): what the installer on a computer needs from a freshly unlocked device, over USB, in a production build too, and only while the device is not yet installed.
//!
//! The rule: the door is open while this device has no `ferros` partition, or while the kernel's vault (opened at boot on that partition) holds no `init`, the capsule the boot starts the system from. An installed device always has `init` (it would not run otherwise), so its door is shut; the installer stores `init` last, which shuts it.
//! A development build follows the same rule and keeps its full bridge besides; FERROS_DOOR_OPEN=1 at build (development only, refused with FERROS_PRODUCTION) opens it whatever the device holds, to test the ops on an installed device.
//!
//! The ops (PT cap `ferros.install.door`, ferros_cable::command::caps::DOOR), each answered [status][...]: 0 done, 1 the door is shut, 2 refused (words follow), 3 a request not as below, 4 the flash refused a read or a write, 5 nobody present (Read [14]).
//! - Read [0]: the door's state, answered whatever it is: [0 open, 1 shut][bits: 0 a ferros partition, 1 the vault opened, 2 `init` stored, 3 the development override, 4-5 the board (1 husky, 2 akita), 6-7 the bootloader's lock as ABL told this boot (0 not known, 1 locked, 2 unlocked, 3 not understood)][words].
//! - Read [1][name]: a partition by its GPT name, on any LU → [0][LU u8][first LBA u64 LE][last LBA u64 LE].
//! - Read [2][first block u64 LE][blocks u32 LE][name]: blocks of a partition by name, from its own block `first`, at most `READ_MOST` → [0][the bytes].
//! - Read [3]: LU 0's GPT, both ends → [0][head blocks u32 LE][tail's first LBA u64 LE][head: LBA 0 to the first usable][tail: past the last usable to the backup header].
//! - Write [4][mode u8: 0 check only, 1 write][head blocks u32 LE][head][tail]: a new LU 0 table, the same blocks as op 3 gives, checked against the one on the flash (ferros_hal gpt `check_carve`): with 1, written (the primary first, the backup last), the cache flushed, read back, and the new partition's fresh regions zeroed (the flash log's ring, the kernel vault's mirrors, the vault process's mirrors), so its vault is made at the next boot → [0][words] or [2][why].
//!   Modes 2 (check only) and 3 (write) take an uncarve instead (ferros_hal gpt `check_uncarve`: the device given back to Google's own table, the ferros entry gone and userdata to the end), written and read back the same way with nothing zeroed; the ferros partition this kernel runs on is userdata's from then on, so the next step is the bootloader and Google's wipe.
//! - Exec [5][capsule]: install a masked capsule (the gate and the sandbox checker once, its seal into the vault's `sealed` list), as the development SEAL does with a staged one → [0][seal 32].
//! - Read [6]: the processes, typed (process.rs `status_records`) → [0][per process: state u8 (0 alive, not petting its watchdog; 1 running, petting it; 2 ending; 3 held), flags u8 (bit 0 a kist), name length u8, name].
//! - Read [7]: the processes and their threads in words, as `diag threads` → [0][words].
//! - Write [13][capsules u32 LE]: how many capsules the installer is about to store, for the line under the ring (docs/FLASHER.md "The door on the glass": "storing ferros's programs: 12 of 21") → [0]; without it the line counts the puts so far.
//! The development `store` op (put, get, list, remove) is also answered while the door is open (service.rs), for the release's capsules and values.
//!
//! The person's device log (docs/FLASHER.md "The device's own log"; the owner, 2026-12-06, on his locked production Pro: "no way to read why"), answered whatever the door's state, in a production build as in a development one:
//! - Read [14][entries u32 LE]: while a person is attested (kvault `PERSON`) → [0][one VSF document, section `device_log`: the process console as kept (the whole ring, not drained) and the ledger's newest `entries`, counted from the newest, the system ones opened; ferros_ledger devlog.rs]; nobody present → [5][words].
//!   No approve is asked, unlike the update's: it is a read, and the document holds no handle, key or place by construction (devlog.rs: the personal entries left out whole, the three console line classes that carry a person's words cut, the handle never on the device), the rule the installer's own run log follows; presence is the gate, so a cable on a device nobody has unlocked reads nothing.
//!
//! The update ops (the A/B updater, update.rs; docs/FLASHER.md "Updating while locked" (a)) are answered whatever the door's state, an installed device's above all: they take only a release the ferros key signed and the boot image it names, and nothing is written before the person's approve on the device's attest screen.
//! - Write [8][the release document]: offered (checked against the ferros key, read for this board) → [0][words] or [2][why].
//! - Write [9][byte u64 LE][bytes]: a piece of its boot image, in order → [0][bytes taken so far u64 LE] or [2][why]. The last piece makes it whole, and the kernel checks it before it answers (Read [11] then says READY or REFUSED and why).
//! - Exec [10]: ask for the approve on the attest screen, once the image is checked (only while a person is present on a bound device) → [0][words] or [2][why]. The write, the read back and the switch follow the attest; the restart is a reboot after.
//! - Read [11]: the update's state (update.rs `state`) → [0][the record].
//! - Exec [12]: the stage dropped → [0], or [2] while it is being checked or written.
//! - Read [15]: the programs the release carries (docs/FLASHER.md "The programs ride with the kernel"; update.rs `programs`) → [0][phase u8][the running set's id 32, zeros on the plain names][the release's set id 32][programs in all u32 LE][here u32 LE][wanted u32 LE][per wanted: its BLAKE3 32, its length u64 LE, the bytes taken u64 LE]. Read after the offer: the ones held (an object of that BLAKE3, or a plain name of the same bytes) are not asked for.
//! - Write [16][BLAKE3 32][byte u64 LE][bytes]: a piece of a wanted program, in order → [0][its bytes taken so far u64 LE] or [2][why]. The last piece of the last thing wanted (a program or the image) makes the update whole, and the kernel checks it before it answers.
//! Write [8]'s answer follows the programs' read against the vault (update.rs `resolve`): a release lacking a program the device runs is refused there, before anything is written.

use alloc::vec::Vec;

use crate::vault_boot::ShimStore;

/// Status bytes of every answer.
pub const DONE: u8 = 0;
pub const SHUT: u8 = 1;
pub const REFUSED: u8 = 2;
pub const MALFORMED: u8 = 3;
pub const IO: u8 = 4;
/// Read [14] with nobody present on the device (no identity unlocked).
pub const ABSENT: u8 = 5;

/// The room the device log's ledger part takes at most (devlog.rs `entries`): the newest entries kept whole while their documents fit.
/// WHY 2^21: the answer crosses the usb process's 6 MiB area whole (payloads/usb `AREA_LEN`; a longer reply is never sent) beside the console's 256 KiB; and the read holds about four times the room in the kernel heap at once (the blocks read back, each entry with its opening, the answer), 8 MiB.
const LOG_ROOM: usize = 1 << 21;

/// Blocks a partition read gives in one answer: one UFS run (ferros_hal `RUN_MAX`, 1 MiB), the reply built whole in the kernel heap.
pub const READ_MOST: u64 = ferros_hal::ufs::RUN_MAX as u64;

/// The flash's block (4 KiB on both boards).
const BLOCK: usize = 1 << 12;

/// The GPT's ends this door reads and writes: at most a run each (a Pixel's head is 6 blocks, its tail 5).
const ENDS_MOST: u64 = ferros_hal::ufs::RUN_MAX as u64;

/// What the door sees: a ferros partition, the vault opened, `init` stored.
pub struct State {
    pub partition: bool,
    pub vault: bool,
    pub init: bool,
}

impl State {
    pub fn read(store: &mut Option<ShimStore>) -> State {
        let partition = crate::ufs_device::part().is_some();
        let vault = store.is_some();
        // The names list and the running set, not the value: one small document, read under the vault's lock as every vault read. A device whose plain names an update dropped holds `init` in its set (system.rs `holds`), and its door stays shut.
        let init = crate::process::VAULT.with(|| store.as_mut().is_some_and(|s| crate::system::holds(s, "init")));
        State { partition, vault, init }
    }

    /// The rule (module docs): no ferros partition, or a vault opened on it with no `init`; or the development override.
    pub fn open(&self) -> bool {
        cfg!(ferros_door_open) || !self.partition || (self.vault && !self.init)
    }
}

#[cfg(all(ferros_door_open, ferros_production))]
compile_error!("FERROS_DOOR_OPEN is a development override: never in a production build");

fn say(status: u8, words: &str) -> Vec<u8> {
    let mut r = alloc::vec![status];
    r.extend_from_slice(words.as_bytes());
    r
}

/// `n` blocks of `lun` from `lba`, a run a command.
fn read_blocks(lun: u8, lba: u64, n: u64) -> Option<Vec<u8>> {
    let mut out = alloc::vec![0u8; n as usize * BLOCK];
    let mut k = 0u64;
    while k < n {
        // WHY the smaller: the last run is what is left, the others a run's most.
        let m = if n - k < ferros_hal::ufs::RUN_MAX as u64 { n - k } else { ferros_hal::ufs::RUN_MAX as u64 };
        // WHY the bound: READ(10) takes a 32-bit LBA; a partition past it (none on these devices) is refused rather than wrapped onto other blocks.
        if lba + k + m > u32::MAX as u64 {
            return None;
        }
        crate::platform::pet_watchdogs();
        if !crate::process::ufs_read_run(lun, (lba + k) as u32, &mut out[(k as usize) * BLOCK..((k + m) as usize) * BLOCK]) {
            return None;
        }
        k += m;
    }
    Some(out)
}

/// LU 0's GPT as the flash holds it: (the head, the tail, the tail's first LBA).
fn gpt_ends() -> Result<(Vec<u8>, Vec<u8>, u64), Vec<u8>> {
    let hb = read_blocks(0, 1, 1).ok_or_else(|| say(IO, "LU 0's GPT header unreadable"))?;
    let h = ferros_hal::gpt::header(&hb).map_err(|e| say(REFUSED, e))?;
    // WHY the bounds: the header is read off the flash; ends longer than a run are no Pixel's, and the allocation follows them.
    if h.first_usable < 2 || h.first_usable > ENDS_MOST || h.alt_lba <= h.last_usable || h.alt_lba - h.last_usable > ENDS_MOST {
        return Err(say(REFUSED, "LU 0's GPT header gives ends this door does not take"));
    }
    let head = read_blocks(0, 0, h.first_usable).ok_or_else(|| say(IO, "LU 0's GPT head unreadable"))?;
    let tail = read_blocks(0, h.last_usable + 1, h.alt_lba - h.last_usable).ok_or_else(|| say(IO, "LU 0's GPT tail unreadable"))?;
    Ok((head, tail, h.last_usable + 1))
}

/// The fewest blocks a ferros partition may have: the farthest end of what the kernel keeps in it (the vault process's and the clips windows, the kernel vault's mirrors, the flash log's ring).
pub fn least_blocks() -> u64 {
    let w = crate::process::WINDOWS.iter().map(|w| w.offset + w.blocks).max().unwrap_or(0);
    let (k, kn) = crate::kvault::regions();
    let (l, ln) = crate::flashlog::ring_region();
    [w, k + kn, l + ln].into_iter().max().unwrap_or(0)
}

/// The door's ops (module docs), the door's state read once for the command.
pub fn command(op: ferros_cable::Op, params: &[u8], store: &mut Option<ShimStore>) -> Vec<u8> {
    let state = State::read(store);
    let which = params.first().copied();
    if op == ferros_cable::Op::Read && which == Some(0) {
        let board = if crate::board::akita() { 2u8 } else { 1 };
        // The bootloader's lock as ABL told this boot (bootlock.rs `STATE`, its device byte: 1 locked, 2 unlocked, 3 not understood), 0 when no bootconfig was read (a reload): the installer tells an installed device still unlocked to lock (ferros-link `State::locked`).
        let lock = match crate::bootlock::STATE.load(core::sync::atomic::Ordering::Relaxed) {
            s if s == crate::process::FACT_UNKNOWN => 0u8,
            s => (s & 3) as u8,
        };
        let bits = state.partition as u8 | (state.vault as u8) << 1 | (state.init as u8) << 2 | (cfg!(ferros_door_open) as u8) << 3 | board << 4 | lock << 6;
        let mut r = alloc::vec![if state.open() { 0 } else { 1 }, bits];
        r.extend_from_slice(if cfg!(ferros_door_open) {
            b"open: the development override (FERROS_DOOR_OPEN)".as_slice()
        } else if !state.partition {
            b"open: no ferros partition".as_slice()
        } else if state.vault && !state.init {
            b"open: the vault holds no init".as_slice()
        } else if !state.vault {
            b"shut: a ferros partition whose vault did not open".as_slice()
        } else {
            b"shut: installed".as_slice()
        });
        return r;
    }
    let rest = &params[params.len().min(1)..];
    if let Some(r) = update_op(op, which, rest) {
        return r;
    }
    if op == ferros_cable::Op::Read && which == Some(14) {
        return device_log(rest);
    }
    if !state.open() {
        return say(SHUT, "the install door is shut: this device is installed");
    }
    // The line under the ring (checklist.rs `door`, doorwords.rs): the station this command belongs to, said as it arrives.
    if let Some(e) = screen_event(op, which, rest) {
        crate::checklist::door(e);
    }
    match (op, which) {
        (ferros_cable::Op::Read, Some(1)) => {
            let Some(name) = core::str::from_utf8(rest).ok().filter(|n| !n.is_empty() && n.len() <= 36) else { return say(MALFORMED, "a partition's name, ASCII, up to 36 bytes") };
            match crate::partfs::find(name) {
                Some(p) => {
                    let mut r = alloc::vec![DONE, p.lun];
                    r.extend_from_slice(&p.first.to_le_bytes());
                    r.extend_from_slice(&p.last.to_le_bytes());
                    r
                }
                None => say(REFUSED, "no partition of that name"),
            }
        }
        (ferros_cable::Op::Read, Some(2)) => {
            // WHY each check: the request is the host's (external input).
            if rest.len() < 13 {
                return say(MALFORMED, "[2][first block u64][blocks u32][name]");
            }
            let first = u64::from_le_bytes(rest[0..8].try_into().unwrap());
            let n = u32::from_le_bytes(rest[8..12].try_into().unwrap()) as u64;
            let Some(name) = core::str::from_utf8(&rest[12..]).ok().filter(|n| n.len() <= 36) else { return say(MALFORMED, "a partition's name, ASCII, up to 36 bytes") };
            if n == 0 || n > READ_MOST {
                return say(MALFORMED, "1 to READ_MOST (A#256) blocks a read");
            }
            let Some(p) = crate::partfs::find(name) else { return say(REFUSED, "no partition of that name") };
            let len = p.last - p.first + 1;
            if first >= len || n > len - first {
                return say(REFUSED, "past the partition's end");
            }
            match read_blocks(p.lun, p.first + first, n) {
                Some(b) => {
                    let mut r = Vec::with_capacity(1 + b.len());
                    r.push(DONE);
                    r.extend_from_slice(&b);
                    r
                }
                None => say(IO, "the flash refused the read"),
            }
        }
        (ferros_cable::Op::Read, Some(3)) => match gpt_ends() {
            Ok((head, tail, tail_lba)) => {
                let mut r = alloc::vec![DONE];
                r.extend_from_slice(&((head.len() / BLOCK) as u32).to_le_bytes());
                r.extend_from_slice(&tail_lba.to_le_bytes());
                r.extend_from_slice(&head);
                r.extend_from_slice(&tail);
                r
            }
            Err(r) => r,
        },
        (ferros_cable::Op::Write, Some(4)) => carve(rest),
        (ferros_cable::Op::Exec, Some(5)) => seal(rest, store),
        (ferros_cable::Op::Read, Some(6)) => {
            let mut r = alloc::vec![DONE];
            crate::process::status_records(&mut r);
            r
        }
        (ferros_cable::Op::Read, Some(7)) => {
            let mut r = alloc::vec![DONE];
            crate::process::threads_report(&mut r);
            r
        }
        // The count was taken as the line's event above (`screen_event`); the answer only says so.
        (ferros_cable::Op::Write, Some(13)) if rest.len() == 4 => alloc::vec![DONE],
        (ferros_cable::Op::Write, Some(13)) => say(MALFORMED, "[13][capsules u32 LE]"),
        _ => say(MALFORMED, "not one of the door's ops"),
    }
}

/// A door op as the line's event (doorwords.rs): a partition by name (Read [1], [2]), the table (Read [3], Write [4]), a seal (Exec [5]), the installer's count (Write [13]); None for the rest, and for a request not as the op takes it (its own arm answers that).
fn screen_event(op: ferros_cable::Op, which: Option<u8>, rest: &[u8]) -> Option<crate::doorwords::Event<'_>> {
    use crate::doorwords::Event;
    use ferros_cable::Op::{Exec, Read, Write};
    match (op, which) {
        (Read, Some(1)) => Some(Event::Partition(rest)),
        // WHY: the name follows the block and the count; a shorter request is refused by its own arm.
        (Read, Some(2)) if rest.len() >= 12 => Some(Event::Partition(&rest[12..])),
        (Read, Some(3)) | (Write, Some(4)) => Some(Event::Table),
        (Exec, Some(5)) => Some(Event::Seal),
        (Write, Some(13)) if rest.len() == 4 => Some(Event::Programs(u32::from_le_bytes(rest.try_into().unwrap()))),
        _ => None,
    }
}

/// The update ops 8 to 12, 15 and 16 (module docs), answered whatever the door's state; None for any other op.
fn update_op(op: ferros_cable::Op, which: Option<u8>, rest: &[u8]) -> Option<Vec<u8>> {
    use ferros_cable::Op::{Exec, Read, Write};
    Some(match (op, which) {
        // The offer under the kernel lock, then its programs read against the vault without it (update.rs `resolve`).
        (Write, Some(8)) => match crate::process::with_lock(|| crate::update::offer(rest)) {
            Ok(words) => match crate::update::resolve() {
                Ok(more) => say(DONE, &alloc::format!("{words}; {more}")),
                Err(why) => say(REFUSED, &why),
            },
            Err(why) => say(REFUSED, why),
        },
        (Read, Some(15)) => {
            let mut r = alloc::vec![DONE];
            crate::process::with_lock(|| crate::update::programs(&mut r));
            r
        }
        (Write, Some(16)) => {
            // WHY: the request is the host's (external input).
            if rest.len() < 40 {
                return Some(say(MALFORMED, "[16][BLAKE3 32][byte u64][bytes]"));
            }
            let blake3: [u8; 32] = rest[0..32].try_into().unwrap();
            let at = u64::from_le_bytes(rest[32..40].try_into().unwrap());
            match crate::process::with_lock(|| crate::update::program_piece(&blake3, at, &rest[40..])) {
                Ok(n) => {
                    // The last piece of the last thing wanted: checked now, off the kernel lock, as the image's last piece is.
                    crate::update::check_staged();
                    let mut r = alloc::vec![DONE];
                    r.extend_from_slice(&n.to_le_bytes());
                    r
                }
                Err(why) => say(REFUSED, why),
            }
        }
        (Write, Some(9)) => {
            // WHY: the request is the host's (external input).
            if rest.len() < 8 {
                return Some(say(MALFORMED, "[9][byte u64][bytes]"));
            }
            let at = u64::from_le_bytes(rest[0..8].try_into().unwrap());
            match crate::process::with_lock(|| crate::update::piece(at, &rest[8..])) {
                Ok(n) => {
                    // The last piece: the image checked now, off the kernel lock, so this answer's sender reads the check's end in the state next (Read [11]).
                    crate::update::check_staged();
                    let mut r = alloc::vec![DONE];
                    r.extend_from_slice(&n.to_le_bytes());
                    r
                }
                Err(why) => say(REFUSED, why),
            }
        }
        (Exec, Some(10)) => match crate::process::with_lock(|| match crate::update::ready_arg() {
            Some(arg) => ahau_core::approve::Request::new(ahau_core::approve::UPDATE, arg).ok_or("no request of that number").and_then(crate::process::approve_ask),
            None => Err("no checked update waits for an approve (read its state: Read [11])"),
        }) {
            // An ask locks nothing (owner, 2026-12-08: "So back button needs to actually go back, not drop the user at the attest screen if they decide not to approve a change."); until then these words said "the device locks".
            Ok(()) => say(DONE, "asked: the device's approve screen comes up over what is on its glass and asks to approve the update (nothing locks; Back on it cancels); the write and the switch follow the approve"),
            Err(why) => say(REFUSED, why),
        },
        (Read, Some(11)) => {
            let mut r = alloc::vec![DONE];
            crate::process::with_lock(|| crate::update::state(&mut r));
            r
        }
        (Exec, Some(12)) => {
            if crate::process::with_lock(crate::update::drop_stage) {
                say(DONE, "dropped")
            } else {
                say(REFUSED, "the update is being checked or written")
            }
        }
        _ => return None,
    })
}

/// Read [14]: the person's device log (module docs), only while a person is attested.
fn device_log(rest: &[u8]) -> Vec<u8> {
    // WHY: the request is the host's (external input).
    let Ok(n) = <[u8; 4]>::try_from(rest).map(u32::from_le_bytes) else { return say(MALFORMED, "[14][entries u32 LE]") };
    if !crate::kvault::PERSON.load(core::sync::atomic::Ordering::Acquire) {
        crate::flashlog::line("device log: asked over USB with nobody present; refused");
        return say(ABSENT, "nobody is present on this device: attest on its own screen first, then ask again");
    }
    match device_log_document(n) {
        Ok(doc) => {
            crate::flashlog::line(&alloc::format!("device log: read over USB by the person present: A#{} bytes, A#{n} entries asked", doc.len()));
            let mut r = Vec::with_capacity(1 + doc.len());
            r.push(DONE);
            r.extend_from_slice(&doc);
            r
        }
        Err(e) => say(REFUSED, &alloc::format!("the device log did not build: {e}")),
    }
}

/// The device's own log as one document (ferros_ledger devlog.rs): the console as kept and the ledger's newest `n` entries, the personal ones left out.
/// The door's Read [14] and the fleet session's gate (session.rs) both answer it; who may ask is theirs to check.
/// On the service loop only: the flash log's ring is read.
pub fn device_log_document(n: u32) -> Result<Vec<u8>, alloc::string::String> {
    let (console, whole) = crate::process::console_all();
    let ledger = crate::flashlog::device_log(n as usize, LOG_ROOM);
    let parts = ferros_ledger::devlog::Parts {
        kernel: crate::update::COMMIT,
        board: if crate::board::akita() { "akita" } else { "husky" },
        console: &console,
        console_whole: whole,
        ledger: &ledger,
        asked: n as u64,
        time: match crate::settings::eagle_now() {
            0 => None,
            t => Some(t),
        },
    };
    let doc = ferros_ledger::devlog::document(&parts).map_err(|e| alloc::format!("{e}"))?;
    crate::flashlog::line(&alloc::format!("device log: built: the console's A#{} bytes, A#{} personal entries left out", console.len(), ledger.personal));
    Ok(doc)
}

/// Op 4: the carve's table checked against the flash's, and with mode 1 written, read back and the new partition's fresh regions zeroed; modes 2 and 3 the same for an uncarve, nothing zeroed.
fn carve(rest: &[u8]) -> Vec<u8> {
    if rest.len() < 5 || rest[0] > 3 {
        return say(MALFORMED, "[4][mode 0 to 3][head blocks u32][head][tail]");
    }
    let write = rest[0] & 1 == 1;
    let uncarve = rest[0] & 2 == 2;
    let hn = u32::from_le_bytes(rest[1..5].try_into().unwrap()) as usize;
    let (old_head, old_tail, tail_lba) = match gpt_ends() {
        Ok(e) => e,
        Err(r) => return r,
    };
    let body = &rest[5..];
    // WHY: the lengths are the host's: the new ends must be exactly the old ends' blocks.
    if hn * BLOCK != old_head.len() || body.len() != old_head.len() + old_tail.len() {
        return say(MALFORMED, "the new table's ends are not the blocks op 3 gives");
    }
    let (new_head, new_tail) = body.split_at(old_head.len());
    if uncarve {
        return uncarve_table(write, &old_head, &old_tail, new_head, new_tail, tail_lba);
    }
    let c = match ferros_hal::gpt::check_carve(BLOCK, &old_head, &old_tail, new_head, new_tail, tail_lba, least_blocks()) {
        Ok(c) => c,
        Err(why) => {
            crate::flashlog::line(&alloc::format!("install door: a carve refused: {why}"));
            return say(REFUSED, why);
        }
    };
    let what = alloc::format!("userdata to LBA A#{}, ferros LBA A#{}..=A#{} (A#{} blocks) in slot A#{}, A#{} entries", c.userdata_last, c.ferros_first, c.ferros_last, c.ferros_last - c.ferros_first + 1, c.slot, c.count);
    if !write {
        return say(DONE, &alloc::format!("taken (not written): {what}"));
    }
    crate::flashlog::line(&alloc::format!("install door: writing the carve: {what}"));
    let t0 = crate::platform::cntpct();
    if let Err(r) = write_table(&old_head, &old_tail, new_head, new_tail, tail_lba) {
        return r;
    }
    // The new partition's fresh regions, zeroed, so the next boot's vault, flash log and vault process start blank (manifestus refuses to make a vault over sealed blocks it cannot open: an earlier install's, left in the blocks userdata gave up).
    let first = c.ferros_first;
    let blocks = c.ferros_last - c.ferros_first + 1;
    for (at, n) in crate::process::fresh_regions() {
        if !crate::process::zero_blocks_in(first, blocks, at, n) {
            crate::flashlog::line(&alloc::format!("install door: zeroing the new partition refused at its block A#{at}"));
            return say(IO, "the table is written, and zeroing the new partition's fresh regions was refused");
        }
    }
    let ms = crate::platform::cntpct().wrapping_sub(t0) * 1000 / crate::platform::cntfrq();
    crate::flashlog::line(&alloc::format!("install door: the carve written, read back and its fresh regions zeroed in A#{ms} ms; the vault is made at the next boot"));
    say(DONE, &alloc::format!("written, read back, the fresh regions zeroed in A#{ms} ms: {what}; reboot to make the vault"))
}

/// The changed blocks of a checked table written, the head's in order (the primary header, then its entries), then the tail's (the backup's entries, then its header last): a write torn anywhere leaves one whole table for the bootloader.
/// Then the cache flushed and both ends read back.
fn write_table(old_head: &[u8], old_tail: &[u8], new_head: &[u8], new_tail: &[u8], tail_lba: u64) -> Result<(), Vec<u8>> {
    for (img, old, base) in [(new_head, old_head, 0u64), (new_tail, old_tail, tail_lba)] {
        for (i, (nb, ob)) in img.chunks(BLOCK).zip(old.chunks(BLOCK)).enumerate() {
            if nb != ob && !crate::process::ufs_write_run(0, (base + i as u64) as u32, nb) {
                crate::flashlog::line(&alloc::format!("install door: the table's write refused at LBA A#{}", base + i as u64));
                return Err(say(IO, "the flash refused a write of the table"));
            }
        }
    }
    if !crate::process::ufs_sync(0) {
        return Err(say(IO, "the flash did not flush the table"));
    }
    match gpt_ends() {
        Ok((h, t, _)) if h == new_head && t == new_tail => Ok(()),
        _ => {
            crate::flashlog::line("install door: the table did not read back as written");
            Err(say(IO, "the table did not read back as written"))
        }
    }
}

/// Op 4 modes 2 and 3: an uncarve checked against the flash's table, and with mode 3 written and read back.
fn uncarve_table(write: bool, old_head: &[u8], old_tail: &[u8], new_head: &[u8], new_tail: &[u8], tail_lba: u64) -> Vec<u8> {
    let c = match ferros_hal::gpt::check_uncarve(BLOCK, old_head, old_tail, new_head, new_tail, tail_lba) {
        Ok(c) => c,
        Err(why) => {
            crate::flashlog::line(&alloc::format!("install door: an uncarve refused: {why}"));
            return say(REFUSED, why);
        }
    };
    let what = alloc::format!("ferros (LBA A#{}..=A#{}) gone from slot A#{}, userdata to LBA A#{}, A#{} entries", c.ferros_first, c.ferros_last, c.slot, c.userdata_last, c.count);
    if !write {
        return say(DONE, &alloc::format!("taken (not written): {what}"));
    }
    crate::flashlog::line(&alloc::format!("install door: writing the uncarve: {what}"));
    let t0 = crate::platform::cntpct();
    if let Err(r) = write_table(old_head, old_tail, new_head, new_tail, tail_lba) {
        return r;
    }
    let ms = crate::platform::cntpct().wrapping_sub(t0) * 1000 / crate::platform::cntfrq();
    crate::flashlog::line(&alloc::format!("install door: the uncarve written and read back in A#{ms} ms"));
    say(DONE, &alloc::format!("written and read back in A#{ms} ms: {what}; this device's ferros partition is userdata's now: to the bootloader and Google's wipe next"))
}

/// Op 5: a masked capsule installed, its seal added to the vault's `sealed` list.
fn seal(capsule: &[u8], store: &mut Option<ShimStore>) -> Vec<u8> {
    if capsule.is_empty() {
        return say(MALFORMED, "[5][the capsule]");
    }
    let seal = match crate::process::install_capsule(capsule) {
        Ok(s) => s,
        Err(e) => return say(REFUSED, e),
    };
    let r = crate::process::VAULT.with(|| store.as_mut().map(|s| crate::service::seal_add(s, &seal)));
    match r {
        Some(Ok(())) => {
            let mut r = alloc::vec![DONE];
            r.extend_from_slice(&seal);
            r
        }
        Some(Err(why)) => say(REFUSED, why),
        None => say(REFUSED, "no vault: carve and reboot first"),
    }
}
