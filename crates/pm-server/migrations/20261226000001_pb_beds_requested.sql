-- The number of beds stated when the plan blanc is triggered, alongside the
-- reason, the commander and the start time. It is an order-of-battle fact
-- written at the PC, not a count derived afterwards: what was actually opened
-- is a separate, living number. The end date deliberately does not exist yet.
ALTER TABLE pb_activations ADD COLUMN IF NOT EXISTS beds_requested INTEGER;
