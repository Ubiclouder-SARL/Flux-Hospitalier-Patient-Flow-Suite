-- Branding and per-unit operating policy.
--
-- Two things land here. A `hard` flag on the global compatibility matrix, and
-- a per-unit override table. The `settings` key/value table from the initial
-- migration carries branding and the scalar policy knobs; it has been sitting
-- unused until now, which is why there is no new table for them.

-- --------------------------------------------------------------------------
-- Hard floors on the global matrix
-- --------------------------------------------------------------------------
--
-- A floored pair may be tightened by a unit but never softened. This exists
-- because the permissive default is the one that gets someone hurt: if any
-- rule can be relaxed locally by whoever finds it inconvenient, then `block`
-- stops meaning "not allowed" and starts meaning "not allowed unless someone
-- is bothered enough to change it".

ALTER TABLE profile_compatibility
    ADD COLUMN hard boolean NOT NULL DEFAULT false;

-- --------------------------------------------------------------------------
-- Per-unit compatibility overrides
-- --------------------------------------------------------------------------
--
-- A row here is a decision with an author and a reason, not a configuration
-- value, which is why it is a table and not a dotted path inside a JSON blob.
-- When a unit softens a rule that the hospital put in place, the person who
-- did it and why they did it have to be recoverable years later, from the row
-- itself, without parsing a settings document.
--
-- Only differences are stored. No row means "same as global", which keeps the
-- diff legible on the admin screen: three rows on Gériatrie reads as three
-- deliberate departures, not as silence.

CREATE TABLE unit_compatibility (
    unit_id      uuid   NOT NULL REFERENCES units(id) ON DELETE CASCADE,
    existing_tag text   NOT NULL,
    incoming_tag text   NOT NULL,
    verdict      text   NOT NULL CHECK (verdict IN ('ok', 'warn', 'block')),
    reason       text   NOT NULL,
    updated_by   uuid   REFERENCES users(id) ON DELETE SET NULL,
    updated_at   timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (unit_id, existing_tag, incoming_tag)
);

CREATE INDEX idx_unit_compat_unit ON unit_compatibility (unit_id);

-- Seed the hard floors on whatever the default matrix created. The defaults
-- are the place that knows which pairs protect a third party from a risk they
-- did not choose; this keeps the database in step with it.
UPDATE profile_compatibility SET hard = true
 WHERE (existing_tag, incoming_tag) IN (
    ('comportement_sensitive', 'enfant_accompagne'),
    ('enfant_accompagne',      'comportement_sensitive'),
    ('comportement_sensitive', 'fin_de_vie'),
    ('fin_de_vie',             'comportement_sensitive'),
    ('comportement_sensitive', 'vip'),
    ('vip',                    'comportement_sensitive'),
    ('comportement_sensitive', 'secured'),
    ('secured',                'comportement_sensitive')
 );
