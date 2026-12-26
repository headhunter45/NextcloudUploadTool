# Project Architecture & Developer Setup

This document describes the architectural layout, internal protocols, security model, and developer setup for the **Nextcloud Upload Tool**.

---

## 1. Workspace Layout

The repository is organized as a Cargo workspace with these primary crates:

```
nextcloud-upload-tool/
├── nextcloud_client/         # Shared Rust core library
│   ├── src/
│   │   ├── auth.rs           # Nextcloud Login Flow v2 client & polling
│   │   ├── client.rs         # NextcloudClient WebDAV client & status checks
│   │   ├── config.rs         # ClientConfig and URL normalization
│   │   ├── credentials.rs    # CredentialStore (OS Keychain + accounts.json)
│   │   ├── download.rs       # Direct-download URL generator
│   │   ├── progress.rs       # Async ProgressStream & progress callbacks
│   │   └── sharing.rs        # OCS Sharing API (public share link creation)
├── nextcloud_sync/           # Folder sync engine (planner, executor, SQLite state)
├── mobile_ffi/               # UniFFI bindings of the client and sync engine for Kotlin/Swift
├── cli/                      # CLI binary (`nut`)
│   └── src/
│       └── main.rs           # Clap CLI parser, upload handlers, terminal output
├── gui/                      # Desktop application (Tauri v2 + React 19 + Tailwind CSS)
│   ├── src/                  # React + TypeScript frontend
│   │   ├── App.tsx           # UI tabs, drag-and-drop, state management
│   │   └── App.css           # Styling and responsive layout
│   └── src-tauri/            # Tauri Rust backend
│       ├── src/commands.rs   # IPC command handlers forwarding to nextcloud_client
│       └── tauri.conf.json   # Multi-platform bundle configuration
├── android/                  # Android app, "Folder Sync for Nextcloud" (Kotlin + Jetpack Compose)
├── web/                      # Project website & documentation SPA (React 19 + Tailwind CSS)
│   └── src/
│       ├── App.tsx           # Marketing landing page, CLI playground, & docs explorer
│       └── releases.ts       # Dynamic GitHub release version & binary link resolver
└── docs/                     # Documentation & user guides
```

---

## 2. Shared Core Architecture (`nextcloud_client`)

Both the CLI and GUI frontends share the `nextcloud_client` crate to ensure consistent behavior:

- **WebDAV Upload Pipeline**:
  - Implements HTTP PUT requests against Nextcloud's WebDAV endpoint (`/remote.php/dav/files/<user>/<path>`).
  - Employs streaming request bodies wrapped in a custom `ProgressStream` to capture transferred byte counts in real time without buffering large files in RAM.
  - Automatically handles intermediate remote directory resolution.

- **OCS Sharing API**:
  - Interacts with `/ocs/v2.php/apps/files_sharing/api/v1/shares` using OCS headers (`OCS-APIRequest: true`).
  - Creates public read-only shares (`shareType=3`, `permissions=1`) with optional password protection.
  - Generates canonical public share links (`/index.php/s/<token>`) and direct download links (`/index.php/s/<token>/download`).

- **Unified Credential Storage**:
  - **Keyring Service**: Keyring service identifier `me.majinnaibu.nut`.
  - **Account Metadata**: Stored in `~/.config/nut/accounts.json` containing account IDs, server URLs, usernames, labels, and default account flags.
  - **Secrets**: App passwords and tokens are stored in the OS native keychain (Apple Keychain on macOS, Windows Credential Manager on Windows, and Secret Service on Linux). The Android app encrypts them with a key in the Android Keystore and keeps them in its private, never backed-up storage.

---

## 3. GUI Architecture & IPC Bridge

The GUI is built with **Tauri v2** using a lightweight React frontend:
- **Tauri Commands**: Defined in `gui/src-tauri/src/commands.rs` exposing async Rust functions (`upload_file`, `get_accounts`, `login_v2_start`, `login_v2_poll`, `set_default_account`, etc.) to TypeScript.
- **Event Streaming**: As WebDAV uploads progress, the Rust backend emits `upload-progress` events to the Tauri webview containing `file_id`, `bytes_transferred`, `total_bytes`, and `percent`.
- **Drag-and-Drop Integration**: The native OS drag-and-drop listener intercepts dropped files and invokes `get_file_info` to populate the upload queue.

---

## 4. Developer Setup & Testing

### Running Tests
```bash
# Run all unit and integration tests across the workspace
cargo test --workspace

# CI also fails on any Clippy warning
cargo clippy --workspace --all-targets -- -D warnings

# Run CLI tests only
cargo test -p nut

# Run core library tests only
cargo test -p nextcloud_client
```

### Building the Mobile Bindings
`mobile_ffi` exposes one object, `NutCore`, plus interfaces the app implements: `SecretStore` (Android Keystore, iOS Keychain), `LocalFs` (Storage Access Framework) and `SyncListener` (progress). To build the Android libraries for `arm64-v8a`, `armeabi-v7a` and `x86_64`, and generate the Kotlin code:

```bash
# Once: the build tool, the Rust targets, and the NDK
cargo install cargo-ndk
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
sdkmanager 'ndk;28.2.13676358'

# Writes target/android/jniLibs and target/android/kotlin
scripts/build-android.sh
```

Pass ABI names to build only those, and `--debug` for a faster build (`scripts/build-android.sh --debug arm64-v8a`).

Names in `mobile_ffi` end up in Kotlin code, so avoid ones that clash there: a method called `close`, or types named like common `java.io` classes.

### Building the Android App
Open `android/` in Android Studio, or build it from a terminal with JDK 21. The Gradle build runs `scripts/build-android.sh` itself, so it needs the tools listed above, plus the Android SDK (`ANDROID_HOME`, or the `android/local.properties` file Android Studio writes).

```bash
cd android

# The debug APK (in app/build/outputs/apk/debug), unit tests and lint
./gradlew assembleDebug testDebugUnitTest lintDebug

# Faster while developing: build the Rust library for one ABI only
./gradlew installDebug -Pnut.abis=arm64-v8a
```

With a device or emulator connected, `./gradlew connectedDebugAndroidTest` also tests password encryption with the real Android Keystore, and file access in the first folder set up in the app (skipped if there is none; the tests work in a new subfolder and delete it).

The unit tests call the Rust library through the generated Kotlin code on your computer; no device is needed.

`./gradlew assembleRelease` builds the release APK, shrunk with R8. It is not signed unless a key is given; see [Building & Releasing](releasing.md#7-android). Classes that native code finds by name need a rule in `android/app/proguard-rules.pro`, and their absence shows only when the app runs, so try the release build on a device after adding such code.

### Running GUI in Development Mode
```bash
# In terminal 1: start Vite dev server
cd gui
corepack enable
yarn install
yarn dev

# In terminal 2: run Tauri dev desktop app
cargo run -p gui
# Or use Tauri CLI
yarn tauri dev
```
