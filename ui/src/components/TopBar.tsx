import { useEffect, useState } from "preact/hooks";
import { tf } from "../i18n";
import { invokeCmd } from "../ipc";
import {
  activeOneTimeOptionCount,
  batchModalOpen,
  closeAllPopovers,
  enqueueUrls,
  formatPickerModal,
  globalDefaults,
  inputMode,
  openPopover,
  openScheduleModal,
  oneTimeOptions,
  patchOneTimeOptions,
  QUALITY_LABELS,
  qualityState,
  resetOneTimeOptions,
  resolvedGlobalCookie,
  setCustomQuality,
  setInputModeState,
  setQualityPreset,
  siteProfiles,
  topUrlMulti,
  topUrlSingle,
} from "../state";
import type {
  MediaFormatInfo,
  QualityPreset,
} from "../types/protocol";
import { PROTOCOL_VERSION } from "../types/protocol";
import {
  extractUrls,
  fmtBytes,
  fmtEta,
  formatError,
  parseEngineKind,
  resolveImpersonate,
} from "../utils";

const QUALITY_MENU_ITEMS: { q: QualityPreset; label: string }[] = [
  { q: "best", label: "최고화질 (Best)" },
  { q: "p2160", label: "4K (2160p 이하)" },
  { q: "p1440", label: "1440p 이하" },
  { q: "p1080", label: "1080p 이하" },
  { q: "p720", label: "720p 이하" },
  { q: "p480", label: "480p 이하" },
  { q: "audio_only", label: "음원만 (원본 그대로)" },
];

function FormatPickerModal() {
  const modal = formatPickerModal.value;
  const [loading, setLoading] = useState(false);
  const [title, setTitle] = useState("");
  const [uploader, setUploader] = useState("-");
  const [engine, setEngine] = useState("");
  const [thumbUrl, setThumbUrl] = useState<string | null>(null);
  const [durationSec, setDurationSec] = useState<number | null>(null);
  const [warnings, setWarnings] = useState<string[]>([]);
  const [formats, setFormats] = useState<MediaFormatInfo[]>([]);
  const [selectedFid, setSelectedFid] = useState<string | null>(null);
  const [expr, setExpr] = useState("");
  const [feedback, setFeedback] = useState<{ msg: string; isErr: boolean }>({
    msg: "",
    isErr: false,
  });

  useEffect(() => {
    if (!modal.open || !modal.url) return;
    let cancelled = false;
    setLoading(true);
    setFormats([]);
    setSelectedFid(null);
    setExpr("");
    setFeedback({ msg: "", isErr: false });
    const opts = oneTimeOptions.peek();
    invokeCmd("inspect_url", {
      req: {
        v: PROTOCOL_VERSION,
        url: modal.url,
        engine_override: parseEngineKind(opts.engine),
        force_generic: false,
        extractor_args: opts.extractorArgs.trim() || null,
        fetch_metadata: true,
      },
    })
      .then((res) => {
        if (cancelled) return;
        setTitle(res.title || modal.url);
        setUploader(res.uploader || "-");
        setEngine(res.engine);
        setThumbUrl(res.thumbnail_url ?? null);
        setDurationSec(res.duration_sec ?? null);
        setWarnings(res.warnings || []);
        setFormats(res.formats || []);
      })
      .catch((err) => {
        if (cancelled) return;
        setFeedback({ msg: `사전 조회 실패: ${formatError(err)}`, isErr: true });
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [modal.open, modal.url]);

  if (!modal.open) return null;

  const close = (): void => {
    formatPickerModal.value = { open: false, url: "" };
  };

  const onDownload = async (): Promise<void> => {
    const trimmed = expr.trim();
    if (!trimmed) {
      setFeedback({
        msg: "포맷을 선택하거나 표현식을 입력하세요.",
        isErr: true,
      });
      return;
    }
    setCustomQuality(trimmed);
    await enqueueUrls([modal.url], {
      quality_preset: "custom",
      custom_format_expr: trimmed,
    });
    topUrlSingle.value = "";
    close();
  };

  return (
    <div
      class="modal-backdrop"
      id="modal-formats"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) close();
      }}
    >
      <div class="modal-dialog modal-lg">
        <div class="modal-header">
          <h2>🔍 포맷 직접 선택</h2>
          <button type="button" class="modal-close" onClick={close}>
            ✕
          </button>
        </div>
        <div class="modal-body">
          <div class="fmt-meta-card" id="fmt-meta-card">
            {loading ? (
              <div class="meta-dim">스트림 정보를 조회하는 중...</div>
            ) : (
              <>
                {thumbUrl && (
                  <img
                    class="fmt-meta-thumb"
                    src={thumbUrl}
                    referrerPolicy="no-referrer"
                  />
                )}
                <div style={{ minWidth: 0, flex: 1 }}>
                  <div
                    style={{
                      fontWeight: 600,
                      overflow: "hidden",
                      textOverflow: "ellipsis",
                      whiteSpace: "nowrap",
                    }}
                  >
                    {title || modal.url}
                  </div>
                  <div class="meta-dim">
                    {uploader} · 엔진: {engine}
                    {durationSec
                      ? ` · ${fmtEta(durationSec).replace(" 남음", "")}`
                      : ""}
                  </div>
                  {warnings.length > 0 && (
                    <div class="feedback-line err">{warnings.join("; ")}</div>
                  )}
                </div>
              </>
            )}
          </div>
          <div class="fmt-table-wrap">
            <table class="fmt-table">
              <thead>
                <tr>
                  <th style={{ width: "36px" }} />
                  <th>ID</th>
                  <th>유형</th>
                  <th>해상도 / FPS</th>
                  <th>비디오 코덱</th>
                  <th>오디오 코덱</th>
                  <th>확장자</th>
                  <th>예상 용량</th>
                </tr>
              </thead>
              <tbody id="fmt-tbody">
                {!loading && formats.length === 0 ? (
                  <tr>
                    <td
                      colSpan={8}
                      class="meta-dim"
                      style={{ textAlign: "center", padding: "16px" }}
                    >
                      선택 가능한 개별 포맷 정보가 없습니다. (이미지 사이트
                      또는 직접 표현식 입력 가능)
                    </td>
                  </tr>
                ) : (
                  formats.map((f) => {
                    const type =
                      f.has_video && f.has_audio
                        ? "V+A"
                        : f.has_video
                          ? "Video"
                          : "Audio";
                    const resFps = `${f.resolution || "-"}${f.fps ? ` @${f.fps}fps` : ""}`;
                    const size = fmtBytes(f.filesize_approx ?? f.filesize);
                    return (
                      <tr
                        key={f.format_id}
                        class={selectedFid === f.format_id ? "selected" : ""}
                        onClick={() => {
                          setSelectedFid(f.format_id);
                          setExpr(
                            f.has_video && !f.has_audio
                              ? `${f.format_id}+ba/b`
                              : f.format_id,
                          );
                        }}
                      >
                        <td>
                          <input
                            type="radio"
                            name="fmt-pick"
                            checked={selectedFid === f.format_id}
                            onChange={() => {}}
                          />
                        </td>
                        <td class="mono">{f.format_id}</td>
                        <td>
                          <span class="badge">{type}</span>
                        </td>
                        <td class="tabular">{resFps}</td>
                        <td class="mono">{f.vcodec || "-"}</td>
                        <td class="mono">{f.acodec || "-"}</td>
                        <td class="mono">{f.ext || "-"}</td>
                        <td class="tabular">{size}</td>
                      </tr>
                    );
                  })
                )}
              </tbody>
            </table>
          </div>
          <div class="field-row" style={{ marginTop: "10px" }}>
            <label class="field-label">
              커스텀 <code>-f</code> 표현식 (비디오+오디오 예:{" "}
              <code>137+140</code>)
            </label>
            <input
              type="text"
              id="fmt-custom-expr"
              class="mono"
              value={expr}
              onInput={(e) => setExpr(e.currentTarget.value)}
              placeholder="위 표에서 항목을 클릭하거나 직접 입력하세요"
            />
          </div>
          <div
            class={`feedback-line${feedback.msg ? (feedback.isErr ? " err" : " ok") : ""}`}
          >
            {feedback.msg}
          </div>
        </div>
        <div class="modal-footer">
          <button type="button" class="btn-subtle" onClick={close}>
            취소
          </button>
          <button
            type="button"
            class="btn-primary"
            id="btn-fmt-download"
            onClick={() => void onDownload()}
          >
            선택 포맷 다운로드
          </button>
        </div>
      </div>
    </div>
  );
}

function BatchModal() {
  const open = batchModalOpen.value;
  const [text, setText] = useState("");
  const [feedback, setFeedback] = useState("");

  if (!open) return null;

  const onEnqueue = async (): Promise<void> => {
    const urls = extractUrls(text);
    if (!urls.length) {
      setFeedback("유효한 http/https URL이 없습니다.");
      return;
    }
    await enqueueUrls(urls);
    setText("");
    setFeedback("");
    batchModalOpen.value = false;
  };

  return (
    <div
      class="modal-backdrop"
      id="modal-batch"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) batchModalOpen.value = false;
      }}
    >
      <div class="modal-dialog modal-md">
        <div class="modal-header">
          <h2>다중 URL 일괄 등록</h2>
          <button
            type="button"
            class="modal-close"
            onClick={() => {
              batchModalOpen.value = false;
            }}
          >
            ✕
          </button>
        </div>
        <div class="modal-body">
          <p class="meta-dim" style={{ marginBottom: "8px" }}>
            줄바꿈으로 구분해 여러 URL을 붙여넣으세요. 상단에서 고른 화질과
            옵션이 공통 적용됩니다.
          </p>
          <textarea
            id="batch-urls-input"
            rows={10}
            class="mono"
            placeholder={"https://...\nhttps://..."}
            value={text}
            onInput={(e) => setText(e.currentTarget.value)}
          />
          <div class={`feedback-line${feedback ? " err" : ""}`}>{feedback}</div>
        </div>
        <div class="modal-footer">
          <button
            type="button"
            class="btn-subtle"
            onClick={() => {
              batchModalOpen.value = false;
            }}
          >
            닫기
          </button>
          <button
            type="button"
            class="btn-primary"
            id="btn-batch-enqueue"
            onClick={() => void onEnqueue()}
          >
            일괄 다운로드 시작
          </button>
        </div>
      </div>
    </div>
  );
}

export function TopBar() {
  const mode = inputMode.value;
  const isMulti = mode === "multi";
  const singleUrl = topUrlSingle.value;
  const multiText = topUrlMulti.value;
  const q = qualityState.value;
  const opts = oneTimeOptions.value;
  const optCount = activeOneTimeOptionCount.value;
  const popover = openPopover.value;
  const inherited = globalDefaults.value?.default_quality_preset || "best";
  const globalCookieKey = resolvedGlobalCookie.value;
  const profilesCount = siteProfiles.value.length;

  const [routeBadge, setRouteBadge] = useState<{
    text: string;
    cls: string;
  } | null>(null);
  const [cookieBadge, setCookieBadge] = useState<{
    text: string;
    warn: boolean;
  } | null>(null);
  const [autoSwitchFrom, setAutoSwitchFrom] = useState<string | null>(null);

  const isNonYtDlp = Boolean(opts.engine) && opts.engine !== "yt-dlp";
  const allowYtDlpAdv = !isNonYtDlp;

  // Debounced routing & cookie warning preview
  useEffect(() => {
    void globalCookieKey;
    void profilesCount;
    const val = singleUrl.trim();
    if (!val || !/^https?:\/\//i.test(val)) {
      setRouteBadge(null);
      setCookieBadge(null);
      setAutoSwitchFrom(null);
      return;
    }
    const timer = setTimeout(async () => {
      try {
        const engineOverride = parseEngineKind(opts.engine);
        const allowAdv = !engineOverride || engineOverride === "yt-dlp";
        const unsupportedSiteMode = allowAdv && opts.unsupportedSite;
        const res = await invokeCmd("inspect_url", {
          req: {
            v: PROTOCOL_VERSION,
            url: val,
            engine_override: engineOverride,
            force_generic: false,
            unsupported_site_mode: unsupportedSiteMode,
            custom_referer: unsupportedSiteMode
              ? opts.customReferer.trim() || null
              : null,
            live_from_start: allowAdv && opts.liveFromStart,
            impersonate: allowAdv
              ? resolveImpersonate(opts.impersonate, opts.impersonateCustom)
              : null,
            fetch_metadata: false,
          },
        });
        const label = res.routing_badge
          ? res.routing_badge
          : res.site_profile_id
            ? `${res.site_profile_id} · ${res.engine}`
            : res.engine;
        const routeExtra = res.auto_switched_from
          ? " autoswitch"
          : res.engine === "gallery-dl"
            ? " gdl"
            : res.engine === "streamlink"
              ? " live"
              : "";
        setRouteBadge({ text: label, cls: `inline-route-badge${routeExtra}` });
        setAutoSwitchFrom(res.auto_switched_from ?? null);
        if (res.cookie_warning) {
          setCookieBadge({
            text: `⚠ ${res.cookie_warning}`,
            warn: res.cookie_warning.includes("곧"),
          });
        } else {
          setCookieBadge(null);
        }
      } catch {
        setRouteBadge(null);
        setCookieBadge(null);
        setAutoSwitchFrom(null);
      }
    }, 180);
    return () => clearTimeout(timer);
  }, [
    singleUrl,
    opts.engine,
    opts.unsupportedSite,
    opts.customReferer,
    opts.liveFromStart,
    opts.impersonate,
    opts.impersonateCustom,
    globalCookieKey,
    profilesCount,
  ]);

  const inhText = tf(`top.q.${inherited}`, QUALITY_LABELS[inherited] || "최고화질");
  const qualityBtnLabel =
    q.preset === "inherit"
      ? tf("top.quality_default", `화질: 기본 (${inhText.replace("화질", "")})`)
      : q.preset === "custom" && q.customFormatExpr
        ? `${tf("top.quality_prefix", "화질")}: ${q.customFormatExpr.slice(0, 12)}`
        : `${tf("top.quality_prefix", "화질")}: ${tf(`top.q.${q.preset}`, QUALITY_LABELS[q.preset] || q.preset)}`;

  const switchMode = (next: "single" | "multi"): void => {
    setInputModeState(next);
    if (next === "multi") {
      const s = topUrlSingle.peek().trim();
      if (s && !topUrlMulti.peek().trim()) {
        topUrlMulti.value = s;
        topUrlSingle.value = "";
        setRouteBadge(null);
        setCookieBadge(null);
      }
    } else {
      const urls = extractUrls(topUrlMulti.peek());
      if (urls.length === 1 && !topUrlSingle.peek().trim()) {
        topUrlSingle.value = urls[0];
        topUrlMulti.value = "";
      }
    }
  };

  const enqueueFromInput = async (): Promise<void> => {
    if (inputMode.peek() === "multi") {
      const urls = extractUrls(topUrlMulti.peek());
      if (!urls.length) {
        alert("유효한 http/https URL을 한 줄에 하나씩 입력하세요.");
        return;
      }
      await enqueueUrls(urls);
      topUrlMulti.value = "";
      return;
    }
    const raw = topUrlSingle.peek().trim();
    const urls = extractUrls(raw);
    if (!urls.length) {
      if (!raw) return;
      await enqueueUrls([raw]);
    } else {
      await enqueueUrls(urls);
    }
    topUrlSingle.value = "";
    setRouteBadge(null);
    setCookieBadge(null);
  };

  const applyQuickDays = (days: number): void => {
    if (!days || days <= 0) {
      patchOneTimeOptions({ dateAfter: "" });
      return;
    }
    const d = new Date();
    d.setDate(d.getDate() - days);
    const yyyy = d.getFullYear();
    const mm = String(d.getMonth() + 1).padStart(2, "0");
    const dd = String(d.getDate()).padStart(2, "0");
    patchOneTimeOptions({ dateAfter: `${yyyy}-${mm}-${dd}` });
  };

  const multiCount = extractUrls(multiText).length;

  return (
    <>
      <header
        class={`top-bar${isMulti ? " multi-mode" : ""}`}
        id="top-bar"
      >
        {/* Unified Single / Multi Input Mode Switch */}
        <div
          class="mode-switch"
          id="input-mode-switch"
          role="group"
          aria-label="입력 모드"
        >
          <button
            type="button"
            class={`mode-btn${!isMulti ? " active" : ""}`}
            title={tf(
              "top.mode.single_title",
              "단일 URL 입력 (Enter로 즉시 등록)",
            )}
            onClick={() => switchMode("single")}
          >
            {tf("top.mode.single", "단일")}
          </button>
          <button
            type="button"
            class={`mode-btn${isMulti ? " active" : ""}`}
            title={tf(
              "top.mode.multi_title",
              "여러 URL을 줄바꿈으로 일괄 등록",
            )}
            onClick={() => switchMode("multi")}
          >
            {tf("top.mode.multi", "다중")}
          </button>
        </div>

        {/* Single URL Field */}
        <div
          class={`url-field-wrap${isMulti ? " hidden" : ""}`}
          id="url-single-wrap"
        >
          <input
            type="text"
            id="url-input"
            class="url-input"
            value={singleUrl}
            onInput={(e) => {
              topUrlSingle.value = e.currentTarget.value;
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                void enqueueFromInput();
              }
            }}
            onPaste={(e) => {
              const pasted = e.clipboardData?.getData("text") || "";
              if (pasted.includes("\n")) {
                const urls = extractUrls(pasted);
                if (urls.length > 1) {
                  e.preventDefault();
                  void enqueueUrls(urls);
                }
              }
            }}
            placeholder={tf(
              "top.url_placeholder",
              "URL을 붙여넣고 Enter로 즉시 다운로드 (여러 줄 붙여넣기 시 자동 일괄 등록)",
            )}
            autocomplete="off"
            spellcheck={false}
          />
          <div class="inline-badges">
            {cookieBadge && (
              <span
                class={`inline-cookie-badge${cookieBadge.warn ? " warn" : ""}`}
                id="inline-cookie-badge"
              >
                {cookieBadge.text}
              </span>
            )}
            {routeBadge && (
              <span class={routeBadge.cls} id="inline-route-badge">
                {routeBadge.text}
              </span>
            )}
          </div>
        </div>

        {/* Multi URL Inline Area */}
        <div
          class={`url-multi-wrap${!isMulti ? " hidden" : ""}`}
          id="url-multi-wrap"
        >
          <textarea
            id="url-multi-input"
            class="url-multi-input mono"
            rows={3}
            value={multiText}
            onInput={(e) => {
              topUrlMulti.value = e.currentTarget.value;
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
                e.preventDefault();
                void enqueueFromInput();
              }
            }}
            placeholder={tf(
              "top.multi_placeholder",
              "여러 URL을 줄바꿈으로 붙여넣으세요 (Ctrl+Enter로 일괄 다운로드)",
            )}
            spellcheck={false}
          />
          <div class="multi-meta-bar">
            <span class="badge version-badge tabular" id="multi-url-count">
              {multiCount}개 URL
            </span>
            <button
              type="button"
              class="btn-subtle btn-xs"
              id="btn-multi-clear"
              onClick={() => {
                topUrlMulti.value = "";
              }}
            >
              {tf("top.clear", "비우기")}
            </button>
          </div>
        </div>

        {/* 1-Click Video Quality Dropdown */}
        <div class="dropdown-wrap" id="quality-dropdown-wrap">
          <button
            type="button"
            class="toolbar-btn quality-btn"
            id="btn-quality-menu"
            title={tf("top.quality_title", "영상 화질 또는 원본 음원 선택")}
            onClick={(e) => {
              e.stopPropagation();
              const isOpen = popover === "quality";
              closeAllPopovers();
              if (!isOpen) openPopover.value = "quality";
            }}
          >
            <span id="quality-btn-label">{qualityBtnLabel}</span>
            <span class="caret">▾</span>
          </button>
          <div
            class={`popover-menu quality-menu${popover !== "quality" ? " hidden" : ""}`}
            id="quality-menu"
          >
            <button
              type="button"
              class={`menu-item${q.preset === "inherit" ? " active" : ""}`}
              onClick={() => {
                setQualityPreset("inherit");
                closeAllPopovers();
              }}
            >
              <span id="q-inherit-label">전역 기본값 ({inhText})</span>
            </button>
            {QUALITY_MENU_ITEMS.map((item) => (
              <button
                key={item.q}
                type="button"
                class={`menu-item${q.preset === item.q ? " active" : ""}`}
                onClick={() => {
                  setQualityPreset(item.q);
                  closeAllPopovers();
                }}
              >
                {item.label}
              </button>
            ))}
            <div class="menu-sep" />
            <button
              type="button"
              class="menu-item accent-item"
              id="btn-open-format-picker"
              onClick={() => {
                closeAllPopovers();
                const raw = isMulti ? multiText.trim() : singleUrl.trim();
                const url = extractUrls(raw)[0] || raw;
                if (!url) {
                  alert("먼저 상단 입력창에 영상 URL을 입력하세요.");
                  return;
                }
                formatPickerModal.value = { open: true, url };
              }}
            >
              🔍 포맷 직접 선택...
            </button>
          </div>
        </div>

        {/* One-Time Individual Options Popover */}
        <div class="dropdown-wrap" id="options-popover-wrap">
          <button
            type="button"
            class={`toolbar-btn${optCount > 0 ? " has-active-opt" : ""}`}
            id="btn-options-popover"
            title={tf(
              "top.options_title",
              "이번 다운로드에만 적용할 1회성 옵션",
            )}
            onClick={(e) => {
              e.stopPropagation();
              const isOpen = popover === "options";
              closeAllPopovers();
              if (!isOpen) openPopover.value = "options";
            }}
          >
            <span id="options-btn-label">
              {optCount > 0
                ? `${tf("top.options", "개별옵션")} (${optCount})`
                : tf("top.options", "개별옵션")}
            </span>{" "}
            <span class="caret">▾</span>
          </button>
          <div
            class={`popover-panel${popover !== "options" ? " hidden" : ""}`}
            id="options-popover"
            onClick={(e) => e.stopPropagation()}
          >
            <div class="popover-title">
              1회성 다운로드 옵션 (이번 작업만 적용)
            </div>
            <div class="pop-grid">
              <div class="pop-field span-2">
                <span>저장 폴더 (1회성 · 비우면 기본 폴더)</span>
                <div class="path-row">
                  <input
                    type="text"
                    id="opt-output-dir"
                    class="mono"
                    placeholder="비워두면 전역 저장 폴더 사용"
                    value={opts.outputDir}
                    onInput={(e) =>
                      patchOneTimeOptions({ outputDir: e.currentTarget.value })
                    }
                  />
                  <button
                    type="button"
                    class="btn-subtle btn-sm"
                    id="btn-opt-browse-dir"
                    title="1회성 저장 폴더 선택"
                    onClick={async () => {
                      const picked = await invokeCmd("pick_folder_dialog", {
                        title: "1회성 다운로드 저장 폴더 선택",
                      }).catch(() => null);
                      if (picked) patchOneTimeOptions({ outputDir: picked });
                    }}
                  >
                    📁
                  </button>
                </div>
              </div>
              <label class="pop-field">
                <span>최대 수집 개수 (인스타·X 등)</span>
                <input
                  type="number"
                  id="opt-max-items"
                  min={1}
                  placeholder="제한 없음 (예: 20)"
                  value={opts.maxItems}
                  onInput={(e) =>
                    patchOneTimeOptions({ maxItems: e.currentTarget.value })
                  }
                />
              </label>
              <div class="pop-field">
                <span>수집 날짜 기준 (이후 게시물만)</span>
                <input
                  type="date"
                  id="opt-date-after"
                  value={opts.dateAfter}
                  onInput={(e) =>
                    patchOneTimeOptions({ dateAfter: e.currentTarget.value })
                  }
                />
              </div>
              <div class="pop-field span-2">
                <div class="date-quick-chips" id="date-quick-chips">
                  <span class="meta-dim" style={{ fontSize: "11px" }}>
                    빠른 기간:
                  </span>
                  <button
                    type="button"
                    class="token-chip"
                    onClick={() => applyQuickDays(7)}
                  >
                    최근 7일
                  </button>
                  <button
                    type="button"
                    class="token-chip"
                    onClick={() => applyQuickDays(30)}
                  >
                    최근 30일
                  </button>
                  <button
                    type="button"
                    class="token-chip"
                    onClick={() => applyQuickDays(90)}
                  >
                    최근 90일
                  </button>
                  <button
                    type="button"
                    class="token-chip"
                    onClick={() => applyQuickDays(0)}
                  >
                    지움
                  </button>
                </div>
              </div>
              <label class="pop-field">
                <span>엔진 강제</span>
                <select
                  id="opt-engine"
                  value={opts.engine}
                  onChange={(e) =>
                    patchOneTimeOptions({ engine: e.currentTarget.value })
                  }
                >
                  <option value="">자동 (프로파일/휴리스틱)</option>
                  <option value="yt-dlp">yt-dlp</option>
                  <option value="gallery-dl">gallery-dl</option>
                  <option value="streamlink">streamlink (라이브)</option>
                  <option value="custom_cli">custom_cli</option>
                </select>
              </label>
              <label class="pop-field">
                <span>선호 코덱 (yt-dlp 스트림 선택)</span>
                <select
                  id="opt-codec"
                  value={opts.codec}
                  onChange={(e) =>
                    patchOneTimeOptions({ codec: e.currentTarget.value })
                  }
                >
                  <option value="">전역 기본값 상속</option>
                  <option value="auto">자동 (제한 없음)</option>
                  <option value="h264_mp4">H.264 + MP4 (호환성)</option>
                  <option value="av1">AV1 (고효율)</option>
                  <option value="vp9">VP9</option>
                </select>
              </label>
              <label class="pop-field">
                <span>음질 (원본 스트림 선택)</span>
                <select
                  id="opt-audio-quality"
                  value={opts.audioQuality}
                  onChange={(e) =>
                    patchOneTimeOptions({ audioQuality: e.currentTarget.value })
                  }
                >
                  <option value="">전역 기본값 상속</option>
                  <option value="best">최고 음질 (원본)</option>
                  <option value="aac_m4a">M4A / AAC 호환성 우선</option>
                  <option value="abr128">표준 음질 (~128 kbps)</option>
                  <option value="abr64">절약 음질 (~64 kbps)</option>
                </select>
              </label>
              <label class="pop-field">
                <span>무손실 리먹싱</span>
                <select
                  id="opt-preset"
                  value={opts.preset}
                  onChange={(e) =>
                    patchOneTimeOptions({ preset: e.currentTarget.value })
                  }
                >
                  <option value="">전역 기본값 상속</option>
                  <option value="none">원본 그대로 (리먹싱 없음)</option>
                  <option value="mp4_faststart">MP4 (faststart · 무손실)</option>
                  <option value="remux_mkv">MKV (무손실)</option>
                </select>
              </label>
              <label class="pop-field span-2">
                <span>파일명 접미사</span>
                <input
                  type="text"
                  id="opt-suffix"
                  placeholder="예: _hd"
                  value={opts.suffix}
                  onInput={(e) =>
                    patchOneTimeOptions({ suffix: e.currentTarget.value })
                  }
                />
              </label>
              <label class="pop-field span-2">
                <span>extractor-args (yt-dlp)</span>
                <input
                  type="text"
                  id="opt-extractor-args"
                  placeholder="예: youtube:player_client=web"
                  value={opts.extractorArgs}
                  onInput={(e) =>
                    patchOneTimeOptions({
                      extractorArgs: e.currentTarget.value,
                    })
                  }
                />
              </label>
              <label class="pop-field span-2">
                <span>
                  {tf(
                    "top.opt.extra_args",
                    '추가 CLI 인자 (1회성 · 공백 포함은 "따옴표" · 비밀번호 자동 마스킹)',
                  )}
                </span>
                <input
                  type="text"
                  id="opt-extra-args"
                  class="mono"
                  placeholder={tf(
                    "top.opt.extra_args_ph",
                    "예: --soop-stream-password 방비밀번호",
                  )}
                  value={opts.extraArgs}
                  onInput={(e) =>
                    patchOneTimeOptions({
                      extraArgs: e.currentTarget.value,
                    })
                  }
                />
              </label>
              <label class="pop-check span-2">
                <input
                  type="checkbox"
                  id="opt-ignore-archive"
                  checked={opts.ignoreArchive}
                  onChange={(e) =>
                    patchOneTimeOptions({
                      ignoreArchive: e.currentTarget.checked,
                    })
                  }
                />
                <span>중복 기록 무시 (아카이브 무시하고 다시 받기)</span>
              </label>
            </div>
            <details
              class="advanced-accordion opt-ytdlp-accordion"
              id="opt-ytdlp-accordion"
            >
              <summary
                id="opt-ytdlp-summary"
                title={isNonYtDlp ? "yt-dlp 전용 옵션" : "yt-dlp 전용 고급 옵션"}
              >
                <span>{tf("top.opt.ytdlp_adv", "고급 옵션 (yt-dlp) ▾")}</span>
                {allowYtDlpAdv && autoSwitchFrom && (
                  <span
                    class="badge badge-auto-switch"
                    id="opt-autoswitch-badge"
                    title={`${autoSwitchFrom} → yt-dlp 자동 전환됨`}
                  >
                    yt-dlp로 자동 전환됨
                  </span>
                )}
              </summary>
              <div
                class={`accordion-body opt-ytdlp-body${isNonYtDlp ? " disabled-group" : ""}`}
                id="opt-ytdlp-fields"
                title={isNonYtDlp ? "yt-dlp 전용 옵션" : ""}
              >
                {isNonYtDlp && (
                  <div
                    class="meta-dim opt-disabled-note"
                    id="opt-ytdlp-disabled-note"
                  >
                    yt-dlp 전용 옵션 (현재 엔진 강제 설정으로 비활성화됨)
                  </div>
                )}
                <label class="pop-check opt-full-row">
                  <input
                    type="checkbox"
                    id="opt-unsupported-site"
                    disabled={isNonYtDlp}
                    checked={opts.unsupportedSite}
                    onChange={(e) =>
                      patchOneTimeOptions({
                        unsupportedSite: e.currentTarget.checked,
                      })
                    }
                  />
                  <span>
                    <strong>미지원 사이트 강제 추출</strong> (Generic + 브라우저
                    위장)
                  </span>
                </label>
                {opts.unsupportedSite && (
                  <div
                    class="pop-field"
                    id="opt-referer-wrap"
                    style={{ margin: "2px 0 6px" }}
                  >
                    <input
                      type="text"
                      id="opt-custom-referer"
                      class="mono"
                      disabled={isNonYtDlp}
                      placeholder="Referer URL (선택, 예: https://example.com/)"
                      value={opts.customReferer}
                      onInput={(e) =>
                        patchOneTimeOptions({
                          customReferer: e.currentTarget.value,
                        })
                      }
                    />
                  </div>
                )}
                <div class="pop-check-grid">
                  <label class="pop-check">
                    <input
                      type="checkbox"
                      id="opt-live-from-start"
                      disabled={isNonYtDlp}
                      checked={opts.liveFromStart}
                      onChange={(e) =>
                        patchOneTimeOptions({
                          liveFromStart: e.currentTarget.checked,
                        })
                      }
                    />
                    <span>라이브 처음부터 받기</span>
                  </label>
                  <label class="pop-check">
                    <input
                      type="checkbox"
                      id="opt-embed-thumbnail"
                      disabled={isNonYtDlp}
                      checked={opts.embedThumbnail}
                      onChange={(e) =>
                        patchOneTimeOptions({
                          embedThumbnail: e.currentTarget.checked,
                        })
                      }
                    />
                    <span>썸네일 삽입</span>
                  </label>
                  <label class="pop-check">
                    <input
                      type="checkbox"
                      id="opt-embed-chapters"
                      disabled={isNonYtDlp}
                      checked={opts.embedChapters}
                      onChange={(e) =>
                        patchOneTimeOptions({
                          embedChapters: e.currentTarget.checked,
                        })
                      }
                    />
                    <span>챕터 삽입</span>
                  </label>
                  <label class="pop-check">
                    <input
                      type="checkbox"
                      id="opt-embed-subs"
                      disabled={isNonYtDlp}
                      checked={opts.embedSubs}
                      onChange={(e) =>
                        patchOneTimeOptions({
                          embedSubs: e.currentTarget.checked,
                        })
                      }
                    />
                    <span>자막 삽입</span>
                  </label>
                  <label class="pop-check">
                    <input
                      type="checkbox"
                      id="opt-write-info-json"
                      disabled={isNonYtDlp}
                      checked={opts.writeInfoJson}
                      onChange={(e) =>
                        patchOneTimeOptions({
                          writeInfoJson: e.currentTarget.checked,
                        })
                      }
                    />
                    <span>info.json 저장</span>
                  </label>
                </div>
                <div class="pop-field" style={{ marginTop: "6px" }}>
                  <span>브라우저 위장 (impersonate)</span>
                  <select
                    id="opt-impersonate"
                    disabled={isNonYtDlp}
                    value={opts.impersonate}
                    onChange={(e) =>
                      patchOneTimeOptions({
                        impersonate: e.currentTarget.value,
                      })
                    }
                  >
                    <option value="">전역 기본값 상속</option>
                    <option value="none">사용 안 함</option>
                    <option value="chrome">chrome</option>
                    <option value="edge">edge</option>
                    <option value="safari">safari</option>
                    <option value="custom">직접 입력</option>
                  </select>
                  {opts.impersonate === "custom" && (
                    <input
                      type="text"
                      id="opt-impersonate-custom"
                      class="mono"
                      disabled={isNonYtDlp}
                      placeholder="예: firefox-120 또는 chrome-131"
                      style={{ marginTop: "4px" }}
                      value={opts.impersonateCustom}
                      onInput={(e) =>
                        patchOneTimeOptions({
                          impersonateCustom: e.currentTarget.value,
                        })
                      }
                    />
                  )}
                </div>
              </div>
            </details>
            <div class="pop-footer">
              <button
                type="button"
                class="btn-subtle btn-sm"
                id="btn-reset-options"
                onClick={resetOneTimeOptions}
              >
                옵션 초기화
              </button>
            </div>
          </div>
        </div>

        <button
          type="button"
          class="toolbar-btn schedule-add-btn"
          id="btn-quick-schedule"
          title={tf(
            "top.schedule_title",
            "현재 URL을 라이브 감시 또는 정기 수집 예약으로 등록",
          )}
          onClick={() => {
            const raw = isMulti
              ? extractUrls(multiText)[0] || ""
              : singleUrl.trim();
            openScheduleModal({ prefillUrl: raw });
          }}
        >
          {tf("top.schedule", "⏰ 예약")}
        </button>
        <button
          type="button"
          class="btn-primary download-btn"
          id="btn-download"
          onClick={() => void enqueueFromInput()}
        >
          {isMulti ? "일괄 다운로드" : tf("top.download", "다운로드")}
        </button>
      </header>
      <FormatPickerModal />
      <BatchModal />
    </>
  );
}
