pub mod error;
pub mod history;
pub mod hw;
pub mod image_pdf;
pub mod job;
pub mod media;
pub mod planner;
pub mod preset;
pub mod publish;
pub mod queue;
pub mod runner;
pub mod settings;
pub mod svg;
pub mod tools;

pub use error::{CoreError, Result};
pub use history::{HistoryRecord, HistoryStore};
pub use hw::{probe_capabilities, HwCapabilities, ToolPaths};
pub use job::{
    ConversionGroup, CropRect, Flip, GroupOptions, ItemOverrides, JobStatus, OutputDestination,
    ProgressEvent, QueueItem, Rotate, SubtitleConfig, SubtitleMode, TrimRange,
};
pub use media::{
    discover_external_subtitles, probe_media, ExternalSubtitle, MediaInfo, MediaKind, TrackInfo,
};
pub use preset::{
    split_shell_args, CustomQuality, Preset, PresetKind, PresetRegistry, QualityTier,
};
pub use publish::{cleanup_stale_temp_files, cleanup_stale_temp_files_in, OutputReservation};
pub use queue::{ConversionQueueManager, DEFAULT_MAX_CONCURRENCY};
pub use settings::AppSettings;
pub use svg::{render_svg_to_image, validate_svg, SvgSize};
