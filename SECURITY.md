# Security

TranscodePilot is a local desktop and CLI app. It makes no network requests,
collects no telemetry, has no accounts, and runs no background service.

## Data handling

- Sources are opened read-only and are never deleted or overwritten unless the
  user explicitly opts in (for example, the Metadata Editor defaults to writing
  a non-overwriting `*_tagged` copy and requires an explicit checkbox to edit a
  file in place).
- Output publication reserves a unique non-overwriting destination slot via
  atomic `O_CREAT | O_EXCL` (`create_new(true)`), writes to a sibling temporary
  file `.tp-tmp-<uuid>.<ext>`, verifies non-empty output, and atomically renames
  into place. This works across APFS, HFS+, ExFAT, FAT32, and SMB/NFS without
  requiring hard links.
- Settings (`settings.toml`), custom presets (`custom_presets.toml`), and local
  history (`history.jsonl`) stay inside the local user data directory; queue
  state is session-only.
- Engine stderr may include local file paths and is surfaced as diagnostic detail.

## Trust boundaries

- FFmpeg and librsvg are external local dependencies, not bundled inside the
  `.app`.
- SVG validation (`crates/core/src/svg.rs`, powered by `quick-xml`) is a coarse
  local safety policy: scripts, animations, `foreignObject`, XML entities /
  `DOCTYPE`, linked/external `href`, external CSS (`@import`, `@font-face`,
  `xml-stylesheet`, non-`#` `url(...)`), and missing dimensions are rejected, and
  rendering executes in an isolated temporary directory with a 30 s timeout and
  40 MP / 16,384 px bounds. Lexical validation is not a general SVG renderer
  sandbox.
- Raster image decoding enforces an 80 MP input header guard before pixel
  allocation and a 40 MP / 16,384 px output guard.
- FFmpeg and `ffprobe` invocations inject `-protocol_whitelist file,pipe`,
  `-probesize 64M`, `-analyzeduration 100000000`, `-nostdin`, and bounded
  execution timeouts (60 s probe, 30 s SVG, 3600 s encode) with process-group
  (`SIGKILL`) cleanup on cancel or timeout.
- Do not report a vulnerability as fixed from a build check alone; include an
  adversarial fixture and observed behavior.

## Reporting

GitHub private vulnerability reporting is enabled for
[PilotFoundry/TranscodePilot](https://github.com/PilotFoundry/TranscodePilot/security/policy).
Use that channel and keep details private until reviewed; otherwise report
privately to the maintainer.
Include the app version, macOS version, a minimal reproducer, and whether a
network or filesystem boundary was crossed. Do not attach personal media or
credentials.
