-- The form engine: dynamic, data-driven fiches.
--
-- A "fiche" (diagramme de soins, admission Kannerklinik, nutrition, chute)
-- is not a table. It is a JSON schema stored as data, rendered by one generic
-- renderer and scored by one generic engine. That is the only way a hospital,
-- an EHPAD and an autism federation can each carry their own forms without a
-- migration per form and a code change per field.
--
-- The two load-bearing ideas:
--
--   * Versioned, never mutated. A template is (code, version). Editing the
--     content of a live form is not editing — it is publishing version N+1.
--     This is what lets a form change over a year while every past response
--     still means exactly what it meant the day it was filled.
--
--   * Snapshot at the response. A form_response copies the template's schema
--     into itself at submit time. The template can be retired, reworded or
--     replaced and the response still renders and scores as it did then. The
--     crisis report reads the response's own schema, not a join to a moving
--     target.
--
-- `industry` is the composition axis: a NULL-industry template is the common
-- core every organisation gets; a named one (hopital, ehpad, autisme,
-- handicap) is the specific section. The renderer composes core + the
-- organisation's section. The values mirror the existing `unit_profiles`
-- industry codes so the two axes agree.

CREATE TABLE IF NOT EXISTS form_templates (
    id         uuid PRIMARY KEY,
    code       text NOT NULL,
    version    integer NOT NULL CHECK (version >= 1),
    -- NULL = common core; a named value = that organisation's section.
    industry   text,
    title      text NOT NULL CHECK (title <> ''),
    -- The form definition: sections, typed fields, and a `scoring` block.
    schema     jsonb NOT NULL CHECK (jsonb_typeof(schema) = 'object'),
    status     text NOT NULL DEFAULT 'draft'
               CHECK (status IN ('draft', 'active', 'retired')),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    -- One active version per (code, industry) is enforced by a partial unique
    -- index below; drafts and retired rows can pile up freely.
    UNIQUE (code, industry, version)
);

-- At most one active version of a given form per industry at a time.
CREATE UNIQUE INDEX IF NOT EXISTS form_templates_one_active
    ON form_templates (code, COALESCE(industry, ''))
    WHERE status = 'active';

CREATE INDEX IF NOT EXISTS idx_form_templates_industry
    ON form_templates (industry);

-- GIN on the schema so "which forms have a Braden section" is a query, not a
-- full scan of every template's JSON.
CREATE INDEX IF NOT EXISTS idx_form_templates_schema
    ON form_templates USING gin (schema);

CREATE TABLE IF NOT EXISTS form_responses (
    id               uuid PRIMARY KEY,
    template_id      uuid REFERENCES form_templates(id) ON DELETE SET NULL,
    -- Snapshot, so the response stands alone even if the template is gone.
    template_code    text NOT NULL,
    template_version integer NOT NULL,
    template_schema  jsonb NOT NULL CHECK (jsonb_typeof(template_schema) = 'object'),
    patient_id       uuid REFERENCES patients(id) ON DELETE CASCADE,
    stay_id          uuid REFERENCES stays(id) ON DELETE SET NULL,
    activation_id    uuid REFERENCES pb_activations(id) ON DELETE SET NULL,
    answers          jsonb NOT NULL CHECK (jsonb_typeof(answers) = 'object'),
    -- Computed at submit from the snapshot's scoring block. NULL when the
    -- template defines no score (a plain intake form, not a scale).
    score            numeric,
    score_band       text,
    filled_by        uuid REFERENCES users(id) ON DELETE SET NULL,
    filled_at        timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_form_responses_patient
    ON form_responses (patient_id);
CREATE INDEX IF NOT EXISTS idx_form_responses_activation
    ON form_responses (activation_id);
-- The reporting axis: "every response where the Braden score band is 'haut'"
-- is a containment query against the answers, which the GIN index serves.
CREATE INDEX IF NOT EXISTS idx_form_responses_answers
    ON form_responses USING gin (answers);
