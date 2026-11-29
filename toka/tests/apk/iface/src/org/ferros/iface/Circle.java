package org.ferros.iface;

// A circle: a shape only, its scaled area inherited from a base that implements the interface.
class Circle extends Round {
    Circle(float r) {
        super(r);
    }

    public float area() {
        return 3.25f * r * r;
    }
}
