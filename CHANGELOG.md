# Changelog for v0.2.2

<!--
  Release notes for the next release. Write Markdown below this comment.
  Everything under the header (HTML comments excluded) becomes the GitHub release
  notes; a release with no notes is refused. The released version comes from the Git
  tag; CI warns if this header names a different version.
  After a release, reset this file for the next version (see docs/releasing.md).
-->

## Fixed

- **Package manifests now carry every checksum.** The Homebrew cask and the winget desktop installer entry were left with placeholder checksums of zeros. `scripts/update-manifests.sh` now fills them in from `SHA256SUMS`, and it warns and exits with an error instead of quietly writing zeros when a checksum is missing.
- The README's CI badge now points at this repository and shows the status of `develop`.

## Changed

- **The Homebrew cask is Apple Silicon only**, matching the desktop builds that are published. Intel Macs can still install the `nut` CLI.
