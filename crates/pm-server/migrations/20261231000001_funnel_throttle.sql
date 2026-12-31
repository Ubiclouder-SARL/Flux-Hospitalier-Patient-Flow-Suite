-- Persistent per-source-IP counters for the public funnel endpoints.
--
-- Demo requests and feedback submissions were throttled in an in-memory map,
-- which reset on every server restart: a restart handed a sender its quota
-- back. The counter now lives in the registry database, so the limit survives
-- restarts. One row per (kind, source IP), with the start of the current
-- window and the accepted requests counted inside it. Login failures stay
-- in-memory on purpose (a live burst, not a patient adversary).
CREATE TABLE funnel_rate_windows (
    kind         text NOT NULL,
    ip           text NOT NULL,
    window_start timestamptz NOT NULL,
    count        integer NOT NULL,
    PRIMARY KEY (kind, ip)
);

CREATE INDEX funnel_rate_windows_start_idx ON funnel_rate_windows (window_start);
