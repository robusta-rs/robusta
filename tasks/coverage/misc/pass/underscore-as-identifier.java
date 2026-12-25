@interface Names {
    int _() default 0;
}

enum Constant { _ }

class record {}

@Names(_ = 1)
class _ {
    int _;

    _() {}

    void _() {
        int _[] = null;
    }

    <_> void _(_ value) {}

    record _(int _[]) { return null; }

    int names(int _) {
        _ = (int) _ + (_) - this._;
        _: for (;;) {
            if (_ < 1) continue _;
            break _;
        }
        Runnable reference = new _()::_;
        return _;
    }
}
