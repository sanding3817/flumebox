use media_crawler_core::protocol::PROTOCOL_VERSION;
use media_crawler_core::rpc_boundary::LocalOrHeadlessClient;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};

pub const DEFAULT_MCP_PROTOCOL_VERSION: &str = "2024-11-05";

#[derive(Debug, Deserialize)]
pub struct JsonRpcRequest {
    pub jsonrpc: Option<String>,
    #[serde(default)]
    pub id: Option<Value>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct JsonRpcError {
    pub code: i64,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct JsonRpcResponse {
    pub jsonrpc: String,
    pub id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<JsonRpcError>,
}

impl JsonRpcResponse {
    pub fn ok(id: Value, result: Value) -> Self {
        Self {
            jsonrpc: "2.0".to_string(),
            id,
            result: Some(result),
            error: None,
        }
    }

    pub fn err(id: Value, code: i64, message: impl Into<String>) -> Self {
        Self {
            jsonrpc: "2.0".to_string(),
            id,
            result: None,
            error: Some(JsonRpcError {
                code,
                message: message.into(),
                data: None,
            }),
        }
    }
}

pub struct McpServer {
    client: Arc<LocalOrHeadlessClient>,
}

impl McpServer {
    pub fn new(app_data_dir: impl Into<PathBuf>) -> Self {
        Self {
            client: Arc::new(LocalOrHeadlessClient::new(app_data_dir.into())),
        }
    }

    pub fn with_client(client: Arc<LocalOrHeadlessClient>) -> Self {
        Self { client }
    }

    pub fn tool_definitions() -> Vec<Value> {
        vec![
            json!({
                "name": "inspect_url",
                "description": "Inspect a URL before downloading: returns matched site profile, chosen engine, estimated output folder, cookie warnings, and (when fetch_metadata is true) live title, uploader, item count, and available formats.",
                "inputSchema": {
                    "type": "object",
                    "required": ["url"],
                    "properties": {
                        "url": { "type": "string", "description": "Target media or profile URL" },
                        "site_profile_id": { "type": "string", "description": "Optional explicit site profile ID" },
                        "engine_override": { "type": "string", "enum": ["yt-dlp", "gallery-dl", "custom_cli", "streamlink"] },
                        "force_generic": { "type": "boolean", "default": false },
                        "unsupported_site_mode": { "type": "boolean", "default": false },
                        "custom_referer": { "type": "string" },
                        "live_from_start": { "type": "boolean", "default": false },
                        "impersonate": { "type": "string" },
                        "pot_provider_args": { "type": "string" },
                        "extractor_args": { "type": "string" },
                        "cookie_profile_id": { "type": "string", "description": "Cookie profile ID reference (never raw cookie text)" },
                        "proxy": { "type": "string" },
                        "fetch_metadata": { "type": "boolean", "default": true }
                    }
                }
            }),
            json!({
                "name": "enqueue_download",
                "description": "Enqueue one or more URLs for download. Automatically forwards into a running GUI instance if available, or runs via headless CoreService.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "url": { "type": "string", "description": "Single URL to download" },
                        "urls": { "type": "array", "items": { "type": "string" }, "description": "List of URLs to download" },
                        "site_profile_id": { "type": "string" },
                        "engine_override": { "type": "string", "enum": ["yt-dlp", "gallery-dl", "custom_cli", "streamlink"] },
                        "quality_preset": { "type": "string", "enum": ["inherit", "best", "p2160", "p1440", "p1080", "p720", "p480", "audio_only", "custom"] },
                        "preferred_codec": { "type": "string", "enum": ["auto", "h264_mp4", "av1", "vp9"] },
                        "audio_quality": { "type": "string", "enum": ["best", "aac_m4a", "abr128", "abr64"] },
                        "audio_format": { "type": "string", "enum": ["best", "mp3", "m4a", "opus", "flac"] },
                        "custom_format_expr": { "type": "string" },
                        "ffmpeg_preset": { "type": "string", "enum": ["none", "mp4_faststart", "remux_mkv", "extract_audio_mp3", "custom"] },
                        "force_generic": { "type": "boolean", "default": false },
                        "unsupported_site_mode": { "type": "boolean", "default": false },
                        "custom_referer": { "type": "string" },
                        "live_from_start": { "type": "boolean", "default": false },
                        "embed_metadata": { "type": "boolean" },
                        "embed_thumbnail": { "type": "boolean" },
                        "embed_chapters": { "type": "boolean" },
                        "embed_subs": { "type": "boolean" },
                        "sub_langs": { "type": "string" },
                        "write_info_json": { "type": "boolean" },
                        "impersonate": { "type": "string" },
                        "pot_provider_args": { "type": "string" },
                        "ignore_archive": { "type": "boolean", "default": false },
                        "extractor_args": { "type": "string" },
                        "output_dir": { "type": "string" },
                        "filename_suffix": { "type": "string" },
                        "cookie_profile_id": { "type": "string" },
                        "proxy": { "type": "string" },
                        "max_items": { "type": "integer", "minimum": 1, "description": "Maximum number of items/posts to download" },
                        "date_after": { "type": "string", "description": "Only download items on/after this date (YYYY-MM-DD)" },
                        "extra_args": { "type": "array", "items": { "type": "string" } }
                    }
                }
            }),
            json!({
                "name": "list_jobs",
                "description": "List download jobs from history/queue with optional status, site profile, engine, and limit filters.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "status": { "type": "string", "enum": ["queued", "analyzing", "running", "post_processing", "paused", "completed", "failed", "cancelled"] },
                        "site_profile_id": { "type": "string" },
                        "engine": { "type": "string", "enum": ["yt-dlp", "gallery-dl", "custom_cli", "streamlink"] },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 1000 }
                    }
                }
            }),
            json!({
                "name": "get_job_status",
                "description": "Get detailed current status, progress, saved files, output directory, and error message for a single job.",
                "inputSchema": {
                    "type": "object",
                    "required": ["job_id"],
                    "properties": {
                        "job_id": { "type": "string" }
                    }
                }
            }),
            json!({
                "name": "get_job_logs",
                "description": "Get the exact executed CLI command line (with cookies redacted) and stdout/stderr logs for a job to diagnose failures and self-heal.",
                "inputSchema": {
                    "type": "object",
                    "required": ["job_id"],
                    "properties": {
                        "job_id": { "type": "string" }
                    }
                }
            }),
            json!({
                "name": "control_job",
                "description": "Control an existing job: pause, resume, graceful_stop (saves live .ts recording cleanly), force_kill, retry (force re-download), or check_updates.",
                "inputSchema": {
                    "type": "object",
                    "required": ["job_id", "action"],
                    "properties": {
                        "job_id": { "type": "string" },
                        "action": { "type": "string", "enum": ["pause", "resume", "graceful_stop", "force_kill", "retry", "check_updates"] }
                    }
                }
            }),
            json!({
                "name": "list_site_profiles",
                "description": "List all configured site profiles from app_data/sites/*/profile.json.",
                "inputSchema": {
                    "type": "object",
                    "properties": {}
                }
            }),
            json!({
                "name": "get_site_profile",
                "description": "Get a single site profile configuration by ID.",
                "inputSchema": {
                    "type": "object",
                    "required": ["id"],
                    "properties": {
                        "id": { "type": "string" }
                    }
                }
            }),
            json!({
                "name": "upsert_site_profile",
                "description": "Create or update a site profile (sites/<id>/profile.json) to fix routing, rate limits, extractor args, custom_cli, or cookie_profile_id references.",
                "inputSchema": {
                    "type": "object",
                    "required": ["profile"],
                    "properties": {
                        "profile": {
                            "type": "object",
                            "description": "Full SiteProfile v1 JSON object"
                        }
                    }
                }
            }),
            json!({
                "name": "delete_site_profile",
                "description": "Delete a site profile by ID.",
                "inputSchema": {
                    "type": "object",
                    "required": ["id"],
                    "properties": {
                        "id": { "type": "string" }
                    }
                }
            }),
            json!({
                "name": "reload_site_profiles",
                "description": "Reload all site profiles and global defaults from disk.",
                "inputSchema": {
                    "type": "object",
                    "properties": {}
                }
            }),
            json!({
                "name": "list_cookie_profiles",
                "description": "List available cookie profile metadata (id, domains, cookie_count, expiry, status). Raw cookie values and session tokens are never exposed.",
                "inputSchema": {
                    "type": "object",
                    "properties": {}
                }
            }),
            json!({
                "name": "list_schedules",
                "description": "List all scheduled live-stream watchers and periodic sync tasks.",
                "inputSchema": {
                    "type": "object",
                    "properties": {}
                }
            }),
            json!({
                "name": "upsert_schedule",
                "description": "Create or update a scheduled live-watch (interval_minutes + optional active_start_time/active_end_time) or periodic sync (daily/weekly).",
                "inputSchema": {
                    "type": "object",
                    "required": ["name", "url", "kind", "interval_kind"],
                    "properties": {
                        "id": { "type": "string" },
                        "name": { "type": "string" },
                        "url": { "type": "string" },
                        "kind": { "type": "string", "enum": ["live_watch", "periodic_sync"] },
                        "enabled": { "type": "boolean", "default": true },
                        "interval_kind": { "type": "string", "enum": ["interval_minutes", "daily", "weekly"] },
                        "interval_minutes": { "type": "integer", "minimum": 1, "maximum": 1440 },
                        "time_of_day": { "type": "string", "description": "HH:MM (24-hour local time) for daily/weekly" },
                        "weekday": { "type": "integer", "minimum": 0, "maximum": 6, "description": "0=Mon..6=Sun for weekly" },
                        "active_start_time": { "type": "string", "description": "Optional HH:MM window start" },
                        "active_end_time": { "type": "string", "description": "Optional HH:MM window end (supports overnight e.g. 20:00~03:00)" },
                        "max_items": { "type": "integer", "minimum": 1 }
                    }
                }
            }),
            json!({
                "name": "delete_schedule",
                "description": "Delete a schedule by ID.",
                "inputSchema": {
                    "type": "object",
                    "required": ["id"],
                    "properties": { "id": { "type": "string" } }
                }
            }),
            json!({
                "name": "run_schedule_now",
                "description": "Trigger an immediate live-check or periodic sync evaluation for a schedule ID.",
                "inputSchema": {
                    "type": "object",
                    "required": ["id"],
                    "properties": { "id": { "type": "string" } }
                }
            }),
        ]
    }

    pub fn resource_definitions() -> Vec<Value> {
        vec![
            json!({
                "uri": "profiles://all",
                "name": "All Site Profiles",
                "description": "All configured site profiles (sites/*/profile.json)",
                "mimeType": "application/json"
            }),
            json!({
                "uri": "history://recent",
                "name": "Recent Download History",
                "description": "Recent 50 download jobs and their statuses",
                "mimeType": "application/json"
            }),
        ]
    }

    pub fn resource_template_definitions() -> Vec<Value> {
        vec![json!({
            "uriTemplate": "logs://{job_id}",
            "name": "Job Command & Logs",
            "description": "Executed CLI command line and stdout/stderr logs for a specific job_id",
            "mimeType": "application/json"
        })]
    }

    /// Processes a single JSON-RPC 2.0 request. Returns `None` for notifications (no `id`).
    pub async fn handle_request(&self, req: JsonRpcRequest) -> Option<JsonRpcResponse> {
        // Notifications have no id and must not receive a response
        let Some(id) = req.id else {
            return None;
        };

        let resp = match req.method.as_str() {
            "initialize" => {
                let requested_ver = req
                    .params
                    .get("protocolVersion")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(DEFAULT_MCP_PROTOCOL_VERSION);
                JsonRpcResponse::ok(
                    id,
                    json!({
                        "protocolVersion": requested_ver,
                        "capabilities": {
                            "tools": {},
                            "resources": {}
                        },
                        "serverInfo": {
                            "name": "common-media-downloader-mcp",
                            "version": env!("CARGO_PKG_VERSION")
                        }
                    }),
                )
            }
            "ping" => JsonRpcResponse::ok(id, json!({})),
            "tools/list" => JsonRpcResponse::ok(
                id,
                json!({
                    "tools": Self::tool_definitions()
                }),
            ),
            "tools/call" => self.handle_tool_call(id, req.params).await,
            "resources/list" => JsonRpcResponse::ok(
                id,
                json!({
                    "resources": Self::resource_definitions()
                }),
            ),
            "resources/templates/list" => JsonRpcResponse::ok(
                id,
                json!({
                    "resourceTemplates": Self::resource_template_definitions()
                }),
            ),
            "resources/read" => self.handle_resource_read(id, req.params).await,
            other => JsonRpcResponse::err(id, -32601, format!("Method not found: {other}")),
        };

        Some(resp)
    }

    async fn handle_tool_call(&self, id: Value, params: Value) -> JsonRpcResponse {
        let Some(name) = params.get("name").and_then(|v| v.as_str()) else {
            return JsonRpcResponse::err(id, -32602, "missing tool 'name' in tools/call");
        };
        let args = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));

        let call_result = match name {
            "inspect_url" => {
                let mut payload = ensure_object(args);
                payload
                    .entry("v".to_string())
                    .or_insert_with(|| json!(PROTOCOL_VERSION));
                self.client.call("inspect_url", Value::Object(payload)).await
            }
            "enqueue_download" => {
                let mut payload = ensure_object(args);
                payload
                    .entry("v".to_string())
                    .or_insert_with(|| json!(PROTOCOL_VERSION));
                self.client
                    .call("enqueue_download", Value::Object(payload))
                    .await
            }
            "list_jobs" => {
                let mut payload = ensure_object(args);
                payload
                    .entry("v".to_string())
                    .or_insert_with(|| json!(PROTOCOL_VERSION));
                self.client.call("list_jobs", Value::Object(payload)).await
            }
            "get_job_status" => self.client.call("get_job_status", args).await,
            "get_job_logs" => self.client.call("get_job_logs", args).await,
            "control_job" => {
                let mut payload = ensure_object(args);
                payload
                    .entry("v".to_string())
                    .or_insert_with(|| json!(PROTOCOL_VERSION));
                self.client.call("control_job", Value::Object(payload)).await
            }
            "list_site_profiles" => self.client.call("site_profiles.list", json!({})).await,
            "get_site_profile" => self.client.call("site_profiles.get", args).await,
            "upsert_site_profile" => {
                // Accept either `{ "profile": { ... } }` or a direct SiteProfile object
                let profile_val = args.get("profile").cloned().unwrap_or(args);
                self.client.call("site_profiles.upsert", profile_val).await
            }
            "delete_site_profile" => self.client.call("site_profiles.delete", args).await,
            "reload_site_profiles" => self.client.call("site_profiles.reload", json!({})).await,
            "list_cookie_profiles" => self.client.call("cookies.list", json!({})).await,
            "list_schedules" => self.client.call("schedules.list", json!({})).await,
            "upsert_schedule" => {
                let mut payload = ensure_object(args);
                payload
                    .entry("v".to_string())
                    .or_insert_with(|| json!(PROTOCOL_VERSION));
                self.client
                    .call("schedules.upsert", Value::Object(payload))
                    .await
            }
            "delete_schedule" => self.client.call("schedules.delete", args).await,
            "run_schedule_now" => self.client.call("schedules.run_now", args).await,
            unknown => {
                return JsonRpcResponse::err(id, -32602, format!("unknown tool: {unknown}"));
            }
        };

        match call_result {
            Ok(val) => {
                let text = serde_json::to_string_pretty(&val)
                    .unwrap_or_else(|_| val.to_string());
                JsonRpcResponse::ok(
                    id,
                    json!({
                        "content": [
                            {
                                "type": "text",
                                "text": text
                            }
                        ],
                        "isError": false
                    }),
                )
            }
            Err(err) => {
                let err_json = json!({
                    "v": PROTOCOL_VERSION,
                    "error": {
                        "code": err.code(),
                        "message": err.to_string()
                    }
                });
                JsonRpcResponse::ok(
                    id,
                    json!({
                        "content": [
                            {
                                "type": "text",
                                "text": serde_json::to_string_pretty(&err_json).unwrap_or_default()
                            }
                        ],
                        "isError": true
                    }),
                )
            }
        }
    }

    async fn handle_resource_read(&self, id: Value, params: Value) -> JsonRpcResponse {
        let Some(uri) = params.get("uri").and_then(|v| v.as_str()) else {
            return JsonRpcResponse::err(id, -32602, "missing resource 'uri'");
        };

        let result = if uri == "profiles://all" {
            self.client.call("site_profiles.list", json!({})).await
        } else if uri == "history://recent" {
            self.client
                .call(
                    "list_jobs",
                    json!({ "v": PROTOCOL_VERSION, "limit": 50 }),
                )
                .await
        } else if let Some(job_id) = uri.strip_prefix("logs://") {
            let trimmed = job_id.trim();
            if trimmed.is_empty() {
                return JsonRpcResponse::err(id, -32602, "empty job_id in logs:// URI");
            }
            self.client
                .call("get_job_logs", json!({ "job_id": trimmed }))
                .await
        } else {
            return JsonRpcResponse::err(id, -32602, format!("unknown resource URI: {uri}"));
        };

        match result {
            Ok(val) => {
                let text = serde_json::to_string_pretty(&val)
                    .unwrap_or_else(|_| val.to_string());
                JsonRpcResponse::ok(
                    id,
                    json!({
                        "contents": [
                            {
                                "uri": uri,
                                "mimeType": "application/json",
                                "text": text
                            }
                        ]
                    }),
                )
            }
            Err(err) => JsonRpcResponse::err(id, -32000, format!("[{}] {}", err.code(), err)),
        }
    }
}

fn ensure_object(val: Value) -> serde_json::Map<String, Value> {
    match val {
        Value::Object(m) => m,
        _ => serde_json::Map::new(),
    }
}

/// Runs the line-delimited JSON-RPC 2.0 MCP loop on `reader`/`writer`.
///
/// Protocol invariant: ONLY valid JSON-RPC 2.0 protocol messages are written to `writer` (`stdout`).
/// All diagnostic/error messages are directed exclusively to `stderr`.
pub async fn serve_stdio<R, W>(
    mut reader: R,
    mut writer: W,
    server: Arc<McpServer>,
) -> std::io::Result<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut line = String::new();
    loop {
        line.clear();
        let n = reader.read_line(&mut line).await?;
        if n == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let response = match serde_json::from_str::<JsonRpcRequest>(trimmed) {
            Ok(req) => server.handle_request(req).await,
            Err(e) => {
                eprintln!("[mcp] JSON parse error: {e}");
                Some(JsonRpcResponse::err(
                    Value::Null,
                    -32700,
                    format!("Parse error: {e}"),
                ))
            }
        };

        if let Some(resp) = response {
            let encoded = serde_json::to_string(&resp)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
            writer.write_all(encoded.as_bytes()).await?;
            writer.write_all(b"\n").await?;
            writer.flush().await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, Utc};
    use media_crawler_core::protocol::UpsertCookieProfileRequest;
    use media_crawler_core::rpc_boundary::{
        CoreRpcDispatcher, HttpLocalRpcServer, LocalOrHeadlessClient,
    };
    use media_crawler_core::CoreService;
    use tempfile::TempDir;

    #[test]
    fn test_mcp_tool_and_resource_schemas() {
        let tools = McpServer::tool_definitions();
        let names: Vec<&str> = tools
            .iter()
            .filter_map(|t| t.get("name").and_then(|v| v.as_str()))
            .collect();

        let required = [
            "inspect_url",
            "enqueue_download",
            "list_jobs",
            "get_job_status",
            "get_job_logs",
            "control_job",
            "list_site_profiles",
            "get_site_profile",
            "upsert_site_profile",
            "delete_site_profile",
            "reload_site_profiles",
            "list_cookie_profiles",
        ];
        for r in required {
            assert!(names.contains(&r), "missing required MCP tool: {r}");
        }
        for tool in &tools {
            assert!(
                tool.get("inputSchema").is_some(),
                "tool {:?} missing inputSchema",
                tool.get("name")
            );
        }

        let resources = McpServer::resource_definitions();
        let uris: Vec<&str> = resources
            .iter()
            .filter_map(|r| r.get("uri").and_then(|v| v.as_str()))
            .collect();
        assert!(uris.contains(&"profiles://all"));
        assert!(uris.contains(&"history://recent"));

        let templates = McpServer::resource_template_definitions();
        let tpl_uris: Vec<&str> = templates
            .iter()
            .filter_map(|r| r.get("uriTemplate").and_then(|v| v.as_str()))
            .collect();
        assert!(tpl_uris.contains(&"logs://{job_id}"));

        // Security guardrail: write-only browser cookie sync MUST NEVER be exposed via MCP
        assert!(
            !names.contains(&"sync_browser_cookies"),
            "sync_browser_cookies must never be exposed as an MCP tool"
        );
        assert!(
            !uris.iter().any(|u| u.contains("cookie"))
                && !tpl_uris.iter().any(|u| u.contains("cookie")),
            "cookie resources must never be exposed via MCP"
        );
    }

    #[tokio::test]
    async fn test_mcp_rejects_sync_browser_cookies_tool_call() {
        let tmp = TempDir::new().unwrap();
        let server = McpServer::new(tmp.path().join("app_data"));
        let req = JsonRpcRequest {
            jsonrpc: Some("2.0".to_string()),
            id: Some(json!(99)),
            method: "tools/call".to_string(),
            params: json!({
                "name": "sync_browser_cookies",
                "arguments": {
                    "domain": "x.com",
                    "netscape_content": "# Netscape HTTP Cookie File\n"
                }
            }),
        };
        let resp = server.handle_request(req).await.unwrap();
        let err = resp.error.expect("MCP must reject sync_browser_cookies");
        assert_eq!(err.code, -32602);
        assert!(err.message.contains("unknown tool"));
    }

    #[tokio::test]
    async fn test_mcp_stdio_no_stdout_pollution_and_cookie_secret_guard() {
        let tmp = TempDir::new().unwrap();
        let app_data = tmp.path().join("app_data");
        let svc = CoreService::open(&app_data).unwrap();

        // Seed a cookie profile containing a sensitive secret token
        let secret_token = "TOP_SECRET_MCP_COOKIE_VALUE_987654";
        let future = (Utc::now() + Duration::days(30)).timestamp();
        let netscape = format!(
            "# Netscape HTTP Cookie File\n\
             .instagram.com\tTRUE\t/\tTRUE\t{future}\tsessionid\t{secret_token}\n"
        );
        svc.upsert_cookie_profile(UpsertCookieProfileRequest {
            v: 1,
            id: "ig_secret".to_string(),
            filename: "cookies.txt".to_string(),
            netscape_content: netscape,
        })
        .unwrap();
        drop(svc);

        let server = Arc::new(McpServer::new(&app_data));

        // Feed a full MCP session including notification and invalid JSON (which logs to stderr, NOT stdout)
        let requests = [
            json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2024-11-05" } }).to_string(),
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }).to_string(),
            json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {} }).to_string(),
            json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "list_cookie_profiles", "arguments": {} } }).to_string(),
            json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": { "name": "inspect_url", "arguments": { "url": "https://www.instagram.com/p/ABC/", "cookie_profile_id": "ig_secret", "fetch_metadata": false } } }).to_string(),
            json!({ "jsonrpc": "2.0", "id": 5, "method": "resources/read", "params": { "uri": "profiles://all" } }).to_string(),
            json!({ "jsonrpc": "2.0", "id": 6, "method": "resources/read", "params": { "uri": "history://recent" } }).to_string(),
        ]
        .join("\n")
            + "\n";

        let reader = tokio::io::BufReader::new(requests.as_bytes());
        let mut stdout_buf: Vec<u8> = Vec::new();
        serve_stdio(reader, &mut stdout_buf, server).await.unwrap();

        let raw_stdout = String::from_utf8(stdout_buf).unwrap();
        // Security guardrail: raw cookie secret MUST NEVER appear anywhere in stdout
        assert!(!raw_stdout.contains(secret_token));
        assert!(!raw_stdout.contains("sessionid"));

        // Stdout pollution guard: EVERY single line on stdout must be valid JSON-RPC 2.0
        let lines: Vec<&str> = raw_stdout.lines().collect();
        assert_eq!(lines.len(), 6, "notification must not produce an output line");
        for line in &lines {
            let parsed: Value = serde_json::from_str(line)
                .unwrap_or_else(|e| panic!("non-JSON stdout line detected: {line} ({e})"));
            assert_eq!(parsed["jsonrpc"], "2.0");
            assert!(parsed.get("id").is_some());
        }

        // Verify list_cookie_profiles returned safe metadata for `ig_secret`
        let cookie_resp: Value = serde_json::from_str(lines[2]).unwrap();
        let cookie_text = cookie_resp["result"]["content"][0]["text"].as_str().unwrap();
        assert!(cookie_text.contains("ig_secret"));
        assert!(cookie_text.contains("instagram.com"));
        assert!(!cookie_text.contains(secret_token));
    }

    #[tokio::test]
    async fn test_mcp_routes_through_live_local_rpc_and_falls_back_headless() {
        let tmp = TempDir::new().unwrap();
        let app_data = tmp.path().join("app_data");
        let gui_core = Arc::new(CoreService::open(&app_data).unwrap());
        let dispatcher = Arc::new(CoreRpcDispatcher::new(gui_core.clone()));

        // Start live GUI HTTP JSON-RPC server
        let rpc_handle = HttpLocalRpcServer::start(&app_data, dispatcher)
            .await
            .unwrap();
        assert!(rpc_handle.state_path().is_file());

        let client = Arc::new(LocalOrHeadlessClient::new(&app_data));
        assert!(client.is_local_rpc_alive().await);

        let server = Arc::new(McpServer::with_client(client.clone()));
        let req = JsonRpcRequest {
            jsonrpc: Some("2.0".to_string()),
            id: Some(json!(10)),
            method: "tools/call".to_string(),
            params: json!({
                "name": "list_site_profiles",
                "arguments": {}
            }),
        };
        let resp = server.handle_request(req).await.unwrap();
        assert!(resp.error.is_none());
        let txt = resp.result.unwrap()["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(txt.contains("youtube"));

        // Shut down live GUI RPC server -> `.rpc_state.json` is deleted -> automatic headless fallback
        rpc_handle.shutdown();
        assert!(!rpc_handle.state_path().is_file());
        assert!(!client.is_local_rpc_alive().await);

        let req2 = JsonRpcRequest {
            jsonrpc: Some("2.0".to_string()),
            id: Some(json!(11)),
            method: "tools/call".to_string(),
            params: json!({
                "name": "list_site_profiles",
                "arguments": {}
            }),
        };
        let resp2 = server.handle_request(req2).await.unwrap();
        assert!(resp2.error.is_none());
        let txt2 = resp2.result.unwrap()["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(txt2.contains("instagram"));
    }
}
