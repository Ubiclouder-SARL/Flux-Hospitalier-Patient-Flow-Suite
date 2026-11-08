-- Phase D2 · the rental pool is editable, and every device has a number.
--
-- The number is the physical label: the desk types "FRG-03" because that is
-- what is stuck on the fridge. It must be unique per device type — there can
-- be a TV-101 and a fridge numbered 101 and nobody confuses them, but there
-- can never be two fridges numbered FRG-01.
--
-- Retired devices are excluded from the constraint on purpose: when a device
-- is destroyed and replaced, the replacement wears the same sticker. The
-- retired record keeps its history; the number itself is released.
--
-- Verified before writing this migration: no live (kind, label) pair is
-- duplicated today, so the index builds cleanly on existing data.

CREATE UNIQUE INDEX IF NOT EXISTS assets_pool_number_live
    ON assets (kind, label)
    WHERE status <> 'retired';
