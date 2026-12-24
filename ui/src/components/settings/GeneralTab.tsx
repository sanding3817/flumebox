import { useRef } from "preact/hooks";
import { loadAndApplyLanguage, tf } from "../../i18n";
import { invokeCmd } from "../../ipc";
import {
  appPaths,
  ensureAppPaths,
  globalDefaults,
  languagePack,
  settingsFeedback,
} from "../../state";
import type { FilenamePolicy, GlobalDefaults } from "../../types/protocol";
import {
  FILENAME_PRESETS,
  FOLDER_PRESETS,
  formatError,
  insertTokenAtCursor,
  isConflictPolicy,
  isEmojiPolicy,
  isForbiddenCharPolicy,
  parseCloseBehavior,
  presetValueOf,
  renderPolicyPreviewLines,
} from "../../utils";
import { HelpTip } from "../HelpTooltip";

export interface GeneralTabProps {
  draft: GlobalDefaults;
  patchDraft: (patch: Partial<GlobalDefaults>) => void;
  patchPolicy: (patch: Partial<FilenamePolicy>) => void;
}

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

export function GeneralTab({
  draft,
  patchDraft,
  patchPolicy,
}: GeneralTabProps) {
  const folderRef = useRef<HTMLInputElement>(null);
  const fileRef = useRef<HTMLInputElement>(null);
  const fp = draft.filename_policy;
  const packs = languagePack.value.packs;
  const paths = appPaths.value;

  const preview = renderPolicyPreviewLines(fp, "YouTube");

  return (
    <div class="settings-tab-panel" id="settings-tab-general">
      <div class="section-box highlight-box">
        <div class="row-between" style={{ marginBottom: "6px" }}>
          <strong>
            {tf("gen.download_root.title", "다운로드 저장 폴더")}
          </strong>
          <button
            type="button"
            class="btn-subtle btn-sm"
            id="btn-open-download-root"
            onClick={async () => {
              const dir =
                draft.download_root.trim() ||
                globalDefaults.peek()?.download_root;
              if (dir) {
                await invokeCmd("open_path_in_explorer", { path: dir }).catch(
                  (err) => alert(formatError(err)),
                );
              }
            }}
          >
            {tf("common.open_folder", "📂 폴더 열기")}
          </button>
        </div>
        <div class="path-row">
          <input
            type="text"
            id="set-download-root"
            class="mono"
            placeholder="예: .\downloads"
            value={draft.download_root}
            onInput={(e) => patchDraft({ download_root: e.currentTarget.value })}
          />
          <button
            type="button"
            class="btn-subtle btn-sm"
            id="btn-browse-root"
            onClick={async () => {
              const picked = await invokeCmd("pick_folder_dialog", {
                title: "다운로드 저장 폴더 선택",
              }).catch(() => null);
              if (picked) patchDraft({ download_root: picked });
            }}
          >
            {tf("common.browse", "📁 찾아보기")}
          </button>
        </div>
        <div class="meta-dim" style={{ marginTop: "5px" }}>
          {tf(
            "gen.download_root.desc",
            "모든 영상·사진이 저장되는 기본 폴더입니다. 1회성 저장 위치는 상단 개별옵션 ▾에서 지정할 수 있습니다.",
          )}
        </div>
      </div>

      <div class="section-box">
        <strong style={{ display: "block", marginBottom: "8px" }}>
          {tf(
            "gen.filename.title",
            "파일 이름 & 폴더 자동 정리 정책 (전역 기본값)",
          )}
        </strong>
        <div class="form-grid">
          <label class="field-row">
            <span class="field-label">
              {tf("gen.folder_preset", "폴더 정리 프리셋")}
            </span>
            <select
              id="set-folder-preset"
              value={presetValueOf(fp.folder_template, FOLDER_PRESETS)}
              onChange={(e) => {
                if (e.currentTarget.value !== "custom") {
                  patchPolicy({ folder_template: e.currentTarget.value });
                }
              }}
            >
              <option value="{site}/{playlist_or_uploader}">
                사이트 / 플리 또는 계정 (기본)
              </option>
              <option value="{site}/{uploader}/{playlist}">
                사이트 / 계정 / (플리)
              </option>
              <option value="{site}/{uploader}">사이트 / 계정</option>
              <option value="{site}">사이트 폴더에 바로 저장</option>
              <option value="custom">직접 입력</option>
            </select>
          </label>
          <label class="field-row">
            <span class="field-label">
              {tf("gen.fn_preset", "파일명 프리셋")}
            </span>
            <select
              id="set-fn-preset"
              value={presetValueOf(fp.filename_template, FILENAME_PRESETS)}
              onChange={(e) => {
                if (e.currentTarget.value !== "custom") {
                  patchPolicy({ filename_template: e.currentTarget.value });
                }
              }}
            >
              <option value="{date}_{title}_[{id}]">날짜_제목_[ID]</option>
              <option value="[{uploader}] {title} [{id}]">
                [업로더] 제목 [ID]
              </option>
              <option value="{title}_[{id}]">제목_[ID]</option>
              <option value="{uploader} - {title}">업로더 - 제목</option>
              <option value="custom">직접 입력</option>
            </select>
          </label>
          <div class="field-row span-2">
            <span class="field-label">
              <span>{tf("gen.folder_tpl", "폴더 템플릿 (클릭하여 토큰 삽입)")}</span>{" "}
              <HelpTip
                tipKey="tip.folder_tpl"
                fallback="폴더 경로를 만들 때만 쓰이는 분류 규칙입니다."
              />
            </span>
            <input
              ref={folderRef}
              type="text"
              id="set-folder-tpl"
              class="mono"
              placeholder="{site}/{playlist_or_uploader}"
              value={fp.folder_template}
              onInput={(e) =>
                patchPolicy({ folder_template: e.currentTarget.value })
              }
            />
            <div class="token-chips">
              {FOLDER_TOKENS.map((tok) => (
                <button
                  key={tok}
                  type="button"
                  class="token-chip"
                  onClick={() =>
                    insertTokenAtCursor(folderRef.current, tok, (next) =>
                      patchPolicy({ folder_template: next }),
                    )
                  }
                >
                  {tok}
                </button>
              ))}
            </div>
          </div>
          <div class="field-row span-2">
            <span class="field-label">
              <span>
                {tf(
                  "gen.file_tpl",
                  "파일명 템플릿 (공통 토큰 · 클릭하여 커서 위치에 삽입)",
                )}
              </span>{" "}
              <HelpTip
                tipKey="tip.file_tpl"
                fallback="저장되는 개별 파일 이름을 만드는 규칙입니다."
              />
            </span>
            <input
              ref={fileRef}
              type="text"
              id="set-file-tpl"
              class="mono"
              placeholder="{date}_{title}_[{id}]"
              value={fp.filename_template}
              onInput={(e) =>
                patchPolicy({ filename_template: e.currentTarget.value })
              }
            />
            <div class="token-chips">
              {FILE_TOKENS.map((tok) => (
                <button
                  key={tok}
                  type="button"
                  class="token-chip"
                  onClick={() =>
                    insertTokenAtCursor(fileRef.current, tok, (next) =>
                      patchPolicy({ filename_template: next }),
                    )
                  }
                >
                  {tok}
                </button>
              ))}
            </div>
          </div>
          <label class="field-row">
            <span class="field-label">
              {tf("gen.max_title", "제목 최대 길이 (30~200)")}
            </span>
            <input
              type="number"
              id="set-max-title"
              min={30}
              max={200}
              value={fp.max_title_length}
              onInput={(e) =>
                patchPolicy({
                  max_title_length: Math.min(
                    200,
                    Math.max(30, Number(e.currentTarget.value) || 120),
                  ),
                })
              }
            />
          </label>
          <label class="field-row">
            <span class="field-label">
              {tf("gen.emoji_policy", "이모지 정책")}
            </span>
            <select
              id="set-emoji-policy"
              value={fp.emoji_policy}
              onChange={(e) =>
                patchPolicy({
                  emoji_policy: isEmojiPolicy(e.currentTarget.value),
                })
              }
            >
              <option value="keep">유지 (keep)</option>
              <option value="remove">이모지 제거</option>
              <option value="replace_underscore">밑줄(_) 치환</option>
            </select>
          </label>
          <label class="field-row">
            <span class="field-label">
              {tf("gen.forbidden_policy", '금지문자 정책 (\\ / : * ? " < > |)')}
            </span>
            <select
              id="set-forbidden-policy"
              value={fp.forbidden_char_policy}
              onChange={(e) =>
                patchPolicy({
                  forbidden_char_policy: isForbiddenCharPolicy(
                    e.currentTarget.value,
                  ),
                })
              }
            >
              <option value="fullwidth">전각 문자 치환 (권장)</option>
              <option value="underscore">밑줄(_) 치환</option>
              <option value="remove">제거</option>
            </select>
          </label>
          <label class="field-row">
            <span class="field-label">
              {tf("gen.conflict_policy", "중복 파일 정책")}
            </span>
            <select
              id="set-conflict-policy"
              value={fp.conflict_policy}
              onChange={(e) =>
                patchPolicy({
                  conflict_policy: isConflictPolicy(e.currentTarget.value),
                })
              }
            >
              <option value="skip">건너뛰기 (skip)</option>
              <option value="auto_rename">번호 붙이기 (1)</option>
              <option value="overwrite">덮어쓰기</option>
            </select>
          </label>
          <label class="field-row span-2">
            <span class="field-label">
              {tf("gen.suffix", "기본 파일명 접미사 (확장자 직전 삽입)")}
            </span>
            <input
              type="text"
              id="set-suffix"
              placeholder="예: _hq"
              value={fp.filename_suffix}
              onInput={(e) => {
                const v = e.currentTarget.value;
                patchPolicy({ filename_suffix: v });
                patchDraft({ default_filename_suffix: v });
              }}
            />
          </label>
          <label class="pop-check span-2">
            <input
              type="checkbox"
              id="set-split-media"
              checked={fp.split_media_folders !== false}
              onChange={(e) =>
                patchPolicy({ split_media_folders: e.currentTarget.checked })
              }
            />
            <span>
              {tf(
                "gen.split_media",
                "사진 / 동영상 폴더 자동 분리 (하위 Images · Videos 폴더로 구분 저장)",
              )}
            </span>
          </label>
          <div class="field-row span-2">
            <span class="field-label">
              {tf("gen.preview", "실시간 저장 경로 미리보기")}
            </span>
            <div class="preview-box mono" id="set-filename-preview">
              {preview}
            </div>
          </div>
        </div>
      </div>

      <div class="section-box">
        <strong style={{ display: "block", marginBottom: "8px" }}>
          {tf("gen.network.title", "동시 다운로드 & 네트워크")}
        </strong>
        <div class="form-grid">
          <label class="field-row">
            <span class="field-label">
              <span>{tf("gen.global_conc", "전역 동시 다운로드 수")}</span>{" "}
              <HelpTip
                tipKey="tip.global_conc"
                fallback="프로그램 전체에서 동시에 실행할 최대 다운로드 작업 수입니다."
              />
            </span>
            <input
              type="number"
              id="set-global-conc"
              min={1}
              max={16}
              value={draft.global_max_concurrency}
              onInput={(e) =>
                patchDraft({
                  global_max_concurrency: Number(e.currentTarget.value) || 3,
                })
              }
            />
          </label>
          <label class="field-row">
            <span class="field-label">
              <span>{tf("gen.site_conc", "사이트별 동시 다운로드 수")}</span>{" "}
              <HelpTip
                tipKey="tip.site_conc"
                fallback="같은 사이트에서 동시에 받을 최대 작업 수입니다."
              />
            </span>
            <input
              type="number"
              id="set-site-conc"
              min={1}
              max={8}
              value={draft.default_site_concurrency}
              onInput={(e) =>
                patchDraft({
                  default_site_concurrency: Number(e.currentTarget.value) || 1,
                })
              }
            />
          </label>
          <div class="field-row">
            <span class="field-label">
              <span>{tf("gen.sleep_range", "기본 대기 시간 (최소 / 최대 초)")}</span>{" "}
              <HelpTip
                tipKey="tip.sleep_range"
                fallback="파일 간 랜덤하게 쉬는 대기 시간(초)입니다."
              />
            </span>
            <div class="pair-row">
              <input
                type="number"
                id="set-sleep-min"
                min={0}
                placeholder={tf("gen.sleep_min_ph", "최소")}
                value={draft.default_sleep_interval_sec[0]}
                onInput={(e) =>
                  patchDraft({
                    default_sleep_interval_sec: [
                      Number(e.currentTarget.value) || 0,
                      draft.default_sleep_interval_sec[1],
                    ],
                  })
                }
              />
              <input
                type="number"
                id="set-sleep-max"
                min={0}
                placeholder={tf("gen.sleep_max_ph", "최대")}
                value={draft.default_sleep_interval_sec[1]}
                onInput={(e) =>
                  patchDraft({
                    default_sleep_interval_sec: [
                      draft.default_sleep_interval_sec[0],
                      Number(e.currentTarget.value) || 0,
                    ],
                  })
                }
              />
            </div>
          </div>
          <label class="field-row">
            <span class="field-label">
              <span>{tf("gen.proxy", "기본 프록시")}</span>{" "}
              <HelpTip
                tipKey="tip.proxy"
                fallback="외부 사이트 다운로드 요청에 사용할 프록시 주소입니다."
              />
            </span>
            <input
              type="text"
              id="set-proxy"
              placeholder="http://127.0.0.1:7890"
              value={draft.default_proxy || ""}
              onInput={(e) =>
                patchDraft({
                  default_proxy: e.currentTarget.value.trim() || null,
                })
              }
            />
          </label>
        </div>
      </div>

      <div class="section-box">
        <strong style={{ display: "block", marginBottom: "8px" }}>
          {tf("gen.app.title", "앱 동작 및 언어")}
        </strong>
        <div class="form-grid">
          <label class="field-row">
            <span class="field-label">
              {tf("gen.close_behavior", "창 닫기(X) 버튼 동작")}
            </span>
            <select
              id="set-close-behavior"
              value={draft.close_behavior || "ask"}
              onChange={(e) =>
                patchDraft({
                  close_behavior: parseCloseBehavior(e.currentTarget.value),
                })
              }
            >
              <option value="ask">
                {tf("gen.close_ask", "매번 물어보기 (기본)")}
              </option>
              <option value="minimize_to_tray">
                {tf(
                  "gen.close_tray",
                  "시스템 트레이로 숨기기 (백그라운드 유지)",
                )}
              </option>
              <option value="exit">
                {tf("gen.close_exit", "프로그램 완전 종료")}
              </option>
            </select>
          </label>
          <div class="field-row">
            <span class="field-label">
              {tf("gen.language", "표시 언어 (Language)")}
            </span>
            <div class="path-row">
              <select
                id="set-language"
                value={draft.language || "ko"}
                onChange={async (e) => {
                  const code = e.currentTarget.value;
                  patchDraft({ language: code });
                  await loadAndApplyLanguage(code);
                }}
              >
                {packs.length > 0 ? (
                  packs.map((p) => (
                    <option key={p.code} value={p.code}>
                      {p.name}
                    </option>
                  ))
                ) : (
                  <option value="ko">한국어 (Korean)</option>
                )}
              </select>
              <button
                type="button"
                class="btn-subtle btn-sm"
                id="btn-open-lang-dir"
                onClick={async () => {
                  try {
                    const dir = await invokeCmd("get_lang_dir");
                    await invokeCmd("open_path_in_explorer", { path: dir });
                  } catch (err) {
                    settingsFeedback.value = {
                      msg: `언어 폴더 열기 실패: ${formatError(err)}`,
                      isErr: true,
                    };
                  }
                }}
              >
                {tf("gen.open_lang_dir", "📂 언어 폴더 열기")}
              </button>
            </div>
          </div>
        </div>
        <div class="meta-dim" style={{ marginTop: "6px" }}>
          {tf(
            "gen.lang_hint",
            "lang/ 폴더에 <코드>.json 언어 파일을 추가하면 누구나 새 언어를 추가할 수 있습니다.",
          )}
        </div>
      </div>

      <div class="section-box" style={{ marginBottom: 0 }}>
        <div class="row-between" style={{ marginBottom: "4px" }}>
          <strong>{tf("gen.appdata.title", "데이터 저장 위치 (app_data)")}</strong>
          <div class="btn-group">
            <button
              type="button"
              class="btn-subtle btn-sm"
              id="btn-clear-archives"
              onClick={async () => {
                if (
                  !confirm(
                    "중복 방지 아카이브 기록(archives/*.txt)을 모두 초기화할까요?\n초기화하면 이전에 받았던 영상도 다시 받을 수 있습니다.",
                  )
                ) {
                  return;
                }
                try {
                  const cnt = await invokeCmd("clear_archives");
                  settingsFeedback.value = {
                    msg: `아카이브 파일 ${cnt}개를 초기화했습니다.`,
                    isErr: false,
                  };
                } catch (err) {
                  settingsFeedback.value = {
                    msg: `초기화 실패: ${formatError(err)}`,
                    isErr: true,
                  };
                }
              }}
            >
              {tf("gen.clear_archives", "아카이브 기록 초기화")}
            </button>
            <button
              type="button"
              class="btn-subtle btn-sm"
              id="btn-open-appdata-dir"
              onClick={async () => {
                await ensureAppPaths();
                const dir = appPaths.peek()?.app_data_dir;
                if (dir) {
                  await invokeCmd("open_path_in_explorer", { path: dir }).catch(
                    (err) => alert(formatError(err)),
                  );
                }
              }}
            >
              {tf("gen.open_appdata", "📂 데이터 폴더 열기")}
            </button>
          </div>
        </div>
        <div class="path-display mono" id="set-appdata-path">
          {paths?.app_data_dir || "-"}
        </div>
      </div>
    </div>
  );
}
