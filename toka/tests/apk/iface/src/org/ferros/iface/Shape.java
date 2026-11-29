package org.ferros.iface;

// A shape's area, and its area scaled: two selectors of one interface.
interface Shape {
    float area();

    float scaled(float k);
}
