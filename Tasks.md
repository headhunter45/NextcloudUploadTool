---
project:
  name: "Nextcloud Upload Tool"
  id: "nextcloud-upload-tool"
  prefix: "NUT"

task-statuses:
  - value: "triage"
    label: "Triage"
    description: "The task is being evaluated and prioritized. It may still be missing important information."
  - value: "pending"
    label: "Pending"
    description: "The task is ready to be acted on."
  - value: "in_progress"
    label: "In Progress"
    description: "The task is currently being worked on."
  - value: "done"
    label: "Done"
    description: "The task has been completed."
  - value: "blocked"
    label: "Blocked"
    description: "The task cannot proceed due to an obstacle or dependency."
  - value: "cancelled"
    label: "Cancelled"
    description: "The task was decided against or is no longer relevant."

task-types:
  - value: "foundation"
    prefix: "FND"
    label: "Foundation"
    description: "Core project setup, repo structure, build system, and shared libraries."
  - value: "feature"
    prefix: "FEA"
    label: "Feature"
    description: "A new feature to implement."
  - value: "bug"
    prefix: "BUG"
    label: "Bug"
    description: "A defect or incorrect behavior to fix."
  - value: "chore"
    prefix: "CHR"
    label: "Chore"
    description: "Routine maintenance or cleanup work."
  - value: "integration"
    prefix: "INT"
    label: "Integration"
    description: "Connecting components together or integrating external systems."
  - value: "epic"
    prefix: "EPC"
    label: "Epic"
    description: "A large body of work tracked as a group of tasks; done when all of its dependencies are done."
---

# Nextcloud Upload Tool — Project Plan

This document defines the complete project roadmap and task tracking system for the **Nextcloud Upload Tool**, encompassing the CLI and GUI applications, shared backend library, credential storage, and distribution packaging.

---

## Task Management Quick Guide

> [!IMPORTANT]
> **For Agents & Contributors:**
>
> - **Anchor Tags as SSOT**: The HTML anchor tag `<a id="..." class="task" data-status="..." data-task-type="..."></a>` above each task heading is the single source of truth (SSOT) for ID, status, and task type.
> - **Task Details as SSOT**: The detailed task body is the SSOT for title, description, requirements checklist, and direct dependencies.
> - **Rendered Sections**: The [Tasks Summary](#tasks-summary) table and the bottom enum tables ([Task Statuses](#task-statuses) & [Task Types](#task-types)) are rendered views that must be synchronized whenever SSOT data changes.
> - **Single Task Scope**: Implement only one task at a time, test and verify, update [Tasks.md](#tasks-summary), and pause for user commit.
> - **Full Documentation**: Review the complete rules, schemas, and contributor workflows in [Task System Documentation & Rules](#task-system-rules) and [AGENTS.md](file:///Users/tom/Projects/Apps/NextcloudUploadTool/AGENTS.md) before editing or restructuring tasks.

---

<a id="tasks-summary"></a>

## Tasks Summary (Rendered from task-details)

| ID                  | Title                                                                      | Status      | Type        |
| ------------------- | -------------------------------------------------------------------------- | ----------- | ----------- |
| [NUT-046](#nut-046) | Package and Release the Android App                                        | Pending     | Chore       |
| [NUT-047](#nut-047) | Epic: Android Folder Sync App                                              | Pending     | Epic        |
| [NUT-051](#nut-051) | Clean Up All Clippy Warnings                                               | Pending     | Chore       |
| [NUT-001](#nut-001) | Establish Repository Structure                                             | Done   | Foundation  |
| [NUT-002](#nut-002) | Implement Shared Rust Backend Library                                      | Done   | Foundation  |
| [NUT-003](#nut-003) | Implement WebDAV Upload Logic                                              | Done   | Feature     |
| [NUT-004](#nut-004) | Implement OCS Share Link Generation                                        | Done   | Feature     |
| [NUT-005](#nut-005) | Implement Direct Download URL Builder                                      | Done   | Feature     |
| [NUT-006](#nut-006) | Implement Credential Storage System                                        | Done   | Feature     |
| [NUT-007](#nut-007) | Implement Multi-Account Support (Backend)                                  | Done   | Feature     |
| [NUT-008](#nut-008) | Implement CLI Frontend                                                     | Done   | Feature     |
| [NUT-009](#nut-009) | Implement CLI Output Formatting Options                                    | Done   | Feature     |
| [NUT-010](#nut-010) | Implement CLI Multi-file Upload Support                                    | Done   | Feature     |
| [NUT-011](#nut-011) | Implement CLI Progress Reporting + pv Support                              | Done   | Feature     |
| [NUT-012](#nut-012) | Implement GUI (Tauri) Frontend                                             | Done   | Feature     |
| [NUT-013](#nut-013) | Implement GUI File Queue + Drag-and-Drop                                   | Done   | Feature     |
| [NUT-014](#nut-014) | Implement GUI Credential Management UI                                     | Done   | Feature     |
| [NUT-015](#nut-015) | Implement GUI Upload Progress Bars                                         | Done   | Feature     |
| [NUT-016](#nut-016) | Implement Shared Auth Token Reuse                                          | Done   | Integration |
| [NUT-017](#nut-017) | Implement Multi-Account Switching (GUI + CLI)                              | Done   | Integration |
| [NUT-018](#nut-018) | Implement Packaging for macOS, Windows, Linux                              | Done   | Chore       |
| [NUT-019](#nut-019) | Implement Homebrew/Winget/Chocolatey Manifests                             | Done   | Chore       |
| [NUT-020](#nut-020) | Write Documentation + Examples                                             | Done   | Chore       |
| [NUT-021](#nut-021) | Support Headless & SSH Remote Authentication Modes                         | Done   | Feature     |
| [NUT-022](#nut-022) | Implement CLI Shell Completions Generation                                 | Done   | Feature     |
| [NUT-023](#nut-023) | Write Comprehensive CLI Documentation and Automation Guides                | Done   | Chore       |
| [NUT-024](#nut-024) | Create Docker/Podman Nextcloud Integration Test Harness                    | Done   | Foundation  |
| [NUT-025](#nut-025) | Optimize CI Workflow with Fast-Forward Commit Reuse and Git Notes Metadata | Done   | Chore       |
| [NUT-026](#nut-026) | Build React Documentation & Marketing Website on GitHub Pages              | Done   | Feature     |
| [NUT-027](#nut-027) | Configure GitHub Pages Deployment Workflow on develop Branch Updates       | Done   | Chore       |
| [NUT-028](#nut-028) | Fix Large Uploads Aborting After 30-Second Request Timeout                 | Done   | Bug         |
| [NUT-029](#nut-029) | Implement Nextcloud Chunked Uploads (Chunking v2) with Stall Detection     | Done   | Feature     |
| [NUT-030](#nut-030) | Make nextcloud_client Portable to Mobile Targets                           | Done   | Foundation  |
| [NUT-031](#nut-031) | Implement WebDAV Remote Folder Listing                                     | Done   | Feature     |
| [NUT-032](#nut-032) | Implement Authenticated File Download with Resume                          | Done   | Feature     |
| [NUT-033](#nut-033) | Implement Remote File Operations for Sync                                  | Done   | Feature     |
| [NUT-034](#nut-034) | Create nextcloud_sync Crate with State Database and Filesystem Abstraction | Done   | Foundation  |
| [NUT-035](#nut-035) | Implement Sync Planner (Three-Way Diff)                                    | Done   | Feature     |
| [NUT-036](#nut-036) | Implement Sync Executor and Conflict Resolution                            | Done   | Feature     |
| [NUT-037](#nut-037) | Add Sync Engine Integration Scenario Tests                                 | Done   | Chore       |
| [NUT-038](#nut-038) | Implement Minimal nut sync CLI Command                                     | Done   | Feature     |
| [NUT-039](#nut-039) | Create UniFFI Mobile Bindings Crate                                        | Done   | Foundation  |
| [NUT-040](#nut-040) | Scaffold Android App Project                                               | Done   | Foundation  |
| [NUT-041](#nut-041) | Implement Android Account Login and Secure Credential Storage              | Done   | Feature     |
| [NUT-042](#nut-042) | Implement Android Folder Pair Setup                                        | Done   | Feature     |
| [NUT-043](#nut-043) | Implement Android Manual Sync, Status, and Conflict UI                     | Done   | Feature     |
| [NUT-044](#nut-044) | Implement Android Scheduled Background Sync                                | Done   | Feature     |
| [NUT-045](#nut-045) | Implement Android Instant Sync on Local Changes                            | Done   | Feature     |
| [NUT-048](#nut-048) | Adopt Draft-Then-Publish Build and Release Workflow                        | Done   | Chore       |
| [NUT-049](#nut-049) | Create Agent-Ready Template for the Draft-Then-Publish Release System      | Done   | Chore       |
| [NUT-050](#nut-050) | Retry Folder Creation When the Server Reports HTTP 423 Locked              | Done   | Bug         |
| [NUT-052](#nut-052) | Detect Same-Second Server Changes with Checksums                           | Done   | Bug         |
| [NUT-053](#nut-053) | Fix Email Logins in the CLI and Desktop App                                | Done   | Bug         |
| [NUT-054](#nut-054) | Follow the Home Page's Redirect When Finding a Server                      | Done   | Feature     |

---

<a id="task-details"></a>

## Detailed Tasks

<a id="nut-001" class="task" data-status="done" data-task-type="foundation"></a>

### Establish Repository Structure

**ID:** NUT-001  
**Status:** Done  
**Type:** Foundation

**Description:**  
Create the initial repository layout for the project, including the shared Rust backend library, CLI tool, and Tauri GUI application. This establishes the monorepo structure and build configuration.

**Requirements:**

- [x] Create root-level Cargo workspace
- [x] Create `nextcloud_client/` Rust crate
- [x] Create `cli/` Rust crate
- [x] Create `gui/` Tauri project
- [x] Add `.editorconfig` and `.gitignore`
- [x] Add README with project overview

**Dependencies:**  
None

<a id="nut-002" class="task" data-status="done" data-task-type="foundation"></a>

### Implement Shared Rust Backend Library

**ID:** NUT-002  
**Status:** Done  
**Type:** Foundation

**Description:**  
Implement the shared Rust library that provides all core functionality: WebDAV upload, OCS share creation, credential storage, and progress callbacks. This library is used by both the CLI and GUI.

**Requirements:**

- [x] Create `NextcloudClient` struct
- [x] Implement async runtime setup
- [x] Define error types
- [x] Define configuration structs
- [x] Provide high-level API for upload + share

**Dependencies:**

- NUT-001

<a id="nut-003" class="task" data-status="done" data-task-type="feature"></a>

### Implement WebDAV Upload Logic

**ID:** NUT-003  
**Status:** Done  
**Type:** Feature

**Description:**  
Implement file upload using Nextcloud’s WebDAV API. Support streaming uploads, file size detection, and progress callbacks.

**Requirements:**

- [x] Implement PUT request to WebDAV endpoint
- [x] Support streaming from file or stdin
- [x] Provide progress callback API
- [x] Handle authentication

**Dependencies:**

- NUT-002

<a id="nut-004" class="task" data-status="done" data-task-type="feature"></a>

### Implement OCS Share Link Generation

**ID:** NUT-004  
**Status:** Done  
**Type:** Feature

**Description:**  
Implement creation of public share links using the OCS Sharing API.

**Requirements:**

- [x] POST to `/ocs/v2.php/apps/files_sharing/api/v1/shares`
- [x] Parse JSON/XML response
- [x] Extract share token
- [x] Return share metadata

**Dependencies:**

- NUT-002

<a id="nut-005" class="task" data-status="done" data-task-type="feature"></a>

### Implement Direct Download URL Builder

**ID:** NUT-005  
**Status:** Done  
**Type:** Feature

**Description:**  
Generate direct-download URLs from share tokens.

**Requirements:**

- [x] Build URL: `/index.php/s/<token>/download`
- [x] Validate token format
- [x] Provide helper API

**Dependencies:**

- NUT-004

<a id="nut-006" class="task" data-status="done" data-task-type="feature"></a>

### Implement Credential Storage System

**ID:** NUT-006  
**Status:** Done  
**Type:** Feature

**Description:**  
Implement secure credential storage using OS keychain when available, falling back to encrypted config files. Support Nextcloud Login Flow v2 (`/index.php/login/v2`) for browser-based interactive authentication (supporting 2FA/SSO) alongside manual app password entry.

**Requirements:**

- [x] Implement Nextcloud Login Flow v2 client (initiate + browser open + polling)
- [x] macOS Keychain support
- [x] Windows Credential Manager support
- [x] Linux Secret Service support
- [x] Encrypted fallback file
- [x] Store server URL, username, app password

**Dependencies:**

- NUT-002

<a id="nut-007" class="task" data-status="done" data-task-type="feature"></a>

### Implement Multi-Account Support (Backend)

**ID:** NUT-007  
**Status:** Done  
**Type:** Feature

**Description:**  
Support multiple Nextcloud accounts in the backend credential system.

**Requirements:**

- [x] Add account list structure
- [x] Add default account selection
- [x] Add account switching API

**Dependencies:**

- NUT-006

<a id="nut-008" class="task" data-status="done" data-task-type="feature"></a>

### Implement CLI Frontend

**ID:** NUT-008  
**Status:** Done  
**Type:** Feature

**Description:**  
Implement the CLI tool using the shared backend library, including interactive browser login via Login Flow v2 and file upload commands.

**Requirements:**

- [x] Add `login` command (browser-based Login Flow v2)
- [x] Add `upload` command
- [x] Add `--account` flag
- [x] Add `--stdin` support
- [x] Add error reporting

**Dependencies:**

- NUT-003
- NUT-004
- NUT-005
- NUT-006

<a id="nut-009" class="task" data-status="done" data-task-type="feature"></a>

### Implement CLI Output Formatting Options

**ID:** NUT-009  
**Status:** Done  
**Type:** Feature

**Description:**  
Add output formatting options for scripting and automation.

**Requirements:**

- [x] JSON output (`--json`)
- [x] TSV output (`--tsv`)
- [x] Flags for path/filename/url (`--url-only`, `--direct-url-only`)
- [x] Quiet mode (`--quiet` / `-q`)

**Dependencies:**

- NUT-008

<a id="nut-010" class="task" data-status="done" data-task-type="feature"></a>

### Implement CLI Multi-file Upload Support

**ID:** NUT-010  
**Status:** Done  
**Type:** Feature

**Description:**  
Support uploading multiple files in a single CLI invocation, including recursive directory uploading, glob expansions, batch progress summaries, and `--continue-on-error`.

**Requirements:**

- [x] Accept multiple file paths and globs
- [x] Recursive directory upload support (`--recursive` / `-r`)
- [x] Continue on error option (`--continue-on-error` / `-c`)
- [x] Aggregate upload summary (count, total bytes, share links)
- [x] JSON array and multi-row TSV output formatting for multi-file batches

**Dependencies:**

- NUT-008
- NUT-009

<a id="nut-011" class="task" data-status="done" data-task-type="feature"></a>

### Implement CLI Progress Reporting + pv Support

**ID:** NUT-011  
**Status:** Done  
**Type:** Feature

**Description:**  
Integrate rich progress reporting with `indicatif` (speed, ETA, byte counters), pipe-friendly detection (e.g. `pv` and headless/script pipes), and manual size hints for stdin streams.

**Requirements:**

- [x] Detect file size & support `--size` hint for stdin streams
- [x] Rich terminal progress bar with speed (MB/s), ETA, bytes transferred, and percentage
- [x] Auto-detect TTY: silence progress bars when piped to downstream tools or files
- [x] Support explicit `--no-progress` flag
- [x] Support piping directly from `pv` or Unix pipelines without display conflicts

**Dependencies:**

- NUT-003
- NUT-008

<a id="nut-012" class="task" data-status="done" data-task-type="feature"></a>

### Implement GUI (Tauri) Frontend

**ID:** NUT-012  
**Status:** Done  
**Type:** Feature

**Description:**  
Implement the Tauri-based GUI application with a clean, responsive layout connecting the React frontend to the shared Rust backend.

**Requirements:**

- [x] Connect shared Rust backend library to Tauri commands in `gui/src-tauri`
- [x] Implement responsive application layout with navigation & account indicator
- [x] Implement file upload UI with destination path, public share link generation, and password protection
- [x] Implement real-time feedback with share links, direct download URLs, and copy actions

**Dependencies:**

- NUT-002
- NUT-003
- NUT-004
- NUT-005
- NUT-006

<a id="nut-013" class="task" data-status="done" data-task-type="feature"></a>

### Implement GUI File Queue + Drag-and-Drop

**ID:** NUT-013  
**Status:** Done  
**Type:** Feature

**Description:**  
Add drag-and-drop file support and a queue system for multiple uploads.

**Requirements:**

- [x] Drag-and-drop area
- [x] File queue list
- [x] Remove/reorder items

**Dependencies:**

- NUT-012

<a id="nut-014" class="task" data-status="done" data-task-type="feature"></a>

### Implement GUI Credential Management UI

**ID:** NUT-014  
**Status:** Done  
**Type:** Feature

**Description:**  
Add UI for managing accounts, logging in (including one-click browser authorization via Login Flow v2), logging out, and switching accounts.

**Requirements:**

- [x] Account list UI
- [x] Browser-based login button (Login Flow v2)
- [x] Manual login form (server/user/token)
- [x] Logout button
- [x] Switch account dropdown

**Dependencies:**

- NUT-007
- NUT-012

<a id="nut-015" class="task" data-status="done" data-task-type="feature"></a>

### Implement GUI Upload Progress Bars

**ID:** NUT-015  
**Status:** Done  
**Type:** Feature

**Description:**  
Add per-file and total progress bars to the GUI.

**Requirements:**

- [x] Per-file progress
- [x] Total progress
- [x] Error display

**Dependencies:**

- NUT-003
- NUT-012
- NUT-013

<a id="nut-016" class="task" data-status="done" data-task-type="integration"></a>

### Implement Shared Auth Token Reuse

**ID:** NUT-016  
**Status:** Done  
**Type:** Integration

**Description:**  
Ensure both CLI and GUI reuse the same credential store and cached tokens.

**Requirements:**

- [x] Shared credential backend
- [x] Shared token cache
- [x] Unified config format

**Dependencies:**

- NUT-006
- NUT-008
- NUT-012

<a id="nut-017" class="task" data-status="done" data-task-type="integration"></a>

### Implement Multi-Account Switching (GUI + CLI)

**ID:** NUT-017  
**Status:** Done  
**Type:** Integration

**Description:**  
Add multi-account switching to both CLI and GUI.

**Requirements:**

- [x] CLI `--account` flag
- [x] GUI dropdown
- [x] Shared backend logic

**Dependencies:**

- NUT-007
- NUT-008
- NUT-014

<a id="nut-018" class="task" data-status="done" data-task-type="chore"></a>

### Implement Packaging for macOS, Windows, Linux

**ID:** NUT-018  
**Status:** Done  
**Type:** Chore

**Description:**  
Package the CLI and GUI for distribution across macOS, Windows, and Linux.

**Requirements:**

- [x] macOS `.app` + `.dmg`
- [x] Windows `.exe` + installer
- [x] Linux `.deb` + `.rpm`
- [x] Static CLI binaries

**Dependencies:**

- NUT-008
- NUT-012

<a id="nut-019" class="task" data-status="done" data-task-type="chore"></a>

### Implement Homebrew/Winget/Chocolatey Manifests

**ID:** NUT-019  
**Status:** Done  
**Type:** Chore

**Description:**  
Add package manager manifests for easy installation.

**Requirements:**

- [x] Homebrew formula
- [x] Winget manifest
- [x] Chocolatey package
- [x] AUR PKGBUILD

**Dependencies:**

- NUT-018

<a id="nut-020" class="task" data-status="done" data-task-type="chore"></a>

### Write Documentation + Examples

**ID:** NUT-020  
**Status:** Done  
**Type:** Chore

**Description:**  
Write comprehensive project documentation covering installation, GUI usage, multi-account setup, and overall project architecture.

**Requirements:**

- [x] GUI overview and visual walkthrough
- [x] Cross-platform installation instructions
- [x] Multi-account management guide
- [x] Architecture and developer setup documentation

**Dependencies:**

- NUT-012
- NUT-017
- NUT-018

<a id="nut-021" class="task" data-status="done" data-task-type="feature"></a>

### Support Headless & SSH Remote Authentication Modes

**ID:** NUT-021  
**Status:** Done  
**Type:** Feature

**Description:**  
Ensure smooth authentication experiences when running the CLI over SSH or in headless environments where a local graphical browser cannot be launched automatically.

**Requirements:**

- [x] Terminal URL fallback: print clickable Login Flow v2 URL in terminal when browser fails to launch
- [x] Add `--no-browser` flag to print URL and wait for authorization without attempting to open desktop browser
- [x] Add interactive manual terminal prompt (`--manual`) for username and app password input
- [x] Add non-interactive flag inputs (`--username`, `--app-password`) for automated provisioning and CI/CD

**Dependencies:**

- NUT-006
- NUT-008

<a id="nut-022" class="task" data-status="done" data-task-type="feature"></a>

### Implement CLI Shell Completions Generation

**ID:** NUT-022  
**Status:** Done  
**Type:** Feature

**Description:**  
Add automated shell completion script generation using `clap_complete` for major shells (`bash`, `zsh`, `fish`, `powershell`, `elvish`).

**Requirements:**

- [x] Add `clap_complete` crate dependency
- [x] Implement `nut completions <SHELL>` subcommand
- [x] Support `bash`, `zsh`, `fish`, `powershell`, and `elvish` output to stdout
- [x] Include quick installation instructions in command help

**Dependencies:**

- NUT-008

<a id="nut-023" class="task" data-status="done" data-task-type="chore"></a>

### Write Comprehensive CLI Documentation and Automation Guides

**ID:** NUT-023  
**Status:** Done  
**Type:** Chore

**Description:**  
Write dedicated CLI reference documentation and practical automation guides for scripting, CI/CD, and Unix pipeline workflows.

**Requirements:**

- [x] Document all CLI subcommands (`login`, `upload`, `accounts`, `completions`) and flags in `README.md`
- [x] Provide practical recipes for piping data (`stdin`, `pv`, `curl`, `mysqldump`)
- [x] Provide scripting examples parsing `--json`, `--tsv`, `--url-only`, and `--direct-url-only` with `jq` and `xargs`
- [x] Document headless SSH and CI/CD automated provisioning with `--username` and `--app-password`

**Dependencies:**

- NUT-008
- NUT-009
- NUT-010
- NUT-011
- NUT-021

<a id="nut-024" class="task" data-status="done" data-task-type="foundation"></a>

### Create Docker/Podman Nextcloud Integration Test Harness

**ID:** NUT-024  
**Status:** Done  
**Type:** Foundation

**Description:**  
Create a containerized integration test harness using Docker or Podman to spin up an ephemeral, fresh Nextcloud instance, seed an admin test account and credentials, and execute end-to-end integration tests for the CLI against real WebDAV and OCS sharing endpoints.

**Requirements:**

- [x] Provide setup script (`scripts/test-server-up.sh`) using Docker/Podman compose to launch and initialize a fresh Nextcloud container
- [x] Automatically configure admin user credentials, disable password expiration, and establish app password / token
- [x] Provide teardown script (`scripts/test-server-down.sh`) for clean container and volume disposal
- [x] Implement Rust integration test suite (`tests/cli_integration.rs` or `cli/tests/`) running real CLI uploads, folder creations, stdin streams, and public share link verifications
- [x] Support automated CI/CD execution of the integration harness

**Dependencies:**

- NUT-008
- NUT-009
- NUT-010
- NUT-011
- NUT-021

<a id="nut-025" class="task" data-status="done" data-task-type="chore"></a>

### Optimize CI Workflow with Fast-Forward Commit Reuse and Git Notes Metadata

**ID:** NUT-025  
**Status:** Done  
**Type:** Chore

**Description:**  
Enhance the GitHub Actions CI workflow (`.github/workflows/ci.yml`) to build on pushes and pull requests to `main`, `staging`, and `develop`, avoid redundant rebuilds of fast-forward commits that have already passed CI, record per-OS check completion via GitHub Commit Statuses and Git Notes (`refs/notes/ci`), and expose a unified merge-check gate job for branch protection.

**Requirements:**

- [x] Configure concurrency control in `.github/workflows/ci.yml` to cancel superseded PR runs
- [x] Resolve the true commit SHA (`pull_request.head.sha` on PRs, `github.sha` on pushes) and verify fast-forward ancestry against the target base branch on PRs
- [x] Check existing GitHub Commit Statuses (`ci/<os>`) and Git Notes (`refs/notes/ci`) before running heavy build/test steps so already-verified checks skip cleanly on fast-forward merges and flaky reruns
- [x] Record passed per-OS checks to both GitHub Commit Statuses (`ci/<os>`) and `refs/notes/ci` (with retry-safe atomic push)
- [x] Add a final `ci-gate` job suitable for GitHub Branch Protection required merge checks on `main`, `staging`, and `develop`

**Dependencies:**

- NUT-001

<a id="nut-026" class="task" data-status="done" data-task-type="feature"></a>

### Build React Documentation & Marketing Website on GitHub Pages

**ID:** NUT-026  
**Status:** Done  
**Type:** Feature

**Description:**  
Create a `web/` project in the source tree for the project website hosted via GitHub Pages at `https://headhunter45.github.io/NextcloudUploadTool`. Standardize both `gui/` and `web/` on the same pinned Node.js version in root `.nvmrc`, Yarn Berry (via Corepack), React 19, TypeScript, Vite, and Tailwind CSS, and build a pure static SPA (no Jekyll) featuring marketing/presentation content, interactive examples, and comprehensive CLI/GUI documentation.

**Requirements:**

- [x] Pin Node.js version in root `.nvmrc` and migrate `gui/` and `web/` to Yarn Berry (`nodeLinker: node-modules`) with shared React 19, Vite, TypeScript, and Tailwind CSS tooling
- [x] Scaffold `web/` React + Tailwind CSS project configured for GitHub Pages base path (`/NextcloudUploadTool/`) and URL (`https://headhunter45.github.io/NextcloudUploadTool`)
- [x] Capture screenshots and animated GIFs of the GUI application workflows (upload queue, drag-and-drop, progress bars, account management) and embed them in the website and documentation
- [x] Create landing/marketing presentation page highlighting key CLI and GUI features, screenshots/GIF walkthroughs, and latest release download links and version metadata
- [x] Integrate project documentation (`docs/cli-reference.md`, `docs/automation-recipes.md`, `docs/installation.md`, `docs/gui-guide.md`, `docs/multi-account.md`, `docs/architecture.md`) and usage examples into the React site
- [x] Update CI/release scripts and workflows to use Yarn Berry for `gui/` and `web/` builds

**Dependencies:**

- NUT-018
- NUT-020
- NUT-023

<a id="nut-027" class="task" data-status="done" data-task-type="chore"></a>

### Configure GitHub Pages Deployment Workflow on develop Branch Updates

**ID:** NUT-027  
**Status:** Done  
**Type:** Chore

**Description:**  
Create a GitHub Actions GitHub Pages deployment workflow (modeled after `OpenTasks`'s `.github/workflows/deploy.yml`, adapted from `main` to `develop`) that builds the `web/` React + Tailwind application with Yarn Berry and deploys the compiled `web/dist` static bundle directly to `https://headhunter45.github.io/NextcloudUploadTool` (using GitHub Actions Pages deployment, without Jekyll) whenever `develop` is updated, on release tag pushes (`v*` excluding `*-dev*`), or via manual `workflow_dispatch`, ensuring the published site always references the latest release downloads and versions.

**Requirements:**

- [x] Trigger GitHub Pages build and deployment on pushes to `develop`, release tags (`v*`, `!*-dev*`), and `workflow_dispatch` (with optional `version` input)
- [x] Configure GitHub Pages workflow permissions (`contents: write`, `pages: write`, `id-token: write`) and concurrency control (`group: 'pages'`, `cancel-in-progress: false`)
- [x] Setup Node.js from root `.nvmrc` with Corepack / Yarn Berry enabled and resolve the latest published release version and download URLs (from GitHub Releases API / release tag / ancestor `v*` git tag)
- [x] Build `web/` (`yarn build`) with the latest release version and asset download links injected into the React build and upload `web/dist` via `actions/upload-pages-artifact@v3`
- [x] Deploy the uploaded artifact to the `github-pages` environment via `actions/deploy-pages@v4`

**Dependencies:**

- NUT-026


<a id="nut-028" class="task" data-status="done" data-task-type="bug"></a>

### Fix Large Uploads Aborting After 30-Second Request Timeout

**ID:** NUT-028  
**Status:** Done  
**Type:** Bug

**Description:**  
The shared `reqwest::Client` is built with `.timeout(config.timeout)` (default 30s). In reqwest this is a total-request deadline that includes streaming the request body, so every WebDAV `PUT` that takes longer than 30 seconds is aborted with `HTTP request failed: error sending request for url (...)`. On a ~1 MiB/s link any file larger than ~25-30 MiB fails. Uploads must not have a total wall-clock deadline; instead they should only fail when the connection stalls, while short API calls keep their existing timeout.

**Requirements:**

- [x] Remove the total-request deadline from WebDAV upload `PUT` requests while keeping `config.timeout` as the deadline for non-upload API calls
- [x] Apply a connect timeout and an upload inactivity watchdog (`upload_stall_timeout`, default 120s) so stalled uploads still fail instead of hanging forever
- [x] Surface the underlying error cause (e.g. "operation timed out") in `HTTP request failed` messages
- [x] Add a regression test proving an upload that takes longer than the configured request timeout succeeds

**Dependencies:**

- NUT-003


<a id="nut-029" class="task" data-status="done" data-task-type="feature"></a>

### Implement Nextcloud Chunked Uploads (Chunking v2) with Stall Detection

**ID:** NUT-029  
**Status:** Done  
**Type:** Feature

**Description:**  
Upload files larger than 10 MiB through Nextcloud's chunked upload v2 API (`MKCOL` upload folder, numbered chunk `PUT`s, `MOVE` of `.file` to the destination) so large uploads are split into independently transferred requests that cooperate better with reverse proxies. Integrates the original `add-chunking` branch work with NUT-028: chunk transfers use the dedicated upload client and inactivity watchdog instead of fixed long timeouts, report smooth byte-level progress, and follow the v2 protocol header requirements.

**Requirements:**

- [x] Upload files larger than `NEXTCLOUD_CHUNK_SIZE` (10 MiB) via chunking v2; smaller files keep the single streaming `PUT`
- [x] Send the `Destination` header on `MKCOL`, every chunk `PUT`, and the final `MOVE`, plus `OC-Total-Length` on chunk `PUT`s (early quota check) and the `MOVE`
- [x] Send chunk `PUT`s through the upload client with the shared `upload_stall_timeout` watchdog (no fixed per-chunk deadline); give the final `MOVE` a long fixed assembly timeout
- [x] Report progress at stream-buffer granularity within each chunk, not once per chunk
- [x] Keep chunk numbers within 1..=10000 by growing the chunk size for very large files
- [x] Delete the remote upload folder when a chunk or the assembly step fails
- [x] Create parent folders only once per upload
- [x] Add tests covering the v2 request sequence and headers, progress events, and cleanup on chunk failure

**Dependencies:**

- NUT-028


<a id="nut-030" class="task" data-status="done" data-task-type="foundation"></a>

### Make nextcloud_client Portable to Mobile Targets

**ID:** NUT-030  
**Status:** Done  
**Type:** Foundation

**Description:**  
`nextcloud_client` currently assumes a desktop OS: credentials go through the `keyring` crate (unsupported on Android), the config directory comes from `dirs::config_dir()` (returns `None` on Android), interactive login calls `open::that()`, and TLS uses vendored OpenSSL, which is painful to cross-compile. Abstract these behind injectable interfaces so the same library runs on desktop, Android, and later iOS, without changing CLI/GUI behavior.

**Requirements:**

- [x] Introduce a `SecretStore` trait (get/set/delete secret by key); keep the current keyring + file fallback as the default desktop implementation
- [x] Allow callers to inject the config/data directory instead of always resolving it via `dirs`
- [x] Split Login Flow v2 so the library returns the login URL and polls, leaving browser launching to the caller (CLI/GUI keep their current behavior)
- [x] Add a `rustls` TLS feature and use it for mobile targets (desktop default may stay on native-tls)
- [x] Gate desktop-only dependencies (`keyring`, `open`, `dirs`) behind a default `desktop` feature
- [x] Verify `cargo build -p nextcloud_client --no-default-features --features rustls` succeeds for `aarch64-linux-android` (via `cargo-ndk`)

**Dependencies:**

- NUT-021


<a id="nut-031" class="task" data-status="done" data-task-type="feature"></a>

### Implement WebDAV Remote Folder Listing

**ID:** NUT-031  
**Status:** Done  
**Type:** Feature

**Description:**  
Sync and remote folder browsing need to know what exists on the server. Implement `PROPFIND`-based listing that returns the metadata the sync engine compares against its state database.

**Requirements:**

- [x] `list_folder(remote_path)` using `PROPFIND` `Depth: 1`, returning entries with path, type (file/folder), size, mtime, ETag, `oc:fileid`, and `oc:permissions`
- [x] `list_tree(remote_path)` that walks a folder recursively (`Depth: 1` per folder; do not rely on `Depth: infinity`, which servers often disable)
- [x] `stat(remote_path)` for a single entry, returning `None` on 404
- [x] Correctly decode percent-encoded hrefs and handle non-ASCII names
- [x] Unit tests against recorded multistatus XML responses, plus an integration test against the docker harness
- [x] Percent-encode each path segment in `webdav_url` and `uploads_url` (found during this task): names containing `#` or `?` were uploaded under a truncated name, and `%` was sent unescaped

**Dependencies:**

- NUT-024


<a id="nut-032" class="task" data-status="done" data-task-type="feature"></a>

### Implement Authenticated File Download with Resume

**ID:** NUT-032  
**Status:** Done  
**Type:** Feature

**Description:**  
The library can currently only build public share download URLs. Download-only and two-way sync need authenticated WebDAV `GET` downloads that survive flaky mobile connections.

**Requirements:**

- [x] `download_to_writer` / `download_file` using authenticated WebDAV `GET` with streaming and progress events
- [x] Write into a temporary file and atomically rename it on completion, so partial files never replace good ones
- [x] Resume interrupted downloads with `Range` requests guarded by `If-Range` (ETag) so a changed remote file restarts from scratch
- [x] Use the upload-style inactivity watchdog (no total wall-clock deadline) for large downloads
- [x] Return the downloaded file's ETag and mtime; let callers set the local mtime
- [x] Tests covering a full download, a resumed download, and a remote file that changes mid-resume

**Dependencies:**

- NUT-028


<a id="nut-033" class="task" data-status="done" data-task-type="feature"></a>

### Implement Remote File Operations for Sync

**ID:** NUT-033  
**Status:** Done  
**Type:** Feature

**Description:**  
Add the remaining WebDAV operations the sync engine needs, and make uploads report the metadata needed to record sync state.

**Requirements:**

- [x] `delete(remote_path)` for files and folders (`DELETE`), treating 404 as success
- [x] `move_item` / `rename` via `MOVE` with an `Overwrite` option
- [x] Optional `If-Match` (ETag) precondition on uploads so a remote change made after planning is detected (412) rather than overwritten
- [x] Send `X-OC-MTime` on uploads (single `PUT` and the chunked `MOVE`) to preserve the local modification time
- [x] Return `OC-ETag` / `OC-FileId` from uploads in `UploadResult`
- [x] Tests for each operation, including the 412 precondition failure

**Dependencies:**

- NUT-029


<a id="nut-034" class="task" data-status="done" data-task-type="foundation"></a>

### Create nextcloud_sync Crate with State Database and Filesystem Abstraction

**ID:** NUT-034  
**Status:** Done  
**Type:** Foundation

**Description:**  
Create a new `nextcloud_sync` workspace crate that holds all sync logic in Rust, so the Android app, a future iOS app, and the `nut sync` CLI share one engine. This task lays its foundations: folder pair models, the persisted sync state, and a local filesystem abstraction (Android exposes folders as Storage Access Framework `content://` URIs, not paths).

**Requirements:**

- [x] Add a `nextcloud_sync` crate to the workspace that depends on `nextcloud_client`
- [x] Define the `FolderPair` model: id, account, local root, remote root, sync mode, delete policy, conflict policy, and filter rules
- [x] Define a `LocalFs` trait (list, stat, open-read, write-via-temp-and-rename, delete, mkdir, set mtime) with a `std::fs` implementation
- [x] Add a SQLite state database (`rusqlite`, bundled) recording, per pair and path, the last-synced local size/mtime and remote ETag/fileid, with schema migrations
- [x] Add rsync-style filter rules: ordered include/exclude glob patterns, with defaults that skip temp/partial files and `.nextcloudsync`-style metadata
- [x] Unit tests for the state DB, the filters, and the `std::fs` `LocalFs`

**Dependencies:**

- NUT-030
- NUT-031


<a id="nut-035" class="task" data-status="done" data-task-type="feature"></a>

### Implement Sync Planner (Three-Way Diff)

**ID:** NUT-035  
**Status:** Done  
**Type:** Feature

**Description:**  
Compare a local snapshot, a remote snapshot, and the last-synced state to produce an explicit, inspectable plan of actions. Inspired by rsync's quick check (size + mtime) and itemized `--dry-run` output, but scoped to the sync modes the Android app exposes.

**Requirements:**

- [x] Detect, per path, unchanged / created / modified / deleted on each side using size+mtime locally and ETag remotely, with the state DB as the common ancestor
- [x] Support the sync modes upload-only, download-only, two-way, upload-mirror, and download-mirror
- [x] Support a delete policy (never propagate deletes vs. propagate deletes) independent of the mode
- [x] Classify both-sides-changed and modify/delete combinations as conflicts instead of silently picking a side
- [x] Output a plan of typed actions (mkdir, upload, download, delete local, delete remote, record state, conflict) with a human-readable itemized summary for dry runs
- [x] Exhaustive table-driven unit tests covering every mode × change combination

**Dependencies:**

- NUT-034


<a id="nut-036" class="task" data-status="done" data-task-type="feature"></a>

### Implement Sync Executor and Conflict Resolution

**ID:** NUT-036  
**Status:** Done  
**Type:** Feature

**Description:**  
Apply a sync plan against the server and the local filesystem safely: one failing file must not abort the run, an interrupted run must resume cleanly, and conflicts follow the pair's policy.

**Requirements:**

- [x] Execute plan actions with bounded concurrency, recording state in the DB only after each action succeeds
- [x] Isolate per-file failures and report them in a run summary (counts, bytes, errors, conflicts)
- [x] Conflict policies: keep both (rename the loser to `name (conflict YYYY-MM-DD HHMMSS).ext`), newest wins, local wins, remote wins, and defer (leave untouched and report it so the user can decide later)
- [x] Use `If-Match` uploads and re-check local files before overwriting, so changes made after planning are re-planned on the next run instead of lost
- [x] Emit structured progress events and support cooperative cancellation
- [x] Expose a top-level `sync_pair(pair, options) -> RunSummary` API with a dry-run option

**Dependencies:**

- NUT-032
- NUT-033
- NUT-035


<a id="nut-037" class="task" data-status="done" data-task-type="chore"></a>

### Add Sync Engine Integration Scenario Tests

**ID:** NUT-037  
**Status:** Done  
**Type:** Chore

**Description:**  
Most real sync bugs show up only end-to-end. Build a scenario suite that runs the engine against the docker Nextcloud harness and a temporary local folder.

**Requirements:**

- [x] Scenarios: initial sync each direction, edits on one side, edits on both sides (conflict), delete vs. edit, delete propagation on/off, nested folder create/delete, non-ASCII and space-containing names
- [x] Scenarios: interrupted run followed by a resumed run, and a large file that uses chunked upload
- [x] Verify the second run after any successful sync plans zero actions (idempotence)
- [x] Run the suite in CI next to the existing integration tests

**Dependencies:**

- NUT-036


<a id="nut-038" class="task" data-status="done" data-task-type="feature"></a>

### Implement Minimal nut sync CLI Command

**ID:** NUT-038  
**Status:** Done  
**Type:** Feature

**Description:**  
Expose the sync engine as a one-shot, headless `nut sync <local> <remote>` command, usable on servers with only shell access and without the Nextcloud desktop client. It takes inspiration from rsync's flags and output but stays deliberately small; a watch mode, config-file folder pairs, and systemd packaging are out of scope.

**Requirements:**

- [x] `nut sync <local> <remote>` with `--mode` (upload, download, two-way, upload-mirror, download-mirror), `--delete`, and `--conflict <policy>`
- [x] `-n/--dry-run` and `-i/--itemize-changes` printing the planned/applied actions in an rsync-like itemized format; `--json` for machine-readable output
- [x] Repeatable `--exclude` / `--include` patterns and an `--exclude-from <file>` option
- [x] Keep the state DB under the config dir, keyed by account + local + remote, and take a lock file to prevent overlapping runs
- [x] Exit codes: 0 success, distinct non-zero codes for partial failure, unresolved conflicts, and fatal errors
- [x] Document the command in `docs/cli-reference.md` with a cron example

**Dependencies:**

- NUT-036


<a id="nut-039" class="task" data-status="done" data-task-type="foundation"></a>

### Create UniFFI Mobile Bindings Crate

**ID:** NUT-039  
**Status:** Done  
**Type:** Foundation

**Description:**  
Create a `mobile_ffi` crate that exposes the client and sync engine to Kotlin (and later Swift) through UniFFI. Platform services (secret storage, local filesystem, progress) are implemented on the native side and passed in as callback interfaces.

**Requirements:**

- [x] Add a `mobile_ffi` crate (`cdylib` + `staticlib`) that uses UniFFI proc-macros
- [x] Expose login flow, account test, remote listing, folder pair CRUD, `sync_pair`, and cancellation as async functions
- [x] Define callback interfaces for `SecretStore`, `LocalFs`, and progress events so native code can implement them
- [x] Add a build script using `cargo-ndk` that produces `jniLibs` for `arm64-v8a`, `armeabi-v7a`, and `x86_64`, plus generated Kotlin bindings
- [x] Add a smoke test that calls a binding from a generated-Kotlin JVM test (or a Rust-side test of the FFI surface)

**Dependencies:**

- NUT-036
- NUT-052


<a id="nut-040" class="task" data-status="done" data-task-type="foundation"></a>

### Scaffold Android App Project

**ID:** NUT-040  
**Status:** Done  
**Type:** Foundation

**Description:**  
Create the Android app under `android/`: a Kotlin + Jetpack Compose project that bundles the Rust library and builds in CI.

**Requirements:**

- [x] Add an `android/` Gradle project (Kotlin, Jetpack Compose, Material 3, min SDK 26, current target SDK)
- [x] Integrate the `mobile_ffi` build so `./gradlew assembleDebug` compiles the Rust libraries and generated bindings
- [x] Set up basic app structure: navigation, a ViewModel layer, and DataStore for non-secret settings
- [x] Add a CI job that builds the debug APK and runs unit tests
- [x] Add a JVM unit test that calls the generated Kotlin bindings (the Rust tests cannot catch names that clash in Kotlin)
- [x] Use the app name "Folder Sync for Nextcloud" and application ID `me.majinnaibu.NextcloudFolderSync`
- [x] Add a placeholder icon

**Dependencies:**

- NUT-039


<a id="nut-041" class="task" data-status="done" data-task-type="feature"></a>

### Implement Android Account Login and Secure Credential Storage

**ID:** NUT-041  
**Status:** Done  
**Type:** Feature

**Description:**  
Let users connect one or more Nextcloud accounts from the phone using Login Flow v2, storing app passwords securely.

**Requirements:**

- [x] Server URL entry with validation and server status check
- [x] Login Flow v2: open the login URL in a Custom Tab, poll via the Rust library, and return to the app on success
- [x] Implement `SecretStore` with Android Keystore-backed encryption
- [x] Account list screen: add, remove, and set a default account; show connection status
- [x] Manual app-password entry as a fallback
- [x] Find the server from a partial address: `https` before `http` when no scheme is given, then the same in the `/nextcloud` folder; ask before using an unencrypted connection the user did not type
- [x] Support logging in with an email address: look up the user ID that file paths need and store it with the account

**Dependencies:**

- NUT-040


<a id="nut-042" class="task" data-status="done" data-task-type="feature"></a>

### Implement Android Folder Pair Setup

**ID:** NUT-042  
**Status:** Done  
**Type:** Feature

**Description:**  
Let users map a device folder to a Nextcloud folder and configure how it syncs. Device folders are picked through the Storage Access Framework so the app needs no "all files access" permission and stays Play Store compatible.

**Requirements:**

- [x] Pick a local folder with `ACTION_OPEN_DOCUMENT_TREE` and persist the URI permission
- [x] Implement `LocalFs` over `DocumentFile` / `DocumentsContract` (list, stat, read, write via temp + rename, delete, mkdir; no mtime: Android offers no way to set it in a picked folder)
- [x] Remote folder browser built on remote listing, with "create folder"
- [x] Pair settings: sync mode, delete policy, conflict policy, filter patterns, Wi-Fi only, charging only, and enabled/disabled
- [x] Folder pair list screen with add, edit, and delete (deleting a pair also clears its sync state)

**Dependencies:**

- NUT-041


<a id="nut-043" class="task" data-status="done" data-task-type="feature"></a>

### Implement Android Manual Sync, Status, and Conflict UI

**ID:** NUT-043  
**Status:** Done  
**Type:** Feature

**Description:**  
Run a sync on demand and show users what happened, including conflicts that need a decision.

**Requirements:**

- [x] "Sync now" per pair and for all pairs, with live progress (current file, bytes, counts) and cancel
- [x] Per-pair status: last sync time, result, files transferred, and errors
- [x] Conflicts screen: list deferred conflicts and resolve each by keeping local, keeping remote, or keeping both
- [x] Sync history / log screen with per-run summaries and error details
- [x] Dry-run preview showing what a sync would change before running it

**Dependencies:**

- NUT-042


<a id="nut-044" class="task" data-status="done" data-task-type="feature"></a>

### Implement Android Scheduled Background Sync

**ID:** NUT-044  
**Status:** Done  
**Type:** Feature

**Description:**  
Sync folder pairs automatically in the background on a schedule, respecting battery and network constraints and Android's background execution limits.

**Requirements:**

- [x] Per-pair periodic sync with WorkManager (intervals from 15 minutes up) that survives reboots and app updates
- [x] Apply the pair's constraints: unmetered network, charging, and battery not low
- [x] Promote long runs to a foreground service (`dataSync` type) with an ongoing progress notification and a cancel action
- [x] Retry with backoff on network errors; never run two syncs of the same pair at once
- [x] Notifications for failures and new conflicts (with a user setting to silence them)
- [x] Request battery-optimization exemption only when the user opts in, with an explanation

**Dependencies:**

- NUT-043


<a id="nut-045" class="task" data-status="done" data-task-type="feature"></a>

### Implement Android Instant Sync on Local Changes

**ID:** NUT-045  
**Status:** Done  
**Type:** Feature

**Description:**  
For upload-capable pairs, start a sync soon after new files appear on the device (for example new photos), instead of waiting for the next scheduled run.

**Requirements:**

- [x] Observe local changes for pairs with instant sync enabled (`JobScheduler` content URI triggers on MediaStore; WorkManager's lose changes that start the app)
- [x] Debounce bursts of changes and enqueue expedited work that respects the pair's constraints
- [x] Per-pair "instant sync" toggle in pair settings

**Dependencies:**

- NUT-044


<a id="nut-046" class="task" data-status="pending" data-task-type="chore"></a>

### Package and Release the Android App

**ID:** NUT-046  
**Status:** Pending  
**Type:** Chore

**Description:**  
Produce signed release builds and prepare distribution channels.

**Requirements:**

- [ ] Release build configuration with R8/minification and release signing driven by CI secrets
- [ ] Attach signed APK/AAB artifacts to tagged GitHub releases
- [ ] Prepare F-Droid metadata (reproducible build notes, description, screenshots)
- [ ] Prepare a Play Store listing draft, including the data safety form and the `dataSync` foreground service justification
- [ ] Add an Android section to the docs and the website

**Dependencies:**

- NUT-045


<a id="nut-047" class="task" data-status="pending" data-task-type="epic"></a>

### Epic: Android Folder Sync App

**ID:** NUT-047  
**Status:** Pending  
**Type:** Epic

**Description:**  
An ad-free Android app that maps device folders to Nextcloud folders and keeps them in sync (upload-only, download-only, two-way, and mirror modes) on a schedule and on local changes, with a shared Rust sync engine that is also exposed headlessly as `nut sync`. The engine and bindings are designed so an iOS app can be added later. This epic is done when all of its dependencies are done.

**Requirements:**

- [ ] All dependency tasks are done
- [ ] End-to-end check on a real device: add an account, create a two-way pair, sync, edit on both sides, resolve the conflict, and confirm scheduled background sync runs

**Dependencies:**

- NUT-030
- NUT-031
- NUT-032
- NUT-033
- NUT-034
- NUT-035
- NUT-036
- NUT-037
- NUT-038
- NUT-039
- NUT-040
- NUT-041
- NUT-042
- NUT-043
- NUT-044
- NUT-045
- NUT-046
- NUT-052


<a id="nut-048" class="task" data-status="done" data-task-type="chore"></a>

### Adopt Draft-Then-Publish Build and Release Workflow

**ID:** NUT-048  
**Status:** Done  
**Type:** Chore

**Description:**  
Today a `v*` tag push immediately builds and publishes a public GitHub release, without checking that CI passed or that the commit is on `develop`. The Pages deploy for the tag is rejected by the `github-pages` environment rule, branches are moved by hand, and the version logic exists twice (`nextcloud_client/build.rs` and `release.yml`). Restructure the pipeline after the Metropolis project's model. A tag push makes CI build and test the release binaries and create a **draft** release. A manually started Release workflow then validates the tag, requires passing CI, moves branches, publishes that draft, and only then deploys GitHub Pages.

**Requirements:**

- [x] Add a single `scripts/compute-version.sh` that derives the version from git tags, so `-dev` versions never need to be tagged by hand. A commit with a release tag (`vX.Y.Z` or `vX.Y.Z-rc1`) uses that tag, preferring the greatest unsuffixed tag if it has several. An untagged commit takes the greatest semver tag reachable through all of its parents (`git tag --merged <rev>`, which covers merged release branches), adds 1 to the patch number, and appends `-dev` (`v0.2.0` → `0.2.1-dev`). With no reachable tags it uses `0.0.1-dev`. Existing `-dev` tags are ignored by default; optionally, a `-dev` tag newer than every release tag is used as-is to announce a minor or major bump (e.g. `v0.3.0-dev`)
- [x] Use `compute-version.sh` from `nextcloud_client/build.rs` (keeping the existing `NUT_VERSION` override), `ci.yml`, and `release.yml`; warn on shallow clones, where tags may be missing
- [x] Add tests for `compute-version.sh` using throwaway git repos: tagged commit; untagged commit after a release tag; a merge whose second parent carries the higher tag (e.g. a release branch tagged and merged back into `develop`); `-dev` and `-rc` tags; no tags
- [x] Add `scripts/changelog.sh` (`get-version`, `notes`) and switch `CHANGELOG.md` to a `# Changelog for vX.Y.Z` header. Release notes are the text under the header with HTML comments removed; empty notes block a release, and a header that names a different version than the tag only warns
- [x] Run `ci.yml` on `v*` tag pushes too, keeping the existing multi-OS test matrix, the skip-already-passed logic, and the `ci/gate` status
- [x] Move the CLI (five targets) and Tauri GUI (three platforms) release builds into `ci.yml` jobs that run only on release tags (not `-dev`, and only when the computed version equals the tag) after tests pass. They create or update a draft release with all binaries, `SHA256SUMS`, and the changelog notes, and never modify an already-published release. Fail the build if a binary or bundle version does not match the computed version
- [x] Make `release.yml` run only on `workflow_dispatch` with a `tag` input. Before changing anything, refuse: malformed tags, `-dev` tags, missing tags, tags whose commit would build as another version, and commits without a successful `ci/gate`; each refusal says why in the job summary
- [x] In `release.yml`, after validation: require the tagged commit to be on `develop`, fast-forward `main` to it (fail if that is not possible), and create `releases/vX.Y.Z` from the tag
- [x] Publish the draft release that CI built (promote it, do not rebuild); mark versions with a suffix (e.g. `-rc1`) as prereleases
- [x] After the GitHub release is published, deploy GitHub Pages from `release.yml` (or call `deploy.yml`) with the released version; remove the `v*` tag trigger from `deploy.yml` and keep the `develop` push deploy for documentation changes
- [x] Document the release process in `CONTRIBUTING.md` or `docs/`: steps, versioning rules, changelog format, and the post-release step (reset `CHANGELOG.md` for the next version; no `-dev` tag is needed)

**Dependencies:**

- NUT-025
- NUT-027


<a id="nut-049" class="task" data-status="done" data-task-type="chore"></a>

### Create Agent-Ready Template for the Draft-Then-Publish Release System

**ID:** NUT-049  
**Status:** Done  
**Type:** Chore

**Description:**  
Package the build and release system from NUT-048 as a template that another AI agent can follow to set up the same system in a different repository, which may use a different language or build tool. The template should explain what each part does and why, list the decisions and placeholders the agent must fill in, and say how to verify the result. Where it would otherwise copy workflow files, it should link to the live versions in this repository's workflows directory: https://github.com/headhunter45/NextcloudUploadTool/tree/develop/.github/workflows

**Requirements:**

- [x] Add the template at `docs/templates/release-system-setup.md`, written as instructions to an agent: goal, prerequisites, ordered setup steps, and a definition of done
- [x] Describe the model: tag-derived versions, CI on branches, PRs, and tags; release tags produce a draft release from CI-built artifacts; a manual Release workflow validates the tag, requires passing CI, fast-forwards `main`, creates `releases/vX.Y.Z`, publishes the draft, then runs downstream publish steps (e.g. GitHub Pages)
- [x] Reference the reference workflow files (`ci.yml`, `release.yml`, `deploy.yml`) by URL under `https://github.com/headhunter45/NextcloudUploadTool/tree/develop/.github/workflows` instead of embedding them, and say which parts are project-specific (build matrix, toolchains, artifact names) and which are generic (tag validation, CI check, branch handling, draft promotion)
- [x] Include or link the portable scripts (`compute-version.sh`, `changelog.sh`, and the CI-check helper), with their contracts: inputs, outputs, exit codes, versioning rules, and changelog format
- [x] List the placeholders and decisions to resolve: default and integration branches, release branch prefix, the required CI check name, artifact list, prerelease suffix rules, extra publish targets, and whether to promote drafts or rebuild
- [x] List the GitHub settings the workflows depend on: required status checks or rulesets on `main`/`develop`, workflow permissions, the `github-pages` environment's deployment branch rules, Pages source set to GitHub Actions, and any secrets for extra publish targets
- [x] Include a verification checklist: a `-dev` tag creates no release; a release tag creates a draft with every artifact and the changelog notes; the Release workflow refuses an untested commit and a commit not on `develop`; a valid release publishes, moves branches, and deploys Pages
- [x] Include an adaptation section for non-Rust projects (where the version is injected into the build, and where artifacts come from), and a short troubleshooting section (e.g. the environment protection rejection for tag-triggered Pages deploys)
- [x] Link the template from the release process documentation added in NUT-048

**Dependencies:**

- NUT-048


<a id="nut-050" class="task" data-status="done" data-task-type="bug"></a>

### Retry Folder Creation When the Server Reports HTTP 423 Locked

**ID:** NUT-050  
**Status:** Done  
**Type:** Bug

**Description:**  
Every upload first creates its parent folders level by level with WebDAV `MKCOL`. While Nextcloud creates a folder it locks it, so a second client creating the same folder at that moment gets `HTTP 423 Locked` (`OCA\DAV\Connector\Sabre\Exception\FileLocked`). `create_folder` only accepts 201 and 405, so the whole upload fails. This happens to parallel uploads into the same new folder (it intermittently fails the integration suite, whose tests share `IntegrationTests/`), and will affect the sync engine, which creates many folders.

**Requirements:**

- [x] Treat `423 Locked` from `MKCOL` as temporary: retry with a short exponential backoff for a bounded number of attempts
- [x] Keep treating 201 and 405 (already exists) as success, including when they arrive on a retry
- [x] Return the server error, with the original 423 status and message, if the folder is still locked after the last attempt
- [x] Add unit tests: a lock that clears (423 then 201), a lock that clears into "already exists" (423 then 405), and a lock that never clears (error after the bounded attempts)

**Dependencies:**

- NUT-029


<a id="nut-051" class="task" data-status="pending" data-task-type="chore"></a>

### Clean Up All Clippy Warnings

**ID:** NUT-051  
**Status:** Pending  
**Type:** Chore

**Description:**  
`cargo clippy --workspace --all-targets` reports warnings that predate the Android sync work, and that work may leave a few more. Once the Android epic is finished, fix every Clippy warning in the workspace so new warnings stand out. As of NUT-036 there are 12: `nextcloud_client` (manual `div_ceil` in `client.rs`, a derivable `Default` impl and two `unwrap_or_else` closures in `sharing.rs`), the `cli` binary (five needless borrows in `main.rs`), and the `cli` integration tests (`trim` before `split_whitespace` and a collapsible `if`).

**Requirements:**

- [ ] `cargo clippy --workspace --all-targets` reports no warnings, including the GUI crate (`gui/src-tauri`) and code added by the Android tasks
- [ ] Also clean with `--no-default-features --features rustls` for `nextcloud_client` and `nextcloud_sync` (the Android build)
- [ ] Fixes do not change behaviour; any `#[allow(...)]` is narrowly scoped and has a comment explaining why
- [ ] `cargo test --workspace` passes and the GUI still builds
- [ ] Add a Clippy step to CI that fails on warnings (`-D warnings`) so the workspace stays clean

**Dependencies:**

- NUT-047


<a id="nut-052" class="task" data-status="done" data-task-type="bug"></a>

### Detect Same-Second Server Changes with Checksums

**ID:** NUT-052  
**Status:** Done  
**Type:** Bug

**Description:**  
Nextcloud can keep a file's ETag when the file is overwritten within the same second, even when its size and content change (measured on Nextcloud 35.0.4: 10/10 immediate overwrites, 8/10 with a different `X-OC-MTime`, 0/5 when the writes were 1.1 s apart). The cause is `lib/private/Files/Cache/Scanner.php`, which reuses the cached ETag when the whole-second storage mtime is unchanged. The planner also treats two files with the same size and modification time as identical, so a same-size edit on both sides in the same second is missed (seen while writing the NUT-038 integration test). The planner also compares only the ETag for server files, not their size: the NUT-037 scenarios showed a server edit from 6 to 14 bytes, made in the same second as the previous upload, being missed and never picked up by later runs. Those scenarios currently wait just over a second before overwriting a server file; remove that wait in `remote_put` once this is fixed.

Close the gap with SHA1 checksums. Nextcloud stores an `OC-Checksum` header sent with an upload and returns it as `oc:checksums` in `PROPFIND` and as `OC-Checksum` on `GET`. It never verifies it, it clears it when a client overwrites the file without one, it keeps it across moves and renames, and it stores one sent on the final `MOVE` of a chunked upload. `PROPPATCH` on `oc:checksums` is forbidden, so a checksum can only be set by uploading. No custom `nut:checksum` property is needed.

The state database keeps two separate things per file: the server's checksum exactly as last seen (the full `oc:checksums` value, whatever algorithms it lists, or none), and our own SHA1 of the local content. Server changes are found by comparing the server's current checksum with the recorded server checksum, never with our local SHA1. So a file downloaded without a checksum is recorded as "server had none", and it only counts as changed if a checksum later appears; a file whose checksum was uploaded by another client (wrong, or another algorithm) only counts as changed if that value changes. A changed checksum means the server side changed. The planner handles it as a server change (download, or a conflict if the local file also changed), never as a reason to upload. Local changes are still found from the local size and modification time (and the stored SHA1). What stays open: files never uploaded with a checksum, overwritten twice in the same second by a client that sends none, with the size unchanged.

**Requirements:**

- [x] Every upload sends `OC-Checksum: SHA1:<hex>`: single `PUT` uploads hash the file first; chunked uploads hash the bytes as they are sent and send the checksum on the final `MOVE`, so large files are read once and the checksum always matches the bytes uploaded
- [x] Folder listings request `oc:checksums` and expose the SHA1 (if any) on remote entries; downloads read the `OC-Checksum` header
- [x] The state database records, per file, the server's size and its checksum string exactly as returned (all algorithms, or none) alongside the ETag, and separately our content SHA1 together with the local size and modification time it was computed for; after an upload the recorded server checksum is the `SHA1:` value we sent, after a download it is whatever the server returned (possibly none) while our SHA1 is computed from the downloaded bytes; bump the schema version and migrate existing databases (existing rows get "server checksum unknown", which is filled in from the next listing without counting as a change)
- [x] Hashes come for free during uploads and downloads and are reused while the local size and modification time are unchanged; unchanged files are never re-read
- [x] The planner counts a server file as unchanged only if its ETag, size and checksum string all match what the database recorded for the server; our local SHA1 is never compared with the recorded server checksum for this (a downloaded file without a checksum stays unchanged while its ETag and size match and it still has none, and is never re-uploaded because of it)
- [x] When both sides changed and the sizes match, hash the local file (or reuse its stored hash) and compare it with the server's current `SHA1:` checksum: equal means in sync and only the state is recorded; different means a conflict; if the server has no SHA1 (none, or only other algorithms) the contents can't be compared without downloading, so it is a conflict
- [x] Optionally, a local file whose modification time changed but whose size and stored hash still match is not re-uploaded
- [x] Unit tests for the planner rules and the migration; an integration test on the real server that overwrites a synced file in the same second with the same ETag and confirms the change is detected
- [x] Update `docs/cli-reference.md` (how changes are detected) and CHANGELOG.md

**Dependencies:**

- NUT-036
- NUT-038


<a id="nut-053" class="task" data-status="done" data-task-type="bug"></a>

### Fix Email Logins in the CLI and Desktop App

**ID:** NUT-053  
**Status:** Done  
**Type:** Bug

**Description:**  
Nextcloud lets users log in with their email address, and Login Flow v2 then returns the email as the login name. Authentication needs that login name, but WebDAV paths (`/remote.php/dav/files/<user id>/`) need the user ID, so after an email login every file request fails with 404. NUT-041 fixed this for the Android app: the library can look up the user ID (`fetch_user_id`) and keep it with the account (`set_user_id`). `nut login` and the desktop app did not use it yet.

**Requirements:**

- [x] `nut login` (browser, `--manual`, and `--username`/`--app-password`) looks up the user ID and stores it with the account
- [x] The desktop app's browser and manual logins do the same
- [x] Never lose the app password from a browser login because the lookup failed
- [x] Integration test: log in with an email address, then upload a file

**Dependencies:**

- NUT-041


<a id="nut-054" class="task" data-status="done" data-task-type="feature"></a>

### Follow the Home Page's Redirect When Finding a Server

**ID:** NUT-054  
**Status:** Done  
**Type:** Feature

**Description:**  
Server address detection (NUT-041) tries the address itself and its `/nextcloud` folder. Hosts that keep Nextcloud in a folder with another name often redirect their home page to it, so following that redirect finds the server without guessing names.

**Requirements:**

- [x] When the root and `/nextcloud` are not a Nextcloud, open the home page (`https` before `http`) and check the address its HTTP redirects lead to
- [x] Only do so when the user typed no folder, and never for a scheme that could not be reached
- [x] Keep asking before a login over an unencrypted address the user did not type

**Dependencies:**

- NUT-041


---

<a id="task-system-rules"></a>

## Task System Documentation & Rules

This section defines how contributors and AI agents must interpret, update, and maintain this `Tasks.md` file.

### Single Source of Truth (SSOT)

- **Task Anchor Tag**: The HTML anchor tag directly above each task title is the SSOT for machine-readable attributes:
  - **Task ID**: `id` attribute (lowercase, e.g. `id="nut-001"`)
  - **Task Status**: `data-status` attribute (must match a value in `task-statuses` frontmatter)
  - **Task Type**: `data-task-type` attribute (must match a value in `task-types` frontmatter)
- **Detailed Task Section**: The markdown text under the task heading is the SSOT for human-readable content:
  - Task title (`### Title`)
  - Task ID label (`**ID:** NUT-XXX`)
  - Task status label (`**Status:** ...`)
  - Task type label (`**Type:** ...`)
  - Description, Requirements checklist (`- [ ] ...`), and Dependencies.
- **Rendered Sections**: Tables marked as `(Rendered from ...)` are non-canonical views generated from frontmatter and task anchor/detail sections.

### Task Lifecycle & Status Values

Tasks progress through defined statuses:

1. `triage`: Under initial evaluation and specification. Missing requirements allowed.
2. `pending`: Scope defined and ready for active work.
3. `in_progress`: Active implementation in progress.
4. `done`: Done. Work complete, requirements checked, and verified.
5. `blocked`: Blocked by an external obstacle or unmet dependency.
6. `cancelled`: Deprecated or abandoned.

### Formatting & Identification Invariants

- **Task ID Schema**: `${project.prefix}-XXX` where `XXX` is a zero-padded monotonic 3-digit number (e.g. `NUT-001`).
- IDs must be monotonic and never renumbered or reused.
- Anchor IDs are lowercase: `<a id="nut-001" class="task" data-status="pending" data-task-type="foundation"></a>`.
- Table and header IDs are uppercase: `[NUT-001](#nut-001)`.
- Dependencies list **direct dependencies only** (no transitive dependencies).
- Checklists must use standard GitHub Markdown `- [ ]` and `- [x]`.
- Spacing: Use two blank lines between detailed task blocks. Horizontal rules (`---`) are reserved for separating major top-level sections.

### Table & Section Sorting Rules

- **Tasks Summary Table**:
  - Non-Done/open tasks (`triage`, `pending`, `in_progress`, `blocked`) are positioned at the top.
  - Done/done tasks are positioned at the bottom, sorted in **ascending numeric order** by task ID (`NUT-001`, `NUT-002`, `NUT-003`, ...).
- **Detailed Tasks Section**:
  - All detailed task sections remain in **strictly ascending numeric order** (`NUT-001`, `NUT-002`, `NUT-003`, ...).

### Contributor & Agent Workflow

1. **One Task at a Time**: Only one task is moved to `in_progress` and worked on per development turn.
2. **Verification First**: All unit and workspace tests (`cargo test --workspace`) and frontend builds (`cd gui && npm run build`) must pass cleanly before marking a task Done.
3. **Commit Handoff**: The agent updates [Tasks.md](#tasks-summary) upon task completion and pauses for the user to make the git commit. The agent does not execute commits or destructive git operations.

---

<a id="task-statuses"></a>

## Task Statuses (Rendered from task-statuses)

| Value         | Label       | Description                                                                                 |
| ------------- | ----------- | ------------------------------------------------------------------------------------------- |
| `triage`      | Triage      | The task is being evaluated and prioritized. It may still be missing important information. |
| `pending`     | Pending     | The task is ready to be acted on.                                                           |
| `in_progress` | In Progress | The task is currently being worked on.                                                      |
| `done`        | Done        | The task has been completed.                                                                |
| `blocked`     | Blocked     | The task cannot proceed due to an obstacle or dependency.                                   |
| `cancelled`   | Cancelled   | The task was decided against or is no longer relevant.                                      |

---

<a id="task-types"></a>

## Task Types (Rendered from task-types)

| Value         | Prefix | Label       | Description                                                             |
| ------------- | ------ | ----------- | ----------------------------------------------------------------------- |
| `foundation`  | FND    | Foundation  | Core project setup, repo structure, build system, and shared libraries. |
| `feature`     | FEA    | Feature     | A new feature to implement.                                             |
| `bug`         | BUG    | Bug         | A defect or incorrect behavior to fix.                                  |
| `chore`       | CHR    | Chore       | Routine maintenance or cleanup work.                                    |
| `integration` | INT    | Integration | Connecting components together or integrating external systems.         |
| `epic`        | EPC    | Epic        | A large body of work tracked as a group of tasks; done when all of its dependencies are done. |
