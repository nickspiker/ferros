//! android.os's Message, the Handler's messages and Messenger (docs/APK.md "The message queue"): a Message is queued on the one looper's queue as a Runnable is (os.rs), at its time, thru its target Handler, and dispatched as Android's `Handler.dispatchMessage` does: its callback Runnable, else the Handler's Callback (whose true ends it), else the Handler's `handleMessage` (the app's override; the platform's own does nothing).
//! Messages are not recycled into a pool (`obtain` makes a new one): the collector takes them when nothing holds them.
//! A Messenger here wraps a Handler of this process only; one made from another process's binder has nothing behind it on ferros.

use crate::object::{self, set_word, word};
use crate::{Ret, abi, jlang, os};

/// `Message`'s area: words 0 to 2 `what`, `arg1`, `arg2`; 3 `obj`; 4 its target Handler; 5 its callback Runnable; 6 its data Bundle; 7 `replyTo`.
const WHAT: usize = 0;
const ARG1: usize = 1;
const ARG2: usize = 2;
const OBJ: usize = 3;
const TARGET: usize = 4;
const CALLBACK: usize = 5;
const DATA: usize = 6;
const REPLY_TO: usize = 7;
/// The words of a Message's area that hold references, for the collector.
pub const MESSAGE_REFS: u8 = (1 << OBJ) | (1 << TARGET) | (1 << CALLBACK) | (1 << DATA) | (1 << REPLY_TO);
/// A Messenger's area: word 0 its Handler.
pub const MESSENGER_REFS: u8 = 1;

fn npe() -> Ret {
    Ret::throw(object::throw(abi::NULL_POINTER))
}
fn new_message() -> i64 {
    object::new(object::id(abi::MESSAGE))
}
fn now() -> i64 {
    jlang::elapsed_realtime_nanos().value
}
/// Whether an object is a Message (the queue's dispatch asks).
pub fn is_message(o: i64) -> bool {
    let id = object::id(abi::MESSAGE);
    id != 0 && object::extends(unsafe { object::class_of(o) }, id)
}

/// `Message.obtain()…`, `obtain(Landroid/os/Handler;)…`, `obtain(Landroid/os/Handler;I)…`, `obtain(Landroid/os/Handler;ILjava/lang/Object;)…`, `obtain(Landroid/os/Handler;III)…`, `obtain(Landroid/os/Message;)…` (a copy), `Message.<init>()V`.
pub fn obtain() -> Ret {
    Ret::of(new_message())
}
pub unsafe fn obtain_target(h: i64) -> Ret {
    let m = new_message();
    unsafe { set_word(m, TARGET, h) };
    Ret::of(m)
}
pub unsafe fn obtain_what(h: i64, what: i64) -> Ret {
    let m = unsafe { obtain_target(h) }.value;
    unsafe { set_word(m, WHAT, what) };
    Ret::of(m)
}
pub unsafe fn obtain_what_obj(h: i64, what: i64, obj: i64) -> Ret {
    let m = unsafe { obtain_what(h, what) }.value;
    unsafe { set_word(m, OBJ, obj) };
    Ret::of(m)
}
pub unsafe fn obtain_args(h: i64, what: i64, a1: i64, a2: i64) -> Ret {
    let m = unsafe { obtain_what(h, what) }.value;
    unsafe {
        set_word(m, ARG1, a1);
        set_word(m, ARG2, a2);
    }
    Ret::of(m)
}
pub unsafe fn obtain_args_obj(h: i64, what: i64, a1: i64, a2: i64, obj: i64) -> Ret {
    let m = unsafe { obtain_args(h, what, a1, a2) }.value;
    unsafe { set_word(m, OBJ, obj) };
    Ret::of(m)
}
pub unsafe fn obtain_copy(src: i64) -> Ret {
    if src == 0 {
        return npe();
    }
    let m = new_message();
    for k in 0..8 {
        unsafe { set_word(m, k, word(src, k)) };
    }
    Ret::of(m)
}
pub fn init(_this: i64) -> i64 {
    0
}
/// The public fields' accessors: `what`, `arg1`, `arg2` (ints), `obj`, `replyTo`.
pub unsafe fn get_what(this: i64) -> Ret {
    Ret::of(unsafe { word(this, WHAT) } as i32 as i64)
}
pub unsafe fn set_what(this: i64, v: i64) -> i64 {
    unsafe { set_word(this, WHAT, v as i32 as i64) };
    0
}
pub unsafe fn get_arg1(this: i64) -> Ret {
    Ret::of(unsafe { word(this, ARG1) } as i32 as i64)
}
pub unsafe fn set_arg1(this: i64, v: i64) -> i64 {
    unsafe { set_word(this, ARG1, v as i32 as i64) };
    0
}
pub unsafe fn get_arg2(this: i64) -> Ret {
    Ret::of(unsafe { word(this, ARG2) } as i32 as i64)
}
pub unsafe fn set_arg2(this: i64, v: i64) -> i64 {
    unsafe { set_word(this, ARG2, v as i32 as i64) };
    0
}
pub unsafe fn get_obj(this: i64) -> Ret {
    Ret::of(unsafe { word(this, OBJ) })
}
pub unsafe fn set_obj(this: i64, v: i64) -> i64 {
    unsafe { set_word(this, OBJ, v) };
    0
}
pub unsafe fn get_reply_to(this: i64) -> Ret {
    Ret::of(unsafe { word(this, REPLY_TO) })
}
pub unsafe fn set_reply_to(this: i64, v: i64) -> i64 {
    unsafe { set_word(this, REPLY_TO, v) };
    0
}
/// `Message.getData()…` (made empty at first ask), `peekData()…`, `setData(…)V`, `getTarget()…`, `setTarget(…)V`, `getCallback()…`, `getWhen()J` (0: the time is the queue's), `recycle()V` (nothing: no pool).
pub unsafe fn get_data(this: i64) -> Ret {
    let d = unsafe { word(this, DATA) };
    if d != 0 {
        return Ret::of(d);
    }
    let b = crate::intent::new_bundle();
    unsafe { set_word(this, DATA, b) };
    Ret::of(b)
}
pub unsafe fn peek_data(this: i64) -> Ret {
    Ret::of(unsafe { word(this, DATA) })
}
pub unsafe fn set_data(this: i64, b: i64) -> i64 {
    unsafe { set_word(this, DATA, b) };
    0
}
pub unsafe fn get_target(this: i64) -> Ret {
    Ret::of(unsafe { word(this, TARGET) })
}
pub unsafe fn set_target(this: i64, h: i64) -> i64 {
    unsafe { set_word(this, TARGET, h) };
    0
}
pub unsafe fn get_callback(this: i64) -> Ret {
    Ret::of(unsafe { word(this, CALLBACK) })
}
pub fn get_when(_this: i64) -> Ret {
    Ret::of(0)
}
pub fn recycle(_this: i64) -> i64 {
    0
}
/// `Message.sendToTarget()V`: its target's `sendMessage`.
pub unsafe fn send_to_target(this: i64) -> i64 {
    let h = unsafe { word(this, TARGET) };
    if h == 0 {
        return npe().thrown;
    }
    unsafe { send_at(h, this, now()) }.thrown
}

/// A message queued thru handler `h` for time `at` (the timer's nanoseconds), its target set to `h` (Android's).
unsafe fn send_at(h: i64, m: i64, at: i64) -> Ret {
    if m == 0 {
        return npe();
    }
    unsafe { set_word(m, TARGET, h) };
    os::post_for(at, m, h);
    Ret::of(1)
}
/// `Handler.sendMessage(…)Z`, `sendMessageDelayed(…J)Z`, `sendMessageAtTime(…J)Z` (an uptime in milliseconds, the clock `SystemClock.uptimeMillis` reads), `sendMessageAtFrontOfQueue(…)Z`, `sendEmptyMessage(I)Z`, `sendEmptyMessageDelayed(IJ)Z`, `sendEmptyMessageAtTime(IJ)Z`.
pub unsafe fn send(this: i64, m: i64) -> Ret {
    unsafe { send_at(this, m, now()) }
}
pub unsafe fn send_delayed(this: i64, m: i64, ms: i64) -> Ret {
    // A negative delay is now (Android's).
    unsafe { send_at(this, m, now() + ms.max(0) * 1_000_000) }
}
pub unsafe fn send_at_time(this: i64, m: i64, uptime_ms: i64) -> Ret {
    unsafe { send_at(this, m, uptime_ms * 1_000_000) }
}
pub unsafe fn send_front(this: i64, m: i64) -> Ret {
    if m == 0 {
        return npe();
    }
    unsafe { set_word(m, TARGET, this) };
    os::post_front_for(m, this);
    Ret::of(1)
}
pub unsafe fn send_empty(this: i64, what: i64) -> Ret {
    let m = unsafe { obtain_what(this, what) }.value;
    unsafe { send(this, m) }
}
pub unsafe fn send_empty_delayed(this: i64, what: i64, ms: i64) -> Ret {
    let m = unsafe { obtain_what(this, what) }.value;
    unsafe { send_delayed(this, m, ms) }
}
pub unsafe fn send_empty_at_time(this: i64, what: i64, uptime_ms: i64) -> Ret {
    let m = unsafe { obtain_what(this, what) }.value;
    unsafe { send_at_time(this, m, uptime_ms) }
}
/// `Handler.postAtTime(Ljava/lang/Runnable;J)Z`, `postAtTime(Ljava/lang/Runnable;Ljava/lang/Object;J)Z` (the token kept as the message's `obj`, so `removeCallbacksAndMessages(token)` finds it): a Runnable queued at an uptime.
pub unsafe fn post_at_time(this: i64, r: i64, uptime_ms: i64) -> Ret {
    unsafe { post_at_time_token(this, r, 0, uptime_ms) }
}
pub unsafe fn post_at_time_token(this: i64, r: i64, token: i64, uptime_ms: i64) -> Ret {
    if r == 0 {
        return npe();
    }
    let m = new_message();
    unsafe {
        set_word(m, CALLBACK, r);
        set_word(m, OBJ, token);
    }
    unsafe { send_at_time(this, m, uptime_ms) }
}
/// `Handler.obtainMessage(…)…` (each form): a message whose target is this handler.
pub unsafe fn obtain_message(this: i64) -> Ret {
    unsafe { obtain_target(this) }
}
pub unsafe fn obtain_message_what(this: i64, what: i64) -> Ret {
    unsafe { obtain_what(this, what) }
}
pub unsafe fn obtain_message_obj(this: i64, what: i64, obj: i64) -> Ret {
    unsafe { obtain_what_obj(this, what, obj) }
}
pub unsafe fn obtain_message_args(this: i64, what: i64, a1: i64, a2: i64) -> Ret {
    unsafe { obtain_args(this, what, a1, a2) }
}
pub unsafe fn obtain_message_args_obj(this: i64, what: i64, a1: i64, a2: i64, obj: i64) -> Ret {
    unsafe { obtain_args_obj(this, what, a1, a2, obj) }
}
/// `Handler.removeMessages(I)V`, `removeMessages(ILjava/lang/Object;)V`, `hasMessages(I)Z`, `hasMessages(ILjava/lang/Object;)Z`, `removeCallbacksAndMessages(Ljava/lang/Object;)V` (null: everything of this handler).
fn what_is(m: i64, what: i64, obj: Option<i64>) -> bool {
    is_message(m) && unsafe { word(m, CALLBACK) } == 0 && unsafe { word(m, WHAT) } as i32 == what as i32 && obj.is_none_or(|o| unsafe { word(m, OBJ) } == o)
}
pub fn remove_messages(this: i64, what: i64) -> i64 {
    os::remove_for(this, |m| what_is(m, what, None));
    0
}
pub fn remove_messages_obj(this: i64, what: i64, obj: i64) -> i64 {
    os::remove_for(this, |m| what_is(m, what, Some(obj)));
    0
}
pub fn has_messages(this: i64, what: i64) -> Ret {
    Ret::of(os::any_for(this, |m| what_is(m, what, None)) as i64)
}
pub fn has_messages_obj(this: i64, what: i64, obj: i64) -> Ret {
    Ret::of(os::any_for(this, |m| what_is(m, what, Some(obj))) as i64)
}
pub fn remove_callbacks_and_messages(this: i64, token: i64) -> i64 {
    os::remove_for(this, |m| token == 0 || (is_message(m) && unsafe { word(m, OBJ) } == token));
    0
}
/// `Handler.handleMessage(Landroid/os/Message;)V`: the platform's own does nothing (a subclass's `super` call lands here).
pub fn handle_message(_this: i64, _m: i64) -> i64 {
    0
}
/// `Handler.dispatchMessage(Landroid/os/Message;)V`, and the queue's own dispatch: the message's callback, else the handler's Callback (true ends it), else the handler's `handleMessage`.
pub unsafe fn dispatch(m: i64) -> i64 {
    let (h, cb) = unsafe { (word(m, TARGET), word(m, CALLBACK)) };
    if cb != 0 {
        return crate::concurrent::run(cb);
    }
    if h == 0 {
        return 0;
    }
    let hcb = unsafe { os::handler_callback(h) };
    if hcb != 0 {
        if let Some(r) = unsafe { object::call(abi::HANDLE_MESSAGE_CB, hcb, [m, 0, 0, 0]) } {
            if r.thrown != 0 || r.value != 0 {
                return r.thrown;
            }
        }
    }
    match unsafe { object::call(abi::HANDLE_MESSAGE, h, [m, 0, 0, 0]) } {
        Some(r) => r.thrown,
        None => 0,
    }
}
pub unsafe fn dispatch_message(_this: i64, m: i64) -> i64 {
    if m == 0 {
        return npe().thrown;
    }
    unsafe { dispatch(m) }
}

/// `Messenger.<init>(Landroid/os/Handler;)V`, `send(Landroid/os/Message;)V` (to its handler, now), `<init>(Landroid/os/IBinder;)V` (another process's: none on ferros, a messenger with no handler, whose `send` is Android's DeadObjectException, a RemoteException).
pub unsafe fn messenger_init(this: i64, h: i64) -> i64 {
    unsafe { set_word(this, 0, h) };
    0
}
pub unsafe fn messenger_init_binder(this: i64, _binder: i64) -> i64 {
    unsafe { set_word(this, 0, 0) };
    0
}
pub unsafe fn messenger_send(this: i64, m: i64) -> i64 {
    let h = unsafe { word(this, 0) };
    if h == 0 {
        return object::throw_named("android.os.DeadObjectException", 0);
    }
    unsafe { send(h, m) }.thrown
}
