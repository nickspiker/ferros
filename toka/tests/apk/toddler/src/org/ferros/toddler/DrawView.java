package org.ferros.toddler;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.Rect;
import android.view.MotionEvent;
import android.view.View;

import java.util.Random;

// Toddler draw, the owner's toddlerdraw in plain Java: every finger paints soft dots of its own random colour and opacity into a picture that keeps them, and three corner controls pick the colour (top left), the brush size (top right) and the opacity (bottom left) for every finger after.
// What the Kotlin original does and this port does not: the stylus (its tilt, its button, palm rejection), a dot that deepens while a finger holds still (a stamp every frame), and clearing the picture on any key (the host has no keys yet).
public class DrawView extends View {
    // Android's pointer ids run 0 to 31: one entry per id.
    private static final int POINTERS = 32;
    private static final float TWO_PI_OVER_THREE = (float) (2.0 * Math.PI / 3.0);

    private final Random random = new Random();
    private final Paint strokePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint fillPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint outlinePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint sizeHandlePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint checkerPaint = new Paint();
    private final Paint borderPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint filterPaint = new Paint(Paint.FILTER_BITMAP_FLAG);
    private final Rect dirty = new Rect();
    private final Rect source = new Rect();
    private final Rect screen = new Rect();

    // The picture the fingers paint, and its canvas; the corner controls' pictures and the colour picker's.
    private Bitmap picture;
    private Canvas pictureCanvas;
    private Bitmap swatch;
    private Bitmap opacityHandle;
    private Bitmap pickerColours;
    private Bitmap opacityRamp;

    // Each pointer's colour (its opacity in the alpha), whether it is painting, and where it last was.
    private final int[] pointerColours = new int[POINTERS];
    private final boolean[] painting = new boolean[POINTERS];
    private final float[] lastX = new float[POINTERS];
    private final float[] lastY = new float[POINTERS];

    // What the controls picked, each kept until another pick.
    private boolean hasColour;
    private int pickedColour;
    private boolean hasSize;
    private float pickedSize;
    private boolean hasOpacity;
    private float pickedOpacity;

    // The colour picker while a finger holds it: the finger, the colour under it, the saturation a second finger sets.
    private int pickerPointer = -1;
    private int saturationPointer = -1;
    private int pickerColour;
    private float pickerX;
    private float pickerY;
    private float saturation = 1f;
    private float saturationX;
    private float saturationY;

    // The size and opacity controls while a finger holds them.
    private int sizePointer = -1;
    private float sizeX;
    private float sizeY;
    private float sizeValue = 1f;
    private int opacityPointer = -1;
    private float opacityX;
    private float opacityY;
    private float opacityValue = 1f;

    private int width;
    private int height;
    private float span;
    private float cornerRadius;
    private float brush;
    private float indicator;

    public DrawView(Context context) {
        super(context);
        strokePaint.setStyle(Paint.Style.FILL);
        fillPaint.setStyle(Paint.Style.FILL);
        outlinePaint.setStyle(Paint.Style.STROKE);
        outlinePaint.setColor(Color.WHITE);
        sizeHandlePaint.setStyle(Paint.Style.FILL);
        sizeHandlePaint.setColor(Color.argb(140, 220, 220, 220));
        checkerPaint.setColor(Color.rgb(140, 140, 140));
        borderPaint.setStyle(Paint.Style.STROKE);
    }

    // One of the three phases of a hue, 0 to 1: three cosines a third of a turn apart, so their sum is constant and the hues run round a circle.
    private static float phase(float theta) {
        return 0.5f + 0.5f * (float) Math.cos(theta);
    }

    // A light 0 to 1 as its code: the square root (the original's encoding), taken as the colour int's sRGB code.
    private static int code(float v) {
        if (v <= 0f) {
            return 0;
        }
        if (v >= 1f) {
            return 255;
        }
        return (int) (Math.sqrt(v) * 255.0 + 0.5);
    }

    // One channel of the original's hue, lightness and saturation: dark toward black below half lightness, toward white above it, then drawn toward grey by the saturation.
    private static float channel(float phase, float lightness, float saturation) {
        float c;
        if (lightness < 0.5f) {
            c = phase * lightness * 2f;
        } else {
            c = phase + (1f - phase) * (lightness - 0.5f) * 2f;
        }
        return lightness + (c - lightness) * saturation;
    }

    // An opaque colour from a hue in degrees, a lightness and a saturation, as the original's hslToBt2020.
    private static int hsl(float hueDeg, float lightness, float saturation) {
        float theta = hueDeg * (float) (Math.PI / 180.0);
        int r = code(channel(phase(theta), lightness, saturation));
        int g = code(channel(phase(theta - TWO_PI_OVER_THREE), lightness, saturation));
        int b = code(channel(phase(theta + TWO_PI_OVER_THREE), lightness, saturation));
        return Color.rgb(r, g, b);
    }

    private int randomColour() {
        return hsl(random.nextFloat() * 360f, 0.2f + random.nextFloat() * 0.7f, 1f);
    }

    private float randomOpacity() {
        return 0.2f + random.nextFloat() * 0.8f;
    }

    // A colour at an opacity: its alpha byte replaced.
    private static int withOpacity(int colour, float opacity) {
        int a = (int) (opacity * 255f + 0.5f);
        return (a << 24) | (colour & 0xFFFFFF);
    }

    // The colour the picker gives at a point: hue across, lightness down.
    private int colourAt(float x, float y, float saturation) {
        float hue = x / width * 360f;
        if (hue < 0f) {
            hue = 0f;
        }
        if (hue > 359.999f) {
            hue = 359.999f;
        }
        float yn = y / height;
        if (yn < 0f) {
            yn = 0f;
        }
        if (yn > 1f) {
            yn = 1f;
        }
        return hsl(hue, 1f - yn, saturation);
    }

    // Takes the size and makes the pictures: the one the fingers paint, and the controls', scaled from the span.
    @Override
    protected void onSizeChanged(int w, int h, int oldW, int oldH) {
        width = w;
        height = h;
        span = 2f * w * h / (w + h);
        // The original's sizes in pixels on its tablet, as fractions of the span: the corners a twelfth across (the owner's), the brush at full pressure a thirty-second, the picker's indicator three sixty-fourths, the outline a 256th.
        cornerRadius = span / 24f;
        brush = span / (1 << 5);
        indicator = span * 3f / (1 << 6);
        outlinePaint.setStrokeWidth(span / (1 << 8));
        picture = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888);
        pictureCanvas = new Canvas(picture);
        swatch = buildSwatch();
        opacityHandle = buildOpacityHandle();
        pickerColours = buildPickerColours();
        opacityRamp = buildOpacityRamp();
    }

    private int controlSize() {
        return (int) (cornerRadius * 2f + 2f);
    }

    // How much of a pixel at distance dist from a circle's centre the circle of radius r covers: a soft one-pixel edge.
    private static float edge(float r, float dist) {
        float e = r - dist + 0.5f;
        if (e < 0f) {
            return 0f;
        }
        return e > 1f ? 1f : e;
    }

    // The colour control: a disc, grey at its centre, each hue at full strength round its rim.
    private Bitmap buildSwatch() {
        int size = controlSize();
        Bitmap b = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888);
        float c = size * 0.5f;
        float grey = (float) Math.sqrt(0.5);
        for (int y = 0; y < size; y++) {
            for (int x = 0; x < size; x++) {
                float dx = x + 0.5f - c;
                float dy = y + 0.5f - c;
                float dist = (float) Math.sqrt(dx * dx + dy * dy);
                float e = edge(cornerRadius, dist);
                if (e <= 0f) {
                    continue;
                }
                float deg = (float) (Math.atan2(dy, dx) * (180.0 / Math.PI)) + 90f;
                if (deg < 0f) {
                    deg += 360f;
                }
                float theta = deg * (float) (Math.PI / 180.0);
                float t = dist / cornerRadius;
                if (t > 1f) {
                    t = 1f;
                }
                // The rim's colour in the original's square-root codes, mixed with grey toward the centre.
                float r = grey * (1f - t) + (float) Math.sqrt(channel(phase(theta), 0.5f, 1f)) * t;
                float g = grey * (1f - t) + (float) Math.sqrt(channel(phase(theta - TWO_PI_OVER_THREE), 0.5f, 1f)) * t;
                float bl = grey * (1f - t) + (float) Math.sqrt(channel(phase(theta + TWO_PI_OVER_THREE), 0.5f, 1f)) * t;
                b.setPixel(x, y, Color.argb((int) (e * 255f), (int) (r * 255f), (int) (g * 255f), (int) (bl * 255f)));
            }
        }
        return b;
    }

    // Whether a point lies on the checkerboard's darker squares (squares a 64th of the span, alternating).
    private boolean dark(float x, float y) {
        int half = (int) (span / (1 << 6));
        if (half < 1) {
            half = 1;
        }
        return (((int) x / half) + ((int) y / half)) % 2 == 0;
    }

    // The opacity control: a checkerboard under grey that fades from solid at the top to clear at the bottom, in a disc.
    private Bitmap buildOpacityHandle() {
        int size = controlSize();
        Bitmap b = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888);
        float c = size * 0.5f;
        for (int y = 0; y < size; y++) {
            float a = 1f - (float) y / size;
            for (int x = 0; x < size; x++) {
                float dx = x + 0.5f - c;
                float dy = y + 0.5f - c;
                float e = edge(cornerRadius, (float) Math.sqrt(dx * dx + dy * dy));
                if (e <= 0f) {
                    continue;
                }
                float check = dark(x, y) ? 140f : 200f;
                int v = (int) (128f * a + check * (1f - a));
                b.setPixel(x, y, Color.argb((int) (e * 255f), v, v, v));
            }
        }
        return b;
    }

    // The colour picker's picture, an eighth of the screen each way and drawn stretched and filtered: every hue across, light to dark down.
    private Bitmap buildPickerColours() {
        int pw = width >> 3;
        int ph = height >> 3;
        if (pw < 1) {
            pw = 1;
        }
        if (ph < 1) {
            ph = 1;
        }
        Bitmap b = Bitmap.createBitmap(pw, ph, Bitmap.Config.ARGB_8888);
        for (int y = 0; y < ph; y++) {
            for (int x = 0; x < pw; x++) {
                b.setPixel(x, y, colourAt((x + 0.5f) * width / pw, (y + 0.5f) * height / ph, 1f));
            }
        }
        return b;
    }

    // The opacity picker's grey, solid at the top to clear at the bottom, one column drawn stretched and filtered.
    private Bitmap buildOpacityRamp() {
        Bitmap b = Bitmap.createBitmap(1, 256, Bitmap.Config.ARGB_8888);
        for (int y = 0; y < 256; y++) {
            b.setPixel(0, y, Color.argb(255 - y, 128, 128, 128));
        }
        return b;
    }

    private boolean inSwatch(float x, float y) {
        return x * x + y * y <= cornerRadius * cornerRadius;
    }

    private boolean inSizeHandle(float x, float y) {
        float dx = x - width;
        float dy = y;
        if (dx > 0f || dy < 0f) {
            return false;
        }
        return dx * dx + dy * dy <= cornerRadius * cornerRadius;
    }

    private boolean inOpacityHandle(float x, float y) {
        float dy = y - height;
        return x * x + dy * dy <= cornerRadius * cornerRadius;
    }

    private float sizeAt(float x, float y) {
        float dx = x - width;
        float dist = (float) Math.sqrt(dx * dx + y * y);
        return dist / 2f < 1f ? 1f : dist / 2f;
    }

    private float clampPressure(float p) {
        if (p < 0.05f) {
            return 0.05f;
        }
        return p > 1f ? 1f : p;
    }

    private float brushRadius(float pressure) {
        float w = hasSize ? pickedSize : pressure * brush;
        return w / 2f < 0.5f ? 0.5f : w / 2f;
    }

    // The box the stamps of this event touched, grown to hold a circle.
    private boolean dirtyAny;
    private float dirtyL;
    private float dirtyT;
    private float dirtyR;
    private float dirtyB;

    private void grow(float x, float y, float r) {
        float l = x - r - 2f;
        float t = y - r - 2f;
        float rr = x + r + 2f;
        float b = y + r + 2f;
        if (!dirtyAny) {
            dirtyL = l;
            dirtyT = t;
            dirtyR = rr;
            dirtyB = b;
            dirtyAny = true;
            return;
        }
        dirtyL = Math.min(dirtyL, l);
        dirtyT = Math.min(dirtyT, t);
        dirtyR = Math.max(dirtyR, rr);
        dirtyB = Math.max(dirtyB, b);
    }

    // Asks for the stamps' box to be drawn again.
    private void invalidateStamps() {
        if (dirtyAny) {
            dirty.set((int) dirtyL, (int) dirtyT, (int) dirtyR + 1, (int) dirtyB + 1);
            invalidate(dirty);
            dirtyAny = false;
        }
    }

    // One dot of the pointer's colour into the picture.
    private void stamp(int id, float x, float y, float pressure) {
        float r = brushRadius(pressure);
        strokePaint.setColor(pointerColours[id]);
        pictureCanvas.drawCircle(x, y, r, strokePaint);
        grow(x, y, r);
    }

    // Dots from the pointer's last place to this one, half a radius apart, so a fast finger leaves a line, not beads (the original's history of touch points and its stamp every frame do that there).
    private void stampTo(int id, float x, float y, float pressure) {
        float dx = x - lastX[id];
        float dy = y - lastY[id];
        float step = brushRadius(pressure) * 0.5f;
        if (step < 1f) {
            step = 1f;
        }
        int n = (int) ((float) Math.sqrt(dx * dx + dy * dy) / step);
        for (int k = 1; k <= n; k++) {
            float t = (float) k / (n + 1);
            stamp(id, lastX[id] + dx * t, lastY[id] + dy * t, pressure);
        }
        stamp(id, x, y, pressure);
        lastX[id] = x;
        lastY[id] = y;
    }

    private void stopPainting() {
        for (int k = 0; k < POINTERS; k++) {
            painting[k] = false;
        }
    }

    @Override
    public boolean onTouchEvent(MotionEvent event) {
        int action = event.getActionMasked();
        int index = event.getActionIndex();
        int id = event.getPointerId(index);

        if (pickerPointer != -1) {
            if (action == MotionEvent.ACTION_POINTER_DOWN) {
                if (saturationPointer == -1 && id != pickerPointer) {
                    saturationPointer = id;
                    saturationX = event.getX(index);
                    saturationY = event.getY(index);
                    saturation = clampUnit(1f - saturationY / height);
                    pickerColour = colourAt(pickerX, pickerY, saturation);
                    invalidate();
                }
            } else if (action == MotionEvent.ACTION_MOVE) {
                int pi = event.findPointerIndex(pickerPointer);
                if (pi >= 0) {
                    pickerX = event.getX(pi);
                    pickerY = event.getY(pi);
                }
                if (saturationPointer != -1) {
                    int si = event.findPointerIndex(saturationPointer);
                    if (si >= 0) {
                        saturationX = event.getX(si);
                        saturationY = event.getY(si);
                        saturation = clampUnit(1f - saturationY / height);
                    }
                }
                pickerColour = colourAt(pickerX, pickerY, saturation);
                invalidate();
            } else if (action == MotionEvent.ACTION_POINTER_UP || action == MotionEvent.ACTION_UP) {
                if (id == pickerPointer) {
                    pickedColour = pickerColour;
                    hasColour = true;
                    pickerPointer = -1;
                    saturationPointer = -1;
                    invalidate();
                } else if (id == saturationPointer) {
                    saturationPointer = -1;
                    invalidate();
                }
            } else if (action == MotionEvent.ACTION_CANCEL) {
                pickerPointer = -1;
                saturationPointer = -1;
                invalidate();
            }
            return true;
        }

        if (sizePointer != -1) {
            if (action == MotionEvent.ACTION_MOVE) {
                int i = event.findPointerIndex(sizePointer);
                if (i >= 0) {
                    sizeX = event.getX(i);
                    sizeY = event.getY(i);
                    sizeValue = sizeAt(sizeX, sizeY);
                    invalidate();
                }
            } else if (action == MotionEvent.ACTION_POINTER_UP || action == MotionEvent.ACTION_UP) {
                if (id == sizePointer) {
                    pickedSize = sizeValue;
                    hasSize = true;
                    sizePointer = -1;
                    invalidate();
                }
            } else if (action == MotionEvent.ACTION_CANCEL) {
                sizePointer = -1;
                invalidate();
            }
            return true;
        }

        if (opacityPointer != -1) {
            if (action == MotionEvent.ACTION_MOVE) {
                int i = event.findPointerIndex(opacityPointer);
                if (i >= 0) {
                    opacityX = event.getX(i);
                    opacityY = event.getY(i);
                    opacityValue = opacityAt(opacityY);
                    invalidate();
                }
            } else if (action == MotionEvent.ACTION_POINTER_UP || action == MotionEvent.ACTION_UP) {
                if (id == opacityPointer) {
                    pickedOpacity = opacityValue;
                    hasOpacity = true;
                    opacityPointer = -1;
                    invalidate();
                }
            } else if (action == MotionEvent.ACTION_CANCEL) {
                opacityPointer = -1;
                invalidate();
            }
            return true;
        }

        if (action == MotionEvent.ACTION_DOWN || action == MotionEvent.ACTION_POINTER_DOWN) {
            float x = event.getX(index);
            float y = event.getY(index);
            if (inSwatch(x, y)) {
                pickerPointer = id;
                pickerX = x;
                pickerY = y;
                saturation = 1f;
                saturationPointer = -1;
                pickerColour = colourAt(x, y, saturation);
                stopPainting();
                invalidate();
                return true;
            }
            if (inSizeHandle(x, y)) {
                sizePointer = id;
                sizeX = x;
                sizeY = y;
                sizeValue = sizeAt(x, y);
                stopPainting();
                invalidate();
                return true;
            }
            if (inOpacityHandle(x, y)) {
                opacityPointer = id;
                opacityX = x;
                opacityY = y;
                opacityValue = opacityAt(y);
                stopPainting();
                invalidate();
                return true;
            }
            int base = hasColour ? pickedColour : randomColour();
            float opacity = hasOpacity ? pickedOpacity : randomOpacity();
            pointerColours[id] = withOpacity(base, opacity);
            painting[id] = true;
            lastX[id] = x;
            lastY[id] = y;
            stamp(id, x, y, clampPressure(event.getPressure(index)));
            invalidateStamps();
        } else if (action == MotionEvent.ACTION_MOVE) {
            for (int i = 0; i < event.getPointerCount(); i++) {
                int p = event.getPointerId(i);
                if (!painting[p]) {
                    continue;
                }
                stampTo(p, event.getX(i), event.getY(i), clampPressure(event.getPressure(i)));
            }
            invalidateStamps();
        } else if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_POINTER_UP) {
            painting[id] = false;
        } else if (action == MotionEvent.ACTION_CANCEL) {
            stopPainting();
        }
        return true;
    }

    private static float clampUnit(float v) {
        if (v < 0f) {
            return 0f;
        }
        return v > 1f ? 1f : v;
    }

    private float opacityAt(float y) {
        float v = 1f - y / height;
        if (v < 1f / 256f) {
            return 1f / 256f;
        }
        return v > 1f ? 1f : v;
    }

    // A frame round the screen in a colour, a thirty-second of its shorter side thick.
    private void drawBorder(Canvas canvas, int colour) {
        float thickness = Math.min(width, height) / 32f;
        borderPaint.setColor(colour);
        borderPaint.setStrokeWidth(thickness);
        float half = thickness / 2f;
        canvas.drawRect(half, half, width - half, height - half, borderPaint);
    }

    private void drawSwatch(Canvas canvas) {
        if (hasColour) {
            fillPaint.setColor(pickedColour);
            canvas.drawCircle(0f, 0f, cornerRadius, fillPaint);
        } else {
            canvas.drawBitmap(swatch, -swatch.getWidth() / 2f, -swatch.getHeight() / 2f, null);
        }
        canvas.drawCircle(0f, 0f, cornerRadius, outlinePaint);
    }

    private void drawSizeHandle(Canvas canvas) {
        if (sizePointer != -1) {
            fillPaint.setColor(hasColour ? pickedColour : Color.WHITE);
            canvas.drawCircle(width, 0f, sizeValue, fillPaint);
            canvas.drawCircle(width, 0f, sizeValue, outlinePaint);
            canvas.drawCircle(sizeX, sizeY, sizeValue, fillPaint);
            canvas.drawCircle(sizeX, sizeY, sizeValue, outlinePaint);
            return;
        }
        float r = cornerRadius;
        canvas.drawCircle(width, 0f, r, sizeHandlePaint);
        canvas.drawCircle(width, 0f, r, outlinePaint);
        if (hasSize) {
            fillPaint.setColor(hasColour ? pickedColour : Color.WHITE);
            float dot = pickedSize / 2f;
            if (dot < 1f) {
                dot = 1f;
            }
            if (dot > r / 3f) {
                dot = r / 3f;
            }
            canvas.drawCircle(width - r * 0.5f * 0.7071f, r * 0.5f * 0.7071f, dot, fillPaint);
        }
    }

    private void drawOpacityHandle(Canvas canvas) {
        canvas.drawBitmap(opacityHandle, -opacityHandle.getWidth() / 2f, height - opacityHandle.getHeight() / 2f, null);
        canvas.drawCircle(0f, height, cornerRadius, outlinePaint);
    }

    // The checkerboard under the opacity picker: light grey, its darker squares on top.
    private void drawChecker(Canvas canvas) {
        canvas.drawColor(Color.rgb(200, 200, 200));
        int half = (int) (span / (1 << 6));
        if (half < 1) {
            half = 1;
        }
        for (int y = 0; y < height; y += half) {
            for (int x = (y / half) % 2 == 0 ? 0 : half; x < width; x += 2 * half) {
                canvas.drawRect(x, y, x + half, y + half, checkerPaint);
            }
        }
    }

    @Override
    protected void onDraw(Canvas canvas) {
        screen.set(0, 0, width, height);
        if (pickerPointer != -1) {
            source.set(0, 0, pickerColours.getWidth(), pickerColours.getHeight());
            canvas.drawBitmap(pickerColours, source, screen, filterPaint);
            fillPaint.setColor(pickerColour);
            canvas.drawCircle(pickerX, pickerY, indicator, fillPaint);
            canvas.drawCircle(pickerX, pickerY, indicator, outlinePaint);
            if (saturationPointer != -1) {
                canvas.drawCircle(saturationX, saturationY, indicator / 2f, fillPaint);
                canvas.drawCircle(saturationX, saturationY, indicator / 2f, outlinePaint);
            }
            drawBorder(canvas, pickerColour);
            return;
        }
        if (opacityPointer != -1) {
            drawChecker(canvas);
            source.set(0, 0, 1, 256);
            canvas.drawBitmap(opacityRamp, source, screen, filterPaint);
            int base = hasColour ? pickedColour : Color.WHITE;
            fillPaint.setColor(withOpacity(base, opacityValue));
            canvas.drawCircle(opacityX, opacityY, indicator, fillPaint);
            canvas.drawCircle(opacityX, opacityY, indicator, outlinePaint);
            int v = code(opacityValue);
            drawBorder(canvas, Color.rgb(v, v, v));
            return;
        }
        canvas.drawBitmap(picture, 0f, 0f, null);
        drawSwatch(canvas);
        drawOpacityHandle(canvas);
        drawSizeHandle(canvas);
    }
}
