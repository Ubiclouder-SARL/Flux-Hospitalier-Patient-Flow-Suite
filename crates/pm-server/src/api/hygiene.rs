//! C1 · Hygiène / Nettoyage.
//!
//! The module that makes a bed trustworthy. A bed does not become free because
//! somebody said it looks clean, and not because a timer expired: it becomes
//! free when a named person inspected it against a checklist and signed the
//! result. Everything here exists to enforce that one sentence.
//!
//! The bed itself is never touched. A turnover lays a `cleaning` Verrou for its
//! duration and lifts it on release, so the cockpit shows the bed blocked
//! without this module knowing anything about bed states — and without Hygiène
//! and Maintenance ever being able to fight over the same bed.

use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

use crate::api::rounds::publish;
use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::patterns::store;
use crate::state::AppState;

const MODULE: &str = "hygiene";
const VERROU_KIND: &str = "cleaning";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/turnovers", get(list).post(create))
        .route("/turnovers/{id}", get(one))
        .route("/turnovers/{id}/start", post(start))
        .route("/turnovers/{id}/check", post(check))
        .route("/turnovers/{id}/cleaned", post(cleaned))
        .route("/turnovers/{id}/inspect", post(inspect))
        .route("/turnovers/{id}/abort", post(abort))
        .route("/checklist", get(checklist))
        .route("/board", get(board))
}

#[derive(Serialize)]
pub struct TurnoverView {
    pub id: Uuid,
    pub room_id: Uuid,
    pub room_label: String,
    pub unit_id: Uuid,
    pub unit_name: String,
    pub bed_id: Option<Uuid>,
    pub bed_label: Option<String>,
    pub kind: String,
    pub state: String,
    pub departed_patient: Option<String>,
    pub started_at: Option<DateTime<Utc>>,
    pub cleaned_at: Option<DateTime<Utc>>,
    pub inspected_at: Option<DateTime<Utc>>,
    pub inspected_by: Option<String>,
    pub released_at: Option<DateTime<Utc>>,
    pub note: Option<String>,
    pub checks: Vec<CheckView>,
    /// Required items still unchecked. The inspect endpoint refuses while this is
    /// non-zero, so the UI can show the same reason the server will.
    pub outstanding: usize,
}

#[derive(Serialize)]
pub struct CheckView {
    pub code: String,
    pub label: String,
    pub required: bool,
    pub checked: bool,
    pub checked_by: Option<String>,
    pub checked_at: Option<DateTime<Utc>>,
}

async fn room_unit(pool: &PgPool, room_id: Uuid) -> ApiResult<Uuid> {
    let unit: Option<Uuid> =
        sqlx::query_scalar("SELECT unit_id FROM rooms WHERE id = $1")
            .bind(room_id)
            .fetch_optional(pool)
            .await?;
    ApiError::required(unit, "room")
}

async fn guard(user: &AuthUser, pool: &PgPool, room_id: Uuid) -> ApiResult<Uuid> {
    crate::modules::require(user, MODULE)?;
    let unit_id = room_unit(pool, room_id).await?;
    ApiError::ensure(
        user.can_access_unit_in(MODULE, unit_id),
        ApiError::Forbidden,
        "this room is outside your assigned units",
    )?;
    Ok(unit_id)
}

#[derive(Deserialize)]
pub struct TurnoverQuery {
    pub state: Option<String>,
    pub unit: Option<Uuid>,
    /// The expanded unit set of a building or pole scope, applied before the
    /// LIMIT so a narrowed view never silently loses rows.
    #[serde(default, deserialize_with = "crate::api::csv_opt_uuids")]
    pub units: Option<Vec<Uuid>>,
    pub limit: Option<i64>,
}

async fn list(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<TurnoverQuery>,
) -> ApiResult<Json<Vec<TurnoverView>>> {
    crate::modules::require(&user, MODULE)?;
    let scope = user.module_units(MODULE);

    let statuses: Vec<&str> = q
        .state
        .as_deref()
        .map(|s| s.split(',').map(str::trim).filter(|s| !s.is_empty()).collect())
        .unwrap_or_else(|| vec!["dirty", "in_progress", "cleaned", "inspected"]);

    let rows = sqlx::query_as::<_, TurnoverRow>(
        "SELECT t.id, t.room_id, r.label AS room_label, r.unit_id, u.name AS unit_name,
                t.bed_id, b.label AS bed_label,
                t.kind, t.state, t.started_at, t.cleaned_at, t.inspected_at,
                t.released_at, t.note, iu.display_name AS inspected_by,
                COALESCE(dp.first_name || ' ' || dp.last_name, NULL) AS departed
           FROM hk_turnovers t
           JOIN rooms r ON r.id = t.room_id
           JOIN units u ON u.id = r.unit_id
           LEFT JOIN beds b ON b.id = t.bed_id
           LEFT JOIN users iu ON iu.id = t.inspected_by
           LEFT JOIN stays ds ON ds.id = t.departed_stay_id
           LEFT JOIN patients dp ON dp.id = ds.patient_id
          WHERE t.state = ANY($1)
            AND ($2::uuid[] IS NULL OR r.unit_id = ANY($2))
            AND ($3::uuid IS NULL OR r.unit_id = $3)
            AND ($4::uuid[] IS NULL OR r.unit_id = ANY($4))
          ORDER BY t.created_at DESC
          LIMIT $5",
    )
    .bind(&statuses)
    .bind(scope.clone())
    .bind(q.unit)
    .bind(&q.units)
    .bind(q.limit.unwrap_or(200))
    .fetch_all(&state.pool)
    .await?;

    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let checks = load_checks(&state.pool, row.id).await?;
        let outstanding = checks.iter().filter(|c| c.required && !c.checked).count();
        out.push(TurnoverView {
            id: row.id,
            room_id: row.room_id,
            room_label: row.room_label,
            unit_id: row.unit_id,
            unit_name: row.unit_name,
            bed_id: row.bed_id,
            bed_label: row.bed_label,
            kind: row.kind,
            state: row.state,
            departed_patient: row.departed,
            started_at: row.started_at,
            cleaned_at: row.cleaned_at,
            inspected_at: row.inspected_at,
            inspected_by: row.inspected_by,
            released_at: row.released_at,
            note: row.note,
            checks,
            outstanding,
        });
    }

    Ok(Json(out))
}

#[derive(Deserialize)]
pub struct CreateTurnover {
    pub room_id: Uuid,
    /// Omit to turn over the whole room; give one to do a single bed.
    pub bed_id: Option<Uuid>,
    #[serde(default)]
    pub kind: Option<String>,
    pub departed_stay_id: Option<Uuid>,
    pub note: Option<String>,
}

async fn create(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<CreateTurnover>,
) -> ApiResult<Json<TurnoverView>> {
    let unit_id = guard(&user, &state.pool, body.room_id).await?;
    let kind = body.kind.unwrap_or_else(|| "standard".into());
    ApiError::ensure(
        matches!(kind.as_str(), "standard" | "terminal" | "discharge" | "scheduled"),
        ApiError::BadRequest,
        "unknown turnover kind",
    )?;

    // Which beds the lock goes on: the named one, or every live bed in the room.
    let bed_ids: Vec<Uuid> = match body.bed_id {
        Some(b) => vec![b],
        None => sqlx::query_scalar(
            "SELECT id FROM beds WHERE room_id = $1 AND is_active ORDER BY label",
        )
        .bind(body.room_id)
        .fetch_all(&state.pool)
        .await?,
    };

    let id = Uuid::now_v7();
    let mut tx = state.pool.begin().await?;

    sqlx::query(
        "INSERT INTO hk_turnovers (id, room_id, bed_id, departed_stay_id, kind, state, note)
         VALUES ($1,$2,$3,$4,$5,'dirty',$6)",
    )
    .bind(id)
    .bind(body.room_id)
    .bind(body.bed_id)
    .bind(body.departed_stay_id)
    .bind(&kind)
    .bind(body.note.clone())
    .execute(&mut *tx)
    .await?;

    // The Verrou. Laid now, lifted only by a passing inspection.
    let mut block_ids = Vec::new();
    for bed_id in &bed_ids {
        let bid = store::lay_verrou(
            &mut *tx,
            *bed_id,
            VERROU_KIND,
            Utc::now(),
            None,
            Some(&format!("{kind} turnover")),
            user.id,
        )
        .await?;
        block_ids.push(bid);
    }

    // Seed the checklist so the crew sees what they owe before they start.
    seed_checks(&mut *tx, id, &kind).await?;

    tx.commit().await?;

    for bed_id in &bed_ids {
        state.hub.publish(crate::ws::WsEvent::new(
            crate::modules::topics::BED_CHANGED,
            serde_json::json!({ "bed_id": bed_id }),
        ));
    }
    publish(&state, MODULE, "turnover.created", id);

    let mut view = load_view(&state.pool, id).await?;
    view.unit_id = unit_id;
    Ok(Json(view))
}

/// Copy the template items for this kind into the turnover's own check rows.
///
/// Copied rather than joined live so that editing the template tomorrow does not
/// silently change what a job finished last week was signed off against.
async fn seed_checks<'c, E>(exec: E, turnover_id: Uuid, kind: &str) -> ApiResult<()>
where
    E: sqlx::Executor<'c, Database = sqlx::Postgres>,
{
    sqlx::query(
        "INSERT INTO hk_turnover_checks (turnover_id, item_code, checked)
         SELECT $1, code, false FROM hk_checklist_items WHERE kind = $2
         ON CONFLICT DO NOTHING",
    )
    .bind(turnover_id)
    .bind(kind)
    .execute(exec)
    .await?;
    Ok(())
}

/// One turnover, with its checklist as it stands.
///
/// Not a new shape — the list already returns exactly this for every row.
/// What was missing was a way to ask for one of them by name. Without it, a
/// client holding an id from a websocket event has to page through the
/// list hoping the row is still inside the limit, which is precisely how a
/// detail screen ends up saying "not found" about something it was just
/// told exists.
async fn one(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<TurnoverView>> {
    let t = load_turnover(&state.pool, id).await?;
    guard(&user, &state.pool, t.room_id).await?;
    Ok(Json(load_view(&state.pool, id).await?))
}

async fn start(State(state): State<AppState>, user: AuthUser, Path(id): Path<Uuid>) -> ApiResult<Json<serde_json::Value>> {
    let t = load_turnover(&state.pool, id).await?;
    guard(&user, &state.pool, t.room_id).await?;

    sqlx::query(
        "UPDATE hk_turnovers SET state = 'in_progress', started_at = COALESCE(started_at, now())
         WHERE id = $1 AND state = 'dirty'",
    )
    .bind(id)
    .execute(&state.pool)
    .await?;

    publish(&state, MODULE, "turnover.started", id);
    Ok(Json(serde_json::json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct CheckBody {
    pub item_code: String,
    pub checked: bool,
}

async fn check(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<CheckBody>,
) -> ApiResult<Json<serde_json::Value>> {
    let t = load_turnover(&state.pool, id).await?;
    guard(&user, &state.pool, t.room_id).await?;

    let res = sqlx::query(
        "UPDATE hk_turnover_checks
            SET checked = $1, checked_by = $2, checked_at = CASE WHEN $1 THEN now() ELSE NULL END
          WHERE turnover_id = $3 AND item_code = $4",
    )
    .bind(body.checked)
    .bind(user.id)
    .bind(id)
    .bind(&body.item_code)
    .execute(&state.pool)
    .await?;

    ApiError::ensure(
        res.rows_affected() > 0,
        ApiError::NotFound,
        "that item is not on this turnover's checklist",
    )?;

    publish(&state, MODULE, "turnover.checked", id);
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// Required items still unticked, as readable labels.
///
/// Shared by the two gates that care: the crew signing off, and the inspector
/// releasing the bed. Both need to say *what* is missing, not just "no".
fn outstanding_required(checks: &[CheckView]) -> Vec<String> {
    checks
        .iter()
        .filter(|c| c.required && !c.checked)
        .map(|c| c.label.clone())
        .collect()
}

/// The crew's "we're done here".
///
/// Refused while a required item is still unticked. Letting this through is how
/// a bed ends up marked cleaned with the bathroom still dirty, and the mark is
/// the only thing standing between that room and the next admission.
async fn cleaned(State(state): State<AppState>, user: AuthUser, Path(id): Path<Uuid>) -> ApiResult<Json<serde_json::Value>> {
    let t = load_turnover(&state.pool, id).await?;
    guard(&user, &state.pool, t.room_id).await?;

    let checks = load_checks(&state.pool, id).await?;
    let missing = outstanding_required(&checks);
    ApiError::ensure(
        missing.is_empty(),
        ApiError::Conflict,
        format!("cannot sign off: still outstanding — {}", missing.join(", ")),
    )?;

    sqlx::query(
        "UPDATE hk_turnovers SET state = 'cleaned', cleaned_at = now()
         WHERE id = $1 AND state IN ('dirty','in_progress')",
    )
    .bind(id)
    .execute(&state.pool)
    .await?;

    publish(&state, MODULE, "turnover.cleaned", id);
    Ok(Json(serde_json::json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct InspectBody {
    pub passed: bool,
    pub note: Option<String>,
}

/// The moment a bed comes back.
///
/// A pass releases the bed and lifts every cleaning Verrou it carries. A fail
/// sends the job back to `in_progress` rather than to `dirty`, because the crew
/// is still standing in the room and the honest state is "not finished", not
/// "not started".
async fn inspect(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<InspectBody>,
) -> ApiResult<Json<serde_json::Value>> {
    let t = load_turnover(&state.pool, id).await?;
    guard(&user, &state.pool, t.room_id).await?;

    if body.passed {
        let checks = load_checks(&state.pool, id).await?;
        let missing = outstanding_required(&checks);
        ApiError::ensure(
            missing.is_empty(),
            ApiError::Conflict,
            format!("cannot release: still outstanding — {}", missing.join(", ")),
        )?;
    }

    let next = if body.passed { "released" } else { "in_progress" };

    let mut tx = state.pool.begin().await?;
    sqlx::query(
        "UPDATE hk_turnovers
            SET state = $1,
                inspected_at = now(),
                inspected_by = $2,
                released_at = CASE WHEN $1 = 'released' THEN now() ELSE released_at END,
                note = COALESCE($3, note)
          WHERE id = $4",
    )
    .bind(next)
    .bind(user.id)
    .bind(body.note.clone())
    .bind(id)
    .execute(&mut *tx)
    .await?;

    let mut freed: Vec<Uuid> = Vec::new();
    if body.passed {
        let beds: Vec<Uuid> = match t.bed_id {
            Some(b) => vec![b],
            None => sqlx::query_scalar(
                "SELECT id FROM beds WHERE room_id = $1 AND is_active",
            )
            .bind(t.room_id)
            .fetch_all(&mut *tx)
            .await?,
        };
        for bed_id in beds {
            store::lift_verrous_of_kind(&mut *tx, bed_id, VERROU_KIND).await?;
            freed.push(bed_id);
        }
    }
    tx.commit().await?;

    for bed_id in &freed {
        state.hub.publish(crate::ws::WsEvent::new(
            crate::modules::topics::BED_CHANGED,
            serde_json::json!({ "bed_id": bed_id }),
        ));
    }
    publish(
        &state,
        MODULE,
        if body.passed { "turnover.released" } else { "turnover.failed" },
        id,
    );

    Ok(Json(serde_json::json!({ "ok": true, "released_beds": freed })))
}

async fn abort(State(state): State<AppState>, user: AuthUser, Path(id): Path<Uuid>) -> ApiResult<Json<serde_json::Value>> {
    let t = load_turnover(&state.pool, id).await?;
    guard(&user, &state.pool, t.room_id).await?;

    let mut tx = state.pool.begin().await?;
    sqlx::query("UPDATE hk_turnovers SET state = 'aborted' WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;

    let beds: Vec<Uuid> = match t.bed_id {
        Some(b) => vec![b],
        None => sqlx::query_scalar("SELECT id FROM beds WHERE room_id = $1 AND is_active")
            .bind(t.room_id)
            .fetch_all(&mut *tx)
            .await?,
    };
    for bed_id in beds {
        store::lift_verrous_of_kind(&mut *tx, bed_id, VERROU_KIND).await?;
    }
    tx.commit().await?;

    publish(&state, MODULE, "turnover.aborted", id);
    Ok(Json(serde_json::json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct ChecklistQuery {
    pub kind: Option<String>,
}

/// One line of a checklist.
///
/// A named struct rather than the tuple the query returns: the crew screen has
/// to render these, and `row[2]` is not a field name anyone can read six
/// months later.
#[derive(Serialize)]
pub struct ChecklistItem {
    pub code: String,
    pub label: String,
    pub required: bool,
    pub sort_order: i32,
}

async fn checklist(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<ChecklistQuery>,
) -> ApiResult<Json<Vec<ChecklistItem>>> {
    crate::modules::require(&user, MODULE)?;
    let kind = q.kind.unwrap_or_else(|| "standard".into());

    let rows: Vec<(String, String, bool, i32)> = sqlx::query_as(
        "SELECT code, label, required, sort_order FROM hk_checklist_items
          WHERE kind = $1 ORDER BY sort_order, code",
    )
    .bind(kind)
    .fetch_all(&state.pool)
    .await?;

    Ok(Json(
        rows.into_iter()
            .map(|(code, label, required, sort_order)| ChecklistItem {
                code,
                label,
                required,
                sort_order,
            })
            .collect(),
    ))
}

/// Per-unit counts by state — the wall board's whole payload.
async fn board(State(state): State<AppState>, user: AuthUser) -> ApiResult<Json<Vec<UnitBoard>>> {
    crate::modules::require(&user, MODULE)?;
    let scope = user.module_units(MODULE);

    let rows: Vec<(Uuid, String, String, i64)> = sqlx::query_as(
        "SELECT r.unit_id, u.name, t.state, count(*)
           FROM hk_turnovers t
           JOIN rooms r ON r.id = t.room_id
           JOIN units u ON u.id = r.unit_id
          WHERE t.state IN ('dirty','in_progress','cleaned','inspected')
            AND ($1::uuid[] IS NULL OR r.unit_id = ANY($1))
          GROUP BY r.unit_id, u.name, t.state
          ORDER BY u.name",
    )
    .bind(scope)
    .fetch_all(&state.pool)
    .await?;

    let mut units: Vec<UnitBoard> = Vec::new();
    for (unit_id, name, state, n) in rows {
        let entry = match units.iter_mut().find(|e| e.unit_id == unit_id) {
            Some(e) => e,
            None => {
                units.push(UnitBoard {
                    unit_id,
                    name: name.clone(),
                    dirty: 0,
                    in_progress: 0,
                    cleaned: 0,
                    awaiting_inspection: 0,
                });
                units.last_mut().unwrap()
            }
        };
        match state.as_str() {
            "dirty" => entry.dirty = n,
            "in_progress" => entry.in_progress = n,
            // `cleaned` is done work; `inspected` is work waiting on a sign-off,
            // and that is the gap a supervisor needs to see separately.
            "cleaned" => entry.cleaned = n,
            "inspected" => entry.awaiting_inspection = n,
            _ => {}
        }
    }

    Ok(Json(units))
}

#[derive(Serialize)]
pub struct UnitBoard {
    pub unit_id: Uuid,
    pub name: String,
    pub dirty: i64,
    pub in_progress: i64,
    pub cleaned: i64,
    pub awaiting_inspection: i64,
}

#[derive(sqlx::FromRow)]
struct TurnoverRow {
    id: Uuid,
    room_id: Uuid,
    room_label: String,
    unit_id: Uuid,
    unit_name: String,
    bed_id: Option<Uuid>,
    bed_label: Option<String>,
    kind: String,
    state: String,
    started_at: Option<DateTime<Utc>>,
    cleaned_at: Option<DateTime<Utc>>,
    inspected_at: Option<DateTime<Utc>>,
    released_at: Option<DateTime<Utc>>,
    note: Option<String>,
    inspected_by: Option<String>,
    departed: Option<String>,
}

async fn load_turnover(pool: &PgPool, id: Uuid) -> ApiResult<TurnoverRow> {
    let row = sqlx::query_as::<_, TurnoverRow>(
        "SELECT t.id, t.room_id, r.label AS room_label, r.unit_id, u.name AS unit_name,
                t.bed_id, b.label AS bed_label, t.kind, t.state, t.started_at, t.cleaned_at,
                t.inspected_at, t.released_at, t.note, iu.display_name AS inspected_by,
                dp.first_name || ' ' || dp.last_name AS departed
           FROM hk_turnovers t
           JOIN rooms r ON r.id = t.room_id
           JOIN units u ON u.id = r.unit_id
           LEFT JOIN beds b ON b.id = t.bed_id
           LEFT JOIN users iu ON iu.id = t.inspected_by
           LEFT JOIN stays ds ON ds.id = t.departed_stay_id
           LEFT JOIN patients dp ON dp.id = ds.patient_id
          WHERE t.id = $1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    ApiError::required(row, "turnover")
}

async fn load_checks(pool: &PgPool, turnover_id: Uuid) -> ApiResult<Vec<CheckView>> {
    let rows: Vec<(String, String, bool, bool, Option<String>, Option<DateTime<Utc>>)> =
        sqlx::query_as(
            "SELECT c.item_code, i.label, c.checked, i.required, u.display_name, c.checked_at
               FROM hk_turnover_checks c
               JOIN hk_checklist_items i ON i.kind = (SELECT kind FROM hk_turnovers WHERE id = $1)
                                     AND i.code = c.item_code
               LEFT JOIN users u ON u.id = c.checked_by
              WHERE c.turnover_id = $1
              ORDER BY i.sort_order, i.code",
        )
        .bind(turnover_id)
        .fetch_all(pool)
        .await?;

    Ok(rows
        .into_iter()
        .map(|(code, label, checked, required, by, at)| CheckView {
            code,
            label,
            required,
            checked,
            checked_by: by,
            checked_at: at,
        })
        .collect())
}

async fn load_view(pool: &PgPool, id: Uuid) -> ApiResult<TurnoverView> {
    let row = load_turnover(pool, id).await?;
    let checks = load_checks(pool, id).await?;
    let outstanding = checks.iter().filter(|c| c.required && !c.checked).count();

    Ok(TurnoverView {
        id: row.id,
        room_id: row.room_id,
        room_label: row.room_label,
        unit_id: row.unit_id,
        unit_name: row.unit_name,
        bed_id: row.bed_id,
        bed_label: row.bed_label,
        kind: row.kind,
        state: row.state,
        departed_patient: row.departed,
        started_at: row.started_at,
        cleaned_at: row.cleaned_at,
        inspected_at: row.inspected_at,
        inspected_by: row.inspected_by,
        released_at: row.released_at,
        note: row.note,
        checks,
        outstanding,
    })
}
