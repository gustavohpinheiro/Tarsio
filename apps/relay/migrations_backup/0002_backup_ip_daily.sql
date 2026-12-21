CREATE TABLE IF NOT EXISTS backup_ip_daily (
  day INTEGER NOT NULL,
  ip_hash TEXT NOT NULL,
  new_ids INTEGER NOT NULL DEFAULT 0,
  new_bytes INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (day, ip_hash)
);
CREATE INDEX IF NOT EXISTS backup_ip_daily_day ON backup_ip_daily(day);
