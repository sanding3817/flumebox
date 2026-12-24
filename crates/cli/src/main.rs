use clap::{Parser, Subcommand};
use media_crawler_core::profile::SiteProfile;
use media_crawler_core::protocol::{
    AudioFormat, AudioQuality, ControlJobRequest, ControlJobResponse, CookieProfileSummary,
    CoreEvent, CoreEventPayload, DeleteArchiveEntriesRequest, DeleteArchiveEntriesResponse,
    DeleteArchiveMode, DeleteDownloadHistoryRequest, DeleteDownloadHistoryResponse,
    DeleteHistoryMode, EngineKind, EngineStatusInfo, EngineUpdateResult, EnqueueDownloadRequest,
    EnqueueDownloadResponse, FfmpegPreset, GalleryDlUpdateChannel, ImportProfileCookieRequest,
    ImportProfileCookieResponse, InspectUrlRequest, InspectUrlResponse, JobControlAction,
    JobLogsResponse, JobStatus, JobSummary, ListJobsFilter, ListJobsResponse,
    ListSiteStorageSummaryResponse, PreferredCodec, QualityPreset, QueryArchiveEntriesRequest,
    QueryArchiveEntriesResponse, QueryDownloadHistoryRequest, QueryDownloadHistoryResponse,
    UpsertCookieProfileRequest, VacuumHistoryDbResponse, YtDlpUpdateChannel, PROTOCOL_VERSION,
};
use media_crawler_core::rpc_boundary::LocalOrHeadlessClient;
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

#[derive(Parser)]
#[command(
    name = "media-crawler-cli",
    about = "Headless CLI for Flumebox (v1 protocol, NDJSON capable)"
)]
struct Cli {
    /// Path to app_data directory (defaults to <exe_dir>/app_data for portable runs, else ./app_data)
    #[arg(long, global = true)]
    app_data: Option<PathBuf>,

    /// Emit JSON / NDJSON output for Python or MCP automation
    #[arg(long, global = true)]
    json: bool,

    /// Force headless CoreService execution even if a GUI instance is running
    #[arg(long, global = true)]
    headless: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Inspect URL routing and metadata without downloading
    Inspect {
        url: String,
        #[arg(long)]
        profile: Option<String>,
        #[arg(long)]
        engine: Option<String>,
        #[arg(long)]
        force_generic: bool,
        #[arg(long)]
        extractor_args: Option<String>,
        #[arg(long)]
        cookie_profile: Option<String>,
        #[arg(long)]
        proxy: Option<String>,
        /// Skip calling external binary; show offline routing only
        #[arg(long)]
        offline: bool,
    },

    /// Download one or more URLs and stream events (NDJSON with --json)
    Download {
        #[arg(required = true)]
        urls: Vec<String>,
        #[arg(long)]
        profile: Option<String>,
        #[arg(long)]
        engine: Option<String>,
        #[arg(long)]
        force_generic: bool,
        #[arg(long)]
        ignore_archive: bool,
        #[arg(long)]
        extractor_args: Option<String>,
        #[arg(long)]
        output_dir: Option<String>,
        #[arg(long)]
        suffix: Option<String>,
        #[arg(long)]
        ffmpeg_preset: Option<String>,
        #[arg(long)]
        cookie_profile: Option<String>,
        #[arg(long)]
        proxy: Option<String>,
        #[arg(long)]
        format: Option<String>,
        #[arg(long)]
        quality: Option<String>,
        #[arg(long)]
        codec: Option<String>,
        #[arg(long)]
        audio_quality: Option<String>,
        #[arg(long)]
        audio_format: Option<String>,
        #[arg(long)]
        max_items: Option<u32>,
        #[arg(long)]
        date_after: Option<String>,
        #[arg(long)]
        unsupported_site: bool,
        #[arg(long)]
        referer: Option<String>,
        #[arg(long)]
        live_from_start: bool,
        #[arg(long)]
        impersonate: Option<String>,
        #[arg(long)]
        embed_thumbnail: bool,
        #[arg(long)]
        embed_chapters: bool,
        #[arg(long)]
        embed_subs: bool,
        #[arg(long)]
        sub_langs: Option<String>,
        #[arg(long)]
        write_info_json: bool,
        #[arg(long)]
        pot_provider_args: Option<String>,
    },

    /// Query or control jobs
    Jobs {
        #[command(subcommand)]
        action: JobsCommand,
    },

    /// Manage site profiles (sites/*/profile.json)
    Profiles {
        #[command(subcommand)]
        action: ProfilesCommand,
    },

    /// Manage Netscape cookie profiles (metadata only; values never exposed)
    Cookies {
        #[command(subcommand)]
        action: CookiesCommand,
    },

    /// Check or update external binaries
    Engines {
        #[command(subcommand)]
        action: EnginesCommand,
    },

    /// Query or delete download history records in history.db
    History {
        #[command(subcommand)]
        action: HistoryCommand,
    },

    /// Inspect or clean deduplication archive files in app_data/archives/
    Archives {
        #[command(subcommand)]
        action: ArchivesCommand,
    },

    /// Export v1 JSON schema via schemars
    Schema {
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum JobsCommand {
    List {
        #[arg(long)]
        status: Option<String>,
        #[arg(long)]
        profile: Option<String>,
        #[arg(long)]
        limit: Option<usize>,
    },
    Status {
        job_id: String,
    },
    Logs {
        job_id: String,
    },
    Control {
        job_id: String,
        /// pause | resume | graceful_stop | force_kill | retry | check_updates
        action: String,
    },
}

#[derive(Subcommand)]
enum ProfilesCommand {
    List,
    Get { id: String },
    Upsert { file: PathBuf },
    Delete { id: String },
    Reload,
}

#[derive(Subcommand)]
enum CookiesCommand {
    List,
    Import {
        id: String,
        file: PathBuf,
    },
    ImportProfile {
        profile_id: String,
        file: PathBuf,
        #[arg(long)]
        no_domain_filter: bool,
    },
    Delete {
        id: String,
    },
}

#[derive(Subcommand)]
enum HistoryCommand {
    List {
        #[arg(long)]
        site: Option<String>,
        #[arg(long)]
        status: Option<String>,
        #[arg(long)]
        query: Option<String>,
        #[arg(long)]
        exclude_hidden: bool,
        #[arg(long)]
        limit: Option<usize>,
        #[arg(long)]
        offset: Option<usize>,
    },
    Delete {
        /// Comma-separated job IDs to delete (selected mode)
        #[arg(long)]
        ids: Option<String>,
        /// Target site_id (filter or clear-site mode)
        #[arg(long)]
        site: Option<String>,
        /// Comma-separated terminal statuses for filter mode (completed,failed,cancelled)
        #[arg(long)]
        statuses: Option<String>,
        /// Clear all terminal history records for --site
        #[arg(long)]
        clear_site: bool,
        /// Include records linked to schedules during bulk delete
        #[arg(long)]
        include_scheduled: bool,
        /// Delete saved files on disk (only allowed with --ids)
        #[arg(long)]
        delete_files: bool,
    },
    Vacuum,
}

#[derive(Subcommand)]
enum ArchivesCommand {
    Summary,
    List {
        site_id: String,
        #[arg(long)]
        query: Option<String>,
        #[arg(long)]
        limit: Option<usize>,
        #[arg(long)]
        offset: Option<usize>,
    },
    Delete {
        site_id: String,
        /// Specific archive entry key to remove (repeatable)
        #[arg(long = "key")]
        keys: Vec<String>,
        /// Delete all entries matching text or pasted URL
        #[arg(long)]
        query: Option<String>,
    },
    Clear {
        site_id: String,
    },
}

#[derive(Subcommand)]
enum EnginesCommand {
    Status,
    UpdateYtdlp {
        /// stable | nightly | master
        #[arg(long)]
        channel: Option<String>,
    },
    CheckGallerydl {
        /// stable | nightly
        #[arg(long)]
        channel: Option<String>,
    },
    UpdateGallerydl {
        /// stable | nightly
        #[arg(long)]
        channel: Option<String>,
    },
    UpdateDeno,
    UpdateStreamlink,
    DownloadFfmpeg,
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let json_mode = cli.json;

    match Box::pin(run(cli)).await {
        Ok(code) => code,
        Err(err) => {
            if json_mode {
                let obj = serde_json::json!({
                    "v": PROTOCOL_VERSION,
                    "error": {
                        "code": err.code(),
                        "message": err.to_string()
                    }
                });
                println!("{}", obj);
            } else {
                eprintln!("Error [{}]: {}", err.code(), err);
            }
            ExitCode::FAILURE
        }
    }
}

fn default_cli_app_data_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        let exe_str = exe.to_string_lossy().to_ascii_lowercase();
        let is_cargo_dev =
            exe_str.contains(r"\target\debug\") || exe_str.contains(r"\target\release\");
        if !is_cargo_dev {
            if let Some(dir) = exe.parent() {
                return dir.join("app_data");
            }
        }
    }
    PathBuf::from("./app_data")
}

async fn run(cli: Cli) -> media_crawler_core::CoreResult<ExitCode> {
    let app_data = cli.app_data.unwrap_or_else(default_cli_app_data_dir);
    let client = if cli.headless {
        LocalOrHeadlessClient::new(&app_data).headless_only()
    } else {
        LocalOrHeadlessClient::new(&app_data)
    };
    let json_mode = cli.json;

    match cli.command {
        Commands::Inspect {
            url,
            profile,
            engine,
            force_generic,
            extractor_args,
            cookie_profile,
            proxy,
            offline,
        } => {
            let engine_override = parse_opt_engine(engine.as_deref())?;
            let req = InspectUrlRequest {
                v: PROTOCOL_VERSION,
                url,
                site_profile_id: profile,
                engine_override,
                force_generic,
                extractor_args,
                cookie_profile_id: cookie_profile,
                proxy,
                fetch_metadata: !offline,
                ..InspectUrlRequest::default()
            };
            let resp: InspectUrlResponse = client
                .call_typed(
                    "inspect_url",
                    serde_json::to_value(req)
                        .map_err(|e| media_crawler_core::CoreError::Internal(e.to_string()))?,
                )
                .await?;
            if json_mode {
                println!("{}", serde_json::to_string(&resp).unwrap());
            } else {
                println!("URL:       {}", resp.url);
                println!(
                    "Profile:   {}",
                    resp.site_profile_id.as_deref().unwrap_or("(none)")
                );
                println!(
                    "Engine:    {} ({:?}, generic={})",
                    resp.engine, resp.routing_source, resp.force_generic
                );
                println!("Output:    {}", resp.estimated_output_dir);
                if let Some(t) = resp.title {
                    println!("Title:     {t}");
                }
                if let Some(u) = resp.uploader {
                    println!("Uploader:  {u}");
                }
                if let Some(c) = resp.item_count {
                    println!("Items:     {c}");
                }
                if !resp.warnings.is_empty() {
                    println!("Warnings:");
                    for w in resp.warnings {
                        println!("  - {w}");
                    }
                }
            }
            Ok(ExitCode::SUCCESS)
        }

        Commands::Download {
            urls,
            profile,
            engine,
            force_generic,
            ignore_archive,
            extractor_args,
            output_dir,
            suffix,
            ffmpeg_preset,
            cookie_profile,
            proxy,
            format,
            quality,
            codec,
            audio_quality,
            audio_format,
            max_items,
            date_after,
            unsupported_site,
            referer,
            live_from_start,
            impersonate,
            embed_thumbnail,
            embed_chapters,
            embed_subs,
            sub_langs,
            write_info_json,
            pot_provider_args,
        } => {
            let engine_override = parse_opt_engine(engine.as_deref())?;
            let preset = match ffmpeg_preset.as_deref() {
                Some(s) => Some(s.parse::<FfmpegPreset>().map_err(
                    media_crawler_core::CoreError::Validation,
                )?),
                None => None,
            };
            let quality_preset = match quality.as_deref() {
                Some(s) => Some(s.parse::<QualityPreset>().map_err(
                    media_crawler_core::CoreError::Validation,
                )?),
                None => None,
            };
            let preferred_codec = match codec.as_deref() {
                Some(s) => Some(s.parse::<PreferredCodec>().map_err(
                    media_crawler_core::CoreError::Validation,
                )?),
                None => None,
            };
            let parsed_audio_quality = match audio_quality.as_deref() {
                Some(s) => Some(s.parse::<AudioQuality>().map_err(
                    media_crawler_core::CoreError::Validation,
                )?),
                None => None,
            };
            let parsed_audio_fmt = match audio_format.as_deref() {
                Some(s) => Some(s.parse::<AudioFormat>().map_err(
                    media_crawler_core::CoreError::Validation,
                )?),
                None => None,
            };

            let enq_req = EnqueueDownloadRequest {
                v: PROTOCOL_VERSION,
                url: None,
                urls,
                site_profile_id: profile,
                engine_override,
                extractor_args,
                force_generic,
                ignore_archive,
                output_dir,
                filename_suffix: suffix,
                ffmpeg_preset: preset,
                custom_ffmpeg_args: None,
                cookie_profile_id: cookie_profile,
                proxy,
                format,
                quality_preset,
                preferred_codec,
                audio_quality: parsed_audio_quality,
                audio_format: parsed_audio_fmt,
                custom_format_expr: None,
                max_items,
                date_after,
                unsupported_site_mode: unsupported_site,
                custom_referer: referer,
                live_from_start,
                impersonate,
                embed_thumbnail: if embed_thumbnail { Some(true) } else { None },
                embed_chapters: if embed_chapters { Some(true) } else { None },
                embed_subs: if embed_subs { Some(true) } else { None },
                sub_langs,
                write_info_json: if write_info_json { Some(true) } else { None },
                pot_provider_args,
                extra_args: None,
                ..EnqueueDownloadRequest::default()
            };

            // If GUI RPC is alive, forward to GUI so jobs register live in the UI and poll until done
            if client.is_local_rpc_alive().await {
                let enq: EnqueueDownloadResponse = client
                    .call_typed(
                        "enqueue_download",
                        serde_json::to_value(&enq_req).map_err(|e| {
                            media_crawler_core::CoreError::Internal(e.to_string())
                        })?,
                    )
                    .await?;

                for j in &enq.jobs {
                    let evt = CoreEvent::new(
                        &j.job_id,
                        CoreEventPayload::Routed {
                            site_profile_id: j.site_profile_id.clone(),
                            engine: j.engine,
                            routing_source: j.routing_source,
                            force_generic: j.force_generic,
                        },
                    );
                    if json_mode {
                        println!("{}", serde_json::to_string(&evt).unwrap());
                    } else {
                        print_human_event(&evt.job_id, &evt.payload);
                    }
                }

                let mut pending: HashSet<String> = enq.job_ids.iter().cloned().collect();
                let mut had_failure = false;
                while !pending.is_empty() {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    let ids: Vec<String> = pending.iter().cloned().collect();
                    for id in ids {
                        let status: JobSummary = client
                            .call_typed("get_job_status", serde_json::json!({ "job_id": id }))
                            .await?;
                        if let Some(prog) = status.progress.clone() {
                            let evt = CoreEvent::new(
                                &status.job_id,
                                CoreEventPayload::Progress { progress: prog },
                            );
                            if json_mode {
                                println!("{}", serde_json::to_string(&evt).unwrap());
                            } else {
                                print_human_event(&evt.job_id, &evt.payload);
                            }
                        }
                        if status.status.is_terminal() {
                            let evt = match status.status {
                                JobStatus::Completed => CoreEvent::new(
                                    &status.job_id,
                                    CoreEventPayload::Completed {
                                        total_items: status.saved_files.len() as u64
                                            + status.skipped_count,
                                        saved_files: status.saved_files,
                                        duration_ms: 0,
                                    },
                                ),
                                JobStatus::Failed => {
                                    had_failure = true;
                                    CoreEvent::new(
                                        &status.job_id,
                                        CoreEventPayload::Failed {
                                            code: "job_failed".to_string(),
                                            message: status
                                                .error_message
                                                .unwrap_or_else(|| "job failed".to_string()),
                                            command_line: status.command_line,
                                        },
                                    )
                                }
                                _ => CoreEvent::new(
                                    &status.job_id,
                                    CoreEventPayload::Cancelled {
                                        graceful: true,
                                        message: status
                                            .error_message
                                            .unwrap_or_else(|| "cancelled".to_string()),
                                    },
                                ),
                            };
                            if json_mode {
                                println!("{}", serde_json::to_string(&evt).unwrap());
                            } else {
                                print_human_event(&evt.job_id, &evt.payload);
                            }
                            pending.remove(&id);
                        }
                    }
                }
                return Ok(if had_failure {
                    ExitCode::FAILURE
                } else {
                    ExitCode::SUCCESS
                });
            }

            // Headless fallback: stream full CoreEvents directly via local CoreService
            let svc = client.headless_service().await?;
            let mut rx = svc.subscribe_events();
            let enq = Box::pin(svc.enqueue_download(enq_req)).await?;

            let mut pending: HashSet<String> = enq.job_ids.iter().cloned().collect();
            let mut had_failure = false;

            while !pending.is_empty() {
                match rx.recv().await {
                    Ok(evt) => {
                        if !pending.contains(&evt.job_id) {
                            continue;
                        }
                        if json_mode {
                            println!("{}", serde_json::to_string(&evt).unwrap());
                        } else {
                            print_human_event(&evt.job_id, &evt.payload);
                        }
                        match evt.payload {
                            CoreEventPayload::Completed { .. } => {
                                pending.remove(&evt.job_id);
                            }
                            CoreEventPayload::Failed { .. } => {
                                had_failure = true;
                                pending.remove(&evt.job_id);
                            }
                            CoreEventPayload::Cancelled { .. } => {
                                pending.remove(&evt.job_id);
                            }
                            _ => {}
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        // Fall back to DB status check if we lagged behind
                        let done: Vec<String> = pending
                            .iter()
                            .filter(|id| {
                                svc.get_job_status(id)
                                    .map(|j| j.status.is_terminal())
                                    .unwrap_or(true)
                            })
                            .cloned()
                            .collect();
                        for id in done {
                            if let Ok(j) = svc.get_job_status(&id) {
                                if j.status == JobStatus::Failed {
                                    had_failure = true;
                                }
                            }
                            pending.remove(&id);
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }

            Ok(if had_failure {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            })
        }

        Commands::Jobs { action } => {
            match action {
                JobsCommand::List {
                    status,
                    profile,
                    limit,
                } => {
                    let st = match status.as_deref() {
                        Some(s) => Some(s.parse::<JobStatus>().map_err(
                            media_crawler_core::CoreError::Validation,
                        )?),
                        None => None,
                    };
                    let filter = ListJobsFilter {
                        v: PROTOCOL_VERSION,
                        status: st,
                        site_profile_id: profile,
                        engine: None,
                        limit,
                    };
                    let resp: ListJobsResponse = client
                        .call_typed(
                            "list_jobs",
                            serde_json::to_value(filter).map_err(|e| {
                                media_crawler_core::CoreError::Internal(e.to_string())
                            })?,
                        )
                        .await?;
                    if json_mode {
                        println!("{}", serde_json::to_string(&resp).unwrap());
                    } else {
                        for j in resp.jobs {
                            println!(
                                "{} | {:?} | {} | {}",
                                &j.job_id[..8.min(j.job_id.len())],
                                j.status,
                                j.engine,
                                j.url
                            );
                        }
                    }
                }
                JobsCommand::Status { job_id } => {
                    let job: JobSummary = client
                        .call_typed("get_job_status", serde_json::json!({ "job_id": job_id }))
                        .await?;
                    if json_mode {
                        println!("{}", serde_json::to_string(&job).unwrap());
                    } else {
                        println!("Job {} | {:?} | {}", job.job_id, job.status, job.current_stage);
                        println!("URL: {}", job.url);
                        if let Some(cmd) = job.command_line {
                            println!("CMD: {cmd}");
                        }
                        if let Some(err) = job.error_message {
                            println!("ERR: {err}");
                        }
                    }
                }
                JobsCommand::Logs { job_id } => {
                    let resp: JobLogsResponse = client
                        .call_typed("get_job_logs", serde_json::json!({ "job_id": job_id }))
                        .await?;
                    if json_mode {
                        println!("{}", serde_json::to_string(&resp).unwrap());
                    } else {
                        if let Some(cmd) = resp.command_line {
                            println!("CMD: {cmd}");
                        }
                        for e in resp.entries {
                            println!("[{}][{}] {}", e.timestamp, e.stream, e.line);
                        }
                    }
                }
                JobsCommand::Control { job_id, action } => {
                    let act = action
                        .parse::<JobControlAction>()
                        .map_err(media_crawler_core::CoreError::Validation)?;
                    let req = ControlJobRequest {
                        v: PROTOCOL_VERSION,
                        job_id,
                        action: act,
                    };
                    let resp: ControlJobResponse = client
                        .call_typed(
                            "control_job",
                            serde_json::to_value(req).map_err(|e| {
                                media_crawler_core::CoreError::Internal(e.to_string())
                            })?,
                        )
                        .await?;
                    println!("{}", serde_json::to_string(&resp).unwrap());
                }
            }
            Ok(ExitCode::SUCCESS)
        }

        Commands::Profiles { action } => {
            match action {
                ProfilesCommand::List => {
                    let list: Vec<SiteProfile> = client
                        .call_typed("site_profiles.list", serde_json::json!({}))
                        .await?;
                    if json_mode {
                        println!(
                            "{}",
                            serde_json::to_string(&serde_json::json!({
                                "v": PROTOCOL_VERSION,
                                "profiles": list
                            }))
                            .unwrap()
                        );
                    } else {
                        for p in list {
                            println!(
                                "{} | {} | default={} | enabled={}",
                                p.id, p.name, p.routing.default_engine, p.enabled
                            );
                        }
                    }
                }
                ProfilesCommand::Get { id } => {
                    let p: SiteProfile = client
                        .call_typed("site_profiles.get", serde_json::json!({ "id": id }))
                        .await?;
                    println!("{}", serde_json::to_string_pretty(&p).unwrap());
                }
                ProfilesCommand::Upsert { file } => {
                    let raw = fs::read_to_string(&file)?;
                    let text = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
                    let profile: SiteProfile = serde_json::from_str(text).map_err(|e| {
                        media_crawler_core::CoreError::Validation(format!(
                            "invalid profile JSON: {e}"
                        ))
                    })?;
                    let saved: SiteProfile = client
                        .call_typed(
                            "site_profiles.upsert",
                            serde_json::to_value(profile).map_err(|e| {
                                media_crawler_core::CoreError::Internal(e.to_string())
                            })?,
                        )
                        .await?;
                    if json_mode {
                        println!("{}", serde_json::to_string(&saved).unwrap());
                    } else {
                        println!("Saved site profile '{}'", saved.id);
                    }
                }
                ProfilesCommand::Delete { id } => {
                    let _ = client
                        .call("site_profiles.delete", serde_json::json!({ "id": id }))
                        .await?;
                    if json_mode {
                        println!(
                            "{}",
                            serde_json::json!({ "v": PROTOCOL_VERSION, "deleted": id })
                        );
                    } else {
                        println!("Deleted site profile '{id}'");
                    }
                }
                ProfilesCommand::Reload => {
                    let list: Vec<SiteProfile> = client
                        .call_typed("site_profiles.reload", serde_json::json!({}))
                        .await?;
                    if json_mode {
                        println!(
                            "{}",
                            serde_json::to_string(&serde_json::json!({
                                "v": PROTOCOL_VERSION,
                                "reloaded": list.len(),
                                "profiles": list
                            }))
                            .unwrap()
                        );
                    } else {
                        println!("Reloaded {} site profiles", list.len());
                    }
                }
            }
            Ok(ExitCode::SUCCESS)
        }

        Commands::Cookies { action } => {
            match action {
                CookiesCommand::List => {
                    let list: Vec<CookieProfileSummary> = client
                        .call_typed("cookies.list", serde_json::json!({}))
                        .await?;
                    if json_mode {
                        println!(
                            "{}",
                            serde_json::to_string(&serde_json::json!({
                                "v": PROTOCOL_VERSION,
                                "cookies": list
                            }))
                            .unwrap()
                        );
                    } else {
                        for c in list {
                            println!(
                                "{} | {:?} | count={} | domains={}",
                                c.id,
                                c.status,
                                c.cookie_count,
                                c.domains.join(",")
                            );
                        }
                    }
                }
                CookiesCommand::Import { id, file } => {
                    let content = fs::read_to_string(&file)?;
                    let filename = file
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("cookies.txt")
                        .to_string();
                    let req = UpsertCookieProfileRequest {
                        v: PROTOCOL_VERSION,
                        id,
                        filename,
                        netscape_content: content,
                    };
                    let summary: CookieProfileSummary = client
                        .call_typed(
                            "cookies.upsert",
                            serde_json::to_value(req).map_err(|e| {
                                media_crawler_core::CoreError::Internal(e.to_string())
                            })?,
                        )
                        .await?;
                    println!("{}", serde_json::to_string(&summary).unwrap());
                }
                CookiesCommand::ImportProfile {
                    profile_id,
                    file,
                    no_domain_filter,
                } => {
                    let req = ImportProfileCookieRequest {
                        v: PROTOCOL_VERSION,
                        profile_id,
                        file_path: file.to_string_lossy().to_string(),
                        filter_by_profile_domains: !no_domain_filter,
                    };
                    let res: ImportProfileCookieResponse = client
                        .call_typed(
                            "cookies.import_profile",
                            serde_json::to_value(req).map_err(|e| {
                                media_crawler_core::CoreError::Internal(e.to_string())
                            })?,
                        )
                        .await?;
                    println!("{}", serde_json::to_string(&res).unwrap());
                }
                CookiesCommand::Delete { id } => {
                    let _ = client
                        .call("cookies.delete", serde_json::json!({ "id": id }))
                        .await?;
                    println!(
                        "{}",
                        serde_json::json!({ "v": PROTOCOL_VERSION, "deleted": id })
                    );
                }
            }
            Ok(ExitCode::SUCCESS)
        }

        Commands::Engines { action } => {
            match action {
                EnginesCommand::Status => {
                    let list: Vec<EngineStatusInfo> = client
                        .call_typed("engines.status", serde_json::json!({}))
                        .await?;
                    if json_mode {
                        println!(
                            "{}",
                            serde_json::to_string(&serde_json::json!({
                                "v": PROTOCOL_VERSION,
                                "engines": list
                            }))
                            .unwrap()
                        );
                    } else {
                        for e in list {
                            println!(
                                "{} | available={} | {} | {}",
                                e.name,
                                e.available,
                                e.version.as_deref().unwrap_or("-"),
                                e.path
                            );
                        }
                    }
                }
                EnginesCommand::UpdateYtdlp { channel } => {
                    let params = match channel.as_deref() {
                        Some(s) if !s.trim().is_empty() => {
                            let ch = s
                                .parse::<YtDlpUpdateChannel>()
                                .map_err(media_crawler_core::CoreError::Validation)?;
                            serde_json::json!({ "channel": ch })
                        }
                        _ => serde_json::json!({}),
                    };
                    let res: EngineUpdateResult =
                        client.call_typed("engines.update_ytdlp", params).await?;
                    println!("{}", serde_json::to_string(&res).unwrap());
                }
                EnginesCommand::CheckGallerydl { channel } => {
                    let params = match channel.as_deref() {
                        Some(s) if !s.trim().is_empty() => {
                            let ch = s
                                .parse::<GalleryDlUpdateChannel>()
                                .map_err(media_crawler_core::CoreError::Validation)?;
                            serde_json::json!({ "channel": ch })
                        }
                        _ => serde_json::json!({}),
                    };
                    let res: EngineUpdateResult =
                        client.call_typed("engines.check_gallerydl", params).await?;
                    println!("{}", serde_json::to_string(&res).unwrap());
                }
                EnginesCommand::UpdateGallerydl { channel } => {
                    let params = match channel.as_deref() {
                        Some(s) if !s.trim().is_empty() => {
                            let ch = s
                                .parse::<GalleryDlUpdateChannel>()
                                .map_err(media_crawler_core::CoreError::Validation)?;
                            serde_json::json!({ "channel": ch })
                        }
                        _ => serde_json::json!({}),
                    };
                    let res: EngineUpdateResult =
                        client.call_typed("engines.update_gallerydl", params).await?;
                    println!("{}", serde_json::to_string(&res).unwrap());
                }
                EnginesCommand::UpdateDeno => {
                    let res: EngineUpdateResult = client
                        .call_typed("engines.update_deno", serde_json::json!({}))
                        .await?;
                    println!("{}", serde_json::to_string(&res).unwrap());
                }
                EnginesCommand::UpdateStreamlink => {
                    let res: EngineUpdateResult = client
                        .call_typed("engines.update_streamlink", serde_json::json!({}))
                        .await?;
                    println!("{}", serde_json::to_string(&res).unwrap());
                }
                EnginesCommand::DownloadFfmpeg => {
                    let res: EngineUpdateResult = client
                        .call_typed("engines.download_ffmpeg", serde_json::json!({}))
                        .await?;
                    println!("{}", serde_json::to_string(&res).unwrap());
                }
            }
            Ok(ExitCode::SUCCESS)
        }

        Commands::History { action } => {
            match action {
                HistoryCommand::List {
                    site,
                    status,
                    query,
                    exclude_hidden,
                    limit,
                    offset,
                } => {
                    let parsed_status = match status.as_deref() {
                        Some(s) if !s.trim().is_empty() => Some(
                            s.parse::<JobStatus>()
                                .map_err(media_crawler_core::CoreError::Validation)?,
                        ),
                        _ => None,
                    };
                    let req = QueryDownloadHistoryRequest {
                        v: PROTOCOL_VERSION,
                        site_id: site,
                        status: parsed_status,
                        query,
                        include_hidden: !exclude_hidden,
                        limit,
                        offset,
                    };
                    let resp: QueryDownloadHistoryResponse = client
                        .call_typed(
                            "history.query",
                            serde_json::to_value(req).map_err(|e| {
                                media_crawler_core::CoreError::Internal(e.to_string())
                            })?,
                        )
                        .await?;
                    if json_mode {
                        println!("{}", serde_json::to_string(&resp).unwrap());
                    } else {
                        println!("Total: {} (showing {})", resp.total_count, resp.items.len());
                        for item in resp.items {
                            let hidden = if item.list_hidden { " [hidden]" } else { "" };
                            let sched = if item.linked_to_schedule { " [sched]" } else { "" };
                            println!(
                                "{} | {} | {:?}{}{} | {}",
                                &item.job_id[..8.min(item.job_id.len())],
                                item.site_id,
                                item.status,
                                hidden,
                                sched,
                                item.title.as_deref().unwrap_or(&item.url)
                            );
                        }
                    }
                }
                HistoryCommand::Delete {
                    ids,
                    site,
                    statuses,
                    clear_site,
                    include_scheduled,
                    delete_files,
                } => {
                    let target = if let Some(raw_ids) = ids.as_deref().filter(|s| !s.trim().is_empty()) {
                        let job_ids = raw_ids
                            .split(',')
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .collect();
                        DeleteHistoryMode::SelectedIds { job_ids }
                    } else if clear_site {
                        let site_id = site.ok_or_else(|| {
                            media_crawler_core::CoreError::Validation(
                                "--clear-site requires --site <SITE_ID>".to_string(),
                            )
                        })?;
                        DeleteHistoryMode::ClearSite {
                            site_id,
                            exclude_scheduled: !include_scheduled,
                        }
                    } else {
                        let mut parsed_statuses = Vec::new();
                        if let Some(raw_st) = statuses.as_deref().filter(|s| !s.trim().is_empty()) {
                            for s in raw_st.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                                parsed_statuses.push(
                                    s.parse::<JobStatus>()
                                        .map_err(media_crawler_core::CoreError::Validation)?,
                                );
                            }
                        }
                        DeleteHistoryMode::ByFilter {
                            site_id: site,
                            statuses: parsed_statuses,
                            exclude_scheduled: !include_scheduled,
                        }
                    };
                    let req = DeleteDownloadHistoryRequest {
                        v: PROTOCOL_VERSION,
                        target,
                        delete_files,
                    };
                    let resp: DeleteDownloadHistoryResponse = client
                        .call_typed(
                            "history.delete",
                            serde_json::to_value(req).map_err(|e| {
                                media_crawler_core::CoreError::Internal(e.to_string())
                            })?,
                        )
                        .await?;
                    println!("{}", serde_json::to_string(&resp).unwrap());
                }
                HistoryCommand::Vacuum => {
                    let resp: VacuumHistoryDbResponse = client
                        .call_typed("history.vacuum", serde_json::json!({}))
                        .await?;
                    println!("{}", serde_json::to_string(&resp).unwrap());
                }
            }
            Ok(ExitCode::SUCCESS)
        }

        Commands::Archives { action } => {
            match action {
                ArchivesCommand::Summary => {
                    let resp: ListSiteStorageSummaryResponse = client
                        .call_typed("storage.summary", serde_json::json!({}))
                        .await?;
                    if json_mode {
                        println!("{}", serde_json::to_string(&resp).unwrap());
                    } else {
                        println!(
                            "DB: {} B | History: {} (hidden {}) | Archives: {} ({} B)",
                            resp.db_file_bytes,
                            resp.total_history_count,
                            resp.total_hidden_history_count,
                            resp.total_archive_entry_count,
                            resp.total_archive_bytes
                        );
                        for s in resp.sites {
                            println!(
                                "{} ({}) | hist={} arch={} ({:?}, {} B){}",
                                s.display_name,
                                s.site_id,
                                s.history_count,
                                s.archive_entry_count,
                                s.archive_format,
                                s.archive_file_bytes,
                                if s.has_active_jobs { " [ACTIVE]" } else { "" }
                            );
                        }
                    }
                }
                ArchivesCommand::List {
                    site_id,
                    query,
                    limit,
                    offset,
                } => {
                    let req = QueryArchiveEntriesRequest {
                        v: PROTOCOL_VERSION,
                        site_id,
                        query,
                        limit,
                        offset,
                    };
                    let resp: QueryArchiveEntriesResponse = client
                        .call_typed(
                            "archives.list",
                            serde_json::to_value(req).map_err(|e| {
                                media_crawler_core::CoreError::Internal(e.to_string())
                            })?,
                        )
                        .await?;
                    if json_mode {
                        println!("{}", serde_json::to_string(&resp).unwrap());
                    } else {
                        println!(
                            "{} [{:?}] total={} ({} B){}",
                            resp.site_id,
                            resp.format,
                            resp.total_count,
                            resp.file_bytes,
                            if resp.has_active_jobs { " [ACTIVE]" } else { "" }
                        );
                        for e in resp.entries {
                            println!("{} | {} | {}", e.extractor, e.entry_id, e.raw_line);
                        }
                    }
                }
                ArchivesCommand::Delete {
                    site_id,
                    keys,
                    query,
                } => {
                    let target = if !keys.is_empty() {
                        DeleteArchiveMode::SelectedKeys { keys }
                    } else if let Some(q) = query.filter(|s| !s.trim().is_empty()) {
                        DeleteArchiveMode::MatchingQuery { query: q }
                    } else {
                        return Err(media_crawler_core::CoreError::Validation(
                            "provide --key <KEY> or --query <TEXT_OR_URL>".to_string(),
                        ));
                    };
                    let req = DeleteArchiveEntriesRequest {
                        v: PROTOCOL_VERSION,
                        site_id,
                        target,
                    };
                    let resp: DeleteArchiveEntriesResponse = client
                        .call_typed(
                            "archives.delete",
                            serde_json::to_value(req).map_err(|e| {
                                media_crawler_core::CoreError::Internal(e.to_string())
                            })?,
                        )
                        .await?;
                    println!("{}", serde_json::to_string(&resp).unwrap());
                }
                ArchivesCommand::Clear { site_id } => {
                    let req = DeleteArchiveEntriesRequest {
                        v: PROTOCOL_VERSION,
                        site_id,
                        target: DeleteArchiveMode::ClearAll,
                    };
                    let resp: DeleteArchiveEntriesResponse = client
                        .call_typed(
                            "archives.delete",
                            serde_json::to_value(req).map_err(|e| {
                                media_crawler_core::CoreError::Internal(e.to_string())
                            })?,
                        )
                        .await?;
                    println!("{}", serde_json::to_string(&resp).unwrap());
                }
            }
            Ok(ExitCode::SUCCESS)
        }

        Commands::Schema { out } => {
            let params = match out {
                Some(p) => serde_json::json!({ "out": p.to_string_lossy() }),
                None => serde_json::json!({}),
            };
            let res = client.call("schema.export", params).await?;
            let path = res
                .get("path")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            if json_mode {
                println!(
                    "{}",
                    serde_json::json!({
                        "v": PROTOCOL_VERSION,
                        "schema_path": path
                    })
                );
            } else {
                println!("Exported protocol schema to {path}");
            }
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn parse_opt_engine(raw: Option<&str>) -> media_crawler_core::CoreResult<Option<EngineKind>> {
    match raw {
        Some(s) if !s.trim().is_empty() => Ok(Some(
            s.parse::<EngineKind>()
                .map_err(media_crawler_core::CoreError::Validation)?,
        )),
        _ => Ok(None),
    }
}

fn print_human_event(job_id: &str, payload: &CoreEventPayload) {
    let short = &job_id[..8.min(job_id.len())];
    match payload {
        CoreEventPayload::Routed {
            site_profile_id,
            engine,
            routing_source,
            force_generic,
        } => {
            println!(
                "[{short}] routed -> profile={} engine={} source={:?} generic={}",
                site_profile_id.as_deref().unwrap_or("-"),
                engine,
                routing_source,
                force_generic
            );
        }
        CoreEventPayload::Analyzing { message } => println!("[{short}] analyzing: {message}"),
        CoreEventPayload::Metadata { title, .. } => {
            if let Some(t) = title {
                println!("[{short}] metadata: {t}");
            }
        }
        CoreEventPayload::Progress { progress } => match progress {
            media_crawler_core::protocol::ProgressPayload::Determinate {
                percent,
                current_item,
                total_items,
                current_filename,
                indeterminate,
                status_text,
                ..
            } => {
                let pct_str = if *indeterminate {
                    "indeterminate".to_string()
                } else {
                    percent
                        .map(|p| format!("{p:.1}%"))
                        .unwrap_or_else(|| "-".into())
                };
                let note = status_text
                    .as_deref()
                    .map(|s| format!(" [{s}]"))
                    .unwrap_or_default();
                println!(
                    "[{short}] progress: {pct_str}{note} item={:?}/{:?} file={}",
                    current_item,
                    total_items,
                    current_filename.as_deref().unwrap_or("-")
                );
            }
            media_crawler_core::protocol::ProgressPayload::Live {
                elapsed_sec,
                recorded_bytes,
                ..
            } => {
                println!("[{short}] live: {elapsed_sec}s {recorded_bytes}B");
            }
        },
        CoreEventPayload::PostProcess {
            stage,
            preset,
            percent,
            speed_x,
            ..
        } => {
            println!(
                "[{short}] post-process ({preset:?}) {stage}: {:?}% {:?}x",
                percent, speed_x
            );
        }
        CoreEventPayload::ItemSaved {
            path,
            item_index,
            skipped,
            ..
        } => {
            println!(
                "[{short}] {} #{item_index}: {path}",
                if *skipped { "skipped" } else { "saved" }
            );
        }
        CoreEventPayload::Log { stream, line } => println!("[{short}][{stream}] {line}"),
        CoreEventPayload::Completed {
            total_items,
            duration_ms,
            ..
        } => println!("[{short}] completed ({total_items} items in {duration_ms}ms)"),
        CoreEventPayload::Failed { code, message, .. } => {
            eprintln!("[{short}] FAILED [{code}]: {message}")
        }
        CoreEventPayload::Cancelled { graceful, message } => {
            println!("[{short}] cancelled (graceful={graceful}): {message}")
        }
    }
}
