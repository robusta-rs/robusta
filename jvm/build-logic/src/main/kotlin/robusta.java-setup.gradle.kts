import org.gradle.api.tasks.testing.logging.TestExceptionFormat

plugins {
    java
}

java {
    toolchain {
        languageVersion = JavaLanguageVersion.of(BUILD_JAVA_VERSION)
    }
    sourceCompatibility = JavaVersion.toVersion(PLUGIN_JAVA_VERSION)
    targetCompatibility = JavaVersion.toVersion(PLUGIN_JAVA_VERSION)
}

dependencies {
    testImplementation("org.junit.jupiter:junit-jupiter:6.1.3")
    testRuntimeOnly("org.junit.platform:junit-platform-launcher")
}

// Java 17 otherwise reads sources in the ANSI code page on Windows.
tasks.withType<JavaCompile>().configureEach {
    options.encoding = "UTF-8"
    options.release = BUILD_JAVA_VERSION
}

tasks.withType<Javadoc>().configureEach {
    options.encoding = "UTF-8"
}

tasks.compileJava {
    options.release = PLUGIN_JAVA_VERSION
}

tasks.withType<Test>().configureEach {
    useJUnitPlatform()
    testLogging {
        exceptionFormat = TestExceptionFormat.FULL
    }
}
