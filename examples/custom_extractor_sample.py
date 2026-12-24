#!/usr/bin/env python3
"""
Flumebox — Custom CLI Extractor Template (v1 Protocol)
=====================================================================

How `custom_cli` works:
1. Rust `media-crawler-core` spawns your command with UTF-8 stdio and writes a single
   `CustomCliInput` JSON object to `stdin`:
   {
     "v": 1,
     "url": "https://example.com/gallery/123",
     "cookie_file": "C:/.../app_data/cookies/my_site.txt" | null,
     "options": {}
   }
2. Your script extracts direct media URLs + required HTTP headers (`Referer`, `User-Agent`, etc.)
   and writes a single `CustomCliOutput` JSON object to `stdout`:
   {
     "v": 1,
     "title": "Gallery Title",
     "uploader": "ArtistName",
     "items": [
       {
         "url": "https://cdn.example.com/media/01.jpg",
         "filename": "01_cover.jpg",
         "type": "image",
         "headers": {
           "Referer": "https://example.com/gallery/123",
           "User-Agent": "Mozilla/5.0 ..."
         }
       }
     ]
   }
3. Rust `core` then streams each item directly over HTTP with those headers and the
   profile's Netscape cookies, applies `FilenamePolicy`, skips duplicates via
   `download-archive`, emits real-time progress, and runs `ffmpeg` post-processing.

Rules:
- NEVER print debug logs to `stdout` (stdout is strictly reserved for `CustomCliOutput` JSON).
- Send any diagnostic logs to `sys.stderr`.
- NEVER log raw cookie values or session tokens.
"""

from __future__ import annotations

import http.cookiejar
import json
import sys
import urllib.parse
import urllib.request
from typing import Any

PROTOCOL_VERSION = 1
DEFAULT_UA = (
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) "
    "AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
)


def log(msg: str) -> None:
    """Safe diagnostic logging to stderr only."""
    print(f"[custom_extractor] {msg}", file=sys.stderr, flush=True)


def build_opener(cookie_file: str | None) -> urllib.request.OpenerDirector:
    """Optional helper if your extractor needs to fetch HTML/JSON with Netscape cookies."""
    handlers: list[urllib.request.BaseHandler] = []
    if cookie_file:
        jar = http.cookiejar.MozillaCookieJar()
        try:
            jar.load(cookie_file, ignore_discard=True, ignore_expires=True)
            handlers.append(urllib.request.HTTPCookieProcessor(jar))
        except Exception as exc:
            log(f"Warning: could not load cookie file metadata ({type(exc).__name__})")
    return urllib.request.build_opener(*handlers)


def extract(url: str, cookie_file: str | None, options: dict[str, Any]) -> dict[str, Any]:
    """
    Replace the body of this function with your site-specific scraping/API logic.

    The default implementation below parses the URL and returns a valid v1 sample
    response so you can verify the Site Profile `[추출기 테스트 실행]` button right away.
    """
    parsed = urllib.parse.urlparse(url)
    host = parsed.netloc or "example.com"
    slug = (parsed.path.strip("/").split("/")[-1] or "sample").strip()

    # Example: uncomment to perform authenticated page fetch using Netscape cookies
    # opener = build_opener(cookie_file)
    # req = urllib.request.Request(url, headers={"User-Agent": DEFAULT_UA})
    # with opener.open(req, timeout=20) as resp:
    #     html = resp.read().decode("utf-8", errors="replace")

    _ = (cookie_file, options)  # unused in template sample
    log(f"Extracting media list from host={host} slug={slug}")

    common_headers = {
        "Referer": url,
        "User-Agent": DEFAULT_UA,
    }

    items = [
        {
            "url": f"{parsed.scheme or 'https'}://{host}/media/{slug}_01.jpg",
            "filename": f"{slug}_01.jpg",
            "type": "image",
            "headers": common_headers,
        },
        {
            "url": f"{parsed.scheme or 'https'}://{host}/media/{slug}_02.mp4",
            "filename": f"{slug}_02.mp4",
            "type": "video",
            "headers": common_headers,
        },
    ]

    return {
        "v": PROTOCOL_VERSION,
        "title": f"{host} - {slug}",
        "uploader": host,
        "items": items,
    }


def main() -> int:
    raw = sys.stdin.read()
    if not raw.strip():
        print("Error: expected CustomCliInput JSON on stdin", file=sys.stderr)
        return 1

    try:
        payload = json.loads(raw)
    except json.JSONDecodeError as exc:
        print(f"Error: invalid stdin JSON: {exc}", file=sys.stderr)
        return 1

    url = str(payload.get("url", "")).strip()
    if not url:
        print("Error: 'url' is required in CustomCliInput", file=sys.stderr)
        return 1

    cookie_file = payload.get("cookie_file")
    options = payload.get("options") if isinstance(payload.get("options"), dict) else {}

    result = extract(url, cookie_file, options)
    # Write strictly valid UTF-8 JSON to stdout
    sys.stdout.write(json.dumps(result, ensure_ascii=False))
    sys.stdout.write("\n")
    sys.stdout.flush()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
