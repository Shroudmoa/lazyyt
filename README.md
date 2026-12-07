# lazyyt

![Rust](https://img.shields.io/badge/Rust-2024-orange?logo=rust)
![TUI](https://img.shields.io/badge/TUI-ratatui-0f172a)
![yt--dlp](https://img.shields.io/badge/powered%20by-yt--dlp-red)

Minimal keyboard-first TUI for picking YouTube videos and downloading them with `yt-dlp` (no manual commands, names-only list, staging basket, persistent queue).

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
- `f` / `F` cycle download format/quality presets
- `j`/`k` or arrows move
- `Space` / `Enter` stage or unstage selected video
- `S` stage all visible, `U` clear staging
- `d` download staged items with the current format
- `Tab` switch pane (Sources / Videos / Staging / Downloads)
- `Enter` load selected source
- `x` remove source, remove staged item, or cancel download (depending on pane)
- `r` retry failed/canceled download
- `c` clear finished/failed downloads
- `q` quit

## Config / downloads

Config is created on first run:

- Linux: `~/.config/lazyyt/config.toml`

State is saved next to it:

- Linux: `~/.config/lazyyt/state.toml`

`state.toml` remembers saved sources, downloaded video IDs, staging, and the download queue.

Default download location (from `lazyyt/src/config.rs`):

1. `<Videos dir>/lazyyt` when `dirs::video_dir()` resolves (typically `~/Videos/lazyyt` on Linux)
2. `~/lazyyt` if `dirs::video_dir()` is not available (falls back to home)
3. `./lazyyt` as a last resort

The folder is created automatically on download. Files are organized by `file_template` in config (default: `%(channel,uploader)s/%(title)s.%(ext)s`).

Quality and format presets live in `config.toml`. Each preset is a name plus yt-dlp arguments:

```toml
[[presets]]
name = "1080p mp4"
args = ["-f", "bv*[height<=1080]+ba/b[height<=1080]", "--merge-output-format", "mp4"]
```

## TODO

Priority order (what sounds most important next):

- [x] **Persistent sources + history** — remember added URLs/channels and downloaded video IDs, so "already downloaded" markers work across restarts.
- [x] **Queue controls** — cancel in-flight/queued downloads, retry failed/canceled jobs, and keep the queue across restarts.
- [x] **Quality and format presets** — choose video quality or audio-only output with `f`/`F`; presets are editable in config.
- [ ] **Sync/source refresh** — reload a saved source later and show only missing videos; optionally auto-stage everything missing.
- [ ] **Pause/resume** — add pause/resume for active downloads where yt-dlp supports it.
- [ ] **Safer file organization** — sanitize titles for filenames, configurable channel folder override, destination preview before download, skip-existing logic.
- [ ] **Better staging UX** — move selected items between staging and list with a single key, stage counts by channel, clearer "staged/done/failed" markers in the video list.
- [ ] **Config polish** — `--config` flag, themes/keybinding config, subtitle options exposed in config (borrow option ideas from `ytdlp-tui`).
- [ ] **Robust errors and logging** — clearer yt-dlp/ffmpeg missing-tool messages, `tracing` logs to a file, non-blocking status line.
- [ ] **Tests** — unit tests for yt-dlp JSON parsing, filter/search logic, and progress parsing; smoke test with a small demo fixture.
- [ ] **Packaging** — `--help`/`--version`, install docs for Linux/macOS/Windows, release profile (LTO/strip), optional Nix/Arch packaging like the reference projects.
