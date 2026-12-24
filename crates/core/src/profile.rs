use regex::Regex;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use crate::error::{CoreError, CoreResult};
use crate::filename::static_folder_prefix;
use crate::protocol::{
    default_protocol_version, AudioFormat, AudioQuality, CloseBehavior, ConflictPolicy,
    CookieSource, EnqueueDownloadRequest, EngineKind, FfmpegPreset, FilenamePolicy,
    GalleryDlUpdateChannel, LanguagePackInfo, PreferredCodec, QualityPreset, YtDlpUpdateChannel,
};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct BinaryPaths {
    pub yt_dlp: String,
    pub gallery_dl: String,
    pub ffmpeg: String,
    pub ffprobe: String,
    #[serde(default)]
    pub streamlink: String,
}

impl Default for BinaryPaths {
    fn default() -> Self {
        Self {
            yt_dlp: "yt-dlp.exe".to_string(),
            gallery_dl: "gallery-dl_windows.exe".to_string(),
            ffmpeg: "ffmpeg.exe".to_string(),
            ffprobe: "ffprobe.exe".to_string(),
            streamlink: String::new(),
        }
    }
}

pub const DEFAULT_LOCAL_RPC_PORT: u16 = 18765;

fn default_language() -> String {
    "ko".to_string()
}

fn default_local_rpc_port() -> u16 {
    DEFAULT_LOCAL_RPC_PORT
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct GlobalDefaults {
    #[serde(default = "default_protocol_version")]
    pub schema_version: u32,
    pub download_root: String,
    #[serde(default = "default_global_concurrency")]
    pub global_max_concurrency: usize,
    #[serde(default = "default_site_concurrency")]
    pub default_site_concurrency: usize,
    #[serde(default = "default_sleep_interval")]
    pub default_sleep_interval_sec: [u64; 2],
    #[serde(default)]
    pub default_proxy: Option<String>,
    #[serde(default)]
    pub default_filename_suffix: String,
    #[serde(default = "default_ffmpeg_preset")]
    pub default_ffmpeg_preset: FfmpegPreset,
    #[serde(default)]
    pub default_custom_ffmpeg_args: Vec<String>,
    #[serde(default = "default_quality_preset")]
    pub default_quality_preset: QualityPreset,
    #[serde(default)]
    pub default_preferred_codec: PreferredCodec,
    #[serde(default)]
    pub default_audio_quality: AudioQuality,
    #[serde(default = "default_audio_format")]
    pub default_audio_format: AudioFormat,
    #[serde(default)]
    pub default_custom_format_expr: Option<String>,
    #[serde(default)]
    pub filename_policy: FilenamePolicy,
    #[serde(default)]
    pub default_cookie_profile_id: Option<String>,
    #[serde(default)]
    pub firefox_cookie_fallback: bool,
    #[serde(default)]
    pub ytdlp_update_channel: YtDlpUpdateChannel,
    #[serde(default)]
    pub gallery_dl_update_channel: GalleryDlUpdateChannel,
    #[serde(default)]
    pub close_behavior: CloseBehavior,
    #[serde(default = "default_language")]
    pub language: String,
    #[serde(default = "default_true_flag")]
    pub default_embed_metadata: bool,
    #[serde(default)]
    pub default_embed_thumbnail: bool,
    #[serde(default)]
    pub default_embed_chapters: bool,
    #[serde(default)]
    pub default_embed_subs: bool,
    #[serde(default = "default_sub_langs")]
    pub default_sub_langs: String,
    #[serde(default)]
    pub default_write_info_json: bool,
    #[serde(default)]
    pub default_impersonate: Option<String>,
    #[serde(default)]
    pub default_pot_provider_args: Option<String>,
    #[serde(default = "default_local_rpc_port")]
    pub local_rpc_port: u16,
    #[serde(default)]
    pub binaries: BinaryPaths,
}

fn default_true_flag() -> bool {
    true
}

fn default_sub_langs() -> String {
    "ko.*,ja.*,en.*".to_string()
}

fn normalize_impersonate_opt(raw: Option<&str>) -> Option<String> {
    let trimmed = raw.map(str::trim).unwrap_or("");
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("none")
        || trimmed.eq_ignore_ascii_case("off")
    {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn is_impersonate_explicit_none(raw: &str) -> bool {
    let t = raw.trim();
    t.eq_ignore_ascii_case("none") || t.eq_ignore_ascii_case("off")
}

fn default_quality_preset() -> QualityPreset {
    QualityPreset::Best
}

fn default_audio_format() -> AudioFormat {
    AudioFormat::Best
}

fn default_global_concurrency() -> usize {
    3
}

fn default_site_concurrency() -> usize {
    1
}

fn default_sleep_interval() -> [u64; 2] {
    [1, 3]
}

fn default_ffmpeg_preset() -> FfmpegPreset {
    FfmpegPreset::None
}

impl Default for GlobalDefaults {
    fn default() -> Self {
        Self {
            schema_version: 1,
            download_root: "./downloads".to_string(),
            global_max_concurrency: 3,
            default_site_concurrency: 1,
            default_sleep_interval_sec: [1, 3],
            default_proxy: None,
            default_filename_suffix: String::new(),
            default_ffmpeg_preset: FfmpegPreset::None,
            default_custom_ffmpeg_args: Vec::new(),
            default_quality_preset: QualityPreset::Best,
            default_preferred_codec: PreferredCodec::Auto,
            default_audio_quality: AudioQuality::Best,
            default_audio_format: AudioFormat::Best,
            default_custom_format_expr: None,
            filename_policy: FilenamePolicy::default(),
            default_cookie_profile_id: None,
            firefox_cookie_fallback: false,
            ytdlp_update_channel: YtDlpUpdateChannel::Nightly,
            gallery_dl_update_channel: GalleryDlUpdateChannel::Stable,
            close_behavior: CloseBehavior::Ask,
            language: default_language(),
            default_embed_metadata: true,
            default_embed_thumbnail: false,
            default_embed_chapters: false,
            default_embed_subs: false,
            default_sub_langs: default_sub_langs(),
            default_write_info_json: false,
            default_impersonate: None,
            default_pot_provider_args: None,
            local_rpc_port: DEFAULT_LOCAL_RPC_PORT,
            binaries: BinaryPaths::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RoutingOverride {
    pub pattern: String,
    pub engine: EngineKind,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SiteRouting {
    pub default_engine: EngineKind,
    #[serde(default)]
    pub overrides: Vec<RoutingOverride>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct YtDlpOptions {
    #[serde(default)]
    pub format: String,
    #[serde(default)]
    pub quality_preset: QualityPreset,
    #[serde(default)]
    pub preferred_codec: Option<PreferredCodec>,
    #[serde(default)]
    pub audio_quality: Option<AudioQuality>,
    #[serde(default)]
    pub audio_format: Option<AudioFormat>,
    #[serde(default)]
    pub custom_format_expr: Option<String>,
    #[serde(default)]
    pub extractor_args: String,
    #[serde(default)]
    pub force_generic: bool,
    #[serde(default)]
    pub unsupported_site_mode: bool,
    #[serde(default)]
    pub custom_referer: Option<String>,
    #[serde(default)]
    pub live_from_start: bool,
    #[serde(default)]
    pub embed_metadata: Option<bool>,
    #[serde(default)]
    pub embed_thumbnail: Option<bool>,
    #[serde(default)]
    pub embed_chapters: Option<bool>,
    #[serde(default)]
    pub embed_subs: Option<bool>,
    #[serde(default)]
    pub sub_langs: Option<String>,
    #[serde(default)]
    pub write_info_json: Option<bool>,
    #[serde(default)]
    pub impersonate: Option<String>,
    #[serde(default)]
    pub pot_provider_args: Option<String>,
    #[serde(default)]
    pub extra_args: Vec<String>,
}

impl Default for YtDlpOptions {
    fn default() -> Self {
        Self {
            format: String::new(),
            quality_preset: QualityPreset::Inherit,
            preferred_codec: None,
            audio_quality: None,
            audio_format: None,
            custom_format_expr: None,
            extractor_args: String::new(),
            force_generic: false,
            unsupported_site_mode: false,
            custom_referer: None,
            live_from_start: false,
            embed_metadata: None,
            embed_thumbnail: None,
            embed_chapters: None,
            embed_subs: None,
            sub_langs: None,
            write_info_json: None,
            impersonate: None,
            pot_provider_args: None,
            extra_args: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct GalleryDlOptions {
    #[serde(default)]
    pub extractor: String,
    #[serde(default)]
    pub options: BTreeMap<String, serde_json::Value>,
    #[serde(default)]
    pub use_generic_prefix: bool,
    #[serde(default)]
    pub use_embedded_ytdl: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct CustomCliOptions {
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct StreamlinkOptions {
    #[serde(default)]
    pub extra_args: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct EngineOptions {
    #[serde(default)]
    pub yt_dlp: YtDlpOptions,
    #[serde(default)]
    pub gallery_dl: GalleryDlOptions,
    #[serde(default)]
    pub custom_cli: CustomCliOptions,
    #[serde(default)]
    pub streamlink: StreamlinkOptions,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct NetworkConfig {
    #[serde(default)]
    pub cookie_source: Option<CookieSource>,
    #[serde(default)]
    pub cookie_profile_id: Option<String>,
    #[serde(default)]
    pub cookie_required: bool,
    #[serde(default = "default_site_concurrency")]
    pub max_concurrency: usize,
    #[serde(default = "default_sleep_interval")]
    pub sleep_interval_sec: [u64; 2],
    #[serde(default)]
    pub sleep_request_sec: Option<[f64; 2]>,
    #[serde(default)]
    pub sleep_429_sec: Option<u64>,
    #[serde(default)]
    pub user_agent: Option<String>,
    #[serde(default)]
    pub proxy: Option<String>,
}

impl NetworkConfig {
    /// Resolves effective cookie inheritance mode while preserving backwards compatibility:
    /// - Explicit `cookie_source` is always honored.
    /// - Legacy JSON without `cookie_source`: non-empty `cookie_profile_id` -> `Custom`,
    ///   empty/null `cookie_profile_id` -> `InheritGlobal`.
    pub fn effective_cookie_source(&self) -> CookieSource {
        if let Some(src) = self.cookie_source {
            return src;
        }
        if self
            .cookie_profile_id
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
        {
            CookieSource::Custom
        } else {
            CookieSource::InheritGlobal
        }
    }
}

impl Default for NetworkConfig {
    fn default() -> Self {
        Self {
            cookie_source: None,
            cookie_profile_id: None,
            cookie_required: false,
            max_concurrency: 1,
            sleep_interval_sec: [1, 3],
            sleep_request_sec: None,
            sleep_429_sec: None,
            user_agent: None,
            proxy: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct OutputConfig {
    #[serde(default)]
    pub subfolder: String,
    #[serde(default = "default_filename_template")]
    pub filename_template: String,
    #[serde(default)]
    pub filename_suffix: String,
    #[serde(default = "default_use_archive")]
    pub use_archive: bool,
    #[serde(default)]
    pub archive_abort_after: Option<u32>,
    #[serde(default)]
    pub max_items: Option<u32>,
    #[serde(default = "default_enabled")]
    pub inherit_filename_policy: bool,
    #[serde(default)]
    pub filename_policy: Option<FilenamePolicy>,
}

fn default_filename_template() -> String {
    "{date}_{title}_[{id}]".to_string()
}

fn default_use_archive() -> bool {
    true
}

impl Default for OutputConfig {
    fn default() -> Self {
        Self {
            subfolder: String::new(),
            filename_template: default_filename_template(),
            filename_suffix: String::new(),
            use_archive: true,
            archive_abort_after: None,
            max_items: None,
            inherit_filename_policy: true,
            filename_policy: None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct PostProcessConfig {
    #[serde(default)]
    pub ffmpeg_preset: FfmpegPreset,
    #[serde(default)]
    pub custom_ffmpeg_args: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SiteProfile {
    #[serde(default = "default_protocol_version")]
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub description_i18n: BTreeMap<String, String>,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    #[serde(default)]
    pub match_patterns: Vec<String>,
    pub routing: SiteRouting,
    #[serde(default)]
    pub engine_options: EngineOptions,
    #[serde(default)]
    pub network: NetworkConfig,
    #[serde(default)]
    pub output: OutputConfig,
    #[serde(default)]
    pub post_process: PostProcessConfig,
}

fn default_enabled() -> bool {
    true
}

#[derive(Debug, Clone, Default)]
pub struct JobOverrides {
    pub engine_override: Option<EngineKind>,
    pub force_generic: bool,
    pub unsupported_site_mode: bool,
    pub custom_referer: Option<String>,
    pub live_from_start: bool,
    pub embed_metadata: Option<bool>,
    pub embed_thumbnail: Option<bool>,
    pub embed_chapters: Option<bool>,
    pub embed_subs: Option<bool>,
    pub sub_langs: Option<String>,
    pub write_info_json: Option<bool>,
    pub impersonate: Option<String>,
    pub pot_provider_args: Option<String>,
    pub ignore_archive: bool,
    pub extractor_args: Option<String>,
    pub format: Option<String>,
    pub quality_preset: Option<QualityPreset>,
    pub preferred_codec: Option<PreferredCodec>,
    pub audio_quality: Option<AudioQuality>,
    pub audio_format: Option<AudioFormat>,
    pub custom_format_expr: Option<String>,
    pub extra_args: Option<Vec<String>>,
    pub cookie_profile_id: Option<String>,
    pub user_agent: Option<String>,
    pub proxy: Option<String>,
    pub output_dir: Option<String>,
    pub filename_suffix: Option<String>,
    pub max_items: Option<u32>,
    pub date_after: Option<String>,
    pub title_hint: Option<String>,
    pub uploader_hint: Option<String>,
    pub ffmpeg_preset: Option<FfmpegPreset>,
    pub custom_ffmpeg_args: Option<Vec<String>>,
}

impl From<&EnqueueDownloadRequest> for JobOverrides {
    fn from(req: &EnqueueDownloadRequest) -> Self {
        Self {
            engine_override: req.engine_override,
            force_generic: req.force_generic,
            unsupported_site_mode: req.unsupported_site_mode,
            custom_referer: req.custom_referer.clone(),
            live_from_start: req.live_from_start,
            embed_metadata: req.embed_metadata,
            embed_thumbnail: req.embed_thumbnail,
            embed_chapters: req.embed_chapters,
            embed_subs: req.embed_subs,
            sub_langs: req.sub_langs.clone(),
            write_info_json: req.write_info_json,
            impersonate: req.impersonate.clone(),
            pot_provider_args: req.pot_provider_args.clone(),
            ignore_archive: req.ignore_archive,
            extractor_args: req.extractor_args.clone(),
            format: req.format.clone(),
            quality_preset: req.quality_preset,
            preferred_codec: req.preferred_codec,
            audio_quality: req.audio_quality,
            audio_format: req.audio_format,
            custom_format_expr: req.custom_format_expr.clone(),
            extra_args: req.extra_args.clone(),
            cookie_profile_id: req.cookie_profile_id.clone(),
            user_agent: req.user_agent.clone(),
            proxy: req.proxy.clone(),
            output_dir: req.output_dir.clone(),
            filename_suffix: req.filename_suffix.clone(),
            max_items: req.max_items,
            date_after: req.date_after.clone(),
            title_hint: req.title_hint.clone(),
            uploader_hint: req.uploader_hint.clone(),
            ffmpeg_preset: req.ffmpeg_preset,
            custom_ffmpeg_args: req.custom_ffmpeg_args.clone(),
        }
    }
}

/// Result of 3-tier inheritance merge:
/// [1] GlobalDefaults -> [2] SiteProfile -> [3] One-time JobOverrides
#[derive(Debug, Clone)]
pub struct EffectiveJobConfig {
    pub site_profile_id: Option<String>,
    pub site_key: String,
    pub site_display_name: String,
    pub yt_dlp_format: String,
    pub quality_preset: QualityPreset,
    pub preferred_codec: PreferredCodec,
    pub audio_quality: AudioQuality,
    pub audio_format: AudioFormat,
    pub custom_format_expr: Option<String>,
    pub yt_dlp_extractor_args: String,
    pub yt_dlp_force_generic: bool,
    pub yt_dlp_unsupported_site_mode: bool,
    pub yt_dlp_custom_referer: Option<String>,
    pub yt_dlp_live_from_start: bool,
    pub yt_dlp_embed_metadata: bool,
    pub yt_dlp_embed_thumbnail: bool,
    pub yt_dlp_embed_chapters: bool,
    pub yt_dlp_embed_subs: bool,
    pub yt_dlp_sub_langs: String,
    pub yt_dlp_write_info_json: bool,
    pub yt_dlp_impersonate: Option<String>,
    pub yt_dlp_pot_provider_args: Option<String>,
    pub yt_dlp_extra_args: Vec<String>,
    pub gallery_dl_extractor: String,
    pub gallery_dl_options: BTreeMap<String, serde_json::Value>,
    pub gallery_dl_use_generic_prefix: bool,
    pub gallery_dl_use_embedded_ytdl: bool,
    pub gallery_dl_extractors_dir: Option<PathBuf>,
    pub custom_cli_command: String,
    pub custom_cli_args: Vec<String>,
    pub streamlink_extra_args: Vec<String>,
    pub streamlink_plugins_dir: Option<PathBuf>,
    pub cookie_profile_id: Option<String>,
    pub cookie_required: bool,
    pub firefox_cookie_fallback: bool,
    pub max_concurrency: usize,
    pub sleep_interval_sec: [u64; 2],
    pub sleep_request_sec: Option<[f64; 2]>,
    pub sleep_429_sec: Option<u64>,
    pub user_agent: Option<String>,
    pub proxy: Option<String>,
    /// Fixed static root directory passed to `yt-dlp -P` / `gallery-dl base-directory`.
    pub download_root: PathBuf,
    /// Estimated base output folder (static prefix of `folder_template` resolved).
    pub output_dir: PathBuf,
    pub filename_template: String,
    pub filename_suffix: String,
    pub filename_policy: FilenamePolicy,
    pub use_archive: bool,
    pub archive_abort_after: Option<u32>,
    pub max_items: Option<u32>,
    pub date_after: Option<String>,
    pub title_hint: Option<String>,
    pub uploader_hint: Option<String>,
    pub ffmpeg_preset: FfmpegPreset,
    pub custom_ffmpeg_args: Vec<String>,
    pub binaries: BinaryPaths,
}

impl EffectiveJobConfig {
    /// Human-readable quality badge for UI cards. For image-only engines like
    /// `gallery-dl`, video quality settings are ignored cleanly and `"원본"` is returned.
    pub fn quality_badge_label(&self, engine: EngineKind) -> String {
        match engine {
            EngineKind::GalleryDl => "원본".to_string(),
            EngineKind::Streamlink => "LIVE".to_string(),
            EngineKind::CustomCli => "외부 CLI".to_string(),
            EngineKind::YtDlp => {
                if self.quality_preset == QualityPreset::AudioOnly {
                    let aq = match self.audio_quality {
                        AudioQuality::Best => match self.audio_format {
                            AudioFormat::Best => "원본",
                            AudioFormat::Mp3 => "MP3",
                            AudioFormat::M4a => "M4A",
                            AudioFormat::Opus => "OPUS",
                            AudioFormat::Flac => "FLAC",
                        },
                        AudioQuality::AacM4a => "M4A/AAC",
                        AudioQuality::Abr128 => "~128k",
                        AudioQuality::Abr64 => "~64k",
                    };
                    return format!("음원 · {aq}");
                }
                if self.quality_preset == QualityPreset::Custom {
                    return "커스텀".to_string();
                }
                let res = match self.quality_preset {
                    QualityPreset::P2160 => "4K",
                    QualityPreset::P1440 => "1440p",
                    QualityPreset::P1080 => "1080p",
                    QualityPreset::P720 => "720p",
                    QualityPreset::P480 => "480p",
                    _ => "최고",
                };
                let codec = match self.preferred_codec {
                    PreferredCodec::Auto => None,
                    PreferredCodec::H264Mp4 => Some("H.264"),
                    PreferredCodec::Av1 => Some("AV1"),
                    PreferredCodec::Vp9 => Some("VP9"),
                };
                match codec {
                    Some(c) => format!("{res} · {c}"),
                    None => res.to_string(),
                }
            }
        }
    }
}

pub fn merge_config(
    global: &GlobalDefaults,
    profile: Option<&SiteProfile>,
    overrides: &JobOverrides,
    force_generic_from_route: bool,
) -> EffectiveJobConfig {
    let mut yt_dlp_format = String::new();
    let mut quality_preset = if global.default_quality_preset == QualityPreset::Inherit {
        QualityPreset::Best
    } else {
        global.default_quality_preset
    };
    let mut preferred_codec = global.default_preferred_codec;
    let mut audio_quality = global.default_audio_quality;
    let mut audio_format = global.default_audio_format;
    let mut custom_format_expr = global
        .default_custom_format_expr
        .clone()
        .filter(|s| !s.trim().is_empty());
    let mut yt_dlp_extractor_args = String::new();
    let mut yt_dlp_force_generic = false;
    let mut yt_dlp_unsupported_site_mode = false;
    let mut yt_dlp_custom_referer: Option<String> = None;
    let mut yt_dlp_live_from_start = false;
    let mut yt_dlp_embed_metadata = global.default_embed_metadata;
    let mut yt_dlp_embed_thumbnail = global.default_embed_thumbnail;
    let mut yt_dlp_embed_chapters = global.default_embed_chapters;
    let mut yt_dlp_embed_subs = global.default_embed_subs;
    let mut yt_dlp_sub_langs = if global.default_sub_langs.trim().is_empty() {
        default_sub_langs()
    } else {
        global.default_sub_langs.trim().to_string()
    };
    let mut yt_dlp_write_info_json = global.default_write_info_json;
    let mut yt_dlp_impersonate = normalize_impersonate_opt(global.default_impersonate.as_deref());
    let mut yt_dlp_pot_provider_args = global
        .default_pot_provider_args
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let mut yt_dlp_extra_args = Vec::new();
    let mut gallery_dl_extractor = String::new();
    let mut gallery_dl_options = BTreeMap::new();
    let mut gallery_dl_use_generic_prefix = false;
    let mut gallery_dl_use_embedded_ytdl = false;
    let mut custom_cli_command = String::new();
    let mut custom_cli_args = Vec::new();
    let mut streamlink_extra_args = Vec::new();

    // Tier 1: Global defaults
    let mut cookie_profile_id: Option<String> = global
        .default_cookie_profile_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let mut cookie_required = false;
    let mut max_concurrency = global.default_site_concurrency.max(1);
    let mut sleep_interval_sec = global.default_sleep_interval_sec;
    let mut sleep_request_sec: Option<[f64; 2]> = None;
    let mut sleep_429_sec: Option<u64> = None;
    let mut user_agent: Option<String> = None;
    let mut proxy = global.default_proxy.clone().filter(|s| !s.trim().is_empty());
    let mut download_root = PathBuf::from(&global.download_root);
    let mut output_dir = download_root.clone();
    let mut filename_template = global.filename_policy.filename_template.clone();
    let mut filename_suffix = if !global.filename_policy.filename_suffix.is_empty() {
        global.filename_policy.filename_suffix.clone()
    } else {
        global.default_filename_suffix.clone()
    };
    let mut filename_policy = global.filename_policy.clone();
    filename_policy.filename_suffix = filename_suffix.clone();
    let mut use_archive = true;
    let mut archive_abort_after: Option<u32> = None;
    let mut max_items: Option<u32> = None;
    let mut date_after: Option<String> = None;
    let title_hint = overrides
        .title_hint
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let uploader_hint = overrides
        .uploader_hint
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let mut ffmpeg_preset = global.default_ffmpeg_preset;
    let mut custom_ffmpeg_args = global.default_custom_ffmpeg_args.clone();
    let mut site_profile_id = None;
    let mut site_key = "generic".to_string();
    let mut site_display_name = "Media".to_string();

    // Tier 2: Site profile
    if let Some(p) = profile {
        site_profile_id = Some(p.id.clone());
        site_key = p.id.clone();
        // Prefer short leading static segment of `output.subfolder` (e.g. "X" instead of "X (Twitter)")
        let short_site = p
            .output
            .subfolder
            .replace('\\', "/")
            .split('/')
            .map(str::trim)
            .find(|seg| !seg.is_empty() && !seg.contains('{') && !seg.contains("%("))
            .map(str::to_string);
        site_display_name = short_site.unwrap_or_else(|| p.name.clone());

        yt_dlp_format = p.engine_options.yt_dlp.format.trim().to_string();
        if p.engine_options.yt_dlp.quality_preset != QualityPreset::Inherit {
            quality_preset = p.engine_options.yt_dlp.quality_preset;
        }
        if let Some(c) = p.engine_options.yt_dlp.preferred_codec {
            preferred_codec = c;
        }
        if let Some(aq) = p.engine_options.yt_dlp.audio_quality {
            audio_quality = aq;
        }
        if let Some(af) = p.engine_options.yt_dlp.audio_format {
            audio_format = af;
        }
        if let Some(expr) = p.engine_options.yt_dlp.custom_format_expr.as_deref() {
            if !expr.trim().is_empty() {
                custom_format_expr = Some(expr.trim().to_string());
            }
        }
        yt_dlp_extractor_args = p.engine_options.yt_dlp.extractor_args.clone();
        yt_dlp_force_generic = p.engine_options.yt_dlp.force_generic;
        yt_dlp_unsupported_site_mode = p.engine_options.yt_dlp.unsupported_site_mode;
        if let Some(ref_url) = p.engine_options.yt_dlp.custom_referer.as_deref() {
            if !ref_url.trim().is_empty() {
                yt_dlp_custom_referer = Some(ref_url.trim().to_string());
            }
        }
        yt_dlp_live_from_start = p.engine_options.yt_dlp.live_from_start;
        if let Some(v) = p.engine_options.yt_dlp.embed_metadata {
            yt_dlp_embed_metadata = v;
        }
        if let Some(v) = p.engine_options.yt_dlp.embed_thumbnail {
            yt_dlp_embed_thumbnail = v;
        }
        if let Some(v) = p.engine_options.yt_dlp.embed_chapters {
            yt_dlp_embed_chapters = v;
        }
        if let Some(v) = p.engine_options.yt_dlp.embed_subs {
            yt_dlp_embed_subs = v;
        }
        if let Some(sl) = p.engine_options.yt_dlp.sub_langs.as_deref() {
            if !sl.trim().is_empty() {
                yt_dlp_sub_langs = sl.trim().to_string();
            }
        }
        if let Some(v) = p.engine_options.yt_dlp.write_info_json {
            yt_dlp_write_info_json = v;
        }
        if let Some(imp) = p.engine_options.yt_dlp.impersonate.as_deref() {
            if is_impersonate_explicit_none(imp) {
                yt_dlp_impersonate = None;
            } else if !imp.trim().is_empty() {
                yt_dlp_impersonate = Some(imp.trim().to_string());
            }
        }
        if let Some(pot) = p.engine_options.yt_dlp.pot_provider_args.as_deref() {
            if !pot.trim().is_empty() {
                yt_dlp_pot_provider_args = Some(pot.trim().to_string());
            }
        }
        yt_dlp_extra_args = p.engine_options.yt_dlp.extra_args.clone();

        gallery_dl_extractor = p.engine_options.gallery_dl.extractor.clone();
        gallery_dl_options = p.engine_options.gallery_dl.options.clone();
        gallery_dl_use_generic_prefix = p.engine_options.gallery_dl.use_generic_prefix;
        gallery_dl_use_embedded_ytdl = p.engine_options.gallery_dl.use_embedded_ytdl;

        custom_cli_command = p.engine_options.custom_cli.command.clone();
        custom_cli_args = p.engine_options.custom_cli.args.clone();
        streamlink_extra_args = p.engine_options.streamlink.extra_args.clone();

        match p.network.effective_cookie_source() {
            CookieSource::InheritGlobal => {
                // Keep Tier 1 `global.default_cookie_profile_id`
            }
            CookieSource::Custom => {
                cookie_profile_id = p
                    .network
                    .cookie_profile_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
            }
            CookieSource::None => {
                cookie_profile_id = None;
            }
        }
        cookie_required = p.network.cookie_required;
        if p.network.max_concurrency > 0 {
            max_concurrency = p.network.max_concurrency;
        }
        sleep_interval_sec = p.network.sleep_interval_sec;
        sleep_request_sec = p.network.sleep_request_sec.map(|mut arr| {
            if arr[0] > arr[1] {
                arr.swap(0, 1);
            }
            arr
        });
        sleep_429_sec = p.network.sleep_429_sec;
        if let Some(ua) = p.network.user_agent.as_deref() {
            if !ua.trim().is_empty() {
                user_agent = Some(ua.trim().to_string());
            }
        }
        if let Some(px) = p.network.proxy.as_deref() {
            if !px.trim().is_empty() {
                proxy = Some(px.trim().to_string());
            }
        }

        if !p.output.inherit_filename_policy {
            if let Some(site_fp) = &p.output.filename_policy {
                filename_policy = site_fp.clone();
                if !site_fp.filename_template.trim().is_empty() {
                    filename_template = site_fp.filename_template.clone();
                }
                if !site_fp.filename_suffix.is_empty() {
                    filename_suffix = site_fp.filename_suffix.clone();
                }
            } else {
                if !p.output.subfolder.trim().is_empty() {
                    filename_policy.folder_template = p.output.subfolder.trim().to_string();
                }
                if !p.output.filename_template.trim().is_empty() {
                    filename_template = p.output.filename_template.clone();
                    filename_policy.filename_template = p.output.filename_template.clone();
                }
            }
        } else {
            // Inheriting global filename_policy keeps `{site}/{playlist_or_uploader}` dynamic
            if !p.output.filename_template.trim().is_empty()
                && !p.output.filename_template.contains("%(")
                && p.output.filename_template != "{date}_{id}_{num}.{ext}"
                && p.output.filename_template != "{date}_{title}_[{id}]"
            {
                filename_template = p.output.filename_template.clone();
                filename_policy.filename_template = p.output.filename_template.clone();
            }
        }
        if !p.output.filename_suffix.is_empty() {
            filename_suffix = p.output.filename_suffix.clone();
            filename_policy.filename_suffix = p.output.filename_suffix.clone();
        }
        use_archive = p.output.use_archive;
        archive_abort_after = p.output.archive_abort_after.filter(|&n| n > 0);
        max_items = p.output.max_items.filter(|&n| n > 0);

        if p.post_process.ffmpeg_preset != FfmpegPreset::None
            || !p.post_process.custom_ffmpeg_args.is_empty()
        {
            ffmpeg_preset = p.post_process.ffmpeg_preset;
            if !p.post_process.custom_ffmpeg_args.is_empty() {
                custom_ffmpeg_args = p.post_process.custom_ffmpeg_args.clone();
            }
        }
    }

    // Tier 3: One-time UI/API overrides
    if overrides.force_generic || force_generic_from_route {
        yt_dlp_force_generic = true;
        gallery_dl_use_generic_prefix = true;
    }
    if overrides.unsupported_site_mode {
        yt_dlp_unsupported_site_mode = true;
        yt_dlp_force_generic = true;
    }
    if let Some(ref_url) = overrides.custom_referer.as_deref() {
        if !ref_url.trim().is_empty() {
            yt_dlp_custom_referer = Some(ref_url.trim().to_string());
        }
    }
    if overrides.live_from_start {
        yt_dlp_live_from_start = true;
    }
    if let Some(v) = overrides.embed_metadata {
        yt_dlp_embed_metadata = v;
    }
    if let Some(v) = overrides.embed_thumbnail {
        yt_dlp_embed_thumbnail = v;
    }
    if let Some(v) = overrides.embed_chapters {
        yt_dlp_embed_chapters = v;
    }
    if let Some(v) = overrides.embed_subs {
        yt_dlp_embed_subs = v;
    }
    if let Some(sl) = overrides.sub_langs.as_deref() {
        if !sl.trim().is_empty() {
            yt_dlp_sub_langs = sl.trim().to_string();
        }
    }
    if let Some(v) = overrides.write_info_json {
        yt_dlp_write_info_json = v;
    }
    if let Some(imp) = overrides.impersonate.as_deref() {
        if is_impersonate_explicit_none(imp) {
            yt_dlp_impersonate = None;
        } else if !imp.trim().is_empty() {
            yt_dlp_impersonate = Some(imp.trim().to_string());
        }
    }
    if let Some(pot) = overrides.pot_provider_args.as_deref() {
        if !pot.trim().is_empty() {
            yt_dlp_pot_provider_args = Some(pot.trim().to_string());
        }
    }
    if let Some(ea) = overrides.extractor_args.as_deref() {
        if !ea.trim().is_empty() {
            yt_dlp_extractor_args = ea.trim().to_string();
        }
    }
    if let Some(fmt) = overrides.format.as_deref() {
        if !fmt.trim().is_empty() {
            yt_dlp_format = fmt.trim().to_string();
            if overrides.quality_preset.is_none() && overrides.custom_format_expr.is_none() {
                quality_preset = QualityPreset::Custom;
                custom_format_expr = Some(fmt.trim().to_string());
            }
        }
    }
    if let Some(qp) = overrides.quality_preset {
        if qp != QualityPreset::Inherit {
            quality_preset = qp;
        }
    }
    if let Some(c) = overrides.preferred_codec {
        preferred_codec = c;
    }
    if let Some(aq) = overrides.audio_quality {
        audio_quality = aq;
    }
    if let Some(af) = overrides.audio_format {
        audio_format = af;
    }
    if let Some(expr) = overrides.custom_format_expr.as_deref() {
        if !expr.trim().is_empty() {
            custom_format_expr = Some(expr.trim().to_string());
        }
    }
    if let Some(extra) = &overrides.extra_args {
        if !extra.is_empty() {
            yt_dlp_extra_args.extend(extra.iter().cloned());
            streamlink_extra_args.extend(extra.iter().cloned());
        }
    }
    if let Some(cid) = overrides.cookie_profile_id.as_deref() {
        if !cid.trim().is_empty() {
            cookie_profile_id = Some(cid.trim().to_string());
        }
    }
    if let Some(ua) = overrides.user_agent.as_deref() {
        if !ua.trim().is_empty() {
            user_agent = Some(ua.trim().to_string());
        }
    }
    if let Some(px) = overrides.proxy.as_deref() {
        if !px.trim().is_empty() {
            proxy = Some(px.trim().to_string());
        }
    }
    if let Some(dir) = overrides.output_dir.as_deref() {
        if !dir.trim().is_empty() {
            download_root = PathBuf::from(dir.trim());
            output_dir = download_root.clone();
            filename_policy.folder_template = String::new();
        }
    } else {
        output_dir = download_root.clone();
        let prefix = static_folder_prefix(&filename_policy.folder_template, &site_display_name);
        for seg in prefix {
            output_dir.push(seg);
        }
    }
    if let Some(sfx) = overrides.filename_suffix.as_deref() {
        filename_suffix = sfx.to_string();
        filename_policy.filename_suffix = sfx.to_string();
    }
    if let Some(limit) = overrides.max_items.filter(|&n| n > 0) {
        max_items = Some(limit);
    }
    if let Some(da) = overrides.date_after.as_deref() {
        if let Some((iso, _)) = normalize_date_after(da) {
            date_after = Some(iso);
        }
    }

    // Disable archive skip when explicitly ignored (e.g. Retry) or overwrite policy is selected
    if overrides.ignore_archive || filename_policy.conflict_policy == ConflictPolicy::Overwrite {
        use_archive = false;
    }
    if let Some(preset) = overrides.ffmpeg_preset {
        ffmpeg_preset = preset;
    }
    if let Some(args) = &overrides.custom_ffmpeg_args {
        if !args.is_empty() {
            custom_ffmpeg_args = args.clone();
        }
    }

    if sleep_interval_sec[0] > sleep_interval_sec[1] {
        sleep_interval_sec.swap(0, 1);
    }

    EffectiveJobConfig {
        site_profile_id,
        site_key,
        site_display_name,
        yt_dlp_format,
        quality_preset,
        preferred_codec,
        audio_quality,
        audio_format,
        custom_format_expr,
        yt_dlp_extractor_args,
        yt_dlp_force_generic,
        yt_dlp_unsupported_site_mode,
        yt_dlp_custom_referer,
        yt_dlp_live_from_start,
        yt_dlp_embed_metadata,
        yt_dlp_embed_thumbnail,
        yt_dlp_embed_chapters,
        yt_dlp_embed_subs,
        yt_dlp_sub_langs,
        yt_dlp_write_info_json,
        yt_dlp_impersonate,
        yt_dlp_pot_provider_args,
        yt_dlp_extra_args,
        gallery_dl_extractor,
        gallery_dl_options,
        gallery_dl_use_generic_prefix,
        gallery_dl_use_embedded_ytdl,
        gallery_dl_extractors_dir: None,
        custom_cli_command,
        custom_cli_args,
        streamlink_extra_args,
        streamlink_plugins_dir: None,
        cookie_profile_id,
        cookie_required,
        firefox_cookie_fallback: global.firefox_cookie_fallback,
        max_concurrency: max_concurrency.max(1),
        sleep_interval_sec,
        sleep_request_sec,
        sleep_429_sec,
        user_agent,
        proxy,
        download_root,
        output_dir,
        filename_template,
        filename_suffix,
        filename_policy,
        use_archive,
        archive_abort_after,
        max_items,
        date_after,
        title_hint,
        uploader_hint,
        ffmpeg_preset,
        custom_ffmpeg_args,
        binaries: global.binaries.clone(),
    }
}

/// Parses a user-supplied `date_after` string (`YYYY-MM-DD` or `YYYYMMDD`) into
/// `(iso_yyyy_mm_dd, compact_yyyymmdd)` for `gallery-dl --date-after` and `yt-dlp --dateafter`.
pub fn normalize_date_after(raw: &str) -> Option<(String, String)> {
    let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() != 8 {
        return None;
    }
    let year: u32 = digits[0..4].parse().ok()?;
    let month: u32 = digits[4..6].parse().ok()?;
    let day: u32 = digits[6..8].parse().ok()?;
    if !(1970..=2100).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    Some((format!("{year:04}-{month:02}-{day:02}"), digits))
}

pub fn validate_identifier(id: &str, label: &str) -> CoreResult<()> {
    let trimmed = id.trim();
    if trimmed.is_empty() {
        return Err(CoreError::Validation(format!("{label} cannot be empty")));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(CoreError::Validation(format!(
            "{label} must contain only ASCII letters, digits, '_' or '-'"
        )));
    }
    Ok(())
}

pub fn validate_site_profile(profile: &SiteProfile) -> CoreResult<()> {
    validate_identifier(&profile.id, "site profile id")?;
    if profile.name.trim().is_empty() {
        return Err(CoreError::Validation(
            "site profile name cannot be empty".to_string(),
        ));
    }
    for pat in &profile.match_patterns {
        Regex::new(pat).map_err(|e| {
            CoreError::Validation(format!("invalid match_pattern regex '{pat}': {e}"))
        })?;
    }
    for ov in &profile.routing.overrides {
        Regex::new(&ov.pattern).map_err(|e| {
            CoreError::Validation(format!(
                "invalid routing override regex '{}': {e}",
                ov.pattern
            ))
        })?;
    }
    if let Some(cid) = &profile.network.cookie_profile_id {
        if !cid.trim().is_empty() {
            validate_identifier(cid, "cookie_profile_id")?;
        }
    }
    Ok(())
}

pub fn resolve_tools_dir(app_data_dir: &Path) -> PathBuf {
    app_data_dir.parent().unwrap_or(app_data_dir).join("Tools")
}

pub fn resolve_lang_dir(app_data_dir: &Path) -> PathBuf {
    let primary = app_data_dir.parent().unwrap_or(app_data_dir).join("lang");
    if primary.is_dir() {
        return primary;
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let c1 = dir.join("lang");
            if c1.is_dir() {
                return c1;
            }
            if let Some(p1) = dir.parent() {
                let c2 = p1.join("lang");
                if c2.is_dir() {
                    return c2;
                }
                if let Some(p2) = p1.parent() {
                    let c3 = p2.join("lang");
                    if c3.is_dir() {
                        return c3;
                    }
                }
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        let c = cwd.join("lang");
        if c.is_dir() {
            return c;
        }
    }
    primary
}

pub fn list_language_packs(app_data_dir: &Path) -> Vec<LanguagePackInfo> {
    let dir = resolve_lang_dir(app_data_dir);
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut packs = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let is_json = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("json"))
            .unwrap_or(false);
        if !is_json {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        let text = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
        let Ok(val) = serde_json::from_str::<serde_json::Value>(text) else {
            continue;
        };
        let meta = val.get("_meta");
        let code = meta
            .and_then(|m| m.get("code"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(stem)
            .to_string();
        let name = meta
            .and_then(|m| m.get("name"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&code)
            .to_string();
        packs.push(LanguagePackInfo {
            code,
            name,
            path: normalize_path_string(&path),
        });
    }
    packs.sort_by(|a, b| {
        let rank = |c: &str| match c {
            "ko" => 0,
            "en" => 1,
            _ => 2,
        };
        rank(&a.code)
            .cmp(&rank(&b.code))
            .then_with(|| a.code.cmp(&b.code))
    });
    packs
}

pub fn load_language_pack(app_data_dir: &Path, code: &str) -> CoreResult<serde_json::Value> {
    let trimmed = code.trim();
    validate_identifier(trimmed, "language")?;
    let dir = resolve_lang_dir(app_data_dir);
    let direct = dir.join(format!("{trimmed}.json"));
    let target = if direct.is_file() {
        direct
    } else {
        // Fallback: match `_meta.code` inside any json file in lang/
        let found = list_language_packs(app_data_dir)
            .into_iter()
            .find(|p| p.code.eq_ignore_ascii_case(trimmed))
            .map(|p| PathBuf::from(p.path));
        found.ok_or_else(|| {
            CoreError::NotFound(format!("language pack '{trimmed}' not found in {}", dir.display()))
        })?
    };
    let raw = fs::read_to_string(&target)?;
    let text = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    let val: serde_json::Value = serde_json::from_str(text)
        .map_err(|e| CoreError::Config(format!("invalid language JSON '{}': {e}", target.display())))?;
    Ok(val)
}

pub fn detect_tools_binaries(app_data_dir: &Path) -> BinaryPaths {
    let mut candidate_dirs: Vec<PathBuf> = Vec::new();
    if let Some(parent) = app_data_dir.parent() {
        candidate_dirs.push(parent.join("Tools"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidate_dirs.push(dir.join("Tools"));
            if let Some(p1) = dir.parent() {
                candidate_dirs.push(p1.join("Tools"));
                if let Some(p2) = p1.parent() {
                    candidate_dirs.push(p2.join("Tools"));
                }
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidate_dirs.push(cwd.join("Tools"));
        if let Some(parent) = cwd.parent() {
            candidate_dirs.push(parent.join("Tools"));
        }
    }

    let find_first = |names: &[&str]| -> Option<String> {
        for dir in &candidate_dirs {
            for name in names {
                let p = dir.join(name);
                if p.is_file() {
                    return Some(normalize_path_string(&p));
                }
            }
        }
        None
    };

    let local_tools = app_data_dir.parent().map(|p| p.join("Tools"));
    let find_streamlink = || -> Option<String> {
        let search_dirs: &[PathBuf] = if local_tools.as_ref().is_some_and(|d| d.is_dir()) {
            &candidate_dirs[..1]
        } else {
            &candidate_dirs[..]
        };
        // 1. Prefer exact `streamlink.exe` / `streamlink.bat` / `streamlink/bin/streamlink.exe`
        for dir in search_dirs {
            for rel in [
                "streamlink.exe",
                "streamlink.bat",
                "streamlink/bin/streamlink.exe",
                "streamlink/streamlink.exe",
                "streamlink",
            ] {
                let p = dir.join(rel);
                if p.is_file() {
                    return Some(normalize_path_string(&p));
                }
            }
        }
        // 2. Fallback to `streamlink-*.exe` inside Tools/
        for dir in search_dirs {
            if let Ok(entries) = fs::read_dir(dir) {
                let mut matches: Vec<PathBuf> = entries
                    .flatten()
                    .map(|e| e.path())
                    .filter(|path| {
                        path.is_file()
                            && path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .map(|name| {
                                    let lower = name.to_ascii_lowercase();
                                    lower.starts_with("streamlink") && lower.ends_with(".exe")
                                })
                                .unwrap_or(false)
                    })
                    .collect();
                matches.sort();
                if let Some(first) = matches.into_iter().next() {
                    return Some(normalize_path_string(&first));
                }
            }
        }
        None
    };

    BinaryPaths {
        yt_dlp: find_first(&["yt-dlp.exe", "yt-dlp"]).unwrap_or_else(|| "yt-dlp.exe".to_string()),
        gallery_dl: find_first(&["gallery-dl.exe", "gallery-dl_windows.exe", "gallery-dl"])
            .unwrap_or_else(|| "gallery-dl_windows.exe".to_string()),
        ffmpeg: find_first(&["ffmpeg.exe", "ffmpeg"]).unwrap_or_else(|| "ffmpeg.exe".to_string()),
        ffprobe: find_first(&["ffprobe.exe", "ffprobe"])
            .unwrap_or_else(|| "ffprobe.exe".to_string()),
        streamlink: find_streamlink().unwrap_or_default(),
    }
}

fn normalize_path_string(p: &Path) -> String {
    let abs = fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let s = abs.to_string_lossy().to_string();
    // Strip Windows extended-length prefix \\?\ for clean CLI display and subprocess compatibility
    s.strip_prefix(r"\\?\").unwrap_or(&s).to_string()
}

pub fn detect_deno_binary(yt_dlp_path: &str) -> Option<String> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if !yt_dlp_path.trim().is_empty() {
        if let Some(p) = Path::new(yt_dlp_path).parent() {
            if !p.as_os_str().is_empty() {
                dirs.push(p.to_path_buf());
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        dirs.push(cwd.join("Tools"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d) = exe.parent() {
            dirs.push(d.join("Tools"));
            if let Some(p1) = d.parent() {
                dirs.push(p1.join("Tools"));
                if let Some(p2) = p1.parent() {
                    dirs.push(p2.join("Tools"));
                }
            }
        }
    }
    if let Ok(path_var) = std::env::var("PATH") {
        let sep = if cfg!(windows) { ';' } else { ':' };
        for entry in path_var.split(sep) {
            if !entry.trim().is_empty() {
                dirs.push(PathBuf::from(entry.trim()));
            }
        }
    }

    for dir in dirs {
        for name in ["deno.exe", "deno"] {
            let cand = dir.join(name);
            if cand.is_file() {
                return Some(normalize_path_string(&cand));
            }
        }
    }
    None
}

fn localized_map<const N: usize>(entries: [(&str, &str); N]) -> BTreeMap<String, String> {
    entries
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

pub fn default_sample_profiles() -> Vec<SiteProfile> {
    let youtube = SiteProfile {
        schema_version: 1,
        id: "youtube".to_string(),
        name: "YouTube".to_string(),
        description: None,
        description_i18n: BTreeMap::new(),
        enabled: true,
        match_patterns: vec![
            r"^https?://(www\.|m\.|music\.)?youtube\.com/.*".to_string(),
            r"^https?://youtu\.be/.*".to_string(),
        ],
        routing: SiteRouting {
            default_engine: EngineKind::YtDlp,
            overrides: Vec::new(),
        },
        engine_options: EngineOptions {
            yt_dlp: YtDlpOptions {
                ..YtDlpOptions::default()
            },
            gallery_dl: GalleryDlOptions::default(),
            custom_cli: CustomCliOptions::default(),
            streamlink: StreamlinkOptions::default(),
        },
        network: NetworkConfig {
            cookie_source: Some(CookieSource::InheritGlobal),
            cookie_profile_id: None,
            cookie_required: false,
            max_concurrency: 2,
            sleep_interval_sec: [1, 3],
            sleep_request_sec: None,
            sleep_429_sec: None,
            user_agent: None,
            proxy: None,
        },
        output: OutputConfig {
            subfolder: "YouTube/{playlist_or_uploader}".to_string(),
            filename_template: "{date}_{title}_[{id}]".to_string(),
            filename_suffix: String::new(),
            use_archive: true,
            archive_abort_after: None,
            max_items: None,
            inherit_filename_policy: true,
            filename_policy: None,
        },
        post_process: PostProcessConfig {
            ffmpeg_preset: FfmpegPreset::None,
            custom_ffmpeg_args: Vec::new(),
        },
    };

    let mut x_opts = BTreeMap::new();
    x_opts.insert("retweets".to_string(), serde_json::json!(false));
    x_opts.insert("replies".to_string(), serde_json::json!(false));
    x_opts.insert("videos".to_string(), serde_json::json!(true));

    let x_twitter = SiteProfile {
        schema_version: 1,
        id: "x_twitter".to_string(),
        name: "X (Twitter)".to_string(),
        description: None,
        description_i18n: BTreeMap::new(),
        enabled: true,
        match_patterns: vec![r"^https?://(www\.)?(x|twitter)\.com/.*".to_string()],
        routing: SiteRouting {
            default_engine: EngineKind::GalleryDl,
            overrides: vec![RoutingOverride {
                pattern: "/i/broadcasts/|/i/spaces/".to_string(),
                engine: EngineKind::YtDlp,
            }],
        },
        engine_options: EngineOptions {
            yt_dlp: YtDlpOptions::default(),
            gallery_dl: GalleryDlOptions {
                extractor: "twitter".to_string(),
                options: x_opts,
                use_generic_prefix: false,
                use_embedded_ytdl: false,
            },
            custom_cli: CustomCliOptions::default(),
            streamlink: StreamlinkOptions::default(),
        },
        network: NetworkConfig {
            cookie_source: Some(CookieSource::InheritGlobal),
            cookie_profile_id: None,
            cookie_required: false,
            max_concurrency: 1,
            sleep_interval_sec: [2, 5],
            sleep_request_sec: None,
            sleep_429_sec: None,
            user_agent: None,
            proxy: None,
        },
        output: OutputConfig {
            subfolder: "X/{uploader}".to_string(),
            filename_template: "{date}_{id}_{num}".to_string(),
            filename_suffix: String::new(),
            use_archive: true,
            archive_abort_after: None,
            max_items: None,
            inherit_filename_policy: false,
            filename_policy: Some(FilenamePolicy {
                folder_template: "X/{uploader}".to_string(),
                filename_template: "{date}_{id}_{num}".to_string(),
                ..FilenamePolicy::default()
            }),
        },
        post_process: PostProcessConfig {
            ffmpeg_preset: FfmpegPreset::None,
            custom_ffmpeg_args: Vec::new(),
        },
    };

    let mut pixiv_opts = BTreeMap::new();
    pixiv_opts.insert("ugoira".to_string(), serde_json::json!(true));

    let pixiv = SiteProfile {
        schema_version: 1,
        id: "pixiv".to_string(),
        name: "Pixiv".to_string(),
        description: None,
        description_i18n: BTreeMap::new(),
        enabled: true,
        match_patterns: vec![r"^https?://(www\.)?pixiv\.net/.*".to_string()],
        routing: SiteRouting {
            default_engine: EngineKind::GalleryDl,
            overrides: Vec::new(),
        },
        engine_options: EngineOptions {
            yt_dlp: YtDlpOptions::default(),
            gallery_dl: GalleryDlOptions {
                extractor: "pixiv".to_string(),
                options: pixiv_opts,
                use_generic_prefix: false,
                use_embedded_ytdl: false,
            },
            custom_cli: CustomCliOptions::default(),
            streamlink: StreamlinkOptions::default(),
        },
        network: NetworkConfig {
            cookie_source: Some(CookieSource::InheritGlobal),
            cookie_profile_id: None,
            cookie_required: false,
            max_concurrency: 1,
            sleep_interval_sec: [2, 4],
            sleep_request_sec: None,
            sleep_429_sec: None,
            user_agent: None,
            proxy: None,
        },
        output: OutputConfig {
            subfolder: "Pixiv/{uploader}".to_string(),
            filename_template: "{id}_p{num}".to_string(),
            filename_suffix: String::new(),
            use_archive: true,
            archive_abort_after: None,
            max_items: None,
            inherit_filename_policy: false,
            filename_policy: Some(FilenamePolicy {
                folder_template: "Pixiv/{uploader}".to_string(),
                filename_template: "{id}_p{num}".to_string(),
                ..FilenamePolicy::default()
            }),
        },
        post_process: PostProcessConfig {
            ffmpeg_preset: FfmpegPreset::None,
            custom_ffmpeg_args: Vec::new(),
        },
    };

    let mut ig_opts = BTreeMap::new();
    ig_opts.insert(
        "include".to_string(),
        serde_json::json!("posts,reels,stories,highlights"),
    );
    ig_opts.insert("videos".to_string(), serde_json::json!(true));
    ig_opts.insert("previews".to_string(), serde_json::json!(false));

    let instagram = SiteProfile {
        schema_version: 1,
        id: "instagram".to_string(),
        name: "Instagram".to_string(),
        description: None,
        description_i18n: localized_map([
            (
                "ko",
                "이 프로파일의 기본 설정(동시 1개, 파일 간 대기 3~7초, API 요청 대기 6~12초, 429 대기 120초, 중복 20회 시 중단)은 Instagram 계정 차단·일시 제한(HTTP 429)을 피하기 위해 의도적으로 보수적으로 잡혀 있습니다.\n속도를 높이려면 위 대기 시간을 줄일 수 있지만 차단 위험이 커질 수 있으며, 대부분 게시물 수집에는 로그인 쿠키(cookies.txt)가 필요합니다.",
            ),
            (
                "en",
                "These defaults (max concurrency 1, file delay 3-7s, API request delay 6-12s, HTTP 429 backoff 120s, abort after 20 duplicates) are intentionally conservative to protect your account from Instagram rate limits and temporary blocks.\nYou can lower these delays for faster downloads at your own risk. Most content requires login cookies (cookies.txt).",
            ),
            (
                "ja",
                "このプロファイルの初期値（同時実行 1、ファイル間待機 3〜7秒、API リクエスト待機 6〜12秒、HTTP 429 バックオフ 120秒、20件連続重複で中断）は、Instagram のレート制限やアカウントの一時制限を防ぐため意図的に保守的に設定されています。\n高速化したい場合は待機時間を短くできますが、制限リスクが高まります。ほとんどの投稿の取得にはログイン Cookie (cookies.txt) が必要です。",
            ),
            (
                "zh-CN",
                "此配置的默认值（最大并发 1、文件间延迟 3-7 秒、API 请求延迟 6-12 秒、HTTP 429 退避 120 秒、连续跳过 20 次后中止）刻意采用保守设置，以避免触发 Instagram 速率限制或账号临时限制。\n如需更快下载可自行调低延迟（需自担风控风险）。大多数内容需要登录 Cookie (cookies.txt)。",
            ),
            (
                "zh-TW",
                "此設定檔的預設值（最大並行 1、檔案間延遲 3-7 秒、API 請求延遲 6-12 秒、HTTP 429 退避 120 秒、連續略過 20 次後中止）刻意採用保守設定，以避免觸發 Instagram 速率限制或帳號暫時限制。\n如需更快下載可自行調低延遲（需自負風控風險）。大多數內容需要登入 Cookie (cookies.txt)。",
            ),
        ]),
        enabled: true,
        match_patterns: vec![
            r"^https?://(www\.|m\.)?instagram\.com/.*".to_string(),
            r"^https?://instagr\.am/.*".to_string(),
        ],
        routing: SiteRouting {
            default_engine: EngineKind::GalleryDl,
            overrides: vec![RoutingOverride {
                pattern: "/(reel|reels|tv)/[^/?#]+".to_string(),
                engine: EngineKind::YtDlp,
            }],
        },
        engine_options: EngineOptions {
            yt_dlp: YtDlpOptions::default(),
            gallery_dl: GalleryDlOptions {
                extractor: "instagram".to_string(),
                options: ig_opts,
                use_generic_prefix: false,
                use_embedded_ytdl: false,
            },
            custom_cli: CustomCliOptions::default(),
            streamlink: StreamlinkOptions::default(),
        },
        network: NetworkConfig {
            cookie_source: Some(CookieSource::InheritGlobal),
            cookie_profile_id: None,
            cookie_required: true,
            max_concurrency: 1,
            sleep_interval_sec: [3, 7],
            sleep_request_sec: Some([6.0, 12.0]),
            sleep_429_sec: Some(120),
            user_agent: None,
            proxy: None,
        },
        output: OutputConfig {
            subfolder: "Instagram/{uploader}".to_string(),
            filename_template: "{date}_{id}_{num}".to_string(),
            filename_suffix: String::new(),
            use_archive: true,
            archive_abort_after: Some(20),
            max_items: None,
            inherit_filename_policy: false,
            filename_policy: Some(FilenamePolicy {
                folder_template: "Instagram/{uploader}".to_string(),
                filename_template: "{date}_{id}_{num}".to_string(),
                ..FilenamePolicy::default()
            }),
        },
        post_process: PostProcessConfig {
            ffmpeg_preset: FfmpegPreset::None,
            custom_ffmpeg_args: Vec::new(),
        },
    };

    let soop = SiteProfile {
        schema_version: 1,
        id: "soop".to_string(),
        name: "SOOP".to_string(),
        description: None,
        description_i18n: localized_map([
            (
                "ko",
                "설정 → Tools에서 streamlink를 설치/업데이트하면 고화질(1080p/원본)용 soop-grid-streamlink (AGPL-3.0) 플러그인이 Tools\\plugins\\soop_grid.py에 함께 다운로드되어 자동 적용됩니다.\n로그인 방송이나 비밀번호 방 녹화 시 아래 '추가 CLI 인자' 칸에 입력하세요.\n• 계정 로그인: --soop-username 아이디 --soop-password 비밀번호\n• 비밀번호 방: --soop-stream-password 방비밀번호\n(--soop-* 인자는 자동으로 --soop-grid-*로 변환되며, 비밀번호·토큰 값은 로그와 DB 기록에서 [REDACTED] 마스킹됩니다.)",
            ),
            (
                "en",
                "Installing/updating streamlink in Settings → Tools automatically downloads the companion soop-grid-streamlink plugin (AGPL-3.0) into Tools\\plugins\\soop_grid.py for high-quality Native Grid (1080p/original) recording.\nFor login-only streams or password-protected rooms, enter these flags in 'Extra CLI Args' below:\n• Account login: --soop-username YOUR_ID --soop-password YOUR_PW\n• Room password: --soop-stream-password ROOM_PW\n(--soop-* flags are auto-mapped to --soop-grid-*, and passwords/tokens are masked as [REDACTED] in logs and history.)",
            ),
            (
                "ja",
                "設定 → Tools で streamlink をインストール/更新すると、高画質 (1080p/オリジナル) 用の soop-grid-streamlink プラグイン (AGPL-3.0) が Tools\\plugins\\soop_grid.py に自動取得・適用されます。\nログイン限定配信やパスワード付き配信の場合は、下の「追加 CLI 引数」に入力してください。\n• アカウントログイン: --soop-username ID --soop-password PW\n• 配信パスワード: --soop-stream-password 部屋のパスワード\n（--soop-* は自動で --soop-grid-* に変換され、パスワードやトークンは [REDACTED] マスクされます。）",
            ),
            (
                "zh-CN",
                "在 设置 → Tools 中安装/更新 streamlink 时，会自动将支持 Native Grid 高清 (1080p/原画) 的 soop-grid-streamlink 插件 (AGPL-3.0) 下载到 Tools\\plugins\\soop_grid.py 并自动启用。\n录制需要登录或设密码的直播间时，请在下方「额外 CLI 参数」中填写：\n• 账号登录: --soop-username 账号 --soop-password 密码\n• 房间密码: --soop-stream-password 房间密码\n（--soop-* 会自动映射为 --soop-grid-*，密码和令牌会在日志与数据库中自动脱敏为 [REDACTED]。）",
            ),
            (
                "zh-TW",
                "在 設定 → Tools 中安裝/更新 streamlink 時，會自動將支援 Native Grid 高畫質 (1080p/原畫) 的 soop-grid-streamlink 外掛 (AGPL-3.0) 下載至 Tools\\plugins\\soop_grid.py 並自動啟用。\n錄製需要登入或設有密碼的直播間時，請在下方「額外 CLI 參數」中填寫：\n• 帳號登入: --soop-username 帳號 --soop-password 密碼\n• 房間密碼: --soop-stream-password 房間密碼\n（--soop-* 會自動對應為 --soop-grid-*，密碼與權杖會在日誌與資料庫中自動遮罩為 [REDACTED]。）",
            ),
        ]),
        enabled: true,
        match_patterns: vec![
            r"^https?://(www\.)?play\.sooplive\.(com|co\.kr)/.*".to_string(),
            r"^https?://(www\.)?play\.afreecatv\.com/.*".to_string(),
        ],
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
        network: NetworkConfig {
            cookie_source: Some(CookieSource::None),
            cookie_profile_id: None,
            cookie_required: false,
            max_concurrency: 1,
            sleep_interval_sec: [1, 3],
            sleep_request_sec: None,
            sleep_429_sec: None,
            user_agent: None,
            proxy: None,
        },
        output: OutputConfig {
            subfolder: "SOOP/{uploader}".to_string(),
            filename_template: "{date}_{title}_[{id}]".to_string(),
            filename_suffix: String::new(),
            use_archive: false,
            archive_abort_after: None,
            max_items: None,
            inherit_filename_policy: true,
            filename_policy: None,
        },
        post_process: PostProcessConfig {
            ffmpeg_preset: FfmpegPreset::None,
            custom_ffmpeg_args: Vec::new(),
        },
    };

    vec![youtube, x_twitter, pixiv, instagram, soop]
}

pub struct ProfileStore {
    app_data_dir: PathBuf,
    globals_path: PathBuf,
    sites_dir: PathBuf,
    globals: RwLock<GlobalDefaults>,
    profiles: RwLock<BTreeMap<String, SiteProfile>>,
}

fn resolve_download_root(raw_root: &str, app_data_dir: &Path) -> String {
    let trimmed = raw_root.trim();
    let p = Path::new(trimmed);
    let combined = if p.is_absolute() {
        p.to_path_buf()
    } else {
        let base = app_data_dir.parent().unwrap_or(app_data_dir);
        let stripped = trimmed
            .trim_start_matches(r".\")
            .trim_start_matches("./");
        if stripped.is_empty() || stripped == "." {
            base.join("downloads")
        } else {
            base.join(stripped)
        }
    };
    normalize_path_string(&combined)
}

fn resolve_single_binary(raw: &str, fallback: &str, app_data_dir: &Path) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return fallback.to_string();
    }
    let p = Path::new(trimmed);
    let base = app_data_dir.parent().unwrap_or(app_data_dir);
    if p.is_absolute() {
        if p.is_file() {
            return normalize_path_string(p);
        }
        // Portable relocation guard: if a previously saved absolute path no longer exists
        // (e.g. portable folder was moved to another drive/PC), prefer local `<exe_dir>/Tools/`.
        if !fallback.trim().is_empty() && Path::new(fallback).is_file() {
            return fallback.to_string();
        }
        return normalize_path_string(p);
    }

    let stripped = trimmed
        .trim_start_matches(r".\")
        .trim_start_matches("./");
    let direct = base.join(stripped);
    if direct.is_file() {
        return normalize_path_string(&direct);
    }
    let in_tools = base.join("Tools").join(stripped);
    if in_tools.is_file() {
        return normalize_path_string(&in_tools);
    }
    if !fallback.trim().is_empty() && Path::new(fallback).is_file() {
        return fallback.to_string();
    }
    normalize_path_string(&direct)
}

fn resolve_binary_paths(binaries: &mut BinaryPaths, app_data_dir: &Path) {
    let detected = detect_tools_binaries(app_data_dir);
    binaries.yt_dlp = resolve_single_binary(&binaries.yt_dlp, &detected.yt_dlp, app_data_dir);
    binaries.gallery_dl =
        resolve_single_binary(&binaries.gallery_dl, &detected.gallery_dl, app_data_dir);
    binaries.ffmpeg = resolve_single_binary(&binaries.ffmpeg, &detected.ffmpeg, app_data_dir);
    binaries.ffprobe = resolve_single_binary(&binaries.ffprobe, &detected.ffprobe, app_data_dir);
    if binaries.streamlink.trim().is_empty() {
        if !detected.streamlink.trim().is_empty() {
            binaries.streamlink = detected.streamlink;
        }
    } else {
        binaries.streamlink =
            resolve_single_binary(&binaries.streamlink, &detected.streamlink, app_data_dir);
    }
}

/// Converts an absolute path inside `<portable_root>` (`app_data_dir.parent()`) into a
/// portable relative path (`.\downloads`, `.\Tools\yt-dlp.exe`) for disk persistence.
/// Paths outside `<portable_root>` (user-selected external folders/binaries) stay absolute.
pub fn make_portable_relative(raw: &str, app_data_dir: &Path) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || !Path::new(trimmed).is_absolute() {
        return trimmed.to_string();
    }
    let Some(base) = app_data_dir.parent() else {
        return trimmed.to_string();
    };
    let norm_base = normalize_path_string(base);
    let norm_path = normalize_path_string(Path::new(trimmed));
    let base_cmp = norm_base.trim_end_matches(['\\', '/']);

    #[cfg(windows)]
    let matches = {
        let lb = base_cmp.to_ascii_lowercase();
        let lp = norm_path.to_ascii_lowercase();
        lp == lb || lp.starts_with(&format!("{lb}\\")) || lp.starts_with(&format!("{lb}/"))
    };
    #[cfg(not(windows))]
    let matches = {
        norm_path == base_cmp || norm_path.starts_with(&format!("{base_cmp}/"))
    };

    if matches {
        let rest = norm_path[base_cmp.len()..].trim_start_matches(['\\', '/']);
        if rest.is_empty() {
            ".".to_string()
        } else if cfg!(windows) {
            format!(r".\{}", rest.replace('/', r"\"))
        } else {
            format!("./{}", rest.replace('\\', "/"))
        }
    } else {
        trimmed.to_string()
    }
}

fn prepare_globals_for_disk(globals: &GlobalDefaults, app_data_dir: &Path) -> GlobalDefaults {
    let mut disk = globals.clone();
    disk.download_root = make_portable_relative(&disk.download_root, app_data_dir);
    disk.binaries.yt_dlp = make_portable_relative(&disk.binaries.yt_dlp, app_data_dir);
    disk.binaries.gallery_dl = make_portable_relative(&disk.binaries.gallery_dl, app_data_dir);
    disk.binaries.ffmpeg = make_portable_relative(&disk.binaries.ffmpeg, app_data_dir);
    disk.binaries.ffprobe = make_portable_relative(&disk.binaries.ffprobe, app_data_dir);
    if !disk.binaries.streamlink.trim().is_empty() {
        disk.binaries.streamlink = make_portable_relative(&disk.binaries.streamlink, app_data_dir);
    }
    disk
}

fn resolve_globals_in_memory(g: &mut GlobalDefaults, app_data_dir: &Path) {
    if !Path::new(g.download_root.trim()).is_absolute() {
        g.download_root = resolve_download_root(&g.download_root, app_data_dir);
    }
    resolve_binary_paths(&mut g.binaries, app_data_dir);
}

impl ProfileStore {
    pub fn open(app_data_dir: &Path) -> CoreResult<Self> {
        let sites_dir = app_data_dir.join("sites");
        fs::create_dir_all(&sites_dir)?;

        let globals_path = app_data_dir.join("global_defaults.json");
        let globals = if globals_path.is_file() {
            let raw = fs::read_to_string(&globals_path)?;
            let text = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
            let mut g = serde_json::from_str::<GlobalDefaults>(text).map_err(|e| {
                CoreError::Config(format!("failed to parse global_defaults.json: {e}"))
            })?;
            resolve_globals_in_memory(&mut g, app_data_dir);
            g
        } else {
            let download_root = app_data_dir
                .parent()
                .map(|p| p.join("downloads"))
                .unwrap_or_else(|| app_data_dir.join("downloads"));
            let detected = detect_tools_binaries(app_data_dir);
            let mut defaults = GlobalDefaults {
                download_root: normalize_path_string(&download_root),
                binaries: detected,
                ..GlobalDefaults::default()
            };
            resolve_globals_in_memory(&mut defaults, app_data_dir);
            let disk_copy = prepare_globals_for_disk(&defaults, app_data_dir);
            let json = serde_json::to_string_pretty(&disk_copy)
                .map_err(|e| CoreError::Internal(e.to_string()))?;
            fs::write(&globals_path, json)?;
            defaults
        };

        let store = Self {
            app_data_dir: app_data_dir.to_path_buf(),
            globals_path,
            sites_dir,
            globals: RwLock::new(globals),
            profiles: RwLock::new(BTreeMap::new()),
        };

        store.reload()?;
        if store.list_profiles().is_empty() {
            store.ensure_default_profiles()?;
        }
        Ok(store)
    }

    pub fn app_data_dir(&self) -> &Path {
        &self.app_data_dir
    }

    pub fn sites_dir(&self) -> &Path {
        &self.sites_dir
    }

    pub fn get_globals(&self) -> GlobalDefaults {
        self.globals.read().expect("globals lock poisoned").clone()
    }

    pub fn update_globals(&self, mut next: GlobalDefaults) -> CoreResult<GlobalDefaults> {
        next.schema_version = 1;
        if next.global_max_concurrency == 0 {
            next.global_max_concurrency = 1;
        }
        if next.default_site_concurrency == 0 {
            next.default_site_concurrency = 1;
        }
        if next.default_sleep_interval_sec[0] > next.default_sleep_interval_sec[1] {
            next.default_sleep_interval_sec.swap(0, 1);
        }
        if next.download_root.trim().is_empty() {
            return Err(CoreError::Validation(
                "download_root cannot be empty".to_string(),
            ));
        }
        next.default_cookie_profile_id = next
            .default_cookie_profile_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        if let Some(cid) = next.default_cookie_profile_id.as_deref() {
            validate_identifier(cid, "default_cookie_profile_id")?;
        }
        next.default_sub_langs = if next.default_sub_langs.trim().is_empty() {
            default_sub_langs()
        } else {
            next.default_sub_langs.trim().to_string()
        };
        next.default_impersonate = normalize_impersonate_opt(next.default_impersonate.as_deref());
        next.default_pot_provider_args = next
            .default_pot_provider_args
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        resolve_globals_in_memory(&mut next, &self.app_data_dir);

        let disk_copy = prepare_globals_for_disk(&next, &self.app_data_dir);
        let json = serde_json::to_string_pretty(&disk_copy)
            .map_err(|e| CoreError::Internal(e.to_string()))?;
        fs::write(&self.globals_path, json)?;
        *self.globals.write().expect("globals lock poisoned") = next.clone();
        Ok(next)
    }

    pub fn list_profiles(&self) -> Vec<SiteProfile> {
        self.profiles
            .read()
            .expect("profiles lock poisoned")
            .values()
            .cloned()
            .collect()
    }

    pub fn get_profile(&self, id: &str) -> CoreResult<SiteProfile> {
        self.profiles
            .read()
            .expect("profiles lock poisoned")
            .get(id)
            .cloned()
            .ok_or_else(|| CoreError::NotFound(format!("site profile '{id}' not found")))
    }

    pub fn upsert_profile(&self, mut profile: SiteProfile) -> CoreResult<SiteProfile> {
        profile.schema_version = 1;
        profile.id = profile.id.trim().to_string();
        validate_site_profile(&profile)?;

        let dir = self.sites_dir.join(&profile.id);
        fs::create_dir_all(&dir)?;
        let path = dir.join("profile.json");
        let json = serde_json::to_string_pretty(&profile)
            .map_err(|e| CoreError::Internal(e.to_string()))?;
        fs::write(&path, json)?;

        self.profiles
            .write()
            .expect("profiles lock poisoned")
            .insert(profile.id.clone(), profile.clone());
        Ok(profile)
    }

    pub fn delete_profile(&self, id: &str) -> CoreResult<()> {
        validate_identifier(id, "site profile id")?;
        let dir = self.sites_dir.join(id);
        if dir.is_dir() {
            fs::remove_dir_all(&dir)?;
        }
        let removed = self
            .profiles
            .write()
            .expect("profiles lock poisoned")
            .remove(id);
        if removed.is_none() && !dir.exists() {
            return Err(CoreError::NotFound(format!("site profile '{id}' not found")));
        }
        Ok(())
    }

    pub fn reload(&self) -> CoreResult<Vec<SiteProfile>> {
        let mut loaded = BTreeMap::new();
        if self.sites_dir.is_dir() {
            for entry in fs::read_dir(&self.sites_dir)? {
                let entry = entry?;
                let path = entry.path();
                if !path.is_dir() {
                    continue;
                }
                let profile_path = path.join("profile.json");
                if !profile_path.is_file() {
                    continue;
                }
                let raw = fs::read_to_string(&profile_path)?;
                let text = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
                let profile = serde_json::from_str::<SiteProfile>(text).map_err(|e| {
                    CoreError::Config(format!(
                        "failed to parse {}: {e}",
                        profile_path.display()
                    ))
                })?;
                validate_site_profile(&profile)?;
                loaded.insert(profile.id.clone(), profile);
            }
        }
        if self.globals_path.is_file() {
            let raw = fs::read_to_string(&self.globals_path)?;
            let text = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
            if let Ok(mut g) = serde_json::from_str::<GlobalDefaults>(text) {
                resolve_globals_in_memory(&mut g, &self.app_data_dir);
                *self.globals.write().expect("globals lock poisoned") = g;
            }
        }
        let list: Vec<SiteProfile> = loaded.values().cloned().collect();
        *self.profiles.write().expect("profiles lock poisoned") = loaded;
        Ok(list)
    }

    pub fn ensure_default_profiles(&self) -> CoreResult<Vec<SiteProfile>> {
        let mut created = Vec::new();
        for profile in default_sample_profiles() {
            let path = self.sites_dir.join(&profile.id).join("profile.json");
            if !path.is_file() {
                created.push(self.upsert_profile(profile)?);
            }
        }
        Ok(created)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_and_loads_external_language_packs_with_bom() {
        let tmp = tempfile::tempdir().unwrap();
        let app_data = tmp.path().join("app_data");
        let lang_dir = tmp.path().join("lang");
        fs::create_dir_all(&app_data).unwrap();
        fs::create_dir_all(&lang_dir).unwrap();

        fs::write(
            lang_dir.join("en.json"),
            r#"{"_meta":{"code":"en","name":"English"},"top.download":"Download"}"#,
        )
        .unwrap();
        fs::write(
            lang_dir.join("ko.json"),
            "\u{feff}{\"_meta\":{\"code\":\"ko\",\"name\":\"한국어\"},\"top.download\":\"다운로드\"}",
        )
        .unwrap();
        fs::write(
            lang_dir.join("ja.json"),
            r#"{"_meta":{"code":"ja","name":"日本語"},"top.download":"ダウンロード"}"#,
        )
        .unwrap();

        let packs = list_language_packs(&app_data);
        let codes: Vec<&str> = packs.iter().map(|p| p.code.as_str()).collect();
        assert_eq!(codes, vec!["ko", "en", "ja"]);

        let ko = load_language_pack(&app_data, "ko").unwrap();
        assert_eq!(ko.get("top.download").and_then(|v| v.as_str()), Some("다운로드"));

        let ja = load_language_pack(&app_data, "ja").unwrap();
        assert_eq!(ja.get("top.download").and_then(|v| v.as_str()), Some("ダウンロード"));

        assert!(load_language_pack(&app_data, "../evil").is_err());
    }
}
