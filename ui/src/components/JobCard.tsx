import { useEffect, useState } from "preact/hooks";
import { tf } from "../i18n";
import { invokeCmd } from "../ipc";
import {
  contextMenuState,
  getJobSignal,
  isActiveStatus,
  loadJobs,
  openJobInExplorer,
  removeJob,
  selectedJobId,
  setSelectedJobId,
} from "../state";
import type { JobControlAction, JobStatus, UiJobSummary } from "../types/protocol";
import {
  isDeterminateProgress,
  isIndeterminateProgress,
  isLiveProgress,
  PROTOCOL_VERSION,
} from "../types/protocol";
import {
  fmtBitrate,
  fmtBytes,
  fmtDurationHms,
  fmtEta,
  fmtSpeed,
  formatError,
  resolveThumbSrc,
} from "../utils";

function statusLabel(st: JobStatus): string {
  switch (st) {
    case "queued":
      return tf("job.st.queued", "대기");
    case "analyzing":
      return tf("job.st.analyzing", "분석");
    case "running":
      return tf("job.st.running", "진행중");
    case "post_processing":
      return tf("job.st.post_processing", "후처리");
    case "paused":
      return tf("job.st.paused", "일시정지");
    case "completed":
      return tf("job.st.completed", "완료");
    case "failed":
      return tf("job.st.failed", "실패");
    case "cancelled":
      return tf("job.st.cancelled", "중지됨");
    default:
      return st;
  }
}

export function deriveDisplayTitle(job: UiJobSummary): string {
  if (job.title) return job.title;
  if (job.engine === "gallery-dl" && job.url) {
    try {
      const u = new URL(job.url);
      const host = u.hostname.toLowerCase().replace(/^www\.|^m\./, "");
      const segs = u.pathname.split("/").filter(Boolean);
      if (host === "instagram.com" && segs.length > 0) {
        const reserved = new Set([
          "p",
          "reel",
          "reels",
          "tv",
          "explore",
          "accounts",
          "direct",
        ]);
        if (
          segs[0].toLowerCase() === "stories" &&
          segs[1] &&
          segs[1].toLowerCase() !== "highlights"
        ) {
          return `Instagram · @${segs[1]}`;
        }
        if (!reserved.has(segs[0].toLowerCase())) {
          return `Instagram · @${segs[0]}`;
        }
      } else if ((host === "x.com" || host === "twitter.com") && segs.length > 0) {
        const reserved = new Set([
          "i",
          "home",
          "explore",
          "search",
          "settings",
          "messages",
          "hashtag",
        ]);
        if (!reserved.has(segs[0].toLowerCase())) {
          return `X · @${segs[0]}`;
        }
      }
    } catch {
      // Invalid URL falls through to raw url
    }
    return job.url;
  }
  const det = isDeterminateProgress(job.progress) ? job.progress : null;
  return det?.current_filename || job.url;
}

export interface JobCardProps {
  jobId: string;
}

/**
 * Isolated reactive job card: reads ONLY its own per-job Signal so 0.5-1s progress
 * updates never re-render sibling cards or `<JobList>`.
 */
export function JobCard({ jobId }: JobCardProps) {
  const sig = getJobSignal(jobId);
  const job = sig?.value;
  const isSelected = selectedJobId.value === jobId;
  const [thumbFailed, setThumbFailed] = useState(false);

  const thumbUrl = job?.thumbnail_url ?? null;
  useEffect(() => {
    setThumbFailed(false);
  }, [thumbUrl]);

  if (!job) return null;

  const prog = job.progress;
  const liveP = isLiveProgress(prog) ? prog : null;
  const detP = isDeterminateProgress(prog) ? prog : null;
  const st = job.status;
  const isLiveMode =
    liveP !== null ||
    (job.engine === "streamlink" && (st === "running" || st === "analyzing"));
  const isIndeterminate = !isLiveMode && isIndeterminateProgress(prog, st);
  const isLiveRecording = isLiveMode && (st === "running" || st === "analyzing");
  const pct =
    st === "completed"
      ? 100
      : isLiveMode || isIndeterminate
        ? null
        : Math.min(100, Math.max(0, detP?.percent ?? 0));

  const isAutoLive = job.routing_source === "auto_switched_live_from_start";
  const isAutoUnsup = job.routing_source === "auto_switched_unsupported_site";
  const engineBadgeText = isAutoLive
    ? "yt-dlp (라이브 처음부터)"
    : isAutoUnsup
      ? "yt-dlp (미지원 강제)"
      : job.engine;
  const engCls =
    isAutoLive || isAutoUnsup
      ? "badge-engine-autoswitch"
      : job.engine === "gallery-dl"
        ? "badge-engine-gdl"
        : job.engine === "streamlink"
          ? "badge-engine-live"
          : "badge-engine-yt";

  const thumbSrc = thumbFailed ? "" : resolveThumbSrc(job.thumbnail_url);
  const thumbFallback =
    job.engine === "gallery-dl"
      ? "IMG"
      : job.engine === "streamlink"
        ? "LIVE"
        : job.engine === "yt-dlp"
          ? "VID"
          : "CLI";

  const itemCount =
    detP?.current_item != null
      ? detP.total_items != null
        ? detP.total_items_is_max
          ? tf("job.files_of_max", "{cur} / 최대 {total} 파일", {
              cur: detP.current_item,
              total: detP.total_items,
            })
          : tf("job.files_of", "{cur} / {total} 파일", {
              cur: detP.current_item,
              total: detP.total_items,
            })
        : tf("job.files", "{count} 파일", { count: detP.current_item })
      : job.skipped_count
        ? tf("job.files_skipped", "{count} 파일 ({skipped} 스킵)", {
            count: job.saved_files.length,
            skipped: job.skipped_count,
          })
        : tf("job.files", "{count} 파일", { count: job.saved_files.length });

  const formatLocalizedEta = (sec: number | null | undefined): string => {
    const raw = fmtEta(sec);
    if (!raw) return "";
    return tf("job.eta_left", "{time} 남음", {
      time: raw.replace(" 남음", ""),
    });
  };

  const parts: string[] = [];
  if (isLiveMode && (st === "running" || st === "analyzing")) {
    parts.push("LIVE");
    parts.push(fmtDurationHms(liveP?.elapsed_sec ?? 0));
    parts.push(
      (liveP?.recorded_bytes ?? 0) > 0
        ? fmtBytes(liveP?.recorded_bytes)
        : "0 B",
    );
    const br = fmtBitrate(liveP?.bitrate_bps);
    if (br) parts.push(br);
    parts.push(job.output_dir);
  } else if (st === "post_processing") {
    parts.push(`후처리 ${(pct ?? 0).toFixed(0)}%`);
    if (job._speedX != null) parts.push(`${job._speedX.toFixed(2)}x`);
    if (detP?.eta_sec != null) parts.push(formatLocalizedEta(detP.eta_sec));
    parts.push(itemCount);
    parts.push(job.output_dir);
  } else if (st === "analyzing") {
    parts.push(detP?.status_text || "분석 중");
    if ((detP?.current_item ?? 0) > 0) parts.push(itemCount);
    parts.push(job.output_dir);
  } else if (st === "running") {
    if (isIndeterminate) {
      parts.push(detP?.status_text || "수집 중");
      parts.push(itemCount);
      if ((detP?.downloaded_bytes ?? 0) > 0) {
        parts.push(fmtBytes(detP?.downloaded_bytes));
      }
      const sp = fmtSpeed(detP?.speed_bps);
      if (sp) parts.push(sp);
    } else {
      parts.push(`${(pct ?? 0).toFixed(1)}%`);
      if (detP?.status_text) parts.push(detP.status_text);
      parts.push(itemCount);
      if (
        detP?.total_items == null &&
        (detP?.total_bytes ?? 0) > 0 &&
        detP?.downloaded_bytes != null
      ) {
        parts.push(
          `${fmtBytes(detP.downloaded_bytes)} / ${fmtBytes(detP.total_bytes)}`,
        );
      }
      const sp = fmtSpeed(detP?.speed_bps);
      if (sp) parts.push(sp);
      const eta = formatLocalizedEta(detP?.eta_sec);
      if (eta) parts.push(eta);
    }
    parts.push(job.output_dir);
  } else if (st === "failed" && job.error_message) {
    parts.push(job.error_message);
  } else if (st === "cancelled" && job.error_message) {
    parts.push(job.error_message);
    parts.push(itemCount);
    parts.push(job.output_dir);
  } else if (st === "completed") {
    if (job.error_message) {
      parts.push(job.error_message);
      if (job.saved_files.length && !job.error_message.includes("총 ")) {
        parts.push(tf("job.files", "{count} 파일", { count: job.saved_files.length }));
      }
    } else {
      parts.push(
        job.skipped_count
          ? tf("job.files_skipped", "{count} 파일 ({skipped} 스킵)", {
              count: job.saved_files.length,
              skipped: job.skipped_count,
            })
          : tf("job.files", "{count} 파일", { count: job.saved_files.length }),
      );
    }
    parts.push(job.output_dir);
  } else {
    parts.push(itemCount);
    parts.push(job.output_dir);
  }

  const active = isActiveStatus(st);
  const canRetry =
    st === "failed" ||
    st === "cancelled" ||
    (st === "completed" && !job.saved_files.length);
  const fillCls = isLiveRecording
    ? "prog-fill prog-live"
    : isIndeterminate
      ? `prog-fill prog-${st} prog-indeterminate`
      : `prog-fill prog-${st}`;
  const fillStyle =
    isLiveRecording || isIndeterminate ? undefined : { width: `${pct ?? 0}%` };
  const compactLabel = isLiveRecording
    ? `LIVE ${fmtDurationHms(liveP?.elapsed_sec ?? 0)}`
    : isIndeterminate
      ? detP?.status_text
        ? "대기 중"
        : st === "analyzing"
          ? "분석 중"
          : "수집 중"
      : `${(pct ?? 0).toFixed(0)}%`;

  const runAction = async (action: JobControlAction): Promise<void> => {
    await invokeCmd("control_job", {
      req: { v: PROTOCOL_VERSION, job_id: jobId, action },
    }).catch((err) => alert(formatError(err)));
    await loadJobs();
  };

  const onRemove = async (): Promise<void> => {
    await invokeCmd("delete_job", { jobId, deleteFiles: false });
    removeJob(jobId);
  };

  return (
    <div
      class={`job-row ${isSelected ? "selected" : ""}`}
      data-job={jobId}
      onClick={() => setSelectedJobId(jobId)}
      onDblClick={() => void openJobInExplorer(job, true)}
      onContextMenu={(e) => {
        e.preventDefault();
        e.stopPropagation();
        setSelectedJobId(jobId);
        const x = Math.min(e.clientX, window.innerWidth - 206);
        const y = Math.min(e.clientY, window.innerHeight - 266);
        contextMenuState.value = {
          jobId,
          x: Math.max(4, x),
          y: Math.max(4, y),
        };
      }}
    >
      <div class="job-thumb">
        {thumbSrc ? (
          <img
            src={thumbSrc}
            alt=""
            loading="lazy"
            referrerPolicy="no-referrer"
            onError={() => setThumbFailed(true)}
          />
        ) : (
          thumbFallback
        )}
      </div>

      <div class="job-main">
        <div class="job-head">
          <span class="job-title" title={job.url}>
            {deriveDisplayTitle(job)}
          </span>
          {isLiveRecording && (
            <span class="badge badge-live-rec">
              <span class="live-dot" />
              LIVE
            </span>
          )}
          <span class={`badge ${engCls}`}>{engineBadgeText}</span>
          {job.quality_label && !isLiveRecording && (
            <span class="badge badge-quality">{job.quality_label}</span>
          )}
          <span class={`badge badge-st-${st}`}>{statusLabel(st)}</span>
        </div>
        <div class="prog-track main-prog-track">
          <div class={fillCls} style={fillStyle} />
        </div>
        <div class={`job-meta ${st === "failed" ? "err" : ""}`}>
          {parts.join(" · ")}
        </div>
      </div>

      <div class="compact-prog">
        <div class="prog-track" style={{ width: "88px" }}>
          <div class={fillCls} style={fillStyle} />
        </div>
        <span>{compactLabel}</span>
      </div>

      <div class="job-meta compact-only hidden" />

      <div
        class={`job-actions ${isLiveRecording ? "live-actions" : ""}`}
        onClick={(e) => e.stopPropagation()}
      >
        {st === "queued" && (
          <button
            type="button"
            class="qa-btn"
            title="일시정지"
            onClick={() => void runAction("pause")}
          >
            ⏸
          </button>
        )}
        {st === "paused" && (
          <button
            type="button"
            class="qa-btn"
            title="재개"
            onClick={() => void runAction("resume")}
          >
            ▶
          </button>
        )}
        {isLiveRecording ? (
          <button
            type="button"
            class="qa-btn-live-stop"
            title="라이브 녹화를 안전하게 마감하고 저장합니다"
            onClick={() => void runAction("graceful_stop")}
          >
            {tf("job.live_stop", "⏹ 녹화 중지 및 저장")}
          </button>
        ) : (
          active && (
            <button
              type="button"
              class="qa-btn"
              title="안전 중지"
              onClick={() => void runAction("graceful_stop")}
            >
              ⏹
            </button>
          )
        )}
        {st === "completed" && (
          <button
            type="button"
            class="qa-btn"
            title="새 게시물만 받기 (기존 아카이브 유지)"
            onClick={() => void runAction("check_updates")}
          >
            🔄
          </button>
        )}
        {canRetry && (
          <button
            type="button"
            class="qa-btn"
            title="강제 다시 받기 (아카이브 무시)"
            onClick={() => void runAction("retry")}
          >
            ↻
          </button>
        )}
        <button
          type="button"
          class="qa-btn"
          title="폴더 열기"
          onClick={() => void openJobInExplorer(job)}
        >
          📂
        </button>
        <button
          type="button"
          class="qa-btn del"
          title="목록에서 제거"
          onClick={() => void onRemove()}
        >
          ✕
        </button>
      </div>
    </div>
  );
}
