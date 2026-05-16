use aws_sdk_sqs::Client as SqsClient;
use aws_sdk_sns::Client as SnsClient;
use serde::Deserialize;
use tracing::{info, warn, error};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::AppState;
use crate::matching::{
    MatchStatus, Availability, NotifyContext, NewMatchParams,
    skill_fallbacks, pick_volunteer_with_expansion, build_new_match,
    spawn_sns_status, spawn_notification, spawn_sns_exhausted,
};
use crate::models::match_model::skills_for_incident_type;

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

pub async fn run(sqs: SqsClient, sns: SnsClient, queue_url: String, state: Arc<AppState>, health: Arc<AtomicBool>) {
    info!("[SQS] consumer started — polling {}", queue_url);
    crate::metrics::SQS_CONSUMER_ACTIVE.inc();

    let mut backoff_secs: u64 = 1;

    loop {
        let output = match sqs
            .receive_message()
            .queue_url(&queue_url)
            .max_number_of_messages(5)
            .wait_time_seconds(20)
            .send()
            .await
        {
            Ok(o) => {
                health.store(true, Ordering::Relaxed);
                backoff_secs = 1; // reset on success
                o
            }
            Err(e) => {
                health.store(false, Ordering::Relaxed);
                let sleep = jitter(backoff_secs);
                error!("[SQS] receive_message failed (retry in {}ms): {}", sleep.as_millis(), e);
                tokio::time::sleep(sleep).await;
                backoff_secs = (backoff_secs * 2).min(60);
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

            if let Ok(envelope) = serde_json::from_str::<SnsEnvelope>(&body) {
                match envelope.msg_type.as_str() {
                    "SubscriptionConfirmation" => {
                        handle_subscription_confirmation(&sns, &envelope).await;
                        delete_message(&sqs, &queue_url, &receipt).await;
                        continue;
                    }
                    "Notification" => {
                        let inner = envelope.message.unwrap_or_default();
                        let ok = process_body(&state, &inner).await;
                        if ok { delete_message(&sqs, &queue_url, &receipt).await; }
                        continue;
                    }
                    _ => {}
                }
            }

            // Direct JSON (ไม่ได้ wrap ด้วย SNS)
            let ok = process_body(&state, &body).await;
            if ok { delete_message(&sqs, &queue_url, &receipt).await; }
        }
    }
}

async fn handle_subscription_confirmation(sns: &SnsClient, envelope: &SnsEnvelope) {
    if let (Some(token), Some(topic_arn)) = (&envelope.token, &envelope.topic_arn) {
        info!("[SQS] SubscriptionConfirmation received — confirming topic={}", topic_arn);
        match sns.confirm_subscription()
            .topic_arn(topic_arn)
            .token(token)
            .send()
            .await
        {
            Ok(_) => info!("[SQS] subscription confirmed for topic={}", topic_arn),
            Err(e) => error!("[SQS] confirm_subscription failed: {}", e),
        }
    }
}

async fn process_body(state: &Arc<AppState>, body: &str) -> bool {
    match serde_json::from_str::<DisasterRequest>(body) {
        Ok(req) => {
            info!(
                "[SQS] request_id={} incident_type={} volunteers_needed={}",
                req.request_id, req.incident_type, req.volunteers_needed
            );
            process_request(state, req).await
        }
        Err(e) => {
            warn!("[SQS] parse failed: {} — body={}", e, &body[..body.len().min(300)]);
            true
        }
    }
}

/// Returns true = delete message from SQS, false = leave it for retry.
///
/// DLQ CONTRACT: the SQS queue must be configured with a Dead Letter Queue
/// and maxReceiveCount (e.g. 5). When this function returns `false` repeatedly
/// for the same message (DB unavailable, transient errors), SQS will automatically
/// move it to the DLQ after maxReceiveCount attempts, preventing infinite loops.
/// Parse/validation failures always return `true` (permanent discard — no DLQ needed).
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
        let volunteer = match find_next_volunteer(state, &skill_sets, &exclude_ids, task_lat, task_lng).await {
            Ok(Some(v)) => v,
            Ok(None) => break,
            Err(_) => return false,
        };

        let new_match = build_new_match(&NewMatchParams {
            request_id: &req.request_id,
            volunteer_id: &volunteer.volunteer_id,
            incident_id: req.incident_id.clone(),
            incident_type: &req.incident_type,
            requester_email: requester_email.clone(),
            requester_phone: requester_phone.clone(),
            volunteers_needed: req.volunteers_needed,
            task_lat,
            task_lng,
        });

        if let Err(e) = state.db.create_match(&new_match).await {
            error!("[SQS] create_match failed: {}", e);
            return false;
        }
        crate::metrics::MATCH_CREATED_TOTAL.inc();
        // Saga compensation: if marking volunteer busy fails, roll back the match
        // to prevent a zombie match (pending match with still-available volunteer).
        if let Err(e) = state.db.update_volunteer_availability(&volunteer.volunteer_id, Availability::Busy.as_str()).await {
            error!("[SQS] update_availability failed — rolling back match {}: {}", new_match.match_id, e);
            if let Err(rb) = state.db.update_match_status(&new_match.match_id, "failed").await {
                error!("[SQS] rollback update_match_status also failed: {}", rb);
            }
            return false;
        }

        exclude_ids.push(volunteer.volunteer_id.clone());
        newly_matched += 1;

        spawn_sns_status(
            state, &new_match.match_id, &req.request_id,
            &volunteer.volunteer_id, req.incident_id.as_deref(), MatchStatus::Pending,
        );
        let notify = NotifyContext {
            match_id: new_match.match_id.clone(),
            request_id: req.request_id.clone(),
            task_title: req.description.clone(),
            incident_id: req.incident_id.clone(),
            incident_type: req.incident_type.clone(),
            status: MatchStatus::Pending,
            urgency: req.urgency.clone(),
            volunteers_needed: Some(req.volunteers_needed),
            requester_email: requester_email.clone(),
            requester_phone: requester_phone.clone(),
            task_lat,
            task_lng,
        };
        spawn_notification(state, &notify, &volunteer);

        info!(
            "[SQS] matched {} volunteer={} request_id={} ({}/{})",
            new_match.match_id, volunteer.volunteer_id, req.request_id,
            active_count + newly_matched as i64, req.volunteers_needed
        );
    }

    if newly_matched == 0 {
        warn!("[SQS] request_id={} — no volunteers after skill fallback", req.request_id);
        spawn_sns_exhausted(state, &req.request_id, req.incident_id.as_deref());
    }

    true
}

async fn find_next_volunteer(
    state: &Arc<AppState>,
    skill_sets: &[Vec<String>],
    exclude_ids: &[String],
    task_lat: Option<f64>,
    task_lng: Option<f64>,
) -> Result<Option<crate::models::volunteer::Volunteer>, ()> {
    for skills in skill_sets {
        let candidates = match state.db.list_available_volunteers_excluding(skills, exclude_ids).await {
            Ok(c) => c,
            Err(e) => { error!("[SQS] list_available_volunteers failed: {}", e); return Err(()); }
        };
        if candidates.is_empty() { continue; }

        if let Some((v, _)) = pick_volunteer_with_expansion(&candidates, task_lat, task_lng, None) {
            return Ok(Some(v.clone()));
        }
    }
    Ok(None)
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

/// Exponential backoff duration with ±25% jitter.
/// base_secs should already be capped before calling.
fn jitter(base_secs: u64) -> Duration {
    use std::time::{SystemTime, UNIX_EPOCH};
    // cheap pseudo-random: low bits of current nanoseconds
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_nanos();
    let base_ms = base_secs * 1000;
    // ±25% window
    let window = base_ms / 4;
    let offset = (nanos as u64 % (window * 2 + 1)) as i64 - window as i64;
    let ms = (base_ms as i64 + offset).max(100) as u64;
    Duration::from_millis(ms)
}
