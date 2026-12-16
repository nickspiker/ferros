//! A block device over a file of the browser's origin private file system: one of the vault's two copies (keep.rs), block p of the device at byte p * 4096 of the file.
//! The file is the page's origin's own, on the reader's disk, reached thru no picker and no prompt; the browser counts it against the origin's quota and may clear it with the rest of the site's data.
//! Only a worker has the synchronous handle (`createSyncAccessHandle`), which is why the vault lives in the worker (work.rs). The handle locks its file: a second tab asking for it is refused, and says so.
//! The calls go by name (js_sys::Reflect), since web-sys keeps these interfaces behind its unstable flag.
//!
//! What a browser gives and a device's flash does not: a read after a write is answered from the operating system's cache, so the engine's read-back checks less here, and `flush` is the browser's best effort.

use manifestus::block::{Block, BLOCK};
use manifestus::{BlockDev, Error, Result};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

/// `object.name(args)`, the JavaScript way.
fn call(object: &JsValue, name: &str, args: &[&JsValue]) -> core::result::Result<JsValue, JsValue> {
    let f: js_sys::Function = js_sys::Reflect::get(object, &name.into())?.dyn_into()?;
    f.apply(object, &args.iter().copied().collect::<js_sys::Array>())
}

/// A promise's value.
async fn wait(promise: JsValue) -> core::result::Result<JsValue, JsValue> {
    wasm_bindgen_futures::JsFuture::from(promise.dyn_into::<js_sys::Promise>()?).await
}

/// What went wrong, in the browser's own words.
pub fn words(e: &JsValue) -> String {
    e.dyn_ref::<js_sys::Error>().map(|e| format!("{}: {}", e.name(), e.message())).unwrap_or_else(|| format!("{e:?}"))
}

/// The origin's private directory. An error where the browser gives the page none (a private window in some, an old browser).
pub async fn directory() -> core::result::Result<JsValue, JsValue> {
    let navigator = js_sys::Reflect::get(&js_sys::global(), &"navigator".into())?;
    let storage = js_sys::Reflect::get(&navigator, &"storage".into())?;
    wait(call(&storage, "getDirectory", &[])?).await
}

/// Whether `dir` holds a file called `name`: asked without making it.
pub async fn exists(dir: &JsValue, name: &str) -> bool {
    match call(dir, "getFileHandle", &[&name.into()]) {
        Ok(p) => wait(p).await.is_ok(),
        Err(_) => false,
    }
}

pub struct Opfs {
    /// The file's FileSystemSyncAccessHandle.
    handle: JsValue,
    blocks: u64,
    /// One block of the browser's memory, which every single read and write passes thru: the handle takes a JavaScript buffer, not the WebAssembly's.
    one: js_sys::Uint8Array,
}

// SAFETY: manifestus's `BlockDev` asks for `Send` so its host profile can write the two copies from two threads. This build has no threads: wasm32 without atomics runs each instance on the one thread that made it, and the engine's threaded writes are its `std` feature, which is off here. The handle is made in the worker and never leaves it, so nothing is ever sent.
unsafe impl Send for Opfs {}

impl Opfs {
    /// The file `name` in `dir`, made when it is not there, at least `least` blocks long (zeros past its old end, as a new file reads).
    pub async fn open(dir: &JsValue, name: &str, least: u64) -> core::result::Result<Opfs, JsValue> {
        let options = js_sys::Object::new();
        js_sys::Reflect::set(&options, &"create".into(), &true.into())?;
        let file = wait(call(dir, "getFileHandle", &[&name.into(), &options])?).await?;
        let handle = wait(call(&file, "createSyncAccessHandle", &[])?).await?;
        let size = call(&handle, "getSize", &[])?.as_f64().ok_or("the file gave no size")? as u64;
        let mut dev = Opfs { handle, blocks: size / BLOCK as u64, one: js_sys::Uint8Array::new_with_length(BLOCK as u32) };
        if dev.blocks < least {
            dev.grow(least).map_err(|e| JsValue::from(format!("{e}")))?;
        }
        Ok(dev)
    }

    /// The `{ at }` the handle's read and write take: the byte a block starts at.
    fn at(lba: u64) -> js_sys::Object {
        let o = js_sys::Object::new();
        // A set on a new plain object does not fail.
        let _ = js_sys::Reflect::set(&o, &"at".into(), &((lba * BLOCK as u64) as f64).into());
        o
    }

    /// `buf` read from block `lba` on: every byte of it, or the block is past what the file holds.
    fn read_into(&self, lba: u64, buf: &js_sys::Uint8Array) -> Result<()> {
        let n = call(&self.handle, "read", &[buf, &Self::at(lba)]).ok().and_then(|n| n.as_f64());
        if n == Some(buf.length() as f64) { Ok(()) } else { Err(Error::Bounds(lba)) }
    }

    /// `buf` written from block `lba` on: every byte of it, or the write is not on the device (the quota, most likely) and the engine is told its check failed there.
    fn write_from(&self, lba: u64, buf: &js_sys::Uint8Array) -> Result<()> {
        let n = call(&self.handle, "write", &[buf, &Self::at(lba)]).ok().and_then(|n| n.as_f64());
        if n == Some(buf.length() as f64) { Ok(()) } else { Err(Error::Verify(lba)) }
    }
}

/// The handle closed with the device, which gives the file's lock back: the file can then be removed (work.rs, the wipe) or opened by another tab.
impl Drop for Opfs {
    fn drop(&mut self) {
        let _ = call(&self.handle, "close", &[]);
    }
}

/// The file `name` removed from `dir`. One that is not there is already gone.
pub async fn remove(dir: &JsValue, name: &str) -> core::result::Result<(), JsValue> {
    if exists(dir, name).await {
        wait(call(dir, "removeEntry", &[&name.into()])?).await?;
    }
    Ok(())
}

impl BlockDev for Opfs {
    fn block_count(&self) -> u64 {
        self.blocks
    }

    fn read(&mut self, lba: u64, buf: &mut Block) -> Result<()> {
        self.read_into(lba, &self.one)?;
        self.one.copy_to(buf);
        Ok(())
    }

    fn write(&mut self, lba: u64, buf: &Block) -> Result<()> {
        self.one.copy_from(buf);
        self.write_from(lba, &self.one)
    }

    /// A run as one write, as the engine asks of a device that can.
    fn write_run(&mut self, lba: u64, blocks: &[&Block]) -> Result<()> {
        let run = js_sys::Uint8Array::new_with_length((blocks.len() * BLOCK) as u32);
        for (i, b) in blocks.iter().enumerate() {
            run.set(&js_sys::Uint8Array::from(&b[..]), (i * BLOCK) as u32);
        }
        self.write_from(lba, &run)
    }

    /// A run as one read.
    fn read_run(&mut self, lba: u64, out: &mut [Block]) -> Result<()> {
        let run = js_sys::Uint8Array::new_with_length((out.len() * BLOCK) as u32);
        self.read_into(lba, &run)?;
        for (i, b) in out.iter_mut().enumerate() {
            run.subarray((i * BLOCK) as u32, ((i + 1) * BLOCK) as u32).copy_to(b);
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<()> {
        call(&self.handle, "flush", &[]).map(|_| ()).map_err(|e| Error::Corrupt(format!("the file did not flush: {}", words(&e))))
    }

    /// The file made longer, the new blocks zeros (a file's new length reads as zeros). The browser refuses past the origin's quota, which is the device being full.
    fn grow(&mut self, new_blocks: u64) -> Result<()> {
        call(&self.handle, "truncate", &[&((new_blocks * BLOCK as u64) as f64).into()]).map_err(|e| Error::Corrupt(format!("the file did not grow to {new_blocks} blocks: {}", words(&e))))?;
        self.blocks = new_blocks;
        Ok(())
    }
}
