ALTER TABLE meetings ADD COLUMN recording_since timestamptz;

CREATE TABLE recording_audit (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    meeting_id uuid NOT NULL REFERENCES meetings (id),
    recorder_id uuid NOT NULL REFERENCES users,
    actor_id uuid REFERENCES users,
    active boolean NOT NULL,
    reason text NOT NULL,
    occurred_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE INDEX recording_audit_meeting ON recording_audit (meeting_id, id);
