// The Android library's ABI (docs/APK.md "The library"): how a library member's descriptor becomes a symbol, the calls the library makes into an app, and the app table toka emits for the library to read.
// One file, two readers: toka has it as `toka::dex::abi`, and crates/android includes it by path (its build.rs for the symbols, its runtime for the table), so the two sides cannot drift.
// Plain `//` comments and no `use` lines: the file is pulled into other modules by `include!`, where an inner doc comment or an import of its own would not fit; a reader without `String` and `Vec` in scope (a no_std crate) brings them in first.

/// What every library member's symbol starts with.
pub const PREFIX: &str = "ferros_java_";

/// The library's entry, the host loop: `extern "C" fn(grants, input, input_len, app) -> !`, the first three the kernel's x0 to x2 as the image's entry received them, `app` the app table's address.
pub const MAIN: &str = "ferros_android_main";

/// The hex digits an escape writes, upper case.
const HEX: &[u8; 16] = b"0123456789ABCDEF";

/// A library member's symbol from its descriptor (`android.graphics.Canvas.drawLine(FFFFLandroid/graphics/Paint;)V`): `PREFIX`, then each byte of the descriptor, a letter or digit as it stands and every other byte (`_` included) as `_` and its two hex digits.
/// `android.graphics.Color.rgb(III)I` is `ferros_java_android_2Egraphics_2EColor_2Ergb_28III_29I`: a C identifier, readable, and reversible (`descriptor`), since `_` always opens an escape.
pub fn symbol(descriptor: &str) -> String {
    let mut s = String::with_capacity(PREFIX.len() + 2 * descriptor.len());
    s.push_str(PREFIX);
    for &b in descriptor.as_bytes() {
        if b.is_ascii_alphanumeric() {
            s.push(b as char);
        } else {
            s.push('_');
            s.push(HEX[(b >> 4) as usize] as char);
            s.push(HEX[(b & 15) as usize] as char);
        }
    }
    s
}

/// The descriptor a symbol names, or None for a name `symbol` never makes (no prefix, a stray byte, an escape cut short or not hex, bytes that are not UTF-8).
pub fn descriptor(symbol: &str) -> Option<String> {
    let rest = symbol.strip_prefix(PREFIX)?.as_bytes();
    let digit = |c: u8| HEX.iter().position(|&h| h == c).map(|v| v as u8);
    let mut out = Vec::with_capacity(rest.len());
    let mut k = 0;
    while k < rest.len() {
        let b = rest[k];
        if b.is_ascii_alphanumeric() {
            out.push(b);
            k += 1;
        } else if b == b'_' {
            // WHY: the name is anyone's string; an escape cut short at the end names no byte.
            let (hi, lo) = (digit(*rest.get(k + 1)?)?, digit(*rest.get(k + 2)?)?);
            out.push(hi << 4 | lo);
            k += 3;
        } else {
            return None;
        }
    }
    String::from_utf8(out).ok()
}

// ---- objects as toka lays them (dex/classes.rs) ----

/// The class-id word every object starts with: the class id in its low 32 bits, the collector's mark bit at `MARK` (set only while a collection runs).
pub const HEADER: u32 = 8;
/// The mark bit in an object's header word (docs/APK.md "The collector").
pub const MARK: u64 = 1 << 32;
/// A library class's opaque area, right after the header: 8 words for every library class in this stage (classes.rs `LIBRARY_AREA`), the library's to lay out.
pub const AREA_WORDS: usize = 1 << 3;
/// The well-known class ids the library uses (classes.rs `WELL_KNOWN`, which a toka test holds to these): Object's, and the exceptions it throws.
pub const OBJECT: u32 = 1;
pub const NULL_POINTER: u32 = 5;
pub const INDEX_OUT_OF_BOUNDS: u32 = 6;
pub const ILLEGAL_ARGUMENT: u32 = 14;
pub const UNSATISFIED_LINK: u32 = 15;
pub const THROWABLE_ID: u32 = 2;
pub const CLASS_CAST: u32 = 9;
pub const STRING: u32 = 11;
pub const CLASS: u32 = 12;

// ---- the calls the library makes into the app ----

/// The app's overrides the library calls, each by name and proto, in this order (each one's dispatch index, docs/APK.md "Library dispatch", and its trampoline in the app table): a view's drawing and touches, and the lifecycle of an Application and an Activity as Android's ActivityThread runs it.
pub const CALLBACKS: [&str; 72] = [
    "onCreate(Landroid/os/Bundle;)V",
    "onSizeChanged(IIII)V",
    "onDraw(Landroid/graphics/Canvas;)V",
    "onTouchEvent(Landroid/view/MotionEvent;)Z",
    "attachBaseContext(Landroid/content/Context;)V",
    "onCreate()V",
    "onStart()V",
    "onPostCreate(Landroid/os/Bundle;)V",
    "onResume()V",
    "onPostResume()V",
    "toString()Ljava/lang/String;",
    "hashCode()I",
    "equals(Ljava/lang/Object;)Z",
    "run()V",
    "onActivityCreated(Landroid/app/Activity;Landroid/os/Bundle;)V",
    "onActivityStarted(Landroid/app/Activity;)V",
    "onActivityResumed(Landroid/app/Activity;)V",
    "onSharedPreferenceChanged(Landroid/content/SharedPreferences;Ljava/lang/String;)V",
    "compare(Ljava/lang/Object;Ljava/lang/Object;)I",
    "compareTo(Ljava/lang/Object;)I",
    "run()Ljava/lang/Object;",
    "onMeasure(II)V",
    "onLayout(ZIIII)V",
    "dispatchDraw(Landroid/graphics/Canvas;)V",
    "onAttachedToWindow()V",
    "onDetachedFromWindow()V",
    "onFinishInflate()V",
    "generateDefaultLayoutParams()Landroid/view/ViewGroup$LayoutParams;",
    "generateLayoutParams(Landroid/util/AttributeSet;)Landroid/view/ViewGroup$LayoutParams;",
    "onClick(Landroid/view/View;)V",
    "onPreDraw()Z",
    "onGlobalLayout()V",
    "draw(Landroid/graphics/Canvas;)V",
    "onCreateView(Landroid/view/View;Ljava/lang/String;Landroid/content/Context;Landroid/util/AttributeSet;)Landroid/view/View;",
    "onCreateView(Ljava/lang/String;Landroid/content/Context;Landroid/util/AttributeSet;)Landroid/view/View;",
    "onTouch(Landroid/view/View;Landroid/view/MotionEvent;)Z",
    "onCreate()Z",
    "attachInfo(Landroid/content/Context;Landroid/content/pm/ProviderInfo;)V",
    "call()Ljava/lang/Object;",
    "done()V",
    "beforeExecute(Ljava/lang/Thread;Ljava/lang/Runnable;)V",
    "afterExecute(Ljava/lang/Runnable;Ljava/lang/Throwable;)V",
    "execute(Ljava/lang/Runnable;)V",
    "size()I",
    "iterator()Ljava/util/Iterator;",
    "hasNext()Z",
    "next()Ljava/lang/Object;",
    "get(I)Ljava/lang/Object;",
    "add(Ljava/lang/Object;)Z",
    "add(ILjava/lang/Object;)V",
    "remove(I)Ljava/lang/Object;",
    "onAccountsUpdated([Landroid/accounts/Account;)V",
    "write(I)V",
    "write([BII)V",
    "read()I",
    "read([BII)I",
    "handleMessage(Landroid/os/Message;)V",
    "handleMessage(Landroid/os/Message;)Z",
    "onLooperPrepared()V",
    "entrySet()Ljava/util/Set;",
    "getKey()Ljava/lang/Object;",
    "getValue()Ljava/lang/Object;",
    "onReceive(Landroid/content/Context;Landroid/content/Intent;)V",
    "newTaskFor(Ljava/lang/Runnable;Ljava/lang/Object;)Ljava/util/concurrent/RunnableFuture;",
    "newTaskFor(Ljava/util/concurrent/Callable;)Ljava/util/concurrent/RunnableFuture;",
    "initialValue()Ljava/lang/Object;",
    "put(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
    "onPreExecute()V",
    "doInBackground([Ljava/lang/Object;)Ljava/lang/Object;",
    "onPostExecute(Ljava/lang/Object;)V",
    "onCancelled(Ljava/lang/Object;)V",
    "uncaughtException(Ljava/lang/Thread;Ljava/lang/Throwable;)V",
];
pub const ON_CREATE: usize = 0;
pub const ON_SIZE_CHANGED: usize = 1;
pub const ON_DRAW: usize = 2;
pub const ON_TOUCH_EVENT: usize = 3;
pub const ATTACH_BASE_CONTEXT: usize = 4;
pub const ON_CREATE_APPLICATION: usize = 5;
pub const ON_START: usize = 6;
pub const ON_POST_CREATE: usize = 7;
pub const ON_RESUME: usize = 8;
pub const ON_POST_RESUME: usize = 9;
pub const TO_STRING: usize = 10;
pub const HASH_CODE: usize = 11;
pub const EQUALS: usize = 12;
pub const RUN: usize = 13;
pub const ON_ACTIVITY_CREATED: usize = 14;
pub const ON_ACTIVITY_STARTED: usize = 15;
pub const ON_ACTIVITY_RESUMED: usize = 16;
pub const ON_SHARED_PREFERENCE_CHANGED: usize = 17;
pub const COMPARE: usize = 18;
pub const COMPARE_TO: usize = 19;
pub const RUN_VALUE: usize = 20;
pub const ON_MEASURE: usize = 21;
pub const ON_LAYOUT: usize = 22;
pub const DISPATCH_DRAW: usize = 23;
pub const ON_ATTACHED_TO_WINDOW: usize = 24;
pub const ON_DETACHED_FROM_WINDOW: usize = 25;
pub const ON_FINISH_INFLATE: usize = 26;
pub const GENERATE_DEFAULT_LAYOUT_PARAMS: usize = 27;
pub const GENERATE_LAYOUT_PARAMS: usize = 28;
pub const ON_CLICK: usize = 29;
pub const ON_PRE_DRAW: usize = 30;
pub const ON_GLOBAL_LAYOUT: usize = 31;
pub const DRAW: usize = 32;
pub const ON_CREATE_VIEW_PARENT: usize = 33;
pub const ON_CREATE_VIEW: usize = 34;
pub const ON_TOUCH: usize = 35;
pub const ON_CREATE_PROVIDER: usize = 36;
pub const ATTACH_INFO: usize = 37;
pub const CALL: usize = 38;
pub const DONE: usize = 39;
pub const BEFORE_EXECUTE: usize = 40;
pub const AFTER_EXECUTE: usize = 41;
pub const EXECUTE: usize = 42;
pub const SIZE: usize = 43;
pub const ITERATOR: usize = 44;
pub const HAS_NEXT: usize = 45;
pub const NEXT: usize = 46;
pub const GET: usize = 47;
pub const ADD: usize = 48;
pub const ADD_AT: usize = 49;
pub const REMOVE_AT: usize = 50;
pub const ON_ACCOUNTS_UPDATED: usize = 51;
pub const WRITE_BYTE: usize = 52;
pub const WRITE_RANGE: usize = 53;
pub const READ_BYTE: usize = 54;
pub const READ_RANGE: usize = 55;
pub const HANDLE_MESSAGE: usize = 56;
pub const HANDLE_MESSAGE_CB: usize = 57;
pub const ON_LOOPER_PREPARED: usize = 58;
pub const ENTRY_SET: usize = 59;
pub const GET_KEY: usize = 60;
pub const GET_VALUE: usize = 61;
pub const ON_RECEIVE: usize = 62;
pub const NEW_TASK_FOR_RUNNABLE: usize = 63;
pub const NEW_TASK_FOR_CALLABLE: usize = 64;
pub const INITIAL_VALUE: usize = 65;
pub const PUT: usize = 66;
pub const ON_PRE_EXECUTE: usize = 67;
pub const DO_IN_BACKGROUND: usize = 68;
pub const ON_POST_EXECUTE: usize = 69;
pub const ON_CANCELLED_RESULT: usize = 70;
pub const UNCAUGHT_EXCEPTION: usize = 71;

/// The library classes the library must know by id: those whose objects it makes itself (a canvas, a motion event, the cap constants), so the objects carry the id the app's code expects, and those whose opaque areas hold references the collector traces (a view, an activity, a list): their class ids in this image, in this order, in the app table.
pub const LIBRARY_CLASSES: [&str; 87] = [
    "Landroid/graphics/Canvas;",
    "Landroid/view/MotionEvent;",
    "Landroid/graphics/Paint$Cap;",
    "Landroid/view/View;",
    "Landroid/app/Activity;",
    "Ljava/util/ArrayList;",
    "Landroid/graphics/Bitmap;",
    "Landroid/graphics/Paint$Style;",
    "Landroid/graphics/Bitmap$Config;",
    "Ljava/lang/Throwable;",
    "Landroid/content/ContextWrapper;",
    "Ljava/lang/StringBuilder;",
    "Landroid/content/Context;",
    "Ljava/lang/Integer;",
    "Ljava/lang/Long;",
    "Ljava/lang/Boolean;",
    "Landroid/app/Application;",
    "Ljava/lang/Enum;",
    "Ljava/util/concurrent/atomic/AtomicReference;",
    "Ljava/lang/ThreadLocal;",
    "Ljava/lang/ref/Reference;",
    "Ljava/util/Locale;",
    "Landroid/os/Handler;",
    "Ljava/util/HashMap;",
    "Ljava/util/HashSet;",
    "Landroid/content/res/Resources$Theme;",
    "Landroid/content/res/TypedArray;",
    "Ljava/util/EnumMap;",
    "Ljava/util/EnumSet;",
    "Ljava/util/WeakHashMap;",
    "Ljava/util/BitSet;",
    "Ljava/util/concurrent/atomic/AtomicReferenceArray;",
    "Ljava/util/logging/Logger;",
    "Ljava/util/logging/LogRecord;",
    "Landroid/view/ViewGroup;",
    "Landroid/widget/FrameLayout;",
    "Landroid/widget/LinearLayout;",
    "Landroid/view/ViewGroup$LayoutParams;",
    "Landroid/view/ViewTreeObserver;",
    "Landroid/view/Window;",
    "Landroid/graphics/drawable/Drawable;",
    "Landroid/view/LayoutInflater;",
    "Landroid/widget/TextView;",
    "Landroid/content/pm/PackageInfo;",
    "Landroid/os/Bundle;",
    "Landroid/content/Intent;",
    "Landroid/content/ComponentName;",
    "Landroid/content/pm/ProviderInfo;",
    "Landroid/content/ContentProvider;",
    "Ljava/lang/Thread;",
    "Ljava/util/concurrent/ThreadPoolExecutor;",
    "Ljava/util/concurrent/ScheduledThreadPoolExecutor;",
    "Ljava/util/concurrent/AbstractExecutorService;",
    "Ljava/util/concurrent/FutureTask;",
    "Ljava/text/SimpleDateFormat;",
    "Ljava/util/regex/Pattern;",
    "Ljava/util/regex/Matcher;",
    "Landroid/content/pm/ServiceInfo;",
    "Landroid/content/pm/ActivityInfo;",
    "Ljava/util/concurrent/CopyOnWriteArrayList;",
    "Ljava/util/concurrent/CopyOnWriteArraySet;",
    "Ljava/io/File;",
    "Ljava/io/FileOutputStream;",
    "Ljava/io/FileInputStream;",
    "Landroid/os/Message;",
    "Landroid/os/Messenger;",
    "Ljava/util/ArrayDeque;",
    "Ljava/util/LinkedList;",
    "Ljava/util/PriorityQueue;",
    "Landroid/net/Uri;",
    "Landroid/net/Uri$Builder;",
    "Landroid/content/UriMatcher;",
    "Ljava/util/AbstractMap$SimpleEntry;",
    "Ljava/util/AbstractMap$SimpleImmutableEntry;",
    "Ljava/math/BigInteger;",
    "Ljava/nio/ByteBuffer;",
    "Landroid/content/IntentFilter;",
    "Lferros/android/Delivery;",
    "Landroid/os/AsyncTask;",
    "Landroid/content/pm/ApplicationInfo;",
    "Landroid/util/ArrayMap;",
    "Landroid/util/SparseArray;",
    "Landroid/util/SparseIntArray;",
    "Landroid/util/SparseBooleanArray;",
    "Landroid/util/LongSparseArray;",
    "Landroid/util/ArraySet;",
    "Ljava/lang/ThreadGroup;",
];
pub const CANVAS: usize = 0;
pub const MOTION_EVENT: usize = 1;
pub const PAINT_CAP: usize = 2;
pub const VIEW: usize = 3;
pub const ACTIVITY: usize = 4;
pub const ARRAY_LIST: usize = 5;
pub const BITMAP: usize = 6;
pub const PAINT_STYLE: usize = 7;
pub const BITMAP_CONFIG: usize = 8;
pub const THROWABLE: usize = 9;
pub const CONTEXT_WRAPPER: usize = 10;
pub const STRING_BUILDER: usize = 11;
pub const CONTEXT: usize = 12;
pub const INTEGER: usize = 13;
pub const LONG: usize = 14;
pub const BOOLEAN: usize = 15;
pub const APPLICATION: usize = 16;
pub const ENUM: usize = 17;
pub const ATOMIC_REFERENCE: usize = 18;
pub const THREAD_LOCAL: usize = 19;
pub const REFERENCE: usize = 20;
pub const LOCALE: usize = 21;
pub const HANDLER: usize = 22;
pub const HASH_MAP: usize = 23;
pub const HASH_SET: usize = 24;
pub const THEME: usize = 25;
pub const TYPED_ARRAY: usize = 26;
pub const ENUM_MAP: usize = 27;
pub const ENUM_SET: usize = 28;
pub const WEAK_HASH_MAP: usize = 29;
pub const BIT_SET: usize = 30;
pub const ATOMIC_REFERENCE_ARRAY: usize = 31;
pub const LOGGER: usize = 32;
pub const LOG_RECORD: usize = 33;
pub const VIEW_GROUP: usize = 34;
pub const FRAME_LAYOUT: usize = 35;
pub const LINEAR_LAYOUT: usize = 36;
pub const LAYOUT_PARAMS: usize = 37;
pub const VIEW_TREE_OBSERVER: usize = 38;
pub const WINDOW: usize = 39;
pub const DRAWABLE: usize = 40;
pub const LAYOUT_INFLATER: usize = 41;
pub const TEXT_VIEW: usize = 42;
pub const PACKAGE_INFO: usize = 43;
pub const BUNDLE: usize = 44;
pub const INTENT: usize = 45;
pub const COMPONENT_NAME: usize = 46;
pub const PROVIDER_INFO: usize = 47;
pub const CONTENT_PROVIDER: usize = 48;
pub const THREAD: usize = 49;
pub const THREAD_POOL_EXECUTOR: usize = 50;
pub const SCHEDULED_POOL: usize = 51;
pub const ABSTRACT_EXECUTOR: usize = 52;
pub const FUTURE_TASK: usize = 53;
pub const SIMPLE_DATE_FORMAT: usize = 54;
pub const PATTERN: usize = 55;
pub const MATCHER: usize = 56;
pub const SERVICE_INFO: usize = 57;
pub const ACTIVITY_INFO: usize = 58;
pub const COW_LIST: usize = 59;
pub const COW_SET: usize = 60;
pub const FILE: usize = 61;
pub const FILE_OUTPUT: usize = 62;
pub const FILE_INPUT: usize = 63;
pub const MESSAGE: usize = 64;
pub const MESSENGER: usize = 65;
pub const ARRAY_DEQUE: usize = 66;
pub const LINKED_LIST: usize = 67;
pub const PRIORITY_QUEUE: usize = 68;
pub const URI: usize = 69;
pub const URI_BUILDER: usize = 70;
pub const URI_MATCHER: usize = 71;
pub const SIMPLE_ENTRY: usize = 72;
pub const SIMPLE_IMMUTABLE_ENTRY: usize = 73;
pub const BIG_INTEGER: usize = 74;
pub const BYTE_BUFFER: usize = 75;
pub const INTENT_FILTER: usize = 76;
pub const DELIVERY: usize = 77;
pub const ASYNC_TASK: usize = 78;
pub const APPLICATION_INFO: usize = 79;
pub const ARRAY_MAP: usize = 80;
pub const SPARSE_ARRAY: usize = 81;
pub const SPARSE_INT_ARRAY: usize = 82;
pub const SPARSE_BOOLEAN_ARRAY: usize = 83;
pub const LONG_SPARSE_ARRAY: usize = 84;
pub const ARRAY_SET: usize = 85;
pub const THREAD_GROUP: usize = 86;

/// The library's own classes (none of the platform's public API): the objects its members hand out behind an interface (a collection's iterator, a map's entry, a map's view of its keys), each with the interfaces it implements, the platform's above them found by toka; toka gives each a class id, an interface table, and its place in `LIBRARY_CLASSES`-like order here, so an interface call on one lands on the library's member named for it (`ferros.android.Iter.hasNext()Z`).
pub const OWN_CLASSES: [(&str, &[&str]); 10] = [
    ("Lferros/android/Iter;", &["Ljava/util/ListIterator;", "Ljava/util/Iterator;", "Ljava/util/Enumeration;"]),
    ("Lferros/android/Entry;", &["Ljava/util/Map$Entry;"]),
    ("Lferros/android/View;", &["Ljava/util/Set;", "Ljava/util/List;", "Ljava/util/Collection;", "Ljava/lang/Iterable;"]),
    ("Lferros/android/Prefs;", &["Landroid/content/SharedPreferences;"]),
    ("Lferros/android/PrefsEditor;", &["Landroid/content/SharedPreferences$Editor;"]),
    ("Lferros/android/Attrs;", &["Landroid/util/AttributeSet;"]),
    ("Lferros/android/Executor;", &["Ljava/util/concurrent/ScheduledExecutorService;", "Ljava/util/concurrent/ExecutorService;", "Ljava/util/concurrent/Executor;"]),
    (
        "Lferros/android/Task;",
        &[
            "Ljava/util/concurrent/RunnableScheduledFuture;",
            "Ljava/util/concurrent/ScheduledFuture;",
            "Ljava/util/concurrent/RunnableFuture;",
            "Ljava/util/concurrent/Future;",
            "Ljava/util/concurrent/Delayed;",
            "Ljava/lang/Comparable;",
            "Ljava/lang/Runnable;",
            "Ljava/util/concurrent/Callable;",
        ],
    ),
    ("Lferros/android/ThreadMaker;", &["Ljava/util/concurrent/ThreadFactory;"]),
    ("Lferros/android/Reverse;", &["Ljava/util/Comparator;"]),
];
pub const OWN_ITER: usize = 0;
pub const OWN_ENTRY: usize = 1;
pub const OWN_VIEW: usize = 2;
pub const OWN_PREFS: usize = 3;
pub const OWN_PREFS_EDITOR: usize = 4;
pub const OWN_ATTRS: usize = 5;
pub const OWN_EXECUTOR: usize = 6;
pub const OWN_TASK: usize = 7;
pub const OWN_THREAD_MAKER: usize = 8;
pub const OWN_REVERSE: usize = 9;

/// The primitive types' classes (`int.class`, `Integer.TYPE`), each a class id of its own named as Java names it (`int`): their descriptors, in Java's order.
pub const PRIMITIVES: [(&str, &str); 9] = [("Z", "boolean"), ("B", "byte"), ("C", "char"), ("S", "short"), ("I", "int"), ("J", "long"), ("F", "float"), ("D", "double"), ("V", "void")];

/// u32 per `OWN_CLASSES` entry: its class id here (the app table's `APP_OWN_IDS`).
pub const APP_OWN_IDS: usize = APP_PACKAGE + 4;

/// i32: `extern "C" fn(method, a, b, c, d, e, f) -> Ret`, a method of the app called in toka's convention with up to six words after it (a receiver first for an instance method; ints and references only), its value and thrown word back: for a method returning a value; `APP_INVOKE_VOID` for one returning nothing (its value 0). The library's reflection and its class initialisation thru `CLASS_INIT` (with no words).
pub const APP_INVOKE: usize = APP_OWN_IDS + 4 * OWN_CLASSES.len();
pub const APP_INVOKE_VOID: usize = APP_INVOKE + 4;

/// The library's allocators (docs/APK.md "The collector"), `extern "C" fn(bytes) -> address`, an object's bytes zeroed: `ALLOC` may collect first (called only from a safepoint), `ALLOC_QUIET` never does.
pub const ALLOC: &str = "ferros_android_alloc";
pub const ALLOC_QUIET: &str = "ferros_android_alloc_quiet";
/// Java's floating remainder (`rem-float`, `rem-double`): `extern "C" fn(f64, f64) -> f64`, C's fmod, exact (the remainder of two floats is a float, so a float's is the double's rounded without loss).
pub const FMOD: &str = "ferros_android_fmod";
/// A platform member the library does not define was called: `extern "C" fn(name, len) -> !`, its name's UTF-8 at `name` (toka's stub for it, dex/compile.rs `missing_function`); the library says it and the Java stack on the console and ends the process.
pub const MISSING: &str = "ferros_android_missing";
/// A shadow-stack frame ([the previous frame][the slot count][its slots], docs/APK.md "The collector"): its count word holds the method's index (the program's method_ids) above this bit, the slot count below it.
pub const FRAME_METHOD_SHIFT: u32 = 32;

// ---- the app table (toka's DATA_APP, little-endian, every offset from the table's own start) ----

/// u32: the launcher activity's class id.
pub const APP_ACTIVITY: usize = 0;
/// u32: how many class ids the image has (the slots' rows).
pub const APP_CLASS_COUNT: usize = 4;
/// i32: the class table (classes.rs `CLASS_ENTRY` bytes per class id: superclass u32, vtable i32 from the class table, size u32, element size u32; each vtable slot an i32 from the class table to the method).
pub const APP_CLASSES: usize = 8;
/// i32: the Java heap's first byte (toka's bump allocator, `ferros.alloc`).
pub const APP_HEAP: usize = 12;
/// u64: the Java heap's reserve in bytes: the library's own heap starts past it.
pub const APP_RESERVE: usize = 16;
/// i32: `extern "C" fn() -> Ret`, a new launcher activity, its constructor run: (the object, the thrown word).
pub const APP_NEW_ACTIVITY: usize = 24;
/// i32: the shadow stack's top cell (an i64: the innermost compiled frame's address, 0 for none; each frame [the previous frame][its slot count][its slots]).
pub const APP_SHADOW: usize = 28;
/// i32: the statics area (8 bytes a slot).
pub const APP_STATICS: usize = 32;
/// u32: where in this table the reference-typed statics' list starts (a u32 count, then each slot's index as a u32).
pub const APP_STATIC_REFS: usize = 36;
/// u32: the application class's id (the manifest's `android:name` on `application`), 0 for none (the platform's own Application).
pub const APP_APPLICATION: usize = 40;
/// i32: `extern "C" fn() -> Ret`, a new application object, its class initialised and its constructor run: (the object, the thrown word); 0 for none.
pub const APP_NEW_APPLICATION: usize = 44;
/// i32 per callback (`CALLBACKS`' order): `extern "C" fn(method, receiver, a, b, c, d, e, f) -> Ret`, the method (the receiver's class's override) called with the receiver and as many of a to f as its proto takes (ints and references): (its value or 0, the thrown word).
pub const APP_CALLS: usize = 48;
/// u32 per `LIBRARY_CLASSES` entry: its class id here, 0 where the DEX names it not.
pub const APP_LIBRARY_IDS: usize = APP_CALLS + 4 * CALLBACKS.len();
/// u32: where in this table the class ids sorted by name start (a u32 count, then each id): the library's lookups by name.
pub const APP_BY_NAME: usize = APP_LIBRARY_IDS + 4 * LIBRARY_CLASSES.len();
/// i32: the manifest's package, a string object of the image (`Context.getPackageName`).
pub const APP_PACKAGE: usize = APP_BY_NAME + 4;
/// The end of the fixed cells.
/// u32: where in this table the APK's files start (`toka::dex::app_files`: the resource table, res/, assets/, the manifest, META-INF/services): a u32 count, then per file, sorted by path, (its path as UTF-8: i32 from this table, its length u32; its bytes: i32 from this table, its length u32).
pub const APP_FILES: usize = APP_INVOKE_VOID + 4;
/// The end of the fixed cells.
pub const APP_END: usize = APP_FILES + 4;
/// The class table's bytes per class id, and each field's offset in an entry: the superclass id (u32), the vtable (i32 from the class table, 0 for none), the instance size (u32), the array element size (u32, 0 for a non-array), the reference map (i32 from the class table to one bit per 8-byte word past the header, set where the word holds a reference, in u64 words; 0 for none), the flags (u32), the interface table (i32 from the class table, 0 for none), the overrides (i32 from the class table, 0 for none: [count u32][0 u32], then per override (dispatch index u32, the method i32 from the class table), sorted by index; docs/APK.md "Library dispatch"), an array of references' element class id (u32, 0 otherwise), its name as `Class.getName` says it (i32 from the class table to a string object), its class object (i32 from the class table to [the Class id][this class's id]); the rest zero.
pub const CLASS_ENTRY: usize = 1 << 6;
pub const CLASS_SUPER: usize = 0;
pub const CLASS_VTABLE: usize = 4;
pub const CLASS_SIZE: usize = 8;
pub const CLASS_ELEMENT: usize = 12;
pub const CLASS_REFS: usize = 16;
pub const CLASS_FLAGS: usize = 20;
pub const CLASS_ITABLE: usize = 24;
pub const CLASS_OVERRIDES: usize = 28;
pub const CLASS_COMPONENT: usize = 32;
pub const CLASS_NAME: usize = 36;
pub const CLASS_OBJECT: usize = 40;
/// i32 from the class table to the class's fields for reflection (0 for none): [count u32][0 u32], then per field (its name, a string object, i32 from the class table; its type's descriptor, the same; its place u32: an instance field's offset in the object, or a static's slot in the statics area with `FIELD_STATIC` set; its access flags u32).
pub const CLASS_FIELDS: usize = 44;
/// i32 from the class table to the class's constructors (0 for none): [count u32][0 u32], then per constructor (its proto's descriptor, a string object, i32 from the class table; the method, i32 from the class table).
pub const CLASS_CTORS: usize = 48;
/// i32 from the class table to the class's initializer (toka's convention, `() -> thrown`; 0 where it needs none).
pub const CLASS_INIT: usize = 52;
/// A field's place is a static's slot.
pub const FIELD_STATIC: u32 = 1 << 31;
/// A class's flags: an array whose elements are references; a library class (its opaque area the library's to lay out and trace); an interface.
pub const FLAG_REF_ARRAY: u32 = 1 << 0;
pub const FLAG_LIBRARY: u32 = 1 << 1;
pub const FLAG_INTERFACE: u32 = 1 << 2;
