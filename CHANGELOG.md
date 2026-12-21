# Changelog for v0.2.2

<!--
  Release notes for the next release. Write Markdown below this comment.
  Everything under the header (HTML comments excluded) becomes the GitHub release
  notes; a release with no notes is refused. The released version comes from the Git
  tag; CI warns if this header names a different version.
  After a release, reset this file for the next version (see docs/releasing.md).
-->

## Fixed

- **Files and folders with `#`, `?` or `%` in their names upload correctly.** Previously everything from a `#` or `?` onward was dropped, so `report#1.pdf` was uploaded as `report` (and `report#2.pdf` then overwrote it), and a `%` could turn into a different character. Each part of the remote path is now encoded on its own, for single uploads, chunked uploads and folder creation, in both the CLI and the desktop app.
- **Package manifests now carry every checksum.** The Homebrew cask and the winget desktop installer entry were left with placeholder checksums of zeros. `scripts/update-manifests.sh` now fills them in from `SHA256SUMS`, and it warns and exits with an error instead of quietly writing zeros when a checksum is missing.
- The README's CI badge now points at this repository and shows the status of `develop`.

## Added

- **`nut sync` command.** `nut sync <LOCAL> <REMOTE>` syncs a local folder with a Nextcloud folder in one run, for servers with only shell access and for cron jobs. Choose the direction with `--mode` (`upload`, `download`, `two-way`, `upload-mirror`, `download-mirror`), opt in to deleting with `--delete`, and choose how conflicts are settled with `--conflict`. `-n` shows what would happen, `-i` lists each change, `--json` prints a machine-readable result, and `--exclude`, `--include` and `--exclude-from` filter paths in rsync style. Each folder pair remembers its last-synced state in the `nut` config folder, overlapping runs of the same pair are refused, and distinct exit statuses tell scripts whether files failed, conflicts are waiting, or another run is in progress. See [the CLI reference](https://github.com/headhunter45/NextcloudUploadTool/blob/develop/docs/cli-reference.md#3-nut-sync).
- **Sync executor.** The sync engine can now carry out a plan: it transfers files several at a time, records each file only after it succeeds, keeps going when one file fails, and reports a summary of uploads, downloads, deletions, conflicts, skipped files and errors. Conflicts follow the pair's policy, and "keep both" saves the other version as `name (conflict YYYY-MM-DD HHMMSS).ext`. Files changed after the scan are never overwritten or deleted; they are picked up on the next run. A missing local or server folder stops the sync instead of being treated as empty. Runs can be cancelled and report progress as they go.
- **Remote file operations for sync.** The client library can delete, move and rename files and folders on your Nextcloud. Moves never overwrite unless asked, and deleting something already gone is not an error. Uploads can be made conditional, "only if the server's copy is still the version I saw" or "only if nothing is there yet", so a file changed on the server after a sync was planned is detected instead of overwritten. Uploads report the stored file's ETag and file id.
- **Resumable downloads.** The client library can download files from your Nextcloud with your account. A download goes to a temporary file and replaces the destination only once complete, an interrupted download picks up where it stopped on the next try, and if the file changed on the server in the meantime it starts over instead of mixing old and new data. Slow but steady transfers are never cut off; only one that stops receiving data fails.
- **Sync planner.** The sync engine can now compare the local folder, the server and the last-synced state and produce an itemized plan of uploads, downloads, folder creations, deletions and conflicts for each sync mode (upload-only, download-only, two-way and the two mirror modes) and delete policy. Files changed on both sides become conflicts resolved by the pair's policy (keep both, local wins, remote wins, newest wins, or defer) instead of one side silently winning. This is what `nut sync --dry-run` will show.
- **Sync engine foundations.** A new `nextcloud_sync` crate, shared by the upcoming `nut sync` command and the Android app, defines folder pairs (sync mode, delete and conflict policies, filters), a local file system abstraction with atomic writes, a SQLite database that remembers what each file looked like at the last sync, and rsync-style include/exclude rules that skip temporary and partial files by default.
- **Remote folder listing in the library.** `nextcloud_client` can now list a folder (`list_folder`), walk a folder tree (`list_tree`, one request per folder), and look up a single file or folder (`stat`), returning each entry's size, modification time, ETag, file id and permissions. Names with spaces, non-ASCII characters, `#`, `?` and `%` are handled, and a truncated server response is reported as an error instead of a shorter listing. This is groundwork for folder sync.
- **Release system setup template.** [docs/templates/release-system-setup.md](https://github.com/headhunter45/NextcloudUploadTool/blob/develop/docs/templates/release-system-setup.md) explains, step by step, how to set up this draft-then-publish release system in another repository, including projects not written in Rust.

## Changed

- **Uploaded files keep their original modification time.** `nut` and the desktop app now tell Nextcloud each file's local modification time, so uploads show when the file was last changed instead of when it was uploaded, as Nextcloud's own clients and web uploads do. Uploads from standard input are unchanged.
- **The `nextcloud_client` library now builds for Android.** Account storage takes a config directory and a pluggable secret store (`AccountStore`, `SecretStore`), login no longer opens a browser from inside the library, and a `rustls` feature replaces OpenSSL on mobile targets. Desktop keyring, config-directory and browser support moved behind a default `desktop` feature, so the CLI and desktop app behave as before.
- **The Homebrew cask is Apple Silicon only**, matching the desktop builds that are published. Intel Macs can still install the `nut` CLI.
