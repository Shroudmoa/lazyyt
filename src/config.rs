use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub download_dir: String,
    pub concurrent_downloads: usize,
    pub file_template: String,
    pub ytdlp_args: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        let home_videos = dirs::video_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("lazyyt");
        Self {
            download_dir: home_videos.to_string_lossy().to_string(),
            concurrent_downloads: 2,
            file_template: "%(channel,uploader)s/%(title)s.%(ext)s".to_string(),
            ytdlp_args: Vec::new(),
        }
    }
}

impl Config {
    pub fn path() -> Result<PathBuf> {
        let base = dirs::config_dir().context("could not determine config directory")?;
        Ok(base.join("lazyyt").join("config.toml"))
    }

    pub fn load() -> Result<Self> {
        let path = Self::path()?;
        if !path.exists() {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)
                    .with_context(|| format!("creating config dir {}", parent.display()))?;
            }
            let cfg = Self::default();
            let text = toml::to_string_pretty(&cfg).context("serializing default config")?;
            std::fs::write(&path, text)
                .with_context(|| format!("writing default config {}", path.display()))?;
            return Ok(cfg);
        }
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading config {}", path.display()))?;
        let cfg: Config = toml::from_str(&text)
            .with_context(|| format!("parsing config {}", path.display()))?;
        Ok(cfg)
    }

    pub fn expanded_download_dir(&self) -> PathBuf {
        expand_tilde(&self.download_dir)
    }
}

fn expand_tilde(s: &str) -> PathBuf {
    if let Some(rest) = s.strip_prefix("~/") {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest);
        }
    }
    if s == "~" {
        if let Some(home) = dirs::home_dir() {
            return home;
        }
    }
    PathBuf::from(s)
}
