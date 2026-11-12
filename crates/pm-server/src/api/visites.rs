//! C6 · Visites & accompagnants.
//!
//! The reception desk's logbook, with a board attached.
//!
//! This module answers two questions that a hospital always asks and rarely
//! answers quickly: *who is allowed in right now*, and *who is in the building*.
//! The first is a table of hours; the second is a status column. Everything else
//! is presentation.
//!
//! A visit is tracked against a **patient**, not a bed. Visitors go to the
//! person, and a patient moved to another room mid-afternoon should not have
//! four visitors standing at an empty bed because the log recorded a location
//! instead of a human being.

use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Datelike, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::api::rounds::publish;
use crate::api::{hospital_tz, parse_time, parse_time_end};
use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

const MODULE: &str = "visites";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/visits", get(list_visits).post(create_visit))
        .route("/visits/{id}/arrive", post(arrive))
        .route("/visits/{id}/depart", post(depart))
        .route("/visits/{id}/cancel", post(cancel))
        .route("/hours", get(list_hours).post(set_hours))
        .route("/hours/{id}", axum::routing::delete(delete_hours))
        .route("/lobby", get(lobby))
}

#[derive(Serialize)]
pub struct VisitView {
    pub id: Uuid,
    pub patient_id: Uuid,
    pub patient_name: String,
    pub stay_id: Option<Uuid>,
    pub unit_id: Option<Uuid>,
    pub unit_name: Option<String>,
    pub room_label: Option<String>,
    pub visitor_name: String,
    pub visitor_relation: Option<String>,
    pub visitor_phone: Option<String>,
    pub badge_code: Option<String>,
    pub party_size: i32,
    pub scheduled_at: Option<DateTime<Utc>>,
    pub arrived_at: Option<DateTime<Utc>>,
    pub departed_at: Option<DateTime<Utc>>,
    pub status: String,
    pub recorded_by: Option<String>,
    pub note: Option<String>,
    /// How long this party has been inside, in minutes. Zero until they arrive.
    pub minutes_present: i64,
}

#[derive(Deserialize)]
pub struct VisitQuery {
    pub status: Option<String>,
    pub unit: Option<Uuid>,
    pub patient: Option<Uuid>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub limit: Option<i64>,
}

const VISIT_SELECT: &str = "
    SELECT v.id, v.patient_id, p.first_name || ' ' || p.last_name AS patient_name,
           v.stay_id, v.unit_id, u.name AS unit_name, r.label AS room_label,
           v.visitor_name, v.visitor_relation, v.visitor_phone, v.badge_code,
           v.party_size, v.scheduled_at, v.arrived_at, v.departed_at, v.status,
           v.note, ru.display_name AS recorded_by
      FROM visits v
      JOIN patients p ON p.id = v.patient_id
      LEFT JOIN units u ON u.id = v.unit_id
      LEFT JOIN beds b ON b.id = (
          SELECT s.bed_id FROM stays s
           WHERE s.patient_id = v.patient_id AND s.status = 'active'
           ORDER BY s.occupancy_start DESC LIMIT 1)
      LEFT JOIN rooms r ON r.id = b.room_id
      LEFT JOIN users ru ON ru.id = v.recorded_by";

async fn list_visits(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<VisitQuery>,
) -> ApiResult<Json<Vec<VisitView>>> {
    crate::modules::require(&user, MODULE)?;
    let scope = user.module_units(MODULE);
    let from = q.from.as_ref().map(|s| parse_time(s)).transpose()?;
    let to = q.to.as_ref().map(|s| parse_time_end(s)).transpose()?;

    let statuses: Vec<&str> = q
        .status
        .as_deref()
        .map(|s| {
            s.split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_else(|| vec!["expected", "present"]);

    let rows = sqlx::query_as::<_, VisitRow>(sqlx::AssertSqlSafe(format!(
        "{VISIT_SELECT}
      WHERE v.status = ANY($1)
        AND ($2::uuid IS NULL OR v.patient_id = $2)
        AND ($3::uuid IS NULL OR v.unit_id = $3)
        AND ($4::timestamptz IS NULL OR COALESCE(v.scheduled_at, v.arrived_at) >= $4)
        AND ($5::timestamptz IS NULL OR COALESCE(v.scheduled_at, v.arrived_at) <= $5)
        AND ($6::uuid[] IS NULL OR v.unit_id IS NULL OR v.unit_id = ANY($6))
      ORDER BY COALESCE(v.scheduled_at, v.arrived_at) NULLS LAST
      LIMIT $7"
    )))
    .bind(&statuses)
    .bind(q.patient)
    .bind(q.unit)
    .bind(from)
    .bind(to)
    .bind(scope)
    .bind(q.limit.unwrap_or(300))
    .fetch_all(&state.pool)
    .await?;

    let now = Utc::now();
    Ok(Json(rows.into_iter().map(|r| to_view(r, now)).collect()))
}

fn to_view(r: VisitRow, now: DateTime<Utc>) -> VisitView {
    let minutes_present = match (r.arrived_at, r.departed_at) {
        (Some(a), Some(d)) => (d - a).num_minutes(),
        (Some(a), None) => (now - a).num_minutes(),
        _ => 0,
    };
    VisitView {
        id: r.id,
        patient_id: r.patient_id,
        patient_name: r.patient_name,
        stay_id: r.stay_id,
        unit_id: r.unit_id,
        unit_name: r.unit_name,
        room_label: r.room_label,
        visitor_name: r.visitor_name,
        visitor_relation: r.visitor_relation,
        visitor_phone: r.visitor_phone,
        badge_code: r.badge_code,
        party_size: r.party_size,
        scheduled_at: r.scheduled_at,
        arrived_at: r.arrived_at,
        departed_at: r.departed_at,
        status: r.status,
        recorded_by: r.recorded_by,
        note: r.note,
        minutes_present,
    }
}

#[derive(Deserialize)]
pub struct CreateVisit {
    pub patient_id: Uuid,
    pub stay_id: Option<Uuid>,
    pub visitor_name: String,
    pub visitor_relation: Option<String>,
    pub visitor_phone: Option<String>,
    pub party_size: Option<i32>,
    pub scheduled_at: Option<String>,
    pub unit_id: Option<Uuid>,
    pub note: Option<String>,
}

async fn create_visit(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<CreateVisit>,
) -> ApiResult<Json<VisitView>> {
    crate::modules::require(&user, MODULE)?;
    ApiError::ensure(
        !body.visitor_name.trim().is_empty(),
        ApiError::BadRequest,
        "a visit needs a visitor name",
    )?;
    let party = body.party_size.unwrap_or(1);
    ApiError::ensure(
        party > 0,
        ApiError::BadRequest,
        "party size must be at least one",
    )?;

    let scheduled = body
        .scheduled_at
        .as_ref()
        .map(|s| parse_time(s))
        .transpose()?;

    // The unit comes from the patient's live stay when we can get it, so the
    // lobby board can group by ward without reception typing it twice.
    let stay: Option<(Option<Uuid>, Option<Uuid>)> = sqlx::query_as(
        "SELECT unit_id, bed_id FROM stays
          WHERE patient_id = $1 AND status = 'active'
          ORDER BY occupancy_start DESC LIMIT 1",
    )
    .bind(body.patient_id)
    .fetch_optional(&state.pool)
    .await?;
    let unit_id = body.unit_id.or_else(|| stay.as_ref().and_then(|(u, _)| *u));

    if let Some(u) = unit_id {
        ApiError::ensure(
            user.can_access_unit_in(MODULE, u),
            ApiError::Forbidden,
            "that unit is outside your assignment",
        )?;
    }

    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO visits (id, patient_id, stay_id, unit_id, visitor_name, visitor_relation,
                visitor_phone, party_size, scheduled_at, status, recorded_by, note)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,'expected',$10,$11)",
    )
    .bind(id)
    .bind(body.patient_id)
    .bind(body.stay_id)
    .bind(unit_id)
    .bind(body.visitor_name.trim())
    .bind(body.visitor_relation.clone())
    .bind(body.visitor_phone.clone())
    .bind(party)
    .bind(scheduled)
    .bind(user.id)
    .bind(body.note.clone())
    .execute(&state.pool)
    .await?;

    publish(&state, MODULE, "visit.expected", id);
    let row = load_visit(&state.pool, id).await?;
    Ok(Json(to_view(row, Utc::now())))
}

/// Mark a visitor as inside.
///
/// The opening-hours check lives here rather than at booking time. A visit can
/// be booked days ahead against a schedule that changes, and the moment where
/// being wrong has a consequence is the door, not the calendar.
async fn arrive(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<ArriveBody>,
) -> ApiResult<Json<serde_json::Value>> {
    crate::modules::require(&user, MODULE)?;
    let visit: Option<(Option<Uuid>, String, i32)> =
        sqlx::query_as("SELECT unit_id, status, party_size FROM visits WHERE id = $1")
            .bind(id)
            .fetch_optional(&state.pool)
            .await?;
    let (unit_id, current, party) = ApiError::required(visit, "visit")?;
    ApiError::ensure(
        current == "expected",
        ApiError::Conflict,
        format!("this visit is already {current}"),
    )?;

    if let Some(u) = unit_id {
        if !body.override_hours {
            let local = Utc::now().with_timezone(&hospital_tz(&state.pool).await);
            let open = is_open(&state.pool, u, &local).await?;
            ApiError::ensure(
                open,
                ApiError::Conflict,
                "visiting hours are closed for this unit right now",
            )?;
        }
    }

    // The badge has to identify one party and no other. Slicing the *head*
    // of the uuid was wrong: these are v7, so the head is the millisecond
    // the row was made, and every visit registered in the same few minutes
    // shares it — a live ward had twelve parties holding the same code,
    // which makes the badge worthless at the door it was issued for.
    //
    // The tail is the random part, so that is what goes on the badge. The
    // partial unique index on live badges is what keeps the promise; the
    // widening slice is what stops the database's refusal from reaching a
    // receptionist who has a queue behind her.
    let tail = id.simple().to_string();
    let mut badge: Option<String> = None;
    for take in [8usize, 10, 12] {
        let candidate = format!("V{}", tail[tail.len() - take..].to_uppercase());
        match sqlx::query(
            "UPDATE visits SET status = 'present', arrived_at = now(), badge_code = $1
             WHERE id = $2",
        )
        .bind(&candidate)
        .bind(id)
        .execute(&state.pool)
        .await
        {
            Ok(_) => {
                badge = Some(candidate);
                break;
            }
            Err(e) if is_unique_violation(&e) => continue,
            Err(e) => return Err(e.into()),
        }
    }
    let badge = match badge {
        Some(b) => b,
        None => {
            return Err(ApiError::Conflict(
                "every badge code close to this one is already live — try again".into(),
            ))
        }
    };

    publish(&state, MODULE, "visit.arrived", id);
    Ok(Json(serde_json::json!({
        "ok": true, "badge_code": badge, "party_size": party
    })))
}

/// A Postgres unique-violation, so a badge collision can be widened and
/// retried rather than surfaced to the desk as a 500.
fn is_unique_violation(e: &sqlx::Error) -> bool {
    matches!(e, sqlx::Error::Database(d) if d.code().as_deref() == Some("23505"))
}

#[derive(Deserialize)]
pub struct ArriveBody {
    /// Reception can wave the hours through. The rule is a default, not a wall —
    /// a dying patient's family does not wait for 14:00.
    #[serde(default)]
    pub override_hours: bool,
}

async fn depart(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    crate::modules::require(&user, MODULE)?;
    let current: Option<String> = sqlx::query_scalar("SELECT status FROM visits WHERE id = $1")
        .bind(id)
        .fetch_optional(&state.pool)
        .await?;
    let current = ApiError::required(current, "visit")?;
    ApiError::ensure(
        current == "present",
        ApiError::Conflict,
        format!("this visit is {current}, not present"),
    )?;

    sqlx::query("UPDATE visits SET status = 'departed', departed_at = now() WHERE id = $1")
        .bind(id)
        .execute(&state.pool)
        .await?;

    publish(&state, MODULE, "visit.departed", id);
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn cancel(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    crate::modules::require(&user, MODULE)?;
    sqlx::query("UPDATE visits SET status = 'cancelled' WHERE id = $1 AND status = 'expected'")
        .bind(id)
        .execute(&state.pool)
        .await?;
    publish(&state, MODULE, "visit.cancelled", id);
    Ok(Json(serde_json::json!({ "ok": true })))
}

// ---------------------------------------------------------------------------
// Visiting hours
// ---------------------------------------------------------------------------

#[derive(Serialize)]
pub struct HoursView {
    pub id: Uuid,
    pub unit_id: Uuid,
    pub unit_name: String,
    pub day_of_week: i16,
    pub starts: String,
    pub ends: String,
    pub max_visitors: i32,
}

async fn list_hours(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<Vec<HoursView>>> {
    crate::modules::require(&user, MODULE)?;
    let scope = user.module_units(MODULE);

    let rows: Vec<(Uuid, Uuid, String, i16, String, String, i32)> = sqlx::query_as(
        "SELECT h.id, h.unit_id, u.name, h.day_of_week, h.starts, h.ends, h.max_visitors
           FROM visiting_hours h JOIN units u ON u.id = h.unit_id
          WHERE ($1::uuid[] IS NULL OR h.unit_id = ANY($1))
          ORDER BY u.name, h.day_of_week",
    )
    .bind(scope)
    .fetch_all(&state.pool)
    .await?;

    Ok(Json(
        rows.into_iter()
            .map(
                |(id, unit_id, unit_name, day_of_week, starts, ends, max_visitors)| HoursView {
                    id,
                    unit_id,
                    unit_name,
                    day_of_week,
                    starts,
                    ends,
                    max_visitors,
                },
            )
            .collect(),
    ))
}

#[derive(Deserialize)]
pub struct SetHours {
    pub unit_id: Uuid,
    pub day_of_week: i16,
    pub starts: String,
    pub ends: String,
    pub max_visitors: Option<i32>,
}

fn valid_hhmm(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 5
        && b[0].is_ascii_digit()
        && b[1].is_ascii_digit()
        && b[2] == b':'
        && b[3].is_ascii_digit()
        && b[4].is_ascii_digit()
}

async fn set_hours(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<SetHours>,
) -> ApiResult<Json<serde_json::Value>> {
    crate::modules::require(&user, MODULE)?;
    ApiError::ensure(
        (0..=6).contains(&body.day_of_week),
        ApiError::BadRequest,
        "day_of_week is 0 (Monday) through 6 (Sunday)",
    )?;
    ApiError::ensure(
        valid_hhmm(&body.starts) && valid_hhmm(&body.ends),
        ApiError::BadRequest,
        "hours must be HH:MM",
    )?;
    ApiError::ensure(
        body.starts < body.ends,
        ApiError::BadRequest,
        "the window must open before it closes",
    )?;
    ApiError::ensure(
        user.can_access_unit_in(MODULE, body.unit_id),
        ApiError::Forbidden,
        "that unit is outside your assignment",
    )?;

    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO visiting_hours (id, unit_id, day_of_week, starts, ends, max_visitors)
         VALUES ($1,$2,$3,$4,$5,$6)
         ON CONFLICT (unit_id, day_of_week)
         DO UPDATE SET starts = EXCLUDED.starts, ends = EXCLUDED.ends,
                      max_visitors = EXCLUDED.max_visitors",
    )
    .bind(id)
    .bind(body.unit_id)
    .bind(body.day_of_week)
    .bind(&body.starts)
    .bind(&body.ends)
    .bind(body.max_visitors.unwrap_or(2))
    .execute(&state.pool)
    .await?;

    publish(&state, MODULE, "hours.changed", body.unit_id);
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// Retiring one day's hours.
///
/// The row is read before it is removed, which the old shape skipped, and
/// both things it got wrong come out of that. The unit carried on the row
/// is what the access check is actually about: without reading it, anyone
/// holding the visits grant could delete any unit's hours, including the
/// wards they are not assigned to. And a delete that answers `ok` against
/// an id that was never there teaches the caller the row is gone, when
/// the likelier story is that it never existed or somebody removed it
/// first.
async fn delete_hours(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    crate::modules::require(&user, MODULE)?;

    let unit_id: Option<Uuid> =
        sqlx::query_scalar("SELECT unit_id FROM visiting_hours WHERE id = $1")
            .bind(id)
            .fetch_optional(&state.pool)
            .await?;
    let unit_id = ApiError::required(unit_id, "visiting hours")?;
    ApiError::ensure(
        user.can_access_unit_in(MODULE, unit_id),
        ApiError::Forbidden,
        "those hours belong to a unit outside your assignment",
    )?;

    let res = sqlx::query("DELETE FROM visiting_hours WHERE id = $1")
        .bind(id)
        .execute(&state.pool)
        .await?;
    ApiError::ensure(
        res.rows_affected() > 0,
        ApiError::NotFound,
        "visiting hours were not found",
    )?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// The ward's own timezone, which is what "open from 14:00" actually means.
///
/// Is this unit open to visitors at `when`?
///
/// `when` must already be in hospital-local time — see
/// [`crate::api::hospital_tz`]. Visiting hours are wall-clock times spoken to
/// a person at a reception desk; comparing them against UTC would turn "open
/// until 19:00 in Paris" into "open until 19:00 in Greenwich" and lock a
/// family out of the building two hours early half the year.
///
/// A unit with no hours configured is treated as **closed**, not open. Silence
/// from the configuration is not permission to admit strangers to a ward; the
/// default that gets someone hurt is the permissive one.
async fn is_open(
    pool: &sqlx::PgPool,
    unit_id: Uuid,
    when: &DateTime<chrono_tz::Tz>,
) -> ApiResult<bool> {
    // chrono counts Monday = 0, which is the convention the API exposes.
    let dow = when.weekday().num_days_from_monday() as i16;
    let hhmm = when.format("%H:%M").to_string();

    let row: Option<(String, String)> = sqlx::query_as(
        "SELECT starts, ends FROM visiting_hours
          WHERE unit_id = $1 AND day_of_week = $2",
    )
    .bind(unit_id)
    .bind(dow)
    .fetch_optional(pool)
    .await?;

    Ok(row
        .map(|(s, e)| hhmm.as_str() >= s.as_str() && hhmm.as_str() <= e.as_str())
        .unwrap_or(false))
}

/// The lobby board: who is in, who is expected, and whether the doors are open.
async fn lobby(State(state): State<AppState>, user: AuthUser) -> ApiResult<Json<Lobby>> {
    crate::modules::require(&user, MODULE)?;
    let scope = user.module_units(MODULE);
    let now = Utc::now();

    let present_rows = sqlx::query_as::<_, VisitRow>(sqlx::AssertSqlSafe(format!(
        "{VISIT_SELECT} WHERE v.status = 'present' AND ($1::uuid[] IS NULL OR v.unit_id IS NULL OR v.unit_id = ANY($1))",
    )))
    .bind(scope.clone())
    .fetch_all(&state.pool)
    .await?;

    let expected_rows = sqlx::query_as::<_, VisitRow>(sqlx::AssertSqlSafe(format!(
        "{VISIT_SELECT}
      WHERE v.status = 'expected'
        AND ($1::uuid[] IS NULL OR v.unit_id IS NULL OR v.unit_id = ANY($1))
      ORDER BY v.scheduled_at NULLS LAST LIMIT 200",
    )))
    .bind(scope.clone())
    .fetch_all(&state.pool)
    .await?;

    let units: Vec<(Uuid, String)> = sqlx::query_as(
        "SELECT id, name FROM units WHERE ($1::uuid[] IS NULL OR id = ANY($1)) ORDER BY name",
    )
    .bind(scope)
    .fetch_all(&state.pool)
    .await?;

    let local = Utc::now().with_timezone(&hospital_tz(&state.pool).await);

    let mut open_status = Vec::with_capacity(units.len());
    for (uid, name) in &units {
        let open = is_open(&state.pool, *uid, &local).await?;
        let inside: i64 = present_rows
            .iter()
            .filter(|v| v.unit_id == Some(*uid))
            .map(|v| v.party_size as i64)
            .sum();
        open_status.push(UnitOpen {
            unit_id: *uid,
            name: name.clone(),
            open,
            visitors_inside: inside,
        });
    }

    // Computed up front: the loop below and the `present` list both consume
    // `present_rows`, and the total has to be read before either move happens.
    let total_inside: i64 = present_rows.iter().map(|v| v.party_size as i64).sum();

    Ok(Json(Lobby {
        present: present_rows.into_iter().map(|r| to_view(r, now)).collect(),
        expected: expected_rows.into_iter().map(|r| to_view(r, now)).collect(),
        units: open_status,
        total_inside,
    }))
}

#[derive(Serialize)]
pub struct Lobby {
    pub present: Vec<VisitView>,
    pub expected: Vec<VisitView>,
    pub units: Vec<UnitOpen>,
    pub total_inside: i64,
}

#[derive(Serialize)]
pub struct UnitOpen {
    pub unit_id: Uuid,
    pub name: String,
    pub open: bool,
    pub visitors_inside: i64,
}

#[derive(sqlx::FromRow)]
struct VisitRow {
    id: Uuid,
    patient_id: Uuid,
    patient_name: String,
    stay_id: Option<Uuid>,
    unit_id: Option<Uuid>,
    unit_name: Option<String>,
    room_label: Option<String>,
    visitor_name: String,
    visitor_relation: Option<String>,
    visitor_phone: Option<String>,
    badge_code: Option<String>,
    party_size: i32,
    scheduled_at: Option<DateTime<Utc>>,
    arrived_at: Option<DateTime<Utc>>,
    departed_at: Option<DateTime<Utc>>,
    status: String,
    note: Option<String>,
    recorded_by: Option<String>,
}

async fn load_visit(pool: &sqlx::PgPool, id: Uuid) -> ApiResult<VisitRow> {
    let row = sqlx::query_as::<_, VisitRow>(sqlx::AssertSqlSafe(format!(
        "{VISIT_SELECT} WHERE v.id = $1"
    )))
    .bind(id)
    .fetch_optional(pool)
    .await?;
    ApiError::required(row, "visit")
}
