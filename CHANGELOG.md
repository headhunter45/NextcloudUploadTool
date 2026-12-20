# Changelog for v0.2.1

<!--
  Release notes for the next release. Write Markdown below this comment.
  Everything under the header (HTML comments excluded) becomes the GitHub release
  notes; a release with no notes is refused. The released version comes from the Git
  tag; CI warns if this header names a different version.
  After a release, reset this file for the next version (see docs/releasing.md).
-->

## Fixed

- **Parallel uploads into a new folder no longer fail with `HTTP 423 Locked`.** Nextcloud briefly locks a folder while creating it, so two uploads creating the same folder at the same time could fail with `"/<folder>" is locked`. Folder creation now retries with a short backoff (up to about 8 seconds) before giving up.
- Fixed the CI build-status badge link in the README.

## Changed

- **Development builds report their own version.** Builds from commits after a release now show the next patch version with a `-dev` suffix (for example `nut 0.2.1-dev` after v0.2.0), worked out automatically from Git tags. Tagged release builds show the release version as before.
- **New release process.** Pushing a release tag now builds every CLI and desktop artifact into a draft GitHub release. A manually started Release workflow checks that CI passed, publishes the draft without rebuilding it, and then updates the website. Release notes come from this changelog, and `SHA256SUMS` now covers the desktop installers as well as the CLI archives. See [docs/releasing.md](https://github.com/headhunter45/NextcloudUploadTool/blob/develop/docs/releasing.md).
