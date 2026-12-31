abstract final class AbstractFinal {}
final abstract class FinalAbstract {}
sealed final class SealedFinal {}
non-sealed sealed class NonSealedSealed {}
class ModifierPairs {
    final static abstract class FinalStaticAbstract {}
    final volatile int a = 0;
    volatile final int b = 0;
    native strictfp void c();
    strictfp native void d();
}
