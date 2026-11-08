-- C5 · Named providers (prestataires) and their weekly availability.
--
-- Until now "provider" was a two-value flag on the catalogue line, which is
-- enough to say "someone external comes" and useless for everything a ward
-- actually asks: who is coming, are they here on Thursday, and how many
-- patients can they still take. A named provider answers those, and it is the
-- row the weekly planning is built on — one line per company or person, not
-- one per service, because the same hairdresser's day is one day no matter how
-- many catalogue lines he covers.
--
-- Availability is per weekday, on the `visiting_hours` shape: text HH:MM,
-- Monday = 0, one row per (provider, weekday). Text times rather than a SQL
-- time type because they are compared and displayed as wall clock, never
-- arithmeted on.

CREATE TABLE IF NOT EXISTS service_providers (
    id          uuid PRIMARY KEY,
    name        text  NOT NULL,
    kind        text  NOT NULL DEFAULT 'external'
                  CHECK (kind IN ('internal', 'external')),
    contact     text,
    is_active   boolean NOT NULL DEFAULT true,
    created_at  timestamptz NOT NULL DEFAULT now()
);

-- Two rows for the same barber is how a day ends up double-counted.
CREATE UNIQUE INDEX IF NOT EXISTS service_providers_name_live
    ON service_providers (lower(name));

-- Which catalogue lines a provider delivers. Nullable on purpose: a service
-- with no named provider is bookable, it just has no weekly window to respect.
ALTER TABLE service_items
    ADD COLUMN IF NOT EXISTS provider_id uuid REFERENCES service_providers(id) ON DELETE SET NULL;

CREATE INDEX IF NOT EXISTS idx_service_item_provider ON service_items (provider_id);

-- Weekly availability and daily capacity.
--
-- `max_appts` is the hard ceiling the server refuses past. It is a count of
-- appointments, not minutes: a ward reasons in "three chairs left", and a
-- duration-based ceiling would silently depend on which mix of services was
-- booked that morning.
CREATE TABLE IF NOT EXISTS provider_hours (
    id           uuid PRIMARY KEY,
    provider_id  uuid NOT NULL REFERENCES service_providers(id) ON DELETE CASCADE,
    day_of_week  smallint NOT NULL CHECK (day_of_week BETWEEN 0 AND 6),
    starts       text NOT NULL,
    ends         text NOT NULL,
    max_appts    integer NOT NULL DEFAULT 4 CHECK (max_appts > 0),
    UNIQUE (provider_id, day_of_week)
);

-- A multi-day booking is one decision, so it should be traceable and
-- cancellable as one. Nothing in the schema needs it; the person who booked a
-- week of haircuts and then cancelled the patient needs it.
ALTER TABLE service_bookings ADD COLUMN IF NOT EXISTS series_id uuid;

CREATE INDEX IF NOT EXISTS idx_service_series ON service_bookings (series_id);
