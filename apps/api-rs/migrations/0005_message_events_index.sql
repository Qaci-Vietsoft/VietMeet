-- Edit and delete rewrite the stored events of one message (design.md §3.4).
CREATE INDEX conversation_events_message ON conversation_events (conversation_id, (payload ->> 'message_id'))
    WHERE kind = 'message_edited';
