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
- Merge the pull request, which runs [Release Apps](https://github.com/robusta-rs/robusta/actions/workflows/release_apps.yml)
  - Tags the merge commit and creates the GitHub release
  - Then waits for a maintainer to approve the `release` environment on the run's page before it publishes the Homebrew formula and the winget manifest
  - Run by hand without a publishing input, it builds and tests the release and publishes nothing

### E2E Testing

- Run [Robusta Ecosystem CI](https://github.com/robusta-rs/robusta-ecosystem-ci/actions/workflows/robusta-ci.yml)
  - The label `run-robusta-ecosystem-ci` runs it on a pull request and comments the result there; Prepare Release Apps adds the label

## Publish Artifacts

- Run [Release Apps](https://github.com/robusta-rs/robusta/actions/workflows/release_apps.yml) from the `robusta_v<version>` tag with `publish_maven_central`, then with `publish_gradle_plugin_portal`
  - Each run waits for a maintainer to approve the `release` environment on its page
  - The final Publish action in the Central Portal is manual and cannot be undone
  - The Gradle plugin fetches its binary jars from Maven Central, so run the Gradle Plugin Portal upload only once the Central deployment is published
