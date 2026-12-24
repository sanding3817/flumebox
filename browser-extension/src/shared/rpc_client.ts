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
  const baseUrl = normalizeBaseUrl(override?.rpcUrl ?? settings.rpcUrl);
  const token = (override?.rpcToken ?? settings.rpcToken).trim();
  if (!token) {
    return { ok: false, error: "인증 토큰 미입력 (앱 설정 > Tools에서 복사)" };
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
      return { ok: false, error: "인증 토큰 불일치 (401)" };
    }
    if (!resp.ok) {
      return { ok: false, error: `HTTP ${resp.status}` };
    }
    const body = (await resp.json()) as HealthResponse;
    return { ok: body.status === "ok", appVersion: body.app_version };
  } catch {
    return { ok: false, error: "앱 미실행 또는 연결 불가" };
  }
}

export async function callRpc<T>(
  method: string,
  params: Record<string, unknown> | object
): Promise<T> {
  const settings = await loadSettings();
  const baseUrl = normalizeBaseUrl(settings.rpcUrl);
  const token = settings.rpcToken.trim();
  if (!token) {
    throw new Error("인증 토큰이 설정되지 않았습니다. 앱 설정 > Tools에서 연동 정보를 복사해 붙여넣으세요.");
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
    throw new Error("인증 실패 (401): RPC 토큰을 다시 확인하세요.");
  }
  if (!resp.ok) {
    throw new Error(`로컬 RPC 오류 (HTTP ${resp.status})`);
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
