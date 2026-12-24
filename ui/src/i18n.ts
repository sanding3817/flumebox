import { invokeCmd } from "./ipc";
import {
  effect,
  languagePack,
  setLanguagePack,
  setLanguagePacks,
} from "./state";

function interpolate(
  template: string,
  vars: Record<string, string | number> | null,
): string {
  let result = template;
  if (vars) {
    for (const [k, v] of Object.entries(vars)) {
      result = result.replaceAll(`{${k}}`, String(v));
    }
  }
  return result;
}

export function t(
  key: string,
  vars: Record<string, string | number> | null = null,
): string | null {
  const raw = languagePack.value.dict[key];
  if (typeof raw !== "string") return null;
  return interpolate(raw, vars);
}

export function tf(
  key: string,
  fallback: string,
  vars: Record<string, string | number> | null = null,
): string {
  return t(key, vars) ?? interpolate(fallback, vars);
}

export async function populateLanguageSelector(): Promise<void> {
  try {
    const packs = await invokeCmd("list_languages");
    if (Array.isArray(packs) && packs.length > 0) {
      setLanguagePacks(packs);
    }
  } catch {
    // Keep existing packs if listing fails
  }
}

export async function loadAndApplyLanguage(code?: string): Promise<void> {
  try {
    const langCode = code || "ko";
    const dict = await invokeCmd("load_language_pack", { code: langCode });
    if (dict && typeof dict === "object") {
      setLanguagePack(langCode, dict);
    }
  } catch {
    // Keep current dictionary if pack loading fails
  }
}

export function initI18n(): () => void {
  return effect(() => {
    document.documentElement.lang = languagePack.value.code || "ko";
  });
}
