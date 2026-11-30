//! android.content.Intent, android.os.Bundle and android.content.ComponentName as an activity's launch reads them: the launcher's intent (MAIN, LAUNCHER, its component), a Bundle of named values over the library's table (collections.rs), an intent's extras in one.
//! Starting another activity, or a service, or sending a broadcast, is not built: ferros launches the one activity (said where it is asked).

use crate::object::{self, set_word, word};
use crate::{Ret, abi, collections, jlang, jstring};

/// A new Bundle (its table made).
pub fn new_bundle() -> i64 {
    let b = object::new(object::id(abi::BUNDLE));
    unsafe { collections::table_init(b) };
    b
}
/// `Bundle.<init>()V`, `<init>(I)V`, `<init>(Landroid/os/Bundle;)V` (a copy).
pub unsafe fn bundle_init(this: i64) -> i64 {
    unsafe { collections::table_init(this) }
}
pub unsafe fn bundle_init_capacity(this: i64, _n: i64) -> i64 {
    unsafe { collections::table_init(this) }
}
pub unsafe fn bundle_init_copy(this: i64, from: i64) -> i64 {
    unsafe { collections::table_init(this) };
    if from != 0 {
        let src = unsafe { collections::table(from) }.clone();
        *unsafe { collections::table(this) } = src;
    }
    0
}
/// A Bundle's value of `key`, or None.
unsafe fn get(b: i64, key: i64) -> Option<i64> {
    let r = unsafe { collections::map_contains_key(b, key) };
    if r.value == 0 {
        return None;
    }
    Some(unsafe { collections::map_get(b, key) }.value)
}
/// `Bundle.putString(Ljava/lang/String;Ljava/lang/String;)V` and every put of an object (a Parcelable, a Bundle, a Serializable, a CharSequence, a list): the value as it is.
pub unsafe fn put_object(this: i64, key: i64, v: i64) -> i64 {
    unsafe { collections::map_put(this, key, v) }.thrown
}
/// `Bundle.putInt(Ljava/lang/String;I)V`, `putLong(…J)V`, `putBoolean(…Z)V`: boxed.
pub unsafe fn put_int(this: i64, key: i64, v: i64) -> i64 {
    unsafe { put_object(this, key, jlang::integer_value_of(v).value) }
}
pub unsafe fn put_long(this: i64, key: i64, v: i64) -> i64 {
    unsafe { put_object(this, key, jlang::long_value_of(v).value) }
}
pub unsafe fn put_boolean(this: i64, key: i64, v: i64) -> i64 {
    unsafe { put_object(this, key, jlang::boolean_value_of(v).value) }
}
/// `Bundle.get(Ljava/lang/String;)…`, `getString(Ljava/lang/String;)…`, `getString(…;…)…`, `getParcelable(…)…`, `getBundle(…)…`, `getSerializable(…)…`: the value, else null (the default where given).
pub unsafe fn get_object(this: i64, key: i64) -> Ret {
    Ret::of(unsafe { get(this, key) }.unwrap_or(0))
}
pub unsafe fn get_object_default(this: i64, key: i64, default: i64) -> Ret {
    Ret::of(unsafe { get(this, key) }.filter(|&v| v != 0).unwrap_or(default))
}
/// `Bundle.getInt(…;I)I`, `getInt(…)I`, `getLong(…;J)J`, `getLong(…)J`, `getBoolean(…;Z)Z`, `getBoolean(…)Z`: the box's value, else the default (0 or false).
pub unsafe fn get_number(this: i64, key: i64, default: i64) -> Ret {
    match unsafe { get(this, key) } {
        Some(v) if v != 0 => Ret::of(unsafe { word(v, 0) }),
        _ => Ret::of(default),
    }
}
pub unsafe fn get_number_zero(this: i64, key: i64) -> Ret {
    unsafe { get_number(this, key, 0) }
}
/// `Bundle.containsKey(Ljava/lang/String;)Z`, `remove(…)V`, `isEmpty()Z`, `size()I`, `keySet()…`, `putAll(Landroid/os/Bundle;)V`, `clear()V`.
pub unsafe fn contains_key(this: i64, key: i64) -> Ret {
    unsafe { collections::map_contains_key(this, key) }
}
pub unsafe fn remove(this: i64, key: i64) -> i64 {
    unsafe { collections::map_remove(this, key) }.thrown
}
pub unsafe fn is_empty(this: i64) -> Ret {
    unsafe { collections::table_is_empty(this) }
}
pub unsafe fn size(this: i64) -> Ret {
    unsafe { collections::table_size(this) }
}
pub fn key_set(this: i64) -> Ret {
    collections::map_key_set(this)
}
pub unsafe fn put_all(this: i64, from: i64) -> i64 {
    if from == 0 {
        return object::throw(abi::NULL_POINTER);
    }
    for (_, k, v) in unsafe { collections::table(from) }.clone() {
        let t = unsafe { put_object(this, k, v) };
        if t != 0 {
            return t;
        }
    }
    0
}
pub unsafe fn clear(this: i64) -> i64 {
    unsafe { collections::table_clear(this) }
}

/// `Intent`'s area: word 0 its action, 1 its data, 2 its extras (a Bundle, made at the first put), 3 its component, 4 its flags, 5 its categories (a HashSet), 6 its package, 7 its type.
const ACTION: usize = 0;
const DATA: usize = 1;
const EXTRAS: usize = 2;
const COMPONENT: usize = 3;
const FLAGS: usize = 4;
const CATEGORIES: usize = 5;
const PACKAGE: usize = 6;
const TYPE: usize = 7;
/// The references an Intent's area holds (every word but its flags), for the collector.
pub const INTENT_REFS: u8 = !(1 << FLAGS);

/// `Intent.<init>()V`, `<init>(Ljava/lang/String;)V`, `<init>(Ljava/lang/String;Landroid/net/Uri;)V`, `<init>(Landroid/content/Context;Ljava/lang/Class;)V`, `<init>(Landroid/content/Intent;)V`.
pub unsafe fn init(this: i64) -> i64 {
    for k in 0..abi::AREA_WORDS {
        unsafe { set_word(this, k, 0) };
    }
    0
}
pub unsafe fn init_action(this: i64, action: i64) -> i64 {
    unsafe { init(this) };
    unsafe { set_word(this, ACTION, action) };
    0
}
pub unsafe fn init_action_data(this: i64, action: i64, data: i64) -> i64 {
    unsafe { init_action(this, action) };
    unsafe { set_word(this, DATA, data) };
    0
}
pub unsafe fn init_class(this: i64, context: i64, class: i64) -> i64 {
    unsafe { init(this) };
    unsafe { set_word(this, COMPONENT, component_of(context, class)) };
    0
}
pub unsafe fn init_copy(this: i64, from: i64) -> i64 {
    if from == 0 {
        return object::throw(abi::NULL_POINTER);
    }
    for k in 0..abi::AREA_WORDS {
        unsafe { set_word(this, k, word(from, k)) };
    }
    0
}
/// A ComponentName of this package and a class object's class.
unsafe fn component_of(_context: i64, class: i64) -> i64 {
    let c = object::new(object::id_named("android.content.ComponentName"));
    unsafe {
        set_word(c, 0, object::package_name());
        set_word(c, 1, if class == 0 { 0 } else { object::class_name(object::class_of_object(class)) });
    }
    c
}
/// `Intent.getAction()…`, `setAction(…)…`, `getData()…`, `setData(…)…`, `getFlags()I`, `setFlags(I)…`, `addFlags(I)…`, `getComponent()…`, `setComponent(…)…`, `setClass(Landroid/content/Context;Ljava/lang/Class;)…`, `getPackage()…`, `setPackage(…)…`, `getType()…`, `setType(…)…`.
pub unsafe fn get_action(this: i64) -> Ret {
    Ret::of(unsafe { word(this, ACTION) })
}
pub unsafe fn set_action(this: i64, a: i64) -> Ret {
    unsafe { set_word(this, ACTION, a) };
    Ret::of(this)
}
pub unsafe fn get_data(this: i64) -> Ret {
    Ret::of(unsafe { word(this, DATA) })
}
pub unsafe fn set_data(this: i64, d: i64) -> Ret {
    unsafe { set_word(this, DATA, d) };
    Ret::of(this)
}
pub unsafe fn get_flags(this: i64) -> Ret {
    Ret::of(unsafe { word(this, FLAGS) })
}
pub unsafe fn set_flags(this: i64, f: i64) -> Ret {
    unsafe { set_word(this, FLAGS, f) };
    Ret::of(this)
}
pub unsafe fn add_flags(this: i64, f: i64) -> Ret {
    unsafe { set_word(this, FLAGS, word(this, FLAGS) | f) };
    Ret::of(this)
}
pub unsafe fn get_component(this: i64) -> Ret {
    Ret::of(unsafe { word(this, COMPONENT) })
}
pub unsafe fn set_component(this: i64, c: i64) -> Ret {
    unsafe { set_word(this, COMPONENT, c) };
    Ret::of(this)
}
pub unsafe fn set_class(this: i64, context: i64, class: i64) -> Ret {
    unsafe { set_word(this, COMPONENT, component_of(context, class)) };
    Ret::of(this)
}
pub unsafe fn get_package(this: i64) -> Ret {
    Ret::of(unsafe { word(this, PACKAGE) })
}
pub unsafe fn set_package(this: i64, p: i64) -> Ret {
    unsafe { set_word(this, PACKAGE, p) };
    Ret::of(this)
}
pub unsafe fn get_type(this: i64) -> Ret {
    Ret::of(unsafe { word(this, TYPE) })
}
pub unsafe fn set_type(this: i64, t: i64) -> Ret {
    unsafe { set_word(this, TYPE, t) };
    Ret::of(this)
}
/// `Intent.addCategory(Ljava/lang/String;)…`, `hasCategory(…)Z`, `getCategories()…` (null where none, as Android's).
pub unsafe fn add_category(this: i64, c: i64) -> Ret {
    let mut set = unsafe { word(this, CATEGORIES) };
    if set == 0 {
        set = collections::empty_set().value;
        unsafe { set_word(this, CATEGORIES, set) };
    }
    let r = unsafe { collections::set_add(set, c) };
    if r.thrown != 0 { r } else { Ret::of(this) }
}
pub unsafe fn has_category(this: i64, c: i64) -> Ret {
    let set = unsafe { word(this, CATEGORIES) };
    if set == 0 { Ret::of(0) } else { unsafe { collections::set_contains(set, c) } }
}
pub unsafe fn get_categories(this: i64) -> Ret {
    Ret::of(unsafe { word(this, CATEGORIES) })
}
/// An intent's extras, made at the first put.
unsafe fn extras(this: i64) -> i64 {
    let mut b = unsafe { word(this, EXTRAS) };
    if b == 0 {
        b = new_bundle();
        unsafe { set_word(this, EXTRAS, b) };
    }
    b
}
/// `Intent.putExtra(Ljava/lang/String;…)…` of an object (a string, a Parcelable, a Bundle, a Serializable, a CharSequence), an int, a long, a boolean: into its extras; `putExtras(Landroid/os/Bundle;)…`; `getExtras()…` (a copy, null where it has none, as Android's); `hasExtra(…)Z`; `getStringExtra(…)…`, `getParcelableExtra(…)…`, `getBundleExtra`, `getSerializableExtra` (null where absent), `getIntExtra(…;I)I`, `getLongExtra(…;J)J`, `getBooleanExtra(…;Z)Z` (the default where absent); `removeExtra(…)V`.
pub unsafe fn put_extra_object(this: i64, key: i64, v: i64) -> Ret {
    let t = unsafe { put_object(extras(this), key, v) };
    if t != 0 { Ret::throw(t) } else { Ret::of(this) }
}
pub unsafe fn put_extra_int(this: i64, key: i64, v: i64) -> Ret {
    let t = unsafe { put_int(extras(this), key, v) };
    if t != 0 { Ret::throw(t) } else { Ret::of(this) }
}
pub unsafe fn put_extra_long(this: i64, key: i64, v: i64) -> Ret {
    let t = unsafe { put_long(extras(this), key, v) };
    if t != 0 { Ret::throw(t) } else { Ret::of(this) }
}
pub unsafe fn put_extra_boolean(this: i64, key: i64, v: i64) -> Ret {
    let t = unsafe { put_boolean(extras(this), key, v) };
    if t != 0 { Ret::throw(t) } else { Ret::of(this) }
}
pub unsafe fn put_extras(this: i64, b: i64) -> Ret {
    let t = unsafe { put_all(extras(this), b) };
    if t != 0 { Ret::throw(t) } else { Ret::of(this) }
}
pub unsafe fn get_extras(this: i64) -> Ret {
    let b = unsafe { word(this, EXTRAS) };
    if b == 0 {
        return Ret::of(0);
    }
    let c = new_bundle();
    unsafe { bundle_init_copy(c, b) };
    Ret::of(c)
}
pub unsafe fn has_extra(this: i64, key: i64) -> Ret {
    let b = unsafe { word(this, EXTRAS) };
    if b == 0 { Ret::of(0) } else { unsafe { contains_key(b, key) } }
}
pub unsafe fn get_extra_object(this: i64, key: i64) -> Ret {
    let b = unsafe { word(this, EXTRAS) };
    if b == 0 { Ret::of(0) } else { unsafe { get_object(b, key) } }
}
pub unsafe fn get_extra_number(this: i64, key: i64, default: i64) -> Ret {
    let b = unsafe { word(this, EXTRAS) };
    if b == 0 { Ret::of(default) } else { unsafe { get_number(b, key, default) } }
}
pub unsafe fn remove_extra(this: i64, key: i64) -> i64 {
    let b = unsafe { word(this, EXTRAS) };
    if b == 0 { 0 } else { unsafe { remove(b, key) } }
}

/// The launcher's intent, as Android starts a launcher activity: MAIN, the LAUNCHER category, its component, FLAG_ACTIVITY_NEW_TASK.
pub unsafe fn launch_intent(activity: i64) -> i64 {
    let i = object::new(object::id(abi::INTENT));
    unsafe { init_action(i, jstring::from_str("android.intent.action.MAIN")) };
    unsafe { add_category(i, jstring::from_str("android.intent.category.LAUNCHER")) };
    let c = object::new(object::id_named("android.content.ComponentName"));
    unsafe {
        set_word(c, 0, object::package_name());
        set_word(c, 1, object::class_name(object::class_of(activity)));
        set_word(i, COMPONENT, c);
        set_word(i, FLAGS, 0x1000_0000);
    }
    i
}

/// `ComponentName.<init>(Ljava/lang/String;Ljava/lang/String;)V`, `<init>(Landroid/content/Context;Ljava/lang/Class;)V`, `getPackageName()…`, `getClassName()…`, `flattenToString()…` (package/class, as Android writes it).
pub unsafe fn component_init(this: i64, package: i64, class: i64) -> i64 {
    unsafe {
        set_word(this, 0, package);
        set_word(this, 1, class);
    }
    0
}
pub unsafe fn component_init_class(this: i64, _context: i64, class: i64) -> i64 {
    unsafe {
        set_word(this, 0, object::package_name());
        set_word(this, 1, if class == 0 { 0 } else { object::class_name(object::class_of_object(class)) });
    }
    0
}
pub unsafe fn component_package(this: i64) -> Ret {
    Ret::of(unsafe { word(this, 0) })
}
pub unsafe fn component_class(this: i64) -> Ret {
    Ret::of(unsafe { word(this, 1) })
}
pub unsafe fn component_flatten(this: i64) -> Ret {
    let (p, c) = unsafe { (word(this, 0), word(this, 1)) };
    let t = |s: i64| if s == 0 { alloc::string::String::new() } else { unsafe { jstring::to_rust(s) } };
    Ret::of(jstring::from_str(&alloc::format!("{}/{}", t(p), t(c))))
}
/// The references a ComponentName's area holds (its package and class), for the collector.
pub const COMPONENT_REFS: u8 = 0b11;

/// `Context.startActivity(Landroid/content/Intent;)V`, `startService(…)…`: ferros launches the one activity and runs no other component yet: an ActivityNotFoundException for an activity (the app handles it as no app that can), null for a service (Android's answer where none is found); a broadcast is receivers.rs's.
pub fn start_activity(_this: i64, _intent: i64) -> i64 {
    object::throw_named("android.content.ActivityNotFoundException", jstring::from_str("ferros runs one activity of an app today"))
}
pub fn start_service(_this: i64, _intent: i64) -> Ret {
    Ret::of(0)
}
/// `ComponentName.<init>(Landroid/content/Context;Ljava/lang/String;)V`: this package and the class's name; `compareTo(…)I`, `equals(…)Z`, `hashCode()I` by package then class (Android's).
pub unsafe fn component_init_name(this: i64, _context: i64, class: i64) -> i64 {
    unsafe {
        set_word(this, 0, object::package_name());
        set_word(this, 1, class);
    }
    0
}
pub unsafe fn component_compare_to(this: i64, other: i64) -> Ret {
    if other == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    let r = unsafe { jstring::compare_to(word(this, 0), word(other, 0)) };
    if r.thrown != 0 || r.value != 0 {
        return r;
    }
    unsafe { jstring::compare_to(word(this, 1), word(other, 1)) }
}
pub unsafe fn component_equals(this: i64, other: i64) -> Ret {
    if other == 0 || unsafe { object::class_of(other) } != unsafe { object::class_of(this) } {
        return Ret::of(0);
    }
    Ret::of((unsafe { jstring::units(word(this, 0)) == jstring::units(word(other, 0)) && jstring::units(word(this, 1)) == jstring::units(word(other, 1)) }) as i64)
}
pub unsafe fn component_hash_code(this: i64) -> Ret {
    let a = unsafe { jstring::hash_code(word(this, 0)) }.value as i32;
    let b = unsafe { jstring::hash_code(word(this, 1)) }.value as i32;
    // Android's: the package's hash plus the class's (an int sum, wrapping as Java's).
    Ret::of(i64::from(a.wrapping_add(b)))
}
