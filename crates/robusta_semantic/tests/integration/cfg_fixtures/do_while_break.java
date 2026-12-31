class DoWhileBreak {
    void run() {
        do {
            if (done()) break;
            if (skipped()) continue;
            step();
        } while (next());
        last();
    }
}
