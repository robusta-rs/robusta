abstract class Account {
    abstract void close();

    native long balance();

    void open() {}
}

interface Ledger {
    void open();

    abstract void close();

    default void reset() {}

    static void audit() {}

    private void log() {}
}
