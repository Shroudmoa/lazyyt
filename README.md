# lazyyt

![Rust](https://img.shields.io/badge/Rust-2024-orange?logo=rust)
![TUI](https://img.shields.io/badge/TUI-ratatui-0f172a)
![yt--dlp](https://img.shields.io/badge/powered%20by-yt--dlp-red)

Minimal keyboard-first TUI for picking YouTube videos and downloading them with `yt-dlp` (no manual commands, names-only list, staging basket).

## Requires

- [`yt-dlp`](https://github.com/yt-dlp/yt-dlp) on your `PATH`
- `ffmpeg` on your `PATH` (for merges/conversions)

## Run

```sh
cargo run
```

## Keys

- `a` add source URL (video / playlist / channel)
- `/` filter list by name
- `j`/`k` or arrows move
- `Space` / `Enter` stage or unstage selected video
- `S` stage all visible, `U` clear staging
- `x` remove selected item from staging
- `d` download staged items
- `Tab` switch pane (Videos / Staging / Downloads)
- `c` clear finished/failed downloads
- `q` quit

## Config / downloads

Config is created on first run:

- Linux: `~/.config/lazyyt/config.toml`

Default download location (from `lazyyt/src/config.rs`):

1. `<Videos dir>/lazyyt` when `dirs::video_dir()` resolves (typically `~/Videos/lazyyt` on Linux)
2. `~/lazyyt` if `dirs::video_dir()` is not available (falls back to home)
3. `./lazyyt` as a last resort

The folder is created automatically on download. Files are organized by `file_template` in config (default: `%(channel,uploader)s/%(title)s.%(ext)s`).
