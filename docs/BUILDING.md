<p><a href="../README.md">← Back to README</a> · <strong>English</strong> | <a href="BUILDING.ko.md">한국어</a></p>

# Building from Source, CLI & MCP Guide

This guide is for developers and power users who want to compile Flumebox from source, load the browser extension manually, or automate downloads via CLI / MCP.

---

## Prerequisites

- **OS:** Windows 10 / 11 (x64)
- **Rust:** Stable MSVC toolchain (`rustup` + Visual Studio 2022 C++ Build Tools)
- **Node.js:** v20+ (v22+ recommended) with `npm`

---

## 1. Build the Frontend (`ui/`)

```cmd
cd ui
npm install
npm run build
cd ..
```

---

## 2. Build the Rust Workspace (GUI · CLI · MCP)

```cmd
"C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat"
cargo build --release --workspace
```

Outputs:
- `target\release\flumebox.exe` — Desktop GUI
- `target\release\media-crawler-cli.exe` — Headless CLI
- `target\release\media-crawler-mcp.exe` — MCP stdio server

Run workspace tests:
```cmd
cargo test --workspace
```

---

## 3. Build the Browser Extension (Optional)

```cmd
cd browser-extension
npm install
npm run build
```

Load the unpacked extension in your browser:
- **Chrome / Edge:** Open `chrome://extensions` → enable **Developer mode** → **Load unpacked** → select `browser-extension/dist/chromium`.
- **Firefox:** Open `about:debugging#/runtime/this-firefox` → **Load Temporary Add-on...** → select `browser-extension/dist/firefox/manifest.json`.

Then open Flumebox → **⚙ Settings → Tools → Copy Pairing Info**, and paste the JSON into the extension's **⚙ Settings**.

---

## Headless CLI Usage

```powershell
media-crawler-cli.exe inspect "https://example.com/video" --json
media-crawler-cli.exe download "https://example.com/video" --quality p1080 --codec av1 --json
media-crawler-cli.exe jobs list --json
media-crawler-cli.exe history list --site youtube --json
media-crawler-cli.exe archives summary --json
media-crawler-cli.exe engines status --json
media-crawler-cli.exe schema --json
```

---

## MCP Server (`stdio` JSON-RPC 2.0) *(Experimental · Not Tested)*

> **Experimental · Not Tested:** The MCP server is currently experimental and has not been extensively tested in real-world clients yet.

```powershell
media-crawler-mcp.exe --app-data .\app_data
```

When the desktop GUI is running, CLI and MCP requests automatically route through the authenticated local HTTP RPC server (`127.0.0.1:18765` by default) so new jobs appear live in the GUI; otherwise they fall back seamlessly to headless SQLite WAL execution.

---

## Custom Plugins & Local RPC Automation (`examples/`) *(Experimental · Not Tested)*

Developers looking to add custom extractors or automate Flumebox from Python can start from the reference scripts in [`examples/`](../examples):

- **Custom CLI Extractor (`custom_cli` v1 protocol):** [`examples/custom_extractor_sample.py`](../examples/custom_extractor_sample.py) — Reads a JSON request from `stdin`, extracts media URLs + HTTP headers (`Referer`, `User-Agent`), and outputs `CustomCliOutput` JSON to `stdout` (logs to `stderr` only). You can also drop standalone `gallery-dl` Python extractors into `app_data/extractors/*.py`.
- **Local HTTP RPC Client:** [`examples/downloader_client.py`](../examples/downloader_client.py) — Sample Python client communicating with the desktop app's authenticated local HTTP RPC server.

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
