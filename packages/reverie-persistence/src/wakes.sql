-- Only new, eligible local sends get a ticket. Never wake historical mail.
CREATE TABLE message_wakes (
    id TEXT PRIMARY KEY REFERENCES connection_messages(id) ON DELETE CASCADE,
    run TEXT NOT NULL,
    attempt TEXT,
    started_ms INTEGER,
    confirmed INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX pending_wakes ON message_wakes(run) WHERE attempt IS NULL;
CREATE INDEX wake_budget ON message_wakes(run, started_ms, attempt);
CREATE TABLE wake_pauses (
    id TEXT PRIMARY KEY,
    reason TEXT NOT NULL
);
