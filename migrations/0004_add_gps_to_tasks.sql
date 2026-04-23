-- Add GPS coordinates to tasks (derived from Incident Reporter Service)
ALTER TABLE tasks
  ADD COLUMN IF NOT EXISTS task_lat DOUBLE PRECISION,
  ADD COLUMN IF NOT EXISTS task_lng DOUBLE PRECISION;
