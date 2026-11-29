# Google Keep's library surface

What Google Keep needs of the platform, as `dex-scan` measures it (docs/APK.md "Keep"): com.google.android.keep 5.26.461, min SDK 29, Google-signed (verified with apksigner), taken as it is, nothing ported.
Its APK is not in the repo; this is the scan's summary, made 2026-11-29 by `toka/target/release/dex-scan com.google.android.keep.apk` (0.7 s).

## The program

- **Four DEX files read as one program** (toka/src/dex/merge.rs): classes.dex A#10524240 bytes, classes2.dex A#10134744, classes3.dex A#559976, classes4.dex A#498248 (A#21.7 MB), each one's checksum and SHA-1 verified, their tables merged: A#83251 strings, A#25328 types, A#114975 methods and A#92806 fields referenced.
- **Its own code:** A#22482 classes (A#8847, A#12458, A#581 and A#596 by file), A#2288 of them interfaces (A#50 of those annotation types) and A#897 abstract classes; A#101000 methods, A#93968 with code (A#6102457 code units), A#85 native; A#1341 array types named.
  Kotlin's runtime, AndroidX, the old support library (android.support.*), Glide, Chromium's network stack (org.chromium.net) and Java's desugared library (j$.*) all ship inside the DEX files, so they are the app's code, never the platform's.
  classes4.dex also defines A#32 classes in java.* (A#23 java.util.function interfaces, A#8 java.nio.file, A#1 java.nio.channels), the desugared library's own copies.
- **What the compiler would refuse today** (the scan reads past each, the compiler keeps its refusal): A#85 native methods (androidx.graphics.surface A#28, Google's ink library's JNI A#21, androidx.opengl A#18, androidx.graphics.path A#8, androidx.hardware A#7, Primes' crash handler A#3), A#61 static fields whose initial values are strings or class objects, and the program being of four files.
  The base APK carries no native library; the ABI split beside it (config.armeabi_v7a.apk, the only ABI in this download, 32-bit ARM) carries four: libandroidx.graphics.path.so, libgraphics-core.so, libnative_crash_handler_jni.so and libsketchology_native.so (A#1.7 MB, the drawing engine). An arm64 device is given an arm64-v8a split instead, which this download does not have.
- **Members called on array types** (an array's `clone()`, the runtime's own): A#375.
- **Overrides:** A#10094 virtual methods new under a platform class, the methods the platform calls back (A#5438 under java.lang.Object, its equals, hashCode and toString; A#724 under ViewGroup, A#388 under Enum, A#290 under Drawable, A#240 under FrameLayout, A#183 under AnimatorListenerAdapter, A#168 under AbstractMap, A#167 under LinearLayout, A#107 under InputStream, A#105 under Canvas).

## The launch path (AndroidManifest.xml, binary XML)

- package com.google.android.keep
- application: com.google.android.apps.keep.app.BoundKeepApplication
- launcher: com.google.android.keep.activities.BrowseActivity, an activity-alias of com.google.android.apps.keep.ui.activities.BrowseActivity

## The surface by package

Classes the program names and does not define, and the distinct methods and fields it references of them (a member reached thru several app classes counted once).

| Package | Classes | Methods | Fields |
|---|---:|---:|---:|
| android.view.* | A#186 | A#1469 | A#68 |
| android.widget.* | A#76 | A#1882 | A#34 |
| android.* (the rest) | A#726 | A#3740 | A#392 |
| java.lang.reflect.* | A#15 | A#54 | A#0 |
| java.lang.* (the rest) | A#85 | A#694 | A#32 |
| java.util.concurrent.* | A#54 | A#281 | A#7 |
| java.util.* (the rest) | A#84 | A#771 | A#17 |
| java.io.* | A#51 | A#252 | A#6 |
| javax.* | A#18 | A#24 | A#1 |
| org.* | A#12 | A#87 | A#0 |
| dalvik.* | A#2 | A#2 | A#0 |
| other | A#168 | A#637 | A#62 |
| **the whole surface** | **A#1477** | **A#9893** | **A#619** |

"Other", by its first two names: java.nio A#69 classes (A#281 methods, A#41 fields), java.net A#36 (A#136, A#7), java.security A#21 (A#38), java.text A#20 (A#85), androidx.window A#13 (A#28, A#2: the device's window extensions, which the platform provides), java.time A#4 (A#6), java.math A#3 (A#43, A#12), libcore.io A#1, sun.misc A#1 (Unsafe, A#20 methods).

The classes with the most methods referenced: android.view.View A#325, ViewGroup A#266, android.widget.FrameLayout A#186, TextView A#157, EditText A#154, LinearLayout A#143, java.lang.Object A#120, ImageView A#118, android.app.Activity A#116, android.graphics.Canvas A#110, AccessibilityNodeInfo A#104, ListView A#98, Button A#98, CheckBox A#95, MultiAutoCompleteTextView A#87.

For scale: the scribble pad needs 13 classes, 27 methods and 1 field; Toddler draw 14, 41 and 3.
