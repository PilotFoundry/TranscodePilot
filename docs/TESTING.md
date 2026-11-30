# Verification (`v0.2.0-dev`)

## Automated verification (`make check`, `make verify`, `make package`)

1. **`cargo test --workspace`** (`crates/core/tests/integration_tests.rs`, 13 test suites):
   - Built-in preset catalog (20 presets), TOML custom preset persistence, and
     shell-quoted custom FFmpeg argument parsing.
   - Static SVG security policy (adversarial fixtures: scripts, `foreignObject`,
     animations, `discard`, foreign namespace, external `xlink:href`, `DOCTYPE`,
     `@import`, external `url(...)`, while allowing safe `@media`) and 96 dpi
     sizing fixtures, plus real `rsvg-convert` rendering.
   - Real FFmpeg video/audio/animation E2E: H.264 / HEVC (`hvc1`) / WebM VP9 /
     MKV / ProRes / GIF / pure-Rust Animated WebP / MP3 / M4A / FLAC / WAV,
     smart remux detection, external `[lang]` subtitle discovery & soft muxing,
     target-size bitrate solver, and lossless + heterogeneous Stitch.
   - Images & PDF E2E: JPEG/PNG/WebP/AVIF encoding, EXIF Orientation 6 auto-rotation
     (80×40 → 40×80), 80 MP input header memory guard before pixel allocation,
     Images→PDF, PDF Merge (`lopdf`), and native CoreGraphics PDF→PNG/JPEG.
   - Media Utility Tools E2E: MP4 faststart, Audio+Image→Video, Video→Frames,
     lossless Track Export, Multi-Preset concurrent fan-out, and `lofty` metadata
     editing verifying default safe-copy (`*_tagged`, source bytes unchanged) and
     explicit in-place mode.
   - P0 reliability tests: 4-way concurrent duplicate filename collision (`-1`/`-2`/
     `-3` with zero `.tp-tmp-*` leftovers), double `run_queue` race prevention,
     `-protocol_whitelist file,pipe` blocking `http://` probes, bounded command
     timeout termination, SVG/PDF cancellation, and stale `tp_*` temp cleanup.
   - `AppSettings` TOML persistence round-trip and per-item reconvert non-overwriting
     output verification.
2. **Frontend check (`bun run build`)**: TypeScript strict check (`tsc --noEmit`)
   and Vite production bundle.
3. **Release bundle & integrity (`make app`, `make verify`, `make package`)**:
   - Builds Release `TranscodePilot.app` with pinned `@tauri-apps/*` 2.11 packages
     (zero version-mismatch flags) and ad-hoc signs with
     `codesign --force --deep --sign - --identifier io.github.PilotFoundry.TranscodePilot`.
   - `make verify` checks `codesign --verify --deep --strict`, `Info.plist`
     metadata (`CFBundleIdentifier`, `CFBundleVersion`, `LSMinimumSystemVersion`,
     4 `CFBundleLocalizations`, `CFBundleDocumentTypes`), `lipo` `arm64`, zero
     Homebrew/non-system `otool -L` dylibs, and exact 4-locale `i18n.ts` key parity.
   - `make package` generates `.build/release/TranscodePilot-<version>-arm64.zip`
     plus `.sha256` and verifies the checksum.

## Real-world & GUI acceptance (`2026-11-30`)

- **Real mounted ExFAT volume (`hdiutil` ExFAT image):**
  - 4 concurrent same-stem SVG → PNG conversions into a single ExFAT output folder
    produced `same.png`, `same-1.png`, `same-2.png`, `same-3.png` with zero
    overwrites and zero `.tp-tmp-*` leftovers.
  - Unicode filename (`测试クリップ.mp4`) → HEVC (`测试クリップ-1.mp4`) succeeded
    with source SHA-256 hashes verified unchanged before and after.
- **Live macOS WKWebView + AX/VoiceOver inspection (`agent-desktop` 1.2.0):**
  - Verified live Retina screenshots at default (`1140×760`) and minimum (`880×580`)
    window sizes across Empty, Populated Queue, Tools, and History views.
  - Verified single-row topbar at `880×580`, zero vertical CJK wrapping, WCAG 2.1
    AA contrast (`>= 4.5:1`), zero unlabeled AX controls, `role="tab"` +
    `aria-selected` semantics, and native `File` (`Add Files… ⌘O`) / `Help`
    (`TranscodePilot Help`, `GitHub Repository`) menus.

## Not exercised here (manual / external)

- Live VoiceOver spoken announcement pass and TCC Desktop/Downloads prompts.
- Developer ID signing, Apple notarization, Gatekeeper on a clean Mac.
- Intel (`x86_64`) and macOS 14 hardware validation.
- Portable bundled FFmpeg/librsvg distribution builds.
