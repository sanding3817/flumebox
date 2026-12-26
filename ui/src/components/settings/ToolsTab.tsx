import { useEffect, useState } from "preact/hooks";
import { tf } from "../../i18n";
import { invokeCmd } from "../../ipc";
import {
  appPaths,
  appUpdateApplying,
  appUpdateChecking,
  appUpdateFeedback,
  appUpdateInfo,
  checkAppUpdate,
  engineFeedback,
  engineStatuses,
  jobCountsByStatus,
  localRpcInfo,
  rpcPortModalOpen,
  setEngineStatuses,
  setGlobalDefaults,
  setLocalRpcInfo,
  settingsFeedback,
} from "../../state";
import type {
  BinaryPaths,
  EngineUpdateResult,
  GlobalDefaults,
} from "../../types/protocol";
import {
  formatError,
  parseGalleryDlChannel,
  parseYtDlpChannel,
  resolveImpersonate,
  splitImpersonate,
} from "../../utils";
import { HelpTip } from "../HelpTooltip";

export interface ToolsTabProps {
  draft: GlobalDefaults;
  patchDraft: (patch: Partial<GlobalDefaults>) => void;
  patchBinaries: (patch: Partial<BinaryPaths>) => void;
  syncSavedBinaries: (fresh: GlobalDefaults) => void;
}

export function ToolsTab({
  draft,
  patchDraft,
  patchBinaries,
  syncSavedBinaries,
}: ToolsTabProps) {
  const engines = engineStatuses.value;
  const rpc = localRpcInfo.value;
  const engFb = engineFeedback.value;
  const paths = appPaths.value;
  const appUpd = appUpdateInfo.value;
  const appUpdChecking = appUpdateChecking.value;
  const appUpdApplying = appUpdateApplying.value;
  const appUpdFb = appUpdateFeedback.value;
  const currentAppVer = paths?.app_version || "0.7.2";
  const [refreshing, setRefreshing] = useState(false);
  const [busyKey, setBusyKey] = useState<string | null>(null);
  const [impersonateSplit, setImpersonateSplit] = useState(() =>
    splitImpersonate(draft.default_impersonate, false),
  );

  useEffect(() => {
    setImpersonateSplit(splitImpersonate(draft.default_impersonate, false));
  }, [draft.default_impersonate]);

  const checkEngines = async (): Promise<void> => {
    setRefreshing(true);
    try {
      const list = await invokeCmd("check_engines");
      setEngineStatuses(list || []);
    } catch (err) {
      if (engines.length > 0) {
        engineFeedback.value = {
          msg: `엔진 점검 실패: ${formatError(err)}`,
          isErr: true,
        };
      }
    } finally {
      setRefreshing(false);
    }
  };

  useEffect(() => {
    void checkEngines();
  }, []);

  const runToolAction = async (
    key: string,
    progressMsg: string,
    invokeFn: () => Promise<EngineUpdateResult>,
  ): Promise<void> => {
    setBusyKey(key);
    engineFeedback.value = { msg: progressMsg, isErr: false };
    try {
      const res = await invokeFn();
      const freshDefaults = await invokeCmd("get_global_defaults").catch(
        () => null,
      );
      if (freshDefaults) {
        setGlobalDefaults(freshDefaults);
        syncSavedBinaries(freshDefaults);
      }
      const msg = res.message || "완료";
      const chText =
        res.channel && !String(msg).includes(`(${res.channel})`)
          ? ` [${res.channel}]`
          : "";
      engineFeedback.value = { msg: `${msg}${chText}`, isErr: false };
      await checkEngines();
    } catch (err) {
      engineFeedback.value = {
        msg: `실패: ${formatError(err)}`,
        isErr: true,
      };
    } finally {
      setBusyKey(null);
    }
  };

  const browseExe = async (
    key: keyof BinaryPaths,
    title: string,
  ): Promise<void> => {
    const picked = await invokeCmd("pick_file_dialog", {
      title,
      filterName: "실행 파일 (*.exe)",
      filterPattern: "*.exe",
    }).catch(() => null);
    if (picked) patchBinaries({ [key]: picked });
  };

  return (
    <div class="settings-tab-panel" id="settings-tab-tools">
      <div class="section-box">
        <div class="row-between" style={{ marginBottom: "6px" }}>
          <div class="modal-title-group">
            <strong>{tf("update.title", "Flumebox 앱 업데이트")}</strong>
            <span class="badge mono">{`v${currentAppVer}`}</span>
            {appUpd?.update_available && appUpd.latest_version && (
              <span class="badge badge-st-completed">
                {tf("update.available_badge", "새 버전 v{ver}", {
                  ver: appUpd.latest_version,
                })}
              </span>
            )}
          </div>
          <div class="btn-group">
            {appUpd?.release_url && (
              <a
                class="btn-subtle btn-sm"
                href={appUpd.release_url}
                target="_blank"
                rel="noopener noreferrer"
                style={{ textDecoration: "none" }}
              >
                {tf("update.release_notes", "릴리즈 보기")}
              </a>
            )}
            <button
              type="button"
              class="btn-subtle btn-sm"
              id="btn-check-app-update"
              disabled={appUpdChecking || appUpdApplying}
              onClick={() => void checkAppUpdate(false)}
            >
              {appUpdChecking
                ? tf("update.checking", "확인 중...")
                : tf("update.check_btn", "업데이트 확인")}
            </button>
            {appUpd?.update_available && appUpd.download_url && (
              <button
                type="button"
                class="btn-primary btn-sm"
                id="btn-apply-app-update"
                disabled={appUpdApplying || appUpdChecking}
                onClick={async () => {
                  const activeCount = jobCountsByStatus.peek().active;
                  const warnLine =
                    activeCount > 0
                      ? `\n${tf("update.active_warn", "주의: 진행 중인 작업 {count}건이 중단됩니다.", { count: activeCount })}`
                      : "";
                  const ok = confirm(
                    `${tf("update.confirm_msg", "Flumebox를 v{ver}(으)로 업데이트하고 재시작할까요?", { ver: appUpd.latest_version || "" })}${warnLine}\n${tf("update.preserve_note", "app_data / Tools / downloads 폴더는 그대로 보존됩니다.")}`,
                  );
                  if (!ok) return;
                  appUpdateApplying.value = true;
                  appUpdateFeedback.value = {
                    msg: tf(
                      "update.downloading",
                      "업데이트 파일 다운로드 및 무결성 검증 중...",
                    ),
                    isErr: false,
                  };
                  try {
                    const res = await invokeCmd("apply_app_update");
                    appUpdateFeedback.value = {
                      msg: res.message,
                      isErr: false,
                    };
                  } catch (err) {
                    appUpdateFeedback.value = {
                      msg: formatError(err),
                      isErr: true,
                    };
                    appUpdateApplying.value = false;
                  }
                }}
              >
                {appUpdApplying
                  ? tf("update.applying", "적용 중...")
                  : tf("update.apply_btn", "업데이트 및 재시작")}
              </button>
            )}
          </div>
        </div>
        <div class="meta-dim">
          {tf(
            "update.desc",
            "GitHub Releases 포터블 ZIP을 받아 앱 파일만 교체하며, app_data · Tools · downloads는 보존됩니다.",
          )}
        </div>
        {appUpdFb.msg && (
          <div
            class={`feedback-line${appUpdFb.isErr ? " err" : ""}`}
            style={{ marginTop: "6px" }}
          >
            {appUpdFb.msg}
          </div>
        )}
      </div>

      <div class="section-box">
        <div class="row-between" style={{ marginBottom: "8px" }}>
          <strong>{tf("tools.engine_title", "엔진 버전 및 업데이트")}</strong>
          <div class="btn-group">
            <button
              type="button"
              class="btn-subtle btn-sm"
              id="btn-check-engines"
              onClick={() => void checkEngines()}
            >
              {tf("tools.recheck", "버전 재점검")}
            </button>
          </div>
        </div>

        <div
          class={`engine-compact-list${refreshing && engines.length > 0 ? " is-refreshing" : ""}`}
          id="engine-status-list"
        >
          {engines.length === 0 ? (
            <div class="meta-dim">엔진 버전 점검 중...</div>
          ) : (
            engines.map((e) => {
              if (e.name === "yt-dlp") {
                return (
                  <div
                    key={e.name}
                    class="engine-row engine-row-flex engine-row-ytdlp"
                  >
                    <strong>yt-dlp</strong>
                    <span
                      class={`badge ${e.available ? "badge-st-completed" : "badge-st-failed"}`}
                    >
                      {e.available ? "OK" : "MISSING"}
                    </span>
                    {e.channel && (
                      <span class={`badge badge-channel ${e.channel}`}>
                        {e.channel}
                      </span>
                    )}
                    <span class="eng-ver mono" title={e.path}>
                      {e.version || e.error || e.path}
                    </span>
                    <div class="engine-row-controls">
                      <select
                        id="set-ytdlp-channel"
                        class="engine-channel-select"
                        title="yt-dlp 업데이트 채널"
                        value={draft.ytdlp_update_channel || "nightly"}
                        onChange={(ev) =>
                          patchDraft({
                            ytdlp_update_channel: parseYtDlpChannel(
                              ev.currentTarget.value,
                            ),
                          })
                        }
                      >
                        <option value="stable">Stable</option>
                        <option value="nightly">
                          {tf("tools.channel_nightly_rec", "Nightly (권장)")}
                        </option>
                        <option value="master">Master</option>
                      </select>
                      <button
                        type="button"
                        class="btn-subtle btn-sm"
                        disabled={busyKey === "yt-dlp"}
                        onClick={() => {
                          const ch = draft.ytdlp_update_channel || "nightly";
                          void runToolAction(
                            "yt-dlp",
                            `yt-dlp (${ch}) 다운로드/업데이트 중...`,
                            () => invokeCmd("update_yt_dlp", { channel: ch }),
                          );
                        }}
                      >
                        {e.available
                          ? tf("msg.btn_update_channel", "업데이트 / 채널 전환")
                          : tf("msg.btn_download", "다운로드")}
                      </button>
                    </div>
                  </div>
                );
              }
              if (e.name === "gallery-dl") {
                return (
                  <div key={e.name} class="engine-row engine-row-flex">
                    <strong>gallery-dl</strong>
                    <span
                      class={`badge ${e.available ? "badge-st-completed" : "badge-st-failed"}`}
                    >
                      {e.available ? "OK" : "MISSING"}
                    </span>
                    {e.channel && (
                      <span class={`badge badge-channel ${e.channel}`}>
                        {e.channel}
                      </span>
                    )}
                    <span class="eng-ver mono" title={e.path}>
                      {e.version || e.error || e.path}
                    </span>
                    <div class="engine-row-controls">
                      <select
                        id="set-gallerydl-channel"
                        class="engine-channel-select"
                        title="gallery-dl 업데이트 채널"
                        value={draft.gallery_dl_update_channel || "stable"}
                        onChange={(ev) =>
                          patchDraft({
                            gallery_dl_update_channel: parseGalleryDlChannel(
                              ev.currentTarget.value,
                            ),
                          })
                        }
                      >
                        <option value="stable">Stable (Codeberg)</option>
                        <option value="nightly">Nightly (GitHub)</option>
                      </select>
                      <button
                        type="button"
                        class="btn-subtle btn-sm"
                        disabled={busyKey === "gallery-dl"}
                        onClick={() => {
                          const ch =
                            draft.gallery_dl_update_channel || "stable";
                          void runToolAction(
                            "gallery-dl",
                            `gallery-dl (${ch}) 다운로드/업데이트 중...`,
                            () =>
                              invokeCmd("update_gallery_dl", { channel: ch }),
                          );
                        }}
                      >
                        {e.available
                          ? tf("msg.btn_update_channel", "업데이트 / 채널 전환")
                          : tf("msg.btn_download", "다운로드")}
                      </button>
                    </div>
                  </div>
                );
              }
              if (e.name === "deno") {
                return (
                  <div
                    key={e.name}
                    class="engine-row engine-row-flex"
                    title="YouTube 고화질 추출을 위해 Tools/ 폴더에 deno.exe 배치를 권장합니다"
                  >
                    <strong>deno</strong>
                    <span
                      class={`badge ${e.available ? "badge-st-completed" : "badge-quality"}`}
                    >
                      {e.available ? "OK" : "미설치"}
                    </span>
                    <span
                      class={`eng-ver ${e.available ? "mono" : "deno-warn-text"}`}
                      title={e.path}
                    >
                      {e.version || e.error || "Tools/ deno.exe 없음"}
                      {e.available ? "" : " ⓘ"}
                    </span>
                    <div class="engine-row-controls">
                      <button
                        type="button"
                        class="btn-subtle btn-sm"
                        disabled={busyKey === "deno"}
                        onClick={() =>
                          void runToolAction(
                            "deno",
                            "deno 최신 릴리스 다운로드/업데이트 중...",
                            () => invokeCmd("update_deno"),
                          )
                        }
                      >
                        {e.available
                          ? tf("msg.btn_update", "업데이트")
                          : tf("msg.btn_download", "다운로드")}
                      </button>
                    </div>
                  </div>
                );
              }
              if (e.name === "streamlink") {
                return (
                  <div key={e.name} class="engine-row engine-row-flex">
                    <strong>streamlink</strong>
                    <span
                      class={`badge ${e.available ? "badge-st-completed" : "badge-st-failed"}`}
                    >
                      {e.available ? "OK" : "MISSING"}
                    </span>
                    <span class="eng-ver mono" title={e.path}>
                      {e.version || e.error || e.path}
                    </span>
                    <div class="engine-row-controls">
                      <button
                        type="button"
                        class="btn-subtle btn-sm"
                        disabled={busyKey === "streamlink"}
                        onClick={() =>
                          void runToolAction(
                            "streamlink",
                            "streamlink 포터블 다운로드/업데이트 중... (용량에 따라 시간이 걸릴 수 있음)",
                            () => invokeCmd("update_streamlink"),
                          )
                        }
                      >
                        {e.available
                          ? tf("msg.btn_update", "업데이트")
                          : tf("msg.btn_download", "다운로드")}
                      </button>
                    </div>
                  </div>
                );
              }
              if (e.name === "ffmpeg / ffprobe") {
                return (
                  <div key={e.name} class="engine-row engine-row-flex">
                    <strong>ffmpeg / ffprobe</strong>
                    <span
                      class={`badge ${e.available ? "badge-st-completed" : "badge-st-failed"}`}
                    >
                      {e.available ? "OK" : "MISSING"}
                    </span>
                    <span class="eng-ver mono" title={e.path}>
                      {e.version || e.error || e.path}
                    </span>
                    {!e.available && (
                      <div class="engine-row-controls">
                        <button
                          type="button"
                          class="btn-subtle btn-sm"
                          disabled={busyKey === "ffmpeg"}
                          onClick={() =>
                            void runToolAction(
                              "ffmpeg",
                              "ffmpeg / ffprobe (win64 GPL) 다운로드 및 압축 해제 중... (시간이 걸릴 수 있음)",
                              () => invokeCmd("download_ffmpeg"),
                            )
                          }
                        >
                          다운로드
                        </button>
                      </div>
                    )}
                  </div>
                );
              }
              return (
                <div key={e.name} class="engine-row">
                  <strong>{e.name}</strong>
                  <span
                    class={`badge ${e.available ? "badge-st-completed" : "badge-st-failed"}`}
                  >
                    {e.available ? "OK" : "MISSING"}
                  </span>
                  <span class="eng-ver mono" title={e.path}>
                    {e.version || e.error || e.path}
                  </span>
                </div>
              );
            })
          )}
        </div>
        <div
          class={`feedback-line${engFb.msg ? (engFb.isErr ? " err" : " ok") : ""}`}
          id="engine-feedback"
        >
          {engFb.msg}
        </div>

        <details class="advanced-accordion" id="set-ytdlp-adv-accordion">
          <summary>{tf("tools.ytdlp_adv", "고급 옵션 (yt-dlp 기본값) ▾")}</summary>
          <div class="accordion-body">
            <div class="form-grid">
              <div class="field-row span-2">
                <span class="field-label">
                  {tf("tools.meta_toggles", "메타데이터 · 부가파일 기본 토글")}
                </span>
                <div class="pop-check-grid">
                  <label class="pop-check">
                    <input
                      type="checkbox"
                      checked={draft.default_embed_metadata !== false}
                      onChange={(e) =>
                        patchDraft({
                          default_embed_metadata: e.currentTarget.checked,
                        })
                      }
                    />
                    <span>메타데이터 삽입 (--embed-metadata)</span>
                  </label>
                  <label class="pop-check">
                    <input
                      type="checkbox"
                      checked={Boolean(draft.default_embed_thumbnail)}
                      onChange={(e) =>
                        patchDraft({
                          default_embed_thumbnail: e.currentTarget.checked,
                        })
                      }
                    />
                    <span>썸네일 삽입 (.webm 시 MKV 자동 보호)</span>
                  </label>
                  <label class="pop-check">
                    <input
                      type="checkbox"
                      checked={Boolean(draft.default_embed_chapters)}
                      onChange={(e) =>
                        patchDraft({
                          default_embed_chapters: e.currentTarget.checked,
                        })
                      }
                    />
                    <span>챕터 삽입 (--embed-chapters)</span>
                  </label>
                  <label class="pop-check">
                    <input
                      type="checkbox"
                      checked={Boolean(draft.default_embed_subs)}
                      onChange={(e) =>
                        patchDraft({
                          default_embed_subs: e.currentTarget.checked,
                        })
                      }
                    />
                    <span>자막 삽입 (--embed-subs)</span>
                  </label>
                  <label class="pop-check">
                    <input
                      type="checkbox"
                      checked={Boolean(draft.default_write_info_json)}
                      onChange={(e) =>
                        patchDraft({
                          default_write_info_json: e.currentTarget.checked,
                        })
                      }
                    />
                    <span>info.json 저장 (--write-info-json)</span>
                  </label>
                </div>
              </div>
              <label class="field-row">
                <span class="field-label">자막 언어 패턴 (--sub-langs)</span>
                <input
                  type="text"
                  class="mono"
                  placeholder="ko.*,ja.*,en.*"
                  value={draft.default_sub_langs}
                  onInput={(e) =>
                    patchDraft({ default_sub_langs: e.currentTarget.value })
                  }
                />
              </label>
              <div class="field-row">
                <span class="field-label">
                  <span>{tf("tools.impersonate", "기본 브라우저 위장 (impersonate)")}</span>{" "}
                  <HelpTip
                    tipKey="tip.impersonate"
                    fallback="TLS 지문을 실제 브라우저처럼 위장합니다. (yt-dlp 전용)"
                  />
                </span>
                <select
                  value={impersonateSplit.mode}
                  onChange={(e) => {
                    const mode = e.currentTarget.value;
                    const next = { mode, custom: impersonateSplit.custom };
                    setImpersonateSplit(next);
                    patchDraft({
                      default_impersonate: resolveImpersonate(
                        next.mode,
                        next.custom,
                      ),
                    });
                  }}
                >
                  <option value="">{tf("common.none", "사용 안 함")}</option>
                  <option value="chrome">chrome</option>
                  <option value="edge">edge</option>
                  <option value="safari">safari</option>
                  <option value="custom">직접 입력</option>
                </select>
                {impersonateSplit.mode === "custom" && (
                  <input
                    type="text"
                    class="mono"
                    placeholder="예: chrome-131"
                    style={{ marginTop: "4px" }}
                    value={impersonateSplit.custom}
                    onInput={(e) => {
                      const custom = e.currentTarget.value;
                      setImpersonateSplit({ mode: "custom", custom });
                      patchDraft({
                        default_impersonate: resolveImpersonate(
                          "custom",
                          custom,
                        ),
                      });
                    }}
                  />
                )}
              </div>
              <label class="field-row span-2">
                <span class="field-label">
                  <span>
                    {tf(
                      "tools.pot_args",
                      "PO Token (bgutil) extractor-args (선택)",
                    )}
                  </span>{" "}
                  <HelpTip
                    tipKey="tip.pot_args"
                    fallback="YouTube 봇 차단 우회용 bgutil PO Token 서버 인자입니다."
                  />
                </span>
                <input
                  type="text"
                  class="mono"
                  placeholder="youtubepot-bgutilhttp:base_url=http://127.0.0.1:4416"
                  value={draft.default_pot_provider_args || ""}
                  onInput={(e) =>
                    patchDraft({
                      default_pot_provider_args:
                        e.currentTarget.value.trim() || null,
                    })
                  }
                />
              </label>
            </div>
          </div>
        </details>
      </div>

      <div class="section-box">
        <strong style={{ display: "block", marginBottom: "8px" }}>
          {tf("tools.bin_title", "바이너리 실행 파일 경로")}
        </strong>
        <div class="form-stack">
          {(
            [
              {
                key: "yt_dlp",
                label: tf("tools.bin_ytdlp", "yt-dlp 실행 파일"),
                title: "yt-dlp.exe 선택",
              },
              {
                key: "gallery_dl",
                label: tf("tools.bin_gallerydl", "gallery-dl 실행 파일"),
                title: "gallery-dl 실행 파일 선택",
              },
              {
                key: "ffmpeg",
                label: tf(
                  "tools.bin_ffmpeg",
                  "ffmpeg 실행 파일 (커스텀 빌드 지원)",
                ),
                title: "ffmpeg.exe 선택",
              },
              {
                key: "ffprobe",
                label: tf("tools.bin_ffprobe", "ffprobe 실행 파일"),
                title: "ffprobe.exe 선택",
              },
              {
                key: "streamlink",
                label: tf(
                  "tools.bin_streamlink",
                  "streamlink 실행 파일 (라이브 녹화)",
                ),
                title: "streamlink.exe 선택",
                ph: "예: .\\Tools\\streamlink.exe",
              },
            ] as const
          ).map((item) => (
            <div key={item.key} class="field-row">
              <label class="field-label">{item.label}</label>
              <div class="path-row">
                <input
                  type="text"
                  class="mono"
                  placeholder={"ph" in item ? item.ph : undefined}
                  value={draft.binaries[item.key]}
                  onInput={(e) =>
                    patchBinaries({ [item.key]: e.currentTarget.value })
                  }
                />
                <button
                  type="button"
                  class="btn-subtle btn-sm"
                  onClick={() => void browseExe(item.key, item.title)}
                >
                  {tf("common.browse", "📁 찾아보기")}
                </button>
              </div>
            </div>
          ))}
        </div>
      </div>

      <div class="section-box highlight-box">
        <div class="row-between" style={{ marginBottom: "8px" }}>
          <div class="modal-title-group">
            <strong>
              {tf(
                "tools.rpc_title",
                "🧩 브라우저 익스텐션 연동 (로컬 HTTP RPC)",
              )}
            </strong>{" "}
            <HelpTip
              tipKey="tip.rpc"
              fallback="내 PC 안에서만 실행되는 로컬 제어 서버입니다."
            />
            <span
              class={`badge ${rpc ? (rpc.running ? "badge-st-completed" : "badge-st-failed") : "badge-st-failed"}`}
              id="rpc-status-badge"
            >
              {rpc
                ? rpc.running
                  ? tf("msg.rpc_running", "🟢 실행 중")
                  : tf("msg.rpc_stopped", "🔴 중지됨")
                : "확인 중"}
            </span>
          </div>
          <div class="btn-group">
            <button
              type="button"
              class="btn-subtle btn-sm"
              id="btn-change-rpc-port"
              onClick={() => {
                rpcPortModalOpen.value = true;
              }}
            >
              {tf("tools.rpc_change_port", "포트 변경")}
            </button>
            <button
              type="button"
              class="btn-subtle btn-sm"
              id="btn-rotate-rpc-token"
              disabled={busyKey === "rotate-token"}
              onClick={async () => {
                const ok = confirm(
                  tf(
                    "msg.token_rotate_confirm",
                    "로컬 RPC 인증 토큰을 새로 발급할까요?\n\n토큰을 갱신하면 기존에 연결된 브라우저 익스텐션과 외부 CLI/MCP 클라이언트의 연결이 해제되며, 새 연동 정보로 다시 연결해야 합니다.",
                  ),
                );
                if (!ok) return;
                setBusyKey("rotate-token");
                try {
                  const info = await invokeCmd("rotate_local_rpc_token");
                  setLocalRpcInfo(info);
                  settingsFeedback.value = {
                    msg: tf(
                      "msg.token_rotated",
                      "인증 토큰을 갱신했습니다. [연동 정보 복사]로 브라우저 익스텐션을 다시 연결하세요.",
                    ),
                    isErr: false,
                  };
                } catch (err) {
                  settingsFeedback.value = {
                    msg: `토큰 갱신 실패: ${formatError(err)}`,
                    isErr: true,
                  };
                } finally {
                  setBusyKey(null);
                }
              }}
            >
              {tf("tools.rpc_rotate_token", "토큰 갱신")}
            </button>
            <button
              type="button"
              class="btn-primary btn-sm"
              id="btn-copy-rpc-pairing"
              onClick={async () => {
                try {
                  const info = await invokeCmd("get_local_rpc_info");
                  await navigator.clipboard.writeText(
                    JSON.stringify({ url: info.base_url, token: info.token }),
                  );
                  settingsFeedback.value = {
                    msg: tf(
                      "msg.pairing_copied",
                      "익스텐션 연동 정보(JSON)를 클립보드에 복사했습니다.",
                    ),
                    isErr: false,
                  };
                } catch (err) {
                  settingsFeedback.value = {
                    msg: `복사 실패: ${formatError(err)}`,
                    isErr: true,
                  };
                }
              }}
            >
              {tf("tools.rpc_copy_pairing", "연동 정보 복사")}
            </button>
          </div>
        </div>
        <div class="form-grid">
          <div class="field-row">
            <span class="field-label">
              {tf("tools.rpc_url", "로컬 RPC 주소")}
            </span>
            <div class="path-display mono" id="rpc-live-url">
              {rpc?.base_url || "http://127.0.0.1:18765"}
            </div>
          </div>
          <div class="field-row">
            <span class="field-label">{tf("tools.rpc_port", "고정 포트")}</span>
            <div class="path-display mono" id="rpc-port-display">
              {String(rpc?.port || rpc?.configured_port || 18765)}
            </div>
          </div>
          <div class="field-row span-2">
            <span class="field-label">
              {tf(
                "tools.rpc_token",
                "인증 토큰 (Bearer · 원문은 복사 버튼으로 전달)",
              )}
            </span>
            <div class="path-display mono" id="rpc-masked-token">
              {rpc?.masked_token || "-"}
            </div>
          </div>
        </div>
        <div class="meta-dim" style={{ marginTop: "6px" }}>
          {tf(
            "tools.rpc_ext_hint",
            "Chrome/Edge: about://extensions에서 개발자 모드 → browser-extension/chromium 폴더 로드 · Firefox: about:addons → ⚙ → 파일에서 부가 기능 설치... → browser-extension/firefox/*.xpi 선택 후 익스텐션 설정(⚙)에서 [연동 정보 붙여넣기]로 연결하세요.",
          )}
        </div>
      </div>

      <div class="section-box" style={{ marginBottom: 0 }}>
        <div class="row-between">
          <div>
            <strong>
              {tf(
                "tools.schema_title",
                "프로토콜 스키마 내보내기 (개발·자동화용)",
              )}
            </strong>
            <div class="meta-dim">
              {tf(
                "tools.schema_desc",
                "외부 CLI / MCP / Python 연동 시 참조하는 JSON Schema(app_data/protocol_schema.json)를 갱신합니다. 일반 GUI 다운로드에서는 사용하지 않아도 됩니다.",
              )}
            </div>
          </div>
          <button
            type="button"
            class="btn-subtle btn-sm"
            id="btn-export-schema"
            onClick={async () => {
              try {
                const path = await invokeCmd("export_protocol_schema");
                settingsFeedback.value = {
                  msg: `내보내기 완료: ${path}`,
                  isErr: false,
                };
              } catch (err) {
                settingsFeedback.value = {
                  msg: `내보내기 실패: ${formatError(err)}`,
                  isErr: true,
                };
              }
            }}
          >
            {tf("tools.schema_btn", "protocol_schema.json 내보내기")}
          </button>
        </div>
      </div>
    </div>
  );
}
