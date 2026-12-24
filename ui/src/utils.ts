import { convertFileSrc } from "./ipc";
import type {
  AudioQuality,
  CloseBehavior,
  ConflictPolicy,
  CookieProfileSummary,
  CookieSource,
  CookieStatus,
  EmojiPolicy,
  EngineKind,
  FfmpegPreset,
  FilenamePolicy,
  ForbiddenCharPolicy,
  GalleryDlUpdateChannel,
  JobControlAction,
  PreferredCodec,
  QualityPreset,
  ScheduleIntervalKind,
  ScheduleKind,
  YtDlpUpdateChannel,
} from "./types/protocol";

export function formatError(err: unknown): string {
  if (err instanceof Error) return err.message;
  return String(err);
}

export function fmtBytes(bytes: number | null | undefined): string {
  if (bytes == null || Number.isNaN(bytes) || bytes <= 0) return "-";
  const u = ["B", "KB", "MB", "GB"];
  let v = Number(bytes);
  let i = 0;
  while (v >= 1024 && i < u.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v.toFixed(v >= 100 || i === 0 ? 0 : 1)} ${u[i]}`;
}

export function fmtSpeed(bps: number | null | undefined): string {
  if (bps == null || Number.isNaN(bps) || bps <= 0) return "";
  return `${fmtBytes(bps)}/s`;
}

export function fmtEta(sec: number | null | undefined): string {
  if (sec == null || Number.isNaN(sec)) return "";
  const s = Math.max(0, Math.floor(sec));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const r = s % 60;
  if (h > 0) {
    return `${h}:${String(m).padStart(2, "0")}:${String(r).padStart(2, "0")} 남음`;
  }
  return `${String(m).padStart(2, "0")}:${String(r).padStart(2, "0")} 남음`;
}

export function fmtDurationHms(sec: number | null | undefined): string {
  const s = Math.max(0, Math.floor(Number(sec) || 0));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const r = s % 60;
  return `${String(h).padStart(2, "0")}:${String(m).padStart(2, "0")}:${String(r).padStart(2, "0")}`;
}

export function fmtBitrate(bps: number | null | undefined): string {
  if (bps == null || Number.isNaN(bps) || bps <= 0) return "";
  if (bps >= 1_000_000) return `${(bps / 1_000_000).toFixed(1)} Mbps`;
  if (bps >= 1_000) return `${Math.round(bps / 1_000)} kbps`;
  return `${Math.round(bps)} bps`;
}

export function resolveThumbSrc(raw: string | null | undefined): string {
  if (!raw) return "";
  if (
    /^https?:\/\//i.test(raw) ||
    raw.startsWith("data:") ||
    raw.startsWith("asset:") ||
    raw.startsWith("http://asset.localhost") ||
    raw.startsWith("https://asset.localhost")
  ) {
    return raw;
  }
  return convertFileSrc(raw);
}

export function fmtCookieExpiry(
  c: CookieProfileSummary | null | undefined,
): string {
  const iso =
    c?.representative_expiry || c?.latest_expiry || c?.earliest_expiry;
  if (!iso) {
    return c?.status === "Valid" ? "세션 쿠키" : "-";
  }
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  return d.toLocaleDateString("ko-KR");
}

export function cookieStatusBadgeClass(status: CookieStatus): string {
  if (status === "Valid") return "badge-st-completed";
  if (status === "ExpiringSoon") return "badge-quality";
  return "badge-st-failed";
}

export function extractUrls(raw: string): string[] {
  return String(raw || "")
    .split(/\r?\n|\s+/)
    .map((s) => s.trim())
    .filter((s) => /^https?:\/\/\S+$/i.test(s));
}

export function parentDirOf(filePath: string | null | undefined): string {
  if (!filePath) return "";
  const idx = Math.max(filePath.lastIndexOf("\\"), filePath.lastIndexOf("/"));
  return idx > 0 ? filePath.slice(0, idx) : filePath;
}

export function isRecord(v: unknown): v is Record<string, unknown> {
  return typeof v === "object" && v !== null && !Array.isArray(v);
}

export function parseEngineKind(v: string): EngineKind | null {
  if (
    v === "yt-dlp" ||
    v === "gallery-dl" ||
    v === "custom_cli" ||
    v === "streamlink"
  ) {
    return v;
  }
  return null;
}

export function parseQualityPreset(
  v: string,
  fallback: QualityPreset = "inherit",
): QualityPreset {
  switch (v) {
    case "inherit":
    case "best":
    case "p2160":
    case "p1440":
    case "p1080":
    case "p720":
    case "p480":
    case "audio_only":
    case "custom":
      return v;
    default:
      return fallback;
  }
}

export function parsePreferredCodec(v: string): PreferredCodec | null {
  if (v === "auto" || v === "h264_mp4" || v === "av1" || v === "vp9") {
    return v;
  }
  return null;
}

export function parseAudioQuality(v: string): AudioQuality | null {
  if (v === "best" || v === "aac_m4a" || v === "abr128" || v === "abr64") {
    return v;
  }
  return null;
}

export function parseFfmpegPreset(v: string): FfmpegPreset | null {
  if (
    v === "none" ||
    v === "mp4_faststart" ||
    v === "remux_mkv" ||
    v === "extract_audio_mp3" ||
    v === "custom"
  ) {
    return v;
  }
  return null;
}

export function parseControlAction(v: string): JobControlAction | null {
  switch (v) {
    case "pause":
    case "resume":
    case "graceful_stop":
    case "force_kill":
    case "retry":
    case "check_updates":
      return v;
    default:
      return null;
  }
}

export function parseYtDlpChannel(
  v: string,
  fallback: YtDlpUpdateChannel = "nightly",
): YtDlpUpdateChannel {
  if (v === "stable" || v === "nightly" || v === "master") return v;
  return fallback;
}

export function parseGalleryDlChannel(
  v: string,
  fallback: GalleryDlUpdateChannel = "stable",
): GalleryDlUpdateChannel {
  if (v === "stable" || v === "nightly") return v;
  return fallback;
}

export function parseCloseBehavior(
  v: string,
  fallback: CloseBehavior = "ask",
): CloseBehavior {
  if (v === "ask" || v === "minimize_to_tray" || v === "exit") return v;
  return fallback;
}

export function parseCookieSource(v: string): CookieSource {
  if (v === "custom" || v === "none") return v;
  return "inherit_global";
}

export function parseScheduleKind(v: string): ScheduleKind {
  return v === "periodic_sync" ? "periodic_sync" : "live_watch";
}

export function parseScheduleIntervalKind(v: string): ScheduleIntervalKind {
  if (v === "daily" || v === "weekly") return v;
  return "interval_minutes";
}

export function isEmojiPolicy(v: string): EmojiPolicy {
  if (v === "remove" || v === "replace_underscore") return v;
  return "keep";
}

export function isForbiddenCharPolicy(v: string): ForbiddenCharPolicy {
  if (v === "underscore" || v === "remove") return v;
  return "fullwidth";
}

export function isConflictPolicy(v: string): ConflictPolicy {
  if (v === "auto_rename" || v === "overwrite") return v;
  return "skip";
}

export function splitImpersonate(
  raw: string | null | undefined,
  allowInherit: boolean,
): { mode: string; custom: string } {
  const presets = allowInherit
    ? ["", "none", "chrome", "edge", "safari"]
    : ["", "chrome", "edge", "safari"];
  const v = (raw || "").trim();
  if (presets.includes(v)) {
    return { mode: v, custom: "" };
  }
  return { mode: "custom", custom: v };
}

export function resolveImpersonate(mode: string, custom: string): string | null {
  if (mode === "custom") {
    return custom.trim() || null;
  }
  return mode || null;
}

export function insertTokenAtCursor(
  el: HTMLInputElement | HTMLTextAreaElement | null,
  token: string,
  apply: (next: string) => void,
): void {
  if (!el) return;
  const start = el.selectionStart ?? el.value.length;
  const end = el.selectionEnd ?? el.value.length;
  const next = el.value.slice(0, start) + token + el.value.slice(end);
  apply(next);
  requestAnimationFrame(() => {
    el.focus();
    el.setSelectionRange(start + token.length, start + token.length);
  });
}

export const FOLDER_PRESETS = [
  "{site}/{playlist_or_uploader}",
  "{site}/{uploader}/{playlist}",
  "{site}/{uploader}",
  "{site}",
] as const;

export const FILENAME_PRESETS = [
  "{date}_{title}_[{id}]",
  "[{uploader}] {title} [{id}]",
  "{title}_[{id}]",
  "{uploader} - {title}",
] as const;

export function presetValueOf(
  tpl: string,
  presets: readonly string[],
): string {
  return presets.includes(tpl) ? tpl : "custom";
}

export const SAMPLE_TITLE = '샘플 채널 - 예시 영상 🎵 "라이브" 🎤 / Full:Ver';
const FULLWIDTH_MAP: Record<string, string> = {
  "\\": "＼",
  "/": "／",
  ":": "：",
  "*": "＊",
  "?": "？",
  '"': "＂",
  "<": "＜",
  ">": "＞",
  "|": "｜",
};
const EMOJI_RE =
  /[\u{1F300}-\u{1FAFF}\u{2600}-\u{27BF}\u{2300}-\u{23FF}\u{2B00}-\u{2BFF}\u{FE0E}\u{FE0F}\u{200D}\u{20E3}]/gu;

export function sanitizePreviewSegment(
  input: string,
  maxLen: number,
  emojiPolicy: EmojiPolicy,
  forbiddenPolicy: ForbiddenCharPolicy,
): string {
  let s = String(input || "");
  if (emojiPolicy === "remove") s = s.replace(EMOJI_RE, "");
  else if (emojiPolicy === "replace_underscore") s = s.replace(EMOJI_RE, "_");

  if (forbiddenPolicy === "fullwidth") {
    s = s.replace(/[\\/:*?"<>|]/g, (ch) => FULLWIDTH_MAP[ch] || ch);
  } else if (forbiddenPolicy === "underscore") {
    s = s.replace(/[\\/:*?"<>|]/g, "_").replace(/_+/g, "_");
  } else if (forbiddenPolicy === "remove") {
    s = s.replace(/[\\/:*?"<>|]/g, "");
  }
  s = s.trim().replace(/[.\s]+$/, "");
  const limit = Math.min(200, Math.max(30, Number(maxLen) || 120));
  return Array.from(s).slice(0, limit).join("").replace(/[.\s]+$/, "");
}

export function renderPolicyPreview(
  policy: FilenamePolicy,
  siteLabel = "YouTube",
  playlist: string | null = null,
  mediaKind: "image" | "video" = "video",
): string {
  const cleanSite = sanitizePreviewSegment(
    siteLabel,
    80,
    policy.emoji_policy,
    policy.forbidden_char_policy,
  );
  const cleanUploader = sanitizePreviewSegment(
    "SampleChannel",
    80,
    policy.emoji_policy,
    policy.forbidden_char_policy,
  );
  const cleanPlaylist = playlist
    ? sanitizePreviewSegment(
        playlist,
        80,
        policy.emoji_policy,
        policy.forbidden_char_policy,
      )
    : "";
  const plOrUp = cleanPlaylist || cleanUploader;
  const cleanTitle = sanitizePreviewSegment(
    SAMPLE_TITLE,
    policy.max_title_length,
    policy.emoji_policy,
    policy.forbidden_char_policy,
  );
  const folderSegs = (policy.folder_template || "")
    .replaceAll("\\", "/")
    .split("/")
    .map((s) => s.trim())
    .filter(Boolean)
    .map((seg) =>
      seg
        .replaceAll("{site}", cleanSite)
        .replaceAll("{playlist_or_uploader}", plOrUp)
        .replaceAll("{uploader}", cleanUploader)
        .replaceAll("{playlist}", cleanPlaylist)
        .replaceAll("{subcategory}", "posts")
        .trim(),
    )
    .filter(Boolean);
  if (policy.split_media_folders) {
    folderSegs.push(mediaKind === "image" ? "Images" : "Videos");
  }
  const ext = mediaKind === "image" ? "jpg" : "mp4";
  const name = (policy.filename_template || "{date}_{title}_[{id}]")
    .replaceAll("{site}", cleanSite)
    .replaceAll("{playlist_or_uploader}", plOrUp)
    .replaceAll("{uploader}", cleanUploader)
    .replaceAll("{playlist}", cleanPlaylist)
    .replaceAll("{subcategory}", "posts")
    .replaceAll("{title}", cleanTitle)
    .replaceAll("{id}", "SampleID123")
    .replaceAll("{date}", "20261224")
    .replaceAll("{num}", "01")
    .replaceAll(".{ext}", "")
    .replaceAll("{ext}", ext);
  const full = `${name}${policy.filename_suffix || ""}.${ext}`;
  return folderSegs.length ? `${folderSegs.join("/")}/${full}` : full;
}

export function renderPolicyPreviewLines(
  policy: FilenamePolicy,
  siteLabel: string,
): string {
  const tpl = policy.folder_template || "";
  if (policy.split_media_folders) {
    const img = renderPolicyPreview(policy, siteLabel, null, "image");
    const vid = renderPolicyPreview(policy, siteLabel, null, "video");
    return `사진: ${img}\n영상: ${vid}`;
  }
  const single = renderPolicyPreview(policy, siteLabel, null, "video");
  if (tpl.includes("{playlist}") || tpl.includes("{playlist_or_uploader}")) {
    const pl = renderPolicyPreview(
      policy,
      siteLabel,
      "J-POP 플레이리스트",
      "video",
    );
    return `단일: ${single}\n플리: ${pl}`;
  }
  return single;
}

/**
 * Splits a CLI argument string respecting single and double quotes,
 * e.g. `--twitch-api-header "Authorization=OAuth xyz"` ->
 * `["--twitch-api-header", "Authorization=OAuth xyz"]`.
 */
export function parseShellArgs(input: string): string[] {
  const args: string[] = [];
  let current = "";
  let quote: '"' | "'" | null = null;
  let hasToken = false;

  for (let i = 0; i < input.length; i += 1) {
    const ch = input[i];
    if (quote) {
      if (ch === "\\" && quote === '"' && i + 1 < input.length) {
        const next = input[i + 1];
        if (next === '"' || next === "\\") {
          current += next;
          i += 1;
          continue;
        }
      }
      if (ch === quote) {
        quote = null;
      } else {
        current += ch;
      }
      hasToken = true;
    } else if (ch === '"' || ch === "'") {
      quote = ch;
      hasToken = true;
    } else if (/\s/.test(ch)) {
      if (hasToken) {
        args.push(current);
        current = "";
        hasToken = false;
      }
    } else {
      current += ch;
      hasToken = true;
    }
  }
  if (hasToken) {
    args.push(current);
  }
  return args;
}

/** Formats CLI arguments back into a single editable line, quoting args with whitespace. */
export function formatShellArgs(args: readonly string[]): string {
  return args
    .map((arg) => {
      if (!arg) return '""';
      if (/[\s"']/.test(arg)) {
        return `"${arg.replace(/\\/g, "\\\\").replace(/"/g, '\\"')}"`;
      }
      return arg;
    })
    .join(" ");
}
