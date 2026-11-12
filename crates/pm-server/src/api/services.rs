//! C5 · Services, including the rental / prêt pool.
//!
//! Two things live here that look alike and are not. A **booking** is an
//! appointment — the hairdresser at ten. A **loan** is custody — the TV in
//! room 214 belongs to us and somebody has to give it back.
//!
//! The loan cycle is deliberately money-free. `state` answers who holds what and
//! whether it came back; rates, deposits and the finance export are a decision
//! on top of a working cycle, not a precondition for one. The single most
//! valuable thing this module does is raise "this patient is leaving and still
//! has a fridge" at the discharge screen, because an unrecovered TV costs more
//! than the module it took to track it.
//!
//! Rented items are a *subset* of the asset register, not a second register.
//! A rented fridge and a broken bed frame are both things we own, and both
//! belong on the same maintenance surface.

use axum::extract::{Path, Query, State};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::api::rounds::publish;
use crate::api::{parse_time, parse_time_end};
use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

const MODULE: &str = "services";

pub fn routes() -> Router<AppState> {
    Router::new()
        // Providers (prestataires), the weekly window and the multi-day series
        // live in their own file but share this module's prefix and grant.
        .merge(crate::api::providers::routes())
        .route("/catalog", get(list_catalog).post(create_item))
        .route("/bookings", get(list_bookings).post(create_booking))
        .route("/bookings/{id}/status", post(booking_status))
        .route("/loans", get(list_loans).post(lend))
        .route("/loans/{id}/return", post(return_loan))
        .route("/loans/pending-discharge", get(pending_discharge))
        .route("/pool", get(pool).post(add_device))
        .route("/pool/{id}", patch(update_device))
        .route("/pool/{id}/retire", post(retire_device))
}

// ---------------------------------------------------------------------------
// Catalogue
// ---------------------------------------------------------------------------

#[derive(Serialize)]
pub struct CatalogItem {
    pub id: Uuid,
    pub code: String,
    pub label: String,
    pub category: String,
    pub provider: String,
    pub duration_min: i32,
    pub is_active: bool,
    /// How many are booked today. A rentable line with zero free units should
    /// not be offered again until one comes back.
    pub booked_today: i64,
}

async fn list_catalog(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<Vec<CatalogItem>>> {
    crate::modules::require(&user, MODULE)?;
    let today_start = Utc::now()
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .unwrap()
        .and_utc();

    let rows: Vec<(Uuid, String, String, String, String, i32, bool, i64)> = sqlx::query_as(
        "SELECT s.id, s.code, s.label, s.category, s.provider, s.duration_min, s.is_active,
                (SELECT count(*) FROM service_bookings b
                  WHERE b.item_id = s.id AND b.scheduled_at >= $1
                    AND b.status IN ('booked','confirmed')) AS booked_today
           FROM service_items s ORDER BY s.category, s.label",
    )
    .bind(today_start)
    .fetch_all(&state.pool)
    .await?;

    Ok(Json(
        rows.into_iter()
            .map(
                |(id, code, label, category, provider, duration_min, is_active, booked_today)| {
                    CatalogItem {
                        id,
                        code,
                        label,
                        category,
                        provider,
                        duration_min,
                        is_active,
                        booked_today,
                    }
                },
            )
            .collect(),
    ))
}

#[derive(Deserialize)]
pub struct CreateItem {
    pub code: String,
    pub label: String,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub provider: Option<String>,
    pub duration_min: Option<i32>,
}

async fn create_item(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<CreateItem>,
) -> ApiResult<Json<serde_json::Value>> {
    crate::modules::require(&user, MODULE)?;
    let category = body.category.unwrap_or_else(|| "other".into());
    let provider = body.provider.unwrap_or_else(|| "internal".into());
    ApiError::ensure(
        matches!(
            category.as_str(),
            "grooming" | "wellness" | "rental" | "other"
        ),
        ApiError::BadRequest,
        "unknown service category",
    )?;
    ApiError::ensure(
        matches!(provider.as_str(), "internal" | "external"),
        ApiError::BadRequest,
        "provider is internal or external",
    )?;

    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO service_items (id, code, label, category, provider, duration_min, is_active)
         VALUES ($1,$2,$3,$4,$5,$6,true)
         ON CONFLICT (code) DO UPDATE SET label = EXCLUDED.label,
            category = EXCLUDED.category, provider = EXCLUDED.provider,
            duration_min = EXCLUDED.duration_min, is_active = true",
    )
    .bind(id)
    .bind(body.code.trim())
    .bind(body.label.trim())
    .bind(&category)
    .bind(&provider)
    .bind(body.duration_min.unwrap_or(30))
    .execute(&state.pool)
    .await?;

    publish(&state, MODULE, "catalog.changed", id);
    Ok(Json(serde_json::json!({ "id": id })))
}

// ---------------------------------------------------------------------------
// Bookings
// ---------------------------------------------------------------------------

#[derive(Serialize)]
pub struct BookingView {
    pub id: Uuid,
    pub item_id: Uuid,
    pub item_label: String,
    pub item_code: String,
    pub category: String,
    pub stay_id: Option<Uuid>,
    pub patient_id: Uuid,
    pub patient_name: String,
    pub unit_id: Option<Uuid>,
    pub unit_name: Option<String>,
    pub room_label: Option<String>,
    pub bed_label: Option<String>,
    pub scheduled_at: DateTime<Utc>,
    pub status: String,
    pub note: Option<String>,
}

#[derive(Deserialize)]
pub struct BookingQuery {
    pub from: Option<String>,
    pub to: Option<String>,
    pub unit: Option<Uuid>,
    pub status: Option<String>,
    pub category: Option<String>,
}

const BOOKING_SELECT: &str = "
    SELECT b.id, b.item_id, s.label AS item_label, s.code AS item_code, s.category,
           b.stay_id, b.patient_id, p.first_name || ' ' || p.last_name AS patient_name,
           b.unit_id, u.name AS unit_name, r.label AS room_label, b2.label AS bed_label,
           b.scheduled_at, b.status, b.note
      FROM service_bookings b
      JOIN service_items s ON s.id = b.item_id
      JOIN patients p ON p.id = b.patient_id
      LEFT JOIN units u ON u.id = b.unit_id
      LEFT JOIN beds b2 ON b2.id = b.bed_id
      LEFT JOIN rooms r ON r.id = b2.room_id";

async fn list_bookings(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<BookingQuery>,
) -> ApiResult<Json<Vec<BookingView>>> {
    crate::modules::require(&user, MODULE)?;
    let scope = user.module_units(MODULE);
    let from = q.from.as_ref().map(|s| parse_time(s)).transpose()?;
    let to = q.to.as_ref().map(|s| parse_time_end(s)).transpose()?;

    let statuses: Vec<&str> = q
        .status
        .as_deref()
        .map(|s| {
            s.split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_else(|| vec!["booked", "confirmed"]);

    let rows = sqlx::query_as::<_, BookingRow>(sqlx::AssertSqlSafe(format!(
        "{BOOKING_SELECT}
      WHERE b.status = ANY($1)
        AND ($2::timestamptz IS NULL OR b.scheduled_at >= $2)
        AND ($3::timestamptz IS NULL OR b.scheduled_at <= $3)
        AND ($4::uuid IS NULL OR b.unit_id = $4)
        AND ($5::text IS NULL OR s.category = $5)
        AND ($6::uuid[] IS NULL OR b.unit_id IS NULL OR b.unit_id = ANY($6))
      ORDER BY b.scheduled_at
      LIMIT 400"
    )))
    .bind(&statuses)
    .bind(from)
    .bind(to)
    .bind(q.unit)
    .bind(q.category.clone())
    .bind(scope)
    .fetch_all(&state.pool)
    .await?;

    Ok(Json(rows.into_iter().map(to_booking).collect()))
}

pub(crate) fn to_booking(r: BookingRow) -> BookingView {
    BookingView {
        id: r.id,
        item_id: r.item_id,
        item_label: r.item_label,
        item_code: r.item_code,
        category: r.category,
        stay_id: r.stay_id,
        patient_id: r.patient_id,
        patient_name: r.patient_name,
        unit_id: r.unit_id,
        unit_name: r.unit_name,
        room_label: r.room_label,
        bed_label: r.bed_label,
        scheduled_at: r.scheduled_at,
        status: r.status,
        note: r.note,
    }
}

#[derive(Deserialize)]
pub struct CreateBooking {
    pub item_id: Uuid,
    pub patient_id: Uuid,
    pub stay_id: Option<Uuid>,
    pub scheduled_at: String,
    pub unit_id: Option<Uuid>,
    pub room_id: Option<Uuid>,
    pub bed_id: Option<Uuid>,
    pub note: Option<String>,
}

async fn create_booking(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<CreateBooking>,
) -> ApiResult<Json<BookingView>> {
    crate::modules::require(&user, MODULE)?;
    let when = parse_time(&body.scheduled_at)?;

    // A rental is not an appointment. It has no time slot and no provider
    // showing up; sending it to a barber's calendar is how a fridge ends up
    // booked for half an hour.
    let item: Option<(String, String, bool)> =
        sqlx::query_as("SELECT code, category, is_active FROM service_items WHERE id = $1")
            .bind(body.item_id)
            .fetch_optional(&state.pool)
            .await?;
    let (code, category, active) = ApiError::required(item, "service item")?;
    ApiError::ensure(active, ApiError::Conflict, "that service is not active")?;
    ApiError::ensure(
        category != "rental",
        ApiError::BadRequest,
        format!("`{code}` is a rental — use the loan endpoint, not a booking"),
    )?;

    // The stay is where the location actually comes from when we have one.
    let stay: Option<(Uuid, Option<Uuid>, Option<Uuid>, Option<Uuid>)> = sqlx::query_as(
        "SELECT s.patient_id, s.unit_id, s.bed_id, b.room_id
           FROM stays s LEFT JOIN beds b ON b.id = s.bed_id WHERE s.id = $1",
    )
    .bind(body.stay_id)
    .fetch_optional(&state.pool)
    .await?;

    let patient_id = stay.as_ref().map(|(p, ..)| *p).unwrap_or(body.patient_id);
    let unit_id = body
        .unit_id
        .or_else(|| stay.as_ref().and_then(|(_, u, ..)| *u));
    let bed_id = body
        .bed_id
        .or_else(|| stay.as_ref().and_then(|(_, _, b, _)| *b));
    let room_id = body
        .room_id
        .or_else(|| stay.as_ref().and_then(|(_, _, _, r)| *r));

    if let Some(u) = unit_id {
        ApiError::ensure(
            user.can_access_unit_in(MODULE, u),
            ApiError::Forbidden,
            "that patient is outside your assigned units",
        )?;
    }

    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO service_bookings (id, item_id, stay_id, patient_id, unit_id, room_id,
                                     bed_id, scheduled_at, status, note)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,'booked',$9)",
    )
    .bind(id)
    .bind(body.item_id)
    .bind(body.stay_id)
    .bind(patient_id)
    .bind(unit_id)
    .bind(room_id)
    .bind(bed_id)
    .bind(when)
    .bind(body.note.clone())
    .execute(&state.pool)
    .await?;

    publish(&state, MODULE, "booking.created", id);
    let row = load_booking(&state.pool, id).await?;
    Ok(Json(to_booking(row)))
}

#[derive(Deserialize)]
pub struct StatusBody {
    pub status: String,
}

async fn booking_status(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<StatusBody>,
) -> ApiResult<Json<serde_json::Value>> {
    crate::modules::require(&user, MODULE)?;
    ApiError::ensure(
        matches!(
            body.status.as_str(),
            "booked" | "confirmed" | "done" | "cancelled" | "no_show"
        ),
        ApiError::BadRequest,
        "unknown booking status",
    )?;

    sqlx::query("UPDATE service_bookings SET status = $1 WHERE id = $2")
        .bind(&body.status)
        .bind(id)
        .execute(&state.pool)
        .await?;

    publish(&state, MODULE, "booking.updated", id);
    Ok(Json(
        serde_json::json!({ "ok": true, "status": body.status }),
    ))
}

// ---------------------------------------------------------------------------
// Rental loans
// ---------------------------------------------------------------------------

#[derive(Serialize)]
pub struct LoanView {
    pub id: Uuid,
    pub asset_id: Uuid,
    pub asset_label: String,
    pub asset_kind: String,
    pub stay_id: Option<Uuid>,
    pub patient_id: Uuid,
    pub patient_name: String,
    pub unit_id: Option<Uuid>,
    pub unit_name: Option<String>,
    pub room_label: Option<String>,
    pub state: String,
    pub lent_at: DateTime<Utc>,
    pub due_at: Option<DateTime<Utc>>,
    pub returned_at: Option<DateTime<Utc>>,
    pub lent_by: Option<String>,
    pub returned_by: Option<String>,
    pub note: Option<String>,
    /// Days past due, zero when on time. The finance-adjacent number that is not
    /// money: how long we have been waiting for this back.
    pub days_overdue: i64,
}

#[derive(Deserialize)]
pub struct LoanQuery {
    pub state: Option<String>,
    pub unit: Option<Uuid>,
    pub stay: Option<Uuid>,
    pub limit: Option<i64>,
}

const LOAN_SELECT: &str = "
    SELECT l.id, l.asset_id, a.label AS asset_label, a.kind AS asset_kind,
           l.stay_id, l.patient_id, p.first_name || ' ' || p.last_name AS patient_name,
           COALESCE(l.unit_id, br.unit_id) AS unit_id, u.name AS unit_name,
           COALESCE(r.label, br.label) AS room_label,
           l.lent_at, l.due_at, l.returned_at, l.note,
           lb.display_name AS lent_by, rb.display_name AS returned_by,
           ";

const LOAN_FROM: &str = "
      FROM rental_loans l
      JOIN assets a ON a.id = l.asset_id
      JOIN patients p ON p.id = l.patient_id
      LEFT JOIN beds b ON b.id = a.bed_id
      LEFT JOIN rooms br ON br.id = b.room_id
      LEFT JOIN units u ON u.id = COALESCE(l.unit_id, br.unit_id)
      LEFT JOIN rooms r ON r.id = l.room_id
      LEFT JOIN users lb ON lb.id = l.lent_by
      LEFT JOIN users rb ON rb.id = l.returned_by";

/// The loan's real state, derived from the clock instead of stored.
///
/// `rental_loans.state` only ever holds `out` and `returned`, because those
/// are the two things that actually *happen*. `due` and `overdue` are a
/// function of the current time, and a column that caches the current time is
/// wrong the instant it is written — worse, wrong silently, because it looked
/// right when the row was saved.
///
/// This was not theoretical. The column declared four states, the queries
/// filtered on all three open ones, and nothing ever wrote `due` or `overdue`:
/// a loan three days late sat in `out`, so `?state=overdue` returned nothing
/// forever and the one filter an agent would use to find late items was empty.
///
/// `$1` must be the hospital timezone name. "Due today" is spoken in the
/// ward's own day, not in UTC — a fridge due at 22:00 Paris time is due
/// *today* even though UTC has already rolled over.
const LOAN_STATE_SQL: &str = "CASE
             WHEN l.state = 'returned' THEN 'returned'
             WHEN l.due_at IS NULL THEN 'out'
             WHEN l.due_at < now() THEN 'overdue'
             WHEN (l.due_at AT TIME ZONE $1)::date = (now() AT TIME ZONE $1)::date THEN 'due'
             ELSE 'out'
           END AS state";

/// Wraps the shared select in a CTE so the derived `state` can be filtered on
/// by name, rather than repeating the CASE expression in every WHERE clause.
fn loan_cte() -> String {
    format!("WITH base AS ({LOAN_SELECT}{LOAN_STATE_SQL} {LOAN_FROM}) SELECT * FROM base")
}

async fn list_loans(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<LoanQuery>,
) -> ApiResult<Json<Vec<LoanView>>> {
    crate::modules::require(&user, MODULE)?;
    let scope = user.module_units(MODULE);
    let tz = crate::api::hospital_tz(&state.pool).await;

    let statuses: Vec<&str> = q
        .state
        .as_deref()
        .map(|s| {
            s.split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_else(|| vec!["out", "due", "overdue"]);

    // $1 is the timezone, consumed by the derived `state` inside the CTE; the
    // outer query then filters on that derived column by name.
    let rows = sqlx::query_as::<_, LoanRow>(sqlx::AssertSqlSafe(format!(
        "{}
      WHERE state = ANY($2)
        AND ($3::uuid IS NULL OR stay_id = $3)
        AND ($4::uuid IS NULL OR unit_id = $4)
        AND ($5::uuid[] IS NULL OR unit_id IS NULL OR unit_id = ANY($5))
      ORDER BY due_at NULLS LAST, lent_at
      LIMIT $6",
        loan_cte()
    )))
    .bind(tz.name())
    .bind(&statuses)
    .bind(q.stay)
    .bind(q.unit)
    .bind(scope)
    .bind(q.limit.unwrap_or(300))
    .fetch_all(&state.pool)
    .await?;

    let now = Utc::now();
    Ok(Json(rows.into_iter().map(|r| to_loan(r, now)).collect()))
}

fn to_loan(r: LoanRow, now: DateTime<Utc>) -> LoanView {
    let days_overdue = match r.due_at {
        Some(d) if r.state != "returned" && d < now => (now - d).num_days(),
        _ => 0,
    };
    LoanView {
        id: r.id,
        asset_id: r.asset_id,
        asset_label: r.asset_label,
        asset_kind: r.asset_kind,
        stay_id: r.stay_id,
        patient_id: r.patient_id,
        patient_name: r.patient_name,
        unit_id: r.unit_id,
        unit_name: r.unit_name,
        room_label: r.room_label,
        state: r.state,
        lent_at: r.lent_at,
        due_at: r.due_at,
        returned_at: r.returned_at,
        lent_by: r.lent_by,
        returned_by: r.returned_by,
        note: r.note,
        days_overdue,
    }
}

#[derive(Deserialize)]
pub struct LendBody {
    pub asset_id: Uuid,
    pub patient_id: Uuid,
    pub stay_id: Option<Uuid>,
    pub room_id: Option<Uuid>,
    pub unit_id: Option<Uuid>,
    pub due_at: Option<String>,
    pub note: Option<String>,
}

/// Lend an item out.
///
/// The asset must be in the pool and not already on loan. That check is the
/// whole difference between a rental register and a list of things we think
/// we own: if two patients can be told they have the same TV, the register is
/// not worth keeping.
async fn lend(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<LendBody>,
) -> ApiResult<Json<LoanView>> {
    crate::modules::require(&user, MODULE)?;

    let asset: Option<(String, String, bool, String, Option<Uuid>, Option<Uuid>)> = sqlx::query_as(
        "SELECT label, kind, rentable, status, bed_id, unit_id FROM assets WHERE id = $1",
    )
    .bind(body.asset_id)
    .fetch_optional(&state.pool)
    .await?;
    let (label, _kind, rentable, status, _bed_id, unit_id) = ApiError::required(asset, "asset")?;

    ApiError::ensure(
        rentable,
        ApiError::Conflict,
        format!("{label} is not in the rental pool"),
    )?;
    ApiError::ensure(
        status != "loaned",
        ApiError::Conflict,
        format!("{label} is already on loan"),
    )?;
    ApiError::ensure(
        status == "in_service",
        ApiError::Conflict,
        format!("{label} is {status} and cannot be lent"),
    )?;

    let stay: Option<(Uuid, Option<Uuid>)> =
        sqlx::query_as("SELECT patient_id, unit_id FROM stays WHERE id = $1")
            .bind(body.stay_id)
            .fetch_optional(&state.pool)
            .await?;
    let patient_id = stay.as_ref().map(|(p, _)| *p).unwrap_or(body.patient_id);
    let unit = body
        .unit_id
        .or(unit_id)
        .or_else(|| stay.as_ref().and_then(|(_, u)| *u));

    if let Some(u) = unit {
        ApiError::ensure(
            user.can_access_unit_in(MODULE, u),
            ApiError::Forbidden,
            "that location is outside your assigned units",
        )?;
    }

    let due = body.due_at.as_ref().map(|s| parse_time(s)).transpose()?;

    let id = Uuid::now_v7();
    let mut tx = state.pool.begin().await?;

    sqlx::query(
        "INSERT INTO rental_loans (id, asset_id, stay_id, patient_id, room_id, unit_id,
                                  state, lent_at, due_at, lent_by, note)
         VALUES ($1,$2,$3,$4,$5,$6,'out',now(),$7,$8,$9)",
    )
    .bind(id)
    .bind(body.asset_id)
    .bind(body.stay_id)
    .bind(patient_id)
    .bind(body.room_id)
    .bind(unit)
    .bind(due)
    .bind(user.id)
    .bind(body.note.clone())
    .execute(&mut *tx)
    .await?;

    sqlx::query("UPDATE assets SET status = 'loaned', updated_at = now() WHERE id = $1")
        .bind(body.asset_id)
        .execute(&mut *tx)
        .await?;

    tx.commit().await?;
    publish(&state, MODULE, "loan.out", id);

    let row = load_loan(&state.pool, id).await?;
    Ok(Json(to_loan(row, Utc::now())))
}

#[derive(Deserialize)]
pub struct ReturnBody {
    pub note: Option<String>,
}

async fn return_loan(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<ReturnBody>,
) -> ApiResult<Json<serde_json::Value>> {
    crate::modules::require(&user, MODULE)?;
    let loan: Option<(Uuid, String, Option<String>)> =
        sqlx::query_as("SELECT asset_id, state, note FROM rental_loans WHERE id = $1")
            .bind(id)
            .fetch_optional(&state.pool)
            .await?;
    let (asset_id, current, _) = ApiError::required(loan, "loan")?;
    ApiError::ensure(
        current != "returned",
        ApiError::Conflict,
        "this item is already returned",
    )?;

    let mut tx = state.pool.begin().await?;
    sqlx::query(
        "UPDATE rental_loans SET state = 'returned', returned_at = now(),
            returned_by = $1, note = COALESCE($2, note) WHERE id = $3",
    )
    .bind(user.id)
    .bind(body.note.as_deref())
    .bind(id)
    .execute(&mut *tx)
    .await?;

    // The asset only comes back to `in_service` if it was not sitting in the
    // repair shop before we lent it out.
    sqlx::query(
        "UPDATE assets SET status = 'in_service', updated_at = now()
         WHERE id = $1 AND status = 'loaned'",
    )
    .bind(asset_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    publish(&state, MODULE, "loan.returned", id);
    Ok(Json(
        serde_json::json!({ "ok": true, "asset_id": asset_id }),
    ))
}

/// What is still out against patients who are on their way out.
///
/// This is the endpoint the discharge screen calls. It is a separate route
/// rather than a filter on the loan list because it is the one query in this
/// module that has to be cheap and always right — a nurse checking a patient
/// off should never have to scan a table of open loans by hand.
async fn pending_discharge(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<Vec<LoanView>>> {
    crate::modules::require(&user, MODULE)?;
    let scope = user.module_units(MODULE);
    let tz = crate::api::hospital_tz(&state.pool).await;

    // The derived `state` is what makes this correct: a loan whose due date
    // has passed is overdue whether or not anything ever noticed. Filtering on
    // the stored column would still work here only because every open loan is
    // `out` — which is exactly the accident that broke `?state=overdue`.
    let rows = sqlx::query_as::<_, LoanRow>(sqlx::AssertSqlSafe(format!(
        "{}
      WHERE state IN ('out','due','overdue')
        AND stay_id IS NOT NULL
        AND ($2::uuid[] IS NULL OR unit_id IS NULL OR unit_id = ANY($2))
      ORDER BY unit_name, room_label",
        loan_cte()
    )))
    .bind(tz.name())
    .bind(scope)
    .fetch_all(&state.pool)
    .await?;

    let now = Utc::now();
    Ok(Json(rows.into_iter().map(|r| to_loan(r, now)).collect()))
}

/// Free units in the rental pool, by kind.
///
/// The answer a ward needs before offering a TV: is there one left.
///
/// The free units themselves ride along, because the services provider has
/// to pick one to lend and they do not hold the Matériel grant. Making them
/// reach across modules for their own pool would mean granting the whole
/// maintenance surface to somebody who only needs to hand out a fridge.
///
/// `inventory` carries every live unit of the kind with its status, not just
/// the free ones, because the pool is managed here too: the desk adds a new
/// fridge and retires a broken one without reaching for the Matériel grant.
async fn pool(State(state): State<AppState>, user: AuthUser) -> ApiResult<Json<Vec<PoolLine>>> {
    crate::modules::require(&user, MODULE)?;

    let rows: Vec<(String, i64, i64, i64, serde_json::Value, serde_json::Value)> = sqlx::query_as(
        "SELECT a.kind,
                count(*) FILTER (WHERE a.status = 'in_service') AS free,
                count(*) FILTER (WHERE a.status = 'loaned') AS out,
                count(*) FILTER (WHERE a.status IN ('in_repair','out_of_service')) AS down,
                coalesce(
                    json_agg(json_build_object('id', a.id, 'label', a.label) ORDER BY a.label)
                        FILTER (WHERE a.status = 'in_service'),
                    '[]'::json
                ) AS units,
                coalesce(
                    json_agg(
                        json_build_object('id', a.id, 'label', a.label, 'status', a.status)
                        ORDER BY a.label
                    ) FILTER (WHERE a.status <> 'retired'),
                    '[]'::json
                ) AS inventory
           FROM assets a WHERE a.rentable GROUP BY a.kind ORDER BY a.kind",
    )
    .fetch_all(&state.pool)
    .await?;

    Ok(Json(
        rows.into_iter()
            .map(|(kind, free, out, down, units, inventory)| PoolLine {
                kind,
                free,
                out,
                down,
                units: serde_json::from_value(units).unwrap_or_default(),
                inventory: serde_json::from_value(inventory).unwrap_or_default(),
            })
            .collect(),
    ))
}

/// Device types the services desk can put into the pool.
///
/// A closed list on purpose: the pool screen translates these names, and a
/// device of a type nobody has named would show up as a raw string on the
/// lending screen. A new type arrives with its translations, not as a
/// free-text field that drifts into `Fridge` next to `fridge`.
const POOL_KINDS: &[&str] = &["bz_companion", "fridge", "microwave", "tv", "wheelchair"];

/// A live device in the pool, with its status.
#[derive(Serialize, serde::Deserialize, Clone)]
pub struct PoolUnit {
    pub id: Uuid,
    pub label: String,
    pub status: String,
}

#[derive(Serialize)]
pub struct PoolLine {
    pub kind: String,
    pub free: i64,
    pub out: i64,
    pub down: i64,
    /// The `in_service` units of this kind, available to lend right now.
    pub units: Vec<LendableUnit>,
    /// Every live (non-retired) unit of this kind, for managing the pool.
    pub inventory: Vec<PoolUnit>,
}

/// A single lendable unit inside a pool line.
#[derive(Serialize, serde::Deserialize, Clone)]
pub struct LendableUnit {
    pub id: Uuid,
    pub label: String,
}

#[derive(Deserialize)]
pub struct AddPoolDevice {
    pub kind: String,
    /// The number on the physical label. Typed by the person holding the
    /// sticker, so it has to be accepted as entered, not generated.
    pub label: String,
    #[serde(default)]
    pub notes: Option<String>,
}

/// Add a device to the rental pool.
///
/// The insert lands in the shared asset register with `rentable = true` and
/// no bed: a pool device is unattached until it is lent, and its location is
/// resolved through the loan, never copied onto it.
async fn add_device(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<AddPoolDevice>,
) -> ApiResult<Json<PoolUnit>> {
    crate::modules::require(&user, MODULE)?;
    let kind = body.kind.trim();
    let label = body.label.trim();
    ApiError::ensure(
        !label.is_empty(),
        ApiError::BadRequest,
        "a device needs its number",
    )?;
    ApiError::ensure(
        POOL_KINDS.contains(&kind),
        ApiError::BadRequest,
        "unknown device type",
    )?;

    let id = Uuid::now_v7();
    let inserted = sqlx::query(
        "INSERT INTO assets (id, kind, label, status, rentable, notes)
         VALUES ($1,$2,$3,'in_service',true,$4)",
    )
    .bind(id)
    .bind(kind)
    .bind(label)
    .bind(body.notes.as_deref())
    .execute(&state.pool)
    .await;

    if let Err(e) = inserted {
        if is_number_taken(&e) {
            return Err(ApiError::Conflict(format!(
                "a {kind} numbered {label} is already in the pool"
            )));
        }
        return Err(e.into());
    }

    publish(&state, MODULE, "pool.changed", id);
    Ok(Json(PoolUnit {
        id,
        label: label.into(),
        status: "in_service".into(),
    }))
}

#[derive(Deserialize)]
pub struct UpdatePoolDevice {
    pub kind: Option<String>,
    pub label: Option<String>,
    pub notes: Option<String>,
}

/// Change a pool device's number, type or notes.
///
/// Only pool devices are editable here. An asset attached to a bed belongs to
/// the equipment register and the Matériel grant, and letting the services
/// desk rename those through the pool endpoint would put two modules' hands
/// on one record.
async fn update_device(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<UpdatePoolDevice>,
) -> ApiResult<Json<PoolUnit>> {
    crate::modules::require(&user, MODULE)?;

    let current: Option<(String, String, bool, Option<Uuid>, String)> =
        sqlx::query_as("SELECT kind, label, rentable, bed_id, status FROM assets WHERE id = $1")
            .bind(id)
            .fetch_optional(&state.pool)
            .await?;

    let (cur_kind, cur_label, rentable, bed_id, status) =
        current.ok_or_else(|| ApiError::NotFound("device not found".into()))?;
    ApiError::ensure(
        rentable && bed_id.is_none(),
        ApiError::Forbidden,
        "that asset is not in the rental pool",
    )?;
    ApiError::ensure(
        status != "retired",
        ApiError::Conflict,
        "retired devices are not editable",
    )?;

    let kind = match body.kind.as_deref().map(str::trim) {
        Some(k) if !k.is_empty() => {
            ApiError::ensure(
                POOL_KINDS.contains(&k),
                ApiError::BadRequest,
                "unknown device type",
            )?;
            k.to_string()
        }
        _ => cur_kind,
    };
    let label = match body.label.as_deref().map(str::trim) {
        Some(l) if !l.is_empty() => l.to_string(),
        _ => cur_label,
    };

    let updated = sqlx::query(
        "UPDATE assets SET kind = $2, label = $3, notes = COALESCE($4, notes) WHERE id = $1",
    )
    .bind(id)
    .bind(&kind)
    .bind(&label)
    .bind(body.notes.as_deref())
    .execute(&state.pool)
    .await;

    if let Err(e) = updated {
        if is_number_taken(&e) {
            return Err(ApiError::Conflict(format!(
                "a {kind} numbered {label} is already in the pool"
            )));
        }
        return Err(e.into());
    }

    publish(&state, MODULE, "pool.changed", id);
    Ok(Json(PoolUnit { id, label, status }))
}

/// Retire a pool device.
///
/// Only a device that is actually in the room can be retired. One that is
/// out at a patient's cannot simply vanish from the register while somebody
/// still holds it — bring it back first. The guard is in the statement, not
/// in a read-then-write, so two clerks cannot race one past the other.
async fn retire_device(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    crate::modules::require(&user, MODULE)?;

    let res = sqlx::query(
        "UPDATE assets SET status = 'retired'
         WHERE id = $1 AND rentable AND bed_id IS NULL AND status = 'in_service'",
    )
    .bind(id)
    .execute(&state.pool)
    .await?;

    ApiError::ensure(
        res.rows_affected() == 1,
        ApiError::Conflict,
        "only a free pool device can be retired — bring it back first",
    )?;

    publish(&state, MODULE, "pool.changed", id);
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// The pool number is unique per device type among live devices
/// (`assets_pool_number_live`). Postgres raises 23505 on the index; the
/// desk needs to hear "that number exists", not a 500.
fn is_number_taken(e: &sqlx::Error) -> bool {
    matches!(e, sqlx::Error::Database(d) if d.code().as_deref() == Some("23505"))
}

// ---------------------------------------------------------------------------
// Rows
// ---------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
pub(crate) struct BookingRow {
    id: Uuid,
    item_id: Uuid,
    item_label: String,
    item_code: String,
    category: String,
    stay_id: Option<Uuid>,
    patient_id: Uuid,
    patient_name: String,
    unit_id: Option<Uuid>,
    unit_name: Option<String>,
    room_label: Option<String>,
    bed_label: Option<String>,
    scheduled_at: DateTime<Utc>,
    status: String,
    note: Option<String>,
}

pub(crate) async fn load_booking(pool: &sqlx::PgPool, id: Uuid) -> ApiResult<BookingRow> {
    let row = sqlx::query_as::<_, BookingRow>(sqlx::AssertSqlSafe(format!(
        "{BOOKING_SELECT} WHERE b.id = $1"
    )))
    .bind(id)
    .fetch_optional(pool)
    .await?;
    ApiError::required(row, "booking")
}

#[derive(sqlx::FromRow)]
struct LoanRow {
    id: Uuid,
    asset_id: Uuid,
    asset_label: String,
    asset_kind: String,
    stay_id: Option<Uuid>,
    patient_id: Uuid,
    patient_name: String,
    unit_id: Option<Uuid>,
    unit_name: Option<String>,
    room_label: Option<String>,
    state: String,
    lent_at: DateTime<Utc>,
    due_at: Option<DateTime<Utc>>,
    returned_at: Option<DateTime<Utc>>,
    lent_by: Option<String>,
    returned_by: Option<String>,
    note: Option<String>,
}

async fn load_loan(pool: &sqlx::PgPool, id: Uuid) -> ApiResult<LoanRow> {
    let tz = crate::api::hospital_tz(pool).await;
    let row =
        sqlx::query_as::<_, LoanRow>(sqlx::AssertSqlSafe(format!("{} WHERE id = $2", loan_cte())))
            .bind(tz.name())
            .bind(id)
            .fetch_optional(pool)
            .await?;
    ApiError::required(row, "loan")
}
