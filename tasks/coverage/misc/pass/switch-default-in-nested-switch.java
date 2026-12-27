class A {
    int f(int x, String s) {
        switch (x) {
            case 1:
            default:
                switch (x) { default: return switch (s) { case null, default -> 1; }; }
        }
    }
}
