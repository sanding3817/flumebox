use chrono::{DateTime, Datelike, Duration, Local, NaiveTime, TimeZone, Utc};
use std::collections::HashSet;
use std::sync::Arc;
use tokio::sync::{watch, Mutex};
use uuid::Uuid;

use crate::error::{CoreError, CoreResult};
use crate::protocol::{
    EnqueueDownloadRequest, InspectUrlRequest, ScheduleIntervalKind, ScheduleItem, ScheduleKind,
    UpsertScheduleRequest, PROTOCOL_VERSION,
};
use crate::service::CoreService;

/// Parses `"HH:MM"` (24-hour clock) into `(hour, minute)`.
pub fn parse_hhmm(raw: &str) -> Option<(u32, u32)> {
    let trimmed = raw.trim();
    let (h_str, m_str) = trimmed.split_once(':')?;
    let h: u32 = h_str.trim().parse().ok()?;
    let m: u32 = m_str.trim().parse().ok()?;
    if h < 24 && m < 60 {
        Some((h, m))
    } else {
        None
    }
}

/// Evaluates whether `now_local` falls inside the optional `[active_start, active_end]` window.
/// Supports overnight ranges such as `"20:00"` -> `"03:00"`.
pub fn is_within_active_window(
    now_local: DateTime<Local>,
    active_start: Option<&str>,
    active_end: Option<&str>,
) -> bool {
    let (Some(s_raw), Some(e_raw)) = (
        active_start.map(str::trim).filter(|s| !s.is_empty()),
        active_end.map(str::trim).filter(|s| !s.is_empty()),
    ) else {
        return true;
    };
    let (Some((sh, sm)), Some((eh, em))) = (parse_hhmm(s_raw), parse_hhmm(e_raw)) else {
        return true;
    };

    let now_min = now_local.time().hour_min_total();
    let start_min = sh * 60 + sm;
    let end_min = eh * 60 + em;

    if start_min == end_min {
        true
    } else if start_min < end_min {
        now_min >= start_min && now_min <= end_min
    } else {
        // Overnight window (e.g., 20:00 ~ 03:00)
        now_min >= start_min || now_min <= end_min
    }
}

trait TimeMinutesExt {
    fn hour_min_total(&self) -> u32;
}

impl TimeMinutesExt for NaiveTime {
    fn hour_min_total(&self) -> u32 {
        use chrono::Timelike;
        self.hour() * 60 + self.minute()
    }
}

/// Computes the next UTC execution timestamp for an enabled schedule strictly after `from_local`.
pub fn compute_next_run_at(
    item: &ScheduleItem,
    from_local: DateTime<Local>,
) -> Option<DateTime<Utc>> {
    if !item.enabled {
        return None;
    }
    match item.interval_kind {
        ScheduleIntervalKind::IntervalMinutes => {
            let mins = i64::from(item.interval_minutes.clamp(1, 1440));
            let next_local = from_local + Duration::minutes(mins);
            Some(next_local.with_timezone(&Utc))
        }
        ScheduleIntervalKind::Daily => {
            let (h, m) = item
                .time_of_day
                .as_deref()
                .and_then(parse_hhmm)
                .unwrap_or((4, 0));
            let target_time = NaiveTime::from_hms_opt(h, m, 0)?;
            let mut date = from_local.date_naive();
            let candidate = resolve_local_datetime(date, target_time);
            let chosen = if candidate > from_local {
                candidate
            } else {
                date = date.succ_opt()?;
                resolve_local_datetime(date, target_time)
            };
            Some(chosen.with_timezone(&Utc))
        }
        ScheduleIntervalKind::Weekly => {
            let (h, m) = item
                .time_of_day
                .as_deref()
                .and_then(parse_hhmm)
                .unwrap_or((4, 0));
            let target_wd = item.weekday.unwrap_or(0).min(6);
            let target_time = NaiveTime::from_hms_opt(h, m, 0)?;
            let cur_wd = from_local.weekday().num_days_from_monday() as u8;
            let mut days_ahead = (7 + target_wd - cur_wd) % 7;
            let mut date = from_local.date_naive() + Duration::days(i64::from(days_ahead));
            let mut candidate = resolve_local_datetime(date, target_time);
            if candidate <= from_local {
                days_ahead = 7;
                date = date + Duration::days(i64::from(days_ahead));
                candidate = resolve_local_datetime(date, target_time);
            }
            Some(candidate.with_timezone(&Utc))
        }
    }
}

fn resolve_local_datetime(date: chrono::NaiveDate, time: NaiveTime) -> DateTime<Local> {
    let naive = date.and_time(time);
    Local
        .from_local_datetime(&naive)
        .earliest()
        .or_else(|| Local.from_local_datetime(&naive).latest())
        .unwrap_or_else(Local::now)
}

pub fn validate_schedule_request(req: &UpsertScheduleRequest) -> CoreResult<()> {
    if req.url.trim().is_empty() {
        return Err(CoreError::Validation("예약할 URL을 입력하세요.".to_string()));
    }
    if req.name.trim().is_empty() {
        return Err(CoreError::Validation("예약 이름을 입력하세요.".to_string()));
    }
    if req.interval_kind == ScheduleIntervalKind::IntervalMinutes && req.interval_minutes == 0 {
        return Err(CoreError::Validation(
            "확인 주기는 최소 1분 이상이어야 합니다.".to_string(),
        ));
    }
    if matches!(
        req.interval_kind,
        ScheduleIntervalKind::Daily | ScheduleIntervalKind::Weekly
    ) {
        if let Some(t) = req.time_of_day.as_deref().filter(|s| !s.trim().is_empty()) {
            if parse_hhmm(t).is_none() {
                return Err(CoreError::Validation(format!(
                    "잘못된 실행 시각 형식입니다 (HH:MM): '{t}'"
                )));
            }
        }
    }
    if let Some(wd) = req.weekday {
        if wd > 6 {
            return Err(CoreError::Validation(
                "요일 값은 0(월)~6(일) 사이여야 합니다.".to_string(),
            ));
        }
    }
    if let Some(s) = req
        .active_start_time
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        if parse_hhmm(s).is_none() {
            return Err(CoreError::Validation(format!(
                "잘못된 감시 시작 시각입니다 (HH:MM): '{s}'"
            )));
        }
    }
    if let Some(e) = req
        .active_end_time
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        if parse_hhmm(e).is_none() {
            return Err(CoreError::Validation(format!(
                "잘못된 감시 종료 시각입니다 (HH:MM): '{e}'"
            )));
        }
    }
    Ok(())
}

/// Builds a `ScheduleItem` from an upsert request, preserving prior runtime state on edits.
pub fn build_schedule_item(
    req: UpsertScheduleRequest,
    existing: Option<ScheduleItem>,
) -> CoreResult<ScheduleItem> {
    validate_schedule_request(&req)?;
    let now_utc = Utc::now();
    let now_iso = now_utc.to_rfc3339();
    let id = req
        .id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| existing.as_ref().map(|e| e.id.clone()))
        .unwrap_or_else(|| Uuid::new_v4().to_string());

    let clean_opt = |opt: Option<String>| {
        opt.map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    };

    let mut item = ScheduleItem {
        v: PROTOCOL_VERSION,
        id,
        name: req.name.trim().to_string(),
        url: req.url.trim().to_string(),
        kind: req.kind,
        enabled: req.enabled,
        interval_kind: req.interval_kind,
        interval_minutes: req.interval_minutes.clamp(1, 1440),
        time_of_day: clean_opt(req.time_of_day),
        weekday: req.weekday.map(|w| w.min(6)),
        active_start_time: clean_opt(req.active_start_time),
        active_end_time: clean_opt(req.active_end_time),
        site_profile_id: clean_opt(req.site_profile_id),
        engine_override: req.engine_override,
        quality_preset: req.quality_preset,
        preferred_codec: req.preferred_codec,
        audio_quality: req.audio_quality,
        ffmpeg_preset: req.ffmpeg_preset,
        output_dir: clean_opt(req.output_dir),
        max_items: req.max_items.filter(|&n| n > 0),
        date_after: clean_opt(req.date_after),
        last_checked_at: existing.as_ref().and_then(|e| e.last_checked_at.clone()),
        last_triggered_at: existing.as_ref().and_then(|e| e.last_triggered_at.clone()),
        last_job_id: existing.as_ref().and_then(|e| e.last_job_id.clone()),
        last_status: existing.as_ref().and_then(|e| e.last_status.clone()),
        next_run_at: None,
        created_at: existing
            .as_ref()
            .map(|e| e.created_at.clone())
            .unwrap_or_else(|| now_iso.clone()),
        updated_at: now_iso,
    };

    item.next_run_at = compute_next_run_at(&item, Local::now()).map(|dt| dt.to_rfc3339());
    Ok(item)
}

/// Executes a single schedule evaluation (either due from the background loop or manual "Run Now").
pub async fn run_schedule_evaluation(
    service: &CoreService,
    schedule_id: &str,
    manual: bool,
) -> CoreResult<ScheduleItem> {
    let mut item = service.get_schedule(schedule_id)?;
    let now_local = Local::now();
    let now_iso = Utc::now().to_rfc3339();

    // 1. Active hours check (bypassed only on manual "Run Now")
    if !manual
        && !is_within_active_window(
            now_local,
            item.active_start_time.as_deref(),
            item.active_end_time.as_deref(),
        )
    {
        item.last_checked_at = Some(now_iso.clone());
        item.last_status = Some(format!(
            "감시 시간 외 대기 ({}~{})",
            item.active_start_time.as_deref().unwrap_or(""),
            item.active_end_time.as_deref().unwrap_or("")
        ));
        item.next_run_at = compute_next_run_at(&item, now_local).map(|dt| dt.to_rfc3339());
        item.updated_at = now_iso;
        service.save_schedule_state(&item)?;
        return Ok(item);
    }

    // 2. Duplicate-execution guard: never start a second job while URL is actively downloading/recording
    if service.is_url_active(&item.url).await {
        item.last_checked_at = Some(now_iso.clone());
        item.last_status = Some(match item.kind {
            ScheduleKind::LiveWatch => "🔴 녹화 진행 중 (중복 방지)".to_string(),
            ScheduleKind::PeriodicSync => "수집 진행 중 (중복 방지)".to_string(),
        });
        item.next_run_at = compute_next_run_at(&item, now_local).map(|dt| dt.to_rfc3339());
        item.updated_at = now_iso;
        service.save_schedule_state(&item)?;
        return Ok(item);
    }

    // 3. Branch by ScheduleKind
    match item.kind {
        ScheduleKind::LiveWatch => {
            let inspect = service
                .inspect_url(InspectUrlRequest {
                    v: PROTOCOL_VERSION,
                    url: item.url.clone(),
                    site_profile_id: item.site_profile_id.clone(),
                    engine_override: item.engine_override,
                    force_generic: false,
                    extractor_args: None,
                    cookie_profile_id: None,
                    proxy: None,
                    fetch_metadata: true,
                    ..InspectUrlRequest::default()
                })
                .await;

            item.last_checked_at = Some(now_iso.clone());

            match inspect {
                Ok(resp) if !resp.formats.is_empty() => {
                    // Stream is LIVE -> enqueue recording!
                    match service.enqueue_download(build_enqueue_request(&item)).await {
                        Ok(enq) => {
                            item.last_triggered_at = Some(now_iso.clone());
                            item.last_job_id = Some(enq.job_id);
                            let live_label = resp
                                .title
                                .as_deref()
                                .or(resp.uploader.as_deref())
                                .unwrap_or("방송 감지");
                            item.last_status = Some(format!("🔴 라이브 감지 → 녹화 시작 ({live_label})"));
                        }
                        Err(err) => {
                            item.last_status = Some(format!("녹화 시작 실패: {err}"));
                        }
                    }
                }
                Ok(resp) => {
                    // Offline: silently record status WITHOUT creating a failed job card
                    let detail = resp
                        .warnings
                        .first()
                        .map(|w| {
                            if w.to_ascii_lowercase().contains("no playable streams") {
                                "오프라인 (방송 대기 중)".to_string()
                            } else {
                                format!("오프라인 ({})", w.chars().take(60).collect::<String>())
                            }
                        })
                        .unwrap_or_else(|| "오프라인 (방송 대기 중)".to_string());
                    item.last_status = Some(detail);
                }
                Err(err) => {
                    item.last_status = Some(format!("상태 확인 실패: {err}"));
                }
            }
        }
        ScheduleKind::PeriodicSync => {
            item.last_checked_at = Some(now_iso.clone());
            match service.enqueue_download(build_enqueue_request(&item)).await {
                Ok(enq) => {
                    item.last_triggered_at = Some(now_iso.clone());
                    item.last_job_id = Some(enq.job_id);
                    item.last_status = Some("📅 정기 수집 실행됨 (신규 항목 확인)".to_string());
                }
                Err(err) => {
                    item.last_status = Some(format!("정기 수집 실패: {err}"));
                }
            }
        }
    }

    item.next_run_at = compute_next_run_at(&item, Local::now()).map(|dt| dt.to_rfc3339());
    item.updated_at = Utc::now().to_rfc3339();
    service.save_schedule_state(&item)?;
    Ok(item)
}

fn build_enqueue_request(item: &ScheduleItem) -> EnqueueDownloadRequest {
    EnqueueDownloadRequest {
        v: PROTOCOL_VERSION,
        url: Some(item.url.clone()),
        urls: Vec::new(),
        site_profile_id: item.site_profile_id.clone(),
        engine_override: item.engine_override,
        extractor_args: None,
        force_generic: false,
        ignore_archive: false,
        output_dir: item.output_dir.clone(),
        filename_suffix: None,
        ffmpeg_preset: item.ffmpeg_preset,
        custom_ffmpeg_args: None,
        cookie_profile_id: None,
        proxy: None,
        format: None,
        quality_preset: item.quality_preset,
        preferred_codec: item.preferred_codec,
        audio_quality: item.audio_quality,
        audio_format: None,
        custom_format_expr: None,
        max_items: item.max_items,
        date_after: item.date_after.clone(),
        extra_args: None,
        ..EnqueueDownloadRequest::default()
    }
}

/// Spawns the lightweight background scheduler polling loop (ticks every 15s).
pub fn spawn_scheduler_loop(
    service: Arc<CoreService>,
    in_flight: Arc<Mutex<HashSet<String>>>,
    mut stop_rx: watch::Receiver<bool>,
) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(std::time::Duration::from_secs(15));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    let now_utc = Utc::now();
                    let schedules = match service.list_schedules() {
                        Ok(list) => list,
                        Err(_) => continue,
                    };
                    for sched in schedules {
                        if !sched.enabled {
                            continue;
                        }
                        let is_due = match sched
                            .next_run_at
                            .as_deref()
                            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                        {
                            Some(dt) => dt.with_timezone(&Utc) <= now_utc,
                            None => true,
                        };
                        if !is_due {
                            continue;
                        }

                        {
                            let mut guard = in_flight.lock().await;
                            if !guard.insert(sched.id.clone()) {
                                continue;
                            }
                        }

                        let svc_clone = service.clone();
                        let inflight_clone = in_flight.clone();
                        let sid = sched.id.clone();
                        tokio::spawn(async move {
                            let _ = run_schedule_evaluation(&svc_clone, &sid, false).await;
                            inflight_clone.lock().await.remove(&sid);
                        });
                    }
                }
                changed = stop_rx.changed() => {
                    if changed.is_err() || *stop_rx.borrow() {
                        break;
                    }
                }
            }
        }
    });
}
