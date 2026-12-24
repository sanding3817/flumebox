import { extT, resolveExtLanguage } from "./i18n";
import {
  PROTOCOL_VERSION,
  type EnqueueDownloadRequest,
  type EnqueueDownloadResponse,
  type HealthResponse,
  type InspectUrlRequest,
  type InspectUrlResponse,
  type RpcRequest,
  type RpcResponse,
  type SyncBrowserCookiesRequest,
  type SyncBrowserCookiesResponse,
} from "./protocol";
import { loadSettings, normalizeBaseUrl } from "./storage";

function makeRequestId(): string {
  if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
    return crypto.randomUUID();
  }
  return `${Date.now()}-${Math.random().toString(16).slice(2)}`;
}

async function fetchWithTimeout(
  url: string,
  init: RequestInit,
  timeoutMs = 5000
): Promise<Response> {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), timeoutMs);
  try {
    return await fetch(url, { ...init, signal: controller.signal });
  } finally {
    clearTimeout(timer);
  }
}

export async function checkHealth(override?: {
  rpcUrl?: string;
  rpcToken?: string;
}): Promise<{ ok: boolean; appVersion?: string; error?: string }> {
  const settings = await loadSettings();
  const lang = resolveExtLanguage(settings.language);
  const baseUrl = normalizeBaseUrl(override?.rpcUrl ?? settings.rpcUrl);
  const token = (override?.rpcToken ?? settings.rpcToken).trim();
  if (!token) {
    return { ok: false, error: extT(lang, "rpc.no_token_short") };
  }
  try {
    const resp = await fetchWithTimeout(
      `${baseUrl}/health`,
      {
        method: "GET",
        headers: { Authorization: `Bearer ${token}` },
      },
      2500
    );
    if (resp.status === 401) {
      return { ok: false, error: extT(lang, "rpc.token_401") };
    }
    if (!resp.ok) {
      return { ok: false, error: `HTTP ${resp.status}` };
    }
    const body = (await resp.json()) as HealthResponse;
    return { ok: body.status === "ok", appVersion: body.app_version };
  } catch {
    return { ok: false, error: extT(lang, "rpc.offline") };
  }
}

export async function callRpc<T>(
  method: string,
  params: Record<string, unknown> | object
): Promise<T> {
  const settings = await loadSettings();
  const lang = resolveExtLanguage(settings.language);
  const baseUrl = normalizeBaseUrl(settings.rpcUrl);
  const token = settings.rpcToken.trim();
  if (!token) {
    throw new Error(extT(lang, "rpc.no_token_full"));
  }

  const req: RpcRequest = {
    v: PROTOCOL_VERSION,
    id: makeRequestId(),
    method,
    params,
  };

  const resp = await fetchWithTimeout(
    `${baseUrl}/rpc`,
    {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        Authorization: `Bearer ${token}`,
      },
      body: JSON.stringify(req),
    },
    15000
  );

  if (resp.status === 401) {
    throw new Error(extT(lang, "rpc.auth_fail_401"));
  }
  if (!resp.ok) {
    throw new Error(extT(lang, "rpc.http_err", { status: resp.status }));
  }
  const rpcResp = (await resp.json()) as RpcResponse<T>;
  if (rpcResp.error) {
    throw new Error(`[${rpcResp.error.code}] ${rpcResp.error.message}`);
  }
  return rpcResp.result as T;
}

export async function inspectUrl(
  req: InspectUrlRequest
): Promise<InspectUrlResponse> {
  return callRpc<InspectUrlResponse>("inspect_url", { v: PROTOCOL_VERSION, ...req });
}

export async function enqueueDownload(
  req: EnqueueDownloadRequest
): Promise<EnqueueDownloadResponse> {
  return callRpc<EnqueueDownloadResponse>("enqueue_download", {
    v: PROTOCOL_VERSION,
    ...req,
  });
}

export async function syncBrowserCookies(
  req: SyncBrowserCookiesRequest
): Promise<SyncBrowserCookiesResponse> {
  return callRpc<SyncBrowserCookiesResponse>("sync_browser_cookies", {
    v: PROTOCOL_VERSION,
    ...req,
  });
}
