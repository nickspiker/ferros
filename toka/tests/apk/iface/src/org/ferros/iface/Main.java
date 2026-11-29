package org.ferros.iface;

import java.util.ArrayList;
import java.util.List;

// Interface calls and interface type tests, each answer a number main checks.
public class Main {
    // Sums the shapes' areas thru the interface.
    static float total(Shape[] shapes) {
        float t = 0f;
        for (Shape s : shapes) {
            t += s.scaled(2f);
        }
        return t;
    }

    // The thing's id where it is named, else -1.
    static int named(Object o) {
        if (o instanceof Named) {
            return ((Named) o).id();
        }
        return -1;
    }

    // A library list used thru its interface.
    static int listed() {
        List<Object> l = new ArrayList<Object>();
        l.add(new Square(2f));
        l.add(new Circle(1f));
        return l.size();
    }

    // Runs each and throws if any answer is wrong.
    public static void main() {
        Shape[] shapes = new Shape[] { new Square(1f), new Circle(2f) };
        if (total(shapes) != 2f * (1f + 13f)) {
            throw new IllegalStateException();
        }
        if (named(shapes[0]) != 4 || named(shapes[1]) != -1) {
            throw new IllegalStateException();
        }
        Shape s = (Shape) (Object) shapes[1];
        if (s.area() != 13f || listed() != 2) {
            throw new IllegalStateException();
        }
    }
}
