use crate::error::{CoreError, Result};
use crate::hw::{HwCapabilities, ToolPaths};
use crate::job::{GroupOptions, ItemOverrides, OutputDestination};
use crate::media::{probe_media, MediaInfo};
use crate::planner::build_ffmpeg_plan;
use crate::preset::{PresetRegistry, QualityTier};
use crate::publish::OutputReservation;
use crate::runner::{
    run_command_bounded, run_ffmpeg_plan, FFMPEG_INPUT_HARDENING, TIMEOUT_ENCODE, TIMEOUT_PROBE,
};
use lofty::config::WriteOptions;
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::probe::Probe;
use lofty::tag::{Accessor, Tag, TagExt};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MediaMetadata {
    pub path: PathBuf,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub year: Option<u32>,
    pub genre: Option<String>,
    pub track: Option<u32>,
    pub comment: Option<String>,
    pub duration_secs: Option<f64>,
    pub bitrate_kbps: Option<u32>,
    pub sample_rate: Option<u32>,
    pub backend: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MetadataUpdate {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub year: Option<u32>,
    pub genre: Option<String>,
    pub track: Option<u32>,
    pub comment: Option<String>,
}

/// 1. MP4 Web Optimization (move `moov` atom to front via `-movflags +faststart`).
pub fn mp4_faststart(tools: &ToolPaths, input: &Path, output: &Path) -> Result<PathBuf> {
    if input == output {
        return Err(CoreError::InvalidConfig(
            "output path must differ from input path".into(),
        ));
    }
    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut args = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-y".into(),
    ];
    args.extend(FFMPEG_INPUT_HARDENING.iter().map(|s| (*s).to_string()));
    args.extend([
        "-i".into(),
        input.to_string_lossy().to_string(),
        "-map".into(),
        "0".into(),
        "-c".into(),
        "copy".into(),
        "-movflags".into(),
        "+faststart".into(),
        output.to_string_lossy().to_string(),
    ]);
    let out = run_command_bounded(&tools.ffmpeg, &args, TIMEOUT_ENCODE, None)?;
    if out.status.success() {
        Ok(output.to_path_buf())
    } else {
        let _ = std::fs::remove_file(output);
        Err(CoreError::EncodeFailed {
            code: out.status.code(),
            detail: String::from_utf8_lossy(&out.stderr).trim().to_string(),
        })
    }
}

/// 2. Combine a still image + audio file into an MP4 video.
pub fn audio_image_to_video(
    tools: &ToolPaths,
    hw: &HwCapabilities,
    image_path: &Path,
    audio_path: &Path,
    output: &Path,
    quality: QualityTier,
    prefer_hw: bool,
) -> Result<PathBuf> {
    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let run_once = |use_hw: bool| -> Result<std::process::Output> {
        let venc = if use_hw && hw.h264_videotoolbox {
            "h264_videotoolbox"
        } else {
            "libx264"
        };
        let aenc = if use_hw && hw.aac_audiotoolbox {
            "aac_at"
        } else {
            "aac"
        };
        let mut args = vec![
            "-hide_banner".into(),
            "-loglevel".into(),
            "error".into(),
            "-y".into(),
            "-loop".into(),
            "1".into(),
            "-framerate".into(),
            "2".into(),
        ];
        args.extend(FFMPEG_INPUT_HARDENING.iter().map(|s| (*s).to_string()));
        args.extend(["-i".into(), image_path.to_string_lossy().to_string()]);
        args.extend(FFMPEG_INPUT_HARDENING.iter().map(|s| (*s).to_string()));
        args.extend(["-i".into(), audio_path.to_string_lossy().to_string()]);
        args.extend([
            "-vf".into(),
            "scale=trunc(iw/2)*2:trunc(ih/2)*2".into(),
            "-c:v".into(),
            venc.into(),
            "-pix_fmt".into(),
            "yuv420p".into(),
        ]);
        if venc == "h264_videotoolbox" {
            let qv = match quality {
                QualityTier::Low => "45",
                QualityTier::Medium => "65",
                QualityTier::High => "78",
                QualityTier::Ultra => "88",
                _ => "65",
            };
            args.extend(["-q:v".into(), qv.into()]);
        } else {
            args.extend([
                "-tune".into(),
                "stillimage".into(),
                "-crf".into(),
                "22".into(),
            ]);
        }
        args.extend([
            "-c:a".into(),
            aenc.into(),
            "-b:a".into(),
            "192k".into(),
            "-shortest".into(),
            "-movflags".into(),
            "+faststart".into(),
            output.to_string_lossy().to_string(),
        ]);
        run_command_bounded(&tools.ffmpeg, &args, TIMEOUT_ENCODE, None)
    };

    let first = run_once(prefer_hw)?;
    if first.status.success() {
        return Ok(output.to_path_buf());
    }
    if prefer_hw && (hw.h264_videotoolbox || hw.aac_audiotoolbox) {
        let _ = std::fs::remove_file(output);
        let second = run_once(false)?;
        if second.status.success() {
            return Ok(output.to_path_buf());
        }
        return Err(CoreError::EncodeFailed {
            code: second.status.code(),
            detail: String::from_utf8_lossy(&second.stderr).trim().to_string(),
        });
    }
    Err(CoreError::EncodeFailed {
        code: first.status.code(),
        detail: String::from_utf8_lossy(&first.stderr).trim().to_string(),
    })
}

/// 3. Extract video frames as PNG or JPEG images at `fps` frames per second.
pub fn video_to_images(
    tools: &ToolPaths,
    input: &Path,
    output_dir: &Path,
    fps: f32,
    format: &str,
) -> Result<Vec<PathBuf>> {
    if !fps.is_finite() || fps <= 0.0 {
        return Err(CoreError::InvalidConfig("fps must be positive".into()));
    }
    std::fs::create_dir_all(output_dir)?;
    let ext = if format.eq_ignore_ascii_case("jpg") || format.eq_ignore_ascii_case("jpeg") {
        "jpg"
    } else {
        "png"
    };
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("frame");
    let pattern = output_dir.join(format!("{stem}_%05d.{ext}"));

    let mut args = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-y".into(),
    ];
    args.extend(FFMPEG_INPUT_HARDENING.iter().map(|s| (*s).to_string()));
    args.extend([
        "-i".into(),
        input.to_string_lossy().to_string(),
        "-vf".into(),
        format!("fps={fps}"),
    ]);
    if ext == "jpg" {
        args.extend(["-q:v".into(), "2".into()]);
    }
    args.push(pattern.to_string_lossy().to_string());

    let out = run_command_bounded(&tools.ffmpeg, &args, TIMEOUT_ENCODE, None)?;
    if !out.status.success() {
        return Err(CoreError::EncodeFailed {
            code: out.status.code(),
            detail: String::from_utf8_lossy(&out.stderr).trim().to_string(),
        });
    }

    let prefix = format!("{stem}_");
    let mut files: Vec<PathBuf> = std::fs::read_dir(output_dir)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension().is_some_and(|e| e == ext)
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with(&prefix))
        })
        .collect();
    files.sort();
    Ok(files)
}

/// 4. Export a single stream (video, audio, or subtitle) losslessly from a container.
pub fn export_track(
    tools: &ToolPaths,
    input: &Path,
    stream_index: usize,
    output: &Path,
) -> Result<PathBuf> {
    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut args = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-y".into(),
    ];
    args.extend(FFMPEG_INPUT_HARDENING.iter().map(|s| (*s).to_string()));
    args.extend([
        "-i".into(),
        input.to_string_lossy().to_string(),
        "-map".into(),
        format!("0:{stream_index}"),
        "-c".into(),
        "copy".into(),
        output.to_string_lossy().to_string(),
    ]);
    let out = run_command_bounded(&tools.ffmpeg, &args, TIMEOUT_ENCODE, None)?;
    if out.status.success() {
        Ok(output.to_path_buf())
    } else {
        let _ = std::fs::remove_file(output);
        Err(CoreError::EncodeFailed {
            code: out.status.code(),
            detail: String::from_utf8_lossy(&out.stderr).trim().to_string(),
        })
    }
}

/// Suggest a suitable file extension when exporting a stream by codec name.
pub fn suggested_extension_for_track(stream_type: &str, codec: &str) -> &'static str {
    match (stream_type, codec.to_ascii_lowercase().as_str()) {
        ("video", "h264" | "hevc" | "h265" | "av1") => "mp4",
        ("video", "vp8" | "vp9") => "webm",
        ("video", "prores") => "mov",
        ("video", _) => "mkv",
        ("audio", "aac") => "m4a",
        ("audio", "mp3") => "mp3",
        ("audio", "flac") => "flac",
        ("audio", "opus" | "vorbis") => "ogg",
        ("audio", c) if c.starts_with("pcm_") => "wav",
        ("audio", _) => "mka",
        ("subtitle", "subrip" | "srt" | "mov_text") => "srt",
        ("subtitle", "ass" | "ssa") => "ass",
        ("subtitle", "webvtt") => "vtt",
        ("subtitle", _) => "mks",
        _ => "bin",
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultiPresetResult {
    pub preset_id: String,
    pub output_path: Option<PathBuf>,
    pub success: bool,
    pub error: Option<String>,
}

/// 5. Convert one input file into multiple target presets concurrently using atomic non-overwriting slots.
pub async fn multi_preset_convert(
    tools: &ToolPaths,
    hw: &HwCapabilities,
    registry: &PresetRegistry,
    input_path: &Path,
    preset_ids: &[String],
    opts: &GroupOptions,
    max_concurrency: usize,
    cancel: CancellationToken,
) -> Result<Vec<MultiPresetResult>> {
    if preset_ids.is_empty() {
        return Err(CoreError::InvalidConfig(
            "multi_preset_convert requires at least one preset_id".into(),
        ));
    }
    let media: MediaInfo = probe_media(tools, input_path)?;
    let sem = std::sync::Arc::new(Semaphore::new(max_concurrency.max(1)));
    let mut handles = Vec::new();

    for pid in preset_ids {
        let preset = registry.get(pid)?.clone();
        let tools_c = tools.clone();
        let hw_c = hw.clone();
        let media_c = media.clone();
        let opts_c = opts.clone();
        let sem_c = sem.clone();
        let cancel_c = cancel.clone();
        let pid_c = pid.clone();

        handles.push(tokio::spawn(async move {
            let _permit = match sem_c.acquire_owned().await {
                Ok(p) => p,
                Err(_) => {
                    return MultiPresetResult {
                        preset_id: pid_c,
                        output_path: None,
                        success: false,
                        error: Some("semaphore closed".into()),
                    };
                }
            };
            let run_res = execute_single_preset_task(
                &tools_c,
                &hw_c,
                &media_c,
                &preset,
                &opts_c,
                cancel_c,
            )
            .await;
            match run_res {
                Ok(out_p) => MultiPresetResult {
                    preset_id: pid_c,
                    output_path: Some(out_p),
                    success: true,
                    error: None,
                },
                Err(e) => MultiPresetResult {
                    preset_id: pid_c,
                    output_path: None,
                    success: false,
                    error: Some(e.to_string()),
                },
            }
        }));
    }

    let mut out = Vec::with_capacity(handles.len());
    for h in handles {
        match h.await {
            Ok(r) => out.push(r),
            Err(e) => out.push(MultiPresetResult {
                preset_id: "unknown".into(),
                output_path: None,
                success: false,
                error: Some(format!("task join error: {e}")),
            }),
        }
    }
    Ok(out)
}

async fn execute_single_preset_task(
    tools: &ToolPaths,
    hw: &HwCapabilities,
    media: &MediaInfo,
    preset: &crate::preset::Preset,
    opts: &GroupOptions,
    cancel: CancellationToken,
) -> Result<PathBuf> {
    use crate::image_pdf::{convert_image, images_to_pdf, video_to_animated_webp_pure_rust};
    use crate::preset::PresetKind;

    let reservation = OutputReservation::reserve(
        &media.path,
        &preset.extension,
        &opts.destination,
        opts.overwrite,
        Some(&preset.id),
    )?;
    let temp_out = reservation.temp_path().to_path_buf();

    match preset.kind {
        PresetKind::Image => {
            let t = tools.clone();
            let i = media.path.clone();
            let o = temp_out;
            let fmt = preset.container.clone();
            let op = opts.clone();
            let tok = cancel.clone();
            tokio::task::spawn_blocking(move || {
                convert_image(&t, &i, &o, &fmt, &op, &ItemOverrides::default(), &tok)
            })
            .await
            .map_err(|e| CoreError::Image(e.to_string()))??;
        }
        PresetKind::PdfFromImages => {
            let t = tools.clone();
            let i = vec![media.path.clone()];
            let o = temp_out;
            let op = opts.clone();
            let tok = cancel.clone();
            tokio::task::spawn_blocking(move || images_to_pdf(&t, &i, &o, &op, &tok))
                .await
                .map_err(|e| CoreError::Pdf(e.to_string()))??;
        }
        PresetKind::Animation
            if preset.video_codec.as_deref() == Some("webp_anim") && !hw.libwebp_anim =>
        {
            let t = tools.clone();
            let i = media.path.clone();
            let o = temp_out;
            let op = opts.clone();
            let tok = cancel.clone();
            tokio::task::spawn_blocking(move || {
                video_to_animated_webp_pure_rust(&t, &i, &o, &op, &ItemOverrides::default(), &tok)
            })
            .await
            .map_err(|e| CoreError::Image(e.to_string()))??;
        }
        _ => {
            let plan = build_ffmpeg_plan(media, &temp_out, preset, opts, &ItemOverrides::default(), hw)?;
            run_ffmpeg_plan(tools, &plan, &temp_out, cancel, |_| {}).await?;
        }
    }

    reservation.commit()
}

/// 6a. Read audio/video metadata using pure-Rust `lofty` (with hardened ffprobe fallback).
pub fn read_metadata(tools: &ToolPaths, path: &Path) -> Result<MediaMetadata> {
    if let Ok(probe) = Probe::open(path) {
        if let Ok(tagged) = probe.read() {
            let props = tagged.properties();
            let tag = tagged.primary_tag().or_else(|| tagged.first_tag());
            return Ok(MediaMetadata {
                path: path.to_path_buf(),
                title: tag.and_then(|t| t.title().map(|s| s.into_owned())),
                artist: tag.and_then(|t| t.artist().map(|s| s.into_owned())),
                album: tag.and_then(|t| t.album().map(|s| s.into_owned())),
                year: tag.and_then(|t| t.year()),
                genre: tag.and_then(|t| t.genre().map(|s| s.into_owned())),
                track: tag.and_then(|t| t.track()),
                comment: tag.and_then(|t| t.comment().map(|s| s.into_owned())),
                duration_secs: Some(props.duration().as_secs_f64()),
                bitrate_kbps: props.audio_bitrate(),
                sample_rate: props.sample_rate(),
                backend: "lofty".into(),
            });
        }
    }

    let mut args: Vec<String> = vec!["-v".into(), "error".into()];
    args.extend(FFMPEG_INPUT_HARDENING.iter().map(|s| (*s).to_string()));
    args.extend([
        "-print_format".into(),
        "json".into(),
        "-show_format".into(),
        path.to_string_lossy().to_string(),
    ]);
    let out = run_command_bounded(&tools.ffprobe, &args, TIMEOUT_PROBE, None)?;
    if !out.status.success() {
        return Err(CoreError::Metadata(format!(
            "unable to read metadata for {}",
            path.display()
        )));
    }
    let val: serde_json::Value =
        serde_json::from_slice(&out.stdout).map_err(|e| CoreError::Metadata(e.to_string()))?;
    let tags = val.pointer("/format/tags");
    let get_tag = |k: &str| {
        tags.and_then(|t| t.get(k).or_else(|| t.get(&k.to_uppercase())))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
    };
    Ok(MediaMetadata {
        path: path.to_path_buf(),
        title: get_tag("title"),
        artist: get_tag("artist"),
        album: get_tag("album"),
        year: get_tag("date")
            .or_else(|| get_tag("year"))
            .and_then(|s| s.chars().take(4).collect::<String>().parse().ok()),
        genre: get_tag("genre"),
        track: get_tag("track")
            .and_then(|s| s.split('/').next().and_then(|n| n.parse().ok())),
        comment: get_tag("comment"),
        duration_secs: val
            .pointer("/format/duration")
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse().ok()),
        bitrate_kbps: val
            .pointer("/format/bit_rate")
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<u64>().ok())
            .map(|b| (b / 1000) as u32),
        sample_rate: None,
        backend: "ffprobe".into(),
    })
}

/// 6b. Write metadata tags safely to a non-overwriting copy (`*_tagged.<ext>`) by default.
pub fn write_metadata(
    tools: &ToolPaths,
    path: &Path,
    update: &MetadataUpdate,
) -> Result<MediaMetadata> {
    write_metadata_with_mode(tools, path, update, false)
}

/// 6c. Write metadata tags either to a new non-overwriting copy (`in_place = false`, default)
/// or directly onto `path` (`in_place = true`, explicit opt-in).
pub fn write_metadata_with_mode(
    tools: &ToolPaths,
    path: &Path,
    update: &MetadataUpdate,
    in_place: bool,
) -> Result<MediaMetadata> {
    if !in_place {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("mp3");
        let reservation = OutputReservation::reserve(
            path,
            ext,
            &OutputDestination::SameAsSource,
            false,
            Some("tagged"),
        )?;
        let temp_target = reservation.temp_path().to_path_buf();
        std::fs::copy(path, &temp_target)?;
        write_metadata_in_place(tools, &temp_target, update)?;
        let final_path = reservation.commit()?;
        return read_metadata(tools, &final_path);
    }
    write_metadata_in_place(tools, path, update)
}

fn write_metadata_in_place(
    tools: &ToolPaths,
    path: &Path,
    update: &MetadataUpdate,
) -> Result<MediaMetadata> {
    if let Ok(probe) = Probe::open(path) {
        if let Ok(mut tagged) = probe.read() {
            let tag_type = tagged.primary_tag_type();
            if tagged.primary_tag().is_none() {
                tagged.insert_tag(Tag::new(tag_type));
            }
            if let Some(tag) = tagged.primary_tag_mut() {
                if let Some(v) = &update.title {
                    if v.is_empty() {
                        tag.remove_title();
                    } else {
                        tag.set_title(v.clone());
                    }
                }
                if let Some(v) = &update.artist {
                    if v.is_empty() {
                        tag.remove_artist();
                    } else {
                        tag.set_artist(v.clone());
                    }
                }
                if let Some(v) = &update.album {
                    if v.is_empty() {
                        tag.remove_album();
                    } else {
                        tag.set_album(v.clone());
                    }
                }
                if let Some(y) = update.year {
                    tag.set_year(y);
                }
                if let Some(v) = &update.genre {
                    if v.is_empty() {
                        tag.remove_genre();
                    } else {
                        tag.set_genre(v.clone());
                    }
                }
                if let Some(tr) = update.track {
                    tag.set_track(tr);
                }
                if let Some(v) = &update.comment {
                    if v.is_empty() {
                        tag.remove_comment();
                    } else {
                        tag.set_comment(v.clone());
                    }
                }
                tag.save_to_path(path, WriteOptions::default())
                    .map_err(|e| CoreError::Metadata(format!("lofty save failed: {e}")))?;
                return read_metadata(tools, path);
            }
        }
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("mkv");
    let tmp = path.with_extension(format!("meta_tmp_{}.{ext}", uuid::Uuid::new_v4()));
    let mut args = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-y".into(),
    ];
    args.extend(FFMPEG_INPUT_HARDENING.iter().map(|s| (*s).to_string()));
    args.extend([
        "-i".into(),
        path.to_string_lossy().to_string(),
        "-map".into(),
        "0".into(),
        "-c".into(),
        "copy".into(),
    ]);
    if let Some(v) = &update.title {
        args.extend(["-metadata".into(), format!("title={v}")]);
    }
    if let Some(v) = &update.artist {
        args.extend(["-metadata".into(), format!("artist={v}")]);
    }
    if let Some(v) = &update.album {
        args.extend(["-metadata".into(), format!("album={v}")]);
    }
    if let Some(y) = update.year {
        args.extend(["-metadata".into(), format!("date={y}")]);
    }
    if let Some(v) = &update.genre {
        args.extend(["-metadata".into(), format!("genre={v}")]);
    }
    if let Some(tr) = update.track {
        args.extend(["-metadata".into(), format!("track={tr}")]);
    }
    if let Some(v) = &update.comment {
        args.extend(["-metadata".into(), format!("comment={v}")]);
    }
    args.push(tmp.to_string_lossy().to_string());
    let out = run_command_bounded(&tools.ffmpeg, &args, TIMEOUT_ENCODE, None)?;
    if !out.status.success() {
        let _ = std::fs::remove_file(&tmp);
        return Err(CoreError::Metadata(
            String::from_utf8_lossy(&out.stderr).trim().to_string(),
        ));
    }
    std::fs::rename(&tmp, path)?;
    read_metadata(tools, path)
}

/// Helper for default non-overwriting tool output path when caller doesn't specify one.
pub fn default_tool_output(
    input: &Path,
    suffix: &str,
    ext: &str,
    dest: &OutputDestination,
) -> PathBuf {
    let dir = match dest {
        OutputDestination::SameAsSource => input
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from(".")),
        OutputDestination::Directory(d) => d.clone(),
    };
    let stem = crate::publish::limited_stem(
        input
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("output"),
    );
    let mut candidate = dir.join(format!("{stem}_{suffix}.{ext}"));
    if candidate == input || candidate.exists() {
        for i in 1..10_000 {
            let next = dir.join(format!("{stem}_{suffix}-{i}.{ext}"));
            if next != input && !next.exists() {
                candidate = next;
                break;
            }
        }
    }
    candidate
}
