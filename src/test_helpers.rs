use async_trait::async_trait;
use chrono::{DateTime, Utc};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::db::DbRepository;
use crate::errors::AppError;
use crate::matching::{Availability, MatchStatus};
use crate::messaging::MessengerTrait;
use crate::models::match_model::Match;
use crate::models::volunteer::Volunteer;
use crate::notification_client::NotificationClient;
use crate::AppState;

// ── MockDb ───────────────────────────────────────────────────────────────────

pub struct MockDb {
    pub volunteers: Mutex<HashMap<String, Volunteer>>,
    pub matches: Mutex<Vec<Match>>,
}

impl MockDb {
    pub fn new() -> Self {
        Self {
            volunteers: Mutex::new(HashMap::new()),
            matches: Mutex::new(Vec::new()),
        }
    }

    pub fn with_volunteer(self, v: Volunteer) -> Self {
        self.volunteers.lock().unwrap().insert(v.volunteer_id.clone(), v);
        self
    }

    pub fn with_match(self, m: Match) -> Self {
        self.matches.lock().unwrap().push(m);
        self
    }
}

#[async_trait]
impl DbRepository for MockDb {
    async fn create_volunteer(&self, v: &Volunteer) -> Result<(), AppError> {
        self.volunteers
            .lock()
            .unwrap()
            .insert(v.volunteer_id.clone(), v.clone());
        Ok(())
    }

    async fn get_volunteer(&self, volunteer_id: &str) -> Result<Option<Volunteer>, AppError> {
        Ok(self.volunteers.lock().unwrap().get(volunteer_id).cloned())
    }

    async fn update_volunteer_location(
        &self,
        volunteer_id: &str,
        lat: f64,
        lng: f64,
        updated_at: DateTime<Utc>,
    ) -> Result<(), AppError> {
        let mut vols = self.volunteers.lock().unwrap();
        match vols.get_mut(volunteer_id) {
            Some(v) => {
                v.last_lat = Some(lat);
                v.last_lng = Some(lng);
                v.location_updated_at = Some(updated_at);
                Ok(())
            }
            None => Err(AppError::NotFound(format!(
                "volunteer {} not found",
                volunteer_id
            ))),
        }
    }

    async fn update_volunteer_availability(
        &self,
        volunteer_id: &str,
        availability: &str,
    ) -> Result<(), AppError> {
        let mut vols = self.volunteers.lock().unwrap();
        match vols.get_mut(volunteer_id) {
            Some(v) => { v.availability = availability.to_string(); Ok(()) }
            None => Err(AppError::NotFound(format!("volunteer {} not found", volunteer_id))),
        }
    }

    async fn list_available_volunteers(
        &self,
        required_skills: &[String],
    ) -> Result<Vec<Volunteer>, AppError> {
        let vols = self.volunteers.lock().unwrap();
        Ok(vols
            .values()
            .filter(|v| v.availability == Availability::Available.as_str())
            .filter(|v| required_skills.iter().all(|s| v.skills.contains(s)))
            .cloned()
            .collect())
    }

    async fn list_available_volunteers_excluding(
        &self,
        required_skills: &[String],
        exclude_ids: &[String],
    ) -> Result<Vec<Volunteer>, AppError> {
        let vols = self.volunteers.lock().unwrap();
        Ok(vols
            .values()
            .filter(|v| v.availability == Availability::Available.as_str())
            .filter(|v| required_skills.iter().all(|s| v.skills.contains(s)))
            .filter(|v| !exclude_ids.contains(&v.volunteer_id))
            .cloned()
            .collect())
    }

    async fn create_match(&self, m: &Match) -> Result<(), AppError> {
        self.matches.lock().unwrap().push(m.clone());
        Ok(())
    }

    async fn find_match_by_id(&self, match_id: &str) -> Result<Option<Match>, AppError> {
        let matches = self.matches.lock().unwrap();
        Ok(matches.iter().find(|m| m.match_id == match_id).cloned())
    }

    async fn has_active_match(&self, request_id: &str) -> Result<bool, AppError> {
        let matches = self.matches.lock().unwrap();
        Ok(matches.iter().any(|m| m.request_id == request_id && (m.status == MatchStatus::Pending.as_str() || m.status == MatchStatus::Accepted.as_str())))
    }

    async fn find_active_match_by_request_id(&self, request_id: &str) -> Result<Option<Match>, AppError> {
        let matches = self.matches.lock().unwrap();
        Ok(matches.iter()
            .filter(|m| m.request_id == request_id && (m.status == MatchStatus::Pending.as_str() || m.status == MatchStatus::Accepted.as_str()))
            .last()
            .cloned())
    }

    async fn count_active_matches_for_request(&self, request_id: &str) -> Result<i64, AppError> {
        let matches = self.matches.lock().unwrap();
        Ok(matches.iter()
            .filter(|m| m.request_id == request_id && (m.status == MatchStatus::Pending.as_str() || m.status == MatchStatus::Accepted.as_str()))
            .count() as i64)
    }

    async fn find_active_volunteer_ids_for_request(&self, request_id: &str) -> Result<Vec<String>, AppError> {
        let matches = self.matches.lock().unwrap();
        Ok(matches.iter()
            .filter(|m| m.request_id == request_id && (m.status == MatchStatus::Pending.as_str() || m.status == MatchStatus::Accepted.as_str()))
            .map(|m| m.volunteer_id.clone())
            .collect())
    }

    async fn update_match_status(&self, match_id: &str, status: &str) -> Result<(), AppError> {
        let mut matches = self.matches.lock().unwrap();
        match matches.iter_mut().find(|m| m.match_id == match_id) {
            Some(m) => { m.status = status.to_string(); Ok(()) }
            None => Err(AppError::NotFound(format!("match {} not found", match_id))),
        }
    }

    async fn find_declined_volunteer_ids(&self, request_id: &str) -> Result<Vec<String>, AppError> {
        let matches = self.matches.lock().unwrap();
        Ok(matches
            .iter()
            .filter(|m| m.request_id == request_id && m.status == MatchStatus::Declined.as_str())
            .map(|m| m.volunteer_id.clone())
            .collect())
    }

    async fn list_volunteers_paged(&self, limit: i64, offset: i64) -> Result<(Vec<Volunteer>, i64), AppError> {
        let all: Vec<Volunteer> = self.volunteers.lock().unwrap().values().cloned().collect();
        let total = all.len() as i64;
        let items = all.into_iter().skip(offset as usize).take(limit as usize).collect();
        Ok((items, total))
    }

    async fn list_matches_paged(&self, limit: i64, offset: i64) -> Result<(Vec<Match>, i64), AppError> {
        let all = self.matches.lock().unwrap().clone();
        let total = all.len() as i64;
        let items = all.into_iter().skip(offset as usize).take(limit as usize).collect();
        Ok((items, total))
    }

    async fn archive_old_matches(&self, _cutoff_days: i32) -> Result<u64, AppError> {
        Ok(0) // no-op in tests
    }

    async fn list_volunteers(&self) -> Result<Vec<Volunteer>, AppError> {
        Ok(self.volunteers.lock().unwrap().values().cloned().collect())
    }

    async fn list_matches(&self) -> Result<Vec<Match>, AppError> {
        Ok(self.matches.lock().unwrap().clone())
    }

    async fn ping(&self) -> Result<(), AppError> {
        Ok(())
    }
}

// ── MockMessenger ─────────────────────────────────────────────────────────────

pub struct MockMessenger;

#[async_trait]
impl MessengerTrait for MockMessenger {
    async fn publish_location_updated(
        &self,
        _volunteer_id: &str,
        _lat: f64,
        _lng: f64,
    ) -> Result<(), AppError> {
        Ok(())
    }

    async fn publish_match_status_changed(
        &self,
        _match_id: &str,
        _request_id: &str,
        _volunteer_id: &str,
        _incident_id: Option<&str>,
        _status: &str,
    ) -> Result<(), AppError> {
        Ok(())
    }

    async fn publish_match_exhausted(
        &self,
        _request_id: &str,
        _incident_id: Option<&str>,
        _reason: &str,
    ) -> Result<(), AppError> {
        Ok(())
    }
}

// ── Helpers ───────────────────────────────────────────────────────────────────

pub fn make_state(db: MockDb) -> actix_web::web::Data<AppState> {
    actix_web::web::Data::new(AppState {
        db: Arc::new(db),
        messenger: Arc::new(MockMessenger),
        notification_client: Arc::new(NotificationClient::new(None)),
        sqs_disaster_healthy: None,
        sqs_status_healthy: None,
    })
}

pub fn test_volunteer(id: &str) -> Volunteer {
    Volunteer {
        volunteer_id: id.to_string(),
        name: "สมชาย ใจดี".to_string(),
        phone: "0812345678".to_string(),
        email: None,
        skills: vec!["driving".to_string()],
        area: "BKK".to_string(),
        availability: Availability::Available.as_str().to_string(),
        // Bangkok center GPS
        last_lat: Some(13.7563),
        last_lng: Some(100.5018),
        location_updated_at: None,
        created_at: Utc::now(),
    }
}
