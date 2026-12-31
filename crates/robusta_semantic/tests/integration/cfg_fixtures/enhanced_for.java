class EnhancedFor {
    void run(int[] values) {
        for (int value : values) {
            if (value == 0) break;
            if (value == 1) continue;
            step(value);
        }
        last();
    }
}
