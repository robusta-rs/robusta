abstract class Account {
    abstract void close() {}

    native long balance() {
        return 0;
    }
}
interface Ledger {
    void open() {}

    abstract void close() {}

    <T> T find(Class<T> type) {
        return null;
    }
}
