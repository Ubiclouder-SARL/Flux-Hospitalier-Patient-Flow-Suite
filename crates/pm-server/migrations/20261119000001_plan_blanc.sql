-- Plan Blanc: the surge plan as an event, with an undo that knows what it undoes.
--
-- The load-bearing idea in this file is `pb_opened_beds`. A plan blanc opens
-- beds, and the crisis ends by closing them. The naive close is a sweep — "set
-- every surge bed inactive" — and a sweep is how the hygiene module lost two
-- turnovers' locks to each other (see 20261118000001_hygiene_cycle.sql). A
-- plan blanc can run while a second one is being prepared, while a bed was
-- already inactive for reasons of its own, and while a ward has taken a surge
-- bed and given it a name. Closing by ownership is the difference between a
-- hospital that knows which beds it just took out of the surge and one that
-- merely hopes it got them all.
--
-- Every row here is a thing this activation did, so the lift can undo exactly
-- that and nothing more.

-- The event itself.
--
-- Levels are deliberately absent. Plan blanc / plan noir / GRPG is a taxonomy
-- of *reasons*, and the reason is free text the person triggering it types.
-- An enum here would invite a mapping nobody agreed to and would change what
-- the trigger button means.
CREATE TABLE IF NOT EXISTS pb_activations (
    id             uuid PRIMARY KEY,
    status         text NOT NULL CHECK (status IN ('active', 'lifted')),
    -- Why the plan was triggered. Free text on purpose: it is the sentence a
    -- real person needs to be able to write, not a code from a list.
    trigger_reason text NOT NULL,
    triggered_by   uuid REFERENCES users(id) ON DELETE SET NULL,
    triggered_at   timestamptz NOT NULL DEFAULT now(),
    lifted_by      uuid REFERENCES users(id) ON DELETE SET NULL,
    lifted_at      timestamptz,
    lift_reason    text,
    created_at     timestamptz NOT NULL DEFAULT now()
);

-- One crisis at a time.
--
-- Two concurrent activations would each own a set of surge beds and each try
-- to close "the" surge, which is exactly the ambiguity this table exists to
-- remove. The database enforces it rather than leaving it to the UI, because
-- two people in two rooms pressing a button is the whole point of a crisis.
CREATE UNIQUE INDEX IF NOT EXISTS pb_one_active_activation
    ON pb_activations (status) WHERE status = 'active';

-- The beds this activation opened, and how each one came to be.
--
-- The `source` is what the lift reads to decide what "undo" means, because
-- the five sources undo differently:
--
--   headroom     a bed row we inserted into a room that had spare capacity.
--   open_space   the same, in a room converted for the crisis.
--   reactivated  an existing bed we set is_active = true. Its own row says
--                whether we were the ones who set it, because we only record
--                a bed here when this activation changed it.
--   moved        a bed made available because a patient was moved off it.
--                Nothing to undo: the move is a real event that stands.
--   delestage    a bed a human declared released for the crisis. The bed's
--                actual state is the ward's doing, not ours.
--
-- `bed_id` is nullable and `bed_label` is stored beside it, for the same
-- reason `pb_delegations.to_name` is: this row is evidence of what happened
-- at the time, and it has to still read correctly after the thing it points
-- at is gone.
--
-- It has to be gone sometimes. `rooms.capacity` is enforced against *every*
-- bed row in the room, not just the active ones — that is how `create_bed`
-- guards it — so a retired surge bed keeps occupying a place that no longer
-- exists. Leave those rows behind and two things break at once: the room's
-- stated capacity cannot come back down without the row count exceeding it,
-- and the retired rows then block anyone adding a real bed there later, with
-- a message about a room that "already has" beds nobody can see.
--
-- So the lift deletes the surge beds it inserted, when nothing stands in the
-- way, and keeps the record here.
CREATE TABLE IF NOT EXISTS pb_opened_beds (
    id            uuid PRIMARY KEY,
    activation_id uuid NOT NULL REFERENCES pb_activations(id) ON DELETE CASCADE,
    bed_id        uuid REFERENCES beds(id) ON DELETE SET NULL,
    -- Kept because the bed may not be there to join to.
    bed_label     text NOT NULL,
    source        text NOT NULL CHECK (source IN ('headroom', 'open_space', 'reactivated', 'moved', 'delestage')),
    note          text,
    opened_at     timestamptz NOT NULL DEFAULT now(),
    -- When the lift got to this row. Not whether it succeeded: `closed_as`
    -- says that. A `held` bed has a closed_at and is still standing.
    closed_at     timestamptz,
    closed_as     text CHECK (closed_as IN ('removed', 'retired', 'restored', 'left', 'held'))
);

-- What the five `closed_as` values mean, because the lift has to be able to
-- say which it did rather than guess:
--
--   removed    a bed this activation inserted, carrying no stay at all.
--              Deleted. The room is exactly as it was.
--   retired    a bed this activation inserted that carries stay history, so
--              the platform's own rule forbids deleting it. Set inactive.
--   restored   a bed this activation reactivated, put back to inactive —
--              which is how this activation found it. The existence of this
--              row is that proof, so no `was_active` column is needed.
--   left       a bed made available by a move or a declared délestage. The
--              event behind it is real and stands; nothing here undoes it.
--   held       the lift could NOT close this bed: a patient is in it, or an
--              admission is planned into it. Reported, never forced.
--
-- A `retired` bed is the one case where the room keeps a row it did not have.
-- The lift reports it against the room's capacity so the gap is visible rather
-- than silent, and an admin can clear it once the history is archived.

-- Every read here is "the beds of this activation", so the FK needs an index
-- of its own now that the primary key is a surrogate.
CREATE INDEX IF NOT EXISTS idx_pb_opened_beds_activation
    ON pb_opened_beds (activation_id);

-- Which activation opened a given bed is the reverse question a ward asks
-- mid-crisis: "this bed is on my board and I did not make it, who did?"
CREATE INDEX IF NOT EXISTS idx_pb_opened_beds_bed
    ON pb_opened_beds (bed_id);

-- Rooms whose capacity this activation raised.
--
-- Putting a bed in a corridor means the room that corridor belongs to holds
-- more beds than its description says. Raising `rooms.capacity` is the only
-- way to make that legal under the existing bed-count guard, and an
-- unrepaired raise silently re-describes the building after the crisis is
-- over. So the previous value is kept and the lift puts it back.
--
-- The restore is refused, and reported, when the room now holds more bed rows
-- than it did before — the same all-rows count `create_bed` guards against,
-- so the two never disagree about how full a room is. Lowering capacity below
-- the row count would make the room's own row a lie in the other direction,
-- which is worse than leaving it wide.
CREATE TABLE IF NOT EXISTS pb_room_expansions (
    activation_id     uuid NOT NULL REFERENCES pb_activations(id) ON DELETE CASCADE,
    room_id           uuid NOT NULL REFERENCES rooms(id) ON DELETE CASCADE,
    previous_capacity smallint NOT NULL,
    raised_to         smallint NOT NULL CHECK (raised_to > previous_capacity),
    restored_at       timestamptz,
    restored_capacity smallint,
    PRIMARY KEY (activation_id, room_id)
);

-- Per-unit undertakings, declared by a named human.
--
-- This is the délestage half: "this unit will free four beds for the crisis".
-- It records the *bed consequence* and nothing else. It does not record the
-- clinical decision behind it, the procedure that was postponed, or which
-- patient is being moved — none of which belongs in a non-clinical platform,
-- and all of which would turn a capacity number into a medical record.
--
-- A target is a promise, not a state. It is never reconciled automatically
-- against actual discharges, because a target that silently becomes true or
-- false depending on someone else's timing is a number nobody can act on.
CREATE TABLE IF NOT EXISTS pb_unit_targets (
    id            uuid PRIMARY KEY,
    activation_id uuid NOT NULL REFERENCES pb_activations(id) ON DELETE CASCADE,
    unit_id       uuid NOT NULL REFERENCES units(id) ON DELETE CASCADE,
    free_beds     smallint NOT NULL DEFAULT 0 CHECK (free_beds >= 0),
    take_beds     smallint NOT NULL DEFAULT 0 CHECK (take_beds >= 0),
    declared_by   uuid REFERENCES users(id) ON DELETE SET NULL,
    declared_at   timestamptz NOT NULL DEFAULT now(),
    note          text,
    UNIQUE (activation_id, unit_id)
);

-- Nominative recall.
--
-- The boundary on this table is the reason it exists. We call a person by
-- name and record when they say they can be here. We do not record their
-- contract, their hours, their rate, whether they are on astreinte, or who
-- covers their absence. `role_label` is free text ("IDE de bloc") for the
-- person making the call, not a post in an establishment plan.
--
-- `expected_at` is what the caller was told, not a shift assignment. It is
-- what makes the recall list answer "who is coming and when" without becoming
-- a roster.
CREATE TABLE IF NOT EXISTS pb_recalls (
    id              uuid PRIMARY KEY,
    activation_id   uuid NOT NULL REFERENCES pb_activations(id) ON DELETE CASCADE,
    full_name       text NOT NULL CHECK (full_name <> ''),
    role_label      text NOT NULL DEFAULT '',
    contact         text,
    status          text NOT NULL DEFAULT 'to_call'
                    CHECK (status IN ('to_call', 'called', 'acknowledged', 'unreachable', 'declined')),
    expected_at     timestamptz,
    acknowledged_at timestamptz,
    note            text,
    called_by       uuid REFERENCES users(id) ON DELETE SET NULL,
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_pb_recalls_activation
    ON pb_recalls (activation_id, status);

-- Who holds command over what, for how long.
--
-- `to_name` is stored alongside the user id rather than joined away: a
-- delegation is evidence of who was told what at the time, and it has to
-- still read correctly if that account is later renamed or removed.
CREATE TABLE IF NOT EXISTS pb_delegations (
    id            uuid PRIMARY KEY,
    activation_id uuid NOT NULL REFERENCES pb_activations(id) ON DELETE CASCADE,
    from_user     uuid REFERENCES users(id) ON DELETE SET NULL,
    to_user       uuid REFERENCES users(id) ON DELETE SET NULL,
    to_name       text NOT NULL CHECK (to_name <> ''),
    scope         text NOT NULL CHECK (scope <> ''),
    since         timestamptz NOT NULL DEFAULT now(),
    until_at      timestamptz,
    note          text,
    created_at    timestamptz NOT NULL DEFAULT now()
);

-- The crisis log.
--
-- Narrative only. Every fact a screen needs about state lives in the tables
-- above and is derived from them; this table holds the things that happened
-- which no state column can express — "14h20 arrivée de la cellule de
-- crise", "16h00 rupture du stock de draps". A log that also carried state
-- would be a second source of truth about the surge, and second sources of
-- truth are what this whole file is built to avoid.
CREATE TABLE IF NOT EXISTS pb_journal (
    id            uuid PRIMARY KEY,
    activation_id uuid NOT NULL REFERENCES pb_activations(id) ON DELETE CASCADE,
    entry_at      timestamptz NOT NULL DEFAULT now(),
    written_by    uuid REFERENCES users(id) ON DELETE SET NULL,
    text          text NOT NULL CHECK (text <> '')
);

CREATE INDEX IF NOT EXISTS idx_pb_journal_activation
    ON pb_journal (activation_id, entry_at);
