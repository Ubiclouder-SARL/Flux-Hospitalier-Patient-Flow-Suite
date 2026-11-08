-- Block reasons and room types: two vocabularies the hospital owns.
--
-- Both follow the rule already set for the structure tree: a `code` is an
-- identifier and a label is a label. The code is what the database and the
-- code speak; the label is what the operator reads, in three languages.
--
-- ---------------------------------------------------------------------------
-- Block reasons
-- ---------------------------------------------------------------------------
--
-- `bed_blocks.kind` stays exactly as it is. It is a closed technical enum
-- (`BlockKind` in pm-core): the hygiene module lays a `cleaning` verrou and
-- work orders lay a `maintenance` verrou, and an admin renaming one of
-- those would silently break a lock that keeps a bed out of circulation.
--
-- The *reason* is the human half. Until now it was free text, which means
-- it was either blank or five spellings of the same problem, and nothing
-- could be counted or reported on it. A curated list makes "how many beds
-- are down for water damage this month" a question with an answer.

CREATE TABLE IF NOT EXISTS block_reasons (
    id         uuid PRIMARY KEY,
    code       text NOT NULL UNIQUE,
    color      text NOT NULL DEFAULT '#b45309',
    sort_order integer NOT NULL DEFAULT 0,
    is_active  boolean NOT NULL DEFAULT true
);

CREATE TABLE IF NOT EXISTS block_reason_translations (
    reason_id uuid NOT NULL REFERENCES block_reasons(id) ON DELETE CASCADE,
    locale    text NOT NULL,
    label     text NOT NULL,
    PRIMARY KEY (reason_id, locale)
);

-- RESTRICT, not CASCADE: a block that says why the bed was out of service
-- must keep saying it. Retire the reason and it stops being offered; the
-- history that used it is untouched.
ALTER TABLE bed_blocks
    ADD COLUMN IF NOT EXISTS reason_code text REFERENCES block_reasons(code);

-- ---------------------------------------------------------------------------
-- Room types
-- ---------------------------------------------------------------------------
--
-- `capacity` remains the hard truth: `rules.rs` refuses a third occupant in
-- a two-bed room, and nothing here changes that. The type is a class of use
-- — how the room is arranged and what privacy it can offer — which a bare
-- number cannot express.
--
-- Each type carries the bed counts it admits, so the consistency check is
-- generic: a type added through the admin screen constrains itself the same
-- way the seeded three do, with no code change to go with it.
--
-- `grade_delta` is the comfort term. Grades run 1..5 with higher better, so
-- an open space pays a negative delta: it cannot offer the privacy a
-- single does, and that belongs in the score the same way `attr_quiet`
-- already is.

CREATE TABLE IF NOT EXISTS room_types (
    id          uuid PRIMARY KEY,
    code        text NOT NULL UNIQUE,
    min_beds    smallint NOT NULL DEFAULT 1 CHECK (min_beds >= 1),
    max_beds    smallint NOT NULL DEFAULT 1 CHECK (max_beds >= min_beds),
    grade_delta smallint NOT NULL DEFAULT 0,
    color       text NOT NULL DEFAULT '#0f766e',
    sort_order  integer NOT NULL DEFAULT 0,
    is_active   boolean NOT NULL DEFAULT true
);

CREATE TABLE IF NOT EXISTS room_type_translations (
    type_id uuid NOT NULL REFERENCES room_types(id) ON DELETE CASCADE,
    locale  text NOT NULL,
    label   text NOT NULL,
    PRIMARY KEY (type_id, locale)
);

ALTER TABLE rooms
    ADD COLUMN IF NOT EXISTS type_code text REFERENCES room_types(code);

-- The old CHECK capped every room at four beds, which would make an open
-- space of six impossible to describe. The real bound now lives on the
-- type; this only stops somebody typing forty.
ALTER TABLE rooms DROP CONSTRAINT IF EXISTS rooms_capacity_check;
ALTER TABLE rooms
    ADD CONSTRAINT rooms_capacity_check CHECK (capacity BETWEEN 1 AND 24);

INSERT INTO room_types (id, code, min_beds, max_beds, grade_delta, color, sort_order)
VALUES
    (gen_random_uuid(), 'simple',     1, 1,  0, '#0f766e', 0),
    (gen_random_uuid(), 'double',     2, 2,  0, '#1d4ed8', 1),
    (gen_random_uuid(), 'open_space', 3, 24, -1, '#7c3aed', 2)
ON CONFLICT (code) DO NOTHING;

INSERT INTO room_type_translations (type_id, locale, label)
SELECT id, 'fr', 'Chambre simple'   FROM room_types WHERE code = 'simple'
UNION ALL
SELECT id, 'en', 'Single room'      FROM room_types WHERE code = 'simple'
UNION ALL
SELECT id, 'de', 'Einzelzimmer'     FROM room_types WHERE code = 'simple'
UNION ALL
SELECT id, 'fr', 'Chambre double'   FROM room_types WHERE code = 'double'
UNION ALL
SELECT id, 'en', 'Double room'      FROM room_types WHERE code = 'double'
UNION ALL
SELECT id, 'de', 'Doppelzimmer'     FROM room_types WHERE code = 'double'
UNION ALL
SELECT id, 'fr', 'Chambre ouverte'  FROM room_types WHERE code = 'open_space'
UNION ALL
SELECT id, 'en', 'Open space'       FROM room_types WHERE code = 'open_space'
UNION ALL
SELECT id, 'de', 'Großraum'         FROM room_types WHERE code = 'open_space'
ON CONFLICT DO NOTHING;

-- Existing rooms are typed by the bed count they already have. This is the
-- only honest way to backfill: the number was the only thing recorded, so
-- the number is what we have to go on.
UPDATE rooms r
SET type_code = t.code
FROM room_types t
WHERE r.type_code IS NULL
  AND r.capacity BETWEEN t.min_beds AND t.max_beds
  AND t.code = CASE
      WHEN r.capacity = 1 THEN 'simple'
      WHEN r.capacity = 2 THEN 'double'
      ELSE 'open_space'
  END;

INSERT INTO block_reasons (id, code, color, sort_order)
VALUES
    (gen_random_uuid(), 'maintenance', '#b45309', 0),
    (gen_random_uuid(), 'cleaning',    '#0e7490', 1),
    (gen_random_uuid(), 'out_of_service', '#991b1b', 2),
    (gen_random_uuid(), 'water_damage', '#0369a1', 3),
    (gen_random_uuid(), 'electrical',  '#a16207', 4),
    (gen_random_uuid(), 'construction', '#6d28d9', 5),
    (gen_random_uuid(), 'contagion',   '#be123c', 6),
    (gen_random_uuid(), 'buffer',      '#4b5563', 7)
ON CONFLICT (code) DO NOTHING;

INSERT INTO block_reason_translations (reason_id, locale, label)
SELECT id, 'fr', 'Maintenance'          FROM block_reasons WHERE code = 'maintenance'
UNION ALL SELECT id, 'en', 'Maintenance'    FROM block_reasons WHERE code = 'maintenance'
UNION ALL SELECT id, 'de', 'Wartung'        FROM block_reasons WHERE code = 'maintenance'
UNION ALL SELECT id, 'fr', 'Nettoyage'      FROM block_reasons WHERE code = 'cleaning'
UNION ALL SELECT id, 'en', 'Cleaning'       FROM block_reasons WHERE code = 'cleaning'
UNION ALL SELECT id, 'de', 'Reinigung'      FROM block_reasons WHERE code = 'cleaning'
UNION ALL SELECT id, 'fr', 'Hors service'   FROM block_reasons WHERE code = 'out_of_service'
UNION ALL SELECT id, 'en', 'Out of service' FROM block_reasons WHERE code = 'out_of_service'
UNION ALL SELECT id, 'de', 'Außer Betrieb'  FROM block_reasons WHERE code = 'out_of_service'
UNION ALL SELECT id, 'fr', 'Dégât des eaux' FROM block_reasons WHERE code = 'water_damage'
UNION ALL SELECT id, 'en', 'Water damage'   FROM block_reasons WHERE code = 'water_damage'
UNION ALL SELECT id, 'de', 'Wasserschaden'  FROM block_reasons WHERE code = 'water_damage'
UNION ALL SELECT id, 'fr', 'Panne électrique' FROM block_reasons WHERE code = 'electrical'
UNION ALL SELECT id, 'en', 'Electrical fault' FROM block_reasons WHERE code = 'electrical'
UNION ALL SELECT id, 'de', 'Stromausfall'   FROM block_reasons WHERE code = 'electrical'
UNION ALL SELECT id, 'fr', 'Travaux'        FROM block_reasons WHERE code = 'construction'
UNION ALL SELECT id, 'en', 'Construction'   FROM block_reasons WHERE code = 'construction'
UNION ALL SELECT id, 'de', 'Bauarbeiten'    FROM block_reasons WHERE code = 'construction'
UNION ALL SELECT id, 'fr', 'Contagion'      FROM block_reasons WHERE code = 'contagion'
UNION ALL SELECT id, 'en', 'Contagion'      FROM block_reasons WHERE code = 'contagion'
UNION ALL SELECT id, 'de', 'Ansteckung'     FROM block_reasons WHERE code = 'contagion'
UNION ALL SELECT id, 'fr', 'Marge de sécurité' FROM block_reasons WHERE code = 'buffer'
UNION ALL SELECT id, 'en', 'Safety buffer'  FROM block_reasons WHERE code = 'buffer'
UNION ALL SELECT id, 'de', 'Sicherheitspuffer' FROM block_reasons WHERE code = 'buffer'
ON CONFLICT DO NOTHING;
