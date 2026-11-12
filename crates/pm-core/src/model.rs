//! Core entities.
//!
//! Hierarchy: `Hospital -> Building -> Pole -> Unit -> Room -> Bed`.
//!
//! A bed's occupancy is **never stored on the bed**: it is derived from the stays
//! and blocks that cover the instant being looked at (see [`crate::availability`]).
//! Beds only carry their identity and physical characteristics, which keeps the
//! board from drifting out of sync with reality.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::grade::RoomAttributes;
use crate::types::CalDate;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sex {
    Female,
    Male,
    Other,
}

/// A stay occupies a bed while it is `planned` or `active`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StayStatus {
    Planned,
    Active,
    Completed,
    Cancelled,
}

impl StayStatus {
    pub fn occupies(self) -> bool {
        matches!(self, StayStatus::Planned | StayStatus::Active)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MovementType {
    Admission,
    TransferIn,
    TransferOut,
    InternalMove,
    Discharge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MovementStatus {
    Planned,
    Done,
    Cancelled,
}

/// Why a bed is unavailable for reasons other than occupancy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockKind {
    Maintenance,
    Cleaning,
    OutOfService,
    /// Declared contingency bed held for emergencies.
    Buffer,
}

impl BlockKind {
    pub fn is_cleaning(self) -> bool {
        matches!(self, BlockKind::Cleaning)
    }
}

/// Who may share a room.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoomGenderPolicy {
    /// Default for shared rooms: every occupant must share the same sex.
    #[default]
    SameSex,
    /// No restriction (private room, or an explicitly mixed room).
    Any,
    FemaleOnly,
    MaleOnly,
}

/// Half-open interval `[start, end)`; `end = None` means open-ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeRange {
    pub start: DateTime<Utc>,
    pub end: Option<DateTime<Utc>>,
}

impl TimeRange {
    pub fn new(start: DateTime<Utc>, end: Option<DateTime<Utc>>) -> Self {
        Self { start, end }
    }

    pub fn contains(&self, at: DateTime<Utc>) -> bool {
        at >= self.start
            && match self.end {
                Some(end) => at < end,
                None => true,
            }
    }

    pub fn overlaps(&self, other: &TimeRange) -> bool {
        let self_after_other_ends = match (self.end, other.start) {
            (Some(self_end), other_start) => self_end <= other_start,
            (None, _) => false,
        };
        let other_after_self_ends = match (other.end, self.start) {
            (Some(other_end), self_start) => other_end <= self_start,
            (None, _) => false,
        };
        !self_after_other_ends && !other_after_self_ends
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hospital {
    pub id: Uuid,
    pub code: String,
    pub name: String,
    pub timezone: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Building {
    pub id: Uuid,
    pub hospital_id: Uuid,
    pub code: String,
    pub name: String,
    pub sort_order: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pole {
    pub id: Uuid,
    pub building_id: Uuid,
    pub code: String,
    pub name: String,
    pub color: Option<String>,
    pub sort_order: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unit {
    pub id: Uuid,
    pub pole_id: Uuid,
    pub code: String,
    pub name: String,
    /// The specialty this unit is staffed for.
    pub primary_specialty_id: Option<Uuid>,
    /// Specialties this unit may absorb when its own beds are full.
    pub allowed_overflow_specialty_ids: Vec<Uuid>,
    /// Band codes this unit accepts. `None` means every band.
    pub allowed_band_codes: Option<Vec<String>>,
    pub is_active: bool,
    pub sort_order: i32,
}

impl Unit {
    pub fn accepts_specialty(&self, specialty_id: Uuid) -> bool {
        self.primary_specialty_id == Some(specialty_id)
            || self.allowed_overflow_specialty_ids.contains(&specialty_id)
    }

    pub fn is_primary_specialty(&self, specialty_id: Uuid) -> bool {
        self.primary_specialty_id == Some(specialty_id)
    }

    pub fn accepts_band(&self, band_code: &str) -> bool {
        match &self.allowed_band_codes {
            None => true,
            Some(list) => list.iter().any(|c| c == band_code),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Room {
    pub id: Uuid,
    pub unit_id: Uuid,
    pub label: String,
    /// 1 or 2 beds.
    pub capacity: u8,
    pub gender_policy: RoomGenderPolicy,
    pub attributes: RoomAttributes,
    /// Overrides the unit policy when present.
    pub allowed_band_codes: Option<Vec<String>>,
    /// Manual grade override, bypassing the computed value.
    pub grade_override: Option<u8>,
    pub is_active: bool,
}

impl Room {
    pub fn is_shared(&self) -> bool {
        self.capacity > 1
    }

    /// Effective band policy: the room's own list if it has one, otherwise the
    /// unit's.
    pub fn accepts_band(&self, band_code: &str, unit: &Unit) -> bool {
        match &self.allowed_band_codes {
            Some(list) => list.iter().any(|c| c == band_code),
            None => unit.accepts_band(band_code),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bed {
    pub id: Uuid,
    pub room_id: Uuid,
    pub label: String,
    /// Per-bed nudge applied to the computed grade.
    pub grade_adjust: i16,
    /// Manual grade override, bypassing room attributes entirely.
    pub grade_override: Option<u8>,
    pub is_active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Specialty {
    pub id: Uuid,
    pub code: String,
    /// Colourblind-safe hex colour driving the patient accent bar.
    pub color: String,
    pub sort_order: i32,
    pub is_active: bool,
}

/// Non-clinical patient record. No diagnosis, treatment or vital sign lives here;
/// the only care-adjacent field is the specialty the patient is routed to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Patient {
    pub id: Uuid,
    pub external_ref: String,
    pub first_name: String,
    pub last_name: String,
    pub sex: Sex,
    pub birth_date: CalDate,
    pub specialty_id: Option<Uuid>,
    /// How the patient moves. Drives what transport and what room access need
    /// to be ready; see [`crate::mobility`].
    #[serde(default)]
    pub mobility_level: crate::mobility::Mobility,
    /// Stay-profile tag codes (see [`crate::profiles`]).
    pub profile_tags: Vec<String>,
    pub phone: Option<String>,
    pub notes: Option<String>,
    pub is_active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stay {
    pub id: Uuid,
    pub patient_id: Uuid,
    pub unit_id: Uuid,
    pub room_id: Uuid,
    pub bed_id: Uuid,
    pub specialty_id: Option<Uuid>,
    pub status: StayStatus,
    pub planned_start: DateTime<Utc>,
    pub planned_end: Option<DateTime<Utc>>,
    pub actual_start: Option<DateTime<Utc>>,
    pub actual_end: Option<DateTime<Utc>>,
    /// Placed outside the patient's own specialty.
    pub is_overflow: bool,
    /// Minimum grade this patient should be given.
    pub grade_required: u8,
    /// Grade of the bed at admission, for later downgrade detection.
    pub grade_at_admission: Option<u8>,
    /// Snapshot of the band at admission so history stays truthful.
    pub age_band_code_at_admission: Option<String>,
    /// A person staying with the patient — their relation ("parent", "mother",
    /// "spouse" …). Non-clinical: who sleeps in the room, never a diagnosis.
    pub companion_relation: Option<String>,
    /// The companion's sex, so a same-sex room policy can flag a mismatch.
    pub companion_sex: Option<Sex>,
    /// Whether the companion stays overnight. Drives the spare-bed advisory:
    /// a daytime visitor needs no bed, an overnight one does.
    pub companion_overnight: bool,
    /// Number of times this patient has been moved during this stay.
    pub move_count: i32,
    /// Optimistic locking token.
    pub version: i32,
}

impl Stay {
    /// The interval during which this stay holds its bed.
    pub fn occupancy(&self) -> TimeRange {
        let start = self.actual_start.unwrap_or(self.planned_start);
        let end = match self.status {
            StayStatus::Completed => self.actual_end.or(self.planned_end),
            StayStatus::Planned | StayStatus::Active | StayStatus::Cancelled => self.planned_end,
        };
        TimeRange::new(start, end)
    }

    pub fn occupies_bed(&self) -> bool {
        self.status.occupies()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BedBlock {
    pub id: Uuid,
    pub bed_id: Uuid,
    pub kind: BlockKind,
    pub starts_at: DateTime<Utc>,
    pub ends_at: Option<DateTime<Utc>>,
    pub reason: Option<String>,
}

impl BedBlock {
    pub fn range(&self) -> TimeRange {
        TimeRange::new(self.starts_at, self.ends_at)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Movement {
    pub id: Uuid,
    pub stay_id: Uuid,
    pub patient_id: Uuid,
    pub kind: MovementType,
    pub status: MovementStatus,
    pub from_bed_id: Option<Uuid>,
    pub to_bed_id: Option<Uuid>,
    pub scheduled_at: DateTime<Utc>,
    pub executed_at: Option<DateTime<Utc>>,
    pub reason_code: Option<String>,
    pub notes: Option<String>,
}

impl Movement {
    pub fn is_pending(&self) -> bool {
        self.status == MovementStatus::Planned
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn dt(day: u32, hour: u32) -> DateTime<Utc> {
        NaiveDate::from_ymd_opt(2026, 11, day)
            .unwrap()
            .and_hms_opt(hour, 0, 0)
            .unwrap()
            .and_utc()
    }

    #[test]
    fn range_contains_is_half_open() {
        let r = TimeRange::new(dt(10, 8), Some(dt(12, 8)));
        assert!(r.contains(dt(10, 8)));
        assert!(r.contains(dt(11, 23)));
        assert!(!r.contains(dt(12, 8)));
    }

    #[test]
    fn open_ended_range_contains_everything_after_start() {
        let r = TimeRange::new(dt(10, 8), None);
        assert!(r.contains(dt(10, 8)));
        assert!(r.contains(dt(20, 3)));
        assert!(!r.contains(dt(9, 23)), "before the start is not contained");
    }

    #[test]
    fn ranges_overlap_correctly() {
        let a = TimeRange::new(dt(10, 8), Some(dt(12, 8)));
        let b = TimeRange::new(dt(11, 8), Some(dt(13, 8)));
        let c = TimeRange::new(dt(12, 8), Some(dt(14, 8)));
        assert!(a.overlaps(&b));
        assert!(b.overlaps(&a));
        // Back-to-back ranges do not overlap.
        assert!(!a.overlaps(&c));
    }

    #[test]
    fn open_ended_ranges_overlap_anything_after_start() {
        let a = TimeRange::new(dt(10, 8), None);
        let b = TimeRange::new(dt(20, 8), Some(dt(25, 8)));
        assert!(a.overlaps(&b));
        assert!(!a.overlaps(&TimeRange::new(dt(5, 8), Some(dt(9, 8)))));
    }

    #[test]
    fn cancelled_stays_do_not_occupy() {
        assert!(!StayStatus::Cancelled.occupies());
        assert!(StayStatus::Planned.occupies());
        assert!(StayStatus::Active.occupies());
        assert!(!StayStatus::Completed.occupies());
    }

    #[test]
    fn completed_stay_uses_actual_end() {
        let mut stay = minimal_stay(StayStatus::Completed);
        stay.planned_end = Some(dt(15, 10));
        stay.actual_end = Some(dt(14, 16));
        let occ = stay.occupancy();
        assert_eq!(occ.end, Some(dt(14, 16)));
    }

    #[test]
    fn unit_specialty_membership() {
        let primary = Uuid::new_v4();
        let overflow = Uuid::new_v4();
        let stranger = Uuid::new_v4();
        let unit = Unit {
            id: Uuid::new_v4(),
            pole_id: Uuid::new_v4(),
            code: "U1".into(),
            name: "Cardiology".into(),
            primary_specialty_id: Some(primary),
            allowed_overflow_specialty_ids: vec![overflow],
            allowed_band_codes: None,
            is_active: true,
            sort_order: 0,
        };
        assert!(unit.is_primary_specialty(primary));
        assert!(unit.accepts_specialty(overflow));
        assert!(!unit.accepts_specialty(stranger));
    }

    #[test]
    fn room_band_policy_falls_back_to_unit() {
        let mut unit = Unit {
            id: Uuid::new_v4(),
            pole_id: Uuid::new_v4(),
            code: "U".into(),
            name: "U".into(),
            primary_specialty_id: None,
            allowed_overflow_specialty_ids: vec![],
            allowed_band_codes: Some(vec!["jeune".into(), "adulte".into()]),
            is_active: true,
            sort_order: 0,
        };
        let mut room = Room {
            id: Uuid::new_v4(),
            unit_id: unit.id,
            label: "101".into(),
            capacity: 2,
            gender_policy: RoomGenderPolicy::default(),
            attributes: RoomAttributes::default(),
            allowed_band_codes: None,
            grade_override: None,
            is_active: true,
        };

        assert!(room.accepts_band("jeune", &unit));
        assert!(!room.accepts_band("aine", &unit));

        // Room override replaces the unit policy.
        room.allowed_band_codes = Some(vec!["aine".into()]);
        unit.allowed_band_codes = Some(vec!["jeune".into()]);
        assert!(room.accepts_band("aine", &unit));
        assert!(!room.accepts_band("jeune", &unit));
    }

    fn minimal_stay(status: StayStatus) -> Stay {
        Stay {
            id: Uuid::new_v4(),
            patient_id: Uuid::new_v4(),
            unit_id: Uuid::new_v4(),
            room_id: Uuid::new_v4(),
            bed_id: Uuid::new_v4(),
            specialty_id: None,
            status,
            planned_start: dt(10, 8),
            planned_end: Some(dt(15, 10)),
            actual_start: None,
            actual_end: None,
            is_overflow: false,
            grade_required: 2,
            grade_at_admission: None,
            age_band_code_at_admission: None,
            companion_relation: None,
            companion_sex: None,
            companion_overnight: false,
            move_count: 0,
            version: 1,
        }
    }
}
