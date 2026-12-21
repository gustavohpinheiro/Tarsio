CREATE TABLE IF NOT EXISTS accounts (
  id TEXT PRIMARY KEY,
  recovery_id TEXT NOT NULL UNIQUE,
  token_hash TEXT NOT NULL,
  recovery_token_hash TEXT NOT NULL,
  envelope TEXT NOT NULL,
  version INTEGER NOT NULL DEFAULT 1,
  bytes INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  expires_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS accounts_expires ON accounts(expires_at);
CREATE INDEX IF NOT EXISTS accounts_recovery ON accounts(recovery_id);

CREATE TABLE IF NOT EXISTS account_drawers (
  account_id TEXT NOT NULL,
  drawer_id TEXT NOT NULL,
  blob BLOB NOT NULL,
  bytes INTEGER NOT NULL,
  version INTEGER NOT NULL DEFAULT 1,
  logical_clock INTEGER NOT NULL DEFAULT 1,
  updated_at INTEGER NOT NULL,
  PRIMARY KEY (account_id, drawer_id)
);

CREATE TABLE IF NOT EXISTS account_drawer_history (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  account_id TEXT NOT NULL,
  drawer_id TEXT NOT NULL,
  blob BLOB NOT NULL,
  bytes INTEGER NOT NULL,
  version INTEGER NOT NULL,
  logical_clock INTEGER NOT NULL,
  replaced_at INTEGER NOT NULL,
  expires_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS account_drawer_history_lookup ON account_drawer_history(account_id, drawer_id, version DESC);
CREATE INDEX IF NOT EXISTS account_drawer_history_expires ON account_drawer_history(expires_at);

CREATE TABLE IF NOT EXISTS account_ip_daily (
  day INTEGER NOT NULL,
  ip_hash TEXT NOT NULL,
  read_count INTEGER NOT NULL DEFAULT 0,
  new_accounts INTEGER NOT NULL DEFAULT 0,
  new_bytes INTEGER NOT NULL DEFAULT 0,
  fail_count INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (day, ip_hash)
);
CREATE INDEX IF NOT EXISTS account_ip_daily_day ON account_ip_daily(day);

CREATE TABLE IF NOT EXISTS account_fail_window (
  window INTEGER PRIMARY KEY,
  failures INTEGER NOT NULL DEFAULT 0
);

CREATE TRIGGER IF NOT EXISTS accounts_added AFTER INSERT ON accounts BEGIN
  UPDATE backup_usage SET rows = rows + 1, bytes = bytes + NEW.bytes WHERE id = 1;
END;
CREATE TRIGGER IF NOT EXISTS accounts_updated AFTER UPDATE OF bytes ON accounts BEGIN
  UPDATE backup_usage SET bytes = bytes - OLD.bytes + NEW.bytes WHERE id = 1;
END;
CREATE TRIGGER IF NOT EXISTS accounts_removed AFTER DELETE ON accounts BEGIN
  UPDATE backup_usage SET rows = rows - 1, bytes = bytes - OLD.bytes WHERE id = 1;
END;

CREATE TRIGGER IF NOT EXISTS drawers_added AFTER INSERT ON account_drawers BEGIN
  UPDATE backup_usage SET rows = rows + 1, bytes = bytes + NEW.bytes WHERE id = 1;
END;
CREATE TRIGGER IF NOT EXISTS drawers_updated AFTER UPDATE OF bytes ON account_drawers BEGIN
  UPDATE backup_usage SET bytes = bytes - OLD.bytes + NEW.bytes WHERE id = 1;
END;
CREATE TRIGGER IF NOT EXISTS drawers_removed AFTER DELETE ON account_drawers BEGIN
  UPDATE backup_usage SET rows = rows - 1, bytes = bytes - OLD.bytes WHERE id = 1;
END;

CREATE TRIGGER IF NOT EXISTS drawer_history_added AFTER INSERT ON account_drawer_history BEGIN
  UPDATE backup_usage SET rows = rows + 1, bytes = bytes + NEW.bytes WHERE id = 1;
END;
CREATE TRIGGER IF NOT EXISTS drawer_history_removed AFTER DELETE ON account_drawer_history BEGIN
  UPDATE backup_usage SET rows = rows - 1, bytes = bytes - OLD.bytes WHERE id = 1;
END;
