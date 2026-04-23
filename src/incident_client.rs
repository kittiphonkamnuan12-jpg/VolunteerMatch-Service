use reqwest::Client;
use serde::Deserialize;
use std::time::Duration;
use log::warn;

use crate::errors::AppError;

#[derive(Debug, Deserialize)]
pub struct IncidentDetail {
    pub incident_id: String,
    pub severity: String,       // CRITICAL | HIGH | MEDIUM | LOW
    pub status: String,         // REPORTED | VERIFIED | DISPATCHED | ...
    pub incident_type: String,  // FLOOD | FIRE | EARTHQUAKE
    pub address_name: Option<String>,
    /// GPS coordinates from Incident Reporter (if available)
    pub lat: Option<f64>,
    pub lng: Option<f64>,
}

impl IncidentDetail {
    /// แปลง severity → urgency (lowercase)
    pub fn to_urgency(&self) -> String {
        self.severity.to_lowercase()
    }

    /// derive location_id จาก address_name
    pub fn to_location_id(&self) -> String {
        self.address_name
            .clone()
            .unwrap_or_else(|| self.incident_id.clone())
    }

    /// derive required_skills จาก incident_type
    pub fn to_required_skills(&self) -> Vec<String> {
        match self.incident_type.as_str() {
            "FLOOD"      => vec!["boat".to_string(), "rescue".to_string()],
            "FIRE"       => vec!["rescue".to_string(), "first_aid".to_string()],
            "EARTHQUAKE" => vec!["heavy_lift".to_string(), "first_aid".to_string(), "rescue".to_string()],
            _            => vec!["first_aid".to_string()],
        }
    }
}

pub struct IncidentClient {
    client: Client,
    base_url: Option<String>,
}

impl IncidentClient {
    pub fn new(base_url: Option<String>) -> Self {
        Self {
            client: Client::builder()
                .timeout(Duration::from_secs(30))
                .build()
                .expect("failed to build HTTP client"),
            base_url,
        }
    }

    /// ดึงรายละเอียด incident จาก Incident Reporter Service
    /// - ถ้าไม่ได้ config URL → return None (skip validation)
    /// - ถ้า 404 → return Err(NotFound)
    /// - ถ้า incident status เป็น terminal (REJECTED/CLOSED) → return Err(BadRequest)
    pub async fn get_incident(&self, incident_id: &str) -> Result<Option<IncidentDetail>, AppError> {
        let base_url = match &self.base_url {
            Some(u) => u.trim_end_matches('/').to_string(),
            None => {
                warn!("[INCIDENT_CLIENT] INCIDENT_SERVICE_URL not configured, skipping validation");
                return Ok(None);
            }
        };

        let url = format!("{}/incidents/{}", base_url, incident_id);

        let resp = self.client
            .get(&url)
            .send()
            .await
            .map_err(|e| AppError::Internal(format!("incident service unreachable: {}", e)))?;

        match resp.status().as_u16() {
            200 => {
                let detail = resp
                    .json::<IncidentDetail>()
                    .await
                    .map_err(|e| AppError::Internal(format!("incident service parse error: {}", e)))?;

                // ห้ามสร้าง task บน incident ที่ปิดไปแล้ว
                if matches!(detail.status.as_str(), "REJECTED" | "CLOSED") {
                    return Err(AppError::BadRequest(format!(
                        "incident {} is already {} and cannot accept new tasks",
                        incident_id, detail.status
                    )));
                }

                Ok(Some(detail))
            }
            404 => Err(AppError::NotFound(format!(
                "incident {} not found",
                incident_id
            ))),
            status => Err(AppError::Internal(format!(
                "incident service returned unexpected status {}",
                status
            ))),
        }
    }
}
