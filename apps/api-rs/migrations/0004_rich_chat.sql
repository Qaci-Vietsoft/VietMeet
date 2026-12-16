CREATE TABLE message_mentions (
    message_id uuid NOT NULL REFERENCES chat.messages ON DELETE CASCADE,
    user_id uuid NOT NULL REFERENCES users,
    PRIMARY KEY (message_id, user_id)
);

CREATE TABLE message_reactions (
    message_id uuid NOT NULL REFERENCES chat.messages ON DELETE CASCADE,
    user_id uuid NOT NULL REFERENCES users,
    emoji text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (message_id, user_id, emoji)
);

CREATE TABLE message_pins (
    conversation_id uuid NOT NULL REFERENCES conversations,
    message_id uuid PRIMARY KEY REFERENCES chat.messages ON DELETE CASCADE,
    pinned_by uuid NOT NULL REFERENCES users,
    pinned_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE INDEX message_pins_conversation ON message_pins (conversation_id, pinned_at DESC);
