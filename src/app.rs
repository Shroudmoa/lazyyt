use crate::config::{Config, QualityPreset};
use crate::download::{self, DownloadEvent, DownloadJob, JobStatus, QueueItem};
use crate::state::State;
use crate::youtube::{self, VideoItem};
use anyhow::Result;
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::{Terminal, backend::Backend};
use std::collections::HashSet;
use std::time::Duration;
use tokio::sync::mpsc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Sources,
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
    Ok {
        url: String,
        source: String,
        items: Vec<VideoItem>,
    },
    Err(String),
}

pub struct App {
    pub config: Config,
    pub state: State,
    pub focus: Focus,
    pub mode: InputMode,
    pub input: String,
    pub filter: String,
    pub source_title: String,
    pub videos: Vec<VideoItem>,
    pub selected: usize,
    pub staged: Vec<VideoItem>,
    pub staged_selected: usize,
    pub downloads: Vec<DownloadJob>,
    pub downloads_selected: usize,
    pub sources_selected: usize,
    pub preset_index: usize,
    pub status: String,
    pub busy_fetch: bool,
    pub should_quit: bool,

    pub fetch_rx: mpsc::UnboundedReceiver<FetchResult>,
    pub fetch_tx: mpsc::UnboundedSender<FetchResult>,
    pub dl_event_rx: mpsc::UnboundedReceiver<DownloadEvent>,
    pub dl_event_tx: mpsc::UnboundedSender<DownloadEvent>,
    pub dl_job_tx: Option<mpsc::Sender<QueueItem>>,
    pub handles: download::Handles,
    pub canceled: download::CancelSet,
}

impl App {
    pub fn new(config: Config) -> Self {
        let mut config = config;
        if config.presets.is_empty() {
            config.presets = Config::default().presets;
        }

        let mut state = State::load();
        let mut downloads: Vec<DownloadJob> = std::mem::take(&mut state.queue);
        for job in &mut downloads {
            if job.status == JobStatus::Downloading {
                job.status = JobStatus::Queued;
                job.progress = 0.0;
                job.message = "queued".to_string();
            }
        }
        let staged = std::mem::take(&mut state.staged);

        let source_title = state
            .active_source
            .as_ref()
            .and_then(|url| state.sources.iter().find(|s| &s.url == url))
            .map(|s| s.title.clone())
            .unwrap_or_default();

        let sources_selected = state
            .active_source
            .as_ref()
            .and_then(|url| state.sources.iter().position(|s| &s.url == url))
            .unwrap_or(0);

        let downloads_selected = downloads
            .iter()
            .position(|j| matches!(j.status, JobStatus::Queued | JobStatus::Downloading))
            .unwrap_or(0);

        let (fetch_tx, fetch_rx) = mpsc::unbounded_channel();
        let (dl_event_tx, dl_event_rx) = mpsc::unbounded_channel();
        let (handles, canceled) = download::new_controls();

        let status = if state.sources.is_empty() {
            "a: add URL  /: filter  f: format  Tab: panes  q: quit".to_string()
        } else {
            format!(
                "{} source(s), {} queued  |  a: add URL  /: filter  f: format  q: quit",
                state.sources.len(),
                downloads
                    .iter()
                    .filter(|j| j.status == JobStatus::Queued)
                    .count()
            )
        };

        let mut app = Self {
            config,
            state,
            focus: Focus::Videos,
            mode: InputMode::Normal,
            input: String::new(),
            filter: String::new(),
            source_title,
            videos: Vec::new(),
            selected: 0,
            staged,
            staged_selected: 0,
            downloads,
            downloads_selected,
            sources_selected,
            preset_index: 0,
            status,
            busy_fetch: false,
            should_quit: false,
            fetch_rx,
            fetch_tx,
            dl_event_rx,
            dl_event_tx,
            dl_job_tx: None,
            handles,
            canceled,
        };

        app.ensure_dl_worker();
        app.restore_queue();
        app
    }

    pub fn current_preset(&self) -> &QualityPreset {
        &self.config.presets[self.preset_index.min(self.config.presets.len() - 1)]
    }

    pub fn is_downloaded(&self, id: &str) -> bool {
        self.state.downloaded.iter().any(|d| d == id)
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
                f.is_empty()
                    || v.title.to_lowercase().contains(&f)
                    || v.channel.to_lowercase().contains(&f)
            })
            .map(|(i, _)| i)
            .collect()
    }

    pub fn filtered_len(&self) -> usize {
        self.filtered_indices().len()
    }

    pub fn current_video(&self) -> Option<&VideoItem> {
        let idx = *self.filtered_indices().get(self.selected)?;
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

        if self.state.sources.is_empty() {
            self.sources_selected = 0;
        } else if self.sources_selected >= self.state.sources.len() {
            self.sources_selected = self.state.sources.len() - 1;
        }

        if self.preset_index >= self.config.presets.len() {
            self.preset_index = 0;
        }
    }

    fn sync_state(&self) -> State {
        let mut state = self.state.clone();
        state.staged = self.staged.clone();
        state.queue = self.downloads.clone();
        state
    }

    fn save_state(&self) {
        let _ = self.sync_state().save();
    }

    fn restore_queue(&mut self) {
        let queued: Vec<QueueItem> = self
            .downloads
            .iter()
            .filter(|j| j.status == JobStatus::Queued)
            .map(|j| QueueItem {
                video: j.video.clone(),
                preset: j.preset.clone(),
            })
            .collect();
        for item in queued {
            self.submit(item.video, item.preset);
        }
    }

    pub async fn run<B: Backend>(&mut self, terminal: &mut Terminal<B>) -> Result<()>
    where
        B::Error: Send + Sync + 'static,
    {
        loop {
            self.drain_events();
            terminal
                .draw(|f| crate::ui::draw(f, self))
                .map_err(|e| anyhow::anyhow!(e.to_string()))?;

            if self.should_quit {
                self.save_state();
                return Ok(());
            }

            if event::poll(Duration::from_millis(100))? {
                match event::read()? {
                    Event::Key(key) if key.kind == KeyEventKind::Press => self.on_key(key),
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
                FetchResult::Ok { url, source, items } => {
                    let count = items.len();
                    self.state.upsert_source(&url, &source);
                    self.source_title = source.clone();
                    self.videos = items;
                    self.selected = 0;
                    self.status = format!("Loaded {count} videos from {source}");
                    self.save_state();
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
                    j.message = "starting".to_string();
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
                if let Some(j) = self.downloads.iter_mut().find(|j| j.video.id == id)
                    && !line.trim().is_empty()
                    && j.status == JobStatus::Downloading
                    && (line.contains("[download]")
                        || line.contains("[Merger]")
                        || line.contains("[ExtractAudio]"))
                {
                    j.message = line;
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
                self.state.mark_downloaded(&id);
                self.status = "Download finished".to_string();
                self.save_state();
            }
            DownloadEvent::Failed { id, error } => {
                if let Some(j) = self.downloads.iter_mut().find(|j| j.video.id == id) {
                    j.status = JobStatus::Failed;
                    j.message = error.clone();
                }
                self.status = format!("Download failed: {error}");
                self.save_state();
            }
            DownloadEvent::Canceled { id } => {
                if let Some(j) = self.downloads.iter_mut().find(|j| j.video.id == id) {
                    j.status = JobStatus::Canceled;
                    j.message = "canceled".to_string();
                }
                if let Ok(mut set) = self.canceled.lock() {
                    set.remove(&id);
                }
                self.status = "Download canceled".to_string();
                self.save_state();
            }
        }
    }

    fn on_key(&mut self, key: KeyEvent) {
        match self.mode {
            InputMode::Url => self.on_url_key(key),
            InputMode::Filter => self.on_filter_key(key),
            InputMode::Normal => self.on_normal_key(key),
        }
    }

    fn on_url_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.mode = InputMode::Normal;
                self.input.clear();
                self.status = "Canceled".to_string();
            }
            KeyCode::Enter => {
                let url = self.input.trim().to_string();
                self.input.clear();
                self.mode = InputMode::Normal;
                if url.is_empty() {
                    self.status = "Empty URL".to_string();
                    return;
                }
                self.start_fetch(url);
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
                self.status = "Filter cleared".to_string();
            }
            KeyCode::Enter => {
                self.mode = InputMode::Normal;
                self.status = if self.filter.is_empty() {
                    "Filter cleared".to_string()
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

    fn start_fetch(&mut self, url: String) {
        if self.busy_fetch {
            self.status = "Already fetching".to_string();
            return;
        }
        self.busy_fetch = true;
        self.status = format!("Fetching {url}");
        let tx = self.fetch_tx.clone();
        let fetch_url = url.clone();
        tokio::spawn(async move {
            let res = youtube::fetch_source(&fetch_url).await;
            let msg = match res {
                Ok((source, items)) => FetchResult::Ok {
                    url: fetch_url,
                    source,
                    items,
                },
                Err(e) => FetchResult::Err(format!("{e:#}")),
            };
            let _ = tx.send(msg);
        });
    }

    fn ensure_dl_worker(&mut self) {
        if self.dl_job_tx.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel::<QueueItem>(256);
        download::spawn_workers(
            self.config.clone(),
            rx,
            self.dl_event_tx.clone(),
            self.handles.clone(),
            self.canceled.clone(),
        );
        self.dl_job_tx = Some(tx);
    }

    fn submit(&mut self, video: VideoItem, preset: String) -> bool {
        let Some(tx) = self.dl_job_tx.clone() else {
            return false;
        };
        match tx.try_send(QueueItem { video, preset }) {
            Ok(()) => true,
            Err(mpsc::error::TrySendError::Full(item)) => {
                let tx = tx.clone();
                tokio::spawn(async move {
                    let _ = tx.send(item).await;
                });
                true
            }
            Err(mpsc::error::TrySendError::Closed(_)) => false,
        }
    }

    fn toggle_stage_current(&mut self) {
        let Some(video) = self.current_video().cloned() else {
            return;
        };
        if let Some(pos) = self.staged.iter().position(|v| v.id == video.id) {
            self.staged.remove(pos);
            self.status = format!("Unstaged {}", video.title);
        } else {
            self.staged.push(video.clone());
            self.status = format!("Staged {}", video.title);
        }
        self.save_state();
        self.ensure_selected_in_bounds();
    }

    fn stage_all_visible(&mut self) {
        let indices = self.filtered_indices();
        let staged_ids = self.staged_ids();
        let mut added = 0;
        for idx in indices {
            if let Some(v) = self.videos.get(idx)
                && !staged_ids.contains(&v.id)
            {
                self.staged.push(v.clone());
                added += 1;
            }
        }
        self.status = format!("Staged {added} more, total {}", self.staged.len());
        self.save_state();
    }

    fn unstage_all(&mut self) {
        let n = self.staged.len();
        self.staged.clear();
        self.staged_selected = 0;
        self.status = format!("Cleared staging ({n})");
        self.save_state();
    }

    fn remove_staged_selected(&mut self) {
        if self.staged.is_empty() {
            return;
        }
        let idx = self.staged_selected.min(self.staged.len() - 1);
        let v = self.staged.remove(idx);
        self.status = format!("Removed from staging: {}", v.title);
        self.save_state();
        self.ensure_selected_in_bounds();
    }

    fn enqueue_staged(&mut self) {
        if self.staged.is_empty() {
            self.status = "Staging is empty".to_string();
            return;
        }
        self.ensure_dl_worker();
        let preset = self.current_preset().name.clone();
        let items: Vec<VideoItem> = std::mem::take(&mut self.staged);
        self.staged_selected = 0;
        let mut queued = 0;
        for video in items {
            let active = self.downloads.iter().any(|j| {
                j.video.id == video.id
                    && matches!(j.status, JobStatus::Queued | JobStatus::Downloading)
            });
            if active {
                continue;
            }
            self.downloads
                .push(DownloadJob::new(video.clone(), preset.clone()));
            if self.submit(video, preset.clone()) {
                queued += 1;
            }
        }
        self.status = format!("Queued {queued} download(s) with {preset}");
        self.focus = Focus::Downloads;
        self.save_state();
    }

    fn cancel_selected_download(&mut self) {
        let Some(job) = self.downloads.get(self.downloads_selected) else {
            return;
        };
        if !matches!(job.status, JobStatus::Queued | JobStatus::Downloading) {
            self.status = "Selected download is not active".to_string();
            return;
        }
        let id = job.video.id.clone();
        let is_downloading = job.status == JobStatus::Downloading;

        if let Ok(mut set) = self.canceled.lock() {
            set.insert(id.clone());
        }
        if is_downloading {
            let mut removed = false;
            if let Ok(mut map) = self.handles.lock()
                && let Some(handle) = map.remove(&id)
            {
                removed = true;
                handle.abort();
                let set = self.canceled.clone();
                let cancel_id = id.clone();
                tokio::spawn(async move {
                    let _ = handle.await;
                    if let Ok(mut set) = set.lock() {
                        set.remove(&cancel_id);
                    }
                });
            }
            if !removed && let Ok(mut set) = self.canceled.lock() {
                set.remove(&id);
            }
        }
        if let Some(j) = self.downloads.get_mut(self.downloads_selected) {
            j.status = JobStatus::Canceled;
            j.message = "canceled".to_string();
        }
        self.status = "Download canceled".to_string();
        self.save_state();
    }

    fn retry_selected_download(&mut self) {
        let Some(job) = self.downloads.get(self.downloads_selected) else {
            return;
        };
        if !matches!(job.status, JobStatus::Failed | JobStatus::Canceled) {
            self.status = "Only failed or canceled jobs can be retried".to_string();
            return;
        }
        let id = job.video.id.clone();
        let video = job.video.clone();
        let preset = job.preset.clone();

        if let Ok(set) = self.canceled.lock()
            && set.contains(&id)
        {
            self.status = "Cancellation pending; retry again shortly".to_string();
            return;
        }
        if let Some(j) = self.downloads.get_mut(self.downloads_selected) {
            j.status = JobStatus::Queued;
            j.progress = 0.0;
            j.message = "queued".to_string();
            j.output = None;
        }
        if self.submit(video, preset.clone()) {
            self.status = format!("Retry queued with {preset}");
        } else {
            self.status = "Download worker is not running".to_string();
        }
        self.save_state();
    }

    fn clear_finished_downloads(&mut self) {
        let before = self.downloads.len();
        self.downloads
            .retain(|j| matches!(j.status, JobStatus::Queued | JobStatus::Downloading));
        let removed = before - self.downloads.len();
        self.ensure_selected_in_bounds();
        self.status = format!("Cleared {removed} finished downloads");
        self.save_state();
    }

    fn cycle_preset(&mut self, reverse: bool) {
        let len = self.config.presets.len();
        if len == 0 {
            return;
        }
        if reverse {
            self.preset_index = (self.preset_index + len - 1) % len;
        } else {
            self.preset_index = (self.preset_index + 1) % len;
        }
        self.status = format!("Format: {}", self.current_preset().name);
    }

    fn load_selected_source(&mut self) {
        let Some(source) = self.state.sources.get(self.sources_selected) else {
            return;
        };
        let url = source.url.clone();
        self.source_title = source.title.clone();
        self.start_fetch(url);
    }

    fn remove_selected_source(&mut self) {
        let Some(source) = self.state.sources.get(self.sources_selected) else {
            return;
        };
        let url = source.url.clone();
        let was_active = self.state.active_source.as_deref() == Some(&url);
        self.state.remove_source(&url);
        if was_active {
            self.videos.clear();
            self.source_title.clear();
            self.selected = 0;
        }
        self.status = format!("Removed source {}", url);
        self.save_state();
        self.ensure_selected_in_bounds();
    }

    fn on_normal_key(&mut self, key: KeyEvent) {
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
                    Focus::Sources => Focus::Videos,
                    Focus::Videos => Focus::Staged,
                    Focus::Staged => Focus::Downloads,
                    Focus::Downloads => Focus::Sources,
                };
            }
            KeyCode::BackTab => {
                self.focus = match self.focus {
                    Focus::Sources => Focus::Downloads,
                    Focus::Videos => Focus::Sources,
                    Focus::Staged => Focus::Videos,
                    Focus::Downloads => Focus::Staged,
                };
            }
            KeyCode::Char('a') => {
                self.mode = InputMode::Url;
                self.input.clear();
                self.status = "Paste URL and press Enter".to_string();
            }
            KeyCode::Char('/') => {
                self.mode = InputMode::Filter;
                self.status = "Filter by name".to_string();
            }
            KeyCode::Char('d') => self.enqueue_staged(),
            KeyCode::Char('S') => self.stage_all_visible(),
            KeyCode::Char('U') => self.unstage_all(),
            KeyCode::Char('c') => self.clear_finished_downloads(),
            KeyCode::Char('f') => self.cycle_preset(false),
            KeyCode::Char('F') => self.cycle_preset(true),
            KeyCode::Char('?') => {
                self.status = "a:add  /:filter  f/F:format  Space:stage  S:stage all  U:clear stage  d:download  Tab:panes  x:remove/cancel  r:retry  c:clear done  q:quit".to_string();
            }
            _ => self.on_focus_key(key),
        }
    }

    fn on_focus_key(&mut self, key: KeyEvent) {
        match self.focus {
            Focus::Sources => self.on_sources_key(key),
            Focus::Videos => self.on_videos_key(key),
            Focus::Staged => self.on_staged_key(key),
            Focus::Downloads => self.on_downloads_key(key),
        }
    }

    fn on_sources_key(&mut self, key: KeyEvent) {
        let len = self.state.sources.len();
        match key.code {
            KeyCode::Down | KeyCode::Char('j') => {
                if len > 0 && self.sources_selected + 1 < len {
                    self.sources_selected += 1;
                }
            }
            KeyCode::Up | KeyCode::Char('k') => {
                if self.sources_selected > 0 {
                    self.sources_selected -= 1;
                }
            }
            KeyCode::Home | KeyCode::Char('g') => self.sources_selected = 0,
            KeyCode::End | KeyCode::Char('G') => {
                if len > 0 {
                    self.sources_selected = len - 1;
                }
            }
            KeyCode::Enter => self.load_selected_source(),
            KeyCode::Char('x') | KeyCode::Delete => self.remove_selected_source(),
            _ => {}
        }
    }

    fn on_videos_key(&mut self, key: KeyEvent) {
        let len = self.filtered_len();
        match key.code {
            KeyCode::Down | KeyCode::Char('j') => {
                if len > 0 && self.selected + 1 < len {
                    self.selected += 1;
                }
            }
            KeyCode::Up | KeyCode::Char('k') => {
                if self.selected > 0 {
                    self.selected -= 1;
                }
            }
            KeyCode::Home | KeyCode::Char('g') => self.selected = 0,
            KeyCode::End | KeyCode::Char('G') => {
                if len > 0 {
                    self.selected = len - 1;
                }
            }
            KeyCode::Char(' ') | KeyCode::Enter => self.toggle_stage_current(),
            _ => {}
        }
    }

    fn on_staged_key(&mut self, key: KeyEvent) {
        let len = self.staged.len();
        match key.code {
            KeyCode::Down | KeyCode::Char('j') => {
                if len > 0 && self.staged_selected + 1 < len {
                    self.staged_selected += 1;
                }
            }
            KeyCode::Up | KeyCode::Char('k') => {
                if self.staged_selected > 0 {
                    self.staged_selected -= 1;
                }
            }
            KeyCode::Home | KeyCode::Char('g') => self.staged_selected = 0,
            KeyCode::End | KeyCode::Char('G') => {
                if len > 0 {
                    self.staged_selected = len - 1;
                }
            }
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
                if len > 0 && self.downloads_selected + 1 < len {
                    self.downloads_selected += 1;
                }
            }
            KeyCode::Up | KeyCode::Char('k') => {
                if self.downloads_selected > 0 {
                    self.downloads_selected -= 1;
                }
            }
            KeyCode::Home | KeyCode::Char('g') => self.downloads_selected = 0,
            KeyCode::End | KeyCode::Char('G') => {
                if len > 0 {
                    self.downloads_selected = len - 1;
                }
            }
            KeyCode::Char('x') | KeyCode::Delete => self.cancel_selected_download(),
            KeyCode::Char('r') => self.retry_selected_download(),
            _ => {}
        }
    }
}
