use serde::{Deserialize, Serialize};
use chrono::{DateTime, Utc};
use sqlx::FromRow;
use utoipa::ToSchema;

#[derive(Debug, Serialize, Deserialize, Clone, FromRow, ToSchema)]
pub struct Task {
    pub task_id: String,
    pub incident_id: String,
    pub title: String,
    pub required_skills: Vec<String>,
    pub location_id: String,
    /// GPS latitude of task location (from Incident Reporter)
    pub task_lat: Option<f64>,
    /// GPS longitude of task location (from Incident Reporter)
    pub task_lng: Option<f64>,
    pub volunteers_needed: i64,
    pub volunteers_matched: i64,
    /// low | medium | high | critical
    pub urgency: String,
    /// open | partially_filled | filled | completed | cancelled
    pub status: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateTaskRequest {
    pub incident_id: String,
    pub title: String,
    /// ถ้าไม่ระบุจะ auto-derive จาก incident_type (FLOOD→boat,rescue / FIRE→rescue,first_aid / ...)
    pub required_skills: Option<Vec<String>>,
    /// ถ้าไม่ระบุจะใช้ address_name จาก incident
    pub location_id: Option<String>,
    /// GPS latitude (ถ้าไม่ระบุจะ auto-derive จาก incident)
    pub lat: Option<f64>,
    /// GPS longitude (ถ้าไม่ระบุจะ auto-derive จาก incident)
    pub lng: Option<f64>,
    pub volunteers_needed: i64,
    /// ถ้าไม่ระบุจะ auto-derive จาก incident severity
    pub urgency: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TaskSummary {
    pub task_id: String,
    pub title: String,
    pub urgency: String,
    pub required_skills: Vec<String>,
    pub location_id: String,
    pub task_lat: Option<f64>,
    pub task_lng: Option<f64>,
    pub volunteers_needed: i64,
    pub volunteers_matched: i64,
    pub status: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SearchTasksQuery {
    pub location_id: Option<String>,
    pub required_skills: Option<String>,
    /// default: open
    pub status: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_task_request_deserializes() {
        let json = r#"{
            "incident_id": "INC-001",
            "title": "ช่วยเหลือผู้ประสบภัย",
            "required_skills": ["driving", "first_aid"],
            "location_id": "BKK",
            "volunteers_needed": 3,
            "urgency": "high"
        }"#;
        let req: CreateTaskRequest = serde_json::from_str(json).unwrap();
        assert_eq!(req.incident_id, "INC-001");
        assert_eq!(req.volunteers_needed, 3);
        assert_eq!(req.urgency, Some("high".to_string()));
    }

    #[test]
    fn task_summary_serializes() {
        let summary = TaskSummary {
            task_id: "TASK-00000001".to_string(),
            title: "Test Task".to_string(),
            urgency: "critical".to_string(),
            required_skills: vec!["driving".to_string()],
            location_id: "CNX".to_string(),
            task_lat: Some(18.7883),
            task_lng: Some(98.9853),
            volunteers_needed: 5,
            volunteers_matched: 2,
            status: "partially_filled".to_string(),
        };
        let json = serde_json::to_string(&summary).unwrap();
        assert!(json.contains("TASK-00000001"));
        assert!(json.contains("partially_filled"));
        assert!(json.contains("\"volunteers_matched\":2"));
    }

    #[test]
    fn valid_urgency_values() {
        let valid = ["low", "medium", "high", "critical"];
        for u in &valid {
            assert!(valid.contains(u));
        }
    }

    #[test]
    fn valid_status_values() {
        let valid = ["open", "partially_filled", "filled", "completed", "cancelled"];
        assert!(valid.contains(&"open"));
        assert!(valid.contains(&"filled"));
        assert!(!valid.contains(&"unknown"));
    }
}
