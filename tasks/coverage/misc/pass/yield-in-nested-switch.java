import java.util.function.Supplier;

class YieldInNestedSwitch {
    int f(int x) {
        return switch (x) {
            default -> {
                switch (x) {
                    case 0 -> { yield 1; }
                }
                Supplier<Integer> lambda = () -> switch (x) {
                    default -> { yield 2; }
                };
                yield lambda.get();
            }
        };
    }
}
