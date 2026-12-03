-- Export is a privilege, not a property of having an account.
--
-- Reading a screen and taking a CSV out of the building are different acts.
-- Until now the second one needed only a session: any authenticated user could
-- pull the whole patient registry, the stays ledger, the audit log's neighbours,
-- however wide or narrow the screens they were given. The UI hid the export tab
-- behind the admin role, which is exactly the kind of control that is not a
-- control — the endpoint answered anyway.
--
-- So the right to export is now a column, granted explicitly, defaulting to
-- off. Deny-by-default is the only defensible starting point for a health-adjacent
-- system: a flag that has to be switched *on* to leak is a flag that can be
-- audited, and one that has to be switched *off* is a list you have already
-- forgotten someone on.
--
-- Admins do not need this flag. They are the ones who hand it out, so making
-- them ask for it would protect nothing and would lock the operator out of
-- their own box. The rule lives in `AuthUser::may_export`, and it is the same
-- implicit-admin rule the module registry already uses.
ALTER TABLE users
    ADD COLUMN export_allowed boolean NOT NULL DEFAULT false;

-- Existing accounts are deliberately left at the default, including the demo
-- accounts. A deployment that upgrades should find that nobody can export until
-- someone decides who may — including accounts that could export before. That
-- silence is the feature working, not a regression: the admin toggles it per
-- account on the users screen.

-- One index, because every export request reads this flag and the admin users
-- screen lists it for every account.
CREATE INDEX users_export_allowed_idx ON users (export_allowed);
