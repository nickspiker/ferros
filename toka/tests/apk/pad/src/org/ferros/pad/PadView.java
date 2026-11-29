package org.ferros.pad;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.Rect;
import android.view.MotionEvent;
import android.view.View;

import java.util.ArrayList;

// A scribble pad: every finger stroke drawn as lines, and a square in the top-right corner that clears them.
public class PadView extends View {
    // Each stroke is a run of segments: x0, y0, x1, y1 per entry, a new stroke starting with a zero-length one.
    private final ArrayList<float[]> segments = new ArrayList<float[]>();
    private final Paint ink = new Paint();
    private final int background = Color.rgb(8, 8, 8);
    // The box a move changed, handed to invalidate so only it is drawn again.
    private final Rect dirty = new Rect();
    private float lastX;
    private float lastY;
    private boolean drawing;
    private float width;
    private float span;

    // Sets up the one paint: a light colour and round ends, its width set once the size is known.
    public PadView(Context context) {
        super(context);
        ink.setColor(Color.rgb(224, 232, 240));
        ink.setAntiAlias(true);
        ink.setStrokeCap(Paint.Cap.ROUND);
    }

    // Takes the new size and scales the stroke and the square from its span, the harmonic mean of width and height.
    @Override
    protected void onSizeChanged(int w, int h, int oldW, int oldH) {
        width = w;
        span = 2f * w * h / (w + h);
        ink.setStrokeWidth(span / (1 << 7));
    }

    // Paints the background, every segment so far, and the clear square.
    @Override
    protected void onDraw(Canvas canvas) {
        canvas.drawColor(background);
        for (int i = 0; i < segments.size(); i++) {
            float[] s = segments.get(i);
            canvas.drawLine(s[0], s[1], s[2], s[3], ink);
        }
        float side = span / (1 << 4);
        canvas.drawRect(width - side * 2f, side, width - side, side * 2f, ink);
    }

    // Starts a stroke on a down, extends it on a move, and clears everything on a down inside the square.
    @Override
    public boolean onTouchEvent(MotionEvent event) {
        int action = event.getActionMasked();
        float x = event.getX();
        float y = event.getY();
        if (action == MotionEvent.ACTION_DOWN) {
            drawing = !inSquare(x, y);
            if (drawing) {
                segments.add(new float[] { x, y, x, y });
            } else {
                segments.clear();
            }
            lastX = x;
            lastY = y;
            invalidate();
        } else if (action == MotionEvent.ACTION_MOVE && drawing) {
            segments.add(new float[] { lastX, lastY, x, y });
            // The new segment's box, out by its half width and a pixel for the edge's soft fringe.
            int reach = (int) (span / (1 << 8)) + 2;
            dirty.set((int) Math.min(lastX, x) - reach, (int) Math.min(lastY, y) - reach, (int) Math.max(lastX, x) + reach, (int) Math.max(lastY, y) + reach);
            lastX = x;
            lastY = y;
            invalidate(dirty);
        }
        return true;
    }

    // Says whether a point lies in the clear square, the one drawn in onDraw.
    private boolean inSquare(float x, float y) {
        float side = span / (1 << 4);
        return x >= width - side * 2f && x <= width - side && y >= side && y <= side * 2f;
    }
}
