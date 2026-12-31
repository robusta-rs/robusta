class SecondSuperclass extends A, B<String>, C {}
class RepeatedExtends extends A extends B {}
class RepeatedImplements implements A implements B, C {}
class RepeatedPermits permits A permits B {}
class ExtendsAfterImplements implements A extends B {}
class ExtendsAfterPermits permits A extends B {}
class ImplementsAfterPermits permits A implements B {}
interface InterfaceImplements implements A {}
interface InterfaceRepeatedExtends extends A, B extends C {}
interface InterfaceExtendsAfterPermits permits A extends B, C {}
enum EnumRepeatedImplements implements A implements B { ONE }
record RecordRepeatedImplements() implements A implements B {}
