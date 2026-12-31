public abstract sealed strictfp class ModifiersOnDeclarations permits Subclass {
    public static final int A = 1;
    protected transient volatile int b;

    protected ModifiersOnDeclarations(final int c) {}

    private static final synchronized strictfp void d() {}

    protected abstract void e();

    public native void g();

    void h(final int[] i) throws Exception {
        final int j = 0;
        for (final int k : i) {}
        for (final int k = 0; ; ) {
            break;
        }
        try (final AutoCloseable l = null) {
        } catch (final RuntimeException m) {
        }
        boolean n = (Object) i instanceof final int[] o;
    }

    protected static final record Point(int x) {
        public Point {}
    }

    private static strictfp enum Color {
        RED;

        private Color() {}
    }
}

non-sealed class Subclass extends ModifiersOnDeclarations {
    Subclass() {
        super(1);
    }

    protected void e() {}
}

abstract strictfp interface InterfaceModifiers {
    public static final int A = 1;

    public abstract void b();

    public default strictfp void c() {}

    private static strictfp void d() {}

    public static abstract sealed interface Nested permits Other {}

    public static final class Other implements Nested {}
}

abstract strictfp @interface AnnotationModifiers {
    public static final int A = 1;

    public abstract int b();
}
