CREATE TABLE files (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    conversation_id uuid NOT NULL REFERENCES conversations(id),
    name text NOT NULL,
    name_key text
);
CREATE UNIQUE INDEX files_channel_name ON files(conversation_id, name_key);
CREATE INDEX files_by_conversation ON files(conversation_id);
CREATE INDEX files_name_search ON files USING gin (lower(vm_unaccent(name)) gin_trgm_ops);

CREATE TABLE file_versions (
    file_id uuid NOT NULL REFERENCES files(id),
    version integer NOT NULL CHECK (version > 0),
    object_key text NOT NULL UNIQUE,
    size bigint NOT NULL CHECK (size > 0),
    mime text NOT NULL,
    sha256 text NOT NULL,
    uploaded_by uuid NOT NULL REFERENCES users(id),
    state text NOT NULL DEFAULT 'pending'
        CHECK (state IN ('pending', 'uploaded', 'ready', 'purging', 'expired')),
    expires_at bigint NOT NULL,
    ready_at timestamptz,
    cleanup_at timestamptz NOT NULL,
    PRIMARY KEY (file_id, version)
);
CREATE INDEX file_versions_cleanup ON file_versions(cleanup_at) WHERE state <> 'expired';
CREATE INDEX file_versions_quota ON file_versions(uploaded_by) INCLUDE (size) WHERE state <> 'expired';

CREATE TABLE message_attachments (
    message_id uuid NOT NULL REFERENCES chat.messages(id) ON DELETE CASCADE,
    position integer NOT NULL,
    file_id uuid NOT NULL,
    version integer NOT NULL,
    PRIMARY KEY (message_id, position),
    UNIQUE (message_id, file_id, version),
    FOREIGN KEY (file_id, version) REFERENCES file_versions(file_id, version)
);

CREATE INDEX message_attachments_file ON message_attachments(file_id, version);

CREATE TABLE file_upload_attempts (
    user_id uuid NOT NULL REFERENCES users(id),
    attempted_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE INDEX file_upload_attempts_user ON file_upload_attempts(user_id, attempted_at);
CREATE INDEX file_upload_attempts_at ON file_upload_attempts(attempted_at);

CREATE TABLE file_put_reservations (
    file_id uuid NOT NULL,
    version integer NOT NULL,
    month date NOT NULL,
    PRIMARY KEY (file_id, version),
    FOREIGN KEY (file_id, version) REFERENCES file_versions(file_id, version) ON DELETE CASCADE
);

CREATE TABLE file_storage_operations (
    month date NOT NULL,
    class text NOT NULL CHECK (class IN ('a', 'b', 'free')),
    count bigint NOT NULL,
    PRIMARY KEY (month, class)
);
