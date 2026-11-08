//! Capacity forecast — a read-only projection of Lits into the future.
//!
//! **Capacité is not a module. It is a view over Lits**, and that is a decision
//! rather than a shortcut. A dashboard bolted over seven modules has to be
//! honest about seven sources at every instant, and that is precisely where
//! counters start contradicting each other. So this answers one question, from
//! one source, in one pass.
//!
//! The question is the one `availability` cannot answer. `availability` says
//! "can I admit *now*". This says "can I admit *Thursday at 14:00*" by
//! running the same bed-state derivation the cockpit uses, at a shifted clock.
//! No new tables, no second model, nothing that can drift from what the board
//! already shows.
//!
//! What makes a forecast different from a query is that it can be wrong. So
//! the response carries the thing that will disappoint: `stuck` names the beds
//! that will not come back inside the horizon because **nothing on the
//! calendar ends them**. A day cell reading "0 free" without that is a dead
//! end for the person looking at it — they cannot tell a ward that is full
//! from a ward whose patients simply have no discharge dates.

use axum::extract::{Query, State};
use axum::routing::get;
use axum::{Json, Router};
use chrono::{DateTime, Datelike, NaiveDate, TimeZone, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use pm_core::availability::{bed_state_at, BedState};
use pm_core::model::TimeRange;

use crate::api::hospital_tz;
use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::loader::Snapshot;
use crate::state::AppState;

use super::board::visible_units;

pub fn routes() -> Router<AppState> {
    Router::new().route("/forecast", get(forecast))
}

/// Mid-afternoon: the classic capacity census moment. Late enough that the
/// morning admissions have landed, early enough that an afternoon discharge is
/// still ahead of you rather than already counted.
const DEFAULT_HOUR: u32 = 14;
const DEFAULT_DAYS: i64 = 7;
/// Beyond three weeks this stops being a forecast and becomes fiction, because
/// nothing in the system has that much information in it.
const MAX_DAYS: i64 = 21;

#[derive(Debug, Deserialize)]
pub struct ForecastQuery {
    /// Days to project, starting today. Clamped to 1..=[`MAX_DAYS`].
    pub days: Option<i64>,
    /// Hospital-local hour of the day to probe each day. 0..=23.
    pub at: Option<u32>,
    /// Restrict the view to one unit.
    pub unit_id: Option<Uuid>,
    /// Restrict the view to a set of units — what a building or pole expands to.
    /// Combined with `unit_id`, so an older caller is unaffected.
    #[serde(default, deserialize_with = "crate::api::csv_opt_uuids")]
    pub units: Option<Vec<Uuid>>,
}

#[derive(Serialize)]
struct ForecastResponse {
    /// The zone every day below is spoken in. Echoed deliberately: a wrong
    /// zone is silent, and a silent wrong answer is the expensive kind.
    timezone: String,
    at_hour: u32,
    horizon_start: DateTime<Utc>,
    horizon_end: DateTime<Utc>,
    days: Vec<ForecastDay>,
    /// Beds still held at the end of the horizon by something with no end date.
    stuck: Vec<StuckBed>,
}

#[derive(Serialize)]
struct ForecastDay {
    date: NaiveDate,
    /// Monday = 0, matching `visiting_hours.day_of_week`.
    weekday: u32,
    /// The exact UTC instant probed for this day.
    instant: DateTime<Utc>,
    is_today: bool,
    units: Vec<ForecastUnit>,
    total_beds: usize,
    total_free: usize,
}

#[derive(Serialize)]
struct ForecastUnit {
    unit_id: Uuid,
    unit_name: String,
    total: usize,
    free: usize,
    occupied: usize,
    reserved: usize,
    cleaning: usize,
    blocked: usize,
    buffered: usize,
    out_of_service: usize,
    /// Held with no end on the calendar, so it will not free on its own.
    never_frees: usize,
}

#[derive(Serialize)]
struct StuckBed {
    bed_id: Uuid,
    bed_label: String,
    room_label: String,
    unit_id: Uuid,
    unit_name: String,
    state: &'static str,
    /// Which kind of calendar-less hold this is: `open_stay` or `open_block`.
    cause: &'static str,
}

/// Per-state counters, so the day loop reads as one pass rather than a
/// seventeen-line match repeated per unit.
#[derive(Default)]
struct Tally {
    total: usize,
    free: usize,
    occupied: usize,
    reserved: usize,
    cleaning: usize,
    blocked: usize,
    buffered: usize,
    out_of_service: usize,
    never_frees: usize,
}

impl Tally {
    fn add(&mut self, state: BedState, stuck: bool) {
        self.total += 1;
        match state {
            BedState::Free => self.free += 1,
            BedState::Occupied => self.occupied += 1,
            BedState::Reserved => self.reserved += 1,
            BedState::Cleaning => self.cleaning += 1,
            BedState::Blocked => self.blocked += 1,
            BedState::Buffered => self.buffered += 1,
            BedState::OutOfService => self.out_of_service += 1,
        }
        if stuck {
            self.never_frees += 1;
        }
    }
}

/// The ward's own clock, projected onto a given local date and hour.
///
/// `earliest` is what makes the DST spring-forward case deterministic: at the
/// instant the clock jumps over 02:00, "02:30" does not exist, and taking the
/// first valid reading beats failing the request or silently landing an hour
/// off. A capacity board must not 500 because someone looked at a bed on the
/// night the clocks moved.
fn local_instant(tz: Tz, date: NaiveDate, hour: u32) -> Option<DateTime<Utc>> {
    let naive = date.and_hms_opt(hour, 0, 0)?;
    Some(tz.from_local_datetime(&naive).earliest()?.with_timezone(&Utc))
}

/// Which kind of hold keeps this bed from ever freeing after `from`.
///
/// Only holds with *no* end count. A hold that ends on a known date is not
/// stuck — it is merely outside the window, and reporting it here would bury
/// the one case a coordinator can actually act on.
fn open_hold_cause(stays: &[&pm_core::model::Stay], blocks: &[&pm_core::model::BedBlock], from: DateTime<Utc>) -> Option<&'static str> {
    let window = TimeRange::new(from, None);
    if stays
        .iter()
        .any(|s| s.occupies_bed() && s.occupancy().overlaps(&window) && s.occupancy().end.is_none())
    {
        return Some("open_stay");
    }
    if blocks
        .iter()
        .any(|b| b.range().overlaps(&window) && b.ends_at.is_none())
    {
        return Some("open_block");
    }
    None
}

/// "How many beds will I have?" — the forward capacity view.
async fn forecast(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<ForecastQuery>,
) -> ApiResult<Json<ForecastResponse>> {
    let days = q.days.unwrap_or(DEFAULT_DAYS).clamp(1, MAX_DAYS);
    let hour = q.at.unwrap_or(DEFAULT_HOUR);
    if hour > 23 {
        return Err(ApiError::BadRequest(
            "`at` must be an hour of the day, 0 to 23".into(),
        ));
    }

    // Gated by Lits, which for this module means the shared floor rather than a
    // restriction: `grant_required: false` because reading the bed board is the
    // one thing every authenticated role does. What actually limits the answer
    // here is `visible_units` below — a unit coordinator sees their unit's
    // forecast and nothing else. Saying "this is gated by the module grant"
    // would be a comment that reads like a control and enforces nothing.
    crate::modules::require(&user, "lits")?;

    let tz = hospital_tz(&state.pool).await;
    let snap = Snapshot::load(&state.pool).await?;
    let visible = visible_units(&user);

    // Candidate beds are collected once. Re-walking the whole hospital per day
    // would be `days` times the work for the same set.
    let beds: Vec<(Uuid, String, String, Uuid, String)> = snap
        .beds
        .values()
        .filter(|b| b.is_active)
        .filter_map(|b| {
            let room = snap.rooms.get(&b.room_id)?;
            if !room.is_active {
                return None;
            }
            let unit = snap.units.get(&room.unit_id)?;
            if !unit.is_active {
                return None;
            }
            if let Some(allowed) = &visible {
                if !allowed.contains(&unit.id) {
                    return None;
                }
            }
            if let Some(want) = q.unit_id {
                if unit.id != want {
                    return None;
                }
            }
            if let Some(wants) = &q.units {
                if !wants.contains(&unit.id) {
                    return None;
                }
            }
            Some((
                b.id,
                b.label.clone(),
                room.label.clone(),
                unit.id,
                unit.name.clone(),
            ))
        })
        .collect();

    let today = Utc::now().with_timezone(&tz).date_naive();

    // Resolve every day's instant up front, so a timezone that cannot produce
    // one fails before any counting rather than half through the horizon.
    let mut probes: Vec<(NaiveDate, u32, DateTime<Utc>)> = Vec::with_capacity(days as usize);
    for offset in 0..days {
        let date = today + chrono::Duration::days(offset);
        let instant = local_instant(tz, date, hour).ok_or_else(|| {
            ApiError::BadRequest(format!(
                "{hour}:00 does not exist on {date} in {}",
                tz.name()
            ))
        })?;
        probes.push((date, date.weekday().num_days_from_monday(), instant));
    }

    let horizon_start = probes[0].2;
    let horizon_end = probes[probes.len() - 1].2;

    let mut out_days: Vec<ForecastDay> = Vec::with_capacity(probes.len());
    for (date, weekday, instant) in &probes {
        let mut per_unit: std::collections::HashMap<Uuid, (String, Tally)> =
            std::collections::HashMap::new();
        let mut day_total = Tally::default();

        for (bed_id, _bed_label, _room_label, unit_id, unit_name) in &beds {
            let stays = snap.stays_on_bed(*bed_id);
            let blocks = snap.blocks_on_bed(*bed_id);
            let st = bed_state_at(true, &stays, &blocks, *instant);
            let stuck = !st.is_assignable() && open_hold_cause(&stays, &blocks, *instant).is_some();

            day_total.add(st, stuck);
            let entry = per_unit
                .entry(*unit_id)
                .or_insert_with(|| (unit_name.clone(), Tally::default()));
            entry.1.add(st, stuck);
        }

        let mut units: Vec<ForecastUnit> = per_unit
            .into_iter()
            .map(
                |(unit_id, (unit_name, t))| ForecastUnit {
                    unit_id,
                    unit_name,
                    total: t.total,
                    free: t.free,
                    occupied: t.occupied,
                    reserved: t.reserved,
                    cleaning: t.cleaning,
                    blocked: t.blocked,
                    buffered: t.buffered,
                    out_of_service: t.out_of_service,
                    never_frees: t.never_frees,
                },
            )
            .collect();
        units.sort_by(|a, b| a.unit_name.cmp(&b.unit_name));

        out_days.push(ForecastDay {
            date: *date,
            weekday: *weekday,
            instant: *instant,
            is_today: *date == today,
            units,
            total_beds: day_total.total,
            total_free: day_total.free,
        });
    }

    // The tail of the horizon is where a stuck bed actually costs something:
    // by then every known release has already happened, so anything still held
    // is held by something with no date at all.
    let mut stuck: Vec<StuckBed> = Vec::new();
    for (bed_id, bed_label, room_label, unit_id, unit_name) in &beds {
        let stays = snap.stays_on_bed(*bed_id);
        let blocks = snap.blocks_on_bed(*bed_id);
        let st = bed_state_at(true, &stays, &blocks, horizon_end);
        if st.is_assignable() {
            continue;
        }
        if let Some(cause) = open_hold_cause(&stays, &blocks, horizon_end) {
            stuck.push(StuckBed {
                bed_id: *bed_id,
                bed_label: bed_label.clone(),
                room_label: room_label.clone(),
                unit_id: *unit_id,
                unit_name: unit_name.clone(),
                state: st.token(),
                cause,
            });
        }
    }
    stuck.sort_by(|a, b| a.unit_name.cmp(&b.unit_name).then(a.bed_label.cmp(&b.bed_label)));

    Ok(Json(ForecastResponse {
        timezone: tz.name().to_string(),
        at_hour: hour,
        horizon_start,
        horizon_end,
        days: out_days,
        stuck,
    }))
}
