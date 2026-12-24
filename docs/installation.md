# Installation Guide

**Nextcloud Upload Tool (`nut`)** is available as a standalone command-line tool and a desktop GUI application across macOS, Windows, and Linux. For Android there is a separate app, [Folder Sync for Nextcloud](#android).

---

## 1. Package Managers

### macOS & Linux (Homebrew)
```bash
# Install CLI (`nut`) + shell completions:
brew install headhunter45/tap/nut

# Install macOS Desktop GUI (`Nextcloud Upload Tool.app`, Apple Silicon only):
brew install --cask headhunter45/tap/nextcloud-upload-tool
```

### Windows (Winget & Chocolatey)
```powershell
# Windows Package Manager (Winget):
winget install headhunter45.NextcloudUploadTool

# Chocolatey:
choco install nextcloud-upload-tool
```

### Arch Linux (AUR)
```bash
# Using an AUR helper (paru / yay):
yay -S nextcloud-upload-tool-bin
```

*(Manifest definitions are maintained in [`packaging/`](../packaging/README.md).)*

---

## 2. Pre-built Binaries & Installers

Download pre-built releases for your operating system from the [Releases](https://github.com/majinnaibu/nextcloud-upload-tool/releases) page.

### macOS (Apple Silicon & Intel)
- **GUI Desktop App** (Apple Silicon only): Download the `.dmg` installer, open it, and drag `Nextcloud Upload Tool.app` into `/Applications`. On Intel Macs, use the CLI.
- **CLI Binary**:
  ```bash
  # Apple Silicon (M1/M2/M3/M4)
  curl -fsSL https://github.com/majinnaibu/nextcloud-upload-tool/releases/latest/download/nut-aarch64-apple-darwin.tar.gz | tar -xz
  sudo mv nut /usr/local/bin/

  # Intel x86_64
  curl -fsSL https://github.com/majinnaibu/nextcloud-upload-tool/releases/latest/download/nut-x86_64-apple-darwin.tar.gz | tar -xz
  sudo mv nut /usr/local/bin/
  ```

### Linux (Debian, Ubuntu, Fedora, Arch, Generic)
- **Debian / Ubuntu (`.deb`)**:
  ```bash
  sudo dpkg -i nextcloud-upload-tool_0.1.0_amd64.deb
  sudo apt-get install -f
  ```
- **Fedora / RHEL (`.rpm`)**:
  ```bash
  sudo rpm -i nextcloud-upload-tool-0.1.0-1.x86_64.rpm
  ```
- **Universal AppImage**:
  ```bash
  chmod +x Nextcloud_Upload_Tool_0.1.0_amd64.AppImage
  ./Nextcloud_Upload_Tool_0.1.0_amd64.AppImage
  ```
- **Static CLI Binary (musl libc - zero external dependencies)**:
  ```bash
  curl -fsSL https://github.com/majinnaibu/nextcloud-upload-tool/releases/latest/download/nut-x86_64-unknown-linux-musl.tar.gz | tar -xz
  sudo mv nut /usr/local/bin/
  ```

### Windows
- **GUI Installer (`.msi` / NSIS `.exe`)**: Download and run `Nextcloud-Upload-Tool-Setup.exe` or `Nextcloud-Upload-Tool.msi`. Follow the installer wizard.
- **Standalone CLI**: Download `nut-x86_64-pc-windows-msvc.zip`, extract `nut.exe`, and add it to your system `%PATH%`.

### Android
**Folder Sync for Nextcloud** syncs folders on Android 8.0 and later; see the [Android App Guide](android-app.md).

1. On the device, download `folder-sync-for-nextcloud-<version>.apk` from the [latest release](https://github.com/headhunter45/NextcloudUploadTool/releases/latest). If a release has no such file, it does not include the Android app.
2. Open the file. The first time, Android asks you to allow your browser to install apps.

To update, install the newer APK over the old one; accounts and folders are kept. (The `.aab` file in the release is for app stores and can't be installed directly.)

---

## 3. Building from Source

### Prerequisites
- **Rust toolchain** (1.75+): Install via `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh`
- **Node.js** (v20, pinned in `.nvmrc`) and **Yarn Berry** (`corepack enable`)
- **Platform Development Libraries**:
  - **Linux**: `sudo apt-get install libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libssl-dev libdbus-1-dev pkg-config patchelf`
  - **macOS**: Xcode Command Line Tools (`xcode-select --install`)
  - **Windows**: Visual Studio C++ Build Tools

### Build the CLI (`nut`)
```bash
git clone https://github.com/headhunter45/NextcloudUploadTool.git
cd NextcloudUploadTool

cargo build --release -p nut
# The binary is placed at target/release/nut
```

### Build the Desktop GUI
```bash
cd gui
corepack enable
yarn install
yarn build
yarn tauri build
# The packaged bundle is located in gui/src-tauri/target/release/bundle/
```
