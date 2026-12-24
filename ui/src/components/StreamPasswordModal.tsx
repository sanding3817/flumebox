import { useEffect, useRef, useState } from "preact/hooks";
import { tf } from "../i18n";
import {
  closeStreamPasswordModal,
  enqueueUrls,
  streamPasswordModal,
} from "../state";

export function StreamPasswordModal() {
  const modal = streamPasswordModal.value;
  const [password, setPassword] = useState("");
  const [flagText, setFlagText] = useState("--soop-stream-password");
  const [busy, setBusy] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!modal.open) return;
    setPassword("");
    setFlagText(modal.flag || "--soop-stream-password");
    setBusy(false);
    requestAnimationFrame(() => inputRef.current?.focus());
  }, [modal.open, modal.url, modal.flag]);

  if (!modal.open) return null;

  const onSubmit = async (e?: Event): Promise<void> => {
    if (e) e.preventDefault();
    const pw = password;
    const flag = flagText.trim();
    if (!pw || !flag) return;
    setBusy(true);
    const targetUrl = modal.url;
    closeStreamPasswordModal();
    setPassword("");
    await enqueueUrls([targetUrl], {
      engine_override: "streamlink",
      extra_args: [flag, pw],
    });
  };

  return (
    <div
      class="modal-backdrop"
      id="modal-stream-password"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) closeStreamPasswordModal();
      }}
    >
      <form class="modal-dialog modal-md" onSubmit={(e) => void onSubmit(e)}>
        <div class="modal-header">
          <h2>{tf("streampw.title", "🔑 방송 비밀번호 입력")}</h2>
          <button
            type="button"
            class="modal-close"
            onClick={closeStreamPasswordModal}
          >
            ✕
          </button>
        </div>
        <div class="modal-body">
          <p class="meta-dim" style={{ marginBottom: "8px" }}>
            {tf(
              "streampw.desc",
              "이 방송은 비밀번호가 필요한 것으로 보입니다. 입력한 값은 이번 녹화에만 1회성으로 전달되며 프로파일·로그·기록에 저장되지 않습니다.",
            )}
          </p>
          <div class="cmd-box mono" style={{ marginBottom: "10px" }}>
            {modal.url}
          </div>
          <label class="field-row" style={{ marginBottom: "8px" }}>
            <span class="field-label">
              {tf("streampw.password", "방 비밀번호")}
            </span>
            <input
              ref={inputRef}
              type="password"
              id="stream-pw-input"
              value={password}
              onInput={(e) => setPassword(e.currentTarget.value)}
              placeholder={tf("streampw.password_ph", "비밀번호 입력")}
            />
          </label>
          <label class="field-row">
            <span class="field-label">
              {tf("streampw.flag", "전달할 Streamlink 옵션")}
            </span>
            <input
              type="text"
              class="mono"
              value={flagText}
              onInput={(e) => setFlagText(e.currentTarget.value)}
            />
          </label>
        </div>
        <div class="modal-footer">
          <button
            type="button"
            class="btn-subtle"
            onClick={closeStreamPasswordModal}
          >
            {tf("common.cancel", "취소")}
          </button>
          <button
            type="submit"
            class="btn-primary"
            disabled={busy || !password || !flagText.trim()}
          >
            {tf("streampw.submit", "비밀번호 적용 후 다시 시도")}
          </button>
        </div>
      </form>
    </div>
  );
}
