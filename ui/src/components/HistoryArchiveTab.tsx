import { batch, effect, signal } from "@preact/signals";
import { useEffect } from "preact/hooks";
import { tf } from "../i18n";
import { invokeCmd, isTauriAvailable } from "../ipc";
import { activeMainTab, enqueueUrls, loadJobs, pushToast } from "../state";
import type {
  ArchiveFormat,
  DownloadHistoryEntry,
  JobStatus,
  ListSiteStorageSummaryResponse,
  QueryArchiveEntriesResponse,
  QueryDownloadHistoryResponse,
  SiteStorageSummary,
} from "../types/protocol";
import { PROTOCOL_VERSION } from "../types/protocol";
import { fmtBytes, formatError } from "../utils";

type HistorySubTab = "history" | "archive";
type HistoryStatusFilter = "all" | "completed" | "failed" | "cancelled";

type ConfirmState =
  | {
      kind: "hist_selected";
      jobIds: string[];
      deleteFiles: boolean;
    }
  | {
      kind: "hist_bulk";
      siteId: string | null;
      excludeScheduled: boolean;
    }
  | {
      kind: "hist_clear_site";
      siteId: string;
      siteName: string;
      excludeScheduled: boolean;
    }
  | {
      kind: "arch_selected";
      siteId: string;
      keys: string[];
    }
  | {
      kind: "arch_query";
      siteId: string;
      query: string;
      matchCount: number;
    }
  | {
      kind: "arch_clear";
      siteId: string;
      siteName: string;
    };

const HISTORY_PAGE_SIZE = 50;
const ARCHIVE_PAGE_SIZE = 100;

// Dedicated signals isolated from `jobsById` / `speedRevision` so active downloads never re-render this tab.
const summaryState = signal<ListSiteStorageSummaryResponse>({
  v: PROTOCOL_VERSION,
  sites: [],
  db_file_bytes: 0,
  total_history_count: 0,
  total_hidden_history_count: 0,
  total_archive_entry_count: 0,
  total_archive_bytes: 0,
});
const selectedSiteId = signal<string | null>(null);
const subTab = signal<HistorySubTab>("history");

const historyResp = signal<QueryDownloadHistoryResponse>({
  v: PROTOCOL_VERSION,
  total_count: 0,
  items: [],
});
const historyQuery = signal<string>("");
const historyStatus = signal<HistoryStatusFilter>("all");
const historyOffset = signal<number>(0);
const historySelectedIds = signal<string[]>([]);

const archiveResp = signal<QueryArchiveEntriesResponse>({
  v: PROTOCOL_VERSION,
  site_id: "",
  format: "none",
  total_count: 0,
  file_bytes: 0,
  has_active_jobs: false,
  matched_tokens: [],
  entries: [],
});
const archiveQuery = signal<string>("");
const archiveOffset = signal<number>(0);
const archiveSelectedKeys = signal<string[]>([]);

const tabBusy = signal<boolean>(false);
const vacuumBusy = signal<boolean>(false);
const tabError = signal<string>("");
const confirmState = signal<ConfirmState | null>(null);

function fmtDateTimeShort(iso: string | null | undefined): string {
  if (!iso) return "-";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  const yy = d.getFullYear();
  const mo = String(d.getMonth() + 1).padStart(2, "0");
  const da = String(d.getDate()).padStart(2, "0");
  const hh = String(d.getHours()).padStart(2, "0");
  const mi = String(d.getMinutes()).padStart(2, "0");
  return `${yy}-${mo}-${da} ${hh}:${mi}`;
}

function fmtSizeOrZero(bytes: number): string {
  if (bytes <= 0) return "0 B";
  return fmtBytes(bytes);
}

function archiveFormatLabel(fmt: ArchiveFormat): string {
  if (fmt === "sqlite") return tf("hist.arch_format_sqlite", "SQLite");
  if (fmt === "text") return tf("hist.arch_format_text", "텍스트");
  return tf("hist.arch_format_none", "없음");
}

function statusBadgeClass(st: JobStatus): string {
  if (st === "completed") return "badge-st-completed";
  if (st === "failed") return "badge-st-failed";
  if (st === "cancelled" || st === "paused") return "badge-st-paused";
  return "badge-engine-yt";
}

function statusLabel(st: JobStatus): string {
  if (st === "completed") return tf("hist.filter_completed", "완료");
  if (st === "failed") return tf("hist.filter_failed", "실패");
  if (st === "cancelled") return tf("hist.filter_cancelled", "취소");
  if (st === "running") return tf("hist.active_badge", "실행 중");
  return st;
}

async function fetchSummary(): Promise<ListSiteStorageSummaryResponse | null> {
  if (!isTauriAvailable()) return null;
  try {
    const res = await invokeCmd("list_site_storage_summary");
    summaryState.value = res;
    return res;
  } catch (err) {
    tabError.value = formatError(err);
    return null;
  }
}

async function fetchHistory(): Promise<void> {
  if (!isTauriAvailable()) return;
  const st = historyStatus.peek();
  try {
    const res = await invokeCmd("query_download_history", {
      req: {
        v: PROTOCOL_VERSION,
        site_id: selectedSiteId.peek(),
        status: st === "all" ? null : st,
        query: historyQuery.peek().trim() || null,
        include_hidden: true,
        limit: HISTORY_PAGE_SIZE,
        offset: historyOffset.peek(),
      },
    });
    batch(() => {
      historyResp.value = res;
      const validIds = new Set(res.items.map((i) => i.job_id));
      historySelectedIds.value = historySelectedIds
        .peek()
        .filter((id) => validIds.has(id));
      tabError.value = "";
    });
  } catch (err) {
    tabError.value = formatError(err);
  }
}

async function fetchArchive(): Promise<void> {
  if (!isTauriAvailable()) return;
  const siteId = selectedSiteId.peek();
  if (!siteId) {
    batch(() => {
      archiveResp.value = {
        v: PROTOCOL_VERSION,
        site_id: "",
        format: "none",
        total_count: 0,
        file_bytes: 0,
        has_active_jobs: false,
        matched_tokens: [],
        entries: [],
      };
      archiveSelectedKeys.value = [];
    });
    return;
  }
  try {
    const res = await invokeCmd("query_archive_entries", {
      req: {
        v: PROTOCOL_VERSION,
        site_id: siteId,
        query: archiveQuery.peek().trim() || null,
        limit: ARCHIVE_PAGE_SIZE,
        offset: archiveOffset.peek(),
      },
    });
    batch(() => {
      archiveResp.value = res;
      const validKeys = new Set(res.entries.map((e) => e.key));
      archiveSelectedKeys.value = archiveSelectedKeys
        .peek()
        .filter((k) => validKeys.has(k));
      tabError.value = "";
    });
  } catch (err) {
    tabError.value = formatError(err);
  }
}

async function refreshAll(): Promise<void> {
  tabBusy.value = true;
  try {
    await Promise.all([
      fetchSummary(),
      subTab.peek() === "history" ? fetchHistory() : fetchArchive(),
    ]);
  } finally {
    tabBusy.value = false;
  }
}

function selectSite(siteId: string | null): void {
  batch(() => {
    selectedSiteId.value = siteId;
    historyOffset.value = 0;
    archiveOffset.value = 0;
    historySelectedIds.value = [];
    archiveSelectedKeys.value = [];
  });
  if (subTab.peek() === "history") {
    void fetchHistory();
  } else {
    void fetchArchive();
  }
}

function switchSubTab(next: HistorySubTab): void {
  subTab.value = next;
  if (next === "history") {
    void fetchHistory();
  } else {
    void fetchArchive();
  }
}

async function executeConfirm(): Promise<void> {
  const dlg = confirmState.peek();
  if (!dlg) return;
  confirmState.value = null;
  tabBusy.value = true;

  try {
    if (dlg.kind === "hist_selected") {
      const res = await invokeCmd("delete_download_history", {
        req: {
          v: PROTOCOL_VERSION,
          mode: "selected_ids",
          job_ids: dlg.jobIds,
          delete_files: dlg.deleteFiles,
        },
      });
      pushToast(
        tf(
          "hist.toast_hist_deleted",
          "기록 {records}건 삭제 완료 (파일 {files}건 · 예약 보호 {sched}건 · 활성 스킵 {active}건)",
          {
            records: res.deleted_records,
            files: res.deleted_files,
            sched: res.skipped_scheduled,
            active: res.skipped_active,
          },
        ),
        "ok",
      );
      historySelectedIds.value = [];
      await Promise.all([fetchSummary(), fetchHistory(), loadJobs()]);
    } else if (dlg.kind === "hist_bulk") {
      const res = await invokeCmd("delete_download_history", {
        req: {
          v: PROTOCOL_VERSION,
          mode: "by_filter",
          site_id: dlg.siteId,
          statuses: ["completed", "failed", "cancelled"],
          exclude_scheduled: dlg.excludeScheduled,
          delete_files: false,
        },
      });
      pushToast(
        tf(
          "hist.toast_hist_deleted",
          "기록 {records}건 삭제 완료 (파일 {files}건 · 예약 보호 {sched}건 · 활성 스킵 {active}건)",
          {
            records: res.deleted_records,
            files: res.deleted_files,
            sched: res.skipped_scheduled,
            active: res.skipped_active,
          },
        ),
        "ok",
      );
      historySelectedIds.value = [];
      await Promise.all([fetchSummary(), fetchHistory(), loadJobs()]);
    } else if (dlg.kind === "hist_clear_site") {
      const res = await invokeCmd("delete_download_history", {
        req: {
          v: PROTOCOL_VERSION,
          mode: "clear_site",
          site_id: dlg.siteId,
          exclude_scheduled: dlg.excludeScheduled,
          delete_files: false,
        },
      });
      pushToast(
        tf(
          "hist.toast_hist_deleted",
          "기록 {records}건 삭제 완료 (파일 {files}건 · 예약 보호 {sched}건 · 활성 스킵 {active}건)",
          {
            records: res.deleted_records,
            files: res.deleted_files,
            sched: res.skipped_scheduled,
            active: res.skipped_active,
          },
        ),
        "ok",
      );
      historySelectedIds.value = [];
      await Promise.all([fetchSummary(), fetchHistory(), loadJobs()]);
    } else if (dlg.kind === "arch_selected") {
      const res = await invokeCmd("delete_archive_entries", {
        req: {
          v: PROTOCOL_VERSION,
          site_id: dlg.siteId,
          mode: "selected_keys",
          keys: dlg.keys,
        },
      });
      pushToast(
        tf(
          "hist.toast_arch_deleted",
          "아카이브 {count}건 제거 완료 (남은 항목 {remaining}건)",
          { count: res.deleted_count, remaining: res.remaining_count },
        ),
        "ok",
      );
      archiveSelectedKeys.value = [];
      await Promise.all([fetchSummary(), fetchArchive()]);
    } else if (dlg.kind === "arch_query") {
      const res = await invokeCmd("delete_archive_entries", {
        req: {
          v: PROTOCOL_VERSION,
          site_id: dlg.siteId,
          mode: "matching_query",
          query: dlg.query,
        },
      });
      pushToast(
        tf(
          "hist.toast_arch_deleted",
          "아카이브 {count}건 제거 완료 (남은 항목 {remaining}건)",
          { count: res.deleted_count, remaining: res.remaining_count },
        ),
        "ok",
      );
      archiveOffset.value = 0;
      archiveSelectedKeys.value = [];
      await Promise.all([fetchSummary(), fetchArchive()]);
    } else if (dlg.kind === "arch_clear") {
      const res = await invokeCmd("delete_archive_entries", {
        req: {
          v: PROTOCOL_VERSION,
          site_id: dlg.siteId,
          mode: "clear_all",
        },
      });
      pushToast(
        tf(
          "hist.toast_arch_deleted",
          "아카이브 {count}건 제거 완료 (남은 항목 {remaining}건)",
          { count: res.deleted_count, remaining: res.remaining_count },
        ),
        "ok",
      );
      archiveOffset.value = 0;
      archiveSelectedKeys.value = [];
      await Promise.all([fetchSummary(), fetchArchive()]);
    }
  } catch (err) {
    const msg = formatError(err);
    tabError.value = msg;
    pushToast(msg, "err", 4500);
  } finally {
    tabBusy.value = false;
  }
}

async function onVacuumDb(): Promise<void> {
  if (!isTauriAvailable() || vacuumBusy.peek()) return;
  vacuumBusy.value = true;
  try {
    const res = await invokeCmd("vacuum_history_db");
    pushToast(
      tf(
        "hist.vacuum_done",
        "history.db 정리 완료 ({before} → {after}, 절감 {reclaimed})",
        {
          before: fmtSizeOrZero(res.before_bytes),
          after: fmtSizeOrZero(res.after_bytes),
          reclaimed: fmtSizeOrZero(res.reclaimed_bytes),
        },
      ),
      "ok",
    );
    await fetchSummary();
  } catch (err) {
    pushToast(formatError(err), "err", 4500);
  } finally {
    vacuumBusy.value = false;
  }
}

function ConfirmModal() {
  const dlg = confirmState.value;
  if (!dlg) return null;

  let title = "";
  let desc = "";
  let isArchive = false;
  if (dlg.kind === "hist_selected") {
    title = tf(
      "hist.confirm_hist_selected_title",
      "다운로드 기록 삭제 ({count}건)",
      { count: dlg.jobIds.length },
    );
    desc = tf(
      "hist.confirm_hist_selected_desc",
      "선택한 다운로드 기록을 history.db에서 영구 삭제합니다. 아카이브 기록은 유지됩니다.",
    );
  } else if (dlg.kind === "hist_bulk") {
    title = tf("hist.confirm_hist_bulk_title", "다운로드 기록 일괄 정리");
    desc = tf(
      "hist.confirm_hist_bulk_desc",
      "조건에 맞는 완료·실패·취소 기록을 history.db에서 영구 삭제합니다. 디스크 파일과 아카이브는 절대 삭제되지 않습니다.",
    );
  } else if (dlg.kind === "hist_clear_site") {
    title = tf("hist.confirm_hist_clear_title", "'{site}' 기록 비우기", {
      site: dlg.siteName,
    });
    desc = tf(
      "hist.confirm_hist_bulk_desc",
      "조건에 맞는 완료·실패·취소 기록을 history.db에서 영구 삭제합니다. 디스크 파일과 아카이브는 절대 삭제되지 않습니다.",
    );
  } else if (dlg.kind === "arch_selected") {
    isArchive = true;
    title = tf(
      "hist.confirm_arch_selected_title",
      "아카이브 항목 삭제 ({count}건)",
      { count: dlg.keys.length },
    );
  } else if (dlg.kind === "arch_query") {
    isArchive = true;
    title = tf(
      "hist.confirm_arch_query_title",
      "필터 결과 아카이브 삭제 ({count}건)",
      { count: dlg.matchCount },
    );
  } else {
    isArchive = true;
    title = tf("hist.confirm_arch_clear_title", "'{site}' 아카이브 초기화", {
      site: dlg.siteName,
    });
  }

  return (
    <div
      class="modal-backdrop"
      id="history-confirm-modal"
      onClick={(e) => {
        if (e.target === e.currentTarget) confirmState.value = null;
      }}
    >
      <div class="modal-card" style={{ maxWidth: "460px" }}>
        <div class="modal-header">
          <div class="modal-title-group">
            <span>{title}</span>
          </div>
          <button
            type="button"
            class="icon-btn"
            onClick={() => {
              confirmState.value = null;
            }}
          >
            ✕
          </button>
        </div>
        <div class="modal-body">
          {isArchive ? (
            <div class="history-confirm-notice">
              {tf(
                "hist.confirm_arch_notice",
                "실제 파일은 삭제되지 않으며 중복 방지 기록만 제거됩니다. 삭제한 항목은 다음 실행 시 다시 다운로드할 수 있습니다.",
              )}
            </div>
          ) : (
            <p class="meta-dim" style={{ margin: "0 0 10px" }}>
              {desc}
            </p>
          )}

          {dlg.kind === "hist_selected" && (
            <label class="pop-check">
              <input
                type="checkbox"
                checked={dlg.deleteFiles}
                onChange={(e) => {
                  confirmState.value = {
                    ...dlg,
                    deleteFiles: e.currentTarget.checked,
                  };
                }}
              />
              <span>
                {tf(
                  "hist.confirm_delete_files",
                  "디스크에 저장된 실제 파일도 함께 삭제 (기본 해제)",
                )}
              </span>
            </label>
          )}

          {(dlg.kind === "hist_bulk" || dlg.kind === "hist_clear_site") && (
            <label class="pop-check">
              <input
                type="checkbox"
                checked={dlg.excludeScheduled}
                onChange={(e) => {
                  confirmState.value = {
                    ...dlg,
                    excludeScheduled: e.currentTarget.checked,
                  };
                }}
              />
              <span>
                {tf(
                  "hist.confirm_exclude_scheduled",
                  "예약 감시 연결 기록 제외 (기본 켜짐)",
                )}
              </span>
            </label>
          )}
        </div>
        <div class="modal-footer row-between">
          <div />
          <div class="btn-group">
            <button
              type="button"
              class="btn-subtle"
              onClick={() => {
                confirmState.value = null;
              }}
            >
              {tf("common.cancel", "취소")}
            </button>
            <button
              type="button"
              class="btn-danger"
              onClick={() => void executeConfirm()}
            >
              {tf("hist.confirm_btn_delete", "삭제 실행")}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}

export function HistoryArchiveTab() {
  const visible = activeMainTab.value === "history";

  useEffect(() => {
    return effect(() => {
      if (activeMainTab.value === "history") {
        void refreshAll();
      }
    });
  }, []);

  if (!visible) {
    return (
      <section class="history-view hidden" id="history-archive-view" />
    );
  }

  const summary = summaryState.value;
  const curSiteId = selectedSiteId.value;
  const curSubTab = subTab.value;
  const hResp = historyResp.value;
  const hQuery = historyQuery.value;
  const hStatus = historyStatus.value;
  const hOffset = historyOffset.value;
  const hSelected = historySelectedIds.value;
  const aResp = archiveResp.value;
  const aQuery = archiveQuery.value;
  const aOffset = archiveOffset.value;
  const aSelected = archiveSelectedKeys.value;
  const busy = tabBusy.value;
  const vacBusy = vacuumBusy.value;
  const errText = tabError.value;

  const selectedSite: SiteStorageSummary | undefined = curSiteId
    ? summary.sites.find((s) => s.site_id === curSiteId)
    : undefined;
  const siteTitle = selectedSite
    ? selectedSite.display_name
    : tf("hist.all_sites", "전체 사이트");
  const siteHistoryTotal = selectedSite
    ? selectedSite.history_count
    : summary.total_history_count;
  const siteArchiveTotal = selectedSite
    ? selectedSite.archive_entry_count
    : summary.total_archive_entry_count;
  const siteHasActive =
    selectedSite?.has_active_jobs === true ||
    (curSiteId !== null && aResp.has_active_jobs);

  const activeLockTip = tf(
    "hist.active_lock_tip",
    "이 사이트에 실행 중인 작업이 있어 아카이브 수정·삭제가 차단됩니다.",
  );

  const hAllChecked =
    hResp.items.length > 0 &&
    hResp.items.every((item) => hSelected.includes(item.job_id));
  const aAllChecked =
    aResp.entries.length > 0 &&
    aResp.entries.every((item) => aSelected.includes(item.key));

  const hStart = hResp.total_count === 0 ? 0 : hOffset + 1;
  const hEnd = Math.min(hOffset + hResp.items.length, hResp.total_count);
  const aStart = aResp.total_count === 0 ? 0 : aOffset + 1;
  const aEnd = Math.min(aOffset + aResp.entries.length, aResp.total_count);

  const toggleHistoryId = (jobId: string, checked: boolean): void => {
    const cur = historySelectedIds.peek();
    if (checked) {
      if (!cur.includes(jobId)) historySelectedIds.value = [...cur, jobId];
    } else {
      historySelectedIds.value = cur.filter((id) => id !== jobId);
    }
  };

  const toggleAllHistory = (checked: boolean): void => {
    historySelectedIds.value = checked
      ? hResp.items.map((item) => item.job_id)
      : [];
  };

  const toggleArchiveKey = (key: string, checked: boolean): void => {
    const cur = archiveSelectedKeys.peek();
    if (checked) {
      if (!cur.includes(key)) archiveSelectedKeys.value = [...cur, key];
    } else {
      archiveSelectedKeys.value = cur.filter((k) => k !== key);
    }
  };

  const toggleAllArchive = (checked: boolean): void => {
    archiveSelectedKeys.value = checked
      ? aResp.entries.map((entry) => entry.key)
      : [];
  };

  const onRedownload = async (entry: DownloadHistoryEntry): Promise<void> => {
    try {
      await enqueueUrls([entry.url]);
      pushToast(
        tf("hist.toast_redownload", "다운로드 큐에 다시 등록했습니다."),
        "ok",
      );
      await fetchSummary();
    } catch (err) {
      pushToast(formatError(err), "err", 4500);
    }
  };

  const onOpenFolder = async (entry: DownloadHistoryEntry): Promise<void> => {
    if (!entry.output_dir) return;
    try {
      await invokeCmd("open_path_in_explorer", { path: entry.output_dir });
    } catch (err) {
      pushToast(formatError(err), "err", 4500);
    }
  };

  const sitesWithArchives = summary.sites.filter(
    (s) => s.archive_entry_count > 0 || s.archive_format !== "none",
  );

  return (
    <>
      <section class="history-view" id="history-archive-view">
        {/* Left: Site storage list */}
        <aside class="history-sidebar">
          <div class="history-sidebar-header">
            {tf("hist.sites_header", "사이트별 저장 현황")}
          </div>

          <div class="history-site-list">
            <button
              type="button"
              class={`history-site-card${curSiteId === null ? " active" : ""}`}
              onClick={() => selectSite(null)}
            >
              <div class="history-site-top">
                <span class="history-site-name">
                  {tf("hist.all_sites", "전체 사이트")}
                </span>
                {summary.total_hidden_history_count > 0 && (
                  <span class="badge history-badge-hidden">
                    {tf("hist.hidden_count", "숨김 {count}", {
                      count: summary.total_hidden_history_count,
                    })}
                  </span>
                )}
              </div>
              <div class="history-site-meta">
                {tf(
                  "hist.site_meta",
                  "기록 {hist} · 아카이브 {arch} · {size}",
                  {
                    hist: summary.total_history_count,
                    arch: summary.total_archive_entry_count,
                    size: fmtSizeOrZero(summary.total_archive_bytes),
                  },
                )}
              </div>
            </button>

            {summary.sites.map((site) => (
              <button
                key={site.site_id}
                type="button"
                class={`history-site-card${curSiteId === site.site_id ? " active" : ""}`}
                onClick={() => selectSite(site.site_id)}
              >
                <div class="history-site-top">
                  <span class="history-site-name">{site.display_name}</span>
                  {site.has_active_jobs && (
                    <span class="badge history-badge-active">
                      {tf("hist.active_badge", "실행 중")}
                    </span>
                  )}
                </div>
                <div class="history-site-id mono">{site.site_id}</div>
                <div class="history-site-meta">
                  <span>
                    {tf(
                      "hist.site_meta",
                      "기록 {hist} · 아카이브 {arch} · {size}",
                      {
                        hist: site.history_count,
                        arch: site.archive_entry_count,
                        size: fmtSizeOrZero(site.archive_file_bytes),
                      },
                    )}
                  </span>
                  {site.hidden_history_count > 0 && (
                    <span class="badge history-badge-hidden">
                      {tf("hist.hidden_count", "숨김 {count}", {
                        count: site.hidden_history_count,
                      })}
                    </span>
                  )}
                </div>
              </button>
            ))}
          </div>

          <div class="history-sidebar-footer">
            <div class="meta-dim tabular" style={{ fontSize: "11px" }}>
              {tf("hist.db_size", "DB 크기: {size}", {
                size: fmtSizeOrZero(summary.db_file_bytes),
              })}
            </div>
            <button
              type="button"
              class="btn-subtle btn-sm"
              id="btn-history-vacuum"
              disabled={vacBusy}
              onClick={() => void onVacuumDb()}
            >
              {vacBusy
                ? tf("hist.vacuum_running", "정리 중...")
                : tf("hist.vacuum", "DB 용량 정리")}
            </button>
          </div>
        </aside>

        {/* Right: Detail panel */}
        <div class="history-main">
          <div class="history-main-header">
            <div class="history-main-title">
              <span>{siteTitle}</span>
              {selectedSite && (
                <span class="version-pill mono">{selectedSite.site_id}</span>
              )}
              {siteHasActive && (
                <span class="badge history-badge-active">
                  {tf("hist.active_badge", "실행 중")}
                </span>
              )}
            </div>
            <div class="btn-group">
              <div class="history-subtabs">
                <button
                  type="button"
                  id="btn-hist-sub-history"
                  class={`history-subtab${curSubTab === "history" ? " active" : ""}`}
                  onClick={() => switchSubTab("history")}
                >
                  {tf("hist.sub_history", "다운로드 기록 ({count})", {
                    count: siteHistoryTotal,
                  })}
                </button>
                <button
                  type="button"
                  id="btn-hist-sub-archive"
                  class={`history-subtab${curSubTab === "archive" ? " active" : ""}`}
                  onClick={() => switchSubTab("archive")}
                >
                  {tf("hist.sub_archive", "중복방지 아카이브 ({count})", {
                    count: siteArchiveTotal,
                  })}
                </button>
              </div>
              <button
                type="button"
                class="btn-subtle btn-sm"
                disabled={busy}
                onClick={() => void refreshAll()}
              >
                {tf("hist.refresh", "새로고침")}
              </button>
            </div>
          </div>

          {siteHasActive && (
            <div class="history-active-banner">
              {tf(
                "hist.active_banner",
                "이 사이트에 활성 작업이 실행 중입니다. 작업 완료·중지 전에는 아카이브 및 전체 기록 정리가 잠깁니다.",
              )}
            </div>
          )}

          {errText && <div class="feedback-line err">{errText}</div>}

          {curSubTab === "history" ? (
            <>
              <div class="history-toolbar">
                <div class="history-toolbar-left">
                  <div class="filter-tabs">
                    {(
                      [
                        ["all", tf("hist.filter_all", "전체")],
                        ["completed", tf("hist.filter_completed", "완료")],
                        ["failed", tf("hist.filter_failed", "실패")],
                        ["cancelled", tf("hist.filter_cancelled", "취소")],
                      ] as const
                    ).map(([code, label]) => (
                      <button
                        key={code}
                        type="button"
                        class={`filter-tab${hStatus === code ? " active" : ""}`}
                        onClick={() => {
                          batch(() => {
                            historyStatus.value = code;
                            historyOffset.value = 0;
                            historySelectedIds.value = [];
                          });
                          void fetchHistory();
                        }}
                      >
                        {label}
                      </button>
                    ))}
                  </div>
                  <input
                    type="text"
                    class="history-search"
                    placeholder={tf(
                      "hist.search_ph",
                      "제목 · URL · @계정 · 폴더 검색",
                    )}
                    value={hQuery}
                    onInput={(e) => {
                      historyQuery.value = e.currentTarget.value;
                    }}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") {
                        historyOffset.value = 0;
                        void fetchHistory();
                      }
                    }}
                  />
                </div>
                <div class="history-toolbar-right">
                  <button
                    type="button"
                    class="btn-subtle btn-sm"
                    disabled={hSelected.length === 0 || busy}
                    onClick={() => {
                      confirmState.value = {
                        kind: "hist_selected",
                        jobIds: [...hSelected],
                        deleteFiles: false,
                      };
                    }}
                  >
                    {tf("hist.delete_selected", "선택 삭제")}
                    {hSelected.length > 0 ? ` (${hSelected.length})` : ""}
                  </button>
                  <button
                    type="button"
                    class="btn-subtle btn-sm"
                    disabled={busy}
                    onClick={() => {
                      confirmState.value = {
                        kind: "hist_bulk",
                        siteId: curSiteId,
                        excludeScheduled: true,
                      };
                    }}
                  >
                    {tf("hist.clean_done_failed", "완료·실패 정리")}
                  </button>
                  <button
                    type="button"
                    class="btn-danger btn-sm"
                    disabled={
                      curSiteId === null || siteHasActive || busy
                    }
                    title={
                      curSiteId === null
                        ? tf(
                            "hist.clear_site_need_site",
                            "특정 사이트를 선택하면 사용할 수 있습니다",
                          )
                        : siteHasActive
                          ? activeLockTip
                          : undefined
                    }
                    onClick={() => {
                      if (!curSiteId) return;
                      confirmState.value = {
                        kind: "hist_clear_site",
                        siteId: curSiteId,
                        siteName: siteTitle,
                        excludeScheduled: true,
                      };
                    }}
                  >
                    {tf("hist.clear_site", "이 사이트 기록 비우기")}
                  </button>
                </div>
              </div>

              <div class="history-list-wrap">
                {hResp.items.length > 0 && (
                  <label class="history-select-row">
                    <input
                      type="checkbox"
                      checked={hAllChecked}
                      onChange={(e) => toggleAllHistory(e.currentTarget.checked)}
                    />
                    <span>{tf("hist.select_all", "페이지 전체 선택")}</span>
                  </label>
                )}

                {hResp.items.length === 0 ? (
                  <div class="empty-state">
                    <div class="empty-icon">📚</div>
                    <div>
                      {tf(
                        "hist.empty_history",
                        "조건에 맞는 다운로드 기록이 없습니다.",
                      )}
                    </div>
                  </div>
                ) : (
                  hResp.items.map((entry) => {
                    const checked = hSelected.includes(entry.job_id);
                    const isEntryActive =
                      entry.status === "queued" ||
                      entry.status === "analyzing" ||
                      entry.status === "running" ||
                      entry.status === "post_processing" ||
                      entry.status === "paused";
                    return (
                      <div key={entry.job_id} class="history-row">
                        <input
                          type="checkbox"
                          checked={checked}
                          disabled={isEntryActive}
                          onChange={(e) =>
                            toggleHistoryId(
                              entry.job_id,
                              e.currentTarget.checked,
                            )
                          }
                        />
                        <div class="history-row-body">
                          <div class="history-row-head">
                            <span
                              class={`badge ${statusBadgeClass(entry.status)}`}
                            >
                              {statusLabel(entry.status)}
                            </span>
                            {curSiteId === null && (
                              <span class="version-pill mono">
                                {entry.site_id}
                              </span>
                            )}
                            {entry.list_hidden && (
                              <span class="badge history-badge-hidden">
                                {tf("hist.hidden_badge", "목록 숨김")}
                              </span>
                            )}
                            {entry.linked_to_schedule && (
                              <span class="badge history-badge-sched">
                                {tf("hist.sched_badge", "예약 연결")}
                              </span>
                            )}
                            <span
                              class="history-row-title"
                              title={entry.title || entry.url}
                            >
                              {entry.title || entry.url}
                            </span>
                          </div>
                          <div
                            class="history-row-url mono"
                            title={entry.url}
                          >
                            {entry.url}
                          </div>
                          <div class="history-row-meta">
                            <span>{entry.engine}</span>
                            <span>·</span>
                            <span>
                              {tf("hist.files_count", "파일 {count}개", {
                                count: entry.saved_file_count,
                              })}
                            </span>
                            <span>·</span>
                            <span>{fmtDateTimeShort(entry.updated_at)}</span>
                            {entry.error_message && (
                              <>
                                <span>·</span>
                                <span
                                  style={{ color: "var(--danger)" }}
                                  title={entry.error_message}
                                >
                                  {entry.error_message}
                                </span>
                              </>
                            )}
                          </div>
                        </div>
                        <div class="history-row-actions">
                          <button
                            type="button"
                            class="btn-subtle btn-sm"
                            disabled={!entry.output_dir}
                            onClick={() => void onOpenFolder(entry)}
                          >
                            {tf("hist.open_folder", "폴더 열기")}
                          </button>
                          <button
                            type="button"
                            class="btn-subtle btn-sm"
                            onClick={() => void onRedownload(entry)}
                          >
                            {tf("hist.redownload", "다시 받기")}
                          </button>
                          <button
                            type="button"
                            class="btn-danger btn-sm"
                            disabled={isEntryActive || busy}
                            title={isEntryActive ? activeLockTip : undefined}
                            onClick={() => {
                              confirmState.value = {
                                kind: "hist_selected",
                                jobIds: [entry.job_id],
                                deleteFiles: false,
                              };
                            }}
                          >
                            {tf("common.delete", "삭제")}
                          </button>
                        </div>
                      </div>
                    );
                  })
                )}
              </div>

              <div class="history-pagination">
                <span>
                  {tf("hist.page_info", "{start}–{end} / 총 {total}건", {
                    start: hStart,
                    end: hEnd,
                    total: hResp.total_count,
                  })}
                </span>
                <div class="btn-group">
                  <button
                    type="button"
                    class="btn-subtle btn-sm"
                    disabled={hOffset <= 0 || busy}
                    onClick={() => {
                      historyOffset.value = Math.max(
                        0,
                        hOffset - HISTORY_PAGE_SIZE,
                      );
                      void fetchHistory();
                    }}
                  >
                    {tf("hist.prev_page", "이전")}
                  </button>
                  <button
                    type="button"
                    class="btn-subtle btn-sm"
                    disabled={
                      hOffset + HISTORY_PAGE_SIZE >= hResp.total_count || busy
                    }
                    onClick={() => {
                      historyOffset.value = hOffset + HISTORY_PAGE_SIZE;
                      void fetchHistory();
                    }}
                  >
                    {tf("hist.next_page", "다음")}
                  </button>
                </div>
              </div>
            </>
          ) : curSiteId === null ? (
            <div class="empty-state">
              <div class="empty-icon">🗂</div>
              <div>
                {tf(
                  "hist.arch_select_site_prompt",
                  "아카이브를 조회·정리하려면 좌측에서 사이트를 선택하세요.",
                )}
              </div>
              {sitesWithArchives.length > 0 && (
                <div class="history-site-chips">
                  {sitesWithArchives.map((s) => (
                    <button
                      key={s.site_id}
                      type="button"
                      class="btn-subtle btn-sm"
                      onClick={() => selectSite(s.site_id)}
                    >
                      {s.display_name} ({s.archive_entry_count})
                    </button>
                  ))}
                </div>
              )}
            </div>
          ) : (
            <>
              <div class="history-toolbar">
                <div class="history-toolbar-left">
                  <input
                    type="text"
                    class="history-search history-arch-search"
                    placeholder={tf(
                      "hist.arch_search_ph",
                      "ID, 추출기 검색 또는 URL 붙여넣기",
                    )}
                    value={aQuery}
                    onInput={(e) => {
                      archiveQuery.value = e.currentTarget.value;
                    }}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") {
                        archiveOffset.value = 0;
                        void fetchArchive();
                      }
                    }}
                  />
                  <span class="version-pill mono">
                    {archiveFormatLabel(aResp.format)} ·{" "}
                    {fmtSizeOrZero(aResp.file_bytes)}
                  </span>
                </div>
                <div class="history-toolbar-right">
                  <button
                    type="button"
                    class="btn-subtle btn-sm"
                    disabled={aSelected.length === 0 || siteHasActive || busy}
                    title={siteHasActive ? activeLockTip : undefined}
                    onClick={() => {
                      confirmState.value = {
                        kind: "arch_selected",
                        siteId: curSiteId,
                        keys: [...aSelected],
                      };
                    }}
                  >
                    {tf("hist.delete_selected", "선택 삭제")}
                    {aSelected.length > 0 ? ` (${aSelected.length})` : ""}
                  </button>
                  <button
                    type="button"
                    class="btn-subtle btn-sm"
                    disabled={
                      !aQuery.trim() ||
                      aResp.total_count === 0 ||
                      siteHasActive ||
                      busy
                    }
                    title={siteHasActive ? activeLockTip : undefined}
                    onClick={() => {
                      confirmState.value = {
                        kind: "arch_query",
                        siteId: curSiteId,
                        query: aQuery.trim(),
                        matchCount: aResp.total_count,
                      };
                    }}
                  >
                    {tf("hist.arch_delete_matching", "필터 결과 삭제")}
                  </button>
                  <button
                    type="button"
                    class="btn-danger btn-sm"
                    disabled={
                      aResp.format === "none" || siteHasActive || busy
                    }
                    title={siteHasActive ? activeLockTip : undefined}
                    onClick={() => {
                      confirmState.value = {
                        kind: "arch_clear",
                        siteId: curSiteId,
                        siteName: siteTitle,
                      };
                    }}
                  >
                    {tf("hist.arch_clear", "이 사이트 아카이브 초기화")}
                  </button>
                </div>
              </div>

              {aResp.matched_tokens.length > 0 && (
                <div class="history-token-hint mono">
                  {tf("hist.arch_url_tokens", "URL 추출 ID 매칭: {tokens}", {
                    tokens: aResp.matched_tokens.join(", "),
                  })}
                </div>
              )}

              <div class="history-list-wrap">
                {aResp.entries.length === 0 ? (
                  <div class="empty-state">
                    <div class="empty-icon">🧾</div>
                    <div>
                      {tf(
                        "hist.arch_empty",
                        "저장된 중복방지 아카이브 항목이 없습니다.",
                      )}
                    </div>
                  </div>
                ) : (
                  <table class="history-arch-table">
                    <thead>
                      <tr>
                        <th style={{ width: "34px" }}>
                          <input
                            type="checkbox"
                            checked={aAllChecked}
                            disabled={siteHasActive}
                            onChange={(e) =>
                              toggleAllArchive(e.currentTarget.checked)
                            }
                          />
                        </th>
                        <th style={{ width: "160px" }}>
                          {tf("hist.arch_col_extractor", "추출기")}
                        </th>
                        <th>{tf("hist.arch_col_id", "항목 ID")}</th>
                      </tr>
                    </thead>
                    <tbody>
                      {aResp.entries.map((entry) => {
                        const checked = aSelected.includes(entry.key);
                        return (
                          <tr key={entry.key}>
                            <td>
                              <input
                                type="checkbox"
                                checked={checked}
                                disabled={siteHasActive}
                                onChange={(e) =>
                                  toggleArchiveKey(
                                    entry.key,
                                    e.currentTarget.checked,
                                  )
                                }
                              />
                            </td>
                            <td class="mono">{entry.extractor}</td>
                            <td
                              class="mono history-arch-id"
                              title={entry.raw_line}
                            >
                              {entry.entry_id}
                            </td>
                          </tr>
                        );
                      })}
                    </tbody>
                  </table>
                )}
              </div>

              <div class="history-pagination">
                <span>
                  {tf("hist.page_info", "{start}–{end} / 총 {total}건", {
                    start: aStart,
                    end: aEnd,
                    total: aResp.total_count,
                  })}
                </span>
                <div class="btn-group">
                  <button
                    type="button"
                    class="btn-subtle btn-sm"
                    disabled={aOffset <= 0 || busy}
                    onClick={() => {
                      archiveOffset.value = Math.max(
                        0,
                        aOffset - ARCHIVE_PAGE_SIZE,
                      );
                      void fetchArchive();
                    }}
                  >
                    {tf("hist.prev_page", "이전")}
                  </button>
                  <button
                    type="button"
                    class="btn-subtle btn-sm"
                    disabled={
                      aOffset + ARCHIVE_PAGE_SIZE >= aResp.total_count || busy
                    }
                    onClick={() => {
                      archiveOffset.value = aOffset + ARCHIVE_PAGE_SIZE;
                      void fetchArchive();
                    }}
                  >
                    {tf("hist.next_page", "다음")}
                  </button>
                </div>
              </div>
            </>
          )}
        </div>
      </section>
      <ConfirmModal />
    </>
  );
}
