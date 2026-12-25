import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

class yield<T> {
    static class Nested {}
}

class YieldAsName {
    @Target(ElementType.TYPE_USE)
    @interface Marker {}

    static YieldAsName yield(Object... values) {
        return null;
    }

    void variables() {
        yield missing;
        yield one = null, two;
        yield three[] = null;
        yield[] four = null;
        yield<String> five;
        yield<yield<int[]>> six = null;
        yield @Marker [] seven;
        yield.Nested eight = null;
        yield yield = null;
        for (yield a = null; a != null; ) {}
    }

    void calls(int a, int b) {
        yield();
        yield(a);
        yield(a, b);
        yield (a);
        yield(a).calls(a, b);
        if (a < b) yield(a);
        else yield(b);
        Runnable block = () -> { yield(a); };
    }

    void labels() {
        yield: for (;;) {
            break yield;
        }
    }
}
