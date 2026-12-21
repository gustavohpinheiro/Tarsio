CREATE TABLE IF NOT EXISTS backups (
  id TEXT PRIMARY KEY,
  token_hash TEXT NOT NULL,
  blob BLOB NOT NULL,
  bytes INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  expires_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS backups_expires ON backups(expires_at);
CREATE TABLE IF NOT EXISTS backup_usage (id INTEGER PRIMARY KEY CHECK (id = 1), rows INTEGER NOT NULL, bytes INTEGER NOT NULL);
INSERT OR REPLACE INTO backup_usage SELECT 1, count(*), COALESCE(sum(bytes), 0) FROM backups;
CREATE TRIGGER IF NOT EXISTS backups_added AFTER INSERT ON backups BEGIN
  UPDATE backup_usage SET rows = rows + 1, bytes = bytes + NEW.bytes WHERE id = 1;
END;
CREATE TRIGGER IF NOT EXISTS backups_updated AFTER UPDATE OF bytes ON backups BEGIN
  UPDATE backup_usage SET bytes = bytes - OLD.bytes + NEW.bytes WHERE id = 1;
END;
CREATE TRIGGER IF NOT EXISTS backups_removed AFTER DELETE ON backups BEGIN
  UPDATE backup_usage SET rows = rows - 1, bytes = bytes - OLD.bytes WHERE id = 1;
END;
