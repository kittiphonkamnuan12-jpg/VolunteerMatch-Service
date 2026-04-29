# Breaking-Change Policy — VolunteerMatch Service

## นิยาม: Breaking vs. Non-Breaking

### Breaking Changes (ต้องแจ้ง consumer ก่อน)
- ลบหรือเปลี่ยนชื่อ field ใน request/response body
- เปลี่ยน type ของ field (เช่น `string` → `integer`)
- เปลี่ยน HTTP method หรือ URL path ที่มีอยู่แล้ว
- เพิ่ม required field ใน request body
- เปลี่ยน HTTP status code ของ endpoint ที่มีอยู่แล้ว
- เปลี่ยน SNS event schema ที่ consumer อื่น subscribe อยู่
- ลบ endpoint

### Non-Breaking Changes (deploy ได้เลย)
- เพิ่ม optional field ใน response body
- เพิ่ม endpoint ใหม่
- เพิ่ม optional field ใน request body (มี default value)
- แก้ bug ที่ไม่กระทบ contract
- ปรับปรุง performance, logging, error message (ที่ไม่ใช่ machine-readable)

---

## URL Versioning

- ทุก endpoint อยู่ภายใต้ `/v1/`
- เมื่อมี breaking change → สร้าง `/v2/` พร้อมกัน และ maintain ทั้งสองเวอร์ชันตาม Deprecation Timeline
- ห้ามแก้ `/v1/` in-place หลัง production launch

ตัวอย่าง:
```
GET /v1/tasks/{id}/matches  →  ยังคงทำงานตาม contract เดิม
GET /v2/tasks/{id}/matches  →  contract ใหม่
```

---

## SNS Event Schema Versioning

ทุก SNS message ต้องมี field `schemaVersion`:

```json
{
  "schemaVersion": "1.0",
  "eventType": "MATCH_STATUS_CHANGED",
  "matchId": "...",
  ...
}
```

- `schemaVersion` ใช้ Semantic Versioning (MAJOR.MINOR)
- MINOR bump = เพิ่ม optional field (non-breaking)
- MAJOR bump = breaking change → consumer ต้อง migrate ก่อน MAJOR ขึ้น
- เก็บ schema ไว้ใน `docs/events/` ในรูปแบบ JSON Schema

---

## กระบวนการแจ้ง Consumer

1. **ก่อน breaking change** — เปิด GitHub Issue ด้วย label `breaking-change` อธิบาย:
   - endpoint / event ที่เปลี่ยน
   - เหตุผล
   - migration path
   - วันที่จะ remove เวอร์ชันเก่า
2. แจ้ง consumer ทุกทีมผ่าน Slack `#platform-changes` อย่างน้อย **2 sprint** ล่วงหน้า
3. Tag release ด้วย `BREAKING` ใน CHANGELOG
4. อัปเดต OpenAPI spec ก่อน merge

---

## Deprecation Timeline

| ขั้นตอน | ระยะเวลา |
|---|---|
| ประกาศ deprecation (GitHub Issue + Slack) | Sprint N |
| เพิ่ม `Deprecation` header ใน response | Sprint N |
| Consumer ทุกทีม migrate เสร็จ | Sprint N+1 |
| ลบเวอร์ชันเก่า | Sprint N+2 (เร็วที่สุด) |

ตัวอย่าง response header ระหว่าง deprecation:
```
Deprecation: true
Sunset: Sat, 31 May 2025 00:00:00 GMT
Link: </v2/tasks/{id}/matches>; rel="successor-version"
```

---

## Changelog

อัปเดต `CHANGELOG.md` ทุก release โดยใช้ format [Keep a Changelog](https://keepachangelog.com/):

```
## [Unreleased]
### Breaking
- ...

## [1.1.0] - 2025-04-01
### Added
- ...
### Fixed
- ...
```
