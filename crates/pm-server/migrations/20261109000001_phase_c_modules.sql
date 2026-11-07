-- Phase C: the six modules.
--
-- Everything here hangs off the spine (`beds`, `rooms`, `units`, `stays`,
-- `patients`) and nothing here changes it. That is the point: the bed board keeps
-- working exactly as it did, and these tables describe the work that happens
-- *around* a bed.
--
-- Two rules hold throughout:
--
--   * **Availability is never stored twice.** A module that takes a bed out of
--     service lays a row in `bed_blocks` (the Verrou) and lets the state fall
--     out of it. No module gets its own "unavailable" flag, because two flags
--     that can disagree is exactly how a hospital ends up double-booking.
--   * **Rounds are shared storage.** `rounds` / `round_stops` already exist and
--     carry a `module_id`, so a cleaning walk and a meal trolley are the same
--     object and compare on one board. The `*_stop_id` columns below point back
--     into it.
--
-- Deliberately absent: money. The rental tables track who holds what and whether
-- it came back, not what it costs. Rates, deposits and the finance export are a
-- separate decision on top of a working loan cycle, not a precondition for one.

-- ===========================================================================
-- C1 · Hygiène / Nettoyage
-- ===========================================================================

-- One room (or one bed) that has to be turned over.
--
-- The state machine is the whole module: a bed becomes free at *inspection*, not
-- on a timer. `released` is the only state that lifts the cleaning Verrou, and
-- nothing reaches it without a named inspector. A bed that "probably got cleaned"
-- is a bed that gets assigned to an admission anyway.
CREATE TABLE IF NOT EXISTS hk_turnovers (
    id                uuid PRIMARY KEY,
    room_id           uuid NOT NULL REFERENCES rooms(id) ON DELETE CASCADE,
    -- A whole-room turnover leaves this null; a single-bed turnover names the bed.
    bed_id            uuid REFERENCES beds(id) ON DELETE CASCADE,
    -- The stay that just ended, kept so the turnover can say what it followed.
    departed_stay_id  uuid REFERENCES stays(id) ON DELETE SET NULL,
    kind              text NOT NULL DEFAULT 'standard'
                        CHECK (kind IN ('standard', 'terminal', 'discharge', 'scheduled')),
    state             text NOT NULL DEFAULT 'dirty'
                        CHECK (state IN ('dirty', 'in_progress', 'cleaned', 'inspected', 'released', 'aborted')),
    -- Back-link into the shared round storage when this job arrived as a stop.
    round_stop_id     uuid REFERENCES round_stops(id) ON DELETE SET NULL,
    -- The Verrou laid for the duration. Lifted exactly when state -> released.
    block_id          uuid REFERENCES bed_blocks(id) ON DELETE SET NULL,
    started_at        timestamptz,
    cleaned_at        timestamptz,
    inspected_at      timestamptz,
    inspected_by      uuid REFERENCES users(id) ON DELETE SET NULL,
    released_at       timestamptz,
    note              text,
    created_at        timestamptz NOT NULL DEFAULT now()
);

-- The hot query is "what is still dirty in my unit", which is this index.
CREATE INDEX IF NOT EXISTS idx_hk_turnovers_state ON hk_turnovers(state, room_id);
CREATE INDEX IF NOT EXISTS idx_hk_turnovers_bed ON hk_turnovers(bed_id, state);

-- Checklist templates, per turnover kind. Free-form `code` so a site can add
-- `terminal_clean: bathroom_disinfect` without a migration.
CREATE TABLE IF NOT EXISTS hk_checklist_items (
    id          uuid PRIMARY KEY,
    kind        text NOT NULL,
    code        text NOT NULL,
    label       text NOT NULL,
    required    boolean NOT NULL DEFAULT true,
    sort_order  integer NOT NULL DEFAULT 0,
    UNIQUE (kind, code)
);

-- Results. Checkbox + who + when: a drawn signature would imply a legal weight
-- this app is not positioned to carry, and a name on a shared ward terminal is
-- both more honest and harder to fake than a squiggle.
CREATE TABLE IF NOT EXISTS hk_turnover_checks (
    turnover_id  uuid NOT NULL REFERENCES hk_turnovers(id) ON DELETE CASCADE,
    item_code    text NOT NULL,
    checked      boolean NOT NULL DEFAULT false,
    checked_by   uuid REFERENCES users(id) ON DELETE SET NULL,
    checked_at   timestamptz,
    PRIMARY KEY (turnover_id, item_code)
);

-- ===========================================================================
-- C2 · Matériel & Maintenance
-- ===========================================================================

-- The asset register.
--
-- A bed *slot* (`beds`) is architecture: a position in a room that can hold a
-- patient. An `asset` is the physical object standing in it. They are separate
-- rows because when a frame breaks the slot does not disappear — the frame goes
-- to repair and another one arrives, and every historical stay must keep
-- pointing at the slot it actually used.
--
-- Location rule, and it is the only one: if `bed_id` is set the asset's location
-- *is* the bed's, resolved through `beds -> rooms -> units` and never copied.
-- Only a loose item (a spare mattress in storage, a rented TV in a room) stores
-- its own location. Two copies of one fact is two chances to be wrong.
CREATE TABLE IF NOT EXISTS assets (
    id             uuid PRIMARY KEY,
    -- bed · mattress · side_rail · bz_companion · tv · fridge · microwave ·
    -- chair · hoist · trolley · wheelchair · walker · fan · … free text.
    kind           text NOT NULL,
    label          text NOT NULL,
    serial         text,
    vendor         text,
    model          text,
    purchase_date  date,
    status         text NOT NULL DEFAULT 'in_service'
                     CHECK (status IN ('in_service', 'out_of_service', 'in_repair', 'retired', 'loaned')),
    -- Installed in a bed slot: location resolves through this, do not copy it.
    bed_id         uuid REFERENCES beds(id) ON DELETE SET NULL,
    -- Loose item: location lives here instead.
    unit_id        uuid REFERENCES units(id) ON DELETE SET NULL,
    room_id        uuid REFERENCES rooms(id) ON DELETE SET NULL,
    building_id    uuid REFERENCES buildings(id) ON DELETE SET NULL,
    -- In the rentable pool. A subset of the register, not a second register:
    -- a rented fridge and a bed frame are both things we own that can be broken.
    rentable       boolean NOT NULL DEFAULT false,
    notes          text,
    created_at     timestamptz NOT NULL DEFAULT now(),
    updated_at     timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_assets_kind_status ON assets(kind, status);
CREATE INDEX IF NOT EXISTS idx_assets_unit ON assets(unit_id, status);
CREATE INDEX IF NOT EXISTS idx_assets_room ON assets(room_id);

-- One live asset per (bed, kind). This is what makes "one asset per bed" a
-- fact rather than a convention: seeding twice, or wiring the same bed twice,
-- cannot produce two bed-assets. Retired rows are excluded so a scrapped frame
-- can be replaced without a key collision.
CREATE UNIQUE INDEX IF NOT EXISTS assets_bed_kind_live
    ON assets(bed_id, kind)
    WHERE bed_id IS NOT NULL AND status <> 'retired';

-- Work orders. The target is an asset *or* a place *or* a building system, so
-- every column is optional and at least one is expected. "Door won't close in
-- room 214" has no asset row and should still be raiseable.
CREATE TABLE IF NOT EXISTS work_orders (
    id            uuid PRIMARY KEY,
    asset_id      uuid REFERENCES assets(id) ON DELETE SET NULL,
    unit_id       uuid REFERENCES units(id) ON DELETE SET NULL,
    room_id       uuid REFERENCES rooms(id) ON DELETE SET NULL,
    bed_id        uuid REFERENCES beds(id) ON DELETE SET NULL,
    -- For a target with no row of its own ("boiler room", "lift 3").
    target_label  text,
    kind          text NOT NULL DEFAULT 'corrective'
                    CHECK (kind IN ('corrective', 'preventive', 'inspection')),
    priority      text NOT NULL DEFAULT 'medium'
                    CHECK (priority IN ('low', 'medium', 'high', 'urgent')),
    title         text NOT NULL,
    detail        text,
    reported_by   uuid REFERENCES users(id) ON DELETE SET NULL,
    assigned_to   uuid REFERENCES users(id) ON DELETE SET NULL,
    status        text NOT NULL DEFAULT 'open'
                    CHECK (status IN ('open', 'in_progress', 'blocked', 'done', 'cancelled')),
    due_at        timestamptz,
    started_at    timestamptz,
    closed_at     timestamptz,
    -- The Verrou laid on `bed_id` while the order is live.
    block_id      uuid REFERENCES bed_blocks(id) ON DELETE SET NULL,
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now()
);

-- The board's default query: open orders worst-first.
CREATE INDEX IF NOT EXISTS idx_wo_open ON work_orders(priority, due_at)
    WHERE status IN ('open', 'in_progress', 'blocked');
CREATE INDEX IF NOT EXISTS idx_wo_asset ON work_orders(asset_id);
CREATE INDEX IF NOT EXISTS idx_wo_assignee ON work_orders(assigned_to, status);

-- Recurring preventive maintenance. `asset_kind` lets one plan cover "every
-- bed in the hospital" without a row per bed.
CREATE TABLE IF NOT EXISTS maintenance_plans (
    id             uuid PRIMARY KEY,
    title          text NOT NULL,
    asset_kind     text NOT NULL,
    -- Narrow it to one specific asset instead of a whole kind.
    asset_id       uuid REFERENCES assets(id) ON DELETE CASCADE,
    interval_days  integer NOT NULL CHECK (interval_days > 0),
    last_done_at   timestamptz,
    next_due_at    timestamptz NOT NULL,
    assign_role    text,
    is_active      boolean NOT NULL DEFAULT true,
    created_at     timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_plans_due ON maintenance_plans(next_due_at)
    WHERE is_active;

-- Inspection results. `items` is the checklist as recorded, jsonb because every
-- kind of inspection asks different questions and pinning them to columns would
-- make the first unusual inspection the one that breaks the schema.
CREATE TABLE IF NOT EXISTS inspections (
    id             uuid PRIMARY KEY,
    work_order_id  uuid REFERENCES work_orders(id) ON DELETE SET NULL,
    asset_id       uuid NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
    plan_id        uuid REFERENCES maintenance_plans(id) ON DELETE SET NULL,
    passed         boolean NOT NULL DEFAULT true,
    checked_by     uuid REFERENCES users(id) ON DELETE SET NULL,
    checked_at     timestamptz NOT NULL DEFAULT now(),
    items          jsonb NOT NULL DEFAULT '[]'::jsonb,
    note           text
);

CREATE INDEX IF NOT EXISTS idx_inspections_asset ON inspections(asset_id, checked_at DESC);

-- ---------------------------------------------------------------------------
-- Backfill: every existing bed gets its asset.
--
-- Done here rather than left to the application because a bed that exists
-- physically but sits outside the maintenance register is an untracked
-- liability — it never gets a preventive inspection and nobody owns it when it
-- fails. The id is derived from the bed id so the insert is idempotent: run it
-- twice and nothing changes.
-- ---------------------------------------------------------------------------
INSERT INTO assets (id, kind, label, bed_id, unit_id, room_id, status)
SELECT
    md5('pm.asset.bed:' || b.id)::uuid,
    'bed',
    b.label,
    b.id,
    r.unit_id,
    r.id,
    'in_service'
FROM beds b
JOIN rooms r ON r.id = b.room_id
ON CONFLICT (id) DO NOTHING;

-- ===========================================================================
-- C3 · Repas
-- ===========================================================================

-- A menu is per unit per day per meal. `options` is the choice offered
-- [{code,label}], jsonb because the number of choices varies by unit and day and
-- a fixed set of option columns would be wrong for half the hospital.
CREATE TABLE IF NOT EXISTS meal_menus (
    id         uuid PRIMARY KEY,
    menu_date  date NOT NULL,
    meal       text NOT NULL CHECK (meal IN ('breakfast', 'lunch', 'dinner', 'supper')),
    unit_id    uuid NOT NULL REFERENCES units(id) ON DELETE CASCADE,
    title      text NOT NULL,
    options    jsonb NOT NULL DEFAULT '[]'::jsonb,
    is_active  boolean NOT NULL DEFAULT true,
    UNIQUE (menu_date, meal, unit_id)
);

-- One order per patient per meal. The unique key is the whole point: a patient
-- cannot be double-trayed, and the kitchen's "how many lunches for Pédiatrie"
-- is a count over this table, not a tally someone keeps by hand.
CREATE TABLE IF NOT EXISTS meal_orders (
    id           uuid PRIMARY KEY,
    stay_id      uuid NOT NULL REFERENCES stays(id) ON DELETE CASCADE,
    patient_id   uuid NOT NULL REFERENCES patients(id) ON DELETE CASCADE,
    unit_id      uuid REFERENCES units(id) ON DELETE SET NULL,
    order_date   date NOT NULL,
    meal         text NOT NULL CHECK (meal IN ('breakfast', 'lunch', 'dinner', 'supper')),
    menu_id      uuid REFERENCES meal_menus(id) ON DELETE SET NULL,
    option_code  text,
    note         text,
    -- An extra tray for the companion. Read from the Accompagnant pattern rather
    -- than re-asked, so the kitchen and the ward cannot disagree about whether
    -- there is a second person in the room.
    companion    boolean NOT NULL DEFAULT false,
    status       text NOT NULL DEFAULT 'pending'
                   CHECK (status IN ('pending', 'prepared', 'delivered', 'cancelled')),
    stop_id      uuid REFERENCES round_stops(id) ON DELETE SET NULL,
    created_at   timestamptz NOT NULL DEFAULT now(),
    UNIQUE (stay_id, order_date, meal)
);

CREATE INDEX IF NOT EXISTS idx_meal_orders_day ON meal_orders(order_date, meal, status);
CREATE INDEX IF NOT EXISTS idx_meal_orders_unit ON meal_orders(unit_id, order_date);

-- ===========================================================================
-- C4 · Transports
-- ===========================================================================

CREATE TABLE IF NOT EXISTS vehicles (
    id         uuid PRIMARY KEY,
    label      text NOT NULL UNIQUE,
    kind       text NOT NULL DEFAULT 'van'
                 CHECK (kind IN ('van', 'ambulance', 'wheelchair_bus', 'car')),
    seats      integer NOT NULL DEFAULT 4,
    is_active  boolean NOT NULL DEFAULT true
);

CREATE TABLE IF NOT EXISTS transport_requests (
    id               uuid PRIMARY KEY,
    stay_id          uuid REFERENCES stays(id) ON DELETE CASCADE,
    patient_id       uuid NOT NULL REFERENCES patients(id) ON DELETE CASCADE,
    kind             text NOT NULL DEFAULT 'internal'
                       CHECK (kind IN ('internal', 'inter_hospital', 'imaging', 'dialysis', 'discharge')),
    reason           text,
    scheduled_at     timestamptz NOT NULL,
    from_unit_id     uuid REFERENCES units(id) ON DELETE SET NULL,
    to_unit_id       uuid REFERENCES units(id) ON DELETE SET NULL,
    -- For a destination that is not one of our units.
    destination      text,
    needs_wheelchair boolean NOT NULL DEFAULT false,
    -- Seats the companion party needs. Comes from the Accompagnant pattern.
    companion_seats  integer NOT NULL DEFAULT 0,
    status           text NOT NULL DEFAULT 'requested'
                       CHECK (status IN ('requested', 'scheduled', 'en_route', 'done', 'cancelled', 'no_show')),
    vehicle_id       uuid REFERENCES vehicles(id) ON DELETE SET NULL,
    crew_user_id     uuid REFERENCES users(id) ON DELETE SET NULL,
    stop_id          uuid REFERENCES round_stops(id) ON DELETE SET NULL,
    completed_at     timestamptz,
    created_at       timestamptz NOT NULL DEFAULT now()
);

-- The dispatcher's board: tomorrow's runs, earliest first.
CREATE INDEX IF NOT EXISTS idx_transport_day ON transport_requests(scheduled_at, status);
CREATE INDEX IF NOT EXISTS idx_transport_crew ON transport_requests(crew_user_id, scheduled_at);

-- ===========================================================================
-- C5 · Services (+ location / prêt)
-- ===========================================================================

-- The catalogue: hairdresser, podiatrist, wheelchair, a rented TV.
CREATE TABLE IF NOT EXISTS service_items (
    id            uuid PRIMARY KEY,
    code          text NOT NULL UNIQUE,
    label         text NOT NULL,
    category      text NOT NULL DEFAULT 'grooming'
                    CHECK (category IN ('grooming', 'wellness', 'rental', 'other')),
    provider      text NOT NULL DEFAULT 'internal'
                    CHECK (provider IN ('internal', 'external')),
    duration_min  integer NOT NULL DEFAULT 30,
    is_active     boolean NOT NULL DEFAULT true
);

CREATE TABLE IF NOT EXISTS service_bookings (
    id            uuid PRIMARY KEY,
    item_id       uuid NOT NULL REFERENCES service_items(id) ON DELETE CASCADE,
    stay_id       uuid REFERENCES stays(id) ON DELETE CASCADE,
    patient_id    uuid NOT NULL REFERENCES patients(id) ON DELETE CASCADE,
    unit_id       uuid REFERENCES units(id) ON DELETE SET NULL,
    room_id       uuid REFERENCES rooms(id) ON DELETE SET NULL,
    bed_id        uuid REFERENCES beds(id) ON DELETE SET NULL,
    scheduled_at  timestamptz NOT NULL,
    status        text NOT NULL DEFAULT 'booked'
                    CHECK (status IN ('booked', 'confirmed', 'done', 'cancelled', 'no_show')),
    note          text,
    stop_id       uuid REFERENCES round_stops(id) ON DELETE SET NULL,
    created_at    timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_service_day ON service_bookings(scheduled_at, status);
CREATE INDEX IF NOT EXISTS idx_service_unit ON service_bookings(unit_id, scheduled_at);

-- The loan cycle, without money.
--
-- `state` is the whole product: out → due → returned, with `overdue` for what
-- did not come back. The discharge screen reads this to raise "give the TV back
-- before this patient leaves", which is the single most valuable thing the
-- rental pool does — an unrecovered TV costs more than the whole module.
CREATE TABLE IF NOT EXISTS rental_loans (
    id            uuid PRIMARY KEY,
    asset_id      uuid NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
    stay_id       uuid REFERENCES stays(id) ON DELETE CASCADE,
    patient_id    uuid NOT NULL REFERENCES patients(id) ON DELETE CASCADE,
    room_id       uuid REFERENCES rooms(id) ON DELETE SET NULL,
    unit_id       uuid REFERENCES units(id) ON DELETE SET NULL,
    state         text NOT NULL DEFAULT 'out'
                    CHECK (state IN ('out', 'due', 'returned', 'overdue', 'lost')),
    lent_at       timestamptz NOT NULL DEFAULT now(),
    due_at        timestamptz,
    returned_at   timestamptz,
    lent_by       uuid REFERENCES users(id) ON DELETE SET NULL,
    returned_by   uuid REFERENCES users(id) ON DELETE SET NULL,
    note          text
);

CREATE INDEX IF NOT EXISTS idx_rental_open ON rental_loans(state, due_at);
CREATE INDEX IF NOT EXISTS idx_rental_stay ON rental_loans(stay_id, state);
CREATE INDEX IF NOT EXISTS idx_rental_asset ON rental_loans(asset_id, state);

-- ===========================================================================
-- C6 · Visites & accompagnants
-- ===========================================================================

-- Opening hours per unit per weekday. `HH:MM` text rather than a time type so a
-- row reads the way it is written on the door, and a half-open range does not
-- have to be encoded.
CREATE TABLE IF NOT EXISTS visiting_hours (
    id            uuid PRIMARY KEY,
    unit_id       uuid NOT NULL REFERENCES units(id) ON DELETE CASCADE,
    day_of_week   smallint NOT NULL CHECK (day_of_week BETWEEN 0 AND 6),
    starts        text NOT NULL,
    ends          text NOT NULL,
    max_visitors  integer NOT NULL DEFAULT 2,
    UNIQUE (unit_id, day_of_week)
);

CREATE TABLE IF NOT EXISTS visits (
    id                uuid PRIMARY KEY,
    patient_id        uuid NOT NULL REFERENCES patients(id) ON DELETE CASCADE,
    stay_id           uuid REFERENCES stays(id) ON DELETE CASCADE,
    unit_id           uuid REFERENCES units(id) ON DELETE SET NULL,
    room_id           uuid REFERENCES rooms(id) ON DELETE SET NULL,
    visitor_name      text NOT NULL,
    visitor_relation  text,
    visitor_phone     text,
    badge_code        text,
    party_size        integer NOT NULL DEFAULT 1,
    scheduled_at      timestamptz,
    arrived_at        timestamptz,
    departed_at       timestamptz,
    status            text NOT NULL DEFAULT 'expected'
                        CHECK (status IN ('expected', 'present', 'departed', 'cancelled')),
    recorded_by       uuid REFERENCES users(id) ON DELETE SET NULL,
    note              text,
    created_at        timestamptz NOT NULL DEFAULT now()
);

-- The waiting-room board and the "who is in the building" question both ride this.
CREATE INDEX IF NOT EXISTS idx_visits_day ON visits(scheduled_at, status);
CREATE INDEX IF NOT EXISTS idx_visits_patient ON visits(patient_id, arrived_at DESC);
