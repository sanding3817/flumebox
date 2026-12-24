import { useEffect, useRef, useState } from "preact/hooks";
import { invokeCmd } from "../ipc";
import {
  closeLogsModal,
  latestLogEvent,
  logsJobId,
  logsModal,
} from "../state";
import { formatError } from "../utils";

export function LogModal() {
  const modal = logsModal.value;
  const liveEvt = latestLogEvent.value;
  const [cmdLine, setCmdLine] = useState("불러오는 중...");
  const [logText, setLogText] = useState("");
  const preRef = useRef<HTMLPreElement>(null);

  useEffect(() => {
    if (!modal.open || !modal.jobId) return;
    let cancelled = false;
    setCmdLine("불러오는 중...");
    setLogText("");
    invokeCmd("get_job_logs", { jobId: modal.jobId })
      .then((logs) => {
        if (cancelled) return;
        setCmdLine(logs.command_line || "(실행된 명령어 없음)");
        setLogText(
          logs.entries
            .map((e) => `[${e.timestamp.slice(11, 19)}][${e.stream}] ${e.line}`)
            .join("\n") || "(로그 없음)",
        );
      })
      .catch((err) => {
        if (cancelled) return;
        setLogText(`로그 로드 실패: ${formatError(err)}`);
      });
    return () => {
      cancelled = true;
    };
  }, [modal.open, modal.jobId]);

  useEffect(() => {
    if (!modal.open || !liveEvt || liveEvt.jobId !== logsJobId.peek()) return;
    setLogText(
      (prev) =>
        `${prev}\n[${liveEvt.timestamp.slice(11, 19)}][${liveEvt.stream}] ${liveEvt.line}`,
    );
    requestAnimationFrame(() => {
      const pre = preRef.current;
      if (pre) pre.scrollTop = pre.scrollHeight;
    });
  }, [liveEvt, modal.open]);

  if (!modal.open || !modal.jobId) return null;

  return (
    <div
      class="modal-backdrop"
      id="modal-logs"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) closeLogsModal();
      }}
    >
      <div class="modal-dialog modal-lg">
        <div class="modal-header">
          <h2 id="logs-modal-title">
            CLI 명령어 &amp; 로그 ({modal.jobId.slice(0, 8)})
          </h2>
          <button
            type="button"
            class="modal-close"
            onClick={closeLogsModal}
          >
            ✕
          </button>
        </div>
        <div class="modal-body">
          <div class="row-between" style={{ marginBottom: "6px" }}>
            <span class="field-label">실행된 전체 CLI 명령어</span>
            <button
              type="button"
              class="btn-subtle btn-sm"
              id="btn-copy-cmd"
              onClick={() => void navigator.clipboard.writeText(cmdLine).catch(() => {})}
            >
              명령어 복사
            </button>
          </div>
          <div class="cmd-box mono" id="logs-cmd-box">
            {cmdLine}
          </div>
          <div class="field-label" style={{ margin: "12px 0 6px" }}>
            원본 stdout / stderr 로그
          </div>
          <pre ref={preRef} class="log-console mono" id="logs-console">
            {logText}
          </pre>
        </div>
        <div class="modal-footer">
          <button type="button" class="btn-subtle" onClick={closeLogsModal}>
            닫기
          </button>
        </div>
      </div>
    </div>
  );
}
