use crate::config::Config;
use crate::download::{self, DownloadEvent, DownloadJob, JobStatus};
use crate::youtube::{self, VideoItem};
use anyhow::Result;
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::{backend::Backend, Terminal};
use std::collections::HashSet;
use std::time::Duration;
use tokio::sync::mpsc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Videos,
    Staged,
    Downloads,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputMode {
    Normal,
    Url,
    Filter,
}

pub enum FetchResult {
    Ok { source: String, items: Vec<VideoItem> },
    Err(String),
}

pub struct App {
    pub config: Config,
    pub focus: Focus,
    pub mode: InputMode,
    pub input: String,
    pub filter: String,
    pub source_title: String,
    pub videos: Vec<VideoItem>,
    pub selected: usize,          // index in filtered videos view
    pub staged: Vec<VideoItem>,   // basket
    pub staged_selected: usize,
    pub downloads: Vec<DownloadJob>,
    pub downloads_selected: usize,
    pub status: String,
    pub busy_fetch: bool,
    pub should_quit: bool,

    // channels
    pub fetch_rx: mpsc::UnboundedReceiver<FetchResult>,
    pub fetch_tx: mpsc::UnboundedSender<FetchResult>,
    pub dl_event_rx: mpsc::UnboundedReceiver<DownloadEvent>,
    pub dl_event_tx: mpsc::UnboundedSender<DownloadEvent>,
    pub dl_job_tx: Option<mpsc::Sender<VideoItem>>,
}

impl App {
    pub fn new(config: Config) -> Self {
        let (fetch_tx, fetch_rx) = mpsc::unbounded_channel();
        let (dl_event_tx, dl_event_rx) = mpsc::unbounded_channel();
        Self {
            config,
            focus: Focus::Videos,
            mode: InputMode::Normal,
            input: String::new(),
            filter: String::new(),
            source_title: String::new(),
            videos: Vec::new(),
            selected: 0,
            staged: Vec::new(),
            staged_selected: 0,
            downloads: Vec::new(),
            downloads_selected: 0,
            status: "Press 'a' to add a YouTube URL/channel/playlist. '/' to filter. '?' for help.".to_string(),
            busy_fetch: false,
            should_quit: false,
            fetch_rx,
            fetch_tx,
            dl_event_rx,
            dl_event_tx,
            dl_job_tx: None,
        }
    }

    pub fn staged_ids(&self) -> HashSet<String> {
        self.staged.iter().map(|v| v.id.clone()).collect()
    }

    pub fn filtered_indices(&self) -> Vec<usize> {
        let f = self.filter.to_lowercase();
        self.videos
            .iter()
            .enumerate()
            .filter(|(_, v)| {
                if f.is_empty() {
                    return true;
                }
                v.title.to_lowercase().contains(&f) || v.channel.to_lowercase().contains(&f)
            })
            .map(|(i, _)| i)
            .collect()
    }

    pub fn filtered_len(&self) -> usize {
        self.filtered_indices().len()
    }

    pub fn current_video(&self) -> Option<&VideoItem> {
        let indices = self.filtered_indices();
        let idx = *indices.get(self.selected)?;
        self.videos.get(idx)
    }

    fn ensure_selected_in_bounds(&mut self) {
        let len = self.filtered_len();
        if len == 0 {
            self.selected = 0;
        } else if self.selected >= len {
            self.selected = len - 1;
        }
        if self.staged.is_empty() {
            self.staged_selected = 0;
        } else if self.staged_selected >= self.staged.len() {
            self.staged_selected = self.staged.len() - 1;
        }
        if self.downloads.is_empty() {
            self.downloads_selected = 0;
        } else if self.downloads_selected >= self.downloads.len() {
            self.downloads_selected = self.downloads.len() - 1;
        }
    }

    pub async fn run<B: Backend>(&mut self, terminal: &mut Terminal<B>) -> Result<()>
    where
        B::Error: Send + Sync + 'static,
    {
        loop {
            self.drain_events();
            terminal.draw(|f| crate::ui::draw(f, self)).map_err(|e| anyhow::anyhow!(e.to_string()))?;

            if self.should_quit {
                return Ok(());
            }

            if event::poll(Duration::from_millis(100))? {
                match event::read()? {
                    Event::Key(key) if key.kind == KeyEventKind::Press => {
                        self.on_key(key).await;
                    }
                    Event::Resize(_, _) => {}
                    _ => {}
                }
            }
        }
    }

    fn drain_events(&mut self) {
        while let Ok(res) = self.fetch_rx.try_recv() {
            self.busy_fetch = false;
            match res {
                FetchResult::Ok { source, items } => {
                    let count = items.len();
                    self.source_title = source.clone();
                    self.videos = items;
                    self.selected = 0;
                    self.status = format!("Loaded {count} items from: {source}");
                }
                FetchResult::Err(e) => {
                    self.status = format!("Fetch error: {e}");
                }
            }
        }

        while let Ok(ev) = self.dl_event_rx.try_recv() {
            self.apply_download_event(ev);
        }
        self.ensure_selected_in_bounds();
    }

    fn apply_download_event(&mut self, ev: DownloadEvent) {
        match ev {
            DownloadEvent::Started { id } => {
                if let Some(j) = self.downloads.iter_mut().find(|j| j.video.id == id) {
                    j.status = JobStatus::Downloading;
                    j.message = "starting...".to_string();
                }
            }
            DownloadEvent::Progress { id, percent, line } => {
                if let Some(j) = self.downloads.iter_mut().find(|j| j.video.id == id) {
                    j.status = JobStatus::Downloading;
                    j.progress = percent;
                    j.message = line;
                }
            }
            DownloadEvent::Log { id, line } => {
                if let Some(j) = self.downloads.iter_mut().find(|j| j.video.id == id) {
                    // keep last meaningful line as message, but don't overwrite progress badly
                    if !line.trim().is_empty() && j.status == JobStatus::Downloading {
                        // only keep if it looks informative
                        if line.contains("[download]") || line.contains("[Merger]") || line.contains("[ExtractAudio]") {
                            j.message = line;
                        }
                    }
                }
            }
            DownloadEvent::Finished { id, output } => {
                if let Some(j) = self.downloads.iter_mut().find(|j| j.video.id == id) {
                    j.status = JobStatus::Done;
                    j.progress = 100.0;
                    j.output = output.clone();
                    j.message = match output {
                        Some(p) => format!("saved: {}", p.display()),
                        None => "done".to_string(),
                    };
                }
                self.status = "Download finished.".to_string();
            }
            DownloadEvent::Failed { id, error } => {
                if let Some(j) = self.downloads.iter_mut().find(|j| j.video.id == id) {
                    j.status = JobStatus::Failed;
                    j.message = error.clone();
                }
                self.status = format!("Download failed: {error}");
            }
        }
    }

    async fn on_key(&mut self, key: KeyEvent) {
        match self.mode {
            InputMode::Url => self.on_url_key(key).await,
            InputMode::Filter => self.on_filter_key(key),
            InputMode::Normal => self.on_normal_key(key).await,
        }
    }

    async fn on_url_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.mode = InputMode::Normal;
                self.input.clear();
                self.status = "Canceled.".to_string();
            }
            KeyCode::Enter => {
                let url = self.input.trim().to_string();
                self.input.clear();
                self.mode = InputMode::Normal;
                if url.is_empty() {
                    self.status = "Empty URL.".to_string();
                    return;
                }
                self.start_fetch(url).await;
            }
            KeyCode::Backspace => {
                self.input.pop();
            }
            KeyCode::Char(c) => {
                if key.modifiers.contains(KeyModifiers::CONTROL) && c == 'u' {
                    self.input.clear();
                } else if !key.modifiers.contains(KeyModifiers::CONTROL) {
                    self.input.push(c);
                }
            }
            _ => {}
        }
    }

    fn on_filter_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.mode = InputMode::Normal;
                self.filter.clear();
                self.selected = 0;
                self.status = "Filter cleared.".to_string();
            }
            KeyCode::Enter => {
                self.mode = InputMode::Normal;
                self.status = if self.filter.is_empty() {
                    "Filter cleared.".to_string()
                } else {
                    format!("Filter: {}", self.filter)
                };
            }
            KeyCode::Backspace => {
                self.filter.pop();
                self.selected = 0;
            }
            KeyCode::Char(c) => {
                if key.modifiers.contains(KeyModifiers::CONTROL) && c == 'u' {
                    self.filter.clear();
                } else if !key.modifiers.contains(KeyModifiers::CONTROL) {
                    self.filter.push(c);
                    self.selected = 0;
                }
            }
            _ => {}
        }
    }

    async fn start_fetch(&mut self, url: String) {
        if self.busy_fetch {
            self.status = "Already fetching...".to_string();
            return;
        }
        self.busy_fetch = true;
        self.status = format!("Fetching: {url} ...");
        let tx = self.fetch_tx.clone();
        tokio::spawn(async move {
            let res = youtube::fetch_source(&url).await;
            let msg = match res {
                Ok((source, items)) => FetchResult::Ok { source, items },
                Err(e) => FetchResult::Err(format!("{e:#}")),
            };
            let _ = tx.send(msg);
        });
    }

    fn ensure_dl_worker(&mut self) {
        if self.dl_job_tx.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel::<VideoItem>(256);
        download::spawn_workers(self.config.clone(), rx, self.dl_event_tx.clone());
        self.dl_job_tx = Some(tx);
    }

    fn toggle_stage_current(&mut self) {
        let Some(video) = self.current_video().cloned() else {
            return;
        };
        if let Some(pos) = self.staged.iter().position(|v| v.id == video.id) {
            self.staged.remove(pos);
            self.status = format!("Unstaged: {}", video.title);
        } else {
            self.status = format!("Staged: {}", video.title);
            self.staged.push(video);
        }
        self.ensure_selected_in_bounds();
    }

    fn stage_all_visible(&mut self) {
        let indices = self.filtered_indices();
        let staged_ids = self.staged_ids();
        let mut added = 0usize;
        for idx in indices {
            if let Some(v) = self.videos.get(idx) {
                if !staged_ids.contains(&v.id) {
                    self.staged.push(v.clone());
                    added += 1;
                }
            }
        }
        self.status = format!("Staged {added} more (total staged: {}).", self.staged.len());
    }

    fn unstage_all(&mut self) {
        let n = self.staged.len();
        self.staged.clear();
        self.staged_selected = 0;
        self.status = format!("Cleared staging ({n} removed).");
    }

    fn remove_staged_selected(&mut self) {
        if self.staged.is_empty() {
            return;
        }
        let idx = self.staged_selected.min(self.staged.len() - 1);
        let v = self.staged.remove(idx);
        self.ensure_selected_in_bounds();
        self.status = format!("Removed from staging: {}", v.title);
    }

    fn enqueue_staged(&mut self) {
        if self.staged.is_empty() {
            self.status = "Staging is empty. Select videos with Space first.".to_string();
            return;
        }
        self.ensure_dl_worker();
        let Some(tx) = self.dl_job_tx.clone() else { return; };

        let mut queued = 0usize;
        // drain staged into downloads
        let items: Vec<VideoItem> = std::mem::take(&mut self.staged);
        self.staged_selected = 0;
        for video in items {
            // avoid duplicate active jobs
            if self.downloads.iter().any(|j| j.video.id == video.id && (j.status == JobStatus::Queued || j.status == JobStatus::Downloading)) {
                continue;
            }
            let job = DownloadJob::new(video.clone());
            self.downloads.push(job);
            match tx.try_send(video.clone()) {
                Ok(_) => queued += 1,
                Err(mpsc::error::TrySendError::Full(v)) => {
                    // fall back to blocking send via spawn
                    let tx2 = tx.clone();
                    tokio::spawn(async move { let _ = tx2.send(v).await; });
                    queued += 1;
                }
                Err(mpsc::error::TrySendError::Closed(_)) => {
                    self.status = "Download worker is not running.".to_string();
                    break;
                }
            }
        }
        self.status = format!("Queued {queued} download(s).");
        self.focus = Focus::Downloads;
    }

    fn clear_finished_downloads(&mut self) {
        let before = self.downloads.len();
        self.downloads.retain(|j| matches!(j.status, JobStatus::Queued | JobStatus::Downloading));
        let removed = before - self.downloads.len();
        self.ensure_selected_in_bounds();
        self.status = format!("Cleared {removed} finished/failed downloads.");
    }

    async fn on_normal_key(&mut self, key: KeyEvent) {
        // global quit
        if key.code == KeyCode::Char('q') && !key.modifiers.contains(KeyModifiers::CONTROL) {
            self.should_quit = true;
            return;
        }
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.should_quit = true;
            return;
        }

        match key.code {
            KeyCode::Tab => {
                self.focus = match self.focus {
                    Focus::Videos => Focus::Staged,
                    Focus::Staged => Focus::Downloads,
                    Focus::Downloads => Focus::Videos,
                };
            }
            KeyCode::BackTab => {
                self.focus = match self.focus {
                    Focus::Videos => Focus::Downloads,
                    Focus::Staged => Focus::Videos,
                    Focus::Downloads => Focus::Staged,
                };
            }
            KeyCode::Char('a') => {
                self.mode = InputMode::Url;
                self.input.clear();
                self.status = "Paste/type URL (channel/playlist/video) and press Enter. Esc to cancel.".to_string();
            }
            KeyCode::Char('/') => {
                self.mode = InputMode::Filter;
                self.status = "Filter videos by name. Enter to apply, Esc to clear.".to_string();
            }
            KeyCode::Char('d') => {
                self.enqueue_staged();
            }
            KeyCode::Char('S') => {
                self.stage_all_visible();
            }
            KeyCode::Char('U') => {
                self.unstage_all();
            }
            KeyCode::Char('c') => {
                self.clear_finished_downloads();
            }
            KeyCode::Char('?') => {
                self.status = "a:add URL  /:filter  j/k:move  Space:stage/unstage  S:stage all visible  U:clear staging  d:download staged  Tab:switch pane  x:remove staged  c:clear done  q:quit".to_string();
            }
            _ => self.on_focus_key(key),
        }
    }

    fn on_focus_key(&mut self, key: KeyEvent) {
        match self.focus {
            Focus::Videos => self.on_videos_key(key),
            Focus::Staged => self.on_staged_key(key),
            Focus::Downloads => self.on_downloads_key(key),
        }
    }

    fn on_videos_key(&mut self, key: KeyEvent) {
        let len = self.filtered_len();
        match key.code {
            KeyCode::Down | KeyCode::Char('j') => {
                if len > 0 && self.selected + 1 < len { self.selected += 1; }
            }
            KeyCode::Up | KeyCode::Char('k') => {
                if self.selected > 0 { self.selected -= 1; }
            }
            KeyCode::Home | KeyCode::Char('g') => { self.selected = 0; }
            KeyCode::End | KeyCode::Char('G') => { if len > 0 { self.selected = len - 1; } }
            KeyCode::Char(' ') | KeyCode::Enter => {
                self.toggle_stage_current();
            }
            _ => {}
        }
    }

    fn on_staged_key(&mut self, key: KeyEvent) {
        let len = self.staged.len();
        match key.code {
            KeyCode::Down | KeyCode::Char('j') => {
                if len > 0 && self.staged_selected + 1 < len { self.staged_selected += 1; }
            }
            KeyCode::Up | KeyCode::Char('k') => {
                if self.staged_selected > 0 { self.staged_selected -= 1; }
            }
            KeyCode::Home | KeyCode::Char('g') => { self.staged_selected = 0; }
            KeyCode::End | KeyCode::Char('G') => { if len > 0 { self.staged_selected = len - 1; } }
            KeyCode::Char(' ') | KeyCode::Enter | KeyCode::Char('x') | KeyCode::Delete => {
                self.remove_staged_selected();
            }
            _ => {}
        }
    }

    fn on_downloads_key(&mut self, key: KeyEvent) {
        let len = self.downloads.len();
        match key.code {
            KeyCode::Down | KeyCode::Char('j') => {
                if len > 0 && self.downloads_selected + 1 < len { self.downloads_selected += 1; }
            }
            KeyCode::Up | KeyCode::Char('k') => {
                if self.downloads_selected > 0 { self.downloads_selected -= 1; }
            }
            KeyCode::Home | KeyCode::Char('g') => { self.downloads_selected = 0; }
            KeyCode::End | KeyCode::Char('G') => { if len > 0 { self.downloads_selected = len - 1; } }
            _ => {}
        }
    }
}
