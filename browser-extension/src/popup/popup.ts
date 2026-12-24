import type {
  ActionResult,
  ExtensionMessage,
  QualityPreset,
  SniffedStream,
  TabStateResponse,
} from "../shared/protocol";
import { checkHealth } from "../shared/rpc_client";
import { loadSettings, saveSettings, setCookieAutoSyncForSite } from "../shared/storage";

let currentState: TabStateResponse | null = null;

function el<T extends HTMLElement>(id: string): T {
  return document.getElementById(id) as T;
}

function sendMsg<T>(msg: ExtensionMessage): Promise<T> {
  return new Promise((resolve, reject) => {
    chrome.runtime.sendMessage(msg, (response: T) => {
      const err = chrome.runtime.lastError;
      if (err) {
        reject(new Error(err.message));
      } else {
        resolve(response);
      }
    });
  });
}

function setToast(text: string, tone: "normal" | "ok" | "err" = "normal"): void {
  const bar = el<HTMLElement>("toast-bar");
  const label = el<HTMLElement>("toast-text");
  label.textContent = text;
  bar.className = "toast-bar" + (tone === "ok" ? " ok" : tone === "err" ? " err" : "");
}

function setCfgFeedback(text: string, ok = true): void {
  const fb = el<HTMLElement>("cfg-feedback");
  fb.textContent = text;
  fb.className = "cfg-feedback" + (text ? (ok ? " ok" : " err") : "");
}

function updateConnectionBadge(connected: boolean, appVersion?: string): void {
  const badge = el<HTMLElement>("conn-badge");
  if (connected) {
    badge.textContent = appVersion ? `🟢 연결됨 (v${appVersion})` : "🟢 연결됨";
    badge.className = "conn-badge online";
  } else {
    badge.textContent = "🔴 앱 미실행";
    badge.className = "conn-badge offline";
  }
}

function getSelectedQuality(): QualityPreset {
  return el<HTMLSelectElement>("sel-quality").value as QualityPreset;
}

function getSelectedAccountRange(): number | null {
  const sel = el<HTMLSelectElement>("sel-account-range").value;
  if (sel === "0") return null;
  if (sel === "custom") {
    const n = Number(el<HTMLInputElement>("input-account-range").value);
    return n > 0 ? Math.floor(n) : null;
  }
  const n = Number(sel);
  return n > 0 ? Math.floor(n) : null;
}

function renderStreams(streams: SniffedStream[]): void {
  el<HTMLElement>("stream-count").textContent = String(streams.length);
  const listEl = el<HTMLElement>("stream-list");
  if (!streams.length) {
    const empty = document.createElement("div");
    empty.className = "stream-empty";
    empty.textContent = "아직 감지된 .m3u8 / .mpd / .mp4 스트림이 없습니다.";
    listEl.replaceChildren(empty);
    return;
  }

  const rows: HTMLElement[] = [];
  for (const s of streams) {
    const row = document.createElement("div");
    row.className = "stream-row";

    const badge = document.createElement("span");
    badge.className = `kind-badge ${s.kind}`;
    badge.textContent = s.kind.toUpperCase();

    const meta = document.createElement("div");
    meta.className = "stream-meta";
    const name = document.createElement("div");
    name.className = "stream-name mono";
    name.textContent = s.filename;
    name.title = s.url;
    const dom = document.createElement("div");
    dom.className = "stream-domain";
    dom.textContent = s.domain || s.url;
    meta.append(name, dom);

    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "btn-subtle btn-xs";
    btn.textContent = "받기";
    btn.addEventListener("click", async () => {
      btn.disabled = true;
      try {
        const res = await sendMsg<ActionResult>({
          type: "ENQUEUE_STREAM",
          stream: s,
          quality: getSelectedQuality(),
          sendCookies: el<HTMLInputElement>("chk-send-cookies").checked,
        });
        setToast(res.message, res.ok ? "ok" : "err");
      } catch (err) {
        setToast(`전송 실패: ${String(err)}`, "err");
      } finally {
        btn.disabled = false;
      }
    });

    row.append(badge, meta, btn);
    rows.push(row);
  }
  listEl.replaceChildren(...rows);
}

function renderTabState(state: TabStateResponse): void {
  currentState = state;
  updateConnectionBadge(state.connected, state.appVersion);
  el<HTMLElement>("page-title").textContent = state.tabTitle || "(제목 없음)";
  el<HTMLElement>("page-url").textContent = state.tabUrl || "-";
  el<HTMLElement>("page-url").title = state.tabUrl || "";
  el<HTMLInputElement>("chk-send-cookies").checked = state.cookieAutoSync;

  const isHttp = /^https?:\/\//i.test(state.tabUrl);
  el<HTMLButtonElement>("btn-dl-page").disabled = !isHttp;
  el<HTMLButtonElement>("btn-sync-cookies").disabled = !isHttp;

  const acctCard = el<HTMLElement>("account-card");
  if (state.detectedAccount) {
    acctCard.classList.remove("hidden");
    el<HTMLElement>("account-label").textContent = `👤 감지된 계정: ${state.detectedAccount.displayName}`;
    el<HTMLElement>("account-site").textContent = state.detectedAccount.site;
    el<HTMLElement>("account-url").textContent = state.detectedAccount.url;
  } else {
    acctCard.classList.add("hidden");
  }

  renderStreams(state.streams);
}

async function init(): Promise<void> {
  const settings = await loadSettings();
  el<HTMLInputElement>("cfg-rpc-url").value = settings.rpcUrl;
  el<HTMLInputElement>("cfg-rpc-token").value = settings.rpcToken;
  el<HTMLSelectElement>("sel-quality").value = settings.defaultQuality;
  const rangePreset = [50, 30, 100, 0].includes(settings.defaultAccountRange)
    ? String(settings.defaultAccountRange)
    : "custom";
  el<HTMLSelectElement>("sel-account-range").value = rangePreset;
  if (rangePreset === "custom") {
    const inp = el<HTMLInputElement>("input-account-range");
    inp.value = String(settings.defaultAccountRange || 50);
    inp.classList.remove("hidden");
  }

  if (!settings.rpcToken) {
    el<HTMLElement>("settings-panel").classList.remove("hidden");
    setCfgFeedback("앱 설정 > Tools의 [연동 정보 복사] 후 붙여넣으세요.", false);
  }

  try {
    const tabState = await sendMsg<TabStateResponse>({ type: "GET_TAB_STATE" });
    renderTabState(tabState);
  } catch (err) {
    setToast(`초기화 실패: ${String(err)}`, "err");
  }
}

el<HTMLButtonElement>("btn-toggle-settings").addEventListener("click", () => {
  el<HTMLElement>("settings-panel").classList.toggle("hidden");
});

function applyPairingJson(text: string): boolean {
  try {
    const parsed = JSON.parse(text.trim()) as { url?: string; token?: string };
    if (!parsed.url || !parsed.token) return false;
    el<HTMLInputElement>("cfg-rpc-url").value = parsed.url;
    el<HTMLInputElement>("cfg-rpc-token").value = parsed.token;
    setCfgFeedback("연동 정보를 불러왔습니다. [저장 및 테스트]를 누르세요.", true);
    return true;
  } catch {
    return false;
  }
}

el<HTMLButtonElement>("btn-paste-pairing").addEventListener("click", async () => {
  try {
    const text = (await navigator.clipboard.readText()).trim();
    if (!applyPairingJson(text)) {
      setCfgFeedback("올바른 연동 정보 JSON(url, token)이 아닙니다.", false);
    }
  } catch {
    setCfgFeedback("클립보드에서 연동 JSON을 읽지 못했습니다.", false);
  }
});

// Fallback for browsers blocking clipboard.readText(): paste pairing JSON directly into either input.
["cfg-rpc-url", "cfg-rpc-token"].forEach((id) => {
  el<HTMLInputElement>(id).addEventListener("paste", (ev) => {
    const text = ev.clipboardData?.getData("text") || "";
    if (text.trim().startsWith("{") && applyPairingJson(text)) {
      ev.preventDefault();
    }
  });
});

el<HTMLButtonElement>("btn-save-cfg").addEventListener("click", async () => {
  const rpcUrl = el<HTMLInputElement>("cfg-rpc-url").value.trim();
  const rpcToken = el<HTMLInputElement>("cfg-rpc-token").value.trim();
  await saveSettings({ rpcUrl, rpcToken });
  const health = await checkHealth({ rpcUrl, rpcToken });
  updateConnectionBadge(health.ok, health.appVersion);
  if (health.ok) {
    setCfgFeedback("연결 성공!", true);
    setToast("다운로더 앱과 연결되었습니다.", "ok");
    el<HTMLElement>("settings-panel").classList.add("hidden");
  } else {
    setCfgFeedback(health.error || "연결 실패", false);
  }
});

el<HTMLSelectElement>("sel-quality").addEventListener("change", () => {
  void saveSettings({ defaultQuality: getSelectedQuality() });
});

el<HTMLSelectElement>("sel-account-range").addEventListener("change", () => {
  const val = el<HTMLSelectElement>("sel-account-range").value;
  el<HTMLInputElement>("input-account-range").classList.toggle("hidden", val !== "custom");
  const num = getSelectedAccountRange();
  void saveSettings({ defaultAccountRange: num ?? 0 });
});

el<HTMLInputElement>("input-account-range").addEventListener("change", () => {
  const num = getSelectedAccountRange();
  void saveSettings({ defaultAccountRange: num ?? 0 });
});

el<HTMLInputElement>("chk-send-cookies").addEventListener("change", async () => {
  if (currentState?.tabUrl) {
    await setCookieAutoSyncForSite(
      currentState.tabUrl,
      el<HTMLInputElement>("chk-send-cookies").checked
    );
  }
});

el<HTMLButtonElement>("btn-dl-page").addEventListener("click", async () => {
  if (!currentState?.tabUrl) return;
  const btn = el<HTMLButtonElement>("btn-dl-page");
  btn.disabled = true;
  try {
    const res = await sendMsg<ActionResult>({
      type: "ENQUEUE_PAGE",
      url: currentState.tabUrl,
      quality: getSelectedQuality(),
      sendCookies: el<HTMLInputElement>("chk-send-cookies").checked,
    });
    setToast(res.message, res.ok ? "ok" : "err");
  } catch (err) {
    setToast(`요청 실패: ${String(err)}`, "err");
  } finally {
    btn.disabled = false;
  }
});

el<HTMLButtonElement>("btn-dl-account").addEventListener("click", async () => {
  const acct = currentState?.detectedAccount;
  if (!acct) return;
  const btn = el<HTMLButtonElement>("btn-dl-account");
  btn.disabled = true;
  try {
    const res = await sendMsg<ActionResult>({
      type: "ENQUEUE_ACCOUNT",
      accountUrl: acct.url,
      displayName: acct.displayName,
      quality: getSelectedQuality(),
      maxItems: getSelectedAccountRange(),
      sendCookies: el<HTMLInputElement>("chk-send-cookies").checked,
    });
    setToast(res.message, res.ok ? "ok" : "err");
  } catch (err) {
    setToast(`요청 실패: ${String(err)}`, "err");
  } finally {
    btn.disabled = false;
  }
});

el<HTMLButtonElement>("btn-sync-cookies").addEventListener("click", async () => {
  if (!currentState?.tabUrl) return;
  const btn = el<HTMLButtonElement>("btn-sync-cookies");
  btn.disabled = true;
  try {
    const res = await sendMsg<ActionResult>({
      type: "SYNC_COOKIES_ONLY",
      url: currentState.tabUrl,
    });
    setToast(res.message, res.ok ? "ok" : "err");
  } catch (err) {
    setToast(`동기화 실패: ${String(err)}`, "err");
  } finally {
    btn.disabled = false;
  }
});

el<HTMLButtonElement>("btn-clear-streams").addEventListener("click", async () => {
  if (currentState?.tabId == null) return;
  await sendMsg({ type: "CLEAR_STREAMS", tabId: currentState.tabId });
  renderStreams([]);
  setToast("스트림 목록을 비웠습니다.");
});

void init();
