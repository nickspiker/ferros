# Toddler draw's library surface

Every android.* and java.* class and member Toddler draw's classes.dex references (docs/APK.md "The second app"), made by `dex-scan` over the build of 2026-11-29 (classes.dex A#11312 bytes, toddler.apk A#16808): 14 library classes, 41 methods, 3 static fields, and the arrays `[F`, `[I`, `[Z`.
The original (/mnt/Harbor/Code/toddlerdraw, Kotlin on AppCompat) reaches AppCompat, AndroidX's core, Kotlin's runtime, ColorSpace, RGBA_F16 bitmaps, shaders, a runtime xfermode, broadcast receivers and window insets; this port keeps what a toddler sees and does on plain Activity and View, so the library grew by these alone.

## Called by the app

| Class | Members |
|---|---|
| `android.app.Activity` | `<init>()`, `onCreate(Bundle)` (the super call), `setContentView(View)` |
| `android.view.View` | `<init>(Context)`, `invalidate()` (a control's change: the whole view), `invalidate(Rect)` (each touch's dots) |
| `android.view.MotionEvent` | `getActionMasked()`, `getActionIndex()`, `getPointerCount()`, `getPointerId(int)`, `findPointerIndex(int)`, `getX(int)`, `getY(int)`, `getPressure(int)`: every finger; `ACTION_POINTER_DOWN`, `ACTION_POINTER_UP` and `ACTION_CANCEL` folded in by javac |
| `android.graphics.Bitmap` | `createBitmap(int, int, Bitmap.Config)` (static), `getWidth()`, `getHeight()`, `setPixel(int, int, int)` |
| `android.graphics.Bitmap$Config` | the static field `ARGB_8888` |
| `android.graphics.Canvas` | `<init>(Bitmap)`, `drawColor(int)`, `drawRect(float × 4, Paint)`, `drawCircle(float × 3, Paint)`, `drawBitmap(Bitmap, float, float, Paint)`, `drawBitmap(Bitmap, Rect, Rect, Paint)` |
| `android.graphics.Paint` | `<init>()`, `<init>(int)` (the flags: anti-alias, bitmap filtering), `setColor(int)`, `setStyle(Paint.Style)`, `setStrokeWidth(float)` |
| `android.graphics.Paint$Style` | the static fields `FILL` and `STROKE` |
| `android.graphics.Color` | `rgb(int, int, int)`, `argb(int, int, int, int)` (static); `Color.WHITE` folded in |
| `android.graphics.Rect` | `<init>()`, `set(int, int, int, int)` |
| `java.lang.Math` | `sqrt(double)`, `cos(double)`, `atan2(double, double)`, `min(float, float)`, `max(float, float)`, `min(int, int)` (static) |
| `java.util.Random` | `<init>()`, `nextFloat()` |
| `android.content.Context`, `android.os.Bundle` | types only |

## Called by the library (the app's overrides)

| Class | Members |
|---|---|
| `android.app.Activity` | `onCreate(Bundle)` for `org.ferros.toddler.DrawActivity` |
| `android.view.View` | `onSizeChanged(int, int, int, int)`, `onDraw(Canvas)`, `onTouchEvent(MotionEvent) boolean` |

No text, no strings beyond the manifest's label, no interfaces, no java.util collections: neither StringBuilder nor Integer's parsing was needed.
