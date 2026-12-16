-- M4 search (design.md §3.5). `unaccent` rules differ between builds, so đ/Đ is mapped
-- to d explicitly; the text is composed (NFC) first so decomposed input folds the same way.
CREATE EXTENSION IF NOT EXISTS unaccent;
CREATE EXTENSION IF NOT EXISTS pg_trgm;

CREATE FUNCTION vm_unaccent(text) RETURNS text
    LANGUAGE sql IMMUTABLE STRICT PARALLEL SAFE
    RETURN public.unaccent('public.unaccent'::regdictionary,
                           translate(normalize($1, NFC), 'đĐ', 'dD'));

CREATE INDEX messages_body_trgm ON chat.messages
    USING gin (lower(vm_unaccent(body)) gin_trgm_ops) WHERE deleted_at IS NULL;
CREATE INDEX users_display_name_trgm ON users
    USING gin (lower(vm_unaccent(display_name)) gin_trgm_ops);
