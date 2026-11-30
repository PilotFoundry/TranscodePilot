# Third-party notices

TranscodePilot application source is licensed under the MIT license in
[LICENSE](LICENSE). This file summarizes external tools, compiled dependencies,
and project assets.

## External tools (not bundled)

- **FFmpeg / ffprobe** — installed separately by the user (`brew install ffmpeg`).
  The Homebrew build used during development is GPL-enabled. FFmpeg is a
  trademark of Fabrice Bellard and the FFmpeg project. Distribution of FFmpeg
  binaries or builds must satisfy the applicable GPL/LGPL terms and provide
  corresponding source/notices.
- **librsvg / rsvg-convert** — installed separately (`brew install librsvg`);
  licensed LGPL-2.1-or-later (project terms may vary by build). Distribution
  must satisfy its notice/source requirements.
- **System frameworks and tools** — CoreGraphics, CoreFoundation, WebKit,
  VideoToolbox / AudioToolbox (accessed via user-installed FFmpeg), and `sips`
  are provided by macOS and are not redistributed.
- **System fonts** — text rendering uses installed fonts; no fonts are bundled.

## Compiled Rust and frontend dependencies

- **Rust workspace & Tauri v2 crates** — resolved via Cargo (`Cargo.lock` and
  `apps/desktop/src-tauri/Cargo.lock`). Direct dependencies (`tauri`, `tokio`,
  `serde`, `toml`, `image`, `image-webp`, `lopdf`, `lofty`, `quick-xml`, `clap`,
  `dirs`, `which`, `chrono`, `uuid`, `thiserror`, `libc`) are licensed under
  permissive licenses (`MIT`, `Apache-2.0`, `BSD-3-Clause`, `ISC`, `Zlib`).
- **MPL-2.0 transitive crates (unmodified)** — the dependency graph includes
  five unmodified transitive `MPL-2.0` crates (`option-ext`, `cssparser`,
  `cssparser-macros`, `dtoa-short`, `selectors`). Under MPL-2.0 §3.3, combining
  unmodified MPL-2.0 files into a larger MIT-licensed executable is permitted
  provided source availability for those crates is preserved (all are published
  on crates.io under their respective MPL-2.0 repositories). Any future
  modification to those crates would require publishing those modified files
  under MPL-2.0.
- **Multi-licensed crates** — `r-efi` is licensed `MIT OR Apache-2.0 OR
  LGPL-2.1-or-later` and is used under `MIT OR Apache-2.0`.
- **GPL / AGPL crates** — none (`0` GPL/AGPL Rust crates in the dependency tree).
- **Desktop frontend packages** — `@tauri-apps/api`, `@tauri-apps/plugin-dialog`,
  `@tauri-apps/plugin-opener`, `vite`, and `typescript` are licensed under
  `MIT` / `Apache-2.0`.

## Project assets

- The geometric application icon (`assets/AppIcon.svg` and generated icons under
  `apps/desktop/src-tauri/icons/`) and documentation screenshots are original
  PilotFoundry project assets covered by the project MIT license.
- Synthetic SVG test fixtures under `crates/core/tests/fixtures/` are original
  PilotFoundry project assets.
- No personal user media or third-party proprietary assets are committed.

## Verifying before distribution

Before publishing a standalone binary, re-audit crate and engine licenses
(`cargo metadata`), confirm whether external engines remain user-installed or
are bundled with full source/notice compliance, and record exact build inputs.
`docs/RELEASE.md` tracks distribution requirements.
