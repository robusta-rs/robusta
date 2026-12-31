private static class TopLevelClass {}
final interface TopLevelInterface {}
abstract final enum TopLevelEnum {}
abstract record TopLevelRecord() {}
final @interface TopLevelAnnotation {}
class ModifierOnType {
    transient class MemberClass {}
    private static final @Deprecated interface MemberInterface {}
}
interface ModifierOnInterfaceMemberType {
    private class PrivateClass {}
    protected enum ProtectedEnum {}
}
@interface ModifierOnAnnotationMemberType {
    private record PrivateRecord() {}
}
