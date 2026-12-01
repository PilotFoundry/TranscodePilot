# TranscodePilot Backlog

Updated: 2026-12-01 (`main`, `v0.2.0-dev`).
Scope: independent PilotFoundry local-first macOS media converter (Rust core + CLI + Tauri v2 desktop app).

## Completed in `v0.2.0-dev` (merged to `main` via PR #4)

### P0 — Core Safety, Cancellation, Packaging & Signing
- [x] **Atomic cross-filesystem output publication (`O_CREAT | O_EXCL`):**
  `crates/core/src/publish.rs` reserves unique non-overwriting filenames (`-1`, `-2`, …),
  writes to sibling `.tp-tmp-<uuid>.<ext>`, verifies non-empty output, and atomically
  renames into place. Verified concurrently (4 same-stem files + Unicode HEVC) on a
  real mounted macOS ExFAT volume as well as APFS.
- [x] **Engine trust boundary & timeouts:** `-protocol_whitelist file,pipe`,
  `-probesize 64M`, `-analyzeduration 100000000`, `-nostdin`, and bounded timeouts
  (60 s probe, 30 s SVG, 3600 s encode) enforced across `media.rs`, `planner.rs`,
  `image_pdf.rs`, `svg.rs`, and `tools.rs`; startup cleanup removes >24 h stale
  `tp_*` / `.tp-tmp-*` temp files.
- [x] **End-to-end cancellation:** `CancellationToken` wired through Video/Audio
  FFmpeg, Image, SVG (`rsvg-convert`), pure-Rust Animated WebP, and PDF pipelines,
  with Unix process-group `SIGKILL` and partial output cleanup.
- [x] **Queue concurrency guard & clean exit:** atomic item/group claiming under
  write lock prevents double-run races; `CloseRequested` prompts when conversions
  are active; `ExitRequested` / `Exit` waits up to 5 s (`cancel_all_and_wait`) for
  child/temp cleanup.
- [x] **Incremental DOM progress patching:** `conversion-progress` updates badges
  and progress bars in place without wiping form inputs or stealing focus; draft
  state persisted for Tools and Custom Preset forms.
- [x] **Tauri v2 MSRV version alignment & release verification:** pinned
  `@tauri-apps/*` (`~2.11.0`, `~2.7.0`, `~2.5.0`) to match Rust 1.88 MSRV crates
  so `make app` passes without `--ignore-version-mismatches`; added ad-hoc
  `codesign --force --deep --sign -`, `make verify`, and `make package` (ZIP + SHA256).

### P1 — Fidelity, UX, Accessibility, macOS Native & Docs
- [x] **EXIF orientation & raster memory guards:** `load_image` reads image header
  dimensions before pixel allocation (80 MP input limit), auto-applies EXIF
  orientation, and enforces 40 MP / 16,384 px output bounds.
- [x] **Reconvert / Retry & multi-file counts:** per-item Reconvert/Retry, per-group
  Reconvert, in-memory Stitch progress sync, and output count badges for multi-page
  PDF-to-Images.
- [x] **`settings.toml` persistence, safe-copy metadata & quoted args:** persists
  concurrency, default output folder, and custom binary overrides; Tool #6 Metadata
  Editor defaults to saving a non-overwriting `*_tagged` copy (with explicit opt-in
  checkbox to overwrite in place); custom FFmpeg preset form parses quoted arguments.
- [x] **Localized history timestamps & output existence check:** formats history
  dates with `Intl.DateTimeFormat` and verifies whether outputs still exist on disk.
- [x] **Visual layout & WCAG 2.1 AA + AX/VoiceOver fixes:** fixed CJK vertical label
  wrap, single-row topbar at 880×580, badge/filename wrapping, localized group titles
  and singular/plural counts, media-kind-specific Options & Edit modals, PilotFoundry
  brand mark in header/empty state, WCAG AA >=4.5:1 tokens, ARIA tablist/tabpanel/
  progressbar/live-region roles, 0 unlabeled AX controls, `:focus-visible`, and
  `prefers-reduced-motion`.
- [x] **macOS native `Info.plist` & menus:** added `LSMinimumSystemVersion=14.0`,
  numeric `CFBundleVersion=2`, 4-locale `CFBundleLocalizations`, 17-extension
  `CFBundleDocumentTypes`, native `File` (`Add Files… ⌘O`, `Clear Completed ⌘K`)
  and `Help` (`TranscodePilot Help`, `GitHub Repository`) menus, and `RunEvent::Opened`
  Finder "Open With" handling.

## Remaining / External Work (P2 / P3)

- [ ] **Developer ID signing & Apple notarization** (requires Apple Developer ID
  credentials outside this environment).
- [ ] **Intel (`x86_64`), macOS 14, and clean-Mac hardware testing** (only Apple
  Silicon macOS has been exercised locally).
- [ ] **Live VoiceOver speech walkthrough & TCC Desktop/Downloads prompt test**
  (AX tree and keyboard semantics are verified; live speech/TCC remain manual).
- [ ] **Optional portable FFmpeg/librsvg bundling** with pinned checksums and
  third-party license compliance packages.
- [ ] **Demand-driven P3 enhancements:** thumbnail previews in queue cards, Finder
  Quick Actions / Shortcuts, drag-out of converted files, and SVG renderer sandbox
  isolation.
