//! Google's services as Android answers them on a device with none (owner, 2026-11-29: "don't build anything on that front yet, stub out all calls to the google api for auth"; docs/APK.md "Accounts and Google's services"): no Google Play services package (the PackageManager's NameNotFoundException), no service to bind (`bindService` false), no account (an empty list, no listener ever told of one), no other app's provider (`acquireUnstableContentProviderClient` null, `call` the unknown authority's IllegalArgumentException).
//! Each stub names itself on the console the first time it is called, so the launch says which of Google's paths it took.

use crate::object;
use crate::{Ret, jstring};
use alloc::string::String;
use alloc::vec::Vec;

/// The stubs said so far.
static mut SAID: Vec<&'static str> = Vec::new();
/// `what` said on the console, once per process.
fn say_once(what: &'static str) {
    let said = unsafe { &mut *core::ptr::addr_of_mut!(SAID) };
    if !said.contains(&what) {
        said.push(what);
        crate::say_line(&alloc::format!("android: {what} (no Google services on ferros)"));
    }
}

/// `Context.bindService(Landroid/content/Intent;Landroid/content/ServiceConnection;I)Z` and its forms: no service answers (Google Play services and every other app's are absent), false as Android answers for an intent no service matches.
pub fn bind_service(_this: i64, _intent: i64, _conn: i64, _flags: i64) -> Ret {
    say_once("bindService answers false");
    Ret::of(0)
}
pub fn bind_service_executor(_this: i64, _intent: i64, _flags: i64, _executor: i64, _conn: i64) -> Ret {
    bind_service(0, 0, 0, 0)
}
pub fn bind_service_as_user(_this: i64, _intent: i64, _conn: i64, _flags: i64, _user: i64) -> Ret {
    bind_service(0, 0, 0, 0)
}
/// `Context.unbindService(Landroid/content/ServiceConnection;)V`: no connection was ever bound, so Android's IllegalArgumentException ("Service not registered").
pub fn unbind_service(_this: i64, _conn: i64) -> i64 {
    say_once("unbindService of a connection never bound");
    object::throw_named("java.lang.IllegalArgumentException", jstring::from_str("Service not registered"))
}

/// The accounts listeners registered (kept): with no account ever added, none is told of a change after the first call.
static mut LISTENERS: Vec<i64> = Vec::new();
/// `AccountManager.addOnAccountsUpdatedListener(Landroid/accounts/OnAccountsUpdateListener;Landroid/os/Handler;Z)V` (and the form with account types): kept; told at once of the accounts there are (none) where asked, as Android's.
pub unsafe fn add_accounts_listener(_this: i64, l: i64, _handler: i64, now: i64) -> i64 {
    say_once("AccountManager listener: no accounts");
    if l == 0 {
        return object::throw(crate::abi::ILLEGAL_ARGUMENT);
    }
    object::keep(l);
    unsafe { (*core::ptr::addr_of_mut!(LISTENERS)).push(l) };
    if now != 0 {
        let none = crate::services::no_accounts(0).value;
        if let Some(r) = unsafe { object::call(crate::abi::ON_ACCOUNTS_UPDATED, l, [none, 0, 0, 0]) } {
            return r.thrown;
        }
    }
    0
}
pub unsafe fn add_accounts_listener_types(this: i64, l: i64, handler: i64, now: i64, _types: i64) -> i64 {
    unsafe { add_accounts_listener(this, l, handler, now) }
}
/// `AccountManager.removeOnAccountsUpdatedListener(…)V`: an IllegalArgumentException for one never added, as Android's.
pub fn remove_accounts_listener(_this: i64, l: i64) -> i64 {
    let list = unsafe { &mut *core::ptr::addr_of_mut!(LISTENERS) };
    match list.iter().position(|&x| x == l) {
        Some(k) => {
            list.remove(k);
            object::let_go(l);
            0
        }
        None => object::throw_named("java.lang.IllegalArgumentException", jstring::from_str("this listener was not previously added")),
    }
}
/// `AccountManager.invalidateAuthToken(Ljava/lang/String;Ljava/lang/String;)V`: no token was ever given, nothing to forget.
pub fn invalidate_auth_token(_this: i64, _type: i64, _token: i64) -> i64 {
    say_once("invalidateAuthToken: no tokens");
    0
}
/// `AccountManager.getPreviousName(Landroid/accounts/Account;)Ljava/lang/String;`: no account was ever renamed, null.
pub fn get_previous_name(_this: i64, _account: i64) -> Ret {
    Ret::of(0)
}

/// `ContentResolver.acquireUnstableContentProviderClient(…)…` (both forms), `acquireContentProviderClient(…)…`: no provider of another app, null (Android's for an unknown authority).
pub fn acquire_client(_this: i64, what: i64) -> Ret {
    let a: String = if what == 0 { String::new() } else { unsafe { authority_of(what) } };
    crate::say_line(&alloc::format!("android: no provider for {a} on ferros (null)"));
    Ret::of(0)
}
/// `ContentResolver.call(Landroid/net/Uri;Ljava/lang/String;Ljava/lang/String;Landroid/os/Bundle;)Landroid/os/Bundle;`: Android's IllegalArgumentException for an authority no provider serves.
pub unsafe fn resolver_call(_this: i64, uri: i64, _method: i64, _arg: i64, _extras: i64) -> Ret {
    let a = if uri == 0 { String::new() } else { unsafe { authority_of(uri) } };
    crate::say_line(&alloc::format!("android: ContentResolver.call: no provider for {a} on ferros"));
    Ret::throw(object::throw_named("java.lang.IllegalArgumentException", jstring::from_str(&alloc::format!("Unknown authority {a}"))))
}
/// A Uri's or a String's text, for the console (the library's Uri keeps its text in word 0; a string is itself).
unsafe fn authority_of(x: i64) -> String {
    if unsafe { object::class_of(x) } == crate::abi::STRING {
        return unsafe { jstring::to_rust(x) };
    }
    let w = unsafe { object::word(x, 0) };
    if w != 0 && unsafe { object::class_of(w) } == crate::abi::STRING { unsafe { jstring::to_rust(w) } } else { String::from("a Uri") }
}
