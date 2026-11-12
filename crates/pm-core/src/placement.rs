//! Candidate ranking for bed placement.
//!
//! The engine never auto-assigns. It produces a ranked list of beds with the
//! score explained, so a human decides with the reasoning visible.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::profiles::CompatibilityMatrix;
use crate::rules::{evaluate_placement, Check, PlacementRequest, RoomCandidate, Severity};

/// Tunable scoring weights.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScoreWeights {
    /// Bed in the patient's own unit.
    pub same_unit: i32,
    /// Bed elsewhere in the same pole.
    pub same_pole: i32,
    /// Unit's primary specialty matches.
    pub primary_specialty: i32,
    /// Unit absorbs an overflow specialty.
    pub overflow: i32,
    /// Points per grade level above the required grade.
    pub grade_surplus: i32,
    /// Ceiling on the grade surplus bonus.
    pub grade_surplus_cap: i32,
    /// Band accepted by the unit/room policy.
    pub band_allowed: i32,
    /// No other age band in the room.
    pub no_mixed_bands: i32,
    /// Where the patient is coming from, used for proximity scoring.
    pub move_penalty: i32,
}

impl Default for ScoreWeights {
    fn default() -> Self {
        Self {
            same_unit: 40,
            same_pole: 25,
            primary_specialty: 15,
            overflow: -30,
            grade_surplus: 5,
            grade_surplus_cap: 15,
            band_allowed: 10,
            no_mixed_bands: 5,
            move_penalty: -10,
        }
    }
}

/// A ward's matching policy.
///
/// `general` in the profile registry is the hospital default; every other
/// profile is layered on top. The engine reads this object, never the profile
/// code — a matcher that branched on the name would be three engines in one
/// coat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PlacementPolicy {
    pub weights: ScoreWeights,
    /// Check code -> the severity to raise it to. Only ever upward.
    pub escalate: HashMap<String, Severity>,
    /// Check codes to drop. Applied to warnings and infos only.
    pub ignore: Vec<String>,
}

/// Apply a ward policy to a set of checks.
///
/// Two one-directional rules, and both matter:
///
///  * an escalation can only *raise* a severity. A profile may tighten a
///    warning into a block; it may never soften a block into an advisory.
///  * an ignore removes only warnings and infos. A Block is not a preference
///    that a ward can switch off — if "the room is full" could be ignored, the
///    app would be lying about the one thing it exists to know.
pub fn apply_policy(policy: &PlacementPolicy, checks: &mut Vec<Check>) {
    for check in checks.iter_mut() {
        if let Some(target) = policy.escalate.get(&check.code) {
            if *target > check.severity {
                check.severity = *target;
            }
        }
    }
    checks.retain(|c| {
        !(c.severity < Severity::Block && policy.ignore.iter().any(|code| code == &c.code))
    });
}

/// Where the patient is coming from.
#[derive(Debug, Clone, Copy, Default)]
pub struct Origin {
    pub unit_id: Option<Uuid>,
    pub pole_id: Option<Uuid>,
}

/// One explained reason behind a score.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reason {
    pub positive: bool,
    pub i18n_key: String,
    pub params: Vec<(String, String)>,
}

impl Reason {
    fn plus(key: &str, points: i32) -> Self {
        Self {
            positive: true,
            i18n_key: key.to_owned(),
            params: vec![("points".to_owned(), points.to_string())],
        }
    }

    fn minus(key: &str, points: i32) -> Self {
        Self {
            positive: false,
            i18n_key: key.to_owned(),
            params: vec![("points".to_owned(), points.to_string())],
        }
    }
}

/// A ranked candidate bed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    pub bed_id: Uuid,
    pub room_id: Uuid,
    pub unit_id: Uuid,
    pub grade: u8,
    pub score: i32,
    pub checks: Vec<Check>,
    pub reasons: Vec<Reason>,
    pub blocked: bool,
}

/// Score and rank a set of candidate beds.
///
/// Blocked candidates are kept in the result — the UI wants to show *why* a bed
/// was rejected — but always sorted after the usable ones.
///
/// `matrix_for` and `policy_for` resolve **per unit** rather than taking one
/// for the whole ranking. A candidate list spans several wards, and each ward
/// may carry its own rulebook: a unit that tightened a rule must not be
/// proposed the bed it forbids, and a long-stay ward that values occupant
/// compatibility above proximity must be scored by its own weights.
pub fn rank_candidates(
    req: &PlacementRequest<'_>,
    options: &[RoomCandidate<'_>],
    matrix_for: &dyn Fn(Uuid) -> CompatibilityMatrix,
    policy_for: &dyn Fn(Uuid) -> PlacementPolicy,
    origin: Origin,
) -> Vec<Candidate> {
    let mut candidates: Vec<Candidate> = options
        .iter()
        .map(|cand| {
            let policy = policy_for(cand.unit.id);
            let weights = &policy.weights;
            let mut checks = evaluate_placement(req, cand, &matrix_for(cand.unit.id));
            apply_policy(&policy, &mut checks);
            let blocked = checks
                .iter()
                .any(|c| c.severity == Severity::Block && c.override_role.is_none());
            let mut reasons = Vec::new();
            let mut score = 0i32;

            if Some(cand.unit.id) == origin.unit_id {
                score += weights.same_unit;
                reasons.push(Reason::plus("placement.same_unit", weights.same_unit));
            } else if let Some(pole) = origin.pole_id {
                if cand.unit.pole_id == pole {
                    score += weights.same_pole;
                    reasons.push(Reason::plus("placement.same_pole", weights.same_pole));
                }
            }

            if let Some(spec) = req.required_specialty {
                if cand.unit.is_primary_specialty(spec) {
                    score += weights.primary_specialty;
                    reasons.push(Reason::plus(
                        "placement.primary_specialty",
                        weights.primary_specialty,
                    ));
                } else if !cand.unit.accepts_specialty(spec) {
                    score += weights.overflow;
                    reasons.push(Reason::minus("placement.overflow", weights.overflow));
                }
            }

            let surplus = (cand.grade as i32 - req.grade_required as i32).max(0);
            if surplus > 0 {
                let bonus = (surplus * weights.grade_surplus).min(weights.grade_surplus_cap);
                score += bonus;
                reasons.push(Reason::plus("placement.grade_surplus", bonus));
            }

            // Preferred attributes earn points; a room without one is not
            // penalised. That asymmetry is the whole difference between
            // "preferred" and "required", and reversing it would make the
            // soft constraint a hard one with extra steps.
            for (attr, weight) in &req.preferred_attrs {
                if attr.get(&cand.room.attributes) {
                    score += *weight;
                    let mut reason = Reason::plus("placement.pref_present", *weight);
                    reason
                        .params
                        .push(("attribute".to_owned(), attr.as_str().to_owned()));
                    reasons.push(reason);
                }
            }

            if !checks.iter().any(|c| c.code == "band_not_allowed") {
                score += weights.band_allowed;
                reasons.push(Reason::plus("placement.band_allowed", weights.band_allowed));
            }

            if !checks.iter().any(|c| c.code == "mixed_age_bands") {
                score += weights.no_mixed_bands;
                reasons.push(Reason::plus(
                    "placement.no_mixed_bands",
                    weights.no_mixed_bands,
                ));
            }

            if blocked {
                reasons.push(Reason::minus("placement.blocked", 0));
            }

            Candidate {
                bed_id: cand.bed.id,
                room_id: cand.room.id,
                unit_id: cand.unit.id,
                grade: cand.grade,
                score,
                checks,
                reasons,
                blocked,
            }
        })
        .collect();

    candidates.sort_by(|a, b| {
        (a.blocked, -a.score, -(a.grade as i64), a.bed_id.as_bytes()).cmp(&(
            b.blocked,
            -b.score,
            -(b.grade as i64),
            b.bed_id.as_bytes(),
        ))
    });

    candidates
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bands::AgeBand;
    use crate::grade::RoomAttributes;
    use crate::model::{Bed, Patient, Sex};
    use crate::model::{Room, RoomGenderPolicy, Unit};
    use crate::rules::Occupant;
    use crate::types::CalDate;
    use chrono::NaiveDate;

    fn unit(id: Uuid, pole: Uuid, name: &str) -> Unit {
        Unit {
            id,
            pole_id: pole,
            code: name.into(),
            name: name.into(),
            primary_specialty_id: None,
            allowed_overflow_specialty_ids: vec![],
            allowed_band_codes: None,
            is_active: true,
            sort_order: 0,
        }
    }

    fn room(unit_id: Uuid, capacity: u8) -> Room {
        Room {
            id: Uuid::new_v4(),
            unit_id,
            label: "101".into(),
            capacity,
            gender_policy: RoomGenderPolicy::SameSex,
            attributes: RoomAttributes::default(),
            allowed_band_codes: None,
            grade_override: None,
            is_active: true,
        }
    }

    fn bed(room_id: Uuid, label: &str) -> Bed {
        Bed {
            id: Uuid::new_v4(),
            room_id,
            label: label.into(),
            grade_adjust: 0,
            grade_override: None,
            is_active: true,
        }
    }

    fn adult_band() -> AgeBand {
        AgeBand {
            id: Uuid::new_v4(),
            code: "adulte".into(),
            min_age: 35,
            max_age: Some(49),
            color: "#888".into(),
            icon: "user".into(),
            sort_order: 0,
            is_active: true,
        }
    }

    fn patient(sex: Sex) -> Patient {
        Patient {
            id: Uuid::new_v4(),
            external_ref: "P-1".into(),
            first_name: "A".into(),
            last_name: "B".into(),
            sex,
            birth_date: CalDate::from_ymd(1980, 1, 1).unwrap(),
            specialty_id: None,
            mobility_level: crate::mobility::Mobility::Autonomous,
            profile_tags: vec![],
            phone: None,
            notes: None,
            is_active: true,
        }
    }

    fn req<'a>(p: &'a Patient, band: &'a AgeBand) -> PlacementRequest<'a> {
        PlacementRequest {
            patient: p,
            patient_band: Some(band),
            required_specialty: None,
            grade_required: 2,
            current_grade: None,
            current_move_count: 0,
            actor: crate::rules::Role::BedManager,
            actor_owns_target: true,
            required_attrs: Vec::new(),
            preferred_attrs: Vec::new(),
            window_start: NaiveDate::from_ymd_opt(2026, 11, 10)
                .unwrap()
                .and_hms_opt(8, 0, 0)
                .unwrap()
                .and_utc(),
            window_end: None,
        }
    }

    fn cand<'a>(b: &'a Bed, r: &'a Room, u: &'a Unit, grade: u8) -> RoomCandidate<'a> {
        RoomCandidate {
            bed: b,
            room: r,
            unit: u,
            grade,
            occupants: vec![],
            bed_stays: vec![],
            bed_blocks: vec![],
        }
    }

    #[test]
    fn own_unit_outranks_another_unit_in_the_same_pole() {
        let pole = Uuid::new_v4();
        let home = Uuid::new_v4();
        let other = Uuid::new_v4();

        let u_home = unit(home, pole, "Home");
        let u_other = unit(other, pole, "Neighbour");
        let r_home = room(home, 2);
        let r_other = room(other, 2);
        let b_home = bed(r_home.id, "A");
        let b_other = bed(r_other.id, "A");

        let p = patient(Sex::Female);
        let band = adult_band();
        let options = vec![
            cand(&b_other, &r_other, &u_other, 3),
            cand(&b_home, &r_home, &u_home, 3),
        ];
        let ranked = rank_candidates(
            &req(&p, &band),
            &options,
            &|_| CompatibilityMatrix::new(),
            &|_| PlacementPolicy::default(),
            Origin {
                unit_id: Some(home),
                pole_id: Some(pole),
            },
        );

        assert_eq!(ranked[0].unit_id, home);
        assert!(ranked[0].score > ranked[1].score);
    }

    #[test]
    fn higher_grade_beats_lower_grade_when_otherwise_equal() {
        let pole = Uuid::new_v4();
        let home = Uuid::new_v4();
        let u = unit(home, pole, "Home");
        let r1 = room(home, 2);
        let r2 = room(home, 2);
        let b_low = bed(r1.id, "A");
        let b_high = bed(r2.id, "B");

        let p = patient(Sex::Female);
        let band = adult_band();
        let options = vec![cand(&b_low, &r1, &u, 2), cand(&b_high, &r2, &u, 5)];
        let ranked = rank_candidates(
            &req(&p, &band),
            &options,
            &|_| CompatibilityMatrix::new(),
            &|_| PlacementPolicy::default(),
            Origin {
                unit_id: Some(home),
                pole_id: Some(pole),
            },
        );
        assert_eq!(ranked[0].grade, 5);
    }

    #[test]
    fn blocked_candidates_sink_to_the_bottom_but_are_kept() {
        let pole = Uuid::new_v4();
        let home = Uuid::new_v4();
        let u = unit(home, pole, "Home");
        let r_full = room(home, 1);
        let r_free = room(home, 2);
        let b_full = bed(r_full.id, "A");
        let b_free = bed(r_free.id, "B");

        let roommate = patient(Sex::Female);
        let p = patient(Sex::Female);
        let band = adult_band();

        let mut full = cand(&b_full, &r_full, &u, 5);
        full.occupants.push(Occupant {
            patient: &roommate,
            band_code: Some("adulte"),
        });

        let options = vec![full, cand(&b_free, &r_free, &u, 2)];
        let ranked = rank_candidates(
            &req(&p, &band),
            &options,
            &|_| CompatibilityMatrix::new(),
            &|_| PlacementPolicy::default(),
            Origin {
                unit_id: Some(home),
                pole_id: Some(pole),
            },
        );

        assert_eq!(ranked.len(), 2);
        assert!(!ranked[0].blocked);
        assert!(ranked[1].blocked);
        assert_eq!(
            ranked[1].grade, 5,
            "the blocked high-grade bed is still shown"
        );
    }

    #[test]
    fn overflow_is_scored_below_a_primary_match() {
        let pole = Uuid::new_v4();
        let spec = Uuid::new_v4();
        let u_primary = unit(Uuid::new_v4(), pole, "Primary");
        let mut u_primary = u_primary;
        u_primary.primary_specialty_id = Some(spec);
        let u_overflow = unit(Uuid::new_v4(), pole, "Overflow");
        let mut u_overflow = u_overflow;
        u_overflow.allowed_overflow_specialty_ids = vec![spec];

        let r_primary = room(u_primary.id, 2);
        let r_overflow = room(u_overflow.id, 2);
        let b_primary = bed(r_primary.id, "A");
        let b_overflow = bed(r_overflow.id, "A");

        let p = patient(Sex::Female);
        let band = adult_band();
        let mut r = req(&p, &band);
        r.required_specialty = Some(spec);

        let options = vec![
            cand(&b_overflow, &r_overflow, &u_overflow, 3),
            cand(&b_primary, &r_primary, &u_primary, 3),
        ];
        let ranked = rank_candidates(
            &r,
            &options,
            &|_| CompatibilityMatrix::new(),
            &|_| PlacementPolicy::default(),
            Origin::default(),
        );
        assert_eq!(ranked[0].unit_id, u_primary.id);
        assert!(ranked[0].score > ranked[1].score);
    }

    #[test]
    fn reasons_explain_the_score() {
        let pole = Uuid::new_v4();
        let home = Uuid::new_v4();
        let u = unit(home, pole, "Home");
        let r = room(home, 2);
        let b = bed(r.id, "A");
        let p = patient(Sex::Female);
        let band = adult_band();
        let ranked = rank_candidates(
            &req(&p, &band),
            &[cand(&b, &r, &u, 4)],
            &|_| CompatibilityMatrix::new(),
            &|_| PlacementPolicy::default(),
            Origin {
                unit_id: Some(home),
                pole_id: Some(pole),
            },
        );
        let keys: Vec<&str> = ranked[0]
            .reasons
            .iter()
            .map(|r| r.i18n_key.as_str())
            .collect();
        assert!(keys.contains(&"placement.same_unit"));
        assert!(keys.contains(&"placement.grade_surplus"));
    }

    fn raw_check(code: &str, severity: Severity) -> Check {
        Check {
            code: code.into(),
            severity,
            i18n_key: format!("rules.{code}"),
            params: Vec::new(),
            override_role: None,
        }
    }

    #[test]
    fn a_policy_may_raise_a_severity_but_never_lower_it() {
        let mut policy = PlacementPolicy::default();
        policy
            .escalate
            .insert("mixed_age_bands".into(), Severity::Block);
        // An attempt to soften a block must be ignored.
        policy
            .escalate
            .insert("sex_mismatch".into(), Severity::Warn);

        let mut checks = vec![
            raw_check("mixed_age_bands", Severity::Warn),
            raw_check("sex_mismatch", Severity::Block),
        ];
        apply_policy(&policy, &mut checks);

        assert_eq!(checks[0].severity, Severity::Block, "a warning is raised");
        assert_eq!(
            checks[1].severity,
            Severity::Block,
            "a block is never softened by a policy"
        );
    }

    #[test]
    fn a_policy_cannot_ignore_a_block() {
        let mut policy = PlacementPolicy::default();
        policy.ignore.push("bed_occupied".into());
        policy.ignore.push("move_fatigue".into());

        let mut checks = vec![
            raw_check("bed_occupied", Severity::Block),
            raw_check("move_fatigue", Severity::Warn),
        ];
        apply_policy(&policy, &mut checks);

        assert!(
            checks.iter().any(|c| c.code == "bed_occupied"),
            "a block cannot be switched off by a ward"
        );
        assert!(
            !checks.iter().any(|c| c.code == "move_fatigue"),
            "a warning can be ignored"
        );
    }
}
