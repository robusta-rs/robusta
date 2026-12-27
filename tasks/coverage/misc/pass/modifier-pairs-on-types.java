class ModifierPairsOnTypes {
    private static abstract strictfp class A {}
    strictfp abstract static @Deprecated private class B {}
    static abstract interface C {}
    abstract private @interface D {}
    static abstract sealed class E permits F {}
    static final class F extends E {}
}
