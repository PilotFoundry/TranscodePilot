# Open-source readiness review — 2026-12-01 (`v0.2.0-dev`)

This is a candid audit of the repository as an open-source project on `main`
after merging the Rust core + CLI + Tauri v2 overhaul (PR #4), not a claim of
production maturity. It complements `docs/RELEASE.md` (release engineering) and
`docs/TODO.md` (implementation backlog).

## Present

- Public MIT-licensed repository:
  <https://github.com/PilotFoundry/TranscodePilot>.
- Clean-room Rust core (`crates/core`), CLI (`apps/cli`), and Tauri v2 + Bun
  desktop workbench (`apps/desktop`); legacy Swift preview archived at tag
  `v0.1.0`.
- README in English plus 简体中文, 繁體中文, and 日本語 entry points with
  locale-matched synthetic Retina screenshots (`docs/images/`), prerequisites,
  and explicit limitations.
- `AGENTS.md`, `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, `SECURITY.md`,
  `SUPPORT.md`, `FAQ.md`, `ROADMAP.md`, `GOVERNANCE.md`, `PRIVACY.md`,
  `MAINTAINERS.md`, and `THIRD_PARTY_NOTICES.md`.
- GitHub issue forms, PR checklist, CODEOWNERS, Discussions, and monthly
  Dependabot configuration.
- Hosted CI on `macos-latest` (`build-and-verify`) passes `make doctor`,
  `cargo test --workspace` (13 integration & E2E suites), automated crate
  license audit (0 GPL/AGPL-only crates), `bun run build`, `make app`,
  `make verify`, and `make package`. `main` requires `build-and-verify` with
  force pushes and deletions disabled.
- GitHub private vulnerability reporting and vulnerability alerts are enabled.
- Four-language UI and automated localization parity gate (`179` keys × 4
  locales in `apps/desktop/src/i18n.ts`).
- Atomic cross-filesystem `O_CREAT | O_EXCL` output publication verified on both
  APFS and a real mounted macOS ExFAT volume (4 concurrent same-stem conversions
  + Unicode HEVC, zero overwrites, zero leftover `.tp-tmp-*` files).
- Native macOS `File` / `Help` menus (with GitHub Repository and FAQ links),
  `Info.plist` localizations & 17-extension document types, Finder "Open With"
  (`RunEvent::Opened`), WCAG 2.1 AA contrast (`>= 5.03:1`), and 0 unlabeled user
  AX controls.
- Synthetic, committed SVG test fixtures (`crates/core/tests/fixtures/`);
  personal media and personal screenshots are never committed.

## Still missing or externally blocked

### Distribution and trust

- Local and preview artifacts are ad-hoc signed (`codesign --verify --deep --strict`
  passes) and **not notarized**. No Developer ID, DMG, automatic update feed,
  SBOM/provenance, or signed checksum attestation exists yet.
- Intel (`x86_64`) and macOS 14 hardware remain unvalidated; testing has only
  been performed on Apple Silicon (`arm64`) macOS.
- FFmpeg and librsvg are external, unpinned Homebrew dependencies. Their
  redistribution obligations are not cleared for standalone bundling; see
  `THIRD_PARTY_NOTICES.md`.
- Engine memory/CPU OS rlimits remain unimplemented (timeouts, 64 MiB probe /
  100 s analyze caps, `-protocol_whitelist file,pipe`, 80 MP input / 40 MP
  output raster guards, and process-group `SIGKILL` are in place).

### CI and supply chain

- The CI runner image and Homebrew engine versions are unpinned; workflow
  actions use major tags (`actions/checkout@v4` currently emits a Node 20
  deprecation notice) rather than pinned commit SHAs.
- No automated release workflow, tag signing, or artifact provenance attestation.
- No fuzzing or automated coverage threshold gate.

### Quality and accessibility

- Live spoken VoiceOver walkthrough, physical Finder drag/drop on TCC-protected
  Desktop/Downloads folders, and real-camera HEIC/ICC corpus remain manual gates.
- Automated UI state-machine tests for the TypeScript frontend remain light
  compared to the 13 Rust core integration/E2E suites.

## Recommended next steps

1. Upgrade workflow actions (`actions/checkout`) and pin action commit SHAs;
   consider adding an SBOM step.
2. Complete Developer ID signing and Apple notarization before promoting `v0.2.0`
   to a stable release; never move or force-push published tags.
3. Run manual spoken VoiceOver, TCC Desktop/Downloads, and clean-Mac install
   checks.
4. Keep additional formats and UI enhancements demand-driven.
