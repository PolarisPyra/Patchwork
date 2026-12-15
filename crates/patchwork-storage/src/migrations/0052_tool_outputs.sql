-- What each tool call returned, in a row of its own. A reply's row is written again as it grows, so
-- outputs kept in it were written again each time too. Messages saved earlier keep theirs in
-- `messages.tools` until they are next saved.
CREATE TABLE tool_outputs (
    message_id TEXT NOT NULL REFERENCES messages (id) ON DELETE CASCADE,
    tool_id TEXT NOT NULL,
    output TEXT NOT NULL,
    PRIMARY KEY (message_id, tool_id)
);
