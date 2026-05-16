use actix_web::{patch, post, web, HttpResponse};
use tracing::info;
use std::sync::Arc;

use crate::AppState;
use crate::errors::AppError;
use crate::matching::{
    MatchStatus, Availability, RematchContext, NotifyContext, NewMatchParams,
    pick_volunteer_with_expansion, skill_fallbacks, build_new_match,
    run_rematch, spawn_sns_status, spawn_notification,
    KNOWN_INCIDENT_TYPES,
};
use crate::models::match_model::{Match, MatchRequest, MatchResponse, UpdateMatchStatusRequest, skills_for_incident_type};

// ── POST /v1/tasks/{request_id}/match ────────────────────────────────────────

#[utoipa::path(
    post,
    path = "/v1/tasks/{request_id}/match",
    params(
        ("request_id" = String, Path, description = "Request ID จาก Task Service")
    ),
    request_body = MatchRequest,
    responses(
        (status = 201, description = "Match created", body = MatchResponse),
        (status = 200, description = "Match already exists (idempotent)", body = MatchResponse),
        (status = 422, description = "ไม่มี volunteer ที่เหมาะสม")
    ),
    tag = "Matches"
)]
#[post("/tasks/{request_id}/match")]
pub async fn match_volunteer(
    state: web::Data<AppState>,
    path: web::Path<String>,
    body: web::Json<MatchRequest>,
) -> Result<HttpResponse, AppError> {
    let request_id = path.into_inner();
    let req = body.into_inner();

    validate_match_request(&req)?;

    let app_state: Arc<AppState> = state.into_inner();
    tokio::time::timeout(std::time::Duration::from_secs(10), async move {
        let state = &app_state;
        let volunteers_needed = req.volunteers_needed as i32;
        let required_skills = skills_for_incident_type(&req.incident_type);
        let skill_sets = skill_fallbacks(&required_skills);

        let active_count = state.db.count_active_matches_for_request(&request_id).await?;

        if active_count >= volunteers_needed as i64 {
            return build_idempotent_response(&state, &request_id, volunteers_needed, active_count).await;
        }

        let still_needed = volunteers_needed as i64 - active_count;
        info!(
            "[MATCH] request_id={} incident_type={} need {}/{} more volunteers",
            request_id, req.incident_type, still_needed, volunteers_needed
        );

        let mut exclude_ids = state.db.find_active_volunteer_ids_for_request(&request_id).await?;
        let mut first_created: Option<Match> = None;
        let mut first_note = String::new();
        let mut newly_matched = 0i32;

        for _ in 0..still_needed {
            let picked = find_volunteer_with_fallback(&state, &skill_sets, &exclude_ids, req.task_lat, req.task_lng).await?;

            let (volunteer, expansion_note) = match picked {
                Some(p) => p,
                None => break,
            };

            let new_match = build_new_match(&NewMatchParams {
                request_id: &request_id,
                volunteer_id: &volunteer.volunteer_id,
                incident_id: req.incident_id.clone(),
                incident_type: &req.incident_type,
                requester_email: req.requester_email.clone(),
                requester_phone: req.requester_phone.clone(),
                volunteers_needed,
                task_lat: req.task_lat,
                task_lng: req.task_lng,
            });

            state.db.create_match(&new_match).await?;
            crate::metrics::MATCH_CREATED_TOTAL.inc();
            state.db.update_volunteer_availability(&volunteer.volunteer_id, Availability::Busy.as_str()).await?;
            exclude_ids.push(volunteer.volunteer_id.clone());
            newly_matched += 1;

            if first_created.is_none() {
                first_note = expansion_note;
                first_created = Some(new_match.clone());
            }

            spawn_sns_status(
                &app_state, &new_match.match_id, &request_id,
                &volunteer.volunteer_id, req.incident_id.as_deref(), MatchStatus::Pending,
            );
            let notify = NotifyContext {
                match_id: new_match.match_id.clone(),
                request_id: request_id.clone(),
                task_title: req.description.clone(),
                incident_id: req.incident_id.clone(),
                incident_type: req.incident_type.clone(),
                status: MatchStatus::Pending,
                urgency: None,
                volunteers_needed: Some(volunteers_needed),
                requester_email: req.requester_email.clone(),
                requester_phone: req.requester_phone.clone(),
                task_lat: req.task_lat,
                task_lng: req.task_lng,
            };
            spawn_notification(&app_state, &notify, &volunteer);
        }

        let total_matched = active_count as i32 + newly_matched;

        let ret_match = if let Some(m) = first_created {
            m
        } else if active_count > 0 {
            state.db.find_active_match_by_request_id(&request_id).await?
                .ok_or_else(|| AppError::Internal("active match not found".to_string()))?
        } else {
            return Err(AppError::UnprocessableEntity(
                "no available volunteers found (tried radius expansion and skill fallback)".to_string(),
            ));
        };

        let note = build_match_note(&first_note, total_matched, volunteers_needed);

        info!(
            "[MATCH] {}/{} volunteers matched for request_id={}",
            total_matched, volunteers_needed, request_id
        );

        let status_code = if newly_matched > 0 { 201 } else { 200 };
        let resp = MatchResponse {
            match_id: ret_match.match_id,
            volunteer_id: ret_match.volunteer_id,
            required_skills,
            status: ret_match.status,
            matched_at: ret_match.matched_at,
            volunteers_needed,
            volunteers_matched: total_matched,
            note,
        };

        if status_code == 201 {
            Ok(HttpResponse::Created().json(resp))
        } else {
            Ok(HttpResponse::Ok().json(resp))
        }
    })
    .await
    .unwrap_or_else(|_| Err(AppError::Internal("match timed out — try again".to_string())))
}

// ── PATCH /v1/tasks/{request_id}/matches/{match_id}/status ───────────────────

#[utoipa::path(
    patch,
    path = "/v1/tasks/{request_id}/matches/{match_id}/status",
    params(
        ("request_id" = String, Path, description = "Request ID"),
        ("match_id" = String, Path, description = "Match ID"),
    ),
    request_body = UpdateMatchStatusRequest,
    responses(
        (status = 200, description = "Match status updated", body = MatchResponse),
        (status = 400, description = "Invalid status transition"),
        (status = 404, description = "Match not found"),
    ),
    tag = "Matches"
)]
#[patch("/tasks/{request_id}/matches/{match_id}/status")]
pub async fn update_match_status(
    state: web::Data<AppState>,
    path: web::Path<(String, String)>,
    body: web::Json<UpdateMatchStatusRequest>,
) -> Result<HttpResponse, AppError> {
    let (request_id, match_id) = path.into_inner();
    let new_status_str = body.into_inner().status;
    let state: Arc<AppState> = state.into_inner();

    let new_status = MatchStatus::from_str(&new_status_str)
        .filter(|s| *s != MatchStatus::Pending)
        .ok_or_else(|| AppError::BadRequest(
            "status must be one of: accepted, declined, completed".to_string(),
        ))?;

    let existing = state.db.find_match_by_id(&match_id).await?
        .ok_or_else(|| AppError::NotFound(format!("match {} not found", match_id)))?;

    if existing.request_id != request_id {
        return Err(AppError::NotFound(format!("match {} not found for request {}", match_id, request_id)));
    }

    let current_status = MatchStatus::from_str(&existing.status)
        .ok_or_else(|| AppError::Internal(format!("invalid stored status '{}'", existing.status)))?;

    if !current_status.can_transition_to(&new_status) {
        return Err(AppError::BadRequest(format!(
            "cannot transition status from '{}' to '{}'",
            existing.status, new_status.as_str()
        )));
    }

    state.db.update_match_status(&match_id, new_status.as_str()).await?;

    // Release volunteer on decline or complete
    if new_status.releases_volunteer() {
        state.db.update_volunteer_availability(&existing.volunteer_id, Availability::Available.as_str()).await?;
    }

    // declined → ไม่ publish ทันที รอ rematch ก่อน
    if new_status != MatchStatus::Declined {
        spawn_sns_status(
            &state, &match_id, &request_id,
            &existing.volunteer_id, existing.incident_id.as_deref(), new_status,
        );
    }

    // Notify on accepted or completed
    if new_status == MatchStatus::Accepted || new_status == MatchStatus::Completed {
        if let Ok(Some(vol)) = state.db.get_volunteer(&existing.volunteer_id).await {
            let notify = NotifyContext {
                match_id: match_id.clone(),
                request_id: request_id.clone(),
                task_title: None,
                incident_id: existing.incident_id.clone(),
                incident_type: existing.incident_type.clone().unwrap_or_default(),
                status: new_status,
                urgency: None,
                volunteers_needed: None,
                requester_email: existing.requester_email.clone(),
                requester_phone: existing.requester_phone.clone(),
                task_lat: existing.task_lat,
                task_lng: existing.task_lng,
            };
            spawn_notification(&state, &notify, &vol);
        }
    }

    info!("[MATCH] {} status → {}", match_id, new_status.as_str());

    // Rematch on decline
    if new_status == MatchStatus::Declined {
        let rematch_state = state.clone();
        let ctx = RematchContext {
            request_id: request_id.clone(),
            incident_type: existing.incident_type.clone().unwrap_or_default(),
            incident_id: existing.incident_id.clone(),
            requester_email: existing.requester_email.clone(),
            requester_phone: existing.requester_phone.clone(),
            volunteers_needed: existing.volunteers_needed,
            task_lat: existing.task_lat,
            task_lng: existing.task_lng,
            orig_match_id: match_id.clone(),
            orig_vol_id: existing.volunteer_id.clone(),
        };
        tokio::spawn(run_rematch(rematch_state, ctx));
    }

    let required_skills = existing.incident_type
        .as_deref()
        .map(skills_for_incident_type)
        .unwrap_or_else(|| vec!["first_aid".to_string()]);

    let active_count_after = state.db.count_active_matches_for_request(&request_id).await.unwrap_or(0);

    Ok(HttpResponse::Ok().json(MatchResponse {
        match_id,
        volunteer_id: existing.volunteer_id,
        required_skills,
        status: new_status.as_str().to_string(),
        matched_at: existing.matched_at,
        volunteers_needed: existing.volunteers_needed,
        volunteers_matched: active_count_after as i32,
        note: None,
    }))
}

// ── Private helpers ──────────────────────────────────────────────────────────

fn validate_match_request(req: &MatchRequest) -> Result<(), AppError> {
    if req.incident_type.trim().is_empty() {
        return Err(AppError::BadRequest("incident_type is required".to_string()));
    }
    if !KNOWN_INCIDENT_TYPES.contains(&req.incident_type.to_uppercase().as_str()) {
        return Err(AppError::BadRequest(format!(
            "unknown incident_type '{}': must be one of FLOOD, FIRE, EARTHQUAKE",
            req.incident_type
        )));
    }
    if req.volunteers_needed <= 0 {
        return Err(AppError::UnprocessableEntity(
            "task is not accepting volunteers (volunteers_needed <= 0)".to_string(),
        ));
    }
    Ok(())
}

async fn build_idempotent_response(
    state: &Arc<AppState>,
    request_id: &str,
    volunteers_needed: i32,
    active_count: i64,
) -> Result<HttpResponse, AppError> {
    let m = state.db.find_active_match_by_request_id(request_id).await?
        .ok_or_else(|| AppError::Internal("active match not found".to_string()))?;
    let skills = m.incident_type.as_deref().map(skills_for_incident_type).unwrap_or_default();
    Ok(HttpResponse::Ok().json(MatchResponse {
        match_id: m.match_id,
        volunteer_id: m.volunteer_id,
        required_skills: skills,
        status: m.status,
        matched_at: m.matched_at,
        volunteers_needed,
        volunteers_matched: active_count as i32,
        note: Some("already fully matched".to_string()),
    }))
}

/// ค้นหา volunteer ที่เหมาะสมที่สุดผ่าน skill fallback + radius expansion
async fn find_volunteer_with_fallback(
    state: &Arc<AppState>,
    skill_sets: &[Vec<String>],
    exclude_ids: &[String],
    task_lat: Option<f64>,
    task_lng: Option<f64>,
) -> Result<Option<(crate::models::volunteer::Volunteer, String)>, AppError> {
    for (skill_idx, skills) in skill_sets.iter().enumerate() {
        let candidates = state.db.list_available_volunteers_excluding(skills, exclude_ids).await?;
        if candidates.is_empty() { continue; }

        if let Some((v, radius_note)) = pick_volunteer_with_expansion(&candidates, task_lat, task_lng, None) {
            let note = if skill_idx > 0 {
                let s = format!("skill fallback to {:?}", skills);
                if radius_note.is_empty() { s } else { format!("{}, {}", s, radius_note) }
            } else {
                radius_note
            };
            return Ok(Some((v.clone(), note)));
        }
    }
    Ok(None)
}

fn build_match_note(first_note: &str, total_matched: i32, volunteers_needed: i32) -> Option<String> {
    let mut parts = Vec::new();
    if !first_note.is_empty() { parts.push(first_note.to_string()); }
    if total_matched < volunteers_needed {
        parts.push(format!("only {}/{} volunteers available", total_matched, volunteers_needed));
    }
    if parts.is_empty() { None } else { Some(parts.join("; ")) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::{http::StatusCode, test, App};
    use chrono::Utc;
    use crate::models::match_model::Match;
    use crate::test_helpers::{make_state, test_volunteer, MockDb};

    fn match_request() -> serde_json::Value {
        serde_json::json!({
            "request_id": "REQ-00000001",
            "incident_id": "INC-001",
            "incident_type": "FLOOD",
            "task_lat": 13.7563,
            "task_lng": 100.5018,
            "volunteers_needed": 2
        })
    }

    #[actix_web::test]
    async fn match_empty_incident_type_returns_400() {
        let app = test::init_service(
            App::new()
                .app_data(make_state(MockDb::new()))
                .service(match_volunteer),
        ).await;

        let req = test::TestRequest::post()
            .uri("/tasks/REQ-00000001/match")
            .set_json(&serde_json::json!({
                "request_id": "REQ-00000001",
                "incident_id": "INC-001",
                "incident_type": "",
                "volunteers_needed": 2
            }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    #[actix_web::test]
    async fn match_unknown_incident_type_returns_400() {
        let app = test::init_service(
            App::new()
                .app_data(make_state(MockDb::new()))
                .service(match_volunteer),
        ).await;

        let req = test::TestRequest::post()
            .uri("/tasks/REQ-00000001/match")
            .set_json(&serde_json::json!({
                "request_id": "REQ-00000001",
                "incident_id": "INC-001",
                "incident_type": "TSUNAMI",
                "volunteers_needed": 2
            }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    #[actix_web::test]
    async fn match_zero_volunteers_needed_returns_422() {
        let app = test::init_service(
            App::new()
                .app_data(make_state(MockDb::new()))
                .service(match_volunteer),
        ).await;

        let req = test::TestRequest::post()
            .uri("/tasks/REQ-00000001/match")
            .set_json(&serde_json::json!({
                "request_id": "REQ-00000001",
                "incident_id": "INC-001",
                "incident_type": "FLOOD",
                "volunteers_needed": 0
            }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[actix_web::test]
    async fn match_no_volunteers_returns_422() {
        let app = test::init_service(
            App::new()
                .app_data(make_state(MockDb::new()))
                .service(match_volunteer),
        ).await;

        let req = test::TestRequest::post()
            .uri("/tasks/REQ-00000001/match")
            .set_json(&match_request())
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[actix_web::test]
    async fn match_flood_derives_boat_rescue_skills() {
        let mut vol = test_volunteer("VOL-TEST0001");
        vol.skills = vec!["boat".to_string(), "rescue".to_string()];
        let db = MockDb::new().with_volunteer(vol);
        let app = test::init_service(
            App::new()
                .app_data(make_state(db))
                .service(match_volunteer),
        ).await;

        let req = test::TestRequest::post()
            .uri("/tasks/REQ-00000001/match")
            .set_json(&match_request())
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::CREATED);

        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["volunteer_id"], "VOL-TEST0001");
        let skills = body["required_skills"].as_array().unwrap();
        assert!(skills.iter().any(|s| s == "boat"));
        assert!(skills.iter().any(|s| s == "rescue"));
    }

    #[actix_web::test]
    async fn match_volunteer_missing_skill_returns_422() {
        let db = MockDb::new().with_volunteer(test_volunteer("VOL-TEST0001"));
        let app = test::init_service(
            App::new()
                .app_data(make_state(db))
                .service(match_volunteer),
        ).await;

        let req = test::TestRequest::post()
            .uri("/tasks/REQ-00000001/match")
            .set_json(&match_request())
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[actix_web::test]
    async fn match_gps_far_matches_via_unlimited_fallback() {
        let mut vol = test_volunteer("VOL-TEST0001");
        vol.skills = vec!["boat".to_string(), "rescue".to_string()];
        let db = MockDb::new().with_volunteer(vol);
        let app = test::init_service(
            App::new()
                .app_data(make_state(db))
                .service(match_volunteer),
        ).await;

        let req = test::TestRequest::post()
            .uri("/tasks/REQ-00000001/match")
            .set_json(&serde_json::json!({
                "request_id": "REQ-00000001",
                "incident_id": "INC-001",
                "incident_type": "FLOOD",
                "task_lat": 18.7883,
                "task_lng": 98.9853,
                "volunteers_needed": 2
            }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::CREATED);

        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["volunteer_id"], "VOL-TEST0001");
        assert!(body["note"].as_str().unwrap_or("").contains("no radius limit"));
    }

    #[actix_web::test]
    async fn match_no_volunteers_at_all_returns_422() {
        let app = test::init_service(
            App::new()
                .app_data(make_state(MockDb::new()))
                .service(match_volunteer),
        ).await;

        let req = test::TestRequest::post()
            .uri("/tasks/REQ-00000001/match")
            .set_json(&serde_json::json!({
                "request_id": "REQ-00000001",
                "incident_id": "INC-001",
                "incident_type": "FLOOD",
                "task_lat": 18.7883,
                "task_lng": 98.9853,
                "volunteers_needed": 2
            }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[actix_web::test]
    async fn match_picks_nearest_volunteer() {
        let mut vol_near = test_volunteer("VOL-NEAR0001");
        vol_near.skills = vec!["boat".to_string(), "rescue".to_string()];
        vol_near.last_lat = Some(13.7563);
        vol_near.last_lng = Some(100.5018);

        let mut vol_far = test_volunteer("VOL-FAR00002");
        vol_far.skills = vec!["boat".to_string(), "rescue".to_string()];
        vol_far.last_lat = Some(13.8199);
        vol_far.last_lng = Some(100.0632);

        let db = MockDb::new().with_volunteer(vol_far).with_volunteer(vol_near);
        let app = test::init_service(
            App::new()
                .app_data(make_state(db))
                .service(match_volunteer),
        ).await;

        let req = test::TestRequest::post()
            .uri("/tasks/REQ-00000001/match")
            .set_json(&match_request())
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::CREATED);

        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["volunteer_id"], "VOL-NEAR0001");
    }

    #[actix_web::test]
    async fn decline_triggers_rematch_to_next_volunteer() {
        let mut vol1 = test_volunteer("VOL-TEST0001");
        vol1.skills = vec!["boat".to_string(), "rescue".to_string()];

        let mut vol2 = test_volunteer("VOL-TEST0002");
        vol2.skills = vec!["boat".to_string(), "rescue".to_string()];
        vol2.last_lat = Some(13.76);
        vol2.last_lng = Some(100.50);

        let existing = Match {
            match_id: "MATCH-ABCD1234".to_string(),
            request_id: "REQ-00000001".to_string(),
            volunteer_id: "VOL-TEST0001".to_string(),
            status: "pending".to_string(),
            matched_at: Utc::now(),
            incident_id: Some("INC-001".to_string()),
            incident_type: Some("FLOOD".to_string()),
            requester_email: None,
            requester_phone: None,
            volunteers_needed: 1,
            task_lat: Some(13.7563),
            task_lng: Some(100.5018),
        };

        let db = MockDb::new()
            .with_volunteer(vol1)
            .with_volunteer(vol2)
            .with_match(existing);

        let app = test::init_service(
            App::new()
                .app_data(make_state(db))
                .service(update_match_status),
        ).await;

        let req = test::TestRequest::patch()
            .uri("/tasks/REQ-00000001/matches/MATCH-ABCD1234/status")
            .set_json(&serde_json::json!({ "status": "declined" }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);

        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["status"], "declined");
    }

    #[actix_web::test]
    async fn match_idempotent_returns_200_with_note() {
        let mut vol = test_volunteer("VOL-TEST0001");
        vol.skills = vec!["boat".to_string(), "rescue".to_string()];
        let existing = Match {
            match_id: "MATCH-ABCD1234".to_string(),
            request_id: "REQ-00000001".to_string(),
            volunteer_id: "VOL-TEST0001".to_string(),
            status: "pending".to_string(),
            matched_at: Utc::now(),
            incident_id: None,
            incident_type: None,
            requester_email: None,
            requester_phone: None,
            volunteers_needed: 1,
            task_lat: None,
            task_lng: None,
        };
        let db = MockDb::new().with_volunteer(vol).with_match(existing);
        let app = test::init_service(
            App::new()
                .app_data(make_state(db))
                .service(match_volunteer),
        ).await;

        let req = test::TestRequest::post()
            .uri("/tasks/REQ-00000001/match")
            .set_json(&serde_json::json!({
                "request_id": "REQ-00000001",
                "incident_id": "INC-001",
                "incident_type": "FLOOD",
                "task_lat": 13.7563,
                "task_lng": 100.5018,
                "volunteers_needed": 1
            }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);

        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["match_id"], "MATCH-ABCD1234");
        assert_eq!(body["note"], "already fully matched");
    }
}
