use async_trait::async_trait;
use sqlx::PgPool;
use chrono::{DateTime, Utc};

use crate::models::volunteer::Volunteer;
use crate::models::match_model::Match;
use crate::errors::AppError;

#[async_trait]
pub trait DbRepository: Send + Sync {
    async fn create_volunteer(&self, v: &Volunteer) -> Result<(), AppError>;
    async fn get_volunteer(&self, volunteer_id: &str) -> Result<Option<Volunteer>, AppError>;
    async fn update_volunteer_location(
        &self,
        volunteer_id: &str,
        lat: f64,
        lng: f64,
        updated_at: DateTime<Utc>,
    ) -> Result<(), AppError>;
    async fn update_volunteer_availability(
        &self,
        volunteer_id: &str,
        availability: &str,
    ) -> Result<(), AppError>;
    /// ค้นหา volunteer ที่ availability = "available" และมีทุก skill ที่ระบุ
    async fn list_available_volunteers(
        &self,
        required_skills: &[String],
    ) -> Result<Vec<Volunteer>, AppError>;
    /// เหมือน list_available_volunteers แต่ exclude volunteer_id ที่ระบุ (เช่น คนที่ decline แล้ว)
    async fn list_available_volunteers_excluding(
        &self,
        required_skills: &[String],
        exclude_ids: &[String],
    ) -> Result<Vec<Volunteer>, AppError>;
    async fn create_match(&self, m: &Match) -> Result<(), AppError>;
    async fn find_match_by_id(&self, match_id: &str) -> Result<Option<Match>, AppError>;
    async fn has_active_match(&self, request_id: &str) -> Result<bool, AppError>;
    async fn find_active_match_by_request_id(&self, request_id: &str) -> Result<Option<Match>, AppError>;
    async fn count_active_matches_for_request(&self, request_id: &str) -> Result<i64, AppError>;
    async fn find_active_volunteer_ids_for_request(&self, request_id: &str) -> Result<Vec<String>, AppError>;
    async fn update_match_status(&self, match_id: &str, status: &str) -> Result<(), AppError>;
    /// ดึง volunteer_id ทั้งหมดที่ declined สำหรับ request นี้
    async fn find_declined_volunteer_ids(&self, request_id: &str) -> Result<Vec<String>, AppError>;
    /// ดึง volunteer พร้อม pagination — คืน (items, total_count)
    async fn list_volunteers_paged(&self, limit: i64, offset: i64) -> Result<(Vec<Volunteer>, i64), AppError>;
    /// ดึง match พร้อม pagination — คืน (items, total_count)
    async fn list_matches_paged(&self, limit: i64, offset: i64) -> Result<(Vec<Match>, i64), AppError>;
    /// archive matches terminal เก่ากว่า cutoff_days วัน — คืนจำนวนแถวที่ archived
    async fn archive_old_matches(&self, cutoff_days: i32) -> Result<u64, AppError>;
    // ── legacy (kept for internal use, not exposed via API) ──────────────────
    async fn list_volunteers(&self) -> Result<Vec<Volunteer>, AppError>;
    async fn list_matches(&self) -> Result<Vec<Match>, AppError>;
    /// ตรวจสอบว่า DB ยังตอบสนองอยู่
    async fn ping(&self) -> Result<(), AppError>;
}

pub struct Db {
    pub pool: PgPool,
}

impl Db {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl DbRepository for Db {
    // ── Volunteer ────────────────────────────────────────────────────────────

    async fn create_volunteer(&self, v: &Volunteer) -> Result<(), AppError> {
        sqlx::query(
            "INSERT INTO volunteers \
             (volunteer_id, name, phone, email, skills, area, availability, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(&v.volunteer_id)
        .bind(&v.name)
        .bind(&v.phone)
        .bind(&v.email)
        .bind(&v.skills)
        .bind(&v.area)
        .bind(&v.availability)
        .bind(v.created_at)
        .execute(&self.pool)
        .await
        .map_err(|e| AppError::Internal(e.to_string()))?;
        Ok(())
    }

    async fn get_volunteer(&self, volunteer_id: &str) -> Result<Option<Volunteer>, AppError> {
        sqlx::query_as::<_, Volunteer>(
            "SELECT volunteer_id, name, phone, email, skills, area, availability, \
             last_lat, last_lng, location_updated_at, created_at \
             FROM volunteers WHERE volunteer_id = $1",
        )
        .bind(volunteer_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| AppError::Internal(e.to_string()))
    }

    async fn update_volunteer_location(
        &self,
        volunteer_id: &str,
        lat: f64,
        lng: f64,
        updated_at: DateTime<Utc>,
    ) -> Result<(), AppError> {
        let rows = sqlx::query(
            "UPDATE volunteers \
             SET last_lat = $1, last_lng = $2, location_updated_at = $3 \
             WHERE volunteer_id = $4 \
             AND (location_updated_at IS NULL OR location_updated_at < $3)",
        )
        .bind(lat)
        .bind(lng)
        .bind(updated_at)
        .bind(volunteer_id)
        .execute(&self.pool)
        .await
        .map_err(|e| AppError::Internal(e.to_string()))?
        .rows_affected();

        if rows == 0 {
            return Err(AppError::Conflict(format!(
                "location update rejected — stale or duplicate timestamp for volunteer {}",
                volunteer_id
            )));
        }
        Ok(())
    }

    async fn update_volunteer_availability(
        &self,
        volunteer_id: &str,
        availability: &str,
    ) -> Result<(), AppError> {
        let rows = sqlx::query("UPDATE volunteers SET availability = $1 WHERE volunteer_id = $2")
            .bind(availability)
            .bind(volunteer_id)
            .execute(&self.pool)
            .await
            .map_err(|e| AppError::Internal(e.to_string()))?
            .rows_affected();
        if rows == 0 {
            return Err(AppError::NotFound(format!("volunteer {} not found", volunteer_id)));
        }
        Ok(())
    }

    async fn list_available_volunteers(
        &self,
        required_skills: &[String],
    ) -> Result<Vec<Volunteer>, AppError> {
        // ดึงทุก volunteer ที่ available ก่อน แล้ว filter skills ใน Rust
        // (PostgreSQL array containment: skills @> required_skills)
        let volunteers = sqlx::query_as::<_, Volunteer>(
            "SELECT volunteer_id, name, phone, email, skills, area, availability, \
             last_lat, last_lng, location_updated_at, created_at \
             FROM volunteers \
             WHERE availability = 'available' \
             AND skills @> $1",
        )
        .bind(required_skills)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| AppError::Internal(e.to_string()))?;
        Ok(volunteers)
    }

    async fn list_available_volunteers_excluding(
        &self,
        required_skills: &[String],
        exclude_ids: &[String],
    ) -> Result<Vec<Volunteer>, AppError> {
        let volunteers = sqlx::query_as::<_, Volunteer>(
            "SELECT volunteer_id, name, phone, email, skills, area, availability, \
             last_lat, last_lng, location_updated_at, created_at \
             FROM volunteers \
             WHERE availability = 'available' \
             AND skills @> $1 \
             AND volunteer_id != ALL($2)",
        )
        .bind(required_skills)
        .bind(exclude_ids)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| AppError::Internal(e.to_string()))?;
        Ok(volunteers)
    }

    // ── Match ────────────────────────────────────────────────────────────────

    async fn create_match(&self, m: &Match) -> Result<(), AppError> {
        sqlx::query(
            "INSERT INTO matches \
             (match_id, request_id, volunteer_id, status, matched_at, \
              incident_id, incident_type, requester_email, requester_phone, volunteers_needed, \
              task_lat, task_lng) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
        )
        .bind(&m.match_id)
        .bind(&m.request_id)
        .bind(&m.volunteer_id)
        .bind(&m.status)
        .bind(m.matched_at)
        .bind(&m.incident_id)
        .bind(&m.incident_type)
        .bind(&m.requester_email)
        .bind(&m.requester_phone)
        .bind(m.volunteers_needed)
        .bind(m.task_lat)
        .bind(m.task_lng)
        .execute(&self.pool)
        .await
        .map_err(|e| AppError::Internal(e.to_string()))?;
        Ok(())
    }

    async fn find_match_by_id(&self, match_id: &str) -> Result<Option<Match>, AppError> {
        sqlx::query_as::<_, Match>(
            "SELECT match_id, request_id, volunteer_id, status, matched_at, \
             incident_id, incident_type, requester_email, requester_phone, volunteers_needed, \
             task_lat, task_lng \
             FROM matches WHERE match_id = $1",
        )
        .bind(match_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| AppError::Internal(e.to_string()))
    }

    async fn has_active_match(&self, request_id: &str) -> Result<bool, AppError> {
        let row: (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM matches WHERE request_id = $1 AND status IN ('pending', 'accepted')",
        )
        .bind(request_id)
        .fetch_one(&self.pool)
        .await
        .map_err(|e| AppError::Internal(e.to_string()))?;
        Ok(row.0 > 0)
    }

    async fn find_active_match_by_request_id(&self, request_id: &str) -> Result<Option<Match>, AppError> {
        sqlx::query_as::<_, Match>(
            "SELECT match_id, request_id, volunteer_id, status, matched_at, \
             incident_id, incident_type, requester_email, requester_phone, volunteers_needed, \
             task_lat, task_lng \
             FROM matches WHERE request_id = $1 AND status IN ('pending', 'accepted') \
             ORDER BY matched_at DESC LIMIT 1",
        )
        .bind(request_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| AppError::Internal(e.to_string()))
    }

    async fn count_active_matches_for_request(&self, request_id: &str) -> Result<i64, AppError> {
        let row: (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM matches WHERE request_id = $1 AND status IN ('pending', 'accepted')",
        )
        .bind(request_id)
        .fetch_one(&self.pool)
        .await
        .map_err(|e| AppError::Internal(e.to_string()))?;
        Ok(row.0)
    }

    async fn find_active_volunteer_ids_for_request(&self, request_id: &str) -> Result<Vec<String>, AppError> {
        let rows: Vec<(String,)> = sqlx::query_as(
            "SELECT volunteer_id FROM matches WHERE request_id = $1 AND status IN ('pending', 'accepted')",
        )
        .bind(request_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| AppError::Internal(e.to_string()))?;
        Ok(rows.into_iter().map(|(id,)| id).collect())
    }

    async fn update_match_status(&self, match_id: &str, status: &str) -> Result<(), AppError> {
        let rows = sqlx::query("UPDATE matches SET status = $1 WHERE match_id = $2")
            .bind(status)
            .bind(match_id)
            .execute(&self.pool)
            .await
            .map_err(|e| AppError::Internal(e.to_string()))?
            .rows_affected();
        if rows == 0 {
            return Err(AppError::NotFound(format!("match {} not found", match_id)));
        }
        Ok(())
    }

    async fn find_declined_volunteer_ids(&self, request_id: &str) -> Result<Vec<String>, AppError> {
        let rows: Vec<(String,)> = sqlx::query_as(
            "SELECT volunteer_id FROM matches WHERE request_id = $1 AND status = 'declined'",
        )
        .bind(request_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| AppError::Internal(e.to_string()))?;
        Ok(rows.into_iter().map(|(id,)| id).collect())
    }

    async fn list_volunteers_paged(&self, limit: i64, offset: i64) -> Result<(Vec<Volunteer>, i64), AppError> {
        let total: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM volunteers")
            .fetch_one(&self.pool)
            .await
            .map_err(|e| AppError::Internal(e.to_string()))?;

        let items = sqlx::query_as::<_, Volunteer>(
            "SELECT volunteer_id, name, phone, email, skills, area, availability, \
             last_lat, last_lng, location_updated_at, created_at \
             FROM volunteers ORDER BY created_at DESC LIMIT $1 OFFSET $2",
        )
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| AppError::Internal(e.to_string()))?;

        Ok((items, total.0))
    }

    async fn list_matches_paged(&self, limit: i64, offset: i64) -> Result<(Vec<Match>, i64), AppError> {
        let total: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM matches")
            .fetch_one(&self.pool)
            .await
            .map_err(|e| AppError::Internal(e.to_string()))?;

        let items = sqlx::query_as::<_, Match>(
            "SELECT match_id, request_id, volunteer_id, status, matched_at, \
             incident_id, incident_type, requester_email, requester_phone, volunteers_needed, \
             task_lat, task_lng \
             FROM matches ORDER BY matched_at DESC LIMIT $1 OFFSET $2",
        )
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| AppError::Internal(e.to_string()))?;

        Ok((items, total.0))
    }

    async fn archive_old_matches(&self, cutoff_days: i32) -> Result<u64, AppError> {
        let rows = sqlx::query(
            "UPDATE matches SET archived_at = NOW() \
             WHERE archived_at IS NULL \
             AND status IN ('completed', 'declined', 'failed') \
             AND matched_at < NOW() - ($1 || ' days')::INTERVAL",
        )
        .bind(cutoff_days)
        .execute(&self.pool)
        .await
        .map_err(|e| AppError::Internal(e.to_string()))?
        .rows_affected();
        Ok(rows)
    }

    async fn list_volunteers(&self) -> Result<Vec<Volunteer>, AppError> {
        sqlx::query_as::<_, Volunteer>(
            "SELECT volunteer_id, name, phone, email, skills, area, availability, \
             last_lat, last_lng, location_updated_at, created_at \
             FROM volunteers ORDER BY created_at DESC",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| AppError::Internal(e.to_string()))
    }

    async fn list_matches(&self) -> Result<Vec<Match>, AppError> {
        sqlx::query_as::<_, Match>(
            "SELECT match_id, request_id, volunteer_id, status, matched_at, \
             incident_id, incident_type, requester_email, requester_phone, volunteers_needed, \
             task_lat, task_lng \
             FROM matches ORDER BY matched_at DESC",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| AppError::Internal(e.to_string()))
    }

    async fn ping(&self) -> Result<(), AppError> {
        sqlx::query("SELECT 1")
            .execute(&self.pool)
            .await
            .map(|_| ())
            .map_err(|e| AppError::Internal(format!("db ping failed: {}", e)))
    }
}
