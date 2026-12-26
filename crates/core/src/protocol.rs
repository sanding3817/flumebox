use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::profile::{GlobalDefaults, SiteProfile};

pub const PROTOCOL_VERSION: u32 = 1;

pub fn default_protocol_version() -> u32 {
    PROTOCOL_VERSION
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub enum EngineKind {
    #[serde(rename = "yt-dlp")]
    YtDlp,
    #[serde(rename = "gallery-dl")]
    GalleryDl,
    #[serde(rename = "custom_cli")]
    CustomCli,
    #[serde(rename = "streamlink")]
    Streamlink,
}

impl EngineKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            EngineKind::YtDlp => "yt-dlp",
            EngineKind::GalleryDl => "gallery-dl",
            EngineKind::CustomCli => "custom_cli",
            EngineKind::Streamlink => "streamlink",
        }
    }
}

impl std::fmt::Display for EngineKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for EngineKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "yt-dlp" | "ytdlp" | "yt_dlp" => Ok(EngineKind::YtDlp),
            "gallery-dl" | "gallerydl" | "gallery_dl" => Ok(EngineKind::GalleryDl),
            "custom_cli" | "custom-cli" | "custom" => Ok(EngineKind::CustomCli),
            "streamlink" => Ok(EngineKind::Streamlink),
            other => Err(format!("unknown engine kind: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum JobStatus {
    Queued,
    Analyzing,
    Running,
    PostProcessing,
    Paused,
    Completed,
    Failed,
    Cancelled,
}

impl JobStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            JobStatus::Queued => "queued",
            JobStatus::Analyzing => "analyzing",
            JobStatus::Running => "running",
            JobStatus::PostProcessing => "post_processing",
            JobStatus::Paused => "paused",
            JobStatus::Completed => "completed",
            JobStatus::Failed => "failed",
            JobStatus::Cancelled => "cancelled",
        }
    }

    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            JobStatus::Completed | JobStatus::Failed | JobStatus::Cancelled
        )
    }
}

impl std::str::FromStr for JobStatus {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "queued" => Ok(JobStatus::Queued),
            "analyzing" => Ok(JobStatus::Analyzing),
            "running" => Ok(JobStatus::Running),
            "post_processing" => Ok(JobStatus::PostProcessing),
            "paused" => Ok(JobStatus::Paused),
            "completed" => Ok(JobStatus::Completed),
            "failed" => Ok(JobStatus::Failed),
            "cancelled" | "canceled" => Ok(JobStatus::Cancelled),
            other => Err(format!("unknown job status: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum JobControlAction {
    Pause,
    Resume,
    GracefulStop,
    ForceKill,
    Retry,
    CheckUpdates,
}

impl std::str::FromStr for JobControlAction {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "pause" => Ok(JobControlAction::Pause),
            "resume" => Ok(JobControlAction::Resume),
            "graceful_stop" | "graceful-stop" | "stop" => Ok(JobControlAction::GracefulStop),
            "force_kill" | "force-kill" | "kill" => Ok(JobControlAction::ForceKill),
            "retry" => Ok(JobControlAction::Retry),
            "check_updates" | "check-updates" | "update" => Ok(JobControlAction::CheckUpdates),
            other => Err(format!("unknown control action: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum CookieStatus {
    Valid,
    ExpiringSoon,
    Expired,
    Invalid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CookieSource {
    /// Inherit `GlobalDefaults.default_cookie_profile_id`.
    InheritGlobal,
    /// Use this site profile's dedicated `cookie_profile_id`.
    Custom,
    /// Explicitly disable cookies for this site profile.
    None,
}

impl Default for CookieSource {
    fn default() -> Self {
        CookieSource::InheritGlobal
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FfmpegPreset {
    None,
    Mp4Faststart,
    RemuxMkv,
    ExtractAudioMp3,
    Custom,
}

impl Default for FfmpegPreset {
    fn default() -> Self {
        FfmpegPreset::None
    }
}

impl std::str::FromStr for FfmpegPreset {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "none" | "" => Ok(FfmpegPreset::None),
            "mp4_faststart" | "mp4-faststart" => Ok(FfmpegPreset::Mp4Faststart),
            "remux_mkv" | "remux-mkv" => Ok(FfmpegPreset::RemuxMkv),
            "extract_audio_mp3" | "extract-audio-mp3" | "mp3" => Ok(FfmpegPreset::ExtractAudioMp3),
            "custom" => Ok(FfmpegPreset::Custom),
            other => Err(format!("unknown ffmpeg preset: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum QualityPreset {
    Inherit,
    Best,
    P2160,
    P1440,
    P1080,
    P720,
    P480,
    AudioOnly,
    Custom,
}

impl Default for QualityPreset {
    fn default() -> Self {
        QualityPreset::Inherit
    }
}

impl QualityPreset {
    pub fn as_str(&self) -> &'static str {
        match self {
            QualityPreset::Inherit => "inherit",
            QualityPreset::Best => "best",
            QualityPreset::P2160 => "p2160",
            QualityPreset::P1440 => "p1440",
            QualityPreset::P1080 => "p1080",
            QualityPreset::P720 => "p720",
            QualityPreset::P480 => "p480",
            QualityPreset::AudioOnly => "audio_only",
            QualityPreset::Custom => "custom",
        }
    }

    pub fn resolution_limit(&self) -> Option<u32> {
        match self {
            QualityPreset::P2160 => Some(2160),
            QualityPreset::P1440 => Some(1440),
            QualityPreset::P1080 => Some(1080),
            QualityPreset::P720 => Some(720),
            QualityPreset::P480 => Some(480),
            _ => None,
        }
    }
}

impl std::fmt::Display for QualityPreset {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for QualityPreset {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "inherit" | "" => Ok(QualityPreset::Inherit),
            "best" => Ok(QualityPreset::Best),
            "p2160" | "2160" | "2160p" | "4k" => Ok(QualityPreset::P2160),
            "p1440" | "1440" | "1440p" | "2k" => Ok(QualityPreset::P1440),
            "p1080" | "1080" | "1080p" => Ok(QualityPreset::P1080),
            "p720" | "720" | "720p" => Ok(QualityPreset::P720),
            "p480" | "480" | "480p" => Ok(QualityPreset::P480),
            "audio_only" | "audio-only" | "audio" => Ok(QualityPreset::AudioOnly),
            "custom" => Ok(QualityPreset::Custom),
            other => Err(format!("unknown quality preset: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PreferredCodec {
    Auto,
    H264Mp4,
    Av1,
    Vp9,
}

impl Default for PreferredCodec {
    fn default() -> Self {
        PreferredCodec::Auto
    }
}

impl PreferredCodec {
    pub fn as_str(&self) -> &'static str {
        match self {
            PreferredCodec::Auto => "auto",
            PreferredCodec::H264Mp4 => "h264_mp4",
            PreferredCodec::Av1 => "av1",
            PreferredCodec::Vp9 => "vp9",
        }
    }

    pub fn sort_expr(&self) -> Option<&'static str> {
        match self {
            PreferredCodec::Auto => None,
            PreferredCodec::H264Mp4 => Some("vcodec:h264,ext:mp4:m4a"),
            PreferredCodec::Av1 => Some("vcodec:av01"),
            PreferredCodec::Vp9 => Some("vcodec:vp9"),
        }
    }
}

impl std::fmt::Display for PreferredCodec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for PreferredCodec {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" | "" => Ok(PreferredCodec::Auto),
            "h264_mp4" | "h264-mp4" | "h264" | "avc" => Ok(PreferredCodec::H264Mp4),
            "av1" | "av01" => Ok(PreferredCodec::Av1),
            "vp9" => Ok(PreferredCodec::Vp9),
            other => Err(format!("unknown preferred codec: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AudioFormat {
    Best,
    Mp3,
    M4a,
    Opus,
    Flac,
}

impl Default for AudioFormat {
    fn default() -> Self {
        AudioFormat::Best
    }
}

impl AudioFormat {
    pub fn as_str(&self) -> &'static str {
        match self {
            AudioFormat::Best => "best",
            AudioFormat::Mp3 => "mp3",
            AudioFormat::M4a => "m4a",
            AudioFormat::Opus => "opus",
            AudioFormat::Flac => "flac",
        }
    }
}

impl std::fmt::Display for AudioFormat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for AudioFormat {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "best" | "" => Ok(AudioFormat::Best),
            "mp3" => Ok(AudioFormat::Mp3),
            "m4a" => Ok(AudioFormat::M4a),
            "opus" => Ok(AudioFormat::Opus),
            "flac" => Ok(AudioFormat::Flac),
            other => Err(format!("unknown audio format: {other}")),
        }
    }
}

/// Lossless original audio stream selection preference (`yt-dlp -S`, zero re-encoding).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AudioQuality {
    /// Highest available original audio stream (e.g. Opus ~160k / AAC ~128-256k).
    Best,
    /// Prefer original M4A/AAC stream for maximum device compatibility without transcoding.
    AacM4a,
    /// Target original audio stream around ~128 kbps.
    Abr128,
    /// Target smaller original audio stream around ~64 kbps (podcasts/speech).
    Abr64,
}

impl Default for AudioQuality {
    fn default() -> Self {
        AudioQuality::Best
    }
}

impl AudioQuality {
    pub fn as_str(&self) -> &'static str {
        match self {
            AudioQuality::Best => "best",
            AudioQuality::AacM4a => "aac_m4a",
            AudioQuality::Abr128 => "abr128",
            AudioQuality::Abr64 => "abr64",
        }
    }

    pub fn sort_expr(&self) -> Option<&'static str> {
        match self {
            AudioQuality::Best => None,
            AudioQuality::AacM4a => Some("aext:m4a,acodec:aac"),
            AudioQuality::Abr128 => Some("abr:128"),
            AudioQuality::Abr64 => Some("abr:64"),
        }
    }
}

impl std::fmt::Display for AudioQuality {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for AudioQuality {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "best" | "auto" | "" => Ok(AudioQuality::Best),
            "aac_m4a" | "aac-m4a" | "aac" | "m4a" => Ok(AudioQuality::AacM4a),
            "abr128" | "128" | "128k" => Ok(AudioQuality::Abr128),
            "abr64" | "64" | "64k" => Ok(AudioQuality::Abr64),
            other => Err(format!("unknown audio quality: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EmojiPolicy {
    Keep,
    Remove,
    ReplaceUnderscore,
}

impl Default for EmojiPolicy {
    fn default() -> Self {
        EmojiPolicy::Keep
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ForbiddenCharPolicy {
    Fullwidth,
    Underscore,
    Remove,
}

impl Default for ForbiddenCharPolicy {
    fn default() -> Self {
        ForbiddenCharPolicy::Fullwidth
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConflictPolicy {
    Skip,
    AutoRename,
    Overwrite,
}

impl Default for ConflictPolicy {
    fn default() -> Self {
        ConflictPolicy::Skip
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FilenamePolicy {
    #[serde(default = "default_folder_template")]
    pub folder_template: String,
    #[serde(default = "default_common_filename_template")]
    pub filename_template: String,
    #[serde(default = "default_max_title_length")]
    pub max_title_length: usize,
    #[serde(default)]
    pub emoji_policy: EmojiPolicy,
    #[serde(default)]
    pub forbidden_char_policy: ForbiddenCharPolicy,
    #[serde(default)]
    pub conflict_policy: ConflictPolicy,
    #[serde(default)]
    pub filename_suffix: String,
    #[serde(default = "default_split_media_folders")]
    pub split_media_folders: bool,
}

fn default_folder_template() -> String {
    "{site}/{playlist_or_uploader}".to_string()
}

fn default_common_filename_template() -> String {
    "{date}_{title}_[{id}]".to_string()
}

fn default_max_title_length() -> usize {
    120
}

fn default_split_media_folders() -> bool {
    true
}

impl Default for FilenamePolicy {
    fn default() -> Self {
        Self {
            folder_template: default_folder_template(),
            filename_template: default_common_filename_template(),
            max_title_length: default_max_title_length(),
            emoji_policy: EmojiPolicy::Keep,
            forbidden_char_policy: ForbiddenCharPolicy::Fullwidth,
            conflict_policy: ConflictPolicy::Skip,
            filename_suffix: String::new(),
            split_media_folders: default_split_media_folders(),
        }
    }
}

/// yt-dlp update channel used with `yt-dlp --update-to <channel>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum YtDlpUpdateChannel {
    Stable,
    Nightly,
    Master,
}

impl Default for YtDlpUpdateChannel {
    fn default() -> Self {
        YtDlpUpdateChannel::Nightly
    }
}

impl YtDlpUpdateChannel {
    pub fn as_str(&self) -> &'static str {
        match self {
            YtDlpUpdateChannel::Stable => "stable",
            YtDlpUpdateChannel::Nightly => "nightly",
            YtDlpUpdateChannel::Master => "master",
        }
    }
}

impl std::fmt::Display for YtDlpUpdateChannel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for YtDlpUpdateChannel {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "stable" | "release" => Ok(YtDlpUpdateChannel::Stable),
            "nightly" | "" => Ok(YtDlpUpdateChannel::Nightly),
            "master" => Ok(YtDlpUpdateChannel::Master),
            other => Err(format!("unknown yt-dlp update channel: {other}")),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct LanguagePackInfo {
    pub code: String,
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CloseBehavior {
    Ask,
    MinimizeToTray,
    Exit,
}

impl Default for CloseBehavior {
    fn default() -> Self {
        CloseBehavior::Ask
    }
}

/// gallery-dl update channel (Codeberg stable releases vs GitHub gdl-org/builds nightly).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GalleryDlUpdateChannel {
    Stable,
    Nightly,
}

impl Default for GalleryDlUpdateChannel {
    fn default() -> Self {
        GalleryDlUpdateChannel::Stable
    }
}

impl GalleryDlUpdateChannel {
    pub fn as_str(&self) -> &'static str {
        match self {
            GalleryDlUpdateChannel::Stable => "stable",
            GalleryDlUpdateChannel::Nightly => "nightly",
        }
    }
}

impl std::fmt::Display for GalleryDlUpdateChannel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for GalleryDlUpdateChannel {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "stable" | "release" | "" => Ok(GalleryDlUpdateChannel::Stable),
            "nightly" | "dev" | "master" => Ok(GalleryDlUpdateChannel::Nightly),
            other => Err(format!("unknown gallery-dl update channel: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RoutingSource {
    SiteProfileOverride,
    SiteProfileDefault,
    Heuristic,
    GenericFallback,
    ManualOverride,
    AutoSwitchedLiveFromStart,
    AutoSwitchedUnsupportedSite,
}

impl RoutingSource {
    pub fn badge_label(&self) -> Option<&'static str> {
        match self {
            RoutingSource::AutoSwitchedLiveFromStart => Some("yt-dlp (라이브 처음부터)"),
            RoutingSource::AutoSwitchedUnsupportedSite => Some("yt-dlp (미지원 강제)"),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ApiError {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct InspectUrlRequest {
    #[serde(default = "default_protocol_version")]
    pub v: u32,
    pub url: String,
    #[serde(default)]
    pub site_profile_id: Option<String>,
    #[serde(default)]
    pub engine_override: Option<EngineKind>,
    #[serde(default)]
    pub force_generic: bool,
    #[serde(default)]
    pub unsupported_site_mode: bool,
    #[serde(default)]
    pub custom_referer: Option<String>,
    #[serde(default)]
    pub live_from_start: bool,
    #[serde(default)]
    pub impersonate: Option<String>,
    #[serde(default)]
    pub pot_provider_args: Option<String>,
    #[serde(default)]
    pub extractor_args: Option<String>,
    #[serde(default)]
    pub cookie_profile_id: Option<String>,
    #[serde(default)]
    pub user_agent: Option<String>,
    #[serde(default)]
    pub proxy: Option<String>,
    /// When false, performs fast offline routing preview without invoking external CLI.
    #[serde(default = "default_true")]
    pub fetch_metadata: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MediaFormatInfo {
    pub format_id: String,
    #[serde(default)]
    pub ext: Option<String>,
    #[serde(default)]
    pub resolution: Option<String>,
    #[serde(default)]
    pub fps: Option<f64>,
    #[serde(default)]
    pub vcodec: Option<String>,
    #[serde(default)]
    pub acodec: Option<String>,
    #[serde(default)]
    pub filesize: Option<u64>,
    #[serde(default)]
    pub filesize_approx: Option<u64>,
    #[serde(default)]
    pub tbr: Option<f64>,
    #[serde(default)]
    pub has_video: bool,
    #[serde(default)]
    pub has_audio: bool,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct InspectUrlResponse {
    #[serde(default = "default_protocol_version")]
    pub v: u32,
    pub url: String,
    #[serde(default)]
    pub site_profile_id: Option<String>,
    #[serde(default)]
    pub site_profile_name: Option<String>,
    pub engine: EngineKind,
    pub routing_source: RoutingSource,
    #[serde(default)]
    pub routing_badge: Option<String>,
    #[serde(default)]
    pub auto_switched_from: Option<EngineKind>,
    pub force_generic: bool,
    pub estimated_output_dir: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub uploader: Option<String>,
    #[serde(default)]
    pub thumbnail_url: Option<String>,
    #[serde(default)]
    pub duration_sec: Option<f64>,
    #[serde(default)]
    pub item_count: Option<u64>,
    #[serde(default)]
    pub formats: Vec<MediaFormatInfo>,
    #[serde(default)]
    pub cookie_profile_id: Option<String>,
    #[serde(default)]
    pub cookie_required: bool,
    #[serde(default)]
    pub cookie_warning: Option<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct EnqueueDownloadRequest {
    #[serde(default = "default_protocol_version")]
    pub v: u32,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub urls: Vec<String>,
    #[serde(default)]
    pub site_profile_id: Option<String>,
    #[serde(default)]
    pub engine_override: Option<EngineKind>,
    #[serde(default)]
    pub extractor_args: Option<String>,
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
    pub ignore_archive: bool,
    #[serde(default)]
    pub output_dir: Option<String>,
    #[serde(default)]
    pub filename_suffix: Option<String>,
    #[serde(default)]
    pub ffmpeg_preset: Option<FfmpegPreset>,
    #[serde(default)]
    pub custom_ffmpeg_args: Option<Vec<String>>,
    #[serde(default)]
    pub cookie_profile_id: Option<String>,
    #[serde(default)]
    pub user_agent: Option<String>,
    #[serde(default)]
    pub proxy: Option<String>,
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub quality_preset: Option<QualityPreset>,
    #[serde(default)]
    pub preferred_codec: Option<PreferredCodec>,
    #[serde(default)]
    pub audio_quality: Option<AudioQuality>,
    #[serde(default)]
    pub audio_format: Option<AudioFormat>,
    #[serde(default)]
    pub custom_format_expr: Option<String>,
    #[serde(default)]
    pub max_items: Option<u32>,
    #[serde(default)]
    pub date_after: Option<String>,
    #[serde(default)]
    pub title_hint: Option<String>,
    #[serde(default)]
    pub uploader_hint: Option<String>,
    #[serde(default)]
    pub extra_args: Option<Vec<String>>,
}

impl EnqueueDownloadRequest {
    pub fn collect_urls(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(u) = &self.url {
            let trimmed = u.trim();
            if !trimmed.is_empty() {
                out.push(trimmed.to_string());
            }
        }
        for u in &self.urls {
            let trimmed = u.trim();
            if !trimmed.is_empty() {
                out.push(trimmed.to_string());
            }
        }
        out
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct EnqueuedJobRef {
    pub job_id: String,
    pub url: String,
    #[serde(default)]
    pub site_profile_id: Option<String>,
    pub engine: EngineKind,
    pub routing_source: RoutingSource,
    #[serde(default)]
    pub routing_badge: Option<String>,
    #[serde(default)]
    pub auto_switched_from: Option<EngineKind>,
    pub force_generic: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct EnqueueDownloadResponse {
    #[serde(default = "default_protocol_version")]
    pub v: u32,
    pub job_id: String,
    pub job_ids: Vec<String>,
    pub jobs: Vec<EnqueuedJobRef>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct ListJobsFilter {
    #[serde(default = "default_protocol_version")]
    pub v: u32,
    #[serde(default)]
    pub status: Option<JobStatus>,
    #[serde(default)]
    pub site_profile_id: Option<String>,
    #[serde(default)]
    pub engine: Option<EngineKind>,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct JobSummary {
    pub job_id: String,
    pub url: String,
    #[serde(default)]
    pub site_profile_id: Option<String>,
    pub engine: EngineKind,
    pub routing_source: RoutingSource,
    pub force_generic: bool,
    pub status: JobStatus,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub thumbnail_url: Option<String>,
    #[serde(default)]
    pub quality_label: Option<String>,
    #[serde(default)]
    pub progress: Option<ProgressPayload>,
    pub current_stage: String,
    pub output_dir: String,
    #[serde(default)]
    pub saved_files: Vec<String>,
    #[serde(default)]
    pub skipped_count: u64,
    #[serde(default)]
    pub command_line: Option<String>,
    #[serde(default)]
    pub error_message: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default)]
    pub completed_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ListJobsResponse {
    #[serde(default = "default_protocol_version")]
    pub v: u32,
    pub jobs: Vec<JobSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct JobLogEntry {
    pub timestamp: String,
    pub stream: String,
    pub line: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct JobLogsResponse {
    #[serde(default = "default_protocol_version")]
    pub v: u32,
    pub job_id: String,
    #[serde(default)]
    pub command_line: Option<String>,
    pub entries: Vec<JobLogEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ControlJobRequest {
    #[serde(default = "default_protocol_version")]
    pub v: u32,
    pub job_id: String,
    pub action: JobControlAction,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ControlJobResponse {
    #[serde(default = "default_protocol_version")]
    pub v: u32,
    pub job_id: String,
    pub action: JobControlAction,
    pub status: JobStatus,
    #[serde(default)]
    pub new_job_id: Option<String>,
    pub message: String,
}

/// Public cookie profile metadata only. Raw cookie values and session tokens
/// are strictly never serialized in any API, CLI, GUI, or MCP response.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CookieProfileSummary {
    pub id: String,
    pub filename: String,
    pub domains: Vec<String>,
    pub cookie_count: usize,
    #[serde(default)]
    pub earliest_expiry: Option<String>,
    #[serde(default)]
    pub latest_expiry: Option<String>,
    #[serde(default)]
    pub representative_expiry: Option<String>,
    pub status: CookieStatus,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct UpsertCookieProfileRequest {
    #[serde(default = "default_protocol_version")]
    pub v: u32,
    pub id: String,
    pub filename: String,
    pub netscape_content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ImportProfileCookieRequest {
    #[serde(default = "default_protocol_version")]
    pub v: u32,
    pub profile_id: String,
    pub file_path: String,
    #[serde(default = "default_true")]
    pub filter_by_profile_domains: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ImportProfileCookieResponse {
    #[serde(default = "default_protocol_version")]
    pub v: u32,
    pub profile: SiteProfile,
    pub cookie_summary: CookieProfileSummary,
    #[serde(default)]
    pub filtered_domains: Vec<String>,
    #[serde(default)]
    pub original_cookie_count: usize,
}

/// Write-only browser extension cookie sync request (local HTTP RPC only; never exposed to MCP).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SyncBrowserCookiesRequest {
    #[serde(default = "default_protocol_version")]
    pub v: u32,
    #[serde(default)]
    pub domain: Option<String>,
    #[serde(default)]
    pub cookie_profile_id: Option<String>,
    pub netscape_content: String,
    #[serde(default)]
    pub one_time: bool,
}

/// Safe metadata response for `sync_browser_cookies` (never echoes raw cookie values).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SyncBrowserCookiesResponse {
    #[serde(default = "default_protocol_version")]
    pub v: u32,
    pub cookie_profile_id: String,
    pub cookie_summary: CookieProfileSummary,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AppPathsInfo {
    #[serde(default)]
    pub app_version: String,
    pub app_data_dir: String,
    pub sites_dir: String,
    pub cookies_dir: String,
    pub archives_dir: String,
    pub db_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct EngineStatusInfo {
    pub name: String,
    pub path: String,
    pub available: bool,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub channel: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct EngineUpdateResult {
    pub name: String,
    pub updated: bool,
    #[serde(default)]
    pub previous_version: Option<String>,
    #[serde(default)]
    pub latest_version: Option<String>,
    #[serde(default)]
    pub channel: Option<String>,
    #[serde(default)]
    pub download_url: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct AppUpdateInfo {
    #[serde(default)]
    pub current_version: String,
    #[serde(default)]
    pub latest_version: Option<String>,
    #[serde(default)]
    pub update_available: bool,
    #[serde(default)]
    pub release_url: Option<String>,
    #[serde(default)]
    pub release_notes: Option<String>,
    #[serde(default)]
    pub asset_name: Option<String>,
    #[serde(default)]
    pub download_url: Option<String>,
    #[serde(default)]
    pub asset_size_bytes: Option<u64>,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub checked_at: String,
    #[serde(default)]
    pub message: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct AppUpdateApplyResult {
    #[serde(default)]
    pub applied: bool,
    #[serde(default)]
    pub target_version: String,
    #[serde(default)]
    pub sha256_verified: bool,
    #[serde(default)]
    pub requires_restart: bool,
    #[serde(default)]
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum ProgressPayload {
    Determinate {
        #[serde(default)]
        percent: Option<f64>,
        #[serde(default)]
        speed_bps: Option<f64>,
        #[serde(default)]
        eta_sec: Option<u64>,
        #[serde(default)]
        downloaded_bytes: Option<u64>,
        #[serde(default)]
        total_bytes: Option<u64>,
        #[serde(default)]
        current_item: Option<u64>,
        #[serde(default)]
        total_items: Option<u64>,
        #[serde(default)]
        current_filename: Option<String>,
        #[serde(default)]
        indeterminate: bool,
        #[serde(default)]
        total_items_is_max: bool,
        #[serde(default)]
        status_text: Option<String>,
    },
    Live {
        elapsed_sec: u64,
        recorded_bytes: u64,
        #[serde(default)]
        bitrate_bps: Option<f64>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum CoreEventPayload {
    Routed {
        #[serde(default)]
        site_profile_id: Option<String>,
        engine: EngineKind,
        routing_source: RoutingSource,
        force_generic: bool,
    },
    Analyzing {
        message: String,
    },
    Metadata {
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        thumbnail_url: Option<String>,
    },
    Progress {
        progress: ProgressPayload,
    },
    PostProcess {
        stage: String,
        preset: FfmpegPreset,
        #[serde(default)]
        percent: Option<f64>,
        #[serde(default)]
        speed_x: Option<f64>,
        #[serde(default)]
        eta_sec: Option<u64>,
        #[serde(default)]
        current_file: Option<String>,
    },
    ItemSaved {
        path: String,
        item_index: u64,
        #[serde(default)]
        total_items: Option<u64>,
        skipped: bool,
    },
    Log {
        stream: String,
        line: String,
    },
    Completed {
        saved_files: Vec<String>,
        total_items: u64,
        duration_ms: u64,
    },
    Failed {
        code: String,
        message: String,
        #[serde(default)]
        command_line: Option<String>,
    },
    Cancelled {
        graceful: bool,
        message: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CoreEvent {
    #[serde(default = "default_protocol_version")]
    pub v: u32,
    pub job_id: String,
    pub timestamp: String,
    #[serde(flatten)]
    pub payload: CoreEventPayload,
}

impl CoreEvent {
    pub fn new(job_id: impl Into<String>, payload: CoreEventPayload) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            job_id: job_id.into(),
            timestamp: chrono::Utc::now().to_rfc3339(),
            payload,
        }
    }
}

/// Phase 2 external Python/CLI extractor stdin contract.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CustomCliInput {
    #[serde(default = "default_protocol_version")]
    pub v: u32,
    pub url: String,
    #[serde(default)]
    pub cookie_file: Option<String>,
    #[serde(default)]
    pub options: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CustomCliItem {
    pub url: String,
    #[serde(default)]
    pub filename: Option<String>,
    #[serde(rename = "type", default = "default_item_type")]
    pub item_type: String,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
}

fn default_item_type() -> String {
    "image".to_string()
}

/// Phase 2 external Python/CLI extractor stdout contract.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CustomCliOutput {
    #[serde(default = "default_protocol_version")]
    pub v: u32,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub uploader: Option<String>,
    #[serde(default)]
    pub items: Vec<CustomCliItem>,
}

/// Request to test an external `custom_cli` extractor without downloading files.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct TestCustomCliRequest {
    #[serde(default = "default_protocol_version")]
    pub v: u32,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    pub url: String,
    #[serde(default)]
    pub cookie_profile_id: Option<String>,
    #[serde(default)]
    pub options: serde_json::Value,
}

/// Preview response returned by testing a `custom_cli` extractor.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct TestCustomCliResponse {
    #[serde(default = "default_protocol_version")]
    pub v: u32,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub uploader: Option<String>,
    pub item_count: usize,
    #[serde(default)]
    pub first_item_url: Option<String>,
    #[serde(default)]
    pub first_item_filename: Option<String>,
    #[serde(default)]
    pub items_preview: Vec<CustomCliItem>,
    pub command_line: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleKind {
    /// Periodically checks if a live stream is online and starts recording automatically.
    LiveWatch,
    /// Periodically syncs a channel/profile/playlist downloading only new items.
    PeriodicSync,
}

impl Default for ScheduleKind {
    fn default() -> Self {
        ScheduleKind::PeriodicSync
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleIntervalKind {
    /// Check every N minutes (1..=1440), e.g. every 1m / 5m / 10m for live streams.
    IntervalMinutes,
    /// Run once per day at local `time_of_day` ("HH:MM").
    Daily,
    /// Run once per week on `weekday` (0=Mon..6=Sun) at local `time_of_day` ("HH:MM").
    Weekly,
}

impl Default for ScheduleIntervalKind {
    fn default() -> Self {
        ScheduleIntervalKind::Daily
    }
}

fn default_interval_minutes() -> u32 {
    5
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ScheduleItem {
    #[serde(default = "default_protocol_version")]
    pub v: u32,
    pub id: String,
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub kind: ScheduleKind,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub interval_kind: ScheduleIntervalKind,
    #[serde(default = "default_interval_minutes")]
    pub interval_minutes: u32,
    /// Local wall-clock time `"HH:MM"` used for `Daily` and `Weekly`.
    #[serde(default)]
    pub time_of_day: Option<String>,
    /// Weekday `0 = Mon, 1 = Tue, ..., 6 = Sun` used for `Weekly`.
    #[serde(default)]
    pub weekday: Option<u8>,
    /// Optional local active-window start `"HH:MM"` (supports overnight windows like 20:00~03:00).
    #[serde(default)]
    pub active_start_time: Option<String>,
    /// Optional local active-window end `"HH:MM"`.
    #[serde(default)]
    pub active_end_time: Option<String>,
    #[serde(default)]
    pub site_profile_id: Option<String>,
    #[serde(default)]
    pub engine_override: Option<EngineKind>,
    #[serde(default)]
    pub quality_preset: Option<QualityPreset>,
    #[serde(default)]
    pub preferred_codec: Option<PreferredCodec>,
    #[serde(default)]
    pub audio_quality: Option<AudioQuality>,
    #[serde(default)]
    pub ffmpeg_preset: Option<FfmpegPreset>,
    #[serde(default)]
    pub output_dir: Option<String>,
    #[serde(default)]
    pub max_items: Option<u32>,
    #[serde(default)]
    pub date_after: Option<String>,
    #[serde(default)]
    pub last_checked_at: Option<String>,
    #[serde(default)]
    pub last_triggered_at: Option<String>,
    #[serde(default)]
    pub last_job_id: Option<String>,
    #[serde(default)]
    pub last_status: Option<String>,
    #[serde(default)]
    pub next_run_at: Option<String>,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct UpsertScheduleRequest {
    #[serde(default = "default_protocol_version")]
    pub v: u32,
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub kind: ScheduleKind,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub interval_kind: ScheduleIntervalKind,
    #[serde(default = "default_interval_minutes")]
    pub interval_minutes: u32,
    #[serde(default)]
    pub time_of_day: Option<String>,
    #[serde(default)]
    pub weekday: Option<u8>,
    #[serde(default)]
    pub active_start_time: Option<String>,
    #[serde(default)]
    pub active_end_time: Option<String>,
    #[serde(default)]
    pub site_profile_id: Option<String>,
    #[serde(default)]
    pub engine_override: Option<EngineKind>,
    #[serde(default)]
    pub quality_preset: Option<QualityPreset>,
    #[serde(default)]
    pub preferred_codec: Option<PreferredCodec>,
    #[serde(default)]
    pub audio_quality: Option<AudioQuality>,
    #[serde(default)]
    pub ffmpeg_preset: Option<FfmpegPreset>,
    #[serde(default)]
    pub output_dir: Option<String>,
    #[serde(default)]
    pub max_items: Option<u32>,
    #[serde(default)]
    pub date_after: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ListSchedulesResponse {
    #[serde(default = "default_protocol_version")]
    pub v: u32,
    pub schedules: Vec<ScheduleItem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ArchiveFormat {
    None,
    Text,
    Sqlite,
}

impl Default for ArchiveFormat {
    fn default() -> Self {
        ArchiveFormat::None
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct SiteStorageSummary {
    pub site_id: String,
    pub display_name: String,
    #[serde(default)]
    pub history_count: u64,
    #[serde(default)]
    pub hidden_history_count: u64,
    #[serde(default)]
    pub archive_entry_count: u64,
    #[serde(default)]
    pub archive_file_bytes: u64,
    #[serde(default)]
    pub archive_format: ArchiveFormat,
    #[serde(default)]
    pub has_active_jobs: bool,
    #[serde(default)]
    pub last_downloaded_at: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct ListSiteStorageSummaryResponse {
    #[serde(default = "default_protocol_version")]
    pub v: u32,
    #[serde(default)]
    pub sites: Vec<SiteStorageSummary>,
    #[serde(default)]
    pub db_file_bytes: u64,
    #[serde(default)]
    pub total_history_count: u64,
    #[serde(default)]
    pub total_hidden_history_count: u64,
    #[serde(default)]
    pub total_archive_entry_count: u64,
    #[serde(default)]
    pub total_archive_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct QueryDownloadHistoryRequest {
    #[serde(default = "default_protocol_version")]
    pub v: u32,
    #[serde(default)]
    pub site_id: Option<String>,
    #[serde(default)]
    pub status: Option<JobStatus>,
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default = "default_true")]
    pub include_hidden: bool,
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub offset: Option<usize>,
}

impl Default for QueryDownloadHistoryRequest {
    fn default() -> Self {
        Self {
            v: PROTOCOL_VERSION,
            site_id: None,
            status: None,
            query: None,
            include_hidden: true,
            limit: Some(50),
            offset: Some(0),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DownloadHistoryEntry {
    pub job_id: String,
    pub url: String,
    pub site_id: String,
    #[serde(default)]
    pub site_profile_id: Option<String>,
    pub engine: EngineKind,
    pub status: JobStatus,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub quality_label: Option<String>,
    #[serde(default)]
    pub output_dir: String,
    #[serde(default)]
    pub saved_file_count: usize,
    #[serde(default)]
    pub skipped_count: u64,
    #[serde(default)]
    pub list_hidden: bool,
    #[serde(default)]
    pub linked_to_schedule: bool,
    #[serde(default)]
    pub error_message: Option<String>,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub completed_at: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct QueryDownloadHistoryResponse {
    #[serde(default = "default_protocol_version")]
    pub v: u32,
    #[serde(default)]
    pub total_count: u64,
    #[serde(default)]
    pub items: Vec<DownloadHistoryEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum DeleteHistoryMode {
    SelectedIds {
        job_ids: Vec<String>,
    },
    ByFilter {
        #[serde(default)]
        site_id: Option<String>,
        #[serde(default)]
        statuses: Vec<JobStatus>,
        #[serde(default = "default_true")]
        exclude_scheduled: bool,
    },
    ClearSite {
        site_id: String,
        #[serde(default = "default_true")]
        exclude_scheduled: bool,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DeleteDownloadHistoryRequest {
    #[serde(default = "default_protocol_version")]
    pub v: u32,
    #[serde(flatten)]
    pub target: DeleteHistoryMode,
    #[serde(default)]
    pub delete_files: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct DeleteDownloadHistoryResponse {
    #[serde(default = "default_protocol_version")]
    pub v: u32,
    #[serde(default)]
    pub deleted_records: usize,
    #[serde(default)]
    pub deleted_files: usize,
    #[serde(default)]
    pub skipped_scheduled: usize,
    #[serde(default)]
    pub skipped_active: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct QueryArchiveEntriesRequest {
    #[serde(default = "default_protocol_version")]
    pub v: u32,
    pub site_id: String,
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub offset: Option<usize>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct ArchiveEntryItem {
    pub key: String,
    pub extractor: String,
    pub entry_id: String,
    pub raw_line: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct QueryArchiveEntriesResponse {
    #[serde(default = "default_protocol_version")]
    pub v: u32,
    pub site_id: String,
    #[serde(default)]
    pub format: ArchiveFormat,
    #[serde(default)]
    pub total_count: u64,
    #[serde(default)]
    pub file_bytes: u64,
    #[serde(default)]
    pub has_active_jobs: bool,
    #[serde(default)]
    pub matched_tokens: Vec<String>,
    #[serde(default)]
    pub entries: Vec<ArchiveEntryItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum DeleteArchiveMode {
    SelectedKeys { keys: Vec<String> },
    MatchingQuery { query: String },
    ClearAll,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DeleteArchiveEntriesRequest {
    #[serde(default = "default_protocol_version")]
    pub v: u32,
    pub site_id: String,
    #[serde(flatten)]
    pub target: DeleteArchiveMode,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct DeleteArchiveEntriesResponse {
    #[serde(default = "default_protocol_version")]
    pub v: u32,
    pub site_id: String,
    #[serde(default)]
    pub deleted_count: usize,
    #[serde(default)]
    pub remaining_count: u64,
    #[serde(default)]
    pub file_bytes: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct VacuumHistoryDbResponse {
    #[serde(default = "default_protocol_version")]
    pub v: u32,
    #[serde(default)]
    pub before_bytes: u64,
    #[serde(default)]
    pub after_bytes: u64,
    #[serde(default)]
    pub reclaimed_bytes: u64,
}

/// Root bundle used by `schemars` to generate `app_data/protocol_schema.json`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ProtocolSchemaBundle {
    pub version: u32,
    pub inspect_request: InspectUrlRequest,
    pub inspect_response: InspectUrlResponse,
    pub enqueue_request: EnqueueDownloadRequest,
    pub enqueue_response: EnqueueDownloadResponse,
    pub list_jobs_filter: ListJobsFilter,
    pub list_jobs_response: ListJobsResponse,
    pub job_summary: JobSummary,
    pub job_logs_response: JobLogsResponse,
    pub control_job_request: ControlJobRequest,
    pub control_job_response: ControlJobResponse,
    pub cookie_profile_summary: CookieProfileSummary,
    pub cookie_source: CookieSource,
    pub upsert_cookie_request: UpsertCookieProfileRequest,
    pub import_profile_cookie_request: ImportProfileCookieRequest,
    pub import_profile_cookie_response: ImportProfileCookieResponse,
    pub sync_browser_cookies_request: SyncBrowserCookiesRequest,
    pub sync_browser_cookies_response: SyncBrowserCookiesResponse,
    pub engine_status: EngineStatusInfo,
    pub engine_update_result: EngineUpdateResult,
    pub app_update_info: AppUpdateInfo,
    pub app_update_apply_result: AppUpdateApplyResult,
    pub core_event: CoreEvent,
    pub progress_payload: ProgressPayload,
    pub site_profile: SiteProfile,
    pub global_defaults: GlobalDefaults,
    pub custom_cli_input: CustomCliInput,
    pub custom_cli_output: CustomCliOutput,
    pub test_custom_cli_request: TestCustomCliRequest,
    pub test_custom_cli_response: TestCustomCliResponse,
    pub schedule_item: ScheduleItem,
    pub upsert_schedule_request: UpsertScheduleRequest,
    pub list_schedules_response: ListSchedulesResponse,
    pub archive_format: ArchiveFormat,
    pub site_storage_summary: SiteStorageSummary,
    pub list_site_storage_summary_response: ListSiteStorageSummaryResponse,
    pub query_download_history_request: QueryDownloadHistoryRequest,
    pub download_history_entry: DownloadHistoryEntry,
    pub query_download_history_response: QueryDownloadHistoryResponse,
    pub delete_history_mode: DeleteHistoryMode,
    pub delete_download_history_request: DeleteDownloadHistoryRequest,
    pub delete_download_history_response: DeleteDownloadHistoryResponse,
    pub query_archive_entries_request: QueryArchiveEntriesRequest,
    pub archive_entry_item: ArchiveEntryItem,
    pub query_archive_entries_response: QueryArchiveEntriesResponse,
    pub delete_archive_mode: DeleteArchiveMode,
    pub delete_archive_entries_request: DeleteArchiveEntriesRequest,
    pub delete_archive_entries_response: DeleteArchiveEntriesResponse,
    pub vacuum_history_db_response: VacuumHistoryDbResponse,
    pub quality_preset: QualityPreset,
    pub preferred_codec: PreferredCodec,
    pub audio_quality: AudioQuality,
    pub audio_format: AudioFormat,
    pub ytdlp_update_channel: YtDlpUpdateChannel,
    pub gallery_dl_update_channel: GalleryDlUpdateChannel,
    pub close_behavior: CloseBehavior,
    pub language_pack_info: LanguagePackInfo,
    pub filename_policy: FilenamePolicy,
    pub api_error: ApiError,
}

pub fn export_protocol_schema_json() -> Result<String, serde_json::Error> {
    let schema = schemars::schema_for!(ProtocolSchemaBundle);
    serde_json::to_string_pretty(&schema)
}
