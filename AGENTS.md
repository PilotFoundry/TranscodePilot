# TranscodePilot — Agent & Developer Guide

Read `docs/CORE.md` before changing product scope and `docs/DESIGN.md` before UI
or visual changes. Independent PilotFoundry application; do not edit sibling
SwitchPilot directories as part of routine development.

## Architecture (`v0.2.0-dev` on `main`)

- **Core engine** (`crates/core`, crate `transcodepilot-core`): Rust 2021
  (MSRV `1.88`, Cargo `resolver = "3"`). Handles media probing (`ffprobe`),
  hardware capability probing (live 1-frame Apple VideoToolbox / AudioToolbox
  checks with software fallback), preset catalog (`presets/builtins.toml` +
  `custom_presets.toml`), FFmpeg planning & bounded runner, static SVG safety
  validation (`quick-xml` + `rsvg-convert`), raster/EXIF/PDF pipelines (`image`,
  `image-webp`, `lopdf`, macOS CoreGraphics), atomic output publication
  (`publish.rs`), concurrent queue (`queue.rs`), persistent settings
  (`settings.rs`), local history (`history.rs`), and 6 Media Tools (`tools.rs`,
  including `lofty` metadata).
- **CLI** (`apps/cli`, binary `transcodepilot`): thin `clap` wrapper exposing
  `doctor`, `presets`, `probe`, `convert`, and `tools`.
- **Desktop app** (`apps/desktop`): Tauri v2 Rust backend (`apps/desktop/src-tauri`)
  + Bun/TypeScript/Vite frontend (`apps/desktop/src`).
- **External local engines**: `ffmpeg`, `ffprobe`, `rsvg-convert` (`librsvg`),
  and macOS `sips` / CoreGraphics. External engines are locally installed, never
  bundled in `.app`.

## Non-negotiable Engineering Rules

1. **Preserve sources and existing outputs**:
   - Open inputs read-only; never overwrite existing outputs by default.
   - All file publication must reserve a unique non-overwriting slot via
     `OutputReservation` (`O_CREAT | O_EXCL` + sibling `.tp-tmp-<uuid>.<ext>` +
     `rename()`, verified on both APFS and ExFAT).
   - Metadata editing (`tools.rs`) defaults to writing a non-overwriting
     `*_tagged` copy unless the user explicitly opts into in-place overwrite.
2. **Trust boundaries & resource bounds**:
   - Zero telemetry, zero application network fetches, zero private macOS APIs,
     and zero new system permissions.
   - Inject `FFMPEG_INPUT_HARDENING` (`-protocol_whitelist file,pipe`,
     `-probesize 64M`, `-analyzeduration 100000000`), `-nostdin`, and bounded
     timeouts (`60s` probe, `30s` SVG, `3600s` encode) on all engine calls.
   - Enforce raster memory guards (80 MP input header check before decoding;
     40 MP / 16,384 px output ceiling) and auto-apply EXIF orientation.
   - Wire `CancellationToken` through every conversion pipeline with Unix
     process-group `SIGKILL` and partial/temp cleanup; preserve atomic
     double-run queue claiming, close confirmation while converting, and 5 s
     bounded shutdown cleanup.
3. **UI, accessibility & localization**:
   - Patch conversion progress incrementally in the DOM (`patchItemProgress`);
     never wipe `app.innerHTML` on progress ticks while users edit inputs.
   - Keep all 4 UI locales (`en`, `zh-Hans`, `zh-Hant`, `ja`) in
     `apps/desktop/src/i18n.ts` in exact key parity (`make verify` checks this).
   - Maintain WCAG 2.1 AA contrast (`>= 4.5:1` in light and dark modes), ARIA
     tablist/tabpanel/progressbar/live-region semantics, 0 unlabeled user
     controls, and single-row topbar layout at `880×580` minimum window size.
4. **Dependency & license hygiene**:
   - Keep `@tauri-apps/*` minor versions in `apps/desktop/package.json` pinned
     to match `apps/desktop/src-tauri/Cargo.lock` (Rust 1.88 MSRV) so `make app`
     succeeds without `--ignore-version-mismatches`.
   - Keep all code, presets, docs, and synthetic fixtures strictly clean-room
     under MIT license with zero GPL/AGPL-only crates (see
     `THIRD_PARTY_NOTICES.md`).

## Verification & Hygiene Commands

Run after conversion, packaging, or UI changes:

```sh
make doctor   # Verify local ffmpeg, ffprobe, rsvg-convert, Rust, Bun
make check    # cargo test --workspace + TypeScript/Vite build
make build    # Workspace + frontend + Tauri desktop dev build
make app      # Release TranscodePilot.app + ad-hoc codesign
make verify   # codesign --verify --deep --strict, Info.plist, arm64, otool -L, i18n parity
make package  # .build/release/TranscodePilot-<ver>-arm64.zip + .sha256
```

- Hosted CI (`build-and-verify` on `macos-latest`) is required on `main`; use
  pull requests rather than pushing directly to `main`.
- Do not claim notarization, Intel/macOS 14 validation, clean-Mac install, or
  live VoiceOver/TCC sign-off without corresponding evidence.
- Never commit `target/`, `node_modules/`, `dist/`, `.build/`, `.app` bundles,
  signing identities, or personal media/screenshots (only synthetic fixtures
  under `crates/core/tests/fixtures/` and synthetic screenshots in `docs/images/`).
