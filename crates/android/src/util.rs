//! java.util and java.lang's small classes on Keep's launch path: `Enum`'s state, the atomics (one thread per process, so each is a plain word), `Arrays`' copies, `TimeUnit`'s constants and conversions, `ThreadLocal` (the one thread's value), `WeakReference` (held strongly: the API lets a collector clear a weak reference whenever it likes, and never clearing is within it), `Locale`'s constants, `Objects`, and `Object.clone`.

use crate::object::{self, set_word, word};
use crate::{Ret, RetF, abi, jstring};

/// `Enum`'s area: word 0 its name, word 1 its ordinal.
pub const NAME: usize = 0;
pub const ORDINAL: usize = 1;

/// `Enum.<init>(Ljava/lang/String;I)V`.
pub unsafe fn enum_init(this: i64, name: i64, ordinal: i64) -> i64 {
    unsafe {
        set_word(this, NAME, name);
        set_word(this, ORDINAL, ordinal);
    }
    0
}
/// `Enum.name()Ljava/lang/String;` and `Enum.toString()` (its name, as Java's unless the enum overrides it).
pub unsafe fn enum_name(this: i64) -> Ret {
    Ret::of(unsafe { word(this, NAME) })
}
/// `Enum.ordinal()I`.
pub unsafe fn enum_ordinal(this: i64) -> Ret {
    Ret::of(unsafe { word(this, ORDINAL) })
}
/// `Enum.compareTo(Ljava/lang/Enum;)I`: the ordinals' difference.
pub unsafe fn enum_compare_to(this: i64, other: i64) -> Ret {
    if other == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    Ret::of(unsafe { word(this, ORDINAL) - word(other, ORDINAL) })
}
/// `Enum.hashCode()I`, `Enum.equals(Ljava/lang/Object;)Z`: identity, as Java's (both final there).
pub fn enum_hash_code(this: i64) -> Ret {
    crate::jlang::object_hash_code(this)
}
pub fn enum_equals(this: i64, other: i64) -> Ret {
    Ret::of((this == other) as i64)
}

/// An atomic's area: word 0 its value (a reference for AtomicReference, which the collector traces; a number for the others).
const VALUE: usize = 0;

/// `AtomicReference.<init>()V`, `<init>(Ljava/lang/Object;)V`; AtomicBoolean's, AtomicInteger's and AtomicLong's with a value: the value stored.
pub unsafe fn atomic_init(this: i64) -> i64 {
    unsafe { set_word(this, VALUE, 0) };
    0
}
pub unsafe fn atomic_init_value(this: i64, v: i64) -> i64 {
    unsafe { set_word(this, VALUE, v) };
    0
}
/// `get()`, `set(v)`, `lazySet(v)`, `getAndSet(v)`, `compareAndSet(expect, update)` (a reference compared by identity, a number by value: both the word): one thread, so each is the plain operation.
pub unsafe fn atomic_get(this: i64) -> Ret {
    Ret::of(unsafe { word(this, VALUE) })
}
pub unsafe fn atomic_set(this: i64, v: i64) -> i64 {
    unsafe { set_word(this, VALUE, v) };
    0
}
pub unsafe fn atomic_get_and_set(this: i64, v: i64) -> Ret {
    let old = unsafe { word(this, VALUE) };
    unsafe { set_word(this, VALUE, v) };
    Ret::of(old)
}
pub unsafe fn atomic_compare_and_set(this: i64, expect: i64, update: i64) -> Ret {
    if unsafe { word(this, VALUE) } != expect {
        return Ret::of(0);
    }
    unsafe { set_word(this, VALUE, update) };
    Ret::of(1)
}
/// AtomicInteger's `incrementAndGet()I`, `decrementAndGet()I`, `getAndIncrement()I`, `addAndGet(I)I`, `getAndAdd(I)I`: Java's wrapping int arithmetic.
pub unsafe fn atomic_int_add_and_get(this: i64, d: i64) -> Ret {
    let v = i64::from((unsafe { word(this, VALUE) } as i32).wrapping_add(d as i32));
    unsafe { set_word(this, VALUE, v) };
    Ret::of(v)
}
pub unsafe fn atomic_int_get_and_add(this: i64, d: i64) -> Ret {
    let old = unsafe { word(this, VALUE) };
    unsafe { set_word(this, VALUE, i64::from((old as i32).wrapping_add(d as i32))) };
    Ret::of(old)
}
pub unsafe fn atomic_int_increment_and_get(this: i64) -> Ret {
    unsafe { atomic_int_add_and_get(this, 1) }
}
pub unsafe fn atomic_int_decrement_and_get(this: i64) -> Ret {
    unsafe { atomic_int_add_and_get(this, -1) }
}
pub unsafe fn atomic_int_get_and_increment(this: i64) -> Ret {
    unsafe { atomic_int_get_and_add(this, 1) }
}
/// AtomicLong's `incrementAndGet()J`, `getAndIncrement()J`, `addAndGet(J)J`, `getAndAdd(J)J`: Java's wrapping long arithmetic.
pub unsafe fn atomic_long_add_and_get(this: i64, d: i64) -> Ret {
    let v = unsafe { word(this, VALUE) }.wrapping_add(d);
    unsafe { set_word(this, VALUE, v) };
    Ret::of(v)
}
pub unsafe fn atomic_long_get_and_add(this: i64, d: i64) -> Ret {
    let old = unsafe { word(this, VALUE) };
    unsafe { set_word(this, VALUE, old.wrapping_add(d)) };
    Ret::of(old)
}
pub unsafe fn atomic_long_increment_and_get(this: i64) -> Ret {
    unsafe { atomic_long_add_and_get(this, 1) }
}
pub unsafe fn atomic_long_get_and_increment(this: i64) -> Ret {
    unsafe { atomic_long_get_and_add(this, 1) }
}

/// `ThreadLocal.<init>()V`, `get()`, `set(v)`, `remove()`: the one thread's value (word 0, traced); `get` before any `set` is `initialValue()`'s null.
pub unsafe fn thread_local_init(this: i64) -> i64 {
    unsafe {
        set_word(this, VALUE, 0);
        set_word(this, TL_SET, 0);
    }
    0
}
/// A ThreadLocal's word 1: whether its value was set (by `set`, or by `initialValue` at the first `get`); `remove` clears it, so the next `get` asks `initialValue` again (Java's).
const TL_SET: usize = 1;
/// `ThreadLocal.get()…`: the one thread's value; at the first `get` (or after `remove`), the class's `initialValue()` (the app's override; the platform's own is null), kept.
pub unsafe fn thread_local_get(this: i64) -> Ret {
    if unsafe { word(this, TL_SET) } == 0 {
        let v = match unsafe { object::call(abi::INITIAL_VALUE, this, [0; 4]) } {
            Some(r) if r.thrown != 0 => return r,
            Some(r) => r.value,
            None => 0,
        };
        unsafe {
            set_word(this, VALUE, v);
            set_word(this, TL_SET, 1);
        }
    }
    Ret::of(unsafe { word(this, VALUE) })
}
/// `ThreadLocal.set(…)V`, `remove()V`, `withInitial(Ljava/util/function/Supplier;)…` is the app's own (desugared).
pub unsafe fn thread_local_set(this: i64, v: i64) -> i64 {
    unsafe {
        set_word(this, VALUE, v);
        set_word(this, TL_SET, 1);
    }
    0
}
pub unsafe fn thread_local_remove(this: i64) -> i64 {
    unsafe {
        set_word(this, VALUE, 0);
        set_word(this, TL_SET, 0);
    }
    0
}
/// `ThreadLocal.initialValue()…`: the platform's own, null (a subclass's `super` call lands here).
pub fn thread_local_initial_value(_this: i64) -> Ret {
    Ret::of(0)
}

/// `WeakReference.<init>(Ljava/lang/Object;)V` (and SoftReference's), `Reference.get()`, `Reference.clear()`: the referent held (traced, never cleared by the collector: see the module's note).
pub unsafe fn reference_init(this: i64, referent: i64) -> i64 {
    unsafe { set_word(this, VALUE, referent) };
    0
}
/// `WeakReference.<init>(Ljava/lang/Object;Ljava/lang/ref/ReferenceQueue;)V`: the queue never gets the reference (it is never cleared).
pub unsafe fn reference_init_queue(this: i64, referent: i64, _queue: i64) -> i64 {
    unsafe { reference_init(this, referent) }
}

/// The element size of an array of class `class`, and whether its elements are references.
fn array_shape(class: u32) -> (usize, bool) {
    (object::element_size(class) as usize, object::is_ref_array(class))
}

/// A new array of the class of `like` with `n` elements, the first `copy` of them `src`'s from `from`.
unsafe fn copy_array(like: i64, class: u32, from: usize, copy: usize, n: usize) -> i64 {
    let (size, _) = array_shape(class);
    let a = object::new_array(class, n, size);
    unsafe { core::ptr::copy_nonoverlapping((like as *const u8).add(16 + size * from), (a as *mut u8).add(16), size * copy) };
    a
}

/// `Arrays.copyOf([Ljava/lang/Object;I)[Ljava/lang/Object;` (and every array kind's): a new array of the same class, `n` long, padded with zeros (null).
/// WHY the tests: the length is the app's; Java throws for a negative one and a null array.
pub unsafe fn arrays_copy_of(a: i64, n: i64) -> Ret {
    if a == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    if n < 0 {
        return Ret::throw(object::throw_named("java.lang.NegativeArraySizeException", 0));
    }
    let class = unsafe { object::class_of(a) };
    let len = unsafe { word(a, 0) } as usize;
    Ret::of(unsafe { copy_array(a, class, 0, len.min(n as usize), n as usize) })
}
/// `Arrays.copyOfRange([Ljava/lang/Object;II)[Ljava/lang/Object;`: `from` to `to`, padded past the source's end.
/// WHY the tests: both ends are the app's; Java throws for `from` outside the array or past `to`.
pub unsafe fn arrays_copy_of_range(a: i64, from: i64, to: i64) -> Ret {
    if a == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    let len = unsafe { word(a, 0) };
    if from < 0 || from > len {
        return Ret::throw(object::throw_named("java.lang.ArrayIndexOutOfBoundsException", 0));
    }
    if from > to {
        return Ret::throw(object::throw_named("java.lang.IllegalArgumentException", 0));
    }
    let class = unsafe { object::class_of(a) };
    let n = (to - from) as usize;
    Ret::of(unsafe { copy_array(a, class, from as usize, n.min((len - from) as usize), n) })
}
/// `Arrays.copyOfRange([Ljava/lang/Object;IILjava/lang/Class;)[Ljava/lang/Object;`: of the class the class object names.
pub unsafe fn arrays_copy_of_range_class(a: i64, from: i64, to: i64, class: i64) -> Ret {
    let r = unsafe { arrays_copy_of_range(a, from, to) };
    if r.thrown == 0 && class != 0 {
        unsafe { (r.value as *mut u64).write(u64::from(object::class_of_object(class))) };
    }
    r
}
/// `Arrays.fill([Ljava/lang/Object;IILjava/lang/Object;)V`.
/// WHY the tests: as `copyOfRange`'s.
pub unsafe fn arrays_fill_range(a: i64, from: i64, to: i64, v: i64) -> i64 {
    if a == 0 {
        return object::throw(abi::NULL_POINTER);
    }
    let len = unsafe { word(a, 0) };
    if from < 0 || to > len || from > to {
        return object::throw_named("java.lang.ArrayIndexOutOfBoundsException", 0);
    }
    for k in from..to {
        unsafe { set_word(a, 1 + k as usize, v) };
    }
    0
}
/// `Arrays.asList([Ljava/lang/Object;)Ljava/util/List;`: a list of the array's elements (an ArrayList the library keeps; Java's list writes thru to the array and has a fixed size, which this one does not: said here).
pub unsafe fn arrays_as_list(a: i64) -> Ret {
    if a == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    let n = unsafe { word(a, 0) } as usize;
    let list = object::new(object::id(abi::ARRAY_LIST));
    unsafe {
        crate::lang::array_list_init(list);
        for k in 0..n {
            crate::lang::array_list_add(list, word(a, 1 + k));
        }
    }
    Ret::of(list)
}

/// `Object.clone()Ljava/lang/Object;`: an array copied whole (an array is Cloneable); another object copied word for word at its class's size where its class implements Cloneable (an app class's own fields; a library class's area, whose Rust state stays shared), else CloneNotSupportedException.
pub unsafe fn object_clone(this: i64) -> Ret {
    let class = unsafe { object::class_of(this) };
    let (size, _) = array_shape(class);
    if size != 0 {
        let n = unsafe { word(this, 0) } as usize;
        return Ret::of(unsafe { copy_array(this, class, 0, n, n) });
    }
    if !object::implements(class, object::id_named("java.lang.Cloneable")) {
        return Ret::throw(object::throw_named("java.lang.CloneNotSupportedException", 0));
    }
    let bytes = object::instance_size(class);
    let c = object::alloc(bytes);
    unsafe { core::ptr::copy_nonoverlapping(this as *const u8, c as *mut u8, bytes) };
    Ret::of(c)
}

/// `TimeUnit`'s constants, made at first use (an Enum each: its name, its ordinal Java's order), and how many nanoseconds each holds.
const UNITS: [(&str, i64); 7] = [("NANOSECONDS", 1), ("MICROSECONDS", 1_000), ("MILLISECONDS", 1_000_000), ("SECONDS", 1_000_000_000), ("MINUTES", 60_000_000_000), ("HOURS", 3_600_000_000_000), ("DAYS", 86_400_000_000_000)];
static mut TIME_UNITS: [i64; 7] = [0; 7];
fn time_unit(k: usize) -> Ret {
    let slots = unsafe { &mut *core::ptr::addr_of_mut!(TIME_UNITS) };
    if slots[k] == 0 {
        let u = object::new(object::id_named("java.util.concurrent.TimeUnit"));
        unsafe { enum_init(u, jstring::from_str(UNITS[k].0), k as i64) };
        object::keep(u);
        slots[k] = u;
    }
    Ret::of(slots[k])
}
pub fn time_unit_nanoseconds() -> Ret {
    time_unit(0)
}
pub fn time_unit_microseconds() -> Ret {
    time_unit(1)
}
pub fn time_unit_milliseconds() -> Ret {
    time_unit(2)
}
pub fn time_unit_seconds() -> Ret {
    time_unit(3)
}
pub fn time_unit_minutes() -> Ret {
    time_unit(4)
}
pub fn time_unit_hours() -> Ret {
    time_unit(5)
}
pub fn time_unit_days() -> Ret {
    time_unit(6)
}
/// A duration in unit `this` converted to one of `per` nanoseconds, saturating at the long's ends as Java's TimeUnit does (the API's own contract).
unsafe fn time_convert(this: i64, d: i64, per: i64) -> Ret {
    let k = unsafe { word(this, ORDINAL) } as usize;
    let from = UNITS[k].1;
    let v = if from >= per { d.saturating_mul(from / per) } else { d / (per / from) };
    Ret::of(v)
}
/// `TimeUnit.toNanos(J)J`, `toMicros(J)J`, `toMillis(J)J`, `toSeconds(J)J`.
pub unsafe fn time_unit_to_nanos(this: i64, d: i64) -> Ret {
    unsafe { time_convert(this, d, 1) }
}
pub unsafe fn time_unit_to_micros(this: i64, d: i64) -> Ret {
    unsafe { time_convert(this, d, 1_000) }
}
pub unsafe fn time_unit_to_millis(this: i64, d: i64) -> Ret {
    unsafe { time_convert(this, d, 1_000_000) }
}
pub unsafe fn time_unit_to_seconds(this: i64, d: i64) -> Ret {
    unsafe { time_convert(this, d, 1_000_000_000) }
}

/// `Locale`'s area: word 0 its language, word 1 its country (strings).
const LANGUAGE: usize = 0;
const COUNTRY: usize = 1;
/// The Locale constants, made at first use and kept.
static mut LOCALES: [i64; 3] = [0; 3];
fn locale(k: usize, language: &str, country: &str) -> Ret {
    let slots = unsafe { &mut *core::ptr::addr_of_mut!(LOCALES) };
    if slots[k] == 0 {
        let l = object::new(object::id(abi::LOCALE));
        unsafe {
            set_word(l, LANGUAGE, jstring::from_str(language));
            set_word(l, COUNTRY, jstring::from_str(country));
        }
        object::keep(l);
        slots[k] = l;
    }
    Ret::of(slots[k])
}
/// `Locale.US`, `Locale.ROOT`, `Locale.ENGLISH`; `Locale.getDefault()` is the person's, which ferros does not keep yet: en_US, said here.
pub fn locale_us() -> Ret {
    locale(0, "en", "US")
}
pub fn locale_root() -> Ret {
    locale(1, "", "")
}
pub fn locale_english() -> Ret {
    locale(2, "en", "")
}
pub fn locale_get_default() -> Ret {
    locale_us()
}
/// `Locale.getLanguage()`, `getCountry()`.
pub unsafe fn locale_get_language(this: i64) -> Ret {
    Ret::of(unsafe { word(this, LANGUAGE) })
}
pub unsafe fn locale_get_country(this: i64) -> Ret {
    Ret::of(unsafe { word(this, COUNTRY) })
}

/// `Objects.toString(Ljava/lang/Object;)Ljava/lang/String;`, `Objects.equals(Ljava/lang/Object;Ljava/lang/Object;)Z`, `Objects.hashCode(Ljava/lang/Object;)I`, `Objects.requireNonNull(Ljava/lang/Object;)Ljava/lang/Object;`.
pub unsafe fn objects_to_string(obj: i64) -> Ret {
    unsafe { jstring::value_of_object(obj) }
}
pub unsafe fn objects_equals(a: i64, b: i64) -> Ret {
    if a == b {
        return Ret::of(1);
    }
    if a == 0 {
        return Ret::of(0);
    }
    unsafe { crate::jlang::object_equals_dispatch(a, b) }
}
pub unsafe fn objects_hash_code(obj: i64) -> Ret {
    if obj == 0 { Ret::of(0) } else { unsafe { crate::jlang::object_hash_dispatch(obj) } }
}
pub fn objects_require_non_null(obj: i64) -> Ret {
    if obj == 0 { Ret::throw(object::throw(abi::NULL_POINTER)) } else { Ret::of(obj) }
}

/// `Random.nextDouble()D`: Java's, (next(26) << 27 + next(27)) / 2^53.
pub unsafe fn random_next_double(this: i64) -> RetF {
    let a = unsafe { crate::lang::random_next_bits(this, 26) };
    let b = unsafe { crate::lang::random_next_bits(this, 27) };
    RetF { value: (((a as i64) << 27) + b as i64) as f64 * (1. / (1u64 << 53) as f64), thrown: 0 }
}

/// `Math.random()D`: one generator the library keeps, seeded from the timer, as Java's is seeded once.
pub fn math_random() -> RetF {
    static mut GEN: i64 = 0;
    let g = unsafe { &mut *core::ptr::addr_of_mut!(GEN) };
    if *g == 0 {
        let r = object::new(object::id_named("java.util.Random"));
        unsafe { crate::lang::random_init(r) };
        object::keep(r);
        *g = r;
    }
    unsafe { random_next_double(*g) }
}

/// The references a library object of these classes holds in its area, for the collector.
pub const ENUM_REFS: u8 = 1 << NAME;
pub const VALUE_REFS: u8 = 1 << VALUE;
pub const LOCALE_REFS: u8 = (1 << LANGUAGE) | (1 << COUNTRY);

#[cfg(test)]
mod tests {
    use super::*;

    /// TimeUnit converts as Java's, saturating at the long's ends.
    #[test]
    fn time_units_convert_as_java_does() {
        let unit = |k: usize| {
            let u = object::new(0);
            unsafe { enum_init(u, 0, k as i64) };
            u
        };
        unsafe {
            assert_eq!(time_unit_to_nanos(unit(3), 2).value, 2_000_000_000);
            assert_eq!(time_unit_to_millis(unit(0), 2_500_000).value, 2);
            assert_eq!(time_unit_to_micros(unit(2), 3).value, 3000);
            assert_eq!(time_unit_to_nanos(unit(6), i64::MAX).value, i64::MAX);
            assert_eq!(time_unit_to_seconds(unit(5), 1).value, 3600);
            // convert: this unit's count of a span given in another's.
            assert_eq!(time_unit_convert(unit(2), 3, unit(3)).value, 3000);
            assert_eq!(time_unit_convert(unit(3), 2_500, unit(2)).value, 2);
            assert!(time_unit_convert(unit(3), 1, 0).thrown != 0);
        }
    }

    /// The atomics' compare-and-set and arithmetic, one thread's plain operations.
    #[test]
    fn atomics_hold_their_value() {
        let a = object::new(0);
        unsafe {
            atomic_init_value(a, 5);
            assert_eq!(atomic_compare_and_set(a, 4, 9).value, 0);
            assert_eq!(atomic_compare_and_set(a, 5, 9).value, 1);
            assert_eq!(atomic_get(a).value, 9);
            assert_eq!(atomic_int_increment_and_get(a).value, 10);
            atomic_set(a, i64::from(i32::MAX));
            assert_eq!(atomic_int_increment_and_get(a).value, i64::from(i32::MIN));
        }
    }
}

/// `TimeUnit.convert(JLjava/util/concurrent/TimeUnit;)J`: `d` of unit `from` in this unit, as `from`'s conversion to this unit's size.
pub unsafe fn time_unit_convert(this: i64, d: i64, from: i64) -> Ret {
    if from == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    let per = UNITS[unsafe { word(this, ORDINAL) } as usize].1;
    unsafe { time_convert(from, d, per) }
}
