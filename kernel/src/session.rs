//! The fleet session's kernel gate (docs/FLEET-SESSION.md "The first slice"; the owner, 2026-12-07: "make the identity handle the auth, rustdesk style so we can control release builds with many of the same dev features").
//!
//! A session between two devices of one fleet is verified by the identity service (payloads/fgtw, the far end of fgtw's bridge), never by the kernel: the kernel folds no chain.
//! It takes the identity service's word that a verified session asks, by name and never a kist's, as it takes its word that the fleet consented to an unbind (AUTH.md "The consent is the identity service's to check").
//! What that word reaches is here, and nothing else: the device's own log (the document the door's Read [14] answers), a restart, three facts only the kernel holds, what the kernel has measured of its entropy sources (sources.rs), and the cable as one more carrier of the session's documents.
//!
//! SYS_SESSION (process.rs), for the process named `fgtw` alone:
//! - 0 [entries]: ask for the device log with the ledger's newest `entries` (0: the console alone). Only while a person is present, and one ask at a time → 0, ERR refused. The service loop builds it (the flash log is its to read) and rings the session's bell (`BELL_SESSION`).
//! - 1 [buffer, length, byte]: the built document from `byte` on → its whole length, NOTHING while none is held.
//! - 2: the held document dropped → 0.
//! - 3: a restart, only while a person is present → 0, ERR refused. The service loop resets as it does into a written update.
//! - 4 [buffer, length]: [this kernel's commit 20][the slot booted u8: 0 a, 1 b, G#FF not known][the running program set's id 32, zeros on the plain names] → its length.
//! - 5 [buffer, length]: the oldest document a host sent over the cable (PT `ferros.fleet.session` Write) → its length, taken when the buffer holds it and left for a larger buffer when it does not; NOTHING when none waits.
//! - 6 [buffer, length]: a document for the host on the cable, read there by a held PT Read → 0, or 1 while the last one is not read yet (one at a time; the bell rings when it is).
//! - 7: ask for the sources document (sources.rs: what each entropy source the kernel reads is worth as measured; measurement only, nothing of it feeds a key). Only while a person is present, and one ask at a time with op 0's → 0, ERR refused. The service loop takes the asked readings, builds it and rings the bell; ops 1 and 2 read and drop it as they do the log. 7 is the next number free: 0 to 6 are taken above and none was ever removed.
//!
//! Ops 0, 3 and 7 are refused while device remote control is off (settings.rs `REMOTE_CONTROL`; the owner, 2026-12-08: "hence why it's off by default for a new device."): the identity service opens no session then, and the kernel does none of a session's work for it either. The cable's two ops stay, so the refusal reaches the host.
//!
//! In this slice both ends of a session are attested, so the log and the restart keep the gate the door's Read [14] has today, a person present; the locked far device (FLEET-SESSION.md build step 2) is where "a verified session" alone opens them.
//! Nothing of the cable's existing commands changes: the reboot, the door and the update ops are as they were.

use alloc::collections::VecDeque;
use alloc::vec::Vec;

/// A document the identity service asked for, built by the service loop.
#[derive(Clone, Copy)]
enum Ask {
    /// The device log with this many of the ledger's newest entries.
    Log(u32),
    /// The sources document (sources.rs).
    Sources,
}

/// What the gate holds. Only under the kernel lock, one core at a time.
pub struct State {
    /// A document asked for and not built yet.
    ask: Option<Ask>,
    /// The built document, until the identity service drops it or asks again.
    pub answer: Option<Vec<u8>>,
    restart: bool,
    /// Documents from the host on the cable, oldest first, for the identity service.
    pub from_cable: VecDeque<Vec<u8>>,
    /// Documents from the identity service, oldest first, for the host on the cable.
    to_cable: VecDeque<Vec<u8>>,
    /// The bell's count: one more at each built document, each document from the cable and each document the cable's reader took.
    rings: u64,
}

static mut STATE: State = State { ask: None, answer: None, restart: false, from_cable: VecDeque::new(), to_cable: VecDeque::new(), rings: 0 };

/// The gate's state. Under the kernel lock.
pub fn state() -> &'static mut State {
    // SAFETY: only under the kernel lock (module docs), one core at a time.
    unsafe { &mut *&raw mut STATE }
}

fn wake_service() {
    // The service loop sleeps on events: this ends its wait, as an update's steps do (update.rs).
    unsafe { core::arch::asm!("sev") };
}

impl State {
    /// Op 0. Whether the ask was taken.
    pub fn ask_log(&mut self, entries: u32) -> bool {
        if self.ask.is_some() {
            return false;
        }
        self.answer = None;
        self.ask = Some(Ask::Log(entries));
        wake_service();
        true
    }

    /// Op 7. Whether the ask was taken.
    pub fn ask_sources(&mut self) -> bool {
        if self.ask.is_some() {
            return false;
        }
        self.answer = None;
        self.ask = Some(Ask::Sources);
        wake_service();
        true
    }

    /// Op 3.
    pub fn ask_restart(&mut self) {
        self.restart = true;
        wake_service();
    }

    /// Whether nothing waits for the host on the cable (op 6 takes one document at a time).
    pub fn cable_free(&self) -> bool {
        self.to_cable.is_empty()
    }

    /// Op 6.
    pub fn for_cable(&mut self, doc: Vec<u8>) {
        self.to_cable.push_back(doc);
        wake_service();
    }
}

/// The identity service's bell rung with nothing built and nothing carried: device remote control went off (process.rs `remote_control_off`), and it drops its sessions when it looks. Under the kernel lock.
pub fn ring() {
    let s = state();
    s.rings += 1;
    crate::process::session_bell(s.rings);
}

/// Op 4's record.
pub fn facts() -> [u8; 53] {
    let mut r = [0u8; 53];
    r[..20].copy_from_slice(&crate::update::COMMIT);
    r[20] = crate::slot::booted().unwrap_or(0xFF);
    r[21..].copy_from_slice(&crate::system::running_id());
    r
}

/// A document from the host on the cable (PT `ferros.fleet.session` Write): kept for the identity service and its bell rung. Takes the kernel lock.
pub fn from_cable(doc: &[u8]) {
    crate::process::with_lock(|| {
        let s = state();
        s.from_cable.push_back(doc.to_vec());
        s.rings += 1;
        crate::process::session_bell(s.rings);
    });
}

/// The oldest document for the host on the cable, taken, and the identity service's bell rung: it may put the next. Takes the kernel lock.
pub fn to_cable() -> Option<Vec<u8>> {
    crate::process::with_lock(|| {
        let s = state();
        let doc = s.to_cable.pop_front();
        if doc.is_some() {
            s.rings += 1;
            crate::process::session_bell(s.rings);
        }
        doc
    })
}

/// The service loop's pass: a device log asked for is built and its bell rung; a restart asked is taken. Off the kernel lock: the flash log is read under its own.
pub fn step() {
    let (ask, restart) = crate::process::with_lock(|| {
        let s = state();
        // A restart waits for the cable's reader to take what is queued for it (the restart's own answer): taken at a later pass.
        let restart = s.restart && s.to_cable.is_empty();
        s.restart &= !restart;
        (s.ask, restart)
    });
    if restart {
        crate::flashlog::line("fleet session: a restart asked by a verified session (the identity service's word)");
        // This same release again: from the kernel's kept copy with no bootloader when nothing waits on one, else the reset it was (restart.rs `asked`; owner, 2026-12-10).
        #[cfg(all(feature = "pixel8", not(shim_handoff)))]
        crate::restart::asked("a verified fleet session");
        #[cfg(not(all(feature = "pixel8", not(shim_handoff))))]
        crate::platform::reboot();
    }
    let Some(ask) = ask else { return };
    // A document that did not build is answered as an empty one: the identity service says the verb failed.
    let doc = match ask {
        Ask::Log(entries) => match crate::install::device_log_document(entries) {
            Ok(doc) => {
                crate::flashlog::line(&alloc::format!("device log: read by a verified fleet session (the identity service's word): A#{} bytes, A#{entries} entries asked", doc.len()));
                doc
            }
            Err(e) => {
                crate::flashlog::line(&alloc::format!("device log: asked by a verified fleet session and did not build: {e}"));
                Vec::new()
            }
        },
        // The identity service keeps the flash log's line for a sources document that built ("session: sources read by device ..."); only a failure is said here.
        Ask::Sources => match crate::sources::document() {
            Ok(doc) => doc,
            Err(e) => {
                crate::flashlog::line(&alloc::format!("sources: asked by a verified fleet session and did not build: {e}"));
                Vec::new()
            }
        },
    };
    crate::process::with_lock(|| {
        let s = state();
        s.ask = None;
        s.answer = Some(doc);
        s.rings += 1;
        crate::process::session_bell(s.rings);
    });
}
