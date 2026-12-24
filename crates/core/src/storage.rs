use rusqlite::{params, Connection, OptionalExtension};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::archive;
use crate::error::{CoreError, CoreResult};
use crate::profile::validate_identifier;
use crate::protocol::{
    EngineKind, JobLogEntry, JobStatus, JobSummary, ListJobsFilter, ProgressPayload,
    QueryDownloadHistoryRequest, RoutingSource, ScheduleItem,
};

#[derive(Debug, Clone, Default)]
pub struct SiteHistoryStats {
    pub history_count: u64,
    pub hidden_history_count: u64,
    pub last_downloaded_at: Option<String>,
}

#[derive(Debug, Clone)]
pub struct HistoryDbRow {
    pub summary: JobSummary,
    pub site_id: String,
    pub list_hidden: bool,
}

pub struct Storage {
    conn: Mutex<Connection>,
    archives_dir: PathBuf,
    db_path: PathBuf,
}

impl Storage {
    pub fn open(app_data_dir: &Path) -> CoreResult<Self> {
        let archives_dir = app_data_dir.join("archives");
        fs::create_dir_all(&archives_dir)?;

        let db_path = app_data_dir.join("history.db");
        let conn = Connection::open(&db_path)
            .map_err(|e| CoreError::Storage(format!("failed to open sqlite db: {e}")))?;

        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA foreign_keys = ON;
            PRAGMA busy_timeout = 5000;

            CREATE TABLE IF NOT EXISTS jobs (
                job_id TEXT PRIMARY KEY,
                url TEXT NOT NULL,
                site_profile_id TEXT,
                engine TEXT NOT NULL,
                routing_source TEXT NOT NULL,
                force_generic INTEGER NOT NULL DEFAULT 0,
                status TEXT NOT NULL,
                title TEXT,
                thumbnail_url TEXT,
                quality_label TEXT,
                progress_json TEXT,
                current_stage TEXT NOT NULL DEFAULT 'queued',
                output_dir TEXT NOT NULL,
                saved_files_json TEXT NOT NULL DEFAULT '[]',
                skipped_count INTEGER NOT NULL DEFAULT 0,
                command_line TEXT,
                error_message TEXT,
                request_json TEXT,
                list_hidden INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                completed_at TEXT
            );

            CREATE TABLE IF NOT EXISTS job_logs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                job_id TEXT NOT NULL,
                timestamp TEXT NOT NULL,
                stream TEXT NOT NULL,
                line TEXT NOT NULL,
                FOREIGN KEY (job_id) REFERENCES jobs(job_id) ON DELETE CASCADE
            );

            CREATE INDEX IF NOT EXISTS idx_job_logs_job_id ON job_logs(job_id, id);
            CREATE INDEX IF NOT EXISTS idx_jobs_created_at ON jobs(created_at DESC);

            CREATE TABLE IF NOT EXISTS schedules (
                id TEXT PRIMARY KEY,
                payload_json TEXT NOT NULL,
                enabled INTEGER NOT NULL DEFAULT 1,
                next_run_at TEXT,
                updated_at TEXT NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_schedules_updated_at ON schedules(updated_at DESC);
            ",
        )
        .map_err(|e| CoreError::Storage(format!("failed to initialize schema: {e}")))?;

        let storage = Self {
            conn: Mutex::new(conn),
            archives_dir,
            db_path,
        };
        storage.migrate_jobs_columns()?;
        storage.recover_interrupted_jobs()?;
        Ok(storage)
    }

    fn migrate_jobs_columns(&self) -> CoreResult<()> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        let mut stmt = conn
            .prepare("PRAGMA table_info(jobs);")
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        let cols: Vec<String> = stmt
            .query_map([], |r| r.get::<_, String>(1))
            .map_err(|e| CoreError::Storage(e.to_string()))?
            .filter_map(|r| r.ok())
            .collect();
        drop(stmt);

        if !cols.iter().any(|c| c == "thumbnail_url") {
            conn.execute("ALTER TABLE jobs ADD COLUMN thumbnail_url TEXT;", [])
                .map_err(|e| CoreError::Storage(e.to_string()))?;
        }
        if !cols.iter().any(|c| c == "quality_label") {
            conn.execute("ALTER TABLE jobs ADD COLUMN quality_label TEXT;", [])
                .map_err(|e| CoreError::Storage(e.to_string()))?;
        }
        if !cols.iter().any(|c| c == "list_hidden") {
            conn.execute(
                "ALTER TABLE jobs ADD COLUMN list_hidden INTEGER NOT NULL DEFAULT 0;",
                [],
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        }
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_jobs_site_hidden ON jobs(site_profile_id, list_hidden, updated_at DESC);",
            [],
        )
        .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn archives_dir(&self) -> &Path {
        &self.archives_dir
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    pub fn db_file_bytes(&self) -> u64 {
        let mut total = fs::metadata(&self.db_path).map(|m| m.len()).unwrap_or(0);
        let wal = self.db_path.with_file_name("history.db-wal");
        if wal.is_file() {
            total = total.saturating_add(fs::metadata(wal).map(|m| m.len()).unwrap_or(0));
        }
        total
    }

    pub fn journal_mode(&self) -> CoreResult<String> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        let mode: String = conn
            .query_row("PRAGMA journal_mode;", [], |r| r.get(0))
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(mode)
    }

    pub fn archive_path_for(&self, site_key: &str) -> PathBuf {
        let safe = if validate_identifier(site_key, "site key").is_ok() {
            site_key
        } else {
            "generic"
        };
        self.archives_dir.join(format!("{safe}.txt"))
    }

    pub fn remove_archive_entries(&self, site_key: &str, tokens: &[String]) -> CoreResult<usize> {
        let safe = if validate_identifier(site_key, "site key").is_ok() {
            site_key
        } else {
            "generic"
        };
        let Some(path) = archive::resolve_archive_file(&self.archives_dir, safe) else {
            return Ok(0);
        };
        archive::remove_archive_entries_by_tokens(&path, safe, tokens)
    }

    pub fn clear_all_archives(&self) -> CoreResult<usize> {
        let mut cleared = 0usize;
        if !self.archives_dir.is_dir() {
            return Ok(0);
        }
        for entry in fs::read_dir(&self.archives_dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.is_file()
                && path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("txt"))
                    .unwrap_or(false)
            {
                fs::remove_file(&path)?;
                cleared += 1;
            }
        }
        Ok(cleared)
    }

    fn recover_interrupted_jobs(&self) -> CoreResult<()> {
        let now = chrono::Utc::now().to_rfc3339();
        let conn = self.conn.lock().expect("storage lock poisoned");
        conn.execute(
            "UPDATE jobs
             SET status = 'cancelled',
                 current_stage = 'cancelled',
                 error_message = COALESCE(error_message, 'Interrupted by previous shutdown'),
                 updated_at = ?1,
                 completed_at = ?1
             WHERE status IN ('queued', 'analyzing', 'running', 'post_processing', 'paused')",
            params![now],
        )
        .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn insert_job(&self, job: &JobSummary, request_json: Option<&str>) -> CoreResult<()> {
        let engine_str = job.engine.as_str();
        let routing_str = serde_json::to_string(&job.routing_source)
            .unwrap_or_else(|_| "\"generic_fallback\"".to_string())
            .trim_matches('"')
            .to_string();
        let progress_json = job
            .progress
            .as_ref()
            .and_then(|p| serde_json::to_string(p).ok());
        let saved_files_json =
            serde_json::to_string(&job.saved_files).unwrap_or_else(|_| "[]".to_string());

        let conn = self.conn.lock().expect("storage lock poisoned");
        conn.execute(
            "INSERT INTO jobs (
                job_id, url, site_profile_id, engine, routing_source, force_generic,
                status, title, thumbnail_url, quality_label, progress_json, current_stage, output_dir,
                saved_files_json, skipped_count, command_line, error_message,
                request_json, created_at, updated_at, completed_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21)",
            params![
                job.job_id,
                job.url,
                job.site_profile_id,
                engine_str,
                routing_str,
                if job.force_generic { 1 } else { 0 },
                job.status.as_str(),
                job.title,
                job.thumbnail_url,
                job.quality_label,
                progress_json,
                job.current_stage,
                job.output_dir,
                saved_files_json,
                job.skipped_count as i64,
                job.command_line,
                job.error_message,
                request_json,
                job.created_at,
                job.updated_at,
                job.completed_at,
            ],
        )
        .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn update_job(&self, job: &JobSummary) -> CoreResult<()> {
        let routing_str = serde_json::to_string(&job.routing_source)
            .unwrap_or_else(|_| "\"generic_fallback\"".to_string())
            .trim_matches('"')
            .to_string();
        let progress_json = job
            .progress
            .as_ref()
            .and_then(|p| serde_json::to_string(p).ok());
        let saved_files_json =
            serde_json::to_string(&job.saved_files).unwrap_or_else(|_| "[]".to_string());

        let conn = self.conn.lock().expect("storage lock poisoned");
        conn.execute(
            "UPDATE jobs SET
                site_profile_id = ?2,
                engine = ?3,
                routing_source = ?4,
                force_generic = ?5,
                status = ?6,
                title = ?7,
                thumbnail_url = ?8,
                quality_label = ?9,
                progress_json = ?10,
                current_stage = ?11,
                output_dir = ?12,
                saved_files_json = ?13,
                skipped_count = ?14,
                command_line = ?15,
                error_message = ?16,
                updated_at = ?17,
                completed_at = ?18
             WHERE job_id = ?1",
            params![
                job.job_id,
                job.site_profile_id,
                job.engine.as_str(),
                routing_str,
                if job.force_generic { 1 } else { 0 },
                job.status.as_str(),
                job.title,
                job.thumbnail_url,
                job.quality_label,
                progress_json,
                job.current_stage,
                job.output_dir,
                saved_files_json,
                job.skipped_count as i64,
                job.command_line,
                job.error_message,
                job.updated_at,
                job.completed_at,
            ],
        )
        .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn get_job(&self, job_id: &str) -> CoreResult<JobSummary> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        conn.query_row(
            "SELECT job_id, url, site_profile_id, engine, routing_source, force_generic,
                    status, title, thumbnail_url, quality_label, progress_json, current_stage, output_dir,
                    saved_files_json, skipped_count, command_line, error_message,
                    created_at, updated_at, completed_at
             FROM jobs WHERE job_id = ?1",
            params![job_id],
            row_to_job_summary,
        )
        .optional()
        .map_err(|e| CoreError::Storage(e.to_string()))?
        .ok_or_else(|| CoreError::NotFound(format!("job '{job_id}' not found")))
    }

    pub fn delete_job(&self, job_id: &str) -> CoreResult<JobSummary> {
        let existing = self.get_job(job_id)?;
        let conn = self.conn.lock().expect("storage lock poisoned");
        conn.execute("DELETE FROM jobs WHERE job_id = ?1", params![job_id])
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(existing)
    }

    pub fn get_job_request_json(&self, job_id: &str) -> CoreResult<Option<String>> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        conn.query_row(
            "SELECT request_json FROM jobs WHERE job_id = ?1",
            params![job_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| CoreError::Storage(e.to_string()))
        .map(|opt| opt.flatten())
    }

    pub fn update_job_request_json(
        &self,
        job_id: &str,
        request_json: Option<&str>,
    ) -> CoreResult<()> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        conn.execute(
            "UPDATE jobs SET request_json = ?2 WHERE job_id = ?1",
            params![job_id, request_json],
        )
        .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }

    /// Finds the most recently updated terminal job matching the given URL
    /// (ignoring trailing slashes) so re-downloading / periodic update checks
    /// reuse the existing card in-place instead of creating duplicates.
    pub fn find_latest_terminal_job_by_url(&self, url: &str) -> CoreResult<Option<JobSummary>> {
        let target_norm = normalize_job_url(url);
        if target_norm.is_empty() {
            return Ok(None);
        }
        let conn = self.conn.lock().expect("storage lock poisoned");
        let mut stmt = conn
            .prepare(
                "SELECT job_id, url, site_profile_id, engine, routing_source, force_generic,
                        status, title, thumbnail_url, quality_label, progress_json, current_stage, output_dir,
                        saved_files_json, skipped_count, command_line, error_message,
                        created_at, updated_at, completed_at
                 FROM jobs
                 WHERE status IN ('completed', 'failed', 'cancelled')
                 ORDER BY updated_at DESC, created_at DESC
                 LIMIT 500",
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map([], row_to_job_summary)
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        for r in rows {
            let job = r.map_err(|e| CoreError::Storage(e.to_string()))?;
            if normalize_job_url(&job.url) == target_norm {
                return Ok(Some(job));
            }
        }
        Ok(None)
    }

    pub fn list_jobs(&self, filter: &ListJobsFilter) -> CoreResult<Vec<JobSummary>> {
        let mut clauses = vec!["list_hidden = 0"];
        let mut values: Vec<rusqlite::types::Value> = Vec::new();

        if let Some(status) = filter.status {
            clauses.push("status = ?");
            values.push(rusqlite::types::Value::Text(status.as_str().to_string()));
        }
        if let Some(pid) = filter.site_profile_id.as_deref().filter(|s| !s.is_empty()) {
            clauses.push("site_profile_id = ?");
            values.push(rusqlite::types::Value::Text(pid.to_string()));
        }
        if let Some(engine) = filter.engine {
            clauses.push("engine = ?");
            values.push(rusqlite::types::Value::Text(engine.as_str().to_string()));
        }

        let where_sql = format!("WHERE {}", clauses.join(" AND "));
        let limit = filter.limit.unwrap_or(200).clamp(1, 1000);
        let sql = format!(
            "SELECT job_id, url, site_profile_id, engine, routing_source, force_generic,
                    status, title, thumbnail_url, quality_label, progress_json, current_stage, output_dir,
                    saved_files_json, skipped_count, command_line, error_message,
                    created_at, updated_at, completed_at
             FROM jobs {where_sql}
             ORDER BY updated_at DESC, created_at DESC
             LIMIT {limit}"
        );

        let conn = self.conn.lock().expect("storage lock poisoned");
        let mut stmt = conn
            .prepare(&sql)
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(values), row_to_job_summary)
            .map_err(|e| CoreError::Storage(e.to_string()))?;

        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| CoreError::Storage(e.to_string()))?);
        }
        Ok(out)
    }

    pub fn set_job_list_hidden(&self, job_id: &str, hidden: bool) -> CoreResult<()> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        let affected = conn
            .execute(
                "UPDATE jobs SET list_hidden = ?2 WHERE job_id = ?1",
                params![job_id, if hidden { 1 } else { 0 }],
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        if affected == 0 {
            return Err(CoreError::NotFound(format!("job '{job_id}' not found")));
        }
        Ok(())
    }

    pub fn active_site_ids_in_db(&self) -> CoreResult<HashSet<String>> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        let mut stmt = conn
            .prepare(
                "SELECT DISTINCT COALESCE(NULLIF(site_profile_id, ''), 'generic')
                 FROM jobs
                 WHERE status IN ('queued', 'analyzing', 'running', 'post_processing', 'paused')",
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        let mut out = HashSet::new();
        for row in rows {
            out.insert(row.map_err(|e| CoreError::Storage(e.to_string()))?);
        }
        Ok(out)
    }

    pub fn site_history_stats(&self) -> CoreResult<HashMap<String, SiteHistoryStats>> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        let mut stmt = conn
            .prepare(
                "SELECT COALESCE(NULLIF(site_profile_id, ''), 'generic') AS site_id,
                        COUNT(*),
                        SUM(CASE WHEN list_hidden != 0 THEN 1 ELSE 0 END),
                        MAX(updated_at)
                 FROM jobs
                 GROUP BY site_id",
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map([], |r| {
                let site_id: String = r.get(0)?;
                let total: i64 = r.get(1)?;
                let hidden: i64 = r.get::<_, Option<i64>>(2)?.unwrap_or(0);
                let max_upd: Option<String> = r.get(3)?;
                Ok((
                    site_id,
                    SiteHistoryStats {
                        history_count: total.max(0) as u64,
                        hidden_history_count: hidden.max(0) as u64,
                        last_downloaded_at: max_upd,
                    },
                ))
            })
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        let mut out = HashMap::new();
        for row in rows {
            let (site_id, stats) = row.map_err(|e| CoreError::Storage(e.to_string()))?;
            out.insert(site_id, stats);
        }
        Ok(out)
    }

    pub fn query_history_rows(
        &self,
        req: &QueryDownloadHistoryRequest,
    ) -> CoreResult<(u64, Vec<HistoryDbRow>)> {
        let mut clauses: Vec<String> = Vec::new();
        let mut values: Vec<rusqlite::types::Value> = Vec::new();

        if let Some(site_id) = req.site_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            clauses.push("COALESCE(NULLIF(site_profile_id, ''), 'generic') = ?".to_string());
            values.push(rusqlite::types::Value::Text(site_id.to_string()));
        }
        if let Some(status) = req.status {
            clauses.push("status = ?".to_string());
            values.push(rusqlite::types::Value::Text(status.as_str().to_string()));
        }
        if !req.include_hidden {
            clauses.push("list_hidden = 0".to_string());
        }
        if let Some(q) = req.query.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let like = format_like_escape(&q.to_lowercase());
            clauses.push(
                "(lower(COALESCE(title, '')) LIKE ? ESCAPE '\\' \
                 OR lower(url) LIKE ? ESCAPE '\\' \
                 OR lower(COALESCE(site_profile_id, '')) LIKE ? ESCAPE '\\' \
                 OR lower(output_dir) LIKE ? ESCAPE '\\' \
                 OR lower(engine) LIKE ? ESCAPE '\\')"
                    .to_string(),
            );
            for _ in 0..5 {
                values.push(rusqlite::types::Value::Text(like.clone()));
            }
        }

        let where_sql = if clauses.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", clauses.join(" AND "))
        };
        let limit = req.limit.unwrap_or(50).clamp(1, 500);
        let offset = req.offset.unwrap_or(0);

        let conn = self.conn.lock().expect("storage lock poisoned");
        let count_sql = format!("SELECT COUNT(*) FROM jobs {where_sql}");
        let total_count: i64 = conn
            .query_row(
                &count_sql,
                rusqlite::params_from_iter(values.clone()),
                |r| r.get(0),
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;

        let mut fetch_vals = values;
        fetch_vals.push(rusqlite::types::Value::Integer(limit as i64));
        fetch_vals.push(rusqlite::types::Value::Integer(offset as i64));
        let sql = format!(
            "SELECT job_id, url, site_profile_id, engine, routing_source, force_generic,
                    status, title, thumbnail_url, quality_label, progress_json, current_stage, output_dir,
                    saved_files_json, skipped_count, command_line, error_message,
                    created_at, updated_at, completed_at,
                    list_hidden, COALESCE(NULLIF(site_profile_id, ''), 'generic')
             FROM jobs {where_sql}
             ORDER BY updated_at DESC, created_at DESC
             LIMIT ? OFFSET ?"
        );
        let mut stmt = conn
            .prepare(&sql)
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(fetch_vals), |r| {
                let summary = row_to_job_summary(r)?;
                let list_hidden = r.get::<_, i64>(20)? != 0;
                let site_id: String = r.get(21)?;
                Ok(HistoryDbRow {
                    summary,
                    site_id,
                    list_hidden,
                })
            })
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| CoreError::Storage(e.to_string()))?);
        }
        Ok((total_count.max(0) as u64, out))
    }

    pub fn get_jobs_by_ids(&self, ids: &[String]) -> CoreResult<Vec<JobSummary>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let conn = self.conn.lock().expect("storage lock poisoned");
        let mut out = Vec::new();
        for id in ids {
            let trimmed = id.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some(job) = conn
                .query_row(
                    "SELECT job_id, url, site_profile_id, engine, routing_source, force_generic,
                            status, title, thumbnail_url, quality_label, progress_json, current_stage, output_dir,
                            saved_files_json, skipped_count, command_line, error_message,
                            created_at, updated_at, completed_at
                     FROM jobs WHERE job_id = ?1",
                    params![trimmed],
                    row_to_job_summary,
                )
                .optional()
                .map_err(|e| CoreError::Storage(e.to_string()))?
            {
                out.push(job);
            }
        }
        Ok(out)
    }

    pub fn delete_jobs_by_ids(&self, ids: &[String]) -> CoreResult<usize> {
        if ids.is_empty() {
            return Ok(0);
        }
        let mut conn = self.conn.lock().expect("storage lock poisoned");
        let tx = conn
            .transaction()
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        let mut deleted = 0usize;
        for id in ids {
            let trimmed = id.trim();
            if trimmed.is_empty() {
                continue;
            }
            deleted += tx
                .execute("DELETE FROM jobs WHERE job_id = ?1", params![trimmed])
                .map_err(|e| CoreError::Storage(e.to_string()))?;
        }
        tx.commit()
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(deleted)
    }

    pub fn list_terminal_jobs_for_bulk_delete(
        &self,
        site_id: Option<&str>,
        statuses: &[JobStatus],
    ) -> CoreResult<(Vec<JobSummary>, usize)> {
        let mut active_sql = String::from(
            "SELECT COUNT(*) FROM jobs WHERE status IN ('queued', 'analyzing', 'running', 'post_processing', 'paused')",
        );
        let mut active_vals: Vec<rusqlite::types::Value> = Vec::new();

        let mut clauses: Vec<String> = Vec::new();
        let mut values: Vec<rusqlite::types::Value> = Vec::new();
        if let Some(sid) = site_id.map(str::trim).filter(|s| !s.is_empty()) {
            active_sql.push_str(" AND COALESCE(NULLIF(site_profile_id, ''), 'generic') = ?");
            active_vals.push(rusqlite::types::Value::Text(sid.to_string()));
            clauses.push("COALESCE(NULLIF(site_profile_id, ''), 'generic') = ?".to_string());
            values.push(rusqlite::types::Value::Text(sid.to_string()));
        }

        let placeholders: Vec<&str> = statuses
            .iter()
            .map(|st| {
                values.push(rusqlite::types::Value::Text(st.as_str().to_string()));
                "?"
            })
            .collect();
        clauses.push(format!("status IN ({})", placeholders.join(", ")));

        let sql = format!(
            "SELECT job_id, url, site_profile_id, engine, routing_source, force_generic,
                    status, title, thumbnail_url, quality_label, progress_json, current_stage, output_dir,
                    saved_files_json, skipped_count, command_line, error_message,
                    created_at, updated_at, completed_at
             FROM jobs WHERE {}",
            clauses.join(" AND ")
        );

        let conn = self.conn.lock().expect("storage lock poisoned");
        let skipped_active: i64 = conn
            .query_row(&active_sql, rusqlite::params_from_iter(active_vals), |r| {
                r.get(0)
            })
            .map_err(|e| CoreError::Storage(e.to_string()))?;

        let mut stmt = conn
            .prepare(&sql)
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(values), row_to_job_summary)
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| CoreError::Storage(e.to_string()))?);
        }
        Ok((out, skipped_active.max(0) as usize))
    }

    pub fn vacuum_db(&self) -> CoreResult<(u64, u64)> {
        let before = self.db_file_bytes();
        let conn = self.conn.lock().expect("storage lock poisoned");
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
        conn.execute_batch("VACUUM;")
            .map_err(|e| CoreError::Storage(format!("VACUUM failed: {e}")))?;
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
        drop(conn);
        let after = self.db_file_bytes();
        Ok((before, after))
    }

    pub fn append_log(&self, job_id: &str, timestamp: &str, stream: &str, line: &str) -> CoreResult<()> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        conn.execute(
            "INSERT INTO job_logs (job_id, timestamp, stream, line) VALUES (?1, ?2, ?3, ?4)",
            params![job_id, timestamp, stream, line],
        )
        .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn get_logs(&self, job_id: &str, limit: usize) -> CoreResult<Vec<JobLogEntry>> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        let mut stmt = conn
            .prepare(
                "SELECT timestamp, stream, line FROM (
                    SELECT id, timestamp, stream, line FROM job_logs
                    WHERE job_id = ?1
                    ORDER BY id DESC
                    LIMIT ?2
                 ) ORDER BY id ASC",
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(params![job_id, limit as i64], |r| {
                Ok(JobLogEntry {
                    timestamp: r.get(0)?,
                    stream: r.get(1)?,
                    line: r.get(2)?,
                })
            })
            .map_err(|e| CoreError::Storage(e.to_string()))?;

        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| CoreError::Storage(e.to_string()))?);
        }
        Ok(out)
    }

    // ── Schedule persistence ──────────────────────────────────────────────

    pub fn list_schedules(&self) -> CoreResult<Vec<ScheduleItem>> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        let mut stmt = conn
            .prepare(
                "SELECT payload_json FROM schedules ORDER BY enabled DESC, updated_at DESC",
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        let mut out = Vec::new();
        for row in rows {
            let raw = row.map_err(|e| CoreError::Storage(e.to_string()))?;
            if let Ok(item) = serde_json::from_str::<ScheduleItem>(&raw) {
                out.push(item);
            }
        }
        Ok(out)
    }

    pub fn get_schedule(&self, id: &str) -> CoreResult<ScheduleItem> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        let raw: Option<String> = conn
            .query_row(
                "SELECT payload_json FROM schedules WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        let raw = raw.ok_or_else(|| CoreError::NotFound(format!("schedule '{id}' not found")))?;
        serde_json::from_str::<ScheduleItem>(&raw)
            .map_err(|e| CoreError::Storage(format!("corrupt schedule JSON '{id}': {e}")))
    }

    pub fn upsert_schedule(&self, item: &ScheduleItem) -> CoreResult<()> {
        let json = serde_json::to_string(item)
            .map_err(|e| CoreError::Internal(format!("serialize schedule failed: {e}")))?;
        let conn = self.conn.lock().expect("storage lock poisoned");
        conn.execute(
            "INSERT INTO schedules (id, payload_json, enabled, next_run_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET
                payload_json = excluded.payload_json,
                enabled = excluded.enabled,
                next_run_at = excluded.next_run_at,
                updated_at = excluded.updated_at",
            params![
                item.id,
                json,
                if item.enabled { 1 } else { 0 },
                item.next_run_at,
                item.updated_at,
            ],
        )
        .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn delete_schedule(&self, id: &str) -> CoreResult<()> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        let affected = conn
            .execute("DELETE FROM schedules WHERE id = ?1", params![id])
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        if affected == 0 {
            return Err(CoreError::NotFound(format!("schedule '{id}' not found")));
        }
        Ok(())
    }
}

pub(crate) fn normalize_job_url(url: &str) -> String {
    url.trim().trim_end_matches('/').to_string()
}

fn format_like_escape(token: &str) -> String {
    let mut out = String::with_capacity(token.len() + 2);
    out.push('%');
    for ch in token.chars() {
        match ch {
            '\\' | '%' | '_' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out.push('%');
    out
}

fn row_to_job_summary(r: &rusqlite::Row<'_>) -> rusqlite::Result<JobSummary> {
    let engine_s: String = r.get(3)?;
    let routing_s: String = r.get(4)?;
    let status_s: String = r.get(6)?;
    let progress_json: Option<String> = r.get(10)?;
    let saved_files_json: String = r.get(13)?;
    let skipped_i64: i64 = r.get(14)?;

    let engine = engine_s.parse::<EngineKind>().unwrap_or(EngineKind::YtDlp);
    let routing_source = serde_json::from_str::<RoutingSource>(&format!("\"{routing_s}\""))
        .unwrap_or(RoutingSource::GenericFallback);
    let status = status_s.parse::<JobStatus>().unwrap_or(JobStatus::Failed);
    let progress = progress_json
        .as_deref()
        .and_then(|j| serde_json::from_str::<ProgressPayload>(j).ok());
    let saved_files =
        serde_json::from_str::<Vec<String>>(&saved_files_json).unwrap_or_default();

    Ok(JobSummary {
        job_id: r.get(0)?,
        url: r.get(1)?,
        site_profile_id: r.get(2)?,
        engine,
        routing_source,
        force_generic: r.get::<_, i64>(5)? != 0,
        status,
        title: r.get(7)?,
        thumbnail_url: r.get(8)?,
        quality_label: r.get(9)?,
        progress,
        current_stage: r.get(11)?,
        output_dir: r.get(12)?,
        saved_files,
        skipped_count: skipped_i64.max(0) as u64,
        command_line: r.get(15)?,
        error_message: r.get(16)?,
        created_at: r.get(17)?,
        updated_at: r.get(18)?,
        completed_at: r.get(19)?,
    })
}
