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
    pub meta: Vec<(String, Result<String, u32>)>,
    pub enabled: bool,
}

/// The manifest's providers, read once.
pub fn providers() -> &'static [Provider] {
    static mut LIST: Option<Vec<Provider>> = None;
    let l = unsafe { &mut *core::ptr::addr_of_mut!(LIST) };
    l.get_or_insert_with(|| {
        let mut out: Vec<Provider> = Vec::new();
        let Some(doc) = object::file("AndroidManifest.xml").and_then(|b| Doc::read(b).ok()) else { return out };
        let package = unsafe { jstring::to_rust(object::package_name()) };
        // The provider whose elements are open: meta-data inside it belongs to it.
        let mut depth_in: Option<usize> = None;
        let mut depth = 0usize;
        for e in &doc.events {
            match e {
                Event::Start { name, attrs } => {
                    depth += 1;
                    let tag = doc.text(*name);
                    let text = |id: u32| attrs.iter().find(|a| a.id == id).and_then(|a| a.raw).map(|k| doc.text(k));
                    if tag == "provider" {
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
                        out.push(Provider { class, authority: text(0x0101_0018).unwrap_or_default(), meta: Vec::new(), enabled });
                        depth_in = Some(depth);
                    } else if tag == "meta-data" && depth_in.is_some() {
                        let n = text(0x0101_0003).unwrap_or_default();
                        // android:value (0x01010024) as text, else android:resource (0x01010025) as an id.
                        let v = match text(0x0101_0024) {
                            Some(t) => Ok(t),
                            None => Err(attrs.iter().find(|a| a.id == 0x0101_0025).map_or(0, |a| a.value.data)),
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
    })
}

/// A provider's ProviderInfo: word 0 its class name, 1 its authority, 2 its meta-data (a Bundle), 3 the package.
pub fn info_of(p: &Provider) -> i64 {
    let i = object::new(object::id_named("android.content.pm.ProviderInfo"));
    let meta = intent::new_bundle();
    for (n, v) in &p.meta {
        let key = jstring::from_str(n);
        let _ = match v {
            Ok(t) => unsafe { intent::put_object(meta, key, jstring::from_str(t)) },
            Err(id) => unsafe { intent::put_int(meta, key, i64::from(*id as i32)) },
        };
    }
    unsafe {
        set_word(i, 0, jstring::from_str(&p.class));
        set_word(i, 1, jstring::from_str(&p.authority));
        set_word(i, 2, meta);
        set_word(i, 3, object::package_name());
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

/// `PackageManager.getProviderInfo(Landroid/content/ComponentName;I)…`: the manifest's provider of that class; NameNotFoundException for one it has not.
pub unsafe fn get_provider_info(_this: i64, component: i64, _flags: i64) -> Ret {
    let class = if component == 0 { String::new() } else { unsafe { jstring::to_rust(word(component, 1)) } };
    match providers().iter().find(|p| p.class == class) {
        Some(p) => Ret::of(info_of(p)),
        None => Ret::throw(object::throw_named("android.content.pm.PackageManager$NameNotFoundException", jstring::from_str(&class))),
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
