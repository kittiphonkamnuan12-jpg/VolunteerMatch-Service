-- Performance indexes for hot query paths
--
-- volunteers: matching queries filter on availability + skills array containment
CREATE INDEX IF NOT EXISTS idx_volunteers_availability
    ON volunteers (availability);

-- matches: most queries filter by request_id (find active match, count, decline list)
CREATE INDEX IF NOT EXISTS idx_matches_request_id
    ON matches (request_id);

-- matches: status filter used across multiple queries (has_active, count_active, etc.)
CREATE INDEX IF NOT EXISTS idx_matches_status
    ON matches (status);

-- matches: TTL/archival query — find old terminal matches by age
CREATE INDEX IF NOT EXISTS idx_matches_matched_at
    ON matches (matched_at);

-- matches: covering index for the most common read path
--   "find active matches for request" = request_id + status IN (pending, accepted)
CREATE INDEX IF NOT EXISTS idx_matches_request_active
    ON matches (request_id, status)
    WHERE status IN ('pending', 'accepted');
