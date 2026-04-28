-- VolunteerMatch ไม่จัดการ tasks เองแล้ว task มาจาก external service
-- Drop old matches (มี FK ผูกกับ tasks)
DROP TABLE IF EXISTS matches;
-- Drop tasks (ไม่ใช้แล้ว)
DROP TABLE IF EXISTS tasks;

-- matches ใหม่: ไม่มี FK ไปหา tasks, task_id = request_id จาก external service
CREATE TABLE matches (
    match_id         TEXT PRIMARY KEY,
    request_id       TEXT NOT NULL,
    volunteer_id     TEXT NOT NULL REFERENCES volunteers(volunteer_id),
    status           TEXT NOT NULL DEFAULT 'pending',
    matched_at       TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    incident_id      TEXT,
    incident_type    TEXT,
    requester_email  TEXT,
    requester_phone  TEXT,
    UNIQUE (request_id, volunteer_id)
);
