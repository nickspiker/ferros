//! `sun.misc.Unsafe` as Android gives it to an app (docs/APK.md "Unsafe"): its `theUnsafe` field read by reflection (`Unsafe.getUnsafe` itself refuses an app's own code, as Android's does), then plain reads, writes and compare-and-swaps at an offset into an object or an array, one thread's operations (the volatile and ordered forms are the plain ones: there is no other thread to order against).
//! Java's desugared library on Keep's launch path (`j$.util.concurrent.ConcurrentHashMap`, `ConcurrentLinkedQueue`, through `j$.com.android.tools.r8.a`) reaches it in its class initialisation and fails without it.
//! An offset is what this library gave: a field's place in toka's layout (`objectFieldOffset`, every field an 8-byte slot, an int held sign-extended) or an array's header and element size (`arrayBaseOffset`, `arrayIndexScale`); the object is the app's own, and the access stays inside its arc as every masked access does.

use crate::object;
use crate::{Ret, abi, jstring};

/// The place `Field` gives `theUnsafe` (no class's real slot: the field is the library's).
pub const THE_UNSAFE: u32 = u32::MAX;

/// The one Unsafe object, made at first use and kept.
static mut THE: i64 = 0;
pub fn the_unsafe() -> i64 {
    let t = unsafe { &mut *core::ptr::addr_of_mut!(THE) };
    if *t == 0 {
        *t = object::new(object::id_named("sun.misc.Unsafe"));
        object::keep(*t);
    }
    *t
}
/// Whether a class (by id) is `sun.misc.Unsafe`.
pub fn is_unsafe_class(class: u32) -> bool {
    class != 0 && class == object::id_named("sun.misc.Unsafe")
}

fn npe() -> Ret {
    Ret::throw(object::throw(abi::NULL_POINTER))
}
/// The address `off` bytes into `o`, and whether `o` is an array (whose elements have their own sizes; an object's fields are 8-byte slots).
unsafe fn at(o: i64, off: i64) -> Result<(*mut u8, bool), Ret> {
    if o == 0 {
        return Err(npe());
    }
    let array = object::element_size(unsafe { object::class_of(o) }) != 0;
    Ok((unsafe { (o as *mut u8).offset(off as isize) }, array))
}

/// `Unsafe.objectFieldOffset(Ljava/lang/reflect/Field;)J`: an instance field's place; IllegalArgumentException for a static one, as Java's.
pub unsafe fn object_field_offset(_this: i64, field: i64) -> Ret {
    if field == 0 {
        return npe();
    }
    let place = unsafe { crate::reflect::field_place(field) };
    if place & abi::FIELD_STATIC != 0 {
        return Ret::throw(object::throw(abi::ILLEGAL_ARGUMENT));
    }
    Ret::of(i64::from(place))
}
/// `Unsafe.arrayBaseOffset(Ljava/lang/Class;)I`: the array header's bytes (the class word and the length); `arrayIndexScale(Ljava/lang/Class;)I`: its element's bytes.
pub fn array_base_offset(_this: i64, _class: i64) -> Ret {
    Ret::of(16)
}
pub unsafe fn array_index_scale(_this: i64, class: i64) -> Ret {
    if class == 0 {
        return npe();
    }
    Ret::of(i64::from(object::element_size(unsafe { object::class_of_object(class) })))
}
/// `Unsafe.getInt(Ljava/lang/Object;J)I` (and `getIntVolatile`).
pub unsafe fn get_int(_this: i64, o: i64, off: i64) -> Ret {
    match unsafe { at(o, off) } {
        Ok((p, _)) => Ret::of(i64::from(unsafe { (p as *const i32).read() })),
        Err(r) => r,
    }
}
/// `Unsafe.putInt(Ljava/lang/Object;JI)V` (and `putIntVolatile`, `putOrderedInt`): an object's slot written whole, sign-extended as toka holds an int; an array's element its four bytes.
pub unsafe fn put_int(_this: i64, o: i64, off: i64, v: i64) -> i64 {
    match unsafe { at(o, off) } {
        Ok((p, true)) => {
            unsafe { (p as *mut i32).write(v as i32) };
            0
        }
        Ok((p, false)) => {
            unsafe { (p as *mut i64).write(i64::from(v as i32)) };
            0
        }
        Err(r) => r.thrown,
    }
}
/// `Unsafe.getLong(Ljava/lang/Object;J)J`, `getObject(Ljava/lang/Object;J)…` (and their volatile forms): the 8 bytes there.
pub unsafe fn get_long(_this: i64, o: i64, off: i64) -> Ret {
    match unsafe { at(o, off) } {
        Ok((p, _)) => Ret::of(unsafe { (p as *const i64).read() }),
        Err(r) => r,
    }
}
/// `Unsafe.putLong(Ljava/lang/Object;JJ)V`, `putObject(Ljava/lang/Object;JLjava/lang/Object;)V` (and their volatile and ordered forms).
pub unsafe fn put_long(_this: i64, o: i64, off: i64, v: i64) -> i64 {
    match unsafe { at(o, off) } {
        Ok((p, _)) => {
            unsafe { (p as *mut i64).write(v) };
            0
        }
        Err(r) => r.thrown,
    }
}
/// `Unsafe.compareAndSwapInt(Ljava/lang/Object;JII)Z`: the int there replaced where it equals `expect` (an object's slot sign-extended, an array's four bytes).
pub unsafe fn compare_and_swap_int(this: i64, o: i64, off: i64, expect: i64, update: i64) -> Ret {
    let now = unsafe { get_int(this, o, off) };
    if now.thrown != 0 {
        return now;
    }
    if now.value as i32 != expect as i32 {
        return Ret::of(0);
    }
    let t = unsafe { put_int(this, o, off, update) };
    if t != 0 { Ret::throw(t) } else { Ret::of(1) }
}
/// `Unsafe.compareAndSwapLong(Ljava/lang/Object;JJJ)Z`, `compareAndSwapObject(…)Z`: the 8 bytes there replaced where they equal `expect` (a reference by identity, as Java's).
pub unsafe fn compare_and_swap_long(_this: i64, o: i64, off: i64, expect: i64, update: i64) -> Ret {
    match unsafe { at(o, off) } {
        Ok((p, _)) => {
            let p = p as *mut i64;
            if unsafe { p.read() } != expect {
                return Ret::of(0);
            }
            unsafe { p.write(update) };
            Ret::of(1)
        }
        Err(r) => r,
    }
}
/// `Unsafe.allocateInstance(Ljava/lang/Class;)Ljava/lang/Object;`: an object of the class, initialised as a class and zeroed, no constructor run (Java's).
pub unsafe fn allocate_instance(_this: i64, class: i64) -> Ret {
    if class == 0 {
        return npe();
    }
    let c = unsafe { object::class_of_object(class) };
    let t = object::initialise(c);
    if t != 0 {
        return Ret::throw(t);
    }
    let o = object::alloc(object::instance_size(c));
    unsafe { (o as *mut u64).write(u64::from(c)) };
    Ret::of(o)
}
/// `theUnsafe` as a Field of Unsafe's (`getDeclaredField("theUnsafe")`, and the one field `getDeclaredFields` lists for it).
pub fn the_unsafe_field(class: u32) -> i64 {
    crate::reflect::new_field_pub(class, jstring::from_str("theUnsafe"), jstring::from_str("Lsun/misc/Unsafe;"), THE_UNSAFE, 0x1A)
}
