use chrono::{DateTime, Duration, Utc};
use regex::Regex;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{CoreError, CoreResult};
use crate::profile::validate_identifier;
use crate::protocol::{CookieProfileSummary, CookieStatus};

const EXPIRING_SOON_DAYS: i64 = 7;

/// Core authentication cookie names prioritized when determining representative
/// expiration and validity status so short-lived tracking/analytics cookies do not
/// trigger false `ExpiringSoon`/`Expired` states.
const CORE_AUTH_COOKIE_NAMES: &[&str] = &[
    "sessionid",
    "ds_user_id",
    "auth_token",
    "ct0",
    "SID",
    "HSID",
    "SSID",
    "LOGIN_INFO",
    "__Secure-3PSID",
    "__Secure-1PSID",
    "PHPSESSID",
];

pub fn is_core_auth_cookie(name: &str) -> bool {
    CORE_AUTH_COOKIE_NAMES
        .iter()
        .any(|&candidate| name.eq_ignore_ascii_case(candidate))
}

#[derive(Debug, Clone)]
pub struct ParsedCookieRow {
    pub domain: String,
    pub include_subdomains: bool,
    pub path: String,
    pub secure: bool,
    pub expiry: i64,
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone)]
pub struct ParsedCookieFile {
    pub rows: Vec<ParsedCookieRow>,
    pub domains: Vec<String>,
    pub earliest_expiry: Option<DateTime<Utc>>,
    pub latest_expiry: Option<DateTime<Utc>>,
    pub representative_expiry: Option<DateTime<Utc>>,
    pub status: CookieStatus,
}

pub struct CookieStore {
    cookies_dir: PathBuf,
}

impl CookieStore {
    pub fn open(app_data_dir: &Path) -> CoreResult<Self> {
        let cookies_dir = app_data_dir.join("cookies");
        fs::create_dir_all(&cookies_dir)?;
        Ok(Self { cookies_dir })
    }

    pub fn cookies_dir(&self) -> &Path {
        &self.cookies_dir
    }

    pub fn list_profiles(&self) -> CoreResult<Vec<CookieProfileSummary>> {
        let mut out = Vec::new();
        if !self.cookies_dir.is_dir() {
            return Ok(out);
        }
        for entry in fs::read_dir(&self.cookies_dir)? {
            let entry = entry?;
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default();
            if !ext.eq_ignore_ascii_case("txt") {
                continue;
            }
            let id = match path.file_stem().and_then(|s| s.to_str()) {
                Some(s) if !s.is_empty() => s.to_string(),
                _ => continue,
            };
            if let Ok(summary) = self.build_summary(&id, &path, None) {
                out.push(summary);
            }
        }
        out.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(out)
    }

    pub fn get_profile_summary(&self, id: &str) -> CoreResult<CookieProfileSummary> {
        validate_identifier(id, "cookie profile id")?;
        let path = self.cookies_dir.join(format!("{id}.txt"));
        if !path.is_file() {
            return Err(CoreError::NotFound(format!(
                "cookie profile '{id}' not found"
            )));
        }
        self.build_summary(id, &path, None)
    }

    /// Evaluates cookie status scoped to `target_domains` when non-empty.
    /// If `target_domains` is empty, evaluates the entire file.
    pub fn get_profile_summary_for_domains(
        &self,
        id: &str,
        target_domains: &[String],
    ) -> CoreResult<CookieProfileSummary> {
        validate_identifier(id, "cookie profile id")?;
        let path = self.cookies_dir.join(format!("{id}.txt"));
        if !path.is_file() {
            return Err(CoreError::NotFound(format!(
                "cookie profile '{id}' not found"
            )));
        }
        let domains_opt = if target_domains.is_empty() {
            None
        } else {
            Some(target_domains)
        };
        self.build_summary(id, &path, domains_opt)
    }

    pub fn upsert_profile(
        &self,
        id: &str,
        filename: &str,
        netscape_content: &str,
    ) -> CoreResult<CookieProfileSummary> {
        validate_identifier(id, "cookie profile id")?;
        let parsed = parse_netscape_cookies(netscape_content);
        if parsed.rows.is_empty() {
            return Err(CoreError::Validation(
                "no valid Netscape cookie entries found in file".to_string(),
            ));
        }
        let path = self.cookies_dir.join(format!("{id}.txt"));
        fs::write(&path, netscape_content)?;

        // Store only safe metadata; never return cookie contents
        let updated_at = file_modified_iso(&path);
        let display_name = if filename.trim().is_empty() {
            format!("{id}.txt")
        } else {
            Path::new(filename)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("cookies.txt")
                .to_string()
        };

        Ok(CookieProfileSummary {
            id: id.to_string(),
            filename: display_name,
            domains: parsed.domains,
            cookie_count: parsed.rows.len(),
            earliest_expiry: parsed.earliest_expiry.map(|d| d.to_rfc3339()),
            latest_expiry: parsed.latest_expiry.map(|d| d.to_rfc3339()),
            representative_expiry: parsed.representative_expiry.map(|d| d.to_rfc3339()),
            status: parsed.status,
            updated_at,
        })
    }

    pub fn delete_profile(&self, id: &str) -> CoreResult<()> {
        validate_identifier(id, "cookie profile id")?;
        let path = self.cookies_dir.join(format!("{id}.txt"));
        if !path.is_file() {
            return Err(CoreError::NotFound(format!(
                "cookie profile '{id}' not found"
            )));
        }
        fs::remove_file(&path)?;
        Ok(())
    }

    /// Internal-only cookie file path resolver. Never expose raw paths/contents in public DTOs.
    pub(crate) fn resolve_cookie_file(&self, id: &str) -> Option<PathBuf> {
        if validate_identifier(id, "cookie profile id").is_err() {
            return None;
        }
        let path = self.cookies_dir.join(format!("{id}.txt"));
        if path.is_file() {
            Some(path)
        } else {
            None
        }
    }

    fn build_summary(
        &self,
        id: &str,
        path: &Path,
        target_domains: Option<&[String]>,
    ) -> CoreResult<CookieProfileSummary> {
        let content = fs::read_to_string(path)?;
        let parsed = match target_domains {
            Some(domains) if !domains.is_empty() => {
                parse_netscape_cookies_for_domains(&content, domains)
            }
            _ => parse_netscape_cookies(&content),
        };
        Ok(CookieProfileSummary {
            id: id.to_string(),
            filename: path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("cookies.txt")
                .to_string(),
            domains: parsed.domains,
            cookie_count: parsed.rows.len(),
            earliest_expiry: parsed.earliest_expiry.map(|d| d.to_rfc3339()),
            latest_expiry: parsed.latest_expiry.map(|d| d.to_rfc3339()),
            representative_expiry: parsed.representative_expiry.map(|d| d.to_rfc3339()),
            status: parsed.status,
            updated_at: file_modified_iso(path),
        })
    }
}

pub fn domain_matches_any(cookie_domain: &str, target_domains: &[String]) -> bool {
    let clean_cookie = cookie_domain.trim().trim_start_matches('.').to_ascii_lowercase();
    if clean_cookie.is_empty() {
        return false;
    }
    for raw_target in target_domains {
        let target = raw_target.trim().trim_start_matches('.').to_ascii_lowercase();
        if target.is_empty() {
            continue;
        }
        if clean_cookie == target
            || clean_cookie.ends_with(&format!(".{target}"))
            || target.ends_with(&format!(".{clean_cookie}"))
        {
            return true;
        }
    }
    false
}

/// Extracts concrete base domains (e.g. `instagram.com`, `instagr.am`, `x.com`, `twitter.com`)
/// from a site profile's `match_patterns` regex list.
pub fn extract_domains_from_patterns(patterns: &[String]) -> Vec<String> {
    let opt_prefix_re = Regex::new(r"\((?:\?:)?[^()]*\\\.\)[?*]").expect("valid regex");
    let group_re = Regex::new(r"\((?:\?:)?([^()]+)\)").expect("valid regex");
    let mut out = BTreeSet::new();

    for pat in patterns {
        let mut s = pat.trim().trim_start_matches('^');
        if let Some(idx) = s.find("://") {
            s = &s[idx + 3..];
        }
        // Take host section up to first `/` outside character class `[...]`
        let mut host_end = s.len();
        let mut in_bracket = false;
        let mut escaped = false;
        for (i, ch) in s.char_indices() {
            if escaped {
                escaped = false;
                continue;
            }
            match ch {
                '\\' => escaped = true,
                '[' => in_bracket = true,
                ']' => in_bracket = false,
                '/' if !in_bracket => {
                    host_end = i;
                    break;
                }
                _ => {}
            }
        }
        let mut host_pat = s[..host_end].trim_end_matches('$').to_string();
        if let Some(colon) = host_pat.find(':') {
            // Strip optional port pattern if outside group
            if !host_pat[..colon].ends_with('?') {
                host_pat.truncate(colon);
            }
        }

        // Drop optional subdomain prefix groups such as `(www\.|m\.)?` or `([^/]+\.)?`
        let stripped = opt_prefix_re.replace_all(&host_pat, "").into_owned();

        // Expand simple alternation groups such as `(x|twitter)\.com`
        let mut candidates = vec![stripped];
        for _ in 0..4 {
            let mut next = Vec::new();
            let mut expanded_any = false;
            for cand in candidates {
                if let Some(caps) = group_re.captures(&cand) {
                    let full = caps.get(0).unwrap();
                    let inner = caps.get(1).unwrap().as_str();
                    expanded_any = true;
                    for alt in inner.split('|') {
                        let replaced =
                            format!("{}{}{}", &cand[..full.start()], alt, &cand[full.end()..]);
                        if next.len() < 32 {
                            next.push(replaced);
                        }
                    }
                } else {
                    next.push(cand);
                }
            }
            candidates = next;
            if !expanded_any {
                break;
            }
        }

        for cand in candidates {
            let unescaped = cand.replace(r"\.", ".");
            let cleaned = unescaped
                .trim_matches(|c: char| matches!(c, '^' | '$' | '.' | '?' | '*' | '+'))
                .to_ascii_lowercase();
            let normalized = cleaned
                .strip_prefix("www.")
                .filter(|rest| rest.contains('.'))
                .unwrap_or(&cleaned);
            if is_valid_domain_label(normalized) {
                out.insert(normalized.to_string());
            }
        }
    }

    out.into_iter().collect()
}

fn is_valid_domain_label(domain: &str) -> bool {
    if domain.is_empty() || !domain.contains('.') || domain.contains("..") {
        return false;
    }
    let parts: Vec<&str> = domain.split('.').collect();
    if parts.len() < 2 {
        return false;
    }
    parts.iter().all(|part| {
        !part.is_empty()
            && !part.starts_with('-')
            && !part.ends_with('-')
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-')
    })
}

/// Filters a Netscape `cookies.txt` payload keeping only rows whose domain matches
/// `target_domains`, preserving `#HttpOnly_` prefixes and adding a Netscape header.
/// Returns `(filtered_netscape_text, matched_row_count)`.
pub fn filter_netscape_cookies_by_domains(
    content: &str,
    target_domains: &[String],
) -> (String, usize) {
    let text = content.strip_prefix('\u{feff}').unwrap_or(content);
    let mut kept = Vec::new();

    for raw_line in text.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.trim().is_empty() {
            continue;
        }
        let effective_line = if let Some(rest) = line.strip_prefix("#HttpOnly_") {
            rest
        } else if line.trim_start().starts_with('#') {
            continue;
        } else {
            line
        };
        let parts: Vec<&str> = effective_line.split('\t').collect();
        if parts.len() < 7 {
            continue;
        }
        let domain = parts[0].trim();
        if domain.is_empty() || parts[4].trim().parse::<i64>().is_err() {
            continue;
        }
        if domain_matches_any(domain, target_domains) {
            kept.push(line.to_string());
        }
    }

    if kept.is_empty() {
        return (String::new(), 0);
    }

    let mut out = String::from("# Netscape HTTP Cookie File\n");
    for line in &kept {
        out.push_str(line);
        out.push('\n');
    }
    (out, kept.len())
}

pub fn parse_netscape_cookies(content: &str) -> ParsedCookieFile {
    parse_netscape_cookies_at(content, Utc::now())
}

pub fn parse_netscape_cookies_for_domains(
    content: &str,
    target_domains: &[String],
) -> ParsedCookieFile {
    parse_netscape_cookies_for_domains_at(content, target_domains, Utc::now())
}

pub fn parse_netscape_cookies_at(content: &str, now: DateTime<Utc>) -> ParsedCookieFile {
    let rows = parse_netscape_rows(content);
    evaluate_cookie_rows_at(rows, now)
}

pub fn parse_netscape_cookies_for_domains_at(
    content: &str,
    target_domains: &[String],
    now: DateTime<Utc>,
) -> ParsedCookieFile {
    let rows = parse_netscape_rows(content);
    if target_domains.is_empty() {
        return evaluate_cookie_rows_at(rows, now);
    }
    let filtered: Vec<ParsedCookieRow> = rows
        .into_iter()
        .filter(|r| domain_matches_any(&r.domain, target_domains))
        .collect();
    evaluate_cookie_rows_at(filtered, now)
}

fn parse_netscape_rows(content: &str) -> Vec<ParsedCookieRow> {
    let text = content.strip_prefix('\u{feff}').unwrap_or(content);
    let mut rows = Vec::new();

    for raw_line in text.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.trim().is_empty() {
            continue;
        }
        let effective_line = if let Some(rest) = line.strip_prefix("#HttpOnly_") {
            rest
        } else if line.trim_start().starts_with('#') {
            continue;
        } else {
            line
        };

        let parts: Vec<&str> = effective_line.split('\t').collect();
        if parts.len() < 7 {
            continue;
        }

        let domain = parts[0].trim().to_string();
        if domain.is_empty() {
            continue;
        }
        let include_subdomains = parts[1].trim().eq_ignore_ascii_case("TRUE");
        let path = parts[2].trim().to_string();
        let secure = parts[3].trim().eq_ignore_ascii_case("TRUE");
        let expiry: i64 = match parts[4].trim().parse() {
            Ok(v) => v,
            Err(_) => continue,
        };
        let name = parts[5].to_string();
        let value = parts[6..].join("\t");

        rows.push(ParsedCookieRow {
            domain,
            include_subdomains,
            path,
            secure,
            expiry,
            name,
            value,
        });
    }

    rows
}

pub fn evaluate_cookie_rows_at(
    rows: Vec<ParsedCookieRow>,
    now: DateTime<Utc>,
) -> ParsedCookieFile {
    let mut domains_set = BTreeSet::new();
    let mut all_dated: Vec<DateTime<Utc>> = Vec::new();
    let mut valid_core_dated: Vec<DateTime<Utc>> = Vec::new();
    let mut valid_all_dated: Vec<DateTime<Utc>> = Vec::new();
    let mut has_valid_core_session = false;
    let mut has_any_session = false;

    for row in &rows {
        let clean_domain = row.domain.trim_start_matches('.').to_ascii_lowercase();
        if !clean_domain.is_empty() {
            domains_set.insert(clean_domain);
        }

        let is_core = is_core_auth_cookie(&row.name);
        if row.expiry == 0 {
            // Netscape expiry == 0 denotes a valid session cookie (never 1970 expired).
            has_any_session = true;
            if is_core {
                has_valid_core_session = true;
            }
        } else if row.expiry > 0 {
            if let Some(dt) = DateTime::<Utc>::from_timestamp(row.expiry, 0) {
                all_dated.push(dt);
                if dt > now {
                    valid_all_dated.push(dt);
                    if is_core {
                        valid_core_dated.push(dt);
                    }
                }
            }
        }
    }

    all_dated.sort();
    let earliest_expiry = all_dated.first().copied();
    let latest_expiry = all_dated.last().copied();

    let soon_threshold = now + Duration::days(EXPIRING_SOON_DAYS);
    let (representative_expiry, status) = if rows.is_empty() {
        (None, CookieStatus::Invalid)
    } else if let Some(&core_rep) = valid_core_dated.iter().max() {
        let st = if core_rep <= soon_threshold {
            CookieStatus::ExpiringSoon
        } else {
            CookieStatus::Valid
        };
        (Some(core_rep), st)
    } else if has_valid_core_session {
        (None, CookieStatus::Valid)
    } else if let Some(&max_valid) = valid_all_dated.iter().max() {
        let st = if max_valid <= soon_threshold {
            CookieStatus::ExpiringSoon
        } else {
            CookieStatus::Valid
        };
        (Some(max_valid), st)
    } else if has_any_session {
        (None, CookieStatus::Valid)
    } else {
        (latest_expiry, CookieStatus::Expired)
    };

    ParsedCookieFile {
        rows,
        domains: domains_set.into_iter().collect(),
        earliest_expiry,
        latest_expiry,
        representative_expiry,
        status,
    }
}

/// Phase 2 helper for converting a Netscape cookies.txt file into
/// `streamlink` `--http-cookie KEY=VALUE` pairs for a target domain.
pub fn extract_streamlink_http_cookies(
    cookie_file: &Path,
    target_domain: &str,
) -> CoreResult<Vec<(String, String)>> {
    let content = fs::read_to_string(cookie_file)?;
    let parsed = parse_netscape_cookies(&content);
    let target = target_domain.trim_start_matches('.').to_ascii_lowercase();
    let now = Utc::now().timestamp();

    let mut pairs = Vec::new();
    for row in parsed.rows {
        let row_domain = row.domain.trim_start_matches('.').to_ascii_lowercase();
        let matches = if row.include_subdomains {
            target == row_domain || target.ends_with(&format!(".{row_domain}"))
        } else {
            target == row_domain
        };
        if matches && (row.expiry == 0 || row.expiry > now) && !row.name.is_empty() {
            pairs.push((row.name, row.value));
        }
    }
    Ok(pairs)
}

fn file_modified_iso(path: &Path) -> String {
    fs::metadata(path)
        .and_then(|m| m.modified())
        .map(DateTime::<Utc>::from)
        .unwrap_or_else(|_| Utc::now())
        .to_rfc3339()
}
