//! Rights given while Lumis runs (ferros docs/KISTS.md "Asking at use"; the owner, 2026-12-22: "the permission ask could happen when needed rather than at start and not restart the kist or puck"): Lumis asks for a right at the person's tap on what needs it (CAMERA IS OFF FOR LUMIS, the mount's row; `sys::ask`), and the system puts the question on Lumis's card. A yes fills the empty slot under the running Lumis; the kernel rings Lumis's rights' bell at every end of a question, yes or not, and a thread here hands each ring on: to the UI, which lists the cameras when the camera slot was filled (`Lumis::rights_rang`), and to whatever waits for an answer (the mount thread, `wait_past`).
//! A kernel from before has no bell: then nothing is handed on, and a yes relaunches Lumis as before.

use crate::sys;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

/// The word the kernel rings (`sys::BELL_RIGHTS`).
static WORD: AtomicU64 = AtomicU64::new(0);
/// The rings handed on since Lumis started, and the bell of their change.
static RINGS: Mutex<u64> = Mutex::new(0);
static RUNG: Condvar = Condvar::new();
/// Whether the kernel took the word: a yes is handed to the running Lumis only then.
static LISTENING: AtomicBool = AtomicBool::new(false);
/// The UI's wake (fluor's event proxy, `set_ui`): a ring wakes its tick, behind or in front.
static UI: OnceLock<Arc<dyn fluor::host::WakeSender<()>>> = OnceLock::new();

/// The word registered for the rights' bell and a thread that hands each ring on; said either way.
pub fn start() {
    if !sys::bell(sys::BELL_RIGHTS, &WORD) {
        println!("lumis: no rights' bell (a kernel from before 2026-12-22): a right said yes to at a tap relaunches Lumis");
        return;
    }
    LISTENING.store(true, Ordering::Release);
    std::thread::Builder::new()
        .name("lumis-rights".into())
        .spawn(|| loop {
            let seen = WORD.load(Ordering::Acquire);
            sys::wait_world(&WORD, seen);
            if WORD.load(Ordering::Acquire) == seen {
                continue;
            }
            println!("lumis: the rights' bell rang: the camera {}, your things {}, Bluetooth {}, the network {}", given(crate::CAMERA), given(crate::hold::ITEMS), given(crate::mount::BT), given(crate::net::UDP));
            *RINGS.lock().unwrap() += 1;
            RUNG.notify_all();
            if let Some(ui) = UI.get() {
                let _ = ui.send(());
            }
        })
        .expect("the rights thread");
}

fn given(slot: u64) -> &'static str {
    if sys::held(slot) {
        "given"
    } else {
        "not given"
    }
}

/// Whether a yes comes to the running Lumis (the bell is registered).
pub fn listening() -> bool {
    LISTENING.load(Ordering::Acquire)
}

/// The rings handed on so far: read before an ask, then `wait_past` it for the answer.
pub fn rings() -> u64 {
    *RINGS.lock().unwrap()
}

/// Wait for a ring past `since`: the end of a question asked after `since` was read, whatever the answer (the kernel rings at every end: a yes, a no, never put, the card taken down).
pub fn wait_past(since: u64) {
    let mut r = RINGS.lock().unwrap();
    while *r == since {
        r = RUNG.wait(r).unwrap();
    }
}

/// The UI's wake, from fluor's host (`FluorApp::set_event_proxy`).
pub fn set_ui(ui: Arc<dyn fluor::host::WakeSender<()>>) {
    let _ = UI.set(ui);
}
