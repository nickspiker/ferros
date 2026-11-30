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
- **Objects** are heap allocations thru `ferros.alloc(bytes) -> i64`: in an app linked with the library, the library's collector ("The collector" below); in a DEX image alone (`--entry`), a bump allocator in toka's runtime over a heap on the page after the image, its reserve (`--reserve`, default 2^26 bytes) the zeroed tail, nothing freed and running out a trap.
- **An object** is a class-id word, then its instance fields, each 8 bytes (ints, floats and references alike for this stage), in class_data's order (d8 sorts fields by name; source order is not in the DEX).
- **A library superclass's fields** come first, as an opaque area whose size the library will declare: 8 words per library class for now (provisional), none for java.lang.Object.
- **Class ids** are the image's own: 0 is no class, then the runtime's well-known classes (Object, Throwable, Exception, RuntimeException, NullPointerException, IndexOutOfBoundsException, ArrayIndexOutOfBoundsException, NegativeArraySizeException, ClassCastException, ArithmeticException, String, Class), then every other reference type the DEX names.
- **The class table** lives in the image's data area: per class (32 bytes, dex/abi.rs `CLASS_*`) its superclass id, its vtable's offset, its instance size, its array element size, its reference map (the collector's), its flags (an array of references, a library class) and its interface table's offset.
- **Virtual calls** go thru the receiver's vtable, each slot a method's offset from the table, the slot resolved when compiling by walking the class's chain; an app override of a library method takes a new slot.
- **Interface calls** go thru the receiver's class's interface table ("Interfaces" below); a type test is one runtime function, `instance_of(class id, wanted)`: up the superclass chain (the platform's included, "The platform's shape"), an interface by the class's interface table, an array of references by its element class (Java's covariant arrays).
- **Static fields** live in the data area, 8 bytes each, their initial numbers from static_values; a string or class object there is an object of the image, which the entry stores in its slot before anything runs (Java's preparation does the same before any code can read it); every `<clinit>` runs at its class's first use ("Class initialisation").
- **Strings:** a `const-string` is a reference to an object in the data area: the String class id, a length word, the UTF-16 code units.
- **Arrays:** a class-id word (one id per array type), a length word, then the elements at their natural size (1, 2, 4 or 8 bytes); `aget` and `aput` check the index against the length and throw ArrayIndexOutOfBoundsException (the index is the app's, and Java's semantics demand the exception); `new-array` of a negative size throws NegativeArraySizeException.
- **Exceptions:** every compiled method returns a thrown word, 0 for a normal return; each call site tests it and goes to the handler of the try range it is in (its catches matched in order by a walk of the class table, then its catch-all), else returns it upward; `throw` sets it; a null receiver, array or monitor throws a NullPointerException, a failed cast a ClassCastException, an int or long division by zero an ArithmeticException, each an object of its well-known class.
- **Java's arithmetic, exactly:** MIN / -1 is MIN (Cranelift's trap avoided), float to int saturates with NaN to 0, shifts take the amount modulo the width; a floating remainder is the library's `fmod` (exact: the remainder of two floats is a float), so a DEX image alone refuses one.
- **Monitors:** one thread per image today, so `monitor-enter` and `monitor-exit` keep only their null check.
- **The library** is calls by name: a method of a class the DEX does not define compiles to an import named by its descriptor (`android.graphics.Canvas.drawLine(FFFFLandroid/graphics/Paint;)V`), a library static field read to a getter import (`android.graphics.Paint$Cap.ROUND:Landroid/graphics/Paint$Cap;`); a super constructor is an import like any other.
  An import is called in AAPCS64, not toka's tail convention, so the library is plain Rust (stage 1, "The library" below); a member the library defines under a platform class above the one named is bound to it (`android.widget.FrameLayout.setVisibility(I)V` to View's: toka walks the platform's shape); where none is defined, a DEX image alone binds it to one `brk #1` stub, and an app linked with the library to a stub of its own that names it ("Missing members"); either way it is listed in the image's unresolved list.
  A virtual call of a library method that an app class overrides goes thru the library dispatch ("Library dispatch"); a library field is its accessors ("Library fields").
- **The entry:** `--entry 'Lpkg/Class;.method'` names a static method of type `()V` or `(JJJ)V` (the grants offset, the input's offset and length), run after its class's initializer; without one the image is a library image (word 0 `brk #0`), as the pad's is: an activity is launched by the library, which calls its `onCreate`.
- **Multidex:** an APK's DEX files are merged into one program (merge.rs) and compiled as one: every index an instruction carries is taken to the merged tables as it is decoded (`Dex::decode_code`), so everything after reads one program.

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
  A colour is Android's ARGB int, its RGB sRGB codes (the owner, 2026-11-28: "assume sRGB"), converted once where it comes in (`Paint.setColor`, `Canvas.drawColor`, `Bitmap.setPixel`), never per pixel drawn: thru vsf's colorimetric path, the one the icon tools and ferros_kept::icon take (each code to sRGB's linear light, `SRGB2VSF_RGB` to VSF RGB linear, VSF's g2t code), then the palette's way to the buffer (fluor::theme `vsf`, `fmt`, `dark`), its alpha kept; sRGB's white lands at g2t 189, 196, 199, a little off VSF's grey, as its D65 white is not VSF's (until 2026-11-29 the codes were taken as VSF RGB at gamma 2).
- **The host loop** (crates/android/src/host.rs), ferros_fluor's run loop in what a masked no_std process reaches (ferros_fluor is std, and fluor's ferros host writes its surface by pointer, which the mask forbids): `relocate`, the heap, the app table read; the panel's size (display op 5), the surface thru its handle (slot 3), the touch range (touch op 2); the launcher activity made (its constructor run), `onCreate(null)`, its content view taken, `onSizeChanged(w, h, 0, 0)` once; then each pass: after an `invalidate` (and for the first frame) `onDraw` on the canvas, the record rendered into a frame in the arc, written to the surface thru the handle and shown (op 22, fluor's G2T16 pixels, opaque); then the touch server's contacts (op 0 with its `WAIT` byte, the doorbell: held by the server until a contact event lands, so the pad sits in that call between touches and costs nothing; owner, 2026-11-28), the first finger down on this window (display op 27) passed as a MotionEvent (DOWN, MOVE, UP) to the view's `onTouchEvent`. A touch server from before the doorbell is no pairing this client supports: the touch server is stowed first.
  Each callback runs the override the receiver's class has (its vtable at the slot the app table names), or the library's own (nothing, for these four); an exception no handler caught ends the process with a line on the console.
  Not yet: a second finger, being put behind and brought back (display op 62), the keyboard, the safe area; and the touches are read each pass, as fluor's host reads them, since the touch server has no doorbell.
- **The app table** toka emits (`DATA_APP`; abi.rs `APP_*`, little-endian, each offset from the table): the launcher activity's class id; the class count; the class table; the Java heap's first byte and its reserve (the library's heap starts past it); the trampoline that makes the activity (`() -> (object, thrown)`); one trampoline per callback (`(method, receiver, a, b, c, d) -> (value, thrown)`, in `CALLBACKS`' order: `onCreate(Bundle)`, `onSizeChanged(IIII)`, `onDraw(Canvas)`, `onTouchEvent(MotionEvent)Z`); the class ids of the library classes the library makes objects of or traces (abi.rs `LIBRARY_CLASSES`); the application class and its maker (`APP_NEW_APPLICATION`, 0 for none); the class ids sorted by name (the library's `Class.forName` and its own lookups); the manifest's package as a string; a class's callbacks are its overrides in the class table ("Library dispatch").
  The launcher is the manifest's (its MAIN/LAUNCHER activity, an activity-alias's target where it is one), or the one `--activity` names, or the one class of the DEX whose chain reaches `android.app.Activity`; the application is the manifest's `android:name` on `application`; each needs a constructor taking nothing.
- **The link:** `toka --dex <apk|dex> --with <android.elf> [--activity 'Lpkg/Class;'] -o <image> [--text-len-out <file>]` (`--with`, since toka's `--lib` already means a WebAssembly library image).
  toka reads the ELF with a reader of its own (toka/src/elf.rs: the section headers and the symbol table, every offset checked): one executable section, `.text` at 0, every other allocated section on a later page, the image those sections laid at their addresses (`.bss` as zeros).
  The library is placed whole: its text after toka's code on a page of its own (inside the checked span, so the kernel's checker covers it at stow), its data at the same distance past it as its own link put it, toka's data after that, then the Java heap; every ADRP in it lands as it did, and its own relocations run at its start (ferros_sys `relocate`, from its `__image_start`).
  Each import's call is bound to the library's symbol of its descriptor; the image's entry runs every `<clinit>`, then `ferros_android_main(grants, input, input_len, app table)`; the header says the heap grows (bit 0 at offset 4, the ceiling 2^47 at 48, ferros_sys `HEAP_DEVICE`), so the library's allocations grow the arc as they need.
- **What the pad needs:** SURFACE.md's 23 members (22 methods and the round cap's getter), and `java.lang.Object.<init>` besides: 24 exports.

## The collector (stage 3, designed 2026-11-29)

The smallest honest collector for toka's compiled Java: stop the world, mark and sweep, nothing ever moved, in the app's own arc (the owner, 2026-11-28: "a stop-the-world mark-sweep in the app's arc").
Cranelift gives no stack maps, so the compiled code keeps a shadow stack of its references itself.

- **Where it lives:** crates/android/src/gc.rs, in the library, so every app carries it under its seal like the rest of the library; toka's `ferros.alloc` in an app linked with the library is a call to the library's `ferros_android_alloc(bytes) -> address` (AAPCS64), and a DEX image without the library (`--entry`, the host tests) keeps toka's bump allocator.
  The Java heap then no longer needs toka's 2^26-byte reserve: an app image declares no zeroed tail, and the library's own heap (ferros_heap's ArcHeap, growing the arc) starts past the image.
- **The heap:** pages of 2^16 bytes taken from the library's heap as they are needed, each page one size class (powers of two, 16 to 2^13 bytes); an object over 2^13 bytes is a chunk of its own.
  The chunks are kept sorted by address, so "is this word an object of the heap" is a binary search, then the slot's start (its offset a multiple of the page's slot size) and a nonzero header.
  Each size class has a free list threaded thru its free slots (word 0 zero marks a free slot, word 1 the next); allocation pops a slot and zeroes it, as Java's fields start.
- **No ceiling** (docs/NO-CEILINGS.md): an allocation that finds its free list empty runs a collection first if the heap holds at least the trigger, then takes a new page if the collection left the class none; the trigger after each collection is twice the bytes still live, and 2^16 bytes (one page) before the first, a tuning knob, never a limit.
  Running out of arc is the library heap's refusal (the process ends with its line), never a guessed constant.
  A page the sweep finds empty goes back to the library's heap; a dead large chunk goes back at once.
- **The header:** word 0 is the class id in its low 32 bits and the mark bit at bit 32, set only during a collection and cleared by its sweep, so outside one the word is the class id as before; compiled code reads the id with a 32-bit load (virtual dispatch, `instance_of`).
- **Objects are scanned exactly:** toka emits per class a reference map in the class table (one bit per 8-byte word past the header, set where the field's type is a reference), and a flag on the array types whose elements are references; a library class's opaque area is the library's to trace (a View's context, an Activity's content view, an ArrayList's elements, which live in its Rust `Vec`), found by walking the class's chain to the first library class the app table names.
  A dead object of a library class is finalised as it is swept (an ArrayList's `Vec` freed: the leak of stage 1 closed).
- **The roots:**
  - **The shadow stack.** Each compiled method with registers that ever hold a reference keeps a frame on its machine stack (a Cranelift stack slot): the previous frame, its slot count, one slot per such register; on entry it links the frame into the app's top cell (`DATA_SHADOW_TOP`, named by the app table) and zeroes the slots, and before every return (the normal one and the thrown word's) it unlinks it.
    The frame is written thru (2026-11-29, was every slot at every safepoint): each write of a slotted register writes its slot, the value where the write leaves a reference (or the null constant, or a `new String` mark), else 0, and the entry writes the parameters'; so at every safepoint (each call that can allocate: `alloc`, an app method, a library member, a library static's getter, a class's initializer) each slot is its register's reference or 0 with nothing stored there.
    Measured on Keep: the safepoint stores were most of the 27% of its instructions that store to the stack; written thru, its code went from A#157 MB to A#96.6 MB.
    Which registers hold references where is a dataflow over the method's instructions (toka/src/dex/refs.rs): a register's kind at each instruction, a reference, the zero constant, a primitive, or a conflict of the two (the verifier's own lattice, merged at branch targets and, for a try range, into its handler at each instruction that can throw); a register a use needs as a reference (a receiver, an object or array operand, a reference argument, a stored reference, `return-object`, `throw`) that holds a primitive or a conflict there refuses the method, so no primitive ever reaches the heap as a reference.
    The invariant, provable from the rules: a collection runs only inside `alloc`, `alloc` is called only from a safepoint, and at a safepoint every register that holds a reference is in its frame's slot (its last write wrote it), while a frame's other slots are 0; every reference a compiled method holds is in a Dalvik register at its safepoints (the move-result and caught-exception values are moved into registers before any call can follow), so every live reference of every compiled frame is in the shadow stack when the collector reads it, and nothing else is.
    The exceptions the runtime raises itself (a null receiver, an index out of bounds) are allocated by `ferros_android_alloc_quiet`, which never collects (it takes a new page instead), so their shared raise blocks need no safepoint.
  - **The statics:** the app table names the statics area and the slots of its reference-typed fields.
  - **The host's handles:** the activity, its content view, the canvas and the motion event the host keeps (`gc::root`); a library member that holds a new object across a second allocation roots it the same way.
- **Marking** is an explicit stack (a Rust `Vec`, reused), never recursion; a word that is not an object of the heap (a string constant, a class object, a library static, null) is passed over.
- **Measured:** each collection says on the console how many bytes and objects stayed live, how many bytes it freed, the heap's size and its time.

## The present's damage (2026-11-29)

The view says what changed: `invalidate()` the whole view, `invalidate(Rect)` and `invalidate(int, int, int, int)` a box, the boxes since the last draw joined into one (crates/android/src/view.rs `Dirty`).
The host draws only that box: `onDraw` records every call as before, the replay (canvas.rs `render_box`) skips each call whose bounds miss the box and draws the rest moved by the box's corner into a buffer of the box's size alone, the ground under it, the box's rows go thru the handle (`Handle::write_words` a row at a time, the box's left edge and width even so each row takes the q-register run), and the show (op 22's damage form, `window::show_full`'s `changed`) names the box.
There is no frame of the whole panel any more: the surface keeps every pixel it was given, the first frame is the whole view, the ground painted once.
A box is a cut of the whole picture, pixel for pixel (the host test `a_box_is_the_frame_cut_to_it`, every kind of call); the box is the app's ints, so it is cut to the panel (the WHY at `present_box`).
The pad invalidates each stroke's box, its segment's ends out by half the stroke's width and two pixels, with one `Rect` it keeps; a clear is the whole view.
The present line says the box: `android: present N: replay A# us, write A# us, ops A#, box A#W x A#H`.

## Interfaces (stage 4, 2026-11-29)

- **Which types are interfaces:** an app interface, or a library type the DEX uses as one (an `invoke-interface` names a method of it, an app class implements it, or dex/abi.rs `LIBRARY_INTERFACES` lists it: what the library's own classes implement, which toka cannot read from a DEX, ArrayList's List, Collection, Iterable and RandomAccess today).
- **Selectors:** every method reference whose class is an interface, by name and proto; an interface's selectors are its table's slots.
- **A class's interfaces:** its own, the interfaces above them, and its superclasses', flattened (classes.rs `implements`).
- **The interface table** of a class that implements any: [count u32][0 u32], one (interface id, table offset) pair per interface, then each pair's table, one cell per selector, an offset from the class table to the method, as a vtable's: the first app class up the chain that defines the method, else the first library class's member of that name (thru a thunk from toka's convention to the library's, `RUNTIME_THUNK`), else an app interface's default method, else the unresolved stub (Java's AbstractMethodError).
- **The call:** `itable_find(receiver, interface)`, a runtime function of toka's, walks the pairs; no pair raises IncompatibleClassChangeError (a well-known class now, under Throwable), else the slot's method is called in toka's convention.
- **Type tests** against an interface are `itable_find` found or not.
- **Miranda slots:** an abstract class that implements an interface gets a vtable slot for each of the interface's methods it neither defines nor inherits, so its own virtual call of one is a vtable call and its subclasses fill the slot.


Not ported: the stylus (its tilt, button, palm rejection), a dot deepening while a finger holds still (a stamp every frame: the host has no frame clock it may wait on, and no timers), and a key clearing the picture (the host has no keys yet).
Its sizes are the span's fractions (the original's pixels on its tablet), its colours the original's three-phase hues, their codes the original's square roots taken as sRGB; a fast finger's dots are filled in half a radius apart (the original has the touch history and its per-frame stamps for that).
What the library grew for it (crates/android): bitmaps (bitmap.rs: `createBitmap`, `setPixel`, fluor's 16-bit premultiplied pixels in a buffer the collector frees with the bitmap, its bytes counted toward the trigger); a canvas on a bitmap that draws each call at once in front of what the bitmap holds (canvas.rs `draw_into`: the call alone into its box, the bitmap's pixels under it by `flatten_premult`); circles filled and stroked (a ring), stroked rects, a bitmap drawn at a point and stretched (nearest, or bilinear on the premultiplied fields with a filtering paint, clamped to the source's edge); `Paint(int)` and `Paint.Style`; `Color.argb`; every finger in a `MotionEvent` (the host gives each the lowest free pointer id, POINTER_DOWN and POINTER_UP with their index, the controller's pressure byte over 255); `Math`'s sqrt, cos, sin, atan2, min and max; `java.util.Random`, Java's generator bit for bit, seeded from the timer.
No text was needed, so no String, StringBuilder or Integer parsing yet.

## The platform's shape (2026-11-29)

An app's DEX names the platform's classes and never says what they extend; Keep's views extend FrameLayout and its code tests `instanceof ViewGroup`.
toka/src/dex/platform.txt is the shape: per public class of the SDK's android.jar (android-34, a developer's build tool never shipped; the file holds names only, the API's shape that D0 implements), its superclass, its interfaces, and for an interface its abstract methods (A#5716 classes, A#578 KB), written by `platform-gen <android.jar> <out>` (toka/src/bin/platform-gen.rs, a class file's header and constant pool read, nothing of its code).
A library class's superclass in the class model is its nearest platform ancestor the DEX names (Object for a class the public API has not), its interfaces every one the DEX names above it, so the class table answers every type test the DEX can write as Java would; a well-known class takes the platform's chain too (IncompatibleClassChangeError is a LinkageError and an Error where the DEX names those).
Methods are compared by selector, a name and a proto as one id (`Model::method_sel`), never by building their text again: at Keep's size the text comparisons were the cost.

## Class initialisation (2026-11-29)

Every class with a `<clinit>`, or with an app superclass that has one, has an initializer function (compile.rs `init_function`) and a state byte (`DATA_INIT`, one per class id): while 0 it sets it to 1, runs the superclass's initializer, then the `<clinit>`.
toka calls it, after a safepoint, before each first use Java names: `new-instance`, `invoke-static`, `sget`, `sput` of a class (a static field's class is the one that defines it), and before the host makes the application or the activity; never from the class's own methods or a subclass's (whose initialisation began after its superclasses').
The byte is set before the `<clinit>` runs, so a use from inside its own initialisation, or a cycle of classes, sees it begun, as Java's recursive request does on one thread.
A `<clinit>` that throws leaves the byte set and passes its exception up; Java wraps it in an ExceptionInInitializerError and refuses every later use (not kept yet).

## Library dispatch (2026-11-29)

A virtual call of a library member may land on an app class that overrides it (`toString` on an object of the app's, `onMeasure` on an app view, `getResources` on AppCompatActivity): reaching both needs the class's override found at run time.
The dispatch's selectors (`Model::dispatch`): abi.rs `CALLBACKS` first, then every selector that both a virtual call of a library member and an app virtual method have; a selector's place there is its dispatch index.
Each class's override list in the class table (`CLASS_OVERRIDES`): its vtable's methods that have a dispatch index, as (index, method) pairs sorted by index.
Such a call is `override_find(receiver, index)` (a halving search; a library object's class has no list) and then the app's method in toka's convention where it found one, else the library's member in AAPCS64; `invoke-super` and `invoke-direct` call the member alone.
The library calls the app the same way (object.rs `call`, `CALLBACKS`' trampolines): the host's lifecycle, a view's drawing and touches, and `toString`, `hashCode`, `equals` where a library member needs the app's.

## Library fields (2026-11-29)

A library class's field is the library's to lay out, so toka compiles it to accessors: `iget` to the getter `Class.name:Type` (the receiver in, the value and the thrown word back), `iput` to the setter `Class.name:Type=` (the receiver and the value in, the thrown word back), `sget` and `sput` of a library static the same without the receiver.

## Strings made by constructors (2026-11-29)

A string has no fixed size, so `new String(...)` makes nothing at `new-instance`: the register holds a mark (an odd word, never an object's address, which the collector passes over), and the constructor's call is the library's factory `java.lang.String.<init>(...)Ljava/lang/String;`, its string put in every register that holds the mark there, as ART's own compiler does (the verifier lets the uninitialised reference be copied before its constructor runs).

## Native methods (2026-11-29)

A native method compiles to code that throws UnsatisfiedLinkError (a well-known class now), as Android throws for a native method no loaded library defines: Keep's A#85 are its ink engine, AndroidX's surfaces and graphics paths, and Primes' crash handler, none on the launch path, which run without them until a note is drawn.

## One exit per method (2026-11-29)

Every `return`, and the return of a thrown word, jumps to one exit block that unlinks the shadow frame and returns: one masked epilogue per method where there was one per return (Keep's code A#171.4 MB to A#157.1 MB).

## Far calls (2026-11-29)

BL reaches ±2^27 bytes, and Keep's text was A#171 MB before the two cuts above (A#96.6 MB after, inside the reach): toka compiles the methods with near calls, measures the text (the methods' code and the library's), and where it passes 2^27 compiles them again with each call thru its address (the fork's ADRP and ADD, ±2^32 bytes, then `blr`), which the checker already accepts for virtual calls.

## Missing members (2026-11-29)

In an app linked with the library, each member the library lacks is a stub of its own (compile.rs `missing_function`) that hands the library its name; the library says `android: not in the library: <member>` and the Java stack on the console and ends the process (exit 8).
The Java stack: each shadow-stack frame's count word carries its method's index above bit 32 (abi.rs `FRAME_METHOD_SHIFT`), which `dex-scan --methods` lists; a method with no reference register keeps no frame and is not in it.
An uncaught exception is said with its class's name (the class table names every class now, `CLASS_NAME`) and its message.

## The launch path (2026-11-29)

toka/src/dex/reach.rs walks an app's code from the platform's first calls (rapid type analysis, phase by phase: the Application made and its base attached, the manifest's content providers in its order, the Application's `onCreate`, then the launcher activity's lifecycle), listing the platform members it reaches in first-reach order with the chain of calls to each; `dex-scan --launch` prints it, toka/tests/apk/keep-launch.md is Keep's.
It overshoots and never undershoots: an override of a platform method on a class made is taken as reached, and so is a class a string constant or class literal on the path names.

## The launch (2026-11-29)

The host launches as Android's ActivityThread does: a base context (an object of class Context, ContextImpl's place), the manifest's application (made thru its trampoline after its class initialises; the platform's own Application where the manifest names none), its base attached (`attachBaseContext`: the app's override, else the library's), the manifest's content providers, its `onCreate`; then the launcher activity (made, given its application, its base attached, `onCreate(null)`, `onStart`, `onPostCreate`, `onResume`, `onPostResume`), each step followed by the application's registered `ActivityLifecycleCallbacks`, and the message queue pumped after each phase.
The console says `android: the application is created` and `android: the activity is resumed` as it passes each.
Not yet: the manifest's `appComponentFactory` (Keep names AndroidX's), which Android makes the application and the activities through.

The content providers (crates/android/src/providers.rs) are made between the application's `attachBaseContext` and its `onCreate`, in the manifest's order, as `handleBindApplication` makes them: each enabled `<provider>` thru its constructor taking nothing, then `attachInfo(Context, ProviderInfo)` (the app's override first; the library's keeps the context and the authority and calls the provider's `onCreate()Z`); the console says `android: provider <class> made`.
Its ProviderInfo carries its class, its authority, the package and its `<meta-data>` as a Bundle (a value as a string, a resource as its id), and `PackageManager.getProviderInfo(ComponentName, flags)` answers the same from the manifest: AndroidX's InitializationProvider reads its initializers there.
Keep has eight: FirebaseInitProvider, KeepProviderImpl, AndroidX's InitializationProvider, BubbleFileProvider, KeepSliceProvider, GenerativeAiFileProvider, GnpFileProvider and ProcessLifecycleOwnerInitializer; queries thru a ContentResolver still find none of them ("Services").

## The message queue (2026-11-29)

One looper, the main one, and one queue the host pumps (crates/android/src/os.rs): `Handler.post`, `postDelayed`, `postAtFrontOfQueue` queue a runnable (kept alive by the library while it waits) with its deadline, `removeCallbacks` takes it out; the host runs every runnable whose deadline has come after the launch's phases and after each batch of touches, each its class's `run()`.
A delayed runnable is a deadline the app asked for: while one waits, the host reads the touch server without waiting and, with nothing new, parks the process (`sleep_until`) until the earliest deadline; with nothing delayed it waits on the touch server's doorbell alone. A touch that lands while the process is parked is read at the deadline (the touch server's call has no deadline of its own: open).
Messages (`Message`, `handleMessage`, `sendMessage`) are not built yet.

## The app's collections (2026-11-29)

crates/android/src/jabstract.rs: AbstractCollection's and AbstractList's concrete members over the abstract ones the app's subclass defines (`size`, `get`, `iterator`, `add`, `add(int, E)`, `remove(int)`), each a library callback: `toArray`, `contains`, `containsAll`, `addAll`, `toString`; a list's `add`, `addAll(int, …)`, `clear`, `indexOf`, `lastIndexOf`, `removeAll`, `retainAll`, `iterator` (the library's own iterator over `size` and `get`), `equals`, `hashCode` and its `modCount` field.
A member that takes any Collection reads the library's own directly and the app's thru its `iterator()`, each element held by the library while it is in Rust's hands.
Protobuf's lists and Guava's immutable collections are such subclasses on Keep's launch path; a skeleton member whose abstract piece the class lacks throws as Java's does.

## Dates (2026-11-29)

crates/android/src/jtime.rs: Date, TimeZone, Calendar (GregorianCalendar's fields, set leniently, `add` with Java's pinned day), SimpleDateFormat's pattern letters and DateFormat's US styles, over Java's milliseconds from 1970 (handed to the app, never stored by ferros), the civil calendar by Hinnant's day arithmetic (proleptic Gregorian), host-tested against known dates and Java's own formatting.
The default zone is the device's: ferros hands a process its standard and legal offsets (ferros_sys `zone_offsets`, the clock page's zone, from the cellular network or set by the person), not the zone's name or its rule, so `TimeZone.getDefault` is a zone named as Java names an offset-only one (`GMT-08:00`) whose offset now is the legal one; an instant in the other half of a daylight year is told today's offset (open: the zone's rule to the kist). `getTimeZone` answers UTC, GMT, the custom `GMT±hh:mm`, and GMT for any other ID (Java's answer for one it does not know); a Calendar and a SimpleDateFormat each keep their zone.

## Files (owner, 2026-11-29: "simulate a regular directory structure in the kist storage domain")

crates/android/src/jfile.rs: Android's private directories (`files`, `cache`, `no_backup`, `databases`, `code_cache`, and `app_<name>` from `getDir`) as a tree of things in the kist's own vault domain (the implicit slot 5, beside SharedPreferences), each directory and each file one thing (`ht`, 32 bytes) stored under its own address (ferros_sys `store_set_addr`).
A directory's value is a VSF document of `entry` sections (`name` as text, `thing` as `ht`, `dir` as a flag); a file's is one `file` section (`bytes` as `v`); no path is ever stored, only walked: the app's path text is split into names at the call and each looked up in its directory's entries.
The roots' things are derived from their names (BLAKE3 derive-key "ferros android files 2026-11-29 root"), so the kist finds them again; every other thing is minted once from 32 bytes of the entropy grant with its parent and its name ("… node").
The data directory reads as Android's (`/data/user/0/<package>`); a path outside it names nothing.
java.io.File (paths, `exists`, `isDirectory`, `isFile`, `length`, `createNewFile`, `mkdir`, `mkdirs`, `delete` of a file or an empty directory, `list`, `listFiles`, `renameTo` moving the entry with its thing, the canonical forms), FileOutputStream (append or not; every `write` rewrites the file's document before it returns, the persistence rule), FileInputStream (the file's bytes read at open), Context's directories, `openFileInput`, `openFileOutput`, `deleteFile`, `fileList`, and java.io's base OutputStream and InputStream members for an app's own streams (thru its `write(int)` and `read()`).
External storage is none (`getExternalFilesDir` null, as Android answers when it is not mounted); RandomAccessFile is not built.
Host-tested: the documents round-trip, the tree walks, makes, finds thru `..`, unlinks and drops the value.
The ferros_items hold was weighed and not used: its things are the person's (kinds the capsule declares, their cards in the person's index), and an app's private files are the kist's own, which the kist's own domain holds.

## Accounts and Google's services (owner, 2026-11-29: "don't build anything on that front yet, stub out all calls to the google api for auth")

crates/android/src/gms.rs: every call an app makes to reach Google's services answers as Android does on a device with none, each named on the console the first time: `bindService` false (no service matches), `unbindService` of what was never bound Android's IllegalArgumentException, AccountManager no accounts (its listener told of none at once where asked, removed as Android removes one), no tokens to invalidate, no previous name; ContentResolver finds no other app's provider (`acquire…ContentProviderClient` null, `call` the unknown authority's IllegalArgumentException); PackageManager's NameNotFoundException for com.google.android.gms (services.rs). Google Play services' client code is the app's own (it is in Keep's DEX), and it meets these answers as it meets a phone without Play services.

## SQLite (owner, 2026-11-29: a ferros service later, not now)

crates/android/src/sqlite.rs: an SQLiteOpenHelper is made as Android makes one (its constructor opens nothing), and every way to a database (`getWritableDatabase`, `getReadableDatabase`, `SQLiteDatabase.openDatabase`) is Android's SQLiteException ("no SQLite on ferros yet"), said on the console; `deleteDatabase` false.
The crates, verified 2026-11-29 for the service (a research pass over crates.io, the sources and trial builds):
- **Turso** (the ex-Limbo pure-Rust SQLite rewrite, MIT): `turso` (API) and `turso_core` (engine) 0.8.4 (0.9.0-pre.6), both 2026-11-20; `limbo`/`limbo_core` stopped at 0.0.22. Its page layer is swappable: `DatabaseStorage` (`read_header`, `read_page(page_idx, …)`, `write_page`, `write_pages`, `sync`, `size`, `truncate`), passed by `OpenOptions::storage`, callback IO driven by `io.step()` (not Rust async); the WAL still goes thru its `IO`/`File` traits; SQLite's own file format and dialect (tracking 3.50.4). std only (no_std issue #442 open), parking_lot, crossbeam, chrono; `default-features = false` does not build in 0.8.4. A test program: +A#12.6 MB stripped on x86_64, A#149 crates. Pre-1.0; gaps: window `lag`/`lead`, `INSTEAD OF` triggers, VACUUM experimental.
- **GlueSQL** (Apache-2.0) 0.21.0 (2026-11-24): a row and key store (`Store`, `StoreMut`, `Index`, `Transaction`, …), synchronous, no page layer and no file format of its own, a Postgres dialect (sqlparser), std; +A#5.25 MB, A#61 crates. Not SQLite's behaviour, which android.database.sqlite expects.
- **The fit:** Turso, `DatabaseStorage` over VSF pages in a vault domain, as a std ferros service; the cost a std port, a pinned fork while #442 is open, and its size.

## Executors and threads (2026-11-29)

A kist's Java runs on one thread, and toka's images have one: crates/android/src/concurrent.rs puts java.util.concurrent's executors and java.lang.Thread on the message queue.
- **Executors:** every `Executors` factory makes the library's own Executor (abi.rs `OWN_CLASSES`, behind ScheduledExecutorService), whatever size it was asked for; an app's subclass of ThreadPoolExecutor, ScheduledThreadPoolExecutor or AbstractExecutorService runs the same members over its area (`AbstractExecutorService.submit` hands its future to the subclass's own `execute`, as Java's does).
  `execute` and `submit` queue the work to run now, `schedule` at its deadline, `scheduleAtFixedRate` and `scheduleWithFixedDelay` again after each run (from the last deadline, or from the run's end); the queue runs them after the submitting code returns, in order, as a pool would from the submitter's view; `beforeExecute` and `afterExecute` run around each (the app's overrides); `shutdown` refuses more (RejectedExecutionException, Java's default policy) and stops the periodic ones, `shutdownNow` takes what is queued off and lists it; the pool sizes and policies have nothing to set.
- **Futures:** a submitted task is the library's own Task (behind RunnableScheduledFuture, Callable and the rest) or the app's FutureTask; `get` on one still queued takes it off the queue and runs it at once, a delayed one before its deadline (the caller sees its result sooner, never a different one); `cancel` takes it off; `done()` runs when it finishes (Guava's listenable futures hang on it); a task that waits on itself (the one thread runs it) is an IllegalStateException that says so, where Java would deadlock.
- **Threads:** `Thread.start` queues the thread's body (its subclass's `run`, else its target's); `join` on one still queued runs it now; ids count from 2 (the main thread's is 1), names are Java's defaults; an uncaught exception from a task given to `execute` or from a thread ends the app as Android ends one, with the console's line.
- **What it cannot do:** run two things at once. Code that loops waiting for another task holds the one thread, and the app stops there; that is measured on the device first, and the host's `diag` names the place.
Host-tested: submission order, `get` running a queued task, a delayed task waiting for its deadline, cancel, the periodic re-queue, `shutdownNow`'s list and the refusal after it, a thread started once and run by `join`.

## Resources (2026-11-29)

toka carries the APK's files the app reads at run time into the image (the resource table, res/, assets/, the manifest, META-INF/services; Keep's are A#5.6 MB), sorted by path (dex/abi.rs `APP_FILES`); the library finds one by halving.
crates/android/src/res.rs reads resources.arsc in place (AOSP's ResourceTypes.h: the value strings, each package's types and their chunks per configuration, sparse and 16-bit offsets, compact entries, maps), every offset checked as the APK's untrusted claim; xml.rs reads Android's binary XML (the manifest, layouts, colour lists, drawables).
The device's configuration: the panel's pixels, its density chosen so the panel's short side is 412 density-independent pixels (the width phones are laid out for: the owner's to change; the Pro's 1344 pixels give density A#521, the xxhdpi resources), English (US), portrait, not night, SDK 34; a configuration fits where each of its qualifiers does, and the best by Android's order of precedence (locale, smallest width, width, height, orientation, night, the nearest density, a higher one at the same distance, the SDK level).
resources.rs: `Resources`' colours (a colour list's default: its first item with no state, its alpha applied), dimensions (Android's rounding of a pixel size), strings, booleans, integers; `Resources.Theme`, its styles (the manifest's theme for the activity or the application, then each `applyStyle`), an attribute found up each style's parent chain, a theme's `?attr` followed; `TypedArray` over the values `obtainStyledAttributes` found; `DisplayMetrics`.
Host-tested on Keep's own table: values aapt2's dump gives, and Keep's launch theme (KeepAppThemeGM3.Splash) answering its own and its parents' attributes.
The platform's own resources (package 0x01: its themes, colours and dimensions, and from SDK 31 Keep's dynamic colours) are ferros's to give and ferros has none yet: a value that resolves to one is none (a TypedArray's default, Resources.NotFoundException from Resources).

## Preferences (2026-11-29)

`SharedPreferences` live in the kist's own vault domain (the implicit slot 5, ferros_sys `store_get`/`store_set`): each preferences file one VSF document under `android/shared_prefs/<name>`, a `pref` section per key (`key` as text, the value in a field named by its kind: `string`, `int` (i5), `long` (i6), `float`, `boolean`, `set`'s texts), read at the file's first use and written whole at each `commit` and `apply`, before the call returns (the persistence rule: `apply` is as durable as `commit`).
A key read as a kind it was not put as throws ClassCastException, as Android's; listeners are told of each key a commit changes.
The objects are the library's own classes behind the platform's interfaces ("The library's own classes").

## The library's own classes (2026-11-29)

Some objects the library hands out are of classes the platform's API hides: a collection's iterator, a map's entry, a map's view of its keys, a preferences file and its editor.
dex/abi.rs `OWN_CLASSES` names them (`Lferros/android/Iter;`, `Entry;`, `View;`, `Prefs;`, `PrefsEditor;`) with the interfaces each implements; toka gives each a class id and an interface table, so an interface call on one lands on the library's member named for it (`ferros.android.Iter.hasNext()Z`).
java.util's HashMap (LinkedHashMap's), HashSet (LinkedHashSet's), EnumMap and EnumSet are one table in the library (crates/android/src/collections.rs): entries in insertion order (an enum table in its enum's order), a key found by its hash and then `equals`, each its class's own (the overrides thru the library's callbacks); linear, measured first before buckets.

## Reflection (2026-11-29)

toka's class table names every class (`CLASS_NAME`, a string of the image) and gives each its one class object (`CLASS_OBJECT`, so `Foo.class == foo.getClass()`), the app classes' fields (name, type, place, access) and constructors (proto, method), and each class's initializer (`CLASS_INIT`); the app table lists the class ids by name and gives the library a generic call into the app (`APP_INVOKE`, up to six words of ints and references).
The primitive types have classes of their own (`int`, abi.rs `PRIMITIVES`): `int.class`, `Integer.TYPE`.
crates/android/src/reflect.rs: `Class.forName` (the class initialised), a constructor found by its parameters and run (`newInstance`, an exception it throws wrapped in InvocationTargetException), a field by its name, the atomic field updaters on a field by its offset; `sun.misc.Unsafe.getUnsafe` throws SecurityException, as Java does for an app's own code, and the libraries that try it (protobuf, Guava) fall back.
The class table carries no methods for reflection: `getMethod` and `getDeclaredMethod` throw NoSuchMethodException and `getMethods` gives none, each said on the console (Flogger's probe for `dalvik.system.VMStack.getStackClass2`, in Keep's Application's class initialisation, takes the answer and falls back); a method table is built when a caller is measured needing one.

## Views (2026-11-29)

The view tree is the library's (crates/android/src/widget.rs): each view's state (its parent and children, LayoutParams, frame, measured size, padding, visibility, id and tags, background, listeners) in a Rust box its area names, traced and freed by the collector; a LayoutParams' area its eight numbers (size, margins, gravity, weight), its fields toka's accessors.
The passes are Android's: `measure` runs the class's `onMeasure` (the app's override first, thru the library dispatch; else the platform's own for its class: TextView's, LinearLayout's, FrameLayout's, View's), `layout` sets the frame (`onSizeChanged` where the size changed) and runs `onLayout`, `draw` draws the background, `onDraw`, then `dispatchDraw` (each visible child translated to its place on the canvas, which keeps a stack of translations now).
FrameLayout and LinearLayout measure and place as Android's do (host-tested: the child spec table, a frame's matching children and gravity, a vertical layout's weights).
An activity's window (`getWindow`) has a decor, a FrameLayout whose one child is the content frame (android.R.id.content); `setContentView` (a view or a layout) fills it, and the host draws the decor: it measures and lays the tree out to the panel when a layout was asked for (`requestLayout`, a view added), tells the ViewTreeObserver's listeners, and draws the tree into the record; `invalidate` joins the view's box, moved to its place, to the root's dirty box.
A gesture goes to the deepest visible view under its first finger that takes touches (a touch listener, a clickable view, an `onTouchEvent` override), in that view's coordinates; a clickable view of the platform's own is clicked when the finger lifts.
`LayoutInflater` (inflate.rs) reads a layout's binary XML and makes each element: its factory first (AppCompat sets one, `setFactory2`), else a platform class the library makes, else an app class thru its `(Context, AttributeSet)` constructor; its LayoutParams from its parent's `generateLayoutParams` (the app's override first); `merge` and `include`; `onFinishInflate` once its children are in. `AttributeSet` is the library's own class over the element; `obtainStyledAttributes` with one takes each attribute from the element, its `style`, the theme's default style, the default style resource, then the theme (Android's order).
TextView (text.rs): its words, colour (the theme's textColorPrimary by default), size, gravity, line limit, hint and all-caps from code, its layout attributes and its text appearance; measured by wrapping its words to the width it gets, drawn line by line in ferros's typeface (Oxanium, the display's glyph engine, ferros_glyphs: a text op in the record, its coverage composed under the frame).
Drawables: a background's ColorDrawable, and the app's own Drawable subclasses thru their `draw` override; the platform's other drawables (gradients, vectors, layer lists, ripples, state lists) draw nothing yet, nor does ImageView.
Not yet: clipping (a child draws whole past its parent), scrolling, animations, transformations other than translation, focus, accessibility, the platform's own widgets beyond TextView and the two layouts.

## Services (2026-11-29)

crates/android/src/services.rs: `getSystemService` answers the layout inflater and an AccountManager that holds no accounts (ferros keeps no other service's accounts), and null for every service ferros does not have, said on the console; the PackageManager knows this package alone (its version from the manifest; NameNotFoundException for any other: none is installed beside it), `hasSystemFeature` the device's own (a touchscreen, a camera); a permission is granted where the kist's grants give it (the network); a ContentResolver finds no provider (a query answers null, as Android's does for an authority nothing serves).

## Keep (2026-11-29)

The owner's next target: Google Keep as it is, no port (com.google.android.keep 5.26.461, min SDK 29, Google-signed; four DEX files, 21.7 MB of DEX; no native library in the base APK, four in its ABI split, 32-bit ARM only in the download we have: the drawing engine libsketchology_native.so among them, behind 85 native methods).
`dex-scan` reads it whole now, the compiler's own refusals kept:
- **Multidex** (toka/src/dex/merge.rs): an APK's classes.dex, classes2.dex, ... (up to the first number missing, as Android reads them) are each parsed with every check the parser makes, then merged into one program: the strings, types, protos, fields and methods each sorted and made unique (binary searches, no hash table), every class definition's indices moved, a class two files both define refused. The instructions keep their own file's indices, which `Code::pool` and `Dex::pools` take to the merged tables (`Dex::insn_index`), so a reference is resolved against every file's classes before it counts as the platform's (tested on the interface fixture split in two files, Circle in one extending Round in the other: the merged scan is the single file's, member for member). The compiler takes the merged program whole ("The runtime model").
- **Static values** holding strings or class objects: the class model lists them (`Model::deferred`, `static_inits`), the scan counts them, and the image's entry sets each ("Class initialisation").
- **The launch path** from the manifest's binary XML (toka/src/dex/axml.rs, every offset and index checked): the package, the application class, and each activity or activity-alias whose intent-filter has MAIN and LAUNCHER.
- **The report's summary** after the per-class listing: the surface by package (android.view, android.widget, the rest of android, java.lang.reflect, the rest of java.lang, java.util.concurrent, the rest of java.util, java.io, javax, org, dalvik, other, and other by its first two names), the app's own classes and methods (interfaces, annotation types, abstract classes, methods with code and their code units, native methods), the members called on arrays (the runtime's, kept out of the platform's surface), the deferred statics, the overrides (under java.lang.Object only its own equals, hashCode, toString, finalize and clone), and the launch path.

Measured (toka/tests/apk/keep-surface.md has the tables): A#22482 classes of its own (A#2288 interfaces, A#50 annotation types, A#897 abstract), A#101000 methods (A#93968 with code, A#6102457 code units, A#85 native); a platform surface of A#1477 classes, A#9893 methods and A#619 fields, the most in android.* (A#988 classes, A#7091 methods, A#494 fields with android.view and android.widget) and java.* (A#289 classes in java.lang, java.util and java.io with their subpackages, A#2052 methods); A#61 deferred statics; A#10094 overrides; launched as com.google.android.apps.keep.app.BoundKeepApplication, its launcher the alias com.google.android.keep.activities.BrowseActivity of com.google.android.apps.keep.ui.activities.BrowseActivity.

### Keep compiled (2026-11-29)

`toka --dex com.google.android.keep.apk --with android.elf` compiles the whole program, all four DEX files as one, with the checker's 0 refused (dev box, 32 threads; the evening's figures):
- A#94053 methods compiled (every method with code, the 85 natives' stubs), A#112098 functions in all (with toka's runtime, the class initializers, the interface thunks, the missing members' stubs); A#98425468 bytes of code, A#24429096 instructions, inside BL's reach, so one near pass; the image A#120242176 bytes (the class table, the class objects and names, the strings, the statics, the APK's resource files after the code), the signed capsule A#120252170.
- A#5.6 s wall (A#107 s of CPU), A#1.16 GB at its peak; one compile of one method per thread at a time, its IR dropped once its code is out.
- A#7928 platform members the library does not define yet, each a stub that names it (A#11545 at the first compile).
- A#16.0 bytes of code per code unit, from A#27.9 at the first compile (A#171394364 bytes, A#181 MB image, a far pass): one exit per method took 8.4%, the shadow stack written thru 38% ("One exit per method", "The collector").
What would cut it further, measured first: the reach (78% of the methods are on the launch path's walk, so compiling only those cuts a fifth; the walk's overshoot is most of the rest), and lazy compiling of a class at its first use, on the device, once toka runs there.
toka/tests/apk/keep/kist.sh links and signs it like the pad's (option blake3("ferros apk keep") = 14f68dde7d781f43aaa9a846747e13ab8d73424cf07a9881758618cc5ec3a439, version 0, "Keep", wanting items "Keep's notes and lists are your things" and udp "Keep syncs your notes over the network"; the APK read from ferros-ref, never copied).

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
- **2026-11-28, on the Pro:** the pad stowed as "Scribble pad" and drawing strokes, touch by the doorbell; its present `replay A#19406 us, write A#2144 us, ops A#12` per invalidate (every draw replayed into a 32 MB frame, the frame written whole).
- **2026-11-29, the night's stages, built and host-tested** (toka's 25 tests, the library's 24):
  - **The present's damage** ("The present's damage"): the pad's strokes invalidate their boxes; no frame of the panel; the box's rows written and shown as the damage.
  - **Colour:** Android's ints converted from sRGB at the paint ("The library").
  - **The collector** ("The collector"): toka's refs.rs, the frames and safepoints, the class table's reference maps, the app table's statics and shadow stack; crates/android/src/gc.rs, host-tested with hand-built objects in toka's class-table format (the shadow stack's frames and the statics as roots, exact scanning, library areas traced, lists and bitmaps finalised, cycles, empty pages given back; a run of 2^16 allocations keeping one in four: 12 collections, the last finding A#511808 bytes in A#15994 objects live and freeing A#340160 bytes, the heap A#851968 bytes at the end, under twice what stays live and a page).
  - **Interfaces** ("Interfaces"), on the iface fixture.

- **2026-11-29, Keep's first stages, on the host:** the compiler takes Keep whole ("Keep compiled": multidex, class initialisation, the static strings and class objects, the natives' stubs, the library dispatch, library fields, type tests against platform classes and covariant arrays, `new String`, the floating remainder, far calls; toka's 27 tests and the pad's link with the real library pass); the launch path's walk (toka/tests/apk/keep-launch.md); the library's first members down that list (strings and StringBuilder, Throwable, Object and Class over the class table, the boxes, System and SystemClock, Runtime, Thread, Character, the context chain, the Application and the activity's lifecycle as the host drives it), the missing members named on the console with the Java stack.
- **2026-11-29 evening, Keep's library on the host** (toka's 27 tests, the library's 49): resources (the arsc reader, Resources, themes and TypedArray, LayoutInflater over binary XML), the view tree's measure, layout and draw (FrameLayout, LinearLayout, TextView, drawables), the window and its decor, the message queue, SharedPreferences in the kist's vault domain, services, intents and bundles, reflection, the collections, the content providers before `onCreate`, executors and threads on the queue ("Executors and threads"), the app's collections over AbstractCollection and AbstractList, dates, reflection's method probes answered; Keep compiles to A#97.5 MB of code with A#8584 members missing.
  Nothing of Keep has run on a device: the Pro was off USB all day (no 1209:4665 on the bus at any check), so neither the pad's re-proof (the collector and the host changed under it) nor Keep's first death is measured.
  Next, when the Pro is back: the pad first (strokes, the collector's console lines), then Keep's capsule, its console's first `android: not in the library:` line and Java stack (toka/tests/apk/keep/build/keep.methods.txt maps the stack's method numbers), and that member next.

- **2026-11-29 night, on the Pro:** the pad redrew strokes after two fixes: the library's own classes (the decor's FrameLayout, a canvas) now always have a class in the image (toka classes.rs: the pad names no FrameLayout, its decor was an Object, never laid out, and every touch landed on it), and a move of a contact the reader never saw enter enters where it is (the touch server answered injected drags with moves alone). Keep then ran on the Pro for the first time and went, one missing member at a time, from its Application's class initialisation thru all eight content providers into `Application.onCreate`: Flogger's probe answered, Unsafe for the desugared library's concurrency (junsafe.rs), resource names, regular expressions (jregex.rs, fancy-regex), component callbacks, service info, a UserManager, copy-on-write collections, StrictMode's builders, charsets, files (jfile.rs), Message and Messenger, deques, Base64, Uri and UriMatcher, map entries, BigInteger (num-bigint), CountDownLatch, an app's own maps thru `entrySet`, BackupManager, logging levels, the main looper. Each death's Java stack is on the console now (every Throwable keeps the innermost 12 frames' method numbers, said when it is uncaught). Where it stopped: `java.nio.ByteBuffer.wrap([B)` (from j$/protobuf class initialisers), built on the host (jnio.rs, host-tested) and not yet run: the owner took the Pro. Keep compiles to A#98.4 MB of code, A#7928 members missing; the library A#2.06 MB of text.

- **2026-11-30 night, on the Pro (kernel candidate-soundnolist-a3735aca):** Keep ran round by round past ByteBuffer thru the rest of `Application.onCreate`'s start: in-process broadcasts and IntentFilter (receivers.rs: an app's own `sendBroadcast` reaches its own registered receivers thru the queue), Build's ABI fields, an AbstractExecutorService's `newTaskFor` (Guava's listenable futures), AbstractList's own iterator for an app list without one, ThreadLocal's `initialValue`, UUID, AbstractMap's skeleton, Collections' members (singletons, reverse order, min/max, binary search), AsyncTask (on the queue: `onPreExecute`, the executor, `doInBackground`, `onPostExecute`), SdkExtensions (none), typed `<meta-data>` in ApplicationInfo.metaData and the providers' Bundles (Play services' client reads its version tag there), AppWidgetManager (no widgets), PackageInfo's component arrays by flag, ComponentName's comparisons, component enabled states kept in the kist's domain, ArrayMap and ArraySet as the library's tables, the sparse arrays (sparse.rs), ThreadGroup and Thread's state, EnumSet's `allOf` and `Class.getEnumConstants` (from the enum's ACC_ENUM statics). Play services' client now answers itself as a phone without Play services does (error 9, "requires the Google Play Store, but it is missing"), and Keep's own accounts code finds none.
  Where it stops: Keep's Dagger graph opens `keep.db` thru SQLiteOpenHelper during `Application.onCreate` (the `hlj` provider, from `gwu.a` and `hhn.onCreate`), and the honest refusal ("no SQLite on ferros yet", an SQLiteException) is uncaught there: the launch needs a database before anything is drawn. The next step is the owner's: SQLite as a ferros service ("SQLite" above); every member before it on the launch path is in. Keep compiles to A#98.4 MB of code with A#7.6k members missing.

## Open for the owner

- The core's source: OpenJDK's java.base, AOSP's libcore, or written from scratch against the Java API (D0's reimplementation).
- Where the library lives: decided for now (2026-11-28), a copy in each app's image; one shared copy in an executable mirror (TOKA.md "shared code", not built yet) later.
- How a View draws: thru fluor into the app's own surface (stage 1); still open, a window that is not the whole panel, and the display's events (behind, the keyboard, the safe area) in a masked no_std process.
- Keep's database: decided (2026-11-29), SQLite comes as a ferros service; the crates' state is in "SQLite" (Turso fits; its std port and size are the cost).
- Keep's account: decided (2026-11-29), nothing built on that front; every call to Google's auth answers as a device with no account ("Accounts and Google's services").
- An app's methods for reflection: Keep asks for `androidx.lifecycle.ProcessLifecycleInitializer.create` by `getMethod` during its start (AndroidX's startup); the class table carries no methods, so the answer is NoSuchMethodException; a method table in toka's class table is the build when a caller is measured failing for it.
- Garbage collection: decided and built as the owner set it (2026-11-28, a stop-the-world mark-sweep in the app's arc; "The collector"); open, whether it should ever move objects (it never does: a page with one live object stays), and whether the shadow stack should become stack maps in the Cranelift fork.

## No ports (owner, 2026-11-29)

The owner: "not a fan of 'porting'" and "I don't want a toddler app buddy". The target is an APK as it ships, Google Keep first; the scribble pad stays as the compiler's fixture, and nothing else is written to stand in for an app.
