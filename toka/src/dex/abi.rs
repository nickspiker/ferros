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

// ---- the calls the library makes into the app ----

/// The app's overrides the library calls, each by name and proto, in this order (the app table's slots and its trampolines follow it).
pub const CALLBACKS: [&str; 4] = ["onCreate(Landroid/os/Bundle;)V", "onSizeChanged(IIII)V", "onDraw(Landroid/graphics/Canvas;)V", "onTouchEvent(Landroid/view/MotionEvent;)Z"];
pub const ON_CREATE: usize = 0;
pub const ON_SIZE_CHANGED: usize = 1;
pub const ON_DRAW: usize = 2;
pub const ON_TOUCH_EVENT: usize = 3;

/// The library classes the library must know by id: those whose objects it makes itself (a canvas, a motion event, the cap constants), so the objects carry the id the app's code expects, and those whose opaque areas hold references the collector traces (a view, an activity, a list): their class ids in this image, in this order, in the app table.
pub const LIBRARY_CLASSES: [&str; 9] = [
    "Landroid/graphics/Canvas;",
    "Landroid/view/MotionEvent;",
    "Landroid/graphics/Paint$Cap;",
    "Landroid/view/View;",
    "Landroid/app/Activity;",
    "Ljava/util/ArrayList;",
    "Landroid/graphics/Bitmap;",
    "Landroid/graphics/Paint$Style;",
    "Landroid/graphics/Bitmap$Config;",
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

/// The interfaces the library's own classes implement, each with every interface above it (Java's `implements`, flattened): what toka cannot read from a DEX, since the library's classes are not in it; an interface call or an interface type test on such a class finds its interfaces here.
pub const LIBRARY_INTERFACES: [(&str, &[&str]); 3] = [
    ("Ljava/util/ArrayList;", &["Ljava/util/List;", "Ljava/util/Collection;", "Ljava/lang/Iterable;", "Ljava/util/RandomAccess;"]),
    ("Ljava/util/List;", &["Ljava/util/Collection;", "Ljava/lang/Iterable;"]),
    ("Ljava/util/Collection;", &["Ljava/lang/Iterable;"]),
];

/// The library's allocators (docs/APK.md "The collector"), `extern "C" fn(bytes) -> address`, an object's bytes zeroed: `ALLOC` may collect first (called only from a safepoint), `ALLOC_QUIET` never does.
pub const ALLOC: &str = "ferros_android_alloc";
pub const ALLOC_QUIET: &str = "ferros_android_alloc_quiet";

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
/// i32 per callback (`CALLBACKS`' order): `extern "C" fn(method, receiver, a, b, c, d) -> Ret`, the method (an address from the receiver's vtable) called with the receiver and as many of a to d as its proto takes: (its value or 0, the thrown word).
pub const APP_CALLS: usize = 40;
/// u32 per `LIBRARY_CLASSES` entry: its class id here, 0 where the DEX names it not.
pub const APP_LIBRARY_IDS: usize = APP_CALLS + 4 * CALLBACKS.len();
/// i32 per class id, per callback: the vtable slot of the class's override, -1 where it has none (the library's own behaviour runs).
pub const APP_SLOTS: usize = APP_LIBRARY_IDS + 4 * LIBRARY_CLASSES.len();
/// The class table's bytes per class id (classes.rs `CLASS_ENTRY`), and each field's offset in an entry: the superclass id (u32), the vtable (i32 from the class table, 0 for none), the instance size (u32), the array element size (u32, 0 for a non-array), the reference map (i32 from the class table to one bit per 8-byte word past the header, set where the word holds a reference, in u64 words; 0 for none), the flags (u32), the interface table (i32 from the class table, 0 for none).
pub const CLASS_ENTRY: usize = 32;
pub const CLASS_SUPER: usize = 0;
pub const CLASS_VTABLE: usize = 4;
pub const CLASS_SIZE: usize = 8;
pub const CLASS_ELEMENT: usize = 12;
pub const CLASS_REFS: usize = 16;
pub const CLASS_FLAGS: usize = 20;
pub const CLASS_ITABLE: usize = 24;
/// A class's flags: an array whose elements are references; a library class (its opaque area the library's to lay out and trace).
pub const FLAG_REF_ARRAY: u32 = 1 << 0;
pub const FLAG_LIBRARY: u32 = 1 << 1;
