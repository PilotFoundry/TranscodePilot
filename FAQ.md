# FAQ

## Is processing local?

Yes. The app makes no network requests, collects no telemetry, and has no
accounts or background service. FFmpeg (`-protocol_whitelist file,pipe`),
`ffprobe`, `rsvg-convert`, and macOS `sips` / CoreGraphics run strictly as local
processes.

## Will it modify or delete my source file?

No. Queue conversions open sources read-only and never overwrite existing files
— duplicate names automatically receive non-overwriting suffixes (`-1`, `-2`, …)
reserved atomically via `O_CREAT | O_EXCL`. In Tools, the Metadata Editor also
defaults to saving a non-overwriting `*_tagged` copy unless you explicitly check
"Overwrite original file in place".

## Why does it need FFmpeg and librsvg?

They are the conversion engines for video/audio and static SVG rendering
respectively. Keeping them as local external dependencies avoids bundling large
third-party binaries and keeps the app lightweight (~16 MiB). Install them with
`brew install ffmpeg librsvg` (or point to custom binary paths in Settings).

## Why is the preview ad-hoc signed and not notarized?

No Developer ID credentials are available in the current build environment. The
release is ad-hoc signed (`codesign --verify --deep --strict` passes locally)
and explicitly labelled as an unsigned local preview; macOS Gatekeeper may
require manual approval on first launch.

## Does it support Intel Macs or macOS 14?

The bundle deployment target (`LSMinimumSystemVersion`) is macOS 14.0, but the
current `v0.2.0-dev` preview has only been exercised on Apple Silicon (`arm64`).
Intel Macs and macOS 14 hardware remain unvalidated.

## Does it work on external ExFAT drives?

Yes. Starting in `v0.2.0-dev` (`feat/v2-rust`), output publication uses atomic
`O_CREAT | O_EXCL` slot reservation plus a same-directory temporary file and
`rename()` instead of hard links. Concurrent same-stem conversions and Unicode
filenames have been verified on a real mounted macOS ExFAT volume.

## Which audio track and subtitles are used for videos?

By default TranscodePilot preserves primary streams and auto-discovers matching
external subtitles (e.g. `clip [eng].srt` or `clip.en.srt`) for soft muxing.
You can select a specific audio track, switch to subtitle burn-in or disable
subtitles, or set crop/trim per file via each item's edit modal.

## Why does an SVG fail to open?

Scripts, animations, external URLs/resources, HTML/`foreignObject`, XML
entities/`DOCTYPE`, linked images, and unsafe CSS are rejected by design; sizing
also requires positive dimensions or a `viewBox`. The validator is a local
safety policy, not a general SVG renderer sandbox.

## Where are the security and contribution policies?

See [SECURITY.md](SECURITY.md), [CONTRIBUTING.md](CONTRIBUTING.md), and
[CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).
