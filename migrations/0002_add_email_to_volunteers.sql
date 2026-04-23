-- Add email column to volunteers for notification service integration
ALTER TABLE volunteers ADD COLUMN IF NOT EXISTS email TEXT;
