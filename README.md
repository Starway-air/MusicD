# MusicD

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

## Current features

The Rust/GPUI application currently provides aggregated ChKSz search across NetEase, QQ Music and Kugou; source filters and per-track quality selection; queued downloads with automatic filenames; optional metadata and lyric tagging with word-synchronized lyrics preferred over line lyrics; separate embedded-lyric and `.lrc` settings; Windows Credential Manager storage for the API key; and local-folder scanning with field-selective tag editing.

The extensible provider plugin SDK and full installer/release packaging remain future work. The local library editor currently exposes title, artist, album and lyrics fields. ChKSz requires a user-supplied API key configured in Settings.

## Desktop interface

The workspace follows quiet.md's full-height layout: a collapsible glass sidebar, integrated window controls, and Settings at the bottom. Settings opens a separate workspace with General, Appearance, Sources, Downloads, Tags and About categories. Appearance supports live system/light/dark selection and a glass toggle; sidebar visibility and source filters are remembered. Use `Ctrl+\` to toggle the sidebar and `Esc` to leave Settings.

UI primitives are adapted from quiet.md under MIT; the bundled SVG icons use Lucide under ISC, plus an original MusicDesk music icon. quiet.md's restricted Nucleo assets are not included. Notices are in `licenses/` and embedded in the executable under Settings → About → Open-source licenses.
