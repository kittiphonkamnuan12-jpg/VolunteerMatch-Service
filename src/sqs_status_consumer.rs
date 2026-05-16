use aws_sdk_sqs::Client as SqsClient;
use tracing::{error, info, warn};
use serde::Deserialize;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::matching::{
    Availability, MatchStatus, RematchContext, NotifyContext,
    run_rematch, spawn_sns_status, spawn_notification,
};
use crate::AppState;

#[derive(Debug, Deserialize)]
struct StatusUpdateMessage {
    request_id: String,
    /// pending | accepted | declined | completed
    status: String,
    source_service: String,
}

pub async fn run(sqs: SqsClient, queue_url: String, state: Arc<AppState>, health: Arc<AtomicBool>) {
    info!("[STATUS-SQS] consumer started — polling {}", queue_url);
    crate::metrics::SQS_CONSUMER_ACTIVE.inc();

    loop {
        let output = match sqs
            .receive_message()
            .queue_url(&queue_url)
            .max_number_of_messages(10)
            .wait_time_seconds(20)
            .send()
            .await
        {
            Ok(o) => {
                health.store(true, Ordering::Relaxed);
                o
            }
            Err(e) => {
                health.store(false, Ordering::Relaxed);
                error!("[STATUS-SQS] receive_message failed: {}", e);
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

            let ok = match serde_json::from_str::<StatusUpdateMessage>(&body) {
                Ok(update) => {
                    info!(
                        "[STATUS-SQS] request_id={} status={} from={}",
                        update.request_id, update.status, update.source_service
                    );
                    process_status_update(&state, update).await
                }
                Err(e) => {
                    warn!(
                        "[STATUS-SQS] parse failed: {} — body={}",
                        e,
                        &body[..body.len().min(300)]
                    );
                    true
                }
            };
            if ok {
                delete_message(&sqs, &queue_url, &receipt).await;
            }
        }
    }
}

/// Returns true = delete message, false = keep for retry
async fn process_status_update(state: &Arc<AppState>, update: StatusUpdateMessage) -> bool {
    // pending = no action
    if update.status == "pending" {
        info!(
            "[STATUS-SQS] request_id={} status=pending from {} — no action",
            update.request_id, update.source_service
        );
        return true;
    }

    let new_status = match MatchStatus::from_str(&update.status) {
        Some(s) if s != MatchStatus::Pending => s,
        _ => {
            warn!(
                "[STATUS-SQS] unknown status '{}' for request_id={} — discarding",
                update.status, update.request_id
            );
            return true;
        }
    };

    // Look up the active match
    let existing = match state.db.find_active_match_by_request_id(&update.request_id).await {
        Ok(Some(m)) => m,
        Ok(None) => {
            warn!(
                "[STATUS-SQS] no active match for request_id={} — discarding",
                update.request_id
            );
            return true;
        }
        Err(e) => {
            error!("[STATUS-SQS] find_active_match_by_request_id failed: {}", e);
            return false;
        }
    };

    let current_status = match MatchStatus::from_str(&existing.status) {
        Some(s) => s,
        None => {
            warn!("[STATUS-SQS] invalid stored status '{}' — discarding", existing.status);
            return true;
        }
    };

    if !current_status.can_transition_to(&new_status) {
        warn!(
            "[STATUS-SQS] invalid transition {} → {} for match {} request_id={}",
            existing.status, update.status, existing.match_id, update.request_id
        );
        return true;
    }

    // Update match status
    if let Err(e) = state.db.update_match_status(&existing.match_id, new_status.as_str()).await {
        error!("[STATUS-SQS] update_match_status failed: {}", e);
        return false;
    }

    // Release volunteer on decline or complete
    if new_status.releases_volunteer() {
        if let Err(e) = state.db.update_volunteer_availability(
            &existing.volunteer_id, Availability::Available.as_str()
        ).await {
            error!("[STATUS-SQS] update_volunteer_availability failed: {}", e);
        }
    }

    // Publish SNS
    spawn_sns_status(
        state, &existing.match_id, &existing.request_id,
        &existing.volunteer_id, existing.incident_id.as_deref(), new_status,
    );

    // Notify on accepted or completed
    if new_status == MatchStatus::Accepted || new_status == MatchStatus::Completed {
        if let Ok(Some(vol)) = state.db.get_volunteer(&existing.volunteer_id).await {
            let notify = NotifyContext {
                match_id: existing.match_id.clone(),
                request_id: existing.request_id.clone(),
                task_title: None,
                incident_id: existing.incident_id.clone(),
                incident_type: existing.incident_type.clone().unwrap_or_default(),
                status: new_status,
                urgency: None,
                volunteers_needed: Some(existing.volunteers_needed),
                requester_email: existing.requester_email.clone(),
                requester_phone: existing.requester_phone.clone(),
                task_lat: existing.task_lat,
                task_lng: existing.task_lng,
            };
            spawn_notification(state, &notify, &vol);
        }
    }

    // Auto re-match on decline
    if new_status == MatchStatus::Declined {
        let ctx = RematchContext {
            request_id: existing.request_id.clone(),
            incident_type: existing.incident_type.clone().unwrap_or_default(),
            incident_id: existing.incident_id.clone(),
            requester_email: existing.requester_email.clone(),
            requester_phone: existing.requester_phone.clone(),
            volunteers_needed: existing.volunteers_needed,
            task_lat: existing.task_lat,
            task_lng: existing.task_lng,
            orig_match_id: existing.match_id.clone(),
            orig_vol_id: existing.volunteer_id.clone(),
        };
        tokio::spawn(run_rematch(state.clone(), ctx));
    }

    info!(
        "[STATUS-SQS] request_id={} match_id={} status → {} (from {})",
        update.request_id, existing.match_id, update.status, update.source_service
    );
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
        error!("[STATUS-SQS] delete_message failed: {}", e);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::match_model::Match;
    use crate::test_helpers::{make_state, test_volunteer, MockDb};
    use chrono::Utc;

    fn pending_match() -> Match {
        Match {
            match_id: "MATCH-TEST0001".to_string(),
            request_id: "REQ-00000001".to_string(),
            volunteer_id: "VOL-TEST0001".to_string(),
            status: "pending".to_string(),
            matched_at: Utc::now(),
            incident_id: Some("INC-001".to_string()),
            incident_type: Some("FLOOD".to_string()),
            requester_email: None,
            requester_phone: None,
            volunteers_needed: 1,
            task_lat: None,
            task_lng: None,
        }
    }

    fn msg(status: &str) -> StatusUpdateMessage {
        StatusUpdateMessage {
            request_id: "REQ-00000001".to_string(),
            status: status.to_string(),
            source_service: "volunteer-match".to_string(),
        }
    }

    #[tokio::test]
    async fn accepted_updates_db_and_returns_true() {
        let vol = test_volunteer("VOL-TEST0001");
        let db = MockDb::new().with_volunteer(vol).with_match(pending_match());
        let state = make_state(db).into_inner();

        let ok = process_status_update(&state, msg("accepted")).await;

        assert!(ok);
        let m = state.db.find_match_by_id("MATCH-TEST0001").await.unwrap().unwrap();
        assert_eq!(m.status, "accepted");
    }

    #[tokio::test]
    async fn declined_resets_volunteer_to_available() {
        let mut vol = test_volunteer("VOL-TEST0001");
        vol.availability = "busy".to_string();
        let db = MockDb::new().with_volunteer(vol).with_match(pending_match());
        let state = make_state(db).into_inner();

        let ok = process_status_update(&state, msg("declined")).await;

        assert!(ok);
        let v = state.db.get_volunteer("VOL-TEST0001").await.unwrap().unwrap();
        assert_eq!(v.availability, "available");
    }

    #[tokio::test]
    async fn completed_from_accepted_resets_volunteer() {
        let mut m = pending_match();
        m.status = "accepted".to_string();
        let mut vol = test_volunteer("VOL-TEST0001");
        vol.availability = "busy".to_string();
        let db = MockDb::new().with_volunteer(vol).with_match(m);
        let state = make_state(db).into_inner();

        let ok = process_status_update(&state, msg("completed")).await;

        assert!(ok);
        let v = state.db.get_volunteer("VOL-TEST0001").await.unwrap().unwrap();
        assert_eq!(v.availability, "available");
    }

    #[tokio::test]
    async fn pending_status_is_no_op() {
        let db = MockDb::new().with_match(pending_match());
        let state = make_state(db).into_inner();

        let ok = process_status_update(&state, msg("pending")).await;

        assert!(ok);
        let m = state.db.find_match_by_id("MATCH-TEST0001").await.unwrap().unwrap();
        assert_eq!(m.status, "pending");
    }

    #[tokio::test]
    async fn invalid_status_discarded_without_db_change() {
        let db = MockDb::new().with_match(pending_match());
        let state = make_state(db).into_inner();

        let ok = process_status_update(
            &state,
            StatusUpdateMessage {
                request_id: "REQ-00000001".to_string(),
                status: "INVALID".to_string(),
                source_service: "volunteer-match".to_string(),
            },
        )
        .await;

        assert!(ok);
        let m = state.db.find_match_by_id("MATCH-TEST0001").await.unwrap().unwrap();
        assert_eq!(m.status, "pending");
    }

    #[tokio::test]
    async fn invalid_transition_discarded() {
        let mut m = pending_match();
        m.status = "completed".to_string();
        let db = MockDb::new().with_match(m);
        let state = make_state(db).into_inner();

        let ok = process_status_update(&state, msg("accepted")).await;

        assert!(ok);
        let m = state.db.find_match_by_id("MATCH-TEST0001").await.unwrap().unwrap();
        assert_eq!(m.status, "completed");
    }

    #[tokio::test]
    async fn no_active_match_discarded() {
        let state = make_state(MockDb::new()).into_inner();

        let ok = process_status_update(
            &state,
            StatusUpdateMessage {
                request_id: "REQ-NOTEXIST".to_string(),
                status: "accepted".to_string(),
                source_service: "volunteer-match".to_string(),
            },
        )
        .await;

        assert!(ok);
    }
}
