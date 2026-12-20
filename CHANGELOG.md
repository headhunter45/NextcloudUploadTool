# Changelog — v0.2.0

## Highlights

### Large & Reliable Uploads (`nextcloud_client`)
- **Chunked Uploads (Nextcloud Chunking v2)**: Files larger than 10 MiB are split into independently transferred chunks, assembled server-side, which cooperates far better with reverse proxies and request size limits. Chunk sizes grow automatically for very large files, and the remote upload folder is cleaned up if a chunk or the assembly step fails.
- **No More 30-Second Upload Timeout**: Large uploads no longer abort after the general request timeout. Uploads now fail only when the connection actually stalls (inactivity watchdog, default 120s), while short API calls keep their normal timeout.
- **Smoother Progress**: Upload progress is reported at stream-buffer granularity, including within each chunk.
- **Clearer Errors**: `HTTP request failed` messages now include the underlying cause (for example "operation timed out").

### Project & Distribution
- **Project Website**: New documentation and marketing site at https://headhunter45.github.io/NextcloudUploadTool, deployed automatically from `develop` and on releases.
- **Package Manifests**: Homebrew, Winget, Chocolatey, and AUR manifests are included in `packaging/` (pending acceptance in their respective repositories).
- **Integration Tests**: Docker/Podman Nextcloud test harness for end-to-end testing.
- **Build Fixes**: Vendored OpenSSL for static musl CLI builds, Linux file dialog (xdg-portal) fixes, and binary versions derived from git tags.
