CREATE INDEX IF NOT EXISTS tmdb_cache_expires ON tmdb_cache(expires);
CREATE TABLE IF NOT EXISTS tmdb_cache_usage (id INTEGER PRIMARY KEY CHECK (id = 1), rows INTEGER NOT NULL, bytes INTEGER NOT NULL);
INSERT OR REPLACE INTO tmdb_cache_usage SELECT 1, count(*), COALESCE(sum(length(CAST(body AS BLOB)) + length(CAST(cache_key AS BLOB))), 0) FROM tmdb_cache;
CREATE TRIGGER IF NOT EXISTS tmdb_cache_added AFTER INSERT ON tmdb_cache BEGIN UPDATE tmdb_cache_usage SET rows = rows + 1, bytes = bytes + (length(CAST(NEW.body AS BLOB)) + length(CAST(NEW.cache_key AS BLOB))) WHERE id = 1; END;
CREATE TRIGGER IF NOT EXISTS tmdb_cache_removed AFTER DELETE ON tmdb_cache BEGIN UPDATE tmdb_cache_usage SET rows = rows - 1, bytes = bytes - (length(CAST(OLD.body AS BLOB)) + length(CAST(OLD.cache_key AS BLOB))) WHERE id = 1; END;
