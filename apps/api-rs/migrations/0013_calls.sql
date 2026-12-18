CREATE TABLE calls (
    id uuid PRIMARY KEY,
    meeting_code text NOT NULL UNIQUE REFERENCES meetings (code),
    caller_id uuid NOT NULL REFERENCES users,
    conversation_id uuid REFERENCES conversations,
    video boolean NOT NULL,
    state text NOT NULL CHECK (state IN ('ringing', 'active', 'ended')),
    end_reason text CHECK (end_reason IN ('completed', 'cancelled', 'declined', 'missed', 'unavailable')),
    started_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    answered_at timestamptz,
    ended_at timestamptz,
    ring_deadline timestamptz
);
CREATE INDEX calls_caller ON calls (caller_id, started_at DESC, id DESC);
CREATE INDEX calls_deadline ON calls (ring_deadline) WHERE ring_deadline IS NOT NULL;

CREATE TABLE call_parties (
    call_id uuid NOT NULL REFERENCES calls,
    user_id uuid NOT NULL REFERENCES users,
    outcome text CHECK (outcome IN ('answered', 'declined', 'missed')),
    left_at timestamptz,
    PRIMARY KEY (call_id, user_id)
);
CREATE INDEX call_parties_user ON call_parties (user_id, call_id);
CREATE UNIQUE INDEX activity_missed_call_once ON activity (user_id, call_id) WHERE kind = 'missed_call';

CREATE TABLE speed_dial (
    user_id uuid NOT NULL REFERENCES users,
    target_id uuid NOT NULL REFERENCES users,
    position bigint GENERATED ALWAYS AS IDENTITY,
    PRIMARY KEY (user_id, target_id),
    CHECK (user_id <> target_id)
);
