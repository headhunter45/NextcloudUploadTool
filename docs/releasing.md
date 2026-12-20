# Building & Releasing

This document describes how versions are computed, how CI builds release artifacts, and how a release is published. The workflows live in [`.github/workflows/`](../.github/workflows/).

---

## 1. Overview

Releasing has two stages:

1. **Draft.** Pushing a release tag (`vX.Y.Z`) makes CI test the tagged commit, build every CLI and GUI artifact, and put them in a **draft** GitHub release, with notes taken from `CHANGELOG.md`.
2. **Publish.** You start the **Release** workflow by hand. It checks the tag, CI, and draft, moves `main` and creates `releases/vX.Y.Z`, publishes the draft, and deploys the website.

Nothing is rebuilt when publishing, so the files people download are exactly the files CI built and tested. No workflow creates commits.

| Workflow | Runs on | What it does |
|---|---|---|
| [`ci.yml`](../.github/workflows/ci.yml) | Pushes and pull requests to `main`, `staging`, `develop`; `v*` tag pushes | Tests on Linux, macOS, and Windows and posts the `ci/gate` status. On a release tag, it also builds the release artifacts into a draft release |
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
2. **Merge into `develop`** and wait for CI to pass on that commit.
3. **Tag the commit on `develop` and push the tag:**
   ```bash
   git tag -a v0.2.1 -m "v0.2.1"
   git push origin v0.2.1
   ```
   CI runs for the tag, usually skipping the tests that already passed on `develop`, and builds the draft release. When it finishes, the run summary lists the draft's checksums.
4. **Check the draft** on the GitHub Releases page if you like.
5. **Publish:** go to **Actions → Release → Run workflow**, choose the `develop` branch, enter the tag (`v0.2.1`), and run it. The workflow:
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
   ./scripts/update-manifests.sh 0.2.1 path/to/SHA256SUMS
   ```

---

## 5. Repository Settings

The workflows rely on these GitHub settings:

- **Actions → General → Workflow permissions:** "Read and write permissions", so workflows can create releases, post commit statuses, and push `main` and release branches.
- **Environments → github-pages → Deployment branches and tags:** allow `develop`. Releases deploy through `release.yml` running on `develop`, so no tag rule is needed.
- **Pages → Source:** GitHub Actions.
- **Branch protection / rulesets (recommended):** require the `ci/gate` status on `develop` and `main`. If `main` is protected against direct pushes, allow GitHub Actions to bypass the rule, or `release.yml` cannot fast-forward it.

---

## 6. Troubleshooting

- **"Tag vX.Y.Z is not allowed to deploy to github-pages due to environment protection rules."** A Pages deploy was started from a tag. Deploys now come from `release.yml`, which must be run from `develop`.
- **The Release workflow says there is no draft, or the draft is incomplete.** The CI run for the tag hasn't finished, or one of its build jobs failed. Re-run the failed jobs in that CI run; they update the existing draft.
- **"Commit … builds as version A, not B."** The tagged commit carries another, greater release tag. Release that version, or delete the extra tag.
- **A prerelease MSI build fails.** Windows MSI versions allow only numeric prerelease suffixes. Use a numeric suffix (e.g. `v0.3.0-1`) for prereleases, or skip MSI for them.
- **A local build shows an unexpected version.** Run `scripts/compute-version.sh --explain` and check that the tags are fetched (`git fetch --tags`).
