<p><a href="../README.md">← Back to README</a> · <strong>English</strong> | <a href="AI_PLUGIN_GUIDE.ko.md">한국어</a></p>

# Creating Site Profiles (with AI Prompt)

Flumebox can download from thousands of websites out of the box using its 3 built-in engines: **`yt-dlp`**, **`gallery-dl`**, and **`streamlink`**.

When you want custom settings for a specific website (dedicated folder, login cookies, rate-limit delays, or Streamlink plugin options like `--soop-username` / `--twitch-api-header`), you can create a **Site Profile** — either directly in the GUI or by letting an AI (ChatGPT, Claude, Gemini) generate the `profile.json` for you.

---

## Step 1: Check Which Built-In Engine Supports Your Site

Before creating a profile, check the 3 official supported-sites lists to see which engine supports your site:

- **Videos / Audio (`yt-dlp`):** https://github.com/yt-dlp/yt-dlp/blob/master/supportedsites.md
- **Images / Galleries (`gallery-dl`):** https://codeberg.org/mikf/gallery-dl/src/branch/master/docs/supportedsites.md
- **Live Streams (`streamlink`):** https://streamlink.github.io/plugins.html

> **Tip:** Many sites support multiple engines (for example, `gallery-dl` for photo posts and `yt-dlp` for video reels, or `streamlink` for live streams). You can set one as the default engine and add URL-pattern overrides if needed.

---

## Step 2: Generate `profile.json` with AI (Copy-Paste Prompt)

Copy the prompt below, fill in the `[...]` lines at the bottom, and paste it into **ChatGPT, Claude, or Gemini**:

```text
Please create a Flumebox Site Profile (`profile.json`) using one of the 3 built-in engines (`yt-dlp`, `gallery-dl`, or `streamlink`).

[Strict Flumebox SiteProfile JSON Schema (v1)]
Output ONLY a valid JSON object matching this exact structure:
{
  "schema_version": 1,
  "id": "site_id_lowercase",
  "name": "Display Name",
  "description": "Short setup notes for the user (e.g., whether login cookies are needed, or which Extra CLI Args like --soop-username / --twitch-api-header to fill in).",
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

[Rules]
1. `routing.default_engine` MUST be one of: `"yt-dlp"`, `"gallery-dl"`, or `"streamlink"`.
2. `id` must be lowercase letters, numbers, or underscores only (e.g. `twitch`, `soop`, `vimeo`).
3. `match_patterns` must be valid Rust regex patterns matching the site's URLs.
4. `cookie_source` must be `"inherit_global"`, `"custom"`, or `"none"`.
5. For `streamlink` sites that use non-cookie authentication (e.g., username/password or API header flags), leave personal secrets empty and write clear step-by-step instructions in `"description"` telling the user what to put in `Extra CLI Args` (e.g. `--twitch-api-header "Authorization=OAuth YOUR_TOKEN"`). Passwords and tokens are automatically redacted in Flumebox logs.
6. For live recording (`streamlink`), set `"use_archive": false`.
7. Keep `"ffmpeg_preset": "none"` (lossless original preservation).

[My Target Website]
- Website name & example URL: [PASTE SITE NAME AND EXAMPLE URL HERE]
- Preferred engine (`yt-dlp` / `gallery-dl` / `streamlink` / let AI choose): [CHOOSE ONE]
- Does it require login or special options? [e.g., cookies / username+password / rate-limit delay / none]
```

---

## Step 3: Apply the Profile in Flumebox

You can add the generated `profile.json` in either of two ways:

### Option A: Drop the File into the Profiles Folder (Easiest)
1. In Flumebox, open **⚙ Settings → Profiles** and click **📂 Profiles Folder**.
2. Create a folder named after the profile `id` (for example, `twitch`) and save the AI's JSON inside it as `profile.json` (`<profiles_folder>/twitch/profile.json`).
3. Back in Flumebox, click **Refresh** — your new profile appears in the list!
4. Check the **Profile Notes / Setup Guide** box at the top of the editor and fill in any cookies or Extra CLI Args it mentions, then click **Save**.

### Option B: Create Manually in the GUI
1. Open **⚙ Settings → Profiles → + New Profile**.
2. Fill in **ID**, **Display Name**, **Default Engine** (`yt-dlp`, `gallery-dl`, or `streamlink`), **Domain / URL Patterns**, and any notes in the top **Profile Notes** box.
   - For Streamlink plugins that use non-cookie flags (like SOOP `--soop-username ID --soop-password PW` or Twitch `--twitch-api-header "Authorization=OAuth TOKEN"`), put them in **Extra CLI Args** (wrap values with spaces in `"double quotes"` — passwords and tokens are automatically masked as `[REDACTED]` in logs).
   - See the built-in **`SOOP`** sample profile for a working example.
3. Click **Save**.
