interface InterfaceMethodPairs {
    default abstract void a();
    static default void b() {}
    private default void c() {}
    default private void d() {}
}
