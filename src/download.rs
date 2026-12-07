use crate::config::Config;
use crate::youtube::VideoItem;
use anyhow::{Context, Result, anyhow};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::{Semaphore, mpsc};
use tokio::task::JoinHandle;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum JobStatus {
    Queued,
    Downloading,
    Done,
    Failed,
    Canceled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadJob {
    pub video: VideoItem,
    pub preset: String,
    pub status: JobStatus,
    pub progress: f64,
    pub message: String,
    pub output: Option<PathBuf>,
}

impl DownloadJob {
    pub fn new(video: VideoItem, preset: String) -> Self {
        Self {
            video,
            preset,
            status: JobStatus::Queued,
            progress: 0.0,
            message: "queued".to_string(),
            output: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct QueueItem {
    pub video: VideoItem,
    pub preset: String,
}

#[derive(Debug, Clone)]
pub enum DownloadEvent {
    Started {
        id: String,
    },
    Progress {
        id: String,
        percent: f64,
        line: String,
    },
    Log {
        id: String,
        line: String,
    },
    Finished {
        id: String,
        output: Option<PathBuf>,
    },
    Failed {
        id: String,
        error: String,
    },
    Canceled {
        id: String,
    },
}

pub type Handles = Arc<Mutex<HashMap<String, JoinHandle<()>>>>;
pub type CancelSet = Arc<Mutex<HashSet<String>>>;

pub fn new_controls() -> (Handles, CancelSet) {
    (
        Arc::new(Mutex::new(HashMap::new())),
        Arc::new(Mutex::new(HashSet::new())),
    )
}

fn canceled(canceled: &CancelSet, id: &str) -> bool {
    canceled.lock().map(|s| s.contains(id)).unwrap_or(false)
}

fn yt_dlp_bin() -> &'static str {
    if cfg!(windows) {
        "yt-dlp.exe"
    } else {
        "yt-dlp"
    }
}

pub fn spawn_workers(
    config: Config,
    mut rx: mpsc::Receiver<QueueItem>,
    event_tx: mpsc::UnboundedSender<DownloadEvent>,
    handles: Handles,
    canceled_set: CancelSet,
) {
    let sem = Arc::new(Semaphore::new(config.concurrent_downloads.max(1)));
    let config = Arc::new(config);

    tokio::spawn(async move {
        while let Some(item) = rx.recv().await {
            let id = item.video.id.clone();
            if canceled(&canceled_set, &id) {
                let _ = event_tx.send(DownloadEvent::Canceled { id });
                continue;
            }

            let permit = match sem.clone().acquire_owned().await {
                Ok(p) => p,
                Err(_) => break,
            };

            if canceled(&canceled_set, &id) {
                let _ = event_tx.send(DownloadEvent::Canceled { id });
                continue;
            }

            let cfg = config.clone();
            let tx = event_tx.clone();
            let task_handles = handles.clone();
            let task_canceled = canceled_set.clone();
            let task_id = id.clone();

            let handle = tokio::spawn(async move {
                if canceled(&task_canceled, &task_id) {
                    let _ = tx.send(DownloadEvent::Canceled {
                        id: task_id.clone(),
                    });
                    return;
                }

                let _ = tx.send(DownloadEvent::Started {
                    id: task_id.clone(),
                });
                match run_download(&cfg, &item, &tx).await {
                    Ok(output) => {
                        let _ = tx.send(DownloadEvent::Finished {
                            id: task_id.clone(),
                            output,
                        });
                    }
                    Err(e) => {
                        if !canceled(&task_canceled, &task_id) {
                            let _ = tx.send(DownloadEvent::Failed {
                                id: task_id.clone(),
                                error: e.to_string(),
                            });
                        }
                    }
                }

                if let Ok(mut map) = task_handles.lock() {
                    map.remove(&task_id);
                }
                drop(permit);
            });

            if let Ok(mut map) = handles.lock() {
                map.insert(id, handle);
            }
        }
    });
}

async fn run_download(
    config: &Config,
    item: &QueueItem,
    event_tx: &mpsc::UnboundedSender<DownloadEvent>,
) -> Result<Option<PathBuf>> {
    let out_dir = config.expanded_download_dir();
    std::fs::create_dir_all(&out_dir)
        .with_context(|| format!("creating download dir {}", out_dir.display()))?;

    let output_template = out_dir.join(&config.file_template);
    let mut args: Vec<String> = vec![
        "--newline".to_string(),
        "--progress".to_string(),
        "--no-playlist".to_string(),
        "--no-warnings".to_string(),
        "-o".to_string(),
        output_template.to_string_lossy().to_string(),
        "--print".to_string(),
        "after_move:LAZYT_OUT:%(filepath)s".to_string(),
    ];

    args.extend(config.preset_args(&item.preset));
    args.extend(config.ytdlp_args.iter().cloned());
    args.push(item.video.url.clone());

    let mut cmd = Command::new(yt_dlp_bin());
    cmd.args(&args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);

    let mut child = cmd
        .spawn()
        .with_context(|| format!("failed to start {}", yt_dlp_bin()))?;
    let stdout = child.stdout.take().ok_or_else(|| anyhow!("no stdout"))?;
    let stderr = child.stderr.take().ok_or_else(|| anyhow!("no stderr"))?;

    let id = item.video.id.clone();
    let tx_out = event_tx.clone();
    let id_out = id.clone();
    let out_task = tokio::spawn(async move {
        let mut lines = BufReader::new(stdout).lines();
        let mut last_path = None;
        while let Ok(Some(line)) = lines.next_line().await {
            if let Some(path) = line.strip_prefix("LAZYT_OUT:") {
                last_path = Some(PathBuf::from(path.trim()));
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
    let line = line.trim();
    if !line.starts_with("[download]") {
        return None;
    }
    let rest = line.trim_start_matches("[download]").trim();
    let pct = rest.split_whitespace().next()?.strip_suffix('%')?;
    pct.parse::<f64>().ok()
}
