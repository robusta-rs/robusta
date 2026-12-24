plugins {
    id("robusta.java-setup")
    `java-test-fixtures`
}

// Both plugin jars hold this module's classes and it is not published, so it can have no
// dependencies.
sourceSets.main {
    java.srcDir("src/main/generated")
}
