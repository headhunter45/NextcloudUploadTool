# Building & Releasing

This document describes how versions are computed, how CI builds release artifacts, and how a release is published. The workflows live in [`.github/workflows/`](../.github/workflows/).

To set up the same system in another repository, give an agent the [release system setup template](templates/release-system-setup.md).

---

## 1. Overview

Releasing has two stages:

1. **Draft.** Pushing a release tag (`vX.Y.Z`) makes CI test the tagged commit, build every CLI and GUI artifact and the [Android app](#7-android), and put them in a **draft** GitHub release, with notes taken from `CHANGELOG.md`.
2. **Publish.** You start the **Release** workflow by hand. It checks the tag, CI, and draft, moves `main` and creates `releases/vX.Y.Z`, publishes the draft, and deploys the website.

Nothing is rebuilt when publishing, so the files people download are exactly the files CI built and tested. No workflow creates commits.

| Workflow | Runs on | What it does |
|---|---|---|
| [`ci.yml`](../.github/workflows/ci.yml) | Pushes and pull requests to `main`, `staging`, `develop`; `v*` tag pushes | Tests on Linux, macOS, and Windows, builds and tests the Android app, and posts the `ci/gate` status. On a release tag, it also builds the release artifacts into a draft release |
| [`release.yml`](../.github/workflows/release.yml) | Manual (**Run workflow** from `develop`, with the tag) | Validates the tag, publishes the draft, and deploys Pages |
| [`deploy.yml`](../.github/workflows/deploy.yml) | Pushes to `develop`; called by `release.yml`; manual | Builds and deploys the website to GitHub Pages |
| [`integration.yml`](../.github/workflows/integration.yml) | Pull requests touching the client/CLI; manual | End-to-end tests against a containerized Nextcloud |

---

## 2. Versions

Versions come from Git tags, computed by [`scripts/compute-version.sh`](../scripts/compute-version.sh). `nextcloud_client/build.rs` (which bakes the version into the CLI and GUI), `scripts/build-cli.sh`, `ci.yml`, and `release.yml` all call it, so every build agrees. Run `scripts/compute-version.sh --explain` to see how a version was chosen.

- **A tagged commit** uses its tag: `v0.2.0` → `0.2.0`. If a commit has several tags, the greatest unsuffixed one wins (`v0.3.0` beats `v0.3.0-rc1`).
- **An untagged commit** finds the greatest release tag reachable through *any* of its parents (tags on merged branches count), adds 1 to the patch number, and appends `-dev`: after `v0.2.0` every build is `0.2.1-dev`.
- **No tags** gives `0.0.1-dev`.

You never need to create `-dev` tags. One optional use: to make development builds show an upcoming minor or major version, tag a commit `vX.Y.0-dev` (e.g. `v0.3.0-dev`). Any `-dev` tag that is ahead of the next patch version is then used as-is. `-dev` tags are never released.

Setting the `NUT_VERSION` environment variable overrides the computed version for a build. CI uses this to pass one version to every build job.

CI checkouts need full history (`fetch-depth: 0`) so the tags are available; the script warns on shallow clones.

---

## 3. CHANGELOG.md

[`CHANGELOG.md`](../CHANGELOG.md) holds the notes for the **next** release. It starts with a header naming the version, followed by Markdown:

```markdown
# Changelog for v0.2.1

## Fixed

- Something that was broken.
```

- Everything under the header becomes the release notes. HTML comments (`<!-- ... -->`) are removed, so the file can carry instructions.
- A release with no notes is refused.
- The tag decides the released version. If the header names a different version, CI only warns.

[`scripts/changelog.sh`](../scripts/changelog.sh) reads the file: `get-version` prints the header's version and `notes` prints the release notes.

---

## 4. How to Release

1. **Write the release notes** in `CHANGELOG.md` and make sure the header names the version you are about to release.
2. **Merge into `develop`** (rebase or squash, since `develop` requires linear history) and wait for CI to pass on that commit.
3. **Tag the commit on `develop` and push the tag:**
   ```bash
   git tag -a v0.2.1 -m "v0.2.1"
   git push origin v0.2.1
   ```
   CI runs for the tag, usually skipping the tests that already passed on `develop`, and builds the draft release. When it finishes, the run summary lists the draft's checksums.
4. **Check the draft** on the GitHub Releases page if you like.
5. **Publish:** go to **Actions → Release → Run workflow**, choose the `develop` branch (not the tag), enter the tag (`v0.2.1`), and run it. The workflow:
   - refuses tags that don't look like `vX.Y.Z[-suffix]`, `-dev` tags, missing tags, and tags whose commit would build as another version
   - refuses commits without a successful `ci/gate` status
   - refuses if there is no complete draft release (one with `SHA256SUMS`)
   - refuses commits that are not on `develop`, or if `main` cannot be fast-forwarded to the tag
   - fast-forwards `main` to the tag and creates `releases/vX.Y.Z` from it
   - publishes the draft. Versions with a suffix (`-rc1`) are published as prereleases and are not marked "latest"
   - deploys the website with the new version's download links

   Every refusal explains why in the run summary. The workflow can be safely re-run after fixing the problem.
6. **After the release**, reset `CHANGELOG.md` for the next version (for example `# Changelog for v0.2.2` with no notes) and commit it to `develop`. No `-dev` tag is needed.
7. **Update the package manifests** in `packaging/` with the release checksums:
   ```bash
   gh release download v0.2.1 -p SHA256SUMS
   ./scripts/update-manifests.sh 0.2.1 SHA256SUMS && rm SHA256SUMS
   ```
   The script exits with status 3 and names the file if any checksum could not be found. Commit the `packaging/` changes to `develop`.

---

## 5. Repository Settings

The workflows rely on these GitHub settings:

- **Actions → General → Workflow permissions:** the default ("Read repository contents") is fine. Each workflow asks for the permissions it needs in its `permissions:` block (`contents: write` to create releases and push `main` and release branches, `statuses: write` for the CI statuses, `pages: write` and `id-token: write` for Pages), and that overrides the default.
- **Environments → github-pages → Deployment branches and tags:** allow `develop`. Releases deploy through `release.yml` running on `develop`, so no tag rule is needed.
- **Pages → Source:** GitHub Actions.
- **Rulesets on `main` and `develop`:** `release.yml` pushes `main` with the workflow token, so it must only ever need a fast-forward. Rules that block deletion, force pushes (non-fast-forward), and non-linear history are compatible. A rule that blocks direct pushes to `main` or requires pull requests is not, unless GitHub Actions can bypass it, and giving Actions a bypass lets every workflow skip every rule in that ruleset. Because `develop` requires linear history, merge pull requests with **Rebase and merge** or **Squash and merge**.
- **Release branches (`releases/*`):** the workflow token must be able to **create** them. Don't include them in a ruleset with a branch-creation rule that only admins can bypass. To protect release branches once they exist, use a separate ruleset with only deletion and non-fast-forward rules.
- **Secrets for the Android app:** see [Android](#7-android). Without them, releases are built without the app.
- **Required status check (recommended):** require the `ci/gate` status on pull requests into `develop` and `main`.

---

## 6. Troubleshooting

- **The Release workflow cannot push `main` or create `releases/vX.Y.Z` ("refusing to allow", "rule violations").** A ruleset blocks the workflow token; see [Repository Settings](#5-repository-settings). Fix the ruleset, or push the branch yourself as an admin (`git push origin vX.Y.Z:refs/heads/releases/vX.Y.Z`); the workflow accepts a release branch that already points at the tag.
- **"Tag vX.Y.Z is not allowed to deploy to github-pages due to environment protection rules."** A Pages deploy was started from a tag. Deploys now come from `release.yml`, which must be run from `develop`.
- **The Release workflow says there is no draft, or the draft is incomplete.** The CI run for the tag hasn't finished, or one of its build jobs failed. Re-run the failed jobs in that CI run; they update the existing draft.
- **"Commit … builds as version A, not B."** The tagged commit carries another, greater release tag. Release that version, or delete the extra tag.
- **A prerelease MSI build fails.** Windows MSI versions allow only numeric prerelease suffixes. Use a numeric suffix (e.g. `v0.3.0-1`) for prereleases, or skip MSI for them.
- **A local build shows an unexpected version.** Run `scripts/compute-version.sh --explain` and check that the tags are fetched (`git fetch --tags`).

---

## 7. Android

For a release tag, `ci.yml` also builds the Android app and adds three files to the draft:

- `folder-sync-for-nextcloud-<version>.apk`, for installing directly and for F-Droid's comparison
- `folder-sync-for-nextcloud-<version>.aab`, for uploading to Google Play
- `android-version.json`, which tells F-Droid about the new version

### Set up signing (once)

Android accepts an update only if it is signed with the same key as the installed app. **If you lose the key or its password, nobody can update the app any more**; they would have to uninstall it and start over. Keep a backup of both outside GitHub, which never shows a secret again.

1. Create the key on your computer, outside the repository. It asks for a password and your name; the name becomes part of the app's public certificate, so enter only what may be public.
   ```bash
   keytool -genkeypair -keystore ~/folder-sync-release.jks -storetype PKCS12 -alias folder-sync -keyalg RSA -keysize 4096 -validity 10000
   ```
2. Add these under **Settings → Secrets and variables → Actions → New repository secret**, or with the commands below, which ask for the passwords:

   | Secret | Value |
   |---|---|
   | `ANDROID_KEYSTORE_BASE64` | The keystore file, Base64-encoded |
   | `ANDROID_KEYSTORE_PASSWORD` | Its password |
   | `ANDROID_KEY_ALIAS` | `folder-sync` |
   | `ANDROID_KEY_PASSWORD` | Only if the key has a password of its own |

   ```bash
   base64 < ~/folder-sync-release.jks | gh secret set ANDROID_KEYSTORE_BASE64
   ```
   ```bash
   gh secret set ANDROID_KEYSTORE_PASSWORD
   ```
   ```bash
   gh secret set ANDROID_KEY_ALIAS --body folder-sync
   ```

If none of the secrets are set, CI warns and builds the release without the Android app. If only some are set, the job fails.

After the first release, compare the certificate fingerprint in the CI run's summary with your key's (`keytool -list -v -keystore ~/folder-sync-release.jks`). It must stay the same in every release.

### Version codes

Android compares a number, not the version name. `android/app/build.gradle.kts` computes it from the version: `1.2.3` is `1020399` and `1.2.3-rc4` is `1020304`, so a release replaces its own release candidates. Minor and patch numbers must stay below 100 and prerelease numbers below 99. Only the number at the end of a suffix counts, so don't start again at 1 when going from `-beta2` to `-rc1`.

### Build a signed APK yourself

```bash
export NUT_ANDROID_KEYSTORE=~/folder-sync-release.jks NUT_ANDROID_KEY_ALIAS=folder-sync
read -rs NUT_ANDROID_KEYSTORE_PASSWORD && export NUT_ANDROID_KEYSTORE_PASSWORD NUT_ANDROID_KEY_PASSWORD="$NUT_ANDROID_KEYSTORE_PASSWORD"
(cd android && ./gradlew --no-configuration-cache assembleRelease)
```

The APK is in `android/app/build/outputs/apk/release`. Without these variables it is not signed.

### Stores

- **F-Droid:** [`packaging/fdroid`](../packaging/fdroid/README.md) has the build recipe and how to submit it.
- **Google Play:** [`packaging/play-store`](../packaging/play-store/README.md) has a draft of the listing and the declarations.
- Descriptions, icon and screenshots for both are in [`fastlane/metadata/android/en-US`](../fastlane/metadata/android/en-US).

**Developer verification.** Google is starting to require that apps on certified Android devices come from a developer whose identity it has verified, also when they are not installed from Play. It began on September 30, 2026 with participating stores in four countries and is to cover all apps worldwide in 2027. To keep the APK installable, register as a developer and register the app ID `me.majinnaibu.NextcloudFolderSync` with your key; see [Google's page](https://developer.android.com/developer-verification) for the current state.
