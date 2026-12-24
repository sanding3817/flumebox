use async_trait::async_trait;
use regex::Regex;
use serde_json::{json, Map, Value};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tempfile::NamedTempFile;

use crate::error::{CoreError, CoreResult};
use crate::filename;
use crate::process::{
    format_command_line, read_lossy_cr_lf, read_lossy_lines, read_lossy_to_string,
    spawn_managed_command, GracefulStopKind,
};
use crate::profile::EffectiveJobConfig;
use crate::protocol::{CoreEventPayload, EngineKind, ProgressPayload};
use crate::runner::{
    ControlSignal, EngineRunner, InspectContext, InspectMetadata, RunnerContext, RunnerResult,
};

pub struct GalleryDlRunner;

#[derive(Debug, Clone, PartialEq)]
pub struct GalleryDlFileProgress {
    pub downloaded_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    pub speed_bps: Option<f64>,
    pub percent: Option<f64>,
    pub eta_sec: Option<u64>,
}

#[derive(Debug, Clone, Default)]
pub struct GalleryProgressState {
    pub current_items: u64,
    pub exact_total_items: Option<u64>,
    pub max_items: Option<u64>,
    pub current_filename: Option<String>,
    pub downloaded_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    pub speed_bps: Option<f64>,
    pub file_percent: Option<f64>,
    pub eta_sec: Option<u64>,
    pub status_text: Option<String>,
    pub first_image_thumb: Option<String>,
}

impl GalleryProgressState {
    pub fn with_max_items(max_items: Option<u32>) -> Self {
        Self {
            max_items: max_items.filter(|&n| n > 0).map(u64::from),
            ..Self::default()
        }
    }

    pub fn effective_total_items(&self) -> (Option<u64>, bool) {
        if let Some(exact) = self.exact_total_items.filter(|&n| n > 0) {
            if let Some(m) = self.max_items.filter(|&n| n > 0) {
                if m < exact {
                    return (Some(m), true);
                }
            }
            return (Some(exact), false);
        }
        if let Some(m) = self.max_items.filter(|&n| n > 0) {
            return (Some(m), true);
        }
        (None, false)
    }

    /// Computes `ProgressPayload::Determinate` following the 3-tier priority:
    /// 1. `total_items` known (exact gallery count or `max_items` cap): `(current_items / total_items) * 100.0`
    ///    (with fractional contribution from the active file when downloading large media).
    /// 2. Individual file `downloaded_bytes / total_bytes` (or explicit `file_percent`) when `total_items` is unknown.
    /// 3. Indeterminate (`percent: None, indeterminate: true`) when neither is known.
    pub fn build_progress_payload(&self) -> ProgressPayload {
        let (total_items, total_items_is_max) = self.effective_total_items();

        let (percent, indeterminate) = if let Some(total) = total_items.filter(|&t| t > 0) {
            let mut items_progress = self.current_items as f64;
            if self.current_items < total {
                if let (Some(dl), Some(tb)) = (self.downloaded_bytes, self.total_bytes) {
                    if tb > 0 {
                        items_progress += ((dl as f64) / (tb as f64)).clamp(0.0, 1.0);
                    }
                } else if let Some(fp) = self.file_percent {
                    items_progress += (fp / 100.0).clamp(0.0, 1.0);
                }
            }
            let pct = ((items_progress / (total as f64)) * 100.0).clamp(0.0, 100.0);
            (Some(pct), false)
        } else if let (Some(dl), Some(tb)) = (self.downloaded_bytes, self.total_bytes) {
            if tb > 0 {
                let pct = (((dl as f64) / (tb as f64)) * 100.0).clamp(0.0, 100.0);
                (Some(pct), false)
            } else {
                (None, true)
            }
        } else if let Some(fp) = self.file_percent {
            (Some(fp.clamp(0.0, 100.0)), false)
        } else {
            (None, true)
        };

        let eta_sec = self.eta_sec.or_else(|| {
            if let (Some(dl), Some(tb), Some(sp)) =
                (self.downloaded_bytes, self.total_bytes, self.speed_bps)
            {
                if tb > dl && sp > 1.0 {
                    return Some(((tb - dl) as f64 / sp).round() as u64);
                }
            }
            None
        });

        ProgressPayload::Determinate {
            percent,
            speed_bps: self.speed_bps,
            eta_sec,
            downloaded_bytes: self.downloaded_bytes,
            total_bytes: self.total_bytes,
            current_item: Some(self.current_items),
            total_items,
            current_filename: self.current_filename.clone(),
            indeterminate,
            total_items_is_max,
            status_text: self.status_text.clone(),
        }
    }
}

pub fn is_image_file(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .as_deref(),
        Some("jpg" | "jpeg" | "png" | "webp" | "gif")
    )
}

pub fn build_effective_url(url: &str, use_generic_prefix: bool) -> String {
    if use_generic_prefix && !url.starts_with("generic:") && !url.starts_with("directlink:") {
        format!("generic:{url}")
    } else {
        url.to_string()
    }
}

pub fn build_temp_config(
    config: &EffectiveJobConfig,
    cookie_file: Option<&Path>,
    archive_file: Option<&Path>,
) -> Value {
    build_temp_config_for_url(config, cookie_file, archive_file, None)
}

pub fn build_temp_config_for_url(
    config: &EffectiveJobConfig,
    cookie_file: Option<&Path>,
    archive_file: Option<&Path>,
    source_url: Option<&str>,
) -> Value {
    let mut extractor = Map::new();
    extractor.insert(
        "base-directory".to_string(),
        json!(config.download_root.to_string_lossy().to_string()),
    );
    let dir_segs = filename::render_gallerydl_directory_segments_for_url(
        &config.filename_policy.folder_template,
        &config.site_display_name,
        &config.gallery_dl_extractor,
        source_url,
    );
    extractor.insert("directory".to_string(), json!(dir_segs));

    if config.filename_policy.split_media_folders {
        // Use gallery-dl's built-in `classify` postprocessor (runs on `prepare` hook BEFORE
        // disk-existence check & download), so files are checked and saved directly inside
        // `Images/` and `Videos/` rather than moved post-download.
        let classify_pp = json!({
            "name": "classify",
            "mapping": {
                "Images": filename::IMAGE_EXTENSIONS,
                "Videos": filename::VIDEO_EXTENSIONS,
            }
        });
        let mut pps = match config.gallery_dl_options.get("postprocessors") {
            Some(Value::Array(arr)) => arr.clone(),
            _ => Vec::new(),
        };
        let has_classify = pps.iter().any(|p| {
            p.as_str() == Some("classify")
                || p.get("name").and_then(|v| v.as_str()) == Some("classify")
        });
        if !has_classify {
            pps.push(classify_pp);
        }
        extractor.insert("postprocessors".to_string(), Value::Array(pps));
    }

    let gdl_filename = filename::render_gallerydl_filename_template_for(
        &config.filename_policy,
        &config.site_display_name,
        &config.gallery_dl_extractor,
    );
    if !gdl_filename.trim().is_empty() {
        extractor.insert("filename".to_string(), json!(gdl_filename));
    }

    if let Some(cf) = cookie_file {
        extractor.insert(
            "cookies".to_string(),
            json!(cf.to_string_lossy().to_string()),
        );
    }
    if config.use_archive {
        if let Some(af) = archive_file {
            extractor.insert(
                "archive".to_string(),
                json!(af.to_string_lossy().to_string()),
            );
        }
        if let Some(abort_n) = config.archive_abort_after.filter(|&n| n > 0) {
            // Respect explicit `skip` inside `gallery_dl.options` when provided by user
            if !config.gallery_dl_options.contains_key("skip") {
                extractor.insert("skip".to_string(), json!(format!("abort:{abort_n}")));
            }
        }
    }
    if let Some(proxy) = &config.proxy {
        if !proxy.trim().is_empty() {
            extractor.insert("proxy".to_string(), json!(proxy.trim()));
        }
    }
    if config.sleep_interval_sec[1] > 0 {
        extractor.insert(
            "sleep".to_string(),
            json!([config.sleep_interval_sec[0], config.sleep_interval_sec[1]]),
        );
    }
    if let Some([min_req, max_req]) = config.sleep_request_sec {
        if max_req > 0.0 {
            extractor.insert(
                "sleep-request".to_string(),
                json!([min_req.min(max_req), min_req.max(max_req)]),
            );
        }
    }
    if let Some(sec429) = config.sleep_429_sec.filter(|&s| s > 0) {
        extractor.insert("sleep-429".to_string(), json!(sec429));
    }
    if let Some(ua) = config.user_agent.as_deref() {
        if !ua.trim().is_empty() {
            extractor.insert("user-agent".to_string(), json!(ua.trim()));
        }
    }

    // Build top-level `downloader` config with default `progress: 0.5`, respecting user overrides
    let mut downloader = Map::new();
    if let Some(Value::Object(user_dl)) = config.gallery_dl_options.get("downloader") {
        for (k, v) in user_dl {
            downloader.insert(k.clone(), v.clone());
        }
    }
    if let Some(prog_val) = config.gallery_dl_options.get("downloader.progress") {
        downloader
            .entry("progress".to_string())
            .or_insert_with(|| prog_val.clone());
    }
    downloader
        .entry("progress".to_string())
        .or_insert_with(|| json!(0.5));

    if !config.gallery_dl_extractor.trim().is_empty() {
        let mut site_map = Map::new();
        for (k, v) in &config.gallery_dl_options {
            if k == "downloader" || k == "downloader.progress" || k == "postprocessors" {
                continue;
            }
            site_map.insert(k.clone(), v.clone());
        }
        if !gdl_filename.trim().is_empty() {
            site_map
                .entry("filename".to_string())
                .or_insert_with(|| json!(gdl_filename));
        }
        extractor.insert(
            config.gallery_dl_extractor.trim().to_string(),
            Value::Object(site_map),
        );
    }

    // Embedded ytdl config using custom ffmpeg location
    let mut ytdl = Map::new();
    ytdl.insert("enabled".to_string(), json!(config.gallery_dl_use_embedded_ytdl));
    if !config.binaries.ffmpeg.trim().is_empty() {
        let mut cmdline = Map::new();
        cmdline.insert("ffmpeg-location".to_string(), json!(config.binaries.ffmpeg));
        ytdl.insert("cmdline-args".to_string(), Value::Object(cmdline));
    }

    // Ugoira/postprocessor ffmpeg path injection
    let mut postprocessor = Map::new();
    if !config.binaries.ffmpeg.trim().is_empty() {
        let mut ugoira = Map::new();
        ugoira.insert("ffmpeg-location".to_string(), json!(config.binaries.ffmpeg));
        postprocessor.insert("ugoira".to_string(), Value::Object(ugoira));
    }

    let mut root = Map::new();
    root.insert("extractor".to_string(), Value::Object(extractor));
    root.insert("downloader".to_string(), Value::Object(downloader));
    root.insert("ytdl".to_string(), Value::Object(ytdl));
    root.insert("postprocessor".to_string(), Value::Object(postprocessor));
    Value::Object(root)
}

fn strip_ansi_codes(s: &str) -> String {
    static ANSI_RE: OnceLock<Regex> = OnceLock::new();
    let re = ANSI_RE.get_or_init(|| Regex::new(r"\x1b\[[0-9;]*[A-Za-z]").expect("ansi regex"));
    re.replace_all(s, "").into_owned()
}

fn parse_size_bytes(num_str: &str, unit_str: &str) -> Option<f64> {
    let val: f64 = num_str.trim().parse().ok()?;
    if !val.is_finite() || val < 0.0 {
        return None;
    }
    let mult = match unit_str.trim().to_ascii_lowercase().as_str() {
        "b" | "" => 1.0,
        "k" | "kb" | "kib" => 1024.0,
        "m" | "mb" | "mib" => 1024.0 * 1024.0,
        "g" | "gb" | "gib" => 1024.0 * 1024.0 * 1024.0,
        "t" | "tb" | "tib" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    Some(val * mult)
}

/// Parses real-time `gallery-dl` stderr download progress segments such as:
/// - `12.34MB / 28.50MB  4.20MB/s`
/// - `512.00kB / 1.25MB   256.00kB/s`
/// - `12.34MB  4.20MB/s` (unknown total size)
/// - `[download]  42.5% of 28.50MiB at 4.20MiB/s ETA 00:04` (embedded ytdl)
pub fn parse_gallery_dl_progress(segment: &str) -> Option<GalleryDlFileProgress> {
    let clean = strip_ansi_codes(segment);
    let trimmed = clean.trim();
    if trimmed.is_empty() {
        return None;
    }

    // 1. Standard gallery-dl HTTP progress with total: `12.34MB / 28.50MB  4.20MB/s`
    static GDL_FULL_RE: OnceLock<Regex> = OnceLock::new();
    let full_re = GDL_FULL_RE.get_or_init(|| {
        Regex::new(
            r"(?i)(?:^|\s)(\d+(?:\.\d+)?)\s*(TiB|TB|GiB|GB|MiB|MB|KiB|KB|T|G|M|K|B)\s*/\s*(\d+(?:\.\d+)?)\s*(TiB|TB|GiB|GB|MiB|MB|KiB|KB|T|G|M|K|B)(?:\s+(\d+(?:\.\d+)?)\s*(TiB|TB|GiB|GB|MiB|MB|KiB|KB|T|G|M|K|B)/s)?",
        )
        .expect("gdl full progress regex")
    });
    if let Some(caps) = full_re.captures(trimmed) {
        let dl = parse_size_bytes(&caps[1], &caps[2])?;
        let tot = parse_size_bytes(&caps[3], &caps[4])?;
        let speed = match (caps.get(5), caps.get(6)) {
            (Some(v), Some(u)) => parse_size_bytes(v.as_str(), u.as_str()),
            _ => None,
        };
        let dl_u64 = dl.round() as u64;
        let tot_u64 = tot.round() as u64;
        let pct = if tot > 0.0 {
            Some(((dl / tot) * 100.0).clamp(0.0, 100.0))
        } else {
            None
        };
        let eta_sec = match (speed, tot > dl) {
            (Some(sp), true) if sp > 1.0 => Some(((tot - dl) / sp).round() as u64),
            _ => None,
        };
        return Some(GalleryDlFileProgress {
            downloaded_bytes: Some(dl_u64),
            total_bytes: if tot_u64 > 0 { Some(tot_u64) } else { None },
            speed_bps: speed,
            percent: pct,
            eta_sec,
        });
    }

    // 2. Standard gallery-dl HTTP progress without total (chunked): `12.34MB  4.20MB/s`
    static GDL_CHUNKED_RE: OnceLock<Regex> = OnceLock::new();
    let chunked_re = GDL_CHUNKED_RE.get_or_init(|| {
        Regex::new(
            r"(?i)^(\d+(?:\.\d+)?)\s*(TiB|TB|GiB|GB|MiB|MB|KiB|KB|T|G|M|K|B)\s+(\d+(?:\.\d+)?)\s*(TiB|TB|GiB|GB|MiB|MB|KiB|KB|T|G|M|K|B)/s$",
        )
        .expect("gdl chunked progress regex")
    });
    if let Some(caps) = chunked_re.captures(trimmed) {
        let dl = parse_size_bytes(&caps[1], &caps[2])?;
        let speed = parse_size_bytes(&caps[3], &caps[4]);
        return Some(GalleryDlFileProgress {
            downloaded_bytes: Some(dl.round() as u64),
            total_bytes: None,
            speed_bps: speed,
            percent: None,
            eta_sec: None,
        });
    }

    // 3. Embedded yt-dlp progress line: `[download]  42.5% of 28.50MiB at 4.20MiB/s ETA 00:04`
    static YTDL_RE: OnceLock<Regex> = OnceLock::new();
    let ytdl_re = YTDL_RE.get_or_init(|| {
        Regex::new(
            r"(?i)\[download\]\s+(\d+(?:\.\d+)?)%\s+of\s+~?(\d+(?:\.\d+)?)\s*(TiB|TB|GiB|GB|MiB|MB|KiB|KB|T|G|M|K|B)(?:\s+at\s+(\d+(?:\.\d+)?)\s*(TiB|TB|GiB|GB|MiB|MB|KiB|KB|T|G|M|K|B)/s)?",
        )
        .expect("embedded ytdl regex")
    });
    if let Some(caps) = ytdl_re.captures(trimmed) {
        let pct = caps[1].parse::<f64>().ok().map(|v| v.clamp(0.0, 100.0))?;
        let tot = parse_size_bytes(&caps[2], &caps[3]);
        let dl = tot.map(|t| ((t * pct) / 100.0).round() as u64);
        let speed = match (caps.get(4), caps.get(5)) {
            (Some(v), Some(u)) => parse_size_bytes(v.as_str(), u.as_str()),
            _ => None,
        };
        let eta_sec = match (dl, tot, speed) {
            (Some(d), Some(t), Some(sp)) if t > d as f64 && sp > 1.0 => {
                Some(((t - d as f64) / sp).round() as u64)
            }
            _ => None,
        };
        return Some(GalleryDlFileProgress {
            downloaded_bytes: dl,
            total_bytes: tot.map(|t| t.round() as u64),
            speed_bps: speed,
            percent: Some(pct),
            eta_sec,
        });
    }

    None
}

/// Detects `gallery-dl` sleep / rate-limit wait log lines so the UI can show
/// e.g. `"요청 간격 대기 중..."` instead of looking frozen.
pub fn detect_gallery_dl_sleep(line: &str) -> Option<String> {
    let clean = strip_ansi_codes(line);
    let lower = clean.to_ascii_lowercase();
    if lower.trim().is_empty() {
        return None;
    }

    static SEC_RE: OnceLock<Regex> = OnceLock::new();
    let sec_re = SEC_RE
        .get_or_init(|| Regex::new(r"(?i)(\d+(?:\.\d+)?)\s*(?:seconds?|secs?|\bs\b)").expect("sec"));
    let sec_hint = sec_re.captures(&clean).and_then(|c| c.get(1)).map(|m| {
        if let Ok(v) = m.as_str().parse::<f64>() {
            if (v - v.round()).abs() < 0.05 {
                format!("{}초", v.round() as u64)
            } else {
                format!("{v:.1}초")
            }
        } else {
            format!("{}초", m.as_str())
        }
    });

    if lower.contains("429")
        || lower.contains("too many requests")
        || lower.contains("rate limit")
        || lower.contains("ratelimit")
        || lower.contains("sleep-429")
        || lower.contains("sleep_429")
    {
        return Some(match sec_hint {
            Some(s) => format!("요청 제한(429) 대기 중 ({s})..."),
            None => "요청 제한(429) 대기 중...".to_string(),
        });
    }

    if lower.contains("sleep_interval")
        || lower.contains("sleep_request")
        || lower.contains("sleep-request")
        || lower.contains("sleeping")
        || (lower.contains("waiting")
            && (lower.contains("second")
                || lower.contains("sec")
                || lower.contains("until")
                || lower.contains("request")
                || lower.contains("interval")))
    {
        return Some(match sec_hint {
            Some(s) => format!("요청 간격 대기 중 ({s})..."),
            None => "요청 간격 대기 중...".to_string(),
        });
    }

    None
}

/// Processes a single stderr segment from `gallery-dl`.
/// Returns `Some(line)` only when the segment is a normal non-progress log line suitable for `last_err`.
pub fn dispatch_stderr_segment(
    segment: String,
    is_live_cr: bool,
    prog_state: &Mutex<GalleryProgressState>,
    emit: &(dyn Fn(CoreEventPayload) + Send + Sync),
) -> Option<String> {
    if let Some(fp) = parse_gallery_dl_progress(&segment) {
        let payload = {
            let mut st = prog_state.lock().expect("gdl progress lock");
            st.downloaded_bytes = fp.downloaded_bytes;
            st.total_bytes = fp.total_bytes;
            st.speed_bps = fp.speed_bps;
            st.file_percent = fp.percent;
            st.eta_sec = fp.eta_sec;
            st.status_text = None;
            st.build_progress_payload()
        };
        emit(CoreEventPayload::Progress { progress: payload });
        return None;
    }

    // Do not spam raw incomplete carriage-return lines into job logs
    if is_live_cr {
        return None;
    }

    let trimmed = segment.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Some(wait_text) = detect_gallery_dl_sleep(&segment) {
        let payload = {
            let mut st = prog_state.lock().expect("gdl progress lock");
            st.status_text = Some(wait_text);
            st.speed_bps = None;
            st.eta_sec = None;
            st.build_progress_payload()
        };
        emit(CoreEventPayload::Progress { progress: payload });
    }

    emit(CoreEventPayload::Log {
        stream: "stderr".to_string(),
        line: segment.clone(),
    });
    Some(segment)
}

pub fn parse_gallery_dl_line(line: &str) -> Option<(String, bool)> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix("# ") {
        let path = rest.trim();
        if looks_like_path(path) {
            return Some((path.to_string(), true));
        }
        return None;
    }
    if looks_like_path(trimmed) {
        return Some((trimmed.to_string(), false));
    }
    None
}

fn looks_like_path(s: &str) -> bool {
    // Exclude progress/info/warning/error prefixes
    let lower = s.to_ascii_lowercase();
    if lower.starts_with('[')
        || lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("error:")
        || lower.starts_with("warning:")
    {
        return false;
    }
    // Contains file extension and path separator or Windows drive prefix
    let has_sep = s.contains('\\') || s.contains('/');
    let has_ext = Path::new(s).extension().is_some();
    (has_sep && has_ext) || (s.len() >= 3 && s.as_bytes()[1] == b':' && has_ext)
}

fn ffmpeg_env_override(config: &EffectiveJobConfig) -> Vec<(String, String)> {
    let ff = Path::new(&config.binaries.ffmpeg);
    if let Some(dir) = ff.parent() {
        if dir.is_dir() {
            let current = std::env::var("PATH").unwrap_or_default();
            let sep = if cfg!(windows) { ";" } else { ":" };
            return vec![(
                "PATH".to_string(),
                format!("{}{sep}{current}", dir.to_string_lossy()),
            )];
        }
    }
    Vec::new()
}

pub fn build_execute_args(
    cfg_path: &Path,
    config: &EffectiveJobConfig,
    has_cookie_file: bool,
    target_url: &str,
) -> Vec<String> {
    let mut args = vec![
        "--config-ignore".to_string(),
        "--no-colors".to_string(),
        "-c".to_string(),
        cfg_path.to_string_lossy().to_string(),
    ];
    if let Some(ext_dir) = config.gallery_dl_extractors_dir.as_deref() {
        if ext_dir.is_dir() {
            args.push("-X".to_string());
            args.push(ext_dir.to_string_lossy().to_string());
        }
    }
    if let Some(max_n) = config.max_items.filter(|&n| n > 0) {
        args.push("--range".to_string());
        args.push(format!("1-{max_n}"));
    }
    if let Some(da) = config.date_after.as_deref() {
        if let Some((iso, _)) = crate::profile::normalize_date_after(da) {
            args.push("--date-after".to_string());
            args.push(iso);
        }
    }
    if !has_cookie_file && config.firefox_cookie_fallback {
        args.push("--cookies-from-browser".to_string());
        args.push("firefox".to_string());
    }
    args.push(target_url.to_string());
    args
}

fn write_temp_config(val: &Value) -> CoreResult<NamedTempFile> {
    let mut tmp = tempfile::Builder::new()
        .prefix("cd_gdl_")
        .suffix(".json")
        .tempfile()?;
    let json =
        serde_json::to_string_pretty(val).map_err(|e| CoreError::Internal(e.to_string()))?;
    tmp.write_all(json.as_bytes())?;
    tmp.flush()?;
    Ok(tmp)
}

#[async_trait]
impl EngineRunner for GalleryDlRunner {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::GalleryDl
    }

    async fn inspect(&self, ctx: &InspectContext) -> CoreResult<InspectMetadata> {
        let program = &ctx.config.binaries.gallery_dl;
        let cfg_val =
            build_temp_config_for_url(&ctx.config, ctx.cookie_file.as_deref(), None, Some(&ctx.url));
        let tmp_cfg = write_temp_config(&cfg_val)?;
        let target_url = build_effective_url(&ctx.url, ctx.config.gallery_dl_use_generic_prefix);

        let mut args = vec![
            "--config-ignore".to_string(),
            "--no-colors".to_string(),
            "-c".to_string(),
            tmp_cfg.path().to_string_lossy().to_string(),
            "-j".to_string(),
            "--range".to_string(),
            "1-50".to_string(),
        ];
        if let Some(ext_dir) = ctx.config.gallery_dl_extractors_dir.as_deref() {
            if ext_dir.is_dir() {
                args.push("-X".to_string());
                args.push(ext_dir.to_string_lossy().to_string());
            }
        }
        if ctx.cookie_file.is_none() && ctx.config.firefox_cookie_fallback {
            args.push("--cookies-from-browser".to_string());
            args.push("firefox".to_string());
        }
        args.push(target_url);

        let env_extra = ffmpeg_env_override(&ctx.config);
        let mut proc = spawn_managed_command(program, &args, None, &env_extra, false)?;
        let stdout = proc.stdout.take();
        let stderr = proc.stderr.take();

        let out_task = tokio::spawn(async move {
            match stdout {
                Some(s) => read_lossy_to_string(s).await,
                None => String::new(),
            }
        });
        let err_task = tokio::spawn(async move {
            match stderr {
                Some(s) => read_lossy_to_string(s).await,
                None => String::new(),
            }
        });

        let wait_res = tokio::time::timeout(Duration::from_secs(30), proc.child.wait()).await;
        let status = match wait_res {
            Ok(Ok(s)) => s,
            Ok(Err(e)) => return Err(CoreError::Process(e.to_string())),
            Err(_) => {
                proc.controller.force_kill();
                return Err(CoreError::Process(
                    "gallery-dl inspect timed out".to_string(),
                ));
            }
        };

        let out = out_task.await.unwrap_or_default();
        let err = err_task.await.unwrap_or_default();
        drop(tmp_cfg);

        if !status.success() {
            return Err(CoreError::Process(format!(
                "gallery-dl inspect failed (exit {:?}): {}",
                status.code(),
                err.lines().last().unwrap_or("unknown error")
            )));
        }

        let mut meta = InspectMetadata::default();
        if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&out) {
            let mut file_count = 0u64;
            for item in &items {
                if let Some(arr) = item.as_array() {
                    let kind = arr.first().and_then(|v| v.as_i64()).unwrap_or(0);
                    if kind == 3 {
                        file_count += 1;
                    }
                    if let Some(info) = arr.last().and_then(|v| v.as_object()) {
                        if meta.title.is_none() {
                            meta.title = info
                                .get("title")
                                .or_else(|| info.get("content"))
                                .and_then(|v| v.as_str())
                                .map(|s| s.chars().take(120).collect());
                        }
                        if meta.uploader.is_none() {
                            meta.uploader = info
                                .get("user")
                                .and_then(|u| u.get("name"))
                                .or_else(|| info.get("author").and_then(|a| a.get("name")))
                                .or_else(|| info.get("uploader"))
                                .and_then(|v| v.as_str())
                                .map(str::to_string);
                        }
                    }
                }
            }
            meta.item_count = if file_count > 0 {
                Some(file_count)
            } else {
                Some(items.len() as u64)
            };
        }
        Ok(meta)
    }

    async fn execute(&self, ctx: &RunnerContext) -> CoreResult<RunnerResult> {
        fs::create_dir_all(&ctx.config.download_root)?;

        let program = &ctx.config.binaries.gallery_dl;
        let cfg_val = build_temp_config_for_url(
            &ctx.config,
            ctx.cookie_file.as_deref(),
            ctx.archive_file.as_deref(),
            Some(&ctx.url),
        );
        let tmp_cfg = write_temp_config(&cfg_val)?;
        let target_url = build_effective_url(&ctx.url, ctx.config.gallery_dl_use_generic_prefix);

        let args = build_execute_args(
            tmp_cfg.path(),
            &ctx.config,
            ctx.cookie_file.is_some(),
            &target_url,
        );

        let cmd_line = format_command_line(program, &args);
        ctx.record_command(cmd_line.clone());

        let env_extra = ffmpeg_env_override(&ctx.config);
        let mut proc = spawn_managed_command(program, &args, None, &env_extra, false)?;
        let stdout = proc.stdout.take();
        let stderr = proc.stderr.take();
        let controller = proc.controller.clone();

        let initial_title = filename::extract_profile_account_from_url(
            &ctx.url,
            &ctx.config.gallery_dl_extractor,
        )
        .map(|acct| format!("{} · @{acct}", ctx.config.site_display_name));

        if let Some(ref title) = initial_title {
            ctx.emit_event(CoreEventPayload::Metadata {
                title: Some(title.clone()),
                thumbnail_url: None,
            });
        }

        let saved_files = Arc::new(Mutex::new(Vec::<String>::new()));
        let skipped_count = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let prog_state = Arc::new(Mutex::new(GalleryProgressState::with_max_items(
            ctx.config.max_items,
        )));

        let saved_out = saved_files.clone();
        let skipped_out = skipped_count.clone();
        let prog_out = prog_state.clone();
        let emit_out = ctx.emit.clone();

        let out_task = tokio::spawn(async move {
            if let Some(s) = stdout {
                read_lossy_lines(s, |line| {
                    if let Some((path, skipped)) = parse_gallery_dl_line(&line) {
                        // Record raw stdout path/skip (`# ...`) line in DB logs for debugging
                        emit_out(CoreEventPayload::Log {
                            stream: "stdout".to_string(),
                            line: line.clone(),
                        });
                        if skipped {
                            skipped_out.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        } else {
                            saved_out.lock().expect("saved lock").push(path.clone());
                        }
                        let filename = Path::new(&path)
                            .file_name()
                            .and_then(|n| n.to_str())
                            .map(str::to_string);

                        let (total_seen, eff_total, new_thumb, payload) = {
                            let mut st = prog_out.lock().expect("gdl progress lock");
                            st.current_items += 1;
                            st.current_filename = filename;
                            st.downloaded_bytes = None;
                            st.total_bytes = None;
                            st.speed_bps = None;
                            st.file_percent = None;
                            st.eta_sec = None;
                            st.status_text = None;

                            let mut captured_thumb = None;
                            if !skipped
                                && st.first_image_thumb.is_none()
                                && is_image_file(Path::new(&path))
                            {
                                st.first_image_thumb = Some(path.clone());
                                captured_thumb = Some(path.clone());
                            }
                            let (tot, _) = st.effective_total_items();
                            (
                                st.current_items,
                                tot,
                                captured_thumb,
                                st.build_progress_payload(),
                            )
                        };

                        if let Some(thumb_path) = new_thumb {
                            emit_out(CoreEventPayload::Metadata {
                                title: None,
                                thumbnail_url: Some(thumb_path),
                            });
                        }

                        emit_out(CoreEventPayload::ItemSaved {
                            path,
                            item_index: total_seen,
                            total_items: eff_total,
                            skipped,
                        });
                        emit_out(CoreEventPayload::Progress { progress: payload });
                    } else if !line.trim().is_empty() {
                        if let Some(wait_text) = detect_gallery_dl_sleep(&line) {
                            let payload = {
                                let mut st = prog_out.lock().expect("gdl progress lock");
                                st.status_text = Some(wait_text);
                                st.speed_bps = None;
                                st.eta_sec = None;
                                st.build_progress_payload()
                            };
                            emit_out(CoreEventPayload::Progress { progress: payload });
                        }
                        emit_out(CoreEventPayload::Log {
                            stream: "stdout".to_string(),
                            line,
                        });
                    }
                })
                .await;
            }
        });

        let prog_err = prog_state.clone();
        let emit_err = ctx.emit.clone();
        let err_task = tokio::spawn(async move {
            let mut last_err = String::new();
            if let Some(s) = stderr {
                read_lossy_cr_lf(s, |seg, is_live_cr| {
                    if let Some(err_line) =
                        dispatch_stderr_segment(seg, is_live_cr, &prog_err, emit_err.as_ref())
                    {
                        last_err = err_line;
                    }
                })
                .await;
            }
            last_err
        });

        let mut control_rx = ctx.control_rx.clone();
        let mut cancelled = false;
        let mut graceful_cancel = false;

        let exit_status = loop {
            tokio::select! {
                res = proc.child.wait() => {
                    break res.map_err(|e| CoreError::Process(e.to_string()))?;
                }
                changed = control_rx.changed() => {
                    if changed.is_err() {
                        continue;
                    }
                    let sig = *control_rx.borrow();
                    match sig {
                        ControlSignal::Run => {}
                        ControlSignal::GracefulStop => {
                            cancelled = true;
                            graceful_cancel = true;
                            controller.send_graceful_stop(GracefulStopKind::CtrlBreak).await;
                            let waited = tokio::time::timeout(Duration::from_secs(5), proc.child.wait()).await;
                            match waited {
                                Ok(Ok(s)) => break s,
                                _ => {
                                    controller.force_kill();
                                    break proc.child.wait().await.map_err(|e| CoreError::Process(e.to_string()))?;
                                }
                            }
                        }
                        ControlSignal::ForceKill => {
                            cancelled = true;
                            graceful_cancel = false;
                            controller.force_kill();
                            break proc.child.wait().await.map_err(|e| CoreError::Process(e.to_string()))?;
                        }
                    }
                }
            }
        };

        let _ = out_task.await;
        let last_err = err_task.await.unwrap_or_default();
        // Temp config file is automatically deleted here
        drop(tmp_cfg);

        let files = saved_files.lock().expect("saved lock").clone();
        let skipped = skipped_count.load(std::sync::atomic::Ordering::Relaxed);
        let thumbnail_url = prog_state
            .lock()
            .expect("gdl progress lock")
            .first_image_thumb
            .clone();

        let abort_note = match ctx.config.archive_abort_after.filter(|&n| n > 0) {
            Some(n) if skipped >= u64::from(n) => {
                format!(" (연속 스킵 중단 기준 archive_abort_after={n} 도달 가능)")
            }
            _ => String::new(),
        };
        ctx.emit_event(CoreEventPayload::Log {
            stream: "system".to_string(),
            line: format!(
                "[gallery-dl] 종료 (exit={:?}): 저장 {}건, 스킵 {}건{abort_note}",
                exit_status.code(),
                files.len(),
                skipped
            ),
        });

        if cancelled {
            return Ok(RunnerResult {
                saved_files: files,
                skipped_count: skipped,
                command_line: cmd_line,
                title: initial_title,
                thumbnail_url,
                cancelled: true,
                graceful_cancel,
            });
        }

        if !exit_status.success() {
            return Err(CoreError::Process(format!(
                "gallery-dl exited with {:?}: {}",
                exit_status.code(),
                if last_err.is_empty() {
                    "download failed".to_string()
                } else {
                    last_err
                }
            )));
        }

        Ok(RunnerResult {
            saved_files: files,
            skipped_count: skipped,
            command_line: cmd_line,
            title: initial_title,
            thumbnail_url,
            cancelled: false,
            graceful_cancel: false,
        })
    }
}
