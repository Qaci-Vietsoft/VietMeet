-- M14 Comments on a file (design.md §3.11).
CREATE TABLE file_comments (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    seq bigint GENERATED ALWAYS AS IDENTITY,
    file_id uuid NOT NULL REFERENCES files(id),
    author_id uuid NOT NULL REFERENCES users(id),
    body text NOT NULL CHECK (body <> '' AND octet_length(body) <= 16384),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    deleted_at timestamptz
);
CREATE INDEX file_comments_by_file ON file_comments(file_id, seq) WHERE deleted_at IS NULL;
