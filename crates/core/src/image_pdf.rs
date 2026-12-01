use crate::error::{CoreError, Result};
use crate::hw::ToolPaths;
use crate::job::{CropRect, Flip, GroupOptions, ItemOverrides, OutputDestination, Rotate};
use crate::preset::QualityTier;
use crate::publish::OutputReservation;
use crate::runner::{run_command_bounded, FFMPEG_INPUT_HARDENING, TIMEOUT_ENCODE};
use image::codecs::jpeg::JpegEncoder;
use image::metadata::Orientation;
use image::{DynamicImage, GenericImageView, ImageDecoder, ImageFormat, ImageReader, Rgba, RgbaImage};
use lopdf::{dictionary, Document, Object, ObjectId, Stream};
use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;

/// Maximum decoded input raster pixel budget (80 MP) before rejecting to prevent OOM.
pub const MAX_INPUT_PIXELS: u64 = 80_000_000;
/// Maximum output raster pixel budget (40 MP) and single-axis bound (16,384 px).
pub const MAX_OUTPUT_PIXELS: u64 = 40_000_000;
pub const MAX_OUTPUT_DIMENSION: u32 = 16_384;

fn validate_input_dimensions(w: u32, h: u32) -> Result<()> {
    if w == 0 || h == 0 {
        return Err(CoreError::Image("image has zero width or height".into()));
    }
    if (w as u64).saturating_mul(h as u64) > MAX_INPUT_PIXELS {
        return Err(CoreError::Image(format!(
            "image dimensions {w}x{h} exceed the 80 megapixel input limit"
        )));
    }
    Ok(())
}

fn validate_output_dimensions(img: &DynamicImage) -> Result<()> {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return Err(CoreError::Image("output image has zero width or height".into()));
    }
    if w > MAX_OUTPUT_DIMENSION
        || h > MAX_OUTPUT_DIMENSION
        || (w as u64).saturating_mul(h as u64) > MAX_OUTPUT_PIXELS
    {
        return Err(CoreError::Image(format!(
            "output image {w}x{h} exceeds the 40 megapixel or 16,384 px limit"
        )));
    }
    Ok(())
}

fn check_cancel(cancel: &CancellationToken) -> Result<()> {
    if cancel.is_cancelled() {
        Err(CoreError::Cancelled)
    } else {
        Ok(())
    }
}

/// Composite transparent pixels onto an opaque white canvas (standard for JPEG and explicit white background).
pub fn flatten_white_background(img: &DynamicImage) -> image::RgbImage {
    let rgba: RgbaImage = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let mut rgb = image::RgbImage::new(w, h);
    for (x, y, px) in rgba.enumerate_pixels() {
        let Rgba([r, g, b, a]) = *px;
        let alpha = a as u16;
        let inv = 255 - alpha;
        let out_r = ((r as u16 * alpha + 255 * inv + 127) / 255) as u8;
        let out_g = ((g as u16 * alpha + 255 * inv + 127) / 255) as u8;
        let out_b = ((b as u16 * alpha + 255 * inv + 127) / 255) as u8;
        rgb.put_pixel(x, y, image::Rgb([out_r, out_g, out_b]));
    }
    rgb
}

fn is_svg_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("svg"))
}

/// Load any supported image (SVG via safety-validated `rsvg-convert`, raster via `image` crate
/// with EXIF orientation auto-apply and 80 MP guard, plus hardened ffmpeg/sips fallback for HEIC/AVIF).
pub fn load_image(
    tools: &ToolPaths,
    path: &Path,
    opts: &GroupOptions,
    cancel: &CancellationToken,
) -> Result<DynamicImage> {
    check_cancel(cancel)?;
    if is_svg_path(path) {
        return crate::svg::render_svg_to_image(tools, path, opts.max_width, opts.svg_scale, cancel);
    }
    if let Ok(reader) = ImageReader::open(path) {
        if let Ok(guessed) = reader.with_guessed_format() {
            if let Ok((w, h)) = guessed.into_dimensions() {
                validate_input_dimensions(w, h)?;
            }
        }
    }
    if let Ok(reader) = ImageReader::open(path) {
        if let Ok(guessed) = reader.with_guessed_format() {
            if let Ok(mut decoder) = guessed.into_decoder() {
                let (w, h) = decoder.dimensions();
                validate_input_dimensions(w, h)?;
                check_cancel(cancel)?;
                let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
                let mut img = DynamicImage::from_decoder(decoder)
                    .map_err(|e| CoreError::Image(e.to_string()))?;
                img.apply_orientation(orientation);
                check_cancel(cancel)?;
                return Ok(img);
            }
        }
    }
    // Decode HEIC/AVIF via hardened ffmpeg into PNG in memory.
    let mut ff_args: Vec<String> = vec!["-hide_banner".into(), "-loglevel".into(), "error".into()];
    ff_args.extend(FFMPEG_INPUT_HARDENING.iter().map(|s| (*s).to_string()));
    ff_args.extend([
        "-i".into(),
        path.to_string_lossy().to_string(),
        "-frames:v".into(),
        "1".into(),
        "-f".into(),
        "image2pipe".into(),
        "-vcodec".into(),
        "png".into(),
        "-".into(),
    ]);
    let out = run_command_bounded(&tools.ffmpeg, &ff_args, TIMEOUT_ENCODE, Some(cancel))?;
    if out.status.success() && !out.stdout.is_empty() {
        let img = image::load_from_memory_with_format(&out.stdout, ImageFormat::Png)
            .map_err(|e| CoreError::Image(e.to_string()))?;
        let (w, h) = img.dimensions();
        validate_input_dimensions(w, h)?;
        return Ok(img);
    }
    // macOS sips fallback for HEIC decode if ffmpeg couldn't decode
    if let Some(sips) = &tools.sips {
        let tmp = std::env::temp_dir().join(format!("tp_dec_{}.png", uuid::Uuid::new_v4()));
        let sips_args = vec![
            "-s".into(),
            "format".into(),
            "png".into(),
            path.to_string_lossy().to_string(),
            "--out".into(),
            tmp.to_string_lossy().to_string(),
        ];
        let out = run_command_bounded(sips, &sips_args, TIMEOUT_ENCODE, Some(cancel));
        let res = match out {
            Ok(o) if o.status.success() => {
                let img = image::open(&tmp).map_err(|e| CoreError::Image(e.to_string()))?;
                let (w, h) = img.dimensions();
                validate_input_dimensions(w, h)?;
                Ok(img)
            }
            Err(e) => Err(e),
            _ => Err(CoreError::Image(format!("failed to decode image: {}", path.display()))),
        };
        let _ = std::fs::remove_file(&tmp);
        return res;
    }
    Err(CoreError::Image(format!(
        "failed to decode image: {}",
        path.display()
    )))
}

pub fn apply_image_transforms(
    mut img: DynamicImage,
    opts: &GroupOptions,
    crop: Option<CropRect>,
    skip_resize: bool,
) -> DynamicImage {
    if let Some(c) = crop {
        let (iw, ih) = img.dimensions();
        let x = c.x.min(iw.saturating_sub(1));
        let y = c.y.min(ih.saturating_sub(1));
        let w = c.width.min(iw.saturating_sub(x)).max(1);
        let h = c.height.min(ih.saturating_sub(y)).max(1);
        img = img.crop_imm(x, y, w, h);
    }

    if !skip_resize && (opts.max_width.is_some() || opts.max_height.is_some()) {
        let (iw, ih) = img.dimensions();
        let mw = opts.max_width.unwrap_or(iw);
        let mh = opts.max_height.unwrap_or(ih);
        if iw > mw || ih > mh {
            img = img.resize(mw, mh, image::imageops::FilterType::Lanczos3);
        }
    }

    img = match opts.rotate {
        Rotate::None => img,
        Rotate::Cw90 => img.rotate90(),
        Rotate::Cw180 => img.rotate180(),
        Rotate::Ccw90 => img.rotate270(),
    };

    img = match opts.flip {
        Flip::None => img,
        Flip::Horizontal => img.fliph(),
        Flip::Vertical => img.flipv(),
    };

    if opts.white_background {
        img = DynamicImage::ImageRgb8(flatten_white_background(&img));
    }

    img
}

fn quality_to_percent(q: QualityTier) -> u8 {
    match q {
        QualityTier::Low => 60,
        QualityTier::Medium => 82,
        QualityTier::High => 92,
        QualityTier::Ultra => 98,
        _ => 85,
    }
}

/// Convert a single image (including static SVG) to JPEG, PNG, WebP, HEIC, or AVIF.
pub fn convert_image(
    tools: &ToolPaths,
    input: &Path,
    output: &Path,
    target_format: &str,
    opts: &GroupOptions,
    overrides: &ItemOverrides,
    cancel: &CancellationToken,
) -> Result<()> {
    check_cancel(cancel)?;
    let from_svg = is_svg_path(input);
    let img = load_image(tools, input, opts, cancel)?;
    check_cancel(cancel)?;
    let skip_resize = from_svg && opts.max_height.is_none();
    let img = apply_image_transforms(img, opts, overrides.crop, skip_resize);
    validate_output_dimensions(&img)?;
    check_cancel(cancel)?;
    let q = quality_to_percent(opts.quality);

    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent)?;
    }

    match target_format.to_ascii_lowercase().as_str() {
        "jpeg" | "jpg" => {
            let rgb = flatten_white_background(&img);
            check_cancel(cancel)?;
            let mut file = std::fs::File::create(output)?;
            let mut enc = JpegEncoder::new_with_quality(&mut file, q);
            enc.encode_image(&rgb)
                .map_err(|e| CoreError::Image(e.to_string()))?;
            Ok(())
        }
        "png" => img
            .save_with_format(output, ImageFormat::Png)
            .map_err(|e| CoreError::Image(e.to_string())),
        "webp" => {
            let rgba = img.to_rgba8();
            let mut out_bytes = Vec::new();
            image_webp::WebPEncoder::new(&mut out_bytes)
                .encode(
                    rgba.as_raw(),
                    rgba.width(),
                    rgba.height(),
                    image_webp::ColorType::Rgba8,
                )
                .map_err(|e| CoreError::Image(format!("webp encode failed: {e:?}")))?;
            check_cancel(cancel)?;
            std::fs::write(output, out_bytes)?;
            Ok(())
        }
        "avif" => encode_avif_via_ffmpeg(tools, &img, output, opts.quality, cancel),
        "heic" | "heif" => encode_heic(tools, &img, output, q, cancel),
        other => Err(CoreError::Unsupported(format!(
            "unsupported target image format: {other}"
        ))),
    }
}

fn encode_avif_via_ffmpeg(
    tools: &ToolPaths,
    img: &DynamicImage,
    output: &Path,
    quality: QualityTier,
    cancel: &CancellationToken,
) -> Result<()> {
    check_cancel(cancel)?;
    let tmp_png = std::env::temp_dir().join(format!("tp_avif_{}.png", uuid::Uuid::new_v4()));
    img.save_with_format(&tmp_png, ImageFormat::Png)
        .map_err(|e| CoreError::Image(e.to_string()))?;

    let crf = match quality {
        QualityTier::Low => "42",
        QualityTier::Medium => "32",
        QualityTier::High => "24",
        QualityTier::Ultra => "16",
        _ => "30",
    };

    let mut args: Vec<String> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-y".into(),
    ];
    args.extend(FFMPEG_INPUT_HARDENING.iter().map(|s| (*s).to_string()));
    args.extend([
        "-i".into(),
        tmp_png.to_string_lossy().to_string(),
        "-frames:v".into(),
        "1".into(),
        "-vf".into(),
        "scale=trunc(iw/2)*2:trunc(ih/2)*2".into(),
        "-c:v".into(),
        "libsvtav1".into(),
        "-pix_fmt".into(),
        "yuv420p".into(),
        "-crf".into(),
        crf.into(),
        "-f".into(),
        "avif".into(),
        output.to_string_lossy().to_string(),
    ]);

    let res = run_command_bounded(&tools.ffmpeg, &args, TIMEOUT_ENCODE, Some(cancel));
    let _ = std::fs::remove_file(&tmp_png);
    let out = res?;
    if out.status.success() {
        Ok(())
    } else {
        let _ = std::fs::remove_file(output);
        Err(CoreError::EncodeFailed {
            code: out.status.code(),
            detail: String::from_utf8_lossy(&out.stderr).trim().to_string(),
        })
    }
}

fn encode_heic(
    tools: &ToolPaths,
    img: &DynamicImage,
    output: &Path,
    quality: u8,
    cancel: &CancellationToken,
) -> Result<()> {
    check_cancel(cancel)?;
    let tmp_png = std::env::temp_dir().join(format!("tp_heic_{}.png", uuid::Uuid::new_v4()));
    img.save_with_format(&tmp_png, ImageFormat::Png)
        .map_err(|e| CoreError::Image(e.to_string()))?;

    if let Some(sips) = &tools.sips {
        let args = vec![
            "-s".into(),
            "format".into(),
            "heic".into(),
            "-s".into(),
            "formatOptions".into(),
            quality.to_string(),
            tmp_png.to_string_lossy().to_string(),
            "--out".into(),
            output.to_string_lossy().to_string(),
        ];
        let res = run_command_bounded(sips, &args, TIMEOUT_ENCODE, Some(cancel));
        let _ = std::fs::remove_file(&tmp_png);
        let out = res?;
        if out.status.success() && output.is_file() {
            return Ok(());
        }
        let _ = std::fs::remove_file(output);
        return Err(CoreError::EncodeFailed {
            code: out.status.code(),
            detail: format!(
                "sips HEIC encode failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ),
        });
    }

    let _ = std::fs::remove_file(&tmp_png);
    Err(CoreError::Unsupported(
        "HEIC encoding requires macOS `sips`".into(),
    ))
}

/// Pure-Rust animated WebP encoder fallback (extracts frames via hardened ffmpeg -> VP8L -> RIFF ANIM muxer).
pub fn video_to_animated_webp_pure_rust(
    tools: &ToolPaths,
    input: &Path,
    output: &Path,
    opts: &GroupOptions,
    overrides: &ItemOverrides,
    cancel: &CancellationToken,
) -> Result<()> {
    check_cancel(cancel)?;
    let tmp_dir = std::env::temp_dir().join(format!("tp_awebp_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&tmp_dir)?;

    let fps: u32 = match opts.quality {
        QualityTier::Low => 8,
        QualityTier::Medium => 12,
        QualityTier::High => 15,
        QualityTier::Ultra => 20,
        _ => 12,
    };
    let frame_delay_ms = (1000 / fps).max(20);

    let mut args = vec!["-hide_banner".into(), "-loglevel".into(), "error".into()];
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
    args.extend(FFMPEG_INPUT_HARDENING.iter().map(|s| (*s).to_string()));
    args.extend(["-i".into(), input.to_string_lossy().to_string()]);
    let mut filters = crate::planner::build_video_filters(opts, overrides, None, false);
    if opts.max_width.is_none() && opts.max_height.is_none() {
        filters.push("scale='min(640,iw)':-1".into());
    }
    filters.insert(0, format!("fps={fps}"));
    args.extend([
        "-vf".into(),
        filters.join(","),
        tmp_dir.join("frame_%05d.png").to_string_lossy().to_string(),
    ]);

    let st = match run_command_bounded(&tools.ffmpeg, &args, TIMEOUT_ENCODE, Some(cancel)) {
        Ok(o) => o,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&tmp_dir);
            return Err(e);
        }
    };
    if !st.status.success() {
        let _ = std::fs::remove_dir_all(&tmp_dir);
        return Err(CoreError::EncodeFailed {
            code: st.status.code(),
            detail: String::from_utf8_lossy(&st.stderr).trim().to_string(),
        });
    }

    let mut frames: Vec<PathBuf> = std::fs::read_dir(&tmp_dir)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "png"))
        .collect();
    frames.sort();

    if frames.is_empty() {
        let _ = std::fs::remove_dir_all(&tmp_dir);
        return Err(CoreError::EncodeFailed {
            code: None,
            detail: "no frames extracted for animated WebP".into(),
        });
    }

    let res = mux_png_frames_to_animated_webp(&frames, frame_delay_ms, output, cancel);
    let _ = std::fs::remove_dir_all(&tmp_dir);
    res
}

fn write_u24_le(buf: &mut Vec<u8>, v: u32) {
    buf.push((v & 0xff) as u8);
    buf.push(((v >> 8) & 0xff) as u8);
    buf.push(((v >> 16) & 0xff) as u8);
}

fn push_riff_chunk(buf: &mut Vec<u8>, fourcc: &[u8; 4], payload: &[u8]) {
    buf.extend_from_slice(fourcc);
    buf.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    buf.extend_from_slice(payload);
    if payload.len() % 2 == 1 {
        buf.push(0);
    }
}

pub fn mux_png_frames_to_animated_webp(
    frame_paths: &[PathBuf],
    delay_ms: u32,
    output: &Path,
    cancel: &CancellationToken,
) -> Result<()> {
    check_cancel(cancel)?;
    let first = image::open(&frame_paths[0])
        .map_err(|e| CoreError::Image(e.to_string()))?
        .to_rgba8();
    let canvas_w = first.width();
    let canvas_h = first.height();

    let mut body = Vec::new();
    body.extend_from_slice(b"WEBP");

    let mut vp8x = Vec::with_capacity(10);
    vp8x.push(0x12);
    vp8x.extend_from_slice(&[0, 0, 0]);
    write_u24_le(&mut vp8x, canvas_w - 1);
    write_u24_le(&mut vp8x, canvas_h - 1);
    push_riff_chunk(&mut body, b"VP8X", &vp8x);

    let anim = [0u8, 0, 0, 0, 0, 0];
    push_riff_chunk(&mut body, b"ANIM", &anim);

    for (idx, fp) in frame_paths.iter().enumerate() {
        check_cancel(cancel)?;
        let rgba = if idx == 0 {
            first.clone()
        } else {
            let im = image::open(fp).map_err(|e| CoreError::Image(e.to_string()))?;
            if im.width() != canvas_w || im.height() != canvas_h {
                im.resize_exact(canvas_w, canvas_h, image::imageops::FilterType::Triangle)
                    .to_rgba8()
            } else {
                im.to_rgba8()
            }
        };

        let mut single_webp = Vec::new();
        image_webp::WebPEncoder::new(&mut single_webp)
            .encode(
                rgba.as_raw(),
                canvas_w,
                canvas_h,
                image_webp::ColorType::Rgba8,
            )
            .map_err(|e| CoreError::Image(format!("webp frame encode failed: {e:?}")))?;

        if single_webp.len() <= 12 || &single_webp[0..4] != b"RIFF" {
            return Err(CoreError::Image("unexpected single-frame WebP layout".into()));
        }
        let vp8l_chunk = &single_webp[12..];

        let mut anmf = Vec::with_capacity(16 + vp8l_chunk.len());
        write_u24_le(&mut anmf, 0);
        write_u24_le(&mut anmf, 0);
        write_u24_le(&mut anmf, canvas_w - 1);
        write_u24_le(&mut anmf, canvas_h - 1);
        write_u24_le(&mut anmf, delay_ms);
        anmf.push(0x03);
        anmf.extend_from_slice(vp8l_chunk);

        push_riff_chunk(&mut body, b"ANMF", &anmf);
    }

    check_cancel(cancel)?;
    let mut riff = Vec::with_capacity(8 + body.len());
    riff.extend_from_slice(b"RIFF");
    riff.extend_from_slice(&(body.len() as u32).to_le_bytes());
    riff.extend_from_slice(&body);
    std::fs::write(output, riff)?;
    Ok(())
}

/// Assemble one or more images into a multi-page PDF using pure-Rust `lopdf`.
pub fn images_to_pdf(
    tools: &ToolPaths,
    inputs: &[PathBuf],
    output: &Path,
    opts: &GroupOptions,
    cancel: &CancellationToken,
) -> Result<()> {
    check_cancel(cancel)?;
    if inputs.is_empty() {
        return Err(CoreError::Pdf("no input images provided".into()));
    }
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let mut page_ids = Vec::new();
    let q = quality_to_percent(opts.quality);

    for (i, path) in inputs.iter().enumerate() {
        check_cancel(cancel)?;
        let from_svg = is_svg_path(path);
        let img = load_image(tools, path, opts, cancel)?;
        let img = apply_image_transforms(img, opts, None, from_svg && opts.max_height.is_none());
        validate_output_dimensions(&img)?;
        let rgb = flatten_white_background(&img);
        let (w, h) = rgb.dimensions();

        let mut jpeg_bytes = Vec::new();
        JpegEncoder::new_with_quality(Cursor::new(&mut jpeg_bytes), q)
            .encode_image(&rgb)
            .map_err(|e| CoreError::Image(e.to_string()))?;

        let img_stream = Stream::new(
            dictionary! {
                "Type" => "XObject",
                "Subtype" => "Image",
                "Width" => w as i64,
                "Height" => h as i64,
                "ColorSpace" => "DeviceRGB",
                "BitsPerComponent" => 8,
                "Filter" => "DCTDecode",
            },
            jpeg_bytes,
        );
        let img_id = doc.add_object(img_stream);
        let img_name = format!("Im{i}");

        let content_bytes = format!("q\n{w} 0 0 {h} 0 0 cm\n/{img_name} Do\nQ\n").into_bytes();
        let content_id = doc.add_object(Stream::new(dictionary! {}, content_bytes));

        let resources = dictionary! {
            "XObject" => dictionary! {
                img_name => img_id,
            },
        };
        let page_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), (w as i64).into(), (h as i64).into()],
            "Resources" => resources,
            "Contents" => content_id,
        });
        page_ids.push(Object::Reference(page_id));
    }

    check_cancel(cancel)?;
    let pages = dictionary! {
        "Type" => "Pages",
        "Kids" => page_ids.clone(),
        "Count" => page_ids.len() as i64,
    };
    doc.objects.insert(pages_id, Object::Dictionary(pages));
    let catalog_id = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
    });
    doc.trailer.set("Root", catalog_id);
    doc.compress();

    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent)?;
    }
    doc.save(output).map_err(|e| CoreError::Pdf(e.to_string()))?;
    Ok(())
}

/// Merge multiple PDF files into a single multi-page PDF using pure-Rust `lopdf`.
pub fn merge_pdfs(inputs: &[PathBuf], output: &Path, cancel: &CancellationToken) -> Result<()> {
    check_cancel(cancel)?;
    if inputs.is_empty() {
        return Err(CoreError::Pdf("no input PDFs provided".into()));
    }

    let mut max_id: u32 = 1;
    let mut documents_pages: BTreeMap<ObjectId, Object> = BTreeMap::new();
    let mut documents_objects: BTreeMap<ObjectId, Object> = BTreeMap::new();
    let mut merged = Document::with_version("1.5");

    for path in inputs {
        check_cancel(cancel)?;
        let mut doc = Document::load(path)
            .map_err(|e| CoreError::Pdf(format!("failed to load {}: {e}", path.display())))?;
        doc.renumber_objects_with(max_id);
        max_id = doc.max_id + 1;

        for (_, object_id) in doc.get_pages() {
            if let Ok(obj) = doc.get_object(object_id) {
                documents_pages.insert(object_id, obj.clone());
            }
        }
        documents_objects.extend(doc.objects);
    }

    let mut catalog_object: Option<(ObjectId, Object)> = None;
    let mut pages_object: Option<(ObjectId, Object)> = None;

    for (object_id, object) in documents_objects {
        match object.type_name().unwrap_or(b"") {
            b"Catalog" => {
                if catalog_object.is_none() {
                    catalog_object = Some((object_id, object));
                }
            }
            b"Pages" => {
                if let Ok(dictionary) = object.as_dict() {
                    let mut dictionary = dictionary.clone();
                    if let Some((_, ref existing)) = pages_object {
                        if let Ok(old_dict) = existing.as_dict() {
                            dictionary.extend(old_dict);
                        }
                    }
                    pages_object = Some((
                        pages_object.as_ref().map(|(id, _)| *id).unwrap_or(object_id),
                        Object::Dictionary(dictionary),
                    ));
                }
            }
            b"Page" | b"Outlines" | b"Outline" => {}
            _ => {
                merged.objects.insert(object_id, object);
            }
        }
    }

    let Some((pages_id, pages_obj)) = pages_object else {
        return Err(CoreError::Pdf("no Pages root found in input PDFs".into()));
    };
    let Some((catalog_id, catalog_obj)) = catalog_object else {
        return Err(CoreError::Pdf("no Catalog root found in input PDFs".into()));
    };

    for (page_id, obj) in &documents_pages {
        if let Ok(dict) = obj.as_dict() {
            let mut dict = dict.clone();
            dict.set("Parent", pages_id);
            merged.objects.insert(*page_id, Object::Dictionary(dict));
        }
    }

    if let Ok(dict) = pages_obj.as_dict() {
        let mut dict = dict.clone();
        dict.set("Count", documents_pages.len() as u32);
        dict.set(
            "Kids",
            documents_pages
                .keys()
                .map(|id| Object::Reference(*id))
                .collect::<Vec<_>>(),
        );
        merged.objects.insert(pages_id, Object::Dictionary(dict));
    }

    if let Ok(dict) = catalog_obj.as_dict() {
        let mut dict = dict.clone();
        dict.set("Pages", pages_id);
        dict.remove(b"Outlines");
        merged.objects.insert(catalog_id, Object::Dictionary(dict));
    }

    check_cancel(cancel)?;
    merged.trailer.set("Root", catalog_id);
    merged.max_id = merged.objects.len() as u32;
    merged.renumber_objects();
    merged.adjust_zero_pages();

    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent)?;
    }
    merged
        .save(output)
        .map_err(|e| CoreError::Pdf(e.to_string()))?;
    Ok(())
}

/// Render every page of a PDF to PNG or JPEG images using atomic non-overwriting page publication.
pub fn pdf_to_images(
    tools: &ToolPaths,
    input: &Path,
    output_dir: &Path,
    format: &str,
    dpi: u32,
    quality: QualityTier,
    overwrite: bool,
    cancel: &CancellationToken,
) -> Result<Vec<PathBuf>> {
    check_cancel(cancel)?;
    std::fs::create_dir_all(output_dir)?;
    let dpi = dpi.clamp(72, 600);

    #[cfg(target_os = "macos")]
    {
        let _ = tools;
        return macos_pdf_to_images(input, output_dir, format, dpi, quality, overwrite, cancel);
    }

    #[cfg(not(target_os = "macos"))]
    {
        let Some(pdftoppm) = &tools.pdftoppm else {
            return Err(CoreError::ToolNotFound(
                "pdftoppm (install poppler for PDF-to-image rendering)".into(),
            ));
        };
        let _ = (quality, overwrite);
        let flag = if format.eq_ignore_ascii_case("jpeg") || format.eq_ignore_ascii_case("jpg") {
            "-jpeg"
        } else {
            "-png"
        };
        let stem = input
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("page");
        let prefix = output_dir.join(format!("{stem}_page"));
        let args = vec![
            flag.into(),
            "-r".into(),
            dpi.to_string(),
            input.to_string_lossy().to_string(),
            prefix.to_string_lossy().to_string(),
        ];
        let out = run_command_bounded(pdftoppm, &args, TIMEOUT_ENCODE, Some(cancel))?;
        if !out.status.success() {
            return Err(CoreError::Pdf(
                String::from_utf8_lossy(&out.stderr).trim().to_string(),
            ));
        }
        let mut results: Vec<PathBuf> = std::fs::read_dir(output_dir)?
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with(&format!("{stem}_page")))
            })
            .collect();
        results.sort();
        Ok(results)
    }
}

#[cfg(target_os = "macos")]
fn macos_pdf_to_images(
    input: &Path,
    output_dir: &Path,
    format: &str,
    dpi: u32,
    quality: QualityTier,
    overwrite: bool,
    cancel: &CancellationToken,
) -> Result<Vec<PathBuf>> {
    use std::ffi::c_void;
    use std::os::unix::ffi::OsStrExt;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGPoint {
        x: f64,
        y: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGSize {
        width: f64,
        height: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGRect {
        origin: CGPoint,
        size: CGSize,
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFURLCreateFromFileSystemRepresentation(
            allocator: *const c_void,
            buffer: *const u8,
            buf_len: isize,
            is_directory: bool,
        ) -> *const c_void;
        fn CFRelease(cf: *const c_void);
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGPDFDocumentCreateWithURL(url: *const c_void) -> *const c_void;
        fn CGPDFDocumentGetNumberOfPages(doc: *const c_void) -> usize;
        fn CGPDFDocumentGetPage(doc: *const c_void, page_number: usize) -> *const c_void;
        fn CGPDFPageGetBoxRect(page: *const c_void, box_type: i32) -> CGRect;
        fn CGColorSpaceCreateDeviceRGB() -> *const c_void;
        fn CGBitmapContextCreate(
            data: *mut u8,
            width: usize,
            height: usize,
            bits_per_component: usize,
            bytes_per_row: usize,
            space: *const c_void,
            bitmap_info: u32,
        ) -> *const c_void;
        fn CGContextScaleCTM(ctx: *const c_void, sx: f64, sy: f64);
        fn CGContextTranslateCTM(ctx: *const c_void, tx: f64, ty: f64);
        fn CGContextDrawPDFPage(ctx: *const c_void, page: *const c_void);
    }

    let abs = std::fs::canonicalize(input)?;
    let path_bytes = abs.as_os_str().as_bytes();
    let is_jpeg = format.eq_ignore_ascii_case("jpeg") || format.eq_ignore_ascii_case("jpg");
    let ext = if is_jpeg { "jpg" } else { "png" };
    let scale = (dpi as f64) / 72.0;
    let q = quality_to_percent(quality);
    let dest = OutputDestination::Directory(output_dir.to_path_buf());

    // Safety: all CoreFoundation / CoreGraphics objects are null-checked and released before exit.
    unsafe {
        let url = CFURLCreateFromFileSystemRepresentation(
            std::ptr::null(),
            path_bytes.as_ptr(),
            path_bytes.len() as isize,
            false,
        );
        if url.is_null() {
            return Err(CoreError::Pdf("failed to create CFURL for PDF".into()));
        }
        let doc = CGPDFDocumentCreateWithURL(url);
        CFRelease(url);
        if doc.is_null() {
            return Err(CoreError::Pdf(format!(
                "CoreGraphics could not open PDF: {}",
                input.display()
            )));
        }

        let count = CGPDFDocumentGetNumberOfPages(doc);
        if count == 0 {
            CFRelease(doc);
            return Err(CoreError::Pdf("PDF has 0 pages".into()));
        }

        let color_space = CGColorSpaceCreateDeviceRGB();
        let mut outputs = Vec::with_capacity(count);
        let mut failed: Option<CoreError> = None;

        for page_num in 1..=count {
            if cancel.is_cancelled() {
                failed = Some(CoreError::Cancelled);
                break;
            }
            let page = CGPDFDocumentGetPage(doc, page_num);
            if page.is_null() {
                continue;
            }
            let rect = CGPDFPageGetBoxRect(page, 0);
            let px_w = ((rect.size.width * scale).round() as usize).max(1);
            let px_h = ((rect.size.height * scale).round() as usize).max(1);
            let mut rgba = vec![255u8; px_w * px_h * 4];
            let ctx = CGBitmapContextCreate(
                rgba.as_mut_ptr(),
                px_w,
                px_h,
                8,
                px_w * 4,
                color_space,
                1,
            );
            if ctx.is_null() {
                continue;
            }
            CGContextScaleCTM(ctx, scale, scale);
            CGContextTranslateCTM(ctx, -rect.origin.x, -rect.origin.y);
            CGContextDrawPDFPage(ctx, page);
            CFRelease(ctx);

            let hint = format!("page_{page_num:03}");
            let reservation = match OutputReservation::reserve(input, ext, &dest, overwrite, Some(&hint)) {
                Ok(r) => r,
                Err(e) => {
                    failed = Some(e);
                    break;
                }
            };
            let img = match image::RgbaImage::from_raw(px_w as u32, px_h as u32, rgba) {
                Some(im) => DynamicImage::ImageRgba8(im),
                None => {
                    failed = Some(CoreError::Image("invalid RGBA buffer from PDF render".into()));
                    break;
                }
            };
            let write_res = if is_jpeg {
                let rgb = img.to_rgb8();
                std::fs::File::create(reservation.temp_path())
                    .map_err(CoreError::Io)
                    .and_then(|mut f| {
                        JpegEncoder::new_with_quality(&mut f, q)
                            .encode_image(&rgb)
                            .map_err(|e| CoreError::Image(e.to_string()))
                    })
            } else {
                img.save_with_format(reservation.temp_path(), ImageFormat::Png)
                    .map_err(|e| CoreError::Image(e.to_string()))
            };
            if let Err(e) = write_res {
                failed = Some(e);
                break;
            }
            match reservation.commit() {
                Ok(final_p) => outputs.push(final_p),
                Err(e) => {
                    failed = Some(e);
                    break;
                }
            }
        }

        CFRelease(color_space);
        CFRelease(doc);

        if let Some(err) = failed {
            for p in &outputs {
                let _ = std::fs::remove_file(p);
            }
            return Err(err);
        }
        Ok(outputs)
    }
}
