-- Per-module access (Phase B): the second axis of authorisation.
--
-- `users.role` is a ladder — viewer < unit_coordinator < bed_manager < admin —
-- and it answers one question: how far may this person push on a bed decision?
-- It cannot answer which *modules* they may open, because a caterer sits
-- neither above nor below a housekeeper. Forcing the trades onto one ladder
-- would mean inventing an ordering between people who have none, and every
-- future module would have to be slotted into a hierarchy it does not belong to.
--
-- So module access is a separate, flat axis:
--   * `admin` reaches everything, with no row needed here;
--   * Lits is open to every authenticated base role — reading the board is the
--     shared floor of the hospital;
--   * every other module needs an explicit grant.
--
-- `module_id` and `role` are free text deliberately. Adding a module must not
-- need a migration, and a site may name its own trades (`crew`, `plonge`,
-- `beadle`). Validity is the registry's job, not the schema's.

CREATE TABLE IF NOT EXISTS user_module_access (
    user_id     uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    module_id   text NOT NULL,
    role        text NOT NULL,
    -- Narrows the grant exactly the way `users.unit_scope` narrows a
    -- unit_coordinator: a cleaning crew covers two units, not the hospital.
    -- An empty array means the grant is hospital-wide.
    unit_scope  uuid[] NOT NULL DEFAULT '{}',
    granted_at  timestamptz NOT NULL DEFAULT now(),
    granted_by  uuid REFERENCES users(id) ON DELETE SET NULL,
    PRIMARY KEY (user_id, module_id)
);

-- The hot path — "what may this user open?" — rides the primary key. This one
-- is for the other direction: listing who works a module, which is what the
-- admin screen and any per-module roster query needs.
CREATE INDEX IF NOT EXISTS idx_user_module_access_module
    ON user_module_access (module_id);
