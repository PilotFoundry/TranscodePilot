use crate::media::{MediaInfo, MediaKind};
use crate::preset::{CustomQuality, QualityTier};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rotate {
    #[default]
    None,
    Cw90,
    Cw180,
    Ccw90,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Flip {
    #[default]
    None,
    Horizontal,
    Vertical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CropRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TrimRange {
    pub start_secs: f64,
    pub end_secs: Option<f64>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubtitleMode {
    #[default]
    AutoSoft,
    BurnIn,
    Disable,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SubtitleConfig {
    pub mode: SubtitleMode,
    /// Embedded subtitle stream index from ffprobe (if selecting an internal track).
    pub track_index: Option<usize>,
    /// External .srt/.ass/.vtt path (if overriding auto-discovered subtitle).
    pub external_path: Option<PathBuf>,
    pub language: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "path", rename_all = "snake_case")]
pub enum OutputDestination {
    #[default]
    SameAsSource,
    Directory(PathBuf),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupOptions {
    #[serde(default)]
    pub quality: QualityTier,
    pub custom_quality: Option<CustomQuality>,
    pub max_width: Option<u32>,
    pub max_height: Option<u32>,
    #[serde(default)]
    pub rotate: Rotate,
    #[serde(default)]
    pub flip: Flip,
    /// Audio volume adjustment in dB (0.0 = unchanged).
    #[serde(default)]
    pub volume_db: f32,
    #[serde(default)]
    pub stitch: bool,
    /// Target output file size in MiB (used to solve video bitrate from duration).
    pub target_size_mb: Option<f64>,
    #[serde(default = "default_true")]
    pub prefer_hw_accel: bool,
    #[serde(default)]
    pub destination: OutputDestination,
    /// Preserve existing outputs by default (false = append non-overwriting suffix).
    #[serde(default)]
    pub overwrite: bool,
    /// Preserve source files by default.
    #[serde(default)]
    pub delete_source_after: bool,
    /// Render DPI for PDF -> Images conversion.
    #[serde(default = "default_pdf_dpi")]
    pub pdf_dpi: u32,
    /// Scale multiplier for static SVG rendering when max_width is unset (1.0 / 2.0 / 4.0).
    #[serde(default = "default_svg_scale")]
    pub svg_scale: f64,
    /// Fill transparent areas with white (always applied automatically for JPEG outputs).
    #[serde(default)]
    pub white_background: bool,
}

fn default_true() -> bool {
    true
}

fn default_pdf_dpi() -> u32 {
    150
}

fn default_svg_scale() -> f64 {
    2.0
}

impl Default for GroupOptions {
    fn default() -> Self {
        Self {
            quality: QualityTier::Medium,
            custom_quality: None,
            max_width: None,
            max_height: None,
            rotate: Rotate::None,
            flip: Flip::None,
            volume_db: 0.0,
            stitch: false,
            target_size_mb: None,
            prefer_hw_accel: true,
            destination: OutputDestination::SameAsSource,
            overwrite: false,
            delete_source_after: false,
            pdf_dpi: 150,
            svg_scale: 2.0,
            white_background: false,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ItemOverrides {
    pub crop: Option<CropRect>,
    pub trim: Option<TrimRange>,
    #[serde(default)]
    pub subtitles: SubtitleConfig,
    /// Optional specific audio stream index to keep.
    pub audio_track: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobStatus {
    Pending,
    Running,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueItem {
    pub id: String,
    pub media: MediaInfo,
    pub overrides: ItemOverrides,
    pub status: JobStatus,
    pub progress: f32,
    pub speed: Option<String>,
    pub eta_secs: Option<f64>,
    pub output_paths: Vec<PathBuf>,
    pub used_hw_accel: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversionGroup {
    pub id: String,
    pub name: String,
    pub kind: MediaKind,
    pub preset_id: String,
    pub options: GroupOptions,
    pub items: Vec<QueueItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProgressEvent {
    pub group_id: String,
    pub item_id: String,
    pub status: JobStatus,
    pub percent: f32,
    pub speed: Option<String>,
    pub eta_secs: Option<f64>,
    pub output_paths: Vec<PathBuf>,
    pub used_hw_accel: bool,
    pub message: Option<String>,
}
