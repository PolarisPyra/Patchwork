INSERT OR REPLACE INTO app_state (key, value)
SELECT 'gateway.hidden', json_group_array(c.id)
FROM chats c
WHERE c.agent_id IS NULL
  AND (c.id IN (SELECT value FROM json_each((SELECT value FROM app_state WHERE key = 'gateway.opened')))
    OR c.id IN (SELECT value FROM json_each((SELECT value FROM app_state WHERE key = 'gateway.dispatchers'))));

INSERT OR REPLACE INTO app_state (key, value)
SELECT 'gateway.main:' || json_extract(chat_app, '$'), chat_id
FROM agents
WHERE chat_id IS NOT NULL AND json_valid(chat_app) AND json_type(chat_app) = 'text';

UPDATE chats
SET archived_at = (SELECT a.archived_at FROM agents a WHERE a.id = chats.agent_id)
WHERE archived_at IS NULL
  AND agent_id IN (SELECT id FROM agents WHERE archived_at IS NOT NULL);
