# Release Engineering

## Current artifact (`v0.2.0-dev` on `feat/v2-rust`)

`TranscodePilot 0.2.0-dev` (build `2`) is an Apple Silicon (`arm64`) local
development preview built with Rust + Tauri v2 + Bun, ad-hoc signed and **not
notarized**. It declares `LSMinimumSystemVersion = 14.0`, though local testing
has only been performed on Apple Silicon macOS; no Intel or macOS 14 support
claim is made until hardware validation is complete.

Local release commands:

```sh
make check
make app
make verify
make package
```

`make app` compiles the frontend and Release Rust binary, bundles
`TranscodePilot.app`, and applies an ad-hoc signature (`--force --deep --sign -`).
`make verify` validates `codesign --verify --deep --strict`, `Info.plist`
metadata (`CFBundleLocalizations`, `CFBundleDocumentTypes`, `LSMinimumSystemVersion`),
`arm64` architecture, zero non-system dylib linkage (`otool -L`), and 4-locale
`i18n.ts` key parity. `make package` creates
`.build/release/TranscodePilot-<version>-<arch>.zip` and `.sha256`.

## Versioning and tags

- `CFBundleShortVersionString` tracks the semantic version (`tauri.conf.json` /
  `Cargo.toml`); `CFBundleVersion` (`apps/desktop/src-tauri/Info.plist`) is a
  monotonically increasing integer build number.
- `main` remains on the `v0.1.0` Swift preview until `feat/v2-rust` is reviewed
  and merged for `v0.2.0`.
- Never move or force-push a published tag; always publish SHA-256 checksums
  alongside release ZIP archives.

## Manual install check

1. Unzip the artifact and confirm `TranscodePilot.app` launches.
2. Verify `brew install ffmpeg librsvg` (or custom paths in Settings) are detected.
3. Run sample Video/Audio/Image/SVG/PDF conversions and verify source files and
   existing outputs remain untouched.
4. Confirm native File (`Add Files… ⌘O`) and Help menus work as expected.

## External blockers (not completed locally)

| Item | Why blocked | Required action |
| --- | --- | --- |
| Developer ID signing & notarization | No Developer ID credentials or notary access in this environment | Sign with hardened runtime, notarize, and staple |
| Intel + macOS 14 validation | No Intel or macOS 14 hardware locally | Build and test on target hardware |
| Clean-Mac install test | No clean Mac without Homebrew locally | Verify Gatekeeper & missing-engine UX on clean Mac |
| Portable FFmpeg/librsvg bundling | Redistribution & license compliance decisions deferred | Select audited builds, bundle deps, and ship notices |
| Live VoiceOver & TCC prompts | Requires manual human VoiceOver speech & TCC confirmation | Complete manual VoiceOver/TCC pass before stable tag |

## Acceptance record — 2026-11-30 (`v0.2.0-dev`, `feat/v2-rust`)

- `cargo test --workspace`: PASS (13 test suites, zero warnings).
- `make app` / `make verify` / `make package`: PASS (`codesign --verify --deep --strict`,
  `arm64`, 0 non-system dylibs, 4-locale parity, verified ZIP + SHA-256).
- Real mounted ExFAT volume: PASS (4 concurrent same-stem SVG→PNG + Unicode HEVC,
  0 overwrites, 0 `.tp-tmp-*` leftovers, unchanged source SHA-256).
- Live macOS WKWebView & `agent-desktop` AX inspection: PASS (1140×760 & 880×580
  screenshots, 0 unlabeled AX controls, WCAG 2.1 AA contrast, native File/Help menus).
- Historical `v0.1.0` release record remains preserved in git history on `main` (`v0.1.0` tag).
