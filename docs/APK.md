# APK: Android apps on ferros's own runtime, Zil (0)

How an APK runs on ferros: compiled on the device by toka (TOKA.md) over a library ferros writes itself, never interpreted, never on a JVM.
The legal reasoning is APK-LEGAL.md: D0 (ferros implements the Android interfaces itself and ships no Google code) and D1 (an APK is compiled on the device at install, sealed to it, never interpreted or distributed).

## Decided (the owner, 2026-11-28)

APKs run on ferros's own runtime: a DEX front end for toka compiles an app's Dalvik bytecode to masked native code at install, over a library of ferros's own, with no JVM.
"C++ on Linux, no thank you ... looks like we write it all. Needs build so let's go for it!"
The first proof of concept is an APK we write ourselves, with the smallest API surface there is, so the whole pipeline is proven before any real app.

## The pathway

- **A DEX front end for toka:** it reads classes.dex (the Dalvik bytecode d8 makes) and lowers it to the same IR toka's WebAssembly reader feeds Cranelift, so the masking, the checker, the seal and the image are toka's as they stand.
- **The library is ferros's own**, compiled by the same front end, in the order apps need it: java.lang's core first (Object, String, the boxes, arrays, exceptions), then java.util, then android.* as apps reach for it.
  A candidate for the core: OpenJDK's java.base or AOSP's libcore, as Java source compiled by the front end like an app's, keeping what ferros's model keeps (no reflection-heavy loading, no threads before toka's threads).
- **Native .so libraries later**, thru a disassemble-and-mask step: the app's own arm64 code, rewritten into the checker's forms as ferros-as does for native kists (SANDBOX.md), then checked and sealed like the rest.
- **Then the rights:** what an app may reach (its grants, each permission asked once per person), and the truthful answers APK-LEGAL.md D2 to D8 require, after the code runs at all.

The steps an install takes: unpack, read the DEX, compile, check, seal, stow; then launch, draw, touch.

## The proof of concept: the scribble pad

toka/tests/apk/pad: plain Java, one `Activity` holding one `View` that draws finger strokes as lines and clears them from a square in the top-right corner.
No resources beyond the manifest, no permissions, no native code, no Kotlin, no Jetpack.
A real app first would drown the pipeline in its libraries: AppCompat, libGDX and WebView each drag thousands of classes behind them, so the first test would be the library, not the pipeline.
The pad references 9 android.* classes and java.util.ArrayList (its SURFACE.md), each a handful of members: the library's first to-do list is a page long.

Building it needs the Android SDK on the developer's machine only, a build tool never shipped and never in the repo: cmdline-tools, build-tools (aapt2, d8, zipalign, apksigner, dexdump) and platforms;android-34 (android.jar, the compile-time stubs), under /mnt/Harbor/ferros-ref/android-sdk on the dev box.
`toka/tests/apk/pad/build.sh` (ANDROID_SDK overrides the path): javac against android.jar, d8 to classes.dex, aapt2 link of the manifest, zipalign, apksigner with a throwaway debug key, into toka/tests/apk/pad/build/ (ignored).

## The measure

`dex-scan <classes.dex|app.apk>` (toka/src/bin/dex-scan.rs): every method and field an app's DEX references and does not define, grouped by the library class that must provide it, with the classes it defines, the array types it names, the virtual methods it adds under a library class (the overrides the library calls), and the totals.
Members are resolved as the compiler resolves them (an inherited member is its library class's: `PadView.invalidate` is `android.view.View.invalidate()V`), so the scan's list is the compiled image's unresolved list, name for name.
On the pad it agrees with SURFACE.md: 11 library classes, 22 methods, 1 field, and `[F`.
Run over the apps the owner uses, it says how far each one is from running, and which members unlock the most apps.

## The runtime model (decided for the first stage, 2026-11-28)

- **The front end:** toka/src/dex: a DEX parser of ferros's own (035 thru 039, the Adler-32 and the SHA-1 checked, every offset and index checked as untrusted), a decoder of every Dalvik format into instructions (an unknown opcode is refused with its value and code unit), the class model, and the compiler to Cranelift IR; `toka --dex <classes.dex|app.apk> [--entry 'Lpkg/Class;.method']`.
- **Registers:** each Dalvik register is a 64-bit variable; ints are held sign-extended, floats as their 32 bits, longs, doubles and references whole.
- **Calls:** every method, the app's and the library's, takes the receiver and its arguments as i64 (ints, longs, references) or f64 (floats, doubles), and returns its value and then a thrown word.
- **Objects** are heap allocations thru `ferros.alloc(bytes) -> i64`, a bump allocator in toka's runtime over a heap on the page after the image, its reserve (`--reserve`, default 2^26 bytes) the zeroed tail; nothing is freed and running out traps; the garbage collector comes later.
- **An object** is a class-id word, then its instance fields, each 8 bytes (ints, floats and references alike for this stage), in class_data's order (d8 sorts fields by name; source order is not in the DEX).
- **A library superclass's fields** come first, as an opaque area whose size the library will declare: 8 words per library class for now (provisional), none for java.lang.Object.
- **Class ids** are the image's own: 0 is no class, then the runtime's well-known classes (Object, Throwable, Exception, RuntimeException, NullPointerException, IndexOutOfBoundsException, ArrayIndexOutOfBoundsException, NegativeArraySizeException, ClassCastException, ArithmeticException, String, Class), then every other reference type the DEX names.
- **The class table** lives in the image's data area: per class its superclass id, its vtable's offset, its instance size and its array element size.
- **Virtual calls** go thru the receiver's vtable, each slot a method's offset from the table, the slot resolved when compiling by walking the class's chain; an app override of a library method takes a new slot.
- **Interface calls** are refused in this stage (interface tables come with invoke-interface), as are type tests against interfaces, library classes and arrays of references.
- **Static fields** live in the data area, 8 bytes each, their initial numbers from static_values; a string or class constant there needs `<clinit>` and is refused for now; the entry runs every `<clinit>` in class_defs order before the named method (Java runs them lazily: a later stage).
- **Strings:** a `const-string` is a reference to an object in the data area: the String class id, a length word, the UTF-16 code units.
- **Arrays:** a class-id word (one id per array type), a length word, then the elements at their natural size (1, 2, 4 or 8 bytes); `aget` and `aput` check the index against the length and throw ArrayIndexOutOfBoundsException (the index is the app's, and Java's semantics demand the exception); `new-array` of a negative size throws NegativeArraySizeException.
- **Exceptions:** every compiled method returns a thrown word, 0 for a normal return; each call site tests it and goes to the handler of the try range it is in (its catches matched in order by a walk of the class table, then its catch-all), else returns it upward; `throw` sets it; a null receiver, array or monitor throws a NullPointerException, a failed cast a ClassCastException, an int or long division by zero an ArithmeticException, each an object of its well-known class.
- **Java's arithmetic, exactly:** MIN / -1 is MIN (Cranelift's trap avoided), float to int saturates with NaN to 0, shifts take the amount modulo the width; a floating remainder is refused until the runtime has an exact fmod.
- **Monitors:** one thread per image today, so `monitor-enter` and `monitor-exit` keep only their null check.
- **The library** is calls by name: a method of a class the DEX does not define compiles to an import named by its descriptor (`android.graphics.Canvas.drawLine(FFFFLandroid/graphics/Paint;)V`), a library static field read to a getter import (`android.graphics.Paint$Cap.ROUND:Landroid/graphics/Paint$Cap;`); a super constructor is an import like any other.
  An import is called in AAPCS64, not toka's tail convention, so the library is plain Rust (stage 1, "The library" below); where no library defines it, it is bound to one `brk #1` stub and listed in the image's unresolved list; a virtual call of a library method that the app also overrides is refused (reaching both needs the library's dispatch), as are library instance fields and library static writes.
- **The entry:** `--entry 'Lpkg/Class;.method'` names a static method of type `()V` or `(JJJ)V` (the grants offset, the input's offset and length); without one the image is a library image (word 0 `brk #0`), as the pad's is: an activity is launched by the library, which calls its `onCreate`.

## The library (stage 1, 2026-11-28)

The owner, 2026-11-28: the library is a Rust crate built once into a masked image that toka links into every app's image at install, each app carrying its own copy under its seal; the host loop is the library's own entry ("that sounds solid for the DEX for the crate"); sharing its code between apps comes later; the collector stays a stop-the-world mark-sweep in the app's arc, later, and stage 1 keeps the bump allocator.

- **Where it lives:** crates/android (`ferros_android`), `no_std` with `alloc`, built masked like a payload: `tools/ferros-masked-build.sh crates/android android --entry ferros_android_main` (the script takes a crate path with a slash and an entry symbol since stage 1) leaves `android.elf` and `android.bin` under target/masked/android.
  Its lib holds the members and the host loop (the pure pieces host-tested: `cargo test -p ferros_android --lib`); its bin is the masked image: the exports, the heap (ferros_heap's `ArcHeap`, past the app's Java heap, growing), the panic handler, and `ferros_android_main`; on the host the bin is an empty program.
  Its linker script (crates/android/payload.ld) is a payload's with `ENTRY(ferros_android_main)` and every export kept.
- **The mangling,** one function in one file, toka/src/dex/abi.rs, which toka uses as `toka::dex::abi` and the crate includes by path (its build.rs for the names, its runtime for the app table), so the two cannot drift: `symbol(descriptor)` is `ferros_java_` and then each byte of the descriptor, a letter or digit as it stands and any other byte (`_` too) as `_` and two hex digits.
  `android.graphics.Color.rgb(III)I` is `ferros_java_android_2Egraphics_2EColor_2Ergb_28III_29I`: a C identifier, readable enough to find in a symbol table, and reversible (`descriptor`), since `_` always opens an escape; chosen over a BLAKE3 of the descriptor because a hash is neither readable nor reversible and the names are short.
  build.rs holds the crate's member table (descriptor, static or not, the Rust function) and generates each export, its C signature read from the descriptor as toka's compiler reads it.
- **The calls,** both ways: an app calls a member in AAPCS64 (dex/compile.rs `library_signature`): the receiver and each argument an i64 (ints held sign-extended, booleans 0 or 1, references their addresses) or an f64 (a float, promoted), and back the thrown word alone (void) or the value's 64 bits and the thrown word in x0 and x1 (Rust's `#[repr(C)] Ret { value: i64, thrown: i64 }`, or `RetF { value: f64, thrown: i64 }`, which AAPCS64 returns in the same two registers, the f64's bits in x0).
  The library calls the app thru toka's trampolines (AAPCS64 in, toka's tail convention out), since Rust cannot call the tail convention.
- **Objects the library lays out:** each library class's 8 opaque words (classes.rs `LIBRARY_AREA`): an ArrayList's word 0 a pointer to a Rust `Vec<i64>` (leaked: nothing is freed before the collector), a Paint's colour, anti-alias, stroke width and cap, a View's context and its invalidated flag, an Activity's content view, a MotionEvent's action, x and y, a Canvas's pointer to the frame's record.
  The objects the library makes itself (the canvas, the motion event, the round cap, the exceptions it throws) live in its own heap, with the class ids the app table gives.
- **The canvas:** Android's is painter's order, ferros composes front to back thru fluor's `under` only, so the canvas records each call and the host renders the record from its last call to its first, each composed under what is already there (the same picture: a stack of source-over layers read front to back), then the window's ground under all of it, so every frame is opaque.
  A line is fluor's rotated rect (`draw_rect_rotated`) and, with the round cap, a circle at each end (`draw_circle`); a rect is `draw_rect`; `drawColor` is `under_chunk_const` over the frame; fluor's shapes are always anti-aliased (`setAntiAlias` is kept, and changes nothing yet).
  A colour is Android's ARGB int, its RGB taken as a VSF RGB code at gamma 2, as every display op's colour and the theme table's are, thru ferros_fluor's `ink` path (fluor::theme `from_gamma2`, `vsf`, `fmt`, `dark`), its alpha kept.
- **The host loop** (crates/android/src/host.rs), ferros_fluor's run loop in what a masked no_std process reaches (ferros_fluor is std, and fluor's ferros host writes its surface by pointer, which the mask forbids): `relocate`, the heap, the app table read; the panel's size (display op 5), the surface thru its handle (slot 3), the touch range (touch op 2); the launcher activity made (its constructor run), `onCreate(null)`, its content view taken, `onSizeChanged(w, h, 0, 0)` once; then each pass: after an `invalidate` (and for the first frame) `onDraw` on the canvas, the record rendered into a frame in the arc, written to the surface thru the handle and shown (op 22, fluor's G2T16 pixels, opaque); then the touch server's contacts (op 0 with its `WAIT` byte, the doorbell: held by the server until a contact event lands, so the pad sits in that call between touches and costs nothing; owner, 2026-11-28), the first finger down on this window (display op 27) passed as a MotionEvent (DOWN, MOVE, UP) to the view's `onTouchEvent`. A touch server from before the doorbell is no pairing this client supports: the touch server is stowed first.
  Each callback runs the override the receiver's class has (its vtable at the slot the app table names), or the library's own (nothing, for these four); an exception no handler caught ends the process with a line on the console.
  Not yet: a second finger, being put behind and brought back (display op 62), the keyboard, the safe area; and the touches are read each pass, as fluor's host reads them, since the touch server has no doorbell.
- **The app table** toka emits (`DATA_APP`; abi.rs `APP_*`, little-endian, each offset from the table): the launcher activity's class id; the class count; the class table; the Java heap's first byte and its reserve (the library's heap starts past it); the trampoline that makes the activity (`() -> (object, thrown)`); one trampoline per callback (`(method, receiver, a, b, c, d) -> (value, thrown)`, in `CALLBACKS`' order: `onCreate(Bundle)`, `onSizeChanged(IIII)`, `onDraw(Canvas)`, `onTouchEvent(MotionEvent)Z`); the class ids of the library classes the library makes objects of (Canvas, MotionEvent, Paint$Cap); and per class id, per callback, the vtable slot of the class's override, or -1.
  The launcher is the one class of the DEX whose chain reaches `android.app.Activity` (the manifest's MAIN/LAUNCHER is not read yet), or the one `--activity` names; it needs a constructor taking nothing.
- **The link:** `toka --dex <apk|dex> --with <android.elf> [--activity 'Lpkg/Class;'] -o <image> [--text-len-out <file>]` (`--with`, since toka's `--lib` already means a WebAssembly library image).
  toka reads the ELF with a reader of its own (toka/src/elf.rs: the section headers and the symbol table, every offset checked): one executable section, `.text` at 0, every other allocated section on a later page, the image those sections laid at their addresses (`.bss` as zeros).
  The library is placed whole: its text after toka's code on a page of its own (inside the checked span, so the kernel's checker covers it at stow), its data at the same distance past it as its own link put it, toka's data after that, then the Java heap; every ADRP in it lands as it did, and its own relocations run at its start (ferros_sys `relocate`, from its `__image_start`).
  Each import's call is bound to the library's symbol of its descriptor; the image's entry runs every `<clinit>`, then `ferros_android_main(grants, input, input_len, app table)`; the header says the heap grows (bit 0 at offset 4, the ceiling 2^47 at 48, ferros_sys `HEAP_DEVICE`), so the library's allocations grow the arc as they need.
- **What the pad needs:** SURFACE.md's 23 members (22 methods and the round cap's getter), and `java.lang.Object.<init>` besides: 24 exports.

## The pad as a kist

toka/tests/apk/pad/kist.sh: the library built masked (or `--no-build`), toka in release, the link above, then `ferros-bridge capsule <image> build/pad.capsule.vsf --masked --text-len N --kist "Scribble pad" --option 9217af7b72d42f0aa495669e34d6cdb87b116e96201e578334bc84023d134322 --version 0`, the option blake3("ferros apk pad"), signed with the ferros project key (the bridge's default); it prints the `ferros send` command and sends nothing.
The pad asks for nothing: its grants are the implicit set's (1 display, 2 touch, 3 surface).
It is stowed as any masked kist is: `ferros send` offers the capsule, the device's stower checks it and its checker runs over the masked text, and the person attested there says Stow or Cancel (KISTS.md "Stowing").
toka runs on the developer's machine today: compiling the APK at stow, on the device, from the APK the person chose, is a later stage (trust model A: the device compiles everything it runs).

## Status

- **2026-11-28:** the pad builds on the host (classes.dex A#3172 bytes, pad.apk A#8608, signed with scheme v2 and v3), and its surface is listed.
- **2026-11-28, the DEX front end's first stage, on the host:** the parser, `dex-scan` and the compiler; the pad's two classes (seven methods) compile to a masked image the checker passes in ring, fixed and BTI mode (ring: 12 functions, A#3828 bytes of code, A#922 instructions, 0 refused), its 23 unresolved library members SURFACE.md's, name for name.
  Nothing runs on a device yet: the library's classes are not written, and nothing collects garbage.
- **2026-11-28, the library's first stage, on the host:** crates/android, the pad's 23 members and `Object.<init>`, built masked (A#38144 bytes of text, 0 refused), and its host loop; toka links the pad against it (`--with`): 20 functions, A#46336 bytes of code (A#8192 of toka's own code and its padding to the library's page, the rest the library's), the checker's 0 refused in ring mode, no member unresolved, a 72 KiB image; toka/tests/apk/pad/kist.sh signs it into a kist capsule.
  The pad alone (no `--with`) now compiles to A#3972 bytes of code where stage 0's was A#3828: its library calls are AAPCS64, whose arguments start at x0 where the tail convention's start at x2.
  Nothing has run on a device yet.
- **Then:** the pad stowed, launched, drawn and touched on the Pro; then the collector, interface dispatch, java.lang's core.

## Open for the owner

- The core's source: OpenJDK's java.base, AOSP's libcore, or written from scratch against the Java API (D0's reimplementation).
- Where the library lives: decided for now (2026-11-28), a copy in each app's image; one shared copy in an executable mirror (TOKA.md "shared code", not built yet) later.
- How a View draws: thru fluor into the app's own surface (stage 1); still open, a window that is not the whole panel, and the display's events (behind, the keyboard, the safe area) in a masked no_std process.
- Garbage collection: Java needs one, and toka refuses WebAssembly's; a collector of ferros's own over the arc, or reference counting compiled in.
