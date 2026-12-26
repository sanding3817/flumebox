import {
  batch,
  computed,
  effect,
  type ReadonlySignal,
  type Signal,
  signal,
} from "@preact/signals";
import { invokeCmd, isTauriAvailable } from "./ipc";
import type {
  AppPathsInfo,
  AppUpdateInfo,
  CookieProfileSummary,
  CoreEvent,
  EngineKind,
  EngineStatusInfo,
  EnqueueDownloadRequest,
  GlobalDefaults,
  JobStatus,
  JobSummary,
  LanguagePackInfo,
  LocalRpcInfo,
  QualityPreset,
  ScheduleItem,
  ScheduleKind,
  SiteProfile,
  UiJobSummary,
} from "./types/protocol";
import {
  isDeterminateProgress,
  isLiveProgress,
  PROTOCOL_VERSION,
} from "./types/protocol";
import {
  formatError,
  parentDirOf,
  parseAudioQuality,
  parseEngineKind,
  parseFfmpegPreset,
  parsePreferredCodec,
  parseShellArgs,
  resolveImpersonate,
} from "./utils";

export { batch, computed, effect, type ReadonlySignal, type Signal, signal };

export type SettingsTabId =
  | "general"
  | "post"
  | "tools"
  | "profiles"
  | "cookies";

export type JobFilter = "all" | "active" | "completed" | "failed";

export type MainView = "jobs" | "schedules" | "history";

export type InputMode = "single" | "multi";

export interface FilterState {
  status: JobFilter;
  search: string;
  compact: boolean;
}

export interface QualityState {
  preset: QualityPreset;
  customFormatExpr: string;
}

export interface LanguagePackState {
  code: string;
  dict: Record<string, unknown>;
  packs: LanguagePackInfo[];
}

export interface LiveLogLine {
  jobId: string;
  timestamp: string;
  stream: string;
  line: string;
}

export interface JobCountsByStatus {
  all: number;
  active: number;
  completed: number;
  failed: number;
}

export interface OneTimeOptionsState {
  outputDir: string;
  maxItems: string;
  dateAfter: string;
  engine: string;
  codec: string;
  audioQuality: string;
  preset: string;
  suffix: string;
  extractorArgs: string;
  extraArgs: string;
  ignoreArchive: boolean;
  unsupportedSite: boolean;
  customReferer: string;
  liveFromStart: boolean;
  embedThumbnail: boolean;
  embedChapters: boolean;
  embedSubs: boolean;
  writeInfoJson: boolean;
  impersonate: string;
  impersonateCustom: string;
}

export function defaultOneTimeOptions(): OneTimeOptionsState {
  return {
    outputDir: "",
    maxItems: "",
    dateAfter: "",
    engine: "",
    codec: "",
    audioQuality: "",
    preset: "",
    suffix: "",
    extractorArgs: "",
    extraArgs: "",
    ignoreArchive: false,
    unsupportedSite: false,
    customReferer: "",
    liveFromStart: false,
    embedThumbnail: false,
    embedChapters: false,
    embedSubs: false,
    writeInfoJson: false,
    impersonate: "",
    impersonateCustom: "",
  };
}

export interface ScheduleModalState {
  open: boolean;
  item: ScheduleItem | null;
  prefillUrl: string;
  prefillName: string;
  prefillEngine: EngineKind | "";
}

export interface FeedbackState {
  msg: string;
  isErr: boolean;
}

export interface ToastItem {
  id: number;
  message: string;
  kind: "info" | "ok" | "err";
}

export const QUALITY_LABELS: Record<QualityPreset, string> = {
  inherit: "기본값",
  best: "최고화질",
  p2160: "4K",
  p1440: "1440p",
  p1080: "1080p",
  p720: "720p",
  p480: "480p",
  audio_only: "음원만",
  custom: "커스텀",
};

export const CLIPBOARD_PREF_KEY = "cmd_clipboard_watch";

export function isActiveStatus(st: JobStatus): boolean {
  return (
    st === "queued" ||
    st === "analyzing" ||
    st === "running" ||
    st === "post_processing" ||
    st === "paused"
  );
}

// ── Core Reactive Signals (Single Source of Truth) ──────────────────────────

export const coreStatus = signal<"ready" | "preview">("ready");

/** Display order of jobs. */
export const jobOrder = signal<string[]>([]);

/** Bumped ONLY when filterable/sortable job metadata or order changes (never on 0.5s progress ticks). */
export const jobsListRevision = signal<number>(0);

/** Bumped when any running job's speed/bitrate changes so only <StatusBar> recalculates. */
export const speedRevision = signal<number>(0);

/** Per-job fine-grained signals keyed by `job_id` so only the affected <JobCard> re-renders. */
export const jobsById = new Map<string, Signal<UiJobSummary>>();

export const selectedJobId = signal<string | null>(null);
export const logsJobId = signal<string | null>(null);
export const latestLogEvent = signal<LiveLogLine | null>(null);

export const schedules = signal<ScheduleItem[]>([]);
export const scheduleKindFilter = signal<"all" | ScheduleKind>("all");

export const globalDefaults = signal<GlobalDefaults | null>(null);
export const localRpcInfo = signal<LocalRpcInfo | null>(null);
export const siteProfiles = signal<SiteProfile[]>([]);
export const selectedProfileId = signal<string | null>(null);
export const cookieProfiles = signal<CookieProfileSummary[]>([]);
export const engineStatuses = signal<EngineStatusInfo[]>([]);
export const appPaths = signal<AppPathsInfo | null>(null);
export const languagePack = signal<LanguagePackState>({
  code: "ko",
  dict: {},
  packs: [],
});

export const activeMainTab = signal<MainView>("jobs");
export const filterState = signal<FilterState>({
  status: "all",
  search: "",
  compact: false,
});

export const inputMode = signal<InputMode>("single");
export const topUrlSingle = signal<string>("");
export const topUrlMulti = signal<string>("");
export const qualityState = signal<QualityState>({
  preset: "inherit",
  customFormatExpr: "",
});
export const oneTimeOptions = signal<OneTimeOptionsState>(
  defaultOneTimeOptions(),
);

export const openPopover = signal<"none" | "quality" | "options">("none");
export const contextMenuState = signal<{
  jobId: string;
  x: number;
  y: number;
} | null>(null);
export const formatPickerModal = signal<{ open: boolean; url: string }>({
  open: false,
  url: "",
});
export const batchModalOpen = signal<boolean>(false);
export const logsModal = signal<{ open: boolean; jobId: string | null }>({
  open: false,
  jobId: null,
});
export const scheduleModal = signal<ScheduleModalState>({
  open: false,
  item: null,
  prefillUrl: "",
  prefillName: "",
  prefillEngine: "",
});

export const settingsModalOpen = signal<boolean>(false);
export const settingsTab = signal<SettingsTabId>("general");
export const globalSettingsSnapshot = signal<string | null>(null);
export const profileSnapshot = signal<string | null>(null);
export const globalSettingsFormDirty = signal<boolean>(false);
export const profileFormDirty = signal<boolean>(false);
export const rpcPortModalOpen = signal<boolean>(false);
export const closeDialogOpen = signal<boolean>(false);
export const dragOverlayVisible = signal<boolean>(false);

export const tooltipState = signal<{ text: string; rect: DOMRect } | null>(
  null,
);
export const toastItems = signal<ToastItem[]>([]);

export const settingsFeedback = signal<FeedbackState>({
  msg: "",
  isErr: false,
});
export const engineFeedback = signal<FeedbackState>({ msg: "", isErr: false });
export const appUpdateInfo = signal<AppUpdateInfo | null>(null);
export const appUpdateChecking = signal<boolean>(false);
export const appUpdateApplying = signal<boolean>(false);
export const appUpdateFeedback = signal<FeedbackState>({ msg: "", isErr: false });
export const profileFeedback = signal<FeedbackState>({ msg: "", isErr: false });
export const cookieFeedback = signal<FeedbackState>({ msg: "", isErr: false });

export const clipboardWatchEnabled = signal<boolean>(false);
export const lastClipboard = signal<string>("");

// ── Job Signal Lookup Helpers ───────────────────────────────────────────────

export function getJobSignal(jobId: string): Signal<UiJobSummary> | undefined {
  return jobsById.get(jobId);
}

export function getJobSnapshot(jobId: string): UiJobSummary | undefined {
  return jobsById.get(jobId)?.peek();
}

// ── Derived Computed Signals ────────────────────────────────────────────────

export const jobCountsByStatus: ReadonlySignal<JobCountsByStatus> = computed(
  () => {
    void jobsListRevision.value;
    const ids = jobOrder.value;
    let active = 0;
    let completed = 0;
    let failed = 0;
    for (const id of ids) {
      const job = jobsById.get(id)?.peek();
      if (!job) continue;
      if (isActiveStatus(job.status)) active++;
      else if (job.status === "completed") completed++;
      else if (job.status === "failed" || job.status === "cancelled") failed++;
    }
    return { all: ids.length, active, completed, failed };
  },
);

export const filteredJobIds: ReadonlySignal<string[]> = computed(() => {
  void jobsListRevision.value;
  const ids = jobOrder.value;
  const { status, search } = filterState.value;
  const q = search.trim().toLowerCase();
  const out: string[] = [];
  for (const id of ids) {
    const job = jobsById.get(id)?.peek();
    if (!job) continue;
    if (status === "active" && !isActiveStatus(job.status)) continue;
    if (status === "completed" && job.status !== "completed") continue;
    if (
      status === "failed" &&
      job.status !== "failed" &&
      job.status !== "cancelled"
    ) {
      continue;
    }
    if (q) {
      const hit =
        (job.title || "").toLowerCase().includes(q) ||
        (job.url || "").toLowerCase().includes(q) ||
        (job.engine || "").toLowerCase().includes(q) ||
        (job.site_profile_id || "").toLowerCase().includes(q) ||
        (job.quality_label || "").toLowerCase().includes(q);
      if (!hit) continue;
    }
    out.push(id);
  }
  return out;
});

export const totalSpeedBps: ReadonlySignal<number> = computed(() => {
  void jobsListRevision.value;
  void speedRevision.value;
  const ids = jobOrder.value;
  let total = 0;
  for (const id of ids) {
    const job = jobsById.get(id)?.peek();
    if (!job || job.status !== "running") continue;
    if (isLiveProgress(job.progress) && (job.progress.bitrate_bps ?? 0) > 0) {
      total += (job.progress.bitrate_bps ?? 0) / 8;
    } else if (
      isDeterminateProgress(job.progress) &&
      (job.progress.speed_bps ?? 0) > 0
    ) {
      total += job.progress.speed_bps ?? 0;
    }
  }
  return total;
});

export const activeScheduleCount: ReadonlySignal<number> = computed(() => {
  return schedules.value.filter((s) => s.enabled).length;
});

export const filteredSchedules: ReadonlySignal<ScheduleItem[]> = computed(() => {
  const kind = scheduleKindFilter.value;
  const q = filterState.value.search.trim().toLowerCase();
  let list = schedules.value;
  if (kind !== "all") {
    list = list.filter((s) => s.kind === kind);
  }
  if (q) {
    list = list.filter(
      (s) =>
        (s.name || "").toLowerCase().includes(q) ||
        (s.url || "").toLowerCase().includes(q) ||
        (s.last_status || "").toLowerCase().includes(q),
    );
  }
  return list;
});

export const resolvedGlobalCookie: ReadonlySignal<string> = computed(() => {
  return (globalDefaults.value?.default_cookie_profile_id || "").trim();
});

export const settingsDirty: ReadonlySignal<boolean> = computed(() => {
  return globalSettingsFormDirty.value || profileFormDirty.value;
});

export interface StreamPasswordModalState {
  open: boolean;
  url: string;
  flag: string;
  siteLabel: string;
  reason: string;
}

export const streamPasswordModal = signal<StreamPasswordModalState>({
  open: false,
  url: "",
  flag: "--soop-stream-password",
  siteLabel: "",
  reason: "",
});

export function closeStreamPasswordModal(): void {
  streamPasswordModal.value = {
    open: false,
    url: "",
    flag: "--soop-stream-password",
    siteLabel: "",
    reason: "",
  };
}

function detectStreamPasswordFlag(
  url: string,
  siteProfileId: string | null | undefined,
  errMsg: string,
): string | null {
  const lowerErr = errMsg.toLowerCase();
  const explicitMatch = errMsg.match(/(--[a-z0-9-]+-(?:stream-)?password)/i);
  if (explicitMatch) {
    return explicitMatch[1].toLowerCase();
  }
  const hasPasswordHint =
    lowerErr.includes("password") ||
    lowerErr.includes("passcode") ||
    lowerErr.includes("비밀번호");
  if (!hasPasswordHint) return null;
  const lowerUrl = url.toLowerCase();
  const lowerSite = (siteProfileId || "").toLowerCase();
  if (
    lowerSite === "soop" ||
    lowerUrl.includes("sooplive.") ||
    lowerUrl.includes("afreecatv.")
  ) {
    return "--soop-stream-password";
  }
  if (lowerSite && /^[a-z0-9_-]+$/.test(lowerSite)) {
    return `--${lowerSite.replace(/_/g, "-")}-stream-password`;
  }
  return "--stream-password";
}

export const activeOneTimeOptionCount: ReadonlySignal<number> = computed(() => {
  const o = oneTimeOptions.value;
  const allowYtDlpAdv = !o.engine || o.engine === "yt-dlp";
  return [
    Boolean(o.outputDir.trim()),
    Number(o.maxItems) > 0,
    Boolean(o.dateAfter.trim()),
    Boolean(o.engine),
    Boolean(o.codec),
    Boolean(o.audioQuality),
    Boolean(o.preset),
    Boolean(o.suffix.trim()),
    Boolean(o.extractorArgs.trim()),
    Boolean(o.extraArgs.trim()),
    o.ignoreArchive,
    allowYtDlpAdv && o.unsupportedSite,
    allowYtDlpAdv && o.liveFromStart,
    allowYtDlpAdv && o.embedThumbnail,
    allowYtDlpAdv && o.embedChapters,
    allowYtDlpAdv && o.embedSubs,
    allowYtDlpAdv && o.writeInfoJson,
    allowYtDlpAdv && Boolean(resolveImpersonate(o.impersonate, o.impersonateCustom)),
  ].filter(Boolean).length;
});

// ── Unidirectional State Actions ────────────────────────────────────────────

function sameStringArray(a: string[], b: string[]): boolean {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) {
    if (a[i] !== b[i]) return false;
  }
  return true;
}

function speedValueOf(job: UiJobSummary): number {
  if (job.status !== "running") return 0;
  if (isLiveProgress(job.progress)) return (job.progress.bitrate_bps ?? 0) / 8;
  if (isDeterminateProgress(job.progress)) return job.progress.speed_bps ?? 0;
  return 0;
}

/** Replaces the job list while reusing existing per-job signals for minimal re-renders. */
export function replaceJobs(jobs: JobSummary[]): void {
  batch(() => {
    const nextOrder: string[] = [];
    const seen = new Set<string>();
    for (const incoming of jobs) {
      const id = incoming.job_id;
      seen.add(id);
      nextOrder.push(id);
      const existing = jobsById.get(id);
      if (existing) {
        const prev = existing.peek();
        existing.value = {
          ...incoming,
          saved_files: [...incoming.saved_files],
          _speedX:
            incoming.status === "post_processing" ? prev._speedX : undefined,
        };
      } else {
        jobsById.set(
          id,
          signal<UiJobSummary>({
            ...incoming,
            saved_files: [...incoming.saved_files],
          }),
        );
      }
    }
    for (const id of Array.from(jobsById.keys())) {
      if (!seen.has(id)) {
        jobsById.delete(id);
      }
    }
    if (!sameStringArray(jobOrder.peek(), nextOrder)) {
      jobOrder.value = nextOrder;
    }
    if (selectedJobId.peek() && !seen.has(selectedJobId.peek()!)) {
      selectedJobId.value = null;
    }
    jobsListRevision.value++;
    speedRevision.value++;
  });
}

export function removeJob(jobId: string): void {
  batch(() => {
    jobsById.delete(jobId);
    jobOrder.value = jobOrder.peek().filter((id) => id !== jobId);
    if (selectedJobId.peek() === jobId) selectedJobId.value = null;
    if (contextMenuState.peek()?.jobId === jobId) contextMenuState.value = null;
    jobsListRevision.value++;
    speedRevision.value++;
  });
}

export type CoreEventApplyResult =
  | "updated"
  | "reload_needed"
  | "completed"
  | "log"
  | "ignored";

/**
 * Applies a Tauri `core-event` immutably to the target job's signal.
 * Only bumps `jobsListRevision` when status/metadata/filterable fields change so
 * high-frequency progress ticks re-render ONLY that single `<JobCard>`.
 */
export function applyCoreEvent(evt: CoreEvent): CoreEventApplyResult {
  if (!evt.job_id) return "ignored";
  if (evt.event === "log") {
    latestLogEvent.value = {
      jobId: evt.job_id,
      timestamp: evt.timestamp,
      stream: evt.stream,
      line: evt.line,
    };
    return "log";
  }

  const sig = jobsById.get(evt.job_id);
  if (!sig) return "reload_needed";
  const prev = sig.peek();

  switch (evt.event) {
    case "routed":
      batch(() => {
        sig.value = {
          ...prev,
          site_profile_id: evt.site_profile_id ?? null,
          engine: evt.engine,
          routing_source: evt.routing_source,
          status: "queued",
          current_stage: "queued",
          progress: null,
          error_message: null,
          skipped_count: 0,
        };
        jobsListRevision.value++;
        speedRevision.value++;
      });
      return "updated";
    case "analyzing":
      batch(() => {
        sig.value = {
          ...prev,
          status: "analyzing",
          current_stage: "analyzing",
        };
        if (prev.status !== "analyzing") jobsListRevision.value++;
      });
      return "updated";
    case "metadata":
      batch(() => {
        sig.value = {
          ...prev,
          title: evt.title || prev.title,
          thumbnail_url: evt.thumbnail_url || prev.thumbnail_url,
        };
        if (evt.title && evt.title !== prev.title) {
          jobsListRevision.value++;
        }
      });
      return "updated";
    case "progress": {
      const next: UiJobSummary = {
        ...prev,
        status: "running",
        current_stage: "downloading",
        progress: evt.progress,
      };
      const statusChanged = prev.status !== "running";
      const speedChanged = speedValueOf(prev) !== speedValueOf(next);
      batch(() => {
        sig.value = next;
        if (statusChanged) jobsListRevision.value++;
        if (speedChanged || statusChanged) speedRevision.value++;
      });
      return "updated";
    }
    case "post_process": {
      const statusChanged = prev.status !== "post_processing";
      batch(() => {
        sig.value = {
          ...prev,
          status: "post_processing",
          current_stage: `ffmpeg:${evt.stage}`,
          progress: {
            mode: "determinate",
            percent: evt.percent ?? null,
            eta_sec: evt.eta_sec ?? null,
            current_filename: evt.current_file ?? null,
          },
          _speedX: evt.speed_x ?? null,
        };
        if (statusChanged) {
          jobsListRevision.value++;
          speedRevision.value++;
        }
      });
      return "updated";
    }
    case "item_saved": {
      if (evt.skipped) {
        sig.value = {
          ...prev,
          skipped_count: (prev.skipped_count || 0) + 1,
        };
        return "updated";
      }
      const lower = String(evt.path || "").toLowerCase();
      const alreadyExists = prev.saved_files.some(
        (p) => String(p).toLowerCase() === lower,
      );
      const nextFiles = alreadyExists
        ? prev.saved_files
        : [...prev.saved_files, evt.path];
      const parent = parentDirOf(evt.path);
      sig.value = {
        ...prev,
        saved_files: nextFiles,
        output_dir: parent || prev.output_dir,
      };
      return "updated";
    }
    case "completed": {
      const baseProg = isDeterminateProgress(prev.progress) ? prev.progress : {};
      const parent = evt.saved_files.length
        ? parentDirOf(evt.saved_files[0])
        : "";
      batch(() => {
        sig.value = {
          ...prev,
          status: "completed",
          current_stage: "completed",
          saved_files: [...evt.saved_files],
          progress: {
            ...baseProg,
            mode: "determinate",
            percent: 100,
            indeterminate: false,
            status_text: null,
            speed_bps: null,
            eta_sec: 0,
          },
          output_dir: parent || prev.output_dir,
          _speedX: undefined,
        };
        jobsListRevision.value++;
        speedRevision.value++;
      });
      return "completed";
    }
    case "failed": {
      const pwFlag =
        prev.engine === "streamlink"
          ? detectStreamPasswordFlag(prev.url, prev.site_profile_id, evt.message || "")
          : null;
      batch(() => {
        sig.value = {
          ...prev,
          status: "failed",
          current_stage: "failed",
          error_message: evt.message,
          command_line: evt.command_line || prev.command_line,
        };
        jobsListRevision.value++;
        speedRevision.value++;
        if (pwFlag && !streamPasswordModal.peek().open) {
          streamPasswordModal.value = {
            open: true,
            url: prev.url,
            flag: pwFlag,
            siteLabel: prev.site_profile_id || "streamlink",
            reason: evt.message || "",
          };
        }
      });
      return "updated";
    }
    case "cancelled":
      batch(() => {
        sig.value = {
          ...prev,
          status: "cancelled",
          current_stage: "cancelled",
          error_message: evt.message,
        };
        jobsListRevision.value++;
        speedRevision.value++;
      });
      return "updated";
  }
}

// ── Simple State Mutators ───────────────────────────────────────────────────

export function closeAllPopovers(): void {
  batch(() => {
    openPopover.value = "none";
    contextMenuState.value = null;
  });
}

export function setSelectedJobId(id: string | null): void {
  selectedJobId.value = id;
}

export function setSchedules(items: ScheduleItem[]): void {
  schedules.value = [...items];
}

export function upsertScheduleInStore(updated: ScheduleItem): void {
  if (!updated.id) return;
  const current = schedules.peek();
  const idx = current.findIndex((s) => s.id === updated.id);
  if (idx >= 0) {
    const next = [...current];
    next[idx] = updated;
    schedules.value = next;
  } else {
    schedules.value = [updated, ...current];
  }
}

export function setScheduleKindFilter(kind: "all" | ScheduleKind): void {
  scheduleKindFilter.value = kind;
}

export function setActiveMainTab(tab: MainView): void {
  activeMainTab.value =
    tab === "schedules" || tab === "history" ? tab : "jobs";
}

export function setFilterStatus(status: JobFilter): void {
  filterState.value = { ...filterState.peek(), status };
}

export function setFilterSearch(search: string): void {
  filterState.value = { ...filterState.peek(), search };
}

export function toggleCompactView(): void {
  const cur = filterState.peek();
  filterState.value = { ...cur, compact: !cur.compact };
}

export function setInputModeState(mode: InputMode): void {
  inputMode.value = mode === "multi" ? "multi" : "single";
}

export function setQualityPreset(preset: QualityPreset): void {
  qualityState.value = { ...qualityState.peek(), preset };
}

export function setCustomQuality(expr: string): void {
  qualityState.value = { preset: "custom", customFormatExpr: expr };
}

export function patchOneTimeOptions(
  patch: Partial<OneTimeOptionsState>,
): void {
  oneTimeOptions.value = { ...oneTimeOptions.peek(), ...patch };
}

export function resetOneTimeOptions(): void {
  oneTimeOptions.value = defaultOneTimeOptions();
}

export function setGlobalDefaults(defaults: GlobalDefaults | null): void {
  globalDefaults.value = defaults;
}

export function setLocalRpcInfo(info: LocalRpcInfo | null): void {
  localRpcInfo.value = info;
}

export function setSiteProfiles(profiles: SiteProfile[]): void {
  siteProfiles.value = [...profiles];
}

export function upsertLocalSiteProfile(profile: SiteProfile): void {
  const current = siteProfiles.peek();
  const idx = current.findIndex((p) => p.id === profile.id);
  if (idx >= 0) {
    const next = [...current];
    next[idx] = profile;
    siteProfiles.value = next;
  } else {
    siteProfiles.value = [...current, profile];
  }
}

export function setSelectedProfileId(id: string | null): void {
  selectedProfileId.value = id;
}

export function setCookieProfiles(cookies: CookieProfileSummary[]): void {
  cookieProfiles.value = [...cookies];
}

export function setEngineStatuses(engines: EngineStatusInfo[]): void {
  engineStatuses.value = [...engines];
}

export function setAppPaths(paths: AppPathsInfo | null): void {
  appPaths.value = paths;
}

export function setLanguagePack(
  code: string,
  dict: Record<string, unknown>,
): void {
  languagePack.value = { ...languagePack.peek(), code, dict };
}

export function setLanguagePacks(packs: LanguagePackInfo[]): void {
  languagePack.value = { ...languagePack.peek(), packs: [...packs] };
}

export function setSettingsModalOpen(open: boolean): void {
  settingsModalOpen.value = open;
}

export function setSettingsTab(tab: SettingsTabId): void {
  settingsTab.value = tab;
}

export function setGlobalSettingsSnapshot(snapshot: string | null): void {
  batch(() => {
    globalSettingsSnapshot.value = snapshot;
    if (snapshot === null) globalSettingsFormDirty.value = false;
  });
}

export function setProfileSnapshot(snapshot: string | null): void {
  batch(() => {
    profileSnapshot.value = snapshot;
    if (snapshot === null) profileFormDirty.value = false;
  });
}

export function setGlobalSettingsDirty(dirty: boolean): void {
  globalSettingsFormDirty.value = dirty;
}

export function setProfileDirty(dirty: boolean): void {
  profileFormDirty.value = dirty;
}

export function resetSettingsDirty(): void {
  batch(() => {
    globalSettingsSnapshot.value = null;
    profileSnapshot.value = null;
    globalSettingsFormDirty.value = false;
    profileFormDirty.value = false;
  });
}

export function setClipboardWatchEnabled(enabled: boolean): void {
  clipboardWatchEnabled.value = enabled;
}

export function setLastClipboard(text: string): void {
  lastClipboard.value = text;
}

export function openLogsModal(jobId: string): void {
  batch(() => {
    logsJobId.value = jobId;
    logsModal.value = { open: true, jobId };
  });
}

export function closeLogsModal(): void {
  logsModal.value = { open: false, jobId: null };
}

export function openScheduleModal(
  opts: Partial<Omit<ScheduleModalState, "open">> = {},
): void {
  scheduleModal.value = {
    open: true,
    item: opts.item ?? null,
    prefillUrl: opts.prefillUrl ?? "",
    prefillName: opts.prefillName ?? "",
    prefillEngine: opts.prefillEngine ?? "",
  };
}

export function closeScheduleModal(): void {
  scheduleModal.value = {
    open: false,
    item: null,
    prefillUrl: "",
    prefillName: "",
    prefillEngine: "",
  };
}

let nextToastId = 1;
export function pushToast(
  message: string,
  kind: "info" | "ok" | "err" = "info",
  durationMs = 3000,
): void {
  const id = nextToastId++;
  toastItems.value = [...toastItems.peek(), { id, message, kind }];
  if (durationMs > 0) {
    setTimeout(() => dismissToast(id), durationMs);
  }
}

export function dismissToast(id: number): void {
  toastItems.value = toastItems.peek().filter((item) => item.id !== id);
}

export function confirmDiscardUnsavedSettings(
  actionText = "이동할까요?",
): boolean {
  const globalTabs: SettingsTabId[] = ["general", "post", "tools"];
  const dirtyGlobal = globalSettingsFormDirty.peek();
  const dirtyProfile = profileFormDirty.peek();
  if (!dirtyGlobal && !dirtyProfile) return true;
  const activeTab = settingsTab.peek();
  const scope =
    dirtyGlobal && dirtyProfile
      ? "전역 설정 및 사이트 프로파일에"
      : dirtyProfile && activeTab === "profiles"
        ? "현재 편집 중인 프로파일에"
        : dirtyGlobal && globalTabs.includes(activeTab)
          ? "전역 설정에"
          : "설정에";
  return confirm(
    `${scope} 저장하지 않은 변경사항이 있습니다.\n저장하지 않고 ${actionText}`,
  );
}

export function tryCloseSettingsModal(): void {
  if (!confirmDiscardUnsavedSettings("창을 닫을까요?")) return;
  resetSettingsDirty();
  settingsModalOpen.value = false;
}

// ── IPC-Backed Store Actions ────────────────────────────────────────────────

export function buildOneTimePayload(): Partial<EnqueueDownloadRequest> {
  const o = oneTimeOptions.peek();
  const q = qualityState.peek();
  const engine = parseEngineKind(o.engine);
  const maxItemsVal = Number(o.maxItems);
  const allowYtDlpAdv = !engine || engine === "yt-dlp";
  const unsupportedSite = allowYtDlpAdv && o.unsupportedSite;

  return {
    output_dir: o.outputDir.trim() || null,
    max_items: maxItemsVal > 0 ? Math.floor(maxItemsVal) : null,
    date_after: o.dateAfter.trim() || null,
    engine_override: engine,
    quality_preset: q.preset === "inherit" ? null : q.preset,
    preferred_codec: parsePreferredCodec(o.codec),
    audio_quality: parseAudioQuality(o.audioQuality),
    audio_format: "best",
    custom_format_expr:
      q.preset === "custom" ? q.customFormatExpr || null : null,
    ffmpeg_preset: parseFfmpegPreset(o.preset),
    filename_suffix: o.suffix || null,
    extractor_args: o.extractorArgs.trim() || null,
    extra_args: (() => {
      const parsed = parseShellArgs(o.extraArgs);
      return parsed.length > 0 ? parsed : null;
    })(),
    force_generic: false,
    unsupported_site_mode: unsupportedSite,
    custom_referer: unsupportedSite ? o.customReferer.trim() || null : null,
    live_from_start: allowYtDlpAdv && o.liveFromStart,
    embed_thumbnail: allowYtDlpAdv && o.embedThumbnail ? true : null,
    embed_chapters: allowYtDlpAdv && o.embedChapters ? true : null,
    embed_subs: allowYtDlpAdv && o.embedSubs ? true : null,
    write_info_json: allowYtDlpAdv && o.writeInfoJson ? true : null,
    impersonate: allowYtDlpAdv
      ? resolveImpersonate(o.impersonate, o.impersonateCustom)
      : null,
    ignore_archive: o.ignoreArchive,
  };
}

export async function checkAppUpdate(
  silent = false,
): Promise<AppUpdateInfo | null> {
  if (!isTauriAvailable() || appUpdateChecking.peek()) return null;
  appUpdateChecking.value = true;
  if (!silent) {
    appUpdateFeedback.value = { msg: "", isErr: false };
  }
  try {
    const info = await invokeCmd("check_app_update");
    appUpdateInfo.value = info;
    if (!silent) {
      appUpdateFeedback.value = {
        msg: info.message,
        isErr: false,
      };
    }
    return info;
  } catch (err) {
    if (!silent) {
      appUpdateFeedback.value = {
        msg: formatError(err),
        isErr: true,
      };
    }
    return null;
  } finally {
    appUpdateChecking.value = false;
  }
}

export async function loadJobs(): Promise<void> {
  try {
    const res = await invokeCmd("list_jobs", {
      filter: { v: PROTOCOL_VERSION, limit: 500 },
    });
    replaceJobs(res.jobs);
  } catch (err) {
    console.error("loadJobs failed", err);
  }
}

export async function loadSchedules(): Promise<void> {
  try {
    const res = await invokeCmd("list_schedules");
    setSchedules(res.schedules || []);
  } catch (err) {
    console.error("loadSchedules failed", err);
  }
}

export async function ensureAppPaths(): Promise<void> {
  if (!appPaths.peek()) {
    const info = await invokeCmd("get_app_paths").catch(() => null);
    if (info) setAppPaths(info);
  }
}

export async function loadLocalRpcInfo(): Promise<void> {
  try {
    const info = await invokeCmd("get_local_rpc_info");
    setLocalRpcInfo(info);
  } catch {
    setLocalRpcInfo(null);
  }
}

export async function enqueueUrls(
  urls: string[],
  extra: Partial<EnqueueDownloadRequest> = {},
): Promise<void> {
  if (!urls.length) return;
  try {
    const opts = buildOneTimePayload();
    await invokeCmd("enqueue_download", {
      req: { v: PROTOCOL_VERSION, urls, ...opts, ...extra },
    });
    await loadJobs();
  } catch (err) {
    alert(`다운로드 등록 실패: ${formatError(err)}`);
  }
}

export async function openJobInExplorer(
  job: UiJobSummary | undefined,
  revealFile = false,
): Promise<void> {
  if (!job) return;
  let target = job.output_dir;
  if (revealFile && job.saved_files.length === 1) {
    target = job.saved_files[0];
  } else if (!target && job.saved_files.length) {
    target = parentDirOf(job.saved_files[0]);
  }
  await invokeCmd("open_path_in_explorer", { path: target }).catch((err) =>
    alert(`열기 실패: ${formatError(err)}`),
  );
}

export async function refreshCookiesAndProfiles(): Promise<void> {
  const [freshDefaults, freshProfiles, freshCookies] = await Promise.all([
    invokeCmd("get_global_defaults").catch(() => globalDefaults.peek()),
    invokeCmd("list_site_profiles").catch(() => siteProfiles.peek()),
    invokeCmd("list_cookie_profiles").catch(() => cookieProfiles.peek()),
  ]);
  batch(() => {
    if (freshDefaults) globalDefaults.value = freshDefaults;
    siteProfiles.value = [...freshProfiles];
    cookieProfiles.value = [...freshCookies];
  });
}

export async function setGlobalCookieProfileId(
  cookieId: string,
): Promise<void> {
  const prev = await invokeCmd("get_global_defaults");
  const next: GlobalDefaults = {
    ...prev,
    default_cookie_profile_id: cookieId ? cookieId.trim() : null,
  };
  const saved = await invokeCmd("update_global_defaults", { next });
  setGlobalDefaults(saved);
  await refreshCookiesAndProfiles();
  cookieFeedback.value = {
    msg: cookieId
      ? `전역 기본 쿠키를 '${cookieId}'로 지정했습니다. (별도 개별 쿠키가 없는 모든 프로파일에 자동 적용)`
      : "전역 기본 쿠키 지정을 해제했습니다.",
    isErr: false,
  };
}
