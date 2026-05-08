-- Fix 2: prevent a volunteer from being assigned to two active tasks simultaneously
-- Partial unique index only covers active statuses (pending/accepted)
-- completed and declined rows are excluded so history is preserved
CREATE UNIQUE INDEX IF NOT EXISTS idx_matches_active_volunteer
    ON matches (volunteer_id)
    WHERE status IN ('pending', 'accepted');
