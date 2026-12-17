-- A LiveKit connection is identified by the device identity and participant SID.
-- Nullable endpoints let a leave delivered before its join be reconciled.
CREATE TABLE attendance (
    meeting_id uuid NOT NULL REFERENCES meetings (id),
    user_id uuid NOT NULL REFERENCES users,
    participant_id text NOT NULL,
    device_identity text NOT NULL,
    connection_sid text NOT NULL,
    joined_at timestamptz,
    left_at timestamptz,
    PRIMARY KEY (device_identity, connection_sid)
);
CREATE INDEX attendance_meeting_user ON attendance (meeting_id, user_id);
