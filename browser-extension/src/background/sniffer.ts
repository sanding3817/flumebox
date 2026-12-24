import type { SniffedStream, StreamKind } from "../shared/protocol";

const SESSION_KEY = "cmd_sniffed_streams_v1";
const MAX_STREAMS_PER_TAB = 60;

const EXT_TO_KIND: Record<string, StreamKind> = {
  m3u8: "m3u8",
  mpd: "mpd",
  mp4: "mp4",
  webm: "webm",
  mkv: "mkv",
  m4a: "m4a",
};

const MEDIA_EXT_RE = /\.(m3u8|mpd|mp4|webm|mkv|m4a)(?:$|[?#&])/i;
const IGNORE_SEGMENT_RE = /\.(ts|m4s|key|vtt|srt|jpg|jpeg|png|webp|gif)(?:$|[?#&])/i;

interface HeaderSnapshot {
  referer?: string;
  userAgent?: string;
}

const tabStreams = new Map<number, SniffedStream[]>();
const requestHeaders = new Map<string, HeaderSnapshot>();
let hydrated = false;

async function ensureHydrated(): Promise<void> {
  if (hydrated) return;
  hydrated = true;
  if (!chrome.storage?.session) return;
  try {
    const raw = await chrome.storage.session.get(SESSION_KEY);
    const saved = raw?.[SESSION_KEY] as Record<string, SniffedStream[]> | undefined;
    if (saved) {
      for (const [k, v] of Object.entries(saved)) {
        const tid = Number(k);
        if (!Number.isNaN(tid) && Array.isArray(v)) {
          tabStreams.set(tid, v);
        }
      }
    }
  } catch {
    // Ignore session storage errors in unsupported contexts
  }
}

function persistSoon(): void {
  if (!chrome.storage?.session) return;
  const obj: Record<string, SniffedStream[]> = {};
  for (const [tid, list] of tabStreams.entries()) {
    if (list.length > 0) {
      obj[String(tid)] = list;
    }
  }
  void chrome.storage.session.set({ [SESSION_KEY]: obj }).catch(() => {});
}

export function classifyStreamByUrl(url: string): StreamKind | null {
  if (!/^https?:\/\//i.test(url)) return null;
  if (IGNORE_SEGMENT_RE.test(url)) return null;
  const match = url.match(MEDIA_EXT_RE);
  if (!match) return null;
  return EXT_TO_KIND[match[1].toLowerCase()] ?? "video";
}

export function classifyStreamByContentType(
  url: string,
  contentType: string
): StreamKind | null {
  if (!/^https?:\/\//i.test(url)) return null;
  if (IGNORE_SEGMENT_RE.test(url)) return null;
  const ct = contentType.toLowerCase();
  if (ct.includes("application/vnd.apple.mpegurl") || ct.includes("application/x-mpegurl")) {
    return "m3u8";
  }
  if (ct.includes("application/dash+xml")) {
    return "mpd";
  }
  if (ct.startsWith("video/")) {
    const byUrl = classifyStreamByUrl(url);
    if (byUrl) return byUrl;
    if (ct.includes("mp4")) return "mp4";
    if (ct.includes("webm")) return "webm";
    if (ct.includes("matroska")) return "mkv";
    return "video";
  }
  return null;
}

function extractFilenameAndDomain(rawUrl: string, kind: StreamKind): { filename: string; domain: string } {
  try {
    const u = new URL(rawUrl);
    const domain = u.hostname.replace(/^www\./, "");
    const lastSeg = u.pathname.split("/").filter(Boolean).pop() || "";
    const decoded = decodeURIComponent(lastSeg).trim();
    const filename = decoded || `stream.${kind}`;
    return { filename, domain };
  } catch {
    return { filename: `stream.${kind}`, domain: "" };
  }
}

export function captureRequestHeaders(
  requestId: string,
  headers?: chrome.webRequest.HttpHeader[]
): HeaderSnapshot {
  const snap: HeaderSnapshot = {};
  for (const h of headers || []) {
    const name = h.name.toLowerCase();
    if (name === "referer" && h.value) snap.referer = h.value;
    if (name === "user-agent" && h.value) snap.userAgent = h.value;
  }
  if (requestHeaders.size > 500) {
    const firstKey = requestHeaders.keys().next().value;
    if (firstKey !== undefined) requestHeaders.delete(firstKey);
  }
  requestHeaders.set(requestId, snap);
  return snap;
}

export function takeRequestHeaders(requestId: string): HeaderSnapshot | undefined {
  const snap = requestHeaders.get(requestId);
  requestHeaders.delete(requestId);
  return snap;
}

export function cleanPageTitle(raw?: string | null): string | undefined {
  if (!raw) return undefined;
  let t = raw.trim();
  if (!t) return undefined;
  // Strip leading notification counts like "(2) " and trailing " - YouTube"
  t = t.replace(/^\(\d+\)\s+/, "");
  t = t.replace(/\s+-\s+YouTube$/i, "");
  t = t.trim();
  return t || undefined;
}

export async function recordStream(
  tabId: number,
  url: string,
  kind: StreamKind,
  opts: {
    contentType?: string;
    referer?: string;
    userAgent?: string;
    pageTitle?: string;
    pageUrl?: string;
  } = {}
): Promise<void> {
  if (tabId < 0) return;
  await ensureHydrated();
  const list = tabStreams.get(tabId) ?? [];
  const cleanedTitle = cleanPageTitle(opts.pageTitle);
  const existingIdx = list.findIndex((s) => s.url === url);
  if (existingIdx >= 0) {
    // Update captured headers/title if newly enriched
    const prev = list[existingIdx];
    if (!prev.referer && opts.referer) prev.referer = opts.referer;
    if (!prev.userAgent && opts.userAgent) prev.userAgent = opts.userAgent;
    if (!prev.contentType && opts.contentType) prev.contentType = opts.contentType;
    if (!prev.pageTitle && cleanedTitle) prev.pageTitle = cleanedTitle;
    if (!prev.pageUrl && opts.pageUrl) prev.pageUrl = opts.pageUrl;
    persistSoon();
    return;
  }

  const { filename, domain } = extractFilenameAndDomain(url, kind);
  list.unshift({
    url,
    kind,
    filename,
    domain,
    pageTitle: cleanedTitle,
    pageUrl: opts.pageUrl,
    contentType: opts.contentType,
    referer: opts.referer,
    userAgent: opts.userAgent,
    detectedAt: Date.now(),
  });
  if (list.length > MAX_STREAMS_PER_TAB) {
    list.length = MAX_STREAMS_PER_TAB;
  }
  tabStreams.set(tabId, list);
  persistSoon();
  await updateBadge(tabId);
}

export async function enrichStreamsTitleForTab(
  tabId: number,
  rawTitle?: string | null,
  pageUrl?: string | null
): Promise<void> {
  if (tabId < 0) return;
  const cleaned = cleanPageTitle(rawTitle);
  if (!cleaned && !pageUrl) return;
  await ensureHydrated();
  const list = tabStreams.get(tabId);
  if (!list || list.length === 0) return;
  let changed = false;
  for (const s of list) {
    if (cleaned && !s.pageTitle) {
      s.pageTitle = cleaned;
      changed = true;
    }
    if (pageUrl && !s.pageUrl) {
      s.pageUrl = pageUrl;
      changed = true;
    }
  }
  if (changed) {
    persistSoon();
  }
}

export async function getStreamsForTab(tabId: number): Promise<SniffedStream[]> {
  await ensureHydrated();
  return [...(tabStreams.get(tabId) ?? [])];
}

export async function clearStreamsForTab(tabId: number): Promise<void> {
  await ensureHydrated();
  tabStreams.delete(tabId);
  persistSoon();
  await updateBadge(tabId);
}

export async function updateBadge(tabId: number): Promise<void> {
  const count = tabStreams.get(tabId)?.length ?? 0;
  try {
    await chrome.action.setBadgeText({
      tabId,
      text: count > 0 ? (count > 99 ? "99+" : String(count)) : "",
    });
    if (count > 0) {
      await chrome.action.setBadgeBackgroundColor({ tabId, color: "#3b82f6" });
    }
  } catch {
    // Tab may already be closed
  }
}
