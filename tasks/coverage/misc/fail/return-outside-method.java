class ReturnOutsideMethod {
    static {
        if (true) return;
    }

    {
        if (true) return;
    }

    void method() {
        record Range(int start, int end) {
            Range {
                if (start < end) return;
            }
        }
    }

    Runnable initializerInLambda = () -> {
        new Object() {
            {
                if (true) return;
            }
        };
    };
}
