//! CSV export and import.
//!
//! Export is the one place where the read side has to be careful in a way
//! the screens are not. A screen shows a ward what that ward may see, one
//! screen at a time; a CSV is the same data taken out of the building,
//! sorted and forwarded. So every dataset passes through [`visible_units`]
//! before a row is rendered, and the one that should not leave the admin's
//! hands at all — user accounts — says so.
//!
//! Import is deliberately narrower. It covers the reference lists an admin
//! builds once by hand and would rather type into a spreadsheet than click
//! through forty times, plus patients for the morning a hospital migrates.
//! It does not cover operational rows: a CSV that can lay a verrou on a
//! bed, book a provider outside their hours, or order four hundred trays
//! is a CSV that can stop a ward, and those stay behind the screens that
//! show what a row will do before it lands.
//!
//! Every import is a **dry run unless told otherwise**. The point is not
//! that writing is dangerous but that a bad row discovered on line 400 of
//! a 500-line file is discovered too late to fix cheaply. The report names
//! every rejected line and why; the same call with `?dry_run=false` writes
//! what survived.

use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderValue},
    routing::get,
    Router,
};
use chrono::{Datelike, Timelike, Utc};
use sqlx::{PgPool, Row as _};
use uuid::Uuid;

use crate::api::board::visible_units;
use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::AppState;
use pm_core::rules::Role;

pub fn routes() -> Router<AppState> {
    Router::new().route("/export/{dataset}", get(export))
}

/// Datasets available for export, with the query that produces them.
///
/// Every column in every query here is text: `COALESCE(x, '')` for nullable
/// strings, `::text` for numbers, `to_char(...)` for timestamps. That is a
/// deliberate constraint, not a limitation. Reading typed rows into Rust
/// tuples meant one destructuring per dataset, and the tuples are not
/// iterators, and a nullable column read as `String` is a compile error
/// three files away from where it should have been caught. Text in, text
/// out means a dataset is a SQL string and nothing else, and [`collect`]
/// can be written once for all of them.
struct Dataset {
    headers: &'static [&'static str],
    sql: &'static str,
    /// Whether the query takes `$1` as a unit-scope array.
    scoped: bool,
    /// Admin only. A user list is the file that gets emailed to whoever is
    /// doing the audit.
    admin: bool,
}

fn dataset(name: &str) -> ApiResult<Dataset> {
    Ok(match name {
        "patients" => Dataset {
            headers: &[
                "reference", "first_name", "last_name", "sex", "birth_date", "mobility",
                "specialty", "phone", "notes", "active",
            ],
            sql: "SELECT p.external_ref, p.first_name, p.last_name, p.sex, \
                        COALESCE(p.birth_date::text, ''), p.mobility_level, \
                        COALESCE(s.code, ''), COALESCE(p.phone, ''), COALESCE(p.notes, ''), \
                        CASE WHEN p.is_active THEN 'yes' ELSE 'no' END \
                   FROM patients p \
                   LEFT JOIN specialties s ON s.id = p.specialty_id \
                  ORDER BY p.last_name, p.first_name",
            scoped: false,
            admin: false,
        },
        "beds" => Dataset {
            headers: &[
                "unit_code", "unit", "room", "room_type", "capacity", "bed", "grade",
                "active", "occupant",
            ],
            sql: "SELECT u.code, u.name, r.label, COALESCE(t.code, ''), r.capacity::text, \
                        b.label, \
                        (b.grade_adjust + b.grade_override + COALESCE(t.grade_delta, 0::smallint))::text, \
                        CASE WHEN b.is_active THEN 'yes' ELSE 'no' END, \
                        COALESCE(pt.first_name || ' ' || pt.last_name, '') \
                   FROM beds b \
                   JOIN rooms r ON r.id = b.room_id \
                   JOIN units u ON u.id = r.unit_id \
                   LEFT JOIN room_types t ON t.code = r.type_code \
                   LEFT JOIN stays s ON s.bed_id = b.id AND s.status = 'active' \
                   LEFT JOIN patients pt ON pt.id = s.patient_id \
                  WHERE ($1::uuid[] IS NULL OR u.id = ANY($1)) \
                  ORDER BY u.code, r.label, b.label",
            scoped: true,
            admin: false,
        },
        "stays" => Dataset {
            headers: &[
                "reference", "patient", "unit_code", "room", "bed", "status",
                "planned_start", "planned_end", "companion", "actual_start",
            ],
            sql: "SELECT p.external_ref, p.first_name || ' ' || p.last_name, u.code, \
                        COALESCE(r.label, ''), COALESCE(b.label, ''), s.status, \
                        COALESCE(to_char(s.planned_start, 'YYYY-MM-DD HH24:MI'), ''), \
                        COALESCE(to_char(s.planned_end, 'YYYY-MM-DD HH24:MI'), ''), \
                        COALESCE(s.companion_relation, ''), \
                        COALESCE(to_char(s.actual_start, 'YYYY-MM-DD HH24:MI'), '') \
                   FROM stays s \
                   JOIN patients p ON p.id = s.patient_id \
                   JOIN units u ON u.id = s.unit_id \
                   LEFT JOIN rooms r ON r.id = s.room_id \
                   LEFT JOIN beds b ON b.id = s.bed_id \
                  WHERE ($1::uuid[] IS NULL OR s.unit_id = ANY($1)) \
                  ORDER BY s.planned_start DESC",
            scoped: true,
            admin: false,
        },
        "work_orders" => Dataset {
            headers: &[
                "title", "kind", "priority", "status", "asset", "unit_code", "bed",
                "due", "closed", "created",
            ],
            sql: "SELECT w.title, w.kind, w.priority, w.status, \
                        COALESCE(a.label, w.target_label, ''), COALESCE(u.code, ''), \
                        COALESCE(b.label, ''), \
                        COALESCE(to_char(w.due_at, 'YYYY-MM-DD HH24:MI'), ''), \
                        COALESCE(to_char(w.closed_at, 'YYYY-MM-DD HH24:MI'), ''), \
                        COALESCE(to_char(w.created_at, 'YYYY-MM-DD HH24:MI'), '') \
                   FROM work_orders w \
                   LEFT JOIN assets a ON a.id = w.asset_id \
                   LEFT JOIN units u ON u.id = w.unit_id \
                   LEFT JOIN beds b ON b.id = w.bed_id \
                  WHERE ($1::uuid[] IS NULL OR w.unit_id IS NULL OR w.unit_id = ANY($1)) \
              ORDER BY w.created_at DESC",
            scoped: true,
            admin: false,
        },
        "turnovers" => Dataset {
            headers: &[
                "unit_code", "room", "bed", "kind", "state", "started", "cleaned",
                "released", "note",
            ],
            sql: "SELECT u.code, r.label, COALESCE(b.label, ''), t.kind, t.state, \
                        COALESCE(to_char(t.started_at, 'YYYY-MM-DD HH24:MI'), ''), \
                        COALESCE(to_char(t.cleaned_at, 'YYYY-MM-DD HH24:MI'), ''), \
                        COALESCE(to_char(t.released_at, 'YYYY-MM-DD HH24:MI'), ''), \
                        COALESCE(t.note, '') \
                   FROM hk_turnovers t \
                   JOIN rooms r ON r.id = t.room_id \
                   JOIN units u ON u.id = r.unit_id \
                   LEFT JOIN beds b ON b.id = t.bed_id \
                  WHERE ($1::uuid[] IS NULL OR u.id = ANY($1)) \
                  ORDER BY t.created_at DESC",
            scoped: true,
            admin: false,
        },
        "meal_orders" => Dataset {
            headers: &[
                "date", "meal", "reference", "patient", "unit_code", "option", "status",
                "companion", "note",
            ],
            sql: "SELECT to_char(o.order_date, 'YYYY-MM-DD'), o.meal, p.external_ref, \
                        p.first_name || ' ' || p.last_name, u.code, \
                        COALESCE(o.option_code, ''), o.status, \
                        CASE WHEN o.companion THEN 'yes' ELSE 'no' END, COALESCE(o.note, '') \
                   FROM meal_orders o \
                   JOIN patients p ON p.id = o.patient_id \
                   JOIN units u ON u.id = o.unit_id \
                  WHERE ($1::uuid[] IS NULL OR o.unit_id = ANY($1)) \
                  ORDER BY o.order_date DESC, u.code",
            scoped: true,
            admin: false,
        },
        "transports" => Dataset {
            headers: &[
                "scheduled", "kind", "reference", "patient", "from_unit", "to_unit",
                "destination", "status", "vehicle", "wheelchair",
            ],
            sql: "SELECT to_char(t.scheduled_at, 'YYYY-MM-DD HH24:MI'), t.kind, \
                        p.external_ref, p.first_name || ' ' || p.last_name, \
                        COALESCE(fu.code, ''), COALESCE(tu.code, ''), \
                        COALESCE(t.destination, ''), t.status, COALESCE(v.label, ''), \
                        CASE WHEN t.needs_wheelchair THEN 'yes' ELSE 'no' END \
                   FROM transport_requests t \
                   JOIN patients p ON p.id = t.patient_id \
                   LEFT JOIN units fu ON fu.id = t.from_unit_id \
                   LEFT JOIN units tu ON tu.id = t.to_unit_id \
                   LEFT JOIN vehicles v ON v.id = t.vehicle_id \
                  WHERE ($1::uuid[] IS NULL OR t.from_unit_id = ANY($1) OR t.to_unit_id = ANY($1)) \
                  ORDER BY t.scheduled_at DESC",
            scoped: true,
            admin: false,
        },
        "bookings" => Dataset {
            headers: &[
                "scheduled", "service", "provider", "reference", "patient", "unit_code",
                "status", "bed", "note",
            ],
            sql: "SELECT to_char(k.scheduled_at, 'YYYY-MM-DD HH24:MI'), i.label, \
                        COALESCE(pr.name, ''), p.external_ref, \
                        p.first_name || ' ' || p.last_name, u.code, k.status, \
                        COALESCE(b.label, ''), COALESCE(k.note, '') \
                   FROM service_bookings k \
                   JOIN service_items i ON i.id = k.item_id \
                   JOIN patients p ON p.id = k.patient_id \
                   JOIN units u ON u.id = k.unit_id \
                   LEFT JOIN service_providers pr ON pr.id = i.provider_id \
                   LEFT JOIN beds b ON b.id = k.bed_id \
                  WHERE ($1::uuid[] IS NULL OR k.unit_id = ANY($1)) \
                  ORDER BY k.scheduled_at DESC",
            scoped: true,
            admin: false,
        },
        "visits" => Dataset {
            headers: &[
                "reference", "patient", "visitor", "relation", "party_size", "badge",
                "scheduled", "arrived", "departed", "status",
            ],
            sql: "SELECT p.external_ref, p.first_name || ' ' || p.last_name, v.visitor_name, \
                        COALESCE(v.visitor_relation, ''), v.party_size::text, \
                        COALESCE(v.badge_code, ''), \
                        COALESCE(to_char(v.scheduled_at, 'YYYY-MM-DD HH24:MI'), ''), \
                        COALESCE(to_char(v.arrived_at, 'YYYY-MM-DD HH24:MI'), ''), \
                        COALESCE(to_char(v.departed_at, 'YYYY-MM-DD HH24:MI'), ''), \
                        v.status \
                   FROM visits v \
                   JOIN patients p ON p.id = v.patient_id \
                  WHERE ($1::uuid[] IS NULL OR v.unit_id IS NULL OR v.unit_id = ANY($1)) \
                  ORDER BY v.created_at DESC",
            scoped: true,
            admin: false,
        },
        "block_reasons" => Dataset {
            headers: &[
                "code", "label_fr", "color", "sort_order", "blocks_using", "active",
            ],
            sql: "SELECT br.code, COALESCE(tr.label, br.code), br.color, \
                        br.sort_order::text, \
                        (SELECT count(*) FROM bed_blocks bb WHERE bb.reason_code = br.code)::text, \
                        CASE WHEN br.is_active THEN 'yes' ELSE 'no' END \
                   FROM block_reasons br \
                   LEFT JOIN block_reason_translations tr \
                          ON tr.reason_id = br.id AND tr.locale = 'fr' \
                  ORDER BY br.sort_order, br.code",
            scoped: false,
            admin: false,
        },
        "room_types" => Dataset {
            headers: &[
                "code", "label_fr", "min_beds", "max_beds", "grade_delta", "color",
                "sort_order", "rooms_using", "active",
            ],
            sql: "SELECT t.code, COALESCE(tr.label, t.code), t.min_beds::text, \
                        t.max_beds::text, t.grade_delta::text, t.color, t.sort_order::text, \
                        (SELECT count(*) FROM rooms r WHERE r.type_code = t.code)::text, \
                        CASE WHEN t.is_active THEN 'yes' ELSE 'no' END \
                   FROM room_types t \
                   LEFT JOIN room_type_translations tr \
                          ON tr.type_id = t.id AND tr.locale = 'fr' \
                  ORDER BY t.sort_order, t.code",
            scoped: false,
            admin: false,
        },
        "specialties" => Dataset {
            headers: &["code", "name_fr", "color", "sort_order", "active"],
            sql: "SELECT s.code, COALESCE(tr.name, s.code), s.color, s.sort_order::text, \
                        CASE WHEN s.is_active THEN 'yes' ELSE 'no' END \
                   FROM specialties s \
                   LEFT JOIN specialty_translations tr \
                          ON tr.specialty_id = s.id AND tr.locale = 'fr' \
                  ORDER BY s.sort_order, s.code",
            scoped: false,
            admin: false,
        },
        "providers" => Dataset {
            headers: &["name", "kind", "contact", "active", "hours"],
            // `starts`/`ends` are stored as text ("09:00"), not as a Postgres
            // `time`, so there is nothing to format — and asking for
            // `to_char(text, …)` is a 500 rather than a typo.
            sql: "SELECT p.name, p.kind, COALESCE(p.contact, ''), \
                        CASE WHEN p.is_active THEN 'yes' ELSE 'no' END, \
                        COALESCE(( \
                            SELECT string_agg( \
                                d.day::text || ':' || d.starts || '-' || d.ends \
                                    || '/' || d.cap::text, \
                                ' | ' ORDER BY d.day) \
                              FROM ( \
                                SELECT h.day_of_week AS day, h.starts, h.ends, \
                                       h.max_appts AS cap \
                                  FROM provider_hours h WHERE h.provider_id = p.id \
                              ) d \
                        ), '') \
                   FROM service_providers p ORDER BY p.name",
            scoped: false,
            admin: false,
        },
        "service_catalog" => Dataset {
            headers: &["code", "label", "category", "provider", "duration_min", "active"],
            sql: "SELECT i.code, i.label, i.category, COALESCE(pr.name, ''), \
                        i.duration_min::text, \
                        CASE WHEN i.is_active THEN 'yes' ELSE 'no' END \
                   FROM service_items i \
                   LEFT JOIN service_providers pr ON pr.id = i.provider_id \
                  ORDER BY i.category, i.label",
            scoped: false,
            admin: false,
        },
        "menus" => Dataset {
            headers: &["date", "meal", "unit_code", "title", "options_json", "active"],
            sql: "SELECT to_char(m.menu_date, 'YYYY-MM-DD'), m.meal, u.code, m.title, \
                        COALESCE(m.options::text, ''), \
                        CASE WHEN m.is_active THEN 'yes' ELSE 'no' END \
                   FROM meal_menus m JOIN units u ON u.id = m.unit_id \
                  WHERE ($1::uuid[] IS NULL OR m.unit_id = ANY($1)) \
                  ORDER BY m.menu_date, u.code, m.meal",
            scoped: true,
            admin: false,
        },
        "users" => Dataset {
            // No password_hash and no failed_logins. An export is the file
            // that leaves the building, and a hash is a third of the way to
            // an offline crack attempt.
            headers: &[
                "username", "display_name", "role", "locale", "unit_codes", "active",
                "last_login",
            ],
            sql: "SELECT u.username, u.display_name, u.role, u.locale, \
                        COALESCE(( \
                            SELECT string_agg(x.code, '|' ORDER BY x.code) \
                              FROM unnest(u.unit_scope) AS s(id) \
                              JOIN units x ON x.id = s.id), ''), \
                        CASE WHEN u.is_active THEN 'yes' ELSE 'no' END, \
                        COALESCE(to_char(u.last_login_at, 'YYYY-MM-DD HH24:MI'), '') \
                   FROM users u ORDER BY u.username",
            scoped: false,
            admin: true,
        },
        other => {
            return Err(ApiError::BadRequest(format!(
                "unknown export `{other}` — try patients, beds, stays, work_orders, turnovers, \
                 meal_orders, transports, bookings, visits, block_reasons, room_types, \
                 specialties, providers, service_catalog, menus, users"
            )))
        }
    })
}

#[derive(serde::Deserialize)]
struct ExportQuery {
    /// Narrow to one unit on top of what the caller may already see.
    unit: Option<Uuid>,
}

async fn export(
    State(state): State<AppState>,
    user: AuthUser,
    Path(name): Path<String>,
    Query(q): Query<ExportQuery>,
) -> ApiResult<(axum::http::HeaderMap, Vec<u8>)> {
    let ds = dataset(&name)?;
    if ds.admin {
        user.require(Role::Admin)?;
    }

    let mut visible = visible_units(&user);
    if let Some(one) = q.unit {
        ApiError::ensure(
            visible.as_ref().map(|v| v.contains(&one)).unwrap_or(true),
            ApiError::Forbidden,
            "that unit is outside your scope",
        )?;
        visible = Some(vec![one]);
    }

    let rows = if ds.scoped {
        collect(&state.pool, ds.sql, visible.as_deref()).await?
    } else {
        collect_unscoped(&state.pool, ds.sql).await?
    };

    let body = render(ds.headers, &rows);
    let mut h = axum::http::HeaderMap::new();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str("text/csv; charset=utf-8").unwrap(),
    );
    let now = Utc::now();
    h.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&format!(
            "attachment; filename=\"{name}-{:04}{:02}{:02}-{:02}{:02}.csv\"",
            now.year(),
            now.month(),
            now.day(),
            now.hour(),
            now.minute()
        ))
        .unwrap(),
    );
    Ok((h, body))
}

/// Runs a scoped query and returns every cell as text.
async fn collect(
    pool: &PgPool,
    sql: &'static str,
    scope: Option<&[Uuid]>,
) -> ApiResult<Vec<Vec<String>>> {
    let rows = sqlx::query(sql)
        .bind(scope.map(|v| v.to_vec()))
        .fetch_all(pool)
        .await?;
    Ok(text_cells(&rows))
}

/// The same without a scope parameter, for the registry datasets.
async fn collect_unscoped(pool: &PgPool, sql: &'static str) -> ApiResult<Vec<Vec<String>>> {
    let rows = sqlx::query(sql).fetch_all(pool).await?;
    Ok(text_cells(&rows))
}

fn text_cells(rows: &[sqlx::postgres::PgRow]) -> Vec<Vec<String>> {
    rows.iter()
        .map(|r| {
            (0..r.columns().len())
                // A column that is not text, or is NULL, becomes empty
                // rather than failing the whole export. Every query here is
                // written to avoid that; the fallback is so one unexpected
                // NULL cannot take a report down.
                .map(|i| r.try_get::<String, _>(i).unwrap_or_default())
                .collect()
        })
        .collect()
}

// ---------------------------------------------------------------------------
// CSV
// ---------------------------------------------------------------------------

/// One cell, escaped.
fn cell(v: &str) -> String {
    if v.contains(',') || v.contains('"') || v.contains('\n') || v.contains('\r') {
        format!("\"{}\"", v.replace('"', "\"\""))
    } else {
        v.to_string()
    }
}

/// Renders a document.
///
/// The UTF-8 BOM and the CRLF endings are not decoration and not a
/// Windows reflex. Excel on a ward PC picks the encoding from the BOM and
/// the line ending from CRLF; without them a French export arrives as
/// « HÃ´pital » with every row folded into one. The file is meant to be
/// double-clicked by someone who is not thinking about encodings.
fn render(headers: &[&str], rows: &[Vec<String>]) -> Vec<u8> {
    let mut out = String::from("\u{feff}");
    out.push_str(
        &headers
            .iter()
            .map(|h| cell(h))
            .collect::<Vec<_>>()
            .join(","),
    );
    out.push_str("\r\n");
    for r in rows {
        out.push_str(&r.iter().map(|c| cell(c)).collect::<Vec<_>>().join(","));
        out.push_str("\r\n");
    }
    out.into_bytes()
}

/// A small CSV reader.
///
/// Hand-rolled rather than pulled from a crate: the build runs against a
/// sealed registry with no network, and the whole thing is one field's
/// state machine — cheaper to write than to justify a dependency for.
/// Handles quoted fields, a doubled quote as an escape, commas and
/// newlines inside quotes, CRLF or LF, and a leading byte-order mark.
pub(crate) fn parse_csv(input: &str) -> Vec<Vec<String>> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = input.chars().peekable();

    if chars.peek() == Some(&'\u{feff}') {
        chars.next();
    }

    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    quoted = false;
                }
            } else {
                field.push(c);
            }
        } else if c == '"' && field.is_empty() {
            quoted = true;
        } else if c == ',' {
            row.push(std::mem::take(&mut field));
        } else if c == '\n' {
            row.push(std::mem::take(&mut field));
            rows.push(std::mem::take(&mut row));
        } else if c == '\r' {
            // A bare CR ends the line; a CRLF is ended by the LF next turn.
            if chars.peek() != Some(&'\n') {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
        } else {
            field.push(c);
        }
    }

    if !field.is_empty() || !row.is_empty() {
        row.push(std::mem::take(&mut field));
        rows.push(std::mem::take(&mut row));
    }

    rows.into_iter()
        .filter(|r| !(r.len() == 1 && r[0].trim().is_empty()))
        .collect()
}

/// Header row → per-row lookup that does not care about column order.
///
/// A spreadsheet reorders columns; someone saves `Nom` before `Prénom`
/// because that is how they thought about it. Matching on the header name
/// rather than the position is the difference between an import that
/// works from any file and one that quietly writes first names into
/// surnames.
pub(crate) struct Record {
    headers: Vec<String>,
    values: Vec<String>,
    /// One-based line number for error messages, counting the header row.
    pub line: usize,
}

impl Record {
    pub fn get(&self, name: &str) -> Option<&str> {
        let idx = self
            .headers
            .iter()
            .position(|h| h.trim().eq_ignore_ascii_case(name))?;
        self.values.get(idx).map(|s| s.as_str())
    }

    pub fn need(&self, name: &str, errors: &mut Vec<String>) -> String {
        match self.get(name) {
            Some(v) if !v.trim().is_empty() => v.trim().to_string(),
            _ => {
                errors.push(format!("`{name}` is required"));
                String::new()
            }
        }
    }

    pub fn opt(&self, name: &str) -> Option<String> {
        self.get(name)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    }

    pub fn int(&self, name: &str, errors: &mut Vec<String>) -> Option<i64> {
        match self.opt(name) {
            Some(s) => match s.parse::<i64>() {
                Ok(n) => Some(n),
                Err(_) => {
                    errors.push(format!("`{name}` must be a whole number, got `{s}`"));
                    None
                }
            },
            None => None,
        }
    }
}

/// Turns parsed rows into records keyed by the file's own header row.
pub(crate) fn records(rows: Vec<Vec<String>>) -> ApiResult<Vec<Record>> {
    if rows.len() < 2 {
        return Err(ApiError::BadRequest(
            "the file has a header but no rows".into(),
        ));
    }
    let headers = rows[0]
        .iter()
        .map(|h| h.trim().to_string())
        .collect::<Vec<_>>();
    Ok(rows[1..]
        .iter()
        .enumerate()
        .map(|(i, v)| Record {
            headers: headers.clone(),
            values: v.clone(),
            // +2: the header occupies line 1, and this slice starts at 0.
            line: i + 2,
        })
        .collect())
}

/// Codes are lowercased on the way in, the way the seeded ones are, so a
/// file typed in caps does not create a second `WATER` beside `water`.
pub(crate) fn norm_code(raw: &str) -> String {
    raw.trim().to_lowercase()
}

pub(crate) fn is_valid_code(code: &str) -> bool {
    !code.is_empty()
        && code
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}
