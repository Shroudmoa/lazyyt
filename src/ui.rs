use crate::app::{App, Focus, InputMode};
use crate::download::JobStatus;
use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, List, ListItem, ListState, Paragraph, Wrap},
    Frame,
};

pub fn draw(f: &mut Frame, app: &App) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3), // header
            Constraint::Min(8),    // main
            Constraint::Length(9), // downloads
            Constraint::Length(3), // status/input
        ])
        .split(f.area());

    draw_header(f, app, chunks[0]);
    draw_main(f, app, chunks[1]);
    draw_downloads(f, app, chunks[2]);
    draw_status(f, app, chunks[3]);
}

fn draw_header(f: &mut Frame, app: &App, area: Rect) {
    let source = if app.source_title.is_empty() {
        "(no source loaded)".to_string()
    } else {
        app.source_title.clone()
    };
    let line = Line::from(vec![
        Span::styled(" LazyYT ", Style::default().fg(Color::Black).bg(Color::Cyan).add_modifier(Modifier::BOLD)),
        Span::raw("  "),
        Span::styled("Source: ", Style::default().fg(Color::DarkGray)),
        Span::styled(source, Style::default().fg(Color::White)),
        Span::raw("  "),
        Span::styled(format!("Videos: {}", app.videos.len()), Style::default().fg(Color::DarkGray)),
        Span::raw("  "),
        Span::styled(format!("Staged: {}", app.staged.len()), Style::default().fg(Color::Yellow)),
        Span::raw("  "),
        Span::styled(format!("Downloads: {}", app.downloads.len()), Style::default().fg(Color::Green)),
        if app.busy_fetch {
            Span::styled("  [fetching...]", Style::default().fg(Color::Magenta))
        } else {
            Span::raw("")
        },
    ]);
    let p = Paragraph::new(line).block(Block::default().borders(Borders::ALL).title(" lazyyt "));
    f.render_widget(p, area);
}

fn draw_main(f: &mut Frame, app: &App, area: Rect) {
    let chunks = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(62), Constraint::Percentage(38)])
        .split(area);
    draw_videos(f, app, chunks[0]);
    draw_staged(f, app, chunks[1]);
}

fn draw_videos(f: &mut Frame, app: &App, area: Rect) {
    let focused = app.focus == Focus::Videos;
    let indices = app.filtered_indices();
    let staged_ids = app.staged_ids();

    let items: Vec<ListItem> = indices
        .iter()
        .map(|&i| {
            let v = &app.videos[i];
            let marked = staged_ids.contains(&v.id);
            let marker = if marked { "[x] " } else { "[ ] " };
            let style = if marked {
                Style::default().fg(Color::Green)
            } else {
                Style::default().fg(Color::White)
            };
            // Show only the name (title). Keep it clean.
            ListItem::new(Line::from(vec![
                Span::styled(marker, if marked { Style::default().fg(Color::Green) } else { Style::default().fg(Color::DarkGray) }),
                Span::styled(v.title.clone(), style),
            ]))
        })
        .collect();

    let title = if app.filter.is_empty() {
        format!(" Videos ({}) ", indices.len())
    } else {
        format!(" Videos ({}/{}) filter: {} ", indices.len(), app.videos.len(), app.filter)
    };

    let border_style = if focused { Style::default().fg(Color::Cyan) } else { Style::default().fg(Color::DarkGray) };
    let block = Block::default().borders(Borders::ALL).title(title).border_style(border_style);

    let mut state = ListState::default();
    if !items.is_empty() {
        state.select(Some(app.selected.min(items.len() - 1)));
    }
    let list = List::new(items)
        .block(block)
        .highlight_style(Style::default().bg(Color::DarkGray).add_modifier(Modifier::BOLD))
        .highlight_symbol("> ");

    f.render_stateful_widget(list, area, &mut state);
}

fn draw_staged(f: &mut Frame, app: &App, area: Rect) {
    let focused = app.focus == Focus::Staged;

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

    let title = format!(" Staging ({}) [d=download, x=remove] ", app.staged.len());
    let border_style = if focused { Style::default().fg(Color::Yellow) } else { Style::default().fg(Color::DarkGray) };
    let block = Block::default().borders(Borders::ALL).title(title).border_style(border_style);

    let mut state = ListState::default();
    if !items.is_empty() {
        state.select(Some(app.staged_selected.min(items.len() - 1)));
    }
    let list = List::new(items)
        .block(block)
        .highlight_style(Style::default().bg(Color::DarkGray).add_modifier(Modifier::BOLD))
        .highlight_symbol("> ");

    f.render_stateful_widget(list, area, &mut state);
}

fn draw_downloads(f: &mut Frame, app: &App, area: Rect) {
    let focused = app.focus == Focus::Downloads;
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
            let pct = if j.status == JobStatus::Downloading || j.status == JobStatus::Done {
                format!(" {:>5.1}%", j.progress)
            } else {
                String::new()
            };
            let msg = truncate(&j.message, 60);
            ListItem::new(Line::from(vec![
                Span::styled(format!("[{status:<11}]"), Style::default().fg(color).add_modifier(Modifier::BOLD)),
                Span::styled(pct, Style::default().fg(Color::Magenta)),
                Span::raw(" "),
                Span::styled(j.video.title.clone(), Style::default().fg(Color::White)),
                Span::raw("  "),
                Span::styled(msg, Style::default().fg(Color::DarkGray)),
            ]))
        })
        .collect();

    let border_style = if focused { Style::default().fg(Color::Green) } else { Style::default().fg(Color::DarkGray) };
    let block = Block::default()
        .borders(Borders::ALL)
        .title(" Downloads / Queue ")
        .border_style(border_style);

    let mut state = ListState::default();
    if !items.is_empty() {
        state.select(Some(app.downloads_selected.min(items.len() - 1)));
    }
    let list = List::new(items)
        .block(block)
        .highlight_style(Style::default().bg(Color::DarkGray).add_modifier(Modifier::BOLD))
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
            format!("{}  |  a:add URL  /:filter  Space:stage  S:stage all  U:clear stage  d:download staged  Tab:switch  c:clear done  q:quit", app.status),
            Style::default().fg(Color::Gray),
        ),
    };

    let p = Paragraph::new(content)
        .style(style)
        .wrap(Wrap { trim: true })
        .block(Block::default().borders(Borders::ALL).title(title));
    f.render_widget(p, area);
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}
