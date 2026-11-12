# MusicDesk

Windows-first music search, download and tag-management desktop app, being rebuilt with Rust and GPUI. The prior Avalonia implementation remains in `MusicDesk/` as a migration reference, and the existing website remains in `music-downloader/`.

## Build

Install the stable Rust MSVC toolchain and Visual Studio C++ Build Tools. GPUI release builds also need the Windows SDK shader compiler (`fxc.exe`). Then run:

```powershell
cargo run -p musicdesk
```

Check and build a release executable with:

```powershell
cargo fmt --all -- --check
cargo test --workspace --locked
cargo build -p musicdesk --release --locked
```

GitHub Actions runs these checks on pushes, pull requests and manual dispatches. Successful Windows builds are uploaded as the `musicdesk-windows-x64` workflow artifact for 14 days. Pushing a version tag such as `v0.1.0` also creates a GitHub Release with the Windows executable attached.

## Project status

The Rust/GPUI application is an initial UI and CI scaffold. Search providers, downloads, lyrics, tagging, credential storage and the plugin protocol still need to be migrated from the reference implementation.
