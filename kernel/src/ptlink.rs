//! The kernel's PT commands, fed by the USB driver process (USB.md). The kernel has no USB of its own since 2026-11-01: the process is the bridge's only way in, and init's keeper starts it again should it end.
//!
//! The process receives Photon Transport from the bridge and hands each assembled command here (`SYS_PT` op 0). The service loop runs it through its dispatch (service.rs `run`) and leaves the raw reply here for the process to take (op 1) and send. Reload, reboot and `diag android` answer first and act only when the process asks again with op 3, after its reply has gone out: "reply, then act".
//!
//! The `usb` power switch readies the link for the process: the Type-C switch, the eUSB2 PHY, the DMA path, the parts that are not the controller's.
//!
//! A SECOND WAY IN (2026-12-29; docs/FLEET-SESSION.md "The cable's commands over a session"): the identity service hands over a command a verified fleet session carried (`SYS_SESSION` ops 10 and 11), as the USB process hands over the cable's.
//! It goes through this same link, one command at a time, so the service loop runs it through the same dispatch and the same checks: the session only carries.
//! Each command has its owner (`Owner`), and its reply goes to that owner alone.
//! The session's command waits its turn at the identity service, which is told the link is busy and rung when it is free; the cable's waits here (`usb_waiting`), since the USB process takes a refusal as the kernel's failure and ends.
//!
//! Every function here runs with the kernel lock held: from a syscall, or from the service loop through `with_lock`.

use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};

/// A submitted command waits in the inbox: read without the lock by the service loop, which then neither sleeps nor hands out a time slice before running it.
pub static INBOX_FULL: AtomicBool = AtomicBool::new(false);
/// A command has come over the link this boot: the host reached the device all the way (the development rescue's sign of a working link, service.rs `usb_rescue_to_fastboot`).
pub static CAME: AtomicBool = AtomicBool::new(false);

/// Commands up to 1 MiB are copied to the heap; larger ones, up to 6 MiB, into a fixed region outside it, so a large store put cannot run the heap out by fragmentation.
const SMALL: usize = 1 << 20;

/// That region: 6 MiB between the DMA pool and the reload stub, inside the kernel's cacheable window (cachemap WINDOW).
pub const BIG: (usize, usize) = (0x81A0_0000, 0x8200_0000);

pub enum Payload {
    Heap(Vec<u8>),
    Big(usize),
    /// A large command that came while the region was held (`hold_big`): its bytes not kept.
    Refused,
}

impl Payload {
    pub fn bytes(&self) -> &[u8] {
        match self {
            Payload::Heap(v) => v,
            // SAFETY: BIG is kernel memory outside the heap, mapped, and nothing else writes it while a submitted command holds it (one command at a time).
            Payload::Big(n) => unsafe { core::slice::from_raw_parts(BIG.0 as *const u8, *n) },
            Payload::Refused => &[],
        }
    }
}

/// Who handed a command over, and so who takes its reply.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    /// The USB process: the cable.
    Usb,
    /// The identity service, for a fleet session it verified.
    Session,
}

/// A submitted command and whether this is the act (op 3) of one that answered first.
pub struct Submitted {
    pub payload: Payload,
    pub act: bool,
    pub owner: Owner,
}

/// What `submit` came to.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Taken {
    /// In the inbox, or (the cable's) waiting behind the session's.
    Yes,
    /// The session's, while another command is in: again when the session's bell rings.
    Busy,
    /// Too large, or the owner's last command is not answered yet.
    No,
}

struct Link {
    inbox: Option<Submitted>,
    /// The reply, whether one was given at all, whether the command waits for its act, and whose it is.
    outbox: Option<(Vec<u8>, bool, bool, Owner)>,
    /// A command is in: submitted, and its reply not yet taken in full.
    busy: bool,
    /// Whose command is in, while `busy`.
    owner: Owner,
    /// The USB process's generation, moved by each `reset` (a new process), and the generation and the owner of the command the service loop took: a reply to a command of a USB process that has ended is dropped, never handed to its successor as the answer to its own first command.
    epoch: u64,
    served: u64,
    served_owner: Owner,
    /// The cable's command that came while the session's was in: the next one into the inbox.
    usb_waiting: Option<Submitted>,
    /// The session's command was told the link is busy: its bell is rung when the link is free.
    session_waits: bool,
    /// The large-command region is a long command's still (service.rs, ferros_cable::command::held): its put reads its value from there after its command was answered STILL, so a large command that comes meanwhile is not copied over it (`Payload::Refused`).
    big_held: bool,
}

static mut LINK: Link = Link { inbox: None, outbox: None, busy: false, owner: Owner::Usb, epoch: 0, served: 0, served_owner: Owner::Usb, usb_waiting: None, session_waits: false, big_held: false };

fn link() -> &'static mut Link {
    // SAFETY: only under the kernel lock (module doc).
    unsafe { &mut *&raw mut LINK }
}

/// A command of `len` bytes copied by `fill` to where it is kept. None when it is too large for where it would go.
/// `big_free`: nothing reads or holds the large-command region now, so a large command may be copied into it.
fn kept(len: usize, big_free: bool, fill: impl FnOnce(&mut [u8])) -> Option<Payload> {
    if len <= SMALL {
        let mut v = alloc::vec![0u8; len];
        fill(&mut v);
        Some(Payload::Heap(v))
    } else if !big_free {
        Some(Payload::Refused)
    } else if len <= BIG.1 - BIG.0 {
        // SAFETY: as Payload::bytes.
        fill(unsafe { core::slice::from_raw_parts_mut(BIG.0 as *mut u8, len) });
        Some(Payload::Big(len))
    } else {
        None
    }
}

/// A command into the inbox, the link its owner's until the reply is taken.
fn put(l: &mut Link, c: Submitted) {
    l.owner = c.owner;
    l.inbox = Some(c);
    INBOX_FULL.store(true, Ordering::Relaxed);
    l.busy = true;
}

/// The link let go by the command that had it: the cable's waiting command is the next in, else a session told "busy" is rung.
fn free(l: &mut Link) {
    l.busy = false;
    if let Some(c) = l.usb_waiting.take() {
        put(l, c);
        // The service loop may be asleep on its events: it looks now.
        crate::machine::wake();
    } else if core::mem::take(&mut l.session_waits) {
        crate::session::ring();
    }
}

/// Op 0 (act false) or 3 (true), and the session's op 10: take a command of `len` bytes, copied by `fill` into the slice given.
pub fn submit(len: usize, act: bool, owner: Owner, fill: impl FnOnce(&mut [u8])) -> Taken {
    let l = link();
    match (l.busy, owner) {
        (false, _) => {
            let Some(payload) = kept(len, !l.big_held, fill) else { return Taken::No };
            put(l, Submitted { payload, act, owner });
            if owner == Owner::Usb {
                CAME.store(true, Ordering::Relaxed);
            }
            Taken::Yes
        }
        // The cable's own last command is not answered yet, or one of its already waits: one at a time is its protocol.
        (true, Owner::Usb) if l.owner == Owner::Usb || l.usb_waiting.is_some() => Taken::No,
        // The cable's, behind the session's: kept here until the session's reply is taken. The large-command region is the session's command's while that is large (its bytes are read from there until it is answered), and a long command's while held.
        (true, Owner::Usb) => {
            let big_free = !l.big_held && !matches!(l.inbox.as_ref().map(|c| &c.payload), Some(Payload::Big(_))) && !SERVING_BIG.load(Ordering::Relaxed);
            let Some(payload) = kept(len, big_free, fill) else { return Taken::No };
            l.usb_waiting = Some(Submitted { payload, act, owner });
            CAME.store(true, Ordering::Relaxed);
            Taken::Yes
        }
        // The session's own last reply was never taken (an identity service that ended with a command in, and started again): dropped, and this one is handed over afresh.
        (true, Owner::Session) if l.owner == Owner::Session && l.outbox.is_some() => {
            l.outbox = None;
            // The cable's waiting command goes first, as it would have at that reply's take.
            free(l);
            submit(len, act, owner, fill)
        }
        (true, Owner::Session) => {
            l.session_waits = true;
            Taken::Busy
        }
    }
}

/// The command the service loop took and has not answered is in the large-command region.
static SERVING_BIG: AtomicBool = AtomicBool::new(false);

/// The service loop's side: the command waiting, if any.
pub fn take_inbox() -> Option<Submitted> {
    INBOX_FULL.store(false, Ordering::Relaxed);
    let l = link();
    let c = l.inbox.take()?;
    l.served = l.epoch;
    l.served_owner = c.owner;
    SERVING_BIG.store(matches!(c.payload, Payload::Big(_)), Ordering::Relaxed);
    Some(c)
}

/// The service loop's side: the command's reply (`replied` false: none, as after a reload or a reboot, which only act). Dropped when the process that sent the command has ended since (`epoch`): a vault put or a held read outlives a USB process that gave up on it (2026-11-12), and its reply would otherwise answer the next process's first command.
/// A session's reply is its owner's whatever the USB process did meanwhile, and the identity service's bell is rung: it takes it then (`SYS_SESSION` op 11).
pub fn reply(bytes: Vec<u8>, replied: bool, wants_act: bool) {
    let l = link();
    SERVING_BIG.store(false, Ordering::Relaxed);
    if l.served_owner == Owner::Usb && l.served != l.epoch {
        crate::flashlog::line(&alloc::format!("usb: the reply to a command of a USB process that has ended dropped (A#{} bytes)", bytes.len()));
        return;
    }
    l.outbox = Some((bytes, replied, wants_act, l.served_owner));
    if l.served_owner == Owner::Session {
        crate::session::ring();
    }
}

/// Op 1, and the session's op 11: `owner`'s reply from `offset`, copied by `put`. None while the command is still running, or the reply is another owner's; Some((total length, replied, wants act)) when done. The reply is dropped once a take reaches its end.
pub fn take(owner: Owner, offset: usize, cap: usize, put: impl FnOnce(&[u8])) -> Option<(usize, bool, bool)> {
    let l = link();
    let (bytes, replied, act, _) = l.outbox.as_ref().filter(|o| o.3 == owner)?;
    let (total, replied, act) = (bytes.len(), *replied, *act);
    // The offset and length are the process's: held to the reply, or a bad pair would panic the kernel slicing it.
    let from = offset.min(total);
    let to = (offset + cap).min(total);
    put(&bytes[from..to]);
    if to == total {
        l.outbox = None;
        free(l);
    }
    Some((total, replied, act))
}

/// The large-command region kept for a long command's put or let go (service.rs, ferros_cable::command::held).
pub fn hold_big(held: bool) {
    link().big_held = held;
}

/// Whether a command of `owner`'s is in or waits (op 1 tells "still running" from "nothing submitted" by it).
pub fn busy(owner: Owner) -> bool {
    let l = link();
    l.busy && l.owner == owner || owner == Owner::Usb && l.usb_waiting.is_some()
}

/// The `usb` power switch (process.rs POWERS). On, as a USB process starts: the link readied: the Type-C port's USB switch closed; the USB path put back in the state a cold boot leaves (`pixel8_usb_path_restore`: the rails, the repeater, the PMU isolation, the clocks, remote wake and the PHY suspend, which Android takes down when its USB goes idle and a jump finds so); the eUSB2 PHY brought up again (the host sees a fresh attach); the DMA path to physical addresses open. A command an earlier process left half-done is dropped (`reset`), so this one starts clean. The process then resets and runs the controller itself. Off: nothing to give back; the process is going.
pub fn power(on: bool) -> bool {
    if on {
        // akita bring-up: a square on the glass after each step (checklist::dot), the last one lit is where it stopped.
        crate::checklist::dot(1);
        crate::board::probe(81);
        // The link's state is the kernel lock's (the service loop takes the inbox under it): the reset under it, whether this switch runs with the lock let go (SYS_POWER, `SWITCH_UNLOCKED`) or held.
        crate::process::with_lock_held_or(reset);
        crate::checklist::dot(2);
        crate::board::probe(82);
        crate::service::tcpc_usb_switch(true);
        crate::checklist::dot(3);
        crate::board::probe(83);
        crate::pixel8_usb_path_restore();
        crate::pixel8_eusb_phy_init();
        crate::checklist::dot(4);
        crate::board::probe(84);
        // The controller reset before the path opens (2026-11-15): after a jump Android's DWC3 may still hold a transfer list, and the path's S2MPU stayed denied until now (platform::close_usb_dma_path).
        let reset_ok = crate::platform::usb_controller_reset();
        if crate::platform::jumped() {
            crate::flashlog::line(&alloc::format!("usb: the controller reset before the DMA path opened: {}", if reset_ok { "done" } else { "CSFTRST never cleared" }));
        }
        let _ = crate::platform::open_usb_dma_path();
        crate::checklist::dot(5);
        crate::board::probe(85);
        crate::flashlog::line_once(crate::flashlog::once::USB_LINK, "usb: the link readied for the USB process");
        // The first readying this boot, on the counter, for the development rescue (service.rs `usb_rescue_to_fastboot`).
        let _ = FIRST_ON.compare_exchange(0, crate::platform::cntpct(), Ordering::Relaxed, Ordering::Relaxed);
        crate::board::probe_log(8);
    }
    true
}

/// A command an earlier USB process left half-done (submitted, its reply never taken) dropped.
/// A session's command that is in stays in: it is not that process's.
fn reset() {
    let l = link();
    l.epoch += 1;
    l.usb_waiting = None;
    if l.busy && l.owner == Owner::Usb {
        l.inbox = None;
        l.outbox = None;
        INBOX_FULL.store(false, Ordering::Relaxed);
        free(l);
    }
}

/// When the `usb` switch first readied the link this boot, on the counter (0 before): the development rescue counts from it (service.rs `usb_rescue_to_fastboot`).
pub static FIRST_ON: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// When the USB process last said a transfer is moving (`SYS_PT` op 2), on the counter: the clock policy counts it as activity, (service.rs `clock_policy`). Without it a transfer through the process ran at the rest clocks, the workers' cluster at 402 MHz (2026-10-31).
pub static MOVING_AT: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
