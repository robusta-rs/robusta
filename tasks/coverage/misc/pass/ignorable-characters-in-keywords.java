imp\u0000ort sta‌tic java.lang.Math.max;

sea\u0000led interface Shape perm‌its Circle {}

no\u0000n-sea‌led class\u0000 Circle implements Shape {}

rec\u0000ord Pair(in‌t first, int second) {}

cl‌ass IgnorableCharactersInKeywords {
    fin‌al boo\u0000lean yes = tr‌ue, no = fal\u0000se;
    int rec\u0000ord = 1;

    int select(Object value) {
        fo‌r (;;) {
            i\u0000f (value inst‌anceof Pair(int first, _\u0000)) ret\u0000urn first + record;
            bre‌ak;
        }
        va\u0000r result = swi‌tch (value) {
            case String text wh\u0000en text.isEmpty() -> 0;
            def‌ault -> { yie\u0000ld max(1, 2); }
        };
        return‌ result;
    }
}
