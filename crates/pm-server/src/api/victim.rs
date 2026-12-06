//! The Plan Blanc victim chain: triage → placement → the two approval gates.
//!
//! This is the human half of the surge. `plan_blanc.rs` stands the plan up —
//! beds, targets, recalls; the scaffolding. This file is what happens to a
//! person who is carried in: they are triaged at a crisis unit, routed by the
//! destination rule to a real place of care, and — if that routing was off-rule
//! — flagged so the Supervision cell can sign it off before the crisis closes.
//! After the crisis, the Recoupement cell gives them their name back.
//!
//! Three rules shape everything here:
//!
//! 1. **Care comes first.** An off-rule victim is placed immediately and
//!    flagged (`approval_state = 'pending'`), never blocked waiting for an
//!    approver. The gate guarantees the deviation is *seen*, not that it is
//!    *prevented*.
//! 2. **The stay is the stay.** A stationnaire victim goes through the same
//!    `stays` rows and the same double-booking exclusion as any admission.
//!    We add `bcp` and `activation_id` so the crisis can find its own stays
//!    later; we do not fork a second occupancy model.
//! 3. **Four eyes, in the database.** The requester and the approver cannot
//!    be the same user — a CHECK constraint, not just a handler check, so a
//!    future refactor cannot quietly drop it.

use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use pm_core::model::TimeRange;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::loader::Snapshot;
use crate::state::AppState;

const MODULE: &str = "plan-blanc";
const SUPERVISION_ROLE: &str = "supervision_approver";
const RECOUPEMENT_ROLE: &str = "recoupement_officer";

const SEVERITIES: [&str; 4] = ["critical", "urgent", "standard", "minor"];

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/victim-directory", get(victim_directory))
        .route("/{id}/triage", get(list_triage).post(triage))
        .route("/{id}/supervision", get(list_supervision))
        .route("/{id}/supervision/{rid}/approve", post(approve_supervision))
        .route("/{id}/supervision/{rid}/refuse", post(refuse_supervision))
        .route(
            "/{id}/corrections",
            get(list_corrections).post(propose_correction),
        )
        .route("/{id}/corrections/{cid}/approve", post(approve_correction))
        .route("/{id}/corrections/{cid}/refuse", post(refuse_correction))
        .route("/{id}/reconciliation", get(reconciliation))
}

// ---------------------------------------------------------------------------
// The triage screen's directory
// ---------------------------------------------------------------------------

/// Everything the triage screen needs to draw its pickers, in one round trip.
///
/// The crisis units are the units that actually have a destination rule — a
/// unit without a rule is not a triage post, it is just a room — so the
/// dropdown shows only places a victim can meaningfully be triaged at, with
/// the rule's default target visible so the nurse sees where the map sends
/// them before they type. The PB pool is the printed bracelet list: the codes
/// exist before the crisis, and the app mirrors that rather than minting them.
#[derive(Serialize)]
struct VictimDirectory {
    crisis_units: Vec<CrisisUnitView>,
    pb_pool: Vec<PbPoolEntry>,
}

#[derive(Serialize, sqlx::FromRow)]
struct CrisisUnitView {
    unit_id: Uuid,
    code: String,
    name: String,
    admission_kind: String,
    target_unit_id: Option<Uuid>,
    target_unit_code: Option<String>,
    target_unit_name: Option<String>,
}

#[derive(Serialize, sqlx::FromRow)]
struct PbPoolEntry {
    patient_id: Uuid,
    pb_code: String,
}

async fn victim_directory(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<VictimDirectory>> {
    crate::modules::require(&user, MODULE)?;
    let crisis_units = sqlx::query_as::<_, CrisisUnitView>(
        "SELECT cu.id AS unit_id, cu.code, cu.name, r.admission_kind, \
                tu.id AS target_unit_id, tu.code AS target_unit_code, tu.name AS target_unit_name \
           FROM pb_destination_rules r \
           JOIN units cu ON cu.id = r.crisis_unit_id \
           LEFT JOIN units tu ON tu.id = r.target_unit_id \
          WHERE r.is_active \
          ORDER BY cu.code",
    )
    .fetch_all(&state.pool)
    .await?;

    let pb_pool = sqlx::query_as::<_, PbPoolEntry>(
        "SELECT id AS patient_id, pb_code FROM patients \
          WHERE identity_status = 'pb' AND pb_code IS NOT NULL ORDER BY pb_code",
    )
    .fetch_all(&state.pool)
    .await?;

    Ok(Json(VictimDirectory {
        crisis_units,
        pb_pool,
    }))
}

// ---------------------------------------------------------------------------
// Gates
// ---------------------------------------------------------------------------

/// Anyone inside the module may triage and place — the nurse who finds the
/// victim is not a crisis manager. The gate is the module plus the unit.
fn require_member(user: &AuthUser, unit_id: Uuid) -> ApiResult<()> {
    crate::modules::require(user, MODULE)?;
    ApiError::ensure(
        user.can_access_unit_in(MODULE, unit_id),
        ApiError::Forbidden,
        "that unit is outside your plan-blanc assignment",
    )
}

/// The gate that clears off-rule placements during the crisis.
fn require_supervision(user: &AuthUser) -> ApiResult<()> {
    crate::modules::require(user, MODULE)?;
    if user.is_admin() {
        return Ok(());
    }
    let role = user.module_role(MODULE).unwrap_or_default();
    ApiError::ensure(
        role == SUPERVISION_ROLE,
        ApiError::Forbidden,
        format!(
            "this needs the `{SUPERVISION_ROLE}` role; your role in the plan blanc module is `{role}`"
        ),
    )
}

/// The gate that restores a victim's identity after the crisis.
fn require_recoupement(user: &AuthUser) -> ApiResult<()> {
    crate::modules::require(user, MODULE)?;
    if user.is_admin() {
        return Ok(());
    }
    let role = user.module_role(MODULE).unwrap_or_default();
    ApiError::ensure(
        role == RECOUPEMENT_ROLE,
        ApiError::Forbidden,
        format!(
            "this needs the `{RECOUPEMENT_ROLE}` role; your role in the plan blanc module is `{role}`"
        ),
    )
}

/// The activation must exist and be the live one. A triage written against a
/// lifted crisis is a record with no surge to belong to.
async fn active_activation(pool: &sqlx::PgPool, id: Uuid) -> ApiResult<()> {
    let status: Option<String> =
        sqlx::query_scalar("SELECT status FROM pb_activations WHERE id = $1")
            .bind(id)
            .fetch_optional(pool)
            .await?;
    match status.as_deref() {
        Some("active") => Ok(()),
        Some(other) => Err(ApiError::Conflict(format!(
            "this activation is `{other}`, not active; the victim chain only runs during a live crisis"
        ))),
        None => Err(ApiError::NotFound("activation not found".into())),
    }
}

// ---------------------------------------------------------------------------
// Bed finding
// ---------------------------------------------------------------------------

/// The first free bed in a unit, lowest label first.
///
/// Deliberately simple: a crisis is not the moment to run the full grade and
/// compatibility engine. We honour the two things that must never break — the
/// bed is active, and nothing else occupies it over the window — and leave the
/// richer judgement to the caller, who can pass an explicit `bed_id` if they
/// care where the victim lands. The database's exclusion constraint is still
/// the final word; this only picks a candidate.
fn find_free_bed(snap: &Snapshot, unit_id: Uuid, window: &TimeRange) -> Option<Uuid> {
    let mut candidates: Vec<(String, Uuid)> = snap
        .beds
        .values()
        .filter(|bed| bed.is_active)
        .filter(|bed| {
            snap.rooms
                .get(&bed.room_id)
                .map(|r| r.unit_id == unit_id && r.is_active)
                .unwrap_or(false)
        })
        .filter(|bed| {
            let taken = snap.stays.iter().any(|s| {
                s.bed_id == bed.id && s.status.occupies() && s.occupancy().overlaps(window)
            });
            let blocked = snap
                .blocks_on_bed(bed.id)
                .iter()
                .any(|b| b.range().overlaps(window));
            !taken && !blocked
        })
        .map(|bed| (bed.label.clone(), bed.id))
        .collect();
    candidates.sort();
    candidates.first().map(|(_, id)| *id)
}

// ---------------------------------------------------------------------------
// Triage
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct TriageBody {
    pub patient_id: Uuid,
    pub crisis_unit_id: Uuid,
    pub severity: String,
    pub note: Option<String>,
    /// Place somewhere other than the rule's target. Any use is a deviation and
    /// raises a Supervision request; it is how a human overrides the map.
    pub override_unit_id: Option<Uuid>,
    /// For a stationnaire placement, a specific bed. Otherwise one is picked.
    pub bed_id: Option<Uuid>,
    pub planned_start: Option<String>,
    pub planned_end: Option<String>,
}

#[derive(Serialize)]
struct TriageResult {
    triage_id: Uuid,
    status: String,
    admission_kind: Option<String>,
    approval_state: String,
    placed_unit_id: Option<Uuid>,
    placed_unit_label: Option<String>,
    stay_id: Option<Uuid>,
    consultation_id: Option<Uuid>,
    supervision_request_id: Option<Uuid>,
}

/// Record a triage and place the victim, in one transaction.
///
/// The destination rule for the crisis unit is read and *copied* into the
/// triage row. The copy is the point: the admin may retune the map at 15:00
/// and the 14:00 triage must still report the truth of 14:00.
async fn triage(
    State(state): State<AppState>,
    user: AuthUser,
    Path(activation_id): Path<Uuid>,
    Json(body): Json<TriageBody>,
) -> ApiResult<Json<TriageResult>> {
    active_activation(&state.pool, activation_id).await?;
    require_member(&user, body.crisis_unit_id)?;
    if !SEVERITIES.contains(&body.severity.as_str()) {
        return Err(ApiError::BadRequest(format!(
            "severity must be one of {}",
            SEVERITIES.join(", ")
        )));
    }

    let snap = Snapshot::load(&state.pool).await?;
    let patient = ApiError::required(snap.patients.get(&body.patient_id), "patient")?;
    let crisis_unit = ApiError::required(snap.units.get(&body.crisis_unit_id), "crisis unit")?;

    // The rule, if one exists and is active.
    let rule: Option<(String, Option<Uuid>)> = sqlx::query_as(
        "SELECT admission_kind, target_unit_id FROM pb_destination_rules
          WHERE crisis_unit_id = $1 AND is_active",
    )
    .bind(body.crisis_unit_id)
    .fetch_optional(&state.pool)
    .await?;

    let start = body
        .planned_start
        .as_deref()
        .map(crate::api::parse_time)
        .transpose()?
        .unwrap_or_else(Utc::now);
    let end = body
        .planned_end
        .as_deref()
        .map(crate::api::parse_time)
        .transpose()?;
    if let Some(e) = &end {
        if *e <= start {
            return Err(ApiError::BadRequest(
                "planned_end must be after planned_start".into(),
            ));
        }
    }
    let window = TimeRange::new(start, end);

    // Decide the routing. `deviation` is true when the placement does not
    // follow an active rule — an override, or no rule at all.
    let (admission_kind, target_unit_id, deviation) = match (&rule, body.override_unit_id) {
        (Some((kind, target)), None) => (kind.clone(), *target, false),
        (Some((kind, target)), Some(ovr)) => {
            if Some(ovr) == *target {
                (kind.clone(), *target, false)
            } else {
                (kind.clone(), Some(ovr), true)
            }
        }
        (None, Some(ovr)) => ("stationnaire".to_string(), Some(ovr), true),
        (None, None) => {
            return Err(ApiError::BadRequest(format!(
                "no active destination rule for crisis unit {} and no override given; \
                 pass override_unit_id to place off-rule",
                crisis_unit.code
            )))
        }
    };

    let mut tx = state.pool.begin().await?;
    let triage_id = Uuid::now_v7();

    // 'none' is a decision, not an absence: the victim is counted and traced,
    // but nothing is placed.
    if admission_kind == "none" {
        sqlx::query(
            "INSERT INTO pb_triage_records
                (id, activation_id, patient_id, crisis_unit_id, severity, status,
                 admission_kind, target_unit_id, target_unit_label, approval_state,
                 recorded_by, note)
             VALUES ($1,$2,$3,$4,$5,'not_taken','none',NULL,NULL,'routed',$6,$7)",
        )
        .bind(triage_id)
        .bind(activation_id)
        .bind(body.patient_id)
        .bind(body.crisis_unit_id)
        .bind(&body.severity)
        .bind(user.id)
        .bind(body.note.clone())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        crate::audit::record(
            &state.pool,
            Some(&user),
            "pb.triage.not_taken",
            "pb_triage",
            Some(triage_id),
            serde_json::json!({ "patient": patient.last_name.clone(), "crisis_unit": crisis_unit.code }),
        )
        .await;
        return Ok(Json(TriageResult {
            triage_id,
            status: "not_taken".into(),
            admission_kind: Some("none".into()),
            approval_state: "routed".into(),
            placed_unit_id: None,
            placed_unit_label: None,
            stay_id: None,
            consultation_id: None,
            supervision_request_id: None,
        }));
    }

    let target_unit_id = target_unit_id.ok_or_else(|| {
        ApiError::BadRequest("destination rule has no target unit for a placement".into())
    })?;
    let target_unit = ApiError::required(snap.units.get(&target_unit_id), "target unit")?;

    // The triage row goes in first: the consultation and the supervision
    // request both point at it, so it has to exist before they do.
    let approval_state = if deviation { "pending" } else { "routed" };
    sqlx::query(
        "INSERT INTO pb_triage_records
            (id, activation_id, patient_id, crisis_unit_id, severity, status,
             admission_kind, target_unit_id, target_unit_label, approval_state,
             recorded_by, note)
         VALUES ($1,$2,$3,$4,$5,'activated',$6,$7,$8,$9,$10,$11)",
    )
    .bind(triage_id)
    .bind(activation_id)
    .bind(body.patient_id)
    .bind(body.crisis_unit_id)
    .bind(&body.severity)
    .bind(&admission_kind)
    .bind(target_unit_id)
    .bind(target_unit.name.clone())
    .bind(approval_state)
    .bind(user.id)
    .bind(body.note.clone())
    .execute(&mut *tx)
    .await?;

    let mut stay_id = None;
    let mut consultation_id = None;
    let mut supervision_request_id = None;

    if admission_kind == "ambulatoire" {
        let cid = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO pb_consultations
                (id, activation_id, triage_id, patient_id, unit_id, status, opened_by)
             VALUES ($1,$2,$3,$4,$5,'open',$6)",
        )
        .bind(cid)
        .bind(activation_id)
        .bind(triage_id)
        .bind(body.patient_id)
        .bind(target_unit_id)
        .bind(user.id)
        .execute(&mut *tx)
        .await?;
        consultation_id = Some(cid);
    } else {
        // stationnaire: land a real stay in the target unit.
        let bed_id = match body.bed_id {
            Some(b) => {
                let bed = ApiError::required(snap.beds.get(&b), "bed")?;
                let room = ApiError::required(snap.rooms.get(&bed.room_id), "room")?;
                if room.unit_id != target_unit_id {
                    return Err(ApiError::BadRequest(
                        "the chosen bed is not in the destination unit".into(),
                    ));
                }
                b
            }
            None => find_free_bed(&snap, target_unit_id, &window).ok_or_else(|| {
                ApiError::Conflict(format!(
                    "no free bed in {} for this victim; open surge beds there or pass a bed_id",
                    target_unit.name
                ))
            })?,
        };
        let bed = ApiError::required(snap.beds.get(&bed_id), "bed")?;
        let room = ApiError::required(snap.rooms.get(&bed.room_id), "room")?;
        let grade = snap.grade_of_bed(bed_id);
        let band = snap.band_of_patient(patient, start).map(|b| b.code.clone());
        let sid = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO stays (id, patient_id, unit_id, room_id, bed_id, specialty_id, status,
                              planned_start, planned_end, actual_start,
                              is_overflow, grade_required, grade_at_admission,
                              age_band_code_at_admission, move_count, version, bcp, activation_id)
             VALUES ($1,$2,$3,$4,$5,$6,'active',$7,$8,$9,$10,1,$11,$12,0,1,true,$13)",
        )
        .bind(sid)
        .bind(patient.id)
        .bind(target_unit_id)
        .bind(room.id)
        .bind(bed_id)
        .bind(patient.specialty_id)
        .bind(start)
        .bind(end)
        .bind(Utc::now())
        .bind(
            patient
                .specialty_id
                .map_or(false, |s| !target_unit.is_primary_specialty(s)),
        )
        .bind(grade as i16)
        .bind(band)
        .bind(activation_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| match &e {
            sqlx::Error::Database(db) if db.message().contains("no_double_booking") => {
                ApiError::Conflict("that bed was just taken; retry to pick another".into())
            }
            other => ApiError::Internal(other.to_string()),
        })?;
        stay_id = Some(sid);
    }

    // A deviation raises the Supervision post-it. The victim is already placed;
    // this is the promise that a different human will look before the crisis
    // closes.
    if deviation {
        let rid = Uuid::now_v7();
        let reason = match &rule {
            Some(_) => format!(
                "placed in {} instead of the rule target for crisis unit {}",
                target_unit.name, crisis_unit.code
            ),
            None => format!(
                "no destination rule for crisis unit {}; placed in {} by override",
                crisis_unit.code, target_unit.name
            ),
        };
        sqlx::query(
            "INSERT INTO pb_supervision_requests
                (id, activation_id, triage_id, patient_id, kind, unit_id, reason, status, requested_by)
             VALUES ($1,$2,$3,$4,'placement',$5,$6,'pending',$7)",
        )
        .bind(rid)
        .bind(activation_id)
        .bind(triage_id)
        .bind(body.patient_id)
        .bind(target_unit_id)
        .bind(&reason)
        .bind(user.id)
        .execute(&mut *tx)
        .await?;
        supervision_request_id = Some(rid);
    }

    tx.commit().await?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "pb.triage.placed",
        "pb_triage",
        Some(triage_id),
        serde_json::json!({
            "patient": patient.last_name.clone(),
            "crisis_unit": crisis_unit.code,
            "admission_kind": admission_kind,
            "target_unit": target_unit.name,
            "deviation": deviation,
            "stay_id": stay_id,
            "consultation_id": consultation_id,
        }),
    )
    .await;
    state.hub.publish(crate::ws::WsEvent::new(
        crate::modules::topics::PLANBLANC,
        serde_json::json!({ "triage_id": triage_id, "deviation": deviation }),
    ));
    if stay_id.is_some() {
        state.hub.publish(crate::ws::WsEvent::new(
            crate::modules::topics::BED_CHANGED,
            serde_json::json!({ "reason": "pb_triage" }),
        ));
    }

    Ok(Json(TriageResult {
        triage_id,
        status: "activated".into(),
        admission_kind: Some(admission_kind),
        approval_state: approval_state.into(),
        placed_unit_id: Some(target_unit_id),
        placed_unit_label: Some(target_unit.name.clone()),
        stay_id,
        consultation_id,
        supervision_request_id,
    }))
}

#[derive(Serialize, sqlx::FromRow)]
struct TriageView {
    id: Uuid,
    patient_id: Uuid,
    patient_name: String,
    crisis_unit: String,
    severity: String,
    status: String,
    admission_kind: Option<String>,
    target_unit_label: Option<String>,
    approval_state: String,
    recorded_at: DateTime<Utc>,
    note: Option<String>,
}

async fn list_triage(
    State(state): State<AppState>,
    user: AuthUser,
    Path(activation_id): Path<Uuid>,
) -> ApiResult<Json<Vec<TriageView>>> {
    crate::modules::require(&user, MODULE)?;
    let rows = sqlx::query_as::<_, TriageView>(
        "SELECT t.id, t.patient_id,
                p.first_name || ' ' || p.last_name AS patient_name,
                cu.code AS crisis_unit, t.severity, t.status, t.admission_kind,
                t.target_unit_label, t.approval_state, t.recorded_at, t.note
           FROM pb_triage_records t
           JOIN patients p ON p.id = t.patient_id
           JOIN units cu ON cu.id = t.crisis_unit_id
          WHERE t.activation_id = $1
          ORDER BY t.recorded_at",
    )
    .bind(activation_id)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(rows))
}

// ---------------------------------------------------------------------------
// Supervision gate
// ---------------------------------------------------------------------------

#[derive(Serialize, sqlx::FromRow)]
struct SupervisionView {
    id: Uuid,
    patient_id: Uuid,
    patient_name: String,
    kind: String,
    unit_label: Option<String>,
    reason: String,
    status: String,
    requested_by_name: Option<String>,
    requested_at: DateTime<Utc>,
    decided_by_name: Option<String>,
    decided_at: Option<DateTime<Utc>>,
}

async fn list_supervision(
    State(state): State<AppState>,
    user: AuthUser,
    Path(activation_id): Path<Uuid>,
) -> ApiResult<Json<Vec<SupervisionView>>> {
    crate::modules::require(&user, MODULE)?;
    let rows = sqlx::query_as::<_, SupervisionView>(
        "SELECT r.id, r.patient_id,
                p.first_name || ' ' || p.last_name AS patient_name,
                r.kind, u.name AS unit_label, r.reason, r.status,
                req.display_name AS requested_by_name, r.requested_at,
                dec.display_name AS decided_by_name, r.decided_at
           FROM pb_supervision_requests r
           JOIN patients p ON p.id = r.patient_id
           LEFT JOIN units u ON u.id = r.unit_id
           LEFT JOIN users req ON req.id = r.requested_by
           LEFT JOIN users dec ON dec.id = r.decided_by
          WHERE r.activation_id = $1
          ORDER BY r.status = 'pending' DESC, r.requested_at",
    )
    .bind(activation_id)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(rows))
}

async fn decide_supervision(
    state: &AppState,
    user: &AuthUser,
    activation_id: Uuid,
    rid: Uuid,
    decision: &str,
    note: Option<String>,
) -> ApiResult<()> {
    require_supervision(user)?;
    let row: Option<(String, Option<Uuid>)> = sqlx::query_as(
        "SELECT status, requested_by FROM pb_supervision_requests
          WHERE id = $1 AND activation_id = $2",
    )
    .bind(rid)
    .bind(activation_id)
    .fetch_optional(&state.pool)
    .await?;
    let (status, requested_by) = ApiError::required(row, "supervision request")?;
    if status != "pending" {
        return Err(ApiError::Conflict(format!(
            "this request is already `{status}`"
        )));
    }
    if requested_by == Some(user.id) {
        return Err(ApiError::Forbidden(
            "you raised this request; the four-eyes rule needs a different person to decide it"
                .into(),
        ));
    }

    let mut tx = state.pool.begin().await?;
    let rows = sqlx::query(
        "UPDATE pb_supervision_requests
            SET status = $1, decided_by = $2, decided_at = now(), decision_note = $3
          WHERE id = $4 AND status = 'pending'",
    )
    .bind(decision)
    .bind(user.id)
    .bind(note.clone())
    .bind(rid)
    .execute(&mut *tx)
    .await?;
    if rows.rows_affected() != 1 {
        return Err(ApiError::Conflict(
            "this request was just decided by someone else".into(),
        ));
    }
    // Mirror the decision onto the triage row so the board reads one state.
    sqlx::query("UPDATE pb_triage_records SET approval_state = $1 WHERE id = (SELECT triage_id FROM pb_supervision_requests WHERE id = $2)")
        .bind(decision)
        .bind(rid)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    crate::audit::record(
        &state.pool,
        Some(user),
        &format!("pb.supervision.{decision}"),
        "pb_supervision",
        Some(rid),
        serde_json::json!({ "note": note }),
    )
    .await;
    Ok(())
}

#[derive(Deserialize)]
struct DecisionBody {
    note: Option<String>,
}

async fn approve_supervision(
    State(state): State<AppState>,
    user: AuthUser,
    Path((activation_id, rid)): Path<(Uuid, Uuid)>,
    Json(body): Json<DecisionBody>,
) -> ApiResult<Json<serde_json::Value>> {
    decide_supervision(&state, &user, activation_id, rid, "approved", body.note).await?;
    Ok(Json(serde_json::json!({ "status": "approved" })))
}

async fn refuse_supervision(
    State(state): State<AppState>,
    user: AuthUser,
    Path((activation_id, rid)): Path<(Uuid, Uuid)>,
    Json(body): Json<DecisionBody>,
) -> ApiResult<Json<serde_json::Value>> {
    decide_supervision(&state, &user, activation_id, rid, "refused", body.note).await?;
    Ok(Json(serde_json::json!({ "status": "refused" })))
}

// ---------------------------------------------------------------------------
// Recoupement gate: identity corrections
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct CorrectionBody {
    pub patient_id: Uuid,
    pub first_name: String,
    pub last_name: String,
    pub sex: Option<String>,
    pub birth_date: Option<String>,
    pub note: Option<String>,
}

#[derive(Serialize, sqlx::FromRow)]
struct CorrectionView {
    id: Uuid,
    patient_id: Uuid,
    pb_code: Option<String>,
    proposed_first_name: String,
    proposed_last_name: String,
    proposed_sex: Option<String>,
    proposed_birth_date: Option<chrono::NaiveDate>,
    status: String,
    requested_by_name: Option<String>,
    requested_at: DateTime<Utc>,
    approved_by_name: Option<String>,
    approved_at: Option<DateTime<Utc>>,
}

async fn list_corrections(
    State(state): State<AppState>,
    user: AuthUser,
    Path(activation_id): Path<Uuid>,
) -> ApiResult<Json<Vec<CorrectionView>>> {
    crate::modules::require(&user, MODULE)?;
    let rows = sqlx::query_as::<_, CorrectionView>(
        "SELECT c.id, c.patient_id, p.pb_code,
                c.proposed_first_name, c.proposed_last_name, c.proposed_sex,
                c.proposed_birth_date, c.status,
                req.display_name AS requested_by_name, c.requested_at,
                app.display_name AS approved_by_name, c.approved_at
           FROM pb_identity_corrections c
           JOIN patients p ON p.id = c.patient_id
           LEFT JOIN users req ON req.id = c.requested_by
           LEFT JOIN users app ON app.id = c.approved_by
          WHERE c.activation_id = $1
          ORDER BY c.status = 'pending' DESC, c.requested_at",
    )
    .bind(activation_id)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(rows))
}

/// Propose a victim's real identity. Nothing changes on the patient yet.
///
/// Any module member may raise a proposal — the person who found the papers is
/// rarely the one who signs. The gate is on approval, not on asking.
async fn propose_correction(
    State(state): State<AppState>,
    user: AuthUser,
    Path(activation_id): Path<Uuid>,
    Json(body): Json<CorrectionBody>,
) -> ApiResult<Json<serde_json::Value>> {
    crate::modules::require(&user, MODULE)?;

    if body.first_name.trim().is_empty() || body.last_name.trim().is_empty() {
        return Err(ApiError::BadRequest(
            "a proposed identity needs both a first and a last name".into(),
        ));
    }
    if let Some(s) = &body.sex {
        if !["female", "male", "other"].contains(&s.as_str()) {
            return Err(ApiError::BadRequest(
                "sex must be female, male or other".into(),
            ));
        }
    }
    let birth = body
        .birth_date
        .as_deref()
        .map(|s| {
            chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d")
                .map_err(|_| ApiError::BadRequest("birth_date must be YYYY-MM-DD".into()))
        })
        .transpose()?;

    let patient: Option<(String,)> =
        sqlx::query_as("SELECT identity_status FROM patients WHERE id = $1")
            .bind(body.patient_id)
            .fetch_optional(&state.pool)
            .await?;
    let (status,) = ApiError::required(patient, "patient")?;
    if status != "pb" {
        return Err(ApiError::Conflict(format!(
            "only a PB victim can be reconciled; this patient is `{status}`"
        )));
    }

    let cid = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO pb_identity_corrections
            (id, activation_id, patient_id, proposed_first_name, proposed_last_name,
             proposed_sex, proposed_birth_date, status, requested_by)
         VALUES ($1,$2,$3,$4,$5,$6,$7,'pending',$8)",
    )
    .bind(cid)
    .bind(activation_id)
    .bind(body.patient_id)
    .bind(body.first_name.trim())
    .bind(body.last_name.trim())
    .bind(body.sex.clone())
    .bind(birth)
    .bind(user.id)
    .execute(&state.pool)
    .await?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "pb.correction.proposed",
        "pb_identity_correction",
        Some(cid),
        serde_json::json!({ "patient": body.patient_id, "note": body.note }),
    )
    .await;
    Ok(Json(
        serde_json::json!({ "correction_id": cid, "status": "pending" }),
    ))
}

/// Approve a correction: this is the moment the patient's identity changes.
///
/// `birth_name` is deliberately NOT touched — the nom de naissance keeps the
/// PB code forever, the thread that ties the reconciled person back to their
/// crisis record.
async fn approve_correction(
    State(state): State<AppState>,
    user: AuthUser,
    Path((activation_id, cid)): Path<(Uuid, Uuid)>,
    Json(body): Json<DecisionBody>,
) -> ApiResult<Json<serde_json::Value>> {
    require_recoupement(&user)?;
    let row: Option<(String, Option<Uuid>)> = sqlx::query_as(
        "SELECT status, requested_by FROM pb_identity_corrections
          WHERE id = $1 AND activation_id = $2",
    )
    .bind(cid)
    .bind(activation_id)
    .fetch_optional(&state.pool)
    .await?;
    let (status, requested_by) = ApiError::required(row, "identity correction")?;
    if status != "pending" {
        return Err(ApiError::Conflict(format!(
            "this correction is already `{status}`"
        )));
    }
    if requested_by == Some(user.id) {
        return Err(ApiError::Forbidden(
            "you proposed this identity; the four-eyes rule needs a different person to approve it"
                .into(),
        ));
    }

    let corr: (String, String, Option<String>, Option<chrono::NaiveDate>, Uuid) = sqlx::query_as(
        "SELECT proposed_first_name, proposed_last_name, proposed_sex, proposed_birth_date, patient_id
           FROM pb_identity_corrections WHERE id = $1",
    )
    .bind(cid)
    .fetch_one(&state.pool)
    .await?;
    let (first, last, sex, birth, patient_id) = corr;

    let mut tx = state.pool.begin().await?;
    // Apply the identity. birth_name is left alone by design.
    let applied = sqlx::query(
        "UPDATE patients
            SET first_name = $1, last_name = $2,
                sex = COALESCE($3, sex),
                birth_date = COALESCE($4, birth_date),
                identity_status = 'reconciled',
                updated_at = now()
          WHERE id = $5 AND identity_status = 'pb'",
    )
    .bind(&first)
    .bind(&last)
    .bind(sex.clone())
    .bind(birth)
    .bind(patient_id)
    .execute(&mut *tx)
    .await?;
    if applied.rows_affected() != 1 {
        return Err(ApiError::Conflict(
            "this patient was already reconciled or is not a PB victim".into(),
        ));
    }
    let decided = sqlx::query(
        "UPDATE pb_identity_corrections
            SET status = 'approved', approved_by = $1, approved_at = now(), decision_note = $2
          WHERE id = $3 AND status = 'pending'",
    )
    .bind(user.id)
    .bind(body.note.clone())
    .bind(cid)
    .execute(&mut *tx)
    .await?;
    if decided.rows_affected() != 1 {
        return Err(ApiError::Conflict(
            "this correction was just decided by someone else".into(),
        ));
    }
    tx.commit().await?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "pb.correction.approved",
        "pb_identity_correction",
        Some(cid),
        serde_json::json!({
            "patient": patient_id,
            "note": body.note,
            "birth_name_preserved": true,
        }),
    )
    .await;
    state.hub.publish(crate::ws::WsEvent::new(
        crate::modules::topics::PATIENT_CHANGED,
        serde_json::json!({ "patient_id": patient_id }),
    ));
    Ok(Json(
        serde_json::json!({ "status": "approved", "patient_id": patient_id }),
    ))
}

async fn refuse_correction(
    State(state): State<AppState>,
    user: AuthUser,
    Path((activation_id, cid)): Path<(Uuid, Uuid)>,
    Json(body): Json<DecisionBody>,
) -> ApiResult<Json<serde_json::Value>> {
    require_recoupement(&user)?;
    let row: Option<(String, Option<Uuid>)> = sqlx::query_as(
        "SELECT status, requested_by FROM pb_identity_corrections
          WHERE id = $1 AND activation_id = $2",
    )
    .bind(cid)
    .bind(activation_id)
    .fetch_optional(&state.pool)
    .await?;
    let (status, requested_by) = ApiError::required(row, "identity correction")?;
    if status != "pending" {
        return Err(ApiError::Conflict(format!(
            "this correction is already `{status}`"
        )));
    }
    if requested_by == Some(user.id) {
        return Err(ApiError::Forbidden(
            "you proposed this identity; the four-eyes rule needs a different person to refuse it"
                .into(),
        ));
    }
    let rows = sqlx::query(
        "UPDATE pb_identity_corrections
            SET status = 'refused', approved_by = $1, approved_at = now(), decision_note = $2
          WHERE id = $3 AND status = 'pending'",
    )
    .bind(user.id)
    .bind(body.note.clone())
    .bind(cid)
    .execute(&state.pool)
    .await?;
    if rows.rows_affected() != 1 {
        return Err(ApiError::Conflict(
            "this correction was just decided by someone else".into(),
        ));
    }
    crate::audit::record(
        &state.pool,
        Some(&user),
        "pb.correction.refused",
        "pb_identity_correction",
        Some(cid),
        serde_json::json!({ "note": body.note }),
    )
    .await;
    Ok(Json(serde_json::json!({ "status": "refused" })))
}

// ---------------------------------------------------------------------------
// Return-to-normal reconciliation checklist
// ---------------------------------------------------------------------------

/// What still stands in the way of lifting this crisis cleanly.
///
/// The procedure's "retour au mode normal" is not a button — it is a list of
/// things that must be true first. This endpoint is that list, computed from
/// the tables rather than a checkbox someone ticks: unresolved Supervision
/// deviations, unapproved identity corrections, crisis stays still occupied,
/// consultations still open. `ready` is the honest answer to "can we go back
/// to normal", and it is derived, so it cannot drift from reality the way a
/// hand-maintained checklist does.
#[derive(Serialize)]
struct Reconciliation {
    activation_id: Uuid,
    pending_supervision: i64,
    pending_corrections: i64,
    active_crisis_stays: i64,
    open_consultations: i64,
    pb_victims_unreconciled: i64,
    ready: bool,
}

async fn reconciliation(
    State(state): State<AppState>,
    user: AuthUser,
    Path(activation_id): Path<Uuid>,
) -> ApiResult<Json<Reconciliation>> {
    crate::modules::require(&user, MODULE)?;

    let pending_supervision: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pb_supervision_requests
          WHERE activation_id = $1 AND status = 'pending'",
    )
    .bind(activation_id)
    .fetch_one(&state.pool)
    .await?;

    let pending_corrections: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pb_identity_corrections
          WHERE activation_id = $1 AND status = 'pending'",
    )
    .bind(activation_id)
    .fetch_one(&state.pool)
    .await?;

    let active_crisis_stays: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM stays
          WHERE activation_id = $1 AND status = 'active'",
    )
    .bind(activation_id)
    .fetch_one(&state.pool)
    .await?;

    let open_consultations: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pb_consultations
          WHERE activation_id = $1 AND status = 'open'",
    )
    .bind(activation_id)
    .fetch_one(&state.pool)
    .await?;

    // Victims triaged into this crisis who are still wearing a PB code and have
    // no approved correction: the people the recoupement cell still owes.
    let pb_victims_unreconciled: i64 = sqlx::query_scalar(
        "SELECT count(DISTINCT t.patient_id) FROM pb_triage_records t \
           JOIN patients p ON p.id = t.patient_id \
          WHERE t.activation_id = $1 AND p.identity_status = 'pb' \
            AND NOT EXISTS (SELECT 1 FROM pb_identity_corrections c \
                            WHERE c.patient_id = t.patient_id AND c.status = 'approved')",
    )
    .bind(activation_id)
    .fetch_one(&state.pool)
    .await?;

    Ok(Json(Reconciliation {
        activation_id,
        pending_supervision,
        pending_corrections,
        active_crisis_stays,
        open_consultations,
        pb_victims_unreconciled,
        ready: pending_supervision == 0
            && pending_corrections == 0
            && active_crisis_stays == 0
            && open_consultations == 0
            && pb_victims_unreconciled == 0,
    }))
}
