use regex::Regex;
use url::Url;

use crate::profile::SiteProfile;
use crate::protocol::{EngineKind, RoutingSource};

#[derive(Debug, Clone, Copy, Default)]
pub struct RouteHints {
    pub live_from_start: bool,
    pub unsupported_site_mode: bool,
}

#[derive(Debug, Clone)]
pub struct RouteDecision {
    pub site_profile: Option<SiteProfile>,
    pub engine: EngineKind,
    pub routing_source: RoutingSource,
    pub routing_badge: Option<String>,
    pub auto_switched_from: Option<EngineKind>,
    pub force_generic: bool,
}

const YTDLP_DOMAINS: &[&str] = &[
    "youtube.com",
    "youtu.be",
    "vimeo.com",
    "twitch.tv",
    "bilibili.com",
    "b23.tv",
    "tiktok.com",
    "nicovideo.jp",
    "dailymotion.com",
    "soundcloud.com",
    "streamable.com",
];

const GALLERYDL_DOMAINS: &[&str] = &[
    "pixiv.net",
    "hitomi.la",
    "e-hentai.org",
    "exhentai.org",
    "nhentai.net",
    "danbooru.donmai.us",
    "gelbooru.com",
    "safebooru.org",
    "deviantart.com",
    "artstation.com",
    "imgur.com",
    "flickr.com",
    "instagram.com",
    "tumblr.com",
    "pinterest.com",
    "kemono.su",
    "kemono.party",
    "coomer.su",
    "twitter.com",
    "x.com",
    "bluesky.app",
    "bsky.app",
];

const IMAGE_EXTENSIONS: &[&str] = &[
    ".jpg", ".jpeg", ".png", ".gif", ".webp", ".avif", ".bmp", ".tiff",
];

pub fn route_url(
    url_str: &str,
    profiles: &[SiteProfile],
    explicit_profile_id: Option<&str>,
    engine_override: Option<EngineKind>,
    force_generic: bool,
) -> RouteDecision {
    route_url_with_hints(
        url_str,
        profiles,
        explicit_profile_id,
        engine_override,
        force_generic,
        RouteHints::default(),
    )
}

pub fn route_url_with_hints(
    url_str: &str,
    profiles: &[SiteProfile],
    explicit_profile_id: Option<&str>,
    engine_override: Option<EngineKind>,
    force_generic: bool,
    hints: RouteHints,
) -> RouteDecision {
    // Match site profile (explicit ID first, then regex across enabled profiles in sorted order)
    let matched_profile = if let Some(pid) = explicit_profile_id.filter(|s| !s.trim().is_empty()) {
        profiles.iter().find(|p| p.id == pid.trim()).cloned()
    } else {
        let mut sorted: Vec<&SiteProfile> = profiles.iter().filter(|p| p.enabled).collect();
        sorted.sort_by(|a, b| a.id.cmp(&b.id));
        sorted
            .into_iter()
            .find(|p| matches_any_pattern(url_str, &p.match_patterns))
            .cloned()
    };

    // Manual engine override takes precedence for engine selection while preserving profile context.
    // When streamlink or gallery-dl is explicitly forced, yt-dlp-only hints are ignored safely.
    if let Some(engine) = engine_override {
        let eff_force_generic = if engine == EngineKind::YtDlp {
            force_generic || hints.unsupported_site_mode
        } else {
            force_generic
        };
        return RouteDecision {
            site_profile: matched_profile,
            engine,
            routing_source: RoutingSource::ManualOverride,
            routing_badge: None,
            auto_switched_from: None,
            force_generic: eff_force_generic,
        };
    }

    let mut base = compute_auto_route(url_str, matched_profile, force_generic);

    // Auto-switch guard: when engine is Auto (None) and a yt-dlp-only one-time option
    // (`live_from_start` or `unsupported_site_mode`) is explicitly enabled, switch this
    // single job to `yt-dlp` even if the matched profile defaults to streamlink/gallery-dl.
    if hints.unsupported_site_mode || hints.live_from_start {
        let switched_from = if base.engine != EngineKind::YtDlp {
            Some(base.engine)
        } else {
            None
        };
        base.engine = EngineKind::YtDlp;
        if hints.unsupported_site_mode {
            base.force_generic = true;
        }
        base.auto_switched_from = switched_from;
        base.routing_badge = Some(
            match (hints.unsupported_site_mode, hints.live_from_start) {
                (true, true) => "yt-dlp (미지원 강제 · 라이브 처음부터)",
                (true, false) => "yt-dlp (미지원 강제)",
                (false, true) => "yt-dlp (라이브 처음부터)",
                (false, false) => unreachable!(),
            }
            .to_string(),
        );
        if switched_from.is_some() {
            base.routing_source = if hints.unsupported_site_mode {
                RoutingSource::AutoSwitchedUnsupportedSite
            } else {
                RoutingSource::AutoSwitchedLiveFromStart
            };
        }
    }

    base
}

fn compute_auto_route(
    url_str: &str,
    matched_profile: Option<SiteProfile>,
    force_generic: bool,
) -> RouteDecision {
    // Explicit generic fallback without manual engine override
    if force_generic {
        let engine = if is_direct_image_url(url_str) {
            EngineKind::GalleryDl
        } else {
            EngineKind::YtDlp
        };
        return RouteDecision {
            site_profile: matched_profile,
            engine,
            routing_source: RoutingSource::GenericFallback,
            routing_badge: None,
            auto_switched_from: None,
            force_generic: true,
        };
    }

    // Tier 1: Site profile match + routing overrides
    if let Some(profile) = matched_profile {
        for ov in &profile.routing.overrides {
            if let Ok(re) = Regex::new(&ov.pattern) {
                if re.is_match(url_str) {
                    let engine = ov.engine;
                    let fg = matches_profile_generic(engine, &profile);
                    return RouteDecision {
                        site_profile: Some(profile),
                        engine,
                        routing_source: RoutingSource::SiteProfileOverride,
                        routing_badge: None,
                        auto_switched_from: None,
                        force_generic: fg,
                    };
                }
            }
        }
        let engine = profile.routing.default_engine;
        let fg = matches_profile_generic(engine, &profile);
        return RouteDecision {
            site_profile: Some(profile),
            engine,
            routing_source: RoutingSource::SiteProfileDefault,
            routing_badge: None,
            auto_switched_from: None,
            force_generic: fg,
        };
    }

    // Tier 2: Standard domain heuristic
    if let Ok(parsed) = Url::parse(url_str) {
        if let Some(host) = parsed.host_str() {
            let lower = host.to_ascii_lowercase();
            if domain_matches_any(&lower, YTDLP_DOMAINS) {
                return RouteDecision {
                    site_profile: None,
                    engine: EngineKind::YtDlp,
                    routing_source: RoutingSource::Heuristic,
                    routing_badge: None,
                    auto_switched_from: None,
                    force_generic: false,
                };
            }
            if domain_matches_any(&lower, GALLERYDL_DOMAINS) {
                return RouteDecision {
                    site_profile: None,
                    engine: EngineKind::GalleryDl,
                    routing_source: RoutingSource::Heuristic,
                    routing_badge: None,
                    auto_switched_from: None,
                    force_generic: false,
                };
            }
        }
    }

    // Tier 3: Generic fallback
    let engine = if is_direct_image_url(url_str) {
        EngineKind::GalleryDl
    } else {
        EngineKind::YtDlp
    };
    RouteDecision {
        site_profile: None,
        engine,
        routing_source: RoutingSource::GenericFallback,
        routing_badge: None,
        auto_switched_from: None,
        force_generic: true,
    }
}

fn matches_any_pattern(url: &str, patterns: &[String]) -> bool {
    patterns.iter().any(|p| {
        Regex::new(p)
            .map(|re| re.is_match(url))
            .unwrap_or(false)
    })
}

fn matches_profile_generic(engine: EngineKind, profile: &SiteProfile) -> bool {
    match engine {
        EngineKind::YtDlp => {
            profile.engine_options.yt_dlp.force_generic
                || profile.engine_options.yt_dlp.unsupported_site_mode
        }
        EngineKind::GalleryDl => profile.engine_options.gallery_dl.use_generic_prefix,
        _ => false,
    }
}

fn domain_matches_any(host: &str, list: &[&str]) -> bool {
    list.iter()
        .any(|d| host == *d || host.ends_with(&format!(".{d}")))
}

fn is_direct_image_url(url_str: &str) -> bool {
    let path_lower = Url::parse(url_str)
        .map(|u| u.path().to_ascii_lowercase())
        .unwrap_or_else(|_| url_str.to_ascii_lowercase());
    IMAGE_EXTENSIONS.iter().any(|ext| path_lower.ends_with(ext))
}
