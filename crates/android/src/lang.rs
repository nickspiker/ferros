//! java.lang and java.util: `Object`'s constructor, `Math`'s members, `Random` (Java's own generator, bit for bit), and `ArrayList` over a Rust `Vec`.
//! An ArrayList's opaque word 0 holds a pointer to its `Vec<i64>` (each element a reference), made by its constructor; the collector traces its elements (`elements`) and frees it with the list (`free_list`).

use crate::object::{self, set_word, word};
use crate::{Ret, RetF, abi};
use alloc::boxed::Box;
use alloc::vec::Vec;

/// `ArrayList`'s area: word 0 its elements.
const LIST: usize = 0;

/// `java.lang.Object.<init>()V`: nothing to set up.
pub fn object_init(_this: i64) -> i64 {
    0
}

/// `java.lang.Math.min(FF)F`, as Java defines it: a NaN if either is, -0 below +0, else the lesser (toka passes a float promoted to an f64, exactly).
pub fn math_min_f(a: f64, b: f64) -> RetF {
    let (a, b) = (a as f32, b as f32);
    let v = if a.is_nan() || b.is_nan() {
        f32::NAN
    } else if a == 0. && b == 0. {
        // The two zeros compare equal; Java's answer is the negative one if either is.
        f32::from_bits(a.to_bits() | b.to_bits())
    } else if a <= b {
        a
    } else {
        b
    };
    RetF { value: f64::from(v), thrown: 0 }
}

/// `java.lang.Math.max(FF)F`, as Java defines it: a NaN if either is, +0 above -0, else the greater.
pub fn math_max_f(a: f64, b: f64) -> RetF {
    let (a, b) = (a as f32, b as f32);
    let v = if a.is_nan() || b.is_nan() {
        f32::NAN
    } else if a == 0. && b == 0. {
        // The positive zero if either is.
        f32::from_bits(a.to_bits() & b.to_bits())
    } else if a >= b {
        a
    } else {
        b
    };
    RetF { value: f64::from(v), thrown: 0 }
}

/// `java.lang.Math.min(II)I`.
pub fn math_min_i(a: i64, b: i64) -> Ret {
    Ret::of(if a <= b { a } else { b })
}

/// `java.lang.Math.sqrt(D)D`: IEEE's square root, correctly rounded, as Java's.
pub fn math_sqrt(a: f64) -> RetF {
    RetF { value: libm::sqrt(a), thrown: 0 }
}

/// `java.lang.Math.cos(D)D`: libm's (fdlibm's line, as Java's StrictMath), within Java's one ulp.
pub fn math_cos(a: f64) -> RetF {
    RetF { value: libm::cos(a), thrown: 0 }
}

/// `java.lang.Math.sin(D)D`.
pub fn math_sin(a: f64) -> RetF {
    RetF { value: libm::sin(a), thrown: 0 }
}

/// `java.lang.Math.atan2(DD)D`.
pub fn math_atan2(y: f64, x: f64) -> RetF {
    RetF { value: libm::atan2(y, x), thrown: 0 }
}

/// `java.util.Random`'s area: word 0 its 48-bit seed.
const SEED: usize = 0;
/// Java's linear congruential generator (java.util.Random's own constants, so a seeded sequence is Java's): seed × MULTIPLIER + ADDEND, modulo 2^48.
const MULTIPLIER: i64 = 0x5_DEEC_E66D;
const ADDEND: i64 = 0xB;
const MASK: i64 = (1 << 48) - 1;

/// `java.util.Random.<init>()V`: seeded from the generic timer's count, which differs at every start (Java seeds from its clock the same way); a generator for an app's play, never for keys.
///
/// # Safety
/// `this` is a Random object (all these: their receiver is one).
pub unsafe fn random_init(this: i64) -> i64 {
    #[cfg(target_os = "none")]
    let t = ferros_sys::now() as i64;
    // The host's builds (the tests) have no device timer: a fixed seed.
    #[cfg(not(target_os = "none"))]
    let t = 42;
    unsafe { random_init_seed(this, t) }
}

/// `java.util.Random.<init>(J)V`: Java's scramble of the seed.
///
/// # Safety
/// As `random_init`.
pub unsafe fn random_init_seed(this: i64, seed: i64) -> i64 {
    unsafe { set_word(this, SEED, (seed ^ MULTIPLIER) & MASK) };
    0
}

/// The generator's next `bits` bits, as Java's `next(int)`.
///
/// # Safety
/// As `random_init`.
pub unsafe fn random_next_bits(this: i64, bits: u32) -> i32 {
    // Java's arithmetic: the product wraps in 64 bits and is kept to 48, so the wrapping multiply is the algorithm, not a guard.
    let s = unsafe { word(this, SEED) }.wrapping_mul(MULTIPLIER).wrapping_add(ADDEND) & MASK;
    unsafe { set_word(this, SEED, s) };
    (s >> (48 - bits)) as i32
}

/// `java.util.Random.nextFloat()F`: 24 bits over 2^24, in [0, 1).
///
/// # Safety
/// As `random_init`.
pub unsafe fn random_next_float(this: i64) -> RetF {
    let v = unsafe { random_next_bits(this, 24) } as f32 / (1u32 << 24) as f32;
    RetF { value: f64::from(v), thrown: 0 }
}

/// `java.util.Random.nextInt()I`: 32 bits.
///
/// # Safety
/// As `random_init`.
pub unsafe fn random_next_int(this: i64) -> Ret {
    Ret::of(i64::from(unsafe { random_next_bits(this, 32) }))
}

/// The list's elements.
///
/// # Safety
/// `this` is an ArrayList whose constructor ran (Java runs a constructor before any other member).
pub unsafe fn list<'a>(this: i64) -> &'a mut Vec<i64> {
    unsafe { &mut *(word(this, LIST) as *mut Vec<i64>) }
}

/// The list's elements, for the collector: none before its constructor ran (the object made, `<init>` not yet called, when a collection came between).
///
/// # Safety
/// `this` is an ArrayList object (or an app subclass's).
pub unsafe fn elements<'a>(this: i64) -> &'a [i64] {
    let v = unsafe { word(this, LIST) } as *const Vec<i64>;
    if v.is_null() { &[] } else { unsafe { (*v).as_slice() } }
}

/// The list's `Vec` freed, as the collector sweeps a dead list (nothing to free before its constructor ran).
///
/// # Safety
/// As `elements`; the list is dead, never reached again.
pub unsafe fn free_list(this: i64) {
    let v = unsafe { word(this, LIST) } as *mut Vec<i64>;
    if !v.is_null() {
        drop(unsafe { Box::from_raw(v) });
        unsafe { set_word(this, LIST, 0) };
    }
}

/// `java.util.ArrayList.<init>()V`: an empty list.
///
/// # Safety
/// `this` is a new ArrayList object.
pub unsafe fn array_list_init(this: i64) -> i64 {
    let v: Box<Vec<i64>> = Box::new(Vec::new());
    unsafe { set_word(this, LIST, Box::into_raw(v) as i64) };
    0
}

/// `java.util.ArrayList.add(Ljava/lang/Object;)Z`: appended; always true, as Java's says.
///
/// # Safety
/// As `list`.
pub unsafe fn array_list_add(this: i64, element: i64) -> Ret {
    unsafe { list(this) }.push(element);
    Ret::of(1)
}

/// `java.util.ArrayList.get(I)Ljava/lang/Object;`: the element at `index`, or an IndexOutOfBoundsException.
/// WHY the bounds check: the index is the app's value, and Java's semantics demand the exception for one outside the list; unchecked, the read would land past the Vec's buffer.
/// PROOF it is needed: PadView.onDraw indexes the list by a loop counter it bounds by `size()` itself, but nothing stops any app's code from passing any int.
///
/// # Safety
/// As `list`.
pub unsafe fn array_list_get(this: i64, index: i64) -> Ret {
    let v = unsafe { list(this) };
    // A negative int, as an i64, becomes a huge usize: one test covers both ends.
    match v.get(index as usize) {
        Some(&e) => Ret::of(e),
        None => Ret::throw(object::throw(abi::INDEX_OUT_OF_BOUNDS)),
    }
}

/// `java.util.ArrayList.size()I`.
///
/// # Safety
/// As `list`.
pub unsafe fn array_list_size(this: i64) -> Ret {
    Ret::of(unsafe { list(this) }.len() as i64)
}

/// `java.util.ArrayList.clear()V`.
///
/// # Safety
/// As `list`.
pub unsafe fn array_list_clear(this: i64) -> i64 {
    unsafe { list(this) }.clear();
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_holds_what_was_added() {
        let l = object::new(0);
        unsafe {
            assert_eq!(array_list_init(l), 0);
            assert_eq!(array_list_size(l), Ret::of(0));
            assert_eq!(array_list_add(l, 77), Ret::of(1));
            assert_eq!(array_list_add(l, 99), Ret::of(1));
            assert_eq!(array_list_size(l), Ret::of(2));
            assert_eq!(array_list_get(l, 0), Ret::of(77));
            assert_eq!(array_list_get(l, 1), Ret::of(99));
            assert_eq!(array_list_clear(l), 0);
            assert_eq!(array_list_size(l), Ret::of(0));
        }
    }

    #[test]
    fn min_and_max_are_javas() {
        let v = |r: RetF| r.value as f32;
        assert_eq!(v(math_min_f(1., 2.)), 1.);
        assert_eq!(v(math_max_f(1., 2.)), 2.);
        assert!(v(math_min_f(f64::NAN, 2.)).is_nan());
        assert!(v(math_max_f(2., f64::NAN)).is_nan());
        assert_eq!(v(math_min_f(0., -0.)).to_bits(), (-0f32).to_bits());
        assert_eq!(v(math_max_f(-0., 0.)).to_bits(), 0f32.to_bits());
    }

    /// Java's sequence for seed 42, as a JDK 21 printed it: `new Random(42).nextInt()` is -1170105035, the nextFloat after it 0.054665208.
    #[test]
    fn random_is_javas() {
        let r = object::new(0);
        unsafe {
            random_init_seed(r, 42);
            assert_eq!(random_next_int(r), Ret::of(-1170105035));
            let f = random_next_float(r).value as f32;
            assert_eq!(f, 0.054665208);
        }
        assert_eq!(math_min_i(-3, 2), Ret::of(-3));
        assert_eq!(math_sqrt(2.).value, core::f64::consts::SQRT_2);
        assert_eq!(math_atan2(1., 1.).value, core::f64::consts::FRAC_PI_4);
    }

    #[test]
    fn an_index_outside_the_list_throws() {
        let l = object::new(0);
        unsafe {
            array_list_init(l);
            array_list_add(l, 5);
            for bad in [1i64, -1, i64::from(i32::MAX), i64::from(i32::MIN)] {
                let r = array_list_get(l, bad);
                assert_eq!(r.value, 0);
                assert_ne!(r.thrown, 0);
                assert_eq!(object::class_of(r.thrown), abi::INDEX_OUT_OF_BOUNDS);
            }
        }
    }
}

/// Whether a class keeps its elements as the library's list (an ArrayList, a CopyOnWriteArrayList, or an app class below either).
pub fn is_list_class(class: u32) -> bool {
    [abi::ARRAY_LIST, abi::COW_LIST, abi::ARRAY_DEQUE, abi::LINKED_LIST, abi::PRIORITY_QUEUE].iter().any(|&k| object::extends(class, object::id(k)))
}

/// `java.util.Random.nextInt(I)I`'s value: uniform in [0, bound), Java's algorithm (a power of two by the high bits; otherwise 31 bits, rejected where the last stretch would bias it).
///
/// # Safety
/// As `random_init`; `bound` above 0 (the caller's check).
pub unsafe fn random_bounded(this: i64, bound: i64) -> i64 {
    let n = bound as i32;
    if n & n.wrapping_neg() == n {
        return i64::from(((i64::from(n) * i64::from(unsafe { random_next_bits(this, 31) })) >> 31) as i32);
    }
    loop {
        let bits = unsafe { random_next_bits(this, 31) };
        let val = bits % n;
        // Java's rejection test: the overflow of this int sum is the test itself.
        if bits.wrapping_sub(val).wrapping_add(n - 1) >= 0 {
            return i64::from(val);
        }
    }
}
/// `java.util.Random.nextInt(I)I`: an IllegalArgumentException for a bound not above 0 (Java's).
pub unsafe fn random_next_int_bounded(this: i64, bound: i64) -> Ret {
    if bound <= 0 {
        return Ret::throw(object::throw(abi::ILLEGAL_ARGUMENT));
    }
    Ret::of(unsafe { random_bounded(this, bound) })
}
