//! The form engine: dynamic, data-driven fiches.
//!
//! A template is a JSON schema (sections + typed fields + a scoring block);
//! a response is a set of answers plus the score computed from that schema.
//! One renderer and one scorer serve every form the hospital, the EHPAD or the
//! autism federation invents, because the form lives in the data, not the code.
//!
//! Two rules make this safe to run on real records:
//!
//!   * Publishing is versioned. You never edit a live form in place; you
//!     publish version N+1. `form_templates_one_active` keeps exactly one
//!     active version per (code, industry).
//!   * Responses snapshot. A submitted response copies the template's schema
//!     into itself, so the form can be retired tomorrow and the answer still
//!     renders and scores exactly as it did today. The crisis report reads the
//!     response's own schema, never a join to a moving target.

use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use pm_core::rules::Role;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/forms/templates", get(list_templates))
        .route("/forms/templates/{id}", get(get_template))
        .route("/forms/templates", post(create_template))
        .route("/forms/templates/{id}/activate", post(activate_template))
        .route(
            "/forms/responses",
            get(list_responses).post(submit_response),
        )
}

// ---------------------------------------------------------------------------
// Scoring
// ---------------------------------------------------------------------------

/// Compute a response's score and band from its template's `scoring` block.
///
/// The model is deliberately small and data-driven: `scoring.fields` names the
/// answer keys to sum (each answer is already the point value — a Braden
/// subscale of 3 contributes 3), and `scoring.bands` maps the total to a
/// label. A template with no `scoring` block yields no score, which is how a
/// plain intake form differs from a scale.
///
/// Returns `(score, band)`. The score is present if at least one scored field
/// was answered; the band is present only if the total falls in a defined band.
pub fn compute_score(schema: &Value, answers: &Value) -> (Option<f64>, Option<String>) {
    let Some(scoring) = schema.get("scoring") else {
        return (None, None);
    };
    let Some(fields) = scoring.get("fields").and_then(|f| f.as_array()) else {
        return (None, None);
    };

    let mut total = 0.0;
    let mut any = false;
    for f in fields {
        if let Some(key) = f.as_str() {
            if let Some(v) = answers.get(key).and_then(|v| v.as_f64()) {
                total += v;
                any = true;
            }
        }
    }
    if !any {
        return (None, None);
    }

    let band = scoring
        .get("bands")
        .and_then(|b| b.as_array())
        .and_then(|bands| {
            bands.iter().find(|b| {
                let min = b.get("min").and_then(|m| m.as_f64()).unwrap_or(f64::MIN);
                let max = b.get("max").and_then(|m| m.as_f64()).unwrap_or(f64::MAX);
                total >= min && total <= max
            })
        })
        .and_then(|b| b.get("label").and_then(|l| l.as_str()))
        .map(str::to_owned);

    (Some(total), band)
}

// ---------------------------------------------------------------------------
// Crisis freeze
// ---------------------------------------------------------------------------

/// Is a plan blanc running? While one is, the active form versions are frozen:
/// two nurses filling the same fiche during a crisis must be filling the same
/// form, not two versions edited mid-event.
async fn crisis_active(pool: &sqlx::PgPool) -> ApiResult<bool> {
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM pb_activations WHERE status = 'active'")
        .fetch_one(pool)
        .await?;
    Ok(n > 0)
}

// ---------------------------------------------------------------------------
// Templates
// ---------------------------------------------------------------------------

#[derive(Serialize, sqlx::FromRow)]
struct TemplateView {
    id: Uuid,
    code: String,
    version: i32,
    industry: Option<String>,
    title: String,
    status: String,
    schema: Value,
}

#[derive(Deserialize)]
struct TemplateQuery {
    industry: Option<String>,
    code: Option<String>,
    /// "all" includes drafts and retired; default is active only.
    status: Option<String>,
}

async fn list_templates(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<TemplateQuery>,
) -> ApiResult<Json<Vec<TemplateView>>> {
    user.require(Role::Viewer)?;
    let show_all = q.status.as_deref() == Some("all");
    let rows = sqlx::query_as::<_, TemplateView>(
        "SELECT id, code, version, industry, title, status, schema \
           FROM form_templates \
          WHERE ($1::text IS NULL OR industry = $1) \
            AND ($2::text IS NULL OR code = $2) \
            AND ($3::bool OR status = 'active') \
          ORDER BY code, industry NULLS FIRST, version DESC",
    )
    .bind(q.industry.clone())
    .bind(q.code.clone())
    .bind(show_all)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(rows))
}

async fn get_template(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<TemplateView>> {
    user.require(Role::Viewer)?;
    let row = sqlx::query_as::<_, TemplateView>(
        "SELECT id, code, version, industry, title, status, schema FROM form_templates WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(&state.pool)
    .await?;
    ApiError::required(row, "form template").map(Json)
}

#[derive(Deserialize)]
struct CreateTemplateBody {
    code: String,
    industry: Option<String>,
    title: String,
    schema: Value,
}

/// Create a draft template. The version is the next integer for this
/// (code, industry); the author never picks it, so two people adding to the
/// same form cannot collide on a version number.
async fn create_template(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<CreateTemplateBody>,
) -> ApiResult<Json<TemplateView>> {
    user.require(Role::Admin)?;
    if body.code.trim().is_empty() || body.title.trim().is_empty() {
        return Err(ApiError::BadRequest(
            "a template needs a code and a title".into(),
        ));
    }
    if !body.schema.is_object() {
        return Err(ApiError::BadRequest(
            "the schema must be a JSON object".into(),
        ));
    }

    let mut tx = state.pool.begin().await?;
    let max: Option<i32> = sqlx::query_scalar(
        "SELECT max(version) FROM form_templates WHERE code = $1 AND industry IS NOT DISTINCT FROM $2",
    )
    .bind(body.code.trim())
    .bind(body.industry.clone())
    .fetch_optional(&mut *tx)
    .await?;
    let version = max.unwrap_or(0) + 1;
    let id = Uuid::now_v7();
    let row = sqlx::query_as::<_, TemplateView>(
        "INSERT INTO form_templates (id, code, version, industry, title, schema, status)
         VALUES ($1,$2,$3,$4,$5,$6,'draft')
         RETURNING id, code, version, industry, title, status, schema",
    )
    .bind(id)
    .bind(body.code.trim())
    .bind(version)
    .bind(body.industry.clone())
    .bind(body.title.trim())
    .bind(body.schema.clone())
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "form.template.created",
        "form_template",
        Some(id),
        serde_json::json!({ "code": body.code, "version": version }),
    )
    .await;
    Ok(Json(row))
}

/// Activate a draft: it becomes the live version, the previous active one of
/// the same (code, industry) is retired. Refused while a crisis is running —
/// the freeze that keeps the fiche stable through the event.
async fn activate_template(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<TemplateView>> {
    user.require(Role::Admin)?;
    if crisis_active(&state.pool).await? {
        return Err(ApiError::Conflict(
            "a plan blanc is running; form templates are frozen until it is lifted. \
             The active fiche must not change mid-crisis."
                .into(),
        ));
    }

    let tpl: Option<(String, Option<String>, String)> =
        sqlx::query_as("SELECT code, industry, status FROM form_templates WHERE id = $1")
            .bind(id)
            .fetch_optional(&state.pool)
            .await?;
    let (code, industry, status) = ApiError::required(tpl, "form template")?;
    if status != "draft" {
        return Err(ApiError::Conflict(format!(
            "only a draft can be activated; this template is `{status}`"
        )));
    }

    let mut tx = state.pool.begin().await?;
    sqlx::query(
        "UPDATE form_templates SET status = 'retired', updated_at = now()
          WHERE code = $1 AND industry IS NOT DISTINCT FROM $2 AND status = 'active'",
    )
    .bind(&code)
    .bind(industry.clone())
    .execute(&mut *tx)
    .await?;
    let row = sqlx::query_as::<_, TemplateView>(
        "UPDATE form_templates SET status = 'active', updated_at = now()
          WHERE id = $1
          RETURNING id, code, version, industry, title, status, schema",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "form.template.activated",
        "form_template",
        Some(id),
        serde_json::json!({ "code": code, "version": row.version }),
    )
    .await;
    Ok(Json(row))
}

// ---------------------------------------------------------------------------
// Responses
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct SubmitResponseBody {
    pub template_id: Uuid,
    pub patient_id: Option<Uuid>,
    pub stay_id: Option<Uuid>,
    pub activation_id: Option<Uuid>,
    pub answers: Value,
}

#[derive(Serialize)]
struct SubmitResponseResult {
    response_id: Uuid,
    score: Option<f64>,
    score_band: Option<String>,
}

/// Submit a filled fiche. The template's schema is copied into the response
/// and the score is computed from that copy, so the answer is self-contained.
async fn submit_response(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<SubmitResponseBody>,
) -> ApiResult<Json<SubmitResponseResult>> {
    user.require(Role::Viewer)?;
    if !body.answers.is_object() {
        return Err(ApiError::BadRequest("answers must be a JSON object".into()));
    }
    let tpl: Option<(String, i32, Value, String)> =
        sqlx::query_as("SELECT code, version, schema, status FROM form_templates WHERE id = $1")
            .bind(body.template_id)
            .fetch_optional(&state.pool)
            .await?;
    let (code, version, schema, status) = ApiError::required(tpl, "form template")?;
    if status == "retired" {
        return Err(ApiError::Conflict(
            "this template version is retired; use the active version".into(),
        ));
    }

    let (score, band) = compute_score(&schema, &body.answers);
    let rid = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO form_responses
            (id, template_id, template_code, template_version, template_schema,
             patient_id, stay_id, activation_id, answers, score, score_band, filled_by)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)",
    )
    .bind(rid)
    .bind(body.template_id)
    .bind(&code)
    .bind(version)
    .bind(schema.clone())
    .bind(body.patient_id)
    .bind(body.stay_id)
    .bind(body.activation_id)
    .bind(body.answers.clone())
    .bind(score)
    .bind(band.clone())
    .bind(user.id)
    .execute(&state.pool)
    .await?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "form.response.submitted",
        "form_response",
        Some(rid),
        serde_json::json!({ "template": code, "version": version, "score": score }),
    )
    .await;

    Ok(Json(SubmitResponseResult {
        response_id: rid,
        score,
        score_band: band,
    }))
}

#[derive(Serialize, sqlx::FromRow)]
struct ResponseView {
    id: Uuid,
    template_code: String,
    template_version: i32,
    patient_id: Option<Uuid>,
    patient_name: Option<String>,
    activation_id: Option<Uuid>,
    answers: Value,
    score: Option<f64>,
    score_band: Option<String>,
    filled_by_name: Option<String>,
    filled_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Deserialize)]
struct ResponseQuery {
    patient_id: Option<Uuid>,
    activation_id: Option<Uuid>,
}

async fn list_responses(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<ResponseQuery>,
) -> ApiResult<Json<Vec<ResponseView>>> {
    user.require(Role::Viewer)?;
    let rows = sqlx::query_as::<_, ResponseView>(
        "SELECT r.id, r.template_code, r.template_version, r.patient_id,
                (p.first_name || ' ' || p.last_name) AS patient_name,
                r.activation_id, r.answers, r.score, r.score_band,
                u.display_name AS filled_by_name, r.filled_at
           FROM form_responses r
           LEFT JOIN patients p ON p.id = r.patient_id
           LEFT JOIN users u ON u.id = r.filled_by
          WHERE ($1::uuid IS NULL OR r.patient_id = $1)
            AND ($2::uuid IS NULL OR r.activation_id = $2)
          ORDER BY r.filled_at DESC",
    )
    .bind(q.patient_id)
    .bind(q.activation_id)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(rows))
}
