-- Remove server-side TMDb response cache tables; tmdb_rate remains for global per-minute limits.
DROP TRIGGER IF EXISTS tmdb_cache_added;
DROP TRIGGER IF EXISTS tmdb_cache_removed;
DROP INDEX IF EXISTS tmdb_cache_expires;
DROP TABLE IF EXISTS tmdb_cache_usage;
DROP TABLE IF EXISTS tmdb_cache;
