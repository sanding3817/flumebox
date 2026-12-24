<div align="center">
  <img src="src-tauri/icons/128x128.png" width="96" height="96" alt="Flumebox icon" />
  <h1>Flumebox</h1>
  <p><strong>Windows용 빠르고 가벼운 올인원 미디어 다운로더 & 아카이브 매니저</strong><br />영상, 사진 갤러리, 라이브 방송까지 하나의 깔끔한 데스크톱 앱에서 받아보세요.</p>
  <p>
    <img alt="Platform: Windows" src="https://img.shields.io/badge/platform-Windows-0f1217?style=flat-square&logo=windows" />
    <img alt="Rust" src="https://img.shields.io/badge/Rust-Pure%20Core-dea584?style=flat-square&logo=rust" />
    <img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-4caf50?style=flat-square" />
  </p>
  <p><a href="README.md">English</a> | <strong>한국어</strong></p>
</div>

> **안내 (`testing` 브랜치):** 실행 가능한 포터블 ZIP 파일은 추후 **Releases** 페이지에 올라갈 예정입니다. 외부 다운로드 도구들은 라이선스 문제로 앱에 기본 포함되지 않으며, 처음 실행 후 **설정 → Tools**에서 버튼 한 번으로 바로 받을 수 있습니다.

---

## 스크린샷

| 메인 화면 | 설정 및 원클릭 도구 관리 |
| :---: | :---: |
| ![Flumebox 메인 화면](assets/screenshot-main.png) | ![Flumebox 설정 및 도구 관리](assets/screenshot-settings.png) |

---

## 이런 점이 좋습니다

- **링크만 넣으면 알아서 다운로드** — 영상, 사진 갤러리, 재생목록, 라이브 방송까지 URL만 붙여넣으면 사이트에 가장 알맞은 도구(`yt-dlp`, `gallery-dl`, `streamlink`, 커스텀 플러그인)를 자동으로 골라 실행합니다.
- **화질 손실 없는 원본 저장** — 다시 인코딩하지 않고 원본 화질·음질 그대로 저장하는 것이 기본값입니다. 라이브 녹화 파일도 재생 시간이 깔끔하게 맞도록 자동 정리해 줍니다.
- **라이브 자동 녹화 & 예약 다운로드** — 즐겨 찾는 방송이 켜지면 자동으로 녹화를 시작하거나, 매일·매주 올라오는 새 게시물만 골라서 수집할 수 있습니다.
- **중복 방지 & 안전한 기록 정리** — 이미 받은 파일은 건너뛰고 새 항목만 받습니다. 사이트별 다운로드 기록과 중복 목록도 실제 저장된 파일을 실수로 지우지 않고 안전하게 정리할 수 있습니다.
- **조용하고 가벼운 백그라운드 실행** — 창을 닫아도 시스템 트레이에서 최소한의 메모리만 쓰며 대기해 예약 작업과 브라우저 확장 연결을 계속 유지합니다.
- **브라우저 확장 프로그램 지원 (Chrome · Edge · Firefox)** — 웹서핑 중 보고 있는 페이지, 계정, 영상 스트림을 클릭 한 번으로 Flumebox에 보낼 수 있습니다.
- **5개 언어 지원 & 안전한 로그인 쿠키 관리** — 한국어·영어·일본어·중국어(간체/번체)를 앱 안에서 즉시 바꿀 수 있습니다. 로그인 쿠키는 내 PC에만 안전하게 보관되며 로그에 노출되지 않습니다.
- **원하는 사이트 직접 추가** — `yt-dlp`·`gallery-dl`·`streamlink` 지원 사이트로 전용 프로파일을 만들 수 있으며(권장), 미지원 사이트용 Python·제네릭 어댑터 *(실험적 기능 · 미검증)* 도 제공합니다.
- **빠르고 가벼운 순수 Rust 코어** — 가볍고 빠르게 동작하며, 원한다면 고급 사용자를 위한 CLI 및 MCP *(실험적 기능 · 미검증)* 자동화도 지원합니다.

---

## 시작하기 (3단계)

### 1. 다운로드 및 실행
1. **Releases** 페이지에서 포터블 ZIP 파일을 받아 압축을 풉니다. *(테스트 기간 중 직접 빌드하려면 [소스 빌드 가이드](docs/BUILDING.ko.md)를 참고하세요.)*
2. 압축을 푼 폴더에서 **`media-crawler-gui.exe`**를 실행합니다.

### 2. 필요한 도구 받기 (최초 1회)
외부 오픈소스 도구들은 라이선스 준수를 위해 앱 안에서 공식 배포본을 직접 받도록 되어 있습니다.
1. 우측 상단 **⚙ 설정 → Tools** 탭을 엽니다.
2. 필요한 도구 옆의 **다운로드** 버튼을 누릅니다.

| 도구 | 용도 | 권장 여부 |
| --- | --- | :---: |
| `yt-dlp` | 유튜브 등 1,000개 이상 사이트의 영상·재생목록·오디오 | 권장 |
| `gallery-dl` | 이미지, 사진 모음, SNS 갤러리 | 권장 |
| `ffmpeg` & `ffprobe` | 영상/음성 합치기 및 라이브 녹화 파일 정리 | 권장 |
| `streamlink` | 실시간 라이브 방송 녹화 | 선택 |
| `deno` | 일부 영상 사이트 보조 런타임 | 선택 |

### 3. 바로 다운로드하기
- **단일 링크:** 상단 입력창에 주소를 붙여넣고 **Enter**를 누르세요. (창 아무 곳에나 링크를 드래그 앤 드롭해도 됩니다.)
- **여러 링크 한꺼번에:** **다중** 모드로 바꾼 뒤 줄바꿈으로 주소를 붙여넣고 **Ctrl+Enter**를 누르세요.
- **이번 한 번만 옵션 바꾸기:** **개별옵션 ▾**을 눌러 임시 저장 폴더, 화질, 최대 개수, 날짜 범위 등을 지정할 수 있습니다.
- **예약 감시:** 주소 옆 **⏰ 예약** 버튼(또는 **⏰ 예약 감시** 탭)에서 라이브 자동 녹화나 정기 수집을 등록할 수 있습니다.
- **기록 & 중복 목록 관리:** **📚 기록·아카이브** 탭에서 사이트별 기록을 찾아 정리하거나, 이미 받은 항목을 다시 받기 위해 중복 기록만 지울 수 있습니다.

### 선택: 브라우저 확장 프로그램 설치 및 연결하기
배포되는 포터블 ZIP 파일 안의 `browser-extension/` 폴더에 바로 사용할 수 있는 확장 프로그램이 함께 들어 있습니다.
- **Chrome / Edge:**
  1. 주소창에 `chrome://extensions`(Edge는 `edge://extensions`)를 입력해 열고, 우측 상단 **개발자 모드**를 켭니다.
  2. **압축해제된 확장 프로그램을 로드합니다**를 누르고 Flumebox 폴더 안의 **`browser-extension/chromium`** 폴더를 선택합니다.
- **Firefox:**
  1. 주소창에 `about:addons`를 입력해 열고, 우측 상단 톱니바퀴(**⚙**) → **파일에서 부가 기능 설치...**를 선택합니다.
  2. Flumebox 폴더 안의 **`browser-extension/firefox/`**에 있는 **`.xpi`** 파일을 선택해 설치합니다.
- **Flumebox와 연결:**
  1. Flumebox **⚙ 설정 → Tools**에서 **연동 정보 복사**를 누릅니다.
  2. 브라우저 확장 프로그램 아이콘 → **⚙ 설정**에 붙여넣고 저장하면 연결 완료!

---

## 사이트 프로파일 만들기 (AI 활용)

원하는 사이트를 새로 추가하거나 전용 폴더·로그인 쿠키·속도 제한·Streamlink 인증 옵션을 설정하고 싶으신가요?

1. 먼저 [`yt-dlp`](https://github.com/yt-dlp/yt-dlp/blob/master/supportedsites.md), [`gallery-dl`](https://codeberg.org/mikf/gallery-dl/src/branch/master/docs/supportedsites.md), [`streamlink`](https://streamlink.github.io/plugins.html) 공식 지원 목록에서 해당 사이트를 확인하세요 *(강력 권장)*.
2. 준비된 AI 프롬프트를 ChatGPT·Claude·Gemini에 붙여넣어 `profile.json`을 바로 생성하거나, **⚙ 설정 → 프로파일**에서 직접 만들 수 있습니다.

👉 **[사이트 프로파일 & AI 프롬프트 가이드 보기](docs/AI_PLUGIN_GUIDE.ko.md)**

---

## 개발자용 안내

소스를 직접 빌드하거나, 헤드리스 CLI·MCP *(실험적 기능 · 미검증)* 자동화를 사용하고 싶다면 아래 문서를 참고하세요.

👉 **[소스 빌드 · CLI · MCP 개발자 가이드](docs/BUILDING.ko.md)**

---

## 라이선스

[MIT License](LICENSE)로 배포됩니다.
