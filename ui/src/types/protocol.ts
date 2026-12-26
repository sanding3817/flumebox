/**
 * 1:1 TypeScript definitions mirroring `crates/core/src/protocol.rs`,
 * `crates/core/src/profile.rs`, `app_data/protocol_schema.json`, and
 * `browser-extension/src/shared/protocol.ts` (v1 contract).
 */

export const PROTOCOL_VERSION = 1 as const;

export type EngineKind = "yt-dlp" | "gallery-dl" | "custom_cli" | "streamlink";

export type JobStatus =
  | "queued"
  | "analyzing"
  | "running"
  | "post_processing"
  | "paused"
  | "completed"
  | "failed"
  | "cancelled";

export type JobControlAction =
  | "pause"
  | "resume"
  | "graceful_stop"
  | "force_kill"
  | "retry"
  | "check_updates";

export type CookieStatus = "Valid" | "ExpiringSoon" | "Expired" | "Invalid";

export type CookieSource = "inherit_global" | "custom" | "none";

export type FfmpegPreset =
  | "none"
  | "mp4_faststart"
  | "remux_mkv"
  | "extract_audio_mp3"
  | "custom";

export type QualityPreset =
  | "inherit"
  | "best"
  | "p2160"
  | "p1440"
  | "p1080"
  | "p720"
  | "p480"
  | "audio_only"
  | "custom";

export type PreferredCodec = "auto" | "h264_mp4" | "av1" | "vp9";

export type AudioFormat = "best" | "mp3" | "m4a" | "opus" | "flac";

export type AudioQuality = "best" | "aac_m4a" | "abr128" | "abr64";

export type EmojiPolicy = "keep" | "remove" | "replace_underscore";

export type ForbiddenCharPolicy = "fullwidth" | "underscore" | "remove";

export type ConflictPolicy = "skip" | "auto_rename" | "overwrite";

export type YtDlpUpdateChannel = "stable" | "nightly" | "master";

export type GalleryDlUpdateChannel = "stable" | "nightly";

export type CloseBehavior = "ask" | "minimize_to_tray" | "exit";

export type RoutingSource =
  | "site_profile_override"
  | "site_profile_default"
  | "heuristic"
  | "generic_fallback"
  | "manual_override"
  | "auto_switched_live_from_start"
  | "auto_switched_unsupported_site";

export type ScheduleKind = "live_watch" | "periodic_sync";

export type ScheduleIntervalKind = "interval_minutes" | "daily" | "weekly";

export interface ApiError {
  code: string;
  message: string;
}

export interface FilenamePolicy {
  folder_template: string;
  filename_template: string;
  max_title_length: number;
  emoji_policy: EmojiPolicy;
  forbidden_char_policy: ForbiddenCharPolicy;
  conflict_policy: ConflictPolicy;
  filename_suffix: string;
  split_media_folders?: boolean;
}

export interface BinaryPaths {
  yt_dlp: string;
  gallery_dl: string;
  ffmpeg: string;
  ffprobe: string;
  streamlink: string;
}

export interface GlobalDefaults {
  schema_version: number;
  download_root: string;
  global_max_concurrency: number;
  default_site_concurrency: number;
  default_sleep_interval_sec: [number, number];
  default_proxy?: string | null;
  default_filename_suffix: string;
  default_ffmpeg_preset: FfmpegPreset;
  default_custom_ffmpeg_args: string[];
  default_quality_preset: QualityPreset;
  default_preferred_codec: PreferredCodec;
  default_audio_quality: AudioQuality;
  default_audio_format: AudioFormat;
  default_custom_format_expr?: string | null;
  filename_policy: FilenamePolicy;
  default_cookie_profile_id?: string | null;
  firefox_cookie_fallback: boolean;
  ytdlp_update_channel: YtDlpUpdateChannel;
  gallery_dl_update_channel: GalleryDlUpdateChannel;
  close_behavior: CloseBehavior;
  language: string;
  default_embed_metadata: boolean;
  default_embed_thumbnail: boolean;
  default_embed_chapters: boolean;
  default_embed_subs: boolean;
  default_sub_langs: string;
  default_write_info_json: boolean;
  default_impersonate?: string | null;
  default_pot_provider_args?: string | null;
  local_rpc_port: number;
  binaries: BinaryPaths;
}

export interface RoutingOverride {
  pattern: string;
  engine: EngineKind;
}

export interface SiteRouting {
  default_engine: EngineKind;
  overrides: RoutingOverride[];
}

export interface YtDlpOptions {
  format: string;
  quality_preset: QualityPreset;
  preferred_codec?: PreferredCodec | null;
  audio_quality?: AudioQuality | null;
  audio_format?: AudioFormat | null;
  custom_format_expr?: string | null;
  extractor_args: string;
  force_generic: boolean;
  unsupported_site_mode: boolean;
  custom_referer?: string | null;
  live_from_start: boolean;
  embed_metadata?: boolean | null;
  embed_thumbnail?: boolean | null;
  embed_chapters?: boolean | null;
  embed_subs?: boolean | null;
  sub_langs?: string | null;
  write_info_json?: boolean | null;
  impersonate?: string | null;
  pot_provider_args?: string | null;
  extra_args: string[];
}

export interface GalleryDlOptions {
  extractor: string;
  options: Record<string, unknown>;
  use_generic_prefix: boolean;
  use_embedded_ytdl: boolean;
}

export interface CustomCliOptions {
  command: string;
  args: string[];
}

export interface StreamlinkOptions {
  extra_args: string[];
}

export interface EngineOptions {
  yt_dlp: YtDlpOptions;
  gallery_dl: GalleryDlOptions;
  custom_cli: CustomCliOptions;
  streamlink: StreamlinkOptions;
}

export interface NetworkConfig {
  cookie_source?: CookieSource | null;
  cookie_profile_id?: string | null;
  cookie_required?: boolean;
  max_concurrency: number;
  sleep_interval_sec: [number, number];
  sleep_request_sec?: [number, number] | null;
  sleep_429_sec?: number | null;
  user_agent?: string | null;
  proxy?: string | null;
}

export interface OutputConfig {
  subfolder: string;
  filename_template: string;
  filename_suffix: string;
  use_archive: boolean;
  archive_abort_after?: number | null;
  max_items?: number | null;
  inherit_filename_policy?: boolean;
  filename_policy?: FilenamePolicy | null;
}

export interface PostProcessConfig {
  ffmpeg_preset: FfmpegPreset;
  custom_ffmpeg_args: string[];
}

export interface SiteProfile {
  schema_version: number;
  id: string;
  name: string;
  description?: string | null;
  description_i18n?: Record<string, string>;
  enabled: boolean;
  match_patterns: string[];
  routing: SiteRouting;
  engine_options: EngineOptions;
  network: NetworkConfig;
  output: OutputConfig;
  post_process: PostProcessConfig;
}

export interface InspectUrlRequest {
  v?: number;
  url: string;
  site_profile_id?: string | null;
  engine_override?: EngineKind | null;
  force_generic?: boolean;
  unsupported_site_mode?: boolean;
  custom_referer?: string | null;
  live_from_start?: boolean;
  impersonate?: string | null;
  pot_provider_args?: string | null;
  extractor_args?: string | null;
  cookie_profile_id?: string | null;
  user_agent?: string | null;
  proxy?: string | null;
  fetch_metadata?: boolean;
}

export interface MediaFormatInfo {
  format_id: string;
  ext?: string | null;
  resolution?: string | null;
  fps?: number | null;
  vcodec?: string | null;
  acodec?: string | null;
  filesize?: number | null;
  filesize_approx?: number | null;
  tbr?: number | null;
  has_video: boolean;
  has_audio: boolean;
  note?: string | null;
}

export interface InspectUrlResponse {
  v: number;
  url: string;
  site_profile_id?: string | null;
  site_profile_name?: string | null;
  engine: EngineKind;
  routing_source: RoutingSource;
  routing_badge?: string | null;
  auto_switched_from?: EngineKind | null;
  force_generic: boolean;
  estimated_output_dir: string;
  title?: string | null;
  uploader?: string | null;
  thumbnail_url?: string | null;
  duration_sec?: number | null;
  item_count?: number | null;
  formats: MediaFormatInfo[];
  cookie_profile_id?: string | null;
  cookie_required: boolean;
  cookie_warning?: string | null;
  warnings: string[];
}

export interface EnqueueDownloadRequest {
  v?: number;
  url?: string | null;
  urls?: string[];
  site_profile_id?: string | null;
  engine_override?: EngineKind | null;
  extractor_args?: string | null;
  force_generic?: boolean;
  unsupported_site_mode?: boolean;
  custom_referer?: string | null;
  live_from_start?: boolean;
  embed_metadata?: boolean | null;
  embed_thumbnail?: boolean | null;
  embed_chapters?: boolean | null;
  embed_subs?: boolean | null;
  sub_langs?: string | null;
  write_info_json?: boolean | null;
  impersonate?: string | null;
  pot_provider_args?: string | null;
  ignore_archive?: boolean;
  output_dir?: string | null;
  filename_suffix?: string | null;
  ffmpeg_preset?: FfmpegPreset | null;
  custom_ffmpeg_args?: string[] | null;
  cookie_profile_id?: string | null;
  user_agent?: string | null;
  proxy?: string | null;
  format?: string | null;
  quality_preset?: QualityPreset | null;
  preferred_codec?: PreferredCodec | null;
  audio_quality?: AudioQuality | null;
  audio_format?: AudioFormat | null;
  custom_format_expr?: string | null;
  max_items?: number | null;
  date_after?: string | null;
  title_hint?: string | null;
  uploader_hint?: string | null;
  extra_args?: string[] | null;
}

export interface EnqueuedJobRef {
  job_id: string;
  url: string;
  site_profile_id?: string | null;
  engine: EngineKind;
  routing_source: RoutingSource;
  routing_badge?: string | null;
  auto_switched_from?: EngineKind | null;
  force_generic: boolean;
}

export interface EnqueueDownloadResponse {
  v: number;
  job_id: string;
  job_ids: string[];
  jobs: EnqueuedJobRef[];
}

export interface DeterminateProgress {
  mode: "determinate";
  percent?: number | null;
  speed_bps?: number | null;
  eta_sec?: number | null;
  downloaded_bytes?: number | null;
  total_bytes?: number | null;
  current_item?: number | null;
  total_items?: number | null;
  current_filename?: string | null;
  indeterminate?: boolean;
  total_items_is_max?: boolean;
  status_text?: string | null;
}

export interface LiveProgress {
  mode: "live";
  elapsed_sec: number;
  recorded_bytes: number;
  bitrate_bps?: number | null;
}

export type ProgressPayload = DeterminateProgress | LiveProgress;

export function isLiveProgress(
  p: ProgressPayload | null | undefined,
): p is LiveProgress {
  return p?.mode === "live";
}

export function isDeterminateProgress(
  p: ProgressPayload | null | undefined,
): p is DeterminateProgress {
  return p?.mode === "determinate";
}

export function isIndeterminateProgress(
  p: ProgressPayload | null | undefined,
  status: JobStatus,
): boolean {
  if (isLiveProgress(p)) return false;
  if (status !== "running" && status !== "analyzing") return false;
  if (!p) return true;
  return Boolean(p.indeterminate) || p.percent == null;
}

export interface ListJobsFilter {
  v: number;
  status?: JobStatus | null;
  site_profile_id?: string | null;
  engine?: EngineKind | null;
  limit?: number | null;
}

export interface JobSummary {
  job_id: string;
  url: string;
  site_profile_id?: string | null;
  engine: EngineKind;
  routing_source: RoutingSource;
  force_generic: boolean;
  status: JobStatus;
  title?: string | null;
  thumbnail_url?: string | null;
  quality_label?: string | null;
  progress?: ProgressPayload | null;
  current_stage: string;
  output_dir: string;
  saved_files: string[];
  skipped_count: number;
  command_line?: string | null;
  error_message?: string | null;
  created_at: string;
  updated_at: string;
  completed_at?: string | null;
}

export interface UiJobSummary extends JobSummary {
  _speedX?: number | null;
}

export interface ListJobsResponse {
  v: number;
  jobs: JobSummary[];
}

export interface JobLogEntry {
  timestamp: string;
  stream: string;
  line: string;
}

export interface JobLogsResponse {
  v: number;
  job_id: string;
  command_line?: string | null;
  entries: JobLogEntry[];
}

export interface ControlJobRequest {
  v: number;
  job_id: string;
  action: JobControlAction;
}

export interface ControlJobResponse {
  v: number;
  job_id: string;
  action: JobControlAction;
  status: JobStatus;
  new_job_id?: string | null;
  message: string;
}

export interface CookieProfileSummary {
  id: string;
  filename: string;
  domains: string[];
  cookie_count: number;
  earliest_expiry?: string | null;
  latest_expiry?: string | null;
  representative_expiry?: string | null;
  status: CookieStatus;
  updated_at: string;
}

export interface UpsertCookieProfileRequest {
  v: number;
  id: string;
  filename: string;
  netscape_content: string;
}

export interface ImportProfileCookieRequest {
  v: number;
  profile_id: string;
  file_path: string;
  filter_by_profile_domains: boolean;
}

export interface ImportProfileCookieResponse {
  v: number;
  profile: SiteProfile;
  cookie_summary: CookieProfileSummary;
  filtered_domains: string[];
  original_cookie_count: number;
}

export interface AppPathsInfo {
  app_version: string;
  app_data_dir: string;
  sites_dir: string;
  cookies_dir: string;
  archives_dir: string;
  db_path: string;
}

export interface EngineStatusInfo {
  name: string;
  path: string;
  available: boolean;
  version?: string | null;
  channel?: string | null;
  error?: string | null;
}

export type EngineStatus = EngineStatusInfo;

export interface EngineUpdateResult {
  name: string;
  updated: boolean;
  previous_version?: string | null;
  latest_version?: string | null;
  channel?: string | null;
  download_url?: string | null;
  message: string;
}

export interface AppUpdateInfo {
  current_version: string;
  latest_version?: string | null;
  update_available: boolean;
  release_url?: string | null;
  release_notes?: string | null;
  asset_name?: string | null;
  download_url?: string | null;
  asset_size_bytes?: number | null;
  sha256?: string | null;
  checked_at: string;
  message: string;
}

export interface AppUpdateApplyResult {
  applied: boolean;
  target_version: string;
  sha256_verified: boolean;
  requires_restart: boolean;
  message: string;
}

export type CoreEventPayload =
  | {
      event: "routed";
      site_profile_id?: string | null;
      engine: EngineKind;
      routing_source: RoutingSource;
      force_generic: boolean;
    }
  | {
      event: "analyzing";
      message: string;
    }
  | {
      event: "metadata";
      title?: string | null;
      thumbnail_url?: string | null;
    }
  | {
      event: "progress";
      progress: ProgressPayload;
    }
  | {
      event: "post_process";
      stage: string;
      preset: FfmpegPreset;
      percent?: number | null;
      speed_x?: number | null;
      eta_sec?: number | null;
      current_file?: string | null;
    }
  | {
      event: "item_saved";
      path: string;
      item_index: number;
      total_items?: number | null;
      skipped: boolean;
    }
  | {
      event: "log";
      stream: string;
      line: string;
    }
  | {
      event: "completed";
      saved_files: string[];
      total_items: number;
      duration_ms: number;
    }
  | {
      event: "failed";
      code: string;
      message: string;
      command_line?: string | null;
    }
  | {
      event: "cancelled";
      graceful: boolean;
      message: string;
    };

export type CoreEvent = {
  v: number;
  job_id: string;
  timestamp: string;
} & CoreEventPayload;

export interface CustomCliItem {
  url: string;
  filename?: string | null;
  type: string;
  headers: Record<string, string>;
}

export interface TestCustomCliRequest {
  v: number;
  command: string;
  args: string[];
  url: string;
  cookie_profile_id?: string | null;
  options: Record<string, unknown>;
}

export interface TestCustomCliResponse {
  v: number;
  title?: string | null;
  uploader?: string | null;
  item_count: number;
  first_item_url?: string | null;
  first_item_filename?: string | null;
  items_preview: CustomCliItem[];
  command_line: string;
}

export interface ScheduleItem {
  v: number;
  id: string;
  name: string;
  url: string;
  kind: ScheduleKind;
  enabled: boolean;
  interval_kind: ScheduleIntervalKind;
  interval_minutes: number;
  time_of_day?: string | null;
  weekday?: number | null;
  active_start_time?: string | null;
  active_end_time?: string | null;
  site_profile_id?: string | null;
  engine_override?: EngineKind | null;
  quality_preset?: QualityPreset | null;
  preferred_codec?: PreferredCodec | null;
  audio_quality?: AudioQuality | null;
  ffmpeg_preset?: FfmpegPreset | null;
  output_dir?: string | null;
  max_items?: number | null;
  date_after?: string | null;
  last_checked_at?: string | null;
  last_triggered_at?: string | null;
  last_job_id?: string | null;
  last_status?: string | null;
  next_run_at?: string | null;
  created_at: string;
  updated_at: string;
}

export type ScheduleRule = ScheduleItem;

export interface UpsertScheduleRequest {
  v: number;
  id?: string | null;
  name: string;
  url: string;
  kind: ScheduleKind;
  enabled: boolean;
  interval_kind: ScheduleIntervalKind;
  interval_minutes: number;
  time_of_day?: string | null;
  weekday?: number | null;
  active_start_time?: string | null;
  active_end_time?: string | null;
  site_profile_id?: string | null;
  engine_override?: EngineKind | null;
  quality_preset?: QualityPreset | null;
  preferred_codec?: PreferredCodec | null;
  audio_quality?: AudioQuality | null;
  ffmpeg_preset?: FfmpegPreset | null;
  output_dir?: string | null;
  max_items?: number | null;
  date_after?: string | null;
}

export interface ListSchedulesResponse {
  v: number;
  schedules: ScheduleItem[];
}

export interface LanguagePackInfo {
  code: string;
  name: string;
  path: string;
}

export interface LocalRpcInfo {
  running: boolean;
  host: string;
  port: number;
  configured_port: number;
  url: string;
  base_url: string;
  token: string;
  masked_token: string;
}

export type ArchiveFormat = "none" | "text" | "sqlite";

export interface SiteStorageSummary {
  site_id: string;
  display_name: string;
  history_count: number;
  hidden_history_count: number;
  archive_entry_count: number;
  archive_file_bytes: number;
  archive_format: ArchiveFormat;
  has_active_jobs: boolean;
  last_downloaded_at?: string | null;
}

export interface ListSiteStorageSummaryResponse {
  v: number;
  sites: SiteStorageSummary[];
  db_file_bytes: number;
  total_history_count: number;
  total_hidden_history_count: number;
  total_archive_entry_count: number;
  total_archive_bytes: number;
}

export interface QueryDownloadHistoryRequest {
  v: number;
  site_id?: string | null;
  status?: JobStatus | null;
  query?: string | null;
  include_hidden?: boolean;
  limit?: number;
  offset?: number;
}

export interface DownloadHistoryEntry {
  job_id: string;
  url: string;
  site_id: string;
  site_profile_id?: string | null;
  engine: EngineKind;
  status: JobStatus;
  title?: string | null;
  quality_label?: string | null;
  output_dir: string;
  saved_file_count: number;
  skipped_count: number;
  list_hidden: boolean;
  linked_to_schedule: boolean;
  error_message?: string | null;
  created_at: string;
  updated_at: string;
  completed_at?: string | null;
}

export interface QueryDownloadHistoryResponse {
  v: number;
  total_count: number;
  items: DownloadHistoryEntry[];
}

export type DeleteHistoryMode =
  | { mode: "selected_ids"; job_ids: string[] }
  | {
      mode: "by_filter";
      site_id?: string | null;
      statuses: JobStatus[];
      exclude_scheduled: boolean;
    }
  | {
      mode: "clear_site";
      site_id: string;
      exclude_scheduled: boolean;
    };

export type DeleteDownloadHistoryRequest = {
  v: number;
  delete_files: boolean;
} & DeleteHistoryMode;

export interface DeleteDownloadHistoryResponse {
  v: number;
  deleted_records: number;
  deleted_files: number;
  skipped_scheduled: number;
  skipped_active: number;
}

export interface QueryArchiveEntriesRequest {
  v: number;
  site_id: string;
  query?: string | null;
  limit?: number;
  offset?: number;
}

export interface ArchiveEntryItem {
  key: string;
  extractor: string;
  entry_id: string;
  raw_line: string;
}

export interface QueryArchiveEntriesResponse {
  v: number;
  site_id: string;
  format: ArchiveFormat;
  total_count: number;
  file_bytes: number;
  has_active_jobs: boolean;
  matched_tokens: string[];
  entries: ArchiveEntryItem[];
}

export type DeleteArchiveMode =
  | { mode: "selected_keys"; keys: string[] }
  | { mode: "matching_query"; query: string }
  | { mode: "clear_all" };

export type DeleteArchiveEntriesRequest = {
  v: number;
  site_id: string;
} & DeleteArchiveMode;

export interface DeleteArchiveEntriesResponse {
  v: number;
  site_id: string;
  deleted_count: number;
  remaining_count: number;
  file_bytes: number;
}

export interface VacuumHistoryDbResponse {
  v: number;
  before_bytes: number;
  after_bytes: number;
  reclaimed_bytes: number;
}
