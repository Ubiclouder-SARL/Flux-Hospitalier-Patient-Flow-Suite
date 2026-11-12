//! The two vocabularies the hospital owns but never thought it would have to
//! maintain: why a bed is out of service, and what kind of room a room is.
//!
//! Both are administration in the same sense the structure tree is, and both
//! follow the same two rules, so they live together rather than being scattered
//! one per feature file.
//!
//! **Names are free, codes are not.** Chosen on create, ignored on update.
//! The code is what `bed_blocks.reason_code` and `rooms.type_code` speak, and
//! what every report already grouped by. Renaming it later would leave the old
//! rows saying one thing and the registry another.
//!
//! **Nothing is deleted out from under something else.** A reason that blocks
//! are still being filed under, or a type that rooms are still typed as, does
//! not go away — the delete is refused with the count named. Retiring is the
//! way to stop offering one: it disappears from the picker and the history
//! that used it keeps meaning exactly what it meant.
//!
//! The 90-day window on block reasons is the compromise. A reason used once
//! in 2024 is not a reason anybody is about to pick again, so it should be
//! removable; a reason used last week is load-bearing and must not be. Ninety
//! days is a quarter — long enough that a slow report still finds the rows,
//! short enough that the list does not fossilise.

use std::collections::HashMap;

use axum::extract::{Path, State};
use axum::routing::{get, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use pm_core::rules::Role;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

/// How far back a block reason has to have been used to be undeletable.
const USAGE_WINDOW_DAYS: i64 = 90;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/block-reasons", get(list_reasons).post(create_reason))
        .route(
            "/block-reasons/{id}",
            put(update_reason).delete(delete_reason),
        )
        .route("/room-types", get(list_types).post(create_type))
        .route("/room-types/{id}", put(update_type).delete(delete_type))
}

// ---------------------------------------------------------------------------
// Block reasons
// ---------------------------------------------------------------------------

#[derive(Serialize)]
pub struct ReasonView {
    pub id: Uuid,
    pub code: String,
    pub color: String,
    pub sort_order: i32,
    pub is_active: bool,
    /// locale → label.
    pub labels: HashMap<String, String>,
    /// Blocks filed under this code in the last [`USAGE_WINDOW_DAYS`] days.
    pub usage: i64,
    pub deletable: bool,
}

async fn list_reasons(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<Vec<ReasonView>>> {
    user.require(Role::Admin)?;

    let rows: Vec<ReasonRow> = sqlx::query_as(
        "SELECT r.id, r.code, r.color, r.sort_order, r.is_active,
                (SELECT count(*) FROM bed_blocks b
                  WHERE b.reason_code = r.code
                    AND b.created_at >= now() - ($1 || ' days')::interval) AS usage
           FROM block_reasons r ORDER BY r.sort_order, r.code",
    )
    .bind(USAGE_WINDOW_DAYS.to_string())
    .fetch_all(&state.pool)
    .await?;

    let translations: Vec<(Uuid, String, String)> =
        sqlx::query_as("SELECT reason_id, locale, label FROM block_reason_translations")
            .fetch_all(&state.pool)
            .await?;

    Ok(Json(
        rows.into_iter()
            .map(|r| {
                let labels = collect(&translations, r.id);
                ReasonView {
                    id: r.id,
                    code: r.code,
                    color: r.color,
                    sort_order: r.sort_order,
                    is_active: r.is_active,
                    usage: r.usage,
                    deletable: r.usage == 0,
                    labels,
                }
            })
            .collect(),
    ))
}

#[derive(Deserialize)]
pub struct ReasonInput {
    /// Read on create, ignored on update.
    pub code: Option<String>,
    pub color: Option<String>,
    pub sort_order: Option<i32>,
    pub is_active: Option<bool>,
    /// locale → label. Replaced whole on every write.
    pub labels: Option<HashMap<String, String>>,
}

async fn create_reason(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<ReasonInput>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    let code = require_code_lower(&body.code)?;
    let id = Uuid::now_v7();

    sqlx::query(
        "INSERT INTO block_reasons (id, code, color, sort_order, is_active)
         VALUES ($1,$2,$3,$4,$5)",
    )
    .bind(id)
    .bind(&code)
    .bind(body.color.clone().unwrap_or_else(|| "#b45309".into()))
    .bind(body.sort_order.unwrap_or(0))
    .bind(body.is_active.unwrap_or(true))
    .execute(&state.pool)
    .await
    .map_err(unique_as_conflict(
        "a block reason with that code already exists",
    ))?;

    write_reason_labels(&state, id, &body.labels).await?;
    audit(
        &state,
        &user,
        "block_reason.created",
        "block_reason",
        id,
        &body,
    )
    .await;
    Ok(Json(serde_json::json!({ "ok": true, "id": id })))
}

async fn update_reason(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<ReasonInput>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    let res = sqlx::query(
        "UPDATE block_reasons SET color = $2, sort_order = $3, is_active = $4 WHERE id = $1",
    )
    .bind(id)
    .bind(body.color.clone().unwrap_or_else(|| "#b45309".into()))
    .bind(body.sort_order.unwrap_or(0))
    .bind(body.is_active.unwrap_or(true))
    .execute(&state.pool)
    .await?;
    ApiError::ensure(
        res.rows_affected() > 0,
        ApiError::NotFound,
        "that block reason was not found",
    )?;

    write_reason_labels(&state, id, &body.labels).await?;
    audit(
        &state,
        &user,
        "block_reason.updated",
        "block_reason",
        id,
        &body,
    )
    .await;
    Ok(Json(serde_json::json!({ "ok": true, "id": id })))
}

async fn delete_reason(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;

    let code: Option<String> = sqlx::query_scalar("SELECT code FROM block_reasons WHERE id = $1")
        .bind(id)
        .fetch_optional(&state.pool)
        .await?;
    let code = ApiError::required(code, "block reason")?;

    let usage: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM bed_blocks
          WHERE reason_code = $1 AND created_at >= now() - $2::interval",
    )
    .bind(&code)
    .bind(format!("{USAGE_WINDOW_DAYS} days"))
    .fetch_one(&state.pool)
    .await?;

    ApiError::ensure(
        usage == 0,
        ApiError::Conflict,
        format!(
            "{usage} blocks in the last {USAGE_WINDOW_DAYS} days are filed under `{code}`. \
             Retire it instead — it stops being offered and the history keeps its meaning."
        ),
    )?;

    let res = sqlx::query("DELETE FROM block_reasons WHERE id = $1")
        .bind(id)
        .execute(&state.pool)
        .await?;
    ApiError::ensure(
        res.rows_affected() > 0,
        ApiError::NotFound,
        "that block reason was not found",
    )?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "block_reason.deleted",
        "block_reason",
        Some(id),
        serde_json::json!({ "code": code }),
    )
    .await;
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// The translated labels are replaced whole rather than merged, for the reason
/// spelled out in `structure.rs`: the editor shows every locale it was given,
/// so a name the admin unticked has to actually disappear.
async fn write_reason_labels(
    state: &AppState,
    id: Uuid,
    labels: &Option<HashMap<String, String>>,
) -> ApiResult<()> {
    let Some(map) = labels else {
        return Ok(());
    };
    sqlx::query("DELETE FROM block_reason_translations WHERE reason_id = $1")
        .bind(id)
        .execute(&state.pool)
        .await?;
    for (locale, label) in map {
        let label = label.trim();
        if label.is_empty() {
            continue;
        }
        sqlx::query(
            "INSERT INTO block_reason_translations (reason_id, locale, label)
             VALUES ($1,$2,$3)
             ON CONFLICT (reason_id, locale) DO UPDATE SET label = EXCLUDED.label",
        )
        .bind(id)
        .bind(locale.trim().to_lowercase())
        .bind(label)
        .execute(&state.pool)
        .await?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Room types
// ---------------------------------------------------------------------------

#[derive(Serialize)]
pub struct RoomTypeView {
    pub id: Uuid,
    pub code: String,
    pub min_beds: i16,
    pub max_beds: i16,
    pub grade_delta: i16,
    pub color: String,
    pub sort_order: i32,
    pub is_active: bool,
    pub labels: HashMap<String, String>,
    /// Rooms currently typed as this. Unlike a block reason there is no window
    /// here: a room is being used as this type right now, or it is not.
    pub rooms_using: i64,
    pub deletable: bool,
}

async fn list_types(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<Vec<RoomTypeView>>> {
    user.require(Role::Admin)?;

    let rows: Vec<RoomTypeRow> = sqlx::query_as(
        "SELECT t.id, t.code, t.min_beds, t.max_beds, t.grade_delta, t.color, t.sort_order,
                t.is_active,
                (SELECT count(*) FROM rooms r WHERE r.type_code = t.code) AS rooms_using
           FROM room_types t ORDER BY t.sort_order, t.code",
    )
    .fetch_all(&state.pool)
    .await?;

    let translations: Vec<(Uuid, String, String)> =
        sqlx::query_as("SELECT type_id, locale, label FROM room_type_translations")
            .fetch_all(&state.pool)
            .await?;

    Ok(Json(
        rows.into_iter()
            .map(|r| {
                let labels = collect(&translations, r.id);
                RoomTypeView {
                    id: r.id,
                    code: r.code,
                    min_beds: r.min_beds,
                    max_beds: r.max_beds,
                    grade_delta: r.grade_delta,
                    color: r.color,
                    sort_order: r.sort_order,
                    is_active: r.is_active,
                    rooms_using: r.rooms_using,
                    deletable: r.rooms_using == 0,
                    labels,
                }
            })
            .collect(),
    ))
}

#[derive(Deserialize)]
pub struct RoomTypeInput {
    /// Read on create, ignored on update.
    pub code: Option<String>,
    pub min_beds: Option<i16>,
    pub max_beds: Option<i16>,
    pub grade_delta: Option<i16>,
    pub color: Option<String>,
    pub sort_order: Option<i32>,
    pub is_active: Option<bool>,
    pub labels: Option<HashMap<String, String>>,
}

/// The one arithmetic a room type has to satisfy.
///
/// The schema checks it too, but the schema's idea of a failed check is a
/// 500 with a constraint name in it. Checked here so the message can say
/// which end is wrong.
fn check_beds(min: i16, max: i16) -> ApiResult<()> {
    ApiError::ensure(
        min >= 1,
        ApiError::BadRequest,
        "a room type has to hold at least one bed",
    )?;
    ApiError::ensure(
        max >= min,
        ApiError::BadRequest,
        format!("the maximum ({max}) cannot be below the minimum ({min})"),
    )?;
    Ok(())
}

async fn create_type(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<RoomTypeInput>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    let code = require_code_lower(&body.code)?;
    let min = body.min_beds.unwrap_or(1);
    let max = body.max_beds.unwrap_or(min);
    check_beds(min, max)?;
    let id = Uuid::now_v7();

    sqlx::query(
        "INSERT INTO room_types (id, code, min_beds, max_beds, grade_delta, color, sort_order, is_active)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
    )
    .bind(id)
    .bind(&code)
    .bind(min)
    .bind(max)
    .bind(body.grade_delta.unwrap_or(0))
    .bind(body.color.clone().unwrap_or_else(|| "#0f766e".into()))
    .bind(body.sort_order.unwrap_or(0))
    .bind(body.is_active.unwrap_or(true))
    .execute(&state.pool)
    .await
    .map_err(unique_as_conflict("a room type with that code already exists"))?;

    write_type_labels(&state, id, &body.labels).await?;
    audit_type(&state, &user, "room_type.created", "room_type", id, &body).await;
    Ok(Json(serde_json::json!({ "ok": true, "id": id })))
}

async fn update_type(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<RoomTypeInput>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;

    let existing: Option<(i16, i16)> =
        sqlx::query_as("SELECT min_beds, max_beds FROM room_types WHERE id = $1")
            .bind(id)
            .fetch_optional(&state.pool)
            .await?;
    let (cur_min, cur_max) = ApiError::required(existing, "room type")?;

    // A partial save keeps the numbers it was not told to change, and the
    // pair that results is what gets checked — otherwise a PUT carrying only
    // a colour would validate `1..1` against itself and let a real
    // contradiction through on the next call.
    let min = body.min_beds.unwrap_or(cur_min);
    let max = body.max_beds.unwrap_or(cur_max);
    check_beds(min, max)?;

    let res = sqlx::query(
        "UPDATE room_types SET min_beds = $2, max_beds = $3, grade_delta = $4,
                color = $5, sort_order = $6, is_active = $7
         WHERE id = $1",
    )
    .bind(id)
    .bind(min)
    .bind(max)
    .bind(body.grade_delta.unwrap_or(0))
    .bind(body.color.clone().unwrap_or_else(|| "#0f766e".into()))
    .bind(body.sort_order.unwrap_or(0))
    .bind(body.is_active.unwrap_or(true))
    .execute(&state.pool)
    .await?;
    ApiError::ensure(
        res.rows_affected() > 0,
        ApiError::NotFound,
        "that room type was not found",
    )?;

    write_type_labels(&state, id, &body.labels).await?;
    audit_type(&state, &user, "room_type.updated", "room_type", id, &body).await;
    Ok(Json(serde_json::json!({ "ok": true, "id": id })))
}

async fn delete_type(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;

    let code: Option<String> = sqlx::query_scalar("SELECT code FROM room_types WHERE id = $1")
        .bind(id)
        .fetch_optional(&state.pool)
        .await?;
    let code = ApiError::required(code, "room type")?;

    let using: i64 = sqlx::query_scalar("SELECT count(*) FROM rooms WHERE type_code = $1")
        .bind(&code)
        .fetch_one(&state.pool)
        .await?;
    ApiError::ensure(
        using == 0,
        ApiError::Conflict,
        format!(
            "{using} rooms are typed as `{code}`. Retire the type instead, or retype them first."
        ),
    )?;

    let res = sqlx::query("DELETE FROM room_types WHERE id = $1")
        .bind(id)
        .execute(&state.pool)
        .await?;
    ApiError::ensure(
        res.rows_affected() > 0,
        ApiError::NotFound,
        "that room type was not found",
    )?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "room_type.deleted",
        "room_type",
        Some(id),
        serde_json::json!({ "code": code }),
    )
    .await;
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn write_type_labels(
    state: &AppState,
    id: Uuid,
    labels: &Option<HashMap<String, String>>,
) -> ApiResult<()> {
    let Some(map) = labels else {
        return Ok(());
    };
    sqlx::query("DELETE FROM room_type_translations WHERE type_id = $1")
        .bind(id)
        .execute(&state.pool)
        .await?;
    for (locale, label) in map {
        let label = label.trim();
        if label.is_empty() {
            continue;
        }
        sqlx::query(
            "INSERT INTO room_type_translations (type_id, locale, label)
             VALUES ($1,$2,$3)
             ON CONFLICT (type_id, locale) DO UPDATE SET label = EXCLUDED.label",
        )
        .bind(id)
        .bind(locale.trim().to_lowercase())
        .bind(label)
        .execute(&state.pool)
        .await?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Rows
// ---------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct ReasonRow {
    id: Uuid,
    code: String,
    color: String,
    sort_order: i32,
    is_active: bool,
    usage: i64,
}

#[derive(sqlx::FromRow)]
struct RoomTypeRow {
    id: Uuid,
    code: String,
    min_beds: i16,
    max_beds: i16,
    grade_delta: i16,
    color: String,
    sort_order: i32,
    is_active: bool,
    rooms_using: i64,
}

// ---------------------------------------------------------------------------
// Shared
// ---------------------------------------------------------------------------

fn collect(rows: &[(Uuid, String, String)], id: Uuid) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for (owner, locale, label) in rows.iter().filter(|r| r.0 == id) {
        let _ = owner;
        out.insert(locale.clone(), label.clone());
    }
    out
}

/// Codes here are lowercase, like the seeded ones (`water_damage`). Not
/// uppercased as the structure tree does: these codes are spoken by the
/// registry and by reports, and `WATER_DAMAGE` next to `water_damage` in the
/// same database would be a second spelling to trip over.
fn require_code_lower(raw: &Option<String>) -> Result<String, ApiError> {
    let c = raw
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_lowercase());
    ApiError::ensure(
        c.is_some(),
        ApiError::BadRequest,
        "a code is required, and cannot be left blank",
    )?;
    Ok(c.unwrap())
}

fn unique_as_conflict(msg: &'static str) -> impl Fn(sqlx::Error) -> ApiError {
    move |e| match &e {
        sqlx::Error::Database(db) if db.message().contains("unique") => {
            ApiError::Conflict(msg.into())
        }
        other => ApiError::Internal(other.to_string()),
    }
}

async fn audit(
    state: &AppState,
    user: &AuthUser,
    action: &str,
    kind: &str,
    id: Uuid,
    body: &ReasonInput,
) {
    crate::audit::record(
        &state.pool,
        Some(user),
        action,
        kind,
        Some(id),
        serde_json::json!({
            "code": body.code,
            "is_active": body.is_active,
            "labels": body.labels,
        }),
    )
    .await;
}

async fn audit_type(
    state: &AppState,
    user: &AuthUser,
    action: &str,
    kind: &str,
    id: Uuid,
    body: &RoomTypeInput,
) {
    crate::audit::record(
        &state.pool,
        Some(user),
        action,
        kind,
        Some(id),
        serde_json::json!({
            "code": body.code,
            "min_beds": body.min_beds,
            "max_beds": body.max_beds,
            "grade_delta": body.grade_delta,
            "is_active": body.is_active,
        }),
    )
    .await;
}
