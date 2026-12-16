-- Messages saved before 0052 still keep their tool outputs inside `messages.tools`, and opening
-- the app read all of them only to drop them again. They move to `tool_outputs`, where outputs
-- saved since already are; an output already there is newer and is kept.
INSERT INTO tool_outputs (message_id, tool_id, output)
SELECT m.id, json_extract(t.value, '$.id'), json_extract(t.value, '$.output')
FROM (
    SELECT id, tools FROM messages
    WHERE instr(tools, '"output"') > 0 AND json_valid(tools) AND json_type(tools) = 'array'
) AS m, json_each(m.tools) AS t
WHERE json_type(t.value, '$.id') = 'text' AND json_type(t.value, '$.output') = 'text'
ON CONFLICT (message_id, tool_id) DO NOTHING;

UPDATE messages
SET tools = (
    SELECT json_group_array(json(
        CASE WHEN json_type(value, '$.id') = 'text' THEN json_remove(value, '$.output') ELSE value END
    ))
    FROM json_each(messages.tools)
)
WHERE instr(tools, '"output"') > 0 AND json_valid(tools) AND json_type(tools) = 'array';
