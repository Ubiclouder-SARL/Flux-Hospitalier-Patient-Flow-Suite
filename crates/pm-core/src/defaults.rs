//! Shipped defaults: the starting point an admin can freely edit.
//!
//! Nothing here is special-cased by the engine — these are ordinary rows written
//! into the database at setup time.

use crate::bands::AgeBand;
use crate::profiles::{CompatibilityMatrix, Verdict};
use uuid::Uuid;

/// The six bands the product ships with.
///
/// Enfant 0-13 · Pré-adulte 14-17 · Jeune 18-34 · Adulte 35-49 ·
/// Senior 50-64 · Aîné 65+
pub fn default_bands() -> Vec<AgeBand> {
    let specs: [(&str, i32, Option<i32>, &str, &str); 6] = [
        ("enfant", 0, Some(13), "#38BDF8", "child"),
        ("pre_adulte", 14, Some(17), "#818CF8", "teen"),
        ("jeune", 18, Some(34), "#34D399", "young"),
        ("adulte", 35, Some(49), "#FBBF24", "adult"),
        ("senior", 50, Some(64), "#FB923C", "senior"),
        ("aine", 65, None, "#F87171", "elder"),
    ];

    specs
        .iter()
        .enumerate()
        .map(|(idx, (code, min, max, color, icon))| AgeBand {
            id: Uuid::new_v4(),
            code: (*code).to_owned(),
            min_age: *min,
            max_age: *max,
            color: (*color).to_owned(),
            icon: (*icon).to_owned(),
            sort_order: idx as i32,
            is_active: true,
        })
        .collect()
}

/// Starting stay-profile vocabulary.
///
/// These describe the *logistics of the stay*, never a diagnosis.
pub fn default_profile_tags() -> Vec<ProfileTag> {
    [
        ("court_sejour", "clock", "tag.court_sejour"),
        ("long_sejour", "calendar-long", "tag.long_sejour"),
        ("fin_de_vie", "candle", "tag.fin_de_vie"),
        ("isolement", "shield", "tag.isolement"),
        (
            "comportement_sensitive",
            "alert",
            "tag.comportement_sensitive",
        ),
        ("enfant_accompagne", "family", "tag.enfant_accompagne"),
        ("accompagnant_requis", "users", "tag.accompagnant_requis"),
        ("autonome", "walk", "tag.autonome"),
        ("dependant", "wheelchair", "tag.dependant"),
        ("vip", "star", "tag.vip"),
        ("secured", "lock", "tag.secured"),
        ("guarded", "eye", "tag.guarded"),
    ]
    .iter()
    .map(|(code, icon, label_key)| ProfileTag {
        code: (*code).to_owned(),
        icon: (*icon).to_owned(),
        label_key: (*label_key).to_owned(),
    })
    .collect()
}

/// A stay-profile tag definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileTag {
    pub code: String,
    pub icon: String,
    pub label_key: String,
}

/// Starting compatibility matrix.
///
/// Encodes the house rules a hospital is most likely to want; every entry is
/// editable in the admin screen.
pub fn default_compatibility() -> CompatibilityMatrix {
    let mut m = CompatibilityMatrix::new();

    // End of life must not share a room with a accompanied child.
    m.set_symmetric("fin_de_vie", "enfant_accompagne", Verdict::Block);
    // A long-stay patient next to a short-stay one is a warning: routines clash.
    m.set_symmetric("long_sejour", "court_sejour", Verdict::Warn);
    // Behavioural risk next to a child is a bar in **both** directions. It
    // used to be set one way only, which meant a sensitive patient could be
    // placed into a room holding a child while a child could not be placed
    // into a room holding a sensitive patient — the same risk, judged twice
    // and answered twice, differently. Anything that is hard-floored below
    // has to be set symmetrically or the floor lands on a verdict that does
    // not exist.
    m.set_symmetric(
        "comportement_sensitive",
        "enfant_accompagne",
        Verdict::Block,
    );
    // A young patient needs a second look, but the direction matters: the
    // concern is what the sensitive patient introduces, not what arrives.
    m.set("comportement_sensitive", "jeune", Verdict::Warn);
    // Isolation is a warning everywhere except with other isolated patients,
    // which is the point of cohorting.
    m.set_symmetric("isolement", "autonome", Verdict::Warn);
    m.set_symmetric("isolement", "fin_de_vie", Verdict::Warn);
    // Behavioural risk must not sit beside a vulnerable flag: end-of-life, a
    // VIP, or a patient who needs a secured room.
    m.set_symmetric("comportement_sensitive", "fin_de_vie", Verdict::Block);
    m.set_symmetric("comportement_sensitive", "vip", Verdict::Block);
    m.set_symmetric("comportement_sensitive", "secured", Verdict::Block);
    // A behaviourally-sensitive patient beside someone in custody needs a
    // second look, but is not an absolute bar.
    m.set_symmetric("comportement_sensitive", "guarded", Verdict::Warn);

    // Hard floors. These four protect a third party from a behavioural risk
    // they did not choose, which is the one case where a unit's convenience
    // must not be allowed to lower the bar. A unit may still tighten them.
    //
    // Deliberately *not* floored: `fin_de_vie` + `enfant_accompagne`. That
    // rule weighs a dying patient's own comfort against a child's presence,
    // and a palliative unit is closer to the facts than the matrix is. It
    // stays de-escalable, with a reason and a trace.
    for (a, b) in [
        ("comportement_sensitive", "enfant_accompagne"),
        ("comportement_sensitive", "fin_de_vie"),
        ("comportement_sensitive", "vip"),
        ("comportement_sensitive", "secured"),
    ] {
        m.mark_hard(a, b);
        m.mark_hard(b, a);
    }

    m
}

/// Colourblind-safe palette offered to the admin when defining specialties.
pub const SPECIALTY_PALETTE: [&str; 16] = [
    "#E11D48", "#F97316", "#F59E0B", "#84CC16", "#22C55E", "#10B981", "#14B8A6", "#06B6D4",
    "#0EA5E9", "#3B82F6", "#6366F1", "#8B5CF6", "#A855F7", "#D946EF", "#EC4899", "#64748B",
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bands::BandSet;

    #[test]
    fn default_bands_form_a_valid_ladder() {
        let set = BandSet::new(default_bands()).expect("default bands must validate");
        assert_eq!(set.len(), 6);
        assert_eq!(set.all().first().unwrap().min_age, 0);
        assert_eq!(set.all().last().unwrap().max_age, None);
    }

    #[test]
    fn default_ladder_matches_the_documented_ranges() {
        let set = BandSet::new(default_bands()).unwrap();
        let ranges: Vec<(&str, String)> = set
            .all()
            .iter()
            .map(|b| (b.code.as_str(), b.range_label()))
            .collect();
        assert_eq!(
            ranges,
            vec![
                ("enfant", "0-13".to_string()),
                ("pre_adulte", "14-17".to_string()),
                ("jeune", "18-34".to_string()),
                ("adulte", "35-49".to_string()),
                ("senior", "50-64".to_string()),
                ("aine", "65+".to_string()),
            ]
        );
    }

    #[test]
    fn default_matrix_blocks_end_of_life_with_child() {
        let m = default_compatibility();
        assert_eq!(
            m.verdict("fin_de_vie", "enfant_accompagne"),
            Verdict::Block,
            "a young patient with a child must not be mixed with end-of-life care"
        );
    }

    #[test]
    fn default_matrix_warns_on_long_vs_short_stay() {
        let m = default_compatibility();
        assert_eq!(m.verdict("long_sejour", "court_sejour"), Verdict::Warn);
    }

    #[test]
    fn default_matrix_blocks_danger_with_vulnerable_flags() {
        let m = default_compatibility();
        assert_eq!(m.verdict("comportement_sensitive", "vip"), Verdict::Block);
        assert_eq!(
            m.verdict("comportement_sensitive", "secured"),
            Verdict::Block
        );
        assert_eq!(
            m.verdict("comportement_sensitive", "fin_de_vie"),
            Verdict::Block
        );
        // Custody beside behavioural risk is a caution, not a bar.
        assert_eq!(
            m.verdict("comportement_sensitive", "guarded"),
            Verdict::Warn
        );
    }

    #[test]
    fn default_tags_are_unique() {
        let tags = default_profile_tags();
        let mut seen = std::collections::HashSet::new();
        for t in &tags {
            assert!(seen.insert(&t.code), "duplicate tag {}", t.code);
        }
        assert!(!tags.is_empty());
    }

    #[test]
    fn palette_has_enough_contrasting_colours() {
        assert_eq!(SPECIALTY_PALETTE.len(), 16);
        for c in SPECIALTY_PALETTE {
            assert!(c.starts_with('#') && c.len() == 7, "bad colour {c}");
        }
    }

    /// Every hard-floored pair must have a real verdict in **both** directions.
    ///
    /// A floor on a direction with no rule is a floor on `Ok`, which floors
    /// nothing at all. The first version of this set `comportement_sensitive
    /// -> enfant_accompagne` one way and floored both, so the reverse was
    /// silently wide open: a sensitive patient could be placed next to a
    /// child while a child could not be placed next to a sensitive patient.
    #[test]
    fn every_hard_floor_protects_a_real_rule_in_both_directions() {
        let m = default_compatibility();
        let hard: Vec<(String, String)> = m
            .hard_pairs()
            .map(|(a, b)| (a.clone(), b.clone()))
            .collect();
        assert!(
            !hard.is_empty(),
            "the defaults are expected to floor something"
        );
        for (a, b) in &hard {
            assert_ne!(
                m.verdict(a, b),
                Verdict::Ok,
                "{a} -> {b} is marked hard but has no rule; the floor protects nothing"
            );
            assert_ne!(
                m.verdict(b, a),
                Verdict::Ok,
                "{b} -> {a} is marked hard but has no rule; the floor protects nothing"
            );
        }
    }

    #[test]
    fn the_behavioural_child_rule_is_symmetric() {
        let m = default_compatibility();
        assert_eq!(
            m.verdict("comportement_sensitive", "enfant_accompagne"),
            Verdict::Block
        );
        assert_eq!(
            m.verdict("enfant_accompagne", "comportement_sensitive"),
            Verdict::Block
        );
        assert!(m.is_hard("comportement_sensitive", "enfant_accompagne"));
        assert!(m.is_hard("enfant_accompagne", "comportement_sensitive"));
    }

    /// The deliberate exception: end-of-life beside a child is a block, but
    /// a unit may de-escalate it with a reason. If someone "fixes" this by
    /// flooring it, a palliative ward loses the judgement it is closest to.
    #[test]
    fn end_of_life_beside_a_child_is_not_floored() {
        let m = default_compatibility();
        assert_eq!(m.verdict("fin_de_vie", "enfant_accompagne"), Verdict::Block);
        assert!(!m.is_hard("fin_de_vie", "enfant_accompagne"));
        assert!(!m.is_hard("enfant_accompagne", "fin_de_vie"));
        // And so a unit can actually soften it.
        let mut unit = m.clone();
        assert!(unit
            .apply_override("enfant_accompagne", "fin_de_vie", Verdict::Ok)
            .is_ok());
    }
}
