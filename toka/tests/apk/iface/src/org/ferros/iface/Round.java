package org.ferros.iface;

// An abstract shape with a radius, which gives its subclasses scaled.
abstract class Round implements Shape {
    protected final float r;

    Round(float r) {
        this.r = r;
    }

    public float scaled(float k) {
        return area() * k;
    }
}
