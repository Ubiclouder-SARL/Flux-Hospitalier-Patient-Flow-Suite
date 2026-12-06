//! Patient records. Non-clinical only.

use std::collections::HashSet;
use std::str::FromStr;

use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use pm_core::model::{Patient, Sex};
use pm_core::types::CalDate;

use crate::api::board::visible_units;
use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list).post(create))
        // Registered before `/{id}` so the static segment wins over the
        // dynamic one: `/search` is a search, not a patient whose id is
        // literally "search".
        .route("/search", get(search))
        .route("/{id}", get(one).put(update).delete(remove))
        .route("/{id}/tags", post(set_tags))
}

#[derive(Debug, Deserialize)]
pub struct ListQuery {
    /// Matches the reference, the name, or a band code.
    pub q: Option<String>,
    pub band: Option<String>,
    pub sex: Option<String>,
    pub limit: Option<i64>,
}

#[derive(Serialize)]
pub struct PatientView {
    pub id: Uuid,
    pub external_ref: String,
    pub first_name: String,
    pub last_name: String,
    pub sex: String,
    pub birth_date: String,
    pub age: i32,
    pub band_code: Option<String>,
    pub band_label: Option<String>,
    pub specialty_id: Option<Uuid>,
    /// Ordered mobility scale — see `pm_core::mobility`.
    pub mobility_level: String,
    pub profile_tags: Vec<String>,
    pub phone: Option<String>,
    pub notes: Option<String>,
    pub current_bed: Option<Uuid>,
}

/// The patient directory, scoped to the caller's units.
///
/// This is the sibling of the `patients` export (§2 M4), and it now follows the
/// same rule: a coordinator scoped to CAR+MED browses the patients CAR+MED have
/// cared for, not the whole hospital's identity table. Admins and bed managers
/// (`visible_units` → `None`) see everyone, exactly as they always have.
///
/// **A patient with no stay in one of your units is not in this list** — which
/// deliberately includes a brand-new patient you are about to admit. That is the
/// point: the directory is a bounded browse, not a way to page through the
/// registry. Reaching someone outside your units is the separate, *audited*
/// [`search`] path below, and the admission picker uses it. Screen and export
/// agree again.
async fn list(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<ListQuery>,
) -> ApiResult<Json<Vec<PatientView>>> {
    let snap = crate::loader::Snapshot::load(&state.pool).await?;
    let now = chrono::Utc::now();
    let limit = q.limit.unwrap_or(200).clamp(1, 1000) as usize;

    let restrict = visible_units(&user).map(|units| patients_with_stay_in(&snap, &units));
    Ok(Json(collect_matches(
        &snap,
        now,
        &q,
        restrict.as_ref(),
        limit,
    )))
}

/// The cross-unit patient lookup, for the flows that must reach someone who is
/// *not* yet in the caller's units — admitting a new arrival, booking a
/// transport for a patient coming from elsewhere, opening a Plan Blanc fiche.
///
/// This is the one patient read that is **not** unit-scoped, and it is kept
/// narrow so that "not scoped" does not quietly mean "dump the registry":
///   * a concrete search term is required — a blank query is refused, so this is
///     a lookup, not an enumeration; you cannot call it and get everybody;
///   * the result is capped tighter than the directory;
///   * **every call is audited** with the term and the hit count.
///
/// That audit is the whole reason crossing units is acceptable here. The
/// directory is silently bounded — you simply do not see what is not yours. This
/// deliberately isn't bounded, so it is watched instead: an account that walks
/// the hospital name by name leaves a trail naming the account, the term and how
/// many it turned up, which is the accountability a bulk dump never gave.
async fn search(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<ListQuery>,
) -> ApiResult<Json<Vec<PatientView>>> {
    let term = q.q.clone().unwrap_or_default();
    ApiError::ensure(
        !term.trim().is_empty(),
        ApiError::BadRequest,
        "a search term is required — browse your own units' patients with GET /api/patients",
    )?;

    let snap = crate::loader::Snapshot::load(&state.pool).await?;
    let now = chrono::Utc::now();
    let limit = q.limit.unwrap_or(50).clamp(1, 200) as usize;

    let hits = collect_matches(&snap, now, &q, None, limit);

    crate::audit::record(
        &state.pool,
        Some(&user),
        "patient.search",
        "patient",
        None,
        serde_json::json!({ "q": term.trim(), "count": hits.len() }),
    )
    .await;

    Ok(Json(hits))
}

/// Applies the free-text / band / sex filters and the optional unit scope, and
/// returns the matching patients sorted by name. `restrict_to` is the set of
/// patient ids a scoped caller may see; `None` means unrestricted (an admin, a
/// bed manager, or the audited [`search`]). Both the directory and the lookup
/// run through here so the two can never drift on what counts as a match.
fn collect_matches(
    snap: &crate::loader::Snapshot,
    now: chrono::DateTime<chrono::Utc>,
    q: &ListQuery,
    restrict_to: Option<&HashSet<Uuid>>,
    limit: usize,
) -> Vec<PatientView> {
    let mut out: Vec<PatientView> = Vec::new();
    for patient in snap.patients.values() {
        if let Some(ids) = restrict_to {
            if !ids.contains(&patient.id) {
                continue;
            }
        }

        let band = snap.band_of_patient(patient, now);

        if let Some(band_filter) = &q.band {
            if band.map(|b| b.code.as_str()) != Some(band_filter.as_str()) {
                continue;
            }
        }
        if let Some(sex_filter) = &q.sex {
            let matches = match sex_filter.as_str() {
                "female" => patient.sex == Sex::Female,
                "male" => patient.sex == Sex::Male,
                "other" => patient.sex == Sex::Other,
                _ => true,
            };
            if !matches {
                continue;
            }
        }
        if let Some(needle) = &q.q {
            let needle = needle.to_lowercase();
            let hay = format!(
                "{} {} {} {}",
                patient.first_name,
                patient.last_name,
                patient.external_ref,
                band.map(|b| b.code.clone()).unwrap_or_default()
            )
            .to_lowercase();
            if !hay.contains(&needle) {
                continue;
            }
        }

        out.push(patient_view(snap, patient, now));

        if out.len() >= limit {
            break;
        }
    }

    out.sort_by(|a, b| {
        a.last_name
            .cmp(&b.last_name)
            .then(a.first_name.cmp(&b.first_name))
    });
    out
}

/// Patients that have a stay — any stay, any status, cancelled ones included —
/// in one of `units`. This is the same rule the `patients` export uses (§2 M4):
/// a person belongs in your file if they have ever been on one of your units'
/// books. A patient with no stay at all is therefore not here, which is why the
/// admission picker goes through [`search`] instead.
fn patients_with_stay_in(snap: &crate::loader::Snapshot, units: &[Uuid]) -> HashSet<Uuid> {
    snap.stays
        .iter()
        .filter(|s| units.contains(&s.unit_id))
        .map(|s| s.patient_id)
        .collect()
}

/// Builds the wire view of one patient: the stored fields plus the derived band
/// and, if they hold a bed right now, which one.
fn patient_view(
    snap: &crate::loader::Snapshot,
    patient: &Patient,
    now: chrono::DateTime<chrono::Utc>,
) -> PatientView {
    let band = snap.band_of_patient(patient, now);
    let current_bed = snap
        .stays
        .iter()
        .find(|s| s.patient_id == patient.id && s.status == pm_core::model::StayStatus::Active)
        .map(|s| s.bed_id);

    PatientView {
        id: patient.id,
        external_ref: patient.external_ref.clone(),
        first_name: patient.first_name.clone(),
        last_name: patient.last_name.clone(),
        sex: sex_str(patient.sex).to_owned(),
        birth_date: patient.birth_date.to_string(),
        age: pm_core::bands::age_at(patient.birth_date, crate::loader::Snapshot::caldate_of(now)),
        band_code: band.map(|b| b.code.clone()),
        band_label: band.map(|b| b.range_label()),
        specialty_id: patient.specialty_id,
        mobility_level: patient.mobility_level.as_str().to_owned(),
        profile_tags: patient.profile_tags.clone(),
        phone: patient.phone.clone(),
        notes: patient.notes.clone(),
        current_bed,
    }
}

/// Fetches one patient by id.
///
/// Deliberately **not** unit-scoped, and that is safe: the id is a UUIDv7, so
/// this is not an enumeration channel — you cannot walk it. You only ever hold
/// an id you obtained legitimately: from your own scoped [`list`], from an
/// audited [`search`], or from a stay/booking that already names the patient.
/// Scoping this read would break admission outright — you search for the new
/// arrival, the picker hands you their id, and then you could not open them. The
/// object-level checks that matter (may you act on *this* stay/bed/unit) live on
/// the write endpoints that consume the id, not here.
async fn one(
    State(state): State<AppState>,
    _user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<PatientView>> {
    let snap = crate::loader::Snapshot::load(&state.pool).await?;
    let now = chrono::Utc::now();
    let patient = ApiError::required(snap.patients.get(&id), "patient")?;
    let band = snap.band_of_patient(patient, now);
    let current_bed = snap
        .stays
        .iter()
        .find(|s| s.patient_id == id && s.status == pm_core::model::StayStatus::Active)
        .map(|s| s.bed_id);

    Ok(Json(PatientView {
        id: patient.id,
        external_ref: patient.external_ref.clone(),
        first_name: patient.first_name.clone(),
        last_name: patient.last_name.clone(),
        sex: sex_str(patient.sex).to_owned(),
        birth_date: patient.birth_date.to_string(),
        age: pm_core::bands::age_at(patient.birth_date, crate::loader::Snapshot::caldate_of(now)),
        band_code: band.map(|b| b.code.clone()),
        band_label: band.map(|b| b.range_label()),
        specialty_id: patient.specialty_id,
        mobility_level: patient.mobility_level.as_str().to_owned(),
        profile_tags: patient.profile_tags.clone(),
        phone: patient.phone.clone(),
        notes: patient.notes.clone(),
        current_bed,
    }))
}

#[derive(Deserialize)]
pub struct CreatePatient {
    pub external_ref: String,
    pub first_name: String,
    pub last_name: String,
    /// `female`, `male` or `other`
    pub sex: String,
    /// `YYYY-MM-DD`
    pub birth_date: String,
    pub specialty_id: Option<Uuid>,
    /// Ordered mobility scale. Defaults to `autonomous` so a caller that does
    /// not know about mobility still records something truthful.
    #[serde(default = "default_mobility")]
    pub mobility_level: String,
    #[serde(default)]
    pub profile_tags: Vec<String>,
    pub phone: Option<String>,
    pub notes: Option<String>,
}

fn default_mobility() -> String {
    pm_core::mobility::Mobility::Autonomous.as_str().to_owned()
}

async fn create(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<CreatePatient>,
) -> ApiResult<Json<PatientView>> {
    user.require(pm_core::rules::Role::UnitCoordinator)?;

    ApiError::ensure(
        !body.external_ref.trim().is_empty(),
        ApiError::BadRequest,
        "the reference is required",
    )?;
    ApiError::ensure(
        !body.first_name.trim().is_empty() && !body.last_name.trim().is_empty(),
        ApiError::BadRequest,
        "first name and last name are required",
    )?;

    let birth = CalDate::from_str(&body.birth_date)
        .map_err(|_| ApiError::BadRequest("birth_date must be YYYY-MM-DD".into()))?;

    let sex = match body.sex.as_str() {
        "female" => Sex::Female,
        "male" => Sex::Male,
        "other" => Sex::Other,
        other => {
            return Err(ApiError::BadRequest(format!(
                "`{other}` is not a valid sex; use female, male or other"
            )))
        }
    };

    let id = Uuid::now_v7();
    let mut tx = state.pool.begin().await?;

    // Validated rather than passed through: the column has a CHECK, and a bad
    // string arriving as a 500 from Postgres tells the caller nothing about
    // which of the five levels they meant.
    let mobility = pm_core::mobility::Mobility::parse(&body.mobility_level)
        .ok_or_else(|| ApiError::BadRequest("unknown mobility level".into()))?;

    sqlx::query(
        "INSERT INTO patients (id, external_ref, first_name, last_name, sex, birth_date, specialty_id, mobility_level, phone, notes)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
    )
    .bind(id)
    .bind(body.external_ref.trim())
    .bind(body.first_name.trim())
    .bind(body.last_name.trim())
    .bind(sex_str(sex))
    .bind(birth.naive())
    .bind(body.specialty_id)
    .bind(mobility.as_str())
    .bind(body.phone.clone())
    .bind(body.notes.clone())
    .execute(&mut *tx)
    .await
    .map_err(|e| match e {
        sqlx::Error::Database(db) if db.message().contains("unique") => {
            ApiError::Conflict("that reference is already used".into())
        }
        other => ApiError::Internal(other.to_string()),
    })?;

    for tag in &body.profile_tags {
        sqlx::query("INSERT INTO patient_profile_tags (patient_id, tag_code) VALUES ($1, $2)")
            .bind(id)
            .bind(tag)
            .execute(&mut *tx)
            .await?;
    }

    tx.commit().await?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "patient.created",
        "patient",
        Some(id),
        serde_json::json!({ "ref": body.external_ref, "band": body.birth_date }),
    )
    .await;

    let snap = crate::loader::Snapshot::load(&state.pool).await?;
    let now = chrono::Utc::now();
    let patient = ApiError::required(snap.patients.get(&id), "patient")?;
    let band = snap.band_of_patient(patient, now);

    Ok(Json(PatientView {
        id: patient.id,
        external_ref: patient.external_ref.clone(),
        first_name: patient.first_name.clone(),
        last_name: patient.last_name.clone(),
        sex: sex_str(patient.sex).to_owned(),
        birth_date: patient.birth_date.to_string(),
        age: pm_core::bands::age_at(patient.birth_date, crate::loader::Snapshot::caldate_of(now)),
        band_code: band.map(|b| b.code.clone()),
        band_label: band.map(|b| b.range_label()),
        specialty_id: patient.specialty_id,
        mobility_level: patient.mobility_level.as_str().to_owned(),
        profile_tags: patient.profile_tags.clone(),
        phone: patient.phone.clone(),
        notes: patient.notes.clone(),
        current_bed: None,
    }))
}

#[derive(Deserialize)]
pub struct TagsRequest {
    pub tags: Vec<String>,
}

async fn set_tags(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<TagsRequest>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(pm_core::rules::Role::UnitCoordinator)?;

    let mut tx = state.pool.begin().await?;
    sqlx::query("DELETE FROM patient_profile_tags WHERE patient_id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    for tag in &body.tags {
        sqlx::query("INSERT INTO patient_profile_tags (patient_id, tag_code) VALUES ($1, $2)")
            .bind(id)
            .bind(tag)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "patient.tags",
        "patient",
        Some(id),
        serde_json::json!({ "tags": body.tags }),
    )
    .await;

    state.hub.publish(crate::ws::WsEvent::new(
        crate::modules::topics::PATIENT_CHANGED,
        serde_json::json!({}),
    ));

    Ok(Json(serde_json::json!({ "ok": true })))
}

fn sex_str(sex: Sex) -> &'static str {
    match sex {
        Sex::Female => "female",
        Sex::Male => "male",
        Sex::Other => "other",
    }
}

// ---------------------------------------------------------------------------
// Correction and removal
// ---------------------------------------------------------------------------
//
// A name keyed wrong at the desk is not rare, and until now there was no
// way to fix one through the API at all — live with it, or open a psql
// session against the ward's database by hand.
//
// Two rules carry over from everywhere else here.
//
// **An omitted field preserves what is stored.** A form that posts only
// the two boxes it happened to show must not blank the phone number it
// never rendered.
//
// **`sex` and `birth_date` are frozen while the patient holds a bed.**
// Both drive eligibility — sex against the room's policy, birth_date
// through the age band against what the unit admits — so a patient whose
// recorded sex changes mid-stay can end up sitting in a room the rules now
// say they could never have entered, with nothing on screen flagging it.
// The refusal is against a *different* value, not against the field merely
// being present: re-sending what the server already has has to stay legal,
// or replaying an export of this very record would fail on its own data.

#[derive(Deserialize)]
pub struct UpdatePatient {
    pub external_ref: Option<String>,
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    /// `female`, `male` or `other`. Frozen while a stay is planned or active.
    pub sex: Option<String>,
    /// `YYYY-MM-DD`. Frozen while a stay is planned or active.
    pub birth_date: Option<String>,
    /// `null` clears the specialty, leaving it out keeps it.
    #[serde(default, deserialize_with = "crate::api::clearable")]
    pub specialty_id: Option<Option<Uuid>>,
    pub mobility_level: Option<String>,
    /// Replaces the whole set, exactly as `POST /{id}/tags` does.
    pub profile_tags: Option<Vec<String>>,
    /// `null` clears, absent keeps — same reason as the grade override.
    #[serde(default, deserialize_with = "crate::api::clearable")]
    pub phone: Option<Option<String>>,
    #[serde(default, deserialize_with = "crate::api::clearable")]
    pub notes: Option<Option<String>>,
}

fn parse_sex(raw: &str) -> Result<Sex, ApiError> {
    match raw {
        "female" => Ok(Sex::Female),
        "male" => Ok(Sex::Male),
        "other" => Ok(Sex::Other),
        other => Err(ApiError::BadRequest(format!(
            "`{other}` is not a valid sex; use female, male or other"
        ))),
    }
}

fn non_blank(raw: &str, what: &str) -> Result<String, ApiError> {
    let t = raw.trim();
    ApiError::ensure(
        !t.is_empty(),
        ApiError::BadRequest,
        format!("{what} cannot be blank"),
    )?;
    Ok(t.to_string())
}

async fn update(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<UpdatePatient>,
) -> ApiResult<Json<PatientView>> {
    user.require(pm_core::rules::Role::UnitCoordinator)?;

    let snap = crate::loader::Snapshot::load(&state.pool).await?;
    let cur = ApiError::required(snap.patients.get(&id), "patient")?.clone();

    let booked: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM stays WHERE patient_id = $1 AND status IN ('planned','active')",
    )
    .bind(id)
    .fetch_one(&state.pool)
    .await?;

    let external_ref = match &body.external_ref {
        Some(raw) => non_blank(raw, "the reference")?,
        None => cur.external_ref.clone(),
    };
    let first_name = match &body.first_name {
        Some(raw) => non_blank(raw, "first name")?,
        None => cur.first_name.clone(),
    };
    let last_name = match &body.last_name {
        Some(raw) => non_blank(raw, "last name")?,
        None => cur.last_name.clone(),
    };

    let sex = match &body.sex {
        Some(raw) => {
            let s = parse_sex(raw)?;
            ApiError::ensure(
                booked == 0 || s == cur.sex,
                ApiError::Conflict,
                format!(
                    "{booked} séjour(s) sont posés sur ce patient : le sexe ne change pas \
                     tant qu'il occupe un lit"
                ),
            )?;
            s
        }
        None => cur.sex,
    };

    let birth_date = match &body.birth_date {
        Some(raw) => {
            let d = CalDate::from_str(raw)
                .map_err(|_| ApiError::BadRequest("birth_date must be YYYY-MM-DD".into()))?;
            ApiError::ensure(
                booked == 0 || d == cur.birth_date,
                ApiError::Conflict,
                format!(
                    "{booked} séjour(s) sont posés sur ce patient : la date de naissance \
                     change pas tant qu'il occupe un lit — elle pilote la tranche d'âge et \
                     donc ce que l'unité admet"
                ),
            )?;
            d
        }
        None => cur.birth_date,
    };

    let mobility = match &body.mobility_level {
        Some(raw) => pm_core::mobility::Mobility::parse(raw)
            .ok_or_else(|| ApiError::BadRequest("unknown mobility level".into()))?,
        None => cur.mobility_level,
    };

    // These three are nullable, which is where the trap is. Resolving them
    // straight from the body with `.flatten()` collapses "absent" and
    // `null` back into the same `None`, and both write NULL — so leaving
    // `phone` out of a PUT would wipe a number that was already there.
    // Same shape as every field above: absent keeps, `null` clears.
    let specialty = match &body.specialty_id {
        Some(inner) => inner.clone(),
        None => cur.specialty_id,
    };
    let phone = match &body.phone {
        Some(inner) => inner.clone(),
        None => cur.phone.clone(),
    };
    let notes = match &body.notes {
        Some(inner) => inner.clone(),
        None => cur.notes.clone(),
    };

    let mut tx = state.pool.begin().await?;
    sqlx::query(
        "UPDATE patients SET external_ref = $2, first_name = $3, last_name = $4, sex = $5,
                birth_date = $6, specialty_id = $7, mobility_level = $8, phone = $9, notes = $10
         WHERE id = $1",
    )
    .bind(id)
    .bind(&external_ref)
    .bind(&first_name)
    .bind(&last_name)
    .bind(sex_str(sex))
    .bind(birth_date.naive())
    .bind(specialty)
    .bind(mobility.as_str())
    .bind(&phone)
    .bind(&notes)
    .execute(&mut *tx)
    .await
    .map_err(|e| match &e {
        sqlx::Error::Database(db) if db.message().contains("unique") => {
            ApiError::Conflict("that reference is already used".into())
        }
        other => ApiError::Internal(other.to_string()),
    })?;

    if let Some(tags) = &body.profile_tags {
        sqlx::query("DELETE FROM patient_profile_tags WHERE patient_id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        for tag in tags {
            sqlx::query("INSERT INTO patient_profile_tags (patient_id, tag_code) VALUES ($1, $2)")
                .bind(id)
                .bind(tag)
                .execute(&mut *tx)
                .await?;
        }
    }
    tx.commit().await?;

    // A cleared field is the one an audit loses most easily: the row reads
    // null whether it was just removed or never held anything, so unless
    // the write itself says so, nobody downstream can tell that a phone
    // number or a clinical note was deliberately taken away.
    let mut cleared: Vec<&str> = Vec::new();
    if matches!(body.phone, Some(None)) {
        cleared.push("phone");
    }
    if matches!(body.notes, Some(None)) {
        cleared.push("notes");
    }
    if matches!(body.specialty_id, Some(None)) {
        cleared.push("specialty_id");
    }
    let mut payload = serde_json::Map::new();
    payload.insert("ref".into(), serde_json::json!(external_ref));
    payload.insert(
        "sex_changed".into(),
        serde_json::json!(body.sex.is_some() && sex != cur.sex),
    );
    payload.insert(
        "birth_changed".into(),
        serde_json::json!(body.birth_date.is_some() && birth_date != cur.birth_date),
    );
    payload.insert("booked".into(), serde_json::json!(booked));
    if !cleared.is_empty() {
        payload.insert("cleared".into(), serde_json::json!(cleared));
    }
    crate::audit::record(
        &state.pool,
        Some(&user),
        "patient.updated",
        "patient",
        Some(id),
        serde_json::Value::Object(payload),
    )
    .await;

    state.hub.publish(crate::ws::WsEvent::new(
        crate::modules::topics::PATIENT_CHANGED,
        serde_json::json!({}),
    ));

    let snap = crate::loader::Snapshot::load(&state.pool).await?;
    let now = chrono::Utc::now();
    let patient = ApiError::required(snap.patients.get(&id), "patient")?;
    let band = snap.band_of_patient(patient, now);
    let current_bed = snap
        .stays
        .iter()
        .find(|s| s.patient_id == id && s.status == pm_core::model::StayStatus::Active)
        .map(|s| s.bed_id);

    Ok(Json(PatientView {
        id: patient.id,
        external_ref: patient.external_ref.clone(),
        first_name: patient.first_name.clone(),
        last_name: patient.last_name.clone(),
        sex: sex_str(patient.sex).to_owned(),
        birth_date: patient.birth_date.to_string(),
        age: pm_core::bands::age_at(patient.birth_date, crate::loader::Snapshot::caldate_of(now)),
        band_code: band.map(|b| b.code.clone()),
        band_label: band.map(|b| b.range_label()),
        specialty_id: patient.specialty_id,
        mobility_level: patient.mobility_level.as_str().to_owned(),
        profile_tags: patient.profile_tags.clone(),
        phone: patient.phone.clone(),
        notes: patient.notes.clone(),
        current_bed,
    }))
}

async fn remove(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(pm_core::rules::Role::Admin)?;

    // Deleting a patient is not deleting a row. `patients` heads a cascade
    // that reaches into every module this person touched — stays, movements,
    // meal orders, visits, transport requests, service bookings and rental
    // loans all hang off `patient_id` with `ON DELETE CASCADE`. One click
    // erases the whole recorded existence of a human being across seven
    // tables, and there is no undo and no recycle bin.
    //
    // So the answer is no for anyone who has ever been admitted. What this
    // endpoint is actually for is the duplicate keyed at the desk five
    // minutes ago that never went anywhere — and that one has no stays, no
    // meals and no visits, and goes cleanly.
    //
    // A real purge is a data-retention decision: dated, deliberate,
    // admin-only, and audited in its own right. It does not belong behind a
    // button on a list row.
    let counts: (i64, i64, i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT
           (SELECT count(*) FROM stays WHERE patient_id = $1),
           (SELECT count(*) FROM movements WHERE patient_id = $1),
           (SELECT count(*) FROM meal_orders WHERE patient_id = $1),
           (SELECT count(*) FROM visits WHERE patient_id = $1),
           (SELECT count(*) FROM transport_requests WHERE patient_id = $1),
           (SELECT count(*) FROM service_bookings WHERE patient_id = $1),
           (SELECT count(*) FROM rental_loans WHERE patient_id = $1)",
    )
    .bind(id)
    .fetch_one(&state.pool)
    .await?;
    let pieces: [(&str, i64); 7] = [
        ("séjour(s)", counts.0),
        ("mouvement(s)", counts.1),
        ("commande(s) de repas", counts.2),
        ("visite(s)", counts.3),
        ("transport(s)", counts.4),
        ("réservation(s) de service", counts.5),
        ("prêt(s)", counts.6),
    ];
    let total: i64 = pieces.iter().map(|(_, n)| *n).sum();
    ApiError::ensure(
        total == 0,
        ApiError::Conflict,
        format!(
            "ce patient a un historique : {}. La suppression emporterait tout cela en cascade. \
             Un patient qui a été admis ne se supprime pas d'ici.",
            pieces
                .iter()
                .filter(|(_, n)| *n > 0)
                .map(|(k, n)| format!("{n} {k}"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    )?;

    // Read the reference before the row goes: an audit line that says a
    // patient was deleted without saying which one is not much of a record.
    let ident: Option<(String,)> =
        sqlx::query_as("SELECT external_ref FROM patients WHERE id = $1")
            .bind(id)
            .fetch_optional(&state.pool)
            .await?;
    let external_ref = ApiError::required(ident, "patient")?.0;

    let res = sqlx::query("DELETE FROM patients WHERE id = $1")
        .bind(id)
        .execute(&state.pool)
        .await?;
    ApiError::ensure(
        res.rows_affected() > 0,
        ApiError::NotFound,
        "patient not found",
    )?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "patient.deleted",
        "patient",
        Some(id),
        serde_json::json!({ "external_ref": external_ref }),
    )
    .await;

    state.hub.publish(crate::ws::WsEvent::new(
        crate::modules::topics::PATIENT_CHANGED,
        serde_json::json!({}),
    ));

    Ok(Json(serde_json::json!({ "ok": true })))
}
