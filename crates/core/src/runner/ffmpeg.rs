use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::sync::watch;

use crate::error::{CoreError, CoreResult};
use crate::process::{
    format_command_line, read_lossy_lines, read_lossy_to_string, spawn_managed_command,
    GracefulStopKind,
};
use crate::protocol::{CoreEventPayload, FfmpegPreset};
use crate::runner::{ControlSignal, EventCallback};

const VIDEO_ONLY_EXTS: &[&str] = &["mp4", "mkv", "webm", "mov", "m4v", "ts"];
const AUDIO_ONLY_EXTS: &[&str] = &["mp3", "m4a", "aac", "opus", "flac", "wav", "ogg"];
const IMAGE_EXTS: &[&str] = &["jpg", "jpeg", "png", "webp", "gif", "avif", "bmp", "tiff"];
const MP4_FASTSTART_EXTS: &[&str] = &["mp4", "m4v", "mov", "m4a", "ts"];

pub fn is_video_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| VIDEO_ONLY_EXTS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

pub fn is_image_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| IMAGE_EXTS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

pub fn is_mp4_faststart_compatible(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| MP4_FASTSTART_EXTS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

#[derive(Debug, Default, Clone)]
pub struct FfmpegProgressState {
    pub out_time_secs: Option<f64>,
    pub speed_x: Option<f64>,
    pub finished: bool,
}

impl FfmpegProgressState {
    pub fn feed_line(&mut self, line: &str) -> bool {
        let trimmed = line.trim();
        let (k, v) = match trimmed.split_once('=') {
            Some(pair) => pair,
            None => return false,
        };
        match k {
            "out_time_us" | "out_time_ms" => {
                if let Ok(us) = v.trim().parse::<f64>() {
                    if us >= 0.0 {
                        self.out_time_secs = Some(us / 1_000_000.0);
                    }
                }
                false
            }
            "speed" => {
                let s = v.trim().trim_end_matches('x');
                if let Ok(val) = s.parse::<f64>() {
                    if val.is_finite() && val >= 0.0 {
                        self.speed_x = Some(val);
                    }
                }
                false
            }
            "progress" => {
                self.finished = v.trim() == "end";
                true
            }
            _ => false,
        }
    }

    pub fn compute_metrics(&self, total_duration_secs: Option<f64>) -> (Option<f64>, Option<u64>) {
        if self.finished {
            return (Some(100.0), Some(0));
        }
        let (Some(out), Some(total)) = (self.out_time_secs, total_duration_secs) else {
            return (None, None);
        };
        if total <= 0.0 {
            return (None, None);
        }
        let pct = ((out / total) * 100.0).clamp(0.0, 100.0);
        let eta = match self.speed_x {
            Some(sx) if sx > 0.01 => Some(((total - out).max(0.0) / sx) as u64),
            _ => None,
        };
        (Some(pct), eta)
    }
}

pub fn is_av_media_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            let lower = e.to_ascii_lowercase();
            VIDEO_ONLY_EXTS.contains(&lower.as_str()) || AUDIO_ONLY_EXTS.contains(&lower.as_str())
        })
        .unwrap_or(false)
}

pub fn resolve_output_path(input: &Path, preset: FfmpegPreset, suffix: &str) -> PathBuf {
    let parent = input.parent().unwrap_or_else(|| Path::new("."));
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("output");
    let orig_ext = input
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("mp4");

    let target_ext = match preset {
        FfmpegPreset::Mp4Faststart => "mp4",
        FfmpegPreset::RemuxMkv => "mkv",
        FfmpegPreset::ExtractAudioMp3 => "mp3",
        FfmpegPreset::Custom | FfmpegPreset::None => orig_ext,
    };

    // Avoid duplicating suffix if the downloader already appended it
    let final_stem = if !suffix.is_empty() && !stem.ends_with(suffix) {
        format!("{stem}{suffix}")
    } else {
        stem.to_string()
    };

    parent.join(format!("{final_stem}.{target_ext}"))
}

pub async fn probe_duration_secs(ffprobe_path: &str, input: &Path) -> Option<f64> {
    if ffprobe_path.trim().is_empty() || !input.is_file() {
        return None;
    }
    let args = vec![
        "-v".to_string(),
        "error".to_string(),
        "-show_entries".to_string(),
        "format=duration".to_string(),
        "-of".to_string(),
        "default=noprint_wrappers=1:nokey=1".to_string(),
        input.to_string_lossy().to_string(),
    ];
    let mut proc = spawn_managed_command(ffprobe_path, &args, None, &[], false).ok()?;
    let stdout = proc.stdout.take()?;
    let out = read_lossy_to_string(stdout).await;
    let first = out.lines().next()?;
    let _ = tokio::time::timeout(Duration::from_secs(10), proc.child.wait()).await;
    first.trim().parse::<f64>().ok().filter(|v| *v > 0.0 && v.is_finite())
}

#[derive(Debug, Clone, PartialEq)]
pub struct MediaContainerInfo {
    pub format_name: String,
    pub start_time: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiveNormalizationPlan {
    pub target_ext: &'static str,
    pub use_faststart: bool,
}

/// Probes actual container format and start PTS offset (`start_time`) via `ffprobe`.
pub async fn probe_container_info(
    ffprobe_path: &str,
    input: &Path,
) -> Option<MediaContainerInfo> {
    if ffprobe_path.trim().is_empty() || !input.is_file() {
        return None;
    }
    let args = vec![
        "-v".to_string(),
        "error".to_string(),
        "-show_entries".to_string(),
        "format=format_name,start_time".to_string(),
        "-of".to_string(),
        "default=noprint_wrappers=1:nokey=0".to_string(),
        input.to_string_lossy().to_string(),
    ];
    let mut proc = spawn_managed_command(ffprobe_path, &args, None, &[], false).ok()?;
    let stdout = proc.stdout.take()?;
    let out = read_lossy_to_string(stdout).await;
    let _ = tokio::time::timeout(Duration::from_secs(10), proc.child.wait()).await;

    let mut format_name = String::new();
    let mut start_time = None;
    for line in out.lines() {
        if let Some((k, v)) = line.trim().split_once('=') {
            match k.trim() {
                "format_name" => format_name = v.trim().to_ascii_lowercase(),
                "start_time" => {
                    start_time = v
                        .trim()
                        .parse::<f64>()
                        .ok()
                        .filter(|n| n.is_finite());
                }
                _ => {}
            }
        }
    }
    if format_name.is_empty() {
        return None;
    }
    Some(MediaContainerInfo {
        format_name,
        start_time,
    })
}

/// Decides whether a raw Streamlink `.ts` recording needs lossless timestamp/container
/// normalization (e.g. Chzzk / LL-HLS CMAF fMP4 wrapped in `.ts` with `start_time > 1s`).
pub fn decide_live_normalization(
    input: &Path,
    info: &MediaContainerInfo,
) -> Option<LiveNormalizationPlan> {
    let ext = input
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let is_fmp4 = info.format_name.contains("mp4") || info.format_name.contains("mov");
    let has_pts_offset = info.start_time.is_some_and(|s| s.abs() > 1.0);

    if is_fmp4 && (ext == "ts" || has_pts_offset) {
        Some(LiveNormalizationPlan {
            target_ext: "mp4",
            use_faststart: true,
        })
    } else if has_pts_offset {
        Some(LiveNormalizationPlan {
            target_ext: "ts",
            use_faststart: false,
        })
    } else {
        None
    }
}

/// Performs 100% lossless (`-c copy`) timestamp reset (`-avoid_negative_ts make_zero`)
/// and container alignment on raw Streamlink live captures even when `FfmpegPreset::None`
/// is selected, preventing black-screen playback caused by non-zero live broadcast PTS.
pub async fn normalize_live_recording(
    ffmpeg_path: &str,
    ffprobe_path: &str,
    input: &Path,
    emit: EventCallback,
) -> CoreResult<Option<PathBuf>> {
    if ffmpeg_path.trim().is_empty() || !input.is_file() {
        return Ok(None);
    }
    let Some(info) = probe_container_info(ffprobe_path, input).await else {
        return Ok(None);
    };
    let Some(plan) = decide_live_normalization(input, &info) else {
        return Ok(None);
    };

    let parent = input.parent().unwrap_or_else(|| Path::new("."));
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("live");
    let final_path = parent.join(format!("{stem}.{}", plan.target_ext));
    let same_path = final_path == input;
    let temp_output = if same_path {
        parent.join(format!("{stem}.cd_norm.{}", plan.target_ext))
    } else {
        final_path.clone()
    };

    let mut args = vec![
        "-y".to_string(),
        "-hide_banner".to_string(),
        "-loglevel".to_string(),
        "error".to_string(),
        "-i".to_string(),
        input.to_string_lossy().to_string(),
        "-c".to_string(),
        "copy".to_string(),
        "-avoid_negative_ts".to_string(),
        "make_zero".to_string(),
    ];
    if plan.use_faststart {
        args.extend(["-movflags".to_string(), "+faststart".to_string()]);
    } else if plan.target_ext == "ts" {
        args.extend(["-f".to_string(), "mpegts".to_string()]);
    }
    args.push(temp_output.to_string_lossy().to_string());

    emit(CoreEventPayload::Log {
        stream: "system".to_string(),
        line: format!(
            "Live timestamp/container lossless normalize (format={}, start={:.1}s -> 0.0s, .{})",
            info.format_name,
            info.start_time.unwrap_or(0.0),
            plan.target_ext
        ),
    });

    let mut proc = match spawn_managed_command(ffmpeg_path, &args, None, &[], false) {
        Ok(p) => p,
        Err(e) => {
            emit(CoreEventPayload::Log {
                stream: "system".to_string(),
                line: format!("Live normalize skipped (ffmpeg unavailable): {e}"),
            });
            return Ok(None);
        }
    };
    let stderr = proc.stderr.take();
    let err_task = tokio::spawn(async move {
        match stderr {
            Some(s) => read_lossy_to_string(s).await,
            None => String::new(),
        }
    });

    let status = match tokio::time::timeout(Duration::from_secs(120), proc.child.wait()).await {
        Ok(Ok(s)) => s,
        _ => {
            proc.controller.force_kill();
            let _ = fs::remove_file(&temp_output);
            return Ok(None);
        }
    };
    let err_out = err_task.await.unwrap_or_default();

    if !status.success() || !temp_output.is_file() {
        let _ = fs::remove_file(&temp_output);
        emit(CoreEventPayload::Log {
            stream: "system".to_string(),
            line: format!(
                "Live normalize kept original file (ffmpeg exit {:?}: {})",
                status.code(),
                err_out.trim()
            ),
        });
        return Ok(None);
    }

    if same_path {
        fs::rename(&temp_output, &final_path)?;
    } else {
        let _ = fs::remove_file(input);
    }
    Ok(Some(final_path))
}

#[allow(clippy::too_many_arguments)]
pub async fn run_post_process(
    ffmpeg_path: &str,
    ffprobe_path: &str,
    input: &Path,
    preset: FfmpegPreset,
    custom_args: &[String],
    suffix: &str,
    mut control_rx: watch::Receiver<ControlSignal>,
    emit: EventCallback,
) -> CoreResult<Option<PathBuf>> {
    if preset == FfmpegPreset::None || !input.is_file() {
        return Ok(None);
    }
    // Mixed-media guard: image files (.jpg, .png, .webp, .gif, ...) are always skipped cleanly
    // for video/audio presets without errors.
    if is_image_file(input) && preset != FfmpegPreset::Custom {
        return Ok(None);
    }
    match preset {
        FfmpegPreset::Mp4Faststart => {
            if !is_mp4_faststart_compatible(input) {
                emit(CoreEventPayload::Log {
                    stream: "system".to_string(),
                    line: format!(
                        "mp4_faststart skipped for non-MP4 container (kept original): {}",
                        input.display()
                    ),
                });
                return Ok(None);
            }
        }
        FfmpegPreset::RemuxMkv => {
            if !is_video_file(input) {
                return Ok(None);
            }
        }
        FfmpegPreset::ExtractAudioMp3 => {
            if !is_av_media_file(input) {
                return Ok(None);
            }
        }
        FfmpegPreset::Custom => {
            if !is_av_media_file(input) {
                return Ok(None);
            }
        }
        FfmpegPreset::None => return Ok(None),
    }

    let final_output = resolve_output_path(input, preset, suffix);
    let same_path = final_output == input;
    let temp_output = if same_path {
        let ext = final_output
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("mp4");
        final_output.with_extension(format!("cd_tmp.{ext}"))
    } else {
        final_output.clone()
    };

    let duration = probe_duration_secs(ffprobe_path, input).await;

    let mut args = vec![
        "-y".to_string(),
        "-hide_banner".to_string(),
        "-nostats".to_string(),
        "-progress".to_string(),
        "pipe:1".to_string(),
        "-i".to_string(),
        input.to_string_lossy().to_string(),
    ];

    match preset {
        FfmpegPreset::Mp4Faststart => {
            args.extend([
                "-c".to_string(),
                "copy".to_string(),
                "-movflags".to_string(),
                "+faststart".to_string(),
                "-avoid_negative_ts".to_string(),
                "make_zero".to_string(),
            ]);
        }
        FfmpegPreset::RemuxMkv => {
            args.extend([
                "-c".to_string(),
                "copy".to_string(),
                "-avoid_negative_ts".to_string(),
                "make_zero".to_string(),
            ]);
        }
        FfmpegPreset::ExtractAudioMp3 => {
            args.extend([
                "-vn".to_string(),
                "-codec:a".to_string(),
                "libmp3lame".to_string(),
                "-q:a".to_string(),
                "2".to_string(),
            ]);
        }
        FfmpegPreset::Custom => {
            if custom_args.is_empty() {
                args.extend(["-c".to_string(), "copy".to_string()]);
            } else {
                args.extend(custom_args.iter().cloned());
            }
        }
        FfmpegPreset::None => unreachable!(),
    }

    args.push(temp_output.to_string_lossy().to_string());

    let cmd_line = format_command_line(ffmpeg_path, &args);
    emit(CoreEventPayload::Log {
        stream: "system".to_string(),
        line: format!("post-process command: {cmd_line}"),
    });
    emit(CoreEventPayload::PostProcess {
        stage: "starting".to_string(),
        preset,
        percent: Some(0.0),
        speed_x: None,
        eta_sec: None,
        current_file: input
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_string),
    });

    // Enable piped stdin so graceful_stop can send `q\n` to finalize container cleanly
    let mut proc = spawn_managed_command(ffmpeg_path, &args, None, &[], true)?;
    let stdout = proc.stdout.take();
    let stderr = proc.stderr.take();
    let controller = proc.controller.clone();

    let filename_for_evt = input
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::to_string);
    let emit_out = emit.clone();

    let out_task = tokio::spawn(async move {
        let mut state = FfmpegProgressState::default();
        if let Some(s) = stdout {
            read_lossy_lines(s, |line| {
                if state.feed_line(&line) {
                    let (percent, eta_sec) = state.compute_metrics(duration);
                    emit_out(CoreEventPayload::PostProcess {
                        stage: if state.finished {
                            "done".to_string()
                        } else {
                            "running".to_string()
                        },
                        preset,
                        percent,
                        speed_x: state.speed_x,
                        eta_sec,
                        current_file: filename_for_evt.clone(),
                    });
                }
            })
            .await;
        }
    });

    let emit_err = emit.clone();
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

    let mut cancelled = false;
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
                        // Send 'q\n' to ffmpeg so MOOV atom / container trailer is written cleanly
                        controller.send_graceful_stop(GracefulStopKind::FfmpegStdinQ).await;
                        let waited = tokio::time::timeout(Duration::from_secs(6), proc.child.wait()).await;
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
                        controller.force_kill();
                        break proc.child.wait().await.map_err(|e| CoreError::Process(e.to_string()))?;
                    }
                }
            }
        }
    };

    let _ = out_task.await;
    let last_err = err_task.await.unwrap_or_default();

    if cancelled {
        if temp_output != final_output && temp_output.exists() {
            let _ = fs::remove_file(&temp_output);
        }
        return Err(CoreError::Cancelled);
    }

    if !exit_status.success() {
        if temp_output != final_output && temp_output.exists() {
            let _ = fs::remove_file(&temp_output);
        }
        return Err(CoreError::Process(format!(
            "ffmpeg post-process failed (exit {:?}): {}",
            exit_status.code(),
            last_err
        )));
    }

    if same_path && temp_output.is_file() {
        fs::rename(&temp_output, &final_output)?;
    }

    Ok(Some(final_output))
}
