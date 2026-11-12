//! The placement rule engine.
//!
//! Every rule returns a [`Check`] rather than an error, so the UI can show the
//! whole picture at once — what is impossible, what needs an acknowledgement, and
//! what needs a negotiation — instead of failing on the first objection.
//!
//! Severity ordering is meaningful: `Info < Warn < Approval < Block`.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::bands::AgeBand;
use crate::grade::Attr;
use crate::model::{Bed, BedBlock, Patient, Room, Sex, Stay, Unit};
use crate::profiles::{CompatibilityMatrix, Verdict};

/// How strongly a check objects to a placement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// FYI only.
    Info,
    /// Allowed after the user explicitly acknowledges.
    Warn,
    /// Allowed only through the approval workflow (a grade downgrade).
    Approval,
    /// Not allowed without an administrative override.
    Block,
}

impl Severity {
    pub fn blocks(self) -> bool {
        self == Severity::Block
    }

    pub fn needs_action(self) -> bool {
        self >= Severity::Warn
    }
}

/// Application roles, ordered by authority.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Viewer,
    UnitCoordinator,
    BedManager,
    Admin,
}

impl Role {
    /// May this role override a check that demands `required` authority?
    pub fn can_override(self, required: Role) -> bool {
        self >= required
    }
}

/// A single rule outcome.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    /// Stable machine code, e.g. `sex_mismatch`.
    pub code: String,
    pub severity: Severity,
    /// Translation key the UI resolves in the active locale.
    pub i18n_key: String,
    /// Named parameters for the message.
    pub params: Vec<(String, String)>,
    /// Authority required to override this check. `None` means it cannot be
    /// overridden (physical impossibility).
    pub override_role: Option<Role>,
}

impl Check {
    fn new(code: &str, severity: Severity, i18n_key: &str) -> Self {
        Self {
            code: code.to_owned(),
            severity,
            i18n_key: i18n_key.to_owned(),
            params: Vec::new(),
            override_role: None,
        }
    }

    fn with(mut self, key: &str, value: impl Into<String>) -> Self {
        self.params.push((key.to_owned(), value.into()));
        self
    }

    fn overridable_by(mut self, role: Role) -> Self {
        self.override_role = Some(role);
        self
    }
}

/// A person already in the room, for the duration under consideration.
#[derive(Debug, Clone)]
pub struct Occupant<'a> {
    pub patient: &'a Patient,
    pub band_code: Option<&'a str>,
}

/// The bed under consideration together with everything that surrounds it.
#[derive(Debug, Clone)]
pub struct RoomCandidate<'a> {
    pub bed: &'a Bed,
    pub room: &'a Room,
    pub unit: &'a Unit,
    /// Resolved grade of this bed.
    pub grade: u8,
    /// Patients holding a bed in this room over the window under review.
    pub occupants: Vec<Occupant<'a>>,
    /// Stays overlapping the window on this specific bed.
    pub bed_stays: Vec<&'a Stay>,
    /// Blocks overlapping the window on this specific bed.
    pub bed_blocks: Vec<&'a BedBlock>,
}

/// Everything the engine needs to judge a placement.
#[derive(Debug, Clone)]
pub struct PlacementRequest<'a> {
    pub patient: &'a Patient,
    pub patient_band: Option<&'a AgeBand>,
    /// Specialty the patient must be routed to.
    pub required_specialty: Option<Uuid>,
    /// Minimum grade this patient should be given.
    pub grade_required: u8,
    /// Grade of the bed the patient currently holds, when this is a move.
    pub current_grade: Option<u8>,
    /// How many times the patient has already been moved this stay.
    pub current_move_count: i32,
    /// Authority of the person performing the action.
    pub actor: Role,
    /// Whether the actor's scope covers the target unit.
    pub actor_owns_target: bool,
    /// Room attributes the placement cannot do without.
    ///
    /// Empty for an ordinary admission: the ward staff know the building and
    /// pick the room. It is the *bed request* that carries these, because the
    /// person asking may be three buildings away and the whole point of the
    /// request is to say what the room must have.
    pub required_attrs: Vec<Attr>,
    /// Room attributes worth points when present. Never a penalty when absent.
    pub preferred_attrs: Vec<(Attr, i32)>,
    /// Interval the placement is meant to cover.
    pub window_start: DateTime<Utc>,
    pub window_end: Option<DateTime<Utc>>,
}

/// Judge one candidate bed.
pub fn evaluate_placement(
    req: &PlacementRequest<'_>,
    cand: &RoomCandidate<'_>,
    matrix: &CompatibilityMatrix,
) -> Vec<Check> {
    let mut checks = Vec::new();

    check_physical(req, cand, &mut checks);
    check_attributes(req, cand, &mut checks);
    check_gender(cand, req, &mut checks);
    check_bands(req, cand, &mut checks);
    check_profiles(req, cand, matrix, &mut checks);
    check_specialty(req, cand, &mut checks);
    check_grade(req, cand, &mut checks);
    check_move_fatigue(req, &mut checks);

    checks
}

fn check_physical(req: &PlacementRequest<'_>, cand: &RoomCandidate<'_>, out: &mut Vec<Check>) {
    if !cand.bed.is_active {
        out.push(Check::new(
            "bed_out_of_service",
            Severity::Block,
            "rules.bed_out_of_service",
        ));
    }
    if !cand.room.is_active {
        out.push(Check::new(
            "room_inactive",
            Severity::Block,
            "rules.room_inactive",
        ));
    }

    if let Some(stay) = cand.bed_stays.iter().find(|s| s.occupies_bed()) {
        let mut c = Check::new("bed_occupied", Severity::Block, "rules.bed_occupied");
        c = c.with("stay_id", stay.id.to_string());
        if let Some(end) = stay.occupancy().end {
            c = c.with("until", end.to_rfc3339());
        }
        out.push(c);
    }

    for block in &cand.bed_blocks {
        let mut c = Check::new("bed_blocked", Severity::Block, "rules.bed_blocked");
        c = c.with("kind", format!("{:?}", block.kind).to_lowercase());
        if let Some(reason) = &block.reason {
            c = c.with("reason", reason.clone());
        }
        out.push(c);
    }

    if cand.occupants.len() as u8 >= cand.room.capacity {
        out.push(
            Check::new("room_full", Severity::Block, "rules.room_full")
                .with("capacity", cand.room.capacity.to_string()),
        );
    }

    let _ = req.window_start;
    let _ = req.window_end;
}

/// Room attributes the request says it cannot do without.
///
/// One check per missing attribute rather than one check listing them: the UI
/// has to name the thing that is absent ("no private bathroom"), and a single
/// comma-joined blob would need re-splitting at exactly the place where the
/// label is translated.
///
/// Overridable by a bed manager. Physical access is a real constraint, but it
/// is not a physical impossibility — a room can be adapted, a decision can be
/// taken, and refusing outright would leave no way to say yes when that is the
/// right answer. Nobody below a bed manager may wave it away.
fn check_attributes(req: &PlacementRequest<'_>, cand: &RoomCandidate<'_>, out: &mut Vec<Check>) {
    for attr in &req.required_attrs {
        if !attr.get(&cand.room.attributes) {
            out.push(
                Check::new(
                    "attribute_missing",
                    Severity::Block,
                    "rules.attribute_missing",
                )
                .with("attribute", attr.as_str())
                .overridable_by(Role::BedManager),
            );
        }
    }
}

fn check_gender(cand: &RoomCandidate<'_>, req: &PlacementRequest<'_>, out: &mut Vec<Check>) {
    use crate::model::RoomGenderPolicy as P;

    match cand.room.gender_policy {
        P::Any => {}
        P::FemaleOnly if req.patient.sex != Sex::Female => out.push(Check::new(
            "gender_policy_female_only",
            Severity::Block,
            "rules.gender_policy_female_only",
        )),
        P::MaleOnly if req.patient.sex != Sex::Male => out.push(Check::new(
            "gender_policy_male_only",
            Severity::Block,
            "rules.gender_policy_male_only",
        )),
        P::FemaleOnly | P::MaleOnly => {}
        P::SameSex => {
            let mut undetermined = false;
            let mut mismatch = false;
            for occ in &cand.occupants {
                if occ.patient.sex == req.patient.sex {
                    continue;
                }
                if occ.patient.sex == Sex::Other || req.patient.sex == Sex::Other {
                    undetermined = true;
                } else {
                    mismatch = true;
                }
            }
            if mismatch {
                out.push(
                    Check::new("sex_mismatch", Severity::Block, "rules.sex_mismatch")
                        .overridable_by(Role::Admin),
                );
            } else if undetermined {
                out.push(Check::new(
                    "sex_undetermined",
                    Severity::Warn,
                    "rules.sex_undetermined",
                ));
            }
        }
    }
}

fn check_bands(req: &PlacementRequest<'_>, cand: &RoomCandidate<'_>, out: &mut Vec<Check>) {
    let Some(band) = req.patient_band else {
        return;
    };

    if !cand.room.accepts_band(&band.code, cand.unit) {
        out.push(
            Check::new("band_not_allowed", Severity::Warn, "rules.band_not_allowed")
                .with("band", band.code.clone())
                .with("range", band.range_label()),
        );
    }

    let mixed = cand
        .occupants
        .iter()
        .filter_map(|o| o.band_code)
        .any(|other| other != band.code);
    if mixed {
        out.push(Check::new(
            "mixed_age_bands",
            Severity::Warn,
            "rules.mixed_age_bands",
        ));
    }
}

fn check_profiles(
    req: &PlacementRequest<'_>,
    cand: &RoomCandidate<'_>,
    matrix: &CompatibilityMatrix,
    out: &mut Vec<Check>,
) {
    if req.patient.profile_tags.is_empty() {
        return;
    }
    let occupant_tags: Vec<String> = cand
        .occupants
        .iter()
        .flat_map(|o| o.patient.profile_tags.clone())
        .collect();
    if occupant_tags.is_empty() {
        return;
    }

    if let Some((existing, incoming, verdict)) =
        matrix.worst_pair(&occupant_tags, &req.patient.profile_tags)
    {
        let severity = match verdict {
            Verdict::Ok => return,
            Verdict::Warn => Severity::Warn,
            Verdict::Block => Severity::Block,
        };
        let mut c = Check::new(
            "profile_incompatible",
            severity,
            "rules.profile_incompatible",
        )
        .with("existing", existing)
        .with("incoming", incoming);
        if severity == Severity::Block {
            c = c.overridable_by(Role::Admin);
        }
        out.push(c);
    }
}

fn check_specialty(req: &PlacementRequest<'_>, cand: &RoomCandidate<'_>, out: &mut Vec<Check>) {
    let Some(specialty) = req.required_specialty else {
        return;
    };

    if cand.unit.is_primary_specialty(specialty) {
        return;
    }

    if cand
        .unit
        .allowed_overflow_specialty_ids
        .contains(&specialty)
    {
        out.push(
            Check::new(
                "specialty_overflow",
                Severity::Warn,
                "rules.specialty_overflow",
            )
            .with("unit", cand.unit.name.clone())
            .overridable_by(Role::BedManager),
        );
    } else {
        out.push(
            Check::new(
                "specialty_not_allowed",
                Severity::Warn,
                "rules.specialty_not_allowed",
            )
            .with("unit", cand.unit.name.clone())
            .overridable_by(Role::BedManager),
        );
    }
}

fn check_grade(req: &PlacementRequest<'_>, cand: &RoomCandidate<'_>, out: &mut Vec<Check>) {
    if cand.grade < req.grade_required {
        out.push(
            Check::new(
                "grade_below_required",
                Severity::Warn,
                "rules.grade_below_required",
            )
            .with("grade", cand.grade.to_string())
            .with("required", req.grade_required.to_string()),
        );
    }

    if let Some(current) = req.current_grade {
        if cand.grade < current {
            let steps = current - cand.grade;
            let required = if steps >= 2 {
                Role::Admin
            } else {
                Role::BedManager
            };
            out.push(
                Check::new(
                    "grade_downgrade",
                    Severity::Approval,
                    "rules.grade_downgrade",
                )
                .with("from", current.to_string())
                .with("to", cand.grade.to_string())
                .with("steps", steps.to_string())
                .overridable_by(required),
            );
        }
    }
}

fn check_move_fatigue(req: &PlacementRequest<'_>, out: &mut Vec<Check>) {
    if req.current_move_count >= 2 {
        out.push(
            Check::new("move_fatigue", Severity::Warn, "rules.move_fatigue")
                .with("count", req.current_move_count.to_string()),
        );
    }
}

/// The strictest severity in a set of checks.
pub fn worst_severity(checks: &[Check]) -> Severity {
    checks
        .iter()
        .map(|c| c.severity)
        .max()
        .unwrap_or(Severity::Info)
}

/// Can `actor` proceed with this set of checks?
///
/// A plain warning may be acknowledged by whoever is acting. A check that names
/// an `override_role` — an overflow, a grade downgrade, a sex mismatch — demands
/// that authority, and a check that names no authority for a blocking severity is
/// a physical impossibility nobody can wave away.
pub fn can_proceed(checks: &[Check], actor: Role) -> bool {
    forbidden_checks(checks, actor).is_empty()
}

/// Checks the actor is not allowed to wave away.
pub fn forbidden_checks(checks: &[Check], actor: Role) -> Vec<&Check> {
    checks
        .iter()
        .filter(|c| match c.severity {
            Severity::Info => false,
            Severity::Warn | Severity::Approval | Severity::Block => match c.override_role {
                Some(required) => !actor.can_override(required),
                None => c.severity == Severity::Block,
            },
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bands::AgeBand;
    use crate::grade::RoomAttributes;
    use crate::model::RoomGenderPolicy;
    use crate::types::CalDate;
    use chrono::{DateTime, NaiveDate, Utc};

    fn dt(day: u32, hour: u32) -> DateTime<Utc> {
        NaiveDate::from_ymd_opt(2026, 11, day)
            .unwrap()
            .and_hms_opt(hour, 0, 0)
            .unwrap()
            .and_utc()
    }

    fn band(code: &str, min: i32, max: Option<i32>) -> AgeBand {
        AgeBand {
            id: Uuid::new_v4(),
            code: code.into(),
            min_age: min,
            max_age: max,
            color: "#888".into(),
            icon: "user".into(),
            sort_order: 0,
            is_active: true,
        }
    }

    fn patient(sex: Sex, tags: &[&str]) -> Patient {
        Patient {
            id: Uuid::new_v4(),
            external_ref: "P-1".into(),
            first_name: "Marie".into(),
            last_name: "Dupont".into(),
            sex,
            birth_date: CalDate::from_ymd(1980, 3, 3).unwrap(),
            specialty_id: None,
            mobility_level: crate::mobility::Mobility::Autonomous,
            profile_tags: tags.iter().map(|s| s.to_string()).collect(),
            phone: None,
            notes: None,
            is_active: true,
        }
    }

    fn unit(allowed_bands: Option<Vec<String>>) -> Unit {
        Unit {
            id: Uuid::new_v4(),
            pole_id: Uuid::new_v4(),
            code: "CAR".into(),
            name: "Cardiology".into(),
            primary_specialty_id: None,
            allowed_overflow_specialty_ids: vec![],
            allowed_band_codes: allowed_bands,
            is_active: true,
            sort_order: 0,
        }
    }

    fn room(capacity: u8, policy: RoomGenderPolicy) -> Room {
        Room {
            id: Uuid::new_v4(),
            unit_id: Uuid::new_v4(),
            label: "101".into(),
            capacity,
            gender_policy: policy,
            attributes: RoomAttributes::default(),
            allowed_band_codes: None,
            grade_override: None,
            is_active: true,
        }
    }

    fn bed() -> Bed {
        Bed {
            id: Uuid::new_v4(),
            room_id: Uuid::new_v4(),
            label: "101-A".into(),
            grade_adjust: 0,
            grade_override: None,
            is_active: true,
        }
    }

    fn request<'a>(p: &'a Patient, band: Option<&'a AgeBand>) -> PlacementRequest<'a> {
        PlacementRequest {
            patient: p,
            patient_band: band,
            required_specialty: None,
            grade_required: 1,
            current_grade: None,
            current_move_count: 0,
            actor: Role::Admin,
            actor_owns_target: true,
            required_attrs: Vec::new(),
            preferred_attrs: Vec::new(),
            window_start: dt(10, 8),
            window_end: Some(dt(12, 8)),
        }
    }

    fn candidate<'a>(
        bed: &'a Bed,
        room: &'a Room,
        unit: &'a Unit,
        grade: u8,
        occupants: Vec<Occupant<'a>>,
    ) -> RoomCandidate<'a> {
        RoomCandidate {
            bed,
            room,
            unit,
            grade,
            occupants,
            bed_stays: vec![],
            bed_blocks: vec![],
        }
    }

    fn codes(checks: &[Check]) -> Vec<&str> {
        checks.iter().map(|c| c.code.as_str()).collect()
    }

    #[test]
    fn empty_room_with_admin_produces_no_checks() {
        let u = unit(None);
        let r = room(2, RoomGenderPolicy::SameSex);
        let b = bed();
        let p = patient(Sex::Female, &[]);
        let cand = candidate(&b, &r, &u, 3, vec![]);
        let checks = evaluate_placement(&request(&p, None), &cand, &CompatibilityMatrix::new());
        assert!(checks.is_empty(), "got {:?}", codes(&checks));
    }

    #[test]
    fn mixed_sex_in_shared_room_is_a_block_overridable_by_admin() {
        let u = unit(None);
        let r = room(2, RoomGenderPolicy::SameSex);
        let b = bed();
        let existing = patient(Sex::Male, &[]);
        let incoming = patient(Sex::Female, &[]);
        let cand = candidate(
            &b,
            &r,
            &u,
            3,
            vec![Occupant {
                patient: &existing,
                band_code: None,
            }],
        );
        let checks = evaluate_placement(
            &request(&incoming, None),
            &cand,
            &CompatibilityMatrix::new(),
        );
        let sex = checks
            .iter()
            .find(|c| c.code == "sex_mismatch")
            .expect("missing check");
        assert_eq!(sex.severity, Severity::Block);
        assert_eq!(sex.override_role, Some(Role::Admin));
        assert!(!can_proceed(&checks, Role::BedManager));
        assert!(can_proceed(&checks, Role::Admin));
    }

    #[test]
    fn same_sex_roommates_are_fine() {
        let u = unit(None);
        let r = room(2, RoomGenderPolicy::SameSex);
        let b = bed();
        let existing = patient(Sex::Female, &[]);
        let incoming = patient(Sex::Female, &[]);
        let cand = candidate(
            &b,
            &r,
            &u,
            3,
            vec![Occupant {
                patient: &existing,
                band_code: None,
            }],
        );
        let checks = evaluate_placement(
            &request(&incoming, None),
            &cand,
            &CompatibilityMatrix::new(),
        );
        assert!(codes(&checks).is_empty());
    }

    #[test]
    fn unknown_sex_is_a_warning_not_a_block() {
        let u = unit(None);
        let r = room(2, RoomGenderPolicy::SameSex);
        let b = bed();
        let existing = patient(Sex::Other, &[]);
        let incoming = patient(Sex::Female, &[]);
        let cand = candidate(
            &b,
            &r,
            &u,
            3,
            vec![Occupant {
                patient: &existing,
                band_code: None,
            }],
        );
        let checks = evaluate_placement(
            &request(&incoming, None),
            &cand,
            &CompatibilityMatrix::new(),
        );
        assert_eq!(codes(&checks), vec!["sex_undetermined"]);
        assert_eq!(worst_severity(&checks), Severity::Warn);
    }

    #[test]
    fn single_room_ignores_gender_mixing() {
        let u = unit(None);
        let r = room(1, RoomGenderPolicy::Any);
        let b = bed();
        let existing = patient(Sex::Male, &[]);
        let incoming = patient(Sex::Female, &[]);
        let cand = candidate(
            &b,
            &r,
            &u,
            3,
            vec![Occupant {
                patient: &existing,
                band_code: None,
            }],
        );
        let checks = evaluate_placement(
            &request(&incoming, None),
            &cand,
            &CompatibilityMatrix::new(),
        );
        // Only the capacity block remains.
        assert_eq!(codes(&checks), vec!["room_full"]);
    }

    #[test]
    fn band_outside_unit_policy_warns() {
        let u = unit(Some(vec!["adulte".into()]));
        let r = room(2, RoomGenderPolicy::SameSex);
        let b = bed();
        let p = patient(Sex::Female, &[]);
        let jeune = band("jeune", 18, Some(34));
        let cand = candidate(&b, &r, &u, 3, vec![]);
        let checks = evaluate_placement(
            &request(&p, Some(&jeune)),
            &cand,
            &CompatibilityMatrix::new(),
        );
        assert_eq!(codes(&checks), vec!["band_not_allowed"]);
        assert_eq!(worst_severity(&checks), Severity::Warn);
    }

    #[test]
    fn two_different_bands_in_one_room_warns() {
        let u = unit(None);
        let r = room(2, RoomGenderPolicy::SameSex);
        let b = bed();
        let existing = patient(Sex::Female, &[]);
        let incoming = patient(Sex::Female, &[]);
        let cand = candidate(
            &b,
            &r,
            &u,
            3,
            vec![Occupant {
                patient: &existing,
                band_code: Some("aine"),
            }],
        );
        let jeune = band("jeune", 18, Some(34));
        let checks = evaluate_placement(
            &request(&incoming, Some(&jeune)),
            &cand,
            &CompatibilityMatrix::new(),
        );
        assert_eq!(codes(&checks), vec!["mixed_age_bands"]);
    }

    /// The scenario that motivated the profile matrix: same specialty, same
    /// illness, but a young patient and an elderly patient must not share a room.
    #[test]
    fn young_and_elderly_patients_do_not_share_a_room() {
        let u = unit(None);
        let r = room(2, RoomGenderPolicy::SameSex);
        let b = bed();
        let elder = patient(Sex::Female, &["long_sejour"]);
        let young = patient(Sex::Female, &["court_sejour"]);

        let mut matrix = CompatibilityMatrix::new();
        matrix.set_symmetric("long_sejour", "court_sejour", Verdict::Warn);

        let cand = candidate(
            &b,
            &r,
            &u,
            3,
            vec![Occupant {
                patient: &elder,
                band_code: Some("aine"),
            }],
        );
        let jeune = band("jeune", 18, Some(34));
        let checks = evaluate_placement(&request(&young, Some(&jeune)), &cand, &matrix);

        assert!(codes(&checks).contains(&"mixed_age_bands"));
        assert!(codes(&checks).contains(&"profile_incompatible"));
        assert_eq!(worst_severity(&checks), Severity::Warn);
        assert!(can_proceed(&checks, Role::UnitCoordinator));
    }

    #[test]
    fn end_of_life_next_to_child_blocks() {
        let u = unit(None);
        let r = room(2, RoomGenderPolicy::Any);
        let b = bed();
        let child = patient(Sex::Female, &["enfant_accompagne"]);
        let dying = patient(Sex::Male, &["fin_de_vie"]);

        let mut matrix = CompatibilityMatrix::new();
        matrix.set_symmetric("fin_de_vie", "enfant_accompagne", Verdict::Block);

        let cand = candidate(
            &b,
            &r,
            &u,
            3,
            vec![Occupant {
                patient: &child,
                band_code: Some("enfant"),
            }],
        );
        let checks = evaluate_placement(&request(&dying, None), &cand, &matrix);
        let profile = checks
            .iter()
            .find(|c| c.code == "profile_incompatible")
            .expect("missing check");
        assert_eq!(profile.severity, Severity::Block);
        assert!(!can_proceed(&checks, Role::BedManager));
        assert!(can_proceed(&checks, Role::Admin));
    }

    #[test]
    fn overflow_specialty_warns_and_needs_bed_manager() {
        let spec = Uuid::new_v4();
        let mut u = unit(None);
        u.allowed_overflow_specialty_ids = vec![spec];
        let r = room(2, RoomGenderPolicy::SameSex);
        let b = bed();
        let p = patient(Sex::Female, &[]);
        let mut req = request(&p, None);
        req.required_specialty = Some(spec);

        let cand = candidate(&b, &r, &u, 3, vec![]);
        let checks = evaluate_placement(&req, &cand, &CompatibilityMatrix::new());
        assert_eq!(codes(&checks), vec!["specialty_overflow"]);
        assert!(!can_proceed(&checks, Role::UnitCoordinator));
        assert!(can_proceed(&checks, Role::BedManager));
    }

    #[test]
    fn specialty_outside_unit_policy_needs_bed_manager() {
        let u = unit(None);
        let r = room(2, RoomGenderPolicy::SameSex);
        let b = bed();
        let p = patient(Sex::Female, &[]);
        let mut req = request(&p, None);
        req.required_specialty = Some(Uuid::new_v4());

        let cand = candidate(&b, &r, &u, 3, vec![]);
        let checks = evaluate_placement(&req, &cand, &CompatibilityMatrix::new());
        assert_eq!(codes(&checks), vec!["specialty_not_allowed"]);
        assert!(!can_proceed(&checks, Role::UnitCoordinator));
    }

    #[test]
    fn one_step_downgrade_needs_bed_manager_approval() {
        let u = unit(None);
        let r = room(2, RoomGenderPolicy::SameSex);
        let b = bed();
        let p = patient(Sex::Female, &[]);
        let mut req = request(&p, None);
        req.current_grade = Some(4);

        let cand = candidate(&b, &r, &u, 3, vec![]);
        let checks = evaluate_placement(&req, &cand, &CompatibilityMatrix::new());
        let d = checks
            .iter()
            .find(|c| c.code == "grade_downgrade")
            .expect("missing check");
        assert_eq!(d.severity, Severity::Approval);
        assert_eq!(d.override_role, Some(Role::BedManager));
        assert!(!can_proceed(&checks, Role::UnitCoordinator));
        assert!(can_proceed(&checks, Role::BedManager));
    }

    #[test]
    fn two_step_downgrade_escalates_to_admin() {
        let u = unit(None);
        let r = room(2, RoomGenderPolicy::SameSex);
        let b = bed();
        let p = patient(Sex::Female, &[]);
        let mut req = request(&p, None);
        req.current_grade = Some(5);

        let cand = candidate(&b, &r, &u, 2, vec![]);
        let checks = evaluate_placement(&req, &cand, &CompatibilityMatrix::new());
        let d = checks
            .iter()
            .find(|c| c.code == "grade_downgrade")
            .expect("missing check");
        assert_eq!(d.override_role, Some(Role::Admin));
        assert!(!can_proceed(&checks, Role::BedManager));
        assert!(can_proceed(&checks, Role::Admin));
    }

    #[test]
    fn upgrade_is_not_flagged() {
        let u = unit(None);
        let r = room(2, RoomGenderPolicy::SameSex);
        let b = bed();
        let p = patient(Sex::Female, &[]);
        let mut req = request(&p, None);
        req.current_grade = Some(2);

        let cand = candidate(&b, &r, &u, 5, vec![]);
        let checks = evaluate_placement(&req, &cand, &CompatibilityMatrix::new());
        assert!(checks.is_empty());
    }

    #[test]
    fn occupied_bed_is_always_a_hard_block() {
        let u = unit(None);
        let r = room(2, RoomGenderPolicy::SameSex);
        let b = bed();
        let p = patient(Sex::Female, &[]);
        let existing = Stay {
            id: Uuid::new_v4(),
            patient_id: Uuid::new_v4(),
            unit_id: u.id,
            room_id: r.id,
            bed_id: b.id,
            specialty_id: None,
            status: crate::model::StayStatus::Active,
            planned_start: dt(9, 8),
            planned_end: Some(dt(12, 10)),
            actual_start: Some(dt(9, 8)),
            actual_end: None,
            is_overflow: false,
            grade_required: 1,
            grade_at_admission: None,
            age_band_code_at_admission: None,
            companion_relation: None,
            companion_sex: None,
            companion_overnight: false,
            move_count: 0,
            version: 1,
        };
        let mut cand = candidate(&b, &r, &u, 3, vec![]);
        cand.bed_stays.push(&existing);
        let checks = evaluate_placement(&request(&p, None), &cand, &CompatibilityMatrix::new());
        assert!(codes(&checks).contains(&"bed_occupied"));
        assert!(!can_proceed(&checks, Role::Admin));
    }

    #[test]
    fn forbidden_checks_lists_what_the_actor_cannot_wave_away() {
        let u = unit(None);
        let r = room(2, RoomGenderPolicy::SameSex);
        let b = bed();
        let existing = patient(Sex::Male, &[]);
        let incoming = patient(Sex::Female, &[]);
        let cand = candidate(
            &b,
            &r,
            &u,
            3,
            vec![Occupant {
                patient: &existing,
                band_code: None,
            }],
        );
        let checks = evaluate_placement(
            &request(&incoming, None),
            &cand,
            &CompatibilityMatrix::new(),
        );
        assert_eq!(forbidden_checks(&checks, Role::UnitCoordinator).len(), 1);
        assert!(forbidden_checks(&checks, Role::Admin).is_empty());
    }

    #[test]
    fn repeated_moves_are_flagged() {
        let u = unit(None);
        let r = room(2, RoomGenderPolicy::SameSex);
        let b = bed();
        let p = patient(Sex::Female, &[]);
        let mut req = request(&p, None);
        req.current_move_count = 2;
        let cand = candidate(&b, &r, &u, 3, vec![]);
        let checks = evaluate_placement(&req, &cand, &CompatibilityMatrix::new());
        assert_eq!(codes(&checks), vec!["move_fatigue"]);
    }
}
