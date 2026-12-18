-- M17 F-Eco lifecycle webhooks: each event id is acted on once (design.md §3.13).
CREATE TABLE webhook_events (
    event_id text PRIMARY KEY,
    type text NOT NULL,
    received_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
