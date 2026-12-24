<p><a href="../README.ko.md">← 메인으로 돌아가기</a> · <a href="BUILDING.md">English</a> | <strong>한국어</strong></p>

# 소스 빌드 · CLI · MCP 개발자 가이드

Flumebox를 소스에서 직접 컴파일하거나, 브라우저 확장을 수동 로드하거나, CLI / MCP로 자동화하려는 개발자 및 고급 사용자를 위한 문서입니다.

---

## 사전 요구사항

- **OS:** Windows 10 / 11 (x64)
- **Rust:** Stable MSVC 툴체인 (`rustup` + Visual Studio 2022 C++ Build Tools)
- **Node.js:** v20 이상 (v22 이상 권장) 및 `npm`

---

## 1. 프론트엔드 빌드 (`ui/`)

```cmd
cd ui
npm install
npm run build
cd ..
```

---

## 2. Rust 워크스페이스 빌드 (GUI · CLI · MCP)

```cmd
"C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat"
cargo build --release --workspace
```

산출물:
- `target\release\flumebox.exe` — 데스크톱 GUI
- `target\release\media-crawler-cli.exe` — 헤드리스 CLI
- `target\release\media-crawler-mcp.exe` — MCP stdio 서버

테스트 실행:
```cmd
cargo test --workspace
```

---

## 3. 브라우저 확장 빌드 (선택)

```cmd
cd browser-extension
npm install
npm run build
```

브라우저에서 압축 해제된 확장 프로그램을 로드합니다:
- **Chrome / Edge:** `chrome://extensions` → **개발자 모드** 켜기 → **압축해제된 확장 프로그램 로드** → `browser-extension/dist/chromium` 선택
- **Firefox:** `about:debugging#/runtime/this-firefox` → **임시 부가 기능 로드...** → `browser-extension/dist/firefox/manifest.json` 선택

로드 후 Flumebox **⚙ 설정 → Tools → 연동 정보 복사**를 눌러 JSON을 복사한 뒤, 확장 프로그램 **⚙ 설정**에 붙여 넣으세요.

---

## 헤드리스 CLI 사용법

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

## MCP 서버 (`stdio` JSON-RPC 2.0) *(실험적 기능 · 미검증)*

> **실험적 기능 · 미검증 (Experimental · Not Tested):** MCP 서버는 현재 실험적 단계이며 실제 클라이언트 환경에서 충분히 테스트되지 않았습니다.

```powershell
media-crawler-mcp.exe --app-data .\app_data
```

데스크톱 GUI가 실행 중이면 CLI·MCP 요청은 인증된 로컬 HTTP RPC 서버(기본 `127.0.0.1:18765`)를 통해 데스크톱 UI로 실시간 전달되며, 그렇지 않으면 헤드리스 SQLite WAL 모드로 자동 폴백합니다.

---

## 커스텀 플러그인 & 로컬 RPC 연동 예제 (`examples/`) *(실험적 기능 · 미검증)*

직접 커스텀 추출기를 작성하거나 Python으로 Flumebox를 제어하려는 개발자는 [`examples/`](../examples) 폴더의 예제 코드를 참고하세요.

- **커스텀 CLI 추출기 (`custom_cli` v1 규격):** [`examples/custom_extractor_sample.py`](../examples/custom_extractor_sample.py) — `stdin`으로 JSON 요청을 받아 미디어 직링크와 HTTP 헤더(`Referer`, `User-Agent`)를 추출하고 `stdout`으로 `CustomCliOutput` JSON을 출력하는 템플릿입니다(로그는 반드시 `stderr` 사용). `gallery-dl`용 커스텀 `.py` 추출기는 `app_data/extractors/*.py`에 넣으면 자동 로드됩니다.
- **로컬 HTTP RPC 클라이언트:** [`examples/downloader_client.py`](../examples/downloader_client.py) — 실행 중인 Flumebox의 인증된 로컬 HTTP RPC 서버와 통신하는 Python 샘플입니다.

---

## 프로젝트 구조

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
