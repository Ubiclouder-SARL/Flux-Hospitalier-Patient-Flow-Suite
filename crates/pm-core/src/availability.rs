//! Deriving bed availability from stays and blocks.
//!
//! Every function here answers a question about an *instant* or an *interval*.
//! Nothing is cached on the bed, so the board can never disagree with the stays.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::model::{BedBlock, Stay, StayStatus, TimeRange};

/// State of a bed at a given instant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BedState {
    /// Nothing prevents an assignment.
    Free,
    /// A patient is physically there.
    Occupied,
    /// A planned stay will take this bed over the instant being viewed.
    Reserved,
    /// Awaiting housekeeping after a discharge.
    Cleaning,
    /// Maintenance or otherwise unavailable.
    Blocked,
    /// Declared contingency bed held for emergencies.
    Buffered,
    /// The bed no longer exists as a usable resource.
    OutOfService,
}

impl BedState {
    pub fn is_assignable(self) -> bool {
        matches!(self, BedState::Free)
    }

    /// Colour family the UI maps to a CSS token.
    pub fn token(self) -> &'static str {
        match self {
            BedState::Free => "free",
            BedState::Occupied => "occupied",
            BedState::Reserved => "reserved",
            BedState::Cleaning => "cleaning",
            BedState::Blocked => "blocked",
            BedState::Buffered => "buffer",
            BedState::OutOfService => "out-of-service",
        }
    }
}

/// Why a bed cannot take a patient over an interval.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Conflict {
    BedOutOfService,
    Occupied {
        stay_id: Uuid,
        until: Option<DateTime<Utc>>,
    },
    Blocked {
        block_id: Uuid,
        kind: &'static str,
    },
}

/// State of a bed at an instant.
///
/// Precedence: out of service, then blocks, then active occupancy, then planned
/// reservation, then free.
pub fn bed_state_at(
    bed_active: bool,
    stays: &[&Stay],
    blocks: &[&BedBlock],
    at: DateTime<Utc>,
) -> BedState {
    if !bed_active {
        return BedState::OutOfService;
    }

    if let Some(block) = blocks.iter().find(|b| b.range().contains(at)) {
        return match block.kind {
            crate::model::BlockKind::Cleaning => BedState::Cleaning,
            crate::model::BlockKind::Buffer => BedState::Buffered,
            _ => BedState::Blocked,
        };
    }

    if stays
        .iter()
        .any(|s| s.status == StayStatus::Active && s.occupancy().contains(at))
    {
        return BedState::Occupied;
    }

    if stays
        .iter()
        .any(|s| s.status == StayStatus::Planned && s.occupancy().contains(at))
    {
        return BedState::Reserved;
    }

    BedState::Free
}

/// Conflicts that prevent holding a bed for `[from, to)`.
///
/// An empty vector means the bed is free for the whole interval.
pub fn conflicts_for(
    bed_active: bool,
    stays: &[&Stay],
    blocks: &[&BedBlock],
    window: &TimeRange,
) -> Vec<Conflict> {
    if !bed_active {
        return vec![Conflict::BedOutOfService];
    }

    let mut out = Vec::new();

    for block in blocks.iter().filter(|b| b.range().overlaps(window)) {
        out.push(Conflict::Blocked {
            block_id: block.id,
            kind: match block.kind {
                crate::model::BlockKind::Maintenance => "maintenance",
                crate::model::BlockKind::Cleaning => "cleaning",
                crate::model::BlockKind::OutOfService => "out-of-service",
                crate::model::BlockKind::Buffer => "buffer",
            },
        });
    }

    for stay in stays
        .iter()
        .filter(|s| s.occupies_bed() && s.occupancy().overlaps(window))
    {
        out.push(Conflict::Occupied {
            stay_id: stay.id,
            until: stay.occupancy().end,
        });
    }

    out
}

/// True when the bed can be held for the whole window.
pub fn is_available(
    bed_active: bool,
    stays: &[&Stay],
    blocks: &[&BedBlock],
    window: &TimeRange,
) -> bool {
    conflicts_for(bed_active, stays, blocks, window).is_empty()
}

/// The earliest instant at which the bed becomes free, if ever.
///
/// Useful for "this bed frees at 11:00" hints in the availability explorer.
///
/// Note what this cannot say: it chains only ends that are *known*. A stay with
/// no planned discharge contributes no end, so it contributes nothing to the
/// chain, and the function returns `Some(from)` for a bed that will never
/// become free. That is fine for a hint and actively wrong for a forecast —
/// see [`release_at`] for the question that has a "never" in it.
pub fn earliest_free(
    bed_active: bool,
    stays: &[&Stay],
    blocks: &[&BedBlock],
    from: DateTime<Utc>,
) -> Option<DateTime<Utc>> {
    if !bed_active {
        return None;
    }

    let mut candidate = from;
    loop {
        let window = TimeRange::new(candidate, None);
        let blockers: Vec<DateTime<Utc>> = stays
            .iter()
            .filter(|s| s.occupies_bed() && s.occupancy().overlaps(&window))
            .filter_map(|s| s.occupancy().end)
            .chain(
                blocks
                    .iter()
                    .filter(|b| b.range().overlaps(&window))
                    .filter_map(|b| b.ends_at),
            )
            .filter(|end| *end > candidate)
            .collect();

        match blockers.into_iter().min() {
            Some(next) => candidate = next,
            None => return Some(candidate),
        }
    }
}

/// When this bed becomes free — or `None` when it never will.
///
/// The difference from [`earliest_free`] is the whole point. A capacity
/// forecast has to answer "do I have a bed on Thursday", and the honest
/// answer for a bed held by an admission with no planned discharge is *no,
/// and it is not coming back inside any horizon you care to name*. `earliest_free`
/// answers that with `Some(from)`, because an unknown end is simply absent
/// from the chain of known ends. Read as a forecast, that is a bed reported
/// as available while a patient is lying in it with no discharge plan.
///
/// So an open-ended hold is treated as a fact, not a gap: `None` propagates
/// out immediately.
///
/// A bed that is free right now returns `Some(from)`.
pub fn release_at(
    bed_active: bool,
    stays: &[&Stay],
    blocks: &[&BedBlock],
    from: DateTime<Utc>,
) -> Option<DateTime<Utc>> {
    if !bed_active {
        return None;
    }

    let mut candidate = from;
    loop {
        let window = TimeRange::new(candidate, None);

        let holds = stays
            .iter()
            .filter(|s| s.occupies_bed() && s.occupancy().overlaps(&window))
            .map(|s| s.occupancy().end)
            .chain(
                blocks
                    .iter()
                    .filter(|b| b.range().overlaps(&window))
                    .map(|b| b.ends_at),
            )
            .collect::<Vec<Option<DateTime<Utc>>>>();

        // Something is holding this bed with no end on the calendar. Nothing
        // later can release it, so there is no point looking further.
        if holds.iter().any(|end| end.is_none()) {
            return None;
        }

        match holds
            .into_iter()
            .flatten()
            .filter(|end| *end > candidate)
            .min()
        {
            Some(next) => candidate = next,
            None => return Some(candidate),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::BlockKind;
    use chrono::NaiveDate;

    fn dt(day: u32, hour: u32) -> DateTime<Utc> {
        NaiveDate::from_ymd_opt(2026, 11, day)
            .unwrap()
            .and_hms_opt(hour, 0, 0)
            .unwrap()
            .and_utc()
    }

    fn stay(status: StayStatus, start: DateTime<Utc>, end: Option<DateTime<Utc>>) -> Stay {
        Stay {
            id: Uuid::new_v4(),
            patient_id: Uuid::new_v4(),
            unit_id: Uuid::new_v4(),
            room_id: Uuid::new_v4(),
            bed_id: Uuid::new_v4(),
            specialty_id: None,
            status,
            planned_start: start,
            planned_end: end,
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

    fn block(kind: BlockKind, start: DateTime<Utc>, end: Option<DateTime<Utc>>) -> BedBlock {
        BedBlock {
            id: Uuid::new_v4(),
            bed_id: Uuid::new_v4(),
            kind,
            starts_at: start,
            ends_at: end,
            reason: None,
        }
    }

    #[test]
    fn empty_bed_is_free() {
        assert_eq!(bed_state_at(true, &[], &[], dt(10, 9)), BedState::Free);
    }

    #[test]
    fn inactive_bed_is_out_of_service() {
        assert_eq!(
            bed_state_at(false, &[], &[], dt(10, 9)),
            BedState::OutOfService
        );
    }

    #[test]
    fn active_stay_occupies() {
        let s = stay(StayStatus::Active, dt(9, 8), Some(dt(12, 10)));
        assert_eq!(
            bed_state_at(true, &[&s], &[], dt(10, 9)),
            BedState::Occupied
        );
        assert_eq!(bed_state_at(true, &[&s], &[], dt(12, 10)), BedState::Free);
    }

    #[test]
    fn planned_stay_reserves() {
        let s = stay(StayStatus::Planned, dt(11, 14), None);
        assert_eq!(bed_state_at(true, &[&s], &[], dt(10, 9)), BedState::Free);
        assert_eq!(
            bed_state_at(true, &[&s], &[], dt(11, 15)),
            BedState::Reserved
        );
    }

    #[test]
    fn cleaning_block_wins_over_planned_reservation() {
        let s = stay(StayStatus::Planned, dt(10, 8), None);
        let b = block(BlockKind::Cleaning, dt(10, 8), Some(dt(10, 11)));
        assert_eq!(
            bed_state_at(true, &[&s], &[&b], dt(10, 9)),
            BedState::Cleaning
        );
        assert_eq!(
            bed_state_at(true, &[&s], &[&b], dt(10, 12)),
            BedState::Reserved
        );
    }

    #[test]
    fn buffer_block_is_distinct_from_maintenance() {
        let buffer = block(BlockKind::Buffer, dt(10, 0), Some(dt(11, 0)));
        let maint = block(BlockKind::Maintenance, dt(10, 0), Some(dt(11, 0)));
        assert_eq!(
            bed_state_at(true, &[], &[&buffer], dt(10, 12)),
            BedState::Buffered
        );
        assert_eq!(
            bed_state_at(true, &[], &[&maint], dt(10, 12)),
            BedState::Blocked
        );
    }

    #[test]
    fn cancelled_stay_does_not_block() {
        let s = stay(StayStatus::Cancelled, dt(9, 8), Some(dt(12, 10)));
        assert_eq!(bed_state_at(true, &[&s], &[], dt(10, 9)), BedState::Free);
    }

    #[test]
    fn interval_conflict_detects_overlapping_stay() {
        let s = stay(StayStatus::Active, dt(9, 8), Some(dt(11, 16)));
        let window = TimeRange::new(dt(11, 14), Some(dt(15, 10)));
        let conflicts = conflicts_for(true, &[&s], &[], &window);
        assert_eq!(conflicts.len(), 1);
        assert!(matches!(
            conflicts[0],
            Conflict::Occupied { stay_id, until: Some(u) } if stay_id == s.id && u == dt(11, 16)
        ));
    }

    #[test]
    fn interval_back_to_back_is_available() {
        let s = stay(StayStatus::Active, dt(9, 8), Some(dt(11, 11)));
        let window = TimeRange::new(dt(11, 11), Some(dt(15, 10)));
        assert!(is_available(true, &[&s], &[], &window));
    }

    #[test]
    fn earliest_free_chains_stays_and_blocks() {
        let s = stay(StayStatus::Active, dt(9, 8), Some(dt(11, 11)));
        let b = block(BlockKind::Cleaning, dt(11, 11), Some(dt(11, 14)));
        assert_eq!(
            earliest_free(true, &[&s], &[&b], dt(10, 9)),
            Some(dt(11, 14))
        );
    }

    #[test]
    fn earliest_free_is_immediate_when_nothing_overlaps() {
        assert_eq!(earliest_free(true, &[], &[], dt(10, 9)), Some(dt(10, 9)));
    }

    #[test]
    fn earliest_free_returns_none_for_dead_bed() {
        assert_eq!(earliest_free(false, &[], &[], dt(10, 9)), None);
    }

    #[test]
    fn release_at_chains_known_ends_like_earliest_free() {
        let s = stay(StayStatus::Active, dt(9, 8), Some(dt(11, 11)));
        let b = block(BlockKind::Cleaning, dt(11, 11), Some(dt(11, 14)));
        assert_eq!(release_at(true, &[&s], &[&b], dt(10, 9)), Some(dt(11, 14)));
    }

    #[test]
    fn release_at_is_immediate_when_nothing_holds() {
        assert_eq!(release_at(true, &[], &[], dt(10, 9)), Some(dt(10, 9)));
    }

    /// The case `earliest_free` gets wrong for a forecast.
    ///
    /// An admission with no planned discharge has no end to contribute, so
    /// `earliest_free` reports the bed as free at the moment asked about —
    /// which in a capacity view means reporting a bed as available while a
    /// patient is in it. `release_at` reports `None`: not coming back.
    #[test]
    fn release_at_says_never_for_an_open_ended_stay() {
        let s = stay(StayStatus::Active, dt(9, 8), None);
        assert_eq!(
            release_at(true, &[&s], &[], dt(10, 9)),
            None,
            "an open-ended stay must not read as 'free now'"
        );
        // And this is exactly where the two functions disagree.
        assert_eq!(earliest_free(true, &[&s], &[], dt(10, 9)), Some(dt(10, 9)));
    }

    #[test]
    fn release_at_says_never_for_an_open_ended_block() {
        let b = block(BlockKind::Maintenance, dt(10, 0), None);
        assert_eq!(release_at(true, &[], &[&b], dt(10, 9)), None);
    }

    /// An open-ended hold outranks a known end that comes first: the known one
    /// releases the bed into a still-blocked state, so the bed never frees.
    #[test]
    fn release_at_never_wins_over_a_later_known_end() {
        let known = stay(StayStatus::Active, dt(9, 8), Some(dt(11, 11)));
        let open = block(BlockKind::OutOfService, dt(10, 0), None);
        assert_eq!(release_at(true, &[&known], &[&open], dt(10, 9)), None);
    }

    /// A cancelled stay with no end is not a hold at all.
    #[test]
    fn release_at_ignores_cancelled_and_completed_stays() {
        let cancelled = stay(StayStatus::Cancelled, dt(9, 8), None);
        let completed = stay(StayStatus::Completed, dt(9, 8), None);
        assert_eq!(
            release_at(true, &[&cancelled, &completed], &[], dt(10, 9)),
            Some(dt(10, 9))
        );
    }

    /// A planned stay that has not started yet still has to be waited out.
    #[test]
    fn release_at_waits_out_a_future_reservation() {
        let planned = stay(StayStatus::Planned, dt(12, 8), Some(dt(13, 8)));
        assert_eq!(
            release_at(true, &[&planned], &[], dt(10, 9)),
            Some(dt(13, 8))
        );
    }
}
