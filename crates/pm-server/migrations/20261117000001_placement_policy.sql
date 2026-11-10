-- A ward's matching policy: what matters, and what gets stricter.
--
-- The demand already carries its own hard requirements (`required_attrs`), and
-- the universal hard set — occupied, blocked, full, sex, inactive — lives in
-- code and is not configurable. What differs between an acute ward and an
-- EHPAD is not *what is possible*, it is *what counts*: proximity dominates in
-- acute care, occupant compatibility dominates when someone is moving in for
-- years, and a resident cannot be moved next week to fix a mismatch.
--
-- So the policy carries three things:
--
--   * `weights` — the scoring coefficients `rank_candidates` already used,
--     moved out of code so a long-stay ward can set proximity to zero.
--   * `escalate` — check code -> the severity to raise it to. Only ever
--     upward: a profile may tighten a warning into a block, never soften a
--     block into a warning. The same rule the compatibility matrix already
--     uses for unit overrides.
--   * `ignore` — check codes to drop. Applied only to warnings and infos;
--     "ignore that the room is full" is not a policy, it is a bug.
--
-- The `general` profile is the hospital default. Every other profile is
-- layered on top of it, so a hospital configures once and a ward deviates only
-- where it differs.
ALTER TABLE unit_profiles
    ADD COLUMN IF NOT EXISTS policy jsonb NOT NULL DEFAULT '{}'::jsonb;

ALTER TABLE unit_profiles
    DROP CONSTRAINT IF EXISTS unit_profiles_policy_is_object;
ALTER TABLE unit_profiles
    ADD CONSTRAINT unit_profiles_policy_is_object
    CHECK (jsonb_typeof(policy) = 'object');

-- Seed the default weights on the hospital profile so the admin sees the
-- numbers it is actually running, rather than an empty form that silently
-- means "the code defaults".
UPDATE unit_profiles
   SET policy = jsonb_build_object(
       'weights', jsonb_build_object(
           'same_unit', 40,
           'same_pole', 25,
           'primary_specialty', 15,
           'overflow', -30,
           'grade_surplus', 5,
           'grade_surplus_cap', 15,
           'band_allowed', 10,
           'no_mixed_bands', 5,
           'move_penalty', -10
       )
   )
 WHERE code = 'general'
   AND policy = '{}'::jsonb;
