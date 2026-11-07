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

use std::collections::BTreeMap;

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

    pub fn requires_ack(self) -> bool {
        matches!(self, Verdict::Warn | Verdict::Block)
    }
}

/// Ordered pairwise compatibility between profile tags.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompatibilityMatrix {
    /// `(existing_tag, incoming_tag) -> verdict`. Missing pairs default to
    /// [`Verdict::Ok`].
    pairs: BTreeMap<(String, String), Verdict>,
}

impl CompatibilityMatrix {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record one directed verdict.
    pub fn set(&mut self, existing: impl Into<String>, incoming: impl Into<String>, verdict: Verdict) {
        let key = (existing.into(), incoming.into());
        if verdict == Verdict::Ok {
            self.pairs.remove(&key);
        } else {
            self.pairs.insert(key, verdict);
        }
    }

    /// Record the same verdict for both directions.
    pub fn set_symmetric(&mut self, a: impl Into<String> + Clone, b: impl Into<String> + Clone, verdict: Verdict) {
        self.set(a.clone(), b.clone(), verdict);
        self.set(b, a, verdict);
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
    pub fn worst_pair(&self, existing: &[String], incoming: &[String]) -> Option<(String, String, Verdict)> {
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
}
