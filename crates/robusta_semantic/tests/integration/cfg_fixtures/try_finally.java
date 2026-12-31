class TryFinally {
    void run() {
        try (var input = open(); output) {
            step();
        } finally {
            last();
        }
        try {
            return;
        } catch (RuntimeException e) {
            throw e;
        } finally {
            last();
        }
    }

    void caught() {
        while (next()) {
            try {
                break;
            } catch (RuntimeException e) {
                first();
            } finally {
                Runnable task = () -> last();
            }
        }
    }
}
