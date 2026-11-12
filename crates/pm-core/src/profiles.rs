//! Stay-profile tags and the pairwise compatibility matrix.
//!
//! The application is deliberately **non-clinical**: it never stores a diagnosis.
//! Instead the hospital defines a small vocabulary of tags that describe *the
//! logistics of a stay* — how long it lasts, how noisy the patient is, whether
//! they need quiet, whether they accompany a child — and a matrix saying how any
//! two tags may share a room.
//!
//! The matrix is **ordered**: "placing A into a room already holding B" can be
//! judged differently from the reverse. [`CompatibilityMatrix::set_symmetric`] is
//! provided for the common case where both directions behave the same.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// Outcome of comparing two profile tags.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// No objection.
    #[default]
    Ok,
    /// Allowed, but the user must explicitly acknowledge.
    Warn,
    /// Not allowed without an administrative override.
    Block,
}

impl Verdict {
    pub fn is_blocking(self) -> bool {
        matches!(self, Verdict::Block)
    }

    /// The wire spelling, matching the `verdict` CHECK constraint in SQL.
    pub fn label(self) -> &'static str {
        match self {
            Verdict::Ok => "ok",
            Verdict::Warn => "warn",
            Verdict::Block => "block",
        }
    }

    pub fn requires_ack(self) -> bool {
        matches!(self, Verdict::Warn | Verdict::Block)
    }
}

/// A unit tried to soften a verdict that the hospital has declared a floor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FloorViolation {
    pub existing: String,
    pub incoming: String,
    /// The verdict that may not be gone below.
    pub floor: Verdict,
    /// What the unit asked for.
    pub asked: Verdict,
}

impl FloorViolation {
    pub fn message(&self) -> String {
        format!(
            "{} + {} is a hard floor at {:?}; a unit may tighten it but not soften it",
            self.existing, self.incoming, self.floor
        )
    }
}

/// Ordered pairwise compatibility between profile tags.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompatibilityMatrix {
    /// `(existing_tag, incoming_tag) -> verdict`. Missing pairs default to
    /// [`Verdict::Ok`].
    pairs: BTreeMap<(String, String), Verdict>,
    /// Pairs whose verdict is a **floor**: a unit may tighten them, never
    /// soften them.
    ///
    /// This exists because the permissive default is the one that gets someone
    /// hurt. If every rule can be relaxed locally by whoever finds it
    /// inconvenient, then `Block` does not mean "not allowed", it means "not
    /// allowed unless someone is bothered enough to change it" — and the
    /// places that actually need a hard stop are exactly the places where
    /// nobody wants to be the one arguing for it at 3am.
    ///
    /// The floor is enforced twice: the admin API refuses a softening
    /// outright, and resolution clamps it anyway. The second layer is for
    /// rows that got into the database some other way.
    floors: BTreeSet<(String, String)>,
}

impl CompatibilityMatrix {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record one directed verdict.
    pub fn set(
        &mut self,
        existing: impl Into<String>,
        incoming: impl Into<String>,
        verdict: Verdict,
    ) {
        let key = (existing.into(), incoming.into());
        if verdict == Verdict::Ok {
            self.pairs.remove(&key);
        } else {
            self.pairs.insert(key, verdict);
        }
    }

    /// Record the same verdict for both directions.
    pub fn set_symmetric(
        &mut self,
        a: impl Into<String> + Clone,
        b: impl Into<String> + Clone,
        verdict: Verdict,
    ) {
        self.set(a.clone(), b.clone(), verdict);
        self.set(b, a, verdict);
    }

    /// Declare that a directed pair may not be softened below its current
    /// verdict. Marking a pair that has no recorded verdict floors it at `Ok`,
    /// which is the same as not flooring it, so mark after setting.
    pub fn mark_hard(&mut self, existing: impl Into<String>, incoming: impl Into<String>) {
        self.floors.insert((existing.into(), incoming.into()));
    }

    pub fn clear_hard(&mut self, existing: &str, incoming: &str) {
        self.floors
            .remove(&(existing.to_owned(), incoming.to_owned()));
    }

    pub fn is_hard(&self, existing: &str, incoming: &str) -> bool {
        self.floors
            .contains(&(existing.to_owned(), incoming.to_owned()))
    }

    pub fn hard_pairs(&self) -> impl Iterator<Item = (&String, &String)> {
        self.floors.iter().map(|(a, b)| (a, b))
    }

    /// The floor verdict for a pair: its own verdict if floored, else `Ok`.
    pub fn floor_for(&self, existing: &str, incoming: &str) -> Verdict {
        if self.is_hard(existing, incoming) {
            self.verdict(existing, incoming)
        } else {
            Verdict::Ok
        }
    }

    /// Apply a unit's override of one directed pair.
    ///
    /// Tightening is always allowed. Softening a floored pair is refused, and
    /// the caller gets back the verdict that will actually apply so the UI
    /// can show what happened rather than silently disagreeing with itself.
    ///
    /// Returns `Err` when the override was refused.
    pub fn apply_override(
        &mut self,
        existing: impl Into<String>,
        incoming: impl Into<String>,
        asked: Verdict,
    ) -> Result<Verdict, FloorViolation> {
        let e: String = existing.into();
        let i: String = incoming.into();
        let floor = self.floor_for(&e, &i);
        if asked < floor {
            return Err(FloorViolation {
                existing: e,
                incoming: i,
                floor,
                asked,
            });
        }
        self.set(e, i, asked);
        Ok(asked)
    }

    /// Build the matrix a unit actually runs on: the global rules with that
    /// unit's overrides applied.
    ///
    /// Overrides that would break through a hard floor are clamped to the
    /// floor rather than dropped, so a row that reached the database by some
    /// route that did not check still cannot soften a protected pair. The
    /// clamping is visible in the returned `clamped` list so the admin screen
    /// can say "you asked for X, you are getting Y, here is why" instead of
    /// quietly ignoring someone.
    pub fn resolved_from(
        global: &CompatibilityMatrix,
        overrides: &[(String, String, Verdict)],
    ) -> ResolvedMatrix {
        let mut m = global.clone();
        let mut clamped = Vec::new();
        for (e, i, v) in overrides {
            let floor = global.floor_for(e, i);
            let effective = (*v).max(floor);
            if effective != *v {
                clamped.push(FloorViolation {
                    existing: e.clone(),
                    incoming: i.clone(),
                    floor,
                    asked: *v,
                });
            }
            m.set(e.clone(), i.clone(), effective);
        }
        // Floors travel with the resolved matrix so the placement screen can
        // still tell the operator that a rule here is not negotiable.
        m.floors = global.floors.clone();
        ResolvedMatrix { matrix: m, clamped }
    }

    /// Directed verdict for `incoming` joining a room already holding `existing`.
    pub fn verdict(&self, existing: &str, incoming: &str) -> Verdict {
        self.pairs
            .get(&(existing.to_owned(), incoming.to_owned()))
            .copied()
            .unwrap_or(Verdict::Ok)
    }

    /// The strictest verdict across every pairing of two tag sets.
    pub fn worst_between(&self, existing: &[String], incoming: &[String]) -> Verdict {
        let mut worst = Verdict::Ok;
        for a in existing {
            for b in incoming {
                worst = worst.max(self.verdict(a, b));
                if worst == Verdict::Block {
                    return Verdict::Block;
                }
            }
        }
        worst
    }

    /// The pair that produced the strictest verdict, for the message payload.
    pub fn worst_pair(
        &self,
        existing: &[String],
        incoming: &[String],
    ) -> Option<(String, String, Verdict)> {
        let mut best: Option<(String, String, Verdict)> = None;
        for a in existing {
            for b in incoming {
                let v = self.verdict(a, b);
                if v != Verdict::Ok && best.as_ref().map_or(true, |(_, _, bv)| v > *bv) {
                    best = Some((a.clone(), b.clone(), v));
                    if v == Verdict::Block {
                        return best;
                    }
                }
            }
        }
        best
    }

    pub fn len(&self) -> usize {
        self.pairs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pairs.is_empty()
    }

    pub fn entries(&self) -> impl Iterator<Item = (&(String, String), &Verdict)> {
        self.pairs.iter()
    }
}

/// A unit's effective matrix, plus the overrides that could not be honoured.
#[derive(Debug, Clone)]
pub struct ResolvedMatrix {
    pub matrix: CompatibilityMatrix,
    /// Overrides refused because they broke through a hard floor.
    pub clamped: Vec<FloorViolation>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matrix() -> CompatibilityMatrix {
        let mut m = CompatibilityMatrix::new();
        // End of life must not share a room with a child.
        m.set_symmetric("fin_de_vie", "enfant_accompagne", Verdict::Block);
        // Long stay next to a short stay is merely a warning.
        m.set_symmetric("long_sejour", "court_sejour", Verdict::Warn);
        // Directional: a sensitive-behaviour patient joining a young patient is a
        // warning, the reverse is fine.
        m.set("comportement_sensitive", "jeune", Verdict::Warn);
        m
    }

    #[test]
    fn default_is_ok() {
        let m = CompatibilityMatrix::new();
        assert_eq!(m.verdict("a", "b"), Verdict::Ok);
    }

    #[test]
    fn symmetric_pair_blocks_both_ways() {
        let m = matrix();
        assert_eq!(m.verdict("fin_de_vie", "enfant_accompagne"), Verdict::Block);
        assert_eq!(m.verdict("enfant_accompagne", "fin_de_vie"), Verdict::Block);
    }

    #[test]
    fn asymmetric_pair_only_flags_one_way() {
        let m = matrix();
        assert_eq!(m.verdict("comportement_sensitive", "jeune"), Verdict::Warn);
        assert_eq!(m.verdict("jeune", "comportement_sensitive"), Verdict::Ok);
    }

    #[test]
    fn worst_between_picks_the_strictest() {
        let m = matrix();
        let existing = vec!["long_sejour".to_string(), "fin_de_vie".to_string()];
        let incoming = vec!["court_sejour".to_string(), "enfant_accompagne".to_string()];
        assert_eq!(m.worst_between(&existing, &incoming), Verdict::Block);
        assert_eq!(
            m.worst_pair(&existing, &incoming),
            Some((
                "fin_de_vie".to_string(),
                "enfant_accompagne".to_string(),
                Verdict::Block
            ))
        );
    }

    #[test]
    fn worst_between_returns_warn_when_no_block() {
        let m = matrix();
        let existing = vec!["long_sejour".to_string()];
        let incoming = vec!["court_sejour".to_string()];
        assert_eq!(m.worst_between(&existing, &incoming), Verdict::Warn);
    }

    #[test]
    fn setting_ok_removes_the_entry() {
        let mut m = matrix();
        let before = m.len();
        m.set_symmetric("fin_de_vie", "enfant_accompagne", Verdict::Ok);
        assert_eq!(m.len(), before - 2);
        assert_eq!(m.verdict("fin_de_vie", "enfant_accompagne"), Verdict::Ok);
    }

    fn floored() -> CompatibilityMatrix {
        let mut m = matrix();
        m.mark_hard("fin_de_vie", "enfant_accompagne");
        m.mark_hard("comportement_sensitive", "enfant_accompagne");
        m
    }

    #[test]
    fn a_floor_sits_at_the_current_verdict() {
        let m = floored();
        assert_eq!(
            m.floor_for("fin_de_vie", "enfant_accompagne"),
            Verdict::Block
        );
        // Not floored: no floor at all, so anything goes.
        assert_eq!(m.floor_for("long_sejour", "court_sejour"), Verdict::Ok);
    }

    #[test]
    fn a_unit_may_tighten_a_floored_pair() {
        let mut m = floored();
        // Warn -> Block on a floored pair is fine: making things stricter is
        // never the dangerous direction.
        let r = m.apply_override("long_sejour", "court_sejour", Verdict::Block);
        assert_eq!(r, Ok(Verdict::Block));
        assert_eq!(m.verdict("long_sejour", "court_sejour"), Verdict::Block);
    }

    #[test]
    fn a_unit_may_not_soften_a_floored_pair() {
        let mut m = floored();
        let r = m.apply_override("fin_de_vie", "enfant_accompagne", Verdict::Ok);
        let v = r.expect_err("softening a hard floor must be refused");
        assert_eq!(v.floor, Verdict::Block);
        assert_eq!(v.asked, Verdict::Ok);
        // And the matrix is untouched, not half-applied.
        assert_eq!(m.verdict("fin_de_vie", "enfant_accompagne"), Verdict::Block);
    }

    #[test]
    fn resolution_clamps_a_softening_instead_of_applying_it() {
        // The admin API refuses, but resolution must also refuse: a row that
        // reached the database by some route that did not check must not be
        // able to soften a protected pair.
        let global = floored();
        let overrides = vec![(
            "fin_de_vie".to_string(),
            "enfant_accompagne".to_string(),
            Verdict::Warn,
        )];
        let r = CompatibilityMatrix::resolved_from(&global, &overrides);
        assert_eq!(
            r.matrix.verdict("fin_de_vie", "enfant_accompagne"),
            Verdict::Block
        );
        assert_eq!(r.clamped.len(), 1);
        assert_eq!(r.clamped[0].asked, Verdict::Warn);
        assert_eq!(r.clamped[0].floor, Verdict::Block);
    }

    #[test]
    fn resolution_honours_what_is_allowed() {
        let global = floored();
        let overrides = vec![
            // Tightening an unfloored pair: honoured.
            (
                "long_sejour".to_string(),
                "court_sejour".to_string(),
                Verdict::Block,
            ),
            // Tightening a floored pair: honoured.
            (
                "comportement_sensitive".to_string(),
                "enfant_accompagne".to_string(),
                Verdict::Block,
            ),
        ];
        let r = CompatibilityMatrix::resolved_from(&global, &overrides);
        assert!(r.clamped.is_empty(), "nothing here breaks a floor");
        assert_eq!(
            r.matrix.verdict("long_sejour", "court_sejour"),
            Verdict::Block
        );
    }

    #[test]
    fn floors_travel_with_the_resolved_matrix() {
        // The placement screen has to be able to say "this one is not
        // negotiable", so the floor marking survives resolution even where the
        // unit tightened the rule further.
        let global = floored();
        let overrides = vec![(
            "comportement_sensitive".to_string(),
            "enfant_accompagne".to_string(),
            Verdict::Block,
        )];
        let r = CompatibilityMatrix::resolved_from(&global, &overrides);
        assert!(r
            .matrix
            .is_hard("comportement_sensitive", "enfant_accompagne"));
    }

    #[test]
    fn a_floor_is_directional_like_the_rule_it_protects() {
        // The matrix is ordered, so flooring one direction must not floor the
        // other. `jeune -> sensible` is unguarded and stays unguarded.
        let mut m = matrix();
        m.set("comportement_sensitive", "jeune", Verdict::Warn);
        m.mark_hard("comportement_sensitive", "jeune");
        assert_eq!(
            m.floor_for("comportement_sensitive", "jeune"),
            Verdict::Warn
        );
        assert_eq!(m.floor_for("jeune", "comportement_sensitive"), Verdict::Ok);
        let r = m.apply_override("jeune", "comportement_sensitive", Verdict::Ok);
        assert_eq!(r, Ok(Verdict::Ok));
    }
}
