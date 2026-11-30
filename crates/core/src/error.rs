use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("required external tool not found: {0}")]
    ToolNotFound(String),

    #[error("media probe failed for {path}: {detail}")]
    ProbeFailed { path: String, detail: String },

    #[error("conversion failed (exit {code:?}): {detail}")]
    EncodeFailed { code: Option<i32>, detail: String },

    #[error("conversion timed out after {secs}s: {detail}")]
    Timeout { secs: u64, detail: String },

    #[error("conversion cancelled")]
    Cancelled,

    #[error("not enough free disk space in destination folder: {0}")]
    DiskFull(String),

    #[error("unsupported operation: {0}")]
    Unsupported(String),

    #[error("invalid configuration: {0}")]
    InvalidConfig(String),

    #[error("preset not found: {0}")]
    PresetNotFound(String),

    #[error("PDF error: {0}")]
    Pdf(String),

    #[error("image error: {0}")]
    Image(String),

    #[error("SVG error: {0}")]
    Svg(String),

    #[error("metadata error: {0}")]
    Metadata(String),

    #[error("serialization error: {0}")]
    Serde(String),
}

pub type Result<T> = std::result::Result<T, CoreError>;
