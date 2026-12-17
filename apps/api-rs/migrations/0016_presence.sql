-- M15 Presence and notification forwarding (design.md §3.12).
CREATE TABLE presence (
    user_id uuid PRIMARY KEY REFERENCES users(id),
    manual_status text CHECK (manual_status IN ('available', 'busy', 'dnd', 'away')),
    message text CHECK (message IS NULL OR char_length(message) <= 280),
    message_expires_at timestamptz,
    idle boolean NOT NULL DEFAULT false,
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE INDEX presence_message_expiry ON presence(message_expires_at) WHERE message_expires_at IS NOT NULL;

CREATE TABLE notification_outbox (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    seq bigint GENERATED ALWAYS AS IDENTITY,
    user_id uuid NOT NULL REFERENCES users(id),
    kind text NOT NULL CHECK (kind IN ('mention', 'missed_call', 'meeting_invite')),
    -- At most one forward per Activity item.
    activity_id uuid UNIQUE REFERENCES activity(id) ON DELETE CASCADE,
    payload jsonb NOT NULL,
    attempts integer NOT NULL DEFAULT 0,
    next_attempt_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    sent_at timestamptz
);
CREATE INDEX notification_outbox_due ON notification_outbox(next_attempt_at) WHERE sent_at IS NULL;

-- Position of the forwarder in the Activity feed. Items that exist now are not forwarded.
CREATE TABLE notification_cursor (
    only_row boolean PRIMARY KEY DEFAULT true CHECK (only_row),
    last_seq bigint NOT NULL
);
INSERT INTO notification_cursor (last_seq) SELECT coalesce(max(seq), 0) FROM activity;
