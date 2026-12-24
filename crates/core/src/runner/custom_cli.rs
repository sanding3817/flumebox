use async_trait::async_trait;
use chrono::Local;
use futures_util::StreamExt;
use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;

use crate::auth::extract_streamlink_http_cookies;
use crate::error::{CoreError, CoreResult};
use crate::filename::{media_subfolder_for_path, sanitize_segment};
use crate::process::{format_command_line, read_lossy_to_string, spawn_managed_command};
use crate::protocol::{
    ConflictPolicy, CoreEventPayload, CustomCliInput, CustomCliItem, CustomCliOutput, EngineKind,
    FilenamePolicy, ProgressPayload, PROTOCOL_VERSION,
};
use crate::runner::{
    ControlSignal, EngineRunner, InspectContext, InspectMetadata, RunnerContext, RunnerResult,
};

/// External Python/CLI extractor adapter (`custom_cli`).
///
/// Protocol:
/// - stdin:  `CustomCliInput`  (`{ v: 1, url, cookie_file, options }`)
/// - stdout: `CustomCliOutput` (`{ v: 1, title, uploader, items: [...] }`)
///
/// After parsing `CustomCliOutput`, Rust `core` streams each item URL over HTTP
/// with per-item headers (`Referer`, `User-Agent`, etc.) and profile cookies,
/// honoring `FilenamePolicy`, `download-archive`, real-time `ProgressPayload::Determinate`,
/// and downstream `ffmpeg` post-processing.
pub struct CustomCliRunner;

impl CustomCliRunner {
    pub async fn run_extractor(
        command: &str,
        extra_args: &[String],
        input: &CustomCliInput,
    ) -> CoreResult<(CustomCliOutput, String)> {
        if command.trim().is_empty() {
            return Err(CoreError::UnsupportedEngine(
                "custom_cli command is not configured in site profile".to_string(),
            ));
        }
        let cmd_line = format_command_line(command, extra_args);
        let mut proc = spawn_managed_command(command, extra_args, None, &[], true)?;
        let payload =
            serde_json::to_vec(input).map_err(|e| CoreError::Internal(e.to_string()))?;

        if let Some(mut stdin) = proc.take_stdin().await {
            stdin.write_all(&payload).await?;
            stdin.write_all(b"\n").await?;
            stdin.flush().await?;
            drop(stdin);
        }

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

        let status = match tokio::time::timeout(Duration::from_secs(60), proc.child.wait()).await {
            Ok(Ok(s)) => s,
            Ok(Err(e)) => return Err(CoreError::Process(e.to_string())),
            Err(_) => {
                proc.controller.force_kill();
                return Err(CoreError::Process(
                    "custom_cli extractor timed out".to_string(),
                ));
            }
        };

        let out = out_task.await.unwrap_or_default();
        let err = err_task.await.unwrap_or_default();

        if !status.success() {
            return Err(CoreError::Process(format!(
                "custom_cli failed (exit {:?}): {}",
                status.code(),
                err.lines()
                    .rev()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or("unknown error")
            )));
        }

        let trimmed = out.trim().strip_prefix('\u{feff}').unwrap_or(out.trim());
        let parsed: CustomCliOutput = serde_json::from_str(trimmed).map_err(|e| {
            CoreError::Process(format!("invalid custom_cli JSON output: {e}"))
        })?;
        Ok((parsed, cmd_line))
    }
}

fn load_archive_set(archive_file: Option<&Path>) -> HashSet<String> {
    let mut set = HashSet::new();
    let Some(path) = archive_file else {
        return set;
    };
    if let Ok(content) = fs::read_to_string(path) {
        for line in content.lines() {
            let trimmed = line.trim();
            if !trimmed.is_empty() {
                set.insert(trimmed.to_string());
            }
        }
    }
    set
}

fn append_archive_entry(archive_file: Option<&Path>, key: &str) -> CoreResult<()> {
    let Some(path) = archive_file else {
        return Ok(());
    };
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut f = OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(f, "{key}")?;
    Ok(())
}

pub fn archive_key_for_item(item: &CustomCliItem) -> String {
    let clean = item.url.trim();
    format!("custom_cli {clean}")
}

fn infer_extension(item: &CustomCliItem, content_type: Option<&str>) -> String {
    if let Some(fname) = item.filename.as_deref() {
        if let Some(ext) = Path::new(fname).extension().and_then(|e| e.to_str()) {
            let clean = ext.trim().trim_start_matches('.').to_ascii_lowercase();
            if !clean.is_empty() && clean.len() <= 8 {
                return clean;
            }
        }
    }
    if let Ok(parsed) = url::Url::parse(item.url.trim()) {
        if let Some(last) = parsed.path_segments().and_then(|mut s| s.rfind(|seg| !seg.is_empty()))
        {
            if let Some(ext) = Path::new(last).extension().and_then(|e| e.to_str()) {
                let clean = ext.trim().to_ascii_lowercase();
                if !clean.is_empty()
                    && clean.len() <= 8
                    && clean.chars().all(|c| c.is_ascii_alphanumeric())
                {
                    return clean;
                }
            }
        }
    }
    if let Some(ct) = content_type {
        let main = ct.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
        let mapped = match main.as_str() {
            "image/jpeg" => Some("jpg"),
            "image/png" => Some("png"),
            "image/webp" => Some("webp"),
            "image/gif" => Some("gif"),
            "image/avif" => Some("avif"),
            "video/mp4" => Some("mp4"),
            "video/webm" => Some("webm"),
            "video/x-matroska" => Some("mkv"),
            "video/mp2t" => Some("ts"),
            "audio/mpeg" => Some("mp3"),
            "audio/mp4" => Some("m4a"),
            "audio/flac" => Some("flac"),
            "audio/ogg" => Some("ogg"),
            _ => None,
        };
        if let Some(e) = mapped {
            return e.to_string();
        }
    }
    match item.item_type.trim().to_ascii_lowercase().as_str() {
        "video" => "mp4".to_string(),
        "audio" => "mp3".to_string(),
        _ => "bin".to_string(),
    }
}

fn resolve_item_directory(
    ctx: &RunnerContext,
    out: &CustomCliOutput,
    ext: &str,
) -> PathBuf {
    let policy = &ctx.config.filename_policy;
    let tpl = policy.folder_template.trim();

    let mut dir = if tpl.is_empty() {
        ctx.config.output_dir.clone()
    } else {
        let clean_site = sanitize_segment(
            &ctx.config.site_display_name,
            80,
            policy.emoji_policy,
            policy.forbidden_char_policy,
        );
        let site_val = if clean_site.is_empty() {
            "Media".to_string()
        } else {
            clean_site
        };
        let clean_uploader = out
            .uploader
            .as_deref()
            .map(|u| sanitize_segment(u, 80, policy.emoji_policy, policy.forbidden_char_policy))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Unknown".to_string());
        let clean_playlist = out
            .title
            .as_deref()
            .map(|t| sanitize_segment(t, 80, policy.emoji_policy, policy.forbidden_char_policy))
            .filter(|s| !s.is_empty())
            .unwrap_or_default();
        let pl_or_up = if !clean_playlist.is_empty() {
            clean_playlist.clone()
        } else {
            clean_uploader.clone()
        };
        let date_str = Local::now().format("%Y%m%d").to_string();

        let mut base = ctx.config.download_root.clone();
        for seg in tpl
            .replace('\\', "/")
            .split('/')
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let rendered = seg
                .replace("{site}", &site_val)
                .replace("{playlist_or_uploader}", &pl_or_up)
                .replace("{uploader}", &clean_uploader)
                .replace("{playlist}", &clean_playlist)
                .replace("{subcategory}", "custom")
                .replace("{date}", &date_str);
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
        let probe = PathBuf::from(format!("probe.{ext}"));
        if let Some(sub) = media_subfolder_for_path(&probe) {
            let already = dir
                .file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.eq_ignore_ascii_case(sub))
                .unwrap_or(false);
            if !already {
                dir.push(sub);
            }
        }
    }
    dir
}

fn resolve_item_filename(
    item: &CustomCliItem,
    idx: usize,
    out: &CustomCliOutput,
    policy: &FilenamePolicy,
    site_label: &str,
    ext: &str,
) -> String {
    let num_str = format!("{:02}", idx + 1);
    let stem_max = (policy.max_title_length.clamp(30, 200) + 48).min(240);

    let raw_stem = if let Some(fname) = item
        .filename
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let p = Path::new(fname);
        let base_stem = p
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(fname)
            .to_string();
        if !policy.filename_suffix.is_empty() && !base_stem.ends_with(&policy.filename_suffix) {
            format!("{base_stem}{}", policy.filename_suffix)
        } else {
            base_stem
        }
    } else {
        let date_str = Local::now().format("%Y%m%d").to_string();
        let clean_site = sanitize_segment(
            site_label,
            80,
            policy.emoji_policy,
            policy.forbidden_char_policy,
        );
        let clean_uploader = sanitize_segment(
            out.uploader.as_deref().unwrap_or("Unknown"),
            80,
            policy.emoji_policy,
            policy.forbidden_char_policy,
        );
        let clean_title = sanitize_segment(
            out.title.as_deref().unwrap_or("item"),
            policy.max_title_length,
            policy.emoji_policy,
            policy.forbidden_char_policy,
        );
        let id_str = format!("{:04}", idx + 1);
        let tpl = policy.filename_template.trim();
        let rendered = if tpl.is_empty() {
            format!("{date_str}_{clean_title}_{num_str}")
        } else {
            let mut r = tpl
                .replace("{site}", &clean_site)
                .replace("{uploader}", &clean_uploader)
                .replace("{playlist_or_uploader}", &clean_uploader)
                .replace("{title}", &clean_title)
                .replace("{id}", &id_str)
                .replace("{date}", &date_str)
                .replace("{num}", &num_str)
                .replace(".{ext}", "")
                .replace("{ext}", "");
            if !tpl.contains("{num}") && !tpl.contains("{id}") {
                r.push('_');
                r.push_str(&num_str);
            }
            r
        };
        format!("{rendered}{}", policy.filename_suffix)
    };

    let sanitized = sanitize_segment(
        &raw_stem,
        stem_max,
        policy.emoji_policy,
        policy.forbidden_char_policy,
    );
    let final_stem = if sanitized.is_empty() {
        format!("item_{:04}", idx + 1)
    } else {
        sanitized
    };
    format!("{final_stem}.{ext}")
}

fn resolve_conflict_target(dir: &Path, filename: &str, policy: ConflictPolicy) -> Option<PathBuf> {
    let initial = dir.join(filename);
    if !initial.exists() {
        return Some(initial);
    }
    match policy {
        ConflictPolicy::Skip => None,
        ConflictPolicy::Overwrite => Some(initial),
        ConflictPolicy::AutoRename => {
            let stem = initial
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("file");
            let ext = initial.extension().and_then(|e| e.to_str()).unwrap_or("");
            for n in 1..=9999 {
                let candidate = if ext.is_empty() {
                    dir.join(format!("{stem} ({n})"))
                } else {
                    dir.join(format!("{stem} ({n}).{ext}"))
                };
                if !candidate.exists() {
                    return Some(candidate);
                }
            }
            Some(initial)
        }
    }
}

fn build_cookie_header_for_url(cookie_file: Option<&Path>, item_url: &str) -> Option<String> {
    let cfile = cookie_file?;
    let host = url::Url::parse(item_url.trim())
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))?;
    let pairs = extract_streamlink_http_cookies(cfile, &host).ok()?;
    if pairs.is_empty() {
        return None;
    }
    let header = pairs
        .into_iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("; ");
    Some(header)
}

#[async_trait]
impl EngineRunner for CustomCliRunner {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::CustomCli
    }

    async fn inspect(&self, ctx: &InspectContext) -> CoreResult<InspectMetadata> {
        let input = CustomCliInput {
            v: PROTOCOL_VERSION,
            url: ctx.url.clone(),
            cookie_file: ctx
                .cookie_file
                .as_ref()
                .map(|p| p.to_string_lossy().to_string()),
            options: serde_json::json!({}),
        };
        let (out, _) = Self::run_extractor(
            &ctx.config.custom_cli_command,
            &ctx.config.custom_cli_args,
            &input,
        )
        .await?;
        Ok(InspectMetadata {
            title: out.title,
            uploader: out.uploader,
            thumbnail_url: None,
            duration_sec: None,
            item_count: Some(out.items.len() as u64),
            formats: Vec::new(),
            warnings: Vec::new(),
        })
    }

    async fn execute(&self, ctx: &RunnerContext) -> CoreResult<RunnerResult> {
        fs::create_dir_all(&ctx.config.output_dir)?;

        let input = CustomCliInput {
            v: PROTOCOL_VERSION,
            url: ctx.url.clone(),
            cookie_file: ctx
                .cookie_file
                .as_ref()
                .map(|p| p.to_string_lossy().to_string()),
            options: serde_json::json!({}),
        };
        let (out, cmd_line) = Self::run_extractor(
            &ctx.config.custom_cli_command,
            &ctx.config.custom_cli_args,
            &input,
        )
        .await?;
        ctx.record_command(cmd_line.clone());

        if out.title.is_some() {
            ctx.emit_event(CoreEventPayload::Metadata {
                title: out.title.clone(),
                thumbnail_url: None,
            });
        }

        let mut client_builder = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(20))
            .timeout(Duration::from_secs(300));
        if let Some(proxy_url) = ctx.config.proxy.as_deref().filter(|s| !s.trim().is_empty()) {
            let proxy = reqwest::Proxy::all(proxy_url.trim())
                .map_err(|e| CoreError::Network(format!("invalid proxy '{proxy_url}': {e}")))?;
            client_builder = client_builder.proxy(proxy);
        }
        let client = client_builder
            .build()
            .map_err(|e| CoreError::Network(e.to_string()))?;

        let archive_path = if ctx.config.use_archive {
            ctx.archive_file.as_deref()
        } else {
            None
        };
        let mut archive_set = load_archive_set(archive_path);

        let max_items = ctx
            .config
            .max_items
            .map(|m| m as usize)
            .unwrap_or(out.items.len())
            .min(out.items.len());
        let items_slice = &out.items[..max_items];
        let total = items_slice.len() as u64;

        let mut saved_files = Vec::new();
        let mut skipped_count: u64 = 0;
        let mut consecutive_skips: u32 = 0;

        for (idx, item) in items_slice.iter().enumerate() {
            let sig = ctx.control_signal();
            if sig != ControlSignal::Run {
                return Ok(RunnerResult {
                    saved_files,
                    skipped_count,
                    command_line: cmd_line,
                    title: out.title,
                    thumbnail_url: None,
                    cancelled: true,
                    graceful_cancel: sig == ControlSignal::GracefulStop,
                });
            }

            let cur = (idx + 1) as u64;
            let arch_key = archive_key_for_item(item);
            if archive_path.is_some() && archive_set.contains(&arch_key) {
                skipped_count += 1;
                consecutive_skips += 1;
                ctx.emit_event(CoreEventPayload::ItemSaved {
                    path: item.url.clone(),
                    item_index: cur,
                    total_items: Some(total),
                    skipped: true,
                });
                ctx.emit_event(CoreEventPayload::Progress {
                    progress: ProgressPayload::Determinate {
                        percent: Some(((cur as f64) / (total.max(1) as f64)) * 100.0),
                        speed_bps: None,
                        eta_sec: None,
                        downloaded_bytes: None,
                        total_bytes: None,
                        current_item: Some(cur),
                        total_items: Some(total),
                        current_filename: item.filename.clone(),
                        indeterminate: false,
                        total_items_is_max: false,
                        status_text: Some("아카이브 스킵".to_string()),
                    },
                });
                if let Some(abort_n) = ctx.config.archive_abort_after {
                    if consecutive_skips >= abort_n {
                        ctx.emit_event(CoreEventPayload::Log {
                            stream: "system".to_string(),
                            line: format!(
                                "custom_cli aborted after {consecutive_skips} consecutive archive skips"
                            ),
                        });
                        break;
                    }
                }
                continue;
            }
            consecutive_skips = 0;

            let mut req = client.get(item.url.trim());
            let mut has_ua = false;
            let mut has_cookie = false;
            for (k, v) in &item.headers {
                if k.eq_ignore_ascii_case("user-agent") {
                    has_ua = true;
                }
                if k.eq_ignore_ascii_case("cookie") {
                    has_cookie = true;
                }
                req = req.header(k.as_str(), v.as_str());
            }
            if !has_ua {
                if let Some(ua) = ctx
                    .config
                    .user_agent
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                {
                    req = req.header("User-Agent", ua.trim());
                }
            }
            if !has_cookie {
                if let Some(cookie_hdr) =
                    build_cookie_header_for_url(ctx.cookie_file.as_deref(), &item.url)
                {
                    req = req.header("Cookie", cookie_hdr);
                }
            }

            let resp = req
                .send()
                .await
                .map_err(|e| CoreError::Network(e.to_string()))?
                .error_for_status()
                .map_err(|e| CoreError::Network(e.to_string()))?;

            let content_type = resp
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            let total_bytes = resp.content_length();
            let ext = infer_extension(item, content_type.as_deref());

            let target_dir = resolve_item_directory(ctx, &out, &ext);
            fs::create_dir_all(&target_dir)?;
            let filename = resolve_item_filename(
                item,
                idx,
                &out,
                &ctx.config.filename_policy,
                &ctx.config.site_display_name,
                &ext,
            );

            let Some(target_path) = resolve_conflict_target(
                &target_dir,
                &filename,
                ctx.config.filename_policy.conflict_policy,
            ) else {
                skipped_count += 1;
                ctx.emit_event(CoreEventPayload::ItemSaved {
                    path: target_dir.join(&filename).to_string_lossy().to_string(),
                    item_index: cur,
                    total_items: Some(total),
                    skipped: true,
                });
                continue;
            };

            let part_path = target_path.with_extension(format!("{ext}.part"));
            let mut file = tokio::fs::File::create(&part_path).await?;
            let mut stream = resp.bytes_stream();
            let item_start = Instant::now();
            let mut last_emit = Instant::now();
            let mut downloaded: u64 = 0;

            while let Some(chunk_res) = stream.next().await {
                let sig = ctx.control_signal();
                if sig != ControlSignal::Run {
                    drop(file);
                    let _ = fs::remove_file(&part_path);
                    return Ok(RunnerResult {
                        saved_files,
                        skipped_count,
                        command_line: cmd_line,
                        title: out.title,
                        thumbnail_url: None,
                        cancelled: true,
                        graceful_cancel: sig == ControlSignal::GracefulStop,
                    });
                }

                let chunk = chunk_res.map_err(|e| CoreError::Network(e.to_string()))?;
                file.write_all(&chunk).await?;
                downloaded += chunk.len() as u64;

                if last_emit.elapsed() >= Duration::from_millis(150) {
                    let elapsed = item_start.elapsed().as_secs_f64().max(0.01);
                    let speed_bps = (downloaded as f64) / elapsed;
                    let item_frac = total_bytes
                        .filter(|&tb| tb > 0)
                        .map(|tb| (downloaded as f64 / tb as f64).clamp(0.0, 1.0))
                        .unwrap_or(0.0);
                    let overall_pct =
                        (((idx as f64) + item_frac) / (total.max(1) as f64)) * 100.0;
                    let eta_sec = total_bytes.and_then(|tb| {
                        if tb > downloaded && speed_bps > 1.0 {
                            Some(((tb - downloaded) as f64 / speed_bps) as u64)
                        } else {
                            None
                        }
                    });
                    ctx.emit_event(CoreEventPayload::Progress {
                        progress: ProgressPayload::Determinate {
                            percent: Some(overall_pct.clamp(0.0, 100.0)),
                            speed_bps: Some(speed_bps),
                            eta_sec,
                            downloaded_bytes: Some(downloaded),
                            total_bytes,
                            current_item: Some(cur),
                            total_items: Some(total),
                            current_filename: Some(filename.clone()),
                            indeterminate: false,
                            total_items_is_max: false,
                            status_text: None,
                        },
                    });
                    last_emit = Instant::now();
                }
            }

            file.flush().await?;
            drop(file);
            if target_path.exists()
                && ctx.config.filename_policy.conflict_policy == ConflictPolicy::Overwrite
            {
                let _ = fs::remove_file(&target_path);
            }
            fs::rename(&part_path, &target_path)?;

            if archive_path.is_some() {
                let _ = append_archive_entry(archive_path, &arch_key);
                archive_set.insert(arch_key);
            }

            let elapsed = item_start.elapsed().as_secs_f64().max(0.01);
            let final_speed = (downloaded as f64) / elapsed;
            let path_str = target_path.to_string_lossy().to_string();
            saved_files.push(path_str.clone());

            ctx.emit_event(CoreEventPayload::ItemSaved {
                path: path_str,
                item_index: cur,
                total_items: Some(total),
                skipped: false,
            });
            ctx.emit_event(CoreEventPayload::Progress {
                progress: ProgressPayload::Determinate {
                    percent: Some(((cur as f64) / (total.max(1) as f64)) * 100.0),
                    speed_bps: Some(final_speed),
                    eta_sec: Some(0),
                    downloaded_bytes: Some(downloaded),
                    total_bytes: total_bytes.or(Some(downloaded)),
                    current_item: Some(cur),
                    total_items: Some(total),
                    current_filename: Some(filename),
                    indeterminate: false,
                    total_items_is_max: false,
                    status_text: None,
                },
            });
        }

        Ok(RunnerResult {
            saved_files,
            skipped_count,
            command_line: cmd_line,
            title: out.title,
            thumbnail_url: None,
            cancelled: false,
            graceful_cancel: false,
        })
    }
}
