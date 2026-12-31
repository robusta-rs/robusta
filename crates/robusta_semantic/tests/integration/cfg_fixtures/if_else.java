class IfElse {
    void run(int mode, Object value) {
        if (mode == 0) {
            first();
        }
        if (value instanceof String text) second();
        else third();
        last();
    }
}
