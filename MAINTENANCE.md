## Goals

In no specific order:

- Better performance
- Lower memory usage
- More test coverage
- Better conformance with existing tools and specifications

## Robusta CLI & Plugins

### Release Robusta

- Run [Prepare Release Apps](https://github.com/robusta-rs/robusta/actions/workflows/prepare_release_apps.yml)
  - Runs automatically every Saturday at 4am UTC

### E2E Testing

- Run [Robusta Ecosystem CI](https://github.com/robusta-rs/robusta-ecosystem-ci/actions/workflows/robusta-ci.yml)

## Publish Artifacts

- Run [Release Apps](https://github.com/robusta-rs/robusta/actions/workflows/release_apps.yml) from the `robusta_v<version>` tag with `publish_maven_central`, then with `publish_gradle_plugin_portal`
  - Without a publishing input, it builds and tests the release and publishes nothing
  - The final Publish action in the Central Portal is manual and cannot be undone
  - The Gradle plugin fetches its binary jars from Maven Central, so run the Gradle Plugin Portal upload only once the Central deployment is published
