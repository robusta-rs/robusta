## Goals

In no specific order:

- Better performance
- Lower memory usage
- More test coverage
- Better conformance with existing tools and specifications

## Robusta CLI & Plugins

### Release Robusta

- Run [Prepare Release Apps](https://github.com/robusta-rs/robusta/actions/workflows/prepare_release_apps.yml), which opens the release pull request with [cargo-release-oxc](https://github.com/oxc-project/cargo-release-oxc)
  - Runs automatically every Saturday at 4am UTC
  - Bumps the version in the files `oxc_release.toml` lists and writes their `CHANGELOG.md`, grouped by `cliff.toml`
  - The CLI, the Gradle plugin, and the Maven coordinates all read the version in `apps/robusta/Cargo.toml`
  - Starts the website's [Release](https://github.com/robusta-rs/website/actions/workflows/release.yml), which opens a pull request there with the generated references
- Merge the pull request, which runs [Release Apps](https://github.com/robusta-rs/robusta/actions/workflows/release_apps.yml)
  - Runs when a push to `main` changes the version, and by hand without publishing the plugins
  - Builds and tests the five native executables, their install scripts, the Homebrew formula, the winget manifest, the five jars that publish them, and the two plugin jars
  - On the push, tags the merge commit `robusta_v<version>` and creates its GitHub release with the notes `cliff.toml` groups, the native executables, their checksums, the `install.sh` and `install.ps1` scripts, and the license
  - Installs that release with its install scripts on Windows, Linux, and macOS, and runs it on a Java file
  - Then waits for a maintainer to approve the `release` environment on the run's page
  - Once approved, pushes the formula, filled in with the release's checksums, to [robusta-rs/homebrew-java](https://github.com/robusta-rs/homebrew-java)
  - And submits the winget manifest, filled in the same way, to [microsoft/winget-pkgs](https://github.com/microsoft/winget-pkgs) with `wingetcreate`

### E2E Testing

- Run [Robusta Ecosystem CI](https://github.com/robusta-rs/robusta-ecosystem-ci/actions/workflows/robusta-ci.yml)
  - The label `run-robusta-ecosystem-ci` runs it on a pull request and comments the result there; Prepare Release Apps adds the label

### Local Rehearsal

- Download the five native artifacts from a Release Apps run into one directory and build the functional-test fake with `cargo build --locked --bin robusta_plugin_fake`, then from `jvm/` run

```bash
./gradlew clean check publicationTest validatePlugins verifyBinaryJars \
  -Prelease=true \
  -ProbustaBinariesDirectory=<directory> \
  "-ProbustaFakeExecutable=$PWD/../target/debug/robusta_plugin_fake" \
  -Drobusta.real.bundled=true
```

- Install JDK 8 and 11 and add `-PrequireAllConsumerJvms=true` to rehearse the full consumer JVM matrix

## Publish Artifacts

- Run [Release Apps](https://github.com/robusta-rs/robusta/actions/workflows/release_apps.yml) from the `robusta_v<version>` tag with `publish_maven_central`, then with `publish_gradle_plugin_portal`
  - Nothing is uploaded unless both plugins were assembled and tested
  - Each run then waits for a maintainer to approve the `release` environment on its page
  - The binary jars and both plugins upload as one Central deployment, whose final Publish action in the Central Portal is manual and cannot be undone
  - The Gradle plugin fetches its binary jars from Maven Central, so run the Gradle Plugin Portal upload only once that deployment is published
  - After the Gradle Plugin Portal upload, runs both plugins from their public repositories on Windows, Linux, and macOS

## Update Publication Secrets

- `MAVEN_CENTRAL_USERNAME`, `MAVEN_CENTRAL_PASSWORD` — Central Portal upload
- `MAVEN_SIGNING_KEY`, `MAVEN_SIGNING_PASSWORD` — in-memory PGP signing of the Central deployment
- `GRADLE_PUBLISH_KEY`, `GRADLE_PUBLISH_SECRET` — Gradle Plugin Portal upload
- `HOMEBREW_TAP_TOKEN` — push to the `robusta-rs/homebrew-java` tap
- `WINGET_TOKEN` — a classic token with `public_repo` scope, which opens the manifest's pull request to `microsoft/winget-pkgs` from its owner's fork
