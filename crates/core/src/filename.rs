use std::fs;
use std::path::{Path, PathBuf};

use crate::protocol::{ConflictPolicy, EmojiPolicy, FilenamePolicy, ForbiddenCharPolicy};

/// Returns true for common Unicode emoji code points and modifiers/ZWJ sequences.
pub fn is_emoji(c: char) -> bool {
    let cp = c as u32;
    matches!(
        cp,
        0x1F300..=0x1FAFF
            | 0x2600..=0x27BF
            | 0x2300..=0x23FF
            | 0x2B00..=0x2BFF
            | 0xFE0E..=0xFE0F
            | 0x200D
            | 0x20E3
            | 0x1F1E6..=0x1F1FF
    )
}

fn map_forbidden_char(c: char, policy: ForbiddenCharPolicy) -> Option<char> {
    let fullwidth = match c {
        '\\' => '＼',
        '/' => '／',
        ':' => '：',
        '*' => '＊',
        '?' => '？',
        '"' => '＂',
        '<' => '＜',
        '>' => '＞',
        '|' => '｜',
        _ => return Some(c),
    };
    match policy {
        ForbiddenCharPolicy::Fullwidth => Some(fullwidth),
        ForbiddenCharPolicy::Underscore => Some('_'),
        ForbiddenCharPolicy::Remove => None,
    }
}

/// Sanitizes a single filename or folder segment according to emoji, forbidden-char,
/// and max-length policies (always safe for Windows paths).
pub fn sanitize_segment(
    input: &str,
    max_len: usize,
    emoji_policy: EmojiPolicy,
    forbidden_policy: ForbiddenCharPolicy,
) -> String {
    let mut out = String::with_capacity(input.len());
    for c in input.chars() {
        if c.is_control() {
            continue;
        }
        if is_emoji(c) {
            match emoji_policy {
                EmojiPolicy::Keep => out.push(c),
                EmojiPolicy::Remove => continue,
                EmojiPolicy::ReplaceUnderscore => {
                    if !out.ends_with('_') {
                        out.push('_');
                    }
                }
            }
            continue;
        }
        if let Some(mapped) = map_forbidden_char(c, forbidden_policy) {
            if mapped == '_' && out.ends_with('_') && matches!(forbidden_policy, ForbiddenCharPolicy::Underscore) {
                continue;
            }
            out.push(mapped);
        }
    }

    let trimmed = out.trim().trim_end_matches(['.', ' ']).trim();
    let limit = max_len.clamp(30, 200);
    if trimmed.chars().count() > limit {
        trimmed
            .chars()
            .take(limit)
            .collect::<String>()
            .trim_end_matches(['.', ' '])
            .to_string()
    } else {
        trimmed.to_string()
    }
}

/// Resolves the static directory prefix of `folder_template` (stopping at the first
/// remaining dynamic token such as `{uploader}`) for creating `output_dir`.
pub fn static_folder_prefix(folder_template: &str, site_label: &str) -> Vec<String> {
    let clean_site = sanitize_segment(
        site_label,
        80,
        EmojiPolicy::Remove,
        ForbiddenCharPolicy::Underscore,
    );
    let replaced = folder_template
        .replace('\\', "/")
        .replace("{site}", if clean_site.is_empty() { "Media" } else { &clean_site });

    replaced
        .split('/')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .take_while(|seg| !seg.contains('{') && !seg.contains("%("))
        .map(|seg| {
            sanitize_segment(seg, 80, EmojiPolicy::Remove, ForbiddenCharPolicy::Fullwidth)
        })
        .filter(|s| !s.is_empty())
        .collect()
}

/// Renders `folder_template` into a `yt-dlp` output path prefix (always ending with `/`
/// when non-empty) so `-o` can safely hold dynamic tokens like playlist/channel names.
///
/// Standalone `{playlist}` segments use `%(playlist_title&{}/|)s` so single videos
/// never create an empty or `NA` directory.
pub fn render_ytdlp_folder_template(folder_template: &str, site_label: &str) -> String {
    let clean_site = sanitize_segment(
        site_label,
        80,
        EmojiPolicy::Remove,
        ForbiddenCharPolicy::Underscore,
    );
    let site_val = if clean_site.is_empty() {
        "Media"
    } else {
        &clean_site
    };

    let mut out = String::new();
    for seg in folder_template
        .replace('\\', "/")
        .split('/')
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if seg == "{playlist}" {
            // Includes trailing slash ONLY when playlist_title is non-empty
            out.push_str("%(playlist_title&{}/|)s");
        } else {
            let mapped = seg
                .replace("{site}", site_val)
                .replace(
                    "{playlist_or_uploader}",
                    "%(playlist_title,channel,uploader|Unknown)s",
                )
                .replace("{uploader}", "%(channel,uploader|Unknown)s")
                .replace("{playlist}", "%(playlist_title|)s")
                .replace("{subcategory}", "%(extractor_key|media)s")
                .replace("{date}", "%(upload_date|00000000)s")
                .replace("{id}", "%(id)s");
            out.push_str(&mapped);
            out.push('/');
        }
    }
    out
}

/// Extracts the target profile username directly from a profile URL (e.g.
/// `https://www.instagram.com/iimurayuna/` -> `Some("iimurayuna")`) so collaborative
/// or retweeted posts appearing on that profile never scatter into co-author folders.
pub fn extract_profile_account_from_url(url_str: &str, extractor: &str) -> Option<String> {
    let parsed = url::Url::parse(url_str.trim()).ok()?;
    let segs: Vec<&str> = parsed
        .path_segments()?
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if segs.is_empty() {
        return None;
    }

    match extractor.trim().to_ascii_lowercase().as_str() {
        "instagram" => {
            let first = segs[0];
            let first_lower = first.to_ascii_lowercase();
            // `/stories/<username>/...` (excluding `/stories/highlights/...`)
            if first_lower == "stories" {
                let candidate = *segs.get(1)?;
                if candidate.eq_ignore_ascii_case("highlights") {
                    return None;
                }
                return sanitize_account_segment(candidate);
            }
            const RESERVED: &[&str] = &[
                "p", "reel", "reels", "tv", "explore", "accounts", "direct", "s", "a",
                "about", "legal", "developer", "api", "graphql", "tags", "locations",
                "audio", "challenge", "oauth",
            ];
            if RESERVED.contains(&first_lower.as_str()) {
                return None;
            }
            sanitize_account_segment(first)
        }
        "twitter" => {
            let first = segs[0];
            let first_lower = first.to_ascii_lowercase();
            const RESERVED: &[&str] = &[
                "i", "home", "explore", "search", "settings", "messages",
                "notifications", "compose", "hashtag", "intent", "share", "login",
                "signup", "tos", "privacy",
            ];
            if RESERVED.contains(&first_lower.as_str()) {
                return None;
            }
            // Single tweet URLs (`/<user>/status/<id>`) still belong to `<user>`
            sanitize_account_segment(first)
        }
        _ => None,
    }
}

fn sanitize_account_segment(raw: &str) -> Option<String> {
    let cleaned = raw.trim().trim_start_matches('@');
    if cleaned.is_empty() || cleaned.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) {
        return None;
    }
    let s = sanitize_segment(
        cleaned,
        80,
        EmojiPolicy::Remove,
        ForbiddenCharPolicy::Underscore,
    );
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

/// Maps `folder_template` into `gallery-dl`'s `extractor.directory` array segments,
/// using extractor-specific field names where available.
pub fn render_gallerydl_directory_segments(
    folder_template: &str,
    site_label: &str,
) -> Vec<String> {
    render_gallerydl_directory_segments_for_url(folder_template, site_label, "", None)
}

pub fn render_gallerydl_directory_segments_for(
    folder_template: &str,
    site_label: &str,
    extractor: &str,
) -> Vec<String> {
    render_gallerydl_directory_segments_for_url(folder_template, site_label, extractor, None)
}

pub fn render_gallerydl_directory_segments_for_url(
    folder_template: &str,
    site_label: &str,
    extractor: &str,
    source_url: Option<&str>,
) -> Vec<String> {
    let clean_site = sanitize_segment(
        site_label,
        80,
        EmojiPolicy::Remove,
        ForbiddenCharPolicy::Underscore,
    );
    let site_val = if clean_site.is_empty() {
        "Media"
    } else {
        &clean_site
    };

    let ext_lower = extractor.trim().to_ascii_lowercase();
    let pinned_account = source_url.and_then(|u| extract_profile_account_from_url(u, &ext_lower));

    let (up_tok, pl_tok, pl_or_up_tok, sub_tok): (String, &str, String, &str) =
        match ext_lower.as_str() {
            "instagram" => {
                let up = pinned_account
                    .clone()
                    .unwrap_or_else(|| "{user[username]|username}".to_string());
                let pl_or_up = pinned_account
                    .unwrap_or_else(|| "{highlight_title|user[username]|username}".to_string());
                (up, "{highlight_title|subcategory|}", pl_or_up, "{subcategory}")
            }
            "twitter" => {
                let up = pinned_account
                    .unwrap_or_else(|| "{user[name]|author[name]}".to_string());
                (up.clone(), "{subcategory|}", up, "{subcategory|tweets}")
            }
            "pixiv" => (
                "{user[name]|user[id]}".to_string(),
                "{subcategory|}",
                "{user[name]|user[id]}".to_string(),
                "{subcategory|work}",
            ),
            _ => (
                "{user[name]|author[name]|uploader|subcategory}".to_string(),
                "{playlist|album|gallery[title]|}",
                "{playlist|album|user[name]|author[name]|uploader|subcategory}".to_string(),
                "{subcategory|}",
            ),
        };

    let segs: Vec<String> = folder_template
        .replace('\\', "/")
        .split('/')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|seg| {
            // Preserve raw gallery-dl expressions like `{user[name]}`
            if seg.contains('[') && seg.contains(']') {
                return seg.replace("{site}", site_val);
            }
            seg.replace("{site}", site_val)
                .replace("{playlist_or_uploader}", &pl_or_up_tok)
                .replace("{uploader}", &up_tok)
                .replace("{playlist}", pl_tok)
                .replace("{subcategory}", sub_tok)
        })
        .collect();
    if segs.is_empty() {
        vec![String::new()]
    } else {
        segs
    }
}

/// Maps common tokens to `yt-dlp` output template syntax while preserving raw `%(` templates.
pub fn render_ytdlp_output_template(policy: &FilenamePolicy, site_label: &str) -> String {
    render_ytdlp_output_template_for(policy, site_label, false)
}

pub fn render_ytdlp_output_template_for(
    policy: &FilenamePolicy,
    site_label: &str,
    is_audio_only: bool,
) -> String {
    let raw = policy.filename_template.trim();
    let base = if raw.is_empty() {
        let max_len = policy.max_title_length.clamp(30, 200);
        format!("%(upload_date|00000000)s_%(title).{max_len}s_[%(id)s].%(ext)s")
    } else if raw.contains("%(") {
        // Respect raw yt-dlp template verbatim
        raw.to_string()
    } else {
        let max_len = policy.max_title_length.clamp(30, 200);
        let clean_site = sanitize_segment(
            site_label,
            80,
            policy.emoji_policy,
            policy.forbidden_char_policy,
        );
        let mapped = raw
            .replace("{site}", &clean_site)
            .replace("{uploader}", "%(channel,uploader|Unknown)s")
            .replace(
                "{playlist_or_uploader}",
                "%(playlist_title,channel,uploader|Unknown)s",
            )
            .replace("{playlist}", "%(playlist_title|)s")
            .replace("{subcategory}", "%(extractor_key|media)s")
            .replace("{title}", &format!("%(title).{max_len}s"))
            .replace("{id}", "%(id)s")
            .replace("{date}", "%(upload_date|00000000)s")
            .replace("{num}", "%(playlist_index|1)s")
            .replace("{ext}", "%(ext)s");
        if mapped.contains("%(ext)s") {
            mapped
        } else {
            format!("{mapped}.%(ext)s")
        }
    };

    let with_suffix = if policy.filename_suffix.is_empty() {
        base
    } else if let Some(pos) = base.rfind(".%(ext)s") {
        format!(
            "{}{}{}",
            &base[..pos],
            policy.filename_suffix,
            &base[pos..]
        )
    } else {
        format!("{base}{}", policy.filename_suffix)
    };

    let mut folder_prefix = render_ytdlp_folder_template(&policy.folder_template, site_label);
    if policy.split_media_folders && !is_audio_only {
        folder_prefix.push_str("Videos/");
    }
    format!("{folder_prefix}{with_suffix}")
}

pub const IMAGE_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "png", "webp", "gif", "bmp", "avif", "heic", "jfif", "tiff", "tif",
];

pub const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "m4v", "mov", "webm", "mkv", "avi", "flv", "ts", "wmv", "ogv", "3gp",
];

pub fn media_subfolder_for_path(path: &Path) -> Option<&'static str> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())?;
    if IMAGE_EXTENSIONS.contains(&ext.as_str()) {
        Some("Images")
    } else if VIDEO_EXTENSIONS.contains(&ext.as_str()) {
        Some("Videos")
    } else {
        None
    }
}

/// Maps common tokens to `gallery-dl` filename template syntax while preserving raw templates.
///
/// Guarantees:
/// - `{num}` is safely formatted with zero-padded conditional syntax (`{num:?_//>02}`) so
///   single-item posts never print `"None"` or trailing underscores while multi-item carousels
///   always produce unique filenames (`_01`, `_02`, ...).
/// - On `pixiv` (where page 1 has `num == 0`), `{num}` maps directly to `{num}` so `0` is preserved.
/// - Redundant `_[{id}]` suffixes are stripped when `{title}` and `{id}` map to the same field
///   (e.g. `instagram`, `twitter`).
/// - If a common template omits `{num}`, a safe item-index token is automatically appended so
///   multi-item posts/carousels cannot collide and trigger false archive skips.
pub fn render_gallerydl_filename_template(policy: &FilenamePolicy, site_label: &str) -> String {
    render_gallerydl_filename_template_for(policy, site_label, "")
}

pub fn render_gallerydl_filename_template_for(
    policy: &FilenamePolicy,
    site_label: &str,
    extractor: &str,
) -> String {
    let raw = policy.filename_template.trim();
    let ext_lower = extractor.trim().to_ascii_lowercase();

    // (uploader, title, id, sep_num_tok, bare_num_tok, sub_tok, title_same_as_id)
    let (up_tok, title_tok, id_tok, sep_num_tok, bare_num_tok, sub_tok, title_same_as_id) =
        match ext_lower.as_str() {
            "instagram" => (
                "{user[username]|username}",
                "{post_shortcode|shortcode|media_id}",
                "{post_shortcode|shortcode|media_id}",
                "{num:?_//>02}",
                "{num:?//>02}",
                "{subcategory}",
                true,
            ),
            "twitter" => (
                "{user[name]|author[name]}",
                "{tweet_id|id}",
                "{tweet_id|id}",
                "{num:?_//>02}",
                "{num:>02}",
                "{subcategory|tweets}",
                true,
            ),
            "pixiv" => (
                "{user[name]|user[id]}",
                "{title|id}",
                "{id}",
                "_p{num}",
                "{num}",
                "{subcategory|work}",
                false,
            ),
            _ => (
                "{user[name]|author[name]|uploader|subcategory}",
                "{title|id|filename}",
                "{id|tweet_id|post_id|filename}",
                "{num|page:?_//>02}",
                "{num|page:?//>02}",
                "{subcategory|}",
                false,
            ),
        };

    let base = if raw.is_empty() {
        format!("{{date:%Y%m%d}}_{id_tok}{sep_num_tok}.{{extension}}")
    } else if raw.contains("{extension}") || raw.contains("{date:%") || raw.contains("{user[") {
        raw.to_string()
    } else {
        let clean_site = sanitize_segment(
            site_label,
            80,
            policy.emoji_policy,
            policy.forbidden_char_policy,
        );

        // When `{title}` and `{id}` resolve to the same identifier (e.g. instagram/twitter),
        // strip redundant `_[{id}]` / ` [{id}]` / `_{id}` so the ID is never duplicated.
        let mut normalized = raw.to_string();
        if title_same_as_id && normalized.contains("{title}") && normalized.contains("{id}") {
            for dup in ["_[{id}]", " [{id}]", "-[{id}]", "[{id}]", "_{id}", "-{id}"] {
                if normalized.contains(dup) {
                    normalized = normalized.replace(dup, "");
                }
            }
        }
        // Also collapse accidental duplicate `{id}_[{id}]` patterns
        for dup in ["_[{id}]", " [{id}]"] {
            let needle = format!("{{id}}{dup}");
            if normalized.contains(&needle) {
                normalized = normalized.replace(&needle, "{id}");
            }
        }

        let has_num_token = normalized.contains("{num}");

        // Replace `_{num}` first so conditional `{num:?_//>02}` owns the underscore separator
        // and leaves no trailing `_` when `num` is absent on single-item posts.
        let mut mapped = normalized
            .replace("_{num}", sep_num_tok)
            .replace("-{num}", &sep_num_tok.replace('_', "-"))
            .replace("{num}", bare_num_tok)
            .replace("{site}", &clean_site)
            .replace("{uploader}", up_tok)
            .replace("{playlist_or_uploader}", up_tok)
            .replace("{title}", title_tok)
            .replace("{id}", id_tok)
            .replace("{date}", "{date:%Y%m%d}")
            .replace("{subcategory}", sub_tok)
            .replace("{ext}", "{extension}");

        // Guarantee multi-item uniqueness when user template omitted `{num}`
        if !has_num_token
            && !mapped.contains("{num")
            && !mapped.contains("{media_id")
            && !mapped.contains("{filename}")
        {
            if let Some(pos) = mapped.rfind(".{extension}") {
                mapped.insert_str(pos, sep_num_tok);
            } else {
                mapped.push_str(sep_num_tok);
            }
        }

        if mapped.contains("{extension}") {
            mapped
        } else {
            format!("{mapped}.{{extension}}")
        }
    };

    if policy.filename_suffix.is_empty() {
        base
    } else if let Some(pos) = base.rfind(".{extension}") {
        format!(
            "{}{}{}",
            &base[..pos],
            policy.filename_suffix,
            &base[pos..]
        )
    } else {
        format!("{base}{}", policy.filename_suffix)
    }
}

/// Applies post-download sanitization (`emoji_policy`, `forbidden_char_policy`,
/// `max_title_length`) and `conflict_policy` (`auto_rename` / `overwrite` / `skip`).
pub fn apply_post_download_filename_policy(
    file_path: &Path,
    policy: &FilenamePolicy,
) -> std::io::Result<PathBuf> {
    if !file_path.is_file() {
        return Ok(file_path.to_path_buf());
    }
    let parent = match file_path.parent() {
        Some(p) => p,
        None => return Ok(file_path.to_path_buf()),
    };
    let stem = file_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("file");
    let ext = file_path.extension().and_then(|e| e.to_str());

    // Keep extra margin above max_title_length for date/id/suffix wrappers
    let stem_max = (policy.max_title_length.clamp(30, 200) + 48).min(240);
    let sanitized = sanitize_segment(
        stem,
        stem_max,
        policy.emoji_policy,
        policy.forbidden_char_policy,
    );
    let final_stem = if sanitized.is_empty() {
        stem.to_string()
    } else {
        sanitized
    };

    let target_dir = if policy.split_media_folders {
        if let Some(sub) = media_subfolder_for_path(file_path) {
            let already_in_sub = parent
                .file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.eq_ignore_ascii_case(sub))
                .unwrap_or(false);
            if already_in_sub {
                parent.to_path_buf()
            } else {
                let d = parent.join(sub);
                fs::create_dir_all(&d)?;
                d
            }
        } else {
            parent.to_path_buf()
        }
    } else {
        parent.to_path_buf()
    };

    let make_path = |s: &str| match ext {
        Some(e) if !e.is_empty() => target_dir.join(format!("{s}.{e}")),
        _ => target_dir.join(s),
    };

    let target = make_path(&final_stem);
    if target == file_path {
        return Ok(file_path.to_path_buf());
    }

    if target.exists() {
        match policy.conflict_policy {
            ConflictPolicy::Skip => return Ok(file_path.to_path_buf()),
            ConflictPolicy::Overwrite => {
                let _ = fs::remove_file(&target);
                fs::rename(file_path, &target)?;
                return Ok(target);
            }
            ConflictPolicy::AutoRename => {
                for n in 1..=9999 {
                    let candidate = make_path(&format!("{final_stem} ({n})"));
                    if !candidate.exists() {
                        fs::rename(file_path, &candidate)?;
                        return Ok(candidate);
                    }
                }
                return Ok(file_path.to_path_buf());
            }
        }
    }

    fs::rename(file_path, &target)?;
    Ok(target)
}

/// Renders a deterministic sample path preview using emoji, Korean, and forbidden chars.
pub fn preview_filename_policy(policy: &FilenamePolicy, site_label: &str) -> String {
    preview_filename_policy_with_playlist(policy, site_label, None)
}

/// Renders a sample path preview with an optional playlist name (`None` simulates single video).
pub fn preview_filename_policy_with_playlist(
    policy: &FilenamePolicy,
    site_label: &str,
    playlist: Option<&str>,
) -> String {
    let sample_title = r#"샘플 채널 - 예시 영상 🎵 "라이브" 🎤 / Full:Ver"#;
    let sample_uploader = "SampleChannel";
    let sample_id = "SampleID123";
    let sample_date = "20261224";
    let sample_num = "01";
    let sample_ext = "mp4";

    let clean_site = sanitize_segment(
        site_label,
        80,
        policy.emoji_policy,
        policy.forbidden_char_policy,
    );
    let clean_uploader = sanitize_segment(
        sample_uploader,
        80,
        policy.emoji_policy,
        policy.forbidden_char_policy,
    );
    let clean_playlist = playlist
        .map(|p| sanitize_segment(p, 80, policy.emoji_policy, policy.forbidden_char_policy))
        .unwrap_or_default();
    let pl_or_up = if !clean_playlist.is_empty() {
        clean_playlist.as_str()
    } else {
        clean_uploader.as_str()
    };
    let clean_title = sanitize_segment(
        sample_title,
        policy.max_title_length,
        policy.emoji_policy,
        policy.forbidden_char_policy,
    );

    let mut folder_segs: Vec<String> = policy
        .folder_template
        .replace('\\', "/")
        .split('/')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .filter_map(|seg| {
            let replaced = seg
                .replace("{site}", &clean_site)
                .replace("{playlist_or_uploader}", pl_or_up)
                .replace("{uploader}", &clean_uploader)
                .replace("{playlist}", &clean_playlist)
                .replace("{subcategory}", "posts");
            let t = replaced.trim();
            if t.is_empty() {
                None
            } else {
                Some(t.to_string())
            }
        })
        .collect();

    if policy.split_media_folders {
        folder_segs.push("Videos".to_string());
    }

    let raw_name = policy
        .filename_template
        .replace("{site}", &clean_site)
        .replace("{playlist_or_uploader}", pl_or_up)
        .replace("{uploader}", &clean_uploader)
        .replace("{playlist}", &clean_playlist)
        .replace("{subcategory}", "posts")
        .replace("{title}", &clean_title)
        .replace("{id}", sample_id)
        .replace("{date}", sample_date)
        .replace("{num}", sample_num);

    let name_no_ext = raw_name
        .replace(".{ext}", "")
        .replace("{ext}", sample_ext);
    let full_name = format!("{name_no_ext}{}.{sample_ext}", policy.filename_suffix);

    if folder_segs.is_empty() {
        full_name
    } else {
        format!("{}/{full_name}", folder_segs.join("/"))
    }
}
