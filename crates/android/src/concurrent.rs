//! java.util.concurrent's executors and futures and java.lang.Thread on the one thread a kist's Java runs on (docs/APK.md "Executors and threads"): every executor, pool size whatever it was made with, queues its work on the main looper's queue (os.rs), which the host pumps between touches, so a task runs after the code that submitted it returns, in submission order, a delayed one at its deadline, as a pool's would from the submitter's view; a started Thread is one more entry on that queue.
//! A blocking wait cannot wait for another thread here, since there is none: `Future.get` on a task still queued takes it off the queue and runs it at once (a delayed one before its deadline: the caller sees its result sooner, never a different one), `Thread.join` likewise; a wait on a task that is running is a wait on itself (it called its own `get`), a deadlock on Java too, refused with an IllegalStateException that says so.
//! What this cannot do is run two things at once: a task that loops waiting for another task holds the one thread, and the app stops there (the console names the place when the host is asked); such code is what a port would rewrite, and it is measured on the device first.

use crate::object::{self, set_word, word};
use crate::{Ret, abi, jlang, jstring, os};

// ---- a task: a FutureTask's area, and the library's own Task's ----

/// The work: a Callable, or a Runnable (`T_FORM` says which).
const T_WORK: usize = 0;
/// The result, or for a Runnable the value given to return.
const T_RESULT: usize = 1;
const T_STATE: usize = 2;
const T_THROWN: usize = 3;
/// The period in nanoseconds: 0 for a task that runs once, above 0 at a fixed rate, below 0 with a fixed delay.
const T_PERIOD: usize = 4;
/// The deadline (the timer's nanoseconds).
const T_AT: usize = 5;
const T_FORM: usize = 6;
/// The executor it was submitted to (0 for a FutureTask the app made), whose hooks run around it.
const T_EXECUTOR: usize = 7;
/// The words of a task's area that hold references, for the collector: the work, the result, the thrown, the executor.
pub const TASK_REFS: u8 = (1 << T_WORK) | (1 << T_RESULT) | (1 << T_THROWN) | (1 << T_EXECUTOR);

/// A task's states: waiting to run, running, done with a value, done with an exception, cancelled.
const NEW: i64 = 0;
const RUNNING: i64 = 1;
const DONE: i64 = 2;
const THROWN: i64 = 3;
const CANCELLED: i64 = 4;

/// A task's forms: a Callable, a Runnable with the value to return, a Runnable given to `execute` (whose exception is uncaught, as a pool thread's is).
const CALLABLE: i64 = 0;
const RUNNABLE: i64 = 1;
const EXECUTE: i64 = 2;

// ---- an executor's area: ThreadPoolExecutor's, ScheduledThreadPoolExecutor's, AbstractExecutorService's, the library's own Executor's ----

const E_SHUTDOWN: usize = 0;
const E_FACTORY: usize = 1;
const E_HANDLER: usize = 2;
/// The words of an executor's area that hold references, for the collector: its thread factory and its rejection handler, kept as the app gave them.
pub const EXECUTOR_REFS: u8 = (1 << E_FACTORY) | (1 << E_HANDLER);

// ---- a Thread's area ----

const H_TARGET: usize = 0;
const H_NAME: usize = 1;
const H_STATE: usize = 2;
const H_DAEMON: usize = 3;
const H_HANDLER: usize = 4;
const H_PRIORITY: usize = 5;
/// Its id; 0 is the main thread's object (made by `Thread.currentThread`), whose id Java gives as 1.
const H_ID: usize = 6;
/// The words of a Thread's area that hold references, for the collector: its target, its name, its uncaught exception handler.
pub const THREAD_REFS: u8 = (1 << H_TARGET) | (1 << H_NAME) | (1 << H_HANDLER);

/// A thread's states: made, started (queued), running, ended.
const H_NEW: i64 = 0;
const H_STARTED: i64 = 1;
const H_RUNNING: i64 = 2;
const H_ENDED: i64 = 3;

/// The class ids the library tells its objects by: its own Task, Executor and ThreadMaker, the platform's FutureTask and Thread (0 where the image has none).
#[cfg(not(test))]
fn own(which: usize) -> u32 {
    object::own_id(which)
}
#[cfg(not(test))]
fn library(which: usize) -> u32 {
    object::id(which)
}
/// In the host tests there is no image: each class is a fixed id of its own, above the ids the tests make objects of.
#[cfg(test)]
fn own(which: usize) -> u32 {
    (1 << 10) + which as u32
}
#[cfg(test)]
fn library(which: usize) -> u32 {
    (1 << 11) + which as u32
}
/// Whether `class` is `want` or below it (in the host tests, `want` itself).
fn is_a(class: u32, want: u32) -> bool {
    if want == 0 {
        return false;
    }
    #[cfg(test)]
    {
        class == want
    }
    #[cfg(not(test))]
    {
        object::extends(class, want)
    }
}
fn is_task(obj: i64) -> bool {
    let c = unsafe { object::class_of(obj) };
    c == own(abi::OWN_TASK) || is_a(c, library(abi::FUTURE_TASK))
}
fn is_thread(obj: i64) -> bool {
    is_a(unsafe { object::class_of(obj) }, library(abi::THREAD))
}

fn npe() -> Ret {
    Ret::throw(object::throw(abi::NULL_POINTER))
}
fn now() -> i64 {
    jlang::elapsed_realtime_nanos().value
}
/// `d` in `unit` as nanoseconds (TimeUnit's own conversion, Java's saturation at the long's ends included).
unsafe fn nanos(d: i64, unit: i64) -> i64 {
    if unit == 0 { d } else { unsafe { crate::util::time_unit_to_nanos(unit, d) }.value }
}

// ---- running a runnable, the queue's way ----

/// A runnable run as the queue runs one (os.rs `pump`): a Thread as a started thread's body, a task as its executor runs it (the app's `run` override first), anything else its class's `run()`: the thrown word that left it uncaught.
pub fn run(r: i64) -> i64 {
    if r == 0 {
        return npe().thrown;
    }
    if is_thread(r) {
        return unsafe { thread_body(r) };
    }
    if is_async_task(r) {
        return unsafe { async_run(r) };
    }
    if crate::receivers::is_delivery(r) {
        return unsafe { crate::receivers::deliver(r) };
    }
    if crate::messages::is_message(r) {
        return unsafe { crate::messages::dispatch(r) };
    }
    if let Some(x) = unsafe { object::call(abi::RUN, r, [0; 4]) } {
        return x.thrown;
    }
    if is_task(r) {
        return unsafe { task_run_inner(r) };
    }
    0
}

/// A Callable's `call()`: the library's own Task (an `Executors.callable` adapter) runs its runnable; anything else its class's `call()`.
unsafe fn call(c: i64) -> Ret {
    if c == 0 {
        return npe();
    }
    if is_task(c) {
        return unsafe { task_call(c) };
    }
    match unsafe { object::call(abi::CALL, c, [0; 4]) } {
        Some(x) => x,
        None => Ret::throw(object::throw_named("java.lang.IllegalStateException", jstring::from_str("a Callable without call()"))),
    }
}

// ---- tasks ----

/// A new task of the library's own class: its work, form, result, executor, period and deadline.
fn new_task(work: i64, form: i64, result: i64, executor: i64, period: i64, at: i64) -> i64 {
    let t = object::new(own(abi::OWN_TASK));
    unsafe { task_set(t, work, form, result, executor, period, at) };
    t
}
unsafe fn task_set(t: i64, work: i64, form: i64, result: i64, executor: i64, period: i64, at: i64) {
    unsafe {
        set_word(t, T_WORK, work);
        set_word(t, T_FORM, form);
        set_word(t, T_RESULT, result);
        set_word(t, T_EXECUTOR, executor);
        set_word(t, T_PERIOD, period);
        set_word(t, T_AT, at);
        set_word(t, T_STATE, NEW);
        set_word(t, T_THROWN, 0);
    }
}

/// A task's run: once, from waiting (a cancelled or finished one does nothing); its executor's `beforeExecute` and `afterExecute` around it (the app's overrides; the library's do nothing); its value or exception kept, or for `execute`'s form the exception handed back uncaught; a periodic one queued again for its next time unless it threw, was cancelled or its executor shut down; `done()` once it is finished (the app's override).
unsafe fn task_run_inner(t: i64) -> i64 {
    if unsafe { word(t, T_STATE) } != NEW {
        return 0;
    }
    unsafe { set_word(t, T_STATE, RUNNING) };
    let (work, form, executor) = unsafe { (word(t, T_WORK), word(t, T_FORM), word(t, T_EXECUTOR)) };
    // Java's afterExecute is given the runnable `execute` was given, or the future `submit` made.
    let hooked = if form == EXECUTE { work } else { t };
    if executor != 0 {
        if let Some(x) = unsafe { object::call(abi::BEFORE_EXECUTE, executor, [jlang::thread_current().value, hooked, 0, 0]) } {
            if x.thrown != 0 {
                unsafe { set_word(t, T_STATE, NEW) };
                return x.thrown;
            }
        }
    }
    let r = match form {
        CALLABLE => unsafe { call(work) },
        _ => Ret { value: unsafe { word(t, T_RESULT) }, thrown: run(work) },
    };
    // A periodic task's state can be cancelled by its own run.
    let cancelled = unsafe { word(t, T_STATE) } == CANCELLED;
    if !cancelled {
        unsafe {
            if r.thrown != 0 {
                set_word(t, T_STATE, THROWN);
                set_word(t, T_THROWN, r.thrown);
            } else {
                set_word(t, T_STATE, DONE);
                set_word(t, T_RESULT, r.value);
            }
        }
    }
    if executor != 0 {
        let thrown_for_hook = if form == EXECUTE { r.thrown } else { 0 };
        if let Some(x) = unsafe { object::call(abi::AFTER_EXECUTE, executor, [hooked, thrown_for_hook, 0, 0]) } {
            if x.thrown != 0 {
                return x.thrown;
            }
        }
    }
    let period = unsafe { word(t, T_PERIOD) };
    if period != 0 && r.thrown == 0 && !cancelled && (executor == 0 || unsafe { word(executor, E_SHUTDOWN) } == 0) {
        // A fixed rate counts from the last deadline, a fixed delay from the end of this run.
        let next = if period > 0 { (unsafe { word(t, T_AT) }) + period } else { now() - period };
        unsafe {
            set_word(t, T_AT, next);
            set_word(t, T_STATE, NEW);
        }
        os::post_at(next, t);
        return 0;
    }
    unsafe { task_finished(t) };
    if form == EXECUTE { r.thrown } else { 0 }
}

/// `done()` on a finished task, the app's override (a FutureTask subclass's, Guava's listenable futures'); the library's does nothing.
unsafe fn task_finished(t: i64) {
    let _ = unsafe { object::call(abi::DONE, t, [0; 4]) };
}

/// A task waited for: run now where it is still queued (taken off the queue first), so its outcome is there to read.
unsafe fn task_wait(t: i64) -> Ret {
    let state = unsafe { word(t, T_STATE) };
    if state == NEW {
        let queued = os::take(t);
        let thrown = run(t);
        if queued {
            object::let_go(t);
        }
        if thrown != 0 && unsafe { word(t, T_FORM) } == EXECUTE {
            return Ret::throw(thrown);
        }
    } else if state == RUNNING {
        return Ret::throw(object::throw_named("java.lang.IllegalStateException", jstring::from_str("a task waits for itself (the one thread runs it)")));
    }
    Ret::of(0)
}

/// `Future.get()Ljava/lang/Object;` (the library's own Task's, FutureTask's): its value, its exception wrapped in an ExecutionException, a CancellationException for a cancelled one.
pub unsafe fn task_get(this: i64) -> Ret {
    let w = unsafe { task_wait(this) };
    if w.thrown != 0 {
        return w;
    }
    match unsafe { word(this, T_STATE) } {
        DONE => Ret::of(unsafe { word(this, T_RESULT) }),
        THROWN => {
            let e = object::throw_named("java.util.concurrent.ExecutionException", 0);
            unsafe { set_word(e, jlang::CAUSE, word(this, T_THROWN)) };
            Ret::throw(e)
        }
        CANCELLED => Ret::throw(object::throw_named("java.util.concurrent.CancellationException", 0)),
        // A periodic task that ran and is queued again has no value to give: Java's get blocks until it is cancelled; here it says so.
        _ => Ret::throw(object::throw_named("java.lang.IllegalStateException", jstring::from_str("get on a periodic task, which never finishes"))),
    }
}
/// `Future.get(JLjava/util/concurrent/TimeUnit;)Ljava/lang/Object;`: as `get()`, the task run now, so the time is never needed.
pub unsafe fn task_get_timed(this: i64, _d: i64, _unit: i64) -> Ret {
    unsafe { task_get(this) }
}
/// `Future.isDone()Z`: finished in any way.
pub unsafe fn task_is_done(this: i64) -> Ret {
    Ret::of((unsafe { word(this, T_STATE) } >= DONE) as i64)
}
/// `Future.isCancelled()Z`.
pub unsafe fn task_is_cancelled(this: i64) -> Ret {
    Ret::of((unsafe { word(this, T_STATE) } == CANCELLED) as i64)
}
/// `Future.cancel(Z)Z`: a task not yet finished is cancelled and taken off the queue (one running is cancelled when its run returns; nothing interrupts the one thread), `done()` run; false for one already finished.
pub unsafe fn task_cancel(this: i64, _interrupt: i64) -> Ret {
    let state = unsafe { word(this, T_STATE) };
    if state >= DONE {
        return Ret::of(0);
    }
    unsafe { set_word(this, T_STATE, CANCELLED) };
    if state == NEW {
        if os::take(this) {
            object::let_go(this);
        }
        unsafe { task_finished(this) };
    }
    Ret::of(1)
}
/// `Runnable.run()V` on a task (`FutureTask.run()V`, the library's own Task's).
pub unsafe fn task_run(this: i64) -> i64 {
    let queued = os::take(this);
    let thrown = unsafe { task_run_inner(this) };
    if queued {
        object::let_go(this);
    }
    thrown
}
/// `Callable.call()Ljava/lang/Object;` on the library's own Task (an `Executors.callable` adapter): its runnable run and its value given.
pub unsafe fn task_call(this: i64) -> Ret {
    let (work, result) = unsafe { (word(this, T_WORK), word(this, T_RESULT)) };
    let thrown = run(work);
    if thrown != 0 { Ret::throw(thrown) } else { Ret::of(result) }
}
/// `Delayed.getDelay(Ljava/util/concurrent/TimeUnit;)J`: the time left to its deadline, in `unit`.
pub unsafe fn task_get_delay(this: i64, unit: i64) -> Ret {
    let left = unsafe { word(this, T_AT) } - now();
    if unit == 0 {
        return npe();
    }
    // The nanoseconds in the unit asked for: TimeUnit's convert from nanoseconds.
    unsafe { crate::util::time_unit_convert(unit, left, crate::util::time_unit_nanoseconds().value) }
}
/// `Comparable.compareTo(Ljava/lang/Object;)I` between two delayed tasks: by deadline.
pub unsafe fn task_compare_to(this: i64, other: i64) -> Ret {
    if other == 0 {
        return npe();
    }
    let (a, b) = unsafe { (word(this, T_AT), word(other, T_AT)) };
    Ret::of(a.cmp(&b) as i64)
}
/// `RunnableScheduledFuture.isPeriodic()Z`.
pub unsafe fn task_is_periodic(this: i64) -> Ret {
    Ret::of((unsafe { word(this, T_PERIOD) } != 0) as i64)
}

/// `FutureTask.<init>(Ljava/util/concurrent/Callable;)V`, `<init>(Ljava/lang/Runnable;Ljava/lang/Object;)V`.
pub unsafe fn future_task_init(this: i64, c: i64) -> i64 {
    if c == 0 {
        return npe().thrown;
    }
    unsafe { task_set(this, c, CALLABLE, 0, 0, 0, now()) };
    0
}
pub unsafe fn future_task_init_runnable(this: i64, r: i64, result: i64) -> i64 {
    if r == 0 {
        return npe().thrown;
    }
    unsafe { task_set(this, r, RUNNABLE, result, 0, 0, now()) };
    0
}
/// `FutureTask.set(Ljava/lang/Object;)V`, `setException(Ljava/lang/Throwable;)V` (a subclass's own outcome): kept where the task has none yet, then `done()`.
pub unsafe fn future_task_set(this: i64, v: i64) -> i64 {
    if unsafe { word(this, T_STATE) } < DONE {
        unsafe {
            set_word(this, T_RESULT, v);
            set_word(this, T_STATE, DONE);
            task_finished(this);
        }
    }
    0
}
pub unsafe fn future_task_set_exception(this: i64, t: i64) -> i64 {
    if unsafe { word(this, T_STATE) } < DONE {
        unsafe {
            set_word(this, T_THROWN, t);
            set_word(this, T_STATE, THROWN);
            task_finished(this);
        }
    }
    0
}
/// `FutureTask.done()V`: the library's does nothing (a subclass's override is what runs).
pub fn future_task_done(_this: i64) -> i64 {
    0
}
/// `FutureTask.runAndReset()Z`: the work run without keeping a value, the task left ready to run again; false where it threw or was cancelled.
pub unsafe fn future_task_run_and_reset(this: i64) -> Ret {
    if unsafe { word(this, T_STATE) } != NEW {
        return Ret::of(0);
    }
    unsafe { set_word(this, T_STATE, RUNNING) };
    let (work, form) = unsafe { (word(this, T_WORK), word(this, T_FORM)) };
    let thrown = if form == CALLABLE { unsafe { call(work) }.thrown } else { run(work) };
    if unsafe { word(this, T_STATE) } == CANCELLED {
        return Ret::of(0);
    }
    if thrown != 0 {
        unsafe {
            set_word(this, T_THROWN, thrown);
            set_word(this, T_STATE, THROWN);
        }
        return Ret::of(0);
    }
    unsafe { set_word(this, T_STATE, NEW) };
    Ret::of(1)
}

// ---- executors ----

/// A new executor of the library's own class (each `Executors` factory's).
fn new_executor(factory: i64) -> i64 {
    let e = object::new(own(abi::OWN_EXECUTOR));
    unsafe { set_word(e, E_FACTORY, factory) };
    e
}
/// `Executors.newCachedThreadPool()…`, `newFixedThreadPool(I)…`, `newSingleThreadExecutor()…`, `newScheduledThreadPool(I)…`, `newSingleThreadScheduledExecutor()…`, `newWorkStealingPool()…`, with a ThreadFactory or not: one executor on the one thread, its size the app's request with nothing to bound (the queue grows as it is used).
pub fn executors_new() -> Ret {
    Ret::of(new_executor(0))
}
pub fn executors_new_sized(_n: i64) -> Ret {
    Ret::of(new_executor(0))
}
pub fn executors_new_factory(factory: i64) -> Ret {
    Ret::of(new_executor(factory))
}
pub fn executors_new_sized_factory(_n: i64, factory: i64) -> Ret {
    Ret::of(new_executor(factory))
}
/// `Executors.unconfigurableExecutorService(…)…`, `unconfigurableScheduledExecutorService(…)…`: the executor itself (nothing is configurable on one thread).
pub fn executors_unconfigurable(e: i64) -> Ret {
    if e == 0 { npe() } else { Ret::of(e) }
}
/// `Executors.callable(Ljava/lang/Runnable;)…`, `callable(Ljava/lang/Runnable;Ljava/lang/Object;)…`: a Callable that runs the runnable and gives the value.
pub fn executors_callable(r: i64) -> Ret {
    executors_callable_value(r, 0)
}
pub fn executors_callable_value(r: i64, v: i64) -> Ret {
    if r == 0 {
        return npe();
    }
    Ret::of(new_task(r, RUNNABLE, v, 0, 0, now()))
}
/// `Executors.defaultThreadFactory()…`: the library's own ThreadMaker.
pub fn executors_default_thread_factory() -> Ret {
    Ret::of(object::new(own(abi::OWN_THREAD_MAKER)))
}
/// `ThreadFactory.newThread(Ljava/lang/Runnable;)Ljava/lang/Thread;` on the library's own: a new Thread of the runnable.
pub unsafe fn thread_maker_new_thread(_this: i64, r: i64) -> Ret {
    let t = object::new(library(abi::THREAD));
    unsafe { thread_init_all(t, r, 0) };
    Ret::of(t)
}

/// `ThreadPoolExecutor.<init>(IIJLjava/util/concurrent/TimeUnit;Ljava/util/concurrent/BlockingQueue;…)V` (each form: a factory and a rejection handler, either, or neither), `ScheduledThreadPoolExecutor.<init>(I…)V`, `AbstractExecutorService.<init>()V`: the sizes, keep-alive and queue have nothing to set on one thread; the factory and the handler kept.
pub unsafe fn executor_init(this: i64) -> i64 {
    unsafe { executor_init_with(this, 0, 0) }
}
pub unsafe fn executor_init_with(this: i64, factory: i64, handler: i64) -> i64 {
    unsafe {
        set_word(this, E_SHUTDOWN, 0);
        set_word(this, E_FACTORY, factory);
        set_word(this, E_HANDLER, handler);
    }
    0
}
pub unsafe fn pool_init(this: i64, _core: i64, _max: i64, _keep: i64, _unit: i64, _queue: i64) -> i64 {
    unsafe { executor_init_with(this, 0, 0) }
}
pub unsafe fn pool_init_factory(this: i64, _core: i64, _max: i64, _keep: i64, _unit: i64, _queue: i64, factory: i64) -> i64 {
    unsafe { executor_init_with(this, factory, 0) }
}
pub unsafe fn pool_init_handler(this: i64, _core: i64, _max: i64, _keep: i64, _unit: i64, _queue: i64, handler: i64) -> i64 {
    unsafe { executor_init_with(this, 0, handler) }
}
pub unsafe fn pool_init_both(this: i64, _core: i64, _max: i64, _keep: i64, _unit: i64, _queue: i64, factory: i64, handler: i64) -> i64 {
    unsafe { executor_init_with(this, factory, handler) }
}
pub unsafe fn scheduled_init(this: i64, _core: i64) -> i64 {
    unsafe { executor_init_with(this, 0, 0) }
}
pub unsafe fn scheduled_init_factory(this: i64, _core: i64, factory: i64) -> i64 {
    unsafe { executor_init_with(this, factory, 0) }
}
pub unsafe fn scheduled_init_handler(this: i64, _core: i64, handler: i64) -> i64 {
    unsafe { executor_init_with(this, 0, handler) }
}
pub unsafe fn scheduled_init_both(this: i64, _core: i64, factory: i64, handler: i64) -> i64 {
    unsafe { executor_init_with(this, factory, handler) }
}

/// A task given to an executor: refused with a RejectedExecutionException once it is shut down (Java's default AbortPolicy), else queued for its deadline.
unsafe fn queue_on(executor: i64, t: i64) -> i64 {
    if unsafe { word(executor, E_SHUTDOWN) } != 0 {
        return object::throw_named("java.util.concurrent.RejectedExecutionException", jstring::from_str("the executor is shut down"));
    }
    os::post_at(unsafe { word(t, T_AT) }, t);
    0
}
/// A future handed to the executor's `execute` as `AbstractExecutorService.submit` hands it: the app's override where its class has one (an AbstractExecutorService subclass must), else queued.
unsafe fn hand_over(executor: i64, t: i64) -> Ret {
    if let Some(x) = unsafe { object::call(abi::EXECUTE, executor, [t, 0, 0, 0]) } {
        return if x.thrown != 0 { Ret::throw(x.thrown) } else { Ret::of(t) };
    }
    let thrown = unsafe { queue_on(executor, t) };
    if thrown != 0 { Ret::throw(thrown) } else { Ret::of(t) }
}
/// `Executor.execute(Ljava/lang/Runnable;)V`: queued to run now, its exception uncaught (the app ends, as a pool thread's uncaught exception ends an Android app).
pub unsafe fn executor_execute(this: i64, r: i64) -> i64 {
    if r == 0 {
        return npe().thrown;
    }
    let t = new_task(r, EXECUTE, 0, this, 0, now());
    unsafe { queue_on(this, t) }
}
/// `ExecutorService.submit(Ljava/lang/Runnable;)…`, `submit(Ljava/lang/Runnable;Ljava/lang/Object;)…`, `submit(Ljava/util/concurrent/Callable;)…`: a future queued to run now.
pub unsafe fn executor_submit_runnable(this: i64, r: i64) -> Ret {
    unsafe { executor_submit_runnable_value(this, r, 0) }
}
pub unsafe fn executor_submit_runnable_value(this: i64, r: i64, v: i64) -> Ret {
    if r == 0 {
        return npe();
    }
    // The future is the executor's `newTaskFor` (an AbstractExecutorService subclass's override, Guava's listenable futures), else the library's own.
    let t = match unsafe { object::call(abi::NEW_TASK_FOR_RUNNABLE, this, [r, v, 0, 0]) } {
        Some(x) if x.thrown != 0 => return x,
        Some(x) => x.value,
        None => new_task(r, RUNNABLE, v, this, 0, now()),
    };
    unsafe { hand_over(this, t) }
}
pub unsafe fn executor_submit_callable(this: i64, c: i64) -> Ret {
    if c == 0 {
        return npe();
    }
    let t = match unsafe { object::call(abi::NEW_TASK_FOR_CALLABLE, this, [c, 0, 0, 0]) } {
        Some(x) if x.thrown != 0 => return x,
        Some(x) => x.value,
        None => new_task(c, CALLABLE, 0, this, 0, now()),
    };
    unsafe { hand_over(this, t) }
}
/// `AbstractExecutorService.newTaskFor(Ljava/lang/Runnable;Ljava/lang/Object;)…`, `newTaskFor(Ljava/util/concurrent/Callable;)…`: the library's own future (a subclass's `super` call lands here).
pub fn new_task_for_runnable(this: i64, r: i64, v: i64) -> Ret {
    Ret::of(new_task(r, RUNNABLE, v, this, 0, now()))
}
pub fn new_task_for_callable(this: i64, c: i64) -> Ret {
    Ret::of(new_task(c, CALLABLE, 0, this, 0, now()))
}
/// `ScheduledExecutorService.schedule(Ljava/lang/Runnable;JLjava/util/concurrent/TimeUnit;)…` and the Callable form: a future queued for its deadline (a negative delay is now, as Java's).
pub unsafe fn executor_schedule_runnable(this: i64, r: i64, d: i64, unit: i64) -> Ret {
    if r == 0 || unit == 0 {
        return npe();
    }
    let t = new_task(r, RUNNABLE, 0, this, 0, now() + unsafe { nanos(d, unit) }.max(0));
    let thrown = unsafe { queue_on(this, t) };
    if thrown != 0 { Ret::throw(thrown) } else { Ret::of(t) }
}
pub unsafe fn executor_schedule_callable(this: i64, c: i64, d: i64, unit: i64) -> Ret {
    if c == 0 || unit == 0 {
        return npe();
    }
    let t = new_task(c, CALLABLE, 0, this, 0, now() + unsafe { nanos(d, unit) }.max(0));
    let thrown = unsafe { queue_on(this, t) };
    if thrown != 0 { Ret::throw(thrown) } else { Ret::of(t) }
}
/// `scheduleAtFixedRate(Ljava/lang/Runnable;JJLjava/util/concurrent/TimeUnit;)…`, `scheduleWithFixedDelay(…)…`: a periodic future, first at its initial delay; a period of 0 or below is an IllegalArgumentException, as Java's.
pub unsafe fn executor_schedule_at_fixed_rate(this: i64, r: i64, initial: i64, period: i64, unit: i64) -> Ret {
    unsafe { periodic(this, r, initial, period, unit, 1) }
}
pub unsafe fn executor_schedule_with_fixed_delay(this: i64, r: i64, initial: i64, delay: i64, unit: i64) -> Ret {
    unsafe { periodic(this, r, initial, delay, unit, -1) }
}
unsafe fn periodic(this: i64, r: i64, initial: i64, period: i64, unit: i64, sign: i64) -> Ret {
    if r == 0 || unit == 0 {
        return npe();
    }
    if period <= 0 {
        return Ret::throw(object::throw(abi::ILLEGAL_ARGUMENT));
    }
    let p = unsafe { nanos(period, unit) };
    let t = new_task(r, RUNNABLE, 0, this, sign * p, now() + unsafe { nanos(initial, unit) }.max(0));
    let thrown = unsafe { queue_on(this, t) };
    if thrown != 0 { Ret::throw(thrown) } else { Ret::of(t) }
}
/// `ExecutorService.shutdown()V`: no new work; what is queued still runs, a periodic task stops after its current run (Java's defaults).
pub unsafe fn executor_shutdown(this: i64) -> i64 {
    unsafe { set_word(this, E_SHUTDOWN, 1) };
    0
}
/// `ExecutorService.shutdownNow()Ljava/util/List;`: shut down, and every task of it still queued taken off and listed (each a Runnable the app may run).
pub unsafe fn executor_shutdown_now(this: i64) -> Ret {
    unsafe { set_word(this, E_SHUTDOWN, 1) };
    let taken = os::take_where(|r| is_task(r) && unsafe { word(r, T_EXECUTOR) } == this);
    let list = object::new(object::id(abi::ARRAY_LIST));
    unsafe { crate::lang::array_list_init(list) };
    for t in taken {
        let w = unsafe { word(t, T_WORK) };
        unsafe { crate::lang::array_list_add(list, if word(t, T_FORM) == EXECUTE { w } else { t }) };
        object::let_go(t);
    }
    Ret::of(list)
}
/// `ExecutorService.isShutdown()Z`.
pub unsafe fn executor_is_shutdown(this: i64) -> Ret {
    Ret::of(unsafe { word(this, E_SHUTDOWN) })
}
/// `ExecutorService.isTerminated()Z`: shut down with nothing of it left queued.
pub unsafe fn executor_is_terminated(this: i64) -> Ret {
    let pending = os::any(|r| is_task(r) && unsafe { word(r, T_EXECUTOR) } == this);
    Ret::of((unsafe { word(this, E_SHUTDOWN) } != 0 && !pending) as i64)
}
/// `ExecutorService.awaitTermination(JLjava/util/concurrent/TimeUnit;)Z`: the wait is the one thread's, so what is queued of the executor runs now, in order; true once it is shut down and empty.
pub unsafe fn executor_await_termination(this: i64, _d: i64, _unit: i64) -> Ret {
    if unsafe { word(this, E_SHUTDOWN) } == 0 {
        // Java waits the whole time for an executor not shut down, then answers false: nothing here would end it sooner.
        return Ret::of(0);
    }
    for t in os::take_where(|r| is_task(r) && unsafe { word(r, T_EXECUTOR) } == this) {
        let thrown = run(t);
        object::let_go(t);
        if thrown != 0 {
            return Ret::throw(thrown);
        }
    }
    unsafe { executor_is_terminated(this) }
}
/// The pool's sizing and policies (`setCorePoolSize(I)V`, `setMaximumPoolSize(I)V`, `setKeepAliveTime(JLjava/util/concurrent/TimeUnit;)V`, `allowCoreThreadTimeOut(Z)V`, `setRemoveOnCancelPolicy(Z)V`, the shutdown policies): nothing to size on one thread (a cancelled task is always taken off the queue).
pub fn executor_set_word(_this: i64, _v: i64) -> i64 {
    0
}
pub fn executor_set_two(_this: i64, _a: i64, _b: i64) -> i64 {
    0
}
/// `ThreadPoolExecutor.getPoolSize()I`, `getActiveCount()I`, `prestartAllCoreThreads()I`: no pool threads.
pub fn executor_none(_this: i64) -> Ret {
    Ret::of(0)
}
/// `ThreadPoolExecutor.beforeExecute(Ljava/lang/Thread;Ljava/lang/Runnable;)V`, `afterExecute(Ljava/lang/Runnable;Ljava/lang/Throwable;)V`, `terminated()V`: the library's hooks do nothing (a subclass's `super` call lands here).
pub fn executor_hook(_this: i64, _a: i64, _b: i64) -> i64 {
    0
}
/// `ThreadPoolExecutor.getThreadFactory()…`: the factory it was given, else the default one.
pub unsafe fn executor_get_thread_factory(this: i64) -> Ret {
    let f = unsafe { word(this, E_FACTORY) };
    if f != 0 { Ret::of(f) } else { executors_default_thread_factory() }
}

// ---- threads ----

/// The next thread id: 1 is the main thread's (Java's), new threads count up from 2.
static mut NEXT_ID: i64 = 2;

unsafe fn thread_init_all(this: i64, target: i64, name: i64) {
    let id = unsafe { &mut *core::ptr::addr_of_mut!(NEXT_ID) };
    unsafe {
        set_word(this, H_TARGET, target);
        set_word(this, H_NAME, name);
        set_word(this, H_STATE, H_NEW);
        set_word(this, H_ID, *id);
    }
    *id += 1;
}
/// `Thread.<init>()V`, `<init>(Ljava/lang/Runnable;)V`, `<init>(Ljava/lang/Runnable;Ljava/lang/String;)V`, `<init>(Ljava/lang/String;)V`, `<init>(Ljava/lang/ThreadGroup;…)V` (the group not kept: one thread has one group).
pub unsafe fn thread_init(this: i64) -> i64 {
    unsafe { thread_init_all(this, 0, 0) };
    0
}
pub unsafe fn thread_init_runnable(this: i64, r: i64) -> i64 {
    unsafe { thread_init_all(this, r, 0) };
    0
}
pub unsafe fn thread_init_runnable_name(this: i64, r: i64, name: i64) -> i64 {
    unsafe { thread_init_all(this, r, name) };
    0
}
pub unsafe fn thread_init_name(this: i64, name: i64) -> i64 {
    unsafe { thread_init_all(this, 0, name) };
    0
}
pub unsafe fn thread_init_group_runnable_name(this: i64, _group: i64, r: i64, name: i64) -> i64 {
    unsafe { thread_init_all(this, r, name) };
    0
}
pub unsafe fn thread_init_group_runnable_name_stack(this: i64, _group: i64, r: i64, name: i64, _stack: i64) -> i64 {
    unsafe { thread_init_all(this, r, name) };
    0
}
pub unsafe fn thread_init_group_name(this: i64, _group: i64, name: i64) -> i64 {
    unsafe { thread_init_all(this, 0, name) };
    0
}
/// Whether a Thread object is the main thread's (`Thread.currentThread()`'s, made without a constructor).
unsafe fn is_main(this: i64) -> bool {
    (unsafe { word(this, H_ID) }) == 0
}
/// `Thread.start()V`: queued to run its body now; an IllegalThreadStateException for one already started, as Java's.
pub unsafe fn thread_start(this: i64) -> i64 {
    if unsafe { is_main(this) } || unsafe { word(this, H_STATE) } != H_NEW {
        return object::throw_named("java.lang.IllegalThreadStateException", 0);
    }
    unsafe { set_word(this, H_STATE, H_STARTED) };
    os::post_at(now(), this);
    0
}
/// A started thread's body: its class's `run()` (a subclass's override), else its target's; the thrown word it ended with (uncaught: the app ends, as Android ends one on an uncaught exception of any thread).
unsafe fn thread_body(this: i64) -> i64 {
    if unsafe { word(this, H_STATE) } != H_STARTED {
        return 0;
    }
    unsafe { set_word(this, H_STATE, H_RUNNING) };
    let thrown = match unsafe { object::call(abi::RUN, this, [0; 4]) } {
        Some(x) => x.thrown,
        None => unsafe { thread_run(this) },
    };
    unsafe { set_word(this, H_STATE, H_ENDED) };
    thrown
}
/// `Thread.run()V`: its target's `run()`, nothing without one (a subclass's `super.run()`, or a direct call that starts nothing).
pub unsafe fn thread_run(this: i64) -> i64 {
    let target = unsafe { word(this, H_TARGET) };
    if target == 0 { 0 } else { run(target) }
}
/// `Thread.isAlive()Z`: started and not ended (the main thread always).
pub unsafe fn thread_is_alive(this: i64) -> Ret {
    let s = unsafe { word(this, H_STATE) };
    Ret::of((unsafe { is_main(this) } || s == H_STARTED || s == H_RUNNING) as i64)
}
/// `Thread.join()V`, `join(J)V`: a started thread still queued runs now (taken off the queue); one running is the caller's own body, which returns at once as Java's join on itself never would.
pub unsafe fn thread_join(this: i64) -> i64 {
    if unsafe { word(this, H_STATE) } != H_STARTED {
        return 0;
    }
    let queued = os::take(this);
    let thrown = unsafe { thread_body(this) };
    if queued {
        object::let_go(this);
    }
    thrown
}
pub unsafe fn thread_join_timed(this: i64, _ms: i64) -> i64 {
    unsafe { thread_join(this) }
}
/// `Thread.getId()J`: 1 for the main thread (Java's), else its own.
pub unsafe fn thread_get_id(this: i64) -> Ret {
    Ret::of(if unsafe { is_main(this) } { 1 } else { unsafe { word(this, H_ID) } })
}
/// `Thread.getName()Ljava/lang/String;`: its name, "main" for the main thread, else Java's default "Thread-" and its number.
pub unsafe fn thread_get_name(this: i64) -> Ret {
    let n = unsafe { word(this, H_NAME) };
    if n != 0 {
        return Ret::of(n);
    }
    if unsafe { is_main(this) } {
        return Ret::of(jstring::from_str("main"));
    }
    Ret::of(jstring::from_str(&alloc::format!("Thread-{}", unsafe { word(this, H_ID) } - 2)))
}
/// `Thread.setName(Ljava/lang/String;)V`.
pub unsafe fn thread_set_name(this: i64, name: i64) -> i64 {
    if name == 0 {
        return npe().thrown;
    }
    unsafe { set_word(this, H_NAME, name) };
    0
}
/// `Thread.setDaemon(Z)V` (an IllegalThreadStateException once started, as Java's), `isDaemon()Z`.
pub unsafe fn thread_set_daemon(this: i64, on: i64) -> i64 {
    if unsafe { word(this, H_STATE) } != H_NEW || unsafe { is_main(this) } {
        return object::throw_named("java.lang.IllegalThreadStateException", 0);
    }
    unsafe { set_word(this, H_DAEMON, on) };
    0
}
pub unsafe fn thread_is_daemon(this: i64) -> Ret {
    Ret::of(unsafe { word(this, H_DAEMON) })
}
/// `Thread.setPriority(I)V` (an IllegalArgumentException outside 1 to 10, as Java's), `getPriority()I` (5, Java's normal, until set): kept and answered; the one thread has one priority, which the scheduler does not read.
/// WHY the test: the priority is the app's; Java refuses one outside MIN_PRIORITY to MAX_PRIORITY.
pub unsafe fn thread_set_priority(this: i64, p: i64) -> i64 {
    if !(1..=10).contains(&p) {
        return object::throw(abi::ILLEGAL_ARGUMENT);
    }
    unsafe { set_word(this, H_PRIORITY, p) };
    0
}
pub unsafe fn thread_get_priority(this: i64) -> Ret {
    let p = unsafe { word(this, H_PRIORITY) };
    Ret::of(if p == 0 { 5 } else { p })
}
/// `Thread.setUncaughtExceptionHandler(…)V`, `getUncaughtExceptionHandler()…`: kept and answered (the host ends the app on an uncaught exception either way, as it says on the console).
pub unsafe fn thread_set_handler(this: i64, h: i64) -> i64 {
    unsafe { set_word(this, H_HANDLER, h) };
    0
}
pub unsafe fn thread_get_handler(this: i64) -> Ret {
    Ret::of(unsafe { word(this, H_HANDLER) })
}
/// `Thread.setDefaultUncaughtExceptionHandler(…)V`, `getDefaultUncaughtExceptionHandler()…`: kept (a root of the collector) and answered.
static mut DEFAULT_HANDLER: i64 = 0;
pub fn thread_set_default_handler(h: i64) -> i64 {
    let d = unsafe { &mut *core::ptr::addr_of_mut!(DEFAULT_HANDLER) };
    if *d != 0 {
        object::let_go(*d);
    }
    if h != 0 {
        object::keep(h);
    }
    *d = h;
    0
}
pub fn thread_get_default_handler() -> Ret {
    Ret::of(unsafe { DEFAULT_HANDLER })
}
/// `Thread.isInterrupted()Z`: nothing interrupts a thread here (`interrupt()` has no blocked wait to break).
pub fn thread_is_interrupted(_this: i64) -> Ret {
    Ret::of(0)
}
/// `Thread.setContextClassLoader(Ljava/lang/ClassLoader;)V`: one class loader, nothing to set.
pub fn thread_set_context_class_loader(_this: i64, _l: i64) -> i64 {
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The queue runs submitted work in order after the submitter returns; `get` runs a queued task at once; a delayed task waits for its deadline (the tests' clock stands at 0); cancel takes a task off; shutdownNow gives back what was queued; a periodic task comes back after it runs; a started thread runs once and join runs it now.
    #[test]
    fn executors_and_threads_on_one_thread() {
        unsafe {
            let e = executors_new().value;
            // A Runnable submitted: queued, not run; get runs it now (its target is a plain object with no run, which does nothing) and gives the value.
            let r = object::new(0);
            let f = executor_submit_runnable_value(e, r, 77).value;
            assert!(os::any(|x| x == f));
            assert_eq!(task_is_done(f).value, 0);
            assert_eq!(task_get(f).value, 77);
            assert!(!os::any(|x| x == f));
            assert_eq!(task_is_done(f).value, 1);
            // A Callable adapter (Executors.callable) runs its runnable and gives its value.
            let c = executors_callable_value(r, 9).value;
            let g = executor_submit_callable(e, c).value;
            assert_eq!(os::pump(), 0);
            assert_eq!(task_get(g).value, 9);
            // A delayed task waits for its deadline; cancel takes it off the queue and get says so.
            let unit = crate::util::time_unit_seconds().value;
            let d = executor_schedule_runnable(e, r, 5, unit).value;
            assert_eq!(os::pump(), 0);
            assert!(os::any(|x| x == d));
            assert!(task_get_delay(d, unit).value > 0);
            assert_eq!(task_cancel(d, 0).value, 1);
            assert!(!os::any(|x| x == d));
            assert!(task_get(d).thrown != 0);
            assert_eq!(task_cancel(d, 0).value, 0);
            // A periodic task runs and is queued again for its next time.
            let p = executor_schedule_with_fixed_delay(e, r, 0, 1, unit).value;
            assert_eq!(task_run(p), 0);
            assert!(os::any(|x| x == p));
            assert_eq!(task_is_periodic(p).value, 1);
            // shutdownNow gives back what is queued (the periodic task), and the executor refuses more.
            let left = executor_shutdown_now(e).value;
            assert_eq!(crate::lang::list(left).as_slice(), [p]);
            assert!(!os::any(|x| x == p));
            assert_eq!(executor_is_terminated(e).value, 1);
            assert!(executor_submit_runnable(e, r).thrown != 0);
            // A thread: started once, run by join, then ended.
            let t = object::new(library(abi::THREAD));
            thread_init_runnable(t, r);
            assert_eq!(thread_is_alive(t).value, 0);
            assert_eq!(thread_start(t), 0);
            assert_eq!(thread_is_alive(t).value, 1);
            assert!(thread_start(t) != 0);
            assert_eq!(thread_join(t), 0);
            assert_eq!(thread_is_alive(t).value, 0);
            assert!(!os::any(|x| x == t));
            assert_eq!(crate::jstring::to_rust(thread_get_name(t).value), alloc::format!("Thread-{}", word(t, H_ID) - 2));
        }
    }
}

/// `ForkJoinPool.commonPool()Ljava/util/concurrent/ForkJoinPool;`: one executor of the library's own, made once and kept, its members ForkJoinPool's `execute` and `submit` (the work queued on the one thread as every executor's).
static mut COMMON: i64 = 0;
pub fn fork_join_common_pool() -> Ret {
    let c = unsafe { &mut *core::ptr::addr_of_mut!(COMMON) };
    if *c == 0 {
        *c = new_executor(0);
        object::keep(*c);
    }
    Ret::of(*c)
}

/// `HandlerThread.<init>(Ljava/lang/String;)V`, `<init>(Ljava/lang/String;I)V`: a Thread whose looper is the one looper (every Handler here posts to the main queue, os.rs), so `getLooper()` is the main looper, its body only its `onLooperPrepared()` (the app's), and `quit()`/`quitSafely()` true with nothing to stop.
pub unsafe fn handler_thread_init(this: i64, name: i64) -> i64 {
    unsafe { thread_init_all(this, 0, name) };
    0
}
pub unsafe fn handler_thread_init_priority(this: i64, name: i64, _priority: i64) -> i64 {
    unsafe { handler_thread_init(this, name) }
}
pub fn handler_thread_get_looper(_this: i64) -> Ret {
    crate::os::looper_get_main()
}
pub fn handler_thread_quit(_this: i64) -> Ret {
    Ret::of(1)
}
/// `HandlerThread.run()V`: `onLooperPrepared()` (the app's override; the platform's own does nothing), then the loop, which is the main queue's.
pub unsafe fn handler_thread_run(this: i64) -> i64 {
    match unsafe { object::call(abi::ON_LOOPER_PREPARED, this, [0; 4]) } {
        Some(r) => r.thrown,
        None => 0,
    }
}
/// `Looper.prepare()V`, `loop()V`: one looper, the main one, which the host already runs; `prepare` has nothing to make and `loop` returns at once (the code a thread runs after its `loop` runs then, where Java runs it once the looper quits).
pub fn looper_prepare() -> i64 {
    0
}
pub fn looper_loop() -> i64 {
    0
}

/// `CountDownLatch`'s area: word 0 its count.
const LATCH_COUNT: usize = 0;
/// `CountDownLatch.<init>(I)V` (an IllegalArgumentException below 0, Java's), `countDown()V`, `getCount()J`.
pub unsafe fn latch_init(this: i64, n: i64) -> i64 {
    if n < 0 {
        return object::throw(abi::ILLEGAL_ARGUMENT);
    }
    unsafe { set_word(this, LATCH_COUNT, n) };
    0
}
pub unsafe fn latch_count_down(this: i64) -> i64 {
    let n = unsafe { word(this, LATCH_COUNT) };
    if n > 0 {
        unsafe { set_word(this, LATCH_COUNT, n - 1) };
    }
    0
}
pub unsafe fn latch_get_count(this: i64) -> Ret {
    Ret::of(unsafe { word(this, LATCH_COUNT) })
}
/// `CountDownLatch.await()V`, `await(JLjava/util/concurrent/TimeUnit;)Z`: on the one thread, the count can only come down by work already queued, so the queue's work runs now in order until it does; with the queue empty and the count above 0, `await()` is a wait Java would never end (an IllegalStateException that says so) and the timed one Java's timeout (false).
pub unsafe fn latch_await(this: i64) -> i64 {
    loop {
        if unsafe { word(this, LATCH_COUNT) } == 0 {
            return 0;
        }
        match os::run_next() {
            Some(0) => {}
            Some(t) => return t,
            None => return object::throw_named("java.lang.IllegalStateException", jstring::from_str("CountDownLatch.await on the one thread, with nothing queued to count it down")),
        }
    }
}
pub unsafe fn latch_await_timed(this: i64, _d: i64, _unit: i64) -> Ret {
    loop {
        if unsafe { word(this, LATCH_COUNT) } == 0 {
            return Ret::of(1);
        }
        match os::run_next() {
            Some(0) => {}
            Some(t) => return Ret::throw(t),
            None => return Ret::of(0),
        }
    }
}

// ---- AsyncTask ----

/// `AsyncTask`'s area: word 0 its status (0 pending, 1 running, 2 finished), 1 its params (an Object[]), 2 its result, 3 whether it was cancelled.
const A_STATUS: usize = 0;
const A_PARAMS: usize = 1;
const A_RESULT: usize = 2;
const A_CANCELLED: usize = 3;
/// The words of an AsyncTask's area that hold references, for the collector.
pub const ASYNC_REFS: u8 = (1 << A_PARAMS) | (1 << A_RESULT);
pub fn is_async_task(o: i64) -> bool {
    let id = object::id(abi::ASYNC_TASK);
    id != 0 && object::extends(unsafe { object::class_of(o) }, id)
}
/// `AsyncTask.executeOnExecutor(Ljava/util/concurrent/Executor;[Ljava/lang/Object;)…`, `execute([Ljava/lang/Object;)…` (its serial executor): Android's order on the one thread: `onPreExecute()` now, `doInBackground(params)` given to the executor (its `execute`, the app's override first, else the queue), `onPostExecute(result)` (or `onCancelled(result)`) after it; an IllegalStateException for a task already run (Android's).
pub unsafe fn async_execute_on(this: i64, executor: i64, params: i64) -> Ret {
    if unsafe { word(this, A_STATUS) } != 0 {
        return Ret::throw(object::throw_named("java.lang.IllegalStateException", jstring::from_str("Cannot execute task: the task has already been executed (a task can be executed only once)")));
    }
    unsafe {
        set_word(this, A_STATUS, 1);
        set_word(this, A_PARAMS, params);
    }
    if let Some(r) = unsafe { object::call(abi::ON_PRE_EXECUTE, this, [0; 4]) } {
        if r.thrown != 0 {
            return r;
        }
    }
    let t = new_task(this, EXECUTE, 0, 0, 0, now());
    let e = if executor == 0 { unsafe { async_serial_executor() } } else { executor };
    if let Some(r) = unsafe { object::call(abi::EXECUTE, e, [t, 0, 0, 0]) } {
        return if r.thrown != 0 { r } else { Ret::of(this) };
    }
    os::post_at(now(), t);
    Ret::of(this)
}
pub unsafe fn async_execute(this: i64, params: i64) -> Ret {
    unsafe { async_execute_on(this, 0, params) }
}
/// The queue's run of an AsyncTask: `doInBackground`, then `onPostExecute` or, once cancelled, `onCancelled`.
pub unsafe fn async_run(this: i64) -> i64 {
    let params = unsafe { word(this, A_PARAMS) };
    let r = match unsafe { object::call(abi::DO_IN_BACKGROUND, this, [params, 0, 0, 0]) } {
        Some(r) => r,
        None => return object::throw_named("java.lang.AbstractMethodError", jstring::from_str("doInBackground")),
    };
    if r.thrown != 0 {
        unsafe { set_word(this, A_STATUS, 2) };
        return r.thrown;
    }
    unsafe {
        set_word(this, A_RESULT, r.value);
        set_word(this, A_STATUS, 2);
    }
    let cb = if unsafe { word(this, A_CANCELLED) } != 0 { abi::ON_CANCELLED_RESULT } else { abi::ON_POST_EXECUTE };
    match unsafe { object::call(cb, this, [r.value, 0, 0, 0]) } {
        Some(x) => x.thrown,
        None => 0,
    }
}
/// `AsyncTask.get()…`: a task still queued runs now (the one thread waits for nothing else); its result.
pub unsafe fn async_get(this: i64) -> Ret {
    while unsafe { word(this, A_STATUS) } == 1 {
        match os::run_next() {
            Some(0) => {}
            Some(t) => return Ret::throw(t),
            None => break,
        }
    }
    if unsafe { word(this, A_CANCELLED) } != 0 {
        return Ret::throw(object::throw_named("java.util.concurrent.CancellationException", 0));
    }
    Ret::of(unsafe { word(this, A_RESULT) })
}
/// `AsyncTask.cancel(Z)Z` (false for a finished one), `isCancelled()Z`, `getStatus()…`.
pub unsafe fn async_cancel(this: i64, _interrupt: i64) -> Ret {
    if unsafe { word(this, A_STATUS) } == 2 {
        return Ret::of(0);
    }
    unsafe { set_word(this, A_CANCELLED, 1) };
    Ret::of(1)
}
pub unsafe fn async_is_cancelled(this: i64) -> Ret {
    Ret::of(unsafe { word(this, A_CANCELLED) })
}
static mut STATUSES: [i64; 3] = [0; 3];
fn status(k: usize) -> i64 {
    let s = unsafe { &mut *core::ptr::addr_of_mut!(STATUSES) };
    if s[k] == 0 {
        let o = object::new(object::id_named("android.os.AsyncTask$Status"));
        unsafe { crate::util::enum_init(o, jstring::from_str(["PENDING", "RUNNING", "FINISHED"][k]), k as i64) };
        object::keep(o);
        s[k] = o;
    }
    s[k]
}
pub unsafe fn async_get_status(this: i64) -> Ret {
    Ret::of(status(unsafe { word(this, A_STATUS) } as usize))
}
pub fn status_pending() -> Ret {
    Ret::of(status(0))
}
pub fn status_running() -> Ret {
    Ret::of(status(1))
}
pub fn status_finished() -> Ret {
    Ret::of(status(2))
}
/// `AsyncTask.SERIAL_EXECUTOR`, `THREAD_POOL_EXECUTOR`: executors of the library's own (every executor's work is the queue's), each made once.
static mut SERIAL: i64 = 0;
pub unsafe fn async_serial_executor() -> i64 {
    let s = unsafe { &mut *core::ptr::addr_of_mut!(SERIAL) };
    if *s == 0 {
        *s = new_executor(0);
        object::keep(*s);
    }
    *s
}
pub fn async_serial() -> Ret {
    Ret::of(unsafe { async_serial_executor() })
}
/// `AsyncTask.<init>()V`: pending, nothing run.
pub fn async_init(_this: i64) -> i64 {
    0
}

// ---- ThreadGroup and the rest of Thread ----

/// A ThreadGroup's area: word 0 its name, word 1 its parent.
pub const GROUP_REFS: u8 = 0b11;
/// The main group ("main", Android's), made once and kept.
static mut MAIN_GROUP: i64 = 0;
fn main_group() -> i64 {
    let g = unsafe { &mut *core::ptr::addr_of_mut!(MAIN_GROUP) };
    if *g == 0 {
        *g = object::new(object::id(abi::THREAD_GROUP));
        unsafe { set_word(*g, 0, jstring::from_str("main")) };
        object::keep(*g);
    }
    *g
}
/// `Thread.getThreadGroup()…`: every thread is in the main group (a group given to a Thread's constructor is not kept); null for one that ended (Java's).
pub unsafe fn thread_get_group(this: i64) -> Ret {
    if !unsafe { is_main(this) } && unsafe { word(this, H_STATE) } == H_ENDED {
        return Ret::of(0);
    }
    Ret::of(main_group())
}
/// `ThreadGroup.<init>(Ljava/lang/ThreadGroup;Ljava/lang/String;)V`, `getName()…`.
pub unsafe fn group_init(this: i64, parent: i64, name: i64) -> i64 {
    unsafe {
        set_word(this, 0, name);
        set_word(this, 1, parent);
    }
    0
}
pub unsafe fn group_get_name(this: i64) -> Ret {
    Ret::of(unsafe { word(this, 0) })
}
/// The threads alive: the main one and every started thread not yet ended.
fn alive_count() -> i64 {
    1 + os::count(|r| is_thread(r))
}
/// `ThreadGroup.activeCount()I`, `Thread.activeCount()I` (the main group's: every thread alive), `activeGroupCount()I` (no group below it), `enumerate([Ljava/lang/Thread;)I` (the main thread: the others wait in the queue, not yet threads to enumerate), `enumerate([Ljava/lang/ThreadGroup;)I` (none).
pub fn group_active_count(_this: i64) -> Ret {
    Ret::of(alive_count())
}
pub fn thread_active_count() -> Ret {
    Ret::of(alive_count())
}
pub fn group_active_group_count(_this: i64) -> Ret {
    Ret::of(0)
}
pub unsafe fn group_enumerate_threads(_this: i64, a: i64) -> Ret {
    if a == 0 {
        return npe();
    }
    if unsafe { word(a, 0) } == 0 {
        return Ret::of(0);
    }
    unsafe { set_word(a, 1, jlang::thread_current().value) };
    Ret::of(1)
}
pub fn group_enumerate_groups(_this: i64, _a: i64) -> Ret {
    Ret::of(0)
}
/// `ThreadGroup.uncaughtException(Ljava/lang/Thread;Ljava/lang/Throwable;)V`: Java's default, the default handler where one is set, else the throwable said (here on the console, with its stack).
pub unsafe fn group_uncaught(_this: i64, t: i64, e: i64) -> i64 {
    let d = unsafe { DEFAULT_HANDLER };
    if d != 0 {
        if let Some(r) = unsafe { object::call(abi::UNCAUGHT_EXCEPTION, d, [t, e, 0, 0]) } {
            return r.thrown;
        }
    }
    let name = if t == 0 { alloc::string::String::from("?") } else { unsafe { jstring::to_rust(thread_get_name(t).value) } };
    let text = if e == 0 { alloc::string::String::from("null") } else { unsafe { jstring::to_rust(jlang::object_to_string(e).value) } };
    crate::say_line(&alloc::format!("android: uncaught in thread {name}: {text}"));
    0
}
/// `Thread.getState()…`: NEW before start, RUNNABLE started or running (the main thread always), TERMINATED ended.
static mut STATES: [i64; 6] = [0; 6];
fn state(k: usize) -> i64 {
    let s = unsafe { &mut *core::ptr::addr_of_mut!(STATES) };
    if s[k] == 0 {
        let o = object::new(object::id_named("java.lang.Thread$State"));
        unsafe { crate::util::enum_init(o, jstring::from_str(["NEW", "RUNNABLE", "BLOCKED", "WAITING", "TIMED_WAITING", "TERMINATED"][k]), k as i64) };
        object::keep(o);
        s[k] = o;
    }
    s[k]
}
pub unsafe fn thread_get_state(this: i64) -> Ret {
    let k = if unsafe { is_main(this) } {
        1
    } else {
        match unsafe { word(this, H_STATE) } {
            H_NEW => 0,
            H_ENDED => 5,
            _ => 1,
        }
    };
    Ret::of(state(k))
}
pub fn state_new() -> Ret {
    Ret::of(state(0))
}
pub fn state_runnable() -> Ret {
    Ret::of(state(1))
}
pub fn state_blocked() -> Ret {
    Ret::of(state(2))
}
pub fn state_waiting() -> Ret {
    Ret::of(state(3))
}
pub fn state_timed_waiting() -> Ret {
    Ret::of(state(4))
}
pub fn state_terminated() -> Ret {
    Ret::of(state(5))
}
/// `Thread.getStackTrace()…`: none kept for a thread (an empty array, as Throwable's here); `getAllStackTraces()…`: the main thread's, empty.
pub fn thread_get_stack_trace(_this: i64) -> Ret {
    jlang::throwable_get_stack_trace(0)
}
pub unsafe fn thread_all_stack_traces() -> Ret {
    let m = crate::collections::empty_map().value;
    let r = unsafe { crate::collections::map_put(m, jlang::thread_current().value, jlang::throwable_get_stack_trace(0).value) };
    if r.thrown != 0 { r } else { Ret::of(m) }
}
