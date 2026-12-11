//! The queue's protocol and its command-stream words, on the host.

use ferros_gpuq::*;
use std::sync::atomic::{AtomicU64, Ordering};

fn words(n: usize) -> Vec<AtomicU64> {
    (0..n).map(|_| AtomicU64::new(0)).collect()
}

/// The GPU service's run words before the queue (payloads/gpu `Compute::prepare_grid`, as the device ran them from 2026-11-04 to 2026-11-20, with the end flush cleaning and invalidating since 2026-11-21), for the same dispatch: `job_words` without stamps must be them exactly.
fn old_words(spd: u64, tsd: u64, fau: u64, nu: u32, groups: (u32, u32), max_threads: u32, done: u64) -> Vec<u64> {
    let (axis, inc) = if groups.1 > 1 { (1u64, 1u64) } else if 16 * groups.0 >= max_threads { (0, (max_threads / 16) as u64) } else { (2, 1) };
    vec![
        0x2200_0000_0000_0001u64,
        0x1C00_0000_0000_0003,
        0x1C00_0001_0000_0000,
        mv48(0, 0),
        mv32(8, fau as u32),
        mv32(9, (fau >> 32) as u32 | nu << 24),
        mv48(16, spd),
        mv48(24, tsd),
        mv32(32, 0),
        mv32(33, 0x8000_000F),
        mv32(34, 0),
        mv32(35, 0),
        mv32(36, 0),
        mv32(37, groups.0),
        mv32(38, groups.1),
        mv32(39, 1),
        0x04 << 56 | axis << 14 | inc,
        0x0300_0000_0008_0000,
        mv32(74, 0),
        0x2400_4A00_0000_0233,
        0x0300_0000_0001_0000,
        mv48(70, done),
        mv32(72, 1),
        0x2600_4648_0000_0000,
    ]
}

#[test]
fn words_without_stamps_are_the_old_ones() {
    for (groups, mt) in [((1u32, 1u32), 1024u32), ((1024, 1), 1024), ((84, 2992), 1024), ((24576, 1), 768), ((3, 1), 1024)] {
        let d = Dispatch { spd: 0x3100_0000, tsd: 0x3100_0040, srt: 0, fau: 0x3100_0080, uniforms: 7, groups, max_threads: mt, stamps: None, sync: 0x3200_0200, value: 1, wg_log2: 4, merge: true };
        let mut out = [0u64; JOB_WORDS_MOST];
        let n = job_words(&d, &mut out);
        assert_eq!(&out[..n], &old_words(d.spd, d.tsd, d.fau, 7, groups, mt, d.sync)[..], "{groups:?}");
    }
}

/// A field of a command-stream word, as genxml lays it out (start bit, size).
fn field(w: u64, start: u32, size: u32) -> u64 {
    (w >> start) & ((1u64 << size) - 1)
}

#[test]
fn stamps_are_store_state_timestamps() {
    let d = Dispatch { spd: 0x3100_0400, tsd: 0x3100_0040, srt: 0, fau: 0x8000_1040, uniforms: 3, groups: (256, 1), max_threads: 1024, stamps: Some(0x8000_1240), sync: 0x3200_0240, value: 0x1234_5678, wg_log2: 4, merge: true };
    let mut out = [0u64; JOB_WORDS_MOST];
    let n = job_words(&d, &mut out);
    let w = &out[..n];
    assert!(n <= JOB_WORDS_MOST);
    // genxml v11 "CS STORE_STATE": Offset 0+16 (int), Wait Mask 16+16, State 32+8 (0 Timestamp), Address 40+8, Signal slot 48+4, Defer Mode 52+1, Opcode 56+8 (40).
    let stores: Vec<(usize, u64)> = w.iter().copied().enumerate().filter(|(_, x)| field(*x, 56, 8) == 40).collect();
    assert_eq!(stores.len(), 2);
    for (k, (_, s)) in stores.iter().enumerate() {
        assert_eq!(field(*s, 0, 16), [8, 16][k]);
        assert_eq!(field(*s, 16, 16), 0, "synchronous: no wait mask");
        assert_eq!(field(*s, 32, 8), 0, "the timestamp");
        assert_eq!(field(*s, 40, 8), STAMP_REG);
        assert_eq!(field(*s, 48, 5), 0, "no signal slot, immediate");
    }
    // The pair holds the result line, set before the first store (MOVE48: Immediate 0+48, Destination 48+8, Opcode 1).
    let mv = w.iter().position(|&x| field(x, 56, 8) == 1 && field(x, 48, 8) == STAMP_REG).unwrap();
    assert_eq!(field(w[mv], 0, 48), 0x8000_1240);
    let run = w.iter().position(|&x| field(x, 56, 8) == 4).unwrap();
    let wait3 = w.iter().position(|&x| x == 0x0300_0000_0008_0000).unwrap();
    assert!(mv < stores[0].0 && stores[0].0 < run && run < wait3 && wait3 < stores[1].0, "start stamp before the run, end stamp after its wait");
    // The one flush: FLUSH_CACHE2 (opcode 36) with L2 and LSC mode 3 (clean and invalidate), the others 2 (invalidate), after the end stamp, its WAIT before the sync word is set.
    let fl: Vec<usize> = w.iter().enumerate().filter(|(_, x)| field(**x, 56, 8) == 36).map(|(i, _)| i).collect();
    assert_eq!(fl.len(), 1);
    let f = w[fl[0]];
    assert!(fl[0] > stores[1].0 && f == END_FLUSH && field(f, 0, 4) == 3 && field(f, 4, 4) == 3 && field(f, 8, 4) == 2);
    assert_eq!(w[fl[0] + 1], 0x0300_0000_0001_0000);
    // The end: the sync word set to the value (SYNC_SET32 last, its value in r72).
    assert_eq!(*w.last().unwrap(), 0x2600_4648_0000_0000);
    assert!(w.contains(&mv32(72, 0x1234_5678)));
    assert!(w.contains(&mv48(70, 0x3200_0240)));
    assert!(REGS_USED <= 96);
}

#[test]
fn ring_round_trip() {
    let depth = 2;
    let w = words(bytes(depth) / 8);
    let r = Ring::new(&w, depth).unwrap();
    assert_eq!(r.open(), 0);
    let u = [1u64, 2, 3];
    for n in 0..4 {
        assert!(r.submit(n, &Job { kernel: 1, groups: (8, 2), uniforms: &u }));
    }
    // Four of four in flight: no room for the fifth.
    assert!(!r.submit(4, &Job { kernel: 1, groups: (8, 2), uniforms: &u }));
    assert_eq!(r.submitted(), 4);
    assert_eq!(r.request(2), (1, 3, (8, 2), None));
    assert!(r.result(0).is_none());
    // The GPU's stamps, then the service's end of the first two.
    for n in 0..2u64 {
        let rec = r.record_offset(n) / 8;
        w[rec + STARTED].store(1000 + 10 * n, Ordering::Relaxed);
        w[rec + ENDED_AT].store(1005 + 10 * n, Ordering::Relaxed);
        r.end(n, S_DONE, 900, 1100, (0, 0), 100);
    }
    r.finish(2, 0);
    let e = r.result(1).unwrap();
    assert_eq!((e.status, e.started, e.ended, e.gpu_ticks(), e.round_ticks()), (S_DONE, 910, 915, Some(5), 200));
    assert!(r.result(2).is_none());
    // Room again: job 4 reuses job 0's record.
    assert!(r.submit(4, &Job { kernel: 0, groups: (1, 1), uniforms: &[] }));
    assert_eq!(r.record_offset(4), r.record_offset(0));
    assert_eq!(r.request(4), (0, 0, (1, 1), None));
    // A fault ends the queue: the failing job's result, the rest lost, DONE caught up.
    r.end(2, S_OUTSIDE, 900, 1200, (0xDEAD_0000, 0x4C3), 100);
    r.end(3, S_LOST, 900, 1200, (0, 0), 100);
    r.end(4, S_LOST, 900, 1200, (0, 0), 100);
    r.finish(5, E_FAULT);
    assert_eq!(r.ended(), E_FAULT);
    assert_eq!(r.result(2).unwrap().fault_address, 0xDEAD_0000);
    assert_eq!(r.result(2).unwrap().gpu_ticks(), None);
    assert_eq!(r.result(4).unwrap().status, S_LOST);
    // An ended queue takes nothing until the service opens it again.
    assert!(!r.submit(5, &Job { kernel: 0, groups: (1, 1), uniforms: &[] }));
    assert_eq!(r.open(), 5);
    assert!(r.submit(5, &Job { kernel: 0, groups: (1, 1), uniforms: &[] }));
}

#[test]
fn too_many_uniforms_refused() {
    let w = words(bytes(0) / 8);
    let r = Ring::new(&w, 0).unwrap();
    r.open();
    let u = [0u64; UNIFORMS_MOST + 1];
    assert!(!r.submit(0, &Job { kernel: 0, groups: (1, 1), uniforms: &u }));
    assert!(r.submit(0, &Job { kernel: 0, groups: (1, 1), uniforms: &u[..UNIFORMS_MOST] }));
    assert!(Ring::new(&w, 1).is_none(), "a buffer too short for the depth");
    assert!(Ring::new(&words(bytes(DEPTH_MOST_LOG2 + 1) / 8), DEPTH_MOST_LOG2 + 1).is_none());
}

#[test]
fn checks() {
    assert!(check(0, 0, (1, 1), 1));
    assert!(!check(1, 0, (1, 1), 1), "no such kernel");
    assert!(!check(0, 65, (1, 1), 1), "too many uniforms");
    assert!(!check(0, 0, (0, 1), 1) && !check(0, 0, (1, 0), 1), "an empty grid");
    assert!(!check(0, 0, (1 << 20 | 1, 1), 1), "past 2^20 workgroups");
}

/// A client thread and a service thread passing 2^16 jobs thru a ring of depth 2^2, the service ending each in order as it sees it: every result lands, in order, none lost; and the protocol's own cost on this host (no GPU, no syscalls: each side spins on the other's word), for scale only.
#[test]
fn threads() {
    let depth = 2;
    let w: &'static [AtomicU64] = Box::leak(words(bytes(depth) / 8).into_boxed_slice());
    let total = 1u64 << 16;
    let service = std::thread::spawn(move || {
        let r = Ring::new(w, depth).unwrap();
        let mut next = 0u64;
        while next < total {
            let s = r.submitted();
            while next < s {
                let (k, nu, g, _) = r.request(next);
                assert!(check(k, nu, g, 4));
                r.end(next, S_DONE, next, next + 1, (0, 0), 0);
                next += 1;
                r.finish(next, 0);
            }
            std::hint::spin_loop();
        }
    });
    let r = Ring::new(w, depth).unwrap();
    let t0 = std::time::Instant::now();
    for n in 0..total {
        while !r.room(n) {
            std::hint::spin_loop();
        }
        // Job n - 4's result is in the record job n takes: read before the submit.
        if n >= 4 {
            let e = r.result(n - 4).unwrap();
            assert_eq!((e.status, e.submitted), (S_DONE, n - 4));
        }
        assert!(r.submit(n, &Job { kernel: (n & 3) as u32, groups: (n as u32 + 1, 1), uniforms: &[n] }));
    }
    while r.done() < total {
        std::hint::spin_loop();
    }
    service.join().unwrap();
    println!("ring: A#{total} jobs thru depth 2^{depth} between two host threads in A#{} us (A#{} ns a job, spinning, no syscalls)", t0.elapsed().as_micros(), t0.elapsed().as_nanos() / total as u128);
}

/// `GONE`: the service's close and the kernel's marks, and the open that clears them.
#[test]
fn gone_marks() {
    let w = words(bytes(1) / 8);
    let r = Ring::new(&w, 1).unwrap();
    r.open();
    assert!(r.submit(0, &Job { kernel: 0, groups: (1, 1), uniforms: &[] }));
    // The service closes: its thread's word changes, the count is kept, the client may submit no more.
    let before = r.submit_raw();
    r.mark_closed();
    assert!(r.submit_gone() && r.submit_raw() != before && r.submitted() == 1);
    assert!(!r.submit(1, &Job { kernel: 0, groups: (1, 1), uniforms: &[] }));
    assert_eq!(r.open(), 1);
    assert!(!r.submit_gone());
    assert!(r.submit(1, &Job { kernel: 0, groups: (1, 1), uniforms: &[] }));
    // The kernel marks DONE at the service's end: the client's wait ends and the queue says why.
    w[DONE].fetch_or(GONE, Ordering::SeqCst);
    assert_eq!(r.ended(), E_SERVICE);
    assert_eq!(r.done(), 1, "the count without the mark");
}

/// The coverage map: its classes, and room for both boards' screens past their pixels in a 32 MiB surface slot.
#[test]
fn coverage_map() {
    use coverage::*;
    assert_eq!(class(0, 0, 4096), EMPTY);
    assert_eq!(class(4096, 4096, 4096), OPAQUE);
    assert_eq!(class(10, 0, 4096), PARTIAL);
    assert_eq!(class(4096, 4095, 4096), PARTIAL);
    // A right-edge tile of the Pro (1344 = 21 tiles) and the 8a (1080: 16 whole, one of 56 pixels across).
    assert_eq!((tiles_across(1344), tiles_across(1080)), (21, 17));
    assert_eq!(class(56 * 64, 56 * 64, 56 * 64), OPAQUE);
    for (w, h) in [(1344usize, 2992usize), (1080, 2400)] {
        let tiles = tiles_across(w) * tiles_across(h);
        assert!(64 + w * h * 8 <= AT && AT + tiles <= 32 << 20, "{w} x {h}");
    }
}

/// A workgroup of 2^7 with shared storage (2026-11-21): the workgroup register holds 127 with merging off, and a task holds max_threads / 128 workgroups along x; the rest of the words as a warp's.
#[test]
fn a_workgroup_dispatch() {
    let d = Dispatch { spd: 0x3100_0400, tsd: 0x3100_0800, srt: 0, fau: 0x8000_1040, uniforms: 3, groups: (5984, 1), max_threads: 2048, stamps: None, sync: 0x3200_0240, value: 9, wg_log2: 7, merge: false };
    let mut w = [0u64; JOB_WORDS_MOST];
    let n = job_words(&d, &mut w);
    assert!(w[..n].contains(&mv32(33, 127)), "the workgroup register");
    assert!(w[..n].contains(&(0x04 << 56 | 2048 / 128)), "the task: 16 workgroups along x");
    let warp = Dispatch { wg_log2: 4, merge: true, ..d };
    let mut v = [0u64; JOB_WORDS_MOST];
    let m = job_words(&warp, &mut v);
    assert_eq!(m, n);
    assert!(v[..m].contains(&mv32(33, 0x8000_000F)));
}

/// A job's resource table (2026-12-10): named by a bit of the `KERNEL` word and read from `RESOURCES` only with it, so a record whose client never wrote that word names none, whatever lies there; in the command stream it is the SRT register's pair, 0 for a job with none.
#[test]
fn a_jobs_resource_table() {
    let depth = 1;
    let w = words(bytes(depth) / 8);
    let r = Ring::new(&w, depth).unwrap();
    r.open();
    let srt = 0x8040_0000u64 | 3;
    // Whatever the block held in the record's `RESOURCES` word before the queue was there.
    w[r.record_offset(0) / 8 + RESOURCES].store(0xDEAD_BEEF_0000_0041, Ordering::Relaxed);
    assert!(r.submit(0, &Job { kernel: 5, groups: (2, 1), uniforms: &[7, 8] }));
    assert_eq!(r.request(0), (5, 2, (2, 1), None));
    assert!(r.submit_tabled(1, &Job { kernel: 5, groups: (2, 1), uniforms: &[7, 8] }, Some(srt)));
    assert_eq!(r.request(1), (5, 2, (2, 1), Some(srt)));
    // A service from before reads the uniforms' count with the bit in it, and its check refuses the job.
    let raw = w[r.record_offset(1) / 8 + KERNEL].load(Ordering::Relaxed);
    assert!(!check(raw & 0xFFFF_FFFF, raw >> 32, (2, 1), 6));
    assert!(check(5, 2, (2, 1), 6));
    // The table whole in the client's block, 64 MiB at G#8000_0000: three entries are 48 bytes.
    let (arena, block) = (0x8000_0000u64, 64u64 << 20);
    assert!(table_within(srt, arena, block));
    assert!(table_within((arena + block - 64) | 3, arena, block));
    assert!(table_within((arena + block - 64) | 4, arena, block));
    // No entry; below the block; its last entry past the block's end; at the end; far above; an address near 2^64, whose sum with its bytes wraps.
    assert!(!table_within(arena + 64, arena, block));
    assert!(!table_within((arena - 64) | 1, arena, block));
    assert!(!table_within((arena + block - 64) | 5, arena, block));
    assert!(!table_within((arena + block) | 1, arena, block));
    assert!(!table_within((1 << 40) | 1, arena, block));
    assert!(!table_within(!63 | 63, arena, block));
    // The stream: MOVE48 of the SRT pair (r0), the table for a job with one and 0 for one without, every other word the same.
    let d = Dispatch { spd: 0x3100_0400, tsd: 0x3100_0040, srt: 0, fau: 0x8000_1040, uniforms: 2, groups: (2, 1), max_threads: 1024, stamps: None, sync: 0x3200_0240, value: 1, wg_log2: 4, merge: true };
    let (mut a, mut b) = ([0u64; JOB_WORDS_MOST], [0u64; JOB_WORDS_MOST]);
    let (na, nb) = (job_words(&d, &mut a), job_words(&Dispatch { srt, ..d }, &mut b));
    assert_eq!(na, nb);
    let differ: Vec<usize> = (0..na).filter(|&i| a[i] != b[i]).collect();
    assert_eq!(differ.len(), 1);
    assert_eq!((a[differ[0]], b[differ[0]]), (mv48(0, 0), mv48(0, srt)));
}
