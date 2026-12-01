use crate::error::Result;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryRecord {
    pub id: String,
    pub timestamp: DateTime<Utc>,
    pub inputs: Vec<PathBuf>,
    pub outputs: Vec<PathBuf>,
    pub preset_id: String,
    pub used_hw_accel: bool,
    pub success: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct HistoryStore {
    path: PathBuf,
}

impl HistoryStore {
    pub fn default_path() -> PathBuf {
        dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("transcodepilot")
            .join("history.jsonl")
    }

    pub fn new(path: Option<PathBuf>) -> Self {
        Self {
            path: path.unwrap_or_else(Self::default_path),
        }
    }

    pub fn append(&self, record: &HistoryRecord) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        let line = serde_json::to_string(record).unwrap_or_default();
        writeln!(f, "{line}")?;
        Ok(())
    }

    pub fn list(&self, limit: usize) -> Result<Vec<HistoryRecord>> {
        if !self.path.is_file() {
            return Ok(Vec::new());
        }
        let content = std::fs::read_to_string(&self.path)?;
        let mut records: Vec<HistoryRecord> = content
            .lines()
            .filter_map(|l| serde_json::from_str::<HistoryRecord>(l).ok())
            .collect();
        records.reverse();
        records.truncate(limit);
        Ok(records)
    }

    pub fn clear(&self) -> Result<()> {
        if self.path.is_file() {
            std::fs::remove_file(&self.path)?;
        }
        Ok(())
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}
