-- Hygiène: make the turnover cycle report what actually happens.
--
-- Two defects here, and both made the module's central number lie. A third
-- only appears on the way up, and is handled at the bottom of this file.
--
-- 1. `inspected` was a state nothing could reach. The module's own rule is
--    that a bed becomes free *at* inspection, so a passing inspection lands
--    on `released` directly and `inspected` was never written. Three readers
--    were still looking for it, which made `awaiting_inspection` structurally
--    zero: the one figure a cleaning supervisor watches was permanently empty,
--    and a room the crew had finished cleaning dropped out of the backlog
--    entirely, because the backlog formula excludes nothing else.
--
--    The honest state set is the one the code already walks. `cleaned` means
--    "the crew says it is done, and the bed stays under lock until somebody
--    signs for it" — which is exactly what awaiting inspection means. The
--    board now counts `cleaned` there, and reports `released` on its own.
--
-- 2. `block_id` was never written. A turnover lays one Verrou per bed, so a
--    three-bed room is three locks, and a single uuid column could not hold
--    them; the ids were built and thrown away. Release then called
--    lift_verrous_of_kind(bed, 'cleaning'), which deletes *every* cleaning
--    Verrou on that bed. Two turnovers sharing a bed unlocked each other:
--    finishing room 104 freed a bed that room 107's terminal clean was still
--    holding, and any cleaning lock a third job had laid vanished with it.
--
--    The join table below records the locks a turnover actually laid, so
--    release lifts exactly those. `lift_verrous_of_kind` goes back to being
--    what its documentation always claimed: a safety net for locks whose
--    owner was never recorded, not the main path.

-- The locks this turnover owns: one row per bed the job covers.
CREATE TABLE IF NOT EXISTS hk_turnover_blocks (
    turnover_id  uuid NOT NULL REFERENCES hk_turnovers(id) ON DELETE CASCADE,
    block_id     uuid NOT NULL REFERENCES bed_blocks(id) ON DELETE CASCADE,
    PRIMARY KEY (turnover_id, block_id)
);

-- Release looks up by turnover. The reverse query — who owns this lock, and
-- why is this bed still blocked — is what makes a stuck bed explainable
-- instead of mysterious.
CREATE INDEX IF NOT EXISTS idx_hk_turnover_blocks_block
    ON hk_turnover_blocks (block_id);

-- Backfill: the locks the live jobs were already holding.
--
-- A hospital upgrades with jobs in flight. Their Verrous exist, the ownership
-- table does not, and without this pass those locks become orphans: the crew
-- signs off, the release finds nothing it owns, reports no freed beds, and the
-- bed stays blocked under a lock nobody can point to. That is the same failure
-- this migration exists to remove, arriving through the upgrade path instead of
-- the code path.
--
-- The match is the transaction they were created in. `lay_verrou` and the
-- turnover's INSERT commit together, so the two timestamps are the same instant
-- — measured on live data, the delta is 0.000 for the true owner and hundreds
-- of thousands of seconds for every other block on the same bed. A tight window
-- therefore separates an owner from a coincidence without guessing.
--
-- Only unowned locks are claimed, so a re-run cannot hand the same lock to two
-- jobs. A live job that finds no lock of its own is left owning none, which is
-- the truth: whatever it held was already lifted.
INSERT INTO hk_turnover_blocks (turnover_id, block_id)
SELECT t.id, k.id
  FROM hk_turnovers t
  JOIN bed_blocks k
    ON k.kind = 'cleaning'
   AND (k.bed_id = t.bed_id
        OR (t.bed_id IS NULL AND k.bed_id IN (
               SELECT id FROM beds WHERE room_id = t.room_id AND is_active)))
 WHERE t.state IN ('dirty', 'in_progress', 'cleaned')
   AND abs(extract(epoch FROM (k.created_at - t.created_at))) <= 5
   AND NOT EXISTS (
       SELECT 1 FROM hk_turnover_blocks x WHERE x.block_id = k.id
   );

-- The dead column. Never written by any code path, so there is nothing to
-- carry into the join table.
ALTER TABLE hk_turnovers DROP COLUMN IF EXISTS block_id;

-- Retire the unreachable state.
--
-- Deliberately not preceded by an UPDATE that reclassifies stray `inspected`
-- rows. If any row somehow carries that state, the new CHECK fails the
-- migration loudly, which is the right outcome: silently relabelling work
-- nobody inspected as `released` would be exactly the kind of unfounded
-- all-clear this module exists to prevent.
ALTER TABLE hk_turnovers DROP CONSTRAINT IF EXISTS hk_turnovers_state_check;
ALTER TABLE hk_turnovers
    ADD CONSTRAINT hk_turnovers_state_check
    CHECK (state IN ('dirty', 'in_progress', 'cleaned', 'released', 'aborted'));
