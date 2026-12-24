import {
  EXT_LANGUAGE_OPTIONS,
  extT,
  resolveExtLanguage,
  type ExtI18nKey,
  type ExtLanguageSetting,
  type ResolvedExtLanguage,
} from "../shared/i18n";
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
let currentLang: ResolvedExtLanguage = resolveExtLanguage("auto");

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

function applyStaticTranslations(lang: ResolvedExtLanguage): void {
  currentLang = lang;
  document.documentElement.lang = lang;

  document.querySelectorAll<HTMLElement>("[data-i18n]").forEach((node) => {
    const key = node.dataset.i18n as ExtI18nKey | undefined;
    if (key) {
      node.textContent = extT(lang, key);
    }
  });
  document.querySelectorAll<HTMLElement>("[data-i18n-title]").forEach((node) => {
    const key = node.dataset.i18nTitle as ExtI18nKey | undefined;
    if (key) {
      node.title = extT(lang, key);
    }
  });
  document.querySelectorAll<HTMLInputElement>("[data-i18n-ph]").forEach((node) => {
    const key = node.dataset.i18nPh as ExtI18nKey | undefined;
    if (key) {
      node.placeholder = extT(lang, key);
    }
  });

  if (currentState) {
    renderTabState(currentState);
  }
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
    badge.textContent = appVersion
      ? extT(currentLang, "conn.online_ver", { ver: appVersion })
      : extT(currentLang, "conn.online");
    badge.className = "conn-badge online";
  } else {
    badge.textContent = extT(currentLang, "conn.offline");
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
    empty.textContent = extT(currentLang, "streams.empty");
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
    const titleText = s.pageTitle || currentState?.tabTitle || "";
    const name = document.createElement("div");
    if (titleText) {
      name.className = "stream-name stream-title";
      name.textContent = titleText;
      name.title = `${titleText}\n${s.url}`;
    } else {
      name.className = "stream-name mono";
      name.textContent = s.filename;
      name.title = s.url;
    }
    const dom = document.createElement("div");
    dom.className = "stream-domain mono";
    dom.textContent = titleText
      ? `${s.filename} · ${s.domain || s.url}`
      : s.domain || s.url;
    meta.append(name, dom);

    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "btn-subtle btn-xs";
    btn.textContent = extT(currentLang, "streams.get");
    btn.addEventListener("click", async () => {
      btn.disabled = true;
      try {
        const res = await sendMsg<ActionResult>({
          type: "ENQUEUE_STREAM",
          stream: s,
          quality: getSelectedQuality(),
          sendCookies: el<HTMLInputElement>("chk-send-cookies").checked,
          titleHint: s.pageTitle || currentState?.tabTitle || undefined,
          uploaderHint: currentState?.detectedAccount?.displayName || undefined,
          pageUrl: currentState?.tabUrl || undefined,
        });
        setToast(res.message, res.ok ? "ok" : "err");
      } catch (err) {
        setToast(extT(currentLang, "toast.send_err", { err: String(err) }), "err");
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
  el<HTMLElement>("page-title").textContent =
    state.tabTitle || extT(currentLang, "page.untitled");
  el<HTMLElement>("page-url").textContent = state.tabUrl || "-";
  el<HTMLElement>("page-url").title = state.tabUrl || "";
  el<HTMLInputElement>("chk-send-cookies").checked = state.cookieAutoSync;

  const isHttp = /^https?:\/\//i.test(state.tabUrl);
  el<HTMLButtonElement>("btn-dl-page").disabled = !isHttp;
  el<HTMLButtonElement>("btn-sync-cookies").disabled = !isHttp;

  const acctCard = el<HTMLElement>("account-card");
  if (state.detectedAccount) {
    acctCard.classList.remove("hidden");
    el<HTMLElement>("account-label").textContent = extT(
      currentLang,
      "account.detected_name",
      { name: state.detectedAccount.displayName }
    );
    el<HTMLElement>("account-site").textContent = state.detectedAccount.site;
    el<HTMLElement>("account-url").textContent = state.detectedAccount.url;
  } else {
    acctCard.classList.add("hidden");
  }

  renderStreams(state.streams);
}

function populateLanguageSelect(selected: ExtLanguageSetting): void {
  const sel = el<HTMLSelectElement>("cfg-lang");
  sel.replaceChildren(
    ...EXT_LANGUAGE_OPTIONS.map((opt) => {
      const o = document.createElement("option");
      o.value = opt.value;
      o.textContent = opt.label;
      return o;
    })
  );
  sel.value = selected;
}

async function init(): Promise<void> {
  const settings = await loadSettings();
  populateLanguageSelect(settings.language);
  applyStaticTranslations(resolveExtLanguage(settings.language));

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
    setCfgFeedback(extT(currentLang, "settings.need_pairing"), false);
  }

  try {
    const tabState = await sendMsg<TabStateResponse>({ type: "GET_TAB_STATE" });
    renderTabState(tabState);
  } catch (err) {
    setToast(extT(currentLang, "toast.init_err", { err: String(err) }), "err");
  }
}

el<HTMLButtonElement>("btn-toggle-settings").addEventListener("click", () => {
  el<HTMLElement>("settings-panel").classList.toggle("hidden");
});

el<HTMLSelectElement>("cfg-lang").addEventListener("change", () => {
  const next = el<HTMLSelectElement>("cfg-lang").value as ExtLanguageSetting;
  void saveSettings({ language: next });
  applyStaticTranslations(resolveExtLanguage(next));
});

function applyPairingJson(text: string): boolean {
  try {
    const parsed = JSON.parse(text.trim()) as { url?: string; token?: string };
    if (!parsed.url || !parsed.token) return false;
    el<HTMLInputElement>("cfg-rpc-url").value = parsed.url;
    el<HTMLInputElement>("cfg-rpc-token").value = parsed.token;
    setCfgFeedback(extT(currentLang, "settings.pairing_loaded"), true);
    return true;
  } catch {
    return false;
  }
}

el<HTMLButtonElement>("btn-paste-pairing").addEventListener("click", async () => {
  try {
    const text = (await navigator.clipboard.readText()).trim();
    if (!applyPairingJson(text)) {
      setCfgFeedback(extT(currentLang, "settings.pairing_invalid"), false);
    }
  } catch {
    setCfgFeedback(extT(currentLang, "settings.clipboard_err"), false);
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
    setCfgFeedback(extT(currentLang, "settings.connected_ok"), true);
    setToast(extT(currentLang, "settings.connected_toast"), "ok");
    el<HTMLElement>("settings-panel").classList.add("hidden");
  } else {
    setCfgFeedback(health.error || extT(currentLang, "settings.connect_fail"), false);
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
    setToast(extT(currentLang, "toast.req_err", { err: String(err) }), "err");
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
    setToast(extT(currentLang, "toast.req_err", { err: String(err) }), "err");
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
    setToast(extT(currentLang, "toast.sync_err", { err: String(err) }), "err");
  } finally {
    btn.disabled = false;
  }
});

el<HTMLButtonElement>("btn-clear-streams").addEventListener("click", async () => {
  if (currentState?.tabId == null) return;
  await sendMsg({ type: "CLEAR_STREAMS", tabId: currentState.tabId });
  renderStreams([]);
  setToast(extT(currentLang, "streams.cleared"));
});

void init();
