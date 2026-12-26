//! Plan Blanc — the surge plan, as an event rather than a view.
//!
//! A plan blanc is a thing that *happens*: someone decides the hospital is
//! under strain, extra beds go out, people are called in, and eventually it
//! is over. That is an event with a start, an owner and an end, and the
//! platform has to be able to say which one is running — because two
//! concurrent activations would each own a set of surge beds and each try to
//! close "the" surge.
//!
//! ## The beds are real
//!
//! A surge bed is an ordinary row in `beds`. It appears on the cockpit, it
//! takes an assignment, it goes through matching and the same block rules as
//! any other bed. A counter of "surge places" would be a second source of
//! truth about capacity, and the ward would end up reconciling it against the
//! floor by hand at two in the morning.
//!
//! ## Closing by ownership
//!
//! The lift is the dangerous half. "Set every surge bed inactive" is a sweep,
//! and a sweep is how the hygiene module lost two turnovers' locks to each
//! other. Everything the activation did is recorded in `pb_opened_beds` and
//! `pb_room_expansions`, and the lift undoes exactly those rows — which also
//! means it can report what it *could not* undo, like a surge bed that has a
//! patient in it.
//!
//! ## What this module is not
//!
//! No clinical content. The délestage tables record the bed consequence a
//! named human declares, never the medical decision behind it. The recall
//! table calls people by name and records when they say they can be here —
//! not their contract, their hours, their rate, or who covers their absence.

use axum::extract::{Path, Query, State};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::api::rounds::publish;
use crate::api::structure::bed_label;
use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::loader::Snapshot;
use crate::state::AppState;

const MODULE: &str = "plan-blanc";

/// The one role that can change the surge.
const CRISIS_ROLE: &str = "crisis_manager";

/// `rooms.capacity` is a smallint checked to 1..24. A conversion cannot pass
/// it, and finding that out from a database error mid-activation is a worse
/// way to learn it than being told.
const MAX_ROOM_CAPACITY: i16 = 24;

const RECALL_STATUSES: [&str; 5] = [
    "to_call",
    "called",
    "acknowledged",
    "unreachable",
    "declined",
];

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/current", get(current))
        .route("/activations", get(list_activations))
        .route("/supply", get(supply))
        .route("/activate", post(activate))
        .route("/{id}", patch(update_activation))
        .route("/{id}/lift", post(lift))
        .route("/{id}/capacity", get(capacity))
        .route("/{id}/beds", get(list_opened_beds).post(open_beds))
        .route("/{id}/beds/{bed_id}/close", post(close_bed))
        .route("/{id}/targets", get(list_targets).post(set_target))
        .route("/{id}/recalls", get(list_recalls).post(add_recall))
        .route("/{id}/recalls/{recall_id}", patch(update_recall))
        .route(
            "/{id}/delegations",
            get(list_delegations).post(add_delegation),
        )
        .route("/{id}/journal", get(list_journal).post(add_journal))
        // The victim chain lives in its own file but shares this module's
        // namespace and gates, so it merges into the same router rather than
        // nesting a second `/api/plan-blanc`.
        .merge(crate::api::victim::routes())
}

// ---------------------------------------------------------------------------
// Gates
// ---------------------------------------------------------------------------

/// The write gate.
///
/// The role *string* is checked, not merely the presence of a grant. A grant
/// is a door; this is the handle. Someone admitted to the module to work the
/// recall list must be able to see the whole surge without being able to
/// stand up forty beds in a corridor or call the crisis off.
fn require_manager(user: &AuthUser) -> ApiResult<()> {
    crate::modules::require(user, MODULE)?;
    if user.is_admin() {
        return Ok(());
    }
    let role = user.module_role(MODULE).unwrap_or_default();
    if role == CRISIS_ROLE {
        Ok(())
    } else {
        Err(ApiError::Forbidden(format!(
            "this needs the `{CRISIS_ROLE}` role; your role in the plan blanc module is `{role}`"
        )))
    }
}

/// Read gate: the module, whatever role sits inside it.
fn require_reader(user: &AuthUser) -> ApiResult<()> {
    crate::modules::require(user, MODULE)?;
    Ok(())
}

fn parse_ts(s: &str) -> ApiResult<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .map(|d| d.with_timezone(&Utc))
        .map_err(|_| ApiError::BadRequest(format!("`{s}` is not an RFC-3339 timestamp")))
}

// ---------------------------------------------------------------------------
// Views
// ---------------------------------------------------------------------------

#[derive(Serialize, sqlx::FromRow)]
struct ActivationView {
    id: Uuid,
    status: String,
    trigger_reason: String,
    triggered_by: Option<Uuid>,
    triggered_by_name: Option<String>,
    /// Who commands the plan, as stated at the PC. Defaults to nothing, in
    /// which case the UI shows who physically triggered it.
    commander_name: Option<String>,
    /// How many beds the PC asked for when the plan was triggered. Stated,
    /// not derived — `beds_opened` is what actually stands up.
    beds_requested: Option<i32>,
    triggered_at: DateTime<Utc>,
    lifted_by: Option<Uuid>,
    lifted_by_name: Option<String>,
    lifted_at: Option<DateTime<Utc>>,
    lift_reason: Option<String>,
    /// Beds this activation opened, and how many of them still exist as
    /// active rows. The gap between the two is what the lift did.
    beds_opened: i64,
    beds_live: i64,
    recalls_total: i64,
    recalls_acknowledged: i64,
}

/// Pull one activation with its counters.
async fn activation_view(
    exe: impl sqlx::Executor<'_, Database = sqlx::Postgres>,
    id: Uuid,
) -> ApiResult<ActivationView> {
    let row: Option<ActivationView> = sqlx::query_as(
        "SELECT a.id, a.status, a.trigger_reason, a.triggered_by, tu.display_name AS triggered_by_name, a.commander_name,
                a.beds_requested,
                a.triggered_at, a.lifted_by, lu.display_name AS lifted_by_name, a.lifted_at, a.lift_reason,
                (SELECT count(*) FROM pb_opened_beds o WHERE o.activation_id = a.id) AS beds_opened,
                (SELECT count(*) FROM pb_opened_beds o
                   JOIN beds b ON b.id = o.bed_id
                  WHERE o.activation_id = a.id AND b.is_active) AS beds_live,
                (SELECT count(*) FROM pb_recalls r WHERE r.activation_id = a.id) AS recalls_total,
                (SELECT count(*) FROM pb_recalls r
                  WHERE r.activation_id = a.id AND r.status = 'acknowledged') AS recalls_acknowledged
           FROM pb_activations a
           LEFT JOIN users tu ON tu.id = a.triggered_by
           LEFT JOIN users lu ON lu.id = a.lifted_by
          WHERE a.id = $1",
    )
    .bind(id)
    .fetch_optional(exe)
    .await?;
    ApiError::required(row, "activation")
}

#[derive(Deserialize)]
struct ActivationPatch {
    /// The trigger reason, rewritten as written: the minutes will quote it.
    trigger_reason: Option<String>,
    /// Who commands the plan. Blank reverts to "whoever triggered it".
    commander_name: Option<String>,
    /// How many beds the plan asked for. The estimate is revised as the
    /// situation unfolds; the revised number is what the next screen works to.
    beds_requested: Option<i32>,
    /// The real start, RFC-3339. The call log arrives and the hour gets
    /// corrected — that is a fact being fixed, not a fact being laundered.
    triggered_at: Option<String>,
}

/// Edit the public facts of a running plan.
///
/// Running plans only: a lifted one is a record, and records get annotated,
/// not rewritten. And every accepted change writes itself into the crisis
/// journal, because the correction has to be visible to the very people
/// acting on what the card said an hour ago.
async fn update_activation(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<ActivationPatch>,
) -> ApiResult<Json<ActivationView>> {
    require_manager(&user)?;
    let act = activation_view(&state.pool, id).await?;
    if act.status != "active" {
        return Err(ApiError::BadRequest(
            "a lifted plan blanc is a record, not a draft".into(),
        ));
    }

    let mut changed: Vec<&str> = Vec::new();

    if let Some(reason) = &body.trigger_reason {
        let reason = reason.trim();
        ApiError::ensure(
            !reason.is_empty(),
            ApiError::BadRequest,
            "the trigger reason cannot be blank",
        )?;
        if reason != act.trigger_reason {
            sqlx::query("UPDATE pb_activations SET trigger_reason = $2 WHERE id = $1")
                .bind(id)
                .bind(reason)
                .execute(&state.pool)
                .await?;
            changed.push("motif");
        }
    }
    if let Some(name) = &body.commander_name {
        let name = name.trim();
        ApiError::ensure(
            name.chars().count() <= 120,
            ApiError::BadRequest,
            "the commander's name is too long",
        )?;
        let next = if name.is_empty() { None } else { Some(name) };
        if next != act.commander_name.as_deref() {
            sqlx::query("UPDATE pb_activations SET commander_name = $2 WHERE id = $1")
                .bind(id)
                .bind(next)
                .execute(&state.pool)
                .await?;
            changed.push("responsable");
        }
    }
    if let Some(beds) = body.beds_requested {
        ApiError::ensure(
            beds >= 0,
            ApiError::BadRequest,
            "the number of beds asked for cannot be negative",
        )?;
        if Some(beds) != act.beds_requested {
            sqlx::query("UPDATE pb_activations SET beds_requested = $2 WHERE id = $1")
                .bind(id)
                .bind(beds)
                .execute(&state.pool)
                .await?;
            changed.push("nombre de lits demandés");
        }
    }
    if let Some(ts) = &body.triggered_at {
        let when = parse_ts(ts)?;
        // One minute of slack for a machine clock running slightly fast;
        // beyond that, a start in the future is a typo or a fiction.
        if when.timestamp() > Utc::now().timestamp() + 60 {
            return Err(ApiError::BadRequest(
                "a plan blanc cannot have started in the future".into(),
            ));
        }
        if when != act.triggered_at {
            sqlx::query("UPDATE pb_activations SET triggered_at = $2 WHERE id = $1")
                .bind(id)
                .bind(when)
                .execute(&state.pool)
                .await?;
            changed.push("heure de déclenchement");
        }
    }

    if !changed.is_empty() {
        // The correction belongs in the written record of the crisis, next
        // to the events it corrects.
        sqlx::query(
            "INSERT INTO pb_journal (id, activation_id, written_by, text)
             VALUES ($1,$2,$3,$4)",
        )
        .bind(Uuid::now_v7())
        .bind(id)
        .bind(user.id)
        .bind(format!(
            "Plan blanc corrigé : {} (par {}).",
            changed.join(", "),
            user.display_name
        ))
        .execute(&state.pool)
        .await?;
        crate::audit::record(
            &state.pool,
            Some(&user),
            "plan_blanc.activation.edit",
            "activation",
            Some(id),
            serde_json::json!({ "changed": changed }),
        )
        .await;
        publish(&state, MODULE, "activation.edited", id);
    }

    Ok(Json(activation_view(&state.pool, id).await?))
}

// ---------------------------------------------------------------------------
// Reading the current crisis
// ---------------------------------------------------------------------------

async fn current(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<Option<ActivationView>>> {
    require_reader(&user)?;
    let id: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM pb_activations WHERE status = 'active' ORDER BY triggered_at LIMIT 1",
    )
    .fetch_optional(&state.pool)
    .await?;

    let Some(id) = id else {
        return Ok(Json(None));
    };
    Ok(Json(Some(activation_view(&state.pool, id).await?)))
}

/// Recent activations, newest first.
///
/// The lifted ones matter as much as the running one: the journal of last
/// week's crisis is the document the hospital reads afterwards, and without
/// a way to list them every screen below the current activation goes blank
/// the moment the crisis ends.
async fn list_activations(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<ActivationQuery>,
) -> ApiResult<Json<Vec<ActivationView>>> {
    require_reader(&user)?;
    let limit = q.limit.unwrap_or(20).clamp(1, 200);
    let rows: Vec<ActivationView> = sqlx::query_as(
        "SELECT a.id, a.status, a.trigger_reason, a.triggered_by, tu.display_name AS triggered_by_name, a.commander_name,
                a.beds_requested,
                a.triggered_at, a.lifted_by, lu.display_name AS lifted_by_name, a.lifted_at, a.lift_reason,
                (SELECT count(*) FROM pb_opened_beds o WHERE o.activation_id = a.id) AS beds_opened,
                (SELECT count(*) FROM pb_opened_beds o
                   JOIN beds b ON b.id = o.bed_id
                  WHERE o.activation_id = a.id AND b.is_active) AS beds_live,
                (SELECT count(*) FROM pb_recalls r WHERE r.activation_id = a.id) AS recalls_total,
                (SELECT count(*) FROM pb_recalls r
                  WHERE r.activation_id = a.id AND r.status = 'acknowledged') AS recalls_acknowledged
           FROM pb_activations a
           LEFT JOIN users tu ON tu.id = a.triggered_by
           LEFT JOIN users lu ON lu.id = a.lifted_by
          ORDER BY a.triggered_at DESC
          LIMIT $1",
    )
    .bind(limit)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(rows))
}

#[derive(Deserialize)]
pub struct ActivationQuery {
    pub limit: Option<i64>,
}

// ---------------------------------------------------------------------------
// Supply — what could be opened
// ---------------------------------------------------------------------------

/// One room's surge potential.
#[derive(Serialize, sqlx::FromRow)]
struct RoomSupply {
    room_id: Uuid,
    room_label: String,
    unit_id: Uuid,    unit_name: String,
    capacity: i16,
    bed_rows: i64,
    /// Beds that fit without touching the room's stated capacity.
    headroom: i64,
    /// Beds that fit if the room's capacity is raised, and the ceiling that
    /// conversion would reach. Zero headroom and zero convertible means this
    /// room cannot take a surge bed at all.
    convertible: i64,
    /// Inactive beds in this room that could be brought back.
    reactivatable: i64,
    /// Those beds, id and label, as JSON aggregated by the query: "transform
    /// one of these" and "add a new one" are different acts, and the operator
    /// has to be able to ask for each.
    reactivables: serde_json::Value,
}

#[derive(Serialize)]
struct SupplyView {
    units: Vec<UnitSupply>,
    rooms: Vec<RoomSupply>,
    total_headroom: i64,
    total_convertible: i64,
    total_reactivatable: i64,
}

#[derive(Serialize)]
struct UnitSupply {
    unit_id: Uuid,
    unit_name: String,
    active_beds: i64,
    free_beds: i64,
    headroom: i64,
    convertible: i64,
    reactivatable: i64,
}

/// Where surge beds could come from, before deciding to open any.
///
/// Headroom and conversion are kept apart rather than added together, because
/// they are different acts. Filling headroom uses a place the building
/// already says exists. Conversion re-describes a room — a corridor becomes a
/// bay — and needs saying so, in a table, with the previous value kept. A
/// single number would hide which of the two is being asked for.
async fn supply(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<SupplyQuery>,
) -> ApiResult<Json<SupplyView>> {
    require_reader(&user)?;
    let scope = user.module_units(MODULE);
    let only_unit = q.unit;

    let rows: Vec<RoomSupply> = sqlx::query_as(
        "SELECT r.id AS room_id, r.label AS room_label, r.unit_id, u.name AS unit_name,
                r.capacity::smallint AS capacity,
                (SELECT count(*) FROM beds b WHERE b.room_id = r.id) AS bed_rows,
                GREATEST(r.capacity - (SELECT count(*) FROM beds b WHERE b.room_id = r.id), 0)::bigint
                    AS headroom,
                GREATEST($2::int - r.capacity, 0)::bigint AS convertible,
                (SELECT count(*) FROM beds b WHERE b.room_id = r.id AND NOT b.is_active) AS reactivatable,
                COALESCE(
                    (SELECT json_agg(json_build_object('id', b.id, 'label', b.label) ORDER BY b.label)
                       FROM beds b WHERE b.room_id = r.id AND NOT b.is_active),
                    '[]'::json) AS reactivables
           FROM rooms r
           JOIN units u ON u.id = r.unit_id
          WHERE r.is_active AND u.is_active
            AND ($1::uuid IS NULL OR r.unit_id = $1)
          ORDER BY u.sort_order, r.label",
    )
    .bind(only_unit)
    .bind(i32::from(MAX_ROOM_CAPACITY))
    .fetch_all(&state.pool)
    .await?;

    let mut by_unit: Vec<UnitSupply> = Vec::new();
    let mut rooms = Vec::new();
    let mut total_headroom = 0i64;
    let mut total_convertible = 0i64;
    let mut total_reactivatable = 0i64;

    let snap = Snapshot::load(&state.pool).await?;
    let now = Utc::now();

    for r in rows {
        if let Some(allowed) = &scope {
            if !allowed.contains(&r.unit_id) {
                continue;
            }
        }
        total_headroom += r.headroom;
        total_convertible += r.convertible;
        total_reactivatable += r.reactivatable;

        if let Some(entry) = by_unit.iter_mut().find(|u| u.unit_id == r.unit_id) {
            entry.headroom += r.headroom;
            entry.convertible += r.convertible;
            entry.reactivatable += r.reactivatable;
        } else {
            by_unit.push(UnitSupply {
                unit_id: r.unit_id,
                unit_name: r.unit_name.clone(),
                active_beds: 0,
                free_beds: 0,
                headroom: r.headroom,
                convertible: r.convertible,
                reactivatable: r.reactivatable,
            });
        }

        // Only surface rooms that can actually contribute; a ward with forty
        // full singles is not a surge option and listing them is noise.
        if r.headroom > 0 || r.convertible > 0 || r.reactivatable > 0 {
            rooms.push(r);
        }
    }

    // Fill the live counts from the same derivation the cockpit uses, so the
    // surge plan and the board cannot disagree about what "free" means.
    for bed in snap.beds.values() {
        let Some(room) = snap.rooms.get(&bed.room_id) else {
            continue;
        };
        let Some(entry) = by_unit.iter_mut().find(|u| u.unit_id == room.unit_id) else {
            continue;
        };
        if bed.is_active {
            entry.active_beds += 1;
            if snap.bed_state(bed.id, now).is_assignable() {
                entry.free_beds += 1;
            }
        }
    }

    Ok(Json(SupplyView {
        units: by_unit,
        rooms,
        total_headroom,
        total_convertible,
        total_reactivatable,
    }))
}

#[derive(Deserialize)]
pub struct SupplyQuery {
    pub unit: Option<Uuid>,
}

// ---------------------------------------------------------------------------
// Opening beds — the shared path
// ---------------------------------------------------------------------------

/// What to stand up.
#[derive(Deserialize, Default)]
pub struct OpenPlan {
    /// Beds to lay into existing rooms.
    #[serde(default)]
    pub rooms: Vec<RoomOpen>,
    /// Existing inactive beds to bring back.
    #[serde(default)]
    pub reactivate: Vec<Uuid>,
}

#[derive(Deserialize)]
pub struct RoomOpen {
    pub room_id: Uuid,
    pub beds: i16,
    /// Allow raising the room's stated capacity to fit. Without this a room
    /// with no headroom is refused rather than silently converted, because
    /// converting is a decision about the building and not a detail.
    #[serde(default)]
    pub convert: bool,
}

#[derive(Serialize, Default)]
pub struct OpenReport {
    pub opened: Vec<OpenedBed>,
    pub expanded: Vec<ExpandedRoom>,
    /// Beds brought back from inactive.
    pub reactivated: Vec<OpenedBed>,
    /// Items not done, each with the reason. Refusals are per item rather than
    /// all-or-nothing: a plan that asks for twelve beds across six rooms and
    /// finds one room full should still get the other five.
    pub refused: Vec<String>,
}

#[derive(Serialize)]
pub struct OpenedBed {
    pub bed_id: Uuid,
    pub label: String,
    pub room_label: String,
    pub unit_name: String,
    pub source: String,
}

#[derive(Serialize)]
pub struct ExpandedRoom {
    pub room_id: Uuid,
    pub room_label: String,
    pub previous_capacity: i16,
    pub raised_to: i16,
}

#[derive(Deserialize)]
pub struct OpenBody {
    #[serde(flatten)]
    pub plan: OpenPlan,
}

/// Stand up the beds in `plan` under `activation_id`.
///
/// Runs inside the caller's transaction so an activation and its first beds
/// land together — a crisis that recorded itself but opened nothing would be
/// an event with no consequence, and the reverse would be beds with no owner.
async fn apply_open(
    tx: &mut sqlx::PgConnection,
    user: &AuthUser,
    activation_id: Uuid,
    plan: &OpenPlan,
) -> ApiResult<OpenReport> {
    let mut report = OpenReport::default();

    for item in &plan.rooms {
        let ctx: Option<(String, Uuid, String, i16, i64)> = sqlx::query_as(
            "SELECT r.label, r.unit_id, u.name, r.capacity,
                    (SELECT count(*) FROM beds b WHERE b.room_id = r.id)
               FROM rooms r JOIN units u ON u.id = r.unit_id
              WHERE r.id = $1",
        )
        .bind(item.room_id)
        .fetch_optional(&mut *tx)
        .await?;

        let (room_label, unit_id, unit_name, capacity, bed_rows) = match ctx {
            Some(c) => c,
            None => {
                report
                    .refused
                    .push(format!("room {r} does not exist", r = item.room_id));
                continue;
            }
        };

        if !user.can_access_unit_in(MODULE, unit_id) {
            report.refused.push(format!(
                "{room_label}: that unit is outside your assignment"
            ));
            continue;
        }

        if !(1..=50).contains(&item.beds) {
            report.refused.push(format!(
                "{room_label}: ask for between 1 and 50 beds, not {n}",
                n = item.beds
            ));
            continue;
        }

        let headroom = (i64::from(capacity) - bed_rows).max(0);
        let target_capacity = if i64::from(item.beds) <= headroom {
            capacity
        } else if item.convert {
            let need = i64::from(item.beds) - headroom;
            let raised = i64::from(capacity) + need;
            if raised > i64::from(MAX_ROOM_CAPACITY) {
                report.refused.push(format!(
                    "{room_label}: holding {n} needs capacity {raised}, and a room cannot be \
                     described as holding more than {max}",
                    n = item.beds,
                    max = MAX_ROOM_CAPACITY
                ));
                continue;
            }
            raised as i16
        } else {
            report.refused.push(format!(
                "{room_label} has room for {headroom} more bed(s) and {want} were asked for. \
                 Pass convert to raise the room's capacity, which records the previous value \
                 so the lift can put it back.",
                headroom = headroom,
                want = item.beds
            ));
            continue;
        };

        // Labels first, checked before anything is written. A failed INSERT
        // would abort the whole transaction and take the rest of the plan
        // with it, so a collision has to be found by looking rather than by
        // trying.
        let existing_labels: Vec<String> =
            sqlx::query_scalar("SELECT label FROM beds WHERE room_id = $1")
                .bind(item.room_id)
                .fetch_all(&mut *tx)
                .await?;

        let mut labels = Vec::with_capacity(item.beds.max(0) as usize);
        let mut clash: Option<String> = None;
        for i in 0..item.beds {
            let label = bed_label(&room_label, target_capacity, bed_rows + i64::from(i));
            if existing_labels.contains(&label) || labels.contains(&label) {
                clash = Some(label);
                break;
            }
            labels.push(label);
        }
        if let Some(label) = clash {
            report.refused.push(format!(
                "{room_label}: a bed named {label} is already in that room, so the next label \
                 is taken. Rename or remove it before adding surge beds here."
            ));
            continue;
        }

        let source = if target_capacity > capacity {
            "open_space"
        } else {
            "headroom"
        };

        if target_capacity > capacity {
            // Keep the first `previous_capacity`. If this activation expands
            // the same room twice, the value to restore is the one it found
            // before the first raise, not the one it made itself.
            sqlx::query(
                "INSERT INTO pb_room_expansions (activation_id, room_id, previous_capacity, raised_to)
                 VALUES ($1,$2,$3,$4)
                 ON CONFLICT (activation_id, room_id) DO UPDATE SET raised_to = EXCLUDED.raised_to",
            )
            .bind(activation_id)
            .bind(item.room_id)
            .bind(capacity)
            .bind(target_capacity)
            .execute(&mut *tx)
            .await?;

            sqlx::query("UPDATE rooms SET capacity = $2 WHERE id = $1 AND capacity < $2")
                .bind(item.room_id)
                .bind(target_capacity)
                .execute(&mut *tx)
                .await?;

            report.expanded.push(ExpandedRoom {
                room_id: item.room_id,
                room_label: room_label.clone(),
                previous_capacity: capacity,
                raised_to: target_capacity,
            });
        }

        for label in labels {
            let bed_id = Uuid::now_v7();
            sqlx::query(
                "INSERT INTO beds (id, room_id, label, grade_adjust, grade_override, is_active)
                 VALUES ($1,$2,$3,0,NULL,true)",
            )
            .bind(bed_id)
            .bind(item.room_id)
            .bind(&label)
            .execute(&mut *tx)
            .await?;

            sqlx::query(
                "INSERT INTO pb_opened_beds (id, activation_id, bed_id, bed_label, source)
                 VALUES ($1,$2,$3,$4,$5)",
            )
            .bind(Uuid::now_v7())
            .bind(activation_id)
            .bind(bed_id)
            .bind(&label)
            .bind(source)
            .execute(&mut *tx)
            .await?;

            report.opened.push(OpenedBed {
                bed_id,
                label,
                room_label: room_label.clone(),
                unit_name: unit_name.clone(),
                source: source.to_string(),
            });
        }
    }

    for bed_id in &plan.reactivate {
        let ctx: Option<(String, String, Uuid, String, bool)> = sqlx::query_as(
            "SELECT b.label, r.label, r.unit_id, u.name, b.is_active
               FROM beds b
               JOIN rooms r ON r.id = b.room_id
               JOIN units u ON u.id = r.unit_id
              WHERE b.id = $1",
        )
        .bind(*bed_id)
        .fetch_optional(&mut *tx)
        .await?;

        let (label, room_label, unit_id, unit_name, is_active) = match ctx {
            Some(c) => c,
            None => {
                report
                    .refused
                    .push(format!("bed {b} does not exist", b = bed_id));
                continue;
            }
        };

        if !user.can_access_unit_in(MODULE, unit_id) {
            report
                .refused
                .push(format!("{label}: that unit is outside your assignment"));
            continue;
        }

        if is_active {
            // Not a failure, and not a success either. Saying "already
            // active" is what tells the caller their plan double-counted a
            // bed without making them think it broke.
            report
                .refused
                .push(format!("{label} ({room_label}) is already active"));
            continue;
        }

        sqlx::query("UPDATE beds SET is_active = true WHERE id = $1")
            .bind(*bed_id)
            .execute(&mut *tx)
            .await?;

        // No `was_active` column: this row existing is the proof that *this*
        // activation is what set the bed active, which is exactly what the
        // lift needs in order to put it back.
        sqlx::query(
            "INSERT INTO pb_opened_beds (id, activation_id, bed_id, bed_label, source)
             VALUES ($1,$2,$3,$4,'reactivated')",
        )
        .bind(Uuid::now_v7())
        .bind(activation_id)
        .bind(*bed_id)
        .bind(&label)
        .execute(&mut *tx)
        .await?;

        report.reactivated.push(OpenedBed {
            bed_id: *bed_id,
            label,
            room_label,
            unit_name,
            source: "reactivated".to_string(),
        });
    }

    Ok(report)
}

async fn open_beds(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<OpenBody>,
) -> ApiResult<Json<OpenReport>> {
    require_manager(&user)?;
    let open = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM pb_activations WHERE id = $1 AND status = 'active'",
    )
    .bind(id)
    .fetch_optional(&state.pool)
    .await?;
    ApiError::required(open.map(|_| ()), "an active activation to open beds under")?;

    let mut tx = state.pool.begin().await?;
    let report = apply_open(&mut *tx, &user, id, &body.plan).await?;
    tx.commit().await?;

    if !report.opened.is_empty() || !report.reactivated.is_empty() {
        publish(&state, MODULE, "beds.opened", id);
        state.hub.publish(crate::ws::WsEvent::new(
            crate::modules::topics::BED_CHANGED,
            serde_json::json!({ "plan_blanc": id }),
        ));
    }
    crate::audit::record(
        &state.pool,
        Some(&user),
        "planblanc.beds.opened",
        "plan_blanc",
        Some(id),
        serde_json::json!({
            "opened": report.opened.len(),
            "reactivated": report.reactivated.len(),
            "expanded": report.expanded.len(),
            "refused": report.refused,
        }),
    )
    .await;

    Ok(Json(report))
}

// ---------------------------------------------------------------------------
// Activate
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct ActivateBody {
    /// Why the plan was triggered. Free text on purpose: it is the sentence a
    /// real person needs to be able to write, not a code from a list. A
    /// `level` enum would invite a mapping nobody agreed to and would change
    /// what the button means.
    pub reason: String,
    /// How many beds the plan is opened for, stated at the PC alongside the
    /// reason. Required: a plan blanc without a stated bed target is not a
    /// decision anyone can act on. What actually stands up afterwards is the
    /// separate, living `beds_opened` count.
    pub beds_requested: Option<i32>,
    /// Who commands the plan. Optional; blank means whoever triggered it.
    #[serde(default)]
    pub commander_name: Option<String>,
    /// The real start time, if it differs from the moment of the click
    /// (the call came earlier and someone is writing it down now). Never a
    /// future time — a plan cannot start in the future from the past.
    #[serde(default)]
    pub triggered_at: Option<String>,
    /// Beds to stand up with the activation, so one press is enough.
    #[serde(default)]
    pub open: OpenPlan,
}

async fn activate(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<ActivateBody>,
) -> ApiResult<Json<serde_json::Value>> {
    require_manager(&user)?;
    let reason = body.reason.trim();
    ApiError::ensure(!reason.is_empty(), ApiError::BadRequest, "a plan blanc needs a stated reason — it is the first thing anyone will ask about afterwards")?;
    let beds_requested = body.beds_requested.unwrap_or(-1);
    ApiError::ensure(
        beds_requested >= 0,
        ApiError::BadRequest,
        "a plan blanc must state how many beds it is opened for — the number is part of the order, not a detail left open",
    )?;
    let commander = body
        .commander_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    // Same rule as the later correction: the start may be written down late,
    // never written forward.
    let triggered_at = match body.triggered_at.as_deref().map(str::trim) {
        None | Some("") => chrono::Utc::now(),
        Some(raw) => {
            let when = chrono::DateTime::parse_from_rfc3339(raw)
                .map_err(|_| ApiError::BadRequest(format!("triggered_at is not a valid date-time: {raw}")))?
                .with_timezone(&chrono::Utc);
            ApiError::ensure(
                when <= chrono::Utc::now(),
                ApiError::BadRequest,
                "the plan cannot start in the future",
            )?;
            when
        }
    };

    let mut tx = state.pool.begin().await?;

    let id = Uuid::now_v7();
    let inserted: Option<Uuid> = sqlx::query_scalar(
        "INSERT INTO pb_activations (id, status, trigger_reason, triggered_by, commander_name, beds_requested, triggered_at)
         VALUES ($1,'active',$2,$3,$4,$5,$6)
         ON CONFLICT DO NOTHING
         RETURNING id",
    )
    .bind(id)
    .bind(reason)
    .bind(user.id)
    .bind(commander.as_deref())
    .bind(beds_requested)
    .bind(triggered_at)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|e| match &e {
        // The partial unique index on `status = 'active'` is what enforces
        // one crisis at a time, and its name is worth surfacing: two people
        // in two rooms pressing the button is the whole point of a crisis,
        // so the answer cannot be a raw constraint violation. Postgres puts
        // the index name in the message, which is what is matched here —
        // `constraint_name()` only exists on the Postgres-specific error type.
        sqlx::Error::Database(db) if db.message().contains("pb_one_active_activation") => {
            ApiError::Blocked(
                "activation_already_open",
                "a plan blanc is already running. Lift it before starting another — two \
                 concurrent activations would each own a set of surge beds and each try to \
                 close \"the\" surge."
                    .to_string(),
            )
        }
        other => ApiError::Internal(other.to_string()),
    })?;

    let Some(id) = inserted else {
        return Err(ApiError::Blocked(
            "activation_already_open",
            "a plan blanc is already running. Lift it before starting another — two \
             concurrent activations would each own a set of surge beds and each try to \
             close \"the\" surge."
                .to_string(),
        ));
    };

    let report = apply_open(&mut *tx, &user, id, &body.open).await?;
    tx.commit().await?;

    if !report.opened.is_empty() || !report.reactivated.is_empty() {
        state.hub.publish(crate::ws::WsEvent::new(
            crate::modules::topics::BED_CHANGED,
            serde_json::json!({ "plan_blanc": id }),
        ));
    }
    publish(&state, MODULE, "activation.started", id);

    crate::audit::record(
        &state.pool,
        Some(&user),
        "planblanc.activated",
        "plan_blanc",
        Some(id),
        serde_json::json!({
            "reason": reason,
            "beds_requested": beds_requested,
            "opened": report.opened.len(),
            "reactivated": report.reactivated.len(),
            "expanded": report.expanded.len(),
            "refused": report.refused,
        }),
    )
    .await;

    Ok(Json(serde_json::json!({
        "activation": activation_view(&state.pool, id).await?,
        "report": report,
    })))
}

// ---------------------------------------------------------------------------
// Lift
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct LiftBody {
    pub reason: String,
}

#[derive(Serialize, Default)]
pub struct LiftReport {
    pub activation_id: Uuid,
    pub removed: i64,
    pub retired: i64,
    pub restored: i64,
    pub left: i64,
    pub held: i64,
    /// What could not be undone, in the caller's words. A lift that silently
    /// left three patients in surge beds is worse than one that says so.
    pub held_detail: Vec<String>,
    pub capacity_restored: i64,
    pub capacity_blocked: Vec<String>,
}

/// End the crisis, undoing exactly what this activation did.
///
/// Beds first, then room capacities. The order is not arbitrary: a room
/// expanded to hold four and then emptied of its two surge beds can go back
/// to two, but only once those rows are gone. Doing it the other way round
/// would find the room still over its previous capacity and refuse a restore
/// that had just become possible.
async fn lift(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<LiftBody>,
) -> ApiResult<Json<LiftReport>> {
    require_manager(&user)?;
    let reason = body.reason.trim();
    ApiError::ensure(
        !reason.is_empty(),
        ApiError::BadRequest,
        "lifting a plan blanc needs a stated reason",
    )?;

    let act: Option<(String,)> = sqlx::query_as("SELECT status FROM pb_activations WHERE id = $1")
        .bind(id)
        .fetch_optional(&state.pool)
        .await?;
    let Some((status,)) = act else {
        return Err(ApiError::NotFound("no such activation".into()));
    };
    if status != "active" {
        return Err(ApiError::Blocked(
            "activation_not_active",
            format!("this activation is already `{status}`; there is nothing to lift"),
        ));
    }

    let mut tx = state.pool.begin().await?;
    let mut report = LiftReport {
        activation_id: id,
        ..Default::default()
    };

    // Everything this activation opened that has not been dealt with. Read by
    // ownership, never by "every surge bed" — a bed another activation made,
    // or a bed that was already there, is not ours to close.
    let open: Vec<(Uuid, Option<Uuid>, String, String)> = sqlx::query_as(
        "SELECT o.id, o.bed_id, o.bed_label, o.source
           FROM pb_opened_beds o
          WHERE o.activation_id = $1 AND o.closed_at IS NULL
          ORDER BY o.opened_at",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;

    for (row_id, bed_id, label, source) in open {
        let Some(bed_id) = bed_id else {
            // The bed row is already gone. Nothing to undo, and the record
            // still says who opened it.
            close_ownership(&mut tx, row_id, "left").await?;
            report.left += 1;
            continue;
        };

        // A planned admission counts as holding the bed alongside an active
        // stay. Closing a bed someone is booked into strands that admission
        // pointing at a bed that is no longer on the board.
        let holds: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM stays WHERE bed_id = $1 AND status IN ('planned','active')",
        )
        .bind(bed_id)
        .fetch_one(&mut *tx)
        .await?;

        if holds > 0 {
            close_ownership(&mut tx, row_id, "held").await?;
            report.held += 1;
            report.held_detail.push(format!(
                "{label}: still carries a stay, so it was left in place. Close it when the \
                 patient has gone."
            ));
            continue;
        }

        match source.as_str() {
            "headroom" | "open_space" => {
                // The platform's own rule: a thing with history is not
                // deleted. Retire it and say why the room keeps the row.
                let history: i64 =
                    sqlx::query_scalar("SELECT count(*) FROM stays WHERE bed_id = $1")
                        .bind(bed_id)
                        .fetch_one(&mut *tx)
                        .await?;
                if history == 0 {
                    sqlx::query("DELETE FROM beds WHERE id = $1")
                        .bind(bed_id)
                        .execute(&mut *tx)
                        .await?;
                    close_ownership(&mut tx, row_id, "removed").await?;
                    report.removed += 1;
                } else {
                    sqlx::query("UPDATE beds SET is_active = false WHERE id = $1")
                        .bind(bed_id)
                        .execute(&mut *tx)
                        .await?;
                    close_ownership(&mut tx, row_id, "retired").await?;
                    report.retired += 1;
                }
            }
            "reactivated" => {
                // Back to how this activation found it.
                sqlx::query("UPDATE beds SET is_active = false WHERE id = $1")
                    .bind(bed_id)
                    .execute(&mut *tx)
                    .await?;
                close_ownership(&mut tx, row_id, "restored").await?;
                report.restored += 1;
            }
            // A move and a declared délestage are real events that stand.
            _ => {
                close_ownership(&mut tx, row_id, "left").await?;
                report.left += 1;
            }
        }
    }

    // Now the rooms. Same all-rows count `create_bed` guards with, so the
    // two never disagree about how full a room is.
    let expansions: Vec<(Uuid, String, i16, i16)> = sqlx::query_as(
        "SELECT e.room_id, r.label, e.previous_capacity, e.raised_to
           FROM pb_room_expansions e JOIN rooms r ON r.id = e.room_id
          WHERE e.activation_id = $1 AND e.restored_at IS NULL
          ORDER BY r.label",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;

    for (room_id, room_label, previous, raised) in expansions {
        let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM beds WHERE room_id = $1")
            .bind(room_id)
            .fetch_one(&mut *tx)
            .await?;

        if rows > i64::from(previous) {
            // Lowering capacity below the row count would make the room's
            // own row a lie in the other direction. Leave it wide and say
            // so loudly enough that somebody fixes it.
            report.capacity_blocked.push(format!(
                "{room_label}: still holds {rows} bed row(s) against a previous capacity of \
                 {previous} (it was raised to {raised}). The capacity was left raised. Clear \
                 the extra rows and restore it from the room's own screen."
            ));
            continue;
        }

        sqlx::query("UPDATE rooms SET capacity = $2 WHERE id = $1")
            .bind(room_id)
            .bind(previous)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "UPDATE pb_room_expansions SET restored_at = now(), restored_capacity = $3
              WHERE activation_id = $1 AND room_id = $2",
        )
        .bind(id)
        .bind(room_id)
        .bind(previous)
        .execute(&mut *tx)
        .await?;
        report.capacity_restored += 1;
    }

    sqlx::query(
        "UPDATE pb_activations SET status = 'lifted', lifted_by = $2, lifted_at = now(),
                lift_reason = $3 WHERE id = $1",
    )
    .bind(id)
    .bind(user.id)
    .bind(reason)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;

    state.hub.publish(crate::ws::WsEvent::new(
        crate::modules::topics::BED_CHANGED,
        serde_json::json!({ "plan_blanc": id }),
    ));
    publish(&state, MODULE, "activation.lifted", id);

    crate::audit::record(
        &state.pool,
        Some(&user),
        "planblanc.lifted",
        "plan_blanc",
        Some(id),
        serde_json::json!({
            "reason": reason,
            "removed": report.removed,
            "retired": report.retired,
            "restored": report.restored,
            "left": report.left,
            "held": report.held,
            "held_detail": report.held_detail,
            "capacity_restored": report.capacity_restored,
            "capacity_blocked": report.capacity_blocked,
        }),
    )
    .await;

    Ok(Json(report))
}

/// Mark an ownership row dealt with.
///
/// `closed_at` is when the lift reached the row, not whether it succeeded —
/// `closed_as` carries that. A `held` bed has a closed_at and is still
/// standing, which is the honest shape of "we tried and could not".
async fn close_ownership(
    tx: &mut sqlx::PgConnection,
    row_id: Uuid,
    as_what: &str,
) -> ApiResult<()> {
    sqlx::query("UPDATE pb_opened_beds SET closed_at = now(), closed_as = $2 WHERE id = $1")
        .bind(row_id)
        .bind(as_what)
        .execute(&mut *tx)
        .await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Capacity — the surge as a computed view
// ---------------------------------------------------------------------------

#[derive(Serialize)]
struct UnitCapacity {
    unit_id: Uuid,
    unit_name: String,
    target_free: i16,
    target_take: i16,
    surge_total: i64,
    surge_free: i64,
    surge_occupied: i64,
    surge_unavailable: i64,
    /// Opened by this activation but no longer a live bed (removed or
    /// retired at lift). Listed so a lifted activation still reads as a
    /// record of what happened rather than an empty screen.
    surge_gone: i64,
    unit_beds: i64,
    unit_free: i64,
}

#[derive(Serialize)]
struct CapacityView {
    activation_id: Uuid,
    at: DateTime<Utc>,
    units: Vec<UnitCapacity>,
    total_surge: i64,
    total_surge_free: i64,
    total_unit_beds: i64,
    total_unit_free: i64,
    expansions: Vec<ExpansionView>,
}

#[derive(Serialize, sqlx::FromRow)]
struct ExpansionView {
    room_id: Uuid,
    room_label: String,
    previous_capacity: i16,
    raised_to: i16,
    current_capacity: i16,
    restored: bool,
}

/// The surge in the context of the ward it sits on.
///
/// "Twelve surge beds" means nothing without "in a 30-bed ward". Both sides
/// are shown per unit, and the surge states come from the same derivation the
/// cockpit uses, so the two screens cannot disagree about what free means.
async fn capacity(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<CapacityView>> {
    require_reader(&user)?;
    let exists: Option<Uuid> = sqlx::query_scalar("SELECT id FROM pb_activations WHERE id = $1")
        .bind(id)
        .fetch_optional(&state.pool)
        .await?;
    ApiError::required(exists, "activation")?;

    let snap = Snapshot::load(&state.pool).await?;
    let now = Utc::now();
    let scope = user.module_units(MODULE);

    let opened: Vec<(Option<Uuid>, String, String)> = sqlx::query_as(
        "SELECT o.bed_id, o.bed_label, o.source FROM pb_opened_beds o
          WHERE o.activation_id = $1 ORDER BY o.opened_at",
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await?;

    let targets: Vec<(Uuid, i16, i16)> = sqlx::query_as(
        "SELECT unit_id, free_beds, take_beds FROM pb_unit_targets WHERE activation_id = $1",
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await?;

    let mut units: Vec<UnitCapacity> = Vec::new();
    let mut total_surge = 0i64;
    let mut total_surge_free = 0i64;
    let mut total_unit_beds = 0i64;
    let mut total_unit_free = 0i64;

    let ensure_unit = |unit_id: Uuid, units: &mut Vec<UnitCapacity>| {
        if !units.iter().any(|u| u.unit_id == unit_id) {
            let name = snap
                .units
                .get(&unit_id)
                .map(|u| u.name.clone())
                .unwrap_or_else(|| unit_id.to_string());
            units.push(UnitCapacity {
                unit_id,
                unit_name: name,
                target_free: 0,
                target_take: 0,
                surge_total: 0,
                surge_free: 0,
                surge_occupied: 0,
                surge_unavailable: 0,
                surge_gone: 0,
                unit_beds: 0,
                unit_free: 0,
            });
        }
    };

    for (bed_id, _label, _source) in &opened {
        let Some(bed_id) = bed_id else { continue };
        let Some(bed) = snap.beds.get(bed_id) else {
            continue;
        };
        let Some(room) = snap.rooms.get(&bed.room_id) else {
            continue;
        };
        if let Some(allowed) = &scope {
            if !allowed.contains(&room.unit_id) {
                continue;
            }
        }
        ensure_unit(room.unit_id, &mut units);
        let entry = units
            .iter_mut()
            .find(|u| u.unit_id == room.unit_id)
            .unwrap();
        entry.surge_total += 1;
        total_surge += 1;
        if !bed.is_active {
            entry.surge_gone += 1;
            continue;
        }
        let st = snap.bed_state(*bed_id, now);
        if st.is_assignable() {
            entry.surge_free += 1;
            total_surge_free += 1;
        } else if st == pm_core::BedState::Occupied {
            entry.surge_occupied += 1;
        } else {
            entry.surge_unavailable += 1;
        }
    }

    for (unit_id, free_beds, take_beds) in targets {
        if let Some(allowed) = &scope {
            if !allowed.contains(&unit_id) {
                continue;
            }
        }
        ensure_unit(unit_id, &mut units);
        let entry = units.iter_mut().find(|u| u.unit_id == unit_id).unwrap();
        entry.target_free = free_beds;
        entry.target_take = take_beds;
    }

    // The ward's own numbers, so the surge is a proportion and not a bare
    // count.
    for bed in snap.beds.values() {
        let Some(room) = snap.rooms.get(&bed.room_id) else {
            continue;
        };
        if !bed.is_active {
            continue;
        }
        if let Some(allowed) = &scope {
            if !allowed.contains(&room.unit_id) {
                continue;
            }
        }
        let is_surge = opened
            .iter()
            .any(|(b, _, _)| b.map(|x| x == bed.id).unwrap_or(false));
        if is_surge {
            continue;
        }
        ensure_unit(room.unit_id, &mut units);
        let entry = units
            .iter_mut()
            .find(|u| u.unit_id == room.unit_id)
            .unwrap();
        entry.unit_beds += 1;
        total_unit_beds += 1;
        if snap.bed_state(bed.id, now).is_assignable() {
            entry.unit_free += 1;
            total_unit_free += 1;
        }
    }

    let expansions: Vec<ExpansionView> = sqlx::query_as(
        "SELECT e.room_id, r.label AS room_label, e.previous_capacity, e.raised_to,
                r.capacity AS current_capacity, (e.restored_at IS NOT NULL) AS restored
           FROM pb_room_expansions e JOIN rooms r ON r.id = e.room_id
          WHERE e.activation_id = $1 ORDER BY r.label",
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await?;

    Ok(Json(CapacityView {
        activation_id: id,
        at: now,
        units,
        total_surge,
        total_surge_free,
        total_unit_beds,
        total_unit_free,
        expansions,
    }))
}

// ---------------------------------------------------------------------------
// Opened beds
// ---------------------------------------------------------------------------

#[derive(Serialize, sqlx::FromRow)]
struct OpenedBedView {
    id: Uuid,
    bed_id: Option<Uuid>,
    bed_label: String,
    source: String,
    opened_at: DateTime<Utc>,
    closed_at: Option<DateTime<Utc>>,
    closed_as: Option<String>,
    unit_id: Option<Uuid>,
    unit_name: Option<String>,
    room_label: Option<String>,
    is_active: Option<bool>,
    state: Option<String>,
}

async fn list_opened_beds(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Vec<OpenedBedView>>> {
    require_reader(&user)?;
    let snap = Snapshot::load(&state.pool).await?;
    let now = Utc::now();

    let rows: Vec<OpenedBedView> = sqlx::query_as(
        "SELECT o.id, o.bed_id, o.bed_label, o.source, o.opened_at, o.closed_at, o.closed_as,
                r.unit_id, u.name AS unit_name, r.label AS room_label, b.is_active,
                -- Selected as NULL and filled in below from the same derivation
                -- the cockpit uses. `FromRow` needs the column to exist even
                -- though the query cannot compute it.
                NULL::text AS state
           FROM pb_opened_beds o
           LEFT JOIN beds b ON b.id = o.bed_id
           LEFT JOIN rooms r ON r.id = b.room_id
           LEFT JOIN units u ON u.id = r.unit_id
          WHERE o.activation_id = $1
          ORDER BY u.name NULLS LAST, r.label NULLS LAST, o.bed_label",
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await?;

    let out = rows
        .into_iter()
        .map(|mut r| {
            if let Some(bed_id) = r.bed_id {
                r.state = Some(snap.bed_state(bed_id, now).token().to_string());
            }
            r
        })
        .collect();

    Ok(Json(out))
}

/// Close one surge bed by hand.
///
/// The lift does this for the whole activation; this is for the bed that was
/// `held` and whose patient has since gone, which is the case where somebody
/// has to act after the crisis is over.
async fn close_bed(
    State(state): State<AppState>,
    user: AuthUser,
    Path((id, bed_id)): Path<(Uuid, Uuid)>,
) -> ApiResult<Json<serde_json::Value>> {
    require_manager(&user)?;

    let row: Option<(Uuid, String, String)> = sqlx::query_as(
        "SELECT o.id, o.bed_label, o.source FROM pb_opened_beds o
          WHERE o.activation_id = $1 AND o.bed_id = $2",
    )
    .bind(id)
    .bind(bed_id)
    .fetch_optional(&state.pool)
    .await?;
    let Some((row_id, label, source)) = row else {
        return Err(ApiError::NotFound(
            "that bed was not opened by this activation".into(),
        ));
    };

    let holds: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM stays WHERE bed_id = $1 AND status IN ('planned','active')",
    )
    .bind(bed_id)
    .fetch_one(&state.pool)
    .await?;
    if holds > 0 {
        return Err(ApiError::Blocked(
            "bed_in_use",
            format!("{label} still carries a stay; it cannot be closed"),
        ));
    }

    let mut tx = state.pool.begin().await?;
    let closed_as = match source.as_str() {
        "headroom" | "open_space" => {
            let history: i64 = sqlx::query_scalar("SELECT count(*) FROM stays WHERE bed_id = $1")
                .bind(bed_id)
                .fetch_one(&mut *tx)
                .await?;
            if history == 0 {
                sqlx::query("DELETE FROM beds WHERE id = $1")
                    .bind(bed_id)
                    .execute(&mut *tx)
                    .await?;
                "removed"
            } else {
                sqlx::query("UPDATE beds SET is_active = false WHERE id = $1")
                    .bind(bed_id)
                    .execute(&mut *tx)
                    .await?;
                "retired"
            }
        }
        _ => {
            sqlx::query("UPDATE beds SET is_active = false WHERE id = $1")
                .bind(bed_id)
                .execute(&mut *tx)
                .await?;
            "restored"
        }
    };
    close_ownership(&mut tx, row_id, closed_as).await?;
    tx.commit().await?;

    state.hub.publish(crate::ws::WsEvent::new(
        crate::modules::topics::BED_CHANGED,
        serde_json::json!({ "plan_blanc": id }),
    ));
    crate::audit::record(
        &state.pool,
        Some(&user),
        "planblanc.bed.closed",
        "plan_blanc",
        Some(bed_id),
        serde_json::json!({ "activation": id, "closed_as": closed_as }),
    )
    .await;

    Ok(Json(
        serde_json::json!({ "ok": true, "closed_as": closed_as }),
    ))
}

// ---------------------------------------------------------------------------
// Délestage — per-unit targets
// ---------------------------------------------------------------------------

#[derive(Serialize, sqlx::FromRow)]
struct TargetView {
    id: Uuid,
    unit_id: Uuid,
    unit_name: String,
    free_beds: i16,
    take_beds: i16,
    declared_by_name: Option<String>,
    declared_at: DateTime<Utc>,
    note: Option<String>,
}

#[derive(Deserialize)]
pub struct TargetBody {
    pub unit_id: Uuid,
    #[serde(default)]
    pub free_beds: i16,
    #[serde(default)]
    pub take_beds: i16,
    #[serde(default)]
    pub note: Option<String>,
}

async fn list_targets(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Vec<TargetView>>> {
    require_reader(&user)?;
    let rows: Vec<TargetView> = sqlx::query_as(
        "SELECT t.id, t.unit_id, u.name AS unit_name, t.free_beds, t.take_beds,
                us.display_name AS declared_by_name, t.declared_at, t.note
           FROM pb_unit_targets t
           JOIN units u ON u.id = t.unit_id
           LEFT JOIN users us ON us.id = t.declared_by
          WHERE t.activation_id = $1 ORDER BY u.sort_order",
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(rows))
}

/// Declare what a unit undertakes for the crisis.
///
/// A target is a promise, not a state, and it is never reconciled against
/// actual discharges. A number that silently becomes true or false depending
/// on someone else's timing is a number nobody can act on, so the ward's
/// declaration stands until the ward changes it.
async fn set_target(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<TargetBody>,
) -> ApiResult<Json<TargetView>> {
    require_manager(&user)?;
    ApiError::ensure(
        body.free_beds >= 0 && body.take_beds >= 0,
        ApiError::BadRequest,
        "bed counts cannot be negative",
    )?;
    ApiError::ensure(
        user.can_access_unit_in(MODULE, body.unit_id),
        ApiError::Forbidden,
        "that unit is outside your assignment",
    )?;

    let tid: Uuid = sqlx::query_scalar(
        "INSERT INTO pb_unit_targets (id, activation_id, unit_id, free_beds, take_beds, declared_by, note)
         VALUES ($1,$2,$3,$4,$5,$6,$7)
         ON CONFLICT (activation_id, unit_id)
         DO UPDATE SET free_beds = EXCLUDED.free_beds, take_beds = EXCLUDED.take_beds,
                      declared_by = EXCLUDED.declared_by, note = EXCLUDED.note
         RETURNING id",
    )
    .bind(Uuid::now_v7())
    .bind(id)
    .bind(body.unit_id)
    .bind(body.free_beds)
    .bind(body.take_beds)
    .bind(user.id)
    .bind(body.note.clone())
    .fetch_one(&state.pool)
    .await?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "planblanc.target.declared",
        "plan_blanc",
        Some(tid),
        serde_json::json!({
            "activation": id, "unit": body.unit_id,
            "free_beds": body.free_beds, "take_beds": body.take_beds,
        }),
    )
    .await;
    publish(&state, MODULE, "target.changed", tid);

    let row: TargetView = sqlx::query_as(
        "SELECT t.id, t.unit_id, u.name AS unit_name, t.free_beds, t.take_beds,
                us.display_name AS declared_by_name, t.declared_at, t.note
           FROM pb_unit_targets t
           JOIN units u ON u.id = t.unit_id
           LEFT JOIN users us ON us.id = t.declared_by
          WHERE t.id = $1",
    )
    .bind(tid)
    .fetch_one(&state.pool)
    .await?;

    Ok(Json(row))
}

// ---------------------------------------------------------------------------
// Rappels — nominative recall
// ---------------------------------------------------------------------------

/// The recall read shape, written out at each call site rather than composed.
///
/// sqlx 0.9 refuses a non-literal statement, and that is the right call here:
/// a shared `SELECT` fragment assembled with `format!` is the shape that turns
/// a future edit into an injection question. Three copies of a literal is a
/// worse-looking file and a better one to audit.
#[derive(Serialize, sqlx::FromRow)]
struct RecallView {
    id: Uuid,
    full_name: String,
    role_label: String,
    contact: Option<String>,
    status: String,
    expected_at: Option<DateTime<Utc>>,
    acknowledged_at: Option<DateTime<Utc>>,
    note: Option<String>,
    called_by_name: Option<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

#[derive(Deserialize)]
pub struct RecallBody {
    pub full_name: String,
    /// Free text ("IDE de bloc"), deliberately not a post in an
    /// establishment plan.
    #[serde(default)]
    pub role_label: String,
    #[serde(default)]
    pub contact: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Deserialize)]
pub struct RecallPatch {
    #[serde(default)]
    pub full_name: Option<String>,
    #[serde(default)]
    pub role_label: Option<Option<String>>,
    #[serde(default)]
    pub contact: Option<Option<String>>,
    #[serde(default)]
    pub status: Option<String>,
    /// Heure prévue de présence. What the caller was told, not a shift
    /// assignment — the line between "who is coming and when" and a roster.
    #[serde(default)]
    pub expected_at: Option<Option<String>>,
    #[serde(default)]
    pub note: Option<Option<String>>,
}

async fn list_recalls(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Vec<RecallView>>> {
    require_reader(&user)?;
    // Written out rather than composed from a shared fragment: sqlx 0.9
    // refuses a non-literal statement, and it is right to. A `format!`-built
    // SELECT is the shape that turns a future edit into an injection
    // question. Three copies of a literal is worse to look at and better to
    // audit.
    let rows: Vec<RecallView> = sqlx::query_as(
        "SELECT r.id, r.full_name, r.role_label, r.contact, r.status, r.expected_at,
                r.acknowledged_at, r.note, us.display_name AS called_by_name,
                r.created_at, r.updated_at
           FROM pb_recalls r
           LEFT JOIN users us ON us.id = r.called_by
          WHERE r.activation_id = $1
          ORDER BY CASE r.status WHEN 'to_call' THEN 0 WHEN 'called' THEN 1 ELSE 2 END, r.full_name",
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(rows))
}

async fn add_recall(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<RecallBody>,
) -> ApiResult<Json<RecallView>> {
    // Anyone inside the module can work the phone list. Making this a manager
    // action would put a queue behind one person at exactly the moment the
    // queue needs to move.
    require_reader(&user)?;
    let name = body.full_name.trim();
    ApiError::ensure(
        !name.is_empty(),
        ApiError::BadRequest,
        "a recall needs a name",
    )?;

    let rid: Uuid = sqlx::query_scalar(
        "INSERT INTO pb_recalls (id, activation_id, full_name, role_label, contact, note, called_by)
         VALUES ($1,$2,$3,$4,$5,$6,$7) RETURNING id",
    )
    .bind(Uuid::now_v7())
    .bind(id)
    .bind(name)
    .bind(body.role_label.trim())
    .bind(body.contact.clone())
    .bind(body.note.clone())
    .bind(user.id)
    .fetch_one(&state.pool)
    .await?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "planblanc.recall.created",
        "plan_blanc",
        Some(rid),
        serde_json::json!({ "activation": id, "name": name }),
    )
    .await;
    publish(&state, MODULE, "recall.changed", rid);

    let row: RecallView = sqlx::query_as(
        "SELECT r.id, r.full_name, r.role_label, r.contact, r.status, r.expected_at,
                r.acknowledged_at, r.note, us.display_name AS called_by_name,
                r.created_at, r.updated_at
           FROM pb_recalls r
           LEFT JOIN users us ON us.id = r.called_by
          WHERE r.id = $1",
    )
    .bind(rid)
    .fetch_one(&state.pool)
    .await?;
    Ok(Json(row))
}

async fn update_recall(
    State(state): State<AppState>,
    user: AuthUser,
    Path((id, recall_id)): Path<(Uuid, Uuid)>,
    Json(body): Json<RecallPatch>,
) -> ApiResult<Json<RecallView>> {
    require_reader(&user)?;

    let exists: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM pb_recalls WHERE id = $1 AND activation_id = $2")
            .bind(recall_id)
            .bind(id)
            .fetch_optional(&state.pool)
            .await?;
    ApiError::required(exists, "recall")?;

    if let Some(name) = &body.full_name {
        ApiError::ensure(
            !name.trim().is_empty(),
            ApiError::BadRequest,
            "a recall needs a name",
        )?;
        sqlx::query("UPDATE pb_recalls SET full_name = $2 WHERE id = $1")
            .bind(recall_id)
            .bind(name.trim())
            .execute(&state.pool)
            .await?;
    }
    if let Some(role) = &body.role_label {
        sqlx::query("UPDATE pb_recalls SET role_label = $2 WHERE id = $1")
            .bind(recall_id)
            .bind(role.clone().unwrap_or_default())
            .execute(&state.pool)
            .await?;
    }
    if let Some(contact) = &body.contact {
        // `body.contact` is `Option<Option<String>>`: absent keeps, null
        // clears. The pattern match has already peeled the outer layer, so
        // what binds is the inner `Option<String>` — null arrives here as
        // `None` and lands on the column as NULL.
        sqlx::query("UPDATE pb_recalls SET contact = $2 WHERE id = $1")
            .bind(recall_id)
            .bind(contact.clone())
            .execute(&state.pool)
            .await?;
    }
    if let Some(note) = &body.note {
        sqlx::query("UPDATE pb_recalls SET note = $2 WHERE id = $1")
            .bind(recall_id)
            .bind(note.clone())
            .execute(&state.pool)
            .await?;
    }
    if let Some(raw) = &body.expected_at {
        let ts = match raw {
            Some(s) => Some(parse_ts(s)?),
            None => None,
        };
        sqlx::query("UPDATE pb_recalls SET expected_at = $2 WHERE id = $1")
            .bind(recall_id)
            .bind(ts)
            .execute(&state.pool)
            .await?;
    }
    if let Some(status) = &body.status {
        ApiError::ensure(
            RECALL_STATUSES.contains(&status.as_str()),
            ApiError::BadRequest,
            format!("status must be one of {}", RECALL_STATUSES.join(", ")),
        )?;
        // Acknowledging stamps itself. A recall whose acknowledgement time has
        // to be typed is a recall nobody fills in correctly.
        if status == "acknowledged" {
            sqlx::query(
                "UPDATE pb_recalls SET status = $2, acknowledged_at = now(), called_by = $3 WHERE id = $1",
            )
            .bind(recall_id)
            .bind(status)
            .bind(user.id)
            .execute(&state.pool)
            .await?;
        } else {
            sqlx::query("UPDATE pb_recalls SET status = $2, acknowledged_at = NULL WHERE id = $1")
                .bind(recall_id)
                .bind(status)
                .execute(&state.pool)
                .await?;
        }
    }
    sqlx::query("UPDATE pb_recalls SET updated_at = now() WHERE id = $1")
        .bind(recall_id)
        .execute(&state.pool)
        .await?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "planblanc.recall.updated",
        "plan_blanc",
        Some(recall_id),
        serde_json::json!({ "activation": id, "status": body.status }),
    )
    .await;
    publish(&state, MODULE, "recall.changed", recall_id);

    let row: RecallView = sqlx::query_as(
        "SELECT r.id, r.full_name, r.role_label, r.contact, r.status, r.expected_at,
                r.acknowledged_at, r.note, us.display_name AS called_by_name,
                r.created_at, r.updated_at
           FROM pb_recalls r
           LEFT JOIN users us ON us.id = r.called_by
          WHERE r.id = $1",
    )
    .bind(recall_id)
    .fetch_one(&state.pool)
    .await?;
    Ok(Json(row))
}

// ---------------------------------------------------------------------------
// Delegations
// ---------------------------------------------------------------------------

#[derive(Serialize, sqlx::FromRow)]
struct DelegationView {
    id: Uuid,
    from_name: Option<String>,
    to_name: String,
    scope: String,
    since: DateTime<Utc>,
    until_at: Option<DateTime<Utc>>,
    note: Option<String>,
}

#[derive(Deserialize)]
pub struct DelegationBody {
    pub to_name: String,
    /// What they now hold — "direction du plan", "aile Est". Free text: a
    /// fixed scope list would not survive contact with a real building.
    pub scope: String,
    #[serde(default)]
    pub until_at: Option<String>,
    #[serde(default)]
    pub to_user: Option<Uuid>,
    #[serde(default)]
    pub note: Option<String>,
}

async fn list_delegations(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Vec<DelegationView>>> {
    require_reader(&user)?;
    let rows: Vec<DelegationView> = sqlx::query_as(
        "SELECT d.id, fu.display_name AS from_name, d.to_name, d.scope, d.since, d.until_at, d.note
           FROM pb_delegations d
           LEFT JOIN users fu ON fu.id = d.from_user
          WHERE d.activation_id = $1 ORDER BY d.since",
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(rows))
}

async fn add_delegation(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<DelegationBody>,
) -> ApiResult<Json<DelegationView>> {
    require_manager(&user)?;
    let to_name = body.to_name.trim();
    let scope = body.scope.trim();
    ApiError::ensure(
        !to_name.is_empty() && !scope.is_empty(),
        ApiError::BadRequest,
        "a delegation needs who it goes to and what it hands over",
    )?;
    let until = body.until_at.as_deref().map(parse_ts).transpose()?;

    let did: Uuid = sqlx::query_scalar(
        "INSERT INTO pb_delegations (id, activation_id, from_user, to_user, to_name, scope, until_at, note)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8) RETURNING id",
    )
    .bind(Uuid::now_v7())
    .bind(id)
    .bind(user.id)
    .bind(body.to_user)
    .bind(to_name)
    .bind(scope)
    .bind(until)
    .bind(body.note.clone())
    .fetch_one(&state.pool)
    .await?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "planblanc.delegated",
        "plan_blanc",
        Some(did),
        serde_json::json!({ "activation": id, "to": to_name, "scope": scope }),
    )
    .await;
    publish(&state, MODULE, "delegation.changed", did);

    let row: DelegationView = sqlx::query_as(
        "SELECT d.id, fu.display_name AS from_name, d.to_name, d.scope, d.since, d.until_at, d.note
           FROM pb_delegations d LEFT JOIN users fu ON fu.id = d.from_user WHERE d.id = $1",
    )
    .bind(did)
    .fetch_one(&state.pool)
    .await?;
    Ok(Json(row))
}

// ---------------------------------------------------------------------------
// Journal
// ---------------------------------------------------------------------------

#[derive(Serialize, sqlx::FromRow)]
struct JournalEntry {
    id: Uuid,
    entry_at: DateTime<Utc>,
    written_by_name: Option<String>,
    text: String,
}

async fn list_journal(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Query(q): Query<JournalQuery>,
) -> ApiResult<Json<Vec<JournalEntry>>> {
    require_reader(&user)?;
    let limit = q.limit.unwrap_or(200).clamp(1, 1000);
    let rows: Vec<JournalEntry> = sqlx::query_as(
        "SELECT j.id, j.entry_at, us.display_name AS written_by_name, j.text
           FROM pb_journal j LEFT JOIN users us ON us.id = j.written_by
          WHERE j.activation_id = $1 ORDER BY j.entry_at DESC LIMIT $2",
    )
    .bind(id)
    .bind(limit)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(rows))
}

#[derive(Deserialize)]
pub struct JournalQuery {
    pub limit: Option<i64>,
}

#[derive(Deserialize)]
pub struct JournalBody {
    pub text: String,
}

/// Write to the crisis log.
///
/// Narrative only, and that is a hard rule rather than a style preference:
/// every state fact about the surge derives from the activation, bed and
/// target tables. A log that also carried state would be a second source of
/// truth about the crisis, and the two would drift the moment anyone edited
/// either.
async fn add_journal(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<JournalBody>,
) -> ApiResult<Json<JournalEntry>> {
    require_reader(&user)?;
    let text = body.text.trim();
    ApiError::ensure(
        !text.is_empty(),
        ApiError::BadRequest,
        "an empty log entry helps nobody",
    )?;

    let jid: Uuid = sqlx::query_scalar(
        "INSERT INTO pb_journal (id, activation_id, written_by, text) VALUES ($1,$2,$3,$4) RETURNING id",
    )
    .bind(Uuid::now_v7())
    .bind(id)
    .bind(user.id)
    .bind(text)
    .fetch_one(&state.pool)
    .await?;

    publish(&state, MODULE, "journal.written", jid);

    let row: JournalEntry = sqlx::query_as(
        "SELECT j.id, j.entry_at, us.display_name AS written_by_name, j.text
           FROM pb_journal j LEFT JOIN users us ON us.id = j.written_by WHERE j.id = $1",
    )
    .bind(jid)
    .fetch_one(&state.pool)
    .await?;
    Ok(Json(row))
}
