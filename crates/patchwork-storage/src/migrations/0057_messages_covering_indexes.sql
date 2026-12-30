-- Cover usage_by_chat / per-chat usage reads without scanning messages table pages or overflow chains.
CREATE INDEX IF NOT EXISTS messages_usage
ON messages (chat_id, position, id, finished_at, created_at, usage)
WHERE usage IS NOT NULL;

-- Widen messages_chat to cover light_ids (chat_id, position, id, role) without adding mutable columns
-- like status/queued (live_messages already tracks those).
DROP INDEX IF EXISTS messages_chat;
CREATE INDEX messages_chat
ON messages (chat_id, position, id, role);
