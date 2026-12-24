import { tf } from "../i18n";
import { invokeCmd } from "../ipc";
import {
  activeMainTab,
  closeAllPopovers,
  contextMenuState,
  filteredJobIds,
  filterState,
  getJobSnapshot,
  jobCountsByStatus,
  loadJobs,
  openJobInExplorer,
  openLogsModal,
  openScheduleModal,
  removeJob,
} from "../state";
import { PROTOCOL_VERSION } from "../types/protocol";
import { formatError } from "../utils";
import { deriveDisplayTitle, JobCard } from "./JobCard";

function JobContextMenu() {
  const ctx = contextMenuState.value;
  if (!ctx) return null;
  const job = getJobSnapshot(ctx.jobId);

  const act = async (action: string): Promise<void> => {
    const jobId = ctx.jobId;
    closeAllPopovers();
    try {
      switch (action) {
        case "open_dir":
          await openJobInExplorer(job);
          break;
        case "pause_resume":
          await invokeCmd("control_job", {
            req: {
              v: PROTOCOL_VERSION,
              job_id: jobId,
              action: job?.status === "paused" ? "resume" : "pause",
            },
          });
          await loadJobs();
          break;
        case "check_updates":
        case "graceful_stop":
        case "force_kill":
        case "retry":
          await invokeCmd("control_job", {
            req: { v: PROTOCOL_VERSION, job_id: jobId, action },
          });
          await loadJobs();
          break;
        case "add_schedule":
          if (job?.url) {
            openScheduleModal({
              prefillUrl: job.url,
              prefillName: deriveDisplayTitle(job),
              prefillEngine: job.engine,
            });
          }
          break;
        case "copy_url":
          if (job?.url) {
            await navigator.clipboard.writeText(job.url).catch(() => {});
          }
          break;
        case "view_logs":
          openLogsModal(jobId);
          break;
        case "remove":
          await invokeCmd("delete_job", { jobId, deleteFiles: false });
          removeJob(jobId);
          break;
        case "delete_with_files":
          if (confirm("목록과 저장된 파일을 함께 삭제할까요?")) {
            await invokeCmd("delete_job", { jobId, deleteFiles: true });
            removeJob(jobId);
          }
          break;
      }
    } catch (err) {
      alert(`작업 실패: ${formatError(err)}`);
    }
  };

  return (
    <div
      class="context-menu"
      id="context-menu"
      style={{ left: `${ctx.x}px`, top: `${ctx.y}px` }}
      onClick={(e) => e.stopPropagation()}
    >
      <button type="button" class="menu-item" onClick={() => void act("open_dir")}>
        {tf("ctx.open_dir", "📂 폴더 열기")}
      </button>
      <button
        type="button"
        class="menu-item"
        id="ctx-pause-resume"
        onClick={() => void act("pause_resume")}
      >
        {job?.status === "paused"
          ? tf("ctx.resume", "▶ 재개")
          : tf("ctx.pause", "⏸ 일시정지")}
      </button>
      <button
        type="button"
        class="menu-item"
        onClick={() => void act("graceful_stop")}
      >
        {tf("ctx.graceful_stop", "⏹ 안전 중지")}
      </button>
      <button
        type="button"
        class="menu-item"
        onClick={() => void act("force_kill")}
      >
        {tf("ctx.force_kill", "✖ 강제 종료")}
      </button>
      <button
        type="button"
        class="menu-item"
        onClick={() => void act("check_updates")}
      >
        {tf("ctx.check_updates", "🔄 새 게시물만 받기 (아카이브 유지)")}
      </button>
      <button type="button" class="menu-item" onClick={() => void act("retry")}>
        {tf("ctx.retry", "↻ 강제 다시 받기 (아카이브 무시)")}
      </button>
      <button
        type="button"
        class="menu-item"
        onClick={() => void act("add_schedule")}
      >
        {tf("ctx.add_schedule", "⏰ 이 URL 예약 감시로 등록...")}
      </button>
      <div class="menu-sep" />
      <button
        type="button"
        class="menu-item"
        onClick={() => void act("copy_url")}
      >
        {tf("ctx.copy_url", "🔗 URL 복사")}
      </button>
      <button
        type="button"
        class="menu-item"
        onClick={() => void act("view_logs")}
      >
        {tf("ctx.view_logs", "📝 CLI 명령어 및 로그 보기")}
      </button>
      <div class="menu-sep" />
      <button
        type="button"
        class="menu-item"
        onClick={() => void act("remove")}
      >
        {tf("ctx.remove", "목록에서 제거")}
      </button>
      <button
        type="button"
        class="menu-item danger-text"
        onClick={() => void act("delete_with_files")}
      >
        {tf("ctx.delete_with_files", "🗑 파일 포함 삭제")}
      </button>
    </div>
  );
}

export function JobList() {
  const hidden = activeMainTab.value !== "jobs";
  const ids = filteredJobIds.value;
  const totalCount = jobCountsByStatus.value.all;
  const compact = filterState.value.compact;

  return (
    <>
      <div
        class={`job-list ${compact ? "view-compact" : "view-card"} ${hidden ? "hidden" : ""}`}
        id="job-list"
      >
        {ids.length === 0 ? (
          <div class="empty-state">
            <div class="empty-icon">↓</div>
            <div>
              {totalCount
                ? tf("main.no_match", "필터 조건에 맞는 작업이 없습니다.")
                : tf(
                    "main.empty",
                    "URL을 상단에 붙여넣고 Enter를 누르거나, 브라우저 링크를 창 어디든 드래그해 놓으세요.",
                  )}
            </div>
          </div>
        ) : (
          ids.map((id) => <JobCard key={id} jobId={id} />)
        )}
      </div>
      <JobContextMenu />
    </>
  );
}
