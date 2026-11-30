# Privacy

TranscodePilot is local-first:

- No network requests, telemetry, analytics, accounts, cloud processing, or
  background services.
- Sources are opened read-only and are never uploaded anywhere.
- Queue state is session-only. Local preferences (`settings.toml`) and custom
  FFmpeg presets (`custom_presets.toml`) are stored in the user's local
  Application Support / config directory (`~/Library/Application Support/transcodepilot/`),
  and conversion history is appended locally to `history.jsonl` (clearable at any
  time from the History tab). The selected UI locale is stored in local WebView
  `localStorage`.
- Conversion engines (`ffmpeg`, `ffprobe`, `rsvg-convert`, `sips`) run as local
  child processes with `-protocol_whitelist file,pipe` (local files and pipes
  only) and may emit local paths in diagnostic stderr.
- Screenshots committed to the repository are generated from synthetic fixtures;
  personal screenshots and media are not committed.

If a future version adds network functionality, this document and the product
principles must change together, with explicit opt-in.
