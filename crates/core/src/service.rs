use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::{broadcast, watch, Mutex};
use uuid::Uuid;

use crate::archive;
use crate::auth::{self, CookieStore};
use crate::error::{CoreError, CoreResult};
use crate::profile::{
    merge_config, resolve_tools_dir, validate_identifier, GlobalDefaults, JobOverrides,
    ProfileStore, SiteProfile,
};
use crate::protocol::{
    export_protocol_schema_json, AppPathsInfo, AppUpdateApplyResult, AppUpdateInfo, ArchiveFormat,
    ControlJobRequest,
    ControlJobResponse, CookieProfileSummary, CookieSource, CookieStatus, CoreEvent,
    CustomCliInput, DeleteArchiveEntriesRequest, DeleteArchiveEntriesResponse,
    DeleteDownloadHistoryRequest, DeleteDownloadHistoryResponse, DeleteHistoryMode,
    DownloadHistoryEntry, EngineStatusInfo, EngineUpdateResult, EnqueueDownloadRequest,
    EnqueueDownloadResponse, EnqueuedJobRef, GalleryDlUpdateChannel, ImportProfileCookieRequest,
    ImportProfileCookieResponse, InspectUrlRequest, InspectUrlResponse, JobControlAction,
    JobLogsResponse, JobStatus, JobSummary, ListJobsFilter, ListJobsResponse,
    ListSchedulesResponse, ListSiteStorageSummaryResponse, QueryArchiveEntriesRequest,
    QueryArchiveEntriesResponse, QueryDownloadHistoryRequest, QueryDownloadHistoryResponse,
    ScheduleItem, SiteStorageSummary, SyncBrowserCookiesRequest, SyncBrowserCookiesResponse,
    TestCustomCliRequest, TestCustomCliResponse, UpsertCookieProfileRequest,
    UpsertScheduleRequest, VacuumHistoryDbResponse, YtDlpUpdateChannel, PROTOCOL_VERSION,
};
use crate::queue::JobQueue;
use crate::router::{route_url_with_hints, RouteHints};
use crate::runner::{runner_for, InspectContext};
use crate::scheduler;
use crate::storage::{normalize_job_url, Storage};
use crate::updater;

/// Single UI-agnostic facade shared by GUI (Tauri v2), headless CLI, and MCP server.
pub struct CoreService {
    app_data_dir: PathBuf,
    profiles: Arc<ProfileStore>,
    cookies: Arc<CookieStore>,
    storage: Arc<Storage>,
    queue: Arc<JobQueue>,
    schedule_tx: broadcast::Sender<ScheduleItem>,
    scheduler_stop_tx: Mutex<Option<watch::Sender<bool>>>,
    in_flight_schedules: Arc<Mutex<HashSet<String>>>,
}

impl CoreService {
    pub fn open(app_data_dir: impl AsRef<Path>) -> CoreResult<Self> {
        let raw_dir = app_data_dir.as_ref().to_path_buf();
        fs::create_dir_all(&raw_dir)?;
        let abs = fs::canonicalize(&raw_dir).unwrap_or(raw_dir);
        let clean_str = abs.to_string_lossy().to_string();
        let dir = PathBuf::from(clean_str.strip_prefix(r"\\?\").unwrap_or(&clean_str));

        // Ensure `app_data/extractors` exists for optional custom gallery-dl `.py` extractors
        let _ = fs::create_dir_all(dir.join("extractors"));

        let profiles = Arc::new(ProfileStore::open(&dir)?);
        let cookies = Arc::new(CookieStore::open(&dir)?);
        let storage = Arc::new(Storage::open(&dir)?);
        let (queue, _) = JobQueue::new(storage.clone(), profiles.clone(), cookies.clone());
        let (schedule_tx, _) = broadcast::channel(256);

        Ok(Self {
            app_data_dir: dir,
            profiles,
            cookies,
            storage,
            queue: Arc::new(queue),
            schedule_tx,
            scheduler_stop_tx: Mutex::new(None),
            in_flight_schedules: Arc::new(Mutex::new(HashSet::new())),
        })
    }

    /// Returns `Some(app_data/extractors)` only when custom `.py` extractor files exist inside.
    fn active_gallery_dl_extractors_dir(&self) -> Option<PathBuf> {
        let dir = self.app_data_dir.join("extractors");
        let entries = fs::read_dir(&dir).ok()?;
        let has_py = entries.flatten().any(|e| {
            e.path().is_file()
                && e.path()
                    .extension()
                    .and_then(|s| s.to_str())
                    .map(|s| s.eq_ignore_ascii_case("py"))
                    .unwrap_or(false)
        });
        if has_py { Some(dir) } else { None }
    }

    /// Returns the directory containing the `soop_grid.py` Streamlink plugin, if present.
    fn active_streamlink_plugins_dir(&self) -> Option<PathBuf> {
        let candidates = [
            self.app_data_dir
                .parent()
                .map(|p| p.join("Tools").join("plugins")),
            self.app_data_dir.parent().map(|p| p.join("plugins")),
            Some(self.app_data_dir.join("plugins")),
        ];
        for cand in candidates.into_iter().flatten() {
            if cand.join("soop_grid.py").is_file() {
                return Some(cand);
            }
        }
        None
    }

    pub fn app_data_dir(&self) -> &Path {
        &self.app_data_dir
    }

    pub fn app_paths(&self) -> AppPathsInfo {
        AppPathsInfo {
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            app_data_dir: self.app_data_dir.to_string_lossy().to_string(),
            sites_dir: self.profiles.sites_dir().to_string_lossy().to_string(),
            cookies_dir: self.cookies.cookies_dir().to_string_lossy().to_string(),
            archives_dir: self.app_data_dir.join("archives").to_string_lossy().to_string(),
            db_path: self.app_data_dir.join("history.db").to_string_lossy().to_string(),
        }
    }

    pub fn subscribe_events(&self) -> broadcast::Receiver<CoreEvent> {
        self.queue.subscribe()
    }

    pub fn subscribe_schedules(&self) -> broadcast::Receiver<ScheduleItem> {
        self.schedule_tx.subscribe()
    }

    pub async fn is_url_active(&self, url: &str) -> bool {
        self.queue.is_url_active(url).await
    }

    /// Starts the background scheduler loop (called by GUI on startup).
    pub async fn start_scheduler(self: &Arc<Self>) {
        let mut guard = self.scheduler_stop_tx.lock().await;
        if guard.is_some() {
            return;
        }
        let (tx, rx) = watch::channel(false);
        *guard = Some(tx);
        scheduler::spawn_scheduler_loop(self.clone(), self.in_flight_schedules.clone(), rx);
    }

    /// Validates `cookie_required` constraint without exposing raw cookie contents.
    /// Only blocks execution when no cookie profile is assigned AND Firefox fallback is disabled
    /// (or the mapped file does not exist). When a cookie file is attached, `ExpiringSoon` /
    /// `Expired` produces a non-blocking warning badge/log and still runs with `--cookies`.
    fn check_cookie_requirement(
        &self,
        eff: &crate::profile::EffectiveJobConfig,
        site_profile: Option<&SiteProfile>,
    ) -> Option<CookieCheckResult> {
        if !eff.cookie_required {
            return None;
        }
        let site = &eff.site_display_name;
        let Some(cid) = eff.cookie_profile_id.as_deref() else {
            if eff.firefox_cookie_fallback {
                return None;
            }
            return Some(CookieCheckResult {
                blocking: true,
                badge: "쿠키 필요",
                message: format!(
                    "사이트 '{site}'는 로그인이 필수입니다. 쿠키 프로파일을 등록한 뒤 프로파일에 연결하세요."
                ),
            });
        };
        if self.cookies.resolve_cookie_file(cid).is_none() {
            if eff.firefox_cookie_fallback {
                return Some(CookieCheckResult {
                    blocking: false,
                    badge: "쿠키 파일 없음",
                    message: format!(
                        "경고: 쿠키 프로파일 '{cid}' 파일이 없어 Firefox 보조 연동으로 시도합니다."
                    ),
                });
            }
            return Some(CookieCheckResult {
                blocking: true,
                badge: "쿠키 필요",
                message: format!(
                    "사이트 '{site}'에 지정된 쿠키 프로파일 '{cid}' 파일을 찾을 수 없습니다."
                ),
            });
        }

        let target_domains = site_profile
            .map(|p| auth::extract_domains_from_patterns(&p.match_patterns))
            .unwrap_or_default();

        let summary_res = if !target_domains.is_empty() {
            match self
                .cookies
                .get_profile_summary_for_domains(cid, &target_domains)
            {
                Ok(scoped) if scoped.cookie_count > 0 => Ok(scoped),
                Ok(_) => {
                    return Some(CookieCheckResult {
                        blocking: false,
                        badge: "쿠키 도메인 없음",
                        message: format!(
                            "경고: 쿠키 프로파일 '{cid}'에서 '{site}' 도메인용 쿠키를 찾지 못했습니다. 다운로드는 계속 진행하며, 실패 시 새 cookies.txt로 교체하세요."
                        ),
                    });
                }
                Err(e) => Err(e),
            }
        } else {
            self.cookies.get_profile_summary(cid)
        };

        match summary_res {
            Ok(summary)
                if matches!(summary.status, CookieStatus::Expired | CookieStatus::Invalid) =>
            {
                Some(CookieCheckResult {
                    blocking: false,
                    badge: "쿠키 만료",
                    message: format!(
                        "경고: 사이트 '{site}'의 쿠키 프로파일 '{cid}'이 만료되었거나 유효하지 않을 수 있습니다. 다운로드는 계속 진행하며, 실패 시 새 cookies.txt로 교체하세요."
                    ),
                })
            }
            Ok(summary) if summary.status == CookieStatus::ExpiringSoon => {
                Some(CookieCheckResult {
                    blocking: false,
                    badge: "쿠키 곧 만료",
                    message: format!(
                        "경고: 사이트 '{site}'의 쿠키 프로파일 '{cid}'이 7일 이내에 만료됩니다."
                    ),
                })
            }
            Err(_) => Some(CookieCheckResult {
                blocking: false,
                badge: "쿠키 확인 실패",
                message: format!("경고: 쿠키 프로파일 '{cid}' 메타데이터를 읽지 못했습니다."),
            }),
            _ => None,
        }
    }

    /// 1. Inspect URL without downloading: returns routing decision, estimated output dir,
    /// and (when `fetch_metadata == true`) live title/formats/item count.
    /// If live metadata extraction fails (e.g. offline/unauthenticated), routing info is still returned
    /// with the failure reason placed in `warnings`.
    pub async fn inspect_url(&self, req: InspectUrlRequest) -> CoreResult<InspectUrlResponse> {
        let url = req.url.trim().to_string();
        if url.is_empty() {
            return Err(CoreError::Validation("url cannot be empty".to_string()));
        }

        let globals = self.profiles.get_globals();
        let all_profiles = self.profiles.list_profiles();
        let decision = route_url_with_hints(
            &url,
            &all_profiles,
            req.site_profile_id.as_deref(),
            req.engine_override,
            req.force_generic,
            RouteHints {
                live_from_start: req.live_from_start,
                unsupported_site_mode: req.unsupported_site_mode,
            },
        );

        let overrides = JobOverrides {
            engine_override: req.engine_override,
            force_generic: req.force_generic,
            unsupported_site_mode: req.unsupported_site_mode,
            custom_referer: req.custom_referer.clone(),
            live_from_start: req.live_from_start,
            impersonate: req.impersonate.clone(),
            pot_provider_args: req.pot_provider_args.clone(),
            extractor_args: req.extractor_args.clone(),
            cookie_profile_id: req.cookie_profile_id.clone(),
            proxy: req.proxy.clone(),
            ..JobOverrides::default()
        };
        let mut eff = merge_config(
            &globals,
            decision.site_profile.as_ref(),
            &overrides,
            decision.force_generic,
        );
        eff.gallery_dl_extractors_dir = self.active_gallery_dl_extractors_dir();
        eff.streamlink_plugins_dir = self.active_streamlink_plugins_dir();

        let cookie_file = eff
            .cookie_profile_id
            .as_deref()
            .and_then(|id| self.cookies.resolve_cookie_file(id));

        let cookie_issue = self.check_cookie_requirement(&eff, decision.site_profile.as_ref());

        let mut response = InspectUrlResponse {
            v: PROTOCOL_VERSION,
            url: url.clone(),
            site_profile_id: decision.site_profile.as_ref().map(|p| p.id.clone()),
            site_profile_name: decision.site_profile.as_ref().map(|p| p.name.clone()),
            engine: decision.engine,
            routing_source: decision.routing_source,
            routing_badge: decision.routing_badge.clone(),
            auto_switched_from: decision.auto_switched_from,
            force_generic: decision.force_generic,
            estimated_output_dir: eff.output_dir.to_string_lossy().to_string(),
            title: None,
            uploader: None,
            thumbnail_url: None,
            duration_sec: None,
            item_count: None,
            formats: Vec::new(),
            cookie_profile_id: eff.cookie_profile_id.clone(),
            cookie_required: eff.cookie_required,
            cookie_warning: cookie_issue.as_ref().map(|c| c.badge.to_string()),
            warnings: Vec::new(),
        };

        if let Some(issue) = &cookie_issue {
            response.warnings.push(issue.message.clone());
        } else if let Some(cid) = eff.cookie_profile_id.as_deref() {
            if cookie_file.is_none() {
                response
                    .warnings
                    .push(format!("cookie profile '{cid}' is mapped but file not found"));
            }
        }

        if req.fetch_metadata {
            if cookie_issue.as_ref().is_some_and(|c| c.blocking) {
                return Ok(response);
            }
            let runner = runner_for(decision.engine);
            let ctx = InspectContext {
                url,
                config: eff,
                cookie_file,
            };
            match runner.inspect(&ctx).await {
                Ok(meta) => {
                    response.title = meta.title;
                    response.uploader = meta.uploader;
                    response.thumbnail_url = meta.thumbnail_url;
                    response.duration_sec = meta.duration_sec;
                    response.item_count = meta.item_count;
                    response.formats = meta.formats;
                    response.warnings.extend(meta.warnings);
                }
                Err(err) => {
                    response
                        .warnings
                        .push(format!("metadata fetch unavailable: {err}"));
                }
            }
        }

        Ok(response)
    }

    /// 2. Enqueue one or more URLs with 3-tier inheritance merging.
    pub async fn enqueue_download(
        &self,
        req: EnqueueDownloadRequest,
    ) -> CoreResult<EnqueueDownloadResponse> {
        let urls = req.collect_urls();
        if urls.is_empty() {
            return Err(CoreError::Validation(
                "at least one url must be provided".to_string(),
            ));
        }

        let globals = self.profiles.get_globals();
        let all_profiles = self.profiles.list_profiles();
        let base_overrides = JobOverrides::from(&req);

        let mut job_ids = Vec::with_capacity(urls.len());
        let mut refs = Vec::with_capacity(urls.len());

        for url in urls {
            let decision = route_url_with_hints(
                &url,
                &all_profiles,
                req.site_profile_id.as_deref(),
                req.engine_override,
                req.force_generic,
                RouteHints {
                    live_from_start: req.live_from_start,
                    unsupported_site_mode: req.unsupported_site_mode,
                },
            );
            let mut eff = merge_config(
                &globals,
                decision.site_profile.as_ref(),
                &base_overrides,
                decision.force_generic,
            );
            eff.gallery_dl_extractors_dir = self.active_gallery_dl_extractors_dir();
        eff.streamlink_plugins_dir = self.active_streamlink_plugins_dir();
            // Enforce cookie_required guard BEFORE launching any subprocess:
            // only block when no cookie is configured (and Firefox fallback is off).
            let cookie_issue = self.check_cookie_requirement(&eff, decision.site_profile.as_ref());
            if let Some(issue) = &cookie_issue {
                if issue.blocking {
                    return Err(CoreError::Validation(issue.message.clone()));
                }
            }
            let cookie_file = eff
                .cookie_profile_id
                .as_deref()
                .and_then(|id| self.cookies.resolve_cookie_file(id));
            let archive_file =
                if eff.use_archive && !crate::runner::ytdlp::is_generic_manifest_url(&url) {
                    Some(self.storage.archive_path_for(&eff.site_key))
                } else {
                    None
                };

            let mut sanitized_req = EnqueueDownloadRequest {
                url: Some(url.clone()),
                urls: Vec::new(),
                ..req.clone()
            };
            if let Some(extra) = sanitized_req.extra_args.as_ref() {
                sanitized_req.extra_args =
                    Some(crate::runner::streamlink::redact_streamlink_args(extra));
            }
            let request_json = serde_json::to_string(&sanitized_req).ok();

            // Reuse existing terminal card for the same URL in-place (no duplicate cards!)
            let reusable = match self.storage.find_latest_terminal_job_by_url(&url)? {
                Some(prev) if !self.queue.is_active(&prev.job_id).await => Some(prev),
                _ => None,
            };
            let is_rerun = reusable.is_some();
            let job_id = reusable
                .as_ref()
                .map(|p| p.job_id.clone())
                .unwrap_or_else(|| Uuid::new_v4().to_string());

            self.queue
                .submit(
                    job_id.clone(),
                    url.clone(),
                    decision.engine,
                    decision.routing_source,
                    decision.force_generic,
                    eff,
                    cookie_file,
                    archive_file,
                    request_json,
                    reusable,
                )
                .await?;

            if is_rerun {
                let banner = if req.ignore_archive {
                    "--- 강제 다시 받기 시작 (아카이브 무시) ---"
                } else {
                    "--- 새 게시물 확인 / 이어받기 시작 (아카이브 유지) ---"
                };
                self.queue.log_system_warning(&job_id, banner);
            }

            if let Some(issue) = &cookie_issue {
                self.queue.log_system_warning(&job_id, &issue.message);
            }

            job_ids.push(job_id.clone());
            refs.push(EnqueuedJobRef {
                job_id,
                url,
                site_profile_id: decision.site_profile.map(|p| p.id),
                engine: decision.engine,
                routing_source: decision.routing_source,
                routing_badge: decision.routing_badge,
                auto_switched_from: decision.auto_switched_from,
                force_generic: decision.force_generic,
            });
        }

        let first = job_ids[0].clone();
        Ok(EnqueueDownloadResponse {
            v: PROTOCOL_VERSION,
            job_id: first,
            job_ids,
            jobs: refs,
        })
    }

    /// 3a. List jobs with optional filters.
    pub fn list_jobs(&self, filter: ListJobsFilter) -> CoreResult<ListJobsResponse> {
        let jobs = self.storage.list_jobs(&filter)?;
        Ok(ListJobsResponse {
            v: PROTOCOL_VERSION,
            jobs,
        })
    }

    /// 3b. Get status for a single job.
    pub fn get_job_status(&self, job_id: &str) -> CoreResult<JobSummary> {
        self.storage.get_job(job_id)
    }

    /// 3c. Get executed CLI command line and stdout/stderr logs for a job.
    pub fn get_job_logs(&self, job_id: &str) -> CoreResult<JobLogsResponse> {
        let job = self.storage.get_job(job_id)?;
        let entries = self.storage.get_logs(job_id, 2000)?;
        Ok(JobLogsResponse {
            v: PROTOCOL_VERSION,
            job_id: job.job_id,
            command_line: job.command_line,
            entries,
        })
    }

    /// 4. Control a job: pause, resume, graceful_stop, force_kill, retry (force), or check_updates (incremental).
    pub async fn control_job(&self, req: ControlJobRequest) -> CoreResult<ControlJobResponse> {
        if matches!(req.action, JobControlAction::Retry | JobControlAction::CheckUpdates) {
            let existing = self.storage.get_job(&req.job_id)?;
            if !existing.status.is_terminal() || self.queue.is_active(&req.job_id).await {
                return Err(CoreError::Validation(
                    "이미 실행 중인 작업은 완료되거나 중지된 뒤 다시 실행할 수 있습니다."
                        .to_string(),
                ));
            }
            let stored_req_json = self.storage.get_job_request_json(&req.job_id)?;
            let mut rerun_req: EnqueueDownloadRequest = stored_req_json
                .as_deref()
                .and_then(|j| serde_json::from_str(j).ok())
                .unwrap_or_else(|| EnqueueDownloadRequest {
                    v: PROTOCOL_VERSION,
                    url: Some(existing.url.clone()),
                    ..EnqueueDownloadRequest::default()
                });
            rerun_req.url = Some(existing.url.clone());
            rerun_req.urls.clear();
            // Retry bypasses download-archive (force re-download); CheckUpdates preserves archive.
            rerun_req.ignore_archive = req.action == JobControlAction::Retry;

            let globals = self.profiles.get_globals();
            let all_profiles = self.profiles.list_profiles();
            let base_overrides = JobOverrides::from(&rerun_req);
            let decision = route_url_with_hints(
                &existing.url,
                &all_profiles,
                rerun_req.site_profile_id.as_deref(),
                rerun_req.engine_override,
                rerun_req.force_generic,
                RouteHints {
                    live_from_start: rerun_req.live_from_start,
                    unsupported_site_mode: rerun_req.unsupported_site_mode,
                },
            );
            let mut eff = merge_config(
                &globals,
                decision.site_profile.as_ref(),
                &base_overrides,
                decision.force_generic,
            );
            eff.gallery_dl_extractors_dir = self.active_gallery_dl_extractors_dir();
        eff.streamlink_plugins_dir = self.active_streamlink_plugins_dir();
            let cookie_issue = self.check_cookie_requirement(&eff, decision.site_profile.as_ref());
            if let Some(issue) = &cookie_issue {
                if issue.blocking {
                    return Err(CoreError::Validation(issue.message.clone()));
                }
            }
            let cookie_file = eff
                .cookie_profile_id
                .as_deref()
                .and_then(|id| self.cookies.resolve_cookie_file(id));
            let archive_file = if eff.use_archive
                && !crate::runner::ytdlp::is_generic_manifest_url(&existing.url)
            {
                Some(self.storage.archive_path_for(&eff.site_key))
            } else {
                None
            };
            let request_json = serde_json::to_string(&rerun_req).ok();

            self.queue
                .submit(
                    existing.job_id.clone(),
                    existing.url.clone(),
                    decision.engine,
                    decision.routing_source,
                    decision.force_generic,
                    eff,
                    cookie_file,
                    archive_file,
                    request_json,
                    Some(existing.clone()),
                )
                .await?;

            let banner = if req.action == JobControlAction::Retry {
                "--- 강제 다시 받기 시작 (아카이브 무시) ---"
            } else {
                "--- 새 게시물 확인 / 이어받기 시작 (아카이브 유지) ---"
            };
            self.queue.log_system_warning(&req.job_id, banner);
            if let Some(issue) = &cookie_issue {
                self.queue.log_system_warning(&req.job_id, &issue.message);
            }

            let new_status = self.storage.get_job(&req.job_id)?.status;
            return Ok(ControlJobResponse {
                v: PROTOCOL_VERSION,
                job_id: req.job_id.clone(),
                action: req.action,
                status: new_status,
                new_job_id: Some(req.job_id.clone()),
                message: if req.action == JobControlAction::Retry {
                    format!("Re-running job {} in-place (force)", req.job_id)
                } else {
                    format!("Checking updates for job {} in-place", req.job_id)
                },
            });
        }

        let (status, message) = self.queue.control(&req.job_id, req.action).await?;
        Ok(ControlJobResponse {
            v: PROTOCOL_VERSION,
            job_id: req.job_id,
            action: req.action,
            status,
            new_job_id: None,
            message,
        })
    }

    // 5. Site profiles CRUD & runtime reload
    pub fn list_site_profiles(&self) -> Vec<SiteProfile> {
        self.profiles.list_profiles()
    }

    pub fn get_site_profile(&self, id: &str) -> CoreResult<SiteProfile> {
        self.profiles.get_profile(id)
    }

    pub fn upsert_site_profile(&self, profile: SiteProfile) -> CoreResult<SiteProfile> {
        self.profiles.upsert_profile(profile)
    }

    pub fn delete_site_profile(&self, id: &str) -> CoreResult<()> {
        self.profiles.delete_profile(id)
    }

    pub fn reload_site_profiles(&self) -> CoreResult<Vec<SiteProfile>> {
        self.profiles.reload()
    }

    pub fn ensure_default_site_profiles(&self) -> CoreResult<Vec<SiteProfile>> {
        self.profiles.ensure_default_profiles()
    }

    // 6. Cookie profile metadata management (raw cookie values never returned)
    pub fn list_cookie_profiles(&self) -> CoreResult<Vec<CookieProfileSummary>> {
        self.cookies.list_profiles()
    }

    pub fn upsert_cookie_profile(
        &self,
        req: UpsertCookieProfileRequest,
    ) -> CoreResult<CookieProfileSummary> {
        self.cookies
            .upsert_profile(&req.id, &req.filename, &req.netscape_content)
    }

    pub fn delete_cookie_profile(&self, id: &str) -> CoreResult<()> {
        self.cookies.delete_profile(id)
    }

    /// Write-only browser extension cookie sync endpoint (local HTTP RPC only; never exposed to MCP).
    /// Persists Netscape cookies into `app_data/cookies/<cookie_profile_id>.txt` and returns safe metadata only.
    pub fn sync_browser_cookies(
        &self,
        req: SyncBrowserCookiesRequest,
    ) -> CoreResult<SyncBrowserCookiesResponse> {
        let sanitize_domain_to_id = |raw: &str, one_time: bool| -> String {
            let trimmed = raw.trim();
            let host = url::Url::parse(trimmed)
                .ok()
                .and_then(|u| u.host_str().map(str::to_string))
                .unwrap_or_else(|| {
                    trimmed
                        .split('/')
                        .next()
                        .unwrap_or(trimmed)
                        .split(':')
                        .next()
                        .unwrap_or(trimmed)
                        .to_string()
                });
            let clean_host = host
                .trim()
                .trim_start_matches('.')
                .to_ascii_lowercase();
            let stripped = clean_host.strip_prefix("www.").unwrap_or(&clean_host);
            let mut slug = String::new();
            let mut prev_us = false;
            for ch in stripped.chars() {
                if ch.is_ascii_alphanumeric() {
                    slug.push(ch);
                    prev_us = false;
                } else if !prev_us && !slug.is_empty() {
                    slug.push('_');
                    prev_us = true;
                }
            }
            let slug = slug.trim_matches('_');
            if slug.is_empty() {
                if one_time {
                    "browser_once_synced".to_string()
                } else {
                    "browser_synced".to_string()
                }
            } else if one_time {
                format!("browser_once_{slug}")
            } else {
                format!("browser_{slug}")
            }
        };

        let profile_id = if let Some(explicit) = req
            .cookie_profile_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            crate::profile::validate_identifier(explicit, "cookie_profile_id")?;
            explicit.to_string()
        } else if let Some(dom) = req
            .domain
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            sanitize_domain_to_id(dom, req.one_time)
        } else {
            let parsed = auth::parse_netscape_cookies(&req.netscape_content);
            match parsed.domains.first() {
                Some(first_domain) => sanitize_domain_to_id(first_domain, req.one_time),
                None => {
                    if req.one_time {
                        "browser_once_synced".to_string()
                    } else {
                        "browser_synced".to_string()
                    }
                }
            }
        };

        let filename = format!("{profile_id}.txt");
        let cookie_summary =
            self.cookies
                .upsert_profile(&profile_id, &filename, &req.netscape_content)?;

        Ok(SyncBrowserCookiesResponse {
            v: PROTOCOL_VERSION,
            cookie_profile_id: profile_id,
            cookie_summary,
        })
    }

    /// Evaluates cookie status for a given site profile (domain-scoped when possible).
    /// Honors `cookie_source` (`InheritGlobal` -> `GlobalDefaults.default_cookie_profile_id`).
    /// Returns metadata only; raw cookie values are never returned.
    pub fn get_profile_cookie_summary(
        &self,
        profile_id: &str,
        cookie_profile_id: Option<&str>,
    ) -> CoreResult<Option<CookieProfileSummary>> {
        let profile = self.profiles.get_profile(profile_id).ok();
        let globals = self.profiles.get_globals();
        let effective_cid = cookie_profile_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| {
                profile.as_ref().and_then(|p| match p.network.effective_cookie_source() {
                    CookieSource::InheritGlobal => globals
                        .default_cookie_profile_id
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string),
                    CookieSource::Custom => p
                        .network
                        .cookie_profile_id
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string),
                    CookieSource::None => None,
                })
            });
        let Some(cid) = effective_cid else {
            return Ok(None);
        };
        let target_domains = profile
            .as_ref()
            .map(|p| auth::extract_domains_from_patterns(&p.match_patterns))
            .unwrap_or_default();
        if !target_domains.is_empty() {
            let scoped = self
                .cookies
                .get_profile_summary_for_domains(&cid, &target_domains)?;
            if scoped.cookie_count > 0 {
                return Ok(Some(scoped));
            }
        }
        Ok(Some(self.cookies.get_profile_summary(&cid)?))
    }

    /// Directly imports a local Netscape `cookies.txt` file for a specific site profile,
    /// optionally extracting only rows matching the profile's target domains, saves it
    /// as `cookies/<profile_id>.txt`, and links `profile.network.cookie_profile_id`.
    /// Security guardrail: returns only safe metadata, never raw cookie contents.
    pub fn import_profile_cookie(
        &self,
        req: ImportProfileCookieRequest,
    ) -> CoreResult<ImportProfileCookieResponse> {
        let mut profile = self.profiles.get_profile(&req.profile_id)?;
        let path_trimmed = req.file_path.trim();
        if path_trimmed.is_empty() {
            return Err(CoreError::Validation(
                "쿠키 파일 경로가 비어 있습니다.".to_string(),
            ));
        }
        let src_path = PathBuf::from(path_trimmed);
        if !src_path.is_file() {
            return Err(CoreError::NotFound(format!(
                "선택한 쿠키 파일을 찾을 수 없습니다: {}",
                src_path.display()
            )));
        }

        let raw_bytes = fs::read(&src_path)?;
        let raw_text = String::from_utf8_lossy(&raw_bytes).into_owned();
        let parsed_all = auth::parse_netscape_cookies(&raw_text);
        if parsed_all.rows.is_empty() {
            return Err(CoreError::Validation(
                "선택한 파일에 유효한 Netscape 쿠키 항목이 없습니다.".to_string(),
            ));
        }
        let original_cookie_count = parsed_all.rows.len();

        let target_domains = auth::extract_domains_from_patterns(&profile.match_patterns);
        let (content_to_save, filtered_domains) = if req.filter_by_profile_domains {
            if target_domains.is_empty() {
                return Err(CoreError::Validation(
                    "선택한 파일에 이 사이트 도메인용 쿠키가 없습니다".to_string(),
                ));
            }
            let (filtered, matched) =
                auth::filter_netscape_cookies_by_domains(&raw_text, &target_domains);
            if matched == 0 {
                return Err(CoreError::Validation(
                    "선택한 파일에 이 사이트 도메인용 쿠키가 없습니다".to_string(),
                ));
            }
            (filtered, target_domains)
        } else {
            (raw_text, Vec::new())
        };

        let display_filename = src_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("cookies.txt")
            .to_string();

        let cookie_summary =
            self.cookies
                .upsert_profile(&profile.id, &display_filename, &content_to_save)?;

        profile.network.cookie_source = Some(CookieSource::Custom);
        profile.network.cookie_profile_id = Some(profile.id.clone());
        let updated_profile = self.profiles.upsert_profile(profile)?;

        Ok(ImportProfileCookieResponse {
            v: PROTOCOL_VERSION,
            profile: updated_profile,
            cookie_summary,
            filtered_domains,
            original_cookie_count,
        })
    }

    // Global defaults & binary paths
    pub fn get_global_defaults(&self) -> GlobalDefaults {
        self.profiles.get_globals()
    }

    pub fn update_global_defaults(&self, next: GlobalDefaults) -> CoreResult<GlobalDefaults> {
        self.profiles.update_globals(next)
    }

    // Engine status & updater
    pub async fn check_engines(&self) -> Vec<EngineStatusInfo> {
        let globals = self.profiles.get_globals();
        updater::check_all_engines(&globals.binaries).await
    }

    pub async fn update_yt_dlp(
        &self,
        channel_override: Option<YtDlpUpdateChannel>,
    ) -> CoreResult<EngineUpdateResult> {
        let mut globals = self.profiles.get_globals();
        let channel = channel_override.unwrap_or(globals.ytdlp_update_channel);
        if let Some(ch) = channel_override {
            if ch != globals.ytdlp_update_channel {
                globals.ytdlp_update_channel = ch;
                globals = self.profiles.update_globals(globals)?;
            }
        }
        let tools_dir = resolve_tools_dir(&self.app_data_dir);
        let (res, installed_path) =
            updater::update_yt_dlp(&globals.binaries.yt_dlp, &tools_dir, channel).await?;
        if let Some(path) = installed_path {
            let mut latest = self.profiles.get_globals();
            latest.binaries.yt_dlp = path.to_string_lossy().to_string();
            let _ = self.profiles.update_globals(latest)?;
        }
        Ok(res)
    }

    pub async fn check_gallery_dl_update(
        &self,
        channel_override: Option<GalleryDlUpdateChannel>,
    ) -> CoreResult<EngineUpdateResult> {
        let globals = self.profiles.get_globals();
        let channel = channel_override.unwrap_or(globals.gallery_dl_update_channel);
        updater::check_gallery_dl_update(&globals.binaries.gallery_dl, channel).await
    }

    pub async fn update_gallery_dl(
        &self,
        channel_override: Option<GalleryDlUpdateChannel>,
    ) -> CoreResult<EngineUpdateResult> {
        let mut globals = self.profiles.get_globals();
        let channel = channel_override.unwrap_or(globals.gallery_dl_update_channel);
        if let Some(ch) = channel_override {
            if ch != globals.gallery_dl_update_channel {
                globals.gallery_dl_update_channel = ch;
                globals = self.profiles.update_globals(globals)?;
            }
        }
        let tools_dir = resolve_tools_dir(&self.app_data_dir);
        let (res, installed_path) =
            updater::update_gallery_dl(&globals.binaries.gallery_dl, &tools_dir, channel).await?;
        if let Some(path) = installed_path {
            let mut latest = self.profiles.get_globals();
            latest.binaries.gallery_dl = path.to_string_lossy().to_string();
            let _ = self.profiles.update_globals(latest)?;
        }
        Ok(res)
    }

    pub async fn update_deno(&self) -> CoreResult<EngineUpdateResult> {
        let globals = self.profiles.get_globals();
        let tools_dir = resolve_tools_dir(&self.app_data_dir);
        updater::update_deno(&globals.binaries.yt_dlp, &tools_dir).await
    }

    pub async fn update_streamlink(&self) -> CoreResult<EngineUpdateResult> {
        let globals = self.profiles.get_globals();
        let tools_dir = resolve_tools_dir(&self.app_data_dir);
        let (res, exe_path) =
            updater::update_streamlink(&globals.binaries.streamlink, &tools_dir).await?;
        let mut latest = self.profiles.get_globals();
        latest.binaries.streamlink = exe_path.to_string_lossy().to_string();
        let _ = self.profiles.update_globals(latest)?;
        Ok(res)
    }

    pub async fn download_ffmpeg(&self) -> CoreResult<EngineUpdateResult> {
        let globals = self.profiles.get_globals();
        let tools_dir = resolve_tools_dir(&self.app_data_dir);
        let (res, ffmpeg_dest, ffprobe_dest) = updater::download_ffmpeg(
            &globals.binaries.ffmpeg,
            &globals.binaries.ffprobe,
            &tools_dir,
        )
        .await?;
        let mut latest = self.profiles.get_globals();
        latest.binaries.ffmpeg = ffmpeg_dest.to_string_lossy().to_string();
        latest.binaries.ffprobe = ffprobe_dest.to_string_lossy().to_string();
        let _ = self.profiles.update_globals(latest)?;
        Ok(res)
    }

    pub async fn check_app_update(&self) -> CoreResult<AppUpdateInfo> {
        updater::check_app_update(env!("CARGO_PKG_VERSION")).await
    }

    pub async fn prepare_app_update(
        &self,
        current_exe_path: &Path,
    ) -> CoreResult<(AppUpdateApplyResult, PathBuf)> {
        updater::download_and_stage_app_update(env!("CARGO_PKG_VERSION"), current_exe_path).await
    }

    /// Runs an external `custom_cli` extractor against a test URL without downloading media,
    /// returning extracted metadata and item previews for immediate UI validation.
    pub async fn test_custom_cli_extractor(
        &self,
        req: TestCustomCliRequest,
    ) -> CoreResult<TestCustomCliResponse> {
        let url = req.url.trim().to_string();
        if url.is_empty() {
            return Err(CoreError::Validation(
                "테스트할 URL을 입력하세요.".to_string(),
            ));
        }
        let cookie_file = req
            .cookie_profile_id
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .and_then(|id| self.cookies.resolve_cookie_file(id));
        let input = CustomCliInput {
            v: PROTOCOL_VERSION,
            url,
            cookie_file: cookie_file.map(|p| p.to_string_lossy().to_string()),
            options: if req.options.is_null() {
                serde_json::json!({})
            } else {
                req.options
            },
        };
        let (out, cmd_line) =
            crate::runner::custom_cli::CustomCliRunner::run_extractor(&req.command, &req.args, &input)
                .await?;
        let first_item_url = out.items.first().map(|i| i.url.clone());
        let first_item_filename = out.items.first().and_then(|i| i.filename.clone());
        let item_count = out.items.len();
        let items_preview = out.items.into_iter().take(5).collect();
        Ok(TestCustomCliResponse {
            v: PROTOCOL_VERSION,
            title: out.title,
            uploader: out.uploader,
            item_count,
            first_item_url,
            first_item_filename,
            items_preview,
            command_line: cmd_line,
        })
    }

    /// 7. Export `v: 1` protocol JSON Schema via `schemars`.
    pub fn export_protocol_schema(&self, out_path: Option<&Path>) -> CoreResult<PathBuf> {
        let json = export_protocol_schema_json()
            .map_err(|e| CoreError::Internal(format!("schema generation failed: {e}")))?;
        let target = out_path
            .map(PathBuf::from)
            .unwrap_or_else(|| self.app_data_dir.join("protocol_schema.json"));
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&target, json)?;
        Ok(target)
    }

    pub fn db_journal_mode(&self) -> CoreResult<String> {
        self.storage.journal_mode()
    }

    pub async fn delete_job(&self, job_id: &str, delete_files: bool) -> CoreResult<()> {
        self.queue.cancel_if_active(job_id).await;
        if !delete_files {
            // Soft-hide from main list so download history tab retains the record.
            self.storage.set_job_list_hidden(job_id, true)?;
            return Ok(());
        }
        let removed = self.storage.delete_job(job_id)?;
        let globals = self.profiles.get_globals();
        let mut ids = extract_media_ids_from_url(&removed.url);
        for f in &removed.saved_files {
            let p = PathBuf::from(f);
            if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                if let (Some(l), Some(r)) = (stem.rfind('['), stem.rfind(']')) {
                    if r > l + 1 {
                        ids.push(stem[l + 1..r].to_string());
                    }
                }
            }
        }
        let _ = delete_job_saved_files(
            &removed.saved_files,
            &removed.output_dir,
            Path::new(&globals.download_root),
        );
        let site_key = removed
            .site_profile_id
            .as_deref()
            .unwrap_or("generic");
        let _ = self.storage.remove_archive_entries(site_key, &ids);
        Ok(())
    }

    pub fn clear_archives(&self) -> CoreResult<usize> {
        self.storage.clear_all_archives()
    }

    async fn active_site_set(&self) -> CoreResult<HashSet<String>> {
        // Gather async queue keys first so no SQLite Mutex guard crosses `.await`.
        let mut set = self.queue.active_site_keys().await;
        set.extend(self.storage.active_site_ids_in_db()?);
        Ok(set)
    }

    fn schedule_link_sets(&self) -> CoreResult<(HashSet<String>, HashSet<String>)> {
        let mut urls = HashSet::new();
        let mut job_ids = HashSet::new();
        for s in self.storage.list_schedules()? {
            let norm = normalize_job_url(&s.url);
            if !norm.is_empty() {
                urls.insert(norm);
            }
            if let Some(jid) = s.last_job_id.as_deref().filter(|id| !id.trim().is_empty()) {
                job_ids.insert(jid.to_string());
            }
        }
        Ok((urls, job_ids))
    }

    /// 8a. Site-grouped summary merging registered profiles, `history.db`, and `app_data/archives/`.
    pub async fn list_site_storage_summary(&self) -> CoreResult<ListSiteStorageSummaryResponse> {
        let active_sites = self.active_site_set().await?;
        let profiles = self.profiles.list_profiles();
        let profile_names: HashMap<String, String> = profiles
            .iter()
            .map(|p| (p.id.clone(), p.name.clone()))
            .collect();
        let history_stats = self.storage.site_history_stats()?;
        let archive_files = archive::list_archive_site_files(self.storage.archives_dir());

        let mut all_ids: BTreeSet<String> = BTreeSet::new();
        all_ids.extend(profile_names.keys().cloned());
        all_ids.extend(history_stats.keys().cloned());
        all_ids.extend(archive_files.keys().cloned());

        let mut sites = Vec::with_capacity(all_ids.len());
        let mut total_history_count = 0u64;
        let mut total_hidden_history_count = 0u64;
        let mut total_archive_entry_count = 0u64;
        let mut total_archive_bytes = 0u64;

        for site_id in all_ids {
            let display_name = profile_names
                .get(&site_id)
                .cloned()
                .unwrap_or_else(|| {
                    if site_id == "generic" {
                        "일반 / 미분류".to_string()
                    } else {
                        site_id.clone()
                    }
                });
            let h = history_stats.get(&site_id);
            let history_count = h.map(|s| s.history_count).unwrap_or(0);
            let hidden_history_count = h.map(|s| s.hidden_history_count).unwrap_or(0);
            let last_downloaded_at = h.and_then(|s| s.last_downloaded_at.clone());

            let (archive_format, archive_entry_count, archive_file_bytes) =
                match archive_files.get(&site_id) {
                    Some(path) => archive::inspect_archive_file(path)
                        .unwrap_or((archive::detect_archive_format(path), 0, 0)),
                    None => (ArchiveFormat::None, 0, 0),
                };

            total_history_count = total_history_count.saturating_add(history_count);
            total_hidden_history_count =
                total_hidden_history_count.saturating_add(hidden_history_count);
            total_archive_entry_count =
                total_archive_entry_count.saturating_add(archive_entry_count);
            total_archive_bytes = total_archive_bytes.saturating_add(archive_file_bytes);

            sites.push(SiteStorageSummary {
                has_active_jobs: active_sites.contains(&site_id),
                site_id,
                display_name,
                history_count,
                hidden_history_count,
                archive_entry_count,
                archive_file_bytes,
                archive_format,
                last_downloaded_at,
            });
        }

        sites.sort_by(|a, b| {
            let a_has = a.history_count > 0 || a.archive_entry_count > 0;
            let b_has = b.history_count > 0 || b.archive_entry_count > 0;
            b_has
                .cmp(&a_has)
                .then_with(|| b.last_downloaded_at.cmp(&a.last_downloaded_at))
                .then_with(|| a.display_name.to_lowercase().cmp(&b.display_name.to_lowercase()))
        });

        Ok(ListSiteStorageSummaryResponse {
            v: PROTOCOL_VERSION,
            sites,
            db_file_bytes: self.storage.db_file_bytes(),
            total_history_count,
            total_hidden_history_count,
            total_archive_entry_count,
            total_archive_bytes,
        })
    }

    /// 8b. Query download history (`history.db`), including soft-hidden jobs by default.
    pub fn query_download_history(
        &self,
        req: QueryDownloadHistoryRequest,
    ) -> CoreResult<QueryDownloadHistoryResponse> {
        let (total_count, rows) = self.storage.query_history_rows(&req)?;
        let (sched_urls, sched_job_ids) = self.schedule_link_sets()?;

        let items = rows
            .into_iter()
            .map(|row| {
                let norm = normalize_job_url(&row.summary.url);
                let linked_to_schedule =
                    sched_urls.contains(&norm) || sched_job_ids.contains(&row.summary.job_id);
                DownloadHistoryEntry {
                    job_id: row.summary.job_id,
                    url: row.summary.url,
                    site_id: row.site_id,
                    site_profile_id: row.summary.site_profile_id,
                    engine: row.summary.engine,
                    status: row.summary.status,
                    title: row.summary.title,
                    quality_label: row.summary.quality_label,
                    output_dir: row.summary.output_dir,
                    saved_file_count: row.summary.saved_files.len(),
                    skipped_count: row.summary.skipped_count,
                    list_hidden: row.list_hidden,
                    linked_to_schedule,
                    error_message: row.summary.error_message,
                    created_at: row.summary.created_at,
                    updated_at: row.summary.updated_at,
                    completed_at: row.summary.completed_at,
                }
            })
            .collect();

        Ok(QueryDownloadHistoryResponse {
            v: PROTOCOL_VERSION,
            total_count,
            items,
        })
    }

    /// 8c. Delete download history records. `delete_files` is strictly restricted to `SelectedIds`.
    pub async fn delete_download_history(
        &self,
        req: DeleteDownloadHistoryRequest,
    ) -> CoreResult<DeleteDownloadHistoryResponse> {
        if req.delete_files && !matches!(req.target, DeleteHistoryMode::SelectedIds { .. }) {
            return Err(CoreError::Validation(
                "일괄 정리에서는 디스크 파일을 삭제할 수 없습니다.".to_string(),
            ));
        }

        match req.target {
            DeleteHistoryMode::SelectedIds { job_ids } => {
                let unique_ids: Vec<String> = {
                    let mut seen = HashSet::new();
                    job_ids
                        .into_iter()
                        .map(|id| id.trim().to_string())
                        .filter(|id| !id.is_empty() && seen.insert(id.clone()))
                        .collect()
                };
                if unique_ids.is_empty() {
                    return Ok(DeleteDownloadHistoryResponse {
                        v: PROTOCOL_VERSION,
                        ..Default::default()
                    });
                }

                let jobs = self.storage.get_jobs_by_ids(&unique_ids)?;
                for job in &jobs {
                    if !job.status.is_terminal() || self.queue.is_active(&job.job_id).await {
                        return Err(CoreError::Validation(format!(
                            "실행 중인 작업 기록('{}')은 삭제할 수 없습니다.",
                            job.title.as_deref().unwrap_or(&job.url)
                        )));
                    }
                }

                let target_ids: Vec<String> = jobs.iter().map(|j| j.job_id.clone()).collect();
                let deleted_records = self.storage.delete_jobs_by_ids(&target_ids)?;
                let mut deleted_files = 0usize;
                if req.delete_files {
                    let globals = self.profiles.get_globals();
                    for job in &jobs {
                        deleted_files += delete_job_saved_files(
                            &job.saved_files,
                            &job.output_dir,
                            Path::new(&globals.download_root),
                        );
                    }
                }

                Ok(DeleteDownloadHistoryResponse {
                    v: PROTOCOL_VERSION,
                    deleted_records,
                    deleted_files,
                    skipped_scheduled: 0,
                    skipped_active: 0,
                })
            }

            DeleteHistoryMode::ByFilter {
                site_id,
                statuses,
                exclude_scheduled,
            } => {
                let target_statuses = if statuses.is_empty() {
                    vec![JobStatus::Completed, JobStatus::Failed, JobStatus::Cancelled]
                } else {
                    for st in &statuses {
                        if !st.is_terminal() {
                            return Err(CoreError::Validation(
                                "활성 상태 작업은 일괄 정리 대상으로 지정할 수 없습니다."
                                    .to_string(),
                            ));
                        }
                    }
                    statuses
                };
                let (candidates, skipped_active) = self
                    .storage
                    .list_terminal_jobs_for_bulk_delete(site_id.as_deref(), &target_statuses)?;
                let (sched_urls, sched_job_ids) = if exclude_scheduled {
                    self.schedule_link_sets()?
                } else {
                    (HashSet::new(), HashSet::new())
                };

                let mut to_delete = Vec::new();
                let mut skipped_scheduled = 0usize;
                for job in candidates {
                    if self.queue.is_active(&job.job_id).await {
                        continue;
                    }
                    let norm = normalize_job_url(&job.url);
                    if exclude_scheduled
                        && (sched_urls.contains(&norm) || sched_job_ids.contains(&job.job_id))
                    {
                        skipped_scheduled += 1;
                        continue;
                    }
                    to_delete.push(job.job_id);
                }
                let deleted_records = self.storage.delete_jobs_by_ids(&to_delete)?;
                Ok(DeleteDownloadHistoryResponse {
                    v: PROTOCOL_VERSION,
                    deleted_records,
                    deleted_files: 0,
                    skipped_scheduled,
                    skipped_active,
                })
            }

            DeleteHistoryMode::ClearSite {
                site_id,
                exclude_scheduled,
            } => {
                let sid = site_id.trim();
                if sid.is_empty() {
                    return Err(CoreError::Validation("site_id cannot be empty".to_string()));
                }
                let active_sites = self.active_site_set().await?;
                if active_sites.contains(sid) {
                    return Err(CoreError::Validation(format!(
                        "사이트 '{sid}'에 실행 중인 작업이 있어 기록을 비울 수 없습니다."
                    )));
                }
                let (candidates, skipped_active) = self.storage.list_terminal_jobs_for_bulk_delete(
                    Some(sid),
                    &[JobStatus::Completed, JobStatus::Failed, JobStatus::Cancelled],
                )?;
                let (sched_urls, sched_job_ids) = if exclude_scheduled {
                    self.schedule_link_sets()?
                } else {
                    (HashSet::new(), HashSet::new())
                };

                let mut to_delete = Vec::new();
                let mut skipped_scheduled = 0usize;
                for job in candidates {
                    if self.queue.is_active(&job.job_id).await {
                        continue;
                    }
                    let norm = normalize_job_url(&job.url);
                    if exclude_scheduled
                        && (sched_urls.contains(&norm) || sched_job_ids.contains(&job.job_id))
                    {
                        skipped_scheduled += 1;
                        continue;
                    }
                    to_delete.push(job.job_id);
                }
                let deleted_records = self.storage.delete_jobs_by_ids(&to_delete)?;
                Ok(DeleteDownloadHistoryResponse {
                    v: PROTOCOL_VERSION,
                    deleted_records,
                    deleted_files: 0,
                    skipped_scheduled,
                    skipped_active,
                })
            }
        }
    }

    /// 8d. Query deduplication archive entries (plain text or SQLite3, supports pasted URL matching).
    pub async fn query_archive_entries(
        &self,
        req: QueryArchiveEntriesRequest,
    ) -> CoreResult<QueryArchiveEntriesResponse> {
        let sid = req.site_id.trim();
        validate_identifier(sid, "site_id")?;
        let has_active_jobs = self.active_site_set().await?.contains(sid);
        let Some(path) = archive::resolve_archive_file(self.storage.archives_dir(), sid) else {
            return Ok(QueryArchiveEntriesResponse {
                v: PROTOCOL_VERSION,
                site_id: sid.to_string(),
                format: ArchiveFormat::None,
                total_count: 0,
                file_bytes: 0,
                has_active_jobs,
                matched_tokens: Vec::new(),
                entries: Vec::new(),
            });
        };
        let result = archive::query_archive_file(
            &path,
            sid,
            req.query.as_deref(),
            req.limit.unwrap_or(100),
            req.offset.unwrap_or(0),
        )?;
        Ok(QueryArchiveEntriesResponse {
            v: PROTOCOL_VERSION,
            site_id: sid.to_string(),
            format: result.format,
            total_count: result.total_count,
            file_bytes: result.file_bytes,
            has_active_jobs,
            matched_tokens: result.matched_tokens,
            entries: result.entries,
        })
    }

    /// 8e. Delete deduplication archive entries (never deletes media files on disk).
    /// Blocked if the site currently has any active download/post-processing job.
    pub async fn delete_archive_entries(
        &self,
        req: DeleteArchiveEntriesRequest,
    ) -> CoreResult<DeleteArchiveEntriesResponse> {
        let sid = req.site_id.trim();
        validate_identifier(sid, "site_id")?;
        if self.active_site_set().await?.contains(sid) {
            return Err(CoreError::Validation(format!(
                "사이트 '{sid}'에 실행 중인 작업이 있어 아카이브를 수정·삭제할 수 없습니다."
            )));
        }
        let Some(path) = archive::resolve_archive_file(self.storage.archives_dir(), sid) else {
            return Ok(DeleteArchiveEntriesResponse {
                v: PROTOCOL_VERSION,
                site_id: sid.to_string(),
                deleted_count: 0,
                remaining_count: 0,
                file_bytes: 0,
            });
        };
        let (deleted_count, remaining_count, file_bytes) =
            archive::delete_from_archive_file(&path, sid, &req.target)?;
        Ok(DeleteArchiveEntriesResponse {
            v: PROTOCOL_VERSION,
            site_id: sid.to_string(),
            deleted_count,
            remaining_count,
            file_bytes,
        })
    }

    /// 8f. Reclaims unused space in `history.db` using SQLite `VACUUM`.
    pub fn vacuum_history_db(&self) -> CoreResult<VacuumHistoryDbResponse> {
        let (before_bytes, after_bytes) = self.storage.vacuum_db()?;
        Ok(VacuumHistoryDbResponse {
            v: PROTOCOL_VERSION,
            before_bytes,
            after_bytes,
            reclaimed_bytes: before_bytes.saturating_sub(after_bytes),
        })
    }

    // ── Schedules (Live Watch & Periodic Sync) ────────────────────────────

    pub fn list_schedules(&self) -> CoreResult<Vec<ScheduleItem>> {
        self.storage.list_schedules()
    }

    pub fn list_schedules_response(&self) -> CoreResult<ListSchedulesResponse> {
        Ok(ListSchedulesResponse {
            v: PROTOCOL_VERSION,
            schedules: self.storage.list_schedules()?,
        })
    }

    pub fn get_schedule(&self, id: &str) -> CoreResult<ScheduleItem> {
        self.storage.get_schedule(id)
    }

    pub fn upsert_schedule(&self, req: UpsertScheduleRequest) -> CoreResult<ScheduleItem> {
        let existing = req
            .id
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .and_then(|id| self.storage.get_schedule(id).ok());
        let item = scheduler::build_schedule_item(req, existing)?;
        self.save_schedule_state(&item)?;
        Ok(item)
    }

    pub fn toggle_schedule(&self, id: &str, enabled: bool) -> CoreResult<ScheduleItem> {
        let mut item = self.storage.get_schedule(id)?;
        item.enabled = enabled;
        item.next_run_at = scheduler::compute_next_run_at(&item, chrono::Local::now())
            .map(|dt| dt.to_rfc3339());
        item.updated_at = chrono::Utc::now().to_rfc3339();
        if !enabled {
            item.last_status = Some("일시정지됨".to_string());
        }
        self.save_schedule_state(&item)?;
        Ok(item)
    }

    pub fn delete_schedule(&self, id: &str) -> CoreResult<()> {
        self.storage.delete_schedule(id)
    }

    pub async fn run_schedule_now(&self, id: &str) -> CoreResult<ScheduleItem> {
        scheduler::run_schedule_evaluation(self, id, true).await
    }

    pub(crate) fn save_schedule_state(&self, item: &ScheduleItem) -> CoreResult<()> {
        self.storage.upsert_schedule(item)?;
        let _ = self.schedule_tx.send(item.clone());
        Ok(())
    }

    pub async fn stop_all_jobs(&self) -> CoreResult<usize> {
        Ok(self.queue.stop_all().await)
    }

    pub async fn shutdown(&self) {
        if let Some(tx) = self.scheduler_stop_tx.lock().await.take() {
            let _ = tx.send(true);
        }
        self.queue.shutdown().await;
    }
}

struct CookieCheckResult {
    blocking: bool,
    badge: &'static str,
    message: String,
}

fn delete_job_saved_files(saved_files: &[String], output_dir: &str, download_root: &Path) -> usize {
    let mut deleted = 0usize;
    let mut candidate_dirs: HashSet<PathBuf> = HashSet::new();
    let root_norm = fs::canonicalize(download_root).unwrap_or_else(|_| download_root.to_path_buf());
    let out_root_opt = if !output_dir.trim().is_empty() {
        let od = PathBuf::from(output_dir.trim());
        Some(fs::canonicalize(&od).unwrap_or(od))
    } else {
        None
    };

    for raw in saved_files {
        let p = PathBuf::from(raw);
        if p.is_file() {
            if let Some(parent) = p.parent() {
                candidate_dirs.insert(parent.to_path_buf());
            }
            if fs::remove_file(&p).is_ok() {
                deleted += 1;
            }
        }
    }

    // Remove strictly empty subdirectories left behind inside `download_root` or `output_dir`.
    for dir in candidate_dirs {
        let mut cur = fs::canonicalize(&dir).unwrap_or(dir);
        for _ in 0..8 {
            let within_dl_root = cur.starts_with(&root_norm) && cur != root_norm;
            let within_out_dir = out_root_opt
                .as_ref()
                .map(|od| cur.starts_with(od) && cur != *od)
                .unwrap_or(false);
            if !within_dl_root && !within_out_dir {
                break;
            }
            let is_empty = fs::read_dir(&cur)
                .map(|mut it| it.next().is_none())
                .unwrap_or(false);
            if !is_empty {
                break;
            }
            if fs::remove_dir(&cur).is_err() {
                break;
            }
            match cur.parent() {
                Some(parent) => cur = parent.to_path_buf(),
                None => break,
            }
        }
    }
    deleted
}

fn extract_media_ids_from_url(url_str: &str) -> Vec<String> {
    let mut ids = Vec::new();
    if let Ok(parsed) = url::Url::parse(url_str) {
        for (k, v) in parsed.query_pairs() {
            if (k == "v" || k == "id" || k == "illust_id") && !v.trim().is_empty() {
                ids.push(v.trim().to_string());
            }
        }
        if let Some(last) = parsed.path_segments().and_then(|mut s| s.rfind(|seg| !seg.is_empty())) {
            ids.push(last.to_string());
        }
    }
    ids
}
