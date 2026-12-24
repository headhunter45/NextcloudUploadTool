# Nextcloud Upload Tool (`nut`) — CLI Reference

The `nut` CLI provides a fast, pipe-friendly command-line interface for interacting with Nextcloud instances.

---

## Command Syntax

```bash
nut <COMMAND> [OPTIONS]
```

### Global Flags
- `-h`, `--help`: Print help documentation.
- `-V`, `--version`: Print version information.

---

## 1. `nut login`

Authenticates and saves a Nextcloud instance account into your operating system's native keychain.

```bash
nut login <SERVER_URL> [OPTIONS]
```

### Arguments
- `<SERVER_URL>`: The base URL of the Nextcloud instance (e.g. `https://cloud.example.com` or `http://localhost:8080/nextcloud`).

### Options
- `--label <LABEL>`: Optional friendly name for this account (e.g. `Work`, `Personal`, `Staging`).
- `--default <BOOL>`: Mark this account as the default active account (default: `true`).
- `--no-browser`: Do not attempt to launch a local browser. Prints the Login Flow v2 URL to stdout for copy-pasting (ideal for SSH sessions).
- `-m`, `--manual`: Interactively prompts for username and app password/token via terminal inputs.
- `-u`, `--username <USER>`: Username for non-interactive / automated login (requires `-p` / `--app-password`).
- `-p`, `--app-password <PASS>`: App password or token for non-interactive login (requires `-u` / `--username`).

### Examples
```bash
# Interactive browser authorization (default)
nut login https://cloud.example.com --label "Personal"

# Headless SSH authorization
nut login https://cloud.example.com --no-browser --label "Server-Backup"

# Interactive terminal credential entry
nut login https://cloud.example.com --manual

# Automated non-interactive CI / container provisioning
nut login https://cloud.example.com -u ci-bot -p "xxxx-xxxx-xxxx-xxxx" --label "CI"
```

The username can also be your email address. An app password only works with the login name it was created under.

---

## 2. `nut upload`

Uploads one or more files, folders, or standard input streams to Nextcloud with optional public share generation.

```bash
nut upload [FILE]... [OPTIONS]
```

### Arguments
- `[FILE]...`: One or more local file or directory paths to upload.

### Options
- `-a`, `--account <ACCOUNT>`: Override default account with a specific account ID or label.
- `-d`, `--remote-dir <DIR>`: Destination directory on Nextcloud (default: `Uploads`).
- `-s`, `--share`: Automatically create a public share link after upload.
- `--password <PASSWORD>`: Set a password for the generated public share link.
- `-r`, `--recursive`: Recursively upload directories and nested directory hierarchies.
- `-c`, `--continue-on-error`: Continue processing remaining files if one fails.
- `--no-progress`: Disable progress bars even when running in an interactive TTY.
- `--stdin`: Upload standard input data stream.
- `--filename <NAME>`: Remote filename to use when uploading via `--stdin` (default: `stdin_upload.txt`).
- `--size <BYTES>`: Expected size in bytes for stdin streams (enables ETA and progress bar).

### Formatting Options
- `--json`: Output machine-readable JSON (array for batches, object for single file).
- `--tsv`: Output Tab-Separated Values (file, remote path, bytes, success, share URL, direct URL).
- `--url-only`: Output only the public share URL (requires `--share`).
- `--direct-url-only`: Output only the direct download URL (requires `--share`).
- `-q`, `--quiet`: Suppress progress output and print only share links or uploaded paths.

### Examples
```bash
# Upload a single file with public share link
nut upload -s report.pdf

# Upload multiple files into a remote folder
nut upload -s -d "Documents/2026" sheet1.xlsx sheet2.xlsx

# Recursive directory upload
nut upload -s -r assets/

# Upload standard input stream with custom filename
cat database.sql | nut upload -s --stdin --filename "database.sql"

# Upload and copy public share URL directly to clipboard
nut upload -s --url-only image.png | pbcopy
```

---

## 3. `nut sync`

Syncs a local folder with a Nextcloud folder, once. Each run compares both sides with what they looked like at the end of the previous run, so it knows which side changed and never mistakes a new file for a deleted one. Schedule it with cron (or a systemd timer) to keep a folder in sync on a server with only shell access.

```bash
nut sync [OPTIONS] <LOCAL> <REMOTE>
```

### Arguments
- `<LOCAL>`: The local folder. On the first run of a mode that downloads (`download`, `two-way`, `download-mirror`) it is created if it does not exist.
- `<REMOTE>`: The Nextcloud folder, relative to your files (e.g. `Photos/Phone`). On the first run of a mode that uploads (`upload`, `two-way`, `upload-mirror`) it is created if it does not exist.

### Options
- `-a`, `--account <ACCOUNT>`: Account ID, label, or username to use (defaults to the active account).
- `-m`, `--mode <MODE>`: Which way changes flow (default `two-way`):

  | Mode | Local changes | Server changes |
  |---|---|---|
  | `upload` | copied to the server | ignored |
  | `download` | ignored | copied to the local folder |
  | `two-way` | copied to the server | copied to the local folder |
  | `upload-mirror` | copied to the server | replaced or removed, so the server matches the local folder |
  | `download-mirror` | replaced or removed, so the local folder matches the server | copied to the local folder |

- `--delete`: When a file is deleted on one side, delete it on the other (in the directions the mode syncs). Without it, a deleted file is copied back on the next run.
- `--conflict <POLICY>`: What to do when a file changed on both sides since the last run (default `keep-both`):
  - `keep-both`: Keep both versions. The server's version keeps the name and the local version is renamed to `name (conflict YYYY-MM-DD HHMMSS).ext`, which the next run uploads. (In `upload` mode it is the other way round.)
  - `prefer-local` / `prefer-remote`: That side's version overwrites the other.
  - `newest-wins`: The version modified last wins; both are kept when that cannot be told.
  - `defer`: Change nothing and report the conflict (exit status 4) until you settle it.
- `-n`, `--dry-run`: List what would be done without changing anything.
- `-i`, `--itemize-changes`: List each change as it is made (see below).
- `--exclude <PATTERN>`, `--include <PATTERN>`: Skip, or keep, paths matching a pattern. Both can be repeated; rules are checked in the order given and the first match wins, so put `--include` before the `--exclude` it overrides.
- `--exclude-from <FILE>`: Read exclude patterns from a file, one per line. `+ PATTERN` includes, `- PATTERN` excludes, and lines starting with `#` or `;` are comments.
- `--no-default-excludes`: Also sync temporary, partial, lock, and OS metadata files (`*.part`, `*.tmp`, `~$*`, `.DS_Store`, `Thumbs.db`, and the like), which are skipped by default.
- `--json`: Print the result as JSON: the account, folders, mode, state database path, exit status, and a summary with the full plan, counts, conflicts, skipped files, and errors.
- `-q`, `--quiet`: Print nothing unless something went wrong.
- `--no-progress`: Disable the progress display (it is only shown on a terminal).

Pass the same mode and filters on every run of a folder pair. Changing them between runs is allowed, but a file that a new filter now excludes is simply left alone on both sides.

### Patterns
Patterns match paths relative to the synced folders, like `.gitignore`:

| Pattern | Matches |
|---|---|
| `*.tmp` | a name at any depth (no `/` in the pattern) |
| `/build` | only `build` at the top of the folder (a leading `/` anchors) |
| `docs/*.md` | relative to the top of the folder (a `/` inside anchors) |
| `cache/` | only folders named `cache` (trailing `/`) |
| `**/drafts/**` | `**` matches any number of folders |

An excluded folder excludes everything inside it.

### Itemized output
With `-i` (and in a dry run) each change is printed on one line:

```text
+ mkdir remote  Photos/2026/
> upload        Photos/2026/beach.jpg (2.4 MB)
< download      notes.md (1.2 KB)
- delete local  old/draft.txt
- delete remote tmp/
! conflict      todo.txt: changed on both sides (keep both)
```

`>` sends to the server, `<` brings to the local folder, `+` creates a folder, `-` deletes, and `!` is a conflict. A change that could not be made ends with `[skipped: …]`, `[failed: …]`, or `[left for you to resolve]`.

### How changes are detected
- **Local files** count as changed when their size or modification time differs from the last run. A file that was only touched (new modification time, same size and content) is not uploaded again; its new time is just recorded.
- **Server files** count as changed when their ETag, size or checksums differ from the last run. The ETag alone is not enough: Nextcloud can keep a file's ETag when it is overwritten within the same second.
- **Checksums:** every upload sends the SHA1 of the file as `OC-Checksum`, which Nextcloud stores and lists. A client that later overwrites the file without a checksum clears it, and one that sends its own replaces it, so a same-second edit by another client is still noticed. A file that had no checksum when it was downloaded stays unchanged while it still has none. Checksums sent by other clients are only compared with what the server listed before, so a wrong or unfamiliar one does no harm. Nextcloud does not verify checksums.
- **Changed on both sides with the same size:** the local file's SHA1 is compared with the server's. If they match, the file is in sync and only its state is recorded; if they differ, or the server has no SHA1 to compare with, it is a conflict.
- Hashes are computed while files are uploaded or downloaded and kept in the pair's state database, so unchanged files are never read again; a file is hashed separately only when a comparison needs it.
- One case remains undetectable without downloading: a file that never had a checksum, overwritten twice within the same second by clients that send none, with its size unchanged.

### Safety
- Nothing changed after the run started is overwritten or deleted: such a file is skipped and picked up by the next run.
- A failed file does not stop the run; it is reported and retried next time.
- If either folder disappears after a successful sync (an unmounted disk, a renamed server folder), the run stops instead of treating it as empty and deleting everything on the other side.
- Press Ctrl-C once to stop after the transfers already running; press it again to quit at once. Either way the next run carries on from where this one stopped.

### State and locking
Each combination of account, local folder, and remote folder is a *folder pair* with its own state database in the `sync` folder of the `nut` config directory (`~/.config/nut/sync/` on Linux, `~/Library/Application Support/nut/sync/` on macOS, `%APPDATA%\nut\sync\` on Windows, or `$NUT_CONFIG_DIR/sync/`). A lock file next to it stops a second run of the same pair while one is in progress; the lock is released when `nut` exits, even if it crashes. Deleting a pair's `.db` file makes the next run start over as if the folders had never been synced: files that match on both sides are recorded, files that differ become conflicts, and files on only one side are treated as new.

### Exit Status
| Status | Meaning |
|---|---|
| `0` | Everything was done. |
| `1` | The run could not start or stopped early (no account, a network or database error, a missing folder). |
| `2` | Invalid command-line arguments. |
| `3` | Some files failed or were skipped; the next run retries them. |
| `4` | Everything else was done, but conflicts were left unresolved (`--conflict defer`). |
| `5` | Another `nut sync` of the same folder pair is already running. |
| `130` | Cancelled with Ctrl-C. |

### Examples
```bash
# See what a first two-way sync would do, then do it
nut sync -n ~/Documents Documents
nut sync -i ~/Documents Documents

# Back up a folder to the server, removing files from the server when they are deleted locally
nut sync --mode upload --delete /srv/www Backups/www

# Keep a local copy of a shared folder, skipping videos
nut sync --mode download --exclude '*.mp4' ~/Team Shared/Team

# Machine-readable result
nut sync --json ~/Notes Notes | jq '.summary.uploaded'
```

### Running from cron
Use `-q` so cron only sends mail when something needs attention, and absolute paths, since cron starts with a minimal environment. A run that finds another one still in progress exits with status 5 and changes nothing.

```cron
# Every 15 minutes: two-way sync of ~/Documents, keeping both versions of any conflict
*/15 * * * * /usr/local/bin/nut sync -q --delete /home/alice/Documents Documents
```

On a server without a desktop keychain, log in with `nut login --no-browser` or `nut login -u <user> -p <app-password>` as the same user that runs the cron job.

---

## 4. `nut accounts` / `nut account`

Manage stored Nextcloud accounts and configure default active accounts.

### `nut accounts` / `nut account list`
List all stored accounts and their status.
```bash
nut accounts
nut accounts --json
nut accounts --tsv
```

### `nut account default <ACCOUNT>`
Set the active default account by ID or friendly label.
```bash
nut account default Work
nut account default alice@cloud.example.com
```

### `nut account delete <ACCOUNT>`
Remove an account and wipe its token from the OS keychain.
```bash
nut account delete "Personal"
```

---

## 5. `nut completions`

Generates shell completion scripts for your preferred shell environment.

```bash
nut completions <SHELL>
```

### Supported Shells
- `bash`
- `zsh`
- `fish`
- `powershell`
- `elvish`

### Installation Examples
```bash
# Zsh
nut completions zsh > ~/.zfunc/_nut

# Bash
nut completions bash > /etc/bash_completion.d/nut
# Or load in ~/.bashrc:
source <(nut completions bash)

# Fish
nut completions fish > ~/.config/fish/completions/nut.fish

# PowerShell
nut completions powershell >> $PROFILE

# Elvish
nut completions elvish > ~/.elvish/lib/nut.elv
```
