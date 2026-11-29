# The pad's library surface

Every android.* and java.* class and member the scribble pad's classes.dex references: the first part of ferros's own Android library to write (docs/APK.md).
Made from build-tools 37.0.0's dexdump over the build of 2026-11-29 (classes.dex A#3472 bytes, pad.apk A#8608), the pad that invalidates each stroke's box (the stage-0 build of 2026-11-28, A#3172 bytes, is kept as pad-0.dex for the decoder's tests):

```bash
dexdump -d build/classes.dex | grep -oE 'L[A-Za-z0-9/$]+;\.[^ ]+ // (method|field)@' | sed 's| // .*||' | sort -u
dexdump -d build/classes.dex | grep -E "Superclass|^ +name +: '(on|<init>)"
```

## Called by the pad

| Class | Members |
|---|---|
| `android.app.Activity` | `<init>()`, `onCreate(Bundle)` (the super call), `setContentView(View)` (inherited, referenced thru `PadActivity`) |
| `android.view.View` | `<init>(Context)`, `invalidate()` (a clear), `invalidate(Rect)` (each stroke's box; both inherited, referenced thru `PadView`) |
| `android.graphics.Rect` | `<init>()`, `set(int, int, int, int)`: the one box the view reuses for its strokes |
| `java.lang.Math` | `min(float, float) float`, `max(float, float) float` (static): the stroke's box |
| `android.view.MotionEvent` | `getActionMasked() int`, `getX() float`, `getY() float`; the constants `ACTION_DOWN` (0) and `ACTION_MOVE` (2) are folded in by javac, no reference |
| `android.graphics.Canvas` | `drawColor(int)`, `drawLine(float, float, float, float, Paint)`, `drawRect(float, float, float, float, Paint)` |
| `android.graphics.Paint` | `<init>()`, `setColor(int)`, `setAntiAlias(boolean)`, `setStrokeWidth(float)`, `setStrokeCap(Paint.Cap)` |
| `android.graphics.Paint$Cap` | the static field `ROUND` (the enum) |
| `android.graphics.Color` | `rgb(int, int, int) int` (static) |
| `android.content.Context` | none called: the type of `View`'s constructor argument, which the `Activity` is |
| `android.os.Bundle` | none called: the type of `onCreate`'s argument, passed straight to the super call |
| `java.util.ArrayList` | `<init>()`, `add(Object) boolean`, `get(int) Object`, `size() int`, `clear()` |
| `java.lang.Object` | the root of every class, and `ArrayList`'s element type |
| `float[]` | `new-array` and `check-cast` of a primitive array: the runtime itself, no library class |

## Called by the library (the pad's overrides)

| Class | Members the library must call, in its own order |
|---|---|
| `android.app.Activity` | `onCreate(Bundle)` on launch, for the manifest's MAIN/LAUNCHER activity `org.ferros.pad.PadActivity` |
| `android.view.View` | `onSizeChanged(int, int, int, int)` at layout, `onDraw(Canvas)` after each `invalidate()`, `onTouchEvent(MotionEvent) boolean` per touch event |
