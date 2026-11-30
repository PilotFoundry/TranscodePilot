use crate::error::{CoreError, Result};
use crate::hw::ToolPaths;
use crate::runner::{run_command_bounded, TIMEOUT_SVG};
use image::{DynamicImage, GenericImageView};
use quick_xml::events::Event;
use quick_xml::name::ResolveResult;
use quick_xml::reader::NsReader;
use quick_xml::XmlVersion;
use std::io::Read;
use std::path::Path;
use tokio_util::sync::CancellationToken;

pub const MAX_SVG_BYTES: usize = 20_000_000;
pub const MAX_OUTPUT_DIMENSION: f64 = 16_384.0;
pub const MAX_OUTPUT_PIXELS: f64 = 40_000_000.0;

const SVG_NS: &str = "http://www.w3.org/2000/svg";

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SvgSize {
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Copy)]
enum SvgLength {
    Pixels(f64),
    Percent(f64),
}

/// Read an SVG file up to `MAX_SVG_BYTES` without allocating unbounded memory.
pub fn read_svg_bounded(path: &Path) -> Result<Vec<u8>> {
    let meta = std::fs::metadata(path)?;
    if meta.len() == 0 {
        return Err(CoreError::Svg("SVG file is empty.".into()));
    }
    if meta.len() as usize > MAX_SVG_BYTES {
        return Err(CoreError::Svg(
            "SVG must be UTF-8 and smaller than 20 MB.".into(),
        ));
    }
    let f = std::fs::File::open(path)?;
    let mut buf = Vec::with_capacity((meta.len() as usize).min(1_048_576));
    f.take((MAX_SVG_BYTES + 1) as u64).read_to_end(&mut buf)?;
    if buf.len() > MAX_SVG_BYTES {
        return Err(CoreError::Svg(
            "SVG must be UTF-8 and smaller than 20 MB.".into(),
        ));
    }
    Ok(buf)
}

/// Detect any CSS/attribute `url(...)` whose target is not a local fragment `#...`.
pub fn has_external_url(text: &str) -> bool {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    while i + 3 < len {
        if bytes[i].eq_ignore_ascii_case(&b'u')
            && bytes[i + 1].eq_ignore_ascii_case(&b'r')
            && bytes[i + 2].eq_ignore_ascii_case(&b'l')
        {
            let mut j = i + 3;
            while j < len && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < len && bytes[j] == b'(' {
                j += 1;
                while j < len && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < len && (bytes[j] == b'\'' || bytes[j] == b'"') {
                    j += 1;
                    while j < len && bytes[j].is_ascii_whitespace() {
                        j += 1;
                    }
                }
                let start = j;
                while j < len
                    && !bytes[j].is_ascii_whitespace()
                    && bytes[j] != b')'
                    && bytes[j] != b'\''
                    && bytes[j] != b'"'
                {
                    j += 1;
                }
                if j > start {
                    if bytes[start] != b'#' {
                        return true;
                    }
                    i = j;
                    continue;
                }
            }
        }
        i += 1;
    }
    false
}

fn parse_length(raw: &str) -> Option<SvgLength> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    // Split leading float literal (optional sign, digits/decimal, optional scientific exponent) from unit suffix.
    let bytes = s.as_bytes();
    let mut i = 0;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        i += 1;
    }
    let mut has_digit = false;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        has_digit = true;
        i += 1;
    }
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            has_digit = true;
            i += 1;
        }
    }
    if !has_digit {
        return None;
    }
    if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
        let exp_start = i;
        i += 1;
        if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
            i += 1;
        }
        let mut exp_digits = false;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            exp_digits = true;
            i += 1;
        }
        if !exp_digits {
            i = exp_start;
        }
    }

    let number: f64 = s[..i].parse().ok()?;
    if !number.is_finite() {
        return None;
    }
    let unit = s[i..].trim().to_ascii_lowercase();
    // CSS absolute units use the CSS 96 dpi reference pixel.
    match unit.as_str() {
        "" | "px" => Some(SvgLength::Pixels(number)),
        "in" => Some(SvgLength::Pixels(number * 96.0)),
        "cm" => Some(SvgLength::Pixels(number * 96.0 / 2.54)),
        "mm" => Some(SvgLength::Pixels(number * 96.0 / 25.4)),
        "pt" => Some(SvgLength::Pixels(number * 96.0 / 72.0)),
        "pc" => Some(SvgLength::Pixels(number * 16.0)),
        "q" => Some(SvgLength::Pixels(number * 96.0 / 101.6)),
        "%" => Some(SvgLength::Percent(number)),
        _ => None,
    }
}

fn resolve_length(len: Option<SvgLength>, reference: Option<f64>) -> Option<f64> {
    match len {
        Some(SvgLength::Pixels(v)) => Some(v),
        Some(SvgLength::Percent(v)) => reference.map(|r| v / 100.0 * r),
        None => None,
    }
}

fn intrinsic_size(
    raw_width: Option<&str>,
    raw_height: Option<&str>,
    raw_view_box: Option<&str>,
) -> Option<SvgSize> {
    let width_len = raw_width.and_then(parse_length);
    let height_len = raw_height.and_then(parse_length);
    if raw_width.is_some() && width_len.is_none() {
        return None;
    }
    if raw_height.is_some() && height_len.is_none() {
        return None;
    }

    let values: Vec<f64> = raw_view_box
        .unwrap_or("")
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|tok| !tok.is_empty())
        .filter_map(|tok| tok.parse::<f64>().ok())
        .filter(|v| v.is_finite())
        .collect();

    let view_box = if values.len() == 4 {
        Some((values[2], values[3]))
    } else {
        None
    };

    let mut width = resolve_length(width_len, view_box.map(|vb| vb.0));
    let mut height = resolve_length(height_len, view_box.map(|vb| vb.1));

    if let Some((vb_w, vb_h)) = view_box {
        if vb_w > 0.0 && vb_h > 0.0 {
            match (width, height) {
                (None, None) => {
                    width = Some(vb_w);
                    height = Some(vb_h);
                }
                (None, Some(h)) => {
                    width = Some(h * vb_w / vb_h);
                }
                (Some(w), None) => {
                    height = Some(w * vb_h / vb_w);
                }
                (Some(_), Some(_)) => {}
            }
        }
    }

    let (w, h) = (width?, height?);
    if w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0 {
        Some(SvgSize {
            width: w,
            height: h,
        })
    } else {
        None
    }
}

fn is_banned_element(local_lower: &str) -> bool {
    matches!(
        local_lower,
        "script"
            | "foreignobject"
            | "animate"
            | "animatetransform"
            | "animatecolor"
            | "animatemotion"
            | "set"
            | "discard"
            | "handler"
            | "listener"
    )
}

/// Validate a static, self-contained SVG document under TranscodePilot's local safety policy.
/// Rejects scripts, animations, `foreignObject`, XML entities/DOCTYPE, linked/external resources,
/// external CSS (`@import`, `@font-face`, `xml-stylesheet`, non-`#` `url(...)`), and missing dimensions.
pub fn validate_svg(data: &[u8]) -> Result<SvgSize> {
    if data.is_empty() || data.len() > MAX_SVG_BYTES {
        return Err(CoreError::Svg(
            "SVG must be UTF-8 and smaller than 20 MB.".into(),
        ));
    }
    let text = std::str::from_utf8(data)
        .map_err(|_| CoreError::Svg("SVG must be UTF-8 and smaller than 20 MB.".into()))?;

    // Document-wide lexical scan rejects external resources, entities, and CSS backslash escapes.
    let lower = text.to_ascii_lowercase();
    for token in [
        "<!doctype",
        "<!entity",
        "@import",
        "@font-face",
        "\\",
        "xml-stylesheet",
    ] {
        if lower.contains(token) {
            return Err(CoreError::Svg(format!(
                "SVG contains unsupported or external resources: {token}"
            )));
        }
    }
    if has_external_url(text) {
        return Err(CoreError::Svg(
            "SVG external CSS resources are not supported.".into(),
        ));
    }

    let mut reader = NsReader::from_str(text);
    reader.config_mut().trim_text(false);
    let mut seen_root = false;
    let mut svg_size: Option<SvgSize> = None;
    let mut in_style = false;
    let mut style_text = String::new();

    loop {
        let (ns, event) = reader
            .read_resolved_event()
            .map_err(|e| CoreError::Svg(format!("Invalid SVG document: {e}")))?;

        match event {
            Event::Eof => break,
            Event::DocType(_) => {
                return Err(CoreError::Svg(
                    "SVG DOCTYPE declarations are not supported.".into(),
                ));
            }
            Event::Start(ref e) | Event::Empty(ref e) => {
                let is_empty = matches!(event, Event::Empty(_));
                let local = e.local_name().as_ref().to_ascii_lowercase();

                if !seen_root {
                    if local != "svg" {
                        return Err(CoreError::Svg("Expected an SVG document.".into()));
                    }
                    match ns {
                        ResolveResult::Unbound => {}
                        ResolveResult::Bound(bound) if bound.as_ref() == SVG_NS => {}
                        _ => {
                            return Err(CoreError::Svg(
                                "SVG root must use the SVG namespace.".into(),
                            ));
                        }
                    }
                    seen_root = true;

                    let mut raw_width: Option<String> = None;
                    let mut raw_height: Option<String> = None;
                    let mut raw_viewbox: Option<String> = None;

                    for attr_res in e.attributes() {
                        let attr = attr_res
                            .map_err(|err| CoreError::Svg(format!("Invalid SVG attribute: {err}")))?;
                        let key = attr.key.as_ref();
                        let val = attr
                            .normalized_value(XmlVersion::default())
                            .map_err(|err| CoreError::Svg(format!("Invalid SVG attribute value: {err}")))?;
                        match key {
                            "width" => raw_width = Some(val.into_owned()),
                            "height" => raw_height = Some(val.into_owned()),
                            "viewBox" => raw_viewbox = Some(val.into_owned()),
                            _ => {}
                        }
                    }

                    if let Some(sz) = intrinsic_size(
                        raw_width.as_deref(),
                        raw_height.as_deref(),
                        raw_viewbox.as_deref(),
                    ) {
                        svg_size = Some(sz);
                    } else if raw_width.as_deref().is_some_and(|w| w.contains('%'))
                        || raw_height.as_deref().is_some_and(|h| h.contains('%'))
                    {
                        return Err(CoreError::Svg(
                            "SVG percentage dimensions require a viewBox.".into(),
                        ));
                    } else {
                        return Err(CoreError::Svg(
                            "SVG needs positive pixel dimensions or a viewBox.".into(),
                        ));
                    }
                } else if matches!(ns, ResolveResult::Unknown(_)) {
                    return Err(CoreError::Svg("SVG contains an unbound XML prefix.".into()));
                }

                if is_banned_element(&local) {
                    return Err(CoreError::Svg(
                        "SVG HTML, scripts and animations are not supported.".into(),
                    ));
                }

                for attr_res in e.attributes() {
                    let attr = attr_res
                        .map_err(|err| CoreError::Svg(format!("Invalid SVG attribute: {err}")))?;
                    let key_lower = attr.key.as_ref().to_ascii_lowercase();
                    let val = attr
                        .normalized_value(XmlVersion::default())
                        .map_err(|err| CoreError::Svg(format!("Invalid SVG attribute value: {err}")))?;

                    if has_external_url(&val) || val.contains('\\') {
                        return Err(CoreError::Svg(
                            "SVG external paint resources are not supported.".into(),
                        ));
                    }
                    if key_lower.starts_with("on") || key_lower == "xml:base" {
                        return Err(CoreError::Svg(
                            "SVG scripting and external base paths are not supported.".into(),
                        ));
                    }
                    if key_lower.ends_with("href") && !val.starts_with('#') {
                        // shortcut: embedded/external images are excluded until resource decoding is isolated.
                        return Err(CoreError::Svg(
                            "SVG linked or embedded resources are not supported. Embed shapes as paths.".into(),
                        ));
                    }
                }

                if local == "style" && !is_empty {
                    in_style = true;
                    style_text.clear();
                }
            }
            Event::Text(ref t) if in_style => {
                style_text.push_str(&t.xml10_content());
            }
            Event::GeneralRef(ref g) if in_style => {
                if let Ok(Some(ch)) = g.resolve_char_ref() {
                    style_text.push(ch);
                } else if let Some(pre) = quick_xml::escape::resolve_predefined_entity(g.as_ref()) {
                    style_text.push_str(pre);
                } else {
                    return Err(CoreError::Svg(
                        "SVG external or undefined XML entities are not supported.".into(),
                    ));
                }
            }
            Event::CData(ref c) if in_style => {
                style_text.push_str(c.as_ref());
            }
            Event::End(ref e) => {
                let local = e.local_name().as_ref().to_ascii_lowercase();
                if local == "style" {
                    if has_external_url(&style_text) || style_text.contains('\\') {
                        return Err(CoreError::Svg(
                            "SVG external styles are not supported.".into(),
                        ));
                    }
                    in_style = false;
                }
            }
            _ => {}
        }
    }

    if !seen_root {
        return Err(CoreError::Svg("Invalid SVG document.".into()));
    }
    match svg_size {
        Some(sz) if sz.width.is_finite() && sz.height.is_finite() && sz.width > 0.0 && sz.height > 0.0 => {
            Ok(sz)
        }
        _ => Err(CoreError::Svg(
            "SVG needs positive pixel dimensions or a viewBox.".into(),
        )),
    }
}

/// Validate and render a static SVG to a `DynamicImage` using external `rsvg-convert` in an isolated temp folder.
pub fn render_svg_to_image(
    tools: &ToolPaths,
    path: &Path,
    explicit_width: Option<u32>,
    scale: f64,
    cancel: &CancellationToken,
) -> Result<DynamicImage> {
    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }
    let rsvg = tools.rsvg_convert.as_ref().ok_or_else(|| {
        CoreError::ToolNotFound("rsvg-convert (install via `brew install librsvg`)".into())
    })?;

    let data = read_svg_bounded(path)?;
    let svg_size = validate_svg(&data)?;
    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }

    let mut args = vec!["--format".to_string(), "png".to_string()];
    if let Some(w) = explicit_width.filter(|&w| w > 0) {
        let render_w = w as f64;
        let render_h = (svg_size.height * render_w / svg_size.width).round();
        if render_w < 1.0
            || render_h < 1.0
            || render_w > MAX_OUTPUT_DIMENSION
            || render_h > MAX_OUTPUT_DIMENSION
            || render_w * render_h > MAX_OUTPUT_PIXELS
        {
            return Err(CoreError::Svg(
                "SVG output exceeds the 40 megapixel or 16,384 pixel limit.".into(),
            ));
        }
        args.extend([
            "--keep-aspect-ratio".into(),
            "--width".into(),
            w.to_string(),
        ]);
    } else {
        let clamped_scale = if scale.is_finite() {
            scale.clamp(0.1, 8.0)
        } else {
            2.0
        };
        let render_w = (svg_size.width * clamped_scale).round();
        let render_h = (svg_size.height * clamped_scale).round();
        if render_w < 1.0
            || render_h < 1.0
            || render_w > MAX_OUTPUT_DIMENSION
            || render_h > MAX_OUTPUT_DIMENSION
            || render_w * render_h > MAX_OUTPUT_PIXELS
        {
            return Err(CoreError::Svg(
                "SVG output exceeds the 40 megapixel or 16,384 pixel limit.".into(),
            ));
        }
        args.extend(["--zoom".into(), clamped_scale.to_string()]);
    }

    let tmp_dir = std::env::temp_dir().join(format!("tp_svg_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&tmp_dir)?;
    let isolated_svg = tmp_dir.join("input.svg");
    let rendered_png = tmp_dir.join("render.png");
    std::fs::write(&isolated_svg, &data)?;

    args.extend([
        "--output".into(),
        rendered_png.to_string_lossy().to_string(),
        isolated_svg.to_string_lossy().to_string(),
    ]);

    let out = run_command_bounded(rsvg, &args, TIMEOUT_SVG, Some(cancel));
    let result = match out {
        Ok(o) if o.status.success() && rendered_png.is_file() => {
            if cancel.is_cancelled() {
                Err(CoreError::Cancelled)
            } else {
                let img = image::open(&rendered_png)
                    .map_err(|e| CoreError::Svg(format!("Failed to decode rendered SVG: {e}")))?;
                let (rw, rh) = img.dimensions();
                if let Some(w) = explicit_width.filter(|&w| w > 0) {
                    if rw != w {
                        let _ = std::fs::remove_dir_all(&tmp_dir);
                        return Err(CoreError::Svg(format!(
                            "SVG renderer produced width {rw} instead of requested {w}."
                        )));
                    }
                }
                if (rw as f64) * (rh as f64) > MAX_OUTPUT_PIXELS {
                    let _ = std::fs::remove_dir_all(&tmp_dir);
                    return Err(CoreError::Svg(
                        "Rendered SVG exceeds 40 megapixel limit.".into(),
                    ));
                }
                Ok(img)
            }
        }
        Ok(o) => Err(CoreError::EncodeFailed {
            code: o.status.code(),
            detail: String::from_utf8_lossy(&o.stderr).trim().to_string(),
        }),
        Err(e) => Err(e),
    };

    let _ = std::fs::remove_dir_all(&tmp_dir);
    result
}
