//! The manifest's content providers, made as Android's ActivityThread makes them (docs/APK.md "The launch"): after the application's `attachBaseContext` and before its `onCreate`, in the manifest's order, each made thru its constructor taking nothing, given the application as its context and its ProviderInfo (`attachInfo`: the app's override first), which runs its `onCreate`.
//! `PackageManager.getProviderInfo` answers a provider's ProviderInfo from the manifest: its class, its authority, its meta-data as a Bundle (a value as a string, a resource as its id), which AndroidX's startup reads its initializers from.

use crate::object::{self, set_word, word};
use crate::xml::{Doc, Event};
use crate::{Ret, abi, intent, jstring};
use alloc::string::String;
use alloc::vec::Vec;

/// A provider of the manifest: its class's name, its authorities, its meta-data (name, a string value or a resource id), whether it is enabled (a resource's value is taken as on).
pub struct Provider {
    pub class: String,
    pub authority: String,
    pub meta: Vec<(String, Meta)>,
    pub enabled: bool,
    /// android:exported and android:grantUriPermissions (false where the manifest says nothing: Android's default for a component with no intent filter).
    pub exported: bool,
    pub grant: bool,
}

/// A `<meta-data>` value as Android's PackageParser puts it in the Bundle: `android:value` as its type (text, an int, a boolean, a float; a reference followed to its value), `android:resource` as the resource's id.
#[derive(Clone, Debug, PartialEq)]
pub enum Meta {
    Text(String),
    Int(i32),
    Bool(bool),
    Float(f32),
}
/// The manifest's `<application>`, read once: its meta-data (the class, authority and flags unused).
pub fn application() -> Option<&'static Provider> {
    static mut APP: Option<Vec<Provider>> = None;
    let l = unsafe { &mut *core::ptr::addr_of_mut!(APP) };
    l.get_or_insert_with(|| components("application")).first()
}
/// The manifest's providers, read once.
pub fn providers() -> &'static [Provider] {
    static mut LIST: Option<Vec<Provider>> = None;
    let l = unsafe { &mut *core::ptr::addr_of_mut!(LIST) };
    l.get_or_insert_with(|| components("provider"))
}
/// The manifest's services and activities (activity-alias included, by its own name), read once each: their classes and meta-data, for `getServiceInfo` and `getActivityInfo`.
pub fn services() -> &'static [Provider] {
    static mut LIST: Option<Vec<Provider>> = None;
    let l = unsafe { &mut *core::ptr::addr_of_mut!(LIST) };
    l.get_or_insert_with(|| components("service"))
}
pub fn activities() -> &'static [Provider] {
    static mut LIST: Option<Vec<Provider>> = None;
    let l = unsafe { &mut *core::ptr::addr_of_mut!(LIST) };
    l.get_or_insert_with(|| {
        let mut v = components("activity");
        v.extend(components("activity-alias"));
        v
    })
}
/// The manifest's receivers, read once.
pub fn receivers() -> &'static [Provider] {
    static mut LIST: Option<Vec<Provider>> = None;
    let l = unsafe { &mut *core::ptr::addr_of_mut!(LIST) };
    l.get_or_insert_with(|| components("receiver"))
}
/// An array of info objects (class `android.content.pm.<class>`) for components.
pub fn info_array(list: &[Provider], class: &str) -> i64 {
    let a = object::new_array(object::id_named(&alloc::format!("[Landroid.content.pm.{class};")), list.len(), 8);
    for (k, p) in list.iter().enumerate() {
        unsafe { set_word(a, 1 + k, info_of_class(p, &alloc::format!("android.content.pm.{class}"))) };
    }
    a
}
/// The manifest's elements of one tag (a provider, a service, an activity), each with its class, its authorities, its meta-data and whether it is enabled.
fn components(want: &str) -> Vec<Provider> {
    let mut out: Vec<Provider> = Vec::new();
    let Some(doc) = object::file("AndroidManifest.xml").and_then(|b| Doc::read(b).ok()) else { return out };
    let package = unsafe { jstring::to_rust(object::package_name()) };
    // The component whose elements are open: meta-data inside it belongs to it.
    let mut depth_in: Option<usize> = None;
    let mut depth = 0usize;
    for e in &doc.events {
        match e {
            Event::Start { name, attrs } => {
                depth += 1;
                let tag = doc.text(*name);
                let text = |id: u32| attrs.iter().find(|a| a.id == id).and_then(|a| a.raw).map(|k| doc.text(k));
                if tag == want {
                    // android:name (0x01010003), android:authorities (0x01010018), android:enabled (0x0101000e).
                    let class = text(0x0101_0003).unwrap_or_default();
                    // A name as the manifest gives it, made full as toka's axml.rs makes it: `.Foo` and `Foo` under the package, `a.b.Foo` as it stands.
                    let class = if class.starts_with('.') {
                        alloc::format!("{package}{class}")
                    } else if class.contains('.') {
                        class
                    } else {
                        alloc::format!("{package}.{class}")
                    };
                    let enabled = attrs.iter().find(|a| a.id == 0x0101_000e).is_none_or(|a| a.value.ty != crate::res::TYPE_INT_BOOLEAN || a.value.data != 0);
                    // android:exported (0x01010010), android:grantUriPermissions (0x0101001b): booleans.
                    let flag = |id: u32| attrs.iter().find(|a| a.id == id).is_some_and(|a| a.value.ty == crate::res::TYPE_INT_BOOLEAN && a.value.data != 0);
                    out.push(Provider { class, authority: text(0x0101_0018).unwrap_or_default(), meta: Vec::new(), enabled, exported: flag(0x0101_0010), grant: flag(0x0101_001b) });
                    depth_in = Some(depth);
                } else if tag == "meta-data" && depth_in.is_some() {
                    let n = text(0x0101_0003).unwrap_or_default();
                    // android:value (0x01010024) by its type, a reference followed; else android:resource (0x01010025) as its id.
                    let v = match attrs.iter().find(|a| a.id == 0x0101_0024) {
                        Some(a) => meta_value(&doc, a),
                        None => Meta::Int(attrs.iter().find(|a| a.id == 0x0101_0025).map_or(0, |a| a.value.data as i32)),
                    };
                    if let Some(p) = out.last_mut() {
                        p.meta.push((n, v));
                    }
                }
            }
            Event::End { .. } => {
                if depth_in == Some(depth) {
                    depth_in = None;
                }
                depth -= 1;
            }
        }
    }
    out
}

/// A provider's ProviderInfo: word 0 its class name, 1 its authority, 2 its meta-data (a Bundle), 3 the package, 4 exported, 5 grantUriPermissions, 6 enabled.
pub fn info_of(p: &Provider) -> i64 {
    info_of_class(p, "android.content.pm.ProviderInfo")
}
/// A component's info object of class `class` (a ProviderInfo, ServiceInfo or ActivityInfo), laid out as `info_of` says.
fn info_of_class(p: &Provider, class: &str) -> i64 {
    let i = object::new(object::id_named(class));
    let meta = intent::new_bundle();
    for (n, v) in &p.meta {
        let key = jstring::from_str(n);
        let _ = match v {
            Meta::Text(t) => unsafe { intent::put_object(meta, key, jstring::from_str(t)) },
            Meta::Int(x) => unsafe { intent::put_int(meta, key, i64::from(*x)) },
            Meta::Bool(b) => unsafe { intent::put_boolean(meta, key, *b as i64) },
            Meta::Float(f) => unsafe { intent::put_object(meta, key, crate::jlang::float_value_of(f64::from(*f)).value) },
        };
    }
    unsafe {
        set_word(i, 0, jstring::from_str(&p.class));
        set_word(i, 1, jstring::from_str(&p.authority));
        set_word(i, 2, meta);
        set_word(i, 3, object::package_name());
        set_word(i, 4, p.exported as i64);
        set_word(i, 5, p.grant as i64);
        set_word(i, 6, p.enabled as i64);
    }
    i
}
/// The references a ProviderInfo's area holds, for the collector.
pub const INFO_REFS: u8 = 0b1111;

/// `PackageItemInfo.name`, `packageName`, `metaData`; `ProviderInfo.authority`.
pub unsafe fn info_name(this: i64) -> Ret {
    Ret::of(unsafe { word(this, 0) })
}
pub unsafe fn info_authority(this: i64) -> Ret {
    Ret::of(unsafe { word(this, 1) })
}
pub unsafe fn info_meta_data(this: i64) -> Ret {
    Ret::of(unsafe { word(this, 2) })
}
pub unsafe fn info_package_name(this: i64) -> Ret {
    Ret::of(unsafe { word(this, 3) })
}
/// `ComponentInfo.exported:Z`, `enabled:Z`, `ProviderInfo.grantUriPermissions:Z`.
pub unsafe fn info_exported(this: i64) -> Ret {
    Ret::of(unsafe { word(this, 4) })
}
pub unsafe fn info_grant(this: i64) -> Ret {
    Ret::of(unsafe { word(this, 5) })
}
pub unsafe fn info_enabled(this: i64) -> Ret {
    Ret::of(unsafe { word(this, 6) })
}

/// `PackageManager.getProviderInfo(Landroid/content/ComponentName;I)…`: the manifest's provider of that class; NameNotFoundException for one it has not.
pub unsafe fn get_provider_info(_this: i64, component: i64, _flags: i64) -> Ret {
    let class = if component == 0 { String::new() } else { unsafe { jstring::to_rust(word(component, 1)) } };
    match providers().iter().find(|p| p.class == class) {
        Some(p) => Ret::of(info_of(p)),
        None => Ret::throw(object::throw_named("android.content.pm.PackageManager$NameNotFoundException", jstring::from_str(&class))),
    }
}

/// `PackageManager.getServiceInfo(Landroid/content/ComponentName;I)…`, `getActivityInfo(…)…`: the manifest's service or activity of that class (its name and meta-data); NameNotFoundException for one it has not.
pub unsafe fn get_service_info(_this: i64, component: i64, _flags: i64) -> Ret {
    unsafe { component_info(component, services(), "android.content.pm.ServiceInfo") }
}
pub unsafe fn get_activity_info(_this: i64, component: i64, _flags: i64) -> Ret {
    unsafe { component_info(component, activities(), "android.content.pm.ActivityInfo") }
}
unsafe fn component_info(component: i64, list: &[Provider], class: &str) -> Ret {
    let name = if component == 0 { String::new() } else { unsafe { jstring::to_rust(word(component, 1)) } };
    match list.iter().find(|p| p.class == name) {
        Some(p) => Ret::of(info_of_class(p, class)),
        None => Ret::throw(object::throw_named("android.content.pm.PackageManager$NameNotFoundException", jstring::from_str(&name))),
    }
}

/// `ContentProvider`'s area: word 0 its context, word 1 its authority.
pub const PROVIDER_REFS: u8 = 0b11;

/// `ContentProvider.<init>()V`, `getContext()…`, `attachInfo(Landroid/content/Context;Landroid/content/pm/ProviderInfo;)V` (the platform's: the context and authority kept, then `onCreate()Z`, the app's).
pub unsafe fn init(this: i64) -> i64 {
    unsafe {
        set_word(this, 0, 0);
        set_word(this, 1, 0);
    }
    0
}
pub unsafe fn get_context(this: i64) -> Ret {
    Ret::of(unsafe { word(this, 0) })
}
pub unsafe fn attach_info(this: i64, context: i64, info: i64) -> i64 {
    unsafe {
        set_word(this, 0, context);
        set_word(this, 1, if info == 0 { 0 } else { word(info, 1) });
    }
    match unsafe { object::call(abi::ON_CREATE_PROVIDER, this, [0; 4]) } {
        Some(r) => r.thrown,
        None => 0,
    }
}

/// Every enabled provider of the manifest made and attached to the application, in order (the host, between the application's `attachBaseContext` and its `onCreate`): the first exception, and the providers made (kept for the process).
pub fn launch(application: i64) -> i64 {
    for p in providers() {
        if !p.enabled {
            continue;
        }
        let class = object::id_named(&p.class);
        if class == 0 {
            crate::say_line(&alloc::format!("android: provider {} is no class of the image; not made", p.class));
            continue;
        }
        let Some((_, ctor)) = object::ctors_of(class).into_iter().find(|(proto, _)| unsafe { jstring::to_rust(*proto) } == "()V") else {
            crate::say_line(&alloc::format!("android: provider {} has no constructor taking nothing; not made", p.class));
            continue;
        };
        let t = object::initialise(class);
        if t != 0 {
            return t;
        }
        let o = object::alloc(object::instance_size(class));
        unsafe { (o as *mut u64).write(u64::from(class)) };
        object::keep(o);
        let r = object::invoke(ctor, &[o], true);
        if r.thrown != 0 {
            return r.thrown;
        }
        let info = info_of(p);
        object::keep(info);
        let t = match unsafe { object::call(abi::ATTACH_INFO, o, [application, info, 0, 0]) } {
            Some(r) => r.thrown,
            None => unsafe { attach_info(o, application, info) },
        };
        object::let_go(info);
        if t != 0 {
            return t;
        }
        crate::say_line(&alloc::format!("android: provider {} made", p.class));
    }
    0
}

/// A meta-data attribute's value: its raw text, else its typed value (a reference followed thru the resource table).
fn meta_value(doc: &Doc, a: &crate::xml::Attr) -> Meta {
    use crate::res;
    if let Some(k) = a.raw {
        return Meta::Text(doc.text(k));
    }
    let v = if a.value.ty == res::TYPE_REFERENCE { crate::resources::follow_value(a.value, 0).unwrap_or(a.value) } else { a.value };
    match v.ty {
        res::TYPE_STRING if a.value.ty == res::TYPE_REFERENCE => Meta::Text(crate::resources::string_of(i64::from(a.value.data)).map_or(String::new(), |s| unsafe { jstring::to_rust(s) })),
        res::TYPE_STRING => Meta::Text(doc.text(v.data)),
        res::TYPE_INT_BOOLEAN => Meta::Bool(v.data != 0),
        res::TYPE_FLOAT => Meta::Float(f32::from_bits(v.data)),
        _ => Meta::Int(v.data as i32),
    }
}
/// The application's meta-data as a Bundle (`ApplicationInfo.metaData`), or null where it has none.
pub fn application_meta() -> i64 {
    match application() {
        Some(p) if !p.meta.is_empty() => unsafe { word(info_of(p), 2) },
        _ => 0,
    }
}
