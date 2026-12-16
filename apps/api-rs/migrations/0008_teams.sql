-- M6 Teams and channels (design.md §3.7). A channel is a conversation of kind `channel`;
-- who can see it is decided by conversation_members, as for every other conversation.
CREATE TABLE teams (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    org_id uuid NOT NULL REFERENCES orgs,
    name text NOT NULL,
    description text,
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX teams_org ON teams (org_id);

CREATE TABLE team_members (
    team_id uuid NOT NULL REFERENCES teams,
    user_id uuid NOT NULL REFERENCES users,
    role text NOT NULL CHECK (role IN ('owner', 'member')),
    joined_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (team_id, user_id)
);
CREATE INDEX team_members_user ON team_members (user_id);

CREATE TABLE channels (
    conversation_id uuid PRIMARY KEY REFERENCES conversations,
    team_id uuid NOT NULL REFERENCES teams,
    name text NOT NULL,
    name_key text NOT NULL,
    private boolean NOT NULL DEFAULT false,
    is_general boolean NOT NULL DEFAULT false,
    deleted_at timestamptz
);
-- A deleted channel frees its name.
CREATE UNIQUE INDEX channels_name ON channels (team_id, name_key) WHERE deleted_at IS NULL;
