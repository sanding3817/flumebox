use rusqlite::{params_from_iter, types::Value, Connection, OpenFlags};
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::error::{CoreError, CoreResult};
use crate::profile::validate_identifier;
use crate::protocol::{ArchiveEntryItem, ArchiveFormat, DeleteArchiveMode};

const SQLITE_MAGIC: &[u8; 16] = b"SQLite format 3\0";

pub struct ArchiveQueryResult {
    pub format: ArchiveFormat,
    pub total_count: u64,
    pub file_bytes: u64,
    pub matched_tokens: Vec<String>,
    pub entries: Vec<ArchiveEntryItem>,
}

/// Detects whether an archive file is a SQLite3 database (e.g. `gallery-dl`),
/// plain text (`yt-dlp`, `custom_cli`), or missing.
pub fn detect_archive_format(path: &Path) -> ArchiveFormat {
    if !path.is_file() {
        return ArchiveFormat::None;
    }
    let Ok(mut f) = File::open(path) else {
        return ArchiveFormat::None;
    };
    let mut header = [0u8; 16];
    match f.read(&mut header) {
        Ok(n) if n == 16 && &header == SQLITE_MAGIC => ArchiveFormat::Sqlite,
        Ok(_) => ArchiveFormat::Text,
        Err(_) => ArchiveFormat::None,
    }
}

fn is_ignored_archive_filename(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with('.')
        || lower.ends_with(".tmp")
        || lower.ends_with(".bak")
        || lower.ends_with("-wal")
        || lower.ends_with("-shm")
        || lower.ends_with("-journal")
        || lower.contains(".tmp.")
}

fn is_supported_archive_ext(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "txt" | "sqlite3" | "sqlite" | "db"
    )
}

/// Discovers archive files inside `app_data/archives/`, keyed by `site_id`.
/// Prefers `<site_id>.txt` when multiple extensions share a stem.
pub fn list_archive_site_files(archives_dir: &Path) -> BTreeMap<String, PathBuf> {
    let mut out = BTreeMap::new();
    let Ok(read_dir) = fs::read_dir(archives_dir) else {
        return out;
    };
    for entry in read_dir.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if is_ignored_archive_filename(fname) {
            continue;
        }
        let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
            continue;
        };
        if !is_supported_archive_ext(ext) {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let site_id = stem.trim().to_string();
        if site_id.is_empty() || validate_identifier(&site_id, "site_id").is_err() {
            continue;
        }
        let is_txt = ext.eq_ignore_ascii_case("txt");
        if !out.contains_key(&site_id) || is_txt {
            out.insert(site_id, path);
        }
    }
    out
}

/// Resolves the existing archive file path for a specific `site_id`.
pub fn resolve_archive_file(archives_dir: &Path, site_id: &str) -> Option<PathBuf> {
    if validate_identifier(site_id, "site_id").is_err() {
        return None;
    }
    for ext in ["txt", "sqlite3", "sqlite", "db"] {
        let candidate = archives_dir.join(format!("{site_id}.{ext}"));
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn archive_file_total_bytes(path: &Path) -> u64 {
    let mut total = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
        if let Some(parent) = path.parent() {
            let wal = parent.join(format!("{name}-wal"));
            if wal.is_file() {
                total = total.saturating_add(fs::metadata(wal).map(|m| m.len()).unwrap_or(0));
            }
        }
    }
    total
}

fn decode_instagram_shortcode(code: &str) -> Option<String> {
    if !(5..=20).contains(&code.len()) {
        return None;
    }
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut value: u128 = 0;
    for byte in code.bytes() {
        let idx = alphabet.iter().position(|&b| b == byte)?;
        value = value.checked_mul(64)?.checked_add(idx as u128)?;
    }
    if value > 0 {
        Some(value.to_string())
    } else {
        None
    }
}

fn push_unique_lower(tokens: &mut Vec<String>, seen: &mut HashSet<String>, raw: &str) {
    let clean = raw.trim().to_ascii_lowercase();
    if !clean.is_empty() && seen.insert(clean.clone()) {
        tokens.push(clean);
    }
}

fn is_generic_path_word(seg: &str) -> bool {
    matches!(
        seg.to_ascii_lowercase().as_str(),
        "posts" | "media" | "videos" | "shorts" | "live" | "reels" | "reel" | "images" | "photos"
            | "watch" | "status" | "artworks" | "stories" | "p" | "en" | "ko" | "ja"
    )
}

/// Extracts search tokens from either plain text or a pasted URL.
/// Returns `(is_url, tokens)` with lowercase deduplicated tokens.
pub fn extract_query_tokens(query: &str) -> (bool, Vec<String>) {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return (false, Vec::new());
    }
    if trimmed.contains("://") {
        if let Ok(parsed) = url::Url::parse(trimmed) {
            let mut tokens = Vec::new();
            let mut seen = HashSet::new();

            for (k, v) in parsed.query_pairs() {
                if matches!(
                    k.as_ref(),
                    "v" | "id" | "illust_id" | "status" | "p" | "reel" | "list"
                ) {
                    push_unique_lower(&mut tokens, &mut seen, &v);
                }
            }

            let segs: Vec<&str> = parsed
                .path_segments()
                .map(|iter| iter.filter(|s| !s.is_empty()).collect())
                .unwrap_or_default();
            let host_lower = parsed.host_str().unwrap_or("").to_ascii_lowercase();

            if host_lower.ends_with("youtu.be") {
                if let Some(id) = segs.first() {
                    push_unique_lower(&mut tokens, &mut seen, id);
                }
            }

            for (idx, seg) in segs.iter().enumerate() {
                let lower = seg.to_ascii_lowercase();
                if matches!(
                    lower.as_str(),
                    "shorts" | "live" | "embed" | "status" | "artworks"
                ) {
                    if let Some(next) = segs.get(idx + 1) {
                        push_unique_lower(&mut tokens, &mut seen, next);
                    }
                } else if matches!(lower.as_str(), "p" | "reel" | "reels") {
                    if let Some(next) = segs.get(idx + 1) {
                        push_unique_lower(&mut tokens, &mut seen, next);
                        if let Some(numeric) = decode_instagram_shortcode(next) {
                            push_unique_lower(&mut tokens, &mut seen, &numeric);
                        }
                    }
                } else if lower == "stories" {
                    if let Some(story_id) = segs.get(idx + 2) {
                        if story_id.chars().all(|c| c.is_ascii_digit()) {
                            push_unique_lower(&mut tokens, &mut seen, story_id);
                        }
                    }
                }
                if seg.len() >= 5 && seg.chars().all(|c| c.is_ascii_digit()) {
                    push_unique_lower(&mut tokens, &mut seen, seg);
                }
            }

            if let Some(last) = segs.last() {
                if last.len() >= 3 && !is_generic_path_word(last) {
                    push_unique_lower(&mut tokens, &mut seen, last);
                }
            }

            // Include full URL so `custom_cli` archives storing URLs match cleanly.
            push_unique_lower(&mut tokens, &mut seen, trimmed);

            if !tokens.is_empty() {
                return (true, tokens);
            }
        }
    }
    (false, vec![trimmed.to_lowercase()])
}

/// Splits a raw archive line into `(extractor, entry_id)`.
pub fn parse_archive_entry(raw: &str, site_id: &str) -> (String, String) {
    let trimmed = raw.trim();
    if let Some((ext, rest)) = trimmed.split_once(char::is_whitespace) {
        let id = rest.trim();
        if !ext.is_empty() && !id.is_empty() {
            return (ext.to_string(), id.to_string());
        }
    }
    if trimmed.is_ascii()
        && !site_id.is_empty()
        && trimmed.len() > site_id.len()
        && trimmed[..site_id.len()].eq_ignore_ascii_case(site_id)
    {
        let suffix = trimmed[site_id.len()..].trim_start_matches(['_', '-', ':']);
        if !suffix.is_empty() {
            return (trimmed[..site_id.len()].to_string(), suffix.to_string());
        }
    }
    if let Some(pos) = trimmed.find(|c: char| c.is_ascii_digit() || c == '_' || c == '-' || c == ':')
    {
        if pos > 0 {
            let prefix = &trimmed[..pos];
            let suffix = trimmed[pos..].trim_start_matches(['_', '-', ':']);
            if !suffix.is_empty() && prefix.chars().all(|c| c.is_ascii_alphabetic()) {
                return (prefix.to_string(), suffix.to_string());
            }
        }
    }
    (site_id.to_string(), trimmed.to_string())
}

fn is_safe_sql_ident(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn resolve_sqlite_schema(conn: &Connection) -> CoreResult<(String, String)> {
    let mut stmt = conn
        .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name ASC;")
        .map_err(|e| CoreError::Storage(format!("failed to inspect archive sqlite tables: {e}")))?;
    let tables: Vec<String> = stmt
        .query_map([], |r| r.get::<_, String>(0))
        .map_err(|e| CoreError::Storage(e.to_string()))?
        .filter_map(|r| r.ok())
        .collect();
    drop(stmt);

    let table = tables
        .iter()
        .find(|t| t.eq_ignore_ascii_case("archive"))
        .or_else(|| tables.first())
        .cloned()
        .ok_or_else(|| CoreError::Storage("archive sqlite database has no tables".to_string()))?;
    if !is_safe_sql_ident(&table) {
        return Err(CoreError::Storage(format!(
            "unsupported archive table name: {table}"
        )));
    }

    let pragma_sql = format!("PRAGMA table_info(\"{table}\");");
    let mut col_stmt = conn
        .prepare(&pragma_sql)
        .map_err(|e| CoreError::Storage(e.to_string()))?;
    let cols: Vec<String> = col_stmt
        .query_map([], |r| r.get::<_, String>(1))
        .map_err(|e| CoreError::Storage(e.to_string()))?
        .filter_map(|r| r.ok())
        .collect();
    drop(col_stmt);

    let col = cols
        .iter()
        .find(|c| c.eq_ignore_ascii_case("entry"))
        .or_else(|| cols.first())
        .cloned()
        .ok_or_else(|| CoreError::Storage("archive table has no columns".to_string()))?;
    if !is_safe_sql_ident(&col) {
        return Err(CoreError::Storage(format!(
            "unsupported archive column name: {col}"
        )));
    }

    Ok((table, col))
}

fn open_sqlite_readonly(path: &Path) -> CoreResult<Connection> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| CoreError::Storage(format!("failed to open archive sqlite db: {e}")))?;
    let _ = conn.busy_timeout(Duration::from_secs(5));
    Ok(conn)
}

fn open_sqlite_rw(path: &Path) -> CoreResult<Connection> {
    let conn = Connection::open(path)
        .map_err(|e| CoreError::Storage(format!("failed to open archive sqlite db: {e}")))?;
    let _ = conn.busy_timeout(Duration::from_secs(5));
    Ok(conn)
}

fn escape_like_pattern(token: &str) -> String {
    let mut escaped = String::with_capacity(token.len() + 2);
    escaped.push('%');
    for ch in token.chars() {
        match ch {
            '\\' | '%' | '_' => {
                escaped.push('\\');
                escaped.push(ch);
            }
            _ => escaped.push(ch),
        }
    }
    escaped.push('%');
    escaped
}

fn matches_tokens(raw_line: &str, extractor: &str, entry_id: &str, tokens: &[String]) -> bool {
    if tokens.is_empty() {
        return true;
    }
    let raw_l = raw_line.to_lowercase();
    let ext_l = extractor.to_lowercase();
    let id_l = entry_id.to_lowercase();
    tokens
        .iter()
        .any(|t| raw_l.contains(t) || ext_l.contains(t) || id_l.contains(t))
}

fn atomic_write_text_file(path: &Path, lines: &[String]) -> CoreResult<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let fname = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("archive.txt");
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_path = parent.join(format!("{fname}.tmp.{}.{nanos}", std::process::id()));

    let write_res = (|| -> CoreResult<()> {
        let mut f = File::create(&tmp_path)?;
        for line in lines {
            f.write_all(line.as_bytes())?;
            f.write_all(b"\n")?;
        }
        f.flush()?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(_first_err) = fs::rename(&tmp_path, path) {
        if path.exists() {
            fs::remove_file(path)?;
        }
        if let Err(err) = fs::rename(&tmp_path, path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(CoreError::Io(err));
        }
    }
    Ok(())
}

fn remove_sqlite_sidecars(path: &Path) {
    if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
        if let Some(parent) = path.parent() {
            for suffix in ["-wal", "-shm", "-journal"] {
                let sidecar = parent.join(format!("{name}{suffix}"));
                if sidecar.is_file() {
                    let _ = fs::remove_file(sidecar);
                }
            }
        }
    }
}

/// Returns `(format, entry_count, file_bytes)` for an archive file.
pub fn inspect_archive_file(path: &Path) -> CoreResult<(ArchiveFormat, u64, u64)> {
    let format = detect_archive_format(path);
    match format {
        ArchiveFormat::None => Ok((ArchiveFormat::None, 0, 0)),
        ArchiveFormat::Text => {
            let bytes = fs::read(path)?;
            let text = String::from_utf8_lossy(&bytes);
            let count = text.lines().filter(|l| !l.trim().is_empty()).count() as u64;
            Ok((ArchiveFormat::Text, count, bytes.len() as u64))
        }
        ArchiveFormat::Sqlite => {
            let conn = open_sqlite_readonly(path)?;
            let (table, _) = resolve_sqlite_schema(&conn)?;
            let count_sql = format!("SELECT COUNT(*) FROM \"{table}\";");
            let count: i64 = conn
                .query_row(&count_sql, [], |r| r.get(0))
                .map_err(|e| CoreError::Storage(e.to_string()))?;
            Ok((ArchiveFormat::Sqlite, count.max(0) as u64, archive_file_total_bytes(path)))
        }
    }
}

/// Queries archive entries with optional plain text or pasted URL matching and pagination.
pub fn query_archive_file(
    path: &Path,
    site_id: &str,
    query: Option<&str>,
    limit: usize,
    offset: usize,
) -> CoreResult<ArchiveQueryResult> {
    let format = detect_archive_format(path);
    let safe_limit = limit.clamp(1, 500);
    let (is_url, tokens) = match query {
        Some(q) => extract_query_tokens(q),
        None => (false, Vec::new()),
    };
    let matched_tokens = if is_url { tokens.clone() } else { Vec::new() };

    match format {
        ArchiveFormat::None => Ok(ArchiveQueryResult {
            format: ArchiveFormat::None,
            total_count: 0,
            file_bytes: 0,
            matched_tokens,
            entries: Vec::new(),
        }),
        ArchiveFormat::Text => {
            let bytes = fs::read(path)?;
            let text = String::from_utf8_lossy(&bytes);
            let mut matched = Vec::new();
            for line in text.lines().rev() {
                let raw = line.trim();
                if raw.is_empty() {
                    continue;
                }
                let (extractor, entry_id) = parse_archive_entry(raw, site_id);
                if matches_tokens(raw, &extractor, &entry_id, &tokens) {
                    matched.push(ArchiveEntryItem {
                        key: raw.to_string(),
                        extractor,
                        entry_id,
                        raw_line: raw.to_string(),
                    });
                }
            }
            let total_count = matched.len() as u64;
            let entries = matched
                .into_iter()
                .skip(offset)
                .take(safe_limit)
                .collect();
            Ok(ArchiveQueryResult {
                format: ArchiveFormat::Text,
                total_count,
                file_bytes: bytes.len() as u64,
                matched_tokens,
                entries,
            })
        }
        ArchiveFormat::Sqlite => {
            let conn = open_sqlite_readonly(path)?;
            let (table, col) = resolve_sqlite_schema(&conn)?;

            let mut values: Vec<Value> = Vec::new();
            let where_sql = if tokens.is_empty() {
                String::new()
            } else {
                let parts: Vec<String> = tokens
                    .iter()
                    .map(|t| {
                        values.push(Value::Text(escape_like_pattern(t)));
                        format!("lower(\"{col}\") LIKE ? ESCAPE '\\'")
                    })
                    .collect();
                format!("WHERE {}", parts.join(" OR "))
            };

            let count_sql = format!("SELECT COUNT(*) FROM \"{table}\" {where_sql};");
            let total_count: i64 = conn
                .query_row(&count_sql, params_from_iter(values.clone()), |r| r.get(0))
                .map_err(|e| CoreError::Storage(e.to_string()))?;

            let mut fetch_vals = values;
            fetch_vals.push(Value::Integer(safe_limit as i64));
            fetch_vals.push(Value::Integer(offset as i64));
            let select_sql = format!(
                "SELECT \"{col}\" FROM \"{table}\" {where_sql} ORDER BY \"{col}\" DESC LIMIT ? OFFSET ?;"
            );
            let mut stmt = conn
                .prepare(&select_sql)
                .map_err(|e| CoreError::Storage(e.to_string()))?;
            let rows = stmt
                .query_map(params_from_iter(fetch_vals), |r| r.get::<_, String>(0))
                .map_err(|e| CoreError::Storage(e.to_string()))?;
            let mut entries = Vec::new();
            for row in rows {
                let raw = row.map_err(|e| CoreError::Storage(e.to_string()))?;
                let (extractor, entry_id) = parse_archive_entry(&raw, site_id);
                entries.push(ArchiveEntryItem {
                    key: raw.clone(),
                    extractor,
                    entry_id,
                    raw_line: raw,
                });
            }
            Ok(ArchiveQueryResult {
                format: ArchiveFormat::Sqlite,
                total_count: total_count.max(0) as u64,
                file_bytes: archive_file_total_bytes(path),
                matched_tokens,
                entries,
            })
        }
    }
}

/// Deletes entries from an archive file without touching any downloaded media files.
/// Returns `(deleted_count, remaining_count, file_bytes)`.
pub fn delete_from_archive_file(
    path: &Path,
    site_id: &str,
    target: &DeleteArchiveMode,
) -> CoreResult<(usize, u64, u64)> {
    let format = detect_archive_format(path);
    if format == ArchiveFormat::None {
        return Ok((0, 0, 0));
    }

    if matches!(target, DeleteArchiveMode::ClearAll) {
        let (_, prev_count, _) = inspect_archive_file(path).unwrap_or((format, 0, 0));
        if path.is_file() {
            fs::remove_file(path)?;
        }
        remove_sqlite_sidecars(path);
        return Ok((prev_count as usize, 0, 0));
    }

    match format {
        ArchiveFormat::None => Ok((0, 0, 0)),
        ArchiveFormat::Text => {
            let bytes = fs::read(path)?;
            let text = String::from_utf8_lossy(&bytes);
            let mut kept: Vec<String> = Vec::new();
            let mut deleted = 0usize;

            match target {
                DeleteArchiveMode::SelectedKeys { keys } => {
                    let key_set: HashSet<&str> = keys
                        .iter()
                        .map(|k| k.trim())
                        .filter(|k| !k.is_empty())
                        .collect();
                    if key_set.is_empty() {
                        let rem = text.lines().filter(|l| !l.trim().is_empty()).count() as u64;
                        return Ok((0, rem, bytes.len() as u64));
                    }
                    for line in text.lines() {
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        if key_set.contains(trimmed) {
                            deleted += 1;
                        } else {
                            kept.push(trimmed.to_string());
                        }
                    }
                }
                DeleteArchiveMode::MatchingQuery { query } => {
                    let (_, tokens) = extract_query_tokens(query);
                    if tokens.is_empty() {
                        let rem = text.lines().filter(|l| !l.trim().is_empty()).count() as u64;
                        return Ok((0, rem, bytes.len() as u64));
                    }
                    for line in text.lines() {
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        let (extractor, entry_id) = parse_archive_entry(trimmed, site_id);
                        if matches_tokens(trimmed, &extractor, &entry_id, &tokens) {
                            deleted += 1;
                        } else {
                            kept.push(trimmed.to_string());
                        }
                    }
                }
                DeleteArchiveMode::ClearAll => unreachable!(),
            }

            let remaining = kept.len() as u64;
            if deleted > 0 {
                atomic_write_text_file(path, &kept)?;
            }
            let file_bytes = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
            Ok((deleted, remaining, file_bytes))
        }
        ArchiveFormat::Sqlite => {
            let mut conn = open_sqlite_rw(path)?;
            let (table, col) = resolve_sqlite_schema(&conn)?;
            let mut deleted = 0usize;

            let tx = conn
                .transaction()
                .map_err(|e| CoreError::Storage(e.to_string()))?;
            match target {
                DeleteArchiveMode::SelectedKeys { keys } => {
                    let sql = format!("DELETE FROM \"{table}\" WHERE \"{col}\" = ?1;");
                    for key in keys.iter().map(|k| k.trim()).filter(|k| !k.is_empty()) {
                        deleted += tx
                            .execute(&sql, [key])
                            .map_err(|e| CoreError::Storage(e.to_string()))?;
                    }
                }
                DeleteArchiveMode::MatchingQuery { query } => {
                    let (_, tokens) = extract_query_tokens(query);
                    if !tokens.is_empty() {
                        let mut values: Vec<Value> = Vec::new();
                        let parts: Vec<String> = tokens
                            .iter()
                            .map(|t| {
                                values.push(Value::Text(escape_like_pattern(t)));
                                format!("lower(\"{col}\") LIKE ? ESCAPE '\\'")
                            })
                            .collect();
                        let sql = format!(
                            "DELETE FROM \"{table}\" WHERE {};",
                            parts.join(" OR ")
                        );
                        deleted += tx
                            .execute(&sql, params_from_iter(values))
                            .map_err(|e| CoreError::Storage(e.to_string()))?;
                    }
                }
                DeleteArchiveMode::ClearAll => unreachable!(),
            }
            tx.commit()
                .map_err(|e| CoreError::Storage(e.to_string()))?;

            if deleted > 0 {
                let _ = conn.execute_batch("VACUUM;");
            }
            let count_sql = format!("SELECT COUNT(*) FROM \"{table}\";");
            let remaining: i64 = conn
                .query_row(&count_sql, [], |r| r.get(0))
                .map_err(|e| CoreError::Storage(e.to_string()))?;
            drop(conn);
            Ok((deleted, remaining.max(0) as u64, archive_file_total_bytes(path)))
        }
    }
}

/// Removes archive entries matching any exact media ID token (used by `delete_job(..., true)`).
/// Supports both plain text and SQLite archives safely.
pub fn remove_archive_entries_by_tokens(
    path: &Path,
    site_id: &str,
    tokens: &[String],
) -> CoreResult<usize> {
    let clean_tokens: Vec<String> = tokens
        .iter()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect();
    if clean_tokens.is_empty() {
        return Ok(0);
    }
    match detect_archive_format(path) {
        ArchiveFormat::None => Ok(0),
        ArchiveFormat::Text => {
            let bytes = fs::read(path)?;
            let text = String::from_utf8_lossy(&bytes);
            let mut kept = Vec::new();
            let mut removed = 0usize;
            for line in text.lines() {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let parts: Vec<&str> = trimmed.split_whitespace().collect();
                let id_col = parts.get(1).copied().unwrap_or("");
                if !id_col.is_empty() && clean_tokens.iter().any(|t| t == id_col) {
                    removed += 1;
                } else {
                    kept.push(trimmed.to_string());
                }
            }
            if removed > 0 {
                atomic_write_text_file(path, &kept)?;
            }
            Ok(removed)
        }
        ArchiveFormat::Sqlite => {
            let mut conn = open_sqlite_rw(path)?;
            let (table, col) = resolve_sqlite_schema(&conn)?;
            let mut removed = 0usize;
            let tx = conn
                .transaction()
                .map_err(|e| CoreError::Storage(e.to_string()))?;
            let sql = format!("DELETE FROM \"{table}\" WHERE lower(\"{col}\") LIKE ?1 ESCAPE '\\';");
            for tok in &clean_tokens {
                let pat = escape_like_pattern(&tok.to_lowercase());
                let candidate_sql =
                    format!("SELECT \"{col}\" FROM \"{table}\" WHERE lower(\"{col}\") LIKE ?1 ESCAPE '\\';");
                let mut stmt = tx
                    .prepare(&candidate_sql)
                    .map_err(|e| CoreError::Storage(e.to_string()))?;
                let matches: Vec<String> = stmt
                    .query_map([pat], |r| r.get::<_, String>(0))
                    .map_err(|e| CoreError::Storage(e.to_string()))?
                    .filter_map(|r| r.ok())
                    .collect();
                drop(stmt);
                for raw in matches {
                    let (_, entry_id) = parse_archive_entry(&raw, site_id);
                    if entry_id.eq_ignore_ascii_case(tok) {
                        removed += tx
                            .execute(
                                &format!("DELETE FROM \"{table}\" WHERE \"{col}\" = ?1;"),
                                [raw],
                            )
                            .map_err(|e| CoreError::Storage(e.to_string()))?;
                    }
                }
            }
            let _ = sql;
            tx.commit()
                .map_err(|e| CoreError::Storage(e.to_string()))?;
            Ok(removed)
        }
    }
}
