import { useEffect, useState } from "preact/hooks";
import { populateLanguageSelector, tf } from "../i18n";
import { invokeCmd } from "../ipc";
import {
  appPaths,
  ensureAppPaths,
  globalDefaults,
  globalSettingsFormDirty,
  globalSettingsSnapshot,
  loadLocalRpcInfo,
  localRpcInfo,
  profileFormDirty,
  rpcPortModalOpen,
  setEngineStatuses,
  setGlobalDefaults,
  setGlobalSettingsDirty,
  setGlobalSettingsSnapshot,
  setLocalRpcInfo,
  setProfileSnapshot,
  setSettingsTab,
  settingsDirty,
  settingsFeedback,
  settingsModalOpen,
  settingsTab,
  type SettingsTabId,
  tryCloseSettingsModal,
} from "../state";
import type {
  BinaryPaths,
  FilenamePolicy,
  GlobalDefaults,
} from "../types/protocol";
import { formatError } from "../utils";
import { CookiesTab } from "./settings/CookiesTab";
import { GeneralTab } from "./settings/GeneralTab";
import { PostProcessTab } from "./settings/PostProcessTab";
import { ProfilesTab } from "./settings/ProfilesTab";
import { ToolsTab } from "./settings/ToolsTab";

function cloneDefaults(src: GlobalDefaults): GlobalDefaults {
  return {
    ...src,
    default_sleep_interval_sec: [...src.default_sleep_interval_sec],
    default_custom_ffmpeg_args: [...(src.default_custom_ffmpeg_args || [])],
    filename_policy: {
      ...(src.filename_policy || {
        folder_template: "{site}/{playlist_or_uploader}",
        filename_template: "{date}_{title}_[{id}]",
        max_title_length: 120,
        emoji_policy: "keep",
        forbidden_char_policy: "fullwidth",
        conflict_policy: "skip",
        filename_suffix: src.default_filename_suffix || "",
        split_media_folders: true,
      }),
    },
    binaries: { ...src.binaries },
  };
}

function RpcPortModal() {
  const open = rpcPortModalOpen.value;
  const [portText, setPortText] = useState("18765");
  const [busy, setBusy] = useState(false);
  const [feedback, setFeedback] = useState("");

  useEffect(() => {
    if (!open) return;
    const rpc = localRpcInfo.peek();
    const cur =
      rpc?.port ||
      rpc?.configured_port ||
      globalDefaults.peek()?.local_rpc_port ||
      18765;
    setPortText(String(cur));
    setFeedback("");
  }, [open]);

  if (!open) return null;

  const onConfirm = async (): Promise<void> => {
    const port = Number(portText);
    if (!Number.isInteger(port) || port < 1024 || port > 65535) {
      setFeedback(
        tf("msg.port_invalid", "포트 번호는 1024~65535 사이여야 합니다."),
      );
      return;
    }
    setBusy(true);
    try {
      const info = await invokeCmd("change_local_rpc_port", { port });
      setLocalRpcInfo(info);
      const curDefaults = globalDefaults.peek();
      if (curDefaults) {
        setGlobalDefaults({ ...curDefaults, local_rpc_port: port });
      }
      rpcPortModalOpen.value = false;
      settingsFeedback.value = {
        msg: tf(
          "msg.port_changed",
          `로컬 RPC 포트를 ${info.port || port}(으)로 변경했습니다. [연동 정보 복사]로 브라우저 익스텐션을 재연동하세요.`,
          { port: info.port || port },
        ),
        isErr: false,
      };
    } catch (err) {
      setFeedback(`포트 변경 실패: ${formatError(err)}`);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div
      class="modal-backdrop"
      id="modal-rpc-port"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) rpcPortModalOpen.value = false;
      }}
    >
      <div class="modal-dialog modal-md">
        <div class="modal-header">
          <h2>{tf("port.title", "로컬 RPC 포트 변경")}</h2>
          <button
            type="button"
            class="modal-close"
            onClick={() => {
              rpcPortModalOpen.value = false;
            }}
          >
            ✕
          </button>
        </div>
        <div class="modal-body">
          <label class="field-row" style={{ marginBottom: "10px" }}>
            <span class="field-label">
              {tf("port.label", "새 포트 번호 (1024~65535)")}
            </span>
            <input
              type="number"
              id="rpc-port-input"
              min={1024}
              max={65535}
              class="mono"
              value={portText}
              onInput={(e) => setPortText(e.currentTarget.value)}
            />
          </label>
          <div class="sched-info-box">
            {tf(
              "port.warning",
              "포트를 변경하면 기존에 연결된 브라우저 익스텐션과 외부 CLI/MCP 클라이언트의 연결이 해제됩니다. 변경 후 [연동 정보 복사]로 재연동해야 합니다.",
            )}
          </div>
          <div class={`feedback-line${feedback ? " err" : ""}`}>
            {feedback}
          </div>
        </div>
        <div class="modal-footer">
          <button
            type="button"
            class="btn-subtle"
            onClick={() => {
              rpcPortModalOpen.value = false;
            }}
          >
            {tf("common.cancel", "취소")}
          </button>
          <button
            type="button"
            class="btn-primary"
            id="btn-confirm-rpc-port"
            disabled={busy}
            onClick={() => void onConfirm()}
          >
            {tf("port.confirm", "포트 변경 및 적용")}
          </button>
        </div>
      </div>
    </div>
  );
}

const TABS: { id: SettingsTabId; key: string; fallback: string }[] = [
  { id: "general", key: "settings.tab.general", fallback: "기본" },
  { id: "post", key: "settings.tab.post", fallback: "후처리" },
  { id: "tools", key: "settings.tab.tools", fallback: "Tools" },
  { id: "profiles", key: "settings.tab.profiles", fallback: "프로파일" },
  { id: "cookies", key: "settings.tab.cookies", fallback: "쿠키" },
];

export function SettingsModal() {
  const open = settingsModalOpen.value;
  const activeTab = settingsTab.value;
  const dirty = settingsDirty.value;
  const fb = settingsFeedback.value;
  const paths = appPaths.value;
  const [draft, setDraft] = useState<GlobalDefaults | null>(null);

  const loadGlobalDraft = async (): Promise<void> => {
    await ensureAppPaths();
    const g = await invokeCmd("get_global_defaults");
    const cloned = cloneDefaults(g);
    setGlobalDefaults(g);
    setDraft(cloned);
    setGlobalSettingsSnapshot(JSON.stringify(cloned));
    setGlobalSettingsDirty(false);
    settingsFeedback.value = { msg: "", isErr: false };
    await populateLanguageSelector();
    await loadLocalRpcInfo();
  };

  useEffect(() => {
    if (!open) return;
    setProfileSnapshot(null);
    void loadGlobalDraft();
  }, [open]);

  const patchDraft = (patch: Partial<GlobalDefaults>): void => {
    setDraft((prev) => {
      if (!prev) return prev;
      const next = { ...prev, ...patch };
      const snap = globalSettingsSnapshot.peek();
      setGlobalSettingsDirty(snap != null && JSON.stringify(next) !== snap);
      return next;
    });
  };

  const patchPolicy = (patch: Partial<FilenamePolicy>): void => {
    setDraft((prev) => {
      if (!prev) return prev;
      const next: GlobalDefaults = {
        ...prev,
        filename_policy: { ...prev.filename_policy, ...patch },
      };
      const snap = globalSettingsSnapshot.peek();
      setGlobalSettingsDirty(snap != null && JSON.stringify(next) !== snap);
      return next;
    });
  };

  const patchBinaries = (patch: Partial<BinaryPaths>): void => {
    setDraft((prev) => {
      if (!prev) return prev;
      const next: GlobalDefaults = {
        ...prev,
        binaries: { ...prev.binaries, ...patch },
      };
      const snap = globalSettingsSnapshot.peek();
      setGlobalSettingsDirty(snap != null && JSON.stringify(next) !== snap);
      return next;
    });
  };

  const syncSavedBinaries = (fresh: GlobalDefaults): void => {
    setDraft((prev) => {
      if (!prev) return prev;
      const next = { ...prev, binaries: { ...fresh.binaries } };
      setGlobalSettingsSnapshot(JSON.stringify(next));
      setGlobalSettingsDirty(false);
      return next;
    });
  };

  const onSwitchTab = async (nextTab: SettingsTabId): Promise<void> => {
    if (nextTab === activeTab) return;
    const globalTabs: SettingsTabId[] = ["general", "post", "tools"];
    const leavingGlobal =
      globalTabs.includes(activeTab) && !globalTabs.includes(nextTab);
    const leavingProfiles = activeTab === "profiles" && nextTab !== "profiles";
    if (leavingGlobal && globalSettingsFormDirty.peek()) {
      if (
        !confirm(
          "전역 설정에 저장하지 않은 변경사항이 있습니다.\n저장하지 않고 다른 탭으로 이동할까요?",
        )
      ) {
        return;
      }
      await loadGlobalDraft();
    } else if (leavingProfiles && profileFormDirty.peek()) {
      if (
        !confirm(
          "편집 중인 프로파일에 저장하지 않은 변경사항이 있습니다.\n저장하지 않고 다른 탭으로 이동할까요?",
        )
      ) {
        return;
      }
      setProfileSnapshot(null);
    }
    setSettingsTab(nextTab);
  };

  const onSave = async (): Promise<void> => {
    if (!draft) return;
    try {
      const prev = await invokeCmd("get_global_defaults");
      const next: GlobalDefaults = {
        ...cloneDefaults(draft),
        schema_version: 1,
        default_custom_ffmpeg_args: [],
        default_audio_format: "best",
        default_custom_format_expr: prev.default_custom_format_expr ?? null,
        default_cookie_profile_id: prev.default_cookie_profile_id ?? null,
        local_rpc_port: prev.local_rpc_port || 18765,
      };
      const saved = await invokeCmd("update_global_defaults", { next });
      const cloned = cloneDefaults(saved);
      setGlobalDefaults(saved);
      setDraft(cloned);
      setGlobalSettingsSnapshot(JSON.stringify(cloned));
      setGlobalSettingsDirty(false);
      settingsFeedback.value = {
        msg: tf("msg.settings_saved", "전역 설정을 저장했습니다."),
        isErr: false,
      };
      await loadLocalRpcInfo();
      const engines = await invokeCmd("check_engines").catch(() => null);
      if (engines) {
        setEngineStatuses(engines);
      }
    } catch (err) {
      settingsFeedback.value = {
        msg: `저장 실패: ${formatError(err)}`,
        isErr: true,
      };
    }
  };

  const showGlobalSave =
    activeTab === "general" || activeTab === "post" || activeTab === "tools";

  return (
    <>
      {open && (
        <div
          class="modal-backdrop"
          id="modal-settings"
          data-lock-backdrop="true"
        >
          <div class="modal-dialog modal-xl settings-dialog-fixed">
            <div class="modal-header">
              <div class="modal-title-group">
                <h2>{tf("settings.title", "⚙ 전역 설정")}</h2>
                <span
                  class="badge version-badge mono"
                  id="settings-version-badge"
                >
                  {paths?.app_version ? `v${paths.app_version}` : "v0.7.2"}
                </span>
                {dirty && (
                  <span class="badge badge-dirty" id="settings-dirty-badge">
                    {tf("settings.unsaved", "● 저장 안 됨")}
                  </span>
                )}
              </div>
              <button
                type="button"
                class="modal-close"
                onClick={tryCloseSettingsModal}
              >
                ✕
              </button>
            </div>

            <div class="settings-tabs" id="settings-tabs" role="tablist">
              {TABS.map((tab) => (
                <button
                  key={tab.id}
                  type="button"
                  role="tab"
                  class={`settings-tab${activeTab === tab.id ? " active" : ""}`}
                  onClick={() => void onSwitchTab(tab.id)}
                >
                  {tf(tab.key, tab.fallback)}
                </button>
              ))}
            </div>

            <div
              class={`modal-body${activeTab === "profiles" ? " modal-body-profiles" : ""}`}
            >
              {draft && activeTab === "general" && (
                <GeneralTab
                  draft={draft}
                  patchDraft={patchDraft}
                  patchPolicy={patchPolicy}
                />
              )}
              {draft && activeTab === "post" && (
                <PostProcessTab draft={draft} patchDraft={patchDraft} />
              )}
              {draft && activeTab === "tools" && (
                <ToolsTab
                  draft={draft}
                  patchDraft={patchDraft}
                  patchBinaries={patchBinaries}
                  syncSavedBinaries={syncSavedBinaries}
                />
              )}
              {activeTab === "profiles" && <ProfilesTab />}
              {draft && activeTab === "cookies" && (
                <CookiesTab draft={draft} patchDraft={patchDraft} />
              )}
            </div>

            <div class="modal-footer row-between">
              <div
                class={`feedback-line${fb.msg ? (fb.isErr ? " err" : " ok") : ""}`}
                id="settings-feedback"
                style={{ marginTop: 0 }}
              >
                {fb.msg}
              </div>
              <div class="btn-group">
                <button
                  type="button"
                  class="btn-subtle"
                  onClick={tryCloseSettingsModal}
                >
                  {tf("settings.close", "닫기")}
                </button>
                {showGlobalSave && (
                  <button
                    type="button"
                    class="btn-primary"
                    id="btn-save-settings"
                    onClick={() => void onSave()}
                  >
                    {tf("settings.save", "설정 저장")}
                  </button>
                )}
              </div>
            </div>
          </div>
        </div>
      )}
      <RpcPortModal />
    </>
  );
}
