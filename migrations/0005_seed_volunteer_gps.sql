-- Seed GPS coordinates for seed volunteers (Thailand locations)
-- LOC-001 = Bangkok center
UPDATE volunteers SET last_lat = 13.7563, last_lng = 100.5018, location_updated_at = NOW()
WHERE volunteer_id IN ('VOL-SEED0001', 'VOL-SEED0002') AND last_lat IS NULL;

-- LOC-002 = Bangkok north (Nonthaburi)
UPDATE volunteers SET last_lat = 13.8621, last_lng = 100.5144, location_updated_at = NOW()
WHERE volunteer_id IN ('VOL-SEED0003', 'VOL-SEED0004') AND last_lat IS NULL;

-- LOC-003 = Chiang Mai
UPDATE volunteers SET last_lat = 18.7883, last_lng = 98.9853, location_updated_at = NOW()
WHERE volunteer_id IN ('VOL-SEED0005', 'VOL-SEED0006') AND last_lat IS NULL;

-- LOC-004 = Phuket
UPDATE volunteers SET last_lat = 7.8804, last_lng = 98.3923, location_updated_at = NOW()
WHERE volunteer_id IN ('VOL-SEED0007', 'VOL-SEED0008') AND last_lat IS NULL;

-- LOC-005 = Khon Kaen
UPDATE volunteers SET last_lat = 16.4322, last_lng = 102.8236, location_updated_at = NOW()
WHERE volunteer_id IN ('VOL-SEED0009', 'VOL-SEED0010') AND last_lat IS NULL;
