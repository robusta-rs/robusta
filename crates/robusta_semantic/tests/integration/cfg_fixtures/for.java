class For {
    void run() {
        for (int i = 0; i < 10; i++) {
            if (skipped(i)) continue;
            step(i);
        }
        for (;;) {
            break;
        }
    }
}
