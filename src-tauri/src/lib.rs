use media_crawler_core::profile::{
    self, list_language_packs, resolve_lang_dir, GlobalDefaults, SiteProfile,
};
use media_crawler_core::protocol::{
    AppPathsInfo, AppUpdateApplyResult, AppUpdateInfo, CloseBehavior, ControlJobRequest,
    ControlJobResponse, CookieProfileSummary,
    CoreEvent, CoreEventPayload, DeleteArchiveEntriesRequest, DeleteArchiveEntriesResponse,
    DeleteDownloadHistoryRequest, DeleteDownloadHistoryResponse, EngineStatusInfo,
    EngineUpdateResult, EnqueueDownloadRequest, EnqueueDownloadResponse, GalleryDlUpdateChannel,
    ImportProfileCookieRequest, ImportProfileCookieResponse, InspectUrlRequest,
    InspectUrlResponse, JobControlAction, JobLogsResponse, JobStatus, JobSummary,
    LanguagePackInfo, ListJobsFilter, ListJobsResponse, ListSchedulesResponse,
    ListSiteStorageSummaryResponse, ProgressPayload, QueryArchiveEntriesRequest,
    QueryArchiveEntriesResponse, QueryDownloadHistoryRequest, QueryDownloadHistoryResponse,
    ScheduleItem, TestCustomCliRequest, TestCustomCliResponse, UpsertCookieProfileRequest,
    UpsertScheduleRequest, VacuumHistoryDbResponse, YtDlpUpdateChannel, PROTOCOL_VERSION,
};
use media_crawler_core::rpc_boundary::{
    load_or_create_persistent_rpc_token, rotate_persistent_rpc_token, CoreRpcDispatcher,
    HttpLocalRpcHandle, HttpLocalRpcServer,
};
use media_crawler_core::CoreService;
use serde::Serialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::menu::{MenuBuilder, MenuItemBuilder};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, Manager, State, WindowEvent};

const PROGRESS_THROTTLE_WINDOW: Duration = Duration::from_millis(90);

#[derive(Debug, Clone, PartialEq, Eq)]
struct ProgressPhaseSignature {
    mode: u8, // 0 = Determinate, 1 = Live
    indeterminate: bool,
    status_text: Option<String>,
    current_item: Option<u64>,
}

#[derive(Debug, Clone)]
struct ProgressThrottleEntry {
    last_emitted: Instant,
    last_phase: ProgressPhaseSignature,
}

struct CoreEventThrottle {
    window: Duration,
    entries: HashMap<String, ProgressThrottleEntry>,
}

impl CoreEventThrottle {
    fn new(window: Duration) -> Self {
        Self {
            window,
            entries: HashMap::new(),
        }
    }

    fn cleanup_if_terminal(&mut self, evt: &CoreEvent) {
        if matches!(
            evt.payload,
            CoreEventPayload::Completed { .. }
                | CoreEventPayload::Failed { .. }
                | CoreEventPayload::Cancelled { .. }
                | CoreEventPayload::Routed { .. }
                | CoreEventPayload::Analyzing { .. }
                | CoreEventPayload::PostProcess { .. }
        ) {
            self.entries.remove(&evt.job_id);
        }
    }

    fn should_emit(&mut self, evt: &CoreEvent, now: Instant) -> bool {
        match &evt.payload {
            CoreEventPayload::Progress { progress } => {
                let (is_complete, phase) = match progress {
                    ProgressPayload::Determinate {
                        percent,
                        indeterminate,
                        status_text,
                        current_item,
                        ..
                    } => (
                        percent.is_some_and(|p| p >= 100.0),
                        ProgressPhaseSignature {
                            mode: 0,
                            indeterminate: *indeterminate,
                            status_text: status_text.clone(),
                            current_item: *current_item,
                        },
                    ),
                    ProgressPayload::Live { .. } => (
                        false,
                        ProgressPhaseSignature {
                            mode: 1,
                            indeterminate: false,
                            status_text: None,
                            current_item: None,
                        },
                    ),
                };

                match self.entries.get_mut(&evt.job_id) {
                    None => {
                        self.entries.insert(
                            evt.job_id.clone(),
                            ProgressThrottleEntry {
                                last_emitted: now,
                                last_phase: phase,
                            },
                        );
                        true
                    }
                    Some(entry) => {
                        if is_complete
                            || entry.last_phase != phase
                            || now.saturating_duration_since(entry.last_emitted) >= self.window
                        {
                            entry.last_emitted = now;
                            entry.last_phase = phase;
                            true
                        } else {
                            false
                        }
                    }
                }
            }
            CoreEventPayload::Completed { .. }
            | CoreEventPayload::Failed { .. }
            | CoreEventPayload::Cancelled { .. }
            | CoreEventPayload::Routed { .. }
            | CoreEventPayload::Analyzing { .. }
            | CoreEventPayload::PostProcess { .. } => {
                self.entries.remove(&evt.job_id);
                true
            }
            _ => true,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct SavedWindowGeometry {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    maximized: bool,
}

struct AppState {
    core: Arc<CoreService>,
    app_data_dir: PathBuf,
    rpc_token: Mutex<String>,
    rpc_handle: Mutex<Option<HttpLocalRpcHandle>>,
    is_exiting: Arc<AtomicBool>,
    backend_shut_down: AtomicBool,
    saved_window: Mutex<Option<SavedWindowGeometry>>,
}

fn shutdown_backend(app_handle: &tauri::AppHandle) {
    let state = app_handle.state::<AppState>();
    if state.backend_shut_down.swap(true, Ordering::SeqCst) {
        return;
    }
    let taken = state.rpc_handle.lock().expect("rpc handle lock").take();
    if let Some(handle) = taken {
        handle.shutdown();
    }
    let core = state.core.clone();
    tauri::async_runtime::block_on(async move {
        core.shutdown().await;
    });
}

fn destroy_main_window_to_tray(app: &tauri::AppHandle) {
    let Some(win) = app.get_webview_window("main") else {
        return;
    };
    let scale = win.scale_factor().unwrap_or(1.0);
    let maximized = win.is_maximized().unwrap_or(false);
    let state = app.state::<AppState>();
    {
        let mut slot = state.saved_window.lock().expect("saved window lock");
        if !maximized || slot.is_none() {
            if let (Ok(pos), Ok(size)) = (win.outer_position(), win.inner_size()) {
                let logical_pos = pos.to_logical::<f64>(scale);
                let logical_size = size.to_logical::<f64>(scale);
                *slot = Some(SavedWindowGeometry {
                    x: logical_pos.x,
                    y: logical_pos.y,
                    width: logical_size.width.max(960.0),
                    height: logical_size.height.max(640.0),
                    maximized,
                });
            }
        } else if let Some(existing) = slot.as_mut() {
            existing.maximized = true;
        }
    }
    // Destroy the WebView2 window so msedgewebview2.exe exits and frees memory.
    let _ = win.destroy();
}

fn show_or_create_main_window(app: &tauri::AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
        return;
    }

    let saved = {
        let state = app.state::<AppState>();
        let geom = *state.saved_window.lock().expect("saved window lock");
        geom
    };

    let mut builder = if let Some(cfg) = app.config().app.windows.first() {
        match tauri::WebviewWindowBuilder::from_config(app, cfg) {
            Ok(b) => b,
            Err(_) => tauri::WebviewWindowBuilder::new(
                app,
                "main",
                tauri::WebviewUrl::App("index.html".into()),
            ),
        }
    } else {
        tauri::WebviewWindowBuilder::new(
            app,
            "main",
            tauri::WebviewUrl::App("index.html".into()),
        )
    };

    builder = builder.background_color(tauri::window::Color(15, 18, 23, 255));
    if let Some(geom) = saved {
        builder = builder
            .position(geom.x, geom.y)
            .inner_size(geom.width.max(960.0), geom.height.max(640.0));
        if geom.maximized {
            builder = builder.maximized(true);
        }
    }

    if let Ok(win) = builder.build() {
        let _ = win.show();
        let _ = win.set_focus();
    }
}

#[derive(Debug, Clone, Serialize)]
struct LocalRpcInfo {
    running: bool,
    host: String,
    port: u16,
    configured_port: u16,
    url: String,
    base_url: String,
    token: String,
    masked_token: String,
}

fn mask_token(token: &str) -> String {
    if token.len() <= 10 {
        return "••••••••".to_string();
    }
    format!("{}••••••••{}", &token[..6], &token[token.len() - 4..])
}

async fn bind_local_rpc(
    app_data_dir: &PathBuf,
    core: Arc<CoreService>,
    configured_port: u16,
    token: &str,
) -> Option<HttpLocalRpcHandle> {
    let dispatcher = Arc::new(CoreRpcDispatcher::new(core));
    match HttpLocalRpcServer::new(app_data_dir)
        .with_port(configured_port)
        .with_token(token)
        .start_bound(dispatcher.clone())
        .await
    {
        Ok(h) => Some(h),
        Err(_) if configured_port != 0 => HttpLocalRpcServer::new(app_data_dir)
            .with_port(0)
            .with_token(token)
            .start_bound(dispatcher)
            .await
            .ok(),
        Err(_) => None,
    }
}

fn err_str(e: media_crawler_core::CoreError) -> String {
    format!("[{}] {}", e.code(), e)
}

fn is_dir_writable(dir: &PathBuf) -> bool {
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(".cd_write_probe");
    if std::fs::write(&probe, b"ok").is_ok() {
        let _ = std::fs::remove_file(&probe);
        true
    } else {
        false
    }
}

fn os_local_app_data_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            if !local.trim().is_empty() {
                return PathBuf::from(local)
                    .join("Flumebox")
                    .join("app_data");
            }
        }
    }
    std::env::temp_dir()
        .join("Flumebox")
        .join("app_data")
}

/// Resolves `app_data`:
/// - Cargo dev runs (`target\debug` or `target\release` inside a workspace with `Cargo.toml`+`Tools`): `<workspace>/app_data`
/// - Standalone `.exe` runs: `<exe_dir>/app_data` if writable, else OS `%LOCALAPPDATA%\Flumebox\app_data`
fn resolve_app_data_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        let exe_str = exe.to_string_lossy().to_ascii_lowercase();
        let is_cargo_dev =
            exe_str.contains(r"\target\debug\") || exe_str.contains(r"\target\release\");

        if is_cargo_dev {
            let mut cur = exe.parent();
            for _ in 0..4 {
                if let Some(dir) = cur {
                    if dir.join("Cargo.toml").is_file() && dir.join("Tools").is_dir() {
                        return dir.join("app_data");
                    }
                    cur = dir.parent();
                } else {
                    break;
                }
            }
        }

        // Standalone .exe: prefer `<exe_dir>/app_data` when writable
        if let Some(exe_dir) = exe.parent() {
            let portable = exe_dir.join("app_data");
            if is_dir_writable(&portable) {
                return portable;
            }
        }
    }

    os_local_app_data_dir()
}

#[tauri::command]
fn get_app_paths(state: State<'_, AppState>) -> AppPathsInfo {
    state.core.app_paths()
}

#[tauri::command]
fn clear_archives(state: State<'_, AppState>) -> Result<usize, String> {
    state.core.clear_archives().map_err(err_str)
}

#[tauri::command]
async fn list_site_storage_summary(
    state: State<'_, AppState>,
) -> Result<ListSiteStorageSummaryResponse, String> {
    state.core.list_site_storage_summary().await.map_err(err_str)
}

#[tauri::command]
fn query_download_history(
    state: State<'_, AppState>,
    req: QueryDownloadHistoryRequest,
) -> Result<QueryDownloadHistoryResponse, String> {
    state.core.query_download_history(req).map_err(err_str)
}

#[tauri::command]
async fn delete_download_history(
    state: State<'_, AppState>,
    req: DeleteDownloadHistoryRequest,
) -> Result<DeleteDownloadHistoryResponse, String> {
    state.core.delete_download_history(req).await.map_err(err_str)
}

#[tauri::command]
async fn query_archive_entries(
    state: State<'_, AppState>,
    req: QueryArchiveEntriesRequest,
) -> Result<QueryArchiveEntriesResponse, String> {
    state.core.query_archive_entries(req).await.map_err(err_str)
}

#[tauri::command]
async fn delete_archive_entries(
    state: State<'_, AppState>,
    req: DeleteArchiveEntriesRequest,
) -> Result<DeleteArchiveEntriesResponse, String> {
    state.core.delete_archive_entries(req).await.map_err(err_str)
}

#[tauri::command]
fn vacuum_history_db(state: State<'_, AppState>) -> Result<VacuumHistoryDbResponse, String> {
    state.core.vacuum_history_db().map_err(err_str)
}

#[tauri::command]
async fn inspect_url(
    state: State<'_, AppState>,
    req: InspectUrlRequest,
) -> Result<InspectUrlResponse, String> {
    state.core.inspect_url(req).await.map_err(err_str)
}

#[tauri::command]
async fn enqueue_download(
    state: State<'_, AppState>,
    req: EnqueueDownloadRequest,
) -> Result<EnqueueDownloadResponse, String> {
    state.core.enqueue_download(req).await.map_err(err_str)
}

#[tauri::command]
fn list_jobs(
    state: State<'_, AppState>,
    filter: ListJobsFilter,
) -> Result<ListJobsResponse, String> {
    state.core.list_jobs(filter).map_err(err_str)
}

#[tauri::command]
fn get_job_status(state: State<'_, AppState>, job_id: String) -> Result<JobSummary, String> {
    state.core.get_job_status(&job_id).map_err(err_str)
}

#[tauri::command]
fn get_job_logs(state: State<'_, AppState>, job_id: String) -> Result<JobLogsResponse, String> {
    state.core.get_job_logs(&job_id).map_err(err_str)
}

#[tauri::command]
async fn control_job(
    state: State<'_, AppState>,
    req: ControlJobRequest,
) -> Result<ControlJobResponse, String> {
    state.core.control_job(req).await.map_err(err_str)
}

#[tauri::command]
async fn delete_job(
    state: State<'_, AppState>,
    job_id: String,
    delete_files: bool,
) -> Result<(), String> {
    state
        .core
        .delete_job(&job_id, delete_files)
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn stop_all_jobs(state: State<'_, AppState>) -> Result<usize, String> {
    state.core.stop_all_jobs().await.map_err(err_str)
}

#[tauri::command]
async fn retry_failed_jobs(state: State<'_, AppState>) -> Result<Vec<ControlJobResponse>, String> {
    let failed = state
        .core
        .list_jobs(ListJobsFilter {
            v: PROTOCOL_VERSION,
            status: Some(JobStatus::Failed),
            site_profile_id: None,
            engine: None,
            limit: Some(200),
        })
        .map_err(err_str)?;
    let mut results = Vec::new();
    for job in failed.jobs {
        if let Ok(r) = state
            .core
            .control_job(ControlJobRequest {
                v: PROTOCOL_VERSION,
                job_id: job.job_id,
                action: JobControlAction::Retry,
            })
            .await
        {
            results.push(r);
        }
    }
    Ok(results)
}

#[tauri::command]
fn list_site_profiles(state: State<'_, AppState>) -> Vec<SiteProfile> {
    state.core.list_site_profiles()
}

#[tauri::command]
fn get_site_profile(state: State<'_, AppState>, id: String) -> Result<SiteProfile, String> {
    state.core.get_site_profile(&id).map_err(err_str)
}

#[tauri::command]
fn upsert_site_profile(
    state: State<'_, AppState>,
    profile: SiteProfile,
) -> Result<SiteProfile, String> {
    state.core.upsert_site_profile(profile).map_err(err_str)
}

#[tauri::command]
fn delete_site_profile(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.core.delete_site_profile(&id).map_err(err_str)
}

#[tauri::command]
fn reload_site_profiles(state: State<'_, AppState>) -> Result<Vec<SiteProfile>, String> {
    state.core.reload_site_profiles().map_err(err_str)
}

#[tauri::command]
fn ensure_default_site_profiles(state: State<'_, AppState>) -> Result<Vec<SiteProfile>, String> {
    state.core.ensure_default_site_profiles().map_err(err_str)
}

#[tauri::command]
fn list_cookie_profiles(state: State<'_, AppState>) -> Result<Vec<CookieProfileSummary>, String> {
    state.core.list_cookie_profiles().map_err(err_str)
}

#[tauri::command]
fn upsert_cookie_profile(
    state: State<'_, AppState>,
    req: UpsertCookieProfileRequest,
) -> Result<CookieProfileSummary, String> {
    state.core.upsert_cookie_profile(req).map_err(err_str)
}

#[tauri::command]
fn delete_cookie_profile(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.core.delete_cookie_profile(&id).map_err(err_str)
}

#[tauri::command]
fn import_profile_cookie(
    state: State<'_, AppState>,
    req: ImportProfileCookieRequest,
) -> Result<ImportProfileCookieResponse, String> {
    state.core.import_profile_cookie(req).map_err(err_str)
}

#[tauri::command]
fn get_profile_cookie_summary(
    state: State<'_, AppState>,
    profile_id: String,
    cookie_profile_id: Option<String>,
) -> Result<Option<CookieProfileSummary>, String> {
    state
        .core
        .get_profile_cookie_summary(&profile_id, cookie_profile_id.as_deref())
        .map_err(err_str)
}

#[tauri::command]
fn get_global_defaults(state: State<'_, AppState>) -> GlobalDefaults {
    state.core.get_global_defaults()
}

fn build_local_rpc_info(state: &AppState) -> LocalRpcInfo {
    let configured_port = state.core.get_global_defaults().local_rpc_port;
    let token = state.rpc_token.lock().expect("rpc token lock").clone();
    let guard = state.rpc_handle.lock().expect("rpc handle lock");
    let (running, port) = match guard.as_ref() {
        Some(h) => (true, h.addr().port()),
        None => (false, 0),
    };
    let base_url = if running {
        format!("http://127.0.0.1:{port}")
    } else {
        format!("http://127.0.0.1:{configured_port}")
    };
    let url = format!("{base_url}/rpc");
    let masked_token = mask_token(&token);
    LocalRpcInfo {
        running,
        host: "127.0.0.1".to_string(),
        port,
        configured_port,
        url,
        base_url,
        token,
        masked_token,
    }
}

#[tauri::command]
fn get_local_rpc_info(state: State<'_, AppState>) -> LocalRpcInfo {
    build_local_rpc_info(&state)
}

#[tauri::command]
async fn rotate_local_rpc_token(state: State<'_, AppState>) -> Result<LocalRpcInfo, String> {
    let new_token = rotate_persistent_rpc_token(&state.app_data_dir).map_err(err_str)?;
    *state.rpc_token.lock().expect("rpc token lock") = new_token.clone();
    let configured_port = state.core.get_global_defaults().local_rpc_port;
    let old = state.rpc_handle.lock().expect("rpc handle lock").take();
    if let Some(h) = old {
        h.shutdown();
    }
    let rebound = bind_local_rpc(
        &state.app_data_dir,
        state.core.clone(),
        configured_port,
        &new_token,
    )
    .await;
    *state.rpc_handle.lock().expect("rpc handle lock") = rebound;
    Ok(build_local_rpc_info(&state))
}

#[tauri::command]
async fn change_local_rpc_port(
    state: State<'_, AppState>,
    port: u16,
) -> Result<LocalRpcInfo, String> {
    if port < 1024 {
        return Err("포트는 1024~65535 범위여야 합니다.".to_string());
    }
    let mut globals = state.core.get_global_defaults();
    globals.local_rpc_port = port;
    let saved = state.core.update_global_defaults(globals).map_err(err_str)?;
    let token = state.rpc_token.lock().expect("rpc token lock").clone();
    let old = state.rpc_handle.lock().expect("rpc handle lock").take();
    if let Some(h) = old {
        h.shutdown();
    }
    let rebound = bind_local_rpc(&state.app_data_dir, state.core.clone(), saved.local_rpc_port, &token).await;
    *state.rpc_handle.lock().expect("rpc handle lock") = rebound;
    Ok(build_local_rpc_info(&state))
}

#[tauri::command]
fn list_languages(state: State<'_, AppState>) -> Vec<LanguagePackInfo> {
    list_language_packs(&state.app_data_dir)
}

#[tauri::command]
fn load_language_pack(
    state: State<'_, AppState>,
    code: String,
) -> Result<serde_json::Value, String> {
    profile::load_language_pack(&state.app_data_dir, &code).map_err(err_str)
}

#[tauri::command]
fn get_lang_dir(state: State<'_, AppState>) -> String {
    let dir = resolve_lang_dir(&state.app_data_dir);
    let _ = std::fs::create_dir_all(&dir);
    dir.to_string_lossy().to_string()
}

#[tauri::command]
fn hide_to_tray(app: tauri::AppHandle) {
    destroy_main_window_to_tray(&app);
}

#[tauri::command]
fn exit_application(app: tauri::AppHandle, state: State<'_, AppState>) {
    state.is_exiting.store(true, Ordering::SeqCst);
    app.exit(0);
}

#[tauri::command]
fn set_close_behavior(
    state: State<'_, AppState>,
    behavior: CloseBehavior,
) -> Result<GlobalDefaults, String> {
    let mut globals = state.core.get_global_defaults();
    globals.close_behavior = behavior;
    state.core.update_global_defaults(globals).map_err(err_str)
}

#[tauri::command]
async fn update_global_defaults(
    state: State<'_, AppState>,
    next: GlobalDefaults,
) -> Result<GlobalDefaults, String> {
    let prev_port = state.core.get_global_defaults().local_rpc_port;
    let saved = state.core.update_global_defaults(next).map_err(err_str)?;
    if saved.local_rpc_port != prev_port {
        let token = state.rpc_token.lock().expect("rpc token lock").clone();
        let old = state.rpc_handle.lock().expect("rpc handle lock").take();
        if let Some(h) = old {
            h.shutdown();
        }
        let rebound = bind_local_rpc(
            &state.app_data_dir,
            state.core.clone(),
            saved.local_rpc_port,
            &token,
        )
        .await;
        *state.rpc_handle.lock().expect("rpc handle lock") = rebound;
    }
    Ok(saved)
}

#[tauri::command]
async fn check_engines(state: State<'_, AppState>) -> Result<Vec<EngineStatusInfo>, String> {
    Ok(state.core.check_engines().await)
}

#[tauri::command]
async fn update_yt_dlp(
    state: State<'_, AppState>,
    channel: Option<YtDlpUpdateChannel>,
) -> Result<EngineUpdateResult, String> {
    state.core.update_yt_dlp(channel).await.map_err(err_str)
}

#[tauri::command]
async fn check_gallery_dl_update(
    state: State<'_, AppState>,
    channel: Option<GalleryDlUpdateChannel>,
) -> Result<EngineUpdateResult, String> {
    state
        .core
        .check_gallery_dl_update(channel)
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn update_gallery_dl(
    state: State<'_, AppState>,
    channel: Option<GalleryDlUpdateChannel>,
) -> Result<EngineUpdateResult, String> {
    state.core.update_gallery_dl(channel).await.map_err(err_str)
}

#[tauri::command]
async fn update_deno(state: State<'_, AppState>) -> Result<EngineUpdateResult, String> {
    state.core.update_deno().await.map_err(err_str)
}

#[tauri::command]
async fn update_streamlink(state: State<'_, AppState>) -> Result<EngineUpdateResult, String> {
    state.core.update_streamlink().await.map_err(err_str)
}

#[tauri::command]
async fn download_ffmpeg(state: State<'_, AppState>) -> Result<EngineUpdateResult, String> {
    state.core.download_ffmpeg().await.map_err(err_str)
}

#[tauri::command]
async fn check_app_update(state: State<'_, AppState>) -> Result<AppUpdateInfo, String> {
    state.core.check_app_update().await.map_err(err_str)
}

#[tauri::command]
async fn apply_app_update(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<AppUpdateApplyResult, String> {
    let exe_path = std::env::current_exe().map_err(|e| e.to_string())?;
    let (res, script_path) = state
        .core
        .prepare_app_update(&exe_path)
        .await
        .map_err(err_str)?;

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        std::process::Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-WindowStyle",
                "Hidden",
                "-File",
            ])
            .arg(&script_path)
            .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP)
            .spawn()
            .map_err(|e| format!("업데이트 헬퍼 실행 실패: {e}"))?;
    }
    #[cfg(not(windows))]
    {
        let _ = script_path;
        return Err("자동 교체는 Windows 포터블 빌드에서만 지원됩니다.".to_string());
    }

    let app_handle = app.clone();
    state.is_exiting.store(true, Ordering::SeqCst);
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        app_handle.exit(0);
    });
    Ok(res)
}

#[tauri::command]
async fn test_custom_cli_extractor(
    state: State<'_, AppState>,
    req: TestCustomCliRequest,
) -> Result<TestCustomCliResponse, String> {
    state
        .core
        .test_custom_cli_extractor(req)
        .await
        .map_err(err_str)
}

#[tauri::command]
fn list_schedules(state: State<'_, AppState>) -> Result<ListSchedulesResponse, String> {
    state.core.list_schedules_response().map_err(err_str)
}

#[tauri::command]
fn upsert_schedule(
    state: State<'_, AppState>,
    req: UpsertScheduleRequest,
) -> Result<ScheduleItem, String> {
    state.core.upsert_schedule(req).map_err(err_str)
}

#[tauri::command]
fn toggle_schedule(
    state: State<'_, AppState>,
    id: String,
    enabled: bool,
) -> Result<ScheduleItem, String> {
    state.core.toggle_schedule(&id, enabled).map_err(err_str)
}

#[tauri::command]
fn delete_schedule(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.core.delete_schedule(&id).map_err(err_str)
}

#[tauri::command]
async fn run_schedule_now(
    state: State<'_, AppState>,
    id: String,
) -> Result<ScheduleItem, String> {
    state.core.run_schedule_now(&id).await.map_err(err_str)
}

#[tauri::command]
fn export_protocol_schema(state: State<'_, AppState>) -> Result<String, String> {
    state
        .core
        .export_protocol_schema(None)
        .map(|p| p.to_string_lossy().to_string())
        .map_err(err_str)
}

#[tauri::command]
fn open_path_in_explorer(path: String) -> Result<(), String> {
    let target = PathBuf::from(&path);
    #[cfg(windows)]
    {
        if target.is_file() {
            std::process::Command::new("explorer.exe")
                .arg(format!("/select,{}", target.to_string_lossy()))
                .spawn()
                .map_err(|e| format!("failed to open explorer: {e}"))?;
        } else {
            if !target.exists() {
                let _ = std::fs::create_dir_all(&target);
            }
            std::process::Command::new("explorer.exe")
                .arg(&target)
                .spawn()
                .map_err(|e| format!("failed to open explorer: {e}"))?;
        }
    }
    #[cfg(not(windows))]
    {
        let _ = target;
    }
    Ok(())
}

#[tauri::command]
async fn pick_file_dialog(
    title: Option<String>,
    filter_name: Option<String>,
    filter_pattern: Option<String>,
) -> Result<Option<String>, String> {
    tokio::task::spawn_blocking(move || {
        #[cfg(windows)]
        {
            use windows_sys::Win32::UI::Controls::Dialogs::{
                GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST,
                OPENFILENAMEW,
            };

            let to_wide_null = |s: &str| -> Vec<u16> {
                s.encode_utf16().chain(std::iter::once(0)).collect()
            };

            let fname = filter_name.unwrap_or_else(|| "실행 파일 (*.exe)".to_string());
            let fpat = filter_pattern.unwrap_or_else(|| "*.exe".to_string());
            let mut filter_buf: Vec<u16> = Vec::new();
            filter_buf.extend(fname.encode_utf16());
            filter_buf.push(0);
            filter_buf.extend(fpat.encode_utf16());
            filter_buf.push(0);
            filter_buf.extend("모든 파일 (*.*)".encode_utf16());
            filter_buf.push(0);
            filter_buf.extend("*.*".encode_utf16());
            filter_buf.push(0);
            filter_buf.push(0);

            let title_buf = to_wide_null(title.as_deref().unwrap_or("파일 선택"));
            let mut file_buf = vec![0u16; 1024];

            unsafe {
                let mut ofn: OPENFILENAMEW = std::mem::zeroed();
                ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
                ofn.lpstrFilter = filter_buf.as_ptr();
                ofn.lpstrFile = file_buf.as_mut_ptr();
                ofn.nMaxFile = file_buf.len() as u32;
                ofn.lpstrTitle = title_buf.as_ptr();
                ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;

                if GetOpenFileNameW(&mut ofn) != 0 {
                    let len = file_buf
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(file_buf.len());
                    Ok(Some(String::from_utf16_lossy(&file_buf[..len])))
                } else {
                    Ok(None)
                }
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (title, filter_name, filter_pattern);
            Ok(None)
        }
    })
    .await
    .map_err(|e| format!("dialog task failed: {e}"))?
}

#[tauri::command]
async fn pick_folder_dialog(title: Option<String>) -> Result<Option<String>, String> {
    tokio::task::spawn_blocking(move || {
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Com::{
                CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED,
            };
            use windows_sys::Win32::UI::Shell::{
                SHBrowseForFolderW, SHGetPathFromIDListW, BIF_EDITBOX, BIF_NEWDIALOGSTYLE,
                BIF_RETURNONLYFSDIRS, BROWSEINFOW,
            };

            let title_buf: Vec<u16> = title
                .as_deref()
                .unwrap_or("저장 폴더 선택")
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let mut path_buf = vec![0u16; 1024];

            unsafe {
                let hr = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
                let mut bi: BROWSEINFOW = std::mem::zeroed();
                bi.lpszTitle = title_buf.as_ptr();
                bi.ulFlags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE | BIF_EDITBOX;

                let pidl = SHBrowseForFolderW(&mut bi);
                let selected = if !pidl.is_null() {
                    let ok = SHGetPathFromIDListW(pidl, path_buf.as_mut_ptr());
                    CoTaskMemFree(pidl as *const _);
                    if ok != 0 {
                        let len = path_buf
                            .iter()
                            .position(|&c| c == 0)
                            .unwrap_or(path_buf.len());
                        Some(String::from_utf16_lossy(&path_buf[..len]))
                    } else {
                        None
                    }
                } else {
                    None
                };

                if hr >= 0 {
                    CoUninitialize();
                }
                Ok(selected)
            }
        }
        #[cfg(not(windows))]
        {
            let _ = title;
            Ok(None)
        }
    })
    .await
    .map_err(|e| format!("folder dialog task failed: {e}"))?
}

#[tauri::command]
fn read_clipboard_text() -> Option<String> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::DataExchange::{
            CloseClipboard, GetClipboardData, OpenClipboard,
        };
        use windows_sys::Win32::System::Memory::{GlobalLock, GlobalUnlock};
        const CF_UNICODETEXT: u32 = 13;

        unsafe {
            if OpenClipboard(std::ptr::null_mut()) == 0 {
                return None;
            }
            let handle = GetClipboardData(CF_UNICODETEXT);
            if handle.is_null() {
                CloseClipboard();
                return None;
            }
            let ptr = GlobalLock(handle) as *const u16;
            if ptr.is_null() {
                CloseClipboard();
                return None;
            }
            let mut len = 0usize;
            while *ptr.add(len) != 0 {
                len += 1;
                if len > 16384 {
                    break;
                }
            }
            let slice = std::slice::from_raw_parts(ptr, len);
            let text = String::from_utf16_lossy(slice);
            GlobalUnlock(handle);
            CloseClipboard();
            Some(text)
        }
    }
    #[cfg(not(windows))]
    {
        None
    }
}

fn percent_decode_utf8(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub fn run() {
    let app_data_dir = resolve_app_data_dir();
    let core = Arc::new(
        CoreService::open(&app_data_dir).expect("failed to initialize CoreService"),
    );
    let _ = core.export_protocol_schema(None);

    let rpc_token = load_or_create_persistent_rpc_token(&app_data_dir)
        .unwrap_or_else(|_| media_crawler_core::rpc_boundary::generate_rpc_token());
    let configured_port = core.get_global_defaults().local_rpc_port;
    let rpc_handle = tauri::async_runtime::block_on(bind_local_rpc(
        &app_data_dir,
        core.clone(),
        configured_port,
        &rpc_token,
    ));

    let core_for_events = core.clone();
    let core_for_sched = core.clone();
    tauri::Builder::default()
        .register_uri_scheme_protocol("asset", |_ctx, request| {
            let raw_path = request.uri().path().trim_start_matches('/');
            let decoded = percent_decode_utf8(raw_path);
            let path = PathBuf::from(&decoded);
            let mime = match path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .as_deref()
            {
                Some("jpg" | "jpeg") => "image/jpeg",
                Some("png") => "image/png",
                Some("webp") => "image/webp",
                Some("gif") => "image/gif",
                _ => {
                    return tauri::http::Response::builder()
                        .status(403)
                        .body(Vec::new())
                        .unwrap();
                }
            };
            match std::fs::read(&path) {
                Ok(bytes) => tauri::http::Response::builder()
                    .status(200)
                    .header("Content-Type", mime)
                    .header("Access-Control-Allow-Origin", "*")
                    .body(bytes)
                    .unwrap(),
                Err(_) => tauri::http::Response::builder()
                    .status(404)
                    .body(Vec::new())
                    .unwrap(),
            }
        })
        .manage(AppState {
            core,
            app_data_dir,
            rpc_token: Mutex::new(rpc_token),
            rpc_handle: Mutex::new(rpc_handle),
            is_exiting: Arc::new(AtomicBool::new(false)),
            backend_shut_down: AtomicBool::new(false),
            saved_window: Mutex::new(None),
        })
        .on_window_event(|window, event| {
            if window.label() == "main" {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    let state = window.state::<AppState>();
                    if state.is_exiting.load(Ordering::SeqCst) {
                        return;
                    }
                    match state.core.get_global_defaults().close_behavior {
                        CloseBehavior::Exit => {
                            state.is_exiting.store(true, Ordering::SeqCst);
                        }
                        CloseBehavior::MinimizeToTray => {
                            api.prevent_close();
                            destroy_main_window_to_tray(window.app_handle());
                        }
                        CloseBehavior::Ask => {
                            api.prevent_close();
                            let _ = window.emit("app-close-requested", ());
                        }
                    }
                }
            }
        })
        .setup(move |app| {
            let show_item = MenuItemBuilder::with_id("tray_show", "창 열기").build(app)?;
            let quit_item = MenuItemBuilder::with_id("tray_quit", "완전 종료").build(app)?;
            let tray_menu = MenuBuilder::new(app)
                .items(&[&show_item, &quit_item])
                .build()?;

            let mut tray_builder = TrayIconBuilder::with_id("main-tray")
                .menu(&tray_menu)
                .tooltip("Flumebox")
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "tray_show" => {
                        show_or_create_main_window(app);
                    }
                    "tray_quit" => {
                        let state = app.state::<AppState>();
                        state.is_exiting.store(true, Ordering::SeqCst);
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        show_or_create_main_window(tray.app_handle());
                    }
                });
            if let Some(icon) = app.default_window_icon().cloned() {
                tray_builder = tray_builder.icon(icon);
            }
            let _ = tray_builder.build(app)?;

            let handle = app.handle().clone();
            let mut rx = core_for_events.subscribe_events();
            tauri::async_runtime::spawn(async move {
                let mut throttle = CoreEventThrottle::new(PROGRESS_THROTTLE_WINDOW);
                loop {
                    match rx.recv().await {
                        Ok(evt) => {
                            if let Some(win) = handle.get_webview_window("main") {
                                if throttle.should_emit(&evt, Instant::now()) {
                                    let _ = win.emit("core-event", &evt);
                                }
                            } else {
                                throttle.cleanup_if_terminal(&evt);
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    }
                }
            });

            let sched_handle = app.handle().clone();
            let mut sched_rx = core_for_sched.subscribe_schedules();
            tauri::async_runtime::spawn(async move {
                core_for_sched.start_scheduler().await;
                loop {
                    match sched_rx.recv().await {
                        Ok(item) => {
                            if let Some(win) = sched_handle.get_webview_window("main") {
                                let _ = win.emit("schedule-updated", &item);
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    }
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            inspect_url,
            enqueue_download,
            list_jobs,
            get_job_status,
            get_job_logs,
            control_job,
            delete_job,
            stop_all_jobs,
            retry_failed_jobs,
            list_site_profiles,
            get_site_profile,
            upsert_site_profile,
            delete_site_profile,
            reload_site_profiles,
            ensure_default_site_profiles,
            list_cookie_profiles,
            upsert_cookie_profile,
            delete_cookie_profile,
            import_profile_cookie,
            get_profile_cookie_summary,
            get_global_defaults,
            update_global_defaults,
            get_local_rpc_info,
            rotate_local_rpc_token,
            change_local_rpc_port,
            list_languages,
            load_language_pack,
            get_lang_dir,
            hide_to_tray,
            exit_application,
            set_close_behavior,
            check_engines,
            update_yt_dlp,
            check_gallery_dl_update,
            update_gallery_dl,
            update_deno,
            update_streamlink,
            download_ffmpeg,
            check_app_update,
            apply_app_update,
            test_custom_cli_extractor,
            list_schedules,
            upsert_schedule,
            toggle_schedule,
            delete_schedule,
            run_schedule_now,
            export_protocol_schema,
            get_app_paths,
            clear_archives,
            list_site_storage_summary,
            query_download_history,
            delete_download_history,
            query_archive_entries,
            delete_archive_entries,
            vacuum_history_db,
            open_path_in_explorer,
            pick_file_dialog,
            pick_folder_dialog,
            read_clipboard_text,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app_handle, event| {
            match event {
                tauri::RunEvent::ExitRequested { api, .. } => {
                    let state = app_handle.state::<AppState>();
                    if !state.is_exiting.load(Ordering::SeqCst) {
                        api.prevent_exit();
                    }
                }
                tauri::RunEvent::Exit => {
                    shutdown_backend(app_handle);
                }
                _ => {}
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use media_crawler_core::protocol::FfmpegPreset;

    fn determinate_evt(
        job_id: &str,
        percent: Option<f64>,
        indeterminate: bool,
        status_text: Option<&str>,
        current_item: Option<u64>,
    ) -> CoreEvent {
        CoreEvent::new(
            job_id,
            CoreEventPayload::Progress {
                progress: ProgressPayload::Determinate {
                    percent,
                    speed_bps: Some(1024.0),
                    eta_sec: Some(10),
                    downloaded_bytes: Some(100),
                    total_bytes: Some(1000),
                    current_item,
                    total_items: Some(2),
                    current_filename: None,
                    indeterminate,
                    total_items_is_max: false,
                    status_text: status_text.map(str::to_string),
                },
            },
        )
    }

    fn live_evt(job_id: &str, elapsed_sec: u64) -> CoreEvent {
        CoreEvent::new(
            job_id,
            CoreEventPayload::Progress {
                progress: ProgressPayload::Live {
                    elapsed_sec,
                    recorded_bytes: elapsed_sec * 1000,
                    bitrate_bps: Some(8000.0),
                },
            },
        )
    }

    #[test]
    fn progress_throttle_limits_burst_per_job() {
        let mut throttle = CoreEventThrottle::new(Duration::from_millis(90));
        let t0 = Instant::now();

        assert!(throttle.should_emit(&determinate_evt("job-a", Some(10.0), false, None, Some(1)), t0));
        assert!(!throttle.should_emit(
            &determinate_evt("job-a", Some(15.0), false, None, Some(1)),
            t0 + Duration::from_millis(30)
        ));
        assert!(!throttle.should_emit(
            &determinate_evt("job-a", Some(20.0), false, None, Some(1)),
            t0 + Duration::from_millis(89)
        ));
        // Independent job passes immediately within job-a's window.
        assert!(throttle.should_emit(
            &determinate_evt("job-b", Some(5.0), false, None, Some(1)),
            t0 + Duration::from_millis(40)
        ));
        // Once 90ms has elapsed, job-a emits again.
        assert!(throttle.should_emit(
            &determinate_evt("job-a", Some(25.0), false, None, Some(1)),
            t0 + Duration::from_millis(90)
        ));
    }

    #[test]
    fn progress_throttle_passes_100_percent_phase_change_non_progress_and_cleans_up() {
        let mut throttle = CoreEventThrottle::new(Duration::from_millis(90));
        let t0 = Instant::now();

        assert!(throttle.should_emit(&determinate_evt("job-1", Some(10.0), false, None, Some(1)), t0));
        // Non-progress events always pass immediately without delay.
        assert!(throttle.should_emit(
            &CoreEvent::new(
                "job-1",
                CoreEventPayload::ItemSaved {
                    path: "a.jpg".to_string(),
                    item_index: 1,
                    total_items: Some(2),
                    skipped: false,
                },
            ),
            t0 + Duration::from_millis(5)
        ));
        assert!(throttle.should_emit(
            &CoreEvent::new(
                "job-1",
                CoreEventPayload::Log {
                    stream: "stdout".to_string(),
                    line: "ok".to_string(),
                },
            ),
            t0 + Duration::from_millis(6)
        ));
        assert!(throttle.should_emit(
            &CoreEvent::new(
                "job-1",
                CoreEventPayload::Metadata {
                    title: Some("title".to_string()),
                    thumbnail_url: None,
                },
            ),
            t0 + Duration::from_millis(7)
        ));
        // 100% passes immediately inside throttle window.
        assert!(throttle.should_emit(
            &determinate_evt("job-1", Some(100.0), false, None, Some(1)),
            t0 + Duration::from_millis(10)
        ));
        // Phase changes pass immediately inside throttle window.
        assert!(throttle.should_emit(
            &determinate_evt("job-1", Some(50.0), false, Some("sleep 3s"), Some(1)),
            t0 + Duration::from_millis(15)
        ));
        assert!(throttle.should_emit(
            &determinate_evt("job-1", None, true, Some("sleep 3s"), Some(1)),
            t0 + Duration::from_millis(20)
        ));
        assert!(throttle.should_emit(
            &determinate_evt("job-1", Some(10.0), false, None, Some(2)),
            t0 + Duration::from_millis(25)
        ));
        assert!(throttle.should_emit(&live_evt("job-1", 1), t0 + Duration::from_millis(30)));
        assert!(!throttle.should_emit(&live_evt("job-1", 2), t0 + Duration::from_millis(50)));

        // PostProcess passes immediately and clears throttle entry.
        assert!(throttle.should_emit(
            &CoreEvent::new(
                "job-1",
                CoreEventPayload::PostProcess {
                    stage: "remux".to_string(),
                    preset: FfmpegPreset::RemuxMkv,
                    percent: None,
                    speed_x: None,
                    eta_sec: None,
                    current_file: None,
                },
            ),
            t0 + Duration::from_millis(55)
        ));
        assert!(throttle.entries.is_empty());

        // Terminal events clean up entries for Completed, Failed, and Cancelled.
        for (idx, terminal) in [
            CoreEventPayload::Completed {
                saved_files: Vec::new(),
                total_items: 0,
                duration_ms: 100,
            },
            CoreEventPayload::Failed {
                code: "ERR".to_string(),
                message: "boom".to_string(),
                command_line: None,
            },
            CoreEventPayload::Cancelled {
                graceful: true,
                message: "stopped".to_string(),
            },
        ]
        .into_iter()
        .enumerate()
        {
            let jid = format!("term-{idx}");
            assert!(throttle.should_emit(&determinate_evt(&jid, Some(1.0), false, None, Some(1)), t0));
            assert!(throttle.should_emit(&CoreEvent::new(&jid, terminal), t0 + Duration::from_millis(5)));
        }
        assert!(throttle.entries.is_empty());
    }
}
