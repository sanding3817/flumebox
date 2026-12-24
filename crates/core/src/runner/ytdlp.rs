use async_trait::async_trait;
use std::fs;
use std::path::Path;
use std::time::Duration;

use crate::error::{CoreError, CoreResult};
use crate::filename;
use crate::process::{
    format_command_line, read_lossy_lines, read_lossy_to_string, spawn_managed_command,
    GracefulStopKind,
};
use crate::profile::{detect_deno_binary, EffectiveJobConfig};
use crate::protocol::{
    AudioFormat, ConflictPolicy, CoreEventPayload, EngineKind, FfmpegPreset, MediaFormatInfo,
    PreferredCodec, ProgressPayload, QualityPreset,
};
use crate::runner::{ControlSignal, EngineRunner, InspectContext, InspectMetadata, RunnerContext, RunnerResult};

pub const PROGRESS_PREFIX: &str = "CDPROG|";
pub const SAVED_PREFIX: &str = "CDSAVED|";
pub const META_PREFIX: &str = "CDMETA|";

pub const YTDLP_PROGRESS_TEMPLATE: &str =
    "download:CDPROG|%(progress._percent_str)s|%(progress.speed)s|%(progress.eta)s|%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s|%(info.playlist_index)s|%(info.n_entries)s|%(info.filename)s";

pub fn build_format_args(config: &EffectiveJobConfig) -> Vec<String> {
    let mut args = Vec::new();
    match config.quality_preset {
        QualityPreset::AudioOnly => {
            args.push("-f".to_string());
            args.push("ba/b".to_string());
            if let Some(aq_sort) = config.audio_quality.sort_expr() {
                args.push("-S".to_string());
                args.push(aq_sort.to_string());
            }
            if config.audio_format != AudioFormat::Best {
                args.push("-x".to_string());
                args.push("--audio-format".to_string());
                args.push(config.audio_format.as_str().to_string());
            }
        }
        QualityPreset::Custom => {
            let expr = config
                .custom_format_expr
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    let f = config.yt_dlp_format.trim();
                    if f.is_empty() { None } else { Some(f) }
                })
                .unwrap_or("bv*+ba/b");
            args.push("-f".to_string());
            args.push(expr.to_string());
        }
        preset => {
            // Explicit profile `format` is only used as a fallback/override when the user
            // has left preset=Best, codec=Auto, and audio_quality=Best. Otherwise -S sorting takes priority.
            let profile_fmt = config.yt_dlp_format.trim();
            if preset == QualityPreset::Best
                && config.preferred_codec == PreferredCodec::Auto
                && config.audio_quality.sort_expr().is_none()
                && !profile_fmt.is_empty()
                && profile_fmt != "bv*+ba/b"
            {
                args.push("-f".to_string());
                args.push(profile_fmt.to_string());
            } else {
                args.push("-f".to_string());
                args.push("bv*+ba/b".to_string());

                let mut sort_parts: Vec<String> = Vec::new();
                if let Some(h) = preset.resolution_limit() {
                    sort_parts.push(format!("res:{h}"));
                }
                if let Some(codec_sort) = config.preferred_codec.sort_expr() {
                    sort_parts.push(codec_sort.to_string());
                }
                if let Some(aq_sort) = config.audio_quality.sort_expr() {
                    sort_parts.push(aq_sort.to_string());
                }
                if !sort_parts.is_empty() {
                    args.push("-S".to_string());
                    args.push(sort_parts.join(","));
                }
            }
        }
    }
    args
}

pub struct YtDlpRunner;

pub fn build_output_template(template: &str, suffix: &str) -> String {
    let mut policy = crate::protocol::FilenamePolicy::default();
    policy.filename_template = template.to_string();
    policy.filename_suffix = suffix.to_string();
    policy.folder_template = String::new();
    filename::render_ytdlp_output_template(&policy, "Media")
}

fn runtime_env_extra(config: &EffectiveJobConfig) -> Vec<(String, String)> {
    let mut dirs = Vec::new();
    if let Some(deno) = detect_deno_binary(&config.binaries.yt_dlp) {
        if let Some(p) = Path::new(&deno).parent() {
            if p.is_dir() {
                dirs.push(p.to_string_lossy().to_string());
            }
        }
    }
    if let Some(p) = Path::new(&config.binaries.ffmpeg).parent() {
        if p.is_dir() {
            let s = p.to_string_lossy().to_string();
            if !dirs.contains(&s) {
                dirs.push(s);
            }
        }
    }
    if dirs.is_empty() {
        return Vec::new();
    }
    let sep = if cfg!(windows) { ";" } else { ":" };
    let current = std::env::var("PATH").unwrap_or_default();
    vec![("PATH".to_string(), format!("{}{sep}{current}", dirs.join(sep)))]
}

pub fn merge_extractor_args(base: &str, extras: &[&str]) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    let mut push_raw = |raw: &str| {
        for seg in raw.split(';') {
            let trimmed = seg.trim();
            if trimmed.is_empty() {
                continue;
            }
            if !parts.iter().any(|p| p.eq_ignore_ascii_case(trimmed)) {
                parts.push(trimmed.to_string());
            }
        }
    };
    push_raw(base);
    for ex in extras {
        push_raw(ex);
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(";"))
    }
}

fn has_cli_flag(extra_args: &[String], flag: &str) -> bool {
    let prefix = format!("{flag}=");
    extra_args
        .iter()
        .any(|a| a == flag || a.starts_with(&prefix))
}

fn resolve_effective_impersonate(config: &EffectiveJobConfig) -> Option<&str> {
    if let Some(imp) = config
        .yt_dlp_impersonate
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Some(imp);
    }
    if config.yt_dlp_unsupported_site_mode {
        return Some("chrome");
    }
    None
}

fn build_effective_extractor_args(config: &EffectiveJobConfig) -> Option<String> {
    let mut extras: Vec<&str> = Vec::new();
    if let Some(pot) = config
        .yt_dlp_pot_provider_args
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        extras.push(pot);
    }
    if config.yt_dlp_unsupported_site_mode {
        extras.push("generic:impersonate");
    }
    merge_extractor_args(&config.yt_dlp_extractor_args, &extras)
}

pub fn detect_outdated_flag_hint(stderr_text: &str, args: &[String]) -> Option<String> {
    let lower = stderr_text.to_ascii_lowercase();
    let impersonate_issue = lower.contains("no such option: --impersonate")
        || lower.contains("unrecognized arguments: --impersonate")
        || (lower.contains("impersonate")
            && (lower.contains("not available")
                || lower.contains("missing")
                || lower.contains("unsupported")
                || lower.contains("curl_cffi")
                || lower.contains("dependency")));
    let flag_issue = lower.contains("no such option: --live-from-start")
        || lower.contains("no such option: --force-generic-extractor")
        || (lower.contains("no such option:")
            && args.iter().any(|a| {
                a == "--impersonate"
                    || a == "--live-from-start"
                    || a == "--force-generic-extractor"
            }));

    if impersonate_issue || flag_issue {
        Some("안내: 현재 yt-dlp 바이너리가 --impersonate 등 최신 옵션을 지원하지 않거나 구버전일 수 있습니다. 설정 > Tools에서 yt-dlp를 Nightly 채널로 업데이트를 권장합니다.".to_string())
    } else {
        None
    }
}

pub fn build_inspect_args(
    url: &str,
    config: &EffectiveJobConfig,
    cookie_file: Option<&Path>,
) -> Vec<String> {
    let mut args = vec![
        "-J".to_string(),
        "--encoding".to_string(),
        "utf-8".to_string(),
        "--no-warnings".to_string(),
        "--flat-playlist".to_string(),
        "--skip-download".to_string(),
    ];

    if let Some(deno) = detect_deno_binary(&config.binaries.yt_dlp) {
        args.push("--js-runtimes".to_string());
        args.push(format!("deno:{deno}"));
    }

    if !config.binaries.ffmpeg.trim().is_empty() {
        args.push("--ffmpeg-location".to_string());
        args.push(config.binaries.ffmpeg.clone());
    }
    if config.yt_dlp_force_generic || config.yt_dlp_unsupported_site_mode {
        args.push("--force-generic-extractor".to_string());
    }
    if let Some(merged) = build_effective_extractor_args(config) {
        args.push("--extractor-args".to_string());
        args.push(merged);
    }
    if let Some(imp) = resolve_effective_impersonate(config) {
        args.push("--impersonate".to_string());
        args.push(imp.to_string());
    }
    if let Some(ref_url) = config
        .yt_dlp_custom_referer
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        args.push("--referer".to_string());
        args.push(ref_url.to_string());
    }
    if let Some(cf) = cookie_file {
        args.push("--cookies".to_string());
        args.push(cf.to_string_lossy().to_string());
    } else if config.firefox_cookie_fallback {
        args.push("--cookies-from-browser".to_string());
        args.push("firefox".to_string());
    }
    if let Some(proxy) = &config.proxy {
        if !proxy.trim().is_empty() {
            args.push("--proxy".to_string());
            args.push(proxy.trim().to_string());
        }
    }
    if let Some(ua) = config.user_agent.as_deref() {
        if !ua.trim().is_empty() {
            args.push("--user-agent".to_string());
            args.push(ua.trim().to_string());
        }
    }
    args.push("--".to_string());
    args.push(url.to_string());
    args
}

pub fn build_download_args(
    url: &str,
    config: &EffectiveJobConfig,
    cookie_file: Option<&Path>,
    archive_file: Option<&Path>,
) -> Vec<String> {
    let mut args = vec![
        "--newline".to_string(),
        "--progress".to_string(),
        "--no-color".to_string(),
        "--encoding".to_string(),
        "utf-8".to_string(),
        "--windows-filenames".to_string(),
        "--no-simulate".to_string(),
        "--progress-template".to_string(),
        YTDLP_PROGRESS_TEMPLATE.to_string(),
        "--print".to_string(),
        format!("before_dl:{META_PREFIX}%(title)s|%(thumbnail)s"),
        "--print".to_string(),
        format!("after_move:{SAVED_PREFIX}%(filepath)s"),
    ];

    match config.filename_policy.conflict_policy {
        ConflictPolicy::Skip => args.push("--no-overwrites".to_string()),
        ConflictPolicy::Overwrite => args.push("--force-overwrites".to_string()),
        ConflictPolicy::AutoRename => {}
    }

    if let Some(deno) = detect_deno_binary(&config.binaries.yt_dlp) {
        args.push("--js-runtimes".to_string());
        args.push(format!("deno:{deno}"));
    }

    if !config.binaries.ffmpeg.trim().is_empty() {
        args.push("--ffmpeg-location".to_string());
        args.push(config.binaries.ffmpeg.clone());
    }

    args.extend(build_format_args(config));

    // IMPORTANT: `-P` does NOT expand yt-dlp template variables; pass only the static
    // download root to `-P` and combine dynamic folder tokens into `-o`.
    args.push("-P".to_string());
    args.push(config.download_root.to_string_lossy().to_string());

    args.push("-o".to_string());
    args.push(filename::render_ytdlp_output_template_for(
        &config.filename_policy,
        &config.site_display_name,
        config.quality_preset == QualityPreset::AudioOnly,
    ));

    if config.yt_dlp_force_generic || config.yt_dlp_unsupported_site_mode {
        args.push("--force-generic-extractor".to_string());
    }

    if let Some(merged) = build_effective_extractor_args(config) {
        args.push("--extractor-args".to_string());
        args.push(merged);
    }

    if !has_cli_flag(&config.yt_dlp_extra_args, "--impersonate") {
        if let Some(imp) = resolve_effective_impersonate(config) {
            args.push("--impersonate".to_string());
            args.push(imp.to_string());
        }
    }

    if !has_cli_flag(&config.yt_dlp_extra_args, "--referer") {
        if let Some(ref_url) = config
            .yt_dlp_custom_referer
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            args.push("--referer".to_string());
            args.push(ref_url.to_string());
        }
    }

    if config.yt_dlp_live_from_start && !has_cli_flag(&config.yt_dlp_extra_args, "--live-from-start")
    {
        args.push("--live-from-start".to_string());
    }

    if config.yt_dlp_embed_metadata && !has_cli_flag(&config.yt_dlp_extra_args, "--embed-metadata")
    {
        args.push("--embed-metadata".to_string());
    }

    if config.yt_dlp_embed_thumbnail
        && !has_cli_flag(&config.yt_dlp_extra_args, "--embed-thumbnail")
    {
        args.push("--embed-thumbnail".to_string());
        if !has_cli_flag(&config.yt_dlp_extra_args, "--convert-thumbnails") {
            args.push("--convert-thumbnails".to_string());
            args.push("jpg".to_string());
        }
        // Safety guard: embedding thumbnails directly into .webm often fails post-processing.
        // Force MKV merge container when no explicit container override is already active.
        if config.quality_preset != QualityPreset::AudioOnly
            && matches!(
                config.ffmpeg_preset,
                FfmpegPreset::None | FfmpegPreset::RemuxMkv
            )
            && !has_cli_flag(&config.yt_dlp_extra_args, "--merge-output-format")
            && !has_cli_flag(&config.yt_dlp_extra_args, "--remux-video")
        {
            args.push("--merge-output-format".to_string());
            args.push("mkv".to_string());
        }
    }

    if config.yt_dlp_embed_chapters && !has_cli_flag(&config.yt_dlp_extra_args, "--embed-chapters")
    {
        args.push("--embed-chapters".to_string());
    }

    if config.yt_dlp_embed_subs && !has_cli_flag(&config.yt_dlp_extra_args, "--embed-subs") {
        args.push("--embed-subs".to_string());
        if !has_cli_flag(&config.yt_dlp_extra_args, "--sub-langs") {
            let langs = if config.yt_dlp_sub_langs.trim().is_empty() {
                "ko.*,ja.*,en.*"
            } else {
                config.yt_dlp_sub_langs.trim()
            };
            args.push("--sub-langs".to_string());
            args.push(langs.to_string());
        }
    }

    if config.yt_dlp_write_info_json && !has_cli_flag(&config.yt_dlp_extra_args, "--write-info-json")
    {
        args.push("--write-info-json".to_string());
    }

    if config.use_archive {
        if let Some(af) = archive_file {
            args.push("--download-archive".to_string());
            args.push(af.to_string_lossy().to_string());
        }
        if config.archive_abort_after.filter(|&n| n > 0).is_some() {
            args.push("--break-on-existing".to_string());
        }
    }

    if let Some(max_n) = config.max_items.filter(|&n| n > 0) {
        if !has_cli_flag(&config.yt_dlp_extra_args, "--playlist-end") {
            args.push("--playlist-end".to_string());
            args.push(max_n.to_string());
        }
        args.push("--max-downloads".to_string());
        args.push(max_n.to_string());
    }

    if let Some(da) = config.date_after.as_deref() {
        if let Some((_, compact)) = crate::profile::normalize_date_after(da) {
            args.push("--dateafter".to_string());
            args.push(compact);
        }
    }

    if let Some([min_req, max_req]) = config.sleep_request_sec {
        let avg = ((min_req + max_req) / 2.0).max(0.0);
        if avg > 0.0 {
            let formatted = if (avg - avg.round()).abs() < 1e-6 {
                format!("{}", avg.round() as u64)
            } else {
                format!("{avg:.1}")
            };
            args.push("--sleep-requests".to_string());
            args.push(formatted);
        }
    }

    if let Some(ua) = config.user_agent.as_deref() {
        if !ua.trim().is_empty() {
            args.push("--user-agent".to_string());
            args.push(ua.trim().to_string());
        }
    }

    if let Some(cf) = cookie_file {
        args.push("--cookies".to_string());
        args.push(cf.to_string_lossy().to_string());
    } else if config.firefox_cookie_fallback {
        args.push("--cookies-from-browser".to_string());
        args.push("firefox".to_string());
    }

    if let Some(proxy) = &config.proxy {
        if !proxy.trim().is_empty() {
            args.push("--proxy".to_string());
            args.push(proxy.trim().to_string());
        }
    }

    for extra in &config.yt_dlp_extra_args {
        if !extra.trim().is_empty() {
            args.push(extra.clone());
        }
    }

    args.push("--".to_string());
    args.push(url.to_string());
    args
}

pub fn parse_progress_line(line: &str) -> Option<ProgressPayload> {
    let rest = line.trim().strip_prefix(PROGRESS_PREFIX)?;
    let parts: Vec<&str> = rest.split('|').collect();
    if parts.len() < 6 {
        return None;
    }

    let percent = parse_percent(parts[0]);
    let speed_bps = parse_opt_f64(parts[1]);
    let eta_sec = parse_opt_f64(parts[2]).map(|v| v.max(0.0) as u64);
    let downloaded_bytes = parse_opt_f64(parts[3]).map(|v| v.max(0.0) as u64);
    let total_bytes = parse_opt_f64(parts[4])
        .or_else(|| parse_opt_f64(parts[5]))
        .map(|v| v.max(0.0) as u64);
    let current_item = parts.get(6).and_then(|s| parse_opt_u64(s));
    let total_items = parts.get(7).and_then(|s| parse_opt_u64(s));
    let current_filename = parts
        .get(8)
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && *s != "NA" && *s != "None")
        .map(|s| {
            Path::new(s)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(s)
                .to_string()
        });

    Some(ProgressPayload::Determinate {
        percent,
        speed_bps,
        eta_sec,
        downloaded_bytes,
        total_bytes,
        current_item,
        total_items,
        current_filename,
        indeterminate: false,
        total_items_is_max: false,
        status_text: None,
    })
}

pub fn parse_saved_line(line: &str) -> Option<String> {
    let rest = line.trim().strip_prefix(SAVED_PREFIX)?;
    let p = rest.trim();
    if p.is_empty() || p == "NA" {
        None
    } else {
        Some(p.to_string())
    }
}

pub fn parse_meta_line(line: &str) -> Option<(Option<String>, Option<String>)> {
    let rest = line.trim().strip_prefix(META_PREFIX)?;
    let (raw_title, raw_thumb) = rest.split_once('|').unwrap_or((rest, ""));
    let clean = |s: &str| {
        let t = s.trim();
        if t.is_empty() || t == "NA" || t == "None" {
            None
        } else {
            Some(t.to_string())
        }
    };
    let title = clean(raw_title);
    let thumb = clean(raw_thumb);
    if title.is_none() && thumb.is_none() {
        None
    } else {
        Some((title, thumb))
    }
}

fn parse_percent(raw: &str) -> Option<f64> {
    let cleaned = raw
        .trim()
        .trim_start_matches('~')
        .trim_end_matches('%')
        .trim();
    if cleaned.is_empty()
        || cleaned.eq_ignore_ascii_case("na")
        || cleaned.eq_ignore_ascii_case("none")
        || cleaned.eq_ignore_ascii_case("unknown")
    {
        return None;
    }
    cleaned.parse::<f64>().ok().map(|v| v.clamp(0.0, 100.0))
}

fn parse_opt_f64(raw: &str) -> Option<f64> {
    let cleaned = raw.trim();
    if cleaned.is_empty()
        || cleaned.eq_ignore_ascii_case("na")
        || cleaned.eq_ignore_ascii_case("none")
        || cleaned.eq_ignore_ascii_case("unknown")
    {
        return None;
    }
    cleaned.parse::<f64>().ok().filter(|v| v.is_finite())
}

fn parse_opt_u64(raw: &str) -> Option<u64> {
    let cleaned = raw.trim();
    if cleaned.is_empty()
        || cleaned.eq_ignore_ascii_case("na")
        || cleaned.eq_ignore_ascii_case("none")
        || cleaned.eq_ignore_ascii_case("unknown")
    {
        return None;
    }
    cleaned.parse::<u64>().ok()
}

/// Processes a single line from either `stdout` or `stderr`.
/// Returns `Some(line)` only when the line is an unstructured stderr message.
pub fn dispatch_stream_line(
    stream: &str,
    line: String,
    saved_files: &std::sync::Mutex<Vec<String>>,
    captured_meta: &std::sync::Mutex<(Option<String>, Option<String>)>,
    item_idx: &std::sync::atomic::AtomicU64,
    emit: &(dyn Fn(CoreEventPayload) + Send + Sync),
) -> Option<String> {
    if let Some(progress) = parse_progress_line(&line) {
        emit(CoreEventPayload::Progress { progress });
        return None;
    }
    if let Some((title, thumb)) = parse_meta_line(&line) {
        {
            let mut guard = captured_meta.lock().expect("meta lock");
            if title.is_some() {
                guard.0 = title.clone();
            }
            if thumb.is_some() {
                guard.1 = thumb.clone();
            }
        }
        emit(CoreEventPayload::Metadata {
            title,
            thumbnail_url: thumb,
        });
        return None;
    }
    if let Some(path) = parse_saved_line(&line) {
        let idx = item_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        saved_files.lock().expect("saved lock").push(path.clone());
        emit(CoreEventPayload::ItemSaved {
            path,
            item_index: idx,
            total_items: None,
            skipped: false,
        });
        return None;
    }
    if !line.trim().is_empty() {
        let lower = line.to_ascii_lowercase();
        if lower.contains("has already been recorded in the archive") {
            let idx = item_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            emit(CoreEventPayload::ItemSaved {
                path: line.clone(),
                item_index: idx,
                total_items: None,
                skipped: true,
            });
            return None;
        }
        let ret = if stream == "stderr" {
            Some(line.clone())
        } else {
            None
        };
        emit(CoreEventPayload::Log {
            stream: stream.to_string(),
            line,
        });
        return ret;
    }
    None
}

pub fn parse_inspect_json(json_str: &str) -> CoreResult<InspectMetadata> {
    let val: serde_json::Value = serde_json::from_str(json_str)
        .map_err(|e| CoreError::Process(format!("failed to parse yt-dlp -J output: {e}")))?;

    let title = val
        .get("title")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let uploader = val
        .get("uploader")
        .or_else(|| val.get("channel"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let thumbnail_url = val
        .get("thumbnail")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
        .or_else(|| {
            val.get("thumbnails")
                .and_then(|v| v.as_array())
                .and_then(|arr| arr.last())
                .and_then(|t| t.get("url"))
                .and_then(|v| v.as_str())
                .map(str::to_string)
        });
    let duration_sec = val
        .get("duration")
        .and_then(|v| v.as_f64())
        .filter(|v| v.is_finite() && *v > 0.0);
    let item_count = val
        .get("entries")
        .and_then(|v| v.as_array())
        .map(|arr| arr.len() as u64)
        .or_else(|| val.get("playlist_count").and_then(|v| v.as_u64()))
        .or(Some(1));

    let mut video_formats: Vec<(u64, f64, MediaFormatInfo)> = Vec::new();
    let mut audio_formats: Vec<(f64, MediaFormatInfo)> = Vec::new();
    if let Some(arr) = val.get("formats").and_then(|v| v.as_array()) {
        for f in arr {
            let format_id = match f.get("format_id").and_then(|v| v.as_str()) {
                Some(s) => s.to_string(),
                None => continue,
            };
            let ext = f.get("ext").and_then(|v| v.as_str()).map(str::to_string);
            if ext.as_deref() == Some("mhtml") {
                continue;
            }
            let vcodec = f
                .get("vcodec")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let acodec = f
                .get("acodec")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let has_video = vcodec
                .as_deref()
                .map(|v| !v.is_empty() && v != "none")
                .unwrap_or(false);
            let has_audio = acodec
                .as_deref()
                .map(|v| !v.is_empty() && v != "none")
                .unwrap_or(false);
            if !has_video && !has_audio {
                continue;
            }

            let height = f.get("height").and_then(|v| v.as_u64()).unwrap_or(0);
            let fps = f.get("fps").and_then(|v| v.as_f64()).filter(|v| v.is_finite());
            let tbr = f
                .get("tbr")
                .or_else(|| f.get("abr"))
                .and_then(|v| v.as_f64())
                .filter(|v| v.is_finite());
            let filesize = f.get("filesize").and_then(|v| v.as_u64());
            let filesize_approx = f.get("filesize_approx").and_then(|v| v.as_u64()).or(filesize);
            let resolution = f
                .get("resolution")
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .or_else(|| {
                    if height > 0 {
                        Some(format!("{height}p"))
                    } else if has_audio && !has_video {
                        Some("audio only".to_string())
                    } else {
                        None
                    }
                });

            let info = MediaFormatInfo {
                format_id,
                ext,
                resolution,
                fps,
                vcodec,
                acodec,
                filesize,
                filesize_approx,
                tbr,
                has_video,
                has_audio,
                note: f
                    .get("format_note")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
            };
            if has_video {
                video_formats.push((height, tbr.unwrap_or(0.0), info));
            } else {
                audio_formats.push((tbr.unwrap_or(0.0), info));
            }
        }
    }

    video_formats.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal))
    });
    audio_formats.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

    let mut formats: Vec<MediaFormatInfo> = video_formats
        .into_iter()
        .take(22)
        .map(|(_, _, info)| info)
        .collect();
    formats.extend(audio_formats.into_iter().take(8).map(|(_, info)| info));

    Ok(InspectMetadata {
        title,
        uploader,
        thumbnail_url,
        duration_sec,
        item_count,
        formats,
        warnings: Vec::new(),
    })
}

#[async_trait]
impl EngineRunner for YtDlpRunner {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::YtDlp
    }

    async fn inspect(&self, ctx: &InspectContext) -> CoreResult<InspectMetadata> {
        let program = &ctx.config.binaries.yt_dlp;
        let args = build_inspect_args(&ctx.url, &ctx.config, ctx.cookie_file.as_deref());
        let env_extra = runtime_env_extra(&ctx.config);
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
                return Err(CoreError::Process("yt-dlp inspect timed out".to_string()));
            }
        };

        let out = out_task.await.unwrap_or_default();
        let err = err_task.await.unwrap_or_default();

        if !status.success() {
            let last_line = err.lines().last().unwrap_or("unknown error");
            let mut msg = format!(
                "yt-dlp inspect failed (exit {:?}): {last_line}",
                status.code()
            );
            if let Some(hint) = detect_outdated_flag_hint(&err, &args) {
                msg.push_str(&format!("\n{hint}"));
            }
            return Err(CoreError::Process(msg));
        }

        parse_inspect_json(&out)
    }

    async fn execute(&self, ctx: &RunnerContext) -> CoreResult<RunnerResult> {
        fs::create_dir_all(&ctx.config.download_root)?;

        let program = &ctx.config.binaries.yt_dlp;
        let args = build_download_args(
            &ctx.url,
            &ctx.config,
            ctx.cookie_file.as_deref(),
            ctx.archive_file.as_deref(),
        );
        let cmd_line = format_command_line(program, &args);
        ctx.record_command(cmd_line.clone());

        let env_extra = runtime_env_extra(&ctx.config);
        let mut proc = spawn_managed_command(program, &args, None, &env_extra, false)?;
        let stdout = proc.stdout.take();
        let stderr = proc.stderr.take();
        let controller = proc.controller.clone();

        let saved_files = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let captured_meta =
            std::sync::Arc::new(std::sync::Mutex::new((None::<String>, None::<String>)));
        let item_idx = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));

        let saved_for_out = saved_files.clone();
        let meta_for_out = captured_meta.clone();
        let idx_for_out = item_idx.clone();
        let emit_out = ctx.emit.clone();

        let out_task = tokio::spawn(async move {
            if let Some(s) = stdout {
                read_lossy_lines(s, |line| {
                    let _ = dispatch_stream_line(
                        "stdout",
                        line,
                        &saved_for_out,
                        &meta_for_out,
                        &idx_for_out,
                        emit_out.as_ref(),
                    );
                })
                .await;
            }
        });

        let saved_for_err = saved_files.clone();
        let meta_for_err = captured_meta.clone();
        let idx_for_err = item_idx.clone();
        let emit_err = ctx.emit.clone();
        let err_task = tokio::spawn(async move {
            let mut recent_errs: Vec<String> = Vec::new();
            if let Some(s) = stderr {
                read_lossy_lines(s, |line| {
                    if let Some(err_line) = dispatch_stream_line(
                        "stderr",
                        line,
                        &saved_for_err,
                        &meta_for_err,
                        &idx_for_err,
                        emit_err.as_ref(),
                    ) {
                        if recent_errs.len() >= 40 {
                            recent_errs.remove(0);
                        }
                        recent_errs.push(err_line);
                    }
                })
                .await;
            }
            recent_errs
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
        let recent_errs = err_task.await.unwrap_or_default();
        let last_err = recent_errs.last().cloned().unwrap_or_default();
        let all_err = recent_errs.join("\n");
        let files = saved_files.lock().expect("saved lock").clone();
        let total_seen = item_idx.load(std::sync::atomic::Ordering::Relaxed);
        let skipped_count = total_seen.saturating_sub(files.len() as u64);
        let (title, thumbnail_url) = captured_meta.lock().expect("meta lock").clone();

        if cancelled {
            return Ok(RunnerResult {
                saved_files: files,
                skipped_count,
                command_line: cmd_line,
                title,
                thumbnail_url,
                cancelled: true,
                graceful_cancel,
            });
        }

        if !exit_status.success() {
            let mut msg = format!(
                "yt-dlp exited with {:?}: {}",
                exit_status.code(),
                if last_err.is_empty() {
                    "download failed".to_string()
                } else {
                    last_err
                }
            );
            if let Some(hint) = detect_outdated_flag_hint(&all_err, &args) {
                (ctx.emit)(CoreEventPayload::Log {
                    stream: "system".to_string(),
                    line: hint.clone(),
                });
                msg.push_str(&format!("\n{hint}"));
            }
            return Err(CoreError::Process(msg));
        }

        Ok(RunnerResult {
            saved_files: files,
            skipped_count,
            command_line: cmd_line,
            title,
            thumbnail_url,
            cancelled: false,
            graceful_cancel: false,
        })
    }
}
