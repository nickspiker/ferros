//! A context's services as ferros can honour them (docs/APK.md "Services"): `getSystemService` answers the layout inflater, an AccountManager (ferros keeps no accounts of other services, so it holds none), and null for every service ferros does not have, as Android answers for an unknown name; the PackageManager knows this package alone (NameNotFoundException for any other, none being installed beside it); a ContentResolver finds no provider (a query answers null, as Android's does for an authority nothing serves).

use crate::object::{self, set_word, word};
use crate::{Ret, jstring};
use alloc::string::String;

/// `Context.getSystemService(Ljava/lang/String;)…`: the service of that name, or null.
pub unsafe fn get_system_service(this: i64, name: i64) -> Ret {
    if name == 0 {
        return Ret::of(0);
    }
    let n = unsafe { jstring::to_rust(name) };
    unsafe { service(this, &n) }
}
/// The service named `n` for context `this`.
unsafe fn service(this: i64, n: &str) -> Ret {
    match n {
        "layout_inflater" => crate::inflate::from(this),
        "account" => Ret::of(singleton("android.accounts.AccountManager", 0)),
        "user" => Ret::of(singleton("android.os.UserManager", 0)),
        _ => {
            crate::say_line(&alloc::format!("android: no {n} service on ferros (null)"));
            Ret::of(0)
        }
    }
}
/// The service name of a service's class (Android's `getSystemServiceName` table, the services ferros answers and the common ones it does not).
fn name_of_class(class: &str) -> Option<&'static str> {
    Some(match class {
        "android.view.LayoutInflater" => "layout_inflater",
        "android.accounts.AccountManager" => "account",
        "android.view.WindowManager" => "window",
        "android.view.inputmethod.InputMethodManager" => "input_method",
        "android.net.ConnectivityManager" => "connectivity",
        "android.os.PowerManager" => "power",
        "android.app.ActivityManager" => "activity",
        "android.app.NotificationManager" => "notification",
        "android.app.AlarmManager" => "alarm",
        "android.app.job.JobScheduler" => "jobscheduler",
        "android.os.UserManager" => "user",
        "android.app.KeyguardManager" => "keyguard",
        "android.view.accessibility.AccessibilityManager" => "accessibility",
        "android.media.AudioManager" => "audio",
        "android.os.Vibrator" => "vibrator",
        "android.content.ClipboardManager" => "clipboard",
        "android.hardware.display.DisplayManager" => "display",
        "android.hardware.input.InputManager" => "input",
        "android.app.role.RoleManager" => "role",
        _ => return None,
    })
}
/// `Context.getSystemServiceName(Ljava/lang/Class;)…`, `getSystemService(Ljava/lang/Class;)…`.
pub unsafe fn get_system_service_name(_this: i64, class: i64) -> Ret {
    if class == 0 {
        return Ret::of(0);
    }
    let c = unsafe { jstring::to_rust(object::class_name(object::class_of_object(class))) };
    Ret::of(name_of_class(&c).map_or(0, jstring::from_str))
}
pub unsafe fn get_system_service_class(this: i64, class: i64) -> Ret {
    if class == 0 {
        return Ret::of(0);
    }
    let c = unsafe { jstring::to_rust(object::class_name(object::class_of_object(class))) };
    match name_of_class(&c) {
        Some(n) => unsafe { service(this, n) },
        None => Ret::of(0),
    }
}

/// One object of a platform class the library makes once and keeps (a service, a manager), its word 0 `w0`.
fn singleton(class: &str, w0: i64) -> i64 {
    static mut MADE: alloc::vec::Vec<(String, i64)> = alloc::vec::Vec::new();
    let list = unsafe { &mut *core::ptr::addr_of_mut!(MADE) };
    if let Some(&(_, o)) = list.iter().find(|(c, _)| c == class) {
        return o;
    }
    let o = object::new(object::id_named(class));
    unsafe { set_word(o, 0, w0) };
    object::keep(o);
    list.push((String::from(class), o));
    o
}

/// `AccountManager.get(Landroid/content/Context;)…`, `getAccounts()[Landroid/accounts/Account;`, `getAccountsByType(Ljava/lang/String;)[Landroid/accounts/Account;`: no accounts (the empty array).
pub fn account_manager_get(_context: i64) -> Ret {
    Ret::of(singleton("android.accounts.AccountManager", 0))
}
pub fn no_accounts(_this: i64) -> Ret {
    Ret::of(object::new_array(object::id_named("[Landroid.accounts.Account;"), 0, 8))
}
pub fn no_accounts_of(_this: i64, _kind: i64) -> Ret {
    no_accounts(0)
}

/// The manifest's version, read once: (versionCode, versionName).
fn version() -> (i64, String) {
    static mut V: Option<(i64, String)> = None;
    let v = unsafe { &mut *core::ptr::addr_of_mut!(V) };
    v.get_or_insert_with(|| {
        let mut out = (0, String::new());
        if let Some(doc) = object::file("AndroidManifest.xml").and_then(|b| crate::xml::Doc::read(b).ok()) {
            if let Some(crate::xml::Event::Start { attrs, .. }) = doc.events.first() {
                // android:versionCode (0x0101021b), android:versionName (0x0101021c).
                if let Some(a) = attrs.iter().find(|a| a.id == 0x0101_021b) {
                    out.0 = i64::from(a.value.data);
                }
                if let Some(a) = attrs.iter().find(|a| a.id == 0x0101_021c) {
                    out.1 = doc.text(a.raw.unwrap_or(a.value.data));
                }
            }
        }
        out
    })
    .clone()
}

/// `Context.getPackageManager()…`.
pub fn get_package_manager(_this: i64) -> Ret {
    Ret::of(singleton("android.content.pm.PackageManager", 0))
}
/// Whether a package name is this app's.
unsafe fn ours(name: i64) -> bool {
    name != 0 && unsafe { jstring::units(name) == jstring::units(object::package_name()) }
}
/// The NameNotFoundException for a package ferros has not (every other: none is installed beside the app).
unsafe fn not_found(name: i64) -> Ret {
    Ret::throw(object::throw_named("android.content.pm.PackageManager$NameNotFoundException", if name == 0 { 0 } else { name }))
}
/// `PackageManager.getPackageInfo(Ljava/lang/String;I)…` (and with PackageInfoFlags): this package's (its version, its application info); NameNotFoundException for any other.
pub unsafe fn get_package_info(_this: i64, name: i64, flags: i64) -> Ret {
    if !unsafe { ours(name) } {
        return unsafe { not_found(name) };
    }
    let p = object::new(object::id_named("android.content.pm.PackageInfo"));
    let (code, vname) = version();
    unsafe {
        set_word(p, 0, object::package_name());
        set_word(p, 1, code);
        set_word(p, 2, jstring::from_str(&vname));
        set_word(p, 3, application_info().value);
    }
    // The component arrays Android fills for the flags asked (GET_ACTIVITIES 1, GET_RECEIVERS 2, GET_SERVICES 4, GET_PROVIDERS 8), null for the rest.
    for (bit, slot, list, class) in [(1, 4, crate::providers::activities(), "ActivityInfo"), (2, 5, crate::providers::receivers(), "ActivityInfo"), (4, 6, crate::providers::services(), "ServiceInfo"), (8, 7, crate::providers::providers(), "ProviderInfo")] {
        if flags & bit != 0 {
            unsafe { set_word(p, slot, crate::providers::info_array(list, class)) };
        }
    }
    Ret::of(p)
}
/// `PackageManager.getPackageInfo(Ljava/lang/String;Landroid/content/pm/PackageManager$PackageInfoFlags;)…`: the flags object's value.
pub unsafe fn get_package_info_flags(this: i64, name: i64, flags: i64) -> Ret {
    let f = if flags == 0 { 0 } else { unsafe { word(flags, crate::jlang::VALUE) } };
    unsafe { get_package_info(this, name, f) }
}
/// `PackageInfo.activities`, `receivers`, `services`, `providers`: the arrays the flags asked for, else null (Android's).
pub unsafe fn info_activities(this: i64) -> Ret {
    Ret::of(unsafe { word(this, 4) })
}
pub unsafe fn info_receivers(this: i64) -> Ret {
    Ret::of(unsafe { word(this, 5) })
}
pub unsafe fn info_services(this: i64) -> Ret {
    Ret::of(unsafe { word(this, 6) })
}
pub unsafe fn info_providers(this: i64) -> Ret {
    Ret::of(unsafe { word(this, 7) })
}
/// `PackageInfo.packageName`, `versionCode`, `versionName`, `applicationInfo`, `getLongVersionCode()J`.
pub unsafe fn info_package_name(this: i64) -> Ret {
    Ret::of(unsafe { word(this, 0) })
}
pub unsafe fn info_version_code(this: i64) -> Ret {
    Ret::of(unsafe { word(this, 1) })
}
pub unsafe fn info_version_name(this: i64) -> Ret {
    Ret::of(unsafe { word(this, 2) })
}
pub unsafe fn info_application(this: i64) -> Ret {
    Ret::of(unsafe { word(this, 3) })
}
/// `PackageManager.getApplicationInfo(Ljava/lang/String;I)…`, `Context.getApplicationInfo()…`: this app's (its package, its target SDK 34, the platform shape the library is, its flags none, its process its package); NameNotFoundException for another.
pub unsafe fn get_application_info(_this: i64, name: i64, _flags: i64) -> Ret {
    if !unsafe { ours(name) } {
        return unsafe { not_found(name) };
    }
    application_info()
}
pub fn application_info() -> Ret {
    let a = object::new(object::id_named("android.content.pm.ApplicationInfo"));
    unsafe {
        set_word(a, 0, object::package_name());
        set_word(a, 1, 34);
        set_word(a, 2, 0);
        set_word(a, 3, crate::providers::application_meta());
    }
    Ret::of(a)
}
pub fn context_application_info(_this: i64) -> Ret {
    application_info()
}
/// `ApplicationInfo.packageName`, `processName` (the package: the app's one process), `targetSdkVersion`, `flags`, `uid` (one app, one uid: 10000, Android's first app id).
pub unsafe fn app_info_package_name(this: i64) -> Ret {
    Ret::of(unsafe { word(this, 0) })
}
pub unsafe fn app_info_target_sdk(this: i64) -> Ret {
    Ret::of(unsafe { word(this, 1) })
}
pub unsafe fn app_info_flags(this: i64) -> Ret {
    Ret::of(unsafe { word(this, 2) })
}
/// `ApplicationInfo.metaData`: the manifest's `<application>` meta-data (null where it has none, Android's).
pub unsafe fn app_info_meta_data(this: i64) -> Ret {
    Ret::of(unsafe { word(this, 3) })
}
pub fn app_info_uid(_this: i64) -> Ret {
    Ret::of(10000)
}
/// `PackageManager.hasSystemFeature(Ljava/lang/String;)Z`: the features ferros's devices have (a touchscreen, a camera); no for the rest.
pub unsafe fn has_system_feature(_this: i64, name: i64) -> Ret {
    if name == 0 {
        return Ret::of(0);
    }
    let n = unsafe { jstring::to_rust(name) };
    Ret::of(matches!(n.as_str(), "android.hardware.touchscreen" | "android.hardware.touchscreen.multitouch" | "android.hardware.camera" | "android.hardware.camera.any" | "android.hardware.screen.portrait") as i64)
}
/// `PackageManager.getInstallerPackageName(Ljava/lang/String;)…`: no installer of the platform's (ferros stows it itself), null.
pub fn no_installer(_this: i64, _name: i64) -> Ret {
    Ret::of(0)
}
/// `PackageManager.queryIntentActivities(Landroid/content/Intent;I)Ljava/util/List;` (and services'): no other app to answer (the empty list); `resolveActivity(…)…`: null.
pub fn no_matches(_this: i64, _intent: i64, _flags: i64) -> Ret {
    crate::collections::empty_list()
}
pub fn no_resolution(_this: i64, _intent: i64, _flags: i64) -> Ret {
    Ret::of(0)
}
/// `Context.checkSelfPermission(Ljava/lang/String;)I` and `checkPermission(Ljava/lang/String;II)I`: granted (0) for what the kist's grants give (the network, where the person granted it), denied (-1) for the rest.
pub unsafe fn check_self_permission(_this: i64, p: i64) -> Ret {
    if p == 0 {
        return Ret::of(-1);
    }
    let n = unsafe { jstring::to_rust(p) };
    Ret::of(if matches!(n.as_str(), "android.permission.INTERNET" | "android.permission.ACCESS_NETWORK_STATE") { 0 } else { -1 })
}
pub unsafe fn check_permission(this: i64, p: i64, _pid: i64, _uid: i64) -> Ret {
    unsafe { check_self_permission(this, p) }
}

/// `Context.getContentResolver()…`.
pub fn get_content_resolver(_this: i64) -> Ret {
    Ret::of(singleton("android.content.ContentResolver", 0))
}
/// `ContentResolver.query(…)…` (every form): null, no provider answering (ferros runs no other app's providers).
pub fn query5(_this: i64, _uri: i64, _p: i64, _s: i64, _a: i64, _o: i64) -> Ret {
    Ret::of(0)
}
/// `ContentResolver.registerContentObserver(Landroid/net/Uri;ZLandroid/database/ContentObserver;)V`, `unregisterContentObserver(…)V`, `notifyChange(…)V`: no provider changes anything, so nothing is told.
pub fn register_observer(_this: i64, _uri: i64, _desc: i64, _o: i64) -> i64 {
    0
}
pub fn unregister_observer(_this: i64, _o: i64) -> i64 {
    0
}

/// A PackageInfo's words that hold references of the heap (its version name, its application info), for the collector.
pub const PACKAGE_INFO_REFS: u8 = (1 << 2) | (1 << 3) | (1 << 4) | (1 << 5) | (1 << 6) | (1 << 7);

/// The UserManager (service "user"): ferros has one person on the device at a time, the one attested, and a kist runs in their unlocked vault, so the user is the system user, unlocked and running, restricted in nothing an app can ask, with no application restrictions (an empty Bundle) and serial number 0.
pub fn user_unlocked(_this: i64) -> Ret {
    Ret::of(1)
}
pub fn user_unlocked_of(_this: i64, _user: i64) -> Ret {
    Ret::of(1)
}
pub fn user_no_restriction(_this: i64, _name: i64) -> Ret {
    Ret::of(0)
}
pub fn user_restrictions(_this: i64, _package: i64) -> Ret {
    Ret::of(crate::intent::new_bundle())
}
pub fn user_serial(_this: i64, _user: i64) -> Ret {
    Ret::of(0)
}
/// `Process.myUserHandle()Landroid/os/UserHandle;`: the one user's handle (user 0), made once.
pub fn my_user_handle() -> Ret {
    Ret::of(singleton("android.os.UserHandle", 0))
}

/// `Context.getAttributionSource()…`: the app's own attribution (its uid and package, no tag: the default context has none), one object made once; `AttributionSource.getAttributionTag()…` null, `getPackageName()…`, `getUid()I`.
pub fn attribution_source(_this: i64) -> Ret {
    Ret::of(singleton("android.content.AttributionSource", 0))
}
pub fn attribution_tag(_this: i64) -> Ret {
    Ret::of(0)
}
pub fn attribution_package(_this: i64) -> Ret {
    Ret::of(object::package_name())
}

/// `ContentObserver.<init>(Landroid/os/Handler;)V`: its handler kept (word 0) for the changes it would be told of; `onChange(Z)V`: the platform's own does nothing (a subclass's `super` call lands here). No provider on ferros changes anything another process watches, so none is told yet (ContentResolver's `notifyChange` above).
pub unsafe fn content_observer_init(this: i64, handler: i64) -> i64 {
    unsafe { set_word(this, 0, handler) };
    0
}
pub fn content_observer_on_change(_this: i64, _self_change: i64) -> i64 {
    0
}

/// `BackupManager.<init>(Landroid/content/Context;)V`, `dataChanged()V`: ferros has no backup transport for an app's data (the kist's vault domain is the device's, its copies the vault's own mirror), so a change is noted to nobody: nothing is scheduled, as Android schedules nothing with backup off.
pub fn backup_manager_init(_this: i64, _context: i64) -> i64 {
    0
}
pub fn backup_data_changed(_this: i64) -> i64 {
    0
}

/// `AppWidgetManager.getInstance(Landroid/content/Context;)…` and its members: ferros's deck hosts no app widgets (a kist's surface is its own window), so a manager with none: no ids (`getAppWidgetIds` the empty int[]), no info (null), empty options, no providers installed (the empty list), a pin request refused (false), and updates to no widget dropped (Android drops one for an id it does not know).
pub fn widget_manager(_context: i64) -> Ret {
    Ret::of(singleton("android.appwidget.AppWidgetManager", 0))
}
pub fn widget_ids(_this: i64, _provider: i64) -> Ret {
    Ret::of(object::new_array(object::id_named("[I"), 0, 4))
}
pub fn widget_info(_this: i64, _id: i64) -> Ret {
    Ret::of(0)
}
pub fn widget_options(_this: i64, _id: i64) -> Ret {
    Ret::of(crate::intent::new_bundle())
}
pub fn widget_providers(_this: i64) -> Ret {
    crate::collections::empty_list()
}
pub fn widget_pin(_this: i64, _provider: i64, _extras: i64, _callback: i64) -> Ret {
    Ret::of(0)
}
pub fn widget_drop(_this: i64, _id: i64, _x: i64) -> i64 {
    0
}
/// `AppWidgetProvider.onReceive(…)V`: the platform's own, which dispatches widget broadcasts; none come on ferros, so nothing (a subclass's `super` call lands here).
pub fn widget_provider_on_receive(_this: i64, _context: i64, _intent: i64) -> i64 {
    0
}

/// `PackageManager$PackageInfoFlags.of(J)…`: the flags as a long object's value (every answer here is the same whatever flags are asked: the package has one shape).
pub fn package_info_flags_of(v: i64) -> Ret {
    crate::jlang::long_value_of(v)
}

/// `PackageManager.getComponentEnabledSetting(Landroid/content/ComponentName;)I`, `setComponentEnabledSetting(…II)V`: each component's state as the app set it (0 the manifest's default until then), kept in the kist's vault domain (`android/component_states`, the library's own document) so it outlives the process as Android's does.
pub unsafe fn get_component_setting(_this: i64, c: i64) -> Ret {
    if c == 0 {
        return Ret::throw(object::throw(crate::abi::NULL_POINTER));
    }
    let class = unsafe { jstring::to_rust(word(c, 1)) };
    let v = crate::prefs::own_load("component_states").into_iter().find(|(k, _)| *k == class).map_or(0, |(_, p)| match p {
        crate::prefs::Pref::Int(x) => i64::from(x),
        _ => 0,
    });
    Ret::of(v)
}
pub unsafe fn set_component_setting(_this: i64, c: i64, state: i64, _flags: i64) -> i64 {
    if c == 0 {
        return object::throw(crate::abi::NULL_POINTER);
    }
    let class = unsafe { jstring::to_rust(word(c, 1)) };
    let mut all = crate::prefs::own_load("component_states");
    all.retain(|(k, _)| *k != class);
    all.push((class, crate::prefs::Pref::Int(state as i32)));
    if crate::prefs::own_save("component_states", &all) { 0 } else { object::throw_named("java.lang.IllegalStateException", jstring::from_str("the vault did not keep the component's state")) }
}
