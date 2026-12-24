use async_trait::async_trait;
use chrono::Utc;
use rand::TryRng;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{watch, Mutex, OnceCell};
use uuid::Uuid;

use crate::error::{CoreError, CoreResult};
use crate::profile::{GlobalDefaults, SiteProfile};
use crate::protocol::{
    default_protocol_version, ApiError, ControlJobRequest, DeleteArchiveEntriesRequest,
    DeleteDownloadHistoryRequest, EnqueueDownloadRequest, GalleryDlUpdateChannel,
    ImportProfileCookieRequest, InspectUrlRequest, ListJobsFilter, QueryArchiveEntriesRequest,
    QueryDownloadHistoryRequest, SyncBrowserCookiesRequest, TestCustomCliRequest,
    UpsertCookieProfileRequest, UpsertScheduleRequest, YtDlpUpdateChannel, PROTOCOL_VERSION,
};
use crate::service::CoreService;

pub const RPC_STATE_FILENAME: &str = ".rpc_state.json";
pub const RPC_TOKEN_FILENAME: &str = ".rpc_token";
const MAX_HTTP_HEADER_BYTES: usize = 64 * 1024;
const MAX_HTTP_BODY_BYTES: usize = 16 * 1024 * 1024;

/// Local RPC envelope so an external MCP server or Python client can forward
/// live requests into a running GUI instance's `CoreService` queue.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RpcRequest {
    #[serde(default = "default_protocol_version")]
    pub v: u32,
    pub id: String,
    pub method: String,
    #[serde(default)]
    pub params: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RpcResponse {
    #[serde(default = "default_protocol_version")]
    pub v: u32,
    pub id: String,
    #[serde(default)]
    pub result: Option<serde_json::Value>,
    #[serde(default)]
    pub error: Option<ApiError>,
}

impl RpcResponse {
    pub fn ok(id: String, result: serde_json::Value) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            id,
            result: Some(result),
            error: None,
        }
    }

    pub fn err(id: String, err: CoreError) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            id,
            result: None,
            error: Some(ApiError {
                code: err.code().to_string(),
                message: err.to_string(),
            }),
        }
    }
}

/// Persisted at `app_data/.rpc_state.json` while the GUI HTTP JSON-RPC server is running.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RpcStateFile {
    #[serde(default = "default_protocol_version")]
    pub v: u32,
    pub host: String,
    pub port: u16,
    pub url: String,
    pub token: String,
    pub pid: u32,
    pub started_at: String,
}

pub fn rpc_state_path(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join(RPC_STATE_FILENAME)
}

pub fn read_rpc_state(app_data_dir: &Path) -> Option<RpcStateFile> {
    let path = rpc_state_path(app_data_dir);
    let raw = fs::read_to_string(path).ok()?;
    let text = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    serde_json::from_str::<RpcStateFile>(text).ok()
}

/// Generates a 256-bit cryptographically random hex authentication token.
pub fn generate_rpc_token() -> String {
    let mut bytes = [0u8; 32];
    rand::rngs::SysRng
        .try_fill_bytes(&mut bytes)
        .expect("OS RNG failed");
    let mut out = String::with_capacity(64);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Loads a persistent local HTTP RPC token from `app_data/.rpc_token`, creating one if absent.
/// Keeps browser extension pairing stable across GUI restarts.
pub fn load_or_create_persistent_rpc_token(app_data_dir: &Path) -> CoreResult<String> {
    fs::create_dir_all(app_data_dir)?;
    let path = app_data_dir.join(RPC_TOKEN_FILENAME);
    if let Ok(raw) = fs::read_to_string(&path) {
        let token = raw.strip_prefix('\u{feff}').unwrap_or(&raw).trim();
        if token.len() >= 32 && token.chars().all(|c| c.is_ascii_hexdigit()) {
            return Ok(token.to_string());
        }
    }
    let token = generate_rpc_token();
    fs::write(&path, &token)?;
    Ok(token)
}

/// Replaces `app_data/.rpc_token` with a newly generated 256-bit hex token.
pub fn rotate_persistent_rpc_token(app_data_dir: &Path) -> CoreResult<String> {
    fs::create_dir_all(app_data_dir)?;
    let path = app_data_dir.join(RPC_TOKEN_FILENAME);
    let token = generate_rpc_token();
    fs::write(&path, &token)?;
    Ok(token)
}

/// Transport abstraction implemented by `HttpLocalRpcServer` (`127.0.0.1`).
#[async_trait]
pub trait LocalRpcTransport: Send + Sync {
    async fn serve(&self, dispatcher: Arc<CoreRpcDispatcher>) -> CoreResult<()>;
}

/// Routes v1 RPC method names directly to `CoreService`.
pub struct CoreRpcDispatcher {
    service: Arc<CoreService>,
}

impl CoreRpcDispatcher {
    pub fn new(service: Arc<CoreService>) -> Self {
        Self { service }
    }

    pub fn service(&self) -> &Arc<CoreService> {
        &self.service
    }

    pub async fn dispatch(&self, req: RpcRequest) -> RpcResponse {
        let id = req.id.clone();
        match self.dispatch_inner(&req.method, req.params).await {
            Ok(val) => RpcResponse::ok(id, val),
            Err(err) => RpcResponse::err(id, err),
        }
    }

    async fn dispatch_inner(
        &self,
        method: &str,
        params: serde_json::Value,
    ) -> CoreResult<serde_json::Value> {
        let to_val = |v: serde_json::Value| Ok(v);
        match method {
            "ping" => to_val(serde_json::json!({
                "v": PROTOCOL_VERSION,
                "pong": true,
                "app_version": env!("CARGO_PKG_VERSION"),
            })),
            "inspect_url" => {
                let r: InspectUrlRequest = parse_params(params)?;
                let res = Box::pin(self.service.inspect_url(r)).await?;
                to_val(serde_json::to_value(res).map_err(ser_err)?)
            }
            "enqueue_download" => {
                let r: EnqueueDownloadRequest = parse_params(params)?;
                let res = Box::pin(self.service.enqueue_download(r)).await?;
                to_val(serde_json::to_value(res).map_err(ser_err)?)
            }
            "list_jobs" => {
                let f: ListJobsFilter = if params.is_null() {
                    ListJobsFilter::default()
                } else {
                    parse_params(params)?
                };
                let res = self.service.list_jobs(f)?;
                to_val(serde_json::to_value(res).map_err(ser_err)?)
            }
            "get_job_status" => {
                let p: JobIdParam = parse_params(params)?;
                let res = self.service.get_job_status(&p.job_id)?;
                to_val(serde_json::to_value(res).map_err(ser_err)?)
            }
            "get_job_logs" => {
                let p: JobIdParam = parse_params(params)?;
                let res = self.service.get_job_logs(&p.job_id)?;
                to_val(serde_json::to_value(res).map_err(ser_err)?)
            }
            "control_job" => {
                let r: ControlJobRequest = parse_params(params)?;
                let res = Box::pin(self.service.control_job(r)).await?;
                to_val(serde_json::to_value(res).map_err(ser_err)?)
            }
            "delete_job" => {
                let p: DeleteJobParam = parse_params(params)?;
                self.service.delete_job(&p.job_id, p.delete_files).await?;
                to_val(serde_json::json!({ "deleted": p.job_id }))
            }
            "stop_all_jobs" => {
                let count = self.service.stop_all_jobs().await?;
                to_val(serde_json::json!({ "stopped": count }))
            }
            "site_profiles.list" | "list_site_profiles" => {
                let res = self.service.list_site_profiles();
                to_val(serde_json::to_value(res).map_err(ser_err)?)
            }
            "site_profiles.get" | "get_site_profile" => {
                let p: IdParam = parse_params(params)?;
                let res = self.service.get_site_profile(&p.id)?;
                to_val(serde_json::to_value(res).map_err(ser_err)?)
            }
            "site_profiles.upsert" | "upsert_site_profile" => {
                let p: SiteProfile = parse_params(params)?;
                let res = self.service.upsert_site_profile(p)?;
                to_val(serde_json::to_value(res).map_err(ser_err)?)
            }
            "site_profiles.delete" | "delete_site_profile" => {
                let p: IdParam = parse_params(params)?;
                self.service.delete_site_profile(&p.id)?;
                to_val(serde_json::json!({ "deleted": p.id }))
            }
            "site_profiles.reload" | "reload_site_profiles" => {
                let res = self.service.reload_site_profiles()?;
                to_val(serde_json::to_value(res).map_err(ser_err)?)
            }
            "cookies.list" | "list_cookie_profiles" => {
                let res = self.service.list_cookie_profiles()?;
                to_val(serde_json::to_value(res).map_err(ser_err)?)
            }
            "cookies.upsert" => {
                let r: UpsertCookieProfileRequest = parse_params(params)?;
                let res = self.service.upsert_cookie_profile(r)?;
                to_val(serde_json::to_value(res).map_err(ser_err)?)
            }
            "cookies.import_profile" => {
                let r: ImportProfileCookieRequest = parse_params(params)?;
                let res = self.service.import_profile_cookie(r)?;
                to_val(serde_json::to_value(res).map_err(ser_err)?)
            }
            // Write-only browser extension cookie sync (strictly local HTTP RPC only; never exposed to MCP)
            "sync_browser_cookies" | "cookies.sync_browser" => {
                let r: SyncBrowserCookiesRequest = parse_params(params)?;
                let res = self.service.sync_browser_cookies(r)?;
                to_val(serde_json::to_value(res).map_err(ser_err)?)
            }
            "cookies.delete" => {
                let p: IdParam = parse_params(params)?;
                self.service.delete_cookie_profile(&p.id)?;
                to_val(serde_json::json!({ "deleted": p.id }))
            }
            "settings.get" => {
                let res = self.service.get_global_defaults();
                to_val(serde_json::to_value(res).map_err(ser_err)?)
            }
            "settings.update" => {
                let g: GlobalDefaults = parse_params(params)?;
                let res = self.service.update_global_defaults(g)?;
                to_val(serde_json::to_value(res).map_err(ser_err)?)
            }
            "engines.status" => {
                let res = self.service.check_engines().await;
                to_val(serde_json::to_value(res).map_err(ser_err)?)
            }
            "engines.update_ytdlp" => {
                let channel = match params.get("channel") {
                    Some(v) if !v.is_null() => {
                        Some(serde_json::from_value::<YtDlpUpdateChannel>(v.clone()).map_err(
                            |e| CoreError::Validation(format!("invalid yt-dlp channel: {e}")),
                        )?)
                    }
                    _ => None,
                };
                let res = Box::pin(self.service.update_yt_dlp(channel)).await?;
                to_val(serde_json::to_value(res).map_err(ser_err)?)
            }
            "engines.check_gallerydl" => {
                let channel = match params.get("channel") {
                    Some(v) if !v.is_null() => Some(
                        serde_json::from_value::<GalleryDlUpdateChannel>(v.clone()).map_err(
                            |e| CoreError::Validation(format!("invalid gallery-dl channel: {e}")),
                        )?,
                    ),
                    _ => None,
                };
                let res = self.service.check_gallery_dl_update(channel).await?;
                to_val(serde_json::to_value(res).map_err(ser_err)?)
            }
            "engines.update_gallerydl" => {
                let channel = match params.get("channel") {
                    Some(v) if !v.is_null() => Some(
                        serde_json::from_value::<GalleryDlUpdateChannel>(v.clone()).map_err(
                            |e| CoreError::Validation(format!("invalid gallery-dl channel: {e}")),
                        )?,
                    ),
                    _ => None,
                };
                let res = self.service.update_gallery_dl(channel).await?;
                to_val(serde_json::to_value(res).map_err(ser_err)?)
            }
            "engines.update_deno" => {
                let res = self.service.update_deno().await?;
                to_val(serde_json::to_value(res).map_err(ser_err)?)
            }
            "engines.update_streamlink" => {
                let res = self.service.update_streamlink().await?;
                to_val(serde_json::to_value(res).map_err(ser_err)?)
            }
            "engines.download_ffmpeg" => {
                let res = self.service.download_ffmpeg().await?;
                to_val(serde_json::to_value(res).map_err(ser_err)?)
            }
            "custom_cli.test" => {
                let r: TestCustomCliRequest = parse_params(params)?;
                let res = Box::pin(self.service.test_custom_cli_extractor(r)).await?;
                to_val(serde_json::to_value(res).map_err(ser_err)?)
            }
            "schedules.list" | "list_schedules" => {
                let res = self.service.list_schedules_response()?;
                to_val(serde_json::to_value(res).map_err(ser_err)?)
            }
            "schedules.get" | "get_schedule" => {
                let p: IdParam = parse_params(params)?;
                let res = self.service.get_schedule(&p.id)?;
                to_val(serde_json::to_value(res).map_err(ser_err)?)
            }
            "schedules.upsert" | "upsert_schedule" => {
                let r: UpsertScheduleRequest = parse_params(params)?;
                let res = self.service.upsert_schedule(r)?;
                to_val(serde_json::to_value(res).map_err(ser_err)?)
            }
            "schedules.toggle" | "toggle_schedule" => {
                let p: ToggleScheduleParam = parse_params(params)?;
                let res = self.service.toggle_schedule(&p.id, p.enabled)?;
                to_val(serde_json::to_value(res).map_err(ser_err)?)
            }
            "schedules.delete" | "delete_schedule" => {
                let p: IdParam = parse_params(params)?;
                self.service.delete_schedule(&p.id)?;
                to_val(serde_json::json!({ "deleted": p.id }))
            }
            "schedules.run_now" | "run_schedule_now" => {
                let p: IdParam = parse_params(params)?;
                let res = Box::pin(self.service.run_schedule_now(&p.id)).await?;
                to_val(serde_json::to_value(res).map_err(ser_err)?)
            }
            "schema.export" => {
                let out_path = params
                    .get("out")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .map(PathBuf::from);
                let path = self.service.export_protocol_schema(out_path.as_deref())?;
                to_val(serde_json::json!({ "path": path.to_string_lossy() }))
            }
            "storage.summary" | "list_site_storage_summary" => {
                let res = self.service.list_site_storage_summary().await?;
                to_val(serde_json::to_value(res).map_err(ser_err)?)
            }
            "history.query" | "query_download_history" => {
                let r: QueryDownloadHistoryRequest = if params.is_null() {
                    QueryDownloadHistoryRequest::default()
                } else {
                    parse_params(params)?
                };
                let res = self.service.query_download_history(r)?;
                to_val(serde_json::to_value(res).map_err(ser_err)?)
            }
            "history.delete" | "delete_download_history" => {
                let r: DeleteDownloadHistoryRequest = parse_params(params)?;
                let res = self.service.delete_download_history(r).await?;
                to_val(serde_json::to_value(res).map_err(ser_err)?)
            }
            "history.vacuum" | "vacuum_history_db" => {
                let res = self.service.vacuum_history_db()?;
                to_val(serde_json::to_value(res).map_err(ser_err)?)
            }
            "archives.list" | "query_archive_entries" => {
                let r: QueryArchiveEntriesRequest = parse_params(params)?;
                let res = self.service.query_archive_entries(r).await?;
                to_val(serde_json::to_value(res).map_err(ser_err)?)
            }
            "archives.delete" | "delete_archive_entries" => {
                let r: DeleteArchiveEntriesRequest = parse_params(params)?;
                let res = self.service.delete_archive_entries(r).await?;
                to_val(serde_json::to_value(res).map_err(ser_err)?)
            }
            other => Err(CoreError::NotFound(format!("unknown RPC method: {other}"))),
        }
    }
}

/// Loopback-only (`127.0.0.1`) HTTP JSON-RPC server secured with a per-session Bearer token.
pub struct HttpLocalRpcServer {
    app_data_dir: PathBuf,
    bind_port: u16,
    token_override: Option<String>,
}

impl HttpLocalRpcServer {
    pub fn new(app_data_dir: impl AsRef<Path>) -> Self {
        Self {
            app_data_dir: app_data_dir.as_ref().to_path_buf(),
            bind_port: 0,
            token_override: None,
        }
    }

    pub fn with_port(mut self, port: u16) -> Self {
        self.bind_port = port;
        self
    }

    pub fn with_token(mut self, token: impl Into<String>) -> Self {
        let t = token.into();
        self.token_override = if t.trim().is_empty() { None } else { Some(t) };
        self
    }

    /// Starts the HTTP JSON-RPC server in a background Tokio task, writes
    /// `app_data/.rpc_state.json`, and returns a handle that cleans up on shutdown/drop.
    pub async fn start(
        app_data_dir: impl AsRef<Path>,
        dispatcher: Arc<CoreRpcDispatcher>,
    ) -> CoreResult<HttpLocalRpcHandle> {
        Self::new(app_data_dir).start_bound(dispatcher).await
    }

    pub async fn start_bound(
        &self,
        dispatcher: Arc<CoreRpcDispatcher>,
    ) -> CoreResult<HttpLocalRpcHandle> {
        let listener = TcpListener::bind(("127.0.0.1", self.bind_port))
            .await
            .map_err(|e| CoreError::Network(format!("failed to bind local RPC port: {e}")))?;
        let addr = listener
            .local_addr()
            .map_err(|e| CoreError::Network(format!("failed to read local RPC addr: {e}")))?;

        let token = self
            .token_override
            .clone()
            .unwrap_or_else(generate_rpc_token);
        let state = RpcStateFile {
            v: PROTOCOL_VERSION,
            host: "127.0.0.1".to_string(),
            port: addr.port(),
            url: format!("http://127.0.0.1:{}/rpc", addr.port()),
            token: token.clone(),
            pid: std::process::id(),
            started_at: Utc::now().to_rfc3339(),
        };

        fs::create_dir_all(&self.app_data_dir)?;
        let state_path = rpc_state_path(&self.app_data_dir);
        let state_json = serde_json::to_string_pretty(&state)
            .map_err(|e| CoreError::Internal(e.to_string()))?;
        fs::write(&state_path, state_json)?;

        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let token_for_loop = token.clone();
        let handle_task = tokio::spawn(async move {
            accept_loop(listener, dispatcher, token_for_loop, shutdown_rx).await;
        });

        Ok(HttpLocalRpcHandle {
            addr,
            token,
            state_path,
            shutdown_tx,
            _task: Mutex::new(Some(handle_task)),
        })
    }
}

#[async_trait]
impl LocalRpcTransport for HttpLocalRpcServer {
    async fn serve(&self, dispatcher: Arc<CoreRpcDispatcher>) -> CoreResult<()> {
        let handle = self.start_bound(dispatcher).await?;
        let task_opt = handle._task.lock().await.take();
        if let Some(t) = task_opt {
            let _ = t.await;
        }
        Ok(())
    }
}

pub struct HttpLocalRpcHandle {
    addr: SocketAddr,
    token: String,
    state_path: PathBuf,
    shutdown_tx: watch::Sender<bool>,
    _task: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl HttpLocalRpcHandle {
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/rpc", self.addr.port())
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn state_path(&self) -> &Path {
        &self.state_path
    }

    pub fn shutdown(&self) {
        let _ = self.shutdown_tx.send(true);
        self.cleanup_state_file();
    }

    fn cleanup_state_file(&self) {
        if let Ok(raw) = fs::read_to_string(&self.state_path) {
            let text = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
            if let Ok(parsed) = serde_json::from_str::<RpcStateFile>(text) {
                if parsed.token == self.token {
                    let _ = fs::remove_file(&self.state_path);
                }
            }
        }
    }
}

impl Drop for HttpLocalRpcHandle {
    fn drop(&mut self) {
        let _ = self.shutdown_tx.send(true);
        self.cleanup_state_file();
    }
}

async fn accept_loop(
    listener: TcpListener,
    dispatcher: Arc<CoreRpcDispatcher>,
    token: String,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    loop {
        tokio::select! {
            res = listener.accept() => {
                match res {
                    Ok((stream, _peer)) => {
                        let disp = dispatcher.clone();
                        let tok = token.clone();
                        tokio::spawn(async move {
                            let _ = handle_http_connection(stream, disp, &tok).await;
                        });
                    }
                    Err(_) => break,
                }
            }
            changed = shutdown_rx.changed() => {
                if changed.is_err() || *shutdown_rx.borrow() {
                    break;
                }
            }
        }
    }
}

fn allowed_cors_origin(origin: Option<&str>) -> Option<&str> {
    let orig = origin?.trim();
    if orig.starts_with("chrome-extension://") || orig.starts_with("moz-extension://") {
        Some(orig)
    } else {
        None
    }
}

async fn handle_http_connection(
    mut stream: TcpStream,
    dispatcher: Arc<CoreRpcDispatcher>,
    expected_token: &str,
) -> std::io::Result<()> {
    let req = match read_http_request(&mut stream).await {
        Ok(Some(r)) => r,
        Ok(None) => return Ok(()),
        Err(msg) => {
            write_http_json(
                &mut stream,
                400,
                "Bad Request",
                &serde_json::json!({
                    "v": PROTOCOL_VERSION,
                    "error": { "code": "bad_request", "message": msg }
                }),
                None,
            )
            .await?;
            return Ok(());
        }
    };

    let origin_header = req.headers.get("origin").map(String::as_str);
    let cors_origin = allowed_cors_origin(origin_header);

    // Handle CORS preflight BEFORE Bearer token check (browsers never send Authorization on OPTIONS).
    if req.method == "OPTIONS" {
        if let Some(orig) = cors_origin {
            write_http_cors_preflight(&mut stream, orig).await?;
        } else {
            write_http_json(
                &mut stream,
                403,
                "Forbidden",
                &serde_json::json!({
                    "v": PROTOCOL_VERSION,
                    "error": { "code": "forbidden_origin", "message": "origin not allowed" }
                }),
                None,
            )
            .await?;
        }
        return Ok(());
    }

    // Strict Bearer token verification on every endpoint
    let auth_header = req
        .headers
        .get("authorization")
        .map(String::as_str)
        .unwrap_or("");
    let provided = auth_header
        .strip_prefix("Bearer ")
        .or_else(|| auth_header.strip_prefix("bearer "))
        .unwrap_or("");

    if !constant_time_eq(provided.as_bytes(), expected_token.as_bytes()) {
        write_http_json(
            &mut stream,
            401,
            "Unauthorized",
            &serde_json::json!({
                "v": PROTOCOL_VERSION,
                "error": { "code": "unauthorized", "message": "invalid or missing bearer token" }
            }),
            cors_origin,
        )
        .await?;
        return Ok(());
    }

    let path = req.path.split('?').next().unwrap_or("/");
    if req.method == "GET" && path == "/health" {
        write_http_json(
            &mut stream,
            200,
            "OK",
            &serde_json::json!({
                "v": PROTOCOL_VERSION,
                "status": "ok",
                "app_version": env!("CARGO_PKG_VERSION"),
            }),
            cors_origin,
        )
        .await?;
        return Ok(());
    }

    if req.method != "POST" || (path != "/rpc" && path != "/") {
        write_http_json(
            &mut stream,
            405,
            "Method Not Allowed",
            &serde_json::json!({
                "v": PROTOCOL_VERSION,
                "error": { "code": "method_not_allowed", "message": "use POST /rpc" }
            }),
            cors_origin,
        )
        .await?;
        return Ok(());
    }

    let rpc_req: RpcRequest = match serde_json::from_slice(&req.body) {
        Ok(r) => r,
        Err(e) => {
            write_http_json(
                &mut stream,
                400,
                "Bad Request",
                &RpcResponse::err(
                    String::new(),
                    CoreError::Validation(format!("invalid RPC request JSON: {e}")),
                ),
                cors_origin,
            )
            .await?;
            return Ok(());
        }
    };

    let rpc_resp = Box::pin(dispatcher.dispatch(rpc_req)).await;
    write_http_json(&mut stream, 200, "OK", &rpc_resp, cors_origin).await?;
    Ok(())
}

struct ParsedHttpRequest {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

async fn read_http_request(stream: &mut TcpStream) -> Result<Option<ParsedHttpRequest>, String> {
    let mut buf = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        let n = tokio::time::timeout(Duration::from_secs(10), stream.read(&mut chunk))
            .await
            .map_err(|_| "request read timed out".to_string())?
            .map_err(|e| format!("read error: {e}"))?;
        if n == 0 {
            if buf.is_empty() {
                return Ok(None);
            }
            return Err("unexpected EOF before HTTP headers completed".to_string());
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = find_header_end(&buf) {
            break pos;
        }
        if buf.len() > MAX_HTTP_HEADER_BYTES {
            return Err("HTTP headers too large".to_string());
        }
    };

    let header_text = std::str::from_utf8(&buf[..header_end])
        .map_err(|_| "non-UTF8 HTTP headers".to_string())?;
    let mut lines = header_text.split("\r\n");
    let request_line = lines.next().ok_or_else(|| "empty HTTP request".to_string())?;
    let mut rl_parts = request_line.split_whitespace();
    let method = rl_parts
        .next()
        .ok_or_else(|| "missing HTTP method".to_string())?
        .to_ascii_uppercase();
    let path = rl_parts
        .next()
        .ok_or_else(|| "missing HTTP path".to_string())?
        .to_string();

    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    let content_length: usize = headers
        .get("content-length")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0);
    if content_length > MAX_HTTP_BODY_BYTES {
        return Err("HTTP body exceeds limit".to_string());
    }

    let body_start = header_end + 4;
    let mut body = buf[body_start..].to_vec();
    while body.len() < content_length {
        let n = tokio::time::timeout(Duration::from_secs(15), stream.read(&mut chunk))
            .await
            .map_err(|_| "body read timed out".to_string())?
            .map_err(|e| format!("body read error: {e}"))?;
        if n == 0 {
            return Err("unexpected EOF while reading HTTP body".to_string());
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(content_length);

    Ok(Some(ParsedHttpRequest {
        method,
        path,
        headers,
        body,
    }))
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

async fn write_http_cors_preflight(stream: &mut TcpStream, origin: &str) -> std::io::Result<()> {
    let header = format!(
        "HTTP/1.1 204 No Content\r\n\
         Access-Control-Allow-Origin: {origin}\r\n\
         Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n\
         Access-Control-Allow-Headers: Authorization, Content-Type\r\n\
         Access-Control-Max-Age: 600\r\n\
         Vary: Origin\r\n\
         Content-Length: 0\r\n\
         Connection: close\r\n\r\n"
    );
    stream.write_all(header.as_bytes()).await?;
    stream.flush().await
}

async fn write_http_json<T: Serialize>(
    stream: &mut TcpStream,
    status_code: u16,
    reason: &str,
    payload: &T,
    cors_origin: Option<&str>,
) -> std::io::Result<()> {
    let body = serde_json::to_vec(payload).unwrap_or_else(|_| b"{}".to_vec());
    let cors_headers = match cors_origin {
        Some(orig) => format!(
            "Access-Control-Allow-Origin: {orig}\r\n\
             Access-Control-Allow-Headers: Authorization, Content-Type\r\n\
             Vary: Origin\r\n"
        ),
        None => String::new(),
    };
    let header = format!(
        "HTTP/1.1 {status_code} {reason}\r\n\
         Content-Type: application/json; charset=utf-8\r\n\
         {cors_headers}\
         Content-Length: {}\r\n\
         Connection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes()).await?;
    stream.write_all(&body).await?;
    stream.flush().await
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientTransportMode {
    LocalRpc,
    Headless,
}

/// Auto-fallback client shared by `crates/mcp` and `crates/cli`.
///
/// 1. Checks `app_data/.rpc_state.json` and attempts to call the live GUI HTTP JSON-RPC server.
/// 2. If the GUI is not running or does not respond, automatically falls back to an
///    in-process headless `CoreService` (SQLite WAL mode).
pub struct LocalOrHeadlessClient {
    app_data_dir: PathBuf,
    http: reqwest::Client,
    headless: OnceCell<Arc<CoreRpcDispatcher>>,
    force_headless: bool,
}

impl LocalOrHeadlessClient {
    pub fn new(app_data_dir: impl AsRef<Path>) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_millis(450))
            .timeout(Duration::from_secs(60))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            app_data_dir: app_data_dir.as_ref().to_path_buf(),
            http,
            headless: OnceCell::new(),
            force_headless: false,
        }
    }

    pub fn headless_only(mut self) -> Self {
        self.force_headless = true;
        self
    }

    pub fn app_data_dir(&self) -> &Path {
        &self.app_data_dir
    }

    async fn get_headless_dispatcher(&self) -> CoreResult<Arc<CoreRpcDispatcher>> {
        self.headless
            .get_or_try_init(|| async {
                let svc = Arc::new(CoreService::open(&self.app_data_dir)?);
                Ok(Arc::new(CoreRpcDispatcher::new(svc)))
            })
            .await
            .cloned()
    }

    /// Returns a direct headless `CoreService` reference (for streaming NDJSON events when no GUI is running).
    pub async fn headless_service(&self) -> CoreResult<Arc<CoreService>> {
        let disp = self.get_headless_dispatcher().await?;
        Ok(disp.service().clone())
    }

    /// Checks whether a live GUI RPC server is reachable right now.
    pub async fn is_local_rpc_alive(&self) -> bool {
        if self.force_headless {
            return false;
        }
        let Some(state) = read_rpc_state(&self.app_data_dir) else {
            return false;
        };
        let health_url = format!("http://{}:{}/health", state.host, state.port);
        match self
            .http
            .get(&health_url)
            .bearer_auth(&state.token)
            .timeout(Duration::from_millis(750))
            .send()
            .await
        {
            Ok(resp) => resp.status().is_success(),
            Err(_) => false,
        }
    }

    /// Invokes a v1 RPC method, preferring live GUI HTTP RPC and seamlessly falling back to headless CoreService.
    pub async fn call_with_mode(
        &self,
        method: &str,
        params: serde_json::Value,
    ) -> CoreResult<(serde_json::Value, ClientTransportMode)> {
        if !self.force_headless {
            if let Some(state) = read_rpc_state(&self.app_data_dir) {
                let req = RpcRequest {
                    v: PROTOCOL_VERSION,
                    id: Uuid::new_v4().to_string(),
                    method: method.to_string(),
                    params: params.clone(),
                };
                match self
                    .http
                    .post(&state.url)
                    .bearer_auth(&state.token)
                    .json(&req)
                    .send()
                    .await
                {
                    Ok(resp) if resp.status().is_success() => {
                        let rpc_resp: RpcResponse = resp
                            .json()
                            .await
                            .map_err(|e| CoreError::Network(format!("invalid RPC response: {e}")))?;
                        return match (rpc_resp.result, rpc_resp.error) {
                            (Some(val), None) => Ok((val, ClientTransportMode::LocalRpc)),
                            (_, Some(err)) => Err(api_error_to_core(err)),
                            (None, None) => Ok((serde_json::Value::Null, ClientTransportMode::LocalRpc)),
                        };
                    }
                    // 401/network failure indicates stale `.rpc_state.json` or closed GUI -> fallback
                    Ok(_) | Err(_) => {}
                }
            }
        }

        let dispatcher = self.get_headless_dispatcher().await?;
        let req = RpcRequest {
            v: PROTOCOL_VERSION,
            id: Uuid::new_v4().to_string(),
            method: method.to_string(),
            params,
        };
        let resp = Box::pin(dispatcher.dispatch(req)).await;
        match (resp.result, resp.error) {
            (Some(val), None) => Ok((val, ClientTransportMode::Headless)),
            (_, Some(err)) => Err(api_error_to_core(err)),
            (None, None) => Ok((serde_json::Value::Null, ClientTransportMode::Headless)),
        }
    }

    pub async fn call(
        &self,
        method: &str,
        params: serde_json::Value,
    ) -> CoreResult<serde_json::Value> {
        let (val, _) = Box::pin(self.call_with_mode(method, params)).await?;
        Ok(val)
    }

    pub async fn call_typed<T: for<'de> Deserialize<'de>>(
        &self,
        method: &str,
        params: serde_json::Value,
    ) -> CoreResult<T> {
        let val = self.call(method, params).await?;
        serde_json::from_value(val)
            .map_err(|e| CoreError::Internal(format!("failed to decode RPC response: {e}")))
    }
}

fn api_error_to_core(err: ApiError) -> CoreError {
    match err.code.as_str() {
        "validation_error" => CoreError::Validation(err.message),
        "not_found" => CoreError::NotFound(err.message),
        "unsupported_engine" => CoreError::UnsupportedEngine(err.message),
        "config_error" => CoreError::Config(err.message),
        "storage_error" => CoreError::Storage(err.message),
        "process_error" => CoreError::Process(err.message),
        "network_error" => CoreError::Network(err.message),
        "cancelled" => CoreError::Cancelled,
        _ => CoreError::Internal(format!("[{}] {}", err.code, err.message)),
    }
}

#[derive(Deserialize)]
struct JobIdParam {
    job_id: String,
}

#[derive(Deserialize)]
struct DeleteJobParam {
    job_id: String,
    #[serde(default)]
    delete_files: bool,
}

#[derive(Deserialize)]
struct IdParam {
    id: String,
}

#[derive(Deserialize)]
struct ToggleScheduleParam {
    id: String,
    enabled: bool,
}

fn parse_params<T: for<'de> Deserialize<'de>>(params: serde_json::Value) -> CoreResult<T> {
    serde_json::from_value(params)
        .map_err(|e| CoreError::Validation(format!("invalid RPC params: {e}")))
}

fn ser_err(e: serde_json::Error) -> CoreError {
    CoreError::Internal(e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotate_persistent_rpc_token_replaces_token_file() {
        let tmp = tempfile::tempdir().unwrap();
        let initial = load_or_create_persistent_rpc_token(tmp.path()).unwrap();
        assert_eq!(initial.len(), 64);
        assert!(initial.chars().all(|c| c.is_ascii_hexdigit()));

        let rotated = rotate_persistent_rpc_token(tmp.path()).unwrap();
        assert_eq!(rotated.len(), 64);
        assert!(rotated.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(initial, rotated);

        let reloaded = load_or_create_persistent_rpc_token(tmp.path()).unwrap();
        assert_eq!(reloaded, rotated);
    }
}
