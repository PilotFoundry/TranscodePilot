use crate::error::{CoreError, Result};
use crate::queue::DEFAULT_MAX_CONCURRENCY;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AppSettings {
    #[serde(default = "default_concurrency")]
    pub max_concurrency: usize,
    #[serde(default)]
    pub default_output_dir: Option<PathBuf>,
    #[serde(default)]
    pub ffmpeg_path: Option<PathBuf>,
    #[serde(default)]
    pub ffprobe_path: Option<PathBuf>,
    #[serde(default)]
    pub rsvg_convert_path: Option<PathBuf>,
}

fn default_concurrency() -> usize {
    DEFAULT_MAX_CONCURRENCY
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            max_concurrency: DEFAULT_MAX_CONCURRENCY,
            default_output_dir: None,
            ffmpeg_path: None,
            ffprobe_path: None,
            rsvg_convert_path: None,
        }
    }
}

impl AppSettings {
    pub fn default_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("transcodepilot")
            .join("settings.toml")
    }

    pub fn load(path: Option<&Path>) -> Result<Self> {
        let target = path.map(Path::to_path_buf).unwrap_or_else(Self::default_path);
        if !target.is_file() {
            return Ok(Self::default());
        }
        let text = std::fs::read_to_string(&target)?;
        let mut settings: Self = toml::from_str(&text)
            .map_err(|e| CoreError::InvalidConfig(format!("settings.toml parse error: {e}")))?;
        settings.max_concurrency = settings.max_concurrency.clamp(1, 16);
        Ok(settings)
    }

    pub fn save(&self, path: Option<&Path>) -> Result<()> {
        let mut normalized = self.clone();
        normalized.max_concurrency = normalized.max_concurrency.clamp(1, 16);
        let target = path.map(Path::to_path_buf).unwrap_or_else(Self::default_path);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let toml_text = toml::to_string_pretty(&normalized)
            .map_err(|e| CoreError::Serde(format!("failed to serialize settings: {e}")))?;
        let tmp = target.with_extension(format!("toml.tmp.{}", uuid::Uuid::new_v4()));
        std::fs::write(&tmp, toml_text)?;
        std::fs::rename(&tmp, &target)?;
        Ok(())
    }
}
