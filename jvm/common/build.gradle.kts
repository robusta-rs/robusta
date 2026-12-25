// Bundled into both plugins, so it takes no dependencies.
plugins {
    id("robusta.java-setup")
    `java-test-fixtures`
}

sourceSets.main {
    java.srcDir("src/main/generated")
}
