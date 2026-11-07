-- Companion tracking (Phase A, 5b).
--
-- A companion is a person who stays with a patient — a parent at a child's
-- bedside, a spouse keeping vigil. This is deliberately a *handling* record:
-- who sleeps in the room, so the ward can plan space and respect a same-sex
-- room policy. It is never a clinical fact and carries no diagnosis.
--
-- The three fields live on the stay, not the patient: the same person may be
-- accompanied on one admission and not the next.
ALTER TABLE stays
    ADD COLUMN companion_relation   text,
    ADD COLUMN companion_sex        text CHECK (companion_sex IN ('female', 'male', 'other')),
    ADD COLUMN companion_overnight  boolean NOT NULL DEFAULT false;

-- The companion is read as part of the live board, so index nothing extra: it
-- travels with the stay rows the cockpit already loads.
