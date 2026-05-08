# VolunteerMatch Service

ระบบ Microservice สำหรับ **จับคู่อาสาสมัครกับงานภัยพิบัติ** โดยอัตโนมัติ  
พัฒนาด้วย Rust บน AWS Cloud9 เป็นส่วนหนึ่งของวิชา CS366

---

## สารบัญ

1. [ภาพรวมระบบ](#1-ภาพรวมระบบ)
2. [Architecture](#2-architecture)
3. [Tech Stack](#3-tech-stack)
4. [โครงสร้างโปรเจค](#4-โครงสร้างโปรเจค)
5. [Backend — Rust API](#5-backend--rust-api)
6. [Frontend — Next.js Admin UI](#6-frontend--nextjs-admin-ui)
7. [Database Schema](#7-database-schema)
8. [Matching Algorithm](#8-matching-algorithm)
9. [AWS Services](#9-aws-services)
10. [Environment Variables](#10-environment-variables)
11. [การ Deploy (ปัจจุบัน)](#11-การ-deploy-ปัจจุบัน)
12. [การ Deploy บน Docker (Local)](#12-การ-deploy-บน-docker-local)
13. [Demo & ทดสอบ](#13-demo--ทดสอบ)

---

## 1. ภาพรวมระบบ

VolunteerMatch เป็น microservice ที่ทำหน้าที่กลางในระบบตอบสนองภัยพิบัติ เมื่อเกิดเหตุการณ์ฉุกเฉิน (น้ำท่วม / ไฟไหม้ / แผ่นดินไหว) ระบบจะ:

1. รับคำขอความช่วยเหลือจาก Task Service ภายนอก
2. วิเคราะห์ประเภทภัยพิบัติและทักษะที่ต้องการ
3. ค้นหาอาสาสมัครที่ **ว่างอยู่** และ **อยู่ใกล้** จุดเกิดเหตุมากที่สุด
4. จับคู่ (Match) อาสาสมัครกับงาน และแจ้งเตือนทันที
5. ติดตามสถานะงานตั้งแต่ต้นจนเสร็จสิ้น

---

## 2. Architecture

```
ผู้ใช้งาน (Admin / Volunteer)
         │
         ▼
┌─────────────────────────────────────────────────────────┐
│                   EC2 Instance                          │
│               (AWS Cloud9 / t3.small)                   │
│                                                         │
│  ┌──────────────────┐      ┌─────────────────────────┐ │
│  │  Next.js 16      │      │  Rust + Actix-web       │ │
│  │  Frontend        │─────▶│  Backend REST API       │ │
│  │  port :3000      │proxy │  port :8080             │ │
│  └──────────────────┘      └──────────┬──────────────┘ │
│                                       │                 │
└───────────────────────────────────────┼─────────────────┘
                                        │
           ┌────────────────────────────┼──────────────────┐
           │                           │                   │
           ▼                           ▼                   ▼
  ┌─────────────────┐       ┌──────────────────┐  ┌──────────────────┐
  │  AWS RDS        │       │  AWS SNS         │  │  AWS SQS         │
  │  PostgreSQL 15  │       │  2 Topics        │  │  2 Queues        │
  │  (us-east-1)    │       │  (publish event) │  │  (consume event) │
  └─────────────────┘       └──────────────────┘  └──────────────────┘
                                      │
                                      ▼
                            ┌──────────────────┐
                            │ Notification Svc │
                            │ (External HTTP)  │
                            │ + Circuit Breaker│
                            └──────────────────┘
```

### Data Flow เมื่อเกิดภัยพิบัติ

```
External Task Service
        │
        │ POST /v1/tasks/{request_id}/match
        │ { incident_type: "FLOOD", volunteers_needed: 3 }
        ▼
    Backend API
        │
        ├─ 1. Query DB → ค้นหา available volunteers ที่มี skill [boat, rescue]
        ├─ 2. Sort by Haversine distance จากจุดเกิดเหตุ
        ├─ 3. INSERT matches × 3 + UPDATE volunteer SET availability = 'busy'
        ├─ 4. Publish SNS → match.status_changed
        └─ 5. HTTP POST → Notification Service (แจ้ง SMS/Email)

อาสาสมัครได้รับลิงก์: http://52.203.153.220:3000/volunteer/VOL-XXXXXXXX
        │
        │ คลิก "รับงาน"
        ▼
    PATCH /v1/tasks/{request_id}/matches/{match_id}/status
    { status: "accepted" }
        │
        ├─ UPDATE matches SET status = 'accepted'
        └─ Publish SNS → match.status_changed { status: accepted }
```

---

## 3. Tech Stack

| ชั้น | เทคโนโลยี | เวอร์ชัน |
|------|----------|---------|
| Backend Language | Rust | 1.95 |
| Web Framework | Actix-web | 4 |
| ORM / Query | SQLx | async PostgreSQL |
| Frontend Framework | Next.js | 16.2.4 |
| Frontend UI | React | 19.2.4 |
| Styling | Tailwind CSS | 4 |
| UI Components | shadcn/ui | – |
| Database | PostgreSQL | 15 (AWS RDS) |
| Message Broker | AWS SNS + SQS | – |
| Hosting | AWS EC2 | Amazon Linux 2023 |
| Process Manager | systemd | – |
| API Docs | Swagger UI (utoipa) | – |

---

## 4. โครงสร้างโปรเจค

```
CS366_Microservices_Project/
│
├── src/                              # Rust backend source code
│   ├── main.rs                       # Entry point, server setup, middleware
│   ├── db/
│   │   └── mod.rs                    # Database repository (SQLx queries)
│   ├── handlers/
│   │   ├── volunteer.rs              # Volunteer HTTP handlers
│   │   ├── match_handler.rs          # Match HTTP handlers + algorithm
│   │   └── health.rs                 # Health check endpoint
│   ├── models/
│   │   ├── volunteer.rs              # Volunteer structs & types
│   │   └── match_model.rs            # Match structs & incident skill map
│   ├── messaging/
│   │   └── mod.rs                    # AWS SNS publisher
│   ├── notification_client.rs        # HTTP client + Circuit Breaker
│   ├── sqs_consumer.rs               # Background worker: disaster requests
│   ├── sqs_status_consumer.rs        # Background worker: status updates
│   ├── errors/
│   │   └── mod.rs                    # Unified error types → HTTP responses
│   └── test_helpers.rs               # Mock DB for unit tests
│
├── frontend/                         # Next.js 16 Admin UI
│   ├── app/
│   │   ├── page.tsx                  # Root → redirect to /admin
│   │   ├── layout.tsx                # Root layout
│   │   ├── admin/
│   │   │   ├── layout.tsx            # Admin navbar layout
│   │   │   ├── page.tsx              # Dashboard (volunteers + matches tabs)
│   │   │   ├── volunteers/page.tsx   # หน้าอาสาสมัครทั้งหมด
│   │   │   └── matches/page.tsx      # หน้า matches ทั้งหมด
│   │   └── volunteer/[id]/page.tsx   # Volunteer App (รับ/ปฏิเสธงาน)
│   ├── components/
│   │   ├── register-volunteer-dialog.tsx  # Dialog ลงทะเบียนอาสาสมัคร
│   │   ├── match-request-dialog.tsx       # Dialog สั่งจับคู่
│   │   └── ui/                            # shadcn components
│   ├── lib/
│   │   ├── api.ts                    # Type-safe API client
│   │   └── utils.ts                  # Helpers
│   └── next.config.ts                # Proxy rewrites → backend
│
├── migrations/                       # SQL migration files (ลำดับ)
│   ├── 0001_initial.sql              # สร้างตาราง volunteers + matches
│   ├── 0002_add_email_to_volunteers.sql
│   ├── 0003_seed_volunteers.sql      # ข้อมูล seed เริ่มต้น
│   ├── 0004_add_gps_to_tasks.sql
│   ├── 0005_seed_volunteer_gps.sql
│   ├── 0006_decouple_matches_from_tasks.sql  # สำคัญ: ปรับ schema ใหม่
│   ├── 0007_seed_all_provinces.sql
│   ├── 0008_unique_active_volunteer.sql      # กัน double-booking
│   └── 0009_add_volunteers_needed_to_matches.sql
│
├── Cargo.toml                        # Rust dependencies
├── Dockerfile                        # Multi-stage build image
├── docker-compose.yml                # Local dev (app + PostgreSQL)
├── .env.example                      # Template ตัวแปร environment
├── demo.sh                           # Script ทดสอบ API
└── setup_rds_sns.sh                  # Script สร้าง RDS + SNS บน AWS
```

---

## 5. Backend — Rust API

### Endpoints ทั้งหมด

#### Health Check
| Method | Path | คำอธิบาย |
|--------|------|---------|
| GET | `/health` | ตรวจสอบ service + database connectivity |

**Response:**
```json
{ "service": "VolunteerMatch Service", "status": "ok", "version": "1.0.0" }
```

#### Volunteer
| Method | Path | คำอธิบาย |
|--------|------|---------|
| POST | `/v1/volunteers` | ลงทะเบียนอาสาสมัครใหม่ |
| GET | `/v1/volunteers` | ดูรายชื่ออาสาสมัครทั้งหมด |
| GET | `/v1/volunteers/{id}` | ดูโปรไฟล์อาสาสมัคร |
| PATCH | `/v1/volunteers/{id}/location` | อัปเดตพิกัด GPS (async publish SNS) |
| GET | `/v1/volunteers/{id}/location` | ดูพิกัดล่าสุด |
| PATCH | `/v1/volunteers/{id}/availability` | เปลี่ยนสถานะ available / busy |

**ลงทะเบียนอาสาสมัคร:**
```json
POST /v1/volunteers
{
  "name": "สมชาย ใจดี",
  "phone": "0812345678",
  "email": "somchai@example.com",
  "skills": ["rescue", "first_aid"],
  "area": "BKK"
}
```

**ทักษะที่รองรับ:** `rescue` `boat` `first_aid` `heavy_lift` `driving` `medical` `communication`

**Validation GPS:** ต้องอยู่ในขอบเขตประเทศไทย (lat 5.5–20.5, lng 97.5–105.7)

#### Match
| Method | Path | คำอธิบาย |
|--------|------|---------|
| POST | `/v1/tasks/{request_id}/match` | สั่ง auto-match อาสาสมัครกับ request |
| PATCH | `/v1/tasks/{request_id}/matches/{match_id}/status` | เปลี่ยนสถานะ match |
| GET | `/v1/matches` | ดู matches ทั้งหมด |

**สั่ง Match:**
```json
POST /v1/tasks/req_001/match
{
  "request_id": "req_001",
  "incident_type": "FLOOD",
  "task_lat": 13.7563,
  "task_lng": 100.5018,
  "volunteers_needed": 3,
  "description": "น้ำท่วมสูง 1.5 เมตร ต้องการเรือ",
  "requester_email": "victim@example.com",
  "requester_phone": "0898765432"
}
```

**สถานะที่เปลี่ยนได้:**
```
pending → accepted    (อาสาสมัครรับงาน)
pending → declined    (อาสาสมัครปฏิเสธ)
accepted → completed  (งานเสร็จสิ้น)
```

### Swagger UI

เมื่อ service รันอยู่ เปิดดู API docs ได้ที่:
```
http://52.203.153.220:8080/swagger-ui/
```

---

## 6. Frontend — Next.js Admin UI

**URL:** `http://52.203.153.220:3000`

### หน้าต่างๆ

#### `/admin` — Dashboard
- แท็บ **อาสาสมัคร**: ดูรายชื่อทั้งหมด + สถิติ (ทั้งหมด / พร้อมรับงาน / กำลังปฏิบัติงาน) + toggle สถานะ + ลงทะเบียนใหม่
- แท็บ **การจับคู่**: ดู matches ทั้งหมด + ปุ่มรับ/ปฏิเสธ/เสร็จงาน + ส่งคำขอจับคู่ใหม่

#### `/admin/volunteers` — อาสาสมัครทั้งหมด
- ตารางแสดง ID, ชื่อ, โทร, อีเมล, พื้นที่, ทักษะ, GPS, สถานะ
- **ค้นหา** ด้วยชื่อ / ID / เบอร์โทร / พื้นที่ / ทักษะ
- **Toggle** available ↔ busy ได้ทันที
- **ลงทะเบียน** อาสาสมัครใหม่ผ่าน dialog

#### `/admin/matches` — Matches ทั้งหมด
- ตารางแสดง Match ID, Request ID, อาสาสมัคร, ประเภทเหตุการณ์, ทักษะ, เวลา, สถานะ
- **Filter** ตาม status โดยคลิก summary card
- **pending** → ปุ่ม "✓ รับ" + "✕ ปฏิเสธ"
- **accepted** → ปุ่ม "✓ เสร็จงาน"
- **ส่งคำขอจับคู่ใหม่** ผ่าน dialog

#### `/volunteer/[id]` — Volunteer App
- หน้าสำหรับอาสาสมัครโดยเฉพาะ (ส่งลิงก์ผ่าน SMS/Email)
- แสดงโปรไฟล์ + งานที่รอรับ
- ปุ่ม **รับงาน** / **ปฏิเสธ** งาน

### API Proxy

Frontend เชื่อมต่อ Backend ผ่าน Next.js rewrite ใน `next.config.ts`:
```
Browser → /api/proxy/volunteers
              ↓ rewrite
          → http://localhost:8080/v1/volunteers
```
ทำให้ไม่มี CORS issue และซ่อน backend URL จาก browser

---

## 7. Database Schema

### ตาราง `volunteers`

```sql
CREATE TABLE volunteers (
  volunteer_id         TEXT PRIMARY KEY,         -- format: VOL-XXXXXXXX
  name                 TEXT NOT NULL,
  phone                TEXT NOT NULL,
  email                TEXT,
  skills               TEXT[] NOT NULL,          -- array: ['rescue','boat']
  area                 TEXT NOT NULL,            -- รหัสพื้นที่
  availability         TEXT NOT NULL DEFAULT 'available',
  last_lat             DOUBLE PRECISION,
  last_lng             DOUBLE PRECISION,
  location_updated_at  TIMESTAMPTZ,
  created_at           TIMESTAMPTZ DEFAULT NOW()
);
```

### ตาราง `matches`

```sql
CREATE TABLE matches (
  match_id         TEXT PRIMARY KEY,            -- format: MATCH-XXXXXXXX
  request_id       TEXT NOT NULL,              -- ID จาก external Task Service
  volunteer_id     TEXT NOT NULL REFERENCES volunteers(volunteer_id),
  status           TEXT NOT NULL DEFAULT 'pending',
  matched_at       TIMESTAMPTZ DEFAULT NOW(),
  incident_id      TEXT,
  incident_type    TEXT,
  requester_email  TEXT,
  requester_phone  TEXT,
  volunteers_needed INTEGER NOT NULL DEFAULT 1,

  UNIQUE (request_id, volunteer_id)            -- idempotency: กัน match ซ้ำ
);

-- กัน double-booking: volunteer 1 คน รับได้แค่ 1 งาน active
CREATE UNIQUE INDEX idx_matches_active_volunteer
  ON matches (volunteer_id)
  WHERE status IN ('pending', 'accepted');
```

### สถานะการเปลี่ยน

```
[สร้าง Match]
      │
      ▼
  pending ──────────────── declined
      │                       │
      ▼                       ▼
  accepted              (volunteer ว่างอีกครั้ง)
      │
      ▼
  completed
```

---

## 8. Matching Algorithm

อยู่ใน `src/handlers/match_handler.rs`

### ขั้นตอน

```
1. รับ incident_type → แปลงเป็น required_skills
   ┌──────────────┬─────────────────────────────┐
   │ incident_type│ required_skills             │
   ├──────────────┼─────────────────────────────┤
   │ FLOOD        │ [boat, rescue]              │
   │ FIRE         │ [rescue, first_aid]         │
   │ EARTHQUAKE   │ [heavy_lift, first_aid,     │
   │              │  rescue]                    │
   │ OTHER        │ [first_aid]                 │
   └──────────────┴─────────────────────────────┘

2. Query อาสาสมัครที่ available + มีทักษะครบ
   (ไม่รวมคนที่ match กับ request นี้แล้ว / declined แล้ว)

3. Skill Fallback (ถ้าหาไม่พอ)
   full skills → ลด 1 ทักษะ → ลดอีก → first_aid เพียงอย่างเดียว

4. เรียงตาม Haversine Distance
   (ระยะทางที่แท้จริงบนพื้นโลกจากพิกัด lat/lng)

5. ขยาย Radius ถ้าหาไม่พอ
   50km → 100km → 200km → ไม่จำกัด

6. Mark volunteer = 'busy' + INSERT match records

7. Publish SNS + HTTP Notification
```

### Haversine Formula

คำนวณระยะทางที่แท้จริงระหว่างพิกัดบนโลกทรงกลม แม่นยำกว่า Euclidean distance ในพื้นที่ขนาดใหญ่

---

## 9. AWS Services

### SNS (Simple Notification Service)

| Topic | เมื่อไร | Payload สำคัญ |
|-------|--------|--------------|
| `volunteer-location-updated` | GPS เปลี่ยน | volunteer_id, lat, lng, timestamp |
| `match-status-changed` | สถานะ match เปลี่ยน | match_id, request_id, volunteer_id, status |

Event ที่ publish ได้: `pending` `accepted` `declined` `completed` `exhausted`

### SQS (Simple Queue Service)

| Queue | Worker | หน้าที่ |
|-------|--------|--------|
| disaster request queue | `sqs_consumer.rs` | รับงานจาก Task Service → auto-match |
| status update queue | `sqs_status_consumer.rs` | รับ status update จากระบบอื่น |

Worker poll SQS ทุก 20 วินาที (long polling) retry backoff 5 วินาที

### RDS (PostgreSQL)

- Engine: PostgreSQL 15
- Endpoint: `volunteer-db.coeir3vu6rqj.us-east-1.rds.amazonaws.com`
- Port: 5432
- Database: `volunteer_db`

### Notification Service (External)

Backend ส่ง HTTP ไปยัง external notification service เมื่อ match สำเร็จ

```
POST https://vk8ohzpki6.execute-api.us-east-1.amazonaws.com/api
{
  "volunteer_name": "...",
  "volunteer_phone": "...",
  "task_location": { "lat": 13.75, "lng": 100.50 },
  "incident_type": "FLOOD",
  "requester_phone": "..."
}
```

**Circuit Breaker Pattern:**
```
Closed (ปกติ)
    │ ล้ม 5 ครั้งติด
    ▼
Open (หยุดส่ง 30 วินาที)
    │ ครบ 30 วินาที
    ▼
Half-Open (ลองส่ง 1 ครั้ง)
    │ สำเร็จ         │ ล้ม
    ▼                ▼
Closed              Open
```

---

## 10. Environment Variables

```bash
# .env หรือ /opt/.env

# PostgreSQL (RDS)
DATABASE_URL=postgresql://volunteer_user:PASSWORD@volunteer-db.coeir3vu6rqj.us-east-1.rds.amazonaws.com:5432/volunteer_db

# Server
HOST=0.0.0.0
PORT=8080

# AWS SNS (ถ้าว่างเปล่า = mock mode, log แทน publish)
SNS_LOCATION_TOPIC_ARN=arn:aws:sns:us-east-1:259250786475:volunteer-location-updated
SNS_MATCH_TOPIC_ARN=arn:aws:sns:us-east-1:259250786475:match-status-changed

# AWS SQS (optional)
SQS_QUEUE_URL=https://sqs.us-east-1.amazonaws.com/...
SQS_STATUS_UPDATE_QUEUE_URL=https://sqs.us-east-1.amazonaws.com/...

# Notification Service (optional, มี default)
NOTIFICATION_SERVICE_URL=https://vk8ohzpki6.execute-api.us-east-1.amazonaws.com/api

# Logging
RUST_LOG=info
```

---

## 11. การ Deploy (ปัจจุบัน)

ระบบรันบน EC2 instance เดียว ผ่าน 2 systemd services

### Backend Service

**File:** `/etc/systemd/system/volunteer-match.service`
```ini
[Unit]
Description=VolunteerMatch Service
After=network.target

[Service]
Type=simple
User=ec2-user
WorkingDirectory=/opt
EnvironmentFile=/opt/.env
ExecStart=/opt/volunteer_match_service
Restart=always
```

```bash
# ดูสถานะ
sudo systemctl status volunteer-match

# ดู logs
sudo journalctl -u volunteer-match -f
```

**URL:** `http://52.203.153.220:8080`

### Frontend Service

**File:** `/etc/systemd/system/volunteer-frontend.service`
```ini
[Unit]
Description=VolunteerMatch Frontend (Next.js Production)
After=network.target volunteer-match.service

[Service]
Type=simple
User=ec2-user
WorkingDirectory=/home/ec2-user/environment/CS366_Microservices_Project/frontend
Environment=NODE_OPTIONS=--max-old-space-size=512
Environment=BACKEND_URL=http://localhost:8080
Environment=PORT=3000
ExecStart=/usr/bin/node node_modules/.bin/next start --port 3000
Restart=always
```

```bash
# ดูสถานะ
sudo systemctl status volunteer-frontend

# ดู logs
sudo journalctl -u volunteer-frontend -f
```

**URL:** `http://52.203.153.220:3000`

### Build Frontend (ถ้าต้องทำใหม่)

```bash
cd /home/ec2-user/environment/CS366_Microservices_Project/frontend

# ติดตั้ง dependencies (ต้องมี disk ว่างอย่างน้อย 3GB)
npm install

# Build production
BACKEND_URL=http://localhost:8080 \
NODE_OPTIONS='--max-old-space-size=1024' \
node_modules/.bin/next build

# Restart service
sudo systemctl restart volunteer-frontend
```

> **หมายเหตุ:** ถ้า `npm install` ล้มเพราะ disk เต็ม ให้ลบ Rust build artifacts ก่อน:
> ```bash
> rm -rf target/   # binary อยู่ที่ /opt แล้ว ไม่ต้อง target อีก
> ```

### Build Backend (ถ้าต้องทำใหม่)

```bash
cd /home/ec2-user/environment/CS366_Microservices_Project

cargo build --release

sudo cp target/release/volunteer_match_service /opt/
sudo systemctl restart volunteer-match
```

---

## 12. การ Deploy บน Docker (Local)

```bash
# Clone โปรเจค
git clone https://github.com/KittiphonKamnuan/CS366_Microservices_Project.git
cd CS366_Microservices_Project

# สร้าง .env
cp .env.example .env
# แก้ไข DATABASE_URL และ SNS ARNs

# รัน backend + PostgreSQL
docker-compose up --build

# ทดสอบ
curl http://localhost:8080/health
```

**docker-compose.yml** รัน 2 services:
- `app`: Rust backend (port 8080)
- `postgres`: PostgreSQL 15 (port 5432, volume: pgdata)

---

## 13. Demo & ทดสอบ

### ทดสอบ Backend API

```bash
BASE_URL=http://52.203.153.220:8080

# Health check
curl $BASE_URL/health

# ลงทะเบียนอาสาสมัคร
curl -X POST $BASE_URL/v1/volunteers \
  -H "Content-Type: application/json" \
  -d '{
    "name": "สมชาย ใจดี",
    "phone": "0812345678",
    "skills": ["rescue", "boat"],
    "area": "BKK"
  }'

# ดูอาสาสมัครทั้งหมด
curl $BASE_URL/v1/volunteers

# อัปเดต GPS
curl -X PATCH $BASE_URL/v1/volunteers/VOL-XXXXXXXX/location \
  -H "Content-Type: application/json" \
  -d '{ "lat": 13.7563, "lng": 100.5018 }'

# สั่ง match (น้ำท่วม ต้องการ 2 คน)
curl -X POST $BASE_URL/v1/tasks/req_demo_001/match \
  -H "Content-Type: application/json" \
  -d '{
    "request_id": "req_demo_001",
    "incident_type": "FLOOD",
    "task_lat": 13.7563,
    "task_lng": 100.5018,
    "volunteers_needed": 2
  }'

# ดู matches ทั้งหมด
curl $BASE_URL/v1/matches
```

### รัน Demo Script

```bash
BASE_URL=http://52.203.153.220:8080 bash demo.sh
```

### เปิด Admin UI

```
http://52.203.153.220:3000/admin
```

### เปิด Swagger UI

```
http://52.203.153.220:8080/swagger-ui/
```

---

## Security Groups ที่ต้องเปิด

| Port | Protocol | Source | ใช้สำหรับ |
|------|----------|--------|---------|
| 8080 | TCP | 0.0.0.0/0 | Backend API |
| 3000 | TCP | 0.0.0.0/0 | Frontend UI |
| 5432 | TCP | EC2 SG | RDS PostgreSQL |

---

## ข้อจำกัดที่ควรรู้

- **Instance size**: EC2 t3.small มี RAM 2GB — ถ้า build Next.js ต้องมี swap เพิ่ม
- **Disk**: Build artifacts ของ Rust กิน ~4GB ลบ `target/` ทิ้งหลัง build แล้ว
- **SQS Workers**: ใช้งานได้เมื่อตั้ง `SQS_QUEUE_URL` ใน `.env` ถ้าไม่ตั้งจะข้ามไป
- **SNS Mock Mode**: ถ้าไม่ตั้ง `SNS_*_TOPIC_ARN` จะ log แทนการ publish จริง
- **Notification Circuit Breaker**: เปิด circuit หลังล้ม 5 ครั้ง รอ 30 วินาทีก่อน retry

---

*CS366 Microservices — VolunteerMatch Service*  
*Kittiphon Kamnuan | AWS Cloud9 | Rust + Next.js*
