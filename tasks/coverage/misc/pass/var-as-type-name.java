import java.lang.annotation.ElementType;
import java.lang.annotation.Target;
import java.util.List;

class var {
    static class Nested {}
}

class VarAsTypeName<T extends var> extends var {
    @Target(ElementType.TYPE_USE)
    @interface Marker {}

    interface One { int apply(var value); }
    interface Many { int apply(var... values); }

    var field;
    var first, second[];
    var.Nested nested;
    List<var> list;
    List<? extends var> wildcard;

    var result(var parameter, var[] array, var dimensions[], var... rest) {
        return null;
    }

    Object expressions(Object value) {
        Object cast = (var) value;
        Object arrayCast = (var[]) value;
        boolean matches = value instanceof var;
        Object literal = var.class;
        List<var> argument = java.util.Collections.<var>emptyList();
        java.util.function.IntFunction<var[]> creation = var[]::new;
        return new var();
    }

    void variables(var[][] arrays) {
        var missing;
        var one = null, two;
        var three = null, four = null;
        var[] five = null;
        var six[] = {null};
        var @Marker [] seven;
        var.Nested eight = null;
        for (var a = null, b = null; a != b; ) {}
        for (var c; ; ) { break; }
        for (var d[] : arrays) {}
        for (var[] e : arrays) {}
    }

    void lambdas() {
        One one = (var value) -> 0;
        Many varargs = (var... values) -> values.length;
        Many annotated = (var @Marker ... values) -> values.length;
        Many dimensions = (var values[]) -> values.length;
        Many array = (var[] values) -> values.length;
    }
}
