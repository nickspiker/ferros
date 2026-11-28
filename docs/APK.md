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
  Until the library is linked in, each is bound to one `brk #1` stub and listed in the image's unresolved list; a virtual call of a library method that the app also overrides is refused (reaching both needs the library's dispatch), as are library instance fields and library static writes.
- **The entry:** `--entry 'Lpkg/Class;.method'` names a static method of type `()V` or `(JJJ)V` (the grants offset, the input's offset and length); without one the image is a library image (word 0 `brk #0`), as the pad's is: an activity is launched by the library, which calls its `onCreate`.

## Status

- **2026-11-28:** the pad builds on the host (classes.dex A#3172 bytes, pad.apk A#8608, signed with scheme v2 and v3), and its surface is listed.
- **2026-11-28, the DEX front end's first stage, on the host:** the parser, `dex-scan` and the compiler; the pad's two classes (seven methods) compile to a masked image the checker passes in ring, fixed and BTI mode (ring: 12 functions, A#3828 bytes of code, A#922 instructions, 0 refused), its 23 unresolved library members SURFACE.md's, name for name.
  Nothing runs on a device yet: the library's classes are not written, and nothing collects garbage.
- **Then:** the library (java.lang's core, ArrayList, then the pad's nine android.* classes) and its linking, the launch of an activity, the collector; then the pad launched, drawn and touched on the Pro.

## Open for the owner

- The core's source: OpenJDK's java.base, AOSP's libcore, or written from scratch against the Java API (D0's reimplementation).
- Where the library lives: compiled into each app's capsule, or one shared copy in an executable mirror (TOKA.md "shared code", not built yet).
- How a View draws: thru fluor into the app's own surface, and how the display server hands an app its window and its touches.
- Garbage collection: Java needs one, and toka refuses WebAssembly's; a collector of ferros's own over the arc, or reference counting compiled in.
