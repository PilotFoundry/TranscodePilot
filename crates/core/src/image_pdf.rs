use crate::error::{CoreError, Result};
use crate::hw::ToolPaths;
use crate::job::{CropRect, Flip, GroupOptions, ItemOverrides, Rotate};
use crate::preset::QualityTier;
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, GenericImageView, ImageFormat, Rgba, RgbaImage};
use lopdf::{dictionary, Document, Object, ObjectId, Stream};
use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::Command;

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

/// Load any supported image (SVG via safety-validated `rsvg-convert`, raster via `image` crate,
/// with ffmpeg/sips fallback for HEIC/AVIF).
pub fn load_image(tools: &ToolPaths, path: &Path, opts: &GroupOptions) -> Result<DynamicImage> {
    if is_svg_path(path) {
        return crate::svg::render_svg_to_image(tools, path, opts.max_width, opts.svg_scale);
    }
    if let Ok(img) = image::open(path) {
        return Ok(img);
    }
    // Decode HEIC/AVIF via ffmpeg into PNG in memory.
    let out = Command::new(&tools.ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-i"])
        .arg(path)
        .args(["-frames:v", "1", "-f", "image2pipe", "-vcodec", "png", "-"])
        .output()?;
    if out.status.success() && !out.stdout.is_empty() {
        return image::load_from_memory_with_format(&out.stdout, ImageFormat::Png)
            .map_err(|e| CoreError::Image(e.to_string()));
    }
    // macOS sips fallback for HEIC decode if ffmpeg couldn't decode
    if let Some(sips) = &tools.sips {
        let tmp = std::env::temp_dir().join(format!("tp_dec_{}.png", uuid::Uuid::new_v4()));
        let st = Command::new(sips)
            .args(["-s", "format", "png"])
            .arg(path)
            .arg("--out")
            .arg(&tmp)
            .status()?;
        if st.success() {
            let res = image::open(&tmp).map_err(|e| CoreError::Image(e.to_string()));
            let _ = std::fs::remove_file(&tmp);
            return res;
        }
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
) -> Result<()> {
    let from_svg = is_svg_path(input);
    let img = load_image(tools, input, opts)?;
    // SVG width is already rasterized directly at requested max_width; only apply height cap if explicitly given.
    let skip_resize = from_svg && opts.max_height.is_none();
    let img = apply_image_transforms(img, opts, overrides.crop, skip_resize);
    let q = quality_to_percent(opts.quality);

    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent)?;
    }

    match target_format.to_ascii_lowercase().as_str() {
        "jpeg" | "jpg" => {
            let rgb = flatten_white_background(&img);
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
            std::fs::write(output, out_bytes)?;
            Ok(())
        }
        "avif" => encode_avif_via_ffmpeg(tools, &img, output, opts.quality),
        "heic" | "heif" => encode_heic(tools, &img, output, q),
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
) -> Result<()> {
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

    let res = Command::new(&tools.ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(&tmp_png)
        .args([
            "-frames:v",
            "1",
            "-vf",
            "scale=trunc(iw/2)*2:trunc(ih/2)*2",
            "-c:v",
            "libsvtav1",
            "-pix_fmt",
            "yuv420p",
            "-crf",
            crf,
            "-f",
            "avif",
        ])
        .arg(output)
        .output()?;

    let _ = std::fs::remove_file(&tmp_png);
    if res.status.success() {
        Ok(())
    } else {
        Err(CoreError::EncodeFailed {
            code: res.status.code(),
            detail: String::from_utf8_lossy(&res.stderr).trim().to_string(),
        })
    }
}

fn encode_heic(tools: &ToolPaths, img: &DynamicImage, output: &Path, quality: u8) -> Result<()> {
    let tmp_png = std::env::temp_dir().join(format!("tp_heic_{}.png", uuid::Uuid::new_v4()));
    img.save_with_format(&tmp_png, ImageFormat::Png)
        .map_err(|e| CoreError::Image(e.to_string()))?;

    if let Some(sips) = &tools.sips {
        let out = Command::new(sips)
            .args([
                "-s",
                "format",
                "heic",
                "-s",
                "formatOptions",
                &quality.to_string(),
            ])
            .arg(&tmp_png)
            .arg("--out")
            .arg(output)
            .output()?;
        let _ = std::fs::remove_file(&tmp_png);
        if out.status.success() && output.is_file() {
            return Ok(());
        }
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

/// Pure-Rust animated WebP encoder fallback (extracts frames via ffmpeg -> VP8L via `image-webp` -> RIFF ANIM muxer).
pub fn video_to_animated_webp_pure_rust(
    tools: &ToolPaths,
    input: &Path,
    output: &Path,
    opts: &GroupOptions,
    overrides: &ItemOverrides,
) -> Result<()> {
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

    let st = Command::new(&tools.ffmpeg).args(&args).output()?;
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

    let res = mux_png_frames_to_animated_webp(&frames, frame_delay_ms, output);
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
) -> Result<()> {
    let first = image::open(&frame_paths[0])
        .map_err(|e| CoreError::Image(e.to_string()))?
        .to_rgba8();
    let canvas_w = first.width();
    let canvas_h = first.height();

    let mut body = Vec::new();
    body.extend_from_slice(b"WEBP");

    // VP8X: flags = Animation (0x02) | Alpha (0x10)
    let mut vp8x = Vec::with_capacity(10);
    vp8x.push(0x12);
    vp8x.extend_from_slice(&[0, 0, 0]);
    write_u24_le(&mut vp8x, canvas_w - 1);
    write_u24_le(&mut vp8x, canvas_h - 1);
    push_riff_chunk(&mut body, b"VP8X", &vp8x);

    // ANIM: transparent background, infinite loop (0)
    let anim = [0u8, 0, 0, 0, 0, 0];
    push_riff_chunk(&mut body, b"ANIM", &anim);

    for (idx, fp) in frame_paths.iter().enumerate() {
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

        // Strip 12-byte `RIFF....WEBP` header to obtain the raw VP8L chunk.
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
) -> Result<()> {
    if inputs.is_empty() {
        return Err(CoreError::Pdf("no input images provided".into()));
    }
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let mut page_ids = Vec::new();
    let q = quality_to_percent(opts.quality);

    for (i, path) in inputs.iter().enumerate() {
        let from_svg = is_svg_path(path);
        let img = load_image(tools, path, opts)?;
        let img = apply_image_transforms(img, opts, None, from_svg && opts.max_height.is_none());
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
pub fn merge_pdfs(inputs: &[PathBuf], output: &Path) -> Result<()> {
    if inputs.is_empty() {
        return Err(CoreError::Pdf("no input PDFs provided".into()));
    }

    let mut max_id: u32 = 1;
    let mut documents_pages: BTreeMap<ObjectId, Object> = BTreeMap::new();
    let mut documents_objects: BTreeMap<ObjectId, Object> = BTreeMap::new();
    let mut merged = Document::with_version("1.5");

    for path in inputs {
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

/// Render every page of a PDF to PNG or JPEG images.
/// Uses native macOS CoreGraphics (`CGPDFDocument`) with zero external binaries on macOS,
/// and `pdftoppm` fallback on other platforms.
pub fn pdf_to_images(
    tools: &ToolPaths,
    input: &Path,
    output_dir: &Path,
    format: &str,
    dpi: u32,
    quality: QualityTier,
) -> Result<Vec<PathBuf>> {
    std::fs::create_dir_all(output_dir)?;
    let dpi = dpi.clamp(72, 600);

    #[cfg(target_os = "macos")]
    {
        let _ = tools;
        return macos_pdf_to_images(input, output_dir, format, dpi, quality);
    }

    #[cfg(not(target_os = "macos"))]
    {
        let Some(pdftoppm) = &tools.pdftoppm else {
            return Err(CoreError::ToolNotFound(
                "pdftoppm (install poppler for PDF-to-image rendering)".into(),
            ));
        };
        let _ = quality;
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
        let out = Command::new(pdftoppm)
            .args([flag, "-r", &dpi.to_string()])
            .arg(input)
            .arg(&prefix)
            .output()?;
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
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("page");
    let is_jpeg = format.eq_ignore_ascii_case("jpeg") || format.eq_ignore_ascii_case("jpg");
    let ext = if is_jpeg { "jpg" } else { "png" };
    let scale = (dpi as f64) / 72.0;
    let q = quality_to_percent(quality);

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

        for page_num in 1..=count {
            let page = CGPDFDocumentGetPage(doc, page_num);
            if page.is_null() {
                continue;
            }
            let rect = CGPDFPageGetBoxRect(page, 0 /* kCGPDFMediaBox */);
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

            let out_path = output_dir.join(format!("{stem}_page_{page_num:03}.{ext}"));
            let img = image::RgbaImage::from_raw(px_w as u32, px_h as u32, rgba)
                .ok_or_else(|| CoreError::Image("invalid RGBA buffer from PDF render".into()))?;
            let dyn_img = DynamicImage::ImageRgba8(img);
            if is_jpeg {
                let rgb = dyn_img.to_rgb8();
                let mut f = std::fs::File::create(&out_path)?;
                JpegEncoder::new_with_quality(&mut f, q)
                    .encode_image(&rgb)
                    .map_err(|e| CoreError::Image(e.to_string()))?;
            } else {
                dyn_img
                    .save_with_format(&out_path, ImageFormat::Png)
                    .map_err(|e| CoreError::Image(e.to_string()))?;
            }
            outputs.push(out_path);
        }

        CFRelease(color_space);
        CFRelease(doc);
        Ok(outputs)
    }
}
