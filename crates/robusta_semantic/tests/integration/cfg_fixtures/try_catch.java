class TryCatch {
    void run() {
        try {
            try {
                step();
            } catch (IllegalStateException e) {
                first();
            } catch (IllegalArgumentException e) {
                throw e;
            }
        } catch (RuntimeException e) {
            last();
        }
        after();
    }
}
