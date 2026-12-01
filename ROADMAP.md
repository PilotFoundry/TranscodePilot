# Roadmap

The authoritative actionable backlog is [docs/TODO.md](docs/TODO.md). This roadmap
is a short public-facing summary; it is not a promise of dates.

## v0.1.0 — Swift preview (archived at tag `v0.1.0`)

- Static SVG / bitmap → PNG/JPEG and MP4/MKV → MP3.
- Local-only processing, source preservation, non-overwriting output, four-language
  native AppKit shell.

## v0.2.0-dev — Rust core + Tauri v2 desktop & CLI (`main`)

- Multi-format Rust conversion engine (`crates/core`), CLI (`transcodepilot`),
  and Tauri v2 desktop app (`apps/desktop`).
- Video (MP4 H.264 / HEVC / WebM / MKV / ProRes with Apple VideoToolbox &
  AudioToolbox HW acceleration + automatic SW fallback), Animated GIF & WebP,
  Audio (MP3 / M4A / FLAC / WAV), Images & static SVG (JPEG / PNG / WebP / HEIC /
  AVIF with EXIF orientation & 80 MP / 40 MP limits), and PDF (Images→PDF, Merge,
  PDF→Images).
- Atomic `O_CREAT | O_EXCL` output publication verified on both APFS and real
  mounted ExFAT volumes; FFmpeg/ffprobe protocol whitelist and timeouts; full
  cancellation; per-item/group reconvert; `settings.toml` persistence; safe-copy
  metadata editor; 6 Media Utility Tools; WCAG 2.1 AA contrast & AX/VoiceOver
  semantics; macOS native File/Help menus & `Info.plist` file associations.

## Next

1. Developer ID code signing, hardened runtime, and Apple notarization when
   signing credentials are available.
2. Clean-Mac installation test plus Intel (`x86_64`) and macOS 14 hardware
   validation.
3. Live VoiceOver screen-reader walkthrough and TCC Desktop/Downloads folder
   acceptance.
4. Optional portable FFmpeg/librsvg bundling with pinned checksums and license
   compliance packages.

## Later, demand-driven

Finder Quick Actions / Shortcuts, thumbnail previews in queue cards, additional
named presets, and safe embedded SVG image handling — driven by real recurring
usage rather than speculation.
