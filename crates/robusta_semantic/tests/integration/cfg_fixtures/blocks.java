class Blocks {
    void run() {
        {
            step();
        }
        int count = 0;
        ;
        assert count == 0 : "count";
        synchronized (this) {
            count++;
        }
        class Local {}
        interface Contract {}
        enum Mode {}
        record Pair(int left, int right) {}
    }
}
