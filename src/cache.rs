/// Cache-aside wrapper around any DbRepository.
///
/// Only `get_volunteer` is cached — it's the hottest read path (called on every
/// location update, profile fetch, availability update, and match lookup).
/// All writes invalidate the relevant cache entry so reads stay consistent.
///
/// If Redis is unavailable the wrapper falls through to the DB transparently.
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use deadpool_redis::Pool;
use redis::AsyncCommands;
use std::sync::Arc;
use tracing::{debug, warn};

use crate::db::DbRepository;
use crate::errors::AppError;
use crate::models::match_model::Match;
use crate::models::volunteer::Volunteer;

/// Volunteer cache TTL — 60 seconds.
/// Short enough that stale reads are bounded; long enough to absorb read bursts.
const VOLUNTEER_TTL_SECS: u64 = 60;

fn volunteer_key(id: &str) -> String {
    format!("vol:{}", id)
}

pub struct CachedDb {
    inner: Arc<dyn DbRepository>,
    pool: Pool,
}

impl CachedDb {
    pub fn new(inner: Arc<dyn DbRepository>, pool: Pool) -> Self {
        Self { inner, pool }
    }

    /// Get a Redis connection from the pool. Returns None on pool exhaustion/error
    /// so callers fall through to the DB instead of propagating cache errors.
    async fn conn(&self) -> Option<deadpool_redis::Connection> {
        match self.pool.get().await {
            Ok(c) => Some(c),
            Err(e) => {
                warn!("[CACHE] failed to get Redis connection: {}", e);
                None
            }
        }
    }
}

#[async_trait]
impl DbRepository for CachedDb {
    // ── Volunteer reads (cached) ──────────────────────────────────────────────

    async fn get_volunteer(&self, volunteer_id: &str) -> Result<Option<Volunteer>, AppError> {
        let key = volunteer_key(volunteer_id);

        // Try cache first
        if let Some(mut conn) = self.conn().await {
            match conn.get::<_, Option<String>>(&key).await {
                Ok(Some(json)) => match serde_json::from_str::<Option<Volunteer>>(&json) {
                    Ok(cached) => {
                        debug!("[CACHE] hit vol:{}", volunteer_id);
                        return Ok(cached);
                    }
                    Err(e) => warn!("[CACHE] deserialize error for {}: {}", key, e),
                },
                Ok(None) => {} // cache miss — fall through
                Err(e) => warn!("[CACHE] GET error for {}: {}", key, e),
            }
        }

        // Cache miss — fetch from DB
        let result = self.inner.get_volunteer(volunteer_id).await?;

        // Populate cache (best-effort)
        if let Some(mut conn) = self.conn().await {
            if let Ok(json) = serde_json::to_string(&result) {
                if let Err(e) = conn
                    .set_ex::<_, _, ()>(&key, &json, VOLUNTEER_TTL_SECS)
                    .await
                {
                    warn!("[CACHE] SET error for {}: {}", key, e);
                } else {
                    debug!("[CACHE] populated vol:{}", volunteer_id);
                }
            }
        }

        Ok(result)
    }

    // ── Volunteer writes (invalidate cache) ──────────────────────────────────

    async fn create_volunteer(&self, v: &Volunteer) -> Result<(), AppError> {
        self.inner.create_volunteer(v).await
        // New volunteer — no existing cache entry to invalidate
    }

    async fn update_volunteer_location(
        &self,
        volunteer_id: &str,
        lat: f64,
        lng: f64,
        updated_at: DateTime<Utc>,
    ) -> Result<(), AppError> {
        self.inner
            .update_volunteer_location(volunteer_id, lat, lng, updated_at)
            .await?;
        self.invalidate_volunteer(volunteer_id).await;
        Ok(())
    }

    async fn update_volunteer_availability(
        &self,
        volunteer_id: &str,
        availability: &str,
    ) -> Result<(), AppError> {
        self.inner
            .update_volunteer_availability(volunteer_id, availability)
            .await?;
        self.invalidate_volunteer(volunteer_id).await;
        Ok(())
    }

    // ── Pass-through methods ──────────────────────────────────────────────────

    async fn list_available_volunteers(
        &self,
        required_skills: &[String],
    ) -> Result<Vec<Volunteer>, AppError> {
        self.inner.list_available_volunteers(required_skills).await
    }

    async fn list_available_volunteers_excluding(
        &self,
        required_skills: &[String],
        exclude_ids: &[String],
    ) -> Result<Vec<Volunteer>, AppError> {
        self.inner
            .list_available_volunteers_excluding(required_skills, exclude_ids)
            .await
    }

    async fn create_match(&self, m: &Match) -> Result<(), AppError> {
        self.inner.create_match(m).await
    }

    async fn find_match_by_id(&self, match_id: &str) -> Result<Option<Match>, AppError> {
        self.inner.find_match_by_id(match_id).await
    }

    async fn has_active_match(&self, request_id: &str) -> Result<bool, AppError> {
        self.inner.has_active_match(request_id).await
    }

    async fn find_active_match_by_request_id(
        &self,
        request_id: &str,
    ) -> Result<Option<Match>, AppError> {
        self.inner
            .find_active_match_by_request_id(request_id)
            .await
    }

    async fn count_active_matches_for_request(
        &self,
        request_id: &str,
    ) -> Result<i64, AppError> {
        self.inner
            .count_active_matches_for_request(request_id)
            .await
    }

    async fn find_active_volunteer_ids_for_request(
        &self,
        request_id: &str,
    ) -> Result<Vec<String>, AppError> {
        self.inner
            .find_active_volunteer_ids_for_request(request_id)
            .await
    }

    async fn update_match_status(&self, match_id: &str, status: &str) -> Result<(), AppError> {
        self.inner.update_match_status(match_id, status).await
    }

    async fn find_declined_volunteer_ids(
        &self,
        request_id: &str,
    ) -> Result<Vec<String>, AppError> {
        self.inner.find_declined_volunteer_ids(request_id).await
    }

    async fn list_volunteers_paged(
        &self,
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<Volunteer>, i64), AppError> {
        self.inner.list_volunteers_paged(limit, offset).await
    }

    async fn list_matches_paged(
        &self,
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<Match>, i64), AppError> {
        self.inner.list_matches_paged(limit, offset).await
    }

    async fn archive_old_matches(&self, cutoff_days: i32) -> Result<u64, AppError> {
        self.inner.archive_old_matches(cutoff_days).await
    }

    async fn list_volunteers(&self) -> Result<Vec<Volunteer>, AppError> {
        self.inner.list_volunteers().await
    }

    async fn list_matches(&self) -> Result<Vec<Match>, AppError> {
        self.inner.list_matches().await
    }

    async fn ping(&self) -> Result<(), AppError> {
        self.inner.ping().await
    }
}

impl CachedDb {
    async fn invalidate_volunteer(&self, volunteer_id: &str) {
        if let Some(mut conn) = self.conn().await {
            let key = volunteer_key(volunteer_id);
            if let Err(e) = conn.del::<_, ()>(&key).await {
                warn!("[CACHE] DEL error for {}: {}", key, e);
            } else {
                debug!("[CACHE] invalidated vol:{}", volunteer_id);
            }
        }
    }
}
