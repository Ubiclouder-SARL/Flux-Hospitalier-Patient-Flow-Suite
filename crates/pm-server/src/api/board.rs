//! Board views: bootstrap payload, cockpit, planning and availability.

use axum::extract::{Query, State};
use axum::routing::get;
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use pm_core::availability::{conflicts_for, earliest_free};
use pm_core::model::TimeRange;
use pm_core::rules::Role;

use crate::api::{parse_time, parse_time_end, AtParam};
use crate::auth::AuthUser;
use crate::error::ApiResult;
use crate::loader::Snapshot;
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/bootstrap", get(bootstrap))
        .route("/cockpit", get(cockpit))
        .route("/planning", get(planning))
        .route("/availability", get(availability))
}

/// Everything the UI needs to render, in one round trip.
async fn bootstrap(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<serde_json::Value>> {
    let pool = &state.pool;

    let hospital: Option<(Uuid, String, String, String)> =
        sqlx::query_as("SELECT id, code, name, timezone FROM hospitals ORDER BY code LIMIT 1")
            .fetch_optional(pool)
            .await?;

    let buildings: Vec<serde_json::Value> = sqlx::query_as(
        "SELECT json_build_object('id', id, 'hospital_id', hospital_id, 'code', code, 'name', name)
           FROM buildings ORDER BY sort_order, code",
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|(v,): (serde_json::Value,)| v)
    .collect();

    let poles: Vec<serde_json::Value> = sqlx::query_as(
        "SELECT json_build_object('id', id, 'building_id', building_id, 'code', code, 'name', name, 'color', color)
           FROM poles ORDER BY sort_order, code",
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|(v,): (serde_json::Value,)| v)
    .collect();

    let specialties = translations_rows(
        pool,
        "SELECT json_build_object(
                 'id', s.id,
                 'code', s.code,
                 'color', s.color,
                 'sort_order', s.sort_order,
                 'labels', COALESCE(
                     json_object_agg(t.locale, t.name) FILTER (WHERE t.locale IS NOT NULL),
                     '{}'::json
                 )
             )
           FROM specialties s
           LEFT JOIN specialty_translations t ON t.specialty_id = s.id
          WHERE s.is_active
          GROUP BY s.id
          ORDER BY s.sort_order",
    )
    .await?;

    let bands = translations_rows(
        pool,
        "SELECT json_build_object(
                 'id', b.id,
                 'code', b.code,
                 'min_age', b.min_age,
                 'max_age', b.max_age,
                 'color', b.color,
                 'icon', b.icon,
                 'sort_order', b.sort_order,
                 'labels', COALESCE(
                     json_object_agg(t.locale, t.label) FILTER (WHERE t.locale IS NOT NULL),
                     '{}'::json
                 )
             )
           FROM age_bands b
           LEFT JOIN age_band_translations t ON t.band_id = b.id
          WHERE b.is_active
          GROUP BY b.id
          ORDER BY b.min_age",
    )
    .await?;

    let profile_tags = translations_rows(
        pool,
        "SELECT json_build_object(
                 'code', p.code,
                 'icon', p.icon,
                 'sort_order', p.sort_order,
                 'labels', COALESCE(
                     json_object_agg(t.locale, t.label) FILTER (WHERE t.locale IS NOT NULL),
                     '{}'::json
                 )
             )
           FROM profile_tags p
           LEFT JOIN profile_tag_translations t ON t.tag_id = p.id
          WHERE p.is_active
          GROUP BY p.code, p.icon, p.sort_order
          ORDER BY p.sort_order",
    )
    .await?;

    let compatibility: Vec<serde_json::Value> = sqlx::query_as(
        "SELECT json_build_object('existing', existing_tag, 'incoming', incoming_tag, 'verdict', verdict)
           FROM profile_compatibility ORDER BY existing_tag, incoming_tag",
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|(v,): (serde_json::Value,)| v)
    .collect();

    let units: Vec<serde_json::Value> = sqlx::query_as(
        "SELECT json_build_object(
                    'id', u.id,
                    'pole_id', u.pole_id,
                    'code', u.code,
                    'name', u.name,
                    'primary_specialty_id', u.primary_specialty_id,
                    'allowed_overflow_specialty_ids', u.allowed_overflow_specialty_ids,
                    'allowed_band_codes', u.allowed_band_codes
                )
           FROM units u WHERE u.is_active ORDER BY u.sort_order",
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|(v,): (serde_json::Value,)| v)
    .collect();

    Ok(Json(serde_json::json!({
        "hospital": hospital.map(|(id, code, name, timezone)| serde_json::json!({
            "id": id, "code": code, "name": name, "timezone": timezone
        })),
        "buildings": buildings,
        "poles": poles,
        "units": units,
        "specialties": specialties,
        "bands": bands,
        "profile_tags": profile_tags,
        "compatibility": compatibility,
        "modules": crate::modules::view_for(&user),
        "user": crate::api::auth_routes::CurrentUser::from(&user),
    })))
}

/// Run a query that returns exactly one JSON object column per row.
///
/// `'static` because `sqlx::query_as` keeps the query string alive inside the
/// future it returns; every call site passes a literal.
async fn translations_rows(
    pool: &sqlx::PgPool,
    sql: &'static str,
) -> ApiResult<Vec<serde_json::Value>> {
    let rows: Vec<(serde_json::Value,)> = sqlx::query_as(sql).fetch_all(pool).await?;
    Ok(rows.into_iter().map(|(v,)| v).collect())
}

#[derive(Serialize)]
struct CockpitResponse {
    at: DateTime<Utc>,
    boards: Vec<crate::loader::UnitBoard>,
    totals: crate::loader::Totals,
    /// Computed server-side so every screen agrees on what "occupancy" means
    /// and the UI cannot drift into a different denominator.
    occupancy_rate: f64,
}

/// The bed board as it stands at `at` (default: now).
async fn cockpit(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<AtParam>,
) -> ApiResult<Json<CockpitResponse>> {
    let at = q.time()?;
    let snap = Snapshot::load(&state.pool).await?;
    let visible = visible_units(&user);

    let boards = snap.cockpit(at, visible.as_deref());
    let mut totals = crate::loader::Totals::default();
    for board in &boards {
        totals.total += board.totals.total;
        totals.free += board.totals.free;
        totals.occupied += board.totals.occupied;
        totals.reserved += board.totals.reserved;
        totals.cleaning += board.totals.cleaning;
        totals.blocked += board.totals.blocked;
        totals.buffer += board.totals.buffer;
        totals.out_of_service += board.totals.out_of_service;
    }

    Ok(Json(CockpitResponse {
        at,
        boards,
        occupancy_rate: totals.occupancy_rate(),
        totals,
    }))
}

#[derive(Debug, Deserialize)]
pub struct PlanningQuery {
    pub from: Option<String>,
    pub days: Option<i64>,
}

#[derive(Serialize)]
struct PlanningResponse {
    from: DateTime<Utc>,
    days: i64,
    rows: Vec<BedRowView>,
}

#[derive(Serialize)]
struct BedRowView {
    bed_id: Uuid,
    bed_label: String,
    room_label: String,
    unit_id: Uuid,
    unit_name: String,
    grade: u8,
    /// One cell per day: the dominant state of that bed across the day.
    cells: Vec<DayCell>,
}

#[derive(Serialize)]
struct DayCell {
    day: String,
    state: pm_core::BedState,
    patient: Option<String>,
}

/// Bed-by-day grid for the "future usage" screen.
async fn planning(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<PlanningQuery>,
) -> ApiResult<Json<PlanningResponse>> {
    let from = match &q.from {
        Some(s) => parse_time(s)?,
        None => Utc::now(),
    };
    let days = q.days.unwrap_or(14).clamp(1, 60);

    let snap = Snapshot::load(&state.pool).await?;
    let visible = visible_units(&user);

    let mut beds: Vec<&pm_core::model::Bed> = snap.beds.values().collect();
    beds.sort_by(|a, b| {
        let ua = snap
            .units
            .get(&a_room_unit(&snap, a.id))
            .map(|u| u.sort_order)
            .unwrap_or(0);
        let ub = snap
            .units
            .get(&b_room_unit(&snap, b.id))
            .map(|u| u.sort_order)
            .unwrap_or(0);
        ua.cmp(&ub).then(a.label.cmp(&b.label))
    });

    let mut rows = Vec::new();
    for bed in beds {
        let room = snap.rooms.get(&bed.room_id);
        let unit_id = room.map(|r| r.unit_id).unwrap_or_default();
        if let Some(allowed) = &visible {
            if !allowed.contains(&unit_id) {
                continue;
            }
        }
        let unit = snap.units.get(&unit_id);

        let mut cells = Vec::new();
        for d in 0..days {
            let day_start = (from.date_naive() + chrono::Duration::days(d))
                .and_time(chrono::NaiveTime::MIN)
                .and_utc();
            let day_end = day_start + chrono::Duration::days(1);
            let window = TimeRange::new(day_start, Some(day_end));

            let stays = snap.stays_on_bed(bed.id);
            let blocks = snap.blocks_on_bed(bed.id);
            let state = if !bed.is_active {
                pm_core::BedState::OutOfService
            } else if !conflicts_for(true, &stays, &blocks, &window).is_empty() {
                // Anything in the way: show the midday state for a readable cell.
                snap.bed_state(bed.id, day_start + chrono::Duration::hours(12))
            } else {
                pm_core::BedState::Free
            };

            let patient = snap
                .stays
                .iter()
                .find(|s| s.bed_id == bed.id && s.occupies_bed() && s.occupancy().overlaps(&window))
                .and_then(|s| snap.patients.get(&s.patient_id))
                .map(|p| format!("{} {}", p.first_name, p.last_name));

            cells.push(DayCell {
                day: day_start.date_naive().to_string(),
                state,
                patient,
            });
        }

        rows.push(BedRowView {
            bed_id: bed.id,
            bed_label: bed.label.clone(),
            room_label: room.map(|r| r.label.clone()).unwrap_or_default(),
            unit_id,
            unit_name: unit.map(|u| u.name.clone()).unwrap_or_default(),
            grade: snap.grade_of_bed(bed.id),
            cells,
        });
    }

    Ok(Json(PlanningResponse { from, days, rows }))
}

fn a_room_unit(snap: &Snapshot, bed_id: Uuid) -> Uuid {
    snap.beds
        .get(&bed_id)
        .and_then(|b| snap.rooms.get(&b.room_id))
        .map(|r| r.unit_id)
        .unwrap_or_default()
}

fn b_room_unit(snap: &Snapshot, bed_id: Uuid) -> Uuid {
    a_room_unit(snap, bed_id)
}

#[derive(Debug, Deserialize)]
pub struct AvailabilityQuery {
    pub from: Option<String>,
    pub to: Option<String>,
    /// Restrict to one unit.
    pub unit_id: Option<Uuid>,
    /// Restrict to a set of units — what a building or pole expands to.
    /// Combined with `unit_id`, so an older caller is unaffected.
    #[serde(default, deserialize_with = "crate::api::csv_opt_uuids")]
    pub units: Option<Vec<Uuid>>,
    /// Only beds that can host this sex.
    pub sex: Option<String>,
    /// Only beds whose room accepts this band code.
    pub band: Option<String>,
    /// Only beds in a unit handling this specialty.
    pub specialty_id: Option<Uuid>,
    pub min_grade: Option<u8>,
    /// Single room only.
    pub single_only: Option<bool>,
}

#[derive(Serialize)]
struct AvailabilityResponse {
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    results: Vec<AvailableBed>,
    by_unit: Vec<UnitAvailability>,
}

#[derive(Serialize)]
struct AvailableBed {
    bed_id: Uuid,
    bed_label: String,
    room_id: Uuid,
    room_label: String,
    room_capacity: u8,
    unit_id: Uuid,
    unit_name: String,
    grade: u8,
    frees_at: Option<DateTime<Utc>>,
}

#[derive(Serialize)]
struct UnitAvailability {
    unit_id: Uuid,
    unit_name: String,
    free_count: usize,
}

/// "Where is there a bed?" — the availability explorer.
async fn availability(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<AvailabilityQuery>,
) -> ApiResult<Json<AvailabilityResponse>> {
    let from = match &q.from {
        Some(s) => parse_time(s)?,
        None => Utc::now(),
    };
    let to = match &q.to {
        Some(s) => parse_time_end(s)?,
        None => from + chrono::Duration::hours(24),
    };
    if to <= from {
        return Err(crate::error::ApiError::BadRequest(
            "the end of the window must be after its start".into(),
        ));
    }

    let snap = Snapshot::load(&state.pool).await?;
    let visible = visible_units(&user);
    let window = TimeRange::new(from, Some(to));

    let mut results: Vec<AvailableBed> = Vec::new();
    let mut per_unit: std::collections::HashMap<Uuid, usize> = std::collections::HashMap::new();

    let mut beds: Vec<&pm_core::model::Bed> = snap.beds.values().filter(|b| b.is_active).collect();
    beds.sort_by_key(|b| b.label.clone());

    for bed in beds {
        let Some(room) = snap.rooms.get(&bed.room_id) else {
            continue;
        };
        let Some(unit) = snap.units.get(&room.unit_id) else {
            continue;
        };
        if !room.is_active || !unit.is_active {
            continue;
        }
        if let Some(allowed) = &visible {
            if !allowed.contains(&unit.id) {
                continue;
            }
        }
        if let Some(unit_filter) = q.unit_id {
            if unit.id != unit_filter {
                continue;
            }
        }
        if let Some(wants) = &q.units {
            if !wants.contains(&unit.id) {
                continue;
            }
        }

        let stays = snap.stays_on_bed(bed.id);
        let blocks = snap.blocks_on_bed(bed.id);
        if !conflicts_for(true, &stays, &blocks, &window).is_empty() {
            continue;
        }

        if let Some(sex) = &q.sex {
            let ok = match (sex.as_str(), room.gender_policy) {
                ("female", pm_core::model::RoomGenderPolicy::MaleOnly) => false,
                ("male", pm_core::model::RoomGenderPolicy::FemaleOnly) => false,
                _ => true,
            };
            if !ok {
                continue;
            }
        }

        if let Some(band) = &q.band {
            if !room.accepts_band(band, unit) {
                continue;
            }
        }

        if let Some(spec) = q.specialty_id {
            if !unit.accepts_specialty(spec) {
                continue;
            }
        }

        let grade = snap.grade_of_bed(bed.id);
        if let Some(min) = q.min_grade {
            if grade < min {
                continue;
            }
        }

        if q.single_only.unwrap_or(false) && !room.attributes.single {
            continue;
        }

        *per_unit.entry(unit.id).or_insert(0) += 1;
        results.push(AvailableBed {
            bed_id: bed.id,
            bed_label: bed.label.clone(),
            room_id: room.id,
            room_label: room.label.clone(),
            room_capacity: room.capacity,
            unit_id: unit.id,
            unit_name: unit.name.clone(),
            grade,
            frees_at: earliest_free(true, &stays, &blocks, from),
        });
    }

    let mut by_unit: Vec<UnitAvailability> = per_unit
        .into_iter()
        .map(|(unit_id, free_count)| UnitAvailability {
            unit_id,
            unit_name: snap
                .units
                .get(&unit_id)
                .map(|u| u.name.clone())
                .unwrap_or_default(),
            free_count,
        })
        .collect();
    by_unit.sort_by(|a, b| a.unit_name.cmp(&b.unit_name));

    Ok(Json(AvailabilityResponse {
        from,
        to,
        results,
        by_unit,
    }))
}

/// Units this user may see. `None` means unrestricted.
pub fn visible_units(user: &AuthUser) -> Option<Vec<Uuid>> {
    match user.role {
        Role::Admin | Role::BedManager => None,
        Role::UnitCoordinator | Role::Viewer => {
            if user.unit_scope.is_empty() {
                None
            } else {
                Some(user.unit_scope.clone())
            }
        }
    }
}
