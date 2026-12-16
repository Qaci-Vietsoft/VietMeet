-- M8/M9 signed-in meetings (design.md §3.8). PoC rows (code only, no org) stay but are
-- unreachable: every query filters by the caller's org.
ALTER TABLE meetings
    ADD COLUMN id uuid NOT NULL DEFAULT gen_random_uuid() UNIQUE,
    ADD COLUMN org_id uuid REFERENCES orgs,
    ADD COLUMN kind text NOT NULL DEFAULT 'instant' CHECK (kind IN ('instant', 'scheduled', 'call')),
    ADD COLUMN title text NOT NULL DEFAULT '',
    ADD COLUMN organizer_id uuid REFERENCES users,
    ADD COLUMN starts_at timestamptz,
    ADD COLUMN ends_at timestamptz,
    ADD COLUMN time_zone text NOT NULL DEFAULT 'Asia/Ho_Chi_Minh',
    ADD COLUMN lobby text NOT NULL DEFAULT 'invitees_bypass'
        CHECK (lobby IN ('everyone', 'invitees_bypass', 'org_bypass')),
    ADD COLUMN conversation_id uuid REFERENCES conversations,
    ADD COLUMN cancelled_at timestamptz,
    ADD COLUMN recording_by uuid REFERENCES users,
    ADD COLUMN created_at timestamptz NOT NULL DEFAULT now();
CREATE INDEX meetings_organizer ON meetings (organizer_id);

CREATE TABLE meeting_invitees (
    meeting_id uuid NOT NULL REFERENCES meetings (id),
    user_id uuid NOT NULL REFERENCES users,
    PRIMARY KEY (meeting_id, user_id)
);
CREATE INDEX meeting_invitees_user ON meeting_invitees (user_id);

-- One row per user and meeting; their devices are in participant_devices.
ALTER TABLE participants
    ALTER COLUMN chat_token_hash DROP NOT NULL,
    ADD COLUMN user_id uuid REFERENCES users,
    ADD COLUMN role text NOT NULL DEFAULT 'attendee'
        CHECK (role IN ('organizer', 'cohost', 'presenter', 'attendee')),
    ADD COLUMN state text NOT NULL DEFAULT 'admitted'
        CHECK (state IN ('lobby', 'admitted', 'denied', 'removed', 'left')),
    ADD COLUMN hand_raised_at timestamptz,
    ADD COLUMN created_at timestamptz NOT NULL DEFAULT now();
CREATE UNIQUE INDEX participants_user ON participants (room_code, user_id) WHERE user_id IS NOT NULL;

-- LiveKit identities. `pending` is the device waiting in the lobby for its token.
CREATE TABLE participant_devices (
    identity text PRIMARY KEY,
    room_code text NOT NULL,
    participant_id text NOT NULL,
    pending boolean NOT NULL DEFAULT false,
    created_at timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (room_code, participant_id) REFERENCES participants (room_code, id)
);
CREATE INDEX participant_devices_participant ON participant_devices (room_code, participant_id);
