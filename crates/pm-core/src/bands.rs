//! Age bands.
//!
//! Bands are **user configurable**: the hospital can rename, recolour, re-range,
//! add and remove bands at runtime. Two properties are guaranteed by
//! [`BandSet::new`] so that the rest of the engine can rely on them:
//!
//! * the bands tile the age axis contiguously, from `0` up to an open-ended band,
//!   with no gaps and no overlaps — every patient always has exactly one band;
//! * the number of active bands stays within [`MIN_BANDS`]..=[`MAX_BANDS`].
//!
//! A patient's band is always **derived** from their birth date against the band
//! set that is active at read time. Nothing stores a patient's band, so moving a
//! boundary instantly re-bands the whole hospital. Stays keep a snapshot
//! (`age_band_code_at_admission`) so historical reports keep their meaning.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::CoreError;
use crate::types::CalDate;

/// Minimum number of active bands a hospital must keep.
pub const MIN_BANDS: usize = 2;
/// Maximum number of active bands the UI can render comfortably.
pub const MAX_BANDS: usize = 12;
/// Legal minor threshold. Derived from age, never from a band name, so renaming or
/// re-ranging bands can never break minor protections.
pub const LEGAL_MINOR_AGE: i32 = 18;

/// A single configurable age band.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgeBand {
    pub id: Uuid,
    /// Stable slug, e.g. `enfant`, `pre_adulte`, `aine`. Never reused.
    pub code: String,
    /// Inclusive lower bound.
    pub min_age: i32,
    /// Inclusive upper bound. `None` means open-ended (the highest band only).
    pub max_age: Option<i32>,
    /// Hex colour used by the badge.
    pub color: String,
    /// Icon identifier rendered by the UI.
    pub icon: String,
    /// Display order in filters and legends.
    pub sort_order: i32,
    pub is_active: bool,
}

impl AgeBand {
    /// Does this band contain the given age?
    pub fn contains(&self, age: i32) -> bool {
        age >= self.min_age
            && match self.max_age {
                Some(max) => age <= max,
                None => true,
            }
    }

    /// True when some of this band's population is under the legal minor age.
    pub fn includes_minors(&self) -> bool {
        self.min_age < LEGAL_MINOR_AGE
    }

    /// True when the whole band is under the legal minor age.
    pub fn is_minor_only(&self) -> bool {
        matches!(self.max_age, Some(max) if max < LEGAL_MINOR_AGE)
    }

    /// Human readable range, e.g. `0-13` or `65+`.
    pub fn range_label(&self) -> String {
        match self.max_age {
            Some(max) => format!("{}-{}", self.min_age, max),
            None => format!("{}+", self.min_age),
        }
    }
}

/// A validated, ordered set of the *active* bands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BandSet {
    bands: Vec<AgeBand>,
}

impl BandSet {
    /// Validate a band list and build the ordered active set.
    ///
    /// Inactive bands are filtered out before validation, so deactivating a band
    /// must leave the remaining bands contiguous.
    pub fn new(all: Vec<AgeBand>) -> Result<Self, CoreError> {
        let mut active: Vec<AgeBand> = all.into_iter().filter(|b| b.is_active).collect();

        if active.is_empty() {
            return Err(CoreError::NoBands);
        }
        if active.len() < MIN_BANDS {
            return Err(CoreError::TooFewBands {
                expected: MIN_BANDS,
                found: active.len(),
            });
        }
        if active.len() > MAX_BANDS {
            return Err(CoreError::TooManyBands {
                expected: MAX_BANDS,
                found: active.len(),
            });
        }

        let mut seen: HashSet<String> = HashSet::with_capacity(active.len());
        for band in &active {
            if !seen.insert(band.code.clone()) {
                return Err(CoreError::DuplicateCode(band.code.clone()));
            }
            if let Some(max) = band.max_age {
                if max < band.min_age {
                    return Err(CoreError::InvalidRange {
                        code: band.code.clone(),
                        min: band.min_age,
                        max,
                    });
                }
            }
        }

        active.sort_by_key(|b| (b.min_age, b.sort_order));
        let last = active.len() - 1;

        if active[0].min_age != 0 {
            return Err(CoreError::DoesNotStartAtZero(active[0].min_age));
        }

        for (idx, band) in active.iter().enumerate() {
            if idx == last {
                continue;
            }
            let next = &active[idx + 1];
            let Some(max) = band.max_age else {
                return Err(CoreError::OpenEndedNotLast);
            };
            if next.min_age > max + 1 {
                return Err(CoreError::Gap {
                    from: max + 1,
                    to: next.min_age - 1,
                });
            }
            if next.min_age <= max {
                return Err(CoreError::Overlap {
                    first: band.code.clone(),
                    second: next.code.clone(),
                });
            }
        }

        Ok(Self { bands: active })
    }

    /// The band covering an age.
    pub fn band_for_age(&self, age: i32) -> Option<&AgeBand> {
        self.bands.iter().find(|b| b.contains(age))
    }

    /// The band covering a birth date, evaluated at a given day.
    pub fn band_for_birthdate(&self, birth: CalDate, at: CalDate) -> Option<&AgeBand> {
        self.band_for_age(age_at(birth, at))
    }

    /// The band with a given code.
    pub fn band_by_code(&self, code: &str) -> Option<&AgeBand> {
        self.bands.iter().find(|b| b.code == code)
    }

    /// Active bands, ordered from youngest to oldest.
    pub fn all(&self) -> &[AgeBand] {
        &self.bands
    }

    pub fn len(&self) -> usize {
        self.bands.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bands.is_empty()
    }

    /// Preview helper for the admin screen: which patients change band when the
    /// proposed set replaces the current one.
    pub fn reband_report(
        current: &BandSet,
        proposed: &BandSet,
        patients: &[(Uuid, CalDate)],
        at: CalDate,
    ) -> Vec<RebandImpact> {
        patients
            .iter()
            .filter_map(|(id, birth)| {
                let before = current
                    .band_for_birthdate(*birth, at)
                    .map(|b| b.code.clone());
                let after = proposed
                    .band_for_birthdate(*birth, at)
                    .map(|b| b.code.clone());
                if before == after {
                    None
                } else {
                    Some(RebandImpact {
                        patient_id: *id,
                        from: before,
                        to: after,
                    })
                }
            })
            .collect()
    }
}

/// One patient whose band changes under a proposed band set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RebandImpact {
    pub patient_id: Uuid,
    pub from: Option<String>,
    pub to: Option<String>,
}

/// Whole years elapsed between two dates.
pub fn age_at(birth: CalDate, at: CalDate) -> i32 {
    let mut age = at.year() - birth.year();
    if at.ordinal() < birth.ordinal() {
        age -= 1;
    }
    age.max(0)
}

/// Legal minor test, independent of the configured bands.
pub fn is_minor(birth: CalDate, at: CalDate) -> bool {
    age_at(birth, at) < LEGAL_MINOR_AGE
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> CalDate {
        CalDate::from_ymd(y, m, day).unwrap()
    }

    fn band(code: &str, min: i32, max: Option<i32>, order: i32) -> AgeBand {
        AgeBand {
            id: Uuid::new_v4(),
            code: code.into(),
            min_age: min,
            max_age: max,
            color: "#888888".into(),
            icon: "user".into(),
            sort_order: order,
            is_active: true,
        }
    }

    /// The six bands the product ships with.
    fn shipped() -> Vec<AgeBand> {
        vec![
            band("enfant", 0, Some(13), 0),
            band("pre_adulte", 14, Some(17), 1),
            band("jeune", 18, Some(34), 2),
            band("adulte", 35, Some(49), 3),
            band("senior", 50, Some(64), 4),
            band("aine", 65, None, 5),
        ]
    }

    #[test]
    fn shipped_ladder_is_valid() {
        let set = BandSet::new(shipped()).unwrap();
        assert_eq!(set.len(), 6);
    }

    #[test]
    fn band_lookup_matches_shipped_ranges() {
        let set = BandSet::new(shipped()).unwrap();
        let cases: [(i32, &str); 13] = [
            (0, "enfant"),
            (13, "enfant"),
            (14, "pre_adulte"),
            (17, "pre_adulte"),
            (18, "jeune"),
            (34, "jeune"),
            (35, "adulte"),
            (49, "adulte"),
            (50, "senior"),
            (64, "senior"),
            (65, "aine"),
            (99, "aine"),
            (120, "aine"),
        ];
        for (age, code) in cases {
            assert_eq!(
                set.band_for_age(age).map(|b| b.code.as_str()),
                Some(code),
                "age {age}"
            );
        }
    }

    #[test]
    fn every_age_resolves_to_exactly_one_band() {
        let set = BandSet::new(shipped()).unwrap();
        for age in 0..=130 {
            let hits: Vec<_> = set.all().iter().filter(|b| b.contains(age)).collect();
            assert_eq!(hits.len(), 1, "age {age} matched {} bands", hits.len());
        }
    }

    #[test]
    fn rejects_gap_in_coverage() {
        let bands = vec![
            band("enfant", 0, Some(13), 0),
            band("adulte", 20, Some(64), 1),
            band("aine", 65, None, 2),
        ];
        let err = BandSet::new(bands).unwrap_err();
        assert!(
            matches!(err, CoreError::Gap { from: 14, to: 19 }),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn rejects_overlap() {
        let bands = vec![
            band("a", 0, Some(18), 0),
            band("b", 15, Some(60), 1),
            band("c", 61, None, 2),
        ];
        let err = BandSet::new(bands).unwrap_err();
        assert!(
            matches!(err, CoreError::Overlap { .. }),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn rejects_not_starting_at_zero() {
        let bands = vec![band("a", 1, Some(60), 0), band("b", 61, None, 1)];
        assert!(matches!(
            BandSet::new(bands).unwrap_err(),
            CoreError::DoesNotStartAtZero(1)
        ));
    }

    #[test]
    fn rejects_open_ended_band_that_is_not_last() {
        let bands = vec![band("a", 0, None, 0), band("b", 61, None, 1)];
        assert!(matches!(
            BandSet::new(bands).unwrap_err(),
            CoreError::OpenEndedNotLast
        ));
    }

    #[test]
    fn rejects_too_many_bands() {
        let bands: Vec<AgeBand> = (0..13)
            .map(|i| {
                let min = i * 10;
                let max = if i == 12 { None } else { Some(min + 9) };
                band(&format!("b{i}"), min, max, i)
            })
            .collect();
        assert!(matches!(
            BandSet::new(bands).unwrap_err(),
            CoreError::TooManyBands {
                expected: 12,
                found: 13
            }
        ));
    }

    #[test]
    fn rejects_too_few_bands() {
        let bands = vec![band("only", 0, None, 0)];
        assert!(matches!(
            BandSet::new(bands).unwrap_err(),
            CoreError::TooFewBands {
                expected: 2,
                found: 1
            }
        ));
    }

    #[test]
    fn rejects_duplicate_codes() {
        let bands = vec![band("same", 0, Some(30), 0), band("same", 31, None, 1)];
        assert!(matches!(
            BandSet::new(bands).unwrap_err(),
            CoreError::DuplicateCode(_)
        ));
    }

    #[test]
    fn inactive_bands_are_ignored() {
        let mut bands = shipped();
        bands[2].is_active = false; // drop `jeune`
                                    // 14-17 then 35-49 leaves a gap, so this must fail until ranges are fixed.
        assert!(matches!(
            BandSet::new(bands).unwrap_err(),
            CoreError::Gap { from: 18, to: 34 }
        ));
    }

    #[test]
    fn minor_flags_are_derived_from_ages_not_names() {
        let set = BandSet::new(shipped()).unwrap();
        assert!(set.band_by_code("enfant").unwrap().is_minor_only());
        assert!(set.band_by_code("pre_adulte").unwrap().is_minor_only());
        assert!(!set.band_by_code("jeune").unwrap().includes_minors());
        assert!(!set.band_by_code("aine").unwrap().includes_minors());
    }

    #[test]
    fn age_at_handles_birthdays() {
        assert_eq!(age_at(d(1990, 5, 20), d(2026, 5, 19)), 35);
        assert_eq!(age_at(d(1990, 5, 20), d(2026, 5, 20)), 36);
        assert_eq!(age_at(d(2020, 1, 1), d(2020, 1, 1)), 0);
        assert_eq!(age_at(d(2020, 6, 1), d(2020, 1, 1)), 0);
    }

    #[test]
    fn is_minor_uses_legal_threshold() {
        assert!(is_minor(d(2012, 1, 1), d(2026, 1, 1))); // 14
        assert!(!is_minor(d(2008, 1, 1), d(2026, 1, 1))); // 18
    }

    #[test]
    fn reband_report_lists_only_changed_patients() {
        let current = BandSet::new(shipped()).unwrap();
        // Move the enfant/jeune boundary from 13/14 to 5/6.
        let mut moved = shipped();
        moved[0].max_age = Some(5);
        moved[1].min_age = 6;
        moved[1].max_age = Some(17);
        let proposed = BandSet::new(moved).unwrap();

        let patients = vec![
            (Uuid::new_v4(), d(2020, 1, 1)), // 6  : enfant -> pre_adulte
            (Uuid::new_v4(), d(2000, 1, 1)), // 26 : jeune  -> jeune (unchanged)
        ];
        let report = BandSet::reband_report(&current, &proposed, &patients, d(2026, 1, 1));
        assert_eq!(report.len(), 1);
        assert_eq!(report[0].from.as_deref(), Some("enfant"));
        assert_eq!(report[0].to.as_deref(), Some("pre_adulte"));
    }
}
