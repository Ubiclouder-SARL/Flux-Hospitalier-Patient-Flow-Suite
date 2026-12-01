-- Plan Blanc: the victim chain.
--
-- The 20261119 file made the surge itself an event — beds opened, targets
-- declared, people recalled. This file makes the *people* the event touches
-- first-class: the PB pool, the triage that sorts them, the rule that routes
-- them, the two approval gates that stand between a rushed decision and a
-- permanent record, and the reconciliation that gives them their names back.
--
-- The load-bearing idea is that nothing here invents a second admission
-- pipeline. A victim who needs a bed goes through the same `stays` rows,
-- the same occupancy guards and the same audit as any other patient. What
-- this file adds is the *context* — who they were when found, where the rule
-- said to send them, who signed off on the deviation — so the crisis can be
-- read back afterwards exactly as it happened.

-- --------------------------------------------------------------------------
-- Patients: the identity axis.
--
-- A Plan Blanc victim is admitted under a placeholder identity (the PB code)
-- and gets their real identity later, through a gate. `identity_status`
-- tracks where on that path a patient sits:
--
--   regular     never touched by a crisis. The default, and what every
--               existing row becomes.
--   pb        admitted under a pool code; the real identity is unknown or
--               not yet verified.
--   reconciled  the recoupement gate has run and approved the real identity.
--
-- `birth_name` (nom de naissance) is the field the procedure says is NEVER
-- changed. For a PB victim it is set to the PB code at creation and stays
-- that way forever, even after reconciliation — it is the thread that lets
-- the hospital trace a reconciled patient back to their crisis-time record.
-- For ordinary patients it is simply their birth name, or NULL.
--
-- `pb_code` is unique across the pool: two victims cannot share a code, and
-- the database is what enforces that, because two people in two rooms
-- drawing codes from a printed list is exactly where collisions happen.
-- --------------------------------------------------------------------------
ALTER TABLE patients
    ADD COLUMN identity_status text NOT NULL DEFAULT 'regular'
        CHECK (identity_status IN ('regular', 'pb', 'reconciled')),
    ADD COLUMN pb_code text UNIQUE,
    ADD COLUMN birth_name text,
    -- Per-site printed numbering (the 9 004xxx / 9 006xxx series on the
    -- admission forms). Free-form because each site's series is its own
    -- business; uniqueness only guards against reissuing a number twice.
    ADD COLUMN display_no text UNIQUE;

-- A PB patient without a code, or a non-PB patient wearing one, is a data
-- error we want rejected at the door rather than discovered in a report.
ALTER TABLE patients
    ADD CONSTRAINT patients_pb_code_shape CHECK (
        (identity_status = 'pb') = (pb_code IS NOT NULL)
    );

-- --------------------------------------------------------------------------
-- Stays: the crisis flag.
--
-- `bcp` marks a stay that exists because of a crisis, and `activation_id`
-- says which one. Together they answer the two questions the return-to-
-- normal checklist asks — "how many crisis admissions do we still have in
-- place?" and "which of these stays does THIS activation own?" — without a
-- second source of truth about occupancy. The stay is the stay; these two
-- columns are the reason it exists.
-- --------------------------------------------------------------------------
ALTER TABLE stays
    ADD COLUMN bcp boolean NOT NULL DEFAULT false,
    ADD COLUMN activation_id uuid REFERENCES pb_activations(id) ON DELETE SET NULL;

CREATE INDEX IF NOT EXISTS idx_stays_activation
    ON stays (activation_id) WHERE activation_id IS NOT NULL;

-- --------------------------------------------------------------------------
-- Destination rules: the routing table.
--
-- Both sides are rows in the existing `units` table. A crisis unit is not a
-- new kind of thing — it is a unit the organisation has declared usable for
-- the surge (a gymnasium, a repurposed ward), and the rule says what a
-- victim triaged there ends up as:
--
--   stationnaire  admitted to `target_unit_id` through the normal pipeline.
--   ambulatoire   seen and released through a consultation (the visite
--                 object), no bed, no stay.
--   none          explicitly not taken in charge. The triage record still
--                 exists — the victim is counted and traced — but no stay,
--                 no bed and no consultation is created. This is the
--                 "U2A → rien" case, and it is a decision, not an absence.
--
-- One rule per crisis unit. The rule is a DEFAULT, never a lock: a deviation
-- is allowed and goes through the supervision gate, not through an error.
-- The whole table is editable at runtime because the CHL mapping (U1→U33,
-- U3A→CAR, …) is one hospital's answer, and the platform must not encode
-- it as if it were physics.
-- --------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS pb_destination_rules (
    id             uuid PRIMARY KEY,
    crisis_unit_id uuid NOT NULL REFERENCES units(id) ON DELETE CASCADE,
    admission_kind text NOT NULL CHECK (admission_kind IN ('stationnaire', 'ambulatoire', 'none')),
    -- NULL exactly when 'none': there is no place to send them.
    target_unit_id uuid REFERENCES units(id) ON DELETE SET NULL,
    is_active      boolean NOT NULL DEFAULT true,
    note           text,
    updated_by     uuid REFERENCES users(id) ON DELETE SET NULL,
    updated_at     timestamptz NOT NULL DEFAULT now(),
    UNIQUE (crisis_unit_id),
    CHECK ((admission_kind = 'none') = (target_unit_id IS NULL))
);

-- --------------------------------------------------------------------------
-- Triage records: the relevé, typed in the app.
--
-- One row per victim per crisis. The triage post types the victim (a PB
-- patient from the pool, or one created on the spot), the crisis unit they
-- are assigned to, and the severity. The routing columns are a SNAPSHOT of
-- the rule that was applied at that moment — copied, not joined — because
-- the admin may retune the mapping at 15:00 and the 14:00 triages must
-- still report the truth of 14:00. Same discipline as `bed_label` and
-- `to_name` elsewhere in this module: the row is evidence.
--
-- `approval_state` is the post-it note:
--   routed    the rule matched cleanly and the routing was applied.
--   pending   off-rule (no rule, closed target, human override): placed
--             anyway — care comes first — and the supervision gate must
--             clear this before the crisis can be closed.
--   approved / refused  the supervision gate has spoken.
-- --------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS pb_triage_records (
    id               uuid PRIMARY KEY,
    activation_id    uuid NOT NULL REFERENCES pb_activations(id) ON DELETE CASCADE,
    patient_id       uuid NOT NULL REFERENCES patients(id) ON DELETE CASCADE,
    crisis_unit_id   uuid NOT NULL REFERENCES units(id) ON DELETE RESTRICT,
    severity         text NOT NULL CHECK (severity IN ('critical', 'urgent', 'standard', 'minor')),
    status           text NOT NULL DEFAULT 'triaged'
                     CHECK (status IN ('triaged', 'activated', 'not_taken', 'cancelled')),
    -- Snapshot of the rule as applied. NULL admission_kind = no rule existed.
    admission_kind   text CHECK (admission_kind IN ('stationnaire', 'ambulatoire', 'none')),
    target_unit_id   uuid REFERENCES units(id) ON DELETE SET NULL,
    target_unit_label text,
    approval_state   text NOT NULL DEFAULT 'routed'
                     CHECK (approval_state IN ('routed', 'pending', 'approved', 'refused')),
    recorded_by      uuid REFERENCES users(id) ON DELETE SET NULL,
    recorded_at      timestamptz NOT NULL DEFAULT now(),
    note             text
);

CREATE INDEX IF NOT EXISTS idx_pb_triage_activation
    ON pb_triage_records (activation_id, status);
CREATE INDEX IF NOT EXISTS idx_pb_triage_patient
    ON pb_triage_records (patient_id);

-- --------------------------------------------------------------------------
-- Supervision requests: the gate that runs DURING the crisis.
--
-- Every off-rule placement raises one of these. The gate is deliberately
-- soft: the victim is already placed when the request is written, because a
-- blocked admission is worse than a delayed approval. What the request
-- guarantees is that the deviation cannot be quietly forgotten — the
-- return-to-normal checklist refuses to close while any request is pending.
--
-- The four-eyes rule is in the database, not just the API: the same user id
-- cannot appear as both requester and decider. An API-only check would be
-- one refactor away from being wrong.
-- --------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS pb_supervision_requests (
    id                uuid PRIMARY KEY,
    activation_id     uuid NOT NULL REFERENCES pb_activations(id) ON DELETE CASCADE,
    triage_id         uuid REFERENCES pb_triage_records(id) ON DELETE SET NULL,
    patient_id        uuid NOT NULL REFERENCES patients(id) ON DELETE CASCADE,
    kind              text NOT NULL CHECK (kind IN ('placement', 'move')),
    -- The unit the deviation concerns (where they were put, or moved to).
    unit_id           uuid REFERENCES units(id) ON DELETE SET NULL,
    reason            text NOT NULL CHECK (reason <> ''),
    status            text NOT NULL DEFAULT 'pending'
                      CHECK (status IN ('pending', 'approved', 'refused', 'withdrawn')),
    requested_by      uuid REFERENCES users(id) ON DELETE SET NULL,
    requested_at      timestamptz NOT NULL DEFAULT now(),
    decided_by        uuid REFERENCES users(id) ON DELETE SET NULL,
    decided_at        timestamptz,
    decision_note     text,
    CHECK (decided_by IS NULL OR requested_by IS NULL OR decided_by <> requested_by)
);

CREATE INDEX IF NOT EXISTS idx_pb_supervision_activation
    ON pb_supervision_requests (activation_id, status);

-- --------------------------------------------------------------------------
-- Identity corrections: the gate that runs AFTER the crisis.
--
-- The recoupement cell types the real identity; nothing changes on the
-- patient row until a *different* human approves it. On approval the API
-- copies the proposed fields onto the patient, flips identity_status to
-- 'reconciled', and leaves `birth_name` = PB code untouched — the
-- procedure is explicit that the nom de naissance never changes.
--
-- The proposal is a draft, not a patch: it carries the full proposed
-- identity so the approver sees one thing and signs one thing, rather
-- than diffing four fields across two screens.
-- --------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS pb_identity_corrections (
    id                  uuid PRIMARY KEY,
    activation_id       uuid NOT NULL REFERENCES pb_activations(id) ON DELETE CASCADE,
    patient_id          uuid NOT NULL REFERENCES patients(id) ON DELETE CASCADE,
    proposed_first_name text NOT NULL CHECK (proposed_first_name <> ''),
    proposed_last_name  text NOT NULL CHECK (proposed_last_name <> ''),
    proposed_sex        text CHECK (proposed_sex IN ('female', 'male', 'other')),
    proposed_birth_date date,
    status              text NOT NULL DEFAULT 'pending'
                        CHECK (status IN ('pending', 'approved', 'refused', 'withdrawn')),
    requested_by        uuid REFERENCES users(id) ON DELETE SET NULL,
    requested_at        timestamptz NOT NULL DEFAULT now(),
    approved_by         uuid REFERENCES users(id) ON DELETE SET NULL,
    approved_at         timestamptz,
    decision_note       text,
    CHECK (approved_by IS NULL OR requested_by IS NULL OR approved_by <> requested_by)
);

CREATE INDEX IF NOT EXISTS idx_pb_corrections_activation
    ON pb_identity_corrections (activation_id, status);
CREATE INDEX IF NOT EXISTS idx_pb_corrections_patient
    ON pb_identity_corrections (patient_id);

-- --------------------------------------------------------------------------
-- Ambulatory visits: the visite object.
--
-- The existing `visits` table is family visits — badges, waiting rooms,
-- visiting hours. An ambulatory victim is a different animal: they come to
-- a crisis outpatient unit (the PUP case), are seen, receive acts, and
-- leave. This is that object. Acts are snapshotted (code + label) rather
-- than joined live, with an optional link back to the service catalogue,
-- because the catalogue changes and the crisis record must not.
-- --------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS pb_consultations (
    id            uuid PRIMARY KEY,
    activation_id uuid NOT NULL REFERENCES pb_activations(id) ON DELETE CASCADE,
    triage_id     uuid REFERENCES pb_triage_records(id) ON DELETE SET NULL,
    patient_id    uuid NOT NULL REFERENCES patients(id) ON DELETE CASCADE,
    unit_id       uuid NOT NULL REFERENCES units(id) ON DELETE RESTRICT,
    status        text NOT NULL DEFAULT 'open'
                  CHECK (status IN ('open', 'closed', 'cancelled')),
    opened_by     uuid REFERENCES users(id) ON DELETE SET NULL,
    opened_at     timestamptz NOT NULL DEFAULT now(),
    closed_by     uuid REFERENCES users(id) ON DELETE SET NULL,
    closed_at     timestamptz,
    note          text
);

CREATE INDEX IF NOT EXISTS idx_pb_consultations_activation
    ON pb_consultations (activation_id, status);

CREATE TABLE IF NOT EXISTS pb_consultation_acts (
    id              uuid PRIMARY KEY,
    consultation_id uuid NOT NULL REFERENCES pb_consultations(id) ON DELETE CASCADE,
    service_item_id uuid REFERENCES service_items(id) ON DELETE SET NULL,
    code            text NOT NULL,
    label           text NOT NULL,
    performed_by    uuid REFERENCES users(id) ON DELETE SET NULL,
    performed_at    timestamptz NOT NULL DEFAULT now(),
    note            text
);

CREATE INDEX IF NOT EXISTS idx_pb_consult_acts_consultation
    ON pb_consultation_acts (consultation_id);
