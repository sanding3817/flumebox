import { useEffect, useRef, useState } from "preact/hooks";
import { tf } from "../../i18n";
import { invokeCmd } from "../../ipc";
import {
  cookieFeedback,
  cookieProfiles,
  refreshCookiesAndProfiles,
  resolvedGlobalCookie,
  setGlobalCookieProfileId,
  siteProfiles,
} from "../../state";
import type { GlobalDefaults, SiteProfile } from "../../types/protocol";
import { PROTOCOL_VERSION } from "../../types/protocol";
import {
  cookieStatusBadgeClass,
  fmtCookieExpiry,
  formatError,
} from "../../utils";

export interface CookiesTabProps {
  draft: GlobalDefaults;
  patchDraft: (patch: Partial<GlobalDefaults>) => void;
}

function isCustomCookieProfile(p: SiteProfile): boolean {
  const src = p.network.cookie_source;
  if (src === "custom") return Boolean(p.network.cookie_profile_id);
  if (src === "inherit_global" || src === "none") return false;
  return Boolean(p.network.cookie_profile_id);
}

export function CookiesTab({ draft, patchDraft }: CookiesTabProps) {
  const cookies = cookieProfiles.value;
  const profiles = siteProfiles.value;
  const globalCid = resolvedGlobalCookie.value;
  const fb = cookieFeedback.value;

  const [selectedGlobal, setSelectedGlobal] = useState(globalCid);
  const [cookieIdInput, setCookieIdInput] = useState("");
  const [dragOver, setDragOver] = useState(false);
  const fileInputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    void refreshCookiesAndProfiles();
  }, []);

  useEffect(() => {
    setSelectedGlobal(globalCid);
  }, [globalCid]);

  const customUsage = new Map<string, string[]>();
  for (const p of profiles) {
    if (isCustomCookieProfile(p) && p.network.cookie_profile_id) {
      const cid = p.network.cookie_profile_id;
      const list = customUsage.get(cid) || [];
      list.push(p.name || p.id);
      customUsage.set(cid, list);
    }
  }

  const importCookieFile = async (file: File): Promise<void> => {
    let id = cookieIdInput.trim();
    if (!id) {
      id =
        file.name.replace(/\.txt$/i, "").replace(/[^a-zA-Z0-9_-]/g, "_") ||
        "cookie_profile";
      setCookieIdInput(id);
    }
    try {
      const content = await file.text();
      await invokeCmd("upsert_cookie_profile", {
        req: {
          v: PROTOCOL_VERSION,
          id,
          filename: file.name,
          netscape_content: content,
        },
      });
      cookieFeedback.value = {
        msg: `등록 완료: ${id} (원문 값은 노출되지 않습니다)`,
        isErr: false,
      };
      await refreshCookiesAndProfiles();
    } catch (err) {
      cookieFeedback.value = {
        msg: `등록 실패: ${formatError(err)}`,
        isErr: true,
      };
    }
  };

  return (
    <div class="settings-tab-panel" id="settings-tab-cookies">
      <div class="section-box highlight-box">
        <div class="row-between" style={{ marginBottom: "6px" }}>
          <strong>{tf("cookie.global_title", "🌐 전역 기본 쿠키 설정")}</strong>
          <span
            class={`badge ${globalCid ? "badge-cookie-global" : "badge-cookie-none"}`}
            id="global-cookie-current-badge"
          >
            {globalCid ? `🌐 전역: ${globalCid}` : "미지정"}
          </span>
        </div>
        <div class="path-row">
          <select
            id="set-global-cookie"
            value={selectedGlobal}
            onChange={(e) => setSelectedGlobal(e.currentTarget.value)}
          >
            <option value="">
              {tf("cookie.global_none", "사용 안 함 (전역 쿠키 없음)")}
            </option>
            {cookies.map((c) => (
              <option key={c.id} value={c.id}>
                {c.id} ({c.status} · {c.cookie_count}개)
              </option>
            ))}
            {globalCid && !cookies.some((c) => c.id === globalCid) && (
              <option value={globalCid}>{globalCid} (파일 없음)</option>
            )}
          </select>
          <button
            type="button"
            class="btn-primary btn-sm"
            id="btn-save-global-cookie"
            onClick={async () => {
              try {
                await setGlobalCookieProfileId(selectedGlobal);
              } catch (err) {
                cookieFeedback.value = {
                  msg: `전역 쿠키 적용 실패: ${formatError(err)}`,
                  isErr: true,
                };
              }
            }}
          >
            {tf("cookie.global_apply", "전역 쿠키 적용")}
          </button>
        </div>
        <div class="meta-dim" style={{ marginTop: "5px" }}>
          {tf(
            "cookie.global_desc",
            "별도의 개별 쿠키를 지정하지 않은 모든 사이트 프로파일은 기본적으로 이 전역 쿠키를 자동 상속합니다.",
          )}
        </div>
        <label class="pop-check" style={{ marginTop: "10px" }}>
          <input
            type="checkbox"
            id="set-firefox-fallback"
            checked={Boolean(draft.firefox_cookie_fallback)}
            onChange={(e) =>
              patchDraft({ firefox_cookie_fallback: e.currentTarget.checked })
            }
          />
          <span>
            {tf(
              "cookie.firefox_fallback",
              "쿠키 프로파일 미지정 시 Firefox 프로파일 보조 연동 (--cookies-from-browser firefox)",
            )}
          </span>
        </label>
      </div>

      <div class="row-between" style={{ marginBottom: "10px" }}>
        <p class="meta-dim">
          {tf(
            "cookie.security_note",
            "Netscape 형식 cookies.txt만 저장하며, 보안 가드레일에 따라 세션 토큰 원문 값은 절대 노출되지 않습니다.",
          )}
        </p>
        <button
          type="button"
          class="btn-subtle btn-sm"
          id="btn-refresh-cookies"
          onClick={() => void refreshCookiesAndProfiles()}
        >
          {tf("common.refresh", "새로고침")}
        </button>
      </div>

      <div
        class={`cookie-dropzone${dragOver ? " dragover" : ""}`}
        id="cookie-dropzone"
        onDragOver={(e) => {
          e.preventDefault();
          e.stopPropagation();
          setDragOver(true);
        }}
        onDragLeave={() => setDragOver(false)}
        onDrop={(e) => {
          e.preventDefault();
          e.stopPropagation();
          setDragOver(false);
          if (e.dataTransfer?.files?.[0]) {
            void importCookieFile(e.dataTransfer.files[0]);
          }
        }}
      >
        <div>
          {tf(
            "cookie.drop_hint",
            "cookies.txt 파일을 여기에 드래그하거나 선택하세요",
          )}
        </div>
        <div class="cookie-drop-controls">
          <input
            type="text"
            id="cookie-id-input"
            placeholder="프로파일 ID (예: global_main, x_main)"
            value={cookieIdInput}
            onInput={(e) => setCookieIdInput(e.currentTarget.value)}
          />
          <input
            ref={fileInputRef}
            type="file"
            id="cookie-file-input"
            accept=".txt,text/plain"
            class="hidden"
            onChange={(e) => {
              if (e.currentTarget.files?.[0]) {
                void importCookieFile(e.currentTarget.files[0]);
              }
              e.currentTarget.value = "";
            }}
          />
          <button
            type="button"
            class="btn-primary btn-sm"
            id="btn-pick-cookie"
            onClick={() => fileInputRef.current?.click()}
          >
            {tf("cookie.pick_btn", "파일 선택 및 등록")}
          </button>
        </div>
        <div
          class={`feedback-line${fb.msg ? (fb.isErr ? " err" : " ok") : ""}`}
          id="cookie-feedback"
        >
          {fb.msg}
        </div>
      </div>

      <div class="cookie-grid" id="cookie-profiles-list">
        {cookies.length === 0 ? (
          <div
            class="meta-dim"
            style={{
              gridColumn: "1/-1",
              textAlign: "center",
              padding: "18px",
            }}
          >
            등록된 쿠키 프로파일이 없습니다.
          </div>
        ) : (
          cookies.map((c) => {
            const cls = cookieStatusBadgeClass(c.status);
            const exp = fmtCookieExpiry(c);
            const isGlobal = c.id === globalCid;
            const customSites = customUsage.get(c.id) || [];
            return (
              <div key={c.id} class="cookie-card">
                <div class="row-between">
                  <strong class="mono">{c.id}</strong>
                  <span class={`badge ${cls}`}>{c.status}</span>
                </div>
                <div class="domain-chips" style={{ marginTop: "5px" }}>
                  {isGlobal && (
                    <span class="badge badge-cookie-global">🌐 전역 쿠키</span>
                  )}
                  {customSites.length > 0 && (
                    <span
                      class="badge badge-cookie-custom"
                      title={customSites.join(", ")}
                    >
                      🎯 개별 ({customSites.join(", ")})
                    </span>
                  )}
                  {!isGlobal && customSites.length === 0 && (
                    <span class="badge badge-cookie-none">미연결</span>
                  )}
                </div>
                <div class="meta-dim" style={{ marginTop: "5px" }}>
                  항목: {c.cookie_count} · 도메인: {c.domains.length} · 대표
                  만료: {exp}
                </div>
                <div class="domain-chips">
                  {c.domains.slice(0, 8).map((d) => (
                    <span key={d} class="badge">
                      {d}
                    </span>
                  ))}
                </div>
                <div class="btn-group" style={{ marginTop: "8px" }}>
                  <button
                    type="button"
                    class="btn-subtle btn-sm"
                    onClick={async () => {
                      try {
                        await setGlobalCookieProfileId(isGlobal ? "" : c.id);
                      } catch (err) {
                        cookieFeedback.value = {
                          msg: `전역 쿠키 변경 실패: ${formatError(err)}`,
                          isErr: true,
                        };
                      }
                    }}
                  >
                    {isGlobal ? "전역 해제" : "★ 전역 쿠키로 지정"}
                  </button>
                  <button
                    type="button"
                    class="btn-danger btn-sm"
                    onClick={async () => {
                      if (!confirm(`쿠키 '${c.id}'를 삭제할까요?`)) return;
                      await invokeCmd("delete_cookie_profile", {
                        id: c.id,
                      }).catch((err) => alert(formatError(err)));
                      if (resolvedGlobalCookie.peek() === c.id) {
                        await setGlobalCookieProfileId("").catch(() => {});
                      }
                      await refreshCookiesAndProfiles();
                    }}
                  >
                    삭제
                  </button>
                </div>
              </div>
            );
          })
        )}
      </div>
    </div>
  );
}
