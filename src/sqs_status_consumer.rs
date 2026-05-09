use aws_sdk_sqs::Client as SqsClient;
use chrono::Utc;
use log::{error, info, warn};
use serde::Deserialize;
use std::sync::Arc;
use uuid::Uuid;

use crate::handlers::match_handler::{pick_volunteer_with_expansion, skill_fallbacks, MAX_REMATCH_RADIUS_KM};
use crate::models::match_model::{skills_for_incident_type, Match};
use crate::models::volunteer::Volunteer;
use crate::notification_client::{Location, NotificationPayload, VictimInfo, VolunteerInfo};
use crate::AppState;

#[derive(Debug, Deserialize)]
struct StatusUpdateMessage {
    request_id: String,
    /// pending | accepted | declined | completed
    status: String,
    source_service: String,
}

pub async fn run(sqs: SqsClient, queue_url: String, state: Arc<AppState>) {
    info!("[STATUS-SQS] consumer started — polling {}", queue_url);

    loop {
        let output = match sqs
            .receive_message()
            .queue_url(&queue_url)
            .max_number_of_messages(10)
            .wait_time_seconds(20)
            .send()
            .await
        {
            Ok(o) => o,
            Err(e) => {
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

            // Raw message delivery — parse JSON directly (no SNS envelope)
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
                    true // permanent parse failure, discard
                }
            };
            if ok {
                delete_message(&sqs, &queue_url, &receipt).await;
            }
        }
    }
}

/// Returns true = delete message, false = keep for retry (transient DB error)
async fn process_status_update(state: &Arc<AppState>, update: StatusUpdateMessage) -> bool {
    // "pending" means the request was just created — no match action needed from our side
    if update.status == "pending" {
        info!(
            "[STATUS-SQS] request_id={} status=pending from {} — no action",
            update.request_id, update.source_service
        );
        return true;
    }

    let valid = ["accepted", "declined", "completed"];
    if !valid.contains(&update.status.as_str()) {
        warn!(
            "[STATUS-SQS] unknown status '{}' for request_id={} — discarding",
            update.status, update.request_id
        );
        return true;
    }

    // Look up the active match for this request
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

    let allowed = matches!(
        (existing.status.as_str(), update.status.as_str()),
        ("pending", "accepted")
            | ("pending", "declined")
            | ("accepted", "completed")
            | ("accepted", "declined")
    );
    if !allowed {
        warn!(
            "[STATUS-SQS] invalid transition {} → {} for match {} request_id={}",
            existing.status, update.status, existing.match_id, update.request_id
        );
        return true;
    }

    if let Err(e) = state.db.update_match_status(&existing.match_id, &update.status).await {
        error!("[STATUS-SQS] update_match_status failed: {}", e);
        return false;
    }

    if update.status == "declined" || update.status == "completed" {
        if let Err(e) = state
            .db
            .update_volunteer_availability(&existing.volunteer_id, "available")
            .await
        {
            error!("[STATUS-SQS] update_volunteer_availability failed: {}", e);
        }
    }

    // Publish SNS match status changed
    {
        let messenger = state.messenger.clone();
        let mid = existing.match_id.clone();
        let rid = existing.request_id.clone();
        let vid = existing.volunteer_id.clone();
        let iid = existing.incident_id.clone();
        let sc = update.status.clone();
        tokio::spawn(async move {
            if let Err(e) = messenger
                .publish_match_status_changed(&mid, &rid, &vid, iid.as_deref(), &sc)
                .await
            {
                error!("SNS publish failed: {}", e);
            }
        });
    }

    // Notify requester when volunteer accepted or completed
    if update.status == "accepted" || update.status == "completed" {
        if let Ok(Some(vol)) = state.db.get_volunteer(&existing.volunteer_id).await {
            let nc = state.notification_client.clone();
            let (lat, lng) = match (vol.last_lat, vol.last_lng) {
                (Some(vlat), Some(vlng)) => (vlat, vlng),
                _ => (13.7563, 100.5018),
            };
            let payload = NotificationPayload {
                match_id: existing.match_id.clone(),
                task_id: existing.request_id.clone(),
                task_title: None,
                incident_id: existing.incident_id.clone(),
                incident_type: existing.incident_type.clone().unwrap_or_default(),
                status: update.status.clone(),
                urgency: None,
                volunteers_needed: Some(existing.volunteers_needed),
                location_id: Some(vol.area.clone()),
                location: Location { lat, lng },
                volunteer: VolunteerInfo {
                    id: vol.volunteer_id.clone(),
                    name: vol.name.clone(),
                    email: vol.email.clone(),
                    phone: vol.phone.clone(),
                },
                victim: VictimInfo {
                    email: existing.requester_email.clone(),
                    phone: existing.requester_phone.clone(),
                },
            };
            tokio::spawn(async move {
                if let Err(e) = nc.send_notification(&payload).await {
                    error!("[STATUS-SQS] RightCall notification failed: {}", e);
                }
            });
        }
    }

    // Auto re-match when volunteer declined
    if update.status == "declined" {
        let state_clone = state.clone();
        let req_id = existing.request_id.clone();
        let itype = existing.incident_type.clone().unwrap_or_default();
        let iid = existing.incident_id.clone();
        let req_email = existing.requester_email.clone();
        let req_phone = existing.requester_phone.clone();
        let vol_needed = existing.volunteers_needed;
        // Bug fix: ดึง GPS จุดเกิดเหตุและข้อมูล match เดิมสำหรับ publish declined ภายหลัง
        let task_lat = existing.task_lat;
        let task_lng = existing.task_lng;
        let orig_match_id = existing.match_id.clone();
        let orig_vol_id = existing.volunteer_id.clone();

        tokio::spawn(async move {
            let active_count =
                match state_clone.db.count_active_matches_for_request(&req_id).await {
                    Ok(n) => n,
                    Err(e) => {
                        error!("[STATUS-SQS/REMATCH] count_active_matches failed: {}", e);
                        return;
                    }
                };

            if active_count >= vol_needed as i64 {
                return;
            }

            let still_needed = vol_needed as i64 - active_count;

            let declined_ids = match state_clone.db.find_declined_volunteer_ids(&req_id).await {
                Ok(ids) => ids,
                Err(e) => {
                    error!("[STATUS-SQS/REMATCH] find_declined_ids failed: {}", e);
                    return;
                }
            };

            let active_ids =
                match state_clone.db.find_active_volunteer_ids_for_request(&req_id).await {
                    Ok(ids) => ids,
                    Err(e) => {
                        error!("[STATUS-SQS/REMATCH] find_active_ids failed: {}", e);
                        return;
                    }
                };

            let mut exclude_ids: Vec<String> =
                declined_ids.into_iter().chain(active_ids).collect();

            let required_skills = skills_for_incident_type(&itype);
            let skill_sets = skill_fallbacks(&required_skills);
            let mut newly_matched = 0i32;

            for _ in 0..still_needed {
                let mut picked: Option<Volunteer> = None;

                for skills in &skill_sets {
                    let candidates = match state_clone
                        .db
                        .list_available_volunteers_excluding(skills, &exclude_ids)
                        .await
                    {
                        Ok(c) => c,
                        Err(e) => {
                            error!("[STATUS-SQS/REMATCH] list_available_volunteers failed: {}", e);
                            return;
                        }
                    };
                    if candidates.is_empty() {
                        continue;
                    }
                    // Bug fix: ใช้ task_lat/task_lng จาก existing match แทน None
                    if let Some((v, _)) = pick_volunteer_with_expansion(&candidates, task_lat, task_lng, Some(MAX_REMATCH_RADIUS_KM)) {
                        picked = Some(v.clone());
                        break;
                    }
                }

                let volunteer = match picked {
                    Some(v) => v,
                    None => break,
                };

                let new_match = Match {
                    match_id: format!(
                        "MATCH-{}",
                        &Uuid::new_v4().to_string()[..8].to_uppercase()
                    ),
                    request_id: req_id.clone(),
                    volunteer_id: volunteer.volunteer_id.clone(),
                    status: "pending".to_string(),
                    matched_at: Utc::now(),
                    incident_id: iid.clone(),
                    incident_type: Some(itype.clone()),
                    requester_email: req_email.clone(),
                    requester_phone: req_phone.clone(),
                    volunteers_needed: vol_needed,
                    task_lat, // Bug fix: ใช้ task_lat จาก existing match แทน None
                    task_lng, // Bug fix: ใช้ task_lng จาก existing match แทน None
                };

                if let Err(e) = state_clone.db.create_match(&new_match).await {
                    error!("[STATUS-SQS/REMATCH] create_match failed: {}", e);
                    return;
                }
                if let Err(e) = state_clone
                    .db
                    .update_volunteer_availability(&volunteer.volunteer_id, "busy")
                    .await
                {
                    error!("[STATUS-SQS/REMATCH] update_availability failed: {}", e);
                }

                exclude_ids.push(volunteer.volunteer_id.clone());
                newly_matched += 1;

                {
                    let messenger = state_clone.messenger.clone();
                    let mid = new_match.match_id.clone();
                    let rid = req_id.clone();
                    let vid = volunteer.volunteer_id.clone();
                    let iid2 = iid.clone();
                    tokio::spawn(async move {
                        if let Err(e) = messenger
                            .publish_match_status_changed(
                                &mid,
                                &rid,
                                &vid,
                                iid2.as_deref(),
                                "pending",
                            )
                            .await
                        {
                            error!("SNS publish failed: {}", e);
                        }
                    });
                }

                {
                    let nc = state_clone.notification_client.clone();
                    let (lat, lng) = match (volunteer.last_lat, volunteer.last_lng) {
                        (Some(vlat), Some(vlng)) => (vlat, vlng),
                        _ => (13.7563, 100.5018),
                    };
                    let payload = NotificationPayload {
                        match_id: new_match.match_id.clone(),
                        task_id: req_id.clone(),
                        task_title: None,
                        incident_id: iid.clone(),
                        incident_type: itype.clone(),
                        status: "pending".to_string(),
                        urgency: None,
                        volunteers_needed: Some(vol_needed),
                        location_id: Some(volunteer.area.clone()),
                        location: Location { lat, lng },
                        volunteer: VolunteerInfo {
                            id: volunteer.volunteer_id.clone(),
                            name: volunteer.name.clone(),
                            email: volunteer.email.clone(),
                            phone: volunteer.phone.clone(),
                        },
                        victim: VictimInfo {
                            email: req_email.clone(),
                            phone: req_phone.clone(),
                        },
                    };
                    tokio::spawn(async move {
                        if let Err(e) = nc.send_notification(&payload).await {
                            error!("[STATUS-SQS/REMATCH] RightCall notification failed: {}", e);
                        }
                    });
                }

                info!(
                    "[STATUS-SQS/REMATCH] request_id={} → new match {} volunteer={}",
                    req_id, new_match.match_id, volunteer.volunteer_id
                );
            }

            if newly_matched == 0 {
                warn!(
                    "[STATUS-SQS/REMATCH] request_id={} — no volunteers within {}km, exhausted",
                    req_id, MAX_REMATCH_RADIUS_KM
                );
                // Bug fix: publish declined ก่อน (เหมือน match_handler.rs) แล้วค่อย publish exhausted
                let messenger = state_clone.messenger.clone();
                let mid2 = orig_match_id.clone();
                let tid2 = req_id.clone();
                let vid2 = orig_vol_id.clone();
                let iid3 = iid.clone();
                tokio::spawn(async move {
                    if let Err(e) = messenger
                        .publish_match_status_changed(&mid2, &tid2, &vid2, iid3.as_deref(), "declined")
                        .await
                    {
                        error!("[STATUS-SQS/REMATCH] SNS publish_declined failed: {}", e);
                    }
                });

                let messenger2 = state_clone.messenger.clone();
                let r = req_id.clone();
                tokio::spawn(async move {
                    if let Err(e) = messenger2
                        .publish_match_exhausted(&r, iid.as_deref(), "no_available_volunteers")
                        .await
                    {
                        error!("SNS publish_match_exhausted failed: {}", e);
                    }
                });
            }
        });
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
