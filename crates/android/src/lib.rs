//! ferros's own Android library, stage 1 (docs/APK.md "The library"): the members the scribble pad calls (toka/tests/apk/pad/SURFACE.md), written in Rust against the Android API (APK-LEGAL.md D0: ferros implements the interfaces itself, no Google code), and the host loop that launches an app's activity.
//!
//! Every member is a Rust function here, exported by build.rs as a C-ABI function whose symbol is its descriptor's (toka/src/dex/abi.rs `symbol`), which toka binds an app's calls to when it links the app.
//! The calls arrive as toka compiles them (dex/compile.rs `library_signature`): the receiver and each argument an i64 (ints held sign-extended, booleans 0 or 1, references as addresses) or an f64 (a float, promoted), and back the thrown word (0 for none) alone, or a value and the thrown word in x0 and x1 (`Ret`, `RetF`).
//! Objects are toka's (abi.rs): a class-id word, then for a library class 8 opaque words that this library lays out per class (`object`), then an app subclass's own fields.
//! The receivers are the app's references, which toka has already null-checked; an argument the library dereferences is checked here where Java would throw (a NullPointerException), and nowhere else: the masked image keeps every access inside the app's own arc, so a reference forged by unverified bytecode can harm only the app that forged it.

#![cfg_attr(not(test), no_std)]

extern crate alloc;

/// toka's side of the ABI, the one definition (toka/src/dex/abi.rs), included by path.
#[allow(dead_code)]
pub mod abi {
    use alloc::string::String;
    use alloc::vec::Vec;
    include!("../../../toka/src/dex/abi.rs");
}

pub mod app;
pub mod base64;
pub mod bitmap;
pub mod canvas;
pub mod collections;
pub mod deque;
pub mod concurrent;
pub mod drawable;
pub mod gc;
pub mod gms;
pub mod graphics;
pub mod inflate;
pub mod intent;
pub mod jbig;
pub mod jcharset;
pub mod jfile;
pub mod jabstract;
pub mod jlang;
pub mod jnio;
pub mod jnum;
pub mod jregex;
pub mod jstring;
pub mod jtime;
pub mod juri;
pub mod juuid;
pub mod junsafe;
pub mod jutil;
pub mod lang;
pub mod messages;
pub mod object;
pub mod os;
pub mod prefs;
pub mod providers;
pub mod receivers;
pub mod reflect;
pub mod res;
pub mod text;
pub mod resources;
pub mod services;
pub mod sparse;
pub mod sqlite;
pub mod util;
pub mod view;
pub mod widget;
pub mod xml;

#[cfg(target_os = "none")]
pub mod host;

/// A member's value and its thrown word (x0, x1): an int sign-extended to 64 bits, a boolean 0 or 1, a reference its address.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ret {
    pub value: i64,
    pub thrown: i64,
}

/// A float or double member's value and its thrown word: AAPCS64 returns this mixed 16-byte struct in x0 and x1, the f64's bits in x0, which is how toka reads it back (`from_library`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RetF {
    pub value: f64,
    pub thrown: i64,
}

impl Ret {
    pub const fn of(value: i64) -> Ret {
        Ret { value, thrown: 0 }
    }
    pub const fn throw(thrown: i64) -> Ret {
        Ret { value: 0, thrown }
    }
}

/// A line on the console (the host's grants), for what the library says itself (a stack, an exception's printStackTrace); nothing on the host, where there is no console.
pub fn say_line(text: &str) {
    #[cfg(target_os = "none")]
    host::say_text(text);
    #[cfg(not(target_os = "none"))]
    let _ = text;
}
