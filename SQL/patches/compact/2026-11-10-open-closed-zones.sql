-- 2026-11-10-open-closed-zones.sql
-- Open all zones flagged closed in compact (user request: investigate Kuon-era areas).
-- Applied 2026-11-10; backup: Data/compact.sqlite3.bak-open-zones.
-- Idempotent. PRAGMA foreign_keys off for safety (compact tables have FKs).
PRAGMA foreign_keys = false;
UPDATE zones SET closed = 'f' WHERE closed = 't';
