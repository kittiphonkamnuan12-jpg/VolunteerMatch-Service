use serde::{Deserialize, Serialize};
use chrono::{DateTime, Utc};
use sqlx::FromRow;
use utoipa::ToSchema;

#[derive(Debug, Serialize, Deserialize, Clone, FromRow, ToSchema)]
pub struct Match {
    pub match_id: String,
    pub request_id: String,
    pub volunteer_id: String,
    /// pending | accepted | declined | completed
    pub status: String,
    pub matched_at: DateTime<Utc>,
    /// incident_id จาก Task Service (ส่งใน SNS event เพื่อให้ subscriber อื่น correlate ได้)
    pub incident_id: Option<String>,
    /// incident_type เก็บไว้สำหรับ re-match เมื่อ volunteer declined
    pub incident_type: Option<String>,
    /// email ของผู้ขอความช่วยเหลือ (เก็บไว้เพื่อส่ง notification เมื่อ status เปลี่ยน)
    pub requester_email: Option<String>,
    /// เบอร์โทรผู้ขอความช่วยเหลือ
    pub requester_phone: Option<String>,
    /// จำนวนอาสาที่ต้องการทั้งหมดสำหรับ request นี้
    pub volunteers_needed: i32,
    /// GPS ของจุดเกิดเหตุ (เก็บไว้สำหรับ rematch เพื่อ filter ระยะทาง)
    pub task_lat: Option<f64>,
    pub task_lng: Option<f64>,
}

/// derive required_skills จาก incident_type
pub fn skills_for_incident_type(incident_type: &str) -> Vec<String> {
    match incident_type.to_uppercase().as_str() {
        "FLOOD"      => vec!["boat".to_string(), "rescue".to_string()],
        "FIRE"       => vec!["rescue".to_string(), "first_aid".to_string()],
        "EARTHQUAKE" => vec!["heavy_lift".to_string(), "first_aid".to_string(), "rescue".to_string()],
        _            => vec!["first_aid".to_string()],
    }
}

/// ข้อมูลที่ Task Service ส่งมาเพื่อให้ VolunteerMatch หาคนให้อัตโนมัติ
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct MatchRequest {
    pub request_id: String,
    /// ถ้าคำขอนี้อยู่ภายใต้ incident ที่รู้จัก ให้ส่งมา (optional)
    pub incident_id: Option<String>,
    /// FLOOD | FIRE | EARTHQUAKE | ... (ใช้ derive required_skills อัตโนมัติ)
    pub incident_type: String,
    /// GPS latitude ของ task
    pub task_lat: Option<f64>,
    /// GPS longitude ของ task
    pub task_lng: Option<f64>,
    /// จำนวนอาสาที่ยังต้องการ (> 0)
    pub volunteers_needed: i64,
    /// คำอธิบายสถานการณ์เพิ่มเติม (optional — ส่งให้ volunteer รู้ว่างานคืออะไร)
    pub description: Option<String>,
    /// email ของผู้ขอความช่วยเหลือ (optional — ส่ง notification เมื่อ match สำเร็จ)
    pub requester_email: Option<String>,
    /// เบอร์โทรผู้ขอความช่วยเหลือ (optional)
    pub requester_phone: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateMatchStatusRequest {
    /// accepted | declined | completed
    pub status: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct MatchResponse {
    pub match_id: String,
    pub volunteer_id: String,
    pub required_skills: Vec<String>,
    pub status: String,
    pub matched_at: DateTime<Utc>,
    pub volunteers_needed: i32,
    pub volunteers_matched: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flood_derives_boat_rescue() {
        assert_eq!(skills_for_incident_type("FLOOD"), vec!["boat", "rescue"]);
    }

    #[test]
    fn fire_derives_rescue_first_aid() {
        assert_eq!(skills_for_incident_type("FIRE"), vec!["rescue", "first_aid"]);
    }

    #[test]
    fn earthquake_derives_three_skills() {
        assert_eq!(
            skills_for_incident_type("EARTHQUAKE"),
            vec!["heavy_lift", "first_aid", "rescue"]
        );
    }

    #[test]
    fn unknown_type_defaults_to_first_aid() {
        assert_eq!(skills_for_incident_type("UNKNOWN"), vec!["first_aid"]);
        assert_eq!(skills_for_incident_type(""), vec!["first_aid"]);
    }

    #[test]
    fn case_insensitive() {
        assert_eq!(skills_for_incident_type("flood"), vec!["boat", "rescue"]);
        assert_eq!(skills_for_incident_type("Fire"), vec!["rescue", "first_aid"]);
    }
}
