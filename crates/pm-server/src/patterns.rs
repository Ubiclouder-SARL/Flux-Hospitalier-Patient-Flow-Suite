//! The three cross-cutting patterns.
//!
//! The suite is not seven products. It is one platform with three shapes that
//! keep recurring, and the whole economics of building it depend on defining
//! each shape **once** and letting modules consume it:
//!
//! | Patron | Shape | Consumed by |
//! |---|---|---|
//! | **Verrou** (lock) | a resource is free only when no lock is active on it | Lits, Hygiène, Maintenance |
//! | **Tournée** (round) | one person walks a zone, making ordered stops | Services, Hygiène, Repas, Maintenance |
//! | **Accompagnant** (companion) | a non-patient occupant attached to a stay | Repas, Transports, Visites, Services |
//!
//! What "implemented once" means here, honestly:
//!
//! * **Verrou** already exists as `bed_blocks` plus
//!   [`pm_core::availability::conflicts_for`]. That function is the single
//!   place the question "is this bed free?" is answered, so a cleaning lock
//!   and a maintenance lock already behave identically. This module names the
//!   concept so a new module reaches for it instead of inventing a status flag.
//! * **Tournée** is defined here as a schema and a type. A hairdresser's
//!   morning, a cleaning crew's ward walk, a meal trolley and a technician's
//!   route are the same object: a person, a zone, an ordered list of stops, a
//!   status per stop.
//! * **Accompagnant** is the three columns Phase A put on `stays`. The
//!   normalisation that keeps them clean lives here, so Repas and Transports
//!   cannot disagree about what "no companion" means.
//!
//! The scaffolding here deliberately outruns its consumers: Phase B builds the
//! shapes, C1–C6 arrive and use them. Until then nothing constructs a `Round`
//! or a `Verrou`, which is expected rather than a defect — so the dead-code
//! lint is quiet here, and each pattern is covered by the tests below instead.
#![allow(dead_code)]

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

// ---------------------------------------------------------------------------
// Verrou — the unavailability lock
// ---------------------------------------------------------------------------

pub mod verrou {
    use super::*;

    /// A lock laid on a bed.
    ///
    /// The pattern is a conjunction, and it is the only correct way to read
    /// availability: a bed is free when it *would* be free **and** no verrou
    /// covers the window. Modules never set a bed's state to "blocked" by
    /// hand — they lay a verrou, and the state falls out of it. That is what
    /// stops Hygiène and Maintenance from fighting over one bed.
    ///
    /// Kinds in use today (`bed_blocks.kind`):
    /// `cleaning` · `maintenance` · `out_of_service` · `buffer`.
    ///
    /// A new kind is a string, not a migration.
    #[derive(Debug, Clone, Serialize)]
    pub struct Verrou {
        pub kind: String,
        pub reason: Option<String>,
        pub from: chrono::DateTime<chrono::Utc>,
        pub to: Option<chrono::DateTime<chrono::Utc>>,
    }

    impl Verrou {
        pub fn new(
            kind: impl Into<String>,
            reason: Option<String>,
            from: DateTime<Utc>,
            to: Option<DateTime<Utc>>,
        ) -> Self {
            Self {
                kind: kind.into(),
                reason,
                from,
                to,
            }
        }

        /// Does this lock still bite at `at`?
        pub fn is_active_at(&self, at: DateTime<Utc>) -> bool {
            self.from <= at && self.to.map(|t| t > at).unwrap_or(true)
        }
    }
}

// ---------------------------------------------------------------------------
// Tournée — the round
// ---------------------------------------------------------------------------

pub mod tournee {
    use super::*;

    /// Lifecycle of a whole round.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum RoundStatus {
        Planned,
        InProgress,
        Completed,
        Cancelled,
    }

    /// Lifecycle of one stop. `Skipped` is distinct from "not yet reached":
    /// a room nobody got to must be visible as a gap, not as silence.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum StopStatus {
        Pending,
        InProgress,
        Done,
        Skipped,
    }

    /// One stop on a round.
    ///
    /// The location columns are all optional and get as specific as the module
    /// needs: a meal delivery stops at a unit, a haircut stops at a bed. The
    /// round does not care which, only that stops are ordered and each has a
    /// status.
    #[derive(Debug, Clone, Serialize)]
    pub struct RoundStop {
        pub id: Uuid,
        pub seq: i32,
        pub unit_id: Option<Uuid>,
        pub room_id: Option<Uuid>,
        pub bed_id: Option<Uuid>,
        pub stay_id: Option<Uuid>,
        /// What is being done here, in the module's own vocabulary
        /// (`shampooing`, `terminal_clean`, `meal_dinner`, …).
        pub service_code: Option<String>,
        pub status: StopStatus,
        pub done_at: Option<DateTime<Utc>>,
        pub note: Option<String>,
        // Resolved at load time. Every board wants "Room 214 · Bed B" and making
        // each consumer re-join units/rooms/beds is how six modules end up with
        // six slightly different answers to one question.
        pub unit_name: Option<String>,
        pub room_label: Option<String>,
        pub bed_label: Option<String>,
    }

    /// A round: one person, one zone, one ordered list of stops.
    #[derive(Debug, Clone, Serialize)]
    pub struct Round {
        pub id: Uuid,
        /// Which module is running it. Rounds are shared storage, so a round
        /// has to say who owns it.
        pub module_id: String,
        /// The flavour within the module (`cleaning`, `delivery`, `grooming`).
        pub kind: String,
        pub label: Option<String>,
        pub crew_user_id: Option<Uuid>,
        pub crew_name: Option<String>,
        pub starts_at: Option<DateTime<Utc>>,
        pub ends_at: Option<DateTime<Utc>>,
        pub status: RoundStatus,
        pub stops: Vec<RoundStop>,
    }

    impl Round {
        /// Stops finished over stops planned — the number a wall board shows.
        pub fn progress(&self) -> (usize, usize) {
            let done = self
                .stops
                .iter()
                .filter(|s| matches!(s.status, StopStatus::Done))
                .count();
            (done, self.stops.len())
        }

        /// True when nothing is left to do. A round whose every stop is done or
        /// skipped is complete whether or not anyone marked it so.
        pub fn is_finished(&self) -> bool {
            !self.stops.is_empty()
                && self
                    .stops
                    .iter()
                    .all(|s| matches!(s.status, StopStatus::Done | StopStatus::Skipped))
        }
    }
}

// ---------------------------------------------------------------------------
// Accompagnant — the non-patient occupant
// ---------------------------------------------------------------------------

pub mod accompagnant {
    use super::*;

    /// A person who stays with a patient.
    ///
    /// One entity feeds every module that needs to know someone else is in the
    /// room: an extra meal tray, a seat in the ambulance, a visitor badge, a
    /// companion bed to collect. The rule that keeps it honest is that it is a
    /// *handling* record — who sleeps there — and never a clinical fact.
    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
    pub struct Companion {
        /// `parent`, `mother`, `father`, `spouse`, … Free text: families are
        /// not an enum, and neither is a hospital.
        pub relation: Option<String>,
        /// Only ever `female` / `male` / `other`, because its one job is the
        /// same-sex room advisory.
        pub sex: Option<String>,
        /// Overnight means they need a place to sleep, which is what makes the
        /// room-capacity advisory fire.
        pub overnight: bool,
    }

    impl Companion {
        /// Turn raw request fields into something safe to store.
        ///
        /// Two rules, both there so a stray value cannot trip a CHECK
        /// constraint or, worse, silently mean the wrong thing:
        /// a blank relation is *no* relation, and an unrecognised sex is
        /// *not recorded* rather than a guess.
        pub fn normalise(relation: Option<&str>, sex: Option<&str>, overnight: bool) -> Self {
            Self {
                relation: relation
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned),
                sex: match sex {
                    Some(s @ ("female" | "male" | "other")) => Some(s.to_owned()),
                    _ => None,
                },
                overnight,
            }
        }

        /// Is there a companion at all?
        ///
        /// Any field set counts, the overnight flag included. An ambiguous
        /// record resolves toward *presence*: a ward that plans for nobody and
        /// finds a person at nine at night has failed worse than one that had
        /// a spare BZ.
        pub fn present(&self) -> bool {
            self.relation.is_some() || self.sex.is_some() || self.overnight
        }

        /// A companion bed (the BZ) is only needed for an overnight stay.
        /// Rental and Services both ask this before reserving anything.
        pub fn needs_a_bed(&self) -> bool {
            self.present() && self.overnight
        }
    }
}

// ---------------------------------------------------------------------------
// The shared storage behind Verrou and Tournée
// ---------------------------------------------------------------------------

/// Every module that takes a bed out of service, or sends someone on a walk,
/// goes through these functions. That is the entire economy of the suite: the
/// alternative is six modules each writing their own `INSERT INTO bed_blocks`
/// with their own idea of when a lock is lifted, and a bed that two of them
/// both believe is theirs.
///
/// Two invariants worth stating because everything downstream relies on them:
///
/// 1. A Verrou is *laid* and *lifted*, never edited in place. The lift is what
///    returns the bed to the pool, so there is exactly one code path that can
///    do it and exactly one audit trail when it happens.
/// 2. A round's status is derived from its stops, not set alongside them. A
///    round nobody remembered to close, whose stops are all done, *is* closed.
pub mod store {
    use super::tournee::{Round, RoundStatus, RoundStop, StopStatus};
    use super::*;
    use sqlx::PgPool;

    use crate::error::{ApiError, ApiResult};

    // --- Verrou ------------------------------------------------------------
    //
    // Generic over the executor so a caller can pass either the pool or an open
    // transaction. Locking a bed and recording the job that caused it have to
    // commit together; two round trips that can half-succeed is how a bed ends up
    // blocked with nothing to unblock it.

    /// Lay a lock on a bed and return its id.
    pub async fn lay_verrou<'e, E>(
        exec: E,
        bed_id: Uuid,
        kind: &str,
        from: DateTime<Utc>,
        to: Option<DateTime<Utc>>,
        reason: Option<&str>,
        created_by: Uuid,
    ) -> ApiResult<Uuid>
    where
        E: sqlx::Executor<'e, Database = sqlx::Postgres>,
    {
        if let Some(end) = to {
            ApiError::ensure(
                end > from,
                ApiError::BadRequest,
                "a verrou cannot end before it starts",
            )?;
        }

        let id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO bed_blocks (id, bed_id, kind, starts_at, ends_at, reason, created_by)
             VALUES ($1,$2,$3,$4,$5,$6,$7)",
        )
        .bind(id)
        .bind(bed_id)
        .bind(kind)
        .bind(from)
        .bind(to)
        .bind(reason)
        .bind(created_by)
        .execute(exec)
        .await?;

        Ok(id)
    }

    /// Lift a lock by id, returning the bed it was on so the caller can publish
    /// the right event. `None` when the lock was already gone — which is not an
    /// error, because two modules closing the same job at the same moment is a
    /// race that should resolve quietly rather than loudly.
    pub async fn lift_verrou<'e, E>(exec: E, id: Uuid) -> ApiResult<Option<Uuid>>
    where
        E: sqlx::Executor<'e, Database = sqlx::Postgres>,
    {
        let row: Option<Uuid> =
            sqlx::query_scalar("DELETE FROM bed_blocks WHERE id = $1 RETURNING bed_id")
                .bind(id)
                .fetch_optional(exec)
                .await?;
        Ok(row)
    }

    /// Lift every lock of one kind on one bed. Used when a job is closed and the
    /// exact lock ids were never recorded — a safety net, not the main path.
    pub async fn lift_verrous_of_kind<'e, E>(exec: E, bed_id: Uuid, kind: &str) -> ApiResult<u64>
    where
        E: sqlx::Executor<'e, Database = sqlx::Postgres>,
    {
        let res = sqlx::query("DELETE FROM bed_blocks WHERE bed_id = $1 AND kind = $2")
            .bind(bed_id)
            .bind(kind)
            .execute(exec)
            .await?;
        Ok(res.rows_affected())
    }

    // --- Tournée -----------------------------------------------------------

    /// Create a round. `zone` is free-form jsonb because a round's zone is
    /// genuinely variable — a unit, a floor, a list of rooms — and pinning it
    /// to one shape would break the first module that differs.
    #[allow(clippy::too_many_arguments)]
    pub async fn create_round(
        pool: &PgPool,
        module_id: &str,
        kind: &str,
        label: Option<&str>,
        crew_user_id: Option<Uuid>,
        zone: serde_json::Value,
        starts_at: Option<DateTime<Utc>>,
        ends_at: Option<DateTime<Utc>>,
    ) -> ApiResult<Uuid> {
        let id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO rounds (id, module_id, kind, label, crew_user_id, zone, starts_at, ends_at, status)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,'planned')",
        )
        .bind(id)
        .bind(module_id)
        .bind(kind)
        .bind(label)
        .bind(crew_user_id)
        .bind(zone)
        .bind(starts_at)
        .bind(ends_at)
        .execute(pool)
        .await?;
        Ok(id)
    }

    /// Append a stop. `seq` is the walk order; the caller supplies it rather
    /// than the database deriving it, because "next" means different things to
    /// a crew adding a stop mid-round and a planner building one overnight.
    #[allow(clippy::too_many_arguments)]
    pub async fn add_stop(
        pool: &PgPool,
        round_id: Uuid,
        seq: i32,
        unit_id: Option<Uuid>,
        room_id: Option<Uuid>,
        bed_id: Option<Uuid>,
        stay_id: Option<Uuid>,
        service_code: Option<&str>,
    ) -> ApiResult<Uuid> {
        let id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO round_stops (id, round_id, seq, unit_id, room_id, bed_id, stay_id, service_code, status)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,'pending')",
        )
        .bind(id)
        .bind(round_id)
        .bind(seq)
        .bind(unit_id)
        .bind(room_id)
        .bind(bed_id)
        .bind(stay_id)
        .bind(service_code)
        .execute(pool)
        .await?;
        Ok(id)
    }

    /// Close (or open) a stop and let the round's own status follow.
    ///
    /// The round is never left inconsistent with its stops: starting one stop
    /// starts the round, and closing the last one completes it. A round that
    /// says `planned` while its crew is three stops in is a round that lies on
    /// the wall board.
    pub async fn set_stop_status(
        pool: &PgPool,
        stop_id: Uuid,
        status: StopStatus,
        note: Option<&str>,
    ) -> ApiResult<()> {
        let round_id: Option<Uuid> =
            sqlx::query_scalar("SELECT round_id FROM round_stops WHERE id = $1")
                .bind(stop_id)
                .fetch_optional(pool)
                .await?;
        let round_id = ApiError::required(round_id, "round stop")?;

        let done_at =
            matches!(status, StopStatus::Done | StopStatus::Skipped).then(chrono::Utc::now);

        sqlx::query(
            "UPDATE round_stops
                SET status = $1, done_at = $2, note = COALESCE($3, note)
              WHERE id = $4",
        )
        .bind(status_str(status))
        .bind(done_at)
        .bind(note)
        .bind(stop_id)
        .execute(pool)
        .await?;

        sync_round_status(pool, round_id).await
    }

    /// Recompute a round's status from its stops.
    async fn sync_round_status(pool: &PgPool, round_id: Uuid) -> ApiResult<()> {
        let row: Option<(i64, i64, i64)> = sqlx::query_as(
            "SELECT
                count(*) FILTER (WHERE status = 'pending'),
                count(*) FILTER (WHERE status = 'in_progress'),
                count(*) FILTER (WHERE status IN ('done','skipped'))
             FROM round_stops WHERE round_id = $1",
        )
        .bind(round_id)
        .fetch_optional(pool)
        .await?;

        let Some((pending, in_progress, closed)) = row else {
            return Ok(());
        };

        let next = if closed > 0 && pending == 0 && in_progress == 0 {
            "completed"
        } else if in_progress > 0 {
            "in_progress"
        } else {
            return Ok(()); // still planned, nothing to change
        };

        sqlx::query(
            "UPDATE rounds
                SET status = $1,
                    updated_at = now(),
                    starts_at = COALESCE(starts_at, CASE WHEN $1 <> 'planned' THEN now() END),
                    ends_at = CASE WHEN $1 = 'completed' THEN now() ELSE ends_at END
              WHERE id = $2 AND status <> 'cancelled'",
        )
        .bind(next)
        .bind(round_id)
        .execute(pool)
        .await?;

        Ok(())
    }

    pub async fn cancel_round(pool: &PgPool, round_id: Uuid) -> ApiResult<()> {
        sqlx::query("UPDATE rounds SET status = 'cancelled', updated_at = now() WHERE id = $1")
            .bind(round_id)
            .execute(pool)
            .await?;
        Ok(())
    }

    /// Load one round with its stops, in walk order.
    pub async fn load_round(pool: &PgPool, round_id: Uuid) -> ApiResult<Round> {
        let head = sqlx::query_as::<_, RoundHead>(
            "SELECT r.id, r.module_id, r.kind, r.label, r.crew_user_id, u.display_name,
                    r.starts_at, r.ends_at, r.status
               FROM rounds r
               LEFT JOIN users u ON u.id = r.crew_user_id
              WHERE r.id = $1",
        )
        .bind(round_id)
        .fetch_optional(pool)
        .await?;

        let head = ApiError::required(head, "round")?;
        let stops = load_stops(pool, round_id).await?;

        Ok(Round {
            id: head.id,
            module_id: head.module_id,
            kind: head.kind,
            label: head.label,
            crew_user_id: head.crew_user_id,
            crew_name: head.crew_name,
            starts_at: head.starts_at,
            ends_at: head.ends_at,
            status: parse_round_status(&head.status),
            stops,
        })
    }

    /// Rounds for one module, newest first, with stops attached.
    ///
    /// This is N+1 by design. A module has a handful of live rounds on any given
    /// day, and the alternative — one query with a JSON aggregation — buys a
    /// saving nobody notices at the cost of a query nobody can read.
    pub async fn list_rounds(
        pool: &PgPool,
        module_id: &str,
        statuses: &[&str],
        limit: i64,
    ) -> ApiResult<Vec<Round>> {
        let heads = sqlx::query_as::<_, RoundHead>(
            "SELECT r.id, r.module_id, r.kind, r.label, r.crew_user_id, u.display_name,
                    r.starts_at, r.ends_at, r.status
               FROM rounds r
               LEFT JOIN users u ON u.id = r.crew_user_id
              WHERE r.module_id = $1
                AND ($2::text[] IS NULL OR r.status = ANY($2))
              ORDER BY r.starts_at NULLS LAST, r.created_at DESC
              LIMIT $3",
        )
        .bind(module_id)
        .bind(if statuses.is_empty() {
            None
        } else {
            Some(statuses)
        })
        .bind(limit)
        .fetch_all(pool)
        .await?;

        let mut out = Vec::with_capacity(heads.len());
        for head in heads {
            let stops = load_stops(pool, head.id).await?;
            out.push(Round {
                id: head.id,
                module_id: head.module_id,
                kind: head.kind,
                label: head.label,
                crew_user_id: head.crew_user_id,
                crew_name: head.crew_name,
                starts_at: head.starts_at,
                ends_at: head.ends_at,
                status: parse_round_status(&head.status),
                stops,
            });
        }
        Ok(out)
    }

    async fn load_stops(pool: &PgPool, round_id: Uuid) -> ApiResult<Vec<RoundStop>> {
        let rows = sqlx::query_as::<_, StopRow>(
            "SELECT s.id, s.seq, s.unit_id, s.room_id, s.bed_id, s.stay_id,
                    s.service_code, s.status, s.done_at, s.note,
                    u.label AS unit_name, r.label AS room_label, b.label AS bed_label
               FROM round_stops s
               LEFT JOIN units u ON u.id = s.unit_id
               LEFT JOIN rooms r ON r.id = s.room_id
               LEFT JOIN beds b ON b.id = s.bed_id
              WHERE s.round_id = $1
              ORDER BY s.seq",
        )
        .bind(round_id)
        .fetch_all(pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|s| RoundStop {
                id: s.id,
                seq: s.seq,
                unit_id: s.unit_id,
                room_id: s.room_id,
                bed_id: s.bed_id,
                stay_id: s.stay_id,
                service_code: s.service_code,
                status: parse_stop_status(&s.status),
                done_at: s.done_at,
                note: s.note,
                unit_name: s.unit_name,
                room_label: s.room_label,
                bed_label: s.bed_label,
            })
            .collect())
    }

    fn status_str(s: StopStatus) -> &'static str {
        match s {
            StopStatus::Pending => "pending",
            StopStatus::InProgress => "in_progress",
            StopStatus::Done => "done",
            StopStatus::Skipped => "skipped",
        }
    }

    fn parse_stop_status(s: &str) -> StopStatus {
        match s {
            "in_progress" => StopStatus::InProgress,
            "done" => StopStatus::Done,
            "skipped" => StopStatus::Skipped,
            _ => StopStatus::Pending,
        }
    }

    fn parse_round_status(s: &str) -> RoundStatus {
        match s {
            "in_progress" => RoundStatus::InProgress,
            "completed" => RoundStatus::Completed,
            "cancelled" => RoundStatus::Cancelled,
            _ => RoundStatus::Planned,
        }
    }
}

#[derive(sqlx::FromRow)]
struct RoundHead {
    id: Uuid,
    module_id: String,
    kind: String,
    label: Option<String>,
    crew_user_id: Option<Uuid>,
    crew_name: Option<String>,
    starts_at: Option<DateTime<Utc>>,
    ends_at: Option<DateTime<Utc>>,
    status: String,
}

#[derive(sqlx::FromRow)]
struct StopRow {
    id: Uuid,
    seq: i32,
    unit_id: Option<Uuid>,
    room_id: Option<Uuid>,
    bed_id: Option<Uuid>,
    stay_id: Option<Uuid>,
    service_code: Option<String>,
    status: String,
    done_at: Option<DateTime<Utc>>,
    note: Option<String>,
    unit_name: Option<String>,
    room_label: Option<String>,
    bed_label: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::accompagnant::Companion;
    use super::tournee::{Round, RoundStatus, RoundStop, StopStatus};
    use super::verrou::Verrou;
    use chrono::{Duration, Utc};
    use uuid::Uuid;

    #[test]
    fn a_verrou_bites_until_it_is_lifted() {
        let now = Utc::now();
        let lock = Verrou::new("cleaning", None, now - Duration::hours(1), Some(now));
        assert!(
            !lock.is_active_at(now),
            "a lock ending now must not bite now"
        );
        assert!(lock.is_active_at(now - Duration::minutes(30)));

        let open = Verrou::new("maintenance", None, now - Duration::hours(1), None);
        assert!(open.is_active_at(now + Duration::days(365)));
    }

    #[test]
    fn normalisation_never_stores_a_stray_value() {
        let c = Companion::normalise(Some("   "), Some("unknown"), true);
        assert_eq!(c.relation, None, "blank must mean none, not \"   \"");
        assert_eq!(c.sex, None, "an unrecognised sex must not be guessed");
        assert!(c.overnight);

        let c = Companion::normalise(Some("mother"), Some("female"), false);
        assert_eq!(c.relation.as_deref(), Some("mother"));
        assert_eq!(c.sex.as_deref(), Some("female"));
    }

    #[test]
    fn an_empty_companion_is_absent() {
        assert!(!Companion::default().present());
        assert!(!Companion::default().needs_a_bed());
    }

    #[test]
    fn an_unnamed_overnight_flag_still_counts_as_someone_coming() {
        // Overnight with no relation and no sex named is ambiguous input, but
        // the ambiguity resolves toward *presence*. Dropping the flag silently
        // means a ward plans for nobody and discovers a person at nine at
        // night; honouring it costs one spare BZ. In a hospital the first
        // failure is the worse one, so the flag is believed.
        let c = Companion {
            relation: None,
            sex: None,
            overnight: true,
        };
        assert!(c.present());
        assert!(c.needs_a_bed());
    }

    #[test]
    fn a_round_is_finished_when_no_stop_is_left_open() {
        let stop = |status| RoundStop {
            id: Uuid::new_v4(),
            seq: 1,
            unit_id: None,
            room_id: None,
            bed_id: None,
            stay_id: None,
            service_code: None,
            status,
            done_at: None,
            note: None,
            unit_name: None,
            room_label: None,
            bed_label: None,
        };
        let mut round = Round {
            id: Uuid::new_v4(),
            module_id: "hygiene".into(),
            kind: "cleaning".into(),
            label: None,
            crew_user_id: None,
            crew_name: None,
            starts_at: None,
            ends_at: None,
            status: RoundStatus::InProgress,
            stops: vec![stop(StopStatus::Done), stop(StopStatus::Pending)],
        };
        assert_eq!(round.progress(), (1, 2));
        assert!(!round.is_finished());

        round.stops[1].status = StopStatus::Skipped;
        assert!(round.is_finished(), "skipped is closed, not pending");
    }
}
