//! The shared Tournée HTTP surface.
//!
//! Rounds belong to a module but are stored in one place, so this router is
//! generic: the module comes from the round's own `module_id`, and the gate is
//! applied against *that* rather than against a route prefix. A module therefore
//! gets its whole round API without registering anything.
//!
//! Unit scoping is enforced here too. A cleaning crew granted two units sees
//! only rounds that touch those units, and cannot close a stop standing in a
//! third — which is the same rule `unit_coordinator` already lives by, reused
//! rather than restated per module.

use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::api::parse_time;
use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::patterns::store;
use crate::patterns::tournee::{Round, RoundStatus, StopStatus};
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list).post(create))
        .route("/{id}", get(one))
        .route("/{id}/stops", post(add_stop))
        .route("/{id}/cancel", post(cancel))
        .route("/stops/{id}/status", post(stop_status))
}

/// A round as the client sees it: the domain type plus the derived numbers a
/// board wants, so no client has to count stops itself.
#[derive(Serialize)]
pub struct RoundView {
    #[serde(flatten)]
    pub round: Round,
    pub done: usize,
    pub total: usize,
    pub units: Vec<Uuid>,
}

impl From<Round> for RoundView {
    fn from(round: Round) -> Self {
        let (done, total) = round.progress();
        let units = round_units(&round);
        Self {
            done,
            total,
            units,
            round,
        }
    }
}

fn round_units(round: &Round) -> Vec<Uuid> {
    let mut seen: Vec<Uuid> = Vec::new();
    for s in &round.stops {
        if let Some(u) = s.unit_id {
            if !seen.contains(&u) {
                seen.push(u);
            }
        }
    }
    seen
}

/// May this user see this round at all?
///
/// A round with no unit on any stop is hospital-wide by construction — there is
/// nothing to scope it down to — so it is visible to anyone who holds the module.
fn visible(user: &AuthUser, module_id: &str, round: &Round) -> bool {
    let Some(scope) = user.module_units(module_id) else {
        return true;
    };
    let units = round_units(round);
    units.is_empty() || units.iter().any(|u| scope.contains(u))
}

/// May this user close this stop?
fn closable(user: &AuthUser, module_id: &str, stop_unit: Option<Uuid>) -> bool {
    let Some(scope) = user.module_units(module_id) else {
        return true;
    };
    match stop_unit {
        Some(u) => scope.contains(&u),
        None => true,
    }
}

#[derive(Deserialize)]
pub struct ListQuery {
    pub module: String,
    /// Comma-separated round statuses. Empty means everything but cancelled.
    pub status: Option<String>,
    /// Restrict to rounds assigned to the caller.
    pub mine: Option<bool>,
    pub limit: Option<i64>,
}

async fn list(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<ListQuery>,
) -> ApiResult<Json<Vec<RoundView>>> {
    crate::modules::require(&user, &q.module)?;

    let statuses: Vec<&str> = q
        .status
        .as_deref()
        .map(|s| {
            s.split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_else(|| vec!["planned", "in_progress"]);

    let rounds =
        store::list_rounds(&state.pool, &q.module, &statuses, q.limit.unwrap_or(50)).await?;

    let out: Vec<RoundView> = rounds
        .into_iter()
        .filter(|r| visible(&user, &q.module, r))
        .filter(|r| !q.mine.unwrap_or(false) || r.crew_user_id == Some(user.id))
        .map(RoundView::from)
        .collect();

    Ok(Json(out))
}

#[derive(Deserialize)]
pub struct StopInput {
    pub seq: i32,
    pub unit_id: Option<Uuid>,
    pub room_id: Option<Uuid>,
    pub bed_id: Option<Uuid>,
    pub stay_id: Option<Uuid>,
    pub service_code: Option<String>,
}

#[derive(Deserialize)]
pub struct CreateRound {
    pub module: String,
    pub kind: String,
    pub label: Option<String>,
    pub crew_user_id: Option<Uuid>,
    #[serde(default)]
    pub zone: serde_json::Value,
    pub starts_at: Option<String>,
    pub ends_at: Option<String>,
    #[serde(default)]
    pub stops: Vec<StopInput>,
}

async fn create(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<CreateRound>,
) -> ApiResult<Json<RoundView>> {
    crate::modules::require(&user, &body.module)?;

    let starts = body.starts_at.as_ref().map(|s| parse_time(s)).transpose()?;
    let ends = body.ends_at.as_ref().map(|s| parse_time(s)).transpose()?;

    for s in &body.stops {
        if let Some(u) = s.unit_id {
            ApiError::ensure(
                user.can_access_unit_in(&body.module, u),
                ApiError::Forbidden,
                "this round stops in a unit you are not assigned to",
            )?;
        }
    }

    let id = store::create_round(
        &state.pool,
        &body.module,
        &body.kind,
        body.label.as_deref(),
        body.crew_user_id,
        body.zone,
        starts,
        ends,
    )
    .await?;

    for s in &body.stops {
        store::add_stop(
            &state.pool,
            id,
            s.seq,
            s.unit_id,
            s.room_id,
            s.bed_id,
            s.stay_id,
            s.service_code.as_deref(),
        )
        .await?;
    }

    publish(&state, &body.module, "round.created", id);
    let round = store::load_round(&state.pool, id).await?;
    Ok(Json(round.into()))
}

async fn one(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<RoundView>> {
    let round = store::load_round(&state.pool, id).await?;
    crate::modules::require(&user, &round.module_id)?;
    ApiError::ensure(
        visible(&user, &round.module_id, &round),
        ApiError::Forbidden,
        "this round is outside your assigned units",
    )?;
    Ok(Json(round.into()))
}

async fn add_stop(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<StopInput>,
) -> ApiResult<Json<serde_json::Value>> {
    let round = store::load_round(&state.pool, id).await?;
    crate::modules::require(&user, &round.module_id)?;
    if let Some(u) = body.unit_id {
        ApiError::ensure(
            user.can_access_unit_in(&round.module_id, u),
            ApiError::Forbidden,
            "that stop is outside your assigned units",
        )?;
    }

    let stop_id = store::add_stop(
        &state.pool,
        id,
        body.seq,
        body.unit_id,
        body.room_id,
        body.bed_id,
        body.stay_id,
        body.service_code.as_deref(),
    )
    .await?;

    publish(&state, &round.module_id, "round.stop.added", id);
    Ok(Json(serde_json::json!({ "id": stop_id })))
}

#[derive(Deserialize)]
pub struct StopStatusBody {
    /// `pending` · `in_progress` · `done` · `skipped`
    pub status: String,
    pub note: Option<String>,
}

async fn stop_status(
    State(state): State<AppState>,
    user: AuthUser,
    Path(stop_id): Path<Uuid>,
    Json(body): Json<StopStatusBody>,
) -> ApiResult<Json<serde_json::Value>> {
    let status = match body.status.as_str() {
        "pending" => StopStatus::Pending,
        "in_progress" => StopStatus::InProgress,
        "done" => StopStatus::Done,
        "skipped" => StopStatus::Skipped,
        other => {
            return Err(ApiError::BadRequest(format!(
                "unknown stop status `{other}`"
            )));
        }
    };

    let row: Option<(Uuid, Option<Uuid>, String)> = sqlx::query_as(
        "SELECT s.round_id, s.unit_id, r.module_id
           FROM round_stops s
           JOIN rounds r ON r.id = s.round_id
          WHERE s.id = $1",
    )
    .bind(stop_id)
    .fetch_optional(&state.pool)
    .await?;

    let (round_id, unit_id, module_id) = ApiError::required(row, "round stop")?;
    crate::modules::require(&user, &module_id)?;
    ApiError::ensure(
        closable(&user, &module_id, unit_id),
        ApiError::Forbidden,
        "that stop is outside your assigned units",
    )?;

    store::set_stop_status(&state.pool, stop_id, status, body.note.as_deref()).await?;

    // Re-read so the payload carries the round state the stops just produced.
    let round = store::load_round(&state.pool, round_id).await?;
    let (done, total) = round.progress();
    publish(&state, &module_id, "round.stop.updated", round_id);

    Ok(Json(serde_json::json!({
        "ok": true,
        "round_status": status_name(round.status),
        "done": done,
        "total": total,
    })))
}

async fn cancel(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    let round = store::load_round(&state.pool, id).await?;
    crate::modules::require(&user, &round.module_id)?;
    ApiError::ensure(
        visible(&user, &round.module_id, &round),
        ApiError::Forbidden,
        "this round is outside your assigned units",
    )?;

    store::cancel_round(&state.pool, id).await?;
    publish(&state, &round.module_id, "round.cancelled", id);
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// Publish inside the owning module's event family.
///
/// The topic is built from the module id so a consumer subscribed to `housekeeping.`
/// sees `housekeeping.round.created` without knowing this function exists.
pub fn publish(state: &AppState, module_id: &str, suffix: &str, id: Uuid) {
    let prefix = crate::modules::find(module_id)
        .and_then(|m| m.event_topics.first())
        .map(|t| t.trim_end_matches('.').to_owned())
        .unwrap_or_else(|| module_id.to_owned());

    state.hub.publish(crate::ws::WsEvent::new(
        format!("{prefix}.{suffix}"),
        serde_json::json!({ "id": id, "module": module_id }),
    ));
}

fn status_name(s: RoundStatus) -> &'static str {
    match s {
        RoundStatus::Planned => "planned",
        RoundStatus::InProgress => "in_progress",
        RoundStatus::Completed => "completed",
        RoundStatus::Cancelled => "cancelled",
    }
}

/// Exposed for module handlers that need the same timestamp parsing.
#[allow(dead_code)]
pub fn as_utc(raw: &str) -> ApiResult<DateTime<Utc>> {
    parse_time(raw)
}
