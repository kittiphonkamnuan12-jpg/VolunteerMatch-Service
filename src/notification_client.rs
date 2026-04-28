use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use log::{info, error};

use crate::errors::AppError;

#[derive(Debug, Serialize)]
pub struct NotificationPayload {
    pub request_id: String,
    pub match_id: String,
    pub volunteer_id: String,
    pub name: String,
    pub email: String,
    pub location: Location,
    pub incident_type: String,
    pub incident_id: Option<String>,
    pub required_skills: Vec<String>,
    pub description: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct RequesterNotificationPayload {
    pub request_id: String,
    pub match_id: String,
    pub incident_id: Option<String>,
    pub email: String,
    pub phone: Option<String>,
    pub volunteer_name: String,
    pub volunteer_id: String,
    pub status: String,
    pub location: Location,
}

#[derive(Debug, Serialize)]
pub struct Location {
    pub lat: f64,
    pub lng: f64,
}

#[derive(Debug, Deserialize)]
pub struct NotificationResponse {
    pub message: String,
    pub notification_id: String,
    pub status: String,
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
    
    pub async fn send_volunteer_match_notification(
        &self,
        payload: &NotificationPayload,
    ) -> Result<NotificationResponse, AppError> {
        let url = format!("{}/v1/events/volunteer-match", self.base_url);
        
        info!(
            "[NOTIFICATION] sending to RightCall Service | match_id={} email={}",
            payload.match_id, payload.email
        );
        
        let response = self.client
            .post(&url)
            .header("Content-Type", "application/json")
            .json(payload)
            .send()
            .await
            .map_err(|e| {
                error!("Failed to send notification: {}", e);
                AppError::Internal(format!("Notification service error: {}", e))
            })?;
            
        if response.status().is_success() {
            let result: NotificationResponse = response.json().await
                .map_err(|e| {
                    error!("Failed to parse notification response: {}", e);
                    AppError::Internal(format!("Invalid notification response: {}", e))
                })?;

            info!(
                "[NOTIFICATION] sent successfully | notification_id={} status={}",
                result.notification_id, result.status
            );

            Ok(result)
        } else {
            let status = response.status();
            let error_text = response.text().await.unwrap_or_default();
            error!(
                "[NOTIFICATION] failed | status={} error={}",
                status, error_text
            );
            Err(AppError::Internal(format!(
                "Notification service returned {}: {}", status, error_text
            )))
        }
    }

    pub async fn send_requester_notification(
        &self,
        payload: &RequesterNotificationPayload,
    ) -> Result<NotificationResponse, AppError> {
        let url = format!("{}/v1/events/requester-match", self.base_url);

        info!(
            "[NOTIFICATION] sending to requester | match_id={} email={} status={}",
            payload.match_id, payload.email, payload.status
        );

        let response = self.client
            .post(&url)
            .header("Content-Type", "application/json")
            .json(payload)
            .send()
            .await
            .map_err(|e| {
                error!("Failed to send requester notification: {}", e);
                AppError::Internal(format!("Notification service error: {}", e))
            })?;

        if response.status().is_success() {
            let result: NotificationResponse = response.json().await
                .map_err(|e| {
                    error!("Failed to parse notification response: {}", e);
                    AppError::Internal(format!("Invalid notification response: {}", e))
                })?;

            info!(
                "[NOTIFICATION] requester notified | notification_id={} status={}",
                result.notification_id, result.status
            );

            Ok(result)
        } else {
            let status = response.status();
            let error_text = response.text().await.unwrap_or_default();
            error!(
                "[NOTIFICATION] requester notification failed | status={} error={}",
                status, error_text
            );
            Err(AppError::Internal(format!(
                "Notification service returned {}: {}", status, error_text
            )))
        }
    }
}
