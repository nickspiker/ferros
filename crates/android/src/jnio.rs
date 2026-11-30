//! java.nio's ByteBuffer and ByteOrder (docs/APK.md "The library"): a buffer over a byte[] (the app's own where it wraps one, a new one where it allocates), Java's position, limit, mark and capacity, its order big-endian until set, its typed reads and writes at the position or at an index; a BufferUnderflowException or BufferOverflowException past the limit, an IndexOutOfBoundsException for an index outside it, a ReadOnlyBufferException for a write to a read-only view (Java's).
//! `allocateDirect` gives a buffer over a byte[] too, as Android's does (its direct buffers keep an array the collector does not move; `isDirect` true, `hasArray` true).

use crate::object::{self, set_word, word};
use crate::{Ret, RetF, abi};

/// A buffer's area: word 0 its byte[], 1 its offset in it, 2 its capacity, 3 its position, 4 its limit, 5 its mark (-1 for none), 6 its order (0 big-endian, 1 little), 7 its flags (bit 0 read-only, bit 1 direct).
const ARRAY: usize = 0;
const OFFSET: usize = 1;
const CAPACITY: usize = 2;
const POSITION: usize = 3;
const LIMIT: usize = 4;
const MARK: usize = 5;
const ORDER: usize = 6;
const FLAGS: usize = 7;
const READ_ONLY: i64 = 1;
const DIRECT: i64 = 2;
/// The words of a buffer's area that hold references, for the collector.
pub const BUFFER_REFS: u8 = 1 << ARRAY;

fn npe() -> Ret {
    Ret::throw(object::throw(abi::NULL_POINTER))
}
fn underflow() -> Ret {
    Ret::throw(object::throw_named("java.nio.BufferUnderflowException", 0))
}
fn overflow() -> Ret {
    Ret::throw(object::throw_named("java.nio.BufferOverflowException", 0))
}
fn out_of_bounds() -> Ret {
    Ret::throw(object::throw(abi::INDEX_OUT_OF_BOUNDS))
}
fn read_only() -> Ret {
    Ret::throw(object::throw_named("java.nio.ReadOnlyBufferException", 0))
}
unsafe fn w(b: i64, k: usize) -> i64 {
    unsafe { word(b, k) }
}
unsafe fn set(b: i64, k: usize, v: i64) {
    unsafe { set_word(b, k, v) }
}
fn new_buffer(array: i64, offset: i64, capacity: i64, position: i64, limit: i64, flags: i64) -> i64 {
    let b = object::new(object::id(abi::BYTE_BUFFER));
    unsafe {
        set(b, ARRAY, array);
        set(b, OFFSET, offset);
        set(b, CAPACITY, capacity);
        set(b, POSITION, position);
        set(b, LIMIT, limit);
        set(b, MARK, -1);
        set(b, ORDER, 0);
        set(b, FLAGS, flags);
    }
    b
}

/// `ByteBuffer.allocate(I)…`, `allocateDirect(I)…` (an IllegalArgumentException below 0), `wrap([B)…`, `wrap([BII)…` (the array shared; its position and limit the range, its capacity the array's length).
pub fn allocate(n: i64) -> Ret {
    if n < 0 {
        return Ret::throw(object::throw(abi::ILLEGAL_ARGUMENT));
    }
    let a = object::new_array(object::id_named("[B"), n as usize, 1);
    Ret::of(new_buffer(a, 0, n, 0, n, 0))
}
pub fn allocate_direct(n: i64) -> Ret {
    let r = allocate(n);
    if r.thrown == 0 {
        unsafe { set(r.value, FLAGS, DIRECT) };
    }
    r
}
pub unsafe fn wrap(a: i64) -> Ret {
    if a == 0 {
        return npe();
    }
    let n = unsafe { word(a, 0) };
    Ret::of(new_buffer(a, 0, n, 0, n, 0))
}
pub unsafe fn wrap_range(a: i64, off: i64, len: i64) -> Ret {
    if a == 0 {
        return npe();
    }
    let n = unsafe { word(a, 0) };
    // WHY: the offset and length are the app's; Java throws for a range outside the array.
    if off < 0 || len < 0 || off > n - len {
        return out_of_bounds();
    }
    Ret::of(new_buffer(a, 0, n, off, off + len, 0))
}

/// The position members (Buffer's and ByteBuffer's): `capacity()`, `position()`, `position(I)`, `limit()`, `limit(I)`, `mark()`, `reset()`, `clear()`, `flip()`, `rewind()`, `remaining()`, `hasRemaining()`.
pub unsafe fn capacity(this: i64) -> Ret {
    Ret::of(unsafe { w(this, CAPACITY) })
}
pub unsafe fn position(this: i64) -> Ret {
    Ret::of(unsafe { w(this, POSITION) })
}
pub unsafe fn set_position(this: i64, p: i64) -> Ret {
    // WHY: the position is the app's; Java refuses one past the limit.
    if p < 0 || p > unsafe { w(this, LIMIT) } {
        return Ret::throw(object::throw(abi::ILLEGAL_ARGUMENT));
    }
    unsafe {
        set(this, POSITION, p);
        if w(this, MARK) > p {
            set(this, MARK, -1);
        }
    }
    Ret::of(this)
}
pub unsafe fn limit(this: i64) -> Ret {
    Ret::of(unsafe { w(this, LIMIT) })
}
pub unsafe fn set_limit(this: i64, l: i64) -> Ret {
    // WHY: the limit is the app's; Java refuses one past the capacity.
    if l < 0 || l > unsafe { w(this, CAPACITY) } {
        return Ret::throw(object::throw(abi::ILLEGAL_ARGUMENT));
    }
    unsafe {
        set(this, LIMIT, l);
        if w(this, POSITION) > l {
            set(this, POSITION, l);
        }
        if w(this, MARK) > l {
            set(this, MARK, -1);
        }
    }
    Ret::of(this)
}
pub unsafe fn mark(this: i64) -> Ret {
    unsafe { set(this, MARK, w(this, POSITION)) };
    Ret::of(this)
}
pub unsafe fn reset(this: i64) -> Ret {
    let m = unsafe { w(this, MARK) };
    if m < 0 {
        return Ret::throw(object::throw_named("java.nio.InvalidMarkException", 0));
    }
    unsafe { set(this, POSITION, m) };
    Ret::of(this)
}
pub unsafe fn clear(this: i64) -> Ret {
    unsafe {
        set(this, POSITION, 0);
        set(this, LIMIT, w(this, CAPACITY));
        set(this, MARK, -1);
    }
    Ret::of(this)
}
pub unsafe fn flip(this: i64) -> Ret {
    unsafe {
        set(this, LIMIT, w(this, POSITION));
        set(this, POSITION, 0);
        set(this, MARK, -1);
    }
    Ret::of(this)
}
pub unsafe fn rewind(this: i64) -> Ret {
    unsafe {
        set(this, POSITION, 0);
        set(this, MARK, -1);
    }
    Ret::of(this)
}
pub unsafe fn remaining(this: i64) -> Ret {
    Ret::of(unsafe { w(this, LIMIT) - w(this, POSITION) })
}
pub unsafe fn has_remaining(this: i64) -> Ret {
    Ret::of((unsafe { w(this, LIMIT) > w(this, POSITION) }) as i64)
}
/// `hasArray()Z` (a writable buffer's array is the app's to reach), `array()[B` (ReadOnlyBufferException for a read-only view), `arrayOffset()I`, `isDirect()Z`, `isReadOnly()Z`.
pub unsafe fn has_array(this: i64) -> Ret {
    Ret::of((unsafe { w(this, FLAGS) } & READ_ONLY == 0) as i64)
}
pub unsafe fn array(this: i64) -> Ret {
    if unsafe { w(this, FLAGS) } & READ_ONLY != 0 {
        return read_only();
    }
    Ret::of(unsafe { w(this, ARRAY) })
}
pub unsafe fn array_offset(this: i64) -> Ret {
    Ret::of(unsafe { w(this, OFFSET) })
}
pub unsafe fn is_direct(this: i64) -> Ret {
    Ret::of((unsafe { w(this, FLAGS) } & DIRECT != 0) as i64)
}
pub unsafe fn is_read_only(this: i64) -> Ret {
    Ret::of((unsafe { w(this, FLAGS) } & READ_ONLY != 0) as i64)
}
/// `order()…`, `order(Ljava/nio/ByteOrder;)…`; `ByteOrder.BIG_ENDIAN`, `LITTLE_ENDIAN`, `nativeOrder()` (little-endian: aarch64's), `toString()`.
static mut ORDERS: [i64; 2] = [0; 2];
fn byte_order(k: i64) -> i64 {
    let o = unsafe { &mut *core::ptr::addr_of_mut!(ORDERS) };
    if o[k as usize] == 0 {
        let x = object::new(object::id_named("java.nio.ByteOrder"));
        unsafe { set_word(x, 0, k) };
        object::keep(x);
        o[k as usize] = x;
    }
    o[k as usize]
}
pub fn big_endian() -> Ret {
    Ret::of(byte_order(0))
}
pub fn little_endian() -> Ret {
    Ret::of(byte_order(1))
}
pub fn native_order() -> Ret {
    Ret::of(byte_order(1))
}
pub unsafe fn order_to_string(this: i64) -> Ret {
    Ret::of(crate::jstring::from_str(if unsafe { word(this, 0) } == 0 { "BIG_ENDIAN" } else { "LITTLE_ENDIAN" }))
}
pub unsafe fn order(this: i64) -> Ret {
    Ret::of(byte_order(unsafe { w(this, ORDER) }))
}
pub unsafe fn set_order(this: i64, o: i64) -> Ret {
    // A null order is big-endian (Java's: "null means BIG_ENDIAN").
    let k = if o == 0 { 0 } else { unsafe { word(o, 0) } };
    unsafe { set(this, ORDER, k) };
    Ret::of(this)
}
/// `slice()…`, `duplicate()…`, `asReadOnlyBuffer()…`: views over the same array (a slice from the position to the limit, its own position 0; a duplicate with the same marks).
pub unsafe fn slice(this: i64) -> Ret {
    let (p, l) = unsafe { (w(this, POSITION), w(this, LIMIT)) };
    let b = new_buffer(unsafe { w(this, ARRAY) }, unsafe { w(this, OFFSET) } + p, l - p, 0, l - p, unsafe { w(this, FLAGS) });
    Ret::of(b)
}
pub unsafe fn duplicate(this: i64) -> Ret {
    let b = new_buffer(unsafe { w(this, ARRAY) }, unsafe { w(this, OFFSET) }, unsafe { w(this, CAPACITY) }, unsafe { w(this, POSITION) }, unsafe { w(this, LIMIT) }, unsafe { w(this, FLAGS) });
    unsafe {
        set(b, MARK, w(this, MARK));
        set(b, ORDER, w(this, ORDER));
    }
    Ret::of(b)
}
pub unsafe fn as_read_only(this: i64) -> Ret {
    let d = unsafe { duplicate(this) }.value;
    unsafe { set(d, FLAGS, w(d, FLAGS) | READ_ONLY) };
    Ret::of(d)
}
/// The byte at buffer index `k` (from the offset), and its address.
unsafe fn at(this: i64, k: i64) -> *mut u8 {
    unsafe { (w(this, ARRAY) as *mut u8).add(16 + (w(this, OFFSET) + k) as usize) }
}
/// `n` bytes at index `k` read, in the buffer's order: an IndexOutOfBoundsException where they pass the limit.
/// WHY the test: the index is the app's.
unsafe fn read_at(this: i64, k: i64, n: usize) -> Result<u64, Ret> {
    if k < 0 || k + n as i64 > unsafe { w(this, LIMIT) } {
        return Err(out_of_bounds());
    }
    let mut v: u64 = 0;
    for j in 0..n {
        let b = u64::from(unsafe { *at(this, k + j as i64) });
        if unsafe { w(this, ORDER) } == 0 { v = (v << 8) | b } else { v |= b << (8 * j) }
    }
    Ok(v)
}
unsafe fn write_at(this: i64, k: i64, n: usize, v: u64) -> Result<(), Ret> {
    if unsafe { w(this, FLAGS) } & READ_ONLY != 0 {
        return Err(read_only());
    }
    if k < 0 || k + n as i64 > unsafe { w(this, LIMIT) } {
        return Err(out_of_bounds());
    }
    for j in 0..n {
        let shift = if unsafe { w(this, ORDER) } == 0 { 8 * (n - 1 - j) } else { 8 * j };
        unsafe { *at(this, k + j as i64) = (v >> shift) as u8 };
    }
    Ok(())
}
/// A relative read of `n` bytes at the position (moved past them): Java's BufferUnderflowException where fewer remain.
unsafe fn take(this: i64, n: usize) -> Result<u64, Ret> {
    let p = unsafe { w(this, POSITION) };
    if p + n as i64 > unsafe { w(this, LIMIT) } {
        return Err(underflow());
    }
    let v = unsafe { read_at(this, p, n) }?;
    unsafe { set(this, POSITION, p + n as i64) };
    Ok(v)
}
unsafe fn give(this: i64, n: usize, v: u64) -> Ret {
    let p = unsafe { w(this, POSITION) };
    if p + n as i64 > unsafe { w(this, LIMIT) } {
        return overflow();
    }
    if let Err(r) = unsafe { write_at(this, p, n, v) } {
        return r;
    }
    unsafe { set(this, POSITION, p + n as i64) };
    Ret::of(this)
}
fn signed(v: u64, n: usize) -> i64 {
    let shift = 64 - 8 * n as u32;
    ((v << shift) as i64) >> shift
}
fn int_ret(r: Result<u64, Ret>, n: usize) -> Ret {
    match r {
        Ok(v) => Ret::of(signed(v, n)),
        Err(e) => e,
    }
}
/// The typed reads, relative and at an index: `get()`, `get(I)`, `getShort`, `getInt`, `getLong`, `getFloat`, `getDouble` (and their index forms).
pub unsafe fn get(this: i64) -> Ret {
    int_ret(unsafe { take(this, 1) }, 1)
}
pub unsafe fn get_at(this: i64, k: i64) -> Ret {
    int_ret(unsafe { read_at(this, k, 1) }, 1)
}
pub unsafe fn get_short(this: i64) -> Ret {
    int_ret(unsafe { take(this, 2) }, 2)
}
pub unsafe fn get_short_at(this: i64, k: i64) -> Ret {
    int_ret(unsafe { read_at(this, k, 2) }, 2)
}
pub unsafe fn get_int(this: i64) -> Ret {
    int_ret(unsafe { take(this, 4) }, 4)
}
pub unsafe fn get_int_at(this: i64, k: i64) -> Ret {
    int_ret(unsafe { read_at(this, k, 4) }, 4)
}
pub unsafe fn get_long(this: i64) -> Ret {
    int_ret(unsafe { take(this, 8) }, 8)
}
pub unsafe fn get_long_at(this: i64, k: i64) -> Ret {
    int_ret(unsafe { read_at(this, k, 8) }, 8)
}
fn float_ret(r: Result<u64, Ret>, double: bool) -> RetF {
    match r {
        Ok(v) => RetF { value: if double { f64::from_bits(v) } else { f64::from(f32::from_bits(v as u32)) }, thrown: 0 },
        Err(e) => RetF { value: 0., thrown: e.thrown },
    }
}
pub unsafe fn get_float(this: i64) -> RetF {
    float_ret(unsafe { take(this, 4) }, false)
}
pub unsafe fn get_float_at(this: i64, k: i64) -> RetF {
    float_ret(unsafe { read_at(this, k, 4) }, false)
}
pub unsafe fn get_double(this: i64) -> RetF {
    float_ret(unsafe { take(this, 8) }, true)
}
pub unsafe fn get_double_at(this: i64, k: i64) -> RetF {
    float_ret(unsafe { read_at(this, k, 8) }, true)
}
/// The typed writes: `put(B)`, `put(IB)`, `putShort(S)`, `putChar(C)`, `putInt(I)`, `putInt(II)`, `putLong(J)`, `putFloat(F)`, `putDouble(D)`.
pub unsafe fn put(this: i64, v: i64) -> Ret {
    unsafe { give(this, 1, v as u64) }
}
pub unsafe fn put_at(this: i64, k: i64, v: i64) -> Ret {
    match unsafe { write_at(this, k, 1, v as u64) } {
        Ok(()) => Ret::of(this),
        Err(r) => r,
    }
}
pub unsafe fn put_short(this: i64, v: i64) -> Ret {
    unsafe { give(this, 2, v as u64) }
}
pub unsafe fn put_int(this: i64, v: i64) -> Ret {
    unsafe { give(this, 4, v as u64) }
}
pub unsafe fn put_int_at(this: i64, k: i64, v: i64) -> Ret {
    match unsafe { write_at(this, k, 4, v as u64) } {
        Ok(()) => Ret::of(this),
        Err(r) => r,
    }
}
pub unsafe fn put_long(this: i64, v: i64) -> Ret {
    unsafe { give(this, 8, v as u64) }
}
pub unsafe fn put_float(this: i64, v: f64) -> Ret {
    unsafe { give(this, 4, u64::from((v as f32).to_bits())) }
}
pub unsafe fn put_double(this: i64, v: f64) -> Ret {
    unsafe { give(this, 8, v.to_bits()) }
}
/// The bulk members: `get([B)`, `get([BII)` (BufferUnderflowException where fewer remain), `put([B)`, `put([BII)`, `put(Ljava/nio/ByteBuffer;)` (BufferOverflowException where they do not fit), `compact()`.
/// WHY the tests: the offsets and lengths are the app's.
pub unsafe fn get_bytes(this: i64, dst: i64) -> Ret {
    if dst == 0 {
        return npe();
    }
    unsafe { get_bytes_range(this, dst, 0, word(dst, 0)) }
}
pub unsafe fn get_bytes_range(this: i64, dst: i64, off: i64, len: i64) -> Ret {
    if dst == 0 {
        return npe();
    }
    let n = unsafe { word(dst, 0) };
    if off < 0 || len < 0 || off > n - len {
        return out_of_bounds();
    }
    let p = unsafe { w(this, POSITION) };
    if p + len > unsafe { w(this, LIMIT) } {
        return underflow();
    }
    unsafe { core::ptr::copy(at(this, p), (dst as *mut u8).add(16 + off as usize), len as usize) };
    unsafe { set(this, POSITION, p + len) };
    Ret::of(this)
}
pub unsafe fn put_bytes(this: i64, src: i64) -> Ret {
    if src == 0 {
        return npe();
    }
    unsafe { put_bytes_range(this, src, 0, word(src, 0)) }
}
pub unsafe fn put_bytes_range(this: i64, src: i64, off: i64, len: i64) -> Ret {
    if src == 0 {
        return npe();
    }
    if unsafe { w(this, FLAGS) } & READ_ONLY != 0 {
        return read_only();
    }
    let n = unsafe { word(src, 0) };
    if off < 0 || len < 0 || off > n - len {
        return out_of_bounds();
    }
    let p = unsafe { w(this, POSITION) };
    if p + len > unsafe { w(this, LIMIT) } {
        return overflow();
    }
    unsafe { core::ptr::copy((src as *const u8).add(16 + off as usize), at(this, p), len as usize) };
    unsafe { set(this, POSITION, p + len) };
    Ret::of(this)
}
pub unsafe fn put_buffer(this: i64, src: i64) -> Ret {
    if src == 0 {
        return npe();
    }
    if src == this {
        return Ret::throw(object::throw(abi::ILLEGAL_ARGUMENT));
    }
    let (sp, sl) = unsafe { (w(src, POSITION), w(src, LIMIT)) };
    let len = sl - sp;
    if unsafe { w(this, FLAGS) } & READ_ONLY != 0 {
        return read_only();
    }
    let p = unsafe { w(this, POSITION) };
    if p + len > unsafe { w(this, LIMIT) } {
        return overflow();
    }
    unsafe { core::ptr::copy(at(src, sp), at(this, p), len as usize) };
    unsafe {
        set(this, POSITION, p + len);
        set(src, POSITION, sl);
    }
    Ret::of(this)
}
pub unsafe fn compact(this: i64) -> Ret {
    if unsafe { w(this, FLAGS) } & READ_ONLY != 0 {
        return read_only();
    }
    let (p, l) = unsafe { (w(this, POSITION), w(this, LIMIT)) };
    unsafe { core::ptr::copy(at(this, p), at(this, 0), (l - p) as usize) };
    unsafe {
        set(this, POSITION, l - p);
        set(this, LIMIT, w(this, CAPACITY));
        set(this, MARK, -1);
    }
    Ret::of(this)
}
/// `compareTo(…)I`: the remaining bytes compared as signed bytes, then by how many remain (Java's).
pub unsafe fn compare_to(this: i64, other: i64) -> Ret {
    if other == 0 {
        return npe();
    }
    let (a, b) = unsafe { (w(this, LIMIT) - w(this, POSITION), w(other, LIMIT) - w(other, POSITION)) };
    // WHY the `min`: the comparison walks the bytes both have, then compares the counts (Java's order).
    for k in 0..a.min(b) {
        let x = unsafe { *at(this, w(this, POSITION) + k) } as i8;
        let y = unsafe { *at(other, w(other, POSITION) + k) } as i8;
        if x != y {
            return Ret::of(x.cmp(&y) as i64);
        }
    }
    Ret::of(a.cmp(&b) as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A buffer's typed reads and writes in both orders, its position and limit, and the underflow past the limit.
    #[test]
    fn buffers_read_and_write_as_java_does() {
        unsafe {
            let b = allocate(16).value;
            assert_eq!(put_int(b, 0x0102_0304).thrown, 0);
            assert_eq!(*at(b, 0), 1);
            set(b, ORDER, 1);
            assert_eq!(put_short(b, -2).thrown, 0);
            assert_eq!((*at(b, 4), *at(b, 5)), (0xFE, 0xFF));
            flip(b);
            set(b, ORDER, 0);
            assert_eq!(get_int(b).value, 0x0102_0304);
            set(b, ORDER, 1);
            assert_eq!(get_short(b).value, -2);
            assert_eq!(remaining(b).value, 0);
            assert!(get(b).thrown != 0);
            clear(b);
            assert_eq!(put_double(b, 1.5).thrown, 0);
            assert_eq!(get_double_at(b, 0).value, 1.5);
            assert!(get_long_at(b, 12).thrown != 0);
        }
    }
}
