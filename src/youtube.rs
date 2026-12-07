use anyhow::{anyhow, Context, Result};
use serde_json::Value;
use tokio::process::Command;

#[derive(Debug, Clone)]
pub struct VideoItem {
    pub id: String,
    pub title: String,
    pub channel: String,
    pub url: String,
}

fn yt_dlp_bin() -> &'static str {
    if cfg!(windows) { "yt-dlp.exe" } else { "yt-dlp" }
}

pub async fn fetch_source(url: &str) -> Result<(String, Vec<VideoItem>)> {
    let output = Command::new(yt_dlp_bin())
        .args([
            "--dump-single-json",
            "--flat-playlist",
            "--skip-download",
            "--no-warnings",
            url,
        ])
        .kill_on_drop(true)
        .output()
        .await
        .with_context(|| format!("failed to run `{}` (is it installed and on PATH?)", yt_dlp_bin()))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let msg = stderr.trim();
        if msg.is_empty() {
            return Err(anyhow!("yt-dlp exited with status {:?}", output.status.code()));
        }
        return Err(anyhow!("{msg}"));
    }

    let value: Value = serde_json::from_slice(&output.stdout).context("invalid JSON from yt-dlp")?;
    parse_source(&value, url)
}

fn parse_source(value: &Value, fallback_url: &str) -> Result<(String, Vec<VideoItem>)> {
    let source_title = value
        .get("title")
        .or_else(|| value.get("channel"))
        .or_else(|| value.get("uploader"))
        .and_then(|v| v.as_str())
        .unwrap_or(fallback_url)
        .to_string();

    // Playlist/channel: entries present.
    if let Some(entries) = value.get("entries").and_then(|v| v.as_array()) {
        let mut flat: Vec<&Value> = Vec::new();
        for entry in entries {
            flatten_entry(entry, &mut flat, 0);
        }
        let mut items = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for entry in flat {
            if let Some(item) = parse_entry(entry, &source_title) {
                if seen.insert(item.id.clone()) {
                    items.push(item);
                }
            }
        }
        if items.is_empty() {
            return Err(anyhow!("no videos found in source"));
        }
        return Ok((source_title, items));
    }

    // Single video.
    if let Some(item) = parse_entry(value, &source_title) {
        return Ok((source_title, vec![item]));
    }

    Err(anyhow!("could not parse yt-dlp output"))
}

fn flatten_entry<'a>(v: &'a Value, out: &mut Vec<&'a Value>, depth: usize) {
    // Guard against weird deep nesting.
    if depth > 2 {
        out.push(v);
        return;
    }
    // If this object itself contains entries, it's a container (playlist/tab), recurse.
    if let Some(entries) = v.get("entries").and_then(|e| e.as_array()) {
        for e in entries {
            flatten_entry(e, out, depth + 1);
        }
        return;
    }
    out.push(v);
}

fn parse_entry(v: &Value, source_title: &str) -> Option<VideoItem> {
    let id = v
        .get("id")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if id.is_empty() {
        return None;
    }

    // Skip non-video containers that slipped through.
    let t = v.get("_type").and_then(|x| x.as_str()).unwrap_or("");
    if t == "playlist" || t == "multi_video" {
        return None;
    }

    let title = v
        .get("title")
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "[Deleted video]" && *s != "[Private video]")
        .unwrap_or(&id)
        .to_string();

    let channel = v
        .get("channel")
        .or_else(|| v.get("uploader"))
        .or_else(|| v.get("playlist_uploader"))
        .or_else(|| v.get("channel_title"))
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(source_title)
        .to_string();

    let url = v
        .get("webpage_url")
        .or_else(|| v.get("original_url"))
        .or_else(|| v.get("url"))
        .and_then(|x| x.as_str())
        .map(str::to_string)
        .unwrap_or_else(|| {
            if id.starts_with("http://") || id.starts_with("https://") {
                id.clone()
            } else {
                format!("https://www.youtube.com/watch?v={id}")
            }
        });

    // If url ended up being just an id-like string (flat playlist sometimes gives id in url), fix it.
    let url = if url.starts_with("http://") || url.starts_with("https://") {
        url
    } else {
        format!("https://www.youtube.com/watch?v={url}")
    };

    Some(VideoItem { id, title, channel, url })
}
