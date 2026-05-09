use aws_sdk_sqs::Client as SqsClient;
use aws_sdk_sns::Client as SnsClient;
use serde::Deserialize;
use log::{info, warn, error};
use std::sync::Arc;
use chrono::Utc;
use uuid::Uuid;

use crate::AppState;
use crate::models::match_model::{Match, skills_for_incident_type};
use crate::models::volunteer::Volunteer;
use crate::notification_client::{NotificationPayload, Location, VolunteerInfo, VictimInfo};
use crate::handlers::match_handler::{skill_fallbacks, pick_volunteer_with_expansion};

#[derive(Debug, Deserialize)]
struct SnsEnvelope {
    #[serde(rename = "Type")]
    msg_type: String,
    #[serde(rename = "Message")]
    message: Option<String>,
    #[serde(rename = "Token")]
    token: Option<String>,
    #[serde(rename = "TopicArn")]
    topic_arn: Option<String>,
}

#[derive(Debug, Deserialize)]
struct DisasterRequest {
    request_id: String,
    #[serde(rename = "incident_Id", alias = "incident_id")]
    incident_id: Option<String>,
    incident_type: String,
    urgency: Option<String>,
    volunteers_needed: i32,
    description: Option<String>,
    location: Option<RequestLocation>,
    contact: Option<RequestContact>,
}

#[derive(Debug, Deserialize)]
struct RequestLocation {
    lat: f64,
    lng: f64,
}

#[derive(Debug, Deserialize)]
struct RequestContact {
    email: Option<String>,
    phone: Option<String>,
}

pub async fn run(sqs: SqsClient, sns: SnsClient, queue_url: String, state: Arc<AppState>) {
    info!("[SQS] consumer started — polling {}", queue_url);

    loop {
        let output = match sqs
            .receive_message()
            .queue_url(&queue_url)
            .max_number_of_messages(5)
            .wait_time_seconds(20)
            .send()
            .await
        {
            Ok(o) => o,
            Err(e) => {
                error!("[SQS] receive_message failed: {}", e);
                tokio::time::sleep(tokio::time::Duration::from_secs(5)).await;
                continue;
            }
        };

        for msg in output.messages.unwrap_or_default() {
            let receipt = match msg.receipt_handle {
                Some(r) => r,
                None => continue,
            };
            let body = match msg.body {
                Some(b) => b,
                None => {
                    delete_message(&sqs, &queue_url, &receipt).await;
                    continue;
                }
            };

            // ตรวจ SNS envelope type ก่อน
            if let Ok(envelope) = serde_json::from_str::<SnsEnvelope>(&body) {
                match envelope.msg_type.as_str() {
                    "SubscriptionConfirmation" => {
                        if let (Some(token), Some(topic_arn)) = (envelope.token, envelope.topic_arn) {
                            info!("[SQS] SubscriptionConfirmation received — confirming topic={}", topic_arn);
                            match sns.confirm_subscription()
                                .topic_arn(&topic_arn)
                                .token(&token)
                                .send()
                                .await
                            {
                                Ok(_) => info!("[SQS] subscription confirmed for topic={}", topic_arn),
                                Err(e) => error!("[SQS] confirm_subscription failed: {}", e),
                            }
                        }
                        delete_message(&sqs, &queue_url, &receipt).await;
                        continue;
                    }
                    "Notification" => {
                        let inner = envelope.message.unwrap_or_default();
                        let ok = match parse_request(&inner) {
                            Ok(req) => {
                                info!(
                                    "[SQS] request_id={} incident_type={} volunteers_needed={}",
                                    req.request_id, req.incident_type, req.volunteers_needed
                                );
                                process_request(&state, req).await
                            }
                            Err(e) => {
                                warn!("[SQS] parse failed: {} — body={}", e, &inner[..inner.len().min(300)]);
                                true // parse failure is permanent, not retryable
                            }
                        };
                        if ok { delete_message(&sqs, &queue_url, &receipt).await; }
                        continue;
                    }
                    _ => {}
                }
            }

            // Direct JSON (ไม่ได้ wrap ด้วย SNS)
            let ok = match parse_request(&body) {
                Ok(req) => {
                    info!(
                        "[SQS] request_id={} incident_type={} volunteers_needed={}",
                        req.request_id, req.incident_type, req.volunteers_needed
                    );
                    process_request(&state, req).await
                }
                Err(e) => {
                    warn!("[SQS] parse failed: {} — body={}", e, &body[..body.len().min(300)]);
                    true // parse failure is permanent, not retryable
                }
            };
            if ok { delete_message(&sqs, &queue_url, &receipt).await; }
        }
    }
}

fn parse_request(body: &str) -> Result<DisasterRequest, Box<dyn std::error::Error + Send + Sync>> {
    Ok(serde_json::from_str(body)?)
}

/// Returns true = message should be deleted, false = keep for retry (transient DB error)
async fn process_request(state: &Arc<AppState>, req: DisasterRequest) -> bool {
    if req.volunteers_needed <= 0 {
        warn!("[SQS] request_id={} volunteers_needed<=0, skipping", req.request_id);
        return true;
    }

    let active_count = match state.db.count_active_matches_for_request(&req.request_id).await {
        Ok(n) => n,
        Err(e) => { error!("[SQS] count_active_matches failed: {}", e); return false; }
    };

    if active_count >= req.volunteers_needed as i64 {
        info!(
            "[SQS] request_id={} already fully matched ({}/{}), skipping",
            req.request_id, active_count, req.volunteers_needed
        );
        return true;
    }

    let still_needed = req.volunteers_needed as i64 - active_count;

    let task_lat = req.location.as_ref().map(|l| l.lat);
    let task_lng = req.location.as_ref().map(|l| l.lng);
    let requester_email = req.contact.as_ref().and_then(|c| c.email.clone());
    let requester_phone = req.contact.as_ref().and_then(|c| c.phone.clone());

    let required_skills = skills_for_incident_type(&req.incident_type);
    let skill_sets = skill_fallbacks(&required_skills);

    let mut exclude_ids = match state.db.find_active_volunteer_ids_for_request(&req.request_id).await {
        Ok(ids) => ids,
        Err(e) => { error!("[SQS] find_active_ids failed: {}", e); return false; }
    };

    let mut newly_matched = 0i32;

    for _ in 0..still_needed {
        let mut picked: Option<Volunteer> = None;

        for skills in &skill_sets {
            let candidates = match state.db.list_available_volunteers_excluding(skills, &exclude_ids).await {
                Ok(c) => c,
                Err(e) => { error!("[SQS] list_available_volunteers failed: {}", e); return false; }
            };
            if candidates.is_empty() { continue; }

            if let Some((v, _)) = pick_volunteer_with_expansion(&candidates, task_lat, task_lng, None) {
                picked = Some(v.clone());
                break;
            }
        }

        let volunteer = match picked {
            Some(v) => v,
            None => break,
        };

        let now = Utc::now();
        let new_match = Match {
            match_id: format!("MATCH-{}", &Uuid::new_v4().to_string()[..8].to_uppercase()),
            request_id: req.request_id.clone(),
            volunteer_id: volunteer.volunteer_id.clone(),
            status: "pending".to_string(),
            matched_at: now,
            incident_id: req.incident_id.clone(),
            incident_type: Some(req.incident_type.clone()),
            requester_email: requester_email.clone(),
            requester_phone: requester_phone.clone(),
            volunteers_needed: req.volunteers_needed,
            task_lat,
            task_lng,
        };

        if let Err(e) = state.db.create_match(&new_match).await {
            error!("[SQS] create_match failed: {}", e);
            return false;
        }
        if let Err(e) = state.db.update_volunteer_availability(&volunteer.volunteer_id, "busy").await {
            error!("[SQS] update_availability failed: {}", e);
        }

        exclude_ids.push(volunteer.volunteer_id.clone());
        newly_matched += 1;

        {
            let messenger = state.messenger.clone();
            let mid = new_match.match_id.clone();
            let rid = req.request_id.clone();
            let vid = volunteer.volunteer_id.clone();
            let iid = req.incident_id.clone();
            tokio::spawn(async move {
                if let Err(e) = messenger
                    .publish_match_status_changed(&mid, &rid, &vid, iid.as_deref(), "pending")
                    .await
                {
                    error!("SNS publish failed: {}", e);
                }
            });
        }

        let (lat, lng) = match (task_lat, task_lng) {
            (Some(tlat), Some(tlng)) => (tlat, tlng),
            _ => match (volunteer.last_lat, volunteer.last_lng) {
                (Some(vlat), Some(vlng)) => (vlat, vlng),
                _ => (13.7563, 100.5018),
            },
        };

        {
            let nc = state.notification_client.clone();
            let payload = NotificationPayload {
                match_id: new_match.match_id.clone(),
                task_id: req.request_id.clone(),
                task_title: req.description.clone(),
                incident_id: req.incident_id.clone(),
                incident_type: req.incident_type.clone(),
                status: "pending".to_string(),
                urgency: req.urgency.clone(),
                volunteers_needed: Some(req.volunteers_needed),
                location_id: Some(volunteer.area.clone()),
                location: Location { lat, lng },
                volunteer: VolunteerInfo {
                    id: volunteer.volunteer_id.clone(),
                    name: volunteer.name.clone(),
                    email: volunteer.email.clone(),
                    phone: volunteer.phone.clone(),
                },
                victim: VictimInfo {
                    email: requester_email.clone(),
                    phone: requester_phone.clone(),
                },
            };
            tokio::spawn(async move {
                if let Err(e) = nc.send_notification(&payload).await {
                    error!("[SQS] RightCall notification failed: {}", e);
                }
            });
        }

        info!(
            "[SQS] matched {} volunteer={} request_id={} ({}/{})",
            new_match.match_id, volunteer.volunteer_id, req.request_id,
            active_count + newly_matched as i64, req.volunteers_needed
        );
    }

    if newly_matched == 0 {
        warn!("[SQS] request_id={} — no volunteers after skill fallback", req.request_id);
        let messenger = state.messenger.clone();
        let rid = req.request_id.clone();
        let iid = req.incident_id.clone();
        tokio::spawn(async move {
            if let Err(e) = messenger
                .publish_match_exhausted(&rid, iid.as_deref(), "no_available_volunteers")
                .await
            {
                error!("SNS publish_match_exhausted failed: {}", e);
            }
        });
    }

    true
}

async fn delete_message(sqs: &SqsClient, queue_url: &str, receipt_handle: &str) {
    if let Err(e) = sqs
        .delete_message()
        .queue_url(queue_url)
        .receipt_handle(receipt_handle)
        .send()
        .await
    {
        error!("[SQS] delete_message failed: {}", e);
    }
}
