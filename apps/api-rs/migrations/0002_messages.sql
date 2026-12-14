ALTER TABLE meetings ADD COLUMN last_seq bigint NOT NULL DEFAULT 0;

CREATE TABLE messages (
    room_code text NOT NULL,
    seq bigint NOT NULL CHECK (seq > 0),
    client_id text NOT NULL,
    participant_id text NOT NULL,
    display_name text NOT NULL,
    text text NOT NULL,
    PRIMARY KEY (room_code, seq),
    UNIQUE (room_code, participant_id, client_id),
    FOREIGN KEY (room_code, participant_id) REFERENCES participants (room_code, id)
);
