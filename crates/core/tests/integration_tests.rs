use std::path::{Path, PathBuf};
use std::process::Command;
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;
use transcodepilot_core::{
    discover_external_subtitles,
    hw::{probe_capabilities, HwCapabilities, ToolPaths},
    image_pdf::{convert_image, images_to_pdf, merge_pdfs, pdf_to_images},
    media::{parse_subtitle_lang_suffix, probe_media, MediaKind},
    planner::{
        build_ffmpeg_plan, build_video_filters, can_smart_remux, resolve_output_path,
        solve_target_video_bitrate_kbps,
    },
    preset::{Preset, PresetKind, PresetRegistry, QualityTier},
    runner::{parse_progress_percent, parse_speed_multiplier, run_ffmpeg_plan},
    svg::{has_external_url, validate_svg},
    tools as media_tools, ConversionQueueManager, CropRect, Flip, GroupOptions, HistoryStore,
    ItemOverrides, JobStatus, OutputDestination, Rotate, SubtitleConfig, SubtitleMode, TrimRange,
};

fn make_test_video(tools: &ToolPaths, dir: &Path, name: &str, size: &str, secs: f32) -> PathBuf {
    let out = dir.join(name);
    let st = Command::new(&tools.ffmpeg)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            &format!("testsrc2=size={size}:rate=24:duration={secs}"),
            "-f",
            "lavfi",
            "-i",
            &format!("sine=frequency=440:sample_rate=48000:duration={secs}"),
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-b:a",
            "128k",
        ])
        .arg(&out)
        .status()
        .expect("spawn ffmpeg to generate test video");
    assert!(st.success(), "failed generating synthetic test video");
    out
}

fn make_test_audio(tools: &ToolPaths, dir: &Path, name: &str, secs: f32) -> PathBuf {
    let out = dir.join(name);
    let st = Command::new(&tools.ffmpeg)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            &format!("sine=frequency=520:sample_rate=44100:duration={secs}"),
            "-c:a",
            "libmp3lame",
            "-b:a",
            "128k",
        ])
        .arg(&out)
        .status()
        .expect("spawn ffmpeg to generate test audio");
    assert!(st.success(), "failed generating synthetic test audio");
    out
}

fn make_test_image(dir: &Path, name: &str, w: u32, h: u32, rgb: [u8; 3]) -> PathBuf {
    let out = dir.join(name);
    let mut img = image::RgbImage::new(w, h);
    for (x, y, px) in img.enumerate_pixels_mut() {
        let r = rgb[0].saturating_add(((x * 255) / w.max(1)) as u8 / 4);
        let g = rgb[1].saturating_add(((y * 255) / h.max(1)) as u8 / 4);
        *px = image::Rgb([r, g, rgb[2]]);
    }
    img.save(&out).expect("save test PNG");
    out
}

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

#[test]
fn unit_presets_and_custom_toml_persistence() {
    let tmp = TempDir::new().unwrap();
    let custom_file = tmp.path().join("custom_presets.toml");
    let mut reg = PresetRegistry::load(Some(custom_file.clone())).unwrap();
    assert!(reg.list().len() >= 20, "expected >=20 builtin presets");
    for id in [
        "mp4-h264",
        "mp4-hevc",
        "webm-vp9",
        "mkv-h264",
        "mov-prores",
        "anim-gif",
        "anim-webp",
        "audio-mp3",
        "audio-m4a",
        "audio-flac",
        "audio-wav",
        "img-jpeg",
        "img-png",
        "img-webp",
        "img-heic",
        "img-avif",
        "pdf-from-images",
        "pdf-merge",
        "pdf-to-png",
        "pdf-to-jpeg",
    ] {
        assert!(reg.get(id).is_ok(), "missing builtin preset: {id}");
    }

    // Verify non-overwriting suffixing matches `-1`, `-2` convention
    let existing = tmp.path().join("sample.png");
    std::fs::write(&existing, b"existing").unwrap();
    let png_preset = reg.get("img-png").unwrap();
    let next = resolve_output_path(
        &existing,
        png_preset,
        &OutputDestination::SameAsSource,
        false,
        None,
    );
    assert_eq!(next.file_name().and_then(|n| n.to_str()), Some("sample-1.png"));

    let custom = Preset {
        id: "my-fast-720p".into(),
        name: "My Fast 720p".into(),
        description: "Custom test preset".into(),
        kind: PresetKind::CustomFfmpeg,
        extension: "mp4".into(),
        container: "mp4".into(),
        video_codec: None,
        video_tag: None,
        audio_codec: None,
        faststart: true,
        default_quality: QualityTier::Medium,
        custom_quality: None,
        custom_args: vec![
            "-c:v".into(),
            "libx264".into(),
            "-preset".into(),
            "ultrafast".into(),
            "-crf".into(),
            "26".into(),
            "-c:a".into(),
            "aac".into(),
        ],
        builtin: false,
        enabled: true,
        compatible_inputs: vec![MediaKind::Video],
    };
    reg.upsert_custom(custom).unwrap();
    assert!(custom_file.is_file());

    let mut reloaded = PresetRegistry::load(Some(custom_file)).unwrap();
    let got = reloaded.get("my-fast-720p").unwrap();
    assert!(!got.builtin);
    assert_eq!(got.custom_args.len(), 8);
    assert!(reloaded.delete_custom("my-fast-720p").unwrap());
    assert!(reloaded.get("my-fast-720p").is_err());
}

#[test]
fn unit_svg_security_and_sizing_policy() {
    assert!(!has_external_url("fill: url(#grad1)"));
    assert!(has_external_url("background: url(https://example.com/a.png)"));
    assert!(has_external_url("fill: URL('file:///etc/passwd')"));

    let fdir = fixtures_dir();

    // Adversarial security fixtures must be rejected
    for name in [
        "animate-color.svg",
        "animate-motion.svg",
        "discard.svg",
        "foreign-namespace-root.svg",
        "xlink-href.svg",
    ] {
        let bytes = std::fs::read(fdir.join("SVGSecurity").join(name)).unwrap();
        assert!(
            validate_svg(&bytes).is_err(),
            "expected security fixture {name} to be rejected"
        );
    }

    // Inline script / foreignObject / DOCTYPE / entity / @import must be rejected
    for bad in [
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><script>alert(1)</script></svg>"#,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><foreignObject><div>x</div></foreignObject></svg>"#,
        r#"<!DOCTYPE svg><svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"/>"#,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10" onclick="alert(1)"/>"#,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><style>@import url("x.css");</style></svg>"#,
    ] {
        assert!(validate_svg(bad.as_bytes()).is_err(), "expected rejection for: {bad}");
    }

    // Safe @media query fixture must pass
    let safe_media = std::fs::read(fdir.join("SVGSecurity/safe-media-query.svg")).unwrap();
    assert!(validate_svg(&safe_media).is_ok(), "safe @media SVG should pass");

    // Sizing fixtures: invalid ones rejected, valid ones compute accurate 96-dpi CSS pixels
    for bad in ["no-dimensions.svg", "unsupported-percent.svg"] {
        let bytes = std::fs::read(fdir.join("SVGSizing").join(bad)).unwrap();
        assert!(validate_svg(&bytes).is_err(), "expected {bad} to fail sizing");
    }

    for good in ["fractional.svg", "one-dimension.svg", "percentage.svg", "units-mm.svg", "viewbox-only.svg"] {
        let bytes = std::fs::read(fdir.join("SVGSizing").join(good)).unwrap();
        let sz = validate_svg(&bytes).unwrap_or_else(|e| panic!("{good} failed: {e}"));
        assert!(sz.width > 0.0 && sz.height > 0.0, "{good} returned non-positive size");
    }
}

#[test]
fn e2e_svg_rendering_via_librsvg() {
    let tools = ToolPaths::discover(None, None).unwrap();
    assert!(
        tools.rsvg_convert.is_some(),
        "rsvg-convert should be installed via `brew install librsvg`"
    );
    let tmp = TempDir::new().unwrap();
    let svg_in = fixtures_dir().join("SVGEffects/transparency.svg");

    // Probe SVG dimensions directly
    let probed = probe_media(&tools, &svg_in).unwrap();
    assert_eq!(probed.kind, MediaKind::Image);
    assert_eq!(probed.format_name.as_deref(), Some("svg"));
    assert!(probed.width.unwrap_or(0) > 0 && probed.height.unwrap_or(0) > 0);

    // SVG -> PNG at exact explicit width 256
    let png_out = tmp.path().join("rendered.png");
    let cancel = CancellationToken::new();
    convert_image(
        &tools,
        &svg_in,
        &png_out,
        "png",
        &GroupOptions {
            max_width: Some(256),
            ..Default::default()
        },
        &ItemOverrides::default(),
        &cancel,
    )
    .unwrap();
    let (w, h) = image::image_dimensions(&png_out).unwrap();
    assert_eq!(w, 256);
    assert!(h > 0);

    // SVG -> JPEG at 2x scale (flattens transparency onto white background)
    let jpg_out = tmp.path().join("rendered.jpg");
    convert_image(
        &tools,
        &svg_in,
        &jpg_out,
        "jpeg",
        &GroupOptions {
            svg_scale: 2.0,
            ..Default::default()
        },
        &ItemOverrides::default(),
        &cancel,
    )
    .unwrap();
    let (jw, jh) = image::image_dimensions(&jpg_out).unwrap();
    assert!(jw > 0 && jh > 0);
}

#[test]
fn unit_planner_filters_bitrate_and_subtitles() {
    assert_eq!(parse_subtitle_lang_suffix(" [eng]"), Some("eng".into()));
    assert_eq!(parse_subtitle_lang_suffix("[ZH]"), Some("zh".into()));
    assert_eq!(parse_subtitle_lang_suffix(".en"), Some("en".into()));
    assert_eq!(parse_subtitle_lang_suffix("_backup"), None);

    let kbps = solve_target_video_bitrate_kbps(10.0, 60.0, 128).unwrap();
    assert!((1100..=1300).contains(&kbps), "unexpected kbps={kbps}");
    assert!(solve_target_video_bitrate_kbps(0.0, 60.0, 128).is_err());

    let opts = GroupOptions {
        max_width: Some(1280),
        max_height: Some(720),
        rotate: Rotate::Cw90,
        flip: Flip::Horizontal,
        ..Default::default()
    };
    let ov = ItemOverrides {
        crop: Some(CropRect {
            x: 10,
            y: 20,
            width: 300,
            height: 200,
        }),
        ..Default::default()
    };
    let filters = build_video_filters(&opts, &ov, None, true);
    assert_eq!(filters[0], "crop=300:200:10:20");
    assert!(filters[1].contains("min(1280,iw)"));
    assert_eq!(filters[2], "transpose=1");
    assert_eq!(filters[3], "hflip");

    assert!((parse_progress_percent(5_000_000, Some(10.0)) - 50.0).abs() < 0.01);
    assert_eq!(parse_speed_multiplier("2.5x"), Some(2.5));

    let hw = HwCapabilities {
        h264_videotoolbox: true,
        aac_audiotoolbox: true,
        libx264: true,
        ..Default::default()
    };
    let reg = PresetRegistry::load(None).unwrap();
    let mp4 = reg.get("mp4-h264").unwrap();
    let fake_media = transcodepilot_core::MediaInfo {
        path: PathBuf::from("/tmp/in.mov"),
        file_name: "in.mov".into(),
        size_bytes: 1000,
        kind: MediaKind::Video,
        format_name: Some("mov".into()),
        duration_secs: Some(10.0),
        bitrate_bps: None,
        width: Some(1920),
        height: Some(1080),
        fps: Some(30.0),
        page_count: None,
        video_tracks: vec![transcodepilot_core::TrackInfo {
            index: 0,
            stream_type: "video".into(),
            codec: "prores".into(),
            language: None,
            title: None,
            width: Some(1920),
            height: Some(1080),
            fps: Some(30.0),
            pix_fmt: Some("yuv422p10le".into()),
            sample_rate: None,
            channels: None,
            bitrate_bps: None,
            is_bitmap_subtitle: false,
        }],
        audio_tracks: vec![],
        subtitle_tracks: vec![],
        external_subtitles: vec![],
    };
    let plan = build_ffmpeg_plan(
        &fake_media,
        Path::new("/tmp/out.mp4"),
        mp4,
        &GroupOptions::default(),
        &ItemOverrides::default(),
        &hw,
    )
    .unwrap();
    assert!(plan.used_hw_accel);
    assert!(plan.primary_args.contains(&"h264_videotoolbox".to_string()));
    assert!(plan.primary_args.contains(&"-q:v".to_string()));
    let fb = plan.fallback_args.expect("expected software fallback plan");
    assert!(fb.contains(&"libx264".to_string()));
    assert!(fb.contains(&"-crf".to_string()));
}

#[tokio::test]
async fn e2e_video_audio_anim_subtitles_and_remux() {
    let tools = ToolPaths::discover(None, None).expect("ffmpeg/ffprobe installed");
    let hw = probe_capabilities(&tools);
    let tmp = TempDir::new().unwrap();

    let video = make_test_video(&tools, tmp.path(), "clip.mp4", "320x180", 2.0);
    let srt = tmp.path().join("clip [eng].srt");
    std::fs::write(
        &srt,
        "1\n00:00:00,000 --> 00:00:01,500\nHello TranscodePilot\n",
    )
    .unwrap();

    let subs = discover_external_subtitles(&video);
    assert_eq!(subs.len(), 1);
    assert_eq!(subs[0].language.as_deref(), Some("eng"));

    let info = probe_media(&tools, &video).unwrap();
    assert_eq!(info.kind, MediaKind::Video);
    assert_eq!(info.width, Some(320));
    assert_eq!(info.height, Some(180));
    assert_eq!(info.external_subtitles.len(), 1);

    let reg = PresetRegistry::load(Some(tmp.path().join("custom.toml"))).unwrap();

    let mkv_preset = reg.get("mkv-h264").unwrap();
    assert!(can_smart_remux(
        &info,
        mkv_preset,
        &GroupOptions::default(),
        &ItemOverrides::default()
    ));

    let mgr = ConversionQueueManager::new(
        tools.clone(),
        hw.clone(),
        reg.clone(),
        HistoryStore::new(Some(tmp.path().join("history.jsonl"))),
        4,
    );

    let out_dir = tmp.path().join("out");
    std::fs::create_dir_all(&out_dir).unwrap();
    let groups = mgr.add_files(&[video.clone()], None, true).await.unwrap();
    let gid = groups[0].id.clone();
    let iid = groups[0].items[0].id.clone();
    mgr.update_group(
        &gid,
        None,
        Some("mp4-hevc".into()),
        Some(GroupOptions {
            quality: QualityTier::Medium,
            max_width: Some(240),
            rotate: Rotate::Cw90,
            volume_db: -3.0,
            target_size_mb: Some(0.5),
            destination: OutputDestination::Directory(out_dir.clone()),
            ..Default::default()
        }),
    )
    .await
    .unwrap();
    mgr.update_item_overrides(
        &gid,
        &iid,
        ItemOverrides {
            crop: Some(CropRect {
                x: 0,
                y: 0,
                width: 240,
                height: 160,
            }),
            trim: Some(TrimRange {
                start_secs: 0.2,
                end_secs: Some(1.4),
            }),
            subtitles: SubtitleConfig {
                mode: SubtitleMode::AutoSoft,
                ..Default::default()
            },
            audio_track: None,
        },
    )
    .await
    .unwrap();

    let res = mgr.run_queue(Some(&gid)).await.unwrap();
    let hevc_item = &res.iter().find(|g| g.id == gid).unwrap().items[0];
    assert_eq!(hevc_item.status, JobStatus::Completed, "err={:?}", hevc_item.error);
    let hevc_out = &hevc_item.output_paths[0];
    let hevc_probe = probe_media(&tools, hevc_out).unwrap();
    assert_eq!(hevc_probe.video_tracks[0].codec, "hevc");
    assert_eq!(hevc_probe.subtitle_tracks.len(), 1, "soft subtitle muxed");

    let mp_out = tmp.path().join("multi");
    std::fs::create_dir_all(&mp_out).unwrap();
    let fanout_presets = vec![
        "webm-vp9".into(),
        "mkv-h264".into(),
        "mov-prores".into(),
        "anim-gif".into(),
        "anim-webp".into(),
        "audio-mp3".into(),
        "audio-m4a".into(),
        "audio-flac".into(),
        "audio-wav".into(),
    ];
    let mp_res = media_tools::multi_preset_convert(
        &tools,
        &hw,
        &reg,
        &video,
        &fanout_presets,
        &GroupOptions {
            quality: QualityTier::Low,
            destination: OutputDestination::Directory(mp_out.clone()),
            ..Default::default()
        },
        4,
        CancellationToken::new(),
    )
    .await
    .unwrap();
    assert_eq!(mp_res.len(), fanout_presets.len());
    for r in &mp_res {
        assert!(r.success, "preset {} failed: {:?}", r.preset_id, r.error);
        let p = r.output_path.as_ref().unwrap();
        assert!(p.is_file() && std::fs::metadata(p).unwrap().len() > 100);
    }

    let awebp_path = mp_res
        .iter()
        .find(|r| r.preset_id == "anim-webp")
        .unwrap()
        .output_path
        .as_ref()
        .unwrap();
    let bytes = std::fs::read(awebp_path).unwrap();
    let decoder = image_webp::WebPDecoder::new(std::io::Cursor::new(bytes)).unwrap();
    assert!(decoder.is_animated(), "animated WebP should be animated");
    assert!(decoder.num_frames() >= 2, "expected >=2 frames in animated WebP");
}

#[tokio::test]
async fn e2e_stitch_lossless_and_heterogeneous() {
    let tools = ToolPaths::discover(None, None).unwrap();
    let hw = probe_capabilities(&tools);
    let tmp = TempDir::new().unwrap();
    let reg = PresetRegistry::load(Some(tmp.path().join("c.toml"))).unwrap();
    let mgr = ConversionQueueManager::new(
        tools.clone(),
        hw,
        reg,
        HistoryStore::new(Some(tmp.path().join("h.jsonl"))),
        4,
    );

    let v1 = make_test_video(&tools, tmp.path(), "part1.mp4", "320x180", 1.0);
    let v2 = make_test_video(&tools, tmp.path(), "part2.mp4", "320x180", 1.0);
    let v3_small = make_test_video(&tools, tmp.path(), "part3.mp4", "160x120", 1.0);

    let g1 = mgr.add_files(&[v1.clone(), v2], None, true).await.unwrap();
    let gid1 = g1[0].id.clone();
    mgr.update_group(
        &gid1,
        None,
        Some("mp4-h264".into()),
        Some(GroupOptions {
            stitch: true,
            ..Default::default()
        }),
    )
    .await
    .unwrap();
    let done1 = mgr.run_queue(Some(&gid1)).await.unwrap();
    let out1 = &done1.iter().find(|g| g.id == gid1).unwrap().items[0].output_paths[0];
    let p1 = probe_media(&tools, out1).unwrap();
    assert!(p1.duration_secs.unwrap_or(0.0) >= 1.8);

    let g2 = mgr.add_files(&[v1, v3_small], None, true).await.unwrap();
    let gid2 = g2.last().unwrap().id.clone();
    mgr.update_group(
        &gid2,
        None,
        Some("mp4-h264".into()),
        Some(GroupOptions {
            stitch: true,
            quality: QualityTier::Low,
            ..Default::default()
        }),
    )
    .await
    .unwrap();
    let done2 = mgr.run_queue(Some(&gid2)).await.unwrap();
    let item2 = &done2.iter().find(|g| g.id == gid2).unwrap().items[0];
    assert_eq!(item2.status, JobStatus::Completed, "err={:?}", item2.error);
    let p2 = probe_media(&tools, &item2.output_paths[0]).unwrap();
    assert_eq!(p2.width, Some(160));
    assert_eq!(p2.height, Some(120));
    assert!(p2.duration_secs.unwrap_or(0.0) >= 1.8);
}

#[test]
fn e2e_images_and_pdf_suite() {
    let tools = ToolPaths::discover(None, None).unwrap();
    let tmp = TempDir::new().unwrap();
    let img1 = make_test_image(tmp.path(), "one.png", 160, 120, [200, 40, 40]);
    let img2 = make_test_image(tmp.path(), "two.png", 120, 160, [40, 180, 90]);

    let opts = GroupOptions {
        quality: QualityTier::Medium,
        max_width: Some(100),
        ..Default::default()
    };

    let cancel = CancellationToken::new();
    for (fmt, ext) in [("jpeg", "jpg"), ("png", "png"), ("webp", "webp"), ("avif", "avif")] {
        let out = tmp.path().join(format!("out.{ext}"));
        convert_image(&tools, &img1, &out, fmt, &opts, &ItemOverrides::default(), &cancel)
            .unwrap_or_else(|e| panic!("image -> {fmt} failed: {e}"));
        assert!(out.is_file() && std::fs::metadata(&out).unwrap().len() > 100);
    }

    let pdf1 = tmp.path().join("album1.pdf");
    let pdf2 = tmp.path().join("album2.pdf");
    images_to_pdf(
        &tools,
        &[img1.clone(), img2.clone()],
        &pdf1,
        &GroupOptions::default(),
        &cancel,
    )
    .unwrap();
    images_to_pdf(&tools, &[img1], &pdf2, &GroupOptions::default(), &cancel).unwrap();
    assert_eq!(probe_media(&tools, &pdf1).unwrap().page_count, Some(2));

    let merged = tmp.path().join("merged.pdf");
    merge_pdfs(&[pdf1, pdf2], &merged, &cancel).unwrap();
    assert_eq!(probe_media(&tools, &merged).unwrap().page_count, Some(3));

    let png_dir = tmp.path().join("pdf_pngs");
    let rendered_png =
        pdf_to_images(&tools, &merged, &png_dir, "png", 96, QualityTier::Medium, false, &cancel)
            .unwrap();
    assert_eq!(rendered_png.len(), 3);
    for p in &rendered_png {
        let (w, h) = image::image_dimensions(p).unwrap();
        assert!(w > 0 && h > 0);
    }

    let jpg_dir = tmp.path().join("pdf_jpgs");
    let rendered_jpg =
        pdf_to_images(&tools, &merged, &jpg_dir, "jpeg", 96, QualityTier::High, false, &cancel)
            .unwrap();
    assert_eq!(rendered_jpg.len(), 3);
}

#[test]
fn e2e_tools_modules_and_lofty_metadata() {
    let tools = ToolPaths::discover(None, None).unwrap();
    let hw = probe_capabilities(&tools);
    let tmp = TempDir::new().unwrap();

    let video = make_test_video(&tools, tmp.path(), "src.mp4", "160x120", 1.5);
    let audio = make_test_audio(&tools, tmp.path(), "track.mp3", 1.5);
    let cover = make_test_image(tmp.path(), "cover.png", 160, 120, [30, 90, 200]);

    let fast_out = tmp.path().join("fast.mp4");
    media_tools::mp4_faststart(&tools, &video, &fast_out).unwrap();
    assert!(fast_out.is_file());

    let av_out = tmp.path().join("audio_video.mp4");
    media_tools::audio_image_to_video(&tools, &hw, &cover, &audio, &av_out, QualityTier::Medium, true)
        .unwrap();
    let av_info = probe_media(&tools, &av_out).unwrap();
    assert_eq!(av_info.video_tracks.len(), 1);
    assert_eq!(av_info.audio_tracks.len(), 1);

    let frames_dir = tmp.path().join("frames");
    let frames = media_tools::video_to_images(&tools, &video, &frames_dir, 2.0, "png").unwrap();
    assert!(frames.len() >= 2, "expected >=2 frames, got {}", frames.len());

    let track_out = tmp.path().join("audio_only.m4a");
    media_tools::export_track(&tools, &video, 1, &track_out).unwrap();
    let tr_info = probe_media(&tools, &track_out).unwrap();
    assert!(tr_info.video_tracks.is_empty());
    assert_eq!(tr_info.audio_tracks.len(), 1);

    let updated = media_tools::write_metadata(
        &tools,
        &audio,
        &media_tools::MetadataUpdate {
            title: Some("TranscodePilot Demo".into()),
            artist: Some("PilotFoundry".into()),
            album: Some("Test Suite".into()),
            year: Some(2026),
            genre: Some("Electronic".into()),
            track: Some(3),
            comment: Some("Verified with lofty".into()),
        },
    )
    .unwrap();
    assert_eq!(updated.backend, "lofty");
    assert_eq!(updated.title.as_deref(), Some("TranscodePilot Demo"));
    assert_eq!(updated.artist.as_deref(), Some("PilotFoundry"));
    assert_eq!(updated.year, Some(2026));
    assert_eq!(updated.track, Some(3));

    let m4a_meta = media_tools::write_metadata(
        &tools,
        &track_out,
        &media_tools::MetadataUpdate {
            title: Some("Extracted Track".into()),
            artist: Some("Rust Core".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(m4a_meta.backend, "lofty");
    assert_eq!(m4a_meta.title.as_deref(), Some("Extracted Track"));
}

#[tokio::test]
async fn e2e_cancellation_cleanup_and_error_handling() {
    let tools = ToolPaths::discover(None, None).unwrap();
    let hw = probe_capabilities(&tools);
    let tmp = TempDir::new().unwrap();

    let slow_out = tmp.path().join("cancelled.mp4");
    let cancel = CancellationToken::new();
    let cancel_trigger = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(120)).await;
        cancel_trigger.cancel();
    });
    let slow_plan = transcodepilot_core::planner::FfmpegPlan {
        primary_args: vec![
            "-hide_banner".into(),
            "-y".into(),
            "-f".into(),
            "lavfi".into(),
            "-i".into(),
            "testsrc2=size=1280x720:rate=30:duration=60".into(),
            "-c:v".into(),
            "libx264".into(),
            "-preset".into(),
            "slow".into(),
            slow_out.to_string_lossy().to_string(),
        ],
        fallback_args: None,
        used_hw_accel: false,
        duration_secs: Some(60.0),
        is_remux: false,
        warnings: Vec::new(),
    };
    let err = run_ffmpeg_plan(&tools, &slow_plan, &slow_out, cancel, |_| {})
        .await
        .expect_err("expected cancellation error");
    assert!(matches!(err, transcodepilot_core::CoreError::Cancelled));
    assert!(!slow_out.exists(), "partial output must be cleaned up on cancel");

    let corrupt = tmp.path().join("corrupt.mp4");
    std::fs::write(&corrupt, b"not a valid media file at all").unwrap();
    assert!(probe_media(&tools, &corrupt).is_err());

    let valid = make_test_video(&tools, tmp.path(), "ok.mp4", "160x120", 1.0);
    let mut reg = PresetRegistry::load(Some(tmp.path().join("c2.toml"))).unwrap();
    reg.upsert_custom(Preset {
        id: "bad-preset".into(),
        name: "Bad".into(),
        description: "Triggers ffmpeg error".into(),
        kind: PresetKind::CustomFfmpeg,
        extension: "mp4".into(),
        container: "mp4".into(),
        video_codec: None,
        video_tag: None,
        audio_codec: None,
        faststart: false,
        default_quality: QualityTier::Medium,
        custom_quality: None,
        custom_args: vec!["-c:v".into(), "nonexistent_encoder_xyz".into()],
        builtin: false,
        enabled: true,
        compatible_inputs: vec![MediaKind::Video],
    })
    .unwrap();

    let mgr = ConversionQueueManager::new(
        tools,
        hw,
        reg,
        HistoryStore::new(Some(tmp.path().join("h2.jsonl"))),
        4,
    );
    let groups = mgr.add_files(&[valid], None, true).await.unwrap();
    let gid = groups[0].id.clone();
    mgr.update_group(&gid, None, Some("bad-preset".into()), None)
        .await
        .unwrap();
    let done = mgr.run_queue(Some(&gid)).await.unwrap();
    let item = &done[0].items[0];
    assert_eq!(item.status, JobStatus::Failed);
    assert!(item.error.as_deref().is_some_and(|e| !e.is_empty()));
}

#[tokio::test]
async fn e2e_p0_concurrent_duplicate_filenames_and_double_run_guard() {
    let tools = ToolPaths::discover(None, None).unwrap();
    let hw = probe_capabilities(&tools);
    let tmp = TempDir::new().unwrap();
    let out_dir = tmp.path().join("shared_out");
    std::fs::create_dir_all(&out_dir).unwrap();

    // Four distinct folders with identical source filename `same.png`
    let mut inputs = Vec::new();
    for i in 0..4u8 {
        let sub = tmp.path().join(format!("d{i}"));
        std::fs::create_dir_all(&sub).unwrap();
        inputs.push(make_test_image(&sub, "same.png", 64, 64, [40 * i, 120, 200]));
    }

    let reg = PresetRegistry::load(Some(tmp.path().join("p.toml"))).unwrap();
    let history_path = tmp.path().join("hist.jsonl");
    let mgr = ConversionQueueManager::new(
        tools,
        hw,
        reg,
        HistoryStore::new(Some(history_path)),
        4,
    );

    let groups = mgr.add_files(&inputs, None, true).await.unwrap();
    let gid = groups[0].id.clone();
    mgr.update_group(
        &gid,
        None,
        Some("img-jpeg".into()),
        Some(GroupOptions {
            destination: OutputDestination::Directory(out_dir.clone()),
            ..Default::default()
        }),
    )
    .await
    .unwrap();

    // Concurrent double `run_queue` must not schedule any item twice.
    let (r1, r2) = tokio::join!(mgr.run_queue(Some(&gid)), mgr.run_queue(Some(&gid)));
    let final_groups = r1.unwrap();
    r2.unwrap();

    let items = &final_groups.iter().find(|g| g.id == gid).unwrap().items;
    assert_eq!(items.len(), 4);
    let mut produced: Vec<String> = items
        .iter()
        .map(|it| {
            assert_eq!(it.status, JobStatus::Completed, "err={:?}", it.error);
            it.output_paths[0]
                .file_name()
                .unwrap()
                .to_string_lossy()
                .to_string()
        })
        .collect();
    produced.sort();
    assert_eq!(
        produced,
        vec!["same-1.jpg", "same-2.jpg", "same-3.jpg", "same.jpg"]
    );

    // Zero leftover `.tp-tmp-*` files in destination
    let leftovers: Vec<_> = std::fs::read_dir(&out_dir)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(".tp-tmp-"))
        .collect();
    assert!(leftovers.is_empty(), "leftover temp files: {leftovers:?}");

    // History has exactly 4 entries (proving double run_queue never ran any item twice)
    let hist = mgr.history().list(20).unwrap();
    assert_eq!(hist.len(), 4);
    assert_eq!(mgr.active_job_count(), 0);
}

#[test]
fn unit_p0_protocol_whitelist_timeout_cancellation_and_stale_cleanup() {
    use std::time::Duration;
    use transcodepilot_core::publish::cleanup_stale_temp_files_in;
    use transcodepilot_core::runner::{run_command_bounded, FFMPEG_INPUT_HARDENING};

    let tools = ToolPaths::discover(None, None).unwrap();
    let tmp = TempDir::new().unwrap();

    // 1. Protocol whitelist blocks network URLs in ffprobe
    let mut probe_args: Vec<String> = FFMPEG_INPUT_HARDENING
        .iter()
        .map(|s| s.to_string())
        .collect();
    probe_args.extend(["-v".into(), "error".into(), "http://127.0.0.1:1/nope.mp4".into()]);
    let out = run_command_bounded(&tools.ffprobe, &probe_args, Duration::from_secs(5), None)
        .expect("ffprobe executes");
    assert!(!out.status.success(), "http:// input must be rejected by protocol whitelist");
    let stderr = String::from_utf8_lossy(&out.stderr).to_ascii_lowercase();
    assert!(
        stderr.contains("whitelist") || stderr.contains("protocol") || stderr.contains("invalid"),
        "expected protocol whitelist error, got: {stderr}"
    );

    // 2. Bounded command timeout terminates hanging child processes cleanly
    let err = run_command_bounded(
        Path::new("/bin/sleep"),
        &["5".to_string()],
        Duration::from_millis(120),
        None,
    )
    .expect_err("sleep must time out");
    assert!(matches!(err, transcodepilot_core::CoreError::Timeout { .. }));

    // 3. CancellationToken cancels SVG & PDF conversions cleanly without partial outputs
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    let svg_in = fixtures_dir().join("SVGEffects/transparency.svg");
    let svg_out = tmp.path().join("never.png");
    let svg_err = convert_image(
        &tools,
        &svg_in,
        &svg_out,
        "png",
        &GroupOptions::default(),
        &ItemOverrides::default(),
        &cancelled,
    )
    .expect_err("cancelled SVG must fail with Cancelled");
    assert!(matches!(svg_err, transcodepilot_core::CoreError::Cancelled));
    assert!(!svg_out.exists());

    let img = make_test_image(tmp.path(), "p.png", 64, 64, [10, 20, 30]);
    let pdf = tmp.path().join("doc.pdf");
    images_to_pdf(&tools, &[img], &pdf, &GroupOptions::default(), &CancellationToken::new()).unwrap();
    let pdf_out_dir = tmp.path().join("pdf_cancel");
    let pdf_err = pdf_to_images(
        &tools,
        &pdf,
        &pdf_out_dir,
        "png",
        96,
        QualityTier::Medium,
        false,
        &cancelled,
    )
    .expect_err("cancelled PDF render must return Cancelled");
    assert!(matches!(pdf_err, transcodepilot_core::CoreError::Cancelled));

    // 4. Stale temp file cleanup removes old tp_* markers inside an isolated temp dir
    let stale_dir = tmp.path().join("stale_scope");
    std::fs::create_dir_all(&stale_dir).unwrap();
    let marker = stale_dir.join(format!("tp_test_stale_{}", uuid::Uuid::new_v4()));
    let keep = stale_dir.join("unrelated.txt");
    std::fs::write(&marker, b"stale").unwrap();
    std::fs::write(&keep, b"keep").unwrap();
    let removed = cleanup_stale_temp_files_in(&stale_dir, Duration::ZERO);
    assert_eq!(removed, 1);
    assert!(!marker.exists());
    assert!(keep.exists());
}

fn inject_exif_orientation_6(jpeg_bytes: &[u8]) -> Vec<u8> {
    assert!(jpeg_bytes.len() > 2 && jpeg_bytes[0] == 0xFF && jpeg_bytes[1] == 0xD8);
    // Minimal Big-Endian EXIF APP1 segment setting IFD0 Orientation (0x0112) = 6 (90° CW)
    let mut payload: Vec<u8> = Vec::new();
    payload.extend_from_slice(b"Exif\0\0");
    payload.extend_from_slice(b"MM"); // Big-endian TIFF
    payload.extend_from_slice(&42u16.to_be_bytes());
    payload.extend_from_slice(&8u32.to_be_bytes()); // IFD0 offset = 8
    payload.extend_from_slice(&1u16.to_be_bytes()); // 1 entry
    payload.extend_from_slice(&0x0112u16.to_be_bytes()); // Tag: Orientation
    payload.extend_from_slice(&3u16.to_be_bytes()); // Type: SHORT
    payload.extend_from_slice(&1u32.to_be_bytes()); // Count: 1
    payload.extend_from_slice(&6u16.to_be_bytes()); // Value: 6 (Rotate 90 CW)
    payload.extend_from_slice(&0u16.to_be_bytes()); // Padding
    payload.extend_from_slice(&0u32.to_be_bytes()); // Next IFD offset = 0

    let seg_len = (payload.len() + 2) as u16;
    let mut out = Vec::with_capacity(jpeg_bytes.len() + payload.len() + 4);
    out.extend_from_slice(&[0xFF, 0xD8, 0xFF, 0xE1]);
    out.extend_from_slice(&seg_len.to_be_bytes());
    out.extend_from_slice(&payload);
    out.extend_from_slice(&jpeg_bytes[2..]);
    out
}

#[test]
fn unit_p1_exif_orientation_and_80mp_memory_guard() {
    let tools = ToolPaths::discover(None, None).unwrap();
    let tmp = TempDir::new().unwrap();
    let cancel = CancellationToken::new();

    // 1. Create an 80x40 landscape JPEG, tag it with EXIF Orientation 6 (90° CW),
    //    and verify convert_image auto-rotates it upright to 40x80.
    let raw_jpg = tmp.path().join("raw.jpg");
    let img = image::RgbImage::from_fn(80, 40, |x, y| image::Rgb([(x * 3) as u8, (y * 5) as u8, 120]));
    img.save(&raw_jpg).unwrap();
    let exif_jpg = tmp.path().join("rotated.jpg");
    let with_exif = inject_exif_orientation_6(&std::fs::read(&raw_jpg).unwrap());
    std::fs::write(&exif_jpg, with_exif).unwrap();

    let out_png = tmp.path().join("upright.png");
    convert_image(
        &tools,
        &exif_jpg,
        &out_png,
        "png",
        &GroupOptions::default(),
        &ItemOverrides::default(),
        &cancel,
    )
    .unwrap();
    assert_eq!(image::image_dimensions(&out_png).unwrap(), (40, 80));

    // 2. Minimal forged PNG declaring 10000x9000 (90 MP > 80 MP limit) must be rejected before pixel allocation.
    let push_png_chunk = |buf: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]| {
        buf.extend_from_slice(&(data.len() as u32).to_be_bytes());
        buf.extend_from_slice(tag);
        buf.extend_from_slice(data);
        let mut crc: u32 = 0xFFFF_FFFF;
        for &b in tag.iter().chain(data.iter()) {
            crc ^= b as u32;
            for _ in 0..8 {
                crc = if (crc & 1) != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
            }
        }
        buf.extend_from_slice(&(!crc).to_be_bytes());
    };
    let mut huge_png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&10_000u32.to_be_bytes());
    ihdr.extend_from_slice(&9_000u32.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    push_png_chunk(&mut huge_png, b"IHDR", &ihdr);
    push_png_chunk(&mut huge_png, b"IDAT", &[]);
    push_png_chunk(&mut huge_png, b"IEND", &[]);
    let huge_path = tmp.path().join("huge.png");
    std::fs::write(&huge_path, huge_png).unwrap();

    let err = convert_image(
        &tools,
        &huge_path,
        &tmp.path().join("huge_out.jpg"),
        "jpeg",
        &GroupOptions::default(),
        &ItemOverrides::default(),
        &cancel,
    )
    .expect_err("90 MP raster input must be rejected");
    assert!(
        err.to_string().contains("80 megapixel"),
        "unexpected error: {err}"
    );
}

#[tokio::test]
async fn e2e_p1_reconvert_settings_safe_metadata_and_quoted_args() {
    use transcodepilot_core::{split_shell_args, AppSettings};

    // 1. Shell-quoted custom FFmpeg arg parser
    let parsed = split_shell_args(r#"-vf "drawtext=text='hello world':x=10" -c:v libx264"#).unwrap();
    assert_eq!(
        parsed,
        vec!["-vf", "drawtext=text='hello world':x=10", "-c:v", "libx264"]
    );
    assert!(split_shell_args(r#"-vf "unterminated"#).is_err());

    // 2. AppSettings TOML persistence round-trip
    let tmp = TempDir::new().unwrap();
    let cfg_path = tmp.path().join("settings.toml");
    let cfg = AppSettings {
        max_concurrency: 6,
        default_output_dir: Some(tmp.path().to_path_buf()),
        ffmpeg_path: None,
        ffprobe_path: None,
        rsvg_convert_path: None,
    };
    cfg.save(Some(&cfg_path)).unwrap();
    let loaded = AppSettings::load(Some(&cfg_path)).unwrap();
    assert_eq!(loaded, cfg);

    // 3. Metadata safe-copy default vs explicit in-place overwrite
    let tools = ToolPaths::discover(None, None).unwrap();
    let audio = make_test_audio(&tools, tmp.path(), "orig.mp3", 1.0);
    let orig_bytes = std::fs::read(&audio).unwrap();

    let copy_meta = media_tools::write_metadata(
        &tools,
        &audio,
        &media_tools::MetadataUpdate {
            title: Some("Copy Title".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_ne!(copy_meta.path, audio, "default metadata edit must save a copy");
    assert_eq!(copy_meta.title.as_deref(), Some("Copy Title"));
    assert_eq!(std::fs::read(&audio).unwrap(), orig_bytes, "source file must remain untouched");

    let inplace_meta = media_tools::write_metadata_with_mode(
        &tools,
        &audio,
        &media_tools::MetadataUpdate {
            title: Some("InPlace Title".into()),
            ..Default::default()
        },
        true,
    )
    .unwrap();
    assert_eq!(inplace_meta.path, audio);
    assert_eq!(inplace_meta.title.as_deref(), Some("InPlace Title"));

    // 4. Per-item & per-group reconvert produces non-overwriting -1 output
    let hw = probe_capabilities(&tools);
    let reg = PresetRegistry::load(Some(tmp.path().join("cp.toml"))).unwrap();
    let mgr = ConversionQueueManager::new(
        tools,
        hw,
        reg,
        HistoryStore::new(Some(tmp.path().join("h.jsonl"))),
        4,
    );
    let pic = make_test_image(tmp.path(), "pic.png", 64, 64, [90, 140, 210]);
    let groups = mgr.add_files(&[pic], None, true).await.unwrap();
    let gid = groups[0].id.clone();
    let iid = groups[0].items[0].id.clone();
    mgr.update_group(&gid, None, Some("img-jpeg".into()), None).await.unwrap();

    let run1 = mgr.run_queue(Some(&gid)).await.unwrap();
    let out1 = run1[0].items[0].output_paths[0].clone();
    assert_eq!(out1.file_name().unwrap(), "pic.jpg");

    mgr.reset_item(&gid, &iid).await.unwrap();
    let run2 = mgr.run_queue(Some(&gid)).await.unwrap();
    let out2 = run2[0].items[0].output_paths[0].clone();
    assert_eq!(out2.file_name().unwrap(), "pic-1.jpg");
    assert!(out1.is_file() && out2.is_file());
}
