//! The census (docs/DEVICE-PAGE.md; owner, 2026-12-09: "proper system monitor, vault, all the things", "literally tracing out the entire disk and same for ram into the GUI under a view button", and the same evening "keep the system shit in system"): what the Device page of Settings shows, answered by the kernel to the deck's program alone.
//!
//! Five ops (ferros_census `op`), all read only:
//! - the document: who holds each 2 MiB frame of DRAM, the processes and the device's facts, one typed VSF document (ferros_census `doc`), where `diag frames` and `diag arcs` were text for the development bridge;
//! - the RAM image: the kernel reads the memory it may read and writes a picture of it into the caller's buffer, each pixel the mean colour of the bytes under it (ferros_census `rgb`).
//! - the vault's census, the plaintext scan's start and the scan's document (ferros_census `vault`): asked of the vault process on the caller's behalf (`vault_forward`), the kernel adding nothing but the gate.
//! No process is ever mapped RAM by this.
//! A pixel is the mean of as many bytes as the caller asks a pixel to stand for, down to one (the owner, docs/KUAHA-DEVICE.md: the person sees their own device's memory down to the byte), and at one byte a pixel the pixel is the byte itself: what keeps that from a kist is the gate (`allowed`), not the averaging.
//!
//! A child of process.rs, as share.rs is: it reads the tables the kernel lock guards, and adds none of its own.

use super::*;
use ferros_census::doc::{Census, Class};

/// Bytes of RAM the image's pass reads in one hold of the kernel lock: 2^17.
/// The pass reads under the lock (`image` says why), so its holds are what every other core's trap waits behind: at the 16 to 19 GB/s one X3 reads (copybench, 2026-11-11) 128 KiB is about 8 us, and several times that if the reduction and not the memory is the bound, against the 150 us a message's piece copies for (`MESSAGE_PIECE`).
/// Not measured on a device: the pass's flash-log line gives the whole pass's time, and `diag lock` its longest hold.
const HOLD: usize = 1 << 17;
const _: () = assert!(crate::frames::FRAME % HOLD == 0, "a hold never crosses a frame");

/// Whether `p` may ask: the deck's program alone, by its name and never a kist (a kist is never given that name's standing: the test SYS_SESSION makes for the identity service), and holding the Settings capability as SYS_CONSOLE asks of the same program.
/// A kist, and every other program, is answered ERR.
fn allowed(p: &Process) -> bool {
    !p.kist && p.name.as_slice() == b"map" && caller_holds(p) & CALLER_SETTINGS != 0
}

/// The calling thread's process, if it is still the one that asked (`epoch`) and not ending: looked up again after every `unlocked`, as `message_unlocked` does.
fn still(cur: usize, epoch: u64) -> Option<&'static mut Process> {
    proc_of(cur).filter(|q| q.epoch == epoch && !q.dying)
}

/// The syscall: answered in `f.x[0]`, and the dispatcher's value returned (0, or a caller parked on the vault process: `call_endpoint`'s).
pub(super) fn syscall(f: &mut Frame, cur: usize) -> u64 {
    let Some(p) = proc_of(cur) else {
        f.x[0] = ERR;
        return 0;
    };
    if !allowed(p) {
        f.x[0] = ERR;
        return 0;
    }
    let epoch = p.epoch;
    use ferros_census::{ask, op};
    f.x[0] = match f.x[0] {
        op::DOCUMENT => document(cur, epoch, f.x[1], f.x[2]),
        op::IMAGE => image(cur, epoch, f.x[1], f.x[2], f.x[3], f.x[4]),
        op::VAULT => return vault_forward(f, cur, ask::DOCUMENT),
        op::SCAN_START => return vault_forward(f, cur, ask::SCAN_START),
        op::SCAN => return vault_forward(f, cur, ask::SCAN),
        _ => ERR,
    };
    0
}

/// A vault op (docs/DEVICE-PAGE.md "The vault and disk half"): the question forwarded to the vault process as a call from the caller, who waits for the reply as for a forwarded store call (`store_forward`).
/// This is the only place a `VOP_CENSUS` request is made, and it is reached only past `allowed` above: the vault process takes requests from the kernel alone (its endpoint's send right is given to no process), so nothing but the deck's program can ask it these, and no right a person grants a kist leads here.
/// The request carries no domain and so no key: the vault answers from its own bookkeeping and its own reads.
/// x1 the caller's buffer, x2 its room, x3 the offset into the document; a start has no buffer.
fn vault_forward(f: &mut Frame, cur: usize, what: u8) -> u64 {
    // No vault process serving (none started this boot, or it ended): refused, the kernel's own vault has no such answer.
    let Some(Ok(ep)) = vault_route() else {
        f.x[0] = ERR;
        return 0;
    };
    // WHY the min: the room is the caller's, and the vault answers one transfer at most (SYS_REPLY reads no more): a larger buffer takes its first transfer and the caller asks again from the next offset (ferros_census `vault::fetch`).
    let len = if what == ferros_census::ask::SCAN_START { 0 } else { (f.x[2] as usize).min(STORE_MAX) };
    let mut rest = Vec::with_capacity(13);
    rest.push(what);
    rest.extend_from_slice(&f.x[3].to_le_bytes());
    rest.extend_from_slice(&(len as u32).to_le_bytes());
    let Some(msg) = stamp_domains(VOP_CENSUS, &[], &[], &rest) else {
        f.x[0] = ERR;
        return 0;
    };
    if let Some(t) = th(cur) {
        t.called = crate::platform::cntpct();
        t.what = VOP_CENSUS as u64 | (len as u64) << 8;
    }
    call_endpoint(f, cur, ep, msg, f.x[1], len as u64 | STORE_REPLY)
}

/// A block of DRAM outside the pool, by the kernel's own map of it (cachemap.rs): the kernel's window, a fixed region a system program was given, or not ferros's at all.
fn fixed_class(a: usize) -> Class {
    use crate::cachemap as m;
    let within = |r: (usize, usize)| a >= r.0 && a < r.1;
    if within(m::window()) {
        // The window holds one region that is a driver's and not the kernel's (the DMA pool, cold only).
        return if within(m::DMA_POOL) { Class::System } else { Class::Kernel };
    }
    // The capture window and the heaps are parts of one 2 MiB block (cachemap `AOC_CAPTURE`), named by its start.
    let aoc_block = (m::AOC_CAPTURE.0 & !(crate::frames::FRAME - 1), (m::AOC_CAPTURE.0 & !(crate::frames::FRAME - 1)) + crate::frames::FRAME);
    let given = [m::DISPLAY_FB, m::DISPLAY_HEAP, m::DISPLAY_PHASES, m::DISPLAY_SPRITES, m::DISPLAY_CANVAS, m::USB_DMA, m::GPU_MEM, m::AOC_IPC, m::AOC_PLAY_LO, m::AOC_PLAY_HI, aoc_block];
    if given.iter().chain(m::MODEM_WINDOWS.iter()).any(|&r| within(r)) { Class::System } else { Class::Reserved }
}

/// The census as it stands. Under the kernel lock.
fn take() -> Census {
    use crate::frames::{FRAME, Hold};
    let kk = k();
    let procs: Vec<&Process> = kk.procs.iter().flatten().collect();
    let who = |epoch: u64| procs.iter().position(|q| q.epoch == epoch && epoch != 0).map(|i| i as u64);
    // Each frame of the pool: what the pool itself says of it first.
    // A taken frame no table below names is the kernel's own: its heap's growth (kheap.rs), the windows' tables (cachemap `table_take`), the fences' tables (s2mpu.rs), the blank frame, a frame out of the pool for the moment it is zeroed (frames.rs `hold_for_zeroing`). Every taker that takes for a process keeps its frames in a table read here.
    let mut own: Vec<(Class, Option<u64>)> = crate::frames::holds()
        .iter()
        .map(|h| match h {
            Hold::Free => (Class::Free, None),
            Hold::Tables | Hold::Taken => (Class::Kernel, None),
            Hold::Held => (Class::Held, None),
            Hold::Returning => (Class::Returning, None),
        })
        .collect();
    // Every index below is a frame its taker got from the pool, so it is inside `own`: one that is not is a bug in that taker's table, and the panic names it.
    // The arcs, slot by slot of each window (`arc_free` walks them so).
    for (i, p) in procs.iter().enumerate() {
        let mut at = 0;
        while at < p.arc.mapped {
            if let Some(t) = crate::cachemap::slot_table(p.arc.base + at) {
                own[crate::frames::of_table(t)] = (Class::Arc, Some(i as u64));
            }
            at += FRAME;
        }
    }
    // The surfaces: a slot held past its owner's end (draining a GPU job) is nobody's.
    for s in unsafe { &*(&raw const SLOTS) }.iter().filter(|s| s.held) {
        for &fr in &s.frames {
            own[fr as usize] = (Class::Surface, who(s.owner));
        }
    }
    // The GPU blocks, the GPU service's own frames, and those of a service before it still waiting.
    for b in unsafe { &*(&raw const BLOCKS) }.iter().filter(|b| b.held) {
        for &fr in &b.frames[..b.n] {
            own[fr as usize] = (Class::Gpu, who(b.owner));
        }
    }
    for &(epoch, fr) in unsafe { &*(&raw const GPU_OWN) }.iter() {
        own[fr as usize] = (Class::Gpu, who(epoch));
    }
    for &fr in unsafe { &*(&raw const GPU_OWN_DRAIN) }.iter() {
        own[fr as usize] = (Class::Gpu, None);
    }
    // The pucks' squares, and the frames of squares given back that the display's GPU view still names.
    for s in unsafe { &*(&raw const PUCKS) }.iter().filter(|s| s.owner != 0) {
        for &fr in &s.frames[..s.n] {
            own[fr as usize] = (Class::Puck, who(s.owner));
        }
    }
    for &(fr, _) in unsafe { &*(&raw const DV) }.puck_held.iter() {
        own[fr as usize] = (Class::Puck, None);
    }
    // The camera driver's run, and a run kept until the GPU has unmapped it.
    let cam = unsafe { &*(&raw const CAM) };
    for fr in cam.first..cam.first + cam.n {
        own[fr] = (Class::Camera, who(cam.owner));
    }
    let (first, n) = unsafe { &*(&raw const GPU_CAM) }.drain;
    for fr in first..first + n {
        own[fr] = (Class::Camera, None);
    }
    // What processes share: the servers' pools and the mailboxes.
    share::frames_each(|epoch, fr| own[fr] = (Class::Shared, who(epoch)));
    for m in unsafe { &*(&raw const MBOX) }.iter() {
        if let Some(fr) = m.frame {
            own[fr] = (Class::Shared, who(m.writer));
        }
    }
    // Every cell of DRAM in address order: a frame of the pool by its holder, any other block by the kernel's map of it.
    let banks = crate::frames::dram();
    let cells = banks.iter().flat_map(|&(lo, hi)| (lo..hi).step_by(FRAME)).map(|a| match crate::frames::at(a) {
        Some(fr) => own[fr],
        None => (fixed_class(a), None),
    });
    let ticks = crate::platform::cntpct() as u128;
    Census {
        frame: FRAME as u64,
        commit: Some(crate::update::COMMIT).filter(|c| *c != [0; 20]),
        slot: crate::slot::booted(),
        boot: crate::flashlog::boot(),
        uptime_ns: (ticks * 1_000_000_000 / crate::platform::cntfrq() as u128) as u64,
        banks: banks.iter().map(|&(lo, hi)| (lo as u64, hi as u64)).collect(),
        processes: procs.iter().map(|p| ferros_census::doc::Process { name: core::str::from_utf8(&p.name).ok().filter(|n| n.is_ascii()).map(alloc::string::String::from), thing: kist_thing(p) }).collect(),
        runs: Census::runs_of(cells),
    }
}

/// Op 0: the census document into the caller's `room` bytes at `buf`. Answers the document's length; it is written only when it fits whole (never a cut document), so a caller answered more than its room asks again with that much.
/// The tables are read under the lock (`take`); the document is encoded with it let go (a section a run, validated by the schema: allocation and hashing, none of it the lock's business) and written under it again.
fn document(cur: usize, epoch: u64, buf: u64, room: u64) -> u64 {
    let c = take();
    let eagle = crate::rtc::eagle_now().unwrap_or(0);
    let Some(doc) = unlocked(|| ferros_census::doc::build(&c, eagle)) else { return ERR };
    let Some(p) = still(cur, epoch) else { return ERR };
    if doc.len() as u64 <= room {
        p.write(buf, &doc);
    }
    doc.len() as u64
}

/// Op 1: the RAM image. `pixels` pixels into the caller's buffer at `buf` (ferros_census `PIXEL` bytes each), pixel j the mean colour of the 2^`log` bytes of DRAM from byte `first + j * 2^log`, DRAM counted across the banks in address order (frames.rs `dram`: the document's banks). Answers the bytes read, or ERR.
/// The caller names any window at any scale, down to a byte a pixel: the Device page asks for all of DRAM at a few hundred KiB a pixel, and a later zoom asks for less of it, finer.
///
/// WHAT IS READ, and why each read is safe (docs/DEVICE-PAGE.md "What is read"):
/// - Only 2 MiB blocks the kernel's own map holds, at their own address, as one valid block of Normal write-back memory (cachemap `own_normal`), looked at under the kernel lock and read under that same hold. Such an entry is only ever written for DRAM ferros owns: the pool's frames (frames.rs, each range there with memblock's proof that nothing else owns it), the kernel's window, and the Normal blocks the display, the USB driver and the GPU driver were given at boot (cachemap `enable`). A read thru it is an ordinary cached load: it cannot fault and has no effect on a device.
/// - The entry cannot change under the read: every write of a block's own entry after boot is `frame_service`'s, made under the kernel lock, which this pass holds from the look to the last load of the hold.
/// - Not read, and drawn by their class: Device memory (the modem's and the AoC's shared memory, every GiB that is one Device block: the secure world's, firmware's, carve-outs), non-cacheable memory (DMA buffers, the display's phases, the GPU's own memory, a frame the GPU service holds), and blocks cut into pages (the kernel's DMA pages). For those the share-read byte of each pixel says so.
/// - The loads leave only clean lines in the caches, as a prefetcher's would, and the kernel writes nothing: a frame a device writes by DMA or the GPU writes thru its own cache (docs/GPU.md "GPU-cached buffers", cachemap `cam_view_map`) is not changed by this, since only a dirty line can overwrite a device's bytes, and its readers already invalidate before they read. This pass itself may read such a frame's stale lines: its picture of that frame can lag, which is all.
/// - Memory moves while it is read: the picture is of about the pass's time, never an instant. Words are read volatile, since other cores write them meanwhile.
///
/// The lock is let go between holds (`HOLD` bytes each), so the other cores' traps wait behind one hold at most; the caller's process is looked up again after each, and the pixels of a hold are written into its buffer under the same hold that made them.
fn image(cur: usize, epoch: u64, buf: u64, pixels: u64, first: u64, log: u64) -> u64 {
    let banks = crate::frames::dram();
    let total: u64 = banks.iter().map(|&(lo, hi)| (hi - lo) as u64).sum();
    // WHY: the window and the scale are the caller's words. PROOF: a shift by 64 or more overflows a u64; the window's end is taken with checked arithmetic because both of its factors are the caller's; a window past DRAM's end would walk past the banks (`address` panics); a start that is not a whole number of steps would let a step straddle two blocks with different maps; no pixels is no image.
    if log >= 64 {
        return ERR;
    }
    let bpp = 1u64 << log;
    // A step: the bytes summed between two looks at where a pixel ends, a pixel's own bytes or a hold's, whichever is fewer. Both are powers of two, so a step divides a pixel and a hold, and a hold divides a frame.
    let step = bpp.min(HOLD as u64);
    let Some(end) = pixels.checked_mul(bpp).and_then(|n| n.checked_add(first)) else { return ERR };
    if end > total || first % step != 0 || pixels == 0 {
        return ERR;
    }
    // A hold's pixels: at most a hold's bytes at a byte a pixel.
    let Some(mut out) = crate::kheap::vec_for("the RAM image's pixels", ((HOLD as u64 / step).min(pixels) as usize) * ferros_census::PIXEL) else { return ERR };
    let t0 = crate::platform::cntpct();
    let (mut at, mut done) = (first, 0u64);
    let (mut sum, mut seen) = (ferros_census::rgb::Sum::default(), 0u64);
    let (mut read, mut holds) = (0u64, 0u64);
    while at < end {
        // This hold: up to the next multiple of `HOLD`, so it lies in one 2 MiB block (a bank starts on a frame and a frame is a whole number of holds), and never past the window.
        let stop = end.min((at | (HOLD as u64 - 1)) + 1);
        let pa = address(banks, at);
        let readable = crate::cachemap::own_normal(pa & !(crate::frames::FRAME - 1));
        let mut a = pa;
        while at < stop {
            if readable {
                // SAFETY: `a..a + step` lies in the block `own_normal` just found mapped Normal at its own address, under the kernel lock held since (above: "What is read"); aligned to a step, so to 8 bytes when a step is 8 or more.
                unsafe { add(&mut sum, a, step as usize) };
            }
            seen += step;
            a += step as usize;
            at += step;
            if seen == bpp {
                let c = sum.pixel();
                // The share of the pixel read, in 255ths: all of it, none of it, or the part of a pixel that lies across blocks mapped differently.
                // No overflow: a pixel's bytes are at most the window's, so at most DRAM's (checked above), which is under 2^48 on any board the kernel's 48-bit map reaches; times 255 is under 2^56.
                out.extend_from_slice(&[c[0], c[1], c[2], (sum.bytes * ferros_census::READ_ALL as u64 / bpp) as u8]);
                read += sum.bytes;
                (sum, seen) = (ferros_census::rgb::Sum::default(), 0);
            }
        }
        holds += 1;
        if !out.is_empty() {
            let Some(p) = still(cur, epoch) else { return ERR };
            p.write(buf + done * ferros_census::PIXEL as u64, &out);
            done += (out.len() / ferros_census::PIXEL) as u64;
            out.clear();
        }
        // The other cores in (the lock is a ticket lock: a core waiting is served before this one takes it again).
        unlocked(|| ());
        if still(cur, epoch).is_none() {
            return ERR;
        }
    }
    let us = (crate::platform::cntpct() - t0) as u128 * 1_000_000 / crate::platform::cntfrq() as u128;
    // One line a pass, the measure of it (docs/DEVICE-PAGE.md "Measured"): how much was read, how much was left unread, and how long it took on this one core.
    crate::flashlog::line(&alloc::format!("census: the RAM image: A#{read} bytes read, A#{} not read, A#{pixels} pixels of G#{bpp:X} bytes, A#{holds} holds, A#{us} us", end - first - read));
    read
}

/// The address of byte `at` of DRAM counted across the banks. `at` is below their total (the caller checked the window's end against it), so a bank always holds it.
fn address(banks: &[(usize, usize)], at: u64) -> usize {
    let mut k = at as usize;
    for &(lo, hi) in banks {
        if k < hi - lo {
            return lo + k;
        }
        k -= hi - lo;
    }
    panic!("census: byte G#{at:X} is past DRAM");
}

/// `n` bytes at `a` into `sum`: a word at a time when a step is words (`n` a multiple of 8 and `a` aligned to it), else a byte at a time (a pixel finer than a word: the zoom to come).
///
/// # Safety
/// `a..a + n` is memory the kernel may read (the caller's proof).
unsafe fn add(sum: &mut ferros_census::rgb::Sum, a: usize, n: usize) {
    if n % 8 == 0 {
        sum.words((0..n / 8).map(|k| unsafe { core::ptr::read_volatile((a + 8 * k) as *const u64) }));
    } else {
        for k in 0..n {
            sum.byte(unsafe { core::ptr::read_volatile((a + k) as *const u8) });
        }
    }
}
