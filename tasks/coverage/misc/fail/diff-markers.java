// Adapted from https://github.com/oxc-project/oxc/blob/ee7d14d6c40d03b0f287bc66834bdf4ec95167ca/tasks/coverage/misc/fail/diff-markers.js

// Test case for git conflict markers detection
//
// NOTE: Parser stops at the first conflict marker encountered (fatal error),
// so only the first conflict in this file will be reported.
// Subsequent conflicts are included for completeness but won't be tested
// until the earlier conflicts are removed.

class DiffMarkers {
    int test() {
<<<<<<< HEAD
        int x = 1;
=======
        int y = 2;
>>>>>>> branch
        return x;
    }

    // Test with diff3 format
    int test2() {
<<<<<<< HEAD
        int a = 1;
||||||| parent
        int b = 2;
=======
        int c = 3;
>>>>>>> branch
        return a;
    }

    // Test in enum-like structure
    enum Values {
<<<<<<< HEAD
        X,
=======
        Y;
>>>>>>> branch
    }

    // Test incomplete conflict (only start marker)
    boolean test3() {
<<<<<<< HEAD
        boolean incomplete = true;
        return incomplete;
    }

    // Test nested conflicts (only outermost conflict will be detected)
    void nested() {
<<<<<<< OUTER
        int outer = 1;
<<<<<<< INNER
        int inner = 2;
=======
        int innerAlt = 3;
>>>>>>> INNER
=======
        int outerAlt = 4;
>>>>>>> OUTER
    }

    // Test different lexer contexts for >>>>>>>
    // Context 1: After expression (may lex as shift tokens)
    int expr = a
>>>>>>> branch

    // Context 2: At member start
>>>>>>> branch

    // Context 3: After binary operator
    int y = 1 >>
>>>>>>> branch
}
