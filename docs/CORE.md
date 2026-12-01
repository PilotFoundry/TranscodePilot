# Product principles

TranscodePilot is PilotFoundry's focused local macOS media converter.

1. Shorten frequent conversion workflows; keep presets clear and inspectable.
2. Keep files local. No telemetry, remote config, accounts, or silent remote SVG resources.
3. Show actual formats, dimensions, progress, and output state honestly.
4. Preserve source files and existing output by default. Keep failures retryable.
5. Prefer a quiet, responsive desktop window and clean CLI over permanent background services.
6. Reuse mature engines (FFmpeg, librsvg, CoreGraphics, pure-Rust `image`/`lopdf`/`lofty`). Keep core, CLI, and UI layers cleanly separated.
7. State dependencies, unsupported inputs, and unexecuted acceptance checks honestly.

## Scope (v0.2-dev)

- **Core engine (`crates/core`) + CLI (`apps/cli`) + Tauri v2 desktop (`apps/desktop`)**:
  - Video: MP4 (H.264), HEVC (H.265), WebM (VP9), MKV, Apple ProRes 422, with Apple VideoToolbox/AudioToolbox live probe and automatic software fallback.
  - Animation: Animated GIF (palette-optimized) and Animated WebP.
  - Audio: MP3, M4A (AAC), FLAC, WAV (including audio extraction from video).
  - Images & static SVG: JPEG, PNG, WebP, HEIC, AVIF; static self-contained SVG validation and `rsvg-convert` rendering (96 dpi units, 16,384 px / 40 MP limits).
  - PDF: Images → PDF, Merge PDFs, PDF → PNG/JPEG pages (macOS CoreGraphics).
  - Queue & editing: auto-grouping by media kind, concurrent queue (default 4), Smart Remux (Copy), 4 quality tiers + Custom, target file size bitrate solver, resize/rotate/flip/volume/crop/trim, lossless/re-encode stitch, subtitle auto-discovery & soft-mux/burn-in, TOML custom FFmpeg presets.
  - Tools: MP4 faststart, Audio + Image → Video, Video → Image frames, lossless Track Export, Multi-Preset concurrent fan-out, and local metadata editing (`lofty`).
- Cloud conversion, watch folders, background daemons, and automatic updates remain outside this version.
