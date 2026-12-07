use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default = "default_download_dir")]
    pub download_dir: String,
    #[serde(default = "default_concurrency")]
    pub concurrent_downloads: usize,
    #[serde(default = "default_file_template")]
    pub file_template: String,
    #[serde(default)]
    pub ytdlp_args: Vec<String>,
    #[serde(default = "default_presets")]
    pub presets: Vec<QualityPreset>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QualityPreset {
    pub name: String,
    pub args: Vec<String>,
}

fn default_download_dir() -> String {
    dirs::video_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("lazyyt")
        .to_string_lossy()
        .to_string()
}

fn default_concurrency() -> usize {
    2
}

fn default_file_template() -> String {
    "%(channel,uploader)s/%(title)s.%(ext)s".to_string()
}

fn default_presets() -> Vec<QualityPreset> {
    vec![
        QualityPreset {
            name: "Best".to_string(),
            args: vec!["-f".to_string(), "bv*+ba/b".to_string()],
        },
        QualityPreset {
            name: "1080p mp4".to_string(),
            args: vec![
                "-f".to_string(),
                "bv*[height<=1080]+ba/b[height<=1080]".to_string(),
                "--merge-output-format".to_string(),
                "mp4".to_string(),
            ],
        },
        QualityPreset {
            name: "720p mp4".to_string(),
            args: vec![
                "-f".to_string(),
                "bv*[height<=720]+ba/b[height<=720]".to_string(),
                "--merge-output-format".to_string(),
                "mp4".to_string(),
            ],
        },
        QualityPreset {
            name: "480p mp4".to_string(),
            args: vec![
                "-f".to_string(),
                "bv*[height<=480]+ba/b[height<=480]".to_string(),
                "--merge-output-format".to_string(),
                "mp4".to_string(),
            ],
        },
        QualityPreset {
            name: "Audio mp3".to_string(),
            args: vec![
                "-f".to_string(),
                "bestaudio".to_string(),
                "-x".to_string(),
                "--audio-format".to_string(),
                "mp3".to_string(),
                "--audio-quality".to_string(),
                "192K".to_string(),
            ],
        },
        QualityPreset {
            name: "Audio opus".to_string(),
            args: vec![
                "-f".to_string(),
                "bestaudio".to_string(),
                "-x".to_string(),
                "--audio-format".to_string(),
                "opus".to_string(),
            ],
        },
    ]
}

impl Default for Config {
    fn default() -> Self {
        Self {
            download_dir: default_download_dir(),
            concurrent_downloads: default_concurrency(),
            file_template: default_file_template(),
            ytdlp_args: Vec::new(),
            presets: default_presets(),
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
        let cfg: Config =
            toml::from_str(&text).with_context(|| format!("parsing config {}", path.display()))?;
        Ok(cfg)
    }

    pub fn expanded_download_dir(&self) -> PathBuf {
        expand_tilde(&self.download_dir)
    }

    pub fn preset_args(&self, name: &str) -> Vec<String> {
        self.presets
            .iter()
            .find(|p| p.name == name)
            .map(|p| p.args.clone())
            .unwrap_or_else(|| default_presets()[0].args.clone())
    }
}

fn expand_tilde(s: &str) -> PathBuf {
    if let Some(rest) = s.strip_prefix("~/")
        && let Some(home) = dirs::home_dir()
    {
        return home.join(rest);
    }
    if s == "~"
        && let Some(home) = dirs::home_dir()
    {
        return home;
    }
    PathBuf::from(s)
}
