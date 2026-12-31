class While {
    int run() {
        while (next()) {
            if (done()) return 1;
            if (skipped()) continue;
            step();
        }
        return 3;
    }
}
