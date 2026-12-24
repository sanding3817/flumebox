<div align="center">
  <img src="src-tauri/icons/128x128.png" width="96" height="96" alt="Flumebox icon" />
  <h1>Flumebox</h1>
  <p><strong>Lightweight desktop media downloader & archive manager for Windows</strong><br />Unifying <code>yt-dlp</code>, <code>gallery-dl</code>, <code>streamlink</code>, custom Python extractors, and lossless <code>ffmpeg</code> post-processing on a single pure Rust core.</p>
  <p>
    <img alt="Platform: Windows" src="https://img.shields.io/badge/platform-Windows-0f1217?style=flat-square&logo=windows" />
    <img alt="Rust" src="https://img.shields.io/badge/Rust-1.100-dea584?style=flat-square&logo=rust" />
    <img alt="Tauri v2" src="https://img.shields.io/badge/Tauri-v2-24c8db?style=flat-square&logo=tauri" />
    <img alt="Preact 11" src="https://img.shields.io/badge/Preact-11-673ab8?style=flat-square&logo=preact" />
    <img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-4caf50?style=flat-square" />
  </p>
  <p><strong>English</strong> | <a href="README.ko.md">한국어</a></p>
</div>

> **Testing branch notice:** This branch hosts the latest testing build of **Flumebox** (`v0.7.1`). Third-party binaries (`yt-dlp`, `gallery-dl`, `ffmpeg`/`ffprobe`, `deno`, `streamlink`) are **not** bundled in this repository due to their respective licenses — download and update them directly inside **Settings → Tools**.

---

## Screenshots

| Main Workspace | Settings & In-App Tool Manager |
| :---: | :---: |
| ![Flumebox main workspace](assets/screenshot-main.png) | ![Flumebox settings and tools manager](assets/screenshot-settings.png) |

---

## Key Features

- **Pure Rust Core (`crates/core`)** — GUI (Tauri v2 + Preact 11 + `@preact/signals`), headless CLI (`crates/cli`), and MCP server (`crates/mcp`) share a single `CoreService` and versioned `v: 1` protocol.
- **Smart Multi-Engine Routing** — Automatic 3-tier routing across `yt-dlp`, `gallery-dl`, `streamlink`, and custom `custom_cli` extractors using site profiles (`app_data/sites/<id>/profile.json`), domain heuristics, and generic fallbacks.
- **Lossless-First Preservation** — Defaults to saving originals untouched (`ffmpeg_preset: none`, `audio_quality: best`). Optional `mp4_faststart` / `remux_mkv` presets perform `-c copy` remuxing only, and fMP4 live recordings are losslessly normalized to start at `00:00:00`.
- **Live Recording & Scheduled Watches** — `streamlink` recording with live metrics (`elapsed`, `bytes`, `bitrate`) and safe stop-and-save, plus a dedicated Schedules view for **Live Watch** (interval polling with overnight active windows) and **Periodic Sync** (daily/weekly incremental archive sync).
- **Download History & Deduplication Archive Manager** — Built-in **History & Archive** tab with site-grouped summaries, soft-hide from the main queue, safe disk deletion controls (never deletes files on bulk cleanup or archive edits), schedule protection, and automatic detection of both plain-text (`yt-dlp`) and SQLite3 (`gallery-dl` `WITHOUT ROWID`) archives with URL ID matching.
- **Low-Memory System Tray Mode** — Closing to tray calls `destroy()` on the WebView2 window to release renderer memory while background schedules and local RPC stay alive; reopening restores the exact position, size, and UI state.
- **Browser Extension (Chrome / Edge / Firefox · MV3)** — Communicates with the desktop app over a local Bearer-authenticated HTTP JSON-RPC server (`127.0.0.1:18765`), featuring page/account detection, `.m3u8`/`.mpd`/`.mp4` stream sniffing, and optional one-way cookie sync.
- **Cookie Security & i18n** — Netscape `cookies.txt` contents and session tokens are never exposed in logs, command lines, or API responses (`--http-cookie` is redacted). External language packs (`ko`, `en`, `ja`, `zh-CN`, `zh-TW`) allow live UI switching and custom translations.
- **Custom Extractors (`custom_cli` & `gallery-dl`)** — Extend support to any site via `app_data/extractors/*.py` (auto-loaded with `-X`) or stdio JSON `custom_cli` extractors (see `examples/custom_extractor_sample.py`).

---

## External Tools (In-App Download)

To respect third-party licenses, Flumebox does **not** include external media binaries in this repository. After launching the app, open **Settings → Tools** to inspect, install, or update them into `Tools/` with one click:

| Tool | Required | Notes |
| --- | :---: | --- |
| `yt-dlp` | Recommended | Supports `stable` / `nightly` / `master` channel switching |
| `gallery-dl` | Recommended | Supports Codeberg `stable` / GitHub `nightly` channel switching |
| `ffmpeg` & `ffprobe` | Recommended | One-click download when missing; lossless remuxing & live normalization |
| `deno` | Optional | Automatically injected via `--js-runtimes` for `yt-dlp` |
| `streamlink` | Optional | Portable archive download for live recording |

---

## Quick Start (Build from Source)

### Prerequisites
- **OS:** Windows 10 / 11 (x64)
- **Rust:** Stable MSVC toolchain (`rustup` + Visual Studio 2022 C++ Build Tools)
- **Node.js:** v20+ (v22+ recommended) with `npm`

### 1. Build the Frontend (`ui/`)
```cmd
cd ui
npm install
npm run build
cd ..
```

### 2. Build the Rust Workspace (GUI · CLI · MCP)
```cmd
"C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat"
cargo build --release --workspace
```
Outputs:
- `target\release\media-crawler-gui.exe` — Desktop GUI
- `target\release\media-crawler-cli.exe` — Headless CLI
- `target\release\media-crawler-mcp.exe` — MCP stdio server

### 3. Build the Browser Extension (Optional)
```cmd
cd browser-extension
npm install
npm run build
```
Load the unpacked extension from:
- **Chrome / Edge:** `browser-extension/dist/chromium` (`chrome://extensions` → Developer mode → Load unpacked)
- **Firefox:** `browser-extension/dist/firefox/manifest.json` (`about:debugging#/runtime/this-firefox`)

Then copy the pairing JSON from **Settings → Tools → Copy Pairing Info** inside Flumebox and paste it into the extension settings.

---

## Usage Overview

### Desktop GUI
1. Open **Settings → Tools** on first launch and download the engines you need (`yt-dlp`, `gallery-dl`, `ffmpeg`, optionally `deno` / `streamlink`).
2. Paste a URL (or drag & drop links anywhere onto the window) and press **Enter** — switch to **Multi** mode for batch URLs (`Ctrl+Enter`).
3. Use **Options ▾** for one-time overrides (output folder, engine, quality, max items, date filter, ignore archive, `yt-dlp` advanced options).
4. Use **Schedules** for recurring live recording or periodic channel sync, and **History & Archive** to inspect, filter, or clean past records and deduplication entries per site.

### Headless CLI
```powershell
media-crawler-cli.exe inspect "https://example.com/video" --json
media-crawler-cli.exe download "https://example.com/video" --quality p1080 --codec av1 --json
media-crawler-cli.exe jobs list --json
media-crawler-cli.exe history list --site youtube --json
media-crawler-cli.exe archives summary --json
media-crawler-cli.exe engines status --json
media-crawler-cli.exe schema --json
```

### MCP Server (`stdio` JSON-RPC 2.0)
```powershell
media-crawler-mcp.exe --app-data .\app_data
```
When the GUI is running, CLI and MCP requests automatically route through the authenticated local RPC server so new jobs appear live in the desktop UI; otherwise they fall back seamlessly to headless SQLite WAL execution.

---

## Project Layout

```text
crates/core/        Pure Rust core (routing, runners, queue, scheduler, archive, SQLite WAL, local RPC)
crates/cli/         Headless CLI binary (`media-crawler-cli`)
crates/mcp/         MCP stdio server (`media-crawler-mcp`)
src-tauri/          Tauri v2 desktop bridge, system tray lifecycle, Win32 dialogs, app icons
ui/                 Preact 11 + @preact/signals + TypeScript (strict) + Vite 8 frontend
browser-extension/  Manifest V3 extension for Chrome / Edge / Firefox
lang/               External JSON language packs (`ko.json`, `en.json`, `ja.json`, `zh-CN.json`, `zh-TW.json`)
examples/           Sample Python `custom_cli` extractor & local RPC client
```

---

## License

Released under the [MIT License](LICENSE).
