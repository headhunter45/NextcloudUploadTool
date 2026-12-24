# Template: Draft-Then-Publish Release System

**Audience:** an AI agent (or a person) setting up this build and release system in a different repository.
**Reference implementation:** [headhunter45/NextcloudUploadTool](https://github.com/headhunter45/NextcloudUploadTool), a Rust workspace with a CLI, a Tauri desktop app, and a GitHub Pages site. Its human-facing guide is [docs/releasing.md](../releasing.md).

Follow the steps in order. Do not copy the reference workflows wholesale: they contain Rust, Tauri, and Pages-specific jobs. Read them, keep the generic parts as described below, and replace the project-specific parts.

---

## 1. Goal

When you are done, the target repository works like this:

1. **Versions come from Git tags.** No version number is edited by hand. A tagged commit builds as its tag (`v1.4.0` → `1.4.0`). Every other commit builds as the next patch version with a `-dev` suffix (`1.4.1-dev`), computed from the tags reachable through all of its parents.
2. **CI runs on every push and pull request**, and on `v*` tag pushes. It posts one summary commit status (the *gate*, `ci/gate` in the reference) that everything else trusts.
3. **Pushing a release tag** (`vX.Y.Z` or `vX.Y.Z-suffix`, never `-dev`) makes CI test the tagged commit, build every release artifact, and attach them to a **draft** GitHub release whose notes come from `CHANGELOG.md`, with a `SHA256SUMS` file last.
4. **A manually started Release workflow**, run from the integration branch with the tag as input:
   - validates the tag,
   - requires the gate status to be `success` on the tagged commit,
   - requires a complete draft,
   - requires the commit to be on the integration branch, fast-forwards the default branch (`main`) to it, and creates `releases/vX.Y.Z`,
   - publishes the draft without rebuilding anything,
   - runs downstream publish steps (GitHub Pages in the reference).
5. **No workflow creates commits.** The files users download are exactly the files CI built and tested.

---

## 2. Prerequisites

- A GitHub repository where you (or the user) have admin rights, to change rulesets, environments, and Pages settings.
- The `gh` CLI, authenticated, for checking releases and settings.
- `bash`, `git`, and `awk` on the CI runners (all GitHub-hosted runners have them; on Windows use `shell: bash`).
- Full Git history in every job that computes a version (`actions/checkout` with `fetch-depth: 0`).
- An existing build for each artifact you will release. This system wraps your build; it does not replace it.

Ask the user before changing repository settings, creating tags, or pushing. Those are outward-facing actions.

---

## 3. Reference files

Read these before writing anything. Link to them; do not paste them into the target repository unchanged.

**Workflows** ([directory](https://github.com/headhunter45/NextcloudUploadTool/tree/develop/.github/workflows)):

| File | Role | Generic parts (keep) | Project-specific parts (replace) |
|---|---|---|---|
| [`ci.yml`](https://github.com/headhunter45/NextcloudUploadTool/tree/develop/.github/workflows/ci.yml) | Tests every push, PR, and `v*` tag; on a release tag builds the draft | Triggers; `test` → `ci-gate` status; skip-if-already-passed via Git notes (`refs/notes/ci`); `version` job (computes version, decides whether this run publishes a draft and whether it is a prerelease); `draft-release` job (creates or updates the draft from `CHANGELOG.md`, refuses if already published); `finalize-draft` job (uploads remaining artifacts, then `SHA256SUMS` over every asset) | The test matrix and toolchain setup; `build-cli` and `build-gui` jobs (targets, cross-compilation, Tauri, artifact names); the version-embedding check; syncing the version into `package.json` / `tauri.conf.json` / `Cargo.toml` |
| [`release.yml`](https://github.com/headhunter45/NextcloudUploadTool/tree/develop/.github/workflows/release.yml) | Manual publish | Almost all of it: run-from-branch check, tag validation, gate check, draft check, fast-forward of `main`, release-branch creation, publishing the draft, `make_latest` handling for prereleases | The downstream job at the end (`deploy-pages`), the gate context name, branch names |
| [`deploy.yml`](https://github.com/headhunter45/NextcloudUploadTool/tree/develop/.github/workflows/deploy.yml) | GitHub Pages build and deploy, also callable from `release.yml` | The `workflow_call` entry point with a `version` input; reading the version from the input, then the latest release, then tags | The site build itself (Node, Vite, the `web/` folder) |

**Scripts** (portable; copy them, then adjust names):

| File | Copy to |
|---|---|
| [`scripts/compute-version.sh`](https://github.com/headhunter45/NextcloudUploadTool/blob/develop/scripts/compute-version.sh) | `scripts/` |
| [`scripts/changelog.sh`](https://github.com/headhunter45/NextcloudUploadTool/blob/develop/scripts/changelog.sh) | `scripts/` |
| [`scripts/tests/`](https://github.com/headhunter45/NextcloudUploadTool/tree/develop/scripts/tests) (`run.sh`, `test-compute-version.sh`, `test-changelog.sh`) | `scripts/tests/` |
| [`.github/scripts/require-passing-build.sh`](https://github.com/headhunter45/NextcloudUploadTool/blob/develop/.github/scripts/require-passing-build.sh) | `.github/scripts/` |
| [`.github/scripts/release-info.sh`](https://github.com/headhunter45/NextcloudUploadTool/blob/develop/.github/scripts/release-info.sh) | `.github/scripts/` |
| [`.github/scripts/upload-release-assets.sh`](https://github.com/headhunter45/NextcloudUploadTool/blob/develop/.github/scripts/upload-release-assets.sh) | `.github/scripts/` |

Raw copies are at `https://raw.githubusercontent.com/headhunter45/NextcloudUploadTool/develop/<path>`.

---

## 4. Script contracts

Keep these contracts if you change the scripts; the workflows depend on them.

### `compute-version.sh`

- **Usage:** `scripts/compute-version.sh [--explain] [rev]`. `rev` defaults to `HEAD`. `--explain` prints the reasoning to stderr.
- **Output:** one line on stdout, the version without a leading `v` (`1.4.0`, `1.4.0-rc1`, `1.4.1-dev`).
- **Exit codes:** `0` success, `1` `rev` is not a commit, `2` bad usage.
- **Tag format:** `vMAJOR.MINOR.PATCH` (release) or `vMAJOR.MINOR.PATCH-suffix` (prerelease). Tags ending in `-dev` are development markers and never released. Other tags are ignored.
- **Rules:**
  1. A commit carrying release tags uses the greatest unsuffixed one; if it has only suffixed tags, the greatest suffixed one. `-dev` tags don't count here.
  2. Otherwise, take the greatest non-dev tag reachable from the commit through *any* parent (`git tag --merged REV`), add 1 to the patch number, and append `-dev`. If a reachable `-dev` tag is numerically greater than that result, use it as-is (this is how to announce a minor or major bump: tag `v1.5.0-dev`).
  3. With no reachable tags, print `0.0.1-dev`.
- **Ordering** is numeric (`v1.10.0` > `v1.9.0`), not lexical.
- **Environment:** works in the current directory's Git repository, falling back to the script's own repository. Warns on shallow clones.
- **Override:** the reference lets a `NUT_VERSION` environment variable win over the script, so CI computes the version once and passes it to every build job. Pick a project-specific name (for example `<PROJECT>_VERSION`).

### `changelog.sh`

- **File format:** `CHANGELOG.md` describes the *next* release only. First line is `# Changelog for vX.Y.Z`, followed by Markdown notes. HTML comments are stripped, so the file can carry instructions. Past release notes live in the GitHub releases, not in this file.
- **Usage:** `scripts/changelog.sh get-version` prints the header's version; `scripts/changelog.sh notes` prints the notes with comments removed, trailing whitespace trimmed, and blank runs collapsed.
- **Exit codes:** `0` success, `1` missing file, header, or notes (an empty body is an error), `2` bad usage.
- **Override:** `CHANGELOG_FILE` points at another file.
- **Policy:** the tag decides the released version. If the header disagrees, CI warns but releases the tagged version.

### `require-passing-build.sh` (the CI-check helper)

- **Required env:** `GH_TOKEN`, `REPOSITORY` (`owner/name`), `SHA`, `CHECK_CONTEXT` (the gate status name). Optional `LABEL` for messages.
- **Behavior:** reads the combined commit status for `SHA` and looks for `CHECK_CONTEXT`.
- **Exit codes:** `0` the status is `success`; `1` it is missing, `pending`, or failed. Each refusal writes a `::error` annotation and a job-summary section explaining what to do.

### `release-info.sh`

- **Required env:** `GH_TOKEN`, `REPOSITORY`, `TAG`.
- **Output:** `<release-id> draft`, `<release-id> published`, or `none`. It lists all releases because the REST API cannot look up a *draft* by tag.

### `upload-release-assets.sh`

- **Usage:** `upload-release-assets.sh <release-id> <file>...` with `GH_TOKEN` and `REPOSITORY` set.
- **Behavior:** replaces any asset with the same name, so re-running a failed job is safe.

---

## 5. Decisions and placeholders

Resolve each of these with the user (or from the repository) before writing workflows. Record the answers in the target repository's release documentation.

| Placeholder | Reference value | Question to answer |
|---|---|---|
| `<DEFAULT_BRANCH>` | `main` | Which branch shows the latest release? It only ever fast-forwards. |
| `<INTEGRATION_BRANCH>` | `develop` | Where is work merged and where are release tags created? The Release workflow must be run from here. |
| `<RELEASE_BRANCH_PREFIX>` | `releases/` | Where do per-release branches go (for hotfixes later)? Or are they not wanted? |
| `<GATE_CONTEXT>` | `ci/gate` | The name of the one commit status that means "CI passed". Must match in `ci.yml` and `release.yml`. |
| `<VERSION_ENV>` | `NUT_VERSION` | The environment variable that overrides the computed version. |
| `<ARTIFACTS>` | 5 CLI archives, macOS `.dmg` + `.app.tar.gz`, Windows `.msi` + `.exe`, Linux `.deb` + `.rpm` + `.AppImage` | Every file a release must contain. `SHA256SUMS` is always added last. |
| `<RELEASE_NAME>` | `Nextcloud Upload Tool vX.Y.Z` | The display name of each release. |
| Prerelease rule | Any suffix other than `-dev` is a prerelease and is not marked latest | Which suffixes are allowed? Do any build tools restrict them? (Windows MSI only accepts numeric prerelease suffixes.) |
| Extra publish targets | GitHub Pages | Pages, package registries (crates.io, npm, PyPI, Maven, Modrinth), app stores, container registries? Each becomes a job after `publish` in `release.yml`, plus any secrets it needs. |
| Promote or rebuild | Promote the draft | The reference never rebuilds at release time. Only rebuild if a target requires it (for example, signing that may only run on publish), and say so in the docs. |
| Required check on PRs | `ci/gate` on PRs into `develop` and `main` | Should the gate be a required status check? |

---

## 6. Setup steps

1. **Inventory the existing build.** List every artifact, the job that builds it, and where the build reads its version (manifest file, compiler flag, environment variable, build script). Note any version string that is edited by hand today.
2. **Add the scripts** from [section 3](#3-reference-files) and their tests. Make the test runner part of CI (the reference runs `scripts/tests/run.sh` on non-Windows runners). Run the tests locally.
3. **Wire the version into every build.** Every build must use `<VERSION_ENV>` if set, otherwise `scripts/compute-version.sh`. See [section 8](#8-adapting-to-non-rust-projects). Remove hand-edited version numbers, or leave them as placeholders the build overwrites.
4. **Add `CHANGELOG.md`** with a `# Changelog for vX.Y.Z` header naming the next release and an HTML comment explaining the format.
5. **Write `ci.yml`.** Start from the reference and keep, in this order:
   - triggers for branch pushes, pull requests, and `tags: ["v*"]`;
   - the test job(s), each posting a per-OS status and recording passes in `refs/notes/ci` so a tag push on an already-tested commit skips the tests (optional, but it saves a full run per release);
   - the gate job, `if: always()`, posting `<GATE_CONTEXT>` as success only when every test job succeeded;
   - the `version` job, which outputs `version`, `publish_release` (true only for a tag push that is not `-dev` and where the tag equals `v<computed version>`), and `prerelease`;
   - the `draft-release` job, gated on `publish_release` and a successful gate;
   - your build jobs, each with `<VERSION_ENV>` set from the `version` job, uploading into the draft (directly or as workflow artifacts);
   - the `finalize-draft` job, which uploads remaining artifacts, downloads every asset, and uploads `SHA256SUMS` last. `SHA256SUMS` is the marker that the draft is complete.
6. **Write `release.yml`.** It can stay nearly identical to the reference. Change branch names, `<GATE_CONTEXT>`, `<RELEASE_BRANCH_PREFIX>`, and the downstream job. Keep: `workflow_dispatch` with a `tag` input, `concurrency: release`, the run-from-`<INTEGRATION_BRANCH>` check, and the order *validate everything → change branches → publish → deploy*, so a refusal changes nothing.
7. **Move downstream publishing behind the release.** Remove tag triggers from deploy or publish workflows. Give each a `workflow_call` entry point with a `version` input, and call it from `release.yml` after `publish`.
8. **Configure GitHub** as in [section 7](#7-github-settings). Ask the user to make each change, or make it with their explicit approval.
9. **Document it.** Add a human-facing release guide (like the reference's [docs/releasing.md](../releasing.md)) with: how versions are chosen, the changelog format, the release steps, repository settings, and troubleshooting.
10. **Verify** with the checklist in [section 9](#9-verification-checklist), using prerelease tags (`v0.0.1-rc1`) so nothing is marked latest. Delete test releases and tags afterwards, with the user's approval.

---

## 7. GitHub settings

The workflows depend on these settings. Check each one with the user.

- **Actions → General → Workflow permissions:** the read-only default is fine. Each workflow declares what it needs in its `permissions:` block: `contents: write` (create releases, push `main` and release branches), `statuses: write` (commit statuses), `pages: write` and `id-token: write` (Pages).
- **Rulesets on `<DEFAULT_BRANCH>` and `<INTEGRATION_BRANCH>`:**
  - Compatible: blocking deletion, blocking force pushes (non-fast-forward), requiring linear history.
  - Incompatible: requiring pull requests or blocking direct pushes on `<DEFAULT_BRANCH>`, because `release.yml` pushes it with the workflow token. Adding GitHub Actions as a bypass actor lets *every* workflow skip *every* rule in that ruleset, so prefer not to.
  - With linear history required, merge PRs with **Rebase and merge** or **Squash and merge**.
- **Release branches:** the workflow token must be able to *create* `<RELEASE_BRANCH_PREFIX>*`. Keep them out of rulesets with a creation rule. To protect them after creation, use a separate ruleset with only deletion and non-fast-forward rules.
- **Required status check:** require `<GATE_CONTEXT>` on pull requests (recommended).
- **Pages → Source:** GitHub Actions (only if Pages is a target).
- **Environments → `github-pages` → Deployment branches and tags:** allow `<INTEGRATION_BRANCH>`. Deploys run from `release.yml`, which runs on that branch, so no tag rule is needed.
- **Secrets:** one per extra publish target (registry tokens, signing keys). Scope them to an environment when the target supports it.

---

## 8. Adapting to non-Rust projects

The model is language-independent. Two things change per stack: **where the version enters the build** and **where artifacts come from**.

| Stack | Inject the version | Artifacts |
|---|---|---|
| Rust (reference) | `build.rs` reads `<VERSION_ENV>` or runs the script and sets a compile-time env var (`cargo:rustc-env=…`) | `target/<triple>/release/…`, packaged per target |
| Node / TypeScript | `npm version --no-git-tag-version "$VERSION"` in CI before building, or `define` in the bundler config | `dist/`, `npm pack` tarball |
| Python | `hatch-vcs` / `setuptools-scm` (configure them to match the rules above), or write `_version.py` before `python -m build` | `dist/*.whl`, `dist/*.tar.gz` |
| Java / Kotlin (Gradle) | `version = providers.environmentVariable("<VERSION_ENV>").orElse(providers.exec { commandLine("bash", "scripts/compute-version.sh") }.standardOutput.asText.map { it.trim() }).get()` | `build/libs/*.jar` |
| Go | `go build -ldflags "-X main.version=$VERSION"` | the binaries, or GoReleaser output (disable its own publishing) |
| .NET | `dotnet build -p:Version=$VERSION` | `bin/Release/**`, `*.nupkg` |
| Containers | `--build-arg VERSION=$VERSION`, tag the image with the version | push to a registry from `release.yml`, not from the tag build |

Rules that apply to every stack:

- **Compute once.** The `version` job runs the script; build jobs receive the result through `<VERSION_ENV>`. Local builds run the script themselves.
- **Check the embedded version.** After each build, confirm the artifact reports the expected version (run `--version`, read the package metadata, or search the binary). In compiled languages, a short constant string may be split up by the optimizer and not appear as one string (the reference hit this on x86_64 macOS and fixed it with a dedicated marker constant kept alive with `std::hint::black_box`). Check for a marker designed to survive, not for an incidental string.
- **Package-manager metadata** that must contain the version (`package.json`, `tauri.conf.json`, `pyproject.toml`, `.csproj`) is written in CI before building, never committed.
- **Downstream publishers** (registries, stores) run from `release.yml` after `publish`, using the draft's files where possible.

---

## 9. Verification checklist

Use a prerelease version for tests. Each item names the expected result.

- [ ] `scripts/tests/run.sh` passes locally and in CI.
- [ ] `scripts/compute-version.sh --explain` on an untagged commit prints the next patch version with `-dev`, and each build artifact reports the same version.
- [ ] Pushing a `-dev` tag (for example `v0.0.2-dev`) runs CI but creates **no** release or draft.
- [ ] Pushing a release tag creates a **draft** release containing every artifact in `<ARTIFACTS>`, `SHA256SUMS`, and the notes from `CHANGELOG.md`. `sha256sum -c SHA256SUMS` passes on the downloaded files.
- [ ] Re-running a failed build job updates the same draft instead of creating a second one.
- [ ] Running the Release workflow from a branch other than `<INTEGRATION_BRANCH>` is refused.
- [ ] The Release workflow refuses a tag whose commit has no successful `<GATE_CONTEXT>` (an untested commit).
- [ ] The Release workflow refuses a tag whose commit is not on `<INTEGRATION_BRANCH>`.
- [ ] The Release workflow refuses a `-dev` tag and a tag with no draft.
- [ ] Each refusal leaves branches and releases unchanged and explains itself in the run summary.
- [ ] A valid run fast-forwards `<DEFAULT_BRANCH>`, creates `<RELEASE_BRANCH_PREFIX>vX.Y.Z` at the tag, publishes the release (prerelease if suffixed, not marked latest), and deploys Pages or the other targets with the new version.
- [ ] Re-running the Release workflow after a refusal that happened *after* `main` moved (for example, the release branch push failed) succeeds: a `main` that already contains the commit and a release branch already at the tag are accepted. Re-running after a successful publish is refused with "already published".

---

## 10. Troubleshooting

Problems the reference implementation actually hit:

- **"Tag vX.Y.Z is not allowed to deploy to github-pages due to environment protection rules."** A Pages deploy was triggered by a tag push. Remove tag triggers from the deploy workflow and call it from `release.yml`, which runs on `<INTEGRATION_BRANCH>`.
- **"No draft release exists for vX.Y.Z" while a draft is visible.** The tag was deleted or force-pushed after the draft was created, so GitHub renamed the draft's tag to `untagged-<hash>`. Point it back: `gh api -X PATCH repos/OWNER/REPO/releases/<id> -f tag_name=vX.Y.Z`. Then check that its assets came from the run for the current tag commit before publishing.
- **"This branch must not contain merge commits" when the Release workflow pushes `main`.** History between the old `main` and the tag contains merge commits from before linear history was required. The workflow token cannot bypass the ruleset. An admin pushes once (`git push origin vX.Y.Z^{commit}:refs/heads/main`), then re-runs the Release workflow, which accepts a `main` that already contains the commit. It won't recur once `main` has caught up.
- **The Release workflow cannot create `releases/vX.Y.Z`.** A ruleset with a creation rule covers the release branches; see [section 7](#7-github-settings). An admin can push the branch at the tag, and the workflow accepts it.
- **CI runs twice when the integration branch and the tag are pushed together.** The tag run starts before the branch run has recorded its pass in `refs/notes/ci`, so it can't skip the tests. Push the branch, wait for the gate, then push the tag. (Grouping CI concurrency by commit SHA for pushes is another option.)
- **The version check fails on one platform only.** See the note on optimizers in [section 8](#8-adapting-to-non-rust-projects).
- **Windows MSI build fails for a prerelease.** MSI versions only accept numeric prerelease suffixes. Use `vX.Y.Z-1`, or skip MSI for prereleases.
- **A local build shows an unexpected version.** Run `scripts/compute-version.sh --explain` and `git fetch --tags`. CI jobs need `fetch-depth: 0`.

---

## 11. Definition of done

- [ ] The scripts and their tests are in the target repository and pass in CI.
- [ ] Every build gets its version from `<VERSION_ENV>` or `compute-version.sh`; no version is edited by hand.
- [ ] `ci.yml`, `release.yml`, and any downstream workflows are in place, with the placeholders from [section 5](#5-decisions-and-placeholders) resolved.
- [ ] The GitHub settings in [section 7](#7-github-settings) are configured, or the user has been told exactly which ones to change.
- [ ] Every item in the [verification checklist](#9-verification-checklist) has passed, and test releases and tags have been cleaned up with the user's approval.
- [ ] The target repository has a human-facing release guide, and `CHANGELOG.md` is ready for the next release.
