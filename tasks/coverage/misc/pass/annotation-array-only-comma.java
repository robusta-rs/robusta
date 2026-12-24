@A(value = {,})
class C {
    @SuppressWarnings({,}) int e = 0;

    @interface B {
        int[] value() default {,};
    }
}
