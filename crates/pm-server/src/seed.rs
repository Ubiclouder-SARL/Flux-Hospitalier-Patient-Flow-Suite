//! Seeds a fresh database with the shipped configuration and a demo hospital.
//!
//! Every identifier is derived from the row's name through UUIDv5, so running
//! the seeder twice is a no-op rather than a duplicate. That matters: the setup
//! wizard may be re-run after a failed install.

use chrono::{Duration, NaiveDate, Utc};
use sqlx::PgPool;
use std::collections::HashMap;
use uuid::Uuid;

use pm_core::defaults::{default_bands, default_compatibility, default_profile_tags};

/// Namespace for deriving deterministic ids from names.
///
/// Fixed on purpose: running the seeder twice is then a no-op rather than a
/// duplicate, and two machines seeding the same demo hospital agree on every id.
const SEED_NAMESPACE: &str = "6ba7b812-5dad-11eb-bcbc-0242ac130003";

fn id(name: &str) -> Uuid {
    let ns = Uuid::parse_str(SEED_NAMESPACE).expect("the seed namespace is a valid uuid");
    Uuid::new_v5(&ns, name.as_bytes())
}

#[derive(Debug, Clone, Copy)]
pub struct SeedOptions {
    /// Also create patients, stays and movements. Without this only the
    /// configuration is written, which is what a real hospital wants.
    pub demo_data: bool,
    /// Wipe existing rows first.
    pub force: bool,
    /// Switch the `demo-*` logins off for good — every one of them,
    /// `demo-admin` included — and stop the login screen from advertising
    /// them. From then on the only way in is an account the hospital created
    /// itself, so the seed refuses to pull the ladder away unless such an
    /// administrator exists: when the database has nothing else to offer it
    /// creates one through a prompt (or from `PM_ADMIN_USERNAME` /
    /// `PM_ADMIN_PASSWORD` for an unattended run). Deactivation is final —
    /// neither this seed nor any later one brings the demo accounts back,
    /// and nothing in the admin surface reactivates them.
    pub demo_accounts: bool,
}

pub async fn seed(pool: &PgPool, opts: SeedOptions) -> Result<SeedReport, String> {
    // Once production has been promoted, demo accounts or demo data cannot be
    // asked back. Refuse before anything runs rather than half-writing a demo
    // hospital into a database that is supposed to be live.
    if production_mode(pool).await.map_err(|e| e.to_string())? {
        if opts.demo_accounts || opts.demo_data {
            return Err(
                "this database is in production mode: demo accounts and demo data cannot be \
                 re-enabled. The switch is one-way."
                    .to_owned(),
            );
        }
    }
    if opts.force {
        if production_mode(pool).await.map_err(|e| e.to_string())? {
            return Err("refusing --force in production mode: it would wipe the live hospital".to_owned());
        }
        wipe(pool).await.map_err(|e| e.to_string())?;
    }

    let mut report = SeedReport::default();

    seed_hospital(pool, &mut report).await?;
    seed_specialties(pool, &mut report).await?;
    seed_bands(pool, &mut report).await?;
    seed_profile_tags(pool, &mut report).await?;
    seed_compatibility(pool, &mut report).await?;
    seed_reason_codes(pool, &mut report).await?;
    seed_settings(pool, &mut report).await?;
    seed_structure(pool, &mut report).await?;
    seed_crisis_structure(pool, &mut report).await?;
    // Checked before anything is switched off: the demo logins go dark only
    // once the database demonstrably has another way in. Failing here aborts
    // the seed with the demo accounts exactly as they were.
    if !opts.demo_accounts {
        ensure_real_admin(pool, &mut report).await?;
    }
    seed_users(pool, &mut report, opts.demo_accounts).await?;
    seed_module_access(pool, &mut report).await?;
    seed_module_reference(pool, &mut report).await?;
    seed_form_templates(pool, &mut report).await?;
    seed_demo_flag(pool, opts.demo_accounts, &mut report).await?;

    if opts.demo_data {
        seed_patients(pool, &mut report).await?;
        seed_pb_pool(pool, &mut report).await?;
        seed_stays(pool, &mut report).await?;
        seed_pb_crisis_demo(pool, &mut report).await?;
    }

    Ok(report)
}

#[derive(Debug, Default)]
pub struct SeedReport {
    pub lines: Vec<String>,
}

impl SeedReport {
    fn note(&mut self, line: impl Into<String>) {
        self.lines.push(line.into());
    }
}

async fn wipe(pool: &PgPool) -> Result<(), sqlx::Error> {
    // Children first; the FK graph is a tree rooted at `hospitals` except for the
    // user/session pair, which we clear explicitly. The configuration tables are
    // included so `--force` really does return the database to a blank slate
    // rather than only clearing the operational data.
    sqlx::query(
        "TRUNCATE stays, movements, bed_blocks, bed_requests, bed_request_proposals,
                bed_request_events, patient_profile_tags, patients, beds, rooms, units,
                poles, buildings, hospitals, users, sessions, audit_log,
                user_module_access, rounds, round_stops,
                hk_turnovers, hk_checklist_items, hk_turnover_checks,
                hk_turnover_blocks,
                assets, work_orders, maintenance_plans, inspections,
                meal_menus, meal_orders,
                vehicles, transport_requests,
                service_items, service_bookings, rental_loans,
                service_providers, provider_hours,
                visiting_hours, visits,
                pb_activations, pb_opened_beds, pb_room_expansions,
                pb_unit_targets, pb_recalls, pb_delegations, pb_journal,
                pb_destination_rules, pb_triage_records,
                pb_supervision_requests, pb_identity_corrections,
                pb_consultations, pb_consultation_acts,
                form_templates, form_responses,
                age_bands, age_band_translations,
                specialties, specialty_translations,
                profile_tags, profile_tag_translations, profile_compatibility,
                move_reason_codes, move_reason_translations,
                settings
         RESTART IDENTITY CASCADE",
    )
    .execute(pool)
    .await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Configuration
// ---------------------------------------------------------------------------

async fn seed_hospital(pool: &PgPool, report: &mut SeedReport) -> Result<(), String> {
    let hid = id("hospital:centre-hospitalier");
    sqlx::query(
        "INSERT INTO hospitals (id, code, name, timezone) VALUES ($1,$2,$3,$4)
         ON CONFLICT (id) DO NOTHING",
    )
    .bind(hid)
    .bind("CHU")
    .bind("Centre Hospitalier")
    .bind("Europe/Paris")
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;

    let bid = id("building:a");
    sqlx::query(
        "INSERT INTO buildings (id, hospital_id, code, name, sort_order) VALUES ($1,$2,$3,$4,$5)
         ON CONFLICT (id) DO NOTHING",
    )
    .bind(bid)
    .bind(hid)
    .bind("A")
    .bind("Bâtiment A / Building A / Gebäude A")
    .bind(0)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;

    report.note("hospital + building");
    Ok(())
}

/// (code, fr, en, de, colour)
const SPECIALTIES: [(&str, &str, &str, &str, &str); 8] = [
    (
        "cardio",
        "Cardiologie",
        "Cardiology",
        "Kardiologie",
        "#E11D48",
    ),
    ("chir", "Chirurgie", "Surgery", "Chirurgie", "#F97316"),
    (
        "med_int",
        "Médecine interne",
        "Internal medicine",
        "Innere Medizin",
        "#0EA5E9",
    ),
    ("pedia", "Pédiatrie", "Pediatrics", "Pädiatrie", "#22C55E"),
    ("gereo", "Gériatrie", "Geriatrics", "Geriatrie", "#8B5CF6"),
    ("mat", "Maternité", "Maternity", "Geburtshilfe", "#EC4899"),
    ("onc", "Oncologie", "Oncology", "Onkologie", "#6366F1"),
    ("urg", "Urgences", "Emergency", "Notaufnahme", "#F59E0B"),
];

async fn seed_specialties(pool: &PgPool, report: &mut SeedReport) -> Result<(), String> {
    for (idx, (code, fr, en, de, color)) in SPECIALTIES.iter().enumerate() {
        let sid = id(&format!("specialty:{code}"));
        sqlx::query(
            "INSERT INTO specialties (id, code, color, sort_order, is_active)
             VALUES ($1,$2,$3,$4,true) ON CONFLICT (id) DO NOTHING",
        )
        .bind(sid)
        .bind(code)
        .bind(color)
        .bind(idx as i32)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;

        for (locale, name) in [("fr", fr), ("en", en), ("de", de)] {
            sqlx::query(
                "INSERT INTO specialty_translations (specialty_id, locale, name) VALUES ($1,$2,$3)
                 ON CONFLICT DO NOTHING",
            )
            .bind(sid)
            .bind(locale)
            .bind(name)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
        }
    }
    report.note(format!("{} specialties", SPECIALTIES.len()));
    Ok(())
}

/// Band labels in the three languages, keyed by the shipped codes.
const BAND_LABELS: [(&str, &str, &str, &str); 6] = [
    ("enfant", "Enfant", "Child", "Kind"),
    ("pre_adulte", "Pré-adulte", "Pre-adult", "Jugendlicher"),
    ("jeune", "Jeune adulte", "Young adult", "Junger Erwachsener"),
    ("adulte", "Adulte", "Adult", "Erwachsener"),
    ("senior", "Senior", "Senior", "Senior"),
    ("aine", "Aîné", "Elderly", "Hochbetagt"),
];

async fn seed_bands(pool: &PgPool, report: &mut SeedReport) -> Result<(), String> {
    let bands = default_bands();
    for band in &bands {
        // The shipped bands carry random v4 ids, so seeding them verbatim would
        // produce a fresh id on every run and collide on the unique `code`
        // instead. Derive the id from the code so re-seeding is a no-op.
        let band_id = id(&format!("band:{}", band.code));

        sqlx::query(
            "INSERT INTO age_bands (id, code, min_age, max_age, color, icon, sort_order, is_active)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8) ON CONFLICT (id) DO NOTHING",
        )
        .bind(band_id)
        .bind(&band.code)
        .bind(band.min_age)
        .bind(band.max_age)
        .bind(&band.color)
        .bind(&band.icon)
        .bind(band.sort_order)
        .bind(band.is_active)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;

        if let Some((_, fr, en, de)) = BAND_LABELS.iter().find(|(code, ..)| *code == band.code) {
            for (locale, label) in [("fr", fr), ("en", en), ("de", de)] {
                sqlx::query(
                    "INSERT INTO age_band_translations (band_id, locale, label) VALUES ($1,$2,$3)
                     ON CONFLICT DO NOTHING",
                )
                .bind(band_id)
                .bind(locale)
                .bind(label)
                .execute(pool)
                .await
                .map_err(|e| e.to_string())?;
            }
        }
    }
    report.note(format!("{} age bands", bands.len()));
    Ok(())
}

const TAG_LABELS: [(&str, &str, &str, &str); 12] = [
    (
        "court_sejour",
        "Séjour court",
        "Short stay",
        "Kurzaufenthalt",
    ),
    ("long_sejour", "Séjour long", "Long stay", "Langzeit"),
    ("fin_de_vie", "Fin de vie", "End of life", "Sterbephase"),
    ("isolement", "Isolement", "Isolation", "Isolation"),
    (
        "comportement_sensitive",
        "Comportement sensible",
        "Behaviourally sensitive",
        "Verhaltensauffällig",
    ),
    (
        "enfant_accompagne",
        "Enfant accompagné",
        "Accompanied child",
        "Begleitetes Kind",
    ),
    (
        "accompagnant_requis",
        "Accompagnant requis",
        "Carer required",
        "Begleitung nötig",
    ),
    ("autonome", "Autonome", "Independent", "Selbstständig"),
    ("dependant", "Dépendant", "Dependent", "Pflegebedürftig"),
    (
        "vip",
        "VIP / discrétion",
        "VIP / discretion",
        "VIP / Diskretion",
    ),
    (
        "secured",
        "Chambre sécurisée",
        "Secured room required",
        "Gesichertes Zimmer nötig",
    ),
    (
        "guarded",
        "Sous surveillance",
        "Under escort / custody",
        "Unter Bewachung",
    ),
];

async fn seed_profile_tags(pool: &PgPool, report: &mut SeedReport) -> Result<(), String> {
    for (idx, tag) in default_profile_tags().iter().enumerate() {
        let tid = id(&format!("tag:{}", tag.code));
        sqlx::query(
            "INSERT INTO profile_tags (id, code, icon, sort_order, is_active)
             VALUES ($1,$2,$3,$4,true) ON CONFLICT (id) DO NOTHING",
        )
        .bind(tid)
        .bind(&tag.code)
        .bind(&tag.icon)
        .bind(idx as i32)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;

        if let Some((_, fr, en, de)) = TAG_LABELS.iter().find(|(code, ..)| *code == tag.code) {
            for (locale, label) in [("fr", fr), ("en", en), ("de", de)] {
                sqlx::query(
                    "INSERT INTO profile_tag_translations (tag_id, locale, label) VALUES ($1,$2,$3)
                     ON CONFLICT DO NOTHING",
                )
                .bind(tid)
                .bind(locale)
                .bind(label)
                .execute(pool)
                .await
                .map_err(|e| e.to_string())?;
            }
        }
    }
    report.note("profile tags");
    Ok(())
}

async fn seed_compatibility(pool: &PgPool, report: &mut SeedReport) -> Result<(), String> {
    let matrix = default_compatibility();
    for ((existing, incoming), verdict) in matrix.entries() {
        sqlx::query(
            "INSERT INTO profile_compatibility (existing_tag, incoming_tag, verdict)
             VALUES ($1,$2,$3)
             ON CONFLICT (existing_tag, incoming_tag) DO UPDATE SET verdict = EXCLUDED.verdict",
        )
        .bind(existing)
        .bind(incoming)
        .bind(format!("{verdict:?}").to_lowercase())
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    }
    report.note(format!("{} compatibility rules", matrix.len()));
    Ok(())
}

const REASONS: [(&str, &str, &str, &str); 8] = [
    ("bed_full", "Unité complète", "Unit full", "Station voll"),
    (
        "upgrade",
        "Chambre meilleure",
        "Better room",
        "Besseres Zimmer",
    ),
    (
        "downgrade",
        "Chambre moins bonne",
        "Lower grade room",
        "Einfacheres Zimmer",
    ),
    (
        "medical_device",
        "Équipement requis",
        "Equipment required",
        "Gerät erforderlich",
    ),
    (
        "isolation",
        "Isolement requis",
        "Isolation required",
        "Isolation erforderlich",
    ),
    (
        "conflict",
        "Conflit de cohabitation",
        "Cohabitation conflict",
        "Konflikt in der Belegung",
    ),
    ("maintenance", "Maintenance", "Maintenance", "Wartung"),
    ("discharge", "Sortie", "Discharge", "Entlassung"),
];

async fn seed_reason_codes(pool: &PgPool, report: &mut SeedReport) -> Result<(), String> {
    for (idx, (code, fr, en, de)) in REASONS.iter().enumerate() {
        sqlx::query(
            "INSERT INTO move_reason_codes (code, sort_order) VALUES ($1,$2)
             ON CONFLICT (code) DO NOTHING",
        )
        .bind(code)
        .bind(idx as i32)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;

        for (locale, label) in [("fr", fr), ("en", en), ("de", de)] {
            sqlx::query(
                "INSERT INTO move_reason_translations (reason_code, locale, label) VALUES ($1,$2,$3)
                 ON CONFLICT DO NOTHING",
            )
            .bind(code)
            .bind(locale)
            .bind(label)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
        }
    }
    report.note("move reason codes");
    Ok(())
}

async fn seed_settings(pool: &PgPool, report: &mut SeedReport) -> Result<(), String> {
    let weights = pm_core::grade::GradeWeights::default();
    sqlx::query(
        "INSERT INTO settings (key, value) VALUES ('grade_weights', $1)
         ON CONFLICT (key) DO NOTHING",
    )
    .bind(serde_json::to_value(&weights).unwrap())
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    report.note("settings");
    Ok(())
}

// ---------------------------------------------------------------------------
// Physical structure
// ---------------------------------------------------------------------------

/// (unit code, fr name, specialty code, overflow codes, allowed bands)
const UNITS: [(&str, &str, &str, &[&str], Option<&[&str]>); 8] = [
    ("CAR", "Cardiologie", "cardio", &["med_int"], None),
    ("CHIR", "Chirurgie", "chir", &["trauma_placeholder"], None),
    (
        "MED",
        "Médecine interne",
        "med_int",
        &["cardio", "onc"],
        None,
    ),
    (
        "PED",
        "Pédiatrie",
        "pedia",
        &[],
        Some(&["enfant", "pre_adulte"]),
    ),
    (
        "GER",
        "Gériatrie",
        "gereo",
        &["med_int"],
        Some(&["senior", "aine"]),
    ),
    ("OBST", "Maternité", "mat", &[], None),
    ("ONCO", "Oncologie", "onc", &["med_int"], None),
    ("URG", "Urgences", "urg", &[], None),
];

/// Room templates: (capacity, gender policy, attributes, grade override)
///
/// Deliberately varied so the grade spread and the shared-room rules are both
/// visible on the board.
fn room_template(index: usize) -> (u8, &'static str, Vec<&'static str>) {
    use pm_core::grade::RoomAttributes;
    let attrs = match index % 6 {
        0 => (
            1,
            "any",
            vec!["single", "private_bath", "window", "quiet", "monitored"],
        ),
        1 => (1, "any", vec!["single", "private_bath", "window"]),
        2 => (2, "same_sex", vec!["window", "accessible"]),
        3 => (2, "same_sex", vec!["window", "quiet"]),
        4 => (2, "same_sex", vec![]),
        _ => (2, "any", vec!["isolation", "monitored", "accessible"]),
    };
    // Touch the attributes type so the import stays used if templates change.
    let _ = RoomAttributes::default();
    attrs
}

/// Is this specialty code one of the shipped ones?
///
/// A tiny helper because the seed data crosses `&&str` / `&&&str` layers and
/// comparing those directly is a type error that reads like a logic bug.
fn is_known_specialty(code: &str) -> bool {
    SPECIALTIES.iter().any(|(c, ..)| *c == code)
}

async fn seed_structure(pool: &PgPool, report: &mut SeedReport) -> Result<(), String> {
    let building = id("building:a");

    for (unit_idx, (code, name, specialty, overflow, bands)) in UNITS.iter().enumerate() {
        let pole = id(&format!("pole:{}", pole_for(code)));
        sqlx::query(
            "INSERT INTO poles (id, building_id, code, name, color, sort_order)
             VALUES ($1,$2,$3,$4,$5,$6) ON CONFLICT (id) DO NOTHING",
        )
        .bind(pole)
        .bind(building)
        .bind(pole_for(code))
        .bind(pole_name(pole_for(code)))
        .bind(Option::<String>::None)
        .bind(unit_idx as i32)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;

        let overflow_ids: Vec<Uuid> = overflow
            .iter()
            .filter(|s| s.starts_with(|c: char| c.is_alphabetic()))
            .filter(|s| is_known_specialty(s))
            .map(|s| id(&format!("specialty:{s}")))
            .collect();

        let band_codes: Option<Vec<String>> =
            bands.map(|list| list.iter().map(|s| s.to_string()).collect());

        let unit_id = id(&format!("unit:{code}"));
        sqlx::query(
            "INSERT INTO units (id, pole_id, code, name, primary_specialty_id,
                              allowed_overflow_specialty_ids, allowed_band_codes, is_active, sort_order,
                              profile_code)
             VALUES ($1,$2,$3,$4,$5,$6,$7,true,$8,$9) ON CONFLICT (id) DO NOTHING",
        )
        .bind(unit_id)
        .bind(pole)
        .bind(code)
        .bind(name)
        .bind(Some(id(&format!("specialty:{specialty}"))))
        .bind(&overflow_ids)
        .bind(&band_codes)
        .bind(unit_idx as i32)
        // The demo shows the inheritance on one ward: Gériatrie is an EHPAD
        // profile, so its rooms pick up the quieter, closer-to-the-base
        // defaults the profile carries.
        .bind(if *code == "GER" { "ehpad" } else { "general" })
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;

        let room_count = if *code == "URG" { 8 } else { 10 };
        for r in 0..room_count {
            let (capacity, policy, attrs) = room_template(r + unit_idx);
            let room_num = 100 + unit_idx * 20 + r;
            let room_id = id(&format!("room:{code}:{room_num}"));

            sqlx::query(
                "INSERT INTO rooms (id, unit_id, label, capacity, gender_policy,
                                  attr_single, attr_private_bath, attr_window, attr_quiet,
                                  attr_near_nurses_base, attr_accessible, attr_bariatric,
                                  attr_isolation, attr_monitored, is_active)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,true)
                 ON CONFLICT (id) DO NOTHING",
            )
            .bind(room_id)
            .bind(unit_id)
            .bind(format!("{code}{room_num}"))
            .bind(capacity as i16)
            .bind(policy)
            // NULL means "inherit the unit's profile". `single` is derived from
            // capacity by the loader, so it is never written here.
            .bind(None::<bool>)
            .bind(attrs.contains(&"private_bath").then_some(true))
            .bind(attrs.contains(&"window").then_some(true))
            .bind(attrs.contains(&"quiet").then_some(true))
            .bind(attrs.contains(&"near_nurses_base").then_some(true))
            .bind(attrs.contains(&"accessible").then_some(true))
            .bind(attrs.contains(&"bariatric").then_some(true))
            .bind(attrs.contains(&"isolation").then_some(true))
            .bind(attrs.contains(&"monitored").then_some(true))
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;

            for b in 0..capacity {
                let bed_id = id(&format!("bed:{code}:{room_num}:{}", b + 1));
                let suffix = if capacity == 1 {
                    String::new()
                } else {
                    format!("{}", (b as u8 + b'A') as char)
                };
                sqlx::query(
                    "INSERT INTO beds (id, room_id, label, grade_adjust, is_active)
                     VALUES ($1,$2,$3,0,true) ON CONFLICT (id) DO NOTHING",
                )
                .bind(bed_id)
                .bind(room_id)
                .bind(format!("{code}{room_num}{}", suffix))
                .execute(pool)
                .await
                .map_err(|e| e.to_string())?;
            }
        }
    }

    let beds: (i64,) = sqlx::query_as("SELECT count(*) FROM beds")
        .fetch_one(pool)
        .await
        .map_err(|e| e.to_string())?;
    report.note(format!("{} beds across {} units", beds.0, UNITS.len()));
    Ok(())
}

fn pole_for(unit_code: &str) -> &'static str {
    match unit_code {
        "CAR" | "CHIR" | "URG" => "AIGU",
        "MED" | "ONCO" => "MEDICAL",
        "PED" | "OBST" => "FEMME-ENFANT",
        "GER" => "GERIATRIE",
        _ => "OTHER",
    }
}

fn pole_name(pole: &str) -> &'static str {
    match pole {
        "AIGU" => "Pôle aigu / Acute pole / Akutbereich",
        "MEDICAL" => "Pôle médical / Medical pole / Medizinischer Bereich",
        "FEMME-ENFANT" => "Femme-enfant / Women and children / Frau und Kind",
        "GERIATRIE" => "Gériatrie / Geriatrics / Geriatrie",
        _ => "Autre / Other / Sonstige",
    }
}

// ---------------------------------------------------------------------------
// Plan Blanc: crisis structure
// ---------------------------------------------------------------------------

/// Crisis units and crisis targets, as plain `units` rows.
///
/// A crisis unit is not a new kind of thing — that is the whole design.
/// The organisation declares a gymnasium the way it declares a ward; what
/// makes it crisis-capable is a destination rule, not a flag. Crisis
/// units are seeded with rooms and no beds: the surge opens beds into that
/// headroom and the lift takes them back out. Targets are the receiving
/// end — real wards with real beds, so a crisis admission lands somewhere
/// that is not itself surge.
///
/// (code, name, specialty, rooms, has_beds)
const CRISIS_UNITS: [(&str, &str, &str, i32, bool); 6] = [
    ("U1", "Unité de crise U1", "urg", 2, false),
    ("U2A", "Unité de crise U2A", "urg", 2, false),
    ("U2P", "Unité de crise U2P", "urg", 2, false),
    ("U3A", "Unité de crise U3A", "cardio", 2, false),
    ("U3P", "Unité de crise U3P", "pedia", 2, false),
    ("IMPLIQUE", "Cellule impliqués", "med_int", 2, false),
];

const CRISIS_TARGETS: [(&str, &str, &str, i32, bool); 3] = [
    ("ARH", "Accueil renforcé hospitalier", "urg", 3, true),
    ("PUP", "PUP – accueil ambulatoire", "urg", 2, false),
    ("PSY", "Psychiatrie", "med_int", 3, true),
];

/// Codes whose deterministic id comes off a different string than the code.
///
/// Ids are derived from a seed key that never changes; the code is what the
/// hospital calls the unit, and that does change. `ARH` shipped as `U33`, and
/// the rename migration kept the row's id rather than moving it — `units.id`
/// sits behind twenty-one foreign keys, every one of them `NO ACTION` on
/// update, so relocating an id is not a rename but a data migration through
/// the whole schema.
///
/// Without this, seeding a renamed database would compute `unit:ARH`, find no
/// row to conflict with, and be rejected by the unique index on
/// `(pole_id, code)` — or worse, on a fresh database, drift from the ids every
/// existing deployment already holds. This table is the only place the
/// difference is recorded.
const RENAMED_SEED_KEYS: &[(&str, &str)] = &[("ARH", "U33")];

fn seed_key(code: &str) -> &str {
    RENAMED_SEED_KEYS
        .iter()
        .find(|(current, _)| *current == code)
        .map(|(_, key)| *key)
        .unwrap_or(code)
}

/// The CHL mapping, seeded as data.
///
/// This is one hospital's answer to "where do U3A victims go". It is a
/// row in a table, editable at runtime, because the platform must not
/// encode one organisation's routing as if it were physics.
///
/// (crisis unit code, admission kind, target unit code)
///
/// Both sides are addressed by code, not by id, and resolved against the rows
/// that actually carry those codes — see `seed_crisis_structure`. A rule that
/// hardcoded the derived id would silently point at a stale row after a rename.
const PB_DESTINATION_RULES: [(&str, &str, Option<&str>); 6] = [
    ("U1", "stationnaire", Some("ARH")),
    ("U2A", "none", None),
    ("U2P", "ambulatoire", Some("PUP")),
    ("U3A", "stationnaire", Some("CAR")),
    ("U3P", "stationnaire", Some("PED")),
    ("IMPLIQUE", "stationnaire", Some("PSY")),
];

async fn seed_crisis_structure(pool: &PgPool, report: &mut SeedReport) -> Result<(), String> {
    let building = id("building:a");
    sqlx::query(
        "INSERT INTO poles (id, building_id, code, name, color, sort_order)
         VALUES ($1,$2,'CRISIS','Plan blanc / Plan blanc / Plan weiss',NULL,99)
         ON CONFLICT (id) DO NOTHING",
    )
    .bind(id("pole:CRISIS"))
    .bind(building)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;

    // Resolve every crisis unit's id before inserting anything. On a fresh
    // database the answer is the derived id. On a database that has been
    // through the rename migration it is the surviving row, whose id the
    // migration deliberately left in place. Inserting the derived id there
    // would not be a no-op: `ON CONFLICT (id)` does not see that row, and the
    // unique index on (pole_id, code) rejects the insert outright.
    let mut unit_ids: HashMap<&str, Uuid> = HashMap::new();
    for (code, _, _, _, _) in CRISIS_UNITS.iter().chain(CRISIS_TARGETS.iter()) {
        let derived = id(&format!("unit:{}", seed_key(code)));
        let existing =
            sqlx::query_scalar::<_, Uuid>("SELECT id FROM units WHERE pole_id = $1 AND code = $2")
                .bind(id("pole:CRISIS"))
                .bind(*code)
                .fetch_optional(pool)
                .await
                .map_err(|e| e.to_string())?;
        unit_ids.insert(*code, existing.unwrap_or(derived));
    }

    for (idx, (code, name, specialty, rooms, has_beds)) in
        CRISIS_UNITS.iter().chain(CRISIS_TARGETS.iter()).enumerate()
    {
        let unit_id = *unit_ids
            .get(code)
            .ok_or_else(|| format!("crisis unit {code} has no resolved id"))?;
        sqlx::query(
            "INSERT INTO units (id, pole_id, code, name, primary_specialty_id,
                              allowed_overflow_specialty_ids, allowed_band_codes,
                              is_active, sort_order, profile_code)
             VALUES ($1,$2,$3,$4,$5,'{}',NULL,true,$6,'general')
             ON CONFLICT (id) DO NOTHING",
        )
        .bind(unit_id)
        .bind(id("pole:CRISIS"))
        .bind(code)
        .bind(name)
        .bind(Some(id(&format!("specialty:{specialty}"))))
        .bind(idx as i32)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;

        // 900-series room numbers so crisis rooms never collide with the
        // 100-series the regular wards use. Ids come off the seed key so a
        // renamed unit keeps the rooms and beds it already has; the label
        // carries the current code, which is what the staff reads.
        let key = seed_key(code);
        for r in 0..*rooms {
            let room_num = 900 + r;
            let room_id = id(&format!("room:{key}:{room_num}"));
            sqlx::query(
                "INSERT INTO rooms (id, unit_id, label, capacity, gender_policy, is_active)
                 VALUES ($1,$2,$3,4,'any',true) ON CONFLICT (id) DO NOTHING",
            )
            .bind(room_id)
            .bind(unit_id)
            .bind(format!("{code}{room_num}"))
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;

            if *has_beds {
                for b in 0..4 {
                    let bed_id = id(&format!("bed:{key}:{room_num}:{}", b + 1));
                    let suffix = (b as u8 + b'A') as char;
                    sqlx::query(
                        "INSERT INTO beds (id, room_id, label, grade_adjust, is_active)
                         VALUES ($1,$2,$3,0,true) ON CONFLICT (id) DO NOTHING",
                    )
                    .bind(bed_id)
                    .bind(room_id)
                    .bind(format!("{code}{room_num}{suffix}"))
                    .execute(pool)
                    .await
                    .map_err(|e| e.to_string())?;
                }
            }
        }
    }

    for (crisis, kind, target) in PB_DESTINATION_RULES.iter() {
        // A target outside the crisis set (CAR, PED) is an ordinary ward and
        // keeps its derived id.
        let target_id = target.map(|t| {
            unit_ids
                .get(t)
                .copied()
                .unwrap_or_else(|| id(&format!("unit:{}", seed_key(t))))
        });
        sqlx::query(
            "INSERT INTO pb_destination_rules (id, crisis_unit_id, admission_kind, target_unit_id)
             VALUES ($1,$2,$3,$4) ON CONFLICT (crisis_unit_id) DO NOTHING",
        )
        .bind(id(&format!("pbdest:{crisis}")))
        .bind(
            unit_ids
                .get(*crisis)
                .copied()
                .ok_or_else(|| format!("crisis unit {crisis} has no resolved id"))?,
        )
        .bind(kind)
        .bind(target_id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    }

    report.note(format!(
        "crisis structure: {} units, {} destination rules",
        CRISIS_UNITS.len() + CRISIS_TARGETS.len(),
        PB_DESTINATION_RULES.len()
    ));
    Ok(())
}

/// The PB4 pool: 110 placeholder identities, PB4-001 through PB4-110.
///
/// The pool is seeded rather than minted on demand because the codes are
/// printed on physical bracelets before the crisis — the app mirrors the
/// printed reality, it does not replace it. Every pool member shares the
/// procedure's placeholder identity: born 11.11.1911, female, unknown
/// name. `birth_name` carries the PB code from the start and keeps it
/// forever; that is the thread reconciliation deliberately leaves behind.
async fn seed_pb_pool(pool: &PgPool, report: &mut SeedReport) -> Result<(), String> {
    let birth = NaiveDate::from_ymd_opt(1911, 11, 11).expect("procedure placeholder date");
    for n in 1..=110 {
        let code = format!("PB4-{n:03}");
        let pid = id(&format!("patient:{code}"));
        sqlx::query(
            "INSERT INTO patients (id, external_ref, first_name, last_name, sex, birth_date,
                                 identity_status, pb_code, birth_name)
             VALUES ($1,$2,'Inconnu',$3,'female',$4,'pb',$5,$5)
             ON CONFLICT (id) DO NOTHING",
        )
        .bind(pid)
        .bind(&code)
        .bind(&code)
        .bind(birth)
        .bind(&code)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    }
    report.note("PB pool: 110 placeholder identities (PB4-001..PB4-110)".to_string());
    Ok(())
}

// ---------------------------------------------------------------------------
// The plan-blanc demo scenario
// ---------------------------------------------------------------------------

/// One triage line of the demo.
///
/// The PB codes sit at PB4-021 and above so the victim-chain tests, which
/// work the first handful of the pool, never collide with the demo's own
/// victims.
struct PbDemoVictim<'a> {
    code: &'a str,
    crisis_unit: &'a str,
    severity: &'a str,
    note: Option<&'a str>,
    /// `None` is the U2A case: seen, counted, nothing placed.
    admission_kind: Option<&'a str>,
    /// The unit the victim ends up in (rule target, or the override).
    target_unit: Option<&'a str>,
    /// A bed the victim is booked into; `None` picks the first free one.
    bed_label: Option<&'a str>,
    /// True when the placement ignores the destination rule — which must
    /// leave a pending supervision request behind, exactly as the API would.
    deviation: bool,
    minutes_after_start: i64,
}

const PB_DEMO_VICTIMS: [PbDemoVictim<'static>; 6] = [
    PbDemoVictim {
        code: "PB4-021",
        crisis_unit: "U1",
        severity: "critical",
        note: Some("Atteinte thoracique, placée sous surveillance rapprochée."),
        admission_kind: Some("stationnaire"),
        target_unit: Some("ARH"),
        bed_label: None,
        deviation: false,
        minutes_after_start: 55,
    },
    PbDemoVictim {
        code: "PB4-022",
        crisis_unit: "U1",
        severity: "urgent",
        note: Some("Placée au CAR au lieu de l'ARH : accueil renforcé saturé à l'arrivée."),
        admission_kind: Some("stationnaire"),
        target_unit: Some("CAR"),
        bed_label: None,
        deviation: true,
        minutes_after_start: 62,
    },
    PbDemoVictim {
        code: "PB4-023",
        crisis_unit: "U3A",
        severity: "standard",
        note: None,
        admission_kind: Some("stationnaire"),
        target_unit: Some("CAR"),
        bed_label: None,
        deviation: false,
        minutes_after_start: 68,
    },
    PbDemoVictim {
        code: "PB4-024",
        crisis_unit: "U2P",
        severity: "minor",
        note: Some("Blessure légère, pansement et sortie après consultation."),
        admission_kind: Some("ambulatoire"),
        target_unit: Some("PUP"),
        bed_label: None,
        deviation: false,
        minutes_after_start: 74,
    },
    PbDemoVictim {
        code: "PB4-025",
        crisis_unit: "U2A",
        severity: "minor",
        note: Some("Contusions sans signe de gravité. Rien à prendre en charge."),
        admission_kind: None,
        target_unit: None,
        bed_label: None,
        deviation: false,
        minutes_after_start: 80,
    },
    PbDemoVictim {
        code: "PB4-026",
        crisis_unit: "U3A",
        severity: "urgent",
        note: None,
        admission_kind: Some("stationnaire"),
        target_unit: Some("CAR"),
        bed_label: None,
        deviation: false,
        minutes_after_start: 86,
    },
];

/// A complete Plan Blanc, running, so the module opens onto a live crisis.
///
/// Every screen below Déclenchement — rappels, triage, supervision,
/// recoupement, réconciliation, journal — hangs off an activation. A demo
/// database with no activation therefore shows ten working screens that all
/// read empty, which reads as a broken product. This scenario is the shape a
/// real crisis leaves behind: surge beds owned by the activation (one room
/// converted for the purpose, so the lift has a conversion to undo), a recall
/// list caught mid-campaign with all five statuses represented, a triage
/// batch routed by the CHL rules with one deliberate off-rule placement
/// waiting on the supervision gate, an open ambulatory consultation, a
/// pending identity correction for the recoupement cell, and a journal
/// written as the crisis unfolded.
///
/// It is seeded only when the database has no activation at all: a hospital
/// that has already run a real crisis has its own record, and this must not
/// compete with it. Every row is deterministic, so the lift, the two approval
/// gates and the return-to-normal checklist all work on it exactly as they
/// would on a crisis triggered through the UI.
async fn seed_pb_crisis_demo(pool: &PgPool, report: &mut SeedReport) -> Result<(), String> {
    let crisis = demo_user(pool, "demo-crisis").await?;
    let recall_worker = demo_user(pool, "demo-recall").await?;
    let recoupeur = demo_user(pool, "demo-recoupement").await?;
    seed_pb_crisis_demo_with(pool, report, crisis, recall_worker, recoupeur).await
}

/// The crisis demo with its actors supplied from outside.
///
/// The hosted-demo tenant seeds the same scene, but its accounts are generated
/// per hospital rather than named `demo-*`, so the actor ids are passed in
/// instead of looked up by the shipped usernames.
async fn seed_pb_crisis_demo_with(
    pool: &PgPool,
    report: &mut SeedReport,
    crisis: Option<Uuid>,
    recall_worker: Option<Uuid>,
    recoupeur: Option<Uuid>,
) -> Result<(), String> {
    let existing: i64 = sqlx::query_scalar("SELECT count(*) FROM pb_activations")
        .fetch_one(pool)
        .await
        .map_err(|e| e.to_string())?;
    if existing > 0 {
        return Ok(());
    }


    let act = id("pbact:demo-crise");
    let started = Utc::now() - Duration::hours(2);

    sqlx::query(
        "INSERT INTO pb_activations (id, status, trigger_reason, triggered_by, triggered_at, beds_requested)
         VALUES ($1,'active',$2,$3,$4,8) ON CONFLICT (id) DO NOTHING",
    )
    .bind(act)
    .bind("Accident d'un car de tourisme sur l'A36 — afflux massif de victimes (dispositif PB4)")
    .bind(crisis)
    .bind(started)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;

    // --- The surge beds -------------------------------------------------------
    // Two crisis rooms take beds inside their stated capacity; CAR102 is
    // converted, the one case that raises the room's own capacity and records
    // the previous value so the lift can put it back. The CAR surge beds are
    // where three victims will be standing — which also means the lift will
    // report them as `held` if the demo is lifted before they leave, exactly
    // like a real crisis.
    let mut surge_opened = 0usize;
    surge_opened += demo_open_beds(pool, act, "U1900", 3).await?.len();
    surge_opened += demo_open_beds(pool, act, "U3A900", 2).await?.len();
    let car_beds = demo_convert_room(pool, act, "CAR102", 3).await?;
    surge_opened += car_beds.len();

    // Two rooms also own a bed that is switched off — an old row kept out of
    // service. The surge screen offers "bring back what the room already has"
    // next to "stand up new beds", and that option needs something to offer.
    demo_offline_bed(pool, "U1901", "U1901-E1").await?;
    demo_offline_bed(pool, "U3A900", "U3A900-E1").await?;

    // --- Délestage: what two units undertake for the crisis -------------------
    let targets: [(&str, i16, i16, Option<&str>); 2] = [
        ("CAR", 2, 0, Some("Deux lits rendus disponibles pour la crise.")),
        ("U1", 0, 4, Some("L'unité de crise peut absorber quatre arrivées directes.")),
    ];
    for (idx, (code, free, take, note)) in targets.iter().enumerate() {
        let Some((unit_id, _)) = unit_by_code(pool, code).await? else {
            continue;
        };
        sqlx::query(
            "INSERT INTO pb_unit_targets
                (id, activation_id, unit_id, free_beds, take_beds, declared_by, declared_at, note)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8) ON CONFLICT (activation_id, unit_id) DO NOTHING",
        )
        .bind(id(&format!("pbtarget:demo:{idx}")))
        .bind(act)
        .bind(unit_id)
        .bind(*free)
        .bind(*take)
        .bind(crisis)
        .bind(started + Duration::minutes(45))
        .bind(*note)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    }

    // --- The recall list, caught mid-campaign ----------------------------------
    // All five statuses are represented because the whole point of the screen
    // is triaging a phone list: who is coming, who has not been reached yet.
    // (name, role, contact, status, note, acknowledged minutes ago,
    //  expected minutes from now — `acknowledged` only where it applies)
    let recalls: [(&str, &str, &str, &str, Option<&str>, Option<i64>, Option<i64>); 6] = [
        (
            "Claire Dubois",
            "Cadre de santé",
            "06 12 40 11 22",
            "acknowledged",
            None,
            Some(150),
            Some(-60),
        ),
        (
            "Karim Benali",
            "IDE anesthésiste",
            "06 12 88 03 45",
            "acknowledged",
            None,
            Some(60),
            Some(60),
        ),
        (
            "Sophie Marchand",
            "Aide-soignante",
            "06 45 71 09 08",
            "called",
            Some("Rappelée il y a vingt minutes, en route."),
            None,
            Some(90),
        ),
        ("Antoine Ferry", "Médecin urgentiste", "07 23 55 60 21", "to_call", None, None, None),
        (
            "Julien Weber",
            "Brancardier",
            "06 33 12 87 40",
            "unreachable",
            Some("Trois tentatives, pas de réponse."),
            None,
            None,
        ),
        (
            "Nadia Cherif",
            "IDE de bloc",
            "06 51 09 77 33",
            "declined",
            Some("En congé maladie, indisponible."),
            None,
            None,
        ),
    ];
    for (idx, (name, role, contact, status, note, ack_min, expected_min)) in
        recalls.iter().enumerate()
    {
        sqlx::query(
            "INSERT INTO pb_recalls
                (id, activation_id, full_name, role_label, contact, status, expected_at,
                 acknowledged_at, note, called_by, created_at, updated_at)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$11) ON CONFLICT (id) DO NOTHING",
        )
        .bind(id(&format!("pbrecall:demo:{idx}")))
        .bind(act)
        .bind(*name)
        .bind(*role)
        .bind(*contact)
        .bind(*status)
        .bind(expected_min.map(|m| Utc::now() + Duration::minutes(m)))
        .bind(ack_min.map(|m| Utc::now() - Duration::minutes(m)))
        .bind(*note)
        .bind(recall_worker)
        .bind(started + Duration::minutes(30))
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    }

    // --- One delegation of command ----------------------------------------------
    sqlx::query(
        "INSERT INTO pb_delegations
            (id, activation_id, from_user, to_user, to_name, scope, since, until_at, note)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9) ON CONFLICT (id) DO NOTHING",
    )
    .bind(id("pbdeleg:demo:1"))
    .bind(act)
    .bind(crisis)
    .bind(recall_worker)
    .bind("Béatrice Morel")
    .bind("Liste d'appel et statuts de rappel")
    .bind(started + Duration::minutes(10))
    .bind(started + Duration::hours(8))
    .bind("La cellule de crise garde la main sur les lits et le triage.")
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;

    // --- The triage batch ---------------------------------------------------------
    // Each victim follows the CHL rule for their crisis unit — except PB4-022,
    // which is the deviation the supervision gate is there to catch.
    let mut next_car_bed = 0usize;
    let mut placed = 0usize;
    for victim in PB_DEMO_VICTIMS.iter() {
        let pid = id(&format!("patient:{}", victim.code));
        let Some((crisis_unit_id, _)) = unit_by_code(pool, victim.crisis_unit).await? else {
            continue;
        };
        let recorded_at = started + Duration::minutes(victim.minutes_after_start);

        let Some(kind) = victim.admission_kind else {
            // 'none' is a decision, not an absence: counted, traced, no stay.
            sqlx::query(
                "INSERT INTO pb_triage_records
                    (id, activation_id, patient_id, crisis_unit_id, severity, status,
                     admission_kind, target_unit_id, target_unit_label, approval_state,
                     recorded_by, recorded_at, note)
                 VALUES ($1,$2,$3,$4,$5,'not_taken','none',NULL,NULL,'routed',$6,$7,$8)
                 ON CONFLICT (id) DO NOTHING",
            )
            .bind(id(&format!("pbtriage:demo:{}", victim.code)))
            .bind(act)
            .bind(pid)
            .bind(crisis_unit_id)
            .bind(victim.severity)
            .bind(crisis)
            .bind(recorded_at)
            .bind(victim.note)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
            continue;
        };

        let target_code = victim.target_unit.unwrap_or("CAR");
        let Some((target_id, target_name)) = unit_by_code(pool, target_code).await? else {
            continue;
        };
        let approval_state = if victim.deviation { "pending" } else { "routed" };
        let triage_id = id(&format!("pbtriage:demo:{}", victim.code));

        sqlx::query(
            "INSERT INTO pb_triage_records
                (id, activation_id, patient_id, crisis_unit_id, severity, status,
                 admission_kind, target_unit_id, target_unit_label, approval_state,
                 recorded_by, recorded_at, note)
             VALUES ($1,$2,$3,$4,$5,'activated',$6,$7,$8,$9,$10,$11,$12)
             ON CONFLICT (id) DO NOTHING",
        )
        .bind(triage_id)
        .bind(act)
        .bind(pid)
        .bind(crisis_unit_id)
        .bind(victim.severity)
        .bind(kind)
        .bind(target_id)
        .bind(&target_name)
        .bind(approval_state)
        .bind(crisis)
        .bind(recorded_at)
        .bind(victim.note)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
        placed += 1;

        if kind == "ambulatoire" {
            // The visite object: seen, acted on, and leaving again.
            let cid = id(&format!("pbconsult:demo:{}", victim.code));
            sqlx::query(
                "INSERT INTO pb_consultations
                    (id, activation_id, triage_id, patient_id, unit_id, status,
                     opened_by, opened_at, note)
                 VALUES ($1,$2,$3,$4,$5,'open',$6,$7,$8) ON CONFLICT (id) DO NOTHING",
            )
            .bind(cid)
            .bind(act)
            .bind(triage_id)
            .bind(pid)
            .bind(target_id)
            .bind(crisis)
            .bind(recorded_at)
            .bind(Some("Accueil ambulatoire PUP."))
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
            for (n, code, label) in [
                (1, "PB-BRC", "Bracelet PB posé et vérifié"),
                (2, "PB-PAN", "Pansement simple"),
            ] {
                sqlx::query(
                    "INSERT INTO pb_consultation_acts
                        (id, consultation_id, service_item_id, code, label, performed_by,
                         performed_at)
                     VALUES ($1,$2,NULL,$3,$4,$5,$6) ON CONFLICT (id) DO NOTHING",
                )
                .bind(id(&format!("pbact:demo:{}:{n}", victim.code)))
                .bind(cid)
                .bind(code)
                .bind(label)
                .bind(crisis)
                .bind(recorded_at + Duration::minutes(15))
                .execute(pool)
                .await
                .map_err(|e| e.to_string())?;
            }
        } else {
            // stationnaire: a real crisis stay on a real bed. CAR victims
            // stand on the surge beds this activation opened; the ARH victim
            // takes the first bed of the unit that no stay occupies.
            let bed_label = match victim.bed_label {
                Some(l) => Some(l.to_string()),
                None if target_code == "CAR" => match car_beds.get(next_car_bed).cloned() {
                    Some(label) => {
                        next_car_bed += 1;
                        Some(label)
                    }
                    None => demo_free_bed(pool, "CAR").await?,
                },
                None => demo_free_bed(pool, target_code).await?,
            };
            if let Some(label) = bed_label {
                if let Some((bed_id, room_id)) = demo_bed_by_label(pool, &label).await? {
                    sqlx::query(
                        "INSERT INTO stays (id, patient_id, unit_id, room_id, bed_id,
                                            specialty_id, status, planned_start, planned_end,
                                            actual_start, is_overflow, grade_required,
                                            grade_at_admission, age_band_code_at_admission,
                                            move_count, version, bcp, activation_id)
                         VALUES ($1,$2,$3,$4,$5,NULL,'active',$6,NULL,$6,false,1,1,NULL,0,1,true,$7)
                         ON CONFLICT (id) DO NOTHING",
                    )
                    .bind(id(&format!("stay:pbdemo:{}", victim.code)))
                    .bind(pid)
                    .bind(target_id)
                    .bind(room_id)
                    .bind(bed_id)
                    .bind(recorded_at)
                    .bind(act)
                    .execute(pool)
                    .await
                    .map_err(|e| e.to_string())?;
                }
            }
        }

        if victim.deviation {
            sqlx::query(
                "INSERT INTO pb_supervision_requests
                    (id, activation_id, triage_id, patient_id, kind, unit_id, reason,
                     status, requested_by, requested_at)
                 VALUES ($1,$2,$3,$4,'placement',$5,$6,'pending',$7,$8)
                 ON CONFLICT (id) DO NOTHING",
            )
            .bind(id(&format!("pbsup:demo:{}", victim.code)))
            .bind(act)
            .bind(triage_id)
            .bind(pid)
            .bind(target_id)
            .bind(format!(
                "Placée en {target_name} au lieu de la cible de la règle pour l'unité de crise {}",
                victim.crisis_unit
            ))
            .bind(crisis)
            .bind(recorded_at)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
        }
    }

    // --- One identity waiting at the recoupement gate ------------------------------
    // The proposal changes nothing until a different human approves it; the
    // cell's screen and the gate itself both have something to act on.
    sqlx::query(
        "INSERT INTO pb_identity_corrections
            (id, activation_id, patient_id, proposed_first_name, proposed_last_name,
             proposed_sex, proposed_birth_date, status, requested_by, requested_at)
         VALUES ($1,$2,$3,$4,$5,'female','1992-03-17','pending',$6,now())
         ON CONFLICT (id) DO NOTHING",
    )
    .bind(id("pbcorr:demo:PB4-023"))
    .bind(act)
    .bind(id("patient:PB4-023"))
    .bind("Léa")
    .bind("Moreau")
    .bind(recoupeur)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;

    // --- The journal, written as the crisis unfolded --------------------------------
    let journal: [(i64, &str); 5] = [
        (
            0,
            "Déclenchement à la demande de la direction : accident de car sur l'A36, \
             dispositif PB4 armé, bracelets distribués au PC.",
        ),
        (
            20,
            "Ouverture des lits de crise : 3 en U1900, 2 en U3A900, 3 en CAR102 — chambre \
             convertie, capacité relevée de 2 à 5.",
        ),
        (
            45,
            "Cellule de crise arrivée. Délestage demandé au CAR (2 lits libres) ; U1 peut \
             absorber quatre arrivées directes.",
        ),
        (
            90,
            "Première série de triages : 6 victimes relevées, 4 hospitalisées dont une hors \
             règle soumise à la cellule de supervision, 1 consultation au PUP, 1 sans prise \
             en charge.",
        ),
        (
            110,
            "Stock de couvertures isothermes à renouveler — demande transmise à la logistique.",
        ),
    ];
    for (n, (minute, text)) in journal.iter().enumerate() {
        sqlx::query(
            "INSERT INTO pb_journal (id, activation_id, entry_at, written_by, text)
             VALUES ($1,$2,$3,$4,$5) ON CONFLICT (id) DO NOTHING",
        )
        .bind(id(&format!("pbjournal:demo:{n}")))
        .bind(act)
        .bind(started + Duration::minutes(*minute))
        .bind(crisis)
        .bind(*text)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    }

    report.note(format!(
        "plan blanc demo: crisis running — {surge_opened} surge beds, {placed} victims triaged"
    ));
    Ok(())
}

/// Labels the main seed gives the beds of a room: `{room}{A|B|…}`, and no
/// suffix at all in a single-bed room.
fn demo_bed_label(room_label: &str, room_capacity: i64, index: i64) -> String {
    if room_capacity == 1 {
        room_label.to_string()
    } else {
        let suffix = (b'A' + index as u8) as char;
        format!("{room_label}{suffix}")
    }
}

/// Stand up `n` surge beds in a room inside its stated capacity, recording
/// each one as owned by the activation. Returns the labels.
/// One existing bed kept switched off, not opened by the activation: it is
/// spare capacity the room owns, waiting to be brought back, not a surge bed.
async fn demo_offline_bed(pool: &PgPool, room_label: &str, label: &str) -> Result<(), String> {
    let room_id: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM rooms WHERE label = $1")
            .bind(room_label)
            .fetch_optional(pool)
            .await
            .map_err(|e| e.to_string())?;
    let Some(room_id) = room_id else {
        return Ok(());
    };
    sqlx::query(
        "INSERT INTO beds (id, room_id, label, grade_adjust, is_active)
         VALUES ($1,$2,$3,0,false) ON CONFLICT (id) DO NOTHING",
    )
    .bind(id(&format!("bed:pbdemo:{label}")))
    .bind(room_id)
    .bind(label)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

async fn demo_open_beds(
    pool: &PgPool,
    activation: Uuid,
    room_label: &str,
    n: usize,
) -> Result<Vec<String>, String> {
    let room: Option<(Uuid, i64, i64)> = sqlx::query_as(
        "SELECT r.id, r.capacity::bigint,
                (SELECT count(*) FROM beds b WHERE b.room_id = r.id)
           FROM rooms r WHERE r.label = $1",
    )
    .bind(room_label)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?;
    let Some((room_id, capacity, rows)) = room else {
        return Ok(Vec::new());
    };

    let mut labels = Vec::new();
    for i in 0..n as i64 {
        if rows + i >= capacity {
            break;
        }
        let label = demo_bed_label(room_label, capacity, rows + i);
        demo_insert_surge_bed(pool, activation, room_id, &label, "headroom").await?;
        labels.push(label);
    }
    Ok(labels)
}

/// Convert a room for the crisis: raise its stated capacity, stand the beds
/// in it, and record the expansion exactly as the API's `open_space` source
/// does, so the lift has a previous capacity to restore.
async fn demo_convert_room(
    pool: &PgPool,
    activation: Uuid,
    room_label: &str,
    n: usize,
) -> Result<Vec<String>, String> {
    let room: Option<(Uuid, i64, i64)> = sqlx::query_as(
        "SELECT r.id, r.capacity::bigint,
                (SELECT count(*) FROM beds b WHERE b.room_id = r.id)
           FROM rooms r WHERE r.label = $1",
    )
    .bind(room_label)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?;
    let Some((room_id, capacity, rows)) = room else {
        return Ok(Vec::new());
    };
    let raised = (rows + n as i64).min(24);
    if raised > capacity {
        sqlx::query("UPDATE rooms SET capacity = $2 WHERE id = $1 AND capacity < $2")
            .bind(room_id)
            .bind(raised as i16)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
        sqlx::query(
            "INSERT INTO pb_room_expansions (activation_id, room_id, previous_capacity, raised_to)
             VALUES ($1,$2,$3,$4) ON CONFLICT (activation_id, room_id) DO NOTHING",
        )
        .bind(activation)
        .bind(room_id)
        .bind(capacity.min(i64::from(i16::MAX)) as i16)
        .bind(raised as i16)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    }

    let mut labels = Vec::new();
    for i in 0..n as i64 {
        let label = demo_bed_label(room_label, capacity, rows + i);
        demo_insert_surge_bed(pool, activation, room_id, &label, "open_space").await?;
        labels.push(label);
    }
    Ok(labels)
}

async fn demo_insert_surge_bed(
    pool: &PgPool,
    activation: Uuid,
    room_id: Uuid,
    label: &str,
    source: &str,
) -> Result<(), String> {
    let bed_id = id(&format!("bed:pbdemo:{label}"));
    sqlx::query(
        "INSERT INTO beds (id, room_id, label, grade_adjust, is_active)
         VALUES ($1,$2,$3,0,true) ON CONFLICT (id) DO NOTHING",
    )
    .bind(bed_id)
    .bind(room_id)
    .bind(label)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    sqlx::query(
        "INSERT INTO pb_opened_beds (id, activation_id, bed_id, bed_label, source, opened_at)
         VALUES ($1,$2,$3,$4,$5,now()) ON CONFLICT (id) DO NOTHING",
    )
    .bind(id(&format!("pbopen:demo:{label}")))
    .bind(activation)
    .bind(bed_id)
    .bind(label)
    .bind(source)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// The first bed of a unit that no stay occupies, by label — the same pick
/// order `find_free_bed` uses in a crisis.
async fn demo_free_bed(pool: &PgPool, unit_code: &str) -> Result<Option<String>, String> {
    sqlx::query_scalar(
        "SELECT b.label FROM beds b
           JOIN rooms r ON r.id = b.room_id
           JOIN units u ON u.id = r.unit_id
          WHERE u.code = $1 AND b.is_active AND r.is_active
            AND NOT EXISTS (
                SELECT 1 FROM stays s
                 WHERE s.bed_id = b.id AND s.status IN ('planned','active'))
          ORDER BY b.label LIMIT 1",
    )
    .bind(unit_code)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())
}

async fn demo_bed_by_label(pool: &PgPool, label: &str) -> Result<Option<(Uuid, Uuid)>, String> {
    sqlx::query_as(
        "SELECT b.id, b.room_id FROM beds b WHERE b.label = $1 AND b.is_active LIMIT 1",
    )
    .bind(label)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())
}

async fn demo_user(pool: &PgPool, username: &str) -> Result<Option<Uuid>, String> {
    sqlx::query_scalar("SELECT id FROM users WHERE username = $1")
        .bind(username)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())
}

async fn unit_by_code(pool: &PgPool, code: &str) -> Result<Option<(Uuid, String)>, String> {
    sqlx::query_as("SELECT id, name FROM units WHERE code = $1")
        .bind(code)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())
}

/// A few starter fiches so the form engine opens onto something real.
///
/// The Braden diagram is the common core every organisation gets; the autism
/// admission section shows the composition axis — same `code`, a named
/// `industry`, so the renderer layers it over the common intake form. These
/// are seeded active; authoring more is an admin job through the API.
async fn seed_form_templates(pool: &PgPool, report: &mut SeedReport) -> Result<(), String> {
    // (code, industry, title, schema)
    let braden = serde_json::json!({
        "sections": [{
            "key": "braden",
            "label": "Risque d'escarre (Braden)",
            "fields": [
                {"key": "sensory", "label": "Sensibilité perçue", "type": "choice", "options": [
                    {"value": 1, "label": "Complètement limité"},
                    {"value": 2, "label": "Sérieusement limité"},
                    {"value": 3, "label": "Légèrement limité"},
                    {"value": 4, "label": "Sans altération"}]},
                {"key": "moisture", "label": "Humidité", "type": "choice", "options": [
                    {"value": 1, "label": "Constante"},
                    {"value": 2, "label": "Fréquente"},
                    {"value": 3, "label": "Occasionnelle"},
                    {"value": 4, "label": "Rare"}]},
                {"key": "activity", "label": "Activité", "type": "choice", "options": [
                    {"value": 1, "label": "Alité"},
                    {"value": 2, "label": "Fauteuil"},
                    {"value": 3, "label": "Marche occasionnel"},
                    {"value": 4, "label": "Marche fréquent"}]},
                {"key": "mobility", "label": "Mobilité", "type": "choice", "options": [
                    {"value": 1, "label": "Immobile"},
                    {"value": 2, "label": "Très limité"},
                    {"value": 3, "label": "Légèrement limité"},
                    {"value": 4, "label": "Aucune limitation"}]},
                {"key": "nutrition", "label": "Nutrition", "type": "choice", "options": [
                    {"value": 1, "label": "Très pauvre"},
                    {"value": 2, "label": "Inadéquate"},
                    {"value": 3, "label": "Adequate"},
                    {"value": 4, "label": "Optimale"}]},
                {"key": "friction", "label": "Frottement / cisaillement", "type": "choice", "options": [
                    {"value": 1, "label": "Problème"},
                    {"value": 2, "label": "Potentiel"},
                    {"value": 3, "label": "Peu ou pas"}]}
            ]
        }],
        "scoring": {
            "fields": ["sensory", "moisture", "activity", "mobility", "nutrition", "friction"],
            "bands": [
                {"min": 6, "max": 9, "label": "haut"},
                {"min": 10, "max": 12, "label": "modere"},
                {"min": 13, "max": 14, "label": "leger"},
                {"min": 15, "max": 23, "label": "aucun"}
            ]
        }
    });

    let admission_core = serde_json::json!({
        "sections": [{
            "key": "identity",
            "label": "Admission",
            "fields": [
                {"key": "motif", "label": "Motif d'admission", "type": "text", "required": true},
                {"key": "reference_medecin", "label": "Médecin référent", "type": "text"},
                {"key": "personne_contact", "label": "Personne à contacter", "type": "text"}
            ]
        }]
    });

    let admission_autisme = serde_json::json!({
        "sections": [{
            "key": "profil",
            "label": "Profil (fédération autisme)",
            "fields": [
                {"key": "capacites_communication", "label": "Communication", "type": "choice", "options": [
                    {"value": 1, "label": "Non verbale"},
                    {"value": 2, "label": "Peu fonctionnelle"},
                    {"value": 3, "label": "Fonctionnelle"}]},
                {"key": "declencheurs", "label": "Déclencheurs sensoriels connus", "type": "text"},
                {"key": "besoin_calme", "label": "Besoin d'environnement calme", "type": "boolean"}
            ]
        }]
    });

    let templates: [(&str, Option<&str>, &str, serde_json::Value); 3] = [
        (
            "diagramme_soins",
            None,
            "Diagramme de soins (Braden)",
            braden,
        ),
        ("admission", None, "Fiche d'admission", admission_core),
        (
            "admission",
            Some("autisme"),
            "Admission — fédération autisme",
            admission_autisme,
        ),
    ];

    for (code, industry, title, schema) in templates.iter() {
        sqlx::query(
            "INSERT INTO form_templates (id, code, version, industry, title, schema, status)
             VALUES ($1,$2,1,$3,$4,$5,'active')
             ON CONFLICT (id) DO NOTHING",
        )
        .bind(id(&format!(
            "formtpl:{code}:{}",
            industry.unwrap_or("core")
        )))
        .bind(code)
        .bind(industry)
        .bind(title)
        .bind(schema.clone())
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    }

    report.note(format!("{} form templates", templates.len()));
    Ok(())
}

// ---------------------------------------------------------------------------
// Users
// ---------------------------------------------------------------------------

/// (username, display name, password, role, unit scope codes)
///
/// The last four are the trades. They sit at the bottom of the base ladder on
/// purpose: a cook should read the ward board to know where the beds are, and
/// nothing more. What opens their own module is the grant below, not the ladder.
///
/// Every name starts with `demo-` on purpose. These accounts carry passwords
/// that are printed in the README and in the login screen; a username that
/// says `admin` and a username that says `demo-admin` are the same credential,
/// but only one of them tells an auditor, at a glance in the users list, which
/// accounts the installation is expected to replace and which are the hospital's
/// own. The prefix sorts them together, and it is what makes
/// `--no-demo-accounts` and the admin's cleanup pass a search rather than a
/// guess.
const USERS: [(&str, &str, &str, &str, &[&str]); 16] = [
    ("demo-admin", "Admin", "admin-libre-2026", "admin", &[]),
    (
        "demo-lit-manager",
        "Lit Manager",
        "beds-libre-2026",
        "bed_manager",
        &[],
    ),
    (
        "demo-car-coord",
        "Carla (Cardio)",
        "coordinator-libre-2026",
        "unit_coordinator",
        &["CAR", "MED"],
    ),
    (
        "demo-ped-coord",
        "Petra (Pédiatrie)",
        "coordinator-libre-2026",
        "unit_coordinator",
        &["PED"],
    ),
    (
        "demo-ger-coord",
        "Gerry (Gériatrie)",
        "coordinator-libre-2026",
        "unit_coordinator",
        &["GER"],
    ),
    (
        "demo-viewer",
        "Vue seule / View only",
        "viewer-libre-2026",
        "viewer",
        &[],
    ),
    (
        "demo-catering",
        "Cuisine / Catering",
        "cuisine-libre-2026",
        "viewer",
        &[],
    ),
    (
        "demo-cleaning",
        "Équipe Ménage",
        "menage-libre-2026",
        "viewer",
        &[],
    ),
    (
        "demo-driver",
        "Transport Sanitaire",
        "transport-libre-2026",
        "viewer",
        &[],
    ),
    (
        "demo-reception",
        "Accueil / Reception",
        "accueil-libre-2026",
        "viewer",
        &[],
    ),
    (
        "demo-tech",
        "Atelier Technique",
        "technique-libre-2026",
        "viewer",
        &[],
    ),
    (
        "demo-svc",
        "Services Hospitaliers",
        "services-libre-2026",
        "viewer",
        &[],
    ),
    // Hospital-wide on purpose. A crisis does not respect a ward boundary, and
    // a coordinator scoped to one unit who needs to trigger the plan for the
    // whole building would find the button and not be able to press it.
    (
        "demo-crisis",
        "Cellule de crise",
        "crise-libre-2026",
        "unit_coordinator",
        &[],
    ),
    // The two approval gates of the victim chain. Both hospital-wide on
    // purpose: a deviation raised in one ward can be approved by a
    // supervision officer standing in another, and the four-eyes rule is
    // about the person, not the location.
    (
        "demo-supervision",
        "Cellule Supervision",
        "supervision-libre-2026",
        "viewer",
        &[],
    ),
    (
        "demo-recoupement",
        "Cellule Recoupement",
        "recoupement-libre-2026",
        "viewer",
        &[],
    ),
    // The other half of the split inside the module: granted the module, but
    // not the `crisis_manager` role. This account can work the phone list and
    // read the surge, and cannot stand up a single bed. Without it the
    // read/write split is a claim in a comment rather than something a person
    // can log in and see.
    (
        "demo-recall",
        "Standard de rappel",
        "rappel-libre-2026",
        "viewer",
        &[],
    ),
];

/// (username, module id, module role, unit scope codes)
///
/// The other axis: which trade opens which module, and how far inside it.
/// Every module these point at is now built, so a grant is the difference
/// between a cook seeing the kitchen and a cook seeing a locked door — the
/// base ladder no longer decides it.
const MODULE_GRANTS: [(&str, &str, &str, &[&str]); 10] = [
    ("demo-catering", "repas", "catering", &[]),
    ("demo-cleaning", "hygiene", "housekeeping", &["PED", "GER"]),
    ("demo-driver", "transports", "crew", &[]),
    ("demo-reception", "visites", "reception", &[]),
    ("demo-tech", "materiel", "technician", &[]),
    ("demo-svc", "services", "service_provider", &[]),
    // The role string is load-bearing, not decorative: the write paths check
    // it by name rather than checking that a grant exists, so that someone
    // granted the module to work the recall list cannot stand up forty beds.
    ("demo-crisis", "plan-blanc", "crisis_manager", &[]),
    // Same module, different role, and the difference is the whole point.
    ("demo-recall", "plan-blanc", "recall_worker", &[]),
    // The two gates. Neither can activate a plan nor open a bed: they sign
    // off on other people's decisions, which is a different job — and the
    // write paths check these role strings by name, so a crisis_manager
    // cannot approve their own deviation and a supervisor cannot admit.
    ("demo-supervision", "plan-blanc", "supervision_approver", &[]),
    ("demo-recoupement", "plan-blanc", "recoupement_officer", &[]),
];

/// One line of the demo-account printout.
///
/// Derived from the same constants that are actually seeded. The printout used
/// to be its own hardcoded list of four accounts, which quietly kept saying
/// "four" after the trades were added — and the trades are precisely the
/// accounts worth showing, because they are the ones that demonstrate the
/// grant axis doing work the base ladder cannot.
#[derive(Debug)]
pub struct DemoAccount {
    pub username: &'static str,
    pub password: &'static str,
    pub base_role: &'static str,
    /// `(module, role)` when this account opens a module through a grant.
    pub grant: Option<(&'static str, &'static str)>,
}

pub fn demo_accounts() -> Vec<DemoAccount> {
    USERS
        .iter()
        .map(|row| {
            let (username, _display, password, role, _scope) = row;
            let grant = MODULE_GRANTS
                .iter()
                .find(|(granted_to, ..)| granted_to == username)
                .map(|(_, module, module_role, _)| (*module, *module_role));
            DemoAccount {
                username,
                password,
                base_role: role,
                grant,
            }
        })
        .collect()
}

async fn seed_users(pool: &PgPool, report: &mut SeedReport, active: bool) -> Result<(), String> {
    for (username, display, password, role, scope) in USERS.iter() {
        let uid = id(&format!("user:{username}"));
        let hash = crate::auth::hash_password(password)
            .map_err(|e| format!("could not hash the seed password: {}", e.message()))?;

        let scope_ids: Vec<Uuid> = scope.iter().map(|c| id(&format!("unit:{c}"))).collect();

        // `ON CONFLICT DO NOTHING` without naming a column on purpose. The ids
        // are derived from the usernames, so an installation renamed after the
        // fact — `admin` becoming `demo-admin` in place — has the row under a
        // different id than this list would compute. Resolving on any unique
        // violation (id or username) keeps a re-seed a no-op there instead of
        // an outage on the username constraint.
        sqlx::query(
            "INSERT INTO users (id, username, display_name, password_hash, role, locale, unit_scope, is_active)
             VALUES ($1,$2,$3,$4,$5,'fr',$6,$7) ON CONFLICT DO NOTHING",
        )
        .bind(uid)
        .bind(username)
        .bind(display)
        .bind(&hash)
        .bind(role)
        .bind(&scope_ids)
        .bind(active)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    }

    // Re-running a seed converges rather than re-inserting: an installation
    // that first seeded the demo logins and later decides it is going live has
    // every one of them switched off by the second run — `demo-admin` too.
    // That is the whole point of the prefix: after this there is no account
    // whose password ships in the README, and the only way in is an account
    // somebody in the hospital made. Deactivation is one-way by design; the
    // reverse direction has no path here, no path in the admin surface, and
    // is deliberately not automated. `ensure_real_admin` has already verified
    // a hospital administrator exists before this ever runs.
    if !active {
        sqlx::query("UPDATE users SET is_active = false WHERE username LIKE 'demo-%'")
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
    }

    report.note(format!(
        "{} accounts{}",
        USERS.len(),
        if active {
            String::new()
        } else {
            " (demo logins deactivated)".to_owned()
        }
    ));
    Ok(())
}

/// The ladder the demo logins are replaced by, checked before they go dark.
///
/// Switching off every `demo-*` account — `demo-admin` included — is only a
/// hardening step if the hospital can still open its own box. So the seed
/// looks for an active administrator whose name is not a demo name, and when
/// there is none it makes one, here, now, as part of the same decision that
/// closes the demo doors. The alternative — switch off first, discover the
/// lockout later — is the one failure mode of this feature that cannot be
/// fixed from outside, because the only outside is the login page.
///
/// The password is asked for interactively, and a run that cannot ask (no
/// terminal: a script, a CI job) says so and stops rather than inventing a
/// credential or accepting one on the command line where it would sit in a
/// shell history and a process list.
async fn ensure_real_admin(pool: &PgPool, report: &mut SeedReport) -> Result<(), String> {
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM users \
          WHERE is_active AND role = 'admin' AND username NOT LIKE 'demo-%')",
    )
    .fetch_one(pool)
    .await
    .map_err(|e| e.to_string())?;
    if exists {
        report.note("administrator outside the demo accounts present — demo logins can go dark");
        return Ok(());
    }

    let (username, password) = match (
        std::env::var("PM_ADMIN_USERNAME"),
        std::env::var("PM_ADMIN_PASSWORD"),
    ) {
        (Ok(u), Ok(p)) if !u.trim().is_empty() && !p.is_empty() => {
            (u.trim().to_lowercase(), p)
        }
        _ => {
            use std::io::{IsTerminal, Write};
            if !std::io::stdin().is_terminal() {
                return Err(
                    "this database has no administrator outside the demo accounts.\n\
                     Run the seed where you can answer a prompt, or set\n\
                     PM_ADMIN_USERNAME and PM_ADMIN_PASSWORD for an unattended run.\n\
                     Nothing was deactivated — the demo accounts are untouched."
                        .to_owned(),
                );
            }
            let ask = |prompt: &str| -> Result<String, String> {
                print!("{prompt}");
                std::io::stdout().flush().map_err(|e| e.to_string())?;
                let mut line = String::new();
                let n = std::io::stdin().read_line(&mut line).map_err(|e| e.to_string())?;
                if n == 0 {
                    return Err("input ended before an administrator was given".to_owned());
                }
                Ok(line.trim_end_matches(['\r', '\n']).to_owned())
            };
            println!(
                "\nNo account outside the demo logins can administer this installation.\n\
                 One is created now — it is the account you will sign in with once the\n\
                 demo accounts are switched off."
            );
            let name = ask("Administrator username: ")?;
            // The password echoes: this terminal is the operator's own, and a
            // silent line you cannot reread invites a typo that locks the one
            // account that matters. The prompt says so.
            let pass = ask("Password, at least 12 characters (echoed, not hidden): ")?;
            (name.trim().to_lowercase(), pass)
        }
    };

    let username = username.trim().to_lowercase();
    if username.is_empty() {
        return Err("the administrator username is required".to_owned());
    }
    if username.starts_with("demo-") {
        return Err(
            "the administrator username must not start with `demo-` — that prefix belongs to \
             the demo ladder and is refused in production"
                .to_owned(),
        );
    }
    if password.len() < 12 {
        return Err(
            "the password must be at least 12 characters — this account is the only way in"
                .to_owned(),
        );
    }

    let hash = crate::auth::hash_password(&password).map_err(|e| e.message().to_owned())?;
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO users (id, username, display_name, password_hash, role, locale, unit_scope, is_active)
         VALUES ($1,$2,$2,$3,'admin','fr','{}',true)",
    )
    .bind(id)
    .bind(&username)
    .bind(&hash)
    .execute(pool)
    .await
    .map_err(|e| match &e {
        sqlx::Error::Database(db) if db.message().contains("unique") => {
            format!("`{username}` is already taken — pick another name")
        }
        other => other.to_string(),
    })?;

    crate::audit::record(
        pool,
        None,
        "user.created",
        "user",
        Some(id),
        serde_json::json!({ "username": username, "role": "admin", "bootstrap": true }),
    )
    .await;

    report.note(format!(
        "created administrator `{username}` — the demo logins are no longer the way in"
    ));
    Ok(())
}

/// What the login screen may advertise.
///
/// The block of demo credentials on the sign-in page has to answer to the
/// same switch as the accounts themselves — otherwise `--no-demo-accounts`
/// removes the logins and leaves the front door still printed with their
/// passwords. Absent means on: an installation seeded before the switch
/// existed behaved that way, and a settings read must not change it by
/// missing.
pub const DEMO_ACCOUNTS_KEY: &str = "demo_accounts_enabled";

pub async fn demo_accounts_enabled(pool: &PgPool) -> sqlx::Result<bool> {
    let row: Option<(serde_json::Value,)> =
        sqlx::query_as("SELECT value FROM settings WHERE key = $1")
            .bind(DEMO_ACCOUNTS_KEY)
            .fetch_optional(pool)
            .await?;
    Ok(row
        .and_then(|(v,)| v.as_bool())
        .unwrap_or(true))
}

/// The one-way marker that turns this database into a production hospital.
///
/// Absent means demo-capable (an older install behaved that way). Once set it
/// is never cleared: no seed, no admin endpoint, no environment variable writes
/// it back to false. Demo accounts, demo data and the prospect/feedback
/// collection surface are all refused from then on.
pub const PRODUCTION_MODE_KEY: &str = "production_mode";

pub async fn production_mode(pool: &PgPool) -> sqlx::Result<bool> {
    let row: Option<(serde_json::Value,)> =
        sqlx::query_as("SELECT value FROM settings WHERE key = $1")
            .bind(PRODUCTION_MODE_KEY)
            .fetch_optional(pool)
            .await?;
    Ok(row.and_then(|(v,)| v.as_bool()).unwrap_or(false))
}

/// Switch this installation to production, once and for all.
///
/// What it does, in order:
///  1. refuses when the marker already exists (one-way, no second attempt);
///  2. makes sure a real administrator exists — one whose username does not
///     carry the `demo-` prefix — creating one from `PM_ADMIN_USERNAME` /
///     `PM_ADMIN_PASSWORD` (or an interactive prompt) with a password of at
///     least 12 characters if the database has none;
///  3. wipes the demo operational data (patients, stays, movements, module
///     demo rows, audit and sessions) and the prospect/feedback registry;
///  4. deletes every `demo-*` account and its module grants for good;
///  5. sets `demo_accounts_enabled=false` and writes `production_mode=true`.
///
/// Reference configuration (hospital, units, beds, bands, specialties, settings)
/// stays: production starts with a usable empty hospital and only the admin.
pub async fn promote_to_production(pool: &PgPool) -> Result<Vec<String>, String> {
    if production_mode(pool).await.map_err(|e| e.to_string())? {
        return Err(
            "this database is already in production mode; the demo → production switch is \
             one-way and cannot be repeated"
                .to_owned(),
        );
    }

    let mut report = SeedReport::default();
    ensure_real_admin(pool, &mut report).await?;

    // Operational demo rows, children before parents. Configuration tables are
    // left alone on purpose. `user_module_access` is not truncated: real users
    // keep their grants; only demo accounts lose theirs below.
    sqlx::query(
        "TRUNCATE movements, bed_blocks, bed_requests, bed_request_proposals,
                bed_request_events, patient_profile_tags, stays, patients,
                rounds, round_stops,
                hk_turnovers, hk_checklist_items, hk_turnover_checks, hk_turnover_blocks,
                assets, work_orders, maintenance_plans, inspections,
                meal_menus, meal_orders,
                vehicles, transport_requests,
                service_items, service_bookings, rental_loans,
                service_providers, provider_hours,
                visiting_hours, visits,
                pb_activations, pb_opened_beds, pb_room_expansions,
                pb_unit_targets, pb_recalls, pb_delegations, pb_journal,
                pb_destination_rules, pb_triage_records,
                pb_supervision_requests, pb_identity_corrections,
                pb_consultations, pb_consultation_acts,
                form_responses, sessions, audit_log, prospects, feedback
         RESTART IDENTITY CASCADE",
    )
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;

    sqlx::query(
        "DELETE FROM user_module_access
          WHERE user_id IN (SELECT id FROM users WHERE username LIKE 'demo-%')",
    )
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;

    sqlx::query("DELETE FROM users WHERE username LIKE 'demo-%'")
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;

    seed_demo_flag(pool, false, &mut report).await?;

    let sql = "INSERT INTO settings (key, value, updated_at) VALUES ($1, $2, now())
               ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value, updated_at = now()";
    sqlx::query(sql)
        .bind(PRODUCTION_MODE_KEY)
        .bind(serde_json::json!(true))
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    sqlx::query(sql)
        .bind("production_promoted_at")
        .bind(serde_json::json!(chrono::Utc::now().to_rfc3339()))
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;

    report.note(
        "production mode set for good: demo accounts and data removed, prospect collection \
         disabled"
            .to_owned(),
    );
    Ok(report.lines)
}

async fn seed_demo_flag(
    pool: &PgPool,
    enabled: bool,
    report: &mut SeedReport,
) -> Result<(), String> {
    // One-way like the accounts themselves. A plain seed — someone refreshing
    // reference data six months later, forgetting the flag — must not silently
    // re-advertise credentials whose accounts are dead. Turning the switch off
    // is a decision; turning it back on is not something a forgotten flag does
    // by accident, it is done by writing the settings row by hand or by a
    // future admin surface, where somebody means it.
    let sql = if enabled {
        "INSERT INTO settings (key, value, updated_at) VALUES ($1, $2, now())
         ON CONFLICT (key) DO NOTHING"
    } else {
        "INSERT INTO settings (key, value, updated_at) VALUES ($1, $2, now())
         ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value, updated_at = now()"
    };
    sqlx::query(sql)
        .bind(DEMO_ACCOUNTS_KEY)
        .bind(serde_json::json!(enabled))
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    report.note(format!(
        "demo accounts {}",
        if enabled { "enabled" } else { "deactivated for good" }
    ));
    Ok(())
}

/// One account created for a hosted-demo tenant, ready to be emailed.
///
/// The password exists only here and in the tenant database's hash; the
/// registry never stores it, so this struct is the single place the clear text
/// is carried, straight into the email and no further.
#[derive(Debug, Clone)]
pub struct TenantSeedAccount {
    /// Deterministic id, so grants and scene actors resolve without a lookup.
    pub id: Uuid,
    pub username: String,
    pub password: String,
    #[allow(dead_code)]
    pub display_name: String,
    pub role: String,
    /// `(module, module_role)` when the account opens a module through a grant.
    pub grant: Option<(String, String)>,
}

/// Seed a freshly created hosted-demo tenant database.
///
/// This is the demo seed with three differences that matter for a hosted
/// tenant: the hospital carries the prospect's own name, every account is
/// generated per hospital (never the shipped `demo-*` names, whose passwords
/// are public), and the demo-advertising flag is switched off so the tenant's
/// login screen never prints credentials. Reference configuration and the demo
/// patients/stays/plan-blanc scene are identical to the local demo run, so a
/// prospect sees exactly what the shipped demo shows.
pub async fn seed_tenant(
    pool: &PgPool,
    hospital_name: &str,
    slug: &str,
    locale: &str,
) -> Result<Vec<TenantSeedAccount>, String> {
    let mut report = SeedReport::default();

    seed_hospital(pool, &mut report).await?;
    // The hospital row is the display name everywhere the app reads it, so the
    // prospect's own name lands here rather than in a branding override.
    sqlx::query("UPDATE hospitals SET name = $1 WHERE id = $2")
        .bind(hospital_name)
        .bind(id("hospital:centre-hospitalier"))
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;

    seed_specialties(pool, &mut report).await?;
    seed_bands(pool, &mut report).await?;
    seed_profile_tags(pool, &mut report).await?;
    seed_compatibility(pool, &mut report).await?;
    seed_reason_codes(pool, &mut report).await?;
    seed_settings(pool, &mut report).await?;
    seed_structure(pool, &mut report).await?;
    seed_crisis_structure(pool, &mut report).await?;

    let locale = normalize_tenant_locale(locale);
    let accounts = seed_tenant_users(pool, slug, &locale).await?;
    seed_tenant_module_access(pool, &accounts).await?;
    seed_module_reference(pool, &mut report).await?;
    seed_form_templates(pool, &mut report).await?;
    // A hosted tenant is a demo, but its login screen must never advertise
    // credentials: they went out by email, one per hospital.
    seed_demo_flag(pool, false, &mut report).await?;

    seed_patients(pool, &mut report).await?;
    seed_pb_pool(pool, &mut report).await?;
    seed_stays(pool, &mut report).await?;
    seed_tenant_crisis_demo(pool, &mut report, &accounts).await?;

    Ok(accounts)
}

fn normalize_tenant_locale(locale: &str) -> String {
    let l = locale.trim().to_lowercase();
    if matches!(l.as_str(), "fr" | "en" | "de" | "es" | "it" | "nl" | "pl") {
        l
    } else {
        "fr".to_owned()
    }
}

/// The generated account set for one tenant.
///
/// Same ladder as the shipped demo — admin, bed manager, unit coordinators,
/// viewer, the trades, and the plan-blanc gates — but every username carries
/// the tenant slug and every password is fresh from the OS RNG, so no two
/// hospitals share a credential and none matches a password printed in a
/// README.
struct PlannedTenantAccount {
    username: String,
    password: String,
    display_name: String,
    uid: Uuid,
    role: String,
    scope_ids: Vec<Uuid>,
    grant: Option<(String, String)>,
}

fn plan_tenant_accounts(slug: &str) -> Vec<PlannedTenantAccount> {
    USERS
        .iter()
        .map(|(demo_username, display, _password, role, scope)| {
            let suffix = demo_username.strip_prefix("demo-").unwrap_or(demo_username);
            let username = format!("{slug}-{suffix}");
            let password = generate_tenant_password();
            let uid = id(&format!("tenant:{slug}:user:{suffix}"));
            let scope_ids: Vec<Uuid> = scope.iter().map(|c| id(&format!("unit:{c}"))).collect();
            let grant = MODULE_GRANTS
                .iter()
                .find(|(granted_to, ..)| granted_to == demo_username)
                .map(|(_, module, module_role, _)| {
                    (module.to_string(), module_role.to_string())
                });
            PlannedTenantAccount {
                username,
                password,
                display_name: display.to_string(),
                uid,
                role: role.to_string(),
                scope_ids,
                grant,
            }
        })
        .collect()
}

/// Hash every generated password in parallel.
///
/// Argon2id costs about a second per password at the recommended profile, and
/// a tenant carries sixteen accounts: hashing them one after another made a
/// demo request wait roughly eighteen seconds before the email could be built.
/// Independent blocking tasks hash them concurrently, so provisioning finishes
/// in a fraction of that time while each password keeps the full cost.
async fn hash_tenant_passwords(planned: &[PlannedTenantAccount]) -> Result<Vec<String>, String> {
    let mut handles = Vec::with_capacity(planned.len());
    for p in planned {
        let password = p.password.clone();
        handles.push(tokio::task::spawn_blocking(move || {
            crate::auth::hash_password(&password)
                .map_err(|e| format!("could not hash the tenant password: {}", e.message()))
        }));
    }
    let mut hashes = Vec::with_capacity(handles.len());
    for handle in handles {
        let result = handle
            .await
            .map_err(|e| format!("password hashing task failed: {e}"))?;
        hashes.push(result?);
    }
    Ok(hashes)
}

async fn seed_tenant_users(
    pool: &PgPool,
    slug: &str,
    locale: &str,
) -> Result<Vec<TenantSeedAccount>, String> {
    let planned = plan_tenant_accounts(slug);
    let hashes = hash_tenant_passwords(&planned).await?;
    let mut accounts = Vec::with_capacity(planned.len());
    for (p, hash) in planned.into_iter().zip(hashes) {
        sqlx::query(
            "INSERT INTO users (id, username, display_name, password_hash, role, locale, unit_scope, is_active)
             VALUES ($1,$2,$3,$4,$5,$6,$7,true) ON CONFLICT DO NOTHING",
        )
        .bind(p.uid)
        .bind(&p.username)
        .bind(&p.display_name)
        .bind(&hash)
        .bind(&p.role)
        .bind(locale)
        .bind(&p.scope_ids)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
        accounts.push(TenantSeedAccount {
            id: p.uid,
            username: p.username,
            password: p.password,
            display_name: p.display_name,
            role: p.role,
            grant: p.grant,
        });
    }
    Ok(accounts)
}

/// Rotate every generated account password in a tenant database and return the
/// fresh credentials, for the admin resend action on a failed credential email.
///
/// Credentials are never stored on the server, so "resend" cannot repeat the
/// same passwords: it mints a new set, writes only their hashes to the tenant,
/// and returns the plaintext solely to build the email. All accounts are
/// checked to exist before hashing, and every hash is written inside one
/// transaction, so a failure never leaves some accounts on new passwords and
/// some on old ones.
pub async fn regenerate_tenant_credentials(
    pool: &PgPool,
    slug: &str,
) -> Result<Vec<TenantSeedAccount>, String> {
    let planned = plan_tenant_accounts(slug);
    for p in &planned {
        let exists: Option<(i32,)> =
            sqlx::query_as("SELECT 1 FROM users WHERE username = $1")
                .bind(&p.username)
                .fetch_optional(pool)
                .await
                .map_err(|e| format!("could not check tenant account {}: {e}", p.username))?;
        if exists.is_none() {
            return Err(format!(
                "tenant account `{}` is missing; the demo database is not intact",
                p.username
            ));
        }
    }
    let hashes = hash_tenant_passwords(&planned).await?;
    let mut tx = pool
        .begin()
        .await
        .map_err(|e| format!("could not begin credential rotation: {e}"))?;
    let mut accounts = Vec::with_capacity(planned.len());
    for (p, hash) in planned.into_iter().zip(hashes) {
        let updated = sqlx::query("UPDATE users SET password_hash = $2 WHERE username = $1")
            .bind(&p.username)
            .bind(&hash)
            .execute(&mut *tx)
            .await
            .map_err(|e| format!("could not rotate tenant account {}: {e}", p.username))?;
        if updated.rows_affected() != 1 {
            return Err(format!(
                "tenant account `{}` could not be updated",
                p.username
            ));
        }
        accounts.push(TenantSeedAccount {
            id: p.uid,
            username: p.username,
            password: p.password,
            display_name: p.display_name,
            role: p.role,
            grant: p.grant,
        });
    }
    tx.commit()
        .await
        .map_err(|e| format!("could not commit credential rotation: {e}"))?;
    Ok(accounts)
}

/// Module grants for the generated tenant accounts.
///
/// Mirrors [`seed_module_access`] but resolves every id from the accounts this
/// tenant just created, and hands the grants to the generated admin rather than
/// the shipped `demo-admin` (which does not exist here).
async fn seed_tenant_module_access(
    pool: &PgPool,
    accounts: &[TenantSeedAccount],
) -> Result<(), String> {
    let admin = accounts
        .iter()
        .find(|a| a.role == "admin")
        .map(|a| a.id)
        .ok_or("tenant seed produced no admin account")?;

    for account in accounts {
        let Some((module, module_role)) = account.grant.as_ref() else {
            continue;
        };
        sqlx::query(
            "INSERT INTO user_module_access (user_id, module_id, role, unit_scope, granted_by)
             VALUES ($1,$2,$3,$4,$5)
             ON CONFLICT (user_id, module_id)
             DO UPDATE SET role = EXCLUDED.role, unit_scope = EXCLUDED.unit_scope",
        )
        .bind(account.id)
        .bind(module)
        .bind(module_role)
        .bind(Vec::<Uuid>::new())
        .bind(admin)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// The plan-blanc scene for a tenant, with its actors from the generated set.
async fn seed_tenant_crisis_demo(
    pool: &PgPool,
    report: &mut SeedReport,
    accounts: &[TenantSeedAccount],
) -> Result<(), String> {
    let find = |module_role: &str| {
        accounts
            .iter()
            .find(|a| {
                a.grant
                    .as_ref()
                    .map(|(m, r)| m == "plan-blanc" && r == module_role)
                    .unwrap_or(false)
            })
            .map(|a| a.id)
    };
    let crisis = find("crisis_manager");
    let recall_worker = find("recall_worker");
    let recoupeur = find("recoupement_officer");
    seed_pb_crisis_demo_with(pool, report, crisis, recall_worker, recoupeur).await
}

/// A fresh password for a tenant account.
///
/// Unambiguous alphabet (no `0/O`, `1/l/I`) because it is read off a screen and
/// typed by hand at a ward terminal.
fn generate_tenant_password() -> String {
    const ALPHABET: &[u8] =
        b"abcdefghjkmnpqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut buf = [0u8; 14];
    getrandom::fill(&mut buf).expect("the operating system random source failed");
    buf.iter().map(|b| ALPHABET[(*b as usize) % ALPHABET.len()] as char).collect()
}

/// The module axis. Re-running refreshes the grants rather than leaving stale
/// ones behind, because a seed is how a site is brought up to date.
async fn seed_module_access(pool: &PgPool, report: &mut SeedReport) -> Result<(), String> {
    // The granting hand, read back rather than recomputed. `seed_users` has
    // just run, so the account exists — but on an installation renamed after
    // the fact its id is not the one the seed namespace would derive from the
    // name. `granted_by` is a foreign key into `users`, so binding a derived
    // id that no row carries would fail the insert exactly where the lookup
    // cannot.
    let admin: Option<Uuid> = sqlx::query_scalar("SELECT id FROM users WHERE username = 'demo-admin'")
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?;
    let admin = admin.unwrap_or_else(|| id("user:demo-admin"));
    for (username, module, role, scope) in MODULE_GRANTS.iter() {
        let scope_ids: Vec<Uuid> = scope.iter().map(|c| id(&format!("unit:{c}"))).collect();
        // The same read-back the admin got above, now for the grantee: an
        // installation renamed after the fact (`crisis` becoming `demo-crisis`
        // in place) carries the row under the id the old name derived, and
        // `user_id` is a foreign key — binding the id this list would compute
        // is an FK violation, not a conflict.
        let existing: Option<Uuid> = sqlx::query_scalar("SELECT id FROM users WHERE username = $1")
            .bind(*username)
            .fetch_optional(pool)
            .await
            .map_err(|e| e.to_string())?;
        let user_id = existing.unwrap_or_else(|| id(&format!("user:{username}")));
        sqlx::query(
            "INSERT INTO user_module_access (user_id, module_id, role, unit_scope, granted_by)
             VALUES ($1,$2,$3,$4,$5)
             ON CONFLICT (user_id, module_id)
             DO UPDATE SET role = EXCLUDED.role, unit_scope = EXCLUDED.unit_scope",
        )
        .bind(user_id)
        .bind(module)
        .bind(role)
        .bind(&scope_ids)
        .bind(admin)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    }
    report.note(format!("{} module grants", MODULE_GRANTS.len()));
    Ok(())
}

// ---------------------------------------------------------------------------
// Phase C reference data
// ---------------------------------------------------------------------------

/// Everything the six modules need to be usable the day they are switched on.
///
/// Without this the modules open onto empty tables and read as broken: a cleaning
/// crew with no checklist to tick, a kitchen with nothing to cook against, a
/// front desk with no visiting hours to quote. All of it is idempotent — a
/// re-run refreshes the reference rows instead of duplicating them, because a
/// seed is how a live site is brought up to date.
async fn seed_module_reference(pool: &PgPool, report: &mut SeedReport) -> Result<(), String> {
    seed_bed_assets(pool, report).await?;
    seed_checklists(pool, report).await?;
    seed_rental_pool(pool, report).await?;
    seed_service_catalog(pool, report).await?;
    seed_providers(pool, report).await?;
    seed_fleet(pool, report).await?;
    seed_visiting_hours(pool, report).await?;
    seed_menus(pool, report).await?;
    seed_maintenance_plans(pool, report).await?;
    Ok(())
}

/// A week of menus, one row per unit/meal/day.
///
/// The kitchen queue aggregates against `meal_menus`, so without rows here the
/// catering module opens onto an empty board and looks broken rather than
/// unused. Titles rotate through a small set so the aggregation is visible:
/// two wards serving the same dish collapse into one line the cook can pick up.
///
/// (title, options) — options are the regime codes a patient can be ordered on.
const MENU_TEMPLATES: &[(&str, &[&str])] = &[
    (
        "Potage, poulet riz, compote",
        &["standard", "vegetarian", "low_salt"],
    ),
    ("Quiche et salade, yaourt", &["standard", "vegetarian"]),
    (
        "Poisson légumes, fromage",
        &["standard", "low_salt", "diabetic"],
    ),
    (
        "Potage, omelette, pommes de terre",
        &["standard", "vegetarian", "pureed"],
    ),
    ("Boeuf carottes, riz", &["standard", "low_salt", "diabetic"]),
    (
        "Potage, pâtes sauce tomate",
        &["standard", "vegetarian", "pureed"],
    ),
];

/// Le souper : le plateau du soir, plus léger que le déjeuner.
///
/// Kept as its own set rather than folded into the rotation above, so a cook
/// reading a supper line is not left deciding whether "Boeuf carottes" at 20h
/// is a mistake. Same aggregation behaviour, plausible content.
const SUPPER_TEMPLATES: &[(&str, &[&str])] = &[
    ("Potage, jambon beurre, yaourt", &["standard", "vegetarian"]),
    (
        "Omelette, purée, fromage blanc",
        &["standard", "vegetarian", "pureed"],
    ),
    ("Salade composée, pain, compote", &["standard", "low_salt"]),
];

/// (code, label) for the regime options above.
const MEAL_OPTIONS: &[(&str, &str)] = &[
    ("standard", "Standard"),
    ("vegetarian", "Végétarien / Vegetarian"),
    ("low_salt", "Sans sel / Low salt"),
    ("diabetic", "Pour diabétique / Diabetic"),
    ("pureed", "Mixé / Pureed"),
];

/// The four meals the domain carries.
///
/// This list was three for a long time while `Meal`, the migration's CHECK and
/// `valid_meal` all carried four. The gap was not cosmetic: `defaultMeal()`
/// opens the orders screen on `supper` after 19:00, so every evening the ward
/// found 23 rows reading "Pas de menu" and a bulk choice box that opened onto
/// nothing. A missing row here is indistinguishable from a broken screen.
const MEALS: [&str; 4] = ["breakfast", "lunch", "dinner", "supper"];

/// Regimes certain wards always carry, on top of the day's template.
///
/// The rotation above deliberately gives every ward the same dish on a given
/// day so the kitchen can pick up one line for several units. That also made
/// every unit's *option* list identical, which quietly disabled the one place
/// that has to reason about differing wards: the bulk order box, where the
/// intersection of the selected units' regimes equals the union everywhere,
/// so the exclusion logic never fired on real data.
///
/// These extras keep the shared dishes and vary the regimes, which is what a
/// hospital actually looks like — a geriatric ward that always has mixé on
/// hand, an oncology ward that carries both.
const UNIT_EXTRA_OPTIONS: &[(&str, &[&str])] = &[
    ("GER", &["pureed"]),
    ("OBST", &["low_salt"]),
    ("ONCO", &["pureed", "low_salt"]),
];

async fn seed_menus(pool: &PgPool, report: &mut SeedReport) -> Result<(), String> {
    let units: Vec<(Uuid, String)> = sqlx::query_as("SELECT id, code FROM units ORDER BY code")
        .fetch_all(pool)
        .await
        .map_err(|e| e.to_string())?;

    let today = chrono::Utc::now().date_naive();
    let mut n = 0;
    for day_offset in 0..7i64 {
        let Some(day) = today.checked_add_days(chrono::Days::new(day_offset as u64)) else {
            continue;
        };
        for (unit_id, code) in &units {
            for (meal_idx, meal) in MEALS.iter().enumerate() {
                // Rotating on the day keeps a ward's four meals distinct while
                // still lining the same dish up across wards for aggregation.
                let templates = if *meal == "supper" {
                    SUPPER_TEMPLATES
                } else {
                    MENU_TEMPLATES
                };
                let ti = (day_offset as usize + meal_idx) % templates.len();
                let (title, option_codes) = templates[ti];
                let mut want: Vec<&str> = option_codes.to_vec();
                if let Some((_, extras)) =
                    UNIT_EXTRA_OPTIONS.iter().find(|(c, _)| *c == code.as_str())
                {
                    for extra in *extras {
                        if !want.contains(extra) {
                            want.push(extra);
                        }
                    }
                }
                let options: Vec<serde_json::Value> =
                    want.iter()
                        .filter_map(|code| {
                            MEAL_OPTIONS.iter().find(|(c, _)| c == code).map(
                                |(_, label)| serde_json::json!({ "code": code, "label": label }),
                            )
                        })
                        .collect();

                sqlx::query(
                    "INSERT INTO meal_menus (id, menu_date, meal, unit_id, title, options, is_active)
                     VALUES ($1,$2,$3,$4,$5,$6,true)
                     ON CONFLICT (menu_date, meal, unit_id)
                     DO UPDATE SET title = EXCLUDED.title, options = EXCLUDED.options",
                )
                .bind(id(&format!("menu:{day}:{meal}:{unit_id}")))
                .bind(day)
                .bind(meal)
                .bind(unit_id)
                .bind(title)
                .bind(serde_json::Value::Array(options))
                .execute(pool)
                .await
                .map_err(|e| e.to_string())?;
                n += 1;
            }
        }
    }
    report.note(format!("{} menus (7 days)", n));
    Ok(())
}

/// One asset per bed, matching the migration's convention exactly.
///
/// The migration backfills beds that already exist when it runs, which on a
/// fresh database is none of them — the beds are created later, by this same
/// seed. So the seed has to do the same insert. Both derive the asset id from
/// the bed id with the same `md5` expression, so whichever runs second finds the
/// row already there and does nothing.
async fn seed_bed_assets(pool: &PgPool, report: &mut SeedReport) -> Result<(), String> {
    let res = sqlx::query(
        "INSERT INTO assets (id, kind, label, bed_id, unit_id, room_id, status)
         SELECT md5('pm.asset.bed:' || b.id)::uuid, 'bed', b.label, b.id, r.unit_id, r.id,
                'in_service'
           FROM beds b
           JOIN rooms r ON r.id = b.room_id
         ON CONFLICT (id) DO NOTHING",
    )
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;

    report.note(format!("{} bed assets", res.rows_affected()));
    Ok(())
}

/// (kind, code, label, required, sort)
///
/// Bilingual labels because the crew and the audit trail are read by both, and a
/// checklist that only one of them can read is a checklist that gets skipped.
const CHECKLISTS: &[(&str, &str, &str, bool, i32)] = &[
    (
        "standard",
        "surfaces",
        "Surfaces désinfectées / Surfaces disinfected",
        true,
        10,
    ),
    ("standard", "bed_make", "Lit refait / Bed remade", true, 20),
    (
        "standard",
        "bathroom",
        "Salle de bain nettoyée / Bathroom cleaned",
        true,
        30,
    ),
    ("standard", "floors", "Sols lavés / Floors mopped", true, 40),
    (
        "standard",
        "waste",
        "Déchets évacués / Waste emptied",
        true,
        50,
    ),
    (
        "standard",
        "supplies",
        "Consommables réapprovisionnés / Supplies restocked",
        false,
        60,
    ),
    (
        "terminal",
        "strip",
        "Tout retiré / Everything stripped",
        true,
        10,
    ),
    (
        "terminal",
        "disinfect",
        "Désinfection complète / Full disinfection",
        true,
        20,
    ),
    (
        "terminal",
        "mattress",
        "Matelas traité / Mattress treated",
        true,
        30,
    ),
    (
        "terminal",
        "equipment",
        "Matériel désinfecté / Equipment disinfected",
        true,
        40,
    ),
    (
        "terminal",
        "bathroom",
        "Salle de bain désinfectée / Bathroom disinfected",
        true,
        50,
    ),
    ("terminal", "ventilate", "Aération / Ventilated", false, 60),
    (
        "terminal",
        "control_line",
        "Ligne de contrôle vérifiée / Control line checked",
        true,
        70,
    ),
    // A discharge turnover used to have no template at all: `cleaned` could
    // then be signed with nothing ticked, which is precisely the "it probably
    // got cleaned" bed this module exists to prevent. `scheduled` likewise.
    // Kinds share item codes where the work is the same, so a crew moving
    // between job types reads the same words.
    (
        "discharge",
        "linen",
        "Linge sale mis en sac / Soiled linen bagged",
        true,
        10,
    ),
    (
        "discharge",
        "surfaces",
        "Surfaces désinfectées / Surfaces disinfected",
        true,
        20,
    ),
    ("discharge", "bed_make", "Lit refait / Bed remade", true, 30),
    (
        "discharge",
        "bathroom",
        "Salle de bain nettoyée / Bathroom cleaned",
        true,
        40,
    ),
    (
        "discharge",
        "floors",
        "Sols lavés / Floors mopped",
        true,
        50,
    ),
    (
        "discharge",
        "waste",
        "Déchets évacués / Waste emptied",
        true,
        60,
    ),
    (
        "discharge",
        "supplies",
        "Consommables réapprovisionnés / Supplies restocked",
        false,
        70,
    ),
    (
        "scheduled",
        "surfaces",
        "Surfaces dépoussiérées / Surfaces dusted",
        true,
        10,
    ),
    (
        "scheduled",
        "bathroom",
        "Salle de bain nettoyée / Bathroom cleaned",
        true,
        20,
    ),
    (
        "scheduled",
        "floors",
        "Sols lavés / Floors mopped",
        true,
        30,
    ),
    ("scheduled", "ventilate", "Aération / Ventilated", false, 40),
    (
        "scheduled",
        "waste",
        "Déchets évacués / Waste emptied",
        false,
        50,
    ),
];

async fn seed_checklists(pool: &PgPool, report: &mut SeedReport) -> Result<(), String> {
    let mut n = 0;
    for (kind, code, label, required, sort) in CHECKLISTS.iter() {
        sqlx::query(
            "INSERT INTO hk_checklist_items (id, kind, code, label, required, sort_order)
             VALUES ($1,$2,$3,$4,$5,$6)
             ON CONFLICT (kind, code)
             DO UPDATE SET label = EXCLUDED.label, required = EXCLUDED.required,
                         sort_order = EXCLUDED.sort_order",
        )
        .bind(id(&format!("hkcheck:{kind}:{code}")))
        .bind(kind)
        .bind(code)
        .bind(label)
        .bind(required)
        .bind(sort)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
        n += 1;
    }
    report.note(format!("{} checklist items", n));
    Ok(())
}

/// The rentable pool: real things that can be lent out.
///
/// Deliberately unlocated (`unit_id` null) — they are in storage until somebody
/// takes one to a room. A rentable asset with a stored location would be a
/// fridge that is simultaneously in the storeroom and in room 214.
///
/// (kind, label, rentable)
const RENTAL_POOL: &[(&str, &str)] = &[
    ("tv", "TV-101"),
    ("tv", "TV-102"),
    ("tv", "TV-103"),
    ("fridge", "FRG-01"),
    ("fridge", "FRG-02"),
    ("microwave", "MIC-01"),
    ("wheelchair", "WR-01"),
    ("wheelchair", "WR-02"),
    ("bz_companion", "BZ-01"),
    ("bz_companion", "BZ-02"),
];

async fn seed_rental_pool(pool: &PgPool, report: &mut SeedReport) -> Result<(), String> {
    let mut n = 0;
    for (kind, label) in RENTAL_POOL.iter() {
        sqlx::query(
            "INSERT INTO assets (id, kind, label, status, rentable)
             VALUES ($1,$2,$3,'in_service',true)
             ON CONFLICT (id) DO UPDATE SET kind = EXCLUDED.kind, rentable = true",
        )
        .bind(id(&format!("asset:{label}")))
        .bind(kind)
        .bind(label)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
        n += 1;
    }
    report.note(format!("{} rentable assets", n));
    Ok(())
}

/// (code, label, category, provider, duration_min)
const SERVICES: &[(&str, &str, &str, &str, i32)] = &[
    (
        "hairdresser",
        "Coiffeur / Hairdresser",
        "grooming",
        "external",
        45,
    ),
    (
        "podiatrist",
        "Pédicure-podologue / Podiatrist",
        "grooming",
        "external",
        30,
    ),
    (
        "manicure",
        "Manucure / Manicure",
        "grooming",
        "external",
        30,
    ),
    (
        "chaplain",
        "Aumônerie / Chaplain",
        "wellness",
        "internal",
        30,
    ),
    (
        "volunteer",
        "Visite de bénévole / Volunteer visit",
        "wellness",
        "external",
        60,
    ),
    (
        "tv",
        "Télévision (location) / TV rental",
        "rental",
        "internal",
        0,
    ),
    (
        "fridge",
        "Réfrigérateur (location) / Fridge rental",
        "rental",
        "internal",
        0,
    ),
    (
        "microwave",
        "Micro-ondes (prêt) / Microwave loan",
        "rental",
        "internal",
        0,
    ),
    (
        "wheelchair",
        "Fauteuil roulant (prêt) / Wheelchair loan",
        "rental",
        "internal",
        0,
    ),
    (
        "companion_bed",
        "Lit d'accompagnant (prêt) / Companion bed",
        "rental",
        "internal",
        0,
    ),
];

async fn seed_service_catalog(pool: &PgPool, report: &mut SeedReport) -> Result<(), String> {
    let mut n = 0;
    for (code, label, category, provider, duration) in SERVICES.iter() {
        sqlx::query(
            "INSERT INTO service_items (id, code, label, category, provider, duration_min, is_active)
             VALUES ($1,$2,$3,$4,$5,$6,true)
             ON CONFLICT (code)
             DO UPDATE SET label = EXCLUDED.label, category = EXCLUDED.category,
                         provider = EXCLUDED.provider, duration_min = EXCLUDED.duration_min,
                         is_active = true",
        )
        .bind(id(&format!("svc:{code}")))
        .bind(code)
        .bind(label)
        .bind(category)
        .bind(provider)
        .bind(duration)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
        n += 1;
    }
    report.note(format!("{} service items", n));
    Ok(())
}

/// (key, name, kind, contact, delivered catalogue codes, weekly window)
///
/// Windows are `(day_of_week, starts, ends, max_appointments)` with Monday = 0.
/// The mix is deliberate: a weekday-only barber with a short Friday, a podiatrist
/// with one afternoon a week, and a chaplain who is always reachable. That is
/// what a real week looks like, and it is what makes the planning grid say
/// something — a uniform seven-day window would make every cell identical.
const PROVIDERS: &[(&str, &str, &str, &str, &[&str], &[(i32, &str, &str, i32)])] = &[
    (
        "belle-rive",
        "Coiffure Belle Rive",
        "external",
        "03 83 12 45 67",
        &["hairdresser"],
        &[
            (0, "08:00", "16:00", 5),
            (1, "08:00", "16:00", 5),
            (2, "08:00", "16:00", 5),
            (3, "08:00", "16:00", 5),
            (4, "08:00", "12:00", 3),
        ],
    ),
    (
        "institut-manou",
        "Institut Manou",
        "external",
        "03 83 98 76 54",
        &["manicure"],
        &[(1, "09:00", "15:00", 6), (3, "09:00", "15:00", 6)],
    ),
    (
        "podologie-est",
        "Cabinet de Podologie Est",
        "external",
        "03 83 22 11 33",
        &["podiatrist"],
        &[(2, "10:00", "14:00", 4)],
    ),
    (
        "aumonerie-central",
        "Aumônerie du Centre Hospitalier",
        "internal",
        "poste 4021",
        &["chaplain"],
        &[
            (0, "08:00", "20:00", 8),
            (1, "08:00", "20:00", 8),
            (2, "08:00", "20:00", 8),
            (3, "08:00", "20:00", 8),
            (4, "08:00", "20:00", 8),
            (5, "09:00", "18:00", 6),
            (6, "09:00", "18:00", 6),
        ],
    ),
    (
        "benevoles-esperance",
        "Bénévoles Espérance",
        "external",
        "benevoles@esperance.asso",
        &["volunteer"],
        &[
            (0, "14:00", "18:00", 10),
            (2, "14:00", "18:00", 10),
            (4, "14:00", "18:00", 10),
        ],
    ),
];

async fn seed_providers(pool: &PgPool, report: &mut SeedReport) -> Result<(), String> {
    let mut n = 0;
    for (key, name, kind, contact, codes, hours) in PROVIDERS.iter() {
        let pid = id(&format!("svcprov:{key}"));
        sqlx::query(
            "INSERT INTO service_providers (id, name, kind, contact, is_active)
             VALUES ($1,$2,$3,$4,true)
             ON CONFLICT (lower(name))
             DO UPDATE SET kind = EXCLUDED.kind, contact = EXCLUDED.contact, is_active = true",
        )
        .bind(pid)
        .bind(name)
        .bind(kind)
        .bind(contact)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;

        for code in codes.iter() {
            sqlx::query(
                "UPDATE service_items SET provider_id = $1
                  WHERE code = $2 AND category <> 'rental'",
            )
            .bind(pid)
            .bind(code)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
        }

        for (dow, starts, ends, max) in hours.iter() {
            sqlx::query(
                "INSERT INTO provider_hours (id, provider_id, day_of_week, starts, ends, max_appts)
                 VALUES ($1,$2,$3,$4,$5,$6)
                 ON CONFLICT (provider_id, day_of_week)
                 DO UPDATE SET starts = EXCLUDED.starts, ends = EXCLUDED.ends,
                             max_appts = EXCLUDED.max_appts",
            )
            .bind(id(&format!("svcprov:{key}:{dow}")))
            .bind(pid)
            .bind(*dow)
            .bind(*starts)
            .bind(*ends)
            .bind(*max)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
        }
        n += 1;
    }
    report.note(format!("{} providers", n));
    Ok(())
}

/// (label, kind, seats)
const VEHICLES: &[(&str, &str, i32)] = &[
    ("Van 1", "van", 4),
    ("Van 2", "van", 6),
    ("Bus fauteuils / Wheelchair bus", "wheelchair_bus", 8),
    ("Ambulance A", "ambulance", 3),
];

async fn seed_fleet(pool: &PgPool, report: &mut SeedReport) -> Result<(), String> {
    let mut n = 0;
    for (label, kind, seats) in VEHICLES.iter() {
        sqlx::query(
            "INSERT INTO vehicles (id, label, kind, seats, is_active)
             VALUES ($1,$2,$3,$4,true)
             ON CONFLICT (label)
             DO UPDATE SET kind = EXCLUDED.kind, seats = EXCLUDED.seats, is_active = true",
        )
        .bind(id(&format!("vehicle:{label}")))
        .bind(label)
        .bind(kind)
        .bind(seats)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
        n += 1;
    }
    report.note(format!("{} vehicles", n));
    Ok(())
}

/// Opening hours for every unit: weekday afternoons, longer at the weekend.
///
/// Seeded for all units rather than a sample because the lobby board groups by
/// unit and a unit with no rows reads as *closed*, which is the one wrong answer
/// that gets a visitor turned away from a parent on paediatrics.
///
/// (day_of_week, starts, ends, max_visitors) — Monday = 0
const HOUR_PATTERN: [(i16, &str, &str, i32); 7] = [
    (0, "14:00", "19:00", 2),
    (1, "14:00", "19:00", 2),
    (2, "14:00", "19:00", 2),
    (3, "14:00", "19:00", 2),
    (4, "14:00", "20:00", 3),
    (5, "10:00", "19:00", 3),
    (6, "10:00", "18:00", 2),
];

async fn seed_visiting_hours(pool: &PgPool, report: &mut SeedReport) -> Result<(), String> {
    let units: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM units ORDER BY code")
        .fetch_all(pool)
        .await
        .map_err(|e| e.to_string())?;

    let mut n = 0;
    for unit in &units {
        for (dow, starts, ends, max) in HOUR_PATTERN.iter() {
            sqlx::query(
                "INSERT INTO visiting_hours (id, unit_id, day_of_week, starts, ends, max_visitors)
                 VALUES ($1,$2,$3,$4,$5,$6)
                 ON CONFLICT (unit_id, day_of_week)
                 DO UPDATE SET starts = EXCLUDED.starts, ends = EXCLUDED.ends,
                             max_visitors = EXCLUDED.max_visitors",
            )
            .bind(id(&format!("vh:{unit}:{dow}")))
            .bind(unit)
            .bind(dow)
            .bind(starts)
            .bind(ends)
            .bind(max)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
            n += 1;
        }
    }
    report.note(format!("{} visiting-hour rows", n));
    Ok(())
}

/// (title, asset_kind, interval_days, assign_role)
const PLANS: &[(&str, &str, i32, &str)] = &[
    (
        "Révision annuelle des lits / Annual bed service",
        "bed",
        365,
        "technician",
    ),
    (
        "Contrôle fauteuils roulants / Wheelchair check",
        "wheelchair",
        180,
        "technician",
    ),
    (
        "Test électrique TV/frigo / Electrical test",
        "tv",
        730,
        "technician",
    ),
];

async fn seed_maintenance_plans(pool: &PgPool, report: &mut SeedReport) -> Result<(), String> {
    let mut n = 0;
    for (title, kind, interval, role) in PLANS.iter() {
        sqlx::query(
            "INSERT INTO maintenance_plans (id, title, asset_kind, interval_days, next_due_at,
                                          assign_role, is_active)
             VALUES ($1,$2,$3,$4, now() + ($5 || ' days')::interval, $6, true)
             ON CONFLICT (id)
             DO UPDATE SET title = EXCLUDED.title, interval_days = EXCLUDED.interval_days",
        )
        .bind(id(&format!("plan:{kind}")))
        .bind(title)
        .bind(kind)
        .bind(interval)
        .bind(interval.to_string())
        .bind(role)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
        n += 1;
    }
    report.note(format!("{} maintenance plans", n));
    Ok(())
}

// ---------------------------------------------------------------------------
// Demo patients and stays
// ---------------------------------------------------------------------------

/// (ref, first, last, sex, birth year, birth month, birth day, specialty, tags)
const PATIENTS: &[(&str, &str, &str, &str, i32, u32, u32, &str, &[&str])] = &[
    (
        "P-1001",
        "Marie",
        "Dubois",
        "female",
        1948,
        2,
        14,
        "cardio",
        &["long_sejour", "dependant"],
    ),
    (
        "P-1002",
        "Jean",
        "Martin",
        "male",
        1955,
        7,
        30,
        "cardio",
        &["court_sejour", "autonome"],
    ),
    (
        "P-1003",
        "Lucie",
        "Bernard",
        "female",
        1992,
        5,
        9,
        "cardio",
        &["court_sejour"],
    ),
    (
        "P-1004",
        "Hugo",
        "Petit",
        "male",
        2011,
        11,
        2,
        "pedia",
        &["enfant_accompagne"],
    ),
    (
        "P-1005",
        "Chloé",
        "Robert",
        "female",
        2014,
        3,
        21,
        "pedia",
        &["enfant_accompagne", "autonome"],
    ),
    (
        "P-1006",
        "Nathan",
        "Richard",
        "male",
        2009,
        9,
        17,
        "pedia",
        &[],
    ),
    (
        "P-1007",
        "Alice",
        "Durand",
        "female",
        1939,
        1,
        5,
        "gereo",
        &["long_sejour", "dependant"],
    ),
    (
        "P-1008",
        "Marcel",
        "Moreau",
        "male",
        1943,
        12,
        12,
        "gereo",
        &["fin_de_vie"],
    ),
    (
        "P-1009",
        "Yvonne",
        "Laurent",
        "female",
        1936,
        6,
        28,
        "gereo",
        &["long_sejour"],
    ),
    (
        "P-1010",
        "Sophie",
        "Simon",
        "female",
        1988,
        4,
        2,
        "mat",
        &["court_sejour", "autonome"],
    ),
    (
        "P-1011",
        "Laura",
        "Michel",
        "female",
        1991,
        8,
        19,
        "mat",
        &["court_sejour"],
    ),
    (
        "P-1012",
        "Emma",
        "Garcia",
        "female",
        1995,
        10,
        31,
        "mat",
        &["accompagnant_requis"],
    ),
    (
        "P-1013",
        "Karim",
        "Haddad",
        "male",
        1970,
        2,
        25,
        "chir",
        &["court_sejour"],
    ),
    (
        "P-1014",
        "Paul",
        "Lopez",
        "male",
        1965,
        3,
        8,
        "chir",
        &["isolement"],
    ),
    (
        "P-1015",
        "Ines",
        "Roux",
        "female",
        1983,
        7,
        14,
        "chir",
        &["court_sejour", "autonome"],
    ),
    (
        "P-1016",
        "Clara",
        "Fournier",
        "female",
        1979,
        11,
        27,
        "onc",
        &["long_sejour"],
    ),
    (
        "P-1017",
        "Antoine",
        "Girard",
        "male",
        1961,
        5,
        3,
        "onc",
        &["isolement", "long_sejour"],
    ),
    (
        "P-1018",
        "Manon",
        "Bonnet",
        "female",
        1997,
        1,
        20,
        "onc",
        &["court_sejour"],
    ),
    (
        "P-1019",
        "Nicolas",
        "Franco",
        "male",
        1958,
        9,
        11,
        "med_int",
        &["comportement_sensitive"],
    ),
    (
        "P-1020",
        "Julie",
        "Mercier",
        "female",
        1986,
        12,
        6,
        "med_int",
        &["court_sejour"],
    ),
    (
        "P-1021",
        "Pierre",
        "Blanc",
        "male",
        1947,
        4,
        16,
        "med_int",
        &["long_sejour", "dependant"],
    ),
    (
        "P-1022",
        "Camille",
        "Guerin",
        "female",
        2001,
        8,
        8,
        "med_int",
        &["autonome"],
    ),
    (
        "P-1023",
        "Sara",
        "Faure",
        "female",
        2016,
        2,
        3,
        "pedia",
        &["enfant_accompagne"],
    ),
    (
        "P-1024",
        "Louis",
        "Rousseau",
        "male",
        2013,
        6,
        24,
        "pedia",
        &[],
    ),
    (
        "P-1025",
        "Elise",
        "Vidal",
        "female",
        1972,
        10,
        12,
        "cardio",
        &["court_sejour"],
    ),
    (
        "P-1026",
        "Marc",
        "Delaunay",
        "male",
        1953,
        1,
        30,
        "cardio",
        &["long_sejour"],
    ),
    (
        "P-1027",
        "Nadia",
        "Chevalier",
        "female",
        1968,
        3,
        18,
        "med_int",
        &["isolement"],
    ),
    (
        "P-1028",
        "Thomas",
        "Lefevre",
        "male",
        1990,
        7,
        7,
        "chir",
        &["court_sejour", "autonome"],
    ),
    (
        "P-1029",
        "Julien",
        "Perrin",
        "male",
        1975,
        11,
        15,
        "urg",
        &["court_sejour"],
    ),
    (
        "P-1030",
        "Awa",
        "Diallo",
        "female",
        1984,
        5,
        5,
        "urg",
        &["court_sejour"],
    ),
    (
        "P-1031",
        "Rosa",
        "Mendez",
        "female",
        1945,
        8,
        23,
        "gereo",
        &["fin_de_vie", "dependant"],
    ),
    (
        "P-1032",
        "Andreas",
        "Weber",
        "male",
        1962,
        4,
        9,
        "onc",
        &["long_sejour"],
    ),
    (
        "P-1033",
        "Lena",
        "Schmidt",
        "female",
        2005,
        12,
        1,
        "ped",
        &["autonome"],
    ),
    (
        "P-1034",
        "Jonas",
        "Fischer",
        "male",
        2008,
        2,
        17,
        "pedia",
        &[],
    ),
    (
        "P-1035",
        "Mia",
        "Bauer",
        "female",
        2018,
        9,
        9,
        "pedia",
        &["enfant_accompagne"],
    ),
];

async fn seed_patients(pool: &PgPool, report: &mut SeedReport) -> Result<(), String> {
    for (reference, first, last, sex, by, bm, bd, specialty, tags) in PATIENTS.iter() {
        let pid = id(&format!("patient:{reference}"));
        let birth = NaiveDate::from_ymd_opt(*by, *bm, *bd)
            .ok_or_else(|| format!("bad birth date for {reference}"))?;

        let specialty_id = if SPECIALTIES.iter().any(|(c, ..)| c == specialty) {
            Some(id(&format!("specialty:{specialty}")))
        } else {
            None
        };

        sqlx::query(
            "INSERT INTO patients (id, external_ref, first_name, last_name, sex, birth_date, specialty_id)
             VALUES ($1,$2,$3,$4,$5,$6,$7) ON CONFLICT (id) DO NOTHING",
        )
        .bind(pid)
        .bind(reference)
        .bind(first)
        .bind(last)
        .bind(sex)
        .bind(birth)
        .bind(specialty_id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;

        for tag in tags.iter() {
            sqlx::query(
                "INSERT INTO patient_profile_tags (patient_id, tag_code) VALUES ($1,$2)
                 ON CONFLICT DO NOTHING",
            )
            .bind(pid)
            .bind(tag)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
        }
    }
    report.note(format!("{} patients", PATIENTS.len()));
    Ok(())
}

/// Lay patients onto beds: half occupied now, half arriving tomorrow.
async fn seed_stays(pool: &PgPool, report: &mut SeedReport) -> Result<(), String> {
    let snap = crate::loader::Snapshot::load(pool)
        .await
        .map_err(|e| e.to_string())?;

    let now = Utc::now();
    let today = now.date_naive();

    // Beds grouped by the specialty of the unit, so the demo looks plausible.
    let mut cursor: std::collections::HashMap<Uuid, usize> = std::collections::HashMap::new();
    let mut placed = 0usize;

    for (idx, entry) in PATIENTS.iter().enumerate() {
        let (reference, _, _, _, by, bm, bd, specialty_code, tags) = entry;
        let pid = id(&format!("patient:{reference}"));
        let specialty_id = if is_known_specialty(specialty_code) {
            id(&format!("specialty:{specialty_code}"))
        } else {
            continue;
        };

        // Prefer the patient's own unit; fall back to an overflow unit that takes it.
        let Some(unit) = snap
            .units
            .values()
            .find(|u| u.primary_specialty_id == Some(specialty_id))
            .or_else(|| {
                snap.units
                    .values()
                    .find(|u| u.allowed_overflow_specialty_ids.contains(&specialty_id))
            })
        else {
            continue;
        };

        let beds = beds_in_unit(&snap, unit.id);
        if beds.is_empty() {
            continue;
        }

        let next = cursor.entry(unit.id).or_insert(0);
        if *next >= beds.len() {
            continue;
        }
        let bed_id = beds[*next];
        *next += 1;

        let room_id = snap.beds[&bed_id].room_id;
        let grade = snap.grade_of_bed(bed_id);
        let birth = pm_core::types::CalDate::from_ymd(*by, *bm, *bd).unwrap();
        let band = snap
            .bands
            .band_for_birthdate(birth, crate::loader::Snapshot::caldate_of(now))
            .map(|b| b.code.clone());

        // Every third patient is a planned arrival rather than an occupant.
        let planned = idx % 3 == 2;

        let (start, end, status) = if planned {
            let start = today
                .succ_opt()
                .unwrap_or(today)
                .and_hms_opt(9, 0, 0)
                .unwrap()
                .and_utc();
            let end = start + Duration::days(3);
            (start, Some(end), "planned")
        } else {
            let start = today
                .pred_opt()
                .unwrap_or(today)
                .and_hms_opt(10, 0, 0)
                .unwrap()
                .and_utc();
            let end = today.and_hms_opt(11, 0, 0).unwrap().and_utc() + Duration::days(2);
            (start, Some(end), "active")
        };

        let stay_id = id(&format!("stay:{reference}"));
        let is_overflow = !unit.is_primary_specialty(specialty_id);

        // An accompanied child gets a parent staying overnight, so the
        // companion badge and its space / same-sex advisories are visible in
        // the demo without hand-editing a stay.
        let accompanied = tags.contains(&"enfant_accompagne");
        let companion_relation: Option<&str> = if accompanied { Some("parent") } else { None };
        let companion_sex: Option<&str> = if accompanied { Some("female") } else { None };
        let companion_overnight = accompanied;

        let result = sqlx::query(
            "INSERT INTO stays (id, patient_id, unit_id, room_id, bed_id, specialty_id, status,
                              planned_start, planned_end, is_overflow, grade_required,
                              grade_at_admission, age_band_code_at_admission,
                              companion_relation, companion_sex, companion_overnight,
                              move_count, version)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,1)
             ON CONFLICT (id) DO NOTHING",
        )
        .bind(stay_id)
        .bind(pid)
        .bind(unit.id)
        .bind(room_id)
        .bind(bed_id)
        .bind(specialty_id)
        .bind(status)
        .bind(start)
        .bind(end)
        .bind(is_overflow)
        .bind(1i16)
        .bind(grade as i16)
        .bind(band)
        .bind(companion_relation)
        .bind(companion_sex)
        .bind(companion_overnight)
        .bind(if idx % 7 == 0 { 2i32 } else { 0 })
        .execute(pool)
        .await;

        match result {
            Ok(_) => {
                sqlx::query(
                    "INSERT INTO movements (id, stay_id, patient_id, kind, status, to_bed_id,
                                          scheduled_at, executed_at, reason_code)
                     VALUES ($1,$2,$3,'admission',$4,$5,$6,$7,$8)
                     ON CONFLICT (id) DO NOTHING",
                )
                .bind(id(&format!("movement:{reference}")))
                .bind(stay_id)
                .bind(pid)
                .bind(if status == "active" {
                    "done"
                } else {
                    "planned"
                })
                .bind(bed_id)
                .bind(start)
                .bind(if status == "active" {
                    Some(start)
                } else {
                    None
                })
                .bind(if is_overflow { Some("bed_full") } else { None })
                .execute(pool)
                .await
                .map_err(|e| e.to_string())?;
                placed += 1;
            }
            Err(err) => {
                // A collision means the demo layout overlapped; skip rather than fail.
                tracing::warn!(%err, reference, "skipped a demo stay");
            }
        }
    }

    report.note(format!("{placed} demo stays"));
    Ok(())
}

fn beds_in_unit(snap: &crate::loader::Snapshot, unit_id: Uuid) -> Vec<Uuid> {
    let mut rooms: Vec<&pm_core::model::Room> = snap
        .rooms
        .values()
        .filter(|r| r.unit_id == unit_id && r.is_active)
        .collect();
    rooms.sort_by(|a, b| a.label.cmp(&b.label));

    let mut out = Vec::new();
    for room in rooms {
        let mut beds: Vec<&pm_core::model::Bed> = snap
            .beds
            .values()
            .filter(|b| b.room_id == room.id && b.is_active)
            .collect();
        beds.sort_by(|a, b| a.label.cmp(&b.label));
        out.extend(beds.iter().map(|b| b.id));
    }
    out
}
