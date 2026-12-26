import { useEffect } from "preact/hooks";
import {
  initI18n,
  loadAndApplyLanguage,
  populateLanguageSelector,
  tf,
} from "./i18n";
import { invokeCmd, isTauriAvailable, listenEvent } from "./ipc";
import {
  activeMainTab,
  activeScheduleCount,
  appPaths,
  appUpdateInfo,
  applyCoreEvent,
  batch,
  batchModalOpen,
  checkAppUpdate,
  CLIPBOARD_PREF_KEY,
  clipboardWatchEnabled,
  closeAllPopovers,
  closeDialogOpen,
  closeLogsModal,
  closeScheduleModal,
  closeStreamPasswordModal,
  coreStatus,
  dragOverlayVisible,
  effect,
  engineStatuses,
  enqueueUrls,
  filterState,
  formatPickerModal,
  jobCountsByStatus,
  lastClipboard,
  loadJobs,
  loadSchedules,
  logsModal,
  rpcPortModalOpen,
  scheduleModal,
  schedules,
  setActiveMainTab,
  setAppPaths,
  setClipboardWatchEnabled,
  setEngineStatuses,
  setFilterSearch,
  setFilterStatus,
  setGlobalDefaults,
  setLastClipboard,
  setSettingsModalOpen,
  setSettingsTab,
  settingsModalOpen,
  streamPasswordModal,
  toggleCompactView,
  topUrlSingle,
  totalSpeedBps,
  tryCloseSettingsModal,
  upsertScheduleInStore,
} from "./state";
import { extractUrls, fmtSpeed } from "./utils";
import { CloseDialog } from "./components/CloseDialog";
import { HelpTooltip } from "./components/HelpTooltip";
import { HistoryArchiveTab } from "./components/HistoryArchiveTab";
import { JobList } from "./components/JobList";
import { LogModal } from "./components/LogModal";
import { ScheduleModal } from "./components/ScheduleModal";
import { ScheduleTab } from "./components/ScheduleTab";
import { SettingsModal } from "./components/SettingsModal";
import { StreamPasswordModal } from "./components/StreamPasswordModal";
import { ToastContainer } from "./components/ToastContainer";
import { TopBar } from "./components/TopBar";

function SubToolbar() {
  const tab = activeMainTab.value;
  const f = filterState.value;
  const counts = jobCountsByStatus.value;
  const activeSched = activeScheduleCount.value;
  const totalSched = schedules.value.length;
  const isSched = tab === "schedules";
  const isHistory = tab === "history";

  return (
    <nav class="sub-toolbar">
      <div class="sub-toolbar-left">
        <div class="filter-tabs" id="filter-tabs">
          <button
            type="button"
            class={`filter-tab${!isSched && !isHistory && f.status === "all" ? " active" : ""}`}
            onClick={() => {
              setFilterStatus("all");
              setActiveMainTab("jobs");
            }}
          >
            <span>{tf("nav.all", "전체")}</span> (
            <span id="cnt-all">{counts.all}</span>)
          </button>
          <button
            type="button"
            class={`filter-tab${!isSched && !isHistory && f.status === "active" ? " active" : ""}`}
            onClick={() => {
              setFilterStatus("active");
              setActiveMainTab("jobs");
            }}
          >
            <span>{tf("nav.active", "진행중")}</span> (
            <span id="cnt-active">{counts.active}</span>)
          </button>
          <button
            type="button"
            class={`filter-tab${!isSched && !isHistory && f.status === "completed" ? " active" : ""}`}
            onClick={() => {
              setFilterStatus("completed");
              setActiveMainTab("jobs");
            }}
          >
            <span>{tf("nav.completed", "완료")}</span> (
            <span id="cnt-completed">{counts.completed}</span>)
          </button>
          <button
            type="button"
            class={`filter-tab${!isSched && !isHistory && f.status === "failed" ? " active" : ""}`}
            onClick={() => {
              setFilterStatus("failed");
              setActiveMainTab("jobs");
            }}
          >
            <span>{tf("nav.failed", "실패")}</span> (
            <span id="cnt-failed">{counts.failed}</span>)
          </button>
        </div>
        <button
          type="button"
          class={`schedule-nav-tab${isSched ? " active" : ""}`}
          id="btn-tab-schedules"
          title="실시간 라이브 감시 및 정기 수집 예약 관리"
          onClick={() => {
            setActiveMainTab("schedules");
            void loadSchedules();
          }}
        >
          <span
            class={`sched-dot${activeSched === 0 ? " hidden" : ""}`}
            id="sched-active-dot"
          />
          <span>
            <span>{tf("nav.schedules", "⏰ 예약 감시")}</span> (
            <span id="cnt-schedules">{activeSched || totalSched}</span>)
          </span>
        </button>
        <button
          type="button"
          class={`schedule-nav-tab${isHistory ? " active" : ""}`}
          id="btn-tab-history"
          title={tf("nav.history_title", "사이트별 다운로드 기록 및 중복방지 아카이브 조회·정리")}
          onClick={() => setActiveMainTab("history")}
        >
          <span>{tf("nav.history", "📚 기록·아카이브")}</span>
        </button>
      </div>

      <div class="toolbar-right">
        <input
          type="text"
          id="search-input"
          class="search-input"
          placeholder={tf("nav.search_ph", "제목 · URL · 엔진 검색")}
          value={f.search}
          onInput={(e) => setFilterSearch(e.currentTarget.value)}
        />
        <button
          type="button"
          class="icon-btn"
          id="btn-view-toggle"
          title="카드 / 컴팩트 리스트 뷰 전환"
          onClick={toggleCompactView}
        >
          {f.compact ? "▤" : "☰"}
        </button>
        <button
          type="button"
          class="util-btn"
          id="btn-open-settings"
          title="전역 설정 · 화질/리먹싱 · Tools · 프로파일 · 쿠키"
          onClick={() => setSettingsModalOpen(true)}
        >
          {tf("nav.settings", "⚙ 전역 설정")}
        </button>
      </div>
    </nav>
  );
}

/**
 * Isolated status bar component so speed/bitrate ticks only re-render this footer.
 */
function StatusBar() {
  const status = coreStatus.value;
  const paths = appPaths.value;
  const engines = engineStatuses.value;
  const counts = jobCountsByStatus.value;
  const speed = totalSpeedBps.value;
  const activeSched = activeScheduleCount.value;
  const clipOn = clipboardWatchEnabled.value;
  const updateInfo = appUpdateInfo.value;

  const verTag = paths?.app_version ? `v${paths.app_version}` : "v0.7.2";
  const yt = engines.find((e) => e.name === "yt-dlp");
  const deno = engines.find((e) => e.name === "deno");
  const tips: string[] = [];
  if (yt?.available) {
    tips.push(
      `yt-dlp ${yt.version || "?"}${yt.channel ? ` (${yt.channel})` : ""}`,
    );
  }
  if (deno) {
    tips.push(
      deno.available
        ? `deno ${deno.version || "OK"}`
        : "deno 미설치 (Tools/ 권장)",
    );
  }

  return (
    <footer class="status-bar">
      <div class="status-left">
        <span class="core-indicator">
          <span
            class={`dot-ok${status === "preview" ? " dot-warn" : ""}`}
            id="core-dot"
          />
          <span id="core-label">
            {status === "preview" ? "Preview Mode" : "Core Ready"}
          </span>
        </span>
        <span
          class="version-pill mono"
          id="app-version-label"
          title={tips.join(" · ")}
        >
          {verTag}
        </span>
        {updateInfo?.update_available && updateInfo.latest_version && (
          <button
            type="button"
            class="status-sched-pill"
            id="status-app-update-pill"
            title={tf("update.badge_tip", "새 버전 v{ver} 업데이트 확인", {
              ver: updateInfo.latest_version,
            })}
            onClick={() => {
              setSettingsTab("tools");
              setSettingsModalOpen(true);
            }}
          >
            {tf("update.badge", "↑ v{ver}", {
              ver: updateInfo.latest_version,
            })}
          </button>
        )}
        <span class="status-sep">|</span>
        <span id="status-summary" class="tabular">
          {tf("status.active_summary", "활성 {count}", {
            count: counts.active,
          })}{" "}
          · ↓ {speed > 0 ? fmtSpeed(speed) : "0 B/s"}
        </span>
        {activeSched > 0 && (
          <button
            type="button"
            class="status-sched-pill"
            id="status-sched-pill"
            title="예약 감시 탭으로 이동"
            onClick={() => {
              setActiveMainTab("schedules");
              void loadSchedules();
            }}
          >
            {tf("status.watch_pill", "⏰ 감시 {count}", { count: activeSched })}
          </button>
        )}
      </div>
      <div class="status-right">
        <label
          class="status-toggle"
          title="클립보드의 URL을 자동으로 감지해 입력창에 채웁니다"
        >
          <input
            type="checkbox"
            id="clipboard-toggle"
            checked={clipOn}
            onChange={(e) => setClipboardWatchEnabled(e.currentTarget.checked)}
          />
          <span>{tf("status.clipboard", "📋 클립보드 감지")}</span>
        </label>
        <button
          type="button"
          class="status-btn"
          id="btn-retry-failed"
          title="실패한 작업 일괄 재시도"
          onClick={async () => {
            const res = await invokeCmd("retry_failed_jobs").catch(() => []);
            if (res.length) await loadJobs();
          }}
        >
          {tf("status.retry_failed", "↻ 실패 재시도")}
        </button>
        <button
          type="button"
          class="status-btn danger-hover"
          id="btn-stop-all"
          title="진행 중인 모든 작업 안전 중지"
          onClick={async () => {
            await invokeCmd("stop_all_jobs").catch(() => {});
            await loadJobs();
          }}
        >
          {tf("status.stop_all", "⏸ 전체중지")}
        </button>
      </div>
    </footer>
  );
}

export function App() {
  const dropVisible = dragOverlayVisible.value;

  // Keep document.title synced with app version
  useEffect(() => {
    return effect(() => {
      const ver = appPaths.value?.app_version;
      if (ver) {
        document.title = `Common Media Downloader v${ver}`;
      }
    });
  }, []);

  // Clipboard watcher lifecycle & localStorage persistence
  useEffect(() => {
    let timer: ReturnType<typeof setInterval> | null = null;
    const dispose = effect(() => {
      const enabled = clipboardWatchEnabled.value;
      try {
        localStorage.setItem(CLIPBOARD_PREF_KEY, enabled ? "1" : "0");
      } catch {
        // Ignore storage errors
      }
      if (timer) {
        clearInterval(timer);
        timer = null;
      }
      if (enabled && isTauriAvailable()) {
        timer = setInterval(async () => {
          try {
            const text = await invokeCmd("read_clipboard_text");
            if (!text || text === lastClipboard.peek()) return;
            const trimmed = text.trim();
            if (/^https?:\/\/\S+$/i.test(trimmed)) {
              setLastClipboard(text);
              topUrlSingle.value = trimmed;
            }
          } catch {
            // Ignore transient clipboard read errors
          }
        }, 1500);
      }
    });
    return () => {
      dispose();
      if (timer) clearInterval(timer);
    };
  }, []);

  // Global click, Escape key, and whole-window drag & drop handlers
  useEffect(() => {
    let dragCounter = 0;
    const onClick = (): void => closeAllPopovers();
    const onKeyDown = (e: KeyboardEvent): void => {
      if (e.key !== "Escape") return;
      closeAllPopovers();
      if (streamPasswordModal.peek().open) {
        closeStreamPasswordModal();
      } else if (rpcPortModalOpen.peek()) {
        rpcPortModalOpen.value = false;
      } else if (closeDialogOpen.peek()) {
        closeDialogOpen.value = false;
      } else if (formatPickerModal.peek().open) {
        formatPickerModal.value = { open: false, url: "" };
      } else if (batchModalOpen.peek()) {
        batchModalOpen.value = false;
      } else if (logsModal.peek().open) {
        closeLogsModal();
      } else if (scheduleModal.peek().open) {
        closeScheduleModal();
      } else if (settingsModalOpen.peek()) {
        tryCloseSettingsModal();
      }
    };
    const onDragEnter = (e: DragEvent): void => {
      if (e.target instanceof Element && e.target.closest("#cookie-dropzone")) {
        return;
      }
      e.preventDefault();
      dragCounter++;
      dragOverlayVisible.value = true;
    };
    const onDragOver = (e: DragEvent): void => {
      e.preventDefault();
    };
    const onDragLeave = (): void => {
      dragCounter = Math.max(0, dragCounter - 1);
      if (dragCounter === 0) {
        dragOverlayVisible.value = false;
      }
    };
    const onDrop = async (e: DragEvent): Promise<void> => {
      if (e.target instanceof Element && e.target.closest("#cookie-dropzone")) {
        dragCounter = 0;
        dragOverlayVisible.value = false;
        return;
      }
      e.preventDefault();
      dragCounter = 0;
      dragOverlayVisible.value = false;
      const uriList = e.dataTransfer?.getData("text/uri-list") || "";
      const plain = e.dataTransfer?.getData("text/plain") || "";
      const urls = extractUrls(`${uriList}\n${plain}`);
      if (urls.length) {
        await enqueueUrls(urls);
      }
    };

    document.addEventListener("click", onClick);
    document.addEventListener("keydown", onKeyDown);
    window.addEventListener("dragenter", onDragEnter);
    window.addEventListener("dragover", onDragOver);
    window.addEventListener("dragleave", onDragLeave);
    window.addEventListener("drop", onDrop);
    return () => {
      document.removeEventListener("click", onClick);
      document.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("dragenter", onDragEnter);
      window.removeEventListener("dragover", onDragOver);
      window.removeEventListener("dragleave", onDragLeave);
      window.removeEventListener("drop", onDrop);
    };
  }, []);

  // Bootstrap Tauri IPC listeners and batched tray-window state restoration
  useEffect(() => {
    const disposeI18n = initI18n();
    if (!isTauriAvailable()) {
      coreStatus.value = "preview";
      return () => disposeI18n();
    }

    let disposed = false;
    const unlisteners: Array<() => void> = [];

    const setup = async (): Promise<void> => {
      const [uClose, uSched, uCore] = await Promise.all([
        listenEvent("app-close-requested", () => {
          closeDialogOpen.value = true;
        }),
        listenEvent("schedule-updated", (event) => {
          upsertScheduleInStore(event.payload);
        }),
        listenEvent("core-event", (event) => {
          const outcome = applyCoreEvent(event.payload);
          if (outcome === "reload_needed" || outcome === "completed") {
            void loadJobs();
          }
        }),
      ]);
      for (const fn of [uClose, uSched, uCore]) {
        if (!fn) continue;
        if (disposed) fn();
        else unlisteners.push(fn);
      }

      const [paths, defaults] = await Promise.all([
        invokeCmd("get_app_paths").catch(() => null),
        invokeCmd("get_global_defaults").catch(() => null),
      ]);
      if (disposed) return;

      batch(() => {
        if (paths) setAppPaths(paths);
        if (defaults) setGlobalDefaults(defaults);
      });

      const lang = defaults?.language || "ko";
      await Promise.all([
        populateLanguageSelector(),
        loadAndApplyLanguage(lang),
        loadJobs(),
        loadSchedules(),
      ]);
      if (disposed) return;

      try {
        if (localStorage.getItem(CLIPBOARD_PREF_KEY) === "1") {
          const current =
            (await invokeCmd("read_clipboard_text").catch(() => "")) || "";
          batch(() => {
            setLastClipboard(current);
            setClipboardWatchEnabled(true);
          });
        }
      } catch {
        // Ignore storage errors
      }

      invokeCmd("check_engines")
        .then((engines) => {
          if (!disposed) setEngineStatuses(engines || []);
        })
        .catch(() => {});

      void checkAppUpdate(true);
    };

    void setup();

    return () => {
      disposed = true;
      disposeI18n();
      for (const fn of unlisteners) fn();
    };
  }, []);

  return (
    <>
      <div class="window-shell">
        <TopBar />
        <SubToolbar />
        <main class="main-list-area" id="main-list-area">
          <JobList />
          <ScheduleTab />
          <HistoryArchiveTab />
        </main>
        <StatusBar />
      </div>

      {dropVisible && (
        <div class="drop-overlay" id="drop-overlay">
          <div class="drop-overlay-box">
            <div class="drop-icon">⬇</div>
            <div>여기에 링크나 URL 텍스트를 놓으면 즉시 큐에 등록됩니다</div>
          </div>
        </div>
      )}

      <LogModal />
      <ScheduleModal />
      <StreamPasswordModal />
      <SettingsModal />
      <CloseDialog />
      <HelpTooltip />
      <ToastContainer />
    </>
  );
}
