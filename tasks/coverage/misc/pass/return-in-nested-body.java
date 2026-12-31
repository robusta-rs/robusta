class ReturnInNestedBody {
    ReturnInNestedBody() {
        return;
    }

    {
        Runnable lambda = () -> { return; };
        class Local {
            int method() { return 1; }
        }
    }

    record Range(int start, int end) {
        Range {
            Runnable lambda = () -> { return; };
        }
    }

    int switchExpression(int x) {
        return switch (x) {
            default -> {
                Runnable lambda = () -> { return; };
                class Local {
                    Local() { return; }
                    int method() { return 1; }
                }
                yield 2;
            }
        };
    }
}
