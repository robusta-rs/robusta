class ReturnInSwitchExpression {
    int f(int x) {
        return switch (x) {
            case 0:
                if (x > 0) return 1;
                yield 2;
            default: {
                switch (x) {
                    case 1 -> { return 3; }
                }
                yield 4;
            }
        };
    }
}
