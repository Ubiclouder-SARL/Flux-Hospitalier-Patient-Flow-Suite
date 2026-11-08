//! Patient records. Non-clinical only.

use std::str::FromStr;

use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use pm_core::model::Sex;
use pm_core::types::CalDate;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list).post(create))
        .route("/{id}", get(one))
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

async fn list(
    State(state): State<AppState>,
    _user: AuthUser,
    Query(q): Query<ListQuery>,
) -> ApiResult<Json<Vec<PatientView>>> {
    let snap = crate::loader::Snapshot::load(&state.pool).await?;
    let now = chrono::Utc::now();
    let limit = q.limit.unwrap_or(200).clamp(1, 1000) as usize;

    let mut out: Vec<PatientView> = Vec::new();
    for patient in snap.patients.values() {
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
                patient.first_name, patient.last_name, patient.external_ref,
                band.map(|b| b.code.clone()).unwrap_or_default()
            )
            .to_lowercase();
            if !hay.contains(&needle) {
                continue;
            }
        }

        let current_bed = snap
            .stays
            .iter()
            .find(|s| s.patient_id == patient.id && s.status == pm_core::model::StayStatus::Active)
            .map(|s| s.bed_id);

        out.push(PatientView {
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
        });

        if out.len() >= limit {
            break;
        }
    }

    out.sort_by(|a, b| a.last_name.cmp(&b.last_name).then(a.first_name.cmp(&b.first_name)));
    Ok(Json(out))
}

async fn one(State(state): State<AppState>, _user: AuthUser, Path(id): Path<Uuid>) -> ApiResult<Json<PatientView>> {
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

    state
        .hub
        .publish(crate::ws::WsEvent::new(crate::modules::topics::PATIENT_CHANGED, serde_json::json!({})));

    Ok(Json(serde_json::json!({ "ok": true })))
}

fn sex_str(sex: Sex) -> &'static str {
    match sex {
        Sex::Female => "female",
        Sex::Male => "male",
        Sex::Other => "other",
    }
}
