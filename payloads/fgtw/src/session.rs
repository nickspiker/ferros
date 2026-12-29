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

/// The most bytes of a capsule one part hands the kernel (ferros_sys `session::stow_part`): 1 MiB, copied once into the kernel's heap and put into the vault from there.
/// A part's size, never a limit on a capsule.
const STOW_PART: usize = 1 << 20;

/// A kist a session asked this device to stow, on its way to the kernel part by part (`session_stow_pump`).
struct Stowing {
    job: Job<Peer>,
    /// The capsule's BLAKE3, its address in `capsules.`.
    capsule: [u8; 32],
    bytes: Vec<u8>,
    /// The bytes handed to the kernel so far.
    at: usize,
}

/// A cable command a session carried (ferros_session `verbs::CABLE`; docs/FLEET-SESSION.md "The cable's commands over a session"), on its way through the kernel's command link (`session_carry_pump`).
struct Carrying {
    job: Job<Peer>,
    /// The command as the cable carries one: [cap 32][op][params].
    command: Vec<u8>,
    /// The kernel has it: its reply is what is waited for. Until then the link was busy, and it is handed over again at the bell.
    handed: bool,
}

/// When a carried command that answered first is handed over again to act.
#[derive(PartialEq)]
enum After {
    /// Once Photon Transport says the answer's last frame was taken or given up on.
    Net([u8; 32]),
    /// Once the answer is in the kernel's hands for the cable's reader.
    Cable,
    /// Now, or at the next bell while the kernel's link is busy.
    Now,
}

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
    /// The kist being stowed for a session: one at a time, as the kernel offers one at a time.
    stowing: Option<Stowing>,
    /// The cable command being carried for a session: one at a time, as the kernel's command link takes one.
    carrying: Option<Carrying>,
    /// A carried command whose reply said it waits to act (a reload, a reboot): handed over again once its answer has gone.
    acting: Option<(Vec<u8>, After)>,
    /// The session bell's count as `session_pass` last saw it: device remote control is asked for again only when the kernel has rung since (it rings as the switch goes off), never each pass.
    bell_seen: u64,
}

impl Sessions {
    pub(crate) fn new(me: [u8; 32]) -> Self {
        Self { end: HostEnd::new(PIECE, me), epoch: None, waiting: None, restart_after: None, gate: false, net_queue: VecDeque::new(), net_wait: None, cable_queue: VecDeque::new(), restart_cable: false, stowing: None, carrying: None, acting: None, bell_seen: 0 }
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
        // A stow under way is answered to nobody: what the kernel already holds it ends itself (its gate is the same switch and the same person).
        self.sessions.stowing = None;
        // A carried command the kernel already has runs to its end there; its reply answers nobody and is dropped when it comes (`session_carry_pump`). One that waited to act does not act.
        self.sessions.carrying = None;
        self.sessions.acting = None;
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
            Step::Held | Step::Dropped => {}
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
        if self.sessions.cable_queue.is_empty() {
            if let Some((_, after @ After::Cable)) = self.sessions.acting.as_mut() {
                *after = After::Now;
                self.session_act();
            }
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
    fn session_do(&mut self, mut job: Job<Peer>) {
        match job.what {
            What::Stow => {
                // A kist's capsule, opened from the request's blob: handed to the kernel part by part, which puts it into `capsules.` and offers it to the stower as this session's (docs/FLEET-SESSION.md "The stow verb"). The stower makes every check an offer gets and stows it with no tap, or refuses it.
                let capsule = job.argument.take().unwrap_or_default();
                if self.sessions.stowing.is_some() || !self.sessions.gate || capsule.is_empty() {
                    self.session_said(&job, b"asked to stow a kist: failed (another stow is under way, the kernel has no gate, or the capsule is empty)");
                    let docs = self.sessions.end.answer(&job, false);
                    self.session_out(job.peer(), docs);
                    return;
                }
                self.session_kept(&job, b"a kist to stow taken");
                let hash = *blake3::hash(&capsule).as_bytes();
                self.sessions.stowing = Some(Stowing { job, capsule: hash, bytes: capsule, at: 0 });
                self.session_stow_part();
            }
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
            What::Cable => {
                // One command of the cable, the request's blob: the kernel runs it as it runs the cable's, through the cable's own checks, and its reply is the answer. This service reads neither.
                let command = job.argument.take().unwrap_or_default();
                if self.sessions.carrying.is_some() || !self.sessions.gate {
                    self.session_said(&job, b"carried a cable command: failed (one is already with the kernel, or the kernel has no gate)");
                    let docs = self.sessions.end.answer_blob(&job, None);
                    self.session_out(job.peer(), docs);
                    return;
                }
                self.sessions.carrying = Some(Carrying { job, command, handed: false });
                self.session_carry_pump();
            }
            // Answered by the session itself, never a job.
            What::Offers => {}
        }
    }

    /// The carried command's end as a failure: the session answered, a line said.
    fn session_carry_fail(&mut self, words: &[u8]) {
        let Some(c) = self.sessions.carrying.take() else { return };
        self.session_said(&c.job, words);
        let docs = self.sessions.end.answer_blob(&c.job, None);
        self.session_out(c.job.peer(), docs);
    }

    /// The cable command being carried, moved on: handed to the kernel when its link is free, and its reply read and answered when it is there. Whether anything was done.
    /// Called when the command comes and at each of the kernel's bells (it rings when the link is free and when the reply is there): a doorbell, never a poll.
    fn session_carry_pump(&mut self) -> bool {
        use ferros_sys::session::{Handed, Reply};
        let mut moved = self.session_act();
        let Some(c) = self.sessions.carrying.as_mut() else {
            // A reply with nobody to answer (its session was dropped, or it is the reply of an act): read to its end, which is what drops it in the kernel.
            if let Reply::Done(total, ..) = ferros_sys::session::reply(&mut [], 0) {
                if total > 0 {
                    ferros_sys::session::reply(&mut [], total);
                }
                moved = true;
            }
            return moved;
        };
        if !c.handed {
            match ferros_sys::session::command(&c.command, false) {
                Handed::Taken => {
                    c.handed = true;
                    moved = true;
                }
                Handed::Busy => return moved,
                Handed::Refused => {
                    self.session_carry_fail(b"carried a cable command: failed (the kernel refused it: nobody present, device remote control off, more than its link takes, or a kernel from before 2026-12-29)");
                    return true;
                }
            }
        }
        // The reply's length first, then its bytes in pieces: it is held until a read reaches its end, so the length cannot change between these reads.
        let (total, replied, wants_act) = match ferros_sys::session::reply(&mut [], 0) {
            Reply::Done(total, replied, wants_act) => (total, replied, wants_act),
            // Not there yet: the bell rings when it is.
            Reply::Running => return moved,
            Reply::None => {
                self.session_carry_fail(b"carried a cable command: failed (the kernel holds no command of this service)");
                return true;
            }
        };
        let mut reply = alloc::vec![0u8; total];
        let mut at = 0;
        while at < total {
            let end = if total - at > PIECE { at + PIECE } else { total };
            if !matches!(ferros_sys::session::reply(&mut reply[at..end], at), Reply::Done(..)) {
                self.session_carry_fail(b"carried a cable command: failed (its reply came short)");
                return true;
            }
            at = end;
        }
        let Some(c) = self.sessions.carrying.take() else { return true };
        let doc = ferros_session::cable::document(replied.then_some(&reply[..]), Some(eagle())).ok();
        let docs = self.sessions.end.answer_blob(&c.job, doc.as_deref());
        let sent = self.session_out(c.job.peer(), docs);
        if wants_act {
            // Reply, then act, as on the cable: the command again once its answer has gone.
            self.session_said(&c.job, b"carried a cable command that answers first and then acts (a reload, a reboot)");
            let after = match (c.job.peer(), sent) {
                (Peer::Net(_), Some(hash)) => After::Net(hash),
                (Peer::Cable, Some(_)) => After::Cable,
                // The session is gone and nothing was sent: nobody was answered, and nothing acts.
                (_, None) => return true,
            };
            self.sessions.acting = Some((c.command, after));
            self.session_cable_pump();
        }
        true
    }

    /// A carried command that waits to act, handed to the kernel again once its time has come (`After::Now`). Whether it was.
    fn session_act(&mut self) -> bool {
        let Some((command, After::Now)) = self.sessions.acting.as_ref() else { return false };
        match ferros_sys::session::command(command, true) {
            ferros_sys::session::Handed::Busy => false,
            ferros_sys::session::Handed::Taken => {
                self.sessions.acting = None;
                true
            }
            ferros_sys::session::Handed::Refused => {
                self.sessions.acting = None;
                self.log.put(b"fgtw: session: the kernel refused a carried command's act (nobody present any more, or device remote control off)");
                self.log.line();
                true
            }
        }
    }

    /// The next part of the kist being stowed, handed to the kernel; a refusal ends the stow as failed. Whether a part was taken.
    fn session_stow_part(&mut self) -> bool {
        let Some(w) = self.sessions.stowing.as_mut() else { return false };
        let end = if w.bytes.len() - w.at > STOW_PART { w.at + STOW_PART } else { w.bytes.len() };
        // A part as the cable's offer carries one: [capsule 32][offset u64 LE][more u8][bytes].
        let mut part = Vec::with_capacity(41 + end - w.at);
        part.extend_from_slice(&w.capsule);
        part.extend_from_slice(&(w.at as u64).to_le_bytes());
        part.push((end != w.bytes.len()) as u8);
        part.extend_from_slice(&w.bytes[w.at..end]);
        match ferros_sys::session::stow_part(&part, &w.job.operator) {
            ferros_sys::session::Part::Taken => {
                w.at = end;
                true
            }
            // The last part is not kept yet: again at the kernel's bell.
            ferros_sys::session::Part::Busy => false,
            ferros_sys::session::Part::Refused => {
                self.session_stow_end(false, b"asked to stow a kist: failed (the kernel refused a part: nobody present, another kist offered and not ended, or a kernel from before)");
                false
            }
        }
    }

    /// The stow's end: the session answered done or failed, the capsule's bytes let go.
    fn session_stow_end(&mut self, done: bool, words: &[u8]) {
        let Some(w) = self.sessions.stowing.take() else { return };
        self.session_said(&w.job, words);
        let docs = self.sessions.end.answer(&w.job, done);
        self.session_out(w.job.peer(), docs);
    }

    /// The kernel rang with a stow under way: where it stands (ferros_sys `session::stow_state`), and what follows. Whether anything was done.
    fn session_stow_pump(&mut self) -> bool {
        use ferros_sys::session::stow;
        let Some(w) = self.sessions.stowing.as_ref() else { return false };
        let (at, len) = (w.at, w.bytes.len());
        match ferros_sys::session::stow_state(&w.capsule) {
            // The part is on its way into the vault, or the stower is at its checks: the bell rings again.
            Some((stow::CARRYING | stow::OFFERED, ..)) => false,
            // The last part handed over is kept: the next one.
            Some((stow::NEXT, ..)) if at < len => self.session_stow_part(),
            // Nothing handed over yet (the kernel was busy with an earlier stow's part when this one came) and the kernel holds no stow of this capsule: the first part now.
            None if at == 0 => self.session_stow_part(),
            Some((stow::STOWED, ..)) => {
                self.session_stow_end(true, b"asked to stow a kist: stowed, with no tap");
                true
            }
            Some((stow::ENDED, _, why, _)) => {
                self.log.put(b"fgtw: session: the stower ended the offer without stowing it, its reason A#");
                self.log.dec(why as u64);
                self.log.put(b" (ferros_kist offer::why; the stower's own line has the words)");
                self.log.line();
                self.session_stow_end(false, b"asked to stow a kist: failed (the stower refused it, or the person left)");
                true
            }
            // Not kept by the vault, not offered, or a stow the kernel no longer holds.
            _ => {
                self.session_stow_end(false, b"asked to stow a kist: failed (the kernel did not keep or offer the capsule; its console says why)");
                true
            }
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
        if self.sessions.acting.as_ref().is_some_and(|(_, after)| *after == After::Net(*hash)) {
            if let Some((_, after)) = self.sessions.acting.as_mut() {
                *after = After::Now;
            }
            self.session_act();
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
        let rang = rung != self.sessions.bell_seen;
        if rang {
            self.sessions.bell_seen = rung;
            self.session_control();
        }
        // What waits for the cable's reader: the next document once the kernel has room for it.
        let mut busy = self.session_cable_pump();
        // A stow under way follows the kernel's bell: the next part, or its end.
        if rang {
            busy |= self.session_stow_pump();
            busy |= self.session_carry_pump();
        }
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
