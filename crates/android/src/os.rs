//! android.os on Keep's launch path: the main `Looper` and its `Handler`s over one queue the host pumps between touches (docs/APK.md "The message queue"), `Process`, `Build.VERSION`, and what has no counterpart on ferros answered as the API allows: no method trace kept (`Debug`), no binder (`Binder.flushPendingCommands` has nothing pending), tracing off (`Trace`).
//! The queue holds runnables and their deadlines (the timer's nanoseconds); each runnable is kept alive by the library while it waits.
//! A delayed runnable is a deadline the app asked for: the host's wait for touches ends by the earliest one (it reads the touches without waiting and parks until the deadline, so a touch that lands meanwhile is read then), and the pump after it runs what came due; with nothing delayed the host waits on the touch server's doorbell alone.

use crate::object::{self, set_word, word};
use crate::{Ret, abi, jlang};
use alloc::collections::VecDeque;
use alloc::vec::Vec;

/// One posted runnable: when it may run (the timer's nanoseconds), and the runnable.
struct Posted {
    at: i64,
    runnable: i64,
}

/// The main looper's queue, in the order the runnables run (a front post goes first; the rest by deadline, then by post).
static mut QUEUE: VecDeque<Posted> = VecDeque::new();

fn queue() -> &'static mut VecDeque<Posted> {
    unsafe { &mut *core::ptr::addr_of_mut!(QUEUE) }
}

/// `runnable` queued to run at `at` (an executor's task, a started thread: concurrent.rs).
pub fn post_at(at: i64, runnable: i64) {
    enqueue(at, runnable);
}
/// `runnable`'s first post taken off the queue, still kept by the library (the caller lets it go): whether it was there.
pub fn take(runnable: i64) -> bool {
    let q = queue();
    match q.iter().position(|p| p.runnable == runnable) {
        Some(k) => {
            q.remove(k);
            true
        }
        None => false,
    }
}
/// Every post `f` picks taken off the queue in order, each still kept by the library (the caller lets each go).
pub fn take_where(f: impl Fn(i64) -> bool) -> Vec<i64> {
    let q = queue();
    let mut out = Vec::new();
    let mut k = 0;
    while k < q.len() {
        if f(q[k].runnable) {
            out.push(q.remove(k).unwrap().runnable);
        } else {
            k += 1;
        }
    }
    out
}
/// Whether any post is one `f` picks.
pub fn any(f: impl Fn(i64) -> bool) -> bool {
    queue().iter().any(|p| f(p.runnable))
}

/// `runnable` queued to run at `at`, after every runnable whose deadline is at or before it.
fn enqueue(at: i64, runnable: i64) {
    object::keep(runnable);
    let q = queue();
    let k = q.iter().position(|p| p.at > at).unwrap_or(q.len());
    q.insert(k, Posted { at, runnable });
}

/// Every runnable whose deadline has come, run in order, each as concurrent.rs `run` runs one (its class's `run()`, an executor's task, a started thread); one that throws ends the pump with its exception (the host says it and the app ends, as an uncaught exception on any of Android's threads does).
pub fn pump() -> i64 {
    loop {
        let now = jlang::elapsed_realtime_nanos().value;
        let q = queue();
        let Some(k) = q.iter().position(|p| p.at <= now) else { return 0 };
        let p = q.remove(k).unwrap();
        let thrown = crate::concurrent::run(p.runnable);
        object::let_go(p.runnable);
        if thrown != 0 {
            return thrown;
        }
    }
}

/// The earliest deadline still waiting (the timer's nanoseconds), or None where nothing waits: the host's wait ends by it.
pub fn next_deadline() -> Option<i64> {
    queue().iter().map(|p| p.at).min()
}

/// The main looper, made at first use and kept.
static mut MAIN_LOOPER: i64 = 0;

/// `Looper.getMainLooper()Landroid/os/Looper;`, `Looper.myLooper()` (the one thread is the main thread).
pub fn looper_get_main() -> Ret {
    let l = unsafe { &mut *core::ptr::addr_of_mut!(MAIN_LOOPER) };
    if *l == 0 {
        *l = object::new(object::id_named("android.os.Looper"));
        object::keep(*l);
    }
    Ret::of(*l)
}
/// `Looper.getThread()Ljava/lang/Thread;`.
pub fn looper_get_thread(_this: i64) -> Ret {
    jlang::thread_current()
}
/// `Looper.isCurrentThread()Z`: the one thread is the looper's.
pub fn looper_is_current_thread(_this: i64) -> Ret {
    Ret::of(1)
}

/// `Handler`'s area: word 0 its looper, word 1 its callback.
const LOOPER: usize = 0;
const CALLBACK: usize = 1;

/// `Handler.<init>()V`, `<init>(Landroid/os/Looper;)V`, `<init>(Landroid/os/Looper;Landroid/os/Handler$Callback;)V`.
pub unsafe fn handler_init(this: i64) -> i64 {
    unsafe { handler_init_looper(this, looper_get_main().value) }
}
pub unsafe fn handler_init_looper(this: i64, looper: i64) -> i64 {
    unsafe {
        set_word(this, LOOPER, looper);
        set_word(this, CALLBACK, 0);
    }
    0
}
pub unsafe fn handler_init_callback(this: i64, looper: i64, callback: i64) -> i64 {
    unsafe {
        set_word(this, LOOPER, looper);
        set_word(this, CALLBACK, callback);
    }
    0
}
/// `Handler.createAsync(Landroid/os/Looper;)Landroid/os/Handler;`: a handler on the looper (async only orders against the display's sync barriers, which this queue has none of).
pub unsafe fn handler_create_async(looper: i64) -> Ret {
    let h = object::new(object::id(abi::HANDLER));
    unsafe { handler_init_looper(h, looper) };
    Ret::of(h)
}
/// `Handler.getLooper()Landroid/os/Looper;`.
pub unsafe fn handler_get_looper(this: i64) -> Ret {
    Ret::of(unsafe { word(this, LOOPER) })
}
/// `Handler.post(Ljava/lang/Runnable;)Z`: queued to run now.
pub fn handler_post(_this: i64, r: i64) -> Ret {
    if r == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    enqueue(jlang::elapsed_realtime_nanos().value, r);
    Ret::of(1)
}
/// `Handler.postDelayed(Ljava/lang/Runnable;J)Z`: queued to run once `ms` milliseconds have passed (at the first pump after, see the module's note).
pub fn handler_post_delayed(_this: i64, r: i64, ms: i64) -> Ret {
    if r == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    enqueue(jlang::elapsed_realtime_nanos().value + ms.max(0) * 1_000_000, r);
    Ret::of(1)
}
/// `Handler.postAtFrontOfQueue(Ljava/lang/Runnable;)Z`.
pub fn handler_post_at_front(_this: i64, r: i64) -> Ret {
    if r == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    object::keep(r);
    queue().push_front(Posted { at: i64::MIN, runnable: r });
    Ret::of(1)
}
/// `Handler.removeCallbacks(Ljava/lang/Runnable;)V`: every queued post of it taken out.
pub fn handler_remove_callbacks(_this: i64, r: i64) -> i64 {
    let q = queue();
    let mut k = 0;
    while k < q.len() {
        if q[k].runnable == r {
            object::let_go(r);
            q.remove(k);
        } else {
            k += 1;
        }
    }
    0
}

/// `Process.isIsolated()Z`: a kist is no isolated service process.
pub fn process_is_isolated() -> Ret {
    Ret::of(0)
}
/// The timer when the host launched the app (`Process.getStartElapsedRealtime()J`, `getStartUptimeMillis()J`).
static mut START_MS: i64 = 0;
pub fn set_start() {
    unsafe { START_MS = jlang::elapsed_realtime().value };
}
pub fn process_start_elapsed() -> Ret {
    Ret::of(unsafe { START_MS })
}
/// `Process.getThreadPriority(I)I`, `setThreadPriority(I)V`, `setThreadPriority(II)V`: one thread, its priority kept and answered (the scheduler does not read it).
static mut PRIORITY: i64 = 0;
pub fn process_get_thread_priority(_tid: i64) -> Ret {
    Ret::of(unsafe { PRIORITY })
}
pub fn process_set_thread_priority(p: i64) -> i64 {
    unsafe { PRIORITY = p };
    0
}
pub fn process_set_thread_priority_tid(_tid: i64, p: i64) -> i64 {
    process_set_thread_priority(p)
}

/// `Build.VERSION.SDK_INT:I`: 34, the API level of the platform shape the library implements (android-34, docs/APK.md "The platform's shape").
pub fn build_sdk_int() -> Ret {
    Ret::of(34)
}

/// `Debug.startMethodTracingSampling(Ljava/lang/String;II)V`, `stopMethodTracing()V`: ferros keeps no method trace, so nothing is written.
pub fn debug_start_sampling(_path: i64, _size: i64, _interval: i64) -> i64 {
    0
}
pub fn debug_stop() -> i64 {
    0
}
/// `Binder.flushPendingCommands()V`: there is no binder, so nothing is pending.
pub fn binder_flush() -> i64 {
    0
}
/// `Trace.isEnabled()Z` (tracing is off), `beginSection(Ljava/lang/String;)V`, `endSection()V`, `setCounter(Ljava/lang/String;J)V`: nothing traced.
pub fn trace_is_enabled() -> Ret {
    Ret::of(0)
}
pub fn trace_begin(_name: i64) -> i64 {
    0
}
pub fn trace_end() -> i64 {
    0
}
pub fn trace_set_counter(_name: i64, _v: i64) -> i64 {
    0
}

/// The application's activity lifecycle callbacks, in registration order (kept).
static mut LIFECYCLE: Vec<i64> = Vec::new();
/// `Application.registerActivityLifecycleCallbacks(Landroid/app/Application$ActivityLifecycleCallbacks;)V`, `unregister…`.
pub fn register_lifecycle(_this: i64, cb: i64) -> i64 {
    object::keep(cb);
    unsafe { (*core::ptr::addr_of_mut!(LIFECYCLE)).push(cb) };
    0
}
pub fn unregister_lifecycle(_this: i64, cb: i64) -> i64 {
    let l = unsafe { &mut *core::ptr::addr_of_mut!(LIFECYCLE) };
    if let Some(k) = l.iter().rposition(|&x| x == cb) {
        l.remove(k);
        object::let_go(cb);
    }
    0
}
/// Each registered callback's `cb` (abi.rs `ON_ACTIVITY_CREATED` and the rest) with the activity and up to one more word, in order: the first exception thrown.
pub fn lifecycle_each(cb: usize, activity: i64, extra: i64) -> i64 {
    let l = unsafe { (*core::ptr::addr_of!(LIFECYCLE)).clone() };
    for c in l {
        if let Some(r) = unsafe { object::call(cb, c, [activity, extra, 0, 0]) } {
            if r.thrown != 0 {
                return r.thrown;
            }
        }
    }
    0
}
/// `Application.getProcessName()Ljava/lang/String;`: the app's one process, named for its package as Android names an app's main process.
pub fn application_get_process_name() -> Ret {
    Ret::of(object::package_name())
}

/// `Process.myPid()I`, `myTid()I`: the kist's one process, whose main thread is the only thread Java code runs on, so both are the same id; ferros names a process by its handle, which Java cannot hold, so the id is a fixed one, 1 (no other process of the app exists to tell it from).
pub fn process_my_pid() -> Ret {
    Ret::of(1)
}
