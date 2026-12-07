use crate::app::{App, Focus, InputMode};
use crate::download::JobStatus;
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, List, ListItem, ListState, Paragraph, Wrap},
};

pub fn draw(f: &mut Frame, app: &App) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(8),
            Constraint::Length(9),
            Constraint::Length(3),
        ])
        .split(f.area());

    draw_header(f, app, chunks[0]);
    draw_main(f, app, chunks[1]);
    draw_downloads(f, app, chunks[2]);
    draw_status(f, app, chunks[3]);
}

fn panel(title: String, focused: bool, color: Color) -> Block<'static> {
    Block::default()
        .borders(Borders::ALL)
        .title(title)
        .border_style(if focused {
            Style::default().fg(color)
        } else {
            Style::default().fg(Color::DarkGray)
        })
}

fn list_state(len: usize, selected: usize) -> ListState {
    let mut state = ListState::default();
    if len > 0 {
        state.select(Some(selected.min(len - 1)));
    }
    state
}

fn draw_header(f: &mut Frame, app: &App, area: Rect) {
    let source = if app.source_title.is_empty() {
        "(none)".to_string()
    } else {
        app.source_title.clone()
    };

    let line = Line::from(vec![
        Span::styled(
            " LazyYT ",
            Style::default()
                .fg(Color::Black)
                .bg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw("  "),
        Span::styled("Source: ", Style::default().fg(Color::DarkGray)),
        Span::styled(source, Style::default().fg(Color::White)),
        Span::raw("  "),
        Span::styled(
            format!("Format: {}", app.current_preset().name),
            Style::default().fg(Color::Magenta),
        ),
        Span::raw("  "),
        Span::styled(
            format!("Videos: {}", app.videos.len()),
            Style::default().fg(Color::DarkGray),
        ),
        Span::raw("  "),
        Span::styled(
            format!("Staged: {}", app.staged.len()),
            Style::default().fg(Color::Yellow),
        ),
        Span::raw("  "),
        Span::styled(
            format!("Queue: {}", app.downloads.len()),
            Style::default().fg(Color::Green),
        ),
        if app.busy_fetch {
            Span::styled("  fetching", Style::default().fg(Color::Magenta))
        } else {
            Span::raw("")
        },
    ]);

    f.render_widget(
        Paragraph::new(line).block(Block::default().borders(Borders::ALL).title(" lazyyt ")),
        area,
    );
}

fn draw_main(f: &mut Frame, app: &App, area: Rect) {
    let chunks = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(20),
            Constraint::Percentage(47),
            Constraint::Percentage(33),
        ])
        .split(area);

    draw_sources(f, app, chunks[0]);
    draw_videos(f, app, chunks[1]);
    draw_staged(f, app, chunks[2]);
}

fn draw_sources(f: &mut Frame, app: &App, area: Rect) {
    let items: Vec<ListItem> = app
        .state
        .sources
        .iter()
        .map(|s| {
            let active = app.state.active_source.as_deref() == Some(&s.url);
            ListItem::new(Line::from(vec![
                Span::styled(
                    if active { "* " } else { "  " },
                    Style::default().fg(Color::Green),
                ),
                Span::styled(
                    s.title.clone(),
                    if active {
                        Style::default().fg(Color::White)
                    } else {
                        Style::default().fg(Color::Gray)
                    },
                ),
            ]))
        })
        .collect();

    let mut state = list_state(items.len(), app.sources_selected);
    let list = List::new(items)
        .block(panel(
            format!(
                " Sources ({}), Enter=load, x=remove ",
                app.state.sources.len()
            ),
            app.focus == Focus::Sources,
            Color::Green,
        ))
        .highlight_style(
            Style::default()
                .bg(Color::DarkGray)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("> ");

    f.render_stateful_widget(list, area, &mut state);
}

fn draw_videos(f: &mut Frame, app: &App, area: Rect) {
    let indices = app.filtered_indices();
    let staged = app.staged_ids();

    let items: Vec<ListItem> = indices
        .iter()
        .map(|&i| {
            let v = &app.videos[i];
            let is_staged = staged.contains(&v.id);
            let is_downloaded = app.is_downloaded(&v.id);

            ListItem::new(Line::from(vec![
                Span::styled(
                    if is_staged { "[x] " } else { "[ ] " },
                    if is_staged {
                        Style::default().fg(Color::Green)
                    } else {
                        Style::default().fg(Color::DarkGray)
                    },
                ),
                Span::styled(
                    v.title.clone(),
                    if is_staged {
                        Style::default().fg(Color::Green)
                    } else {
                        Style::default().fg(Color::White)
                    },
                ),
                if is_downloaded {
                    Span::styled("  ✓", Style::default().fg(Color::DarkGray))
                } else {
                    Span::raw("")
                },
            ]))
        })
        .collect();

    let title = if app.filter.is_empty() {
        format!(" Videos ({}) ", indices.len())
    } else {
        format!(
            " Videos ({}/{}) filter: {} ",
            indices.len(),
            app.videos.len(),
            app.filter
        )
    };

    let mut state = list_state(items.len(), app.selected);
    let list = List::new(items)
        .block(panel(title, app.focus == Focus::Videos, Color::Cyan))
        .highlight_style(
            Style::default()
                .bg(Color::DarkGray)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("> ");

    f.render_stateful_widget(list, area, &mut state);
}

fn draw_staged(f: &mut Frame, app: &App, area: Rect) {
    let items: Vec<ListItem> = app
        .staged
        .iter()
        .map(|v| {
            ListItem::new(Line::from(vec![
                Span::styled("• ", Style::default().fg(Color::Yellow)),
                Span::styled(v.title.clone(), Style::default().fg(Color::White)),
            ]))
        })
        .collect();

    let mut state = list_state(items.len(), app.staged_selected);
    let list = List::new(items)
        .block(panel(
            format!(" Staging ({}), d=download, x=remove ", app.staged.len()),
            app.focus == Focus::Staged,
            Color::Yellow,
        ))
        .highlight_style(
            Style::default()
                .bg(Color::DarkGray)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("> ");

    f.render_stateful_widget(list, area, &mut state);
}

fn draw_downloads(f: &mut Frame, app: &App, area: Rect) {
    let items: Vec<ListItem> = app
        .downloads
        .iter()
        .map(|j| {
            let (status, color) = match j.status {
                JobStatus::Queued => ("QUEUED", Color::DarkGray),
                JobStatus::Downloading => ("DOWNLOADING", Color::Cyan),
                JobStatus::Done => ("DONE", Color::Green),
                JobStatus::Failed => ("FAILED", Color::Red),
                JobStatus::Canceled => ("CANCELED", Color::Yellow),
            };
            let pct = if matches!(j.status, JobStatus::Downloading | JobStatus::Done) {
                format!(" {:>5.1}%", j.progress)
            } else {
                String::new()
            };
            let msg = truncate(&j.message, 48);

            ListItem::new(Line::from(vec![
                Span::styled(
                    format!("[{status:<11}]"),
                    Style::default().fg(color).add_modifier(Modifier::BOLD),
                ),
                Span::styled(pct, Style::default().fg(Color::Magenta)),
                Span::raw(" "),
                Span::styled(j.video.title.clone(), Style::default().fg(Color::White)),
                Span::raw("  "),
                Span::styled(msg, Style::default().fg(Color::DarkGray)),
            ]))
        })
        .collect();

    let mut state = list_state(items.len(), app.downloads_selected);
    let list = List::new(items)
        .block(panel(
            " Downloads, x=cancel, r=retry ".to_string(),
            app.focus == Focus::Downloads,
            Color::Blue,
        ))
        .highlight_style(
            Style::default()
                .bg(Color::DarkGray)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("> ");

    f.render_stateful_widget(list, area, &mut state);
}

fn draw_status(f: &mut Frame, app: &App, area: Rect) {
    let (title, content, style) = match app.mode {
        InputMode::Url => (
            " Add URL (Enter=fetch, Esc=cancel) ",
            app.input.clone(),
            Style::default().fg(Color::Yellow),
        ),
        InputMode::Filter => (
            " Filter (Enter=apply, Esc=clear) ",
            app.filter.clone(),
            Style::default().fg(Color::Yellow),
        ),
        InputMode::Normal => (
            " Status / Help ",
            format!(
                "{}  |  a:add  /:filter  f/F:format  Space:stage  S:stage all  d:download  Tab:panes  x:remove/cancel  r:retry  c:clear done  q:quit",
                app.status
            ),
            Style::default().fg(Color::Gray),
        ),
    };

    f.render_widget(
        Paragraph::new(content)
            .style(style)
            .wrap(Wrap { trim: true })
            .block(Block::default().borders(Borders::ALL).title(title)),
        area,
    );
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}
