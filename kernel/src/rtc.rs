//! The wall clock: the main PMIC's real-time clock (s2mpg14, its RTC block at I2C address G#02 behind ACPM; rtc-s2mpg14.c). Binary, 24-hour (the bootloader and Android leave it so: RTC_CTRL bit MODEL24), counting UTC as Android keeps it. A read pulses the update register's read bit (RUDR, bit 0: clear, 50 µs, set, 1 ms) so the counters are latched into SEC..YEAR (G#06-G#0C), then reads those seven.
//!
//! The kernel reads it at boot, and that read is Eagle time from its first line (owner, 2026-12-08: "we should have a kernel function that does the ET conversion on the spot up front and nothing ever sees it. Then we can apply our offsets by applying their conversion to ET as well."): `eagle_of` turns the RTC's civil date into Eagle seconds (since 1969-07-20 20:17:40 UTC) at the read, and no other count of the time exists after it.
//! The conversion is by a fixed offset from UTC's civil reading, a day always 86400 seconds, as vsf's own is: no leap-second table.
//!
//! The first read sets the time anchor (ferros_tz `anchor`; owner, 2026-12-08, on the divide every read made: "that / has to go"): the counter's value at the Eagle epoch, a multiplier and a shift, read by the kernel and by every process as one multiply's high half, no division and no syscall.
//! The RTC counts whole seconds and its reading is taken as it stands, so the anchor is at most a second behind the RTC's own time and never ahead of it.
//! No later read overwrites the time (owner, 2026-12-08: "clock drift is real so I'm not opposed to doing a continuous tracking adjustment but not a hard cut."): a check, due at a time drawn between one and two hours on, measures the published time against a reference and steers the rate (ferros_tz `Steer`, the owner's description there), each rate change an exact move of the anchor.
//! The sources are the witnesses' readings, each with its family and its own bound, handed in by the process that has one (`witness`: the modem's network time, a time typed on the development cable; ferros_sys `zone::reading`) and held until a check carries them to its instant (ferros_tz anchor `Held`). The clock is steered only when two or more families of them agree (anchor `agree`).
//! The RTC is no witness (anchor `Family::witness`): it is read and said at every check, and written from the agreement when it stands more than its own second from it (`stage`, `strike`; owner, 2026-12-13: "yes on the ferros writing to the hardware clock, that should be as close as we can get it").
//! An agreement too far off to slew sets the time whole, forward or back (owner, 2026-12-13: "time can be set as much as you want as long as the user has it set to sync. could be years off, but yes, trusted sources."), and with sync off (`SYNC`, the settings document's `clock_sync`) a check measures and moves nothing.
//! Every offset is added to Eagle seconds: the manual one, the zone's standard and legal ones, and the zone rule's next change (`NEXT`) is an Eagle second.

use core::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use ferros_tz::anchor::{self, Anchor, Rate};

/// Eagle time's oscillations in a second (vsf's, checked equal below).
const OPS: i64 = anchor::OSCILLATIONS_PER_SECOND as i64;
const _: () = assert!(anchor::OSCILLATIONS_PER_SECOND == vsf::OSCILLATIONS_PER_SECOND);

const RTC: u32 = 0x02;
const UPDATE: u32 = 0x01;
const SEC: u32 = 0x06;

/// The time anchor's three values, the kernel's own copy (ferros_tz anchor `AUX`, `BASE`, `MULTIPLIER`): written under the seqlock by this core's service loop, read by any core without a lock. All 0 until the RTC has been read.
static ANCHOR: [AtomicU64; anchor::VALUES] = [const { AtomicU64::new(0) }; anchor::VALUES];
/// The steering's state, the service loop's alone.
static mut STEER: Option<anchor::Steer> = None;
/// The counter value the next check is due at, 0 for none drawn yet.
static DUE: AtomicU64 = AtomicU64::new(0);
/// Whether the clock follows its witnesses (the settings document's `clock_sync`, absent = on): off, a check measures and says, and neither the rate, the time nor the RTC is moved.
pub static SYNC: AtomicBool = AtomicBool::new(true);
/// The witnesses' readings as last handed in, a slot a family (`SLOT_*`), under the kernel lock: written by SYS_ZONE op 8 and the cable's command, read by a check.
static mut HELD: [Option<anchor::Held<'static>>; SLOTS] = [None; SLOTS];
const SLOTS: usize = 4;
/// How long each held reading's own exchange took, in counter ticks, 0 for a source that only speaks (the carrier's broadcast): the round trip its bound was made from, kept beside `HELD` for the record.
static mut EXCHANGE: [u64; SLOTS] = [0; SLOTS];

/// One source at a check, for the record (`Sync`): whether it had a reading, the published time less its reading, its bound there, the reading's age and its exchange's length, all oscillations.
#[derive(Clone, Copy)]
pub struct Source {
    pub present: bool,
    pub offset: i64,
    pub bound: u64,
    pub age: u64,
    pub exchange: u64,
}

/// What a check came to.
pub const SYNC_NONE: u8 = 0;
pub const SYNC_HOLD: u8 = 1;
pub const SYNC_SLEW: u8 = 2;
pub const SYNC_SET: u8 = 3;
pub const SYNC_LONE: u8 = 4;
pub const SYNC_DISAGREE: u8 = 5;
pub const SYNC_NOTHING: u8 = 6;
pub const SYNC_OFF: u8 = 7;
/// The sources in a record, in this order: space, the carrier, a server, the fleet, then the RTC (measured, never a witness).
pub const SOURCES: usize = SLOTS + 1;

/// The clock's record (owner, 2026-12-14: "would be good to track and show the last time we had a trusted sync event and what sources those were, descrepencies, RTT, metadata and all that"): the last check, whatever it came to, and the last agreement of two or more families.
/// Of the check: when (Eagle oscillations, by the clock as it then stood), what it came to (`SYNC_*`), every source as it stood, the agreement's grain and how far a set moved the time.
/// Of the last agreement: when (by the clock after it), which families stood in it (a bit a source, `SOURCES` order) and when the RTC was last written from one. The agreement's two are kept across boots (the settings document's `clock_agreed`, `clock_agreed_by`); the rest is this boot's.
#[derive(Clone, Copy)]
pub struct Sync {
    pub checked: i64,
    pub verdict: u8,
    pub grain: u64,
    pub moved: i64,
    pub sources: [Source; SOURCES],
    pub agreed: i64,
    pub agreed_by: u8,
    pub rtc_written: i64,
}

const NO_SOURCE: Source = Source { present: false, offset: 0, bound: 0, age: 0, exchange: 0 };
static mut RECORD: Sync = Sync { checked: 0, verdict: SYNC_NONE, grain: 0, moved: 0, sources: [NO_SOURCE; SOURCES], agreed: 0, agreed_by: 0, rtc_written: 0 };

/// The record as it stands (any thread of the kernel; SYS_ZONE op 9 and `diag rtc`), under the kernel lock.
pub fn record_held() -> Sync {
    unsafe { *(&raw const RECORD) }
}
pub fn record() -> Sync {
    crate::process::with_lock(record_held)
}

/// The last agreement as the settings document kept it, at boot (settings.rs `apply`, the lock held or not as it says): when, and by which families.
pub fn load_agreed(agreed: i64, by: u8) {
    unsafe {
        let r = &mut *(&raw mut RECORD);
        // An agreement of this boot, made before the document was read, is the later one.
        if r.agreed == 0 {
            r.agreed = agreed;
            r.agreed_by = by;
        }
    }
}

/// The record's bytes for a process (ferros_sys `zone::Sync` reads them): little-endian, the check's `checked` i64, `verdict` u8 and `agreed_by` u8 and six bytes of zero, `grain` u64, `moved` i64, `agreed` i64, `rtc_written` i64, then a source at a time its `present` u8 and seven of zero, `offset` i64, `bound`, `age` and `exchange` u64.
pub const RECORD_LEN: usize = 48 + SOURCES * 40;
pub fn record_bytes() -> [u8; RECORD_LEN] {
    let r = record_held();
    let mut b = [0u8; RECORD_LEN];
    b[..8].copy_from_slice(&r.checked.to_le_bytes());
    b[8] = r.verdict;
    b[9] = r.agreed_by;
    b[16..24].copy_from_slice(&r.grain.to_le_bytes());
    b[24..32].copy_from_slice(&r.moved.to_le_bytes());
    b[32..40].copy_from_slice(&r.agreed.to_le_bytes());
    b[40..48].copy_from_slice(&r.rtc_written.to_le_bytes());
    for (s, c) in r.sources.iter().zip(b[48..].chunks_exact_mut(40)) {
        c[0] = s.present as u8;
        c[8..16].copy_from_slice(&s.offset.to_le_bytes());
        c[16..24].copy_from_slice(&s.bound.to_le_bytes());
        c[24..32].copy_from_slice(&s.age.to_le_bytes());
        c[32..40].copy_from_slice(&s.exchange.to_le_bytes());
    }
    b
}

/// The record in words (`diag rtc`): A# numbers, microseconds, and Eagle seconds for the instants.
pub fn record_words() -> alloc::string::String {
    let r = record();
    let micros = |osc: i128| osc * 1_000_000 / OPS as i128;
    let names = ["space", "the carrier", "a server", "the fleet", "the rtc"];
    let mut w = alloc::format!("clock sync {}; last check at Eagle second A#{}: {}", if SYNC.load(Ordering::Relaxed) { "on" } else { "off" }, r.checked / OPS, match r.verdict {
        SYNC_HOLD => "two families agreed, the clock inside what they share",
        SYNC_SLEW => "two families agreed, slewed",
        SYNC_SET => "two families agreed, the time set",
        SYNC_LONE => "one family alone, nothing moved",
        SYNC_DISAGREE => "the families disagreed, nothing moved",
        SYNC_NOTHING => "no witness had a reading",
        SYNC_OFF => "two families agreed, sync off, nothing moved",
        _ => "none yet this boot",
    });
    if r.verdict == SYNC_SET {
        w += &alloc::format!(" (moved {} A#{} µs)", if r.moved < 0 { "back" } else { "forward" }, micros(r.moved as i128).unsigned_abs());
    }
    if matches!(r.verdict, SYNC_HOLD | SYNC_SLEW | SYNC_SET | SYNC_OFF) {
        w += &alloc::format!(", what they share A#{} µs either side", micros(r.grain as i128));
    }
    w += "\n";
    for (name, s) in names.iter().zip(r.sources.iter()) {
        if s.present {
            w += &alloc::format!("  {name}: the clock was A#{} µs {} it, bound A#{} µs, the reading A#{} s old, its exchange A#{} µs\n", micros(s.offset as i128).unsigned_abs(), if s.offset < 0 { "behind" } else { "ahead of" }, micros(s.bound as i128), s.age / OPS as u64, micros(s.exchange as i128));
        } else {
            w += &alloc::format!("  {name}: no reading\n");
        }
    }
    let by: alloc::vec::Vec<&str> = names.iter().enumerate().filter(|(i, _)| r.agreed_by >> i & 1 != 0).map(|(_, n)| *n).collect();
    w += &match r.agreed {
        0 => alloc::string::String::from("last agreement: none kept\n"),
        t => alloc::format!("last agreement at Eagle second A#{}, by {}; the RTC last written at Eagle second A#{} (0: not this boot)\n", t / OPS, by.join(" and "), r.rtc_written / OPS),
    };
    w
}

/// Whether an agreement has stood this boot: until one has, a reading handed in brings the check to the next pass.
static AGREED: AtomicBool = AtomicBool::new(false);
/// The RTC's write, staged: the counter value its second begins at (0 for none), and the Eagle second written to its registers.
static STRIKE_AT: AtomicU64 = AtomicU64::new(0);
static STRIKE_SECOND: AtomicI64 = AtomicI64::new(0);
/// When the first read was last tried (cntpct), for its retry a minute on.
static TRIED: AtomicU64 = AtomicU64::new(0);
/// The local time zone, seconds east of UTC (the settings document's `tz`, settings.rs; absent = 0).
pub static TZ: AtomicI64 = AtomicI64::new(0);

/// A new manual offset (used when no zone is set, or its rule is not found): kept and handed to every process with the base.
pub fn set_tz(secs: i64) {
    TZ.store(secs, Ordering::Relaxed);
    crate::process::set_wall(packed());
}
/// The same with the kernel lock held (the store command runs under it).
pub fn set_tz_held(secs: i64) {
    TZ.store(secs, Ordering::Relaxed);
    crate::process::set_wall_held(packed());
}

/// The zone in effect (owner, 2026-11-10: "arabic needs to match wall clock with DST legal, dozenal stays"; "Proper zone too"): its IANA id as zone.rs chose it, its rule once read from zone.rs's table (the `zones` document, tools/tzvsf), and whether that read is still to do (`resolve_zone`, from the service loop).
static mut ZONE_ID: ([u8; 64], usize) = ([0; 64], 0);
static mut RULE: Option<ferros_tz::Rule> = None;
static ZONE_PENDING: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
/// The next instant (Eagle seconds) the legal offset changes, 0 for none: the deadline `poll` acts on.
static NEXT: AtomicI64 = AtomicI64::new(0);

/// The zone's id as set, empty for none.
pub fn zone_id() -> &'static [u8] {
    unsafe {
        let z = &*(&raw const ZONE_ID);
        &z.0[..z.1]
    }
}

/// The zone in effect set by its id (zone.rs `apply`; empty: none, the fixed offset): kept, and its rule read at the service loop's next pass. An id longer than the slot is not a zone tzdata has (the longest is 30 bytes).
pub fn set_zone(id: &[u8]) -> bool {
    // WHY the bounds: the slot holds 64 bytes, and the id reaches here from the settings document and the processes (zone.rs checks it the same way first).
    if id.len() > 64 || !id.iter().all(|&b| b.is_ascii_graphic()) {
        return false;
    }
    unsafe {
        let z = &mut *(&raw mut ZONE_ID);
        z.0[..id.len()].copy_from_slice(id);
        z.1 = id.len();
        RULE = None;
    }
    ZONE_PENDING.store(true, Ordering::Release);
    true
}

/// The anchor as it stands and the counter read with it; None until the RTC has been read. Any core, no lock (the seqlock's read).
pub fn anchor_now() -> Option<(Anchor, u64)> {
    anchor::read(|i| ANCHOR[i].load(Ordering::Relaxed), crate::platform::cntpct)
}

/// The anchor's three values as they stand, for a new process's grants page (process.rs): all 0 until the RTC has been read.
pub fn anchor_values() -> Option<(Anchor, u32)> {
    let (a, _) = anchor_now()?;
    // The generation the kernel's copy carries: a new process's copy starts at the same one.
    Some((a, anchor::generation(ANCHOR[anchor::AUX].load(Ordering::Relaxed))))
}

/// Eagle time now, in oscillations; None until the RTC has been read. The kernel's read: the anchor's values, the counter, one multiply's high half.
pub fn eagle_now() -> Option<i64> {
    anchor_now().map(|(a, t)| a.at(t))
}

/// Eagle time at counter value `tick` of this boot, before the clock was read as well as after (the anchor's line runs both ways); None until the RTC has been read.
pub fn eagle_at(tick: u64) -> Option<i64> {
    anchor_now().map(|(a, _)| a.at(tick))
}

/// Eagle seconds now; None until the RTC has been read. The division is by a constant, which the compiler makes a multiply.
pub fn eagle_seconds() -> Option<i64> {
    eagle_now().map(|t| t / OPS)
}

/// A new anchor published: the kernel's copy under the seqlock, with this core's interrupts masked across the write (a handler here that stamped a log line while the generation was odd would wait on it for ever), then every process's copy.
fn publish(a: &Anchor, processes: bool) {
    let generation = anchor::next_generation(ANCHOR[anchor::AUX].load(Ordering::Relaxed));
    let daif: u64;
    unsafe { core::arch::asm!("mrs {}, daif", "msr daifset, #2", out(reg) daif) };
    anchor::write(|i, v| ANCHOR[i].store(v, Ordering::Relaxed), a, generation);
    unsafe { core::arch::asm!("msr daif, {}", in(reg) daif) };
    if processes {
        crate::process::set_anchor(a, generation);
    }
}

/// The two offsets in the processes' one wall slot (preferences bytes 24-31; the page has no room for another: the ihi follows at 32): the standard offset in the low 32 bits, the legal one (daylight time while in effect) in the high 32, each seconds east of UTC. With no zone's rule, both are the manual offset. Sets `NEXT` to the legal offset's next change.
fn packed() -> i64 {
    let (s, l) = match (unsafe { RULE }, eagle_seconds()) {
        (Some(r), Some(t)) => {
            let n = r.at(t);
            NEXT.store(n.next.unwrap_or(0), Ordering::Relaxed);
            (n.standard, n.legal)
        }
        _ => {
            NEXT.store(0, Ordering::Relaxed);
            let z = TZ.load(Ordering::Relaxed) as i32;
            (z, z)
        }
    };
    (s as u32 as u64 | (l as u32 as u64) << 32) as i64
}

/// The zone's rule read again at the next pass (zone.rs read the `zones` document anew).
pub fn zone_again() {
    ZONE_PENDING.store(true, Ordering::Release);
}

/// From the service loop, after zone.rs's step: a zone set and not yet read gets its rule from the zones table (zone.rs, the vault's `zones` document), and every process its offsets. No zone: the fixed offset.
pub fn resolve_zone() {
    if !ZONE_PENDING.swap(false, Ordering::AcqRel) {
        return;
    }
    let id = zone_id();
    let rule = crate::zone::rule_of(id);
    unsafe { RULE = rule };
    if !id.is_empty() {
        crate::flashlog::line(&alloc::format!("zone {}: {}", core::str::from_utf8(id).unwrap_or("?"), match (crate::zone::table_read(), rule.is_some()) {
            (_, true) => "its rule read",
            (true, false) => "not in the zones document; the fixed offset stands",
            (false, false) => "no zones document read; the fixed offset stands",
        }));
    }
    crate::process::set_wall(packed());
}

/// The RTC's fields: (year, month 1-12, day 1-31, hour, minute, second).
pub fn read() -> Result<(u32, u32, u32, u32, u32, u32), u32> {
    let m = crate::acpm::MAIN;
    let upd = crate::acpm::read(m, RTC, UPDATE)?;
    crate::acpm::write(m, RTC, UPDATE, upd & !1)?;
    spin_us(50);
    crate::acpm::write(m, RTC, UPDATE, upd | 1)?;
    spin_us(1000);
    let mut t = [0u32; 7];
    for (i, v) in t.iter_mut().enumerate() {
        *v = crate::acpm::read(m, RTC, SEC + i as u32)? as u32;
    }
    // SEC, MIN, HOUR, WEEK (a one-hot day of the week), DAY, MON, YEAR (since 2000).
    Ok((2000 + (t[6] & 0x7F), t[5] & 0x0F, t[4] & 0x1F, t[2] & 0x1F, t[1] & 0x7F, t[0] & 0x7F))
}

fn spin_us(us: u64) {
    let f = crate::platform::cntfrq();
    let t = crate::platform::cntpct();
    while crate::platform::cntpct().wrapping_sub(t) < us * f / 1_000_000 {
        core::hint::spin_loop();
    }
}

/// The RTC's civil reading (UTC) as Eagle seconds: the kernel's one conversion from a calendar, made at the read, so nothing after it sees any other count (ferros_tz `eagle_from_civil`, tested on the host).
pub fn eagle_of((y, mo, d, h, mi, s): (u32, u32, u32, u32, u32, u32)) -> i64 {
    ferros_tz::eagle_from_civil(y as i64, mo, d, h, mi, s)
}

/// The RTC's reading now as Eagle seconds.
fn rtc_seconds() -> Result<i64, u32> {
    let (y, mo, d, h, mi, s) = read()?;
    // WHY the bounds: the fields come from a chip over a bus; a month of 0 or an hour of 31 is a failed read, not a date.
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || s > 59 {
        return Err(u32::MAX);
    }
    Ok(eagle_of((y, mo, d, h, mi, s)))
}

/// A witness's reading handed in (process.rs SYS_ZONE op 8, by the process's name; service.rs `diag "rtc witness"`), with the kernel lock held: Eagle oscillations `time`, true at counter `tick`, within `bound` either side by the source's own account; `exchange` is how long its own question and answer took in counter ticks, 0 for a source that only speaks, kept for the record.
/// Kept in its family's slot, the latest replacing the one before. Until an agreement has stood this boot the check is brought to the service loop's next pass: the reading's arrival is the event, not a wait.
pub fn witness_held(family: anchor::Family, name: &'static str, time: i64, bound: u64, tick: u64, exchange: u64) -> bool {
    let slot = match family {
        anchor::Family::Space => 0,
        anchor::Family::Carrier => 1,
        anchor::Family::Network => 2,
        anchor::Family::Fleet => 3,
        // The local clock is read by the kernel and is no witness.
        anchor::Family::LocalClock => return false,
    };
    let now = crate::platform::cntpct();
    // WHY the bounds: the tick and the bound are a process's. A tick ahead of the counter is no instant that has been, and a bound of 0 claims a certainty no source has (it would also make the agreement's grain 0, which the steering reads as exact).
    if tick > now || bound == 0 {
        return false;
    }
    unsafe {
        (*(&raw mut HELD))[slot] = Some(anchor::Held { family, name, time, bound, tick });
        (*(&raw mut EXCHANGE))[slot] = exchange;
    }
    if !AGREED.load(Ordering::Relaxed) && anchor_now().is_some() {
        DUE.store(now, Ordering::Relaxed);
    }
    true
}

/// The same from the service loop, which does not hold the lock.
pub fn witness(family: anchor::Family, name: &'static str, time: i64, bound: u64, tick: u64, exchange: u64) -> bool {
    crate::process::with_lock(|| witness_held(family, name, time, bound, tick, exchange))
}

/// The RTC's seven registers for Eagle second `eagle` written, not yet taken by the chip (rtc-s2mpg14.c `s2m_tm_to_data`): the second, minute, hour (bit 6 set from noon, as the vendor writes it in 24-hour mode), a one-hot weekday (bit 0 Sunday), the day, the month and the year since 2000.
fn stage(eagle: i64) -> Result<(), u32> {
    let c = ferros_tz::civil_from_eagle(eagle, 0);
    // WHY the bound: the chip's year is seven bits from 2000; an agreement on a date outside 2000 to 2127 cannot be written to it, and is said.
    if !(2000..2128).contains(&c.year) {
        return Err(u32::MAX);
    }
    let hour = c.hour | if c.hour >= 12 { 1 << 6 } else { 0 };
    // ferros_tz counts the weekday 0 Monday to 6 Sunday; the chip's bit 0 is Sunday.
    let weekday = 1u32 << ((c.weekday + 1) % 7);
    for (i, v) in [c.second, c.minute, hour, weekday, c.day, c.month, (c.year - 2000) as u32].into_iter().enumerate() {
        crate::acpm::write(crate::acpm::MAIN, RTC, SEC + i as u32, v as u8)?;
    }
    Ok(())
}

/// The staged registers taken by the chip now: the update register's write bit pulsed (WUDR, bit 1: clear, 50 µs, set, 1 ms; rtc-s2mpg14.c `s2m_rtc_update`).
fn strike() -> Result<(), u32> {
    let m = crate::acpm::MAIN;
    let upd = crate::acpm::read(m, RTC, UPDATE)?;
    crate::acpm::write(m, RTC, UPDATE, upd & !2)?;
    spin_us(50);
    crate::acpm::write(m, RTC, UPDATE, upd | 2)?;
    spin_us(1000);
    Ok(())
}

/// How long before its second the RTC's write is taken up by a pass of the service loop, which then spins to the second: the loop's own longest sleep (idle.rs, a quarter second dark and alone), so no pass can step over it.
fn lead() -> u64 {
    crate::platform::cntfrq() >> crate::idle::TICK_SHIFT
}

/// The RTC set from the published clock, which an agreement has just steered or set: the registers written for a second at least `lead` on, and `poll` pulses the write bit as that second begins, so the chip's count starts on the second as near as a register write is quick.
fn stage_rtc() {
    let Some((a, now)) = anchor_now() else { return };
    let f = crate::platform::cntfrq();
    let published = a.at(now);
    // The second after the one that holds now + lead + the registers' own writing time (seven calls, a few ms; a quarter second is taken for them, the pass's own budget).
    let ahead = a.at(now.wrapping_add(lead() + (f >> 2)));
    let second = ahead.div_euclid(OPS) + 1;
    // The counter at that second, by the nominal rate: under half a second away at most two, so the rate's error is nanoseconds.
    let ticks = ((second * OPS - published) as u128 * f as u128 / OPS as u128) as u64;
    match stage(second) {
        Ok(()) => {
            STRIKE_SECOND.store(second, Ordering::Relaxed);
            // Never 0, which says nothing is staged.
            STRIKE_AT.store(now.wrapping_add(ticks) | 1, Ordering::Relaxed);
        }
        Err(e) => crate::flashlog::line(&alloc::format!("clock: the RTC's registers were not written (G#{e:X}): its time stands")),
    }
}

/// The ticks to the next check: drawn evenly between one and two hours (the owner, 2026-12-08: "we check in an hour or two, random between those of course so we don't spike traffic").
/// WHY a deadline at all: it is the one the owner asked for, a real instant on the counter the service loop compares against, not a poll of anything.
fn period() -> u64 {
    let hour = 3600 * crate::platform::cntfrq();
    let mut word = [0u64; 1];
    // The firmware's generator, and the counter with it (a draw that failed leaves the counter's own low bits, which spread the checks as well).
    let _ = crate::kohi::trng_words(&mut word);
    hour + (word[0] ^ crate::platform::cntpct()) % hour
}

/// The boot's read before the vault opens (main.rs), telling no process: the RTC read and the anchor set from it, so the vault's commits and documents carry the real Eagle time from the first (kvault `now`, settings.rs `eagle_now`). Returns the Eagle second read.
/// With the anchor already set it sets nothing: the reading is only returned.
pub fn sync_early() -> Result<i64, u32> {
    let eagle = rtc_seconds()?;
    if anchor_now().is_none() {
        let rate = Rate::nominal(crate::platform::cntfrq());
        // A counter too slow for the anchor's fields is a board this kernel was not built for: loud, at boot.
        assert!(rate.holds(), "the counter is too slow for the time anchor");
        unsafe { STEER = Some(anchor::Steer::new(rate)) };
        // The RTC's year is 2000 or later, so the time set is positive.
        publish(&Anchor::set(eagle * OPS, crate::platform::cntpct(), rate), false);
    }
    Ok(eagle)
}

/// The service's read at its start, and `diag rtc`'s: the anchor set if the boot's read failed, and every process told it and the zone's offsets. Returns the Eagle second the RTC read.
pub fn sync() -> Result<i64, u32> {
    let was = anchor_now().is_some();
    let eagle = sync_early()?;
    if let (false, Some((a, generation))) = (was, anchor_values()) {
        crate::process::set_anchor(&a, generation);
    }
    crate::process::set_wall(packed());
    Ok(eagle)
}

/// A check: the RTC read and every witness's held reading carried to the check's instant, each one's distance from the published time said in the log, and the witnesses judged (ferros_tz anchor `agree`, `Steer`). Two or more families agreeing, with sync on: inside what they share nothing is caught up, a small offset is slewed away by the next check, one too large to slew sets the time whole; and the RTC is written when it stands more than its second from the agreement. Otherwise any catch-up is dropped and the clock runs at the estimate. The next check drawn.
fn check(now: u64) {
    let Some(steer) = (unsafe { (*(&raw mut STEER)).as_mut() }) else { return };
    let next = period();
    DUE.store(now.wrapping_add(next), Ordering::Relaxed);
    let Some((a, _)) = anchor_now() else { return };
    let rtc = rtc_seconds();
    let (held, exchange) = crate::process::with_lock(|| unsafe { (*(&raw const HELD), *(&raw const EXCHANGE)) });
    // The counter after the RTC was read: its reading is of the instant that had come by then, and the witnesses' are carried to it.
    let at = crate::platform::cntpct();
    let published = a.at(at);
    let mut read = alloc::vec::Vec::new();
    for h in held.iter().flatten() {
        read.push(h.at(at, steer.nominal));
    }
    let micros = |osc: i128| osc * 1_000_000 / OPS as i128;
    let mut said = alloc::string::String::from("clock check:");
    let tell = |said: &mut alloc::string::String, name: &str, time: i64, bound: u64| {
        let offset = (published - time) as i128;
        *said += &alloc::format!(" {} says the published time is A#{} µs {} it (bound A#{} µs);", name, micros(offset).unsigned_abs(), if offset < 0 { "behind" } else { "ahead of" }, micros(bound as i128));
    };
    match rtc {
        Ok(t) => tell(&mut said, "rtc", t * OPS, OPS as u64),
        Err(e) => said += &alloc::format!(" the rtc was not read (G#{e:X});"),
    }
    for r in &read {
        tell(&mut said, r.name, r.time, r.bound);
    }
    // The record's sources: each witness in its slot, the RTC last.
    let f = crate::platform::cntfrq();
    let osc = |ticks: u64| (ticks as u128 * OPS as u128 / f as u128) as u64;
    let mut sources = [NO_SOURCE; SOURCES];
    for (i, h) in held.iter().enumerate() {
        if let Some(h) = h {
            let r = h.at(at, steer.nominal);
            sources[i] = Source { present: true, offset: published - r.time, bound: r.bound, age: osc(at.wrapping_sub(h.tick)), exchange: osc(exchange[i]) };
        }
    }
    if let Ok(t) = rtc {
        sources[SLOTS] = Source { present: true, offset: published - t * OPS, bound: OPS as u64, age: 0, exchange: 0 };
    }
    let by = sources.iter().take(SLOTS).enumerate().fold(0u8, |m, (i, s)| m | (s.present as u8) << i);
    let sync = SYNC.load(Ordering::Relaxed);
    let (mut set, mut stood) = (None, false);
    let (mut code, mut shared) = (SYNC_NOTHING, 0u64);
    let (rate, verdict) = match anchor::agree(&read) {
        anchor::Agreement::Agreed { grain, .. } if !sync => {
            (code, shared) = (SYNC_OFF, grain);
            (steer.missed(), "two families agree, and sync is off: nothing moved")
        }
        anchor::Agreement::Agreed { reference, grain } => {
            AGREED.store(true, Ordering::Relaxed);
            stood = true;
            shared = grain;
            match steer.check(at, published, published - reference, grain, next) {
                (rate, anchor::Verdict::Hold) => {
                    code = SYNC_HOLD;
                    (rate, "two families agree and the clock is inside what they share: nothing to catch up")
                }
                (rate, anchor::Verdict::Slew) => {
                    code = SYNC_SLEW;
                    (rate, "two families agree: slewed to what they share by the next check")
                }
                (rate, anchor::Verdict::TooLarge) => {
                    code = SYNC_SET;
                    set = Some(reference);
                    (rate, "two families agree, too far off to slew: the time is set to what they share")
                }
            }
        }
        anchor::Agreement::Lone => {
            code = SYNC_LONE;
            (steer.missed(), "one family alone: nothing steered")
        }
        anchor::Agreement::Disagree => {
            code = SYNC_DISAGREE;
            (steer.missed(), "the families disagree: nothing steered")
        }
        anchor::Agreement::None => (steer.missed(), "no witness has a reading: nothing steered"),
    };
    // The rate against nominal, in parts in 2^40, so a log shows what the steering did.
    let off = (rate.multiplier as i128 - steer.nominal.multiplier as i128) * (1 << 40) / steer.nominal.multiplier as i128;
    crate::flashlog::line(&alloc::format!("{said} {verdict}; the rate {} nominal by A#{} parts in 2^40; the next check in A#{} s", if off < 0 { "under" } else { "over" }, off.unsigned_abs(), next / crate::platform::cntfrq()));
    let agreed = match set {
        Some(reference) => {
            // The set: the anchor moved so that the counter at the check reads the reference, at the estimate's rate; the line before it carries the old time, the line after the new.
            publish(&Anchor::set(reference, at, rate), true);
            steer.set();
            crate::process::set_wall(packed());
            let moved = (reference - published) as i128;
            crate::flashlog::line(&alloc::format!("clock set: moved {} by A#{} µs", if moved < 0 { "back" } else { "forward" }, micros(moved).unsigned_abs()));
            true
        }
        None => {
            if rate != a.rate {
                publish(&a.with_rate(crate::platform::cntpct(), rate), true);
            }
            stood
        }
    };
    // The record: this check whole, and, where an agreement stood, when (by the clock after it) and by whom. The agreement's two go to the settings document, so the time of the last trusted sync is there after a restart: one small write an agreement, an hour or two apart.
    let moved = set.map_or(0, |reference| reference - published);
    let after = eagle_now().unwrap_or(published);
    crate::process::with_lock(|| unsafe {
        let r = &mut *(&raw mut RECORD);
        (r.checked, r.verdict, r.grain, r.moved, r.sources) = (published, code, shared, moved, sources);
        if agreed {
            (r.agreed, r.agreed_by) = (after, by);
        }
    });
    if agreed {
        crate::service::keep_settings_now();
    }
    // The RTC written from the clock the agreement now stands behind: only when its reading is more than its own second from the published time as it now is (a write every check would be a write for nothing), or it could not be read as a date.
    if agreed {
        let now_s = eagle_seconds().unwrap_or(0);
        if rtc.map_or(true, |t| (t - now_s).unsigned_abs() > 1) {
            stage_rtc();
        }
    }
}

/// The check brought to the service loop's next pass (`diag "rtc check"`).
pub fn check_now() {
    DUE.store(crate::platform::cntpct(), Ordering::Relaxed);
}

/// Where in the published second the RTC's own second turns (`diag "rtc edge"`): the RTC read until its second changes, two seconds at most, and the published time at the read that first saw the change, with the reads' own spacing as the measurement's grain. A measurement for the bench: it holds the service loop while it watches.
pub fn edge() -> alloc::string::String {
    let f = crate::platform::cntfrq();
    let t0 = crate::platform::cntpct();
    let (mut first, mut before) = (None, t0);
    while crate::platform::cntpct().wrapping_sub(t0) < 2 * f {
        let Ok(s) = rtc_seconds() else { return "rtc edge: the RTC was not read\n".into() };
        let after = crate::platform::cntpct();
        match first {
            None => first = Some(s),
            Some(was) if s != was => {
                let Some(e) = eagle_at(after) else { break };
                let micros = |ticks: u64| ticks as u128 * 1_000_000 / f as u128;
                return alloc::format!("rtc edge: the RTC turned to Eagle second A#{s} when the published time was A#{}.A#{:06} s, seen within A#{} µs (the reads' spacing)\n", e.div_euclid(OPS), e.rem_euclid(OPS) as i128 * 1_000_000 / OPS as i128, micros(after.wrapping_sub(before)));
            }
            _ => {}
        }
        before = after;
    }
    "rtc edge: no turn seen in two seconds\n".into()
}

/// From the service loop: the first read until it succeeds (tried again a minute on), the zone's next change (a known instant, not a poll of anything), and the check when it is due.
pub fn poll() {
    let (f, now) = (crate::platform::cntfrq(), crate::platform::cntpct());
    if anchor_now().is_none() {
        let tried = TRIED.load(Ordering::Relaxed);
        if tried == 0 || now.wrapping_sub(tried) > 60 * f {
            // Never 0, which says no try was made.
            TRIED.store(now | 1, Ordering::Relaxed);
            let _ = sync();
        }
        return;
    }
    let strike_at = STRIKE_AT.load(Ordering::Relaxed);
    // WHY the signed difference: counter values, compared modulo 2^64. Within the lead of the staged second: this pass spins to it (a quarter second at most, once a write, and a write only when the RTC stood off the agreement) and the chip takes the registers there.
    if strike_at != 0 && now.wrapping_add(lead()).wrapping_sub(strike_at) as i64 >= 0 {
        STRIKE_AT.store(0, Ordering::Relaxed);
        let late = now.wrapping_sub(strike_at) as i64;
        if late > 0 {
            // A pass came after the second (the loop was held longer than its longest sleep): the registers say a second that has gone, so they are written again for one ahead.
            crate::flashlog::line(&alloc::format!("clock: the RTC's second was missed by A#{} µs; staged again", late as u128 * 1_000_000 / f as u128));
            stage_rtc();
        } else {
            while (crate::platform::cntpct().wrapping_sub(strike_at) as i64) < 0 {
                core::hint::spin_loop();
            }
            match strike() {
                Ok(()) => {
                    let second = STRIKE_SECOND.load(Ordering::Relaxed);
                    crate::process::with_lock(|| unsafe { (*(&raw mut RECORD)).rtc_written = second * OPS });
                    crate::flashlog::line(&alloc::format!("clock: the RTC written, Eagle second A#{second} taken at its start"));
                }
                Err(e) => crate::flashlog::line(&alloc::format!("clock: the RTC's write was not taken (G#{e:X})")),
            }
        }
    }
    let next = NEXT.load(Ordering::Relaxed);
    if next != 0 && eagle_seconds().is_some_and(|t| t >= next) {
        crate::process::set_wall(packed());
    }
    match DUE.load(Ordering::Relaxed) {
        0 => DUE.store(now.wrapping_add(period()), Ordering::Relaxed),
        // WHY the signed difference: the two are counter values, compared modulo 2^64; the check is due once the counter has passed it.
        due if now.wrapping_sub(due) as i64 >= 0 => check(now),
        _ => {}
    }
}
