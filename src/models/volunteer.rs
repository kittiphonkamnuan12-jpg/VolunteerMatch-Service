use serde::{Deserialize, Serialize};
use chrono::{DateTime, Utc};
use sqlx::FromRow;
use utoipa::ToSchema;

#[derive(Debug, Serialize, Deserialize, Clone, FromRow, ToSchema)]
pub struct Volunteer {
    pub volunteer_id: String,
    pub name: String,
    pub phone: String,
    pub email: Option<String>,
    pub skills: Vec<String>,
    pub area: String,
    pub availability: String,
    pub last_lat: Option<f64>,
    pub last_lng: Option<f64>,
    pub location_updated_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct RegisterVolunteerRequest {
    /// ชื่อ-นามสกุล
    pub name: String,
    /// เบอร์โทร
    pub phone: String,
    /// อีเมล (สำหรับ notification service)
    pub email: Option<String>,
    /// ทักษะ เช่น ["driving", "boat"]
    pub skills: Vec<String>,
    /// พื้นที่ที่สะดวก (location_id)
    pub area: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct VolunteerProfile {
    pub volunteer_id: String,
    pub name: String,
    pub phone: String,
    pub email: Option<String>,
    pub skills: Vec<String>,
    pub area: String,
    pub availability: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RegisterVolunteerResponse {
    pub volunteer_id: String,
    pub availability: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateLocationRequest {
    /// ละติจูด (5.5 – 20.5)
    pub lat: f64,
    /// ลองจิจูด (97.5 – 105.7)
    pub lng: f64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct LocationResponse {
    pub volunteer_id: String,
    pub lat: f64,
    pub lng: f64,
    pub location_updated_at: DateTime<Utc>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    #[test]
    fn register_request_deserializes_with_email() {
        let json = r#"{
            "name": "สมชาย ใจดี",
            "phone": "0812345678",
            "email": "somchai@example.com",
            "skills": ["driving", "boat"],
            "area": "BKK"
        }"#;
        let req: RegisterVolunteerRequest = serde_json::from_str(json).unwrap();
        assert_eq!(req.name, "สมชาย ใจดี");
        assert_eq!(req.phone, "0812345678");
        assert_eq!(req.email, Some("somchai@example.com".to_string()));
        assert_eq!(req.skills, vec!["driving", "boat"]);
        assert_eq!(req.area, "BKK");
    }

    #[test]
    fn register_request_deserializes_without_email() {
        let json = r#"{"name":"Alice","phone":"0812345678","skills":["driving"],"area":"CNX"}"#;
        let req: RegisterVolunteerRequest = serde_json::from_str(json).unwrap();
        assert!(req.email.is_none());
    }

    #[test]
    fn update_location_request_deserializes() {
        let json = r#"{"lat":13.7,"lng":100.5}"#;
        let req: UpdateLocationRequest = serde_json::from_str(json).unwrap();
        assert!((req.lat - 13.7).abs() < 1e-9);
        assert!((req.lng - 100.5).abs() < 1e-9);
    }

    #[test]
    fn location_response_serializes() {
        let resp = LocationResponse {
            volunteer_id: "VOL-ABCD1234".to_string(),
            lat: 13.7563,
            lng: 100.5018,
            location_updated_at: Utc::now(),
        };
        let json = serde_json::to_string(&resp).unwrap();
        assert!(json.contains("VOL-ABCD1234"));
        assert!(json.contains("13.7563"));
    }

    #[test]
    fn register_response_serializes() {
        let resp = RegisterVolunteerResponse {
            volunteer_id: "VOL-XYZ00001".to_string(),
            availability: "available".to_string(),
            created_at: Utc::now(),
        };
        let json = serde_json::to_string(&resp).unwrap();
        assert!(json.contains("VOL-XYZ00001"));
        assert!(json.contains("available"));
    }

    #[test]
    fn volunteer_id_prefix_format() {
        let id = format!("VOL-{}", &uuid::Uuid::new_v4().to_string()[..8].to_uppercase());
        assert!(id.starts_with("VOL-"));
        assert_eq!(id.len(), 12); // "VOL-" (4) + 8 hex chars
    }
}
