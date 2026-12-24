import { useEffect, useState } from "preact/hooks";
import { tf } from "../i18n";
import { invokeCmd } from "../ipc";
import {
  closeScheduleModal,
  loadSchedules,
  oneTimeOptions,
  qualityState,
  scheduleModal,
  setActiveMainTab,
  topUrlSingle,
} from "../state";
import type { ScheduleIntervalKind, ScheduleKind } from "../types/protocol";
import { PROTOCOL_VERSION } from "../types/protocol";
import {
  formatError,
  parseEngineKind,
  parseFfmpegPreset,
  parseQualityPreset,
  parseScheduleIntervalKind,
} from "../utils";

export function ScheduleModal() {
  const modal = scheduleModal.value;
  const [id, setId] = useState("");
  const [kind, setKind] = useState<ScheduleKind>("live_watch");
  const [name, setName] = useState("");
  const [url, setUrl] = useState("");
  const [intervalKind, setIntervalKind] =
    useState<ScheduleIntervalKind>("interval_minutes");
  const [intervalMin, setIntervalMin] = useState("5");
  const [timeOfDay, setTimeOfDay] = useState("04:00");
  const [weekday, setWeekday] = useState("0");
  const [useWindow, setUseWindow] = useState(false);
  const [activeStart, setActiveStart] = useState("18:00");
  const [activeEnd, setActiveEnd] = useState("02:00");
  const [engine, setEngine] = useState("");
  const [quality, setQuality] = useState("");
  const [preset, setPreset] = useState("");
  const [maxItems, setMaxItems] = useState("");
  const [outputDir, setOutputDir] = useState("");
  const [enabled, setEnabled] = useState(true);
  const [feedback, setFeedback] = useState<{ msg: string; isErr: boolean }>({
    msg: "",
    isErr: false,
  });

  useEffect(() => {
    if (!modal.open) return;
    setFeedback({ msg: "", isErr: false });
    const item = modal.item;
    if (item) {
      setId(item.id);
      setName(item.name || "");
      setUrl(item.url || "");
      setKind(item.kind);
      setIntervalKind(item.interval_kind || "interval_minutes");
      setIntervalMin(String(item.interval_minutes || 5));
      setTimeOfDay(item.time_of_day || "04:00");
      setWeekday(String(item.weekday ?? 0));
      setUseWindow(Boolean(item.active_start_time && item.active_end_time));
      setActiveStart(item.active_start_time || "18:00");
      setActiveEnd(item.active_end_time || "02:00");
      setEngine(item.engine_override || "");
      setQuality(item.quality_preset || "");
      setPreset(item.ffmpeg_preset || "");
      setMaxItems(item.max_items != null ? String(item.max_items) : "");
      setOutputDir(item.output_dir || "");
      setEnabled(item.enabled !== false);
      return;
    }

    const targetUrl = (modal.prefillUrl || topUrlSingle.peek()).trim();
    const opts = oneTimeOptions.peek();
    const qPreset = qualityState.peek().preset;
    setId("");
    setUrl(targetUrl);
    setName(modal.prefillName || "");
    setKind("live_watch");
    setIntervalKind("interval_minutes");
    setIntervalMin("5");
    setTimeOfDay("04:00");
    setWeekday("0");
    setUseWindow(false);
    setActiveStart("18:00");
    setActiveEnd("02:00");
    setEngine("");
    setQuality(qPreset === "inherit" ? "" : qPreset);
    setPreset(opts.preset);
    setMaxItems(opts.maxItems);
    setOutputDir(opts.outputDir);
    setEnabled(true);

    if (!targetUrl || !/^https?:\/\//i.test(targetUrl)) return;
    let cancelled = false;
    invokeCmd("inspect_url", {
      req: { v: PROTOCOL_VERSION, url: targetUrl, fetch_metadata: false },
    })
      .then((res) => {
        if (cancelled) return;
        const detectedKind: ScheduleKind =
          res.engine === "streamlink" ? "live_watch" : "periodic_sync";
        setKind(detectedKind);
        setIntervalKind(
          detectedKind === "live_watch" ? "interval_minutes" : "daily",
        );
        if (!modal.prefillName) {
          setName(
            res.site_profile_name
              ? `${res.site_profile_name} 예약`
              : `${res.engine} 예약`,
          );
        }
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [modal.open, modal.item, modal.prefillUrl, modal.prefillName]);

  if (!modal.open) return null;

  const isMin = intervalKind === "interval_minutes";
  const isWeekly = intervalKind === "weekly";

  const onSave = async (): Promise<void> => {
    const maxItemsVal = Number(maxItems);
    try {
      await invokeCmd("upsert_schedule", {
        req: {
          v: PROTOCOL_VERSION,
          id: id.trim() || null,
          name: name.trim() || url.trim(),
          url: url.trim(),
          kind,
          enabled,
          interval_kind: intervalKind,
          interval_minutes: Number(intervalMin) || 5,
          time_of_day: isMin ? null : timeOfDay || "04:00",
          weekday: isWeekly ? Number(weekday) || 0 : null,
          active_start_time: useWindow ? activeStart || null : null,
          active_end_time: useWindow ? activeEnd || null : null,
          engine_override: parseEngineKind(engine),
          quality_preset: quality ? parseQualityPreset(quality, "best") : null,
          ffmpeg_preset: preset ? parseFfmpegPreset(preset) : null,
          max_items: maxItemsVal > 0 ? Math.floor(maxItemsVal) : null,
          output_dir: outputDir.trim() || null,
        },
      });
      closeScheduleModal();
      await loadSchedules();
      setActiveMainTab("schedules");
    } catch (err) {
      setFeedback({ msg: `저장 실패: ${formatError(err)}`, isErr: true });
    }
  };

  return (
    <div
      class="modal-backdrop"
      id="modal-schedule"
      data-lock-backdrop="true"
    >
      <div class="modal-dialog modal-md">
        <div class="modal-header">
          <h2 id="sched-modal-title">
            {id ? "⏰ 예약 감시 편집" : "⏰ 새 예약 감시 등록"}
          </h2>
          <button
            type="button"
            class="modal-close"
            onClick={closeScheduleModal}
          >
            ✕
          </button>
        </div>
        <div class="modal-body">
          <div class="form-grid">
            <div class="field-row span-2">
              <span class="field-label">예약 유형</span>
              <div class="sched-kind-picker" id="sched-kind-picker">
                <button
                  type="button"
                  class={`sched-kind-btn${kind === "live_watch" ? " active" : ""}`}
                  onClick={() => {
                    setKind("live_watch");
                    if (!id) setIntervalKind("interval_minutes");
                  }}
                >
                  <strong>🔴 라이브 감시</strong>
                  <span>
                    N분마다 방송 켜짐 확인 → 자동 녹화 (오프라인 시 목록 오염
                    없음)
                  </span>
                </button>
                <button
                  type="button"
                  class={`sched-kind-btn${kind === "periodic_sync" ? " active" : ""}`}
                  onClick={() => {
                    setKind("periodic_sync");
                    if (!id) setIntervalKind("daily");
                  }}
                >
                  <strong>📅 정기 수집</strong>
                  <span>매일 / 주 1회 채널·계정의 새 게시물·영상만 자동 수집</span>
                </button>
              </div>
            </div>

            <label class="field-row span-2">
              <span class="field-label">예약 이름</span>
              <input
                type="text"
                id="sched-name"
                value={name}
                onInput={(e) => setName(e.currentTarget.value)}
                placeholder="예: 치지직 스트리머 라이브 / 인스타 계정 일일 백업"
              />
            </label>
            <label class="field-row span-2">
              <span class="field-label">대상 URL</span>
              <input
                type="text"
                id="sched-url"
                class="mono"
                value={url}
                onInput={(e) => setUrl(e.currentTarget.value)}
                placeholder="https://chzzk.naver.com/live/... 또는 https://instagram.com/..."
              />
            </label>

            <label class="field-row">
              <span class="field-label">실행 주기</span>
              <select
                id="sched-interval-kind"
                value={intervalKind}
                onChange={(e) =>
                  setIntervalKind(
                    parseScheduleIntervalKind(e.currentTarget.value),
                  )
                }
              >
                <option value="interval_minutes">N분마다 확인</option>
                <option value="daily">매일 지정 시각</option>
                <option value="weekly">매주 지정 요일·시각</option>
              </select>
            </label>

            {isMin ? (
              <div class="field-row" id="sched-minutes-wrap">
                <span class="field-label">확인 간격 (분)</span>
                <input
                  type="number"
                  id="sched-interval-min"
                  min={1}
                  max={1440}
                  value={intervalMin}
                  onInput={(e) => setIntervalMin(e.currentTarget.value)}
                />
              </div>
            ) : (
              <div class="field-row" id="sched-time-wrap">
                <span class="field-label">실행 시각 (24시간)</span>
                <input
                  type="time"
                  id="sched-time-of-day"
                  value={timeOfDay}
                  onInput={(e) => setTimeOfDay(e.currentTarget.value)}
                />
              </div>
            )}

            {isMin && (
              <div class="field-row span-2" id="sched-min-chips-wrap">
                <div class="date-quick-chips" id="sched-min-chips">
                  <span class="meta-dim" style={{ fontSize: "11px" }}>
                    빠른 주기:
                  </span>
                  {[
                    { m: "1", label: "1분" },
                    { m: "3", label: "3분" },
                    { m: "5", label: "5분" },
                    { m: "10", label: "10분" },
                    { m: "30", label: "30분" },
                    { m: "60", label: "1시간" },
                  ].map((chip) => (
                    <button
                      key={chip.m}
                      type="button"
                      class="token-chip"
                      onClick={() => setIntervalMin(chip.m)}
                    >
                      {chip.label}
                    </button>
                  ))}
                </div>
              </div>
            )}

            {isWeekly && (
              <label class="field-row span-2" id="sched-weekday-wrap">
                <span class="field-label">실행 요일</span>
                <select
                  id="sched-weekday"
                  value={weekday}
                  onChange={(e) => setWeekday(e.currentTarget.value)}
                >
                  <option value="0">매주 월요일</option>
                  <option value="1">매주 화요일</option>
                  <option value="2">매주 수요일</option>
                  <option value="3">매주 목요일</option>
                  <option value="4">매주 금요일</option>
                  <option value="5">매주 토요일</option>
                  <option value="6">매주 일요일</option>
                </select>
              </label>
            )}

            <div
              class="field-row span-2 section-box"
              style={{ margin: "2px 0 0" }}
            >
              <label class="pop-check" style={{ marginBottom: "6px" }}>
                <input
                  type="checkbox"
                  id="sched-use-window"
                  checked={useWindow}
                  onChange={(e) => setUseWindow(e.currentTarget.checked)}
                />
                <span>
                  <strong>특정 시간대에만 감시</strong> (자정을 넘기는 예:
                  20:00 ~ 03:00 지원)
                </span>
              </label>
              {useWindow && (
                <div class="pair-row" id="sched-window-inputs">
                  <label class="field-row">
                    <span class="field-label">시작 시각</span>
                    <input
                      type="time"
                      id="sched-active-start"
                      value={activeStart}
                      onInput={(e) => setActiveStart(e.currentTarget.value)}
                    />
                  </label>
                  <label class="field-row">
                    <span class="field-label">종료 시각</span>
                    <input
                      type="time"
                      id="sched-active-end"
                      value={activeEnd}
                      onInput={(e) => setActiveEnd(e.currentTarget.value)}
                    />
                  </label>
                </div>
              )}
            </div>

            <details
              class="advanced-accordion span-2"
              style={{ marginTop: "2px" }}
            >
              <summary>
                개별 다운로드 옵션 (비우면 프로파일 / 전역 설정 상속) ▾
              </summary>
              <div class="accordion-body">
                <div class="form-grid">
                  <label class="field-row">
                    <span class="field-label">엔진 강제</span>
                    <select
                      id="sched-engine"
                      value={engine}
                      onChange={(e) => setEngine(e.currentTarget.value)}
                    >
                      <option value="">자동</option>
                      <option value="streamlink">streamlink (라이브)</option>
                      <option value="yt-dlp">yt-dlp</option>
                      <option value="gallery-dl">gallery-dl</option>
                      <option value="custom_cli">custom_cli</option>
                    </select>
                  </label>
                  <label class="field-row">
                    <span class="field-label">화질</span>
                    <select
                      id="sched-quality"
                      value={quality}
                      onChange={(e) => setQuality(e.currentTarget.value)}
                    >
                      <option value="">전역 기본값</option>
                      <option value="best">최고화질</option>
                      <option value="p2160">4K</option>
                      <option value="p1080">1080p</option>
                      <option value="p720">720p</option>
                      <option value="audio_only">음원만 (원본)</option>
                    </select>
                  </label>
                  <label class="field-row">
                    <span class="field-label">무손실 리먹싱</span>
                    <select
                      id="sched-preset"
                      value={preset}
                      onChange={(e) => setPreset(e.currentTarget.value)}
                    >
                      <option value="">전역/프로파일 상속</option>
                      <option value="none">원본 그대로</option>
                      <option value="mp4_faststart">MP4 (faststart)</option>
                      <option value="remux_mkv">MKV</option>
                    </select>
                  </label>
                  <label class="field-row">
                    <span class="field-label">
                      최대 수집 개수 (1회 실행당)
                    </span>
                    <input
                      type="number"
                      id="sched-max-items"
                      min={1}
                      placeholder="제한 없음 (예: 20)"
                      value={maxItems}
                      onInput={(e) => setMaxItems(e.currentTarget.value)}
                    />
                  </label>
                  <div class="field-row span-2">
                    <span class="field-label">
                      저장 폴더 오버라이드 (비우면 기본 폴더)
                    </span>
                    <div class="path-row">
                      <input
                        type="text"
                        id="sched-output-dir"
                        class="mono"
                        placeholder="비워두면 전역 저장 폴더 사용"
                        value={outputDir}
                        onInput={(e) => setOutputDir(e.currentTarget.value)}
                      />
                      <button
                        type="button"
                        class="btn-subtle btn-sm"
                        id="btn-sched-browse-dir"
                        onClick={async () => {
                          const picked = await invokeCmd("pick_folder_dialog", {
                            title: "예약 전용 저장 폴더 선택",
                          }).catch(() => null);
                          if (picked) setOutputDir(picked);
                        }}
                      >
                        📁
                      </button>
                    </div>
                  </div>
                </div>
              </div>
            </details>

            <div class="sched-info-box span-2">
              <div>
                {tf(
                  "sched.info_archive",
                  "• 아카이브 유지(증분 수집): 예약 실행 시 기존 다운로드 기록(아카이브)을 유지하며 새 게시물·영상만 자동으로 받습니다. (이미 받은 항목은 중복 다운로드하지 않습니다.)",
                )}
              </div>
              <div>
                {tf(
                  "sched.info_missed",
                  "• 종료 중 예약 시각 경과 시: 앱이 꺼져 있는 동안 지정 시각이 지났다면, 다음에 프로그램을 다시 실행했을 때 약 15초 내에 놓친 예약을 1회 즉시 실행한 뒤 다음 주기로 갱신됩니다. (특정 시간대 제한이 켜져 있고 현재가 그 시간대 밖이면 다음 허용 시각까지 대기합니다.)",
                )}
              </div>
            </div>

            <label class="pop-check span-2">
              <input
                type="checkbox"
                id="sched-enabled"
                checked={enabled}
                onChange={(e) => setEnabled(e.currentTarget.checked)}
              />
              <span>{tf("sched.enable_now", "등록 즉시 예약 감시 활성화")}</span>
            </label>
          </div>
          <div
            class={`feedback-line${feedback.msg ? (feedback.isErr ? " err" : " ok") : ""}`}
          >
            {feedback.msg}
          </div>
        </div>
        <div class="modal-footer">
          <button
            type="button"
            class="btn-subtle"
            onClick={closeScheduleModal}
          >
            {tf("common.cancel", "취소")}
          </button>
          <button
            type="button"
            class="btn-primary"
            id="btn-save-schedule"
            onClick={() => void onSave()}
          >
            {tf("sched.save", "예약 저장")}
          </button>
        </div>
      </div>
    </div>
  );
}
