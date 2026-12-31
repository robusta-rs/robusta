class SwitchExpression {
    int run(int mode) {
        while (next()) {
            int size = switch (mode) {
                case 1 -> 10;
                case 2 -> {
                    if (ready()) yield 20;
                    yield 30;
                }
                default -> throw new Error();
            };
            step(size);
        }
        return switch (mode) {
            case 1:
                first();
            default:
                yield 40;
        };
    }
}
