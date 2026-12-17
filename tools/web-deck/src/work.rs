//! The demo's second thread: this crate again, started by web/alumina/worker.js in a worker of the page's, so work longer than a frame never holds the glass.
//! On the device the attest mark is drawn on a thread of its own (payloads/ahau `start_fresh_mark`); a page has one thread and its workers, and a worker shares no memory with it, so each job comes as a message and its result goes back as one.
//!
//! Messages are arrays, a number first that says which job:
//! - 0, the mark's fine pass. To the worker: [0, generation, radius, bound (0 or 1), salt (32 bytes), handle]. Back: [0, generation, the mark's pixels as bytes].
//!   The worker keeps its own mark between jobs (tapuwae's maps of the set are the handle's to reuse), a new one when the radius or the kind changes.
//! - 1, what the device keeps. To the worker: [1]. Back: [1, state, words, span]: the last boot's length in microseconds as the device kept it (keep.rs `span`), 0 when it kept none; and the state, 0 this page can keep nothing (the words say why: no storage given), 1 nothing is kept yet, 2 the device is bound, 3 the device is open in another tab.
//!   Asked before the first frame, and asked without making anything: a reader who presents no handle has nothing written to their disk.
//!   The device is one device: the first tab to ask holds its name (`DEVICE`, a lock of the browser's, held for the worker's life and let go by the browser when the tab closes), and every other tab is told 3 and shows nothing.
//! - 2, a device seed presented. To the worker: [2, seed (32 bytes), names (an array of byte strings)]. Back: [2, result, words, values]: 0 the vault failed (the words say how), 1 the device is now bound to the seed, 2 the seed opened it, 3 denied.
//!   The values are what the device keeps under each name asked, in the names' order, null where it keeps none: what the deck comes up from, in the one round trip.
//!   The vault's two files are made here, at the first handle presented, when they are not there.
//! - 3, the device wiped. To the worker: [3]. Back: [3, done (0 or 1), words]. The vault is closed and its two files removed from the reader's disk: everything the page kept is gone, and the next load finds a device no one has used.
//!   A device's own wipe destroys its keys and leaves the sealed blocks (they are sand without the keys); here the files are the reader's disk space and theirs to have back.
//! - 4, a value to keep. To the worker: [4, name (bytes), document (bytes)]. Nothing back when it is kept (written thru to both copies before the next job is taken); [4, 0, words] when it is not.
//!
//! - 5, a boot's length to keep for the next boot's ring. To the worker: [5, microseconds]. Nothing back: a device with no vault open, or bound to no one, keeps none.
//!
//! The vault is here because only a worker has a file's synchronous handle (opfs.rs), which the engine's block device needs; on the device it is a process of its own (payloads/vault) for the kernel's reasons.

use crate::attest::Mark;
use crate::keep::{Keep, Unlocked, FIRST_BLOCKS};
use crate::opfs::{self, Opfs};
use std::cell::RefCell;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

/// The mark's fine pass.
pub const JOB_MARK: u32 = 0;
/// What the device keeps.
pub const JOB_PROBE: u32 = 1;
/// A device seed presented.
pub const JOB_UNLOCK: u32 = 2;
/// The device wiped.
pub const JOB_WIPE: u32 = 3;
/// A value to keep.
pub const JOB_PUT: u32 = 4;

/// A boot's length to keep.
pub const JOB_BOOT: u32 = 5;

/// The demo device's one name in this browser: the lock a tab holds while it is the device.
const DEVICE: &str = "ferros.org demo device";

/// The vault's two copies in the origin's private directory, the first and the second (keep.rs, opfs.rs).
const COPIES: [&str; 2] = ["vault.0", "vault.1"];

/// The store's nonces from the browser's generator (`crypto.getRandomValues`): the one source of randomness a page has, where a device mixes several.
struct Random;

impl ferros_store::Nonces for Random {
    fn nonce(&mut self) -> [u8; 24] {
        let buf = js_sys::Uint8Array::new_with_length(24);
        let crypto = js_sys::Reflect::get(&js_sys::global(), &"crypto".into()).expect("a worker has crypto");
        let fill: js_sys::Function = js_sys::Reflect::get(&crypto, &"getRandomValues".into()).expect("crypto fills").unchecked_into();
        // A nonce that is not random must never seal anything: no generator stops the vault here.
        fill.call1(&crypto, &buf).expect("the browser's generator filled the nonce");
        let mut n = [0u8; 24];
        buf.copy_to(&mut n);
        n
    }
}

/// Eagle time in oscillations from the browser's clock: the one boundary where its POSIX time is read in the worker, as web.rs `env` is the page's.
fn eagle() -> i64 {
    ((ferros_tide::eagle_from_unix(0) + js_sys::Date::now() * (1. / 1000.)) * vsf::OSCILLATIONS_PER_SECOND as f64) as i64
}

type Vault = Keep<Opfs, Opfs, Random>;

/// The vault on its two files, which are made when they are not there.
async fn open_vault(dir: &JsValue) -> Result<Vault, String> {
    let a = Opfs::open(dir, COPIES[0], FIRST_BLOCKS).await.map_err(|e| opfs::words(&e))?;
    let b = Opfs::open(dir, COPIES[1], FIRST_BLOCKS).await.map_err(|e| opfs::words(&e))?;
    Keep::open(a, b, Random, eagle)
}

/// Whether this worker is the device: it holds the browser's lock named `DEVICE` from here until it ends, or another tab's worker does.
/// Asked with `ifAvailable`, so the answer comes at once either way; the lock is held by a promise that never settles.
/// A browser with no locks gives every tab the device: a bound device's files still open in one tab only (opfs.rs: a file's synchronous handle is exclusive).
async fn alone() -> bool {
    let nav = js_sys::Reflect::get(&js_sys::global(), &"navigator".into()).unwrap_or(JsValue::UNDEFINED);
    let locks = js_sys::Reflect::get(&nav, &"locks".into()).unwrap_or(JsValue::UNDEFINED);
    let Ok(request) = js_sys::Reflect::get(&locks, &"request".into()).and_then(|f| f.dyn_into::<js_sys::Function>()) else { return true };
    let mut said = None;
    let got = js_sys::Promise::new(&mut |resolve, _| said = Some(resolve));
    let say = said.expect("a promise hands its resolver over at once");
    let held = Closure::once_into_js(move |lock: JsValue| -> JsValue {
        let _ = say.call1(&JsValue::NULL, &JsValue::from(!lock.is_null()));
        if lock.is_null() {
            JsValue::UNDEFINED
        } else {
            js_sys::Promise::new(&mut |_, _| {}).into()
        }
    });
    let options = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&options, &"ifAvailable".into(), &JsValue::TRUE);
    if request.call3(&locks, &DEVICE.into(), &options, &held).is_err() {
        return true;
    }
    wasm_bindgen_futures::JsFuture::from(got).await.ok().and_then(|v| v.as_bool()).unwrap_or(true)
}

/// Job 1: what is kept, found without making a file; and the last boot's length, microseconds, 0 when none is kept.
async fn probe() -> (u32, String, u64) {
    if !alone().await {
        return (3, String::new(), 0);
    }
    let dir = match opfs::directory().await {
        Ok(d) => d,
        Err(e) => return (0, opfs::words(&e), 0),
    };
    if !opfs::exists(&dir, COPIES[0]).await && !opfs::exists(&dir, COPIES[1]).await {
        return (1, String::new(), 0);
    }
    match open_vault(&dir).await {
        Ok(mut v) => {
            let (bound, span) = (v.bound(), v.span().unwrap_or(0));
            VAULT.with(|k| *k.borrow_mut() = Some(v));
            (if bound { 2 } else { 1 }, String::new(), span)
        }
        Err(e) => (0, e, 0),
    }
}

/// Job 2: a device seed presented to the vault, which is opened (and its files made) when the probe found none; and what it keeps under each of `names` when the seed is its own.
async fn unlock(seed: [u8; 32], names: Vec<Vec<u8>>) -> (u32, String, js_sys::Array) {
    let values = js_sys::Array::new();
    let held = VAULT.with(|k| k.borrow_mut().take());
    let mut vault = match held {
        Some(v) => v,
        None => {
            let dir = match opfs::directory().await {
                Ok(d) => d,
                Err(e) => return (0, opfs::words(&e), values),
            };
            match open_vault(&dir).await {
                Ok(v) => v,
                Err(e) => return (0, e, values),
            }
        }
    };
    let did = vault.unlock(&seed);
    if did == Ok(Unlocked::Opened) {
        for name in &names {
            values.push(&vault.get(name).map_or(JsValue::NULL, |v| js_sys::Uint8Array::from(&v[..]).into()));
        }
    }
    VAULT.with(|k| *k.borrow_mut() = Some(vault));
    match did {
        Ok(Unlocked::Bound) => (1, String::new(), values),
        Ok(Unlocked::Opened) => (2, String::new(), values),
        Ok(Unlocked::Denied) => (3, String::new(), values),
        Err(e) => (0, e, values),
    }
}

/// Job 3: the vault closed and both its files removed.
async fn wipe() -> Result<(), String> {
    // Dropped, the vault's two devices close their handles, which hold the files' locks.
    drop(VAULT.with(|k| k.borrow_mut().take()));
    let dir = opfs::directory().await.map_err(|e| opfs::words(&e))?;
    for name in COPIES {
        opfs::remove(&dir, name).await.map_err(|e| opfs::words(&e))?;
    }
    Ok(())
}

/// An answer to the page.
fn answer(job: u32, a: &JsValue, b: &JsValue) {
    let back = js_sys::Array::of3(&JsValue::from(job), a, b);
    js_sys::global().unchecked_into::<web_sys::DedicatedWorkerGlobalScope>().post_message(&back).expect("the page takes the worker's answer");
}

thread_local! {
    /// The worker's mark: its radius, whether it is a bound device's, and the mark.
    static MARK: RefCell<Option<(usize, bool, Mark)>> = const { RefCell::new(None) };
    /// The vault, once it is open. Taken out while a job works on it across an await, and put back.
    static VAULT: RefCell<Option<Vault>> = const { RefCell::new(None) };
}

/// A job from the page (worker.js hands each message here).
#[wasm_bindgen]
pub fn work(msg: JsValue) {
    let msg: js_sys::Array = msg.unchecked_into();
    // The page is this crate too: a message of another shape is a bug here, and stops loud.
    let num = |i: u32| msg.get(i).as_f64().expect("a job's numbers are numbers");
    match num(0) as u32 {
        JOB_MARK => {
            let (generation, r, bound) = (msg.get(1), num(2) as usize, num(3) != 0.);
            let mut salt = [0u8; 32];
            js_sys::Uint8Array::new(&msg.get(4)).copy_to(&mut salt);
            let handle = msg.get(5).as_string().expect("a handle is text");
            let px = MARK.with(|m| {
                let mut m = m.borrow_mut();
                if !m.as_ref().is_some_and(|k| k.0 == r && k.1 == bound) {
                    let mut mark = Mark::new(r);
                    // The outline and the maps first, as the device's first pass makes them.
                    mark.quick(&salt, &handle, bound);
                    *m = Some((r, bound, mark));
                }
                let mark = &mut m.as_mut().expect("just made").2;
                mark.fine(&salt, &handle, bound);
                js_sys::Uint8Array::from(bytemuck::cast_slice::<u64, u8>(mark.pixels()))
            });
            answer(JOB_MARK, &generation, &px);
        }
        JOB_PROBE => wasm_bindgen_futures::spawn_local(async {
            let (state, words, span) = probe().await;
            let back = js_sys::Array::of4(&JsValue::from(JOB_PROBE), &state.into(), &words.into(), &(span as f64).into());
            js_sys::global().unchecked_into::<web_sys::DedicatedWorkerGlobalScope>().post_message(&back).expect("the page takes the worker's answer");
        }),
        JOB_BOOT => {
            // Not kept is not said: the next boot draws its ring whole at its end, as a first boot does.
            let _ = VAULT.with(|k| k.borrow_mut().as_mut().map(|v| v.put_span(num(1) as u64)));
        }
        JOB_UNLOCK => {
            let mut seed = [0u8; 32];
            js_sys::Uint8Array::new(&msg.get(1)).copy_to(&mut seed);
            let names: Vec<Vec<u8>> = js_sys::Array::from(&msg.get(2)).iter().map(|n| js_sys::Uint8Array::new(&n).to_vec()).collect();
            wasm_bindgen_futures::spawn_local(async move {
                let (result, words, values) = unlock(seed, names).await;
                let back = js_sys::Array::of4(&JsValue::from(JOB_UNLOCK), &result.into(), &words.into(), &values);
                js_sys::global().unchecked_into::<web_sys::DedicatedWorkerGlobalScope>().post_message(&back).expect("the page takes the worker's answer");
            });
        }
        JOB_PUT => {
            let (name, doc) = (js_sys::Uint8Array::new(&msg.get(1)).to_vec(), js_sys::Uint8Array::new(&msg.get(2)).to_vec());
            let did = VAULT.with(|k| k.borrow_mut().as_mut().map_or(Err("the vault is not open".into()), |v| v.put(&name, &doc)));
            if let Err(e) = did {
                answer(JOB_PUT, &0u32.into(), &e.into());
            }
        }
        JOB_WIPE => wasm_bindgen_futures::spawn_local(async {
            let done = wipe().await;
            answer(JOB_WIPE, &(done.is_ok() as u32).into(), &done.err().unwrap_or_default().into());
        }),
        job => panic!("no job {job}"),
    }
}
