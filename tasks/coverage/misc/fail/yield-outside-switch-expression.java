class YieldOutsideSwitchExpression {
    void method() {
        yield 1;
    }

    void switchStatement(int x) {
        switch (x) {
            default -> { yield 1; }
        }
    }

    int bodiesInSwitchExpression(int x) {
        return switch (x) {
            default -> {
                Runnable lambda = () -> { yield 1; };
                class Local {
                    { yield 2; }
                    Local() { yield 3; }
                    void method() { yield 4; }
                }
                record Point(int x) {
                    Point { yield 5; }
                }
                yield 6;
            }
        };
    }
}
