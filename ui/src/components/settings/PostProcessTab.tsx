import { tf } from "../../i18n";
import type { GlobalDefaults } from "../../types/protocol";
import {
  parseAudioQuality,
  parseFfmpegPreset,
  parsePreferredCodec,
  parseQualityPreset,
} from "../../utils";

export interface PostProcessTabProps {
  draft: GlobalDefaults;
  patchDraft: (patch: Partial<GlobalDefaults>) => void;
}

export function PostProcessTab({ draft, patchDraft }: PostProcessTabProps) {
  const validPreset =
    draft.default_ffmpeg_preset === "none" ||
    draft.default_ffmpeg_preset === "mp4_faststart" ||
    draft.default_ffmpeg_preset === "remux_mkv"
      ? draft.default_ffmpeg_preset
      : "none";

  return (
    <div class="settings-tab-panel" id="settings-tab-post">
      <div class="section-box">
        <strong style={{ display: "block", marginBottom: "8px" }}>
          {tf("post.quality_section", "기본 화질 & 원본 음원 (yt-dlp)")}
        </strong>
        <div class="form-grid">
          <label class="field-row">
            <span class="field-label">
              {tf("post.quality", "기본 화질 프리셋")}
            </span>
            <select
              id="set-quality"
              value={draft.default_quality_preset || "best"}
              onChange={(e) =>
                patchDraft({
                  default_quality_preset: parseQualityPreset(
                    e.currentTarget.value,
                    "best",
                  ),
                })
              }
            >
              <option value="best">{tf("top.q.best", "최고화질 (Best)")}</option>
              <option value="p2160">
                {tf("top.q.p2160", "4K (2160p 이하)")}
              </option>
              <option value="p1440">{tf("top.q.p1440", "1440p 이하")}</option>
              <option value="p1080">{tf("top.q.p1080", "1080p 이하")}</option>
              <option value="p720">{tf("top.q.p720", "720p 이하")}</option>
              <option value="p480">{tf("top.q.p480", "480p 이하")}</option>
              <option value="audio_only">
                {tf("top.q.audio_only", "음원만 (원본 그대로)")}
              </option>
            </select>
          </label>
          <label class="field-row">
            <span class="field-label">
              {tf(
                "post.codec",
                "기본 선호 코덱 (스트림 선택 · 재인코딩 없음)",
              )}
            </span>
            <select
              id="set-codec"
              value={draft.default_preferred_codec || "auto"}
              onChange={(e) =>
                patchDraft({
                  default_preferred_codec:
                    parsePreferredCodec(e.currentTarget.value) ?? "auto",
                })
              }
            >
              <option value="auto">
                {tf("top.opt.codec_auto", "자동 (제한 없음)")}
              </option>
              <option value="h264_mp4">H.264 + MP4</option>
              <option value="av1">AV1</option>
              <option value="vp9">VP9</option>
            </select>
          </label>
          <label class="field-row span-2">
            <span class="field-label">
              {tf(
                "post.audio_quality",
                "기본 음질 (원본 오디오 스트림 선택 · 재인코딩 없음)",
              )}
            </span>
            <select
              id="set-audio-quality"
              value={draft.default_audio_quality || "best"}
              onChange={(e) =>
                patchDraft({
                  default_audio_quality:
                    parseAudioQuality(e.currentTarget.value) ?? "best",
                })
              }
            >
              <option value="best">
                최고 음질 (원본 최고 비트레이트 · 기본)
              </option>
              <option value="aac_m4a">M4A / AAC 호환성 우선 (원본 AAC)</option>
              <option value="abr128">표준 음질 (~128 kbps 원본)</option>
              <option value="abr64">절약 음질 (~64 kbps 원본 · 음성/강의)</option>
            </select>
          </label>
        </div>
        <div class="meta-dim" style={{ marginTop: "8px" }}>
          {tf(
            "post.audio_hint",
            "유튜브 등 다중 음질 스트림을 제공하는 사이트에서 재인코딩 없이 원하는 원본 오디오 스트림(Opus/AAC)을 직접 선택합니다.",
          )}
        </div>
      </div>

      <div class="section-box" style={{ marginBottom: 0 }}>
        <strong style={{ display: "block", marginBottom: "8px" }}>
          {tf("post.remux_section", "무손실 리먹싱 (FFmpeg)")}
        </strong>
        <div class="form-grid">
          <label class="field-row span-2">
            <span class="field-label">
              {tf("post.remux_preset", "기본 리먹싱 프리셋")}
            </span>
            <select
              id="set-preset"
              value={validPreset}
              onChange={(e) =>
                patchDraft({
                  default_ffmpeg_preset:
                    parseFfmpegPreset(e.currentTarget.value) ?? "none",
                })
              }
            >
              <option value="none">원본 그대로 저장 (리먹싱 없음 · 기본)</option>
              <option value="mp4_faststart">MP4 리먹싱 (faststart · 무손실)</option>
              <option value="remux_mkv">MKV 리먹싱 (무손실)</option>
            </select>
          </label>
        </div>
        <div class="meta-dim" style={{ marginTop: "8px" }}>
          {tf(
            "post.remux_hint",
            "재인코딩은 수행하지 않으며, 리먹싱 선택 시에도 -c copy로 화질·음질 손실 없이 컨테이너만 정리합니다. 이미지 파일은 자동 건너뛰며, 라이브 녹화(fMP4)는 원본 모드에서도 타임스탬프가 00:00:00으로 자동 정리됩니다.",
          )}
        </div>
      </div>
    </div>
  );
}
