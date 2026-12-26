# F-Droid

[`me.majinnaibu.NextcloudFolderSync.yml`](./me.majinnaibu.NextcloudFolderSync.yml) is a draft of the build recipe for [F-Droid](https://f-droid.org). F-Droid builds apps itself, from a recipe in its own [fdroiddata](https://gitlab.com/fdroid/fdroiddata) repository, so the file here has no effect until it is submitted there.

The app's description, icon and screenshots are in [`fastlane/metadata/android/en-US`](../../fastlane/metadata/android/en-US), where F-Droid looks for them in the tagged source. The Google Play listing uses the same files.

## Submitting the app

This needs a published GitHub release that contains the Android app.

1. Replace the `@…@` placeholders. All values are in the summary of the CI run that built the release ("Android app …"), except the commit, which is the full hash of the release tag's commit (`git rev-parse v0.3.0^{commit}`):

   | Placeholder | Value |
   |---|---|
   | `@VERSION@`, `@VERSION_CODE@` | The version without `v`, and its version code (also in the release's `android-version.json`) |
   | `@COMMIT@` | The full commit hash |
   | `@RUST_VERSION@`, `@CARGO_NDK_VERSION@` | The versions CI built the release with |
   | `@CERTIFICATE_SHA256@` | The SHA-256 fingerprint of the signing certificate, in lower case and without colons |

2. Fork fdroiddata on GitLab, add the file as `metadata/me.majinnaibu.NextcloudFolderSync.yml`, and check it with `fdroid lint` and `fdroid build`. **The recipe has not been run on F-Droid's build server yet**, so expect to adjust it.
3. Open a merge request.

Once accepted, F-Droid finds later releases by reading `android-version.json` from the latest GitHub release. Prereleases are not picked up.

## Reproducible builds

With `Binaries` and `AllowedAPKSigningKeys`, F-Droid checks that its own build is identical to the APK in the GitHub release, and then publishes that APK with our signature. People can then switch between the two sources without reinstalling. If the builds cannot be made to match, remove both lines: F-Droid then signs its own build with its own key.

What the project does for this:

- `scripts/build-android.sh` removes the build machine's paths from the Rust library.
- `android/app/build.gradle.kts` leaves out the Git commit and the dependency list only Google can read.
- `Cargo.lock`, `libs.versions.toml` and the Gradle wrapper fix the versions of everything downloaded. The NDK version is fixed as well.

What must be the same for a matching build: the commit, the Rust and `cargo-ndk` versions, JDK 21, and the operating system (Linux x86-64, as in CI). Rust is not pinned; CI uses the current stable version and prints it. When Rust has moved on since the last release, the recipe's version has to be raised too.

To compare your own build with a release, build the tag without a signing key and let [apksigcopier](https://github.com/obfusk/apksigcopier) compare them:

```bash
(cd android && ./gradlew assembleRelease)
apksigcopier compare folder-sync-for-nextcloud-0.3.0.apk --unsigned android/app/build/outputs/apk/release/app-release-unsigned.apk
```
