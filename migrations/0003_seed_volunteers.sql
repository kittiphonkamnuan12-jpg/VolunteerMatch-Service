-- Seed volunteers data
INSERT INTO volunteers (volunteer_id, name, phone, email, skills, area, availability, created_at)
VALUES
  ('VOL-SEED0001', 'สมชาย ใจดี',      '0812345678', 'somchai@example.com',   ARRAY['driving','boat','generator'],        'LOC-001', 'available', NOW()),
  ('VOL-SEED0002', 'สุดา รักษ์ไทย',   '0823456789', 'suda@example.com',      ARRAY['first_aid','nursing','generator'],   'LOC-001', 'available', NOW()),
  ('VOL-SEED0003', 'วิชัย พลังงาน',   '0834567890', 'wichai@example.com',    ARRAY['driving','heavy_lift','generator'],  'LOC-002', 'available', NOW()),
  ('VOL-SEED0004', 'มาลี สดใส',       '0845678901', 'malee@example.com',     ARRAY['cooking','logistics'],               'LOC-002', 'available', NOW()),
  ('VOL-SEED0005', 'ประยุทธ เข้มแข็ง','0856789012', 'prayut@example.com',   ARRAY['boat','rescue','generator'],         'LOC-003', 'available', NOW()),
  ('VOL-SEED0006', 'นิภา ช่วยชาติ',   '0867890123', 'nipa@example.com',      ARRAY['first_aid','driving'],              'LOC-003', 'available', NOW()),
  ('VOL-SEED0007', 'อานนท์ กล้าหาญ',  '0878901234', 'anon@example.com',      ARRAY['rescue','heavy_lift','generator'],   'LOC-004', 'available', NOW()),
  ('VOL-SEED0008', 'กัลยา เมตตา',     '0889012345', 'kanlaya@example.com',   ARRAY['nursing','cooking'],                'LOC-004', 'available', NOW()),
  ('VOL-SEED0009', 'เดชา สู้ภัย',     '0890123456', 'decha@example.com',     ARRAY['driving','logistics','generator'],   'LOC-005', 'available', NOW()),
  ('VOL-SEED0010', 'รัตนา ยิ้มแย้ม',  '0801234567', 'rattana@example.com',   ARRAY['first_aid','boat','rescue'],        'LOC-005', 'available', NOW())
ON CONFLICT (volunteer_id) DO NOTHING;
