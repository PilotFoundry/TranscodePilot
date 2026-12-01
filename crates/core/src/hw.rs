use crate::error::{CoreError, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolPaths {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
    pub rsvg_convert: Option<PathBuf>,
    pub sips: Option<PathBuf>,
    pub pdftoppm: Option<PathBuf>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HwCapabilities {
    pub ffmpeg_version: String,
    pub rsvg_version: Option<String>,
    pub h264_videotoolbox: bool,
    pub hevc_videotoolbox: bool,
    pub prores_videotoolbox: bool,
    pub aac_audiotoolbox: bool,
    pub libwebp_anim: bool,
    pub libsvtav1: bool,
    pub libx264: bool,
    pub libx265: bool,
    pub libvpx_vp9: bool,
    pub libopus: bool,
    pub libmp3lame: bool,
}

const FALLBACK_DIRS: &[&str] = &["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"];

fn find_binary(name: &str, override_path: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = override_path {
        if p.is_file() {
            return Some(p.to_path_buf());
        }
    }
    if let Ok(found) = which::which(name) {
        return Some(found);
    }
    for dir in FALLBACK_DIRS {
        let candidate = Path::new(dir).join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

impl ToolPaths {
    pub fn discover(
        ffmpeg_override: Option<&Path>,
        ffprobe_override: Option<&Path>,
    ) -> Result<Self> {
        Self::discover_with_overrides(ffmpeg_override, ffprobe_override, None)
    }

    pub fn discover_with_overrides(
        ffmpeg_override: Option<&Path>,
        ffprobe_override: Option<&Path>,
        rsvg_override: Option<&Path>,
    ) -> Result<Self> {
        let ffmpeg = find_binary("ffmpeg", ffmpeg_override).ok_or_else(|| {
            CoreError::ToolNotFound(
                "ffmpeg (install via `brew install ffmpeg` or set path in Settings)".into(),
            )
        })?;
        // Prefer ffprobe next to ffmpeg when available
        let sibling_ffprobe = ffmpeg.parent().map(|d| d.join("ffprobe"));
        let ffprobe = ffprobe_override
            .and_then(|p| p.is_file().then(|| p.to_path_buf()))
            .or_else(|| sibling_ffprobe.filter(|p| p.is_file()))
            .or_else(|| find_binary("ffprobe", None))
            .ok_or_else(|| {
                CoreError::ToolNotFound(
                    "ffprobe (install via `brew install ffmpeg` or set path in Settings)".into(),
                )
            })?;

        Ok(Self {
            ffmpeg,
            ffprobe,
            rsvg_convert: find_binary("rsvg-convert", rsvg_override),
            sips: find_binary("sips", None),
            pdftoppm: find_binary("pdftoppm", None),
        })
    }
}

/// Probe which encoders are built in AND actually able to open a session on this host.
pub fn probe_capabilities(tools: &ToolPaths) -> HwCapabilities {
    let mut caps = HwCapabilities::default();

    if let Ok(out) = Command::new(&tools.ffmpeg).arg("-version").output() {
        let s = String::from_utf8_lossy(&out.stdout);
        if let Some(first) = s.lines().next() {
            caps.ffmpeg_version = first.trim().to_string();
        }
    }

    if let Some(rsvg) = &tools.rsvg_convert {
        if let Ok(out) = Command::new(rsvg).arg("--version").output() {
            let s = String::from_utf8_lossy(&out.stdout);
            if let Some(first) = s.lines().next() {
                caps.rsvg_version = Some(first.trim().to_string());
            }
        }
    }

    let encoders_text = Command::new(&tools.ffmpeg)
        .args(["-hide_banner", "-encoders"])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default();

    let has_enc = |name: &str| {
        encoders_text
            .lines()
            .any(|line| line.split_whitespace().nth(1) == Some(name))
    };

    caps.libx264 = has_enc("libx264");
    caps.libx265 = has_enc("libx265");
    caps.libvpx_vp9 = has_enc("libvpx-vp9");
    caps.libsvtav1 = has_enc("libsvtav1");
    caps.libopus = has_enc("libopus");
    caps.libmp3lame = has_enc("libmp3lame");
    caps.libwebp_anim = has_enc("libwebp_anim") || has_enc("libwebp");

    // Live 1-frame session test for Apple hardware encoders so unavailable sessions fall back cleanly.
    if has_enc("h264_videotoolbox") {
        caps.h264_videotoolbox = test_video_encoder(&tools.ffmpeg, "h264_videotoolbox");
    }
    if has_enc("hevc_videotoolbox") {
        caps.hevc_videotoolbox = test_video_encoder(&tools.ffmpeg, "hevc_videotoolbox");
    }
    if has_enc("prores_videotoolbox") {
        caps.prores_videotoolbox = test_video_encoder(&tools.ffmpeg, "prores_videotoolbox");
    }
    if has_enc("aac_at") {
        caps.aac_audiotoolbox = test_audio_encoder(&tools.ffmpeg, "aac_at");
    }

    caps
}

fn test_video_encoder(ffmpeg: &Path, encoder: &str) -> bool {
    Command::new(ffmpeg)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=64x64:r=24:d=0.1",
            "-frames:v",
            "1",
            "-c:v",
            encoder,
            "-f",
            "null",
            "-",
        ])
        .output()
        .is_ok_and(|o| o.status.success())
}

fn test_audio_encoder(ffmpeg: &Path, encoder: &str) -> bool {
    Command::new(ffmpeg)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "anullsrc=r=48000:cl=stereo",
            "-t",
            "0.1",
            "-c:a",
            encoder,
            "-f",
            "null",
            "-",
        ])
        .output()
        .is_ok_and(|o| o.status.success())
}
