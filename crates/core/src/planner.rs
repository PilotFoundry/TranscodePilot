use crate::error::{CoreError, Result};
use crate::hw::HwCapabilities;
use crate::job::{Flip, GroupOptions, ItemOverrides, OutputDestination, Rotate, SubtitleMode};
use crate::media::{MediaInfo, MediaKind};
use crate::preset::{Preset, PresetKind, QualityTier};
use crate::runner::FFMPEG_INPUT_HARDENING;
use std::path::{Path, PathBuf};

fn push_hardened_input(args: &mut Vec<String>, path: &Path) {
    args.extend(FFMPEG_INPUT_HARDENING.iter().map(|s| (*s).to_string()));
    args.extend(["-i".into(), path.to_string_lossy().to_string()]);
}

#[derive(Debug, Clone)]
pub struct FfmpegPlan {
    pub primary_args: Vec<String>,
    pub fallback_args: Option<Vec<String>>,
    pub used_hw_accel: bool,
    pub duration_secs: Option<f64>,
    pub is_remux: bool,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct StitchPlan {
    pub plan: FfmpegPlan,
    pub concat_list_content: Option<String>,
}

/// Resolve output file path without overwriting the input file or existing outputs (unless `overwrite = true`).
pub fn resolve_output_path(
    input: &Path,
    preset: &Preset,
    dest: &OutputDestination,
    overwrite: bool,
    suffix_hint: Option<&str>,
) -> PathBuf {
    let dir = match dest {
        OutputDestination::SameAsSource => input
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from(".")),
        OutputDestination::Directory(d) => d.clone(),
    };
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("output");
    let ext = preset.extension.trim_start_matches('.');
    let base_name = match suffix_hint {
        Some(suf) if !suf.is_empty() => format!("{stem}_{suf}.{ext}"),
        _ => format!("{stem}.{ext}"),
    };
    let mut candidate = dir.join(&base_name);

    // Never overwrite the exact source file in place, and preserve existing outputs by default.
    if candidate == input || (!overwrite && candidate.exists()) {
        for i in 1..10_000 {
            let name = match suffix_hint {
                Some(suf) if !suf.is_empty() => format!("{stem}_{suf}-{i}.{ext}"),
                _ => format!("{stem}-{i}.{ext}"),
            };
            let next = dir.join(name);
            if next != input && (overwrite || !next.exists()) {
                candidate = next;
                break;
            }
        }
    }
    candidate
}

/// Solve target video bitrate (kbps) for a desired output file size in MiB.
pub fn solve_target_video_bitrate_kbps(
    target_size_mb: f64,
    duration_secs: f64,
    audio_bitrate_kbps: u32,
) -> Result<u32> {
    if !target_size_mb.is_finite() || target_size_mb <= 0.0 {
        return Err(CoreError::InvalidConfig(
            "target_size_mb must be positive".into(),
        ));
    }
    if !duration_secs.is_finite() || duration_secs <= 0.05 {
        return Err(CoreError::InvalidConfig(
            "cannot compute target bitrate without valid duration".into(),
        ));
    }
    // Reserve ~3% for container muxing overhead.
    let usable_kbits = target_size_mb * 8192.0 * 0.97;
    let total_kbps = usable_kbits / duration_secs;
    let video_kbps = (total_kbps - audio_bitrate_kbps as f64).floor();
    Ok(video_kbps.max(100.0) as u32)
}

pub fn container_supports_video_codec(container: &str, codec: &str) -> bool {
    let c = codec.to_ascii_lowercase();
    match container {
        "mp4" | "mov" => matches!(c.as_str(), "h264" | "hevc" | "h265" | "av1" | "prores"),
        "matroska" | "mkv" => !c.is_empty(),
        "webm" => matches!(c.as_str(), "vp8" | "vp9" | "av1"),
        _ => false,
    }
}

pub fn container_supports_audio_codec(container: &str, codec: &str) -> bool {
    let c = codec.to_ascii_lowercase();
    match container {
        "mp4" | "ipod" | "m4a" => matches!(c.as_str(), "aac" | "mp3" | "alac" | "ac3"),
        "mov" => matches!(
            c.as_str(),
            "aac" | "pcm_s16le" | "pcm_s16be" | "pcm_s24le" | "alac" | "mp3"
        ),
        "matroska" | "mkv" => !c.is_empty(),
        "webm" => matches!(c.as_str(), "opus" | "vorbis"),
        "mp3" => c == "mp3",
        "flac" => c == "flac",
        "wav" => c.starts_with("pcm_"),
        _ => false,
    }
}

fn has_video_edits(opts: &GroupOptions, overrides: &ItemOverrides) -> bool {
    opts.max_width.is_some()
        || opts.max_height.is_some()
        || opts.rotate != Rotate::None
        || opts.flip != Flip::None
        || opts.target_size_mb.is_some()
        || overrides.crop.is_some()
        || overrides.subtitles.mode == SubtitleMode::BurnIn
}

fn has_audio_edits(opts: &GroupOptions) -> bool {
    opts.volume_db.abs() > 0.01
}

/// Checks if a video/audio conversion can safely stream-copy (Smart Remux) without quality loss.
pub fn can_smart_remux(
    input: &MediaInfo,
    preset: &Preset,
    opts: &GroupOptions,
    overrides: &ItemOverrides,
) -> bool {
    if !matches!(preset.kind, PresetKind::Video | PresetKind::Audio) {
        return false;
    }
    if opts.quality == QualityTier::Copy {
        return true;
    }
    // Only auto-remux when no edits or custom quality overrides are requested,
    // and input codecs already match the target preset codecs.
    if opts.quality == QualityTier::Custom
        || has_video_edits(opts, overrides)
        || has_audio_edits(opts)
        || overrides.trim.is_some()
    {
        return false;
    }
    let container = preset.container.as_str();
    let v_ok = match &preset.video_codec {
        None => true,
        Some(target_vc) => input.video_tracks.first().is_some_and(|vt| {
            vt.codec.eq_ignore_ascii_case(target_vc)
                && container_supports_video_codec(container, &vt.codec)
        }),
    };
    let a_ok = match &preset.audio_codec {
        None => true,
        Some(target_ac) => match input.audio_tracks.first() {
            None => true,
            Some(at) => {
                at.codec.eq_ignore_ascii_case(target_ac)
                    && container_supports_audio_codec(container, &at.codec)
            }
        },
    };
    v_ok && a_ok
}

/// Build deterministic FFmpeg video filter chain:
/// `crop -> scale (aspect preserving + even dims) -> rotate -> flip -> burn-in subtitles`.
pub fn build_video_filters(
    opts: &GroupOptions,
    overrides: &ItemOverrides,
    burn_subtitle_path: Option<&Path>,
    ensure_even_dims: bool,
) -> Vec<String> {
    let mut filters = Vec::new();

    if let Some(c) = overrides.crop {
        if c.width > 0 && c.height > 0 {
            filters.push(format!("crop={}:{}:{}:{}", c.width, c.height, c.x, c.y));
        }
    }

    match (opts.max_width, opts.max_height) {
        (Some(mw), Some(mh)) => {
            filters.push(format!(
                "scale='min({mw},iw)':'min({mh},ih)':force_original_aspect_ratio=decrease:force_divisible_by=2"
            ));
        }
        (Some(mw), None) => {
            filters.push(format!("scale='min({mw},iw)':-2"));
        }
        (None, Some(mh)) => {
            filters.push(format!("scale=-2:'min({mh},ih)'"));
        }
        (None, None) if ensure_even_dims => {
            filters.push("scale=trunc(iw/2)*2:trunc(ih/2)*2".into());
        }
        _ => {}
    }

    match opts.rotate {
        Rotate::None => {}
        Rotate::Cw90 => filters.push("transpose=1".into()),
        Rotate::Cw180 => filters.push("transpose=1,transpose=1".into()),
        Rotate::Ccw90 => filters.push("transpose=2".into()),
    }

    match opts.flip {
        Flip::None => {}
        Flip::Horizontal => filters.push("hflip".into()),
        Flip::Vertical => filters.push("vflip".into()),
    }

    if let Some(sub) = burn_subtitle_path {
        let escaped = escape_ffmpeg_filter_path(sub);
        filters.push(format!("subtitles='{escaped}'"));
    }

    filters
}

fn escape_ffmpeg_filter_path(p: &Path) -> String {
    p.to_string_lossy()
        .replace('\\', "\\\\")
        .replace(':', "\\:")
        .replace('\'', "\\'")
}

fn pick_video_quality_args(
    codec: &str,
    encoder: &str,
    quality: QualityTier,
    opts: &GroupOptions,
    effective_duration: Option<f64>,
    audio_kbps: u32,
) -> Result<Vec<String>> {
    let mut args = Vec::new();

    // Target file size overrides quality tier bitrate.
    if let Some(target_mb) = opts.target_size_mb {
        let dur = effective_duration.ok_or_else(|| {
            CoreError::InvalidConfig("target_size_mb requires known video duration".into())
        })?;
        let kbps = solve_target_video_bitrate_kbps(target_mb, dur, audio_kbps)?;
        args.extend(["-b:v".into(), format!("{kbps}k")]);
        args.extend(["-maxrate".into(), format!("{}k", (kbps as f64 * 1.25) as u32)]);
        args.extend(["-bufsize".into(), format!("{}k", kbps * 2)]);
        return Ok(args);
    }

    if quality == QualityTier::Custom {
        if let Some(cq) = &opts.custom_quality {
            if let Some(fps) = cq.fps {
                if fps > 0.0 {
                    args.extend(["-r".into(), format!("{fps}")]);
                }
            }
            if let Some(vb) = cq.video_bitrate_kbps {
                args.extend(["-b:v".into(), format!("{vb}k")]);
                if let Some(max_vb) = cq.video_max_bitrate_kbps {
                    args.extend(["-maxrate".into(), format!("{max_vb}k")]);
                    args.extend(["-bufsize".into(), format!("{}k", max_vb * 2)]);
                }
                return Ok(args);
            }
            if encoder.ends_with("_videotoolbox") {
                if let Some(q) = cq.cq {
                    args.extend(["-q:v".into(), q.clamp(1, 100).to_string()]);
                    return Ok(args);
                }
            } else if let Some(crf) = cq.crf {
                args.extend(["-crf".into(), crf.min(51).to_string()]);
                if codec == "vp9" {
                    args.extend(["-b:v".into(), "0".into()]);
                }
                return Ok(args);
            }
        }
    }

    // Smart 4-tier quality mapping.
    // Note: VideoToolbox `-q:v` is 1..100 (HIGHER = better quality), opposite of CRF (LOWER = better).
    match encoder {
        "h264_videotoolbox" | "hevc_videotoolbox" => {
            let qv = match quality {
                QualityTier::Low => "42",
                QualityTier::Medium => "60",
                QualityTier::High => "74",
                QualityTier::Ultra => "86",
                _ => "60",
            };
            args.extend(["-q:v".into(), qv.into()]);
        }
        "prores_videotoolbox" | "prores_ks" => {
            // ProRes profiles: 0=proxy, 1=lt, 2=standard(422), 3=hq
            let profile = match quality {
                QualityTier::Low => "0",
                QualityTier::Medium => "2",
                QualityTier::High | QualityTier::Ultra => "3",
                _ => "2",
            };
            args.extend(["-profile:v".into(), profile.into()]);
        }
        "libx264" | "libx265" => {
            let (crf, preset_speed) = match quality {
                QualityTier::Low => ("30", "veryfast"),
                QualityTier::Medium => ("23", "medium"),
                QualityTier::High => ("18", "slow"),
                QualityTier::Ultra => ("15", "slow"),
                _ => ("23", "medium"),
            };
            args.extend([
                "-crf".into(),
                crf.into(),
                "-preset".into(),
                preset_speed.into(),
            ]);
        }
        "libvpx-vp9" => {
            let crf = match quality {
                QualityTier::Low => "38",
                QualityTier::Medium => "31",
                QualityTier::High => "24",
                QualityTier::Ultra => "18",
                _ => "31",
            };
            args.extend([
                "-crf".into(),
                crf.into(),
                "-b:v".into(),
                "0".into(),
                "-deadline".into(),
                "good".into(),
                "-cpu-used".into(),
                "2".into(),
            ]);
        }
        "libsvtav1" => {
            let crf = match quality {
                QualityTier::Low => "40",
                QualityTier::Medium => "32",
                QualityTier::High => "24",
                QualityTier::Ultra => "18",
                _ => "32",
            };
            args.extend(["-crf".into(), crf.into(), "-preset".into(), "6".into()]);
        }
        _ => {}
    }
    Ok(args)
}

fn default_audio_bitrate_kbps(
    quality: QualityTier,
    custom: Option<&crate::preset::CustomQuality>,
) -> u32 {
    if quality == QualityTier::Custom {
        if let Some(ab) = custom.and_then(|c| c.audio_bitrate_kbps) {
            return ab;
        }
    }
    match quality {
        QualityTier::Low => 128,
        QualityTier::Medium => 192,
        QualityTier::High => 256,
        QualityTier::Ultra => 320,
        _ => 192,
    }
}

fn select_video_encoder(codec: &str, use_hw: bool, hw: &HwCapabilities) -> String {
    match codec {
        "h264" => {
            if use_hw && hw.h264_videotoolbox {
                "h264_videotoolbox".into()
            } else {
                "libx264".into()
            }
        }
        "hevc" | "h265" => {
            if use_hw && hw.hevc_videotoolbox {
                "hevc_videotoolbox".into()
            } else {
                "libx265".into()
            }
        }
        "prores" => {
            if use_hw && hw.prores_videotoolbox {
                "prores_videotoolbox".into()
            } else {
                "prores_ks".into()
            }
        }
        "vp9" => "libvpx-vp9".into(),
        "av1" => "libsvtav1".into(),
        other => other.to_string(),
    }
}

fn select_audio_encoder(codec: &str, use_hw: bool, hw: &HwCapabilities) -> String {
    match codec {
        "aac" => {
            if use_hw && hw.aac_audiotoolbox {
                "aac_at".into()
            } else {
                "aac".into()
            }
        }
        "mp3" => {
            if hw.libmp3lame {
                "libmp3lame".into()
            } else {
                "mp3".into()
            }
        }
        "opus" => {
            if hw.libopus {
                "libopus".into()
            } else {
                "opus".into()
            }
        }
        other => other.to_string(),
    }
}

pub fn build_ffmpeg_plan(
    input: &MediaInfo,
    output: &Path,
    preset: &Preset,
    opts: &GroupOptions,
    overrides: &ItemOverrides,
    hw: &HwCapabilities,
) -> Result<FfmpegPlan> {
    let effective_duration = compute_effective_duration(input.duration_secs, overrides.trim);

    if preset.kind == PresetKind::CustomFfmpeg {
        let args = build_custom_ffmpeg_args(input, output, preset, overrides);
        return Ok(FfmpegPlan {
            primary_args: args,
            fallback_args: None,
            used_hw_accel: false,
            duration_secs: effective_duration,
            is_remux: false,
            warnings: Vec::new(),
        });
    }

    if preset.kind == PresetKind::Animation && preset.video_codec.as_deref() == Some("gif") {
        let args = build_gif_args(input, output, opts, overrides);
        return Ok(FfmpegPlan {
            primary_args: args,
            fallback_args: None,
            used_hw_accel: false,
            duration_secs: effective_duration,
            is_remux: false,
            warnings: Vec::new(),
        });
    }

    if preset.kind == PresetKind::Animation && preset.video_codec.as_deref() == Some("webp_anim") {
        if !hw.libwebp_anim {
            return Err(CoreError::Unsupported(
                "ffmpeg lacks libwebp_anim (use pure-Rust animated WebP pipeline)".into(),
            ));
        }
        let args = build_animated_webp_ffmpeg_args(input, output, opts, overrides);
        return Ok(FfmpegPlan {
            primary_args: args,
            fallback_args: None,
            used_hw_accel: false,
            duration_secs: effective_duration,
            is_remux: false,
            warnings: Vec::new(),
        });
    }

    let is_remux = can_smart_remux(input, preset, opts, overrides);
    let try_hw = opts.prefer_hw_accel && !is_remux;

    let (primary_args, used_hw_accel, warnings) = build_standard_args(
        input,
        output,
        preset,
        opts,
        overrides,
        hw,
        try_hw,
        is_remux,
        effective_duration,
    )?;

    let fallback_args = if used_hw_accel {
        let (sw_args, _, _) = build_standard_args(
            input,
            output,
            preset,
            opts,
            overrides,
            hw,
            false,
            is_remux,
            effective_duration,
        )?;
        Some(sw_args)
    } else {
        None
    };

    Ok(FfmpegPlan {
        primary_args,
        fallback_args,
        used_hw_accel,
        duration_secs: effective_duration,
        is_remux,
        warnings,
    })
}

fn compute_effective_duration(
    source_dur: Option<f64>,
    trim: Option<crate::job::TrimRange>,
) -> Option<f64> {
    let Some(t) = trim else {
        return source_dur;
    };
    let start = t.start_secs.max(0.0);
    match (t.end_secs, source_dur) {
        (Some(end), _) if end > start => Some(end - start),
        (None, Some(d)) if d > start => Some(d - start),
        _ => source_dur,
    }
}

#[allow(clippy::too_many_arguments)]
fn build_standard_args(
    input: &MediaInfo,
    output: &Path,
    preset: &Preset,
    opts: &GroupOptions,
    overrides: &ItemOverrides,
    hw: &HwCapabilities,
    use_hw: bool,
    is_remux: bool,
    effective_duration: Option<f64>,
) -> Result<(Vec<String>, bool, Vec<String>)> {
    let mut args = vec!["-hide_banner".into(), "-y".into()];
    let mut warnings = Vec::new();
    let mut used_hw = false;

    let chosen_ext_sub = overrides
        .subtitles
        .external_path
        .as_deref()
        .or_else(|| input.external_subtitles.first().map(|s| s.path.as_path()));
    let burn_sub = if overrides.subtitles.mode == SubtitleMode::BurnIn {
        chosen_ext_sub
    } else {
        None
    };

    if let Some(trim) = overrides.trim {
        if trim.start_secs > 0.0 {
            args.extend(["-ss".into(), format!("{:.3}", trim.start_secs)]);
        }
        if let Some(end) = trim.end_secs {
            if end > trim.start_secs {
                args.extend(["-t".into(), format!("{:.3}", end - trim.start_secs)]);
            }
        }
    }

    push_hardened_input(&mut args, &input.path);

    let has_soft_ext_sub = preset.kind == PresetKind::Video
        && overrides.subtitles.mode == SubtitleMode::AutoSoft
        && chosen_ext_sub.is_some();

    if let Some(sub_path) = chosen_ext_sub {
        if has_soft_ext_sub {
            push_hardened_input(&mut args, sub_path);
        }
    }

    match preset.kind {
        PresetKind::Audio => {
            args.push("-vn".into());
            if let Some(track_idx) = overrides.audio_track {
                args.extend(["-map".into(), format!("0:{track_idx}")]);
            } else {
                args.extend(["-map".into(), "0:a:0".into()]);
            }
        }
        PresetKind::Video => {
            args.extend(["-map".into(), "0:v:0".into()]);
            if !input.audio_tracks.is_empty() {
                if let Some(track_idx) = overrides.audio_track {
                    args.extend(["-map".into(), format!("0:{track_idx}")]);
                } else {
                    args.extend(["-map".into(), "0:a:0?".into()]);
                }
            }
            if overrides.subtitles.mode == SubtitleMode::AutoSoft {
                if has_soft_ext_sub {
                    args.extend(["-map".into(), "1:0".into()]);
                    if preset.container == "mp4" || preset.container == "mov" {
                        args.extend(["-c:s".into(), "mov_text".into()]);
                    } else if preset.container == "matroska" {
                        args.extend(["-c:s".into(), "srt".into()]);
                    }
                    let lang = overrides.subtitles.language.clone().or_else(|| {
                        input
                            .external_subtitles
                            .first()
                            .and_then(|s| s.language.clone())
                    });
                    if let Some(l) = lang {
                        args.extend(["-metadata:s:s:0".into(), format!("language={l}")]);
                    }
                } else if !input.subtitle_tracks.is_empty() {
                    let chosen = overrides
                        .subtitles
                        .track_index
                        .and_then(|idx| input.subtitle_tracks.iter().find(|t| t.index == idx))
                        .or_else(|| input.subtitle_tracks.first());
                    if let Some(sub) = chosen {
                        if sub.is_bitmap_subtitle
                            && (preset.container == "mp4" || preset.container == "webm")
                        {
                            warnings.push(format!(
                                "Skipped bitmap subtitle track ({}) incompatible with {}",
                                sub.codec, preset.container
                            ));
                        } else if preset.container == "mp4" || preset.container == "mov" {
                            args.extend(["-map".into(), format!("0:{}", sub.index)]);
                            args.extend(["-c:s".into(), "mov_text".into()]);
                        } else if preset.container == "matroska" {
                            args.extend(["-map".into(), format!("0:{}", sub.index)]);
                            args.extend(["-c:s".into(), "copy".into()]);
                        }
                    }
                }
            }
        }
        _ => {}
    }

    let audio_kbps = default_audio_bitrate_kbps(
        opts.quality,
        opts.custom_quality
            .as_ref()
            .or(preset.custom_quality.as_ref()),
    );

    if is_remux {
        if preset.kind == PresetKind::Video {
            args.extend(["-c:v".into(), "copy".into()]);
        }
        if !input.audio_tracks.is_empty() || preset.kind == PresetKind::Audio {
            args.extend(["-c:a".into(), "copy".into()]);
        }
    } else {
        if preset.kind == PresetKind::Video {
            let vcodec = preset.video_codec.as_deref().unwrap_or("h264");
            let encoder = select_video_encoder(vcodec, use_hw, hw);
            if encoder.ends_with("_videotoolbox") {
                used_hw = true;
            }
            let ensure_even = matches!(vcodec, "h264" | "hevc" | "h265" | "vp9" | "av1");
            let vfilters = build_video_filters(opts, overrides, burn_sub, ensure_even);
            if !vfilters.is_empty() {
                args.extend(["-vf".into(), vfilters.join(",")]);
            }
            args.extend(["-c:v".into(), encoder.clone()]);
            if vcodec != "prores" {
                args.extend(["-pix_fmt".into(), "yuv420p".into()]);
            }
            if let Some(tag) = &preset.video_tag {
                args.extend(["-tag:v".into(), tag.clone()]);
            }
            let q_args = pick_video_quality_args(
                vcodec,
                &encoder,
                opts.quality,
                opts,
                effective_duration,
                audio_kbps,
            )?;
            args.extend(q_args);
        }

        let needs_audio = preset.kind == PresetKind::Audio
            || (preset.kind == PresetKind::Video && !input.audio_tracks.is_empty());
        if needs_audio {
            if let Some(acodec) = &preset.audio_codec {
                let aenc = select_audio_encoder(acodec, use_hw, hw);
                if aenc == "aac_at" {
                    used_hw = true;
                }
                args.extend(["-c:a".into(), aenc]);
                if !matches!(acodec.as_str(), "flac" | "pcm_s16le" | "alac") {
                    args.extend(["-b:a".into(), format!("{audio_kbps}k")]);
                }
                if opts.quality == QualityTier::Custom {
                    if let Some(cq) = opts.custom_quality.as_ref() {
                        if let Some(sr) = cq.audio_sample_rate {
                            args.extend(["-ar".into(), sr.to_string()]);
                        }
                        if let Some(ch) = cq.audio_channels {
                            args.extend(["-ac".into(), ch.to_string()]);
                        }
                    }
                }
            }
            if has_audio_edits(opts) {
                args.extend(["-af".into(), format!("volume={:.1}dB", opts.volume_db)]);
            }
        }
    }

    if preset.faststart && (preset.container == "mp4" || preset.container == "mov") {
        args.extend(["-movflags".into(), "+faststart".into()]);
    }

    if !preset.custom_args.is_empty() {
        args.extend(preset.custom_args.clone());
    }

    args.push(output.to_string_lossy().to_string());
    Ok((args, used_hw, warnings))
}

fn build_custom_ffmpeg_args(
    input: &MediaInfo,
    output: &Path,
    preset: &Preset,
    overrides: &ItemOverrides,
) -> Vec<String> {
    let in_str = input.path.to_string_lossy().to_string();
    let out_str = output.to_string_lossy().to_string();
    if preset
        .custom_args
        .iter()
        .any(|a| a.contains("{input}") || a.contains("{output}"))
    {
        let mut args = vec!["-hide_banner".into(), "-y".into()];
        args.extend(FFMPEG_INPUT_HARDENING.iter().map(|s| (*s).to_string()));
        for a in &preset.custom_args {
            args.push(a.replace("{input}", &in_str).replace("{output}", &out_str));
        }
        return args;
    }
    let mut args = vec!["-hide_banner".into(), "-y".into()];
    if let Some(trim) = overrides.trim {
        if trim.start_secs > 0.0 {
            args.extend(["-ss".into(), format!("{:.3}", trim.start_secs)]);
        }
        if let Some(end) = trim.end_secs {
            if end > trim.start_secs {
                args.extend(["-t".into(), format!("{:.3}", end - trim.start_secs)]);
            }
        }
    }
    push_hardened_input(&mut args, &input.path);
    args.extend(preset.custom_args.clone());
    args.push(out_str);
    args
}

fn build_gif_args(
    input: &MediaInfo,
    output: &Path,
    opts: &GroupOptions,
    overrides: &ItemOverrides,
) -> Vec<String> {
    let mut args = vec!["-hide_banner".into(), "-y".into()];
    if let Some(trim) = overrides.trim {
        if trim.start_secs > 0.0 {
            args.extend(["-ss".into(), format!("{:.3}", trim.start_secs)]);
        }
        if let Some(end) = trim.end_secs {
            if end > trim.start_secs {
                args.extend(["-t".into(), format!("{:.3}", end - trim.start_secs)]);
            }
        }
    }
    push_hardened_input(&mut args, &input.path);
    let fps = match opts.quality {
        QualityTier::Low => 10,
        QualityTier::Medium => 12,
        QualityTier::High => 15,
        QualityTier::Ultra => 20,
        _ => 12,
    };
    let mut base_filters = build_video_filters(opts, overrides, None, false);
    if opts.max_width.is_none() && opts.max_height.is_none() {
        base_filters.push("scale='min(640,iw)':-1:flags=lanczos".into());
    }
    base_filters.insert(0, format!("fps={fps}"));
    let chain = base_filters.join(",");
    let complex = format!(
        "[0:v]{chain},split[s0][s1];[s0]palettegen=stats_mode=diff[p];[s1][p]paletteuse=dither=bayer"
    );
    args.extend([
        "-filter_complex".into(),
        complex,
        "-loop".into(),
        "0".into(),
        output.to_string_lossy().to_string(),
    ]);
    args
}

fn build_animated_webp_ffmpeg_args(
    input: &MediaInfo,
    output: &Path,
    opts: &GroupOptions,
    overrides: &ItemOverrides,
) -> Vec<String> {
    let mut args = vec!["-hide_banner".into(), "-y".into()];
    if let Some(trim) = overrides.trim {
        if trim.start_secs > 0.0 {
            args.extend(["-ss".into(), format!("{:.3}", trim.start_secs)]);
        }
        if let Some(end) = trim.end_secs {
            if end > trim.start_secs {
                args.extend(["-t".into(), format!("{:.3}", end - trim.start_secs)]);
            }
        }
    }
    push_hardened_input(&mut args, &input.path);
    let q = match opts.quality {
        QualityTier::Low => "55",
        QualityTier::Medium => "72",
        QualityTier::High => "85",
        QualityTier::Ultra => "95",
        _ => "72",
    };
    let mut filters = build_video_filters(opts, overrides, None, false);
    filters.insert(0, "fps=12".into());
    args.extend([
        "-vf".into(),
        filters.join(","),
        "-c:v".into(),
        "libwebp_anim".into(),
        "-q:v".into(),
        q.into(),
        "-loop".into(),
        "0".into(),
        "-an".into(),
        output.to_string_lossy().to_string(),
    ]);
    args
}

/// Checks if multiple clips have matching streams so FFmpeg concat demuxer can stitch losslessly.
pub fn can_lossless_concat(inputs: &[MediaInfo], preset: &Preset, opts: &GroupOptions) -> bool {
    if inputs.len() < 2 {
        return false;
    }
    if opts.max_width.is_some()
        || opts.max_height.is_some()
        || opts.rotate != Rotate::None
        || opts.flip != Flip::None
        || opts.volume_db.abs() > 0.01
        || opts.target_size_mb.is_some()
    {
        return false;
    }
    let first = &inputs[0];
    let container = preset.container.as_str();
    match preset.kind {
        PresetKind::Video => {
            let Some(v0) = first.video_tracks.first() else {
                return false;
            };
            if !container_supports_video_codec(container, &v0.codec) {
                return false;
            }
            if let Some(target_vc) = &preset.video_codec {
                if opts.quality != QualityTier::Copy && !v0.codec.eq_ignore_ascii_case(target_vc) {
                    return false;
                }
            }
            let a0 = first.audio_tracks.first();
            inputs[1..].iter().all(|m| {
                let v_match = m.video_tracks.first().is_some_and(|v| {
                    v.codec == v0.codec && v.width == v0.width && v.height == v0.height
                });
                let a_match = match (a0, m.audio_tracks.first()) {
                    (None, None) => true,
                    (Some(x), Some(y)) => {
                        x.codec == y.codec
                            && x.sample_rate == y.sample_rate
                            && x.channels == y.channels
                            && container_supports_audio_codec(container, &x.codec)
                    }
                    _ => false,
                };
                v_match && a_match
            })
        }
        PresetKind::Audio => {
            let Some(a0) = first.audio_tracks.first() else {
                return false;
            };
            if !container_supports_audio_codec(container, &a0.codec) {
                return false;
            }
            inputs[1..].iter().all(|m| {
                m.audio_tracks.first().is_some_and(|a| {
                    a.codec == a0.codec
                        && a.sample_rate == a0.sample_rate
                        && a.channels == a0.channels
                })
            })
        }
        _ => false,
    }
}

pub fn build_stitch_plan(
    inputs: &[MediaInfo],
    output: &Path,
    preset: &Preset,
    opts: &GroupOptions,
    hw: &HwCapabilities,
    concat_list_file: &Path,
) -> Result<StitchPlan> {
    if inputs.len() < 2 {
        return Err(CoreError::InvalidConfig(
            "stitch requires at least 2 input files".into(),
        ));
    }

    let total_duration: f64 = inputs.iter().filter_map(|m| m.duration_secs).sum();
    let duration_secs = (total_duration > 0.0).then_some(total_duration);

    if can_lossless_concat(inputs, preset, opts) {
        let mut list = String::new();
        for m in inputs {
            let escaped = m.path.to_string_lossy().replace('\'', "'\\''");
            list.push_str(&format!("file '{escaped}'\n"));
        }
        let mut args = vec![
            "-hide_banner".into(),
            "-y".into(),
            "-protocol_whitelist".into(),
            "file,pipe".into(),
            "-f".into(),
            "concat".into(),
            "-safe".into(),
            "0".into(),
            "-i".into(),
            concat_list_file.to_string_lossy().to_string(),
            "-c".into(),
            "copy".into(),
        ];
        if preset.faststart && (preset.container == "mp4" || preset.container == "mov") {
            args.extend(["-movflags".into(), "+faststart".into()]);
        }
        args.push(output.to_string_lossy().to_string());
        return Ok(StitchPlan {
            plan: FfmpegPlan {
                primary_args: args,
                fallback_args: None,
                used_hw_accel: false,
                duration_secs,
                is_remux: true,
                warnings: Vec::new(),
            },
            concat_list_content: Some(list),
        });
    }

    let build_for = |use_hw: bool| -> Result<(Vec<String>, bool)> {
        let mut args = vec!["-hide_banner".into(), "-y".into()];
        let mut used_hw = false;
        for m in inputs {
            push_hardened_input(&mut args, &m.path);
        }
        let n = inputs.len();
        let all_have_audio = inputs.iter().all(|m| !m.audio_tracks.is_empty());

        if preset.kind == PresetKind::Audio || inputs[0].kind == MediaKind::Audio {
            let mut fc = String::new();
            for i in 0..n {
                fc.push_str(&format!("[{i}:a]"));
            }
            fc.push_str(&format!("concat=n={n}:v=0:a=1[aout]"));
            args.extend([
                "-filter_complex".into(),
                fc,
                "-map".into(),
                "[aout]".into(),
            ]);
            let acodec = preset.audio_codec.as_deref().unwrap_or("mp3");
            let aenc = select_audio_encoder(acodec, use_hw, hw);
            if aenc == "aac_at" {
                used_hw = true;
            }
            let audio_kbps =
                default_audio_bitrate_kbps(opts.quality, opts.custom_quality.as_ref());
            args.extend(["-c:a".into(), aenc]);
            if !matches!(acodec, "flac" | "pcm_s16le") {
                args.extend(["-b:a".into(), format!("{audio_kbps}k")]);
            }
            args.push(output.to_string_lossy().to_string());
            return Ok((args, used_hw));
        }

        let min_w = inputs
            .iter()
            .filter_map(|m| m.width)
            .min()
            .unwrap_or(1280)
            .min(opts.max_width.unwrap_or(u32::MAX));
        let min_h = inputs
            .iter()
            .filter_map(|m| m.height)
            .min()
            .unwrap_or(720)
            .min(opts.max_height.unwrap_or(u32::MAX));
        let target_w = (min_w / 2 * 2).max(2);
        let target_h = (min_h / 2 * 2).max(2);

        let mut fc = String::new();
        for i in 0..n {
            fc.push_str(&format!(
                "[{i}:v]scale={target_w}:{target_h}:force_original_aspect_ratio=decrease,pad={target_w}:{target_h}:(ow-iw)/2:(oh-ih)/2:black,setsar=1[v{i}];"
            ));
        }
        for i in 0..n {
            fc.push_str(&format!("[v{i}]"));
            if all_have_audio {
                fc.push_str(&format!("[{i}:a]"));
            }
        }
        if all_have_audio {
            fc.push_str(&format!("concat=n={n}:v=1:a=1[vout][aout]"));
        } else {
            fc.push_str(&format!("concat=n={n}:v=1:a=0[vout]"));
        }

        args.extend([
            "-filter_complex".into(),
            fc,
            "-map".into(),
            "[vout]".into(),
        ]);
        if all_have_audio {
            args.extend(["-map".into(), "[aout]".into()]);
        }

        let vcodec = preset.video_codec.as_deref().unwrap_or("h264");
        let venc = select_video_encoder(vcodec, use_hw, hw);
        if venc.ends_with("_videotoolbox") {
            used_hw = true;
        }
        let audio_kbps = default_audio_bitrate_kbps(opts.quality, opts.custom_quality.as_ref());
        args.extend([
            "-c:v".into(),
            venc.clone(),
            "-pix_fmt".into(),
            "yuv420p".into(),
        ]);
        if let Some(tag) = &preset.video_tag {
            args.extend(["-tag:v".into(), tag.clone()]);
        }
        args.extend(pick_video_quality_args(
            vcodec,
            &venc,
            opts.quality,
            opts,
            duration_secs,
            audio_kbps,
        )?);

        if all_have_audio {
            if let Some(acodec) = &preset.audio_codec {
                let aenc = select_audio_encoder(acodec, use_hw, hw);
                if aenc == "aac_at" {
                    used_hw = true;
                }
                args.extend(["-c:a".into(), aenc]);
                if !matches!(acodec.as_str(), "flac" | "pcm_s16le") {
                    args.extend(["-b:a".into(), format!("{audio_kbps}k")]);
                }
            }
        }
        if preset.faststart && (preset.container == "mp4" || preset.container == "mov") {
            args.extend(["-movflags".into(), "+faststart".into()]);
        }
        args.push(output.to_string_lossy().to_string());
        Ok((args, used_hw))
    };

    let (primary_args, used_hw_accel) = build_for(opts.prefer_hw_accel)?;
    let fallback_args = if used_hw_accel {
        Some(build_for(false)?.0)
    } else {
        None
    };

    Ok(StitchPlan {
        plan: FfmpegPlan {
            primary_args,
            fallback_args,
            used_hw_accel,
            duration_secs,
            is_remux: false,
            warnings: Vec::new(),
        },
        concat_list_content: None,
    })
}
