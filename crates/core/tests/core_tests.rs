use chrono::{Duration, Utc};
use media_crawler_core::auth::{
    extract_domains_from_patterns, extract_streamlink_http_cookies,
    filter_netscape_cookies_by_domains, parse_netscape_cookies_at,
    parse_netscape_cookies_for_domains_at, CookieStore,
};
use media_crawler_core::filename;
use media_crawler_core::process;
use media_crawler_core::profile::{
    default_sample_profiles, merge_config, GlobalDefaults, JobOverrides,
};
use media_crawler_core::protocol::{
    export_protocol_schema_json, AudioFormat, ConflictPolicy, ControlJobRequest, CookieStatus,
    CoreEventPayload, EmojiPolicy, EngineKind, EnqueueDownloadRequest, FfmpegPreset,
    FilenamePolicy, ForbiddenCharPolicy, ImportProfileCookieRequest, InspectUrlRequest,
    JobControlAction, ListJobsFilter, PreferredCodec, ProgressPayload, QualityPreset,
    RoutingSource,
};
use media_crawler_core::router::route_url;
use media_crawler_core::rpc_boundary::{CoreRpcDispatcher, RpcRequest};
use media_crawler_core::runner::{ffmpeg, gallerydl, ytdlp};
use media_crawler_core::storage::Storage;
use media_crawler_core::CoreService;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use tempfile::TempDir;

#[test]
fn test_three_tier_merge_inheritance() {
    let globals = GlobalDefaults {
        download_root: "D:/Media".to_string(),
        default_site_concurrency: 2,
        default_sleep_interval_sec: [1, 3],
        default_proxy: Some("http://global-proxy:8080".to_string()),
        default_filename_suffix: "_global".to_string(),
        default_ffmpeg_preset: FfmpegPreset::Mp4Faststart,
        ..GlobalDefaults::default()
    };

    let profiles = default_sample_profiles();
    let x_profile = profiles.iter().find(|p| p.id == "x_twitter").unwrap();

    // Tier 1 + Tier 2
    let eff2 = merge_config(&globals, Some(x_profile), &JobOverrides::default(), false);
    assert_eq!(eff2.site_profile_id.as_deref(), Some("x_twitter"));
    assert_eq!(eff2.max_concurrency, 1);
    assert_eq!(eff2.sleep_interval_sec, [2, 5]);
    assert_eq!(eff2.proxy.as_deref(), Some("http://global-proxy:8080"));
    assert_eq!(eff2.filename_suffix, "_global");
    assert_eq!(eff2.ffmpeg_preset, FfmpegPreset::Mp4Faststart);

    // Tier 1 + Tier 2 + Tier 3
    let ov = JobOverrides {
        force_generic: true,
        extractor_args: Some("twitter:api=syndication".to_string()),
        proxy: Some("http://override:9000".to_string()),
        output_dir: Some("E:/CustomOut".to_string()),
        filename_suffix: Some("_once".to_string()),
        ffmpeg_preset: Some(FfmpegPreset::RemuxMkv),
        ..JobOverrides::default()
    };
    let eff3 = merge_config(&globals, Some(x_profile), &ov, false);
    assert!(eff3.yt_dlp_force_generic);
    assert!(eff3.gallery_dl_use_generic_prefix);
    assert_eq!(eff3.yt_dlp_extractor_args, "twitter:api=syndication");
    assert_eq!(eff3.proxy.as_deref(), Some("http://override:9000"));
    assert_eq!(eff3.output_dir, Path::new("E:/CustomOut"));
    assert_eq!(eff3.filename_suffix, "_once");
    assert_eq!(eff3.ffmpeg_preset, FfmpegPreset::RemuxMkv);
}

#[test]
fn test_three_tier_routing() {
    let profiles = default_sample_profiles();

    // Tier 1: Profile default
    let r1 = route_url("https://x.com/user/status/12345", &profiles, None, None, false);
    assert_eq!(r1.site_profile.as_ref().unwrap().id, "x_twitter");
    assert_eq!(r1.engine, EngineKind::GalleryDl);
    assert_eq!(r1.routing_source, RoutingSource::SiteProfileDefault);
    assert!(!r1.force_generic);

    // Tier 1: Profile override (X Spaces -> yt-dlp)
    let r2 = route_url("https://x.com/i/spaces/1abc", &profiles, None, None, false);
    assert_eq!(r2.site_profile.as_ref().unwrap().id, "x_twitter");
    assert_eq!(r2.engine, EngineKind::YtDlp);
    assert_eq!(r2.routing_source, RoutingSource::SiteProfileOverride);

    // Tier 2: Heuristic (no matching profile)
    let r3 = route_url("https://vimeo.com/123456", &profiles, None, None, false);
    assert!(r3.site_profile.is_none());
    assert_eq!(r3.engine, EngineKind::YtDlp);
    assert_eq!(r3.routing_source, RoutingSource::Heuristic);

    let r4 = route_url("https://danbooru.donmai.us/posts/1", &profiles, None, None, false);
    assert!(r4.site_profile.is_none());
    assert_eq!(r4.engine, EngineKind::GalleryDl);
    assert_eq!(r4.routing_source, RoutingSource::Heuristic);

    // Tier 3: Generic fallback
    let r5 = route_url("https://unknown.example.com/video/page", &profiles, None, None, false);
    assert_eq!(r5.engine, EngineKind::YtDlp);
    assert_eq!(r5.routing_source, RoutingSource::GenericFallback);
    assert!(r5.force_generic);

    let r6 = route_url("https://unknown.example.com/pic.png", &profiles, None, None, false);
    assert_eq!(r6.engine, EngineKind::GalleryDl);
    assert_eq!(r6.routing_source, RoutingSource::GenericFallback);
    assert!(r6.force_generic);

    // Manual override preserves profile context
    let r7 = route_url(
        "https://x.com/user/status/123",
        &profiles,
        None,
        Some(EngineKind::YtDlp),
        false,
    );
    assert_eq!(r7.site_profile.as_ref().unwrap().id, "x_twitter");
    assert_eq!(r7.engine, EngineKind::YtDlp);
    assert_eq!(r7.routing_source, RoutingSource::ManualOverride);
}

#[test]
fn test_netscape_cookies_and_security_guardrail() {
    let now = Utc::now();
    let future_far = (now + Duration::days(30)).timestamp();
    let future_soon = (now + Duration::days(3)).timestamp();
    let past = (now - Duration::days(5)).timestamp();

    let secret_token = "SUPER_SECRET_SESSION_TOKEN_XYZ";
    let valid_txt = format!(
        "# Netscape HTTP Cookie File\n\
         #HttpOnly_.x.com\tTRUE\t/\tTRUE\t{future_far}\tauth_token\t{secret_token}\n\
         .twitter.com\tTRUE\t/\tTRUE\t{future_far}\tct0\tabc123\n"
    );
    let parsed_valid = parse_netscape_cookies_at(&valid_txt, now);
    assert_eq!(parsed_valid.rows.len(), 2);
    assert_eq!(parsed_valid.domains, vec!["twitter.com", "x.com"]);
    assert_eq!(parsed_valid.status, CookieStatus::Valid);

    let soon_txt = format!(".pixiv.net\tTRUE\t/\tTRUE\t{future_soon}\tPHPSESSID\ts1\n");
    assert_eq!(
        parse_netscape_cookies_at(&soon_txt, now).status,
        CookieStatus::ExpiringSoon
    );

    let expired_txt = format!(".pixiv.net\tTRUE\t/\tTRUE\t{past}\tPHPSESSID\ts1\n");
    assert_eq!(
        parse_netscape_cookies_at(&expired_txt, now).status,
        CookieStatus::Expired
    );

    // Ensure CookieStore summary never exposes raw secret tokens
    let tmp = TempDir::new().unwrap();
    let store = CookieStore::open(tmp.path()).unwrap();
    let summary = store
        .upsert_profile("x_main", "cookies.txt", &valid_txt)
        .unwrap();
    let serialized = serde_json::to_string(&summary).unwrap();
    assert!(!serialized.contains(secret_token));
    assert!(!serialized.contains("auth_token"));
    assert_eq!(summary.status, CookieStatus::Valid);

    // Verify Phase 2 streamlink cookie conversion helper
    let file = tmp.path().join("cookies").join("x_main.txt");
    let pairs = extract_streamlink_http_cookies(&file, "api.x.com").unwrap();
    assert_eq!(pairs.len(), 1);
    assert_eq!(pairs[0].0, "auth_token");
}

#[test]
fn test_ytdlp_args_and_progress_parser() {
    let globals = GlobalDefaults::default();
    let eff = merge_config(
        &globals,
        None,
        &JobOverrides {
            force_generic: true,
            extractor_args: Some("youtube:player_client=web".to_string()),
            filename_suffix: Some("_hd".to_string()),
            ..JobOverrides::default()
        },
        false,
    );
    let args = ytdlp::build_download_args(
        "https://example.com/v",
        &eff,
        Some(Path::new("C:/cookies/main.txt")),
        Some(Path::new("C:/archives/generic.txt")),
    );
    assert!(args.contains(&"--ffmpeg-location".to_string()));
    assert!(args.contains(&"--progress-template".to_string()));
    assert!(args.contains(&"--force-generic-extractor".to_string()));
    assert!(args.contains(&"--extractor-args".to_string()));
    assert!(args.contains(&"--cookies".to_string()));
    assert!(args.contains(&"--download-archive".to_string()));
    assert!(args.iter().any(|a| a.contains("_hd")));

    let line = "CDPROG| 42.5%|1048576.0|12.4|5242880|12345678|NA|2|5|C:/dl/video.mp4";
    match ytdlp::parse_progress_line(line).unwrap() {
        ProgressPayload::Determinate {
            percent,
            speed_bps,
            eta_sec,
            downloaded_bytes,
            total_bytes,
            current_item,
            total_items,
            current_filename,
            ..
        } => {
            assert_eq!(percent, Some(42.5));
            assert_eq!(speed_bps, Some(1048576.0));
            assert_eq!(eta_sec, Some(12));
            assert_eq!(downloaded_bytes, Some(5242880));
            assert_eq!(total_bytes, Some(12345678));
            assert_eq!(current_item, Some(2));
            assert_eq!(total_items, Some(5));
            assert_eq!(current_filename.as_deref(), Some("video.mp4"));
        }
        _ => panic!("expected determinate progress"),
    }

    assert_eq!(
        ytdlp::parse_saved_line("CDSAVED|C:\\dl\\video.mp4").as_deref(),
        Some("C:\\dl\\video.mp4")
    );
}

#[test]
fn test_gallerydl_config_and_output_parser() {
    let globals = GlobalDefaults::default();
    let profiles = default_sample_profiles();
    let x = profiles.iter().find(|p| p.id == "x_twitter").unwrap();
    let eff = merge_config(
        &globals,
        Some(x),
        &JobOverrides {
            filename_suffix: Some("_orig".to_string()),
            ..JobOverrides::default()
        },
        false,
    );
    let cfg = gallerydl::build_temp_config(
        &eff,
        Some(Path::new("C:/cookies/x.txt")),
        Some(Path::new("C:/archives/x_twitter.txt")),
    );
    assert_eq!(cfg["extractor"]["twitter"]["retweets"], false);
    assert_eq!(cfg["extractor"]["cookies"], "C:/cookies/x.txt");
    assert_eq!(cfg["extractor"]["archive"], "C:/archives/x_twitter.txt");
    assert_eq!(
        cfg["postprocessor"]["ugoira"]["ffmpeg-location"],
        globals.binaries.ffmpeg
    );
    assert!(cfg["extractor"]["filename"]
        .as_str()
        .unwrap()
        .contains("_orig.{extension}"));

    assert_eq!(
        gallerydl::build_effective_url("https://example.com/a", true),
        "generic:https://example.com/a"
    );
    assert_eq!(
        gallerydl::parse_gallery_dl_line(r"C:\dl\X\001.jpg"),
        Some((r"C:\dl\X\001.jpg".to_string(), false))
    );
    assert_eq!(
        gallerydl::parse_gallery_dl_line(r"# C:\dl\X\002.jpg"),
        Some((r"C:\dl\X\002.jpg".to_string(), true))
    );
    assert_eq!(gallerydl::parse_gallery_dl_line("[twitter][info] ok"), None);
}

#[test]
fn test_ffmpeg_progress_parser_and_output_path() {
    let mut state = ffmpeg::FfmpegProgressState::default();
    assert!(!state.feed_line("out_time_us=15000000"));
    assert!(!state.feed_line("speed=2.5x"));
    assert!(state.feed_line("progress=continue"));
    let (pct, eta) = state.compute_metrics(Some(30.0));
    assert_eq!(pct, Some(50.0));
    assert_eq!(eta, Some(6));

    assert!(state.feed_line("progress=end"));
    assert_eq!(state.compute_metrics(Some(30.0)), (Some(100.0), Some(0)));

    let out = ffmpeg::resolve_output_path(
        Path::new("C:/dl/sample.webm"),
        FfmpegPreset::Mp4Faststart,
        "_fast",
    );
    assert_eq!(out, Path::new("C:/dl/sample_fast.mp4"));
}

#[test]
fn test_storage_wal_and_schema_export() {
    let tmp = TempDir::new().unwrap();
    let storage = Storage::open(tmp.path()).unwrap();
    assert_eq!(storage.journal_mode().unwrap().to_ascii_lowercase(), "wal");

    let schema_json = export_protocol_schema_json().unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&schema_json).unwrap();
    assert!(parsed.get("$defs").is_some() || parsed.get("definitions").is_some());
    assert!(schema_json.contains("CoreEvent"));
    assert!(schema_json.contains("SiteProfile"));
    assert!(schema_json.contains("CustomCliOutput"));
    assert!(schema_json.contains("QualityPreset"));
    assert!(schema_json.contains("PreferredCodec"));
    assert!(schema_json.contains("AudioFormat"));
    assert!(schema_json.contains("FilenamePolicy"));
    assert!(schema_json.contains("EmojiPolicy"));
    assert!(schema_json.contains("ForbiddenCharPolicy"));
    assert!(schema_json.contains("ConflictPolicy"));
}

#[tokio::test]
async fn test_lossy_utf8_pipe_with_emoji_and_cjk() {
    let mut raw: Vec<u8> = Vec::new();
    raw.extend_from_slice("CDMETA|back number - ヒ로인 히로인 🎵 🎤|https://img.example.com/a.jpg\r\n".as_bytes());
    // Stray invalid UTF-8 bytes mimicking a mis-encoded CP949 line
    raw.extend_from_slice(b"LOG|invalid:");
    raw.extend_from_slice(&[0xFF, 0xFE, 0x80]);
    raw.extend_from_slice(b"\n");
    raw.extend_from_slice("CDSAVED|C:\\dl\\YouTube\\20261221_히로인 🎵_[nd3hpJ4oMpU].mp4\n".as_bytes());

    let mut lines = Vec::new();
    process::read_lossy_lines(std::io::Cursor::new(raw), |l| lines.push(l)).await;
    assert_eq!(lines.len(), 3);

    let (title, thumb) = ytdlp::parse_meta_line(&lines[0]).unwrap();
    assert!(title.unwrap().contains("🎵"));
    assert_eq!(thumb.as_deref(), Some("https://img.example.com/a.jpg"));
    assert!(lines[1].contains('\u{FFFD}'));
    assert!(ytdlp::parse_saved_line(&lines[2]).unwrap().contains("nd3hpJ4oMpU"));
}

#[tokio::test]
async fn test_mp4_faststart_skips_non_mp4_containers() {
    assert!(ffmpeg::is_mp4_faststart_compatible(Path::new("a.mp4")));
    assert!(ffmpeg::is_mp4_faststart_compatible(Path::new("a.M4V")));
    assert!(ffmpeg::is_mp4_faststart_compatible(Path::new("a.mov")));
    assert!(ffmpeg::is_mp4_faststart_compatible(Path::new("a.m4a")));
    assert!(!ffmpeg::is_mp4_faststart_compatible(Path::new("a.webm")));
    assert!(!ffmpeg::is_mp4_faststart_compatible(Path::new("a.mkv")));
    assert!(!ffmpeg::is_mp4_faststart_compatible(Path::new("a.opus")));

    let tmp = TempDir::new().unwrap();
    let webm = tmp.path().join("video.webm");
    std::fs::write(&webm, b"fake").unwrap();

    let logs = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let logs_cb = logs.clone();
    let (_tx, rx) = tokio::sync::watch::channel(media_crawler_core::runner::ControlSignal::Run);
    let res = ffmpeg::run_post_process(
        "nonexistent-ffmpeg.exe",
        "nonexistent-ffprobe.exe",
        &webm,
        FfmpegPreset::Mp4Faststart,
        &[],
        "",
        rx,
        Arc::new(move |evt| {
            if let CoreEventPayload::Log { line, .. } = evt {
                logs_cb.lock().unwrap().push(line);
            }
        }),
    )
    .await
    .unwrap();
    assert!(res.is_none());
    assert!(logs.lock().unwrap().iter().any(|l| l.contains("skipped")));
}

#[test]
fn test_filename_policy_tokens_sanitization_and_conflicts() {
    let policy = FilenamePolicy {
        folder_template: "{site}/{uploader}".to_string(),
        filename_template: "{date}_{title}_[{id}]".to_string(),
        max_title_length: 40,
        emoji_policy: EmojiPolicy::Remove,
        forbidden_char_policy: ForbiddenCharPolicy::Fullwidth,
        conflict_policy: ConflictPolicy::AutoRename,
        filename_suffix: "_hq".to_string(),
        split_media_folders: false,
    };

    let yt_tpl = filename::render_ytdlp_output_template(&policy, "YouTube");
    assert!(yt_tpl.contains("%(channel,uploader|Unknown)s/"));
    assert!(yt_tpl.contains("%(upload_date|00000000)s_%(title).40s_[%(id)s]_hq.%(ext)s"));

    // Raw yt-dlp syntax preserved verbatim
    let raw_yt = FilenamePolicy {
        filename_template: "%(title)s-%(id)s.%(ext)s".to_string(),
        ..FilenamePolicy::default()
    };
    assert!(filename::render_ytdlp_output_template(&raw_yt, "YouTube")
        .ends_with("%(title)s-%(id)s.%(ext)s"));

    // gallery-dl mapping & raw preservation
    let gdl_tpl = filename::render_gallerydl_filename_template(&policy, "Pixiv");
    assert!(gdl_tpl.contains("{date:%Y%m%d}"));
    assert!(gdl_tpl.ends_with("_hq.{extension}"));

    // Emoji + forbidden char sanitization
    let s_full = filename::sanitize_segment(
        "hi 🎵 / a:b?*",
        120,
        EmojiPolicy::Remove,
        ForbiddenCharPolicy::Fullwidth,
    );
    assert!(!s_full.contains('🎵'));
    assert!(s_full.contains('／') && s_full.contains('：') && s_full.contains('？'));

    let s_under = filename::sanitize_segment(
        "hi 🎵 / a:b",
        120,
        EmojiPolicy::ReplaceUnderscore,
        ForbiddenCharPolicy::Underscore,
    );
    assert!(!s_under.contains('🎵') && !s_under.contains('/') && !s_under.contains(':'));

    let preview = filename::preview_filename_policy(&policy, "YouTube");
    assert!(preview.starts_with("YouTube/SampleChannel/"));
    assert!(preview.ends_with("_hq.mp4"));
    assert!(!preview.contains('🎵'));

    // AutoRename conflict resolution
    let tmp = TempDir::new().unwrap();
    let existing = tmp.path().join("song.mp4");
    let incoming = tmp.path().join("song 🎵.mp4");
    std::fs::write(&existing, b"old").unwrap();
    std::fs::write(&incoming, b"new").unwrap();
    let rename_policy = FilenamePolicy {
        emoji_policy: EmojiPolicy::Remove,
        conflict_policy: ConflictPolicy::AutoRename,
        split_media_folders: false,
        ..FilenamePolicy::default()
    };
    let moved = filename::apply_post_download_filename_policy(&incoming, &rename_policy).unwrap();
    assert_eq!(moved.file_name().unwrap().to_string_lossy(), "song (1).mp4");
}

#[test]
fn test_ytdlp_encoding_utf8_and_format_precedence() {
    let globals = GlobalDefaults {
        default_quality_preset: QualityPreset::P1080,
        default_preferred_codec: PreferredCodec::Av1,
        ..GlobalDefaults::default()
    };
    let mut yt = default_sample_profiles()
        .into_iter()
        .find(|p| p.id == "youtube")
        .unwrap();
    // Default sample profile no longer hardcodes conflicting format
    assert!(yt.engine_options.yt_dlp.format.is_empty());

    // Even if a user-edited profile has a format string, explicit quality/codec -S wins
    yt.engine_options.yt_dlp.format = "bestvideo[ext=mp4]+bestaudio[ext=m4a]/best".to_string();
    let eff = merge_config(&globals, Some(&yt), &JobOverrides::default(), false);
    let args = ytdlp::build_download_args("https://youtube.com/watch?v=abc", &eff, None, None);
    assert!(args.windows(2).any(|w| w == ["--encoding", "utf-8"]));
    assert!(args.contains(&"--windows-filenames".to_string()));
    assert!(args.contains(&"--progress".to_string()));
    assert!(args.windows(2).any(|w| w == ["-S", "res:1080,vcodec:av01"]));
}

#[test]
fn test_ytdlp_progress_flag_and_stderr_parsing() {
    let globals = GlobalDefaults::default();
    let eff = merge_config(&globals, None, &JobOverrides::default(), false);
    let args = ytdlp::build_download_args("https://youtube.com/watch?v=abc", &eff, None, None);
    assert!(args.contains(&"--progress".to_string()));
    assert!(args.contains(&"--newline".to_string()));

    // Robust parsing for leading spaces, `%`, `~`, `NA`, `None`
    match ytdlp::parse_progress_line("CDPROG|~99.5%|NA|None|1000|2000|NA|NA|NA|NA").unwrap() {
        ProgressPayload::Determinate {
            percent,
            speed_bps,
            eta_sec,
            ..
        } => {
            assert_eq!(percent, Some(99.5));
            assert_eq!(speed_bps, None);
            assert_eq!(eta_sec, None);
        }
        _ => panic!("expected determinate"),
    }

    // Verify stderr CDPROG| dispatches Progress event and is NOT treated as an error line
    let events = Arc::new(std::sync::Mutex::new(Vec::<CoreEventPayload>::new()));
    let events_cb = events.clone();
    let saved = std::sync::Mutex::new(Vec::new());
    let meta = std::sync::Mutex::new((None, None));
    let idx = std::sync::atomic::AtomicU64::new(0);
    let err_out = ytdlp::dispatch_stream_line(
        "stderr",
        "CDPROG| 42.3%|12582912.0|15|52428800|123945164|NA|1|1|song.mp4".to_string(),
        &saved,
        &meta,
        &idx,
        &move |evt| events_cb.lock().unwrap().push(evt),
    );
    assert!(err_out.is_none());
    let list = events.lock().unwrap();
    assert_eq!(list.len(), 1);
    match &list[0] {
        CoreEventPayload::Progress {
            progress:
                ProgressPayload::Determinate {
                    percent,
                    speed_bps,
                    eta_sec,
                    ..
                },
        } => {
            assert_eq!(*percent, Some(42.3));
            assert_eq!(*speed_bps, Some(12582912.0));
            assert_eq!(*eta_sec, Some(15));
        }
        _ => panic!("expected Progress event from stderr"),
    }
}

#[test]
fn test_dynamic_folder_template_ytdlp_and_gallerydl() {
    let globals = GlobalDefaults {
        download_root: "D:/Downloads".to_string(),
        filename_policy: FilenamePolicy {
            folder_template: "{site}/{playlist_or_uploader}".to_string(),
            filename_template: "{date}_{title}_[{id}]".to_string(),
            ..FilenamePolicy::default()
        },
        ..GlobalDefaults::default()
    };
    let yt = default_sample_profiles()
        .into_iter()
        .find(|p| p.id == "youtube")
        .unwrap();
    let eff = merge_config(&globals, Some(&yt), &JobOverrides::default(), false);
    let args = ytdlp::build_download_args("https://youtube.com/watch?v=abc", &eff, None, None);

    // `-P` holds ONLY the static download_root (no template variables)
    let p_idx = args.iter().position(|a| a == "-P").unwrap();
    assert_eq!(args[p_idx + 1], "D:/Downloads");
    assert!(!args[p_idx + 1].contains("%("));

    // `-o` holds the dynamic folder + filename template
    let o_idx = args.iter().position(|a| a == "-o").unwrap();
    assert!(args[o_idx + 1].starts_with("YouTube/%(playlist_title,channel,uploader|Unknown)s/"));

    // `{site}/{uploader}/{playlist}` uses conditional trailing slash for single videos
    let pl_policy = FilenamePolicy {
        folder_template: "{site}/{uploader}/{playlist}".to_string(),
        split_media_folders: false,
        ..FilenamePolicy::default()
    };
    let pl_tpl = filename::render_ytdlp_output_template(&pl_policy, "YouTube");
    assert!(pl_tpl.starts_with("YouTube/%(channel,uploader|Unknown)s/%(playlist_title&{}/|)s"));

    // Preview omits empty `{playlist}` cleanly for single videos
    let single_prev = filename::preview_filename_policy_with_playlist(&pl_policy, "YouTube", None);
    assert!(single_prev.starts_with("YouTube/SampleChannel/20261224_"));
    assert!(!single_prev.contains("//"));

    let multi_prev =
        filename::preview_filename_policy_with_playlist(&pl_policy, "YouTube", Some("MyMix"));
    assert!(multi_prev.starts_with("YouTube/SampleChannel/MyMix/20261224_"));

    // `{site}` stores directly under site folder (with `Videos/` when split_media_folders is enabled)
    let flat_policy = FilenamePolicy {
        folder_template: "{site}".to_string(),
        split_media_folders: false,
        ..FilenamePolicy::default()
    };
    assert!(filename::render_ytdlp_output_template(&flat_policy, "YouTube").starts_with("YouTube/%("));

    let flat_split = FilenamePolicy {
        folder_template: "{site}".to_string(),
        split_media_folders: true,
        ..FilenamePolicy::default()
    };
    assert!(filename::render_ytdlp_output_template_for(&flat_split, "YouTube", false)
        .starts_with("YouTube/Videos/%("));
    assert!(filename::render_ytdlp_output_template_for(&flat_split, "YouTube", true)
        .starts_with("YouTube/%("));

    // gallery-dl directory array mapping
    let gdl_dirs = filename::render_gallerydl_directory_segments("X/{uploader}", "X");
    assert_eq!(
        gdl_dirs,
        vec!["X", "{user[name]|author[name]|uploader|subcategory}"]
    );
    let mut x_prof = default_sample_profiles()
        .into_iter()
        .find(|p| p.id == "x_twitter")
        .unwrap();
    if let Some(fp) = x_prof.output.filename_policy.as_mut() {
        fp.split_media_folders = false;
    }
    let eff_x = merge_config(&globals, Some(&x_prof), &JobOverrides::default(), false);
    let cfg = gallerydl::build_temp_config(&eff_x, None, None);
    assert_eq!(cfg["extractor"]["base-directory"], "D:/Downloads");
    assert_eq!(
        cfg["extractor"]["directory"],
        serde_json::json!(["X", "{user[name]|author[name]}"])
    );
}

#[test]
fn test_ignore_archive_and_relative_download_root_resolution() {
    let globals = GlobalDefaults::default();
    let arch = Path::new("C:/archives/youtube.txt");

    // Normal job uses archive
    let eff_normal = merge_config(&globals, None, &JobOverrides::default(), false);
    assert!(eff_normal.use_archive);
    let args_normal =
        ytdlp::build_download_args("https://youtube.com/watch?v=abc", &eff_normal, None, Some(arch));
    assert!(args_normal.contains(&"--download-archive".to_string()));

    // ignore_archive omits --download-archive
    let eff_ignore = merge_config(
        &globals,
        None,
        &JobOverrides {
            ignore_archive: true,
            ..JobOverrides::default()
        },
        false,
    );
    assert!(!eff_ignore.use_archive);
    let args_ignore =
        ytdlp::build_download_args("https://youtube.com/watch?v=abc", &eff_ignore, None, Some(arch));
    assert!(!args_ignore.contains(&"--download-archive".to_string()));

    // ConflictPolicy::Overwrite omits --download-archive
    let mut g_overwrite = GlobalDefaults::default();
    g_overwrite.filename_policy.conflict_policy = ConflictPolicy::Overwrite;
    let eff_overwrite = merge_config(&g_overwrite, None, &JobOverrides::default(), false);
    assert!(!eff_overwrite.use_archive);

    // Storage::remove_archive_entries removes only matching ID
    let tmp = TempDir::new().unwrap();
    let storage = Storage::open(tmp.path()).unwrap();
    let arch_file = storage.archive_path_for("youtube");
    std::fs::write(
        &arch_file,
        "youtube nd3hpJ4oMpU\nyoutube KZwBjyQOuGQ\nyoutube 1Kkn36RZlCE\n",
    )
    .unwrap();
    let removed = storage
        .remove_archive_entries("youtube", &["nd3hpJ4oMpU".to_string()])
        .unwrap();
    assert_eq!(removed, 1);
    let remaining = std::fs::read_to_string(&arch_file).unwrap();
    assert!(!remaining.contains("nd3hpJ4oMpU"));
    assert!(remaining.contains("KZwBjyQOuGQ"));
    assert!(remaining.contains("1Kkn36RZlCE"));

    // Relative `.\downloads` resolves against workspace parent, not process cwd
    let ws = TempDir::new().unwrap();
    let app_data = ws.path().join("app_data");
    std::fs::create_dir_all(&app_data).unwrap();
    std::fs::write(
        app_data.join("global_defaults.json"),
        r#"{ "schema_version": 1, "download_root": ".\\downloads" }"#,
    )
    .unwrap();
    let svc = CoreService::open(&app_data).unwrap();
    let resolved = svc.get_global_defaults().download_root;
    assert!(Path::new(&resolved).is_absolute());
    assert!(resolved.starts_with(&ws.path().to_string_lossy().to_string()));
    assert!(resolved.ends_with("downloads"));

    // yt-dlp archive-skip line emits ItemSaved(skipped: true) and is not treated as stderr error
    let events = Arc::new(std::sync::Mutex::new(Vec::<CoreEventPayload>::new()));
    let events_cb = events.clone();
    let saved = std::sync::Mutex::new(Vec::new());
    let meta = std::sync::Mutex::new((None, None));
    let idx = std::sync::atomic::AtomicU64::new(0);
    let err = ytdlp::dispatch_stream_line(
        "stdout",
        "[download] nd3hpJ4oMpU: has already been recorded in the archive".to_string(),
        &saved,
        &meta,
        &idx,
        &move |evt| events_cb.lock().unwrap().push(evt),
    );
    assert!(err.is_none());
    assert!(matches!(
        events.lock().unwrap().first(),
        Some(CoreEventPayload::ItemSaved { skipped: true, .. })
    ));
}

#[test]
fn test_legacy_profiles_backwards_compat() {
    // Legacy v0.1.0 JSON without cookie_required, sleep_request_sec, sleep_429_sec,
    // user_agent, archive_abort_after, max_items must deserialize cleanly.
    let legacy_json = r#"{
      "schema_version": 1,
      "id": "x_twitter",
      "name": "X (Twitter)",
      "enabled": true,
      "match_patterns": ["^https?://(www\\.)?(x|twitter)\\.com/.*"],
      "routing": {
        "default_engine": "gallery-dl",
        "overrides": [{ "pattern": "/i/spaces/", "engine": "yt-dlp" }]
      },
      "engine_options": {
        "yt_dlp": { "format": "", "extractor_args": "", "force_generic": false, "extra_args": [] },
        "gallery_dl": { "extractor": "twitter", "options": { "videos": true }, "use_generic_prefix": false, "use_embedded_ytdl": false },
        "custom_cli": { "command": "", "args": [] }
      },
      "network": { "cookie_profile_id": null, "max_concurrency": 1, "sleep_interval_sec": [2, 5], "proxy": null },
      "output": { "subfolder": "X/{uploader}", "filename_template": "{date}_{id}_{num}.{ext}", "filename_suffix": "", "use_archive": true },
      "post_process": { "ffmpeg_preset": "mp4_faststart", "custom_ffmpeg_args": [] }
    }"#;
    let parsed: media_crawler_core::profile::SiteProfile =
        serde_json::from_str(legacy_json).unwrap();
    assert!(!parsed.network.cookie_required);
    assert!(parsed.network.sleep_request_sec.is_none());
    assert!(parsed.network.sleep_429_sec.is_none());
    assert!(parsed.network.user_agent.is_none());
    assert!(parsed.output.archive_abort_after.is_none());
    assert!(parsed.output.max_items.is_none());

    // Also verify all on-disk profiles in app_data/sites/ deserialize cleanly if present
    for site in ["youtube", "x_twitter", "pixiv"] {
        let p = Path::new("app_data").join("sites").join(site).join("profile.json");
        if p.is_file() {
            let text = std::fs::read_to_string(&p).unwrap();
            let _: media_crawler_core::profile::SiteProfile =
                serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(&text)).unwrap();
        }
    }
}

#[test]
fn test_instagram_routing_and_gallerydl_config() {
    let profiles = default_sample_profiles();
    let ig = profiles.iter().find(|p| p.id == "instagram").unwrap();

    // 1. Regular post -> gallery-dl
    let r_post = route_url("https://www.instagram.com/p/ABC123/", &profiles, None, None, false);
    assert_eq!(r_post.site_profile.as_ref().unwrap().id, "instagram");
    assert_eq!(r_post.engine, EngineKind::GalleryDl);
    assert_eq!(r_post.routing_source, RoutingSource::SiteProfileDefault);

    // 2. Account profile -> gallery-dl
    let r_acct = route_url("https://www.instagram.com/some_user/", &profiles, None, None, false);
    assert_eq!(r_acct.site_profile.as_ref().unwrap().id, "instagram");
    assert_eq!(r_acct.engine, EngineKind::GalleryDl);
    assert_eq!(r_acct.routing_source, RoutingSource::SiteProfileDefault);

    // 3. Account reels list -> gallery-dl (no reel ID segment after /reels/)
    let r_reels_list =
        route_url("https://www.instagram.com/some_user/reels/", &profiles, None, None, false);
    assert_eq!(r_reels_list.site_profile.as_ref().unwrap().id, "instagram");
    assert_eq!(r_reels_list.engine, EngineKind::GalleryDl);
    assert_eq!(r_reels_list.routing_source, RoutingSource::SiteProfileDefault);

    // 4. Single reel -> yt-dlp override
    let r_reel =
        route_url("https://www.instagram.com/reel/abc123/", &profiles, None, None, false);
    assert_eq!(r_reel.site_profile.as_ref().unwrap().id, "instagram");
    assert_eq!(r_reel.engine, EngineKind::YtDlp);
    assert_eq!(r_reel.routing_source, RoutingSource::SiteProfileOverride);

    // Verify gallery-dl temp config generation for Instagram
    let globals = GlobalDefaults {
        download_root: "D:/Downloads".to_string(),
        ..GlobalDefaults::default()
    };
    let mut ig_custom = ig.clone();
    ig_custom.network.user_agent = Some("Mozilla/5.0 TestBrowser".to_string());
    ig_custom.output.max_items = Some(30);
    let eff = merge_config(&globals, Some(&ig_custom), &JobOverrides::default(), false);
    let cfg = gallerydl::build_temp_config(
        &eff,
        Some(Path::new("C:/cookies/ig.txt")),
        Some(Path::new("C:/archives/instagram.txt")),
    );
    assert_eq!(cfg["extractor"]["sleep-request"], serde_json::json!([6.0, 12.0]));
    assert_eq!(cfg["extractor"]["sleep-429"], 120);
    assert_eq!(cfg["extractor"]["skip"], "abort:20");
    assert_eq!(cfg["extractor"]["user-agent"], "Mozilla/5.0 TestBrowser");
    // Directory stays flat array while `classify` postprocessor splits Images/Videos on `prepare`
    assert_eq!(
        cfg["extractor"]["directory"],
        serde_json::json!(["Instagram", "{user[username]|username}"])
    );
    let pps = cfg["extractor"]["postprocessors"].as_array().unwrap();
    assert!(pps.iter().any(|p| p["name"] == "classify"));
    assert_eq!(
        cfg["extractor"]["filename"],
        "{date:%Y%m%d}_{post_shortcode|shortcode|media_id}{num:?_//>02}.{extension}"
    );
    assert_eq!(
        cfg["extractor"]["instagram"]["filename"],
        "{date:%Y%m%d}_{post_shortcode|shortcode|media_id}{num:?_//>02}.{extension}"
    );
    assert_eq!(
        cfg["extractor"]["instagram"]["include"],
        "posts,reels,stories,highlights"
    );

    // Verify gallery-dl CLI --range 1-30 when max_items=30
    let gdl_args = gallerydl::build_execute_args(
        Path::new("C:/tmp/cfg.json"),
        &eff,
        true,
        "https://www.instagram.com/some_user/",
    );
    assert!(gdl_args.windows(2).any(|w| w == ["--range", "1-30"]));

    // User-specified `skip` in gallery_dl.options takes precedence over archive_abort_after
    let mut ig_user_skip = ig.clone();
    ig_user_skip
        .engine_options
        .gallery_dl
        .options
        .insert("skip".to_string(), serde_json::json!("abort:20"));
    let eff_user_skip = merge_config(&globals, Some(&ig_user_skip), &JobOverrides::default(), false);
    let cfg_user_skip = gallerydl::build_temp_config(&eff_user_skip, None, None);
    assert!(cfg_user_skip["extractor"].get("skip").is_none());
    assert_eq!(cfg_user_skip["extractor"]["instagram"]["skip"], "abort:20");

    // Verify yt-dlp receives --sleep-requests, --break-on-existing, --max-downloads, --user-agent
    let yt_args = ytdlp::build_download_args(
        "https://www.instagram.com/reel/abc123/",
        &eff,
        Some(Path::new("C:/cookies/ig.txt")),
        Some(Path::new("C:/archives/instagram.txt")),
    );
    assert!(yt_args.windows(2).any(|w| w == ["--sleep-requests", "9"]));
    assert!(yt_args.contains(&"--break-on-existing".to_string()));
    assert!(yt_args.windows(2).any(|w| w == ["--max-downloads", "30"]));
    assert!(yt_args
        .windows(2)
        .any(|w| w == ["--user-agent", "Mozilla/5.0 TestBrowser"]));
}

#[tokio::test]
async fn test_cookie_required_guard_and_mixed_media_ffmpeg_skip() {
    let tmp = TempDir::new().unwrap();
    let svc = CoreService::open(tmp.path()).unwrap();

    // Instagram profile requires cookies: inspect warns, enqueue blocks without spawning
    let insp = svc
        .inspect_url(InspectUrlRequest {
            url: "https://www.instagram.com/p/ABC123/".to_string(),
            fetch_metadata: false,
            ..InspectUrlRequest::default()
        })
        .await
        .unwrap();
    assert!(insp.cookie_required);
    assert_eq!(insp.cookie_warning.as_deref(), Some("쿠키 필요"));
    assert!(!insp.warnings.is_empty());

    let err = svc
        .enqueue_download(EnqueueDownloadRequest {
            url: Some("https://www.instagram.com/p/ABC123/".to_string()),
            ..EnqueueDownloadRequest::default()
        })
        .await
        .unwrap_err();
    assert_eq!(err.code(), "validation_error");

    // Expired cookie warns in inspect ("쿠키 만료") but does NOT block enqueue_download
    let past = (Utc::now() - Duration::days(3)).timestamp();
    let expired_txt = format!(".instagram.com\tTRUE\t/\tTRUE\t{past}\tsessionid\tdeadtoken\n");
    svc.upsert_cookie_profile(media_crawler_core::protocol::UpsertCookieProfileRequest {
        v: 1,
        id: "ig_expired".to_string(),
        filename: "ig.txt".to_string(),
        netscape_content: expired_txt,
    })
    .unwrap();
    let insp_exp = svc
        .inspect_url(InspectUrlRequest {
            url: "https://www.instagram.com/p/ABC123/".to_string(),
            cookie_profile_id: Some("ig_expired".to_string()),
            fetch_metadata: false,
            ..InspectUrlRequest::default()
        })
        .await
        .unwrap();
    assert_eq!(insp_exp.cookie_warning.as_deref(), Some("쿠키 만료"));

    // Enqueue with expired cookie proceeds instead of returning validation_error (uses Streamlink override to avoid spawning real binary)
    let enq_exp = svc
        .enqueue_download(EnqueueDownloadRequest {
            url: Some("https://www.instagram.com/p/ABC123/".to_string()),
            cookie_profile_id: Some("ig_expired".to_string()),
            engine_override: Some(EngineKind::Streamlink),
            ..EnqueueDownloadRequest::default()
        })
        .await
        .unwrap();
    let logs = svc.get_job_logs(&enq_exp.job_id).unwrap();
    assert!(logs.entries.iter().any(|e| e.line.contains("경고:") && e.line.contains("ig_expired")));

    // With firefox_cookie_fallback enabled and no cookie_profile_id, cookie_required does not block
    let mut g_ff = svc.get_global_defaults();
    g_ff.firefox_cookie_fallback = true;
    svc.update_global_defaults(g_ff).unwrap();
    let insp_ff = svc
        .inspect_url(InspectUrlRequest {
            url: "https://www.instagram.com/p/ABC123/".to_string(),
            fetch_metadata: false,
            ..InspectUrlRequest::default()
        })
        .await
        .unwrap();
    assert!(insp_ff.cookie_warning.is_none());

    // Mixed-media guard: FFmpeg skips image files cleanly for all video/audio presets
    for ext in ["jpg", "jpeg", "png", "webp", "gif"] {
        let img = tmp.path().join(format!("photo.{ext}"));
        std::fs::write(&img, b"fakeimg").unwrap();
        for preset in [
            FfmpegPreset::Mp4Faststart,
            FfmpegPreset::RemuxMkv,
            FfmpegPreset::ExtractAudioMp3,
        ] {
            let (_tx, rx) =
                tokio::sync::watch::channel(media_crawler_core::runner::ControlSignal::Run);
            let res = ffmpeg::run_post_process(
                "nonexistent-ffmpeg.exe",
                "nonexistent-ffprobe.exe",
                &img,
                preset,
                &[],
                "",
                rx,
                Arc::new(|_| {}),
            )
            .await
            .unwrap();
            assert!(res.is_none(), "expected image .{ext} to be skipped for {preset:?}");
        }
    }
}

#[test]
fn test_quality_codec_audio_inheritance_and_ytdlp_args() {
    let globals = GlobalDefaults {
        default_quality_preset: QualityPreset::P1080,
        default_preferred_codec: PreferredCodec::H264Mp4,
        default_audio_format: AudioFormat::Mp3,
        ..GlobalDefaults::default()
    };

    // Tier 1 default applied
    let eff1 = merge_config(&globals, None, &JobOverrides::default(), false);
    assert_eq!(eff1.quality_preset, QualityPreset::P1080);
    assert_eq!(eff1.preferred_codec, PreferredCodec::H264Mp4);
    assert_eq!(eff1.quality_badge_label(EngineKind::YtDlp), "1080p · H.264");
    // Image-only gallery-dl ignores video quality settings cleanly
    assert_eq!(eff1.quality_badge_label(EngineKind::GalleryDl), "원본");

    let args1 = ytdlp::build_format_args(&eff1);
    assert_eq!(
        args1,
        vec!["-f", "bv*+ba/b", "-S", "res:1080,vcodec:h264,ext:mp4:m4a"]
    );

    // Tier 3 override: 4K + AV1
    let eff_av1 = merge_config(
        &globals,
        None,
        &JobOverrides {
            quality_preset: Some(QualityPreset::P2160),
            preferred_codec: Some(PreferredCodec::Av1),
            ..JobOverrides::default()
        },
        false,
    );
    assert_eq!(
        ytdlp::build_format_args(&eff_av1),
        vec!["-f", "bv*+ba/b", "-S", "res:2160,vcodec:av01"]
    );
    assert_eq!(eff_av1.quality_badge_label(EngineKind::YtDlp), "4K · AV1");

    // Best preset has no res limit
    let eff_best = merge_config(
        &globals,
        None,
        &JobOverrides {
            quality_preset: Some(QualityPreset::Best),
            preferred_codec: Some(PreferredCodec::Auto),
            ..JobOverrides::default()
        },
        false,
    );
    assert_eq!(ytdlp::build_format_args(&eff_best), vec!["-f", "bv*+ba/b"]);

    // Audio-only MP3 extracts with -x --audio-format mp3
    let eff_mp3 = merge_config(
        &globals,
        None,
        &JobOverrides {
            quality_preset: Some(QualityPreset::AudioOnly),
            audio_format: Some(AudioFormat::Mp3),
            ..JobOverrides::default()
        },
        false,
    );
    assert_eq!(
        ytdlp::build_format_args(&eff_mp3),
        vec!["-f", "ba/b", "-x", "--audio-format", "mp3"]
    );
    assert_eq!(eff_mp3.quality_badge_label(EngineKind::YtDlp), "음원 · MP3");

    // Audio-only Best avoids re-encoding (-x omitted)
    let eff_audio_best = merge_config(
        &globals,
        None,
        &JobOverrides {
            quality_preset: Some(QualityPreset::AudioOnly),
            audio_format: Some(AudioFormat::Best),
            ..JobOverrides::default()
        },
        false,
    );
    assert_eq!(ytdlp::build_format_args(&eff_audio_best), vec!["-f", "ba/b"]);

    // Custom expression
    let eff_custom = merge_config(
        &globals,
        None,
        &JobOverrides {
            quality_preset: Some(QualityPreset::Custom),
            custom_format_expr: Some("137+140".to_string()),
            ..JobOverrides::default()
        },
        false,
    );
    assert_eq!(ytdlp::build_format_args(&eff_custom), vec!["-f", "137+140"]);

    // Download args always include --no-simulate when --print is used
    let dl_args = ytdlp::build_download_args("https://example.com/v", &eff1, None, None);
    assert!(dl_args.contains(&"--no-simulate".to_string()));
    assert!(dl_args.iter().any(|a| a.starts_with("before_dl:CDMETA|")));

    // Metadata line parser
    let (title, thumb) =
        ytdlp::parse_meta_line("CDMETA|My Video Title|https://i.ytimg.com/vi/abc/hqdefault.jpg")
            .unwrap();
    assert_eq!(title.as_deref(), Some("My Video Title"));
    assert_eq!(
        thumb.as_deref(),
        Some("https://i.ytimg.com/vi/abc/hqdefault.jpg")
    );

    // Format inspection filters mhtml and populates fps/filesize_approx/has_video/has_audio
    let sample_json = r#"{
        "title": "Sample",
        "uploader": "Author",
        "thumbnail": "https://img.example.com/t.jpg",
        "duration": 125.0,
        "formats": [
            {"format_id": "sb0", "ext": "mhtml", "vcodec": "none", "acodec": "none"},
            {"format_id": "140", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.2", "abr": 128.0, "filesize_approx": 2000000},
            {"format_id": "137", "ext": "mp4", "height": 1080, "fps": 60.0, "vcodec": "avc1", "acodec": "none", "tbr": 4500.0, "filesize": 50000000}
        ]
    }"#;
    let meta = ytdlp::parse_inspect_json(sample_json).unwrap();
    assert_eq!(
        meta.thumbnail_url.as_deref(),
        Some("https://img.example.com/t.jpg")
    );
    assert_eq!(meta.duration_sec, Some(125.0));
    assert_eq!(meta.formats.len(), 2);
    assert_eq!(meta.formats[0].format_id, "137");
    assert!(meta.formats[0].has_video);
    assert!(!meta.formats[0].has_audio);
    assert_eq!(meta.formats[0].fps, Some(60.0));
    assert_eq!(meta.formats[1].format_id, "140");
    assert!(!meta.formats[1].has_video);
    assert!(meta.formats[1].has_audio);
}

#[tokio::test]
async fn test_core_service_inspect_events_and_rpc() {
    let tmp = TempDir::new().unwrap();
    let svc = Arc::new(CoreService::open(tmp.path()).unwrap());

    // Offline routing inspect must succeed cleanly
    let insp = svc
        .inspect_url(InspectUrlRequest {
            url: "https://x.com/i/spaces/test".to_string(),
            fetch_metadata: false,
            ..InspectUrlRequest::default()
        })
        .await
        .unwrap();
    assert_eq!(insp.site_profile_id.as_deref(), Some("x_twitter"));
    assert_eq!(insp.engine, EngineKind::YtDlp);
    assert_eq!(insp.routing_source, RoutingSource::SiteProfileOverride);

    // Verify NDJSON events emitted for reserved streamlink engine (routed -> failed)
    let mut rx = svc.subscribe_events();
    let enq = svc
        .enqueue_download(EnqueueDownloadRequest {
            url: Some("https://twitch.tv/some_channel".to_string()),
            engine_override: Some(EngineKind::Streamlink),
            ..EnqueueDownloadRequest::default()
        })
        .await
        .unwrap();

    let mut saw_routed = false;
    let mut saw_failed = false;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    while tokio::time::Instant::now() < deadline && !(saw_routed && saw_failed) {
        if let Ok(Ok(evt)) =
            tokio::time::timeout(std::time::Duration::from_secs(2), rx.recv()).await
        {
            if evt.job_id == enq.job_id {
                let json = serde_json::to_value(&evt).unwrap();
                assert_eq!(json["v"], 1);
                match evt.payload {
                    CoreEventPayload::Routed { .. } => saw_routed = true,
                    CoreEventPayload::Failed { .. } => saw_failed = true,
                    _ => {}
                }
            }
        }
    }
    assert!(saw_routed);
    assert!(saw_failed);

    let listed = svc.list_jobs(ListJobsFilter::default()).unwrap();
    assert_eq!(listed.jobs.len(), 1);
    assert!(listed.jobs[0].quality_label.is_some());

    // Delete job cleanly
    svc.delete_job(&enq.job_id, false).await.unwrap();
    assert_eq!(svc.list_jobs(ListJobsFilter::default()).unwrap().jobs.len(), 0);

    // Verify RPC boundary dispatches directly to CoreService
    let dispatcher = CoreRpcDispatcher::new(svc);
    let rpc_resp = dispatcher
        .dispatch(RpcRequest {
            v: 1,
            id: "req-1".to_string(),
            method: "site_profiles.list".to_string(),
            params: serde_json::json!({}),
        })
        .await;
    assert!(rpc_resp.error.is_none());
    let arr = rpc_resp.result.unwrap();
    assert!(arr.as_array().unwrap().len() >= 3);
}

#[test]
fn test_cookie_expiration_rules_session_and_domain_filtering() {
    let now = Utc::now();
    let one_day = (now + Duration::days(1)).timestamp();
    let six_months_dt = now + Duration::days(180);
    let six_months = six_months_dt.timestamp();
    let past = (now - Duration::days(10)).timestamp();

    // 1. Temp cookie expiring in 1 day + `sessionid` expiring in 6 months -> Valid & 6-month representative expiry
    let mixed_txt = format!(
        "# Netscape HTTP Cookie File\n\
         .instagram.com\tTRUE\t/\tTRUE\t{one_day}\t_ga\tGA1.2.12345\n\
         #HttpOnly_.instagram.com\tTRUE\t/\tTRUE\t{six_months}\tsessionid\tSECRET_IG_SESSION\n"
    );
    let parsed_mixed = parse_netscape_cookies_at(&mixed_txt, now);
    assert_eq!(parsed_mixed.status, CookieStatus::Valid);
    assert_eq!(
        parsed_mixed.representative_expiry.map(|d| d.timestamp()),
        Some(six_months)
    );

    // 2. Session cookies (expires == 0) are treated as valid (never 1970 Expired)
    let session_only_txt = "# Netscape HTTP Cookie File\n\
         .instagram.com\tTRUE\t/\tTRUE\t0\trur\tVLL\n";
    let parsed_sess = parse_netscape_cookies_at(session_only_txt, now);
    assert_eq!(parsed_sess.status, CookieStatus::Valid);
    assert!(parsed_sess.representative_expiry.is_none());

    // Even when mixed with expired timestamp cookies, a valid session cookie prevents Expired
    let sess_plus_past_txt = format!(
        ".instagram.com\tTRUE\t/\tTRUE\t{past}\told_tracking\t1\n\
         .instagram.com\tTRUE\t/\tTRUE\t0\tsessionid\tSESSION_OK\n"
    );
    let parsed_sess_past = parse_netscape_cookies_at(&sess_plus_past_txt, now);
    assert_eq!(parsed_sess_past.status, CookieStatus::Valid);

    // Non-core cookies: ignore past temp cookies and use max valid expiry
    let non_core_txt = format!(
        ".example.com\tTRUE\t/\tTRUE\t{past}\tstale\t0\n\
         .example.com\tTRUE\t/\tTRUE\t{one_day}\tshort_pref\t1\n\
         .example.com\tTRUE\t/\tTRUE\t{six_months}\tlong_pref\t2\n"
    );
    let parsed_non_core = parse_netscape_cookies_at(&non_core_txt, now);
    assert_eq!(parsed_non_core.status, CookieStatus::Valid);
    assert_eq!(
        parsed_non_core.representative_expiry.map(|d| d.timestamp()),
        Some(six_months)
    );

    // Domain-scoped expiration check ignores expired cookies from unrelated domains
    let multi_site_txt = format!(
        ".other-site.com\tTRUE\t/\tTRUE\t{past}\tsessionid\texpired_other\n\
         #HttpOnly_.instagram.com\tTRUE\t/\tTRUE\t{six_months}\tsessionid\tvalid_ig\n"
    );
    let ig_only = parse_netscape_cookies_for_domains_at(
        &multi_site_txt,
        &["instagram.com".to_string(), "instagr.am".to_string()],
        now,
    );
    assert_eq!(ig_only.rows.len(), 1);
    assert_eq!(ig_only.status, CookieStatus::Valid);

    // Pattern domain extraction across built-in profiles
    let ig_domains = extract_domains_from_patterns(&[
        r"^https?://(www\.|m\.)?instagram\.com/.*".to_string(),
        r"^https?://instagr\.am/.*".to_string(),
    ]);
    assert_eq!(ig_domains, vec!["instagr.am", "instagram.com"]);

    let x_domains = extract_domains_from_patterns(&[
        r"^https?://(www\.)?(x|twitter)\.com/.*".to_string(),
    ]);
    assert_eq!(x_domains, vec!["twitter.com", "x.com"]);

    // 3. Full browser cookies.txt -> import_profile_cookie for instagram extracts only Instagram rows
    let tmp = TempDir::new().unwrap();
    let svc = CoreService::open(tmp.path()).unwrap();
    let browser_cookies = format!(
        "# Netscape HTTP Cookie File\n\
         .youtube.com\tTRUE\t/\tTRUE\t{six_months}\tLOGIN_INFO\tYT_SECRET_123\n\
         .x.com\tTRUE\t/\tTRUE\t{six_months}\tauth_token\tX_SECRET_456\n\
         #HttpOnly_.instagram.com\tTRUE\t/\tTRUE\t{six_months}\tsessionid\tIG_SECRET_789\n\
         .i.instagram.com\tTRUE\t/\tTRUE\t{one_day}\tmid\tIG_MID_000\n\
         .instagr.am\tTRUE\t/\tTRUE\t0\trur\tIG_RUR_111\n"
    );
    let src_file = tmp.path().join("browser_all_cookies.txt");
    std::fs::write(&src_file, &browser_cookies).unwrap();

    let (filtered_txt, matched_cnt) =
        filter_netscape_cookies_by_domains(&browser_cookies, &ig_domains);
    assert_eq!(matched_cnt, 3);
    assert!(filtered_txt.contains("#HttpOnly_.instagram.com"));
    assert!(!filtered_txt.contains("youtube.com"));
    assert!(!filtered_txt.contains("x.com"));

    let imported = svc
        .import_profile_cookie(ImportProfileCookieRequest {
            v: 1,
            profile_id: "instagram".to_string(),
            file_path: src_file.to_string_lossy().to_string(),
            filter_by_profile_domains: true,
        })
        .unwrap();
    assert_eq!(imported.original_cookie_count, 5);
    assert_eq!(imported.cookie_summary.id, "instagram");
    assert_eq!(imported.cookie_summary.cookie_count, 3);
    assert_eq!(imported.cookie_summary.status, CookieStatus::Valid);
    assert_eq!(
        imported.profile.network.cookie_profile_id.as_deref(),
        Some("instagram")
    );
    assert!(imported
        .cookie_summary
        .domains
        .iter()
        .all(|d| d.ends_with("instagram.com") || d == "instagr.am"));

    // Security guardrail: raw secrets never appear in serialized response
    let resp_json = serde_json::to_string(&imported).unwrap();
    assert!(!resp_json.contains("IG_SECRET_789"));
    assert!(!resp_json.contains("YT_SECRET_123"));
    assert!(!resp_json.contains("sessionid"));

    // Domain mismatch returns explicit Korean error and does NOT create an empty cookie file
    let yt_only_file = tmp.path().join("yt_only.txt");
    std::fs::write(
        &yt_only_file,
        format!(".youtube.com\tTRUE\t/\tTRUE\t{six_months}\tLOGIN_INFO\tYT_ONLY\n"),
    )
    .unwrap();
    let err = svc
        .import_profile_cookie(ImportProfileCookieRequest {
            v: 1,
            profile_id: "pixiv".to_string(),
            file_path: yt_only_file.to_string_lossy().to_string(),
            filter_by_profile_domains: true,
        })
        .unwrap_err();
    assert_eq!(err.code(), "validation_error");
    assert!(err
        .to_string()
        .contains("선택한 파일에 이 사이트 도메인용 쿠키가 없습니다"));
    assert!(!tmp.path().join("cookies").join("pixiv.txt").exists());
}

#[tokio::test]
async fn test_gallerydl_cr_progress_sleep_and_priority() {
    // 1. Temporary config injects `downloader.progress = 0.5` by default and respects user override
    let globals = GlobalDefaults::default();
    let profiles = default_sample_profiles();
    let mut ig = profiles.iter().find(|p| p.id == "instagram").unwrap().clone();
    let eff_default = merge_config(&globals, Some(&ig), &JobOverrides::default(), false);
    let cfg_default = gallerydl::build_temp_config(&eff_default, None, None);
    assert_eq!(cfg_default["downloader"]["progress"], serde_json::json!(0.5));

    ig.engine_options.gallery_dl.options.insert(
        "downloader".to_string(),
        serde_json::json!({ "progress": 1.5 }),
    );
    let eff_custom = merge_config(&globals, Some(&ig), &JobOverrides::default(), false);
    let cfg_custom = gallerydl::build_temp_config(&eff_custom, None, None);
    assert_eq!(cfg_custom["downloader"]["progress"], serde_json::json!(1.5));

    // 2. Direct parser tests for gallery-dl stderr formats
    let p1 = gallerydl::parse_gallery_dl_progress("  12.34MB / 28.50MB  4.20MB/s   ").unwrap();
    assert!(p1.downloaded_bytes.unwrap() > 12_000_000);
    assert!(p1.total_bytes.unwrap() > 28_000_000);
    assert!(p1.speed_bps.unwrap() > 4_000_000.0);
    assert!((p1.percent.unwrap() - 43.3).abs() < 0.2);
    assert!(p1.eta_sec.is_some());

    let p2 = gallerydl::parse_gallery_dl_progress("512.00kB / 1.25MB  256.00kB/s").unwrap();
    assert_eq!(p2.downloaded_bytes, Some(524_288));
    assert_eq!(p2.total_bytes, Some(1_310_720));
    assert!((p2.percent.unwrap() - 40.0).abs() < 0.1);

    let p3 = gallerydl::parse_gallery_dl_progress("12.34MB  4.20MB/s").unwrap();
    assert!(p3.downloaded_bytes.is_some());
    assert!(p3.total_bytes.is_none());
    assert!(p3.percent.is_none());
    assert!(p3.speed_bps.is_some());

    let p4 = gallerydl::parse_gallery_dl_progress(
        "[download]  42.5% of 28.50MiB at 4.20MiB/s ETA 00:04",
    )
    .unwrap();
    assert_eq!(p4.percent, Some(42.5));
    assert!(p4.total_bytes.is_some());

    // 3. Sleep / 429 status detection
    let s1 = gallerydl::detect_gallery_dl_sleep("[instagram][info] Sleeping 8.42 seconds (request)")
        .unwrap();
    assert!(s1.contains("요청 간격 대기 중"));
    let s2 =
        gallerydl::detect_gallery_dl_sleep("[instagram][warning] HTTP 429 Too Many Requests (300 seconds)")
            .unwrap();
    assert!(s2.contains("429"));

    // 4. Async CR/LF stream parsing with interleaved `\r` progress + `\r\n` log lines
    let raw_stream = concat!(
        "\r  5.00MB / 20.00MB  2.50MB/s",
        "\r 10.00MB / 20.00MB  5.00MB/s",
        "\r 20.00MB / 20.00MB  5.00MB/s\n",
        "[instagram][info] Sleeping 6.0 seconds (request)\r\n"
    );
    let prog_state = std::sync::Mutex::new(gallerydl::GalleryProgressState::with_max_items(None));
    let events = Arc::new(std::sync::Mutex::new(Vec::<CoreEventPayload>::new()));
    let events_cb = events.clone();

    process::read_lossy_cr_lf(std::io::Cursor::new(raw_stream.as_bytes()), |seg, is_cr| {
        let _ = gallerydl::dispatch_stderr_segment(seg, is_cr, &prog_state, &|evt| {
            events_cb.lock().unwrap().push(evt);
        });
    })
    .await;

    let emitted = events.lock().unwrap();
    let progress_events: Vec<&ProgressPayload> = emitted
        .iter()
        .filter_map(|e| match e {
            CoreEventPayload::Progress { progress } => Some(progress),
            _ => None,
        })
        .collect();
    assert!(progress_events.len() >= 4, "expected >= 4 progress events, got {}", progress_events.len());

    // First progress event reflects 25% of large file (Priority 2: no max_items -> file percent)
    match progress_events[0] {
        ProgressPayload::Determinate {
            percent,
            indeterminate,
            speed_bps,
            ..
        } => {
            assert!((percent.unwrap() - 25.0).abs() < 0.2);
            assert!(!indeterminate);
            assert!(speed_bps.unwrap() > 2_000_000.0);
        }
        _ => panic!("expected determinate"),
    }
    // Last progress event reflects sleep status text
    match progress_events.last().unwrap() {
        ProgressPayload::Determinate { status_text, .. } => {
            assert!(status_text.as_deref().unwrap_or("").contains("요청 간격 대기 중"));
        }
        _ => panic!("expected determinate"),
    }

    // 5. Verify all 3 priority scenarios in GalleryProgressState
    // Case A: max_items = Some(80) -> N / max 80 & percent = 10.0%
    let mut st_max = gallerydl::GalleryProgressState::with_max_items(Some(80));
    st_max.current_items = 8;
    match st_max.build_progress_payload() {
        ProgressPayload::Determinate {
            percent,
            current_item,
            total_items,
            total_items_is_max,
            indeterminate,
            ..
        } => {
            assert_eq!(percent, Some(10.0));
            assert_eq!(current_item, Some(8));
            assert_eq!(total_items, Some(80));
            assert!(total_items_is_max);
            assert!(!indeterminate);
        }
        _ => panic!("expected determinate"),
    }

    // Case B: max_items = None & no active file total_bytes -> indeterminate: true, percent: None
    let mut st_indet = gallerydl::GalleryProgressState::with_max_items(None);
    st_indet.current_items = 8;
    match st_indet.build_progress_payload() {
        ProgressPayload::Determinate {
            percent,
            current_item,
            total_items,
            indeterminate,
            ..
        } => {
            assert_eq!(percent, None);
            assert_eq!(current_item, Some(8));
            assert_eq!(total_items, None);
            assert!(indeterminate);
        }
        _ => panic!("expected determinate"),
    }

    // Case C: max_items = None + active large .mp4 download -> individual file percent & speed
    let mut st_file = gallerydl::GalleryProgressState::with_max_items(None);
    st_file.current_items = 1;
    st_file.downloaded_bytes = Some(15_000_000);
    st_file.total_bytes = Some(30_000_000);
    st_file.speed_bps = Some(5_000_000.0);
    match st_file.build_progress_payload() {
        ProgressPayload::Determinate {
            percent,
            indeterminate,
            speed_bps,
            eta_sec,
            ..
        } => {
            assert_eq!(percent, Some(50.0));
            assert!(!indeterminate);
            assert_eq!(speed_bps, Some(5_000_000.0));
            assert_eq!(eta_sec, Some(3));
        }
        _ => panic!("expected determinate"),
    }

    // Image extension helper
    assert!(gallerydl::is_image_file(Path::new("a.jpg")));
    assert!(gallerydl::is_image_file(Path::new("a.WEBP")));
    assert!(!gallerydl::is_image_file(Path::new("a.mp4")));
}

#[test]
fn test_gallerydl_carousel_num_mapping_and_media_folder_split() {
    let globals = GlobalDefaults {
        download_root: "D:/Downloads".to_string(),
        ..GlobalDefaults::default()
    };
    let profiles = default_sample_profiles();

    // 1. Instagram default profile: `{date}_{id}_{num}` -> safe conditional zero-padded num, archive_abort_after=20
    let ig = profiles.iter().find(|p| p.id == "instagram").unwrap();
    assert_eq!(ig.output.archive_abort_after, Some(20));
    let eff_ig = merge_config(&globals, Some(ig), &JobOverrides::default(), false);
    let cfg_ig = gallerydl::build_temp_config(&eff_ig, None, None);
    let ig_fn = cfg_ig["extractor"]["instagram"]["filename"].as_str().unwrap();
    assert_eq!(
        ig_fn,
        "{date:%Y%m%d}_{post_shortcode|shortcode|media_id}{num:?_//>02}.{extension}"
    );
    // Must not duplicate `[id]` or use literal `|1` fallback (which prints "None" in gallery-dl)
    assert!(!ig_fn.contains("[{post_shortcode"));
    assert!(!ig_fn.contains("|1}"));

    // Even when a user/legacy profile has `{date}_{title}_[{id}]` (no `{num}`), Instagram
    // must NOT duplicate `[id]` and MUST guarantee `{num:?_//>02}` so carousels never collide.
    let mut ig_legacy_tpl = ig.clone();
    ig_legacy_tpl.output.filename_policy = Some(FilenamePolicy {
        folder_template: "{site}/{playlist_or_uploader}".to_string(),
        filename_template: "{date}_{title}_[{id}]".to_string(),
        ..FilenamePolicy::default()
    });
    let eff_ig_leg = merge_config(&globals, Some(&ig_legacy_tpl), &JobOverrides::default(), false);
    let cfg_ig_leg = gallerydl::build_temp_config(&eff_ig_leg, None, None);
    assert_eq!(
        cfg_ig_leg["extractor"]["instagram"]["filename"],
        "{date:%Y%m%d}_{post_shortcode|shortcode|media_id}{num:?_//>02}.{extension}"
    );

    // 2. X (Twitter) 4-image tweet: `{date}_{id}_{num}` & `{date}_{title}_[{id}]`
    let x = profiles.iter().find(|p| p.id == "x_twitter").unwrap();
    let eff_x = merge_config(&globals, Some(x), &JobOverrides::default(), false);
    let cfg_x = gallerydl::build_temp_config(&eff_x, None, None);
    assert_eq!(
        cfg_x["extractor"]["twitter"]["filename"],
        "{date:%Y%m%d}_{tweet_id|id}{num:?_//>02}.{extension}"
    );

    // 3. Pixiv multi-page manga: `{id}_p{num}` preserves page 0 without `?` hiding `0`
    let pixiv = profiles.iter().find(|p| p.id == "pixiv").unwrap();
    let eff_px = merge_config(&globals, Some(pixiv), &JobOverrides::default(), false);
    let cfg_px = gallerydl::build_temp_config(&eff_px, None, None);
    assert_eq!(
        cfg_px["extractor"]["pixiv"]["filename"],
        "{id}_p{num}.{extension}"
    );

    // Pixiv inheriting `{date}_{title}_[{id}]` (no `{num}`) appends `_p{num}` cleanly
    let mut px_global = pixiv.clone();
    px_global.output.filename_policy = Some(FilenamePolicy {
        filename_template: "{date}_{title}_[{id}]".to_string(),
        ..FilenamePolicy::default()
    });
    let eff_px_g = merge_config(&globals, Some(&px_global), &JobOverrides::default(), false);
    let cfg_px_g = gallerydl::build_temp_config(&eff_px_g, None, None);
    assert_eq!(
        cfg_px_g["extractor"]["pixiv"]["filename"],
        "{date:%Y%m%d}_{title|id}_[{id}]_p{num}.{extension}"
    );

    // 4. Media folder separation (Images / Videos) uses gallery-dl `classify` postprocessor
    // so `gallery-dl` checks disk existence and saves directly into `Images/` and `Videos/`.
    assert_eq!(
        cfg_ig["extractor"]["directory"],
        serde_json::json!(["Instagram", "{user[username]|username}"])
    );
    // Profile URL pins target account so Instagram collab posts stay inside `iimurayuna` folder
    let cfg_ig_profile = gallerydl::build_temp_config_for_url(
        &eff_ig,
        None,
        None,
        Some("https://www.instagram.com/iimurayuna/"),
    );
    assert_eq!(
        cfg_ig_profile["extractor"]["directory"],
        serde_json::json!(["Instagram", "iimurayuna"])
    );
    let cfg_ig_stories = gallerydl::build_temp_config_for_url(
        &eff_ig,
        None,
        None,
        Some("https://www.instagram.com/stories/iimurayuna/"),
    );
    assert_eq!(
        cfg_ig_stories["extractor"]["directory"],
        serde_json::json!(["Instagram", "iimurayuna"])
    );
    let cfg_ig_single = gallerydl::build_temp_config_for_url(
        &eff_ig,
        None,
        None,
        Some("https://www.instagram.com/p/DhLV1JrEj-R/"),
    );
    assert_eq!(
        cfg_ig_single["extractor"]["directory"],
        serde_json::json!(["Instagram", "{user[username]|username}"])
    );
    assert_eq!(
        filename::extract_profile_account_from_url(
            "https://www.instagram.com/stories/highlights/12345/",
            "instagram"
        ),
        None
    );
    let pps = cfg_ig["extractor"]["postprocessors"].as_array().unwrap();
    let classify = pps.iter().find(|p| p["name"] == "classify").unwrap();
    assert!(classify["mapping"]["Images"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e == "jpg"));
    assert!(classify["mapping"]["Videos"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e == "mp4"));

    // 5. Post-download media folder split for yt-dlp / any engine (no double-nesting)
    let tmp = TempDir::new().unwrap();
    let img_file = tmp.path().join("photo_01.jpg");
    let vid_file = tmp.path().join("reel_01.mp4");
    std::fs::write(&img_file, b"img").unwrap();
    std::fs::write(&vid_file, b"vid").unwrap();

    let split_policy = FilenamePolicy {
        split_media_folders: true,
        ..FilenamePolicy::default()
    };
    let moved_img = filename::apply_post_download_filename_policy(&img_file, &split_policy).unwrap();
    let moved_vid = filename::apply_post_download_filename_policy(&vid_file, &split_policy).unwrap();
    assert_eq!(moved_img.parent().unwrap().file_name().unwrap(), "Images");
    assert_eq!(moved_vid.parent().unwrap().file_name().unwrap(), "Videos");

    // Re-running on a file already inside `Images` must NOT create `Images/Images`
    let moved_again =
        filename::apply_post_download_filename_policy(&moved_img, &split_policy).unwrap();
    assert_eq!(moved_again, moved_img);
}

#[test]
fn test_portable_relative_paths_and_folder_relocation() {
    let portable = TempDir::new().unwrap();
    let tools_dir = portable.path().join("Tools");
    std::fs::create_dir_all(&tools_dir).unwrap();
    for bin in [
        "yt-dlp.exe",
        "gallery-dl_windows.exe",
        "ffmpeg.exe",
        "ffprobe.exe",
    ] {
        std::fs::write(tools_dir.join(bin), b"stub").unwrap();
    }

    let app_data = portable.path().join("app_data");
    let svc = CoreService::open(&app_data).unwrap();

    // Disk JSON persists portable relative paths (.\downloads, .\Tools\...)
    let disk_json = std::fs::read_to_string(app_data.join("global_defaults.json")).unwrap();
    assert!(
        disk_json.contains(r".\\downloads") || disk_json.contains("./downloads"),
        "expected relative download_root in disk JSON: {disk_json}"
    );
    assert!(
        disk_json.contains(r".\\Tools\\yt-dlp.exe") || disk_json.contains("./Tools/yt-dlp.exe"),
        "expected relative yt_dlp path in disk JSON: {disk_json}"
    );

    // In-memory globals resolve to absolute paths inside portable folder
    let mem = svc.get_global_defaults();
    assert!(Path::new(&mem.download_root).is_absolute());
    assert!(Path::new(&mem.binaries.yt_dlp).is_file());
    assert!(Path::new(&mem.binaries.gallery_dl).is_file());
    assert!(Path::new(&mem.binaries.ffmpeg).is_file());
    assert!(Path::new(&mem.binaries.ffprobe).is_file());

    // Stale hardcoded absolute paths from another PC auto-recover to local <portable>/Tools/
    let stale_json = r#"{
        "schema_version": 1,
        "download_root": ".\\downloads",
        "binaries": {
            "yt_dlp": "Z:\\NonExistentOldDrive\\Tools\\yt-dlp.exe",
            "gallery_dl": "Z:\\NonExistentOldDrive\\Tools\\gallery-dl_windows.exe",
            "ffmpeg": "Z:\\NonExistentOldDrive\\Tools\\ffmpeg.exe",
            "ffprobe": "Z:\\NonExistentOldDrive\\Tools\\ffprobe.exe"
        }
    }"#;
    std::fs::write(app_data.join("global_defaults.json"), stale_json).unwrap();
    let svc2 = CoreService::open(&app_data).unwrap();
    let recovered = svc2.get_global_defaults();
    assert!(Path::new(&recovered.binaries.yt_dlp).is_file());
    assert!(Path::new(&recovered.binaries.gallery_dl).is_file());
    assert!(Path::new(&recovered.binaries.ffmpeg).is_file());
    assert!(Path::new(&recovered.binaries.ffprobe).is_file());
}

#[tokio::test]
async fn test_in_place_job_rerun_defaults_and_app_version() {
    // 1. Default post-processing and audio format preserve originals without re-encoding
    let defaults = GlobalDefaults::default();
    assert_eq!(defaults.default_ffmpeg_preset, FfmpegPreset::None);
    assert_eq!(defaults.default_audio_format, AudioFormat::Best);
    for p in default_sample_profiles() {
        assert_eq!(
            p.post_process.ffmpeg_preset,
            FfmpegPreset::None,
            "sample profile '{}' should default to FfmpegPreset::None",
            p.id
        );
    }

    // 2. AppPathsInfo exposes crate version
    let tmp = TempDir::new().unwrap();
    let svc = CoreService::open(tmp.path()).unwrap();
    assert_eq!(svc.app_paths().app_version, env!("CARGO_PKG_VERSION"));

    // 3. Re-enqueuing same URL (with/without trailing slash) & CheckUpdates/Retry reuse same job_id in-place
    let mut rx = svc.subscribe_events();
    async fn wait_terminal(
        rx: &mut tokio::sync::broadcast::Receiver<media_crawler_core::protocol::CoreEvent>,
        target_id: &str,
    ) -> bool {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
        while tokio::time::Instant::now() < deadline {
            if let Ok(Ok(evt)) =
                tokio::time::timeout(std::time::Duration::from_secs(2), rx.recv()).await
            {
                if evt.job_id == target_id
                    && matches!(
                        evt.payload,
                        CoreEventPayload::Failed { .. }
                            | CoreEventPayload::Completed { .. }
                            | CoreEventPayload::Cancelled { .. }
                    )
                {
                    return true;
                }
            }
        }
        false
    }

    let first = svc
        .enqueue_download(EnqueueDownloadRequest {
            url: Some("https://twitch.tv/sample_user".to_string()),
            engine_override: Some(EngineKind::Streamlink),
            ..EnqueueDownloadRequest::default()
        })
        .await
        .unwrap();
    assert!(wait_terminal(&mut rx, &first.job_id).await);
    assert_eq!(svc.list_jobs(ListJobsFilter::default()).unwrap().jobs.len(), 1);

    // Re-enqueuing with trailing slash reuses the exact same job_id instead of spawning a duplicate card
    let second = svc
        .enqueue_download(EnqueueDownloadRequest {
            url: Some("https://twitch.tv/sample_user/".to_string()),
            engine_override: Some(EngineKind::Streamlink),
            ..EnqueueDownloadRequest::default()
        })
        .await
        .unwrap();
    assert_eq!(second.job_id, first.job_id);
    assert!(wait_terminal(&mut rx, &first.job_id).await);
    assert_eq!(svc.list_jobs(ListJobsFilter::default()).unwrap().jobs.len(), 1);

    // Control CheckUpdates & Retry also update the same job_id in-place
    let check_res = svc
        .control_job(ControlJobRequest {
            v: 1,
            job_id: first.job_id.clone(),
            action: JobControlAction::CheckUpdates,
        })
        .await
        .unwrap();
    assert_eq!(check_res.job_id, first.job_id);
    assert!(wait_terminal(&mut rx, &first.job_id).await);
    assert_eq!(svc.list_jobs(ListJobsFilter::default()).unwrap().jobs.len(), 1);

    let retry_res = svc
        .control_job(ControlJobRequest {
            v: 1,
            job_id: first.job_id.clone(),
            action: JobControlAction::Retry,
        })
        .await
        .unwrap();
    assert_eq!(retry_res.job_id, first.job_id);
    assert!(wait_terminal(&mut rx, &first.job_id).await);
    assert_eq!(svc.list_jobs(ListJobsFilter::default()).unwrap().jobs.len(), 1);
}

#[test]
fn test_streamlink_args_cookies_redaction_and_live_progress() {
    use media_crawler_core::profile::detect_tools_binaries;
    use media_crawler_core::runner::streamlink;

    let tmp = TempDir::new().unwrap();
    let tools_dir = tmp.path().join("Tools");
    let app_data = tmp.path().join("app_data");
    std::fs::create_dir_all(&tools_dir).unwrap();
    std::fs::create_dir_all(&app_data).unwrap();
    std::fs::write(tools_dir.join("streamlink-8.6.3.exe"), b"stub").unwrap();
    let detected = detect_tools_binaries(&app_data);
    assert!(detected.streamlink.to_ascii_lowercase().ends_with("streamlink-8.6.3.exe"));

    // Exact `streamlink.exe` takes precedence over `streamlink-*.exe`
    std::fs::write(tools_dir.join("streamlink.exe"), b"stub").unwrap();
    let detected_exact = detect_tools_binaries(&app_data);
    assert!(detected_exact.streamlink.to_ascii_lowercase().ends_with("streamlink.exe"));

    // Write Netscape cookie file for twitch.tv
    let future = (Utc::now() + Duration::days(30)).timestamp();
    let secret = "TWITCH_SUPER_SECRET_AUTH_999";
    let cookie_path = tmp.path().join("twitch_cookies.txt");
    std::fs::write(
        &cookie_path,
        format!(
            "# Netscape HTTP Cookie File\n\
             .twitch.tv\tTRUE\t/\tTRUE\t{future}\tauth-token\t{secret}\n\
             .example.com\tTRUE\t/\tTRUE\t{future}\tother\tignored\n"
        ),
    )
    .unwrap();

    let globals = GlobalDefaults {
        default_quality_preset: QualityPreset::P1080,
        default_proxy: Some("http://127.0.0.1:7890".to_string()),
        ..GlobalDefaults::default()
    };
    let eff = merge_config(&globals, None, &JobOverrides::default(), false);
    let ts_path = tmp.path().join("20261223_120000_streamer_live.ts");
    let args = streamlink::build_streamlink_args(
        "https://www.twitch.tv/streamer",
        &eff,
        &ts_path,
        Some(&cookie_path),
    )
    .unwrap();

    assert!(args.windows(2).any(|w| w == ["-o", &ts_path.to_string_lossy()]));
    assert!(args.windows(2).any(|w| w == ["--http-proxy", "http://127.0.0.1:7890"]));
    assert!(args.windows(2).any(|w| w == ["--http-cookie", &format!("auth-token={secret}")]));
    assert!(!args.iter().any(|a| a.contains("other=ignored")));
    assert_eq!(args.last().map(String::as_str), Some("1080p60,1080p,720p60,720p,best"));

    // Redacted command line must NEVER expose secret cookie value
    let redacted = streamlink::redact_streamlink_args(&args);
    let joined = redacted.join(" ");
    assert!(!joined.contains(secret));
    assert!(joined.contains("auth-token=[REDACTED]"));

    // Live progress calculation: 650,000 bytes in 1.0 sec = 5,200,000 bps (5.2 Mbps)
    match streamlink::compute_live_progress(1_000_000, 1_650_000, 1.0, 754) {
        ProgressPayload::Live {
            elapsed_sec,
            recorded_bytes,
            bitrate_bps,
        } => {
            assert_eq!(elapsed_sec, 754);
            assert_eq!(recorded_bytes, 1_650_000);
            let bps = bitrate_bps.unwrap();
            assert!((bps - 5_200_000.0).abs() < 1.0);
        }
        _ => panic!("expected ProgressPayload::Live"),
    }

    // `.ts` container is accepted by mp4_faststart remux guard
    assert!(ffmpeg::is_mp4_faststart_compatible(Path::new("live_rec.ts")));

    // `streamlink --json` parsing
    let json_sample = r#"{
        "plugin": "twitch",
        "metadata": { "title": "Evening Live", "author": "streamer" },
        "streams": {
            "1080p60": { "type": "hls" },
            "audio_only": { "type": "hls" }
        }
    }"#;
    let meta = streamlink::parse_inspect_json(json_sample).unwrap();
    assert_eq!(meta.title.as_deref(), Some("Evening Live"));
    assert_eq!(meta.uploader.as_deref(), Some("streamer"));
    assert_eq!(meta.formats.len(), 2);
}

#[tokio::test]
async fn test_local_http_rpc_auth_routing_and_auto_fallback() {
    use media_crawler_core::rpc_boundary::{
        read_rpc_state, ClientTransportMode, HttpLocalRpcServer, LocalOrHeadlessClient,
    };

    let tmp = TempDir::new().unwrap();
    let app_data = tmp.path().join("app_data");
    let core = Arc::new(CoreService::open(&app_data).unwrap());
    let dispatcher = Arc::new(CoreRpcDispatcher::new(core.clone()));

    let handle = HttpLocalRpcServer::start(&app_data, dispatcher)
        .await
        .unwrap();
    let state = read_rpc_state(&app_data).expect("rpc_state.json must exist while server runs");
    assert_eq!(state.port, handle.addr().port());
    assert_eq!(state.token, handle.token());

    let http = reqwest::Client::new();
    let rpc_payload = RpcRequest {
        v: 1,
        id: "auth-check".to_string(),
        method: "ping".to_string(),
        params: serde_json::json!({}),
    };

    // 1. Missing Authorization header -> 401 Unauthorized
    let no_auth = http.post(&state.url).json(&rpc_payload).send().await.unwrap();
    assert_eq!(no_auth.status(), reqwest::StatusCode::UNAUTHORIZED);

    // 2. Wrong Bearer token -> 401 Unauthorized
    let bad_auth = http
        .post(&state.url)
        .bearer_auth("wrong-token-value")
        .json(&rpc_payload)
        .send()
        .await
        .unwrap();
    assert_eq!(bad_auth.status(), reqwest::StatusCode::UNAUTHORIZED);

    // 3. Valid Bearer token -> 200 OK and routes to live CoreService
    let client = LocalOrHeadlessClient::new(&app_data);
    let (ping_val, mode) = client
        .call_with_mode("ping", serde_json::json!({}))
        .await
        .unwrap();
    assert_eq!(mode, ClientTransportMode::LocalRpc);
    assert_eq!(ping_val["pong"], true);

    // Inspect URL via live HTTP RPC
    let (insp_val, insp_mode) = client
        .call_with_mode(
            "inspect_url",
            serde_json::json!({
                "v": 1,
                "url": "https://x.com/user/status/123",
                "fetch_metadata": false
            }),
        )
        .await
        .unwrap();
    assert_eq!(insp_mode, ClientTransportMode::LocalRpc);
    assert_eq!(insp_val["site_profile_id"], "x_twitter");

    // 4. Shutdown server -> `.rpc_state.json` removed -> automatic headless fallback
    handle.shutdown();
    assert!(read_rpc_state(&app_data).is_none());

    let (profiles_val, fallback_mode) = client
        .call_with_mode("site_profiles.list", serde_json::json!({}))
        .await
        .unwrap();
    assert_eq!(fallback_mode, ClientTransportMode::Headless);
    assert!(profiles_val.as_array().unwrap().len() >= 4);
}

#[tokio::test]
async fn test_custom_cli_end_to_end_streaming_archive_and_postprocess() {
    use media_crawler_core::profile::{
        CustomCliOptions, EngineOptions, GalleryDlOptions, NetworkConfig, OutputConfig,
        PostProcessConfig, SiteProfile, SiteRouting, StreamlinkOptions, YtDlpOptions,
    };
    use media_crawler_core::protocol::{
        TestCustomCliRequest, UpsertCookieProfileRequest, PROTOCOL_VERSION,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let tmp = TempDir::new().unwrap();
    let app_data = tmp.path().join("app_data");
    let dl_root = tmp.path().join("downloads");
    std::fs::create_dir_all(&app_data).unwrap();
    std::fs::create_dir_all(&dl_root).unwrap();

    // 1. Spawn local HTTP test server that records headers and serves 2 media items
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let hit_count = Arc::new(AtomicUsize::new(0));
    let seen_headers = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));

    let hits_srv = hit_count.clone();
    let hdrs_srv = seen_headers.clone();
    let server_task = tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let hits = hits_srv.clone();
            let hdrs = hdrs_srv.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 8192];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                if n == 0 {
                    return;
                }
                let req_text = String::from_utf8_lossy(&buf[..n]).into_owned();
                hits.fetch_add(1, Ordering::SeqCst);
                hdrs.lock().unwrap().push(req_text.clone());

                let (ct, body): (&str, Vec<u8>) = if req_text.contains("GET /media/clip.mp4") {
                    ("video/mp4", vec![0x00, 0x00, 0x00, 0x18, b'f', b't', b'y', b'p', b'i', b's', b'o', b'm'])
                } else {
                    ("image/png", vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3, 4])
                };
                let resp_hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(resp_hdr.as_bytes()).await;
                let _ = stream.write_all(&body).await;
                let _ = stream.flush().await;
            });
        }
    });

    // 2. Write mock custom CLI extractor script (valid v1 CustomCliOutput JSON on stdout)
    let mock_json = serde_json::json!({
        "v": 1,
        "title": "Sample Gallery 🎵",
        "uploader": "TestArtist",
        "items": [
            {
                "url": format!("http://127.0.0.1:{port}/media/pic.png"),
                "filename": "cover 🎵.png",
                "type": "image",
                "headers": {
                    "Referer": "https://custom.local/post/42",
                    "User-Agent": "CustomBot/1.0",
                    "X-Custom-Auth": "header-ok"
                }
            },
            {
                "url": format!("http://127.0.0.1:{port}/media/clip.mp4"),
                "filename": "movie_01.mp4",
                "type": "video",
                "headers": {
                    "Referer": "https://custom.local/post/42",
                    "User-Agent": "CustomBot/1.0",
                    "X-Custom-Auth": "header-ok"
                }
            }
        ]
    });
    let json_file = tmp.path().join("mock_output.json");
    std::fs::write(&json_file, serde_json::to_string(&mock_json).unwrap()).unwrap();

    let extractor_cmd = tmp.path().join("mock_extractor.cmd");
    std::fs::write(
        &extractor_cmd,
        format!("@echo off\r\ntype \"{}\"\r\n", json_file.display()),
    )
    .unwrap();

    // 3. Write mock ffmpeg script so post-processing hook executes deterministically
    let mock_ffmpeg = tmp.path().join("mock_ffmpeg.cmd");
    std::fs::write(
        &mock_ffmpeg,
        "@echo off\r\n\
         setlocal enabledelayedexpansion\r\n\
         set \"INFILE=\"\r\n\
         set \"OUTFILE=\"\r\n\
         :loop\r\n\
         if \"%~1\"==\"\" goto done\r\n\
         if \"%~1\"==\"-i\" (set \"INFILE=%~2\" & shift & shift & goto loop)\r\n\
         set \"OUTFILE=%~1\"\r\n\
         shift\r\n\
         goto loop\r\n\
         :done\r\n\
         copy /Y \"%INFILE%\" \"%OUTFILE%\" >nul\r\n\
         echo progress=end\r\n",
    )
    .unwrap();

    // 4. Initialize CoreService, configure mock ffmpeg, cookie profile, and custom_cli site profile
    let svc = CoreService::open(&app_data).unwrap();
    let mut globals = svc.get_global_defaults();
    globals.download_root = dl_root.to_string_lossy().to_string();
    globals.filename_policy.emoji_policy = EmojiPolicy::Remove;
    globals.filename_policy.split_media_folders = true;
    globals.binaries.ffmpeg = mock_ffmpeg.to_string_lossy().to_string();
    globals.binaries.ffprobe = String::new();
    svc.update_global_defaults(globals).unwrap();

    let future = (Utc::now() + Duration::days(30)).timestamp();
    svc.upsert_cookie_profile(UpsertCookieProfileRequest {
        v: PROTOCOL_VERSION,
        id: "custom_cookie".to_string(),
        filename: "cookies.txt".to_string(),
        netscape_content: format!(
            "# Netscape HTTP Cookie File\n\
             127.0.0.1\tFALSE\t/\tFALSE\t{future}\tsession_id\tCUSTOM_CLI_COOKIE_OK\n"
        ),
    })
    .unwrap();

    let profile = SiteProfile {
        schema_version: 1,
        id: "custom_site".to_string(),
        name: "CustomSite".to_string(),
        description: None,
        description_i18n: Default::default(),
        enabled: true,
        match_patterns: vec![r"^https?://custom\.local/.*".to_string()],
        routing: SiteRouting {
            default_engine: EngineKind::CustomCli,
            overrides: Vec::new(),
        },
        engine_options: EngineOptions {
            yt_dlp: YtDlpOptions::default(),
            gallery_dl: GalleryDlOptions::default(),
            custom_cli: CustomCliOptions {
                command: "cmd.exe".to_string(),
                args: vec!["/C".to_string(), extractor_cmd.to_string_lossy().to_string()],
            },
            streamlink: StreamlinkOptions::default(),
        },
        network: NetworkConfig {
            cookie_profile_id: Some("custom_cookie".to_string()),
            max_concurrency: 1,
            sleep_interval_sec: [0, 0],
            ..NetworkConfig::default()
        },
        output: OutputConfig {
            subfolder: "CustomSite".to_string(),
            use_archive: true,
            inherit_filename_policy: true,
            ..OutputConfig::default()
        },
        post_process: PostProcessConfig {
            ffmpeg_preset: FfmpegPreset::Mp4Faststart,
            custom_ffmpeg_args: Vec::new(),
        },
    };
    svc.upsert_site_profile(profile).unwrap();

    // 5. Verify non-downloading extractor test API
    let test_res = svc
        .test_custom_cli_extractor(TestCustomCliRequest {
            v: PROTOCOL_VERSION,
            command: "cmd.exe".to_string(),
            args: vec!["/C".to_string(), extractor_cmd.to_string_lossy().to_string()],
            url: "https://custom.local/post/42".to_string(),
            cookie_profile_id: Some("custom_cookie".to_string()),
            options: serde_json::json!({}),
        })
        .await
        .unwrap();
    assert_eq!(test_res.title.as_deref(), Some("Sample Gallery 🎵"));
    assert_eq!(test_res.uploader.as_deref(), Some("TestArtist"));
    assert_eq!(test_res.item_count, 2);
    assert_eq!(
        test_res.first_item_url.as_deref(),
        Some(format!("http://127.0.0.1:{port}/media/pic.png").as_str())
    );
    assert_eq!(hit_count.load(Ordering::SeqCst), 0, "test preview must not download files");

    // 6. Execute full download pipeline & collect events
    let mut rx = svc.subscribe_events();
    let enq = svc
        .enqueue_download(EnqueueDownloadRequest {
            v: PROTOCOL_VERSION,
            url: Some("https://custom.local/post/42".to_string()),
            ..EnqueueDownloadRequest::default()
        })
        .await
        .unwrap();

    let mut saw_progress = false;
    let mut saw_post_process = false;
    let mut completed_files: Vec<String> = Vec::new();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(15);
    while tokio::time::Instant::now() < deadline {
        if let Ok(Ok(evt)) = tokio::time::timeout(std::time::Duration::from_secs(1), rx.recv()).await
        {
            if evt.job_id != enq.job_id {
                continue;
            }
            match evt.payload {
                CoreEventPayload::Progress {
                    progress: ProgressPayload::Determinate { .. },
                } => saw_progress = true,
                CoreEventPayload::PostProcess { .. } => saw_post_process = true,
                CoreEventPayload::Completed { saved_files, .. } => {
                    completed_files = saved_files;
                    break;
                }
                CoreEventPayload::Failed { message, .. } => {
                    panic!("custom_cli job failed unexpectedly: {message}");
                }
                _ => {}
            }
        }
    }

    assert!(saw_progress, "expected ProgressPayload::Determinate events");
    assert!(saw_post_process, "expected FFmpeg PostProcess event for clip.mp4");
    assert_eq!(completed_files.len(), 2);
    assert_eq!(hit_count.load(Ordering::SeqCst), 2);

    // Verify custom headers + profile cookie reached the local HTTP server
    let recorded_hdrs = seen_headers.lock().unwrap().join("\n").to_ascii_lowercase();
    assert!(recorded_hdrs.contains("referer: https://custom.local/post/42"));
    assert!(recorded_hdrs.contains("user-agent: custombot/1.0"));
    assert!(recorded_hdrs.contains("x-custom-auth: header-ok"));
    assert!(recorded_hdrs.contains("cookie: session_id=custom_cli_cookie_ok"));

    // Verify FilenamePolicy sanitization (emoji removed) and Images/Videos folder split
    for f in &completed_files {
        assert!(Path::new(f).is_file(), "saved file missing: {f}");
        assert!(!f.contains('🎵'), "emoji should be removed by policy: {f}");
    }
    assert!(completed_files.iter().any(|f| f.contains("Images") && f.ends_with("cover.png")));
    assert!(completed_files.iter().any(|f| f.contains("Videos") && f.ends_with("movie_01.mp4")));

    // 7. Second run (CheckUpdates) skips both items via download-archive with ZERO HTTP requests
    let check_res = svc
        .control_job(ControlJobRequest {
            v: PROTOCOL_VERSION,
            job_id: enq.job_id.clone(),
            action: JobControlAction::CheckUpdates,
        })
        .await
        .unwrap();
    assert_eq!(check_res.job_id, enq.job_id);

    let deadline2 = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
    while tokio::time::Instant::now() < deadline2 {
        if let Ok(Ok(evt)) = tokio::time::timeout(std::time::Duration::from_secs(1), rx.recv()).await
        {
            if evt.job_id == enq.job_id && matches!(evt.payload, CoreEventPayload::Completed { .. })
            {
                break;
            }
        }
    }
    assert_eq!(
        hit_count.load(Ordering::SeqCst),
        2,
        "archive must skip already-downloaded items without re-fetching HTTP"
    );
    let job_after = svc.get_job_status(&enq.job_id).unwrap();
    assert_eq!(job_after.skipped_count, 2);

    server_task.abort();
}

#[test]
fn test_streamlink_metadata_folders_extra_args_and_live_normalization() {
    use media_crawler_core::profile::{
        CustomCliOptions, EngineOptions, GalleryDlOptions, NetworkConfig, OutputConfig,
        PostProcessConfig, SiteProfile, SiteRouting, StreamlinkOptions, YtDlpOptions,
    };
    use media_crawler_core::runner::streamlink::{self, StreamlinkMetadata};

    let globals = GlobalDefaults {
        download_root: "D:/Downloads".to_string(),
        ..GlobalDefaults::default()
    };
    let chzzk = SiteProfile {
        schema_version: 1,
        id: "chzzk".to_string(),
        name: "CHZZK (치지직)".to_string(),
        description: None,
        description_i18n: Default::default(),
        enabled: true,
        match_patterns: vec![r"^https?://(www\.|m\.)?chzzk\.naver\.com/.*".to_string()],
        routing: SiteRouting {
            default_engine: EngineKind::Streamlink,
            overrides: Vec::new(),
        },
        engine_options: EngineOptions {
            yt_dlp: YtDlpOptions::default(),
            gallery_dl: GalleryDlOptions::default(),
            custom_cli: CustomCliOptions::default(),
            streamlink: StreamlinkOptions {
                extra_args: vec!["--hls-live-edge".to_string(), "3".to_string()],
            },
        },
        network: NetworkConfig::default(),
        output: OutputConfig {
            subfolder: "Chzzk/{uploader}".to_string(),
            inherit_filename_policy: false,
            filename_policy: Some(FilenamePolicy {
                folder_template: "Chzzk/{uploader}".to_string(),
                split_media_folders: true,
                ..FilenamePolicy::default()
            }),
            ..OutputConfig::default()
        },
        post_process: PostProcessConfig::default(),
    };

    let eff = merge_config(&globals, Some(&chzzk), &JobOverrides::default(), false);
    let url = "https://chzzk.naver.com/live/783f853d5504c4bf2f07ad78ed2a4ff6";

    // 1. With Streamlink plugin metadata (`author` + `title` + `category`)
    let meta = StreamlinkMetadata {
        id: Some("123456".to_string()),
        author: Some("테스트스트리머".to_string()),
        title: Some("오늘의 치지직 라이브!".to_string()),
        category: Some("Just Chatting".to_string()),
    };
    let path_with_meta = streamlink::build_ts_output_path_with_meta(url, &eff, Some(&meta));
    let s_meta = path_with_meta.to_string_lossy();
    assert!(s_meta.contains("Chzzk") && s_meta.contains("테스트스트리머") && s_meta.contains("Videos"));
    assert!(s_meta.contains("오늘의 치지직 라이브!"));
    assert_eq!(
        streamlink::format_live_card_title(url, Some(&meta)),
        "LIVE · 테스트스트리머 - 오늘의 치지직 라이브!"
    );

    // 2. Without metadata -> falls back to URL channel ID subfolder (never dumps directly into Chzzk/Videos)
    let path_fallback = streamlink::build_ts_output_path_with_meta(url, &eff, None);
    let s_fb = path_fallback.to_string_lossy();
    assert!(s_fb.contains("783f853d5504c4bf2f07ad78ed2a4ff6"));
    assert!(s_fb.contains("Videos"));

    // 3. Plugin extra_args are forwarded to streamlink CLI
    let args = streamlink::build_streamlink_args(url, &eff, &path_with_meta, None).unwrap();
    assert!(args.windows(2).any(|w| w == ["--hls-live-edge", "3"]));

    // 4. Lossless live normalization decision logic
    let chzzk_fmp4 = ffmpeg::MediaContainerInfo {
        format_name: "mov,mp4,m4a,3gp,3g2,mj2".to_string(),
        start_time: Some(18693.701313),
    };
    let plan1 = ffmpeg::decide_live_normalization(Path::new("rec_live.ts"), &chzzk_fmp4).unwrap();
    assert_eq!(plan1.target_ext, "mp4");
    assert!(plan1.use_faststart);

    let offset_ts = ffmpeg::MediaContainerInfo {
        format_name: "mpegts".to_string(),
        start_time: Some(5400.0),
    };
    let plan2 = ffmpeg::decide_live_normalization(Path::new("rec_live.ts"), &offset_ts).unwrap();
    assert_eq!(plan2.target_ext, "ts");
    assert!(!plan2.use_faststart);

    let clean_ts = ffmpeg::MediaContainerInfo {
        format_name: "mpegts".to_string(),
        start_time: Some(0.1),
    };
    assert!(ffmpeg::decide_live_normalization(Path::new("rec_live.ts"), &clean_ts).is_none());
}

#[test]
fn test_v032_date_after_max_items_audio_quality_and_global_cookie_inheritance() {
    use media_crawler_core::profile::normalize_date_after;
    use media_crawler_core::protocol::{AudioQuality, CookieSource};

    // 1. Date normalization & one-time max_items + date_after propagation
    assert_eq!(
        normalize_date_after("2026-12-01"),
        Some(("2026-12-01".to_string(), "20261201".to_string()))
    );
    assert_eq!(
        normalize_date_after("20261115"),
        Some(("2026-11-15".to_string(), "20261115".to_string()))
    );
    assert!(normalize_date_after("invalid").is_none());

    let globals = GlobalDefaults {
        default_cookie_profile_id: Some("global_main".to_string()),
        default_audio_quality: AudioQuality::AacM4a,
        ..GlobalDefaults::default()
    };
    let profiles = default_sample_profiles();
    let ig = profiles.iter().find(|p| p.id == "instagram").unwrap();
    let yt = profiles.iter().find(|p| p.id == "youtube").unwrap();

    // 2. Global cookie default inheritance + Custom / None overrides
    let eff_inherit = merge_config(&globals, Some(ig), &JobOverrides::default(), false);
    assert_eq!(
        eff_inherit.cookie_profile_id.as_deref(),
        Some("global_main"),
        "default profile should inherit GlobalDefaults.default_cookie_profile_id"
    );

    let mut ig_custom = ig.clone();
    ig_custom.network.cookie_source = Some(CookieSource::Custom);
    ig_custom.network.cookie_profile_id = Some("ig_only".to_string());
    let eff_custom = merge_config(&globals, Some(&ig_custom), &JobOverrides::default(), false);
    assert_eq!(eff_custom.cookie_profile_id.as_deref(), Some("ig_only"));

    let mut ig_none = ig.clone();
    ig_none.network.cookie_source = Some(CookieSource::None);
    let eff_none = merge_config(&globals, Some(&ig_none), &JobOverrides::default(), false);
    assert_eq!(eff_none.cookie_profile_id, None);

    // Legacy JSON without cookie_source: non-empty cookie_profile_id => Custom, null => InheritGlobal
    let mut legacy_custom = ig.clone();
    legacy_custom.network.cookie_source = None;
    legacy_custom.network.cookie_profile_id = Some("legacy_ig".to_string());
    assert_eq!(
        legacy_custom.network.effective_cookie_source(),
        CookieSource::Custom
    );
    let mut legacy_null = ig.clone();
    legacy_null.network.cookie_source = None;
    legacy_null.network.cookie_profile_id = None;
    assert_eq!(
        legacy_null.network.effective_cookie_source(),
        CookieSource::InheritGlobal
    );

    // 3. gallery-dl receives --range 1-15 and --date-after 2026-12-01
    let gdl_ov = JobOverrides {
        max_items: Some(15),
        date_after: Some("2026-12-01".to_string()),
        ..JobOverrides::default()
    };
    let eff_gdl = merge_config(&globals, Some(ig), &gdl_ov, false);
    let gdl_args = gallerydl::build_execute_args(
        Path::new("cfg.json"),
        &eff_gdl,
        false,
        "https://instagram.com/user/",
    );
    assert!(gdl_args.windows(2).any(|w| w == ["--range", "1-15"]));
    assert!(gdl_args
        .windows(2)
        .any(|w| w == ["--date-after", "2026-12-01"]));

    // 4. yt-dlp receives --max-downloads, --dateafter YYYYMMDD, and lossless AudioQuality -S (no -x)
    let yt_ov = JobOverrides {
        quality_preset: Some(QualityPreset::AudioOnly),
        audio_quality: Some(AudioQuality::Abr128),
        max_items: Some(10),
        date_after: Some("2026-12-05".to_string()),
        ..JobOverrides::default()
    };
    let eff_yt = merge_config(&globals, Some(yt), &yt_ov, false);
    let yt_args = ytdlp::build_download_args("https://youtube.com/watch?v=abc", &eff_yt, None, None);
    assert!(yt_args.windows(2).any(|w| w == ["-f", "ba/b"]));
    assert!(yt_args.windows(2).any(|w| w == ["-S", "abr:128"]));
    assert!(!yt_args.contains(&"-x".to_string()), "lossless audio selection must not transcode");
    assert!(yt_args.windows(2).any(|w| w == ["--max-downloads", "10"]));
    assert!(yt_args.windows(2).any(|w| w == ["--dateafter", "20261205"]));

    // Video + AudioQuality combined in -S
    let yt_vid = merge_config(
        &globals,
        Some(yt),
        &JobOverrides {
            quality_preset: Some(QualityPreset::P1080),
            audio_quality: Some(AudioQuality::AacM4a),
            ..JobOverrides::default()
        },
        false,
    );
    let vid_args = ytdlp::build_download_args("https://youtube.com/watch?v=abc", &yt_vid, None, None);
    assert!(vid_args
        .windows(2)
        .any(|w| w == ["-S", "res:1080,aext:m4a,acodec:aac"]));
}

#[test]
fn test_v040_scheduler_window_next_run_crud_and_gallerydl_extractors() {
    use chrono::{Local, NaiveDate, NaiveTime, TimeZone};
    use media_crawler_core::protocol::{
        ScheduleIntervalKind, ScheduleKind, UpsertScheduleRequest,
    };
    use media_crawler_core::scheduler;

    let mk_local = |y: i32, m: u32, d: u32, h: u32, min: u32| {
        let naive = NaiveDate::from_ymd_opt(y, m, d)
            .unwrap()
            .and_time(NaiveTime::from_hms_opt(h, min, 0).unwrap());
        Local.from_local_datetime(&naive).earliest().unwrap()
    };

    // 1. Active time window (same-day and overnight)
    let noon = mk_local(2026, 12, 23, 12, 0);
    let late_night = mk_local(2026, 12, 23, 22, 30);
    let early_morning = mk_local(2026, 12, 24, 2, 15);
    let morning = mk_local(2026, 12, 24, 8, 0);

    assert!(scheduler::is_within_active_window(noon, None, None));
    assert!(scheduler::is_within_active_window(
        noon,
        Some("09:00"),
        Some("18:00")
    ));
    assert!(!scheduler::is_within_active_window(
        late_night,
        Some("09:00"),
        Some("18:00")
    ));
    // Overnight window 20:00 ~ 03:00
    assert!(scheduler::is_within_active_window(
        late_night,
        Some("20:00"),
        Some("03:00")
    ));
    assert!(scheduler::is_within_active_window(
        early_morning,
        Some("20:00"),
        Some("03:00")
    ));
    assert!(!scheduler::is_within_active_window(
        noon,
        Some("20:00"),
        Some("03:00")
    ));
    assert!(!scheduler::is_within_active_window(
        morning,
        Some("20:00"),
        Some("03:00")
    ));

    // 2. Next run calculation (IntervalMinutes, Daily, Weekly, disabled)
    let req_interval = UpsertScheduleRequest {
        name: "치즈 라이브".to_string(),
        url: "https://chzzk.naver.com/live/sample".to_string(),
        kind: ScheduleKind::LiveWatch,
        enabled: true,
        interval_kind: ScheduleIntervalKind::IntervalMinutes,
        interval_minutes: 5,
        ..UpsertScheduleRequest::default()
    };
    let mut item_int = scheduler::build_schedule_item(req_interval, None).unwrap();
    let next_int = scheduler::compute_next_run_at(&item_int, noon).unwrap();
    assert_eq!(next_int, (noon + Duration::minutes(5)).with_timezone(&Utc));

    item_int.enabled = false;
    assert!(scheduler::compute_next_run_at(&item_int, noon).is_none());

    // Daily: 15:00 when now is 12:00 -> same day 15:00; 10:00 when now is 12:00 -> next day 10:00
    let mut item_daily = scheduler::build_schedule_item(
        UpsertScheduleRequest {
            name: "인스타 정기".to_string(),
            url: "https://www.instagram.com/sample/".to_string(),
            kind: ScheduleKind::PeriodicSync,
            enabled: true,
            interval_kind: ScheduleIntervalKind::Daily,
            time_of_day: Some("15:00".to_string()),
            ..UpsertScheduleRequest::default()
        },
        None,
    )
    .unwrap();
    let next_daily_same = scheduler::compute_next_run_at(&item_daily, noon).unwrap();
    assert_eq!(
        next_daily_same,
        mk_local(2026, 12, 23, 15, 0).with_timezone(&Utc)
    );
    item_daily.time_of_day = Some("10:00".to_string());
    let next_daily_tomorrow = scheduler::compute_next_run_at(&item_daily, noon).unwrap();
    assert_eq!(
        next_daily_tomorrow,
        mk_local(2026, 12, 24, 10, 0).with_timezone(&Utc)
    );

    // Weekly: 2026-12-23 is Wednesday (weekday index 2). Target Friday (4) 04:00 -> 2026-12-25 04:00
    let item_weekly = scheduler::build_schedule_item(
        UpsertScheduleRequest {
            name: "주간 유튜브".to_string(),
            url: "https://www.youtube.com/@sample".to_string(),
            kind: ScheduleKind::PeriodicSync,
            enabled: true,
            interval_kind: ScheduleIntervalKind::Weekly,
            time_of_day: Some("04:00".to_string()),
            weekday: Some(4),
            ..UpsertScheduleRequest::default()
        },
        None,
    )
    .unwrap();
    let next_weekly = scheduler::compute_next_run_at(&item_weekly, noon).unwrap();
    assert_eq!(
        next_weekly,
        mk_local(2026, 12, 25, 4, 0).with_timezone(&Utc)
    );

    // 3. CoreService schedule CRUD & persistence across reopen + extractors dir creation
    let tmp = TempDir::new().unwrap();
    let ext_dir = tmp.path().join("extractors");
    let sched_id = {
        let svc = CoreService::open(tmp.path()).unwrap();
        assert!(ext_dir.exists(), "app_data/extractors should be auto-created");

        let created = svc
            .upsert_schedule(UpsertScheduleRequest {
                name: "치지직 감시".to_string(),
                url: "https://chzzk.naver.com/live/testchan".to_string(),
                kind: ScheduleKind::LiveWatch,
                enabled: true,
                interval_kind: ScheduleIntervalKind::IntervalMinutes,
                interval_minutes: 3,
                active_start_time: Some("20:00".to_string()),
                active_end_time: Some("03:00".to_string()),
                ..UpsertScheduleRequest::default()
            })
            .unwrap();
        assert_eq!(svc.list_schedules().unwrap().len(), 1);
        assert!(created.next_run_at.is_some());

        let toggled = svc.toggle_schedule(&created.id, false).unwrap();
        assert!(!toggled.enabled);
        assert!(toggled.next_run_at.is_none());
        created.id
    };
    // Reopen SQLite and confirm persistence + delete
    {
        let svc2 = CoreService::open(tmp.path()).unwrap();
        let loaded = svc2.get_schedule(&sched_id).unwrap();
        assert_eq!(loaded.name, "치지직 감시");
        assert!(!loaded.enabled);
        assert_eq!(loaded.active_start_time.as_deref(), Some("20:00"));
        assert_eq!(loaded.active_end_time.as_deref(), Some("03:00"));

        svc2.delete_schedule(&sched_id).unwrap();
        assert!(svc2.list_schedules().unwrap().is_empty());
    }

    // 4. hitomi.la routes to gallery-dl via domain heuristics
    let decision = media_crawler_core::router::route_url(
        "https://hitomi.la/manga/sample-12345.html",
        &[],
        None,
        None,
        false,
    );
    assert_eq!(decision.engine, EngineKind::GalleryDl);

    // 5. gallery-dl `-X <extractors_dir>` injection when custom .py extractor exists
    std::fs::write(ext_dir.join("my_custom.py"), b"# extractor stub\n").unwrap();
    let globals = GlobalDefaults::default();
    let mut eff = merge_config(&globals, None, &JobOverrides::default(), false);
    eff.gallery_dl_extractors_dir = Some(ext_dir.clone());
    let gdl_args = gallerydl::build_execute_args(
        Path::new("cfg.json"),
        &eff,
        false,
        "https://hitomi.la/manga/sample-12345.html",
    );
    let ext_str = ext_dir.to_string_lossy().to_string();
    assert!(
        gdl_args
            .windows(2)
            .any(|w| w[0] == "-X" && w[1] == ext_str),
        "expected -X <extractors_dir> in gallery-dl args: {gdl_args:?}"
    );
}

#[test]
fn test_ytdlp_unsupported_site_mode_and_arg_merging() {
    let globals = GlobalDefaults {
        default_pot_provider_args: Some(
            "youtubepot-bgutilhttp:base_url=http://127.0.0.1:4416".to_string(),
        ),
        ..GlobalDefaults::default()
    };

    // 1. unsupported_site_mode + custom_referer + existing extractor_args + pot_provider_args
    //    -> auto --impersonate chrome, --force-generic-extractor, merged --extractor-args, --referer
    let eff = merge_config(
        &globals,
        None,
        &JobOverrides {
            unsupported_site_mode: true,
            custom_referer: Some("https://embed-origin.example.com/page".to_string()),
            extractor_args: Some(
                "youtube:player_client=web;generic:impersonate".to_string(),
            ),
            live_from_start: true,
            embed_chapters: Some(true),
            embed_subs: Some(true),
            sub_langs: Some("ko.*,en.*".to_string()),
            write_info_json: Some(true),
            extra_args: Some(vec!["--embed-metadata".to_string()]),
            ..JobOverrides::default()
        },
        false,
    );

    let args = ytdlp::build_download_args("https://unknown.example.com/watch", &eff, None, None);
    assert!(args.contains(&"--force-generic-extractor".to_string()));
    assert!(args.contains(&"--live-from-start".to_string()));
    assert!(args.contains(&"--embed-chapters".to_string()));
    assert!(args.contains(&"--embed-subs".to_string()));
    assert!(args.windows(2).any(|w| w == ["--sub-langs", "ko.*,en.*"]));
    assert!(args.contains(&"--write-info-json".to_string()));
    assert!(args.windows(2).any(|w| w == ["--impersonate", "chrome"]));
    assert!(args
        .windows(2)
        .any(|w| w == ["--referer", "https://embed-origin.example.com/page"]));

    // Deduplicated --embed-metadata (present in extra_args already)
    assert_eq!(
        args.iter().filter(|a| *a == "--embed-metadata").count(),
        1
    );

    // Semicolon-merged --extractor-args without duplicate `generic:impersonate`
    let ea_idx = args.iter().position(|a| a == "--extractor-args").unwrap();
    assert_eq!(
        args[ea_idx + 1],
        "youtube:player_client=web;generic:impersonate;youtubepot-bgutilhttp:base_url=http://127.0.0.1:4416"
    );

    // Inspect args mirror unsupported_site_mode, merged extractor_args, impersonate, referer
    let inspect_args =
        ytdlp::build_inspect_args("https://unknown.example.com/watch", &eff, None);
    assert!(inspect_args.contains(&"--force-generic-extractor".to_string()));
    assert!(inspect_args.windows(2).any(|w| w == ["--impersonate", "chrome"]));
    assert!(inspect_args
        .windows(2)
        .any(|w| w == ["--referer", "https://embed-origin.example.com/page"]));
    let insp_ea = inspect_args
        .iter()
        .position(|a| a == "--extractor-args")
        .unwrap();
    assert_eq!(
        inspect_args[insp_ea + 1],
        "youtube:player_client=web;generic:impersonate;youtubepot-bgutilhttp:base_url=http://127.0.0.1:4416"
    );

    // 2. Explicit user impersonate value overrides the automatic `chrome` fallback
    let eff_edge = merge_config(
        &globals,
        None,
        &JobOverrides {
            unsupported_site_mode: true,
            impersonate: Some("edge".to_string()),
            ..JobOverrides::default()
        },
        false,
    );
    let edge_args =
        ytdlp::build_download_args("https://unknown.example.com/watch", &eff_edge, None, None);
    assert!(edge_args.windows(2).any(|w| w == ["--impersonate", "edge"]));
    assert!(!edge_args.windows(2).any(|w| w == ["--impersonate", "chrome"]));
}

#[test]
fn test_streamlink_gallerydl_collision_guard_and_auto_switch() {
    use media_crawler_core::profile::{
        CustomCliOptions, EngineOptions, GalleryDlOptions, NetworkConfig, OutputConfig,
        PostProcessConfig, SiteProfile, SiteRouting, StreamlinkOptions, YtDlpOptions,
    };
    use media_crawler_core::router::{route_url_with_hints, RouteHints};
    use media_crawler_core::runner::streamlink;

    let chzzk = SiteProfile {
        schema_version: 1,
        id: "chzzk".to_string(),
        name: "CHZZK".to_string(),
        description: None,
        description_i18n: Default::default(),
        enabled: true,
        match_patterns: vec![r"^https?://(www\.|m\.)?chzzk\.naver\.com/.*".to_string()],
        routing: SiteRouting {
            default_engine: EngineKind::Streamlink,
            overrides: Vec::new(),
        },
        engine_options: EngineOptions {
            yt_dlp: YtDlpOptions::default(),
            gallery_dl: GalleryDlOptions::default(),
            custom_cli: CustomCliOptions::default(),
            streamlink: StreamlinkOptions::default(),
        },
        network: NetworkConfig::default(),
        output: OutputConfig::default(),
        post_process: PostProcessConfig::default(),
    };
    let mut profiles = default_sample_profiles();
    profiles.push(chzzk.clone());

    // 1. Streamlink default profile + auto engine + live_from_start -> auto-switch to yt-dlp
    let d1 = route_url_with_hints(
        "https://chzzk.naver.com/live/abcdef",
        &profiles,
        None,
        None,
        false,
        RouteHints {
            live_from_start: true,
            unsupported_site_mode: false,
        },
    );
    assert_eq!(d1.engine, EngineKind::YtDlp);
    assert_eq!(d1.routing_source, RoutingSource::AutoSwitchedLiveFromStart);
    assert_eq!(d1.auto_switched_from, Some(EngineKind::Streamlink));
    assert_eq!(
        d1.routing_badge.as_deref(),
        Some("yt-dlp (라이브 처음부터)")
    );
    assert_eq!(
        d1.routing_source.badge_label(),
        Some("yt-dlp (라이브 처음부터)")
    );

    // 2. Streamlink default profile + auto engine + unsupported_site_mode -> auto-switch to yt-dlp
    let d2 = route_url_with_hints(
        "https://chzzk.naver.com/live/abcdef",
        &profiles,
        None,
        None,
        false,
        RouteHints {
            live_from_start: false,
            unsupported_site_mode: true,
        },
    );
    assert_eq!(d2.engine, EngineKind::YtDlp);
    assert_eq!(
        d2.routing_source,
        RoutingSource::AutoSwitchedUnsupportedSite
    );
    assert_eq!(d2.auto_switched_from, Some(EngineKind::Streamlink));
    assert!(d2.force_generic);
    assert_eq!(d2.routing_badge.as_deref(), Some("yt-dlp (미지원 강제)"));

    // 3. gallery-dl default profile (X) + auto engine + unsupported_site_mode -> auto-switch to yt-dlp
    let d3 = route_url_with_hints(
        "https://x.com/user/status/123456",
        &profiles,
        None,
        None,
        false,
        RouteHints {
            live_from_start: false,
            unsupported_site_mode: true,
        },
    );
    assert_eq!(d3.engine, EngineKind::YtDlp);
    assert_eq!(
        d3.routing_source,
        RoutingSource::AutoSwitchedUnsupportedSite
    );
    assert_eq!(d3.auto_switched_from, Some(EngineKind::GalleryDl));

    // 4. Explicit manual `streamlink` override keeps streamlink and leaks zero yt-dlp flags
    let d4 = route_url_with_hints(
        "https://chzzk.naver.com/live/abcdef",
        &profiles,
        None,
        Some(EngineKind::Streamlink),
        false,
        RouteHints {
            live_from_start: true,
            unsupported_site_mode: true,
        },
    );
    assert_eq!(d4.engine, EngineKind::Streamlink);
    assert_eq!(d4.routing_source, RoutingSource::ManualOverride);
    assert!(d4.auto_switched_from.is_none());
    assert!(!d4.force_generic);

    let globals = GlobalDefaults::default();
    let eff_sl = merge_config(
        &globals,
        Some(&chzzk),
        &JobOverrides {
            engine_override: Some(EngineKind::Streamlink),
            live_from_start: true,
            unsupported_site_mode: true,
            custom_referer: Some("https://ref.example.com".to_string()),
            impersonate: Some("chrome".to_string()),
            embed_thumbnail: Some(true),
            embed_subs: Some(true),
            write_info_json: Some(true),
            ..JobOverrides::default()
        },
        d4.force_generic,
    );
    let sl_args = streamlink::build_streamlink_args(
        "https://chzzk.naver.com/live/abcdef",
        &eff_sl,
        Path::new("C:/dl/test.ts"),
        None,
    )
    .unwrap();
    for forbidden in [
        "--live-from-start",
        "--force-generic-extractor",
        "--impersonate",
        "--referer",
        "--embed-thumbnail",
        "--embed-subs",
        "--write-info-json",
        "--embed-metadata",
    ] {
        assert!(
            !sl_args.iter().any(|a| a == forbidden),
            "streamlink args leaked yt-dlp flag {forbidden}: {sl_args:?}"
        );
    }

    // 5. Explicit manual `gallery-dl` override keeps gallery-dl and does NOT prepend `generic:`
    let d5 = route_url_with_hints(
        "https://x.com/user/status/123456",
        &profiles,
        None,
        Some(EngineKind::GalleryDl),
        false,
        RouteHints {
            live_from_start: true,
            unsupported_site_mode: true,
        },
    );
    assert_eq!(d5.engine, EngineKind::GalleryDl);
    assert_eq!(d5.routing_source, RoutingSource::ManualOverride);
    assert!(!d5.force_generic);

    let x_prof = profiles.iter().find(|p| p.id == "x_twitter").unwrap();
    let eff_gdl = merge_config(
        &globals,
        Some(x_prof),
        &JobOverrides {
            engine_override: Some(EngineKind::GalleryDl),
            unsupported_site_mode: true,
            live_from_start: true,
            ..JobOverrides::default()
        },
        d5.force_generic,
    );
    assert!(!eff_gdl.gallery_dl_use_generic_prefix);
    let gdl_args = gallerydl::build_execute_args(
        Path::new("cfg.json"),
        &eff_gdl,
        d5.force_generic,
        "https://x.com/user/status/123456",
    );
    assert!(!gdl_args.iter().any(|a| a.starts_with("generic:")));
    assert!(!gdl_args.iter().any(|a| a == "--impersonate" || a == "--live-from-start"));
}

#[test]
fn test_ytdlp_update_channel_args_and_embed_thumbnail_webm_guard() {
    use media_crawler_core::protocol::YtDlpUpdateChannel;
    use media_crawler_core::updater;

    // 1. Update channel CLI args
    assert_eq!(
        updater::build_ytdlp_update_args(YtDlpUpdateChannel::Stable),
        vec!["--update-to", "stable"]
    );
    assert_eq!(
        updater::build_ytdlp_update_args(YtDlpUpdateChannel::Nightly),
        vec!["--update-to", "nightly"]
    );
    assert_eq!(
        updater::build_ytdlp_update_args(YtDlpUpdateChannel::Master),
        vec!["--update-to", "master"]
    );

    // 2. Infer channel from yt-dlp --version string
    assert_eq!(
        updater::infer_ytdlp_channel_from_version("2026.12.20.232801"),
        "nightly"
    );
    assert_eq!(
        updater::infer_ytdlp_channel_from_version("2026.12.01"),
        "stable"
    );
    assert_eq!(
        updater::infer_ytdlp_channel_from_version("2026.12.20.master"),
        "master"
    );

    // 3. Legacy GlobalDefaults JSON defaults to Nightly channel and embed_metadata=true
    let legacy: GlobalDefaults =
        serde_json::from_str(r#"{ "download_root": "./downloads" }"#).unwrap();
    assert_eq!(legacy.ytdlp_update_channel, YtDlpUpdateChannel::Nightly);
    assert!(legacy.default_embed_metadata);
    assert!(!legacy.default_embed_thumbnail);
    assert_eq!(legacy.default_sub_langs, "ko.*,ja.*,en.*");

    // 4. embed_thumbnail .webm safety guard
    let globals = GlobalDefaults::default();
    let eff_thumb = merge_config(
        &globals,
        None,
        &JobOverrides {
            embed_thumbnail: Some(true),
            ..JobOverrides::default()
        },
        false,
    );
    let args_thumb = ytdlp::build_download_args("https://youtube.com/watch?v=abc", &eff_thumb, None, None);
    assert!(args_thumb.contains(&"--embed-thumbnail".to_string()));
    assert!(args_thumb
        .windows(2)
        .any(|w| w == ["--convert-thumbnails", "jpg"]));
    assert!(args_thumb
        .windows(2)
        .any(|w| w == ["--merge-output-format", "mkv"]));

    // Explicit --merge-output-format mp4 in extra_args prevents overwriting with mkv
    let eff_thumb_mp4 = merge_config(
        &globals,
        None,
        &JobOverrides {
            embed_thumbnail: Some(true),
            extra_args: Some(vec!["--merge-output-format".to_string(), "mp4".to_string()]),
            ..JobOverrides::default()
        },
        false,
    );
    let args_thumb_mp4 =
        ytdlp::build_download_args("https://youtube.com/watch?v=abc", &eff_thumb_mp4, None, None);
    assert!(!args_thumb_mp4
        .windows(2)
        .any(|w| w == ["--merge-output-format", "mkv"]));

    // AudioOnly or Mp4Faststart does NOT inject `--merge-output-format mkv`
    let eff_audio = merge_config(
        &globals,
        None,
        &JobOverrides {
            embed_thumbnail: Some(true),
            quality_preset: Some(QualityPreset::AudioOnly),
            ..JobOverrides::default()
        },
        false,
    );
    let args_audio =
        ytdlp::build_download_args("https://youtube.com/watch?v=abc", &eff_audio, None, None);
    assert!(!args_audio
        .windows(2)
        .any(|w| w == ["--merge-output-format", "mkv"]));

    let eff_fast = merge_config(
        &globals,
        None,
        &JobOverrides {
            embed_thumbnail: Some(true),
            ffmpeg_preset: Some(FfmpegPreset::Mp4Faststart),
            ..JobOverrides::default()
        },
        false,
    );
    let args_fast =
        ytdlp::build_download_args("https://youtube.com/watch?v=abc", &eff_fast, None, None);
    assert!(!args_fast
        .windows(2)
        .any(|w| w == ["--merge-output-format", "mkv"]));

    // 5. Outdated binary hint suggests Nightly update
    let hint = ytdlp::detect_outdated_flag_hint(
        "Usage: yt-dlp [OPTIONS]\n\nyt-dlp: error: no such option: --impersonate",
        &["--impersonate".to_string(), "chrome".to_string()],
    );
    assert!(hint.unwrap().contains("Nightly"));
}

#[tokio::test]
async fn test_rpc_cors_preflight_and_sync_browser_cookies() {
    use media_crawler_core::rpc_boundary::{
        load_or_create_persistent_rpc_token, HttpLocalRpcServer,
    };

    let tmp = TempDir::new().unwrap();
    let app_data = tmp.path().join("app_data");
    let token = load_or_create_persistent_rpc_token(&app_data).unwrap();
    assert!(token.len() >= 64);
    assert_eq!(load_or_create_persistent_rpc_token(&app_data).unwrap(), token);

    let svc = Arc::new(CoreService::open(&app_data).unwrap());
    let disp = Arc::new(CoreRpcDispatcher::new(svc.clone()));
    let handle = HttpLocalRpcServer::new(&app_data)
        .with_port(0)
        .with_token(&token)
        .start_bound(disp)
        .await
        .unwrap();

    let url = handle.url();
    let client = reqwest::Client::new();

    // 1. CORS OPTIONS preflight from chrome-extension:// succeeds without Authorization header
    let preflight = client
        .request(reqwest::Method::OPTIONS, &url)
        .header("Origin", "chrome-extension://abcdefghijklmnop")
        .header("Access-Control-Request-Method", "POST")
        .header("Access-Control-Request-Headers", "Authorization, Content-Type")
        .send()
        .await
        .unwrap();
    assert_eq!(preflight.status().as_u16(), 204);
    assert_eq!(
        preflight
            .headers()
            .get("access-control-allow-origin")
            .and_then(|v| v.to_str().ok()),
        Some("chrome-extension://abcdefghijklmnop")
    );

    // 1b. CORS OPTIONS preflight from moz-extension:// (Firefox) also succeeds
    let ff_preflight = client
        .request(reqwest::Method::OPTIONS, &url)
        .header("Origin", "moz-extension://12345678-1234-1234-1234-123456789abc")
        .header("Access-Control-Request-Method", "POST")
        .header("Access-Control-Request-Headers", "Authorization, Content-Type")
        .send()
        .await
        .unwrap();
    assert_eq!(ff_preflight.status().as_u16(), 204);
    assert_eq!(
        ff_preflight
            .headers()
            .get("access-control-allow-origin")
            .and_then(|v| v.to_str().ok()),
        Some("moz-extension://12345678-1234-1234-1234-123456789abc")
    );

    // 2. Non-extension origin is rejected on OPTIONS preflight
    let evil = client
        .request(reqwest::Method::OPTIONS, &url)
        .header("Origin", "https://evil.example")
        .send()
        .await
        .unwrap();
    assert_eq!(evil.status().as_u16(), 403);
    assert!(evil.headers().get("access-control-allow-origin").is_none());

    let secret_val = "SECRET_BROWSER_EXT_TOKEN_VALUE_XYZ123";
    let future = (Utc::now() + Duration::days(30)).timestamp();
    let netscape = format!(
        "# Netscape HTTP Cookie File\n\
         #HttpOnly_.x.com\tTRUE\t/\tTRUE\t{future}\tauth_token\t{secret_val}\n"
    );
    let rpc_body = serde_json::json!({
        "v": 1,
        "id": "ext-sync-1",
        "method": "sync_browser_cookies",
        "params": {
            "domain": "x.com",
            "netscape_content": netscape,
            "one_time": false
        }
    });

    // 3. Missing Bearer token MUST return 401
    let unauth = client
        .post(&url)
        .header("Origin", "chrome-extension://abcdefghijklmnop")
        .json(&rpc_body)
        .send()
        .await
        .unwrap();
    assert_eq!(unauth.status().as_u16(), 401);

    // 4. Valid Bearer token persists cookie file, returns safe metadata + CORS header, never echoes secret
    let ok_resp = client
        .post(&url)
        .bearer_auth(&token)
        .header("Origin", "chrome-extension://abcdefghijklmnop")
        .json(&rpc_body)
        .send()
        .await
        .unwrap();
    assert_eq!(ok_resp.status().as_u16(), 200);
    assert_eq!(
        ok_resp
            .headers()
            .get("access-control-allow-origin")
            .and_then(|v| v.to_str().ok()),
        Some("chrome-extension://abcdefghijklmnop")
    );
    let resp_text = ok_resp.text().await.unwrap();
    assert!(!resp_text.contains(secret_val));
    assert!(!resp_text.contains("auth_token"));

    let parsed: serde_json::Value = serde_json::from_str(&resp_text).unwrap();
    assert_eq!(parsed["result"]["cookie_profile_id"], "browser_x_com");
    assert_eq!(parsed["result"]["cookie_summary"]["cookie_count"], 1);
    assert!(app_data.join("cookies").join("browser_x_com.txt").is_file());

    // 5. Account range limit emits --playlist-end + --max-downloads and 1-time user_agent overrides
    let globals = GlobalDefaults::default();
    let eff = merge_config(
        &globals,
        None,
        &JobOverrides {
            max_items: Some(30),
            user_agent: Some("CustomExtUA/1.0".to_string()),
            ..JobOverrides::default()
        },
        false,
    );
    let args = ytdlp::build_download_args("https://www.youtube.com/@handle", &eff, None, None);
    assert!(args.windows(2).any(|w| w == ["--playlist-end", "30"]));
    assert!(args.windows(2).any(|w| w == ["--max-downloads", "30"]));
    assert!(args
        .windows(2)
        .any(|w| w == ["--user-agent", "CustomExtUA/1.0"]));

    handle.shutdown();
}

fn encode_ig_shortcode(mut num: u128) -> String {
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut chars = Vec::new();
    while num > 0 {
        chars.push(alphabet[(num % 64) as usize] as char);
        num /= 64;
    }
    chars.into_iter().rev().collect()
}

fn insert_test_job(
    app_data: &std::path::Path,
    job_id: &str,
    url: &str,
    site_profile_id: Option<&str>,
    status: &str,
    output_dir: &str,
    saved_files: &[String],
) {
    let conn = rusqlite::Connection::open(app_data.join("history.db")).unwrap();
    let now = chrono::Utc::now().to_rfc3339();
    let saved_json = serde_json::to_string(saved_files).unwrap();
    conn.execute(
        "INSERT INTO jobs (
            job_id, url, site_profile_id, engine, routing_source, force_generic,
            status, title, thumbnail_url, quality_label, progress_json, current_stage,
            output_dir, saved_files_json, skipped_count, command_line, error_message,
            request_json, list_hidden, created_at, updated_at, completed_at
        ) VALUES (?1, ?2, ?3, 'yt-dlp', 'profile_match', 0, ?4, ?5, NULL, '1080p', NULL, ?4, ?6, ?7, 0, NULL, NULL, NULL, 0, ?8, ?8, ?9)",
        rusqlite::params![
            job_id,
            url,
            site_profile_id,
            status,
            format!("Title {job_id}"),
            output_dir,
            saved_json,
            now,
            if matches!(status, "completed" | "failed" | "cancelled") {
                Some(now.clone())
            } else {
                None
            },
        ],
    )
    .unwrap();
}

#[tokio::test]
async fn test_archive_text_query_url_match_and_atomic_delete() {
    use media_crawler_core::protocol::{
        ArchiveFormat, DeleteArchiveEntriesRequest, DeleteArchiveMode, QueryArchiveEntriesRequest,
    };

    let tmp = TempDir::new().unwrap();
    let svc = CoreService::open(tmp.path()).unwrap();
    let arch_dir = tmp.path().join("archives");
    fs::create_dir_all(&arch_dir).unwrap();
    let arch_path = arch_dir.join("youtube.txt");
    fs::write(
        &arch_path,
        "youtube nd3hpJ4oMpU\nyoutube KZwBjyQOuGQ\nyoutube 1Kkn36RZlCE\n",
    )
    .unwrap();

    let all = svc
        .query_archive_entries(QueryArchiveEntriesRequest {
            v: 1,
            site_id: "youtube".to_string(),
            query: None,
            limit: Some(100),
            offset: Some(0),
        })
        .await
        .unwrap();
    assert_eq!(all.format, ArchiveFormat::Text);
    assert_eq!(all.total_count, 3);
    assert_eq!(all.entries[0].entry_id, "1Kkn36RZlCE");

    let by_url = svc
        .query_archive_entries(QueryArchiveEntriesRequest {
            v: 1,
            site_id: "youtube".to_string(),
            query: Some("https://www.youtube.com/watch?v=KZwBjyQOuGQ&t=12s".to_string()),
            limit: Some(100),
            offset: Some(0),
        })
        .await
        .unwrap();
    assert_eq!(by_url.total_count, 1);
    assert_eq!(by_url.entries[0].entry_id, "KZwBjyQOuGQ");
    assert!(by_url.matched_tokens.iter().any(|t| t == "kzwbjyqougq"));

    let del_one = svc
        .delete_archive_entries(DeleteArchiveEntriesRequest {
            v: 1,
            site_id: "youtube".to_string(),
            target: DeleteArchiveMode::SelectedKeys {
                keys: vec!["youtube nd3hpJ4oMpU".to_string()],
            },
        })
        .await
        .unwrap();
    assert_eq!(del_one.deleted_count, 1);
    assert_eq!(del_one.remaining_count, 2);

    // Ensure atomic rename left no `.tmp.` sidecar files.
    let leftover_tmp = fs::read_dir(&arch_dir)
        .unwrap()
        .flatten()
        .any(|e| e.file_name().to_string_lossy().contains(".tmp."));
    assert!(!leftover_tmp);

    let del_query = svc
        .delete_archive_entries(DeleteArchiveEntriesRequest {
            v: 1,
            site_id: "youtube".to_string(),
            target: DeleteArchiveMode::MatchingQuery {
                query: "https://youtu.be/1Kkn36RZlCE".to_string(),
            },
        })
        .await
        .unwrap();
    assert_eq!(del_query.deleted_count, 1);
    assert_eq!(del_query.remaining_count, 1);

    let del_all = svc
        .delete_archive_entries(DeleteArchiveEntriesRequest {
            v: 1,
            site_id: "youtube".to_string(),
            target: DeleteArchiveMode::ClearAll,
        })
        .await
        .unwrap();
    assert_eq!(del_all.deleted_count, 1);
    assert_eq!(del_all.remaining_count, 0);
    assert!(!arch_path.exists());
}

#[tokio::test]
async fn test_archive_sqlite_without_rowid_autodetect_and_delete() {
    use media_crawler_core::protocol::{
        ArchiveFormat, DeleteArchiveEntriesRequest, DeleteArchiveMode, QueryArchiveEntriesRequest,
    };

    let tmp = TempDir::new().unwrap();
    let svc = CoreService::open(tmp.path()).unwrap();
    let arch_dir = tmp.path().join("archives");
    fs::create_dir_all(&arch_dir).unwrap();
    let db_path = arch_dir.join("instagram.txt");

    let target_media_id: u128 = 3552467175699470069;
    let shortcode = encode_ig_shortcode(target_media_id);

    {
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        conn.execute(
            "CREATE TABLE archive (entry TEXT PRIMARY KEY) WITHOUT ROWID",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO archive (entry) VALUES (?1), (?2), (?3)",
            [
                format!("instagram{target_media_id}"),
                "instagram3554004641485014538".to_string(),
                "instagram3554004641568792992".to_string(),
            ],
        )
        .unwrap();
    }

    let summary = svc.list_site_storage_summary().await.unwrap();
    let ig = summary.sites.iter().find(|s| s.site_id == "instagram").unwrap();
    assert_eq!(ig.archive_format, ArchiveFormat::Sqlite);
    assert_eq!(ig.archive_entry_count, 3);

    let by_url = svc
        .query_archive_entries(QueryArchiveEntriesRequest {
            v: 1,
            site_id: "instagram".to_string(),
            query: Some(format!("https://www.instagram.com/p/{shortcode}/")),
            limit: Some(50),
            offset: Some(0),
        })
        .await
        .unwrap();
    assert_eq!(by_url.format, ArchiveFormat::Sqlite);
    assert_eq!(by_url.total_count, 1);
    assert_eq!(by_url.entries[0].entry_id, target_media_id.to_string());

    let del_one = svc
        .delete_archive_entries(DeleteArchiveEntriesRequest {
            v: 1,
            site_id: "instagram".to_string(),
            target: DeleteArchiveMode::SelectedKeys {
                keys: vec![format!("instagram{target_media_id}")],
            },
        })
        .await
        .unwrap();
    assert_eq!(del_one.deleted_count, 1);
    assert_eq!(del_one.remaining_count, 2);

    let del_q = svc
        .delete_archive_entries(DeleteArchiveEntriesRequest {
            v: 1,
            site_id: "instagram".to_string(),
            target: DeleteArchiveMode::MatchingQuery {
                query: "3554004641485014538".to_string(),
            },
        })
        .await
        .unwrap();
    assert_eq!(del_q.deleted_count, 1);
    assert_eq!(del_q.remaining_count, 1);

    let del_all = svc
        .delete_archive_entries(DeleteArchiveEntriesRequest {
            v: 1,
            site_id: "instagram".to_string(),
            target: DeleteArchiveMode::ClearAll,
        })
        .await
        .unwrap();
    assert_eq!(del_all.deleted_count, 1);
    assert_eq!(del_all.remaining_count, 0);
    assert!(!db_path.exists());
}

#[tokio::test]
async fn test_history_archive_active_site_guard() {
    use media_crawler_core::protocol::{
        DeleteArchiveEntriesRequest, DeleteArchiveMode, DeleteDownloadHistoryRequest,
        DeleteHistoryMode,
    };

    let tmp = TempDir::new().unwrap();
    let svc = CoreService::open(tmp.path()).unwrap();
    fs::create_dir_all(tmp.path().join("archives")).unwrap();
    fs::write(
        tmp.path().join("archives").join("youtube.txt"),
        "youtube active123\n",
    )
    .unwrap();
    insert_test_job(
        tmp.path(),
        "job-running-yt",
        "https://www.youtube.com/watch?v=active123",
        Some("youtube"),
        "running",
        tmp.path().to_str().unwrap(),
        &[],
    );

    let summary = svc.list_site_storage_summary().await.unwrap();
    let yt = summary.sites.iter().find(|s| s.site_id == "youtube").unwrap();
    assert!(yt.has_active_jobs);

    assert!(svc
        .delete_archive_entries(DeleteArchiveEntriesRequest {
            v: 1,
            site_id: "youtube".to_string(),
            target: DeleteArchiveMode::SelectedKeys {
                keys: vec!["youtube active123".to_string()],
            },
        })
        .await
        .is_err());
    assert!(svc
        .delete_archive_entries(DeleteArchiveEntriesRequest {
            v: 1,
            site_id: "youtube".to_string(),
            target: DeleteArchiveMode::ClearAll,
        })
        .await
        .is_err());
    assert!(svc
        .delete_download_history(DeleteDownloadHistoryRequest {
            v: 1,
            target: DeleteHistoryMode::SelectedIds {
                job_ids: vec!["job-running-yt".to_string()],
            },
            delete_files: false,
        })
        .await
        .is_err());
    assert!(svc
        .delete_download_history(DeleteDownloadHistoryRequest {
            v: 1,
            target: DeleteHistoryMode::ClearSite {
                site_id: "youtube".to_string(),
                exclude_scheduled: true,
            },
            delete_files: false,
        })
        .await
        .is_err());
}

#[tokio::test]
async fn test_list_hidden_soft_hide_history_and_rerun_restore() {
    use media_crawler_core::protocol::QueryDownloadHistoryRequest;

    let tmp = TempDir::new().unwrap();
    let svc = CoreService::open(tmp.path()).unwrap();
    let mut globals = svc.get_global_defaults();
    globals.binaries.yt_dlp = tmp.path().join("missing-yt-dlp.exe").to_string_lossy().to_string();
    svc.update_global_defaults(globals).unwrap();

    let url = "https://www.youtube.com/watch?v=hidden_restore_1";
    insert_test_job(
        tmp.path(),
        "job-hide-1",
        url,
        Some("youtube"),
        "completed",
        tmp.path().to_str().unwrap(),
        &[],
    );

    // Soft-hide from main list.
    svc.delete_job("job-hide-1", false).await.unwrap();
    assert_eq!(svc.list_jobs(ListJobsFilter::default()).unwrap().jobs.len(), 0);

    // Included in history query by default (`include_hidden = true`).
    let hist_all = svc
        .query_download_history(QueryDownloadHistoryRequest {
            v: 1,
            site_id: Some("youtube".to_string()),
            include_hidden: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(hist_all.total_count, 1);
    assert!(hist_all.items[0].list_hidden);

    // Excluded when `include_hidden = false`.
    let hist_visible = svc
        .query_download_history(QueryDownloadHistoryRequest {
            v: 1,
            site_id: Some("youtube".to_string()),
            include_hidden: false,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(hist_visible.total_count, 0);

    // Re-enqueuing the same URL reuses `job-hide-1` and clears `list_hidden = 0`.
    let enq = svc
        .enqueue_download(EnqueueDownloadRequest {
            v: 1,
            url: Some(url.to_string()),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(enq.job_id, "job-hide-1");
    let listed = svc.list_jobs(ListJobsFilter::default()).unwrap();
    assert_eq!(listed.jobs.len(), 1);
    assert_eq!(listed.jobs[0].job_id, "job-hide-1");

    // Wait briefly so worker terminates before temp dir cleanup.
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    svc.shutdown().await;
}

#[tokio::test]
async fn test_history_delete_files_guard_schedule_protection_and_vacuum() {
    use media_crawler_core::protocol::{
        DeleteDownloadHistoryRequest, DeleteHistoryMode, ScheduleIntervalKind, ScheduleKind,
        UpsertScheduleRequest,
    };

    let tmp = TempDir::new().unwrap();
    let dl_root = tmp.path().join("downloads");
    let keep_dir = dl_root.join("YouTube").join("chan");
    let empty_dir = dl_root.join("YouTube").join("solo");
    fs::create_dir_all(&keep_dir).unwrap();
    fs::create_dir_all(&empty_dir).unwrap();
    let file_a = keep_dir.join("a.mp4");
    let file_keep = keep_dir.join("keep.mp4");
    let file_solo = empty_dir.join("b.mp4");
    fs::write(&file_a, b"aaaa").unwrap();
    fs::write(&file_keep, b"kkkk").unwrap();
    fs::write(&file_solo, b"bbbb").unwrap();

    fs::create_dir_all(tmp.path().join("archives")).unwrap();
    let arch_path = tmp.path().join("archives").join("youtube.txt");
    fs::write(&arch_path, "youtube keep_arch\n").unwrap();

    let svc = CoreService::open(tmp.path()).unwrap();
    let mut globals = svc.get_global_defaults();
    globals.download_root = dl_root.to_string_lossy().to_string();
    svc.update_global_defaults(globals).unwrap();

    let sched_url = "https://www.youtube.com/watch?v=sched_keep";
    svc.upsert_schedule(UpsertScheduleRequest {
        v: 1,
        name: "Protected Watch".to_string(),
        url: sched_url.to_string(),
        kind: ScheduleKind::PeriodicSync,
        interval_kind: ScheduleIntervalKind::Daily,
        time_of_day: Some("04:00".to_string()),
        ..Default::default()
    })
    .unwrap();

    insert_test_job(
        tmp.path(),
        "job-sel",
        "https://www.youtube.com/watch?v=sel1",
        Some("youtube"),
        "completed",
        dl_root.to_str().unwrap(),
        &[
            file_a.to_string_lossy().to_string(),
            file_solo.to_string_lossy().to_string(),
        ],
    );
    insert_test_job(
        tmp.path(),
        "job-sched",
        sched_url,
        Some("youtube"),
        "completed",
        dl_root.to_str().unwrap(),
        &[],
    );
    insert_test_job(
        tmp.path(),
        "job-other",
        "https://www.youtube.com/watch?v=other1",
        Some("youtube"),
        "failed",
        dl_root.to_str().unwrap(),
        &[],
    );

    // Core must reject `delete_files = true` on bulk modes.
    assert!(svc
        .delete_download_history(DeleteDownloadHistoryRequest {
            v: 1,
            target: DeleteHistoryMode::ByFilter {
                site_id: Some("youtube".to_string()),
                statuses: vec![],
                exclude_scheduled: true,
            },
            delete_files: true,
        })
        .await
        .is_err());
    assert!(svc
        .delete_download_history(DeleteDownloadHistoryRequest {
            v: 1,
            target: DeleteHistoryMode::ClearSite {
                site_id: "youtube".to_string(),
                exclude_scheduled: true,
            },
            delete_files: true,
        })
        .await
        .is_err());

    // Selected delete with `delete_files = true` removes only saved_files + empty subdir, never archives.
    let sel_res = svc
        .delete_download_history(DeleteDownloadHistoryRequest {
            v: 1,
            target: DeleteHistoryMode::SelectedIds {
                job_ids: vec!["job-sel".to_string()],
            },
            delete_files: true,
        })
        .await
        .unwrap();
    assert_eq!(sel_res.deleted_records, 1);
    assert_eq!(sel_res.deleted_files, 2);
    assert!(!file_a.exists());
    assert!(!file_solo.exists());
    assert!(file_keep.exists());
    assert!(!empty_dir.exists());
    assert!(keep_dir.exists());
    assert!(arch_path.exists());

    // Bulk cleanup skips scheduled record when `exclude_scheduled = true`.
    let bulk_res = svc
        .delete_download_history(DeleteDownloadHistoryRequest {
            v: 1,
            target: DeleteHistoryMode::ByFilter {
                site_id: Some("youtube".to_string()),
                statuses: vec![],
                exclude_scheduled: true,
            },
            delete_files: false,
        })
        .await
        .unwrap();
    assert_eq!(bulk_res.deleted_records, 1);
    assert_eq!(bulk_res.skipped_scheduled, 1);
    assert_eq!(bulk_res.deleted_files, 0);

    let vac = svc.vacuum_history_db().unwrap();
    assert!(vac.after_bytes > 0);
}
