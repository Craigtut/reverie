-- Normalize only threads with ties. Preserve arrival order within each tie.
WITH conflicts AS MATERIALIZED (
    SELECT connection_id FROM connection_messages
    GROUP BY connection_id, sequence HAVING COUNT(*) > 1
), ranked AS MATERIALIZED (
    SELECT id, ROW_NUMBER() OVER (PARTITION BY connection_id ORDER BY sequence, rowid) AS n
    FROM connection_messages WHERE connection_id IN (SELECT connection_id FROM conflicts)
)
UPDATE connection_messages SET sequence = ranked.n FROM ranked
 WHERE connection_messages.id = ranked.id;

DROP INDEX idx_connection_messages_conn_seq;
CREATE UNIQUE INDEX idx_connection_messages_conn_seq ON connection_messages(connection_id, sequence);
ALTER TABLE connection_messages ADD COLUMN reply_to TEXT;
CREATE INDEX mailbox_inbound ON connection_messages(to_session, delivered_at);
CREATE TABLE collaboration_settings (
    singleton INTEGER PRIMARY KEY CHECK (singleton=1),
    settings TEXT NOT NULL
);
CREATE TABLE message_submissions (
    id TEXT PRIMARY KEY,
    sender TEXT NOT NULL,
    retry_key TEXT,
    pending INTEGER NOT NULL,
    record TEXT NOT NULL,
    UNIQUE(sender, retry_key)
);
CREATE INDEX queued_messages ON message_submissions(pending) WHERE pending=1;
