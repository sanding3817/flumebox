/**
 * 1:1 TypeScript definitions mirroring `app_data/protocol_schema.json` (v1 contract).
 */

export const PROTOCOL_VERSION = 1 as const;

export type EngineKind = "yt-dlp" | "gallery-dl" | "custom_cli" | "streamlink";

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

export type CookieStatus = "Valid" | "ExpiringSoon" | "Expired" | "Invalid";

export interface ApiError {
  code: string;
  message: string;
}

export interface RpcRequest {
  v: number;
  id: string;
  method: string;
  params: Record<string, unknown> | object;
}

export interface RpcResponse<T = unknown> {
  v: number;
  id: string;
  result?: T | null;
  error?: ApiError | null;
}

export interface HealthResponse {
  v: number;
  status: string;
  app_version?: string;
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

export interface SyncBrowserCookiesRequest {
  v?: number;
  domain?: string | null;
  cookie_profile_id?: string | null;
  netscape_content: string;
  one_time?: boolean;
}

export interface SyncBrowserCookiesResponse {
  v: number;
  cookie_profile_id: string;
  cookie_summary: CookieProfileSummary;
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
  proxy?: string | null;
  fetch_metadata?: boolean;
}

export interface InspectUrlResponse {
  v: number;
  url: string;
  site_profile_id?: string | null;
  site_profile_name?: string | null;
  engine: EngineKind;
  routing_source: string;
  routing_badge?: string | null;
  auto_switched_from?: EngineKind | null;
  force_generic: boolean;
  estimated_output_dir: string;
  title?: string | null;
  uploader?: string | null;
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
  cookie_profile_id?: string | null;
  user_agent?: string | null;
  proxy?: string | null;
  format?: string | null;
  quality_preset?: QualityPreset | null;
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
  routing_source: string;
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

export interface DetectedAccount {
  site: string;
  handle: string;
  displayName: string;
  url: string;
  source: "url" | "dom" | "meta";
}

export type StreamKind = "m3u8" | "mpd" | "mp4" | "webm" | "mkv" | "m4a" | "video";

export interface SniffedStream {
  url: string;
  kind: StreamKind;
  filename: string;
  domain: string;
  pageTitle?: string;
  pageUrl?: string;
  contentType?: string;
  referer?: string;
  userAgent?: string;
  detectedAt: number;
}

export interface TabStateResponse {
  connected: boolean;
  appVersion?: string;
  tabId: number | null;
  tabUrl: string;
  tabTitle: string;
  hostKey: string;
  cookieAutoSync: boolean;
  detectedAccount: DetectedAccount | null;
  streams: SniffedStream[];
}

export type ExtensionMessage =
  | { type: "GET_TAB_STATE" }
  | { type: "TEST_CONNECTION" }
  | { type: "CLEAR_STREAMS"; tabId: number }
  | {
      type: "ENQUEUE_PAGE";
      url: string;
      quality: QualityPreset;
      sendCookies: boolean;
      referer?: string;
      userAgent?: string;
    }
  | {
      type: "ENQUEUE_ACCOUNT";
      accountUrl: string;
      displayName: string;
      quality: QualityPreset;
      maxItems: number | null;
      sendCookies: boolean;
    }
  | {
      type: "ENQUEUE_STREAM";
      stream: SniffedStream;
      quality: QualityPreset;
      sendCookies: boolean;
      titleHint?: string;
      uploaderHint?: string;
      pageUrl?: string;
    }
  | { type: "SYNC_COOKIES_ONLY"; url: string };

export interface ActionResult {
  ok: boolean;
  message: string;
  jobId?: string;
  engine?: EngineKind;
  cookieCount?: number;
}
