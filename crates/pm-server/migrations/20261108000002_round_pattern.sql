-- The Tournée pattern (Phase B).
--
-- A hairdresser's morning, a cleaning crew's walk through a ward, a meal
-- trolley and a technician's route are the same object: one person, one zone,
-- an ordered list of stops, a status per stop.
--
-- Building that once, in one pair of tables, is the point. Hygiène, Repas,
-- Services and Matériel each get rounds for free instead of each inventing a
-- slightly different one that cannot be compared on a wall board or reported
-- on together.
--
-- `module_id` lives on the row because the storage is shared: a cleaning round
-- and a delivery round sit side by side and must be told apart without giving
-- every module its own schema.
--
-- The location columns on a stop are all optional and get as specific as the
-- module needs — a meal delivery stops at a unit, a haircut stops at a bed.
-- The round does not care which; it only cares that stops are ordered and each
-- one closes.

CREATE TABLE IF NOT EXISTS rounds (
    id             uuid PRIMARY KEY,
    module_id      text NOT NULL,
    -- Flavour within the module: cleaning · delivery · grooming · inspection.
    kind           text NOT NULL,
    label          text,
    crew_user_id   uuid REFERENCES users(id) ON DELETE SET NULL,
    -- The zone, as the module defines it: {building_id, unit_ids, floor…}.
    -- JSON rather than columns because a round's zone is genuinely variable,
    -- and narrowing it to one shape would break the first module that differs.
    zone           jsonb NOT NULL DEFAULT '{}'::jsonb,
    starts_at      timestamptz,
    ends_at        timestamptz,
    status         text NOT NULL DEFAULT 'planned'
                     CHECK (status IN ('planned', 'in_progress', 'completed', 'cancelled')),
    created_at     timestamptz NOT NULL DEFAULT now(),
    updated_at     timestamptz NOT NULL DEFAULT now()
);

-- A crew's day, and the wall board's "rounds today", are both looked up this way.
CREATE INDEX IF NOT EXISTS idx_rounds_module_status ON rounds (module_id, status);
CREATE INDEX IF NOT EXISTS idx_rounds_crew ON rounds (crew_user_id, starts_at);

CREATE TABLE IF NOT EXISTS round_stops (
    id            uuid PRIMARY KEY,
    round_id      uuid NOT NULL REFERENCES rounds(id) ON DELETE CASCADE,
    -- Walk order. Unique per round: a stop list that can reorder under a crew
    -- mid-tour is a crew that misses rooms.
    seq           integer NOT NULL,
    unit_id       uuid REFERENCES units(id) ON DELETE SET NULL,
    room_id       uuid REFERENCES rooms(id) ON DELETE SET NULL,
    bed_id        uuid REFERENCES beds(id) ON DELETE SET NULL,
    stay_id       uuid REFERENCES stays(id) ON DELETE SET NULL,
    -- What is being done here, in the module's own vocabulary
    -- (`terminal_clean`, `meal_dinner`, `shampooing`, …).
    service_code  text,
    -- `skipped` is distinct from "not yet reached": a room nobody got to has
    -- to show as a gap, not as silence.
    status        text NOT NULL DEFAULT 'pending'
                    CHECK (status IN ('pending', 'in_progress', 'done', 'skipped')),
    done_at       timestamptz,
    note          text,
    created_at    timestamptz NOT NULL DEFAULT now(),
    UNIQUE (round_id, seq)
);

CREATE INDEX IF NOT EXISTS idx_round_stops_round ON round_stops (round_id, seq);
-- "Which stops still concern this unit?" — the unit-level hygiene screen.
CREATE INDEX IF NOT EXISTS idx_round_stops_unit ON round_stops (unit_id, status);
