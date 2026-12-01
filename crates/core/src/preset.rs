use crate::error::{CoreError, Result};
use crate::media::MediaKind;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const BUILTINS_TOML: &str = include_str!("../../../presets/builtins.toml");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QualityTier {
    Low,
    Medium,
    High,
    Ultra,
    Custom,
    Copy,
}

impl Default for QualityTier {
    fn default() -> Self {
        Self::Medium
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CustomQuality {
    pub video_bitrate_kbps: Option<u32>,
    pub video_max_bitrate_kbps: Option<u32>,
    pub crf: Option<u8>,
    pub cq: Option<u8>,
    pub fps: Option<f32>,
    pub audio_bitrate_kbps: Option<u32>,
    pub audio_sample_rate: Option<u32>,
    pub audio_channels: Option<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PresetKind {
    Video,
    Animation,
    Audio,
    Image,
    PdfFromImages,
    PdfMerge,
    PdfToImages,
    CustomFfmpeg,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Preset {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub kind: PresetKind,
    pub extension: String,
    #[serde(default)]
    pub container: String,
    pub video_codec: Option<String>,
    pub video_tag: Option<String>,
    pub audio_codec: Option<String>,
    #[serde(default)]
    pub faststart: bool,
    #[serde(default)]
    pub default_quality: QualityTier,
    pub custom_quality: Option<CustomQuality>,
    /// Raw extra FFmpeg output arguments for CustomFfmpeg (or extra flags on built-in presets).
    #[serde(default)]
    pub custom_args: Vec<String>,
    #[serde(default)]
    pub builtin: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub compatible_inputs: Vec<MediaKind>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct PresetCatalogFile {
    #[serde(default)]
    presets: Vec<Preset>,
}

#[derive(Debug, Clone)]
pub struct PresetRegistry {
    presets: Vec<Preset>,
    custom_store_path: PathBuf,
}

impl PresetRegistry {
    pub fn default_config_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("transcodepilot")
            .join("custom_presets.toml")
    }

    pub fn load(custom_store_path: Option<PathBuf>) -> Result<Self> {
        let store_path = custom_store_path.unwrap_or_else(Self::default_config_path);
        let mut builtins: PresetCatalogFile = toml::from_str(BUILTINS_TOML)
            .map_err(|e| CoreError::InvalidConfig(format!("builtins.toml parse error: {e}")))?;
        for p in &mut builtins.presets {
            p.builtin = true;
        }

        let mut presets = builtins.presets;
        if store_path.is_file() {
            let text = std::fs::read_to_string(&store_path)?;
            let custom: PresetCatalogFile = toml::from_str(&text)
                .map_err(|e| CoreError::InvalidConfig(format!("custom presets TOML error: {e}")))?;
            for mut cp in custom.presets {
                cp.builtin = false;
                if let Some(existing) = presets.iter_mut().find(|p| p.id == cp.id) {
                    *existing = cp;
                } else {
                    presets.push(cp);
                }
            }
        }

        Ok(Self {
            presets,
            custom_store_path: store_path,
        })
    }

    pub fn list(&self) -> &[Preset] {
        &self.presets
    }

    pub fn get(&self, id: &str) -> Result<&Preset> {
        self.presets
            .iter()
            .find(|p| p.id == id)
            .ok_or_else(|| CoreError::PresetNotFound(id.to_string()))
    }

    pub fn compatible_for(&self, kind: MediaKind) -> Vec<&Preset> {
        self.presets
            .iter()
            .filter(|p| {
                p.enabled
                    && (p.compatible_inputs.is_empty() || p.compatible_inputs.contains(&kind))
            })
            .collect()
    }

    pub fn upsert_custom(&mut self, mut preset: Preset) -> Result<()> {
        if preset.id.trim().is_empty() || preset.extension.trim().is_empty() {
            return Err(CoreError::InvalidConfig(
                "preset id and extension must be non-empty".into(),
            ));
        }
        preset.builtin = false;
        if let Some(existing) = self.presets.iter_mut().find(|p| p.id == preset.id) {
            *existing = preset;
        } else {
            self.presets.push(preset);
        }
        self.save_custom()
    }

    pub fn delete_custom(&mut self, id: &str) -> Result<bool> {
        let Some(pos) = self.presets.iter().position(|p| p.id == id && !p.builtin) else {
            return Ok(false);
        };
        self.presets.remove(pos);
        self.save_custom()?;
        Ok(true)
    }

    pub fn save_custom(&self) -> Result<()> {
        let custom = PresetCatalogFile {
            presets: self
                .presets
                .iter()
                .filter(|p| !p.builtin)
                .cloned()
                .collect(),
        };
        let toml_text = toml::to_string_pretty(&custom)
            .map_err(|e| CoreError::Serde(format!("failed to serialize presets: {e}")))?;
        if let Some(parent) = self.custom_store_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = self.custom_store_path.with_extension("toml.tmp");
        std::fs::write(&tmp, toml_text)?;
        std::fs::rename(&tmp, &self.custom_store_path)?;
        Ok(())
    }

    pub fn custom_store_path(&self) -> &Path {
        &self.custom_store_path
    }
}

/// Split a shell-like FFmpeg argument string while respecting single/double quotes and backslash escapes.
pub fn split_shell_args(input: &str) -> Result<Vec<String>> {
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    let mut token_started = false;

    for ch in input.chars() {
        if escaped {
            cur.push(ch);
            escaped = false;
            token_started = true;
            continue;
        }
        if in_single {
            if ch == '\'' {
                in_single = false;
            } else {
                cur.push(ch);
            }
            continue;
        }
        if in_double {
            match ch {
                '"' => in_double = false,
                '\\' => escaped = true,
                _ => cur.push(ch),
            }
            continue;
        }
        match ch {
            '\\' => {
                escaped = true;
                token_started = true;
            }
            '\'' => {
                in_single = true;
                token_started = true;
            }
            '"' => {
                in_double = true;
                token_started = true;
            }
            c if c.is_whitespace() => {
                if token_started {
                    args.push(std::mem::take(&mut cur));
                    token_started = false;
                }
            }
            _ => {
                cur.push(ch);
                token_started = true;
            }
        }
    }

    if escaped || in_single || in_double {
        return Err(CoreError::InvalidConfig(
            "unterminated quote or escape in custom FFmpeg arguments".into(),
        ));
    }
    if token_started {
        args.push(cur);
    }
    Ok(args)
}
