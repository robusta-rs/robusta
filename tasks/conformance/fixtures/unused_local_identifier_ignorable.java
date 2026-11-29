// robusta-fixture: rule=unused-local-variable
class UnusedLocalIdentifierIgnorable {
    void method() {
        int coun\u200Ct;
        count = 1;
        int stale;
    }
}
