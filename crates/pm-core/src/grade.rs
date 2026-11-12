//! Bed quality grading.
//!
//! Not every bed is the same product. A grade is computed from room and bed
//! attributes using admin-configurable weights, and any individual bed can be
//! overridden by a manager ("this single is next to the lift, treat it as a 2").
//!
//! Grades run from [`MIN_GRADE`] to [`MAX_GRADE`]. The asymmetry that matters to
//! the hospital — moving up is easy, moving down needs negotiation — is enforced
//! in [`crate::rules`], not here.

use serde::{Deserialize, Serialize};

pub const MIN_GRADE: u8 = 1;
pub const MAX_GRADE: u8 = 5;

/// Physical attributes of a room. Each one can contribute points to the grade.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomAttributes {
    /// Single-occupancy room.
    pub single: bool,
    /// Private bathroom.
    pub private_bath: bool,
    /// Has a window.
    pub window: bool,
    /// Located in a quiet zone.
    pub quiet: bool,
    /// Close to the nurses' base.
    pub near_nurses_base: bool,
    /// Wheelchair accessible (door width, bathroom).
    pub accessible: bool,
    /// Bariatric capable.
    pub bariatric: bool,
    /// Isolation room.
    pub isolation: bool,
    /// Monitored (call system, vitals display at the base).
    pub monitored: bool,
}

impl RoomAttributes {
    /// Attributes that make a room suitable to share with anyone.
    pub fn is_single(&self) -> bool {
        self.single
    }

    /// Set one attribute by name.
    pub fn set(&mut self, attr: Attr, value: bool) {
        match attr {
            Attr::Single => self.single = value,
            Attr::PrivateBath => self.private_bath = value,
            Attr::Window => self.window = value,
            Attr::Quiet => self.quiet = value,
            Attr::NearNursesBase => self.near_nurses_base = value,
            Attr::Accessible => self.accessible = value,
            Attr::Bariatric => self.bariatric = value,
            Attr::Isolation => self.isolation = value,
            Attr::Monitored => self.monitored = value,
        }
    }
}

/// Per-room attribute overrides. `None` means "inherit the unit's profile".
///
/// This is the same override-with-fallback idiom the app already uses for
/// band policy (`Room::accepts_band` falls back to the unit). A room that has
/// never been configured does not become a room with nine explicit "no"s.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomAttrOverrides {
    pub single: Option<bool>,
    pub private_bath: Option<bool>,
    pub window: Option<bool>,
    pub quiet: Option<bool>,
    pub near_nurses_base: Option<bool>,
    pub accessible: Option<bool>,
    pub bariatric: Option<bool>,
    pub isolation: Option<bool>,
    pub monitored: Option<bool>,
}

impl RoomAttrOverrides {
    /// Resolve a room's attributes against its unit's profile defaults.
    ///
    /// `single` is derived from capacity and never from the profile or the
    /// override. A room that holds three people cannot also be single, and
    /// letting the two disagree gives the matcher two answers for one fact —
    /// the same trap as storing an asset's unit and its bed's unit at once.
    pub fn resolve(&self, capacity: u8, defaults: &RoomAttributes) -> RoomAttributes {
        RoomAttributes {
            single: capacity <= 1,
            private_bath: self.private_bath.unwrap_or(defaults.private_bath),
            window: self.window.unwrap_or(defaults.window),
            quiet: self.quiet.unwrap_or(defaults.quiet),
            near_nurses_base: self.near_nurses_base.unwrap_or(defaults.near_nurses_base),
            accessible: self.accessible.unwrap_or(defaults.accessible),
            bariatric: self.bariatric.unwrap_or(defaults.bariatric),
            isolation: self.isolation.unwrap_or(defaults.isolation),
            monitored: self.monitored.unwrap_or(defaults.monitored),
        }
    }
}

/// The names of the nine attributes.
///
/// [`RoomAttributes`] stores them as booleans, which is right for a room. A
/// *request* cannot say "accessible: false" and mean anything — it can only
/// say which attributes it needs — so the demand side speaks names rather than
/// a second struct of booleans that could contradict the first.
///
/// One spelling for JSON, the API and the database. A second spelling is how
/// drift starts, and the i18n key is derived from this string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Attr {
    Single,
    PrivateBath,
    Window,
    Quiet,
    NearNursesBase,
    Accessible,
    Bariatric,
    Isolation,
    Monitored,
}

impl Attr {
    /// Every attribute, in the order a room form lists them.
    pub const ALL: [Attr; 9] = [
        Attr::Single,
        Attr::PrivateBath,
        Attr::Window,
        Attr::Quiet,
        Attr::NearNursesBase,
        Attr::Accessible,
        Attr::Bariatric,
        Attr::Isolation,
        Attr::Monitored,
    ];

    /// The stored, submitted and translated-by-suffix name.
    pub fn as_str(self) -> &'static str {
        match self {
            Attr::Single => "single",
            Attr::PrivateBath => "private_bath",
            Attr::Window => "window",
            Attr::Quiet => "quiet",
            Attr::NearNursesBase => "near_nurses_base",
            Attr::Accessible => "accessible",
            Attr::Bariatric => "bariatric",
            Attr::Isolation => "isolation",
            Attr::Monitored => "monitored",
        }
    }

    /// Parse a name off the wire or out of a database row.
    pub fn parse(raw: &str) -> Option<Attr> {
        Attr::ALL.into_iter().find(|a| a.as_str() == raw.trim())
    }

    /// Does this room carry the attribute?
    pub fn get(self, a: &RoomAttributes) -> bool {
        match self {
            Attr::Single => a.single,
            Attr::PrivateBath => a.private_bath,
            Attr::Window => a.window,
            Attr::Quiet => a.quiet,
            Attr::NearNursesBase => a.near_nurses_base,
            Attr::Accessible => a.accessible,
            Attr::Bariatric => a.bariatric,
            Attr::Isolation => a.isolation,
            Attr::Monitored => a.monitored,
        }
    }
}

/// Parse a list of attribute names, dropping anything unknown.
///
/// Dropping rather than failing is deliberate at the *read* boundary: a
/// database row written by an older or newer build must not make the whole
/// board unreadable. The write boundary is where unknown names are refused.
pub fn parse_attrs(raw: &[String]) -> Vec<Attr> {
    raw.iter().filter_map(|s| Attr::parse(s)).collect()
}

/// Weights applied to [`RoomAttributes`] when computing a grade.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GradeWeights {
    pub base: i16,
    pub single: i16,
    pub private_bath: i16,
    pub window: i16,
    pub quiet: i16,
    pub near_nurses_base: i16,
    pub accessible: i16,
    pub bariatric: i16,
    pub isolation: i16,
    pub monitored: i16,
}

impl Default for GradeWeights {
    fn default() -> Self {
        Self {
            base: 1,
            single: 2,
            private_bath: 1,
            window: 1,
            quiet: 1,
            near_nurses_base: 0,
            accessible: 1,
            bariatric: 0,
            isolation: 1,
            monitored: 1,
        }
    }
}

impl GradeWeights {
    /// Raw (unclamped) score for a room.
    pub fn raw_score(&self, attrs: &RoomAttributes) -> i16 {
        let mut score = self.base;
        if attrs.single {
            score += self.single;
        }
        if attrs.private_bath {
            score += self.private_bath;
        }
        if attrs.window {
            score += self.window;
        }
        if attrs.quiet {
            score += self.quiet;
        }
        if attrs.near_nurses_base {
            score += self.near_nurses_base;
        }
        if attrs.accessible {
            score += self.accessible;
        }
        if attrs.bariatric {
            score += self.bariatric;
        }
        if attrs.isolation {
            score += self.isolation;
        }
        if attrs.monitored {
            score += self.monitored;
        }
        score
    }
}

/// Resolve the effective grade of a bed.
///
/// `override_grade` wins outright. Otherwise the computed score — room attributes
/// plus the per-bed adjustment — is clamped into [`MIN_GRADE`]..=[`MAX_GRADE`].
pub fn effective_grade(
    attrs: &RoomAttributes,
    weights: &GradeWeights,
    bed_adjust: i16,
    override_grade: Option<u8>,
) -> u8 {
    if let Some(g) = override_grade {
        return g.clamp(MIN_GRADE, MAX_GRADE);
    }
    let score = weights.raw_score(attrs) + bed_adjust;
    score.clamp(MIN_GRADE as i16, MAX_GRADE as i16) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attrs(single: bool, bath: bool, window: bool, quiet: bool) -> RoomAttributes {
        RoomAttributes {
            single,
            private_bath: bath,
            window,
            quiet,
            ..Default::default()
        }
    }

    #[test]
    fn bare_two_bed_room_scores_lowest() {
        let w = GradeWeights::default();
        let g = effective_grade(&RoomAttributes::default(), &w, 0, None);
        assert_eq!(g, MIN_GRADE);
    }

    #[test]
    fn single_with_bath_window_quiet_scores_max() {
        let w = GradeWeights::default();
        let a = attrs(true, true, true, true);
        let g = effective_grade(&a, &w, 0, None);
        assert_eq!(g, MAX_GRADE);
    }

    #[test]
    fn bed_adjust_moves_the_grade() {
        let w = GradeWeights::default();
        let a = attrs(true, true, true, false); // 1+2+1+1 = 5
        assert_eq!(effective_grade(&a, &w, 0, None), 5);
        assert_eq!(effective_grade(&a, &w, -2, None), 3);
    }

    #[test]
    fn override_wins_and_is_clamped() {
        let w = GradeWeights::default();
        let a = attrs(true, true, true, true);
        assert_eq!(effective_grade(&a, &w, 0, Some(2)), 2);
        // Out-of-range overrides are clamped, never trusted.
        assert_eq!(
            effective_grade(&RoomAttributes::default(), &w, 0, Some(99)),
            MAX_GRADE
        );
    }

    #[test]
    fn score_is_clamped_at_both_ends() {
        let w = GradeWeights {
            base: -50,
            ..Default::default()
        };
        assert_eq!(
            effective_grade(&RoomAttributes::default(), &w, 0, None),
            MIN_GRADE
        );

        let w = GradeWeights {
            base: 500,
            ..Default::default()
        };
        assert_eq!(
            effective_grade(&RoomAttributes::default(), &w, 0, None),
            MAX_GRADE
        );
    }

    #[test]
    fn custom_weights_change_the_ranking() {
        // A hospital that cares only about isolation and monitoring.
        let w = GradeWeights {
            base: 1,
            single: 0,
            private_bath: 0,
            window: 0,
            quiet: 0,
            near_nurses_base: 0,
            accessible: 0,
            bariatric: 0,
            isolation: 2,
            monitored: 2,
        };
        let isolation = RoomAttributes {
            isolation: true,
            monitored: true,
            ..Default::default()
        };
        let fancy_single = attrs(true, true, true, true);
        assert_eq!(effective_grade(&isolation, &w, 0, None), 5);
        assert_eq!(effective_grade(&fancy_single, &w, 0, None), 1);
    }
}
