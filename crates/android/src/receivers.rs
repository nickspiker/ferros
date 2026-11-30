//! android.content's IntentFilter and the receivers an app registers (docs/APK.md "Broadcasts"): a filter keeps its actions, categories and data schemes; `registerReceiver` keeps the receiver with its filter (null for the sticky intent, there being none); `sendBroadcast` from the app delivers to its own registered receivers whose filters take the intent's action, each `onReceive(Context, Intent)` run from the message queue after the sender returns, as Android delivers.
//! No other process broadcasts to a kist on ferros: the system's broadcasts (the battery, the network, the time) do not come, said here.

use crate::object::{self, set_word, word};
use crate::{Ret, abi, jstring};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

/// A filter's lists (a Rust box its area names, freed with it).
#[derive(Default)]
pub struct Filter {
    actions: Vec<String>,
    categories: Vec<String>,
    schemes: Vec<String>,
}
const FILTER: usize = 0;
unsafe fn filter<'a>(f: i64) -> &'a mut Filter {
    let p = unsafe { word(f, FILTER) } as *mut Filter;
    if p.is_null() {
        let b = Box::into_raw(Box::new(Filter::default()));
        unsafe { set_word(f, FILTER, b as i64) };
        return unsafe { &mut *b };
    }
    unsafe { &mut *p }
}
/// A filter's lists freed (the collector, when it dies).
pub unsafe fn free_filter(f: i64) {
    let p = unsafe { word(f, FILTER) } as *mut Filter;
    if !p.is_null() {
        drop(unsafe { Box::from_raw(p) });
        unsafe { set_word(f, FILTER, 0) };
    }
}
unsafe fn text(s: i64) -> Option<String> {
    if s == 0 { None } else { Some(unsafe { jstring::to_rust(s) }) }
}
/// `IntentFilter.<init>()V`, `<init>(Ljava/lang/String;)V`, `addAction(…)V`, `addCategory(…)V`, `addDataScheme(…)V`, `addDataAuthority(…)V` and `addDataPath(…I)V` (kept by nothing: data matching is by scheme here), `countActions()I`, `getAction(I)…`, `hasAction(…)Z`.
pub unsafe fn init(this: i64) -> i64 {
    unsafe { set_word(this, FILTER, 0) };
    unsafe { filter(this) };
    0
}
pub unsafe fn init_action(this: i64, a: i64) -> i64 {
    unsafe { init(this) };
    unsafe { add_action(this, a) }
}
pub unsafe fn add_action(this: i64, a: i64) -> i64 {
    if let Some(t) = unsafe { text(a) } {
        let f = unsafe { filter(this) };
        if !f.actions.contains(&t) {
            f.actions.push(t);
        }
    }
    0
}
pub unsafe fn add_category(this: i64, c: i64) -> i64 {
    if let Some(t) = unsafe { text(c) } {
        unsafe { filter(this) }.categories.push(t);
    }
    0
}
pub unsafe fn add_data_scheme(this: i64, s: i64) -> i64 {
    if let Some(t) = unsafe { text(s) } {
        unsafe { filter(this) }.schemes.push(t);
    }
    0
}
pub fn add_data_two(_this: i64, _a: i64, _b: i64) -> i64 {
    0
}
pub unsafe fn count_actions(this: i64) -> Ret {
    Ret::of(unsafe { filter(this) }.actions.len() as i64)
}
/// WHY the test: the index is the app's; Android's list throws for one outside it.
pub unsafe fn get_action(this: i64, k: i64) -> Ret {
    match unsafe { filter(this) }.actions.get(k as usize) {
        Some(a) if k >= 0 => Ret::of(jstring::from_str(a)),
        _ => Ret::throw(object::throw(abi::INDEX_OUT_OF_BOUNDS)),
    }
}
pub unsafe fn has_action(this: i64, a: i64) -> Ret {
    let t = unsafe { text(a) };
    Ret::of(t.is_some_and(|t| unsafe { filter(this) }.actions.contains(&t)) as i64)
}
/// `IntentFilter.match(…)I`: Android's MATCH_CATEGORY_EMPTY with the data part (0x108000) where the action is one of the filter's (and the scheme, where the filter names schemes), else NO_MATCH_ACTION (-3) or NO_MATCH_DATA (-2).
pub unsafe fn match_intent(this: i64, action: i64, _type: i64, scheme: i64, _data: i64, _categories: i64, _tag: i64) -> Ret {
    let f = unsafe { filter(this) };
    let a = unsafe { text(action) };
    if !a.is_some_and(|a| f.actions.contains(&a)) {
        return Ret::of(-3);
    }
    if !f.schemes.is_empty() && !unsafe { text(scheme) }.is_some_and(|s| f.schemes.contains(&s)) {
        return Ret::of(-2);
    }
    Ret::of(0x10_8000)
}

/// The registered receivers: (receiver, its filter), each kept.
static mut RECEIVERS: Vec<(i64, i64)> = Vec::new();
fn receivers() -> &'static mut Vec<(i64, i64)> {
    unsafe { &mut *core::ptr::addr_of_mut!(RECEIVERS) }
}
/// `Context.registerReceiver(Landroid/content/BroadcastReceiver;Landroid/content/IntentFilter;…)…` (each form): kept; null, there being no sticky intent (a null receiver asks only for the sticky one).
pub fn register(_this: i64, r: i64, f: i64) -> Ret {
    if r != 0 && f != 0 {
        object::keep(r);
        object::keep(f);
        receivers().push((r, f));
    }
    Ret::of(0)
}
pub fn register_flags(this: i64, r: i64, f: i64, _flags: i64) -> Ret {
    register(this, r, f)
}
pub fn register_permission(this: i64, r: i64, f: i64, _permission: i64, _handler: i64) -> Ret {
    register(this, r, f)
}
pub fn register_permission_flags(this: i64, r: i64, f: i64, _permission: i64, _handler: i64, _flags: i64) -> Ret {
    register(this, r, f)
}
/// `Context.unregisterReceiver(Landroid/content/BroadcastReceiver;)V`: Android's IllegalArgumentException for one not registered.
pub fn unregister(_this: i64, r: i64) -> i64 {
    let list = receivers();
    let before = list.len();
    list.retain(|&(x, f)| {
        if x == r {
            object::let_go(x);
            object::let_go(f);
            false
        } else {
            true
        }
    });
    if list.len() == before {
        return object::throw_named("java.lang.IllegalArgumentException", jstring::from_str("Receiver not registered"));
    }
    0
}
/// `Context.sendBroadcast(Landroid/content/Intent;…)V` (each form): each registered receiver whose filter takes the intent's action, its `onReceive` queued now (the app's own receivers: no other process receives an app's broadcast on ferros).
pub unsafe fn send(this: i64, intent: i64) -> i64 {
    if intent == 0 {
        return object::throw(abi::NULL_POINTER);
    }
    let action = unsafe { text(crate::intent::get_action(intent).value) };
    let Some(action) = action else { return 0 };
    for &(r, f) in receivers().clone().iter() {
        if unsafe { filter(f) }.actions.contains(&action) {
            let d = object::new(object::id(abi::DELIVERY));
            unsafe {
                set_word(d, 0, r);
                set_word(d, 1, this);
                set_word(d, 2, intent);
            }
            crate::os::post_at(crate::jlang::elapsed_realtime_nanos().value, d);
        }
    }
    0
}
pub unsafe fn send_permission(this: i64, intent: i64, _permission: i64) -> i64 {
    unsafe { send(this, intent) }
}
pub unsafe fn send_permission_options(this: i64, intent: i64, _permission: i64, _options: i64) -> i64 {
    unsafe { send(this, intent) }
}
/// A delivery's area: word 0 the receiver, 1 the context, 2 the intent (the queue runs it: concurrent.rs `run`).
pub const DELIVERY_REFS: u8 = 0b111;
pub fn is_delivery(o: i64) -> bool {
    let id = object::id(abi::DELIVERY);
    id != 0 && unsafe { object::class_of(o) } == id
}
/// A queued delivery run: the receiver's `onReceive(Context, Intent)`.
pub unsafe fn deliver(d: i64) -> i64 {
    let (r, c, i) = unsafe { (word(d, 0), word(d, 1), word(d, 2)) };
    match unsafe { object::call(abi::ON_RECEIVE, r, [c, i, 0, 0]) } {
        Some(x) => x.thrown,
        None => 0,
    }
}
