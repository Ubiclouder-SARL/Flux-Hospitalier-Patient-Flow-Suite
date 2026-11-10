-- Unit profiles: the middle layer between the hospital's defaults and a room.
--
-- The nine room attributes existed but could only be set room by room. In a
-- 129-bed hospital that is 1161 checkboxes, and nobody fills them correctly.
-- Most of them are also not room facts: "quiet zone" is a property of a ward,
-- "near the nurses' base" is a property of a floor plan. Only the bathroom,
-- the window, isolation and the accessibility of the room itself are facts
-- about the door.
--
-- A profile is the answer, and it is a *registry* rather than a fixed enum on
-- purpose: three values cover the demo, but the field has USLD, MAS, FAM,
-- foyer de vie and IME, and a hospital that cannot add one will fork the
-- product. Same shape as `room_types`: a code, an attribute default set, an
-- ordered list, a retired flag and a translation table.
--
-- The engine never reads `profile_code`. It reads the *resolved* room
-- attributes. A preset that the matcher branched on would be three engines
-- wearing one coat.
CREATE TABLE IF NOT EXISTS unit_profiles (
    id         uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    code       text NOT NULL UNIQUE,
    -- Attribute name -> true. Attributes absent from the object default to
    -- false. Stored as jsonb so adding a tenth attribute later needs no
    -- migration: the reader ignores names it does not know.
    attrs      jsonb NOT NULL DEFAULT '{}'::jsonb,
    sort_order integer NOT NULL DEFAULT 0,
    is_active  boolean NOT NULL DEFAULT true
);

CREATE TABLE IF NOT EXISTS unit_profile_translations (
    profile_id uuid NOT NULL REFERENCES unit_profiles(id) ON DELETE CASCADE,
    locale     text NOT NULL,
    label      text NOT NULL,
    PRIMARY KEY (profile_id, locale)
);

INSERT INTO unit_profiles (id, code, attrs, sort_order)
VALUES
    -- The default profile carries no opinion, so a unit that has never been
    -- configured behaves exactly as it did before profiles existed.
    (gen_random_uuid(), 'general',  '{}'::jsonb, 0),
    (gen_random_uuid(), 'ehpad',    '{"quiet": true, "near_nurses_base": true, "private_bath": true}'::jsonb, 1),
    (gen_random_uuid(), 'handicap', '{"accessible": true}'::jsonb, 2),
    (gen_random_uuid(), 'autisme',  '{"quiet": true}'::jsonb, 3)
ON CONFLICT (code) DO NOTHING;

INSERT INTO unit_profile_translations (profile_id, locale, label)
SELECT id, 'fr', 'Hôpital général'   FROM unit_profiles WHERE code = 'general'
UNION ALL SELECT id, 'en', 'General hospital' FROM unit_profiles WHERE code = 'general'
UNION ALL SELECT id, 'de', 'Allgemeinkrankenhaus' FROM unit_profiles WHERE code = 'general'
UNION ALL SELECT id, 'fr', 'EHPAD / long séjour' FROM unit_profiles WHERE code = 'ehpad'
UNION ALL SELECT id, 'en', 'Care home / long stay' FROM unit_profiles WHERE code = 'ehpad'
UNION ALL SELECT id, 'de', 'Pflegeheim / Langzeit' FROM unit_profiles WHERE code = 'ehpad'
UNION ALL SELECT id, 'fr', 'Handicap' FROM unit_profiles WHERE code = 'handicap'
UNION ALL SELECT id, 'en', 'Disability' FROM unit_profiles WHERE code = 'handicap'
UNION ALL SELECT id, 'de', 'Behinderung' FROM unit_profiles WHERE code = 'handicap'
UNION ALL SELECT id, 'fr', 'Autisme / sensoriel' FROM unit_profiles WHERE code = 'autisme'
UNION ALL SELECT id, 'en', 'Autism / sensory' FROM unit_profiles WHERE code = 'autisme'
UNION ALL SELECT id, 'de', 'Autismus / sensorisch' FROM unit_profiles WHERE code = 'autisme'
ON CONFLICT DO NOTHING;

-- Every unit points at a profile, and the default is explicit. A nullable
-- profile would be a third state ("no profile") that every reader would have
-- to handle and every screen render as a dash.
ALTER TABLE units
    ADD COLUMN IF NOT EXISTS profile_code text NOT NULL DEFAULT 'general'
    REFERENCES unit_profiles(code);

-- Room attributes become overrides: NULL means "inherit the unit's profile",
-- true/false means "decided for this room".
--
-- Existing false values become NULL rather than staying false. On a fresh
-- install a room that has not been configured should follow its ward; keeping
-- the stored `false` would make every pre-existing room an explicit veto of
-- its unit's defaults, which is the opposite of what the operator meant.
ALTER TABLE rooms ALTER COLUMN attr_single          DROP NOT NULL;
ALTER TABLE rooms ALTER COLUMN attr_private_bath    DROP NOT NULL;
ALTER TABLE rooms ALTER COLUMN attr_window          DROP NOT NULL;
ALTER TABLE rooms ALTER COLUMN attr_quiet           DROP NOT NULL;
ALTER TABLE rooms ALTER COLUMN attr_near_nurses_base DROP NOT NULL;
ALTER TABLE rooms ALTER COLUMN attr_accessible      DROP NOT NULL;
ALTER TABLE rooms ALTER COLUMN attr_bariatric       DROP NOT NULL;
ALTER TABLE rooms ALTER COLUMN attr_isolation       DROP NOT NULL;
ALTER TABLE rooms ALTER COLUMN attr_monitored       DROP NOT NULL;

UPDATE rooms SET
    attr_single          = NULLIF(attr_single, false),
    attr_private_bath    = NULLIF(attr_private_bath, false),
    attr_window          = NULLIF(attr_window, false),
    attr_quiet           = NULLIF(attr_quiet, false),
    attr_near_nurses_base = NULLIF(attr_near_nurses_base, false),
    attr_accessible      = NULLIF(attr_accessible, false),
    attr_bariatric       = NULLIF(attr_bariatric, false),
    attr_isolation       = NULLIF(attr_isolation, false),
    attr_monitored       = NULLIF(attr_monitored, false);
