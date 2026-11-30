//! java.util's Date, TimeZone and Calendar and java.text's SimpleDateFormat and DateFormat as Keep's launch reaches them (docs/APK.md "Dates"): Java's API counts milliseconds from 1970 (System.currentTimeMillis's), handed to the app and never stored by ferros.
//! The default zone is the device's (its clock page's: the zone the cellular network or the person set): ferros hands a process its standard and legal offsets (ferros_sys `zone_offsets`), not the zone's name or rules, so `TimeZone.getDefault` is a zone named as Java names an offset-only one (`GMT-08:00`, the standard offset) whose offset now is the legal one; an instant in the other half of a daylight year is told today's offset, which differs by the daylight hour (open: the zone's rule to the kist).
//! `getTimeZone` answers UTC and GMT, the custom `GMT±hh:mm` form, and GMT for any other ID (Java's answer for an ID it does not know).
//! The calendar is the proleptic Gregorian one, so a date before 1582-10-15 is not Java's Julian one; the names are English (the library's one locale for text, docs/APK.md "Resources").

use crate::object::{self, set_word, word};
use crate::{Ret, abi, jstring};
use alloc::string::String;
use alloc::vec::Vec;

/// Milliseconds in a second, a minute, an hour and a day (the civil calendar's units, which Java's API fixes; no leap seconds in Java's count).
const SECOND: i64 = 1000;
const MINUTE: i64 = 60 * SECOND;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

/// The days from 1970-01-01 of a civil date (Howard Hinnant's `days_from_civil`, the proleptic Gregorian calendar, month 1 to 12).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}
/// The civil date of a day count from 1970-01-01 (Hinnant's `civil_from_days`): (year, month 1 to 12, day 1 to 31).
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}
fn is_leap(y: i64) -> bool {
    y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)
}
fn month_length(y: i64, m: i64) -> i64 {
    match m {
        2 => 28 + is_leap(y) as i64,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// A moment's civil fields: year, month (1 to 12), day, hour, minute, second, millisecond, day of the week (Java's: 1 Sunday to 7 Saturday), day of the year (from 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Civil {
    y: i64,
    mo: i64,
    d: i64,
    h: i64,
    mi: i64,
    s: i64,
    ms: i64,
    dow: i64,
    doy: i64,
}
fn civil(millis: i64) -> Civil {
    let days = millis.div_euclid(DAY);
    let rest = millis.rem_euclid(DAY);
    let (y, mo, d) = civil_from_days(days);
    // 1970-01-01 was a Thursday, Java's 5.
    let dow = (days + 4).rem_euclid(7) + 1;
    let doy = days - days_from_civil(y, 1, 1) + 1;
    Civil { y, mo, d, h: rest / HOUR, mi: rest % HOUR / MINUTE, s: rest % MINUTE / SECOND, ms: rest % SECOND, dow, doy }
}
/// The moment of civil fields, each taken leniently as Java's lenient calendar takes it (a month past 12 rolls into the next year, a day past the month's end into the next month, and so on).
fn moment(y: i64, mo: i64, d: i64, h: i64, mi: i64, s: i64, ms: i64) -> i64 {
    let months = y * 12 + (mo - 1);
    let (y, m) = (months.div_euclid(12), months.rem_euclid(12) + 1);
    (days_from_civil(y, m, 1) + d - 1) * DAY + h * HOUR + mi * MINUTE + s * SECOND + ms
}

// ---- Date ----

/// `Date`'s area: word 0 its milliseconds.
const MILLIS: usize = 0;
/// `Date.<init>()V` (now), `<init>(J)V`, `getTime()J`, `setTime(J)V`, `compareTo(Ljava/util/Date;)I` (and the bridge's Object form), `before`, `after`, `equals`.
pub unsafe fn date_init(this: i64) -> i64 {
    unsafe { set_word(this, MILLIS, crate::jlang::current_time_millis().value) };
    0
}
pub unsafe fn date_init_millis(this: i64, ms: i64) -> i64 {
    unsafe { set_word(this, MILLIS, ms) };
    0
}
pub unsafe fn date_get_time(this: i64) -> Ret {
    Ret::of(unsafe { word(this, MILLIS) })
}
pub unsafe fn date_set_time(this: i64, ms: i64) -> i64 {
    unsafe { set_word(this, MILLIS, ms) };
    0
}
pub unsafe fn date_compare_to(this: i64, other: i64) -> Ret {
    if other == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    Ret::of(unsafe { word(this, MILLIS).cmp(&word(other, MILLIS)) } as i64)
}
pub unsafe fn date_before(this: i64, other: i64) -> Ret {
    let r = unsafe { date_compare_to(this, other) };
    if r.thrown != 0 { r } else { Ret::of((r.value < 0) as i64) }
}
pub unsafe fn date_after(this: i64, other: i64) -> Ret {
    let r = unsafe { date_compare_to(this, other) };
    if r.thrown != 0 { r } else { Ret::of((r.value > 0) as i64) }
}
fn new_date(ms: i64) -> i64 {
    let d = object::new(object::id_named("java.util.Date"));
    unsafe { set_word(d, MILLIS, ms) };
    d
}

// ---- TimeZone ----

/// `TimeZone`'s area: word 0 its ID (a string object, kept by the library: every zone is made once and rooted), word 1 its standard offset and word 2 its offset now (milliseconds east of UTC).
const ZONE_ID: usize = 0;
const ZONE_RAW: usize = 1;
const ZONE_NOW: usize = 2;
/// The device's zone offsets, standard and legal (milliseconds east of UTC).
#[cfg(target_os = "none")]
fn device_offsets() -> (i64, i64) {
    let (standard, legal) = ferros_sys::zone_offsets();
    (standard * SECOND, legal * SECOND)
}
#[cfg(not(target_os = "none"))]
fn device_offsets() -> (i64, i64) {
    (0, 0)
}
/// Java's name for a zone known by its offset alone: `GMT`, or `GMT+hh:mm`.
fn offset_id(ms: i64) -> String {
    if ms == 0 {
        return String::from("GMT");
    }
    let m = ms.abs() / MINUTE;
    alloc::format!("GMT{}{:02}:{:02}", if ms < 0 { '-' } else { '+' }, m / 60, m % 60)
}
/// A custom ID's offset (`GMT+hh:mm`, `GMT+hhmm`, `GMT+h`), as Java reads one.
fn parse_offset_id(id: &str) -> Option<i64> {
    let rest = id.strip_prefix("GMT")?;
    let (sign, digits) = match rest.as_bytes().first()? {
        b'+' => (1, &rest[1..]),
        b'-' => (-1, &rest[1..]),
        _ => return None,
    };
    let (h, m) = match digits.split_once(':') {
        Some((h, m)) => (h.parse::<i64>().ok()?, m.parse::<i64>().ok()?),
        None if digits.len() > 2 => (digits[..digits.len() - 2].parse().ok()?, digits[digits.len() - 2..].parse().ok()?),
        None => (digits.parse().ok()?, 0),
    };
    (h <= 23 && m <= 59).then_some(sign * (h * HOUR + m * MINUTE))
}
/// The zones made, by ID, each kept for the process.
static mut ZONES: Vec<(String, i64)> = Vec::new();
/// The zone of ID `id` with offsets `raw` and `now`, made once.
fn zone(id: &str, raw: i64, now: i64) -> i64 {
    let list = unsafe { &mut *core::ptr::addr_of_mut!(ZONES) };
    if let Some(&(_, z)) = list.iter().find(|(x, _)| x == id) {
        return z;
    }
    let z = object::new(object::id_named("java.util.TimeZone"));
    let s = jstring::from_str(id);
    object::keep(s);
    unsafe {
        set_word(z, ZONE_ID, s);
        set_word(z, ZONE_RAW, raw);
        set_word(z, ZONE_NOW, now);
    }
    object::keep(z);
    list.push((String::from(id), z));
    z
}
/// The device's zone (see the module's note).
fn default_zone() -> i64 {
    let (raw, now) = device_offsets();
    zone(&offset_id(raw), raw, now)
}
/// `TimeZone.getDefault()…`: the device's.
pub fn zone_get_default() -> Ret {
    Ret::of(default_zone())
}
/// `TimeZone.getTimeZone(Ljava/lang/String;)…`: UTC's and GMT's names, a custom offset, and GMT for any other (Java's answer for an ID it does not know).
pub unsafe fn zone_get_time_zone(id: i64) -> Ret {
    if id == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    let s = unsafe { jstring::to_rust(id) };
    let z = match s.as_str() {
        "UTC" | "GMT" | "Etc/UTC" | "Etc/GMT" | "Universal" | "Zulu" => zone(&s, 0, 0),
        _ => match parse_offset_id(&s) {
            Some(off) => zone(&offset_id(off), off, off),
            None => zone("GMT", 0, 0),
        },
    };
    Ret::of(z)
}
/// `TimeZone.getAvailableIDs()[Ljava/lang/String;`: the IDs ferros has rules for.
pub fn zone_get_available_ids() -> Ret {
    let ids = ["Etc/GMT", "Etc/UTC", "GMT", "UTC", "Universal", "Zulu"];
    let a = object::new_array(object::id_named("[Ljava.lang.String;"), ids.len(), 8);
    for (k, id) in ids.iter().enumerate() {
        unsafe { set_word(a, 1 + k, jstring::from_str(id)) };
    }
    Ret::of(a)
}
/// `TimeZone.getID()Ljava/lang/String;`, `getRawOffset()I`, `getOffset(J)I` (the offset now, see the module's note), `hasSameRules(…)Z` (the same offsets), `useDaylightTime()Z` and `inDaylightTime(Ljava/util/Date;)Z` (whether the offset now is not the standard one).
pub unsafe fn zone_get_id(this: i64) -> Ret {
    Ret::of(unsafe { word(this, ZONE_ID) })
}
pub unsafe fn zone_offset(this: i64) -> Ret {
    Ret::of(unsafe { word(this, ZONE_RAW) })
}
pub unsafe fn zone_offset_at(this: i64, _ms: i64) -> Ret {
    Ret::of(unsafe { word(this, ZONE_NOW) })
}
pub unsafe fn zone_has_same_rules(this: i64, other: i64) -> Ret {
    Ret::of((other != 0 && unsafe { word(this, ZONE_RAW) == word(other, ZONE_RAW) && word(this, ZONE_NOW) == word(other, ZONE_NOW) }) as i64)
}
pub unsafe fn zone_no_daylight(this: i64) -> Ret {
    Ret::of((unsafe { word(this, ZONE_RAW) != word(this, ZONE_NOW) }) as i64)
}
pub unsafe fn zone_in_daylight(this: i64, _date: i64) -> Ret {
    unsafe { zone_no_daylight(this) }
}

// ---- Calendar ----

/// `Calendar`'s area: word 0 its milliseconds, word 1 whether `clear()` left its fields unset, word 2 its first day of the week (0 for Java's default, Sunday).
const C_MILLIS: usize = 0;
const C_CLEARED: usize = 1;
const C_FIRST_DAY: usize = 2;
/// Word 3 its zone (a TimeZone of the library's, kept for the process), whose offset now turns its milliseconds into local time.
const C_ZONE: usize = 3;
/// A calendar's local time (its milliseconds plus its zone's offset), and its milliseconds set from a local time.
unsafe fn offset_of(c: i64) -> i64 {
    let z = unsafe { word(c, C_ZONE) };
    let z = if z == 0 { default_zone() } else { z };
    unsafe { word(z, ZONE_NOW) }
}
unsafe fn local(c: i64) -> i64 {
    unsafe { word(c, C_MILLIS) + offset_of(c) }
}
unsafe fn set_local(c: i64, l: i64) -> i64 {
    unsafe { calendar_set_millis(c, l - offset_of(c)) }
}

/// Java's Calendar field numbers.
const ERA: i64 = 0;
const YEAR: i64 = 1;
const MONTH: i64 = 2;
const WEEK_OF_YEAR: i64 = 3;
const WEEK_OF_MONTH: i64 = 4;
const DATE: i64 = 5;
const DAY_OF_YEAR: i64 = 6;
const DAY_OF_WEEK: i64 = 7;
const DAY_OF_WEEK_IN_MONTH: i64 = 8;
const AM_PM: i64 = 9;
const HOUR_FIELD: i64 = 10;
const HOUR_OF_DAY: i64 = 11;
const MINUTE_FIELD: i64 = 12;
const SECOND_FIELD: i64 = 13;
const MILLISECOND: i64 = 14;
const ZONE_OFFSET: i64 = 15;
const DST_OFFSET: i64 = 16;
/// How many fields Java's Calendar has (FIELD_COUNT).
const FIELD_COUNT: i64 = 17;

fn bad_field() -> Ret {
    Ret::throw(object::throw(abi::INDEX_OUT_OF_BOUNDS))
}

/// A new calendar at `ms`: GregorianCalendar's class where the image has it.
fn new_calendar(ms: i64) -> i64 {
    let mut class = object::id_named("java.util.GregorianCalendar");
    if class == 0 {
        class = object::id_named("java.util.Calendar");
    }
    let c = object::new(class);
    unsafe { set_word(c, C_MILLIS, ms) };
    c
}
/// `Calendar.getInstance()…`, `getInstance(Ljava/util/TimeZone;)…`, `getInstance(Ljava/util/Locale;)…`: a calendar at now (every zone's rules are UTC's).
pub fn calendar_get_instance() -> Ret {
    Ret::of(new_calendar(crate::jlang::current_time_millis().value))
}
pub fn calendar_get_instance_with(zone_or_locale: i64) -> Ret {
    let c = calendar_get_instance().value;
    unsafe { calendar_set_zone(c, zone_or_locale) };
    Ret::of(c)
}
/// `GregorianCalendar.<init>()V`, `<init>(Ljava/util/TimeZone;)V`, `<init>(Ljava/util/Locale;)V`, `<init>(III)V`, `<init>(IIIII)V`, `<init>(IIIIII)V` (month from 0, as Java's).
pub unsafe fn gregorian_init(this: i64) -> i64 {
    unsafe { set_word(this, C_MILLIS, crate::jlang::current_time_millis().value) };
    0
}
pub unsafe fn gregorian_init_with(this: i64, zone_or_locale: i64) -> i64 {
    unsafe { gregorian_init(this) };
    unsafe { calendar_set_zone(this, zone_or_locale) }
}
pub unsafe fn gregorian_init_date(this: i64, y: i64, m: i64, d: i64) -> i64 {
    unsafe { set_local(this, moment(y, m + 1, d, 0, 0, 0, 0)) }
}
pub unsafe fn gregorian_init_minute(this: i64, y: i64, m: i64, d: i64, h: i64, mi: i64) -> i64 {
    unsafe { set_local(this, moment(y, m + 1, d, h, mi, 0, 0)) }
}
pub unsafe fn gregorian_init_second(this: i64, y: i64, m: i64, d: i64, h: i64, mi: i64, s: i64) -> i64 {
    unsafe { set_local(this, moment(y, m + 1, d, h, mi, s, 0)) }
}
/// `GregorianCalendar.setGregorianChange(Ljava/util/Date;)V`: the calendar is proleptic Gregorian already (see the module's note), the change date not kept.
pub fn gregorian_set_change(_this: i64, _date: i64) -> i64 {
    0
}
/// `Calendar.getTimeInMillis()J`, `setTimeInMillis(J)V`, `getTime()Ljava/util/Date;`, `setTime(Ljava/util/Date;)V`.
pub unsafe fn calendar_get_millis(this: i64) -> Ret {
    Ret::of(unsafe { word(this, C_MILLIS) })
}
pub unsafe fn calendar_set_millis(this: i64, ms: i64) -> i64 {
    unsafe {
        set_word(this, C_MILLIS, ms);
        set_word(this, C_CLEARED, 0);
    }
    0
}
pub unsafe fn calendar_get_time(this: i64) -> Ret {
    Ret::of(new_date(unsafe { word(this, C_MILLIS) }))
}
pub unsafe fn calendar_set_time(this: i64, date: i64) -> i64 {
    if date == 0 {
        return object::throw(abi::NULL_POINTER);
    }
    unsafe { calendar_set_millis(this, word(date, MILLIS)) }
}
/// `Calendar.setTimeZone(Ljava/util/TimeZone;)V` (a Locale given where a zone may be, as `getInstance(Locale)` passes one, leaves the zone), `getTimeZone()…`; `setLenient(Z)V`: the calendar is always lenient (Java's default).
pub unsafe fn calendar_set_zone(this: i64, z: i64) -> i64 {
    if z != 0 && unsafe { object::class_of(z) } == unsafe { object::class_of(default_zone()) } {
        unsafe { set_word(this, C_ZONE, z) };
    }
    0
}
pub unsafe fn calendar_get_zone(this: i64) -> Ret {
    let z = unsafe { word(this, C_ZONE) };
    Ret::of(if z == 0 { default_zone() } else { z })
}
pub fn calendar_set_lenient(_this: i64, _v: i64) -> i64 {
    0
}
/// `Calendar.clear()V`: every field unset, the moment 1970-01-01 00:00 (Java's for a cleared calendar).
pub unsafe fn calendar_clear(this: i64) -> i64 {
    // Java's cleared calendar is 1970-01-01 00:00 in its own zone.
    unsafe {
        set_word(this, C_MILLIS, -offset_of(this));
        set_word(this, C_CLEARED, 1);
    }
    0
}
/// `Calendar.isSet(I)Z`: false after `clear()` until a field or the time is set.
pub unsafe fn calendar_is_set(this: i64, field: i64) -> Ret {
    if !(0..FIELD_COUNT).contains(&field) {
        return bad_field();
    }
    Ret::of((unsafe { word(this, C_CLEARED) } == 0) as i64)
}
/// The first day of the week (Java's default for the library's English locale, Sunday, until set).
unsafe fn first_day(this: i64) -> i64 {
    let f = unsafe { word(this, C_FIRST_DAY) };
    if f == 0 { 1 } else { f }
}
/// `Calendar.getFirstDayOfWeek()I`, `setFirstDayOfWeek(I)V`.
pub unsafe fn calendar_get_first_day(this: i64) -> Ret {
    Ret::of(unsafe { first_day(this) })
}
pub unsafe fn calendar_set_first_day(this: i64, d: i64) -> i64 {
    unsafe { set_word(this, C_FIRST_DAY, d) };
    0
}
/// A field's value at `ms` (the week fields with weeks starting on `first`, Java's minimal days in the first week 1).
fn field_of(ms: i64, field: i64, first: i64) -> i64 {
    let c = civil(ms);
    // The place of the year's first day in a week starting on `first` (0 to 6).
    let lead = |dow_of_first: i64| (dow_of_first - first).rem_euclid(7);
    match field {
        ERA => (c.y > 0) as i64,
        YEAR => c.y,
        MONTH => c.mo - 1,
        WEEK_OF_YEAR => {
            // A week that holds the next year's first day is that year's week 1 (Java's, with one day the least in a first week).
            let days = ms.div_euclid(DAY);
            let week_end = days + 6 - (c.dow - first).rem_euclid(7);
            if civil_from_days(week_end).0 > c.y {
                return 1;
            }
            let first_dow = civil(days_from_civil(c.y, 1, 1) * DAY).dow;
            (c.doy - 1 + lead(first_dow)) / 7 + 1
        }
        WEEK_OF_MONTH => {
            let first_dow = civil(days_from_civil(c.y, c.mo, 1) * DAY).dow;
            (c.d - 1 + lead(first_dow)) / 7 + 1
        }
        DATE => c.d,
        DAY_OF_YEAR => c.doy,
        DAY_OF_WEEK => c.dow,
        DAY_OF_WEEK_IN_MONTH => (c.d - 1) / 7 + 1,
        AM_PM => (c.h >= 12) as i64,
        HOUR_FIELD => c.h % 12,
        HOUR_OF_DAY => c.h,
        MINUTE_FIELD => c.mi,
        SECOND_FIELD => c.s,
        MILLISECOND => c.ms,
        _ => 0,
    }
}
/// `Calendar.get(I)I`: an IndexOutOfBoundsException (Java's ArrayIndexOutOfBoundsException) for a field number Java has not.
/// WHY the test: the field number is the app's; Java's fields array refuses one outside it.
pub unsafe fn calendar_get(this: i64, field: i64) -> Ret {
    if !(0..FIELD_COUNT).contains(&field) {
        return bad_field();
    }
    Ret::of(field_of(unsafe { local(this) }, field, unsafe { first_day(this) }))
}
/// The moment with one field set leniently, the other fields kept (Java's lenient set and recompute, for the fields an app sets: the date's, the time's, and the day of the week within its week).
fn with_field(ms: i64, field: i64, v: i64, first: i64) -> i64 {
    let c = civil(ms);
    match field {
        YEAR => moment(v, c.mo, c.d, c.h, c.mi, c.s, c.ms),
        MONTH => moment(c.y, v + 1, c.d, c.h, c.mi, c.s, c.ms),
        DATE => moment(c.y, c.mo, v, c.h, c.mi, c.s, c.ms),
        DAY_OF_YEAR => moment(c.y, 1, v, c.h, c.mi, c.s, c.ms),
        DAY_OF_WEEK => {
            let at = (c.dow - first).rem_euclid(7);
            let want = (v - first).rem_euclid(7);
            ms + (want - at) * DAY
        }
        WEEK_OF_YEAR | WEEK_OF_MONTH => ms + (v - field_of(ms, field, first)) * 7 * DAY,
        AM_PM => ms + (v - (c.h >= 12) as i64) * 12 * HOUR,
        HOUR_FIELD => moment(c.y, c.mo, c.d, (c.h / 12) * 12 + v, c.mi, c.s, c.ms),
        HOUR_OF_DAY => moment(c.y, c.mo, c.d, v, c.mi, c.s, c.ms),
        MINUTE_FIELD => moment(c.y, c.mo, c.d, c.h, v, c.s, c.ms),
        SECOND_FIELD => moment(c.y, c.mo, c.d, c.h, c.mi, v, c.ms),
        MILLISECOND => moment(c.y, c.mo, c.d, c.h, c.mi, c.s, v),
        // The era, the zone and daylight offsets: nothing to move in UTC's proleptic calendar.
        _ => ms,
    }
}
/// `Calendar.set(II)V`, `set(III)V`, `set(IIIII)V`, `set(IIIIII)V` (year, month from 0, day, hour, minute, second).
pub unsafe fn calendar_set(this: i64, field: i64, v: i64) -> i64 {
    if !(0..FIELD_COUNT).contains(&field) {
        return bad_field().thrown;
    }
    let l = with_field(unsafe { local(this) }, field, v, unsafe { first_day(this) });
    unsafe { set_local(this, l) }
}
pub unsafe fn calendar_set_date(this: i64, y: i64, m: i64, d: i64) -> i64 {
    let c = civil(unsafe { local(this) });
    unsafe { set_local(this, moment(y, m + 1, d, c.h, c.mi, c.s, c.ms)) }
}
pub unsafe fn calendar_set_minute(this: i64, y: i64, m: i64, d: i64, h: i64, mi: i64) -> i64 {
    let c = civil(unsafe { local(this) });
    unsafe { set_local(this, moment(y, m + 1, d, h, mi, c.s, c.ms)) }
}
pub unsafe fn calendar_set_second(this: i64, y: i64, m: i64, d: i64, h: i64, mi: i64, s: i64) -> i64 {
    let c = civil(unsafe { local(this) });
    unsafe { set_local(this, moment(y, m + 1, d, h, mi, s, c.ms)) }
}
/// `Calendar.add(II)V`: Java's add: a year or month added keeps the day, pinned to the new month's last where it has fewer (Java's rule, not a guard), the rest added as time.
pub unsafe fn calendar_add(this: i64, field: i64, n: i64) -> i64 {
    if !(0..FIELD_COUNT).contains(&field) {
        return bad_field().thrown;
    }
    let ms = unsafe { local(this) };
    let c = civil(ms);
    let next = match field {
        YEAR | MONTH => {
            let months = c.y * 12 + (c.mo - 1) + if field == YEAR { 12 * n } else { n };
            let (y, m) = (months.div_euclid(12), months.rem_euclid(12) + 1);
            let d = c.d.min(month_length(y, m));
            moment(y, m, d, c.h, c.mi, c.s, c.ms)
        }
        DATE | DAY_OF_YEAR | DAY_OF_WEEK | DAY_OF_WEEK_IN_MONTH => ms + n * if field == DAY_OF_WEEK_IN_MONTH { 7 * DAY } else { DAY },
        WEEK_OF_YEAR | WEEK_OF_MONTH => ms + n * 7 * DAY,
        AM_PM => ms + n * 12 * HOUR,
        HOUR_FIELD | HOUR_OF_DAY => ms + n * HOUR,
        MINUTE_FIELD => ms + n * MINUTE,
        SECOND_FIELD => ms + n * SECOND,
        MILLISECOND => ms + n,
        _ => ms,
    };
    unsafe { set_local(this, next) }
}
/// `Calendar.getMaximum(I)I`, `getActualMaximum(I)I` (the latter the month's or year's own length), Java's GregorianCalendar values.
fn maximum(field: i64) -> i64 {
    match field {
        ERA => 1,
        YEAR => 292278994,
        MONTH => 11,
        WEEK_OF_YEAR => 53,
        WEEK_OF_MONTH => 6,
        DATE => 31,
        DAY_OF_YEAR => 366,
        DAY_OF_WEEK => 7,
        DAY_OF_WEEK_IN_MONTH => 6,
        AM_PM => 1,
        HOUR_FIELD => 11,
        HOUR_OF_DAY => 23,
        MINUTE_FIELD | SECOND_FIELD => 59,
        MILLISECOND => 999,
        ZONE_OFFSET => 14 * HOUR,
        DST_OFFSET => 2 * HOUR,
        _ => 0,
    }
}
pub fn calendar_get_maximum(_this: i64, field: i64) -> Ret {
    if !(0..FIELD_COUNT).contains(&field) {
        return bad_field();
    }
    Ret::of(maximum(field))
}
pub unsafe fn calendar_get_actual_maximum(this: i64, field: i64) -> Ret {
    if !(0..FIELD_COUNT).contains(&field) {
        return bad_field();
    }
    let c = civil(unsafe { local(this) });
    Ret::of(match field {
        DATE => month_length(c.y, c.mo),
        DAY_OF_YEAR => 365 + is_leap(c.y) as i64,
        DAY_OF_WEEK_IN_MONTH => (month_length(c.y, c.mo) - 1) / 7 + 1,
        _ => maximum(field),
    })
}
/// `Calendar.compareTo(Ljava/util/Calendar;)I` (and the bridge's Object form): by moment.
pub unsafe fn calendar_compare_to(this: i64, other: i64) -> Ret {
    if other == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    Ret::of(unsafe { word(this, C_MILLIS).cmp(&word(other, C_MILLIS)) } as i64)
}
/// `Calendar.before(Ljava/lang/Object;)Z`, `after(Ljava/lang/Object;)Z`.
pub unsafe fn calendar_before(this: i64, other: i64) -> Ret {
    Ret::of((other != 0 && unsafe { word(this, C_MILLIS) < word(other, C_MILLIS) }) as i64)
}
pub unsafe fn calendar_after(this: i64, other: i64) -> Ret {
    Ret::of((other != 0 && unsafe { word(this, C_MILLIS) > word(other, C_MILLIS) }) as i64)
}

/// The English names: the months, the days of the week (from Sunday), the halves of the day.
const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const HALVES: [&str; 2] = ["AM", "PM"];
/// A name in Java's short form (`Calendar.SHORT`): the first three letters.
fn short(name: &str) -> &str {
    &name[..3]
}
/// `Calendar.getDisplayName(IILjava/util/Locale;)Ljava/lang/String;`: the English name of the month, the day of the week or the half of the day at the calendar's moment, short (style 1) or long (2); null for a field without names.
pub unsafe fn calendar_get_display_name(this: i64, field: i64, style: i64, _locale: i64) -> Ret {
    let ms = unsafe { local(this) };
    let name = match field {
        MONTH => MONTHS[(field_of(ms, MONTH, 1)) as usize],
        DAY_OF_WEEK => DAYS[(field_of(ms, DAY_OF_WEEK, 1) - 1) as usize],
        AM_PM => HALVES[field_of(ms, AM_PM, 1) as usize],
        _ => return Ret::of(0),
    };
    let text = if style & 1 != 0 && field != AM_PM { short(name) } else { name };
    Ret::of(jstring::from_str(text))
}

// ---- SimpleDateFormat and DateFormat ----

/// `SimpleDateFormat`'s area: word 0 its pattern (a string object), traced by the collector; word 1 its zone (a TimeZone of the library's, kept for the process; 0 the device's).
const PATTERN: usize = 0;
const F_ZONE: usize = 1;
/// The words of a SimpleDateFormat's area that hold references, for the collector.
pub const FORMAT_REFS: u8 = 1 << PATTERN;

/// `SimpleDateFormat.<init>(Ljava/lang/String;)V`, `<init>(Ljava/lang/String;Ljava/util/Locale;)V` (the names English whatever the locale), `toPattern()Ljava/lang/String;`, `applyPattern(Ljava/lang/String;)V`.
pub unsafe fn format_init(this: i64, pattern: i64) -> i64 {
    if pattern == 0 {
        return object::throw(abi::NULL_POINTER);
    }
    unsafe { set_word(this, PATTERN, pattern) };
    0
}
pub unsafe fn format_init_locale(this: i64, pattern: i64, _locale: i64) -> i64 {
    unsafe { format_init(this, pattern) }
}
pub unsafe fn format_to_pattern(this: i64) -> Ret {
    Ret::of(unsafe { word(this, PATTERN) })
}
/// `DateFormat.setTimeZone(…)V`; `setLenient(Z)V`, `setCalendar(…)V`: the calendar is the one Gregorian, nothing to set; `getTimeZone()…`.
pub unsafe fn format_set_zone(this: i64, z: i64) -> i64 {
    if z != 0 {
        unsafe { set_word(this, F_ZONE, z) };
    }
    0
}
pub fn format_set_word(_this: i64, _v: i64) -> i64 {
    0
}
pub unsafe fn format_get_zone(this: i64) -> Ret {
    let z = unsafe { word(this, F_ZONE) };
    Ret::of(if z == 0 { default_zone() } else { z })
}
/// A new SimpleDateFormat of a pattern.
fn new_format(pattern: &str) -> i64 {
    let f = object::new(object::id_named("java.text.SimpleDateFormat"));
    unsafe { set_word(f, PATTERN, jstring::from_str(pattern)) };
    f
}
/// The US English patterns of `DateFormat`'s styles (FULL 0, LONG 1, MEDIUM 2, SHORT 3), the date's and the time's, as Java's locale data gives them.
fn date_pattern(style: i64) -> &'static str {
    match style {
        0 => "EEEE, MMMM d, y",
        1 => "MMMM d, y",
        2 => "MMM d, y",
        _ => "M/d/yy",
    }
}
fn time_pattern(style: i64) -> &'static str {
    match style {
        0 => "h:mm:ss a zzzz",
        1 => "h:mm:ss a z",
        2 => "h:mm:ss a",
        _ => "h:mm a",
    }
}
/// `DateFormat.getDateInstance(I…)…`, `getTimeInstance(I…)…`, `getDateTimeInstance(II…)…` (and their forms without a style, MEDIUM's).
pub fn format_date_instance(style: i64, _locale: i64) -> Ret {
    Ret::of(new_format(date_pattern(style)))
}
pub fn format_time_instance(style: i64, _locale: i64) -> Ret {
    Ret::of(new_format(time_pattern(style)))
}
pub fn format_date_time_instance(date: i64, time: i64, _locale: i64) -> Ret {
    Ret::of(new_format(&alloc::format!("{}, {}", date_pattern(date), time_pattern(time))))
}
pub fn format_date_instance_default() -> Ret {
    format_date_instance(2, 0)
}
pub fn format_date_time_instance_default() -> Ret {
    format_date_time_instance(2, 2, 0)
}

/// A number written with at least `width` digits, zeros in front (the pattern's letter count).
fn digits(out: &mut String, v: i64, width: usize) {
    let s = alloc::format!("{}", v.unsigned_abs());
    if v < 0 {
        out.push('-');
    }
    for _ in s.len()..width {
        out.push('0');
    }
    out.push_str(&s);
}
/// The text of `ms` in `pattern` as SimpleDateFormat writes it (English, in a zone `off` milliseconds east of UTC): the letters G y Y M L d D E F u a H k K h m s S w W z Z X, a quoted run literal, `''` one quote, every other character as it is.
pub fn format_text(pattern: &[u16], ms: i64, off: i64) -> String {
    let ms = ms + off;
    let c = civil(ms);
    let p: Vec<char> = char::decode_utf16(pattern.iter().copied()).map(|r| r.unwrap_or('\u{fffd}')).collect();
    let mut out = String::new();
    let mut k = 0;
    while k < p.len() {
        let ch = p[k];
        if ch == '\'' {
            // A quoted run: '' inside is one quote; an unclosed run runs to the end.
            if k + 1 < p.len() && p[k + 1] == '\'' {
                out.push('\'');
                k += 2;
                continue;
            }
            k += 1;
            while k < p.len() {
                if p[k] == '\'' {
                    if k + 1 < p.len() && p[k + 1] == '\'' {
                        out.push('\'');
                        k += 2;
                        continue;
                    }
                    k += 1;
                    break;
                }
                out.push(p[k]);
                k += 1;
            }
            continue;
        }
        if !ch.is_ascii_alphabetic() {
            out.push(ch);
            k += 1;
            continue;
        }
        let mut n = 1;
        while k + n < p.len() && p[k + n] == ch {
            n += 1;
        }
        k += n;
        match ch {
            'G' => out.push_str(if c.y > 0 { "AD" } else { "BC" }),
            'y' | 'Y' => {
                if n == 2 {
                    digits(&mut out, c.y.rem_euclid(100), 2);
                } else {
                    digits(&mut out, c.y, n);
                }
            }
            'u' => digits(&mut out, (c.dow + 5) % 7 + 1, n),
            'M' | 'L' => match n {
                1 | 2 => digits(&mut out, c.mo, n),
                3 => out.push_str(short(MONTHS[(c.mo - 1) as usize])),
                _ => out.push_str(MONTHS[(c.mo - 1) as usize]),
            },
            'd' => digits(&mut out, c.d, n),
            'D' => digits(&mut out, c.doy, n),
            'E' => out.push_str(if n >= 4 { DAYS[(c.dow - 1) as usize] } else { short(DAYS[(c.dow - 1) as usize]) }),
            'F' => digits(&mut out, (c.d - 1) / 7 + 1, n),
            'a' => out.push_str(HALVES[(c.h >= 12) as usize]),
            'H' => digits(&mut out, c.h, n),
            'k' => digits(&mut out, if c.h == 0 { 24 } else { c.h }, n),
            'K' => digits(&mut out, c.h % 12, n),
            'h' => digits(&mut out, if c.h % 12 == 0 { 12 } else { c.h % 12 }, n),
            'm' => digits(&mut out, c.mi, n),
            's' => digits(&mut out, c.s, n),
            'S' => digits(&mut out, c.ms, n),
            'w' => digits(&mut out, field_of(ms, WEEK_OF_YEAR, 1), n),
            'W' => digits(&mut out, field_of(ms, WEEK_OF_MONTH, 1), n),
            'z' => out.push_str(&if off == 0 && n >= 4 { String::from("Coordinated Universal Time") } else if off == 0 { String::from("UTC") } else { offset_id(off) }),
            'Z' if n >= 4 => out.push_str(&offset_id(off)),
            'Z' => out.push_str(&rfc_offset(off, false)),
            'X' if off == 0 => out.push('Z'),
            'X' => out.push_str(&if n == 1 { String::from(&rfc_offset(off, false)[..3]) } else { rfc_offset(off, n >= 3) }),
            // A letter Java reserves and does not define is an IllegalArgumentException at the pattern's application; here it is written as it stands.
            _ => {
                for _ in 0..n {
                    out.push(ch);
                }
            }
        }
    }
    out
}
/// An offset as `+hhmm` (or `+hh:mm` with the colon).
fn rfc_offset(off: i64, colon: bool) -> String {
    let m = off.abs() / MINUTE;
    let sign = if off < 0 { '-' } else { '+' };
    if colon { alloc::format!("{sign}{:02}:{:02}", m / 60, m % 60) } else { alloc::format!("{sign}{:02}{:02}", m / 60, m % 60) }
}
/// `DateFormat.format(Ljava/util/Date;)Ljava/lang/String;`, `SimpleDateFormat.format(Ljava/lang/Object;)…` (a Date, or a Number of milliseconds as Java's Format takes one).
pub unsafe fn format_date(this: i64, date: i64) -> Ret {
    if date == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    let pattern = unsafe { jstring::units(word(this, PATTERN)) };
    let z = unsafe { word(this, F_ZONE) };
    let off = unsafe { word(if z == 0 { default_zone() } else { z }, ZONE_NOW) };
    Ret::of(jstring::from_str(&format_text(pattern, unsafe { word(date, MILLIS) }, off)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(p: &str, ms: i64) -> String {
        let u: Vec<u16> = p.encode_utf16().collect();
        format_text(&u, ms, 0)
    }

    /// The civil conversion round-trips and agrees with known dates; patterns write as Java's do; a month added pins the day; the week fields count from Sunday.
    #[test]
    fn dates_as_java_writes_them() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(days_from_civil(2000, 3, 1), 11017);
        for z in [-800_000, -1, 0, 59, 365, 11016, 20_000, 2_000_000] {
            let (y, m, d) = civil_from_days(z);
            assert_eq!(days_from_civil(y, m, d), z);
        }
        // 2026-11-29 15:04:05.007 UTC, a Sunday.
        let ms = moment(2026, 11, 29, 15, 4, 5, 7);
        assert_eq!(ms, 1_795_964_645_007);
        assert_eq!(text("yyyy-MM-dd HH:mm:ss.SSS", ms), "2026-11-29 15:04:05.007");
        assert_eq!(text("yyyyMMdd'T'HHmmss", ms), "20261129T150405");
        assert_eq!(text("EEE, d MMM yy h:mm a", ms), "Sun, 29 Nov 26 3:04 PM");
        assert_eq!(text("EEEE, MMMM d, y 'o''clock' ''", ms), "Sunday, November 29, 2026 o'clock '");
        assert_eq!(text("Z z", ms), "+0000 UTC");
        // In a zone eight hours west: the local time, and the offset written each way.
        let west = |p: &str| format_text(&p.encode_utf16().collect::<Vec<u16>>(), ms, -8 * HOUR);
        assert_eq!(west("HH:mm Z z XXX X"), "07:04 -0800 GMT-08:00 -08:00 -08");
        assert_eq!(parse_offset_id("GMT-08:00"), Some(-8 * HOUR));
        assert_eq!(parse_offset_id("GMT+0530"), Some(5 * HOUR + 30 * MINUTE));
        assert_eq!(parse_offset_id("America/Los_Angeles"), None);
        let c = civil(ms);
        assert_eq!((c.dow, c.doy), (1, 333));
        assert_eq!(field_of(ms, WEEK_OF_YEAR, 1), 49);
        assert_eq!(field_of(ms, WEEK_OF_MONTH, 1), 5);
        // 2026-12-31, a Thursday, is in the week of 2027-01-01: week 1.
        assert_eq!(field_of(moment(2026, 12, 31, 0, 0, 0, 0), WEEK_OF_YEAR, 1), 1);
        // Calendar: add a month to January 31st of a leap year pins to February 29th; set leniently rolls over.
        let cal = object::new(0);
        unsafe {
            calendar_set_millis(cal, moment(2024, 1, 31, 8, 0, 0, 0));
            calendar_add(cal, MONTH, 1);
            assert_eq!((calendar_get(cal, MONTH).value, calendar_get(cal, DATE).value), (1, 29));
            calendar_set(cal, DATE, 31);
            assert_eq!((calendar_get(cal, MONTH).value, calendar_get(cal, DATE).value), (2, 2));
            // March 2nd 2024 is a Saturday; Monday of its week (from Sunday) is February 26th, a month of 29 days.
            calendar_set(cal, DAY_OF_WEEK, 2);
            assert_eq!((calendar_get(cal, DAY_OF_WEEK).value, calendar_get(cal, MONTH).value, calendar_get(cal, DATE).value), (2, 1, 26));
            assert_eq!(calendar_get_actual_maximum(cal, DATE).value, 29);
            assert!(calendar_get(cal, FIELD_COUNT).thrown != 0);
            calendar_clear(cal);
            assert_eq!(calendar_is_set(cal, YEAR).value, 0);
            assert_eq!(calendar_get(cal, YEAR).value, 1970);
        }
    }
}
