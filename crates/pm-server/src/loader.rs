//! Read-side glue: turns database rows into `pm-core` types and computes the
//! derived views the UI needs.
//!
//! A [`Snapshot`] is one consistent read of the whole hospital. The cockpit, the
//! availability explorer and the placement engine all work from the same
//! snapshot, so they can never disagree with each other.

use std::collections::HashMap;

use chrono::{DateTime, Datelike, Utc};
use serde::Serialize;
use sqlx::PgPool;
use uuid::Uuid;

use pm_core::availability::bed_state_at;
use pm_core::bands::{age_at, AgeBand, BandSet};
use pm_core::grade::{effective_grade, GradeWeights, RoomAttrOverrides, RoomAttributes};
use pm_core::model::{
    Bed, BedBlock, BlockKind, Movement, MovementStatus, Patient, Room, RoomGenderPolicy, Sex,
    Specialty, Stay, StayStatus, TimeRange,
};
use pm_core::placement::PlacementPolicy;
use pm_core::profiles::{CompatibilityMatrix, Verdict};
use pm_core::rules::Occupant;
use pm_core::types::CalDate;

/// One consistent read of the hospital.
pub struct Snapshot {
    pub bands: BandSet,
    pub matrix: CompatibilityMatrix,
    /// Per-unit compatibility overrides, keyed by unit.
    ///
    /// Held raw rather than pre-resolved: resolution is cheap in memory and
    /// most snapshots never ask for more than one unit's matrix.
    pub unit_compat: HashMap<Uuid, Vec<(String, String, Verdict)>>,
    pub weights: GradeWeights,
    pub specialties: HashMap<Uuid, Specialty>,
    pub units: HashMap<Uuid, Unit>,
    pub rooms: HashMap<Uuid, Room>,
    /// Comfort adjustment each room's type carries, keyed by room.
    ///
    /// Kept beside the rooms rather than folded into `Room` because the type
    /// is a classification the hospital owns, not a physical attribute of
    /// the room, and pm-core's `RoomAttributes` is the latter. An open space
    /// pays a negative delta here: it cannot give the privacy a single does,
    /// and that belongs in the score the same way `attr_quiet` already is.
    pub room_type_delta: HashMap<Uuid, i16>,
    pub beds: HashMap<Uuid, Bed>,
    pub patients: HashMap<Uuid, Patient>,
    pub stays: Vec<Stay>,
    pub blocks: Vec<BedBlock>,
    pub movements: Vec<Movement>,
    /// The matching policy each unit runs, keyed by unit.
    ///
    /// Resolved here rather than at each call site: the general profile is the
    /// hospital default and a unit's own profile is layered on top, so the
    /// engine only ever sees one policy per ward.
    pub policies: HashMap<Uuid, PlacementPolicy>,
}

/// Alias kept for readability at the call sites below.
pub type Unit = pm_core::model::Unit;

impl Snapshot {
    pub async fn load(pool: &PgPool) -> Result<Self, sqlx::Error> {
        let band_rows: Vec<AgeBandRow> = sqlx::query_as(
            "SELECT id, code, min_age, max_age, color, icon, sort_order, is_active
               FROM age_bands ORDER BY min_age",
        )
        .fetch_all(pool)
        .await?;

        let bands = BandSet::new(band_rows.into_iter().map(Into::into).collect())
            .map_err(|e| sqlx::Error::Configuration(e.to_string().into()))?;

        let compat_rows: Vec<CompatRow> = sqlx::query_as(
            "SELECT existing_tag, incoming_tag, verdict, hard FROM profile_compatibility",
        )
        .fetch_all(pool)
        .await?;

        let mut matrix = CompatibilityMatrix::new();
        for row in &compat_rows {
            let verdict = match row.verdict.as_str() {
                "block" => Verdict::Block,
                "warn" => Verdict::Warn,
                _ => Verdict::Ok,
            };
            matrix.set(row.existing_tag.clone(), row.incoming_tag.clone(), verdict);
        }
        // Floors are marked after every verdict is in place, because a floor
        // means "not below *this* verdict" and has to see the final value.
        for row in compat_rows.iter().filter(|r| r.hard) {
            matrix.mark_hard(row.existing_tag.clone(), row.incoming_tag.clone());
        }

        // Every unit's compatibility overrides, in one query. Resolving per
        // unit at read time keeps this to a single round trip per snapshot;
        // doing it per unit would multiply Snapshot::load by the number of
        // wards, and Snapshot::load is on the hot path of nearly everything.
        let unit_compat_rows: Vec<UnitCompatRow> = sqlx::query_as(
            "SELECT unit_id, existing_tag, incoming_tag, verdict FROM unit_compatibility",
        )
        .fetch_all(pool)
        .await?;

        let mut unit_compat: HashMap<Uuid, Vec<(String, String, Verdict)>> = HashMap::new();
        for r in unit_compat_rows {
            let verdict = match r.verdict.as_str() {
                "block" => Verdict::Block,
                "warn" => Verdict::Warn,
                _ => Verdict::Ok,
            };
            unit_compat.entry(r.unit_id).or_default().push((
                r.existing_tag,
                r.incoming_tag,
                verdict,
            ));
        }

        let weights = load_grade_weights(pool).await?;

        // Every profile, active or not. A retired profile still has to resolve
        // for the units already pointing at it — retirement stops it being
        // *applied* to a new unit, it does not rewrite the wards using it.
        let profile_rows: Vec<(String, serde_json::Value, serde_json::Value)> =
            sqlx::query_as("SELECT code, attrs, policy FROM unit_profiles")
                .fetch_all(pool)
                .await?;
        let mut profile_defaults_by_code: HashMap<String, RoomAttributes> = HashMap::new();
        let mut profile_policy_json: HashMap<String, serde_json::Value> = HashMap::new();
        for (code, attrs, policy) in profile_rows {
            profile_defaults_by_code.insert(code.clone(), profile_defaults(&attrs));
            profile_policy_json.insert(code, policy);
        }
        let general_policy_json = profile_policy_json
            .get("general")
            .cloned()
            .unwrap_or_else(|| serde_json::json!({}));

        let specialty_rows: Vec<SpecialtyRow> = sqlx::query_as(
            "SELECT id, code, color, sort_order, is_active FROM specialties ORDER BY sort_order",
        )
        .fetch_all(pool)
        .await?;

        let unit_rows: Vec<UnitRow> = sqlx::query_as("SELECT * FROM units ORDER BY sort_order")
            .fetch_all(pool)
            .await?;

        // The unit's profile defaults, resolved once, so each room can be
        // resolved against its own ward without a lookup per row.
        let unit_defaults: HashMap<Uuid, RoomAttributes> = unit_rows
            .iter()
            .map(|u| {
                let defaults = profile_defaults_by_code
                    .get(&u.profile_code)
                    .cloned()
                    .unwrap_or_default();
                (u.id, defaults)
            })
            .collect();

        // One policy per unit: the hospital's general profile, with the unit's
        // own profile layered on top and its keys winning.
        let policies: HashMap<Uuid, PlacementPolicy> = unit_rows
            .iter()
            .map(|u| {
                let overlay = profile_policy_json
                    .get(&u.profile_code)
                    .cloned()
                    .unwrap_or_else(|| serde_json::json!({}));
                let merged = merge_json(&general_policy_json, &overlay);
                let policy = serde_json::from_value(merged).unwrap_or_default();
                (u.id, policy)
            })
            .collect();

        let room_rows: Vec<RoomRow> = sqlx::query_as("SELECT * FROM rooms ORDER BY label")
            .fetch_all(pool)
            .await?;

        let room_type_delta: Vec<(Uuid, i16)> = sqlx::query_as(
            // The literal is cast to smallint, not left bare. Postgres resolves
            // COALESCE to the widest argument's type, and an unadorned `0` is
            // `integer`, so the whole expression comes back INT4 against an
            // i16 and the decode fails on every room that has no type.
            "SELECT r.id, COALESCE(t.grade_delta, 0::smallint)
               FROM rooms r LEFT JOIN room_types t ON t.code = r.type_code",
        )
        .fetch_all(pool)
        .await?;

        let bed_rows: Vec<BedRow> = sqlx::query_as("SELECT * FROM beds ORDER BY label")
            .fetch_all(pool)
            .await?;

        let patient_rows: Vec<PatientRow> =
            sqlx::query_as("SELECT * FROM patients WHERE is_active = true")
                .fetch_all(pool)
                .await?;

        let stay_rows: Vec<StayRow> = sqlx::query_as(
            "SELECT * FROM stays WHERE status IN ('planned', 'active') ORDER BY occupancy_start",
        )
        .fetch_all(pool)
        .await?;

        let block_rows: Vec<BlockRow> = sqlx::query_as(
            "SELECT * FROM bed_blocks WHERE ends_at IS NULL OR ends_at > now() ORDER BY starts_at",
        )
        .fetch_all(pool)
        .await?;

        let movement_rows: Vec<MovementRow> = sqlx::query_as(
            "SELECT * FROM movements WHERE status = 'planned' OR executed_at > now() ORDER BY scheduled_at",
        )
        .fetch_all(pool)
        .await?;

        // Profile tags come from their own table; attach them to each patient.
        let tag_rows: Vec<(Uuid, String)> = sqlx::query_as(
            "SELECT patient_id, tag_code FROM patient_profile_tags ORDER BY patient_id, tag_code",
        )
        .fetch_all(pool)
        .await?;

        let mut patients: HashMap<Uuid, Patient> =
            patient_rows.into_iter().map(|r| (r.id, r.into())).collect();
        for (patient_id, tag) in tag_rows {
            if let Some(p) = patients.get_mut(&patient_id) {
                p.profile_tags.push(tag);
            }
        }

        Ok(Self {
            bands,
            matrix,
            unit_compat,
            weights,
            specialties: specialty_rows
                .into_iter()
                .map(|r| (r.id, r.into()))
                .collect(),
            units: unit_rows.into_iter().map(|r| (r.id, r.into())).collect(),
            rooms: room_rows
                .into_iter()
                .map(|r| {
                    let defaults = unit_defaults.get(&r.unit_id).cloned().unwrap_or_default();
                    let room = r.into_room(&defaults);
                    (room.id, room)
                })
                .collect(),
            room_type_delta: room_type_delta.into_iter().collect(),
            beds: bed_rows.into_iter().map(|r| (r.id, r.into())).collect(),
            patients,
            stays: stay_rows.into_iter().map(Into::into).collect(),
            blocks: block_rows.into_iter().map(Into::into).collect(),
            movements: movement_rows.into_iter().map(Into::into).collect(),
            policies,
        })
    }

    /// The global compatibility matrix on its own, without the rest of the
    /// hospital.
    ///
    /// The admin screens need to know what a unit's override is overriding
    /// without paying for a full snapshot, and the floor check needs the
    /// global verdict for a pair it did not load itself.
    ///
    /// Errors propagate. Defaulting here would let a missing table read as
    /// "no compatibility rules", which is the most reassuring possible
    /// answer to give when nothing is actually being enforced.
    pub async fn global_matrix(pool: &PgPool) -> Result<CompatibilityMatrix, sqlx::Error> {
        let rows: Vec<CompatRow> = sqlx::query_as(
            "SELECT existing_tag, incoming_tag, verdict, hard FROM profile_compatibility",
        )
        .fetch_all(pool)
        .await?;

        let mut m = CompatibilityMatrix::new();
        for r in &rows {
            let verdict = match r.verdict.as_str() {
                "block" => Verdict::Block,
                "warn" => Verdict::Warn,
                _ => Verdict::Ok,
            };
            m.set(r.existing_tag.clone(), r.incoming_tag.clone(), verdict);
        }
        for r in rows.iter().filter(|r| r.hard) {
            m.mark_hard(r.existing_tag.clone(), r.incoming_tag.clone());
        }
        Ok(m)
    }

    /// Calendar day containing an instant, used for age lookups.
    pub fn caldate_of(at: DateTime<Utc>) -> CalDate {
        let d = at.date_naive();
        CalDate::from_ymd(d.year(), d.month(), d.day())
            .unwrap_or(CalDate::from_ymd(1970, 1, 1).unwrap())
    }

    /// The compatibility matrix a given unit actually runs on.
    ///
    /// Global rules with that unit's overrides layered on, hard floors
    /// enforced. A unit with no overrides gets the global matrix back, so the
    /// common path costs one hash lookup.
    pub fn matrix_for(&self, unit_id: Uuid) -> CompatibilityMatrix {
        match self.unit_compat.get(&unit_id) {
            None => self.matrix.clone(),
            Some(overrides) => CompatibilityMatrix::resolved_from(&self.matrix, overrides).matrix,
        }
    }

    /// The matching policy a given unit runs: its profile layered on the
    /// hospital's general profile.
    pub fn policy_for(&self, unit_id: Uuid) -> PlacementPolicy {
        self.policies.get(&unit_id).cloned().unwrap_or_default()
    }

    pub fn band_of_patient(&self, patient: &Patient, at: DateTime<Utc>) -> Option<&AgeBand> {
        self.bands
            .band_for_birthdate(patient.birth_date, Self::caldate_of(at))
    }

    /// Effective grade of a bed: room attributes, the room type's comfort
    /// delta, bed adjustment, override.
    pub fn grade_of_bed(&self, bed_id: Uuid) -> u8 {
        let Some(bed) = self.beds.get(&bed_id) else {
            return 1;
        };
        let Some(room) = self.rooms.get(&bed.room_id) else {
            return effective_grade(
                &RoomAttributes::default(),
                &self.weights,
                bed.grade_adjust,
                bed.grade_override,
            );
        };
        // The type's delta rides with the bed adjustment rather than the
        // attributes: it is not a physical thing about the room, it is what
        // the room is arranged to be.
        let type_delta = self.room_type_delta.get(&room.id).copied().unwrap_or(0);
        effective_grade(
            &room.attributes,
            &self.weights,
            bed.grade_adjust + type_delta,
            bed.grade_override,
        )
    }

    pub fn stays_on_bed(&self, bed_id: Uuid) -> Vec<&Stay> {
        self.stays.iter().filter(|s| s.bed_id == bed_id).collect()
    }

    pub fn blocks_on_bed(&self, bed_id: Uuid) -> Vec<&BedBlock> {
        self.blocks.iter().filter(|b| b.bed_id == bed_id).collect()
    }

    /// Patients holding a bed in the room during `window`, excluding one stay.
    pub fn room_occupants(
        &self,
        room_id: Uuid,
        window: &TimeRange,
        exclude_stay: Option<Uuid>,
    ) -> Vec<Occupant<'_>> {
        let mut out = Vec::new();
        let at = window.start;
        for stay in &self.stays {
            if stay.room_id != room_id || !stay.occupies_bed() {
                continue;
            }
            if Some(stay.id) == exclude_stay {
                continue;
            }
            if !stay.occupancy().overlaps(window) {
                continue;
            }
            if let Some(patient) = self.patients.get(&stay.patient_id) {
                out.push(Occupant {
                    patient,
                    band_code: self.band_of_patient(patient, at).map(|b| b.code.as_str()),
                });
            }
        }
        out
    }

    pub fn bed_state(&self, bed_id: Uuid, at: DateTime<Utc>) -> pm_core::BedState {
        let active = self.beds.get(&bed_id).map(|b| b.is_active).unwrap_or(false);
        bed_state_at(
            active,
            &self.stays_on_bed(bed_id),
            &self.blocks_on_bed(bed_id),
            at,
        )
    }

    /// The stay that holds this bed at `at`, if any.
    pub fn stay_at(&self, bed_id: Uuid, at: DateTime<Utc>) -> Option<&Stay> {
        self.stays
            .iter()
            .find(|s| s.bed_id == bed_id && s.occupies_bed() && s.occupancy().contains(at))
    }

    /// Build the cockpit board as seen at instant `at`.
    pub fn cockpit(&self, at: DateTime<Utc>, visible_units: Option<&[Uuid]>) -> Vec<UnitBoard> {
        let day_start = at.date_naive().and_time(chrono::NaiveTime::MIN).and_utc();
        let day_end = day_start + chrono::Duration::days(1);

        let mut boards: Vec<UnitBoard> = Vec::new();

        let mut units: Vec<&Unit> = self.units.values().filter(|u| u.is_active).collect();
        if let Some(allowed) = visible_units {
            units.retain(|u| allowed.contains(&u.id));
        }
        units.sort_by_key(|u| u.sort_order);

        for unit in units {
            let mut rooms: Vec<&Room> = self
                .rooms
                .values()
                .filter(|r| r.unit_id == unit.id && r.is_active)
                .collect();
            rooms.sort_by(|a, b| a.label.cmp(&b.label));

            let mut room_boards = Vec::new();
            let mut totals = Totals::default();

            for room in rooms {
                let mut beds: Vec<&Bed> = self
                    .beds
                    .values()
                    .filter(|b| b.room_id == room.id)
                    .collect();
                beds.sort_by(|a, b| a.label.cmp(&b.label));

                let mut tiles = Vec::new();
                for bed in beds {
                    let state = self.bed_state(bed.id, at);
                    let stay = self.stay_at(bed.id, at);
                    let patient = stay.and_then(|s| self.patients.get(&s.patient_id));

                    let flags = self.tile_flags(room, unit, bed, stay, patient, at);
                    let movements = self.bed_movement_badges(bed.id, day_start, day_end);

                    totals.count(state);

                    tiles.push(BedTile {
                        bed_id: bed.id,
                        label: bed.label.clone(),
                        state,
                        grade: self.grade_of_bed(bed.id),
                        patient: patient.map(|p| self.patient_chip(p, stay.unwrap(), at)),
                        flags,
                        movements,
                    });
                }

                room_boards.push(RoomBoard {
                    room_id: room.id,
                    label: room.label.clone(),
                    capacity: room.capacity,
                    gender_policy: room.gender_policy,
                    beds: tiles,
                });
            }

            boards.push(UnitBoard {
                unit_id: unit.id,
                code: unit.code.clone(),
                name: unit.name.clone(),
                primary_specialty_id: unit.primary_specialty_id,
                rooms: room_boards,
                totals,
            });
        }

        boards
    }

    /// Display flags for a tile: overflow, mismatches, low grade.
    fn tile_flags(
        &self,
        room: &Room,
        unit: &Unit,
        bed: &Bed,
        stay: Option<&Stay>,
        patient: Option<&Patient>,
        at: DateTime<Utc>,
    ) -> Vec<String> {
        let mut flags = Vec::new();
        let (Some(stay), Some(patient)) = (stay, patient) else {
            return flags;
        };

        if stay.is_overflow {
            flags.push("overflow".into());
        }

        if let Some(band) = self.band_of_patient(patient, at) {
            if !room.accepts_band(&band.code, unit) {
                flags.push("band_not_allowed".into());
            }

            let window = stay.occupancy();
            let others: Vec<&str> = self
                .room_occupants(room.id, &window, Some(stay.id))
                .iter()
                .filter_map(|o| o.band_code)
                .collect();
            if others.iter().any(|other| *other != band.code) {
                flags.push("mixed_bands".into());
            }

            let others_tags: Vec<String> = self
                .room_occupants(room.id, &window, Some(stay.id))
                .iter()
                .flat_map(|o| o.patient.profile_tags.clone())
                .collect();
            match self
                .matrix
                .worst_between(&others_tags, &patient.profile_tags)
            {
                Verdict::Block => flags.push("profile_block".into()),
                Verdict::Warn => flags.push("profile_warn".into()),
                Verdict::Ok => {}
            }
        }

        if self.grade_of_bed(bed.id) < stay.grade_required {
            flags.push("grade_below_required".into());
        }

        if stay.move_count >= 2 {
            flags.push("move_fatigue".into());
        }

        // Companion advisories. These are display-only nudges, never blocks:
        // an overnight companion needs a place to sleep, and in a same-sex
        // room the companion's sex has to match the roommate's.
        if stay.companion_overnight {
            let window = stay.occupancy();
            let occupied_beds = self
                .stays
                .iter()
                .filter(|s| {
                    s.room_id == room.id && s.occupies_bed() && s.occupancy().overlaps(&window)
                })
                .count();
            if room.capacity as usize <= occupied_beds {
                flags.push("companion_no_space".into());
            }

            if room.gender_policy == RoomGenderPolicy::SameSex {
                if let Some(csex) = stay.companion_sex {
                    let clashes = self
                        .room_occupants(room.id, &window, Some(stay.id))
                        .iter()
                        .any(|o| o.patient.sex != csex);
                    if clashes {
                        flags.push("companion_sex_mismatch".into());
                    }
                }
            }
        }

        flags
    }

    fn bed_movement_badges(
        &self,
        bed_id: Uuid,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Vec<MovementBadge> {
        self.movements
            .iter()
            .filter(|m| m.is_pending())
            .filter(|m| m.scheduled_at >= from && m.scheduled_at < to)
            .filter(|m| m.to_bed_id == Some(bed_id) || m.from_bed_id == Some(bed_id))
            .map(|m| MovementBadge {
                kind: format!("{:?}", m.kind).to_lowercase(),
                scheduled_at: m.scheduled_at,
                direction: if m.to_bed_id == Some(bed_id) {
                    "in".into()
                } else {
                    "out".into()
                },
            })
            .collect()
    }

    fn patient_chip(&self, patient: &Patient, stay: &Stay, at: DateTime<Utc>) -> PatientChip {
        let band = self.band_of_patient(patient, at);
        let specialty = patient
            .specialty_id
            .and_then(|id| self.specialties.get(&id));
        PatientChip {
            id: patient.id,
            display: format!("{} {}", patient.first_name, patient.last_name),
            initials: initials(&patient.first_name, &patient.last_name),
            sex: patient.sex,
            age: age_at(patient.birth_date, Self::caldate_of(at)),
            band_code: band.map(|b| b.code.clone()),
            band_color: band.map(|b| b.color.clone()),
            specialty_id: patient.specialty_id,
            specialty_color: specialty.map(|s| s.color.clone()),
            specialty_code: specialty.map(|s| s.code.clone()),
            profile_tags: patient.profile_tags.clone(),
            move_count: stay.move_count,
            is_overflow: stay.is_overflow,
            companion_relation: stay.companion_relation.clone(),
            companion_sex: stay.companion_sex,
            companion_overnight: stay.companion_overnight,
        }
    }
}

fn initials(first: &str, last: &str) -> String {
    let f = first
        .chars()
        .next()
        .unwrap_or('?')
        .to_uppercase()
        .to_string();
    let l = last
        .chars()
        .next()
        .unwrap_or(' ')
        .to_uppercase()
        .to_string();
    format!("{f}{l}")
}

async fn load_grade_weights(pool: &PgPool) -> Result<GradeWeights, sqlx::Error> {
    let row: Option<(serde_json::Value,)> =
        sqlx::query_as("SELECT value FROM settings WHERE key = 'grade_weights'")
            .fetch_optional(pool)
            .await?;

    Ok(row
        .and_then(|(v,)| serde_json::from_value::<GradeWeights>(v).ok())
        .unwrap_or_default())
}

// ---------------------------------------------------------------------------
// Row shapes
// ---------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct AgeBandRow {
    id: Uuid,
    code: String,
    min_age: i32,
    max_age: Option<i32>,
    color: String,
    icon: String,
    sort_order: i32,
    is_active: bool,
}

impl From<AgeBandRow> for AgeBand {
    fn from(r: AgeBandRow) -> Self {
        Self {
            id: r.id,
            code: r.code,
            min_age: r.min_age,
            max_age: r.max_age,
            color: r.color,
            icon: r.icon,
            sort_order: r.sort_order,
            is_active: r.is_active,
        }
    }
}

#[derive(sqlx::FromRow)]
struct CompatRow {
    existing_tag: String,
    incoming_tag: String,
    verdict: String,
    hard: bool,
}

#[derive(sqlx::FromRow)]
struct UnitCompatRow {
    unit_id: Uuid,
    existing_tag: String,
    incoming_tag: String,
    verdict: String,
}

#[derive(sqlx::FromRow)]
struct SpecialtyRow {
    id: Uuid,
    code: String,
    color: String,
    sort_order: i32,
    is_active: bool,
}

impl From<SpecialtyRow> for Specialty {
    fn from(r: SpecialtyRow) -> Self {
        Self {
            id: r.id,
            code: r.code,
            color: r.color,
            sort_order: r.sort_order,
            is_active: r.is_active,
        }
    }
}

/// Merge `overlay` onto `base`, recursively for objects. Overlay keys win.
///
/// This is how a profile inherits the hospital's policy: it states only the
/// keys it changes, and the rest come from the general profile. Merging at the
/// JSON level rather than after deserialization matters — a deserialized
/// `ScoreWeights` has default values that are indistinguishable from explicit
/// ones, so it could not tell "inherited" from "zeroed".
fn merge_json(base: &serde_json::Value, overlay: &serde_json::Value) -> serde_json::Value {
    match (base, overlay) {
        (serde_json::Value::Object(a), serde_json::Value::Object(b)) => {
            let mut out = a.clone();
            for (key, value) in b {
                let merged = match out.get(key) {
                    Some(existing) => merge_json(existing, value),
                    None => value.clone(),
                };
                out.insert(key.clone(), merged);
            }
            serde_json::Value::Object(out)
        }
        (_, overlay) => overlay.clone(),
    }
}

#[derive(sqlx::FromRow)]
struct UnitRow {
    id: Uuid,
    pole_id: Uuid,
    code: String,
    name: String,
    primary_specialty_id: Option<Uuid>,
    allowed_overflow_specialty_ids: Vec<Uuid>,
    allowed_band_codes: Option<Vec<String>>,
    profile_code: String,
    is_active: bool,
    sort_order: i32,
}

impl From<UnitRow> for Unit {
    fn from(r: UnitRow) -> Self {
        Self {
            id: r.id,
            pole_id: r.pole_id,
            code: r.code,
            name: r.name,
            primary_specialty_id: r.primary_specialty_id,
            allowed_overflow_specialty_ids: r.allowed_overflow_specialty_ids,
            allowed_band_codes: r.allowed_band_codes,
            is_active: r.is_active,
            sort_order: r.sort_order,
        }
    }
}

#[derive(sqlx::FromRow)]
struct RoomRow {
    id: Uuid,
    unit_id: Uuid,
    label: String,
    capacity: i16,
    gender_policy: String,
    allowed_band_codes: Option<Vec<String>>,
    grade_override: Option<i16>,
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
}

impl RoomRow {
    /// Turn the row into a room, resolving the overrides against the unit's
    /// profile defaults. `capacity` is clamped first because `single` is
    /// derived from it.
    fn into_room(self, defaults: &RoomAttributes) -> Room {
        let capacity = self.capacity.max(1) as u8;
        let overrides = RoomAttrOverrides {
            single: self.attr_single,
            private_bath: self.attr_private_bath,
            window: self.attr_window,
            quiet: self.attr_quiet,
            near_nurses_base: self.attr_near_nurses_base,
            accessible: self.attr_accessible,
            bariatric: self.attr_bariatric,
            isolation: self.attr_isolation,
            monitored: self.attr_monitored,
        };
        Room {
            id: self.id,
            unit_id: self.unit_id,
            label: self.label,
            capacity,
            gender_policy: match self.gender_policy.as_str() {
                "any" => RoomGenderPolicy::Any,
                "female_only" => RoomGenderPolicy::FemaleOnly,
                "male_only" => RoomGenderPolicy::MaleOnly,
                _ => RoomGenderPolicy::SameSex,
            },
            attributes: overrides.resolve(capacity, defaults),
            allowed_band_codes: self.allowed_band_codes,
            grade_override: self.grade_override.map(|g| g as u8),
            is_active: self.is_active,
        }
    }
}

/// Parse a profile's `attrs` jsonb into the defaults it means.
///
/// Only `true` entries count; names the build does not know are ignored, which
/// is what lets a newer build write a tenth attribute that an older one
/// deployed beside it simply does not see.
fn profile_defaults(attrs: &serde_json::Value) -> RoomAttributes {
    let mut out = RoomAttributes::default();
    if let Some(map) = attrs.as_object() {
        for (name, value) in map {
            if value.as_bool() == Some(true) {
                if let Some(attr) = pm_core::grade::Attr::parse(name) {
                    out.set(attr, true);
                }
            }
        }
    }
    out
}

#[derive(sqlx::FromRow)]
struct BedRow {
    id: Uuid,
    room_id: Uuid,
    label: String,
    grade_adjust: i16,
    grade_override: Option<i16>,
    is_active: bool,
}

impl From<BedRow> for Bed {
    fn from(r: BedRow) -> Self {
        Self {
            id: r.id,
            room_id: r.room_id,
            label: r.label,
            grade_adjust: r.grade_adjust as i16,
            grade_override: r.grade_override.map(|g| g as u8),
            is_active: r.is_active,
        }
    }
}

#[derive(sqlx::FromRow)]
struct PatientRow {
    id: Uuid,
    external_ref: String,
    first_name: String,
    last_name: String,
    sex: String,
    birth_date: chrono::NaiveDate,
    specialty_id: Option<Uuid>,
    mobility_level: String,
    phone: Option<String>,
    notes: Option<String>,
    is_active: bool,
}

impl From<PatientRow> for Patient {
    fn from(r: PatientRow) -> Self {
        Self {
            id: r.id,
            external_ref: r.external_ref,
            first_name: r.first_name,
            last_name: r.last_name,
            sex: match r.sex.as_str() {
                "male" => Sex::Male,
                "other" => Sex::Other,
                _ => Sex::Female,
            },
            birth_date: CalDate::from_ymd(
                r.birth_date.year(),
                r.birth_date.month(),
                r.birth_date.day(),
            )
            .unwrap_or(CalDate::from_ymd(1970, 1, 1).unwrap()),
            specialty_id: r.specialty_id,
            // A value the CHECK constraint allows is always parseable; falling
            // back rather than panicking keeps one bad row from taking the whole
            // snapshot down.
            mobility_level: pm_core::mobility::Mobility::parse(&r.mobility_level)
                .unwrap_or(pm_core::mobility::Mobility::Autonomous),
            profile_tags: Vec::new(),
            phone: r.phone,
            notes: r.notes,
            is_active: r.is_active,
        }
    }
}

#[derive(sqlx::FromRow)]
struct StayRow {
    id: Uuid,
    patient_id: Uuid,
    unit_id: Uuid,
    room_id: Uuid,
    bed_id: Uuid,
    specialty_id: Option<Uuid>,
    status: String,
    planned_start: DateTime<Utc>,
    planned_end: Option<DateTime<Utc>>,
    actual_start: Option<DateTime<Utc>>,
    actual_end: Option<DateTime<Utc>>,
    is_overflow: bool,
    grade_required: i16,
    grade_at_admission: Option<i16>,
    age_band_code_at_admission: Option<String>,
    companion_relation: Option<String>,
    companion_sex: Option<String>,
    companion_overnight: bool,
    move_count: i32,
    version: i32,
}

impl From<StayRow> for Stay {
    fn from(r: StayRow) -> Self {
        Self {
            id: r.id,
            patient_id: r.patient_id,
            unit_id: r.unit_id,
            room_id: r.room_id,
            bed_id: r.bed_id,
            specialty_id: r.specialty_id,
            status: match r.status.as_str() {
                "active" => StayStatus::Active,
                "completed" => StayStatus::Completed,
                "cancelled" => StayStatus::Cancelled,
                _ => StayStatus::Planned,
            },
            planned_start: r.planned_start,
            planned_end: r.planned_end,
            actual_start: r.actual_start,
            actual_end: r.actual_end,
            is_overflow: r.is_overflow,
            grade_required: r.grade_required as u8,
            grade_at_admission: r.grade_at_admission.map(|g| g as u8),
            age_band_code_at_admission: r.age_band_code_at_admission,
            companion_relation: r.companion_relation,
            companion_sex: r.companion_sex.as_deref().map(|s| match s {
                "male" => Sex::Male,
                "other" => Sex::Other,
                _ => Sex::Female,
            }),
            companion_overnight: r.companion_overnight,
            move_count: r.move_count,
            version: r.version,
        }
    }
}

#[derive(sqlx::FromRow)]
struct BlockRow {
    id: Uuid,
    bed_id: Uuid,
    kind: String,
    starts_at: DateTime<Utc>,
    ends_at: Option<DateTime<Utc>>,
    reason: Option<String>,
}

impl From<BlockRow> for BedBlock {
    fn from(r: BlockRow) -> Self {
        Self {
            id: r.id,
            bed_id: r.bed_id,
            kind: match r.kind.as_str() {
                "cleaning" => BlockKind::Cleaning,
                "out_of_service" => BlockKind::OutOfService,
                "buffer" => BlockKind::Buffer,
                _ => BlockKind::Maintenance,
            },
            starts_at: r.starts_at,
            ends_at: r.ends_at,
            reason: r.reason,
        }
    }
}

#[derive(sqlx::FromRow)]
struct MovementRow {
    id: Uuid,
    stay_id: Uuid,
    patient_id: Uuid,
    kind: String,
    status: String,
    from_bed_id: Option<Uuid>,
    to_bed_id: Option<Uuid>,
    scheduled_at: DateTime<Utc>,
    executed_at: Option<DateTime<Utc>>,
    reason_code: Option<String>,
    notes: Option<String>,
}

impl From<MovementRow> for Movement {
    fn from(r: MovementRow) -> Self {
        use pm_core::model::MovementType;
        Self {
            id: r.id,
            stay_id: r.stay_id,
            patient_id: r.patient_id,
            kind: match r.kind.as_str() {
                "transfer_in" => MovementType::TransferIn,
                "transfer_out" => MovementType::TransferOut,
                "internal_move" => MovementType::InternalMove,
                "discharge" => MovementType::Discharge,
                _ => MovementType::Admission,
            },
            status: match r.status.as_str() {
                "done" => MovementStatus::Done,
                "cancelled" => MovementStatus::Cancelled,
                _ => MovementStatus::Planned,
            },
            from_bed_id: r.from_bed_id,
            to_bed_id: r.to_bed_id,
            scheduled_at: r.scheduled_at,
            executed_at: r.executed_at,
            reason_code: r.reason_code,
            notes: r.notes,
        }
    }
}

// ---------------------------------------------------------------------------
// View models
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct UnitBoard {
    pub unit_id: Uuid,
    pub code: String,
    pub name: String,
    pub primary_specialty_id: Option<Uuid>,
    pub rooms: Vec<RoomBoard>,
    pub totals: Totals,
}

#[derive(Debug, Clone, Serialize)]
pub struct RoomBoard {
    pub room_id: Uuid,
    pub label: String,
    pub capacity: u8,
    pub gender_policy: RoomGenderPolicy,
    pub beds: Vec<BedTile>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BedTile {
    pub bed_id: Uuid,
    pub label: String,
    pub state: pm_core::BedState,
    pub grade: u8,
    pub patient: Option<PatientChip>,
    pub flags: Vec<String>,
    pub movements: Vec<MovementBadge>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PatientChip {
    pub id: Uuid,
    pub display: String,
    pub initials: String,
    pub sex: Sex,
    pub age: i32,
    pub band_code: Option<String>,
    pub band_color: Option<String>,
    pub specialty_id: Option<Uuid>,
    pub specialty_color: Option<String>,
    pub specialty_code: Option<String>,
    pub profile_tags: Vec<String>,
    pub move_count: i32,
    pub is_overflow: bool,
    /// A person staying with the patient, if any.
    pub companion_relation: Option<String>,
    pub companion_sex: Option<Sex>,
    pub companion_overnight: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct MovementBadge {
    pub kind: String,
    pub scheduled_at: DateTime<Utc>,
    pub direction: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Totals {
    pub total: usize,
    pub free: usize,
    pub occupied: usize,
    pub reserved: usize,
    pub cleaning: usize,
    pub blocked: usize,
    pub buffer: usize,
    pub out_of_service: usize,
}

impl Totals {
    pub fn count(&mut self, state: pm_core::BedState) {
        self.total += 1;
        match state {
            pm_core::BedState::Free => self.free += 1,
            pm_core::BedState::Occupied => self.occupied += 1,
            pm_core::BedState::Reserved => self.reserved += 1,
            pm_core::BedState::Cleaning => self.cleaning += 1,
            pm_core::BedState::Blocked => self.blocked += 1,
            pm_core::BedState::Buffered => self.buffer += 1,
            pm_core::BedState::OutOfService => self.out_of_service += 1,
        }
    }

    /// Occupancy percentage over beds that actually exist as a resource.
    pub fn occupancy_rate(&self) -> f64 {
        let usable = self.total.saturating_sub(self.out_of_service).max(1);
        (self.occupied as f64 / usable as f64) * 100.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initials_are_two_uppercase_letters() {
        assert_eq!(initials("marie", "dupont"), "MD");
        assert_eq!(initials("Jean-Pierre", "de la mor"), "JD");
    }

    #[test]
    fn totals_compute_occupancy_rate() {
        let mut t = Totals::default();
        t.count(pm_core::BedState::Occupied);
        t.count(pm_core::BedState::Occupied);
        t.count(pm_core::BedState::Free);
        t.count(pm_core::BedState::OutOfService);
        // 2 of 3 usable beds.
        assert!((t.occupancy_rate() - 66.666).abs() < 0.1);
    }

    #[test]
    fn totals_never_divide_by_zero() {
        let t = Totals::default();
        assert!(t.occupancy_rate().is_finite());
    }
}
