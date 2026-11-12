//! The hospital's own shape: hôpital → bâtiment → pôle → unité, plus the
//! specialty list the units hang their identity on.
//!
//! Until now this lived only in the seed. That holds right up to the morning a
//! ward gets renamed, or a fifth building opens, and the only way to say so
//! is to edit Rust and rebuild the binary already running on the ward server
//! — which is the one thing the single-exe design promised would not happen.
//!
//! Two rules hold this together.
//!
//! **Names are free, codes are not.** A `name` is a label; it changes when
//! whoever is in charge changes their mind. A `code` is an identifier: it is
//! baked into room labels, into the `allowed_band_codes` arrays, and into
//! what the desk has memorised. So a code is chosen when the row is created
//! and never changes after that.
//!
//! **Nothing is deleted out from under something else.** Every node reports
//! what hangs off it — children, beds, live stays, the units that name a
//! specialty — and the delete is refused while any of those is non-zero. The
//! schema would happily have cascaded a building's whole subtree away; a
//! ward's beds are not something a stray click should be able to take.

use std::collections::HashMap;

use axum::extract::{Path, Query, State};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use pm_core::placement::PlacementPolicy;
use pm_core::rules::Role;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/structure", get(get_tree))
        .route("/structure/hospital/{id}", put(update_hospital))
        .route("/structure/buildings", post(create_building))
        .route(
            "/structure/buildings/{id}",
            put(update_building).delete(delete_building),
        )
        .route("/structure/poles", post(create_pole))
        .route(
            "/structure/poles/{id}",
            put(update_pole).delete(delete_pole),
        )
        .route("/structure/units", post(create_unit))
        .route(
            "/structure/units/{id}",
            put(update_unit).delete(delete_unit),
        )
        .route("/structure/rooms", post(create_room))
        .route(
            "/structure/rooms/{id}",
            put(update_room).delete(delete_room),
        )
        .route("/structure/beds", get(list_beds).post(create_bed))
        .route("/structure/beds/{id}", put(update_bed).delete(delete_bed))
        .route("/structure/specialties", post(create_specialty))
        .route(
            "/structure/specialties/{id}",
            put(update_specialty).delete(delete_specialty),
        )
        .route(
            "/unit-profiles",
            get(list_unit_profiles).post(create_unit_profile),
        )
        .route(
            "/unit-profiles/{code}",
            put(update_unit_profile).delete(delete_unit_profile),
        )
}

// ---------------------------------------------------------------------------
// The tree
// ---------------------------------------------------------------------------

/// What hangs off a node. The categories are returned rather than a single
/// "in use" flag so the UI can say *what* is in use in the viewer's own
/// language, instead of reading a sentence written by the server.
#[derive(Serialize, Default)]
pub struct NodeCounts {
    /// Direct children: poles under a building, units under a pole.
    pub children: i64,
    /// Beds reachable below this node.
    pub beds: i64,
    /// Planned or active stays attached to it.
    pub stays: i64,
    /// Units naming this specialty, as primary or as an allowed overflow.
    pub unit_links: i64,
}

impl NodeCounts {
    fn blocking(&self) -> bool {
        self.children + self.beds + self.stays + self.unit_links > 0
    }
}

#[derive(Serialize)]
pub struct StructureNode {
    pub id: Uuid,
    pub code: String,
    pub name: String,
    pub sort_order: i32,
    /// Only units and specialties have one; buildings and poles are removed
    /// outright, so this is always true for them.
    pub is_active: bool,
    pub counts: NodeCounts,
    /// False while anything hangs off the node. The UI disables the button on
    /// this; the server enforces it again on the way through.
    pub deletable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<Uuid>,
    /// Unit-only: the placement identity the compatibility engine reads.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub primary_specialty_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowed_overflow_specialty_ids: Option<Vec<Uuid>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowed_band_codes: Option<Vec<String>>,
    /// Room-only: the raw `rooms.capacity`, not the type's band. The edit
    /// form prefills from this rather than sending a number it made up —
    /// a capacity written blind is exactly the thing the type check exists
    /// to catch, and a form that cannot show the current value has no
    /// choice but to write blind.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capacity: Option<i16>,
    /// Room-only: the raw `rooms.type_code`, nullable because an untyped
    /// room is a real state, not a missing one. The select wants the code
    /// the row actually carries, not the French label it resolves to —
    /// two types could share a label and the form would pick the wrong one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub type_code: Option<String>,
    /// Specialty-only: the translated names.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub labels: Option<HashMap<String, String>>,
    /// Unit-only: which profile refines the hospital defaults for this ward.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile_code: Option<String>,
    /// Room-only: the raw attribute overrides, as stored.
    ///
    /// `null` means "inherit the unit's profile"; `true`/`false` means the room
    /// decided. The editor needs the difference, which is why this is the raw
    /// object rather than a resolved set of booleans.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attributes: Option<serde_json::Value>,
    #[serde(default)]
    pub children_nodes: Vec<StructureNode>,
}

#[derive(Serialize)]
pub struct StructureTree {
    pub hospital: StructureNode,
    pub specialties: Vec<StructureNode>,
}

async fn get_tree(State(state): State<AppState>, user: AuthUser) -> ApiResult<Json<StructureTree>> {
    user.require(Role::Admin)?;

    let hospital = load_hospital(&state).await?;

    let buildings: Vec<(Uuid, String, String, i32)> = sqlx::query_as(
        "SELECT id, code, name, sort_order FROM buildings WHERE hospital_id = $1
          ORDER BY sort_order, name",
    )
    .bind(hospital.0)
    .fetch_all(&state.pool)
    .await?;

    let poles: Vec<(Uuid, Uuid, String, String, Option<String>, i32)> = sqlx::query_as(
        "SELECT p.id, p.building_id, p.code, p.name, p.color, p.sort_order FROM poles p
          JOIN buildings b ON b.id = p.building_id
         WHERE b.hospital_id = $1 ORDER BY p.sort_order, p.name",
    )
    .bind(hospital.0)
    .fetch_all(&state.pool)
    .await?;

    // One pass over the units carrying everything the editor needs, plus the
    // three counts that decide whether the row can be removed. Correlated
    // subqueries rather than joins: the unit count in a hospital is tens, and
    // a join across rooms, beds and stays would multiply rows we would then
    // have to deduplicate by hand.
    let units: Vec<UnitRow> = sqlx::query_as(
        "SELECT u.id, u.pole_id, u.code, u.name, u.is_active, u.sort_order,
                u.primary_specialty_id, u.allowed_overflow_specialty_ids, u.allowed_band_codes,
                u.profile_code,
                (SELECT count(*) FROM rooms r WHERE r.unit_id = u.id) AS rooms,
                (SELECT count(*) FROM beds d JOIN rooms r ON r.id = d.room_id
                  WHERE r.unit_id = u.id) AS beds,
                (SELECT count(*) FROM stays s
                  WHERE s.unit_id = u.id AND s.status IN ('planned','active')) AS stays
           FROM units u ORDER BY u.sort_order, u.name",
    )
    .fetch_all(&state.pool)
    .await?;

    let specialties: Vec<(Uuid, String, String, i32, bool)> = sqlx::query_as(
        "SELECT id, code, color, sort_order, is_active FROM specialties
          ORDER BY sort_order, code",
    )
    .fetch_all(&state.pool)
    .await?;

    let translations: Vec<(Uuid, String, String)> =
        sqlx::query_as("SELECT specialty_id, locale, name FROM specialty_translations")
            .fetch_all(&state.pool)
            .await?;

    // Rooms and beds, so the admin can edit the whole way down instead of
    // stopping at the unit and being sent to look for a screen that does not
    // exist. The whole hospital is a few hundred rows; correlated counts
    // keep it one pass each.
    let rooms: Vec<RoomRow> = sqlx::query_as(
        "SELECT r.id, r.unit_id, r.label, r.capacity, r.type_code, r.is_active,
                r.attr_single, r.attr_private_bath, r.attr_window, r.attr_quiet,
                r.attr_near_nurses_base, r.attr_accessible, r.attr_bariatric,
                r.attr_isolation, r.attr_monitored,
                (SELECT count(*) FROM beds b WHERE b.room_id = r.id) AS beds,
                (SELECT count(*) FROM stays s
                  WHERE s.room_id = r.id AND s.status IN ('planned','active')) AS stays
           FROM rooms r ORDER BY r.label",
    )
    .fetch_all(&state.pool)
    .await?;

    let beds: Vec<BedRow> = sqlx::query_as(
        "SELECT b.id, b.room_id, b.label, b.is_active,
                (SELECT count(*) FROM stays s
                  WHERE s.bed_id = b.id AND s.status IN ('planned','active')) AS stays,
                (SELECT count(*) FROM stays s WHERE s.bed_id = b.id) AS total_stays
           FROM beds b ORDER BY b.label",
    )
    .fetch_all(&state.pool)
    .await?;

    let type_fr: Vec<(String, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT t.code,
                (SELECT label FROM room_type_translations WHERE type_id = t.id AND locale = 'fr'),
                (SELECT label FROM room_type_translations WHERE type_id = t.id AND locale = 'en')
           FROM room_types t",
    )
    .fetch_all(&state.pool)
    .await?;
    let type_fr: HashMap<String, String> = type_fr
        .into_iter()
        .map(|(code, fr, en)| (code.clone(), fr.or(en).unwrap_or(code)))
        .collect();

    let mut beds_by_room: HashMap<Uuid, Vec<BedRow>> = HashMap::new();
    for b in beds {
        beds_by_room.entry(b.room_id).or_default().push(b);
    }

    let mut rooms_by_unit: HashMap<Uuid, Vec<StructureNode>> = HashMap::new();
    for r in rooms {
        let kids = beds_by_room.remove(&r.id).unwrap_or_default();
        rooms_by_unit
            .entry(r.unit_id)
            .or_default()
            .push(room_node(&r, &kids, &type_fr));
    }

    // Specialty usage: a specialty is claimed by a unit either as its primary
    // or inside the overflow array, and both count. A specialty that is only
    // in the overflow list is still load-bearing — removing it would silently
    // widen what those wards can accept.
    let mut specialty_links: HashMap<Uuid, i64> = HashMap::new();
    for u in &units {
        if let Some(p) = u.primary_specialty_id {
            *specialty_links.entry(p).or_default() += 1;
        }
        for o in &u.allowed_overflow {
            *specialty_links.entry(*o).or_default() += 1;
        }
    }
    let specialty_stays: Vec<(Uuid, i64)> = sqlx::query_as(
        "SELECT specialty_id, count(*) FROM stays
          WHERE specialty_id IS NOT NULL AND status IN ('planned','active')
          GROUP BY specialty_id",
    )
    .fetch_all(&state.pool)
    .await?;
    let specialty_patients: Vec<(Uuid, i64)> = sqlx::query_as(
        "SELECT specialty_id, count(*) FROM patients
          WHERE specialty_id IS NOT NULL AND is_active GROUP BY specialty_id",
    )
    .fetch_all(&state.pool)
    .await?;

    let units_by_pole = group(units.iter().map(|u| (u.pole_id, u)));

    let pole_nodes = poles
        .iter()
        .map(|(id, building_id, code, name, color, sort)| {
            let mine = units_by_pole.get(id).cloned().unwrap_or_default();
            let mut counts = NodeCounts {
                children: mine.len() as i64,
                ..Default::default()
            };
            for u in &mine {
                counts.beds += u.beds;
                counts.stays += u.stays;
            }
            let deletable = !counts.blocking();
            StructureNode {
                id: *id,
                code: code.clone(),
                name: name.clone(),
                sort_order: *sort,
                is_active: true,
                counts,
                deletable,
                color: color.clone(),
                parent_id: Some(*building_id),
                primary_specialty_id: None,
                allowed_overflow_specialty_ids: None,
                allowed_band_codes: None,
                capacity: None,
                type_code: None,
                labels: None,
                profile_code: None,
                attributes: None,
                children_nodes: mine
                    .into_iter()
                    .map(|u| {
                        let rooms = rooms_by_unit.remove(&u.id).unwrap_or_default();
                        unit_node(u, rooms)
                    })
                    .collect(),
            }
        });

    let mut poles_by_building: HashMap<Uuid, Vec<StructureNode>> = HashMap::new();
    for (node, pole) in pole_nodes.zip(poles.iter()) {
        poles_by_building.entry(pole.1).or_default().push(node);
    }

    // The hospital's own bed and stay totals are rolled up from the units, so
    // the top of the tree reports the same numbers the leaves add to.
    let mut hospital_counts = NodeCounts {
        children: buildings.len() as i64,
        ..Default::default()
    };
    for u in &units {
        hospital_counts.beds += u.beds;
        hospital_counts.stays += u.stays;
    }

    let building_nodes = buildings
        .into_iter()
        .map(|(id, code, name, sort)| {
            let kids = poles_by_building.remove(&id).unwrap_or_default();
            let mut counts = NodeCounts {
                children: kids.len() as i64,
                ..Default::default()
            };
            for k in &kids {
                counts.beds += k.counts.beds;
                counts.stays += k.counts.stays;
            }
            StructureNode {
                id,
                code,
                name,
                sort_order: sort,
                is_active: true,
                deletable: !counts.blocking(),
                counts,
                color: None,
                parent_id: Some(hospital.0),
                primary_specialty_id: None,
                allowed_overflow_specialty_ids: None,
                allowed_band_codes: None,
                capacity: None,
                type_code: None,
                labels: None,
                profile_code: None,
                attributes: None,
                children_nodes: kids,
            }
        })
        .collect::<Vec<_>>();

    let specialty_nodes = specialties
        .into_iter()
        .map(|(id, code, color, sort, active)| {
            let mut labels: HashMap<String, String> = HashMap::new();
            for (_sid, locale, name) in translations.iter().filter(|t| t.0 == id) {
                labels.insert(locale.clone(), name.clone());
            }
            // A patient carrying the specialty is not a reason the row cannot
            // go — the column nulls out and nobody loses a bed — but it is a
            // reason to pause, so it is counted alongside the rest.
            let counts = NodeCounts {
                children: specialty_patients
                    .iter()
                    .filter(|s| s.0 == id)
                    .map(|s| s.1)
                    .sum(),
                unit_links: specialty_links.get(&id).copied().unwrap_or(0),
                stays: specialty_stays
                    .iter()
                    .filter(|s| s.0 == id)
                    .map(|s| s.1)
                    .sum(),
                ..Default::default()
            };
            StructureNode {
                id,
                code,
                name: labels
                    .get("fr")
                    .cloned()
                    .or_else(|| labels.get("en").cloned())
                    .unwrap_or_default(),
                sort_order: sort,
                is_active: active,
                deletable: !counts.blocking(),
                counts,
                color: Some(color),
                parent_id: None,
                primary_specialty_id: None,
                allowed_overflow_specialty_ids: None,
                allowed_band_codes: None,
                capacity: None,
                type_code: None,
                labels: Some(labels),
                profile_code: None,
                attributes: None,
                children_nodes: Vec::new(),
            }
        })
        .collect();

    let mut hospital_children = building_nodes;
    // Poles whose building was somehow orphaned still belong in the tree;
    // dropping them would hide rows the admin cannot otherwise reach.
    for (_bid, orphans) in poles_by_building {
        hospital_children.extend(orphans);
    }

    Ok(Json(StructureTree {
        hospital: StructureNode {
            id: hospital.0,
            code: hospital.1,
            name: hospital.2,
            sort_order: 0,
            is_active: true,
            counts: hospital_counts,
            deletable: false,
            color: None,
            parent_id: None,
            primary_specialty_id: None,
            allowed_overflow_specialty_ids: None,
            allowed_band_codes: None,
            capacity: None,
            type_code: None,
            labels: None,
            profile_code: None,
            attributes: None,
            children_nodes: hospital_children,
        },
        specialties: specialty_nodes,
    }))
}

#[derive(sqlx::FromRow)]
struct UnitRow {
    id: Uuid,
    pole_id: Uuid,
    code: String,
    name: String,
    is_active: bool,
    sort_order: i32,
    primary_specialty_id: Option<Uuid>,
    #[sqlx(rename = "allowed_overflow_specialty_ids")]
    allowed_overflow: Vec<Uuid>,
    #[sqlx(rename = "allowed_band_codes")]
    allowed_bands: Option<Vec<String>>,
    profile_code: String,
    rooms: i64,
    beds: i64,
    stays: i64,
}

fn unit_node(u: &UnitRow, rooms: Vec<StructureNode>) -> StructureNode {
    let counts = NodeCounts {
        children: u.rooms,
        beds: u.beds,
        stays: u.stays,
        unit_links: 0,
    };
    StructureNode {
        id: u.id,
        code: u.code.clone(),
        name: u.name.clone(),
        sort_order: u.sort_order,
        is_active: u.is_active,
        deletable: !counts.blocking(),
        counts,
        color: None,
        parent_id: Some(u.pole_id),
        primary_specialty_id: u.primary_specialty_id,
        allowed_overflow_specialty_ids: Some(u.allowed_overflow.clone()),
        allowed_band_codes: u.allowed_bands.clone(),
        capacity: None,
        type_code: None,
        labels: None,
        profile_code: Some(u.profile_code.clone()),
        attributes: None,
        children_nodes: rooms,
    }
}

/// A room node. Its `code` is the room's own label — the identifier the ward
/// says out loud — and its `name` is the type's French label, which is what
/// the room is *for*. Two different things, and the editor wants both.
fn room_node(r: &RoomRow, kids: &[BedRow], type_fr: &HashMap<String, String>) -> StructureNode {
    let counts = NodeCounts {
        children: r.beds,
        beds: r.beds,
        stays: r.stays,
        unit_links: 0,
    };
    let name = r
        .type_code
        .as_deref()
        .and_then(|c| type_fr.get(c))
        .cloned()
        .unwrap_or_else(|| "non typée".into());
    StructureNode {
        id: r.id,
        code: r.label.clone(),
        name,
        // Rooms have no sort_order column; they order by label, which is
        // already the order they were fetched in.
        sort_order: 0,
        is_active: r.is_active,
        deletable: r.beds == 0,
        counts,
        color: None,
        parent_id: Some(r.unit_id),
        primary_specialty_id: None,
        allowed_overflow_specialty_ids: None,
        allowed_band_codes: None,
        capacity: Some(r.capacity),
        type_code: r.type_code.clone(),
        labels: None,
        profile_code: None,
        attributes: Some(serde_json::json!({
            "single": r.attr_single,
            "private_bath": r.attr_private_bath,
            "window": r.attr_window,
            "quiet": r.attr_quiet,
            "near_nurses_base": r.attr_near_nurses_base,
            "accessible": r.attr_accessible,
            "bariatric": r.attr_bariatric,
            "isolation": r.attr_isolation,
            "monitored": r.attr_monitored,
        })),
        children_nodes: kids.iter().map(bed_node).collect(),
    }
}

/// A bed is a leaf. What keeps it from being deleted is any stay that ever
/// rode on it, not merely a live one — the same rule the delete endpoint
/// enforces, so the button here refuses before the click for the same
/// reason the server refuses after it. Retiring a used bed is
/// `is_active = false`, which is what that flag is for.
fn bed_node(b: &BedRow) -> StructureNode {
    let counts = NodeCounts {
        children: 0,
        beds: 1,
        stays: b.stays,
        unit_links: 0,
    };
    StructureNode {
        id: b.id,
        code: b.label.clone(),
        name: b.label.clone(),
        sort_order: 0,
        is_active: b.is_active,
        deletable: b.total_stays == 0,
        counts,
        color: None,
        parent_id: Some(b.room_id),
        primary_specialty_id: None,
        allowed_overflow_specialty_ids: None,
        allowed_band_codes: None,
        capacity: None,
        type_code: None,
        labels: None,
        profile_code: None,
        attributes: None,
        children_nodes: Vec::new(),
    }
}

#[derive(sqlx::FromRow)]
struct RoomRow {
    id: Uuid,
    unit_id: Uuid,
    label: String,
    capacity: i16,
    type_code: Option<String>,
    is_active: bool,
    attr_single: Option<bool>,
    attr_private_bath: Option<bool>,
    attr_window: Option<bool>,
    attr_quiet: Option<bool>,
    attr_near_nurses_base: Option<bool>,
    attr_accessible: Option<bool>,
    attr_bariatric: Option<bool>,
    attr_isolation: Option<bool>,
    attr_monitored: Option<bool>,
    beds: i64,
    stays: i64,
}

#[derive(sqlx::FromRow)]
struct BedRow {
    id: Uuid,
    room_id: Uuid,
    label: String,
    is_active: bool,
    stays: i64,
    /// Every stay, discharged ones included. `stays` only counts what is
    /// riding on the bed right now, which is not what the delete guard
    /// looks at — so `deletable` has to come from this, or the button
    /// lights up over a bed whose history would refuse it.
    total_stays: i64,
}

fn group<'a>(it: impl Iterator<Item = (Uuid, &'a UnitRow)>) -> HashMap<Uuid, Vec<&'a UnitRow>> {
    let mut m: HashMap<Uuid, Vec<&UnitRow>> = HashMap::new();
    for (k, v) in it {
        m.entry(k).or_default().push(v);
    }
    m
}

async fn load_hospital(state: &AppState) -> ApiResult<(Uuid, String, String, String)> {
    let h: Option<(Uuid, String, String, String)> =
        sqlx::query_as("SELECT id, code, name, timezone FROM hospitals ORDER BY id LIMIT 1")
            .fetch_optional(&state.pool)
            .await?;
    ApiError::required(h, "hospital")
}

// ---------------------------------------------------------------------------
// Writes
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct HospitalInput {
    pub name: String,
    pub timezone: String,
}

async fn update_hospital(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<HospitalInput>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    let name = clean(&body.name, "a hospital needs a name")?;
    // The timezone is the one setting here that changes what every other
    // screen means. A typo would not be cosmetic: it would move every
    // visiting window, every booking and every discharge hour by whatever
    // offset the wrong zone carries, and the operator would have no way to
    // see it. So it is parsed, not pattern-matched.
    let tz: chrono_tz::Tz = body.timezone.trim().parse().map_err(|_| {
        ApiError::BadRequest(format!("`{}` is not a timezone I know", body.timezone))
    })?;

    sqlx::query("UPDATE hospitals SET name = $2, timezone = $3 WHERE id = $1")
        .bind(id)
        .bind(&name)
        .bind(tz.name())
        .execute(&state.pool)
        .await?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "hospital.updated",
        "hospital",
        Some(id),
        serde_json::json!({ "name": name, "timezone": tz.name() }),
    )
    .await;
    Ok(Json(serde_json::json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct NodeInput {
    /// Only read on create. After that the code is fixed.
    pub code: Option<String>,
    pub name: String,
    pub parent_id: Option<Uuid>,
    pub color: Option<String>,
    pub sort_order: Option<i32>,
    pub is_active: Option<bool>,
    pub primary_specialty_id: Option<Uuid>,
    pub allowed_overflow_specialty_ids: Option<Vec<Uuid>>,
    pub allowed_band_codes: Option<Vec<String>>,
    /// Unit only: the profile that refines the hospital defaults for this ward.
    /// Absent keeps what is stored; a new unit defaults to `general`.
    pub profile_code: Option<String>,
    /// Specialty only: locale → name.
    pub labels: Option<HashMap<String, String>>,
}

fn clean(raw: &str, why: &str) -> Result<String, ApiError> {
    let t = raw.trim();
    ApiError::ensure(!t.is_empty(), ApiError::BadRequest, why)?;
    Ok(t.to_string())
}

/// Refuse a profile code the hospital does not know, or knows and has retired.
///
/// The FK would reject the unknown code anyway, but as a 500 with a Postgres
/// constraint name in it. This turns the same fact into a sentence the admin
/// can act on.
async fn require_profile(pool: &sqlx::PgPool, code: &str) -> ApiResult<()> {
    let row: Option<(bool,)> =
        sqlx::query_as("SELECT is_active FROM unit_profiles WHERE code = $1")
            .bind(code)
            .fetch_optional(pool)
            .await?;
    let Some((active,)) = row else {
        return Err(ApiError::BadRequest(format!(
            "`{code}` is not a unit profile this hospital knows"
        )));
    };
    ApiError::ensure(
        active,
        ApiError::BadRequest,
        format!("the unit profile `{code}` is retired and cannot be applied to a unit"),
    )?;
    Ok(())
}

#[derive(Serialize)]
pub struct UnitProfileView {
    pub code: String,
    /// The attribute defaults, as stored: name -> true.
    pub attrs: serde_json::Value,
    /// The matching policy, as stored. The general profile's is the hospital
    /// default; every other profile is layered on top of it.
    pub policy: serde_json::Value,
    pub is_active: bool,
    /// locale -> label, so the unit editor can show the name the admin reads.
    pub labels: HashMap<String, String>,
    pub sort_order: i32,
    /// Units pointing at this profile right now.
    pub units_using: i64,
    /// False while a unit still points here, and never for the default.
    pub deletable: bool,
}

/// The profile registry, for the unit editor's select and its own admin tab.
async fn list_unit_profiles(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<Vec<UnitProfileView>>> {
    user.require(Role::Admin)?;

    let rows: Vec<(String, serde_json::Value, serde_json::Value, bool, i32, i64)> = sqlx::query_as(
        "SELECT p.code, p.attrs, p.policy, p.is_active, p.sort_order,
                (SELECT count(*) FROM units u WHERE u.profile_code = p.code) AS units_using
           FROM unit_profiles p ORDER BY p.sort_order, p.code",
    )
    .fetch_all(&state.pool)
    .await?;

    let translations: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT p.code, t.locale, t.label
           FROM unit_profile_translations t
           JOIN unit_profiles p ON p.id = t.profile_id",
    )
    .fetch_all(&state.pool)
    .await?;

    let mut labels: HashMap<String, HashMap<String, String>> = HashMap::new();
    for (code, locale, label) in translations {
        labels.entry(code).or_default().insert(locale, label);
    }

    Ok(Json(
        rows.into_iter()
            .map(
                |(code, attrs, policy, is_active, sort_order, units_using)| {
                    // The default is never removable: new units land on it, so
                    // deleting it would leave the column's default dangling.
                    let deletable = units_using == 0 && code != "general";
                    UnitProfileView {
                        labels: labels.remove(&code).unwrap_or_default(),
                        code,
                        attrs,
                        policy,
                        is_active,
                        sort_order,
                        units_using,
                        deletable,
                    }
                },
            )
            .collect(),
    ))
}

#[derive(Deserialize)]
pub struct UnitProfileInput {
    /// Only read on create. After that the code is fixed.
    pub code: Option<String>,
    /// Attribute name -> true. `false` is normalised away: a default of false
    /// is the same as absent, and storing it would read as an opinion.
    pub attrs: Option<serde_json::Value>,
    pub labels: Option<HashMap<String, String>>,
    /// The matching policy: weights, escalations and ignores. Validated by
    /// deserializing, so a malformed severity is a 400 rather than a policy
    /// that silently does nothing.
    pub policy: Option<serde_json::Value>,
    pub sort_order: Option<i32>,
    pub is_active: Option<bool>,
}

/// Lowercase, unlike the structural codes: these are registry codes people
/// type (`ehpad`, `autisme`), not identifiers baked into room labels.
fn require_profile_code(raw: &Option<String>) -> Result<String, ApiError> {
    let c = raw
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_lowercase());
    ApiError::ensure(
        c.is_some(),
        ApiError::BadRequest,
        "a profile code is required, and cannot be left blank",
    )?;
    Ok(c.unwrap())
}

/// Accept only known attribute names set to `true`.
///
/// An unknown name would be stored and silently ignored by the loader, which is
/// worse than a 400: the profile would look configured and change nothing.
fn validate_profile_attrs(raw: &serde_json::Value) -> ApiResult<serde_json::Value> {
    let obj = raw
        .as_object()
        .ok_or_else(|| ApiError::BadRequest("attrs must be a JSON object".into()))?;
    let mut out = serde_json::Map::new();
    for (name, value) in obj {
        let Some(attr) = pm_core::grade::Attr::parse(name) else {
            return Err(ApiError::BadRequest(format!(
                "unknown room attribute `{name}`"
            )));
        };
        let on = value
            .as_bool()
            .ok_or_else(|| ApiError::BadRequest(format!("`{name}` must be true or false")))?;
        if on {
            out.insert(attr.as_str().to_owned(), serde_json::Value::Bool(true));
        }
    }
    Ok(serde_json::Value::Object(out))
}

/// Refuse a policy that cannot be deserialized.
///
/// A malformed severity (`"escalate": {"mixed_age_bands": "hard"}`) would be
/// stored and then ignored by `unwrap_or_default`, producing a profile that
/// looks configured and changes nothing. Refusing it at the boundary turns a
/// silent no-op into a sentence.
fn validate_policy(raw: &serde_json::Value) -> ApiResult<serde_json::Value> {
    if !raw.is_object() {
        return Err(ApiError::BadRequest("policy must be a JSON object".into()));
    }
    serde_json::from_value::<PlacementPolicy>(raw.clone())
        .map_err(|e| ApiError::BadRequest(format!("invalid placement policy: {e}")))?;
    Ok(raw.clone())
}

async fn write_profile_labels(
    pool: &sqlx::PgPool,
    id: Uuid,
    labels: &HashMap<String, String>,
) -> ApiResult<()> {
    sqlx::query("DELETE FROM unit_profile_translations WHERE profile_id = $1")
        .bind(id)
        .execute(pool)
        .await?;
    for (locale, label) in labels {
        let label = label.trim();
        if label.is_empty() {
            continue;
        }
        sqlx::query(
            "INSERT INTO unit_profile_translations (profile_id, locale, label) VALUES ($1,$2,$3)",
        )
        .bind(id)
        .bind(locale.as_str())
        .bind(label)
        .execute(pool)
        .await?;
    }
    Ok(())
}

async fn create_unit_profile(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<UnitProfileInput>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    let code = require_profile_code(&body.code)?;
    let empty = serde_json::json!({});
    let attrs = validate_profile_attrs(body.attrs.as_ref().unwrap_or(&empty))?;
    let labels = body.labels.clone().unwrap_or_default();
    ApiError::ensure(
        labels
            .get("fr")
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false),
        ApiError::BadRequest,
        "a unit profile needs a French label",
    )?;

    let id = Uuid::now_v7();
    let policy = match &body.policy {
        Some(raw) => validate_policy(raw)?,
        None => serde_json::json!({}),
    };
    sqlx::query(
        "INSERT INTO unit_profiles (id, code, attrs, policy, sort_order, is_active)
         VALUES ($1,$2,$3,$4,$5,$6)",
    )
    .bind(id)
    .bind(&code)
    .bind(&attrs)
    .bind(&policy)
    .bind(body.sort_order.unwrap_or(0))
    .bind(body.is_active.unwrap_or(true))
    .execute(&state.pool)
    .await
    .map_err(unique_as_conflict(
        "a unit profile with that code already exists",
    ))?;

    write_profile_labels(&state.pool, id, &labels).await?;
    crate::audit::record(
        &state.pool,
        Some(&user),
        "unit_profile.created",
        "unit_profile",
        Some(id),
        serde_json::json!({ "code": code, "attrs": attrs }),
    )
    .await;

    Ok(Json(
        serde_json::json!({ "ok": true, "id": id, "code": code }),
    ))
}

async fn update_unit_profile(
    State(state): State<AppState>,
    user: AuthUser,
    Path(code): Path<String>,
    Json(body): Json<UnitProfileInput>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;

    let existing: Option<(Uuid,)> = sqlx::query_as("SELECT id FROM unit_profiles WHERE code = $1")
        .bind(&code)
        .fetch_optional(&state.pool)
        .await?;
    let (id,) = ApiError::required(existing, "unit profile")?;

    if let Some(raw) = &body.attrs {
        let attrs = validate_profile_attrs(raw)?;
        sqlx::query("UPDATE unit_profiles SET attrs = $2 WHERE code = $1")
            .bind(&code)
            .bind(&attrs)
            .execute(&state.pool)
            .await?;
    }
    if let Some(raw) = &body.policy {
        let policy = validate_policy(raw)?;
        sqlx::query("UPDATE unit_profiles SET policy = $2 WHERE code = $1")
            .bind(&code)
            .bind(&policy)
            .execute(&state.pool)
            .await?;
    }
    if let Some(active) = body.is_active {
        sqlx::query("UPDATE unit_profiles SET is_active = $2 WHERE code = $1")
            .bind(&code)
            .bind(active)
            .execute(&state.pool)
            .await?;
    }
    if let Some(sort) = body.sort_order {
        sqlx::query("UPDATE unit_profiles SET sort_order = $2 WHERE code = $1")
            .bind(&code)
            .bind(sort)
            .execute(&state.pool)
            .await?;
    }
    if let Some(labels) = &body.labels {
        ApiError::ensure(
            labels
                .get("fr")
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false),
            ApiError::BadRequest,
            "a unit profile needs a French label",
        )?;
        write_profile_labels(&state.pool, id, labels).await?;
    }

    crate::audit::record(
        &state.pool,
        Some(&user),
        "unit_profile.updated",
        "unit_profile",
        Some(id),
        serde_json::json!({ "code": code }),
    )
    .await;

    Ok(Json(serde_json::json!({ "ok": true, "code": code })))
}

async fn delete_unit_profile(
    State(state): State<AppState>,
    user: AuthUser,
    Path(code): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;

    // The default is the column's default; removing it would leave every new
    // unit pointing at nothing.
    ApiError::ensure(
        code != "general",
        ApiError::BadRequest,
        "the general profile is the default for every unit and cannot be removed",
    )?;

    let used: i64 = sqlx::query_scalar("SELECT count(*) FROM units WHERE profile_code = $1")
        .bind(&code)
        .fetch_one(&state.pool)
        .await?;
    ApiError::ensure(
        used == 0,
        ApiError::Conflict,
        format!("{used} unit(s) still use this profile"),
    )?;

    let res = sqlx::query("DELETE FROM unit_profiles WHERE code = $1")
        .bind(&code)
        .execute(&state.pool)
        .await?;
    ApiError::ensure(
        res.rows_affected() > 0,
        ApiError::NotFound,
        "that unit profile was not found",
    )?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "unit_profile.deleted",
        "unit_profile",
        None,
        serde_json::json!({ "code": code }),
    )
    .await;

    Ok(Json(serde_json::json!({ "ok": true })))
}

/// The code is chosen once and then fixed. Everything downstream — room
/// labels, the band arrays, the way a ward refers to itself at the desk —
/// is written against it, so changing it later leaves the new code and the
/// old labels both true at once.
fn require_code(raw: &Option<String>) -> Result<String, ApiError> {
    let c = raw
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_uppercase());
    ApiError::ensure(
        c.is_some(),
        ApiError::BadRequest,
        "a code is required, and cannot be left blank",
    )?;
    Ok(c.unwrap())
}

/// Every write answers `{ ok, id }` and nothing more. The tree is small and
/// the caller is about to redraw all of it anyway; returning a half-populated
/// node would just give the UI a second, worse copy of the truth to get wrong.
async fn create_building(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<NodeInput>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    let hospital = load_hospital(&state).await?;
    let code = require_code(&body.code)?;
    let name = clean(&body.name, "a building needs a name")?;
    let id = Uuid::now_v7();

    sqlx::query(
        "INSERT INTO buildings (id, hospital_id, code, name, sort_order)
         VALUES ($1,$2,$3,$4,$5)",
    )
    .bind(id)
    .bind(hospital.0)
    .bind(&code)
    .bind(&name)
    .bind(body.sort_order.unwrap_or(0))
    .execute(&state.pool)
    .await
    .map_err(unique_as_conflict(
        "a building with that code already exists",
    ))?;

    audit(&state, &user, "building.created", "building", id, &body).await;
    Ok(Json(serde_json::json!({ "ok": true, "id": id })))
}

async fn update_building(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<NodeInput>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    let name = clean(&body.name, "a building needs a name")?;
    let res = sqlx::query("UPDATE buildings SET name = $2, sort_order = $3 WHERE id = $1")
        .bind(id)
        .bind(&name)
        .bind(body.sort_order.unwrap_or(0))
        .execute(&state.pool)
        .await?;
    ApiError::ensure(
        res.rows_affected() > 0,
        ApiError::NotFound,
        "that building was not found",
    )?;
    audit(&state, &user, "building.updated", "building", id, &body).await;
    Ok(Json(serde_json::json!({ "ok": true, "id": id })))
}

async fn delete_building(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    let kids: i64 = sqlx::query_scalar("SELECT count(*) FROM poles WHERE building_id = $1")
        .bind(id)
        .fetch_one(&state.pool)
        .await?;
    ApiError::ensure(
        kids == 0,
        ApiError::Conflict,
        format!("{kids} pôles still hang off that building"),
    )?;
    let res = sqlx::query("DELETE FROM buildings WHERE id = $1")
        .bind(id)
        .execute(&state.pool)
        .await?;
    ApiError::ensure(
        res.rows_affected() > 0,
        ApiError::NotFound,
        "that building was not found",
    )?;
    crate::audit::record(
        &state.pool,
        Some(&user),
        "building.deleted",
        "building",
        Some(id),
        serde_json::json!({}),
    )
    .await;
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn create_pole(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<NodeInput>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    let building = ApiError::required(body.parent_id, "the building it belongs to")?;
    let code = require_code(&body.code)?;
    let name = clean(&body.name, "a pôle needs a name")?;
    let id = Uuid::now_v7();

    sqlx::query(
        "INSERT INTO poles (id, building_id, code, name, color, sort_order)
         VALUES ($1,$2,$3,$4,$5,$6)",
    )
    .bind(id)
    .bind(building)
    .bind(&code)
    .bind(&name)
    .bind(body.color.clone())
    .bind(body.sort_order.unwrap_or(0))
    .execute(&state.pool)
    .await
    .map_err(unique_as_conflict(
        "a pôle with that code already exists in that building",
    ))?;

    audit(&state, &user, "pole.created", "pole", id, &body).await;
    Ok(Json(serde_json::json!({ "ok": true, "id": id })))
}

async fn update_pole(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<NodeInput>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    let name = clean(&body.name, "a pôle needs a name")?;
    // Two static statements rather than one built up a clause at a time: a
    // moved pôle and a merely-renamed one are different writes, and spelling
    // both out beats a dynamic string somebody has to audit for injection.
    let res = match body.parent_id {
        Some(building) => {
            sqlx::query(
                "UPDATE poles SET name = $2, color = $3, sort_order = $4, building_id = $5
                  WHERE id = $1",
            )
            .bind(id)
            .bind(&name)
            .bind(body.color.clone())
            .bind(body.sort_order.unwrap_or(0))
            .bind(building)
            .execute(&state.pool)
            .await?
        }
        None => {
            sqlx::query("UPDATE poles SET name = $2, color = $3, sort_order = $4 WHERE id = $1")
                .bind(id)
                .bind(&name)
                .bind(body.color.clone())
                .bind(body.sort_order.unwrap_or(0))
                .execute(&state.pool)
                .await?
        }
    };
    ApiError::ensure(
        res.rows_affected() > 0,
        ApiError::NotFound,
        "that pôle was not found",
    )?;
    audit(&state, &user, "pole.updated", "pole", id, &body).await;
    Ok(Json(serde_json::json!({ "ok": true, "id": id })))
}

async fn delete_pole(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    let kids: i64 = sqlx::query_scalar("SELECT count(*) FROM units WHERE pole_id = $1")
        .bind(id)
        .fetch_one(&state.pool)
        .await?;
    ApiError::ensure(
        kids == 0,
        ApiError::Conflict,
        format!("{kids} unités still hang off that pôle"),
    )?;
    let res = sqlx::query("DELETE FROM poles WHERE id = $1")
        .bind(id)
        .execute(&state.pool)
        .await?;
    ApiError::ensure(
        res.rows_affected() > 0,
        ApiError::NotFound,
        "that pôle was not found",
    )?;
    crate::audit::record(
        &state.pool,
        Some(&user),
        "pole.deleted",
        "pole",
        Some(id),
        serde_json::json!({}),
    )
    .await;
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn create_unit(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<NodeInput>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    let pole = ApiError::required(body.parent_id, "the pôle it belongs to")?;
    let code = require_code(&body.code)?;
    let name = clean(&body.name, "an unité needs a name")?;
    let id = Uuid::now_v7();
    let profile = match &body.profile_code {
        Some(code) => {
            require_profile(&state.pool, code).await?;
            code.clone()
        }
        None => "general".to_string(),
    };

    sqlx::query(
        "INSERT INTO units (id, pole_id, code, name, primary_specialty_id,
                          allowed_overflow_specialty_ids, allowed_band_codes, profile_code,
                          is_active, sort_order)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)",
    )
    .bind(id)
    .bind(pole)
    .bind(&code)
    .bind(&name)
    .bind(body.primary_specialty_id)
    .bind(
        body.allowed_overflow_specialty_ids
            .clone()
            .unwrap_or_default(),
    )
    .bind(body.allowed_band_codes.clone())
    .bind(&profile)
    .bind(body.is_active.unwrap_or(true))
    .bind(body.sort_order.unwrap_or(0))
    .execute(&state.pool)
    .await
    .map_err(unique_as_conflict(
        "an unité with that code already exists in that pôle",
    ))?;

    audit(&state, &user, "unit.created", "unit", id, &body).await;
    Ok(Json(serde_json::json!({ "ok": true, "id": id })))
}

async fn update_unit(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<NodeInput>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    let name = clean(&body.name, "an unité needs a name")?;
    if let Some(code) = &body.profile_code {
        require_profile(&state.pool, code).await?;
    }
    let res = sqlx::query(
        "UPDATE units SET name = $2,
                primary_specialty_id = $3,
                allowed_overflow_specialty_ids = $4,
                allowed_band_codes = $5,
                is_active = $6,
                sort_order = $7,
                profile_code = COALESCE($8, profile_code)
         WHERE id = $1",
    )
    .bind(id)
    .bind(&name)
    .bind(body.primary_specialty_id)
    .bind(
        body.allowed_overflow_specialty_ids
            .clone()
            .unwrap_or_default(),
    )
    .bind(body.allowed_band_codes.clone())
    .bind(body.is_active.unwrap_or(true))
    .bind(body.sort_order.unwrap_or(0))
    .bind(body.profile_code.clone())
    .execute(&state.pool)
    .await?;
    ApiError::ensure(
        res.rows_affected() > 0,
        ApiError::NotFound,
        "that unité was not found",
    )?;
    audit(&state, &user, "unit.updated", "unit", id, &body).await;
    Ok(Json(serde_json::json!({ "ok": true, "id": id })))
}

async fn delete_unit(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;

    // The schema would have cascaded the rooms and their beds away, and left
    // the stays pointing at a unit that no longer exists — `unit_id` is
    // NOT NULL with no cascade, so Postgres would have refused with an error
    // nobody could read. Checked here instead, with the numbers named.
    let rooms: i64 = sqlx::query_scalar("SELECT count(*) FROM rooms WHERE unit_id = $1")
        .bind(id)
        .fetch_one(&state.pool)
        .await?;
    let stays: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM stays WHERE unit_id = $1 AND status IN ('planned','active')",
    )
    .bind(id)
    .fetch_one(&state.pool)
    .await?;
    ApiError::ensure(
        rooms == 0,
        ApiError::Conflict,
        format!("{rooms} chambres sont encore dans cette unité"),
    )?;
    ApiError::ensure(
        stays == 0,
        ApiError::Conflict,
        format!("{stays} séjours en cours ou planifiés sont encore dans cette unité"),
    )?;

    let res = sqlx::query("DELETE FROM units WHERE id = $1")
        .bind(id)
        .execute(&state.pool)
        .await?;
    ApiError::ensure(
        res.rows_affected() > 0,
        ApiError::NotFound,
        "that unité was not found",
    )?;
    crate::audit::record(
        &state.pool,
        Some(&user),
        "unit.deleted",
        "unit",
        Some(id),
        serde_json::json!({}),
    )
    .await;
    Ok(Json(serde_json::json!({ "ok": true })))
}

// ---------------------------------------------------------------------------
// Rooms
// ---------------------------------------------------------------------------

/// A room is the only node in this tree that carries a *number* people act on.
/// `capacity` is what `rules.rs` enforces when a third occupant is proposed
/// for a two-bed room, so it is not decoration — and the type next to it is
/// the claim about what the room is for. The two have to agree.
///
/// That agreement is the whole reason `room_types` carries `min_beds` and
/// `max_beds` rather than just a label and a colour. A type that the number
/// beside it can contradict is a sticker, not a type: the admin could mark a
/// three-bed ward "chambre simple", the cockpit would say single, and the
/// engine would go on placing three people in it. So the check runs on the
/// way in, on create and on update, against the type that is *resulting* from
/// the write — not merely the one that was sent.
#[derive(Deserialize)]
pub struct RoomInput {
    /// Rooms have no code column: the label is the identifier, unique inside
    /// the unit. Accepted so the same admin form shape posts here as to the
    /// other registries, and ignored thereafter. Read off the wire by
    /// serde and dropped, which is the whole of its job — hence the allow.
    #[allow(dead_code)]
    pub code: Option<String>,
    /// Mapped onto `rooms.label`.
    pub name: String,
    /// The unit this room belongs to.
    pub parent_id: Option<Uuid>,
    pub type_code: Option<String>,
    pub capacity: Option<i16>,
    pub gender_policy: Option<String>,
    pub is_active: Option<bool>,
    /// Attribute overrides. A key present with `null` means "inherit the
    /// unit's profile"; `true`/`false` means the room decided. The whole map
    /// is replaced when present, so leaving it out keeps what is stored.
    pub attributes: Option<HashMap<String, Option<bool>>>,
    /// Rooms have no sort_order column; they order by label. Accepted for
    /// shape parity and deliberately not written.
    #[allow(dead_code)]
    pub sort_order: Option<i32>,
}

/// Pull the nine attribute columns out of the submitted map.
///
/// A missing key and a `null` value both mean "inherit": the editor sends the
/// full map anyway, so a key that is absent is a caller who did not think
/// about that attribute, and inheriting is the only safe reading of that.
fn attr_cols(attrs: &Option<HashMap<String, Option<bool>>>) -> [Option<bool>; 9] {
    let get = |k: &str| attrs.as_ref().and_then(|m| m.get(k)).copied().flatten();
    [
        get("single"),
        get("private_bath"),
        get("window"),
        get("quiet"),
        get("near_nurses_base"),
        get("accessible"),
        get("bariatric"),
        get("isolation"),
        get("monitored"),
    ]
}

#[derive(sqlx::FromRow)]
struct RoomTypeDef {
    code: String,
    min_beds: i16,
    max_beds: i16,
    is_active: bool,
    label_fr: Option<String>,
}

/// `allow_retired` is true only when the code came from the room's own row
/// rather than from the caller. Retiring a type stops it being *applied* to
/// a room; it does not freeze the rooms that already carry one. Otherwise a
/// rename of a ten-year-old room would fail because of something the admin
/// did to the registry afterwards, and the retirement would quietly become
/// a lock on rows nobody meant to lock.
async fn load_room_type(
    pool: &sqlx::PgPool,
    code: &str,
    allow_retired: bool,
) -> ApiResult<RoomTypeDef> {
    let t: Option<RoomTypeDef> = sqlx::query_as(
        "SELECT t.code, t.min_beds, t.max_beds, t.is_active,
                (SELECT label FROM room_type_translations WHERE type_id = t.id AND locale = 'fr') AS label_fr
           FROM room_types t WHERE t.code = $1",
    )
    .bind(code)
    .fetch_optional(pool)
    .await?;
    // 400 rather than 404: the caller is not looking for a room type, they
    // are naming one on the way into a write, and a wrong name is their
    // mistake, not a missing resource.
    let Some(t) = t else {
        return Err(ApiError::BadRequest(format!(
            "`{code}` is not a room type this hospital knows"
        )));
    };
    // An inactive type is refused rather than silently accepted: the type is
    // retired precisely because it should stop being applied to rooms, and a
    // caller who typed the code by hand would otherwise keep using it.
    if !allow_retired {
        ApiError::ensure(
            t.is_active,
            ApiError::BadRequest,
            format!("the room type `{code}` is retired and cannot be applied to a room"),
        )?;
    }
    Ok(t)
}

/// The consistency rule, in one place so create and update cannot drift apart.
fn check_capacity(t: &RoomTypeDef, capacity: i16) -> Result<(), ApiError> {
    if capacity >= t.min_beds && capacity <= t.max_beds {
        return Ok(());
    }
    let label = t
        .label_fr
        .clone()
        .unwrap_or_else(|| t.code.clone())
        .to_lowercase();
    let holds = if t.min_beds == t.max_beds {
        format!(
            "{} bed{}",
            t.min_beds,
            if t.min_beds == 1 { "" } else { "s" }
        )
    } else {
        format!("{} to {} beds", t.min_beds, t.max_beds)
    };
    Err(ApiError::BadRequest(format!(
        "a {label} holds {holds}, not {capacity}"
    )))
}

/// The range the column itself admits. The database enforces this too, but
/// its idea of a failed check is a 500 quoting a constraint name, and a
/// capacity of zero is a thing a form with an empty number box sends.
fn check_capacity_range(capacity: i16) -> Result<(), ApiError> {
    ApiError::ensure(
        (1..=24).contains(&capacity),
        ApiError::BadRequest,
        format!("capacity has to be between 1 and 24, not {capacity}"),
    )?;
    Ok(())
}

/// The same lie, one level down.
///
/// The type bounds what a room of that kind may hold; the beds standing in
/// the room bound what this room holds. A capacity below the second says the
/// room has fewer places than there are frames bolted to the floor, and the
/// consequence is worse than a number being untidy: the extra bed cannot be
/// assigned to anybody, because the placement engine stops at the number
/// rather than at the furniture. A room quietly holding one bed nobody can
/// reach is worse than a room that cannot be saved.
///
/// Every bed counts, not only the active ones. Nothing in the running API
/// moves a bed into or out of a room — they arrive with the seed and stay
/// where they were put — so a rule that looked only at active beds would
/// not be a finer distinction, it would be a door left open for the day
/// somebody adds one.
fn check_capacity_against_beds(beds: i64, capacity: i16) -> Result<(), ApiError> {
    ApiError::ensure(
        capacity as i64 >= beds,
        ApiError::BadRequest,
        format!(
            "{beds} {} already in this room, it cannot hold {capacity}",
            if beds == 1 { "bed is" } else { "beds are" }
        ),
    )?;
    Ok(())
}

fn clean_gender_policy(raw: &str) -> Result<String, ApiError> {
    ApiError::ensure(
        matches!(raw, "same_sex" | "any" | "female_only" | "male_only"),
        ApiError::BadRequest,
        "gender_policy is same_sex, any, female_only or male_only",
    )?;
    Ok(raw.to_string())
}

async fn create_room(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<RoomInput>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    let unit = ApiError::required(body.parent_id, "the unité it belongs to")?;
    let label = clean(&body.name, "a room needs a label")?;

    let unit_exists: Option<(String,)> = sqlx::query_as("SELECT name FROM units WHERE id = $1")
        .bind(unit)
        .fetch_optional(&state.pool)
        .await?;
    ApiError::required(unit_exists, "unité")?;

    let rtype = match &body.type_code {
        Some(c) => Some(load_room_type(&state.pool, c, false).await?),
        None => None,
    };

    // With no number given, the type's own floor is the only honest default:
    // it is by definition inside the band the type admits.
    let capacity = body
        .capacity
        .or_else(|| rtype.as_ref().map(|t| t.min_beds))
        .unwrap_or(1);
    check_capacity_range(capacity)?;
    if let Some(t) = &rtype {
        check_capacity(t, capacity)?;
    }

    let gender = clean_gender_policy(body.gender_policy.as_deref().unwrap_or("same_sex"))?;

    let id = Uuid::now_v7();
    let [single, private_bath, window, quiet, near_nurses_base, accessible, bariatric, isolation, monitored] =
        attr_cols(&body.attributes);
    sqlx::query(
        "INSERT INTO rooms (id, unit_id, label, capacity, gender_policy, type_code, is_active,
                            attr_single, attr_private_bath, attr_window, attr_quiet,
                            attr_near_nurses_base, attr_accessible, attr_bariatric,
                            attr_isolation, attr_monitored)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16)",
    )
    .bind(id)
    .bind(unit)
    .bind(&label)
    .bind(capacity)
    .bind(&gender)
    .bind(rtype.as_ref().map(|t| t.code.clone()))
    .bind(body.is_active.unwrap_or(true))
    .bind(single)
    .bind(private_bath)
    .bind(window)
    .bind(quiet)
    .bind(near_nurses_base)
    .bind(accessible)
    .bind(bariatric)
    .bind(isolation)
    .bind(monitored)
    .execute(&state.pool)
    .await
    .map_err(unique_as_conflict(
        "a room with that label already exists in that unité",
    ))?;

    audit_room(&state, &user, "room.created", id, &body).await;
    Ok(Json(serde_json::json!({ "ok": true, "id": id })))
}

async fn update_room(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<RoomInput>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    let label = clean(&body.name, "a room needs a label")?;

    let existing: Option<(i16, Option<String>, String)> =
        sqlx::query_as("SELECT capacity, type_code, gender_policy FROM rooms WHERE id = $1")
            .bind(id)
            .fetch_optional(&state.pool)
            .await?;
    let (cur_capacity, cur_type, cur_gender) = ApiError::required(existing, "room")?;

    // Absent means *unchanged*, not *defaulted*. A form that posts only the
    // fields it showed would otherwise reset a twelve-bed open space to one
    // bed because nobody rendered the capacity box.
    let capacity = body.capacity.unwrap_or(cur_capacity);
    check_capacity_range(capacity)?;

    // The type that *results* from this write: the one that was sent, or the
    // one the room already carries if nothing was sent. Getting this right
    // matters twice over. Bind only what was sent, and a PUT that leaves the
    // type out wipes the room's type to null. Check only what was sent, and a
    // PUT that leaves the type out skips the check outright — so
    // `PUT {name, capacity: 3}` walks straight past a `double`'s ceiling of
    // two, which is the blind write this whole check exists to stop, coming
    // in through the door the tree prefill just opened.
    let resulting_code = match &body.type_code {
        Some(c) => Some(c.clone()),
        None => cur_type.clone(),
    };

    // Worth checking only when the write can actually move the pair. A pure
    // rename touches neither the capacity nor the type, and a room carrying a
    // contradiction left over from before is not that rename's to answer for.
    if body.capacity.is_some() || body.type_code.is_some() {
        if let Some(code) = &resulting_code {
            // A code the caller named has to be a live one; a code the room
            // already had is allowed to be retired. See `load_room_type`.
            let t = load_room_type(&state.pool, code, body.type_code.is_none()).await?;
            check_capacity(&t, capacity)?;
        }
        // The type bounds what a room of that kind may hold; the beds
        // standing in the room bound what this room holds. A capacity below
        // the second is the same lie one level down: the room claims fewer
        // places than there are frames on the floor, and the extra bed
        // becomes unplaceable.
        if body.capacity.is_some() {
            let beds: i64 = sqlx::query_scalar("SELECT count(*) FROM beds WHERE room_id = $1")
                .bind(id)
                .fetch_one(&state.pool)
                .await?;
            check_capacity_against_beds(beds, capacity)?;
        }
    }

    let gender = match &body.gender_policy {
        Some(g) => clean_gender_policy(g)?,
        None => cur_gender,
    };

    let res = sqlx::query(
        "UPDATE rooms SET label = $2, capacity = $3, gender_policy = $4,
                type_code = $5, is_active = $6
         WHERE id = $1",
    )
    .bind(id)
    .bind(&label)
    .bind(capacity)
    .bind(&gender)
    .bind(resulting_code)
    .bind(body.is_active.unwrap_or(true))
    .execute(&state.pool)
    .await?;
    ApiError::ensure(
        res.rows_affected() > 0,
        ApiError::NotFound,
        "that room was not found",
    )?;

    // The overrides are written only when the caller sent them. A rename that
    // leaves `attributes` out must not reset a room that was deliberately
    // marked accessible — the same rule as every other nullable column.
    if body.attributes.is_some() {
        let [single, private_bath, window, quiet, near_nurses_base, accessible, bariatric, isolation, monitored] =
            attr_cols(&body.attributes);
        sqlx::query(
            "UPDATE rooms SET attr_single = $2, attr_private_bath = $3, attr_window = $4,
                    attr_quiet = $5, attr_near_nurses_base = $6, attr_accessible = $7,
                    attr_bariatric = $8, attr_isolation = $9, attr_monitored = $10
              WHERE id = $1",
        )
        .bind(id)
        .bind(single)
        .bind(private_bath)
        .bind(window)
        .bind(quiet)
        .bind(near_nurses_base)
        .bind(accessible)
        .bind(bariatric)
        .bind(isolation)
        .bind(monitored)
        .execute(&state.pool)
        .await?;
    }

    audit_room(&state, &user, "room.updated", id, &body).await;
    Ok(Json(serde_json::json!({ "ok": true, "id": id })))
}

async fn delete_room(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;

    // Any bed at all, not merely any *occupied* bed. The schema would have
    // cascaded the beds away and left their stays pointing at rows that no
    // longer exist; and even an empty bed is a thing somebody built on
    // purpose. Deleting the beds is a separate deliberate act, so the room
    // does not do it by accident.
    let beds: i64 = sqlx::query_scalar("SELECT count(*) FROM beds WHERE room_id = $1")
        .bind(id)
        .fetch_one(&state.pool)
        .await?;
    ApiError::ensure(
        beds == 0,
        ApiError::Conflict,
        format!("{beds} lits sont encore dans cette chambre"),
    )?;

    let res = sqlx::query("DELETE FROM rooms WHERE id = $1")
        .bind(id)
        .execute(&state.pool)
        .await?;
    ApiError::ensure(
        res.rows_affected() > 0,
        ApiError::NotFound,
        "that room was not found",
    )?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "room.deleted",
        "room",
        Some(id),
        serde_json::json!({}),
    )
    .await;
    Ok(Json(serde_json::json!({ "ok": true })))
}

// ---------------------------------------------------------------------------
// Beds
// ---------------------------------------------------------------------------
//
// The room is what a ward talks about; the bed is what it has to stand up.
// Only the seed could ever lay one, which meant the answer to "we have
// opened a four-bed room" was to edit Rust and rebuild the binary already
// running on the ward server — the one thing the single-exe design rules
// out. `delete_room` has been refusing while beds remain, on the grounds
// that removing beds is a separate deliberate act. This is that act.
//
// `label` and `count` are alternatives, not combinable. A ward fitting out
// a room wants four beds at once, not four clicks; a ward fixing one bed
// wants a label. Sending both is refused rather than guessed at, because
// "make four beds, the first of which is called X" and "make one bed
// called X and four more besides" are different requests and neither is
// obviously what was meant.

#[derive(Deserialize)]
pub struct BedInput {
    /// The room the bed stands in. Required on create.
    pub room_id: Option<Uuid>,
    /// One bed, named by hand. Mutually exclusive with `count`.
    pub label: Option<String>,
    /// Several beds at once, named by the room's own convention.
    pub count: Option<i16>,
    /// Nudge added to the grade the room's attributes compute.
    pub grade_adjust: Option<i16>,
    /// A grade that bypasses the room's attributes entirely.
    ///
    /// A double option on purpose: `{"grade_override": null}` clears a
    /// manual grade back to the computed one, while leaving the key out
    /// keeps what is stored. A single option cannot tell those two apart,
    /// which would make an override permanent the moment it is set — and an
    /// override put in years ago by someone who has since left is precisely
    /// the thing a new admin needs to be able to undo.
    ///
    /// `i16` because the column is `smallint` and sqlx has no `u8` for
    /// Postgres; the range is checked rather than trusted.
    #[serde(default, deserialize_with = "crate::api::clearable")]
    pub grade_override: Option<Option<i16>>,
    pub is_active: Option<bool>,
}

#[derive(Deserialize)]
pub struct BedQuery {
    /// Restrict to one room.
    pub room: Option<Uuid>,
}

#[derive(Serialize, sqlx::FromRow)]
struct BedView {
    id: Uuid,
    room_id: Uuid,
    room_label: String,
    label: String,
    grade_adjust: i16,
    /// `smallint` in the column. sqlx has no `u8` for Postgres, so this
    /// stays `i16` at the boundary and narrows only where the core model
    /// asks for it — the same way the loader does.
    grade_override: Option<i16>,
    is_active: bool,
    /// Planned or active stays on this bed right now.
    occupied: i64,
    /// Every stay this bed has ever had. What makes it undeletable.
    stay_history: i64,
}

/// The seed's own labelling convention, so a bed laid through the API is
/// indistinguishable from one the seed laid: a single carries the room's
/// label plain, a shared room letters its beds A, B, C.
///
/// Past Z the letters run out and numbers take over. A twenty-seven-bed room
/// is not a thing that happens; a function that panics on one is a thing
/// somebody could write.
///
/// Shared with the plan blanc module, which lays surge beds into rooms that
/// already have beds in them. Two rules for what a bed is called means two
/// chances for a surge bed to arrive with a label the ward cannot place.
pub(crate) fn bed_label(room_label: &str, capacity: i16, index: i64) -> String {
    if capacity <= 1 && index == 0 {
        return room_label.to_string();
    }
    if index < 26 {
        format!("{room_label}{}", (b'A' + index as u8) as char)
    } else {
        format!("{room_label}{}", index + 1)
    }
}

/// A manual grade is *stored*, not clamped, while the board shows the
/// clamped result. Accept `99` and the row says 99 and the screen says 5:
/// two truths about one bed, and only one of them is visible. So the
/// boundary is enforced on the way in rather than papered over on the way
/// out, the same reason `check_capacity_range` exists.
fn check_grade(g: Option<i16>) -> Result<Option<i16>, ApiError> {
    if let Some(g) = g {
        ApiError::ensure(
            (i16::from(pm_core::MIN_GRADE)..=i16::from(pm_core::MAX_GRADE)).contains(&g),
            ApiError::BadRequest,
            format!(
                "grade_override must be between {} and {}",
                pm_core::MIN_GRADE,
                pm_core::MAX_GRADE
            ),
        )?;
    }
    Ok(g)
}

async fn list_beds(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<BedQuery>,
) -> ApiResult<Json<Vec<BedView>>> {
    // Admin, like every other read in this module. The route sits under
    // /api/admin but nothing there is enforced by the nest — each handler
    // guards itself, so a read left unguarded is a read anyone with a
    // login can make, grades included.
    user.require(Role::Admin)?;

    let rows: Vec<BedView> = sqlx::query_as(
        "SELECT b.id, b.room_id, r.label AS room_label, b.label, b.grade_adjust,
                b.grade_override, b.is_active,
                (SELECT count(*) FROM stays s
                  WHERE s.bed_id = b.id AND s.status IN ('planned','active')) AS occupied,
                (SELECT count(*) FROM stays s WHERE s.bed_id = b.id) AS stay_history
           FROM beds b JOIN rooms r ON r.id = b.room_id
          WHERE $1::uuid IS NULL OR b.room_id = $1
          ORDER BY r.label, b.label",
    )
    .bind(q.room)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(rows))
}

async fn create_bed(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<BedInput>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;

    let room_id = ApiError::required(body.room_id, "the room it stands in")?;
    let room: Option<(String, i16)> =
        sqlx::query_as("SELECT label, capacity FROM rooms WHERE id = $1")
            .bind(room_id)
            .fetch_optional(&state.pool)
            .await?;
    let (room_label, capacity) = ApiError::required(room, "room")?;

    let given = body
        .label
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());
    let both = given.is_some() && body.count.is_some();
    let neither = given.is_none() && body.count.is_none();
    ApiError::ensure(
        !both && !neither,
        ApiError::BadRequest,
        "give either a label for one bed, or a count to lay several — not both, and not neither",
    )?;

    let existing: i64 = sqlx::query_scalar("SELECT count(*) FROM beds WHERE room_id = $1")
        .bind(room_id)
        .fetch_one(&state.pool)
        .await?;

    let labels: Vec<String> = match given {
        Some(l) => vec![l],
        None => {
            let count = body.count.unwrap();
            ApiError::ensure(
                (1..=50).contains(&count),
                ApiError::BadRequest,
                "count must be between 1 and 50",
            )?;
            (0..count)
                .map(|i| bed_label(&room_label, capacity, existing + i64::from(i)))
                .collect()
        }
    };

    // The room's capacity is the hard truth about how many places exist.
    // Laying past it makes the room a lie: the board would say four and the
    // floor would hold five, and the fifth bed is the one nobody can find
    // when the ward is full at two in the morning.
    let adding = labels.len() as i64;
    ApiError::ensure(
        existing + adding <= i64::from(capacity),
        ApiError::BadRequest,
        format!("{room_label} holds {capacity} and already has {existing}"),
    )?;

    let mut tx = state.pool.begin().await?;
    let mut ids = Vec::with_capacity(labels.len());
    for l in &labels {
        let row: (Uuid,) = sqlx::query_as(
            "INSERT INTO beds (id, room_id, label, grade_adjust, grade_override, is_active)
             VALUES ($1,$2,$3,$4,$5,$6) RETURNING id",
        )
        .bind(Uuid::now_v7())
        .bind(room_id)
        .bind(l)
        .bind(body.grade_adjust.unwrap_or(0))
        .bind(check_grade(body.grade_override.clone().flatten())?)
        .bind(body.is_active.unwrap_or(true))
        .fetch_one(&mut *tx)
        .await
        .map_err(unique_as_conflict(
            "a bed with that label already exists in that room",
        ))?;
        ids.push(row.0);
    }
    tx.commit().await?;

    audit_bed(&state, &user, "bed.created", &ids, &body).await;
    state.hub.publish(crate::ws::WsEvent::new(
        crate::modules::topics::BED_CHANGED,
        serde_json::json!({ "room": room_id }),
    ));
    Ok(Json(serde_json::json!({ "ok": true, "ids": ids })))
}

async fn update_bed(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<BedInput>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;

    let current: Option<(Uuid, String, i16, Option<i16>, bool)> = sqlx::query_as(
        "SELECT room_id, label, grade_adjust, grade_override, is_active
           FROM beds WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(&state.pool)
    .await?;
    let (room_id, cur_label, cur_adjust, cur_override, cur_active) =
        ApiError::required(current, "bed")?;

    let label = match &body.label {
        Some(raw) => clean(raw, "a bed needs a label")?,
        None => cur_label.clone(),
    };
    let adjust = body.grade_adjust.unwrap_or(cur_adjust);
    let override_ = match &body.grade_override {
        Some(inner) => check_grade(inner.clone())?,
        None => cur_override,
    };
    let active = body.is_active.unwrap_or(cur_active);

    // A bed that is switched off while someone is booked into it breaks a
    // promise that has already been made out loud. The admission is planned,
    // the family has been told, and the bed has quietly stopped existing.
    if !active {
        let booked: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM stays WHERE bed_id = $1 AND status IN ('planned','active')",
        )
        .bind(id)
        .fetch_one(&state.pool)
        .await?;
        ApiError::ensure(
            booked == 0,
            ApiError::Conflict,
            format!("{booked} séjour(s) sont déjà posés sur ce lit"),
        )?;
    }

    let res = sqlx::query(
        "UPDATE beds SET label = $2, grade_adjust = $3, grade_override = $4, is_active = $5
         WHERE id = $1",
    )
    .bind(id)
    .bind(&label)
    .bind(adjust)
    .bind(override_)
    .bind(active)
    .execute(&state.pool)
    .await
    .map_err(unique_as_conflict(
        "a bed with that label already exists in that room",
    ))?;
    ApiError::ensure(
        res.rows_affected() > 0,
        ApiError::NotFound,
        "that bed was not found",
    )?;

    audit_bed(&state, &user, "bed.updated", &[id], &body).await;
    state.hub.publish(crate::ws::WsEvent::new(
        crate::modules::topics::BED_CHANGED,
        serde_json::json!({ "room": room_id }),
    ));
    Ok(Json(serde_json::json!({ "ok": true, "id": id })))
}

async fn delete_bed(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;

    // Every stay, not merely every live one. `stays.bed_id` carries no
    // cascade clause, so Postgres would refuse this anyway; answering 409
    // with the number says what is wrong instead of letting a constraint
    // name arrive as a 500.
    //
    // The way to retire a used bed is `is_active = false`. It stops the bed
    // being offered while keeping every record that passed through it, which
    // is the whole reason the flag exists.
    let stays: i64 = sqlx::query_scalar("SELECT count(*) FROM stays WHERE bed_id = $1")
        .bind(id)
        .fetch_one(&state.pool)
        .await?;
    ApiError::ensure(
        stays == 0,
        ApiError::Conflict,
        format!(
            "{stays} séjour(s) dans l'historique de ce lit. Désactivez-le plutôt : \
             la suppression emporterait ses blocages et son historique de nettoyage."
        ),
    )?;

    let blocks: i64 = sqlx::query_scalar("SELECT count(*) FROM bed_blocks WHERE bed_id = $1")
        .bind(id)
        .fetch_one(&state.pool)
        .await?;

    let res = sqlx::query("DELETE FROM beds WHERE id = $1")
        .bind(id)
        .execute(&state.pool)
        .await?;
    ApiError::ensure(
        res.rows_affected() > 0,
        ApiError::NotFound,
        "that bed was not found",
    )?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "bed.deleted",
        "bed",
        Some(id),
        serde_json::json!({ "blocks_removed": blocks }),
    )
    .await;
    state.hub.publish(crate::ws::WsEvent::new(
        crate::modules::topics::BED_CHANGED,
        serde_json::json!({}),
    ));
    Ok(Json(
        serde_json::json!({ "ok": true, "blocks_removed": blocks }),
    ))
}

async fn audit_bed(state: &AppState, user: &AuthUser, action: &str, ids: &[Uuid], body: &BedInput) {
    // The audit is a record of what was *touched*, not a snapshot of the
    // request shape. `grade_override` has three states and flattening them
    // makes a plain rename read as though someone removed a manual grade.
    // So: untouched is absent, cleared is null, set is the value.
    let mut payload = serde_json::Map::new();
    payload.insert("room".into(), serde_json::json!(body.room_id));
    payload.insert("label".into(), serde_json::json!(&body.label));
    payload.insert("count".into(), serde_json::json!(ids.len()));
    if let Some(adjust) = body.grade_adjust {
        payload.insert("grade_adjust".into(), serde_json::json!(adjust));
    }
    if let Some(override_) = &body.grade_override {
        payload.insert(
            "grade_override".into(),
            serde_json::json!(override_.clone()),
        );
    }
    if let Some(active) = body.is_active {
        payload.insert("is_active".into(), serde_json::json!(active));
    }
    crate::audit::record(
        &state.pool,
        Some(user),
        action,
        "bed",
        ids.first().copied(),
        serde_json::Value::Object(payload),
    )
    .await;
}

async fn create_specialty(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<NodeInput>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    let code = require_code(&body.code)?;
    let id = Uuid::now_v7();
    let color = body.color.clone().unwrap_or_else(|| "#0f766e".into());

    sqlx::query(
        "INSERT INTO specialties (id, code, color, sort_order, is_active)
         VALUES ($1,$2,$3,$4,$5)",
    )
    .bind(id)
    .bind(&code)
    .bind(&color)
    .bind(body.sort_order.unwrap_or(0))
    .bind(body.is_active.unwrap_or(true))
    .execute(&state.pool)
    .await
    .map_err(unique_as_conflict(
        "a specialty with that code already exists",
    ))?;

    write_labels(&state, id, &body.labels).await?;
    audit(&state, &user, "specialty.created", "specialty", id, &body).await;
    Ok(Json(serde_json::json!({ "ok": true, "id": id })))
}

async fn update_specialty(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<NodeInput>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    let res = sqlx::query(
        "UPDATE specialties SET color = $2, sort_order = $3, is_active = $4 WHERE id = $1",
    )
    .bind(id)
    .bind(body.color.clone().unwrap_or_else(|| "#0f766e".into()))
    .bind(body.sort_order.unwrap_or(0))
    .bind(body.is_active.unwrap_or(true))
    .execute(&state.pool)
    .await?;
    ApiError::ensure(
        res.rows_affected() > 0,
        ApiError::NotFound,
        "that spécialité was not found",
    )?;
    write_labels(&state, id, &body.labels).await?;
    audit(&state, &user, "specialty.updated", "specialty", id, &body).await;
    Ok(Json(serde_json::json!({ "ok": true, "id": id })))
}

async fn delete_specialty(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    let links: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM units
          WHERE primary_specialty_id = $1
             OR $1 = ANY(allowed_overflow_specialty_ids)",
    )
    .bind(id)
    .fetch_one(&state.pool)
    .await?;
    ApiError::ensure(
        links == 0,
        ApiError::Conflict,
        format!("{links} unités nomment cette spécialité, en principale ou en débordement"),
    )?;
    let res = sqlx::query("DELETE FROM specialties WHERE id = $1")
        .bind(id)
        .execute(&state.pool)
        .await?;
    ApiError::ensure(
        res.rows_affected() > 0,
        ApiError::NotFound,
        "that spécialité was not found",
    )?;
    crate::audit::record(
        &state.pool,
        Some(&user),
        "specialty.deleted",
        "specialty",
        Some(id),
        serde_json::json!({}),
    )
    .await;
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// The translated names are replaced whole rather than merged. The editor
/// shows every locale it was given, so a name the admin unticked should
/// actually disappear rather than linger because the save only added.
async fn write_labels(
    state: &AppState,
    id: Uuid,
    labels: &Option<HashMap<String, String>>,
) -> ApiResult<()> {
    let Some(map) = labels else {
        return Ok(());
    };
    sqlx::query("DELETE FROM specialty_translations WHERE specialty_id = $1")
        .bind(id)
        .execute(&state.pool)
        .await?;
    for (locale, name) in map {
        let name = name.trim();
        if name.is_empty() {
            continue;
        }
        sqlx::query(
            "INSERT INTO specialty_translations (specialty_id, locale, name)
             VALUES ($1,$2,$3)
             ON CONFLICT (specialty_id, locale) DO UPDATE SET name = EXCLUDED.name",
        )
        .bind(id)
        .bind(locale.trim().to_lowercase())
        .bind(name)
        .execute(&state.pool)
        .await?;
    }
    Ok(())
}

fn unique_as_conflict(msg: &'static str) -> impl Fn(sqlx::Error) -> ApiError {
    move |e| match &e {
        sqlx::Error::Database(db) if db.message().contains("unique") => {
            ApiError::Conflict(msg.into())
        }
        other => ApiError::Internal(other.to_string()),
    }
}

async fn audit(
    state: &AppState,
    user: &AuthUser,
    action: &str,
    kind: &str,
    id: Uuid,
    body: &NodeInput,
) {
    crate::audit::record(
        &state.pool,
        Some(user),
        action,
        kind,
        Some(id),
        serde_json::json!({
            "code": body.code,
            "name": body.name,
            "parent": body.parent_id,
            "specialty": body.primary_specialty_id,
        }),
    )
    .await;
}

/// The room audit names the number and the type, because those are the two
/// fields whose disagreement is the thing worth finding in the log later.
async fn audit_room(state: &AppState, user: &AuthUser, action: &str, id: Uuid, body: &RoomInput) {
    crate::audit::record(
        &state.pool,
        Some(user),
        action,
        "room",
        Some(id),
        serde_json::json!({
            "name": body.name,
            "parent": body.parent_id,
            "type_code": body.type_code,
            "capacity": body.capacity,
            "gender_policy": body.gender_policy,
        }),
    )
    .await;
}
