-- Data retention: add archived_at column to matches
-- NULL = active/recent, non-NULL = archived (soft-delete for old terminal matches)
ALTER TABLE matches ADD COLUMN IF NOT EXISTS archived_at TIMESTAMPTZ;

-- Index to efficiently find non-archived matches (the common case)
CREATE INDEX IF NOT EXISTS idx_matches_not_archived
    ON matches (archived_at)
    WHERE archived_at IS NULL;
