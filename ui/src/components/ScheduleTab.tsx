import { useState } from "preact/hooks";
import { tf } from "../i18n";
import { invokeCmd } from "../ipc";
import {
  activeMainTab,
  filteredSchedules,
  loadJobs,
  loadSchedules,
  openScheduleModal,
  scheduleKindFilter,
  setScheduleKindFilter,
} from "../state";
import type { ScheduleItem } from "../types/protocol";
import { formatError } from "../utils";

const WEEKDAY_NAMES = ["월", "화", "수", "목", "금", "토", "일"];

function fmtShortLocalTime(iso: string | null | undefined): string {
  if (!iso) return "-";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  const now = new Date();
  const sameDay =
    d.getFullYear() === now.getFullYear() &&
    d.getMonth() === now.getMonth() &&
    d.getDate() === now.getDate();
  const hh = String(d.getHours()).padStart(2, "0");
  const mm = String(d.getMinutes()).padStart(2, "0");
  if (sameDay) return `${hh}:${mm}`;
  return `${d.getMonth() + 1}/${d.getDate()} ${hh}:${mm}`;
}

function describeScheduleRule(s: ScheduleItem): string {
  let base = "";
  if (s.interval_kind === "interval_minutes") {
    const m = s.interval_minutes || 5;
    base = m >= 60 && m % 60 === 0 ? `${m / 60}시간마다` : `${m}분마다`;
  } else if (s.interval_kind === "daily") {
    base = `매일 ${s.time_of_day || "04:00"}`;
  } else if (s.interval_kind === "weekly") {
    const wd = WEEKDAY_NAMES[s.weekday ?? 0] || "월";
    base = `매주 ${wd}요일 ${s.time_of_day || "04:00"}`;
  }
  if (s.active_start_time && s.active_end_time) {
    base += ` · ${s.active_start_time}~${s.active_end_time}`;
  }
  return base;
}

export function ScheduleTab() {
  const visible = activeMainTab.value === "schedules";
  const kind = scheduleKindFilter.value;
  const list = filteredSchedules.value;
  const [runningId, setRunningId] = useState<string | null>(null);

  const onRunNow = async (id: string): Promise<void> => {
    setRunningId(id);
    try {
      await invokeCmd("run_schedule_now", { id });
      await loadSchedules();
      await loadJobs();
    } catch (err) {
      alert(`예약 작업 실패: ${formatError(err)}`);
      await loadSchedules();
    } finally {
      setRunningId(null);
    }
  };

  const onToggle = async (s: ScheduleItem): Promise<void> => {
    try {
      await invokeCmd("toggle_schedule", { id: s.id, enabled: !s.enabled });
      await loadSchedules();
    } catch (err) {
      alert(`예약 작업 실패: ${formatError(err)}`);
      await loadSchedules();
    }
  };

  const onDelete = async (s: ScheduleItem): Promise<void> => {
    if (!confirm(`예약 '${s.name || s.id}'를 삭제할까요?`)) return;
    try {
      await invokeCmd("delete_schedule", { id: s.id });
      await loadSchedules();
    } catch (err) {
      alert(`예약 작업 실패: ${formatError(err)}`);
      await loadSchedules();
    }
  };

  return (
    <section
      class={`schedule-view${!visible ? " hidden" : ""}`}
      id="schedule-view"
    >
      <div class="schedule-toolbar">
        <div class="filter-tabs" id="schedule-kind-tabs">
          <button
            type="button"
            class={`filter-tab${kind === "all" ? " active" : ""}`}
            onClick={() => setScheduleKindFilter("all")}
          >
            {tf("nav.sched_all", "전체 예약")}
          </button>
          <button
            type="button"
            class={`filter-tab${kind === "live_watch" ? " active" : ""}`}
            onClick={() => setScheduleKindFilter("live_watch")}
          >
            {tf("nav.sched_live", "🔴 라이브 감시")}
          </button>
          <button
            type="button"
            class={`filter-tab${kind === "periodic_sync" ? " active" : ""}`}
            onClick={() => setScheduleKindFilter("periodic_sync")}
          >
            {tf("nav.sched_periodic", "📅 정기 수집")}
          </button>
        </div>
        <div class="btn-group">
          <span class="meta-dim" style={{ fontSize: "11.5px" }}>
            {tf(
              "nav.sched_hint",
              "앱이 켜져 있는 동안 15초마다 예약 도래 여부를 자동 확인합니다",
            )}
          </span>
          <button
            type="button"
            class="btn-primary btn-sm"
            id="btn-new-schedule"
            onClick={() => openScheduleModal()}
          >
            {tf("nav.sched_new", "+ 새 예약 등록")}
          </button>
        </div>
      </div>
      <div class="schedule-list" id="schedule-list">
        {list.length === 0 ? (
          <div class="empty-state">
            <div class="empty-icon">⏰</div>
            <div>
              등록된 예약 감시가 없습니다.
              <br />
              상단에 스트리머/채널 URL을 입력하고 <strong>⏰ 예약</strong>을
              누르거나 우측 <strong>+ 새 예약 등록</strong>으로 시작하세요.
            </div>
          </div>
        ) : (
          list.map((s) => {
            const isLive = s.kind === "live_watch";
            const ruleText = describeScheduleRule(s);
            const nextText = s.enabled
              ? `다음 확인: ${fmtShortLocalTime(s.next_run_at)}`
              : "일시정지됨";
            const lastStatus =
              s.last_status || (s.enabled ? "대기 중 (아직 확인 전)" : "꺼짐");
            const lastCheck = s.last_checked_at
              ? `최근 확인: ${fmtShortLocalTime(s.last_checked_at)}`
              : "";
            const isBusy = runningId === s.id;

            return (
              <div
                key={s.id}
                class={`sched-card${s.enabled ? "" : " disabled"}`}
                data-sched-id={s.id}
              >
                <div class="sched-main">
                  <div class="sched-head">
                    <span
                      class={`badge ${isLive ? "badge-engine-live" : "badge-engine-yt"}`}
                    >
                      {isLive ? "🔴 라이브 감시" : "📅 정기 수집"}
                    </span>
                    <span class="sched-title">{s.name}</span>
                    <span class="badge badge-quality">{ruleText}</span>
                    <span
                      class={`badge ${s.enabled ? "badge-st-completed" : "badge-st-paused"}`}
                    >
                      {s.enabled ? "감시 중" : "꺼짐"}
                    </span>
                  </div>
                  <div class="sched-url mono" title={s.url}>
                    {s.url}
                  </div>
                  <div class="sched-meta">
                    <span>상태: {lastStatus}</span>
                    <span>·</span>
                    <span>{nextText}</span>
                    {lastCheck && (
                      <>
                        <span>·</span>
                        <span>{lastCheck}</span>
                      </>
                    )}
                  </div>
                </div>
                <div class="sched-actions">
                  <button
                    type="button"
                    class="btn-subtle btn-sm"
                    disabled={isBusy}
                    title="지금 바로 라이브 확인 또는 신규 수집 실행"
                    onClick={() => void onRunNow(s.id)}
                  >
                    {isBusy ? "확인 중..." : "▶ 지금 확인"}
                  </button>
                  <button
                    type="button"
                    class="btn-subtle btn-sm"
                    onClick={() => void onToggle(s)}
                  >
                    {s.enabled ? "⏸ 끄기" : "▶ 켜기"}
                  </button>
                  <button
                    type="button"
                    class="btn-subtle btn-sm"
                    onClick={() => openScheduleModal({ item: s })}
                  >
                    ✏ 편집
                  </button>
                  <button
                    type="button"
                    class="btn-danger btn-sm"
                    onClick={() => void onDelete(s)}
                  >
                    ✕
                  </button>
                </div>
              </div>
            );
          })
        )}
      </div>
    </section>
  );
}
