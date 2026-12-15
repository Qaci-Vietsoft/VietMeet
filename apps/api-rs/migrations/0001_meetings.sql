CREATE TABLE meetings (
    code text PRIMARY KEY
);

CREATE TABLE participants (
    room_code text NOT NULL REFERENCES meetings (code),
    id text NOT NULL,
    display_name text NOT NULL,
    chat_token_hash bytea NOT NULL UNIQUE,
    PRIMARY KEY (room_code, id)
);
