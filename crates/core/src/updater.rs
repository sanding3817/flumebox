use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures_util::StreamExt;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::error::{CoreError, CoreResult};
use crate::process::{read_lossy_to_string, spawn_managed_command};
use crate::profile::{detect_deno_binary, BinaryPaths};
use crate::protocol::{
    AppUpdateApplyResult, AppUpdateInfo, EngineStatusInfo, EngineUpdateResult,
    GalleryDlUpdateChannel, YtDlpUpdateChannel,
};

const YTDLP_STABLE_API: &str = "https://api.github.com/repos/yt-dlp/yt-dlp/releases/latest";
const YTDLP_NIGHTLY_API: &str =
    "https://api.github.com/repos/yt-dlp/yt-dlp-nightly-builds/releases/latest";
const YTDLP_MASTER_API: &str =
    "https://api.github.com/repos/yt-dlp/yt-dlp-master-builds/releases/latest";

const GALLERY_DL_STABLE_API: &str =
    "https://codeberg.org/api/v1/repos/mikf/gallery-dl/releases/latest";
const GALLERY_DL_NIGHTLY_API: &str =
    "https://api.github.com/repos/gdl-org/builds/releases?per_page=10";

const DENO_RELEASE_API: &str = "https://api.github.com/repos/denoland/deno/releases/latest";

const STREAMLINK_RELEASE_APIS: &[&str] = &[
    "https://api.github.com/repos/streamlink/windows-builds/releases/latest",
    "https://api.github.com/repos/streamlink/windows-builds/releases?per_page=5",
];

const FFMPEG_RELEASE_APIS: &[&str] = &[
    "https://api.github.com/repos/FFmpeg-Builds/FFmpeg-Builds/releases/tags/latest",
    "https://api.github.com/repos/FFmpeg-Builds/FFmpeg-Builds/releases/latest",
    "https://api.github.com/repos/FFmpeg-Builds/FFmpeg-Builds/releases?per_page=5",
];

pub fn build_ytdlp_update_args(channel: YtDlpUpdateChannel) -> Vec<String> {
    vec!["--update-to".to_string(), channel.as_str().to_string()]
}

pub fn infer_ytdlp_channel_from_version(version: &str) -> &'static str {
    let lower = version.trim().to_ascii_lowercase();
    if lower.contains("master") || lower.contains("dev") {
        return "master";
    }
    if lower.contains("nightly") {
        return "nightly";
    }
    let parts: Vec<&str> = lower.split('.').collect();
    if parts.len() >= 4
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
    {
        return "nightly";
    }
    "stable"
}

pub fn infer_gallery_dl_channel_from_version(version: &str) -> &'static str {
    let lower = version.trim().to_ascii_lowercase();
    if lower.contains("dev") || lower.contains("nightly") || lower.contains(':') {
        "nightly"
    } else {
        "stable"
    }
}

fn build_http_client(timeout_secs: u64) -> CoreResult<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent("common-downloader/0.6")
        .timeout(Duration::from_secs(timeout_secs))
        .build()
        .map_err(|e| CoreError::Network(e.to_string()))
}

async fn fetch_json_with_fallback(client: &reqwest::Client, urls: &[&str]) -> CoreResult<Value> {
    let mut last_err = String::from("no release API URLs configured");
    for url in urls {
        match client.get(*url).send().await {
            Ok(resp) => match resp.error_for_status() {
                Ok(ok) => match ok.json::<Value>().await {
                    Ok(json) => return Ok(json),
                    Err(e) => last_err = format!("{url}: invalid JSON: {e}"),
                },
                Err(e) => last_err = format!("{url}: HTTP error: {e}"),
            },
            Err(e) => last_err = format!("{url}: request failed: {e}"),
        }
    }
    Err(CoreError::Network(last_err))
}

async fn download_to_file(client: &reqwest::Client, url: &str, dest: &Path) -> CoreResult<u64> {
    if let Some(parent) = dest.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| CoreError::Network(e.to_string()))?
        .error_for_status()
        .map_err(|e| CoreError::Network(e.to_string()))?;

    let mut file = fs::File::create(dest)?;
    let mut stream = resp.bytes_stream();
    let mut total: u64 = 0;
    while let Some(chunk) = stream.next().await {
        let data = chunk.map_err(|e| CoreError::Network(e.to_string()))?;
        file.write_all(&data)?;
        total += data.len() as u64;
    }
    file.flush()?;
    Ok(total)
}

async fn run_extract_command(program: &str, args: &[String]) -> Result<(), String> {
    let mut proc = spawn_managed_command(program, args, None, &[], false)
        .map_err(|e| format!("{program} spawn failed: {e}"))?;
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
    let wait_res = tokio::time::timeout(Duration::from_secs(180), proc.child.wait()).await;
    let status = match wait_res {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => return Err(format!("{program} wait failed: {e}")),
        Err(_) => {
            proc.controller.force_kill();
            return Err(format!("{program} timed out after 180s"));
        }
    };
    let out = out_task.await.unwrap_or_default();
    let err = err_task.await.unwrap_or_default();
    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "{program} exited with {:?}: {} {}",
            status.code(),
            out.trim(),
            err.trim()
        )
        .trim()
        .to_string())
    }
}

async fn extract_zip_archive(zip_path: &Path, dest_dir: &Path) -> CoreResult<()> {
    fs::create_dir_all(dest_dir)?;
    let zip_str = zip_path.to_string_lossy().to_string();
    let dest_str = dest_dir.to_string_lossy().to_string();

    let tar_args = vec![
        "-xf".to_string(),
        zip_str.clone(),
        "-C".to_string(),
        dest_str.clone(),
    ];
    match run_extract_command("tar.exe", &tar_args).await {
        Ok(()) => Ok(()),
        Err(tar_err) => {
            let escaped_zip = zip_str.replace('\'', "''");
            let escaped_dest = dest_str.replace('\'', "''");
            let ps_script = format!(
                "Expand-Archive -LiteralPath '{escaped_zip}' -DestinationPath '{escaped_dest}' -Force"
            );
            let ps_args = vec![
                "-NoProfile".to_string(),
                "-NonInteractive".to_string(),
                "-Command".to_string(),
                ps_script,
            ];
            run_extract_command("powershell.exe", &ps_args)
                .await
                .map_err(|ps_err| {
                    CoreError::Process(format!(
                        "ZIP 압축 해제 실패 (tar: {tar_err}; Expand-Archive: {ps_err})"
                    ))
                })
        }
    }
}

fn find_file_recursive(root: &Path, filename_lower: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(root).ok()?;
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            if path
                .file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.to_ascii_lowercase() == filename_lower)
                .unwrap_or(false)
            {
                return Some(path);
            }
        } else if path.is_dir() {
            subdirs.push(path);
        }
    }
    subdirs.sort();
    for dir in subdirs {
        if let Some(found) = find_file_recursive(&dir, filename_lower) {
            return Some(found);
        }
    }
    None
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> CoreResult<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir_recursive(&from, &to)?;
        } else {
            fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

fn atomic_replace_file(src_new: &Path, target: &Path) -> CoreResult<()> {
    if let Some(parent) = target.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let staged = target.with_file_name(format!(
        "{}.new",
        target
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("binary")
    ));
    let bak = target.with_file_name(format!(
        "{}.bak",
        target
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("binary")
    ));
    if src_new != staged {
        let _ = fs::remove_file(&staged);
        if fs::rename(src_new, &staged).is_err() {
            fs::copy(src_new, &staged)?;
            let _ = fs::remove_file(src_new);
        }
    }
    if target.is_file() {
        let _ = fs::remove_file(&bak);
        fs::rename(target, &bak)?;
    }
    if let Err(err) = fs::rename(&staged, target) {
        if bak.is_file() {
            let _ = fs::rename(&bak, target);
        }
        let _ = fs::remove_file(&staged);
        return Err(CoreError::Io(err));
    }
    let _ = fs::remove_file(&bak);
    Ok(())
}

fn replace_directory_atomically(src_dir: &Path, target_dir: &Path) -> CoreResult<()> {
    let parent = target_dir.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let dir_name = target_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("tool");
    let staging_dir = parent.join(format!("{dir_name}.new"));
    let bak_dir = parent.join(format!("{dir_name}.bak"));

    let _ = fs::remove_dir_all(&staging_dir);
    copy_dir_recursive(src_dir, &staging_dir)?;

    if target_dir.exists() {
        let _ = fs::remove_dir_all(&bak_dir);
        fs::rename(target_dir, &bak_dir)?;
    }
    if let Err(err) = fs::rename(&staging_dir, target_dir) {
        if bak_dir.exists() {
            let _ = fs::rename(&bak_dir, target_dir);
        }
        let _ = fs::remove_dir_all(&staging_dir);
        return Err(CoreError::Io(err));
    }
    let _ = fs::remove_dir_all(&bak_dir);
    Ok(())
}

fn release_tag(release: &Value) -> Option<String> {
    release
        .get("tag_name")
        .or_else(|| release.get("name"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().trim_start_matches('v').to_string())
        .filter(|s| !s.is_empty())
}

fn release_assets(release: &Value) -> Vec<(String, String)> {
    let Some(assets) = release.get("assets").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    assets
        .iter()
        .filter_map(|a| {
            let name = a.get("name").and_then(|v| v.as_str())?.to_string();
            let url = a
                .get("browser_download_url")
                .and_then(|v| v.as_str())?
                .to_string();
            Some((name, url))
        })
        .collect()
}

fn iterate_releases(json: &Value) -> Vec<&Value> {
    if let Some(arr) = json.as_array() {
        arr.iter()
            .filter(|r| !r.get("draft").and_then(|v| v.as_bool()).unwrap_or(false))
            .collect()
    } else if json.is_object() {
        if json.get("draft").and_then(|v| v.as_bool()).unwrap_or(false) {
            Vec::new()
        } else {
            vec![json]
        }
    } else {
        Vec::new()
    }
}

pub fn select_ytdlp_asset(json: &Value) -> Option<(Option<String>, String)> {
    for rel in iterate_releases(json) {
        let assets = release_assets(rel);
        if let Some((_, url)) = assets
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("yt-dlp.exe"))
        {
            return Some((release_tag(rel), url.clone()));
        }
    }
    None
}

pub fn select_gallery_dl_asset(
    json: &Value,
    channel: GalleryDlUpdateChannel,
) -> Option<(Option<String>, String)> {
    let preferred_exact: &[&str] = match channel {
        GalleryDlUpdateChannel::Stable => &["gallery-dl.exe", "gallery-dl_windows.exe"],
        GalleryDlUpdateChannel::Nightly => &["gallery-dl_windows.exe", "gallery-dl.exe"],
    };

    for rel in iterate_releases(json) {
        let assets = release_assets(rel);
        let tag = release_tag(rel);
        for wanted in preferred_exact {
            if let Some((_, url)) = assets
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(wanted))
            {
                return Some((tag, url.clone()));
            }
        }
        if let Some((_, url)) = assets.iter().find(|(name, _)| {
            let lower = name.to_ascii_lowercase();
            lower.ends_with(".exe") && !lower.contains("x86")
        }) {
            return Some((tag, url.clone()));
        }
        if let Some((_, url)) = assets
            .iter()
            .find(|(name, _)| name.to_ascii_lowercase().ends_with(".exe"))
        {
            return Some((tag, url.clone()));
        }
    }
    None
}

pub fn select_deno_asset(json: &Value) -> Option<(Option<String>, String)> {
    for rel in iterate_releases(json) {
        let assets = release_assets(rel);
        let tag = release_tag(rel);
        if let Some((_, url)) = assets
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("deno-x86_64-pc-windows-msvc.zip"))
        {
            return Some((tag, url.clone()));
        }
        if let Some((_, url)) = assets.iter().find(|(name, _)| {
            let lower = name.to_ascii_lowercase();
            lower.ends_with(".zip") && lower.contains("x86_64") && lower.contains("windows-msvc")
        }) {
            return Some((tag, url.clone()));
        }
    }
    None
}

pub fn select_streamlink_asset(json: &Value) -> Option<(Option<String>, String)> {
    for rel in iterate_releases(json) {
        let assets = release_assets(rel);
        let tag = release_tag(rel);
        if let Some((_, url)) = assets.iter().find(|(name, _)| {
            let lower = name.to_ascii_lowercase();
            lower.ends_with(".zip")
                && lower.contains("x86_64")
                && !lower.ends_with(".sig")
                && !lower.ends_with(".asc")
        }) {
            return Some((tag, url.clone()));
        }
        if let Some((_, url)) = assets.iter().find(|(name, _)| {
            let lower = name.to_ascii_lowercase();
            lower.ends_with(".zip")
                && !lower.contains("i686")
                && !lower.contains("arm64")
                && !lower.ends_with(".sig")
                && !lower.ends_with(".asc")
        }) {
            return Some((tag, url.clone()));
        }
    }
    None
}

pub fn select_ffmpeg_asset(json: &Value) -> Option<(Option<String>, String)> {
    for rel in iterate_releases(json) {
        let assets = release_assets(rel);
        let tag = release_tag(rel);
        if let Some((_, url)) = assets
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("ffmpeg-master-latest-win64-gpl.zip"))
        {
            return Some((tag, url.clone()));
        }
        if let Some((_, url)) = assets.iter().find(|(name, _)| {
            let lower = name.to_ascii_lowercase();
            lower.ends_with(".zip")
                && lower.contains("win64")
                && lower.contains("gpl")
                && !lower.contains("shared")
                && !lower.contains("lgpl")
        }) {
            return Some((tag, url.clone()));
        }
    }
    None
}

async fn probe_version(path: &str, version_flag: &str) -> EngineStatusInfo {
    let name = Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(path)
        .to_string();

    if path.trim().is_empty() {
        return EngineStatusInfo {
            name,
            path: path.to_string(),
            available: false,
            version: None,
            channel: None,
            error: Some("path not configured".to_string()),
        };
    }

    let args = vec![version_flag.to_string()];
    let mut proc = match spawn_managed_command(path, &args, None, &[], false) {
        Ok(p) => p,
        Err(e) => {
            return EngineStatusInfo {
                name,
                path: path.to_string(),
                available: false,
                version: None,
                channel: None,
                error: Some(e.to_string()),
            };
        }
    };

    let stdout = proc.stdout.take();
    let stderr = proc.stderr.take();

    let out_task = tokio::spawn(async move {
        match stdout {
            Some(s) => read_lossy_to_string(s)
                .await
                .lines()
                .next()
                .unwrap_or_default()
                .to_string(),
            None => String::new(),
        }
    });
    let err_task = tokio::spawn(async move {
        match stderr {
            Some(s) => read_lossy_to_string(s)
                .await
                .lines()
                .next()
                .unwrap_or_default()
                .to_string(),
            None => String::new(),
        }
    });

    let wait_res = tokio::time::timeout(Duration::from_secs(10), proc.child.wait()).await;
    let status = match wait_res {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => {
            return EngineStatusInfo {
                name,
                path: path.to_string(),
                available: false,
                version: None,
                channel: None,
                error: Some(e.to_string()),
            };
        }
        Err(_) => {
            proc.controller.force_kill();
            return EngineStatusInfo {
                name,
                path: path.to_string(),
                available: false,
                version: None,
                channel: None,
                error: Some("version probe timed out".to_string()),
            };
        }
    };

    let out = out_task.await.unwrap_or_default();
    let err = err_task.await.unwrap_or_default();
    let first_line = if !out.trim().is_empty() {
        out.trim().to_string()
    } else {
        err.trim().to_string()
    };

    EngineStatusInfo {
        name,
        path: path.to_string(),
        available: status.success(),
        version: if status.success() && !first_line.is_empty() {
            Some(first_line.clone())
        } else {
            None
        },
        channel: None,
        error: if status.success() {
            None
        } else {
            Some(format!(
                "exit {:?}: {}",
                status.code(),
                if first_line.is_empty() {
                    "failed".to_string()
                } else {
                    first_line
                }
            ))
        },
    }
}

/// Detects Windows NSIS / Inno Setup installer executables so probing `--version`
/// never accidentally launches an interactive installer GUI window.
pub fn is_windows_installer_binary(path: &Path) -> bool {
    let Ok(mut file) = fs::File::open(path) else {
        return false;
    };
    use std::io::Read;
    let mut buf = vec![0u8; 256 * 1024];
    let n = file.read(&mut buf).unwrap_or(0);
    let slice = &buf[..n];
    slice.windows(12).any(|w| w == b"NullsoftInst")
        || slice.windows(10).any(|w| w == b"Inno Setup")
}

pub async fn check_all_engines(binaries: &BinaryPaths) -> Vec<EngineStatusInfo> {
    let (yt, gdl, ff, fp) = tokio::join!(
        probe_version(&binaries.yt_dlp, "--version"),
        probe_version(&binaries.gallery_dl, "--version"),
        probe_version(&binaries.ffmpeg, "-version"),
        probe_version(&binaries.ffprobe, "-version"),
    );

    let yt_channel = yt
        .version
        .as_deref()
        .map(|v| infer_ytdlp_channel_from_version(v).to_string());
    let gdl_channel = gdl
        .version
        .as_deref()
        .map(|v| infer_gallery_dl_channel_from_version(v).to_string());

    let ff_both_ok = ff.available && fp.available;
    let ff_combined_path = match (!ff.path.trim().is_empty(), !fp.path.trim().is_empty()) {
        (true, true) => format!("{} | {}", ff.path, fp.path),
        (true, false) => ff.path.clone(),
        (false, true) => fp.path.clone(),
        (false, false) => String::new(),
    };
    let ff_error = match (ff.available, fp.available) {
        (true, true) => None,
        (false, true) => Some("ffmpeg.exe 없음 (ffprobe.exe만 확인됨)".to_string()),
        (true, false) => Some("ffprobe.exe 없음 (ffmpeg.exe만 확인됨)".to_string()),
        (false, false) => Some("ffmpeg.exe / ffprobe.exe 미설치".to_string()),
    };

    let mut list = vec![
        EngineStatusInfo {
            name: "yt-dlp".to_string(),
            channel: yt_channel,
            ..yt
        },
        EngineStatusInfo {
            name: "gallery-dl".to_string(),
            channel: gdl_channel,
            ..gdl
        },
        EngineStatusInfo {
            name: "ffmpeg / ffprobe".to_string(),
            path: ff_combined_path,
            available: ff_both_ok,
            version: if ff_both_ok { ff.version.clone() } else { None },
            channel: None,
            error: ff_error,
        },
    ];

    if let Some(deno_path) = detect_deno_binary(&binaries.yt_dlp) {
        let dn = probe_version(&deno_path, "--version").await;
        list.push(EngineStatusInfo {
            name: "deno".to_string(),
            ..dn
        });
    } else {
        list.push(EngineStatusInfo {
            name: "deno".to_string(),
            path: String::new(),
            available: false,
            version: None,
            channel: None,
            error: Some("Tools/ 폴더에 deno.exe 미설치".to_string()),
        });
    }

    let sl_path = binaries.streamlink.trim();
    let sl = if sl_path.is_empty() {
        EngineStatusInfo {
            name: "streamlink".to_string(),
            path: String::new(),
            available: false,
            version: None,
            channel: None,
            error: Some("path not configured".to_string()),
        }
    } else if is_windows_installer_binary(Path::new(sl_path)) {
        EngineStatusInfo {
            name: "streamlink".to_string(),
            path: sl_path.to_string(),
            available: false,
            version: None,
            channel: None,
            error: Some(
                "installer detected; install streamlink and point to streamlink.exe".to_string(),
            ),
        }
    } else {
        let probed = probe_version(sl_path, "--version").await;
        EngineStatusInfo {
            name: "streamlink".to_string(),
            ..probed
        }
    };
    list.push(sl);

    list
}

fn ytdlp_release_api(channel: YtDlpUpdateChannel) -> &'static str {
    match channel {
        YtDlpUpdateChannel::Stable => YTDLP_STABLE_API,
        YtDlpUpdateChannel::Nightly => YTDLP_NIGHTLY_API,
        YtDlpUpdateChannel::Master => YTDLP_MASTER_API,
    }
}

pub async fn update_yt_dlp(
    yt_dlp_path: &str,
    tools_dir: &Path,
    channel: YtDlpUpdateChannel,
) -> CoreResult<(EngineUpdateResult, Option<PathBuf>)> {
    if !Path::new(yt_dlp_path).is_file() {
        let client = build_http_client(180)?;
        let api_url = ytdlp_release_api(channel);
        let json = fetch_json_with_fallback(&client, &[api_url]).await?;
        let Some((tag, download_url)) = select_ytdlp_asset(&json) else {
            return Err(CoreError::Network(format!(
                "no yt-dlp.exe asset found for channel '{channel}'"
            )));
        };

        fs::create_dir_all(tools_dir)?;
        let dest = tools_dir.join("yt-dlp.exe");
        let tmp = tools_dir.join("yt-dlp.exe.new");
        download_to_file(&client, &download_url, &tmp).await?;
        atomic_replace_file(&tmp, &dest)?;

        let dest_str = dest.to_string_lossy().to_string();
        let next = probe_version(&dest_str, "--version").await.version;
        let detected_channel = next
            .as_deref()
            .map(|v| infer_ytdlp_channel_from_version(v).to_string())
            .or_else(|| Some(channel.as_str().to_string()));
        return Ok((
            EngineUpdateResult {
                name: "yt-dlp".to_string(),
                updated: true,
                previous_version: None,
                latest_version: next.clone().or(tag),
                channel: detected_channel,
                download_url: Some(download_url),
                message: format!(
                    "yt-dlp 다운로드 완료 ({}): {}",
                    channel.as_str(),
                    next.as_deref().unwrap_or("installed")
                ),
            },
            Some(dest),
        ));
    }

    let prev = probe_version(yt_dlp_path, "--version").await.version;
    let args = build_ytdlp_update_args(channel);
    let mut proc = spawn_managed_command(yt_dlp_path, &args, None, &[], false)?;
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

    let status = tokio::time::timeout(Duration::from_secs(120), proc.child.wait())
        .await
        .map_err(|_| {
            proc.controller.force_kill();
            CoreError::Process(format!("yt-dlp --update-to {channel} timed out"))
        })?
        .map_err(|e| CoreError::Process(e.to_string()))?;

    let out = out_task.await.unwrap_or_default();
    let err = err_task.await.unwrap_or_default();
    let next = probe_version(yt_dlp_path, "--version").await.version;
    let updated = (prev != next && next.is_some())
        || (status.success() && out.to_ascii_lowercase().contains("updated yt-dlp"));
    let detected_channel = next
        .as_deref()
        .map(|v| infer_ytdlp_channel_from_version(v).to_string())
        .or_else(|| Some(channel.as_str().to_string()));

    let ch_label = detected_channel.as_deref().unwrap_or(channel.as_str());
    let message = if status.success() {
        if updated {
            format!(
                "yt-dlp ({ch_label}) 업데이트 완료: {}",
                next.as_deref().unwrap_or("updated")
            )
        } else {
            format!(
                "yt-dlp ({ch_label}) 최신 상태입니다: {}",
                next.as_deref().unwrap_or("-")
            )
        }
    } else {
        let combined = format!("{}\n{}", out.trim(), err.trim()).trim().to_string();
        if combined.is_empty() {
            format!("yt-dlp --update-to {channel} exited with {:?}", status.code())
        } else {
            combined
        }
    };

    Ok((
        EngineUpdateResult {
            name: "yt-dlp".to_string(),
            updated,
            previous_version: prev,
            latest_version: next,
            channel: detected_channel,
            download_url: None,
            message,
        },
        None,
    ))
}

pub async fn check_gallery_dl_update(
    gallery_dl_path: &str,
    channel: GalleryDlUpdateChannel,
) -> CoreResult<EngineUpdateResult> {
    let prev = probe_version(gallery_dl_path, "--version").await.version;
    let client = build_http_client(30)?;
    let api_url = match channel {
        GalleryDlUpdateChannel::Stable => GALLERY_DL_STABLE_API,
        GalleryDlUpdateChannel::Nightly => GALLERY_DL_NIGHTLY_API,
    };
    let json = fetch_json_with_fallback(&client, &[api_url]).await?;
    let selected = select_gallery_dl_asset(&json, channel);
    let (tag, download_url) = match selected {
        Some((t, u)) => (t, Some(u)),
        None => (release_tag(&json), None),
    };

    let up_to_date = match (&prev, &tag) {
        (Some(p), Some(t)) => p.starts_with(t),
        _ => false,
    };

    Ok(EngineUpdateResult {
        name: "gallery-dl".to_string(),
        updated: false,
        previous_version: prev,
        latest_version: tag.clone(),
        channel: Some(channel.as_str().to_string()),
        download_url,
        message: if up_to_date {
            format!("gallery-dl ({}) 최신 상태입니다.", channel.as_str())
        } else if let Some(t) = tag {
            format!("gallery-dl ({}) 새 릴리스 확인됨: {t}", channel.as_str())
        } else {
            "gallery-dl 최신 버전을 확인하지 못했습니다.".to_string()
        },
    })
}

pub async fn update_gallery_dl(
    gallery_dl_path: &str,
    tools_dir: &Path,
    channel: GalleryDlUpdateChannel,
) -> CoreResult<(EngineUpdateResult, Option<PathBuf>)> {
    let check = check_gallery_dl_update(gallery_dl_path, channel).await?;
    let Some(url) = check.download_url.clone() else {
        return Err(CoreError::Network(format!(
            "no Windows executable asset found for gallery-dl ({})",
            channel.as_str()
        )));
    };

    let existing_path = Path::new(gallery_dl_path);
    let existing_parent_ok = existing_path
        .parent()
        .map(|p| !p.as_os_str().is_empty() && p.exists())
        .unwrap_or(false);
    let (target, updated_path) = if existing_path.is_file() || existing_parent_ok {
        (existing_path.to_path_buf(), None)
    } else {
        let dest = tools_dir.join("gallery-dl_windows.exe");
        (dest.clone(), Some(dest))
    };

    let client = build_http_client(180)?;
    let tmp_dir = tempfile::tempdir()?;
    let tmp_exe = tmp_dir.path().join("gallery-dl.exe.new");
    download_to_file(&client, &url, &tmp_exe).await?;
    atomic_replace_file(&tmp_exe, &target)?;

    let target_str = target.to_string_lossy().to_string();
    let next = probe_version(&target_str, "--version").await.version;
    let detected_channel = next
        .as_deref()
        .map(|v| infer_gallery_dl_channel_from_version(v).to_string())
        .or_else(|| Some(channel.as_str().to_string()));

    Ok((
        EngineUpdateResult {
            name: "gallery-dl".to_string(),
            updated: true,
            previous_version: check.previous_version,
            latest_version: next.clone().or(check.latest_version),
            channel: detected_channel,
            download_url: Some(url),
            message: format!(
                "gallery-dl ({}) 업데이트 완료: {}",
                channel.as_str(),
                next.as_deref().unwrap_or("installed")
            ),
        },
        updated_path,
    ))
}

pub async fn update_deno(yt_dlp_path: &str, tools_dir: &Path) -> CoreResult<EngineUpdateResult> {
    let existing_deno = detect_deno_binary(yt_dlp_path);
    let prev = match existing_deno.as_deref() {
        Some(p) => probe_version(p, "--version").await.version,
        None => None,
    };

    let client = build_http_client(180)?;
    let json = fetch_json_with_fallback(&client, &[DENO_RELEASE_API]).await?;
    let Some((tag, url)) = select_deno_asset(&json) else {
        return Err(CoreError::Network(
            "no deno-x86_64-pc-windows-msvc.zip asset found in latest release".to_string(),
        ));
    };

    let tmp_dir = tempfile::tempdir()?;
    let zip_path = tmp_dir.path().join("deno.zip");
    let extract_dir = tmp_dir.path().join("extracted");
    download_to_file(&client, &url, &zip_path).await?;
    extract_zip_archive(&zip_path, &extract_dir).await?;

    let found = find_file_recursive(&extract_dir, "deno.exe").ok_or_else(|| {
        CoreError::Process("deno.zip 내부에서 deno.exe를 찾을 수 없습니다.".to_string())
    })?;

    let target = existing_deno
        .map(PathBuf::from)
        .unwrap_or_else(|| tools_dir.join("deno.exe"));
    atomic_replace_file(&found, &target)?;

    let target_str = target.to_string_lossy().to_string();
    let next = probe_version(&target_str, "--version").await.version;
    Ok(EngineUpdateResult {
        name: "deno".to_string(),
        updated: true,
        previous_version: prev,
        latest_version: next.clone().or(tag),
        channel: None,
        download_url: Some(url),
        message: format!(
            "deno 다운로드/업데이트 완료: {}",
            next.as_deref().unwrap_or("installed")
        ),
    })
}

const SOOP_GRID_RELEASE_APIS: &[&str] = &[
    "https://api.github.com/repos/dltkddnr04/soop-grid-streamlink/releases/latest",
];

pub fn select_soop_grid_asset(json: &serde_json::Value) -> Option<(Option<String>, String)> {
    let tag = json
        .get("tag_name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let url = json
        .get("assets")
        .and_then(|v| v.as_array())?
        .iter()
        .find_map(|asset| {
            let name = asset.get("name").and_then(|v| v.as_str())?;
            if name.eq_ignore_ascii_case("soop_grid.py") {
                asset
                    .get("browser_download_url")
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
            } else {
                None
            }
        })?;
    Some((tag, url))
}

async fn install_soop_grid_plugin(
    client: &reqwest::Client,
    tools_dir: &Path,
) -> CoreResult<Option<String>> {
    let json = fetch_json_with_fallback(client, SOOP_GRID_RELEASE_APIS).await?;
    let Some((tag, url)) = select_soop_grid_asset(&json) else {
        return Err(CoreError::Network(
            "no soop_grid.py asset found in soop-grid-streamlink latest release".to_string(),
        ));
    };
    let plugins_dir = tools_dir.join("plugins");
    fs::create_dir_all(&plugins_dir)?;
    let tmp_path = plugins_dir.join("soop_grid.py.download");
    let final_path = plugins_dir.join("soop_grid.py");
    download_to_file(client, &url, &tmp_path).await?;
    if final_path.exists() {
        let _ = fs::remove_file(&final_path);
    }
    fs::rename(&tmp_path, &final_path)?;
    Ok(tag)
}

pub async fn update_streamlink(
    streamlink_path: &str,
    tools_dir: &Path,
) -> CoreResult<(EngineUpdateResult, PathBuf)> {
    let prev = if !streamlink_path.trim().is_empty()
        && !is_windows_installer_binary(Path::new(streamlink_path))
    {
        probe_version(streamlink_path, "--version").await.version
    } else {
        None
    };

    let client = build_http_client(300)?;
    let json = fetch_json_with_fallback(&client, STREAMLINK_RELEASE_APIS).await?;
    let Some((tag, url)) = select_streamlink_asset(&json) else {
        return Err(CoreError::Network(
            "no portable Windows x86_64 .zip asset found in streamlink/windows-builds".to_string(),
        ));
    };

    let tmp_dir = tempfile::tempdir()?;
    let zip_path = tmp_dir.path().join("streamlink.zip");
    let extract_dir = tmp_dir.path().join("extracted");
    download_to_file(&client, &url, &zip_path).await?;
    extract_zip_archive(&zip_path, &extract_dir).await?;

    let exe_in_extract = find_file_recursive(&extract_dir, "streamlink.exe").ok_or_else(|| {
        CoreError::Process("streamlink zip 내부에서 streamlink.exe를 찾을 수 없습니다.".to_string())
    })?;

    let exe_parent = exe_in_extract.parent().ok_or_else(|| {
        CoreError::Process("streamlink.exe 상위 폴더를 확인할 수 없습니다.".to_string())
    })?;
    let is_in_bin = exe_parent
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.eq_ignore_ascii_case("bin"))
        .unwrap_or(false);
    let portable_root = if is_in_bin {
        exe_parent.parent().unwrap_or(exe_parent)
    } else {
        exe_parent
    };

    let target_root = tools_dir.join("streamlink");
    replace_directory_atomically(portable_root, &target_root)?;

    let final_exe = if is_in_bin {
        target_root.join("bin").join("streamlink.exe")
    } else {
        target_root.join("streamlink.exe")
    };
    let final_exe_str = final_exe.to_string_lossy().to_string();
    let next = probe_version(&final_exe_str, "--version").await.version;

    // Best-effort companion install of `soop_grid.py` (AGPL-3.0) from upstream latest release.
    let plugin_note = match install_soop_grid_plugin(&client, tools_dir).await {
        Ok(ptag) => format!(" (+ soop_grid.py {})", ptag.as_deref().unwrap_or("latest")),
        Err(e) => format!(" (soop_grid.py 다운로드 생략: {e})"),
    };

    Ok((
        EngineUpdateResult {
            name: "streamlink".to_string(),
            updated: true,
            previous_version: prev,
            latest_version: next.clone().or(tag),
            channel: None,
            download_url: Some(url),
            message: format!(
                "streamlink 포터블 다운로드/업데이트 완료: {}{plugin_note}",
                next.as_deref().unwrap_or("installed")
            ),
        },
        final_exe,
    ))
}

pub async fn download_ffmpeg(
    ffmpeg_path: &str,
    ffprobe_path: &str,
    tools_dir: &Path,
) -> CoreResult<(EngineUpdateResult, PathBuf, PathBuf)> {
    let prev = if Path::new(ffmpeg_path).is_file() {
        probe_version(ffmpeg_path, "-version").await.version
    } else if Path::new(ffprobe_path).is_file() {
        probe_version(ffprobe_path, "-version").await.version
    } else {
        None
    };

    let client = build_http_client(600)?;
    let json = fetch_json_with_fallback(&client, FFMPEG_RELEASE_APIS).await?;
    let Some((tag, url)) = select_ffmpeg_asset(&json) else {
        return Err(CoreError::Network(
            "no win64 GPL static .zip asset found in FFmpeg-Builds releases".to_string(),
        ));
    };

    let tmp_dir = tempfile::tempdir()?;
    let zip_path = tmp_dir.path().join("ffmpeg.zip");
    let extract_dir = tmp_dir.path().join("extracted");
    download_to_file(&client, &url, &zip_path).await?;
    extract_zip_archive(&zip_path, &extract_dir).await?;

    let found_ffmpeg = find_file_recursive(&extract_dir, "ffmpeg.exe").ok_or_else(|| {
        CoreError::Process("FFmpeg zip 내부에서 ffmpeg.exe를 찾을 수 없습니다.".to_string())
    })?;
    let found_ffprobe = find_file_recursive(&extract_dir, "ffprobe.exe").ok_or_else(|| {
        CoreError::Process("FFmpeg zip 내부에서 ffprobe.exe를 찾을 수 없습니다.".to_string())
    })?;

    fs::create_dir_all(tools_dir)?;
    let ffmpeg_dest = tools_dir.join("ffmpeg.exe");
    let ffprobe_dest = tools_dir.join("ffprobe.exe");
    atomic_replace_file(&found_ffmpeg, &ffmpeg_dest)?;
    atomic_replace_file(&found_ffprobe, &ffprobe_dest)?;

    let ffmpeg_dest_str = ffmpeg_dest.to_string_lossy().to_string();
    let ffprobe_dest_str = ffprobe_dest.to_string_lossy().to_string();
    let (ff_probe, fp_probe) = tokio::join!(
        probe_version(&ffmpeg_dest_str, "-version"),
        probe_version(&ffprobe_dest_str, "-version"),
    );
    let next = ff_probe.version.or(fp_probe.version);

    Ok((
        EngineUpdateResult {
            name: "ffmpeg / ffprobe".to_string(),
            updated: true,
            previous_version: prev,
            latest_version: next.clone().or(tag),
            channel: None,
            download_url: Some(url),
            message: format!(
                "ffmpeg / ffprobe 다운로드 완료: {}",
                next.as_deref().unwrap_or("installed")
            ),
        },
        ffmpeg_dest,
        ffprobe_dest,
    ))
}

// ── Flumebox App Portable Self-Updater (Option A: GitHub Releases + SHA-256) ──

const FLUMEBOX_RELEASE_API: &str =
    "https://api.github.com/repos/sanding3817/flumebox/releases/latest";

/// Parses a semantic version string (e.g. `"v0.7.2"` or `"0.7.1-beta.1"`) into numeric parts.
fn parse_semver_parts(raw: &str) -> Vec<u64> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next().unwrap_or(trimmed);
    core.split('.')
        .filter_map(|p| p.trim().parse::<u64>().ok())
        .collect()
}

/// Returns `true` when `latest` is strictly newer than `current`.
pub fn is_newer_semver(current: &str, latest: &str) -> bool {
    let c = parse_semver_parts(current);
    let l = parse_semver_parts(latest);
    if c.is_empty() || l.is_empty() {
        return false;
    }
    let max_len = c.len().max(l.len());
    for i in 0..max_len {
        let cv = c.get(i).copied().unwrap_or(0);
        let lv = l.get(i).copied().unwrap_or(0);
        if lv > cv {
            return true;
        }
        if lv < cv {
            return false;
        }
    }
    false
}

/// Extracts `(asset_name, download_url, size_bytes, digest_sha256, checksums_url)` for the
/// portable Windows ZIP from a GitHub Releases API JSON payload.
pub fn select_flumebox_portable_asset(
    json: &Value,
) -> Option<(String, String, Option<u64>, Option<String>, Option<String>)> {
    let assets = json.get("assets")?.as_array()?;
    let mut chosen: Option<(String, String, Option<u64>, Option<String>)> = None;
    let mut checksums_url: Option<String> = None;

    for asset in assets {
        let name = asset.get("name").and_then(|v| v.as_str())?.trim();
        let lower = name.to_ascii_lowercase();
        let url = asset
            .get("browser_download_url")
            .and_then(|v| v.as_str())?
            .trim();
        if url.is_empty() {
            continue;
        }
        if matches!(
            lower.as_str(),
            "sha256sums.txt" | "sha256sums" | "checksums.txt"
        ) {
            checksums_url = Some(url.to_string());
            continue;
        }
        if lower.ends_with(".zip") && lower.contains("portable") {
            let size = asset.get("size").and_then(|v| v.as_u64());
            let digest = asset
                .get("digest")
                .and_then(|v| v.as_str())
                .and_then(|d| {
                    let s = d.trim();
                    let hex = s
                        .strip_prefix("sha256:")
                        .or_else(|| s.strip_prefix("SHA256:"))
                        .unwrap_or("");
                    if hex.len() == 64 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
                        Some(hex.to_ascii_lowercase())
                    } else {
                        None
                    }
                });
            let is_flumebox = lower.contains("flumebox");
            if chosen.is_none() || is_flumebox {
                chosen = Some((name.to_string(), url.to_string(), size, digest));
            }
        }
    }

    let (name, url, size, digest) = chosen?;
    Some((name, url, size, digest, checksums_url))
}

/// Parses standard `sha256sum` output to locate the hex digest for `target_filename`.
pub fn parse_sha256_sums(content: &str, target_filename: &str) -> Option<String> {
    let target_lower = target_filename.trim().to_ascii_lowercase();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let hash = parts.next()?;
        let fname = parts.next()?;
        let clean_name = fname.trim_start_matches('*').to_ascii_lowercase();
        if hash.len() == 64
            && hash.chars().all(|c| c.is_ascii_hexdigit())
            && (clean_name == target_lower || clean_name.ends_with(&format!("/{target_lower}")))
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

/// Computes the lowercase hexadecimal SHA-256 digest of a file on disk.
pub fn compute_file_sha256(path: &Path) -> CoreResult<String> {
    use std::io::Read;
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
}

/// Returns `true` when the executable lives inside a Cargo `target/debug` or `target/release`
/// directory so self-update never overwrites developer build artifacts.
pub fn is_dev_target_dir(exe_dir: &Path) -> bool {
    let Some(last) = exe_dir.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let Some(parent) = exe_dir.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str())
    else {
        return false;
    };
    parent.eq_ignore_ascii_case("target")
        && (last.eq_ignore_ascii_case("debug") || last.eq_ignore_ascii_case("release"))
}

/// Checks GitHub Releases (`sanding3817/flumebox`) for a newer portable release.
pub async fn check_app_update(current_version: &str) -> CoreResult<AppUpdateInfo> {
    let client = build_http_client(20)?;
    let json = fetch_json_with_fallback(&client, &[FLUMEBOX_RELEASE_API]).await?;
    let checked_at = chrono::Utc::now().to_rfc3339();

    let tag_raw = json
        .get("tag_name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let latest_version = tag_raw
        .as_deref()
        .map(|s| s.trim_start_matches(['v', 'V']).to_string());
    let release_url = json
        .get("html_url")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let release_notes = json
        .get("body")
        .and_then(|v| v.as_str())
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| {
            let mut chars = s.chars();
            let clipped: String = chars.by_ref().take(1500).collect();
            if chars.next().is_some() {
                format!("{clipped}…")
            } else {
                clipped
            }
        });

    let update_available = latest_version
        .as_deref()
        .map(|lv| is_newer_semver(current_version, lv))
        .unwrap_or(false);

    let asset_info = select_flumebox_portable_asset(&json);
    let (asset_name, download_url, asset_size_bytes, mut sha256, checksums_url) = match asset_info {
        Some((n, u, sz, dg, csum)) => (Some(n), Some(u), sz, dg, csum),
        None => (None, None, None, None, None),
    };

    if sha256.is_none() && update_available {
        if let (Some(csum_url), Some(name)) = (checksums_url.as_deref(), asset_name.as_deref()) {
            if let Ok(resp) = client.get(csum_url).send().await {
                if resp.status().is_success() {
                    if let Ok(text) = resp.text().await {
                        sha256 = parse_sha256_sums(&text, name);
                    }
                }
            }
        }
    }

    let message = match (update_available, latest_version.as_deref()) {
        (true, Some(lv)) if download_url.is_some() => {
            format!("새 버전 v{lv}를 사용할 수 있습니다 (현재 v{current_version}).")
        }
        (true, Some(lv)) => {
            format!("새 버전 v{lv}가 출시되었지만 포터블 ZIP 파일을 찾지 못했습니다.")
        }
        (false, Some(lv)) => format!("최신 버전(v{lv})을 사용 중입니다."),
        _ => "릴리즈 버전 정보를 확인하지 못했습니다.".to_string(),
    };

    Ok(AppUpdateInfo {
        current_version: current_version.to_string(),
        latest_version,
        update_available,
        release_url,
        release_notes,
        asset_name,
        download_url,
        asset_size_bytes,
        sha256,
        checked_at,
        message,
    })
}

/// Stages a verified portable update into a temp directory and returns the helper script path
/// to launch just before exiting the running process. Never touches `app_data/`, `Tools/`,
/// or `downloads/`.
pub async fn download_and_stage_app_update(
    current_version: &str,
    current_exe_path: &Path,
) -> CoreResult<(AppUpdateApplyResult, PathBuf)> {
    let exe_dir = current_exe_path
        .parent()
        .ok_or_else(|| CoreError::Config("현재 실행 파일 폴더를 확인할 수 없습니다.".to_string()))?;
    if is_dev_target_dir(exe_dir) {
        return Err(CoreError::Validation(
            "개발 빌드(target/debug·release)에서는 앱 자동 교체를 실행할 수 없습니다. 포터블 실행 파일에서 실행하세요."
                .to_string(),
        ));
    }

    let info = check_app_update(current_version).await?;
    if !info.update_available {
        return Err(CoreError::Validation(info.message));
    }
    let target_version = info
        .latest_version
        .clone()
        .unwrap_or_else(|| "latest".to_string());
    let download_url = info.download_url.clone().ok_or_else(|| {
        CoreError::Network("최신 릴리즈에서 포터블 ZIP 다운로드 URL을 찾을 수 없습니다.".to_string())
    })?;

    let stage_root = std::env::temp_dir().join(format!(
        "flumebox-update-{}-{}",
        target_version.replace(['/', '\\', ' '], "_"),
        std::process::id()
    ));
    if stage_root.exists() {
        let _ = fs::remove_dir_all(&stage_root);
    }
    fs::create_dir_all(&stage_root)?;

    let zip_path = stage_root.join("package.zip");
    let extract_dir = stage_root.join("extracted");

    let client = build_http_client(300)?;
    if let Err(err) = download_to_file(&client, &download_url, &zip_path).await {
        let _ = fs::remove_dir_all(&stage_root);
        return Err(err);
    }

    let mut sha256_verified = false;
    if let Some(expected_hash) = info.sha256.as_deref() {
        let actual = compute_file_sha256(&zip_path)?;
        if !actual.eq_ignore_ascii_case(expected_hash) {
            let _ = fs::remove_dir_all(&stage_root);
            return Err(CoreError::Network(format!(
                "업데이트 파일 SHA-256 검증 실패 (기대: {expected_hash}, 실제: {actual})"
            )));
        }
        sha256_verified = true;
    }

    if let Err(err) = extract_zip_archive(&zip_path, &extract_dir).await {
        let _ = fs::remove_dir_all(&stage_root);
        return Err(err);
    }

    let new_exe = find_file_recursive(&extract_dir, "flumebox.exe")
        .or_else(|| find_file_recursive(&extract_dir, "media-crawler-gui.exe"))
        .ok_or_else(|| {
            let _ = fs::remove_dir_all(&stage_root);
            CoreError::Process("업데이트 ZIP 내부에서 실행 파일(flumebox.exe)을 찾을 수 없습니다.".to_string())
        })?;
    let payload_root = new_exe.parent().unwrap_or(&extract_dir).to_path_buf();

    // Belt-and-suspenders: strip any user-data directories inside staging payload so they can never overwrite local state.
    for protected in ["app_data", "Tools", "downloads"] {
        let p = payload_root.join(protected);
        if p.exists() {
            let _ = fs::remove_dir_all(&p);
        }
    }

    let exe_name = current_exe_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("flumebox.exe");
    let pid = std::process::id();
    let esc = |p: &Path| p.to_string_lossy().replace('\'', "''");
    let esc_str = |s: &str| s.replace('\'', "''");

    let script_path = stage_root.join("apply_update.ps1");
    let script_body = format!(
        r#"$ErrorActionPreference = 'Stop'
$targetPid = {pid}
$payloadRoot = '{payload}'
$targetDir = '{target}'
$targetExeName = '{exe_name}'
$newExeName = '{new_exe_name}'
$stageRoot = '{stage_root}'

# Wait up to 30s for running app to exit cleanly
for ($i = 0; $i -lt 60; $i++) {{
    if (-not (Get-Process -Id $targetPid -ErrorAction SilentlyContinue)) {{ break }}
    Start-Sleep -Milliseconds 500
}}
Start-Sleep -Milliseconds 300

# Copy allowlisted app files only (never app_data, Tools, or downloads)
$srcExe = Join-Path $payloadRoot $newExeName
$dstExe = Join-Path $targetDir $targetExeName
for ($attempt = 0; $attempt -lt 12; $attempt++) {{
    try {{
        Copy-Item -LiteralPath $srcExe -Destination $dstExe -Force
        break
    }} catch {{
        if ($attempt -eq 11) {{ throw }}
        Start-Sleep -Milliseconds 500
    }}
}}

foreach ($dirName in @('lang', 'docs', 'examples', 'browser-extension')) {{
    $srcD = Join-Path $payloadRoot $dirName
    $dstD = Join-Path $targetDir $dirName
    if (Test-Path -LiteralPath $srcD) {{
        Copy-Item -LiteralPath $srcD -Destination $targetDir -Recurse -Force
    }}
}}
foreach ($fileName in @('media-crawler-cli.exe', 'media-crawler-mcp.exe', 'LICENSE', 'README.md', 'README.ko.md')) {{
    $srcF = Join-Path $payloadRoot $fileName
    if (Test-Path -LiteralPath $srcF) {{
        Copy-Item -LiteralPath $srcF -Destination (Join-Path $targetDir $fileName) -Force
    }}
}}

Start-Process -FilePath $dstExe -WorkingDirectory $targetDir
Start-Sleep -Milliseconds 600
Remove-Item -LiteralPath $stageRoot -Recurse -Force -ErrorAction SilentlyContinue
"#,
        pid = pid,
        payload = esc(&payload_root),
        target = esc(exe_dir),
        exe_name = esc_str(exe_name),
        new_exe_name = esc_str(
            new_exe
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("flumebox.exe")
        ),
        stage_root = esc(&stage_root),
    );
    fs::write(&script_path, script_body.as_bytes())?;

    let verify_note = if sha256_verified {
        " (SHA-256 검증 완료)"
    } else {
        ""
    };
    Ok((
        AppUpdateApplyResult {
            applied: true,
            target_version: target_version.clone(),
            sha256_verified,
            requires_restart: true,
            message: format!("v{target_version} 업데이트 준비 완료{verify_note}. 앱을 재시작해 적용합니다."),
        },
        script_path,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn semver_comparison_and_flumebox_asset_selection() {
        assert!(is_newer_semver("0.7.1", "0.7.2"));
        assert!(is_newer_semver("v0.7.1", "v0.8.0"));
        assert!(is_newer_semver("0.7.1", "1.0.0"));
        assert!(!is_newer_semver("0.7.1", "0.7.1"));
        assert!(!is_newer_semver("0.7.2", "0.7.1"));

        let sha = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let payload = json!({
            "tag_name": "v0.7.2",
            "assets": [
                {
                    "name": "SHA256SUMS.txt",
                    "browser_download_url": "https://github.com/sanding3817/flumebox/releases/download/v0.7.2/SHA256SUMS.txt"
                },
                {
                    "name": "flumebox-v0.7.2-portable.zip",
                    "size": 7654321,
                    "digest": format!("sha256:{sha}"),
                    "browser_download_url": "https://github.com/sanding3817/flumebox/releases/download/v0.7.2/flumebox-v0.7.2-portable.zip"
                }
            ]
        });
        let (name, url, size, digest, csum) = select_flumebox_portable_asset(&payload).unwrap();
        assert_eq!(name, "flumebox-v0.7.2-portable.zip");
        assert!(url.ends_with("flumebox-v0.7.2-portable.zip"));
        assert_eq!(size, Some(7654321));
        assert_eq!(digest.as_deref(), Some(sha));
        assert!(csum.unwrap().ends_with("SHA256SUMS.txt"));

        let sums = format!("{sha}  flumebox-v0.7.2-portable.zip\n");
        assert_eq!(
            parse_sha256_sums(&sums, "flumebox-v0.7.2-portable.zip").as_deref(),
            Some(sha)
        );
        assert!(is_dev_target_dir(Path::new(r"C:\repo\target\debug")));
        assert!(is_dev_target_dir(Path::new(r"C:\repo\target\release")));
        assert!(!is_dev_target_dir(Path::new(r"C:\Tools\Flumebox")));
    }

    #[test]
    fn infers_gallery_dl_channel() {
        assert_eq!(infer_gallery_dl_channel_from_version("1.29.0"), "stable");
        assert_eq!(infer_gallery_dl_channel_from_version("1.29.0-dev"), "nightly");
        assert_eq!(
            infer_gallery_dl_channel_from_version("1.30.1-dev+abc123"),
            "nightly"
        );
        assert_eq!(
            infer_gallery_dl_channel_from_version("1.32.23:2026.12.23"),
            "nightly"
        );
    }

    #[test]
    fn selects_gallery_dl_codeberg_stable_asset() {
        let payload = json!({
            "tag_name": "v1.29.0",
            "assets": [
                {
                    "name": "gallery-dl_x86.exe",
                    "browser_download_url": "https://codeberg.org/mikf/gallery-dl/releases/download/v1.29.0/gallery-dl_x86.exe"
                },
                {
                    "name": "gallery-dl.exe",
                    "browser_download_url": "https://codeberg.org/mikf/gallery-dl/releases/download/v1.29.0/gallery-dl.exe"
                }
            ]
        });
        let (tag, url) =
            select_gallery_dl_asset(&payload, GalleryDlUpdateChannel::Stable).unwrap();
        assert_eq!(tag.as_deref(), Some("1.29.0"));
        assert!(url.ends_with("/gallery-dl.exe"));
    }

    #[test]
    fn selects_gallery_dl_github_nightly_asset_skipping_drafts_and_x86() {
        let payload = json!([
            {
                "draft": true,
                "tag_name": "2026.12.24",
                "assets": [
                    {
                        "name": "gallery-dl_windows.exe",
                        "browser_download_url": "https://example.com/draft.exe"
                    }
                ]
            },
            {
                "draft": false,
                "tag_name": "2026.12.23",
                "assets": [
                    {
                        "name": "gallery-dl_windows_x86.exe",
                        "browser_download_url": "https://github.com/gdl-org/builds/releases/download/2026.12.23/gallery-dl_windows_x86.exe"
                    },
                    {
                        "name": "gallery-dl_windows.exe",
                        "browser_download_url": "https://github.com/gdl-org/builds/releases/download/2026.12.23/gallery-dl_windows.exe"
                    }
                ]
            }
        ]);
        let (tag, url) =
            select_gallery_dl_asset(&payload, GalleryDlUpdateChannel::Nightly).unwrap();
        assert_eq!(tag.as_deref(), Some("2026.12.23"));
        assert!(url.ends_with("/gallery-dl_windows.exe"));
    }

    #[test]
    fn selects_deno_windows_msvc_zip() {
        let payload = json!({
            "tag_name": "v2.2.0",
            "assets": [
                {
                    "name": "deno-aarch64-pc-windows-msvc.zip",
                    "browser_download_url": "https://github.com/denoland/deno/releases/download/v2.2.0/deno-aarch64-pc-windows-msvc.zip"
                },
                {
                    "name": "deno-x86_64-pc-windows-msvc.zip",
                    "browser_download_url": "https://github.com/denoland/deno/releases/download/v2.2.0/deno-x86_64-pc-windows-msvc.zip"
                }
            ]
        });
        let (tag, url) = select_deno_asset(&payload).unwrap();
        assert_eq!(tag.as_deref(), Some("2.2.0"));
        assert!(url.ends_with("/deno-x86_64-pc-windows-msvc.zip"));
    }

    #[test]
    fn selects_soop_grid_py_asset() {
        let payload = json!({
            "tag_name": "v0.1.0",
            "assets": [
                {
                    "name": "SHA256SUMS",
                    "browser_download_url": "https://github.com/dltkddnr04/soop-grid-streamlink/releases/download/v0.1.0/SHA256SUMS"
                },
                {
                    "name": "soop_grid.py",
                    "browser_download_url": "https://github.com/dltkddnr04/soop-grid-streamlink/releases/download/v0.1.0/soop_grid.py"
                }
            ]
        });
        let (tag, url) = select_soop_grid_asset(&payload).unwrap();
        assert_eq!(tag.as_deref(), Some("v0.1.0"));
        assert!(url.ends_with("/soop_grid.py"));
    }

    #[test]
    fn selects_streamlink_portable_zip_and_ignores_nsis_installer() {
        let payload = json!({
            "tag_name": "8.6.3-1",
            "assets": [
                {
                    "name": "streamlink-8.6.3-1-py315-x86_64.exe",
                    "browser_download_url": "https://github.com/streamlink/windows-builds/releases/download/8.6.3-1/streamlink-8.6.3-1-py315-x86_64.exe"
                },
                {
                    "name": "streamlink-8.6.3-1-py315-x86_64.zip",
                    "browser_download_url": "https://github.com/streamlink/windows-builds/releases/download/8.6.3-1/streamlink-8.6.3-1-py315-x86_64.zip"
                },
                {
                    "name": "streamlink-8.6.3-1-py315-x86_64.zip.asc",
                    "browser_download_url": "https://github.com/streamlink/windows-builds/releases/download/8.6.3-1/streamlink-8.6.3-1-py315-x86_64.zip.asc"
                }
            ]
        });
        let (tag, url) = select_streamlink_asset(&payload).unwrap();
        assert_eq!(tag.as_deref(), Some("8.6.3-1"));
        assert!(url.ends_with("/streamlink-8.6.3-1-py315-x86_64.zip"));
    }

    #[test]
    fn selects_ffmpeg_static_win64_gpl_zip() {
        let payload = json!({
            "tag_name": "latest",
            "assets": [
                {
                    "name": "ffmpeg-master-latest-win64-gpl-shared.zip",
                    "browser_download_url": "https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl-shared.zip"
                },
                {
                    "name": "ffmpeg-master-latest-win64-lgpl.zip",
                    "browser_download_url": "https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-lgpl.zip"
                },
                {
                    "name": "ffmpeg-master-latest-win64-gpl.zip",
                    "browser_download_url": "https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip"
                }
            ]
        });
        let (tag, url) = select_ffmpeg_asset(&payload).unwrap();
        assert_eq!(tag.as_deref(), Some("latest"));
        assert!(url.ends_with("/ffmpeg-master-latest-win64-gpl.zip"));
    }

    #[tokio::test]
    async fn check_all_engines_merges_ffmpeg_and_ffprobe() {
        let binaries = BinaryPaths {
            yt_dlp: "nonexistent_ytdlp_12345.exe".to_string(),
            gallery_dl: "nonexistent_gallerydl_12345.exe".to_string(),
            ffmpeg: "nonexistent_ffmpeg_12345.exe".to_string(),
            ffprobe: "nonexistent_ffprobe_12345.exe".to_string(),
            streamlink: String::new(),
        };
        let list = check_all_engines(&binaries).await;
        let names: Vec<&str> = list.iter().map(|e| e.name.as_str()).collect();
        assert!(names.contains(&"ffmpeg / ffprobe"));
        assert!(!names.contains(&"ffmpeg"));
        assert!(!names.contains(&"ffprobe"));
        let ff = list.iter().find(|e| e.name == "ffmpeg / ffprobe").unwrap();
        assert!(!ff.available);
        assert_eq!(
            ff.error.as_deref(),
            Some("ffmpeg.exe / ffprobe.exe 미설치")
        );
    }
}
