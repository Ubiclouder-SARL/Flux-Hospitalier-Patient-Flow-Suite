//! C4 · Transports.
//!
//! Requests, dispatch and the fleet.
//!
//! The module is a queue with a clock attached. A request exists before a
//! vehicle does, and the whole job of the dispatcher board is to make the gap
//! between the two visible early — a transport discovered unstaffed at the hour
//! it is due is a cancelled scan or a missed dialysis slot.
//!
//! Companion seats come from the Accompagnant pattern rather than being typed
//! in. The ward already recorded who sleeps in the room; the dispatcher
//! re-asking produces a second answer, and the second answer is the one that
//! turns out to be wrong when the car is two seats short.

use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::api::rounds::publish;
use crate::api::{parse_time, parse_time_end};
use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::patterns::accompagnant::Companion;
use crate::state::AppState;

const MODULE: &str = "transports";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/requests", get(list).post(create))
        .route("/requests/{id}/status", post(set_status))
        .route("/requests/{id}/assign", post(assign))
        .route("/vehicles", get(list_vehicles).post(create_vehicle))
        .route("/vehicles/{id}/toggle", post(toggle_vehicle))
        .route("/board", get(board))
}

fn valid_kind(k: &str) -> bool {
    matches!(
        k,
        "internal" | "inter_hospital" | "imaging" | "dialysis" | "discharge"
    )
}

fn valid_status(s: &str) -> bool {
    matches!(
        s,
        "requested" | "scheduled" | "en_route" | "done" | "cancelled" | "no_show"
    )
}

#[derive(Clone, Serialize)]
pub struct RequestView {
    pub id: Uuid,
    pub stay_id: Option<Uuid>,
    pub patient_id: Uuid,
    pub patient_name: String,
    pub kind: String,
    pub reason: Option<String>,
    pub scheduled_at: DateTime<Utc>,
    pub from_unit_id: Option<Uuid>,
    pub from_unit: Option<String>,
    pub to_unit_id: Option<Uuid>,
    pub to_unit: Option<String>,
    pub destination: Option<String>,
    /// Snapshot of how the patient moved when the request was raised.
    ///
    /// Not joined through to the patient on read: mobility changes — a knee gets
    /// operated on, a stroke lands — and the record of what the crew was told
    /// to prepare for must say what was true at the time, not what is true now.
    pub mobility_level: String,
    pub needs_wheelchair: bool,
    pub companion_seats: i32,
    pub status: String,
    pub vehicle_id: Option<Uuid>,
    pub vehicle_label: Option<String>,
    pub crew_user_id: Option<Uuid>,
    pub crew_name: Option<String>,
    pub completed_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    /// Minutes until pickup, negative when late. The board sorts on this and a
    /// dispatcher reads the sign before they read the number.
    pub minutes_to_pickup: i64,
    pub late: bool,
}

#[derive(Deserialize)]
pub struct RequestQuery {
    pub status: Option<String>,
    pub unit: Option<Uuid>,
    /// Comma-separated unit ids — the périmètre cascade. Matched against
    /// *either* end of the request: a ward needs its inbound transfers as much
    /// as its outbound ones.
    #[serde(default, deserialize_with = "crate::api::csv_opt_uuids")]
    pub units: Option<Vec<Uuid>>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub mine: Option<bool>,
    pub limit: Option<i64>,
}

const REQUEST_SELECT: &str = "
    SELECT t.id, t.stay_id, t.patient_id,
           p.first_name || ' ' || p.last_name AS patient_name,
           t.kind, t.reason, t.scheduled_at,
           t.from_unit_id, fu.name AS from_unit, t.to_unit_id, tu.name AS to_unit, t.destination,
           t.needs_wheelchair, t.mobility_level, t.companion_seats, t.status,
           t.vehicle_id, v.label AS vehicle_label, t.crew_user_id, cu.display_name AS crew_name,
           t.completed_at, t.created_at
      FROM transport_requests t
      JOIN patients p ON p.id = t.patient_id
      LEFT JOIN units fu ON fu.id = t.from_unit_id
      LEFT JOIN units tu ON tu.id = t.to_unit_id
      LEFT JOIN vehicles v ON v.id = t.vehicle_id
      LEFT JOIN users cu ON cu.id = t.crew_user_id";

async fn list(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<RequestQuery>,
) -> ApiResult<Json<Vec<RequestView>>> {
    crate::modules::require(&user, MODULE)?;
    let scope = user.module_units(MODULE);

    let statuses: Vec<&str> = q
        .status
        .as_deref()
        .map(|s| {
            s.split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_else(|| vec!["requested", "scheduled", "en_route"]);

    let from = q.from.as_ref().map(|s| parse_time(s)).transpose()?;
    let to = q.to.as_ref().map(|s| parse_time_end(s)).transpose()?;

    let rows = sqlx::query_as::<_, RequestRow>(sqlx::AssertSqlSafe(format!(
        "{REQUEST_SELECT}
      WHERE t.status = ANY($1)
        AND ($2::timestamptz IS NULL OR t.scheduled_at >= $2)
        AND ($3::timestamptz IS NULL OR t.scheduled_at <= $3)
        AND ($4::uuid IS NULL OR t.from_unit_id = $4 OR t.to_unit_id = $4)
        AND ($5::uuid[] IS NULL
             OR t.from_unit_id IS NULL AND t.to_unit_id IS NULL
             OR t.from_unit_id = ANY($5) OR t.to_unit_id = ANY($5))
        AND ($6::bool = false OR t.crew_user_id = $7)
        AND ($8::uuid[] IS NULL
             OR t.from_unit_id = ANY($8) OR t.to_unit_id = ANY($8))
      ORDER BY t.scheduled_at
      LIMIT $9"
    )))
    .bind(&statuses)
    .bind(from)
    .bind(to)
    .bind(q.unit)
    .bind(scope)
    .bind(q.mine.unwrap_or(false))
    .bind(user.id)
    .bind(q.units)
    .bind(q.limit.unwrap_or(200))
    .fetch_all(&state.pool)
    .await?;

    let now = Utc::now();
    Ok(Json(rows.into_iter().map(|r| to_view(r, now)).collect()))
}

fn to_view(r: RequestRow, now: DateTime<Utc>) -> RequestView {
    let delta = r.scheduled_at - now;
    // Computed before the struct literal: `status` is moved into the view below,
    // so the late check has to read it first.
    let late = delta.num_minutes() < 0 && r.status != "done";
    RequestView {
        id: r.id,
        stay_id: r.stay_id,
        patient_id: r.patient_id,
        patient_name: r.patient_name,
        kind: r.kind,
        reason: r.reason,
        scheduled_at: r.scheduled_at,
        from_unit_id: r.from_unit_id,
        from_unit: r.from_unit,
        to_unit_id: r.to_unit_id,
        to_unit: r.to_unit,
        destination: r.destination,
        mobility_level: r.mobility_level,
        needs_wheelchair: r.needs_wheelchair,
        companion_seats: r.companion_seats,
        status: r.status,
        vehicle_id: r.vehicle_id,
        vehicle_label: r.vehicle_label,
        crew_user_id: r.crew_user_id,
        crew_name: r.crew_name,
        completed_at: r.completed_at,
        created_at: r.created_at,
        minutes_to_pickup: delta.num_minutes(),
        late,
    }
}

#[derive(Deserialize)]
pub struct CreateRequest {
    pub patient_id: Uuid,
    pub stay_id: Option<Uuid>,
    #[serde(default)]
    pub kind: Option<String>,
    pub reason: Option<String>,
    pub scheduled_at: String,
    pub from_unit_id: Option<Uuid>,
    pub to_unit_id: Option<Uuid>,
    pub destination: Option<String>,
    /// The mobility the crew should prepare for. Omitted means "whatever the
    /// patient's record says right now"; passing it explicitly is how a
    /// dispatcher records that this particular trip differs — a patient who
    /// normally walks but needs a wheelchair today, say.
    pub mobility_level: Option<String>,
    /// Ignored when `mobility_level` is set: the flag is derived from the
    /// level so the two cannot contradict each other on the same row.
    #[serde(default)]
    pub needs_wheelchair: bool,
    /// Leave unset to derive from the stay's companion record.
    pub companion_seats: Option<i32>,
}

async fn create(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<CreateRequest>,
) -> ApiResult<Json<RequestView>> {
    crate::modules::require(&user, MODULE)?;

    let kind = body.kind.unwrap_or_else(|| "internal".into());
    ApiError::ensure(
        valid_kind(&kind),
        ApiError::BadRequest,
        "unknown transport kind",
    )?;
    let when = parse_time(&body.scheduled_at)?;

    let stay: Option<(Uuid, Option<Uuid>, Option<String>, Option<String>, bool)> = sqlx::query_as(
        "SELECT s.patient_id, s.unit_id, s.companion_relation, s.companion_sex,
                s.companion_overnight
           FROM stays s WHERE s.id = $1",
    )
    .bind(body.stay_id)
    .fetch_optional(&state.pool)
    .await?;

    // The stay is the authoritative source for who the patient is when we have
    // one; a request without a stay is a visitor-side or external transport and
    // carries the patient id as given.
    let patient_id = match &stay {
        Some((pid, _, _, _, _)) => *pid,
        None => body.patient_id,
    };

    let from_unit = match (body.from_unit_id, &stay) {
        (Some(u), _) => Some(u),
        (None, Some((_, Some(u), _, _, _))) => Some(*u),
        (None, _) => None,
    };

    // One seat when a companion is present, zero otherwise. A companion who is
    // named but not staying overnight still rides along if they are listed, so
    // `present()` is the right predicate rather than `overnight`.
    let companion_seats = body.companion_seats.unwrap_or_else(|| match &stay {
        Some((_, _, relation, sex, overnight)) => {
            let c = Companion::normalise(relation.as_deref(), sex.as_deref(), *overnight);
            if c.present() {
                1
            } else {
                0
            }
        }
        None => 0,
    });

    for u in [from_unit, body.to_unit_id].into_iter().flatten() {
        ApiError::ensure(
            user.can_access_unit_in(MODULE, u),
            ApiError::Forbidden,
            "that unit is outside your assignment",
        )?;
    }

    let id = Uuid::now_v7();

    // The level the crew prepares for: what the caller says if they say,
    // otherwise what the patient's record says right now. Resolved here rather
    // than joined at read time, so the request keeps a fixed copy of the answer
    // even after the patient's mobility moves.
    let mut mobility = match body.mobility_level.as_deref() {
        Some(raw) => pm_core::mobility::Mobility::parse(raw)
            .ok_or_else(|| ApiError::BadRequest("unknown mobility level".into()))?,
        None => {
            let stored: Option<String> =
                sqlx::query_scalar("SELECT mobility_level FROM patients WHERE id = $1")
                    .bind(patient_id)
                    .fetch_optional(&state.pool)
                    .await?;
            stored
                .as_deref()
                .and_then(pm_core::mobility::Mobility::parse)
                .unwrap_or_default()
        }
    };

    // A caller that still only knows the old boolean gets a row that does not
    // contradict itself: the flag is never allowed to outlive the level it came
    // from, so pushing it up the ladder is the honest resolution.
    if body.needs_wheelchair && !mobility.needs_wheelchair() {
        mobility = pm_core::mobility::Mobility::Wheelchair;
    }

    sqlx::query(
        "INSERT INTO transport_requests (id, stay_id, patient_id, kind, reason, scheduled_at,
                from_unit_id, to_unit_id, destination, needs_wheelchair, mobility_level,
                companion_seats, status)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,'requested')",
    )
    .bind(id)
    .bind(body.stay_id)
    .bind(patient_id)
    .bind(&kind)
    .bind(body.reason.clone())
    .bind(when)
    .bind(from_unit)
    .bind(body.to_unit_id)
    .bind(body.destination.clone())
    .bind(mobility.needs_wheelchair())
    .bind(mobility.as_str())
    .bind(companion_seats)
    .execute(&state.pool)
    .await?;

    publish(&state, MODULE, "request.created", id);
    let row = load_row(&state.pool, id).await?;
    Ok(Json(to_view(row, Utc::now())))
}

#[derive(Deserialize)]
pub struct StatusBody {
    pub status: String,
    pub note: Option<String>,
}

async fn set_status(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<StatusBody>,
) -> ApiResult<Json<serde_json::Value>> {
    crate::modules::require(&user, MODULE)?;
    ApiError::ensure(
        valid_status(&body.status),
        ApiError::BadRequest,
        "unknown status",
    )?;
    let existing = load_row(&state.pool, id).await?;

    sqlx::query(
        "UPDATE transport_requests SET status = $1,
            completed_at = CASE WHEN $1 IN ('done','cancelled','no_show') THEN now() ELSE completed_at END,
            reason = COALESCE($2, reason)
         WHERE id = $3",
    )
    .bind(&body.status)
    .bind(body.note.as_deref())
    .bind(id)
    .execute(&state.pool)
    .await?;

    publish(&state, MODULE, "request.updated", id);
    Ok(Json(serde_json::json!({
        "ok": true, "previous": existing.status, "status": body.status
    })))
}

#[derive(Deserialize)]
pub struct AssignBody {
    pub vehicle_id: Option<Uuid>,
    pub crew_user_id: Option<Uuid>,
}

/// Assigning is what promotes a bare request to a scheduled run.
///
/// The capacity check is the useful part: a 4-seat van already carrying three
/// patients plus two companions cannot take this one, and finding that out at
/// the loading bay is worse than refusing it here.
async fn assign(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<AssignBody>,
) -> ApiResult<Json<serde_json::Value>> {
    crate::modules::require(&user, MODULE)?;
    let req = load_row(&state.pool, id).await?;

    if let Some(vid) = body.vehicle_id {
        let vehicle: Option<(String, i32, bool)> =
            sqlx::query_as("SELECT label, seats, is_active FROM vehicles WHERE id = $1")
                .bind(vid)
                .fetch_optional(&state.pool)
                .await?;
        let (label, seats, active) = ApiError::required(vehicle, "vehicle")?;
        ApiError::ensure(
            active,
            ApiError::Conflict,
            format!("{label} is not in service"),
        )?;

        // Everyone already on this vehicle for this time window, excluding the
        // request being moved.
        let booked: i64 = sqlx::query_scalar(
            "SELECT COALESCE(sum(1 + companion_seats), 0) FROM transport_requests
              WHERE vehicle_id = $1 AND id <> $2 AND status IN ('scheduled','en_route')
                AND abs(EXTRACT(EPOCH FROM (scheduled_at - $3))) < 7200",
        )
        .bind(vid)
        .bind(id)
        .bind(req.scheduled_at)
        .fetch_one(&state.pool)
        .await?;

        let needed = 1 + req.companion_seats as i64;
        ApiError::ensure(
            booked + needed <= seats as i64,
            ApiError::Conflict,
            format!(
                "{label} has {} of {} seats left and this run needs {needed}",
                (seats as i64 - booked).max(0),
                seats
            ),
        )?;
    }

    sqlx::query(
        "UPDATE transport_requests SET vehicle_id = $1, crew_user_id = $2,
            status = CASE WHEN status = 'requested' THEN 'scheduled' ELSE status END
         WHERE id = $3",
    )
    .bind(body.vehicle_id)
    .bind(body.crew_user_id)
    .bind(id)
    .execute(&state.pool)
    .await?;

    publish(&state, MODULE, "request.assigned", id);
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// The dispatcher's wall: unscheduled first, then by time.
///
/// Unassigned is broken out separately because that is the column a dispatcher
/// actually scans. Everything else is noise until that number is zero.
async fn board(State(state): State<AppState>, user: AuthUser) -> ApiResult<Json<Board>> {
    crate::modules::require(&user, MODULE)?;
    let scope = user.module_units(MODULE);
    let day_start = Utc::now();

    let rows = sqlx::query_as::<_, RequestRow>(sqlx::AssertSqlSafe(format!(
        "{REQUEST_SELECT}
      WHERE t.status IN ('requested','scheduled','en_route')
        AND t.scheduled_at >= $1
        AND ($2::uuid[] IS NULL
             OR t.from_unit_id IS NULL AND t.to_unit_id IS NULL
             OR t.from_unit_id = ANY($2) OR t.to_unit_id = ANY($2))
      ORDER BY t.scheduled_at
      LIMIT 300",
    )))
    .bind(day_start)
    .bind(scope)
    .fetch_all(&state.pool)
    .await?;

    let now = Utc::now();
    let mut board = Board {
        unscheduled: Vec::new(),
        scheduled: Vec::new(),
        en_route: Vec::new(),
        late: Vec::new(),
        vehicles: Vec::new(),
    };

    for r in rows {
        let v = to_view(r, now);
        if v.late {
            board.late.push(v.clone());
        }
        match v.status.as_str() {
            "requested" => board.unscheduled.push(v),
            "en_route" => board.en_route.push(v),
            _ => board.scheduled.push(v),
        }
    }

    let fleet: Vec<(Uuid, String, String, i32, i64)> = sqlx::query_as(
        "SELECT v.id, v.label, v.kind, v.seats,
                (SELECT count(*) FROM transport_requests t
                  WHERE t.vehicle_id = v.id AND t.status IN ('scheduled','en_route')
                    AND t.scheduled_at >= $1) AS runs
           FROM vehicles v WHERE v.is_active ORDER BY v.label",
    )
    .bind(day_start)
    .fetch_all(&state.pool)
    .await?;

    board.vehicles = fleet
        .into_iter()
        .map(|(id, label, kind, seats, runs)| VehicleLoad {
            id,
            label,
            kind,
            seats,
            runs,
        })
        .collect();

    Ok(Json(board))
}

#[derive(Serialize)]
pub struct Board {
    pub unscheduled: Vec<RequestView>,
    pub scheduled: Vec<RequestView>,
    pub en_route: Vec<RequestView>,
    pub late: Vec<RequestView>,
    pub vehicles: Vec<VehicleLoad>,
}

#[derive(Serialize)]
pub struct VehicleLoad {
    pub id: Uuid,
    pub label: String,
    pub kind: String,
    pub seats: i32,
    pub runs: i64,
}

#[derive(Deserialize)]
pub struct CreateVehicle {
    pub label: String,
    #[serde(default)]
    pub kind: Option<String>,
    pub seats: Option<i32>,
}

async fn create_vehicle(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<CreateVehicle>,
) -> ApiResult<Json<serde_json::Value>> {
    crate::modules::require(&user, MODULE)?;
    ApiError::ensure(
        !body.label.trim().is_empty(),
        ApiError::BadRequest,
        "a vehicle needs a label",
    )?;
    let kind = body.kind.unwrap_or_else(|| "van".into());
    ApiError::ensure(
        matches!(
            kind.as_str(),
            "van" | "ambulance" | "wheelchair_bus" | "car"
        ),
        ApiError::BadRequest,
        "unknown vehicle kind",
    )?;
    let seats = body.seats.unwrap_or(4);
    ApiError::ensure(
        seats > 0,
        ApiError::BadRequest,
        "a vehicle needs at least one seat",
    )?;

    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO vehicles (id, label, kind, seats, is_active) VALUES ($1,$2,$3,$4,true)",
    )
    .bind(id)
    .bind(body.label.trim())
    .bind(&kind)
    .bind(seats)
    .execute(&state.pool)
    .await?;

    publish(&state, MODULE, "vehicle.created", id);
    Ok(Json(serde_json::json!({ "id": id })))
}

/// Taking a vehicle out of the fleet, or putting it back.
///
/// `is_active` was already honoured at the one place it mattered — `assign`
/// refuses an inactive vehicle — but nothing could set it, so a van sold or
/// written off stayed in the picker forever and the only way to keep it out
/// of the rotation was to remember not to tap it.
///
/// Retiring is refused while the vehicle still carries runs. This is the
/// bed rule again: a thing holding live work does not get taken away from
/// under it. The alternative is a scheduled transport whose vehicle has
/// quietly left the fleet, which the dispatcher finds out at the hour it
/// is due — the exact failure this whole module is built to surface early.
/// Cancelling or reassigning those runs first is not ceremony, it is the
/// thing that actually needs doing.
async fn toggle_vehicle(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    crate::modules::require(&user, MODULE)?;

    let current: Option<bool> = sqlx::query_scalar("SELECT is_active FROM vehicles WHERE id = $1")
        .bind(id)
        .fetch_optional(&state.pool)
        .await?;
    let current = ApiError::required(current, "vehicle")?;

    if current {
        let live: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM transport_requests
              WHERE vehicle_id = $1 AND status IN ('scheduled','en_route') AND scheduled_at >= $2",
        )
        .bind(id)
        .bind(Utc::now())
        .fetch_one(&state.pool)
        .await?;
        ApiError::ensure(
            live == 0,
            ApiError::Conflict,
            format!("ce véhicule a {live} course(s) planifiée(s) : réaffectez-les ou annulez-les avant de le retirer"),
        )?;
    }

    let is_active: Option<bool> = sqlx::query_scalar(
        "UPDATE vehicles SET is_active = NOT is_active WHERE id = $1 RETURNING is_active",
    )
    .bind(id)
    .fetch_optional(&state.pool)
    .await?;
    let is_active = ApiError::required(is_active, "vehicle")?;

    publish(&state, MODULE, "vehicle.changed", id);
    Ok(Json(
        serde_json::json!({ "id": id, "is_active": is_active }),
    ))
}

async fn list_vehicles(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<Vec<serde_json::Value>>> {
    crate::modules::require(&user, MODULE)?;
    // `runs` here is deliberately the *same* count the board reports: active
    // runs from now onward. Two endpoints both called "runs" that mean
    // different things is how a fleet review ends up arguing about numbers
    // instead of about vehicles.
    let now = Utc::now();
    let rows: Vec<(Uuid, String, String, i32, bool, i64)> = sqlx::query_as(
        "SELECT v.id, v.label, v.kind, v.seats, v.is_active,
                (SELECT count(*) FROM transport_requests t
                  WHERE t.vehicle_id = v.id AND t.status IN ('scheduled','en_route')
                    AND t.scheduled_at >= $1) AS runs
           FROM vehicles v ORDER BY v.is_active DESC, v.label",
    )
    .bind(now)
    .fetch_all(&state.pool)
    .await?;

    Ok(Json(
        rows.into_iter()
            .map(|(id, label, kind, seats, active, runs)| {
                serde_json::json!({
                    "id": id, "label": label, "kind": kind, "seats": seats,
                    "is_active": active, "runs": runs
                })
            })
            .collect(),
    ))
}

#[derive(sqlx::FromRow)]
struct RequestRow {
    id: Uuid,
    stay_id: Option<Uuid>,
    patient_id: Uuid,
    patient_name: String,
    kind: String,
    reason: Option<String>,
    scheduled_at: DateTime<Utc>,
    from_unit_id: Option<Uuid>,
    from_unit: Option<String>,
    to_unit_id: Option<Uuid>,
    to_unit: Option<String>,
    destination: Option<String>,
    needs_wheelchair: bool,
    mobility_level: String,
    companion_seats: i32,
    status: String,
    vehicle_id: Option<Uuid>,
    vehicle_label: Option<String>,
    crew_user_id: Option<Uuid>,
    crew_name: Option<String>,
    completed_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
}

async fn load_row(pool: &sqlx::PgPool, id: Uuid) -> ApiResult<RequestRow> {
    let row = sqlx::query_as::<_, RequestRow>(sqlx::AssertSqlSafe(format!(
        "{REQUEST_SELECT} WHERE t.id = $1"
    )))
    .bind(id)
    .fetch_optional(pool)
    .await?;
    ApiError::required(row, "transport request")
}
