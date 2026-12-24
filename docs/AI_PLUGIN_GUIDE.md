<p><a href="../README.md">← Back to README</a> · <strong>English</strong> | <a href="AI_PLUGIN_GUIDE.ko.md">한국어</a></p>

# Site Profiles & Building Plugins with AI

Flumebox already handles most popular video and image sites automatically. This guide shows you how to:
1. **Customize how a specific site behaves** using a **Site Profile** (no coding required).
2. **Add support for an unsupported website** by asking an AI (ChatGPT, Claude, Gemini, etc.) to write a small plugin for you.

---

## Part 1: Creating a Site Profile (Recommended · No Coding)

Use a Site Profile when you want special rules for a specific website — for example:
- Always save files from a site into its own subfolder
- Attach a dedicated login `cookies.txt` file
- Add a polite delay between downloads to avoid rate limits (`HTTP 429`)
- Force a specific engine (`yt-dlp`, `gallery-dl`, or `streamlink`)

### Check Official Supported Sites First (Strongly Recommended)
Before writing any custom script, **check whether your site is already supported by one of the 3 built-in engines** and create a profile using that engine. Built-in engines are actively maintained and far more reliable:

- **Videos / Audio (`yt-dlp`):** https://github.com/yt-dlp/yt-dlp/blob/master/supportedsites.md
- **Images / Galleries (`gallery-dl`):** https://codeberg.org/mikf/gallery-dl/src/branch/master/docs/supportedsites.md
- **Live Streams (`streamlink`):** https://streamlink.github.io/plugins.html

### How to Create One
1. Open **⚙ Settings → Profiles** in Flumebox.
2. Click **+ New Profile**.
3. Fill in the key fields:
   - **ID:** Short lowercase identifier (e.g. `my_site`).
   - **Display Name:** Friendly name shown in the UI (e.g. `My Site`).
   - **Domain / URL Pattern:** The website domain this profile should match (e.g. `example.com`).
   - **Default Engine:** Choose `yt-dlp` (videos), `gallery-dl` (galleries/images), `streamlink` (live), or `custom_cli` (your custom script).
   - **Cookie Mode:** Inherit the global cookie, import a site-only `cookies.txt`, or disable cookies.
   - **Delays (optional):** Set a wait range (e.g. `2` ~ `5` sec) if the site blocks rapid requests.
   - **Profile Notes (top box):** Write a reminder about what credentials or CLI flags this site needs (great when sharing profiles — see the built-in `SOOP` sample profile).
   - **Extra CLI Args (optional):** For Streamlink plugins that use non-cookie authentication (such as SOOP `--soop-username ID --soop-password PW` or Twitch `--twitch-api-header "Authorization=OAuth TOKEN"`), wrap values with spaces in double quotes. Passwords and tokens are automatically masked as `[REDACTED]` in logs and history.
4. Click **Save**. From now on, any matching URL automatically uses this profile.

---

## Part 2: Adding an Unsupported Site with AI *(Experimental · Not Tested)*

> **Experimental · Not Tested:** Python custom extractors (`custom_cli`) and the generic site adapter have **not yet been real-world tested**. Whenever your target site appears in the `yt-dlp`, `gallery-dl`, or `streamlink` supported-sites lists above, **using a built-in engine profile is strongly recommended**.

If none of the built-in engines support a site, Flumebox lets you try plugging in a tiny Python script (`custom_cli`).

**How it works (in plain English):**
- Your script **does NOT need to download files, show progress bars, or manage folders.**
- It only reads a URL from Flumebox, finds the direct image/video links on that page, and prints them as JSON.
- Flumebox takes care of everything else: fast downloading, progress bars, login cookies, duplicate skipping, and file naming.

### Step 1: Copy-Paste This Prompt to Your AI

Copy the template below, fill in the `[...]` parts at the bottom, and paste it into **ChatGPT, Claude, or Gemini**:

```text
Please write a Python 3 custom extractor script for Flumebox (`custom_cli` v1 protocol) for the website below.

[Strict Flumebox v1 Contract]
1. Flumebox starts this script and sends ONE JSON object to `stdin` (UTF-8):
   {
     "v": 1,
     "url": "https://target-site.example/post/123",
     "cookie_file": "C:/path/to/cookies.txt" | null,
     "options": {}
   }
2. The script must print ONLY ONE JSON object to `stdout` (UTF-8) and nothing else:
   {
     "v": 1,
     "title": "Post or gallery title",
     "uploader": "Author or channel name",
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
   - `type` must be `"image"` or `"video"`.
   - `items` must contain direct downloadable media URLs (not HTML pages).
   - Include `Referer` and `User-Agent` in `headers` if the CDN checks them.
3. NEVER print debug logs or warnings to `stdout`. Send all logs to `sys.stderr`.
4. If `cookie_file` is provided, load it as a Netscape cookie file (`http.cookiejar.MozillaCookieJar`), and NEVER print cookie values or session tokens to stdout/stderr.
5. Prefer Python standard library (`urllib.request`, `http.cookiejar`, `json`, `re`) so it runs without extra pip installs unless strictly required.
6. Also give me the exact Flumebox Site Profile fields to enter (`ID`, `Display Name`, `Domain`, `Engine: custom_cli`, and the command to run).

[My Target Website Info]
- Example page URL: [PASTE AN EXAMPLE URL HERE]
- What I want to download: [e.g., all full-size images in the post / the main mp4 video]
- Does it require login? [Yes / No]
- Page HTML snippet or Network/API JSON response (optional, helps accuracy a lot):
  [PASTE HTML SNIPPET OR API RESPONSE HERE]
```

> **Tip:** If the site loads media dynamically, open DevTools (`F12`) → **Network** tab in your browser, filter by `Fetch/XHR` or `Img`/`Media`, and paste a sample response or image URL into the prompt. The AI will nail it on the first try!

### Step 2: Plug the Script into Flumebox
1. Save the Python script the AI gave you — for example, `extractors/my_site.py` inside your Flumebox folder.
   *(Need a working reference? See [examples/custom_extractor_sample.py](../examples/custom_extractor_sample.py).)*
2. In Flumebox, open **⚙ Settings → Profiles → + New Profile**.
3. Fill in **ID**, **Display Name**, and the site's **Domain**.
4. Set **Default Engine** to **`custom_cli`**, and enter the command (e.g. `python extractors/my_site.py`).
5. Paste a real URL into the **Test Extractor** box and click **Run Test** to verify it returns your media items.
6. Click **Save** — now you can paste links from that site into Flumebox just like any built-in site!
