use crate::download::DownloadJob;
use crate::youtube::VideoItem;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Source {
    pub url: String,
    pub title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct State {
    pub sources: Vec<Source>,
    pub active_source: Option<String>,
    pub downloaded: Vec<String>,
    pub staged: Vec<VideoItem>,
    pub queue: Vec<DownloadJob>,
}

impl State {
    pub fn path() -> Option<PathBuf> {
        dirs::config_dir().map(|p| p.join("lazyyt").join("state.toml"))
    }

    pub fn load() -> Self {
        let Some(path) = Self::path() else {
            return Self::default();
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Self::default();
        };
        toml::from_str(&text).unwrap_or_default()
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let Some(path) = Self::path() else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = toml::to_string_pretty(self)?;
        std::fs::write(path, text)?;
        Ok(())
    }

    pub fn upsert_source(&mut self, url: &str, title: &str) {
        if let Some(src) = self.sources.iter_mut().find(|s| s.url == url) {
            src.title = title.to_string();
        } else {
            self.sources.push(Source {
                url: url.to_string(),
                title: title.to_string(),
            });
        }
        self.active_source = Some(url.to_string());
    }

    pub fn remove_source(&mut self, url: &str) {
        self.sources.retain(|s| s.url != url);
        if self.active_source.as_deref() == Some(url) {
            self.active_source = None;
        }
    }

    pub fn mark_downloaded(&mut self, id: &str) {
        if !self.downloaded.iter().any(|d| d == id) {
            self.downloaded.push(id.to_string());
        }
    }
}
