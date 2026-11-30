# TranscodePilot

[![CI](https://github.com/PilotFoundry/TranscodePilot/actions/workflows/ci.yml/badge.svg)](https://github.com/PilotFoundry/TranscodePilot/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)
[![Release](https://img.shields.io/github/v/release/PilotFoundry/TranscodePilot?include_prereleases&label=release)](https://github.com/PilotFoundry/TranscodePilot/releases/tag/v0.1.0)
[![Development preview](https://img.shields.io/badge/version-0.2.0_dev-orange.svg)](CHANGELOG.md)

Local media converter for macOS, by **PilotFoundry**.
Version **0.2.0-dev** (Rust core + CLI + Tauri v2 desktop preview). Independent of SwitchPilot.

Canonical source: <https://github.com/PilotFoundry/TranscodePilot>.
The `v0.1.0` Swift preview remains available on `main` and under
[Releases](https://github.com/PilotFoundry/TranscodePilot/releases/tag/v0.1.0).

[简体中文](README.zh-Hans.md) · [繁體中文](README.zh-Hant.md) · [日本語](README.ja.md)

![TranscodePilot v0.2 desktop workbench](docs/images/dark-valid.png)

## Supported conversions & tools

- **Video**: MP4 (H.264), HEVC (H.265 `hvc1`), WebM (VP9 + Opus), MKV, Apple ProRes 422 — probes Apple VideoToolbox/AudioToolbox hardware encoders and automatically falls back to software encoding if unavailable.
- **Animation**: Palette-optimized Animated GIF and Animated WebP.
- **Audio**: MP3, M4A (AAC), FLAC, WAV (also extracts audio from video files).
- **Images & static SVG**: PNG, JPEG, WebP, HEIC, AVIF, and static self-contained SVG → raster/PDF via safety-validated `rsvg-convert` (96 dpi units, 16,384 px / 40 MP limits).
- **PDF**: Multi-image → PDF, Merge PDFs, and PDF → PNG/JPEG pages (macOS CoreGraphics).
- **Queue & editing**: Auto-grouping by media type, concurrent execution (default 4), Smart Remux (`Copy`), 4 quality tiers + Custom, target file size bitrate solver, resize/rotate/flip/volume/crop/trim, lossless or re-encoded Stitch, subtitle auto-discovery (`[lang]` / `.lang`) with soft-mux or burn-in, and TOML custom FFmpeg presets.
- **Tools**: MP4 web optimization (`faststart`), Audio + Image → Video, Video → Image frames, lossless Track Export, Multi-Preset concurrent fan-out, and local metadata editing (`lofty`).
- **UI**: English, 简体中文, 繁體中文, 日本語; follows system locale with manual switcher. Sources stay read-only in the UI and existing outputs are never overwritten by default (`-1`, `-2`, ...).

## Build and run

Requires macOS (Apple Silicon verified; Intel not yet tested), Rust 1.88+, Bun,
and locally installed external engines:

```sh
brew install ffmpeg librsvg
make doctor
make check
make build
```

Run the desktop app in development mode or build a local `.app` bundle:

```sh
make dev   # Tauri v2 dev window
make app   # Local release bundle (not notarized; external engines not bundled)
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
- SVG safety policy rejects scripts, animations, `foreignObject`, XML entities /
  `DOCTYPE`, linked/embedded `href`, and external CSS (`@import`, `@font-face`,
  non-`#` `url(...)`). SVG validation is a local preflight policy, not a general
  renderer sandbox.
- Existing output names get `-1`, `-2`, etc. by default. Cancelling an active
  FFmpeg job terminates its process group and removes partial output files.
- Engine binaries (`ffmpeg`, `ffprobe`, `rsvg-convert`) are not bundled.

See [product principles](docs/CORE.md), [changelog](CHANGELOG.md),
[third-party notices](THIRD_PARTY_NOTICES.md), [contributing](CONTRIBUTING.md),
[security](SECURITY.md), [privacy](PRIVACY.md), and [governance](GOVERNANCE.md).

## Engines and licensing

Application source is licensed under **MIT** ([LICENSE](LICENSE)). External tools
(`FFmpeg`, `librsvg`) are separately installed by the user under their own
licenses (Homebrew `ffmpeg` is GPL-enabled). Compiled Rust/Tauri dependencies
include five unmodified transitive `MPL-2.0` crates and zero GPL/AGPL crates;
see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for the complete notice.
