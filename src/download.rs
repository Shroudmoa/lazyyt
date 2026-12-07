use crate::config::Config;
use crate::youtube::VideoItem;
use anyhow::{anyhow, Context, Result};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::{mpsc, Semaphore};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobStatus {
    Queued,
    Downloading,
    Done,
    Failed,
    Canceled,
}

#[derive(Debug, Clone)]
pub struct DownloadJob {
    pub video: VideoItem,
    pub status: JobStatus,
    pub progress: f64, // 0.0..100.0
    pub message: String,
    pub output: Option<PathBuf>,
}

impl DownloadJob {
    pub fn new(video: VideoItem) -> Self {
        Self {
            video,
            status: JobStatus::Queued,
            progress: 0.0,
            message: "queued".to_string(),
            output: None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum DownloadEvent {
    Started { id: String },
    Progress { id: String, percent: f64, line: String },
    Log { id: String, line: String },
    Finished { id: String, output: Option<PathBuf> },
    Failed { id: String, error: String },
}

fn yt_dlp_bin() -> &'static str {
    if cfg!(windows) { "yt-dlp.exe" } else { "yt-dlp" }
}

pub fn spawn_workers(
    config: Config,
    mut rx: mpsc::Receiver<VideoItem>,
    event_tx: mpsc::UnboundedSender<DownloadEvent>,
) {
    let sem = Arc::new(Semaphore::new(config.concurrent_downloads.max(1)));
    let config = Arc::new(config);
    tokio::spawn(async move {
        while let Some(video) = rx.recv().await {
            let permit = match sem.clone().acquire_owned().await {
                Ok(p) => p,
                Err(_) => break,
            };
            let cfg = config.clone();
            let tx = event_tx.clone();
            tokio::spawn(async move {
                let id = video.id.clone();
                let _ = tx.send(DownloadEvent::Started { id: id.clone() });
                match run_download(&cfg, &video, &tx).await {
                    Ok(output) => {
                        let _ = tx.send(DownloadEvent::Finished { id, output });
                    }
                    Err(e) => {
                        let _ = tx.send(DownloadEvent::Failed { id, error: e.to_string() });
                    }
                }
                drop(permit);
            });
        }
    });
}

async fn run_download(
    config: &Config,
    video: &VideoItem,
    event_tx: &mpsc::UnboundedSender<DownloadEvent>,
) -> Result<Option<PathBuf>> {
    let out_dir = config.expanded_download_dir();
    std::fs::create_dir_all(&out_dir)
        .with_context(|| format!("creating download dir {}", out_dir.display()))?;

    let output_template = out_dir.join(&config.file_template);
    let mut args: Vec<String> = vec![
        "--newline".into(),
        "--progress".into(),
        "--no-playlist".into(),
        "--ignore-errors".into(), // don't fail whole batch on minor issues; we still check status
        "-o".into(),
        output_template.to_string_lossy().to_string(),
        "--print".into(),
        "after_move:LAZYT_OUT:%(filepath)s".into(),
    ];
    // sensible defaults: best video+audio, merge mp4 when possible
    if !config.ytdlp_args.iter().any(|a| a == "-f" || a == "--format") {
        args.push("-f".into());
        args.push("bv*+ba/b".into());
    }
    for a in &config.ytdlp_args {
        args.push(a.clone());
    }
    args.push(video.url.clone());

    let mut cmd = Command::new(yt_dlp_bin());
    cmd.args(&args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);

    let mut child = cmd.spawn().with_context(|| format!("failed to start {}", yt_dlp_bin()))?;
    let stdout = child.stdout.take().ok_or_else(|| anyhow!("no stdout"))?;
    let stderr = child.stderr.take().ok_or_else(|| anyhow!("no stderr"))?;

    let id = video.id.clone();
    let tx_out = event_tx.clone();
    let id_out = id.clone();
    let out_task = tokio::spawn(async move {
        let mut lines = BufReader::new(stdout).lines();
        let mut last_path: Option<PathBuf> = None;
        while let Ok(Some(line)) = lines.next_line().await {
            if let Some(path) = line.strip_prefix("LAZYT_OUT:") {
                let p = PathBuf::from(path.trim());
                last_path = Some(p);
                continue;
            }
            if let Some(percent) = parse_percent(&line) {
                let _ = tx_out.send(DownloadEvent::Progress {
                    id: id_out.clone(),
                    percent,
                    line: line.clone(),
                });
            } else {
                let _ = tx_out.send(DownloadEvent::Log {
                    id: id_out.clone(),
                    line,
                });
            }
        }
        last_path
    });

    let tx_err = event_tx.clone();
    let id_err = id.clone();
    let err_task = tokio::spawn(async move {
        let mut lines = BufReader::new(stderr).lines();
        let mut last = String::new();
        while let Ok(Some(line)) = lines.next_line().await {
            let _ = tx_err.send(DownloadEvent::Log {
                id: id_err.clone(),
                line: line.clone(),
            });
            last = line;
        }
        last
    });

    let status = child.wait().await.context("waiting for yt-dlp")?;
    let output_path = out_task.await.unwrap_or(None);
    let last_err = err_task.await.unwrap_or_default();

    if status.success() {
        Ok(output_path)
    } else {
        let msg = if last_err.trim().is_empty() {
            format!("yt-dlp exited with status {:?}", status.code())
        } else {
            last_err
        };
        Err(anyhow!(msg))
    }
}

fn parse_percent(line: &str) -> Option<f64> {
    // typical: [download]  42.3% of ...
    let line = line.trim();
    if !line.starts_with("[download]") {
        return None;
    }
    let rest = line.trim_start_matches("[download]").trim();
    let pct_str = rest.split_whitespace().next()?;
    let pct_str = pct_str.strip_suffix('%')?;
    pct_str.parse::<f64>().ok()
}
