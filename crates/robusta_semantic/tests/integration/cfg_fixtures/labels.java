class Labels {
    void run() {
        done: {
            if (ready()) break done;
            step();
        }
        outer: while (next()) {
            for (;;) {
                if (ready()) break outer;
                continue outer;
            }
        }
    }
}
