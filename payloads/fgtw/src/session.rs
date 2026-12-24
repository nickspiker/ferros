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
//!
//! DEVICE REMOTE CONTROL (docs/FLEET-SESSION.md "Device remote control, the switch"; the owner, 2026-12-08: "If I'm attested, it should be able to control my entire fleet, hence why it's off by default for a new device."; "Gate both."; turned on "behind approve."): this service opens no session while the device's switch is off.
//! The switch is the kernel's (ferros_sys `approve::remote_control`, kept in the device's settings document, never the identity's): asked for at each document a carrier hands over, never remembered between two, and again when the kernel rings the session's bell, which it does as the switch goes off.
//! Off, a hello is answered "device remote control is off on that device" and every open session is dropped at once, its keys overwritten, with no closing message (`session_control`).

use crate::{eagle, now_us, Client, Region, NET_BELL};
use alloc::collections::VecDeque;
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
    /// The fleet key in hand and the held fan-out's revision when the epoch's public bundle was last worked out, and that bundle: once a key and a fan-out (post-quantum key generations), not once a hello.
    epoch: Option<([u8; 32], u64, KeyBundle)>,
    /// A document asked of the kernel and not built yet (the log, the console or the sources): the job it answers.
    waiting: Option<Job<Peer>>,
    /// A restart asked over the network: the answer's frame, restarted once Photon Transport says it was taken or given up on.
    restart_after: Option<[u8; 32]>,
    /// Whether the kernel has the gate (a kernel from before 2026-12-07 has none, and the bell is refused).
    gate: bool,
    /// Documents for peers on the network, oldest first, sent one at a time: the next when Photon Transport says the last was taken or given up on (`net_wait`, its peer and name).
    /// WHY one at a time: Photon Transport names a peer's transfers in flight by one of 26 letters, and a log or a screen is more pieces than that; sent together, two transfers would share a letter.
    net_queue: VecDeque<(Addr, Vec<u8>)>,
    net_wait: Option<(Addr, [u8; 32])>,
    /// Documents for the host on the cable, oldest first: the kernel holds one at a time (its bell rings when the host has read it).
    cable_queue: VecDeque<Vec<u8>>,
    /// A restart asked over the cable: told to the kernel once the cable's queue here is empty, so the answer is in the kernel's hands first.
    restart_cable: bool,
    /// The session bell's count as `session_pass` last saw it: device remote control is asked for again only when the kernel has rung since (it rings as the switch goes off), never each pass.
    bell_seen: u64,
}

impl Sessions {
    pub(crate) fn new(me: [u8; 32]) -> Self {
        Self { end: HostEnd::new(PIECE, me), epoch: None, waiting: None, restart_after: None, gate: false, net_queue: VecDeque::new(), net_wait: None, cable_queue: VecDeque::new(), restart_cable: false, bell_seen: 0 }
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
        if let Some((key, _, _)) = self.sessions.epoch.as_mut() {
            crate::wipe(key);
        }
        self.sessions.epoch = None;
        self.session_drop(b" session(s) dropped at the lock, their keys overwritten");
    }

    /// DEVICE REMOTE CONTROL as the kernel says it now (the device's own switch, off on a new device): said to the session's end, and when it is off every session is dropped at once with what was queued for it.
    /// Asked of the kernel each time, never kept: the answer a hello gets is the switch as it stands at that hello.
    fn session_control(&mut self) {
        let on = ferros_sys::approve::remote_control(ferros_sys::cap(self.log.grants, crate::S_UNLOCK));
        if !on && (self.sessions.end.controlled() || self.sessions.end.sessions() > 0) {
            self.session_drop(b" session(s) dropped as device remote control went off, their keys overwritten");
        }
        self.sessions.end.control(on);
    }

    /// Every session dropped (their keys overwritten as they drop), and with them what they waited for and what was queued for their peers. `words` end the console line that says how many.
    fn session_drop(&mut self, words: &[u8]) {
        let n = self.sessions.end.sessions();
        self.sessions.end.lock();
        self.sessions.waiting = None;
        self.sessions.restart_after = None;
        // What was queued was sealed to sessions that are gone: nothing of it is sent.
        self.sessions.net_queue.clear();
        self.sessions.cable_queue.clear();
        self.sessions.restart_cable = false;
        if n > 0 {
            self.log.put(b"fgtw: session: A#");
            self.log.dec(n as u64);
            self.log.put(words);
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
        // The switch as it stands at this document: with it off the end opens nothing and answers the hello with the reason.
        self.session_control();
        // What this device holds while a person is attested on it: the chain, and the epoch its own fleet key derives. The asker must prove that very key.
        let chain = match (self.bound, self.hp, self.fleet_key) {
            (true, Some(hp), Some(key)) => {
                let (rev, named) = {
                    let h = self.held_fan.borrow();
                    (h.revision(&hp), h.blob(&hp).and_then(fgtw::fanout_blob_epoch_pub))
                };
                if self.sessions.epoch.as_ref().map(|(k, r, _)| (*k, *r)) != Some((key, rev)) {
                    // The asker signs its proof with the epoch bundle the published fan-out names (fgtw bridge.rs `hello_signed`): a header written before the lattice move names the Falcon bundle until the fan-out is next written. So the bundle held to here is the held fan-out's when the key derives it, and with no fan-out held the one a new header would name.
                    let epoch = named.and_then(|n| fgtw::pq::epoch_bundle_named(&key, &n)).unwrap_or_else(|| fgtw::pq::epoch_bundle(&key)).public();
                    self.sessions.epoch = Some((key, rev, epoch));
                }
                self.held.borrow().get(&hp).cloned()
            }
            _ => None,
        };
        let step = {
            let fleet = match (&chain, &self.sessions.epoch) {
                (Some(chain), Some((_, _, epoch))) => Some(Fleet { signer: &self.keys, chain, epoch }),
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

    /// Documents to a peer, in order, each queued for its carrier and sent one at a time (`session_net_pump`, `session_cable_pump`). The last document's name as Photon Transport tracks it.
    fn session_out(&mut self, peer: &Peer, docs: Vec<Vec<u8>>) -> Option<[u8; 32]> {
        let mut last = None;
        for d in docs {
            last = Some(*blake3::hash(&d).as_bytes());
            match peer {
                Peer::Net(to) => self.sessions.net_queue.push_back((*to, d)),
                Peer::Cable => self.sessions.cable_queue.push_back(d),
            }
        }
        self.session_net_pump();
        self.session_cable_pump();
        last
    }

    /// The network's queue: the next document handed to Photon Transport when none is in flight.
    fn session_net_pump(&mut self) {
        while self.sessions.net_wait.is_none() {
            let Some((to, d)) = self.sessions.net_queue.pop_front() else { break };
            let hash = *blake3::hash(&d).as_bytes();
            let out = self.pt.send(to, d, now_us(), eagle());
            // Nothing to send is a document already in flight to that peer (the transport sends a frame once): its word comes under the same name.
            self.sessions.net_wait = Some((to, hash));
            self.send_all(out);
        }
    }

    /// The cable's queue: each document put while the kernel takes it (one at a time there), and a restart asked over the cable told once the queue is empty. Whether anything was put.
    fn session_cable_pump(&mut self) -> bool {
        let mut put = false;
        while let Some(d) = self.sessions.cable_queue.front() {
            if !ferros_sys::session::cable_put(d) {
                break;
            }
            self.sessions.cable_queue.pop_front();
            put = true;
        }
        if self.sessions.restart_cable && self.sessions.cable_queue.is_empty() {
            self.sessions.restart_cable = false;
            // The kernel restarts once the cable's reader has taken the answer (kernel session.rs `step`).
            ferros_sys::session::restart();
        }
        put
    }

    /// A line of the flash log, which the person can read afterwards (the kernel names this service as its writer): what a session took of this device, and which device took it.
    /// The asker is named by its device key's first four bytes: this service keeps no names of the fleet's devices.
    fn session_kept(&mut self, job: &Job<Peer>, words: &[u8]) {
        self.log.put(b"session: ");
        self.log.put(words);
        self.log.put(b" by device ");
        self.log.fp(&job.operator);
        self.log.put(match job.peer() {
            Peer::Net(_) => b" over the network",
            Peer::Cable => b" over the cable",
        });
        self.log.kept();
    }

    /// The screen as one VSF visual (ferros_session `screen`): the display's finished frame, taken fresh at this ask (display op 94, which it answers to this service alone), read in the display's replies and encoded here.
    fn session_screen(&mut self) -> Result<Vec<u8>, &'static [u8]> {
        let display = ferros_sys::cap(self.log.grants, crate::S_DISPLAY);
        let mut r = [0u8; 9];
        // Held by the display until its next pass has the frame.
        if ferros_sys::call(display, &[94, 0], &mut r) != 9 || r[0] != 0 {
            return Err(b"the display took no frame (an init or a display from before 2026-12-08, or no room for it)");
        }
        let (width, height) = (u16::from_le_bytes([r[5], r[6]]) as usize, u16::from_le_bytes([r[7], r[8]]) as usize);
        let mut screen = ferros_session::screen::Screen::new(width, height).ok_or(&b"the display named a frame with no pixels"[..])?;
        let whole = screen.bytes() as u64;
        let mut buf = alloc::vec![0u8; 1 << 18];
        let mut req = [0u8; 14];
        req[0] = 94;
        req[1] = 1;
        req[2..6].copy_from_slice(&r[1..5]);
        let mut at = 0u64;
        while at < whole {
            req[6..14].copy_from_slice(&at.to_le_bytes());
            let n = ferros_sys::call(display, &req, &mut buf);
            // WHY the checks: the reply is another process's. An empty one is its word that the frame is gone (another take), and a run past the frame's end is refused by `feed`.
            if n == ferros_sys::ERR || n == 0 || n as usize > buf.len() || !screen.feed(&buf[..n as usize]) {
                return Err(b"the display's frame came short");
            }
            at += n;
        }
        screen.document().map_err(|_| &b"the visual did not build"[..])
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
                    self.session_kept(&job, if job.what == What::Log { b"log taken" } else { b"console taken" });
                    self.sessions.waiting = Some(job);
                } else {
                    self.session_said(&job, b"asked for the log: failed (the kernel refused, or one is being built)");
                    let docs = self.sessions.end.answer_blob(&job, None);
                    self.session_out(job.peer(), docs);
                }
            }
            What::Sources => {
                // What each entropy source the kernel reads is worth, as measured (ferros_sources; docs/KOHI.md "The measurement verb"): the kernel's own document, built by its service loop and read as the log is. Measurement only.
                // One at a time with the log: the kernel builds one document and holds it until it is read.
                if self.sessions.waiting.is_none() && self.sessions.gate && ferros_sys::session::ask_sources() {
                    self.session_kept(&job, b"sources read");
                    self.sessions.waiting = Some(job);
                } else {
                    self.session_said(&job, b"asked for the sources: failed (the kernel refused or is from before 2026-12-08, or a document is being built)");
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
                // The screen is the person's: answered only here, to a session this service verified with the person attested, and a line kept so the person can see it was taken.
                let doc = match self.session_screen() {
                    Ok(doc) => {
                        self.session_kept(&job, b"screen taken");
                        Some(doc)
                    }
                    Err(why) => {
                        self.session_said(&job, b"asked for the screen: failed");
                        self.log.put(b"fgtw: session: ");
                        self.log.put(why);
                        self.log.line();
                        None
                    }
                };
                let docs = self.sessions.end.answer_blob(&job, doc.as_deref());
                self.session_out(job.peer(), docs);
            }
            What::Restart => {
                self.session_kept(&job, b"restart asked");
                let docs = self.sessions.end.answer(&job, self.sessions.gate);
                let sent = self.session_out(job.peer(), docs);
                match job.peer() {
                    // The answer first: the restart once Photon Transport says the frame was taken, or gave up on it (`session_sent`).
                    Peer::Net(_) => self.sessions.restart_after = sent,
                    // Once the answer is in the kernel's hands for the cable's reader (`session_cable_pump`).
                    Peer::Cable => {
                        self.sessions.restart_cable = true;
                        self.session_cable_pump();
                    }
                }
            }
            // Answered by the session itself, never a job.
            What::Offers => {}
        }
    }

    /// Photon Transport's word on a frame (`Event::Sent`): the next queued document goes; a restart's answer delivered or given up on is the restart.
    pub(crate) fn session_sent(&mut self, hash: &[u8; 32], ok: bool) {
        if let Some((to, _)) = self.sessions.net_wait.filter(|(_, h)| h == hash) {
            self.sessions.net_wait = None;
            if !ok {
                // The peer is not answering: the rest of what was queued for it goes nowhere.
                self.sessions.net_queue.retain(|(a, _)| *a != to);
            }
            self.session_net_pump();
        }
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
        // The kernel rang since the last pass: device remote control may have gone off (it rings as it does), and then every session ends now. A doorbell, never a poll.
        let rung = BELL.load(Ordering::Acquire);
        if rung != self.sessions.bell_seen {
            self.sessions.bell_seen = rung;
            self.session_control();
        }
        // What waits for the cable's reader: the next document once the kernel has room for it.
        let mut busy = self.session_cable_pump();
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
        // The document asked for (the log, or the sources): read once the kernel holds it, in pieces, then let go.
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
                    let words: &[u8] = match (job.what == What::Sources, whole) {
                        (false, true) => b"is answered the log",
                        (false, false) => b"asked for the log: failed (the kernel could not build it)",
                        (true, true) => b"is answered the sources",
                        (true, false) => b"asked for the sources: failed (the kernel could not build them)",
                    };
                    self.session_said(&job, words);
                    let docs = self.sessions.end.answer_blob(&job, whole.then_some(&doc[..]));
                    self.session_out(job.peer(), docs);
                }
            }
        }
        busy
    }
}
