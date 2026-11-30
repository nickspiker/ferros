//! `android.database.sqlite` before ferros has SQLite (owner, 2026-11-29: SQLite comes as a ferros service, not now; docs/APK.md "SQLite"): an SQLiteOpenHelper is made as Android makes one (its constructor opens nothing), and every way to a database refuses with Android's SQLiteException, saying so on the console; with no database ever given, the members that act on one are never reached.

use crate::object::{self, set_word, word};
use crate::{Ret, jstring};

/// `SQLiteOpenHelper`'s area: word 0 its database's name (a string, kept by the library: helpers are few and live for the process), word 1 its version.
const NAME: usize = 0;
const VERSION: usize = 1;

fn refuse(what: &str) -> i64 {
    crate::say_line(&alloc::format!("android: {what}: no SQLite on ferros yet (SQLiteException)"));
    object::throw_named("android.database.sqlite.SQLiteException", jstring::from_str("no SQLite on ferros yet"))
}

/// `SQLiteOpenHelper.<init>(Landroid/content/Context;Ljava/lang/String;Landroid/database/sqlite/SQLiteDatabase$CursorFactory;I)V` (and with a DatabaseErrorHandler): the name and version kept, nothing opened (Android opens at the first `get…Database`); a version below 1 is Android's IllegalArgumentException.
/// WHY the test: the version is the app's; Android refuses one below 1.
pub unsafe fn helper_init(this: i64, _context: i64, name: i64, _factory: i64, version: i64) -> i64 {
    if version < 1 {
        return object::throw_named("java.lang.IllegalArgumentException", jstring::from_str("Version must be >= 1"));
    }
    if name != 0 {
        object::keep(name);
    }
    unsafe {
        set_word(this, NAME, name);
        set_word(this, VERSION, version);
    }
    0
}
pub unsafe fn helper_init_handler(this: i64, context: i64, name: i64, factory: i64, version: i64, _handler: i64) -> i64 {
    unsafe { helper_init(this, context, name, factory, version) }
}
/// `SQLiteOpenHelper.getDatabaseName()Ljava/lang/String;`.
pub unsafe fn helper_name(this: i64) -> Ret {
    Ret::of(unsafe { word(this, NAME) })
}
/// `SQLiteOpenHelper.getWritableDatabase()…`, `getReadableDatabase()…`: refused (no SQLite yet).
pub unsafe fn helper_get_database(this: i64) -> Ret {
    let n = unsafe { word(this, NAME) };
    let name = if n == 0 { alloc::string::String::from("an in-memory database") } else { unsafe { jstring::to_rust(n) } };
    Ret::throw(refuse(&alloc::format!("opening {name}")))
}
/// `SQLiteOpenHelper.close()V`, `setWriteAheadLoggingEnabled(Z)V`, `onConfigure(…)V` (the platform's own does nothing): nothing open, nothing to set.
pub fn helper_close(_this: i64) -> i64 {
    0
}
pub fn helper_set_word(_this: i64, _v: i64) -> i64 {
    0
}
/// `SQLiteDatabase.openDatabase(Ljava/lang/String;…)…`: refused (no SQLite yet).
pub unsafe fn open_database(path: i64, _factory: i64, _flags: i64, _handler: i64) -> Ret {
    let p = if path == 0 { alloc::string::String::new() } else { unsafe { jstring::to_rust(path) } };
    Ret::throw(refuse(&alloc::format!("opening {p}")))
}
/// `SQLiteDatabase.deleteDatabase(Ljava/io/File;)Z`: no database file was ever made, so none deleted: false, Android's answer for a file that is not there.
pub fn delete_database(_file: i64) -> Ret {
    Ret::of(0)
}
