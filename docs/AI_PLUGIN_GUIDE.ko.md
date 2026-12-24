<p><a href="../README.ko.md">← 메인으로 돌아가기</a> · <a href="AI_PLUGIN_GUIDE.md">English</a> | <strong>한국어</strong></p>

# 사이트 프로파일 만들기 가이드 (AI 프롬프트 포함)

Flumebox는 기본 엔진 3종(**`yt-dlp`**, **`gallery-dl`**, **`streamlink`**)을 통해 수천 개 웹사이트의 영상·이미지·라이브 방송을 지원합니다.

특정 사이트에 **전용 저장 폴더, 로그인 쿠키, 차단 방지 대기 시간, Streamlink 인증 옵션(`--soop-username`, `--twitch-api-header` 등)**을 적용하고 싶다면, **사이트 프로파일(`profile.json`)**을 만들어 넣으면 됩니다. 직접 입력하거나, 아래 프롬프트로 AI(ChatGPT·Claude·Gemini)에게 `profile.json`을 만들어 달라고 하면 1분 만에 끝납니다.

---

## 1단계: 공식 지원 사이트 목록에서 엔진 확인하기

먼저 아래 3개 공식 목록에서 원하는 사이트를 어떤 엔진이 지원하는지 확인하세요.

- **영상 / 오디오 (`yt-dlp`):** https://github.com/yt-dlp/yt-dlp/blob/master/supportedsites.md
- **이미지 / 갤러리 (`gallery-dl`):** https://codeberg.org/mikf/gallery-dl/src/branch/master/docs/supportedsites.md
- **라이브 방송 (`streamlink`):** https://streamlink.github.io/plugins.html

> **팁:** 같은 사이트라도 사진 게시물은 `gallery-dl`, 영상/릴스는 `yt-dlp`, 실시간 방송은 `streamlink`처럼 주소 패턴별로 엔진을 다르게 지정(`overrides`)할 수도 있습니다.

---

## 2단계: AI에게 `profile.json` 만들어달라고 하기 (복사해서 바로 사용)

아래 프롬프트를 복사한 뒤 맨 아래 `[...]` 부분만 채워 **ChatGPT, Claude, Gemini**에 붙여넣으세요.

```text
아래 웹사이트를 지원하는 Flumebox용 사이트 프로파일(`profile.json`)을 기본 엔진 3종(`yt-dlp`, `gallery-dl`, `streamlink`) 중 하나로 작성해 줘.

[Flumebox SiteProfile JSON 필수 규격 (v1)]
설명 없이 아래 형식에 딱 맞는 유효한 JSON 객체만 출력해 줘:
{
  "schema_version": 1,
  "id": "site_id_lowercase",
  "name": "표시 이름",
  "description": "사용자가 어디에 무슨 값을 넣어야 하는지 안내 메모 (예: 로그인 쿠키 필요 여부, 또는 추가 CLI 인자에 넣어야 할 --soop-username / --twitch-api-header 예시 등)",
  "enabled": true,
  "match_patterns": [
    "^https?://(www\\.)?example\\.com/.*"
  ],
  "routing": {
    "default_engine": "yt-dlp",
    "overrides": []
  },
  "engine_options": {
    "yt_dlp": {
      "extra_args": []
    },
    "gallery_dl": {
      "extractor": "",
      "options": {}
    },
    "streamlink": {
      "extra_args": []
    }
  },
  "network": {
    "cookie_source": "inherit_global",
    "cookie_profile_id": null,
    "cookie_required": false,
    "max_concurrency": 1,
    "sleep_interval_sec": [2, 5],
    "sleep_request_sec": null,
    "sleep_429_sec": null,
    "user_agent": null,
    "proxy": null
  },
  "output": {
    "subfolder": "SiteName/{uploader}",
    "filename_template": "{date}_{title}_[{id}]",
    "filename_suffix": "",
    "use_archive": true,
    "inherit_filename_policy": true
  },
  "post_process": {
    "ffmpeg_preset": "none",
    "custom_ffmpeg_args": []
  }
}

[작성 규칙]
1. `routing.default_engine`은 반드시 `"yt-dlp"`, `"gallery-dl"`, `"streamlink"` 중 하나여야 함.
2. `id`는 영문 소문자·숫자·밑줄(`_`)만 사용 (예: `twitch`, `soop`, `vimeo`).
3. `match_patterns`는 해당 사이트 URL에 매칭되는 유효한 정규식이어야 함.
4. `cookie_source`는 `"inherit_global"`, `"custom"`, `"none"` 중 하나여야 함.
5. 쿠키 대신 아이디/비밀번호나 API 헤더를 쓰는 `streamlink` 사이트라면, 개인 비밀값은 비워두고 `"description"` 칸에 사용자가 `추가 CLI 인자`에 어떤 형식으로 입력해야 하는지 한글로 안내를 적어 줘 (예: `--twitch-api-header "Authorization=OAuth 토큰"`). 비밀번호와 토큰은 Flumebox 로그에서 자동 마스킹됨.
6. 라이브 녹화(`streamlink`)는 `"use_archive": false`로 설정.
7. 무손실 원본 보존을 위해 `"ffmpeg_preset": "none"` 유지.

[원하는 웹사이트 정보]
- 사이트 이름 및 예시 URL: [여기에 사이트 이름과 예시 URL 붙여넣기]
- 사용할 엔진 (`yt-dlp` / `gallery-dl` / `streamlink` / AI가 추천): [선택]
- 로그인이나 특이사항: [예: 쿠키 필요 / 아이디·비번 필요 / 속도 제한 대기 필요 / 없음]
```

---

## 3단계: Flumebox에 프로파일 적용하기

### 방법 A: 폴더에 `profile.json` 파일 넣기 (가장 쉬움)
1. Flumebox **⚙ 설정 → 프로파일** 탭에서 **📂 프로파일 폴더**를 엽니다.
2. 프로파일 `id` 이름으로 새 폴더를 만들고(예: `twitch`), AI가 만들어 준 JSON을 그 안에 `profile.json`으로 저장합니다 (`<프로파일 폴더>/twitch/profile.json`).
3. Flumebox로 돌아와 **새로고침**을 누르면 목록에 바로 나타납니다.
4. 우측 상단 **프로파일 설명 / 설정 안내** 메모를 보고 필요한 쿠키나 추가 CLI 인자를 입력한 뒤 **저장**을 누르세요.

### 방법 B: 화면에서 직접 만들기
1. **⚙ 설정 → 프로파일 → + 새 프로파일**을 누릅니다.
2. **ID**, **표시 이름**, **기본 엔진**(`yt-dlp` / `gallery-dl` / `streamlink`), **URL 패턴**, 상단 **프로파일 설명** 메모를 입력합니다.
   - 쿠키 대신 아이디/비밀번호나 API 헤더를 쓰는 Streamlink 사이트(예: SOOP `--soop-username 아이디 --soop-password 비번`, Twitch `--twitch-api-header "Authorization=OAuth 토큰"`)는 **추가 CLI 인자** 칸에 넣으면 됩니다. 공백이 포함된 값은 큰따옴표(`"..."`)로 감싸고, 비밀번호와 토큰은 로그에서 자동으로 `[REDACTED]` 마스킹됩니다.
   - 기본 포함된 **`SOOP`** 샘플 프로파일을 참고해 보세요.
3. **저장**을 누르면 완료!
