use async_trait::async_trait;
use chrono::Local;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::auth::extract_streamlink_http_cookies;
use crate::error::{CoreError, CoreResult};
use crate::filename::sanitize_segment;
use crate::process::{
    format_command_line, read_lossy_lines, read_lossy_to_string, spawn_managed_command,
    GracefulStopKind,
};
use crate::profile::EffectiveJobConfig;
use crate::protocol::{
    CoreEventPayload, EngineKind, MediaFormatInfo, ProgressPayload, QualityPreset,
};
use crate::runner::{
    ControlSignal, EngineRunner, InspectContext, InspectMetadata, RunnerContext, RunnerResult,
};

/// Standardized metadata fields exposed by Streamlink plugins via `--json`
/// (supported across Chzzk, Twitch, YouTube, SOOP, Kick, TwitCasting, etc.).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StreamlinkMetadata {
    pub id: Option<String>,
    pub author: Option<String>,
    pub title: Option<String>,
    pub category: Option<String>,
}

/// Live stream recording runner backed by `streamlink`.
///
/// - Queries `streamlink --json` before recording to retrieve standard plugin metadata
///   (`author`, `title`, `id`, `category`) so `{uploader}` / `{playlist_or_uploader}`
///   folders and recording titles work across all Streamlink-supported sites.
/// - Records into a crash-safe temporary `.ts` file (`-o <path>.ts`).
/// - Converts Netscape `cookies.txt` into `--http-cookie KEY=VALUE` arguments
///   while redacting secret cookie values from logged/persisted command lines.
/// - Polls the `.ts` file metadata every 1 second to emit `ProgressPayload::Live`
///   without relying on console output parsing.
/// - On `ControlSignal::GracefulStop`, terminates streamlink cleanly and returns
///   the recorded `.ts` as a completed recording so downstream FFmpeg remuxing or
///   lossless timestamp normalization can finalize the output cleanly.
pub struct StreamlinkRunner;

/// Maps `QualityPreset` / `custom_format_expr` into a streamlink stream selection expression.
pub fn select_stream_quality(cfg: &EffectiveJobConfig) -> String {
    if cfg.quality_preset == QualityPreset::Custom {
        if let Some(expr) = cfg
            .custom_format_expr
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            return expr.trim().to_string();
        }
    }
    match cfg.quality_preset {
        QualityPreset::AudioOnly => "audio_only,audio,worst".to_string(),
        QualityPreset::P2160 => "2160p60,2160p,1440p60,1440p,1080p60,1080p,best".to_string(),
        QualityPreset::P1440 => "1440p60,1440p,1080p60,1080p,best".to_string(),
        QualityPreset::P1080 => "1080p60,1080p,720p60,720p,best".to_string(),
        QualityPreset::P720 => "720p60,720p,480p,best".to_string(),
        QualityPreset::P480 => "480p,360p,best".to_string(),
        QualityPreset::Best | QualityPreset::Inherit | QualityPreset::Custom => "best".to_string(),
    }
}

/// Extracts host domain from a URL for Netscape cookie domain matching.
pub fn extract_url_domain(url_str: &str) -> Option<String> {
    url::Url::parse(url_str.trim())
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
}

/// Derives a clean, human-readable label (e.g. channel ID / username / host) from a live URL.
pub fn derive_live_label(url_str: &str) -> String {
    if let Ok(parsed) = url::Url::parse(url_str.trim()) {
        let seg = parsed
            .path_segments()
            .and_then(|segs| segs.filter(|s| !s.is_empty()).last())
            .map(str::to_string);
        if let Some(s) = seg {
            if !s.eq_ignore_ascii_case("live") && !s.eq_ignore_ascii_case("watch") {
                return s;
            }
        }
        if let Some(host) = parsed.host_str() {
            return host.trim_start_matches("www.").to_string();
        }
    }
    "live_stream".to_string()
}

/// Resolves the destination directory for a live recording by expanding `folder_template`
/// tokens (`{site}`, `{uploader}`, `{playlist_or_uploader}`, `{playlist}`, `{subcategory}`,
/// `{date}`, `{id}`) using Streamlink plugin metadata (falling back to URL channel ID).
pub fn resolve_live_output_dir(
    url_str: &str,
    cfg: &EffectiveJobConfig,
    meta: Option<&StreamlinkMetadata>,
) -> PathBuf {
    let policy = &cfg.filename_policy;
    let tpl = policy.folder_template.trim();
    let fallback_label = derive_live_label(url_str);

    let uploader_raw = meta
        .and_then(|m| m.author.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&fallback_label);
    let category_raw = meta
        .and_then(|m| m.category.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("");
    let id_raw = meta
        .and_then(|m| m.id.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&fallback_label);

    let mut dir = if tpl.is_empty() {
        cfg.output_dir.clone()
    } else {
        let clean_site = sanitize_segment(
            &cfg.site_display_name,
            80,
            policy.emoji_policy,
            policy.forbidden_char_policy,
        );
        let site_val = if clean_site.is_empty() {
            "Media".to_string()
        } else {
            clean_site
        };
        let clean_uploader = sanitize_segment(
            uploader_raw,
            80,
            policy.emoji_policy,
            policy.forbidden_char_policy,
        );
        let uploader_val = if clean_uploader.is_empty() {
            "Unknown".to_string()
        } else {
            clean_uploader
        };
        let clean_category = sanitize_segment(
            category_raw,
            80,
            policy.emoji_policy,
            policy.forbidden_char_policy,
        );
        let clean_id = sanitize_segment(
            id_raw,
            80,
            policy.emoji_policy,
            policy.forbidden_char_policy,
        );
        let date_str = Local::now().format("%Y%m%d").to_string();

        let mut base = cfg.download_root.clone();
        for seg in tpl
            .replace('\\', "/")
            .split('/')
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let rendered = seg
                .replace("{site}", &site_val)
                .replace("{playlist_or_uploader}", &uploader_val)
                .replace("{uploader}", &uploader_val)
                .replace("{playlist}", &clean_category)
                .replace("{subcategory}", &clean_category)
                .replace("{date}", &date_str)
                .replace("{id}", &clean_id);
            let clean_seg = sanitize_segment(
                &rendered,
                80,
                policy.emoji_policy,
                policy.forbidden_char_policy,
            );
            if !clean_seg.is_empty() {
                base.push(clean_seg);
            }
        }
        base
    };

    if policy.split_media_folders {
        let already = dir
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.eq_ignore_ascii_case("Videos"))
            .unwrap_or(false);
        if !already {
            dir.push("Videos");
        }
    }
    dir
}

/// Builds a unique `.ts` recording path honoring `folder_template`, `split_media_folders`,
/// plugin metadata (`author`/`title`), sanitization policy, and suffix.
pub fn build_ts_output_path(url_str: &str, cfg: &EffectiveJobConfig) -> PathBuf {
    build_ts_output_path_with_meta(url_str, cfg, None)
}

pub fn build_ts_output_path_with_meta(
    url_str: &str,
    cfg: &EffectiveJobConfig,
    meta: Option<&StreamlinkMetadata>,
) -> PathBuf {
    let base_dir = resolve_live_output_dir(url_str, cfg, meta);
    let stamp = Local::now().format("%Y%m%d_%H%M%S").to_string();
    let fallback_label = derive_live_label(url_str);

    let title_or_author = meta
        .and_then(|m| {
            let t = m.title.as_deref().map(str::trim).filter(|s| !s.is_empty());
            let a = m.author.as_deref().map(str::trim).filter(|s| !s.is_empty());
            t.or(a)
        })
        .unwrap_or(&fallback_label);

    let clean_label = sanitize_segment(
        title_or_author,
        cfg.filename_policy.max_title_length.clamp(30, 120),
        cfg.filename_policy.emoji_policy,
        cfg.filename_policy.forbidden_char_policy,
    );
    let label = if clean_label.is_empty() {
        "live".to_string()
    } else {
        clean_label
    };
    let stem = format!("{stamp}_{label}_live{}", cfg.filename_suffix);
    let initial = base_dir.join(format!("{stem}.ts"));
    if !initial.exists() {
        return initial;
    }
    for idx in 1..=999 {
        let candidate = base_dir.join(format!("{stem}_{idx}.ts"));
        if !candidate.exists() {
            return candidate;
        }
    }
    initial
}

pub fn format_live_card_title(url_str: &str, meta: Option<&StreamlinkMetadata>) -> String {
    let author = meta
        .and_then(|m| m.author.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let title = meta
        .and_then(|m| m.title.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    match (author, title) {
        (Some(a), Some(t)) => format!("LIVE · {a} - {t}"),
        (Some(a), None) => format!("LIVE · {a}"),
        (None, Some(t)) => format!("LIVE · {t}"),
        (None, None) => format!("LIVE · {}", derive_live_label(url_str)),
    }
}

/// Returns true when the URL targets SOOP (formerly AfreecaTV).
pub fn is_soop_url(url_str: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url_str.trim()) else {
        return false;
    };
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    host == "sooplive.com"
        || host.ends_with(".sooplive.com")
        || host == "sooplive.co.kr"
        || host.ends_with(".sooplive.co.kr")
        || host == "afreecatv.com"
        || host.ends_with(".afreecatv.com")
}

fn map_soop_flag_to_grid(arg: &str) -> String {
    match arg {
        "--soop-username" => "--soop-grid-username".to_string(),
        "--soop-password" => "--soop-grid-password".to_string(),
        "--soop-stream-password" => "--soop-grid-stream-password".to_string(),
        other => {
            if let Some(rest) = other.strip_prefix("--soop-username=") {
                format!("--soop-grid-username={rest}")
            } else if let Some(rest) = other.strip_prefix("--soop-password=") {
                format!("--soop-grid-password={rest}")
            } else if let Some(rest) = other.strip_prefix("--soop-stream-password=") {
                format!("--soop-grid-stream-password={rest}")
            } else {
                other.to_string()
            }
        }
    }
}

fn has_auto_soop_grid_plugin(url: &str, cfg: &EffectiveJobConfig) -> bool {
    let has_user_plugin_dir = cfg
        .streamlink_extra_args
        .iter()
        .any(|a| a == "--plugin-dir" || a.starts_with("--plugin-dir="));
    is_soop_url(url)
        && !has_user_plugin_dir
        && cfg
            .streamlink_plugins_dir
            .as_deref()
            .map(|d| d.join("soop_grid.py").is_file())
            .unwrap_or(false)
}

fn map_soop_grid_flag_to_builtin(arg: &str) -> Option<String> {
    let pairs = [
        ("--soop-grid-username", "--soop-username"),
        ("--soop-grid-account", "--soop-username"),
        ("--soop-grid-password", "--soop-password"),
        ("--soop-grid-stream-password", "--soop-stream-password"),
        ("--soop-grid-purge-credentials", "--soop-purge-credentials"),
    ];
    for (from, to) in pairs {
        if arg == from {
            return Some(to.to_string());
        }
        if let Some(rest) = arg.strip_prefix(&format!("{from}=")) {
            return Some(format!("{to}={rest}"));
        }
    }
    None
}

fn is_soop_grid_value_flag_to_skip(arg: &str) -> bool {
    matches!(
        arg,
        "--soop-grid-transport"
            | "--soop-grid-startup-retries"
            | "--soop-grid-startup-window"
            | "--soop-grid-duration"
            | "--soop-grid-max-bytes"
            | "--soop-grid-diagnostics"
    )
}

fn build_builtin_soop_metadata_extra_args(cfg: &EffectiveJobConfig) -> Vec<String> {
    let mut out = Vec::new();
    let mut skip_next = false;
    for raw in &cfg.streamlink_extra_args {
        if skip_next {
            skip_next = false;
            continue;
        }
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(mapped) = map_soop_grid_flag_to_builtin(trimmed) {
            out.push(mapped);
            continue;
        }
        if is_soop_grid_value_flag_to_skip(trimmed) {
            skip_next = true;
            continue;
        }
        if trimmed.starts_with("--soop-grid-") {
            continue;
        }
        out.push(trimmed.to_string());
    }
    out
}

/// Auto-wires the bundled `soop_grid.py` Streamlink plugin for SOOP URLs and maps
/// `--soop-*` auth flags to `--soop-grid-*`. For password-only rooms without an
/// account login, delegates to built-in HLS (`--soop-grid-transport hls`).
fn build_effective_streamlink_extra_args(url: &str, cfg: &EffectiveJobConfig) -> Vec<String> {
    if !has_auto_soop_grid_plugin(url, cfg) {
        return cfg
            .streamlink_extra_args
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
    }

    let plugins_dir = cfg
        .streamlink_plugins_dir
        .as_ref()
        .expect("checked above");
    let mut out = vec![
        "--plugin-dir".to_string(),
        plugins_dir.to_string_lossy().to_string(),
    ];
    let mut has_username = false;
    let mut has_stream_pw = false;
    let mut has_transport = false;

    for raw in &cfg.streamlink_extra_args {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mapped = map_soop_flag_to_grid(trimmed);
        if mapped == "--soop-grid-username" || mapped.starts_with("--soop-grid-username=") {
            has_username = true;
        }
        if mapped == "--soop-grid-stream-password"
            || mapped.starts_with("--soop-grid-stream-password=")
        {
            has_stream_pw = true;
        }
        if mapped == "--soop-grid-transport" || mapped.starts_with("--soop-grid-transport=") {
            has_transport = true;
        }
        out.push(mapped);
    }

    // `soop_grid.py` requires `--soop-grid-transport hls` for password-only rooms without login.
    if has_stream_pw && !has_username && !has_transport {
        out.push("--soop-grid-transport".to_string());
        out.push("hls".to_string());
    }
    out
}

/// Builds the full `streamlink` argument vector for recording into `ts_output_path`.
///
/// NOTE: The returned vector contains real `--http-cookie KEY=VALUE` pairs for execution.
/// Always pass it through `redact_streamlink_args()` before logging or storing `command_line`.
pub fn build_streamlink_args(
    url: &str,
    cfg: &EffectiveJobConfig,
    ts_output_path: &Path,
    cookie_file: Option<&Path>,
) -> CoreResult<Vec<String>> {
    let mut args = vec![
        "--force".to_string(),
        "--loglevel".to_string(),
        "info".to_string(),
        "-o".to_string(),
        ts_output_path.to_string_lossy().to_string(),
    ];

    if !cfg.binaries.ffmpeg.trim().is_empty() {
        args.push("--ffmpeg-ffmpeg".to_string());
        args.push(cfg.binaries.ffmpeg.clone());
    }

    if let Some(proxy) = cfg.proxy.as_deref().filter(|s| !s.trim().is_empty()) {
        args.push("--http-proxy".to_string());
        args.push(proxy.trim().to_string());
    }

    if let Some(ua) = cfg.user_agent.as_deref().filter(|s| !s.trim().is_empty()) {
        args.push("--http-header".to_string());
        args.push(format!("User-Agent={}", ua.trim()));
    }

    if let Some(cfile) = cookie_file {
        if let Some(domain) = extract_url_domain(url) {
            let pairs = extract_streamlink_http_cookies(cfile, &domain)?;
            for (k, v) in pairs {
                args.push("--http-cookie".to_string());
                args.push(format!("{k}={v}"));
            }
        }
    }

    args.extend(build_effective_streamlink_extra_args(url, cfg));

    args.push(url.to_string());
    args.push(select_stream_quality(cfg));
    Ok(args)
}

/// Builds `streamlink --json` arguments for live metadata/stream discovery.
pub fn build_inspect_args(
    url: &str,
    cfg: &EffectiveJobConfig,
    cookie_file: Option<&Path>,
) -> CoreResult<Vec<String>> {
    build_inspect_args_with_extra(url, cfg, cookie_file, build_effective_streamlink_extra_args(url, cfg))
}

/// Builds `streamlink --json` arguments specifically for pre-record metadata (`author`, `title`,
/// `id`, `category`). Because sideloaded `soop_grid.py` does not implement Streamlink metadata
/// getters, SOOP URLs temporarily query the built-in `soop` plugin while actual recording still
/// uses `soop_grid.py`.
pub fn build_metadata_inspect_args(
    url: &str,
    cfg: &EffectiveJobConfig,
    cookie_file: Option<&Path>,
) -> CoreResult<Vec<String>> {
    let extra = if has_auto_soop_grid_plugin(url, cfg) {
        build_builtin_soop_metadata_extra_args(cfg)
    } else {
        build_effective_streamlink_extra_args(url, cfg)
    };
    build_inspect_args_with_extra(url, cfg, cookie_file, extra)
}

fn build_inspect_args_with_extra(
    url: &str,
    cfg: &EffectiveJobConfig,
    cookie_file: Option<&Path>,
    extra_args: Vec<String>,
) -> CoreResult<Vec<String>> {
    let mut args = vec!["--json".to_string()];
    if let Some(proxy) = cfg.proxy.as_deref().filter(|s| !s.trim().is_empty()) {
        args.push("--http-proxy".to_string());
        args.push(proxy.trim().to_string());
    }
    if let Some(ua) = cfg.user_agent.as_deref().filter(|s| !s.trim().is_empty()) {
        args.push("--http-header".to_string());
        args.push(format!("User-Agent={}", ua.trim()));
    }
    if let Some(cfile) = cookie_file {
        if let Some(domain) = extract_url_domain(url) {
            let pairs = extract_streamlink_http_cookies(cfile, &domain)?;
            for (k, v) in pairs {
                args.push("--http-cookie".to_string());
                args.push(format!("{k}={v}"));
            }
        }
    }
    args.extend(extra_args);
    args.push(url.to_string());
    Ok(args)
}

fn is_secret_streamlink_flag(flag_name: &str) -> bool {
    let lower = flag_name.to_ascii_lowercase();
    if !lower.starts_with('-') {
        return false;
    }
    if lower.contains("purge-") || lower.contains("force-") {
        return false;
    }
    lower == "--http-cookie"
        || lower.contains("password")
        || lower.contains("passwd")
        || lower.contains("secret")
        || lower.contains("token")
        || lower.contains("api-header")
        || lower.contains("api-key")
        || lower.contains("apikey")
        || lower.contains("auth")
}

/// Redacts raw cookie values and secret credentials (`--http-cookie`, `--*-password`,
/// `--*-token*`, `--*-api-header`, etc.) so session tokens and passwords never leak
/// into DB `command_line`, logs, CLI JSON, GUI, or MCP responses.
pub fn redact_streamlink_args(args: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(args.len());
    let mut redact_next = false;
    for arg in args {
        if redact_next {
            if arg.starts_with('-') {
                // Previous flag turned out to be a boolean flag with no value.
                redact_next = false;
            } else {
                let masked = match arg.split_once('=') {
                    Some((k, _)) => format!("{k}=[REDACTED]"),
                    None => "[REDACTED]".to_string(),
                };
                out.push(masked);
                redact_next = false;
                continue;
            }
        }
        if let Some((flag, rest)) = arg.split_once('=') {
            if is_secret_streamlink_flag(flag) {
                let masked = match rest.split_once('=') {
                    Some((k, _)) => format!("{flag}={k}=[REDACTED]"),
                    None => format!("{flag}=[REDACTED]"),
                };
                out.push(masked);
                continue;
            }
        } else if is_secret_streamlink_flag(arg) {
            out.push(arg.clone());
            redact_next = true;
            continue;
        }
        out.push(arg.clone());
    }
    out
}

/// Computes `ProgressPayload::Live` from two consecutive `.ts` file size polls.
///
/// `bitrate_bps` is instantaneous bits per second (`delta_bytes * 8 / delta_secs`).
pub fn compute_live_progress(
    prev_bytes: u64,
    curr_bytes: u64,
    delta_secs: f64,
    elapsed_sec: u64,
) -> ProgressPayload {
    let delta_bytes = curr_bytes.saturating_sub(prev_bytes);
    let bitrate_bps = if delta_secs > 0.01 {
        let bps = (delta_bytes as f64 * 8.0) / delta_secs;
        if bps.is_finite() && bps >= 0.0 {
            Some(bps)
        } else {
            None
        }
    } else {
        None
    };

    ProgressPayload::Live {
        elapsed_sec,
        recorded_bytes: curr_bytes,
        bitrate_bps,
    }
}

/// Parses `streamlink --json` metadata fields (`id`, `author`, `title`, `category`).
pub fn parse_streamlink_metadata(raw: &str) -> CoreResult<StreamlinkMetadata> {
    let v: serde_json::Value = serde_json::from_str(raw.trim())
        .map_err(|e| CoreError::Process(format!("failed to parse streamlink --json: {e}")))?;

    if let Some(err) = v.get("error").and_then(|e| e.as_str()) {
        return Err(CoreError::Process(format!("streamlink: {err}")));
    }

    let meta = v.get("metadata");
    let pick = |key: &str| -> Option<String> {
        meta.and_then(|m| m.get(key))
            .and_then(|val| {
                val.as_str()
                    .map(str::to_string)
                    .or_else(|| val.as_i64().map(|n| n.to_string()))
                    .or_else(|| val.as_u64().map(|n| n.to_string()))
            })
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    };

    Ok(StreamlinkMetadata {
        id: pick("id"),
        author: pick("author"),
        title: pick("title"),
        category: pick("category").or_else(|| pick("game")),
    })
}

/// Parses `streamlink --json` output into `InspectMetadata`.
pub fn parse_inspect_json(raw: &str) -> CoreResult<InspectMetadata> {
    let meta = parse_streamlink_metadata(raw)?;
    let v: serde_json::Value = serde_json::from_str(raw.trim())
        .map_err(|e| CoreError::Process(format!("failed to parse streamlink --json: {e}")))?;

    let mut formats = Vec::new();
    if let Some(streams) = v.get("streams").and_then(|s| s.as_object()) {
        for (name, stream_obj) in streams {
            let kind = stream_obj
                .get("type")
                .and_then(|t| t.as_str())
                .map(str::to_string);
            let is_audio = name.to_ascii_lowercase().contains("audio");
            formats.push(MediaFormatInfo {
                format_id: name.clone(),
                ext: Some("ts".to_string()),
                resolution: Some(name.clone()),
                fps: None,
                vcodec: None,
                acodec: None,
                filesize: None,
                filesize_approx: None,
                tbr: None,
                has_video: !is_audio,
                has_audio: true,
                note: kind,
            });
        }
    }

    Ok(InspectMetadata {
        title: meta.title,
        uploader: meta.author,
        thumbnail_url: None,
        duration_sec: None,
        item_count: Some(1),
        formats,
        warnings: Vec::new(),
    })
}

fn ensure_streamlink_configured(cfg: &EffectiveJobConfig) -> CoreResult<String> {
    let bin = cfg.binaries.streamlink.trim();
    if bin.is_empty() {
        return Err(CoreError::Config(
            "streamlink 실행 파일 경로가 설정되지 않았습니다. 설정 → Tools에서 streamlink.exe 경로를 지정하세요."
                .to_string(),
        ));
    }
    if crate::updater::is_windows_installer_binary(Path::new(bin)) {
        return Err(CoreError::Config(
            "선택된 streamlink 바이너리가 설치 프로그램입니다. 설치 후 실제 streamlink.exe 경로를 지정하세요."
                .to_string(),
        ));
    }
    Ok(bin.to_string())
}

async fn fetch_pre_record_metadata(
    bin: &str,
    url: &str,
    cfg: &EffectiveJobConfig,
    cookie_file: Option<&Path>,
) -> Option<StreamlinkMetadata> {
    let args = build_metadata_inspect_args(url, cfg, cookie_file).ok()?;
    let mut proc = spawn_managed_command(bin, &args, None, &[], false).ok()?;
    let stdout = proc.stdout.take();
    let out_task = tokio::spawn(async move {
        match stdout {
            Some(s) => read_lossy_to_string(s).await,
            None => String::new(),
        }
    });
    match tokio::time::timeout(Duration::from_secs(10), proc.child.wait()).await {
        Ok(Ok(_)) => {
            let out = out_task.await.unwrap_or_default();
            parse_streamlink_metadata(&out).ok()
        }
        _ => {
            proc.controller.force_kill();
            None
        }
    }
}

#[async_trait]
impl EngineRunner for StreamlinkRunner {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::Streamlink
    }

    async fn inspect(&self, ctx: &InspectContext) -> CoreResult<InspectMetadata> {
        let bin = ensure_streamlink_configured(&ctx.config)?;
        let args = build_inspect_args(&ctx.url, &ctx.config, ctx.cookie_file.as_deref())?;
        let mut proc = spawn_managed_command(&bin, &args, None, &[], false)?;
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

        let status = match tokio::time::timeout(Duration::from_secs(20), proc.child.wait()).await {
            Ok(Ok(s)) => s,
            Ok(Err(e)) => return Err(CoreError::Process(e.to_string())),
            Err(_) => {
                proc.controller.force_kill();
                return Err(CoreError::Process(
                    "streamlink --json timed out".to_string(),
                ));
            }
        };

        let out = out_task.await.unwrap_or_default();
        let err = err_task.await.unwrap_or_default();
        if !out.trim().is_empty() {
            if let Ok(parsed) = parse_inspect_json(&out) {
                return Ok(parsed);
            }
        }
        if !status.success() {
            let msg = err
                .lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .or_else(|| out.lines().rev().find(|l| !l.trim().is_empty()))
                .unwrap_or("streamlink inspect failed");
            return Err(CoreError::Process(msg.to_string()));
        }
        parse_inspect_json(&out)
    }

    async fn execute(&self, ctx: &RunnerContext) -> CoreResult<RunnerResult> {
        let bin = ensure_streamlink_configured(&ctx.config)?;

        // Fetch standardized Streamlink plugin metadata (`author`, `title`, `id`, `category`)
        // before creating the output path so `{uploader}` folders and card titles populate cleanly.
        let pre_meta = fetch_pre_record_metadata(
            &bin,
            &ctx.url,
            &ctx.config,
            ctx.cookie_file.as_deref(),
        )
        .await;

        let ts_path = build_ts_output_path_with_meta(&ctx.url, &ctx.config, pre_meta.as_ref());
        if let Some(parent) = ts_path.parent() {
            fs::create_dir_all(parent)?;
        }

        let live_title = format_live_card_title(&ctx.url, pre_meta.as_ref());
        ctx.emit_event(CoreEventPayload::Metadata {
            title: Some(live_title.clone()),
            thumbnail_url: None,
        });

        let args = build_streamlink_args(
            &ctx.url,
            &ctx.config,
            &ts_path,
            ctx.cookie_file.as_deref(),
        )?;
        let redacted_args = redact_streamlink_args(&args);
        let safe_cmd_line = format_command_line(&bin, &redacted_args);
        ctx.record_command(safe_cmd_line.clone());

        let mut proc = spawn_managed_command(&bin, &args, None, &[], false)?;
        let stdout = proc.stdout.take();
        let stderr = proc.stderr.take();
        let controller = proc.controller.clone();

        let emit_out = ctx.emit.clone();
        let out_task = tokio::spawn(async move {
            if let Some(s) = stdout {
                read_lossy_lines(s, |line| {
                    if !line.trim().is_empty() {
                        emit_out(CoreEventPayload::Log {
                            stream: "stdout".to_string(),
                            line,
                        });
                    }
                })
                .await;
            }
        });

        let emit_err = ctx.emit.clone();
        let err_task = tokio::spawn(async move {
            let mut last_err = String::new();
            if let Some(s) = stderr {
                read_lossy_lines(s, |line| {
                    if !line.trim().is_empty() {
                        last_err = line.clone();
                        emit_err(CoreEventPayload::Log {
                            stream: "stderr".to_string(),
                            line,
                        });
                    }
                })
                .await;
            }
            last_err
        });

        let mut control_rx = ctx.control_rx.clone();
        let started = Instant::now();
        let mut last_poll = Instant::now();
        let mut last_bytes: u64 = 0;
        let mut poll_ticker = tokio::time::interval(Duration::from_secs(1));
        poll_ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        let mut graceful_stop_requested = false;
        let mut force_kill_requested = false;

        let exit_status = loop {
            tokio::select! {
                res = proc.child.wait() => {
                    break res.map_err(|e| CoreError::Process(e.to_string()))?;
                }
                _ = poll_ticker.tick() => {
                    let curr_bytes = fs::metadata(&ts_path).map(|m| m.len()).unwrap_or(0);
                    let now = Instant::now();
                    let delta_secs = now.duration_since(last_poll).as_secs_f64();
                    let elapsed_sec = started.elapsed().as_secs();
                    let progress = compute_live_progress(last_bytes, curr_bytes, delta_secs, elapsed_sec);
                    last_bytes = curr_bytes;
                    last_poll = now;
                    ctx.emit_event(CoreEventPayload::Progress { progress });
                }
                changed = control_rx.changed() => {
                    if changed.is_err() {
                        continue;
                    }
                    let sig = *control_rx.borrow();
                    match sig {
                        ControlSignal::Run => {}
                        ControlSignal::GracefulStop => {
                            graceful_stop_requested = true;
                            ctx.emit_event(CoreEventPayload::Log {
                                stream: "system".to_string(),
                                line: "Graceful stop requested: finalizing live .ts stream...".to_string(),
                            });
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
                            force_kill_requested = true;
                            controller.force_kill();
                            break proc.child.wait().await.map_err(|e| CoreError::Process(e.to_string()))?;
                        }
                    }
                }
            }
        };

        let _ = out_task.await;
        let last_err = err_task.await.unwrap_or_default();

        let recorded_size = fs::metadata(&ts_path).map(|m| m.len()).unwrap_or(0);
        let ts_path_str = ts_path.to_string_lossy().to_string();

        // Final live progress snapshot
        if recorded_size > 0 {
            ctx.emit_event(CoreEventPayload::Progress {
                progress: ProgressPayload::Live {
                    elapsed_sec: started.elapsed().as_secs(),
                    recorded_bytes: recorded_size,
                    bitrate_bps: None,
                },
            });
        }

        if force_kill_requested {
            let saved = if recorded_size > 0 {
                vec![ts_path_str]
            } else {
                let _ = fs::remove_file(&ts_path);
                Vec::new()
            };
            return Ok(RunnerResult {
                saved_files: saved,
                skipped_count: 0,
                command_line: safe_cmd_line,
                title: Some(live_title),
                thumbnail_url: None,
                cancelled: true,
                graceful_cancel: false,
            });
        }

        if graceful_stop_requested {
            if recorded_size > 0 {
                // Graceful stop on a live stream with recorded data saves & finalizes cleanly.
                ctx.emit_event(CoreEventPayload::ItemSaved {
                    path: ts_path_str.clone(),
                    item_index: 1,
                    total_items: Some(1),
                    skipped: false,
                });
                return Ok(RunnerResult {
                    saved_files: vec![ts_path_str],
                    skipped_count: 0,
                    command_line: safe_cmd_line,
                    title: Some(live_title),
                    thumbnail_url: None,
                    cancelled: false,
                    graceful_cancel: true,
                });
            }
            let _ = fs::remove_file(&ts_path);
            return Ok(RunnerResult {
                saved_files: Vec::new(),
                skipped_count: 0,
                command_line: safe_cmd_line,
                title: Some(live_title),
                thumbnail_url: None,
                cancelled: true,
                graceful_cancel: true,
            });
        }

        if !exit_status.success() && recorded_size == 0 {
            let _ = fs::remove_file(&ts_path);
            return Err(CoreError::Process(format!(
                "streamlink exited with {:?}: {}",
                exit_status.code(),
                if last_err.is_empty() {
                    "live stream unavailable or failed".to_string()
                } else {
                    last_err
                }
            )));
        }

        let mut saved_files = Vec::new();
        if recorded_size > 0 {
            ctx.emit_event(CoreEventPayload::ItemSaved {
                path: ts_path_str.clone(),
                item_index: 1,
                total_items: Some(1),
                skipped: false,
            });
            saved_files.push(ts_path_str);
        }

        Ok(RunnerResult {
            saved_files,
            skipped_count: 0,
            command_line: safe_cmd_line,
            title: Some(live_title),
            thumbnail_url: None,
            cancelled: false,
            graceful_cancel: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::redact_streamlink_args;

    #[test]
    fn redacts_streamlink_cookies_passwords_and_api_headers() {
        let args: Vec<String> = vec![
            "--http-cookie",
            "NID_SES=super_secret_cookie",
            "--soop-username",
            "my_user",
            "--soop-password",
            "my_pw_1234",
            "--soop-stream-password=room_pw",
            "--soop-purge-credentials",
            "--twitch-api-header",
            "Authorization=OAuth super_secret_oauth",
            "--twitch-access-token-param=sig=secret_sig",
            "--twitch-low-latency",
            "https://www.twitch.tv/example",
            "best",
        ]
        .into_iter()
        .map(String::from)
        .collect();

        let safe = redact_streamlink_args(&args);
        let joined = safe.join(" ");
        assert!(!joined.contains("super_secret_cookie"));
        assert!(!joined.contains("my_pw_1234"));
        assert!(!joined.contains("room_pw"));
        assert!(!joined.contains("super_secret_oauth"));
        assert!(!joined.contains("secret_sig"));
        assert!(joined.contains("NID_SES=[REDACTED]"));
        assert!(joined.contains("--soop-username my_user"));
        assert!(joined.contains("--soop-password [REDACTED]"));
        assert!(joined.contains("--soop-stream-password=[REDACTED]"));
        assert!(joined.contains("--soop-purge-credentials"));
        assert!(joined.contains("Authorization=[REDACTED]"));
        assert!(joined.contains("--twitch-access-token-param=sig=[REDACTED]"));
        assert!(joined.contains("--twitch-low-latency"));
    }

    #[test]
    fn merge_config_appends_one_time_room_password_without_wiping_profile_login() {
        use crate::profile::{
            merge_config, GlobalDefaults, JobOverrides, SiteProfile, SiteRouting,
            StreamlinkOptions,
        };
        use crate::protocol::EngineKind;

        let mut profile = SiteProfile {
            schema_version: 1,
            id: "soop".to_string(),
            name: "SOOP".to_string(),
            description: None,
            description_i18n: Default::default(),
            enabled: true,
            match_patterns: vec![r"^https?://play\.sooplive\.co\.kr/.*".to_string()],
            routing: SiteRouting {
                default_engine: EngineKind::Streamlink,
                overrides: Vec::new(),
            },
            engine_options: Default::default(),
            network: Default::default(),
            output: Default::default(),
            post_process: Default::default(),
        };
        profile.engine_options.streamlink = StreamlinkOptions {
            extra_args: vec![
                "--soop-username".to_string(),
                "my_id".to_string(),
                "--soop-password".to_string(),
                "account_pw".to_string(),
            ],
        };
        let overrides = JobOverrides {
            extra_args: Some(vec![
                "--soop-stream-password".to_string(),
                "room_secret".to_string(),
            ]),
            ..JobOverrides::default()
        };
        let eff = merge_config(&GlobalDefaults::default(), Some(&profile), &overrides, false);
        assert!(eff.streamlink_extra_args.contains(&"--soop-username".to_string()));
        assert!(eff.streamlink_extra_args.contains(&"my_id".to_string()));
        assert!(eff.streamlink_extra_args.contains(&"--soop-password".to_string()));
        assert!(eff.streamlink_extra_args.contains(&"--soop-stream-password".to_string()));
        assert!(eff.streamlink_extra_args.contains(&"room_secret".to_string()));

        let safe = redact_streamlink_args(&eff.streamlink_extra_args).join(" ");
        assert!(!safe.contains("account_pw"));
        assert!(!safe.contains("room_secret"));
    }

    #[test]
    fn auto_loads_soop_grid_plugin_and_maps_soop_flags() {
        use super::{build_streamlink_args, redact_streamlink_args};
        use crate::profile::{merge_config, GlobalDefaults, JobOverrides};
        use std::fs;
        use std::path::Path;

        let tmp = tempfile::tempdir().unwrap();
        let pdir = tmp.path().join("plugins");
        fs::create_dir_all(&pdir).unwrap();
        fs::write(pdir.join("soop_grid.py"), "# dummy").unwrap();

        let overrides = JobOverrides {
            extra_args: Some(vec![
                "--soop-username".to_string(),
                "my_id".to_string(),
                "--soop-password".to_string(),
                "secret_pw".to_string(),
            ]),
            ..JobOverrides::default()
        };
        let mut cfg = merge_config(&GlobalDefaults::default(), None, &overrides, false);
        cfg.streamlink_plugins_dir = Some(pdir.clone());

        let args = build_streamlink_args(
            "https://play.sooplive.com/example/12345",
            &cfg,
            Path::new("out.ts"),
            None,
        )
        .unwrap();
        assert!(args.contains(&"--plugin-dir".to_string()));
        assert!(args.contains(&"--soop-grid-username".to_string()));
        assert!(args.contains(&"--soop-grid-password".to_string()));
        assert!(!args.contains(&"--soop-username".to_string()));
        assert!(!args.contains(&"--soop-password".to_string()));
        let safe = redact_streamlink_args(&args).join(" ");
        assert!(!safe.contains("secret_pw"));
        assert!(safe.contains("--soop-grid-password [REDACTED]"));

        // Password-only room without account login delegates to built-in HLS transport
        let pw_only = JobOverrides {
            extra_args: Some(vec![
                "--soop-stream-password".to_string(),
                "room_only_pw".to_string(),
            ]),
            ..JobOverrides::default()
        };
        let mut pw_cfg = merge_config(&GlobalDefaults::default(), None, &pw_only, false);
        pw_cfg.streamlink_plugins_dir = Some(pdir.clone());
        let pw_args = build_streamlink_args(
            "https://play.sooplive.co.kr/example/12345",
            &pw_cfg,
            Path::new("out.ts"),
            None,
        )
        .unwrap();
        assert!(pw_args.contains(&"--soop-grid-stream-password".to_string()));
        assert!(pw_args.contains(&"--soop-grid-transport".to_string()));
        assert!(pw_args.contains(&"hls".to_string()));
        assert!(!redact_streamlink_args(&pw_args).join(" ").contains("room_only_pw"));

        // Non-SOOP URLs never receive soop_grid --plugin-dir
        let twitch_args = build_streamlink_args(
            "https://www.twitch.tv/example",
            &cfg,
            Path::new("out.ts"),
            None,
        )
        .unwrap();
        assert!(!twitch_args.contains(&"--plugin-dir".to_string()));
    }

    #[test]
    fn metadata_inspect_uses_builtin_soop_plugin_for_tags_when_soop_grid_is_active() {
        use super::build_metadata_inspect_args;
        use crate::profile::{merge_config, GlobalDefaults, JobOverrides};
        use std::fs;

        let tmp = tempfile::tempdir().unwrap();
        let pdir = tmp.path().join("plugins");
        fs::create_dir_all(&pdir).unwrap();
        fs::write(pdir.join("soop_grid.py"), "# dummy").unwrap();

        let overrides = JobOverrides {
            extra_args: Some(vec![
                "--soop-grid-username".to_string(),
                "my_id".to_string(),
                "--soop-grid-password".to_string(),
                "secret_pw".to_string(),
                "--soop-grid-transport".to_string(),
                "grid".to_string(),
                "--soop-grid-require-adult".to_string(),
                "--soop-grid-stream-password=room_pw".to_string(),
            ]),
            ..JobOverrides::default()
        };
        let mut cfg = merge_config(&GlobalDefaults::default(), None, &overrides, false);
        cfg.streamlink_plugins_dir = Some(pdir);

        let args =
            build_metadata_inspect_args("https://play.sooplive.com/example/12345", &cfg, None)
                .unwrap();
        assert_eq!(args.first().map(String::as_str), Some("--json"));
        assert!(!args.contains(&"--plugin-dir".to_string()));
        assert!(args.contains(&"--soop-username".to_string()));
        assert!(args.contains(&"--soop-password".to_string()));
        assert!(args.contains(&"--soop-stream-password=room_pw".to_string()));
        assert!(!args.contains(&"--soop-grid-transport".to_string()));
        assert!(!args.contains(&"grid".to_string()));
        assert!(!args.contains(&"--soop-grid-require-adult".to_string()));
    }
}
