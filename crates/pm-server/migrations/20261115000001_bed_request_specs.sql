-- Bed requests gain their specifications.
--
-- The negotiation board could already ask "who needs a bed, where, and when".
-- It could not ask *what kind* of bed: a request carried a required grade and
-- nothing else, so a wheelchair user could not demand an accessible room and a
-- patient who cannot cope with noise could not demand a quiet one. The engine
-- already knew about nine room attributes; the request was the half that was
-- silent.
--
-- Two separate columns rather than one, because the two behave differently:
--
--   * `required_attrs` is a hard constraint. A missing one is a Block, the
--     same weight as "this bed is occupied". An admin can still override it,
--     because refusing to admit someone over a bathroom is a decision a human
--     may make — but the machine will not make it silently.
--
--   * `preferred_attrs` is a score. Attributes map to weights; a bed that has
--     one scores higher and a bed that lacks one is not penalised. "Preferred"
--     that could block would be required wearing a different name.
--
-- `preset_code` names the market the request came in under ("ehpad",
-- "handicap", "autisme"). It is stored for reporting and never read by the
-- matching engine: the moment `match preset_code` appears in placement logic,
-- there are three engines wearing one coat. The requirements are the truth;
-- the preset is a label on top of them.
ALTER TABLE bed_requests
    ADD COLUMN IF NOT EXISTS required_attrs  jsonb NOT NULL DEFAULT '[]'::jsonb,
    ADD COLUMN IF NOT EXISTS preferred_attrs jsonb NOT NULL DEFAULT '{}'::jsonb,
    ADD COLUMN IF NOT EXISTS preset_code     text;

-- A required-attrs column that is not an array would deserialize into a shape
-- the API never sends, so it is refused at the boundary rather than at read
-- time where it would surface as a 500 on the board.
ALTER TABLE bed_requests
    DROP CONSTRAINT IF EXISTS bed_requests_required_attrs_is_array;
ALTER TABLE bed_requests
    ADD CONSTRAINT bed_requests_required_attrs_is_array
    CHECK (jsonb_typeof(required_attrs) = 'array');

ALTER TABLE bed_requests
    DROP CONSTRAINT IF EXISTS bed_requests_preferred_attrs_is_object;
ALTER TABLE bed_requests
    ADD CONSTRAINT bed_requests_preferred_attrs_is_object
    CHECK (jsonb_typeof(preferred_attrs) = 'object');
