import { useEffect, useState } from "preact/hooks";
import { tf } from "../i18n";
import { invokeCmd } from "../ipc";
import { closeDialogOpen, setGlobalDefaults } from "../state";

export function CloseDialog() {
  const open = closeDialogOpen.value;
  const [remember, setRemember] = useState(false);

  useEffect(() => {
    if (open) setRemember(false);
  }, [open]);

  if (!open) return null;

  const onHideToTray = async (): Promise<void> => {
    closeDialogOpen.value = false;
    if (remember) {
      try {
        const updated = await invokeCmd("set_close_behavior", {
          behavior: "minimize_to_tray",
        });
        setGlobalDefaults(updated);
      } catch {
        // Proceed to tray hide even if preference save fails
      }
    }
    await invokeCmd("hide_to_tray").catch(() => {});
  };

  const onExit = async (): Promise<void> => {
    closeDialogOpen.value = false;
    if (remember) {
      try {
        const updated = await invokeCmd("set_close_behavior", {
          behavior: "exit",
        });
        setGlobalDefaults(updated);
      } catch {
        // Proceed to exit even if preference save fails
      }
    }
    await invokeCmd("exit_application").catch(() => {});
  };

  return (
    <div
      class="modal-backdrop"
      id="modal-close-confirm"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) closeDialogOpen.value = false;
      }}
    >
      <div class="modal-dialog modal-md">
        <div class="modal-header">
          <h2>{tf("close.title", "창 닫기")}</h2>
          <button
            type="button"
            class="modal-close"
            onClick={() => {
              closeDialogOpen.value = false;
            }}
          >
            ✕
          </button>
        </div>
        <div class="modal-body">
          <p style={{ margin: "0 0 10px" }}>
            {tf(
              "close.prompt",
              "프로그램을 완전히 종료할까요, 아니면 시스템 트레이에 숨겨 백그라운드로 실행할까요?",
            )}
          </p>
          <p class="meta-dim" style={{ margin: "0 0 12px" }}>
            {tf(
              "close.desc",
              "백그라운드 모드에서는 예약 감시(라이브·정기 수집)와 브라우저 익스텐션 연동이 계속 동작합니다. 트레이 아이콘을 클릭하거나 우클릭 → 창 열기로 언제든 다시 열 수 있습니다.",
            )}
          </p>
          <label class="pop-check">
            <input
              type="checkbox"
              id="close-remember-choice"
              checked={remember}
              onChange={(e) => setRemember(e.currentTarget.checked)}
            />
            <span>
              {tf(
                "close.remember",
                "이 선택을 기본값으로 저장 (전역 설정 > 기본에서 변경 가능)",
              )}
            </span>
          </label>
        </div>
        <div class="modal-footer">
          <button
            type="button"
            class="btn-subtle"
            onClick={() => {
              closeDialogOpen.value = false;
            }}
          >
            {tf("common.cancel", "취소")}
          </button>
          <button
            type="button"
            class="btn-subtle"
            id="btn-close-to-tray"
            onClick={() => void onHideToTray()}
          >
            {tf("close.to_tray", "백그라운드로 숨기기 (트레이)")}
          </button>
          <button
            type="button"
            class="btn-danger"
            id="btn-close-exit"
            onClick={() => void onExit()}
          >
            {tf("close.exit", "완전 종료")}
          </button>
        </div>
      </div>
    </div>
  );
}
