import { useEffect, useRef, useState } from "preact/hooks";
import { tf } from "../../i18n";
import { invokeCmd } from "../../ipc";
import {
  appPaths,
  cookieProfiles,
  ensureAppPaths,
  globalDefaults,
  profileFeedback,
  profileFormDirty,
  resolvedGlobalCookie,
  selectedProfileId,
  setGlobalDefaults,
  setProfileDirty,
  setProfileSnapshot,
  setSelectedProfileId,
  setSiteProfiles,
  siteProfiles,
  upsertLocalSiteProfile,
} from "../../state";
import type {
  CookieProfileSummary,
  CookieSource,
  FilenamePolicy,
  SiteProfile,
} from "../../types/protocol";
import { PROTOCOL_VERSION } from "../../types/protocol";
import {
  cookieStatusBadgeClass,
  FILENAME_PRESETS,
  fmtCookieExpiry,
  FOLDER_PRESETS,
  formatError,
  formatShellArgs,
  insertTokenAtCursor,
  isConflictPolicy,
  isEmojiPolicy,
  isForbiddenCharPolicy,
  isRecord,
  parseAudioQuality,
  parseCookieSource,
  parseEngineKind,
  parseFfmpegPreset,
  parsePreferredCodec,
  parseQualityPreset,
  parseShellArgs,
  presetValueOf,
  renderPolicyPreviewLines,
  resolveImpersonate,
  splitImpersonate,
} from "../../utils";

const FOLDER_TOKENS = [
  "{site}",
  "{uploader}",
  "{subcategory}",
  "{playlist}",
  "{playlist_or_uploader}",
];

const FILE_TOKENS = [
  "{site}",
  "{uploader}",
  "{title}",
  "{id}",
  "{date}",
  "{num}",
  "{ext}",
];

function effectiveCookieSourceOf(profile: SiteProfile): CookieSource {
  const src = profile.network.cookie_source;
  if (src === "inherit_global" || src === "custom" || src === "none") return src;
  return profile.network.cookie_profile_id ? "custom" : "inherit_global";
}

function normalizeProfilePolicy(p: SiteProfile): FilenamePolicy {
  const defaultsFp = globalDefaults.peek()?.filename_policy;
  return (
    p.output.filename_policy || {
      folder_template:
        p.output.subfolder ||
        defaultsFp?.folder_template ||
        "{site}/{uploader}",
      filename_template:
        p.output.filename_template ||
        defaultsFp?.filename_template ||
        "{date}_{title}_[{id}]",
      max_title_length: defaultsFp?.max_title_length || 120,
      emoji_policy: defaultsFp?.emoji_policy || "keep",
      forbidden_char_policy: defaultsFp?.forbidden_char_policy || "fullwidth",
      conflict_policy: defaultsFp?.conflict_policy || "skip",
      filename_suffix: p.output.filename_suffix || "",
      split_media_folders: defaultsFp?.split_media_folders !== false,
    }
  );
}

function blankSiteProfile(): SiteProfile {
  return {
    schema_version: 1,
    id: "custom_site",
    name: "Custom Site",
    description: null,
    enabled: true,
    match_patterns: ["^https?://example\\.com/.*"],
    routing: { default_engine: "yt-dlp", overrides: [] },
    engine_options: {
      yt_dlp: {
        format: "",
        quality_preset: "inherit",
        preferred_codec: null,
        audio_format: "best",
        custom_format_expr: null,
        extractor_args: "",
        force_generic: false,
        unsupported_site_mode: false,
        custom_referer: null,
        live_from_start: false,
        embed_metadata: null,
        embed_thumbnail: null,
        embed_chapters: null,
        embed_subs: null,
        sub_langs: null,
        write_info_json: null,
        impersonate: null,
        pot_provider_args: null,
        extra_args: [],
      },
      gallery_dl: {
        extractor: "",
        options: {},
        use_generic_prefix: false,
        use_embedded_ytdl: false,
      },
      custom_cli: { command: "", args: [] },
      streamlink: { extra_args: [] },
    },
    network: {
      cookie_source: "inherit_global",
      cookie_profile_id: null,
      max_concurrency: 1,
      sleep_interval_sec: [1, 3],
      proxy: null,
    },
    output: {
      subfolder: "Custom",
      filename_template: "{date}_{id}_{num}.{ext}",
      filename_suffix: "",
      use_archive: true,
    },
    post_process: { ffmpeg_preset: "none", custom_ffmpeg_args: [] },
  };
}

function triBoolVal(v: boolean | null | undefined): string {
  if (v === true) return "true";
  if (v === false) return "false";
  return "";
}

function parseTriBool(v: string): boolean | null {
  if (v === "true") return true;
  if (v === "false") return false;
  return null;
}

export function ProfilesTab() {
  const profiles = siteProfiles.value;
  const activeId = selectedProfileId.value;
  const globalCid = resolvedGlobalCookie.value;
  const cookies = cookieProfiles.value;
  const paths = appPaths.value;
  const fb = profileFeedback.value;

  const [draft, setDraft] = useState<SiteProfile | null>(null);
  const [rawJson, setRawJson] = useState("");
  const [extraArgsText, setExtraArgsText] = useState("");
  const [customArgsText, setCustomArgsText] = useState("");
  const [patternsText, setPatternsText] = useState("");
  const [sleepReqMin, setSleepReqMin] = useState("");
  const [sleepReqMax, setSleepReqMax] = useState("");
  const [domainFilter, setDomainFilter] = useState(true);
  const [testUrl, setTestUrl] = useState("");
  const [testOutput, setTestOutput] = useState<string | null>(null);
  const [cookieSummary, setCookieSummary] =
    useState<CookieProfileSummary | null>(null);
  const [impSplit, setImpSplit] = useState<{ mode: string; custom: string }>({
    mode: "",
    custom: "",
  });

  const folderRef = useRef<HTMLInputElement>(null);
  const fileRef = useRef<HTMLInputElement>(null);
  const advDetailsRef = useRef<HTMLDetailsElement>(null);

  const loadIntoEditor = (p: SiteProfile, markDirty = false): void => {
    const clone: SiteProfile = JSON.parse(JSON.stringify(p)) as SiteProfile;
    const cookieSource = effectiveCookieSourceOf(clone);
    clone.network.cookie_source = cookieSource;
    const engine = clone.routing.default_engine;
    const extras =
      engine === "streamlink"
        ? clone.engine_options.streamlink.extra_args || []
        : clone.engine_options.yt_dlp.extra_args || [];

    setSelectedProfileId(clone.id);
    setDraft(clone);
    setRawJson(JSON.stringify(clone, null, 2));
    setExtraArgsText(formatShellArgs(extras));
    setCustomArgsText(formatShellArgs(clone.engine_options.custom_cli.args || []));
    setPatternsText((clone.match_patterns || []).join("\n"));
    setSleepReqMin(
      clone.network.sleep_request_sec?.[0] != null
        ? String(clone.network.sleep_request_sec[0])
        : "",
    );
    setSleepReqMax(
      clone.network.sleep_request_sec?.[1] != null
        ? String(clone.network.sleep_request_sec[1])
        : "",
    );
    setImpSplit(splitImpersonate(clone.engine_options.yt_dlp.impersonate, true));
    setTestOutput(null);
    if (engine !== "yt-dlp" && advDetailsRef.current) {
      advDetailsRef.current.open = false;
    }
    if (markDirty) {
      setProfileSnapshot("");
      setProfileDirty(true);
    } else {
      setProfileSnapshot(JSON.stringify(clone));
      setProfileDirty(false);
    }
    profileFeedback.value = { msg: "", isErr: false };
  };

  const refreshProfilesFromDisk = async (
    targetId?: string | null,
  ): Promise<void> => {
    await ensureAppPaths();
    const [freshDefaults, freshProfiles, freshCookies] = await Promise.all([
      invokeCmd("get_global_defaults").catch(() => globalDefaults.peek()),
      invokeCmd("list_site_profiles"),
      invokeCmd("list_cookie_profiles").catch(() => cookieProfiles.peek()),
    ]);
    if (freshDefaults) setGlobalDefaults(freshDefaults);
    setSiteProfiles(freshProfiles);
    cookieProfiles.value = freshCookies;
    if (!freshProfiles.length) {
      setDraft(null);
      return;
    }
    const pickId = targetId ?? selectedProfileId.peek();
    const found =
      (pickId && freshProfiles.find((x) => x.id === pickId)) ||
      freshProfiles[0];
    loadIntoEditor(found, false);
  };

  useEffect(() => {
    void refreshProfilesFromDisk();
  }, []);

  const updateDraft = (updater: (prev: SiteProfile) => SiteProfile): void => {
    setDraft((prev) => {
      if (!prev) return prev;
      const next = updater(prev);
      setRawJson(JSON.stringify(next, null, 2));
      setProfileDirty(true);
      return next;
    });
  };

  const updatePolicy = (patch: Partial<FilenamePolicy>): void => {
    updateDraft((prev) => {
      const curFp = normalizeProfilePolicy(prev);
      return {
        ...prev,
        output: {
          ...prev.output,
          filename_policy: { ...curFp, ...patch },
        },
      };
    });
  };

  // Re-fetch inline cookie status whenever profile, cookie source, or global cookie changes
  const draftCookieSrc = draft ? effectiveCookieSourceOf(draft) : "inherit_global";
  const draftCustomCookieId = (draft?.network.cookie_profile_id || "").trim();
  const effectiveCid =
    draftCookieSrc === "inherit_global"
      ? globalCid
      : draftCookieSrc === "custom"
        ? draftCustomCookieId
        : "";

  useEffect(() => {
    if (!draft || !effectiveCid) {
      setCookieSummary(null);
      return;
    }
    let cancelled = false;
    invokeCmd("get_profile_cookie_summary", {
      profileId: draft.id.trim(),
      cookieProfileId: effectiveCid,
    })
      .then((sum) => {
        if (!cancelled) setCookieSummary(sum);
      })
      .catch(() => {
        if (cancelled) return;
        setCookieSummary(
          cookieProfiles.peek().find((c) => c.id === effectiveCid) || null,
        );
      });
    return () => {
      cancelled = true;
    };
  }, [draft?.id, draftCookieSrc, effectiveCid, cookies.length]);

  const onSelectProfile = (id: string): void => {
    if (activeId && id !== activeId && profileFormDirty.peek()) {
      if (
        !confirm(
          "현재 프로파일에 저장하지 않은 변경사항이 있습니다.\n저장하지 않고 다른 프로파일을 선택할까요?",
        )
      ) {
        return;
      }
    }
    const found = profiles.find((x) => x.id === id);
    if (found) loadIntoEditor(found, false);
  };

  const onSave = async (): Promise<void> => {
    try {
      const parsed: unknown = JSON.parse(rawJson);
      if (!isRecord(parsed) || typeof parsed.id !== "string") {
        throw new Error("유효한 프로파일 JSON 객체가 아닙니다.");
      }
      const saved = await invokeCmd("upsert_site_profile", {
        profile: parsed as unknown as SiteProfile,
      });
      await refreshProfilesFromDisk(saved.id);
      await ensureAppPaths();
      const sitesDir = appPaths.peek()?.sites_dir;
      const fullPath = sitesDir
        ? `${sitesDir}\\${saved.id}\\profile.json`
        : `sites/${saved.id}/profile.json`;
      profileFeedback.value = { msg: `저장 완료: ${fullPath}`, isErr: false };
    } catch (err) {
      profileFeedback.value = {
        msg: `저장 실패: ${formatError(err)}`,
        isErr: true,
      };
    }
  };

  const onImportCookie = async (): Promise<void> => {
    if (!draft) return;
    const profileId = draft.id.trim();
    if (!profileId) {
      profileFeedback.value = {
        msg: "먼저 프로파일 ID를 입력하세요.",
        isErr: true,
      };
      return;
    }
    try {
      const picked = await invokeCmd("pick_file_dialog", {
        title: `${profileId} 전용 cookies.txt 선택`,
        filterName: "쿠키 파일 (*.txt)",
        filterPattern: "*.txt",
      });
      if (!picked) return;
      await invokeCmd("upsert_site_profile", { profile: draft });
      const res = await invokeCmd("import_profile_cookie", {
        req: {
          v: PROTOCOL_VERSION,
          profile_id: profileId,
          file_path: picked,
          filter_by_profile_domains: domainFilter,
        },
      });
      await refreshProfilesFromDisk(res.profile.id);
      const filterNote = domainFilter
        ? ` (${res.original_cookie_count}개 중 ${res.cookie_summary.cookie_count}개 추출)`
        : ` (${res.cookie_summary.cookie_count}개 전체 저장)`;
      profileFeedback.value = {
        msg: `쿠키 연결 완료: ${res.cookie_summary.id} [${res.cookie_summary.status}]${filterNote}`,
        isErr: false,
      };
    } catch (err) {
      profileFeedback.value = {
        msg: `쿠키 불러오기 실패: ${formatError(err)}`,
        isErr: true,
      };
    }
  };

  const onUnlinkCookie = async (): Promise<void> => {
    if (!draft) return;
    const updated: SiteProfile = {
      ...draft,
      network: {
        ...draft.network,
        cookie_source: "inherit_global",
        cookie_profile_id: null,
      },
    };
    setDraft(updated);
    setRawJson(JSON.stringify(updated, null, 2));
    try {
      if (updated.id.trim()) {
        await invokeCmd("upsert_site_profile", { profile: updated });
        await refreshProfilesFromDisk(updated.id);
      }
      profileFeedback.value = {
        msg: "개별 쿠키 연결을 해제하고 전역 쿠키 상속으로 되돌렸습니다.",
        isErr: false,
      };
    } catch (err) {
      profileFeedback.value = {
        msg: `연결 해제 저장 실패: ${formatError(err)}`,
        isErr: true,
      };
    }
  };

  const onTestCustomCli = async (): Promise<void> => {
    if (!draft) return;
    const command = draft.engine_options.custom_cli.command.trim();
    const args = parseShellArgs(customArgsText);
    const url = testUrl.trim();
    if (!command) {
      profileFeedback.value = {
        msg: "실행 명령(command)을 먼저 입력하세요.",
        isErr: true,
      };
      return;
    }
    if (!url) {
      profileFeedback.value = {
        msg: "테스트할 URL을 입력하세요.",
        isErr: true,
      };
      return;
    }
    setTestOutput("추출기 실행 중 (다운로드 없이 미리보기)...");
    profileFeedback.value = { msg: "", isErr: false };
    try {
      const res = await invokeCmd("test_custom_cli_extractor", {
        req: {
          v: PROTOCOL_VERSION,
          command,
          args,
          url,
          cookie_profile_id: draft.network.cookie_profile_id || null,
          options: {},
        },
      });
      const lines = [
        `제목(title):     ${res.title || "(없음)"}`,
        `업로더(uploader): ${res.uploader || "(없음)"}`,
        `추출 항목 수:     ${res.item_count}개`,
        `첫 항목 URL:      ${res.first_item_url || "(항목 없음)"}`,
      ];
      if (res.first_item_filename) {
        lines.push(`첫 항목 파일명:   ${res.first_item_filename}`);
      }
      setTestOutput(lines.join("\n"));
      profileFeedback.value = {
        msg: `추출 테스트 성공 (${res.item_count}개 항목 감지)`,
        isErr: false,
      };
    } catch (err) {
      setTestOutput(`테스트 실패:\n${formatError(err)}`);
      profileFeedback.value = {
        msg: `추출 테스트 실패: ${formatError(err)}`,
        isErr: true,
      };
    }
  };

  const applySleepRequest = (minStr: string, maxStr: string): void => {
    const a = minStr.trim();
    const b = maxStr.trim();
    let sleepReq: [number, number] | null = null;
    if (a || b) {
      const na = Number(a || b) || 0;
      const nb = Number(b || a) || 0;
      if (na > 0 || nb > 0) sleepReq = [Math.min(na, nb), Math.max(na, nb)];
    }
    updateDraft((prev) => ({
      ...prev,
      network: { ...prev.network, sleep_request_sec: sleepReq },
    }));
  };

  const engine = draft?.routing.default_engine || "yt-dlp";
  const isYtDlp = engine === "yt-dlp";
  const inheritFilename = draft?.output.inherit_filename_policy !== false;
  const pfPolicy = draft ? normalizeProfilePolicy(draft) : null;
  const cookieIds = cookies.map((c) => c.id);

  return (
    <div class="settings-tab-panel" id="settings-tab-profiles">
      <div class="tab-action-bar">
        <div class="path-display mono" id="profiles-dir-path">
          {paths?.sites_dir || "-"}
        </div>
        <div class="btn-group">
          <button
            type="button"
            class="btn-subtle btn-sm"
            onClick={async () => {
              await ensureAppPaths();
              const dir = appPaths.peek()?.sites_dir;
              if (dir) {
                await invokeCmd("open_path_in_explorer", { path: dir }).catch(
                  (err) => alert(formatError(err)),
                );
              }
            }}
          >
            📂 프로파일 폴더
          </button>
          <button
            type="button"
            class="btn-subtle btn-sm"
            onClick={async () => {
              await invokeCmd("reload_site_profiles");
              await refreshProfilesFromDisk();
              profileFeedback.value = {
                msg: "디스크에서 다시 불러왔습니다.",
                isErr: false,
              };
            }}
          >
            새로고침
          </button>
          <button
            type="button"
            class="btn-subtle btn-sm"
            onClick={async () => {
              await invokeCmd("ensure_default_site_profiles");
              await refreshProfilesFromDisk();
              profileFeedback.value = {
                msg: "기본 샘플 프로파일을 복원했습니다.",
                isErr: false,
              };
            }}
          >
            기본 샘플 복원
          </button>
          <button
            type="button"
            class="btn-subtle btn-sm"
            onClick={() => {
              const blank = blankSiteProfile();
              upsertLocalSiteProfile(blank);
              loadIntoEditor(blank, true);
            }}
          >
            + 새 프로파일
          </button>
        </div>
      </div>

      <div class="profile-split">
        <div class="profile-list-col" id="profiles-list">
          {profiles.length === 0 ? (
            <div class="meta-dim">프로파일 없음</div>
          ) : (
            profiles.map((p) => {
              const src = effectiveCookieSourceOf(p);
              return (
                <div
                  key={p.id}
                  class={`pf-item${p.id === activeId ? " active" : ""}`}
                  onClick={() => onSelectProfile(p.id)}
                >
                  <div class="row-between" style={{ gap: "4px" }}>
                    <strong
                      style={{
                        overflow: "hidden",
                        textOverflow: "ellipsis",
                        whiteSpace: "nowrap",
                      }}
                    >
                      {p.name}
                    </strong>
                    {src === "custom" && p.network.cookie_profile_id ? (
                      <span
                        class="badge badge-cookie-custom"
                        style={{ fontSize: "10px" }}
                      >
                        🎯 개별
                      </span>
                    ) : src === "inherit_global" && globalCid ? (
                      <span
                        class="badge badge-cookie-global"
                        style={{ fontSize: "10px" }}
                      >
                        🌐 전역
                      </span>
                    ) : null}
                  </div>
                  <span class="meta-dim mono">
                    {p.id} · {p.routing.default_engine}
                  </span>
                </div>
              );
            })
          )}
        </div>

        <div class="profile-editor-col">
          {draft && (
            <>
              <div class="row-between" style={{ marginBottom: "8px" }}>
                <strong id="profile-editor-title">편집: {draft.name}</strong>
                <div class="btn-group">
                  <button
                    type="button"
                    class="btn-subtle btn-sm"
                    onClick={() => {
                      try {
                        const parsed: unknown = JSON.parse(rawJson);
                        if (!isRecord(parsed) || typeof parsed.id !== "string") {
                          return;
                        }
                        const copy = parsed as unknown as SiteProfile;
                        copy.id = `${copy.id}_copy`;
                        copy.name = `${copy.name} (복사본)`;
                        upsertLocalSiteProfile(copy);
                        loadIntoEditor(copy, true);
                      } catch {
                        // Ignore invalid JSON
                      }
                    }}
                  >
                    복제
                  </button>
                  <button
                    type="button"
                    class="btn-danger btn-sm"
                    onClick={async () => {
                      const id = draft.id.trim();
                      if (!id || !confirm(`프로파일 '${id}'를 삭제할까요?`)) {
                        return;
                      }
                      try {
                        await invokeCmd("delete_site_profile", { id });
                        setSelectedProfileId(null);
                        await refreshProfilesFromDisk(null);
                        profileFeedback.value = {
                          msg: `삭제됨: ${id}`,
                          isErr: false,
                        };
                      } catch (err) {
                        profileFeedback.value = {
                          msg: `삭제 실패: ${formatError(err)}`,
                          isErr: true,
                        };
                      }
                    }}
                  >
                    삭제
                  </button>
                  <button
                    type="button"
                    class="btn-primary btn-sm"
                    id="btn-save-profile"
                    onClick={() => void onSave()}
                  >
                    저장
                  </button>
                </div>
              </div>

              <div
                class={`profile-note-box${draft.description?.trim() ? " has-note" : ""}`}
              >
                <label class="field-row">
                  <span class="field-label">
                    {tf(
                      "pf.description",
                      "프로파일 설명 / 설정 안내 (어디에 무슨 값을 넣어야 하는지 메모)",
                    )}
                  </span>
                  <textarea
                    rows={2}
                    placeholder={tf(
                      "pf.description_ph",
                      '예: SOOP 로그인 방송은 아래 추가 CLI 인자에 --soop-username 아이디 --soop-password 비번 입력 / Twitch는 --twitch-api-header "Authorization=OAuth 토큰" 입력',
                    )}
                    value={draft.description || ""}
                    onInput={(e) => {
                      const raw = e.currentTarget.value;
                      updateDraft((prev) => ({
                        ...prev,
                        description: raw.trim() ? raw : null,
                      }));
                    }}
                  />
                </label>
              </div>

              <div class="form-grid">
                <label class="field-row">
                  <span class="field-label">ID</span>
                  <input
                    type="text"
                    value={draft.id}
                    onInput={(e) => {
                      const v = e.currentTarget.value.trim();
                      updateDraft((prev) => ({ ...prev, id: v }));
                    }}
                  />
                </label>
                <label class="field-row">
                  <span class="field-label">표시 이름</span>
                  <input
                    type="text"
                    value={draft.name}
                    onInput={(e) => {
                      const v = e.currentTarget.value;
                      updateDraft((prev) => ({ ...prev, name: v }));
                    }}
                  />
                </label>
                <label class="field-row">
                  <span class="field-label">기본 엔진</span>
                  <select
                    value={engine}
                    onChange={(e) => {
                      const nextEng =
                        parseEngineKind(e.currentTarget.value) ?? "yt-dlp";
                      if (nextEng !== "yt-dlp" && advDetailsRef.current) {
                        advDetailsRef.current.open = false;
                      }
                      const arr = parseShellArgs(extraArgsText);
                      updateDraft((prev) => ({
                        ...prev,
                        routing: { ...prev.routing, default_engine: nextEng },
                        engine_options: {
                          ...prev.engine_options,
                          yt_dlp: {
                            ...prev.engine_options.yt_dlp,
                            extra_args:
                              nextEng === "streamlink"
                                ? prev.engine_options.yt_dlp.extra_args
                                : arr,
                          },
                          streamlink: {
                            extra_args:
                              nextEng === "streamlink"
                                ? arr
                                : prev.engine_options.streamlink.extra_args,
                          },
                        },
                      }));
                    }}
                  >
                    <option value="yt-dlp">yt-dlp</option>
                    <option value="gallery-dl">gallery-dl</option>
                    <option value="custom_cli">custom_cli</option>
                    <option value="streamlink">streamlink (라이브)</option>
                  </select>
                </label>

                <div class="field-row span-2 cookie-profile-panel">
                  <div class="row-between">
                    <span class="field-label">쿠키 사용 방식</span>
                    <span
                      class={`badge ${
                        draftCookieSrc === "inherit_global"
                          ? "badge-cookie-global"
                          : draftCookieSrc === "custom"
                            ? "badge-cookie-custom"
                            : "badge-cookie-none"
                      }`}
                    >
                      {draftCookieSrc === "inherit_global"
                        ? "🌐 전역 쿠키"
                        : draftCookieSrc === "custom"
                          ? "🎯 개별 쿠키"
                          : "🚫 사용 안 함"}
                    </span>
                  </div>
                  <select
                    value={draftCookieSrc}
                    onChange={(e) => {
                      const src = parseCookieSource(e.currentTarget.value);
                      updateDraft((prev) => ({
                        ...prev,
                        network: {
                          ...prev.network,
                          cookie_source: src,
                          cookie_profile_id:
                            src === "custom"
                              ? prev.network.cookie_profile_id || null
                              : null,
                        },
                      }));
                    }}
                  >
                    <option value="inherit_global">
                      🌐 전역 쿠키 상속 (기본)
                    </option>
                    <option value="custom">
                      🎯 이 사이트 전용 개별 쿠키 사용
                    </option>
                    <option value="none">🚫 쿠키 사용 안 함</option>
                  </select>

                  {draftCookieSrc === "custom" && (
                    <>
                      <div class="cookie-inline-row">
                        <select
                          value={draftCustomCookieId}
                          onChange={(e) => {
                            const cid = e.currentTarget.value.trim() || null;
                            updateDraft((prev) => ({
                              ...prev,
                              network: {
                                ...prev.network,
                                cookie_profile_id: cid,
                              },
                            }));
                          }}
                        >
                          <option value="">개별 쿠키 선택...</option>
                          {cookies.map((c) => (
                            <option key={c.id} value={c.id}>
                              {c.id}
                              {c.id === globalCid ? " [전역]" : ""} ({c.status})
                            </option>
                          ))}
                          {draftCustomCookieId &&
                            !cookieIds.includes(draftCustomCookieId) && (
                              <option value={draftCustomCookieId}>
                                {draftCustomCookieId} (파일 없음)
                              </option>
                            )}
                        </select>
                        <button
                          type="button"
                          class="btn-subtle btn-sm"
                          onClick={() => void onImportCookie()}
                        >
                          {draftCustomCookieId ? "교체" : "파일 불러오기"}
                        </button>
                        {draftCustomCookieId && (
                          <button
                            type="button"
                            class="btn-subtle btn-sm"
                            onClick={() => void onUnlinkCookie()}
                          >
                            연결 해제
                          </button>
                        )}
                      </div>
                      <label class="pop-check cookie-filter-opt">
                        <input
                          type="checkbox"
                          checked={domainFilter}
                          onChange={(e) =>
                            setDomainFilter(e.currentTarget.checked)
                          }
                        />
                        <span>
                          이 사이트 도메인 쿠키만 추출해서 개별 쿠키로 저장
                        </span>
                      </label>
                    </>
                  )}

                  {(draftCookieSrc === "none" ||
                    (draftCookieSrc === "inherit_global" && !globalCid) ||
                    effectiveCid) && (
                    <div class="cookie-status-bar">
                      {draftCookieSrc === "none" ? (
                        <span>
                          이 사이트는 전역 쿠키를 상속하지 않고 쿠키 없이
                          요청합니다.
                        </span>
                      ) : draftCookieSrc === "inherit_global" && !globalCid ? (
                        <>
                          <span class="badge badge-cookie-none">
                            전역 쿠키 미지정
                          </span>
                          <span>
                            <strong>쿠키</strong> 탭에서 전역 기본 쿠키를
                            지정하면 자동으로 적용됩니다.
                          </span>
                        </>
                      ) : (
                        <>
                          <span
                            class={`badge ${draftCookieSrc === "inherit_global" ? "badge-cookie-global" : "badge-cookie-custom"}`}
                          >
                            {draftCookieSrc === "inherit_global"
                              ? `🌐 전역: ${effectiveCid}`
                              : `🎯 개별: ${effectiveCid}`}
                          </span>
                          {!cookieSummary ? (
                            <>
                              <span class="badge badge-st-failed">
                                파일 없음
                              </span>
                              <span>
                                쿠키 프로파일 '{effectiveCid}'을 찾을 수
                                없습니다.
                              </span>
                            </>
                          ) : (
                            <>
                              <span
                                class={`badge ${cookieStatusBadgeClass(cookieSummary.status)}`}
                              >
                                {cookieSummary.status}
                              </span>
                              <span
                                title={
                                  cookieSummary.domains.length
                                    ? cookieSummary.domains.join(", ")
                                    : "-"
                                }
                              >
                                도메인 {cookieSummary.domains.length}개
                              </span>
                              <span>·</span>
                              <span>항목 {cookieSummary.cookie_count}개</span>
                              <span>·</span>
                              <span>
                                대표 만료일: {fmtCookieExpiry(cookieSummary)}
                              </span>
                            </>
                          )}
                        </>
                      )}
                    </div>
                  )}
                </div>

                <label class="field-row">
                  <span class="field-label">사이트 화질 프리셋 (yt-dlp)</span>
                  <select
                    value={draft.engine_options.yt_dlp.quality_preset}
                    onChange={(e) => {
                      const q = parseQualityPreset(
                        e.currentTarget.value,
                        "inherit",
                      );
                      updateDraft((prev) => ({
                        ...prev,
                        engine_options: {
                          ...prev.engine_options,
                          yt_dlp: {
                            ...prev.engine_options.yt_dlp,
                            quality_preset: q,
                          },
                        },
                      }));
                    }}
                  >
                    <option value="inherit">inherit (전역 상속)</option>
                    <option value="best">best</option>
                    <option value="p2160">p2160 (4K)</option>
                    <option value="p1440">p1440</option>
                    <option value="p1080">p1080</option>
                    <option value="p720">p720</option>
                    <option value="p480">p480</option>
                    <option value="audio_only">audio_only</option>
                    <option value="custom">custom</option>
                  </select>
                </label>
                <label class="field-row">
                  <span class="field-label">선호 코덱 (yt-dlp)</span>
                  <select
                    value={draft.engine_options.yt_dlp.preferred_codec || ""}
                    onChange={(e) => {
                      const c = parsePreferredCodec(e.currentTarget.value);
                      updateDraft((prev) => ({
                        ...prev,
                        engine_options: {
                          ...prev.engine_options,
                          yt_dlp: {
                            ...prev.engine_options.yt_dlp,
                            preferred_codec: c,
                          },
                        },
                      }));
                    }}
                  >
                    <option value="">전역 상속</option>
                    <option value="auto">auto</option>
                    <option value="h264_mp4">h264_mp4</option>
                    <option value="av1">av1</option>
                    <option value="vp9">vp9</option>
                  </select>
                </label>
                <label class="field-row">
                  <span class="field-label">음질 (yt-dlp 원본 선택)</span>
                  <select
                    value={draft.engine_options.yt_dlp.audio_quality || ""}
                    onChange={(e) => {
                      const aq = parseAudioQuality(e.currentTarget.value);
                      updateDraft((prev) => ({
                        ...prev,
                        engine_options: {
                          ...prev.engine_options,
                          yt_dlp: {
                            ...prev.engine_options.yt_dlp,
                            audio_quality: aq,
                          },
                        },
                      }));
                    }}
                  >
                    <option value="">전역 상속</option>
                    <option value="best">최고 음질</option>
                    <option value="aac_m4a">M4A / AAC 호환성</option>
                    <option value="abr128">표준 (~128k)</option>
                    <option value="abr64">절약 (~64k)</option>
                  </select>
                </label>
                <label class="field-row">
                  <span class="field-label">최대 동시 다운로드 수</span>
                  <input
                    type="number"
                    min={1}
                    max={16}
                    value={draft.network.max_concurrency}
                    onInput={(e) => {
                      const v = Number(e.currentTarget.value) || 1;
                      updateDraft((prev) => ({
                        ...prev,
                        network: { ...prev.network, max_concurrency: v },
                      }));
                    }}
                  />
                </label>
                <div class="field-row">
                  <span class="field-label">대기 시간 (파일 간격 초)</span>
                  <div class="pair-row">
                    <input
                      type="number"
                      min={0}
                      placeholder="최소"
                      value={draft.network.sleep_interval_sec[0]}
                      onInput={(e) => {
                        const v = Number(e.currentTarget.value) || 0;
                        updateDraft((prev) => ({
                          ...prev,
                          network: {
                            ...prev.network,
                            sleep_interval_sec: [
                              v,
                              prev.network.sleep_interval_sec[1],
                            ],
                          },
                        }));
                      }}
                    />
                    <input
                      type="number"
                      min={0}
                      placeholder="최대"
                      value={draft.network.sleep_interval_sec[1]}
                      onInput={(e) => {
                        const v = Number(e.currentTarget.value) || 0;
                        updateDraft((prev) => ({
                          ...prev,
                          network: {
                            ...prev.network,
                            sleep_interval_sec: [
                              prev.network.sleep_interval_sec[0],
                              v,
                            ],
                          },
                        }));
                      }}
                    />
                  </div>
                </div>
                <div class="field-row">
                  <span class="field-label">
                    API 요청 대기 (최소 / 최대 초)
                  </span>
                  <div class="pair-row">
                    <input
                      type="number"
                      min={0}
                      step="0.5"
                      placeholder="최소"
                      value={sleepReqMin}
                      onInput={(e) => {
                        const v = e.currentTarget.value;
                        setSleepReqMin(v);
                        applySleepRequest(v, sleepReqMax);
                      }}
                    />
                    <input
                      type="number"
                      min={0}
                      step="0.5"
                      placeholder="최대"
                      value={sleepReqMax}
                      onInput={(e) => {
                        const v = e.currentTarget.value;
                        setSleepReqMax(v);
                        applySleepRequest(sleepReqMin, v);
                      }}
                    />
                  </div>
                </div>
                <label class="field-row">
                  <span class="field-label">HTTP 429 대기 (초)</span>
                  <input
                    type="number"
                    min={0}
                    placeholder="예: 120"
                    value={draft.network.sleep_429_sec ?? ""}
                    onInput={(e) => {
                      const n = Number(e.currentTarget.value);
                      updateDraft((prev) => ({
                        ...prev,
                        network: {
                          ...prev.network,
                          sleep_429_sec: n > 0 ? n : null,
                        },
                      }));
                    }}
                  />
                </label>
                <label class="field-row">
                  <span class="field-label">
                    중복 N회 시 중단 (archive_abort_after)
                  </span>
                  <input
                    type="number"
                    min={0}
                    placeholder="예: 20"
                    value={draft.output.archive_abort_after ?? ""}
                    onInput={(e) => {
                      const n = Number(e.currentTarget.value);
                      updateDraft((prev) => ({
                        ...prev,
                        output: {
                          ...prev.output,
                          archive_abort_after: n > 0 ? n : null,
                        },
                      }));
                    }}
                  />
                </label>
                <label class="field-row">
                  <span class="field-label">최대 수집 개수 (max_items)</span>
                  <input
                    type="number"
                    min={0}
                    placeholder="제한 없음"
                    value={draft.output.max_items ?? ""}
                    onInput={(e) => {
                      const n = Number(e.currentTarget.value);
                      updateDraft((prev) => ({
                        ...prev,
                        output: {
                          ...prev.output,
                          max_items: n > 0 ? n : null,
                        },
                      }));
                    }}
                  />
                </label>
                <label class="field-row">
                  <span class="field-label">하위 폴더</span>
                  <input
                    type="text"
                    value={draft.output.subfolder}
                    onInput={(e) => {
                      const v = e.currentTarget.value;
                      updateDraft((prev) => ({
                        ...prev,
                        output: { ...prev.output, subfolder: v },
                      }));
                    }}
                  />
                </label>
                <label class="field-row">
                  <span class="field-label">무손실 리먹싱 프리셋</span>
                  <select
                    value={
                      draft.post_process.ffmpeg_preset === "mp4_faststart" ||
                      draft.post_process.ffmpeg_preset === "remux_mkv"
                        ? draft.post_process.ffmpeg_preset
                        : "none"
                    }
                    onChange={(e) => {
                      const p =
                        parseFfmpegPreset(e.currentTarget.value) ?? "none";
                      updateDraft((prev) => ({
                        ...prev,
                        post_process: {
                          ffmpeg_preset: p,
                          custom_ffmpeg_args: [],
                        },
                      }));
                    }}
                  >
                    <option value="none">전역 설정 상속 / 원본 그대로</option>
                    <option value="mp4_faststart">
                      MP4 리먹싱 (faststart · 무손실)
                    </option>
                    <option value="remux_mkv">MKV 리먹싱 (무손실)</option>
                  </select>
                </label>
                <label class="field-row span-2">
                  <span class="field-label">
                    User-Agent (쿠키 추출 브라우저와 동일 권장)
                  </span>
                  <input
                    type="text"
                    class="mono"
                    placeholder="비워두면 엔진 기본값 사용"
                    value={draft.network.user_agent || ""}
                    onInput={(e) => {
                      const v = e.currentTarget.value.trim() || null;
                      updateDraft((prev) => ({
                        ...prev,
                        network: { ...prev.network, user_agent: v },
                      }));
                    }}
                  />
                </label>
                <label class="field-row span-2">
                  <span class="field-label">
                    {tf(
                      "pf.extra_args_hint",
                      '추가 CLI 인자 (extra_args · 공백 포함 값은 "큰따옴표"로 감싸기 · 비밀번호/토큰 자동 마스킹)',
                    )}
                  </span>
                  <input
                    type="text"
                    class="mono"
                    placeholder='예: --soop-username ID --soop-password PW  /  --twitch-api-header "Authorization=OAuth TOKEN"'
                    value={extraArgsText}
                    onInput={(e) => {
                      const text = e.currentTarget.value;
                      setExtraArgsText(text);
                      const arr = parseShellArgs(text);
                      updateDraft((prev) => ({
                        ...prev,
                        engine_options: {
                          ...prev.engine_options,
                          yt_dlp:
                            prev.routing.default_engine === "streamlink"
                              ? prev.engine_options.yt_dlp
                              : {
                                  ...prev.engine_options.yt_dlp,
                                  extra_args: arr,
                                },
                          streamlink:
                            prev.routing.default_engine === "streamlink"
                              ? { extra_args: arr }
                              : prev.engine_options.streamlink,
                        },
                      }));
                    }}
                  />
                </label>
                <div
                  class="span-2"
                  style={{ display: "flex", gap: "16px", flexWrap: "wrap" }}
                >
                  <label class="pop-check">
                    <input
                      type="checkbox"
                      checked={draft.enabled}
                      onChange={(e) => {
                        const checked = e.currentTarget.checked;
                        updateDraft((prev) => ({ ...prev, enabled: checked }));
                      }}
                    />
                    <span>활성화</span>
                  </label>
                  <label class="pop-check">
                    <input
                      type="checkbox"
                      checked={Boolean(draft.network.cookie_required)}
                      onChange={(e) => {
                        const checked = e.currentTarget.checked;
                        updateDraft((prev) => ({
                          ...prev,
                          network: {
                            ...prev.network,
                            cookie_required: checked,
                          },
                        }));
                      }}
                    />
                    <span>쿠키 필수</span>
                  </label>
                  <label class="pop-check">
                    <input
                      type="checkbox"
                      checked={draft.output.use_archive}
                      onChange={(e) => {
                        const checked = e.currentTarget.checked;
                        updateDraft((prev) => ({
                          ...prev,
                          output: { ...prev.output, use_archive: checked },
                        }));
                      }}
                    />
                    <span>download-archive 중복 방지</span>
                  </label>
                  <label class="pop-check">
                    <input
                      type="checkbox"
                      checked={inheritFilename}
                      onChange={(e) => {
                        const checked = e.currentTarget.checked;
                        updateDraft((prev) => ({
                          ...prev,
                          output: {
                            ...prev.output,
                            inherit_filename_policy: checked,
                            filename_policy: checked
                              ? null
                              : normalizeProfilePolicy(prev),
                          },
                        }));
                      }}
                    />
                    <span>전역 파일명 정책 상속</span>
                  </label>
                </div>
              </div>

              {engine === "custom_cli" && (
                <div
                  class="section-box"
                  style={{ marginTop: "10px", marginBottom: 0 }}
                >
                  <strong style={{ display: "block", marginBottom: "8px" }}>
                    외부 Python / CLI 추출기 설정 (custom_cli · v1 stdio JSON)
                  </strong>
                  <div
                class={`profile-note-box${draft.description?.trim() ? " has-note" : ""}`}
              >
                <label class="field-row">
                  <span class="field-label">
                    {tf(
                      "pf.description",
                      "프로파일 설명 / 설정 안내 (어디에 무슨 값을 넣어야 하는지 메모)",
                    )}
                  </span>
                  <textarea
                    rows={2}
                    placeholder={tf(
                      "pf.description_ph",
                      '예: SOOP 로그인 방송은 아래 추가 CLI 인자에 --soop-username 아이디 --soop-password 비번 입력 / Twitch는 --twitch-api-header "Authorization=OAuth 토큰" 입력',
                    )}
                    value={draft.description || ""}
                    onInput={(e) => {
                      const raw = e.currentTarget.value;
                      updateDraft((prev) => ({
                        ...prev,
                        description: raw.trim() ? raw : null,
                      }));
                    }}
                  />
                </label>
              </div>

              <div class="form-grid">
                    <label class="field-row">
                      <span class="field-label">실행 명령 (command)</span>
                      <input
                        type="text"
                        class="mono"
                        placeholder="예: python 또는 C:\Python312\python.exe"
                        value={draft.engine_options.custom_cli.command}
                        onInput={(e) => {
                          const v = e.currentTarget.value.trim();
                          updateDraft((prev) => ({
                            ...prev,
                            engine_options: {
                              ...prev.engine_options,
                              custom_cli: {
                                ...prev.engine_options.custom_cli,
                                command: v,
                              },
                            },
                          }));
                        }}
                      />
                    </label>
                    <label class="field-row">
                      <span class="field-label">인자 (args · 공백 구분)</span>
                      <input
                        type="text"
                        class="mono"
                        placeholder="예: examples/custom_extractor_sample.py"
                        value={customArgsText}
                        onInput={(e) => {
                          const text = e.currentTarget.value;
                          setCustomArgsText(text);
                          const arr = parseShellArgs(text);
                          updateDraft((prev) => ({
                            ...prev,
                            engine_options: {
                              ...prev.engine_options,
                              custom_cli: {
                                ...prev.engine_options.custom_cli,
                                args: arr,
                              },
                            },
                          }));
                        }}
                      />
                    </label>
                    <div class="field-row span-2">
                      <span class="field-label">
                        추출기 테스트 URL (실제 다운로드 없이 JSON 결과
                        미리보기)
                      </span>
                      <div class="path-row">
                        <input
                          type="text"
                          class="mono"
                          placeholder="https://example.com/gallery/123"
                          value={testUrl}
                          onInput={(e) => setTestUrl(e.currentTarget.value)}
                        />
                        <button
                          type="button"
                          class="btn-primary btn-sm"
                          onClick={() => void onTestCustomCli()}
                        >
                          추출기 테스트 실행
                        </button>
                      </div>
                    </div>
                    {testOutput !== null && (
                      <div class="field-row span-2">
                        <div class="preview-box mono">{testOutput}</div>
                      </div>
                    )}
                  </div>
                </div>
              )}

              {!inheritFilename && pfPolicy && (
                <div
                  class="section-box"
                  style={{ marginTop: "10px", marginBottom: 0 }}
                >
                  <strong style={{ display: "block", marginBottom: "8px" }}>
                    사이트 전용 파일 이름 &amp; 폴더 정책
                  </strong>
                  <div
                class={`profile-note-box${draft.description?.trim() ? " has-note" : ""}`}
              >
                <label class="field-row">
                  <span class="field-label">
                    {tf(
                      "pf.description",
                      "프로파일 설명 / 설정 안내 (어디에 무슨 값을 넣어야 하는지 메모)",
                    )}
                  </span>
                  <textarea
                    rows={2}
                    placeholder={tf(
                      "pf.description_ph",
                      '예: SOOP 로그인 방송은 아래 추가 CLI 인자에 --soop-username 아이디 --soop-password 비번 입력 / Twitch는 --twitch-api-header "Authorization=OAuth 토큰" 입력',
                    )}
                    value={draft.description || ""}
                    onInput={(e) => {
                      const raw = e.currentTarget.value;
                      updateDraft((prev) => ({
                        ...prev,
                        description: raw.trim() ? raw : null,
                      }));
                    }}
                  />
                </label>
              </div>

              <div class="form-grid">
                    <label class="field-row">
                      <span class="field-label">폴더 정리 프리셋</span>
                      <select
                        value={presetValueOf(
                          pfPolicy.folder_template,
                          FOLDER_PRESETS,
                        )}
                        onChange={(e) => {
                          if (e.currentTarget.value !== "custom") {
                            updatePolicy({
                              folder_template: e.currentTarget.value,
                            });
                          }
                        }}
                      >
                        <option value="{site}/{playlist_or_uploader}">
                          사이트 / 플리 또는 계정
                        </option>
                        <option value="{site}/{uploader}/{playlist}">
                          사이트 / 계정 / (플리)
                        </option>
                        <option value="{site}/{uploader}">사이트 / 계정</option>
                        <option value="{site}">
                          사이트 폴더에 바로 저장
                        </option>
                        <option value="custom">직접 입력</option>
                      </select>
                    </label>
                    <label class="field-row">
                      <span class="field-label">파일명 프리셋</span>
                      <select
                        value={presetValueOf(
                          pfPolicy.filename_template,
                          FILENAME_PRESETS,
                        )}
                        onChange={(e) => {
                          if (e.currentTarget.value !== "custom") {
                            updatePolicy({
                              filename_template: e.currentTarget.value,
                            });
                          }
                        }}
                      >
                        <option value="{date}_{title}_[{id}]">
                          날짜_제목_[ID]
                        </option>
                        <option value="[{uploader}] {title} [{id}]">
                          [업로더] 제목 [ID]
                        </option>
                        <option value="{title}_[{id}]">제목_[ID]</option>
                        <option value="{uploader} - {title}">
                          업로더 - 제목
                        </option>
                        <option value="custom">직접 입력</option>
                      </select>
                    </label>
                    <div class="field-row span-2">
                      <span class="field-label">폴더 템플릿</span>
                      <input
                        ref={folderRef}
                        type="text"
                        class="mono"
                        value={pfPolicy.folder_template}
                        onInput={(e) =>
                          updatePolicy({
                            folder_template: e.currentTarget.value,
                          })
                        }
                      />
                      <div class="token-chips">
                        {FOLDER_TOKENS.map((tok) => (
                          <button
                            key={tok}
                            type="button"
                            class="token-chip"
                            onClick={() =>
                              insertTokenAtCursor(
                                folderRef.current,
                                tok,
                                (next) =>
                                  updatePolicy({ folder_template: next }),
                              )
                            }
                          >
                            {tok}
                          </button>
                        ))}
                      </div>
                    </div>
                    <div class="field-row span-2">
                      <span class="field-label">파일명 템플릿</span>
                      <input
                        ref={fileRef}
                        type="text"
                        class="mono"
                        value={pfPolicy.filename_template}
                        onInput={(e) =>
                          updatePolicy({
                            filename_template: e.currentTarget.value,
                          })
                        }
                      />
                      <div class="token-chips">
                        {FILE_TOKENS.map((tok) => (
                          <button
                            key={tok}
                            type="button"
                            class="token-chip"
                            onClick={() =>
                              insertTokenAtCursor(
                                fileRef.current,
                                tok,
                                (next) =>
                                  updatePolicy({ filename_template: next }),
                              )
                            }
                          >
                            {tok}
                          </button>
                        ))}
                      </div>
                    </div>
                    <label class="field-row">
                      <span class="field-label">제목 최대 길이 (30~200)</span>
                      <input
                        type="number"
                        min={30}
                        max={200}
                        value={pfPolicy.max_title_length}
                        onInput={(e) =>
                          updatePolicy({
                            max_title_length: Math.min(
                              200,
                              Math.max(30, Number(e.currentTarget.value) || 120),
                            ),
                          })
                        }
                      />
                    </label>
                    <label class="field-row">
                      <span class="field-label">이모지 정책</span>
                      <select
                        value={pfPolicy.emoji_policy}
                        onChange={(e) =>
                          updatePolicy({
                            emoji_policy: isEmojiPolicy(e.currentTarget.value),
                          })
                        }
                      >
                        <option value="keep">유지</option>
                        <option value="remove">이모지 제거</option>
                        <option value="replace_underscore">밑줄(_) 치환</option>
                      </select>
                    </label>
                    <label class="field-row">
                      <span class="field-label">금지문자 정책</span>
                      <select
                        value={pfPolicy.forbidden_char_policy}
                        onChange={(e) =>
                          updatePolicy({
                            forbidden_char_policy: isForbiddenCharPolicy(
                              e.currentTarget.value,
                            ),
                          })
                        }
                      >
                        <option value="fullwidth">전각 문자 치환</option>
                        <option value="underscore">밑줄(_) 치환</option>
                        <option value="remove">제거</option>
                      </select>
                    </label>
                    <label class="field-row">
                      <span class="field-label">중복 파일 정책</span>
                      <select
                        value={pfPolicy.conflict_policy}
                        onChange={(e) =>
                          updatePolicy({
                            conflict_policy: isConflictPolicy(
                              e.currentTarget.value,
                            ),
                          })
                        }
                      >
                        <option value="skip">건너뛰기</option>
                        <option value="auto_rename">번호 붙이기 (1)</option>
                        <option value="overwrite">덮어쓰기</option>
                      </select>
                    </label>
                    <label class="field-row span-2">
                      <span class="field-label">파일명 접미사</span>
                      <input
                        type="text"
                        value={pfPolicy.filename_suffix}
                        onInput={(e) =>
                          updatePolicy({
                            filename_suffix: e.currentTarget.value,
                          })
                        }
                      />
                    </label>
                    <label class="pop-check span-2">
                      <input
                        type="checkbox"
                        checked={pfPolicy.split_media_folders !== false}
                        onChange={(e) =>
                          updatePolicy({
                            split_media_folders: e.currentTarget.checked,
                          })
                        }
                      />
                      <span>
                        사진 / 동영상 폴더 자동 분리 (하위 <code>Images</code> ·{" "}
                        <code>Videos</code> 폴더로 구분 저장)
                      </span>
                    </label>
                    <div class="field-row span-2">
                      <span class="field-label">실시간 저장 경로 미리보기</span>
                      <div class="preview-box mono">
                        {renderPolicyPreviewLines(
                          pfPolicy,
                          draft.name.trim() || "Site",
                        )}
                      </div>
                    </div>
                  </div>
                </div>
              )}

              <details class="advanced-accordion">
                <summary>고급 설정 / 원본 JSON 편집 ▾</summary>
                <div class="accordion-body">
                  <label class="field-row" style={{ marginBottom: "8px" }}>
                    <span class="field-label">
                      URL 매칭 정규식 (줄바꿈 구분)
                    </span>
                    <textarea
                      rows={2}
                      class="mono"
                      value={patternsText}
                      onInput={(e) => {
                        const text = e.currentTarget.value;
                        setPatternsText(text);
                        const patterns = text
                          .split(/\r?\n/)
                          .map((s) => s.trim())
                          .filter(Boolean);
                        updateDraft((prev) => ({
                          ...prev,
                          match_patterns: patterns,
                        }));
                      }}
                    />
                  </label>

                  <details
                    ref={advDetailsRef}
                    class="advanced-accordion nested-accordion"
                    style={{ marginBottom: "10px" }}
                  >
                    <summary>
                      <span>yt-dlp 고급 옵션 오버라이드 ▾</span>
                      {!isYtDlp && (
                        <span class="badge badge-cookie-none">yt-dlp 전용</span>
                      )}
                    </summary>
                    <div
                      class={`accordion-body${!isYtDlp ? " disabled-group" : ""}`}
                      title={!isYtDlp ? "yt-dlp 전용 옵션" : ""}
                    >
                      {!isYtDlp && (
                        <div class="meta-dim opt-disabled-note">
                          기본 엔진이 yt-dlp가 아니므로 비활성화됨
                        </div>
                      )}
                      <div
                class={`profile-note-box${draft.description?.trim() ? " has-note" : ""}`}
              >
                <label class="field-row">
                  <span class="field-label">
                    {tf(
                      "pf.description",
                      "프로파일 설명 / 설정 안내 (어디에 무슨 값을 넣어야 하는지 메모)",
                    )}
                  </span>
                  <textarea
                    rows={2}
                    placeholder={tf(
                      "pf.description_ph",
                      '예: SOOP 로그인 방송은 아래 추가 CLI 인자에 --soop-username 아이디 --soop-password 비번 입력 / Twitch는 --twitch-api-header "Authorization=OAuth 토큰" 입력',
                    )}
                    value={draft.description || ""}
                    onInput={(e) => {
                      const raw = e.currentTarget.value;
                      updateDraft((prev) => ({
                        ...prev,
                        description: raw.trim() ? raw : null,
                      }));
                    }}
                  />
                </label>
              </div>

              <div class="form-grid">
                        <label class="pop-check span-2">
                          <input
                            type="checkbox"
                            disabled={!isYtDlp}
                            checked={Boolean(
                              draft.engine_options.yt_dlp.unsupported_site_mode,
                            )}
                            onChange={(e) => {
                              const checked = e.currentTarget.checked;
                              updateDraft((prev) => ({
                                ...prev,
                                engine_options: {
                                  ...prev.engine_options,
                                  yt_dlp: {
                                    ...prev.engine_options.yt_dlp,
                                    unsupported_site_mode: checked,
                                  },
                                },
                              }));
                            }}
                          />
                          <span>
                            미지원 사이트 강제 추출 (Generic + 브라우저 위장)
                          </span>
                        </label>
                        <label class="field-row span-2">
                          <span class="field-label">
                            Referer URL (custom_referer)
                          </span>
                          <input
                            type="text"
                            class="mono"
                            disabled={!isYtDlp}
                            placeholder="예: https://example.com/"
                            value={
                              draft.engine_options.yt_dlp.custom_referer || ""
                            }
                            onInput={(e) => {
                              const v = e.currentTarget.value.trim() || null;
                              updateDraft((prev) => ({
                                ...prev,
                                engine_options: {
                                  ...prev.engine_options,
                                  yt_dlp: {
                                    ...prev.engine_options.yt_dlp,
                                    custom_referer: v,
                                  },
                                },
                              }));
                            }}
                          />
                        </label>
                        <label class="pop-check span-2">
                          <input
                            type="checkbox"
                            disabled={!isYtDlp}
                            checked={Boolean(
                              draft.engine_options.yt_dlp.live_from_start,
                            )}
                            onChange={(e) => {
                              const checked = e.currentTarget.checked;
                              updateDraft((prev) => ({
                                ...prev,
                                engine_options: {
                                  ...prev.engine_options,
                                  yt_dlp: {
                                    ...prev.engine_options.yt_dlp,
                                    live_from_start: checked,
                                  },
                                },
                              }));
                            }}
                          />
                          <span>라이브 처음부터 받기 (--live-from-start)</span>
                        </label>
                        {(
                          [
                            ["embed_metadata", "메타데이터 삽입"],
                            ["embed_thumbnail", "썸네일 삽입"],
                            ["embed_chapters", "챕터 삽입"],
                            ["embed_subs", "자막 삽입"],
                            ["write_info_json", "info.json 저장"],
                          ] as const
                        ).map(([key, label]) => (
                          <label key={key} class="field-row">
                            <span class="field-label">{label}</span>
                            <select
                              disabled={!isYtDlp}
                              value={triBoolVal(draft.engine_options.yt_dlp[key])}
                              onChange={(e) => {
                                const v = parseTriBool(e.currentTarget.value);
                                updateDraft((prev) => ({
                                  ...prev,
                                  engine_options: {
                                    ...prev.engine_options,
                                    yt_dlp: {
                                      ...prev.engine_options.yt_dlp,
                                      [key]: v,
                                    },
                                  },
                                }));
                              }}
                            >
                              <option value="">전역 상속</option>
                              <option value="true">사용</option>
                              <option value="false">사용 안 함</option>
                            </select>
                          </label>
                        ))}
                        <label class="field-row">
                          <span class="field-label">자막 언어 패턴</span>
                          <input
                            type="text"
                            class="mono"
                            disabled={!isYtDlp}
                            placeholder="전역 상속 (ko.*,ja.*,en.*)"
                            value={draft.engine_options.yt_dlp.sub_langs || ""}
                            onInput={(e) => {
                              const v = e.currentTarget.value.trim() || null;
                              updateDraft((prev) => ({
                                ...prev,
                                engine_options: {
                                  ...prev.engine_options,
                                  yt_dlp: {
                                    ...prev.engine_options.yt_dlp,
                                    sub_langs: v,
                                  },
                                },
                              }));
                            }}
                          />
                        </label>
                        <div class="field-row">
                          <span class="field-label">
                            브라우저 위장 (impersonate)
                          </span>
                          <select
                            disabled={!isYtDlp}
                            value={impSplit.mode}
                            onChange={(e) => {
                              const mode = e.currentTarget.value;
                              const next = { mode, custom: impSplit.custom };
                              setImpSplit(next);
                              updateDraft((prev) => ({
                                ...prev,
                                engine_options: {
                                  ...prev.engine_options,
                                  yt_dlp: {
                                    ...prev.engine_options.yt_dlp,
                                    impersonate: resolveImpersonate(
                                      next.mode,
                                      next.custom,
                                    ),
                                  },
                                },
                              }));
                            }}
                          >
                            <option value="">전역 상속</option>
                            <option value="none">사용 안 함</option>
                            <option value="chrome">chrome</option>
                            <option value="edge">edge</option>
                            <option value="safari">safari</option>
                            <option value="custom">직접 입력</option>
                          </select>
                          {impSplit.mode === "custom" && (
                            <input
                              type="text"
                              class="mono"
                              disabled={!isYtDlp}
                              placeholder="예: chrome-131"
                              style={{ marginTop: "4px" }}
                              value={impSplit.custom}
                              onInput={(e) => {
                                const custom = e.currentTarget.value;
                                setImpSplit({ mode: "custom", custom });
                                updateDraft((prev) => ({
                                  ...prev,
                                  engine_options: {
                                    ...prev.engine_options,
                                    yt_dlp: {
                                      ...prev.engine_options.yt_dlp,
                                      impersonate: resolveImpersonate(
                                        "custom",
                                        custom,
                                      ),
                                    },
                                  },
                                }));
                              }}
                            />
                          )}
                        </div>
                        <label class="field-row">
                          <span class="field-label">
                            PO Token (bgutil) extractor-args
                          </span>
                          <input
                            type="text"
                            class="mono"
                            disabled={!isYtDlp}
                            placeholder="전역 상속"
                            value={
                              draft.engine_options.yt_dlp.pot_provider_args ||
                              ""
                            }
                            onInput={(e) => {
                              const v = e.currentTarget.value.trim() || null;
                              updateDraft((prev) => ({
                                ...prev,
                                engine_options: {
                                  ...prev.engine_options,
                                  yt_dlp: {
                                    ...prev.engine_options.yt_dlp,
                                    pot_provider_args: v,
                                  },
                                },
                              }));
                            }}
                          />
                        </label>
                      </div>
                    </div>
                  </details>

                  <div class="row-between" style={{ marginBottom: "6px" }}>
                    <span class="field-label">
                      원본 JSON (폼 변경 자동 반영)
                    </span>
                    <button
                      type="button"
                      class="btn-subtle btn-sm"
                      onClick={() => {
                        try {
                          const parsed: unknown = JSON.parse(rawJson);
                          if (
                            !isRecord(parsed) ||
                            typeof parsed.id !== "string"
                          ) {
                            throw new Error(
                              "유효한 프로파일 JSON 객체가 아닙니다.",
                            );
                          }
                          const p = parsed as unknown as SiteProfile;
                          upsertLocalSiteProfile(p);
                          loadIntoEditor(p, true);
                          profileFeedback.value = {
                            msg: "JSON을 폼에 반영했습니다. 저장 버튼을 눌러 확정하세요.",
                            isErr: false,
                          };
                        } catch (err) {
                          profileFeedback.value = {
                            msg: `JSON 오류: ${formatError(err)}`,
                            isErr: true,
                          };
                        }
                      }}
                    >
                      JSON → 폼 적용
                    </button>
                  </div>
                  <textarea
                    rows={9}
                    class="mono"
                    value={rawJson}
                    onInput={(e) => {
                      setRawJson(e.currentTarget.value);
                      setProfileDirty(true);
                    }}
                  />
                </div>
              </details>
            </>
          )}
          <div
            class={`feedback-line${fb.msg ? (fb.isErr ? " err" : " ok") : ""}`}
            id="profile-feedback"
          >
            {fb.msg}
          </div>
        </div>
      </div>
    </div>
  );
}
