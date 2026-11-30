# TranscodePilot

Read `docs/CORE.md` before changing scope and `docs/DESIGN.md` before UI/visual
changes. Independent PilotFoundry application; do not edit sibling SwitchPilot
directories as part of routine development.

- Rust workspace (`crates/core`, `apps/cli`), Tauri v2 desktop shell (`apps/desktop`), external `ffmpeg`/`ffprobe`/`librsvg` engines.
- Preserve sources and existing output by default; never overwrite outputs silently.
- No telemetry, network resource fetching, private APIs, or new system permissions.
- Keep four UI locales (`en`, `zh-Hans`, `zh-Hant`, `ja`) in `apps/desktop/src/i18n.ts` in sync.
- Keep all code, presets, docs, and tests strictly clean-room under MIT license (see `THIRD_PARTY_NOTICES.md`).
- Run `make doctor`, `make check`, and `make build` after conversion or UI changes.
- No standalone distribution claims: development engines (`ffmpeg`, `librsvg`) are locally installed.
- Do not commit `target/`, `node_modules/`, `dist/`, `.build/`, app bundles, signing identities, or personal fixtures.
