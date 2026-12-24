// The parser accepts every modifier before a local class.
class LocalClassModifiers {
    void f() {
        class Local0 {}
        @Marker class Local1 {}
        public class Local2 {}
        protected class Local3 {}
        private class Local4 {}
        abstract class Local5 {}
        default class Local6 {}
        static class Local7 {}
        final class Local8 {}
        native class Local9 {}
        strictfp class Local10 {}
        synchronized class Local11 {}
        transient class Local12 {}
        volatile class Local13 {}
        sealed class Local14 {}
        non-sealed class Local15 {}
    }
}
