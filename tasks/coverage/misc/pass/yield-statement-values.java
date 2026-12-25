class YieldStatementValues {
    int field;

    int values(int key, int a, int b) {
        return switch (key) {
            case 0: yield a;
            case 1: yield (a);
            case 2: yield (a) + b;
            case 3: yield a = b;
            case 4: yield ++a;
            case 5: yield --this.field;
            case 6: yield a++;
            case 7: yield -a;
            default: {
                int yield = 0;
                yield++;
                yield: for (;;) {
                    break yield;
                }
                yield yield;
            }
        };
    }
}
