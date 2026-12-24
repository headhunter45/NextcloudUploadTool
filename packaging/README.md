# Package Manager Manifests

This directory contains distribution manifests for installing **Nextcloud Upload Tool (`nut`)** via platform package managers:

| Directory | Package Manager | Targets |
|---|---|---|
| [`homebrew/Formula/nut.rb`](./homebrew/Formula/nut.rb) | Homebrew Formula | macOS (`arm64`, `x86_64`) & Linux (`arm64`, `x86_64`) CLI + shell completions |
| [`homebrew/Casks/nextcloud-upload-tool.rb`](./homebrew/Casks/nextcloud-upload-tool.rb) | Homebrew Cask | macOS Desktop GUI (`.dmg`), Apple Silicon only |
| [`winget/`](./winget/) | Windows Package Manager (`winget`) | Windows `x64` CLI (`.zip`) & Desktop GUI installer (`.exe`) |
| [`chocolatey/`](./chocolatey/) | Chocolatey (`choco`) | Windows `x64` CLI (`nut.exe`) |
| [`aur/`](./aur/) | Arch User Repository (`PKGBUILD` & `.SRCINFO`) | Arch Linux (`x86_64`, `aarch64`) CLI + shell completions |
| [`fdroid/`](./fdroid/) | F-Droid (draft recipe) | Android app |
| [`play-store/`](./play-store/) | Google Play (draft listing) | Android app |

## Updating Version and Checksums

When publishing a new release, run [`scripts/update-manifests.sh`](../scripts/update-manifests.sh) with the release version and `SHA256SUMS` file:

```bash
gh release download v0.2.1 -p SHA256SUMS
./scripts/update-manifests.sh 0.2.1 SHA256SUMS && rm SHA256SUMS
```

The script fills in the version, download URLs and every checksum, including the desktop `.dmg` and `-setup.exe`. If `SHA256SUMS` is missing a file it expects, it warns, writes a placeholder of zeros for that checksum and exits with status 3; don't publish the manifests until that is fixed.

