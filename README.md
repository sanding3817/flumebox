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
  <p><a href="#english">English</a> · <a href="#한국어">한국어</a></p>
</div>

## Screenshots

| Main Workspace | Settings & In-App Tool Manager |
| :---: | :---: |
| ![Flumebox main workspace](assets/screenshot-main.png) | ![Flumebox settings and tools manager](assets/screenshot-settings.png) |

---

## English

> **Testing branch notice:** This branch hosts the latest testing build of **Flumebox** (`v0.7.1`). Third-party binaries (`yt-dlp`, `gallery-dl`, `ffmpeg`/`ffprobe`, `deno`, `streamlink`) are **not** bundled in this repository due to their respective licenses — download and update them directly inside **Settings → Tools**.

### Key Features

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

### External Tools (In-App Download)

To respect third-party licenses, Flumebox does **not** include external media binaries in this repository. After launching the app, open **Settings → Tools** to inspect, install, or update them into `Tools/` with one click:

| Tool | Required | Notes |
| --- | :---: | --- |
| `yt-dlp` | Recommended | Supports `stable` / `nightly` / `master` channel switching |
| `gallery-dl` | Recommended | Supports Codeberg `stable` / GitHub `nightly` channel switching |
| `ffmpeg` & `ffprobe` | Recommended | One-click download when missing; lossless remuxing & live normalization |
| `deno` | Optional | Automatically injected via `--js-runtimes` for `yt-dlp` |
| `streamlink` | Optional | Portable archive download for live recording |

---

### Quick Start (Build from Source)

#### Prerequisites
- **OS:** Windows 10 / 11 (x64)
- **Rust:** Stable MSVC toolchain (`rustup` + Visual Studio 2022 C++ Build Tools)
- **Node.js:** v20+ (v22+ recommended) with `npm`

#### 1. Build the Frontend (`ui/`)
```cmd
cd ui
npm install
npm run build
cd ..
```

#### 2. Build the Rust Workspace (GUI · CLI · MCP)
```cmd
"C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat"
cargo build --release --workspace
```
Outputs:
- `target\release\media-crawler-gui.exe` — Desktop GUI
- `target\release\media-crawler-cli.exe` — Headless CLI
- `target\release\media-crawler-mcp.exe` — MCP stdio server

#### 3. Build the Browser Extension (Optional)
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

### Usage Overview

#### Desktop GUI
1. Open **Settings → Tools** on first launch and download the engines you need (`yt-dlp`, `gallery-dl`, `ffmpeg`, optionally `deno` / `streamlink`).
2. Paste a URL (or drag & drop links anywhere onto the window) and press **Enter** — switch to **Multi** mode for batch URLs (`Ctrl+Enter`).
3. Use **Options ▾** for one-time overrides (output folder, engine, quality, max items, date filter, ignore archive, `yt-dlp` advanced options).
4. Use **Schedules** for recurring live recording or periodic channel sync, and **History & Archive** to inspect, filter, or clean past records and deduplication entries per site.

#### Headless CLI
```powershell
media-crawler-cli.exe inspect "https://example.com/video" --json
media-crawler-cli.exe download "https://example.com/video" --quality p1080 --codec av1 --json
media-crawler-cli.exe jobs list --json
media-crawler-cli.exe history list --site youtube --json
media-crawler-cli.exe archives summary --json
media-crawler-cli.exe engines status --json
media-crawler-cli.exe schema --json
```

#### MCP Server (`stdio` JSON-RPC 2.0)
```powershell
media-crawler-mcp.exe --app-data .\app_data
```
When the GUI is running, CLI and MCP requests automatically route through the authenticated local RPC server so new jobs appear live in the desktop UI; otherwise they fall back seamlessly to headless SQLite WAL execution.

---

### Project Layout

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

### License

Released under the [MIT License](LICENSE).

---

## 한국어

> **Testing 브랜치 안내:** 이 브랜치는 **Flumebox**(`v0.7.1`)의 최신 테스트 빌드를 제공합니다. 외부 도구 바이너리(`yt-dlp`, `gallery-dl`, `ffmpeg`/`ffprobe`, `deno`, `streamlink`)는 각 라이선스 정책에 따라 저장소에 **포함되어 있지 않습니다.** 앱 실행 후 **설정 → Tools**에서 직접 다운로드하거나 업데이트해 주세요.

### 주요 기능

- **순수 Rust 코어 (`crates/core`)** — GUI(Tauri v2 + Preact 11 + `@preact/signals`), 헤드리스 CLI(`crates/cli`), MCP 서버(`crates/mcp`)가 단일 `CoreService`와 `v: 1` 프로토콜을 공유합니다.
- **스마트 멀티엔진 라우팅** — 사이트 프로파일(`app_data/sites/<id>/profile.json`), 도메인 휴리스틱, 제네릭 폴백으로 이어지는 3단계 라우팅으로 `yt-dlp`, `gallery-dl`, `streamlink`, `custom_cli`를 자동 선택합니다.
- **무손실 원본 보존 우선** — 기본값이 원본 그대로 저장(`ffmpeg_preset: none`, `audio_quality: best`)입니다. `mp4_faststart` / `remux_mkv` 옵션도 `-c copy` 리먹싱만 수행하며, fMP4 라이브 녹화는 무손실로 시작 시점을 `00:00:00`에 맞춥니다.
- **라이브 녹화 & 예약 감시** — `streamlink` 녹화 중 실시간 지표(경과 시간·용량·비트레이트) 확인과 안전한 중지·저장, **라이브 감시**(자정 넘김 활성 시간대 지원) 및 **주기 동기화**(일/주 단위 증분 수집) 전용 화면을 제공합니다.
- **다운로드 기록 & 중복방지 아카이브 관리** — **기록·아카이브** 탭에서 사이트별 요약, 메인 목록 숨김(소프트 하이드), 안전한 디스크 삭제 옵션(일괄 정리·아카이브 편집 시 실제 파일 절대 미삭제), 예약 감시 보호, 평문(`yt-dlp`) 및 SQLite3(`gallery-dl` `WITHOUT ROWID`) 아카이브 자동 판별과 URL ID 매칭을 지원합니다.
- **저메모리 시스템 트레이 모드** — 트레이로 닫을 때 WebView2 창을 `destroy()`하여 렌더러 메모리를 해제하고, 백그라운드 예약 감시와 로컬 RPC는 계속 유지합니다. 다시 열면 위치·크기·UI 상태를 그대로 복원합니다.
- **브라우저 확장 (Chrome / Edge / Firefox · MV3)** — Bearer 인증 기반 로컬 HTTP JSON-RPC(`127.0.0.1:18765`)로 데스크톱 앱과 통신하며, 페이지/계정 감지, `.m3u8`/`.mpd`/`.mp4` 스트림 감지, 선택적 단방향 쿠키 동기화를 제공합니다.
- **쿠키 보안 & 5개 언어 지원** — Netscape `cookies.txt` 원문과 세션 토큰은 로그·명령줄·API 응답에 절대 노출되지 않습니다(`--http-cookie` 마스킹). 외부 언어팩(`ko`, `en`, `ja`, `zh-CN`, `zh-TW`)으로 실시간 언어 전환 및 사용자 번역을 지원합니다.
- **커스텀 익스트랙터 (`custom_cli` & `gallery-dl`)** — `app_data/extractors/*.py`(`-X` 자동 로드) 또는 stdio JSON `custom_cli` 익스트랙터(`examples/custom_extractor_sample.py` 참조)로 원하는 사이트를 손쉽게 확장할 수 있습니다.

### 외부 도구 (앱 내부 다운로드)

외부 라이선스 준수를 위해 저장소에는 외부 미디어 바이너리가 포함되지 않습니다. 앱 실행 후 **설정 → Tools**에서 한 번의 클릭으로 `Tools/` 폴더에 설치·업데이트할 수 있습니다.

| 도구 | 권장 여부 | 비고 |
| --- | :---: | --- |
| `yt-dlp` | 권장 | `stable` / `nightly` / `master` 채널 전환 지원 |
| `gallery-dl` | 권장 | Codeberg `stable` / GitHub `nightly` 채널 전환 지원 |
| `ffmpeg` & `ffprobe` | 권장 | 미설치 시 원클릭 다운로드, 무손실 리먹싱 및 라이브 정규화 |
| `deno` | 선택 | `yt-dlp` `--js-runtimes` 자동 주입 |
| `streamlink` | 선택 | 라이브 녹화용 포터블 아카이브 다운로드 |

### 빠른 시작 (소스 빌드)

#### 사전 요구사항
- **OS:** Windows 10 / 11 (x64)
- **Rust:** Stable MSVC 툴체인 (`rustup` + Visual Studio 2022 C++ Build Tools)
- **Node.js:** v20 이상 (v22 이상 권장) 및 `npm`

#### 1. 프론트엔드 빌드 (`ui/`)
```cmd
cd ui
npm install
npm run build
cd ..
```

#### 2. Rust 워크스페이스 빌드 (GUI · CLI · MCP)
```cmd
"C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat"
cargo build --release --workspace
```
산출물:
- `target\release\media-crawler-gui.exe` — 데스크톱 GUI
- `target\release\media-crawler-cli.exe` — 헤드리스 CLI
- `target\release\media-crawler-mcp.exe` — MCP stdio 서버

#### 3. 브라우저 확장 빌드 (선택)
```cmd
cd browser-extension
npm install
npm run build
```
아래 경로에서 압축 해제된 확장 프로그램을 로드합니다:
- **Chrome / Edge:** `browser-extension/dist/chromium` (`chrome://extensions` → 개발자 모드 → 압축해제된 확장 프로그램 로드)
- **Firefox:** `browser-extension/dist/firefox/manifest.json` (`about:debugging#/runtime/this-firefox`)

Flumebox **설정 → Tools → 연동 정보 복사**에서 페어링 JSON을 복사해 확장 프로그램 설정에 붙여 넣으세요.

### 사용법 요약

#### 데스크톱 GUI
1. 최초 실행 시 **설정 → Tools**에서 필요한 엔진(`yt-dlp`, `gallery-dl`, `ffmpeg`, 선택적으로 `deno` / `streamlink`)을 다운로드합니다.
2. URL을 붙여 넣고 **Enter**를 누르거나 창 어디에나 링크를 드래그 앤 드롭하세요. 여러 URL을 한 번에 받으려면 **다중** 모드로 전환합니다(`Ctrl+Enter`).
3. **개별옵션 ▾**에서 1회성 저장 폴더, 엔진, 화질, 최대 항목 수, 날짜 필터, 아카이브 무시, `yt-dlp` 고급 옵션을 지정할 수 있습니다.
4. **예약 감시**에서 반복 라이브 녹화나 주기 동기화를 등록하고, **기록·아카이브**에서 사이트별 기록과 중복방지 항목을 조회·정리할 수 있습니다.

#### 헤드리스 CLI
```powershell
media-crawler-cli.exe inspect "https://example.com/video" --json
media-crawler-cli.exe download "https://example.com/video" --quality p1080 --codec av1 --json
media-crawler-cli.exe jobs list --json
media-crawler-cli.exe history list --site youtube --json
media-crawler-cli.exe archives summary --json
media-crawler-cli.exe engines status --json
media-crawler-cli.exe schema --json
```

#### MCP 서버 (`stdio` JSON-RPC 2.0)
```powershell
media-crawler-mcp.exe --app-data .\app_data
```
GUI가 실행 중이면 CLI·MCP 요청은 인증된 로컬 RPC 서버를 통해 데스크톱 UI로 실시간 전달되며, 그렇지 않으면 헤드리스 SQLite WAL 모드로 자동 폴백합니다.

### 프로젝트 구조

```text
crates/core/        순수 Rust 코어 (라우팅, 러너, 큐, 스케줄러, 아카이브, SQLite WAL, 로컬 RPC)
crates/cli/         헤드리스 CLI (`media-crawler-cli`)
crates/mcp/         MCP stdio 서버 (`media-crawler-mcp`)
src-tauri/          Tauri v2 데스크톱 브리지, 시스템 트레이 수명 주기, Win32 대화상자, 앱 아이콘
ui/                 Preact 11 + @preact/signals + TypeScript (strict) + Vite 8 프론트엔드
browser-extension/  Chrome / Edge / Firefox용 Manifest V3 확장
lang/               외부 JSON 언어팩 (`ko.json`, `en.json`, `ja.json`, `zh-CN.json`, `zh-TW.json`)
examples/           Python `custom_cli` 익스트랙터 & 로컬 RPC 클라이언트 예제
```

### 라이선스

[MIT License](LICENSE)로 배포됩니다.
