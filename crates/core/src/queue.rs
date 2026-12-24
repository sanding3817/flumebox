use chrono::Utc;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{broadcast, watch, Mutex, Notify, Semaphore};

use crate::auth::CookieStore;
use crate::error::{CoreError, CoreResult};
use crate::filename;
use crate::profile::{EffectiveJobConfig, ProfileStore};
use crate::protocol::{
    CoreEvent, CoreEventPayload, EngineKind, FfmpegPreset, JobControlAction, JobStatus,
    JobSummary, ProgressPayload, QualityPreset, RoutingSource,
};
use crate::runner::{ffmpeg, runner_for, ControlSignal, RunnerContext};
use crate::storage::Storage;

struct ActiveJobControl {
    signal_tx: watch::Sender<ControlSignal>,
    paused: bool,
    url: String,
    site_key: String,
}

struct QueuedJob {
    job_id: String,
    url: String,
    engine: EngineKind,
    config: EffectiveJobConfig,
    cookie_file: Option<PathBuf>,
    archive_file: Option<PathBuf>,
    summary: JobSummary,
    prior_saved_files: Vec<String>,
    prior_output_dir: Option<String>,
}

struct SiteLimiter {
    semaphore: Arc<Semaphore>,
    last_finished: Mutex<Option<Instant>>,
}

pub struct JobQueue {
    storage: Arc<Storage>,
    profiles: Arc<ProfileStore>,
    _cookies: Arc<CookieStore>,
    event_tx: broadcast::Sender<CoreEvent>,
    active: Arc<Mutex<HashMap<String, ActiveJobControl>>>,
    paused_jobs: Arc<Mutex<HashMap<String, QueuedJob>>>,
    site_limiters: Arc<Mutex<HashMap<String, Arc<SiteLimiter>>>>,
    global_semaphore: Arc<Mutex<(usize, Arc<Semaphore>)>>,
    shutdown_notify: Arc<Notify>,
}

impl JobQueue {
    pub fn new(
        storage: Arc<Storage>,
        profiles: Arc<ProfileStore>,
        cookies: Arc<CookieStore>,
    ) -> (Self, broadcast::Sender<CoreEvent>) {
        let (event_tx, _) = broadcast::channel(2048);
        let max_conc = profiles.get_globals().global_max_concurrency.max(1);
        let q = Self {
            storage,
            profiles,
            _cookies: cookies,
            event_tx: event_tx.clone(),
            active: Arc::new(Mutex::new(HashMap::new())),
            paused_jobs: Arc::new(Mutex::new(HashMap::new())),
            site_limiters: Arc::new(Mutex::new(HashMap::new())),
            global_semaphore: Arc::new(Mutex::new((max_conc, Arc::new(Semaphore::new(max_conc))))),
            shutdown_notify: Arc::new(Notify::new()),
        };
        (q, event_tx)
    }

    pub fn subscribe(&self) -> broadcast::Receiver<CoreEvent> {
        self.event_tx.subscribe()
    }

    fn emit_event(&self, job_id: &str, payload: CoreEventPayload) {
        let evt = CoreEvent::new(job_id, payload);
        if let CoreEventPayload::Log { stream, line } = &evt.payload {
            let _ = self.storage.append_log(job_id, &evt.timestamp, stream, line);
        }
        let _ = self.event_tx.send(evt);
    }

    pub fn log_system_warning(&self, job_id: &str, message: &str) {
        self.emit_event(
            job_id,
            CoreEventPayload::Log {
                stream: "system".to_string(),
                line: message.to_string(),
            },
        );
    }

    async fn get_global_semaphore(&self) -> Arc<Semaphore> {
        let desired = self.profiles.get_globals().global_max_concurrency.max(1);
        let mut guard = self.global_semaphore.lock().await;
        if guard.0 != desired {
            guard.0 = desired;
            guard.1 = Arc::new(Semaphore::new(desired));
        }
        guard.1.clone()
    }

    async fn get_site_limiter(&self, site_key: &str, max_conc: usize) -> Arc<SiteLimiter> {
        let mut guard = self.site_limiters.lock().await;
        if let Some(lim) = guard.get(site_key) {
            return lim.clone();
        }
        let lim = Arc::new(SiteLimiter {
            semaphore: Arc::new(Semaphore::new(max_conc.max(1))),
            last_finished: Mutex::new(None),
        });
        guard.insert(site_key.to_string(), lim.clone());
        lim
    }

    pub async fn is_active(&self, job_id: &str) -> bool {
        self.active.lock().await.contains_key(job_id)
            || self.paused_jobs.lock().await.contains_key(job_id)
    }

    /// Returns true if any currently active or paused job targets the same normalized URL.
    /// Prevents recurring schedules (e.g. 1-minute live watchers) from spawning duplicate jobs.
    pub async fn is_url_active(&self, url: &str) -> bool {
        let target = url.trim().trim_end_matches('/');
        if target.is_empty() {
            return false;
        }
        let in_active = self
            .active
            .lock()
            .await
            .values()
            .any(|c| c.url.trim().trim_end_matches('/') == target);
        if in_active {
            return true;
        }
        self.paused_jobs
            .lock()
            .await
            .values()
            .any(|j| j.url.trim().trim_end_matches('/') == target)
    }

    pub async fn active_site_keys(&self) -> HashSet<String> {
        let mut keys = HashSet::new();
        {
            let active = self.active.lock().await;
            for ctrl in active.values() {
                keys.insert(ctrl.site_key.clone());
            }
        }
        {
            let paused = self.paused_jobs.lock().await;
            for j in paused.values() {
                keys.insert(j.config.site_key.clone());
            }
        }
        keys
    }

    pub async fn has_active_for_site(&self, site_key: &str) -> bool {
        self.active_site_keys().await.contains(site_key)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn submit(
        &self,
        job_id: String,
        url: String,
        engine: EngineKind,
        routing_source: RoutingSource,
        force_generic: bool,
        config: EffectiveJobConfig,
        cookie_file: Option<PathBuf>,
        archive_file: Option<PathBuf>,
        request_json: Option<String>,
        existing_job: Option<JobSummary>,
    ) -> CoreResult<JobSummary> {
        let now = Utc::now().to_rfc3339();
        let (summary, prior_saved_files, prior_output_dir) = if let Some(prev) = existing_job {
            let kept_files = prev.saved_files.clone();
            let kept_dir = if !prev.output_dir.trim().is_empty() {
                Some(prev.output_dir.clone())
            } else {
                None
            };
            let updated = JobSummary {
                job_id: prev.job_id.clone(),
                url: url.clone(),
                site_profile_id: config.site_profile_id.clone(),
                engine,
                routing_source,
                force_generic,
                status: JobStatus::Queued,
                title: prev.title.clone(),
                thumbnail_url: prev.thumbnail_url.clone(),
                quality_label: Some(config.quality_badge_label(engine)),
                progress: None,
                current_stage: "queued".to_string(),
                output_dir: kept_dir
                    .clone()
                    .unwrap_or_else(|| config.output_dir.to_string_lossy().to_string()),
                saved_files: kept_files.clone(),
                skipped_count: 0,
                command_line: None,
                error_message: None,
                created_at: prev.created_at.clone(),
                updated_at: now,
                completed_at: None,
            };
            self.storage.update_job(&updated)?;
            self.storage
                .set_job_list_hidden(&updated.job_id, false)?;
            self.storage
                .update_job_request_json(&updated.job_id, request_json.as_deref())?;
            (updated, kept_files, kept_dir)
        } else {
            let created = JobSummary {
                job_id: job_id.clone(),
                url: url.clone(),
                site_profile_id: config.site_profile_id.clone(),
                engine,
                routing_source,
                force_generic,
                status: JobStatus::Queued,
                title: config.title_hint.clone(),
                thumbnail_url: None,
                quality_label: Some(config.quality_badge_label(engine)),
                progress: None,
                current_stage: "queued".to_string(),
                output_dir: config.output_dir.to_string_lossy().to_string(),
                saved_files: Vec::new(),
                skipped_count: 0,
                command_line: None,
                error_message: None,
                created_at: now.clone(),
                updated_at: now,
                completed_at: None,
            };
            self.storage.insert_job(&created, request_json.as_deref())?;
            (created, Vec::new(), None)
        };

        let active_job_id = summary.job_id.clone();
        self.emit_event(
            &active_job_id,
            CoreEventPayload::Routed {
                site_profile_id: config.site_profile_id.clone(),
                engine,
                routing_source,
                force_generic,
            },
        );

        let queued = QueuedJob {
            job_id: active_job_id,
            url,
            engine,
            config,
            cookie_file,
            archive_file,
            summary: summary.clone(),
            prior_saved_files,
            prior_output_dir,
        };
        self.spawn_worker(queued).await;
        Ok(summary)
    }

    async fn spawn_worker(&self, job: QueuedJob) {
        let (signal_tx, signal_rx) = watch::channel(ControlSignal::Run);
        {
            let mut active = self.active.lock().await;
            active.insert(
                job.job_id.clone(),
                ActiveJobControl {
                    signal_tx,
                    paused: false,
                    url: job.url.clone(),
                    site_key: job.config.site_key.clone(),
                },
            );
        }

        let storage = self.storage.clone();
        let event_tx = self.event_tx.clone();
        let active = self.active.clone();
        let paused_jobs = self.paused_jobs.clone();
        let global_sem = self.get_global_semaphore().await;
        let site_lim = self
            .get_site_limiter(&job.config.site_key, job.config.max_concurrency)
            .await;

        tokio::spawn(async move {
            let started = Instant::now();
            let job_id = job.job_id.clone();
            let mut summary = job.summary.clone();

            let emit = {
                let storage = storage.clone();
                let event_tx = event_tx.clone();
                let job_id = job_id.clone();
                Arc::new(move |payload: CoreEventPayload| {
                    let evt = CoreEvent::new(&job_id, payload);
                    match &evt.payload {
                        CoreEventPayload::Log { stream, line } => {
                            let _ = storage.append_log(&job_id, &evt.timestamp, stream, line);
                        }
                        CoreEventPayload::Metadata {
                            title,
                            thumbnail_url,
                        } => {
                            if let Ok(mut current) = storage.get_job(&job_id) {
                                if title.is_some() {
                                    current.title = title.clone();
                                }
                                if thumbnail_url.is_some() {
                                    current.thumbnail_url = thumbnail_url.clone();
                                }
                                current.updated_at = evt.timestamp.clone();
                                let _ = storage.update_job(&current);
                            }
                        }
                        CoreEventPayload::Progress { progress } => {
                            if let Ok(mut current) = storage.get_job(&job_id) {
                                if current.status == JobStatus::Analyzing
                                    || current.status == JobStatus::Queued
                                {
                                    current.status = JobStatus::Running;
                                    current.current_stage = "downloading".to_string();
                                }
                                current.progress = Some(progress.clone());
                                current.updated_at = evt.timestamp.clone();
                                let _ = storage.update_job(&current);
                            }
                        }
                        CoreEventPayload::ItemSaved { path, .. } => {
                            if let Ok(mut current) = storage.get_job(&job_id) {
                                if current.status == JobStatus::Analyzing
                                    || current.status == JobStatus::Queued
                                {
                                    current.status = JobStatus::Running;
                                    current.current_stage = "downloading".to_string();
                                }
                                if let Some(parent) = std::path::Path::new(path).parent() {
                                    if !parent.as_os_str().is_empty() {
                                        current.output_dir = parent.to_string_lossy().to_string();
                                    }
                                }
                                current.updated_at = evt.timestamp.clone();
                                let _ = storage.update_job(&current);
                            }
                        }
                        _ => {}
                    }
                    let _ = event_tx.send(evt);
                })
            };

            let update_summary = |s: &mut JobSummary| {
                s.updated_at = Utc::now().to_rfc3339();
                let _ = storage.update_job(s);
            };

            // Acquire global & per-site concurrency permits (cancellable while waiting)
            let mut wait_rx = signal_rx.clone();
            let _global_permit = tokio::select! {
                p = global_sem.acquire_owned() => match p {
                    Ok(permit) => permit,
                    Err(_) => {
                        active.lock().await.remove(&job_id);
                        return;
                    }
                },
                _ = wait_for_non_run(&mut wait_rx) => {
                    let sig = *wait_rx.borrow();
                    handle_pre_run_signal(sig, job, &mut summary, &storage, &event_tx, &active, &paused_jobs).await;
                    return;
                }
            };

            let _site_permit = tokio::select! {
                p = site_lim.semaphore.clone().acquire_owned() => match p {
                    Ok(permit) => permit,
                    Err(_) => {
                        active.lock().await.remove(&job_id);
                        return;
                    }
                },
                _ = wait_for_non_run(&mut wait_rx) => {
                    let sig = *wait_rx.borrow();
                    handle_pre_run_signal(sig, job, &mut summary, &storage, &event_tx, &active, &paused_jobs).await;
                    return;
                }
            };

            // Check if paused before starting
            let pre_sig = *signal_rx.borrow();
            if pre_sig != ControlSignal::Run {
                handle_pre_run_signal(
                    pre_sig,
                    job,
                    &mut summary,
                    &storage,
                    &event_tx,
                    &active,
                    &paused_jobs,
                )
                .await;
                return;
            }
            {
                let is_paused = active
                    .lock()
                    .await
                    .get(&job_id)
                    .map(|c| c.paused)
                    .unwrap_or(false);
                if is_paused {
                    summary.status = JobStatus::Paused;
                    summary.current_stage = "paused".to_string();
                    update_summary(&mut summary);
                    paused_jobs.lock().await.insert(job_id.clone(), job);
                    active.lock().await.remove(&job_id);
                    return;
                }
            }

            // Enforce per-site randomized sleep interval between sequential jobs
            let sleep_range = job.config.sleep_interval_sec;
            if sleep_range[1] > 0 {
                let last_opt = *site_lim.last_finished.lock().await;
                if let Some(last) = last_opt {
                    let target_secs = if sleep_range[0] >= sleep_range[1] {
                        sleep_range[0]
                    } else {
                        rand::random_range(sleep_range[0]..=sleep_range[1])
                    };
                    let target = Duration::from_secs(target_secs);
                    if let Some(remaining) = target.checked_sub(last.elapsed()) {
                        tokio::select! {
                            _ = tokio::time::sleep(remaining) => {}
                            _ = wait_for_non_run(&mut wait_rx) => {
                                let sig = *wait_rx.borrow();
                                handle_pre_run_signal(sig, job, &mut summary, &storage, &event_tx, &active, &paused_jobs).await;
                                return;
                            }
                        }
                    }
                }
            }

            // Analyzing stage — transitions to Running immediately on first CDPROG/ItemSaved
            summary.status = JobStatus::Analyzing;
            summary.current_stage = "analyzing".to_string();
            update_summary(&mut summary);
            emit(CoreEventPayload::Analyzing {
                message: format!("Starting {} for {}", job.engine, job.url),
            });

            let cmd_storage = storage.clone();
            let cmd_job_id = job_id.clone();
            let on_command = Arc::new(move |cmd: String| {
                if let Ok(mut current) = cmd_storage.get_job(&cmd_job_id) {
                    current.command_line = Some(cmd.clone());
                    current.updated_at = Utc::now().to_rfc3339();
                    let _ = cmd_storage.update_job(&current);
                }
                let ts = Utc::now().to_rfc3339();
                let _ = cmd_storage.append_log(&cmd_job_id, &ts, "system", &format!("cmd: {cmd}"));
            });

            let runner = runner_for(job.engine);
            let ctx = RunnerContext {
                job_id: job_id.clone(),
                url: job.url.clone(),
                config: job.config.clone(),
                cookie_file: job.cookie_file.clone(),
                archive_file: job.archive_file.clone(),
                control_rx: signal_rx.clone(),
                emit: emit.clone(),
                on_command,
            };

            let run_res = runner.execute(&ctx).await;
            *site_lim.last_finished.lock().await = Some(Instant::now());

            match run_res {
                Ok(result) if result.cancelled => {
                    let msg = if result.graceful_cancel {
                        "Job stopped gracefully"
                    } else {
                        "Job force-killed"
                    };
                    summary.status = JobStatus::Cancelled;
                    summary.current_stage = "cancelled".to_string();
                    summary.command_line = Some(result.command_line);
                    summary.saved_files = result.saved_files;
                    summary.skipped_count = result.skipped_count;
                    summary.error_message = Some(msg.to_string());
                    summary.completed_at = Some(Utc::now().to_rfc3339());
                    update_summary(&mut summary);
                    emit(CoreEventPayload::Cancelled {
                        graceful: result.graceful_cancel,
                        message: msg.to_string(),
                    });
                }
                Ok(result) => {
                    summary.command_line = Some(result.command_line);
                    summary.skipped_count = result.skipped_count;
                    if result.title.is_some() {
                        summary.title = result.title;
                    }
                    if result.thumbnail_url.is_some() {
                        // Preserve an existing valid thumbnail on re-runs unless none was set
                        let keep_existing = summary.thumbnail_url.as_deref().is_some_and(|t| {
                            t.starts_with("http://")
                                || t.starts_with("https://")
                                || std::path::Path::new(t).is_file()
                        });
                        if !keep_existing {
                            summary.thumbnail_url = result.thumbnail_url;
                        }
                    }

                    // Apply unified filename sanitization & conflict policy before FFmpeg post-process
                    let mut final_files = Vec::with_capacity(result.saved_files.len());
                    for file in result.saved_files {
                        let p = PathBuf::from(&file);
                        match filename::apply_post_download_filename_policy(&p, &job.config.filename_policy) {
                            Ok(updated) => {
                                let updated_str = updated.to_string_lossy().to_string();
                                if summary.thumbnail_url.as_deref() == Some(file.as_str()) {
                                    summary.thumbnail_url = Some(updated_str.clone());
                                }
                                final_files.push(updated_str);
                            }
                            Err(_) => final_files.push(file),
                        }
                    }

                    // Skip video-container remux presets when extracting audio only so
                    // mp3/m4a/opus/flac outputs are not mistakenly converted back to mp4/mkv.
                    let skip_for_audio = job.config.quality_preset == QualityPreset::AudioOnly
                        && matches!(
                            job.config.ffmpeg_preset,
                            FfmpegPreset::Mp4Faststart | FfmpegPreset::RemuxMkv
                        );

                    // FFmpeg post-processing hook (or lossless live timestamp normalization for Streamlink + None)
                    if job.config.ffmpeg_preset == FfmpegPreset::None
                        && job.engine == EngineKind::Streamlink
                        && !final_files.is_empty()
                    {
                        summary.status = JobStatus::PostProcessing;
                        summary.current_stage = "normalizing_live".to_string();
                        update_summary(&mut summary);

                        let mut normalized_files = Vec::with_capacity(final_files.len());
                        for file in final_files.drain(..) {
                            let path = PathBuf::from(&file);
                            match ffmpeg::normalize_live_recording(
                                &job.config.binaries.ffmpeg,
                                &job.config.binaries.ffprobe,
                                &path,
                                emit.clone(),
                            )
                            .await
                            {
                                Ok(Some(new_path)) => {
                                    normalized_files.push(new_path.to_string_lossy().to_string());
                                }
                                _ => normalized_files.push(file),
                            }
                        }
                        final_files = normalized_files;
                    } else if job.config.ffmpeg_preset != FfmpegPreset::None
                        && !skip_for_audio
                        && !final_files.is_empty()
                    {
                        summary.status = JobStatus::PostProcessing;
                        summary.current_stage = "post_processing".to_string();
                        update_summary(&mut summary);

                        let mut processed_files = Vec::with_capacity(final_files.len());
                        let mut post_err: Option<CoreError> = None;

                        // When a live streamlink recording was gracefully stopped to save,
                        // `signal_rx` is already at `GracefulStop`; provide a fresh receiver
                        // for FFmpeg remuxing so `.ts` -> `.mp4`/`.mkv` completes cleanly.
                        let (_live_post_tx, post_rx) = if job.engine == EngineKind::Streamlink
                            && result.graceful_cancel
                        {
                            let (tx, rx) = watch::channel(ControlSignal::Run);
                            (Some(tx), rx)
                        } else {
                            (None, signal_rx.clone())
                        };

                        for file in final_files.drain(..) {
                            let path = PathBuf::from(&file);
                            match ffmpeg::run_post_process(
                                &job.config.binaries.ffmpeg,
                                &job.config.binaries.ffprobe,
                                &path,
                                job.config.ffmpeg_preset,
                                &job.config.custom_ffmpeg_args,
                                &job.config.filename_suffix,
                                post_rx.clone(),
                                emit.clone(),
                            )
                            .await
                            {
                                Ok(Some(new_path)) => {
                                    // Clean up temporary `.ts` after successful lossless remuxing
                                    if job.engine == EngineKind::Streamlink
                                        && new_path != path
                                        && path
                                            .extension()
                                            .and_then(|e| e.to_str())
                                            .map(|e| e.eq_ignore_ascii_case("ts"))
                                            .unwrap_or(false)
                                        && new_path.is_file()
                                    {
                                        let _ = std::fs::remove_file(&path);
                                        emit(CoreEventPayload::Log {
                                            stream: "system".to_string(),
                                            line: format!(
                                                "Removed temporary .ts after remuxing: {}",
                                                path.display()
                                            ),
                                        });
                                    }
                                    processed_files.push(new_path.to_string_lossy().to_string());
                                }
                                Ok(None) => processed_files.push(file),
                                Err(err) => {
                                    post_err = Some(err);
                                    processed_files.push(file);
                                    break;
                                }
                            }
                        }

                        final_files = processed_files;
                        if let Some(err) = post_err {
                            if matches!(err, CoreError::Cancelled) {
                                summary.status = JobStatus::Cancelled;
                                summary.current_stage = "cancelled".to_string();
                                summary.saved_files = final_files;
                                summary.error_message =
                                    Some("Cancelled during FFmpeg post-processing".to_string());
                                summary.completed_at = Some(Utc::now().to_rfc3339());
                                update_summary(&mut summary);
                                emit(CoreEventPayload::Cancelled {
                                    graceful: true,
                                    message: "Cancelled during FFmpeg post-processing".to_string(),
                                });
                                active.lock().await.remove(&job_id);
                                return;
                            } else {
                                summary.status = JobStatus::Failed;
                                summary.current_stage = "failed".to_string();
                                summary.saved_files = final_files;
                                summary.error_message = Some(err.to_string());
                                summary.completed_at = Some(Utc::now().to_rfc3339());
                                update_summary(&mut summary);
                                emit(CoreEventPayload::Failed {
                                    code: err.code().to_string(),
                                    message: err.to_string(),
                                    command_line: summary.command_line.clone(),
                                });
                                active.lock().await.remove(&job_id);
                                return;
                            }
                        }
                    }

                    let new_count = final_files.len();
                    let merged_files = merge_saved_files(&job.prior_saved_files, &final_files);
                    let total_items = (merged_files.len() as u64) + result.skipped_count;
                    if !final_files.is_empty() {
                        if let Some(resolved_dir) = common_output_dir(&merged_files) {
                            summary.output_dir = resolved_dir;
                        }
                    } else if let Some(prev_dir) = &job.prior_output_dir {
                        summary.output_dir = prev_dir.clone();
                    }
                    // Fallback: attach first saved local image as thumbnail if not set yet
                    if summary.thumbnail_url.is_none() {
                        if let Some(img) = merged_files
                            .iter()
                            .find(|f| crate::runner::gallerydl::is_image_file(std::path::Path::new(f)))
                        {
                            summary.thumbnail_url = Some(img.clone());
                            emit(CoreEventPayload::Metadata {
                                title: None,
                                thumbnail_url: Some(img.clone()),
                            });
                        }
                    } else if let Some(ref thumb) = summary.thumbnail_url {
                        emit(CoreEventPayload::Metadata {
                            title: None,
                            thumbnail_url: Some(thumb.clone()),
                        });
                    }
                    if new_count == 0 && !job.prior_saved_files.is_empty() {
                        let notice = format!(
                            "최신 상태 (신규 0 · {} 스킵)",
                            result.skipped_count
                        );
                        summary.error_message = Some(notice.clone());
                        emit(CoreEventPayload::Log {
                            stream: "system".to_string(),
                            line: notice,
                        });
                    } else if new_count > 0 && !job.prior_saved_files.is_empty() {
                        let notice = format!(
                            "신규 +{}건 추가 (총 {}건)",
                            new_count,
                            merged_files.len()
                        );
                        summary.error_message = Some(notice.clone());
                        emit(CoreEventPayload::Log {
                            stream: "system".to_string(),
                            line: notice,
                        });
                    } else if final_files.is_empty() && job.config.use_archive {
                        let notice = "이미 다운로드 기록(archive)에 있어 건너뛰었습니다. '강제 다시 받기'로 재다운로드할 수 있습니다.".to_string();
                        summary.skipped_count = result.skipped_count.max(1);
                        summary.error_message = Some(notice.clone());
                        emit(CoreEventPayload::Log {
                            stream: "system".to_string(),
                            line: notice,
                        });
                    }
                    summary.status = JobStatus::Completed;
                    summary.current_stage = "completed".to_string();
                    summary.saved_files = merged_files.clone();
                    summary.progress = Some(ProgressPayload::Determinate {
                        percent: Some(100.0),
                        speed_bps: None,
                        eta_sec: Some(0),
                        downloaded_bytes: None,
                        total_bytes: None,
                        current_item: Some(merged_files.len() as u64),
                        total_items: Some(merged_files.len() as u64),
                        current_filename: merged_files.last().and_then(|f| {
                            std::path::Path::new(f)
                                .file_name()
                                .and_then(|n| n.to_str())
                                .map(str::to_string)
                        }),
                        indeterminate: false,
                        total_items_is_max: false,
                        status_text: None,
                    });
                    summary.completed_at = Some(Utc::now().to_rfc3339());
                    update_summary(&mut summary);

                    emit(CoreEventPayload::Completed {
                        saved_files: merged_files,
                        total_items,
                        duration_ms: started.elapsed().as_millis() as u64,
                    });
                }
                Err(err) => {
                    let latest_cmd = storage
                        .get_job(&job_id)
                        .ok()
                        .and_then(|j| j.command_line);
                    summary.status = JobStatus::Failed;
                    summary.current_stage = "failed".to_string();
                    summary.command_line = latest_cmd.clone();
                    summary.error_message = Some(err.to_string());
                    summary.completed_at = Some(Utc::now().to_rfc3339());
                    update_summary(&mut summary);
                    emit(CoreEventPayload::Failed {
                        code: err.code().to_string(),
                        message: err.to_string(),
                        command_line: latest_cmd,
                    });
                }
            }

            active.lock().await.remove(&job_id);
        });
    }

    pub async fn control(
        &self,
        job_id: &str,
        action: JobControlAction,
    ) -> CoreResult<(JobStatus, String)> {
        match action {
            JobControlAction::Pause => {
                let mut active = self.active.lock().await;
                if let Some(ctrl) = active.get_mut(job_id) {
                    ctrl.paused = true;
                    let mut job = self.storage.get_job(job_id)?;
                    if job.status == JobStatus::Queued {
                        job.status = JobStatus::Paused;
                        job.current_stage = "paused".to_string();
                        job.updated_at = Utc::now().to_rfc3339();
                        self.storage.update_job(&job)?;
                        return Ok((JobStatus::Paused, "Queued job paused".to_string()));
                    }
                    // Running subprocesses cannot be safely paused mid-stream without losing sockets;
                    // mark paused so UI shows state and user can graceful_stop.
                    return Ok((
                        job.status,
                        "Job is actively running; pause applies to queued state (use graceful_stop to stop cleanly)".to_string(),
                    ));
                }
                Err(CoreError::NotFound(format!(
                    "active job '{job_id}' not found"
                )))
            }
            JobControlAction::Resume => {
                let paused_job = self.paused_jobs.lock().await.remove(job_id);
                if let Some(mut job) = paused_job {
                    job.summary.status = JobStatus::Queued;
                    job.summary.current_stage = "queued".to_string();
                    job.summary.updated_at = Utc::now().to_rfc3339();
                    self.storage.update_job(&job.summary)?;
                    self.spawn_worker(job).await;
                    return Ok((JobStatus::Queued, "Job resumed".to_string()));
                }
                let mut active = self.active.lock().await;
                if let Some(ctrl) = active.get_mut(job_id) {
                    ctrl.paused = false;
                    let job = self.storage.get_job(job_id)?;
                    return Ok((job.status, "Job resumed".to_string()));
                }
                Err(CoreError::NotFound(format!(
                    "paused job '{job_id}' not found"
                )))
            }
            JobControlAction::GracefulStop => {
                if let Some(mut job) = self.paused_jobs.lock().await.remove(job_id) {
                    job.summary.status = JobStatus::Cancelled;
                    job.summary.current_stage = "cancelled".to_string();
                    job.summary.error_message = Some("Stopped while paused".to_string());
                    job.summary.updated_at = Utc::now().to_rfc3339();
                    job.summary.completed_at = Some(job.summary.updated_at.clone());
                    self.storage.update_job(&job.summary)?;
                    self.emit_event(
                        job_id,
                        CoreEventPayload::Cancelled {
                            graceful: true,
                            message: "Stopped while paused".to_string(),
                        },
                    );
                    return Ok((JobStatus::Cancelled, "Paused job cancelled".to_string()));
                }
                let active = self.active.lock().await;
                if let Some(ctrl) = active.get(job_id) {
                    let _ = ctrl.signal_tx.send(ControlSignal::GracefulStop);
                    return Ok((JobStatus::Cancelled, "Graceful stop signal sent".to_string()));
                }
                Err(CoreError::NotFound(format!(
                    "active job '{job_id}' not found"
                )))
            }
            JobControlAction::ForceKill => {
                if let Some(mut job) = self.paused_jobs.lock().await.remove(job_id) {
                    job.summary.status = JobStatus::Cancelled;
                    job.summary.current_stage = "cancelled".to_string();
                    job.summary.error_message = Some("Force-killed while paused".to_string());
                    job.summary.updated_at = Utc::now().to_rfc3339();
                    job.summary.completed_at = Some(job.summary.updated_at.clone());
                    self.storage.update_job(&job.summary)?;
                    self.emit_event(
                        job_id,
                        CoreEventPayload::Cancelled {
                            graceful: false,
                            message: "Force-killed while paused".to_string(),
                        },
                    );
                    return Ok((JobStatus::Cancelled, "Paused job force-killed".to_string()));
                }
                let active = self.active.lock().await;
                if let Some(ctrl) = active.get(job_id) {
                    let _ = ctrl.signal_tx.send(ControlSignal::ForceKill);
                    return Ok((JobStatus::Cancelled, "Force kill signal sent".to_string()));
                }
                Err(CoreError::NotFound(format!(
                    "active job '{job_id}' not found"
                )))
            }
            JobControlAction::Retry | JobControlAction::CheckUpdates => Err(CoreError::Internal(
                "retry/check_updates must be dispatched via CoreService::control_job".to_string(),
            )),
        }
    }

    pub async fn cancel_if_active(&self, job_id: &str) {
        if let Some(mut job) = self.paused_jobs.lock().await.remove(job_id) {
            job.summary.status = JobStatus::Cancelled;
            job.summary.current_stage = "cancelled".to_string();
            job.summary.updated_at = Utc::now().to_rfc3339();
            job.summary.completed_at = Some(job.summary.updated_at.clone());
            let _ = self.storage.update_job(&job.summary);
        }
        let active = self.active.lock().await;
        if let Some(ctrl) = active.get(job_id) {
            let _ = ctrl.signal_tx.send(ControlSignal::ForceKill);
        }
    }

    pub async fn stop_all(&self) -> usize {
        let mut count = 0usize;
        let paused_list: Vec<(String, QueuedJob)> = self.paused_jobs.lock().await.drain().collect();
        for (job_id, mut job) in paused_list {
            job.summary.status = JobStatus::Cancelled;
            job.summary.current_stage = "cancelled".to_string();
            job.summary.error_message = Some("Stopped by Stop All".to_string());
            job.summary.updated_at = Utc::now().to_rfc3339();
            job.summary.completed_at = Some(job.summary.updated_at.clone());
            let _ = self.storage.update_job(&job.summary);
            self.emit_event(
                &job_id,
                CoreEventPayload::Cancelled {
                    graceful: true,
                    message: "Stopped by Stop All".to_string(),
                },
            );
            count += 1;
        }
        let active = self.active.lock().await;
        for ctrl in active.values() {
            let _ = ctrl.signal_tx.send(ControlSignal::GracefulStop);
            count += 1;
        }
        count
    }

    pub async fn shutdown(&self) {
        let active = self.active.lock().await;
        for ctrl in active.values() {
            let _ = ctrl.signal_tx.send(ControlSignal::ForceKill);
        }
        self.shutdown_notify.notify_waiters();
    }
}

async fn wait_for_non_run(rx: &mut watch::Receiver<ControlSignal>) {
    loop {
        if *rx.borrow() != ControlSignal::Run {
            return;
        }
        if rx.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

async fn handle_pre_run_signal(
    sig: ControlSignal,
    job: QueuedJob,
    summary: &mut JobSummary,
    storage: &Arc<Storage>,
    event_tx: &broadcast::Sender<CoreEvent>,
    active: &Arc<Mutex<HashMap<String, ActiveJobControl>>>,
    _paused_jobs: &Arc<Mutex<HashMap<String, QueuedJob>>>,
) {
    let graceful = sig == ControlSignal::GracefulStop;
    let msg = if graceful {
        "Cancelled before start"
    } else {
        "Force-killed before start"
    };
    summary.status = JobStatus::Cancelled;
    summary.current_stage = "cancelled".to_string();
    summary.error_message = Some(msg.to_string());
    summary.updated_at = Utc::now().to_rfc3339();
    summary.completed_at = Some(summary.updated_at.clone());
    let _ = storage.update_job(summary);
    let _ = event_tx.send(CoreEvent::new(
        &job.job_id,
        CoreEventPayload::Cancelled {
            graceful,
            message: msg.to_string(),
        },
    ));
    active.lock().await.remove(&job.job_id);
}

fn merge_saved_files(prior: &[String], newly_saved: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(prior.len() + newly_saved.len());
    let mut seen = std::collections::HashSet::new();
    for path in prior.iter().chain(newly_saved.iter()) {
        let key = if cfg!(windows) {
            path.to_ascii_lowercase()
        } else {
            path.clone()
        };
        if seen.insert(key) {
            out.push(path.clone());
        }
    }
    out
}

/// Computes the best output directory for a completed job:
/// - If all saved files share one folder, returns that folder.
/// - If files were split into sibling folders (e.g. `Images/` and `Videos/`),
///   returns their common parent directory so "Open Folder" reveals both.
fn common_output_dir(files: &[String]) -> Option<String> {
    let mut parents: Vec<PathBuf> = files
        .iter()
        .filter_map(|f| std::path::Path::new(f).parent())
        .filter(|p| !p.as_os_str().is_empty())
        .map(PathBuf::from)
        .collect();
    if parents.is_empty() {
        return None;
    }
    let first = parents.remove(0);
    if parents.is_empty() || parents.iter().all(|p| p == &first) {
        return Some(first.to_string_lossy().to_string());
    }
    let mut common: Vec<std::path::Component<'_>> = first.components().collect();
    for p in &parents {
        let comps: Vec<std::path::Component<'_>> = p.components().collect();
        let len = common
            .iter()
            .zip(comps.iter())
            .take_while(|(a, b)| a == b)
            .count();
        common.truncate(len);
    }
    if common.is_empty() {
        Some(first.to_string_lossy().to_string())
    } else {
        let mut out = PathBuf::new();
        for c in common {
            out.push(c.as_os_str());
        }
        Some(out.to_string_lossy().to_string())
    }
}
