import type { ExtLanguageSetting } from "./i18n";
import type { QualityPreset } from "./protocol";

export interface ExtensionSettings {
  rpcUrl: string;
  rpcToken: string;
  language: ExtLanguageSetting;
  defaultQuality: QualityPreset;
  defaultAccountRange: number;
  siteCookieAutoSync: Record<string, boolean>;
}

export const DEFAULT_SETTINGS: ExtensionSettings = {
  rpcUrl: "http://127.0.0.1:18765",
  rpcToken: "",
  language: "auto",
  defaultQuality: "inherit",
  defaultAccountRange: 50,
  siteCookieAutoSync: {},
};

const STORAGE_KEY = "cmd_ext_settings_v1";

export function normalizeBaseUrl(raw: string): string {
  const trimmed = (raw || "").trim().replace(/\/+$/, "");
  if (!trimmed) return DEFAULT_SETTINGS.rpcUrl;
  return trimmed.replace(/\/rpc$/i, "");
}

export async function loadSettings(): Promise<ExtensionSettings> {
  const data = await chrome.storage.local.get(STORAGE_KEY);
  const stored = (data?.[STORAGE_KEY] ?? {}) as Partial<ExtensionSettings>;
  return {
    rpcUrl: normalizeBaseUrl(stored.rpcUrl || DEFAULT_SETTINGS.rpcUrl),
    rpcToken: (stored.rpcToken || "").trim(),
    language: stored.language || DEFAULT_SETTINGS.language,
    defaultQuality: stored.defaultQuality || "inherit",
    defaultAccountRange:
      typeof stored.defaultAccountRange === "number" ? stored.defaultAccountRange : 50,
    siteCookieAutoSync: { ...(stored.siteCookieAutoSync || {}) },
  };
}

export async function saveSettings(
  patch: Partial<ExtensionSettings>
): Promise<ExtensionSettings> {
  const current = await loadSettings();
  const next: ExtensionSettings = {
    rpcUrl:
      patch.rpcUrl !== undefined ? normalizeBaseUrl(patch.rpcUrl) : current.rpcUrl,
    rpcToken:
      patch.rpcToken !== undefined ? patch.rpcToken.trim() : current.rpcToken,
    language: patch.language ?? current.language,
    defaultQuality: patch.defaultQuality ?? current.defaultQuality,
    defaultAccountRange:
      patch.defaultAccountRange !== undefined
        ? patch.defaultAccountRange
        : current.defaultAccountRange,
    siteCookieAutoSync: patch.siteCookieAutoSync ?? current.siteCookieAutoSync,
  };
  await chrome.storage.local.set({ [STORAGE_KEY]: next });
  return next;
}

export function getHostKey(rawUrl: string): string {
  try {
    return new URL(rawUrl).hostname.toLowerCase().replace(/^www\./, "");
  } catch {
    return "";
  }
}

export async function isCookieAutoSyncEnabled(rawUrl: string): Promise<boolean> {
  const host = getHostKey(rawUrl);
  if (!host) return false;
  const settings = await loadSettings();
  if (Object.prototype.hasOwnProperty.call(settings.siteCookieAutoSync, host)) {
    return Boolean(settings.siteCookieAutoSync[host]);
  }
  // Default ON as specified
  return true;
}

export async function setCookieAutoSyncForSite(
  rawUrl: string,
  enabled: boolean
): Promise<void> {
  const host = getHostKey(rawUrl);
  if (!host) return;
  const settings = await loadSettings();
  settings.siteCookieAutoSync[host] = enabled;
  await saveSettings({ siteCookieAutoSync: settings.siteCookieAutoSync });
}
