//! Stays: admit, activate, move and discharge.
//!
//! Every mutation runs the rule engine first. Nothing is written unless the
//! caller both holds the authority for the strictest check and has explicitly
//! acknowledged each warning.

use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::Row as _;
use uuid::Uuid;

use pm_core::model::{Patient, StayStatus, TimeRange};
use pm_core::rules::{forbidden_checks, Check, PlacementRequest, Role, RoomCandidate};

use crate::api::parse_time;
use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::loader::Snapshot;
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list))
        .route("/evaluate", post(evaluate))
        .route("/admit", post(admit))
        .route("/{id}/activate", post(activate))
        .route("/{id}/discharge", post(discharge))
        .route("/{id}/move", post(r#move))
}

/// Body shared by admit / move / evaluate.
#[derive(Debug, Deserialize)]
pub struct PlacementBody {
    pub patient_id: Uuid,
    pub bed_id: Uuid,
    pub planned_start: String,
    pub planned_end: Option<String>,
    pub grade_required: Option<u8>,
    /// Check codes the caller accepts.
    #[serde(default)]
    pub acknowledge: Vec<String>,
    /// Free-text justification recorded in the audit trail.
    pub reason: Option<String>,
    /// For a move: the stay being relocated.
    pub stay_id: Option<Uuid>,
    /// A person staying with the patient: their relation ("parent", "mother"…).
    pub companion_relation: Option<String>,
    /// The companion's sex, for the same-sex room advisory.
    pub companion_sex: Option<String>,
    /// Whether the companion stays overnight (needs a place to sleep).
    #[serde(default)]
    pub companion_overnight: bool,
}

#[derive(Serialize)]
pub struct EvaluationResult {
    pub allowed: bool,
    pub needs_acknowledgement: Vec<String>,
    pub forbidden: Vec<String>,
    pub checks: Vec<CheckView>,
}

#[derive(Serialize)]
pub struct CheckView {
    pub code: String,
    pub severity: String,
    pub i18n_key: String,
    pub params: Vec<(String, String)>,
    pub override_role: Option<String>,
}

impl From<&Check> for CheckView {
    fn from(c: &Check) -> Self {
        Self {
            code: c.code.clone(),
            severity: format!("{:?}", c.severity).to_lowercase(),
            i18n_key: c.i18n_key.clone(),
            params: c.params.clone(),
            override_role: c
                .override_role
                .map(AuthUser::role_to_str)
                .map(str::to_owned),
        }
    }
}

/// Assemble the candidate bed and run every rule against it.
fn build_checks<'a>(
    snap: &'a Snapshot,
    patient: &'a Patient,
    bed_id: Uuid,
    window: &TimeRange,
    moving_stay: Option<Uuid>,
    grade_required: u8,
    current_grade: Option<u8>,
    move_count: i32,
    user: &AuthUser,
) -> ApiResult<(RoomCandidate<'a>, Vec<Check>)> {
    let bed = ApiError::required(snap.beds.get(&bed_id), "bed")?;
    let room = ApiError::required(snap.rooms.get(&bed.room_id), "room")?;
    let unit = ApiError::required(snap.units.get(&room.unit_id), "unit")?;

    let candidate = RoomCandidate {
        bed,
        room,
        unit,
        grade: snap.grade_of_bed(bed.id),
        occupants: snap.room_occupants(room.id, window, moving_stay),
        bed_stays: snap
            .stays_on_bed(bed.id)
            .into_iter()
            .filter(|s| Some(s.id) != moving_stay && s.occupancy().overlaps(window))
            .collect(),
        bed_blocks: snap
            .blocks_on_bed(bed.id)
            .into_iter()
            .filter(|b| b.range().overlaps(window))
            .collect(),
    };

    let req = PlacementRequest {
        patient,
        patient_band: snap.band_of_patient(patient, window.start),
        required_specialty: patient.specialty_id,
        grade_required,
        current_grade,
        current_move_count: move_count,
        actor: user.role,
        actor_owns_target: user.can_access_unit(unit.id),
        required_attrs: Vec::new(),
        preferred_attrs: Vec::new(),
        window_start: window.start,
        window_end: window.end,
    };

    // The unit's own matrix, not the global one. A ward that has tightened or
    // softened a rule must be judged by the rule it actually runs, and the
    // hard floors ride along inside the resolved matrix so a unit cannot get
    // past one by having an override that names the same pair.
    let mut checks =
        pm_core::rules::evaluate_placement(&req, &candidate, &snap.matrix_for(unit.id));
    // …and its own matching policy, which may tighten a check but never soften
    // one. The same reason: a manual admission and a proposed one have to see
    // the same rulebook, or the board would offer a bed the admit refuses.
    pm_core::placement::apply_policy(&snap.policy_for(unit.id), &mut checks);
    Ok((candidate, checks))
}

/// Turn a check list into a go / no-go decision.
fn decide(checks: &[Check], user: &AuthUser, acknowledged: &[String]) -> EvaluationResult {
    let forbidden = forbidden_checks(checks, user.role);
    let needs: Vec<String> = checks
        .iter()
        .filter(|c| c.severity.needs_action())
        .filter(|c| !acknowledged.contains(&c.code))
        .map(|c| c.code.clone())
        .collect();

    EvaluationResult {
        allowed: forbidden.is_empty() && needs.is_empty(),
        needs_acknowledgement: needs,
        forbidden: forbidden.iter().map(|c| c.code.clone()).collect(),
        checks: checks.iter().map(CheckView::from).collect(),
    }
}

/// Coordinators only touch their own wards. `AuthUser::can_access_unit`
/// documents the rule; the placement rules engine only carries it as an
/// advisory flag (`actor_owns_target`), so the handler enforces it outright:
/// a PED coordinator must not be able to admit, move, activate or discharge
/// anybody in CARDIOLOGY, whatever the placement checks say about the bed.
fn guard_unit(user: &AuthUser, unit_id: Uuid) -> ApiResult<()> {
    ApiError::ensure(
        user.can_access_unit(unit_id),
        ApiError::Forbidden,
        "this unit is outside your assigned units",
    )
}

fn window_of(body: &PlacementBody) -> ApiResult<TimeRange> {
    let start = parse_time(&body.planned_start)?;
    let end = body
        .planned_end
        .as_ref()
        .map(|s| parse_time(s))
        .transpose()?;
    if let Some(end) = end {
        if end <= start {
            return Err(ApiError::BadRequest(
                "the planned end must be after the start".into(),
            ));
        }
    }
    Ok(TimeRange::new(start, end))
}

/// Dry run: what would happen if this patient took this bed?
async fn evaluate(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<PlacementBody>,
) -> ApiResult<Json<EvaluationResult>> {
    let snap = Snapshot::load(&state.pool).await?;
    let patient = ApiError::required(snap.patients.get(&body.patient_id), "patient")?;
    let window = window_of(&body)?;

    let current_grade = body
        .stay_id
        .and_then(|sid| snap.stays.iter().find(|s| s.id == sid))
        .map(|s| snap.grade_of_bed(s.bed_id));
    let move_count = body
        .stay_id
        .and_then(|sid| snap.stays.iter().find(|s| s.id == sid))
        .map(|s| s.move_count)
        .unwrap_or(0);

    let (_, checks) = build_checks(
        &snap,
        patient,
        body.bed_id,
        &window,
        body.stay_id,
        body.grade_required.unwrap_or(1),
        current_grade,
        move_count,
        &user,
    )?;

    Ok(Json(decide(&checks, &user, &body.acknowledge)))
}

/// Admit a patient to a bed as a planned stay.
async fn admit(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<PlacementBody>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::UnitCoordinator)?;

    let snap = Snapshot::load(&state.pool).await?;
    let patient = ApiError::required(snap.patients.get(&body.patient_id), "patient")?;
    let window = window_of(&body)?;

    let (candidate, checks) = build_checks(
        &snap,
        patient,
        body.bed_id,
        &window,
        None,
        body.grade_required.unwrap_or(1),
        None,
        0,
        &user,
    )?;

    let verdict = decide(&checks, &user, &body.acknowledge);
    if !verdict.allowed {
        return Err(ApiError::Conflict(
            serde_json::to_string(&verdict).unwrap_or_default(),
        ));
    }

    let bed = candidate.bed;
    let room = candidate.room;
    let unit = candidate.unit;
    guard_unit(&user, unit.id)?;
    let grade = candidate.grade;
    let is_overflow = patient
        .specialty_id
        .map_or(false, |s| !unit.is_primary_specialty(s));
    let band_code = snap
        .band_of_patient(patient, window.start)
        .map(|b| b.code.clone());

    // The companion pattern (see `crate::patterns`): normalised in one place so
    // Repas, Transports and Visites cannot disagree about what "no companion"
    // means, and a stray value cannot trip the CHECK constraint.
    let companion = crate::patterns::accompagnant::Companion::normalise(
        body.companion_relation.as_deref(),
        body.companion_sex.as_deref(),
        body.companion_overnight,
    );

    let stay_id = Uuid::now_v7();
    let mut tx = state.pool.begin().await?;

    sqlx::query(
        "INSERT INTO stays (id, patient_id, unit_id, room_id, bed_id, specialty_id, status,
                           planned_start, planned_end, is_overflow, grade_required,
                           grade_at_admission, age_band_code_at_admission, companion_relation, companion_sex, companion_overnight, move_count, version)
         VALUES ($1,$2,$3,$4,$5,$6,'planned',$7,$8,$9,$10,$11,$12,$13,$14,$15,0,1)",
    )
    .bind(stay_id)
    .bind(patient.id)
    .bind(unit.id)
    .bind(room.id)
    .bind(bed.id)
    .bind(patient.specialty_id)
    .bind(window.start)
    .bind(window.end)
    .bind(is_overflow)
    .bind(body.grade_required.unwrap_or(1) as i16)
    .bind(grade as i16)
    .bind(band_code.clone())
    .bind(companion.relation)
    .bind(companion.sex)
    .bind(companion.overnight)
    .execute(&mut *tx)
    .await
    .map_err(|e| match e {
        sqlx::Error::Database(db) if db.message().contains("no_double_booking") => {
            ApiError::Conflict("that bed is already taken over this period".into())
        }
        other => ApiError::Internal(other.to_string()),
    })?;

    sqlx::query(
        "INSERT INTO movements (id, stay_id, patient_id, kind, status, to_bed_id, scheduled_at, reason_code)
         VALUES ($1,$2,$3,'admission','planned',$4,$5,$6)",
    )
    .bind(Uuid::now_v7())
    .bind(stay_id)
    .bind(patient.id)
    .bind(bed.id)
    .bind(window.start)
    .bind(body.reason.clone())
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "stay.admit",
        "stay",
        Some(stay_id),
        crate::audit::acknowledgement(&checks, body.reason.as_deref()),
    )
    .await;
    state.hub.publish(crate::ws::WsEvent::new(
        crate::modules::topics::BED_CHANGED,
        serde_json::json!({ "bed_id": bed.id }),
    ));

    Ok(Json(serde_json::json!({
        "stay_id": stay_id,
        "bed_id": bed.id,
        "unit_id": unit.id,
        "grade": grade,
        "is_overflow": is_overflow,
        "band": band_code,
    })))
}

/// Mark a planned stay as arrived.
async fn activate(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::UnitCoordinator)?;

    let mut tx = state.pool.begin().await?;

    // Same ward rule as admit: arriving a patient who is not yours is exactly
    // as much a cross-ward write as placing them.
    let unit_id: Option<Uuid> = sqlx::query_scalar("SELECT unit_id FROM stays WHERE id = $1")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
    if let Some(unit) = unit_id {
        guard_unit(&user, unit)?;
    }

    let result = sqlx::query(
        "UPDATE stays SET status = 'active', actual_start = now(), version = version + 1, updated_at = now()
          WHERE id = $1 AND status = 'planned'",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?;

    ApiError::ensure(
        result.rows_affected() == 1,
        ApiError::Conflict,
        "this stay is not in the planned state",
    )?;

    // One transaction: a stay that arrived but whose admission movement stayed
    // 'planned' would put the board and the movement ledger out of agreement.
    sqlx::query(
        "UPDATE movements SET status = 'done', executed_at = now()
          WHERE stay_id = $1 AND kind = 'admission' AND status = 'planned'",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "stay.activate",
        "stay",
        Some(id),
        serde_json::json!({}),
    )
    .await;
    state.hub.publish(crate::ws::WsEvent::new(
        crate::modules::topics::BED_CHANGED,
        serde_json::json!({ "stay_id": id }),
    ));

    Ok(Json(serde_json::json!({ "ok": true })))
}

/// How long a bed is held out of service for housekeeping after a discharge
/// when the caller does not say otherwise. A bed is not usable the instant the
/// patient leaves it, and treating it as free is how a ward ends up promising a
/// bed that housekeeping has not finished.
const DEFAULT_CLEANING_MINUTES: i64 = 90;

#[derive(Deserialize)]
pub struct DischargeBody {
    /// Put the bed through a cleaning block. Omit for the default turnover
    /// time; send `0` to skip the block entirely, which is how a ward marks a
    /// bed that has already been cleaned.
    #[serde(default)]
    pub cleaning_minutes: Option<i64>,
    pub reason: Option<String>,
    /// Backdate the discharge.
    ///
    /// A ward that cleared a bed at 06:40 and only reaches the terminal at
    /// 09:00 should not have the record say 09:00 — the bed was free at
    /// 06:40, and every occupancy figure for that morning is wrong by more
    /// than two hours otherwise. The cleaning block is anchored to the same
    /// moment so the bed's timeline stays internally consistent.
    pub at: Option<String>,
}

async fn discharge(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<DischargeBody>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::UnitCoordinator)?;

    let snap = Snapshot::load(&state.pool).await?;
    let stay = snap.stays.iter().find(|s| s.id == id).cloned();
    let stay = match stay {
        Some(s) if s.status == StayStatus::Active => s,
        Some(_) => {
            return Err(ApiError::Conflict(
                "only an active stay can be discharged".into(),
            ))
        }
        // The snapshot only carries planned and active stays, so a miss here
        // does not mean the stay does not — it may well be sitting in the
        // table completed. Answering "not found" to a second discharge tells
        // the ward the record was never there, when what they need to know is
        // that it already happened. Ask the table before claiming.
        None => {
            let known: Option<String> = sqlx::query("SELECT status::text FROM stays WHERE id = $1")
                .bind(id)
                .fetch_optional(&state.pool)
                .await?
                .map(|r| r.get(0));
            match known {
                Some(status) => {
                    return Err(ApiError::Conflict(format!(
                        "only an active stay can be discharged (this one is {status})"
                    )))
                }
                None => return Err(ApiError::NotFound("stay not found".into())),
            }
        }
    };

    // Discharging is a write against the ward that holds the bed.
    guard_unit(&user, stay.unit_id)?;

    let mut tx = state.pool.begin().await?;

    // Backdated when the ward says so; otherwise now. Capped at now because a
    // discharge recorded in the future would show the bed as free while
    // someone is still lying in it.
    let when = match body.at.as_ref() {
        Some(raw) => {
            let t = parse_time(raw)?;
            ApiError::ensure(
                t <= Utc::now() + chrono::Duration::minutes(5),
                ApiError::BadRequest,
                "a recorded discharge cannot be in the future",
            )?;
            t
        }
        None => Utc::now(),
    };

    let updated = sqlx::query(
        "UPDATE stays SET status = 'completed', actual_end = $3, version = version + 1, updated_at = now()
          WHERE id = $1 AND version = $2",
    )
    .bind(id)
    .bind(stay.version)
    .bind(when)
    .execute(&mut *tx)
    .await?;

    // Optimistic lock: a stale version means somebody else discharged or moved
    // this stay first. Without this check the movement INSERT below commits a
    // second discharge and a second cleaning block for a stay this request
    // never actually changed.
    ApiError::ensure(
        updated.rows_affected() == 1,
        ApiError::Conflict,
        "this stay changed while you were working on it — reload and try again",
    )?;

    sqlx::query(
        "INSERT INTO movements (id, stay_id, patient_id, kind, status, from_bed_id, scheduled_at, executed_at, reason_code)
         VALUES ($1,$2,$3,'discharge','done',$4,$5,$5,$6)",
    )
    .bind(Uuid::now_v7())
    .bind(id)
    .bind(stay.patient_id)
    .bind(stay.bed_id)
    .bind(when)
    .bind(body.reason.clone())
    .execute(&mut *tx)
    .await?;

    // None means "use the default"; an explicit 0 means "no block". Recording
    // the resolved number rather than the raw option keeps the audit trail
    // describing what actually happened to the bed.
    let cleaning = body
        .cleaning_minutes
        .unwrap_or(DEFAULT_CLEANING_MINUTES)
        .max(0);

    if cleaning > 0 {
        sqlx::query(
            "INSERT INTO bed_blocks (id, bed_id, kind, starts_at, ends_at, reason, created_by)
             VALUES ($1,$2,'cleaning', $3, $4, $5, $6)",
        )
        .bind(Uuid::now_v7())
        .bind(stay.bed_id)
        .bind(when)
        .bind(when + chrono::Duration::minutes(cleaning))
        .bind("post-discharge cleaning")
        .bind(user.id)
        .execute(&mut *tx)
        .await?;
    }

    tx.commit().await?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "stay.discharge",
        "stay",
        Some(id),
        serde_json::json!({ "reason": body.reason, "cleaning_minutes": cleaning }),
    )
    .await;
    state.hub.publish(crate::ws::WsEvent::new(
        crate::modules::topics::BED_CHANGED,
        serde_json::json!({ "bed_id": stay.bed_id }),
    ));

    Ok(Json(
        serde_json::json!({ "ok": true, "freed_bed": stay.bed_id }),
    ))
}

/// Move a patient to another bed. A downgrade goes through the approval rule.
async fn r#move(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<PlacementBody>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::UnitCoordinator)?;

    let snap = Snapshot::load(&state.pool).await?;
    let stay = snap.stays.iter().find(|s| s.id == id).cloned();
    let stay = ApiError::required(stay, "stay")?;
    let patient = ApiError::required(snap.patients.get(&stay.patient_id), "patient")?;

    let window = TimeRange::new(
        stay.occupancy().start,
        body.planned_end
            .as_ref()
            .map(|s| parse_time(s))
            .transpose()?,
    );
    let current_grade = snap.grade_of_bed(stay.bed_id);

    let (candidate, checks) = build_checks(
        &snap,
        patient,
        body.bed_id,
        &window,
        Some(stay.id),
        stay.grade_required,
        Some(current_grade),
        stay.move_count,
        &user,
    )?;

    let verdict = decide(&checks, &user, &body.acknowledge);
    if !verdict.allowed {
        return Err(ApiError::Conflict(
            serde_json::to_string(&verdict).unwrap_or_default(),
        ));
    }

    // A move is two ward writes: the ward the patient leaves and the ward
    // they enter. Both must be the caller's.
    guard_unit(&user, stay.unit_id)?;
    guard_unit(&user, candidate.unit.id)?;

    let from_bed = stay.bed_id;
    let to_bed = candidate.bed.id;
    let is_downgrade = candidate.grade < current_grade;

    let mut tx = state.pool.begin().await?;

    let updated = sqlx::query(
        "UPDATE stays SET bed_id = $1, room_id = $2, unit_id = $3,
                         move_count = move_count + 1,
                         version = version + 1, updated_at = now()
          WHERE id = $4 AND version = $5",
    )
    .bind(to_bed)
    .bind(candidate.room.id)
    .bind(candidate.unit.id)
    .bind(id)
    .bind(stay.version)
    .execute(&mut *tx)
    .await
    .map_err(|e| match e {
        sqlx::Error::Database(db) if db.message().contains("no_double_booking") => {
            ApiError::Conflict("that bed is already taken over this period".into())
        }
        other => ApiError::Internal(other.to_string()),
    })?;

    // Same optimistic-lock rule as `discharge`: a stale version means the
    // movement INSERT below would describe a transfer that never happened.
    ApiError::ensure(
        updated.rows_affected() == 1,
        ApiError::Conflict,
        "this stay changed while you were working on it — reload and try again",
    )?;

    sqlx::query(
        "INSERT INTO movements (id, stay_id, patient_id, kind, status, from_bed_id, to_bed_id, scheduled_at, executed_at, reason_code)
         VALUES ($1,$2,$3,$4,'done',$5,$6,now(),now(),$7)",
    )
    .bind(Uuid::now_v7())
    .bind(id)
    .bind(patient.id)
    .bind(if candidate.unit.id != stay.unit_id {
        "transfer_in"
    } else {
        "internal_move"
    })
    .bind(from_bed)
    .bind(to_bed)
    .bind(body.reason.clone())
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        if is_downgrade {
            "stay.move.downgrade"
        } else {
            "stay.move"
        },
        "stay",
        Some(id),
        crate::audit::acknowledgement(&checks, body.reason.as_deref()),
    )
    .await;
    state.hub.publish(crate::ws::WsEvent::new(
        crate::modules::topics::BED_CHANGED,
        serde_json::json!({ "from": from_bed, "to": to_bed }),
    ));

    Ok(Json(serde_json::json!({
        "ok": true,
        "from_bed": from_bed,
        "to_bed": to_bed,
        "grade": candidate.grade,
        "downgrade": is_downgrade,
    })))
}

#[derive(Serialize)]
pub struct StayView {
    pub id: Uuid,
    pub patient_id: Uuid,
    pub patient_name: String,
    pub bed_id: Uuid,
    pub unit_id: Uuid,
    pub status: String,
    pub planned_start: DateTime<Utc>,
    pub planned_end: Option<DateTime<Utc>>,
    pub grade_required: u8,
    pub grade_current: u8,
    pub move_count: i32,
    pub is_overflow: bool,
    pub companion_relation: Option<String>,
    pub companion_overnight: bool,
}

async fn list(State(state): State<AppState>, user: AuthUser) -> ApiResult<Json<Vec<StayView>>> {
    let snap = Snapshot::load(&state.pool).await?;
    let mut out: Vec<StayView> = snap
        .stays
        .iter()
        .filter(|s| user.can_view_unit(s.unit_id))
        .map(|s| StayView {
            id: s.id,
            patient_id: s.patient_id,
            patient_name: snap
                .patients
                .get(&s.patient_id)
                .map(|p| format!("{} {}", p.first_name, p.last_name))
                .unwrap_or_default(),
            bed_id: s.bed_id,
            unit_id: s.unit_id,
            status: format!("{:?}", s.status).to_lowercase(),
            planned_start: s.planned_start,
            planned_end: s.planned_end,
            grade_required: s.grade_required,
            grade_current: snap.grade_of_bed(s.bed_id),
            move_count: s.move_count,
            is_overflow: s.is_overflow,
            companion_relation: s.companion_relation.clone(),
            companion_overnight: s.companion_overnight,
        })
        .collect();

    out.sort_by(|a, b| a.planned_start.cmp(&b.planned_start));
    Ok(Json(out))
}
