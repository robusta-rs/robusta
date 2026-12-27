class A {
    int groups(int x) { switch (x) { default: return 1; default: return 2; default: return 3; } }
    int rules(int x) { return switch (x) { default -> 1; default -> 2; }; }
    void apart(int x) { switch (x) { default -> {} case 1 -> {} default -> {} } }
    int nullFirst(String s) { return switch (s) { case null, default -> 1; default -> 2; }; }
    int nullSecond(String s) { return switch (s) { default -> 1; case null, default -> 2; }; }
}
