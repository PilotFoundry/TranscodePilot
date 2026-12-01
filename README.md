# TranscodePilot

[![CI](https://github.com/PilotFoundry/TranscodePilot/actions/workflows/ci.yml/badge.svg)](https://github.com/PilotFoundry/TranscodePilot/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)
[![Release](https://img.shields.io/github/v/release/PilotFoundry/TranscodePilot?include_prereleases&label=release)](https://github.com/PilotFoundry/TranscodePilot/releases/tag/v0.1.0)
[![Development preview](https://img.shields.io/badge/version-0.2.0_dev-orange.svg)](CHANGELOG.md)

Local media converter for macOS, by **PilotFoundry**.
Version **0.2.0-dev** (Rust core + CLI + Tauri v2 desktop preview). Independent of SwitchPilot.

Canonical source: <https://github.com/PilotFoundry/TranscodePilot>.
The legacy `v0.1.0` Swift preview remains archived under tag
[`v0.1.0`](https://github.com/PilotFoundry/TranscodePilot/releases/tag/v0.1.0).

[简体中文](README.zh-Hans.md) · [繁體中文](README.zh-Hant.md) · [日本語](README.ja.md)

![TranscodePilot v0.2 desktop workbench](docs/images/light-valid.png)

## Supported conversions & tools

- **Video**: MP4 (H.264), HEVC (H.265 `hvc1`), WebM (VP9 + Opus), MKV, Apple ProRes 422 — probes Apple VideoToolbox/AudioToolbox hardware encoders and automatically falls back to software encoding if unavailable.
- **Animation**: Palette-optimized Animated GIF and Animated WebP (with pure-Rust RIFF fallback when local FFmpeg lacks `libwebp`).
- **Audio**: MP3, M4A (AAC), FLAC, WAV (also extracts audio from video files).
- **Images & static SVG**: PNG, JPEG, WebP, HEIC, AVIF (with automatic EXIF orientation and 80 MP input / 40 MP output memory guards), plus static self-contained SVG → raster/PDF via safety-validated `rsvg-convert` (96 dpi units, 16,384 px / 40 MP limits).
- **PDF**: Multi-image → PDF, Merge PDFs, and PDF → PNG/JPEG pages (macOS CoreGraphics).
- **Queue & editing**: Auto-grouping by media type, concurrent execution (default 4, persisted in `settings.toml`), Smart Remux (`Copy`), 4 quality tiers + Custom, target file size bitrate solver, resize/rotate/flip/volume/crop/trim, lossless or re-encoded Stitch, subtitle auto-discovery (`[lang]` / `.lang`) with soft-mux or burn-in, per-item/group Reconvert & Retry, and TOML custom FFmpeg presets (with shell-quoted argument parsing).
- **Tools**: MP4 web optimization (`faststart`), Audio + Image → Video, Video → Image frames, lossless Track Export, Multi-Preset concurrent fan-out, and local metadata editing (`lofty`, defaulting to a non-overwriting `*_tagged` copy with explicit in-place opt-in).
- **UI & macOS integration**: English, 简体中文, 繁體中文, 日本語; WCAG 2.1 AA contrast (`>= 5.03:1`), native `File` / `Help` menus, Finder "Open With", and read-only source handling with atomic non-overwriting outputs (`-1`, `-2`, …).

## Build and run

Requires macOS (Apple Silicon verified; macOS 14.0 deployment target; Intel not yet tested), Rust 1.88+, Bun, and locally installed external engines:

```sh
brew install ffmpeg librsvg
make doctor
make check
make build
```

Run in development mode or build, verify, and package a local `.app` bundle:

```sh
make dev      # Tauri v2 dev window
make app      # Local Release TranscodePilot.app + ad-hoc codesign (not notarized)
make verify   # codesign --verify --deep --strict, Info.plist, arm64, otool -L, 4-locale i18n parity
make package  # .build/release/TranscodePilot-<version>-arm64.zip + .sha256
```

CLI usage examples:

```sh
cargo run -p transcodepilot-cli -- doctor
cargo run -p transcodepilot-cli -- presets
cargo run -p transcodepilot-cli -- convert -p mp4-hevc -q high input.mov
cargo run -p transcodepilot-cli -- tools faststart input.mp4 output_fast.mp4
```

## Boundaries

- No application network requests, accounts, telemetry, or background services.
- All FFmpeg/`ffprobe` invocations enforce `-protocol_whitelist file,pipe`,
  bounded probes (`-probesize 64M`, `-analyzeduration 100000000`), and execution
  timeouts.
- SVG safety policy rejects scripts, animations, `foreignObject`, XML entities /
  `DOCTYPE`, linked/embedded `href`, and external CSS (`@import`, `@font-face`,
  non-`#` `url(...)`). SVG validation is a local preflight policy, not a general
  renderer sandbox.
- Output publication uses atomic `O_CREAT | O_EXCL` slot reservation plus a
  sibling `.tp-tmp-*` file and `rename()` (verified on both APFS and real
  mounted ExFAT volumes). Cancelling an active job terminates its process group
  and removes temporary/partial files.
- Engine binaries (`ffmpeg`, `ffprobe`, `rsvg-convert`) are not bundled.

See [product principles](docs/CORE.md), [changelog](CHANGELOG.md),
[third-party notices](THIRD_PARTY_NOTICES.md), [contributing](CONTRIBUTING.md),
[security](SECURITY.md), [privacy](PRIVACY.md), [support](SUPPORT.md), and
[governance](GOVERNANCE.md).

## Engines and licensing

Application source is licensed under **MIT** ([LICENSE](LICENSE)). External tools
(`FFmpeg`, `librsvg`) are separately installed by the user under their own
licenses (Homebrew `ffmpeg` is GPL-enabled). Compiled Rust/Tauri dependencies
include unmodified transitive `MPL-2.0` crates and zero GPL/AGPL-only crates;
see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for the complete notice.
