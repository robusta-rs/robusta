abstract class Parts {
    static final Runnable TASK = () -> step(), EMPTY = null;
    int size;

    static {
        first();
    }

    {
        size = 1;
    }

    Parts() {
        super();
        if (size == 0) return;
        run(() -> {
            second();
        });
        last();
    }

    abstract void absent();

    void anonymous() {
        try {
            new Object() {
                int inner = 1;

                void method() {
                    throw new Error();
                }
            };
        } finally {
            last();
        }
    }

    enum Mode {
        PLAIN,
        CALLED(create(() -> first())),
        EXTENDED {
            void method() {
                second();
            }
        };

        Mode() {}

        Mode(Object value) {}
    }

    record Range(int low, int high) {
        Range {
            check(low);
        }
    }
}
