# Changelog

## 0.2.0-dev — Unreleased (`feat/v2-rust`)

### Architecture

- Rebuilt core conversion engine in Rust (`crates/core`), paired with a CLI
  (`apps/cli`, binary `transcodepilot`) and Tauri v2 + Bun desktop app
  (`apps/desktop`) while retaining the `v0.1.0` Swift preview on `main`.
- Default concurrent queue (`max_concurrency = 4`) with automatic grouping by
  media kind (Video, Audio, Image/SVG, PDF), real-time FFmpeg `-progress pipe:1`
  reporting, and process-group SIGKILL cancellation with partial-output cleanup.

### Conversion & editing

- **Video**: MP4 (H.264), HEVC (H.265 with `hvc1` tag), WebM (VP9 + Opus), MKV
  (Matroska), and Apple ProRes 422 MOV. Live 1-frame Apple VideoToolbox and
  AudioToolbox capability probe with automatic software fallback on error.
- **Animation**: Palette-optimized Animated GIF and Animated WebP (with pure-Rust
  RIFF `VP8X`/`ANIM`/`ANMF` fallback when local FFmpeg lacks `libwebp`).
- **Audio**: MP3, M4A (AAC), FLAC, and WAV (PCM), including audio extraction
  from video files.
- **Images & SVG**: JPEG, PNG, WebP, HEIC (macOS `sips`), and AVIF (`libsvtav1`),
  preserving TranscodePilot's static SVG safety validator (`quick-xml`) and
  isolated `rsvg-convert` rendering (96 dpi physical units, 16,384 px / 40 MP
  limits, automatic white background for JPEG).
- **PDF**: Multi-image → PDF and PDF Merge (`lopdf`), plus multi-page PDF →
  PNG/JPEG rendering via native macOS CoreGraphics (`CGPDFDocument`).
- **Editing & presets**: 4 quality tiers (`Low`/`Medium`/`High`/`Ultra`),
  `Custom`, Smart Remux (`Copy`), target file size bitrate solver, resize,
  rotate/flip, audio volume gain, crop/trim, lossless or normalized Stitch,
  external subtitle auto-discovery (`[lang]` / `.lang`) with soft-mux/burn-in,
  and persistent custom FFmpeg presets in TOML.
- **Tools**: MP4 Web Optimization (`faststart`), Audio + Image → Video, Video →
  Image frames, lossless single-track export, Multi-Preset concurrent fan-out,
  and local metadata editing (`lofty` with FFmpeg fallback).

### App & open-source hygiene

- Preserves TranscodePilot's four UI locales (English, 简体中文, 繁體中文, 日本語),
  non-overwriting `-1`/`-2` output naming, read-only source handling in UI, and
  original geometric PilotFoundry icon (`assets/AppIcon.svg`).
- Updated `THIRD_PARTY_NOTICES.md` with Rust/Tauri crate license disclosures
  and added automated crate license checks in CI.

## 0.1.0 — development preview (2026-11-10)

### Conversion

- Static SVG → PNG/JPEG, including gradients, filters, masks, clipping and
  transparency; viewBox, percentage, physical-unit and explicit-width sizing.
- PNG/JPEG/HEIC → PNG/JPEG with proportional resizing and EXIF orientation.
- MP4/MKV → MP3, first audio track, 128/192/320 kbps.
- Non-overwriting output names, source preservation and verified publication.

### Reliability and security

- Bounded media probes, explicit demuxers, protocol whitelist and corrupt-input
  rejection.
- SVG trust-boundary validation, adversarial fixtures and documented residual
  renderer risk.
- Source size/mtime revalidation before publication, disk-space preflight and
  stale temporary-directory cleanup.
- Typed app errors, localized app-owned messages and recovery actions.

### App and design

- Native toolbar, app menu, File/Window/Help menus, branded Dock icon.
- About panel shows `CFBundleShortVersionString (CFBundleVersion)`, copyright and a
  clickable GitHub repository link; Help also exposes the repository link.
- Queue counts, stable drop ordering, retry/reconvert, clear actions, bounded
  thumbnails and inline result preview.
- Real conversion progress: FFmpeg progress for MP3, stage progress for
  bitmap/SVG, shown in queue rows and the bottom bar.
- Light/dark and four-language review; English, 简体中文, 繁體中文, 日本語.

### Packaging

- Release configuration, clean bundle creation, metadata/localization/signature
  verification, ZIP + SHA256 packaging and GitHub Actions CI workflow.
- Ad-hoc signed preview only; not notarized. External FFmpeg/librsvg are not
  bundled.
- Open-source hygiene: code of conduct, issue/PR templates, Dependabot,
  governance/privacy/FAQ/roadmap, third-party notices and an open-source readiness
  review.

### Known limitations

- No Intel or macOS 14 hardware validation yet; local macOS 27 Apple Silicon is
  the tested system.
- No clean-Mac, notarization or remote-publish validation.
- SVG validation is not a general renderer sandbox.
- HEIC camera/ICC real-file coverage remains a manual acceptance item.
