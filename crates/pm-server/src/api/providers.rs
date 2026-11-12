//! C5 · Providers (prestataires) — who comes, which days, how many they can take.
//!
//! The catalogue says *what* a service is. This says *who delivers it* and
//! *when they are there*, which is the difference between a list of services
//! and a planning. A ward's real questions are "is the hairdresser here on
//! Thursday" and "can he still take a third patient", and neither can be
//! answered from a catalogue line that only knows a duration.
//!
//! Availability is per weekday and per provider, on the `visiting_hours`
//! shape: wall-clock `HH:MM` text, Monday = 0. Capacity is a count of
//! appointments rather than a budget of minutes, because "three chairs left"
//! is what the desk reasons in, and a minute budget would quietly depend on
//! which mix of services happened to be booked that morning.
//!
//! **A provider with no hours configured is not gated.** That is deliberate:
//! a hospital adopting this mid-week should not find every existing service
//! unbookable on the day the feature lands. The window only starts to bind
//! once somebody writes down the window.

use std::collections::{HashMap, HashSet};

use axum::extract::{Path, Query, State};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::api::rounds::publish;
use crate::api::services::{load_booking, to_booking};
use crate::api::{hospital_tz, parse_time};
use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

const MODULE: &str = "services";

/// A week is the unit the user asked for; three weeks is the most anyone
/// plans a barber for, and it keeps the grid on one screen.
const MAX_HORIZON_DAYS: i64 = 21;

/// A multi-day booking longer than this is almost certainly a mistake, and
/// the cost of being wrong is a week of unwanted haircuts.
const MAX_SERIES_DAYS: i64 = 31;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/providers", get(list_providers).post(upsert_provider))
        .route("/providers/{id}", delete(delete_provider))
        .route("/providers/{id}/hours", post(set_hours))
        .route("/providers/{id}/hours/{day}", delete(clear_hours))
        .route("/planning", get(planning))
        .route("/bookings/bulk", post(create_bulk))
        .route("/bookings/series/{id}/cancel", post(cancel_series))
}

// ---------------------------------------------------------------------------
// Shapes
// ---------------------------------------------------------------------------

#[derive(Serialize, sqlx::FromRow)]
pub struct ProviderService {
    pub id: Uuid,
    pub code: String,
    pub label: String,
    pub category: String,
    pub duration_min: i32,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct ProviderHour {
    pub id: Uuid,
    /// `smallint` in the schema, Monday = 0.
    pub day_of_week: i16,
    pub starts: String,
    pub ends: String,
    pub max_appts: i32,
}

#[derive(Serialize)]
pub struct ProviderView {
    pub id: Uuid,
    pub name: String,
    pub kind: String,
    pub contact: Option<String>,
    pub is_active: bool,
    /// The catalogue lines this provider delivers.
    pub services: Vec<ProviderService>,
    /// Only the days that were written down. A missing day is not "closed",
    /// it is "no window declared" — see the module note.
    pub hours: Vec<ProviderHour>,
}

#[derive(Serialize)]
pub struct PlanningAppt {
    pub id: Uuid,
    /// Wall clock in the hospital's timezone, `HH:MM`.
    pub time: String,
    pub patient_name: String,
    pub unit_id: Option<Uuid>,
    pub unit_name: Option<String>,
    pub item_label: String,
    pub status: String,
}

#[derive(Serialize)]
pub struct PlanningDay {
    pub date: String,
    pub weekday: u32,
    pub open: bool,
    pub starts: Option<String>,
    pub ends: Option<String>,
    pub max: Option<i32>,
    /// Every live appointment that day, whoever can see it. This is the
    /// number capacity is measured against, so it is never scope-filtered.
    pub booked: i64,
    /// The appointments inside the viewer's périmètre. May be shorter than
    /// `booked`, which is why the grid says "hors périmètre" rather than
    /// pretending the day is emptier than it is.
    pub listed: Vec<PlanningAppt>,
}

#[derive(Serialize)]
pub struct PlanningProvider {
    pub id: Uuid,
    pub name: String,
    pub kind: String,
    pub is_active: bool,
    pub services: Vec<String>,
    pub days: Vec<PlanningDay>,
}

#[derive(Serialize)]
pub struct PlanningResponse {
    pub from: String,
    pub days: i64,
    pub timezone: String,
    pub providers: Vec<PlanningProvider>,
}

// ---------------------------------------------------------------------------
// Registry
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct UpsertProvider {
    pub name: String,
    pub kind: Option<String>,
    pub contact: Option<String>,
    pub is_active: Option<bool>,
    /// Catalogue codes this provider delivers. When present it replaces the
    /// provider's whole set — the editor shows checkboxes, not a delta.
    pub service_codes: Option<Vec<String>>,
}

async fn list_providers(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<Vec<ProviderView>>> {
    crate::modules::require(&user, MODULE)?;
    let ids = sqlx::query_as::<_, (Uuid, String, String, Option<String>, bool)>(
        "SELECT id, name, kind, contact, is_active FROM service_providers ORDER BY name",
    )
    .fetch_all(&state.pool)
    .await?;

    let mut providers = Vec::with_capacity(ids.len());
    for (id, name, kind, contact, is_active) in ids {
        providers.push(load_provider(&state, id, name, kind, contact, is_active).await?);
    }
    Ok(Json(providers))
}

/// One provider with its catalogue lines and its declared week.
async fn load_provider(
    state: &AppState,
    id: Uuid,
    name: String,
    kind: String,
    contact: Option<String>,
    is_active: bool,
) -> ApiResult<ProviderView> {
    let services = sqlx::query_as::<_, ProviderService>(
        "SELECT id, code, label, category, duration_min FROM service_items
          WHERE provider_id = $1 ORDER BY label",
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await?;

    let hours = sqlx::query_as::<_, ProviderHour>(
        "SELECT id, day_of_week, starts, ends, max_appts FROM provider_hours
          WHERE provider_id = $1 ORDER BY day_of_week",
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await?;

    Ok(ProviderView {
        id,
        name,
        kind,
        contact,
        is_active,
        services,
        hours,
    })
}

async fn upsert_provider(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<UpsertProvider>,
) -> ApiResult<Json<ProviderView>> {
    crate::modules::require(&user, MODULE)?;
    let name = body.name.trim();
    ApiError::ensure(
        !name.is_empty(),
        ApiError::BadRequest,
        "a provider needs a name",
    )?;
    let kind = body.kind.as_deref().unwrap_or("external");
    ApiError::ensure(
        matches!(kind, "internal" | "external"),
        ApiError::BadRequest,
        "a provider is either internal or external",
    )?;

    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO service_providers (id, name, kind, contact, is_active)
         VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (lower(name)) DO UPDATE
           SET kind = EXCLUDED.kind,
               contact = COALESCE(EXCLUDED.contact, service_providers.contact),
               is_active = EXCLUDED.is_active
         RETURNING id",
    )
    .bind(Uuid::now_v7())
    .bind(name)
    .bind(kind)
    .bind(
        body.contact
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty()),
    )
    .bind(body.is_active.unwrap_or(true))
    .fetch_one(&state.pool)
    .await?;

    if let Some(codes) = &body.service_codes {
        // Full replace, so unticking a line in the editor actually unticks it.
        sqlx::query("UPDATE service_items SET provider_id = NULL WHERE provider_id = $1")
            .bind(id)
            .execute(&state.pool)
            .await?;
        for code in codes {
            let hit = sqlx::query_as::<_, (String,)>(
                "UPDATE service_items SET provider_id = $1
                  WHERE code = $2 AND category <> 'rental' RETURNING code",
            )
            .bind(id)
            .bind(code.trim())
            .fetch_optional(&state.pool)
            .await?;
            ApiError::ensure(
                hit.is_some(),
                ApiError::BadRequest,
                format!("`{}` is not a bookable service", code.trim()),
            )?;
        }
    }

    let view = load_provider(
        &state,
        id,
        name.to_string(),
        kind.to_string(),
        body.contact.map(|s| s.trim().to_string()),
        body.is_active.unwrap_or(true),
    )
    .await?;
    publish(&state, MODULE, "provider.changed", id);
    Ok(Json(view))
}

async fn delete_provider(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    crate::modules::require(&user, MODULE)?;
    let res = sqlx::query("DELETE FROM service_providers WHERE id = $1")
        .bind(id)
        .execute(&state.pool)
        .await?;
    ApiError::ensure(
        res.rows_affected() > 0,
        ApiError::NotFound,
        "that provider was not found",
    )?;
    publish(&state, MODULE, "provider.changed", id);
    Ok(Json(serde_json::json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct SetHours {
    pub day_of_week: i32,
    pub starts: String,
    pub ends: String,
    pub max_appts: i32,
}

async fn set_hours(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<SetHours>,
) -> ApiResult<Json<ProviderHour>> {
    crate::modules::require(&user, MODULE)?;
    ApiError::ensure(
        (0..=6).contains(&body.day_of_week),
        ApiError::BadRequest,
        "day_of_week runs from 0 (Monday) to 6 (Sunday)",
    )?;
    let starts = parse_hhmm(&body.starts)?;
    let ends = parse_hhmm(&body.ends)?;
    ApiError::ensure(
        starts < ends,
        ApiError::BadRequest,
        "the end of a window has to come after its start",
    )?;
    ApiError::ensure(
        body.max_appts > 0,
        ApiError::BadRequest,
        "a day has to have room for at least one appointment",
    )?;

    let row = sqlx::query_as::<_, ProviderHour>(
        "INSERT INTO provider_hours (id, provider_id, day_of_week, starts, ends, max_appts)
         VALUES ($1, $2, $3, $4, $5, $6)
         ON CONFLICT (provider_id, day_of_week) DO UPDATE
           SET starts = EXCLUDED.starts, ends = EXCLUDED.ends, max_appts = EXCLUDED.max_appts
         RETURNING id, day_of_week, starts, ends, max_appts",
    )
    .bind(Uuid::now_v7())
    .bind(id)
    .bind(body.day_of_week as i16)
    .bind(body.starts.clone())
    .bind(body.ends.clone())
    .bind(body.max_appts)
    .fetch_one(&state.pool)
    .await?;

    publish(&state, MODULE, "provider.changed", id);
    Ok(Json(row))
}

async fn clear_hours(
    State(state): State<AppState>,
    user: AuthUser,
    Path((id, day)): Path<(Uuid, i16)>,
) -> ApiResult<Json<serde_json::Value>> {
    crate::modules::require(&user, MODULE)?;
    sqlx::query("DELETE FROM provider_hours WHERE provider_id = $1 AND day_of_week = $2")
        .bind(id)
        .bind(day)
        .execute(&state.pool)
        .await?;
    publish(&state, MODULE, "provider.changed", id);
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// `HH:MM`, strictly. A window typed as "8am" is not a time the server can
/// compare against, and guessing here is how a day ends up open at midnight.
fn parse_hhmm(raw: &str) -> Result<NaiveTime, ApiError> {
    NaiveTime::parse_from_str(raw.trim(), "%H:%M")
        .map_err(|_| ApiError::BadRequest(format!("`{raw}` is not a time like 14:30")))
}

// ---------------------------------------------------------------------------
// Weekly planning
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct PlanningQuery {
    pub from: Option<String>,
    pub days: Option<i64>,
    pub unit: Option<Uuid>,
}

async fn planning(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<PlanningQuery>,
) -> ApiResult<Json<PlanningResponse>> {
    crate::modules::require(&user, MODULE)?;
    let tz = hospital_tz(&state.pool).await;
    let today = Utc::now().with_timezone(&tz).date_naive();
    let from = resolve_date(&q.from, today, &tz)?;
    let days = q.days.unwrap_or(7).clamp(1, MAX_HORIZON_DAYS);
    let last = from + chrono::Duration::days(days - 1);

    let (start, end) = day_bounds(&tz, from, last)?;

    // One pass over the week's appointments, bucketed in Rust by provider and
    // by the hospital's own calendar day. Bucketing in SQL would need the
    // timezone pushed into every comparison, and the row count here is a
    // week of appointments, not a week of admissions.
    let rows = sqlx::query_as::<_, ApptRow>(
        "SELECT b.id, b.scheduled_at, b.status, b.unit_id, u.name AS unit_name,
                p.first_name || ' ' || p.last_name AS patient_name,
                s.label AS item_label, s.provider_id
           FROM service_bookings b
           JOIN service_items s ON s.id = b.item_id
           JOIN patients p ON p.id = b.patient_id
           LEFT JOIN units u ON u.id = b.unit_id
          WHERE b.scheduled_at >= $1 AND b.scheduled_at <= $2
            AND b.status <> 'cancelled'
            AND s.provider_id IS NOT NULL
          ORDER BY b.scheduled_at",
    )
    .bind(start)
    .bind(end)
    .fetch_all(&state.pool)
    .await?;

    let mut buckets: HashMap<(Uuid, NaiveDate), Vec<&ApptRow>> = HashMap::new();
    for r in &rows {
        let Some(pid) = r.provider_id else { continue };
        let day = r.scheduled_at.with_timezone(&tz).date_naive();
        buckets.entry((pid, day)).or_default().push(r);
    }

    let providers = sqlx::query_as::<_, (Uuid, String, String, bool)>(
        "SELECT id, name, kind, is_active FROM service_providers ORDER BY name",
    )
    .fetch_all(&state.pool)
    .await?;

    let svc_rows = sqlx::query_as::<_, (Uuid, String)>(
        "SELECT provider_id, label FROM service_items
          WHERE provider_id IS NOT NULL ORDER BY label",
    )
    .fetch_all(&state.pool)
    .await?;

    let hour_rows = sqlx::query_as::<_, (Uuid, i16, String, String, i32)>(
        "SELECT provider_id, day_of_week, starts, ends, max_appts FROM provider_hours",
    )
    .fetch_all(&state.pool)
    .await?;

    let mut out = Vec::with_capacity(providers.len());
    for (pid, name, kind, is_active) in providers {
        let hours: HashMap<i16, (String, String, i32)> = hour_rows
            .iter()
            .filter(|h| h.0 == pid)
            .map(|h| (h.1, (h.2.clone(), h.3.clone(), h.4)))
            .collect();

        let days_vec = (0..days)
            .map(|i| {
                let date = from + chrono::Duration::days(i);
                let weekday = date.weekday().num_days_from_monday();
                let window = hours.get(&(weekday as i16));
                let in_day = buckets.get(&(pid, date)).cloned().unwrap_or_default();
                let listed: Vec<PlanningAppt> = in_day
                    .iter()
                    .filter(|r| in_view(r.unit_id, q.unit, &user))
                    .map(|r| PlanningAppt {
                        id: r.id,
                        time: r
                            .scheduled_at
                            .with_timezone(&tz)
                            .format("%H:%M")
                            .to_string(),
                        patient_name: r.patient_name.clone(),
                        unit_id: r.unit_id,
                        unit_name: r.unit_name.clone(),
                        item_label: r.item_label.clone(),
                        status: r.status.clone(),
                    })
                    .collect();
                PlanningDay {
                    date: date.format("%Y-%m-%d").to_string(),
                    weekday,
                    open: window.is_some(),
                    starts: window.map(|w| w.0.clone()),
                    ends: window.map(|w| w.1.clone()),
                    max: window.map(|w| w.2),
                    booked: in_day.len() as i64,
                    listed,
                }
            })
            .collect();

        out.push(PlanningProvider {
            id: pid,
            name,
            kind,
            is_active,
            services: svc_rows
                .iter()
                .filter(|s| s.0 == pid)
                .map(|s| s.1.clone())
                .collect(),
            days: days_vec,
        });
    }

    Ok(Json(PlanningResponse {
        from: from.format("%Y-%m-%d").to_string(),
        days,
        timezone: tz.name().to_string(),
        providers: out,
    }))
}

#[derive(sqlx::FromRow)]
struct ApptRow {
    id: Uuid,
    scheduled_at: DateTime<Utc>,
    status: String,
    unit_id: Option<Uuid>,
    unit_name: Option<String>,
    patient_name: String,
    item_label: String,
    provider_id: Option<Uuid>,
}

/// A booking is in view when its unit is inside the caller's module grant and,
/// if a unit filter was picked, inside that. An unlocated booking is never
/// hidden by a place filter — it exists, and hiding it would lose a real
/// appointment from the grid.
fn in_view(unit_id: Option<Uuid>, picked: Option<Uuid>, user: &AuthUser) -> bool {
    if let Some(p) = picked {
        return unit_id == Some(p);
    }
    match unit_id {
        Some(u) => user.can_access_unit_in(MODULE, u),
        None => true,
    }
}

/// A `from` that may be a bare hospital date (`2026-11-13`) or any ISO
/// instant, read as a hospital calendar day either way.
fn resolve_date(
    raw: &Option<String>,
    today: NaiveDate,
    tz: &chrono_tz::Tz,
) -> Result<NaiveDate, ApiError> {
    let Some(s) = raw.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(today);
    };
    if let Ok(d) = NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        return Ok(d);
    }
    let dt = parse_time(s)?;
    Ok(dt.with_timezone(tz).date_naive())
}

/// The week's first instant and last instant, in the hospital's own day.
fn day_bounds(
    tz: &chrono_tz::Tz,
    first: NaiveDate,
    last: NaiveDate,
) -> Result<(DateTime<Utc>, DateTime<Utc>), ApiError> {
    let start = tz
        .from_local_datetime(&NaiveDateTime::new(first, NaiveTime::MIN))
        .single()
        .or_else(|| {
            tz.from_local_datetime(&NaiveDateTime::new(first, NaiveTime::MIN))
                .earliest()
        })
        .ok_or_else(|| ApiError::Internal("that week does not exist in this timezone".into()))?
        .with_timezone(&Utc);
    let end = tz
        .from_local_datetime(&NaiveDateTime::new(
            last,
            NaiveTime::from_hms_nano_opt(23, 59, 59, 999_999_999).unwrap(),
        ))
        .single()
        .or_else(|| {
            tz.from_local_datetime(&NaiveDateTime::new(
                last,
                NaiveTime::from_hms_nano_opt(23, 59, 59, 999_999_999).unwrap(),
            ))
            .earliest()
        })
        .ok_or_else(|| ApiError::Internal("that week does not exist in this timezone".into()))?
        .with_timezone(&Utc);
    Ok((start, end))
}

// ---------------------------------------------------------------------------
// Multi-day booking
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct BulkBooking {
    pub item_id: Uuid,
    pub patient_id: Uuid,
    pub stay_id: Option<Uuid>,
    /// Only used when there is no stay to read the location from.
    pub unit_id: Option<Uuid>,
    /// Hospital calendar dates, inclusive.
    pub from: String,
    pub to: Option<String>,
    /// Wall clock, `HH:MM`, in the hospital's timezone.
    pub time: String,
    /// Optional subset of weekdays (0 = Monday). Days outside it are simply
    /// not offered, so they are not reported as skipped.
    pub weekdays: Option<Vec<u32>>,
    pub note: Option<String>,
}

#[derive(Serialize)]
pub struct SkippedDay {
    pub date: String,
    pub weekday: u32,
    pub reason: String,
}

#[derive(Serialize)]
pub struct BulkResult {
    pub series_id: Uuid,
    pub created: Vec<crate::api::services::BookingView>,
    pub skipped: Vec<SkippedDay>,
}

async fn create_bulk(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<BulkBooking>,
) -> ApiResult<Json<BulkResult>> {
    crate::modules::require(&user, MODULE)?;

    let item = sqlx::query_as::<_, (String, String, bool, Option<Uuid>, i32)>(
        "SELECT code, category, is_active, provider_id, duration_min FROM service_items WHERE id = $1",
    )
    .bind(body.item_id)
    .fetch_optional(&state.pool)
    .await?;
    let (code, category, active, provider_id, _duration) =
        ApiError::required(item, "service item")?;
    ApiError::ensure(active, ApiError::Conflict, "that service is not active")?;
    ApiError::ensure(
        category != "rental",
        ApiError::BadRequest,
        format!("`{code}` is a rental — use the loan endpoint, not a booking"),
    )?;

    // The stay carries the location and, more importantly for a multi-day
    // series, the window during which the patient is actually here.
    let stay = sqlx::query_as::<_, StayWindow>(
        "SELECT s.patient_id, s.unit_id, s.bed_id, b.room_id, s.status,
                s.occupancy_start, s.occupancy_end
           FROM stays s LEFT JOIN beds b ON b.id = s.bed_id WHERE s.id = $1",
    )
    .bind(body.stay_id)
    .fetch_optional(&state.pool)
    .await?;
    let stay: Option<StayWindow> = match body.stay_id {
        Some(_) => Some(ApiError::required(stay, "stay")?),
        None => None,
    };

    let patient_id = stay
        .as_ref()
        .map(|s| s.patient_id)
        .unwrap_or(body.patient_id);
    let unit_id = body
        .unit_id
        .or_else(|| stay.as_ref().and_then(|s| s.unit_id));
    let bed_id = stay.as_ref().and_then(|s| s.bed_id);
    let room_id = stay.as_ref().and_then(|s| s.room_id);
    if let Some(u) = unit_id {
        ApiError::ensure(
            user.can_access_unit_in(MODULE, u),
            ApiError::Forbidden,
            "that patient is outside your assigned units",
        )?;
    }

    let tz = hospital_tz(&state.pool).await;
    let today = Utc::now().with_timezone(&tz).date_naive();
    let from = resolve_date(&Some(body.from.clone()), today, &tz)?;
    let to = match body.to.as_ref() {
        Some(t) => resolve_date(&Some(t.clone()), from, &tz)?,
        None => from,
    };
    ApiError::ensure(
        to >= from,
        ApiError::BadRequest,
        "the last day has to be the first day or later",
    )?;
    let span = (to - from).num_days() + 1;
    ApiError::ensure(
        span <= MAX_SERIES_DAYS,
        ApiError::BadRequest,
        format!("a single booking series covers at most {MAX_SERIES_DAYS} days"),
    )?;
    let at = parse_hhmm(&body.time)?;

    // The provider's declared week, if any.
    let hours: HashMap<i16, (NaiveTime, NaiveTime, i32)> = match provider_id {
        Some(pid) => {
            let rows = sqlx::query_as::<_, (i16, String, String, i32)>(
                "SELECT day_of_week, starts, ends, max_appts FROM provider_hours WHERE provider_id = $1",
            )
            .bind(pid)
            .fetch_all(&state.pool)
            .await?;
            let mut m = HashMap::new();
            for (dow, s, e, max) in rows {
                if let (Ok(st), Ok(en)) = (parse_hhmm(&s), parse_hhmm(&e)) {
                    m.insert(dow, (st, en, max));
                }
            }
            m
        }
        None => HashMap::new(),
    };
    let gated = !hours.is_empty();

    let (start, end) = day_bounds(&tz, from, to)?;

    // What is already on that provider's calendar that week, and what this
    // patient already has for this service. Read once, then kept current in
    // memory as the series is written, so a five-day booking cannot put the
    // same patient in the same chair twice or oversell a Thursday.
    let mut load: HashMap<NaiveDate, i64> = HashMap::new();
    if let Some(pid) = provider_id {
        let rows = sqlx::query_as::<_, (NaiveDate, i64)>(
            "SELECT (b.scheduled_at AT TIME ZONE $2)::date AS day, count(*) AS n
               FROM service_bookings b JOIN service_items s ON s.id = b.item_id
              WHERE s.provider_id = $1 AND b.scheduled_at >= $3 AND b.scheduled_at <= $4
                AND b.status <> 'cancelled'
              GROUP BY 1",
        )
        .bind(pid)
        .bind(tz.name())
        .bind(start)
        .bind(end)
        .fetch_all(&state.pool)
        .await?;
        for (d, n) in rows {
            load.insert(d, n);
        }
    }

    let mut taken: HashSet<NaiveDate> = HashSet::new();
    let dupes = sqlx::query_as::<_, (NaiveDate,)>(
        "SELECT (scheduled_at AT TIME ZONE $3)::date AS day
           FROM service_bookings
          WHERE item_id = $1 AND patient_id = $2
            AND scheduled_at >= $4 AND scheduled_at <= $5 AND status <> 'cancelled'",
    )
    .bind(body.item_id)
    .bind(patient_id)
    .bind(tz.name())
    .bind(start)
    .bind(end)
    .fetch_all(&state.pool)
    .await?;
    for d in dupes {
        taken.insert(d.0);
    }

    let series_id = Uuid::now_v7();
    let mut created = Vec::new();
    let mut skipped = Vec::new();

    for i in 0..span {
        let date = from + chrono::Duration::days(i);
        let weekday = date.weekday().num_days_from_monday();
        let label = date.format("%Y-%m-%d").to_string();

        if let Some(sel) = &body.weekdays {
            if !sel.contains(&(weekday as u32)) {
                continue;
            }
        }

        let window = hours.get(&(weekday as i16));
        if gated && window.is_none() {
            skipped.push(SkippedDay {
                date: label,
                weekday,
                reason: "closed".into(),
            });
            continue;
        }
        if let Some((st, en, max)) = window {
            if at < *st || at >= *en {
                skipped.push(SkippedDay {
                    date: label,
                    weekday,
                    reason: "outside_hours".into(),
                });
                continue;
            }
            if load.get(&date).copied().unwrap_or(0) >= *max as i64 {
                skipped.push(SkippedDay {
                    date: label,
                    weekday,
                    reason: "full".into(),
                });
                continue;
            }
        }
        if taken.contains(&date) {
            skipped.push(SkippedDay {
                date: label,
                weekday,
                reason: "duplicate".into(),
            });
            continue;
        }

        let when = tz
            .from_local_datetime(&NaiveDateTime::new(date, at))
            .single()
            .or_else(|| {
                tz.from_local_datetime(&NaiveDateTime::new(date, at))
                    .earliest()
            })
            .ok_or_else(|| ApiError::Internal("that day does not exist in this timezone".into()))?
            .with_timezone(&Utc);

        if let Some(s) = &stay {
            let present =
                when >= s.occupancy_start && s.occupancy_end.map(|e| when <= e).unwrap_or(true);
            let live = matches!(s.status.as_str(), "planned" | "active");
            if !live || !present {
                skipped.push(SkippedDay {
                    date: label,
                    weekday,
                    reason: "not_present".into(),
                });
                continue;
            }
        }

        let id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO service_bookings (id, item_id, stay_id, patient_id, unit_id, room_id,
                                        bed_id, scheduled_at, status, note, series_id)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,'booked',$9,$10)",
        )
        .bind(id)
        .bind(body.item_id)
        .bind(body.stay_id)
        .bind(patient_id)
        .bind(unit_id)
        .bind(room_id)
        .bind(bed_id)
        .bind(when)
        .bind(body.note.clone())
        .bind(series_id)
        .execute(&state.pool)
        .await?;

        *load.entry(date).or_insert(0) += 1;
        taken.insert(date);
        created.push(to_booking(load_booking(&state.pool, id).await?));
        publish(&state, MODULE, "booking.created", id);
    }

    Ok(Json(BulkResult {
        series_id,
        created,
        skipped,
    }))
}

#[derive(sqlx::FromRow)]
struct StayWindow {
    patient_id: Uuid,
    unit_id: Option<Uuid>,
    bed_id: Option<Uuid>,
    room_id: Option<Uuid>,
    status: String,
    occupancy_start: DateTime<Utc>,
    occupancy_end: Option<DateTime<Utc>>,
}

async fn cancel_series(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    crate::modules::require(&user, MODULE)?;
    let rows = sqlx::query_as::<_, (Uuid, Option<Uuid>)>(
        "SELECT id, unit_id FROM service_bookings
          WHERE series_id = $1 AND status IN ('booked','confirmed')",
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await?;

    let mut cancelled = 0u64;
    for (bid, unit) in rows {
        if let Some(u) = unit {
            if !user.can_access_unit_in(MODULE, u) {
                continue;
            }
        }
        sqlx::query("UPDATE service_bookings SET status = 'cancelled' WHERE id = $1")
            .bind(bid)
            .execute(&state.pool)
            .await?;
        cancelled += 1;
        publish(&state, MODULE, "booking.updated", bid);
    }

    Ok(Json(
        serde_json::json!({ "ok": true, "cancelled": cancelled }),
    ))
}
