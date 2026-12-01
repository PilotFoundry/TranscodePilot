# Design direction and UI/UX quality (`v0.2.0-dev`)

Updated: 2026-12-01 (`main`). Read with `AGENTS.md`, `docs/CORE.md`, and
`docs/TODO.md`.

## Product character

TranscodePilot is a **calm, precise local conversion workbench**, not a dashboard
or marketing surface.

- Character: quiet, legible, macOS-aware, understated, lightly branded with the
  PilotFoundry geometric exchange-arrow mark (`assets/AppIcon.svg`).
- Priorities, in order: honest output/state, clear primary action, source &
  output preservation, native macOS menus and shortcuts, speed to repeat a
  conversion.
- Avoid: decorative motion, fake progress percentages, marketing copy in the
  working window, and full-DOM re-renders that steal input focus during active
  conversions.

## Visual system (`apps/desktop/src/styles.css`)

- **Window sizing**: default `1140×760`, minimum `880×580` (`tauri.conf.json`).
  The topbar must remain a **single row** down to `880×580` across all 4 locales
  (`@media (max-width: 1020px)` tightens padding and relies on the persistent
  trust footer for hardware-acceleration status).
- **WCAG 2.1 AA contrast tokens (`>= 4.5:1` across Light and Dark)**:
  - Light: `--surface: #ffffff`, `--surface-2: #eef2f0`, `--text: #14201c`
    (16.76:1), `--muted: #465a52` (7.38:1), `--accent: #0d6e58` (6.20:1 with
    white label), `--green: #146c37` on `#e6f4ec` (5.73:1), `--amber: #964800`
    on `#fdf2e6` (5.90:1), `--red: #b91c1c` on `#fceaea` (5.58:1).
  - Dark: `--surface: #161d21`, `--surface-2: #1d262b`, `--text: #eef4f6`
    (15.35:1), `--muted: #9db0bb` (6.86:1), `--accent: #0e7c63` (5.14:1 with
    white label), `--accent-fg: #34d3a7` (6.80:1), `--green: #4ade80` (7.27:1),
    `--amber: #fbbf24` (7.53:1), `--red: #f87171` (5.03:1).
- **Typography & layout**:
  - System UI font (`-apple-system`, `SF Pro Text`, `PingFang SC`,
    `Hiragino Sans`) for controls and prose; monospace for dimensions, sizes,
    codec metadata, and paths.
  - `.field.inline { white-space: nowrap; }` with `.field.inline select { width: auto; }`
    prevents CJK vertical character wrapping.
  - `.badge { white-space: nowrap; flex-shrink: 0; }` and
    `.item-name { overflow-wrap: anywhere; }` keep long filenames tidy.
  - Tool card primary actions left-align (`align-self: flex-start`) rather than
    stretching full card width.
- **Motion & focus**:
  - `:focus-visible` renders a 2 px accent ring on all focusable controls.
  - `@media (prefers-reduced-motion: reduce)` collapses transitions to `0.01ms`.

## Information architecture

- **Topbar**: PilotFoundry SVG brand mark + title + HW capability badge; 4-tab
  segmented navigation (`Queue`, `Tools`, `Presets`, `History`) with
  `role="tablist"` / `role="tab"` / `aria-selected` and `ArrowLeft`/`ArrowRight`
  keyboard navigation; locale selector, Settings (`⚙`), `+ Add Files`,
  `▶ Convert`, `■ Stop`.
- **Queue tab**:
  - Empty state displays the PilotFoundry brand mark, supported media kinds,
    and drop/choose guidance without CLI install copy.
  - Files auto-group into localized sections (`Videos`, `Audio`, `Images`,
    `PDF Documents`) with singular/plural file counts (`1 file` / `N files`).
  - Group Options drawer and per-item Edit modal render **only controls valid
    for that group's media kind** (for example, Images show Crop/Resize/Rotate/
    Flip/SVG Scale/White Background and hide Audio Volume/PDF DPI; PDFs hide
    Crop/Trim/Subtitles).
  - Active conversions patch individual cards' badges and `role="progressbar"`
    bars in place (`patchItemProgress`), never blurring focused inputs.
- **Tools tab**: 6 self-contained cards (MP4 `faststart`, Audio+Image→Video,
  Video→Frames, lossless Track Export, Multi-Preset fan-out, and `lofty`
  Metadata Editor defaulting to a safe `*_tagged` copy with explicit opt-in
  in-place checkbox).
- **Presets & History tabs**: Custom FFmpeg preset editor (TOML persistence,
  shell-quoted argument parsing) and local conversion history with
  `Intl.DateTimeFormat` timestamps and live output-existence checks.
- **Trust footer**: persistent local-processing/read-only boundary on the left;
  hardware acceleration status, concurrency, and `librsvg` version on the right.
- **macOS native shell**: `File` (`Add Files… ⌘O`, `Clear Completed ⌘K`),
  `Edit`, `Window`, and `Help` (`TranscodePilot Help`, `GitHub Repository`)
  menus; Finder "Open With" (`RunEvent::Opened`); close confirmation dialog when
  conversions are active.

## Live visual & AX acceptance (`2026-12-01`)

- Captured live Retina WKWebView screenshots across Light and Dark modes,
  `1140×760` and `880×580` sizes, and English / 简体中文 / 日本語 locales
  (synthetic fixtures in `docs/images/`).
- Live `agent-desktop` AX tree audit verified: 4 tabs report `checked`/`selected`
  states, main region exposes `role="tabpanel"`, progress bars expose
  `role="progressbar"` with item names, toasts use `role="status" aria-live="polite"`,
  and **0 unlabeled user controls** exist across Empty, Tools, Settings, Queue,
  and Options states.
- Remaining manual gate: live spoken VoiceOver announcement walkthrough and
  TCC-protected Desktop/Downloads drag/drop acceptance.
