//! Armed actions (SYS_IRQ_ARM; docs/KERNEL.md "Armed actions"; the encoding and its check: ferros_layout irqarm): a driver arms up to four register operations on its own granted line, inside one of its own hardware grants, checked once at the arm; `.Lirq` runs them when the line fires, before the line is masked and the driver woken, and never takes the kernel lock.
//! The first user is the camera (camera-full-rate, 2026-11-18): its next PDMA descriptor released inside the frame's blanking whatever holds the lock.

use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use ferros_layout::irqarm::{Op, ADVANCE, OPS_MOST, TEST_BITS, TEST_EQ, UNMASK, WRITE};

/// Lines, by `IRQS` index (process.rs `IRQ_GUARDED`: room for 2^5).
const LINES: usize = 1 << 5;

/// Per INTID, the line's slot plus one while it is armed (0 not): `.Lirq` tests it with one load and calls `ferros_irq_armed` only for an armed line.
#[unsafe(no_mangle)]
pub static mut __irq_armed: [u8; 1024] = [0; 1024];

/// Whether armed actions run at all (`diag irqarm on|off`, on): off, every line takes the path it took before them, for an A/B.
pub static ON: AtomicBool = AtomicBool::new(true);

/// Per slot: a sequence count, odd while the slot is being written (the interrupt copies the program and keeps it only if the count did not move); the operations armed (0 none); each operation as three words, resolved to absolute addresses at the arm: kind | a << 32, the register, and b (a second register for TEST_EQ, else the operand); the arming process's epoch.
static SEQ: [AtomicU32; LINES] = [const { AtomicU32::new(0) }; LINES];
static N: [AtomicU32; LINES] = [const { AtomicU32::new(0) }; LINES];
static OPS: [[[AtomicU64; 3]; OPS_MOST]; LINES] = [const { [const { [const { AtomicU64::new(0) }; 3] }; OPS_MOST] }; LINES];
static EPOCH: [AtomicU64; LINES] = [const { AtomicU64::new(0) }; LINES];
/// Per slot, for `diag irqs`: runs, runs whose every operation ran (acted), runs a test stopped, runs left because the slot was being rewritten, acted runs that left the line open (UNMASK).
static COUNTS: [[AtomicU64; 5]; LINES] = [const { [const { AtomicU64::new(0) }; 5] }; LINES];

fn rd(a: u64) -> u32 {
    unsafe { core::ptr::read_volatile(a as *const u32) }
}
fn wr(a: u64, v: u32) {
    unsafe { core::ptr::write_volatile(a as *mut u32, v) }
}

/// Arm line `slot` (INTID `intid`) with `ops`, checked already (ferros_layout irqarm `check`) against the grant at `base`, for the process of `epoch`. Under the kernel lock, as every arm and disarm is: two never race; the interrupt may, and the sequence count covers it.
pub fn arm(slot: usize, intid: u32, base: usize, ops: &[Op], epoch: u64) {
    untake(intid);
    SEQ[slot].fetch_add(1, Ordering::AcqRel);
    for (k, o) in ops.iter().enumerate() {
        let b = if o.op == TEST_EQ { (base + o.b as usize) as u64 } else { o.b as u64 };
        OPS[slot][k][0].store(o.op as u64 | (o.a as u64) << 32, Ordering::Relaxed);
        OPS[slot][k][1].store((base + o.off as usize) as u64, Ordering::Relaxed);
        OPS[slot][k][2].store(b, Ordering::Relaxed);
    }
    N[slot].store(ops.len() as u32, Ordering::Relaxed);
    EPOCH[slot].store(epoch, Ordering::Relaxed);
    SEQ[slot].fetch_add(1, Ordering::Release);
    unsafe { core::ptr::write_volatile(&raw mut __irq_armed[intid as usize], slot as u8 + 1) };
    for c in COUNTS[slot].iter() {
        c.store(0, Ordering::Relaxed);
    }
    runs_reset(None);
    // The kernel lock's longest hold and wait are since this arm, and the line a close for no frame says is owed once more (`late_say`).
    for a in SPAN_HOLD.iter().chain(SPAN_WAIT.iter()) {
        a.store(0, Ordering::Relaxed);
    }
    SAID[slot].store(false, Ordering::Relaxed);
}

/// Line `slot` (INTID `intid`) disarmed: the byte first, so `.Lirq` stops calling, then the program.
pub fn disarm(slot: usize, intid: u32) {
    untake(intid);
    unsafe { core::ptr::write_volatile(&raw mut __irq_armed[intid as usize], 0) };
    SEQ[slot].fetch_add(1, Ordering::AcqRel);
    N[slot].store(0, Ordering::Relaxed);
    EPOCH[slot].store(0, Ordering::Relaxed);
    SEQ[slot].fetch_add(1, Ordering::Release);
}

/// Every line the process of `epoch` armed, disarmed: at its end and when it turns a power switch off (no action may touch a block whose clocks are going).
pub fn disarm_epoch(epoch: u64) {
    if epoch == 0 {
        return;
    }
    for (slot, e) in EPOCH.iter().enumerate() {
        if e.load(Ordering::Relaxed) == epoch {
            disarm(slot, crate::process::IRQS[slot].intid);
        }
    }
}

/// Per INTID, 1 from the moment an armed line's interrupt is taken (`ferros_irq_armed`'s first store) until its waiter takes the pending byte (process.rs `irq_pending_take`).
/// Why (2026-11-18, slit-robust, the Pro): SYS_IRQ_WAIT unmasks a line it finds nothing pending on, and an armed line's interrupt is taken, its program run and only then masked and marked pending (a few us of register reads); a wait in that window unmasked the line after `.Lirq` masked it, the still-asserted line fired again at once, and the program ran twice on one DMA_DONE (acted 8 us apart, two descriptors released for one frame: the slit ring one buffer out for the rest of the stream). A wait that finds this set sleeps without unmasking: the pending byte is a few instructions away.
static TAKEN: [core::sync::atomic::AtomicU8; 1024] = [const { core::sync::atomic::AtomicU8::new(0) }; 1024];
/// Whether INTID `intid` has an armed program (process.rs `irq_route`: an armed line follows its waiter's core).
pub fn armed(intid: u32) -> bool {
    // A granted line's INTID, under 1020 (process.rs `IRQS`).
    unsafe { core::ptr::read_volatile(&raw const __irq_armed[intid as usize]) != 0 }
}
/// Whether an armed line's interrupt is taken and not yet handed to its waiter (`TAKEN`).
pub fn taken(intid: u32) -> bool {
    TAKEN[intid as usize].load(Ordering::Relaxed) != 0
}
/// Its waiter took the pending byte (process.rs `irq_pending_take`): the next interrupt marks it again.
pub fn untake(intid: u32) {
    TAKEN[intid as usize].store(0, Ordering::Relaxed);
}

/// The last `RUNS` runs of any armed line, for `diag "irqs runs"` (2026-11-18, slit-robust: a slit stream died with one run stopped by a test and no record of which, or of what the others saw): per run the counter when it ran; the slot, the core (MPIDR Aff1), how it ended (0 acted, 1 + k stopped at operation k, G#FF left mid-arm) and how many words it read; and up to four words its operations read, in order (TEST_BITS one, TEST_EQ two, ADVANCE one: the camera's status, place, index, index).
/// A run that a test stopped reads the registers of the operations it did not reach too, so its record holds what the whole program would have seen (the camera's place and index beside its status).
/// Any core may run one (a line refired on another core), so each takes its own entry by `RUN_N`.
const RUNS: usize = 1 << 6;
static RUN_N: AtomicU64 = AtomicU64::new(0);
static RUN: [[AtomicU64; 4]; RUNS] = [const { [const { AtomicU64::new(0) }; 4] }; RUNS];
/// The last `STOPS` stopped runs, kept apart from `RUN` so a long stream's acted runs never push them out: the same four words.
const STOPS: usize = 1 << 3;
static STOP_N: AtomicU64 = AtomicU64::new(0);
static STOP: [[AtomicU64; 4]; STOPS] = [const { [const { AtomicU64::new(0) }; 4] }; STOPS];
/// Per slot: the counter at its last acted run, and the gaps between acted runs, the most and a histogram by 2^k us (k 0 to 15, the last bin 2^15 us and more): a stream's period, an interrupt taken late (a gap of two periods), or an action run twice for one event (a gap of a few us).
static LAST_ACT: [AtomicU64; LINES] = [const { AtomicU64::new(0) }; LINES];
static GAP_MOST: [AtomicU64; LINES] = [const { AtomicU64::new(0) }; LINES];
static GAP_HIST: [[AtomicU64; 16]; LINES] = [const { [const { AtomicU64::new(0) }; 16] }; LINES];
/// Per slot, for the line said at a close for no frame (`late_say`): the counter at its first acted run since the arm, and the last gap between acted runs (ticks).
static FIRST_ACT: [AtomicU64; LINES] = [const { AtomicU64::new(0) }; LINES];
static GAP_LAST: [AtomicU64; LINES] = [const { AtomicU64::new(0) }; LINES];
/// Per core (MPIDR Aff1), its last waits and holds of the locks, each a start (the counter) and a length (ticks), written by process.rs `lock`, `unlock` and `Rank`: [0] to [3] its last wait for the kernel lock with the holder it waited behind (its site, its `devsched::WHAT`), [4] and [5] its last hold of the kernel lock, then four words a storage lock in rank order (rank 1 to 5): its last wait for it and its last hold of it.
/// Why (2026-12-10, the Pro's production release): a camera stream died on LATE_CONFIG during a large vault save, its interrupt most likely taken late, and nothing kept said whether its core was waiting for the kernel lock, writing a flash log line, waiting for the UFS, or at EL0.
/// What it costs: four stores a contended take of the kernel lock (the path that already reads the counter twice), two stores an unlock, two stores a contended take of a storage lock and two a give; the uncontended takes store nothing.
const CORE_LOCK_W: usize = 6 + 4 * 5;
static CORE_LOCK: [[AtomicU64; CORE_LOCK_W]; 16] = [const { [const { AtomicU64::new(0) }; CORE_LOCK_W] }; 16];
/// The kernel lock since the last arm: the longest hold [ticks, site, what], and the longest wait [ticks, core, the holder's site, its what].
/// Both are written by the core that holds the lock (the hold at its unlock before the lock is free, the wait once its ticket is served), so two never race; an arm's zeroing may lose to one of them, which then says a hold from just before the arm.
/// What it costs: one load and one compare an unlock and a contended take, three or four stores when it is the longest so far.
static SPAN_HOLD: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
static SPAN_WAIT: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
/// Per slot, the run that ended its longest gap between acted runs: [0] the counter at that run, [1] at the acted run before it, [2] the gap before that one (ticks, 0 none), [3] the core that took it; then that core's last crumbs as they stood (platform.rs `CORE_CRUMBS`, the last one written before the interrupt was taken) and its `CORE_LOCK`.
/// `LATE_SEQ` counts round each write (odd while one is under way), so the reader can say a record that moved under it.
/// What it costs: one swap every acted run (`GAP_LAST`), and at a run whose gap is the longest so far, 4 + `CORE_CRUMBS`' 17 + `CORE_LOCK`'s 26 loads and stores (a stream's first few runs, then only a run later than every one before it).
const LATE_W: usize = 4 + 2 * crate::platform::CORE_CRUMB_N + 1 + CORE_LOCK_W;
static LATE: [[AtomicU64; LATE_W]; LINES] = [const { [const { AtomicU64::new(0) }; LATE_W] }; LINES];
static LATE_SEQ: [AtomicU32; LINES] = [const { AtomicU32::new(0) }; LINES];
/// Per slot, whether `late_say` has said its line since the arm: once a stream.
static SAID: [AtomicBool; LINES] = [const { AtomicBool::new(false) }; LINES];

/// This core waited `waited` ticks from `t0` for the kernel lock, behind the hold at `site` doing `what` (process.rs `lock`, its ticket served: the lock is this core's now).
pub fn lock_waited(core: usize, t0: u64, waited: u64, site: u64, what: u64) {
    // `core` is process.rs `core()`, four bits of MPIDR: under 16.
    let c = &CORE_LOCK[core];
    for (a, v) in c.iter().zip([t0, waited, site, what]) {
        a.store(v, Ordering::Relaxed);
    }
    if waited > SPAN_WAIT[0].load(Ordering::Relaxed) {
        for (a, v) in SPAN_WAIT.iter().zip([waited, core as u64, site, what]) {
            a.store(v, Ordering::Relaxed);
        }
    }
}
/// This core held the kernel lock `held` ticks from `at` (process.rs `unlock`, still holding it). True when it is the longest since the last arm: the caller then names it (`lock_longest`).
pub fn lock_held(core: usize, at: u64, held: u64) -> bool {
    let c = &CORE_LOCK[core];
    c[4].store(at, Ordering::Relaxed);
    c[5].store(held, Ordering::Relaxed);
    held > SPAN_HOLD[0].load(Ordering::Relaxed)
}
/// The longest hold since the last arm, named (process.rs `unlock`, after `lock_held` said so).
pub fn lock_longest(held: u64, site: u64, what: u64) {
    for (a, v) in SPAN_HOLD.iter().zip([held, site, what]) {
        a.store(v, Ordering::Relaxed);
    }
}
/// This core waited `waited` ticks from `t0` for the storage lock of `rank` (process.rs `Rank::take`).
pub fn rank_waited(core: usize, rank: u32, t0: u64, waited: u64) {
    // `rank` is one of process.rs `RANKED`'s, 1 to 5, the only `Rank`s there are: the four words at 6 + 4 * (rank - 1) are inside `CORE_LOCK_W`.
    let c = &CORE_LOCK[core];
    let k = 2 + 4 * rank as usize;
    c[k].store(t0, Ordering::Relaxed);
    c[k + 1].store(waited, Ordering::Relaxed);
}
/// This core held the storage lock of `rank` for `held` ticks from `at` (process.rs `Rank::give`).
pub fn rank_held(core: usize, rank: u32, at: u64, held: u64) {
    let c = &CORE_LOCK[core];
    let k = 2 + 4 * rank as usize;
    c[k + 2].store(at, Ordering::Relaxed);
    c[k + 3].store(held, Ordering::Relaxed);
}

/// The run at `t` ended slot's longest gap so far (the acted run before it at `last`, the gap before that `before`): kept with what its core was doing (`LATE`).
fn late_keep(slot: usize, t: u64, last: u64, before: u64) {
    let core = crate::process::core();
    let l = &LATE[slot];
    LATE_SEQ[slot].fetch_add(1, Ordering::AcqRel);
    for (a, v) in l.iter().zip([t, last, before, core as u64]) {
        a.store(v, Ordering::Relaxed);
    }
    for (a, b) in l[4..].iter().zip(crate::platform::CORE_CRUMBS[core].iter().chain(CORE_LOCK[core].iter())) {
        a.store(b.load(Ordering::Relaxed), Ordering::Relaxed);
    }
    LATE_SEQ[slot].fetch_add(1, Ordering::Release);
}

/// `diag "irqs freeze <us>"` (0 off): `RUN` stops taking entries half its length after the first gap between acted runs longer than this, so the runs around the first late one stay to be read. `FROZEN` holds that run's number plus one (0 none yet).
pub static FREEZE_US: AtomicU64 = AtomicU64::new(0);
static FROZEN: AtomicU64 = AtomicU64::new(0);
/// `diag "irqs freeze short <us>"` (0 off): the same, at the first gap between acted runs shorter than this (an action run twice for one event).
pub static FREEZE_SHORT_US: AtomicU64 = AtomicU64::new(0);
/// At the freeze: the counter, and each core's last crumbs with their counters and its count (platform.rs `CORE_CRUMBS`), cores 0 to 8.
static SNAP_AT: AtomicU64 = AtomicU64::new(0);
const SNAP_W: usize = 2 * crate::platform::CORE_CRUMB_N + 1;
static SNAP: [[AtomicU64; SNAP_W]; 9] = [const { [const { AtomicU64::new(0) }; SNAP_W] }; 9];

/// One run recorded in `RUN` (unless frozen) and, when a test stopped it, in `STOP`.
fn record(t: u64, slot: usize, end: u32, vals: &[u32; 4], nv: usize) {
    let w = [t, slot as u64 | (crate::process::core() as u64) << 8 | (end as u64) << 16 | (nv as u64) << 24, vals[0] as u64 | (vals[1] as u64) << 32, vals[2] as u64 | (vals[3] as u64) << 32];
    let f = FROZEN.load(Ordering::Relaxed);
    let n = RUN_N.load(Ordering::Relaxed);
    if f == 0 || n < f - 1 + (RUNS >> 1) as u64 {
        let i = RUN_N.fetch_add(1, Ordering::Relaxed) as usize & (RUNS - 1);
        for (e, v) in RUN[i].iter().zip(w) {
            e.store(v, Ordering::Relaxed);
        }
    }
    if (1..=OPS_MOST as u32).contains(&end) {
        let i = STOP_N.fetch_add(1, Ordering::Relaxed) as usize & (STOPS - 1);
        for (e, v) in STOP[i].iter().zip(w) {
            e.store(v, Ordering::Relaxed);
        }
    }
}

/// `.Lirq` for an armed line (main.rs `.Lirq_armed`, caller-saved registers saved): its program copied out, kept only if no arm or disarm moved it meanwhile, then run in order, a failed test ending the run. 1 when the run reached UNMASK: `.Lirq_armed` then leaves the line unmasked (`.Lirq_spi_open`); 0 otherwise.
#[unsafe(no_mangle)]
pub extern "C" fn ferros_irq_armed(intid: u64) -> u64 {
    // `__irq_armed` holds only a slot plus one that `arm` wrote, under `LINES`, and the INTID is the GIC's, under 1020 (`.Lirq` sends nothing past it).
    let slot = unsafe { core::ptr::read_volatile(&raw const __irq_armed[intid as usize]) } as usize;
    if slot == 0 || !ON.load(Ordering::Relaxed) {
        return 0;
    }
    // Taken, before the program runs and long before `.Lirq_spi` masks the line and marks it pending: a SYS_IRQ_WAIT that finds nothing pending meanwhile must not unmask it (`taken`).
    TAKEN[intid as usize].store(1, Ordering::Relaxed);
    core::sync::atomic::fence(Ordering::SeqCst);
    let t = crate::platform::cntpct();
    let slot = slot - 1;
    let c = &COUNTS[slot];
    c[0].fetch_add(1, Ordering::Relaxed);
    let s = SEQ[slot].load(Ordering::Acquire);
    // `arm` stores at most `OPS_MOST` (the check refused more).
    let n = N[slot].load(Ordering::Relaxed) as usize;
    let mut prog = [[0u64; 3]; OPS_MOST];
    for (k, p) in prog.iter_mut().take(n).enumerate() {
        *p = [OPS[slot][k][0].load(Ordering::Relaxed), OPS[slot][k][1].load(Ordering::Relaxed), OPS[slot][k][2].load(Ordering::Relaxed)];
    }
    core::sync::atomic::fence(Ordering::Acquire);
    let mut vals = [0u32; 4];
    if s & 1 != 0 || SEQ[slot].load(Ordering::Relaxed) != s {
        c[3].fetch_add(1, Ordering::Relaxed);
        record(t, slot, 0xFF, &vals, 0);
        return 0;
    }
    // The words read, in order, for the record: at most two an operation and four kept (the camera's program reads four). WHY the mask: a fifth word (a program of four tests) is still read and tested, only not kept.
    let mut nv = 0usize;
    let mut keep = |v: u32| {
        vals[nv & 3] = v;
        nv += 1;
        v
    };
    let mut stopped = 0u32;
    let mut open = 0u64;
    for (k, &[w, reg, b]) in prog.iter().take(n).enumerate() {
        let a = (w >> 32) as u32;
        let hit = match w as u32 {
            TEST_BITS => keep(rd(reg)) & a == 0,
            TEST_EQ => keep(rd(reg)) != keep(rd(b)),
            // WHY wrapping: a ring index advanced and masked; the mask makes the wrap the ring's own.
            ADVANCE => {
                wr(reg, keep(rd(reg)).wrapping_add(a) & b as u32);
                false
            }
            WRITE => {
                wr(reg, b as u32);
                false
            }
            // A read of the device first: its writes above are posted, and the read returns only after the device has taken them (the same device, in order), so its line has had its source cleared before the EOI.
            UNMASK => {
                rd(reg);
                open = 1;
                false
            }
            _ => false,
        };
        if hit {
            stopped = k as u32 + 1;
            break;
        }
    }
    if stopped != 0 {
        c[2].fetch_add(1, Ordering::Relaxed);
        // What the operations not reached would have read: registers inside the grant the arm checked, read only for the record.
        for &[w, reg, b] in prog.iter().take(n).skip(stopped as usize) {
            match w as u32 {
                TEST_BITS | ADVANCE => {
                    keep(rd(reg));
                }
                TEST_EQ => {
                    keep(rd(reg));
                    keep(rd(b));
                }
                _ => {}
            }
        }
        // WHY the min: `keep` counts past four; four are kept.
        record(t, slot, stopped, &vals, nv.min(4));
        return 0;
    }
    c[1].fetch_add(1, Ordering::Relaxed);
    let last = LAST_ACT[slot].swap(t, Ordering::Relaxed);
    if last != 0 {
        let us = (t - last) * 1_000_000 / crate::platform::cntfrq();
        let most = GAP_MOST[slot].fetch_max(us, Ordering::Relaxed);
        let before = GAP_LAST[slot].swap(t - last, Ordering::Relaxed);
        // The longest gap so far: this run and what its core was doing, kept for the line a close for no frame says (`late_say`).
        if us > most {
            late_keep(slot, t, last, before);
        }
        // WHY the min: the histogram has 2^4 bins, a gap of 2^15 us or more lands in the last.
        GAP_HIST[slot][((64 - us.leading_zeros()) as usize).min(15)].fetch_add(1, Ordering::Relaxed);
        let f = FREEZE_US.load(Ordering::Relaxed);
        let short = FREEZE_SHORT_US.load(Ordering::Relaxed);
        if ((f != 0 && us > f) || us < short) && FROZEN.load(Ordering::Relaxed) == 0 {
            FROZEN.store(RUN_N.load(Ordering::Relaxed) + 1, Ordering::Relaxed);
            // What every core was doing (its last two crumbs and when), and the scheduler trace and the kernel's crumb ring stopped here (devsched `FROZEN`): the core that took this run late had its interrupts masked meanwhile, and its last crumbs say where.
            snapshot(t);
            crate::devsched::FROZEN.store(true, Ordering::Relaxed);
        }
    } else {
        FIRST_ACT[slot].store(t, Ordering::Relaxed);
    }
    // WHY the min: as above. An acted run that leaves the line open records end G#40.
    record(t, slot, (open as u32) << 6, &vals, nv.min(4));
    c[4].fetch_add(open, Ordering::Relaxed);
    open
}

/// Every core's last crumbs kept, once (the first freeze: this one's, or devsched's at a late run of a device's waiter, `diag "dev freeze"`), at counter `t`, for `diag "irqs runs"`.
pub fn snapshot(t: u64) {
    if SNAP_AT.load(Ordering::Relaxed) != 0 {
        return;
    }
    SNAP_AT.store(t, Ordering::Relaxed);
    for (s, c) in SNAP.iter().zip(crate::platform::CORE_CRUMBS.iter()) {
        for (a, b) in s.iter().zip(c.iter()) {
            a.store(b.load(Ordering::Relaxed), Ordering::Relaxed);
        }
    }
}

/// `diag "irqs runs"`: the recorded runs, oldest first, each as its counter in us (the counter's own, to set beside a driver's timeline), us after the one before, the slot and core, how it ended, and the words read; then the stopped runs kept apart.
pub fn runs_report(out: &mut alloc::vec::Vec<u8>) {
    let f = crate::platform::cntfrq();
    let us = |t: u64| t * 1_000_000 / f;
    let n = RUN_N.load(Ordering::Relaxed) as usize;
    let fz = FROZEN.load(Ordering::Relaxed);
    out.extend_from_slice(alloc::format!("armed runs: A#{n} recorded{}; now A#{} us on the counter; the last A#{} (us on the counter, us after the one before, slot.core, end: 0 acted, k+1 stopped at op k, G#FF mid-arm; the words read):\n", if fz != 0 { alloc::format!(", frozen after run A#{} (FREEZE_US A#{})", fz - 1, FREEZE_US.load(Ordering::Relaxed)) } else { alloc::string::String::new() }, us(crate::platform::cntpct()), n.min(RUNS)).as_bytes());
    let say = |out: &mut alloc::vec::Vec<u8>, e: &[AtomicU64; 4], prev: u64| {
        let w: [u64; 4] = core::array::from_fn(|k| e[k].load(Ordering::Relaxed));
        let nv = (w[1] >> 24 & 0xFF) as usize;
        let v = [w[2] as u32, (w[2] >> 32) as u32, w[3] as u32, (w[3] >> 32) as u32];
        // WHY wrapping: the first entry said has no entry before it (prev 0), and its "after" is then the counter itself, read as such.
        out.extend_from_slice(alloc::format!(" {}:{}:{}.{}:{:X}", us(w[0]), us(w[0].wrapping_sub(prev)), w[1] & 0xFF, w[1] >> 8 & 0xFF, w[1] >> 16 & 0xFF).as_bytes());
        for x in v.iter().take(nv) {
            out.extend_from_slice(alloc::format!(":{x:X}").as_bytes());
        }
        w[0]
    };
    let k0 = n.saturating_sub(RUNS);
    let mut prev = 0;
    for k in k0..n {
        prev = say(out, &RUN[k & (RUNS - 1)], prev);
        if (k - k0) & 7 == 7 {
            out.push(b'\n');
        }
    }
    let at = SNAP_AT.load(Ordering::Relaxed);
    if at != 0 {
        out.extend_from_slice(b"\nat the freeze, each core's last crumbs, oldest first (crumb G#, us before the freeze's run):");
        let n = crate::platform::CORE_CRUMB_N;
        for (k, s) in SNAP.iter().enumerate() {
            let w: [u64; SNAP_W] = core::array::from_fn(|j| s[j].load(Ordering::Relaxed));
            // Signed: a crumb's counter read on another core may be past this run's (written after the freeze).
            let before = |x: u64| (at as i64 - x as i64) * 1_000_000 / f as i64;
            out.extend_from_slice(alloc::format!("\n c{k}:").as_bytes());
            let c = w[2 * n] as usize;
            for j in 0..n {
                let i = (c + j) & (n - 1);
                if w[2 * i + 1] != 0 {
                    out.extend_from_slice(alloc::format!(" G#{:X}@{}", w[2 * i], before(w[2 * i + 1])).as_bytes());
                }
            }
        }
    }
    let m = STOP_N.load(Ordering::Relaxed) as usize;
    out.extend_from_slice(alloc::format!("\nstopped runs: A#{m}, the last A#{}:", m.min(STOPS)).as_bytes());
    let mut prev = 0;
    for k in m.saturating_sub(STOPS)..m {
        prev = say(out, &STOP[k & (STOPS - 1)], prev);
    }
    out.push(b'\n');
}

/// The record cleared (`diag "irqs runs reset"`, and at each arm): its runs, stops, gaps and the freeze.
fn runs_reset(slot: Option<usize>) {
    if slot.is_none() {
        RUN_N.store(0, Ordering::Relaxed);
        STOP_N.store(0, Ordering::Relaxed);
        FROZEN.store(0, Ordering::Relaxed);
        SNAP_AT.store(0, Ordering::Relaxed);
    }
    for s in 0..LINES {
        if slot.is_some_and(|x| x != s) {
            continue;
        }
        LAST_ACT[s].store(0, Ordering::Relaxed);
        GAP_MOST[s].store(0, Ordering::Relaxed);
        for h in GAP_HIST[s].iter() {
            h.store(0, Ordering::Relaxed);
        }
        FIRST_ACT[s].store(0, Ordering::Relaxed);
        GAP_LAST[s].store(0, Ordering::Relaxed);
        LATE[s][0].store(0, Ordering::Relaxed);
    }
}
pub fn runs_reset_all() {
    runs_reset(None);
}

/// For `diag irqs`: each armed line, its operations and its counts.
pub fn report(out: &mut alloc::vec::Vec<u8>) {
    out.extend_from_slice(alloc::format!("armed actions {}:", if ON.load(Ordering::Relaxed) { "on" } else { "off (diag irqarm on)" }).as_bytes());
    let mut any = false;
    // WHY the min: the table has room for `LINES`, the kernel names fewer lines; only those have a name to say.
    for slot in 0..LINES.min(crate::process::IRQS.len()) {
        let n = N[slot].load(Ordering::Relaxed);
        let c = &COUNTS[slot];
        if n == 0 && c[0].load(Ordering::Relaxed) == 0 {
            continue;
        }
        any = true;
        out.extend_from_slice(alloc::format!(" {} (A#{n} ops) runs A#{}, acted A#{}, stopped by a test A#{}, left mid-arm A#{}, left open A#{}; acted to acted A#{} us the most, by 2^k us:", crate::process::IRQS[slot].name, c[0].load(Ordering::Relaxed), c[1].load(Ordering::Relaxed), c[2].load(Ordering::Relaxed), c[3].load(Ordering::Relaxed), c[4].load(Ordering::Relaxed), GAP_MOST[slot].load(Ordering::Relaxed)).as_bytes());
        for (k, h) in GAP_HIST[slot].iter().enumerate() {
            let v = h.load(Ordering::Relaxed);
            if v != 0 {
                out.extend_from_slice(alloc::format!(" {k}:{v}").as_bytes());
            }
        }
        out.push(b';');
    }
    if !any {
        out.extend_from_slice(b" none armed");
    }
    out.push(b'\n');
}

/// SYS_IRQ_ARM's say form (process.rs: x3 all ones, x2 the frame period the driver expects in us): one kept line for line `slot`, once an arm, said by the camera driver when it closes a stream for no frame.
/// Why (2026-12-10, the Pro's production release, which has no `diag`): a stream died on LATE_CONFIG during a large vault save, the interrupt most likely taken late, and the kept lines could not tell a core spinning for the kernel lock with its interrupts masked from one writing a flash log line behind the UFS lock or one at EL0 with its interrupts open.
/// What it says: the runs since the arm; the longest gap between acted runs against the driver's period (a gap at the period says no interrupt was taken late), the gap before it, the mean and the last; the core that took that run and its last crumbs as the interrupt found them (platform.rs `crumb`: the low byte G#90 + n entering syscall n, G#70 + n leaving it, so a leave a few us before the take is a trap that held the interrupt off, and its enter says for how long; a last crumb long before the take is a core at EL0 or idle with its interrupts open); that core's last wait for and hold of the kernel lock and of each storage lock when they ended inside the gap; and the kernel lock's longest hold and wait on any core since the arm.
/// Each of those is the core's last of its kind, not every one in the gap.
/// Under the kernel lock (a syscall's), so the line is written once this core lets it go (flashlog.rs `DEFERRED`).
pub fn late_say(slot: usize, period_us: u64) {
    if SAID[slot].swap(true, Ordering::Relaxed) {
        return;
    }
    let f = crate::platform::cntfrq();
    let us = |t: u64| t * 1_000_000 / f;
    let c = &COUNTS[slot];
    // `slot` is the line's index in process.rs `IRQS` (the capability's `Object::Irq`).
    let line = &crate::process::IRQS[slot];
    let mut s = alloc::format!("armed line {} (INTID A#{}) at a close for no frame: A#{} acted, A#{} stopped by a test, A#{} left mid-arm since its arm; ", line.name, line.intid, c[1].load(Ordering::Relaxed), c[2].load(Ordering::Relaxed), c[3].load(Ordering::Relaxed));
    let gaps: u64 = GAP_HIST[slot].iter().map(|h| h.load(Ordering::Relaxed)).sum();
    let seq = LATE_SEQ[slot].load(Ordering::Acquire);
    let w: [u64; LATE_W] = core::array::from_fn(|k| LATE[slot][k].load(Ordering::Relaxed));
    let moved = seq & 1 != 0 || LATE_SEQ[slot].load(Ordering::Acquire) != seq;
    if gaps == 0 || w[0] == 0 {
        s.push_str("fewer than two acted runs, so no gap between them");
    } else {
        let (t, last, before, core) = (w[0], w[1], w[2], w[3]);
        // Signed: a stamp read on another core is not ordered against this run's.
        let ago = |x: u64| (t as i64 - x as i64) * 1_000_000 / f as i64;
        let gap = us(t - last);
        let against = if period_us == 0 {
            alloc::string::String::from("no period given")
        } else if gap >= period_us {
            alloc::format!("the driver's period A#{period_us} us, A#{} us over", gap - period_us)
        } else {
            alloc::format!("the driver's period A#{period_us} us, A#{} us under", period_us - gap)
        };
        // The mean of the gaps: the first acted run to the last over their count (not zero here).
        let mean = us(LAST_ACT[slot].load(Ordering::Relaxed) - FIRST_ACT[slot].load(Ordering::Relaxed)) / gaps;
        s.push_str(&alloc::format!("acted to acted A#{gap} us the longest against {against} (the gap before it A#{} us, the mean of A#{gaps} gaps A#{mean} us, the last gap A#{} us); that run was A#{} us before this line, on core A#{core}; the core's crumbs as the interrupt found it, oldest first (crumb@us before):", us(before), us(GAP_LAST[slot].load(Ordering::Relaxed)), us(crate::platform::cntpct() - t)));
        let n = crate::platform::CORE_CRUMB_N;
        let cr = &w[4..4 + 2 * n + 1];
        let at = cr[2 * n] as usize;
        for j in 0..n {
            let i = (at + j) & (n - 1);
            if cr[2 * i + 1] != 0 {
                s.push_str(&alloc::format!(" G#{:X}@{}", cr[2 * i], ago(cr[2 * i + 1])));
            }
        }
        // The core's last wait and hold of each lock, those that ended after the acted run before this one (inside the gap).
        let lk = &w[4 + 2 * n + 1..];
        let inside = |start: u64, len: u64| start != 0 && start + len > last;
        let mut any = false;
        let mut item = |s: &mut alloc::string::String, text: alloc::string::String| {
            s.push_str(if any { ", " } else { "; in the gap that core " });
            s.push_str(&text);
            any = true;
        };
        if inside(lk[0], lk[1]) {
            item(&mut s, alloc::format!("waited A#{} us for the kernel lock until A#{} us before, behind {}", us(lk[1]), ago(lk[0] + lk[1]), crate::devsched::what_text(lk[3], lk[2])));
        }
        if inside(lk[4], lk[5]) {
            item(&mut s, alloc::format!("held the kernel lock A#{} us until A#{} us before", us(lk[5]), ago(lk[4] + lk[5])));
        }
        for r in crate::process::RANKED {
            let k = 2 + 4 * r.rank() as usize;
            if inside(lk[k], lk[k + 1]) {
                item(&mut s, alloc::format!("waited A#{} us for the {} lock until A#{} us before", us(lk[k + 1]), r.name, ago(lk[k] + lk[k + 1])));
            }
            if inside(lk[k + 2], lk[k + 3]) {
                item(&mut s, alloc::format!("held the {} lock A#{} us until A#{} us before", r.name, us(lk[k + 3]), ago(lk[k + 2] + lk[k + 3])));
            }
        }
        if !any {
            s.push_str("; in the gap that core's last wait or hold of no lock ended");
        }
        if moved {
            s.push_str(" (the record was being rewritten as it was read)");
        }
    }
    let (h, wt) = (&SPAN_HOLD, &SPAN_WAIT);
    s.push_str(&alloc::format!("; the kernel lock since the arm: the longest hold A#{} us by {}", us(h[0].load(Ordering::Relaxed)), crate::devsched::what_text(h[2].load(Ordering::Relaxed), h[1].load(Ordering::Relaxed))));
    if wt[0].load(Ordering::Relaxed) != 0 {
        s.push_str(&alloc::format!(", the longest wait A#{} us on core A#{} behind {}", us(wt[0].load(Ordering::Relaxed)), wt[1].load(Ordering::Relaxed), crate::devsched::what_text(wt[3].load(Ordering::Relaxed), wt[2].load(Ordering::Relaxed))));
    } else {
        s.push_str(", no wait for it");
    }
    crate::flashlog::line(&s);
}
