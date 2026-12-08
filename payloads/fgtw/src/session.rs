//! The fleet session's far end (docs/FLEET-SESSION.md "The first slice"; ferros_session `host`; fgtw BRIDGE.md "the host").
//! The owner, 2026-12-07: "make the identity handle the auth, rustdesk style"; "That way if I'm attested here you can get into this device"; "USB, LAN, WAN, those are just connection priorities".
//!
//! A device of this person's fleet, attested now, opens a session with this one and asks for a row of the one table (ferros_session `verbs::table`).
//! Nothing is pressed here: the asker's proof of the fleet's current key is the consent.
//! This service checks the session (the chain it holds, its own device key, the epoch its own fleet key derives) and does what is asked; what only the kernel holds it asks of the kernel by name (ferros_sys `session`).
//!
//! The carriers are two today and the session does not know which it rides: the network (Photon Transport on the frame port, as every fleet frame) and the cable (the kernel hands the host's documents over, kernel session.rs).
//! With nobody attested here every hello is answered "nobody here": the anchor and the locked mode (FLEET-SESSION.md build steps 1 and 2) are this same service given something to check with while locked.
//! At the lock every session is dropped and its keys overwritten (`session_lock`, fgtw BRIDGE.md section 5).

use crate::{eagle, now_us, Client, Region, NET_BELL};
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicU64, Ordering};
use ferros_session::facts::{self, Facts};
use ferros_session::host::{Fleet, HostEnd, Job, Step};
use ferros_session::verbs::What;
use fgtw::pq::KeyBundle;
use photon_core::pt::Addr;

/// Where a session's documents come from and go back to.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Peer {
    /// A device on the network, by its address.
    Net(Addr),
    /// The host on the cable.
    Cable,
}

/// The most bytes of a sealed blob one document carries: 64 KiB, a size Photon Transport moves as one short transfer and the cable as one read.
/// A carrier's size, never a limit on a blob.
const PIECE: usize = 1 << 16;

/// The ledger entries the `log` verb asks the kernel for: every one it holds, which the kernel answers within the room its device log has (install.rs `LOG_ROOM`).
const LOG_ENTRIES: u64 = u32::MAX as u64;

/// The kernel's bell for this service (ferros_sys `BELL_SESSION`): a device log built, or a document from the cable.
static BELL: AtomicU64 = AtomicU64::new(0);
/// `watch`'s stack: it only waits and rings.
static STACK: Region<{ 1 << 14 }> = Region(UnsafeCell::new([0; 1 << 14]));

/// The bell's watcher: asleep on `BELL` until the kernel moves it, then rings the loop (`NET_BELL`), as the identity's lock watcher does.
/// A doorbell, never a poll.
extern "C" fn watch(_: u64) -> ! {
    loop {
        let seen = BELL.load(Ordering::Acquire);
        ferros_sys::wait_world(&BELL, seen, 0);
        NET_BELL.fetch_add(1, Ordering::AcqRel);
        ferros_sys::wake(&NET_BELL, 1);
    }
}

pub(crate) struct Sessions {
    end: HostEnd<Peer>,
    /// The fleet key in hand when the epoch's public bundle was last derived, and that bundle: derived once a key (two post-quantum key generations), not once a hello.
    epoch: Option<([u8; 32], KeyBundle)>,
    /// A device log asked of the kernel and not built yet: the job it answers.
    waiting: Option<Job<Peer>>,
    /// A restart asked over the network: the answer's frame, restarted once Photon Transport says it was taken or given up on.
    restart_after: Option<[u8; 32]>,
    /// Whether the kernel has the gate (a kernel from before 2026-12-07 has none, and the bell is refused).
    gate: bool,
}

impl Sessions {
    pub(crate) fn new(me: [u8; 32]) -> Self {
        Self { end: HostEnd::new(PIECE, me), epoch: None, waiting: None, restart_after: None, gate: false }
    }
}

impl Client {
    /// Once, at the service's start: the kernel's bell and its watcher.
    pub(crate) fn session_start(&mut self) {
        self.sessions.gate = ferros_sys::bell(ferros_sys::BELL_SESSION, &BELL);
        if self.sessions.gate {
            // SAFETY: the watcher's stack, given to it alone, once.
            ferros_sys::thread_spawn(watch, unsafe { &mut *STACK.0.get() }, 0);
        } else {
            self.log.put(b"fgtw: session: this kernel has no fleet session gate (one from before 2026-12-07): the log, the console and the restart answer failed, and the cable carries no session");
            self.log.line();
        }
    }

    /// THE LOCK: every session dropped, its keys overwritten, and the epoch bundle with the key it came from.
    pub(crate) fn session_lock(&mut self) {
        let n = self.sessions.end.sessions();
        self.sessions.end.lock();
        if let Some((key, _)) = self.sessions.epoch.as_mut() {
            crate::wipe(key);
        }
        self.sessions.epoch = None;
        self.sessions.waiting = None;
        self.sessions.restart_after = None;
        if n > 0 {
            self.log.put(b"fgtw: session: A#");
            self.log.dec(n as u64);
            self.log.put(b" session(s) dropped at the lock, their keys overwritten");
            self.log.line();
        }
    }

    /// A session document off the network (`on_frame`).
    pub(crate) fn session_frame(&mut self, from: Addr, bytes: &[u8]) {
        self.session_take(Peer::Net(from), bytes);
    }

    /// One document from `peer`: the session's step, and what comes of it.
    fn session_take(&mut self, peer: Peer, bytes: &[u8]) {
        fgtw::set_clock(eagle());
        // What this device holds while a person is attested on it: the chain, and the epoch its own fleet key derives. The asker must prove that very key.
        let chain = match (self.bound, self.hp, self.fleet_key) {
            (true, Some(hp), Some(key)) => {
                if self.sessions.epoch.as_ref().map(|(k, _)| *k) != Some(key) {
                    self.sessions.epoch = Some((key, fgtw::pq::epoch_bundle(&key).public()));
                }
                self.held.borrow().get(&hp).cloned()
            }
            _ => None,
        };
        let step = {
            let fleet = match (&chain, &self.sessions.epoch) {
                (Some(chain), Some((_, epoch))) => Some(Fleet { signer: &self.keys, chain, epoch }),
                _ => None,
            };
            self.sessions.end.on_message(&peer, bytes, fleet.as_ref())
        };
        match step {
            Step::Send(docs) => {
                self.session_out(&peer, docs);
            }
            Step::Do(job) => self.session_do(job),
            Step::Dropped => {}
        }
    }

    /// Documents to a peer, in order: reliable frames on the network, the kernel's queue for the cable. The last document's name as Photon Transport tracks it.
    fn session_out(&mut self, peer: &Peer, docs: Vec<Vec<u8>>) -> Option<[u8; 32]> {
        let mut last = None;
        for d in docs {
            last = Some(*blake3::hash(&d).as_bytes());
            match peer {
                Peer::Net(to) => {
                    let out = self.pt.send(*to, d, now_us(), eagle());
                    self.send_all(out);
                }
                Peer::Cable => {
                    ferros_sys::session::cable_put(&d);
                }
            }
        }
        last
    }

    fn session_said(&mut self, job: &Job<Peer>, words: &[u8]) {
        self.log.put(b"fgtw: session: ");
        self.log.fp(&job.operator);
        self.log.put(match job.peer() {
            Peer::Net(_) => b" (the network) ",
            Peer::Cable => b" (the cable) ",
        });
        self.log.put(words);
        self.log.line();
    }

    /// A request that named a row of the table.
    fn session_do(&mut self, job: Job<Peer>) {
        match job.what {
            What::Log | What::Console => {
                let entries = if job.what == What::Log { LOG_ENTRIES } else { 0 };
                // One at a time: the kernel builds one document and holds it until it is read.
                if self.sessions.waiting.is_none() && self.sessions.gate && ferros_sys::session::ask_log(entries) {
                    self.session_said(&job, if job.what == What::Log { b"asks for the device's log" } else { b"asks for the console" });
                    self.sessions.waiting = Some(job);
                } else {
                    self.session_said(&job, b"asked for the log: failed (the kernel refused, or one is being built)");
                    let docs = self.sessions.end.answer_blob(&job, None);
                    self.session_out(job.peer(), docs);
                }
            }
            What::Facts => {
                self.session_said(&job, b"asks for the device's facts");
                let doc = facts::document(&self.session_facts(), Some(eagle())).ok();
                let docs = self.sessions.end.answer_blob(&job, doc.as_deref());
                self.session_out(job.peer(), docs);
            }
            What::Screen => {
                // The display keeps its screenshot in its own memory and hands it to no process (its op 85 says where only on a development build): until it has an op that does, the verb exists and fails.
                self.session_said(&job, b"asked for the screen: failed (the display hands its screenshot to no process yet)");
                let docs = self.sessions.end.answer_blob(&job, None);
                self.session_out(job.peer(), docs);
            }
            What::Restart => {
                self.session_said(&job, b"asks for a restart");
                let docs = self.sessions.end.answer(&job, self.sessions.gate);
                let sent = self.session_out(job.peer(), docs);
                match job.peer() {
                    // The answer first: the restart once Photon Transport says the frame was taken, or gave up on it (`session_sent`).
                    Peer::Net(_) => self.sessions.restart_after = sent,
                    // The kernel restarts once the cable's reader has taken the answer (kernel session.rs `step`).
                    Peer::Cable => {
                        ferros_sys::session::restart();
                    }
                }
            }
            // Answered by the session itself, never a job.
            What::Offers => {}
        }
    }

    /// Photon Transport's word on a frame (`Event::Sent`): a restart's answer delivered or given up on is the restart.
    pub(crate) fn session_sent(&mut self, hash: &[u8; 32]) {
        if self.sessions.restart_after.as_ref() == Some(hash) {
            self.sessions.restart_after = None;
            if !ferros_sys::session::restart() {
                self.log.put(b"fgtw: session: the kernel refused the restart (nobody present any more)");
                self.log.line();
            }
        }
    }

    /// The device's facts (ferros_session `facts`): the kernel's own three, the facts every process may read, and the IP stack's routes.
    fn session_facts(&mut self) -> Facts {
        let k = ferros_sys::session::facts();
        let f = ferros_sys::facts();
        let routes = self.udp.flags();
        Facts {
            kernel: k.map(|k| core::array::from_fn(|i| k[i])),
            board: f.board(),
            slot: k.and_then(|k| (k[20] < 2).then_some(k[20] as u64)),
            programs: k.map(|k| core::array::from_fn(|i| k[21 + i])).filter(|id: &[u8; 32]| *id != [0; 32]),
            up_microseconds: Some(now_us()),
            // This service holds the fleet key only while a person is attested.
            person_present: Some(self.fleet_key.is_some()),
            processes: f.processes(),
            vault_keys: f.vault_keys(),
            battery_percent: f.battery_pct(),
            usb_link: f.usb_link(),
            route_ipv4: routes.map(|r| r & 1 != 0),
            route_ipv6: routes.map(|r| r & 2 != 0),
        }
    }

    /// Each pass of the loop: the cable's documents taken, and a device log the kernel has built answered. Whether anything was done.
    pub(crate) fn session_pass(&mut self) -> bool {
        if !self.sessions.gate {
            return false;
        }
        let mut busy = false;
        // The cable: each document as the kernel holds it, the buffer grown to the length the kernel says when one does not fit.
        let mut buf = alloc::vec![0u8; 1 << 12];
        while let Some(n) = ferros_sys::session::cable_take(&mut buf) {
            busy = true;
            if n > buf.len() {
                buf.resize(n, 0);
                continue;
            }
            let doc = buf[..n].to_vec();
            self.session_take(Peer::Cable, &doc);
        }
        // The device log asked for: read once the kernel holds it, in pieces, then let go.
        if self.sessions.waiting.is_some() {
            if let Some(len) = ferros_sys::session::read(&mut [], 0) {
                busy = true;
                let mut doc = alloc::vec![0u8; len];
                let mut at = 0;
                while at < len {
                    let end = if len - at > PIECE { at + PIECE } else { len };
                    // The document is held until `done`, so its length cannot change between these reads.
                    if ferros_sys::session::read(&mut doc[at..end], at).is_none() {
                        break;
                    }
                    at = end;
                }
                ferros_sys::session::done();
                if let Some(job) = self.sessions.waiting.take() {
                    // An empty document is the kernel's word that it did not build.
                    let whole = at == len && len > 0;
                    self.session_said(&job, if whole { b"is answered the log" } else { b"asked for the log: failed (the kernel could not build it)" });
                    let docs = self.sessions.end.answer_blob(&job, whole.then_some(&doc[..]));
                    self.session_out(job.peer(), docs);
                }
            }
        }
        busy
    }
}
