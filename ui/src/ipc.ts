import type {
  AppPathsInfo,
  AppUpdateApplyResult,
  AppUpdateInfo,
  CloseBehavior,
  ControlJobRequest,
  ControlJobResponse,
  CookieProfileSummary,
  CoreEvent,
  DeleteArchiveEntriesRequest,
  DeleteArchiveEntriesResponse,
  DeleteDownloadHistoryRequest,
  DeleteDownloadHistoryResponse,
  EngineStatusInfo,
  EngineUpdateResult,
  EnqueueDownloadRequest,
  EnqueueDownloadResponse,
  GalleryDlUpdateChannel,
  GlobalDefaults,
  ImportProfileCookieRequest,
  ImportProfileCookieResponse,
  InspectUrlRequest,
  InspectUrlResponse,
  JobLogsResponse,
  JobSummary,
  LanguagePackInfo,
  ListJobsFilter,
  ListJobsResponse,
  ListSchedulesResponse,
  ListSiteStorageSummaryResponse,
  LocalRpcInfo,
  QueryArchiveEntriesRequest,
  QueryArchiveEntriesResponse,
  QueryDownloadHistoryRequest,
  QueryDownloadHistoryResponse,
  ScheduleItem,
  SiteProfile,
  TestCustomCliRequest,
  TestCustomCliResponse,
  UpsertCookieProfileRequest,
  UpsertScheduleRequest,
  VacuumHistoryDbResponse,
  YtDlpUpdateChannel,
} from "./types/protocol";
import type { TauriEvent, UnlistenFn } from "./types/tauri";

type EmptyArgs = Record<string, never>;

export interface IpcCommands {
  inspect_url: { args: { req: InspectUrlRequest }; result: InspectUrlResponse };
  enqueue_download: {
    args: { req: EnqueueDownloadRequest };
    result: EnqueueDownloadResponse;
  };
  list_jobs: { args: { filter: ListJobsFilter }; result: ListJobsResponse };
  get_job_status: { args: { jobId: string }; result: JobSummary };
  get_job_logs: { args: { jobId: string }; result: JobLogsResponse };
  control_job: { args: { req: ControlJobRequest }; result: ControlJobResponse };
  delete_job: { args: { jobId: string; deleteFiles: boolean }; result: void };
  stop_all_jobs: { args: EmptyArgs; result: number };
  retry_failed_jobs: { args: EmptyArgs; result: ControlJobResponse[] };
  list_site_profiles: { args: EmptyArgs; result: SiteProfile[] };
  get_site_profile: { args: { id: string }; result: SiteProfile };
  upsert_site_profile: { args: { profile: SiteProfile }; result: SiteProfile };
  delete_site_profile: { args: { id: string }; result: void };
  reload_site_profiles: { args: EmptyArgs; result: SiteProfile[] };
  ensure_default_site_profiles: { args: EmptyArgs; result: SiteProfile[] };
  list_cookie_profiles: { args: EmptyArgs; result: CookieProfileSummary[] };
  upsert_cookie_profile: {
    args: { req: UpsertCookieProfileRequest };
    result: CookieProfileSummary;
  };
  delete_cookie_profile: { args: { id: string }; result: void };
  import_profile_cookie: {
    args: { req: ImportProfileCookieRequest };
    result: ImportProfileCookieResponse;
  };
  get_profile_cookie_summary: {
    args: { profileId: string; cookieProfileId: string | null };
    result: CookieProfileSummary | null;
  };
  get_global_defaults: { args: EmptyArgs; result: GlobalDefaults };
  update_global_defaults: {
    args: { next: GlobalDefaults };
    result: GlobalDefaults;
  };
  get_local_rpc_info: { args: EmptyArgs; result: LocalRpcInfo };
  rotate_local_rpc_token: { args: EmptyArgs; result: LocalRpcInfo };
  change_local_rpc_port: { args: { port: number }; result: LocalRpcInfo };
  list_languages: { args: EmptyArgs; result: LanguagePackInfo[] };
  load_language_pack: {
    args: { code: string };
    result: Record<string, unknown>;
  };
  get_lang_dir: { args: EmptyArgs; result: string };
  hide_to_tray: { args: EmptyArgs; result: void };
  exit_application: { args: EmptyArgs; result: void };
  set_close_behavior: {
    args: { behavior: CloseBehavior };
    result: GlobalDefaults;
  };
  check_engines: { args: EmptyArgs; result: EngineStatusInfo[] };
  update_yt_dlp: {
    args: { channel?: YtDlpUpdateChannel | null };
    result: EngineUpdateResult;
  };
  check_gallery_dl_update: {
    args: { channel?: GalleryDlUpdateChannel | null };
    result: EngineUpdateResult;
  };
  update_gallery_dl: {
    args: { channel?: GalleryDlUpdateChannel | null };
    result: EngineUpdateResult;
  };
  update_deno: { args: EmptyArgs; result: EngineUpdateResult };
  update_streamlink: { args: EmptyArgs; result: EngineUpdateResult };
  download_ffmpeg: { args: EmptyArgs; result: EngineUpdateResult };
  check_app_update: { args: EmptyArgs; result: AppUpdateInfo };
  apply_app_update: { args: EmptyArgs; result: AppUpdateApplyResult };
  test_custom_cli_extractor: {
    args: { req: TestCustomCliRequest };
    result: TestCustomCliResponse;
  };
  list_schedules: { args: EmptyArgs; result: ListSchedulesResponse };
  upsert_schedule: {
    args: { req: UpsertScheduleRequest };
    result: ScheduleItem;
  };
  toggle_schedule: {
    args: { id: string; enabled: boolean };
    result: ScheduleItem;
  };
  delete_schedule: { args: { id: string }; result: void };
  run_schedule_now: { args: { id: string }; result: ScheduleItem };
  export_protocol_schema: { args: EmptyArgs; result: string };
  get_app_paths: { args: EmptyArgs; result: AppPathsInfo };
  clear_archives: { args: EmptyArgs; result: number };
  list_site_storage_summary: {
    args: EmptyArgs;
    result: ListSiteStorageSummaryResponse;
  };
  query_download_history: {
    args: { req: QueryDownloadHistoryRequest };
    result: QueryDownloadHistoryResponse;
  };
  delete_download_history: {
    args: { req: DeleteDownloadHistoryRequest };
    result: DeleteDownloadHistoryResponse;
  };
  query_archive_entries: {
    args: { req: QueryArchiveEntriesRequest };
    result: QueryArchiveEntriesResponse;
  };
  delete_archive_entries: {
    args: { req: DeleteArchiveEntriesRequest };
    result: DeleteArchiveEntriesResponse;
  };
  vacuum_history_db: { args: EmptyArgs; result: VacuumHistoryDbResponse };
  open_path_in_explorer: { args: { path: string }; result: void };
  pick_file_dialog: {
    args: {
      title?: string | null;
      filterName?: string | null;
      filterPattern?: string | null;
    };
    result: string | null;
  };
  pick_folder_dialog: {
    args: { title?: string | null };
    result: string | null;
  };
  read_clipboard_text: { args: EmptyArgs; result: string | null };
}

export interface TauriEventMap {
  "core-event": CoreEvent;
  "schedule-updated": ScheduleItem;
  "app-close-requested": void;
}

export function isTauriAvailable(): boolean {
  return typeof window.__TAURI__?.core?.invoke === "function";
}

export function convertFileSrc(raw: string): string {
  const fn = window.__TAURI__?.core?.convertFileSrc;
  if (typeof fn === "function") {
    return fn(raw);
  }
  return raw;
}

export async function invokeCmd<K extends keyof IpcCommands>(
  cmd: K,
  ...args: Record<string, never> extends IpcCommands[K]["args"]
    ? [args?: IpcCommands[K]["args"]]
    : [args: IpcCommands[K]["args"]]
): Promise<IpcCommands[K]["result"]> {
  const invoke = window.__TAURI__?.core?.invoke;
  if (typeof invoke !== "function") {
    throw new Error("Tauri IPC unavailable");
  }
  const payload = args[0] as Record<string, unknown> | undefined;
  const result = await invoke(cmd, payload ?? {});
  return result as IpcCommands[K]["result"];
}

export async function listenEvent<K extends keyof TauriEventMap>(
  eventName: K,
  handler: (event: TauriEvent<TauriEventMap[K]>) => void,
): Promise<UnlistenFn | null> {
  const listen = window.__TAURI__?.event?.listen;
  if (typeof listen !== "function") {
    return null;
  }
  return await listen<TauriEventMap[K]>(eventName, handler);
}
