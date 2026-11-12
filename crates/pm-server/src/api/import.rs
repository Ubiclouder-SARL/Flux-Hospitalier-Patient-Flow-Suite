//! CSV import for the reference registries, plus patients.
//!
//! Deliberately narrower than export. What is here is the list an admin
//! builds once by hand and would rather type into a spreadsheet than click
//! through forty times. What is not here is anything operational: a CSV
//! that can lay a verrou on a bed, book a provider past their closing
//! hour, or order four hundred trays is a CSV that can stop a ward, and
//! those stay behind screens that show what a row will do before it lands.
//!
//! Two rules carry most of the design.
//!
//! **Dry run unless told otherwise.** The point is not that writing is
//! dangerous but that a bad row found on line 400 of a 500-line file is
//! found too late to fix cheaply. The report names every rejected line and
//! why.
//!
//! **All or nothing.** A file with any bad row writes nothing at all, even
//! with `dry_run=false`. Half a registry is worse than none: a hospital
//! with fourteen block reasons where the fifteenth was skipped has to
//! remember which one it is missing, and will not. The dry run exists so
//! the errors are all found in one pass; by the time the file is written
//! it should be clean, and if it is not, the answer is to fix it and
//! re-run rather than to land a partial vocabulary.

use std::collections::HashMap;

use axum::{
    body::Bytes,
    extract::{Path, Query, State},
    routing::post,
    Json, Router,
};
use chrono::NaiveDate;
use serde::Serialize;
use sqlx::{PgPool, Row as _};
use uuid::Uuid;

use crate::api::export::{is_valid_code, norm_code, parse_csv, records, Record};
use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::AppState;
use pm_core::mobility::Mobility;
use pm_core::rules::Role;

/// A file big enough to be a mistake. Registries are dozens of rows; the
/// morning a hospital migrates its patients is thousands, and those still
/// fit well inside this.
const MAX_BODY: usize = 8 * 1024 * 1024;

pub fn routes() -> Router<AppState> {
    Router::new().route("/import/{dataset}", post(run))
}

/// The datasets that can be imported, and the only ones.
///
/// Named rather than left implicit in the dispatch match below, because the
/// export registry has to say which of its datasets can be put back in. A
/// list that lives in two places is a list that drifts, and the drift shows
/// up as a button that 400s.
pub const IMPORTABLE: &[&str] = &[
    "block_reasons",
    "room_types",
    "specialties",
    "providers",
    "service_catalog",
    "patients",
];

#[derive(serde::Deserialize)]
struct ImportQuery {
    /// The default is the safe one, so a forgotten parameter cannot write.
    #[serde(default = "always_true")]
    dry_run: bool,
}

fn always_true() -> bool {
    true
}

#[derive(Serialize)]
struct RowReport {
    line: usize,
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    action: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<Uuid>,
    errors: Vec<String>,
}

#[derive(Serialize)]
struct Report {
    dataset: String,
    dry_run: bool,
    /// False when nothing was written — either because this was a dry run,
    /// or because the file had errors and refused to apply.
    applied: bool,
    total: usize,
    created: usize,
    updated: usize,
    rejected: usize,
    rows: Vec<RowReport>,
}

/// A row that passed validation, in the shape the write side needs.
///
/// Validation and writing are separated because nothing may be written
/// until every row has been checked. The alternative — validate and insert
/// row by row — is what turns one typo into a registry that is quietly
/// incomplete.
enum Change {
    BlockReason {
        id: Uuid,
        code: String,
        color: Option<String>,
        sort: Option<i32>,
        active: bool,
        label: Option<String>,
    },
    RoomType {
        id: Uuid,
        code: String,
        min_beds: Option<i32>,
        max_beds: Option<i32>,
        grade_delta: Option<i32>,
        color: Option<String>,
        sort: Option<i32>,
        active: bool,
        label: Option<String>,
    },
    Specialty {
        id: Uuid,
        code: String,
        color: Option<String>,
        sort: Option<i32>,
        active: bool,
        label: Option<String>,
    },
    Provider {
        id: Uuid,
        name: String,
        kind: String,
        contact: Option<String>,
        active: bool,
    },
    ServiceItem {
        id: Uuid,
        code: String,
        label: String,
        category: String,
        provider_kind: String,
        provider_id: Option<Uuid>,
        duration_min: Option<i32>,
        active: bool,
    },
    Patient {
        id: Uuid,
        reference: String,
        first_name: String,
        last_name: String,
        sex: Option<String>,
        birth: Option<NaiveDate>,
        mobility: Option<String>,
        specialty_id: Option<Uuid>,
        phone: Option<String>,
        notes: Option<String>,
        active: bool,
    },
}

struct Planned {
    change: Change,
    action: &'static str,
}

/// What already exists, loaded once.
///
/// Loaded up front rather than queried per row: a five-hundred-line patient
/// file would otherwise spend a thousand round trips checking references
/// that could have been read in two queries.
struct Existing {
    reasons: HashMap<String, Uuid>,
    room_types: HashMap<String, Uuid>,
    specialties: HashMap<String, Uuid>,
    /// lower(name) -> (id, kind)
    providers: HashMap<String, (Uuid, String)>,
    items: HashMap<String, Uuid>,
    patients: HashMap<String, Uuid>,
    /// external_ref -> current (sex, birth_date) for every patient with a
    /// live stay.
    ///
    /// The current values are carried because the rule is "you cannot
    /// *change* these while the patient is in a bed", not "you cannot
    /// mention them". Refusing a merely-present column would reject a
    /// re-import of the server's own export, which is the single most
    /// likely thing anyone does with these files.
    occupied: HashMap<String, (String, NaiveDate)>,
}

async fn load_existing(pool: &PgPool) -> ApiResult<Existing> {
    let mut e = Existing {
        reasons: HashMap::new(),
        room_types: HashMap::new(),
        specialties: HashMap::new(),
        providers: HashMap::new(),
        items: HashMap::new(),
        patients: HashMap::new(),
        occupied: HashMap::new(),
    };

    for r in sqlx::query("SELECT code, id FROM block_reasons")
        .fetch_all(pool)
        .await?
    {
        e.reasons.insert(r.get::<String, _>(0), r.get::<Uuid, _>(1));
    }
    for r in sqlx::query("SELECT code, id FROM room_types")
        .fetch_all(pool)
        .await?
    {
        e.room_types
            .insert(r.get::<String, _>(0), r.get::<Uuid, _>(1));
    }
    for r in sqlx::query("SELECT code, id FROM specialties")
        .fetch_all(pool)
        .await?
    {
        e.specialties
            .insert(r.get::<String, _>(0), r.get::<Uuid, _>(1));
    }
    for r in sqlx::query("SELECT lower(name), id, kind FROM service_providers")
        .fetch_all(pool)
        .await?
    {
        e.providers.insert(
            r.get::<String, _>(0),
            (r.get::<Uuid, _>(1), r.get::<String, _>(2)),
        );
    }
    for r in sqlx::query("SELECT code, id FROM service_items")
        .fetch_all(pool)
        .await?
    {
        e.items.insert(r.get::<String, _>(0), r.get::<Uuid, _>(1));
    }
    for r in sqlx::query("SELECT external_ref, id FROM patients")
        .fetch_all(pool)
        .await?
    {
        e.patients
            .insert(r.get::<String, _>(0), r.get::<Uuid, _>(1));
    }
    for r in sqlx::query(
        "SELECT DISTINCT ON (p.external_ref) p.external_ref, p.sex, p.birth_date \
           FROM patients p JOIN stays s ON s.patient_id = p.id \
          WHERE s.status = 'active' \
          ORDER BY p.external_ref, s.planned_start DESC",
    )
    .fetch_all(pool)
    .await?
    {
        e.occupied.insert(
            r.get::<String, _>(0),
            (r.get::<String, _>(1), r.get::<NaiveDate, _>(2)),
        );
    }
    Ok(e)
}

async fn run(
    State(state): State<AppState>,
    user: AuthUser,
    Path(dataset): Path<String>,
    Query(q): Query<ImportQuery>,
    body: Bytes,
) -> ApiResult<Json<Report>> {
    user.require(Role::Admin)?;

    ApiError::ensure(
        !body.is_empty(),
        ApiError::BadRequest,
        "the request body is empty — post the CSV file itself",
    )?;
    ApiError::ensure(
        body.len() <= MAX_BODY,
        ApiError::BadRequest,
        "that file is larger than 8 MB, which is not a registry",
    )?;

    let text = String::from_utf8(body.to_vec()).map_err(|_| {
        ApiError::BadRequest(
            "the file is not valid UTF-8. Excel's \"CSV (Macintosh)\" or a Windows-1252 save \
             will do this — use \"CSV UTF-8 (separateur points-virgules)\"."
                .into(),
        )
    })?;

    let rows = records(parse_csv(&text))?;
    let known = load_existing(&state.pool).await?;

    // Reject a code that appears twice in the same file. Without this the
    // second row silently overwrites the first and the report says both
    // succeeded.
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut planned: Vec<(usize, Result<Planned, Vec<String>>)> = Vec::new();

    for rec in &rows {
        let key = row_key(&dataset, rec);
        if let Some(key) = &key {
            if let Some(first) = seen.insert(key.clone(), rec.line) {
                planned.push((
                    rec.line,
                    Err(vec![format!(
                        "`{key}` already appears on line {first} — one file cannot define the \
                         same entry twice"
                    )]),
                ));
                continue;
            }
        }

        let v = match dataset.as_str() {
            "block_reasons" => plan_reason(rec, &known),
            "room_types" => plan_room_type(rec, &known),
            "specialties" => plan_specialty(rec, &known),
            "providers" => plan_provider(rec, &known),
            "service_catalog" => plan_item(rec, &known),
            "patients" => plan_patient(rec, &known),
            other => {
                return Err(ApiError::BadRequest(format!(
                    "cannot import `{other}` — try {}",
                    IMPORTABLE.join(", ")
                )))
            }
        };
        planned.push((rec.line, v));
    }

    let rejected = planned.iter().filter(|(_, p)| p.is_err()).count();
    let mut report = Report {
        dataset: dataset.clone(),
        dry_run: q.dry_run,
        applied: false,
        total: planned.len(),
        created: 0,
        updated: 0,
        rejected,
        rows: Vec::new(),
    };

    if !q.dry_run && rejected > 0 {
        for (line, p) in &planned {
            report.rows.push(match p {
                Ok(_) => RowReport {
                    line: *line,
                    ok: true,
                    action: None,
                    id: None,
                    errors: vec![format!(
                        "not written: {rejected} other row(s) in this file are invalid, and a \
                         registry is not applied in parts"
                    )],
                },
                Err(errors) => RowReport {
                    line: *line,
                    ok: false,
                    action: None,
                    id: None,
                    errors: errors.clone(),
                },
            });
        }
        return Ok(Json(report));
    }

    // The real ids, in the order the valid rows were written. A dry run has
    // none, and reporting a minted uuid as though it were a record would be
    // worse than saying nothing: the UI would follow it to a 404.
    let mut written: Vec<Uuid> = Vec::new();
    if !q.dry_run {
        let mut tx = state.pool.begin().await?;
        for (_, p) in &planned {
            if let Ok(plan) = p {
                written.push(apply(&mut tx, &plan.change).await?);
            }
        }
        tx.commit().await?;
        report.applied = true;
    }

    let mut written = written.into_iter();
    for (line, p) in planned {
        match p {
            Ok(plan) => {
                match plan.action {
                    "created" => report.created += 1,
                    _ => report.updated += 1,
                }
                report.rows.push(RowReport {
                    line,
                    ok: true,
                    action: Some(plan.action),
                    id: written.next(),
                    errors: vec![],
                });
            }
            Err(errors) => report.rows.push(RowReport {
                line,
                ok: false,
                action: None,
                id: None,
                errors,
            }),
        }
    }

    Ok(Json(report))
}

fn row_key(dataset: &str, rec: &Record) -> Option<String> {
    match dataset {
        "providers" => rec.opt("name").map(|n| n.to_lowercase()),
        "patients" => rec.opt("reference"),
        _ => rec.opt("code").map(|c| norm_code(&c)),
    }
}

// ---------------------------------------------------------------------------
// Per-dataset validation
// ---------------------------------------------------------------------------

fn plan_reason(rec: &Record, known: &Existing) -> Result<Planned, Vec<String>> {
    let mut errors = vec![];
    let code = require_code(rec, "code", &mut errors);
    let color = rec.opt("color");
    if let Some(c) = &color {
        check_hex(c, "color", &mut errors);
    }
    let sort = rec.int("sort_order", &mut errors).map(|n| n as i32);
    if !errors.is_empty() {
        return Err(errors);
    }
    let code = code.unwrap();
    let action = if known.reasons.contains_key(&code) {
        "updated"
    } else {
        "created"
    };
    Ok(Planned {
        action,
        change: Change::BlockReason {
            id: Uuid::now_v7(),
            code,
            color,
            sort,
            active: flag(rec, "active"),
            label: rec.opt("label_fr"),
        },
    })
}

fn plan_room_type(rec: &Record, known: &Existing) -> Result<Planned, Vec<String>> {
    let mut errors = vec![];
    let code = require_code(rec, "code", &mut errors);
    let min = rec.int("min_beds", &mut errors).map(|n| n as i32);
    let max = rec.int("max_beds", &mut errors).map(|n| n as i32);
    let delta = rec.int("grade_delta", &mut errors).map(|n| n as i32);
    let color = rec.opt("color");
    if let Some(c) = &color {
        check_hex(c, "color", &mut errors);
    }
    let sort = rec.int("sort_order", &mut errors).map(|n| n as i32);

    // The CHECK on the table would reject this too, but as a 500-shaped
    // database error at the end of the batch rather than a named line.
    if let (Some(a), Some(b)) = (min, max) {
        if a < 1 {
            errors.push("`min_beds` must be at least 1".into());
        }
        if b < a {
            errors.push(format!("`max_beds` ({b}) cannot be below `min_beds` ({a})"));
        }
        if b > 24 {
            errors.push("`max_beds` above 24 is not a room".into());
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    let code = code.unwrap();
    let action = if known.room_types.contains_key(&code) {
        "updated"
    } else {
        "created"
    };
    Ok(Planned {
        action,
        change: Change::RoomType {
            id: Uuid::now_v7(),
            code,
            min_beds: min,
            max_beds: max,
            grade_delta: delta,
            color,
            sort,
            active: flag(rec, "active"),
            label: rec.opt("label_fr"),
        },
    })
}

fn plan_specialty(rec: &Record, known: &Existing) -> Result<Planned, Vec<String>> {
    let mut errors = vec![];
    let code = require_code(rec, "code", &mut errors);
    let color = rec.opt("color");
    if let Some(c) = &color {
        check_hex(c, "color", &mut errors);
    }
    let sort = rec.int("sort_order", &mut errors).map(|n| n as i32);
    if !errors.is_empty() {
        return Err(errors);
    }
    let code = code.unwrap();
    let action = if known.specialties.contains_key(&code) {
        "updated"
    } else {
        "created"
    };
    Ok(Planned {
        action,
        change: Change::Specialty {
            id: Uuid::now_v7(),
            code,
            color,
            sort,
            active: flag(rec, "active"),
            label: rec.opt("name_fr"),
        },
    })
}

fn plan_provider(rec: &Record, known: &Existing) -> Result<Planned, Vec<String>> {
    let mut errors = vec![];
    let name = rec.need("name", &mut errors);
    let kind = match rec
        .opt("kind")
        .unwrap_or_else(|| "external".into())
        .as_str()
    {
        "internal" | "interne" => "internal",
        "external" | "externe" => "external",
        other => {
            errors.push(format!(
                "`kind` must be `internal` or `external`, got `{other}`"
            ));
            "external"
        }
    };
    if !errors.is_empty() {
        return Err(errors);
    }
    let action = if known.providers.contains_key(&name.to_lowercase()) {
        "updated"
    } else {
        "created"
    };
    Ok(Planned {
        action,
        change: Change::Provider {
            id: Uuid::now_v7(),
            name,
            kind: kind.to_string(),
            contact: rec.opt("contact"),
            active: flag(rec, "active"),
        },
    })
}

fn plan_item(rec: &Record, known: &Existing) -> Result<Planned, Vec<String>> {
    let mut errors = vec![];
    let code = require_code(rec, "code", &mut errors);
    let label = rec.need("label", &mut errors);
    let category = match rec
        .opt("category")
        .unwrap_or_else(|| "grooming".into())
        .as_str()
    {
        "grooming" => "grooming",
        "wellness" => "wellness",
        "rental" => "rental",
        "other" => "other",
        other => {
            errors.push(format!(
                "`category` must be grooming, wellness, rental or other, got `{other}`"
            ));
            "other"
        }
    };
    let duration = rec.int("duration_min", &mut errors).map(|n| n as i32);
    if let Some(d) = duration {
        if d <= 0 || d > 480 {
            errors.push("`duration_min` should be between 1 and 480".into());
        }
    }

    // The export writes the provider's *name* here. A file may also say
    // `internal` or `external` outright, which means a catalogue line with
    // no named provider and therefore no weekly window to respect.
    let mut provider_id = None;
    let mut provider_kind = "internal".to_string();
    match rec.opt("provider") {
        None => {}
        Some(v) => {
            let lower = v.to_lowercase();
            if lower == "internal" || lower == "interne" {
                provider_kind = "internal".into();
            } else if lower == "external" || lower == "externe" {
                provider_kind = "external".into();
            } else if let Some((id, kind)) = known.providers.get(&lower) {
                provider_id = Some(*id);
                provider_kind = kind.clone();
            } else {
                errors.push(format!(
                    "no provider named `{v}`. Import the providers first, or write `internal`."
                ));
            }
        }
    }

    if !errors.is_empty() {
        return Err(errors);
    }
    let code = code.unwrap();
    let action = if known.items.contains_key(&code) {
        "updated"
    } else {
        "created"
    };
    Ok(Planned {
        action,
        change: Change::ServiceItem {
            id: Uuid::now_v7(),
            code,
            label,
            category: category.to_string(),
            provider_kind,
            provider_id,
            duration_min: duration,
            active: flag(rec, "active"),
        },
    })
}

fn plan_patient(rec: &Record, known: &Existing) -> Result<Planned, Vec<String>> {
    let mut errors = vec![];
    let reference = rec.need("reference", &mut errors);
    let first_name = rec.need("first_name", &mut errors);
    let last_name = rec.need("last_name", &mut errors);

    let is_new = !known.patients.contains_key(&reference);

    // `sex` and `birth_date` are required when the row is creating a
    // patient and optional when it is updating one, because on an update an
    // omitted column means "leave it alone", the same rule that keeps a
    // missing `color` from repainting a registry entry.
    let sex = match rec.opt("sex") {
        None => {
            if is_new {
                errors.push("`sex` is required for a new patient".into());
            }
            None
        }
        Some(raw) => match norm_sex(&raw) {
            Some(s) => Some(s.to_string()),
            None => {
                errors.push(
                    "`sex` must be female, male or other (f/m/o and femme/homme are accepted)"
                        .into(),
                );
                None
            }
        },
    };

    let birth = match rec.opt("birth_date") {
        None => {
            if is_new {
                errors.push("`birth_date` is required for a new patient".into());
            }
            None
        }
        Some(raw) => match parse_date(&raw) {
            Some(d) => {
                if d > chrono::Utc::now().date_naive() {
                    errors.push(format!("`birth_date` {d} is in the future"));
                }
                Some(d)
            }
            None => {
                errors.push(format!(
                    "`birth_date` `{raw}` is not a date — use YYYY-MM-DD or JJ/MM/AAAA"
                ));
                None
            }
        },
    };

    let mobility = match rec.opt("mobility_level") {
        Some(raw) => match Mobility::parse(&raw) {
            Some(m) => Some(m.as_str().to_string()),
            None => {
                errors.push(format!(
                    "`mobility_level` must be autonomous, walking_aid, wheelchair, stretcher or \
                     bed_transfer, got `{raw}`"
                ));
                None
            }
        },
        None => None,
    };

    let specialty_id = match rec.opt("specialty") {
        Some(code) => {
            let code = norm_code(&code);
            match known.specialties.get(&code) {
                Some(id) => Some(*id),
                None => {
                    errors.push(format!("no specialty with code `{code}`"));
                    None
                }
            }
        }
        None => None,
    };

    // The bed a patient occupies was chosen under the sex and the age they
    // had when they were placed. Changing either underneath a live stay can
    // put them in a room the rules would no longer have admitted them to —
    // a male patient corrected into a female-only room is not a corner
    // case, it is the ordinary consequence.
    //
    // What is refused is a *different* value, not a mentioned one. The
    // distinction decides whether the server's own export can be fed back
    // through the import without every occupied patient failing, which is
    // the most common thing a file like this does.
    if let Some((now_sex, now_birth)) = known.occupied.get(&reference) {
        if let Some(s) = &sex {
            if s != now_sex {
                errors.push(format!(
                    "`{reference}` is in a bed: `sex` cannot change from `{now_sex}` to `{s}` \
                     while a stay is in progress. The room was assigned under the old value. \
                     Discharge first."
                ));
            }
        }
        if let Some(b) = &birth {
            if b != now_birth {
                errors.push(format!(
                    "`{reference}` is in a bed: `birth_date` cannot change from `{now_birth}` to \
                     `{b}` while a stay is in progress. The age band was chosen under the old \
                     value. Discharge first."
                ));
            }
        }
    }

    if !errors.is_empty() {
        return Err(errors);
    }

    let action = if is_new { "created" } else { "updated" };
    Ok(Planned {
        action,
        change: Change::Patient {
            id: Uuid::now_v7(),
            reference,
            first_name,
            last_name,
            sex,
            birth,
            mobility,
            specialty_id,
            phone: rec.opt("phone"),
            notes: rec.opt("notes"),
            active: flag(rec, "active"),
        },
    })
}

// ---------------------------------------------------------------------------
// Writing
// ---------------------------------------------------------------------------
//
// Every statement is an upsert, and every column the row did not supply
// keeps the value already in the table rather than taking the column
// default. Without that, importing a file with no `color` column would
// repaint every specialty teal, and a file with no `mobility_level` would
// make every patient walk unaided. The export→edit→import loop is the
// main way these files get made, and it must not lose what it did not show.
//
// Each statement ends in `RETURNING id` and the caller uses *that* id, not
// the one minted during validation. The distinction is not pedantry: the
// minted id is only ever consumed by the INSERT branch. On an update it is
// a uuid that exists nowhere, so the translation row that follows it fails
// its foreign key — and a report that echoed the minted id would hand the
// UI a link to a record that was never created.

async fn apply(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, c: &Change) -> ApiResult<Uuid> {
    match c {
        Change::BlockReason {
            id,
            code,
            color,
            sort,
            active,
            label,
        } => {
            let row = sqlx::query(
                "INSERT INTO block_reasons (id, code, color, sort_order, is_active) \
                 VALUES ($1, $2, COALESCE($3, '#b45309'), COALESCE($4, 0), $5) \
                 ON CONFLICT (code) DO UPDATE SET \
                     color = COALESCE($3, block_reasons.color), \
                     sort_order = COALESCE($4, block_reasons.sort_order), \
                     is_active = EXCLUDED.is_active \
                 RETURNING id",
            )
            .bind(id)
            .bind(code)
            .bind(color)
            .bind(sort)
            .bind(active)
            .fetch_one(&mut **tx)
            .await?;
            let real = row.get::<Uuid, _>("id");
            if let Some(label) = label {
                sqlx::query(
                    "INSERT INTO block_reason_translations (reason_id, locale, label) \
                     VALUES ($1, 'fr', $2) \
                     ON CONFLICT (reason_id, locale) DO UPDATE SET label = EXCLUDED.label",
                )
                .bind(real)
                .bind(label)
                .execute(&mut **tx)
                .await?;
            }
            Ok(real)
        }
        Change::RoomType {
            id,
            code,
            min_beds,
            max_beds,
            grade_delta,
            color,
            sort,
            active,
            label,
        } => {
            let row = sqlx::query(
                "INSERT INTO room_types (id, code, min_beds, max_beds, grade_delta, color, \
                                        sort_order, is_active) \
                 VALUES ($1, $2, COALESCE($3, 1), COALESCE($4, COALESCE($3, 1)), \
                         COALESCE($5, 0), COALESCE($6, '#0f766e'), COALESCE($7, 0), $8) \
                 ON CONFLICT (code) DO UPDATE SET \
                     min_beds = COALESCE($3, room_types.min_beds), \
                     max_beds = COALESCE($4, room_types.max_beds), \
                     grade_delta = COALESCE($5, room_types.grade_delta), \
                     color = COALESCE($6, room_types.color), \
                     sort_order = COALESCE($7, room_types.sort_order), \
                     is_active = EXCLUDED.is_active \
                 RETURNING id",
            )
            .bind(id)
            .bind(code)
            .bind(min_beds)
            .bind(max_beds)
            .bind(grade_delta)
            .bind(color)
            .bind(sort)
            .bind(active)
            .fetch_one(&mut **tx)
            .await?;
            let real = row.get::<Uuid, _>("id");
            if let Some(label) = label {
                sqlx::query(
                    "INSERT INTO room_type_translations (type_id, locale, label) \
                     VALUES ($1, 'fr', $2) \
                     ON CONFLICT (type_id, locale) DO UPDATE SET label = EXCLUDED.label",
                )
                .bind(real)
                .bind(label)
                .execute(&mut **tx)
                .await?;
            }
            Ok(real)
        }
        Change::Specialty {
            id,
            code,
            color,
            sort,
            active,
            label,
        } => {
            let row = sqlx::query(
                "INSERT INTO specialties (id, code, color, sort_order, is_active) \
                 VALUES ($1, $2, COALESCE($3, '#0f766e'), COALESCE($4, 0), $5) \
                 ON CONFLICT (code) DO UPDATE SET \
                     color = COALESCE($3, specialties.color), \
                     sort_order = COALESCE($4, specialties.sort_order), \
                     is_active = EXCLUDED.is_active \
                 RETURNING id",
            )
            .bind(id)
            .bind(code)
            .bind(color)
            .bind(sort)
            .bind(active)
            .fetch_one(&mut **tx)
            .await?;
            let real = row.get::<Uuid, _>("id");
            if let Some(label) = label {
                sqlx::query(
                    "INSERT INTO specialty_translations (specialty_id, locale, name) \
                     VALUES ($1, 'fr', $2) \
                     ON CONFLICT (specialty_id, locale) DO UPDATE SET name = EXCLUDED.name",
                )
                .bind(real)
                .bind(label)
                .execute(&mut **tx)
                .await?;
            }
            Ok(real)
        }
        Change::Provider {
            id,
            name,
            kind,
            contact,
            active,
        } => {
            let row = sqlx::query(
                "INSERT INTO service_providers (id, name, kind, contact, is_active) \
                 VALUES ($1, $2, $3, $4, $5) \
                 ON CONFLICT (lower(name)) DO UPDATE SET \
                     name = EXCLUDED.name, \
                     kind = EXCLUDED.kind, \
                     contact = COALESCE(EXCLUDED.contact, service_providers.contact), \
                     is_active = EXCLUDED.is_active \
                 RETURNING id",
            )
            .bind(id)
            .bind(name)
            .bind(kind)
            .bind(contact)
            .bind(active)
            .fetch_one(&mut **tx)
            .await?;
            Ok(row.get::<Uuid, _>("id"))
        }
        Change::ServiceItem {
            id,
            code,
            label,
            category,
            provider_kind,
            provider_id,
            duration_min,
            active,
        } => {
            let row = sqlx::query(
                "INSERT INTO service_items (id, code, label, category, provider, duration_min, \
                                         is_active, provider_id) \
                 VALUES ($1, $2, $3, $4, $5, COALESCE($6, 30), $7, $8) \
                 ON CONFLICT (code) DO UPDATE SET \
                     label = EXCLUDED.label, \
                     category = EXCLUDED.category, \
                     provider = EXCLUDED.provider, \
                     duration_min = COALESCE($6, service_items.duration_min), \
                     is_active = EXCLUDED.is_active, \
                     provider_id = COALESCE(EXCLUDED.provider_id, service_items.provider_id) \
                 RETURNING id",
            )
            .bind(id)
            .bind(code)
            .bind(label)
            .bind(category)
            .bind(provider_kind)
            .bind(duration_min)
            .bind(active)
            .bind(provider_id)
            .fetch_one(&mut **tx)
            .await?;
            Ok(row.get::<Uuid, _>("id"))
        }
        Change::Patient {
            id,
            reference,
            first_name,
            last_name,
            sex,
            birth,
            mobility,
            specialty_id,
            phone,
            notes,
            active,
        } => {
            let row = sqlx::query(
                "INSERT INTO patients (id, external_ref, first_name, last_name, sex, birth_date, \
                                      specialty_id, mobility_level, phone, notes, is_active) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, COALESCE($8, 'autonomous'), $9, $10, $11) \
                 ON CONFLICT (external_ref) DO UPDATE SET \
                     first_name = EXCLUDED.first_name, \
                     last_name = EXCLUDED.last_name, \
                     sex = COALESCE($5, patients.sex), \
                     birth_date = COALESCE($6, patients.birth_date), \
                     specialty_id = COALESCE(EXCLUDED.specialty_id, patients.specialty_id), \
                     mobility_level = COALESCE($8, patients.mobility_level), \
                     phone = COALESCE(EXCLUDED.phone, patients.phone), \
                     notes = COALESCE(EXCLUDED.notes, patients.notes), \
                     is_active = EXCLUDED.is_active, \
                     updated_at = now() \
                 RETURNING id",
            )
            .bind(id)
            .bind(reference)
            .bind(first_name)
            .bind(last_name)
            .bind(sex)
            .bind(birth)
            .bind(specialty_id)
            .bind(mobility)
            .bind(phone)
            .bind(notes)
            .bind(active)
            .fetch_one(&mut **tx)
            .await?;
            Ok(row.get::<Uuid, _>("id"))
        }
    }
}

// ---------------------------------------------------------------------------
// Small parsers
// ---------------------------------------------------------------------------

fn require_code(rec: &Record, field: &str, errors: &mut Vec<String>) -> Option<String> {
    let raw = rec.need(field, errors);
    if raw.is_empty() {
        return None;
    }
    let code = norm_code(&raw);
    if !is_valid_code(&code) {
        errors.push(format!(
            "`{field}` must be lowercase letters, digits and underscores, got `{raw}`"
        ));
        return None;
    }
    Some(code)
}

fn check_hex(v: &str, field: &str, errors: &mut Vec<String>) {
    let ok = v.starts_with('#') && v.len() == 7 && v[1..].chars().all(|c| c.is_ascii_hexdigit());
    if !ok {
        errors.push(format!(
            "`{field}` must be a hex colour like `#0f766e`, got `{v}`"
        ));
    }
}

/// `yes` / `true` / `1` / `oui` are true, `no` / `false` / `0` / `non`
/// are false, and an empty cell means active.
///
/// A blank `active` column defaults to active rather than inactive because
/// the common file is one that does not have the column at all, and an
/// import that retired every registry entry by omission would be a
/// spectacular way to empty a hospital's board.
fn flag(rec: &Record, field: &str) -> bool {
    match rec.opt(field) {
        None => true,
        Some(v) => {
            let v = v.to_lowercase();
            !matches!(
                v.as_str(),
                "no" | "false" | "0" | "non" | "inactive" | "retired"
            )
        }
    }
}

fn norm_sex(raw: &str) -> Option<&'static str> {
    match raw.trim().to_lowercase().as_str() {
        "f" | "female" | "femme" => Some("female"),
        "m" | "male" | "homme" => Some("male"),
        "o" | "other" | "autre" => Some("other"),
        _ => None,
    }
}

/// A French ward's spreadsheet will say `12/03/1954`, and a system export
/// will say `1954-03-12`. Both are accepted; the position of the
/// four-digit year makes them unambiguous against each other.
fn parse_date(raw: &str) -> Option<NaiveDate> {
    let s = raw.trim();
    for fmt in ["%Y-%m-%d", "%d/%m/%Y", "%d-%m-%Y", "%Y/%m/%d"] {
        if let Ok(d) = NaiveDate::parse_from_str(s, fmt) {
            return Some(d);
        }
    }
    None
}
