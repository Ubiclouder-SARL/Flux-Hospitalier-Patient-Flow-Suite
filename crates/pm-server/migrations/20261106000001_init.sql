-- Initial schema for the patient / bed flow manager.
--
-- Design notes:
--   * A bed's occupancy is derived from `stays` and `bed_blocks`, never stored
--     on the bed itself.
--   * Double booking is prevented by an exclusion constraint in the database, so
--     no application bug can put two patients in one bed at the same time.
--   * Everything the hospital can reconfigure at runtime (age bands, profile
--     tags, compatibility, grades) lives in rows, not in code.

CREATE EXTENSION IF NOT EXISTS btree_gist;

-- --------------------------------------------------------------------------
-- Hierarchy: hospital > building > pole > unit > room > bed
-- --------------------------------------------------------------------------

CREATE TABLE hospitals (
    id          uuid PRIMARY KEY,
    code        text NOT NULL UNIQUE,
    name        text NOT NULL,
    timezone    text NOT NULL DEFAULT 'Europe/Paris',
    created_at  timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE buildings (
    id          uuid PRIMARY KEY,
    hospital_id uuid NOT NULL REFERENCES hospitals(id) ON DELETE CASCADE,
    code        text NOT NULL,
    name        text NOT NULL,
    sort_order  integer NOT NULL DEFAULT 0,
    UNIQUE (hospital_id, code)
);

CREATE TABLE poles (
    id          uuid PRIMARY KEY,
    building_id uuid NOT NULL REFERENCES buildings(id) ON DELETE CASCADE,
    code        text NOT NULL,
    name        text NOT NULL,
    color       text,
    sort_order  integer NOT NULL DEFAULT 0,
    UNIQUE (building_id, code)
);

CREATE TABLE specialties (
    id         uuid PRIMARY KEY,
    code       text NOT NULL UNIQUE,
    color      text NOT NULL,
    sort_order integer NOT NULL DEFAULT 0,
    is_active  boolean NOT NULL DEFAULT true
);

CREATE TABLE specialty_translations (
    specialty_id uuid NOT NULL REFERENCES specialties(id) ON DELETE CASCADE,
    locale       text NOT NULL,
    name         text NOT NULL,
    PRIMARY KEY (specialty_id, locale)
);

CREATE TABLE units (
    id              uuid PRIMARY KEY,
    pole_id         uuid NOT NULL REFERENCES poles(id) ON DELETE CASCADE,
    code            text NOT NULL,
    name            text NOT NULL,
    primary_specialty_id     uuid REFERENCES specialties(id) ON DELETE SET NULL,
    allowed_overflow_specialty_ids uuid[] NOT NULL DEFAULT '{}',
    -- NULL means every band is accepted.
    allowed_band_codes       text[],
    is_active       boolean NOT NULL DEFAULT true,
    sort_order      integer NOT NULL DEFAULT 0,
    UNIQUE (pole_id, code)
);

CREATE TABLE rooms (
    id          uuid PRIMARY KEY,
    unit_id     uuid NOT NULL REFERENCES units(id) ON DELETE CASCADE,
    label       text NOT NULL,
    capacity    smallint NOT NULL CHECK (capacity BETWEEN 1 AND 4),
    gender_policy text NOT NULL DEFAULT 'same_sex'
                CHECK (gender_policy IN ('same_sex', 'any', 'female_only', 'male_only')),
    allowed_band_codes text[],
    grade_override smallint,
    is_active   boolean NOT NULL DEFAULT true,
    -- Physical attributes driving the computed grade.
    attr_single boolean NOT NULL DEFAULT false,
    attr_private_bath boolean NOT NULL DEFAULT false,
    attr_window boolean NOT NULL DEFAULT false,
    attr_quiet boolean NOT NULL DEFAULT false,
    attr_near_nurses_base boolean NOT NULL DEFAULT false,
    attr_accessible boolean NOT NULL DEFAULT false,
    attr_bariatric boolean NOT NULL DEFAULT false,
    attr_isolation boolean NOT NULL DEFAULT false,
    attr_monitored boolean NOT NULL DEFAULT false,
    UNIQUE (unit_id, label)
);

CREATE TABLE beds (
    id          uuid PRIMARY KEY,
    room_id     uuid NOT NULL REFERENCES rooms(id) ON DELETE CASCADE,
    label       text NOT NULL,
    grade_adjust smallint NOT NULL DEFAULT 0,
    grade_override smallint,
    is_active   boolean NOT NULL DEFAULT true,
    UNIQUE (room_id, label)
);

CREATE INDEX idx_beds_room ON beds(room_id);

-- --------------------------------------------------------------------------
-- Configurable age bands and stay-profile vocabulary
-- --------------------------------------------------------------------------

CREATE TABLE age_bands (
    id         uuid PRIMARY KEY,
    code       text NOT NULL UNIQUE,
    min_age    integer NOT NULL,
    max_age    integer,
    color      text NOT NULL,
    icon       text NOT NULL,
    sort_order integer NOT NULL DEFAULT 0,
    is_active  boolean NOT NULL DEFAULT true
);

CREATE TABLE age_band_translations (
    band_id  uuid NOT NULL REFERENCES age_bands(id) ON DELETE CASCADE,
    locale   text NOT NULL,
    label    text NOT NULL,
    PRIMARY KEY (band_id, locale)
);

CREATE TABLE profile_tags (
    id         uuid PRIMARY KEY,
    code       text NOT NULL UNIQUE,
    icon       text NOT NULL,
    sort_order integer NOT NULL DEFAULT 0,
    is_active  boolean NOT NULL DEFAULT true
);

CREATE TABLE profile_tag_translations (
    tag_id uuid NOT NULL REFERENCES profile_tags(id) ON DELETE CASCADE,
    locale text NOT NULL,
    label  text NOT NULL,
    PRIMARY KEY (tag_id, locale)
);

-- Ordered pair: placing a patient carrying `incoming` into a room already holding
-- `existing` may be judged differently from the reverse.
CREATE TABLE profile_compatibility (
    existing_tag text NOT NULL,
    incoming_tag text NOT NULL,
    verdict      text NOT NULL CHECK (verdict IN ('ok', 'warn', 'block')),
    PRIMARY KEY (existing_tag, incoming_tag)
);

-- --------------------------------------------------------------------------
-- Patients
-- --------------------------------------------------------------------------

CREATE TABLE patients (
    id            uuid PRIMARY KEY,
    external_ref  text NOT NULL UNIQUE,
    first_name    text NOT NULL,
    last_name     text NOT NULL,
    sex           text NOT NULL CHECK (sex IN ('female', 'male', 'other')),
    birth_date    date NOT NULL,
    specialty_id  uuid REFERENCES specialties(id) ON DELETE SET NULL,
    phone         text,
    notes         text,
    is_active     boolean NOT NULL DEFAULT true,
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE patient_profile_tags (
    patient_id uuid NOT NULL REFERENCES patients(id) ON DELETE CASCADE,
    tag_code   text NOT NULL REFERENCES profile_tags(code) ON DELETE CASCADE,
    PRIMARY KEY (patient_id, tag_code)
);

-- --------------------------------------------------------------------------
-- Stays: the thing that occupies a bed
-- --------------------------------------------------------------------------

CREATE TABLE stays (
    id              uuid PRIMARY KEY,
    patient_id      uuid NOT NULL REFERENCES patients(id) ON DELETE CASCADE,
    unit_id         uuid NOT NULL REFERENCES units(id),
    room_id         uuid NOT NULL REFERENCES rooms(id),
    bed_id          uuid NOT NULL REFERENCES beds(id),
    specialty_id    uuid REFERENCES specialties(id) ON DELETE SET NULL,
    status          text NOT NULL CHECK (status IN ('planned', 'active', 'completed', 'cancelled')),

    planned_start   timestamptz NOT NULL,
    planned_end     timestamptz,
    actual_start    timestamptz,
    actual_end      timestamptz,

    is_overflow     boolean NOT NULL DEFAULT false,
    grade_required  smallint NOT NULL DEFAULT 1,
    grade_at_admission smallint,
    age_band_code_at_admission text,
    move_count      integer NOT NULL DEFAULT 0,
    version       integer NOT NULL DEFAULT 1,
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now()
);

-- Materialised occupancy window so the exclusion constraint can index it.
ALTER TABLE stays
    ADD COLUMN occupancy_start timestamptz
        GENERATED ALWAYS AS (COALESCE(actual_start, planned_start)) STORED;

ALTER TABLE stays
    ADD COLUMN occupancy_end timestamptz
        GENERATED ALWAYS AS (
            CASE WHEN status = 'completed'
                 THEN COALESCE(actual_end, planned_end)
                 ELSE planned_end
            END
        ) STORED;

-- The guarantee: two live stays may not share a bed over overlapping time.
ALTER TABLE stays
    ADD CONSTRAINT stays_no_double_booking
    EXCLUDE USING gist (
        bed_id WITH =,
        tstzrange(occupancy_start, occupancy_end) WITH &&
    )
    WHERE (status IN ('planned', 'active'));

CREATE INDEX idx_stays_patient ON stays(patient_id);
CREATE INDEX idx_stays_unit ON stays(unit_id);
CREATE INDEX idx_stays_status_time ON stays(status, occupancy_start);

-- --------------------------------------------------------------------------
-- Blocks: maintenance, cleaning, contingency
-- --------------------------------------------------------------------------

CREATE TABLE bed_blocks (
    id         uuid PRIMARY KEY,
    bed_id     uuid NOT NULL REFERENCES beds(id) ON DELETE CASCADE,
    kind       text NOT NULL CHECK (kind IN ('maintenance', 'cleaning', 'out_of_service', 'buffer')),
    starts_at  timestamptz NOT NULL,
    ends_at    timestamptz,
    reason     text,
    created_by uuid,
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX idx_blocks_bed_time ON bed_blocks USING gist (bed_id, tstzrange(starts_at, ends_at));

-- --------------------------------------------------------------------------
-- Movements
-- --------------------------------------------------------------------------

CREATE TABLE movements (
    id           uuid PRIMARY KEY,
    stay_id      uuid NOT NULL REFERENCES stays(id) ON DELETE CASCADE,
    patient_id   uuid NOT NULL REFERENCES patients(id) ON DELETE CASCADE,
    kind         text NOT NULL CHECK (kind IN ('admission', 'transfer_in', 'transfer_out', 'internal_move', 'discharge')),
    status       text NOT NULL CHECK (status IN ('planned', 'done', 'cancelled')),
    from_bed_id  uuid REFERENCES beds(id) ON DELETE SET NULL,
    to_bed_id    uuid REFERENCES beds(id) ON DELETE SET NULL,
    scheduled_at timestamptz NOT NULL,
    executed_at  timestamptz,
    reason_code  text,
    notes        text,
    created_by   uuid,
    created_at   timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX idx_movements_time ON movements(scheduled_at);
CREATE INDEX idx_movements_stay ON movements(stay_id);

CREATE TABLE move_reason_codes (
    code       text PRIMARY KEY,
    sort_order integer NOT NULL DEFAULT 0
);

CREATE TABLE move_reason_translations (
    reason_code text NOT NULL REFERENCES move_reason_codes(code) ON DELETE CASCADE,
    locale      text NOT NULL,
    label       text NOT NULL,
    PRIMARY KEY (reason_code, locale)
);

-- --------------------------------------------------------------------------
-- Users
--
-- Declared before anything that points at it. bed_requests and
-- bed_request_events both reference users(id), and Postgres resolves foreign
-- keys when the table is created, so a forward reference is a hard error.
-- --------------------------------------------------------------------------

CREATE TABLE users (
    id            uuid PRIMARY KEY,
    username      text NOT NULL UNIQUE,
    display_name  text NOT NULL,
    password_hash text NOT NULL,
    role          text NOT NULL CHECK (role IN ('admin', 'bed_manager', 'unit_coordinator', 'viewer')),
    locale        text NOT NULL DEFAULT 'fr',
    -- Units a coordinator is scoped to. Empty for bed managers and admins.
    unit_scope    uuid[] NOT NULL DEFAULT '{}',
    is_active     boolean NOT NULL DEFAULT true,
    failed_logins integer NOT NULL DEFAULT 0,
    locked_until  timestamptz,
    last_login_at timestamptz,
    created_at    timestamptz NOT NULL DEFAULT now()
);

-- --------------------------------------------------------------------------
-- Negotiation: bed requests between units
-- --------------------------------------------------------------------------

CREATE TABLE bed_requests (
    id             uuid PRIMARY KEY,
    requester_id   uuid NOT NULL REFERENCES users(id),
    origin_unit_id uuid NOT NULL REFERENCES units(id),
    patient_id     uuid NOT NULL REFERENCES patients(id),
    required_grade smallint NOT NULL DEFAULT 1,
    needed_at      timestamptz NOT NULL,
    needed_until   timestamptz,
    reason         text,
    status         text NOT NULL DEFAULT 'draft'
                 CHECK (status IN ('draft', 'submitted', 'proposed', 'accepted', 'declined', 'escalated', 'fulfilled', 'cancelled')),
    due_at         timestamptz,
    created_at     timestamptz NOT NULL DEFAULT now(),
    updated_at     timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE bed_request_proposals (
    id          uuid PRIMARY KEY,
    request_id  uuid NOT NULL REFERENCES bed_requests(id) ON DELETE CASCADE,
    bed_id      uuid NOT NULL REFERENCES beds(id) ON DELETE CASCADE,
    grade       smallint NOT NULL,
    score       integer NOT NULL,
    created_at  timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE bed_request_events (
    id         uuid PRIMARY KEY,
    request_id uuid NOT NULL REFERENCES bed_requests(id) ON DELETE CASCADE,
    actor_id   uuid REFERENCES users(id),
    action     text NOT NULL,
    detail     text,
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX idx_requests_status ON bed_requests(status, due_at);

-- --------------------------------------------------------------------------
-- Sessions and audit
-- --------------------------------------------------------------------------

CREATE TABLE sessions (
    id         uuid PRIMARY KEY,
    user_id    uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    token_hash text NOT NULL UNIQUE,
    created_at timestamptz NOT NULL DEFAULT now(),
    expires_at timestamptz NOT NULL,
    revoked_at timestamptz
);

CREATE INDEX idx_sessions_token ON sessions(token_hash);

CREATE TABLE audit_log (
    id          uuid PRIMARY KEY,
    actor_id    uuid REFERENCES users(id) ON DELETE SET NULL,
    actor_name  text,
    action      text NOT NULL,
    entity_type text NOT NULL,
    entity_id   uuid,
    detail      jsonb,
    created_at  timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX idx_audit_time ON audit_log(created_at DESC);
CREATE INDEX idx_audit_entity ON audit_log(entity_type, entity_id);

-- --------------------------------------------------------------------------
-- Settings
-- --------------------------------------------------------------------------

CREATE TABLE settings (
    key        text PRIMARY KEY,
    value      jsonb NOT NULL,
    updated_at timestamptz NOT NULL DEFAULT now()
);
