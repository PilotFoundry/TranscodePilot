# Support

## Requirements

- macOS 14.0+ deployment target (currently exercised on Apple Silicon `arm64`).
- Rust 1.88+ and Bun (for building from source).
- Local `ffmpeg`, `ffprobe`, and `rsvg-convert` (`brew install ffmpeg librsvg`)
  for video/audio and SVG conversion.

## Troubleshooting

1. Run `make doctor` (or `transcodepilot doctor`) and confirm `ffmpeg`,
   `ffprobe`, and `rsvg-convert` are detected along with VideoToolbox /
   AudioToolbox capabilities.
2. If FFmpeg or librsvg is installed in a non-standard directory, open **Settings
   (`⚙`)** in the desktop topbar to configure custom binary paths (saved to
   `~/Library/Application Support/transcodepilot/settings.toml`) and relaunch.
3. **External ExFAT / FAT / network drives**: TranscodePilot uses atomic
   `O_CREAT | O_EXCL` slot reservation plus a sibling `.tp-tmp-*` file and
   `rename()`, which works on both APFS and ExFAT without needing hard links. If
   a destination fails with disk-full or permission errors, pick another output
   folder in Group Options or Settings.
4. **Corrupt or unsupported SVG**: Scripts, animations, `foreignObject`, XML
   entities / `DOCTYPE`, linked external `href`, external CSS (`@import`,
   `@font-face`, non-`#` `url(...)`), and missing dimensions/viewBox are rejected
   intentionally by the static SVG safety policy.
5. **Failed or cancelled items**: Use per-item **Retry** / **Reconvert** or
   **Reconvert Group** to run again without overwriting prior outputs (`-1`, `-2`, …).

## Known limitations

No Intel (`x86_64`) or macOS 14 hardware validation, clean-Mac install test,
Developer ID notarization, or hosted support is available yet. See
`docs/RELEASE.md` for external blockers and `CHANGELOG.md` for current preview
scope.
