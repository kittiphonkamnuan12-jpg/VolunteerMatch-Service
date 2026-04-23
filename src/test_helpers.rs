use async_trait::async_trait;
use chrono::{DateTime, Utc};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::db::DbRepository;
use crate::errors::AppError;
use crate::incident_client::IncidentClient;
use crate::messaging::MessengerTrait;
use crate::models::match_model::Match;
use crate::models::task::Task;
use crate::models::volunteer::Volunteer;
use crate::AppState;

// ── MockDb ───────────────────────────────────────────────────────────────────

pub struct MockDb {
    pub volunteers: Mutex<HashMap<String, Volunteer>>,
    pub tasks: Mutex<HashMap<String, Task>>,
    pub matches: Mutex<Vec<Match>>,
}

impl MockDb {
    pub fn new() -> Self {
        Self {
            volunteers: Mutex::new(HashMap::new()),
            tasks: Mutex::new(HashMap::new()),
            matches: Mutex::new(Vec::new()),
        }
    }

    pub fn with_volunteer(self, v: Volunteer) -> Self {
        self.volunteers.lock().unwrap().insert(v.volunteer_id.clone(), v);
        self
    }

    pub fn with_task(self, t: Task) -> Self {
        self.tasks.lock().unwrap().insert(t.task_id.clone(), t);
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
        if let Some(v) = vols.get_mut(volunteer_id) {
            v.availability = availability.to_string();
        }
        Ok(())
    }

    async fn create_task(&self, t: &Task) -> Result<(), AppError> {
        self.tasks
            .lock()
            .unwrap()
            .insert(t.task_id.clone(), t.clone());
        Ok(())
    }

    async fn get_task(&self, task_id: &str) -> Result<Option<Task>, AppError> {
        Ok(self.tasks.lock().unwrap().get(task_id).cloned())
    }

    async fn list_tasks(
        &self,
        location_id: Option<&str>,
        required_skill: Option<&str>,
        status: &str,
    ) -> Result<Vec<Task>, AppError> {
        let tasks = self.tasks.lock().unwrap();
        Ok(tasks
            .values()
            .filter(|t| t.status == status)
            .filter(|t| location_id.map_or(true, |loc| t.location_id == loc))
            .filter(|t| {
                required_skill
                    .map_or(true, |skill| t.required_skills.contains(&skill.to_string()))
            })
            .cloned()
            .collect())
    }

    async fn increment_volunteers_matched(
        &self,
        task_id: &str,
        volunteers_needed: i64,
    ) -> Result<(), AppError> {
        let mut tasks = self.tasks.lock().unwrap();
        match tasks.get_mut(task_id) {
            Some(t) => {
                let new_matched = t.volunteers_matched + 1;
                if new_matched > volunteers_needed {
                    return Err(AppError::UnprocessableEntity(
                        "task is already filled".to_string(),
                    ));
                }
                t.volunteers_matched = new_matched;
                t.status = if new_matched >= volunteers_needed {
                    "filled".to_string()
                } else {
                    "partially_filled".to_string()
                };
                Ok(())
            }
            None => Err(AppError::NotFound(format!("task {} not found", task_id))),
        }
    }

    async fn create_match(&self, m: &Match) -> Result<(), AppError> {
        self.matches.lock().unwrap().push(m.clone());
        Ok(())
    }

    async fn find_match_by_task_volunteer(
        &self,
        task_id: &str,
        volunteer_id: &str,
    ) -> Result<Option<Match>, AppError> {
        let matches = self.matches.lock().unwrap();
        Ok(matches
            .iter()
            .find(|m| m.task_id == task_id && m.volunteer_id == volunteer_id)
            .cloned())
    }

    async fn find_match_by_id(&self, match_id: &str) -> Result<Option<Match>, AppError> {
        let matches = self.matches.lock().unwrap();
        Ok(matches.iter().find(|m| m.match_id == match_id).cloned())
    }

    async fn update_match_status(&self, match_id: &str, status: &str) -> Result<(), AppError> {
        let mut matches = self.matches.lock().unwrap();
        match matches.iter_mut().find(|m| m.match_id == match_id) {
            Some(m) => { m.status = status.to_string(); Ok(()) }
            None => Err(AppError::NotFound(format!("match {} not found", match_id))),
        }
    }

    async fn decrement_volunteers_matched(&self, task_id: &str) -> Result<(), AppError> {
        let mut tasks = self.tasks.lock().unwrap();
        if let Some(t) = tasks.get_mut(task_id) {
            t.volunteers_matched = (t.volunteers_matched - 1).max(0);
            t.status = if t.volunteers_matched <= 0 {
                "open".to_string()
            } else {
                "partially_filled".to_string()
            };
        }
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
        _task_id: &str,
        _volunteer_id: &str,
        _status: &str,
    ) -> Result<(), AppError> {
        Ok(())
    }
}

// ── Helpers ───────────────────────────────────────────────────────────────────

pub fn make_state(db: MockDb) -> actix_web::web::Data<AppState> {
    actix_web::web::Data::new(AppState {
        db: Arc::new(db),
        messenger: Arc::new(MockMessenger),
        incident_client: Arc::new(IncidentClient::new(None)),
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
        availability: "available".to_string(),
        // Bangkok center GPS
        last_lat: Some(13.7563),
        last_lng: Some(100.5018),
        location_updated_at: None,
        created_at: Utc::now(),
    }
}

pub fn test_task(id: &str) -> Task {
    Task {
        task_id: id.to_string(),
        incident_id: "INC-001".to_string(),
        title: "ช่วยเหลือผู้ประสบภัย".to_string(),
        required_skills: vec!["driving".to_string()],
        location_id: "BKK".to_string(),
        // Bangkok center GPS
        task_lat: Some(13.7563),
        task_lng: Some(100.5018),
        volunteers_needed: 2,
        volunteers_matched: 0,
        urgency: "high".to_string(),
        status: "open".to_string(),
        created_at: Utc::now(),
    }
}
