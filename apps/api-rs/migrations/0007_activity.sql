-- M5 Activity feed (design.md §3.6). One row per recipient.
CREATE TABLE activity (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    seq bigint GENERATED ALWAYS AS IDENTITY,
    user_id uuid NOT NULL REFERENCES users,
    kind text NOT NULL CHECK (kind IN ('mention', 'reply', 'reaction', 'missed_call',
        'file_comment', 'meeting_invite', 'meeting_changed')),
    actor_id uuid NOT NULL REFERENCES users,
    conversation_id uuid REFERENCES conversations,
    message_id uuid REFERENCES chat.messages,
    file_id uuid,
    call_id uuid,
    meeting_code text,
    emoji text,
    preview text NOT NULL DEFAULT '',
    read_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE UNIQUE INDEX activity_seq ON activity (seq);
CREATE INDEX activity_user_feed ON activity (user_id, seq DESC);
CREATE INDEX activity_user_unread ON activity (user_id) WHERE read_at IS NULL;
CREATE INDEX activity_message ON activity (message_id) WHERE message_id IS NOT NULL;
-- Reacting again after taking a reaction back does not notify twice.
CREATE UNIQUE INDEX activity_reaction_once ON activity (user_id, actor_id, message_id, emoji)
    WHERE kind = 'reaction';
