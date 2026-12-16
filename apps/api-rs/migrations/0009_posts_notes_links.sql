-- M7 Posts, replies, announcements, Notes and links (design.md §3.7).
ALTER TABLE chat.messages
    ADD COLUMN thread_root_id uuid REFERENCES chat.messages,
    ADD COLUMN announcement_headline text,
    ADD COLUMN replies_locked boolean NOT NULL DEFAULT false;
CREATE INDEX messages_thread ON chat.messages (thread_root_id, seq) WHERE thread_root_id IS NOT NULL;
CREATE INDEX messages_posts ON chat.messages (conversation_id, seq) WHERE thread_root_id IS NULL;

CREATE TABLE channel_notes (
    channel_id uuid PRIMARY KEY REFERENCES conversations,
    body text NOT NULL,
    version bigint NOT NULL CHECK (version > 0),
    updated_by uuid NOT NULL REFERENCES users,
    updated_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE channel_links (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    channel_id uuid NOT NULL REFERENCES conversations,
    title text NOT NULL,
    url text NOT NULL CHECK (url ~* '^https://'),
    created_by uuid NOT NULL REFERENCES users,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE INDEX channel_links_channel ON channel_links (channel_id, created_at, id);
