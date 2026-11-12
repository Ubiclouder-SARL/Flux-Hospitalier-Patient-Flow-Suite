//! Bed requests: the negotiation board.
//!
//! A coordinator who cannot find a bed inside their own unit asks for one.
//! Proposals come back ranked, a decline needs a reason, and anything unanswered
//! escalates.

use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use pm_core::grade::{parse_attrs, Attr};
use pm_core::model::TimeRange;
use pm_core::placement::{rank_candidates, Candidate, Origin};
use pm_core::rules::{
    evaluate_placement, forbidden_checks, Check, PlacementRequest, Role, RoomCandidate, Severity,
};

use std::collections::{BTreeMap, BTreeSet};

use crate::api::parse_time;
use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::loader::Snapshot;
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list).post(create))
        .route("/{id}/propose", post(propose))
        .route("/{id}/breakdown", get(breakdown))
        .route("/{id}/accept", post(accept))
        .route("/{id}/decline", post(decline))
        .route("/{id}/escalate", post(escalate))
}

#[derive(Serialize)]
pub struct RequestView {
    pub id: Uuid,
    pub requester: String,
    pub origin_unit_id: Uuid,
    pub patient_id: Uuid,
    pub patient_name: String,
    pub required_grade: u8,
    pub needed_at: DateTime<Utc>,
    pub needed_until: Option<DateTime<Utc>>,
    pub reason: Option<String>,
    pub status: String,
    pub due_at: Option<DateTime<Utc>>,
    pub overdue: bool,
    /// The room attributes the bed must have.
    pub required_attrs: Vec<String>,
    /// Attribute -> points when the room has it.
    pub preferred_attrs: BTreeMap<String, i32>,
    /// The market this came in under. A label for reporting; the engine never
    /// branches on it.
    pub preset_code: Option<String>,
    pub proposals: Vec<ProposalView>,
}

#[derive(Serialize)]
pub struct ProposalView {
    pub id: Uuid,
    pub bed_id: Uuid,
    pub bed_label: String,
    pub unit_name: String,
    pub grade: u8,
    pub score: i32,
    /// Whether the bed is still assignable for this request's window, judged
    /// *now* rather than when it was proposed.
    ///
    /// A stored proposal is a record of what was offered, not a promise about
    /// the present. Another admission may have taken the bed between the
    /// proposal and the click, and a board that does not say so is a board that
    /// sends a coordinator to a bed somebody is already in.
    pub available: bool,
    /// The current checks behind `available`, so the UI can say why.
    pub checks: Vec<pm_core::rules::Check>,
}

/// Why the ranked list is the size it is.
///
/// A ranked list of three beds is only useful next to the other hundred and
/// twenty-six. Without the denominator, a coordinator cannot tell "the hospital
/// is full" from "your request is over-specified", and those two answers send
/// the requester to completely different people.
#[derive(Serialize)]
pub struct BreakdownView {
    /// Beds looked at: every active bed in an active room in an active unit.
    pub evaluated: usize,
    /// Beds this request actually reaches, judged with the caller's authority:
    /// nothing physically stops them, and they carry every feature the request
    /// demanded. This is the number the board's list is drawn from, so the two
    /// never disagree.
    pub passing: usize,
    /// The binding reason for each excluded bed, largest group first. Every
    /// excluded bed lands in exactly one group, so the counts add up.
    pub excluded: Vec<ExclusionGroup>,
    /// Beds a named decision would admit, most first. Empty means nothing the
    /// requester can relax helps — the walls are occupancy, not specification.
    pub unblock: Vec<UnblockView>,
    /// When the earliest of the excluded beds frees, when we know. Turns
    /// "nothing available" into "nothing before Thursday".
    pub earliest_release: Option<DateTime<Utc>>,
}

/// One binding reason, counted across beds.
#[derive(Serialize)]
pub struct ExclusionGroup {
    pub code: String,
    pub count: usize,
    /// The severity after the ward's own policy was applied — a ward may have
    /// tightened this one into a block.
    pub severity: Severity,
    /// Who could wave it away, if anyone. `None` is a physical wall.
    pub override_role: Option<Role>,
    /// The missing feature when the binding check is `attribute_missing`,
    /// joined when several are missing together (`"accessible + quiet"`), so
    /// the label names the thing rather than the category.
    pub subject: Option<String>,
}

/// A decision and the beds it would unlock.
#[derive(Serialize)]
pub struct UnblockView {
    /// Everything that would have to give at once: attribute names, or check
    /// codes like `sex_mismatch`. A bed needing two of them appears under the
    /// pair, never under either alone — relaxing one of two does not admit it.
    pub relax: Vec<RelaxItem>,
    pub count: usize,
    /// True when every item is a required attribute the requester chose, which
    /// is the one case where they can act themselves by editing the request.
    pub is_attributes: bool,
}

/// One thing that would have to give.
#[derive(Serialize)]
pub struct RelaxItem {
    /// `"attribute"` for something the request demanded, `"check"` for a rule
    /// the hospital owns. The distinction decides who gets asked: the
    /// requester, or a bed manager.
    pub kind: String,
    /// The attribute name, or the check code.
    pub name: String,
    /// The authority this particular item needs.
    pub role: Role,
}

async fn list(State(state): State<AppState>, user: AuthUser) -> ApiResult<Json<Vec<RequestView>>> {
    let rows: Vec<RequestRow> = sqlx::query_as(
        "SELECT r.id, r.requester_id, r.origin_unit_id, r.patient_id, r.required_grade, r.needed_at, r.needed_until,
                r.reason, r.status, r.due_at, u.display_name,
                p.first_name || ' ' || p.last_name AS patient_name,
                r.required_attrs, r.preferred_attrs, r.preset_code
           FROM bed_requests r
           JOIN users u ON u.id = r.requester_id
           JOIN patients p ON p.id = r.patient_id
          WHERE ($1::bool OR r.requester_id = $2)
          ORDER BY r.created_at DESC
          LIMIT 200",
    )
    .bind(matches!(user.role, Role::Admin | Role::BedManager))
    .bind(user.id)
    .fetch_all(&state.pool)
    .await?;

    let snap = Snapshot::load(&state.pool).await?;
    let now = Utc::now();

    let mut out = Vec::new();
    for row in rows {
        let proposals: Vec<ProposalRow> = sqlx::query_as(
            "SELECT pr.id, pr.bed_id, pr.grade, pr.score FROM bed_request_proposals pr
              WHERE pr.request_id = $1 ORDER BY pr.score DESC",
        )
        .bind(row.id)
        .fetch_all(&state.pool)
        .await?;

        // Re-judge every proposal against the world as it is now. The stored
        // score explains why the bed was offered; the checks say whether it
        // still can be. A proposal that has since been taken stays on the
        // board, greyed and named, rather than silently disappearing — the
        // person who offered it deserves to see what happened to it.
        let window = TimeRange::new(row.needed_at, row.needed_until);
        let placement = snap
            .patients
            .get(&row.patient_id)
            .map(|patient| placement_for(&snap, &row, patient));

        let mut proposal_views = Vec::with_capacity(proposals.len());
        for p in proposals {
            let bed = snap.beds.get(&p.bed_id);
            let room = bed.and_then(|b| snap.rooms.get(&b.room_id));
            let unit = room.and_then(|r| snap.units.get(&r.unit_id));

            let checks = match (&placement, unit) {
                (Some(pl), Some(unit)) => match candidate_for(&snap, p.bed_id, window) {
                    Some(candidate) => {
                        evaluate_placement(pl, &candidate, &snap.matrix_for(unit.id))
                    }
                    None => Vec::new(),
                },
                _ => Vec::new(),
            };

            // Physical impossibility only. A missing required attribute is a
            // Block *with* an override: a bed manager may decide to adapt the
            // room, so that is a negotiation, not an unavailability.
            let available = bed.map(|b| b.is_active).unwrap_or(false)
                && !checks
                    .iter()
                    .any(|c| c.severity == Severity::Block && c.override_role.is_none());

            proposal_views.push(ProposalView {
                id: p.id,
                bed_id: p.bed_id,
                bed_label: bed.map(|b| b.label.clone()).unwrap_or_default(),
                unit_name: unit.map(|u| u.name.clone()).unwrap_or_default(),
                grade: p.grade as u8,
                score: p.score,
                available,
                checks,
            });
        }

        out.push(RequestView {
            id: row.id,
            requester: row.display_name,
            origin_unit_id: row.origin_unit_id,
            patient_id: row.patient_id,
            patient_name: row.patient_name,
            required_grade: row.required_grade as u8,
            needed_at: row.needed_at,
            needed_until: row.needed_until,
            reason: row.reason,
            status: row.status.clone(),
            due_at: row.due_at,
            overdue: row
                .due_at
                .map(|d| d < now && row.status == "submitted")
                .unwrap_or(false),
            required_attrs: json_strings(&row.required_attrs),
            preferred_attrs: json_preferred(&row.preferred_attrs),
            preset_code: row.preset_code.clone(),
            proposals: proposal_views,
        });
    }

    Ok(Json(out))
}

#[derive(Deserialize)]
pub struct CreateRequest {
    pub patient_id: Uuid,
    pub needed_at: String,
    pub needed_until: Option<String>,
    pub required_grade: Option<u8>,
    pub reason: Option<String>,
    /// Room attributes the bed must have, e.g. `["accessible", "quiet"]`.
    #[serde(default)]
    pub required_attrs: Vec<String>,
    /// Attribute -> points when the room has it.
    #[serde(default)]
    pub preferred_attrs: BTreeMap<String, i32>,
    /// The market preset this came in under. A label for reporting; the
    /// matching engine never reads it.
    pub preset_code: Option<String>,
}

async fn create(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<CreateRequest>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::UnitCoordinator)?;

    // Unknown attribute names are refused here rather than dropped. Storing a
    // name nothing matches would produce a request that looks specified and
    // matches every bed, which is the most expensive kind of wrong.
    let required_names: Vec<String> = body
        .required_attrs
        .iter()
        .map(|name| {
            Attr::parse(name)
                .map(|a| a.as_str().to_owned())
                .ok_or_else(|| ApiError::BadRequest(format!("unknown room attribute `{name}`")))
        })
        .collect::<ApiResult<_>>()?;
    for name in body.preferred_attrs.keys() {
        if Attr::parse(name).is_none() {
            return Err(ApiError::BadRequest(format!(
                "unknown room attribute `{name}`"
            )));
        }
    }

    let snap = Snapshot::load(&state.pool).await?;
    let patient = ApiError::required(snap.patients.get(&body.patient_id), "patient")?;
    let needed_at = parse_time(&body.needed_at)?;
    let needed_until = body
        .needed_until
        .as_ref()
        .map(|s| parse_time(s))
        .transpose()?;

    let origin_unit = patient
        .specialty_id
        .and_then(|sid| {
            snap.units
                .values()
                .find(|u| u.primary_specialty_id == Some(sid))
        })
        .map(|u| u.id)
        .or_else(|| user.unit_scope.first().copied())
        .ok_or_else(|| {
            ApiError::BadRequest(
                "cannot tell which unit is asking; set the patient specialty".into(),
            )
        })?;

    let id = Uuid::now_v7();
    let due = Utc::now() + chrono::Duration::minutes(state.config.request_sla_minutes);
    let required_json = serde_json::json!(required_names);
    let preferred_json =
        serde_json::to_value(&body.preferred_attrs).unwrap_or_else(|_| serde_json::json!({}));

    let mut tx = state.pool.begin().await?;
    sqlx::query(
        "INSERT INTO bed_requests (id, requester_id, origin_unit_id, patient_id, required_grade,
                                 needed_at, needed_until, reason, status, due_at,
                                 required_attrs, preferred_attrs, preset_code)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,'submitted',$9,$10,$11,$12)",
    )
    .bind(id)
    .bind(user.id)
    .bind(origin_unit)
    .bind(patient.id)
    .bind(body.required_grade.unwrap_or(1) as i16)
    .bind(needed_at)
    .bind(needed_until)
    .bind(body.reason.clone())
    .bind(due)
    .bind(required_json)
    .bind(preferred_json)
    .bind(body.preset_code.clone())
    .execute(&mut *tx)
    .await?;

    sqlx::query(
        "INSERT INTO bed_request_events (id, request_id, actor_id, action, detail)
         VALUES ($1,$2,$3,'submitted',$4)",
    )
    .bind(Uuid::now_v7())
    .bind(id)
    .bind(user.id)
    .bind(body.reason.clone())
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "request.created",
        "bed_request",
        Some(id),
        serde_json::json!({ "patient": patient.id, "grade": body.required_grade }),
    )
    .await;
    state.hub.publish(crate::ws::WsEvent::new(
        "request.created",
        serde_json::json!({ "id": id }),
    ));

    Ok(Json(serde_json::json!({ "id": id, "due_at": due })))
}

#[derive(Deserialize)]
pub struct ProposeBody {
    /// Maximum number of ranked beds to attach.
    pub limit: Option<usize>,
}

/// Rank every bed that could take this patient and store the proposals.
async fn propose(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<ProposeBody>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::BedManager)?;

    let req = load_request(&state, id).await?;
    let snap = Snapshot::load(&state.pool).await?;

    // One definition of "every bed this request could see", shared with the
    // breakdown endpoint. Two loops would eventually disagree about how many
    // beds there are, and the summary would stop adding up.
    let ranked = rank_for(&snap, &req, user.role)?;

    let limit = body.limit.unwrap_or(5).clamp(1, 20);
    let mut tx = state.pool.begin().await?;
    sqlx::query("DELETE FROM bed_request_proposals WHERE request_id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;

    let mut created = 0usize;
    // A required attribute is the requester's statement of need, so a bed that
    // lacks one is not a proposal — it is noise in a ranked list. The admin
    // override still exists on the manual admission path, where someone picks
    // a specific bed on purpose; it should not be the default of a ranking.
    for cand in ranked
        .iter()
        .filter(|c| !c.blocked)
        .filter(|c| !c.checks.iter().any(|x| x.code == "attribute_missing"))
        .take(limit)
    {
        sqlx::query(
            "INSERT INTO bed_request_proposals (id, request_id, bed_id, grade, score)
             VALUES ($1,$2,$3,$4,$5)",
        )
        .bind(Uuid::now_v7())
        .bind(id)
        .bind(cand.bed_id)
        .bind(cand.grade as i16)
        .bind(cand.score)
        .execute(&mut *tx)
        .await?;
        created += 1;
    }

    sqlx::query("UPDATE bed_requests SET status = 'proposed', updated_at = now() WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;

    sqlx::query(
        "INSERT INTO bed_request_events (id, request_id, actor_id, action, detail)
         VALUES ($1,$2,$3,'proposed',$4)",
    )
    .bind(Uuid::now_v7())
    .bind(id)
    .bind(user.id)
    .bind(created.to_string())
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "request.proposed",
        "bed_request",
        Some(id),
        serde_json::json!({ "proposals": created }),
    )
    .await;
    state.hub.publish(crate::ws::WsEvent::new(
        "request.updated",
        serde_json::json!({ "id": id }),
    ));

    // The bed manager who just ran this deserves to know why the list is short.
    // Returning only a count would make them re-derive the answer by hand.
    let view = breakdown_for(&ranked, user.role);

    Ok(Json(serde_json::json!({
        "proposals": created,
        "breakdown": view,
    })))
}

/// Count the whole bed set and say what the exclusions died of.
///
/// The board shows what passed; this shows the rest. It is deliberately a
/// separate call rather than part of the list: it re-evaluates every bed for
/// one request, which is the right cost for a question someone asks about a
/// single request they are looking at, and the wrong cost for a screen that
/// polls two hundred of them.
async fn breakdown(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<BreakdownView>> {
    let req = load_request(&state, id).await?;
    // Same visibility as the list: managers see every request, a coordinator
    // only the ones they filed.
    if !matches!(user.role, Role::Admin | Role::BedManager) && req.requester_id != user.id {
        return Err(ApiError::Forbidden("this request is not yours".into()));
    }

    let snap = Snapshot::load(&state.pool).await?;
    let ranked = rank_for(&snap, &req, user.role)?;
    Ok(Json(breakdown_for(&ranked, user.role)))
}

#[derive(Deserialize)]
pub struct AcceptBody {
    pub proposal_id: Uuid,
}

async fn accept(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<AcceptBody>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::UnitCoordinator)?;
    let req = load_request(&state, id).await?;

    let proposal: Option<ProposalOwnerRow> = sqlx::query_as(
        "SELECT id, bed_id, grade FROM bed_request_proposals WHERE id = $1 AND request_id = $2",
    )
    .bind(body.proposal_id)
    .bind(id)
    .fetch_optional(&state.pool)
    .await?;
    let proposal = ApiError::required(proposal, "proposal")?;

    sqlx::query("UPDATE bed_requests SET status = 'accepted', updated_at = now() WHERE id = $1")
        .bind(id)
        .execute(&state.pool)
        .await?;
    sqlx::query(
        "INSERT INTO bed_request_events (id, request_id, actor_id, action, detail)
         VALUES ($1,$2,$3,'accepted',$4)",
    )
    .bind(Uuid::now_v7())
    .bind(id)
    .bind(user.id)
    .bind(proposal.bed_id.to_string())
    .execute(&state.pool)
    .await?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "request.accepted",
        "bed_request",
        Some(id),
        serde_json::json!({ "bed_id": proposal.bed_id, "origin_unit": req.origin_unit_id }),
    )
    .await;
    state.hub.publish(crate::ws::WsEvent::new(
        "request.updated",
        serde_json::json!({ "id": id }),
    ));

    Ok(Json(serde_json::json!({
        "ok": true,
        "bed_id": proposal.bed_id,
        "grade": proposal.grade as u8,
    })))
}

#[derive(Deserialize)]
pub struct DeclineBody {
    pub reason: String,
}

async fn decline(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<DeclineBody>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::UnitCoordinator)?;
    ApiError::ensure(
        !body.reason.trim().is_empty(),
        ApiError::BadRequest,
        "a decline must carry a reason",
    )?;

    sqlx::query("UPDATE bed_requests SET status = 'declined', updated_at = now() WHERE id = $1")
        .bind(id)
        .execute(&state.pool)
        .await?;
    sqlx::query(
        "INSERT INTO bed_request_events (id, request_id, actor_id, action, detail)
         VALUES ($1,$2,$3,'declined',$4)",
    )
    .bind(Uuid::now_v7())
    .bind(id)
    .bind(user.id)
    .bind(body.reason.trim())
    .execute(&state.pool)
    .await?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "request.declined",
        "bed_request",
        Some(id),
        serde_json::json!({ "reason": body.reason }),
    )
    .await;
    state.hub.publish(crate::ws::WsEvent::new(
        "request.updated",
        serde_json::json!({ "id": id }),
    ));

    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn escalate(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::UnitCoordinator)?;

    sqlx::query("UPDATE bed_requests SET status = 'escalated', updated_at = now() WHERE id = $1")
        .bind(id)
        .execute(&state.pool)
        .await?;
    sqlx::query(
        "INSERT INTO bed_request_events (id, request_id, actor_id, action, detail)
         VALUES ($1,$2,$3,'escalated',NULL)",
    )
    .bind(Uuid::now_v7())
    .bind(id)
    .bind(user.id)
    .execute(&state.pool)
    .await?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "request.escalated",
        "bed_request",
        Some(id),
        serde_json::json!({}),
    )
    .await;
    state.hub.publish(crate::ws::WsEvent::new(
        "request.escalated",
        serde_json::json!({ "id": id }),
    ));

    Ok(Json(serde_json::json!({ "ok": true })))
}

/// Attribute names out of the stored jsonb array.
fn json_strings(v: &serde_json::Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// Attribute -> points out of the stored jsonb object.
fn json_preferred(v: &serde_json::Value) -> BTreeMap<String, i32> {
    v.as_object()
        .map(|m| {
            m.iter()
                .filter_map(|(k, val)| val.as_i64().map(|n| (k.clone(), n as i32)))
                .collect()
        })
        .unwrap_or_default()
}

/// The placement request a stored row describes.
///
/// `actor` is set to admin here because `evaluate_placement` returns checks and
/// does not itself decide who may proceed; `propose` overwrites it with the
/// caller's role before ranking.
fn placement_for<'a>(
    snap: &'a Snapshot,
    row: &RequestRow,
    patient: &'a pm_core::model::Patient,
) -> PlacementRequest<'a> {
    let window = TimeRange::new(row.needed_at, row.needed_until);
    PlacementRequest {
        patient,
        patient_band: snap.band_of_patient(patient, row.needed_at),
        required_specialty: patient.specialty_id,
        grade_required: row.required_grade.max(0) as u8,
        current_grade: None,
        current_move_count: 0,
        actor: Role::Admin,
        actor_owns_target: true,
        required_attrs: parse_attrs(&json_strings(&row.required_attrs)),
        preferred_attrs: json_preferred(&row.preferred_attrs)
            .into_iter()
            .filter_map(|(name, weight)| Attr::parse(&name).map(|a| (a, weight)))
            .collect(),
        window_start: window.start,
        window_end: window.end,
    }
}

/// Rank every bed this request could see, under each ward's own rulebook.
///
/// `propose` stores the head of this list; `breakdown` counts the whole of it.
/// Both go through here so they cannot disagree about what "every bed" means.
fn rank_for(snap: &Snapshot, row: &RequestRow, actor: Role) -> ApiResult<Vec<Candidate>> {
    let patient = ApiError::required(snap.patients.get(&row.patient_id), "patient")?;
    let window = TimeRange::new(row.needed_at, row.needed_until);
    let origin = Origin {
        unit_id: Some(row.origin_unit_id),
        pole_id: snap.units.get(&row.origin_unit_id).map(|u| u.pole_id),
    };

    // Inactive beds, rooms and units are not excluded by a check — they are
    // not offered at all, and counting them as exclusions would inflate every
    // "nothing available" answer by whatever the hospital has decommissioned.
    let options: Vec<RoomCandidate> = snap
        .beds
        .values()
        .filter(|b| b.is_active)
        .filter_map(|bed| {
            let room = snap.rooms.get(&bed.room_id)?;
            let unit = snap.units.get(&room.unit_id)?;
            if !room.is_active || !unit.is_active {
                return None;
            }
            candidate_for(snap, bed.id, window)
        })
        .collect();

    let mut placement = placement_for(snap, row, patient);
    placement.actor = actor;

    Ok(rank_candidates(
        &placement,
        &options,
        &|unit_id| snap.matrix_for(unit_id),
        &|unit_id| snap.policy_for(unit_id),
        origin,
    ))
}

/// The checks that put a bed out of this request's reach.
///
/// `forbidden_checks` answers "may this actor wave it away", which is the
/// right question at an admission and the wrong one here. The requester
/// stated `accessible` as a need; a bed without it does not meet the request
/// even though a bed manager could wave it through, and the board does not
/// propose it either. A summary that counted such a bed as passing would
/// disagree with the list sitting right underneath it.
fn out_of_reach<'a>(checks: &'a [Check], actor: Role) -> Vec<&'a Check> {
    let mut out = forbidden_checks(checks, actor);
    if !out.iter().any(|c| c.code == "attribute_missing") {
        out.extend(checks.iter().filter(|c| c.code == "attribute_missing"));
    }
    out
}

/// Tally a ranked set into "what passes, and what the rest died of".
///
/// Judged with the caller's authority on purpose. A bed a bed manager could
/// wave through is not unavailable to a bed manager, and telling an admin the
/// same bed is excluded for a reason they themselves could override makes the
/// numbers meaningless.
fn breakdown_for(ranked: &[Candidate], actor: Role) -> BreakdownView {
    let mut passing = 0usize;
    // (code, subject) -> (count, severity, role that could wave it)
    let mut groups: BTreeMap<(String, Option<String>), (usize, Severity, Option<Role>)> =
        BTreeMap::new();
    // The set of things that would have to give, as (kind, name) pairs.
    let mut unlocks: BTreeMap<Vec<(String, String)>, (usize, Role)> = BTreeMap::new();
    let mut earliest: Option<DateTime<Utc>> = None;

    for cand in ranked {
        let forbidden = out_of_reach(&cand.checks, actor);
        if forbidden.is_empty() {
            passing += 1;
            continue;
        }

        // A wall nobody can wave away is the binding reason: relaxing a
        // requirement cannot help a bed that is simply occupied. Only when
        // every objection is a decision somebody could take does the
        // exclusion become negotiable.
        let wall = forbidden
            .iter()
            .filter(|c| c.override_role.is_none())
            .min_by_key(|c| (wall_priority(c.code.as_str()), c.code.clone()));
        let binding = wall.copied().unwrap_or(forbidden[0]);

        let subject = if binding.code == "attribute_missing" {
            let names: BTreeSet<String> = forbidden
                .iter()
                .filter(|c| c.code == "attribute_missing")
                .filter_map(|c| param(c, "attribute").map(str::to_owned))
                .collect();
            (!names.is_empty()).then(|| names.into_iter().collect::<Vec<_>>().join(" + "))
        } else {
            None
        };

        let entry = groups.entry((binding.code.clone(), subject)).or_insert((
            0,
            binding.severity,
            binding.override_role,
        ));
        entry.0 += 1;

        if let Some(raw) = forbidden
            .iter()
            .filter(|c| c.code == "bed_occupied")
            .find_map(|c| param(c, "until"))
        {
            if let Ok(ts) = DateTime::parse_from_rfc3339(raw) {
                let ts = ts.with_timezone(&Utc);
                earliest = Some(earliest.map(|e| e.min(ts)).unwrap_or(ts));
            }
        }

        // A bed is unlockable only when *nothing* blocking it is physical.
        // The relax-set is exact: relaxing one item of a two-item set does
        // not admit the bed, so it is counted under the pair, never under
        // either half.
        if forbidden.iter().all(|c| c.override_role.is_some()) {
            let mut key: Vec<(String, String)> = forbidden
                .iter()
                .map(|c| {
                    if c.code == "attribute_missing" {
                        (
                            "attribute".to_owned(),
                            param(c, "attribute").unwrap_or("room").to_owned(),
                        )
                    } else {
                        ("check".to_owned(), c.code.clone())
                    }
                })
                .collect();
            key.sort();
            let role = forbidden
                .iter()
                .filter_map(|c| c.override_role)
                .max()
                .unwrap_or(Role::Admin);
            let e = unlocks.entry(key).or_insert((0, role));
            e.0 += 1;
            e.1 = e.1.max(role);
        }
    }

    let mut excluded: Vec<ExclusionGroup> = groups
        .into_iter()
        .map(
            |((code, subject), (count, severity, override_role))| ExclusionGroup {
                code,
                count,
                severity,
                override_role,
                subject,
            },
        )
        .collect();
    excluded.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.code.cmp(&b.code)));

    let mut unblock: Vec<UnblockView> = unlocks
        .into_iter()
        .map(|(key, (count, role))| {
            let is_attributes = key.iter().all(|(kind, _)| kind == "attribute");
            UnblockView {
                relax: key
                    .into_iter()
                    .map(|(kind, name)| RelaxItem { kind, name, role })
                    .collect(),
                count,
                is_attributes,
            }
        })
        .collect();
    unblock.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| a.relax.len().cmp(&b.relax.len()))
    });

    BreakdownView {
        evaluated: ranked.len(),
        passing,
        excluded,
        unblock,
        earliest_release: earliest,
    }
}

/// Which of several walls to name when a bed hits more than one.
///
/// Occupancy first: it is the reason that clears itself, and the one a
/// coordinator can chase by pushing a discharge. Decommissioned hardware is
/// the least useful thing to hear about, so it goes last.
fn wall_priority(code: &str) -> u8 {
    match code {
        "bed_occupied" => 0,
        "bed_blocked" => 1,
        "room_full" => 2,
        _ => 3,
    }
}

/// A named parameter off a check.
fn param<'a>(check: &'a pm_core::rules::Check, key: &str) -> Option<&'a str> {
    check
        .params
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

/// The candidate view of one bed over a window.
///
/// The single definition of "this bed, over this interval": the room's
/// occupants, and the stays and blocks that overlap. `propose` and the
/// availability re-check both go through it.
pub(crate) fn candidate_for<'a>(
    snap: &'a Snapshot,
    bed_id: Uuid,
    window: TimeRange,
) -> Option<RoomCandidate<'a>> {
    let bed = snap.beds.get(&bed_id)?;
    let room = snap.rooms.get(&bed.room_id)?;
    let unit = snap.units.get(&room.unit_id)?;
    Some(RoomCandidate {
        bed,
        room,
        unit,
        grade: snap.grade_of_bed(bed.id),
        occupants: snap.room_occupants(room.id, &window, None),
        bed_stays: snap
            .stays_on_bed(bed.id)
            .into_iter()
            .filter(|s| s.occupancy().overlaps(&window))
            .collect(),
        bed_blocks: snap
            .blocks_on_bed(bed.id)
            .into_iter()
            .filter(|b| b.range().overlaps(&window))
            .collect(),
    })
}

#[derive(sqlx::FromRow)]
struct RequestRow {
    id: Uuid,
    requester_id: Uuid,
    origin_unit_id: Uuid,
    patient_id: Uuid,
    required_grade: i16,
    needed_at: DateTime<Utc>,
    needed_until: Option<DateTime<Utc>>,
    reason: Option<String>,
    status: String,
    due_at: Option<DateTime<Utc>>,
    display_name: String,
    patient_name: String,
    required_attrs: serde_json::Value,
    preferred_attrs: serde_json::Value,
    preset_code: Option<String>,
}

#[derive(sqlx::FromRow)]
struct ProposalRow {
    id: Uuid,
    bed_id: Uuid,
    grade: i16,
    score: i32,
}

#[derive(sqlx::FromRow)]
struct ProposalOwnerRow {
    bed_id: Uuid,
    grade: i16,
}

async fn load_request(state: &AppState, id: Uuid) -> ApiResult<RequestRow> {
    let row: Option<RequestRow> = sqlx::query_as(
        "SELECT r.id, r.requester_id, r.origin_unit_id, r.patient_id, r.required_grade, r.needed_at, r.needed_until,
                r.reason, r.status, r.due_at, u.display_name,
                p.first_name || ' ' || p.last_name AS patient_name,
                r.required_attrs, r.preferred_attrs, r.preset_code
           FROM bed_requests r
           JOIN users u ON u.id = r.requester_id
           JOIN patients p ON p.id = r.patient_id
          WHERE r.id = $1",
    )
    .bind(id)
    .fetch_optional(&state.pool)
    .await?;

    ApiError::required(row, "request")
}
