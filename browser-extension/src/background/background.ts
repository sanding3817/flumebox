import { detectAccountFromUrl } from "../shared/account_detector";
import { extractNetscapeCookiesForUrl } from "../shared/cookies";
import { extT, resolveExtLanguage } from "../shared/i18n";
import type {
  ActionResult,
  DetectedAccount,
  ExtensionMessage,
  QualityPreset,
  SniffedStream,
  TabStateResponse,
} from "../shared/protocol";
import { checkHealth, enqueueDownload, syncBrowserCookies } from "../shared/rpc_client";
import { getHostKey, isCookieAutoSyncEnabled, loadSettings } from "../shared/storage";
import {
  captureRequestHeaders,
  classifyStreamByContentType,
  classifyStreamByUrl,
  clearStreamsForTab,
  enrichStreamsTitleForTab,
  getStreamsForTab,
  recordStream,
  takeRequestHeaders,
} from "./sniffer";

const CTX_PAGE = "cmd_dl_page";
const CTX_ACCOUNT = "cmd_dl_account";
const CTX_LINK = "cmd_dl_link";
const CTX_MEDIA = "cmd_dl_media";

async function getExtLang() {
  const settings = await loadSettings();
  return resolveExtLanguage(settings.language);
}

function registerContextMenus(): void {
  void getExtLang().then((lang) => {
    chrome.contextMenus.removeAll(() => {
      chrome.contextMenus.create({
        id: CTX_PAGE,
        title: extT(lang, "ctx.page"),
        contexts: ["page"],
      });
      chrome.contextMenus.create({
        id: CTX_ACCOUNT,
        title: extT(lang, "ctx.account"),
        contexts: ["page"],
      });
      chrome.contextMenus.create({
        id: CTX_LINK,
        title: extT(lang, "ctx.link"),
        contexts: ["link"],
      });
      chrome.contextMenus.create({
        id: CTX_MEDIA,
        title: extT(lang, "ctx.media"),
        contexts: ["image", "video", "audio"],
      });
    });
  });
}

chrome.runtime.onInstalled.addListener(registerContextMenus);
chrome.runtime.onStartup.addListener(registerContextMenus);
chrome.storage.onChanged.addListener((changes, area) => {
  if (area === "local" && changes.cmd_ext_settings_v1) {
    registerContextMenus();
  }
});

async function recordStreamWithTabMeta(
  tabId: number,
  url: string,
  kind: ReturnType<typeof classifyStreamByUrl> & string,
  opts: { contentType?: string; referer?: string; userAgent?: string }
): Promise<void> {
  let pageTitle: string | undefined;
  let pageUrl: string | undefined;
  try {
    const tab = await chrome.tabs.get(tabId);
    pageTitle = tab?.title || undefined;
    pageUrl = tab?.url || undefined;
  } catch {
    // Tab may already be closed
  }
  await recordStream(tabId, url, kind, { ...opts, pageTitle, pageUrl });
}

// ── IDM-Style Media Stream Sniffer ─────────────────────────────────────────
const onBeforeSendHeadersHandler = (
  details: chrome.webRequest.OnBeforeSendHeadersDetails
): chrome.webRequest.BlockingResponse | undefined => {
  if (details.tabId < 0) return undefined;
  const snap = captureRequestHeaders(details.requestId, details.requestHeaders);
  const kind = classifyStreamByUrl(details.url);
  if (kind) {
    void recordStreamWithTabMeta(details.tabId, details.url, kind, {
      referer: snap.referer,
      userAgent: snap.userAgent,
    });
  }
  return undefined;
};

// Chrome/Edge require "extraHeaders" for full Referer/UA access; Firefox MV3 rejects it.
try {
  chrome.webRequest.onBeforeSendHeaders.addListener(
    onBeforeSendHeadersHandler,
    { urls: ["<all_urls>"] },
    ["requestHeaders", "extraHeaders"]
  );
} catch {
  chrome.webRequest.onBeforeSendHeaders.addListener(
    onBeforeSendHeadersHandler,
    { urls: ["<all_urls>"] },
    ["requestHeaders"]
  );
}

chrome.webRequest.onHeadersReceived.addListener(
  (details) => {
    if (details.tabId < 0) return;
    const ctHeader = details.responseHeaders?.find(
      (h) => h.name.toLowerCase() === "content-type"
    );
    const ct = ctHeader?.value || "";
    const kind = classifyStreamByContentType(details.url, ct);
    const reqSnap = takeRequestHeaders(details.requestId);
    if (kind) {
      void recordStreamWithTabMeta(details.tabId, details.url, kind, {
        contentType: ct,
        referer: reqSnap?.referer,
        userAgent: reqSnap?.userAgent,
      });
    }
  },
  { urls: ["<all_urls>"] },
  ["responseHeaders"]
);

// Clear sniffed streams on tab close or main-frame navigation
const lastTabUrl = new Map<number, string>();

chrome.tabs.onRemoved.addListener((tabId) => {
  lastTabUrl.delete(tabId);
  void clearStreamsForTab(tabId);
});

chrome.tabs.onUpdated.addListener((tabId, changeInfo, tab) => {
  if (changeInfo.url) {
    const prev = lastTabUrl.get(tabId);
    lastTabUrl.set(tabId, changeInfo.url);
    if (prev !== changeInfo.url) {
      void clearStreamsForTab(tabId);
    }
  } else if (changeInfo.status === "loading" && tab.url && lastTabUrl.get(tabId) !== tab.url) {
    lastTabUrl.set(tabId, tab.url);
    void clearStreamsForTab(tabId);
  }
  if (changeInfo.title) {
    void enrichStreamsTitleForTab(tabId, changeInfo.title, tab.url);
  }
});

// ── Helpers ────────────────────────────────────────────────────────────────
async function syncCookiesIfRequested(
  targetUrl: string,
  sendCookies: boolean
): Promise<{ cookieProfileId?: string; cookieCount: number }> {
  if (!sendCookies || !/^https?:\/\//i.test(targetUrl)) {
    return { cookieCount: 0 };
  }
  const extracted = await extractNetscapeCookiesForUrl(targetUrl);
  if (extracted.cookieCount === 0) {
    return { cookieCount: 0 };
  }
  const res = await syncBrowserCookies({
    domain: extracted.domain,
    netscape_content: extracted.netscapeContent,
    one_time: false,
  });
  return {
    cookieProfileId: res.cookie_profile_id,
    cookieCount: res.cookie_summary.cookie_count,
  };
}

async function detectAccountOnTab(tabId: number, tabUrl: string): Promise<DetectedAccount | null> {
  if (/^https?:\/\//i.test(tabUrl)) {
    try {
      const resp = (await chrome.tabs.sendMessage(tabId, {
        type: "DETECT_ACCOUNT",
      })) as DetectedAccount | null;
      if (resp && resp.url) return resp;
    } catch {
      // Content script may not be injected yet (e.g., pre-existing tab) -> fallback to URL parser
    }
  }
  return detectAccountFromUrl(tabUrl);
}

async function handleEnqueuePage(
  url: string,
  quality: QualityPreset,
  sendCookies: boolean,
  referer?: string,
  userAgent?: string
): Promise<ActionResult> {
  const lang = await getExtLang();
  const { cookieProfileId, cookieCount } = await syncCookiesIfRequested(url, sendCookies);
  const enq = await enqueueDownload({
    url,
    quality_preset: quality === "inherit" ? null : quality,
    cookie_profile_id: cookieProfileId ?? null,
    custom_referer: referer || null,
    user_agent: userAgent || null,
  });
  const first = enq.jobs[0];
  const cookieNote =
    cookieCount > 0 ? extT(lang, "msg.cookie_note", { count: cookieCount }) : "";
  return {
    ok: true,
    jobId: enq.job_id,
    engine: first?.engine,
    cookieCount,
    message: extT(lang, "msg.queued_page", {
      engine: first?.engine || "auto",
      cookie: cookieNote,
    }),
  };
}

async function handleEnqueueAccount(
  accountUrl: string,
  displayName: string,
  quality: QualityPreset,
  maxItems: number | null,
  sendCookies: boolean
): Promise<ActionResult> {
  const lang = await getExtLang();
  const { cookieProfileId, cookieCount } = await syncCookiesIfRequested(accountUrl, sendCookies);
  const enq = await enqueueDownload({
    url: accountUrl,
    quality_preset: quality === "inherit" ? null : quality,
    max_items: maxItems && maxItems > 0 ? maxItems : null,
    cookie_profile_id: cookieProfileId ?? null,
  });
  const first = enq.jobs[0];
  const limitNote =
    maxItems && maxItems > 0 ? extT(lang, "msg.limit_note", { count: maxItems }) : "";
  const cookieNote =
    cookieCount > 0 ? extT(lang, "msg.cookie_note", { count: cookieCount }) : "";
  return {
    ok: true,
    jobId: enq.job_id,
    engine: first?.engine,
    cookieCount,
    message: extT(lang, "msg.queued_account", {
      name: displayName,
      limit: limitNote,
      cookie: cookieNote,
    }),
  };
}

async function handleEnqueueStream(
  stream: SniffedStream,
  quality: QualityPreset,
  sendCookies: boolean,
  titleHint?: string,
  uploaderHint?: string,
  pageUrl?: string
): Promise<ActionResult> {
  const lang = await getExtLang();
  const cookieTarget = stream.referer || pageUrl || stream.pageUrl || stream.url;
  const { cookieProfileId, cookieCount } = await syncCookiesIfRequested(cookieTarget, sendCookies);
  const effectiveTitle = (stream.pageTitle || titleHint || "").trim() || null;
  const effectiveUploader = (uploaderHint || "").trim() || null;
  const enq = await enqueueDownload({
    url: stream.url,
    engine_override: "yt-dlp",
    quality_preset: quality === "inherit" ? null : quality,
    custom_referer: stream.referer || pageUrl || stream.pageUrl || null,
    user_agent: stream.userAgent || null,
    cookie_profile_id: cookieProfileId ?? null,
    title_hint: effectiveTitle,
    uploader_hint: effectiveUploader,
  });
  const cookieNote =
    cookieCount > 0 ? extT(lang, "msg.cookie_note", { count: cookieCount }) : "";
  return {
    ok: true,
    jobId: enq.job_id,
    engine: "yt-dlp",
    cookieCount,
    message: extT(lang, "msg.queued_stream", {
      file: effectiveTitle || stream.filename,
      cookie: cookieNote,
    }),
  };
}

// ── Context Menu Clicks ────────────────────────────────────────────────────
chrome.contextMenus.onClicked.addListener((info, tab) => {
  void (async () => {
    const tabUrl = tab?.url || info.pageUrl || "";
    const settings = await loadSettings();
    const autoCookie = await isCookieAutoSyncEnabled(tabUrl);
    try {
      if (info.menuItemId === CTX_PAGE && tabUrl) {
        await handleEnqueuePage(tabUrl, settings.defaultQuality, autoCookie);
      } else if (info.menuItemId === CTX_ACCOUNT && tab?.id != null && tabUrl) {
        const account = await detectAccountOnTab(tab.id, tabUrl);
        if (account) {
          await handleEnqueueAccount(
            account.url,
            account.displayName,
            settings.defaultQuality,
            settings.defaultAccountRange > 0 ? settings.defaultAccountRange : null,
            autoCookie
          );
        } else {
          await handleEnqueuePage(tabUrl, settings.defaultQuality, autoCookie);
        }
      } else if (info.menuItemId === CTX_LINK && info.linkUrl) {
        await handleEnqueuePage(info.linkUrl, settings.defaultQuality, autoCookie, tabUrl);
      } else if (info.menuItemId === CTX_MEDIA && info.srcUrl) {
        await handleEnqueuePage(info.srcUrl, settings.defaultQuality, autoCookie, tabUrl);
      }
    } catch (err) {
      console.error("[cmd-ext] context menu action failed:", err);
    }
  })();
});

// ── Popup / Content Message Bridge ─────────────────────────────────────────
chrome.runtime.onMessage.addListener((msg: ExtensionMessage, _sender, sendResponse) => {
  void (async () => {
    try {
      switch (msg.type) {
        case "TEST_CONNECTION": {
          const health = await checkHealth();
          sendResponse(health);
          return;
        }
        case "GET_TAB_STATE": {
          const [tabs, health] = await Promise.all([
            chrome.tabs.query({ active: true, currentWindow: true }),
            checkHealth(),
          ]);
          const tab = tabs[0];
          const tabId = tab?.id ?? null;
          const tabUrl = tab?.url ?? "";
          const tabTitle = tab?.title ?? "";
          if (tabId != null && tabTitle) {
            await enrichStreamsTitleForTab(tabId, tabTitle, tabUrl);
          }
          const [detectedAccount, streams, cookieAutoSync] = await Promise.all([
            tabId != null ? detectAccountOnTab(tabId, tabUrl) : Promise.resolve(null),
            tabId != null ? getStreamsForTab(tabId) : Promise.resolve([]),
            isCookieAutoSyncEnabled(tabUrl),
          ]);
          const state: TabStateResponse = {
            connected: health.ok,
            appVersion: health.appVersion,
            tabId,
            tabUrl,
            tabTitle,
            hostKey: getHostKey(tabUrl),
            cookieAutoSync,
            detectedAccount,
            streams,
          };
          sendResponse(state);
          return;
        }
        case "CLEAR_STREAMS": {
          await clearStreamsForTab(msg.tabId);
          sendResponse({ ok: true });
          return;
        }
        case "ENQUEUE_PAGE": {
          const res = await handleEnqueuePage(
            msg.url,
            msg.quality,
            msg.sendCookies,
            msg.referer,
            msg.userAgent
          );
          sendResponse(res);
          return;
        }
        case "ENQUEUE_ACCOUNT": {
          const res = await handleEnqueueAccount(
            msg.accountUrl,
            msg.displayName,
            msg.quality,
            msg.maxItems,
            msg.sendCookies
          );
          sendResponse(res);
          return;
        }
        case "ENQUEUE_STREAM": {
          const res = await handleEnqueueStream(
            msg.stream,
            msg.quality,
            msg.sendCookies,
            msg.titleHint,
            msg.uploaderHint,
            msg.pageUrl
          );
          sendResponse(res);
          return;
        }
        case "SYNC_COOKIES_ONLY": {
          const lang = await getExtLang();
          const extracted = await extractNetscapeCookiesForUrl(msg.url);
          if (extracted.cookieCount === 0) {
            sendResponse({
              ok: false,
              message: extT(lang, "msg.no_cookies"),
            } satisfies ActionResult);
            return;
          }
          const synced = await syncBrowserCookies({
            domain: extracted.domain,
            netscape_content: extracted.netscapeContent,
            one_time: false,
          });
          sendResponse({
            ok: true,
            cookieCount: synced.cookie_summary.cookie_count,
            message: extT(lang, "msg.cookies_synced", {
              id: synced.cookie_profile_id,
              count: synced.cookie_summary.cookie_count,
            }),
          } satisfies ActionResult);
          return;
        }
      }
    } catch (err) {
      const text = err instanceof Error ? err.message : String(err);
      sendResponse({ ok: false, message: text } satisfies ActionResult);
    }
  })();
  return true;
});
