<p><a href="../README.ko.md">← 메인으로 돌아가기</a> · <a href="AI_PLUGIN_GUIDE.md">English</a> | <strong>한국어</strong></p>

# 사이트 프로파일 만들기 & AI로 플러그인 제작 가이드

Flumebox는 대부분의 인기 영상·이미지 사이트를 별도 설정 없이 자동으로 지원합니다. 이 문서는 다음 두 가지 방법을 쉽게 안내합니다.
1. 코딩 없이 **사이트 프로파일**로 특정 사이트의 동작을 원하는 대로 바꾸기
2. 기본 도구가 지원하지 않는 사이트를 **AI(ChatGPT·Claude·Gemini 등)에게 부탁해 플러그인으로 추가**하기

---

## 1. 사이트 프로파일 만들기 (권장 · 코딩 불필요)

특정 사이트에 나만의 규칙을 적용하고 싶을 때 사이트 프로파일을 사용합니다.
- 이 사이트에서 받은 파일만 별도 하위 폴더에 정리하고 싶을 때
- 로그인 전용 사이트라 해당 사이트용 `cookies.txt`를 따로 연결하고 싶을 때
- 너무 빨리 받다가 차단(`HTTP 429`)되는 걸 막기 위해 대기 시간을 늘리고 싶을 때
- 특정 엔진(`yt-dlp`, `gallery-dl`, `streamlink`)을 고정하고 싶을 때

### 먼저 공식 지원 사이트 목록 확인하기 (강력 권장)
프로파일을 만들 때는 **아래 3개 기본 엔진의 공식 지원 사이트 목록에서 해당 사이트를 먼저 찾아, 지원하는 엔진으로 프로파일을 만드는 것을 강력히 권장합니다.**

- **영상 / 오디오 (`yt-dlp`):** https://github.com/yt-dlp/yt-dlp/blob/master/supportedsites.md
- **이미지 / 갤러리 (`gallery-dl`):** https://codeberg.org/mikf/gallery-dl/src/branch/master/docs/supportedsites.md
- **라이브 방송 (`streamlink`):** https://streamlink.github.io/plugins.html

### 만드는 방법
1. Flumebox에서 **⚙ 설정 → 프로파일** 탭을 엽니다.
2. **+ 새 프로파일** 버튼을 누릅니다.
3. 아래 핵심 항목을 입력합니다.
   - **ID:** 짧은 영문 소문자 식별자 (예: `my_site`)
   - **표시 이름:** 화면에 보일 이름 (예: `내 사이트`)
   - **도메인 / URL 패턴:** 이 프로파일을 적용할 사이트 주소 (예: `example.com`)
   - **기본 엔진:** 영상은 `yt-dlp`, 이미지/갤러리는 `gallery-dl`, 라이브는 `streamlink`, 직접 만든 스크립트는 `custom_cli` 선택
   - **쿠키 모드:** 전역 쿠키 상속, 사이트 전용 `cookies.txt` 불러오기, 또는 사용 안 함 선택
   - **대기 시간 (선택):** 속도 제한이 까다로운 사이트라면 파일 간 대기 시간(예: `2` ~ `5`초) 설정
   - **프로파일 설명 / 설정 안내 (상단 메모 칸):** 이 프로파일에서 어떤 인증 값이나 옵션을 어디에 넣어야 하는지 메모해 둘 수 있습니다. (기본 포함된 `SOOP` 샘플 프로파일 참고)
   - **추가 CLI 인자 (선택):** 쿠키 대신 아이디/비밀번호나 API 헤더를 쓰는 Streamlink 플러그인(예: SOOP `--soop-username 아이디 --soop-password 비번`, Twitch `--twitch-api-header "Authorization=OAuth 토큰"`)은 공백이 들어간 값을 큰따옴표(`"..."`)로 감싸 입력하면 됩니다. 비밀번호와 토큰은 로그와 DB 기록에서 자동으로 `[REDACTED]` 마스킹됩니다.
4. **저장**을 누르면 해당 사이트 링크를 넣을 때부터 자동으로 적용됩니다.

---

## 2. 지원하지 않는 사이트? AI로 플러그인 만들기 *(실험적 기능 · 미검증)*

> **실험적 기능 · 미검증 (Experimental · Not Tested):** Python 커스텀 추출기(`custom_cli`)와 제네릭 어댑터는 **아직 실제 환경에서 충분히 테스트되지 않았습니다.** 위 `yt-dlp`·`gallery-dl`·`streamlink` 공식 목록에 있는 사이트라면 반드시 기본 엔진으로 프로파일을 만들어 사용하는 것을 권장합니다.

기본 엔진 3곳 모두에서 지원하지 않는 웹사이트라면, 작은 Python 스크립트(`custom_cli`)를 연결해 시도해 볼 수 있습니다.

**어떻게 동작하나요?**
- 스크립트가 **직접 파일을 다운받거나 진행률 표시·폴더 정리를 할 필요가 전혀 없습니다.**
- 스크립트는 페이지에서 **실제 이미지/영상 주소만 뽑아 JSON으로 넘겨주기만 하면 끝**입니다.
- 실제 고속 다운로드, 진행률 표시, 로그인 쿠키 적용, 중복 건너뛰기, 파일명 정리는 모두 Flumebox가 알아서 처리합니다.

### 1단계: 아래 프롬프트를 복사해 AI에게 붙여넣기

아래 템플릿을 그대로 복사한 뒤, 맨 아래 `[...]` 부분만 채워서 **ChatGPT, Claude, Gemini** 등에 보내세요.

```text
아래 웹사이트를 지원하는 Flumebox용 Python 3 커스텀 추출기(`custom_cli` v1 규격) 스크립트를 작성해 줘.

[Flumebox v1 필수 규격]
1. Flumebox가 이 스크립트를 실행하면 `stdin`(UTF-8)으로 JSON 객체 1개를 전달함:
   {
     "v": 1,
     "url": "https://target-site.example/post/123",
     "cookie_file": "C:/path/to/cookies.txt" | null,
     "options": {}
   }
2. 스크립트는 `stdout`(UTF-8)으로 아래 형식의 JSON 객체 딱 1개만 출력해야 함 (다른 텍스트 절대 출력 금지):
   {
     "v": 1,
     "title": "게시물 또는 갤러리 제목",
     "uploader": "작성자 또는 채널명",
     "items": [
       {
         "url": "https://cdn.target-site.example/image01.jpg",
         "filename": "01.jpg",
         "type": "image",
         "headers": {
           "Referer": "https://target-site.example/post/123",
           "User-Agent": "Mozilla/5.0 ..."
         }
       }
     ]
   }
   - `type`은 `"image"` 또는 `"video"` 중 하나여야 함.
   - `items`에는 HTML 페이지가 아니라 실제로 다운로드 가능한 미디어 직링크 URL을 넣어야 함.
   - 이미지/영상 서버가 리퍼러를 검사하는 경우 `headers`에 `Referer`, `User-Agent`를 꼭 포함할 것.
3. 디버그 로그나 에러 메시지는 절대 `stdout`에 출력하지 말고 반드시 `sys.stderr`로만 출력할 것.
4. `cookie_file`이 전달되면 Netscape 쿠키 파일(`http.cookiejar.MozillaCookieJar`)로 읽어 요청에 사용하고, 쿠키 원문이나 세션 토큰은 절대 로그에 출력하지 말 것.
5. 추가 패키지 설치 없이 바로 실행되도록 가급적 Python 표준 라이브러리(`urllib.request`, `http.cookiejar`, `json`, `re`)만 사용해 줘.
6. 마지막에 Flumebox **설정 → 프로파일**에 그대로 입력할 값(`ID`, `표시 이름`, `도메인`, `기본 엔진: custom_cli`, `실행 명령어`)도 함께 정리해 줘.

[대상 웹사이트 정보]
- 예시 페이지 URL: [여기에 예시 URL 붙여넣기]
- 받고 싶은 내용: [예: 게시물 안의 원본 이미지 전부 / 본문 mp4 영상]
- 로그인이 필요한가요?: [예 / 아니오]
- 페이지 HTML 일부 또는 개발자도구(F12) Network 탭 API 응답(선택이지만 넣으면 정확도가 크게 올라갑니다):
  [여기에 HTML이나 API 응답 일부 붙여넣기]
```

> **팁:** 사이트가 자바스크립트로 이미지나 영상을 불러오는 경우, 브라우저에서 `F12` → **Network** 탭을 열고 `Fetch/XHR` 또는 `Img`/`Media` 항목의 응답 일부를 함께 붙여넣어 주면 AI가 한 번에 정확하게 만들어 줍니다!

### 2단계: AI가 만들어 준 스크립트를 Flumebox에 연결하기
1. AI가 작성한 코드를 파일로 저장합니다. (예: Flumebox 폴더 안에 `extractors/my_site.py`)
   *(참고용 동작 샘플은 [examples/custom_extractor_sample.py](../examples/custom_extractor_sample.py)에서 볼 수 있습니다.)*
2. Flumebox에서 **⚙ 설정 → 프로파일 → + 새 프로파일**을 엽니다.
3. **ID**, **표시 이름**, **도메인**을 입력합니다.
4. **기본 엔진**을 **`custom_cli`**로 선택하고, 실행 명령어 칸에 `python extractors/my_site.py`처럼 입력합니다.
5. **추출기 테스트 실행** 칸에 실제 테스트 URL을 넣고 실행해 미디어 목록이 정상적으로 잡히는지 확인합니다.
6. **저장**을 누르면 끝! 이제 메인 화면에 해당 사이트 주소를 붙여넣기만 하면 다른 사이트와 똑같이 다운로드됩니다.
