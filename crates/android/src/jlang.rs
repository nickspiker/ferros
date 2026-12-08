//! java.lang beyond strings: `Throwable` (its message and cause, which the collector traces), `Object`'s and `Class`'s members over toka's class table, the boxes (`Integer`, `Long`, `Boolean`), `System`, `Runtime`, `Thread`, `Math`'s rest, and android.os's clocks.
//! What ferros cannot answer as Android would is answered as the API allows and said so where it is: one thread (`Runtime.availableProcessors` is 1, the truth for a toka process today), no stack trace kept (`getStackTrace` is the empty array the API permits a machine without one).

use crate::object::{self, set_word, word};
use crate::{Ret, RetF, abi, jstring};
use alloc::vec::Vec;

/// `Throwable`'s area: word 0 its message, word 1 its cause (`Throwable.<init>(Throwable)` sets both, as Java's).
pub const MESSAGE: usize = 0;
pub const CAUSE: usize = 1;

/// Words 2 to 7 of a Throwable's area: the Java stack where it was made (Java's `fillInStackTrace`), the innermost 12 frames' method indices (the program's method_ids, `dex-scan --methods` names them), two to a word, each stored as its index plus 1 so 0 is no frame; the console says them for an uncaught one.
pub const TRACE: usize = 2;
const TRACE_WORDS: usize = 6;
/// The current Java stack kept in a Throwable's area (see `TRACE`): the shadow stack's frames from the innermost, as the host's `say_stack` walks them.
pub fn fill(e: i64) {
    #[cfg(not(test))]
    {
        let table = object::table();
        if table == 0 || e == 0 {
            return;
        }
        let top = table.wrapping_add(unsafe { ((table + abi::APP_SHADOW) as *const i32).read() } as isize as usize);
        let mut frame = unsafe { (top as *const usize).read() };
        let mut words = [0i64; TRACE_WORDS];
        let mut k = 0;
        while frame != 0 && k < 2 * TRACE_WORDS {
            let count = unsafe { (frame as *const u64).add(1).read() };
            let m = (count >> abi::FRAME_METHOD_SHIFT) + 1;
            words[k >> 1] |= (m as i64) << (32 * (k & 1));
            frame = unsafe { (frame as *const usize).read() };
            k += 1;
        }
        for (j, w) in words.iter().enumerate() {
            unsafe { set_word(e, TRACE + j, *w) };
        }
    }
    #[cfg(test)]
    let _ = e;
}
/// The method indices a Throwable keeps (`fill`), innermost first.
pub unsafe fn trace(e: i64) -> Vec<u32> {
    let mut out = Vec::new();
    for j in 0..TRACE_WORDS {
        let w = unsafe { word(e, TRACE + j) } as u64;
        for half in [w as u32, (w >> 32) as u32] {
            if half != 0 {
                out.push(half - 1);
            }
        }
    }
    out
}

/// `Throwable.<init>()V`.
pub unsafe fn throwable_init(this: i64) -> i64 {
    fill(this);
    unsafe {
        set_word(this, MESSAGE, 0);
        set_word(this, CAUSE, 0);
    }
    0
}
/// `Throwable.<init>(Ljava/lang/String;)V`.
pub unsafe fn throwable_init_message(this: i64, message: i64) -> i64 {
    fill(this);
    unsafe {
        set_word(this, MESSAGE, message);
        set_word(this, CAUSE, 0);
    }
    0
}
/// `Throwable.<init>(Ljava/lang/String;Ljava/lang/Throwable;)V`.
pub unsafe fn throwable_init_message_cause(this: i64, message: i64, cause: i64) -> i64 {
    fill(this);
    unsafe {
        set_word(this, MESSAGE, message);
        set_word(this, CAUSE, cause);
    }
    0
}
/// `Throwable.<init>(Ljava/lang/Throwable;)V`: the message the cause's `toString`, as Java's (null for a null cause).
pub unsafe fn throwable_init_cause(this: i64, cause: i64) -> i64 {
    fill(this);
    let message = if cause == 0 {
        0
    } else {
        let r = unsafe { object_to_string(cause) };
        if r.thrown != 0 {
            return r.thrown;
        }
        r.value
    };
    unsafe { throwable_init_message_cause(this, message, cause) }
}
/// `Throwable.getMessage()Ljava/lang/String;` (and `getLocalizedMessage`, the same here).
pub unsafe fn throwable_get_message(this: i64) -> Ret {
    Ret::of(unsafe { word(this, MESSAGE) })
}
/// `Throwable.getCause()Ljava/lang/Throwable;`.
pub unsafe fn throwable_get_cause(this: i64) -> Ret {
    Ret::of(unsafe { word(this, CAUSE) })
}
/// `Throwable.initCause(Ljava/lang/Throwable;)Ljava/lang/Throwable;`.
pub unsafe fn throwable_init_cause_later(this: i64, cause: i64) -> Ret {
    unsafe { set_word(this, CAUSE, cause) };
    Ret::of(this)
}
/// `Throwable.getStackTrace()[Ljava/lang/StackTraceElement;`: the empty array, which the API permits a machine that keeps no trace ("a virtual machine that has no stack trace information concerning this throwable is permitted to return a zero-length array").
pub fn throwable_get_stack_trace(_this: i64) -> Ret {
    Ret::of(object::new_array(object::id_named("[Ljava.lang.StackTraceElement;"), 0, 8))
}
/// `Throwable.setStackTrace([Ljava/lang/StackTraceElement;)V`: nothing kept (as above), the API's null test kept.
pub fn throwable_set_stack_trace(_this: i64, trace: i64) -> i64 {
    if trace == 0 { object::throw(abi::NULL_POINTER) } else { 0 }
}
/// `Throwable.addSuppressed(Ljava/lang/Throwable;)V`: nothing kept yet (the suppressed list is for reporting, which ferros does not do).
pub fn throwable_add_suppressed(_this: i64, _other: i64) -> i64 {
    0
}
/// `Throwable.toString()Ljava/lang/String;`: the class's name, then ": " and the message where there is one.
pub unsafe fn throwable_to_string(this: i64) -> Ret {
    let name = unsafe { jstring::to_rust(object::class_name(object::class_of(this))) };
    let m = unsafe { word(this, MESSAGE) };
    let text = if m == 0 { name } else { alloc::format!("{name}: {}", unsafe { jstring::to_rust(m) }) };
    Ret::of(jstring::from_str(&text))
}
/// `Throwable.printStackTrace()V`: the throwable said on the console (no trace is kept).
pub unsafe fn throwable_print_stack_trace(this: i64) -> i64 {
    let r = unsafe { throwable_to_string(this) };
    crate::say_line(&alloc::format!("android: {}", unsafe { jstring::to_rust(r.value) }));
    0
}

/// `Object.getClass()Ljava/lang/Class;`: its class's one class object.
pub unsafe fn object_get_class(this: i64) -> Ret {
    Ret::of(object::class_object(unsafe { object::class_of(this) }))
}
/// `Object.hashCode()I`: the identity hash, the object's address folded to an int (objects never move here, so it stays the same for the object's life, as Java requires).
pub fn object_hash_code(this: i64) -> Ret {
    Ret::of(i64::from(((this >> 3) ^ (this >> 35)) as i32))
}
/// `Object.equals(Ljava/lang/Object;)Z`: identity.
pub fn object_equals(this: i64, other: i64) -> Ret {
    Ret::of((this == other) as i64)
}
/// `Object.toString()Ljava/lang/String;` as its class has it: the override where the class has one (the library's callback), else Object's own: the class's name, "@", the identity hash in hex.
pub unsafe fn object_to_string(this: i64) -> Ret {
    if unsafe { object::class_of(this) } == abi::STRING {
        return Ret::of(this);
    }
    if let Some(r) = unsafe { object::call(abi::TO_STRING, this, [0; 4]) } {
        return r;
    }
    unsafe { object_own_to_string(this) }
}
/// Object's own `toString`, the one a class without an override has.
pub unsafe fn object_own_to_string(this: i64) -> Ret {
    let class = unsafe { object::class_of(this) };
    // The library's own classes whose toString Java defines otherwise: a string is itself, a throwable its name and message, a box its value.
    if class == abi::STRING {
        return Ret::of(this);
    }
    if object::extends(class, abi::THROWABLE_ID) {
        return unsafe { throwable_to_string(this) };
    }
    if class == object::id(abi::INTEGER) {
        return jstring::value_of_int(unsafe { word(this, VALUE) });
    }
    if class == object::id(abi::LONG) {
        return jstring::value_of_long(unsafe { word(this, VALUE) });
    }
    if class == object::id(abi::BOOLEAN) {
        return jstring::value_of_bool(unsafe { word(this, VALUE) });
    }
    let name = unsafe { jstring::to_rust(object::class_name(class)) };
    let h = object_hash_code(this).value as u32;
    Ret::of(jstring::from_str(&alloc::format!("{name}@{h:x}")))
}
/// `Object.notify()V`, `notifyAll()V`: one thread per process today, so there is no waiter to wake.
pub fn object_notify(_this: i64) -> i64 {
    0
}

/// `Class.getName()Ljava/lang/String;`.
pub unsafe fn class_get_name(this: i64) -> Ret {
    Ret::of(object::class_name(unsafe { object::class_of_object(this) }))
}
/// `Class.getSimpleName()Ljava/lang/String;`: the name after the last `.` and `$` (an array's its element's with "[]").
pub unsafe fn class_get_simple_name(this: i64) -> Ret {
    let name = unsafe { jstring::to_rust(object::class_name(object::class_of_object(this))) };
    let tail = name.rsplit(['.', '$']).next().unwrap_or(&name);
    Ret::of(jstring::from_str(tail))
}
/// `Class.isInstance(Ljava/lang/Object;)Z` for a class (not an interface): by superclasses.
pub unsafe fn class_is_instance(this: i64, obj: i64) -> Ret {
    if obj == 0 {
        return Ret::of(0);
    }
    Ret::of(object::extends(unsafe { object::class_of(obj) }, unsafe { object::class_of_object(this) }) as i64)
}
/// `Class.desiredAssertionStatus()Z`: assertions are off, as on Android.
pub fn class_desired_assertion_status(_this: i64) -> Ret {
    Ret::of(0)
}

/// The boxes' area: word 0 the value.
pub const VALUE: usize = 0;

/// A new box of the class `which` (abi.rs `INTEGER`, `LONG`, `BOOLEAN`) holding `v`.
fn boxed(which: usize, v: i64) -> i64 {
    let b = object::new(object::id(which));
    unsafe { set_word(b, VALUE, v) };
    b
}
/// `Integer.valueOf(I)Ljava/lang/Integer;`: a new box (Java caches -128 to 127; identity of boxes is not the API's promise outside that range, and an app that compares boxes by identity inside it is caught by this: said here, not hidden).
pub fn integer_value_of(v: i64) -> Ret {
    Ret::of(boxed(abi::INTEGER, v))
}
/// `Integer.<init>(I)V`, `Long.<init>(J)V`, `Boolean.<init>(Z)V`.
pub unsafe fn box_init(this: i64, v: i64) -> i64 {
    unsafe { set_word(this, VALUE, v) };
    0
}
/// `Integer.intValue()I`, `Long.longValue()J`, `Boolean.booleanValue()Z`, and `Number`'s for these boxes.
pub unsafe fn box_value(this: i64) -> Ret {
    Ret::of(unsafe { word(this, VALUE) })
}
/// `Number.intValue()I` of an Integer or a Long (its low 32 bits, sign-extended, as Java's narrowing).
pub unsafe fn number_int_value(this: i64) -> Ret {
    Ret::of(i64::from(unsafe { word(this, VALUE) } as i32))
}
/// `Integer.hashCode()I`, `Integer.toString()`, `Integer.equals(Object)`.
pub unsafe fn integer_hash_code(this: i64) -> Ret {
    Ret::of(unsafe { word(this, VALUE) })
}
pub unsafe fn integer_to_string(this: i64) -> Ret {
    jstring::value_of_int(unsafe { word(this, VALUE) })
}
pub unsafe fn box_equals(this: i64, other: i64) -> Ret {
    Ret::of((other != 0 && unsafe { object::class_of(other) == object::class_of(this) && word(other, VALUE) == word(this, VALUE) }) as i64)
}
/// `Long.valueOf(J)Ljava/lang/Long;`.
pub fn long_value_of(v: i64) -> Ret {
    Ret::of(boxed(abi::LONG, v))
}
/// `Long.hashCode()I`: the value's two halves xored, as Java's.
pub unsafe fn long_hash_code(this: i64) -> Ret {
    let v = unsafe { word(this, VALUE) };
    Ret::of(i64::from((v ^ (v >> 32)) as i32))
}
/// `Boolean.valueOf(Z)Ljava/lang/Boolean;`: the TRUE or FALSE box (Java's two, so identity holds as Java's does).
pub fn boolean_value_of(v: i64) -> Ret {
    Ret::of(if v != 0 { boolean_true().value } else { boolean_false().value })
}
/// The two boxes, made once and rooted (statics of the platform's class).
static mut BOOLEANS: [i64; 2] = [0, 0];
fn boolean_box(v: usize) -> i64 {
    let slots = unsafe { &mut *core::ptr::addr_of_mut!(BOOLEANS) };
    if slots[v] == 0 {
        let b = boxed(abi::BOOLEAN, v as i64);
        #[cfg(not(test))]
        crate::gc::global().root(b);
        slots[v] = b;
    }
    slots[v]
}
/// `Boolean.TRUE:Ljava/lang/Boolean;`, `Boolean.FALSE`.
pub fn boolean_true() -> Ret {
    Ret::of(boolean_box(1))
}
pub fn boolean_false() -> Ret {
    Ret::of(boolean_box(0))
}
/// `Boolean.hashCode()I`: 1231 for true, 1237 for false, as Java's.
pub unsafe fn boolean_hash_code(this: i64) -> Ret {
    Ret::of(if unsafe { word(this, VALUE) } != 0 { 1231 } else { 1237 })
}
/// `Boolean.parseBoolean(Ljava/lang/String;)Z`: "true" in any case.
pub unsafe fn boolean_parse(s: i64) -> Ret {
    if s == 0 {
        return Ret::of(0);
    }
    Ret::of(unsafe { jstring::to_rust(s) }.eq_ignore_ascii_case("true") as i64)
}
/// `Integer.parseInt(Ljava/lang/String;)I`: a NumberFormatException for what is not a decimal int.
pub unsafe fn integer_parse_int(s: i64) -> Ret {
    let text = if s == 0 { None } else { Some(unsafe { jstring::to_rust(s) }) };
    match text.as_deref().map(str::parse::<i32>) {
        Some(Ok(v)) => Ret::of(i64::from(v)),
        _ => Ret::throw(object::throw_named("java.lang.NumberFormatException", s)),
    }
}
/// `Long.parseLong(Ljava/lang/String;)J`.
pub unsafe fn long_parse_long(s: i64) -> Ret {
    let text = if s == 0 { None } else { Some(unsafe { jstring::to_rust(s) }) };
    match text.as_deref().map(str::parse::<i64>) {
        Some(Ok(v)) => Ret::of(v),
        _ => Ret::throw(object::throw_named("java.lang.NumberFormatException", s)),
    }
}
/// `Integer.toHexString(I)Ljava/lang/String;`: unsigned, lower case, as Java's.
pub fn integer_to_hex_string(v: i64) -> Ret {
    Ret::of(jstring::from_str(&alloc::format!("{:x}", v as u32)))
}

/// `Math.max(II)I`, `min(JJ)J`, `max(JJ)J`, `abs(I)I`, `abs(J)J` (Java's: abs of MIN is MIN, two's complement's wrap).
pub fn math_max_i(a: i64, b: i64) -> Ret {
    Ret::of(if a >= b { a } else { b })
}
pub fn math_min_j(a: i64, b: i64) -> Ret {
    Ret::of(if a <= b { a } else { b })
}
pub fn math_max_j(a: i64, b: i64) -> Ret {
    Ret::of(if a >= b { a } else { b })
}
pub fn math_abs_i(a: i64) -> Ret {
    Ret::of(i64::from((a as i32).wrapping_abs()))
}
pub fn math_abs_j(a: i64) -> Ret {
    Ret::of(a.wrapping_abs())
}
/// `Math.abs(F)F`, `abs(D)D`, `floor(D)D`, `ceil(D)D`, `round(F)I`, `round(D)J`, `pow(DD)D`, `log(D)D`, `exp(D)D`.
pub fn math_abs_f(a: f64) -> RetF {
    RetF { value: f64::from((a as f32).abs()), thrown: 0 }
}
pub fn math_abs_d(a: f64) -> RetF {
    RetF { value: a.abs(), thrown: 0 }
}
pub fn math_floor(a: f64) -> RetF {
    RetF { value: libm::floor(a), thrown: 0 }
}
pub fn math_ceil(a: f64) -> RetF {
    RetF { value: libm::ceil(a), thrown: 0 }
}
/// Java's round: floor(x + 1/2), saturating, NaN to 0 (Rust's `as` saturates and takes NaN to 0, exactly).
pub fn math_round_f(a: f64) -> Ret {
    Ret::of(i64::from(libm::floorf(a as f32 + 0.5) as i32))
}
pub fn math_round_d(a: f64) -> Ret {
    Ret::of(libm::floor(a + 0.5) as i64)
}
pub fn math_pow(a: f64, b: f64) -> RetF {
    RetF { value: libm::pow(a, b), thrown: 0 }
}
pub fn math_log(a: f64) -> RetF {
    RetF { value: libm::log(a), thrown: 0 }
}
pub fn math_exp(a: f64) -> RetF {
    RetF { value: libm::exp(a), thrown: 0 }
}

/// The generic timer's count in milliseconds and nanoseconds: the monotonic clock since the device started counting (SystemClock's elapsedRealtime and uptimeMillis, System.nanoTime; ferros does not sleep, so the two clocks are one).
#[cfg(not(test))]
fn ticks_ns() -> i64 {
    let (t, f) = (ferros_sys::now() as u128, ferros_sys::freq() as u128);
    (t * 1_000_000_000 / f) as i64
}
#[cfg(test)]
fn ticks_ns() -> i64 {
    0
}
/// `SystemClock.elapsedRealtime()J`, `uptimeMillis()J`, `elapsedRealtimeNanos()J`, `System.nanoTime()J`.
pub fn elapsed_realtime() -> Ret {
    Ret::of(ticks_ns() / 1_000_000)
}
pub fn elapsed_realtime_nanos() -> Ret {
    Ret::of(ticks_ns())
}
/// `System.identityHashCode(Ljava/lang/Object;)I`: Object's own hash (0 for null).
pub fn identity_hash_code(obj: i64) -> Ret {
    if obj == 0 { Ret::of(0) } else { object_hash_code(obj) }
}
/// `System.getProperty(Ljava/lang/String;)Ljava/lang/String;`: what `setProperty` set, else null (ferros keeps no system properties of its own: a property the app reads and never set is unknown, which null says).
pub unsafe fn system_get_property(key: i64) -> Ret {
    if key == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    let k = unsafe { jstring::units(key) };
    let props = unsafe { &*core::ptr::addr_of!(PROPERTIES) };
    Ret::of(props.iter().find(|(x, _)| unsafe { jstring::units(*x) } == k).map_or(0, |&(_, v)| v))
}
/// `System.getProperty(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;`: the default where unset.
pub unsafe fn system_get_property_default(key: i64, default: i64) -> Ret {
    let r = unsafe { system_get_property(key) };
    if r.thrown != 0 || r.value != 0 { r } else { Ret::of(default) }
}
/// `System.setProperty(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;`: kept for this process, the previous value answered.
pub unsafe fn system_set_property(key: i64, value: i64) -> Ret {
    if key == 0 || value == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    let prev = unsafe { system_get_property(key) }.value;
    let props = unsafe { &mut *core::ptr::addr_of_mut!(PROPERTIES) };
    let k = unsafe { jstring::units(key) };
    match props.iter_mut().find(|(x, _)| unsafe { jstring::units(*x) } == k) {
        Some(p) => p.1 = value,
        None => {
            #[cfg(not(test))]
            {
                crate::gc::global().root(key);
            }
            props.push((key, value));
        }
    }
    #[cfg(not(test))]
    crate::gc::global().root(value);
    Ret::of(prev)
}
/// The properties the app set (linear: a handful).
static mut PROPERTIES: Vec<(i64, i64)> = Vec::new();

/// `System.arraycopy(Ljava/lang/Object;ILjava/lang/Object;II)V`: `n` elements from `src` at `sp` to `dst` at `dp`, as if thru a temporary (overlap allowed), both arrays of one element size.
/// WHY the tests: every index and the count are the app's, and Java throws for a range outside either array, a null array, or arrays whose element types differ in kind.
pub unsafe fn arraycopy(src: i64, sp: i64, dst: i64, dp: i64, n: i64) -> i64 {
    if src == 0 || dst == 0 {
        return object::throw(abi::NULL_POINTER);
    }
    let (sc, dc) = unsafe { (object::class_of(src), object::class_of(dst)) };
    let (ss, ds) = (object::element_size(sc), object::element_size(dc));
    if ss == 0 || ss != ds || object::is_ref_array(sc) != object::is_ref_array(dc) {
        return object::throw_named("java.lang.ArrayStoreException", 0);
    }
    let (sl, dl) = unsafe { (word(src, 0), word(dst, 0)) };
    if sp < 0 || dp < 0 || n < 0 || sp + n > sl || dp + n > dl {
        return object::throw_named("java.lang.ArrayIndexOutOfBoundsException", 0);
    }
    let size = ss as usize;
    unsafe { core::ptr::copy((src as *const u8).add(16 + size * sp as usize), (dst as *mut u8).add(16 + size * dp as usize), size * n as usize) };
    0
}

/// The one Runtime object (`Runtime.getRuntime()`), made at first use and rooted.
static mut RUNTIME: i64 = 0;
pub fn runtime_get_runtime() -> Ret {
    let r = unsafe { &mut *core::ptr::addr_of_mut!(RUNTIME) };
    if *r == 0 {
        *r = object::new(object::id_named("java.lang.Runtime"));
        #[cfg(not(test))]
        crate::gc::global().root(*r);
    }
    Ret::of(*r)
}
/// `Runtime.availableProcessors()I`: 1, the threads a toka process runs today (docs/TOKA.md: threads are a later stage).
pub fn runtime_available_processors(_this: i64) -> Ret {
    Ret::of(1)
}
/// `Runtime.maxMemory()J`, `totalMemory()J`, `freeMemory()J`: the collector's heap (no ceiling: the arc grows as the app uses it, so the most is what the device holds, said as the largest long).
pub fn runtime_max_memory(_this: i64) -> Ret {
    Ret::of(i64::MAX)
}

/// The one Thread object (`Thread.currentThread()`), the process's one thread, made at first use and rooted.
static mut THREAD: i64 = 0;
pub fn thread_current() -> Ret {
    let t = unsafe { &mut *core::ptr::addr_of_mut!(THREAD) };
    if *t == 0 {
        *t = object::new(object::id_named("java.lang.Thread"));
        #[cfg(not(test))]
        crate::gc::global().root(*t);
    }
    Ret::of(*t)
}
/// `Thread.interrupted()Z`, `isInterrupted()Z`: nothing interrupts the one thread.
pub fn thread_interrupted() -> Ret {
    Ret::of(0)
}

/// `Character.isWhitespace(C)Z` (Java's: a space, line or paragraph separator but no non-breaking one, or a control from tab to the separators), `isDigit(C)Z`, `isLetter(C)Z`, `toLowerCase(C)C`, `toUpperCase(C)C`: by Rust's char tables, a mapping to several characters kept as the first.
pub fn character_is_whitespace(c: i64) -> Ret {
    Ret::of(char::from_u32(c as u32).is_some_and(|x| x.is_whitespace() && x != '\u{a0}' && x != '\u{2007}' && x != '\u{202f}') as i64)
}
pub fn character_is_digit(c: i64) -> Ret {
    Ret::of(char::from_u32(c as u32).is_some_and(|x| x.is_numeric()) as i64)
}
pub fn character_is_letter(c: i64) -> Ret {
    Ret::of(char::from_u32(c as u32).is_some_and(|x| x.is_alphabetic()) as i64)
}
pub fn character_to_lower(c: i64) -> Ret {
    Ret::of(char::from_u32(c as u32).and_then(|x| x.to_lowercase().next()).map_or(c, |x| x as i64))
}
pub fn character_to_upper(c: i64) -> Ret {
    Ret::of(char::from_u32(c as u32).and_then(|x| x.to_uppercase().next()).map_or(c, |x| x as i64))
}

/// `a.equals(b)` as `a`'s class has it: its override (the library's callback), else the library's own for its class (a string's units, a box's value), else identity.
pub unsafe fn object_equals_dispatch(a: i64, b: i64) -> Ret {
    if let Some(r) = unsafe { object::call(abi::EQUALS, a, [b, 0, 0, 0]) } {
        return r;
    }
    let class = unsafe { object::class_of(a) };
    if class == abi::STRING {
        return unsafe { jstring::equals(a, b) };
    }
    if class == object::id(abi::INTEGER) || class == object::id(abi::LONG) || class == object::id(abi::BOOLEAN) {
        return unsafe { box_equals(a, b) };
    }
    object_equals(a, b)
}

/// `a.hashCode()` as `a`'s class has it: its override, else the library's own for its class, else the identity hash.
pub unsafe fn object_hash_dispatch(a: i64) -> Ret {
    if let Some(r) = unsafe { object::call(abi::HASH_CODE, a, [0; 4]) } {
        return r;
    }
    let class = unsafe { object::class_of(a) };
    if class == abi::STRING {
        return unsafe { jstring::hash_code(a) };
    }
    if class == object::id(abi::INTEGER) || class == object::id(abi::BOOLEAN) {
        return if class == object::id(abi::BOOLEAN) { unsafe { boolean_hash_code(a) } } else { unsafe { integer_hash_code(a) } };
    }
    if class == object::id(abi::LONG) {
        return unsafe { long_hash_code(a) };
    }
    object_hash_code(a)
}

/// `Character.digit(II)I`: the digit's value in the radix (2 to 36, Java's ASCII digits and letters), or -1.
pub fn character_digit(c: i64, radix: i64) -> Ret {
    let v = char::from_u32(c as u32).and_then(|x| if (2..=36).contains(&radix) { x.to_digit(radix as u32) } else { None });
    Ret::of(v.map_or(-1, i64::from))
}
/// `Integer.numberOfLeadingZeros(I)I`, `Integer.rotateLeft(II)I` (the distance modulo 32, as Java's).
pub fn integer_number_of_leading_zeros(v: i64) -> Ret {
    Ret::of(i64::from((v as u32).leading_zeros()))
}
pub fn integer_rotate_left(v: i64, d: i64) -> Ret {
    Ret::of(i64::from((v as u32).rotate_left((d & 31) as u32) as i32))
}
/// `Thread.yield()V`: the one thread has nothing to yield to.
pub fn thread_yield() -> i64 {
    0
}
/// `Thread.interrupt()V`: nothing waits on the one thread's interrupt, so there is nothing to wake; `interrupted()` stays false (said: an app that interrupts itself and reads the flag back sees no flag).
pub fn thread_interrupt(_this: i64) -> i64 {
    0
}
/// `Class.cast(Ljava/lang/Object;)Ljava/lang/Object;`: the object where it is one of the class (by superclasses, or by its interface table where the class is an interface), else ClassCastException; null passes.
pub unsafe fn class_cast(this: i64, obj: i64) -> Ret {
    if obj == 0 {
        return Ret::of(0);
    }
    let (want, class) = unsafe { (object::class_of_object(this), object::class_of(obj)) };
    if object::extends(class, want) || object::implements(class, want) {
        Ret::of(obj)
    } else {
        Ret::throw(object::throw(abi::CLASS_CAST))
    }
}
/// `Class.isArray()Z`.
pub unsafe fn class_is_array(this: i64) -> Ret {
    Ret::of((object::element_size(unsafe { object::class_of_object(this) }) != 0) as i64)
}
/// `System.currentTimeMillis()J`: Eagle time (ferros_sys `eagle_time`) turned into the milliseconds since 1970-01-01 00:00:00 UTC that Java's API defines the call's answer as, a value handed to the app and never stored by ferros; 0 (Java's epoch) until the kernel has read the clock.
/// This is Java's definition and the only conversion from Eagle time to that count in ferros: every java.util date of this library (jtime.rs) starts from the number this hands the app.
#[cfg(not(test))]
pub fn current_time_millis() -> Ret {
    // Java's epoch as an Eagle second.
    const JAVA_EPOCH_EAGLE: i64 = ferros_sys::eagle_from_civil(1970, 1, 1, 0, 0, 0);
    Ret::of(ferros_sys::eagle_time().map_or(0, |(s, t, hz)| (s - JAVA_EPOCH_EAGLE) * 1000 + (t * 1000 / hz) as i64))
}
#[cfg(test)]
pub fn current_time_millis() -> Ret {
    Ret::of(0)
}

/// `android.util.Log`'s levels' letters, by priority (2 verbose to 7 assert, Android's numbers).
fn level_letter(p: i64) -> char {
    match p {
        2 => 'V',
        3 => 'D',
        4 => 'I',
        5 => 'W',
        6 => 'E',
        _ => 'A',
    }
}
/// One log line on the console: `android: log <level> <tag>: <message>` (and the throwable's class and message where one is given); the bytes written, as Android's answers.
unsafe fn log_line(priority: i64, tag: i64, msg: i64, tr: i64) -> Ret {
    let text = |s: i64| if s == 0 { alloc::string::String::from("null") } else { unsafe { jstring::to_rust(s) } };
    let mut line = alloc::format!("android: log {} {}: {}", level_letter(priority), text(tag), text(msg));
    if tr != 0 {
        let t = unsafe { throwable_to_string(tr) };
        line.push_str(&alloc::format!(" ({})", unsafe { jstring::to_rust(t.value) }));
    }
    crate::say_line(&line);
    Ret::of(line.len() as i64)
}
/// `Log.v`, `d`, `i`, `w`, `e` (`(Ljava/lang/String;Ljava/lang/String;)I` and with a Throwable), `Log.w(Ljava/lang/String;Ljava/lang/Throwable;)I`, `Log.wtf`, `Log.println(ILjava/lang/String;Ljava/lang/String;)I`.
pub unsafe fn log_v(tag: i64, msg: i64) -> Ret {
    unsafe { log_line(2, tag, msg, 0) }
}
pub unsafe fn log_d(tag: i64, msg: i64) -> Ret {
    unsafe { log_line(3, tag, msg, 0) }
}
pub unsafe fn log_i(tag: i64, msg: i64) -> Ret {
    unsafe { log_line(4, tag, msg, 0) }
}
pub unsafe fn log_w(tag: i64, msg: i64) -> Ret {
    unsafe { log_line(5, tag, msg, 0) }
}
pub unsafe fn log_e(tag: i64, msg: i64) -> Ret {
    unsafe { log_line(6, tag, msg, 0) }
}
pub unsafe fn log_w_tr(tag: i64, msg: i64, tr: i64) -> Ret {
    unsafe { log_line(5, tag, msg, tr) }
}
pub unsafe fn log_e_tr(tag: i64, msg: i64, tr: i64) -> Ret {
    unsafe { log_line(6, tag, msg, tr) }
}
pub unsafe fn log_d_tr(tag: i64, msg: i64, tr: i64) -> Ret {
    unsafe { log_line(3, tag, msg, tr) }
}
pub unsafe fn log_i_tr(tag: i64, msg: i64, tr: i64) -> Ret {
    unsafe { log_line(4, tag, msg, tr) }
}
pub unsafe fn log_w_only_tr(tag: i64, tr: i64) -> Ret {
    unsafe { log_line(5, tag, 0, tr) }
}
pub unsafe fn log_wtf(tag: i64, msg: i64) -> Ret {
    unsafe { log_line(7, tag, msg, 0) }
}
pub unsafe fn log_wtf_tr(tag: i64, msg: i64, tr: i64) -> Ret {
    unsafe { log_line(7, tag, msg, tr) }
}
pub unsafe fn log_println(priority: i64, tag: i64, msg: i64) -> Ret {
    unsafe { log_line(priority, tag, msg, 0) }
}
/// `Log.isLoggable(Ljava/lang/String;I)Z`: INFO and above, Android's default for a tag no property sets.
pub fn log_is_loggable(_tag: i64, level: i64) -> Ret {
    Ret::of((level >= 4) as i64)
}
/// `Log.getStackTraceString(Ljava/lang/Throwable;)Ljava/lang/String;`: the throwable's own line (no trace is kept), the empty string for null.
pub unsafe fn log_stack_trace_string(tr: i64) -> Ret {
    if tr == 0 { Ret::of(jstring::from_str("")) } else { unsafe { throwable_to_string(tr) } }
}

/// `Build`'s strings: ferros's own answers (a device of the ferros project; no Google build).
pub fn build_fingerprint() -> Ret {
    Ret::of(jstring::from_str("ferros/ferros/ferros:14/ferros/0:user/release-keys"))
}
pub fn build_ferros() -> Ret {
    Ret::of(jstring::from_str("ferros"))
}
pub fn build_type() -> Ret {
    Ret::of(jstring::from_str("user"))
}
pub fn build_version_release() -> Ret {
    Ret::of(jstring::from_str("14"))
}

/// `StringBuilder.insert(ILjava/lang/String;)…` and `insert(IC)`: at the index (StringIndexOutOfBoundsException outside the builder).
/// WHY the bounds test: the index is the app's.
pub unsafe fn builder_insert_string(this: i64, at: i64, s: i64) -> Ret {
    let b = unsafe { jstring::builder(this) };
    if at < 0 || at as usize > b.len() {
        return Ret::throw(object::throw_named("java.lang.StringIndexOutOfBoundsException", 0));
    }
    let u: alloc::vec::Vec<u16> = if s == 0 { "null".encode_utf16().collect() } else { unsafe { jstring::units(s) }.to_vec() };
    let at = at as usize;
    b.splice(at..at, u);
    Ret::of(this)
}
pub unsafe fn builder_insert_char(this: i64, at: i64, c: i64) -> Ret {
    let b = unsafe { jstring::builder(this) };
    if at < 0 || at as usize > b.len() {
        return Ret::throw(object::throw_named("java.lang.StringIndexOutOfBoundsException", 0));
    }
    b.insert(at as usize, c as u16);
    Ret::of(this)
}

/// A primitive type's class object, by its name (`int`).
fn primitive(name: &str) -> Ret {
    Ret::of(object::class_object(object::id_named(name)))
}
/// `Integer.TYPE`, `Long.TYPE`, `Boolean.TYPE`, `Byte.TYPE`, `Character.TYPE`, `Short.TYPE`, `Float.TYPE`, `Double.TYPE`, `Void.TYPE`.
pub fn type_int() -> Ret {
    primitive("int")
}
pub fn type_long() -> Ret {
    primitive("long")
}
pub fn type_boolean() -> Ret {
    primitive("boolean")
}
pub fn type_byte() -> Ret {
    primitive("byte")
}
pub fn type_char() -> Ret {
    primitive("char")
}
pub fn type_short() -> Ret {
    primitive("short")
}
pub fn type_float() -> Ret {
    primitive("float")
}
pub fn type_double() -> Ret {
    primitive("double")
}
pub fn type_void() -> Ret {
    primitive("void")
}
/// `Class.isPrimitive()Z`: one of the nine (their names have no dot and no bracket).
pub unsafe fn class_is_primitive(this: i64) -> Ret {
    let name = unsafe { jstring::to_rust(object::class_name(object::class_of_object(this))) };
    Ret::of(["boolean", "byte", "char", "short", "int", "long", "float", "double", "void"].contains(&name.as_str()) as i64)
}
/// `Class.isAssignableFrom(Ljava/lang/Class;)Z`: the other class is this one or below it (by superclasses, or by its interface table where this is an interface).
pub unsafe fn class_is_assignable_from(this: i64, other: i64) -> Ret {
    if other == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    let (want, c) = unsafe { (object::class_of_object(this), object::class_of_object(other)) };
    Ret::of((object::extends(c, want) || object::implements(c, want)) as i64)
}

/// The boxes the library makes by name (Double, Float, Byte, Short, Character): word 0 the value (a double's or a float's bits).
fn boxed_named(name: &str, v: i64) -> i64 {
    let b = object::new(object::id_named(name));
    unsafe { set_word(b, VALUE, v) };
    b
}
/// `Double.valueOf(D)…`, `Float.valueOf(F)…`, `Byte.valueOf(B)…`, `Short.valueOf(S)…`, `Character.valueOf(C)…`.
pub fn double_value_of(v: f64) -> Ret {
    Ret::of(boxed_named("java.lang.Double", v.to_bits() as i64))
}
pub fn float_value_of(v: f64) -> Ret {
    Ret::of(boxed_named("java.lang.Float", i64::from((v as f32).to_bits())))
}
pub fn byte_value_of(v: i64) -> Ret {
    Ret::of(boxed_named("java.lang.Byte", v))
}
pub fn short_value_of(v: i64) -> Ret {
    Ret::of(boxed_named("java.lang.Short", v))
}
pub fn character_value_of(v: i64) -> Ret {
    Ret::of(boxed_named("java.lang.Character", v))
}
/// `Double.doubleValue()D`, `Float.floatValue()F`, `Number.doubleValue()D` of a Double.
pub unsafe fn double_value(this: i64) -> RetF {
    RetF { value: f64::from_bits(unsafe { word(this, VALUE) } as u64), thrown: 0 }
}
pub unsafe fn float_value(this: i64) -> RetF {
    RetF { value: f64::from(f32::from_bits(unsafe { word(this, VALUE) } as u32)), thrown: 0 }
}
/// `Double.doubleToLongBits(D)J` (every NaN as Java's one NaN), `doubleToRawLongBits(D)J`, `longBitsToDouble(J)D`, `Float.floatToIntBits(F)I`, `intBitsToFloat(I)F`.
pub fn double_to_long_bits(v: f64) -> Ret {
    Ret::of(if v.is_nan() { 0x7ff8_0000_0000_0000 } else { v.to_bits() as i64 })
}
pub fn double_to_raw_long_bits(v: f64) -> Ret {
    Ret::of(v.to_bits() as i64)
}
pub fn long_bits_to_double(v: i64) -> RetF {
    RetF { value: f64::from_bits(v as u64), thrown: 0 }
}
pub fn float_to_int_bits(v: f64) -> Ret {
    let f = v as f32;
    Ret::of(i64::from(if f.is_nan() { 0x7fc0_0000 } else { f.to_bits() as i32 }))
}
pub fn int_bits_to_float(v: i64) -> RetF {
    RetF { value: f64::from(f32::from_bits(v as u32)), thrown: 0 }
}
/// `Double.compare(DD)I` and `Double.compareTo`: Java's total order (-0 below +0, NaN above all and equal to itself).
pub fn double_compare(a: f64, b: f64) -> Ret {
    let key = |x: f64| {
        let bits = (if x.is_nan() { f64::NAN } else { x }).to_bits() as i64;
        bits ^ (((bits >> 63) as u64) >> 1) as i64
    };
    Ret::of(match key(a).cmp(&key(b)) {
        core::cmp::Ordering::Less => -1,
        core::cmp::Ordering::Equal => 0,
        core::cmp::Ordering::Greater => 1,
    })
}
pub unsafe fn double_compare_to(this: i64, other: i64) -> Ret {
    if other == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    double_compare(f64::from_bits(unsafe { word(this, VALUE) } as u64), f64::from_bits(unsafe { word(other, VALUE) } as u64))
}
/// `Integer.compare(II)I`, `Long.compare(JJ)J`, `Long.compareTo(Ljava/lang/Long;)I`, `Integer.compareTo`, `Boolean.compareTo(Ljava/lang/Boolean;)I` (false below true).
pub fn int_compare(a: i64, b: i64) -> Ret {
    Ret::of(a.cmp(&b) as i64)
}
pub unsafe fn box_compare_to(this: i64, other: i64) -> Ret {
    if other == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    Ret::of(unsafe { word(this, VALUE).cmp(&word(other, VALUE)) } as i64)
}
/// `Byte.byteValue()B`, `Short.shortValue()S`, `Character.charValue()C`: the value as its box holds it.
pub unsafe fn small_value(this: i64) -> Ret {
    Ret::of(unsafe { word(this, VALUE) })
}
/// `StrictMath.log(D)D`, `sqrt(D)D`: libm's, fdlibm's line, which StrictMath is defined by.
pub fn strict_log(v: f64) -> RetF {
    RetF { value: libm::log(v), thrown: 0 }
}
pub fn strict_sqrt(v: f64) -> RetF {
    RetF { value: libm::sqrt(v), thrown: 0 }
}
/// `Boolean.getBoolean(Ljava/lang/String;)Z`: the system property of that name is "true".
pub unsafe fn boolean_get_boolean(name: i64) -> Ret {
    if name == 0 {
        return Ret::of(0);
    }
    let v = unsafe { system_get_property(name) }.value;
    if v == 0 { Ret::of(0) } else { unsafe { boolean_parse(v) } }
}
/// `System.getSecurityManager()…`: none, as on Android.
pub fn system_get_security_manager() -> Ret {
    Ret::of(0)
}
/// `AssertionError.<init>(Ljava/lang/Object;)V`: the message the object's string, the cause the object where it is a throwable, as Java's.
pub unsafe fn assertion_error_init(this: i64, detail: i64) -> i64 {
    let m = unsafe { jstring::value_of_object(detail) };
    if m.thrown != 0 {
        return m.thrown;
    }
    let cause = if detail != 0 && object::extends(unsafe { object::class_of(detail) }, abi::THROWABLE_ID) { detail } else { 0 };
    unsafe { throwable_init_message_cause(this, m.value, cause) }
}

/// `StrictMode.getThreadPolicy()…`, `getVmPolicy()…`, their builders and `setThreadPolicy`, `setVmPolicy`: ferros runs no StrictMode checks, so a policy is an object that asks for nothing, and setting one changes nothing.
pub fn strict_policy() -> Ret {
    Ret::of(object::new(object::id_named("android.os.StrictMode$ThreadPolicy")))
}
pub fn strict_vm_policy() -> Ret {
    Ret::of(object::new(object::id_named("android.os.StrictMode$VmPolicy")))
}
pub fn strict_set(_policy: i64) -> i64 {
    0
}
pub fn strict_builder_init(_this: i64) -> i64 {
    0
}
pub fn strict_builder_init_from(_this: i64, _policy: i64) -> i64 {
    0
}
pub fn strict_builder_self(this: i64) -> Ret {
    Ret::of(this)
}
pub fn strict_builder_build_thread(_this: i64) -> Ret {
    strict_policy()
}
pub fn strict_builder_build_vm(_this: i64) -> Ret {
    strict_vm_policy()
}
/// A builder's member taking words it keeps none of (`penaltyListener(Executor, listener)`, `setClassInstanceLimit(Class, int)`): the builder.
pub fn strict_builder_self_two(this: i64, _a: i64, _b: i64) -> Ret {
    Ret::of(this)
}
/// `StrictMode.allowThreadDiskReads()…`, `allowThreadDiskWrites()…`: the policy before, as Java's (ferros keeps none, so a policy of nothing).
pub fn strict_allow() -> Ret {
    strict_policy()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Double.compare's total order: -0 below +0, NaN above infinity and equal to itself, negatives by magnitude.
    #[test]
    fn doubles_compare_as_java_does() {
        let c = |a: f64, b: f64| double_compare(a, b).value;
        assert_eq!(c(-0., 0.), -1);
        assert_eq!(c(f64::NAN, f64::INFINITY), 1);
        assert_eq!(c(f64::NAN, f64::NAN), 0);
        assert_eq!(c(-2., -1.), -1);
        assert_eq!(c(1., 1.), 0);
        assert_eq!(double_to_long_bits(f64::NAN).value, 0x7ff8_0000_0000_0000);
    }
}

/// `Long.getLong(Ljava/lang/String;J)Ljava/lang/Long;`: ferros has no system properties holding numbers (`System.getProperty` answers only the few the library knows), so the default, boxed.
pub fn long_get_long(_name: i64, default: i64) -> Ret {
    long_value_of(default)
}
/// `Build.TAGS` ("release-keys": a ferros image is signed with its project's key, not a test key), `DISPLAY` (the build's name, ferros), `CPU_ABI` ("arm64-v8a"), `SUPPORTED_ABIS` (that one alone: a kist is aarch64 code), `SUPPORTED_32_BIT_ABIS` (none).
pub fn build_tags() -> Ret {
    Ret::of(jstring::from_str("release-keys"))
}
pub fn build_cpu_abi() -> Ret {
    Ret::of(jstring::from_str("arm64-v8a"))
}
pub fn build_supported_abis() -> Ret {
    let a = object::new_array(object::id_named("[Ljava.lang.String;"), 1, 8);
    unsafe { set_word(a, 1, jstring::from_str("arm64-v8a")) };
    Ret::of(a)
}
pub fn build_no_abis() -> Ret {
    Ret::of(object::new_array(object::id_named("[Ljava.lang.String;"), 0, 8))
}
