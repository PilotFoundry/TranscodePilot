# Contributing

TranscodePilot is a local macOS media converter by PilotFoundry built with a
Rust core (`crates/core`), CLI (`apps/cli`), and Tauri v2 + Bun desktop app
(`apps/desktop`). By participating, you agree to follow
[CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md). Use the issue forms and PR checklist;
no CLA is required and contributions are accepted under the MIT license. See
[GOVERNANCE.md](GOVERNANCE.md) for decision making and release authority.

## Build

Requires macOS (Apple Silicon verified; macOS 14.0 deployment target),
Rust 1.88+, Bun, and local FFmpeg/librsvg for conversion:

```sh
brew install ffmpeg librsvg
make doctor
make check
make build
```

Run `make dev` for the Tauri v2 dev window, or `make app` to build and ad-hoc
sign the local Release `TranscodePilot.app`.

## Before a change

- Read `AGENTS.md` and `docs/CORE.md` before changing product scope.
- Read `docs/DESIGN.md` before changing UI/visual behavior.
- Do not add network requests, telemetry, private APIs, or new system permissions.
- Preserve sources and existing outputs via `OutputReservation` (`O_CREAT | O_EXCL`);
  never silently overwrite files.
- Keep `en`, `zh-Hans`, `zh-Hant`, and `ja` keys in `apps/desktop/src/i18n.ts`
  in exact parity, and keep `@tauri-apps/*` versions in `apps/desktop/package.json`
  aligned with `apps/desktop/src-tauri/Cargo.lock` (Rust 1.88 MSRV).
- Keep all code and crates compatible with MIT distribution (0 GPL/AGPL-only crates).

## Verify

```sh
make check    # cargo test --workspace + bun run build (tsc + vite)
make app      # Release .app bundle + ad-hoc codesign
make verify   # codesign --verify --deep --strict, Info.plist, arm64, otool -L, 4-locale i18n parity
make package  # .build/release/TranscodePilot-<version>-arm64.zip + .sha256
```

## Tests and fixtures

- Integration and E2E suites live in `crates/core/tests/integration_tests.rs`.
- Synthetic SVG fixtures live under `crates/core/tests/fixtures/`.
- Real user files and personal screenshots must stay local and uncommitted.
- Add a regression test alongside any bug fix or behavior change.
- Do not claim visual or accessibility sign-off from a passing build alone;
  record live screenshot/AX/keyboard verification in `docs/TESTING.md`.

## Release

Follow `docs/RELEASE.md`. Do not claim signed/notarized or clean-Mac statuses
without credentials and evidence. Version bumps update `Cargo.toml`,
`apps/desktop/package.json`, `apps/desktop/src-tauri/Cargo.toml`,
`apps/desktop/src-tauri/tauri.conf.json`, `apps/desktop/src-tauri/Info.plist`
(`CFBundleVersion`), `CHANGELOG.md`, and `docs/RELEASE.md`; tags follow `vX.Y.Z`.
