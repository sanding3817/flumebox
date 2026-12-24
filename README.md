<div align="center">
  <img src="src-tauri/icons/128x128.png" width="96" height="96" alt="Flumebox icon" />
  <h1>Flumebox</h1>
  <p><strong>A fast, lightweight media downloader & archive manager for Windows</strong><br />Videos, photo galleries, and live streams — all in one clean desktop app.</p>
  <p>
    <img alt="Platform: Windows" src="https://img.shields.io/badge/platform-Windows-0f1217?style=flat-square&logo=windows" />
    <img alt="Rust" src="https://img.shields.io/badge/Rust-Pure%20Core-dea584?style=flat-square&logo=rust" />
    <img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-4caf50?style=flat-square" />
  </p>
  <p><strong>English</strong> | <a href="README.ko.md">한국어</a></p>
</div>

> **Note (`testing` branch):** Pre-built portable ZIP releases will be published on the **Releases** page. Because third-party download tools have their own licenses, they are not bundled in the app — you can install and update them inside **Settings → Tools** with one click.

---

## Screenshots

| Main Window | Settings & One-Click Tool Manager |
| :---: | :---: |
| ![Flumebox main window](assets/screenshot-main.png) | ![Flumebox settings and tools](assets/screenshot-settings.png) |

---

## What Flumebox Can Do

- **Just paste a link** — Works with videos, photo galleries, playlists, and live streams. Flumebox automatically picks the best tool (`yt-dlp`, `gallery-dl`, `streamlink`, or your custom plugin) for each site.
- **Original quality by default** — Saves media in its original video and audio quality without re-encoding. Live recordings are cleaned up automatically so playback starts cleanly from `00:00:00`.
- **Live auto-recording & scheduled sync** — Watch your favorite live channels to record automatically when they go online, or check accounts/channels daily or weekly to grab only new posts.
- **No duplicates & safe history cleanup** — Remembers what you already downloaded so you never save the same file twice. Browse and clean past records or duplicate lists per site without accidentally deleting your saved files.
- **Quiet background mode** — Closing the window sends Flumebox to the system tray using minimal memory, while your schedules and browser extension keep working.
- **Browser extension (Chrome · Edge · Firefox)** — Send the page, account, or video stream you are viewing straight to Flumebox in one click.
- **5 built-in languages & private cookies** — Switch instantly between English, Korean, Japanese, Simplified Chinese, and Traditional Chinese. Login cookies stay local on your PC and are never printed in logs.
- **Add any site yourself (even with AI)** — Create a site profile in Settings for any site supported by `yt-dlp`, `gallery-dl`, or `streamlink` (recommended), or try a custom Python / generic extractor *(Experimental · Not Tested)* for unsupported sites.
- **Fast & lightweight Rust core** — Built on a pure Rust core for snappy performance and low memory usage, with optional CLI and MCP *(Experimental · Not Tested)* automation for power users.

---

## Getting Started

### 1. Download & Launch
1. Download the latest portable ZIP from the **Releases** page *(or [build from source](docs/BUILDING.md) while testing)*.
2. Unzip it to any folder and run **`media-crawler-gui.exe`**.

### 2. Install Download Tools (First Launch Only)
External tools are downloaded directly from their official sources so licenses stay clean:
1. Open **⚙ Settings → Tools**.
2. Click **Download** next to the tools you need:

| Tool | What it's for | Recommended |
| --- | --- | :---: |
| `yt-dlp` | Videos, playlists, and audio from YouTube & 1,000+ sites | Yes |
| `gallery-dl` | Images, photo sets, and social media galleries | Yes |
| `ffmpeg` & `ffprobe` | Merging video/audio streams and fixing live recordings | Yes |
| `streamlink` | Recording live broadcasts | Optional |
| `deno` | Helper runtime for certain video sites | Optional |

### 3. Start Downloading
- **Single link:** Paste a URL into the top bar and press **Enter** (or drag & drop a link anywhere onto the window).
- **Multiple links:** Switch to **Batch**, paste one URL per line, and press **Ctrl+Enter**.
- **One-time tweaks:** Click **Options ▾** to pick a one-off save folder, quality, item limit, or date range.
- **Schedules:** Click **⏰ Schedule** next to a URL (or open **⏰ Schedules**) to set up automatic live recording or daily/weekly sync.
- **History & Archive:** Open **📚 History & Archive** to inspect past downloads, clear old records, or remove an entry from the duplicate list so you can re-download it.

### Optional: Install & Connect the Browser Extension
The portable ZIP release already includes the ready-to-use browser extension in the `browser-extension/` folder:
- **Chrome / Edge:**
  1. Open `chrome://extensions` (or `edge://extensions`) and turn on **Developer mode** (top right).
  2. Click **Load unpacked** and select the **`browser-extension/chromium`** folder inside your Flumebox folder.
- **Firefox:**
  1. Open `about:addons`, click the gear icon (**⚙**) at the top right, and choose **Install Add-on From File...**
  2. Select the **`.xpi`** file inside **`browser-extension/firefox/`**.
- **Pair with Flumebox:**
  1. In Flumebox, open **⚙ Settings → Tools** and click **Copy Pairing Info**.
  2. Click the extension icon → **⚙ Settings**, paste the pairing info, and save — done!

---

## Creating Site Profiles & AI Plugins

Want to customize how a specific site behaves (separate save folder, login cookies, slower request speed to avoid rate limits), or download from a **website that isn't supported yet**?

- **Customizing a site (Recommended):** Check whether your site is already supported by [`yt-dlp`](https://github.com/yt-dlp/yt-dlp/blob/master/supportedsites.md), [`gallery-dl`](https://codeberg.org/mikf/gallery-dl/src/branch/master/docs/supportedsites.md), or [`streamlink`](https://streamlink.github.io/plugins.html), then open **⚙ Settings → Profiles → + New Profile** to set its domain, engine, cookies, and delay.
- **Unsupported site? AI / Python / generic adapter *(Experimental · Not Tested)*:** If none of the built-in engines support your site, you can copy our ready-made prompt into ChatGPT, Claude, or Gemini to try generating a Python plugin.

👉 **[Read the Site Profile & AI Plugin Guide (with Copy-Paste Prompt)](docs/AI_PLUGIN_GUIDE.md)**

---

## For Developers

Looking to build Flumebox from source, use the headless CLI, or try the MCP server *(Experimental · Not Tested)*?

👉 **[Building from Source, CLI & MCP Guide](docs/BUILDING.md)**

---

## License

Released under the [MIT License](LICENSE).
