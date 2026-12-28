-- Demo funnel registry and product feedback, kept in the main database.
--
-- One row per prospect request. Credentials generated for a demo tenant live
-- only in the tenant database and in the email that carries them; this table
-- never stores a password or a username list, so exports cannot leak them.
CREATE TABLE prospects (
    id                  uuid PRIMARY KEY,
    hospital_name       text NOT NULL,
    email               text NOT NULL,
    slug                text NOT NULL UNIQUE,
    locale              text NOT NULL DEFAULT 'fr',
    -- new → qualified → provisioned → emailed, then whatever an operator sets.
    status              text NOT NULL DEFAULT 'new'
                        CHECK (status IN ('new','qualified','provisioned','emailed','contacted','converted','declined','expired')),
    demo_expires_at     timestamptz,
    email_sent          boolean NOT NULL DEFAULT false,
    email_error         text,
    notify_sent         boolean NOT NULL DEFAULT false,
    notify_error        text,
    notes               text,
    created_at          timestamptz NOT NULL DEFAULT now(),
    updated_at          timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX prospects_status_idx ON prospects (status);
CREATE INDEX prospects_expiry_idx ON prospects (demo_expires_at);

-- Comments and improvement requests from the login screen and demo app. Public
-- to submit; only an admin can read or change their status.
CREATE TABLE feedback (
    id            uuid PRIMARY KEY,
    category      text NOT NULL CHECK (category IN ('comment','improvement')),
    message       text NOT NULL,
    hospital_name text,
    email         text,
    -- login, app or demo tenant
    source        text NOT NULL DEFAULT 'login',
    tenant_slug   text,
    status        text NOT NULL DEFAULT 'new'
                  CHECK (status IN ('new','reviewed','planned','done','archived')),
    note          text,
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX feedback_status_idx ON feedback (status);
CREATE INDEX feedback_created_idx ON feedback (created_at);
