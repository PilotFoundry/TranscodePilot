use crate::error::{CoreError, Result};
use crate::hw::ToolPaths;
use crate::runner::{run_command_bounded, FFMPEG_INPUT_HARDENING, TIMEOUT_PROBE};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaKind {
    Video,
    Audio,
    Image,
    Pdf,
    Unknown,
}

impl MediaKind {
    pub fn from_extension(path: &Path) -> Self {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        match ext.as_str() {
            "mp4" | "m4v" | "mov" | "mkv" | "webm" | "avi" | "wmv" | "flv" | "ts" | "mts"
            | "m2ts" | "mpg" | "mpeg" | "ogv" | "3gp" | "3g2" | "vob" => Self::Video,
            "mp3" | "m4a" | "aac" | "flac" | "wav" | "aiff" | "aif" | "ogg" | "opus" | "wma"
            | "caf" | "m4b" | "m4r" | "ac3" | "mp2" | "alac" => Self::Audio,
            "svg" | "jpg" | "jpeg" | "png" | "webp" | "heic" | "heif" | "avif" | "gif" | "bmp"
            | "tif" | "tiff" | "jxl" | "jp2" => Self::Image,
            "pdf" => Self::Pdf,
            _ => Self::Unknown,
        }
    }

    pub fn default_group_title(self) -> &'static str {
        match self {
            Self::Video => "Videos",
            Self::Audio => "Audio",
            Self::Image => "Images",
            Self::Pdf => "PDF Documents",
            Self::Unknown => "Other Files",
        }
    }

    pub fn default_preset_id(self) -> &'static str {
        match self {
            Self::Video => "mp4-h264",
            Self::Audio => "audio-mp3",
            Self::Image => "img-png",
            Self::Pdf => "pdf-to-png",
            Self::Unknown => "mp4-h264",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackInfo {
    pub index: usize,
    pub stream_type: String,
    pub codec: String,
    pub language: Option<String>,
    pub title: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<f64>,
    pub pix_fmt: Option<String>,
    pub sample_rate: Option<u32>,
    pub channels: Option<u32>,
    pub bitrate_bps: Option<u64>,
    pub is_bitmap_subtitle: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExternalSubtitle {
    pub path: PathBuf,
    pub language: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaInfo {
    pub path: PathBuf,
    pub file_name: String,
    pub size_bytes: u64,
    pub kind: MediaKind,
    pub format_name: Option<String>,
    pub duration_secs: Option<f64>,
    pub bitrate_bps: Option<u64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<f64>,
    pub page_count: Option<usize>,
    pub video_tracks: Vec<TrackInfo>,
    pub audio_tracks: Vec<TrackInfo>,
    pub subtitle_tracks: Vec<TrackInfo>,
    pub external_subtitles: Vec<ExternalSubtitle>,
}

pub fn is_bitmap_subtitle_codec(codec: &str) -> bool {
    matches!(
        codec.to_ascii_lowercase().as_str(),
        "hdmv_pgs_subtitle" | "dvd_subtitle" | "dvb_subtitle" | "xsub" | "pgssub"
    )
}

#[derive(Debug, Deserialize)]
struct FfprobeOutput {
    #[serde(default)]
    streams: Vec<FfprobeStream>,
    format: Option<FfprobeFormat>,
}

#[derive(Debug, Deserialize)]
struct FfprobeFormat {
    format_name: Option<String>,
    duration: Option<String>,
    bit_rate: Option<String>,
}

#[derive(Debug, Deserialize)]
struct FfprobeStream {
    index: usize,
    codec_type: Option<String>,
    codec_name: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    pix_fmt: Option<String>,
    r_frame_rate: Option<String>,
    avg_frame_rate: Option<String>,
    sample_rate: Option<String>,
    channels: Option<u32>,
    bit_rate: Option<String>,
    disposition: Option<FfprobeDisposition>,
    tags: Option<serde_json::Map<String, serde_json::Value>>,
}

#[derive(Debug, Deserialize)]
struct FfprobeDisposition {
    attached_pic: Option<i32>,
}

fn parse_fraction(s: &str) -> Option<f64> {
    let (num, den) = s.split_once('/')?;
    let n: f64 = num.parse().ok()?;
    let d: f64 = den.parse().ok()?;
    if d > 0.0 && n > 0.0 {
        Some(n / d)
    } else {
        None
    }
}

pub fn probe_media(tools: &ToolPaths, path: &Path) -> Result<MediaInfo> {
    if !path.is_file() {
        return Err(CoreError::ProbeFailed {
            path: path.display().to_string(),
            detail: "file does not exist".into(),
        });
    }
    let meta = std::fs::metadata(path)?;
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("unknown")
        .to_string();
    let ext_kind = MediaKind::from_extension(path);

    if ext_kind == MediaKind::Pdf {
        let pages = lopdf::Document::load(path)
            .map(|d| d.get_pages().len())
            .ok();
        return Ok(MediaInfo {
            path: path.to_path_buf(),
            file_name,
            size_bytes: meta.len(),
            kind: MediaKind::Pdf,
            format_name: Some("pdf".into()),
            duration_secs: None,
            bitrate_bps: None,
            width: None,
            height: None,
            fps: None,
            page_count: pages,
            video_tracks: Vec::new(),
            audio_tracks: Vec::new(),
            subtitle_tracks: Vec::new(),
            external_subtitles: Vec::new(),
        });
    }

    if ext_kind == MediaKind::Image {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase());

        if ext.as_deref() == Some("svg") {
            let data = crate::svg::read_svg_bounded(path)?;
            let svg_size = crate::svg::validate_svg(&data)?;
            return Ok(MediaInfo {
                path: path.to_path_buf(),
                file_name,
                size_bytes: meta.len(),
                kind: MediaKind::Image,
                format_name: Some("svg".into()),
                duration_secs: None,
                bitrate_bps: None,
                width: Some(svg_size.width.round().max(1.0) as u32),
                height: Some(svg_size.height.round().max(1.0) as u32),
                fps: None,
                page_count: None,
                video_tracks: Vec::new(),
                audio_tracks: Vec::new(),
                subtitle_tracks: Vec::new(),
                external_subtitles: Vec::new(),
            });
        }

        let dims = image::image_dimensions(path).ok();
        let (width, height) = dims
            .map(|(w, h)| (Some(w), Some(h)))
            .unwrap_or((None, None));
        // If `image` can't read (e.g. HEIC/AVIF), try ffprobe for dimensions.
        let (width, height) = if width.is_none() {
            probe_image_dims_ffprobe(tools, path).unwrap_or((None, None))
        } else {
            (width, height)
        };
        return Ok(MediaInfo {
            path: path.to_path_buf(),
            file_name,
            size_bytes: meta.len(),
            kind: MediaKind::Image,
            format_name: ext,
            duration_secs: None,
            bitrate_bps: None,
            width,
            height,
            fps: None,
            page_count: None,
            video_tracks: Vec::new(),
            audio_tracks: Vec::new(),
            subtitle_tracks: Vec::new(),
            external_subtitles: Vec::new(),
        });
    }

    // Video / Audio / Unknown -> hardened, bounded ffprobe
    let mut probe_args: Vec<String> = vec!["-v".into(), "error".into()];
    probe_args.extend(FFMPEG_INPUT_HARDENING.iter().map(|s| (*s).to_string()));
    probe_args.extend([
        "-print_format".into(),
        "json".into(),
        "-show_format".into(),
        "-show_streams".into(),
        path.to_string_lossy().to_string(),
    ]);
    let output = run_command_bounded(&tools.ffprobe, &probe_args, TIMEOUT_PROBE, None)?;

    if !output.status.success() {
        return Err(CoreError::ProbeFailed {
            path: path.display().to_string(),
            detail: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }

    let parsed: FfprobeOutput =
        serde_json::from_slice(&output.stdout).map_err(|e| CoreError::ProbeFailed {
            path: path.display().to_string(),
            detail: format!("invalid ffprobe JSON: {e}"),
        })?;

    let mut video_tracks = Vec::new();
    let mut audio_tracks = Vec::new();
    let mut subtitle_tracks = Vec::new();

    for st in parsed.streams {
        let stype = st.codec_type.unwrap_or_default();
        let codec = st.codec_name.unwrap_or_default();
        let attached_pic = st
            .disposition
            .as_ref()
            .and_then(|d| d.attached_pic)
            .unwrap_or(0)
            != 0;
        let language = st
            .tags
            .as_ref()
            .and_then(|t| t.get("language"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let title = st
            .tags
            .as_ref()
            .and_then(|t| t.get("title"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let fps = st
            .avg_frame_rate
            .as_deref()
            .and_then(parse_fraction)
            .or_else(|| st.r_frame_rate.as_deref().and_then(parse_fraction));
        let info = TrackInfo {
            index: st.index,
            stream_type: stype.clone(),
            codec: codec.clone(),
            language,
            title,
            width: st.width,
            height: st.height,
            fps,
            pix_fmt: st.pix_fmt,
            sample_rate: st.sample_rate.as_deref().and_then(|s| s.parse().ok()),
            channels: st.channels,
            bitrate_bps: st.bit_rate.as_deref().and_then(|s| s.parse().ok()),
            is_bitmap_subtitle: stype == "subtitle" && is_bitmap_subtitle_codec(&codec),
        };
        match stype.as_str() {
            "video" if !attached_pic => video_tracks.push(info),
            "audio" => audio_tracks.push(info),
            "subtitle" => subtitle_tracks.push(info),
            _ => {}
        }
    }

    let kind = if !video_tracks.is_empty() {
        MediaKind::Video
    } else if !audio_tracks.is_empty() {
        MediaKind::Audio
    } else {
        ext_kind
    };

    let format_name = parsed.format.as_ref().and_then(|f| f.format_name.clone());
    let duration_secs = parsed
        .format
        .as_ref()
        .and_then(|f| f.duration.as_deref())
        .and_then(|d| d.parse::<f64>().ok())
        .filter(|d| d.is_finite() && *d > 0.0);
    let bitrate_bps = parsed
        .format
        .as_ref()
        .and_then(|f| f.bit_rate.as_deref())
        .and_then(|b| b.parse::<u64>().ok());

    let primary_video = video_tracks.first();
    let external_subtitles = if kind == MediaKind::Video {
        discover_external_subtitles(path)
    } else {
        Vec::new()
    };

    Ok(MediaInfo {
        path: path.to_path_buf(),
        file_name,
        size_bytes: meta.len(),
        kind,
        format_name,
        duration_secs,
        bitrate_bps,
        width: primary_video.and_then(|v| v.width),
        height: primary_video.and_then(|v| v.height),
        fps: primary_video.and_then(|v| v.fps),
        page_count: None,
        video_tracks,
        audio_tracks,
        subtitle_tracks,
        external_subtitles,
    })
}

fn probe_image_dims_ffprobe(tools: &ToolPaths, path: &Path) -> Option<(Option<u32>, Option<u32>)> {
    let mut args: Vec<String> = vec!["-v".into(), "error".into()];
    args.extend(FFMPEG_INPUT_HARDENING.iter().map(|s| (*s).to_string()));
    args.extend([
        "-print_format".into(),
        "json".into(),
        "-show_streams".into(),
        "-select_streams".into(),
        "v:0".into(),
        path.to_string_lossy().to_string(),
    ]);
    let out = run_command_bounded(&tools.ffprobe, &args, TIMEOUT_PROBE, None).ok()?;
    let parsed: FfprobeOutput = serde_json::from_slice(&out.stdout).ok()?;
    let st = parsed.streams.first()?;
    Some((st.width, st.height))
}

/// Discovers external subtitle files next to `video_path`:
/// - `Video.srt` (language = None)
/// - `Video [eng].srt` / `Video [zh].ass` (bracket language convention)
/// - `Video.en.vtt` / `Video.zh.srt` (dot language convention)
pub fn discover_external_subtitles(video_path: &Path) -> Vec<ExternalSubtitle> {
    let Some(dir) = video_path.parent() else {
        return Vec::new();
    };
    let Some(stem) = video_path.file_stem().and_then(|s| s.to_str()) else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };

    const SUB_EXTS: &[&str] = &["srt", "ass", "ssa", "vtt"];
    let mut found = Vec::new();

    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if !SUB_EXTS.contains(&ext.as_str()) {
            continue;
        }
        let Some(cand_stem) = p.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if cand_stem == stem {
            found.push(ExternalSubtitle {
                path: p,
                language: None,
            });
            continue;
        }
        if let Some(rest) = cand_stem.strip_prefix(stem) {
            if let Some(lang) = parse_subtitle_lang_suffix(rest) {
                found.push(ExternalSubtitle {
                    path: p,
                    language: Some(lang),
                });
            }
        }
    }

    found.sort_by(|a, b| a.path.cmp(&b.path));
    found
}

pub fn parse_subtitle_lang_suffix(suffix: &str) -> Option<String> {
    let trimmed = suffix.trim();
    // Pattern: ` [eng]` or `[zh]`
    if let Some(inner) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let code = inner.trim();
        if (2..=3).contains(&code.len()) && code.chars().all(|c| c.is_ascii_alphabetic()) {
            return Some(code.to_ascii_lowercase());
        }
    }
    // Pattern: `.eng` or `.en`
    if let Some(code) = trimmed.strip_prefix('.') {
        if (2..=3).contains(&code.len()) && code.chars().all(|c| c.is_ascii_alphabetic()) {
            return Some(code.to_ascii_lowercase());
        }
    }
    None
}
