package org.ferros.iface;

// A square: a shape and a named thing.
class Square implements Shape, Named {
    private final float side;

    Square(float side) {
        this.side = side;
    }

    public float area() {
        return side * side;
    }

    public float scaled(float k) {
        return area() * k;
    }

    public int id() {
        return 4;
    }
}
