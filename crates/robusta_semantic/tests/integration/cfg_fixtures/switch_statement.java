class SwitchStatement {
    void run(int mode) {
        switch (mode) {
            case 1:
                first();
                break;
            case 2, 3:
                second();
            case 4:
            default:
                last();
        }
        switch (mode) {
            case 1:
                first();
        }
    }
}
