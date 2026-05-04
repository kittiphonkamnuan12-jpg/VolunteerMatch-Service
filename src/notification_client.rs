use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use log::{info, error};

use crate::errors::AppError;

#[derive(Debug, Serialize)]
pub struct Location {
    pub lat: f64,
    pub lng: f64,
}

#[derive(Debug, Serialize)]
pub struct VolunteerInfo {
    pub id: String,
    pub name: String,
    pub email: Option<String>,
    pub phone: String,
}

#[derive(Debug, Serialize)]
pub struct VictimInfo {
    pub email: Option<String>,
    pub phone: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct NotificationPayload {
    pub match_id: String,
    pub task_id: String,
    pub task_title: Option<String>,
    pub incident_id: Option<String>,
    pub incident_type: String,
    pub urgency: Option<String>,
    pub volunteers_needed: Option<i32>,
    pub location_id: Option<String>,
    pub location: Location,
    pub volunteer: VolunteerInfo,
    pub victim: VictimInfo,
}

#[derive(Debug, Deserialize)]
pub struct NotificationResponse {
    pub message: Option<String>,
    pub notification_id: Option<String>,
    pub status: Option<String>,
}

pub struct NotificationClient {
    client: Client,
    base_url: String,
}

impl NotificationClient {
    pub fn new(base_url: Option<String>) -> Self {
        let base_url = base_url.unwrap_or_else(|| {
            "https://vk8ohzpki6.execute-api.us-east-1.amazonaws.com/api".to_string()
        });

        let client = Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .expect("Failed to create HTTP client");

        Self { client, base_url }
    }

    pub async fn send_notification(
        &self,
        payload: &NotificationPayload,
    ) -> Result<NotificationResponse, AppError> {
        let url = format!("{}/v1/events/volunteer-match", self.base_url);

        info!(
            "[NOTIFICATION] sending | match_id={} volunteer={} victim={:?}",
            payload.match_id,
            payload.volunteer.id,
            payload.victim.email
        );

        let response = self.client
            .post(&url)
            .header("Content-Type", "application/json")
            .json(payload)
            .send()
            .await
            .map_err(|e| {
                error!("[NOTIFICATION] request failed: {}", e);
                AppError::Internal(format!("Notification service error: {}", e))
            })?;

        if response.status().is_success() {
            let result: NotificationResponse = response.json().await.unwrap_or(NotificationResponse {
                message: None,
                notification_id: None,
                status: None,
            });
            info!(
                "[NOTIFICATION] sent successfully | match_id={}",
                payload.match_id
            );
            Ok(result)
        } else {
            let status = response.status();
            let error_text = response.text().await.unwrap_or_default();
            error!("[NOTIFICATION] failed | status={} error={}", status, error_text);
            Err(AppError::Internal(format!(
                "Notification service returned {}: {}",
                status, error_text
            )))
        }
    }
}
