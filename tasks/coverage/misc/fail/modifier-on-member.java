class ModifierOnMember {
    synchronized int a;
    native transient int b, c;
    transient volatile void d() {}
    default void e() {}
    static ModifierOnMember() {}
}
interface ModifierOnInterfaceMember {
    private int A = 1;
    final void b();
    strictfp void c();
    protected default void d() {}
}
@interface ModifierOnAnnotationMember {
    static int a();
    volatile int B = 1;
}
enum ModifierOnEnumMember {
    A;

    public ModifierOnEnumMember() {}
}
record ModifierOnRecordMember(int a) {
    final ModifierOnRecordMember {}

    native void b();
}
