class EnhancedForSeveralVariables {
    void method(int[] numbers) {
        for (int first, second : numbers) {}
        for (final int first = 1, second[] : numbers) {}
    }
}
