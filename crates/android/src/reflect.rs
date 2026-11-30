//! java.lang.reflect as far as Keep's launch path reaches it, over toka's class table (its names, its fields and constructors, docs/APK.md "Reflection"): `Class.forName`, a constructor found by its parameters and run, a field found by its name, and the atomic field updaters that work on a field by its offset.
//! `sun.misc.Unsafe.getUnsafe` is refused as Android refuses it to an app's code (SecurityException); its `theUnsafe` field read by reflection gives it, as Android's does (junsafe.rs).

use crate::object::{self, set_word, word};
use crate::{Ret, abi, jlang, jstring};
use alloc::string::String;
use alloc::vec::Vec;

/// A thrown word of class `name` with a message of Rust text.
fn fail(name: &str, message: &str) -> Ret {
    Ret::throw(object::throw_named(name, jstring::from_str(message)))
}

/// `Class.forName(Ljava/lang/String;)Ljava/lang/Class;`: the class of that name, initialised (as Java's forName does); ClassNotFoundException where the image has none.
pub unsafe fn class_for_name(name: i64) -> Ret {
    if name == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    let id = object::id_by_name(unsafe { jstring::units(name) });
    if id == 0 {
        return fail("java.lang.ClassNotFoundException", &unsafe { jstring::to_rust(name) });
    }
    let t = object::initialise(id);
    if t != 0 {
        return Ret::throw(t);
    }
    Ret::of(object::class_object(id))
}
/// `Class.forName(Ljava/lang/String;ZLjava/lang/ClassLoader;)Ljava/lang/Class;`: initialised only where asked.
pub unsafe fn class_for_name_loader(name: i64, init: i64, _loader: i64) -> Ret {
    if name == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    let id = object::id_by_name(unsafe { jstring::units(name) });
    if id == 0 {
        return fail("java.lang.ClassNotFoundException", &unsafe { jstring::to_rust(name) });
    }
    if init != 0 {
        let t = object::initialise(id);
        if t != 0 {
            return Ret::throw(t);
        }
    }
    Ret::of(object::class_object(id))
}

/// A class's descriptor from its name as Class.getName says it (`com.foo.Bar` is `Lcom/foo/Bar;`, an array's name is its descriptor with dots).
fn descriptor(class: u32) -> String {
    let name = unsafe { jstring::to_rust(object::class_name(class)) };
    if name.starts_with('[') { name.replace('.', "/") } else { alloc::format!("L{};", name.replace('.', "/")) }
}

/// `Constructor`'s area: word 0 its class id, word 1 the method's address, word 2 its proto (a string).
const C_CLASS: usize = 0;
const C_METHOD: usize = 1;
const C_PROTO: usize = 2;

/// `Class.getConstructor([Ljava/lang/Class;)Ljava/lang/reflect/Constructor;` and `getDeclaredConstructor` (no access checks here: every constructor is found): the one whose parameters are the classes given; NoSuchMethodException else.
pub unsafe fn class_get_constructor(this: i64, params: i64) -> Ret {
    let class = unsafe { object::class_of_object(this) };
    let n = if params == 0 { 0 } else { (unsafe { word(params, 0) }) as usize };
    let mut want = String::from("(");
    for k in 0..n {
        let p = unsafe { word(params, 1 + k) };
        if p == 0 {
            return Ret::throw(object::throw(abi::NULL_POINTER));
        }
        want.push_str(&descriptor(unsafe { object::class_of_object(p) }));
    }
    want.push_str(")V");
    for (proto, method) in object::ctors_of(class) {
        if unsafe { jstring::to_rust(proto) } == want {
            let c = object::new(object::id_named("java.lang.reflect.Constructor"));
            unsafe {
                set_word(c, C_CLASS, i64::from(class));
                set_word(c, C_METHOD, method);
                set_word(c, C_PROTO, proto);
            }
            return Ret::of(c);
        }
    }
    fail("java.lang.NoSuchMethodException", &alloc::format!("{}.<init>{want}", unsafe { jstring::to_rust(object::class_name(class)) }))
}

/// The words a proto's parameters take from an Object[] of arguments: a reference as it stands, an int, boolean, char, short or byte or a long unboxed from its box; a float or a double, which the generic call does not carry, refused.
unsafe fn unbox_args(proto: &str, args: i64) -> Result<Vec<i64>, Ret> {
    let given = if args == 0 { 0 } else { (unsafe { word(args, 0) }) as usize };
    let inner = &proto[1..proto.find(')').unwrap_or(1)];
    let b = inner.as_bytes();
    let mut out = Vec::new();
    let mut k = 0;
    while k < b.len() {
        let a = if out.len() < given { unsafe { word(args, 1 + out.len()) } } else { 0 };
        match b[k] {
            b'L' | b'[' => {
                while b[k] == b'[' {
                    k += 1;
                }
                if b[k] == b'L' {
                    k += inner[k..].find(';').unwrap_or(0);
                }
                out.push(a);
            }
            b'I' | b'Z' | b'C' | b'S' | b'B' | b'J' => {
                if a == 0 {
                    return Err(fail("java.lang.IllegalArgumentException", "a null for a primitive parameter"));
                }
                out.push(unsafe { word(a, 0) });
            }
            _ => return Err(fail("java.lang.IllegalArgumentException", "a float or double parameter (the library's generic call carries ints and references)")),
        }
        k += 1;
    }
    if out.len() != given || out.len() > 5 {
        return Err(fail("java.lang.IllegalArgumentException", "wrong number of arguments"));
    }
    Ok(out)
}

/// A new object of `class` made with constructor `method` of proto `proto` and the Object[] `args`: the class initialised, the object allocated, the constructor run; an exception it throws wrapped in an InvocationTargetException, as Java's.
unsafe fn construct(class: u32, method: i64, proto: &str, args: i64) -> Ret {
    let words = match unsafe { unbox_args(proto, args) } {
        Ok(w) => w,
        Err(r) => return r,
    };
    let t = object::initialise(class);
    if t != 0 {
        return Ret::throw(t);
    }
    let size = object::instance_size(class);
    let obj = object::alloc(size);
    unsafe { (obj as *mut u64).write(u64::from(class)) };
    // The new object is in no compiled frame while its constructor runs, until the constructor's own frame holds it: kept by the library meanwhile.
    object::keep(obj);
    let mut all = alloc::vec![obj];
    all.extend(words);
    let r = object::invoke(method, &all, true);
    object::let_go(obj);
    if r.thrown != 0 {
        let e = object::throw_named("java.lang.reflect.InvocationTargetException", 0);
        unsafe { set_word(e, jlang::CAUSE, r.thrown) };
        return Ret::throw(e);
    }
    Ret::of(obj)
}

/// `Constructor.newInstance([Ljava/lang/Object;)Ljava/lang/Object;`.
pub unsafe fn constructor_new_instance(this: i64, args: i64) -> Ret {
    let (class, method, proto) = unsafe { (word(this, C_CLASS) as u32, word(this, C_METHOD), word(this, C_PROTO)) };
    unsafe { construct(class, method, &jstring::to_rust(proto), args) }
}
/// `Class.newInstance()Ljava/lang/Object;`: its constructor taking nothing.
pub unsafe fn class_new_instance(this: i64) -> Ret {
    let class = unsafe { object::class_of_object(this) };
    for (proto, method) in object::ctors_of(class) {
        if unsafe { jstring::to_rust(proto) } == "()V" {
            return unsafe { construct(class, method, "()V", 0) };
        }
    }
    fail("java.lang.InstantiationException", &unsafe { jstring::to_rust(object::class_name(class)) })
}
/// `AccessibleObject.setAccessible(Z)V`: the library checks no access, so there is nothing to open.
pub fn set_accessible(_this: i64, _flag: i64) -> i64 {
    0
}

/// `Field`'s area: word 0 its class id, word 1 its place, word 2 its name, word 3 its type's descriptor, word 4 its access flags (the strings are the image's, outside the Java heap, so the collector has nothing here to trace; a Constructor's proto likewise).
const F_CLASS: usize = 0;
const F_PLACE: usize = 1;
const F_NAME: usize = 2;
const F_TYPE: usize = 3;
const F_ACCESS: usize = 4;

fn new_field(class: u32, name: i64, ty: i64, place: u32, access: u32) -> i64 {
    let f = object::new(object::id_named("java.lang.reflect.Field"));
    unsafe {
        set_word(f, F_CLASS, i64::from(class));
        set_word(f, F_PLACE, i64::from(place));
        set_word(f, F_NAME, name);
        set_word(f, F_TYPE, ty);
        set_word(f, F_ACCESS, i64::from(access));
    }
    f
}
/// A Field's place (an instance field's offset, a static's slot with `FIELD_STATIC`), for Unsafe.
pub unsafe fn field_place(f: i64) -> u32 {
    unsafe { word(f, F_PLACE) as u32 }
}
/// A new Field, for the library's own fields (Unsafe's `theUnsafe`).
pub fn new_field_pub(class: u32, name: i64, ty: i64, place: u32, access: u32) -> i64 {
    new_field(class, name, ty, place, access)
}
/// A class's own field named `name`.
unsafe fn field_named(class: u32, name: i64) -> Option<(i64, i64, u32, u32)> {
    let want = unsafe { jstring::units(name) };
    object::fields_of(class).into_iter().find(|&(n, _, _, _)| unsafe { jstring::units(n) } == want)
}
/// `Class.getDeclaredField(Ljava/lang/String;)Ljava/lang/reflect/Field;`: NoSuchFieldException where the class has none of that name (the platform's own classes list none here).
pub unsafe fn class_get_declared_field(this: i64, name: i64) -> Ret {
    if name == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    let class = unsafe { object::class_of_object(this) };
    if crate::junsafe::is_unsafe_class(class) && unsafe { jstring::to_rust(name) } == "theUnsafe" {
        return Ret::of(crate::junsafe::the_unsafe_field(class));
    }
    match unsafe { field_named(class, name) } {
        Some((n, t, p, a)) => Ret::of(new_field(class, n, t, p, a)),
        None => fail("java.lang.NoSuchFieldException", &unsafe { jstring::to_rust(name) }),
    }
}
/// `Class.getDeclaredFields()[Ljava/lang/reflect/Field;`.
pub unsafe fn class_get_declared_fields(this: i64) -> Ret {
    let class = unsafe { object::class_of_object(this) };
    if crate::junsafe::is_unsafe_class(class) {
        let a = object::new_array(object::id_named("[Ljava.lang.reflect.Field;"), 1, 8);
        unsafe { set_word(a, 1, crate::junsafe::the_unsafe_field(class)) };
        return Ret::of(a);
    }
    let fs = object::fields_of(class);
    let a = object::new_array(object::id_named("[Ljava.lang.reflect.Field;"), fs.len(), 8);
    for (k, (n, t, p, ac)) in fs.into_iter().enumerate() {
        unsafe { set_word(a, 1 + k, new_field(class, n, t, p, ac)) };
    }
    Ret::of(a)
}
/// `Field.getModifiers()I` (the access flags Java's Modifier reads), `getName()`.
pub unsafe fn field_get_modifiers(this: i64) -> Ret {
    Ret::of(unsafe { word(this, F_ACCESS) } & 0xFFFF)
}
pub unsafe fn field_get_name(this: i64) -> Ret {
    Ret::of(unsafe { word(this, F_NAME) })
}
/// `Modifier.isStatic(I)Z`, `isFinal(I)Z`, `isVolatile(I)Z`, `isTransient(I)Z`, `isPublic(I)Z`, `isPrivate(I)Z`: Java's flag bits.
pub fn modifier_is_static(m: i64) -> Ret {
    Ret::of(((m & 0x8) != 0) as i64)
}
pub fn modifier_is_final(m: i64) -> Ret {
    Ret::of(((m & 0x10) != 0) as i64)
}
pub fn modifier_is_volatile(m: i64) -> Ret {
    Ret::of(((m & 0x40) != 0) as i64)
}
pub fn modifier_is_transient(m: i64) -> Ret {
    Ret::of(((m & 0x80) != 0) as i64)
}
pub fn modifier_is_public(m: i64) -> Ret {
    Ret::of(((m & 0x1) != 0) as i64)
}
pub fn modifier_is_private(m: i64) -> Ret {
    Ret::of(((m & 0x2) != 0) as i64)
}

/// An updater's area: word 0 its field's offset in the object.
const U_OFFSET: usize = 0;

/// The updater for field `name` of class `class` (an instance field), of the updater class named `kind`; a RuntimeException wrapping a NoSuchFieldException where there is none, as Java's.
unsafe fn new_updater(kind: &str, class: i64, name: i64) -> Ret {
    if class == 0 || name == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    let c = unsafe { object::class_of_object(class) };
    match unsafe { field_named(c, name) } {
        Some((_, _, place, _)) if place & abi::FIELD_STATIC == 0 => {
            let u = object::new(object::id_named(kind));
            unsafe { set_word(u, U_OFFSET, i64::from(place)) };
            Ret::of(u)
        }
        _ => fail("java.lang.RuntimeException", &alloc::format!("no instance field {} in {}", unsafe { jstring::to_rust(name) }, unsafe { jstring::to_rust(object::class_name(c)) })),
    }
}
/// `AtomicIntegerFieldUpdater.newUpdater(Ljava/lang/Class;Ljava/lang/String;)…`, `AtomicLongFieldUpdater`'s, `AtomicReferenceFieldUpdater.newUpdater(Ljava/lang/Class;Ljava/lang/Class;Ljava/lang/String;)…`.
pub unsafe fn int_updater(class: i64, name: i64) -> Ret {
    unsafe { new_updater("java.util.concurrent.atomic.AtomicIntegerFieldUpdater", class, name) }
}
pub unsafe fn long_updater(class: i64, name: i64) -> Ret {
    unsafe { new_updater("java.util.concurrent.atomic.AtomicLongFieldUpdater", class, name) }
}
pub unsafe fn reference_updater(class: i64, _vclass: i64, name: i64) -> Ret {
    unsafe { new_updater("java.util.concurrent.atomic.AtomicReferenceFieldUpdater", class, name) }
}
/// The field's 8-byte slot in `obj` (toka gives every field one, an int held sign-extended).
unsafe fn slot(updater: i64, obj: i64) -> Result<*mut i64, Ret> {
    if obj == 0 {
        return Err(Ret::throw(object::throw(abi::NULL_POINTER)));
    }
    Ok(unsafe { (obj as *mut u8).add(word(updater, U_OFFSET) as usize) } as *mut i64)
}
/// The updaters' members, one thread's plain operations on the slot: `get`, `set`, `lazySet`, `getAndSet`, `compareAndSet`, and for ints and longs the arithmetic (an int's wrapping in 32 bits, sign-extended back).
pub unsafe fn updater_get(this: i64, obj: i64) -> Ret {
    match unsafe { slot(this, obj) } {
        Ok(p) => Ret::of(unsafe { p.read() }),
        Err(r) => r,
    }
}
pub unsafe fn updater_set(this: i64, obj: i64, v: i64) -> i64 {
    match unsafe { slot(this, obj) } {
        Ok(p) => {
            unsafe { p.write(v) };
            0
        }
        Err(r) => r.thrown,
    }
}
pub unsafe fn updater_get_and_set(this: i64, obj: i64, v: i64) -> Ret {
    match unsafe { slot(this, obj) } {
        Ok(p) => Ret::of(unsafe { p.replace(v) }),
        Err(r) => r,
    }
}
pub unsafe fn updater_compare_and_set(this: i64, obj: i64, expect: i64, update: i64) -> Ret {
    match unsafe { slot(this, obj) } {
        Ok(p) => {
            if unsafe { p.read() } != expect {
                return Ret::of(0);
            }
            unsafe { p.write(update) };
            Ret::of(1)
        }
        Err(r) => r,
    }
}
/// An int updater's `addAndGet` and `getAndAdd` by `d`.
unsafe fn int_add(this: i64, obj: i64, d: i64, after: bool) -> Ret {
    match unsafe { slot(this, obj) } {
        Ok(p) => {
            let old = unsafe { p.read() };
            let new = i64::from((old as i32).wrapping_add(d as i32));
            unsafe { p.write(new) };
            Ret::of(if after { new } else { old })
        }
        Err(r) => r,
    }
}
pub unsafe fn int_increment_and_get(this: i64, obj: i64) -> Ret {
    unsafe { int_add(this, obj, 1, true) }
}
pub unsafe fn int_decrement_and_get(this: i64, obj: i64) -> Ret {
    unsafe { int_add(this, obj, -1, true) }
}
pub unsafe fn int_get_and_increment(this: i64, obj: i64) -> Ret {
    unsafe { int_add(this, obj, 1, false) }
}
pub unsafe fn int_get_and_decrement(this: i64, obj: i64) -> Ret {
    unsafe { int_add(this, obj, -1, false) }
}
pub unsafe fn int_add_and_get(this: i64, obj: i64, d: i64) -> Ret {
    unsafe { int_add(this, obj, d, true) }
}
pub unsafe fn int_get_and_add(this: i64, obj: i64, d: i64) -> Ret {
    unsafe { int_add(this, obj, d, false) }
}
/// A long updater's `addAndGet`, `getAndAdd`, `incrementAndGet`, `getAndIncrement`.
unsafe fn long_add(this: i64, obj: i64, d: i64, after: bool) -> Ret {
    match unsafe { slot(this, obj) } {
        Ok(p) => {
            let old = unsafe { p.read() };
            unsafe { p.write(old.wrapping_add(d)) };
            Ret::of(if after { old.wrapping_add(d) } else { old })
        }
        Err(r) => r,
    }
}
pub unsafe fn long_add_and_get(this: i64, obj: i64, d: i64) -> Ret {
    unsafe { long_add(this, obj, d, true) }
}
pub unsafe fn long_get_and_add(this: i64, obj: i64, d: i64) -> Ret {
    unsafe { long_add(this, obj, d, false) }
}
pub unsafe fn long_increment_and_get(this: i64, obj: i64) -> Ret {
    unsafe { long_add(this, obj, 1, true) }
}
pub unsafe fn long_get_and_increment(this: i64, obj: i64) -> Ret {
    unsafe { long_add(this, obj, 1, false) }
}

/// `sun.misc.Unsafe.getUnsafe()Lsun/misc/Unsafe;`: refused, as Java refuses it to an app's own code.
pub fn unsafe_get() -> Ret {
    fail("java.lang.SecurityException", "Unsafe")
}

/// `Field.getType()Ljava/lang/Class;`: its type's class object (a primitive's by its Java name).
pub unsafe fn field_get_type(this: i64) -> Ret {
    let d = unsafe { jstring::to_rust(word(this, F_TYPE)) };
    let name = match d.as_str() {
        "Z" => String::from("boolean"),
        "B" => String::from("byte"),
        "C" => String::from("char"),
        "S" => String::from("short"),
        "I" => String::from("int"),
        "J" => String::from("long"),
        "F" => String::from("float"),
        "D" => String::from("double"),
        _ if d.starts_with('[') => d.replace('/', "."),
        _ => d.trim_start_matches('L').trim_end_matches(';').replace('/', "."),
    };
    Ret::of(object::class_object(object::id_named(&name)))
}
/// `Field.get(Ljava/lang/Object;)Ljava/lang/Object;`: a reference field's value, a primitive one boxed (an int as Integer, a long as Long, a boolean as Boolean); a static's from the statics area.
pub unsafe fn field_get(this: i64, obj: i64) -> Ret {
    let (place, ty) = unsafe { (word(this, F_PLACE) as u32, jstring::to_rust(word(this, F_TYPE))) };
    if place == crate::junsafe::THE_UNSAFE {
        return Ret::of(crate::junsafe::the_unsafe());
    }
    let raw = if place & abi::FIELD_STATIC != 0 {
        unsafe { object::static_slot(place & !abi::FIELD_STATIC) }
    } else {
        if obj == 0 {
            return Ret::throw(object::throw(abi::NULL_POINTER));
        }
        unsafe { ((obj as *const u8).add(place as usize) as *const i64).read() }
    };
    match ty.as_bytes()[0] {
        b'L' | b'[' => Ret::of(raw),
        b'I' | b'S' | b'B' | b'C' => jlang::integer_value_of(raw),
        b'J' => jlang::long_value_of(raw),
        b'Z' => jlang::boolean_value_of(raw),
        _ => fail("java.lang.IllegalArgumentException", "a float or double field (not boxed here yet)"),
    }
}

/// A primitive type's name and its descriptor letter (toka's abi.rs `PRIMITIVES`).
const PRIMITIVE_NAMES: [(&str, &str); 9] = [("Z", "boolean"), ("B", "byte"), ("C", "char"), ("S", "short"), ("I", "int"), ("J", "long"), ("F", "float"), ("D", "double"), ("V", "void")];

/// `Class.getComponentType()Ljava/lang/Class;`: an array class's element class (by its name: `[I` is int's, `[Lfoo.Bar;` foo.Bar's, `[[I` the class `[I`), null for a class that is no array or whose element class the image lacks.
pub unsafe fn class_get_component_type(this: i64) -> Ret {
    let name = unsafe { jstring::to_rust(object::class_name(object::class_of_object(this))) };
    let Some(rest) = name.strip_prefix('[') else { return Ret::of(0) };
    let element = if let Some(n) = rest.strip_prefix('L').and_then(|r| r.strip_suffix(';')) {
        String::from(n)
    } else if rest.starts_with('[') {
        String::from(rest)
    } else {
        match PRIMITIVE_NAMES.iter().find(|(d, _)| *d == rest) {
            Some((_, n)) => String::from(*n),
            None => return Ret::of(0),
        }
    };
    let id = object::id_named(&element);
    Ret::of(if id == 0 { 0 } else { object::class_object(id) })
}

/// `java.lang.reflect.Array.newInstance(Ljava/lang/Class;I)Ljava/lang/Object;`: a new array of `n` elements of that class, the array class found by its name; an IllegalArgumentException where the image has no such array class (no code of the app names it, so nothing could read one as it).
/// WHY the tests: the class and the length are the app's; Java throws for a null class and a negative length.
pub unsafe fn array_new_instance(class: i64, n: i64) -> Ret {
    if class == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    if n < 0 {
        return Ret::throw(object::throw_named("java.lang.NegativeArraySizeException", 0));
    }
    let element = unsafe { jstring::to_rust(object::class_name(object::class_of_object(class))) };
    let name = if let Some((d, _)) = PRIMITIVE_NAMES.iter().find(|(_, p)| *p == element) {
        alloc::format!("[{d}")
    } else if element.starts_with('[') {
        alloc::format!("[{element}")
    } else {
        alloc::format!("[L{element};")
    };
    let id = object::id_named(&name);
    if id == 0 {
        return fail("java.lang.IllegalArgumentException", &name);
    }
    Ret::of(object::new_array(id, n as usize, object::element_size(id) as usize))
}

/// `Class.getMethod(Ljava/lang/String;[Ljava/lang/Class;)Ljava/lang/reflect/Method;`, `getDeclaredMethod(…)…`: toka's class table carries no methods for reflection (fields and constructors only), so no method is found: NoSuchMethodException, as Java says for a method the class has not, and the console names what was asked (the libraries that probe for a platform method, Flogger's `VMStack.getStackClass2`, take the answer and fall back).
pub unsafe fn class_get_method(this: i64, name: i64, _params: i64) -> Ret {
    if name == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    let class = unsafe { jstring::to_rust(object::class_name(object::class_of_object(this))) };
    let what = alloc::format!("{class}.{}", unsafe { jstring::to_rust(name) });
    crate::say_line(&alloc::format!("android: reflection asked for the method {what}, which the class table has not (NoSuchMethodException)"));
    fail("java.lang.NoSuchMethodException", &what)
}
/// `Class.getMethods()[Ljava/lang/reflect/Method;`, `getDeclaredMethods()…`: none, for the same reason, said on the console.
pub unsafe fn class_get_methods(this: i64) -> Ret {
    let class = unsafe { jstring::to_rust(object::class_name(object::class_of_object(this))) };
    crate::say_line(&alloc::format!("android: reflection asked for the methods of {class}, which the class table has not (none given)"));
    let mut array = object::id_named("[Ljava.lang.reflect.Method;");
    if array == 0 {
        array = object::id_named("[Ljava.lang.Object;");
    }
    Ret::of(object::new_array(array, 0, 8))
}

/// `Class.asSubclass(Ljava/lang/Class;)Ljava/lang/Class;`: this class where it is the given one, below it or implements it; ClassCastException else.
pub unsafe fn class_as_subclass(this: i64, other: i64) -> Ret {
    if other == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    let (a, b) = unsafe { (object::class_of_object(this), object::class_of_object(other)) };
    if a == b || object::extends(a, b) || object::implements(a, b) {
        return Ret::of(this);
    }
    Ret::throw(object::throw(abi::CLASS_CAST))
}
/// `Class.getCanonicalName()Ljava/lang/String;`: the name with a nested class's `$` as `.`; null for an anonymous or local class (a part after `$` that starts with a digit), as Java's.
pub unsafe fn class_get_canonical_name(this: i64) -> Ret {
    let name = unsafe { jstring::to_rust(object::class_name(object::class_of_object(this))) };
    if name.split('$').skip(1).any(|p| p.starts_with(|c: char| c.is_ascii_digit())) {
        return Ret::of(0);
    }
    Ret::of(jstring::from_str(&name.replace('$', ".")))
}
/// The packages asked for, each made once and kept (with its name).
static mut PACKAGES: Vec<(String, i64)> = Vec::new();
/// `Class.getPackage()Ljava/lang/Package;`: the package of the class's name (null for a class in none, a primitive's or an array's), `Package.getName()Ljava/lang/String;`.
pub unsafe fn class_get_package(this: i64) -> Ret {
    let name = unsafe { jstring::to_rust(object::class_name(object::class_of_object(this))) };
    if name.starts_with('[') {
        return Ret::of(0);
    }
    let Some((pkg, _)) = name.rsplit_once('.') else { return Ret::of(0) };
    let list = unsafe { &mut *core::ptr::addr_of_mut!(PACKAGES) };
    if let Some(&(_, p)) = list.iter().find(|(n, _)| n == pkg) {
        return Ret::of(p);
    }
    let p = object::new(object::id_named("java.lang.Package"));
    let s = jstring::from_str(pkg);
    object::keep(s);
    unsafe { set_word(p, 0, s) };
    object::keep(p);
    list.push((String::from(pkg), p));
    Ret::of(p)
}
pub unsafe fn package_get_name(this: i64) -> Ret {
    Ret::of(unsafe { word(this, 0) })
}
/// `Constructor.getParameterTypes()[Ljava/lang/Class;`: its proto's parameters, each its class (a primitive's, an array's, a reference type's by name); IllegalStateException for a type the image has no class for (no code of the app names it).
pub unsafe fn constructor_get_parameter_types(this: i64) -> Ret {
    let proto = unsafe { jstring::to_rust(word(this, C_PROTO)) };
    let inner = proto.strip_prefix('(').and_then(|p| p.split_once(')')).map_or("", |(a, _)| a);
    let mut names: Vec<String> = Vec::new();
    let b = inner.as_bytes();
    let mut k = 0;
    while k < b.len() {
        let start = k;
        while b[k] == b'[' {
            k += 1;
        }
        if b[k] == b'L' {
            while b[k] != b';' {
                k += 1;
            }
        }
        k += 1;
        let d = &inner[start..k];
        names.push(if d.starts_with('[') {
            d.replace('/', ".")
        } else if let Some(n) = d.strip_prefix('L').and_then(|n| n.strip_suffix(';')) {
            n.replace('/', ".")
        } else {
            String::from(PRIMITIVE_NAMES.iter().find(|(x, _)| *x == d).map_or(d, |(_, n)| *n))
        });
    }
    let a = object::new_array(object::id_named("[Ljava.lang.Class;"), names.len(), 8);
    for (k, n) in names.iter().enumerate() {
        let id = object::id_named(n);
        if id == 0 {
            return fail("java.lang.IllegalStateException", n);
        }
        unsafe { set_word(a, 1 + k, object::class_object(id)) };
    }
    Ret::of(a)
}

/// An enum class's constants in their ordinal order: its static fields of its own type flagged ACC_ENUM (0x4000), each read from its static slot once the class is initialised (the values its `<clinit>` made); None for a class that is no enum.
pub unsafe fn enum_constants(class: u32) -> Result<Option<Vec<i64>>, i64> {
    let t = object::initialise(class);
    if t != 0 {
        return Err(t);
    }
    let own = descriptor(class);
    let mut out: Vec<i64> = Vec::new();
    for (_, ty, place, access) in object::fields_of(class) {
        if place & abi::FIELD_STATIC != 0 && access & 0x4000 != 0 && unsafe { jstring::to_rust(ty) } == own {
            out.push(unsafe { object::static_slot(place & !abi::FIELD_STATIC) });
        }
    }
    if out.is_empty() {
        return Ok(None);
    }
    out.sort_by_key(|&e| if e == 0 { i64::MAX } else { unsafe { word(e, crate::util::ORDINAL) } });
    Ok(Some(out))
}
/// `Class.getEnumConstants()[Ljava/lang/Object;`: the constants (an array of the enum's own array class where the image has it), null for a class that is no enum (Java's).
pub unsafe fn class_get_enum_constants(this: i64) -> Ret {
    let class = unsafe { object::class_of_object(this) };
    match unsafe { enum_constants(class) } {
        Ok(Some(v)) => {
            let mut arr = object::id_named(&alloc::format!("[L{};", jstring::to_rust(object::class_name(class))));
            if arr == 0 {
                arr = object::id_named("[Ljava.lang.Object;");
            }
            let a = object::new_array(arr, v.len(), 8);
            for (k, &e) in v.iter().enumerate() {
                unsafe { set_word(a, 1 + k, e) };
            }
            Ret::of(a)
        }
        Ok(None) => Ret::of(0),
        Err(t) => Ret::throw(t),
    }
}
