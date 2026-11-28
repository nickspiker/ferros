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

`dex-scan` (to come): lists every android.* and java.* class and method an APK's DEX references, the library's to-do list for that app, in the order to write it.
Run over the apps the owner uses, it says how far each one is from running, and which members unlock the most apps.
Until it exists, SURFACE.md's dexdump pipeline does the same by hand.

## Status

- **2026-11-28:** the pad builds on the host (classes.dex A#3172 bytes, pad.apk A#8608, signed with scheme v2 and v3), and its surface is listed.
  Nothing runs on a device yet: no DEX front end, no library.
- **Then:** the DEX front end compiling the pad's two classes checker-clean, the library's first classes, then the pad launched, drawn and touched on the Pro.

## Open for the owner

- The core's source: OpenJDK's java.base, AOSP's libcore, or written from scratch against the Java API (D0's reimplementation).
- Where the library lives: compiled into each app's capsule, or one shared copy in an executable mirror (TOKA.md "shared code", not built yet).
- How a View draws: thru fluor into the app's own surface, and how the display server hands an app its window and its touches.
- Garbage collection: Java needs one, and toka refuses WebAssembly's; a collector of ferros's own over the arc, or reference counting compiled in.
