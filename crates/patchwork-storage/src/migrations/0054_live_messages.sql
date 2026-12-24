-- The messages whose row may hold something still at work: a reply streaming or queued, a call,
-- task or check running, an approval pending. Opening the app looked for them in every message's
-- stored JSON, tens of megabytes; the triggers keep this list as each message is written, whichever
-- build writes it. It may name a message that is no longer at work, never miss one that is.
CREATE TABLE live_messages (id TEXT PRIMARY KEY) WITHOUT ROWID;

INSERT INTO live_messages (id)
SELECT id FROM messages AS m
WHERE m.status = 'streaming' OR m.queued
    OR instr(coalesce(m.background, ''), '"status":"running"') > 0
    OR instr(coalesce(m.background, ''), '"status":"waiting"') > 0
    OR instr(m.approvals, '"status":"pending"') > 0
    OR instr(m.tools, '"status":"running"') > 0
    OR instr(coalesce(m.checks, ''), '"status":"running"') > 0;

CREATE TRIGGER live_messages_insert AFTER INSERT ON messages
WHEN NEW.status = 'streaming' OR NEW.queued
    OR instr(coalesce(NEW.background, ''), '"status":"running"') > 0
    OR instr(coalesce(NEW.background, ''), '"status":"waiting"') > 0
    OR instr(NEW.approvals, '"status":"pending"') > 0
    OR instr(NEW.tools, '"status":"running"') > 0
    OR instr(coalesce(NEW.checks, ''), '"status":"running"') > 0
BEGIN
    INSERT OR IGNORE INTO live_messages (id) VALUES (NEW.id);
END;

CREATE TRIGGER live_messages_update
AFTER UPDATE OF status, queued, tools, approvals, background, checks ON messages
BEGIN
    DELETE FROM live_messages WHERE id = OLD.id;
    INSERT OR IGNORE INTO live_messages (id) SELECT NEW.id
    WHERE NEW.status = 'streaming' OR NEW.queued
    OR instr(coalesce(NEW.background, ''), '"status":"running"') > 0
    OR instr(coalesce(NEW.background, ''), '"status":"waiting"') > 0
    OR instr(NEW.approvals, '"status":"pending"') > 0
    OR instr(NEW.tools, '"status":"running"') > 0
    OR instr(coalesce(NEW.checks, ''), '"status":"running"') > 0;
END;

CREATE TRIGGER live_messages_delete AFTER DELETE ON messages
BEGIN
    DELETE FROM live_messages WHERE id = OLD.id;
END;
