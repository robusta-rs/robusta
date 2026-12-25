## Goals

In no specific order:

- Better performance
- Lower memory usage
- More test coverage
- Better conformance with existing tools and specifications

## Robusta CLI & Plugins

### Release Robusta

- Run [Prepare Release Apps](https://github.com/robusta-rs/robusta/actions/workflows/prepare_release_apps.yml), which opens the release pull request
  - Runs automatically every Saturday at 4am UTC
  - Starts the website's [Release](https://github.com/robusta-rs/website/actions/workflows/release.yml), which opens a pull request there with the generated references
- Approve the `release` environment on the page of the [Release Apps](https://github.com/robusta-rs/robusta/actions/workflows/release_apps.yml) run, which then publishes the Homebrew formula and the winget manifest
  - Run by hand without a publishing input, Release Apps builds and tests the release and publishes nothing

### E2E Testing

- Run [Robusta Ecosystem CI](https://github.com/robusta-rs/robusta-ecosystem-ci/actions/workflows/robusta-ci.yml)

## Publish Artifacts

- Run [Release Apps](https://github.com/robusta-rs/robusta/actions/workflows/release_apps.yml) from the `robusta_v<version>` tag with `publish_maven_central`, then with `publish_gradle_plugin_portal`
  - Each run waits for a maintainer to approve the `release` environment on its page
  - The final Publish action in the Central Portal is manual and cannot be undone
  - The Gradle plugin fetches its binary jars from Maven Central, so run the Gradle Plugin Portal upload only once the Central deployment is published
