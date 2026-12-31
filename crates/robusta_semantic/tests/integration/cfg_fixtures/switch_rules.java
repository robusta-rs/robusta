class SwitchRules {
    void run(Object value) {
        switch (value) {
            case Integer number when number > 0 -> first();
            case String text -> {
                if (text.isEmpty()) break;
                second();
            }
            case null -> throw new Error();
            default -> last();
        }
    }
}
